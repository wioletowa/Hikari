//! A temporary projection is never a source of persistent settings.
use crate::{
    app::*,
    config,
    config_plan::{self, ConfigPlan},
};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::{
    path::Path,
    time::{Duration, Instant},
};

const PERIOD: Duration = Duration::from_secs(300);
const LIMIT: Duration = Duration::from_secs(900);

pub struct TestSession {
    pub plan: ConfigPlan,
    pub keep_busy: bool,
    started: Instant,
    deadline: Instant,
    last_check: Instant,
}
impl TestSession {
    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }
    pub fn can_extend(&self) -> bool {
        !self.remaining().is_zero() && self.deadline < self.started + LIMIT
    }
    fn new(plan: ConfigPlan) -> Self {
        let now = Instant::now();
        Self {
            plan,
            keep_busy: false,
            started: now,
            deadline: now + PERIOD,
            last_check: now,
        }
    }
    fn extend(&mut self) -> bool {
        if !self.can_extend() {
            return false;
        }
        self.deadline = (self.deadline + PERIOD).min(self.started + LIMIT);
        true
    }
}
fn msg(ru: &str, en: &str) -> String {
    crate::i18n::select(ru, en).into()
}
fn conflict() -> String {
    msg(
        "настройки изменились, импортируйте заново",
        "settings changed; import again",
    )
}
impl App {
    pub fn config_import_path(&mut self, path: &Path) -> Result<(), String> {
        if self.st.editing {
            return Err(msg("завершите редактирование виджетов", "finish editing widgets"));
        }
        if self.st.config_test.is_some() {
            return Err(msg("тест уже идёт", "test already running"));
        }
        self.st.config_plan = None;
        self.dirty_panels();
        if self.st.set != self.set_saved {
            return Err(msg(
                "дождитесь сохранения текущих настроек",
                "wait for current settings to be saved",
            ));
        }
        if self.config_save_blocked {
            return Err(conflict());
        }
        let revision =
            config_plan::revision(&config::settings_path()).map_err(|e| e.to_string())?;
        if revision.is_none() {
            return Err(msg(
                "сначала сохраните текущие настройки",
                "save current settings first",
            ));
        }
        // External editor changes between selecting and reviewing must not be hidden.
        if let Some(bytes) = &revision {
            let Ok(serde_json::Value::Object(raw)) = config_plan::parse_unique(bytes) else {
                return Err(msg(
                    "текущие настройки повреждены",
                    "current settings are invalid",
                ));
            };
            if !config::Settings::problems(&raw).0.is_empty()
                || config::Settings::parse_disk(raw) != self.set_saved
            {
                return Err(conflict());
            }
        }
        let bytes = config_plan::read_bounded(path).map_err(|e| e.to_string())?;
        let mut plan = config_plan::plan(&bytes, &self.st.set, revision);
        plan.filename = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();
        self.st.config_plan = Some(Box::new(plan));
        self.st.config_message.clear();
        self.dirty_panels();
        Ok(())
    }
    pub fn config_export_path(&self, path: &Path) -> Result<(), String> {
        if self.st.editing {
            return Err(msg("завершите редактирование виджетов", "finish editing widgets"));
        }
        if self.st.config_test.is_some() {
            return Err(msg("завершите тест", "end the test first"));
        }
        // A new file, never replacing settings, a symlink, or a previously exported file.
        use std::io::Write;
        let parent = path
            .parent()
            .ok_or_else(|| msg("неверный путь", "invalid path"))?;
        let mut f = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(&config_plan::portable(&self.st.set))
            .map_err(|e| e.to_string())?;
        f.write_all(&bytes)
            .and_then(|_| f.write_all(b"\n"))
            .and_then(|_| f.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        f.persist_noclobber(path).map_err(|e| e.error.to_string())?;
        Ok(())
    }
    pub fn config_cancel_review(&mut self) {
        if self.st.config_test.is_none() {
            self.st.config_plan = None;
            self.st.config_message.clear();
            self.dirty_panels();
        }
    }
    fn config_can_begin(&self, p: &ConfigPlan) -> Result<(), String> {
        if !p.can_apply() {
            return Err(msg("нет допустимых изменений", "no valid changes"));
        }
        if self.st.locked
            || self.st.editing
            || self.st.photo.importing
            || self.st.bak_busy
            || self.st.upd.busy()
            || self.st.icons_job.is_some()
            || self.st.snap.is_some()
            || self.st.record.is_some()
            || self.st.annotate.is_some()
            || self.st.snap_wait
            || self.st.field_focus.is_some()
            || self.st.modal.is_some()
            || self.st.cut.busy
            || self.st.cut.refining
            || self.st.cut.run_job.is_some()
            || self.wall_job_path != self.wall_shown_path
            || self.config_save_blocked
        {
            return Err(msg(
                "завершите текущие операции",
                "finish current operations first",
            ));
        }
        if self.st.set != p.base
            || config_plan::revision(&config::settings_path()).map_err(|e| e.to_string())?
                != p.revision
        {
            return Err(conflict());
        }
        Ok(())
    }
    pub fn config_begin_test(&mut self) -> Result<(), String> {
        if self.st.config_test.is_some() {
            return Err(msg("тест уже идёт", "test already running"));
        }
        let plan = self
            .st
            .config_plan
            .clone()
            .ok_or_else(|| msg("сначала импортируйте файл", "import a file first"))?;
        self.config_can_begin(&plan)?;
        let out = self.focus_out();
        if out.is_empty() || self.output_size(&out).0 < 600 {
            return Err(msg(
                "нет места для управления тестом",
                "no room for test controls",
            ));
        }
        config_plan::backup_raw(&plan.revision).map_err(|e| e.to_string())?;
        self.close_popup_now();
        self.close_menu();
        self.close_settings();
        self.press = None;
        self.flow_config_test_boundary(true);
        self.st.set = plan.candidate.clone();
        self.st.config_plan = None;
        self.st.config_message.clear();
        self.st.config_test = Some(Box::new(TestSession::new(*plan)));
        self.config_visual_apply();
        let id = self.mk(
            SKind::ConfigTest,
            &out,
            Layer::Overlay,
            "hikari-config-test",
            Anchor::TOP,
            (600, 50),
            (40, 0, 0, 0),
            -1,
            KeyboardInteractivity::None,
        );
        let origin = ((self.output_size(&out).0 - 600) / 2, 40);
        if let Some(s) = self.surfs.get_mut(&id) {
            s.applied = origin;
            s.margin = origin;
        }
        if let Some(t) = self.st.config_test.as_mut() {
            let now = Instant::now();
            t.started = now;
            t.deadline = now + PERIOD;
            t.last_check = now;
        }
        self.dirty_all();
        Ok(())
    }
    fn config_remove_overlay(&mut self) {
        for id in self.find(&SKind::ConfigTest) {
            self.destroy(id)
        }
    }
    pub(crate) fn config_visual_apply(&mut self) {
        self.config_visual_theme();
        self.sync_bar_outputs();
        self.sync_bar();
        self.sync_widgets();
        self.sync_dock();
        self.desk_relayout();
        self.dirty_all();
    }
    pub fn config_end_test(&mut self) {
        self.config_finish(msg(
            "тест завершён, настройки восстановлены",
            "test ended; settings restored",
        ));
    }
    pub(crate) fn config_finish(&mut self, message: String) {
        let Some(session) = self.st.config_test.as_ref() else {
            return;
        };
        self.st.set = session.plan.base.clone();
        self.config_resume_revision = Some(session.plan.revision.clone());
        self.config_remove_overlay();
        self.press = None;
        self.close_popup_now();
        self.close_menu();
        // Restore the in-process theme and geometry; never invoke external settings effects.
        self.config_visual_apply();
        if let Some(session) = self.st.config_test.take() {
            self.st.config_plan = Some(Box::new(session.plan));
        }
        self.flow_config_test_boundary(false);
        self.st.config_message = message;
        self.dirty_panels();
    }
    pub fn config_extend_test(&mut self) -> Result<(), String> {
        if self
            .st
            .config_test
            .as_ref()
            .is_some_and(|t| t.remaining().is_zero())
        {
            self.config_finish(msg("время истекло", "test expired"));
            return Err(msg("время истекло", "test expired"));
        }
        let Some(t) = self.st.config_test.as_mut() else {
            return Err(msg("нет теста", "no active test"));
        };
        if !t.extend() {
            return Err(msg("достигнут предел времени", "time limit reached"));
        }
        self.dirty(&SKind::ConfigTest);
        self.dirty_panels();
        Ok(())
    }
    pub fn config_keep(&mut self) -> Result<(), String> {
        if self.st.config_test.is_none() {
            return Err(msg("нет теста", "no active test"));
        }
        self.config_commit()
    }
    pub fn config_apply_review(&mut self) -> Result<(), String> {
        if self.st.config_test.is_some() {
            return Err(msg("тест уже идёт", "test already running"));
        }
        self.config_commit()
    }
    fn config_commit(&mut self) -> Result<(), String> {
        if self
            .st
            .config_test
            .as_ref()
            .is_some_and(|t| t.remaining().is_zero())
        {
            self.config_finish(msg("время истекло", "test expired"));
            return Err(msg("время истекло", "test expired"));
        }
        let plan = if let Some(t) = &self.st.config_test {
            if self.st.locked || self.st.editing || self.st.set != t.plan.candidate {
                self.config_end_test();
                return Err(conflict());
            }
            t.plan.clone()
        } else {
            let p = self
                .st
                .config_plan
                .clone()
                .ok_or_else(|| msg("сначала импортируйте файл", "import a file first"))?;
            self.config_can_begin(&p)?;
            *p
        };
        let durable = match config_plan::commit(&config::settings_path(), &plan) {
            Ok(config_plan::CommitOutcome::Saved { durable }) => durable,
            Ok(config_plan::CommitOutcome::Busy) => {
                if let Some(t) = self.st.config_test.as_mut() {
                    t.keep_busy = true;
                }
                // Пока ничего не записано: оставляем проверенный план и срок теста как есть.
                return Err(msg(
                    "настройки заняты; повторите попытку",
                    "settings are busy; try again",
                ));
            }
            Err(e) => {
                // Commit may have completed before a directory sync error. Never overwrite it.
                self.config_finish(msg("сохранение не подтверждено", "save not confirmed"));
                self.config_save_blocked = true;
                self.st.config_plan = None;
                self.config_reload_external();
                return Err(e.to_string());
            }
        };
        self.st.config_test = None;
        self.config_resume_revision = None;
        self.config_remove_overlay();
        self.st.set = plan.candidate;
        self.set_saved = self.st.set.clone();
        self.set_mtime = config::settings_path()
            .metadata()
            .and_then(|m| m.modified())
            .ok();
        self.st.config_plan = None;
        self.st.config_message = if durable {
            msg("настройки сохранены", "configuration saved")
        } else {
            msg(
                "настройки сохранены; синхронизация диска не подтверждена",
                "configuration saved; disk durability unconfirmed",
            )
        };
        self.flow_config_test_boundary(false);
        self.config_visual_apply();
        Ok(())
    }
    /// Called only on an active preview; no additional idle checks or timers.
    pub(crate) fn config_tick(&mut self) {
        let Some(t) = self.st.config_test.as_mut() else {
            return;
        };
        if t.remaining().is_zero() {
            self.config_finish(msg(
                "время истекло, настройки восстановлены",
                "test expired; settings restored",
            ));
            return;
        }
        if self.st.set != t.plan.candidate {
            self.config_finish(msg(
                "настройки изменились, тест завершён",
                "settings changed; test ended",
            ));
            return;
        }
        if t.last_check.elapsed() >= Duration::from_secs(1) {
            t.last_check = Instant::now();
            if config_plan::revision(&config::settings_path()).ok() != Some(t.plan.revision.clone())
            {
                self.config_finish(conflict());
                self.config_save_blocked = true;
                self.st.config_plan = None;
                self.config_reload_external();
                return;
            }
            self.dirty(&SKind::ConfigTest);
            self.dirty_panels();
        }
    }
    pub(crate) fn config_reload_external(&mut self) {
        let path = config::settings_path();
        let Ok(Some(bytes)) = config_plan::revision(&path) else {
            return;
        };
        let Ok(serde_json::Value::Object(raw)) = config_plan::parse_unique(&bytes) else {
            return;
        };
        if !config::Settings::problems(&raw).0.is_empty() {
            return;
        }
        let set = config::Settings::from_disk(raw);
        if self.st.editing {
            self.widget_editor_abandon();
        }
        self.st.set = set.clone();
        self.set_saved = set;
        self.set_mtime = path.metadata().and_then(|m| m.modified()).ok();
        self.config_save_blocked = false;
        self.config_resume_revision = None;
        self.settings_changed();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deadline_extension_cap() {
        let p = config_plan::plan(b"{\"barGap\":16}", &config::Settings::default(), None);
        let mut t = TestSession::new(p);
        assert!(t.remaining() <= PERIOD);
        assert!(t.extend());
        assert!(t.extend());
        assert!(!t.extend());
        t.deadline = Instant::now();
        assert!(!t.extend());
    }
}
