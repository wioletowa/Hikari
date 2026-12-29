// Модули бара в настройках: перетаскивание, скрытие, списки вариантов. Рисует вкладку barnew.rs.

use crate::app::App;
use crate::config::{bar_module_kind, Settings, ALL_MODULES};
use crate::gfx::R;
use crate::ui::Act;

/// перетаскивание модулей бара во вкладке «бар»
#[derive(Default)]
pub struct BarEd {
    pub drag: Option<BDrag>,
    /// места фишек без перетаскиваемой: (сторона, индекс, прямоугольник) — для попадания
    pub rects: std::cell::RefCell<Vec<(usize, usize, R)>>,
    /// ряды сторон (куда можно бросить)
    pub areas: std::cell::Cell<[R; 3]>,
    /// под строкой этого модуля раскрыты его настройки
    pub open: Option<String>,
    /// открытый список «добавить» — для этой колонки
    pub add: Option<usize>,
    /// открытая вкладка зоны: 0 — начало, 1 — центр, 2 — конец
    pub zone: usize,
}

pub struct BDrag {
    /// откуда: сторона и индекс, или новый модуль из «добавить»
    pub from: Option<(usize, usize)>,
    pub name: String,
    pub x: i32,
    pub y: i32,
    /// где схватили фишку
    pub off: (i32, i32),
    pub target: Option<(usize, usize)>,
    /// когда сменилось место — раскрываем щель
    pub at: std::time::Instant,
}

pub(crate) fn mod_name(m: &str) -> &str {
    let m = bar_module_kind(m);
    ALL_MODULES
        .iter()
        .find(|x| x.0 == m)
        .map(|x| x.1)
        .unwrap_or(m)
}

/// задачи: варианты выпадающих списков (их же берёт dropdown.rs)
pub const JOBS_PCT: &[(&str, &str)] = &[("sector", "сектором"), ("dots", "точками")];
pub const JOBS_LABEL: &[(&str, &str)] = &[
    ("pct", "процент или время"),
    ("count", "число задач"),
    ("off", "без подписи"),
];
pub const JOBS_IDLE: &[(&str, &str)] = &[("hide", "модуля нет"), ("dim", "тусклое колесо")];
pub const JOBS_SPEED: &[(&str, &str)] = &[
    ("normal", "обычно"),
    ("slow", "медленно"),
    ("fast", "быстро"),
];
pub const JOBS_COLOR: &[(&str, &str)] = &[
    ("accent", "акцент"),
    ("accent2", "второй акцент"),
    ("text", "как текст"),
];

pub const GPU_STYLES: &[(&str, &str)] = &[
    ("inherit", "как у процессора"),
    ("gauge", "шкала"),
    ("graph", "график"),
    ("number", "число"),
];

pub const GPU_VRAM: &[(&str, &str)] = &[
    ("off", "выкл"),
    ("used", "занято (MiB)"),
    ("total", "занято / всего (MiB)"),
    ("percent", "процент"),
];

/// есть ли у модуля свои настройки (шестерёнка)
pub(crate) fn has_opts(m: &str) -> bool {
    matches!(
        m,
        "workspaces"
            | "clock"
            | "cpu"
            | "ram"
            | "gpu"
            | "disk"
            | "temp"
            | "tray"
            | "media"
            | "bat"
            | "tasks"
            | "sep"
            | "launcher"
            | "notif"
            | "night"
            | "fan"
            | "jobs"
    )
}

pub(crate) fn apply_bar_visibility(s: &mut Settings, a: &Act) -> bool {
    match a {
        Act::SBarSepToggle(side, slot) => s.toggle_bar_separator(*side, *slot),
        Act::SModHide(m) if bar_module_kind(m) != "sep" => {
            if let Some(i) = s.bar_hidden.iter().position(|x| x == m) {
                s.bar_hidden.remove(i);
            } else {
                s.bar_hidden.push(m.clone());
            }
            true
        }
        _ => false,
    }
}

impl App {
    /// тащим фишку модуля: место считаем по рядам последнего кадра
    pub fn bar_drag(&mut self, a: &Act, zone: R, press: (f64, f64), x: f64, y: f64) {
        let (x, y) = (x as i32, y as i32);
        if self.st.bar_ed.drag.is_none() {
            let (from, name) = match a {
                Act::SModDrag(si, i) => {
                    let l = [
                        &self.st.set.bar_left,
                        &self.st.set.bar_center,
                        &self.st.set.bar_right,
                    ][*si];
                    let Some(m) = l.get(*i) else { return };
                    (Some((*si, *i)), m.clone())
                }
                Act::SModNew(id) => (None, id.to_string()),
                _ => return,
            };
            let off = (press.0 as i32 - zone.x, press.1 as i32 - zone.y);
            self.st.bar_ed.drag = Some(BDrag {
                from,
                name,
                x,
                y,
                off,
                target: None,
                at: std::time::Instant::now(),
            });
        }
        let areas = self.st.bar_ed.areas.get();
        let side = areas.iter().position(|r| {
            R::new(r.x - 8, r.y - 8, r.w + 16, r.h + 16).contains(x as f64, y as f64)
        });
        let target = side.map(|si| {
            let n = self
                .st
                .bar_ed
                .rects
                .borrow()
                .iter()
                .filter(|(s, _, r)| *s == si && r.y + r.h / 2 < y)
                .count();
            (si, n)
        });
        let Some(d) = self.st.bar_ed.drag.as_mut() else {
            return;
        };
        (d.x, d.y) = (x, y);
        if d.target != target {
            d.target = target;
            d.at = std::time::Instant::now();
        }
        self.dirty_panels();
    }

    /// отпустили: переставить (мимо рядов — фишка возвращается на место)
    pub fn bar_drop(&mut self) {
        let Some(d) = self.st.bar_ed.drag.take() else {
            return;
        };
        if let Some(target) = d.target {
            let open = self.st.bar_ed.zone;
            let s = &mut self.st.set;
            if d.from.is_none() {
                s.migrate_hidden_separators();
            }
            if s.place_bar_module(d.from, d.name, target, open) {
                self.settings_changed();
            }
        }
        self.dirty_panels();
    }
}

#[cfg(test)]
mod separator_tests {
    use super::*;
    use crate::{app::State, gfx::Canvas, ui::Ui, wm::Wm};

    #[test]
    fn hiding_one_separator_keeps_the_others_and_the_order() {
        let mut settings = Settings::default();
        settings.bar_island = false;
        settings.bar_sep = "line".into();
        settings.bar_sep_color = "accent".into();
        settings.bar_right = ["cpu", "sep", "ram", "sep", "temp", "sep", "clock", "sep", "settings"]
            .map(String::from).to_vec();
        let mut st = State::with_sys(settings, Wm::default(), crate::sys::Sys::default());
        let (w, h) = (600, 32);
        let mut px = vec![0xff171917; (w * h) as usize];
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut ui = Ui { cv: Canvas::new(&mut px, w, h), f: &mut fonts, ic: &mut icons, t: st.t,
            zones: vec![], ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr };
        // ширина ряда слева направо и справа налево
        let mut widths = |st: &State| {
            let l = &st.set.bar_right;
            let a = crate::bar::row(&mut ui, st, "", &mut l.iter(), 0, 1, false, 0);
            let b = -crate::bar::row(&mut ui, st, "", &mut l.iter().rev(), 0, -1, false, 0);
            assert_eq!(a, b);
            a
        };
        let before = widths(&st);
        assert!(apply_bar_visibility(&mut st.set, &Act::SBarSepToggle(2, 3)));
        assert_eq!(st.set.bar_right.iter().filter(|id| st.set.bar_module_hidden(id)).count(), 1);
        assert_eq!(st.set.bar_right, ["cpu", "sep", "ram", "sep:hidden", "temp", "sep", "clock", "sep", "settings"]);
        assert!(!st.set.bar_hidden.contains(&"sep".to_string()));
        assert_eq!(before - widths(&st), st.set.num("bar_sep_w") + st.set.num("bar_gap"));
        let mut unrelated = st.set.clone();
        assert!(apply_bar_visibility(&mut unrelated, &Act::SModHide("cpu".into())));
        assert!(unrelated.bar_module_hidden("cpu"));
        assert_eq!(unrelated.bar_right, st.set.bar_right);
    }
}
