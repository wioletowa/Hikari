// Страницы панели управления: столбик вкладок (сеть, bluetooth, музыка, система, погода, календарь,
// калькулятор, часы), окно у всех одного размера; модули бара открывают сразу свою. Главная страница
// («control») — своя, в ctlpanel.rs.

use crate::app::{App, State};
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Ui};

/// вкладки панели: вид всплывашки, значок, подпись
pub const TABS: &[(&str, &str, &str)] = &[
    ("control", "grid", "панель"),
    ("net", "wifi", "сеть"),
    ("bt", "bt", "Bluetooth"),
    ("media", "music", "музыка"),
    ("sys", "cpu", "система"),
    ("weather", "cloud", "погода"),
    ("cal", "cal", "календарь"),
    ("calc", "calc", "калькулятор"),
    ("clock", "clock", "часы"),
    (crate::screen_time_ui::KIND, "chart", "экранное время"),
];
/// содержимое любой вкладки — один размер окна на всю панель
pub const TAB_SIZE: (i32, i32) = (660, 372);
/// ширина столбика вкладок с отступом до содержимого
pub const RAIL: i32 = 44;

/// Страницы прежней панели отключены: код ждёт переделки под новую, а пока любая из них ведёт
/// на главную
pub const OLD_PAGES: bool = false;

pub fn is_tab(kind: &str) -> bool {
    TABS.iter().any(|t| t.0 == kind)
}

/// страницы ленты по настройкам: главная всегда первая, остальные — выбранные, в порядке TABS
pub fn pages(set: &crate::config::Settings) -> Vec<&'static (&'static str, &'static str, &'static str)> {
    TABS.iter()
        .filter(|t| t.0 == "control" || set.control_pages.iter().any(|p| p == t.0))
        .collect()
}

/// соседняя вкладка (колесо над столбиком)
pub fn tab_step(set: &crate::config::Settings, kind: &str, up: bool) -> &'static str {
    let v = pages(set);
    let i = v.iter().position(|t| t.0 == kind).unwrap_or(0);
    let n = v.len();
    v[if up { (i + n - 1) % n } else { (i + 1) % n }].0
}

/// столбик вкладок: значки сверху вниз, открытая — на плашке акцента
pub fn rail(ui: &mut Ui, set: &crate::config::Settings, kind: &str, r: R) {
    let t = ui.t;
    let tabs = pages(set);
    let n = tabs.len() as i32;
    // сверху вниз ровными клетками; мало страниц — не растягиваем на всю высоту
    let cell = ((r.h - (n - 1) * 4) / n.max(1)).min(36);
    let gap = if n > 1 {
        ((r.h - n * cell) / (n - 1)).min(14)
    } else {
        0
    };
    for (i, (k, icon, _)) in tabs.into_iter().enumerate() {
        let c = R::new(r.x, r.y + i as i32 * (cell + gap), r.w, cell);
        let on = *k == kind;
        let hov = ui.hover(c);
        if on {
            ui.cv.pxbox(c, &BoxStyle::new(t.red, t.ember).bevel(true));
        } else if hov {
            ui.cv.pxbox(c, &BoxStyle::new(t.surface_hi, t.border));
        }
        let fg = if on {
            t.on_accent
        } else if hov {
            t.text_hi
        } else {
            t.text_dim
        };
        ui.cv
            .icon(icon, c.x + (c.w - 14) / 2, c.y + (c.h - 14) / 2, 2, fg);
        ui.zone(c, Act::CtlTab(k), Cur::Pointer);
    }
    ui.cv.fill(R::new(r.right() + 3, r.y, 1, r.h), t.border);
}

/// плитки: ключ, подпись, значок
pub const TILES: &[(&str, &str, &str)] = &[
    ("wifi", "Wi-Fi", "wifi"),
    ("bt", "Bluetooth", "bt"),
    ("dnd", "не беспокоить", "bellx"),
    ("night", "ночной свет", "bulb"),
    ("mic", "микрофон", "mic"),
    ("theme", "светлая тема", "sun"),
    ("mute", "звук", "speaker"),
    ("lock", "заблокировать", "lock"),
    ("power", "питание", "power"),
];

/// ползунки внизу панели: ключ, подпись
pub const SLIDERS: &[(&str, &str)] = &[("vol", "звук"), ("bright", "яркость"), ("mic", "микрофон")];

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

/// значок и подпись плитки: у темы — по тому, какая сейчас
fn face_of(
    st: &State,
    k: &str,
    name: &'static str,
    icon: &'static str,
) -> (&'static str, &'static str) {
    match k {
        "theme" if st.set.light => ("sun", "светлая тема"),
        "theme" => ("moon", "тёмная тема"),
        "dnd" if !st.quiet() => ("bell", name),
        "mute" if st.audio.muted => ("mute", name),
        _ => (icon, name),
    }
}

/// плиток в полосе внизу: столько квадратов влезает по ширине вкладки
pub const MAX_TILES: usize = 5;

/// плитка панели: квадрат со значком, горящая — на акценте (и для образца в настройках)
pub fn tile_face(ui: &mut Ui, st: &State, rr: R, k: &str, name: &'static str, icon: &'static str) {
    let t = ui.t;
    let (icon, _) = face_of(st, k, name, icon);
    let lit = on(st, k);
    let hov = ui.hover(rr);
    ui.cv.pxbox(
        rr,
        &BoxStyle::new(
            if lit {
                t.red
            } else if hov {
                t.surface_hi
            } else {
                t.surface
            },
            if lit {
                t.ember
            } else if hov {
                t.red
            } else {
                t.border
            },
        )
        .bevel(true),
    );
    let k_icon = if rr.w >= 44 { 4 } else { 2 };
    let isz = 7 * k_icon;
    ui.cv.icon(
        icon,
        rr.x + (rr.w - isz) / 2,
        rr.y + (rr.h - isz) / 2,
        k_icon,
        if lit { t.on_accent } else { t.text },
    );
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
