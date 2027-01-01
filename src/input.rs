// Ввод: мышь (зоны, перетаскивание, колесо; оверлей скриншота — первым) и клавиатура (той
// поверхности, у которой фокус).

use crate::ctlpanel::CtlAct;
use crate::app::*;
use crate::audio;
use crate::ui::{Act, Cur, Field, Zone};

use smithay_client_toolkit::seat::{
    keyboard::{KeyEvent, Keysym, Modifiers},
    pointer::{PointerEvent, PointerEventKind},
};
use std::time::Instant;
use wayland_client::protocol::wl_surface;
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
            Cur::Resize => {
                let side = |act: &Act| match act { Act::WResize(_, n) => Some(*n), _ => None };
                let edge = self.press.as_ref().and_then(|p| side(&p.act)).or_else(|| {
                    let (sid, x, y) = self.ptr?;
                    side(&self.zone_at(sid, x, y)?.act)
                });
                match edge {
                    Some(0 | 2) => Shape::EwResize,
                    Some(1 | 3) => Shape::NsResize,
                    _ => Shape::SeResize,
                }
            }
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
        self.st.widget_music_pages.clear_scroll(sid);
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
            SKind::Bar | SKind::Popup | SKind::Menu | SKind::TaskView => self.peek_bar(false),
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
        if self.surf_kind(sid) == Some(SKind::Annotate) {
            self.annotate_pointer(sid, e);
            return;
        }
        if self.surf_kind(sid) == Some(SKind::Snap) {
            self.snap_on_pointer(sid, e);
            return;
        }
        // угол экрана за баром зовёт веер; кнопкам бара это не мешает
        if self.st.set.shelf {
            self.shelf_edge_pointer(sid, e);
        }
        // веер разбирает мышь сам
        match self.surf_kind(sid) {
            Some(SKind::Shelf) => {
                self.shelf_pointer(sid, e);
                return;
            }
            Some(SKind::ShelfCatch) => {
                if matches!(e.kind, PointerEventKind::Press { .. }) {
                    self.shelf_close();
                }
                return;
            }
            _ => {}
        }
        let (x, y) = e.position;
        match e.kind {
            PointerEventKind::Enter { serial } => {
                // sync_dock должен видеть, на каком ловце сейчас курсор.
                self.ptr = Some((sid, x, y));
                if let Some(o) = self.st.folder.as_mut() {
                    o.away = None;
                }
                if matches!(self.surf_kind(sid), Some(SKind::Dock | SKind::DockEdge)) {
                    self.dock_hover(true);
                }
                match self.surf_kind(sid) {
                    Some(SKind::PeekEdge) => self.peek_edge(true),
                    Some(SKind::Bar | SKind::Popup | SKind::Menu | SKind::TaskView) => self.peek_bar(true),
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
                // влетел прямо на программу панели задач и замер: движения уже не будет
                if self.zone_at(sid, x, y).is_some_and(|z| matches!(z.act, Act::TaskApp(_) | Act::DockItem(_))) {
                    self.task_view_watch();
                }
                let c = self
                    .zone_at(sid, x, y)
                    .map(|z| z.cur)
                    .unwrap_or(Cur::Default);
                self.set_cursor(c);
                self.mark(sid);
                if let Some(SKind::Notifs(_)) = self.surf_kind(sid) {
                    self.st.notifs.hover = true;
                }
            }
            PointerEventKind::Leave { .. } => {
                if let Some(o) = self.st.folder.as_mut() {
                    o.away = Some(std::time::Instant::now());
                }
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
                if let Some(SKind::Notifs(_)) = self.surf_kind(sid) {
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
                self.ptr = Some((sid, x, y));
                self.press_serial = serial;
                // щелчок мимо настроек виджета закрывает их
                if self.st.menu.is_some() && self.surf_kind(sid) == Some(SKind::EditStage) {
                    self.close_menu();
                    return;
                }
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
                    if self.st.config_test.is_some() {
                        return;
                    }
                    if self.folder_press(&z.act, button) {
                        self.press = None;
                        return;
                    }
                    if button == 0x110 {
                        self.st.glide.press(&z.act, x, y);
                        self.quick_hold(&z.act, z.r, y);
                    }
                    if let Act::WDrag(id) | Act::WMenu(id) | Act::WResize(id, _) = z.act {
                        self.select_widget(id);
                    }
                    if matches!(z.act, Act::DeskBg | Act::DeskHold) && button == 0x110 && self.st.set.widgets_shown {
                        self.desk_hold();
                    }
                    if matches!(z.act, Act::DeskItem(_) | Act::DeskBg) {
                        self.desk_press(&z.act, button, x as i32, y as i32);
                    }
                    if z.act.is_drag() && button == 0x110 {
                        self.on_drag(x, y);
                    }
                    // рука — у ползунков и окон; значки стола тянутся обычным курсором
                    if z.act.is_drag() && !matches!(z.act, Act::DeskItem(_) | Act::DeskBg | Act::DockItem(_) | Act::TaskApp(_) | Act::Roll(_)) {
                        self.set_cursor(if matches!(z.act,Act::WResize(..)) {Cur::Resize} else {Cur::Grab});
                    }
                } else {
                    // клик мимо панели — по затемнению или ловцу: закрыть
                    match self.surf_kind(sid) {
                        Some(SKind::Dim) if self.st.modal == Some(Modal::Walls) => {
                            self.walls_back()
                        }
                        Some(SKind::Dim) => self.close_modal(),
                        Some(SKind::Catcher) => {
                            self.reply_fold();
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
                if let Some(p) = self.press.as_ref().filter(|p| matches!(p.act, Act::WDrag(_) | Act::WResize(..) | Act::EditNew(_))) {
                    if p.button != button { return; }
                    if sid == p.sid && p.button == 0x110 {
                        self.on_drag(x, y); // учитываем финальное положение до release
                    }
                }
                self.st.desk_hold = None;
                let p = self.press.take();
                self.mark(sid);
                // выбор тащили мышью: берётся то, над чем отпустили
                if let Some(pick) = self.st.glide.release(x) {
                    if let (Some((act, r)), true) = (pick, p.is_some_and(|p| p.sid == sid && p.button == button)) {
                        self.on_click(act, button, sid, r);
                    }
                    return;
                }
                if let Some(p) = p {
                    match p.act {
                        Act::Photo(id) if p.button == 0x110 && p.button == button && sid == p.sid => {
                            if let Some(dir) = crate::widget_music_pages::swipe_page(x-p.x,y-p.y) {
                                self.photo_step(id, if dir != 0 {1} else {-1},
                                    Instant::now(), crate::widget_photo::PhotoStep::Swipe);
                                return;
                            }
                        }
                        // уведомление смахивают вбок
                        Act::NotifClick(_) if p.moved && self.note_let_go() => return,
                        // плитка Bluetooth: дотянули — следующее устройство, нет — назад на место
                        Act::Ctl(CtlAct::Sheet(true) | CtlAct::BtKnob) if p.moved => {
                            self.bt_let_go();
                            if (x - p.x).abs().max((y - p.y).abs()) >= 8.0 || sid != p.sid {
                                return;
                            }
                        }
                        Act::WidgetMusicScroll(id) | Act::WidgetMusicPage(id, _)
                        | Act::WidgetMusicToggle(id, _) => {
                            use crate::widget_music_pages::{pointer_release, MusicRelease};
                            match pointer_release(&p.act,
                                sid == p.sid && button == 0x110 && p.button == button,
                                p.moved, x - p.x, y - p.y)
                            {
                                MusicRelease::Ignore => return,
                                MusicRelease::Page(page) => {
                                    self.widget_music_page(sid, id, page);
                                    return;
                                }
                                MusicRelease::Click => {}
                            }
                        }
                        _ => {}
                    }
                    if p.act.is_drag() {
                        // значок дока: щелчком остаётся, если его так и не потащили (дрогнула рука,
                        // док заперт)
                        let dock_dragged = self.st.dock_drag.borrow().is_some() || self.st.task_strip.drag.is_some();
                        self.on_drag_end(&p);
                        if p.moved
                            && (self.st.config_test.is_some()
                                || !matches!(p.act, Act::DockItem(_) | Act::TaskApp(_))
                                || dock_dragged)
                        {
                            return;
                        }
                    }
                    let z = self.zone_at(sid, x, y);
                    if z.map(|z| z.act == p.act).unwrap_or(false) && p.button == button {
                        self.on_click(p.act, button, sid, p.zone);
                    }
                }
            }
            PointerEventKind::Axis { vertical, horizontal, source, .. } => {
                if self.surf_kind(sid) == Some(SKind::EditStage) {
                    let d = if vertical.discrete != 0 {
                        f64::from(vertical.discrete)
                    } else if vertical.value120 != 0 {
                        f64::from(vertical.value120) / 120.0
                    } else {
                        vertical.absolute / 60.0
                    };
                    self.scene_scroll(x, y, d);
                    return;
                }
                let zone = self.zone_at(sid, x, y);
                let dot_id = match zone.as_ref().map(|z| &z.act) {
                    Some(Act::WidgetMusicScroll(id) | Act::WidgetMusicPage(id, _)
                        | Act::WidgetMusicToggle(id, _)) => Some(*id),
                    // Нижняя полоса: drag перематывает, колесо только листает.
                    Some(Act::MediaSeek) => match self.surf_kind(sid) {
                        Some(SKind::Widget(id)) if self.dot_surface(sid,id) => Some(id),
                        _ => None,
                    },
                    _ => None,
                };
                let photo_id = match zone.as_ref().map(|z| &z.act) {
                    Some(Act::Photo(id) | Act::PhotoRemove(id,_)) => Some(*id), _ => None,
                };
                // плитка Bluetooth листается с теми же порогами, что виджет фото
                let bt = matches!(zone.as_ref().map(|z| &z.act),
                    Some(Act::Ctl(CtlAct::Sheet(true) | CtlAct::BtKnob)));
                if let Some(id) = photo_id.or(dot_id).or(bt.then_some(u32::MAX)) {
                    use wayland_client::protocol::wl_pointer::AxisSource::{Wheel, WheelTilt};
                    // SCTK отдаёт цифровое колесо, high-res колесо и прокрутку
                    // тачпада по разным каналам. У непрерывного ввода свой порог.
                    let (delta, threshold, continuous) = if vertical.discrete != 0 {
                        (f64::from(vertical.discrete), 1.0, false)
                    } else if vertical.value120 != 0 {
                        (f64::from(vertical.value120), 120.0, false)
                    } else if horizontal.absolute.abs() > vertical.absolute.abs() {
                        (0.0, 24.0, true)
                    } else if matches!(source, Some(Wheel | WheelTilt)) {
                        (vertical.absolute, 12.0, false)
                    } else {
                        (vertical.absolute, 24.0, true)
                    };
                    if delta != 0.0 || horizontal.absolute != 0.0
                        || horizontal.discrete != 0 || horizontal.value120 != 0
                    {
                        if let Some(p) = self.press.as_mut().filter(|p| p.sid == sid
                            && matches!(p.act, Act::WidgetMusicToggle(..) | Act::WidgetMusicPage(..)))
                        {
                            p.moved = true;
                        }
                    }
                    if bt {
                        if let Some(dir) = self.st.widget_music_pages.axis((sid,id),delta,threshold,continuous,vertical.stop,Instant::now()) {
                            self.bt_step(dir != 0);
                        }
                    } else if photo_id.is_some() {
                        let now = Instant::now();
                        if let Some(dir) = self.st.widget_music_pages.axis((sid,id),delta,threshold,continuous,vertical.stop,now) {
                            self.photo_step(id, if dir != 0 {1} else {-1},
                                now, crate::widget_photo::PhotoStep::Scroll);
                        }
                    } else { self.widget_music_axis(sid, id, delta, threshold, continuous, vertical.stop); }
                    return;
                }
                self.st.widget_music_pages.clear_scroll(sid);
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
                if let Some(mut z) = zone {
                    // над полосой прокрутки колесо листает её список
                    if let Act::Roll(who) = z.act {
                        z.act = who.list();
                    }
                    if self.surfs.get(&sid).is_some_and(|s|s.kind==SKind::Menu) {
                    if let Some(m)=self.st.menu.as_ref().filter(|m|m.panel.is_some()) {
                        if let Some(step)=crate::wpanel::page_step(m,if d<0.0{-1}else{1}){self.widget_panel_go(step);}
                        return;
                    }
                }
                // страницы листаются на столько, на сколько крутнули; у тачпада это пиксели
                let px = if vertical.discrete != 0 || vertical.value120 != 0 {
                    d * f64::from(crate::settings::WHEEL)
                } else {
                    vertical.absolute * 1.5
                };
                let px = if px.abs() < 1.0 { px.signum() } else { px.round() } as i32;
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
                        self.settings_side_scroll(px);
                    } else if !(settings && self.settings_scroll_by(px)) {
                        self.on_wheel(z.act, d);
                    }
                }
            }
        }
    }

    pub(crate) fn on_drag(&mut self, x: f64, y: f64) {
        if self.st.config_test.is_some() {
            if let Some(p) = &mut self.press {
                if (x - p.x).abs() + (y - p.y).abs() > 3.0 {
                    p.moved = true;
                }
            }
            return;
        }
        let Some(p) = self.press.as_mut() else { return };
        let dx = x - p.x;
        let dy = y - p.y;
        let moved = match p.act {
            Act::WResize(_, edge) => crate::widget_editor::resize_moved(edge, dx, dy),
            _ => dx.abs() + dy.abs() > 3.0,
        };
        p.moved |= moved;
        if p.moved {
            self.st.desk_hold = None;
            self.st.glide.drag();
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
            Act::Roll(who) => {
                if button == 0x110 {
                    self.roll_drag(who, zone, press, (x, y));
                }
                return;
            }
            Act::Ctl(crate::ctlpanel::CtlAct::Move(k)) => {
                if p.moved {
                    self.ctl_tile_drag(k, press, x, y);
                }
                return;
            }
            Act::NotifClick(id) => {
                let moved = p.moved;
                let toast = matches!(self.surf_kind(sid), Some(SKind::Notifs(_)));
                if moved && button == 0x110 && (toast || crate::notelist::open(&self.st)) {
                    self.note_pull(id, toast, dx);
                }
                return;
            }
            // страница устройства едет за мышью; тянут вбок — считается так же
            Act::Ctl(CtlAct::Sheet(true) | CtlAct::BtKnob) => {
                if p.moved && button == 0x110 {
                    self.bt_pull(if dy.abs() >= dx.abs() { dy } else { dx });
                }
                return;
            }
            Act::Ctl(CtlAct::Slide(s)) => {
                if button == 0x110 {
                    self.quick_slide(s, frac);
                }
                return;
            }
            Act::Ctl(CtlAct::OsdPlace) => {
                if button == 0x110 {
                    let part = |v: f64, from: i32, len: i32, n: f64| ((v - f64::from(from)) * n / f64::from(len.max(1))).clamp(0.0, n - 1.0) as usize;
                    let pos = crate::notif::OSD_GRID[part(y, zone.y, zone.h, 3.0)][part(x, zone.x, zone.w, 2.0)];
                    if self.st.set.osd_pos != pos {
                        self.on_click(Act::SPick("osd_pos", pos), 0x110, sid, zone);
                        // настоящий покажется на новом месте
                        self.on_click(Act::SCycle("osd_test"), 0x110, sid, zone);
                    }
                }
                return;
            }
            // правая кнопка открывает окошко, а не ведёт ползунок
            Act::CtlVol | Act::CtlBright if button != 0x110 && self.st.popup_is("control") => return,
            // начали со значка и ещё не повели — это может быть нажатие на него
            Act::CtlVol | Act::CtlBright
                if !p.moved
                    && self.st.popup_is("control")
                    && crate::ctlpanel::on_icon(zone, press.1) =>
            {
                return;
            }
            Act::CtlVol => {
                self.ctl_volume(vfrac);
                return;
            }
            Act::CtlBright => {
                self.ctl_brightness(vfrac as f32);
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
            Act::PlugSlide(who, id) => {
                self.plug_ui_slide(&who, &id, frac);
                return;
            }
            Act::Flow(crate::flow_ui::UiAct::Level(id, part)) => {
                if button == 0x110 {
                    self.flow_level(id, part, frac);
                }
                return;
            }
            Act::SSlider(key, from, to, seg) => {
                let f = (frac * seg as f32).ceil() / seg as f32;
                self.slider_set(key, from + f * (to - from));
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
            Act::AppVol(i) => audio::set_stream(i, frac as f64),
            Act::Sound(a) => {
                self.sound_drag(&a, frac as f64, vfrac);
                return;
            }
            Act::MediaSeek => {
                // остальные карточки плеера догонят при отпускании (on_drag_end)
                if self.st.seek != Some(frac) {
                    self.st.seek = Some(frac);
                    self.mark(sid);
                }
            }
            Act::TaskApp(id) => {
                if p.moved && button == 0x110 {
                    let grab = p.x - zone.x as f64;
                    self.task_drag(sid, &id, x - grab);
                }
                return;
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
            Act::SnapSlot(_) => {
                if p.moved && button == 0x110 {
                    self.snapbar_drag(&act, zone, x, y);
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
            Act::WDrag(_) | Act::WResize(..) | Act::EditNew(_) => {
                if p.moved && button == 0x110 {
                    self.scene_drag(&act, press, x, y);
                }
                return;
            }
            Act::FolderApp(i) => {
                if p.moved && button == 0x110 {
                    self.folder_drag(i, x, y);
                }
                return;
            }
            Act::LaunchRow(id) => {
                if p.moved && button == 0x110 {
                    self.launcher_dnd_start(&id, sid);
                }
                return;
            }
            Act::EditBarDrag => {
                if p.moved && button==crate::click::LMB {
                    let out = self
                        .surfs
                        .get(&sid)
                        .map(|s| s.output.clone())
                        .unwrap_or_default();
                    let (ow, oh) = self.output_size(&out);
                    let (bw, bh) = self.surfs.get(&sid).map(|s| (s.w, s.h)).unwrap_or((0, 0));
                    let nx = ((start.0 as f64 + dx).round() as i32).clamp(0, (ow - bw).max(0));
                    let ny = ((start.1 as f64 + dy).round() as i32).clamp(0, (oh - bh).max(0));
                    let (nx,ny)=if self.surfs.get(&sid).is_some_and(|s|s.kind==SKind::Menu) {
                        crate::wpanel::panel_position((nx,ny),(bw,bh),(ow,oh-self.bar_reserve_bottom(&out)))
                    }else{(nx,ny)};
                    self.move_surface(sid, nx, ny);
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

    pub(crate) fn on_drag_end(&mut self, p: &Press) {
        if self.st.config_test.is_some() {
            return;
        }
        if matches!(p.act, Act::DeskItem(_) | Act::DeskBg) {
            self.desk_drag_end();
        }
        if let Act::Roll(_) = p.act {
            self.roll_drop();
        }
        if let Act::MDrag = p.act {
            self.mdrag = None;
        }
        if let Act::TaskApp(_) = p.act {
            self.task_drop();
        }
        if let Act::DockItem(_) = p.act {
            self.dock_drop();
        }
        if matches!(p.act, Act::CtlVol | Act::CtlBright) {
            if !p.moved
                && p.button == 0x110
                && self.st.popup_is("control")
                && crate::ctlpanel::on_icon(p.zone, p.y)
            {
                self.ctl_icon(p.act == Act::CtlBright);
            } else {
                self.ctl_released();
            }
        }
        if matches!(p.act, Act::Ctl(crate::ctlpanel::CtlAct::Move(_))) {
            self.ctl_tile_drop();
        }
        if p.act == Act::LaunchDrag {
            self.launcher_drag_end();
        }
        if matches!(p.act, Act::SModDrag(..) | Act::SModNew(_)) {
            self.bar_drop();
        }
        if matches!(p.act, Act::SnapSlot(_)) {
            self.snapbar_drop();
        }
        if matches!(
            p.act,
            Act::IslTile(_) | Act::IslSize(_) | Act::IslNew(_) | Act::IslMod(_)
        ) {
            self.island_drop();
        }
        if let (Act::MediaSeek, Some(f)) = (&p.act, self.st.seek.take()) {
            // одна перемотка на отпускание, а не процесс playerctl на каждое движение
            if self.widget_media_rejects(p.sid, &Act::MediaSeek) {
                self.mark(p.sid);
                return;
            }
            if self.st.media.length > 0.0 {
                let now = Instant::now();
                // и в списке плееров: иначе ближайшее событие вернуло бы прежнюю позицию
                self.media_patch(|m| m.seek_to(f as f64 * m.length, now));
                crate::media::seek(&self.st.media.inst, self.st.media.pos);
            }
            self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Widget(_)));
        }
        if let Act::SSlider(..) = p.act {
            // ползунок отпустили: теперь пересчитать обои (если это был их ползунок)
            self.sync_wall();
        }
        if p.moved && p.button == 0x110 && matches!(p.act, Act::WDrag(_) | Act::WResize(..) | Act::EditNew(_)) {
            self.widget_editor_drop();
        }
        if p.moved && matches!(p.act, Act::FolderApp(_)) {
            self.folder_drop();
        }
    }

    pub(crate) fn on_hover(&mut self, a: &Act) {
        match a {
            Act::PowerDo(i) => self.st.power_cur = *i,
            Act::TaskApp(_) | Act::DockItem(_) => self.task_view_watch(),
            Act::LaunchRow(id) => { if let Some(i) = self.st.launch.rows.iter().position(|r| r.item.id == *id) { self.launcher_hover(i); } }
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
        if self.st.config_test.is_some() {
            if e.keysym == Keysym::Escape
                && self
                    .kb_surf
                    .is_some_and(|id| self.surf_kind(id) == Some(SKind::Settings))
            {
                self.close_settings();
            }
            return;
        }
        if self.st.locked {
            self.lock_key(e);
            return;
        }
        let Some(sid) = self.kb_surf else { return };
        if self.st.editing && self.surf_kind(sid) == Some(SKind::EditStage) {
            // экран редактора держит клавиатуру и за открытые поверх него настройки виджета
            if self.st.menu.is_some() {
                self.menu_key(e);
            } else {
                self.widget_editor_key(e);
            }
            self.mark(sid);
            return;
        }
        match self.surf_kind(sid) {
            Some(SKind::Modal) => match self.st.modal {
                Some(Modal::Power) => self.power_key(e),
                Some(Modal::Walls) => self.walls_key(e),
                Some(Modal::Launcher) => self.launcher_key(e),
                Some(Modal::Clipboard) => self.clip_key(e),
                Some(Modal::Emoji) => self.emoji_key(e),
                None => {}
            },
            Some(SKind::Settings) => self.settings_key(e),
            Some(SKind::Popup) => self.popup_key(e),
            Some(SKind::Notifs(_)) => {
                self.reply_key(e);
            }
            Some(SKind::Menu) => self.menu_key(e),
            Some(SKind::Widget(id)) => {
                self.notes_key(id, e);
            }
            Some(SKind::Desk) => self.desk_key(e),
            Some(SKind::Shelf) => self.shelf_key(e),
            Some(SKind::Annotate) => self.annotate_key(e),
            Some(SKind::Snap) => {
                self.snap_key(e);
                return;
            }
            Some(SKind::Info) => {
                if matches!(e.keysym, Keysym::Escape | Keysym::Return) {
                    self.desk_info_close();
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
