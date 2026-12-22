//! Временная подсветка одного экрана. Без команд, привилегий и записи настроек: файл подсветки
//! обычно открыт на запись только root, тогда пишет logind — как у ползунка (leds.rs).
//! Сохраняем исходную шкалу и значение конкретного открытого устройства; при
//! отпускании не перебиваем ручку/хоткей. Sysfs не предоставляет общий CAS и не
//! восстанавливает значение при SIGKILL. Уже исполняющийся вызов ядра не отменить.
use crate::app::State;
use crate::i18n::select;
use rustix::fs::{openat, Mode, OFlags};
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub(crate) const MIN_PERCENT: u8 = 10;
const SYSFS: &str = "/sys/class/backlight";
const POLL: Duration = Duration::from_millis(350);
const BUDGET: Duration = Duration::from_millis(900);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    Unsafe,
    NoDevice,
    Ambiguous,
    Permission,
    Disconnected,
    RangeChanged,
    Off,
    Readback,
    Io,
    Timeout,
    Worker,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Status {
    #[default]
    Idle,
    Pending,
    Held(u8),
    UserOverride,
    Failed(Error),
}

impl Status {
    pub(crate) fn message(self) -> Option<&'static str> {
        let (ru, en) = match self {
            Self::Idle => return None,
            Self::Pending => ("Проверяется подсветка экрана", "Checking display backlight"),
            Self::Held(_) => (
                "Временная яркость подтверждена",
                "Temporary brightness confirmed",
            ),
            Self::UserOverride => (
                "Яркость изменена вручную. Flow не перезапишет её",
                "Brightness was changed manually. Flow will not override it",
            ),
            Self::Failed(e) => match e {
                Error::Unsafe => (
                    "Допустимая яркость Flow: 10–100 %",
                    "Flow brightness must be 10–100%",
                ),
                Error::NoDevice => (
                    "Нет поддерживаемой подсветки экрана",
                    "No supported display backlight",
                ),
                Error::Ambiguous => (
                    "Flow нужна одна однозначная подсветка экрана",
                    "Flow needs exactly one unambiguous display backlight",
                ),
                Error::Permission => (
                    "Нет доступа к подсветке без повышения прав",
                    "Backlight needs permission that Flow does not request",
                ),
                Error::Disconnected => (
                    "Устройство подсветки сменилось или отключилось",
                    "The backlight device changed or disconnected",
                ),
                Error::RangeChanged => (
                    "Шкала подсветки изменилась или недоступна",
                    "The backlight range changed or is unavailable",
                ),
                Error::Off => (
                    "Flow не меняет яркость выключенного экрана",
                    "Flow does not change brightness while the display is off",
                ),
                Error::Readback => (
                    "Устройство не подтвердило яркость",
                    "The device did not confirm the requested brightness",
                ),
                Error::Io => (
                    "Подсветка не ответила на чтение или запись",
                    "Backlight read or write failed",
                ),
                Error::Timeout => (
                    "Подсветка не ответила вовремя; Flow не повторяет запись",
                    "The backlight timed out; Flow will not retry the write",
                ),
                Error::Worker => (
                    "Не удалось запустить временную яркость",
                    "Could not start temporary brightness",
                ),
            },
        };
        Some(select(ru, en))
    }
}

pub(crate) fn unavailable(st: &State, percent: u8) -> Option<&'static str> {
    let error = if !safe(percent) {
        Error::Unsafe
    } else if st.leds.screen_devices > 1 {
        Error::Ambiguous
    } else if st.leds.screen_devices == 0 || st.leds.bright.is_none() {
        Error::NoDevice
    } else {
        return None;
    };
    Status::Failed(error).message()
}

fn safe(percent: u8) -> bool {
    (MIN_PERCENT..=100).contains(&percent)
}

fn raw_percent(max: u32, percent: u8) -> Result<u32, Error> {
    if max < 2 {
        return Err(Error::RangeChanged);
    }
    if !safe(percent) {
        return Err(Error::Unsafe);
    }
    // Не опускаемся ниже запрошенного безопасного порога при грубой шкале.
    Ok((u64::from(max) * u64::from(percent)).div_ceil(100) as u32)
}

fn error(e: io::Error) -> Error {
    match e.kind() {
        ErrorKind::PermissionDenied => Error::Permission,
        ErrorKind::NotFound | ErrorKind::NotConnected => Error::Disconnected,
        _ => Error::Io,
    }
}

#[derive(Clone, Copy, Debug)]
struct Reading {
    raw: u32,
    actual: u32,
    max: u32,
}
trait Knob {
    fn read(&self) -> Result<Reading, Error>;
    fn still_unique(&self) -> Result<(), Error>;
    fn write(&mut self, raw: u32) -> Result<(), Error>;
}

fn same_inode(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

fn sysfs(f: &File) -> bool {
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // fstatfs записывает структуру только при успешном вызове. Linux sysfs magic.
    unsafe {
        libc::fstatfs(f.as_raw_fd(), stat.as_mut_ptr()) == 0
            && stat.assume_init().f_type == 0x6265_6572
    }
}

fn one_device(root: &Path) -> Result<PathBuf, Error> {
    let mut entries = fs::read_dir(root).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            Error::NoDevice
        } else {
            error(e)
        }
    })?;
    let first = entries.next().ok_or(Error::NoDevice)?.map_err(error)?;
    if let Some(other) = entries.next() {
        other.map_err(error)?;
        return Err(Error::Ambiguous);
    }
    Ok(first.path())
}

fn numeric(f: &File) -> Result<u32, Error> {
    let mut buf = [0; 32];
    let n = f.read_at(&mut buf, 0).map_err(error)?;
    if n == buf.len() {
        return Err(Error::Readback);
    }
    std::str::from_utf8(&buf[..n])
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .ok_or(Error::Readback)
}

struct SysfsKnob {
    path: PathBuf,
    dir: File,
    requested: File,
    actual: File,
    max: File,
    output: Output,
}

/// куда писать яркость
enum Output {
    File(File),
    /// SetBrightness своей сессии: имя устройства и соединение
    Logind(String, zbus::blocking::Connection),
}

/// ответ logind должен уложиться в BUDGET вместе с проверкой
const LOGIND_TIMEOUT: Duration = Duration::from_millis(500);

fn logind(path: &Path) -> Result<Output, Error> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or(Error::NoDevice)?;
    let c = zbus::blocking::connection::Builder::system()
        .and_then(|b| b.method_timeout(LOGIND_TIMEOUT).build())
        .map_err(|_| Error::Permission)?;
    Ok(Output::Logind(name.to_owned(), c))
}

impl SysfsKnob {
    fn open() -> Result<Self, Error> {
        let path = one_device(Path::new(SYSFS))?;
        // В /sys/class/backlight штатно находятся ссылки на sysfs-kobject. Цель
        // фиксируем FD каталога; атрибуты открываем относительно него без ссылок.
        let dir = File::open(&path).map_err(error)?;
        if !dir.metadata().map_err(error)?.is_dir() || !sysfs(&dir) {
            return Err(Error::NoDevice);
        }
        let attr = |name, flags| {
            let f = openat(
                &dir,
                name,
                flags | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
                Mode::empty(),
            )
            .map(File::from)
            .map_err(|e| error(e.into()))?;
            if !f.metadata().map_err(error)?.is_file() || !sysfs(&f) {
                return Err(Error::NoDevice);
            }
            Ok(f)
        };
        let requested = attr("brightness", OFlags::RDONLY)?;
        let actual = attr("actual_brightness", OFlags::RDONLY)?;
        let max = attr("max_brightness", OFlags::RDONLY)?;
        let output = match attr("brightness", OFlags::WRONLY) {
            Ok(f) => {
                if !same_inode(
                    &requested.metadata().map_err(error)?,
                    &f.metadata().map_err(error)?,
                ) {
                    return Err(Error::Disconnected);
                }
                Output::File(f)
            }
            Err(Error::Permission) => logind(&path)?,
            Err(e) => return Err(e),
        };
        let k = Self {
            path,
            dir,
            requested,
            actual,
            max,
            output,
        };
        k.still_unique()?;
        Ok(k)
    }

    fn bound(&self) -> Result<(), Error> {
        let current = fs::metadata(&self.path).map_err(error)?;
        if same_inode(&self.dir.metadata().map_err(error)?, &current) {
            Ok(())
        } else {
            Err(Error::Disconnected)
        }
    }
}
impl Knob for SysfsKnob {
    fn read(&self) -> Result<Reading, Error> {
        self.bound()?;
        let max = numeric(&self.max)?;
        let raw = numeric(&self.requested)?;
        let actual = numeric(&self.actual)?;
        if max < 2 || raw > max || actual > max {
            return Err(Error::RangeChanged);
        }
        Ok(Reading { max, raw, actual })
    }
    fn still_unique(&self) -> Result<(), Error> {
        if one_device(Path::new(SYSFS))? != self.path {
            return Err(Error::Disconnected);
        }
        self.bound()
    }
    fn write(&mut self, raw: u32) -> Result<(), Error> {
        self.bound()?;
        match &self.output {
            Output::File(f) => {
                let val = format!("{raw}\n");
                let n = f.write_at(val.as_bytes(), 0).map_err(error)?;
                if n == val.len() {
                    Ok(())
                } else {
                    Err(Error::Readback)
                }
            }
            Output::Logind(name, c) => c
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1/session/auto",
                    Some("org.freedesktop.login1.Session"),
                    "SetBrightness",
                    &("backlight", name.as_str(), raw),
                )
                .map(|_| ())
                .map_err(|e| {
                    hikari_px::logln!("hikari: {e}");
                    match e {
                        zbus::Error::MethodError(..) => Error::Permission,
                        _ => Error::Io,
                    }
                }),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Request {
    rev: u64,
    episode: u64,
    percent: Option<u8>,
    suspended: bool,
    preview: bool,
    needs_live_demand: bool,
    manual_episode: Option<u64>,
    quit: bool,
}
impl Request {
    fn frozen(self) -> bool {
        self.preview || self.needs_live_demand
    }
}

#[derive(Default)]
struct Mail {
    request: Request,
    status: Status,
    step_at: Option<Instant>,
    done: bool,
}

type Shared = (Mutex<Mail>, Condvar);

/// Одно состояние (без очереди значений), одна нить. До первого живого действия
/// нет ни нити, ни доступа к sysfs от Flow; штатный наблюдатель Hikari живёт отдельно.
pub(crate) struct Brightness {
    mail: Arc<Shared>,
    spawned: bool,
}

impl Brightness {
    pub(crate) fn system() -> Self {
        Self {
            mail: Arc::default(),
            spawned: false,
        }
    }

    pub(crate) fn status(&self) -> Status {
        let m = self.mail.0.lock().unwrap();
        if m.step_at.is_some_and(|start| start.elapsed() >= BUDGET) {
            Status::Failed(Error::Timeout)
        } else {
            m.status
        }
    }

    pub(crate) fn set_desired(&mut self, percent: Option<u8>) {
        let mut m = self.mail.0.lock().unwrap();
        if m.request.quit || m.request.preview {
            return;
        }
        if !m.request.needs_live_demand && m.request.percent == percent {
            return;
        }
        m.request.needs_live_demand = false;
        if m.request.percent.is_none() && percent.is_some() {
            m.request.episode = m.request.episode.wrapping_add(1);
        }
        m.request.percent = percent;
        m.request.rev = m.request.rev.wrapping_add(1);
        m.status = if self.spawned {
            Status::Pending
        } else {
            Status::Idle
        };
        drop(m);
        self.wake();
    }

    /// Test не применяет и не откатывает яркость. До очередного живого
    /// `set_desired` после выхода предыдущий запрос также не выполняем.
    pub(crate) fn set_preview(&mut self, preview: bool) {
        let mut m = self.mail.0.lock().unwrap();
        if m.request.quit || m.request.preview == preview {
            return;
        }
        m.request.preview = preview;
        m.request.needs_live_demand = true;
        m.request.rev = m.request.rev.wrapping_add(1);
        m.status = Status::Idle;
        self.mail.1.notify_one();
    }

    pub(crate) fn set_suspended(&mut self, suspended: bool) {
        let mut m = self.mail.0.lock().unwrap();
        if m.request.quit || m.request.suspended == suspended {
            return;
        }
        m.request.suspended = suspended;
        m.request.rev = m.request.rev.wrapping_add(1);
        if self.spawned && m.request.percent.is_some() {
            m.status = Status::Pending;
        }
        drop(m);
        self.wake();
    }

    /// Вызывать непосредственно перед явной ручной записью из панели. Хоткеи и
    /// сторонние процессы также обнаруживаются сравнением raw-состояния.
    pub(crate) fn manual_override(&mut self) {
        let mut m = self.mail.0.lock().unwrap();
        if m.request.quit
            || (!self.spawned && m.request.percent.is_none())
            || m.request.manual_episode == Some(m.request.episode)
        {
            return;
        }
        m.request.manual_episode = Some(m.request.episode);
        m.request.rev = m.request.rev.wrapping_add(1);
        m.status = Status::UserOverride;
        self.mail.1.notify_one();
    }

    fn wake(&mut self) {
        if !self.spawned {
            let req = self.mail.0.lock().unwrap().request;
            if req.quit || req.suspended || req.frozen() || req.percent.is_none() {
                return;
            }
            if req.manual_episode == Some(req.episode) {
                return;
            }
            if !safe(req.percent.unwrap()) {
                self.mail.0.lock().unwrap().status = Status::Failed(Error::Unsafe);
                return;
            }
            let mail = Arc::clone(&self.mail);
            self.spawned = true;
            self.mail.0.lock().unwrap().status = Status::Pending;
            if std::thread::Builder::new()
                .name("hikari-flow-brightness".into())
                .spawn(move || worker(&mail, SysfsKnob::open))
                .is_err()
            {
                let mut m = self.mail.0.lock().unwrap();
                m.done = true;
                m.status = Status::Failed(Error::Worker);
                return;
            }
        }
        self.mail.1.notify_one();
    }

    /// Перед выходом/re-exec. Ожидание ограничено; аварийное завершение процесса
    /// драйвер автоматически не откатывает. Не задерживаем живой UI при lock/off.
    pub(crate) fn shutdown(&mut self, timeout: Duration) -> bool {
        let mut m = self.mail.0.lock().unwrap();
        if !self.spawned {
            return true;
        }
        if !m.request.quit {
            m.request.quit = true;
            m.request.rev = m.request.rev.wrapping_add(1);
            self.mail.1.notify_one();
        }
        let Ok((m, _)) = self.mail.1.wait_timeout_while(m, timeout, |m| !m.done) else {
            return false;
        };
        m.done && !matches!(m.status, Status::Failed(_))
    }
}
impl Drop for Brightness {
    fn drop(&mut self) {
        let _ = self.shutdown(Duration::from_millis(100));
    }
}

struct Lease<K> {
    knob: K,
    episode: u64,
    initial: u32,
    max: u32,
    last: u32,
    attempted: Option<u32>,
    applied: bool,
}
impl<K: Knob> Lease<K> {
    fn read(&self) -> Result<Reading, Error> {
        let r = self.knob.read()?;
        if r.max == self.max {
            Ok(r)
        } else {
            Err(Error::RangeChanged)
        }
    }

    fn matches(&self, r: Reading) -> bool {
        // requested хранит последнее управление, включая аппаратные клавиши.
        // actual может обновляться позже или стать нулём при DPMS, без ручной записи.
        r.raw == self.last
    }

    fn release(
        &mut self,
        within_budget: impl Fn() -> bool,
        manual: impl Fn() -> bool,
        live_or_safety: impl Fn() -> bool,
    ) -> Result<Status, Error> {
        if (!self.applied || self.last == self.initial) && self.attempted.is_none() {
            return Ok(Status::Idle);
        }
        let r = self.read()?;
        if self.attempted.take() == Some(r.raw) {
            // Подтверждение после ошибки/задержки первого readback. Откат только
            // нашего точного raw, на том же FD и при отсутствии ручного запроса.
            self.last = r.raw;
            self.applied = true;
        }
        if !self.matches(r) {
            return Ok(Status::UserOverride);
        }
        if self.last == self.initial {
            return Ok(Status::Idle);
        }
        if manual() {
            return Ok(Status::UserOverride);
        }
        if !live_or_safety() {
            return Ok(Status::Pending);
        }
        if !within_budget() {
            return Err(Error::Timeout);
        }
        // Не выбираем другой экран. Сравнение непосредственно перед записью всё
        // равно не CAS относительно параллельного firmware/hotkey/sysfs writer.
        self.knob.write(self.initial)?;
        let r = self.read()?;
        if r.raw != self.initial {
            return Err(Error::Readback);
        }
        self.last = r.raw;
        self.applied = false;
        Ok(Status::Idle)
    }

    fn use_value(&mut self, percent: u8, allow: impl Fn() -> bool) -> Result<Status, Error> {
        self.knob.still_unique()?;
        let r = self.read()?;
        if !self.matches(r) {
            return Ok(Status::UserOverride);
        }
        if r.actual == 0 || r.raw == 0 {
            return Err(Error::Off);
        }
        let target = raw_percent(self.max, percent)?;
        if !allow() {
            return Ok(Status::Pending);
        }
        if r.raw != target {
            self.attempted = Some(target);
            let written = self.knob.write(target);
            // Даже ошибка драйвера может оставить запрошенное значение. Если
            // менялось и readback подтвердил наш raw, сохраняем право отката.
            let r = self.read()?;
            self.attempted = None;
            if r.raw != target {
                return Err(written.err().unwrap_or(Error::Readback));
            }
            self.last = r.raw;
            self.applied = true;
            written?;
            if r.actual == 0 {
                return Err(Error::Readback);
            }
        }
        if !allow() {
            return Ok(Status::Pending);
        }
        Ok(Status::Held(percent))
    }
}

struct Controller<K> {
    lease: Option<Lease<K>>,
    suppressed: Option<(u64, Status)>,
    cleanup_error: Option<Error>,
}
impl<K: Knob> Default for Controller<K> {
    fn default() -> Self {
        Self {
            lease: None,
            suppressed: None,
            cleanup_error: None,
        }
    }
}
impl<K: Knob> Controller<K> {
    fn tick(
        &mut self,
        req: Request,
        open: &impl Fn() -> Result<K, Error>,
        latest: impl Fn() -> Request,
        started: Instant,
    ) -> Status {
        let budget = || started.elapsed() < BUDGET;
        let allow = || budget() && latest().rev == req.rev;
        let manual_for = |episode| latest().manual_episode == Some(episode);
        let live_or_safety = || !latest().frozen() || req.quit || req.suspended;
        if self.lease.as_ref().is_some_and(|l| manual_for(l.episode)) {
            // Ручное действие имеет приоритет, даже если его собственный запрос
            // пока в очереди другого адаптера и sysfs ещё не отразил изменение.
            self.lease = None;
        }
        if req.frozen() && !req.quit && !req.suspended {
            return Status::Idle;
        }
        if self
            .lease
            .as_ref()
            .is_some_and(|l| l.episode != req.episode)
            || req.quit
            || req.percent.is_none()
            || req.suspended
        {
            if let Some(l) = self.lease.as_mut() {
                let episode = l.episode;
                let status = match l.release(budget, || manual_for(episode), live_or_safety) {
                    Ok(Status::Pending) => return Status::Pending,
                    Ok(status) => status,
                    Err(e) => {
                        self.cleanup_error = Some(e);
                        Status::Failed(e)
                    }
                };
                if status != Status::Idle {
                    self.lease = None;
                    self.suppressed = Some((episode, status));
                    return status;
                }
            }
            if req.quit || req.percent.is_none() || !req.suspended {
                self.lease = None;
            }
            // Пока экран заперт, сохраняем только исходную ссылку, чтобы не
            // присвоить другую подсветку и не перезаписать ручное изменение после unlock.
            if req.quit {
                return self.cleanup_error.map_or(Status::Idle, Status::Failed);
            }
            if req.percent.is_none() || req.suspended {
                return Status::Idle;
            }
        }
        if manual_for(req.episode) {
            return Status::UserOverride;
        }
        if let Some((_, status)) = self.suppressed.filter(|(e, _)| *e == req.episode) {
            // Если Test застал неудачную запись, откат ждёт живого запроса.
            if let Status::Failed(e) = status {
                if self.lease.is_some() {
                    return self.fail(req.episode, e, manual_for, live_or_safety);
                }
            }
            return status;
        }
        let percent = req.percent.unwrap();
        let outcome = (|| {
            if !safe(percent) {
                return Err(Error::Unsafe);
            }
            if !allow() {
                return Ok(Status::Pending);
            }
            if self.lease.is_none() {
                let knob = open()?;
                let r = knob.read()?;
                if r.raw == 0 || r.actual == 0 {
                    return Err(Error::Off);
                }
                self.lease = Some(Lease {
                    knob,
                    episode: req.episode,
                    max: r.max,
                    initial: r.raw,
                    last: r.raw,
                    attempted: None,
                    applied: false,
                });
            }
            self.lease.as_mut().unwrap().use_value(percent, &allow)
        })();
        if !budget() && !matches!(outcome, Ok(Status::UserOverride)) {
            // Поздний подтверждённый write можно откатить при том же устройстве
            // и неизменном raw. Никаких повторов/подмены устройства при таймауте.
            return self.fail(req.episode, Error::Timeout, manual_for, live_or_safety);
        }
        match outcome {
            Ok(Status::UserOverride) => {
                self.lease = None;
                self.suppressed = Some((req.episode, Status::UserOverride));
                Status::UserOverride
            }
            Ok(status) => status,
            Err(e) => self.fail(req.episode, e, manual_for, live_or_safety),
        }
    }

    fn fail(
        &mut self,
        episode: u64,
        e: Error,
        manual_for: impl Fn(u64) -> bool,
        live_or_safety: impl Fn() -> bool,
    ) -> Status {
        let started = Instant::now();
        let status = if let Some(mut l) = self.lease.take() {
            let lease_episode = l.episode;
            match l.release(
                || started.elapsed() < BUDGET,
                || manual_for(lease_episode),
                live_or_safety,
            ) {
                Ok(Status::Pending) => {
                    self.lease = Some(l);
                    self.suppressed = Some((episode, Status::Failed(e)));
                    return Status::Pending;
                }
                Ok(Status::UserOverride) => Status::UserOverride,
                Ok(_) => Status::Failed(e),
                Err(cleanup) => {
                    self.cleanup_error = Some(cleanup);
                    Status::Failed(e)
                }
            }
        } else {
            Status::Failed(e)
        };
        self.suppressed = Some((episode, status));
        status
    }
}

fn worker<K: Knob>(mail: &Shared, open: impl Fn() -> Result<K, Error>) {
    let mut engine = Controller::default();
    loop {
        let started = Instant::now();
        let req = {
            let mut m = mail.0.lock().unwrap();
            m.step_at = Some(started);
            m.request
        };
        let status = engine.tick(req, &open, || mail.0.lock().unwrap().request, started);
        let mut m = mail.0.lock().unwrap();
        m.step_at = None;
        if m.request.rev != req.rev {
            continue;
        }
        m.status = status;
        if req.quit {
            m.done = true;
            mail.1.notify_all();
            return;
        }
        let unchanged = |m: &mut Mail| m.request.rev == req.rev;
        if req.percent.is_some()
            && !req.suspended
            && !req.frozen()
            && matches!(status, Status::Held(_) | Status::Pending)
        {
            drop(mail.1.wait_timeout_while(m, POLL, unchanged).unwrap());
        } else {
            drop(mail.1.wait_while(m, unchanged).unwrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// на живом ноутбуке: пишет ту же яркость, что стоит, — на экране ничего не меняется
    #[test]
    #[ignore]
    fn live_write_same_value() {
        let mut k = SysfsKnob::open().unwrap();
        let r = k.read().unwrap();
        k.write(r.raw).unwrap();
        assert_eq!(k.read().unwrap().raw, r.raw);
        eprintln!("через logind: {}", matches!(k.output, Output::Logind(..)));
    }

    #[derive(Debug)]
    struct Fake {
        generation: u64,
        count: usize,
        reading: Reading,
        writes: Vec<u32>,
        drop_write: bool,
        stop_after_write: Option<Duration>,
    }
    impl Default for Fake {
        fn default() -> Self {
            Self {
                generation: 1,
                count: 1,
                reading: Reading {
                    raw: 82,
                    actual: 82,
                    max: 100,
                },
                writes: vec![],
                drop_write: false,
                stop_after_write: None,
            }
        }
    }
    #[derive(Clone)]
    struct FakeKnob {
        fake: Arc<Mutex<Fake>>,
        generation: u64,
    }
    impl Knob for FakeKnob {
        fn read(&self) -> Result<Reading, Error> {
            let f = self.fake.lock().unwrap();
            if f.generation == self.generation {
                Ok(f.reading)
            } else {
                Err(Error::Disconnected)
            }
        }
        fn still_unique(&self) -> Result<(), Error> {
            let f = self.fake.lock().unwrap();
            if f.generation != self.generation {
                Err(Error::Disconnected)
            } else if f.count != 1 {
                Err(Error::Ambiguous)
            } else {
                Ok(())
            }
        }
        fn write(&mut self, raw: u32) -> Result<(), Error> {
            let pause = {
                let mut f = self.fake.lock().unwrap();
                if f.generation != self.generation {
                    return Err(Error::Disconnected);
                }
                f.writes.push(raw);
                if !f.drop_write {
                    f.reading.raw = raw;
                }
                f.stop_after_write.take()
            };
            if let Some(pause) = pause {
                std::thread::sleep(pause);
            }
            Ok(())
        }
    }
    fn open(f: &Arc<Mutex<Fake>>) -> Result<FakeKnob, Error> {
        let t = f.lock().unwrap();
        if t.count != 1 {
            return Err(Error::Ambiguous);
        }
        Ok(FakeKnob {
            fake: f.clone(),
            generation: t.generation,
        })
    }
    fn step(c: &mut Controller<FakeKnob>, f: &Arc<Mutex<Fake>>, q: Request) -> Status {
        c.tick(q, &|| open(f), || q, Instant::now())
    }
    fn req(percent: u8) -> Request {
        Request {
            episode: 1,
            rev: 1,
            percent: Some(percent),
            ..Default::default()
        }
    }

    #[test]
    fn stable_endpoint_updates_share_original_raw_and_restore_once() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let mut q = req(40);
        assert_eq!(step(&mut c, &f, q), Status::Held(40));
        // Actual may lag in hardware while requested already confirms our change.
        f.lock().unwrap().reading.actual = 40;
        assert_eq!(step(&mut c, &f, q), Status::Held(40));
        q.percent = Some(25);
        q.rev += 1;
        assert_eq!(step(&mut c, &f, q), Status::Held(25));
        q.percent = None;
        q.rev += 1;
        assert_eq!(step(&mut c, &f, q), Status::Idle);
        assert_eq!(step(&mut c, &f, q), Status::Idle);
        assert_eq!(f.lock().unwrap().writes, [40, 25, 82]);
    }

    #[test]
    fn explicit_and_outside_manual_writes_are_not_overridden_in_same_episode() {
        for explicit in [true, false] {
            let f: Arc<Mutex<Fake>> = Arc::default();
            let mut c = Controller::default();
            let mut q = req(40);
            step(&mut c, &f, q);
            if explicit {
                q.manual_episode = Some(q.episode);
            } else {
                f.lock().unwrap().reading.raw = 62;
            }
            q.percent = Some(25);
            q.rev += 1;
            assert_eq!(step(&mut c, &f, q), Status::UserOverride);
            assert_eq!(step(&mut c, &f, q), Status::UserOverride);
            q.percent = None;
            q.rev += 1;
            assert_eq!(step(&mut c, &f, q), Status::Idle);
            assert_eq!(f.lock().unwrap().writes, [40]);
        }
    }

    #[test]
    fn locks_release_and_do_not_steal_manual_changes_after_unlock() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let mut q = req(40);
        step(&mut c, &f, q);
        q.suspended = true;
        q.rev += 1;
        f.lock().unwrap().reading.actual = 0;
        assert_eq!(step(&mut c, &f, q), Status::Idle);
        f.lock().unwrap().reading = Reading {
            raw: 59,
            actual: 59,
            max: 100,
        };
        q.suspended = false;
        q.rev += 1;
        assert_eq!(step(&mut c, &f, q), Status::UserOverride);
        assert_eq!(f.lock().unwrap().writes, [40, 82]);
    }

    #[test]
    fn same_name_replacement_scale_change_and_new_ambiguity_do_not_transfer_control() {
        for kind in 0..3 {
            let f: Arc<Mutex<Fake>> = Arc::default();
            let mut c = Controller::default();
            let mut q = req(40);
            step(&mut c, &f, q);
            {
                let mut k = f.lock().unwrap();
                match kind {
                    0 => k.generation += 1,
                    1 => k.reading.max = 200,
                    _ => k.count = 2,
                }
            }
            q.percent = Some(30);
            q.rev += 1;
            let msg = [Error::Disconnected, Error::RangeChanged, Error::Ambiguous][kind];
            assert_eq!(step(&mut c, &f, q), Status::Failed(msg));
            assert_eq!(step(&mut c, &f, q), Status::Failed(msg));
            // Второй экран не мешает откату прежнего, если старый ID и шкала совпадают.
            assert_eq!(
                f.lock().unwrap().writes,
                if kind == 2 { &[40, 82][..] } else { &[40][..] }
            );
        }
    }

    #[test]
    fn unsafe_dark_and_unconfirmed_values_are_not_retried() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        assert_eq!(raw_percent(100, 0), Err(Error::Unsafe));
        assert_eq!(raw_percent(1, MIN_PERCENT), Err(Error::RangeChanged));
        assert_eq!(raw_percent(17, MIN_PERCENT), Ok(2));
        assert_eq!(step(&mut c, &f, req(9)), Status::Failed(Error::Unsafe));
        assert!(f.lock().unwrap().writes.is_empty());
        let mut c = Controller::default();
        f.lock().unwrap().reading.actual = 0;
        assert_eq!(step(&mut c, &f, req(40)), Status::Failed(Error::Off));
        assert!(f.lock().unwrap().writes.is_empty());
        let mut c = Controller::default();
        f.lock().unwrap().reading.actual = 82;
        f.lock().unwrap().drop_write = true;
        assert_eq!(step(&mut c, &f, req(40)), Status::Failed(Error::Readback));
        assert_eq!(step(&mut c, &f, req(40)), Status::Failed(Error::Readback));
        assert_eq!(f.lock().unwrap().writes, [40]);
    }

    #[test]
    fn stale_request_and_expired_begin_never_write_requested_value() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let mut q = req(40);
        let newer = Request {
            rev: q.rev + 1,
            percent: None,
            ..q
        };
        assert_eq!(
            c.tick(q, &|| open(&f), || newer, Instant::now()),
            Status::Pending
        );
        assert_eq!(
            c.tick(q, &|| open(&f), || q, Instant::now() - BUDGET),
            Status::Failed(Error::Timeout)
        );
        q.rev += 2;
        assert_eq!(step(&mut c, &f, q), Status::Failed(Error::Timeout));
        assert!(f.lock().unwrap().writes.is_empty());
    }

    #[test]
    fn equal_manual_slider_after_off_cancels_queued_or_not_yet_written_restore() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let live = req(40);
        assert_eq!(step(&mut c, &f, live), Status::Held(40));
        // Подставляем только исходящую регистрацию воркера. Никаких операций sysfs.
        let mut controller = Brightness {
            spawned: true,
            mail: Arc::default(),
        };
        controller.mail.0.lock().unwrap().request = live;
        controller.set_desired(None);
        let off = controller.mail.0.lock().unwrap().request;
        assert_eq!(off.percent, None);
        controller.manual_override(); // тот же raw 40, внешнее наблюдение не помогает
        let manual = controller.mail.0.lock().unwrap().request;
        assert_eq!(manual.manual_episode, Some(live.episode));
        assert_eq!(step(&mut c, &f, manual), Status::Idle);
        assert_eq!(f.lock().unwrap().writes, [40]);
        controller.mail.0.lock().unwrap().done = true;

        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        assert_eq!(step(&mut c, &f, live), Status::Held(40));
        let checks = std::cell::Cell::new(0);
        let latest = || {
            checks.set(checks.get() + 1);
            if checks.get() == 1 {
                off
            } else {
                manual
            }
        };
        assert_eq!(
            c.tick(off, &|| open(&f), latest, Instant::now()),
            Status::UserOverride
        );
        assert_eq!(f.lock().unwrap().writes, [40]);
        assert_eq!(c.cleanup_error, None);
    }

    #[test]
    fn preview_invalidates_queued_changes_and_waits_for_fresh_input() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let mut h = Brightness {
            spawned: true,
            mail: Arc::default(),
        };
        let live = req(40);
        h.mail.0.lock().unwrap().request = live;
        assert_eq!(step(&mut c, &f, live), Status::Held(40));
        let queued = Request {
            rev: 2,
            percent: Some(33),
            ..live
        };
        h.mail.0.lock().unwrap().request = queued;
        h.set_preview(true);
        let test = h.mail.0.lock().unwrap().request;
        assert_eq!(
            c.tick(queued, &|| open(&f), || test, Instant::now()),
            Status::Pending
        );
        h.set_desired(Some(12)); // подставные настройки
        assert_eq!(h.mail.0.lock().unwrap().request.percent, Some(33));
        assert_eq!(step(&mut c, &f, test), Status::Idle);
        assert_eq!(f.lock().unwrap().writes, [40]);
        h.set_preview(false);
        let awaiting = h.mail.0.lock().unwrap().request;
        assert!(awaiting.frozen());
        assert_eq!(step(&mut c, &f, awaiting), Status::Idle);
        h.set_desired(Some(33)); // тот же запрос принимается заново только после Test
        let fresh = h.mail.0.lock().unwrap().request;
        assert!(!fresh.frozen());
        assert_eq!(step(&mut c, &f, fresh), Status::Held(33));
        assert_eq!(f.lock().unwrap().writes, [40, 33]);
        h.mail.0.lock().unwrap().done = true;
    }

    #[test]
    fn preview_defers_pending_restore_but_real_lock_still_restores() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let live = req(40);
        assert_eq!(step(&mut c, &f, live), Status::Held(40));
        let finishing = Request {
            rev: 2,
            percent: None,
            ..live
        };
        let test = Request {
            rev: 3,
            preview: true,
            ..finishing
        };
        assert_eq!(
            c.tick(finishing, &|| open(&f), || test, Instant::now()),
            Status::Pending
        );
        assert_eq!(step(&mut c, &f, test), Status::Idle);
        assert_eq!(f.lock().unwrap().writes, [40]);
        assert_eq!(
            step(
                &mut c,
                &f,
                Request {
                    suspended: true,
                    rev: 4,
                    ..test
                }
            ),
            Status::Idle
        );
        assert_eq!(f.lock().unwrap().writes, [40, 82]);
    }

    #[test]
    fn failed_restore_cannot_turn_into_success_when_exit_follows_off() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let live = req(40);
        assert_eq!(step(&mut c, &f, live), Status::Held(40));
        f.lock().unwrap().drop_write = true;
        let off = Request {
            rev: 2,
            percent: None,
            ..live
        };
        assert_eq!(step(&mut c, &f, off), Status::Failed(Error::Readback));
        assert_eq!(
            step(
                &mut c,
                &f,
                Request {
                    rev: 3,
                    quit: true,
                    ..off
                }
            ),
            Status::Failed(Error::Readback)
        );
        assert_eq!(f.lock().unwrap().writes, [40, 82]);
    }

    #[test]
    fn late_confirmed_write_and_graceful_exit_restore_original_only_once() {
        let f: Arc<Mutex<Fake>> = Arc::default();
        let mut c = Controller::default();
        let q = req(40);
        f.lock().unwrap().stop_after_write = Some(BUDGET + Duration::from_millis(5));
        assert_eq!(step(&mut c, &f, q), Status::Failed(Error::Timeout));
        assert_eq!(f.lock().unwrap().writes, [40, 82]);
        let mut c = Controller::default();
        let q = Request { episode: 2, ..q };
        step(&mut c, &f, q);
        let exit = Request {
            rev: q.rev + 1,
            quit: true,
            ..q
        };
        assert_eq!(step(&mut c, &f, exit), Status::Idle);
        assert_eq!(f.lock().unwrap().writes, [40, 82, 40, 82]);
    }
}
