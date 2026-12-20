//! Временная громкость конкретного выхода. Сохраняет только RAM-снимок,
//! не трогает mute и не переносит действие на другой выход в том же эпизоде.
use serde_json::Value;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const NORMAL: u32 = 65_536;
const MAX_RAW: u32 = 0x7fff_ffff;
const COMMAND_LIMIT: Duration = Duration::from_millis(650);
const OUTPUT_LIMIT: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Error {
    InvalidValue,
    Backend,
    Timeout,
    Response,
    Superseded,
    Verify,
    Restore,
    Worker,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Status {
    #[default]
    Idle,
    WaitingForSink,
    Pending,
    Applied(u8),
    Silent,
    Suspended,
    Restored,
    ManualOverride,
    RouteChanged,
    Unavailable,
    Failed(Error),
}

impl Status {
    pub(crate) fn message(self) -> Option<&'static str> {
        let (ru, en) = match self {
            Self::Idle => return None,
            Self::WaitingForSink => (
                "Жду известный выход звука",
                "Waiting for a known audio output",
            ),
            Self::Pending => ("Проверяю громкость выхода", "Checking the output volume"),
            Self::Applied(_) => ("Громкость Flow подтверждена", "Flow volume verified"),
            Self::Silent => (
                "Нулевую громкость не повышаю",
                "Leaving the silent output unchanged",
            ),
            Self::Suspended => ("Громкость Flow на паузе", "Flow volume suspended"),
            Self::Restored => (
                "Исходная громкость восстановлена",
                "Original volume restored",
            ),
            Self::ManualOverride => (
                "Громкость изменена вне Flow. Повторно не меняю",
                "Volume changed outside Flow. Leaving it alone",
            ),
            Self::RouteChanged => (
                "Выход изменился. Новый выход не трогаю",
                "Output changed. Leaving the new output alone",
            ),
            Self::Unavailable => (
                "Нужны системный pactl и локальный выход PulseAudio",
                "System pactl and a local PulseAudio endpoint are required",
            ),
            Self::Failed(Error::Timeout) => (
                "Служба звука не ответила вовремя",
                "Audio service timed out",
            ),
            Self::Failed(Error::Verify) => (
                "Громкость не удалось подтвердить",
                "Could not verify the volume",
            ),
            Self::Failed(Error::Restore) => (
                "Не удалось подтвердить восстановление громкости",
                "Could not verify volume restoration",
            ),
            Self::Failed(Error::InvalidValue) => (
                "Громкость должна быть от 0 до 100%",
                "Volume must be between 0 and 100%",
            ),
            Self::Failed(_) => (
                "Не удалось выполнить действие громкости Flow",
                "Could not run the Flow volume action",
            ),
        };
        Some(crate::i18n::select(ru, en))
    }
}

fn trusted_pactl() -> Option<PathBuf> {
    // Не PATH и не .desktop/экспорт: только фиксированный системный клиент.
    ["/usr/bin/pactl", "/bin/pactl"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('-')
        && s.as_bytes().iter().any(u8::is_ascii_alphabetic)
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b':'))
}

fn valid_cookie(s: &str) -> bool {
    s.len() == 9
        && s.bytes().enumerate().all(|(i, b)| {
            if i == 4 {
                b == b':'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn local_socket() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("pulse/native");
    if !path.is_absolute() {
        return None;
    }
    if let Some(server) = std::env::var_os("PULSE_SERVER") {
        let unix = format!("unix:{}", path.to_str()?);
        if server != path.as_os_str() && server != unix.as_str() {
            return None;
        }
    }
    Some(path)
}

pub(crate) fn unavailable(st: &crate::app::State, percent: u8) -> Option<&'static str> {
    if percent > 100 {
        return Status::Failed(Error::InvalidValue).message();
    }
    if !st.flow_volume.available() {
        return Status::Unavailable.message();
    }
    if !st.audio.ready
        || !valid_name(&st.audio.sink)
        || !st.audio.flow_cookie.as_deref().is_some_and(valid_cookie)
    {
        return Status::WaitingForSink.message();
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    name: String,
    index: u32,
    port: Option<String>,
    serial: Option<String>,
    channels: Vec<String>,
    server: Option<ServerKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Sink {
    id: Identity,
    raw: Vec<u32>,
}

fn sink_json(data: &[u8], name: &str) -> Result<Option<Sink>, Error> {
    let v: Value = serde_json::from_slice(data).map_err(|_| Error::Response)?;
    let mut matching = v
        .as_array()
        .ok_or(Error::Response)?
        .iter()
        .filter(|s| s.get("name").and_then(Value::as_str) == Some(name));
    let Some(s) = matching.next() else {
        return Ok(None);
    };
    if matching.next().is_some() {
        return Err(Error::Response);
    }
    let index = s
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(Error::Response)?;
    let channels: Vec<_> = s
        .get("channel_map")
        .and_then(Value::as_str)
        .ok_or(Error::Response)?
        .split(',')
        .map(str::trim)
        .map(str::to_owned)
        .collect();
    let volume = s
        .get("volume")
        .and_then(Value::as_object)
        .ok_or(Error::Response)?;
    if channels.is_empty()
        || channels.len() > 32
        || channels.len() != volume.len()
        || channels
            .iter()
            .enumerate()
            .any(|(i, c)| c.is_empty() || channels[..i].contains(c))
    {
        return Err(Error::Response);
    }
    let raw = channels
        .iter()
        .map(|channel| {
            volume
                .get(channel)
                .and_then(|v| v.get("value"))
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| *v <= MAX_RAW)
                .ok_or(Error::Response)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let port = s
        .get("active_port")
        .and_then(|v| v.as_str().or_else(|| v.get("name").and_then(Value::as_str)))
        .map(str::to_owned);
    let props = s.get("properties");
    let serial = props.and_then(|p| p.get("object.serial")).and_then(|v| {
        v.as_str()
            .map(str::to_owned)
            .or_else(|| v.as_u64().map(|n| n.to_string()))
    });
    Ok(Some(Sink {
        id: Identity {
            name: name.into(),
            index,
            port,
            serial,
            channels,
            server: None,
        },
        raw,
    }))
}

fn target_raw(raw: &[u32], percent: u8) -> Vec<u32> {
    let top = raw.iter().copied().max().unwrap_or_default();
    if top == 0 {
        return raw.to_vec();
    }
    let wanted = u64::from(NORMAL) * u64::from(percent) / 100;
    raw.iter()
        .map(|&v| ((u64::from(v) * wanted + u64::from(top) / 2) / u64::from(top)) as u32)
        .collect()
}

trait AudioIo {
    fn default_sink(&mut self) -> Result<String, Error>;
    fn sink(&mut self, name: &str) -> Result<Option<Sink>, Error>;
    fn set_raw(
        &mut self,
        id: &Identity,
        raw: &[u32],
        current: &dyn Fn() -> bool,
    ) -> Result<(), Error>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SocketStamp(u64, u64, i64, i64);

#[derive(Clone, Debug, PartialEq, Eq)]
struct ServerKey {
    socket: SocketStamp,
    cookie: String,
}

struct Pactl {
    program: PathBuf,
    socket: PathBuf,
}

fn server_json(data: &[u8]) -> Result<(String, String), Error> {
    let info: Value = serde_json::from_slice(data).map_err(|_| Error::Response)?;
    let local = info
        .get("is_local")
        .is_some_and(|v| v.as_bool() == Some(true) || v.as_str() == Some("yes"));
    if !local {
        return Err(Error::Response);
    }
    let cookie = info
        .get("cookie")
        .and_then(Value::as_str)
        .filter(|s| valid_cookie(s))
        .ok_or(Error::Response)?;
    let name = info
        .get("default_sink_name")
        .and_then(Value::as_str)
        .ok_or(Error::Response)?;
    Ok((cookie.into(), name.into()))
}

fn set_args(id: &Identity, raw: &[u32]) -> Result<Vec<String>, Error> {
    if !valid_name(&id.name)
        || id.index == u32::MAX
        || raw.len() != id.channels.len()
        || raw.is_empty()
        || raw.len() > 32
        || raw.iter().any(|&v| v > MAX_RAW)
    {
        return Err(Error::Response);
    }
    let mut args = vec!["set-sink-volume".into(), id.index.to_string()];
    args.extend(raw.iter().map(u32::to_string));
    Ok(args)
}

impl Pactl {
    fn stamp(&self) -> Result<SocketStamp, Error> {
        let m = self.socket.symlink_metadata().map_err(|_| Error::Backend)?;
        // SAFETY: Linux geteuid has no operands or side effects.
        if !m.file_type().is_socket() || m.uid() != unsafe { libc::geteuid() } {
            return Err(Error::Backend);
        }
        Ok(SocketStamp(m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
    }

    fn run(
        &self,
        stamp: &SocketStamp,
        args: &[&str],
        current: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, Error> {
        if &self.stamp()? != stamp {
            return Err(Error::Response);
        }
        let server = format!(
            "--server=unix:{}",
            self.socket.to_str().ok_or(Error::Response)?
        );
        let mut argv = vec![server.as_str()];
        argv.extend_from_slice(args);
        let result = command(&self.program, &argv, COMMAND_LIMIT, current)?;
        if &self.stamp()? != stamp {
            return Err(Error::Response);
        }
        Ok(result)
    }

    fn server(&self) -> Result<(ServerKey, String), Error> {
        let socket = self.stamp()?;
        let (cookie, name) =
            server_json(&self.run(&socket, &["--format=json", "info"], &|| true)?)?;
        Ok((ServerKey { socket, cookie }, name))
    }
}

impl AudioIo for Pactl {
    fn default_sink(&mut self) -> Result<String, Error> {
        let (_, name) = self.server()?;
        valid_name(&name).then_some(name).ok_or(Error::Response)
    }
    fn sink(&mut self, name: &str) -> Result<Option<Sink>, Error> {
        let (server, _) = self.server()?;
        let b = self.run(&server.socket, &["--format=json", "list", "sinks"], &|| {
            true
        })?;
        sink_json(&b, name).map(|s| {
            s.map(|mut s| {
                s.id.server = Some(server);
                s
            })
        })
    }
    fn set_raw(
        &mut self,
        id: &Identity,
        raw: &[u32],
        current: &dyn Fn() -> bool,
    ) -> Result<(), Error> {
        let wanted = id.server.as_ref().ok_or(Error::Response)?;
        let (server, _) = self.server()?;
        if &server != wanted {
            return Err(Error::Response);
        }
        let args = set_args(id, raw)?;
        let argv = args.iter().map(String::as_str).collect::<Vec<_>>();
        if !current() {
            return Err(Error::Superseded);
        }
        self.run(&server.socket, &argv, current)?;
        Ok(())
    }
}

struct Reap(Child);
impl Drop for Reap {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn command(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    current: &dyn Fn() -> bool,
) -> Result<Vec<u8>, Error> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let cmd = crate::proc::owned(&mut cmd);
    if !current() {
        return Err(Error::Superseded);
    }
    let mut process = Reap(cmd.spawn().map_err(|_| Error::Backend)?);
    let mut pipe = process.0.stdout.take().ok_or(Error::Backend)?;
    // SAFETY: F_SETFL operates on our live pipe, which remains owned until return.
    if unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
        return Err(Error::Backend);
    }
    let until = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut buf = [0; 8192];
    let mut eof = false;
    loop {
        if Instant::now() >= until {
            return Err(Error::Timeout);
        }
        match pipe.read(&mut buf) {
            Ok(0) => eof = true,
            Ok(n) => {
                if out.len() + n > OUTPUT_LIMIT {
                    return Err(Error::Response);
                }
                out.extend_from_slice(&buf[..n]);
                continue;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return Err(Error::Backend),
        }
        match process.0.try_wait().map_err(|_| Error::Backend)? {
            Some(s) if eof => {
                return if s.success() {
                    Ok(out)
                } else {
                    Err(Error::Backend)
                }
            }
            _ => std::thread::sleep(Duration::from_millis(6)),
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct Input {
    desired: Option<u8>,
    route: Option<String>,
    cookie: Option<String>,
    suspended: bool,
    episode: u64,
    manual: Option<u64>,
}

impl Input {
    fn overrides(&self, episode: Option<u64>) -> bool {
        episode
            .zip(self.manual)
            .is_some_and(|(active, through)| active <= through)
    }
}

#[derive(Default)]
struct Lease {
    episode: Option<u64>,
    base: Option<Sink>,
    forced: Option<Vec<u32>>,
    blocked: Option<Status>,
}

impl Lease {
    fn restore(&mut self, io: &mut impl AudioIo, current: &impl Fn() -> bool) -> Status {
        let Some(last) = self.forced.as_ref() else {
            return Status::Idle;
        };
        let Some(base) = &self.base else {
            return Status::Idle;
        };
        let observed = io.sink(&base.id.name);
        // Новое ручное действие/остановка могли поступить, пока шёл запрос.
        // В этом случае владелец ещё не потерян: свежий вход сам решит, нужно ли возвращать.
        if !current() {
            return Status::Pending;
        }
        let status = match observed {
            Ok(Some(s)) if s.id == base.id && s.raw == *last => {
                match io.set_raw(&base.id, &base.raw, current) {
                    Err(Error::Superseded) => return Status::Pending,
                    Err(_) => Status::Failed(Error::Restore),
                    Ok(()) => match io.sink(&base.id.name) {
                        Ok(Some(s)) if s == *base => Status::Restored,
                        _ => Status::Failed(Error::Restore),
                    },
                }
            }
            Ok(Some(s)) if s.id == base.id => Status::ManualOverride,
            Ok(_) => Status::RouteChanged,
            Err(_) => Status::Failed(Error::Restore),
        };
        self.forced = None;
        status
    }

    fn fail(&mut self, status: Status) -> Status {
        self.blocked = Some(status);
        status
    }

    fn step(&mut self, input: &Input, io: &mut impl AudioIo, current: impl Fn() -> bool) -> Status {
        let manual = input.overrides(self.episode);
        if manual {
            // Ручное действие важнее даже совпавшего численно системного значения.
            self.forced = None;
            self.blocked = Some(Status::ManualOverride);
        }
        let epoch = input.desired.map(|_| input.episode);
        if self.episode != epoch {
            let ended = self.restore(io, &current);
            if ended == Status::Pending {
                return ended;
            }
            *self = Self {
                episode: epoch,
                ..Self::default()
            };
            if epoch.is_none() {
                return if manual {
                    Status::ManualOverride
                } else {
                    ended
                };
            }
            if matches!(ended, Status::Failed(_)) {
                return self.fail(ended);
            }
        }
        let Some(percent) = input.desired else {
            return Status::Idle;
        };
        if !current() {
            return Status::Pending;
        }
        if input.overrides(epoch) {
            return self.fail(Status::ManualOverride);
        }
        if let Some(s) = self.blocked {
            return s;
        }
        if percent > 100 {
            return self.fail(Status::Failed(Error::InvalidValue));
        }
        if let Some(base) = &self.base {
            if input.route.as_deref() != Some(base.id.name.as_str())
                || input.cookie.as_deref() != base.id.server.as_ref().map(|s| s.cookie.as_str())
            {
                let restored = self.restore(io, &current);
                if restored == Status::Pending {
                    return restored;
                }
                return self.fail(if matches!(restored, Status::Failed(_)) {
                    restored
                } else {
                    Status::RouteChanged
                });
            }
        }
        if input.suspended {
            let restored = self.restore(io, &current);
            if restored == Status::Pending {
                return restored;
            }
            return match restored {
                Status::Idle | Status::Restored => Status::Suspended,
                s => self.fail(s),
            };
        }
        let (Some(name), Some(cookie)) = (input.route.as_deref(), input.cookie.as_deref()) else {
            return Status::WaitingForSink;
        };
        let found = match io.sink(name) {
            Ok(Some(s)) => s,
            Ok(None) => return self.fail(Status::RouteChanged),
            Err(e) => return self.fail(Status::Failed(e)),
        };
        if !current() {
            return Status::Pending;
        }
        if found.id.server.as_ref().map(|s| s.cookie.as_str()) != Some(cookie) {
            self.forced = None;
            return self.fail(Status::RouteChanged);
        }
        let entering = self.base.is_none();
        if let Some(base) = &self.base {
            if base.id != found.id {
                self.forced = None;
                return self.fail(Status::RouteChanged);
            }
            if self.forced.as_ref().unwrap_or(&base.raw) != &found.raw {
                self.forced = None;
                return self.fail(Status::ManualOverride);
            }
        } else {
            self.base = Some(found.clone());
        }
        let base = self.base.as_ref().unwrap();
        let silent = base.raw.iter().all(|v| *v == 0);
        let target = target_raw(&base.raw, percent);
        // Перед каждым изменением, включая после выхода из блокировки, сервер должен
        // всё ещё считать этот выход выбранным. Восстановление — отдельная операция.
        if entering || target != found.raw {
            match io.default_sink() {
                Ok(default) if default == name => {}
                Ok(_) => {
                    let restored = self.restore(io, &current);
                    if restored == Status::Pending {
                        return restored;
                    }
                    return self.fail(if matches!(restored, Status::Failed(_)) {
                        restored
                    } else {
                        Status::RouteChanged
                    });
                }
                Err(e) => return self.fail(Status::Failed(e)),
            }
        }
        if silent {
            return Status::Silent;
        }
        if target == found.raw {
            return Status::Applied(percent);
        }
        if !current() {
            return Status::Pending;
        }
        // Записываем, что могло дойти до сервера, даже если ответ потерялся. Позднее
        // восстановление допускается только при точном совпадении идентичности и всех каналов.
        let prior = self.forced.take();
        self.forced = (target != base.raw).then(|| target.clone());
        let reply = io.set_raw(&base.id, &target, &current);
        if reply == Err(Error::Superseded) {
            self.forced = prior;
            return Status::Pending;
        }
        match io.sink(name) {
            Ok(Some(s)) if s.id == base.id && s.raw == target => match reply {
                Ok(()) => Status::Applied(percent),
                Err(_) => self.fail(Status::Failed(Error::Verify)),
            },
            Ok(Some(s)) if s.id == base.id && s.raw == found.raw => {
                // PACTL мог отклонить команду, оставив предыдущую подтверждённую цель.
                self.forced = (found.raw != base.raw).then_some(found.raw);
                self.fail(Status::Failed(Error::Verify))
            }
            Ok(_) => {
                self.forced = None; // частичный/ручной результат — не наша подтверждённая цель.
                self.fail(Status::Failed(Error::Verify))
            }
            Err(_) => self.fail(Status::Failed(Error::Verify)),
        }
    }
}

#[derive(Default)]
struct Mail {
    input: Input,
    event: u64,
    generation: u64,
    status: Status,
    outstanding: Option<u64>,
    preview: bool,
    need_fresh_input: bool,
    stopping: bool,
    done: bool,
}

#[derive(Default)]
struct Inbox {
    mail: Mutex<Mail>,
    ready: Condvar,
}

/// Запускается лениво с первой реально активной настройкой. После завершения
/// работы только RAM; падение процесса не позволяет гарантировать откат PulseAudio.
pub(crate) struct VolumeControl {
    program: Option<PathBuf>,
    socket: Option<PathBuf>,
    inbox: Arc<Inbox>,
    started: bool,
}

impl VolumeControl {
    pub(crate) fn system() -> Self {
        Self {
            program: trusted_pactl(),
            socket: local_socket(),
            inbox: Arc::default(),
            started: false,
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.program.is_some() && self.socket.is_some()
    }

    pub(crate) fn status(&self) -> Status {
        self.inbox
            .mail
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .status
    }

    pub(crate) fn update(
        &mut self,
        desired: Option<u8>,
        route: Option<&str>,
        cookie: Option<&str>,
        suspended: bool,
    ) {
        let mut m = self.inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
        if m.stopping {
            return;
        }
        if m.preview {
            // Реальная блокировка имеет право на снятие уже удерживаемого уровня.
            // Остальные (возможно, синтетические) данные проверки не принимаем.
            if suspended && !m.input.suspended && m.input.desired.is_some() {
                m.input.suspended = true;
                m.generation = m.generation.wrapping_add(1);
                m.event = m.event.wrapping_add(1);
                self.inbox.ready.notify_one();
            }
            return;
        }
        let fresh = std::mem::take(&mut m.need_fresh_input);
        let route = desired
            .and_then(|_| route.filter(|s| valid_name(s)))
            .map(str::to_owned);
        let cookie = desired
            .and_then(|_| cookie.filter(|s| valid_cookie(s)))
            .map(str::to_owned);
        let suspended = desired.is_some() && suspended;
        if !fresh
            && m.input.desired == desired
            && m.input.route == route
            && m.input.cookie == cookie
            && m.input.suspended == suspended
        {
            return;
        }
        if m.input.desired.is_none() && desired.is_some() {
            m.input.episode = m.input.episode.saturating_add(1);
        }
        m.input.desired = desired;
        m.input.route = route;
        m.input.cookie = cookie;
        m.input.suspended = suspended;
        m.generation = m.generation.wrapping_add(1);
        m.event = m.event.wrapping_add(1);
        if self.started {
            if desired.is_some() && !m.input.overrides(Some(m.input.episode)) {
                m.status = Status::Pending;
            }
            self.inbox.ready.notify_one();
            return;
        }
        m.status = match desired {
            None => Status::Idle,
            Some(v) if v > 100 => Status::Failed(Error::InvalidValue),
            Some(_) if !self.available() => Status::Unavailable,
            Some(_) if suspended => Status::Suspended,
            Some(_) if m.input.route.is_none() || m.input.cookie.is_none() => {
                Status::WaitingForSink
            }
            Some(_) => Status::Pending,
        };
        if m.status != Status::Pending {
            return;
        }
        let program = self.program.clone().unwrap();
        let socket = self.socket.clone().unwrap();
        let inbox = self.inbox.clone();
        self.started = std::thread::Builder::new()
            .name("flow-volume".into())
            .spawn(move || worker(inbox, Pactl { program, socket }))
            .is_ok();
        if !self.started {
            m.status = Status::Failed(Error::Worker);
        }
    }

    /// Проверка конфигурации не применяет звук. Закончив её, ждём новый настоящий
    /// снимок от update(), даже если до проверки была неподтверждённая задача.
    pub(crate) fn set_preview(&self, on: bool) {
        let mut m = self.inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
        if m.stopping || m.preview == on {
            return;
        }
        m.preview = on;
        m.need_fresh_input = true;
        m.generation = m.generation.wrapping_add(1);
        m.event = m.event.wrapping_add(1);
        self.inbox.ready.notify_one();
    }

    /// Штатный ползунок вызывает это до собственной записи. Не трогаем
    /// поставленное владельцем значение, даже если оно совпадает с текущим.
    pub(crate) fn manual_override(&self) {
        let mut m = self.inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
        if (m.input.desired.is_none() && m.outstanding.is_none()) || m.stopping {
            return;
        }
        // Даже после выключения правила пока ещё возможна незавершённая команда возврата.
        m.input.manual = Some(m.input.episode);
        m.generation = m.generation.wrapping_add(1);
        m.event = m.event.wrapping_add(1);
        m.status = Status::ManualOverride;
        self.inbox.ready.notify_one();
    }

    /// По существующему сигналу звука; отдельного наблюдателя и фоновых опросов нет.
    pub(crate) fn audio_changed(&self) {
        let mut m = self.inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
        if !self.started
            || m.input.desired.is_none()
            || m.stopping
            || m.input.suspended
            || m.preview
            || m.need_fresh_input
        {
            return;
        }
        m.event = m.event.wrapping_add(1);
        self.inbox.ready.notify_one();
    }

    fn request_stop(&self) {
        let mut m = self.inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
        if m.stopping {
            return;
        }
        m.input.desired = None;
        m.generation = m.generation.wrapping_add(1);
        m.event = m.event.wrapping_add(1);
        m.stopping = true;
        m.done = !self.started;
        self.inbox.ready.notify_one();
    }

    /// Только при штатном выходе, не в тике/редакторе. Ограничиваем ожидание;
    /// невозможность подтвердить восстановление возвращается вызывающему.
    pub(crate) fn shutdown(&self, timeout: Duration) -> bool {
        self.request_stop();
        let m = self.inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
        let (m, _) = self
            .inbox
            .ready
            .wait_timeout_while(m, timeout, |m| !m.done)
            .unwrap_or_else(|e| e.into_inner());
        m.done && !matches!(m.status, Status::Failed(_))
    }
}

impl Drop for VolumeControl {
    fn drop(&mut self) {
        self.request_stop();
    }
}

fn worker(inbox: Arc<Inbox>, mut io: impl AudioIo) {
    let mut lease = Lease::default();
    let mut seen = 0;
    loop {
        let (input, generation, stopping) = {
            let m = inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
            let mut m = inbox
                .ready
                .wait_while(m, |m| m.event == seen && !m.stopping)
                .unwrap_or_else(|e| e.into_inner());
            seen = m.event;
            if !m.stopping && (m.preview || m.need_fresh_input) && !m.input.suspended {
                continue;
            }
            m.outstanding = lease.episode.or(m.input.desired.map(|_| m.input.episode));
            (m.input.clone(), m.generation, m.stopping)
        };
        let status = lease.step(&input, &mut io, || {
            inbox
                .mail
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .generation
                == generation
        });
        let mut m = inbox.mail.lock().unwrap_or_else(|e| e.into_inner());
        m.outstanding = lease.episode;
        if m.generation == generation
            && !(stopping && status == Status::Idle && matches!(m.status, Status::Failed(_)))
        {
            m.status = status;
        }
        if stopping {
            m.done = true;
            inbox.ready.notify_all();
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, collections::BTreeMap};

    #[derive(Default)]
    enum ResultKind {
        #[default]
        Full,
        Partial,
        Unacknowledged,
    }

    #[derive(Default)]
    struct Mock {
        choice: String,
        sinks: BTreeMap<String, Sink>,
        writes: Vec<(String, Vec<u32>)>,
        reads: usize,
        result: ResultKind,
        muted: bool,
    }

    impl Mock {
        fn fixture(raw: &[u32]) -> Self {
            let item = |name: &str, index, raw: &[u32]| {
                (
                    name.to_owned(),
                    Sink {
                        id: Identity {
                            name: name.into(),
                            index,
                            port: Some("analog-headphones".into()),
                            serial: Some(format!("mock-{index}")),
                            channels: (0..raw.len()).map(|i| format!("channel-{i}")).collect(),
                            server: Some(ServerKey {
                                socket: SocketStamp(1, 2, 3, 4),
                                cookie: "f00d:cafe".into(),
                            }),
                        },
                        raw: raw.into(),
                    },
                )
            };
            Self {
                choice: "test.headphones".into(),
                sinks: BTreeMap::from([
                    item("test.headphones", 12, raw),
                    item("test.speakers", 18, &[65_536; 2]),
                ]),
                muted: true,
                ..Self::default()
            }
        }

        fn raw(&self, name: &str) -> Vec<u32> {
            self.sinks[name].raw.clone()
        }
    }

    impl AudioIo for Mock {
        fn default_sink(&mut self) -> Result<String, Error> {
            self.reads += 1;
            Ok(self.choice.clone())
        }

        fn sink(&mut self, name: &str) -> Result<Option<Sink>, Error> {
            self.reads += 1;
            Ok(self.sinks.get(name).cloned())
        }

        fn set_raw(
            &mut self,
            id: &Identity,
            raw: &[u32],
            current: &dyn Fn() -> bool,
        ) -> Result<(), Error> {
            if !current() {
                return Err(Error::Superseded);
            }
            self.writes.push((id.name.clone(), raw.to_vec()));
            let target = self.sinks.get_mut(&id.name).ok_or(Error::Backend)?;
            assert_eq!(target.id, *id);
            match self.result {
                ResultKind::Full => target.raw = raw.to_vec(),
                ResultKind::Partial => target.raw[0] = raw[0],
                ResultKind::Unacknowledged => {
                    target.raw = raw.to_vec();
                    return Err(Error::Timeout);
                }
            }
            Ok(())
        }
    }

    fn target(v: u8) -> Input {
        Input {
            desired: Some(v),
            route: Some("test.headphones".into()),
            cookie: Some("f00d:cafe".into()),
            episode: 1,
            ..Input::default()
        }
    }
    fn off() -> Input {
        Input::default()
    }

    #[test]
    fn asymmetric_volume_is_capped_and_exactly_restored_not_muted() {
        let baseline = [71_313, 36_001, 0];
        let mut io = Mock::fixture(&baseline);
        let mut lease = Lease::default();
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Applied(45)
        );
        let applied = io.raw("test.headphones");
        assert_eq!(applied, vec![29_491, 14_888, 0]);
        assert!(io.muted);
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Restored);
        assert_eq!(io.raw("test.headphones"), baseline);
        assert!(io.muted);
        assert_eq!(io.raw("test.speakers"), [65_536; 2]);
    }

    #[test]
    fn overlap_uses_first_baseline_and_does_not_rewrite_same_value() {
        let base = [50_000, 17_000];
        let mut io = Mock::fixture(&base);
        let mut lease = Lease::default();
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Applied(45)
        );
        assert_eq!(
            lease.step(&target(15), &mut io, || true),
            Status::Applied(15)
        );
        assert_eq!(io.raw("test.headphones"), target_raw(&base, 15));
        assert_eq!(
            lease.step(&target(15), &mut io, || true),
            Status::Applied(15)
        );
        assert_eq!(io.writes.len(), 2);
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Restored);
        assert_eq!(io.raw("test.headphones"), base);
    }

    #[test]
    fn manual_change_survives_lock_overlap_and_end() {
        let mut io = Mock::fixture(&[50_000, 30_000]);
        let mut lease = Lease::default();
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Applied(45)
        );
        let manually = vec![12_345, 51_234];
        io.sinks
            .get_mut("test.headphones")
            .unwrap()
            .raw
            .clone_from(&manually);
        assert_eq!(
            lease.step(&target(15), &mut io, || true),
            Status::ManualOverride
        );
        assert_eq!(
            lease.step(
                &Input {
                    suspended: true,
                    ..target(30)
                },
                &mut io,
                || true
            ),
            Status::ManualOverride
        );
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Idle);
        assert_eq!(io.raw("test.headphones"), manually);
        assert_eq!(io.writes.len(), 1);
    }

    #[test]
    fn manual_marker_preempts_release_even_when_value_is_equal() {
        let mut io = Mock::fixture(&[50_000, 25_000]);
        let mut lease = Lease::default();
        lease.step(&target(45), &mut io, || true);
        let touched = Input {
            manual: Some(1),
            ..off()
        };
        assert_eq!(
            lease.step(&touched, &mut io, || true),
            Status::ManualOverride
        );
        assert_eq!(io.writes.len(), 1);
    }

    #[test]
    fn rechecks_identity_and_never_targets_new_default_mid_episode() {
        let base = [52_000, 44_000];
        let mut io = Mock::fixture(&base);
        let mut lease = Lease::default();
        lease.step(&target(45), &mut io, || true);
        io.choice = "test.speakers".into();
        let other = Input {
            route: Some("test.speakers".into()),
            ..target(45)
        };
        assert_eq!(lease.step(&other, &mut io, || true), Status::RouteChanged);
        assert_eq!(io.raw("test.headphones"), base);
        assert_eq!(io.raw("test.speakers"), [65_536; 2]);
        assert_eq!(lease.step(&other, &mut io, || true), Status::RouteChanged);
        assert_eq!(io.writes.len(), 2);
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Idle);
        assert_eq!(
            lease.step(
                &Input {
                    episode: 2,
                    ..other
                },
                &mut io,
                || true
            ),
            Status::Applied(45)
        );
        assert_eq!(io.writes[2].0, "test.speakers");
    }

    #[test]
    fn same_name_with_new_profile_or_port_is_not_original_sink() {
        let mut io = Mock::fixture(&[18_100, 19_100]);
        let mut lease = Lease::default();
        lease.step(&target(45), &mut io, || true);
        io.sinks.get_mut("test.headphones").unwrap().id.port = Some("analog-speakers".into());
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::RouteChanged
        );
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Idle);
        assert_eq!(io.writes.len(), 1);
    }

    #[test]
    fn suspend_restores_then_checks_default_again_before_resume() {
        let base = [58_400, 52_003];
        let mut io = Mock::fixture(&base);
        let mut lease = Lease::default();
        lease.step(&target(45), &mut io, || true);
        assert_eq!(
            lease.step(
                &Input {
                    suspended: true,
                    ..target(45)
                },
                &mut io,
                || true
            ),
            Status::Suspended
        );
        assert_eq!(io.raw("test.headphones"), base);
        // AudioState route notification is late; only the backend sees the new default.
        io.choice = "test.speakers".into();
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::RouteChanged
        );
        assert_eq!(io.writes.len(), 2);
    }

    #[test]
    fn stale_event_before_set_or_restore_does_not_write() {
        let mut io = Mock::fixture(&[58_400, 52_003]);
        let mut lease = Lease::default();
        let check = Cell::new(0);
        let latest_until_prepare = || {
            check.set(check.get() + 1);
            check.get() < 3
        };
        assert_eq!(
            lease.step(&target(45), &mut io, latest_until_prepare),
            Status::Pending
        );
        assert!(io.writes.is_empty());
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Applied(45)
        );
        assert_eq!(lease.step(&off(), &mut io, || false), Status::Pending);
        assert_eq!(io.writes.len(), 1);
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Restored);
        assert_eq!(io.writes.len(), 2);
    }

    #[test]
    fn partial_response_is_not_success_never_replayed_later() {
        let mut io = Mock::fixture(&[56_000, 36_000]);
        io.result = ResultKind::Partial;
        let mut lease = Lease::default();
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Failed(Error::Verify)
        );
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Failed(Error::Verify)
        );
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Idle);
        assert_eq!(io.writes.len(), 1);
    }

    #[test]
    fn missing_ack_is_reported_but_exact_match_still_allows_conditional_restore() {
        let raw = [53_222, 39_333];
        let mut io = Mock::fixture(&raw);
        let mut lease = Lease::default();
        io.result = ResultKind::Unacknowledged;
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Failed(Error::Verify)
        );
        io.result = ResultKind::Full;
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Restored);
        assert_eq!(io.raw("test.headphones"), raw);
    }

    #[test]
    fn no_command_for_disabled_silent_or_invalid_numbers() {
        let mut io = Mock::fixture(&[0, 0]);
        let mut lease = Lease::default();
        assert_eq!(lease.step(&off(), &mut io, || true), Status::Idle);
        assert_eq!(io.reads, 0);
        assert_eq!(
            lease.step(&target(101), &mut io, || true),
            Status::Failed(Error::InvalidValue)
        );
        assert_eq!(io.reads, 0);
        lease.step(&off(), &mut io, || true);
        assert_eq!(lease.step(&target(45), &mut io, || true), Status::Silent);
        assert!(io.writes.is_empty());
        assert!(
            !valid_name("@DEFAULT_SINK@") && !valid_name("--server=example") && !valid_name("18")
        );
    }

    #[test]
    fn json_preserves_channel_order_and_refuses_incomplete_values() {
        let valid = br#"[{"name":"test.headphones","index":12,
          "channel_map":"front-right,front-left,aux0","active_port":"headphone",
          "properties":{"object.serial":"55"},
          "volume":{"front-left":{"value":32000},"front-right":{"value":12000},"aux0":{"value":0}}}]"#;
        let got = sink_json(valid, "test.headphones").unwrap().unwrap();
        assert_eq!(got.raw, [12_000, 32_000, 0]);
        assert_eq!(got.id.channels, ["front-right", "front-left", "aux0"]);
        assert_eq!(got.id.serial.as_deref(), Some("55"));
        assert!(sink_json(valid, "test.speakers").unwrap().is_none());
        let missing =
            String::from_utf8_lossy(valid).replace("\"value\":32000", "\"value_percent\":\"45%\"");
        assert_eq!(
            sink_json(missing.as_bytes(), "test.headphones"),
            Err(Error::Response)
        );
    }

    #[test]
    fn worker_is_lazy_and_shutdown_releases_on_mock_backend() {
        let mut disabled = VolumeControl::system();
        disabled.update(None, Some("test.headphones"), Some("f00d:cafe"), false);
        assert!(!disabled.started && disabled.shutdown(Duration::from_millis(100)));
        let io = Arc::new(Mutex::new(Mock::fixture(&[56_007, 44_998])));
        struct Shared(Arc<Mutex<Mock>>);
        impl AudioIo for Shared {
            fn default_sink(&mut self) -> Result<String, Error> {
                self.0.lock().unwrap().default_sink()
            }
            fn sink(&mut self, name: &str) -> Result<Option<Sink>, Error> {
                self.0.lock().unwrap().sink(name)
            }
            fn set_raw(
                &mut self,
                id: &Identity,
                raw: &[u32],
                current: &dyn Fn() -> bool,
            ) -> Result<(), Error> {
                self.0.lock().unwrap().set_raw(id, raw, current)
            }
        }
        let inbox = Arc::new(Inbox::default());
        let mut control = VolumeControl {
            program: None,
            socket: None,
            inbox: inbox.clone(),
            started: true,
        };
        let fake = Shared(io.clone());
        let task = std::thread::spawn(move || worker(inbox, fake));
        control.update(Some(45), Some("test.headphones"), Some("f00d:cafe"), false);
        let until = Instant::now() + Duration::from_secs(2);
        while control.status() != Status::Applied(45) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(control.status(), Status::Applied(45));
        assert!(control.shutdown(Duration::from_secs(2)));
        task.join().unwrap();
        assert_eq!(io.lock().unwrap().raw("test.headphones"), [56_007, 44_998]);
    }

    #[test]
    fn setter_uses_numeric_index_and_refuses_bad_remote_cookie() {
        let io = Mock::fixture(&[50_000, 25_000]);
        let id = &io.sinks["test.headphones"].id;
        assert_eq!(
            set_args(id, &[29_491, 14_746]).unwrap(),
            ["set-sink-volume", "12", "29491", "14746"]
        );
        let remote =
            br#"{"is_local":"no","cookie":"f00d:cafe","default_sink_name":"test.headphones"}"#;
        assert_eq!(server_json(remote), Err(Error::Response));
        let local =
            br#"{"is_local":"yes","cookie":"f00d:cafe","default_sink_name":"test.headphones"}"#;
        assert_eq!(
            server_json(local).unwrap(),
            ("f00d:cafe".into(), "test.headphones".into())
        );
        let no_cookie =
            br#"{"is_local":"yes","cookie":"???","default_sink_name":"test.headphones"}"#;
        assert_eq!(server_json(no_cookie), Err(Error::Response));
    }

    #[test]
    fn new_server_cannot_receive_old_restore_even_after_index_reuse() {
        let mut io = Mock::fixture(&[50_000, 25_000]);
        let new = Input {
            cookie: Some("0001:0002".into()),
            ..target(45)
        };
        let mut lease = Lease::default();
        assert_eq!(lease.step(&new, &mut io, || true), Status::RouteChanged);
        assert!(io.writes.is_empty());
        lease.step(&off(), &mut io, || true);
        assert_eq!(
            lease.step(&target(45), &mut io, || true),
            Status::Applied(45)
        );
        let key = io
            .sinks
            .get_mut("test.headphones")
            .unwrap()
            .id
            .server
            .as_mut()
            .unwrap();
        key.cookie = "0001:0002".into();
        key.socket.1 = 999;
        assert_eq!(lease.step(&new, &mut io, || true), Status::RouteChanged);
        assert_eq!(io.writes.len(), 1);
    }

    struct Gate {
        io: Arc<Mutex<Mock>>,
        hold_on: &'static str,
        reads: usize,
        reached: std::sync::mpsc::Sender<()>,
        proceed: std::sync::mpsc::Receiver<()>,
    }

    impl Gate {
        fn point(&mut self, here: &'static str) {
            if self.hold_on != here {
                return;
            }
            self.hold_on = "";
            self.reached.send(()).unwrap();
            self.proceed.recv_timeout(Duration::from_secs(3)).unwrap();
        }
    }

    impl AudioIo for Gate {
        fn default_sink(&mut self) -> Result<String, Error> {
            self.io.lock().unwrap().default_sink()
        }
        fn sink(&mut self, name: &str) -> Result<Option<Sink>, Error> {
            self.reads += 1;
            if self.reads == 3 {
                self.point("restore-read");
            }
            self.io.lock().unwrap().sink(name)
        }
        fn set_raw(
            &mut self,
            id: &Identity,
            raw: &[u32],
            current: &dyn Fn() -> bool,
        ) -> Result<(), Error> {
            self.point("before-spawn");
            self.io.lock().unwrap().set_raw(id, raw, current)
        }
    }

    fn gate(
        hold_on: &'static str,
    ) -> (
        VolumeControl,
        Arc<Mutex<Mock>>,
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<()>,
    ) {
        let io = Arc::new(Mutex::new(Mock::fixture(&[60_000, 30_000])));
        let (reached, when) = std::sync::mpsc::channel();
        let (go, proceed) = std::sync::mpsc::channel();
        let inbox = Arc::new(Inbox::default());
        let control = VolumeControl {
            program: None,
            socket: None,
            inbox: inbox.clone(),
            started: true,
        };
        let fake = Gate {
            io: io.clone(),
            hold_on,
            reads: 0,
            reached,
            proceed,
        };
        let task = std::thread::spawn(move || worker(inbox, fake));
        (control, io, when, go, task)
    }

    fn wait_status(control: &VolumeControl, want: Status) {
        let until = Instant::now() + Duration::from_secs(3);
        while control.status() != want && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(control.status(), want);
    }

    #[test]
    fn manual_gesture_after_disable_cancels_pending_same_value_restore() {
        let (mut c, io, when, go, task) = gate("restore-read");
        let cookie = Some("f00d:cafe");
        c.update(Some(45), Some("test.headphones"), cookie, false);
        wait_status(&c, Status::Applied(45));
        let kept = io.lock().unwrap().raw("test.headphones");
        c.update(None, None, None, false);
        when.recv_timeout(Duration::from_secs(3)).unwrap();
        c.manual_override(); // even a user reselecting exactly the already applied number wins.
        go.send(()).unwrap();
        assert!(c.shutdown(Duration::from_secs(2)));
        task.join().unwrap();
        assert_eq!(io.lock().unwrap().raw("test.headphones"), kept);
        assert_eq!(io.lock().unwrap().writes.len(), 1);
    }

    #[test]
    fn test_entry_invalidates_queued_setter_and_exit_needs_fresh_real_input() {
        let (mut c, io, when, go, task) = gate("before-spawn");
        let cookie = Some("f00d:cafe");
        c.update(Some(45), Some("test.headphones"), cookie, false);
        when.recv_timeout(Duration::from_secs(3)).unwrap();
        c.set_preview(true);
        c.update(Some(95), Some("test.headphones"), cookie, false); // synthetic demand gets ignored
        go.send(()).unwrap();
        c.set_preview(false);
        std::thread::sleep(Duration::from_millis(60));
        assert!(io.lock().unwrap().writes.is_empty());
        c.update(Some(15), Some("test.headphones"), cookie, false);
        wait_status(&c, Status::Applied(15));
        assert_eq!(
            io.lock().unwrap().writes[0].1,
            target_raw(&[60_000, 30_000], 15)
        );
        assert!(c.shutdown(Duration::from_secs(2)));
        task.join().unwrap();
    }

    #[test]
    #[ignore = "fake pactl child process used only by the timeout test"]
    fn fake_pactl_hangs() {
        std::thread::sleep(Duration::from_secs(10));
    }

    #[test]
    fn blocked_fake_client_times_out_and_is_reaped() {
        let bin = std::env::current_exe().unwrap();
        let now = Instant::now();
        assert_eq!(
            command(
                &bin,
                &[
                    "--ignored",
                    "--exact",
                    "flow_volume::tests::fake_pactl_hangs"
                ],
                Duration::from_millis(80),
                &|| true
            ),
            Err(Error::Timeout)
        );
        assert!(now.elapsed() < Duration::from_secs(2));
    }
}
