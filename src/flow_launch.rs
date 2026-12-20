//! One built-in launch capability, not a desktop Exec or shell runner.
//!
//! The live Flow reconciler supplies saved local rule/node revisions and genuine
//! three-valued trigger updates. Approval is local and in-memory, not graph data.
use std::collections::BTreeMap;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicU8, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

const COOLDOWN: Duration = Duration::from_secs(30);
const GRANT_LIMIT: usize = 64;
const READY: u8 = 0;
const STARTING: u8 = 1;
const CANCELLED: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Key {
    pub(crate) rule: u32,
    pub(crate) node: u32,
    pub(crate) revision: u64,
}

impl Key {
    fn valid(self) -> bool {
        self.rule != 0 && self.node != 0 && self.revision != 0
    }

    fn location(self) -> (u32, u32) {
        (self.rule, self.node)
    }
}

/// A spelling and its environment are supplied here, never by a desktop file or graph.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Native {
    Bin,
    Opt,
}

impl Native {
    const CANDIDATES: [Self; 2] = [Self::Bin, Self::Opt];

    fn program(self) -> &'static str {
        match self {
            Self::Bin => "/usr/bin/spotify",
            Self::Opt => "/opt/spotify/spotify",
        }
    }

    fn argv(self) -> &'static [&'static str] {
        &[]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp {
    dev: u64,
    inode: u64,
    size: u64,
    changed_at: (i64, i64),
    mode: u32,
    uid: u32,
}

impl Stamp {
    fn at(metadata: &Metadata) -> Self {
        Self {
            dev: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            changed_at: (metadata.ctime(), metadata.ctime_nsec()),
            mode: metadata.mode(),
            uid: metadata.uid(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Identity {
    native: Native,
    binary: Stamp,
    bundled_lib: Option<Stamp>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Review {
    key: Key,
    identity: Identity,
}

impl Review {
    pub(crate) fn key(&self) -> Key {
        self.key
    }

    pub(crate) fn program(&self) -> &'static str {
        self.identity.native.program()
    }

    /// Literal arguments excluding argv[0]; currently always empty by design.
    pub(crate) fn argv(&self) -> &'static [&'static str] {
        self.identity.native.argv()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Unavailable {
    InvalidRevision,
    NotInstalled,
    UntrustedInstallation,
    BackendChanged,
    GrantLimit,
    LaunchFailed,
}

impl Unavailable {
    pub(crate) fn message(self) -> &'static str {
        let (ru, en) = match self {
            Self::InvalidRevision => (
                "Сохрани сценарий и заново открой подтверждение",
                "Save the rule and reopen the review",
            ),
            Self::NotInstalled => (
                "Доверенный нативный Spotify не найден; Flatpak и обёртки пока не поддерживаются",
                "Trusted native Spotify not found; Flatpak and wrappers are not supported yet",
            ),
            Self::UntrustedInstallation => (
                "Права нативной установки Spotify небезопасны для автоматического запуска",
                "The native Spotify installation permissions are unsafe for automatic launch",
            ),
            Self::BackendChanged => (
                "Установка Spotify изменилась. Подтверди запуск заново",
                "The Spotify installation changed. Review it again",
            ),
            Self::GrantLimit => (
                "Достигнут лимит временных разрешений Flow",
                "The temporary Flow permission limit was reached",
            ),
            Self::LaunchFailed => ("Не удалось запустить Spotify", "Could not start Spotify"),
        };
        crate::i18n::select(ru, en)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Status {
    #[default]
    Idle,
    Pending,
    Started,
    Skipped,
    Failed(Unavailable),
}

impl Status {
    pub(crate) fn message(self) -> Option<&'static str> {
        let (ru, en) = match self {
            Self::Idle => return None,
            Self::Pending => (
                "Подготавливаем запуск Spotify",
                "Preparing to start Spotify",
            ),
            Self::Started => ("Spotify запущен", "Spotify started"),
            Self::Skipped => (
                "Повторный запуск Spotify пропущен",
                "Duplicate Spotify launch skipped",
            ),
            Self::Failed(error) => return Some(error.message()),
        };
        Some(crate::i18n::select(ru, en))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Outcome {
    Ignored,
    Armed,
    NotApproved,
    Skipped,
    Queued,
    Failed,
}

struct Prepared {
    identity: Identity,
    file: Option<File>,
}

fn trusted(metadata: &Metadata, owner: u32) -> bool {
    metadata.uid() == owner && metadata.mode() & 0o6022 == 0
}

fn has_elf_header(bytes: &[u8; 20]) -> bool {
    matches!(&bytes[..4], b"\x7fELF")
        && matches!(bytes[4], 1 | 2)
        && match bytes[5] {
            1 => matches!(u16::from_le_bytes([bytes[16], bytes[17]]), 2 | 3),
            2 => matches!(u16::from_be_bytes([bytes[16], bytes[17]]), 2 | 3),
            _ => false,
        }
}

fn probe_path(native: Native, path: &Path, owner: u32) -> Result<Prepared, Unavailable> {
    let bad = Unavailable::UntrustedInstallation;
    let lookup = |err: io::Error| {
        if err.kind() == io::ErrorKind::NotFound {
            Unavailable::NotInstalled
        } else {
            bad
        }
    };
    let metadata = path.symlink_metadata().map_err(lookup)?;
    if !metadata.is_file() || !trusted(&metadata, owner) || metadata.mode() & 0o100 == 0 {
        return Err(bad);
    }
    for parent in path.ancestors().skip(1) {
        let metadata = parent.symlink_metadata().map_err(|_| bad)?;
        if !metadata.is_dir() || !trusted(&metadata, owner) {
            return Err(bad);
        }
    }
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| bad)?;
    let binary = Stamp::at(&metadata);
    if Stamp::at(&file.metadata().map_err(|_| bad)?) != binary {
        return Err(bad);
    }
    let mut header = [0; 20];
    if file.read_exact(&mut header).is_err() || !has_elf_header(&header) {
        // A system script/wrapper is not the fixed executable under review.
        return Err(Unavailable::NotInstalled);
    }

    // Arch-style native Spotify uses $ORIGIN for its bundled Chromium library. A
    // writable library beside a signed-looking executable is still unsafe. The
    // directory and this known library must be root-owned and non-writable.
    let bundled_lib = if native == Native::Opt {
        let parent = path.parent().ok_or(bad)?;
        let metadata = parent
            .join("libcef.so")
            .symlink_metadata()
            .map_err(|_| bad)?;
        if !metadata.is_file() || !trusted(&metadata, owner) {
            return Err(bad);
        }
        Some(Stamp::at(&metadata))
    } else {
        None
    };
    Ok(Prepared {
        identity: Identity {
            native,
            binary,
            bundled_lib,
        },
        file: Some(file),
    })
}

#[derive(Clone)]
enum Launcher {
    System,
    #[cfg(test)]
    Fake(Arc<tests::Fake>),
}

impl Launcher {
    fn probe(&self) -> Result<Prepared, Unavailable> {
        match self {
            Self::System => {
                let mut denied = Unavailable::NotInstalled;
                for native in Native::CANDIDATES {
                    match probe_path(native, Path::new(native.program()), 0) {
                        Ok(ready) => return Ok(ready),
                        Err(Unavailable::NotInstalled) => {}
                        Err(reason) => denied = reason,
                    }
                }
                Err(denied)
            }
            #[cfg(test)]
            Self::Fake(fake) => fake.probe(),
        }
    }

    fn spawn(&self, prepared: Prepared) -> Result<Option<Child>, Unavailable> {
        match self {
            Self::System => spawn_native(prepared).map(Some),
            #[cfg(test)]
            Self::Fake(fake) => fake.spawn(prepared.identity).map(|()| None),
        }
    }
}

// System-only execution; tests inject Fake and never invoke this function.
fn spawn_native(prepared: Prepared) -> Result<Child, Unavailable> {
    let file = prepared.file.ok_or(Unavailable::UntrustedInstallation)?;
    if Stamp::at(&file.metadata().map_err(|_| Unavailable::BackendChanged)?)
        != prepared.identity.binary
    {
        return Err(Unavailable::BackendChanged);
    }
    let native = prepared.identity.native;
    // The fd remains open through Command::spawn's exec handshake. The kernel
    // resolves this path before closing CLOEXEC descriptors. Never exec a
    // mutable pathname; arg0 still names the reviewed program for its helpers.
    let mut cmd = Command::new(format!("/proc/self/fd/{}", file.as_raw_fd()));
    cmd.arg0(native.program())
        .args(native.argv())
        .current_dir("/")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in [
        "HOME",
        "USER",
        "LOGNAME",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "XDG_RUNTIME_DIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "DBUS_SESSION_BUS_ADDRESS",
        "PIPEWIRE_RUNTIME_DIR",
        "PULSE_SERVER",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    // SAFETY: only Linux process, fd and signal-mask syscalls after fork.
    // No privilege gains, and non-stdio fds never leak Hikari handles to the app.
    unsafe {
        cmd.pre_exec(|| {
            if libc::prctl(
                libc::PR_SET_NO_NEW_PRIVS,
                1 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            if libc::syscall(
                libc::SYS_close_range,
                3u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            let mut mask: libc::sigset_t = std::mem::zeroed();
            if libc::sigemptyset(&mut mask) != 0
                || libc::sigprocmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut()) != 0
                || libc::setsid() < 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd.spawn().map_err(|_| Unavailable::LaunchFailed)
}

#[derive(Default)]
struct Runtime {
    status: Status,
    pending: bool,
    child: Option<Child>,
}

impl Runtime {
    fn poll(&mut self) {
        if self
            .child
            .as_mut()
            .is_some_and(|child| !matches!(child.try_wait(), Ok(None)))
        {
            self.child = None;
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // If Hikari replaces its State but stays alive, reap our own child.
            // Never interrupt or otherwise manage the player.
            let _ = std::thread::Builder::new()
                .name("hikari-flow-spotify-reap".into())
                .spawn(move || {
                    let _ = child.wait();
                });
        }
    }
}

struct Grant {
    review: Review,
    valid: Arc<AtomicBool>,
    armed: bool,
    pending: Option<Arc<AtomicU8>>,
}

impl Grant {
    fn cancel(&mut self) {
        if let Some(permit) = self.pending.take() {
            // A committed exec isn't cancelled or undone. Everything before
            // that atomic commit can still be invalidated by an edit/disable.
            let _ = permit.compare_exchange(READY, CANCELLED, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    fn revoke(&mut self) {
        self.cancel();
        self.valid.store(false, Ordering::Release);
    }
}

pub(crate) struct Gateway {
    launcher: Launcher,
    grants: BTreeMap<(u32, u32), Grant>,
    runtime: Arc<Mutex<Runtime>>,
    cooldown: Option<Instant>,
}

impl Gateway {
    pub(crate) fn system() -> Self {
        Self::new(Launcher::System)
    }

    fn new(launcher: Launcher) -> Self {
        Self {
            launcher,
            grants: BTreeMap::new(),
            runtime: Arc::default(),
            cooldown: None,
        }
    }

    pub(crate) fn review(&self, key: Key) -> Result<Review, Unavailable> {
        if !key.valid() {
            return Err(Unavailable::InvalidRevision);
        }
        let identity = self.launcher.probe()?.identity;
        Ok(Review { key, identity })
    }

    pub(crate) fn approve(&mut self, key: Key, review: &Review) -> Result<(), Unavailable> {
        if key != review.key || !key.valid() {
            return Err(Unavailable::InvalidRevision);
        }
        let actual = self.review(key).map_err(|_| Unavailable::BackendChanged)?;
        if actual != *review {
            return Err(Unavailable::BackendChanged);
        }
        let location = key.location();
        if self.grants.len() == GRANT_LIMIT && !self.grants.contains_key(&location) {
            return Err(Unavailable::GrantLimit);
        }
        if let Some(mut old) = self.grants.remove(&location) {
            old.revoke();
        }
        self.grants.insert(
            location,
            Grant {
                review: actual,
                valid: Arc::new(AtomicBool::new(true)),
                armed: false,
                pending: None,
            },
        );
        Ok(())
    }

    pub(crate) fn approved(&self, key: Key) -> bool {
        self.grants
            .get(&key.location())
            .is_some_and(|grant| grant.review.key == key && grant.valid.load(Ordering::Acquire))
    }

    pub(crate) fn revoke_rule(&mut self, rule: u32) {
        self.grants.retain(|(id, _), grant| {
            if rule == *id {
                grant.revoke();
                false
            } else {
                true
            }
        });
    }

    pub(crate) fn revoke_all(&mut self) {
        self.grants.values_mut().for_each(Grant::revoke);
        self.grants.clear();
    }

    /// Suspend one-shot intent, not the user's saved approval. Call immediately
    /// on real lock or config Test entry so a pending job can't commit later.
    pub(crate) fn suspend_pending(&mut self) {
        for grant in self.grants.values_mut() {
            grant.cancel();
            grant.armed = false;
        }
    }

    pub(crate) fn status(&self) -> Status {
        self.runtime.lock().unwrap().status
    }

    /// The normal Hikari tick can reap an exited child with waitpid(WNOHANG),
    /// even if there are no enabled Flow rules. No watcher runs for its lifetime.
    pub(crate) fn poll(&self) {
        self.runtime.lock().unwrap().poll();
    }

    pub(crate) fn update(&mut self, key: Key, level: Option<bool>, now: Instant) -> Outcome {
        let Some(grant) = self.grants.get_mut(&key.location()) else {
            return Outcome::NotApproved;
        };
        if grant.review.key != key || !grant.valid.load(Ordering::Acquire) {
            return Outcome::NotApproved;
        }
        match level {
            Some(false) => {
                grant.cancel();
                grant.armed = true;
                return Outcome::Armed;
            }
            None => {
                grant.cancel();
                grant.armed = false;
                return Outcome::Ignored;
            }
            Some(true) if !std::mem::take(&mut grant.armed) => return Outcome::Ignored,
            Some(true) => {}
        }

        {
            let mut runtime = self.runtime.lock().unwrap();
            runtime.poll();
            if runtime.pending
                || runtime.child.is_some()
                || self
                    .cooldown
                    .is_some_and(|last| now.saturating_duration_since(last) < COOLDOWN)
            {
                if !runtime.pending {
                    runtime.status = Status::Skipped;
                }
                return Outcome::Skipped;
            }
            runtime.pending = true;
            runtime.status = Status::Pending;
        }
        self.cooldown = Some(now);
        let permit = Arc::new(AtomicU8::new(READY));
        grant.pending = Some(Arc::clone(&permit));
        let valid = Arc::clone(&grant.valid);
        let expected = grant.review.identity;
        let runtime = Arc::clone(&self.runtime);
        let launcher = self.launcher.clone();
        let handle = std::thread::Builder::new()
            .name("hikari-flow-spotify".into())
            .spawn(move || {
                // All filesystem inspection and spawn work here is off the UI
                // thread. Before exec, atomically consume this specific ticket.
                let acquired = if permit.load(Ordering::Acquire) == READY {
                    launcher
                        .probe()
                        .ok()
                        .filter(|ready| ready.identity == expected)
                } else {
                    None
                };
                let result = if permit
                    .compare_exchange(READY, STARTING, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    Some(match acquired {
                        Some(ready) => launcher.spawn(ready),
                        None => Err(Unavailable::BackendChanged),
                    })
                } else {
                    None
                };
                if matches!(result, Some(Err(Unavailable::BackendChanged))) {
                    valid.store(false, Ordering::Release);
                }
                let mut runtime = runtime.lock().unwrap();
                runtime.pending = false;
                runtime.status = match result {
                    None => Status::Idle,
                    Some(Ok(child)) => {
                        runtime.child = child;
                        Status::Started
                    }
                    Some(Err(error)) => Status::Failed(error),
                };
            });
        if handle.is_err() {
            grant.cancel();
            let mut runtime = self.runtime.lock().unwrap();
            runtime.pending = false;
            runtime.status = Status::Failed(Unavailable::LaunchFailed);
            Outcome::Failed
        } else {
            Outcome::Queued
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.revoke_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver, SyncSender};

    type ProbeBarrier = (SyncSender<()>, Receiver<()>);

    pub(super) struct Fake {
        backend: Mutex<Result<Identity, Unavailable>>,
        calls: Mutex<Vec<Identity>>,
        pause: Mutex<Option<ProbeBarrier>>,
        fail_spawn: AtomicBool,
    }

    fn identity(inode: u64) -> Identity {
        Identity {
            native: Native::Opt,
            binary: Stamp {
                dev: 1,
                inode,
                size: 1337,
                changed_at: (2, 0),
                mode: 0o100555,
                uid: 0,
            },
            bundled_lib: None,
        }
    }

    impl Fake {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                backend: Mutex::new(Ok(identity(2))),
                calls: Mutex::default(),
                pause: Mutex::default(),
                fail_spawn: AtomicBool::new(false),
            })
        }

        pub(super) fn probe(&self) -> Result<Prepared, Unavailable> {
            if let Some((started, released)) = self.pause.lock().unwrap().take() {
                started.send(()).unwrap();
                released.recv_timeout(Duration::from_secs(2)).unwrap();
            }
            Ok(Prepared {
                identity: (*self.backend.lock().unwrap())?,
                file: None,
            })
        }

        pub(super) fn spawn(&self, identity: Identity) -> Result<(), Unavailable> {
            self.calls.lock().unwrap().push(identity);
            if self.fail_spawn.load(Ordering::Acquire) {
                Err(Unavailable::LaunchFailed)
            } else {
                Ok(())
            }
        }

        fn pause_next_probe(&self) -> (Receiver<()>, SyncSender<()>) {
            let (start_tx, start_rx) = mpsc::sync_channel(0);
            let (resume_tx, resume_rx) = mpsc::sync_channel(0);
            *self.pause.lock().unwrap() = Some((start_tx, resume_rx));
            (start_rx, resume_tx)
        }
    }

    fn fixture() -> (Arc<Fake>, Gateway, Key) {
        let fake = Fake::new();
        let launch = Gateway::new(Launcher::Fake(Arc::clone(&fake)));
        let key = Key {
            rule: 4,
            node: 5,
            revision: 6,
        };
        (fake, launch, key)
    }

    fn approve(launch: &mut Gateway, key: Key) {
        let review = launch.review(key).unwrap();
        launch.approve(key, &review).unwrap();
    }

    fn wait_status(launch: &Gateway, expected: Status) {
        let start = Instant::now();
        while launch.status() != expected {
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "{:?} != {:?}",
                launch.status(),
                expected
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn exact_review_binds_all_fields_and_fixed_argv_without_spawning() {
        let (fake, mut launch, key) = fixture();
        let review = launch.review(key).unwrap();
        assert_eq!(review.key(), key);
        assert_eq!(review.program(), "/opt/spotify/spotify");
        assert!(review.argv().is_empty());
        for wrong in [
            Key { rule: 1, ..key },
            Key { node: 2, ..key },
            Key {
                revision: key.revision + 1,
                ..key
            },
        ] {
            assert_eq!(
                launch.approve(wrong, &review),
                Err(Unavailable::InvalidRevision)
            );
            assert!(!launch.approved(wrong));
        }
        launch.approve(key, &review).unwrap();
        assert!(launch.approved(key));
        assert!(fake.calls.lock().unwrap().is_empty());

        // Reopening, a replacement gateway after restart, or a new ID from an import,
        // never carries across an in-memory approval.
        let new = Gateway::new(Launcher::Fake(Arc::clone(&fake)));
        assert!(!new.approved(key));
        assert!(!launch.approved(Key { rule: 42, ..key }));
        launch.revoke_rule(key.rule);
        assert!(!launch.approved(key));
    }

    #[test]
    fn needs_a_fresh_contiguous_known_rising_edge_and_consumes_duplicates() {
        let (fake, mut launch, key) = fixture();
        let t = Instant::now();
        assert_eq!(launch.update(key, Some(true), t), Outcome::NotApproved);
        approve(&mut launch, key);
        assert_eq!(launch.update(key, Some(true), t), Outcome::Ignored);
        assert_eq!(launch.update(key, Some(false), t), Outcome::Armed);
        assert_eq!(launch.update(key, None, t), Outcome::Ignored);
        assert_eq!(launch.update(key, Some(true), t), Outcome::Ignored);
        assert!(fake.calls.lock().unwrap().is_empty());

        assert_eq!(launch.update(key, Some(false), t), Outcome::Armed);
        assert_eq!(launch.update(key, Some(true), t), Outcome::Queued);
        for _ in 0..10 {
            assert_eq!(launch.update(key, Some(true), t), Outcome::Ignored);
        }
        wait_status(&launch, Status::Started);
        assert_eq!(&*fake.calls.lock().unwrap(), &[identity(2)]);
        let other = Key {
            rule: key.rule + 1,
            ..key
        };
        approve(&mut launch, other);
        launch.update(other, Some(false), t);
        assert_eq!(launch.update(other, Some(true), t), Outcome::Skipped);
        let after = t + COOLDOWN;
        assert_eq!(launch.update(other, Some(true), after), Outcome::Ignored);
        assert_eq!(launch.update(other, Some(false), after), Outcome::Armed);
        assert_eq!(launch.update(other, Some(true), after), Outcome::Queued);
        wait_status(&launch, Status::Started);
        assert_eq!(fake.calls.lock().unwrap().len(), 2);
    }

    #[test]
    fn edits_and_manual_disarm_cancel_before_worker_commit() {
        for cancellation in [Some(false), None, Some(true)] {
            let (fake, mut launch, key) = fixture();
            approve(&mut launch, key);
            let t = Instant::now();
            let (started, release) = fake.pause_next_probe();
            launch.update(key, Some(false), t);
            assert_eq!(launch.update(key, Some(true), t), Outcome::Queued);
            started.recv_timeout(Duration::from_secs(1)).unwrap();
            if cancellation == Some(true) {
                launch.revoke_all();
                assert!(!launch.approved(key));
            } else {
                launch.update(key, cancellation, t);
            }
            release.send(()).unwrap();
            wait_status(&launch, Status::Idle);
            assert!(fake.calls.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn suspension_cancels_pending_and_disarms_without_revoking() {
        let (fake, mut launch, first) = fixture();
        let other = Key {
            rule: first.rule + 1,
            ..first
        };
        approve(&mut launch, first);
        approve(&mut launch, other);
        let t = Instant::now();
        let (started, release) = fake.pause_next_probe();
        assert_eq!(launch.update(first, Some(false), t), Outcome::Armed);
        assert_eq!(launch.update(other, Some(false), t), Outcome::Armed);
        assert_eq!(launch.update(first, Some(true), t), Outcome::Queued);
        started.recv_timeout(Duration::from_secs(1)).unwrap();

        // Test/lock enters while the worker is preparing this exact launch.
        launch.suspend_pending();
        assert!(launch.approved(first));
        assert!(launch.approved(other));
        release.send(()).unwrap();
        wait_status(&launch, Status::Idle);
        assert!(fake.calls.lock().unwrap().is_empty());

        // The trigger stayed positive through Test/lock: even after cooldown it
        // does not launch. A new known false and rising edge are both necessary.
        let after = t + COOLDOWN;
        assert_eq!(launch.update(first, Some(true), after), Outcome::Ignored);
        assert_eq!(launch.update(other, Some(true), after), Outcome::Ignored);
        assert_eq!(launch.update(first, Some(false), after), Outcome::Armed);
        assert_eq!(launch.update(first, Some(true), after), Outcome::Queued);
        wait_status(&launch, Status::Started);
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn replacement_during_review_or_after_grant_never_uses_old_identity() {
        let (fake, mut launch, key) = fixture();
        let review = launch.review(key).unwrap();
        *fake.backend.lock().unwrap() = Ok(identity(3));
        assert_eq!(
            launch.approve(key, &review),
            Err(Unavailable::BackendChanged)
        );
        assert!(!launch.approved(key));
        approve(&mut launch, key);

        *fake.backend.lock().unwrap() = Ok(identity(4));
        let t = Instant::now();
        launch.update(key, Some(false), t);
        assert_eq!(launch.update(key, Some(true), t), Outcome::Queued);
        wait_status(&launch, Status::Failed(Unavailable::BackendChanged));
        assert!(!launch.approved(key));
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn unsupported_backend_and_failed_launch_are_visible_without_automatic_retry() {
        let (fake, mut launch, key) = fixture();
        *fake.backend.lock().unwrap() = Err(Unavailable::UntrustedInstallation);
        assert_eq!(launch.review(key), Err(Unavailable::UntrustedInstallation));
        assert!(!launch.approved(key));
        *fake.backend.lock().unwrap() = Ok(identity(2));
        approve(&mut launch, key);
        fake.fail_spawn.store(true, Ordering::Release);
        let t = Instant::now();
        launch.update(key, Some(false), t);
        assert_eq!(launch.update(key, Some(true), t), Outcome::Queued);
        wait_status(&launch, Status::Failed(Unavailable::LaunchFailed));
        let after = t + COOLDOWN;
        assert_eq!(launch.update(key, Some(true), after), Outcome::Ignored);
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn elf_only_and_no_launch_before_explicit_approval() {
        let mut header = [0; 20];
        header[..13].copy_from_slice(b"#!/bin/bash\n ");
        assert!(!has_elf_header(&header));
        header[..6].copy_from_slice(b"\x7fELF\x02\x01");
        header[16..18].copy_from_slice(&3u16.to_le_bytes());
        assert!(has_elf_header(&header));
        header[16..18].copy_from_slice(&1u16.to_le_bytes());
        assert!(!has_elf_header(&header));
        assert_eq!(
            Native::CANDIDATES.map(Native::program),
            ["/usr/bin/spotify", "/opt/spotify/spotify"]
        );
        let (fake, launch, mut key) = fixture();
        key.revision = 0;
        assert_eq!(launch.review(key), Err(Unavailable::InvalidRevision));
        let system = Gateway::system(); // construction does not touch the system backend
        assert_eq!(system.status(), Status::Idle);
        assert!(fake.calls.lock().unwrap().is_empty());
    }
}
