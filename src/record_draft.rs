// Черновики записи: только собственная закрытая папка, никаких поисков по папкам пользователя.
use crate::app::{App, Msg, SKind};
use crate::record::Error;
use crate::record_opts::Format;
use serde::{Deserialize, Serialize};
use std::ffi::{CString, OsStr};
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const PREFIX: &str = "draft-";
const DATA: &str = "video";
const META: &str = "info.json";
const MAX_NOTES: usize = 8;
const BAD: Error = Error::DraftInvalid;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Spec {
    pub format: Format,
    pub width: i32,
    pub height: i32,
    pub fps: u8,
}

#[derive(Serialize, Deserialize)]
struct Info {
    version: u8,
    spec: Spec,
    at: u64,
    // Готовое имя не зависит от того, когда файл восстановили, или от смены часового пояса.
    // У черновиков первого формата этого поля может не быть.
    #[serde(default)]
    local_start: Option<String>,
    destination: Vec<u8>,
    dest_key: (u64, u64),
    data_key: (u64, u64),
}

#[derive(Clone)]
pub struct Notice {
    id: String,
    format: Format,
    at: u64,
}

pub enum Action {
    Open(PathBuf),
    Deleted,
    Failed(Error),
}

fn key(m: &Metadata) -> (u64, u64) {
    (m.dev(), m.ino())
}

fn invalid() -> io::Error {
    io::Error::other("invalid recording draft")
}

fn uid() -> u32 {
    unsafe { libc::geteuid() }
}

fn fd_path(f: &File) -> PathBuf {
    format!("/proc/self/fd/{}", f.as_raw_fd()).into()
}

fn directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn private_dir(path: &Path) -> io::Result<File> {
    let dir = directory(path)?;
    let m = dir.metadata()?;
    if m.uid() != uid() || m.mode() & 0o777 != 0o700 {
        return Err(invalid());
    }
    Ok(dir)
}

fn root(create: bool) -> io::Result<File> {
    let path = hikari_px::paths::state_dir().join("record-drafts");
    if create {
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
    }
    private_dir(&path)
}

fn spool(dest: &File, create: bool) -> io::Result<File> {
    let path = fd_path(dest).join(".hikari-record-drafts");
    if create {
        match DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => dest.sync_all()?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
    }
    private_dir(&path)
}

fn valid_id(id: &str) -> bool {
    id.strip_prefix(PREFIX)
        .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn owned_file(m: &Metadata, nlink: u64) -> bool {
    m.is_file() && m.uid() == uid() && m.mode() & 0o777 == 0o600 && m.nlink() == nlink
}

fn new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

fn open_file(path: &Path) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !owned_file(&f.metadata()?, 1) {
        return Err(invalid());
    }
    Ok(f)
}

fn lock(f: &File) -> io::Result<()> {
    // Один open-file-description держат рабочая нить и кодировщик. Даже если
    // шелл упал, другой экземпляр не увидит доступный черновик до смерти детей.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) struct Draft {
    store: File,
    spool: Option<File>,
    dir: File,
    id: String,
    pub file: File,
    meta_key: (u64, u64),
    info: Info,
}

impl Draft {
    pub(super) fn create(destination: &Path, spec: Spec) -> Result<Self, Error> {
        let store = root(true).map_err(|_| Error::File)?;
        Self::create_in(store, destination, spec, true).map_err(|_| Error::File)
    }

    fn create_in(store: File, destination: &Path, spec: Spec, force_spool: bool) -> io::Result<Self> {
            // Отклонить недоступную папку, прежде чем запускать запись.
            // Проверочный файл без имени или удаляется сразу — кадров в нём нет.
            let dest = directory(destination)?;
            let probe = tempfile::tempfile_in(fd_path(&dest))?;
            drop(probe);

            let external = force_spool || store.metadata()?.dev() != dest.metadata()?.dev();
            let spool = external.then(|| spool(&dest, true)).transpose()?;
            let temp = tempfile::Builder::new()
                .prefix(PREFIX)
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(fd_path(&store))?;
            let dir = private_dir(temp.path())?;
            let id = temp
                .path()
                .file_name()
                .and_then(OsStr::to_str)
                .filter(|s| valid_id(s))
                .ok_or_else(invalid)?
                .to_owned();
            let base = fd_path(&dir);
            let pending = spool.as_ref().map(|sp| tempfile::NamedTempFile::new_in(fd_path(sp))).transpose()?;
            let file = match &pending {
                Some(t) => t.as_file().try_clone()?,
                None => new_file(&base.join(DATA))?,
            };
            lock(&file)?;
            let at = unix_ms();
            let info = Info {
                version: if external { 2 } else { 1 },
                spec,
                at,
                local_start: Some(local_stamp(at)),
                destination: destination.as_os_str().as_bytes().into(),
                dest_key: key(&dest.metadata()?),
                data_key: key(&file.metadata()?),
            };
            let mut meta = new_file(&base.join(META))?;
            serde_json::to_writer(&mut meta, &info)?;
            meta.flush()?;
            meta.sync_all()?;
            if let (Some(t), Some(sp)) = (pending, &spool) {
                t.persist_noclobber(fd_path(sp).join(&id)).map_err(|e| e.error)?;
                sp.sync_all()?;
            }
            dir.sync_all()?;
            store.sync_all()?;
            let meta_key = key(&meta.metadata()?);
            // После регистрации незавершённый файл переживёт ошибку кодировщика и выход.
            let _ = temp.keep();
            Ok(Self {
                store, spool,
                dir,
                id,
                file,
                meta_key,
                info,
            })
    }

    fn open(store: File, id: &str) -> io::Result<Self> {
        if !valid_id(id) {
            return Err(invalid());
        }
        let dir = private_dir(&fd_path(&store).join(id))?;
        let base = fd_path(&dir);
        let meta = open_file(&base.join(META))?;
        let meta_key = key(&meta.metadata()?);
        let info: Info = serde_json::from_reader(meta.take(32_768))?;
        let spool = match info.version {
            1 => None,
            2 => {
                let path = PathBuf::from(std::ffi::OsString::from_vec(info.destination.clone()));
                if !path.is_absolute() { return Err(invalid()); }
                let dest = directory(&path)?;
                if key(&dest.metadata()?) != info.dest_key { return Err(invalid()); }
                Some(spool(&dest, false)?)
            }
            _ => return Err(invalid()),
        };
        let path = spool.as_ref().map_or_else(|| base.join(DATA), |s| fd_path(s).join(id));
        let file = open_file(&path)?;
        lock(&file)?;
        if info.data_key != key(&file.metadata()?)
            || !(2..=8192).contains(&info.spec.width)
            || !(2..=8192).contains(&info.spec.height)
            || !matches!(info.spec.fps, 30 | 60)
        {
            return Err(invalid());
        }
        Ok(Self {
            store, spool,
            dir,
            id: id.into(),
            file,
            meta_key,
            info,
        })
    }

    fn data_path(&self) -> PathBuf {
        self.spool.as_ref().map_or_else(|| fd_path(&self.dir).join(DATA), |s| fd_path(s).join(&self.id))
    }

    fn path(&self) -> PathBuf {
        PathBuf::from(std::ffi::OsString::from_vec(self.info.destination.clone()))
    }

    /// Проверить ссылки перед удалением/публикацией; никогда не обходить симлинки.
    fn own_names(&self, nlink: u64) -> io::Result<(PathBuf, PathBuf)> {
        let d = fd_path(&self.store).join(&self.id);
        let dm = fs::symlink_metadata(&d)?;
        if !dm.is_dir() || key(&dm) != key(&self.dir.metadata()?) {
            return Err(invalid());
        }
        let base = fd_path(&self.dir);
        for (path, inode, links) in [(self.data_path(), self.info.data_key, nlink), (base.join(META), self.meta_key, 1)] {
            let m = fs::symlink_metadata(path)?;
            if !owned_file(&m, links) || key(&m) != inode {
                return Err(invalid());
            }
        }
        Ok((d, base))
    }

    fn remove(&self, nlink: u64) -> io::Result<()> {
        let (d, base) = self.own_names(nlink)?;
        // Не рекурсивно: даже при подмене между проверками чужие файлы не стираем.
        fs::remove_file(self.data_path())?;
        if let Some(sp) = &self.spool { sp.sync_all()?; }
        fs::remove_file(base.join(META))?;
        fs::remove_dir(d)?;
        self.store.sync_all()
    }

    pub(super) fn discard_empty(&self) {
        if self.file.metadata().is_ok_and(|m| m.len() == 0) {
            let _ = self.remove(1);
        }
    }

    fn publish(&self, recover: bool, cancelled: &impl Fn() -> bool) -> Result<PathBuf, Error> {
        self.own_names(1).map_err(|_| BAD)?;
        if cancelled() {
            return Err(Error::Changed);
        }
        let src = &self.file;
        let spec = self.info.spec;
        let fmt = spec.format;
        if !crate::record_encode::valid_file(src, spec, cancelled)? {
            return Err(if recover { BAD } else { Error::Encoder });
        }
        let dest_path = self.path();
        if !dest_path.is_absolute() {
            return Err(Error::File);
        }
        let dest = directory(&dest_path).map_err(|_| Error::File)?;
        if key(&dest.metadata().map_err(|_| Error::File)?) != self.info.dest_key {
            // Папка перемещена, отключён диск или директория подменена.
            return Err(Error::File);
        }
        let stamp = self
            .info
            .local_start
            .as_deref()
            .and_then(normalize_stamp)
            .unwrap_or_else(|| local_stamp(self.info.at));

        if !recover && fmt != Format::Mp4 {
            // Для обычных WebM/MKV на том же FS не копируем всё видео.
            src.sync_all().map_err(|_| Error::File)?;
            if cancelled() {
                return Err(Error::Changed);
            }
            match publish_with_name(&stamp, fmt, |na| link_fd(src, &dest, na)) {
                Ok(name) => {
                    let _ = dest.sync_all();
                    let _ = self.remove(2);
                    return Ok(dest_path.join(name));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(Error::File),
                Err(_) => (), // разные FS или запрет hardlink — публикуем через временный файл
            }
        }

        let staging = Staging::new(&dest)?;
        if recover || fmt == Format::Mp4 {
            if !crate::proc::which("ffmpeg") {
                return Err(Error::DraftTool);
            }
            crate::record_encode::remux(src, staging.file(), fmt, recover, cancelled)?;
            if !crate::record_encode::valid_file(staging.file(), spec, cancelled)? {
                return Err(if recover { BAD } else { Error::Encoder });
            }
            if recover { crate::record_encode::decodes(staging.file(), cancelled)?; }
        } else {
            // Файл уже прошёл проверку контейнера; сохраняем без перекодировки.
            let mut src = src;
            let mut out = staging.file();
            src.seek(SeekFrom::Start(0)).map_err(|_| Error::File)?;
            let mut buf = vec![0u8; 1024 * 1024];
            loop {
                if cancelled() {
                    return Err(Error::Changed);
                }
                let n = src.read(&mut buf).map_err(|_| Error::File)?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n]).map_err(|_| Error::File)?;
            }
        }
        staging.file().sync_all().map_err(|_| Error::File)?;
        if cancelled() {
            return Err(Error::Changed);
        }
        let name = staging.publish(&dest, &stamp, fmt)?;
        let _ = dest.sync_all();
        let _ = self.remove(1);
        Ok(dest_path.join(name))
    }

    pub(super) fn save(&self, cancelled: &impl Fn() -> bool) -> Result<PathBuf, Error> {
        self.publish(false, cancelled)
    }
}

fn local_stamp(at: u64) -> String {
    let t = hikari_px::time::local_tm((at / 1000) as i64);
    format!(
        "{:02}-{:02}-{:02} {:02}-{:02}-{:02}",
        t.day,
        t.mon,
        t.year.rem_euclid(100),
        t.hour,
        t.min,
        t.sec
    )
}

fn normalize_stamp(s: &str) -> Option<String> {
    if s.len() != 17
        || !s.bytes().enumerate().all(|(i, b)| match i {
            // Черновики промежуточного формата с дефисом сохраняют тот же местный штамп.
            8 => matches!(b, b' ' | b'-'),
            2 | 5 | 11 | 14 => b == b'-',
            _ => b.is_ascii_digit(),
        })
    {
        return None;
    }
    Some(format!("{} {}", &s[..8], &s[9..]))
}

/// Проверка существования не предшествует публикации: linkat/persist_noclobber
/// выбирают победителя атомарно, в том числе если сохраняют два сеанса.
fn publish_with_name(
    stamp: &str,
    fmt: Format,
    mut publish: impl FnMut(&str) -> io::Result<()>,
) -> io::Result<String> {
    for n in 1..=10_000 {
        let name = if n == 1 {
            format!("Hikari-{stamp}.{}", fmt.key())
        } else {
            format!("Hikari-{stamp} ({n}).{}", fmt.key())
        };
        match publish(&name) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// linkat follows only the procfd link (which denotes our opened file), never the destination.
fn link_fd(file: &File, dir: &File, name: &str) -> io::Result<()> {
    let src = CString::new(fd_path(file).as_os_str().as_bytes())?;
    let dst = CString::new(name)?;
    let n = unsafe {
        libc::linkat(
            libc::AT_FDCWD,
            src.as_ptr(),
            dir.as_raw_fd(),
            dst.as_ptr(),
            libc::AT_SYMLINK_FOLLOW,
        )
    };
    if n == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

enum Staging {
    Unnamed(File),
    Legacy(tempfile::NamedTempFile),
}

impl Staging {
    fn new(dir: &File) -> Result<Self, Error> {
        let path =
            CString::new(fd_path(dir).join(".").as_os_str().as_bytes()).map_err(|_| Error::File)?;
        let fd = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd >= 0 {
            use std::os::fd::FromRawFd;
            return Ok(Self::Unnamed(unsafe { File::from_raw_fd(fd) }));
        }
        // FAT/сетевые FS могут не иметь O_TMPFILE. Как и раньше, создаём закрытый временный
        // файл в той же папке. Обычная ошибка убирает его; SIGKILL не трогает исходный черновик.
        tempfile::Builder::new()
            .prefix(".hikari-publish-")
            .tempfile_in(fd_path(dir))
            .map(Self::Legacy)
            .map_err(|_| Error::File)
    }
    fn file(&self) -> &File {
        match self {
            Self::Unnamed(f) => f,
            Self::Legacy(f) => f.as_file(),
        }
    }
    fn publish(self, dir: &File, stamp: &str, fmt: Format) -> Result<String, Error> {
        match self {
            Self::Unnamed(f) => publish_with_name(stamp, fmt, |name| link_fd(&f, dir, name)),
            Self::Legacy(f) => {
                let mut temp = Some(f);
                publish_with_name(stamp, fmt, |name| {
                    let f = temp.take().ok_or_else(invalid)?;
                    match f.persist_noclobber(fd_path(dir).join(name)) {
                        Ok(_) => Ok(()),
                        Err(e) => {
                            temp = Some(e.file);
                            Err(e.error)
                        }
                    }
                })
            }
        }
        .map_err(|_| Error::File)
    }
}

fn list() -> Vec<Notice> {
    let Ok(store) = root(false) else {
        return vec![];
    };
    let Ok(entries) = fs::read_dir(fd_path(&store)) else {
        return vec![];
    };
    let mut found = Vec::new();
    for e in entries.flatten() {
        let Ok(id) = e.file_name().into_string() else {
            continue;
        };
        let Ok(parent) = store.try_clone() else {
            break;
        };
        let Ok(d) = Draft::open(parent, &id) else {
            continue;
        };
        if d.file.metadata().is_ok_and(|m| m.len() > 0) {
            found.push(Notice {
                id,
                format: d.info.spec.format,
                at: d.info.at,
            });
        }
    }
    found.sort_unstable_by_key(|n| std::cmp::Reverse(n.at));
    found
}

fn perform(id: &str, recover: bool) -> Action {
    let d = match root(false).and_then(|store| Draft::open(store, id)) {
        Ok(d) => d,
        Err(_) => return Action::Failed(Error::DraftUnavailable),
    };
    if recover {
        if !crate::proc::which("ffmpeg") || !crate::proc::which("ffprobe") {
            return Action::Failed(Error::DraftTool);
        }
        match d.publish(true, &|| false) {
            Ok(p) => Action::Open(p),
            Err(e) => Action::Failed(e),
        }
    } else {
        match d.remove(1) {
            Ok(()) => Action::Deleted,
            Err(_) => Action::Failed(Error::DraftUnavailable),
        }
    }
}

impl App {
    pub(crate) fn record_find_drafts(&self) {
        if !crate::features::RECORD {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::RecordDrafts(list()));
        });
    }

    pub(crate) fn record_draft_notes(&mut self, found: Vec<Notice>) {
        self.st.record_drafts.retain(|note, id| self.st.record_draft_busy.contains(id)
            || self.st.notifs.history.iter().any(|n| n.id == *note));
        for n in found.into_iter().take(MAX_NOTES).rev() {
            if self.st.record_drafts.values().any(|id| id == &n.id) {
                continue;
            }
            let id = self.st.record_draft_next;
            self.st.record_draft_next = self.st.record_draft_next.saturating_add(1);
            self.st.record_drafts.insert(id, n.id);
            let date = hikari_px::time::local_tm((n.at / 1000) as i64);
            let time = hikari_px::time::hm(&date, true);
            self.on_notif(crate::dbus::Incoming {
                sender: None,
                id,
                app_key: "internal:hikari-record".into(),
                app: "hikari-record".into(),
                icon: String::new(),
                summary: crate::i18n::tr("найден черновик записи").into(),
                body: crate::tf!(
                    "Незавершённая запись {}\n{:02}.{:02} · {}",
                    "Unfinished {} recording\n{:02}.{:02} · {}",
                    n.format.key().to_uppercase(),
                    date.day,
                    date.mon,
                    time
                ),
                actions: vec![
                    (
                        "record-recover".into(),
                        crate::i18n::tr("Восстановить").into(),
                    ),
                    ("record-delete".into(), crate::i18n::tr("Удалить").into()),
                ],
                urgency: 1,
                talk: false,
                image: None,
                timeout: -1,
            });
        }
    }

    pub(crate) fn record_draft_action(&mut self, note: u32, key: &str) -> bool {
        let Some(id) = self.st.record_drafts.get(&note).cloned() else {
            return false;
        };
        // Открытие уведомления само по себе не запускает действие.
        if !matches!(key, "record-recover" | "record-delete")
            || !self.st.record_draft_busy.insert(id.clone())
        {
            return true;
        }
        let tx = self.tx.clone();
        let recover = key == "record-recover";
        std::thread::spawn(move || {
            let result = perform(&id, recover);
            let _ = tx.send(Msg::RecordDraftDone(note, id, result));
        });
        true
    }

    pub(crate) fn record_draft_done(&mut self, note: u32, id: &str, result: Action) {
        self.st.record_draft_busy.remove(id);
        if matches!(result, Action::Open(_) | Action::Deleted) {
            self.st.record_drafts.remove(&note);
            self.st.notifs.remove_many(&[note], true, false);
            self.sync_notifs();
            self.dirty_where(|k| matches!(k, SKind::Notifs(_) | SKind::Bar | SKind::Popup));
            self.record_find_drafts();
        }
        match result {
            Action::Open(p) => self.record_note(p),
            Action::Deleted => self.toast_note("черновик удалён", "другие записи не затронуты"),
            Action::Failed(e) => self.toast_note("черновик не обработан", e.label()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_spool_and_registry_reopen_both_versions() {
        let tmp = tempfile::tempdir().unwrap();
        for external in [false, true] {
            let spec = Spec { width: 40, height: 24, fps: 30, format: Format::Webm };
            let reg = tempfile::tempdir_in(tmp.path()).unwrap();
            let parent = tempfile::tempdir_in(tmp.path()).unwrap();
            let mut draft = Draft::create_in(directory(reg.path()).unwrap(), parent.path(), spec, external).unwrap();
            draft.file.write_all(b"synthetic test data").unwrap();
            let id = draft.id.clone();
            assert_eq!(reg.path().join(&id).join(DATA).exists(), !external);
            if external {
                assert!(private_dir(&parent.path().join(".hikari-record-drafts")).is_ok());
            }
            drop(draft);
            // соседний тест мог как раз запускать программу: до exec она держит копию замка
            let d = (0..100)
                .find_map(|_| match Draft::open(directory(reg.path()).unwrap(), &id) {
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        None
                    }
                    got => Some(got.unwrap()),
                })
                .expect("замок не отпустили");
            assert_eq!(fs::read(d.data_path()).unwrap(), b"synthetic test data");
            d.remove(1).unwrap();
            assert!(!reg.path().join(&id).exists());
        }
    }
    #[test]
    #[ignore = "requires local ffmpeg with libvpx/libx264"]
    fn recover_real_synthetic_containers_without_portal() {
        for fmt in [Format::Webm,Format::Mkv,Format::Mp4] {
            let root = tempfile::tempdir().unwrap();
            let dest = tempfile::tempdir().unwrap();
            let spec = Spec { width:48,height:32,fps:30,format:fmt };
            let draft = Draft::create_in(directory(root.path()).unwrap(),dest.path(),spec,true).unwrap();
            let sample = root.path().join(format!("sample.{}",fmt.key()));
            let enc = if fmt==Format::Mp4 {"libx264"} else {"libvpx"};
            let mut cmd=std::process::Command::new("ffmpeg");
            cmd.args(["-v","error","-nostdin","-f","lavfi","-i","testsrc2=size=48x32:rate=30","-frames:v","9","-c:v",enc,"-threads","1"]);
            if fmt==Format::Mp4 { cmd.args(["-movflags","empty_moov+frag_keyframe"]); }
            assert!(cmd.arg(&sample).status().unwrap().success());
            std::io::copy(&mut File::open(sample).unwrap(),&mut &draft.file).unwrap();
            let id=draft.id.clone(); drop(draft);
            let d=Draft::open(directory(root.path()).unwrap(),&id).unwrap();
            let out=d.publish(true,&||false).unwrap();
            assert!(out.starts_with(dest.path()));
            assert!(!root.path().join(id).exists());
            assert!(crate::record_encode::valid_file(&File::open(&out).unwrap(),spec,&||false).unwrap());
            crate::record_encode::decodes(&File::open(out).unwrap(),&||false).unwrap();
        }
    }
    #[test]
    fn only_own_random_names_and_regular_private_files() {
        assert!(valid_id("draft-Cn3p7K"));
        for bad in [
            "draft-../bad",
            "draft-1234567",
            ".hikari-record-Cn3p7K",
            "draft-Cn3p7!",
            "info.json",
        ] {
            assert!(!valid_id(bad));
        }
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("data");
        let b = tmp.path().join("link");
        let f = new_file(&a).unwrap();
        lock(&f).unwrap();
        let second = open_file(&a).unwrap();
        assert_eq!(lock(&second).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        drop(f);
        lock(&second).unwrap();
        std::os::unix::fs::symlink(&a, &b).unwrap();
        assert!(open_file(&b).is_err());
        fs::remove_file(&b).unwrap();
        fs::hard_link(&a, &b).unwrap();
        assert!(open_file(&a).is_err());
    }

    #[test]
    fn published_name_moves_past_two_collisions_without_replacing_either() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = directory(tmp.path()).unwrap();
        let stem = "19-12-26 01-43-12";
        let a = tmp.path().join(format!("Hikari-{stem}.mp4"));
        let b = tmp.path().join(format!("Hikari-{stem} (2).mp4"));
        let src_path = tmp.path().join("draft");
        let mut src = new_file(&src_path).unwrap();
        src.write_all(b"draft").unwrap();
        fs::write(&a, b"existing output").unwrap();
        fs::write(&b, b"another output").unwrap();
        let name = publish_with_name(stem, Format::Mp4, |name| link_fd(&src, &dir, name)).unwrap();
        assert_eq!(name, "Hikari-19-12-26 01-43-12 (3).mp4");
        assert_eq!(fs::read(&a).unwrap(), b"existing output");
        assert_eq!(fs::read(&b).unwrap(), b"another output");
        assert_eq!(fs::read(tmp.path().join(name)).unwrap(), b"draft");
        assert_eq!(normalize_stamp(stem).as_deref(), Some(stem));
        assert_eq!(normalize_stamp("19-12-26-01-43-12").as_deref(), Some(stem));
        assert_eq!(normalize_stamp("19-12-26 01-43-/2"), None);
        assert_eq!(normalize_stamp("19-12-26 01:43:12"), None);
        assert_eq!(normalize_stamp("19-12-26 01-43-12 (2)"), None);
    }
}
