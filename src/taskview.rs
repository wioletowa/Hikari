// Предпросмотр окон панели задач и дока, как в Windows: курсор на программе — у её кнопки карточки всех
// её окон с живыми снимками. Щелчок по карточке открывает окно, крестик и СКМ закрывают, ПКМ — меню
// окна. Снимает окна компоновщик (wincap.rs, umbriel): и закрытые другими, и ушедшие за край. Где
// снять нельзя (niri, свёрнутое без прежнего снимка) — значок программы. Снимки живут, пока окошко
// открыто; у свёрнутых остаётся последний.

use crate::app::{App, SKind, State};
use crate::dock::Item;
use crate::font::PX;
use crate::gfx::{BoxStyle, Img, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// снимок в карточке
const SHOT: (i32, i32) = (224, 140);
/// самый крупный: под него снимают
#[cfg(feature = "umbriel")]
const MOST: (i32, i32) = (320, 200);
const PAD: i32 = 8;
const HEAD: i32 = 32;
const SHADOW: i32 = 6;
/// сколько держать курсор на кнопке и сколько ждать, когда ушёл
const OPEN: Duration = Duration::from_millis(350);
const AWAY: Duration = Duration::from_millis(300);
/// как часто смотреть, где курсор, и как часто переснимать
const TICK: Duration = Duration::from_millis(100);
const FRESH: Duration = Duration::from_millis(1000);

/// кнопка программы: монитор, id и середина на мониторе
#[derive(Clone)]
struct Spot {
    out: String,
    id: String,
    ax: i32,
    /// значок дока: его середина по высоте и панель дока на мониторе; None — панель задач
    dock: Option<(i32, R)>,
}

impl Spot {
    /// та же кнопка; значок дока под курсором растёт и ездит — на месте он или нет, не важно
    fn same(&self, o: &Spot) -> bool {
        self.out == o.out && self.id == o.id && self.dock.is_some() == o.dock.is_some() && (self.dock.is_some() || self.ax == o.ax)
    }
}

/// где стоит окошко и к чему прибито
struct Place {
    size: (i32, i32),
    anchor: Anchor,
    /// сверху, справа, снизу, слева
    margin: (i32, i32, i32, i32),
}

/// от дока до карточек
const GAP: i32 = 8;

/// левый верх окошка size у дока p (на мониторе screen) со стороны side; (ax, ay) — середина значка,
/// rise — на сколько он вырастает за док под курсором
fn beside(side: &str, p: R, (ax, ay): (i32, i32), rise: i32, size: (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let (w, h) = (size.0 - SHADOW, size.1 - SHADOW);
    let along = |mid: i32, len: i32, all: i32| (mid - len / 2).clamp(6, (all - len - 6).max(6));
    let off = GAP + rise;
    match side {
        "top" => (along(ax, w, screen.0), p.bottom() + off),
        "left" => (p.right() + off, along(ay, h, screen.1)),
        "right" => (p.x - off - w, along(ay, h, screen.1)),
        _ => (along(ax, w, screen.0), p.y - off - h),
    }
}

#[derive(Default)]
pub struct View {
    open: Option<Spot>,
    /// на какой кнопке курсор и с каких пор
    over: Option<(Spot, Instant)>,
    /// по этой кнопке щёлкнули: пока курсор на ней, сам предпросмотр не всплывает
    muted: Option<String>,
    away: Option<Instant>,
    ticking: bool,
    shots: HashMap<u64, Img>,
    /// нить снимков ещё работает
    busy: bool,
    shot_at: Option<Instant>,
}

impl View {
    /// окошко открыто у этой кнопки
    pub fn on(&self, out: &str, id: &str) -> bool {
        self.open.as_ref().is_some_and(|s| s.out == out && s.id == id)
    }

    /// карточки открыты у дока: он не прячется и подписей не пишет
    pub fn at_dock(&self) -> bool {
        self.open.as_ref().is_some_and(|s| s.dock.is_some())
    }
}

/// размер снимка по настройке и карточки с ним
fn shot_of(st: &State) -> (i32, i32) {
    match st.set.taskbar_preview_size.as_str() {
        "small" => (160, 100),
        "large" => (320, 200),
        _ => SHOT,
    }
}
fn card_of(shot: (i32, i32)) -> (i32, i32) {
    (shot.0 + 2 * PAD, HEAD + shot.1 + PAD)
}

/// столбцов и рядов: n карточек в месте room
fn grid(n: usize, room: (i32, i32), card: (i32, i32)) -> (i32, i32) {
    let cols = ((room.0 - 2 * PAD - SHADOW) / card.0).clamp(1, n.max(1) as i32);
    let most = ((room.1 - 2 * PAD - SHADOW) / card.1).max(1);
    (cols, ((n as i32 + cols - 1) / cols).clamp(1, most))
}

fn size((cols, rows): (i32, i32), card: (i32, i32)) -> (i32, i32) {
    (cols * card.0 + 2 * PAD + SHADOW, rows * card.1 + 2 * PAD + SHADOW)
}

/// куда ляжет картинка w×h в рамке r: целиком и не крупнее себя
fn fit(img: &Img, r: R) -> R {
    let k = (r.w as f32 / img.w as f32).min(r.h as f32 / img.h as f32).min(1.0);
    let (w, h) = (((img.w as f32 * k) as i32).max(1), ((img.h as f32 * k) as i32).max(1));
    R::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h)
}

/// программа этой кнопки
fn item(st: &State, s: &Spot) -> Option<Item> {
    if s.dock.is_some() {
        return st.dock_items.iter().find(|i| i.id == s.id).cloned();
    }
    crate::taskbar::items(st, &s.out).into_iter().find(|i| i.id == s.id)
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let Some(at) = &st.task_view.open else { return };
    let Some(it) = item(st, at) else { return };
    cards(ui, st, &it, w, h);
}

fn cards(ui: &mut Ui, st: &State, it: &Item, w: i32, h: i32) {
    let t = ui.t;
    let fr = R::new(0, 0, w - SHADOW, h - SHADOW);
    ui.cv.pxbox(fr, &BoxStyle::new(t.glass_bg(), CLEAR).shadow(4).radius(26));
    ui.zone(fr, Act::Block, Cur::Default);
    let shot = shot_of(st);
    let card = card_of(shot);
    let cols = ((fr.w - 2 * PAD) / card.0).max(1);
    for (i, win) in it.wins.iter().enumerate() {
        let c = R::new(PAD + i as i32 % cols * card.0, PAD + i as i32 / cols * card.1, card.0, card.1);
        if c.bottom() > fr.bottom() {
            break;
        }
        let hot = ui.hover(c);
        if hot || win.focused {
            crate::ctlpanel::blob(ui, c, 18, if hot { t.surface_hi.alpha(1.0) } else { t.surface.alpha(1.0) });
        }
        ui.zone(c, Act::TaskWin(win.id), Cur::Pointer);
        ui.app_icon(&it.icon, c.x + 10, c.y + 8, 18, 1.0);
        let title = if win.title.is_empty() { &it.name } else { &win.title };
        let ink = if hot || win.focused { t.text_hi } else { t.text };
        let room = c.w - 38 - if hot { 34 } else { 10 };
        let title = ui.f.elide(PX, title, room);
        // заголовок окна — как есть, без перевода
        ui.cv.text_in(ui.f, PX, R::new(c.x + 34, c.y, room + 2, HEAD + 2), &title, ink);
        if hot {
            let x = R::new(c.right() - 30, c.y + 5, 24, 24);
            if ui.hover(x) {
                crate::ctlpanel::blob(ui, x, 12, t.alert);
            }
            let ink = if ui.hover(x) { crate::theme::WHITE } else { t.text };
            crate::ctlpanel::icon_mid(ui, x, "close", 16, ink);
            ui.zone(x, Act::TaskWinClose(win.id), Cur::Pointer);
        }
        let r = R::new(c.x + PAD, c.y + HEAD, shot.0, shot.1);
        match st.task_view.shots.get(&win.id) {
            Some(img) => {
                let p = fit(img, r);
                let k = if st.wm.is_min(win) { 0.6 } else { 1.0 };
                crate::barpop::picture(ui, p, 12, |ui| {
                    ui.cv.image_quick(img, p.x as f32, p.y as f32, p.w as f32, p.h as f32, k);
                });
            }
            None => {
                crate::ctlpanel::blob(ui, r, 12, t.dim);
                ui.app_icon(&it.icon, r.x + (r.w - 48) / 2, r.y + (r.h - 48) / 2, 48, 1.0);
            }
        }
    }
}

/// снимок окна, сжатый под карточку; полтора — запас под HiDPI
#[cfg(feature = "umbriel")]
fn shot(raw: &str) -> Option<Img> {
    let full = crate::wincap::window(raw, false)?;
    let (w, h) = full.dimensions();
    let k = (MOST.0 as f32 * 1.5 / w as f32).min(MOST.1 as f32 * 1.5 / h as f32).min(1.0);
    let small = image::imageops::thumbnail(&full, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
    let px = small
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0.map(u32::from);
            a << 24 | (r * a / 255) << 16 | (g * a / 255) << 8 | b * a / 255
        })
        .collect();
    Some(Img { w: small.width() as i32, h: small.height() as i32, px })
}

impl App {
    /// программа под курсором на панели задач или в доке
    fn task_spot(&self) -> Option<Spot> {
        let (sid, x, y) = self.ptr?;
        let s = self.surfs.get(&sid).filter(|s| matches!(s.kind, SKind::Bar | SKind::Dock) && !s.closing)?;
        let z = self.zone_at(sid, x, y)?;
        if let Act::DockItem(i) = z.act {
            let id = self.st.dock_items.get(i)?.id.clone();
            let (out, ox, oy, p) = self.dock_origin(sid);
            let mid = oy + z.r.y + z.r.h / 2;
            return Some(Spot { out, id, ax: ox + z.r.x + z.r.w / 2, dock: Some((mid, R::new(ox + p.x, oy + p.y, p.w, p.h))) });
        }
        let Act::TaskApp(id) = z.act else { return None };
        Some(Spot { out: s.output.clone(), id, ax: s.margin.0 + z.r.x + z.r.w / 2, dock: None })
    }

    /// курсор пришёл на кнопку программы: дальше за ним следит таймер
    pub fn task_view_watch(&mut self) {
        if std::mem::replace(&mut self.st.task_view.ticking, true) {
            return;
        }
        let ok = self.handle.insert_source(calloop::timer::Timer::immediate(), |_, _, app: &mut App| {
            if app.task_view_tick() {
                calloop::timer::TimeoutAction::ToDuration(TICK)
            } else {
                app.st.task_view.ticking = false;
                calloop::timer::TimeoutAction::Drop
            }
        });
        self.st.task_view.ticking = ok.is_ok();
    }

    /// false — следить больше не за чем
    fn task_view_tick(&mut self) -> bool {
        // меню, окошко бара или лаунчер открыты: предпросмотр не мешает
        if self.st.menu.is_some() || self.st.popup.is_some() || self.st.modal.is_some() || self.st.locked || self.st.task_strip.drag.is_some() || self.st.dock_drag.borrow().is_some() {
            self.task_view_close();
            return false;
        }
        let spot = self.task_spot();
        let on_view = self.ptr.is_some_and(|p| self.surf_kind(p.0) == Some(SKind::TaskView));
        // выключен в настройках — только щелчком по группе
        let dock = spot.as_ref().is_some_and(|s| s.dock.is_some());
        let hover = if dock { self.st.set.dock_preview } else { self.st.set.taskbar_preview };
        let v = &mut self.st.task_view;
        if v.muted.as_ref().is_some_and(|m| spot.as_ref().is_none_or(|s| s.id != *m)) {
            v.muted = None;
        }
        match spot {
            Some(s) if v.muted.is_none() && (hover || v.open.is_some()) => {
                v.away = None;
                if v.over.as_ref().is_none_or(|o| !o.0.same(&s)) {
                    v.over = Some((s.clone(), Instant::now()));
                }
                let ripe = v.open.is_some() || v.over.as_ref().is_some_and(|o| o.1.elapsed() >= OPEN);
                if ripe && !v.open.as_ref().is_some_and(|o| o.same(&s)) {
                    self.task_view_open(s);
                }
            }
            _ if on_view => v.away = None,
            _ => {
                v.over = None;
                if v.away.get_or_insert_with(Instant::now).elapsed() >= AWAY {
                    self.task_view_close();
                }
            }
        }
        self.task_view_sync();
        let v = &self.st.task_view;
        v.open.is_some() || v.over.is_some() || v.muted.is_some()
    }

    /// щелчок по группе: показать сразу
    pub fn task_view_show(&mut self, out: &str, id: &str, ax: i32) {
        self.close_all();
        self.st.task_view.muted = None;
        self.task_view_open(Spot { out: out.into(), id: id.into(), ax, dock: None });
        self.task_view_watch();
    }

    /// щелчок по кнопке сделал своё: убрать и не всплывать, пока курсор на ней
    pub fn task_view_mute(&mut self, id: &str) {
        self.task_view_close();
        self.st.task_view.muted = Some(id.into());
        self.task_view_watch();
    }

    fn task_view_open(&mut self, s: Spot) {
        let n = self.task_view_wins(&s).len();
        if n == 0 {
            // не запущена — показывать нечего
            self.task_view_close();
            return;
        }
        let p = self.task_view_place(&s, n);
        self.st.task_view.open = Some(s.clone());
        self.st.task_view.shot_at = None;
        // к соседней программе окошко переезжает, а на другом мониторе открывается заново
        let old = self.find(&SKind::TaskView).into_iter().find(|i| self.surfs.get(i).is_some_and(|s| !s.closing));
        match old.filter(|i| self.surfs[i].output == s.out) {
            Some(_) => self.task_view_fit(),
            None => {
                self.close_kind(&SKind::TaskView);
                let id = self.mk(
                    SKind::TaskView, &s.out, Layer::Overlay, "hikari-popup", p.anchor,
                    p.size, p.margin, -1, KeyboardInteractivity::None,
                );
                if let Some(s) = self.surfs.get_mut(&id) {
                    s.anchor_side = format!("{:?} {:?}", p.margin, p.size);
                }
            }
        }
        self.dirty(&SKind::Bar);
        self.dirty(&SKind::Dock);
    }

    fn task_view_wins(&self, s: &Spot) -> Vec<crate::wm::Win> {
        item(&self.st, s).map(|i| i.wins).unwrap_or_default()
    }

    /// над панелью задач или рядом с доком, середина — у кнопки
    fn task_view_place(&self, s: &Spot, n: usize) -> Place {
        let (ow, oh) = self.output_size(&s.out);
        if let Some((ay, p)) = s.dock {
            let set = &self.st.set;
            let rise = if set.dock_anim == "magnify" { (set.dock_magnify_size - set.dock_size).max(0) } else { 0 };
            let off = GAP + rise + 6;
            let room = match set.dock_side.as_str() {
                "top" => (ow - 12, oh - p.bottom() - off),
                "left" => (ow - p.right() - off, oh - 12),
                "right" => (p.x - off, oh - 12),
                _ => (ow - 12, p.y - off),
            };
            let card = card_of(shot_of(&self.st));
            let size = size(grid(n, room, card), card);
            let (x, y) = beside(&set.dock_side, p, (s.ax, ay), rise, size, (ow, oh));
            return Place { size, anchor: Anchor::TOP | Anchor::LEFT, margin: (y, 0, 0, x) };
        }
        let bar = self.bar_reserve_bottom(&s.out);
        let card = card_of(shot_of(&self.st));
        let size = size(grid(n, (ow - 12, oh - bar - 12), card), card);
        let w = size.0 - SHADOW;
        let x = (s.ax - w / 2).clamp(6, (ow - w - 6).max(6));
        Place { size, anchor: Anchor::BOTTOM | Anchor::LEFT, margin: (0, 0, bar, x) }
    }

    /// окон стало больше или меньше, другая программа: поверхность — под них
    fn task_view_fit(&mut self) {
        let Some(s) = self.st.task_view.open.clone() else { return };
        let p = self.task_view_place(&s, self.task_view_wins(&s).len());
        let key = format!("{:?} {:?}", p.margin, p.size);
        for id in self.find(&SKind::TaskView) {
            let Some(s) = self.surfs.get_mut(&id).filter(|s| !s.closing) else { continue };
            s.dirty = true;
            if s.anchor_side != key {
                s.anchor_side = key.clone();
                s.zones.clear();
                s.layer.set_anchor(p.anchor);
                s.layer.set_size(p.size.0 as u32, p.size.1 as u32);
                s.layer.set_margin(p.margin.0, p.margin.1, p.margin.2, p.margin.3);
                s.layer.commit();
            }
        }
    }

    /// открытое окошко: окна могли закрыться, снимки — устареть
    fn task_view_sync(&mut self) {
        let Some(s) = self.st.task_view.open.clone() else { return };
        let wins = self.task_view_wins(&s);
        let host = if s.dock.is_some() { crate::dock::enabled(&self.st.set) } else { crate::taskbar::on(&self.st.set) };
        if wins.is_empty() || !host {
            self.task_view_close();
            return;
        }
        self.task_view_fit();
        let v = &mut self.st.task_view;
        if v.busy || v.shot_at.is_some_and(|t| t.elapsed() < FRESH) {
            return;
        }
        v.shot_at = Some(Instant::now());
        #[cfg(feature = "umbriel")]
        {
            v.busy = true;
            let ids: Vec<(u64, String)> =
                wins.iter().filter_map(|w| Some((w.id, crate::wm::backend::raw_id(w.id)?))).collect();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                for (id, raw) in ids {
                    if let Some(img) = shot(&raw) {
                        let _ = tx.send(crate::app::Msg::TaskShot(Some((id, img))));
                    }
                }
                let _ = tx.send(crate::app::Msg::TaskShot(None));
            });
        }
    }

    /// снимок готов; None — все сняты
    pub fn task_view_shot(&mut self, shot: Option<(u64, Img)>) {
        let Some((id, img)) = shot else {
            self.st.task_view.busy = false;
            return;
        };
        self.st.task_view.shots.insert(id, img);
        self.task_view_trim();
        self.dirty(&SKind::TaskView);
    }

    /// окошко закрыто — в памяти только последние снимки свёрнутых; закрытых окон — никаких
    fn task_view_trim(&mut self) {
        let (wm, v) = (&self.st.wm, &mut self.st.task_view);
        let open = v.open.is_some();
        v.shots.retain(|id, _| wm.win(*id).is_some_and(|w| open || wm.is_min(w)));
    }

    pub fn task_view_close(&mut self) {
        let v = &mut self.st.task_view;
        (v.over, v.away) = (None, None);
        if v.open.is_none() {
            return;
        }
        self.close_kind(&SKind::TaskView);
        self.st.task_view.open = None;
        self.task_view_trim();
        self.dirty(&SKind::Bar);
        self.dirty(&SKind::Dock);
    }

    /// щелчок по карточке окна
    pub fn task_win_click(&mut self, id: u64, button: u32, out: &str, at: (i32, i32)) {
        match button {
            crate::click::MMB => self.st.wm.close_window(id),
            crate::click::RMB => {
                self.task_view_close();
                self.open_window_menu(id, out, at.0, at.1);
            }
            _ => {
                self.task_view_close();
                match self.st.wm.win(id).map(|w| self.st.wm.is_min(w)) {
                    Some(true) => self.st.wm.restore(id),
                    Some(false) => self.st.wm.focus(id),
                    None => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CARD: (i32, i32) = (SHOT.0 + 2 * PAD, HEAD + SHOT.1 + PAD);
    use crate::wm::{Win, Wm};
    use crate::{font::Fonts, gfx::Canvas, icons::Icons};

    #[test]
    fn taskview_cards_fit_the_screen() {
        assert_eq!(grid(2, (1900, 1000), CARD), (2, 1));
        assert_eq!(grid(9, (1900, 1000), CARD), (7, 2));
        for (n, room) in [(1, (300, 240)), (30, (1270, 700)), (3, (640, 440))] {
            let (w, h) = size(grid(n, room, CARD), CARD);
            assert!(w <= room.0 && h <= room.1, "{n} {w}×{h}");
        }
    }

    #[test]
    fn taskview_stands_beside_the_dock_on_every_side() {
        let screen = (1280, 720);
        for (side, p) in [
            ("bottom", R::new(400, 660, 480, 54)), ("top", R::new(400, 6, 480, 54)),
            ("left", R::new(6, 120, 54, 480)), ("right", R::new(1220, 120, 54, 480)),
        ] {
            for n in [1, 3, 9] {
                let room = if matches!(side, "left" | "right") { (1190, 708) } else { (1268, 630) };
                let s = size(grid(n, room, CARD), CARD);
                // первый, средний и последний значок
                for k in [0, p.w.max(p.h) / 2, p.w.max(p.h)] {
                    let at = if p.w > p.h { (p.x + k, p.cy()) } else { (p.x + p.w / 2, p.y + k) };
                    let (x, y) = beside(side, p, at, 16, s, screen);
                    let r = R::new(x, y, s.0 - SHADOW, s.1 - SHADOW);
                    assert!(r.x >= 0 && r.y >= 0 && r.right() <= screen.0 && r.bottom() <= screen.1, "{side} {n} {r:?}");
                    assert!(r.bottom() <= p.y || r.y >= p.bottom() || r.right() <= p.x || r.x >= p.right(), "{side} {r:?}");
                }
            }
        }
    }

    #[test]
    fn taskview_look() {
        for light in [false, true] {
            let mut st = State::new(crate::config::Settings::default(), Wm::default());
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            let win = |id: u64, title: &str| Win { id, app_id: "firefox".into(), title: title.into(), focused: id == 1, ..Default::default() };
            let it = Item {
                id: "firefox".into(), name: "Firefox".into(), icon: "firefox".into(), exec: String::new(), terminal: false, pinned: true,
                wins: vec![win(1, "Почта: очень длинный заголовок окна, который не влезет"), win(2, "Высокое окно"), win(3, "")],
            };
            let pic = |w: i32, h: i32| Img { w, h, px: (0..w * h).map(|i| 0xff20_4060 + (i % w * 255 / w) as u32).collect() };
            st.task_view.shots = HashMap::from([(1, pic(448, 260)), (2, pic(120, 280))]);
            let (w, h) = size(grid(3, (1900, 1000), CARD), CARD);
            let mut buf = vec![0u32; (w * h) as usize];
            let (mut f, mut ic) = (Fonts::new(), Icons::new(&std::env::var("HIKARI_TEST_ICONS").unwrap_or("hicolor".into())));
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                // курсор на крестике второй карточки
                ptr: Some((f64::from(PAD + 2 * CARD.0 - 18), f64::from(PAD + 17))),
                down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            cards(&mut ui, &st, &it, w, h);
            assert_eq!(ui.zones.iter().filter(|z| matches!(z.act, Act::TaskWin(_))).count(), 3);
            // крестик — поверх своей карточки и только под курсором
            assert_eq!(ui.zones.iter().filter(|z| matches!(z.act, Act::TaskWinClose(_))).count(), 1);
            assert!(ui.zones.iter().any(|z| z.act == Act::TaskWinClose(2)));
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = buf[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                img.save(format!("{dir}/taskview-{light}.png")).unwrap();
            }
        }
    }
}
