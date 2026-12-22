// Слежение за буфером обмена (бывший Vortex) — на своём Wayland-соединении в своей нити:
// ext-data-control-v1, а без него — zwlr-data-control-v1. Новый выбор: лучший mime (PNG >
// другие картинки > text/uri-list > текст) читается через pipe во вспомогательной нити, там же
// разбирается и пишется на диск (clipstore::prepare); главной нити приходит готовое. Свой выбор
// шелл помечает mime OWNED — такой не записывается заново. В приват режиме содержимое у
// источника даже не запрашивается.

use crate::app::Msg;
use crate::clipstore::{self, Payload, Prepared};
use calloop::channel::Sender;
use std::collections::HashMap;
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use wayland_client::backend::ObjectId;
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1 as ext_device, ext_data_control_manager_v1 as ext_manager,
    ext_data_control_offer_v1 as ext_offer, ext_data_control_source_v1 as ext_source,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1 as wlr_device, zwlr_data_control_manager_v1 as wlr_manager,
    zwlr_data_control_offer_v1 as wlr_offer, zwlr_data_control_source_v1 as wlr_source,
};

/// метка своего выбора: такой не записывается заново
pub const OWNED: &str = "application/x-hikari-clipboard-owned";
/// Vortex ставил свою: пока он ещё запущен рядом, его выбор тоже не дублировать
const OWNED_VORTEX: &str = "application/x-vortex-owned";
/// менеджеры паролей (KeePassXC и др.) помечают секреты так
const SECRET: &str = "x-kde-passwordManagerHint";
const MAX_SIZE: usize = 64 * 1024 * 1024;
/// передача без движения дольше этого — брошена
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const TEXT_MIMES: &[&str] = &[
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "TEXT",
    "STRING",
];

pub enum Event {
    /// скопировали: уже прочитано, разобрано, с хэшем (картинка — на диске)
    Captured(Prepared),
    /// выбор опустел — обычно его владелец закрылся
    Cleared,
    /// нить умерла: без неё запись не идёт
    Died,
}

enum Command {
    Set {
        payload: Payload,
        only_if_empty: bool,
    },
}

/// общее у главной нити и нити Wayland
#[derive(Clone, Default)]
pub struct Shared {
    /// приват режим: копии даже не читаются
    pub private: Arc<AtomicBool>,
    /// выбором сейчас никто не владеет
    empty: Arc<AtomicBool>,
}

impl Shared {
    pub fn is_empty(&self) -> bool {
        self.empty.load(Ordering::SeqCst)
    }
}

pub struct Handle {
    commands: mpsc::Sender<Command>,
    wake: OwnedFd,
}

impl Handle {
    /// шелл становится владельцем буфера и отдаёт каждый mime из payload
    pub fn set(&self, payload: Payload) {
        self.send(Command::Set {
            payload,
            only_if_empty: false,
        });
    }

    /// то же, но только если выбор всё ещё пуст, когда до него дойдёт нить: свежая копия
    /// программы не будет перезаписана
    pub fn restore(&self, payload: Payload) {
        self.send(Command::Set {
            payload,
            only_if_empty: true,
        });
    }

    fn send(&self, cmd: Command) {
        if self.commands.send(cmd).is_err() {
            return;
        }
        let one = 1u64.to_ne_bytes();
        // SAFETY: eventfd, 8 байт
        unsafe { libc::write(self.wake.as_raw_fd(), one.as_ptr().cast(), 8) };
    }
}

/// mime, который стоит записать: картинки, потом списки файлов, потом текст
pub fn pick_mime(mimes: &[String]) -> Option<&str> {
    let has = |m: &str| mimes.iter().any(|x| x == m);
    if has("image/png") {
        return Some("image/png");
    }
    if let Some(m) = mimes
        .iter()
        .find(|m| m.starts_with("image/") && !m.contains("svg"))
    {
        return Some(m);
    }
    if has("text/uri-list") {
        return Some("text/uri-list");
    }
    TEXT_MIMES.iter().copied().find(|m| has(m))
}

pub fn spawn(tx: Sender<Msg>, shared: Shared, blobs: PathBuf) -> Result<Handle, String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("wayland: {e}"))?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State {
        tx: tx.clone(),
        shared,
        blobs,
        seat: None,
        manager: None,
        device: None,
        mimes: HashMap::new(),
        source: None,
    };
    queue
        .roundtrip(&mut state)
        .map_err(|e| format!("wayland: {e}"))?;
    let seat = state.seat.clone().ok_or("no wl_seat")?;
    state.device = Some(
        match state
            .manager
            .as_ref()
            .ok_or("the compositor has neither ext-data-control-v1 nor zwlr-data-control-v1")?
        {
            Manager::Ext(m) => Device::Ext(m.get_data_device(&seat, &qh, ())),
            Manager::Wlr(m) => Device::Wlr(m.get_data_device(&seat, &qh, ())),
        },
    );
    let (ctx, crx) = mpsc::channel();
    // SAFETY: eventfd без условий
    let wake = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    if wake < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: только что открыт, владелец — мы
    let wake = unsafe { OwnedFd::from_raw_fd(wake) };
    let thread_wake = wake.try_clone().map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            if let Err(e) = run(conn, queue, state, crx, thread_wake) {
                hikari_px::logln!("clipboard: watcher stopped: {e}");
            }
            let _ = tx.send(Msg::Clip(Event::Died));
        })
        .map_err(|e| e.to_string())?;
    Ok(Handle {
        commands: ctx,
        wake,
    })
}

fn run(
    conn: Connection,
    mut queue: EventQueue<State>,
    mut state: State,
    commands: mpsc::Receiver<Command>,
    wake: OwnedFd,
) -> Result<(), String> {
    let qh = queue.handle();
    loop {
        queue
            .dispatch_pending(&mut state)
            .map_err(|e| e.to_string())?;
        conn.flush().map_err(|e| e.to_string())?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let mut fds = [
            libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: два pollfd на стеке
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err.to_string());
        }
        if fds[0].revents != 0 {
            guard.read().map_err(|e| e.to_string())?;
        } else {
            drop(guard);
        }
        if fds[1].revents != 0 {
            let mut buf = [0u8; 8];
            // SAFETY: eventfd, 8 байт
            unsafe { libc::read(wake.as_raw_fd(), buf.as_mut_ptr().cast(), 8) };
            // сначала события этого круга: empty должен быть свежим
            queue
                .dispatch_pending(&mut state)
                .map_err(|e| e.to_string())?;
            while let Ok(cmd) = commands.try_recv() {
                match cmd {
                    Command::Set {
                        only_if_empty: true,
                        ..
                    } if !state.shared.is_empty() => {}
                    Command::Set { payload, .. } => state.set_selection(&qh, payload),
                }
            }
        }
    }
}

enum Manager {
    Ext(ext_manager::ExtDataControlManagerV1),
    Wlr(wlr_manager::ZwlrDataControlManagerV1),
}

enum Device {
    Ext(ext_device::ExtDataControlDeviceV1),
    Wlr(wlr_device::ZwlrDataControlDeviceV1),
}

enum Source {
    Ext(ext_source::ExtDataControlSourceV1),
    Wlr(wlr_source::ZwlrDataControlSourceV1),
}

impl Source {
    fn destroy(&self) {
        match self {
            Source::Ext(s) => s.destroy(),
            Source::Wlr(s) => s.destroy(),
        }
    }
    fn id(&self) -> ObjectId {
        match self {
            Source::Ext(s) => s.id(),
            Source::Wlr(s) => s.id(),
        }
    }
}

struct State {
    tx: Sender<Msg>,
    shared: Shared,
    blobs: PathBuf,
    seat: Option<WlSeat>,
    manager: Option<Manager>,
    device: Option<Device>,
    /// mime каждого живого предложения
    mimes: HashMap<ObjectId, Vec<String>>,
    /// свой выбор и что он отдаёт по каждому mime
    source: Option<(Source, Payload)>,
}

impl State {
    fn set_selection(&mut self, qh: &QueueHandle<State>, payload: Payload) {
        let mut mimes: Vec<String> = payload.iter().map(|(m, _)| m.clone()).collect();
        mimes.push(OWNED.to_string());
        let source = match (self.manager.as_ref(), self.device.as_ref()) {
            (Some(Manager::Ext(m)), Some(Device::Ext(d))) => {
                let s = m.create_data_source(qh, ());
                mimes.iter().for_each(|mime| s.offer(mime.clone()));
                d.set_selection(Some(&s));
                Source::Ext(s)
            }
            (Some(Manager::Wlr(m)), Some(Device::Wlr(d))) => {
                let s = m.create_data_source(qh, ());
                mimes.iter().for_each(|mime| s.offer(mime.clone()));
                d.set_selection(Some(&s));
                Source::Wlr(s)
            }
            _ => return,
        };
        if let Some((old, _)) = self.source.replace((source, payload)) {
            old.destroy();
        }
    }

    /// отдать свой выбор в fd, не держа нить Wayland
    fn send(&self, id: ObjectId, mime: &str, fd: OwnedFd) {
        let Some((source, payload)) = &self.source else {
            return;
        };
        if source.id() != id {
            return;
        }
        let Some(data) = payload
            .iter()
            .find(|(m, _)| m == mime)
            .or(payload.first())
            .map(|(_, d)| d.clone())
        else {
            return;
        };
        std::thread::spawn(move || {
            if let Err(e) = write_all(fd, &data) {
                hikari_px::logln!("clipboard: serving: {e}");
            }
        });
    }

    fn cancelled(&mut self, id: ObjectId) {
        if self.source.as_ref().is_some_and(|(s, _)| s.id() == id) {
            if let Some((s, _)) = self.source.take() {
                s.destroy();
            }
        }
    }

    /// новый выбор: лучший mime читается во вспомогательной нити
    fn selection(&mut self, id: ObjectId, receive: impl FnOnce(&str, std::os::fd::BorrowedFd)) {
        let mimes = self.mimes.remove(&id).unwrap_or_default();
        if self.shared.private.load(Ordering::SeqCst)
            || mimes.iter().any(|m| m == OWNED || m == OWNED_VORTEX)
        {
            return;
        }
        let Some(mime) = pick_mime(&mimes).map(str::to_owned) else {
            return;
        };
        let secret = mimes.iter().any(|m| m == SECRET);
        let at = clipstore::now();
        let (read, write) = match pipe() {
            Ok(p) => p,
            Err(e) => return hikari_px::logln!("clipboard: pipe: {e}"),
        };
        receive(&mime, write.as_fd());
        drop(write);
        let tx = self.tx.clone();
        let blobs = self.blobs.clone();
        std::thread::spawn(move || {
            match read_all(read)
                .and_then(|data| clipstore::prepare(&blobs, &mime, &data, secret, at))
            {
                Ok(Some(p)) => {
                    let _ = tx.send(Msg::Clip(Event::Captured(p)));
                }
                Ok(None) => {}
                Err(e) => hikari_px::logln!("clipboard: reading ({mime}): {e}"),
            }
        });
    }
}

fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: два int под концы трубы
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: только что открыты, владелец — мы
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// дождаться готовности fd; без движения IO_TIMEOUT — ошибка
fn wait(fd: &impl AsRawFd, events: libc::c_short) -> std::io::Result<()> {
    loop {
        let mut pfd = libc::pollfd {
            fd: fd.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: один pollfd на стеке
        match unsafe { libc::poll(&mut pfd, 1, IO_TIMEOUT.as_millis() as _) } {
            0 => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "peer stopped responding",
                ))
            }
            n if n < 0 => {
                let err = std::io::Error::last_os_error();
                if err.kind() != std::io::ErrorKind::Interrupted {
                    return Err(err);
                }
            }
            _ => return Ok(()),
        }
    }
}

/// до конца; источник завис или шлёт слишком много — бросить
fn read_all(fd: OwnedFd) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::from(fd);
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        wait(&file, libc::POLLIN)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() > MAX_SIZE {
            return Err(std::io::Error::other("clipboard content too large"));
        }
    }
}

/// всё целиком; читатель перестал читать — бросить
fn write_all(fd: OwnedFd, mut data: &[u8]) -> std::io::Result<()> {
    // SAFETY: свой fd
    unsafe {
        let flags = libc::fcntl(fd.as_raw_fd(), libc::F_GETFL);
        libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
    while !data.is_empty() {
        wait(&fd, libc::POLLOUT)?;
        // SAFETY: data живёт, длина своя
        let n = unsafe { libc::write(fd.as_raw_fd(), data.as_ptr().cast(), data.len()) };
        if n < 0 {
            let err = std::io::Error::last_os_error();
            match err.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted => continue,
                // читатель взял, что хотел, и закрыл трубу
                std::io::ErrorKind::BrokenPipe => return Ok(()),
                _ => return Err(err),
            }
        }
        data = &data[n as usize..];
    }
    Ok(())
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_seat" if state.seat.is_none() => {
                state.seat = Some(registry.bind(name, version.min(7), qh, ()))
            }
            "ext_data_control_manager_v1" => {
                state.manager = Some(Manager::Ext(registry.bind(name, 1, qh, ())))
            }
            "zwlr_data_control_manager_v1" if state.manager.is_none() => {
                state.manager = Some(Manager::Wlr(registry.bind(name, version.min(2), qh, ())))
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: <WlSeat as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// протоколы ext и wlr одинаковы, кроме имён: один макрос на оба
macro_rules! data_control_impl {
    ($manager:ident, $device:ident, $offer:ident, $source:ident, $Manager:ty, $Device:ty, $Offer:ty, $Source:ty) => {
        impl Dispatch<$Manager, ()> for State {
            fn event(_: &mut Self, _: &$Manager, _: $manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }

        impl Dispatch<$Device, ()> for State {
            fn event(state: &mut Self, _: &$Device, event: $device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
                match event {
                    $device::Event::DataOffer { id } => {
                        state.mimes.insert(id.id(), Vec::new());
                    }
                    $device::Event::Selection { id: Some(offer) } => {
                        state.shared.empty.store(false, Ordering::SeqCst);
                        state.selection(offer.id(), |mime, fd| offer.receive(mime.to_owned(), fd));
                        offer.destroy();
                    }
                    $device::Event::Selection { id: None } => {
                        state.shared.empty.store(true, Ordering::SeqCst);
                        let _ = state.tx.send(Msg::Clip(Event::Cleared));
                    }
                    $device::Event::PrimarySelection { id: Some(offer) } => {
                        state.mimes.remove(&offer.id());
                        offer.destroy();
                    }
                    $device::Event::Finished => hikari_px::logln!("clipboard: data-control device finished"),
                    _ => {}
                }
            }

            event_created_child!(State, $Device, [
                $device::EVT_DATA_OFFER_OPCODE => ($Offer, ()),
            ]);
        }

        impl Dispatch<$Offer, ()> for State {
            fn event(state: &mut Self, offer: &$Offer, event: $offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
                if let $offer::Event::Offer { mime_type } = event {
                    state.mimes.entry(offer.id()).or_default().push(mime_type);
                }
            }
        }

        impl Dispatch<$Source, ()> for State {
            fn event(state: &mut Self, source: &$Source, event: $source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
                match event {
                    $source::Event::Send { mime_type, fd } => state.send(source.id(), &mime_type, fd),
                    $source::Event::Cancelled => state.cancelled(source.id()),
                    _ => {}
                }
            }
        }
    };
}

data_control_impl!(
    ext_manager,
    ext_device,
    ext_offer,
    ext_source,
    ext_manager::ExtDataControlManagerV1,
    ext_device::ExtDataControlDeviceV1,
    ext_offer::ExtDataControlOfferV1,
    ext_source::ExtDataControlSourceV1
);
data_control_impl!(
    wlr_manager,
    wlr_device,
    wlr_offer,
    wlr_source,
    wlr_manager::ZwlrDataControlManagerV1,
    wlr_device::ZwlrDataControlDeviceV1,
    wlr_offer::ZwlrDataControlOfferV1,
    wlr_source::ZwlrDataControlSourceV1
);
