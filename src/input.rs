// Ввод: мышь (зоны, перетаскивание, колесо; оверлей скриншота — первым) и клавиатура (той
// поверхности, у которой фокус).

use crate::app::*;
use crate::audio;
use crate::ui::{Act, Cur, Field, Zone};

use smithay_client_toolkit::seat::{
    keyboard::{KeyEvent, Keysym, Modifiers},
    pointer::{AxisScroll, PointerEvent, PointerEventKind},
};
use std::time::Instant;
use wayland_client::protocol::{wl_pointer::AxisSource, wl_surface};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

impl App {
    // ── ввод ────────────────────────────────────────────────────────────────
    pub(crate) fn zone_at(&self, sid: u32, x: f64, y: f64) -> Option<Zone> {
        let zones = if sid >= LOCK_BASE {
            self.lock_surfs
                .get((sid - LOCK_BASE) as usize)
                .map(|l| &l.zones)
        } else {
            self.surfs.get(&sid).map(|s| &s.zones)
        }?;
        zones.iter().rev().find(|z| z.r.contains(x, y)).cloned()
    }

    pub(crate) fn set_cursor(&mut self, c: Cur) {
        let shape = match c {
            Cur::Default => Shape::Default,
            Cur::Pointer => Shape::Pointer,
            Cur::Grab => Shape::Grabbing,
            Cur::Text => Shape::Text,
            Cur::Resize => Shape::SeResize,
        };
        if self.cursor_now == Some(shape) {
            return;
        }
        self.cursor_now = Some(shape);
        if let Some(d) = &self.cursor_dev {
            d.set_shape(self.enter_serial, shape);
        }
    }

    pub(crate) fn surf_of(&self, s: &wl_surface::WlSurface) -> Option<u32> {
        if let Some((i, _)) = self.surfs.iter().find(|(_, x)| x.layer.wl_surface() == s) {
            return Some(*i);
        }
        self.lock_surfs
            .iter()
            .position(|l| l.s.wl_surface() == s)
            .map(|i| LOCK_BASE + i as u32)
    }

    pub(crate) fn mark(&mut self, sid: u32) {
        if sid >= LOCK_BASE {
            if let Some(l) = self.lock_surfs.get_mut((sid - LOCK_BASE) as usize) {
                l.dirty = true;
            }
        } else if let Some(s) = self.surfs.get_mut(&sid) {
            s.dirty = true;
        }
    }

    pub fn surf_kind(&self, sid: u32) -> Option<SKind> {
        self.surfs.get(&sid).map(|s| s.kind.clone())
    }

    // Поверхность под курсором могут уничтожить до wl_pointer.leave (полоса дока,
    // закрытая по Esc всплывашка). В обоих случаях запускаем те же таймеры ухода.
    pub(crate) fn pointer_left(&mut self, sid: u32, kind: &SKind) {
        if self.ptr.map(|p| p.0) != Some(sid) {
            return;
        }
        self.ptr = None;
        self.island_page_axis.clear();
        match kind {
            SKind::Dock | SKind::DockEdge => {
                self.dock_hover(false);
                // общий нижний край: ушёл с ловца дока — и с края бара; с дока — с поднятого бара
                if self.peek_shares_dock() {
                    if *kind == SKind::DockEdge {
                        self.peek_edge(false);
                    }
                    self.peek_bar(false);
                }
            }
            SKind::PeekEdge => self.peek_edge(false),
            SKind::Bar | SKind::Popup | SKind::Menu => self.peek_bar(false),
            _ => {}
        }
    }

    pub(crate) fn on_pointer(&mut self, e: &PointerEvent) {
        let Some(sid) = self.surf_of(&e.surface) else {
            return;
        };
        // Старый док уже пропускает ввод, но enter/motion от него могли стоять в очереди.
        if matches!(e.kind, PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. })
            && self.surfs.get(&sid).is_some_and(|s| s.kind == SKind::Dock && s.closing)
        {
            return;
        }
        // оверлей скриншота — первым: у него своя протяжка, рисование и кнопки (snap.rs)
        if self.surf_kind(sid) == Some(SKind::Snap) {
            self.snap_on_pointer(sid, e);
            return;
        }
        let (x, y) = e.position;
        match e.kind {
            PointerEventKind::Enter { serial } => {
                self.island_page_axis.clear();
                // sync_dock должен видеть, на каком ловце сейчас курсор.
                self.ptr = Some((sid, x, y));
                if matches!(self.surf_kind(sid), Some(SKind::Dock | SKind::DockEdge)) {
                    self.dock_hover(true);
                }
                match self.surf_kind(sid) {
                    Some(SKind::PeekEdge) => self.peek_edge(true),
                    Some(SKind::Bar | SKind::Popup | SKind::Menu) => self.peek_bar(true),
                    // бар и док у одного нижнего края: ловец дока лежит поверх полосы бара и
                    // поднимает оба; док под курсором держит поднятый бар
                    Some(SKind::DockEdge) if self.peek_shares_dock() => self.peek_edge(true),
                    Some(SKind::Dock) if self.peek_shares_dock() => self.peek_bar(true),
                    _ => {}
                }
                self.enter_serial = serial;
                // вернулись на раскрытый островок, бар или меню трея из островка — не сворачивать
                if self.surfs.get(&sid).is_some_and(|s| {
                    s.anchor_side == "island" || s.kind == SKind::Bar || s.kind == SKind::Menu
                }) {
                    self.st.island.leave = None;
                }
                self.cursor_now = None;
                self.emoji_pointer(sid, x, y);
                let c = self
                    .zone_at(sid, x, y)
                    .map(|z| z.cur)
                    .unwrap_or(Cur::Default);
                self.set_cursor(c);
                self.mark(sid);
                if let Some(SKind::Notifs) = self.surf_kind(sid) {
                    self.st.notifs.hover = true;
                }
            }
            PointerEventKind::Leave { .. } => {
                // Ловец дока не уничтожаем на leave: до enter панели может быть зазор.
                if self.st.tip.is_some() && self.surf_kind(sid) == Some(SKind::Bar) {
                    self.privacy_tip_close();
                }
                // курсор ушёл с раскрытого островка: свернуть чуть погодя (island_tick)
                let from_menu =
                    self.surf_kind(sid) == Some(SKind::Menu) && self.st.popup_is("island");
                if (from_menu
                    || self
                        .surfs
                        .get(&sid)
                        .is_some_and(|s| s.anchor_side == "island" && !s.closing))
                    && self.press.is_none()
                {
                    self.st.island.leave = Some(std::time::Instant::now());
                }
                if let Some(kind) = self.surf_kind(sid) {
                    self.pointer_left(sid, &kind);
                }
                self.mark(sid);
                if let Some(SKind::Notifs) = self.surf_kind(sid) {
                    self.st.notifs.hover = false;
                    self.st.notifs.resume();
                }
            }
            PointerEventKind::Motion { .. } => {
                let before = self.ptr.and_then(|p| {
                    if p.0 == sid {
                        self.zone_at(sid, p.1, p.2)
                    } else {
                        None
                    }
                });
                self.ptr = Some((sid, x, y));
                self.emoji_pointer(sid, x, y);
                if self.press.is_some() {
                    self.on_drag(x, y);
                    return;
                }
                let after = self.zone_at(sid, x, y);
                if !after.as_ref().is_some_and(|z| z.act == Act::Popup("island")) {
                    self.island_page_axis.clear();
                }
                match after.as_ref().map(|z| (&z.act, z.r)) {
                    Some((Act::Privacy(k), r)) => self.privacy_tip(k, sid, r),
                    _ if self.st.tip.is_some() => self.privacy_tip_close(),
                    _ => {}
                }
                let c = after.as_ref().map(|z| z.cur).unwrap_or(Cur::Default);
                self.set_cursor(c);
                // док увеличивает значки за курсором — каждый сдвиг, а не только смену зоны
                if self.surf_kind(sid) == Some(SKind::Dock) && self.st.set.dock_anim == "magnify" {
                    self.mark(sid);
                }
                if before.as_ref().map(|z| (&z.act, z.r)) != after.as_ref().map(|z| (&z.act, z.r)) {
                    self.mark(sid);
                    if let Some(z) = &after {
                        self.on_hover(&z.act);
                    }
                }
            }
            PointerEventKind::Press { button, serial, .. } => {
                self.island_page_axis.clear();
                self.ptr = Some((sid, x, y));
                self.press_serial = serial;
                let z = self.zone_at(sid, x, y);
                // заголовок окна настроек: окно двигает niri, как за его рамку
                if let (Some(Act::MDrag), Some(win), Some(seat)) = (
                    z.as_ref().map(|z| &z.act),
                    self.surfs.get(&sid).and_then(|s| s.layer.window()),
                    self.seat.seats().next(),
                ) {
                    if button == 0x110 {
                        win.move_(&seat, serial);
                        return;
                    }
                }
                let (sx, sy) = self.surfs.get(&sid).map(|s| s.applied).unwrap_or((0, 0));
                if let Some(z) = z {
                    // тащим от того места, где поверхность реально стоит
                    let start = (sx, sy);
                    self.press = Some(Press {
                        sid,
                        act: z.act.clone(),
                        button,
                        x,
                        y,
                        zone: z.r,
                        ax: x + sx as f64,
                        ay: y + sy as f64,
                        moved: false,
                        start,
                        origin: (sx, sy),
                    });
                    if let Act::WDrag(id) | Act::WMenu(id) | Act::WResize(id, _) = z.act {
                        self.select_widget(id);
                    }
                    if matches!(z.act, Act::DeskItem(_) | Act::DeskBg) {
                        self.desk_press(&z.act, button, x as i32, y as i32);
                    }
                    if z.act.is_drag() && button == 0x110 {
                        self.on_drag(x, y);
                    }
                    // рука — у ползунков и окон; значки стола тянутся обычным курсором
                    if z.act.is_drag() && !matches!(z.act, Act::DeskItem(_) | Act::DeskBg | Act::DockItem(_)) {
                        self.set_cursor(Cur::Grab);
                    }
                } else {
                    // клик мимо панели — по затемнению или ловцу: закрыть
                    match self.surf_kind(sid) {
                        Some(SKind::Dim) if self.st.modal == Some(Modal::Walls) => {
                            self.walls_back()
                        }
                        Some(SKind::Dim) => self.close_modal(),
                        Some(SKind::Catcher) => {
                            self.close_popup();
                            self.close_menu();
                            if self.st.walls_anchored
                                || matches!(
                                    self.st.modal,
                                    Some(Modal::Launcher | Modal::Clipboard | Modal::Emoji)
                                )
                            {
                                self.close_modal();
                            }
                        }
                        _ => {}
                    }
                }
                self.mark(sid);
            }
            PointerEventKind::Release { button, .. } => {
                let p = self.press.take();
                self.mark(sid);
                if let Some(p) = p {
                    if p.act.is_drag() {
                        // значок дока: щелчком остаётся, если его так и не потащили (дрогнула рука,
                        // док заперт)
                        let dock_dragged = self.st.dock_drag.borrow().is_some();
                        self.on_drag_end(&p);
                        if p.moved && (!matches!(p.act, Act::DockItem(_)) || dock_dragged) {
                            return;
                        }
                    }
                    let z = self.zone_at(sid, x, y);
                    if z.map(|z| z.act == p.act).unwrap_or(false) && p.button == button {
                        self.on_click(p.act, button, sid, p.zone);
                    }
                }
            }
            PointerEventKind::Axis { horizontal, vertical, source, .. } => {
                self.island_page_scroll(sid, x, y, horizontal, vertical, source);
                let d = if vertical.discrete != 0 {
                    vertical.discrete as f64
                } else if vertical.value120 != 0 {
                    vertical.value120 as f64 / 120.0
                } else {
                    vertical.absolute / 15.0
                };
                if d.abs() < 0.01 {
                    return;
                }
                if let Some(z) = self.zone_at(sid, x, y) {
                    let d = if d > 0.0 { 1 } else { -1 };
                    // окно настроек: колесо листает вкладку, если есть куда (ползунки и числа под
                    // курсором не меняются сами, пока листаешь); листать нечего — как раньше
                    let settings = self
                        .surfs
                        .get(&sid)
                        .is_some_and(|s| s.kind == SKind::Settings);
                    if matches!(z.act, Act::DropPick(_) | Act::DropScroll)
                        || (settings && matches!(z.act, Act::SFont(_) | Act::SFontScroll))
                    {
                        self.on_wheel(z.act, d);
                    } else if settings && z.act == Act::UpdLog {
                        self.upd_log_scroll(d);
                    } else if settings && matches!(z.act, Act::SSideScroll | Act::STab(_)) {
                        self.settings_side_scroll(d);
                    } else if !(settings && self.settings_scroll(d)) {
                        self.on_wheel(z.act, d);
                    }
                }
            }
        }
    }

    fn island_page_scroll(
        &mut self,
        sid: u32,
        x: f64,
        y: f64,
        horizontal: AxisScroll,
        vertical: AxisScroll,
        source: Option<AxisSource>,
    ) {
        use crate::island_pages::AxisDevice;
        let presented = self.st.set.island_page_swipe
            && crate::island::on(&self.st.set)
            && self.surf_kind(sid) == Some(SKind::Bar)
            && self.press.is_none()
            && !self.st.locked
            && !self.st.editing
            && self.st.popup.is_none()
            && self.st.modal.is_none()
            && self.st.menu.is_none()
            && self.st.island.closing.is_none()
            && self.st.island.live.is_none()
            && self.zone_at(sid, x, y).is_some_and(|z| z.act == Act::Popup("island"));
        if !presented || source == Some(AxisSource::Continuous) {
            self.island_page_axis.clear();
            return;
        }
        let available = crate::island::page_availability(&self.st);
        if !available.any_extra() {
            self.island_page_axis.clear();
            return;
        }
        let detent = |axis: AxisScroll| {
            if axis.value120 != 0 {
                f64::from(axis.value120) / 120.0
            } else if axis.discrete != 0 {
                f64::from(axis.discrete)
            } else {
                axis.absolute / 15.0
            }
        };
        let discrete = horizontal.value120 != 0
            || horizontal.discrete != 0
            || vertical.value120 != 0
            || vertical.discrete != 0;
        let (device, dx, dy) = match source {
            Some(AxisSource::Finger) => (AxisDevice::Finger, horizontal.absolute, vertical.absolute),
            Some(AxisSource::Wheel | AxisSource::WheelTilt) => {
                (AxisDevice::Wheel, detent(horizontal), detent(vertical))
            }
            _ if discrete => (AxisDevice::Wheel, detent(horizontal), detent(vertical)),
            _ => (AxisDevice::Smooth, horizontal.absolute, vertical.absolute),
        };
        if let Some(direction) = self.island_page_axis.handle(
            Instant::now(),
            device,
            dx,
            dy,
            horizontal.stop || (vertical.stop && dx == 0.0),
        ) {
            let next = self.st.island_page.step(direction, available);
            if self.st.island_page != next {
                self.st.island_page = next;
                self.dirty(&SKind::Bar);
            }
        }
    }

    pub(crate) fn on_drag(&mut self, x: f64, y: f64) {
        let Some(p) = self.press.as_mut() else { return };
        if (x - p.x).abs() + (y - p.y).abs() > 3.0 {
            p.moved = true;
        }
        let sid = p.sid;
        let act = p.act.clone();
        let zone = p.zone;
        let (press, button) = ((p.x, p.y), p.button);
        if matches!(act, Act::DeskItem(_) | Act::DeskBg) {
            if p.moved && button == 0x110 {
                self.desk_drag(&act, press, x, y);
            }
            return;
        }
        let (sx, sy) = p.origin;
        let ax = x + sx as f64;
        let ay = y + sy as f64;
        let (dx, dy) = (ax - p.ax, ay - p.ay);
        let start = p.start;
        let frac = ((x - zone.x as f64) / zone.w.max(1) as f64).clamp(0.0, 1.0) as f32;
        // вертикальные ползунки панели управления: снизу вверх
        let vfrac = (1.0 - (y - zone.y as f64) / zone.h.max(1) as f64).clamp(0.0, 1.0);
        match act {
            Act::CtlVol => {
                self.ctl_volume(vfrac);
                return;
            }
            Act::CtlBright => {
                self.ctl_brightness(vfrac as f32);
                return;
            }
            Act::CtlVolH => {
                self.ctl_volume(frac as f64);
                return;
            }
            Act::CtlBrightH => {
                self.ctl_brightness(frac);
                return;
            }
            Act::FanLevel => {
                let c = crate::fan::cell_at(y - zone.y as f64, zone.h);
                if c != self.st.fan.cell() {
                    self.st.fan.apply(c);
                    self.dirty(&SKind::Popup);
                    self.dirty(&SKind::Bar);
                }
                return;
            }
            Act::SSlider(key, from, to, seg) => {
                let f = (frac * seg as f32).ceil() / seg as f32;
                self.slider_set(key, from + f * (to - from));
            }
            Act::TimerVol(id) => {
                // громкость сигнала таймера — шагами по 5%
                if let Some(w) = self.st.set.widget_mut(id) {
                    w.volume = (frac * 20.0).round() / 20.0;
                }
                self.settings_changed();
            }
            Act::VolSlider => audio::set_volume(frac as f64 * 1.0),
            Act::WatchTime => {
                if p.moved {
                    self.watch_drag(dy);
                }
                return;
            }
            Act::IslVol => {
                self.st.island.held = Some((false, Instant::now()));
                self.ctl_volume(frac as f64);
                return;
            }
            Act::IslBright => {
                self.st.island.held = Some((true, Instant::now()));
                self.ctl_brightness(frac);
                return;
            }
            Act::MicSlider => audio::set_mic(frac as f64),
            Act::AppVol(i) => audio::set_stream(i, frac as f64),
            Act::MediaSeek => {
                // остальные карточки плеера догонят при отпускании (on_drag_end)
                if self.st.seek != Some(frac) {
                    self.st.seek = Some(frac);
                    self.mark(sid);
                }
            }
            Act::DockItem(i) => {
                // запертый док не тащится: зажатие — как обычное наведение (увеличение за курсором)
                if p.moved && button == 0x110 && !self.st.set.dock_locked {
                    self.dock_drag(i, sid, x, y);
                } else {
                    self.mark(sid);
                }
                return;
            }
            Act::MDrag => {
                if p.moved {
                    self.modal_drag(sid, dx, dy);
                }
                return;
            }
            Act::LaunchDrag => {
                if p.moved {
                    self.launcher_drag(sid, dx, dy);
                }
                return;
            }
            Act::SModDrag(..) | Act::SModNew(_) => {
                if p.moved {
                    let press = (p.x, p.y);
                    self.bar_drag(&act, zone, press, x, y);
                }
                return;
            }
            Act::SCtlDrag(..) => {
                if p.moved {
                    let press = (p.x, p.y);
                    self.ctl_drag(&act, zone, press, x, y);
                }
                return;
            }
            Act::IslTile(_) | Act::IslSize(_) | Act::IslNew(_) | Act::IslMod(_) => {
                if p.moved {
                    let press = (p.x, p.y);
                    self.island_drag(&act, zone, press, x, y);
                }
                return;
            }
            Act::WDrag(id) => {
                if p.moved {
                    let wallclock = self.surf_kind(sid) == Some(SKind::WallClock);
                    let rise = if wallclock { 0 } else { crate::widgets::RISE };
                    let (nx, ny) = (
                        (start.0 as f64 + dx).round() as i32,
                        (start.1 as f64 + rise as f64 + dy).round() as i32,
                    );
                    let (out, ww, wh) = self
                        .surfs
                        .get(&sid)
                        .map(|s| {
                            let r = crate::widgets::visible_rect(s);
                            (s.output.clone(), r.w, r.h)
                        })
                        .unwrap_or_default();
                    let (ow, oh) = self.output_size(&out);
                    // виджет всё время едет ровно за курсором. Курсор почти встал (прицеливаются) —
                    // появляются призрак и крест: туда магниты поставят виджет при отпускании
                    // (widget_snap_drop). На быстром движении их нет, и отпущенный на ходу виджет
                    // остаётся где отпустили. Порог с запасом: появившийся призрак гаснет лишь
                    // на заметно большей скорости. Shift — без магнитов, по 2 px как раньше
                    // скорость — по пути за окно 120 мс, а не между соседними событиями:
                    // поверхность едет под курсором, и отдельные события дают ложные «стоп»
                    const WIN: f64 = 120.0;
                    let now = Instant::now();
                    let (mut path, shown) = self.wdrag_vel.take().unwrap_or_default();
                    path.push_back((now, dx, dy));
                    while path.len() > 2
                        && now.duration_since(path[1].0).as_secs_f64() * 1000.0 >= WIN
                    {
                        path.pop_front();
                    }
                    let (t0, x0, y0) = path[0];
                    let ms = now.duration_since(t0).as_secs_f64() * 1000.0;
                    // окно ещё не набралось (драг только начался) — считаем, что быстро
                    let speed = if ms < WIN * 0.75 {
                        f64::MAX
                    } else {
                        ((dx - x0).powi(2) + (dy - y0).powi(2)).sqrt() / ms
                    };
                    let slow = !self.mods.shift && if shown { speed < 0.3 } else { speed < 0.12 };
                    self.wdrag_vel = Some((path, slow));
                    let (nx, ny, ghost) = if self.mods.shift {
                        let (x, y) =
                            crate::widgets::keep_visible(nx / 2 * 2, ny / 2 * 2, ww, wh, ow, oh);
                        (x, y, None)
                    } else {
                        let (gx, gy, cross) = if slow {
                            self.widget_snap_pos(sid, nx, ny)
                        } else {
                            (0, 0, (false, false))
                        };
                        if self.st.snap_cross != cross {
                            self.st.snap_cross = cross;
                            self.dirty(&SKind::EditGrid);
                        }
                        let (x, y) = crate::widgets::keep_visible(nx, ny, ww, wh, ow, oh);
                        (x, y, slow.then(|| crate::gfx::R::new(gx, gy, ww, wh)))
                    };
                    if self.st.snap_ghost != ghost {
                        self.st.snap_ghost = ghost;
                        self.dirty(&SKind::EditGrid);
                    }
                    if let Some(w) = self.st.set.widget_mut(id) {
                        w.x = nx;
                        w.y = ny;
                    }
                    // двигаем только эту поверхность, без записи настроек; ручки на сетке — за ней
                    self.move_surface(sid, nx, ny - rise);
                    self.dirty(&SKind::EditGrid);
                    // часы за объектом: перетащили — место своё, заплатка объекта — под новое
                    if wallclock {
                        if let Some(w) = self.st.set.widget_mut(id) {
                            w.auto = false;
                        }
                        self.sync_wallclock();
                    }
                    if self
                        .st
                        .set
                        .widgets
                        .iter()
                        .any(|w| w.id == id && w.color == "wall")
                    {
                        self.widget_contrast();
                    }
                }
                return;
            }
            Act::EditBarDrag => {
                if p.moved {
                    let out = self
                        .surfs
                        .get(&sid)
                        .map(|s| s.output.clone())
                        .unwrap_or_default();
                    let (ow, oh) = self.output_size(&out);
                    let (bw, bh) = self.surfs.get(&sid).map(|s| (s.w, s.h)).unwrap_or((0, 0));
                    let nx = ((start.0 as f64 + dx).round() as i32).clamp(0, (ow - bw).max(0));
                    let ny = ((start.1 as f64 + dy).round() as i32).clamp(0, (oh - bh).max(0));
                    self.move_surface(sid, nx, ny);
                }
                return;
            }
            Act::WResize(id, corner) => {
                if p.moved {
                    if self
                        .st
                        .set
                        .widgets
                        .iter()
                        .any(|w| w.id == id && w.kind != "wallclock")
                    {
                        // ручки — на своём слое во весь экран: он не двигается, сдвиг указателя точный
                        self.widget_resize(id, corner, dx, dy);
                    } else {
                        self.wallclock_resize(id, corner, dx, dy);
                    }
                }
                return;
            }
            _ => {}
        }
        self.mark(sid);
    }

    /// сдвинуть поверхность; положение считается применённым, когда композитор ответит на sync
    pub fn move_surface(&mut self, sid: u32, x: i32, y: i32) {
        let Some(s) = self.surfs.get_mut(&sid) else {
            return;
        };
        if s.margin == (x, y) {
            return;
        }
        s.layer.set_margin(y, 0, 0, x);
        s.margin = (x, y);
        s.layer.commit();
        self.conn.display().sync(&self.qh, (sid, x, y));
    }

    /// куда магниты поставили бы виджет sid из (nx, ny): края, крест, бар, соседи, сетка
    fn widget_snap_pos(&self, sid: u32, nx: i32, ny: i32) -> (i32, i32, (bool, bool)) {
        let out = self
            .surfs
            .get(&sid)
            .map(|s| s.output.clone())
            .unwrap_or_default();
        let (ow, oh) = self.output_size(&out);
        let (ww, wh) = self.surfs.get(&sid).map(|s| {
            let r = crate::widgets::visible_rect(s);
            (r.w, r.h)
        }).unwrap_or((0, 0));
        let bars = [self.bar_bottom(&out), oh - self.bar_reserve_bottom(&out)];
        let others: Vec<crate::gfx::R> = self
            .surfs
            .iter()
            .filter(|(k, s)| {
                **k != sid
                    && match s.kind {
                        SKind::Widget(_) => true,
                        // спящие часы за объектом (точка 1×1) — не магнит
                        SKind::WallClock => crate::wallclock::on(&self.st),
                        _ => false,
                    }
                    && !s.closing
                    && s.output == out
            })
            .map(|(_, s)| crate::widgets::visible_rect(s))
            .collect();
        crate::widgets::snap(nx, ny, ww, wh, ow, oh, &bars, &others)
    }

    /// виджет отпустили: теперь, и только теперь, магниты ставят его на место
    fn widget_snap_drop(&mut self, sid: u32, id: u32) {
        // призрака нет — тащили со Shift (свободно): магниты не применяем,
        // даже если Shift отпустили раньше кнопки мыши
        if self.st.snap_ghost.is_none() {
            return;
        }
        let Some((nx, ny)) = self
            .st
            .set
            .widgets
            .iter()
            .find(|w| w.id == id)
            .map(|w| (w.x, w.y))
        else {
            return;
        };
        let (nx, ny, _) = self.widget_snap_pos(sid, nx, ny);
        if let Some(w) = self.st.set.widget_mut(id) {
            w.x = nx;
            w.y = ny;
        }
        // координаты логические (с RISE): поверхности — мимо него, как в on_drag
        let rise = if self.surf_kind(sid) == Some(SKind::WallClock) {
            0
        } else {
            crate::widgets::RISE
        };
        self.move_surface(sid, nx, ny - rise);
        if self.surf_kind(sid) == Some(SKind::WallClock) {
            self.sync_wallclock();
        }
    }

    pub(crate) fn on_drag_end(&mut self, p: &Press) {
        if matches!(p.act, Act::DeskItem(_) | Act::DeskBg) {
            self.desk_drag_end();
        }
        if let Act::MDrag = p.act {
            self.mdrag = None;
        }
        if let Act::DockItem(_) = p.act {
            self.dock_drop();
        }
        if p.act == Act::LaunchDrag {
            self.launcher_drag_end();
        }
        if matches!(p.act, Act::SModDrag(..) | Act::SModNew(_)) {
            self.bar_drop();
        }
        if matches!(p.act, Act::SCtlDrag(..)) {
            self.ctl_drop();
        }
        if matches!(
            p.act,
            Act::IslTile(_) | Act::IslSize(_) | Act::IslNew(_) | Act::IslMod(_)
        ) {
            self.island_drop();
        }
        if p.act == Act::WatchTime {
            self.st.watch.drag_from = None;
            // протянули — это не щелчок: двойной не считать
            if p.moved {
                self.st.watch.click_at = None;
            }
        }
        if let (Act::MediaSeek, Some(f)) = (&p.act, self.st.seek.take()) {
            // одна перемотка на отпускание, а не процесс playerctl на каждое движение
            let m = &mut self.st.media;
            if m.length > 0.0 {
                m.pos = f as f64 * m.length;
                m.at = Instant::now();
                crate::media::seek(&m.inst, m.pos);
            }
            self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_) | SKind::OvMedia));
        }
        if let Act::SSlider(..) = p.act {
            // ползунок отпустили: теперь пересчитать обои (если это был их ползунок)
            self.sync_wall();
        }
        if let Act::WResize(..) = p.act {
            self.st.wresize_from = None;
        }
        if let Act::WDrag(id) = p.act {
            // рамка с ручками возвращается на новое место
            if self.wdrag_vel.take().is_some() {
                self.dirty(&SKind::EditGrid);
            }
            // отпустили: магниты ставят виджет окончательно, призрак гаснет;
            // обои под переставленным другие
            if p.moved {
                self.widget_snap_drop(p.sid, id);
            }
            if self.st.snap_ghost.take().is_some() {
                self.dirty(&SKind::EditGrid);
            }
            self.widget_contrast();
            if self.st.snap_cross != (false, false) {
                self.st.snap_cross = (false, false);
                self.dirty(&SKind::EditGrid);
            }
        }
    }

    pub(crate) fn on_hover(&mut self, a: &Act) {
        match a {
            Act::PowerDo(i) => self.st.power_cur = *i,
            Act::LaunchRow(i) => self.launcher_hover(*i),
            Act::EmojiCell(i) => self.emoji_hover(*i),
            Act::EmojiRecent(k) => self.emoji_recent_hover(*k),
            Act::Menu(i) => {
                if let Some(m) = self.st.menu.as_mut() {
                    m.cur = Some(*i);
                }
            }
            _ => {}
        }
    }

    // ── клавиатура ──────────────────────────────────────────────────────────
    pub(crate) fn on_key(&mut self, e: &KeyEvent) {
        if self.st.locked {
            self.lock_key(e);
            return;
        }
        let Some(sid) = self.kb_surf else { return };
        match self.surf_kind(sid) {
            Some(SKind::Modal) => match self.st.modal {
                Some(Modal::Power) => self.power_key(e),
                Some(Modal::Reply) => self.reply_key(e),
                Some(Modal::Walls) => self.walls_key(e),
                Some(Modal::Launcher) => self.launcher_key(e),
                Some(Modal::Clipboard) => self.clip_key(e),
                Some(Modal::Emoji) => self.emoji_key(e),
                None => {}
            },
            Some(SKind::Settings) => self.settings_key(e),
            Some(SKind::Popup) => self.popup_key(e),
            Some(SKind::Menu) => self.menu_key(e),
            Some(SKind::Widget(id)) => {
                if !self.notes_key(id, e) {
                    self.widget_key(e);
                }
            }
            Some(SKind::Desk) => self.desk_key(e),
            Some(SKind::Snap) => {
                self.snap_key(e);
                return;
            }
            Some(SKind::Info) => {
                if matches!(e.keysym, Keysym::Escape | Keysym::Return) {
                    self.desk_info_close();
                }
            }
            Some(SKind::EditBar) => {
                if matches!(e.keysym, Keysym::Escape | Keysym::Return) {
                    self.set_editing(false);
                }
            }
            _ => {}
        }
        self.mark(sid);
    }

    /// общая правка поля: true — клавиша поглощена
    pub fn edit_field(f: &mut Field, e: &KeyEvent, mods: &Modifiers) -> bool {
        match e.keysym {
            Keysym::BackSpace => f.backspace(mods.ctrl),
            Keysym::Delete => f.delete(),
            Keysym::Left => f.left(),
            Keysym::Right => f.right(),
            Keysym::Home => f.home(),
            Keysym::End => f.end(),
            _ => {
                if mods.ctrl {
                    // Ctrl+A/U/V — и в русской раскладке (по положению), и в AZERTY/Dvorak (по букве)
                    match crate::keys::latin_letter(e) {
                        Some('U') => f.clear(),
                        Some('A') => f.select_all(),
                        Some('V') => {
                            if let Some(t) = hikari_px::ui::paste() {
                                f.insert(&t);
                            }
                        }
                        _ => return false,
                    }
                    return true;
                }
                match &e.utf8 {
                    Some(s) if !s.is_empty() && !s.chars().any(|c| c.is_control()) => f.insert(s),
                    _ => return false,
                }
            }
        }
        true
    }
}
