// Bluetooth в панели управления (ctlpanel.rs). Плитка показывает одно устройство: колесо или взмах
// мышью листают подключённые, кружок подключает и отключает. Нажатие мимо кружка открывает поверх панели
// окошко «Подключить»: переключатель, подключённые карточками, остальные строками.

use crate::app::{App, SKind, State};
use crate::ctlpanel::{blob, icon_mid, pal, CtlAct};
use crate::font::{px, PX};
use crate::gfx::{C, R};
use crate::net::BtDev;
use crate::quick::{Frame, Roll, FOOT, SWITCH, TITLE};
use crate::ui::{Act, Cur, Ui};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

const ROW: i32 = 68;
const MORE: i32 = 116;
const GAP: i32 = 10;

#[derive(Default)]
pub struct Bt {
    /// путь устройства, до которого долистали; пусто — первое
    sel: String,
    /// соседняя страница: та, что уходит (или та, до которой не дотянули)
    other: String,
    /// когда страницу отпустили и насколько она была сдвинута (в долях плитки, вниз — плюс)
    turned: Option<(Instant, f32)>,
    /// тянут мышью: сдвиг сейчас
    pull: f32,
    page_h: Cell<i32>,
    /// окошко: открыто ли и с какого момента
    sheet: Option<(bool, Instant)>,
    pub(crate) roll: Roll,
    /// что раскрыто, что закрывается и с какого момента
    fold: RefCell<(String, String, Option<Instant>)>,
}

/// чаще колесо не листает: быстрый прокрут проскакивал плашки, не давая их увидеть
const PAUSE: Duration = Duration::from_millis(200);

impl Bt {
    /// прошлая плашка уже показана — можно листать дальше
    fn ready(&self) -> bool {
        self.turned.is_none_or(|(at, _)| at.elapsed() >= PAUSE)
    }
}

/// знакомые устройства, подключённые первыми
fn list(st: &State) -> Vec<&BtDev> {
    let mut v: Vec<&BtDev> = st.bt.devices.iter().filter(|d| d.paired || d.connected).collect();
    v.sort_by_key(|d| !d.connected);
    v
}

/// что листается на плитке: только подключённые
fn pages(st: &State) -> Vec<&BtDev> {
    st.bt.devices.iter().filter(|d| d.connected).collect()
}

/// устройство на плитке; Bluetooth выключен — никакого. То, что только что отключили кружком,
/// остаётся, пока не перелистнут: чтобы тем же кружком вернуть
pub fn current(st: &State) -> Option<&BtDev> {
    if !st.bt.powered {
        return None;
    }
    let sel = st.bt.devices.iter().find(|d| d.path == st.ctl_bt.sel);
    sel.or_else(|| pages(st).first().copied())
}

/// соседнее подключённое, по кругу; листать некуда — None
fn beside(st: &State, next: bool) -> Option<String> {
    let v = pages(st);
    let now = current(st)?;
    let n = v.len();
    let to = match v.iter().position(|d| d.path == now.path) {
        Some(_) if n < 2 => return None,
        Some(i) => v[(i + if next { 1 } else { n - 1 }) % n],
        None if next => v.first()?,
        None => v.last()?,
    };
    Some(to.path.clone())
}

pub fn note(st: &State, d: &BtDev) -> String {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    match (st.bt.busy == d.path, d.connected, d.battery) {
        (true, true, _) => tr("отключается…"),
        (true, false, _) => tr("подключается…"),
        (_, true, Some(b)) => crate::tf!("заряд: {} %", "battery: {} %", b),
        (_, true, None) => tr("подключено"),
        _ => tr("не подключено"),
    }
}

/// доля пути от t и дальше за secs секунд, с торможением в конце
pub(crate) fn ease(t: Instant, secs: f32) -> f32 {
    let k = (t.elapsed().as_secs_f32() / secs).min(1.0);
    1.0 - (1.0 - k).powi(3)
}

/// с какого момента на плитке это устройство (от него бежит длинное имя)
pub fn since(st: &State) -> Option<Instant> {
    st.ctl_bt.turned.map(|t| t.0)
}

const SETTLE: f32 = 0.32;

/// сдвиг страниц сейчас и сосед, который виден рядом
fn shift(st: &State) -> (f32, Option<&BtDev>) {
    let b = &st.ctl_bt;
    let find = |p: &str| st.bt.devices.iter().find(|d| d.path == p);
    if b.pull != 0.0 {
        let to = beside(st, b.pull < 0.0);
        // листать некуда — страница поддаётся туго
        let s = if to.is_some() { b.pull } else { b.pull * TIGHT };
        return (s, to.as_deref().and_then(find));
    }
    match b.turned.filter(|_| st.animations()) {
        Some((at, from)) => (from * (1.0 - ease(at, SETTLE)), find(&b.other)),
        None => (0.0, None),
    }
}
const TIGHT: f32 = 0.2;

/// страницы на плитке высотой h: устройство и сдвиг в пикселях
pub fn strip<'a>(ui: &mut Ui, st: &'a State, h: i32) -> Vec<(&'a BtDev, i32)> {
    st.ctl_bt.page_h.set(h);
    let Some(now) = current(st) else { return vec![] };
    let (s, other) = shift(st);
    ui.anim |= s != 0.0 && st.ctl_bt.pull == 0.0;
    let y = |s: f32| (s * h as f32).round() as i32;
    let mut v = vec![(now, y(s))];
    if let Some(d) = other.filter(|_| y(s) != 0) {
        v.push((d, y(s) + if s > 0.0 { -h } else { h }));
    }
    v
}

/// точки страниц у правого края; светлая, пока листают, тянется от одной к другой
pub fn dots(ui: &mut Ui, st: &State, r: R) {
    const STEP: f32 = 10.0;
    let v = pages(st);
    // больше точек не прочитать, а листать можно дальше
    let n = v.len().min(6);
    if n < 2 {
        return;
    }
    let t = ui.t;
    let x = r.right() - 15;
    let top = r.cy() as f32 - ((n - 1) as f32 * STEP + 5.0) / 2.0;
    let y = |i: f32| (top + i * STEP).round() as i32;
    for i in 0..n {
        blob(ui, R::new(x, y(i as f32), 5, 5), 2, t.text_faint);
    }
    let at = |d: &BtDev| v.iter().position(|x| x.path == d.path).map(|i| i.min(n - 1) as f32);
    let Some(a) = current(st).and_then(at) else { return };
    let (s, other) = shift(st);
    let b = other.and_then(at).unwrap_or(a);
    let q = s.abs().min(1.0);
    let (p1, p2) = (a + (b - a) * (2.0 * q).min(1.0), a + (b - a) * (2.0 * q - 1.0).max(0.0));
    let (y1, y2) = (y(p1.min(p2)), y(p1.max(p2)));
    blob(ui, R::new(x, y1, 5, y2 - y1 + 5), 2, t.text_hi);
}

/// насколько раскрыта карточка устройства
fn fold(st: &State, path: &str) -> f32 {
    let mut f = st.ctl_bt.fold.borrow_mut();
    if f.0 != st.bt_open {
        f.1 = std::mem::replace(&mut f.0, st.bt_open.clone());
        f.2 = Some(Instant::now());
    }
    let k = f.2.filter(|_| st.animations()).map_or(1.0, |at| ease(at, FOLD));
    match path {
        "" => 0.0,
        p if p == f.0 => k,
        p if p == f.1 => 1.0 - k,
        _ => 0.0,
    }
}
const FOLD: f32 = 0.28;

/// лишняя высота раскрытой карточки
fn more_h(st: &State, d: &BtDev) -> i32 {
    (MORE as f32 * fold(st, &d.path)).round() as i32
}

pub fn is_open(st: &State) -> bool {
    st.ctl_bt.sheet.is_some_and(|s| s.0)
}

/// список внутри окошка: карточки и строки
pub(crate) fn list_h(st: &State) -> i32 {
    if !st.bt.powered {
        return 0;
    }
    let v = list(st);
    if v.is_empty() {
        return ROW;
    }
    v.iter()
        .map(|d| if d.connected { ROW + GAP + more_h(st, d) } else { ROW })
        .sum()
}

/// сколько места окошку хочется
pub fn height(st: &State) -> i32 {
    TITLE + SWITCH + GAP + list_h(st) + FOOT
}

pub fn draw(ui: &mut Ui, st: &State, panel: R) {
    let Some((open, at)) = st.ctl_bt.sheet else { return };
    // раскрытие карточки: и в первом кадре, пока высота ещё прежняя
    fold(st, "");
    let turning = st.ctl_bt.fold.borrow().2.is_some_and(|at| at.elapsed().as_secs_f32() < FOLD);
    ui.anim |= turning && st.animations();
    let t = ui.t;
    let p = pal(ui);
    // не вышло подключиться — причина на месте заголовка
    let (title, ink) = if st.bt.msg.is_empty() {
        ("подключить", t.text_hi)
    } else {
        (st.bt.msg.as_str(), t.alert)
    };
    let frame = Frame {
        title,
        ink,
        height: height(st),
        open,
        at,
        close: Act::Ctl(CtlAct::Sheet(false)),
        foot: Some(("настройки Bluetooth", Act::BtManager)),
    };
    crate::quick::frame(ui, st, panel, frame, |ui, b, late| {
        let card = if t.light { p.knob } else { t.surface_hi.alpha(1.0) };
        let sw = R::new(b.x, b.y, b.w, SWITCH);
        let on = st.bt.powered;
        crate::quick::switch_row(ui, sw, "Bluetooth", on, Act::BtPower(!on));
        if on {
            let top = sw.bottom() + GAP;
            let area = R::new(b.x, top, b.w, b.bottom() - top);
            crate::quick::rolled(ui, st, &st.ctl_bt.roll, area, list_h(st), late, |ui, r| devices(ui, st, r, card));
        }
    });
}

pub(crate) fn devices(ui: &mut Ui, st: &State, r: R, card: C) {
    let t = ui.t;
    let v = list(st);
    if v.is_empty() {
        ui.text_center(PX, R::new(r.x, r.y, r.w, ROW), "нет устройств", t.text_dim);
        return;
    }
    let mut y = r.y;
    for d in v {
        let more = if d.connected { more_h(st, d) } else { 0 };
        let part = more as f32 / MORE as f32;
        let row = R::new(r.x, y, r.w, ROW);
        if d.connected {
            blob(ui, R::new(r.x, y, r.w, ROW + more), 22, card);
        }
        let knob = R::new(row.x + 16, row.cy() - 20, 40, 40);
        let (kc, ki) = if d.connected {
            (t.red, t.on_accent)
        } else {
            (t.dim, t.text_hi)
        };
        blob(ui, knob, 20, kc);
        icon_mid(ui, knob, crate::net::bt_icon(&d.icon, &d.name), 22, ki);
        let x = knob.right() + 14;
        let w = row.right() - x - if d.connected { 50 } else { 14 };
        let hov = ui.hover(row);
        // имя устройства — как есть, без перевода
        ui.cv.text_in(
            ui.f,
            px(17),
            R::new(x, row.cy() - 22, w, 24),
            &d.name,
            if hov { t.text_hi } else { t.text },
        );
        let sub = match d.battery {
            Some(b) if d.connected && st.bt.busy != d.path => {
                crate::tf!("активно • заряд: {} %", "active • battery: {} %", b)
            }
            _ => note(st, d),
        };
        ui.cv
            .text_in(ui.f, px(14), R::new(x, row.cy() + 2, w, 18), &sub, t.text_dim);
        if d.connected {
            let c = R::new(row.right() - 46, row.y, 34, ROW);
            icon_mid(ui, c, if part > 0.5 { "up" } else { "down" }, 22, t.text_hi);
            ui.zone(row, Act::BtOpen(d.path.clone()), Cur::Pointer);
        } else {
            ui.zone(row, Act::BtDev(d.path.clone()), Cur::Pointer);
        }
        y += ROW;
        if more > 0 {
            let inner = R::new(r.x, y, r.w, more);
            let bare = (more < MORE).then(|| ui.cv.snap(inner));
            ui.cv.push_clip(inner);
            ui.cv.fill(R::new(r.x + 16, y, r.w - 32, 1), t.dim);
            let cw = (r.w - 32) / 3;
            for (i, (icon, name, on, act)) in [
                ("close", "отключить", false, Act::BtDev(d.path.clone())),
                ("check", "авто", d.trusted, Act::BtTrust(d.path.clone())),
                ("trash", "забыть", false, Act::BtForget(d.path.clone())),
            ]
            .into_iter()
            .enumerate()
            {
                let cell = R::new(r.x + 16 + i as i32 * cw, y + 1, cw, MORE - 1);
                let k = R::new(cell.x + (cw - 56) / 2, y + 18, 56, 56);
                let hov = ui.hover(cell);
                let c = if on { t.red } else { t.dim };
                blob(ui, k, 28, if hov { c.lerp(t.text_dim, 0.3) } else { c });
                icon_mid(ui, k, icon, 24, if on { t.on_accent } else { t.text_hi });
                ui.text_center(px(13), R::new(cell.x, k.bottom() + 8, cw, 18), name, t.text);
                if more == MORE {
                    ui.zone(cell, act, Cur::Pointer);
                }
            }
            ui.cv.pop_clip();
            if let Some(s) = bare {
                ui.cv.unsnap(&s, part);
            }
            y += more;
        }
        if d.connected {
            y += GAP;
        }
    }
}

impl App {
    /// колесо над плиткой: соседнее устройство, по кругу
    pub(crate) fn bt_step(&mut self, next: bool) {
        if !self.st.ctl_bt.ready() {
            return;
        }
        self.st.ctl_bt.pull = 0.0;
        self.bt_turn(next, if next { 1.0 } else { -1.0 });
    }

    fn bt_turn(&mut self, next: bool, from: f32) {
        let Some(sel) = beside(&self.st, next) else { return };
        let old = current(&self.st).map_or(String::new(), |d| d.path.clone());
        let b = &mut self.st.ctl_bt;
        (b.other, b.sel) = (old, sel);
        b.turned = Some((Instant::now(), from));
        self.dirty(&SKind::Popup);
    }

    /// страницу тянут мышью на d пикселей
    pub(crate) fn bt_pull(&mut self, d: f64) {
        if current(&self.st).is_none() {
            return;
        }
        let h = self.st.ctl_bt.page_h.get().max(1) as f64;
        self.st.ctl_bt.pull = (d / h).clamp(-1.0, 1.0) as f32;
        self.dirty(&SKind::Popup);
    }

    /// отпустили: за пятую часть плитки — перелистнуть, меньше — вернуть
    pub(crate) fn bt_let_go(&mut self) {
        let p = std::mem::take(&mut self.st.ctl_bt.pull);
        if p == 0.0 {
            return;
        }
        let next = p < 0.0;
        let to = beside(&self.st, next);
        if to.is_some() && p.abs() > 0.2 {
            return self.bt_turn(next, p + if next { 1.0 } else { -1.0 });
        }
        let b = &mut self.st.ctl_bt;
        b.turned = Some((Instant::now(), if to.is_some() { p } else { p * TIGHT }));
        b.other = to.unwrap_or_default();
        self.dirty(&SKind::Popup);
    }

    /// кружок плитки: показанное устройство отключить или подключить
    pub(crate) fn bt_knob(&mut self) {
        if !self.st.bt.powered {
            let adapter = self.st.bt.adapter.clone();
            return crate::net::bt_power(&adapter, true, self.tx.clone());
        }
        let Some(d) = current(&self.st).cloned() else {
            return self.bt_sheet(true);
        };
        if !self.st.bt.busy.is_empty() {
            return;
        }
        // отключённое уйдёт из начала списка — плитка остаётся на нём, чтобы его же и вернуть
        self.st.ctl_bt.sel = d.path.clone();
        self.st.bt.busy = d.path.clone();
        crate::net::bt_toggle_dev(d, self.tx.clone(), self.st.bt.clone());
        self.dirty(&SKind::Popup);
    }

    /// первое подключённое раскрыто сразу
    pub(crate) fn bt_unfold(&mut self) {
        self.st.bt_open = list(&self.st)
            .first()
            .filter(|d| d.connected)
            .map_or(String::new(), |d| d.path.clone());
        self.st.ctl_bt.fold = RefCell::new((self.st.bt_open.clone(), String::new(), None));
        self.st.ctl_bt.roll = Roll::default();
    }

    pub(crate) fn bt_sheet(&mut self, open: bool) {
        self.st.ctl_bt.sheet = Some((open, Instant::now()));
        if open {
            self.bt_unfold();
        }
        self.resize_popup();
        self.dirty(&SKind::Popup);
    }

    pub(crate) fn bt_sheet_scroll(&mut self, up: bool) {
        self.st.ctl_bt.roll.by(up);
        self.dirty(&SKind::Popup);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{config::Settings, wm::Wm};

    pub(crate) fn fill(st: &mut State) {
        let dev = |path: &str, name: &str, icon: &str, connected, battery| BtDev {
            path: path.into(),
            name: name.into(),
            icon: icon.into(),
            connected,
            paired: true,
            trusted: connected,
            battery,
            ..Default::default()
        };
        st.bt.present = true;
        st.bt.powered = true;
        st.bt.devices = vec![
            dev("/w", "CMF Watch 3 Pro", "", false, None),
            dev("/k", "Keychron K3", "input-keyboard", true, Some(80)),
            dev("/h", "CMF Headphone Pro", "audio-headphones", true, Some(90)),
        ];
    }

    pub(crate) fn opened(st: &mut State, dev: &str) {
        let long_ago = Instant::now() - std::time::Duration::from_secs(2);
        st.ctl_bt.sheet = Some((true, long_ago));
        st.bt_open = dev.into();
        st.ctl_bt.fold = RefCell::new((dev.into(), String::new(), None));
    }

    /// страница на полпути: к соседу или от него
    pub(crate) fn pulled(st: &mut State, by: f32) {
        st.ctl_bt.pull = by;
    }

    #[test]
    fn wheel_waits_between_pages() {
        let mut b = Bt::default();
        assert!(b.ready());
        b.turned = Some((Instant::now(), 1.0));
        assert!(!b.ready());
        b.turned = Some((Instant::now() - PAUSE, 1.0));
        assert!(b.ready());
    }

    #[test]
    fn tile_shows_connected_first_and_stays_on_a_device_that_left() {
        let mut st = State::new(Settings::default(), Wm::default());
        assert!(current(&st).is_none());
        fill(&mut st);
        assert_eq!(current(&st).unwrap().path, "/k");
        // отключили показанное: в списке оно ушло вниз, на плитке осталось
        st.ctl_bt.sel = "/k".into();
        st.bt.devices[1].connected = false;
        assert_eq!(list(&st)[0].path, "/h");
        assert_eq!(current(&st).unwrap().path, "/k");
        assert_eq!(note(&st, current(&st).unwrap()), crate::i18n::tr("не подключено"));
        // листаются только подключённые
        assert_eq!(beside(&st, true).as_deref(), Some("/h"));
        st.ctl_bt.sel = "/h".into();
        assert_eq!(beside(&st, true), None);
        st.bt.devices[1].connected = true;
        assert_eq!(beside(&st, true).as_deref(), Some("/k"));
        assert_eq!(beside(&st, false).as_deref(), Some("/k"));
        // выключенный Bluetooth никого не показывает
        st.bt.powered = false;
        assert!(current(&st).is_none());
    }
}
