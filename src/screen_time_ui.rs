use crate::{
    app::{App, SKind, State},
    font::{self, PX},
    gfx::{BoxStyle, C, R},
    ui::{Act, Ui},
};
use std::time::Instant;
use wayland_client::Proxy;
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::ExtIdleNotificationV1;

pub(crate) const KIND: &str = "screen-time";
pub(crate) fn duration(ms: u64) -> String {
    let mins = ms / 60_000;
    if mins >= 60 {
        crate::tf!("{} ч {:02} мин", "{} h {:02} min", mins / 60, mins % 60)
    } else if mins == 0 && ms > 0 {
        crate::tf!("< 1 мин", "< 1 min").to_string()
    } else {
        crate::tf!("{} мин", "{} min", mins)
    }
}

pub(crate) fn widget(ui: &mut Ui, st: &State, r: R, color: C) {
    let t = ui.t;
    let card = r.inset(2);
    let status = if !st.screen_time.enabled() {
        crate::i18n::tr("выключено").to_string()
    } else if !st.screen_time.available {
        crate::i18n::tr("недоступно").to_string()
    } else {
        duration(st.screen_time.today_total())
    };
    let hover = !st.editing && ui.hover(card);
    let fill = if hover { t.surface_hi } else { t.surface };
    let border = if hover { color } else { t.border };
    ui.cv.pxbox(card, &BoxStyle::new(fill, border));
    if r.w >= 114 && r.h >= 74 {
        ui.cv.icon("chart", card.x + 10, card.y + 10, 2, color);
        ui.text_in(
            font::px(11),
            R::new(card.x + 30, card.y + 7, card.w - 36, 20),
            crate::i18n::tr("экранное время"),
            t.text_dim,
        );
        ui.text_in(
            font::px(21),
            R::new(card.x + 10, card.y + 29, card.w - 20, card.h - 35),
            &status,
            t.text_hi,
        );
    } else {
        ui.cv
            .icon("chart", card.x + (card.w - 14) / 2, card.y + 7, 2, color);
        ui.text_center(
            PX,
            R::new(card.x + 3, card.y + 22, card.w - 6, (card.h - 24).max(0)),
            &status,
            t.text_hi,
        );
    }
}

pub(crate) fn settings_action(a: &Act) -> bool {
    matches!(
        a,
        Act::SBool("screen_time_enabled")
            | Act::SCycle("screen_time_clear" | "screen_time_cancel_clear")
    )
}

impl App {
    pub(crate) fn screen_time_reset_input(&mut self) {
        for n in self
            .screen_time_idle
            .take()
            .into_iter()
            .chain(self.screen_time_probe.take())
        {
            n.destroy();
        }
        self.st.screen_time.active_input = false;
        self.st.screen_time.stop_segment();
    }

    pub(crate) fn screen_time_input_event(
        &mut self,
        obj: &ExtIdleNotificationV1,
        resumed: bool,
        probe: bool,
    ) {
        if !self.st.screen_time.enabled() {
            return;
        }
        let current = if probe {
            &self.screen_time_probe
        } else {
            &self.screen_time_idle
        };
        if !current.as_ref().is_some_and(|n| n.id() == obj.id()) {
            return;
        }
        if probe {
            if !resumed {
                return;
            }
            if let Some(n) = self.screen_time_probe.take() {
                n.destroy();
            }
        }
        self.st.screen_time.active_input = resumed;
        self.st.screen_time.stop_segment();
        self.screen_time_dirty();
    }

    pub(crate) fn screen_time_tick(&mut self, now: Instant) {
        let seat = {
            let mut seats = self.seat.seats();
            seats.next().filter(|_| seats.next().is_none())
        };
        let manager = self.idle.as_ref().filter(|i| i.version() >= 2).cloned();
        let available = crate::features::WINDOWS && seat.is_some() && manager.is_some();
        let last = self.st.screen_time.available;
        self.st.screen_time.available = available;
        if !self.st.screen_time.enabled() {
            if self.screen_time_idle.is_some() || self.screen_time_probe.is_some() {
                self.screen_time_reset_input();
            }
            if last != available {
                self.screen_time_dirty();
            }
            return;
        }
        let scope = self.st.screen_time.wants_input(self.st.locked);
        if scope && self.screen_time_idle.is_none() {
            if let (Some(seat), Some(idle)) = (seat, manager) {
                // Новосозданный объект формально ещё не idle. Пока нет Resumed, не считаем.
                // Короткое второе уведомление нужно только чтобы увидеть первый реальный ввод.
                self.screen_time_idle =
                    Some(idle.get_input_idle_notification(60_000, &seat, &self.qh, 2u8));
                self.screen_time_probe =
                    Some(idle.get_input_idle_notification(1_000, &seat, &self.qh, 3u8));
            }
        } else if !scope && self.screen_time_idle.is_some() {
            self.screen_time_reset_input();
        }
        let allowed = scope
            && self.st.screen_time.active_input
            && self.st.wm.windows_ready
            && !self.st.wm.overview;
        let app_id = if allowed {
            let mut focused = self.st.wm.wins.iter().filter(|w| w.focused);
            focused
                .next()
                .filter(|_| focused.next().is_none())
                .map(|w| w.app_id.as_str())
        } else {
            None
        };
        let duration = self.st.screen_time.today_total() / 60_000;
        let changed = self.st.screen_time.sample(allowed, app_id, now);
        let mins = self.st.screen_time.today_total() / 60_000;
        let day_changed = self.screen_time_minute != mins;
        self.screen_time_minute = mins;
        if changed || last != available || duration != mins || day_changed {
            self.screen_time_dirty();
        }
    }

    pub(crate) fn screen_time_dirty(&mut self) {
        if crate::quick::battery_open(&self.st) {
            self.dirty(&SKind::Popup);
        }
        if self.st.settings_shown && matches!(self.st.stab, "system" | "time") {
            self.dirty(&SKind::Settings);
        }
        let ids: Vec<_> = self
            .st
            .set
            .widgets
            .iter()
            .filter(|w| w.kind == KIND)
            .map(|w| w.id)
            .collect();
        if !ids.is_empty() {
            self.dirty_where(|k| matches!(k, SKind::Widget(id) if ids.contains(id)));
        }
    }

    /// учёт времени включают только сами: здесь или кнопкой в окошке батареи
    pub(crate) fn screen_time_switch(&mut self, enabled: bool) {
        self.screen_time_reset_input();
        self.screen_time_minute = 0;
        self.st.screen_time.set_enabled(enabled);
        if self.st.screen_time.enabled() {
            self.screen_time_tick(Instant::now());
        }
    }

    pub(crate) fn screen_time_settings_click(&mut self, a: &Act) {
        if !self.st.settings_shown || !matches!(self.st.stab, "system" | "time") {
            return;
        }
        match a {
            Act::SBool("screen_time_enabled") => self.screen_time_switch(!self.st.screen_time.enabled()),
            Act::SCycle("screen_time_clear") if self.st.screen_time.clear_pending => {
                self.st.screen_time.clear()
            }
            Act::SCycle("screen_time_clear") if self.st.screen_time.has_history() => {
                self.st.screen_time.clear_pending = true
            }
            Act::SCycle("screen_time_cancel_clear") => self.st.screen_time.clear_pending = false,
            _ => {}
        }
        self.dirty(&SKind::Settings);
        self.screen_time_dirty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Settings, wm::Wm};

    #[test]
    fn settings_have_one_switch_and_the_widget_catches_no_clicks() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.screen_time = crate::screen_time::demo();
        let z = crate::barpop::tests::paint_with(&st, (140, 100), "time-widget", |ui, st| widget(ui, st, R::new(0, 0, 140, 100), st.t.red));
        assert!(z.is_empty());
        st.screen_time.set_enabled(false);
        let z = crate::barpop::tests::paint_with(&st, (742, 402), "time-off", |ui, st| {
            crate::timenew::tab(ui, st, R::new(14, 14, 714, 364));
        });
        assert_eq!(z.iter().filter(|z| z.0 == Act::SBool("screen_time_enabled")).count(), 1);
    }
}
