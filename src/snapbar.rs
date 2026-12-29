// Тулбар скриншотилки: какие инструменты и кнопки в нём есть и в каком порядке (shotTools и
// shotActs в настройках), и его живой редактор во вкладке «скриншоты». «Выделение» всегда первое,
// «сохранить» и «закрыть» убрать нельзя. Цифры 1–9 — места в ряду инструментов, а не инструменты.
//
// Запись настроек — действие кнопки оверлея: «t:pen», «undo», а у плагинов — «t:plugin:папка:id»
// (инструмент) и «x:plugin:папка:id» (кнопка). Плагина нет или он выключен — его запись остаётся
// на своём месте, но не показывается.

use crate::app::{App, State};
use crate::config::Settings;
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::i18n::select;
use crate::snap::{Tool, TOOLS};
use crate::ui::{Act, Cur, Tone, Ui};

pub const DEF_TOOLS: [&str; 8] =
    ["t:pen", "t:rect", "t:arrow", "t:marker", "t:mosaic", "t:count", "t:pick", "t:zoom"];
pub const DEF_ACTS: [&str; 8] =
    ["undo", "redo", "translate", "copy", "save", "extra", "close", "record"];
/// без них из скриншотилки мышью не выйти
const KEEP: [&str; 2] = ["save", "close"];
/// буквы инструментов в порядке TOOLS
const LETTERS: &[u8] = b"VPRAMBNIZ";

/// кнопка тулбара
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub act: &'static str,
    pub icon: String,
    pub name: String,
}

/// строка навсегда: действия кнопок оверлея — &'static str. Разных имён мало (инструменты
/// плагинов), повторы не копятся
pub fn intern(s: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static ALL: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(HashSet::new);
    if let Some(x) = all.get(s) {
        return x;
    }
    let x: &'static str = Box::leak(s.to_string().into_boxed_str());
    all.insert(x);
    x
}

pub fn is_tool(act: &str) -> bool {
    act.starts_with("t:")
}

/// действие кнопки инструмента
pub fn act_of(t: Tool) -> &'static str {
    match t {
        Tool::Plug(a) => a,
        _ => TOOLS.iter().find(|x| x.0 == t).map_or("t:select", |x| x.2),
    }
}

fn button(act: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match act {
        "undo" => ("undo", "back", select("отменить", "undo")),
        "redo" => ("redo", "redo", select("вернуть", "redo")),
        "translate" => ("translate", "translate", select("перевести", "translate")),
        "copy" => ("copy", "copy", select("копировать", "copy")),
        "save" => ("save", "save", select("сохранить", "save")),
        "extra" => ("extra", "dots", select("ещё", "more")),
        "close" => ("close", "close", select("закрыть", "close")),
        "record" => ("record", "camera", select("запись видео", "video recording")),
        _ => return None,
    })
}

/// запись настроек → кнопка; None — такой нет или её плагин не работает
pub fn slot(st: &State, act: &str) -> Option<Slot> {
    if let Some(t) = TOOLS.iter().find(|t| t.2 == act) {
        return Some(Slot { act: t.2, icon: t.1.into(), name: crate::i18n::tr(t.3).into() });
    }
    if let Some((act, icon, name)) = button(act) {
        return Some(Slot { act, icon: icon.into(), name: name.into() });
    }
    let (p, part) = crate::snapplug::part(st, act)?;
    let name = crate::plugins::lang(&part.name, &part.name_en);
    Some(Slot {
        act: intern(act),
        icon: if crate::gfx::has_icon(&part.icon) { part.icon.clone() } else { "puzzle".into() },
        name: if name.is_empty() { format!("{}: {}", p.man.title(&p.id), part.id) } else { name.into() },
    })
}

fn slots(st: &State, list: &[String], tools: bool) -> Vec<Slot> {
    let mut out: Vec<Slot> = vec![];
    for id in list.iter().filter(|id| is_tool(id) == tools && *id != "t:select") {
        if out.iter().any(|s| s.act == id) {
            continue;
        }
        out.extend(slot(st, id));
    }
    out
}

/// инструменты по местам: первым всегда «выделение»
pub fn tools(st: &State) -> Vec<Slot> {
    let mut v: Vec<Slot> = slot(st, "t:select").into_iter().collect();
    v.extend(slots(st, &st.set.shot_tools, true));
    v
}

/// кнопки справа от инструментов
pub fn acts(st: &State) -> Vec<Slot> {
    let mut v = slots(st, &st.set.shot_acts, false);
    for k in KEEP {
        if !v.iter().any(|s| s.act == k) {
            v.extend(slot(st, k));
        }
    }
    v
}

pub fn placed(s: &Settings, act: &str) -> bool {
    act == "t:select" || s.shot_tools.iter().chain(&s.shot_acts).any(|x| x == act)
}

/// всё, что можно вернуть в тулбар: своё и плагинов
pub fn pool(st: &State) -> Vec<Slot> {
    let shown: Vec<&'static str> = tools(st).iter().chain(&acts(st)).map(|s| s.act).collect();
    DEF_TOOLS
        .iter()
        .chain(&DEF_ACTS)
        .map(|a| a.to_string())
        .chain(crate::snapplug::all(st))
        .filter(|a| !shown.contains(&a.as_str()))
        .filter_map(|a| slot(st, &a))
        .collect()
}

/// подсказка инструмента: буква (у встроенных) и цифра его места
pub fn tool_tip(s: &Slot, place: usize) -> String {
    let letter = TOOLS.iter().position(|t| t.2 == s.act).map(|i| (LETTERS[i] as char).to_string());
    let digit = (place < 9).then(|| (place + 1).to_string());
    let keys: Vec<String> = [letter, digit].into_iter().flatten().collect();
    if keys.is_empty() {
        s.name.clone()
    } else {
        format!("{} · {}", s.name, keys.join(" / "))
    }
}

/// ячейка ряда кнопок
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Btn(Slot),
    Div,
    /// красная кнопка и FPS
    Record,
}

/// кнопки с разделителями: отмена и возврат — своей группой, вокруг записи — черта
pub fn cells(acts: Vec<Slot>, ocr: bool, record: bool) -> Vec<Cell> {
    let undo = |s: &Slot| matches!(s.act, "undo" | "redo");
    let mut out: Vec<Cell> = vec![];
    for s in acts {
        if s.act == "translate" && !ocr || s.act == "record" && !record {
            continue;
        }
        if s.act == "record" {
            // черта перед записью — часть её блока
            out.push(Cell::Record);
            continue;
        }
        let div = match out.last() {
            Some(Cell::Btn(p)) => undo(p) != undo(&s),
            Some(Cell::Record) => true,
            _ => false,
        };
        if div {
            out.push(Cell::Div);
        }
        out.push(Cell::Btn(s));
    }
    out
}

/// переставить (или добавить) act на место at среди видимых; None — убрать. Записи выключенных
/// плагинов остаются, где были
pub fn arrange(list: &mut Vec<String>, visible: &[&str], act: &str, at: Option<usize>) {
    list.retain(|x| x != act);
    let Some(at) = at else { return };
    let rest: Vec<&&str> = visible.iter().filter(|v| **v != act).collect();
    let i = rest
        .get(at)
        .and_then(|next| list.iter().position(|x| x == **next))
        .unwrap_or(list.len());
    list.insert(i, act.to_string());
}

// ── редактор во вкладке «скриншоты» ─────────────────────────────────────────
const CHIP: i32 = 30;
const STEP: i32 = CHIP + 4;

pub struct Grab {
    pub act: &'static str,
    pub x: i32,
    pub y: i32,
    pub off: (i32, i32),
    /// место среди видимых своего ряда; None — отпустят мимо
    pub target: Option<usize>,
}

#[derive(Default)]
pub struct Editor {
    pub drag: Option<Grab>,
    /// из последнего кадра: ряды (инструменты, кнопки) и их фишки без той, что в руке
    pub rows: std::cell::Cell<[R; 2]>,
    pub chips: std::cell::RefCell<Vec<(usize, R)>>,
}

fn chip(ui: &mut Ui, r: R, s: &Slot, look: Look) {
    let t = ui.t;
    let hov = ui.hover(r) && look != Look::Fixed;
    let (fill, line) = match look {
        Look::Held => (t.surface_hi, t.ember),
        Look::Out => (t.code_bg, if hov { t.red } else { t.border }),
        _ if hov => (t.surface_hi, t.red),
        _ => (t.surface, t.border),
    };
    ui.cv.pxbox(r, &BoxStyle::new(fill, line).bevel(look != Look::Out));
    let c = match look {
        Look::Fixed | Look::Out if !hov => t.text_dim,
        _ if s.act == "record" => C::hex(0xe02424),
        _ => t.text,
    };
    ui.cv.icon_in(&s.icon, r, 2, c);
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    In,
    /// закреплено
    Fixed,
    /// убрано из тулбара
    Out,
    Held,
}

/// ряд фишек с переносом; возвращает нижний край
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, ed: &Editor, k: usize, list: &[Slot], x: i32, y: i32, w: i32, tip: &mut Option<(R, String)>) -> i32 {
    let t = ui.t;
    let digits = k == 0;
    let line_h = if digits { CHIP + 20 } else { CHIP + 6 };
    let held = ed.drag.as_ref().filter(|d| is_tool(d.act) == digits);
    let per = (w / STEP).max(1);
    let at = |i: i32| R::new(x + i % per * STEP, y + i / per * line_h, CHIP, CHIP);
    let shown: Vec<&Slot> = list.iter().filter(|s| held.is_none_or(|d| d.act != s.act)).collect();
    // «выделение» стоит первым всегда: место 0 — сразу за ним
    let base = digits as usize;
    let gap = held.and_then(|d| d.target).map(|g| g + base);
    let n = shown.len() + gap.is_some() as usize;
    let mut rest = shown.into_iter();
    let mut chips = ed.chips.borrow_mut();
    for i in 0..n {
        let r = at(i as i32);
        if digits && i < 9 {
            let num = (i + 1).to_string();
            ui.text_center(PX, R::new(r.x, r.bottom() + 1, r.w, 16), &num, t.text_faint);
        }
        if gap == Some(i) {
            ui.cv.ants(r, t.ember, 2, 0);
            continue;
        }
        let Some(s) = rest.next() else { break };
        let fixed = s.act == "t:select";
        chip(ui, r, s, if fixed { Look::Fixed } else { Look::In });
        if ui.hover(r) && ed.drag.is_none() {
            let name = if digits { tool_tip(s, i) } else { s.name.clone() };
            *tip = Some((r, if fixed {
                format!("{name} · {}", select("всегда первое", "always first"))
            } else {
                name
            }));
        }
        if !fixed {
            chips.push((k, r));
            ui.zone(r, Act::SnapSlot(s.act), Cur::Grab);
        }
    }
    let lines = (n.max(1) as i32 + per - 1) / per;
    y + lines * line_h
}

/// редактор; возвращает нижний край. Фишку в руке рисует held — последней, поверх вкладки
pub fn editor(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let ed = &st.snap_ed;
    ed.chips.borrow_mut().clear();
    let mut tip = None;
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, select("тулбар", "toolbar"));
    let hint = select(
        "тащи, чтобы переставить; за край или правой кнопкой — убрать",
        "drag to reorder; drag out or right-click to remove",
    );
    ui.text_in(PX, R::new(b.x, y, b.w - 110, 20), hint, t.text_dim);
    ui.button(
        R::new(b.right() - 100, y - 3, 100, 24),
        select("сбросить", "reset"),
        "",
        Tone::Ghost,
        false,
        st.set.shot_tools != DEF_TOOLS || st.set.shot_acts != DEF_ACTS,
        Act::SnapSlotReset,
    );
    y += 28;
    // рамка по высоте рядов: рисуем её первой, поэтому высоту считаем заранее
    let (tl, al) = (tools(st), acts(st));
    let names = [select("инструменты", "tools"), select("кнопки", "buttons")];
    let (pad, label) = (10, names.iter().map(|n| ui.w(PX, n)).max().unwrap_or(0) + 16);
    let w = b.w - 2 * pad - label;
    let per = (w / STEP).max(1);
    // место под фишку из запаса: во время переноса рамка не прыгает
    let grow = |act: bool| ed.drag.as_ref().is_some_and(|d| is_tool(d.act) != act) as i32;
    let lines = |n: usize, act: bool| ((n as i32 + grow(act)).max(1) + per - 1) / per;
    let th = lines(tl.len(), false) * (CHIP + 20);
    let ah = lines(al.len(), true) * (CHIP + 6);
    let frame = R::new(b.x, y, b.w, pad + th + 6 + ah + pad - 6);
    ui.cv.pxbox(frame, &BoxStyle::new(t.panel, t.border.lerp(t.red, 0.5)));
    let (x, ty) = (b.x + pad + label, y + pad);
    let ay = ty + th + 6;
    ui.text_in(PX, R::new(b.x + pad, ty, label - 8, CHIP), names[0], t.text_dim);
    ui.text_in(PX, R::new(b.x + pad, ay, label - 8, CHIP), names[1], t.text_dim);
    row(ui, ed, 0, &tl, x, ty, w, &mut tip);
    row(ui, ed, 1, &al, x, ay, w, &mut tip);
    ed.rows.set([
        R::new(b.x, ty - pad, b.w, th + pad),
        R::new(b.x, ay - 3, b.w, ah + pad),
    ]);
    y = frame.bottom() + 10;
    // убранное и то, что предлагают плагины
    let out = pool(st);
    if !out.is_empty() {
        ui.text_in(
            PX,
            R::new(b.x, y, b.w, 18),
            select("не в тулбаре — щёлкни, чтобы добавить", "not in the toolbar — click to add"),
            t.text_dim,
        );
        y += 24;
        let per = (b.w / STEP).max(1);
        for (i, s) in out.iter().enumerate() {
            let i = i as i32;
            let r = R::new(b.x + i % per * STEP, y + i / per * STEP, CHIP, CHIP);
            if ed.drag.as_ref().is_some_and(|d| d.act == s.act) {
                continue;
            }
            chip(ui, r, s, Look::Out);
            if ui.hover(r) && ed.drag.is_none() {
                tip = Some((r, s.name.clone()));
            }
            ui.zone(r, Act::SnapSlot(s.act), Cur::Grab);
        }
        y += (out.len() as i32 + per - 1) / per * STEP + 4;
    }
    if let Some((r, s)) = tip {
        let tw = ui.w(PX, &s) + 18;
        let tr = R::new(((r.x + r.w / 2) - tw / 2).clamp(b.x, (b.right() - tw).max(b.x)), r.y - 26, tw, 22);
        ui.cv.pxbox(tr, &BoxStyle::new(t.panel, t.red));
        ui.text_center(PX, tr.inset(3), &s, t.text);
    }
    y + 8
}

pub fn held(ui: &mut Ui, st: &State) {
    if let Some(d) = &st.snap_ed.drag {
        if let Some(s) = slot(st, d.act) {
            chip(ui, R::new(d.x - d.off.0, d.y - d.off.1, CHIP, CHIP), &s, Look::Held);
        }
    }
}

impl App {
    fn snapbar_set(&mut self, act: &'static str, at: Option<usize>) {
        if act == "t:select" || at.is_none() && KEEP.contains(&act) {
            return;
        }
        let shown = if is_tool(act) { slots(&self.st, &self.st.set.shot_tools, true) } else { acts(&self.st) };
        let shown: Vec<&str> = shown.iter().map(|s| s.act).collect();
        let list = if is_tool(act) { &mut self.st.set.shot_tools } else { &mut self.st.set.shot_acts };
        // «сохранить» и «закрыть» могли пропасть из файла настроек, а на экране они есть
        for k in shown.iter().filter(|_| !is_tool(act)) {
            if !list.iter().any(|x| x == k) {
                list.push(k.to_string());
            }
        }
        arrange(list, &shown, act, at);
        self.settings_changed();
        self.dirty_panels();
    }

    /// щелчок по фишке: из запаса — в тулбар, правой кнопкой — обратно; true — съедено
    pub fn snapbar_click(&mut self, a: &Act, button: u32) -> bool {
        match a {
            Act::SnapSlot(act) => {
                let on = placed(&self.st.set, act) || KEEP.contains(act);
                match (on, button) {
                    (true, 0x111) => self.snapbar_set(act, None),
                    (false, 0x110) => self.snapbar_add(act),
                    _ => {}
                }
            }
            Act::SnapSlotPlace(act) => {
                if placed(&self.st.set, act) {
                    self.snapbar_set(act, None);
                } else {
                    self.snapbar_add(act);
                }
            }
            Act::SnapSlotReset => {
                self.st.set.shot_tools = DEF_TOOLS.map(String::from).to_vec();
                self.st.set.shot_acts = DEF_ACTS.map(String::from).to_vec();
                self.settings_changed();
                self.dirty_panels();
            }
            _ => return false,
        }
        true
    }

    /// инструмент — в конец, кнопка — перед «закрыть»
    fn snapbar_add(&mut self, act: &'static str) {
        let at = if is_tool(act) {
            usize::MAX
        } else {
            acts(&self.st).iter().position(|s| s.act == "close").unwrap_or(usize::MAX)
        };
        self.snapbar_set(act, Some(at));
    }

    pub fn snapbar_drag(&mut self, a: &Act, zone: R, press: (f64, f64), x: f64, y: f64) {
        let Act::SnapSlot(act) = a else { return };
        let (x, y) = (x as i32, y as i32);
        let k = !is_tool(act) as usize;
        let ed = &self.st.snap_ed;
        let target = ed.rows.get()[k].contains(x as f64, y as f64).then(|| {
            let chips = ed.chips.borrow();
            // по порядку чтения: строки выше целиком, в своей — те, чья середина левее
            chips
                .iter()
                .filter(|(row, r)| *row == k && (r.bottom() < y || r.y <= y + 4 && (r.x + r.w / 2) < x))
                .count()
        });
        // первый кадр переноса: фишка ещё нарисована в ряду, на своём месте она себя не считает
        let first = ed.drag.is_none();
        let own = first
            && target.is_some()
            && ed.chips.borrow().iter().any(|(row, r)| *row == k && *r == zone && (r.x + r.w / 2) < x);
        self.st.snap_ed.drag = Some(Grab {
            act,
            x,
            y,
            off: (press.0 as i32 - zone.x, press.1 as i32 - zone.y),
            target: target.map(|n| n - own as usize),
        });
        self.dirty_panels();
    }

    pub fn snapbar_drop(&mut self) {
        let Some(d) = self.st.snap_ed.drag.take() else { return };
        if d.target.is_some() || placed(&self.st.set, d.act) {
            self.snapbar_set(d.act, d.target);
        }
        self.dirty_panels();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(s: Settings) -> State {
        State::with_sys(s, crate::wm::Wm::default(), crate::sys::Sys::default())
    }
    fn names(v: &[Slot]) -> Vec<&'static str> {
        v.iter().map(|s| s.act).collect()
    }

    #[test]
    fn select_is_first_and_digits_follow_places() {
        let mut s = Settings::default();
        s.shot_tools = ["t:zoom", "t:select", "t:pen", "t:zoom", "t:gone", "t:plugin:no:such"]
            .map(String::from)
            .to_vec();
        let st = state(s);
        let v = tools(&st);
        assert_eq!(names(&v), ["t:select", "t:zoom", "t:pen"]);
        assert!(tool_tip(&v[1], 1).ends_with("Z / 2") && tool_tip(&v[2], 2).ends_with("P / 3"));
        assert!(tool_tip(&v[2], 9).ends_with("· P"));
    }

    #[test]
    fn save_and_close_never_disappear() {
        let mut s = Settings::default();
        s.shot_acts = vec!["copy".into()];
        let st = state(s);
        assert_eq!(names(&acts(&st)), ["copy", "save", "close"]);
        assert!(names(&pool(&st)).contains(&"undo"));
        assert!(!names(&pool(&st)).contains(&"save"));
    }

    #[test]
    fn default_bar_keeps_its_groups() {
        let st = state(Settings::default());
        let shape = |ocr, rec| -> String {
            cells(acts(&st), ocr, rec)
                .iter()
                .map(|c| match c {
                    Cell::Btn(_) => 'b',
                    Cell::Div => '|',
                    Cell::Record => 'R',
                })
                .collect()
        };
        assert_eq!(shape(true, true), "bb|bbbbbR");
        assert_eq!(shape(false, false), "bb|bbbb");
        assert!(pool(&st).is_empty());
    }

    #[test]
    fn arrange_moves_removes_and_keeps_entries_of_stopped_plugins() {
        let mut l: Vec<String> = ["a", "off", "b", "c"].map(String::from).to_vec();
        let vis = ["a", "b", "c"];
        arrange(&mut l, &vis, "c", Some(0));
        assert_eq!(l, ["c", "a", "off", "b"]);
        arrange(&mut l, &["c", "a", "b"], "c", Some(2));
        assert_eq!(l, ["a", "off", "b", "c"]);
        arrange(&mut l, &vis, "b", None);
        assert_eq!(l, ["a", "off", "c"]);
        arrange(&mut l, &["a", "c"], "new", Some(usize::MAX));
        assert_eq!(l, ["a", "off", "c", "new"]);
    }

    #[test]
    fn interned_names_are_shared() {
        let a = intern("t:plugin:x:y");
        assert!(std::ptr::eq(a, intern(&String::from("t:plugin:x:y"))));
    }
}
