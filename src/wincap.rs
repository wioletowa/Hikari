// Окно целиком под umbriel: ext-image-copy-capture отдаёт само окно, даже если его закрыли другие
// или оно ушло за край. Отдельное короткое соединение с компоновщиком в нити снимка: главную
// очередь шелла оно не трогает. Спрятанное правилом block_capture окно umbriel не отдаёт.

use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{delegate_noop, Connection, Dispatch, EventQueue, QueueHandle, WEnum};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as handle, ExtForeignToplevelHandleV1 as Handle},
    ext_foreign_toplevel_list_v1::{self as list, ExtForeignToplevelListV1 as List},
};
use wayland_protocols::ext::image_capture_source::v1::client::{
    ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1 as Sources,
    ext_image_capture_source_v1::ExtImageCaptureSourceV1 as Source,
};
use wayland_protocols::ext::image_copy_capture::v1::client::{
    ext_image_copy_capture_frame_v1::{self as frame, ExtImageCopyCaptureFrameV1 as Frame},
    ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1 as Manager, Options},
    ext_image_copy_capture_session_v1::{self as session, ExtImageCopyCaptureSessionV1 as Session},
};

const WAIT: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Grab {
    wins: Vec<(Handle, String)>,
    size: Option<(u32, u32)>,
    formats: Vec<wl_shm::Format>,
    /// размер и форматы названы
    ready: bool,
    /// кадр: снят или нет
    shot: Option<bool>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Grab {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<List, ()> for Grab {
    fn event(g: &mut Self, _: &List, e: list::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let list::Event::Toplevel { toplevel } = e {
            g.wins.push((toplevel, String::new()));
        }
    }

    wayland_client::event_created_child!(Grab, List, [
        list::EVT_TOPLEVEL_OPCODE => (Handle, ()),
    ]);
}

impl Dispatch<Handle, ()> for Grab {
    fn event(g: &mut Self, h: &Handle, e: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let handle::Event::Identifier { identifier } = e {
            if let Some(w) = g.wins.iter_mut().find(|w| w.0 == *h) {
                w.1 = identifier;
            }
        }
    }
}

impl Dispatch<Session, ()> for Grab {
    fn event(g: &mut Self, _: &Session, e: session::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            session::Event::BufferSize { width, height } => g.size = Some((width, height)),
            session::Event::ShmFormat { format: WEnum::Value(f) } => g.formats.push(f),
            session::Event::Done => g.ready = true,
            session::Event::Stopped => g.shot = Some(false),
            _ => {}
        }
    }
}

impl Dispatch<Frame, ()> for Grab {
    fn event(g: &mut Self, _: &Frame, e: frame::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            frame::Event::Ready => g.shot = Some(true),
            frame::Event::Failed { .. } => g.shot = Some(false),
            _ => {}
        }
    }
}

delegate_noop!(Grab: ignore wl_shm::WlShm);
delegate_noop!(Grab: ignore wl_buffer::WlBuffer);
delegate_noop!(Grab: wl_shm_pool::WlShmPool);
delegate_noop!(Grab: Sources);
delegate_noop!(Grab: Source);
delegate_noop!(Grab: Manager);

/// крутить очередь, пока не готово; компоновщик молчит дольше срока — бросить
fn wait(q: &mut EventQueue<Grab>, g: &mut Grab, until: Instant, done: impl Fn(&Grab) -> bool) -> Option<()> {
    loop {
        q.dispatch_pending(g).ok()?;
        if done(g) {
            return Some(());
        }
        q.flush().ok()?;
        let left = until.checked_duration_since(Instant::now())?;
        let Some(read) = q.prepare_read() else { continue };
        let mut p = libc::pollfd { fd: read.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: один верный pollfd, живёт дольше вызова
        if unsafe { libc::poll(&mut p, 1, left.as_millis() as i32 + 1) } > 0 {
            read.read().ok()?;
        }
    }
}

/// окно по его id у umbriel; pointer — вместе с курсором
pub fn window(id: &str, pointer: bool) -> Option<image::RgbaImage> {
    let until = Instant::now() + WAIT;
    let conn = Connection::connect_to_env().ok()?;
    let (globals, mut q) = registry_queue_init::<Grab>(&conn).ok()?;
    let qh = q.handle();
    let mut g = Grab::default();
    let shm: wl_shm::WlShm = globals.bind(&qh, 1..=1, ()).ok()?;
    let sources: Sources = globals.bind(&qh, 1..=1, ()).ok()?;
    let manager: Manager = globals.bind(&qh, 1..=1, ()).ok()?;
    let _list: List = globals.bind(&qh, 1..=1, ()).ok()?;
    wait(&mut q, &mut g, until, |g| g.wins.iter().any(|w| w.1 == id))?;
    let win = g.wins.iter().find(|w| w.1 == id)?.0.clone();
    let source = sources.create_source(&win, &qh, ());
    let options = if pointer { Options::PaintCursors } else { Options::empty() };
    let session = manager.create_session(&source, options, &qh, ());
    wait(&mut q, &mut g, until, |g| g.ready || g.shot.is_some())?;
    let (w, h) = g.size.filter(|s| (1..=16384).contains(&s.0) && (1..=16384).contains(&s.1))?;
    let format = [wl_shm::Format::Argb8888, wl_shm::Format::Xrgb8888].into_iter().find(|f| g.formats.contains(f))?;

    let len = w as usize * h as usize * 4;
    // SAFETY: имя — строка с нулём на конце; полученный fd больше никому не принадлежит
    let fd = unsafe {
        let fd = libc::memfd_create(c"hikari-window".as_ptr(), libc::MFD_CLOEXEC);
        if fd < 0 {
            return None;
        }
        OwnedFd::from_raw_fd(fd)
    };
    let file = std::fs::File::from(fd);
    file.set_len(len as u64).ok()?;
    let pool = shm.create_pool(file.as_fd(), len as i32, &qh, ());
    let buffer = pool.create_buffer(0, w as i32, h as i32, w as i32 * 4, format, &qh, ());
    let frame = session.create_frame(&qh, ());
    frame.attach_buffer(&buffer);
    frame.damage_buffer(0, 0, w as i32, h as i32);
    frame.capture();
    wait(&mut q, &mut g, until, |g| g.shot.is_some())?;
    if g.shot != Some(true) {
        return None;
    }
    let mut px = vec![0u8; len];
    file.read_exact_at(&mut px, 0).ok()?;
    to_rgba(&mut px, format == wl_shm::Format::Argb8888);
    image::RgbaImage::from_raw(w, h, px)
}

/// BGRA с умноженной прозрачностью → обычный RGBA
fn to_rgba(px: &mut [u8], alpha: bool) {
    for p in px.chunks_exact_mut(4) {
        let a = if alpha { p[3] } else { 255 };
        let c = |v: u8| if a == 0 { 0 } else { (v as u32 * 255 / a as u32).min(255) as u8 };
        (p[0], p[1], p[2], p[3]) = (c(p[2]), c(p[1]), c(p[0]), a);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn colours_come_back_in_order_and_without_premultiplied_alpha() {
        let mut p = [10, 20, 30, 255, 0, 32, 64, 128, 9, 9, 9, 0];
        super::to_rgba(&mut p, true);
        assert_eq!(p, [30, 20, 10, 255, 127, 63, 0, 128, 0, 0, 0, 0]);
        let mut p = [10, 20, 30, 0];
        super::to_rgba(&mut p, false);
        assert_eq!(p, [30, 20, 10, 255]);
    }
}
