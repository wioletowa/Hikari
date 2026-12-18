// Применение настроек: любое изменение (панель, правка settings.json руками, CLI) пересобирает
// тему и шрифты, перекрашивает выбранные программы (recolor.rs), перезапускает процессы шелла.

use crate::app::*;
use crate::config::{self, Settings};
use crate::font::Fonts;
use crate::theme::Theme;

impl App {
    // ── настройки ───────────────────────────────────────────────────────────
    pub fn settings_changed(&mut self) {
        if self.st.config_test.is_some() {
            self.config_visual_apply();
            return;
        }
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
        self.sync_desk();
        self.sync_dock();
        self.sync_bar();
        self.cursor_sync();
        self.peek_sync();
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
        self.st.t = Theme::new(
            s.accent_rgb(),
            s.tint,
            s.glass_v(),
            s.lift,
            s.inner,
            s.light,
        )
        .with_accent2(s.accent2_rgb())
        .apply();
        hikari_px::gfx::set_reveal(hikari_px::gfx::Reveal::from_id(&s.reveal), s.reveal_grain);
        // набор значков системы сменился — собрать заново
        let iset = crate::icontheme::source_theme(&s.icon_theme_prev);
        if iset != self.res.iset {
            self.res.icons = crate::icons::Icons::new(&iset);
            self.res.iset = iset;
        }
        self.res
            .icons
            .set_style(self.st.t.icon_ramp(), s.icon_pixel, s.icon_tint);
        self.res
            .icons
            .set_look(&s.icon_style, s.accent_rgb(), s.light);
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
        if self.st.set == self.set_saved && self.set_mtime.is_some() {
            self.save_failed = None;
            return Ok(());
        }
        let result = self.commit_settings();
        if let Err(e) = &result {
            if self.save_failed.is_none() {
                eprintln!("hikari: {e}");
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
        let guard = config::settings_lock()?;
        let path = config::settings_path();
        let file = config::current_object()?;
        let merged = merge_settings(&self.set_saved, &self.st.set, file)?;
        config::write_atomic(&path, &merged.to_json())?;
        self.set_mtime = path.metadata()?.modified().ok();
        drop(guard);
        self.save_failed = None;
        self.set_saved = merged.clone();
        if merged != self.st.set {
            self.st.set = merged;
            self.settings_changed();
        }
        Ok(())
    }

    pub(crate) fn save_settings_if_changed(&mut self) {
        if !self.config_save_blocked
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
        if self.st.bak_busy || self.st.set != self.set_saved || self.press.is_some() {
            return;
        }
        let m = config::settings_path()
            .metadata()
            .and_then(|m| m.modified())
            .ok();
        if m != self.set_mtime {
            let Ok(s) = Settings::read() else { return };
            self.set_mtime = m;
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
        let key = format!("{}|{:?}", self.st.t.palette_json(), self.st.set.theme_apps);
        if key == self.palette_written {
            return;
        }
        self.palette_written = key;
        let (p, apps) = (
            crate::recolor::Pal::of(&self.st.t),
            self.st.set.theme_apps.clone(),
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
                crate::recolor::apply(&p, &apps);
                // значки папок перекрашены на диске: свой кеш значков (стол, док) — заново
                if apps.iter().any(|a| a == "icons") {
                    let _ = tx.send(crate::app::Msg::IconsRecolored);
                }
            }
        });
    }

    /// ползунок настроек: значение в настройки, всё зависящее — следом
    pub fn slider_set(&mut self, key: &str, v: f32) {
        crate::prefs::settings_set_f32(&mut self.st.set, key, v);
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
    }

    /// процессы при шелле: ночной свет — по настройкам
    pub fn side_sync(&mut self) {
        self.night_sync();
    }
}

/// ползунки настроек (SSlider): число в поле Settings по ключу и обратно
pub fn settings_set_f32(s: &mut Settings, key: &str, v: f32) {
    if crate::fxset::set_f32(s, key, v) {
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
        "ovm_gap" => s.ovm_gap = ((v / 2.0).round() * 2.0) as i32,
        "lock_after" => s.lock_after = v.round() as u32,
        "smart_pause_delay" => s.smart_pause_delay = (v * 10.0).round() / 10.0,
        "clip_opacity" => s.clip_opacity = (v * 20.0).round() / 20.0,
        "screen_off_after" => s.screen_off_after = v.round() as u32,
        "notif_timeout" => s.notif_timeout = v.round().max(2.0) as u32,
        "osd_time" => s.osd_time = (v * 2.0).round() / 2.0,
        "wall_fade_time" => s.wall_fade_time = (v * 10.0).round() / 10.0,
        "task_width" => s.task_width = (v / 10.0).round() as i32 * 10,
        "wall_pixel" => s.wall_pixel = v.round().max(1.0) as i32,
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
    if let Some(v) = crate::fxset::get_f32(s, key) {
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
        "ovm_gap" => s.ovm_gap as f32,
        "lock_after" => s.lock_after as f32,
        "smart_pause_delay" => s.smart_pause_delay,
        "clip_opacity" => s.clip_opacity,
        "screen_off_after" => s.screen_off_after as f32,
        "notif_timeout" => s.notif_timeout as f32,
        "osd_time" => s.osd_time,
        "wall_fade_time" => s.wall_fade_time,
        "task_width" => s.task_width as f32,
        "wall_pixel" => s.wall_pixel as f32,
        "wall_dim" => s.wall_dim,
        "upd_threads" => s.upd_threads as f32,
        k => s.num(k) as f32,
    }
}

/// К актуальному файлу применяем только локальные изменения.
fn merge_settings(
    base: &Settings,
    mine: &Settings,
    mut file: serde_json::Map<String, serde_json::Value>,
) -> std::io::Result<Settings> {
    let base = serde_json::to_value(base)?;
    if let serde_json::Value::Object(mem) = serde_json::to_value(mine)? {
        for (k, v) in mem {
            if base.get(&k) != Some(&v) {
                file.insert(k, v);
            }
        }
    }
    Ok(Settings::from_disk(file))
}

#[cfg(test)]
mod tests {
    use super::*;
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
