//! Данные уже наблюдаются шеллом. Эффекты наслаиваются на настройки, а не записывают их.
use crate::app::{App, SKind, State};
use crate::flow::{Action, Snapshot, Trigger};
use crate::flow_power::{Profile, Status as PowerStatus};
use std::collections::BTreeSet;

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
    launch_status: Option<&'static str>,
}

impl Platform {
    fn from_actions(actions: &[(u32, Action)], blocked_action: impl Fn(&Action) -> bool) -> Self {
        // Один недоступный узел не должен молча превращать сценарий в частичный.
        let blocked: BTreeSet<_> = actions
            .iter()
            .filter(|(_, action)| blocked_action(action))
            .map(|(rule, _)| *rule)
            .collect();
        let mut flags = Self::default();
        let (mut power_saver, mut performance) = (false, false);
        for (rule, action) in actions {
            if blocked.contains(rule) {
                continue;
            }
            match action {
                Action::Volume(p) => {
                    flags.volume = Some(flags.volume.map_or(*p, |old| old.min(*p)))
                }
                Action::Brightness(p) => {
                    flags.brightness = Some(flags.brightness.map_or(*p, |old| old.min(*p)))
                }
                Action::HideBar => flags.hide_bar = true,
                Action::HideDock => flags.hide_dock = true,
                Action::Quiet => flags.quiet = true,
                Action::HidePhotos => flags.hide_photos = true,
                Action::PauseWallpaper => flags.pause_wallpaper = true,
                Action::DisableAnimations => flags.disable_animations = true,
                Action::NightLight => flags.night_light = true,
                Action::ShowVinyl => flags.show_vinyl = true,
                Action::PowerSaver => power_saver = true,
                Action::Performance => performance = true,
                _ => {}
            }
        }
        flags.power_profile = Profile::winner(power_saver, performance);
        flags
    }
}

fn unsupported(action: &Action) -> Option<&'static str> {
    let (ru, en) = match action {
        Action::HideBar
        | Action::HideDock
        | Action::Quiet
        | Action::HidePhotos
        | Action::PauseWallpaper
        | Action::DisableAnimations
        | Action::NightLight
        | Action::ShowVinyl
        | Action::PowerSaver
        | Action::Performance => return None,
        Action::HidePrivateWindows => (
            "Flow может скрыть свои виджеты, но не чужие окна",
            "Flow can hide its own widgets, not other apps' windows",
        ),
        Action::KeyboardLight => (
            "Нет надёжного обратимого управления подсветкой клавиатуры",
            "Reversible keyboard backlight control is not available",
        ),
        Action::Brightness(p) if !(10..=100).contains(p) => (
            "Для временной яркости допустимы только 10–100%",
            "Temporary brightness must be 10–100%",
        ),
        Action::Volume(p) if *p > 100 => ("Громкость: 0–100%", "Volume: 0–100%"),
        Action::StartSpotify | Action::Brightness(_) | Action::Volume(_) => return None,
        Action::Plugin(_) | Action::Shell(_) => (
            "Flow не запускает внешние команды и плагины",
            "Flow does not run external commands or plugins",
        ),
        Action::NightWallpaper(_) | Action::Theme(_) => (
            "У этого действия пока нет временного режима Flow",
            "This action has no temporary Flow mode yet",
        ),
    };
    Some(crate::i18n::select(ru, en))
}

pub(crate) fn unavailable(st: &State, action: &Action) -> Option<&'static str> {
    match action {
        Action::Brightness(p) => crate::flow_brightness::unavailable(st, *p),
        Action::Volume(p) => crate::flow_volume::unavailable(st, *p),
        Action::NightLight | Action::ShowVinyl => crate::flow_extras::unavailable(st, action),
        _ => unsupported(action),
    }
}

pub(crate) fn trigger_unavailable(st: &State, trigger: &Trigger) -> Option<&'static str> {
    match trigger {
        Trigger::Event(crate::flow_when::Event::FullscreenOn | crate::flow_when::Event::FullscreenOff) =>
            Some(crate::i18n::select("Компоновщик не передаёт точное событие полноэкранного режима", "The compositor does not report exact fullscreen events")),
        Trigger::Event(crate::flow_when::Event::BeforeSunset(_) | crate::flow_when::Event::AfterSunrise(_))
            if crate::flow_trigger_schedule::solar_location_key(st).is_none() => Some(crate::i18n::select(
                "Укажи координаты в «Ночной свет» или выбери город погоды",
                "Set coordinates in Night Light or choose a weather location",
            )),
        Trigger::Game if !crate::features::NIRI => Some(crate::i18n::select(
            "Наблюдение за окнами выбранных игр пока доступно только в niri",
            "Watching windows of selected games is currently available only on niri",
        )),
        Trigger::Game if !has_games(st.runtime_settings()) => Some(crate::i18n::select(
            "Сначала выбери игру в настройках «Игры»",
            "First select a game in Games settings",
        )),
        Trigger::Sharing if !(crate::features::NIRI || crate::features::UMBRIEL) => {
            Some(crate::i18n::select(
                "Этот компоновщик не сообщает Flow о показе экрана",
                "This compositor does not report screen sharing to Flow",
            ))
        }
        Trigger::Sunset if !crate::atmo::sun_now(st).1 => Some(crate::i18n::select(
            "Укажи координаты в «Ночной свет» или выбери город погоды",
            "Set coordinates in Night Light or choose a weather location",
        )),
        _ => None,
    }
}

fn sharing(own: bool, cast_known: bool, casting: bool) -> Option<bool> {
    if own {
        Some(true)
    } else {
        cast_known.then_some(casting)
    }
}

fn game_terms(set: &crate::config::Settings) -> impl Iterator<Item = &str> {
    set.game_apps
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty() && *s != "*")
}

fn has_games(set: &crate::config::Settings) -> bool {
    game_terms(set).next().is_some() || set.game_desktops.iter().any(|id| !id.is_empty())
}

fn game_open(
    set: &crate::config::Settings,
    apps: &[crate::icons::App],
    windows: &[crate::wm::Win],
) -> bool {
    windows
        .iter()
        .map(|w| w.app_id.as_str())
        .filter(|id| !id.is_empty())
        .any(|app_id| {
            game_terms(set).any(|rule| match rule.strip_suffix('*') {
                Some(prefix) => app_id.starts_with(prefix),
                None => rule == app_id,
            }) || set
                .game_desktops
                .iter()
                .any(|id| id.eq_ignore_ascii_case(app_id))
                || (!set.game_desktops.is_empty()
                    && apps.iter().any(|app| {
                        app.wm_class.eq_ignore_ascii_case(app_id)
                            && set.game_desktops.contains(&app.id)
                    }))
        })
}

fn headphones(st: &crate::net::BtState) -> Option<bool> {
    st.observed.then(|| {
        st.present
            && st.powered
            && st.devices.iter().any(|d| {
                d.connected && matches!(d.icon.as_str(), "audio-headphones" | "audio-headset")
            })
    })
}

pub(crate) fn snapshot(st: &State) -> Snapshot {
    let battery = st.sys.bat;
    let (elevation, located) = crate::atmo::sun_now(st);
    let game = (crate::features::NIRI && st.wm.windows_ready)
        .then(|| game_open(st.runtime_settings(), &st.apps, &st.wm.wins));
    Snapshot {
        game,
        battery: battery.map(|b| b.pct),
        unplugged: battery.and_then(|b| b.ac).map(|ac| !ac),
        // The visual overlay can change night_geo; don't create a new sunset
        // latch from preview data. "Unknown" keeps an already active condition.
        sunset: (located && st.config_test.is_none()).then_some(elevation <= -0.83),
        headphones: headphones(&st.bt),
        sharing: sharing(st.flow_recording(), st.wm.cast_known, st.wm.casting),
        event: None,
    }
}

impl State {
    // Только анимации Hikari, уже подчинённые её общей настройке. Не данные и не другие приложения.
    pub(crate) fn animations(&self) -> bool {
        self.set.anim() && !self.flow_platform.disable_animations
    }

    pub(crate) fn flow_hide_widget(&self, id: u32) -> bool {
        self.flow_platform.hide_photos
            && self
                .set
                .widgets
                .iter()
                .any(|w| w.id == id && w.kind == "photo")
    }
}

impl App {
    pub(crate) fn flow_suspend_local_actions(&mut self, suspend: bool) {
        self.st.flow_brightness.set_suspended(suspend);
        let route = self
            .st
            .audio
            .ready
            .then_some(self.st.audio.sink.as_str())
            .filter(|v| !v.is_empty());
        self.st.flow_volume.update(
            self.st.flow_platform.volume,
            route,
            self.st.audio.flow_cookie.as_deref(),
            suspend,
        );
        if suspend {
            self.st.flow_ui.cancel_launch_review();
            self.st.flow_launch.suspend_pending();
        }
    }

    /// Synchronously invalidate outstanding but not committed requests before the temporary
    /// settings become visible. Existing established state is not evidence of a new edge.
    pub(crate) fn flow_config_test_boundary(&mut self, enter: bool) {
        self.st.flow_launch.suspend_pending();
        self.st.flow_ui.cancel_launch_review();
        self.st.flow_brightness.set_preview(enter);
        self.st.flow_volume.set_preview(enter);
        if !enter {
            self.flow_refresh();
        }
    }

    pub(crate) fn flow_finish_local_actions(&mut self) {
        self.st.flow_launch.revoke_all();
        let limit = std::time::Duration::from_secs(2);
        // Request both restores before waiting. A manual override wins over any restore.
        self.st.flow_brightness.set_desired(None);
        self.st.flow_volume.update(None, None, None, false);
        if !self.st.flow_brightness.shutdown(limit) {
            eprintln!("hikari: Flow: не удалось подтвердить восстановление яркости");
        }
        if !self.st.flow_volume.shutdown(limit) {
            eprintln!("hikari: Flow: не удалось подтвердить восстановление громкости");
        }
    }

    pub(crate) fn flow_run_manual(&mut self, id: u32) -> bool {
        if self.st.locked || self.st.screen_time.suspended || self.st.config_test.is_some()
            || !self.st.flow.rules.iter().any(|r| r.id == id && r.enabled
                && matches!(crate::flow::Flow::rule_event(r), Some(crate::flow_when::Event::Manual)))
        { return false; }
        let revision = self.st.flow.revision(id);
        self.st.flow.events.manual(id, revision, std::time::Instant::now());
        self.flow_refresh();
        true
    }

    pub(crate) fn flow_refresh(&mut self) {
        self.st.flow_launch.poll();
        self.st.flow_power.set_suspended(self.st.locked);
        self.flow_when_sources_sync();
        if self.st.flow.rules.iter().all(|rule| !rule.enabled)
            && self.st.flow_platform == Platform::default()
        {
            self.st.flow.events.advance(&[], std::time::Instant::now(), false, false);
            return;
        }
        let event_facts: Vec<_> = self.st.flow.rules.iter().filter(|r| r.enabled).filter_map(|r| {
            let e = crate::flow::Flow::rule_event(r)?;
            let raw = crate::flow_trigger_schedule::observe(&self.st, e)
                .or_else(|| crate::flow_when_sources::observe(&self.st, e));
            Some((r.id, self.st.flow.revision(r.id), e.clone(), raw))
        }).collect();
        let can_defer = self.st.locked && self.st.config_test.is_none();
        let blocked = self.st.locked || self.st.screen_time.suspended || self.st.config_test.is_some();
        let geo = crate::flow_trigger_schedule::solar_location_key(&self.st);
        self.st.flow.events.solar_location(&event_facts, geo);
        self.st.flow.events.advance(&event_facts, std::time::Instant::now(), blocked, can_defer);
        let facts = snapshot(&self.st);
        let levels = self.st.flow.spotify_levels(&facts);
        let unapproved: BTreeSet<_> = levels
            .iter()
            .filter(|(k, _)| !self.st.flow_launch.approved(*k))
            .map(|(k, _)| k.rule)
            .collect();
        let mut desired = self.st.flow.reconcile(&facts);
        desired.retain(|(id, _)| !unapproved.contains(id));
        // Preserve the logical demand even if the default device disappears. The lease worker
        // suppresses reacquisition until the original episode ends, not until the next sample.
        let unavailable_for_runtime = |a: &Action| match a {
            Action::Volume(_) | Action::Brightness(_) | Action::StartSpotify => {
                unsupported(a).is_some()
            }
            _ => unavailable(&self.st, a).is_some(),
        };
        let unusable: BTreeSet<_> = desired
            .iter()
            .filter(|(_, a)| unavailable_for_runtime(a))
            .map(|(id, _)| *id)
            .collect();
        let mut next = Platform::from_actions(&desired, unavailable_for_runtime);
        let preview = self.st.config_test.is_some();
        let now = std::time::Instant::now();
        for (key, level) in levels {
            if unapproved.contains(&key.rule) {
                continue;
            }
            let unknown = self.st.locked || self.st.screen_time.suspended || preview || unusable.contains(&key.rule);
            self.st
                .flow_launch
                .update(key, if unknown { None } else { level }, now);
        }
        if preview {
            next.volume = self.st.flow_platform.volume;
            next.brightness = self.st.flow_platform.brightness;
        }
        let route = self
            .st
            .audio
            .ready
            .then_some(self.st.audio.sink.as_str())
            .filter(|s| !s.is_empty());
        self.st.flow_brightness.set_suspended(self.st.locked);
        self.st.flow_brightness.set_desired(next.brightness);
        self.st.flow_volume.update(
            next.volume,
            route,
            self.st.audio.flow_cookie.as_deref(),
            self.st.locked,
        );
        next.volume_status = self.st.flow_volume.status().message();
        next.brightness_status = self.st.flow_brightness.status().message();
        // Keep idle routing cheap: transient messages remain in the gateway for the inspector,
        // not in the platform's active effects after the last rule has been disabled.
        if self.st.flow.rules.iter().any(|r| {
            r.enabled
                && r.nodes
                    .iter()
                    .any(|n| n.kind == crate::flow::Kind::Do(Action::StartSpotify))
        }) {
            next.launch_status = self.st.flow_launch.status().message();
        }
        // A preview never changes gamma or submits a new power demand. Real
        // privacy triggers continue working, and a real lock suspends the lease.
        if self.st.config_test.is_some() {
            next.night_light = self.st.flow_platform.night_light;
            next.power_profile = self.st.flow_platform.power_profile;
        } else {
            self.st.flow_power.set_desired(next.power_profile);
        }
        next.power_status = self.st.flow_power.status();
        if self.st.flow_platform == next {
            return;
        }
        let before = std::mem::replace(&mut self.st.flow_platform, next);
        if (before.power_status != next.power_status
            || before.volume_status != next.volume_status
            || before.brightness_status != next.brightness_status
            || before.launch_status != next.launch_status)
            && self.st.stab == "flow"
        {
            self.dirty_panels();
        }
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
        if (!before.pause_wallpaper && next.pause_wallpaper)
            || (!before.disable_animations && next.disable_animations)
        {
            self.flow_finish_wall_animation();
        }
        if before.disable_animations != next.disable_animations || before.quiet != next.quiet {
            self.dirty_where(|_| true);
        }
        crate::flow_extras::changed(self, before, next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{BtDev, BtState};

    #[test]
    fn power_actions_share_one_demand_and_skip_blocked_rules() {
        let demand = |actions: &[(u32, Action)]| {
            Platform::from_actions(actions, |a| unsupported(a).is_some()).power_profile
        };
        assert_eq!(demand(&[]), None);
        assert_eq!(
            demand(&[(1, Action::Performance), (2, Action::Performance)]),
            Some(Profile::Performance)
        );
        assert_eq!(
            demand(&[(1, Action::Performance), (2, Action::PowerSaver)]),
            Some(Profile::PowerSaver)
        );
        assert_eq!(
            demand(&[
                (1, Action::PowerSaver),
                (1, Action::Plugin("sample".into())),
                (2, Action::Performance)
            ]),
            Some(Profile::Performance)
        );
    }

    #[test]
    fn only_a_selected_game_window_keeps_game_flow_active_across_focus_changes() {
        use crate::{config::Settings, wm::Win};
        let set = Settings {
            game_apps: "game.demo, *".to_owned(),
            ..Default::default()
        };
        let window = |id, app_id: &str, focused| Win {
            id,
            app_id: app_id.to_owned(),
            focused,
            ..Default::default()
        };
        let browser = window(1, "browser", true);
        let unrelated_steam = window(2, "steam_app_123", true);
        assert!(has_games(&set));
        assert!(!game_open(&set, &[], &[browser.clone(), unrelated_steam]));
        let first = window(3, "game.demo", true);
        let second = window(4, "game.demo", false);
        assert!(game_open(&set, &[], &[first.clone()]));
        assert!(game_open(
            &set,
            &[],
            &[
                browser.clone(),
                window(3, "game.demo", false),
                second.clone()
            ]
        ));
        assert!(game_open(&set, &[], &[browser.clone(), second]));
        assert!(!game_open(&set, &[], &[browser]));
    }

    #[test]
    fn exact_headphone_kind_and_unknown_are_not_speakers() {
        let mut bt = BtState::default();
        assert_eq!(headphones(&bt), None);
        bt.observed = true;
        assert_eq!(headphones(&bt), Some(false));
        bt.present = true;
        bt.powered = true;
        bt.devices.push(BtDev {
            connected: true,
            icon: "audio-speakers".into(),
            ..Default::default()
        });
        assert_eq!(headphones(&bt), Some(false));
        bt.devices[0].icon = "audio-headset".into();
        assert_eq!(headphones(&bt), Some(true));
        bt.devices[0].connected = false;
        assert_eq!(headphones(&bt), Some(false));
        bt.devices[0].connected = true;
        bt.powered = false;
        assert_eq!(headphones(&bt), Some(false));
    }

    #[test]
    fn shares_require_known_native_state_or_owned_recording() {
        assert_eq!(sharing(false, false, false), None);
        assert_eq!(sharing(false, false, true), None);
        assert_eq!(sharing(false, true, true), Some(true));
        assert_eq!(sharing(false, true, false), Some(false));
        assert_eq!(sharing(true, false, false), Some(true));
    }

    #[test]
    fn overlapping_rules_and_unavailable_steps_do_not_lose_effects() {
        let mut rules = vec![
            (1, Action::Quiet),
            (1, Action::HidePhotos),
            (2, Action::Quiet),
            (3, Action::HideDock),
            (3, Action::Shell("opaque".into())),
        ];
        let overlay = Platform::from_actions(&rules, |a| unsupported(a).is_some());
        assert!(overlay.quiet && overlay.hide_photos && !overlay.hide_dock);
        rules.retain(|(id, _)| *id != 1);
        let next = Platform::from_actions(&rules, |a| unsupported(a).is_some());
        assert!(next.quiet && !next.hide_photos && !next.hide_dock);
        rules.retain(|(id, _)| *id != 2);
        assert_eq!(
            Platform::from_actions(&rules, |a| unsupported(a).is_some()),
            Platform::default()
        );
    }
}
