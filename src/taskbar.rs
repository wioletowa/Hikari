// Панель задач (настройки → бар → «панель»): полоса во всю ширину снизу, как в Windows 10. Слева
// «Пуск» и поле поиска (оба — лаунчер, растянутый вверх от угла) и программы, справа трей, свои
// модули, панель управления, часы в две строки и у самого края «свернуть все окна». Программы — как в доке: закреплённые, за ними открытые, окна одной
// программы под одной кнопкой. Полоска снизу — программа открыта, второй кусочек рядом другого
// цвета — окон несколько. Щелчок: нет окон — запустить, одно — показать или свернуть, несколько —
// карточки окон (taskview.rs; они же всплывают под курсором); ПКМ — меню, СКМ — новое окно. Пока она включена, дока нет.

use crate::app::{App, Modal, SKind, State, BAR_H};
use crate::config::Settings;
use crate::dock::Item;
use crate::font::{px, PX};
use crate::gfx::{BoxStyle, R};
use crate::menu::MenuState;
use crate::ui::{Act, Cur, Ui};
use std::cell::RefCell;
use std::collections::HashMap;

/// ширина кнопки программы и «Пуска»
const BTN: i32 = 48;
/// кнопка с заголовком окна; уже SHORT заголовок не виден
const WIDE: i32 = 170;
const SHORT: i32 = 84;
/// тесно — кнопки уже, но не меньше
const MIN_BTN: i32 = 34;
/// просвет между программами и модулями
const GAP: i32 = 16;
/// «свернуть все окна» у самого края
const DESK: i32 = 14;
/// ячейка своего модуля: поля по бокам и наименьшая ширина
const PAD: i32 = 10;
const CELL: i32 = 36;

/// «свернуть все окна»: стоит всегда у самого края
pub const DESK_ID: &str = "desk";
/// без них панель не панель: место им есть всегда, остальным — не больше трети экрана
const CORE: &[&str] = &["tray", "kb", crate::status::ID, "clock", DESK_ID];

/// что можно поставить на панель справа. Остального тут нет нарочно: пуск и программы у панели свои,
/// датчики живут в «системе», разделители не нужны — у ячеек свои поля
const MODS: &[&str] = &[
    "tray", "kb", "shade", "clock", DESK_ID, "load", "media", "workspaces", "net", "netspeed", "bt", "vol", "bat", "night", "caffeine", "calc", "weather", "flow",
    "walls", "wallhaven", "jobs", "notif", "privacy_mic", "privacy_screen", "privacy_cam", "cast", "settings", "power",
];

pub fn fits(m: &str) -> bool {
    m.starts_with("plugin:") || MODS.contains(&m) && crate::features::module_on(m)
}

/// что ещё можно добавить, (имя, ключ): модули по порядку, за ними модули плагинов
pub fn free(st: &State) -> Vec<(String, String)> {
    let plug = st.plug.list.iter().flat_map(|p| {
        p.man.bar.iter().map(|b| format!("plugin:{}:{}", p.id, b.id))
    });
    MODS.iter()
        .map(|m| m.to_string())
        .chain(plug)
        .filter(|m| fits(m) && !st.set.taskbar_mods.contains(m))
        .map(|m| (crate::plugins::bar_name(st, &m), m))
        .collect()
}

pub fn on(s: &Settings) -> bool {
    s.bar_taskbar
}

/// что закреплено на панели
pub fn pins(s: &Settings) -> &[String] {
    s.taskbar_pins.as_deref().unwrap_or(&s.dock_pins)
}

/// первое включение: закреплённое берётся с дока и дальше живёт само
pub fn own_pins(s: &mut Settings) {
    if s.bar_taskbar && s.taskbar_pins.is_none() {
        s.taskbar_pins = Some(s.dock_pins.clone());
    }
}

/// порядок кнопок и то, что тащат
#[derive(Default)]
pub struct Strip {
    /// порядок после перестановок рукой; закреплённое помнят настройки, открытое — до перезапуска
    order: Vec<String>,
    pub drag: Option<Drag>,
    /// что свернула кнопка у края: окно, его стол, было ли в фокусе
    desk: Vec<(u64, u64, bool)>,
    /// кнопки плавно едут на свои места
    motion: crate::motion::Motion,
    /// какие кнопки сейчас на мониторе
    seen: RefCell<HashMap<String, Vec<u64>>>,
    /// где ряд: левый край, ширина кнопки, сколько их
    row: RefCell<HashMap<String, (i32, i32, i32)>>,
}

pub struct Drag {
    out: String,
    id: String,
    /// левый край кнопки под рукой
    x: i32,
    /// какой по счёту встанет
    to: usize,
}

fn key(out: &str, id: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (out, id).hash(&mut h);
    h.finish()
}

fn listed(st: &State, want: &dyn Fn(&crate::wm::Win) -> bool) -> Vec<Item> {
    let mut list = crate::dock::items_with(st, pins(&st.set), true, want);
    let order = &st.task_strip.order;
    // новых в порядке ещё нет — они в конце, как и открылись
    list.sort_by_key(|i| order.iter().position(|o| *o == i.id).unwrap_or(usize::MAX));
    list
}

/// все программы панели, без оглядки на монитор и стол
pub fn all_items(st: &State) -> Vec<Item> {
    listed(st, &|_| true)
}

/// программы панели на мониторе: окна со всех столов или только с открытого на нём
pub fn items(st: &State, out: &str) -> Vec<Item> {
    let now = st.wm.active_ws(out).map(|w| w.id);
    let all = st.set.taskbar_wins != "current";
    listed(st, &|w| {
        // свёрнутое umbriel оставляет на своём столе, остальные прячут его на запасной
        all || w.ws == now || (!crate::features::UMBRIEL || w.ws.is_none()) && st.wm.is_min(w)
    })
}

/// id встаёт в list после ближайшего соседа слева из near (нет такого — перед соседом справа)
fn put_near(list: &mut Vec<String>, id: &str, near: &[String]) {
    let Some(at) = near.iter().position(|n| n == id) else { return };
    list.retain(|x| x != id);
    let left = near[..at].iter().rev().find_map(|n| list.iter().position(|x| x == n)).map(|i| i + 1);
    let right = || near[at + 1..].iter().find_map(|n| list.iter().position(|x| x == n));
    let i = left.or_else(right).unwrap_or(list.len());
    list.insert(i, id.to_string());
}

/// закрепить (true) или открепить; открытая закрепляется там, где стоит, незапущенная — в конец
fn toggle_pin(pins: &mut Vec<String>, id: &str, order: &[String]) -> bool {
    if let Some(i) = pins.iter().position(|p| p == id) {
        pins.remove(i);
        return false;
    }
    if order.iter().any(|o| o == id) {
        put_near(pins, id, order);
    } else {
        pins.push(id.to_string());
    }
    true
}

pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32) {
    let t = ui.t;
    let th = crate::bar::thick(&st.set);
    let all = R::new(0, 0, w, th);
    ui.cv.blur_rect(all, 0);
    ui.cv.fill(all, t.glass_panel());
    ui.zone(all, Act::BarBg, Cur::Default);

    // справа налево: модули, запись экрана
    let mut right = cells(ui, st, out, w, th) - GAP / 2;
    let (by, ptr) = (ui.cv.oy, ui.ptr);
    let first = ui.zones.len();
    to_bar(ui, th);
    if let Some(label) = st.record_bar_label() {
        let rw = crate::record::bar_button_width(ui, &label);
        right -= rw;
        crate::record::stop_button(ui, R::new(right, 0, rw, BAR_H - 1), &label);
        right -= GAP;
    }
    (ui.cv.oy, ui.ptr) = (by, ptr);
    for z in &mut ui.zones[first..] {
        (z.r.y, z.r.h) = (by, th);
    }

    let mut x = 0;
    if crate::features::LAUNCHER && st.set.taskbar_start {
        let r = R::new(0, 0, BTN, th);
        let open = st.modal == Some(Modal::Launcher) && st.launch.docked.as_ref().is_some_and(|d| d.out == out);
        let hot = ui.hover(r) || open;
        if hot {
            ui.cv.fill(r, t.surface_hi.alpha(1.0));
        }
        // кольцо с точкой
        let c = if hot { t.text_hi } else { t.text };
        let ring = R::new(r.x + BTN / 2 - 10, r.cy() - 10, 20, 20);
        ui.cv.pxbox(ring, &BoxStyle { stroke: 2, ..BoxStyle::new(crate::theme::CLEAR, c).radius(10) });
        crate::ctlpanel::blob(ui, R::new(ring.x + 6, ring.y + 6, 8, 8), 4, c);
        ui.zone(r, Act::TaskStart, Cur::Pointer);
        x = r.right();
    }
    let search = st.set.taskbar_search.as_str();
    if search != "off" && (crate::features::LAUNCHER || !st.set.launcher_cmd.trim().is_empty()) {
        // на узком экране от поля остаётся лупа
        let full = st.set.num("taskbar_search_w");
        let wide = search == "field" && right - x > 3 * full;
        let r = R::new(x, 0, if wide { full } else { BTN }, th);
        let hot = ui.hover(r);
        if wide || hot {
            ui.cv.fill(r, if hot { t.surface_hi.alpha(1.0) } else { t.surface.alpha(1.0) });
        }
        let c = if hot { t.text_hi } else { t.text_dim };
        ui.cv.icon_px("search", r.x + 14, r.cy() - 10, 20, c);
        if wide {
            ui.text_in(PX, R::new(r.x + 46, 0, r.w - 56, th), "поиск", c);
        }
        // то же, что «Пуск», или обычный лаунчер; без встроенного лаунчера — своя команда
        ui.zone(r, if crate::features::LAUNCHER && st.set.taskbar_search_open == "start" { Act::TaskStart } else { Act::Launcher }, Cur::Pointer);
        x = r.right() + 4;
    }
    apps(ui, st, out, R::new(x, 0, (right - x).max(0), th), w);
}

/// модули бара живут в своей полосе посередине панели, а мышь ловят на всю её высоту
fn to_bar(ui: &mut Ui, th: i32) {
    let by = ui.cv.oy;
    if let Some((x, y)) = ui.ptr {
        if y >= by as f64 && y < (by + th) as f64 {
            ui.ptr = Some((x, (by + th / 2) as f64));
        }
    }
    ui.cv.oy = by + (th - BAR_H) / 2;
}

/// модули справа налево от края: у каждого ячейка во всю высоту, одна вплотную к другой. Возвращает,
/// где кончается место левее
fn cells(ui: &mut Ui, st: &State, out: &str, w: i32, th: i32) -> i32 {
    let t = ui.t;
    let mut x = w;
    // сколько заняли необязательные
    let mut extra = 0;
    for m in st.set.taskbar_mods.iter().rev() {
        if st.set.taskbar_hidden.contains(m) {
            continue;
        }
        if m == DESK_ID {
            x -= DESK;
            let r = R::new(x, 0, DESK, th);
            if ui.hover(r) {
                ui.cv.fill(r, t.surface_hi.alpha(1.0));
            }
            ui.cv.fill(R::new(x, 0, 1, th), t.border);
            ui.zone(r, Act::TaskDesk, Cur::Pointer);
            continue;
        }
        if m == "clock" {
            x = clock(ui, st, x, th);
            continue;
        }
        let mw = crate::bar::module(ui, st, out, m, 0, true);
        if mw <= 0 {
            continue;
        }
        let cw = (mw + 2 * PAD).max(CELL);
        if !CORE.contains(&m.as_str()) {
            // больше трети экрана не занимают: место нужно программам
            if extra + cw > w / 3 {
                continue;
            }
            extra += cw;
        }
        x -= cw;
        let cell = R::new(x, 0, cw, th);
        // из нескольких кнопок или со своей подложкой — подсвечиваются сами
        let many = matches!(m.as_str(), "workspaces" | "tray") || m == crate::status::ID;
        let hot = ui.hover(cell);
        // цель трансляции ничего не открывает
        let lit = !many && m != "cast";
        if lit && (hot || crate::bar::popup_of(m).is_some_and(|p| st.popup_is(p))) {
            ui.cv.fill(cell, t.surface_hi.alpha(1.0));
        }
        let (by, ptr, first) = (ui.cv.oy, ui.ptr, ui.zones.len());
        to_bar(ui, th);
        if let Some((_, y)) = ui.ptr.filter(|_| lit && hot) {
            // мышь у края ячейки — всё равно на модуле
            ui.ptr = Some(((x + cw / 2) as f64, y));
        }
        crate::bar::module(ui, st, out, m, x + (cw - mw) / 2, false);
        (ui.cv.oy, ui.ptr) = (by, ptr);
        for z in &mut ui.zones[first..] {
            (z.r.y, z.r.h) = (by, th);
            if !many {
                (z.r.x, z.r.w) = (x, cw);
            }
        }
    }
    x
}

/// время и под ним дата; возвращает её левый край
fn clock(ui: &mut Ui, st: &State, w: i32, th: i32) -> i32 {
    let t = ui.t;
    let tm = crate::clock::local_now();
    let time = hikari_px::time::hm(&tm, st.set.clock_seconds);
    let date = format!("{:02}.{:02}.{}", tm.day, tm.mon, tm.year);
    let face = px(14);
    let day = if st.set.taskbar_date { ui.w(face, "00.00.0000").max(ui.w(face, &date)) } else { 0 };
    let tw = ui.w(face, "00:00").max(ui.w(face, &time)).max(day);
    let r = R::new(w - tw - 28, 0, tw + 28, th);
    let hot = ui.hover(r) || st.popup_is("cal");
    if hot {
        ui.cv.fill(r, t.surface_hi.alpha(1.0));
    }
    let lh = ui.f.line(face);
    let two = st.set.taskbar_date;
    let y = (th - if two { 2 * lh } else { lh }) / 2;
    ui.text_center(face, R::new(r.x, y, r.w, lh), &time, if hot { t.text_hi } else { t.text });
    if two {
        ui.text_center(face, R::new(r.x, y + lh, r.w, lh), &date, if hot { t.text } else { t.text_dim });
    }
    // непрочитанное
    if st.notifs.unread() && !st.popup_is("cal") {
        let c = if st.quiet() { t.text_faint } else { t.alert };
        crate::ctlpanel::blob(ui, R::new(r.right() - 11, 8, 6, 6), 3, c);
    }
    ui.zone(r, Act::Popup("cal"), Cur::Pointer);
    r.x
}

fn apps(ui: &mut Ui, st: &State, out: &str, area: R, screen: i32) {
    let mut list = items(st, out);
    if list.is_empty() {
        return;
    }
    let n = list.len() as i32;
    let bw = (area.w / n).clamp(MIN_BTN, if st.set.taskbar_labels { WIDE } else { BTN });
    // посередине экрана, а если там тесно — насколько выходит
    let x0 = if st.set.taskbar_align == "center" {
        ((screen - n * bw) / 2).clamp(area.x, (area.right() - n * bw).max(area.x))
    } else {
        area.x
    };
    let size = st.set.num("taskbar_icon").min(area.h - 10).min(bw - 6);
    let strip = &st.task_strip;
    strip.row.borrow_mut().insert(out.to_string(), (x0, bw, n));
    // то, что в руке, уже стоит на новом месте, остальные расступились
    let held = strip.drag.as_ref().filter(|d| d.out == out);
    if let Some((d, i)) = held.and_then(|d| Some((d, list.iter().position(|i| i.id == d.id)?))) {
        let it = list.remove(i);
        list.insert(d.to.min(list.len()), it);
    }
    let keys: Vec<u64> = list.iter().map(|i| key(out, &i.id)).collect();
    if let Some(old) = strip.seen.borrow_mut().insert(out.to_string(), keys.clone()) {
        old.iter().filter(|k| !keys.contains(k)).for_each(|k| strip.motion.forget(*k));
    }
    let mut last = None;
    for (i, it) in list.iter().enumerate() {
        // мышь ловит место, куда кнопка едет
        let z = R::new(x0 + i as i32 * bw, 0, bw, area.h);
        if z.right() > area.right() {
            break;
        }
        ui.zone(z, Act::TaskApp(it.id.clone()), Cur::Pointer);
        if let Some(d) = held.filter(|d| d.id == it.id) {
            let x = d.x.clamp(area.x, area.right() - bw);
            strip.motion.put(keys[i], [x as f32, 0.0, 0.0, 0.0]);
            last = Some((it, R::new(x, 0, bw, area.h), z));
            continue;
        }
        let to = [z.x as f32, 0.0, 0.0, 0.0];
        let x = strip.motion.rect(ui, st, keys[i], to, to, crate::motion::QUICK)[0].round() as i32;
        button(ui, st, out, it, R::new(x, 0, bw, area.h), z, size, false);
    }
    if let Some((it, r, z)) = last {
        button(ui, st, out, it, r, z, size, true);
    }
}

/// кнопка программы в r; z — её место, held — в руке
#[allow(clippy::too_many_arguments)]
fn button(ui: &mut Ui, st: &State, out: &str, it: &Item, r: R, z: R, size: i32, held: bool) {
    let t = ui.t;
    let (focus, hot) = (it.focused(), held || st.task_strip.drag.is_none() && (ui.hover(z) || st.task_view.on(out, &it.id)));
    let urgent = !focus && it.wins.iter().any(|w| w.urgent);
    if focus || hot {
        ui.cv.fill(r, if focus { t.surface_hi.alpha(1.0) } else { t.surface.alpha(1.0) });
    }
    let hidden = !it.wins.is_empty() && it.wins.iter().all(|w| st.wm.is_min(w));
    let titled = st.set.taskbar_labels && r.w >= SHORT;
    let ix = if titled { r.x + 10 } else { r.x + (r.w - size) / 2 };
    ui.app_icon(&it.icon, ix, r.cy() - size / 2 - 1, size, if hidden && !hot { 0.55 } else { 1.0 });
    if titled {
        let win = it.wins.iter().find(|w| w.focused).or(it.wins.first()).filter(|w| !w.title.is_empty());
        let x = ix + size + 8;
        let room = r.right() - x - 8;
        let s = ui.f.elide(PX, win.map_or(&it.name, |w| &w.title), room);
        let c = if focus || hot { t.text_hi } else if it.wins.is_empty() || hidden { t.text_dim } else { t.text };
        // заголовок окна — как есть, без перевода
        ui.cv.text_in(ui.f, PX, R::new(x, 0, room + 2, r.h - 2), &s, c);
    }
    if !it.wins.is_empty() {
        let side = if focus { 0 } else { 4 };
        let line = R::new(r.x + side, r.bottom() - 3, r.w - 2 * side, 3);
        let c = if urgent { t.alert } else { t.red };
        if it.wins.len() > 1 {
            ui.cv.fill(R::new(line.x, line.y, line.w - 10, 3), c);
            ui.cv.fill(R::new(line.right() - 8, line.y, 8, 3), t.text_faint);
        } else {
            ui.cv.fill(line, c);
        }
    }
}

/// кнопка у края: свернуть окна открытых столов; сворачивать нечего — вернуть, что свернула
fn press_desk(st: &mut State) {
    let ws: Vec<u64> = st.wm.ws.iter().filter(|w| w.active).map(|w| w.id).collect();
    let list: Vec<(u64, u64, bool)> = ws
        .iter()
        .flat_map(|ws| st.wm.windows_on(*ws).into_iter().map(|w| (w.id, *ws, w.focused)))
        .collect();
    if !list.is_empty() {
        // с последней колонки: возвращаются они с первой, и порядок остаётся прежним
        for (id, ..) in list.iter().rev() {
            st.wm.minimize(*id);
        }
        st.task_strip.desk = list;
    } else {
        let (back, rest) = std::mem::take(&mut st.task_strip.desk).into_iter().partition(|x| ws.contains(&x.1));
        // на других столах — вернутся, когда кнопку нажмут там
        st.task_strip.desk = rest;
        let mut front = None;
        for (id, ws, focused) in back {
            if st.wm.win(id).is_some_and(|w| st.wm.is_min(w)) {
                st.wm.restore_to(id, ws);
                if focused {
                    front = Some(id);
                }
            }
        }
        if let Some(id) = front {
            st.wm.focus(id);
        }
    }
}

impl App {
    /// кнопка у края
    pub fn task_desk(&mut self) {
        self.task_view_close();
        press_desk(&mut self.st);
        self.dirty(&SKind::Bar);
    }

    /// закрепить на панели задач или открепить; дока это не касается
    pub fn task_pin(&mut self, id: &str) {
        // открытая остаётся, где стояла
        self.st.task_strip.order = all_items(&self.st).into_iter().map(|i| i.id).collect();
        let order = self.st.task_strip.order.clone();
        let mut pins = pins(&self.st.set).to_vec();
        if toggle_pin(&mut pins, id, &order) {
            self.appimage_pinned(id);
        }
        self.st.set.taskbar_pins = Some(pins);
        self.settings_changed();
        self.sync_dock();
    }

    /// программу тащат: x — левый край кнопки на панели
    pub fn task_drag(&mut self, sid: u32, id: &str, x: f64) {
        let Some(out) = self.surfs.get(&sid).map(|s| s.output.clone()) else { return };
        let Some((x0, bw, n)) = self.st.task_strip.row.borrow().get(&out).copied() else { return };
        let x = x.round() as i32;
        let to = ((x - x0 + bw / 2).div_euclid(bw.max(1))).clamp(0, (n - 1).max(0)) as usize;
        if self.st.task_strip.drag.is_none() {
            self.task_view_close();
        }
        self.st.task_strip.drag = Some(Drag { out, id: id.to_string(), x, to });
        self.mark(sid);
    }

    /// отпустили: порядок запомнить, закреплённые — и в настройках
    pub fn task_drop(&mut self) {
        let Some(d) = self.st.task_strip.drag.take() else { return };
        let mut near: Vec<String> = items(&self.st, &d.out).into_iter().map(|i| i.id).collect();
        let mut order: Vec<String> = all_items(&self.st).into_iter().map(|i| i.id).collect();
        self.dirty(&SKind::Bar);
        if !near.contains(&d.id) {
            return;
        }
        near.retain(|i| *i != d.id);
        near.insert(d.to.min(near.len()), d.id.clone());
        put_near(&mut order, &d.id, &near);
        self.st.task_strip.order = order;
        let mut pins = pins(&self.st.set).to_vec();
        if pins.contains(&d.id) {
            put_near(&mut pins, &d.id, &near);
            if pins != self::pins(&self.st.set) {
                self.st.set.taskbar_pins = Some(pins);
                self.settings_changed();
            }
        }
    }

    /// щелчок по программе; ax — середина её кнопки на мониторе
    pub fn taskbar_click(&mut self, id: &str, button: u32, out: &str, ax: i32) {
        let Some(it) = items(&self.st, out).into_iter().find(|i| i.id == id) else {
            return;
        };
        match (button, it.wins.as_slice()) {
            (crate::click::RMB, _) => {}
            (crate::click::MMB, _) | (_, []) => {
                self.task_view_mute(id);
                return self.dock_launch(&it);
            }
            (_, [w]) => {
                self.task_view_mute(id);
                return self.st.wm.toggle_minimize(w.id);
            }
            _ => return self.task_view_show(out, id, ax),
        }
        self.task_view_close();
        let rows = self.app_rows(&it);
        self.close_popup();
        let mut m = MenuState::new(out, 0, 0, &it.name, rows);
        let (mw, _) = crate::menu::size(&m, &mut self.res.fonts);
        // ниже экрана — open_menu сам поставит вплотную над панелью
        (m.x, m.y) = (ax - mw / 2, self.output_size(out).1);
        self.open_menu(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wm::{Win, Wm, Ws};
    use crate::{font::Fonts, gfx::Canvas, icons::Icons};

    fn state() -> State {
        let mut set = Settings::default();
        set.bar_taskbar = true;
        // прежний вид бара панели не мешает
        (set.bar_island, set.bar_split, set.bar_float, set.bar_pos) = (true, true, true, "left".into());
        set.dock_pins = vec![];
        let mut st = State::new(set, Wm::default());
        for id in 1..=2 {
            st.wm.ws.push(Ws { id, idx: id as u32, output: "t".into(), active: id == 1, focused: id == 1, ..Default::default() });
        }
        for (id, ws, app) in [(1, 1, "firefox"), (2, 1, "kitty"), (3, 2, "kitty"), (4, 2, "org.telegram.desktop")] {
            st.wm.wins.push(Win { id, ws: Some(ws), app_id: app.into(), title: app.into(), focused: id == 1, ..Default::default() });
        }
        (st.sys.online, st.sys.wifi) = (true, true);
        st
    }

    #[test]
    fn taskbar_pins_come_from_the_dock_once() {
        let mut s = Settings::default();
        s.dock_pins = vec!["a".into(), "b".into()];
        own_pins(&mut s);
        assert!(s.taskbar_pins.is_none(), "ещё не включали");
        s.bar_taskbar = true;
        own_pins(&mut s);
        s.dock_pins.push("c".into());
        own_pins(&mut s);
        assert_eq!(pins(&s), ["a", "b"]);
        // настройки прошлой сборки: панель включена, своих закреплённых нет
        let old: Settings = serde_json::from_str(r#"{"barTaskbar":true,"dockPins":["x"]}"#).unwrap();
        let mut old = old;
        old.sanitize();
        assert_eq!(pins(&old), ["x"]);
        let back: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(pins(&back), ["a", "b"]);
    }

    #[test]
    fn taskbar_moves_next_to_its_neighbour() {
        let v = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
        for (list, id, near, want) in [
            ("abcd", "d", "dabc", "dabc"),
            ("abcd", "a", "bcda", "bcda"),
            // h не виден на панели и остаётся рядом со своим соседом
            ("ahbc", "c", "acb", "achb"),
            ("ab", "z", "azb", "azb"),
            ("ab", "b", "xyb", "ab"),
        ] {
            let mut l = v(list);
            put_near(&mut l, id, &v(near));
            assert_eq!(l, v(want), "{list} {id}");
        }
        let mut l = v("abc");
        assert!(!toggle_pin(&mut l, "b", &v("abc")));
        assert!(toggle_pin(&mut l, "x", &v("axbc")) && toggle_pin(&mut l, "z", &v("axbc")));
        assert_eq!(l, v("axcz"));
        // открытая программа не уезжает, когда порядок задан рукой
        let mut st = state();
        st.task_strip.order = vec!["org.telegram.desktop".into(), "firefox".into()];
        let ids: Vec<String> = items(&st, "t").into_iter().map(|i| i.wins[0].app_id.clone()).collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(ids[2], "kitty");
    }

    #[test]
    fn desk_button_folds_open_desks_and_brings_them_back() {
        let mut st = state();
        press_desk(&mut st);
        let min = |st: &State| st.wm.minimized().iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(min(&st), [2, 1], "только с открытого стола, с последнего");
        // одно вернули руками — кнопка снова сворачивает
        st.wm.restore(1);
        press_desk(&mut st);
        assert_eq!(min(&st), [2, 1]);
        press_desk(&mut st);
        assert_eq!(min(&st), [2], "возвращает то, что свернула сама");
    }

    #[test]
    fn right_side_is_a_list_of_modules() {
        let read = |s: &str| Settings::parse_disk(serde_json::from_str(s).unwrap());
        // прежние переключатели стали скрытыми модулями
        let s = read(r#"{"barTaskbar":true,"taskbarTray":false,"taskbarClock":true}"#);
        assert_eq!(s.taskbar_mods, ["tray", "kb", "shade", "clock", "desk"]);
        assert_eq!(s.taskbar_hidden, ["tray"]);
        let s = read(r#"{"barTaskbar":true,"taskbarMods":["desk","sep","cpu","bt","bt","plugin:a:b"]}"#);
        assert_eq!(s.taskbar_mods, ["bt", "plugin:a:b", "desk"]);
        assert!(s.on_bar("bt") && !s.on_bar("tray"));
        // ячейки стоят вплотную, по порядку и не занимают больше трети экрана
        for w in [1920, 700] {
            let mut st = state();
            st.set.taskbar_mods = ["load", "netspeed", "workspaces", "vol", "calc", "power", "tray", "kb", "shade", "clock", "desk"].map(String::from).into();
            st.wm.kb_names = vec!["Russian".into()];
            let mut buf = vec![0u32; (w * 44) as usize];
            let (mut f, mut ic) = (Fonts::new(), Icons::new("hicolor"));
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, 44), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            crate::bar::draw(&mut ui, &st, "t", w, 44);
            let at = |a: Act| ui.zones.iter().find(|z| z.act == a).map(|z| z.r);
            let (kb, shade, desk) = (at(Act::Kb).unwrap(), at(Act::Popup("control")).unwrap(), at(Act::TaskDesk).unwrap());
            assert!(kb.right() <= shade.x && shade.right() < desk.x && desk.right() == w && kb.h == 44);
            assert!(at(Act::Power).is_some(), "ближние к краю остаются");
            assert_eq!(at(Act::Popup("sys")).is_some(), w == 1920);
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                drop(ui);
                let img = image::RgbaImage::from_fn(w as u32, 44, |x, y| {
                    let p = buf[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                img.save(format!("{dir}/taskbar-modules-{w}.png")).unwrap();
            }
        }
    }

    #[test]
    fn taskbar_groups_windows_and_picks_workspaces() {
        let mut st = state();
        let list = items(&st, "t");
        assert_eq!(list.len(), 3);
        assert_eq!(list.iter().map(|i| i.wins.len()).collect::<Vec<_>>(), [1, 2, 1]);
        st.set.taskbar_wins = "current".into();
        assert_eq!(items(&st, "t").iter().map(|i| i.wins.len()).collect::<Vec<_>>(), [1, 1]);
    }

    /// настройки: названия, узкое поле, середина, поиск значком и без него, пустая правая часть
    #[test]
    fn taskbar_options() {
        for (i, w) in [(0, 1920), (1, 1920), (2, 1920), (3, 800)] {
            let mut st = state();
            let s = &mut st.set;
            match i {
                0 => (s.taskbar_labels, s.taskbar_search_w, s.taskbar_date) = (true, 160, false),
                1 => (s.taskbar_align, s.taskbar_search, s.taskbar_icon, s.taskbar_h) = ("center".into(), "icon".into(), 36, 56),
                2 => (s.taskbar_search, s.taskbar_start, s.taskbar_hidden) = ("off".into(), false, vec!["clock".into(), "shade".into(), "desk".into()]),
                _ => (s.taskbar_labels, s.taskbar_align, s.taskbar_search_open) = (true, "center".into(), "launcher".into()),
            }
            let tall = st.set.taskbar_h;
            let mut buf = vec![0u32; (w * tall) as usize];
            let (mut f, mut ic) = (Fonts::new(), Icons::new(&std::env::var("HIKARI_TEST_ICONS").unwrap_or("hicolor".into())));
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, tall), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            crate::bar::draw(&mut ui, &st, "t", w, tall);
            let count = |a: &Act| ui.zones.iter().filter(|z| z.act == *a).count();
            assert_eq!(count(&Act::TaskStart), [2, 2, 0, 1][i]);
            assert_eq!(count(&Act::Launcher), [0, 0, 0, 1][i]);
            assert_eq!(count(&Act::Popup("control")), usize::from(i != 2));
            let mut z: Vec<R> = ui.zones.iter().filter(|z| z.act != Act::BarBg && z.act != Act::Popup("cal")).map(|z| z.r).collect();
            z.sort_by_key(|r| r.x);
            assert!(z.windows(2).all(|p| p[0].right() <= p[1].x), "{i} {z:?}");
            let apps: Vec<R> = ui.zones.iter().filter(|z| matches!(z.act, Act::TaskApp(_))).map(|z| z.r).collect();
            assert_eq!(apps.len(), 3);
            if i == 1 {
                assert!((apps[0].x + apps[2].right() - w).abs() <= 1);
            }
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, tall as u32, |x, y| {
                    let p = buf[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                img.save(format!("{dir}/taskbar-options-{i}.png")).unwrap();
            }
        }
    }

    #[test]
    fn taskbar_look() {
        for (light, w, tall) in [(false, 1920, 44), (true, 1920, 44), (false, 900, 40), (false, 1920, 56)] {
            let mut st = state();
            st.set.light = light;
            st.set.taskbar_h = tall;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            assert_eq!(crate::bar::geo(&st.set, w), (0, 0, tall));
            assert!(crate::bar::low(&st.set) && !crate::bar::vert(&st.set) && !crate::island::on(&st.set));
            let mut buf = vec![0u32; (w * tall) as usize];
            let (mut f, mut ic) = (Fonts::new(), Icons::new(&std::env::var("HIKARI_TEST_ICONS").unwrap_or("hicolor".into())));
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, tall), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            crate::bar::draw(&mut ui, &st, "t", w, tall);
            for a in [Act::TaskStart, Act::Popup("control"), Act::Popup("cal"), Act::TaskApp("kitty".into())] {
                assert!(ui.zones.iter().any(|z| z.act == a), "{a:?}");
            }
            assert_eq!(ui.zones.iter().filter(|z| z.act == Act::TaskStart).count(), 2);
            // ничего не наезжает друг на друга
            let mut z: Vec<R> = ui.zones.iter().filter(|z| z.act != Act::BarBg && z.act != Act::Popup("cal")).map(|z| z.r).collect();
            z.sort_by_key(|r| r.x);
            assert!(z.windows(2).all(|p| p[0].right() <= p[1].x), "{z:?}");
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, tall as u32, |x, y| {
                    let p = buf[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                img.save(format!("{dir}/taskbar-{w}-{tall}-{light}.png")).unwrap();
            }
        }
    }
}
