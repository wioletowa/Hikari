//! Телефон: только клиент локального IPC hikari-connect. Никакого демона, LAN-сканирования,
//! чтения буфера или приёма файлов в Hikari. Не выбираем устройство по индексу/имени.
use crate::app::{App, Msg, State};
use crate::font::PX;
use crate::gfx::R;
use crate::ui::{Act, Tone, Ui};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

type ErrMsg = &'static str;
type Res<T> = Result<T, ErrMsg>;
const MISSING: &str = "Служба Hikari Connect не запущена.";
const FAILED: &str = "Служба не ответила или не поддерживает этот запрос.";
const CHANGED: &str = "Телефон или запрос изменился. Обнови список.";
const FILE_BAD: &str = "Файл изменился или недоступен. Выбери его заново.";
const MAX: usize = 2 << 20;
fn clean(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(*c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).take(n).collect()
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Device {
    id: String,
    name: String,
    online: bool,
    paired: bool,
    pairing: String,
    code: String,
    battery: Option<Battery>,
    can: Caps,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Caps {
    ring: bool,
    share: bool,
}
#[derive(Clone, Debug, Deserialize)]
struct Battery {
    charge: i32,
    charging: bool,
}
#[derive(Deserialize)]
struct Snapshot {
    v: u32,
    devices: Vec<Device>,
}
#[derive(Deserialize)]
struct Answer<T> {
    ok: bool,
    state: Option<T>,
}
#[derive(Clone, Debug)]
pub(crate) struct Chosen {
    path: PathBuf,
    stamp: (u64, u64, u64, i64, i64, i64, i64),
}
impl Chosen {
    fn new(path: PathBuf) -> Res<Self> {
        if !path.is_absolute() || path.to_str().is_none() {
            return Err(FILE_BAD);
        }
        let m = path.symlink_metadata().map_err(|_| FILE_BAD)?;
        if !m.is_file() {
            return Err(FILE_BAD);
        }
        let path = path.canonicalize().map_err(|_| FILE_BAD)?;
        Ok(Self {
            path,
            stamp: (
                m.dev(),
                m.ino(),
                m.size(),
                m.ctime(),
                m.ctime_nsec(),
                m.mtime(),
                m.mtime_nsec(),
            ),
        })
    }
    fn validate(&self) -> Res<()> {
        if Self::new(self.path.clone())?.stamp == self.stamp {
            Ok(())
        } else {
            Err(FILE_BAD)
        }
    }
}
// Каждая кнопка хранит id нарисованного устройства, а не номер строки после обновления.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Click {
    Refresh,
    Select(String),
    Ring(String),
    Choose(String),
    Confirm(String),
    Cancel,
    Accept(String, String),
}
#[derive(Default)]
pub(crate) struct Panel {
    visit: std::sync::Arc<()>,
    devices: Vec<Device>,
    selected: Option<String>,
    pending: Option<(String, Chosen)>,
    busy: bool,
    notice: String,
}
pub(crate) enum Reply {
    Devices(Res<Vec<Device>>),
    Done(Res<&'static str>),
    Pick(String, Res<Option<Chosen>>),
}
fn tr(s: &str) -> &str {
    crate::i18n::tr(s)
}
fn runtime() -> Res<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() })));
    let m = dir.symlink_metadata().map_err(|_| MISSING)?;
    if !dir.is_absolute()
        || !m.is_dir()
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o077 != 0
    {
        return Err(MISSING);
    }
    Ok(dir.join("hikari-connect.sock"))
}
struct Peer(BufReader<UnixStream>);
impl Peer {
    fn open(socket: &Path) -> Res<Self> {
        let meta = socket.symlink_metadata().map_err(|_| MISSING)?;
        if !meta.file_type().is_socket()
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0
        {
            return Err(MISSING);
        }
        let s = UnixStream::connect(socket).map_err(|_| MISSING)?;
        use std::os::fd::AsRawFd;
        let mut cred = libc::ucred {
            pid: 0,
            uid: u32::MAX,
            gid: u32::MAX,
        };
        let mut n = std::mem::size_of_val(&cred) as libc::socklen_t;
        // SAFETY: Linux пишет SO_PEERCRED в переданный буфер известного размера.
        let rc = unsafe {
            libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut n,
            )
        };
        if rc != 0 || cred.uid != unsafe { libc::geteuid() } {
            return Err(MISSING);
        }
        let time = Some(Duration::from_secs(3));
        s.set_read_timeout(time).map_err(|_| FAILED)?;
        s.set_write_timeout(time).map_err(|_| FAILED)?;
        Ok(Self(BufReader::new(s)))
    }
    fn call<T: serde::de::DeserializeOwned>(&mut self, obj: &Value) -> Res<Answer<T>> {
        let s = self.0.get_mut();
        serde_json::to_writer(&mut *s, obj).map_err(|_| FAILED)?;
        s.write_all(b"\n").map_err(|_| FAILED)?;
        let mut line = Vec::new();
        (&mut self.0)
            .take(MAX as u64 + 1)
            .read_until(b'\n', &mut line)
            .map_err(|_| FAILED)?;
        if line.len() > MAX || line.last() != Some(&b'\n') {
            return Err(FAILED);
        }
        let a: Answer<T> = serde_json::from_slice(&line).map_err(|_| FAILED)?;
        if a.ok {
            Ok(a)
        } else {
            Err("Служба отклонила запрос. Обнови список и проверь телефон.")
        }
    }
    fn devices(&mut self) -> Res<Vec<Device>> {
        let s = self
            .call::<Snapshot>(&json!({"cmd":"state"}))?
            .state
            .ok_or(FAILED)?;
        if s.v != 1 || s.devices.len() > 256 {
            return Err(FAILED);
        }
        let mut all = s.devices;
        let mut seen = std::collections::HashSet::new();
        if all.iter().any(|d| {
            d.id.is_empty()
                || d.id.len() > 128
                || !d
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                || !seen.insert(d.id.as_str())
        }) {
            return Err(FAILED);
        }
        for d in &mut all {
            d.name = clean(&d.name, 60);
            if d.name.is_empty() {
                d.name = d.id.clone()
            }
            if clean(&d.code, 96) != d.code {
                d.code.clear()
            }
        }
        all.sort_by(|a, b| {
            (!a.online, !a.paired, &a.name, &a.id).cmp(&(!b.online, !b.paired, &b.name, &b.id))
        });
        Ok(all)
    }
    fn action(&mut self, click: Click, chosen: Option<Chosen>) -> Res<&'static str> {
        let ds = self.devices()?;
        let (id, kind) = match &click {
            Click::Ring(id) => (id, "ring"),
            Click::Confirm(id) => (id, "send"),
            Click::Accept(id, _) => (id, "accept"),
            _ => return Err(CHANGED),
        };
        let d = ds.iter().find(|d| &d.id == id && d.online).ok_or(CHANGED)?;
        if ds.iter().any(|other| {
            other.id != *id
                && other
                    .name
                    .to_ascii_lowercase()
                    .contains(&id.to_ascii_lowercase())
        }) {
            return Err(CHANGED);
        }
        let mut cmd = json!({"cmd":kind,"dev":id});
        let msg = match click {
            Click::Ring(_) if d.paired && d.can.ring => "Запрос на звонок передан службе.",
            Click::Accept(_, code)
                if !d.paired && d.pairing == "incoming" && !code.is_empty() && d.code == code =>
            {
                "Подтверждение передано. Обнови список после сопряжения."
            }
            Click::Confirm(_) if d.paired && d.can.share => {
                let file = chosen.ok_or(FILE_BAD)?;
                file.validate()?;
                cmd["files"] = json!([file.path.to_str().ok_or(FILE_BAD)?]);
                "Файл передан службе для отправки."
            }
            _ => return Err(CHANGED),
        };
        self.call::<serde::de::IgnoredAny>(&cmd)?;
        Ok(msg)
    }
}
fn pick() -> Res<Option<Chosen>> {
    use std::process::Command;
    let title = tr("Выбрать файл для телефона");
    let ret = if crate::proc::which("zenity") {
        Command::new("zenity")
            .args(["--file-selection", "--title", title])
            .output()
    } else if crate::proc::which("kdialog") {
        Command::new("kdialog")
            .args(["--title", title, "--getopenfilename"])
            .output()
    } else {
        return Err("Нужен zenity или kdialog для выбора файла.");
    }
    .map_err(|_| FILE_BAD)?;
    if !ret.status.success() {
        return if ret.status.code() == Some(1) {
            Ok(None)
        } else {
            Err(FILE_BAD)
        };
    }
    let path = std::str::from_utf8(&ret.stdout)
        .map_err(|_| FILE_BAD)?
        .strip_suffix('\n')
        .ok_or(FILE_BAD)?;
    Chosen::new(path.into()).map(Some)
}
impl App {
    pub(crate) fn phone_click(&mut self, c: Click) {
        let s = &mut self.st.phone;
        if s.busy {
            return;
        }
        match c {
            Click::Select(id) => {
                if s.devices.iter().any(|d| d.id == id) {
                    s.selected = Some(id);
                    s.pending = None;
                    s.notice.clear()
                }
            }
            Click::Cancel => {
                s.pending = None;
                s.notice.clear()
            }
            job => {
                let file = match &job {
                    Click::Refresh => {
                        s.pending = None;
                        None
                    }
                    Click::Ring(id)
                    | Click::Accept(id, _)
                    | Click::Choose(id)
                    | Click::Confirm(id) => {
                        if s.selected.as_ref() != Some(id) {
                            return;
                        }
                        if matches!(job, Click::Confirm(_)) {
                            if s.pending.as_ref().map(|(to, _)| to) != Some(id) {
                                return;
                            }
                            s.pending.take().map(|(_, f)| f)
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                s.busy = true;
                s.notice.clear();
                let tx = self.tx.clone();
                let visit = std::sync::Arc::downgrade(&s.visit);
                std::thread::spawn(move || {
                    let r = match job {
                        Click::Choose(id) => Reply::Pick(id, pick()),
                        Click::Refresh => {
                            Reply::Devices(runtime().and_then(|p| Peer::open(&p)?.devices()))
                        }
                        _ => Reply::Done(runtime().and_then(|p| Peer::open(&p)?.action(job, file))),
                    };
                    let _ = tx.send(Msg::Connect(visit, r));
                });
            }
        }
        self.dirty_panels()
    }
    pub(crate) fn phone_result(&mut self, visit: std::sync::Weak<()>, r: Reply) {
        if visit.upgrade().is_none() {
            return;
        }
        let s = &mut self.st.phone;
        s.busy = false;
        if !self.st.settings_shown
            || self.st.locked
            || self.st.config_test.is_some()
            || self.st.stab != "phone"
        {
            *s = Panel::default();
            return;
        }
        match r {
            Reply::Devices(Ok(ds)) => {
                if !ds.iter().any(|d| Some(&d.id) == s.selected.as_ref()) {
                    s.selected = None
                };
                s.devices = ds;
                s.notice = tr(if s.devices.is_empty() {
                    "Устройств пока нет."
                } else {
                    "Список обновлён."
                })
                .into()
            }
            Reply::Pick(id, Ok(Some(f))) if Some(&id) == s.selected.as_ref() => {
                s.pending = Some((id, f))
            }
            Reply::Pick(_, Ok(_)) => s.pending = None,
            Reply::Done(Ok(m)) => s.notice = tr(m).into(),
            Reply::Pick(_, Err(e)) => {
                s.pending = None;
                s.notice = tr(e).into();
            }
            Reply::Devices(Err(e)) | Reply::Done(Err(e)) => {
                s.devices.clear();
                s.selected = None;
                s.pending = None;
                s.notice = tr(e).into()
            }
        }
        self.dirty_panels()
    }
}
fn label(ui: &mut Ui, r: R, text: &str) {
    ui.text_in(PX, r, text, ui.t.text);
}
fn line(ui: &mut Ui, r: R, text: &str, n: usize) {
    ui.wrap(PX, r, text, ui.t.text_dim, n);
}
fn button(ui: &mut Ui, r: R, text: &str, icon: &str, on: bool, c: Click) {
    ui.button(r, text, icon, Tone::Plain, false, on, Act::Phone(c));
}
pub(crate) fn tab(ui: &mut Ui, st: &State, b: R) {
    view(ui, &st.phone, b)
}
fn view(ui: &mut Ui, s: &Panel, b: R) {
    let x = b.x;
    let w = b.w;
    let mut y = crate::settings::title(ui, x, b.y, w, "Hikari Connect");
    line(
        ui,
        R::new(x, y, w, 42),
        "Открой KDE Connect на телефоне. На компьютере отдельно запусти hikari-connect run.",
        2,
    );
    y += 48;
    let refresh_w = (ui.f.width(PX, tr("Обновить список")) + 44).clamp(148, (w - 128).max(148));
    button(
        ui,
        R::new(x, y, refresh_w, 30),
        "Обновить список",
        "reboot",
        !s.busy,
        Click::Refresh,
    );
    let status = if s.busy {
        tr("Подожди…")
    } else {
        &s.notice
    };
    line(
        ui,
        R::new(x + refresh_w + 14, y, w - refresh_w - 14, 40),
        status,
        2,
    );
    y += 49;
    y = crate::settings::title(ui, x, y, w, "Устройства");
    if s.devices.is_empty() {
        line(ui,R::new(x,y,w,54),"Нажми «Обновить список». Чтобы создать пару, отправь запрос из приложения на телефоне.",3);
        return;
    }
    for d in &s.devices {
        let yes = s.selected.as_ref() == Some(&d.id);
        let status = if !d.online {
            "Не в сети"
        } else if d.paired {
            "Сопряжён"
        } else if d.pairing == "incoming" {
            "Запрос пары"
        } else {
            "Не сопряжён"
        };
        let row = R::new(x, y, w, 31);
        ui.button(
            row,
            &format!("{}  ·  {}", d.name, tr(status)),
            "phone",
            if yes { Tone::Primary } else { Tone::Plain },
            yes,
            !s.busy,
            Act::Phone(Click::Select(d.id.clone())),
        );
        y += 35;
    }
    let Some(d) = s
        .devices
        .iter()
        .find(|d| Some(&d.id) == s.selected.as_ref())
    else {
        return;
    };
    y += 7;
    y = crate::settings::title(ui, x, y, w, "Выбранный телефон");
    label(ui, R::new(x, y, w, 20), &d.name);
    y += 23;
    line(ui, R::new(x, y, w, 24), &format!("ID: {}", d.id), 1);
    y += 28;
    if !d.online {
        line(
            ui,
            R::new(x, y, w, 40),
            "Телефон не в сети. Обнови список, когда он подключится.",
            2,
        );
        return;
    }
    if !d.paired {
        if d.pairing == "incoming" && !d.code.is_empty() {
            label(
                ui,
                R::new(x, y, w, 26),
                &format!("{}: {}", tr("Код на телефоне"), d.code),
            );
            y += 34;
            button(
                ui,
                R::new(x, y, w.min(330), 32),
                "Код совпадает · создать пару",
                "link",
                !s.busy,
                Click::Accept(d.id.clone(), d.code.clone()),
            );
        } else {
            line(
                ui,
                R::new(x, y, w, 44),
                "Запроси сопряжение в KDE Connect на телефоне, затем обнови список.",
                2,
            )
        }
        return;
    }
    let battery = d
        .battery
        .as_ref()
        .filter(|v| (0..=100).contains(&v.charge))
        .map(|v| {
            format!(
                "{}%{}",
                v.charge,
                if v.charging {
                    tr(" · заряжается")
                } else {
                    ""
                }
            )
        })
        .unwrap_or_else(|| tr("нет данных").into());
    label(
        ui,
        R::new(x, y, w, 22),
        &format!("{}: {}", tr("Заряд"), battery),
    );
    y += 32;
    if let Some((id, file)) = &s.pending {
        label(ui, R::new(x, y, w, 23), tr("Подтверди отправку файла"));
        y += 25;
        line(
            ui,
            R::new(x, y, w, 44),
            &clean(&file.path.to_string_lossy(), 320),
            2,
        );
        y += 48;
        let half = (w - 8) / 2;
        button(
            ui,
            R::new(x, y, half, 32),
            "Отправить файл",
            "send",
            !s.busy && id == &d.id && d.can.share,
            Click::Confirm(id.clone()),
        );
        button(
            ui,
            R::new(x + half + 8, y, half, 32),
            "Отмена",
            "close",
            !s.busy,
            Click::Cancel,
        );
    } else {
        let half = (w - 8) / 2;
        button(
            ui,
            R::new(x, y, half, 32),
            "Найти телефон",
            "bell",
            !s.busy && d.can.ring,
            Click::Ring(d.id.clone()),
        );
        button(
            ui,
            R::new(x + half + 8, y, half, 32),
            "Выбрать файл…",
            "folder",
            !s.busy && d.can.share,
            Click::Choose(d.id.clone()),
        );
    }
}

#[cfg(test)]
mod tests;
