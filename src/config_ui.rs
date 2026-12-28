// Portable configuration review and timed preview controls. All writes and
// preview lifecycle decisions belong to config_plan/config_test.
use crate::app::{App, Msg, SKind, State};
use crate::config_plan::ConfigPlan;
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::settings::title;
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

fn note(ui: &mut Ui, r: R, text: &str, color: crate::gfx::C, lines: usize) -> i32 {
    ui.wrap(PX, r, text, color, lines);
    // A non-interactive final zone also defines scroll reach.
    ui.zone(r, Act::Block, Cur::Default);
    r.bottom() + 10
}

fn buttons(ui: &mut Ui, b: R, y: i32, active: bool, enabled: bool) -> i32 {
    let w = (b.w - 12) / 3;
    let (labels, icons, acts, tones) = if active {
        (
            ["на рабочий стол", "завершить тест", "оставить конфиг"],
            ["eye", "reboot", "save"],
            ["desktop", "end", "keep"],
            [Tone::Plain, Tone::Danger, Tone::Primary],
        )
    } else {
        (
            ["отменить", "тест конфигурации", "импорт"],
            ["close", "eye", "save"],
            ["cancel", "test", "apply"],
            [Tone::Plain, Tone::Plain, Tone::Primary],
        )
    };
    for i in 0..3 {
        button(
            ui,
            R::new(b.x + i as i32 * (w + 6), y, w, 28),
            labels[i],
            icons[i],
            tones[i],
            i == 0 || enabled,
            acts[i],
        );
    }
    y + 42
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

fn draw_plan(ui: &mut Ui, p: &ConfigPlan, b: R, mut y: i32, active: bool) -> i32 {
    let t = ui.t;
    let summary = crate::tf!(
        "ошибки: {} · изменения: {} · предупреждения: {}",
        "errors: {} · changes: {} · warnings: {}",
        p.errors.len(),
        p.changes.len(),
        p.warnings.len()
    );
    y = note(
        ui,
        R::new(b.x, y, b.w, 24),
        &summary,
        if p.errors.is_empty() { t.ok } else { t.ember },
        1,
    );
    if active {
        y = note(
            ui,
            R::new(b.x, y, b.w, 20),
            "временно, не сохранено",
            t.text_dim,
            1,
        );
    }
    for (items, heading, color, icon) in [
        (&p.errors, "ошибки", t.ember, "close"),
        (&p.warnings, "предупреждения", t.warn, "bolt"),
    ] {
        if items.is_empty() {
            continue;
        }
        y = title(ui, b.x, y, b.w, heading);
        for issue in items {
            let h = (ui.f.wrap_height(PX, issue, b.w - 34, usize::MAX) + 8).max(32);
            let r = R::new(b.x, y, b.w, h);
            ui.cv.fill(r, t.surface);
            ui.cv.icon(icon, r.x + 6, r.y + 6, 2, color);
            y = note(
                ui,
                R::new(r.x + 28, r.y + 4, r.w - 34, r.h - 4),
                issue,
                color,
                usize::MAX,
            );
        }
        y += 8;
    }
    if p.changes.is_empty() {
        return note(
            ui,
            R::new(b.x, y, b.w, 24),
            "нет допустимых изменений",
            t.text_dim,
            1,
        );
    }
    y = title(ui, b.x, y, b.w, "изменения");
    y = note(
        ui,
        R::new(b.x, y, b.w, 20),
        if p.errors.is_empty() {
            "доступны для временного теста"
        } else {
            "допустимые изменения заблокированы ошибками"
        },
        if p.errors.is_empty() {
            t.text_dim
        } else {
            t.ember
        },
        1,
    );
    let key = b.w * 29 / 100;
    let col = (b.w - key) / 2;
    for (x, w, label) in [
        (b.x, key, "параметр"),
        (b.x + key, col, "текущий"),
        (b.x + key + col, col, "импортируемый"),
    ] {
        ui.text_in(PX, R::new(x + 6, y, w - 12, 26), label, t.text_dim);
    }
    y += 26;
    for (i, item) in p.changes.iter().enumerate() {
        // Let long arrays wrap instead of displaying an ellipsis that could conceal changes.
        let old = display_value(&item.key, &item.old, crate::i18n::en());
        let new = display_value(&item.key, &item.new, crate::i18n::en());
        let h = [(&item.key, key - 12), (&old, col - 12), (&new, col - 12)]
            .into_iter()
            .map(|(v, width)| ui.f.wrap_height(PX, v, width.max(1), usize::MAX))
            .max()
            .unwrap_or(0)
            .saturating_add(8)
            .max(34);
        let r = R::new(b.x, y, b.w, h);
        ui.cv.fill(r, if i % 2 == 0 { t.surface } else { t.panel });
        ui.cv.fill(R::new(r.x, r.bottom() - 1, r.w, 1), t.border);
        ui.wrap(
            PX,
            R::new(b.x + 6, y + 4, key - 12, h - 8),
            &item.key,
            t.text,
            usize::MAX,
        );
        ui.wrap(
            PX,
            R::new(b.x + key + 6, y + 4, col - 12, h - 8),
            &old,
            t.text_dim,
            usize::MAX,
        );
        ui.wrap(
            PX,
            R::new(b.x + key + col + 6, y + 4, col - 12, h - 8),
            &new,
            t.text,
            usize::MAX,
        );
        ui.zone(r, Act::Block, Cur::Default);
        y += h;
    }
    y
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let mut y = title(ui, b.x, b.y, b.w, "конфигурация");
    if !st.config_message.is_empty() {
        y = note(
            ui,
            R::new(b.x, y, b.w, 44),
            &st.config_message,
            t.text_dim,
            2,
        );
    }
    if let Some(session) = &st.config_test {
        y = note(
            ui,
            R::new(b.x, y, b.w, 44),
            "временная конфигурация активна. Настройки на диске не изменены.",
            t.warn,
            2,
        );
        y = buttons(ui, b, y, true, true);
        y = note(ui, R::new(b.x, y, b.w, 60), "пять минут, можно продлить до 15 минут. Панель теста остаётся видна даже после закрытия настроек.", t.text_dim, 3);
        draw_plan(ui, &session.plan, b, y, true);
        return;
    }
    if let Some(save) = st.config_path_mode {
        y = title(
            ui,
            b.x,
            y,
            b.w,
            if save {
                "экспорт конфигурации…"
            } else {
                "импорт конфигурации…"
            },
        );
        y = note(
            ui,
            R::new(b.x, y, b.w, 44),
            if save {
                "укажите абсолютный путь к новому файлу JSON. Существующие файлы не перезаписываются."
            } else {
                "укажите абсолютный путь к файлу JSON."
            },
            t.text_dim,
            2,
        );
        ui.field(
            R::new(b.x, y, b.w, 28),
            &st.config_path,
            "/path/to/config.json",
            st.field_focus == Some("config_path"),
            false,
            Act::Config("path-focus"),
        );
        button(
            ui,
            R::new(b.x, y + 40, 150, 28),
            "отменить",
            "close",
            Tone::Plain,
            true,
            "path-cancel",
        );
        button(
            ui,
            R::new(b.x + 158, y + 40, 180, 28),
            if save {
                "экспорт"
            } else {
                "импорт"
            },
            "save",
            Tone::Primary,
            !st.config_path.text.is_empty(),
            "path-submit",
        );
        return;
    }
    if let Some(plan) = &st.config_plan {
        y = title(ui, b.x, y, b.w, "проверка конфигурации");
        let file = R::new(b.x, y, b.w, 44);
        ui.cv.pxbox(file, &BoxStyle::new(t.surface, t.border));
        ui.cv.icon("folder", file.x + 10, file.cy() - 7, 2, t.red);
        ui.text_in(
            PX,
            R::new(file.x + 34, file.y + 4, file.w - 230, 36),
            &plan.filename,
            t.text,
        );
        button(
            ui,
            R::new(file.right() - 188, file.y + 8, 180, 28),
            "сменить файл…",
            "folder",
            Tone::Plain,
            !st.config_picker_busy,
            "import",
        );
        y += 54;
        y = note(
            ui,
            R::new(b.x, y, b.w, 20),
            "файл ещё не применён",
            t.text_faint,
            1,
        );
        y = buttons(ui, b, y, false, plan.can_apply() && !st.config_picker_busy);
        let end = draw_plan(ui, plan, b, y, false);
        if end > b.y + b.h - 42 {
            buttons(
                ui,
                b,
                end + 12,
                false,
                plan.can_apply() && !st.config_picker_busy,
            );
        }
        return;
    }
    y = note(
        ui,
        R::new(b.x, y, b.w, 44),
        "без локальных путей, секретов, команд и современной сетки виджетов.",
        t.text_dim,
        2,
    );
    let w = (b.w / 2 - 5).min(220);
    button(
        ui,
        R::new(b.x, y, w, 28),
        if st.config_picker_busy {
            "выбор файла…"
        } else {
            "импорт конфигурации…"
        },
        "folder",
        Tone::Primary,
        !st.config_picker_busy,
        "import",
    );
    button(
        ui,
        R::new(b.x + w + 8, y, w, 28),
        "экспорт конфигурации…",
        "save",
        Tone::Plain,
        !st.config_picker_busy,
        "export",
    );
    y = title(ui, b.x, y + 54, b.w, "текущая конфигурация");
    let r = R::new(b.x, y, b.w, 44);
    ui.cv.pxbox(r, &BoxStyle::new(t.surface, t.border));
    ui.cv.icon("gear", r.x + 10, r.cy() - 7, 2, t.red);
    ui.text_in(
        PX,
        R::new(r.x + 34, r.y + 4, r.w - 40, 20),
        "settings.json",
        t.text,
    );
    ui.text_in(
        PX,
        R::new(r.x + 34, r.y + 23, r.w - 40, 19),
        &format!("Hikari {}", env!("CARGO_PKG_VERSION")),
        t.text_dim,
    );
    // для тех, кто правит руками: файл открывается в редакторе, справка — hikari config
    ui.button(
        R::new(r.right() - 188, r.y + 8, 180, 28),
        "открыть в редакторе",
        "pen",
        Tone::Plain,
        false,
        true,
        Act::SCycle("open_config"),
    );
    y = note(ui, R::new(b.x, y+56,b.w,60), "импорт сначала проверяет файл. Тест временно меняет внешний вид; если не сохранить, настройки вернутся.", t.text_dim, 3);
    crate::backups::tab(ui, st, R::new(b.x, y + 8, b.w, b.h));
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
    ui.cv.pxbox(r, &BoxStyle::new(t.panel, t.red).bevel(true));
    ui.zone(r, Act::Block, Cur::Default);
    let rem = test.remaining();
    let sec = rem.as_secs() + u64::from(rem.subsec_nanos() > 0);
    // Small fixed label, a timer, then the four controls. The Settings gear
    // intentionally uses the same icon as the original shell.
    ui.cv.fill(R::new(8, h / 2 - 3, 6, 6), t.red);
    ui.text_in(PX, R::new(20, 4, 100, h - 8), "тест конф.", t.text);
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
