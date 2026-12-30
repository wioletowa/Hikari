// Portable configuration review and timed preview controls. All writes and
// preview lifecycle decisions belong to config_plan/config_test.
use crate::app::{App, Msg, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn button(
    ui: &mut Ui,
    r: R,
    label: &str,
    icon: &str,
    tone: Tone,
    enabled: bool,
    act: &'static str,
) {
    // Native buttons center their glyphs; clip oversized localized labels at
    // the button boundary when the user selects a larger font.
    ui.cv.push_clip(R::new(r.x, r.y, r.w + 2, r.h + 2));
    ui.button(r, label, icon, tone, false, enabled, Act::Config(act));
    ui.cv.pop_clip();
}

/// Display the reviewed JSON without changing the underlying lossless plan.
pub fn display_value(key: &str, raw: &str, english: bool) -> String {
    use serde_json::Value;
    fn scalar(v: &Value, english: bool) -> String {
        match v {
            Value::Bool(true) => if english { "on" } else { "вкл" }.into(),
            Value::Bool(false) => if english { "off" } else { "выкл" }.into(),
            Value::String(s) if s.is_empty() => "\"\"".into(),
            Value::String(s)
                if !s.contains('·') && !s.chars().any(char::is_control) && s.trim() == s =>
            {
                s.clone()
            }
            _ => v.to_string(),
        }
    }
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return raw.to_owned();
    };
    match value {
        Value::Array(items) if key == "widgets" => {
            if items.is_empty() {
                return "[]".into();
            }
            items
                .iter()
                .map(|item| {
                    let Some(obj) = item.as_object() else {
                        return item.to_string();
                    };
                    let (Some(kind), Some(id)) = (obj.get("kind"), obj.get("id")) else {
                        return item.to_string();
                    };
                    let mut fields = vec![format!(
                        "{} #{}",
                        scalar(kind, english),
                        scalar(id, english)
                    )];
                    for (k, v) in obj {
                        if k != "kind" && k != "id" {
                            fields.push(format!("{}: {}", k, scalar(v, english)));
                        }
                    }
                    fields.join(" · ")
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        Value::Array(items) if items.iter().all(Value::is_string) => {
            if items.is_empty() {
                "[]".into()
            } else {
                items
                    .iter()
                    .map(|v| scalar(v, english))
                    .collect::<Vec<_>>()
                    .join(" · ")
            }
        }
        other => scalar(&other, english),
    }
}

/// Separate layer surface, never part of the imported bar/dock layout.
pub fn overlay(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let Some(test) = &st.config_test else {
        return;
    };
    let original_theme = ui.t;
    ui.t = crate::theme::Theme::new(0xc4161c, 1., 1., 0., 1., false);
    let t = ui.t;
    let r = R::new(0, 0, w, h);
    ui.cv.pxbox(r, &BoxStyle::new(t.panel, crate::theme::CLEAR).radius(h / 2));
    ui.zone(r, Act::Block, Cur::Default);
    let rem = test.remaining();
    let sec = rem.as_secs() + u64::from(rem.subsec_nanos() > 0);
    // Small fixed label, a timer, then the four controls. The Settings gear
    // intentionally uses the same icon as the original shell.
    crate::ctlpanel::blob(ui, R::new(16, h / 2 - 4, 8, 8), 4, t.red);
    ui.text_in(PX, R::new(32, 4, 90, h - 8), "тест конф.", t.text);
    ui.text_in(
        PX,
        R::new(120, 4, 52, h - 8),
        &format!("{:02}:{:02}", sec / 60, sec % 60),
        t.warn,
    );
    let keep_label = if test.keep_busy {
        crate::i18n::select("занято, повторить", "busy, try again")
    } else {
        "оставить"
    };
    let mut x = 178;
    for (width, label, icon, act, tone, enabled) in [
        (72, "+ 5 мин", "", "extend", Tone::Plain, test.can_extend()),
        (40, "", "gear", "settings", Tone::Plain, true),
        ((w - 294) / 2, "конец теста", "", "end", Tone::Danger, true),
        ((w - 294) / 2, keep_label, "", "keep", Tone::Primary, true),
    ] {
        button(
            ui,
            R::new(x, 8, width - 4, h - 16),
            label,
            icon,
            tone,
            enabled,
            act,
        );
        x += width;
    }
    ui.t = original_theme;
}

fn pick_file(save: bool) -> Result<Option<PathBuf>, String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let start = if save {
        home.join("hikari-config.json")
    } else {
        home.join("")
    };
    let mut cmd = if crate::proc::which("zenity") {
        let mut c = Command::new("zenity");
        c.arg("--file-selection").arg("--file-filter=JSON | *.json");
        if save {
            c.arg("--save");
            c.arg("--title").arg(crate::i18n::select(
                "экспорт в новый файл JSON",
                "Export to a new JSON file",
            ));
        }
        let mut filename = std::ffi::OsString::from("--filename=");
        filename.push(&start);
        c.arg(filename);
        c
    } else if crate::proc::which("kdialog") {
        let mut c = Command::new("kdialog");
        c.arg(if save {
            "--getsavefilename"
        } else {
            "--getopenfilename"
        })
        .arg(&start)
        .arg("*.json");
        if save {
            c.arg("--title").arg(crate::i18n::select(
                "экспорт в новый файл JSON",
                "Export to a new JSON file",
            ));
        }
        c
    } else {
        return Err(crate::i18n::tr(
            "выбор файла не поддерживается: установите zenity или kdialog.",
        )
        .to_owned());
    };
    let result = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| crate::i18n::tr("ошибка выбора файла").to_owned())?;
    if !result.status.success() {
        return if result.status.code() == Some(1) {
            Ok(None)
        } else {
            Err(crate::i18n::tr("ошибка выбора файла").to_owned())
        };
    }
    let mut stdout = result.stdout;
    if stdout.last() == Some(&b'\n') {
        stdout.pop();
    }
    if stdout.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(std::ffi::OsString::from_vec(stdout))))
}

impl App {
    fn config_path_begin(&mut self, save: bool) {
        self.st.config_path_mode = Some(save);
        self.st.config_path.set("");
        self.st.field_focus = Some("config_path");
    }

    fn config_pick(&mut self, save: bool) {
        if self.st.config_picker_busy || self.st.config_test.is_some() {
            return;
        }
        self.st.config_message.clear();
        // Existing external chooser is optional, not a new mandatory package.
        if !crate::proc::which("zenity") && !crate::proc::which("kdialog") {
            self.config_path_begin(save);
            return;
        }
        self.st.config_picker_busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::ConfigPicked {
                save,
                path: pick_file(save),
            });
        });
    }

    pub fn config_picked(&mut self, save: bool, path: Result<Option<PathBuf>, String>) {
        self.st.config_picker_busy = false;
        if self.st.config_test.is_some() || self.st.locked {
            return;
        }
        match path {
            Ok(Some(path)) => {
                if save {
                    self.st.config_message = match self.config_export_path(&path) {
                        Ok(()) => crate::i18n::tr("экспорт завершён").into(),
                        Err(e) => e,
                    };
                } else {
                    self.config_cancel_review();
                    if let Err(e) = self.config_import_path(path.as_path()) {
                        self.st.config_message = e;
                    }
                    self.st.sscroll = (0, "config");
                }
            }
            Ok(None) => (),
            Err(e) => {
                self.st.config_message = e;
                if self.st.settings_shown && self.st.stab == "config" {
                    self.config_path_begin(save);
                }
            }
        }
        self.dirty(&SKind::Settings);
    }

    pub fn config_path_cancel(&mut self) {
        self.st.config_path_mode = None;
        self.st.config_path.set("");
        if self.st.field_focus == Some("config_path") {
            self.st.field_focus = None;
        }
        self.dirty_panels();
    }

    pub fn config_path_submit(&mut self) {
        let Some(save) = self.st.config_path_mode else {
            return;
        };
        if self.st.config_test.is_some() || self.st.locked {
            return;
        }
        let path = PathBuf::from(&self.st.config_path.text);
        if !path.is_absolute() || self.st.config_path.text.len() > 4096 {
            self.st.config_message = crate::i18n::tr("нужен абсолютный путь к файлу").into();
            self.dirty_panels();
            return;
        }
        self.config_path_cancel();
        self.config_picked(save, Ok(Some(path)));
    }

    pub fn config_ui_click(&mut self, a: &Act) -> bool {
        let Act::Config(action) = a else {
            return false;
        };
        // Locking cancels a preview. Ignore any late input on its old surface.
        if self.st.locked {
            return true;
        }
        if self.st.editing && matches!(*action, "import" | "export" | "test" | "apply") {
            self.st.config_message = crate::i18n::select(
                "завершите редактирование виджетов",
                "finish editing widgets",
            ).into();
            self.dirty(&SKind::Settings);
            return true;
        }
        let result = match *action {
            "import" | "export" => {
                self.config_pick(*action == "export");
                Ok(())
            }
            "path-focus" => {
                if self.st.config_path_mode.is_some() {
                    self.st.field_focus = Some("config_path");
                }
                Ok(())
            }
            "path-cancel" => {
                self.config_path_cancel();
                Ok(())
            }
            "path-submit" => {
                self.config_path_submit();
                Ok(())
            }
            "cancel" => {
                if !self.st.config_picker_busy {
                    self.config_cancel_review();
                }
                Ok(())
            }
            "test" if !self.st.config_picker_busy => self.config_begin_test(),
            "apply" if !self.st.config_picker_busy => self.config_apply_review(),
            "keep" if !self.st.config_picker_busy => {
                let was_testing = self.st.config_test.is_some();
                let result = self.config_keep();
                if was_testing && self.st.config_test.is_none() && !self.st.locked {
                    self.st.stab = "config";
                    self.open_settings();
                }
                result
            }
            "end" => {
                let was_testing = self.st.config_test.is_some();
                self.config_end_test();
                if was_testing && !self.st.locked {
                    self.st.stab = "config";
                    self.open_settings();
                }
                Ok(())
            }
            "extend" => self.config_extend_test(),
            "desktop" => {
                self.close_settings();
                Ok(())
            }
            "settings" => {
                self.st.stab = "config";
                self.st.set_search.set("");
                self.tab_probe();
                self.open_settings();
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.st.config_message = e;
        }
        self.dirty(&SKind::Settings);
        self.dirty(&SKind::ConfigTest);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::display_value;

    #[test]
    fn diff_formats_scalars_and_modules() {
        assert_eq!(display_value("barPos", r#""bottom""#, true), "bottom");
        assert_eq!(display_value("barFloat", "true", true), "on");
        assert_eq!(display_value("barFloat", "false", false), "выкл");
        assert_eq!(
            display_value("barLeft", r#"["clock","cpu","ram"]"#, true),
            "clock · cpu · ram"
        );
        assert_eq!(display_value("barLeft", "[]", true), "[]");
        assert_eq!(display_value("accent", r#""""#, true), r#""""#);
        assert_eq!(
            display_value("barPos", "invalid json", true),
            "invalid json"
        );
    }

    #[test]
    fn diff_preserves_every_widget_field() {
        let raw = r#"[{"id":1,"kind":"clock","x":110,"y":95,"size":"l","date":true,"frame":false},{"id":2,"kind":"graph","source":"cpu","style":"bars","on":true}]"#;
        let pretty = display_value("widgets", raw, true);
        for part in [
            "clock #1",
            "x: 110",
            "y: 95",
            "size: l",
            "date: on",
            "frame: off",
            "graph #2",
            "source: cpu",
            "style: bars",
            "on: on",
        ] {
            assert!(pretty.contains(part), "{part} is missing from {pretty}");
        }
        assert!(pretty.contains('\n'));
        assert_eq!(display_value("widgets", "[]", true), "[]");
    }
}
