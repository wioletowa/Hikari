// Перетаскивание и буфер обмена для рабочего стола (wl_data_device), как в плагине Noctalia-desktop.
// Наружу: тянут значки — источник text/uri-list, под курсором — картинка всей группы (значки на
// своих местах относительно друг друга); файловый менеджер или браузер берут пути сами. Внутрь:
// на стол бросили файлы — копия (с Shift — перенос, как выберет композитор) в клетку под курсором;
// на папку — внутрь неё, на ярлык — открыть файлы его программой. Свои значки, брошенные на стол,
// переставляются (на папку — переносятся). Буфер: x-special/gnome-copied-files (Nautilus, Nemo,
// Thunar), application/x-kde-cutselection (Dolphin), text/uri-list и пути текстом.

use crate::app::{App, Msg, SKind};
use crate::gfx::{Canvas, R};
use smithay_client_toolkit::data_device_manager::data_device::{DataDeviceData, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{
    CopyPasteSource, DataSourceHandler, DragSource,
};
use smithay_client_toolkit::data_device_manager::{ReadPipe, WritePipe};
use smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
use smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::shm::slot::SlotPool;
use std::path::PathBuf;
use wayland_client::{Connection, Proxy, QueueHandle};

const URIS: &str = "text/uri-list";
const GNOME: &str = "x-special/gnome-copied-files";
const KDE_CUT: &str = "application/x-kde-cutselection";
const TEXT: &str = "text/plain;charset=utf-8";

/// что лежит в нашем буфере
pub enum Clip {
    Files(Vec<PathBuf>, bool),
    Text(String),
}

#[derive(Default)]
pub struct Dnd {
    /// своё перетаскивание: источник, пути, картинка под курсором (поверхность и её память)
    src: Option<DragSource>,
    paths: Vec<PathBuf>,
    icon: Option<(
        WlSurface,
        SlotPool,
        smithay_client_toolkit::shm::slot::Buffer,
    )>,
    /// предложение над столом (своё или чужое)
    offer: Option<DragOffer>,
    /// Отдельно от предложения столу: позднее завершение копии на стол не должно забрать фото.
    photo_offer: Option<DragOffer>,
    /// ярлыки держат над папкой приложений
    folder_offer: Option<DragOffer>,
    /// файл держат над полкой или баром
    shelf_offer: Option<DragOffer>,
    /// файл над баром или углом рядом с ним: дойдёт до угла экрана — полка раскроется
    edge: Option<WlSurface>,
    /// и уже дошёл
    in_corner: bool,
    /// тянут из полки: примут — уберём оттуда
    from_shelf: Option<PathBuf>,
    /// где взялись за лист полки: от его середины
    shelf_grip: Option<(f32, f32)>,
    /// свой лист сейчас над веером
    over_fan: bool,
    /// масштаб значка полки под курсором
    icon_view: Option<wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport>,
    /// тянут приложение из лаунчера
    app: bool,
    /// наш буфер: источник и что в нём
    clip: Option<(CopyPasteSource, Clip)>,
}

/// куда легли чужие файлы
#[derive(Clone, Debug)]
pub enum DropAt {
    Launcher(String),
    Folder(PathBuf),
    Cell((i32, i32)),
}

/// ответ буфера: пути и «вырезано ли» из GNOME-формата или KDE-метки
fn parse_clip(data: &str, gnome: bool) -> (Vec<PathBuf>, bool) {
    let mut lines: Vec<&str> = data
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut cut = false;
    if gnome && matches!(lines.first(), Some(&"copy" | &"cut")) {
        cut = lines[0] == "cut";
        lines.remove(0);
    }
    let paths = lines
        .into_iter()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            if l.starts_with('/') {
                Some(PathBuf::from(l))
            } else {
                hikari_px::icons::uri_path(l)
            }
        })
        .collect();
    (paths, cut)
}

fn read_all(p: ReadPipe) -> String {
    use std::io::Read;
    let mut s = String::new();
    let _ = p.take(4 << 20).read_to_string(&mut s);
    s
}

impl App {
    /// начать перетаскивание выделенных значков; false — протокола нет (тогда — внутри стола)
    pub fn desk_dnd_start(&mut self, press: (f64, f64)) -> bool {
        if self.dd_mgr.is_none() || self.data_dev.is_none() {
            return false;
        }
        let Some(origin) = self
            .surfs
            .values()
            .find(|s| s.kind == SKind::Desk && !s.closing)
            .map(|s| s.layer.wl_surface().clone())
        else {
            return false;
        };
        let Some(dr) = self.st.desk.drag.clone() else {
            return false;
        };
        let icon = self.desk_group_icon(&dr.names, press);
        let (Some(mgr), Some(dev)) = (self.dd_mgr.as_ref(), self.data_dev.as_ref()) else {
            return false;
        };
        let src = mgr.create_drag_and_drop_source(
            &self.qh,
            [URIS, GNOME, TEXT],
            DndAction::Copy | DndAction::Move | DndAction::Ask,
        );
        src.start_drag(
            dev,
            &origin,
            icon.as_ref().map(|i| &i.0 .0),
            self.press_serial,
        );
        // картинка — уже в роли значка перетаскивания: только теперь сдвиг (где за неё взялись)
        // применяется к ней; закоммиченный до start_drag он пропадал, и группа вставала углом
        // под курсор
        let icon = icon.and_then(|((surf, pool, buf), (hx, hy, w, h))| {
            if surf.version() >= 5 {
                surf.offset(-hx, -hy);
                buf.attach_to(&surf).ok()?;
            } else {
                surf.attach(Some(buf.wl_buffer()), -hx, -hy);
            }
            surf.damage_buffer(0, 0, w, h);
            surf.commit();
            Some((surf, pool, buf))
        });
        self.dnd.paths = dr
            .names
            .iter()
            .filter_map(|n| self.st.desk.item(n).map(|i| i.path.clone()))
            .collect();
        self.dnd.src = Some(src);
        self.dnd.icon = icon;
        // кнопка теперь у перетаскивания: отпускание придёт ему
        self.press = None;
        true
    }

    /// картинка группы: значки на своих местах относительно друг друга, курсор — где нажали
    #[allow(clippy::type_complexity)]
    fn desk_group_icon(
        &mut self,
        names: &[String],
        press: (f64, f64),
    ) -> Option<(
        (
            WlSurface,
            SlotPool,
            smithay_client_toolkit::shm::slot::Buffer,
        ),
        (i32, i32, i32, i32),
    )> {
        let d = &self.st.desk;
        let g = d.grid;
        let tiles: Vec<(crate::desk::Item, R)> = names
            .iter()
            .filter_map(|n| {
                let it = d.item(n)?.clone();
                let (x, y) = g.origin(*d.placement.get(n)?);
                Some((it, R::new(x + 4, y + 2, g.cw - 8, g.ch - 4)))
            })
            .collect();
        if tiles.is_empty() {
            return None;
        }
        let x0 = tiles.iter().map(|t| t.1.x).min()?;
        let y0 = tiles.iter().map(|t| t.1.y).min()?;
        // картинка во весь разброс значков: с пределом 1600×1200 дальний значок обрезался, а на
        // клетку дальше пропадал совсем. Предел — сам стол
        let (dw, dh) = self
            .surfs
            .values()
            .find(|s| s.kind == SKind::Desk && !s.closing)
            .map(|s| (s.w, s.h))
            .unwrap_or((3840, 2160));
        let w = (tiles.iter().map(|t| t.1.right()).max()? - x0).min(dw.max(1));
        let h = (tiles.iter().map(|t| t.1.bottom()).max()? - y0).min(dh.max(1));
        let mut px = vec![0u32; (w * h) as usize];
        {
            let st = &self.st;
            let mut ui = crate::ui::Ui {
                cv: Canvas::new(&mut px, w, h),
                f: &mut self.res.fonts,
                ic: &mut self.res.icons,
                t: st.t,
                zones: vec![],
                ptr: None,
                down: false,
                anim: false,
                blink: false,
                tr: crate::i18n::tr,
            };
            for (it, r) in &tiles {
                let th = crate::desk::tile_h(&mut ui, st, it, r.w, r.h);
                crate::desk::draw_tile(
                    &mut ui,
                    st,
                    it,
                    // подложка по подписи, как на столе (desk::tile_h)
                    R::new(r.x - x0, r.y - y0, r.w, th),
                    1.0,
                    false,
                    false,
                    false,
                );
            }
        }
        let mut pool = SlotPool::new((w * h * 4) as usize, &self.shm).ok()?;
        let (buf, mem) = pool
            .create_buffer(
                w,
                h,
                w * 4,
                wayland_client::protocol::wl_shm::Format::Argb8888,
            )
            .ok()?;
        for (dst, s) in mem.chunks_exact_mut(4).zip(px.iter()) {
            dst.copy_from_slice(&s.to_le_bytes());
        }
        let surf = self.compositor.create_surface(&self.qh);
        // горячая точка: где за картинку взялись (сдвиг ставится после start_drag)
        let (hx, hy) = (press.0 as i32 - x0, press.1 as i32 - y0);
        Some(((surf, pool, buf), (hx, hy, w, h)))
    }

    /// вытянуть файл из полки. Только копией: исходник остаётся на месте. Значок — тот же лист, что
    /// был в кармашке: тех же размеров, и курсор на нём там же (grip — от середины листа)
    pub(crate) fn shelf_dnd_start(&mut self, p: PathBuf, sid: u32, grip: (f32, f32)) {
        let Some(origin) = self.surfs.get(&sid) else {
            return self.shelf_dropped(false);
        };
        let (origin, scale) = (origin.layer.wl_surface().clone(), origin.scale);
        let c = crate::cardfan::Corner::of(&self.st.set.shelf_corner);
        let pad = crate::cardfan::PAD;
        let (w, h) = (crate::cardfan::CW as i32 + 2 * pad, crate::cardfan::CH as i32 + 2 * pad);
        let mut px = vec![0u32; (w * h) as usize];
        {
            let st = &self.st;
            let mut ui = crate::ui::Ui {
                cv: Canvas::new(&mut px, w, h),
                f: &mut self.res.fonts,
                ic: &mut self.res.icons,
                t: st.t,
                zones: vec![],
                ptr: None,
                down: false,
                anim: false,
                blink: false,
                tr: crate::i18n::tr,
            };
            let face = st.shelf.face(&mut ui, &p, true, c);
            crate::cardfan::icon(&mut ui, &face);
        }
        // на HiDPI — увеличение ближайшим, как у самой поверхности веера
        let (pw, ph) = if self.viewporter.is_some() { crate::gfx::phys(w, h, scale) } else { (w, h) };
        let icon = SlotPool::new((pw * ph * 4) as usize, &self.shm).ok().and_then(|mut pool| {
            let fmt = wayland_client::protocol::wl_shm::Format::Argb8888;
            let (buf, mem) = pool.create_buffer(pw, ph, pw * 4, fmt).ok()?;
            let mut big = vec![0u32; (pw * ph) as usize];
            crate::gfx::upscale(&px, w, h, &mut big, pw, ph);
            for (dst, s) in mem.chunks_exact_mut(4).zip(&big) {
                dst.copy_from_slice(&s.to_le_bytes());
            }
            Some((self.compositor.create_surface(&self.qh), pool, buf))
        });
        let (Some(mgr), Some(dev)) = (self.dd_mgr.as_ref(), self.data_dev.as_ref()) else {
            return self.shelf_dropped(false);
        };
        let src = mgr.create_drag_and_drop_source(&self.qh, [URIS, GNOME, TEXT], DndAction::Copy);
        src.start_drag(dev, &origin, icon.as_ref().map(|i| &i.0), self.press_serial);
        self.dnd.shelf_grip = Some(grip);
        let (hx, hy) = (w / 2 + grip.0.round() as i32, h / 2 + grip.1.round() as i32);
        if let Some((surf, _, buf)) = &icon {
            self.dnd.icon_view = self.viewporter.as_ref().map(|v| {
                let v = v.get_viewport(surf, &self.qh, ());
                v.set_destination(w, h);
                v
            });
            // сдвиг — только после start_drag: закоммиченный раньше пропадает
            if surf.version() >= 5 {
                surf.offset(-hx, -hy);
                let _ = buf.attach_to(surf);
            } else {
                surf.attach(Some(buf.wl_buffer()), -hx, -hy);
            }
            surf.damage_buffer(0, 0, pw, ph);
            surf.commit();
        }
        self.dnd.paths = vec![p.clone()];
        (self.dnd.src, self.dnd.icon, self.dnd.from_shelf) = (Some(src), icon, Some(p));
        // Курсор мог выйти за область веера раньше, чем началось перетаскивание: тогда ни enter, ни
        // leave не придут, и лист, нарисованный полкой, остался бы висеть рядом с тем, что под курсором
        let wait = calloop::timer::Timer::from_duration(std::time::Duration::from_millis(120));
        let _ = self.handle.insert_source(wait, |_, _, app: &mut App| {
            if !app.dnd.over_fan {
                app.shelf_carry(None, None);
            }
            calloop::timer::TimeoutAction::Drop
        });
        self.press = None;
    }

    /// приложение из лаунчера: на папку, на стол ярлыком, в чужое окно файлом
    pub(crate) fn launcher_dnd_start(&mut self, id: &str, sid: u32) {
        let Some(path) = hikari_launch::apps::desktop_file(id) else { return };
        let n = 56;
        let stem = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let name = self.st.apps.iter().find(|a| a.id == stem).map_or(stem.clone(), |a| a.icon.clone());
        let mut px = vec![0u32; (n * n) as usize];
        if let Some(img) = self.res.icons.app_color(&name, n) {
            Canvas::new(&mut px, n, n).image_smooth(&img, R::new(0, 0, n, n), 1.0);
        }
        let icon = SlotPool::new((n * n * 4) as usize, &self.shm).ok().and_then(|mut pool| {
            let fmt = wayland_client::protocol::wl_shm::Format::Argb8888;
            let (buf, mem) = pool.create_buffer(n, n, n * 4, fmt).ok()?;
            for (dst, s) in mem.chunks_exact_mut(4).zip(&px) {
                dst.copy_from_slice(&s.to_le_bytes());
            }
            Some((self.compositor.create_surface(&self.qh), pool, buf))
        });
        let (Some(origin), Some(mgr), Some(dev)) = (self.surfs.get(&sid), self.dd_mgr.as_ref(), self.data_dev.as_ref()) else {
            return;
        };
        let src = mgr.create_drag_and_drop_source(&self.qh, [URIS, GNOME, TEXT], DndAction::Copy);
        src.start_drag(dev, origin.layer.wl_surface(), icon.as_ref().map(|i| &i.0), self.press_serial);
        if let Some((surf, _, buf)) = &icon {
            let _ = buf.attach_to(surf);
            surf.damage_buffer(0, 0, n, n);
            surf.commit();
        }
        self.dnd.paths = vec![path];
        // как из полки: столу и окнам это чужой файл, а не перестановка значков
        (self.dnd.src, self.dnd.icon, self.dnd.from_shelf) = (Some(src), icon, None);
        self.dnd.app = true;
        self.press = None;
        // лаунчер прячется, чтобы было видно, куда бросать
        self.st.launch_ghost = true;
        for s in self.surfs.values_mut().filter(|s| matches!(s.kind, SKind::Modal | SKind::Catcher | SKind::Dim)) {
            s.pass_through(&self.compositor);
            s.layer.commit();
            s.last = None;
            s.dirty = true;
        }
    }

    fn dnd_over_shelf(&self, s: &WlSurface) -> Option<String> {
        self.surfs.values().find(|x| x.kind == SKind::Shelf && !x.closing && x.layer.wl_surface() == s).map(|x| x.output.clone())
    }

    fn dnd_over_desk(&self, s: &WlSurface) -> bool {
        self.surfs
            .values()
            .any(|x| x.kind == SKind::Desk && x.layer.wl_surface() == s)
    }

    /// своё перетаскивание кончилось (брошено или отменено)
    fn dnd_out_done(&mut self) {
        self.dnd.src = None;
        self.dnd.icon = None;
        if let Some(v) = self.dnd.icon_view.take() {
            v.destroy();
        }
        self.dnd.paths.clear();
        self.dnd.from_shelf = None;
        self.dnd.app = false;
        if std::mem::take(&mut self.st.launch_ghost) {
            for k in [SKind::Modal, SKind::Dim] {
                for id in self.find(&k) {
                    self.destroy(id);
                }
            }
            self.close_modal();
        }
        self.st.desk.drag = None;
        self.dirty(&SKind::Desk);
    }

    /// чужие файлы прочитаны: копия/перенос, или открыть ими программу ярлыка
    pub fn desk_dropped(&mut self, paths: Vec<PathBuf>, at: DropAt, mv: bool) {
        if let Some(o) = self.dnd.offer.take() {
            o.finish();
            o.destroy();
        }
        let dir = self.st.desk.dir.clone();
        match at {
            DropAt::Launcher(n) => {
                if let Some(it) = self.st.desk.item(&n).cloned() {
                    self.desk_launch_with(&it, &paths);
                }
            }
            DropAt::Folder(p) => self.desk_transfer(paths, p, mv, None),
            DropAt::Cell(c) => self.desk_transfer(paths, dir, mv, Some(c)),
        }
    }

    // ── буфер обмена ────────────────────────────────────────────────────────
    fn clip_set(&mut self, mimes: &[&str], c: Clip) {
        let (Some(mgr), Some(dev)) = (self.dd_mgr.as_ref(), self.data_dev.as_ref()) else {
            return;
        };
        let src = mgr.create_copy_paste_source(&self.qh, mimes.iter().copied());
        src.set_selection(dev, self.press_serial);
        self.dnd.clip = Some((src, c));
    }

    /// файлы в буфер: вырезанные бледнеют до вставки
    pub fn clip_set_files(&mut self, paths: Vec<PathBuf>, cut: bool) {
        if paths.is_empty() {
            return;
        }
        let mut mimes = vec![GNOME, URIS, TEXT];
        if cut {
            mimes.push(KDE_CUT);
        }
        self.st.desk.cut = if cut { paths.clone() } else { vec![] };
        self.clip_set(&mimes, Clip::Files(paths, cut));
        self.dirty(&SKind::Desk);
    }

    pub fn clip_set_text(&mut self, s: String) {
        self.clip_set(&[TEXT, "text/plain", "UTF8_STRING"], Clip::Text(s));
    }

    /// в буфере файлы (наши или чужие)
    pub fn clip_has_files(&self) -> bool {
        if let Some((_, Clip::Files(..))) = &self.dnd.clip {
            return true;
        }
        let Some(o) = self
            .data_dev
            .as_ref()
            .and_then(|d| d.inner().data::<DataDeviceData>())
            .and_then(|d| d.selection_offer())
        else {
            return false;
        };
        o.with_mime_types(|m| m.iter().any(|t| t == GNOME || t == URIS))
    }

    /// вставить в папку dest (на стол — поближе к cell): копия, вырезанное — переносом
    pub fn clip_paste(&mut self, dest: PathBuf, cell: Option<(i32, i32)>) {
        if let Some((_, Clip::Files(paths, cut))) = &self.dnd.clip {
            let (paths, cut) = (paths.clone(), *cut);
            if cut {
                self.dnd.clip = None;
                self.st.desk.cut.clear();
                if let Some(d) = &self.data_dev {
                    d.unset_selection(self.press_serial);
                }
            }
            self.desk_transfer(paths, dest, cut, cell);
            return;
        }
        let Some(o) = self
            .data_dev
            .as_ref()
            .and_then(|d| d.inner().data::<DataDeviceData>())
            .and_then(|d| d.selection_offer())
        else {
            return;
        };
        let (gnome, uris, kde) = o.with_mime_types(|m| {
            (
                m.iter().any(|t| t == GNOME),
                m.iter().any(|t| t == URIS),
                m.iter().any(|t| t == KDE_CUT),
            )
        });
        let Ok(main) = o.receive(
            if gnome {
                GNOME
            } else if uris {
                URIS
            } else {
                return;
            }
            .to_string(),
        ) else {
            return;
        };
        let flag = if kde {
            o.receive(KDE_CUT.to_string()).ok()
        } else {
            None
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (paths, mut cut) = parse_clip(&read_all(main), gnome);
            if let Some(f) = flag {
                cut |= read_all(f).trim() == "1";
            }
            let _ = tx.send(Msg::DeskPasted(paths, dest, cut, cell));
        });
    }

    pub fn desk_pasted(
        &mut self,
        paths: Vec<PathBuf>,
        dest: PathBuf,
        cut: bool,
        cell: Option<(i32, i32)>,
    ) {
        if cut {
            if let Some(d) = &self.data_dev {
                d.unset_selection(self.press_serial);
            }
        }
        self.desk_transfer(paths, dest, cut, cell);
    }
}

impl DataDeviceHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        dev: &WlDataDevice,
        x: f64,
        y: f64,
        s: &WlSurface,
    ) {
        let Some(offer) = dev.data::<DataDeviceData>().and_then(|d| d.drag_offer()) else {
            return;
        };
        let files = offer.with_mime_types(|m| m.iter().any(|t| t == URIS));
        // полка берёт и картинки из браузера: файла за ними нет, она его скачает (shelf_web.rs)
        let wanted = offer.with_mime_types(crate::shelf_web::wanted);
        // Стопка принимает только копию: не папка и не клетка рабочего стола.
        self.dnd.photo_offer=None;
        if let Some(id) = self.photo_drop_surface(s) {
            if files && self.photo_drop_capacity(id) > 0 && !self.st.photo.importing {
                offer.accept_mime_type(offer.serial, Some(URIS.into()));
                offer.set_actions(DndAction::Copy, DndAction::Copy);
                self.dnd.photo_offer = Some(offer);
            } else {
                offer.accept_mime_type(offer.serial, None);
            }
            return;
        }
        self.dnd.folder_offer = None;
        if let Some(id) = self.folder_surface(s) {
            offer.accept_mime_type(offer.serial, files.then(|| URIS.into()));
            if files {
                offer.set_actions(DndAction::Copy, DndAction::Copy);
                self.dnd.folder_offer = Some(offer);
                self.folder_hover(Some(id));
            }
            return;
        }
        // бар спрятан: файл у края поднимает его, как и курсор
        let edge = |x: &crate::app::Surf| x.kind == SKind::PeekEdge && x.layer.wl_surface() == s;
        if wanted.is_some() && self.surfs.values().any(edge) {
            offer.accept_mime_type(offer.serial, None);
            self.peek_edge(true);
            return;
        }
        if let Some(out) = self.dnd_over_shelf(s) {
            if self.st.set.shelf && wanted.is_some() && self.dnd.from_shelf.is_none() {
                offer.accept_mime_type(offer.serial, wanted);
                offer.set_actions(DndAction::Copy, DndAction::Copy);
                self.dnd.shelf_offer = Some(offer);
                self.shelf_drag_over(Some(out));
            } else {
                offer.accept_mime_type(offer.serial, None);
                if self.dnd.from_shelf.is_some() {
                    self.dnd.over_fan = true;
                    self.shelf_carry(self.dnd.shelf_grip, Some((x, y)));
                }
            }
            return;
        }
        let host = |x: &crate::app::Surf| matches!(x.kind, SKind::Bar | SKind::ShelfEdge) && x.layer.wl_surface() == s;
        if self.st.set.shelf && wanted.is_some() && self.dnd.from_shelf.is_none() && self.surfs.values().any(host) {
            offer.accept_mime_type(offer.serial, None);
            self.dnd.in_corner = self.shelf_edge_drag(s, x, y);
            self.dnd.edge = Some(s.clone());
            return;
        }
        if !self.dnd_over_desk(s) || self.st.editing || !files {
            offer.accept_mime_type(offer.serial, None);
            return;
        }
        offer.accept_mime_type(offer.serial, Some(URIS.into()));
        if self.dnd.src.is_some() && self.dnd.from_shelf.is_none() && !self.dnd.app {
            offer.set_actions(DndAction::Move | DndAction::Copy, DndAction::Move);
        } else {
            // чужие — копией, с Shift (композитор) — переносом
            offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
            self.st.desk.drag = Some(crate::desk::Drag::default());
        }
        self.dnd.offer = Some(offer);
        self.desk_drag_over(x as i32, y as i32);
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        if std::mem::take(&mut self.dnd.over_fan) {
            self.shelf_carry(None, None);
        }
        self.dnd.edge = None;
        if std::mem::take(&mut self.dnd.in_corner) {
            self.shelf_drag_over(None);
        }
        self.dnd.photo_offer=None;
        if self.dnd.folder_offer.as_ref().is_some_and(|o| !o.dropped) {
            self.dnd.folder_offer = None;
        }
        self.folder_hover(None);
        if self.dnd.shelf_offer.take().is_some() {
            self.shelf_drag_over(None);
        }
        if self.ptr.is_none() {
            self.peek_edge(false);
        }
        if self.dnd.offer.as_ref().is_some_and(|o| !o.dropped) {
            self.dnd.offer = None;
        }
        match self.st.desk.drag.as_mut() {
            Some(dr) if !dr.names.is_empty() => {
                dr.drop_cell = None;
                dr.drop_tile = None;
            }
            _ => self.st.desk.drag = None,
        }
        self.dirty(&SKind::Desk);
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        if self.dnd.over_fan {
            self.shelf_carry(self.dnd.shelf_grip, Some((x, y)));
            return;
        }
        if let Some(s) = self.dnd.edge.clone().filter(|_| !self.dnd.in_corner) {
            self.dnd.in_corner = self.shelf_edge_drag(&s, x, y);
            return;
        }
        if self.dnd.offer.as_ref().is_some_and(|o| self.dnd_over_desk(&o.surface)) {
            self.desk_drag_over(x as i32, y as i32);
        }
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, dev: &WlDataDevice) {
        let Some(offer) = dev.data::<DataDeviceData>().and_then(|d| d.drag_offer()) else {
            return;
        };
        if self.dnd.photo_offer.take().as_ref()==Some(&offer) {
            let Some(id)=self.photo_drop_surface(&offer.surface) else {offer.destroy(); return;};
            let cap = self.photo_drop_capacity(id);
            if cap == 0 || self.st.photo.importing || (offer.inner().version()>=3 && offer.selected_action!=DndAction::Copy) {
                offer.destroy(); return;
            }
            if self.dnd.src.is_some() {
                let paths = self.dnd.paths.iter().take(cap).cloned().collect();
                self.photo_import_paths(id, paths);
                offer.finish(); offer.destroy();
            } else if let Ok(pipe) = offer.receive(URIS.into()) {
                self.photo_import_pipe(id, pipe, offer);
            } else { offer.destroy(); }
            return;
        }
        if self.dnd.folder_offer.take().as_ref() == Some(&offer) {
            self.folder_hover(None);
            let id = self.folder_surface(&offer.surface);
            // без выбранного действия finish() — ошибка протокола
            let (Some(id), true) = (id, offer.inner().version() < 3 || offer.selected_action == DndAction::Copy) else {
                offer.destroy();
                return;
            };
            if self.dnd.src.is_some() {
                let paths = self.dnd.paths.clone();
                offer.finish();
                offer.destroy();
                self.folder_add(id, &paths);
            } else if let Ok(pipe) = offer.receive(URIS.into()) {
                let (tx, conn) = (self.tx.clone(), self.conn.clone());
                std::thread::spawn(move || {
                    let paths = crate::fileops::parse_uri_list(&read_all(pipe));
                    offer.finish();
                    offer.destroy();
                    let _ = conn.flush();
                    let _ = tx.send(Msg::FolderDrop(id, paths));
                });
            } else {
                offer.destroy();
            }
            return;
        }
        if self.dnd.shelf_offer.as_ref() == Some(&offer) {
            self.dnd.shelf_offer = None;
            // не взялось — закроется сама; взялось — срок продлит shelf_add
            self.shelf_drag_over(None);
            // без выбранного действия finish() — ошибка протокола
            if offer.inner().version() >= 3 && offer.selected_action != DndAction::Copy {
                offer.destroy();
                return;
            }
            self.shelf_loading();
            let (tx, conn, set) = (self.tx.clone(), self.conn.clone(), self.st.set.clone());
            std::thread::spawn(move || {
                let mimes = offer.with_mime_types(|m| m.to_vec());
                // виды данных — по одному: непрочитанное источнику писать незачем
                let get = |mime: &str, max: u64| {
                    use std::io::Read;
                    let mut b = vec![];
                    if let Ok(pipe) = offer.receive(mime.into()) {
                        let _ = conn.flush();
                        let _ = pipe.take(max).read_to_end(&mut b);
                    }
                    b
                };
                let done = || {
                    offer.finish();
                    offer.destroy();
                    let _ = conn.flush();
                };
                let r = crate::shelf_web::take(&mimes, get, done, || crate::shelf::web_dir(&set));
                let _ = tx.send(Msg::Shelf(crate::shelf::ShelfMsg::Drop(r)));
            });
            return;
        }
        if self.dnd.offer.as_ref()!=Some(&offer) {return;}
        // Не превращать поздний drop в перенос значка на стол, если виджет уже убрали.
        if !self.dnd_over_desk(&offer.surface) {
            offer.destroy(); self.dnd.offer = None; return;
        }
        // свои значки: перестановка, перенос в папку, открыть ярлыком
        if self.dnd.src.is_some() && self.dnd.from_shelf.is_none() && !self.dnd.app {
            self.desk_drag_end();
            offer.finish();
            offer.destroy();
            self.dnd.offer = None;
            return;
        }
        let Some(dr) = self.st.desk.drag.take() else {
            return;
        };
        let d = &self.st.desk;
        let at = match (&dr.drop_tile, dr.drop_cell) {
            (Some(n), _) if d.item(n).is_some_and(|i| i.launcher()) => DropAt::Launcher(n.clone()),
            (Some(n), _) => DropAt::Folder(d.dir.join(n)),
            (None, Some(c)) => DropAt::Cell(c),
            (None, None) => DropAt::Cell((0, 0)),
        };
        let mv = offer.selected_action == DndAction::Move;
        self.dnd.offer = Some(offer.clone());
        let Ok(pipe) = offer.receive(URIS.into()) else {
            self.dnd.offer = None;
            return;
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let paths = crate::fileops::parse_uri_list(&read_all(pipe));
            let _ = tx.send(Msg::DeskDropped(paths, at, mv));
        });
        self.dirty(&SKind::Desk);
    }
}

impl DataOfferHandler for App {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

impl DataSourceHandler for App {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }

    /// окно просит данные: путей перетаскивания или буфера, в нужном виде
    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        src: &WlDataSource,
        mime: String,
        mut fd: WritePipe,
    ) {
        let uri = |ps: &[PathBuf]| {
            ps.iter()
                .map(|p| hikari_px::icons::file_uri(p))
                .collect::<Vec<_>>()
        };
        let data: Option<String> = if self.dnd.src.as_ref().is_some_and(|s| s.inner() == src) {
            let ps = &self.dnd.paths;
            match mime.as_str() {
                URIS => Some(crate::fileops::uri_list(ps)),
                GNOME => Some(format!("copy\n{}", uri(ps).join("\n"))),
                _ => Some(
                    ps.iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            }
        } else {
            match self
                .dnd
                .clip
                .as_ref()
                .filter(|c| c.0.inner() == src)
                .map(|c| &c.1)
            {
                Some(Clip::Files(ps, cut)) => match mime.as_str() {
                    GNOME => Some(format!(
                        "{}\n{}",
                        if *cut { "cut" } else { "copy" },
                        uri(ps).join("\n")
                    )),
                    URIS => Some(crate::fileops::uri_list(ps)),
                    KDE_CUT => Some("1".into()),
                    _ => Some(
                        ps.iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                },
                Some(Clip::Text(t)) => Some(t.clone()),
                None => None,
            }
        };
        if let Some(d) = data {
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = fd.write_all(d.as_bytes());
            });
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, src: &WlDataSource) {
        if self.dnd.src.as_ref().is_some_and(|s| s.inner() == src) {
            if self.dnd.from_shelf.is_some() {
                self.shelf_dropped(false);
            }
            self.dnd_out_done();
        } else if self.dnd.clip.as_ref().is_some_and(|c| c.0.inner() == src) {
            // буфер занял кто-то другой: вырезанное больше не бледное
            self.dnd.clip = None;
            self.st.desk.cut.clear();
            self.dirty(&SKind::Desk);
        }
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, src: &WlDataSource) {
        if self.dnd.src.as_ref().is_some_and(|s| s.inner() == src) {
            if let Some(p) = self.dnd.from_shelf.take() {
                self.shelf_dropped(true);
                // забрали — карты больше нет; снятое — список роликов сеанса, в нём вытащенный остаётся
                if !self.st.shelf.clips {
                    self.shelf_remove(&p);
                }
            }
            self.dnd_out_done();
        }
    }

    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

smithay_client_toolkit::delegate_data_device!(App);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_formats_parse() {
        let (p, cut) = parse_clip("cut\nfile:///home/u/Desktop/a%20b.txt\nfile:///tmp/c", true);
        assert!(cut);
        assert_eq!(
            p,
            vec![
                PathBuf::from("/home/u/Desktop/a b.txt"),
                PathBuf::from("/tmp/c")
            ]
        );
        let (p, cut) = parse_clip("file:///tmp/x\r\n# comment\r\n/tmp/y\r\n", false);
        assert!(!cut);
        assert_eq!(p, vec![PathBuf::from("/tmp/x"), PathBuf::from("/tmp/y")]);
    }
}
