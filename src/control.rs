// Панель управления: ПКМ по пустому месту бара (всплывашка «control»). Сверху — часы на обоях под
// лёгкой вуалью и аптайм системы; снизу — два вертикальных пиксельных ползунка (громкость и яркость,
// как в OSD: клетки, значок, процент) и плитки на выбор (controlTiles, от 1 до 5).
// Слева у панели — столбик вкладок: сеть, bluetooth, музыка, система, погода, календарь,
// калькулятор, часы. Каждая
// вкладка — свой вид всплывашки, окно у всех одного размера; модули бара открывают панель сразу на
// своей.

use crate::app::{App, State};
use crate::clock::local_now;
use crate::font::{self, PX};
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
fn on(st: &State, k: &str) -> bool {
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
fn uptime() -> String {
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

/// толстый ползунок: плашка, заливка идёт от значка внутри, процент — справа внутри.
/// `foot` — своё действие у значка (у громкости: выходы и микрофон)
fn hslider(ui: &mut Ui, r: R, icon: &str, v: f32, off: bool, act: Act, foot: Option<Act>) {
    let t = ui.t;
    let hov = ui.hover(r);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(t.surface, if hov { t.red } else { t.border }).bevel(true),
    );
    let inner = r.inset(2);
    // заливка не короче значка: значок всегда на ней, как в iOS
    let icon_w = 30;
    let fw = if off {
        0
    } else {
        (icon_w + ((inner.w - icon_w) as f32 * v.clamp(0.0, 1.0)).round() as i32).min(inner.w)
    };
    if fw > 0 {
        ui.cv.fill(R::new(inner.x, inner.y, fw, inner.h), t.red);
    }
    let lit = fw >= icon_w;
    ui.cv.icon(
        icon,
        inner.x + 8,
        inner.y + (inner.h - 14) / 2,
        2,
        if off {
            t.text_faint
        } else if lit {
            t.on_accent
        } else {
            t.red
        },
    );
    let pct = if off {
        "—".to_string()
    } else {
        format!("{}%", (v * 100.0).round())
    };
    // процент над заливкой — цветом на акценте, над пустым — обычным
    let pr = R::new(inner.right() - 52, inner.y, 46, inner.h);
    let over = fw >= pr.right() - 8;
    let face = font::px(12);
    let pw = ui.f.width(face, &pct);
    ui.text(
        face,
        pr.right() - pw,
        inner.y + (inner.h - ui.f.line(face)) / 2,
        &pct,
        if off {
            t.text_faint
        } else if over {
            t.on_accent
        } else {
            t.text
        },
    );
    ui.zone(r, act, Cur::Pointer);
    if let Some(f) = foot {
        ui.zone(R::new(r.x, r.y, icon_w + 2, r.h), f, Cur::Pointer);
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

/// сетка плиток: одна — на всё место, две — рядом, больше — в два ряда; неполный ряд растягивается
/// плиток в полосе внизу: столько квадратов влезает по ширине вкладки
pub const MAX_TILES: usize = 5;

pub fn draw(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let set = &st.set;
    // сверху часы на обоях во всю ширину, снизу полоса: ползунки слева, плитки справа
    const GAP: i32 = 10;
    const STRIP: i32 = 70;
    let card = R::new(b.x, b.y, b.w, b.h - STRIP - GAP);
    ui.cv.pxbox(card, &BoxStyle::new(t.code_bg, t.border));
    let inner = card.inset(2);
    ui.cv.push_clip(inner);
    if let Some(img) = &crate::wall::shown(st) {
        let k = (inner.w as f32 / img.w.max(1) as f32).max(inner.h as f32 / img.h.max(1) as f32);
        let (dw, dh) = (
            (img.w as f32 * k).ceil() as i32,
            (img.h as f32 * k).ceil() as i32,
        );
        ui.cv.image_scaled(
            img,
            R::new(
                inner.x + (inner.w - dw) / 2,
                inner.y + (inner.h - dh) / 2,
                dw,
                dh,
            ),
            1.0,
        );
    }
    ui.cv.fill(inner, hikari_px::face::veil(&t, Some(0.45)));
    ui.cv.pop_clip();
    // щелчок по обоям — выбор обоев; шестерёнка и кофеин — свои кнопки поверх
    let gear = R::new(card.right() - 38, card.y + 10, 28, 28);
    let coffee = R::new(card.right() - 118, card.bottom() - 40, 106, 28);
    let on_btn = ui.hover(gear) || (set.control_coffee && ui.hover(coffee));
    if ui.hover(card) && !on_btn {
        ui.cv.outline(card, t.red, 2);
    }
    ui.zone(card, Act::CtlWall, Cur::Pointer);
    let tm = local_now();
    let face = font::px(64);
    let time = hikari_px::time::hm(&tm, set.control_seconds);
    let (lx, ty) = (card.x + 18, card.y + 16);
    ui.text(face, lx, ty, &time, t.text_hi);
    if set.control_date {
        let date = crate::tf!(
            "{}, {} {}",
            "{}, {} {}",
            crate::i18n::tr(crate::clock::RU_DAY_FULL[tm.wday as usize]),
            tm.day,
            crate::i18n::tr(crate::clock::RU_MON[(tm.mon - 1) as usize])
        );
        let ly = ty + ui.f.line(face) + 4;
        ui.text_in(PX, R::new(lx, ly, card.w - 80, 18), &date, t.text);
    }
    if set.control_uptime {
        // заметнее тусклого, но не как основной текст
        let right = if set.control_coffee { coffee.x - 8 } else { card.right() - 12 };
        ui.text_in(
            PX,
            R::new(lx, card.bottom() - 34, (right - lx).max(0), 18),
            &uptime(),
            t.text_dim.lerp(t.text, 0.5),
        );
    }
    if set.control_coffee {
        ui.button(
            coffee,
            "кофеин",
            "coffee",
            if st.caffeine.on {
                crate::ui::Tone::Primary
            } else {
                crate::ui::Tone::Plain
            },
            false,
            true,
            Act::Caffeine,
        );
    }
    // шестерёнка: настройки закрыты — открыть, открыты — перевести на них фокус
    let gh = ui.hover(gear);
    if gh {
        ui.cv
            .pxbox(gear, &BoxStyle::new(t.surface_hi, t.red).bevel(true));
    }
    ui.cv.icon(
        "gear",
        gear.x + (gear.w - 14) / 2,
        gear.y + (gear.h - 14) / 2,
        2,
        if gh { t.text_hi } else { t.text },
    );
    ui.zone(gear, Act::CtlSettings, Cur::Pointer);

    // полоса снизу
    let strip = R::new(b.x, card.bottom() + GAP, b.w, STRIP);
    ui.cv.pxbox(strip, &BoxStyle::new(t.surface.alpha(0.6), t.border));
    let sl: Vec<&str> = set
        .control_sliders
        .iter()
        .filter_map(|k| SLIDERS.iter().find(|x| x.0 == k).map(|x| x.0))
        .collect();
    let tiles: Vec<(&String, &str, &str)> = set
        .control_tiles
        .iter()
        .filter_map(|k| TILES.iter().find(|x| x.0 == k).map(|x| (k, x.1, x.2)))
        .collect();
    let side = STRIP - 16;
    let nt = tiles.len().min(MAX_TILES) as i32;
    // место под плитки всегда на все пять: ползунки не растягиваются, когда плиток мало
    let slots = MAX_TILES as i32;
    let tiles_w = slots * side + (slots - 1) * GAP;
    let used_w = if nt > 0 { nt * side + (nt - 1) * GAP } else { 0 };
    // ползунки занимают всё, что слева от плиток
    let sx = strip.x + 8;
    let sw = if sl.is_empty() {
        0
    } else if nt > 0 {
        strip.w - 16 - tiles_w - 2 * GAP - 1
    } else {
        strip.w - 16
    };
    let a = &st.audio;
    if !sl.is_empty() {
        let n = sl.len() as i32;
        let gap = 6;
        let sh = ((strip.h - 16 - (n - 1) * gap) / n).clamp(14, 30);
        let total = n * sh + (n - 1) * gap;
        let mut y = strip.y + (strip.h - total) / 2;
        for k in sl {
            let r = R::new(sx, y, sw, sh);
            match k {
                "vol" => hslider(
                    ui,
                    r,
                    if a.muted { "mute" } else { "speaker" },
                    a.volume as f32,
                    a.muted,
                    Act::CtlVolH,
                    Some(Act::CtlOut(!st.ctl_out)),
                ),
                "mic" => hslider(
                    ui,
                    r,
                    if a.mic_muted { "mute" } else { "mic" },
                    a.mic as f32,
                    a.mic_muted,
                    Act::MicSlider,
                    Some(Act::MicMute),
                ),
                _ => match st.leds.bright {
                    Some(v) => hslider(ui, r, "sun", v, false, Act::CtlBrightH, None),
                    None => hslider(ui, r, "sun", 0.0, true, Act::Block, None),
                },
            }
            y += sh + gap;
        }
        if nt > 0 {
            ui.cv.fill(
                R::new(sx + sw + GAP, strip.y + 10, 1, strip.h - 20),
                t.border,
            );
        }
    }
    // плитки — квадраты, одни значки; без ползунков — по центру полосы
    // плитки — по центру своего места (без ползунков — по центру полосы)
    let x0 = if sw > 0 {
        strip.right() - 8 - tiles_w + (tiles_w - used_w) / 2
    } else {
        strip.x + (strip.w - used_w) / 2
    };
    let ty = strip.y + 8;
    for (i, (k, name, icon)) in tiles.into_iter().take(MAX_TILES).enumerate() {
        let rr = R::new(x0 + i as i32 * (side + GAP), ty, side, side);
        tile_face(ui, st, rr, k, name, icon);
        ui.zone(rr, Act::CtlTile(k.clone()), Cur::Pointer);
    }
    if st.ctl_out {
        out_cards(ui, st, b, R::new(sx, strip.y, 0, strip.h));
    }
}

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

/// карточки поверх панели у ползунка громкости: внизу «выход» (устройства, разъёмы карты), над
/// ней «микрофон». Щелчок мимо — закрыть; сама панель остаётся
fn out_cards(ui: &mut Ui, st: &State, b: R, vol: R) {
    let t = ui.t;
    let a = &st.audio;
    // мимо карточек — закрыть их (зона под карточками: последние зоны важнее)
    ui.zone(b, Act::CtlOut(false), Cur::Default);
    let sink_rows: Vec<(String, String, Act)> = a
        .sinks
        .iter()
        .map(|d| (d.name.clone(), crate::audio::label(&st.set, d), Act::Sink(d.name.clone())))
        .collect();
    let port_rows: Vec<(String, String, Act)> = a
        .sinks
        .iter()
        .find(|s| s.name == a.sink)
        .filter(|s| s.ports.len() > 1)
        .map(|s| {
            s.ports
                .iter()
                .map(|p| (p.name.clone(), p.desc.clone(), Act::SinkPort(s.name.clone(), p.name.clone())))
                .collect()
        })
        .unwrap_or_default();
    let cur_port = a
        .sinks
        .iter()
        .find(|s| s.name == a.sink)
        .map(|s| s.port.clone())
        .unwrap_or_default();
    let src_rows: Vec<(String, String, Act)> = a
        .sources
        .iter()
        .map(|d| (d.name.clone(), crate::audio::label(&st.set, d), Act::Source(d.name.clone())))
        .collect();
    const ROW: i32 = 24;
    let w = 230;
    // над полосой ползунков, от её левого края
    let x = vol.x;
    let rows = |n: usize| n.min(4) as i32;
    let out_n = rows(sink_rows.len()).max(1) + rows(port_rows.len());
    let out_h = 34 + out_n * ROW + if port_rows.is_empty() { 0 } else { 8 } + 8;
    let mic_h = 34 + rows(src_rows.len()).max(1) * ROW + 8;
    // низ «выхода» — у значка громкости, «микрофон» — над ним
    let out_r = R::new(x, (vol.y - 6 - out_h).max(b.y + mic_h + 6), w, out_h);
    let mic_r = R::new(x, out_r.y - 6 - mic_h, w, mic_h);
    card(ui, mic_r, if a.mic_muted { "mute" } else { "mic" }, "микрофон", Some(Act::MicMute));
    let mut y = mic_r.y + 34;
    if src_rows.is_empty() {
        ui.text_in(PX, R::new(mic_r.x + 10, y, w - 20, ROW), "нет микрофона", t.text_faint);
    }
    for r in src_rows.iter().take(4) {
        pick_row(ui, R::new(mic_r.x + 4, y, w - 8, ROW - 2), &r.1, r.0 == a.source, r.2.clone());
        y += ROW;
    }
    card(ui, out_r, if a.muted { "mute" } else { "speaker" }, "выход", Some(Act::VolMute));
    let mut y = out_r.y + 34;
    if sink_rows.is_empty() {
        ui.text_in(PX, R::new(out_r.x + 10, y, w - 20, ROW), "нет выходов", t.text_faint);
    }
    for r in sink_rows.iter().take(4) {
        pick_row(ui, R::new(out_r.x + 4, y, w - 8, ROW - 2), &r.1, r.0 == a.sink, r.2.clone());
        y += ROW;
    }
    if !port_rows.is_empty() {
        ui.cv.fill(R::new(out_r.x + 10, y + 3, w - 20, 1), t.border);
        y += 8;
        for r in port_rows.iter().take(4) {
            pick_row(ui, R::new(out_r.x + 4, y, w - 8, ROW - 2), &r.1, r.0 == cur_port, r.2.clone());
            y += ROW;
        }
    }
}

/// рамка карточки, заголовок со значком (щелчок по значку — выключить звук)
fn card(ui: &mut Ui, r: R, icon: &str, title: &str, act: Option<Act>) {
    let t = ui.t;
    // непрозрачная: панель под ней не просвечивает
    ui.cv.fill(r, t.bg.alpha(1.0));
    ui.cv.pxbox(r, &BoxStyle::new(t.surface.alpha(1.0), t.red).bevel(true));
    // карточка ловит щелчки — под ней панель не срабатывает
    ui.zone(r, Act::Block, Cur::Default);
    let ir = R::new(r.x + 6, r.y + 6, 24, 22);
    let hov = ui.hover(ir);
    ui.cv.icon(icon, ir.x + 5, ir.y + 4, 2, if hov { t.text_hi } else { t.red });
    if let Some(a) = act {
        ui.zone(ir, a, Cur::Pointer);
    }
    ui.text_in(PX, R::new(r.x + 34, r.y + 6, r.w - 40, 22), title, t.text);
    ui.cv.fill(R::new(r.x + 6, r.y + 30, r.w - 12, 1), t.border);
}

fn pick_row(ui: &mut Ui, r: R, label: &str, on: bool, act: Act) {
    let t = ui.t;
    let hov = ui.hover(r);
    if on || hov {
        ui.cv.fill(r, if on { t.surface_hi } else { t.surface_hi.lerp(t.surface, 0.5) });
    }
    ui.cv.fill(R::new(r.x + 6, r.cy() - 3, 6, 6), if on { t.ember } else { t.border });
    ui.text_in(PX, R::new(r.x + 20, r.y, r.w - 24, r.h), label, if on { t.text_hi } else { t.text });
    ui.zone(r, act, Cur::Pointer);
}

impl App {
    /// ПКМ по пустому месту бара: открыть панель (открыта — закрыть)
    pub fn toggle_control(&mut self, out: &str, at: (i32, i32)) {
        self.open_popup("control", out, at);
    }

    /// ползунок громкости: на экране сразу, системе — следом
    pub fn ctl_volume(&mut self, v: f64) {
        let v = v.clamp(0.0, 1.0);
        self.st.audio.volume = v;
        self.st.ctl_hold = Some(std::time::Instant::now() + std::time::Duration::from_millis(1200));
        self.st.flow_volume.manual_override();
        crate::audio::set_volume(v);
        self.dirty(&crate::app::SKind::Popup);
    }

    pub fn ctl_brightness(&mut self, v: f32) {
        let v = v.clamp(0.01, 1.0);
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
