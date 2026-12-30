// Панель управления: плитки, ползунки и их действия. Рисует её ctlpanel.rs.

use crate::app::{App, State};

/// плитка включена (горит)
pub(crate) fn on(st: &State, k: &str) -> bool {
    match k {
        "wifi" => st.net.wifi_on,
        "bt" => st.bt.powered,
        "dnd" => st.quiet(),
        "night" => st.night.on,
        "mic" => !st.audio.mic_muted,
        "theme" => st.set.light,
        "mute" => !st.audio.muted,
        _ => false,
    }
}

/// аптайм системы из /proc/uptime
pub(crate) fn uptime() -> String {
    let s = std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 {
        crate::tf!(
            "uptime {} д {} ч {} мин",
            "uptime {} d {} h {} min",
            d,
            h,
            m
        )
    } else {
        crate::tf!("uptime {} ч {} мин", "uptime {} h {} min", h, m)
    }
}

impl App {
    /// ползунок громкости: на экране сразу, системе — следом
    pub fn ctl_volume(&mut self, v: f64) {
        let v = v.clamp(0.0, 1.0);
        self.ctl_touched(false);
        // тянут заглушённый — значит, хотят слышать
        if self.st.audio.muted {
            self.st.audio.muted = false;
            crate::audio::toggle_mute();
        }
        self.st.audio.volume = v;
        self.st.ctl_hold = Some(std::time::Instant::now() + std::time::Duration::from_millis(1200));
        self.st.flow_volume.manual_override();
        crate::audio::set_volume(v);
        self.dirty(&crate::app::SKind::Popup);
    }

    pub fn ctl_brightness(&mut self, v: f32) {
        let v = v.clamp(0.01, 1.0);
        self.ctl_touched(true);
        self.st.ctl_dim = None;
        self.st.leds.bright = Some(v);
        self.st.ctl_hold = Some(std::time::Instant::now() + std::time::Duration::from_millis(1200));
        self.st.flow_brightness.manual_override();
        crate::leds::set_brightness(v);
        self.dirty(&crate::app::SKind::Popup);
    }

    /// ползунок панели ещё «держит» значения
    pub fn ctl_holding(&self) -> bool {
        self.st
            .ctl_hold
            .is_some_and(|t| std::time::Instant::now() < t)
    }

    /// шестерёнка панели: настройки закрыты — открыть, открыты — фокус на их окно
    pub fn control_settings(&mut self) {
        self.close_popup();
        if !self.st.settings_shown {
            self.open_settings();
            return;
        }
        if let Some(w) = self.st.wm.wins.iter().find(|w| w.app_id == "hikari-settings") {
            self.st.wm.focus(w.id);
        }
    }

    pub fn control_tile(&mut self, k: &str) {
        match k {
            "wifi" => {
                let on = !self.st.net.wifi_on;
                crate::net::wifi_cmd(
                    vec![
                        "radio".into(),
                        "wifi".into(),
                        if on { "on" } else { "off" }.into(),
                    ],
                    self.tx.clone(),
                    self.st.net.clone(),
                );
            }
            "bt" => crate::net::bt_power(
                &self.st.bt.adapter.clone(),
                !self.st.bt.powered,
                self.tx.clone(),
            ),
            "dnd" => {
                self.st.set.dnd = !self.st.set.dnd;
                self.settings_changed();
                self.dnd_tick();
            }
            "night" => self.night_toggle(),
            "mic" => crate::audio::toggle_mic(),
            "mute" => crate::audio::toggle_mute(),
            "theme" => {
                self.st.set.light = !self.st.set.light;
                self.settings_changed();
            }
            // как кнопка в баре: открыто — закрыть
            "lock" => {
                self.close_popup();
                self.lock_now();
            }
            "power" => {
                self.close_popup();
                self.toggle_modal(crate::app::Modal::Power);
            }
            _ => {}
        }
    }
}
