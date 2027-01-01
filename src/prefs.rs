// Применение настроек: любое изменение (панель, правка settings.json руками, CLI) пересобирает
// тему и шрифты, перекрашивает выбранные программы (recolor.rs), перезапускает процессы шелла.

use crate::app::*;
use crate::config::{self, Settings};
use crate::font::Fonts;

impl App {
    // ── настройки ───────────────────────────────────────────────────────────
    pub fn settings_changed(&mut self) {
        if self.st.config_test.is_some() {
            self.config_visual_apply();
            return;
        }
        self.reply_check();
        self.record_forget_if_disabled();
        self.notif_hide_muted();
        self.fxprev_changed();
        self.config_visual_theme();
        self.icons_sync();
        self.write_palette();
        self.side_sync();
        self.sync_wall();
        self.apply_cut(false);
        self.setup_idle();
        self.sync_bar_outputs();
        self.sync_widgets();
        self.sync_atmo();
        self.sync_snow();
        self.smart_pause_sync();
        self.sound_sync();
        self.sync_desk();
        self.sync_dock();
        self.sync_bar();
        self.cursor_sync();
        self.peek_sync();
        self.sync_notifs();
        self.dirty_all();
    }

    pub(crate) fn config_visual_theme(&mut self) {
        let s = &self.st.set;
        crate::i18n::set(&s.lang);
        hikari_px::time::set_12h(s.clock_12h);
        if s.font_shell != self.res.font {
            self.res.font = s.font_shell.clone();
            self.res.fonts = Fonts::with(&self.res.font);
        }
        let wf = if s.font_widgets.is_empty() {
            s.font_shell.clone()
        } else {
            s.font_widgets.clone()
        };
        if wf != self.res.wfont {
            self.res.wfonts = Fonts::with(&wf);
            self.res.wfont = wf;
        }
        self.res.fonts.set_ui_size(s.font_size);
        self.res.wfonts.set_ui_size(s.font_size);
        if s.matugen {
            self.st.mat.refresh(&crate::matugen::path());
        }
        self.st.t = self.st.mat.theme(s).apply();
        // набор значков системы сменился — собрать заново
        let iset = crate::icontheme::source_theme(&s.icon_theme_prev);
        if iset != self.res.iset {
            self.res.icons = crate::icons::Icons::new(&iset);
            self.res.iset = iset;
        }
        self.res
            .icons
            .set_ramp(self.st.t.icon_ramp());
        self.res
            .icons
            .set_look(&s.icon_style, self.st.mat.seed(s), s.light);
    }

    /// тема курсора сменилась — разослать по системе (в нити: gsettings, flatpak). Размер тронули,
    /// а тему ещё не выбирали — берётся та, что стоит
    fn cursor_sync(&mut self) {
        let first = self.cursor_applied.is_none();
        let cur = self
            .cursor_applied
            .get_or_insert_with(crate::cursor::current)
            .clone();
        let s = &mut self.st.set;
        // тема не выбрана: размер в настройках — тот, что стоит (стрелки шагают от него)
        if first && s.cursor_theme.is_empty() {
            s.cursor_size = cur.1;
        }
        if s.cursor_theme.is_empty() {
            if s.cursor_size == cur.1 || cur.0.is_empty() {
                return;
            }
            s.cursor_theme = cur.0.clone();
        }
        let want = (s.cursor_theme.clone(), s.cursor_size);
        if want == cur {
            return;
        }
        self.cursor_applied = Some(want.clone());
        crate::cursor::apply_bg(want.0, want.1);
    }

    /// умная пауза (smartpause.rs) — по настройкам: при старте и при каждой их правке
    pub fn smart_pause_sync(&self) {
        let s = &self.st.set;
        let cfg = crate::smartpause::Cfg {
            on: s.smart_pause,
            delay: std::time::Duration::from_secs_f32(s.smart_pause_delay.clamp(0.0, 5.0)),
        };
        crate::smartpause::sync(cfg, &self.tx);
    }

    /// записать настройки сейчас (перед перезапуском), даже посреди перетаскивания
    pub fn save_now(&mut self) -> std::io::Result<()> {
        if self.st.config_test.is_some() {
            return Ok(());
        }
        if self.config_save_blocked {
            return Err(std::io::Error::other("external configuration conflict"));
        }
        if let Some(revision) = self.config_resume_revision.take() {
            if crate::config_plan::revision(&config::settings_path()).ok() != Some(revision) {
                self.config_save_blocked = true;
                self.st.config_plan = None;
                self.config_reload_external();
                if self.config_save_blocked {
                    return Err(std::io::Error::other("external configuration conflict"));
                }
                return Ok(());
            }
        }
        if self.st.set == self.set_saved && self.set_mtime.is_some() && !self.st.photo.has_removals() {
            self.save_failed = None;
            return Ok(());
        }
        let result = self.commit_settings();
        if let Err(e) = &result {
            if self.save_failed.is_none() {
                hikari_px::logln!("hikari: {e}");
                self.toast_note("не вышло", &e.to_string());
            }
            self.save_failed = Some(std::time::Instant::now());
        }
        result
    }

    fn commit_settings(&mut self) -> std::io::Result<()> {
        if self.st.config_test.is_some() {
            return Ok(());
        }
        if self.config_save_blocked {
            return Err(std::io::Error::other("external configuration conflict"));
        }
        // Explicit save (restart, backup, theme) must not commit an editor draft.
        let draft = self.st.editing.then(|| crate::widget_editor::history::Contents::read(&self.st.set));
        let cleaned = draft.as_ref().map(|_| {
            let mut s = self.st.set.clone();
            s.widgets.clone_from(&self.set_saved.widgets);
            s.widget_grid.clone_from(&self.set_saved.widget_grid);
            s
        });
        let guard = if draft.is_some() { config::settings_try_lock()? } else { config::settings_lock()? };
        let path = config::settings_path();
        let file = config::current_object()?;
        let merged = if let Some(cleaned) = cleaned.as_ref() {
            let disk = Settings::from_disk(file.clone());
            let merged = merge_settings(&self.set_saved, cleaned, file.clone());
            hikari_px::time::set_12h(self.st.set.clock_12h);
            let merged = merged?;
            if merged != disk {
                let text = crate::widget_editor::history::render_settings_delta(file, &disk, &merged)?;
                config::write_atomic(&path, &text)?;
            }
            merged
        } else {
            let merged = merge_settings(&self.set_saved, &self.st.set, file)?;
            // объявленное в nix здесь не меняется: значение возвращается сразу, а не после перезапуска
            let fixed = merged.with_declared();
            if fixed.is_some() {
                self.toast_note("задано в nix", "меняется в конфиге системы, а не здесь");
            }
            let merged = fixed.unwrap_or(merged);
            config::write_atomic(&path, &merged.to_json())?;
            merged
        };
        self.set_mtime = path.metadata().ok().and_then(|m| m.modified().ok());
        if draft.is_none() {
            self.st.photo.finalize_removals(&merged);
        }
        drop(guard);
        self.save_failed = None;
        self.set_saved = merged.clone();
        let mut visible = merged;
        if let Some(draft) = draft { draft.install(&mut visible); }
        if visible != self.st.set {
            self.st.set = visible;
            self.settings_changed();
        }
        Ok(())
    }

    // Finish atomically, without blocking the input loop if another process owns the lock.
    // Failed writes leave the editor/history untouched and never delete any photo.
    pub(crate) fn widget_save_transaction(
        &mut self, base: &crate::widget_editor::history::Contents, photo_removals: &[String],
    ) -> std::io::Result<()> {
        use crate::widget_editor::history::{self, Contents};
        self.widget_storage_available()?;
        let _guard = config::settings_try_lock().map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock {
                std::io::Error::other("Настройки заняты. Нажмите «готово» ещё раз.")
            } else { e }
        })?;
        let path = config::settings_path();
        // Recheck the post-preview revision while holding the same lock as Keep.
        self.validate_widget_resume()?;
        let file = config::current_object()?;
        let file_before = file.clone();
        let disk_before = Settings::from_disk(file.clone());
        let mut other = self.st.set.clone();
        other.widgets.clone_from(&self.set_saved.widgets);
        other.widget_grid.clone_from(&self.set_saved.widget_grid);
        let merged = merge_settings(&self.set_saved, &other, file);
        hikari_px::time::set_12h(self.st.set.clock_12h);
        let mut merged = merged?;
        history::merge_into(base, &Contents::read(&self.st.set), &mut merged)?;
        if merged != disk_before {
            let text = history::render_settings_delta(file_before, &disk_before, &merged)?;
            config::write_atomic(&path, &text)?;
        }
        self.set_mtime = path.metadata().ok().and_then(|m| m.modified().ok());
        self.config_resume_revision = None;
        self.st.widget_editor.release_committed_history();
        self.st.photo.mark_removal(photo_removals);
        self.st.photo.finalize_removals(&merged);
        self.save_failed = None;
        self.set_saved = merged.clone();
        self.st.set = merged;
        Ok(())
    }

    fn widget_storage_available(&self) -> std::io::Result<()> {
        if self.st.config_test.is_some() || self.config_save_blocked {
            return Err(std::io::Error::other("Завершите тест или перечитайте настройки"));
        }
        Ok(())
    }

    fn validate_widget_resume(&self) -> std::io::Result<()> {
        if let Some(expected) = &self.config_resume_revision {
            if &crate::config_plan::revision(&config::settings_path())? != expected {
                return Err(std::io::Error::other("Настройки изменились после теста; перечитайте их"));
            }
        }
        Ok(())
    }

    pub(crate) fn widget_prepare_persisted_baseline(&mut self) -> std::io::Result<()> {
        use crate::widget_editor::history::Contents;
        self.widget_storage_available()?;
        self.validate_widget_resume()?;
        if self.st.set.widgets != self.set_saved.widgets
            || self.st.set.widget_grid != self.set_saved.widget_grid
        {
            self.widget_save_transaction(&Contents::read(&self.set_saved), &[])?;
            self.settings_changed();
        }
        Ok(())
    }

    pub(crate) fn save_settings_if_changed(&mut self) {
        if !self.config_save_blocked
            && !self.st.editing
            && !self.st.bak_busy
            && self.press.is_none()
            && !self.save_failed.is_some_and(|t| t.elapsed().as_secs() < 2)
        {
            let _ = self.save_now();
        }
    }

    pub(crate) fn check_settings_file(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        if self.config_save_blocked {
            self.config_reload_external();
            return;
        }
        if self.st.set.matugen && self.st.mat.refresh(&crate::matugen::path()) {
            self.settings_changed();
        }
        if self.st.editing || self.st.bak_busy || self.st.set != self.set_saved || self.press.is_some() {
            return;
        }
        let m = config::settings_path()
            .metadata()
            .and_then(|m| m.modified())
            .ok();
        let declared = config::declared_stamp();
        if m != self.set_mtime || declared != self.set_declared {
            let Ok(s) = Settings::read() else { return };
            self.set_mtime = m;
            self.set_declared = declared;
            if s != self.st.set {
                self.set_saved = s.clone();
                self.st.set = s;
                self.settings_changed();
            }
        }
    }

    /// палитра или список программ сменились — перекрасить их в нити (запись файлов, gsettings)
    pub fn write_palette(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        // цвета и так от Matugen: звать его отсюда — пойти по кругу
        let mut apps = self.st.set.theme_apps.clone();
        apps.retain(|a| a != "matugen" || !self.st.set.matugen);
        let key = format!(
            "{}|{:?}|{}",
            self.st.t.palette_json(), apps, self.res.iset
        );
        if key == self.palette_written {
            return;
        }
        self.palette_written = key;
        let (p, apps, source) = (
            crate::recolor::Pal::of(&self.st.t),
            apps,
            self.res.iset.clone(),
        );
        // по одной перекраске за раз, и только последняя: две быстрые смены (тема, потом акцент из
        // обоев) иначе гонятся, и gsettings мог остаться за прошлой
        static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        static RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let gen = GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _one = RUN.lock();
            if GEN.load(std::sync::atomic::Ordering::SeqCst) == gen {
                let changed = crate::recolor::apply(&p, &apps, &source);
                // значки папок перекрашены на диске: свой кеш значков (стол, док) — заново
                if changed {
                    let _ = tx.send(crate::app::Msg::IconsRecolored);
                }
            }
        });
    }

    /// ползунок настроек: значение в настройки, всё зависящее — следом
    pub fn slider_set(&mut self, key: &str, v: f32) {
        if self.style_slide(key, v) {
            return;
        }
        let preview = self.notif_edit_capture(key == "notif_timeout");
        if crate::fxset::get_f32(self.st.set.fx_for(&self.st.fx_edit_out), key).is_some() {
            crate::fxset::set_f32(self.st.set.fx_for_mut(&self.st.fx_edit_out), key, v);
        } else {
            crate::prefs::settings_set_f32(&mut self.st.set, key, v);
        }
        if key == "font_size" {
            // Меняются только метрики текста. Не перезапускать обработку обоев при перетаскивании.
            let size = self.st.set.font_size;
            self.res.fonts.set_ui_size(size);
            self.res.wfonts.set_ui_size(size);
            self.dirty_all();
        } else {
            self.settings_changed();
            // край маски: перечитать вырезку из кэша с новой обработкой, без нейросети
            #[cfg(feature = "weather")]
            if key.starts_with("cut_") {
                self.cut_refine();
            }
        }
        self.notif_edit_finished(preview);
        // только OSD переякоривается: уже видимые уведомления остаются в своей ленте
        if key == "osd_offset" {
            self.renew_notif(SKind::Osd);
        }
    }

    /// процессы при шелле: ночной свет — по настройкам
    pub fn side_sync(&mut self) {
        self.night_sync();
    }
}

/// ползунки настроек (SSlider): число в поле Settings по ключу и обратно
pub fn settings_set_f32(s: &mut Settings, key: &str, v: f32) {
    if crate::fxset::set_f32(&mut s.fx, key, v) {
        return;
    }
    match key {
        "font_size" => s.font_size = (v.round() as u16).clamp(12, 20),
        "cut_edge" => s.cut_edge = v.round().clamp(-6.0, 6.0),
        "cut_soft" => s.cut_soft = v.round().clamp(0.0, 6.0),
        "tint" => s.tint = (v * 10.0).round() / 10.0,
        "glass" => s.glass = (v * 100.0).round() / 100.0,
        "lift" => s.lift = (v * 100.0).round() / 100.0,
        "inner" => s.inner = (v * 100.0).round() / 100.0,
        "dim" => s.dim = (v * 100.0).round() / 100.0,
        "anim_speed" => s.anim_speed = (v * 10.0).round() / 10.0,
        "dock_size" => s.dock_size = ((v / 4.0).round() * 4.0) as i32,
        "dock_magnify_size" => s.dock_magnify_size = ((v / 4.0).round() * 4.0) as i32,
        "dock_opacity" => s.dock_opacity = (v * 20.0).round() / 20.0,
        "dock_radius" => s.dock_radius = v.round() as i32,
        "dock_gap" => s.dock_gap = v.round() as i32,
        "dock_pad" => s.dock_pad = v.round() as i32,
        "dock_margin" => s.dock_margin = v.round() as i32,
        "lock_after" => s.lock_after = v.round() as u32,
        "smart_pause_delay" => s.smart_pause_delay = (v * 10.0).round() / 10.0,
        "clip_opacity" => s.clip_opacity = (v * 20.0).round() / 20.0,
        "screen_off_after" => s.screen_off_after = v.round() as u32,
        "notif_timeout" => s.notif_timeout = v.round().max(2.0) as u32,
        "osd_time" => s.osd_time = (v * 2.0).round() / 2.0,
        "wall_fade_time" => s.wall_fade_time = (v * 10.0).round() / 10.0,
        "task_width" => s.task_width = (v / 10.0).round() as i32 * 10,
        "wall_dim" => s.wall_dim = (v * 20.0).round() / 20.0,
        "upd_threads" => s.upd_threads = (v.round() as u8).clamp(1, 3),
        // числа со стрелками (config::NUMS) — и ползунком: с тем же шагом и пределами
        k => {
            if let Some(&(_, lo, hi, step)) = crate::config::NUMS.iter().find(|n| n.0 == k) {
                let want = ((v / step as f32).round() as i32 * step).clamp(lo, hi);
                let d = (want - s.num(k)) / step.max(1);
                s.step_num(k, d);
            }
        }
    }
}

pub fn settings_get_f32(s: &Settings, key: &str) -> f32 {
    if let Some(v) = crate::fxset::get_f32(&s.fx, key) {
        return v;
    }
    match key {
        "font_size" => s.font_size as f32,
        "cut_edge" => s.cut_edge,
        "cut_soft" => s.cut_soft,
        "tint" => s.tint,
        "glass" => s.glass,
        "lift" => s.lift,
        "inner" => s.inner,
        "dim" => s.dim,
        "anim_speed" => s.anim_speed,
        "dock_size" => s.dock_size as f32,
        "dock_magnify_size" => s.dock_magnify_size as f32,
        "dock_opacity" => s.dock_opacity,
        "dock_radius" => s.dock_radius as f32,
        "dock_gap" => s.dock_gap as f32,
        "dock_pad" => s.dock_pad as f32,
        "dock_margin" => s.dock_margin as f32,
        "lock_after" => s.lock_after as f32,
        "smart_pause_delay" => s.smart_pause_delay,
        "clip_opacity" => s.clip_opacity,
        "screen_off_after" => s.screen_off_after as f32,
        "notif_timeout" => s.notif_timeout as f32,
        "osd_time" => s.osd_time,
        "wall_fade_time" => s.wall_fade_time,
        "task_width" => s.task_width as f32,
        "wall_dim" => s.wall_dim,
        "upd_threads" => s.upd_threads as f32,
        k => s.num(k) as f32,
    }
}

/// После записи в стороннем редакторе перемещение одной плитки не должно
/// возвращать чужой размер сетки или перетирать координаты другого виджета.
fn merge_widget_grid(
    base: Option<&serde_json::Value>,
    mine: &serde_json::Value,
    disk: Option<&serde_json::Value>,
) -> serde_json::Value {
    use serde_json::Value;
    let (Some(m), Some(d)) = (mine.as_object(), disk.and_then(Value::as_object)) else {
        return mine.clone();
    };
    let b = base.and_then(Value::as_object);
    let version =
        |o: &serde_json::Map<String, Value>| o.get("version").and_then(Value::as_u64).unwrap_or(1);
    if version(d) != 1 || version(m) != 1 {
        return Value::Object(d.clone());
    }
    let mut result = d.clone();
    if b.and_then(|o| o.get("preset")) != m.get("preset")
        && (b.is_some() || !d.contains_key("preset"))
    {
        if let Some(p) = m.get("preset") {
            result.insert("preset".into(), p.clone());
        }
    }
    for key in ["entries", "legacy"] {
        let before = b.and_then(|o| o.get(key)).and_then(Value::as_object);
        let after = m.get(key).and_then(Value::as_object);
        if before == after {
            continue;
        }
        let mut map = d
            .get(key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(before) = before {
            map.retain(|id, _| {
                !before.contains_key(id) || after.is_some_and(|a| a.contains_key(id))
            });
        }
        for (id, value) in after.into_iter().flatten() {
            if before.and_then(|o| o.get(id)) != Some(value)
                && (before.is_some() || !map.contains_key(id))
            {
                map.insert(id.clone(), value.clone());
            }
        }
        result.insert(key.into(), Value::Object(map));
    }
    Value::Object(result)
}

/// К актуальному файлу применяем только локальные изменения.
fn merge_settings(
    base: &Settings,
    mine: &Settings,
    mut file: serde_json::Map<String, serde_json::Value>,
) -> std::io::Result<Settings> {
    // Сравниваем уже прочитанные виджеты: JSON на диске пишет f32 коротко
    // (0.7), to_value расширяет его до f64. Пропущенные поля и старые
    // координаты также нормализуются при загрузке, а не означают замену темы.
    let disk_widgets_replaced = base.widget_grid != mine.widget_grid
        && file.contains_key("widgets")
        && file
            .get("widgetGrid")
            .and_then(|g| g.get("entries"))
            .and_then(serde_json::Value::as_object)
            .is_none_or(|entries| entries.is_empty())
        && Settings::from_disk(file.clone()).widgets != base.widgets;
    let base = serde_json::to_value(base)?;
    if let serde_json::Value::Object(mem) = serde_json::to_value(mine)? {
        for (k, v) in mem {
            if base.get(&k) != Some(&v) {
                if k == "widgetGrid" {
                    // Применили тему с другим списком в параллельном процессе:
                    // старая раскладка не должна вернуться по совпавшим ID.
                    let disk = file.get(&k);
                    if disk_widgets_replaced {
                        continue;
                    }
                    let grid = merge_widget_grid(base.get(&k), &v, disk);
                    file.insert(k, grid);
                } else {
                    file.insert(k, v);
                }
            }
        }
    }
    Ok(Settings::from_disk(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clearing_last_notification_rule_persists() {
        let mut base = Settings::default();
        base.notif_history_only.insert("desktop:a".into(), "A".into());
        let mut mine = base.clone();
        mine.notif_history_only.clear();
        let file = serde_json::to_value(&base).unwrap().as_object().unwrap().clone();
        assert!(merge_settings(&base, &mine, file).unwrap().notif_history_only.is_empty());
    }

    #[test]
    fn grid_edits_merge_by_widget_id() {
        use serde_json::json;
        let base = json!({"version":1,"preset":"10x5","entries":{"1":"a","2":"b"}});
        let mine = json!({"version":1,"preset":"10x5","entries":{"1":"a2","2":"b"}});
        let disk = json!({"version":1,"preset":"8x4","entries":{"1":"a","2":"b2","3":"new"}});
        let got = merge_widget_grid(Some(&base), &mine, Some(&disk));
        assert_eq!(
            got,
            json!({"version":1,"preset":"8x4","entries":{"1":"a2","2":"b2","3":"new"}})
        );
    }
    fn seed_grid(base: &Settings) -> Settings {
        use crate::widget_layout::{seed_widgets, Grid, Preset};
        let mut mine = base.clone();
        let size = (1280, 720);
        let work = crate::gfx::R::new(0, 32, 1280, 688);
        let grid = Grid::new(Preset::Medium, size, work).unwrap();
        assert!(seed_widgets(&mut mine, "eDP-1", &grid, &[]));
        mine
    }

    #[test]
    fn canonical_disk_f32_does_not_cancel_grid_migration_or_drag() {
        use crate::widget_layout::{Layout, Position, Span};
        let config = Settings {
            widgets: vec![
                crate::config::Widget::new(1, "notes"),
                crate::config::Widget::new(2, "cal"),
            ],
            widget_grid: Some(Layout::default()),
            ..Settings::default()
        };
        let disk = serde_json::from_str::<serde_json::Map<_, _>>(&config.to_json()).unwrap();
        let base = Settings::from_disk(disk.clone());
        assert_eq!(base.widgets[0].volume, 0.7);

        let mine = seed_grid(&base);
        let merged = merge_settings(&base, &mine, disk).unwrap();
        assert_eq!(merged.widget_grid, mine.widget_grid);
        assert_eq!(
            merged
                .widget_grid
                .as_ref()
                .unwrap()
                .legacy
                .keys()
                .copied()
                .collect::<Vec<_>>(),
            vec![1, 2]
        );

        let mut moved = merged.clone();
        moved.widget_grid.as_mut().unwrap().apply(
            1,
            "eDP-1",
            Span::new(2, 2),
            Position::Grid {
                col: 3,
                row: 1,
                cols: 10,
                rows: 5,
            },
        );
        let disk = serde_json::from_str(&merged.to_json()).unwrap();
        let saved = merge_settings(&merged, &moved, disk).unwrap();
        let reloaded = Settings::from_disk(serde_json::from_str(&saved.to_json()).unwrap());
        assert_eq!(reloaded.widget_grid, moved.widget_grid);
    }

    #[test]
    fn partial_legacy_widget_is_normalized_before_merging_grid() {
        let disk = serde_json::from_str::<serde_json::Map<_, _>>(
            r#"{"fxV":2,"widgetsV":0,"widgets":[{"id":11,"kind":"cal","x":60,"y":70}]}"#,
        )
        .unwrap();
        let base = Settings::from_disk(disk.clone());
        assert_eq!(base.widgets[0].y, 70 + crate::widgets::RISE);
        assert_eq!(base.widgets[0].volume, 0.7);
        let mine = seed_grid(&base);
        let merged = merge_settings(&base, &mine, disk).unwrap();
        assert_eq!(merged.widgets, base.widgets);
        assert_eq!(merged.widget_grid, mine.widget_grid);
        assert!(merged.widget_grid.unwrap().entries.contains_key(&11));
    }

    #[test]
    fn concurrent_theme_replacement_does_not_reuse_stale_placement_by_id() {
        use crate::widget_layout::{Layout, Preset};
        let base = Settings {
            widgets: vec![crate::config::Widget::new(1, "graph")],
            ..Settings::default()
        };
        let mine = seed_grid(&base);
        let mut disk = base.clone();
        disk.widgets[0] = crate::config::Widget::new(1, "notes");
        disk.widget_grid = Some(Layout {
            preset: Preset::Large,
            ..Layout::default()
        });
        let file = serde_json::from_str(&disk.to_json()).unwrap();
        let merged = merge_settings(&base, &mine, file).unwrap();
        assert_eq!(merged.widgets, disk.widgets);
        assert_eq!(merged.widget_grid, disk.widget_grid);

        // После принятия новой темы раскладка её виджетов сохраняется уже штатно.
        let new_layout = seed_grid(&merged);
        let file = serde_json::from_str(&disk.to_json()).unwrap();
        let reseeded = merge_settings(&merged, &new_layout, file).unwrap();
        assert_eq!(reseeded.widget_grid, new_layout.widget_grid);
        assert!(reseeded.widget_grid.unwrap().entries.contains_key(&1));
    }

    #[test]
    fn independent_edits_survive() {
        let base = Settings::default();
        let mut local = base.clone();
        local.dock = !base.dock;
        let mut disk = base.clone();
        disk.light = !base.light;
        let merged = merge_settings(
            &base,
            &local,
            serde_json::from_str(&disk.to_json()).unwrap(),
        )
        .unwrap();
        assert_eq!(merged.light, disk.light);
        assert_eq!(merged.dock, local.dock);
    }
}
