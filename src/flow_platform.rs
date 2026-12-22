//! Автоматизация в шелле: шаг правил, наложение действий «на это время» поверх настроек
//! (настройки не переписываются) и выполнение действий «один раз».
use crate::app::{App, SKind, State};
use crate::flow::{Hold, Once};
use crate::flow_power::{Profile, Status as PowerStatus};
use crate::flow_when::Cond;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Platform {
    pub(crate) hide_bar: bool,
    pub(crate) hide_dock: bool,
    pub(crate) quiet: bool,
    pub(crate) hide_photos: bool,
    pub(crate) pause_wallpaper: bool,
    pub(crate) disable_animations: bool,
    pub(crate) night_light: bool,
    pub(crate) show_vinyl: bool,
    pub(crate) power_profile: Option<Profile>,
    power_status: PowerStatus,
    volume: Option<u8>,
    brightness: Option<u8>,
    volume_status: Option<&'static str>,
    brightness_status: Option<&'static str>,
}

impl Platform {
    /// Несколько правил сразу: флаги складываются, громкость и яркость — самая тихая.
    fn from_holds<'a>(holds: impl IntoIterator<Item = &'a Hold>) -> Self {
        let mut p = Self::default();
        let (mut saver, mut performance) = (false, false);
        for h in holds {
            match h {
                Hold::Volume { pct } => p.volume = Some(p.volume.map_or(*pct, |v| v.min(*pct))),
                Hold::Brightness { pct } => p.brightness = Some(p.brightness.map_or(*pct, |v| v.min(*pct))),
                Hold::HideBar => p.hide_bar = true,
                Hold::HideDock => p.hide_dock = true,
                Hold::Quiet => p.quiet = true,
                Hold::HidePhotos => p.hide_photos = true,
                Hold::PauseWallpaper => p.pause_wallpaper = true,
                Hold::NoAnimations => p.disable_animations = true,
                Hold::NightLight => p.night_light = true,
                Hold::ShowVinyl => p.show_vinyl = true,
                Hold::PowerSaver => saver = true,
                Hold::Performance => performance = true,
            }
        }
        p.power_profile = Profile::winner(saver, performance);
        p
    }

    /// Сообщения устройств (громкость, яркость, профиль питания) для строки правила.
    pub(crate) fn device_note(&self, hold: &Hold) -> Option<&'static str> {
        match hold {
            Hold::Volume { .. } => self.volume_status,
            Hold::Brightness { .. } => self.brightness_status,
            Hold::PowerSaver | Hold::Performance => self.power_status.message(),
            _ => None,
        }
    }
}

/// Почему действие сейчас не выполнится (нужна настройка или устройство); None — всё есть.
pub(crate) fn unavailable(st: &State, hold: &Hold) -> Option<&'static str> {
    match hold {
        Hold::Brightness { pct } => crate::flow_brightness::unavailable(st, *pct),
        Hold::Volume { pct } => crate::flow_volume::unavailable(st, *pct),
        Hold::NightLight | Hold::ShowVinyl => crate::flow_extras::unavailable(st, hold),
        _ => None,
    }
}

pub(crate) fn cond_unavailable(st: &State, c: &Cond) -> Option<&'static str> {
    match c {
        Cond::Dark if crate::flow_time::location(st).is_none() => Some(crate::i18n::select(
            "Укажи координаты в «Ночной свет» или выбери город погоды",
            "Set coordinates in Night Light or choose a weather location",
        )),
        Cond::Game if !crate::flow_when_sources::has_games(st.runtime_settings()) => Some(crate::i18n::select(
            "Сначала выбери игры во вкладке «игры»",
            "First select games in the Games tab",
        )),
        _ => None,
    }
}

pub(crate) fn event_unavailable(st: &State, e: &crate::flow_when::Event) -> Option<&'static str> {
    use crate::flow_when::Event;
    match e {
        Event::Sunset { .. } | Event::Sunrise { .. } if crate::flow_time::location(st).is_none() => {
            cond_unavailable(st, &Cond::Dark)
        }
        _ => None,
    }
}

impl State {
    // Только анимации Hikari, уже подчинённые её общей настройке. Не данные и не другие приложения.
    pub(crate) fn animations(&self) -> bool {
        self.set.anim() && !self.flow_platform.disable_animations
    }

    pub(crate) fn flow_hide_widget(&self, id: u32) -> bool {
        self.flow_platform.hide_photos && self.set.widgets.iter().any(|w| w.id == id && w.kind == "photo")
    }
}

impl App {
    pub(crate) fn flow_suspend_local_actions(&mut self, suspend: bool) {
        self.st.flow_brightness.set_suspended(suspend);
        let route = self.st.audio.ready.then_some(self.st.audio.sink.as_str()).filter(|v| !v.is_empty());
        self.st.flow_volume.update(self.st.flow_platform.volume, route, self.st.audio.flow_cookie.as_deref(), suspend);
    }

    /// Предпросмотр настроек: громкость и яркость замирают как есть, «один раз» не выполняется.
    pub(crate) fn flow_config_test_boundary(&mut self, enter: bool) {
        self.st.flow_brightness.set_preview(enter);
        self.st.flow_volume.set_preview(enter);
        if !enter {
            self.flow_refresh();
        }
    }

    pub(crate) fn flow_finish_local_actions(&mut self) {
        let limit = std::time::Duration::from_secs(2);
        // Ручная правка пользователя важнее любого отката.
        self.st.flow_brightness.set_desired(None);
        self.st.flow_volume.update(None, None, None, false);
        if !self.st.flow_brightness.shutdown(limit) {
            hikari_px::logln!("hikari: автоматизация: не удалось подтвердить возврат яркости");
        }
        if !self.st.flow_volume.shutdown(limit) {
            hikari_px::logln!("hikari: автоматизация: не удалось подтвердить возврат громкости");
        }
    }

    /// Модуль бара и `hikari msg flow-run N`: только включённые правила «вручную».
    pub(crate) fn flow_run_manual(&mut self, id: u32) -> bool {
        if self.st.locked || self.st.screen_time.suspended || self.st.config_test.is_some()
            || !self.st.flow.rules.iter().any(|r| {
                r.id == id && r.enabled && matches!(r.event(), Some(crate::flow_when::Event::Manual))
            })
        {
            return false;
        }
        self.st.flow_ui.manual.push(id);
        self.flow_refresh();
        true
    }

    pub(crate) fn flow_refresh(&mut self) {
        self.st.flow_power.set_suspended(self.st.locked);
        self.flow_when_sources_sync();
        self.flow_ui_poll();
        let manual = std::mem::take(&mut self.st.flow_ui.manual);
        if self.st.flow.rules.iter().all(|r| !r.enabled) && self.st.flow_platform == Platform::default() {
            return;
        }
        let clock = crate::flow_time::now();
        let preview = self.st.config_test.is_some();
        let blocked = preview || self.st.screen_time.suspended;
        let login = self.st.flow.logging_in();
        // шаг меняет только память правил: на время шага Flow вынимаем из State
        let mut flow = std::mem::replace(&mut self.st.flow, crate::flow::Flow::detached());
        let step = {
            let st = &self.st;
            let cond = |c: &Cond| crate::flow_when_sources::cond(st, c, clock.as_ref());
            let event = |e: &crate::flow_when::Event| crate::flow_when_sources::event(st, e, clock.as_ref());
            flow.step(&crate::flow::Inputs { cond: &cond, event: &event, manual: &manual, login, blocked })
        };
        self.st.flow = flow;
        let held: Vec<&Hold> = step.holds.iter().map(|(_, h)| h).filter(|h| unavailable(&self.st, h).is_none()).collect();
        let mut next = Platform::from_holds(held);
        if preview {
            next.volume = self.st.flow_platform.volume;
            next.brightness = self.st.flow_platform.brightness;
            next.night_light = self.st.flow_platform.night_light;
            next.power_profile = self.st.flow_platform.power_profile;
        } else {
            self.st.flow_power.set_desired(next.power_profile);
        }
        let route = self.st.audio.ready.then_some(self.st.audio.sink.as_str()).filter(|s| !s.is_empty());
        self.st.flow_brightness.set_suspended(self.st.locked);
        self.st.flow_brightness.set_desired(next.brightness);
        self.st.flow_volume.update(next.volume, route, self.st.audio.flow_cookie.as_deref(), self.st.locked);
        next.volume_status = self.st.flow_volume.status().message();
        next.brightness_status = self.st.flow_brightness.status().message();
        next.power_status = self.st.flow_power.status();
        for (_, name, once) in step.once {
            self.flow_once(&name, once);
        }
        if self.st.stab == "flow" && self.st.settings_shown {
            // строка «сейчас действует / сработало» на карточках
            self.dirty(&SKind::Settings);
        }
        if self.st.flow_platform == next {
            return;
        }
        let before = std::mem::replace(&mut self.st.flow_platform, next);
        if !before.quiet && next.quiet {
            self.flow_quiet_enter();
        }
        if before.hide_photos != next.hide_photos {
            if next.hide_photos {
                // Убираем и уже уходящие поверхности, без анимации и без изменения истории/файлов.
                let photos: Vec<_> = self
                    .surfs
                    .iter()
                    .filter_map(|(&sid, s)| match s.kind {
                        SKind::Widget(id) if self.st.flow_hide_widget(id) => Some(sid),
                        _ => None,
                    })
                    .collect();
                for sid in photos {
                    self.destroy(sid);
                }
            }
            self.sync_widgets();
        }
        if before.hide_bar != next.hide_bar {
            self.sync_bar_outputs();
            self.peek_sync();
        }
        if before.hide_bar != next.hide_bar || before.hide_dock != next.hide_dock {
            self.sync_dock();
            self.sync_widgets();
        }
        if before.pause_wallpaper != next.pause_wallpaper {
            self.sync_snow();
            self.sync_atmo();
        }
        if (!before.pause_wallpaper && next.pause_wallpaper) || (!before.disable_animations && next.disable_animations) {
            self.flow_finish_wall_animation();
        }
        if before.disable_animations != next.disable_animations || before.quiet != next.quiet {
            self.dirty_where(|_| true);
        }
        crate::flow_extras::changed(self, before, next);
    }

    fn flow_once(&mut self, rule: &str, once: Once) {
        match once {
            Once::Launch { app } => {
                let Some(a) = self.st.apps.iter().find(|a| a.id == app) else {
                    let body = crate::tf!("Программа «{}» больше не установлена", "App “{}” is no longer installed", app);
                    self.toast_note(rule, &body);
                    return;
                };
                let mut argv = crate::icons::exec_argv(&a.exec);
                if argv.is_empty() {
                    return;
                }
                if a.terminal {
                    argv.splice(0..0, [crate::proc::term(), "-e".into()]);
                }
                App::spawn(&argv);
            }
            Once::Wallpaper { path } => {
                if hikari_px::paths::expand(&path).is_file() {
                    self.set_wall(&path);
                } else {
                    let body = crate::tf!("Нет файла обоев: {}", "Wallpaper file not found: {}", path);
                    self.toast_note(rule, &body);
                }
            }
            Once::Notify { text } => self.toast_note(rule, &text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_demands_meet_in_one_profile() {
        let p = |h: &[Hold]| Platform::from_holds(h).power_profile;
        assert_eq!(p(&[]), None);
        assert_eq!(p(&[Hold::Performance, Hold::Performance]), Some(Profile::Performance));
        assert_eq!(p(&[Hold::Performance, Hold::PowerSaver]), Some(Profile::PowerSaver));
    }

    #[test]
    fn overlapping_rules_take_the_quietest_level() {
        let p = Platform::from_holds(&[Hold::Volume { pct: 60 }, Hold::Quiet, Hold::Volume { pct: 20 }, Hold::Brightness { pct: 50 }]);
        assert_eq!((p.volume, p.brightness), (Some(20), Some(50)));
        assert!(p.quiet && !p.hide_bar);
        assert_eq!(Platform::from_holds(&[]), Platform::default());
    }
}
