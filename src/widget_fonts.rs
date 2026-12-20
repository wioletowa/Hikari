// Семейство — настройка экземпляра виджета, а не тема шелла или системы.

use crate::config::Widget;
use crate::font::Fonts;
use std::collections::{HashMap, HashSet};

const SHELL: &str = "@shell";
const BUILTIN: [&str; 4] = ["", SHELL, "tiny5", "sans"];

pub(crate) fn supports(w: &Widget) -> bool {
    match w.kind.as_str() {
        "clock" | "wallclock" => {
            !crate::widgets::modern_clock_face(w) && crate::widgets::clock_style_of(w) != "analog"
        }
        "cal" | "notes" | "timer" | "media" | "graph" | "net" => true,
        _ => false,
    }
}

fn literal(value: &str) -> bool {
    value.len() <= 192
        && !value.starts_with('-')
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | ',' | '\\' | '='))
}

pub(crate) fn sanitize(value: &mut String) {
    let trimmed = value.trim();
    if !literal(trimmed) {
        value.clear();
    } else if trimmed != value {
        *value = trimmed.into();
    }
}

pub(crate) fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    // Ошибка в одном поле не должна отбрасывать весь массив раскладки.
    let mut name = match serde::Deserialize::deserialize(d)? {
        serde_json::Value::String(name) => name,
        _ => String::new(),
    };
    sanitize(&mut name);
    Ok(name)
}

pub(crate) fn label(value: &str) -> &str {
    crate::i18n::tr(match value {
        "" => "по умолчанию",
        SHELL => "шрифт шелла",
        "tiny5" => "Tiny5 (пиксельный)",
        "sans" => "системный",
        family => return family,
    })
}

pub(crate) fn options(query: &str) -> Vec<String> {
    let q = query.trim().to_lowercase();
    let matches = |s: &str| {
        let visible = label(s).to_lowercase();
        q.is_empty() || visible.contains(&q) || (!s.is_empty() && s.to_lowercase().contains(&q))
    };
    BUILTIN
        .into_iter()
        .filter(|s| matches(s))
        .map(str::to_string)
        .chain(
            crate::fonttab::installed()
                .iter()
                .filter(|s| {
                    literal(s) && !BUILTIN.iter().any(|id| id.eq_ignore_ascii_case(s)) && matches(s)
                })
                .cloned(),
        )
        .collect()
}

#[derive(Default)]
pub(crate) struct Picker {
    pub(crate) query: crate::ui::Field,
    pub(crate) options: Vec<String>,
}

impl Picker {
    pub(crate) fn refresh(&mut self) {
        self.options = options(&self.query.text);
    }
}

fn custom(w: &Widget) -> Option<&str> {
    let value = w.font_family.as_str();
    (supports(w) && !matches!(value, "" | SHELL) && literal(value)).then_some(value)
}

#[derive(Default)]
pub(crate) struct Cache {
    // Только используемые семейства. Отсутствие семейства тоже кэшируется:
    // нет опроса диска и вызовов fc-match на каждый кадр часов.
    loaded: HashMap<String, Option<Fonts>>,
}

impl Cache {
    pub(crate) fn retain(&mut self, widgets: &[Widget]) {
        if self.loaded.is_empty() {
            return;
        }
        let active: HashSet<_> = widgets.iter().filter_map(custom).collect();
        self.loaded.retain(|name, _| active.contains(name.as_str()));
    }

    pub(crate) fn pick<'a>(
        &'a mut self,
        widget: Option<&Widget>,
        default_shell: bool,
        ui_size: u16,
        shell: &'a mut Fonts,
        desktop: &'a mut Fonts,
    ) -> &'a mut Fonts {
        let mut use_shell = default_shell;
        if let Some(w) = widget {
            use_shell |= supports(w) && w.font_family == SHELL;
            if let Some(family) = custom(w) {
                if !self.loaded.contains_key(family) {
                    let installed = matches!(family, "tiny5" | "sans")
                        || crate::fonttab::installed()
                            .iter()
                            .any(|s| s.eq_ignore_ascii_case(family));
                    let fonts = installed.then(|| Fonts::for_widget(family)).flatten();
                    self.loaded.insert(family.to_string(), fonts);
                }
                if let Some(f) = self.loaded.get_mut(family).and_then(Option::as_mut) {
                    f.set_ui_size(ui_size);
                    return f;
                }
            }
        }
        if use_shell {
            shell
        } else {
            desktop
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::{px, PX};

    #[test]
    fn old_config_keeps_both_defaults_and_new_font_belongs_to_one_widget() {
        let config = r#"{"widgets":[{"id":1,"kind":"clock"},{"id":2,"kind":"cal"}]}"#;
        let mut settings: crate::config::Settings = serde_json::from_str(config).unwrap();
        let same = settings.widgets[1].clone();
        let json = serde_json::to_value(&settings).unwrap();
        assert!(json["widgets"][0].get("fontFamily").is_none());

        crate::widgets::set_opt(&mut settings.widgets[0], "font_family", SHELL);
        assert_eq!(settings.widgets[1], same);
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["widgets"][0]["fontFamily"], SHELL);
        assert!(json["widgets"][1].get("fontFamily").is_none());

        let mut read: crate::config::Settings = serde_json::from_value(json).unwrap();
        let mut shell = Fonts::with("DotGothic16");
        let mut desktop = Fonts::new();
        let sp = std::ptr::from_mut(&mut shell);
        let dp = std::ptr::from_mut(&mut desktop);
        let mut cache = Cache::default();

        let mut pick = |i: usize, day: bool| {
            std::ptr::from_mut(cache.pick(
                read.widgets.get(i),
                day,
                PX.px,
                &mut shell,
                &mut desktop,
            ))
        };
        assert_eq!(pick(0, false), sp); // Часы с override.
        assert_eq!(pick(1, true), sp); // Календарь 1×1 без override.
        assert_eq!(pick(1, false), dp); // Календарь-месяц без override.
        assert_eq!(read.widgets[1], same);

        crate::widgets::set_opt(&mut read.widgets[0], "reset", "");
        assert!(read.widgets[0].font_family.is_empty());
    }

    #[test]
    fn malformed_font_does_not_drop_the_widget_list() {
        for bad in ["null", "42", "true", "[]", "{}"] {
            let config = format!(
                r#"{{"widgets":[{{"id":40,"kind":"clock","color":"violet","fontFamily":{bad}}},{{"id":41,"kind":"cal","fontFamily":"@shell"}}]}}"#
            );
            let settings = crate::config::Settings::lenient(&config);
            assert_eq!(settings.widgets.len(), 2);
            assert_eq!(settings.widgets[0].id, 40);
            assert_eq!(settings.widgets[0].color, "violet");
            assert!(settings.widgets[0].font_family.is_empty());
            assert_eq!(settings.widgets[1].id, 41);
            assert_eq!(settings.widgets[1].font_family, SHELL);
        }
    }

    #[test]
    fn missing_family_uses_old_font_and_missing_glyph_uses_font_chain() {
        let mut cache = Cache::default();
        let missing = "Hikari Unknown Widget Font Family";
        let mut w = Widget::new(1, "clock");
        let mut shell = Fonts::new();
        let mut desktop = Fonts::with("DotGothic16");
        let dp = std::ptr::from_mut(&mut desktop);
        w.font_family = missing.into();
        let f = cache.pick(Some(&w), false, PX.px, &mut shell, &mut desktop);
        assert_eq!(std::ptr::from_mut(f), dp);
        assert!(cache.loaded[missing].is_none());
        let again = cache.pick(Some(&w), false, PX.px, &mut shell, &mut desktop);
        assert_eq!(std::ptr::from_mut(again), dp);

        w.font_family = "tiny5".into();
        cache.retain(std::slice::from_ref(&w));
        assert!(!cache.loaded.contains_key(missing));
        let tiny = cache.pick(Some(&w), false, PX.px, &mut shell, &mut desktop);
        let cjk = tiny.glyph(px(32), '界').unwrap();
        assert!(!cjk.cov.is_empty()); // Вшитая запасная DotGothic16.
        assert!(cache.loaded["tiny5"].is_some());

        let mut invalid = String::from("-h:foo");
        sanitize(&mut invalid);
        assert!(invalid.is_empty());
    }

    #[test]
    fn vector_and_pixel_art_clock_dials_keep_their_own_numbers() {
        let mut w = Widget::new(7, "clock");
        for style in [
            "matrix",
            "terminal",
            "monoblock",
            "standby",
            "expressive",
            "analog",
        ] {
            w.style = style.into();
            assert!(!supports(&w), "{style}");
        }
        for style in ["digits", "stack", "day", "tonal", "arc", "wave"] {
            w.style = style.into();
            assert!(supports(&w), "{style}");
        }
        assert!(!supports(&Widget::new(1, "tileclock")));
        assert!(!supports(&Widget::new(2, "btbattery")));
    }
}
