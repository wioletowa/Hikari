// Выбор шрифта списком с поиском: шелла (вкладка «вид») и виджетов стола (вкладка «виджеты»).
// Первым — Tiny5 (вшит), вторым — системный (sans-serif), дальше установленные семейства (fc-list);
// у виджетов сверху ещё «как у шелла».

use crate::app::{App, SKind, State};
use std::sync::OnceLock;

/// строк списка на виду
pub(crate) const ROWS: usize = 10;

/// установленные семейства (один раз за жизнь шелла)
pub(crate) fn installed() -> &'static Vec<String> {
    static L: OnceLock<Vec<String>> = OnceLock::new();
    L.get_or_init(|| {
        let out = std::process::Command::new("fc-list")
            .args([":", "family"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        // «DejaVu Sans,DejaVu Sans Condensed» — основное имя первым
        let mut v: Vec<String> = out
            .lines()
            .filter_map(|l| l.split(',').next())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("tiny5"))
            .collect();
        v.sort_by_key(|s| s.to_lowercase());
        v.dedup();
        v
    })
}

/// подпись значения (у виджетов "" — как у шелла)
pub(crate) fn shown(key: &str, v: &str) -> String {
    match v {
        "" if key == "font_widgets" => crate::i18n::tr("как у шелла").to_string(),
        "" => crate::i18n::tr("Geist").to_string(),
        "sans" => crate::i18n::tr("системный").to_string(),
        "tiny5" => crate::i18n::tr("Geist").to_string(),
        _ => v.to_string(),
    }
}

/// варианты под поиск: "" (Tiny5 или «как у шелла»), у виджетов ещё Tiny5, "sans", установленные
pub(crate) fn options(key: &str, q: &str) -> Vec<String> {
    let q = q.trim().to_lowercase();
    let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
    let head: &[&str] = if key == "font_widgets" {
        &["", "tiny5", "sans"]
    } else {
        &["", "sans"]
    };
    let mut v: Vec<String> = head
        .iter()
        .filter(|x| hit(&shown(key, x)))
        .map(|x| x.to_string())
        .collect();
    v.extend(installed().iter().filter(|s| hit(s)).cloned());
    v
}

pub(crate) fn value<'a>(st: &'a State, key: &str) -> &'a str {
    if key == "font_widgets" {
        &st.set.font_widgets
    } else {
        &st.set.font_shell
    }
}

impl App {
    pub fn font_pick(&mut self, name: String) {
        let Some(key) = self.st.font_open else { return };
        // у виджетов Tiny5 — отдельный пункт: "" там значит «как у шелла»
        let v = if key == "font_widgets" && name == "tiny5" {
            "Tiny5".to_string()
        } else {
            name
        };
        if key == "font_widgets" {
            self.st.set.font_widgets = v;
        } else {
            self.st.set.font_shell = v;
        }
        self.st.font_open = None;
        self.st.field_focus = None;
        self.settings_changed();
    }

    pub fn font_toggle(&mut self, key: &'static str) {
        self.st.font_open = if self.st.font_open == Some(key) {
            None
        } else {
            Some(key)
        };
        self.st.font_search.clear();
        self.st.font_scroll = 0;
        self.st.field_focus = self.st.font_open.map(|_| "font_search");
        self.dirty(&SKind::Settings);
    }

    pub fn font_scroll(&mut self, d: i32) {
        let n = options(
            self.st.font_open.unwrap_or("font_shell"),
            &self.st.font_search.text,
        )
        .len();
        self.st.font_scroll =
            (self.st.font_scroll as i32 + d * 3).clamp(0, n.saturating_sub(ROWS) as i32) as usize;
        self.dirty(&SKind::Settings);
    }

    /// Enter в поиске — первый найденный
    pub fn font_first(&mut self) {
        if let Some(n) = options(
            self.st.font_open.unwrap_or("font_shell"),
            &self.st.font_search.text,
        )
        .into_iter()
        .next()
        {
            self.font_pick(n);
        }
    }
}
