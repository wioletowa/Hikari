use crate::{
    app::{App, SKind, State},
    font::{self, PX},
    gfx::{BoxStyle, C, R},
    ui::{Act, Cur, Tone, Ui},
};
use std::time::Instant;
use wayland_client::Proxy;
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::ExtIdleNotificationV1;

pub(crate) const KIND: &str = "screen-time";
const RANGES: [(i32, &str, &str); 4] = [
    (1, "сегодня", "today"),
    (3, "3 дня", "3 days"),
    (14, "14 дней", "14 days"),
    (30, "30 дней", "30 days"),
];
const PALETTE: [u32; 8] = [
    0xff4b99e5, 0xff67ba94, 0xffde9c62, 0xffad8bdb, 0xffef868f, 0xff61b8c5, 0xffd0b468, 0xff9aa7cf,
];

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

fn palette(t: crate::theme::Theme, rank: usize) -> C {
    if rank == 0 {
        t.red
    } else {
        C(PALETTE[(rank - 1) % PALETTE.len()])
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
    if !st.editing {
        ui.zone(card, Act::Popup(KIND), Cur::Pointer);
    }
}

pub(crate) fn draw(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let history = &st.screen_time;
    if !history.enabled() || !history.available {
        ui.text_in(PX, R::new(b.x, b.y, b.w, 26), "экранное время", t.text_hi);
        let empty = R::new(b.x, b.y + 36, b.w, 183);
        ui.cv.pxbox(empty, &BoxStyle::new(t.code_bg, t.border));
        ui.cv
            .icon("chart", empty.x + empty.w / 2 - 7, empty.y + 66, 2, t.text_dim);
        ui.text_center(
            PX,
            R::new(empty.x + 12, empty.y + 88, empty.w - 24, 26),
            if history.enabled() {
                "недоступно"
            } else {
                "выключено в настройках"
            },
            t.text_dim,
        );
        return;
    }
    let selected = history.range_index.min(RANGES.len() - 1);
    let days = RANGES[selected].0;
    let heading = crate::i18n::tr("экранное время");
    let range = b.w.min(320);
    ui.text_in(
        PX,
        R::new(b.x, b.y, (b.w - range - 12).max(0), 26),
        heading,
        t.text_hi,
    );
    for (i, &(_, ru, en)) in RANGES.iter().enumerate() {
        let w = range / 4;
        let r = R::new(b.right() - range + w * i as i32, b.y, (w - 3).max(0), 26);
        ui.button(
            r,
            if crate::i18n::en() { en } else { ru },
            "",
            if selected == i {
                Tone::Primary
            } else {
                Tone::Plain
            },
            false,
            true,
            Act::ScreenTimeRange(i),
        );
    }

    let view = history.view(days);
    let chart = R::new(b.x, b.y + 36, b.w, 183);
    ui.cv.pxbox(chart, &BoxStyle::new(t.code_bg, t.border));
    let total = duration(view.total);
    ui.text_in(
        font::px(25),
        R::new(chart.x + 12, chart.y + 7, chart.w - 24, 34),
        &total,
        t.text_hi,
    );

    let grid = R::new(chart.x + 12, chart.y + 48, chart.w - 24, chart.h - 75);
    let max = view
        .bars
        .iter()
        .map(|bar| bar.values().sum::<u64>())
        .max()
        .unwrap_or(0)
        .max(1);
    for part in 0..=4 {
        ui.cv.fill(
            R::new(grid.x, grid.y + grid.h * part / 4, grid.w, 1),
            t.border,
        );
    }
    let columns = view.bars.len() as i32;
    if grid.w >= columns * 2 && columns > 0 {
        for (i, bar) in view.bars.iter().enumerate() {
            let i = i as i32;
            let x = grid.x + (grid.w * i) / columns;
            let next_x = grid.x + (grid.w * (i + 1)) / columns;
            let bw = ((next_x - x) - 4).max(1).min(60);
            let cx = (x + next_x - bw) / 2;
            let mut used = 0u64;
            for (rank, (id, _)) in view.apps.iter().enumerate() {
                let Some(&v) = bar.get(id) else { continue };
                let before = (used * grid.h as u64 / max) as i32;
                used += v;
                let after = (used * grid.h as u64 / max) as i32;
                if after > before {
                    ui.cv.fill(
                        R::new(cx, grid.bottom() - after, bw, after - before),
                        palette(t, rank),
                    );
                }
            }
            let stride = match days {
                1 => 4,
                3 => 1,
                14 => 3,
                _ => 6,
            };
            if i % stride == 0 {
                let label = if days == 1 {
                    format!("{:02}", i)
                } else {
                    let (m, d) = crate::screen_time::month_day(view.today - days + 1 + i);
                    format!("{d:02}.{m:02}")
                };
                ui.text_center(
                    font::px(10),
                    R::new(x, grid.bottom() + 4, (next_x - x).max(33), 14),
                    &label,
                    t.text_dim,
                );
            }
        }
    }

    let y = chart.bottom() + 8;
    ui.text_in(
        PX,
        R::new(b.x, y, b.w, 20),
        crate::i18n::tr("самые используемые"),
        t.text_dim,
    );
    let cols = if b.w >= 490 { 2 } else { 1 };
    let cell = b.w / cols;
    if view.apps.is_empty() {
        ui.text_in(
            PX,
            R::new(b.x, y + 24, b.w, 22),
            crate::i18n::tr("пока нет данных"),
            t.text_dim,
        );
    }
    for (i, &(id, ms)) in view.apps.iter().take(3 * cols as usize).enumerate() {
        let i = i as i32;
        let row = R::new(
            b.x + (i % cols) * cell,
            y + 22 + (i / cols) * 23,
            cell - 8,
            22,
        );
        let app = st
            .apps
            .iter()
            .find(|a| a.id.eq_ignore_ascii_case(id) || a.wm_class.eq_ignore_ascii_case(id));
        let icon = crate::icons::icon_for(&st.apps, id);
        let name = app
            .map(|a| a.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        ui.cv
            .fill(R::new(row.x + 2, row.y + 8, 6, 6), palette(t, i as usize));
        if ui.ic.has_app(&icon) {
            ui.app_icon(&icon, row.x + 14, row.y + 3, 16, 1.0);
        } else {
            ui.cv.icon("grid", row.x + 15, row.y + 4, 2, t.text_dim);
        }
        ui.text_in(
            PX,
            R::new(row.x + 36, row.y, row.w - 125, row.h),
            name,
            t.text,
        );
        ui.text_right(
            PX,
            R::new(row.right() - 86, row.y, 82, row.h),
            &duration(ms),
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

pub(crate) fn draw_settings(ui: &mut Ui, st: &State, b: R) {
    let h = &st.screen_time;
    let y = crate::settings::title(ui, b.x, b.y, b.w, "экранное время");
    ui.toggle(
        R::new(b.x, y, b.w, 44),
        "учитывать экранное время",
        if h.available {
            "только на этом устройстве, 31 день"
        } else {
            "доступно в niri и umbriel с поддержкой отслеживания простоя"
        },
        h.enabled(),
        if h.available || h.enabled() {
            Act::SBool("screen_time_enabled")
        } else {
            Act::Block
        },
    );
    let y = y + 49;
    ui.button(
        R::new(b.x, y, 172, 28),
        if h.clear_pending {
            "удалить историю"
        } else {
            "очистить историю"
        },
        "",
        if h.clear_pending {
            Tone::Danger
        } else {
            Tone::Plain
        },
        false,
        h.has_history(),
        Act::SCycle("screen_time_clear"),
    );
    if h.clear_pending {
        ui.button(
            R::new(b.x + 179, y, 100, 28),
            "отмена",
            "",
            Tone::Plain,
            false,
            true,
            Act::SCycle("screen_time_cancel_clear"),
        );
    }
    let note = if h.consent_revoke_failed {
        "учёт остановлен, но не удалось сохранить отключение"
    } else if h.io_error {
        "не удалось прочитать или сохранить историю"
    } else if h.clear_pending {
        "удалить всю историю?"
    } else if !h.enabled() {
        "пока выключено, ничего не учитывается"
    } else {
        "простой и блокировка не учитываются"
    };
    ui.text_in(PX, R::new(b.x, y + 34, b.w, 23), note, ui.t.text_dim);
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
        if self.st.popup_is(KIND) || crate::quick::battery_open(&self.st) {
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

    pub(crate) fn screen_time_set_range(&mut self, index: usize) {
        if self.st.popup_is(KIND) && self.st.screen_time.enabled() {
            self.st.screen_time.range_index = index.min(RANGES.len() - 1);
            self.screen_time_dirty();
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
    use crate::{app::Popup, config::Settings, gfx::Canvas, wm::Wm};

    #[test]
    fn off_hides_the_graph_and_settings_exposes_the_single_checkbox() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.screen_time = crate::screen_time::demo();
        assert!(st.screen_time.view(30).total != 0);
        st.screen_time.set_enabled(false);
        st.popup = Some(Popup {
            kind: KIND,
            out: "DEMO".into(),
        });
        let (width, height) = (742, 402);
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut pixels = vec![0xff171917; (width * height) as usize];
        let write_out =
            std::env::var_os("HIKARI_SCREEN_TIME_QA_FRAME").map(std::path::PathBuf::from);
        for settings in [false, true] {
            pixels.fill(0xff171917);
            let mut ui = Ui {
                cv: Canvas::new(&mut pixels, width, height),
                f: &mut fonts,
                ic: &mut icons,
                t: st.t,
                zones: vec![],
                ptr: None,
                down: false,
                anim: false,
                blink: false,
                tr: crate::i18n::tr,
            };
            if settings {
                crate::settabs::tab_system(&mut ui, &st, R::new(14, 14, width - 28, height - 38));
                assert_eq!(
                    ui.zones
                        .iter()
                        .filter(|z| z.act == Act::SBool("screen_time_enabled"))
                        .count(),
                    1
                );
            } else {
                crate::popups::draw(&mut ui, &st, width, height);
                assert!(!ui
                    .zones
                    .iter()
                    .any(|z| matches!(z.act, Act::ScreenTimeRange(_)) || settings_action(&z.act)));
            }
            if let Some(dir) = &write_out {
                let img = image::RgbImage::from_raw(
                    width as u32,
                    height as u32,
                    pixels
                        .iter()
                        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
                        .collect(),
                )
                .unwrap();
                img.save(dir.join(if settings {
                    "screen-time-settings-off.png"
                } else {
                    "screen-time-panel-off.png"
                }))
                .unwrap();
            }
        }
        assert_eq!(st.screen_time.view(30).total, 0);
    }

    #[test]
    fn native_panel_and_widget_share_history_and_click_zones() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.screen_time = crate::screen_time::demo();
        st.apps = [
            ("firefox", "Firefox", "firefox"),
            ("org.kde.kate", "Kate", "kate"),
            ("org.gnome.Nautilus", "Files", "org.gnome.Nautilus"),
            ("foot", "Terminal", "utilities-terminal"),
            ("org.videolan.VLC", "VLC", "vlc"),
            ("discord", "Discord", "discord"),
        ]
        .into_iter()
        .map(|(id, name, icon)| crate::icons::App {
            id: id.into(),
            name: name.into(),
            icon: icon.into(),
            ..Default::default()
        })
        .collect();

        let view = st.screen_time.view(30);
        assert_eq!(view.bars.len(), 30);
        assert!(view.total > st.screen_time.today_total());
        assert_eq!(
            view.total,
            view.bars.iter().flat_map(|x| x.values()).sum::<u64>()
        );
        let width = 742;
        let height = 402;
        let write_out =
            std::env::var_os("HIKARI_SCREEN_TIME_QA_FRAME").map(std::path::PathBuf::from);
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut pixels = vec![0xff171917; (width * height) as usize];
        st.popup = Some(Popup {
            kind: KIND,
            out: "DEMO".into(),
        });
        for i in [3, 0] {
            pixels.fill(0xff171917);
            st.screen_time.range_index = i;
            let mut ui = Ui {
                cv: Canvas::new(&mut pixels, width, height),
                f: &mut fonts,
                ic: &mut icons,
                t: st.t,
                zones: vec![],
                ptr: None,
                down: false,
                anim: false,
                blink: false,
                tr: crate::i18n::tr,
            };
            crate::popups::draw(&mut ui, &st, width, height);
            assert!(ui.zones.iter().any(|z| z.act == Act::ScreenTimeRange(3)));
            assert!(!ui.zones.iter().any(|z| settings_action(&z.act)));
            if let Some(dir) = &write_out {
                let img = image::RgbImage::from_raw(
                    width as u32,
                    height as u32,
                    pixels
                        .iter()
                        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
                        .collect(),
                )
                .unwrap();
                img.save(dir.join(if i == 0 {
                    "screen-time-today.png"
                } else {
                    "screen-time-30.png"
                }))
                .unwrap();
            }
        }
        let mut ui = Ui {
            cv: Canvas::new(&mut pixels, width, height),
            f: &mut fonts,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        widget(&mut ui, &st, R::new(0, 0, 140, 100), st.t.red);
        assert!(ui.zones.iter().any(|z| z.act == Act::Popup(KIND)));
        st.editing = true;
        ui.zones.clear();
        widget(&mut ui, &st, R::new(0, 0, 140, 100), st.t.red);
        assert!(ui.zones.is_empty());
    }
}
