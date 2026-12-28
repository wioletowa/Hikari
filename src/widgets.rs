// Виджеты рабочего стола: свой слой bottom (над обоями, под окнами). Каждый — со своими
// настройками (вид графика, анимация, размер, цвет, подложка…): ПКМ по виджету или
// настройки → виджеты. В режиме расстановки таскаются мышью по сетке 8 px.

use crate::app::{App, SKind, State};
use crate::clock::{local_now, RU_DAY_FULL, RU_MON, RU_MON_NOM};
use crate::config::Widget;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, RoundBox, C, R};
use crate::menu::{MAct, MItem, MenuState};
use crate::theme::{Theme, WHITE};
use crate::ui::{Act, Cur, Tone, Ui};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};

pub const KINDS: &[(&str, &str)] = &[
    ("clock", "часы"),
    ("tileclock", "плиточные часы"),
    ("btbattery", "заряд Bluetooth"),
    ("graph", "график"),
    ("net", "сеть"),
    ("media", "музыка"),
    ("photo", "фото"),
    (crate::screen_time_ui::KIND, "экранное время"),
    ("plugin", "плагин"),
    ("cal", "календарь"),
    ("timer", "таймер"),
    ("notes", "заметки"),
    ("wallclock", "часы"),
];
pub const SOURCES: &[(&str, &str)] = &[
    ("cpu", "процессор"),
    ("ram", "память"),
    ("temp", "температура"),
    ("gpu", "видеокарта"),
];
pub const STYLES: &[(&str, &str)] = &[
    ("bars", "столбики"),
    ("line", "линия"),
    ("blocks", "клетки"),
    ("wave", "волна"),
    ("dots", "точки"),
];
pub const ANIMS: &[(&str, &str)] = &[
    ("scroll", "бегущий"),
    ("rise", "рост"),
    ("flicker", "мерцание"),
    ("none", "без анимации"),
];
pub const SIZES: &[(&str, &str)] = &[("s", "маленький"), ("m", "средний"), ("l", "большой")];
/// у виджета музыки есть ещё квадратный: шириной с календарь и средние часы
pub const MEDIA_SIZES: &[(&str, &str)] = &[
    ("s", "маленький"),
    ("m", "средний"),
    ("l", "большой"),
    ("sq", "квадратный"),
];

/// стили виджета музыки
pub const MEDIA_LOOKS: &[(&str, &str)] = &[
    ("eq", "обычный"), ("card", "карточка"), ("cover", "обложка"), ("dot", "точечный"),
];
pub const TILE_DIRECTIONS: &[(&str, &str)] = &[
    ("horizontal", "горизонтально"), ("vertical", "вертикально"),
];

pub fn styled_media(w: &Widget) -> bool {
    w.kind == "media" && matches!(media_look(w), "cover" | "dot")
}
/// что слева у карточки музыки: обложка или пластинка (из угла, крупно)
pub const DISCS: &[(&str, &str)] = &[
    ("cover", "обложка"),
    ("corner", "из угла"),
    ("big", "крупно"),
];
/// пройденная часть полосы у карточки музыки
pub const PROGRESS: &[(&str, &str)] = &[
    ("snake", "змейка"),
    ("flat", "плоская"),
];

/// стиль виджета музыки (пусто — обычный)
pub fn media_look(w: &Widget) -> &str {
    if w.look.is_empty() {
        "eq"
    } else {
        &w.look
    }
}

/// размеры, что есть у этого виджета
pub fn sizes_of(w: &Widget) -> &'static [(&'static str, &'static str)] {
    let kind = w.kind.as_str();
    if kind == "media" && media_look(w) == "eq" {
        MEDIA_SIZES
    } else if kind == "wallclock" {
        crate::wallclock::SIZES
    } else {
        SIZES
    }
}
pub const COLORS: &[(&str, &str)] = &[
    ("accent", "акцент"),
    ("bright", "яркий"),
    ("blue", "синий"),
    ("cyan", "голубой"),
    ("teal", "бирюзовый"),
    ("ok", "зелёный"),
    ("warn", "жёлтый"),
    ("orange", "оранжевый"),
    ("coral", "красный"),
    ("pink", "розовый"),
    ("violet", "фиолетовый"),
    ("text", "белый"),
];

pub fn name_of(list: &[(&'static str, &'static str)], id: &str) -> &'static str {
    list.iter().find(|x| x.0 == id).map(|x| x.1).unwrap_or("?")
}

pub fn color(t: &Theme, c: &str) -> C {
    let col = match c {
        "bright" => return t.ember,
        "ok" => return t.ok,
        "warn" => return t.warn,
        "text" => return t.text,
        "blue" => C::hex(0x4a9eff),
        "cyan" => C::hex(0x38d2e8),
        "teal" => C::hex(0x2dd4bf),
        "orange" => C::hex(0xff8a3d),
        "coral" => C::hex(0xf05252),
        "pink" => C::hex(0xf472b6),
        "violet" => C::hex(0xa78bfa),
        _ => {
            if c.starts_with('#') {
                if let Some(rgb) = crate::theme::parse_hex(c) {
                    return C(0xff00_0000 | rgb);
                }
            }
            return t.red;
        }
    };
    if t.light {
        col.lerp(C::hex(0x0b0909), 0.22)
    } else {
        col
    }
}

/// цвет виджета: из обоев под ним (`wall`), свой `#hex` или из палитры
pub fn widget_color(t: &Theme, st: &State, w: &Widget) -> C {
    if w.color == "wall" {
        return st.widget_tint.get(&w.id).copied().unwrap_or(t.red);
    }
    color(t, &w.color)
}

/// чернила строки: сдвиг от верха строки до первого закрашенного ряда, высота, сдвиг слева и
/// ширина закрашенного (без пустого хвоста последней буквы). Цифры меряются общей рамкой всех
/// цифр: часы не прыгают ни вбок, ни по высоте, когда одна цифра сменяет другую
fn ink(f: &mut crate::font::Fonts, face: crate::font::Face, s: &str) -> (i32, i32, i32, i32) {
    let digits = f.digit_box(face);
    ink_with(f, face, s, digits)
}

/// чернила ровно этой строки — для чисел, которые не меняются на глазах
fn ink_exact(f: &mut crate::font::Fonts, face: crate::font::Face, s: &str) -> (i32, i32, i32, i32) {
    ink_with(f, face, s, None)
}

fn ink_with(
    f: &mut crate::font::Fonts, face: crate::font::Face, s: &str,
    digits: Option<(i32, i32, i32, i32)>,
) -> (i32, i32, i32, i32) {
    let asc = f.ascent(face);
    let (mut top, mut bot, mut left, mut right, mut pen) =
        (i32::MAX, i32::MIN, i32::MAX, i32::MIN, 0);
    for ch in s.chars() {
        let own = f
            .glyph(face, ch)
            .filter(|g| g.w > 0 && g.h > 0)
            .map(|g| (g.left, g.left + g.w, g.top, g.top + g.h));
        let own = if ch.is_ascii_digit() { digits.or(own) } else { own };
        if let Some((l, r, t, b)) = own {
            top = top.min(asc + t);
            bot = bot.max(asc + b);
            left = left.min(pen + l);
            right = right.max(pen + r);
        }
        pen += f.advance(face, ch);
    }
    if top == i32::MAX {
        return (0, f.line(face), 0, pen);
    }
    (top, bot - top, left, right - left)
}

const GAP: i32 = 10;

/// стили часов (поле style): «цифры» — исходный вид, остальные рисует clock_styled
pub const CLOCK_STYLES: &[(&str, &str)] = &[
    ("digits", "цифры"),
    ("stack", "стопка"),
    ("arc", "дуга"),
    ("matrix", "Терминал"),
    ("monoblock", "Моноблок"),
    ("standby", "StandBy"),
    ("expressive", "Expressive Stack"),
    ("day", "полоса дня"),
    ("wave", "волнистый"),
    ("tonal", "тональный"),
    ("analog", "стрелки"),
];

pub fn clock_style_of(w: &Widget) -> &str {
    clock_style(w)
}

fn clock_style(w: &Widget) -> &str {
    let s = match w.style.as_str() {
        "terminal" => "matrix",
        s => s,
    };
    if CLOCK_STYLES.iter().any(|x| x.0 == s) {
        s
    } else {
        "digits"
    }
}

pub(crate) fn modern_clock_face(w: &Widget) -> bool {
    matches!(w.kind.as_str(), "clock" | "wallclock")
        && matches!(clock_style(w), "matrix" | "monoblock" | "standby" | "expressive")
}

pub(crate) fn clock_face_shows_seconds(w: &Widget) -> bool {
    !modern_clock_face(w) || clock_style(w) == "matrix"
}

pub(crate) const TERMINAL_INKS: &[(&str, &str)] = &[("white", "белые"), ("black", "чёрные")];

fn expressive_values(t: &Theme) -> [C; 2] {
    if t.light {
        [C::hex(0x653c87), C::hex(0x315b8e)]
    } else {
        [C::hex(0xddbbf9), C::hex(0xa8cffa)]
    }
}

pub(crate) fn expressive_inks(t: &Theme, w: &Widget) -> [C; 2] {
    let auto = expressive_values(t);
    let resolve = |value: &str, fallback| {
        if COLORS.iter().any(|&(v, _)| v == value) || crate::theme::parse_hex(value).is_some() {
            if let Some(rgb) = crate::theme::parse_hex(value) {
                C::hex(rgb)
            } else {
                color(t, value)
            }
        } else {
            fallback
        }
    };
    [
        resolve(&w.expressive_hours_color, auto[0]),
        resolve(&w.expressive_minutes_color, auto[1]),
    ]
}

fn size_k(w: &Widget) -> usize {
    match w.size.as_str() {
        "s" => 0,
        "l" => 2,
        _ => 1,
    }
}

const MX_CELL: [i32; 3] = [8, 12, 16];
const ARC_D: [i32; 3] = [120, 160, 220];
const WAVE_D: [i32; 3] = [130, 170, 230];
/// матрица с секундами: 17 клеток «чч:мм», клетка зазора и «сс» клетками вдвое мельче (7 полуклеток)
const MX_COLS_SEC: i32 = 22;

fn date_line() -> String {
    let tm = local_now();
    let ap = hikari_px::time::ampm(&tm);
    if !ap.is_empty() {
        return format!("{ap} · {}", date_plain(&tm));
    }
    date_plain(&tm)
}

/// строка даты, что влезает в maxw: полная, а если широка (крупный шрифт) — короче ступенями:
/// короткий день недели, без AM/PM, без дня недели, «15.12»
fn date_fit(f: &mut crate::font::Fonts, maxw: i32) -> String {
    let tm = local_now();
    let ap = hikari_px::time::ampm(&tm);
    let mon = crate::i18n::tr(RU_MON[(tm.mon - 1) as usize]);
    let short = format!("{}, {} {}", crate::i18n::tr(crate::clock::RU_DAY[tm.wday as usize]), tm.day, mon);
    let with_ap = |d: &str| {
        if ap.is_empty() {
            d.to_string()
        } else {
            format!("{ap} · {d}")
        }
    };
    let cands = [
        date_line(),
        with_ap(&short),
        short,
        format!("{} {}", tm.day, mon),
        format!("{:02}.{:02}", tm.day, tm.mon),
    ];
    let last = cands.len() - 1;
    for (i, c) in cands.into_iter().enumerate() {
        if i == last || ink(f, PX, &c).3 <= maxw {
            return c;
        }
    }
    unreachable!()
}

fn date_plain(tm: &crate::clock::Tm) -> String {
    crate::tf!(
        "{}, {} {}",
        "{}, {} {}",
        crate::i18n::tr(RU_DAY_FULL[tm.wday as usize]),
        tm.day,
        crate::i18n::tr(RU_MON[(tm.mon - 1) as usize])
    )
}

/// размер часов по умолчанию (s | m | l), без поля под тень +4; растянутые — свой w×h
pub fn clock_size(w: &Widget, f: &mut crate::font::Fonts) -> (i32, i32) {
    if w.w > 0 && w.h > 0 {
        return (w.w.max(CLOCK_MIN.0), w.h.max(CLOCK_MIN.1));
    }
    let k = size_k(w);
    let pad = if w.frame { 16 } else { 4 };
    let date_h = if w.clock_date() { GAP + 16 } else { 0 };
    let dw = if w.clock_date() {
        ink(f, PX, &date_line()).3
    } else {
        0
    };
    match clock_style(w) {
        "stack" => {
            let i = ink(f, font::px([64, 96, 128][k]), "00");
            let sec = if w.seconds {
                ink(f, font::px([32, 48, 64][k]), "00").1 + GAP
            } else {
                0
            };
            (
                i.3.max(dw) + 2 * pad,
                2 * i.1 + GAP + sec + date_h + 2 * pad,
            )
        }
        "arc" | "analog" => (ARC_D[k] + 2 * pad, ARC_D[k] + 2 * pad),
        "tonal" => {
            let i = ink(f, font::px([48, 64, 96][k]), "00:00");
            let chip = if w.clock_date() { GAP + 22 } else { 0 };
            (
                (i.3 + 40).max(dw + 40) + 2 * pad,
                i.1 + 28 + GAP + 6 + chip + 2 * pad,
            )
        }
        "wave" => (WAVE_D[k] + 2 * pad, WAVE_D[k] + 2 * pad),
        "matrix" => {
            let c = MX_CELL[k];
            let cols = if w.seconds { MX_COLS_SEC } else { 17 };
            (
                (cols * c - 2).max(dw) + 2 * pad,
                5 * c - 2 + date_h + 2 * pad,
            )
        }
        "monoblock" | "standby" => {
            ([260, 340, 460][k] + 2 * pad, [92, 130, 170][k] + date_h + 2 * pad)
        }
        "expressive" => ([126, 172, 224][k] + 2 * pad, [166, 236, 300][k] + date_h + 2 * pad),
        "day" => {
            let i = ink(
                f,
                font::px([32, 48, 64][k]),
                if w.seconds { "00:00:00" } else { "00:00" },
            );
            (
                [180, 240, 320][k].max(i.3) + 2 * pad,
                i.1 + GAP + 8 + 6 + 16 + date_h + 2 * pad,
            )
        }
        _ => {
            let i = ink(f, font::px([48, 64, 96][k]), "00:00");
            let sec = if w.seconds { GAP + 4 } else { 0 };
            (i.3.max(dw) + 2 * pad, i.1 + sec + date_h + 2 * pad)
        }
    }
}

/// меньше не сжимается: цифры ещё читаются
pub const CLOCK_MIN: (i32, i32) = (96, 56);

/// самый крупный пиксельный кегль (шаг 8 px), при котором s влезает в maxw×maxh
fn fit_face(f: &mut crate::font::Fonts, s: &str, maxw: i32, maxh: i32) -> crate::font::Face {
    let i = ink(f, font::px(16), s);
    let k = (maxw as f32 / i.3.max(1) as f32).min(maxh as f32 / i.1.max(1) as f32);
    let mut n = ((k * 16.0) as i32 / 8 * 8).clamp(16, 640);
    // мерка на 16 px — только прикидка: не всякий шрифт растёт ровно с кеглем (глифы округляются
    // по-разному), поэтому крупный кегль проверяем настоящим замером и уменьшаем, пока не влезет
    while n > 16 {
        let i = ink(f, font::px(n as u16), s);
        if i.3 <= maxw && i.1 <= maxh {
            break;
        }
        n -= 8;
    }
    font::px(n as u16)
}

fn ink_center(ui: &mut Ui, face: crate::font::Face, cx: i32, y: i32, s: &str, c: C) -> i32 {
    let i = ink(ui.f, face, s);
    ui.text(face, cx - i.3 / 2 - i.2, y - i.0, s, c);
    i.1
}

/// часы любого стиля, вписанные в рамку r (свои поля внутри): растягиваются как угодно —
/// всё содержимое по центру, кегль и клетки — самые крупные, что влезают
pub fn clock_fit(ui: &mut Ui, w: &Widget, r: R, c: C) {
    clock_fit_with_contrast(ui, w, r, c, None);
}

pub(crate) fn clock_fit_with_contrast(
    ui: &mut Ui, w: &Widget, r: R, c: C,
    contrast: Option<&crate::widget_clock_contrast::Source<'_>>,
) {
    let t = ui.t;
    let tm = local_now();
    let style = clock_style(w);
    if modern_clock_face(w) {
        let hm = [hikari_px::time::hour(&tm), tm.min];
        let pad = (r.w.min(r.h) / 18).clamp(1, if w.frame { 12 } else { 6 });
        let inner = r.inset(pad);
        if inner.empty() {
            return;
        }
        let date = w.clock_date().then(|| date_fit(ui.f, inner.w.saturating_sub(8)));
        ui.cv.push_clip(r);
        match style {
            "matrix" => crate::widget_clock_matrix::draw_terminal(
                ui, inner, hm, w.seconds.then_some(tm.sec), date.as_deref(), w.terminal_black,
            ),
            "monoblock" => crate::widget_clock_matrix::draw_monoblock(ui, inner, hm, date.as_deref(), c, contrast),
            "standby" => crate::widget_clock_bold::draw_standby(ui, inner, hm, date.as_deref(), c),
            "expressive" => crate::widget_clock_bold::draw_expressive(
                ui, inner, hm, date.as_deref(), expressive_inks(&t, w),
            ),
            _ => {}
        }
        ui.cv.pop_clip();
        return;
    }
    let pad = if w.frame {(r.w.min(r.h)/10).clamp(4,16)} else {4};
    let inner = R::new(r.x + pad, r.y + pad, r.w - 2 * pad, r.h - 2 * pad);
    let (hh, mm) = (format!("{:02}", hikari_px::time::hour(&tm)), format!("{:02}", tm.min));
    let hm = format!("{}:{}", hh, mm);
    let blink = w.seconds && tm.sec % 2 == 1;
    let date = w.clock_date().then(|| date_fit(ui.f, inner.w));
    let date_h = if date.is_some() { GAP + 12 } else { 0 };
    // блок часов (без даты): высота считается заранее — всё вместе ставится по середине
    let avail_h = inner.h - date_h;
    let cx = inner.x + inner.w / 2;
    let draw_date = |ui: &mut Ui, top: i32| {
        if let Some(d) = &date {
            ink_center(ui, PX, cx, top + GAP, d, t.text_dim);
        }
    };
    match style {
        "stack" => {
            // секунды — третьей строкой вдвое мельче, цветом акцента
            let parts = if w.seconds { 5 } else { 4 };
            let face = fit_face(
                ui.f,
                "00",
                inner.w,
                (avail_h - GAP * (parts - 3)) * 2 / parts,
            );
            let h1 = ink(ui.f, face, "00").1;
            let sface = font::px((face.px / 2 / 8 * 8).max(16));
            let sh = if w.seconds {
                ink(ui.f, sface, "00").1 + GAP
            } else {
                0
            };
            let y = inner.y + (avail_h - (2 * h1 + GAP + sh)) / 2;
            ink_center(ui, face, cx, y, &hh, t.text);
            ink_center(ui, face, cx, y + h1 + GAP, &mm, c);
            if w.seconds {
                ink_center(
                    ui,
                    sface,
                    cx,
                    y + 2 * h1 + 2 * GAP,
                    &format!("{:02}", tm.sec),
                    t.text_dim,
                );
            }
            draw_date(ui, y + 2 * h1 + GAP + sh);
        }
        "arc" | "wave" => {
            let d = inner.w.min(inner.h);
            let (ccx, ccy) = (cx, inner.y + inner.h / 2);
            if style == "arc" {
                let rad = d as f32 / 2.0 - 4.0;
                // 60 клеток по дуге 270° (снизу открыта): секунды или минуты часа
                let frac = if w.seconds {
                    tm.sec as f32 / 60.0
                } else {
                    tm.min as f32 / 60.0
                };
                let sz = (d / 40).clamp(2, 8);
                for i in 0..60 {
                    let a = (135.0 + 270.0 * i as f32 / 59.0).to_radians();
                    let (x, y) = (ccx as f32 + rad * a.cos(), ccy as f32 + rad * a.sin());
                    let on = (i as f32) < frac * 60.0 + 0.5;
                    ui.cv.fill(
                        R::new(x as i32 - sz / 2, y as i32 - sz / 2, sz, sz),
                        if on { c } else { t.border.fade(0.6) },
                    );
                }
                let face = fit_face(ui.f, &hm, d * 3 / 5, d / 4);
                let th = ink(ui.f, face, &hm).1;
                let ty = ccy - th / 2 - if w.clock_date() { 8 } else { 0 };
                ink_center(ui, face, ccx, ty, &hm, t.text);
                if w.clock_date() {
                    let sd = format!(
                        "{} {}",
                        tm.day,
                        crate::i18n::tr(RU_MON[(tm.mon - 1) as usize])
                    );
                    ink_center(ui, PX, ccx, ty + th + 8, &sd, t.text_dim);
                }
            } else {
                let base = d as f32 / 2.0 - 6.0;
                let amp = (d as f32 / 40.0).clamp(2.0, 8.0);
                let rr = |a: f32| base + amp * (a * 12.0).cos();
                // заливка под волной: построчно по 2 px
                let mut y = ccy - d / 2;
                while y < ccy + d / 2 {
                    let dy = (y - ccy) as f32;
                    let mut half = 0.0f32;
                    for j in 0..360 {
                        let a = (j as f32).to_radians();
                        let rad = rr(a);
                        if (rad * a.sin() - dy).abs() < 1.5 {
                            half = half.max((rad * a.cos()).abs());
                        }
                    }
                    if half > 0.0 {
                        ui.cv.fill(
                            R::new(ccx - half as i32, y, (half * 2.0) as i32, 2),
                            c.fade(0.12),
                        );
                    }
                    y += 2;
                }
                let dotsz = (d / 80).clamp(2, 4);
                // с секундами линия заполняется от верха по часовой: пройденное — акцентом
                let filled = if w.seconds {
                    tm.sec as f32 / 60.0 * 720.0
                } else {
                    720.0
                };
                for j in 0..720 {
                    let a = (j as f32 / 2.0 - 90.0).to_radians();
                    let rad = rr(a);
                    ui.cv.fill(
                        R::new(
                            (ccx as f32 + rad * a.cos()) as i32 - 1,
                            (ccy as f32 + rad * a.sin()) as i32 - 1,
                            dotsz,
                            dotsz,
                        ),
                        if (j as f32) < filled {
                            c
                        } else {
                            t.border.fade(0.6)
                        },
                    );
                }
                let face = fit_face(ui.f, "00", d / 2, d / 4);
                let h1 = ink(ui.f, face, &hh).1;
                let total = h1 * 2 + 6;
                ink_center(ui, face, ccx, ccy - total / 2, &hh, t.text);
                ink_center(ui, face, ccx, ccy - total / 2 + h1 + 6, &mm, c);
            }
        }
        "tonal" => tonal(ui, w, &tm, inner, c, &hm),
        "analog" => analog(ui, w, &tm, inner, c),
        "day" => {
            // с секундами — «чч:мм:сс», секунды акцентом
            let full = if w.seconds {
                format!("{}:{:02}", hm, tm.sec)
            } else {
                hm.clone()
            };
            let face = fit_face(ui.f, &full, inner.w, avail_h - GAP - 8 - 6 - 16);
            let i = ink(ui.f, face, &full);
            let th = i.1;
            let bh = th + GAP + 8 + 6 + 16;
            let y = inner.y + (avail_h - bh) / 2;
            let x0 = cx - i.3 / 2 - i.2;
            let hw = ui.text(face, x0, y - i.0, &hm, t.text);
            if w.seconds {
                ui.text(face, x0 + hw, y - i.0, &format!(":{:02}", tm.sec), c);
            }
            let by = y + th + GAP;
            let frac = (tm.hour as f32 * 60.0 + tm.min as f32 + tm.sec as f32 / 60.0) / 1440.0;
            let seg = (inner.w / 6).clamp(12, 96);
            ui.cv.gauge(
                R::new(inner.x, by, inner.w, 8),
                seg,
                frac,
                c,
                t.border.fade(0.6),
                2,
            );
            let ly = by + 8 + 6;
            ui.text_in(PX, R::new(inner.x, ly, 40, 16), "00", t.text_faint);
            ui.text_right(PX, R::new(inner.x, ly, inner.w, 16), "24", t.text_faint);
            ui.text_center(
                PX,
                R::new(inner.x, ly, inner.w, 16),
                &crate::tf!("{:.0}% дня", "{:.0}% of day", frac * 100.0),
                t.text_dim,
            );
            draw_date(ui, ly + 16 - GAP + 4);
        }
        _ => {
            // цифры: «чч:мм», под ними — 12 клеток секунд по 5 с
            let sec_h = if w.seconds { GAP + 4 } else { 0 };
            let face = fit_face(ui.f, &hm, inner.w, avail_h - sec_h);
            let i = ink(ui.f, face, &hm);
            let y = inner.y + (avail_h - (i.1 + sec_h)) / 2;
            let mut x = cx - i.3 / 2 - i.2;
            let ty = y - i.0;
            x += ui.text(face, x, ty, &hh, t.text);
            x += ui.text(face, x, ty, ":", if blink { t.dim } else { c });
            ui.text(face, x, ty, &mm, t.text);
            let mut bottom = y + i.1;
            if w.seconds {
                let full = i.3;
                let cw = (full + 2) / 12 - 2;
                let off = cx - i.3 / 2 + (full - (12 * (cw + 2) - 2)) / 2;
                for k in 0..12 {
                    let on = k < (tm.sec / 5) as i32 + 1;
                    ui.cv.fill(
                        R::new(off + k * (cw + 2), bottom + GAP, cw, 4),
                        if on { c } else { t.border.fade(0.7) },
                    );
                }
                bottom += sec_h;
            }
            draw_date(ui, bottom);
        }
    }
}

/// тональные, в духе Material: контейнер в цвет палитры со скруглёнными углами, крупное время,
/// полоска прогресса (секунды или минуты часа) и чип с датой (и AM/PM)
fn tonal(ui: &mut Ui, w: &Widget, tm: &crate::clock::Tm, inner: R, c: C, hm: &str) {
    let t = ui.t;
    let chip_h = 22;
    let chip = if w.clock_date() { GAP + chip_h } else { 0 };
    let face = fit_face(ui.f, hm, inner.w - 40, inner.h - 28 - GAP - 6 - chip);
    let i = ink(ui.f, face, hm);
    let bw = (i.3 + 40).min(inner.w);
    let bh = i.1 + 28 + GAP + 6;
    let total = bh + chip;
    let cx = inner.x + inner.w / 2;
    let y0 = inner.y + (inner.h - total) / 2;
    let boxr = R::new(cx - bw / 2, y0, bw, bh);
    let tint = |a: f32| C(crate::gfx::over(t.surface.premul(), c.alpha(a).premul()));
    ui.cv.round_box(
        boxr,
        &RoundBox {
            cell: 2,
            rad: 6,
            corners: [true; 4],
            fill: tint(0.30),
            outline: tint(0.30),
            shadow: 0,
        },
    );
    ink_center(ui, face, cx, y0 + 14, hm, t.text_hi);
    // прогресс: секунды минуты или минуты часа
    let frac = if w.seconds {
        tm.sec as f32 / 60.0
    } else {
        tm.min as f32 / 60.0
    };
    let pr = R::new(boxr.x + 16, y0 + 14 + i.1 + GAP, boxr.w - 32, 6);
    let pill = |ui: &mut Ui, r: R, col: C| {
        if r.w > 0 {
            ui.cv.round_box(
                r,
                &RoundBox {
                    cell: 1,
                    rad: 3,
                    corners: [true; 4],
                    fill: col,
                    outline: col,
                    shadow: 0,
                },
            );
        }
    };
    pill(ui, pr, tint(0.55));
    pill(
        ui,
        R::new(pr.x, pr.y, ((pr.w as f32 * frac) as i32).max(6), pr.h),
        c,
    );
    if w.clock_date() {
        let d = date_line();
        let dw = ui.w(PX, &d) + 20;
        let cr = R::new(cx - dw / 2, boxr.bottom() + GAP, dw, chip_h);
        pill(ui, cr, tint(0.45));
        ui.text_center(PX, cr, &d, t.text);
    }
}

/// пиксельный аналог: метки часов клетками по кругу, стрелки — линии из клеток
fn analog(ui: &mut Ui, w: &Widget, tm: &crate::clock::Tm, inner: R, c: C) {
    let t = ui.t;
    let d = inner.w.min(inner.h);
    let (cx, cy) = (inner.x + inner.w / 2, inner.y + inner.h / 2);
    let rad = d as f32 / 2.0 - 4.0;
    let cell = (d / 40).clamp(2, 8);
    let dot = |ui: &mut Ui, x: f32, y: f32, sz: i32, col: C| {
        // по сетке клетки — ровные пиксельные ступеньки, а не мыло
        let gx = (x as i32 - cx).div_euclid(cell) * cell + cx;
        let gy = (y as i32 - cy).div_euclid(cell) * cell + cy;
        ui.cv.fill(R::new(gx - sz / 2, gy - sz / 2, sz, sz), col);
    };
    // метки: 12 часов, четверти крупнее и акцентом
    for h in 0..12 {
        let a = (h as f32 * 30.0 - 90.0).to_radians();
        let big = h % 3 == 0;
        let r = rad - cell as f32;
        dot(
            ui,
            cx as f32 + r * a.cos(),
            cy as f32 + r * a.sin(),
            if big { cell * 2 } else { cell },
            if big { c } else { t.text_dim },
        );
    }
    if w.clock_date() {
        let sd = format!("{}", tm.day);
        let i = ink(ui.f, PX, &sd);
        ui.text(
            PX,
            cx + (rad * 0.45) as i32 - i.3 / 2 - i.2,
            cy - i.1 / 2 - i.0,
            &sd,
            t.text_faint,
        );
    }
    let hand = |ui: &mut Ui, deg: f32, len: f32, sz: i32, col: C| {
        let a = (deg - 90.0).to_radians();
        let n = (len / cell as f32).ceil() as i32;
        for k in 0..=n {
            let r = k as f32 * cell as f32;
            dot(ui, cx as f32 + r * a.cos(), cy as f32 + r * a.sin(), sz, col);
        }
    };
    let m = tm.min as f32 + tm.sec as f32 / 60.0;
    let h = (tm.hour % 12) as f32 + m / 60.0;
    hand(ui, h * 30.0, rad * 0.5, cell * 2, t.text);
    hand(ui, m * 6.0, rad * 0.75, cell, t.text);
    if w.seconds {
        hand(ui, tm.sec as f32 * 6.0, rad * 0.85, (cell / 2).max(2), c);
    }
    ui.cv.fill(R::new(cx - cell, cy - cell, cell * 2, cell * 2), c);
}

/// виджет всплывает при появлении на столько px (render.rs): подложка — ниже этого поля
pub const RISE: i32 = 16;

/// меньше этого виджет не сжимается за угол: его маленький размер, у часов — свой минимум
pub fn min_size(kind: &str) -> (i32, i32) {
    match kind {
        "clock" => CLOCK_MIN,
        "graph" | "net" | "script" | "plugin" => (160, 72),
        "media" => (240, 96),
        "cal" => (200, 190),
        "timer" | "notes" => (160, 100),
        _ => (120, 72),
    }
}

/// раньше y виджета был верхом поверхности (рамка — на RISE ниже), а растянутая высота включала
/// RISE: перевести в видимую рамку один раз, чтобы виджеты не прыгнули на RISE вверх
pub fn migrate(s: &mut crate::config::Settings) {
    if s.widgets_v >= 1 {
        return;
    }
    for w in s.widgets.iter_mut().filter(|w| w.kind != "wallclock") {
        if !(w.x == -1 && w.y == -1) {
            w.y += RISE;
        }
        if w.w > 0 && w.h > 0 {
            w.h = (w.h - RISE).max(min_size(&w.kind).1);
        }
    }
    s.widgets_v = 1;
}

/// видимый прямоугольник виджета на экране (без верхнего поля RISE и тени 4 px)
pub fn visible_rect(s: &crate::app::Surf) -> R {
    match s.kind {
        SKind::WallClock => R::new(s.margin.0, s.margin.1, s.w, s.h),
        _ => R::new(
            s.margin.0,
            s.margin.1 + RISE,
            (s.w - 4).max(16),
            (s.h - RISE - 4).max(16),
        ),
    }
}

/// размер поверхности виджета (с запасом 4 px под тень и RISE сверху для анимации появления)
pub fn size_of(w: &Widget, f: &mut crate::font::Fonts) -> (i32, i32) {
    if w.kind == "wallclock" {
        return crate::wallclock::frame_size(w, f);
    }
    let tileclock = &w.tile_clock;
    let (vw, vh) = if w.kind == crate::screen_time_ui::KIND {
        (w.w.max(132), w.h.max(94))
    } else if w.kind == "photo" {
        (w.w.max(160),w.h.max(160))
    } else if w.kind == "btbattery" {
        (96, 96)
    } else if w.kind == "tileclock" {
        let n = if tileclock.show_seconds { 3 } else { 2 };
        if tileclock.vertical { (100, 100*n) } else { (100*n, 100) }
    } else if w.kind == "media" && media_look(w) == "dot" {
        (100, 100)
    } else if w.kind == "media" && media_look(w) == "cover" {
        (200, 100)
    } else if w.w > 0 && w.h > 0 {
        // растянутый за угол — свой размер, у любого вида
        let (a, b) = if w.kind == "media" && media_look(w) != "eq" {
            (240, 96)
        } else {
            min_size(&w.kind)
        };
        (w.w.max(a), w.h.max(b))
    } else if w.kind == "clock" {
        clock_size(w, f)
    } else if w.kind == "media" && w.size == "sq" {
        (280, 280)
    } else if w.kind == "media" && media_look(w) == "card" {
        crate::vinyl::card_size(&w.size)
    } else if w.kind == "timer" {
        crate::timer::size(&w.size)
    } else if w.kind == "notes" {
        crate::notes::size(&w.size)
    } else {
        let k = match w.size.as_str() {
            "s" => 0,
            "l" => 2,
            _ => 1,
        };
        let (a, b, c) = match w.kind.as_str() {
            "graph" | "net" => ((220, 96), (300, 124), (440, 180)),
            "media" => ((320, 112), (400, 136), (500, 170)),
            "cal" => ((236, 220), (280, 252), (350, 316)),
            "script" | "plugin" => ((220, 96), (300, 130), (400, 170)),
            _ => ((200, 100), (300, 140), (400, 200)),
        };
        [a, b, c][k]
    };
    (vw + 4, vh + 4 + RISE)
}

pub fn set_opt(w: &mut Widget, key: &str, val: &str) {
    match key {
        "photo_tone" if w.kind == "photo" => w.photo.tone = match val { "tint" | "palette" => val, _ => "" }.into(),
        "photo_pixel" if w.kind == "photo" => w.photo.pixel = val.parse::<u8>().unwrap_or(1).clamp(1,4),
        "photo_auto" if w.kind == "photo" => w.photo.set_interval_mode(val),
        "tile_direction" if w.kind == "tileclock" => w.tile_clock.vertical = val == "vertical",
        "tile_seconds" if w.kind == "tileclock" => w.tile_clock.show_seconds = !w.tile_clock.show_seconds,
        key @ ("tile_hour_color" | "tile_minute_color" | "tile_second_color")
            if w.kind == "tileclock" => {
            let field = match key {
                "tile_hour_color" => &mut w.tile_clock.hour_color,
                "tile_minute_color" => &mut w.tile_clock.minute_color,
                _ => &mut w.tile_clock.second_color,
            };
            *field = val.into();
            w.tile_clock.sanitize();
        }
        "terminal_ink" if matches!(w.kind.as_str(), "clock" | "wallclock") => {
            w.terminal_black = val == "black";
        }
        key @ ("expressive_hours" | "expressive_minutes")
            if matches!(w.kind.as_str(), "clock" | "wallclock") => {
            let slot = if key == "expressive_hours" {
                &mut w.expressive_hours_color
            } else {
                &mut w.expressive_minutes_color
            };
            *slot = if let Some(rgb) = crate::theme::parse_hex(val) {
                C::hex(rgb).hex_str()
            } else if COLORS.iter().any(|&(v, _)| v == val) {
                val.into()
            } else {
                String::new()
            };
        }
        "source" => w.source = val.into(),
        "style" if matches!(w.kind.as_str(), "clock" | "wallclock") && val == "terminal" => {
            w.style = "matrix".into();
        }
        "style" => w.style = val.into(),
        "anim" => w.anim = val.into(),
        "size" => {
            w.size = val.into();
            // размер из списка — рамка снова по нему, а не растянутая
            w.w = 0;
            w.h = 0;
        }
        "weather" => w.weather = !w.weather,
        // «за объектом»: место само; выключили — остаются, где стоят (wallclock.rs)
        "auto" => {
            w.auto = !w.auto;
            w.x = -1;
            w.y = -1;
        }
        "color" => w.color = val.into(),
        "font_family" if crate::widget_fonts::supports(w) => {
            w.font_family = val.into();
            crate::widget_fonts::sanitize(&mut w.font_family);
        }
        "frame" => w.frame = !w.frame,
        "bt_fixed_slots" if w.kind == "btbattery" => w.bt_fixed_slots = !w.bt_fixed_slots,
        // вид часов: циферблат остаётся, если он того же вида, иначе — первый из вида
        "clock_type" => {
            let analog = crate::wpanel::is_analog(clock_style(w));
            if (val == "analog") != analog {
                w.style = if val == "analog" {
                    crate::wpanel::ANALOG[0]
                } else {
                    crate::wpanel::DIGITAL[0]
                }
                .into();
            }
        }
        // «сбросить»: вид по умолчанию, место и стиль циферблата остаются
        "reset" => {
            let d = Widget::new(w.id, &w.kind);
            w.size = d.size;
            w.color = d.color;
            w.font_family.clear();
            w.contrast = d.contrast;
            w.frame = d.frame;
            w.label = d.label;
            w.seconds = d.seconds;
            w.date = d.date;
            w.terminal_black = d.terminal_black;
            w.expressive_hours_color.clear();
            w.expressive_minutes_color.clear();
            w.anim = d.anim;
            w.w = 0;
            w.h = 0;
            w.plate_shape.clear();
            w.plate_tone.clear();
            w.plate_shadow.clear();
            w.bt_fixed_slots = false;
            if w.kind == "tileclock" {
                w.tile_clock = d.tile_clock;
            }
        }
        "plate" => {
            if let Some((_, _, [shape, tone, shadow])) = PLATES.iter().find(|p| p.0 == val) {
                w.plate_shape = (*shape).into();
                w.plate_tone = (*tone).into();
                w.plate_shadow = (*shadow).into();
                w.frame = true;
            }
        }
        "plate_shape" => w.plate_shape = val.into(),
        "plate_tone" => w.plate_tone = val.into(),
        "plate_shadow" => w.plate_shadow = val.into(),
        // стиль музыки: размер «квадратный» есть только у обычного
        "look" => {
            w.look = val.into();
            if val != "eq" && w.size == "sq" {
                w.size = "m".into();
            }
            w.w = 0;
            w.h = 0;
        }
        "progress" => w.progress = val.into(),
        "disc" => w.disc = val.into(),
        "label" => w.label = !w.label,
        "pixel_art" => w.pixel_art = !w.pixel_art,
        "seconds" => w.seconds = !w.seconds,
        "date" => w.date = Some(!w.clock_date()),
        "on" => w.on = !w.on,
        _ => {}
    }
}

/// меню виджета: разделы, варианты кнопками в ряд; меню не закрывается — правка сразу видна
pub fn widget_menu(w: &Widget) -> Vec<MItem> {
    let id = w.id;
    let ch = |key: &'static str,
              list: &[(&'static str, &'static str)],
              cur: &str|
     -> Vec<(String, MAct, bool)> {
        list.iter()
            .map(|(v, n)| {
                (
                    crate::i18n::tr(n).to_string(),
                    MAct::Widget(id, key, v.to_string()),
                    *v == cur,
                )
            })
            .collect()
    };
    let tog = |label: &str, key: &'static str, on: bool| {
        MItem::new(label, "", MAct::Widget(id, key, String::new()))
            .check(on)
            .keep()
    };
    let mut items = vec![];
    match w.kind.as_str() {
        "clock" | "wallclock" => {
            items.push(MItem::head("вид"));
            let cur = clock_style(w);
            for row in CLOCK_STYLES.chunks(3) {
                items.push(MItem::chips("", ch("style", row, cur)));
            }
        }
        "graph" => {
            items.push(MItem::head("данные"));
            items.push(MItem::chips("источник", ch("source", SOURCES, &w.source)));
            items.push(MItem::head("вид"));
            items.push(MItem::chips("график", ch("style", STYLES, &w.style)));
            items.push(MItem::chips("анимация", ch("anim", ANIMS, &w.anim)));
        }
        "net" => {
            items.push(MItem::head("вид"));
            items.push(MItem::chips("график", ch("style", STYLES, &w.style)));
            items.push(MItem::chips("анимация", ch("anim", ANIMS, &w.anim)));
        }
        "media" => {
            items.push(MItem::head("вид"));
            items.push(MItem::chips("стиль", ch("look", MEDIA_LOOKS, media_look(w))));
            match media_look(w) {
                "eq" => items.push(MItem::chips("эквалайзер", ch("style", STYLES, &w.style))),
                "card" => {
                    items.push(MItem::chips("слева", ch("disc", DISCS, or(&w.disc, "cover"))));
                    items.push(MItem::chips(
                        "прогресс",
                        ch("progress", PROGRESS, or(&w.progress, "snake")),
                    ));
                }
                _ => {}
            }
        }
        _ => {}
    }
    let mut show = vec![];
    match w.kind.as_str() {
        "clock" | "wallclock" => {
            if clock_face_shows_seconds(w) {
                show.push(tog(
                    if clock_style(w) == "arc" { "секунды по дуге" } else { "секунды" },
                    "seconds", w.seconds,
                ));
            }
            show.push(tog("дата", "date", w.clock_date()));
            if w.kind == "wallclock" && clock_style(w) == "digits" {
                show.push(tog("погода", "weather", w.weather));
            }
        }
        "graph" | "net" | "media" => show.push(tog("подпись", "label", w.label)),
        "btbattery" => show.push(tog("всегда четыре слота", "bt_fixed_slots", w.bt_fixed_slots)),
        _ => {}
    }
    if !show.is_empty() {
        items.push(MItem::head("показывать"));
        items.extend(show);
    }
    if matches!(w.kind.as_str(), "clock" | "wallclock") {
        items.push(MItem::head("слой"));
        items.push(MItem::chips(
            "",
            vec![
                (
                    crate::i18n::tr("над обоями").to_string(),
                    MAct::Widget(id, "layer", "clock".into()),
                    w.kind == "clock",
                ),
                (
                    crate::i18n::tr("за объектом").to_string(),
                    MAct::Widget(id, "layer", "wallclock".into()),
                    w.kind == "wallclock",
                ),
            ],
        ));
        if w.kind == "wallclock" {
            items.push(tog("место выбирать само", "auto", w.auto));
        }
    }
    items.push(MItem::head("оформление"));
    items.push(MItem::chips(
        "размер",
        ch("size", sizes_of(w), &w.size),
    ));
    match clock_style(w) {
        "matrix" if modern_clock_face(w) => {
            let ink = if w.terminal_black { "black" } else { "white" };
            items.push(MItem::chips("цвет точек", ch("terminal_ink", TERMINAL_INKS, ink)));
        }
        "expressive" if modern_clock_face(w) => {
            let mut opts = vec![("", "по умолчанию")];
            opts.extend_from_slice(&COLORS[..5]);
            items.push(MItem::chips("цвет часов", ch("expressive_hours", &opts, &w.expressive_hours_color)));
            items.push(MItem::chips("цвет минут", ch("expressive_minutes", &opts, &w.expressive_minutes_color)));
        }
        _ => items.push(MItem::chips("цвет", ch("color", &COLORS[..5], &w.color))),
    }
    if w.kind != "wallclock" {
        items.push(tog("подложка", "frame", w.frame));
        if w.frame {
            let presets: Vec<_> = PLATES.iter().map(|p| (p.0, p.1)).collect();
            items.push(MItem::chips(
                "вид подложки",
                ch("plate", &presets, plate_preset(w).unwrap_or("")),
            ));
            items.push(MItem::chips(
                "углы",
                ch("plate_shape", PLATE_SHAPES, plate_shape(w)),
            ));
            items.push(MItem::chips(
                "заливка",
                ch("plate_tone", PLATE_TONES, plate_tone(w)),
            ));
            items.push(MItem::chips(
                "тень",
                ch("plate_shadow", PLATE_SHADOWS, plate_shadow(w)),
            ));
        }
    }
    items.push(MItem::sep());
    items.push(MItem::new(
        "дублировать",
        "plus",
        MAct::Widget(id, "dup", String::new()),
    ));
    items.push(MItem::new(
        "спрятать",
        "eye_off",
        MAct::Widget(id, "on", String::new()),
    ));
    items.push(MItem::new("убрать совсем", "trash", MAct::WidgetDel(id)).danger());
    items
}


// ── графики ─────────────────────────────────────────────────────────────────
/// график по точкам 0..1 (старые слева). phase 0..1 — доля секунды до следующей точки.
#[allow(clippy::too_many_arguments)]
pub fn graph(
    ui: &mut Ui,
    r: R,
    data: &[f32],
    style: &str,
    anim: &str,
    phase: f32,
    c: C,
    mirror_c: Option<(&[f32], C)>,
) {
    let t = ui.t;
    let col = match style {
        "line" | "dots" => 3,
        "blocks" => 6,
        _ => 4,
    };
    let n = (r.w / col) as usize + 2;
    let pts: Vec<f32> = data.iter().rev().take(n).rev().copied().collect();
    // бегущий график: сдвиг на долю столбца, по 2 px
    let shift = if anim == "scroll" {
        ((phase * col as f32 / 2.0).floor() as i32) * 2
    } else {
        0
    };
    // рост: свежая точка вырастает ступенями
    let grow = if anim == "rise" {
        ((phase * 3.0).ceil() / 3.0).min(1.0)
    } else {
        1.0
    };
    let cnt = pts.len();
    let base = r.bottom();
    ui.cv.push_clip(r);
    // сетка: редкие точки
    for gy in (r.y..r.bottom()).step_by(8) {
        for gx in (r.x..r.right()).step_by(8) {
            ui.cv.fill(R::new(gx, gy, 1, 1), t.border.fade(0.5));
        }
    }
    let x_of = |i: usize| r.right() - ((cnt - i) as i32) * col - shift + col;
    let val = |i: usize| -> f32 {
        let v = pts[i].clamp(0.0, 1.0);
        if i + 1 == cnt && grow < 1.0 && i > 0 {
            pts[i - 1] + (v - pts[i - 1]) * grow
        } else {
            v
        }
    };
    let mut prev_y: Option<i32> = None;
    for i in 0..cnt {
        let x = x_of(i);
        let v = val(i);
        let newest = i + 1 == cnt;
        let mut cc = c;
        if anim == "flicker" {
            // CRT: свежий столбец вспыхивает, старые тлеют
            let age = (cnt - i) as f32 / cnt as f32;
            cc = c.lerp(t.bg, age * 0.55);
            if newest && (phase * 6.0) as i32 % 2 == 0 {
                cc = t.ember;
            }
        } else if newest {
            cc = c.lerp(WHITE, 0.25);
        }
        let h = (v * r.h as f32).round() as i32;
        match style {
            "line" => {
                let y = base - h.max(1);
                ui.cv.fill(R::new(x, y - 1, col, 2), cc);
                if let Some(py) = prev_y {
                    let (a, b) = (py.min(y), py.max(y));
                    ui.cv.fill(R::new(x, a - 1, 2, b - a + 2), cc);
                }
                // заливка под линией — шахматкой
                for yy in (y + 2..base).step_by(2) {
                    let off = if (yy / 2) % 2 == 0 { 0 } else { 1 };
                    for xx in (x + off..x + col).step_by(2) {
                        ui.cv.fill(R::new(xx, yy, 1, 1), cc.fade(0.35));
                    }
                }
                prev_y = Some(y);
            }
            "dots" => {
                let y = base - h.max(2);
                ui.cv.fill(R::new(x, y, 2, 2), cc);
            }
            "blocks" => {
                let cells = (h / 5).max(if v > 0.01 { 1 } else { 0 });
                for k in 0..cells {
                    let cy = base - (k + 1) * 5;
                    let top = k + 1 == cells;
                    ui.cv.fill(
                        R::new(x, cy + 1, col - 1, 4),
                        if top {
                            cc.lerp(WHITE, 0.2)
                        } else {
                            cc.fade(0.85)
                        },
                    );
                }
            }
            "wave" => {
                let mid = r.y + r.h / 2;
                let hh = (h / 2).max(1);
                ui.cv
                    .fill(R::new(x, mid - hh, col - 1, hh * 2), cc.fade(0.85));
                ui.cv
                    .fill(R::new(x, mid - hh, col - 1, 1), cc.lerp(WHITE, 0.3));
            }
            _ => {
                if h > 0 {
                    ui.cv.fill(R::new(x, base - h, col - 1, h), cc.fade(0.8));
                    ui.cv
                        .fill(R::new(x, base - h, col - 1, 2.min(h)), cc.lerp(WHITE, 0.3));
                }
            }
        }
    }
    // вторая серия (сеть: отдача) — контуром поверх
    if let Some((d2, c2)) = mirror_c {
        let p2: Vec<f32> = d2.iter().rev().take(n).rev().copied().collect();
        let cnt2 = p2.len();
        let mut py: Option<i32> = None;
        for i in 0..cnt2 {
            let x = r.right() - ((cnt2 - i) as i32) * col - shift + col;
            let y = base - (p2[i].clamp(0.0, 1.0) * r.h as f32).round().max(1.0) as i32;
            ui.cv.fill(R::new(x, y - 1, col, 2), c2);
            if let Some(p) = py {
                let (a, b) = (p.min(y), p.max(y));
                ui.cv.fill(R::new(x, a - 1, 2, b - a + 2), c2);
            }
            py = Some(y);
        }
    }
    ui.cv.pop_clip();
    ui.cv.fill(R::new(r.x, r.bottom(), r.w, 1), t.border);
}

/// эквалайзер: полосы 0..1
pub fn viz(ui: &mut Ui, r: R, bands: &[f32], style: &str, c: C, idle: bool) {
    let t = ui.t;
    let n = bands.len().max(1) as i32;
    let bw = (r.w / n).max(2);
    for i in 0..n {
        let v = if idle {
            0.04
        } else {
            bands.get(i as usize).copied().unwrap_or(0.0)
        };
        let x = r.x + i * bw;
        let h = ((v * r.h as f32).round() as i32).max(2);
        match style {
            "wave" => {
                let mid = r.y + r.h / 2;
                ui.cv.fill(R::new(x, mid - h / 2, bw - 1, h.max(2)), c);
            }
            "dots" => {
                ui.cv.fill(R::new(x, r.bottom() - h, bw - 1, 2), c);
            }
            "blocks" => {
                let cells = (h / 4).max(1);
                for k in 0..cells {
                    let top = k + 1 == cells;
                    ui.cv.fill(
                        R::new(x, r.bottom() - (k + 1) * 4 + 1, bw - 1, 3),
                        if top { t.ember } else { c },
                    );
                }
            }
            "line" => {
                let y = r.bottom() - h;
                ui.cv.fill(R::new(x, y, bw, 2), c);
            }
            _ => {
                ui.cv.fill(R::new(x, r.bottom() - h, bw - 1, h), c);
                ui.cv.fill(R::new(x, r.bottom() - h, bw - 1, 2), t.ember);
            }
        }
    }
}

/// углы, тон и тень подложки — меню виджета → оформление
pub const PLATE_SHAPES: &[(&str, &str)] = &[
    ("square", "прямые"),
    ("step", "ступенька"),
    ("round", "круглые"),
];
pub const PLATE_TONES: &[(&str, &str)] = &[
    ("calendar", "фон темы"),
    ("glass", "стекло"),
    ("surface", "плотный"),
    ("accent", "акцент"),
    ("clear", "рамка"),
];
pub const PLATE_SHADOWS: &[(&str, &str)] = &[
    ("hard", "жёсткая"),
    ("soft", "мягкая"),
    ("none", "без тени"),
];

/// готовые подложки: ключ, название, (углы, тон, тень). «Плитка» — корпус календаря 1×1,
/// заряда Bluetooth и фото: сплошной фон темы, гладкие углы, без рамки и тени
pub const PLATES: &[(&str, &str, [&str; 3])] = &[
    ("tile", "плитка", ["round", "calendar", "none"]),
    ("glass", "стекло", ["square", "glass", "hard"]),
    ("outline", "рамка", ["square", "clear", "none"]),
];

/// какая заготовка сейчас у виджета; None — настроено вручную
pub(crate) fn plate_preset(w: &Widget) -> Option<&'static str> {
    let now = [plate_shape(w), plate_tone(w), plate_shadow(w)];
    PLATES.iter().find(|p| p.2 == now).map(|p| p.0)
}

fn or<'a>(v: &'a str, d: &'a str) -> &'a str {
    if v.is_empty() {
        d
    } else {
        v
    }
}

pub(crate) fn plate_shape(w: &Widget) -> &str {
    or(&w.plate_shape, if w.kind == "btbattery" { "round" } else { "square" })
}
pub(crate) fn plate_tone(w: &Widget) -> &str {
    or(&w.plate_tone, if w.kind == "btbattery" { "calendar" } else { "glass" })
}
pub(crate) fn plate_shadow(w: &Widget) -> &str {
    or(&w.plate_shadow, if w.kind == "btbattery" { "none" } else { "hard" })
}

/// гладкие углы, как у календаря 1×1, а не пиксельная лесенка
pub(crate) fn plate_smooth(w: &Widget) -> bool {
    plate_shape(w) == "round" && (w.kind == "btbattery" || plate_tone(w) == "calendar")
}

/// углы подложки: радиус в клетках и сторона клетки
pub fn plate_corner(w: &Widget) -> (i32, i32) {
    match plate_shape(w) {
        "step" => (3, 2),
        "round" => (8, 1),
        _ => (0, 1),
    }
}

pub(crate) fn panel(ui: &mut Ui, w: &Widget, r: R) {
    let t = ui.t;
    if !w.frame {
        return;
    }
    let tone = plate_tone(w);
    let shadow = plate_shadow(w);
    let (fill, line) = match tone {
        "calendar" => (t.bg, t.bg),
        "surface" => (t.surface, t.border),
        "accent" => (C(crate::gfx::over(t.surface.premul(), t.red.alpha(0.28).premul())), t.red),
        "clear" => (C(0), t.border),
        _ => (t.glass_bg(), t.border),
    };
    if plate_smooth(w) {
        // Even when a custom tone/shadow is selected, the named round shape
        // uses the same smooth geometry as the small calendar.
        let layers: &[(i32, f32)] = match shadow {
            "hard" => &[(4, 0.6)],
            "soft" => &[(6, 0.08), (4, 0.12), (2, 0.18)],
            _ => &[],
        };
        let rad = compact_tile_radius(r);
        for &(d, alpha) in layers {
            let at = R::new(r.x + d, r.y + d, r.w, r.h);
            ui.cv.smooth_rect(at, rad, C(0xff000000).alpha(alpha), C(0), 0.0);
        }
        if tone == "calendar" {
            compact_tile_body(ui, r);
        } else {
            ui.cv.smooth_rect(r, rad, fill, line, 1.0);
        }
        return;
    }
    let rb = |rad: i32, cell: i32, fill: C, line: C, sh: i32| RoundBox {
        cell,
        rad,
        corners: [true; 4],
        fill,
        outline: line,
        shadow: sh,
    };
    let (rad, cell) = plate_corner(w);
    // мягкая: несколько полупрозрачных слоёв со сдвигом вместо одной резкой плашки
    if shadow == "soft" {
        for (d, a) in [(6, 0.08), (4, 0.12), (2, 0.18)] {
            let s = R::new(r.x + d, r.y + d, r.w, r.h);
            let c = C(0xff000000).alpha(a);
            if rad > 0 {
                ui.cv.round_box(s, &rb(rad, cell, c, c, 0));
            } else {
                ui.cv.fill(s, c);
            }
        }
    }
    let hard = if shadow == "hard" { 4 } else { 0 };
    if rad > 0 {
        ui.cv.round_box(r, &rb(rad, cell, fill, line, hard));
    } else {
        ui.cv.pxbox(r, &BoxStyle::new(fill, line).shadow(hard));
    }
}

/// замер обоев под прямоугольником `r` монитора `ow×oh`: средняя яркость (0..1) и
/// доминантный тон `(h, s)` для режима цвета «из обоев»
fn wall_sample(img: &crate::gfx::Img, ow: i32, oh: i32, r: R) -> Option<(f32, Option<(f32, f32)>)> {
    if img.w <= 0 || img.h <= 0 || r.w <= 0 || r.h <= 0 {
        return None;
    }
    let k = (ow as f32 / img.w as f32).max(oh as f32 / img.h as f32);
    let (offx, offy) = (
        (ow as f32 - img.w as f32 * k) / 2.0,
        (oh as f32 - img.h as f32 * k) / 2.0,
    );
    let (sx, sy) = ((r.w / 48).max(1), (r.h / 24).max(1));
    let (mut sum, mut n) = (0.0f32, 0u32);
    let mut bins = [(0f32, [0f32; 3]); 24];
    for y in (r.y..r.bottom()).step_by(sy as usize) {
        for x in (r.x..r.right()).step_by(sx as usize) {
            let ix = (((x as f32 - offx) / k) as i32).clamp(0, img.w - 1);
            let iy = (((y as f32 - offy) / k) as i32).clamp(0, img.h - 1);
            let p = img.px[(iy * img.w + ix) as usize];
            let (rf, gf, bf) = (
                ((p >> 16) & 255) as f32 / 255.0,
                ((p >> 8) & 255) as f32 / 255.0,
                (p & 255) as f32 / 255.0,
            );
            sum += 0.299 * rf + 0.587 * gf + 0.114 * bf;
            n += 1;
            let (mx, mn) = (rf.max(gf).max(bf), rf.min(gf).min(bf));
            let s = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
            if mx >= 0.08 && s >= 0.14 {
                let h = crate::wall::hue(rf, gf, bf, mx, mn);
                let wt = s * s * mx;
                let bin = &mut bins[((h / 15.0) as usize).min(23)];
                bin.0 += wt;
                bin.1[0] += rf * wt;
                bin.1[1] += gf * wt;
                bin.1[2] += bf * wt;
            }
        }
    }
    if n == 0 {
        return None;
    }
    let best = (0..24)
        .map(|i| (i, bins[(i + 23) % 24].0 * 0.5 + bins[i].0 + bins[(i + 1) % 24].0 * 0.5))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|&(i, wt)| wt > 0.0 && bins[i].0 > 0.0)
        .map(|(i, _)| {
            let b = bins[i];
            let [rf, gf, bf] = b.1.map(|v| v / b.0);
            let (mx, mn) = (rf.max(gf).max(bf), rf.min(gf).min(bf));
            (crate::wall::hue(rf, gf, bf, mx, mn), (mx - mn) / mx.max(1e-3))
        });
    Some((sum / n as f32, best))
}

// У Моноблока обе поверхности используют отдельный расчёт по самим цифрам.
pub(crate) fn local_clock_contrast(w: &Widget, global: bool) -> bool {
    matches!(w.kind.as_str(), "clock" | "wallclock") && clock_style(w) == "monoblock"
        && !w.frame && w.contrast.unwrap_or(global)
}

/// применяет к `ui` тему и тень текста по яркости обоев под виджетом (если включён авто-контраст)
pub fn apply_contrast(ui: &mut Ui, st: &State, w: &Widget) -> Option<Theme> {
    if local_clock_contrast(w, st.set.widget_contrast) {
        return None;
    }
    // Плиточные часы и квадратный плеер сами рисуют непрозрачную подложку:
    // яркость обоев не должна менять ни их палитру шелла, ни тени текста.
    if matches!(w.kind.as_str(),"tileclock" | "photo") || (w.kind == "media" && media_look(w) == "dot") {
        return None;
    }
    let auto = !w.frame && w.contrast.unwrap_or(st.set.widget_contrast);
    let light = st.widget_bg.get(&w.id).copied().filter(|_| auto)?;
    let saved = ui.t;
    let s = &st.set;
    if light != saved.light {
        ui.t = Theme::new(s.accent_rgb(), s.tint, s.glass_v(), s.lift, s.inner, light)
            .with_accent2(s.accent2_rgb());
    }
    ui.cv.text_shade = Some(if light {
        C(0xffffffff).alpha(0.55)
    } else {
        C(0xff000000).alpha(0.6)
    });
    Some(saved)
}

fn editing_widget(st: &State, id: u32) -> bool {
    st.editing && st.widget_frames.get(&id).is_some_and(|(output, _)| output == &st.widget_edit_out)
}

/// Keep the saved placement reserved, but don't paint *or* intercept input when
/// Bluetooth is empty. Only the editor on this output can show its placeholder.
pub(crate) fn widget_idle_hidden(st: &State, w: &Widget) -> bool {
    w.kind == "btbattery" && !editing_widget(st, w.id)
        && !crate::widget_bt_battery::has_connected(&st.bt)
}

/// виджет прямо на обоях: тема под их яркость (светлая — тёмный текст) и тень у букв в
/// противоположный тон. Решает замер App::widget_contrast; с подложкой — тема шелла как есть
#[cfg(test)]
pub fn draw(ui: &mut Ui, st: &State, id: u32, sw: i32, sh: i32) {
    draw_with_clock_contrast(ui, st, id, sw, sh, None);
}

pub(crate) fn draw_with_clock_contrast(
    ui: &mut Ui, st: &State, id: u32, sw: i32, sh: i32,
    contrast: Option<&crate::widget_clock_contrast::Source<'_>>,
) {
    let Some(w) = st.set.widgets.iter().find(|x| x.id == id) else {
        return;
    };
    if widget_idle_hidden(st, w) {
        return;
    }
    let saved = apply_contrast(ui, st, w);
    draw_widget(ui, st, w, sw, sh, contrast);
    if let Some(s) = saved {
        ui.t = s;
        ui.cv.text_shade = None;
    }
}

// Перед штатным лейаутом проверяем фактический размер, а не сохранённый span:
// Shift намеренно снимает ограничения каталога. Сетки в обычном режиме
// гарантируют min; отдельная проверка также защищает первые кадры configure.
pub(crate) fn widget_is_compact(st: &State, w: &Widget, r: R) -> bool {
    use crate::widget_layout::Position;
    // Новые циферблаты сами укладываются даже в свободный минимум.
    if modern_clock_face(w) {
        return false;
    }
    r.w < 40 || r.h < 34 || (st.set.widget_grid.as_ref()
        .and_then(|l| l.entries.get(&w.id))
        .is_some_and(|e| matches!(e.position, Position::Free { size: Some(_), .. }))
        && !crate::widget_runtime::span_spec(st, w).content_fits(r.w, r.h))
}

pub(crate) fn compact_widget(ui: &mut Ui, st: &State, w: &Widget, r: R, c: C) {
    let t = ui.t;
    let r = r.inset(3);
    if r.empty() {
        return;
    }
    let tm = local_now();
    if matches!(w.kind.as_str(), "clock" | "wallclock") && clock_style(w) == "analog"
        && r.w.min(r.h) >= 24
    {
        let mut compact = w.clone();
        compact.date = Some(false);
        analog(ui, &compact, &tm, r, c);
        return;
    }
    let mut time_area = r;
    let label = match w.kind.as_str() {
        "clock" | "wallclock" => format!("{:02}:{:02}", hikari_px::time::hour(&tm), tm.min),
        "timer" => {
            let timer = st.timers.get(&w.id).cloned().unwrap_or_default();
            if r.w >= 44 && r.h >= 37 {
                let b = (r.w - 2) / 2;
                let y = r.bottom() - 18;
                ui.button(R::new(r.x, y, b, 18), "",
                    if timer.running() {"pause"} else {"play"},
                    Tone::Primary, false, timer.running() || timer.left > 0
                        || (timer.set > 0 && !timer.done), Act::TimerGo(w.id));
                ui.button(R::new(r.x+b+2, y, b, 18), "", "stop",
                    Tone::Plain, false, timer.set > 0 || timer.done || timer.left > 0,
                    Act::TimerReset(w.id));
                time_area.h -= 20;
            }
            ui.zone(time_area, Act::TimerWheel(w.id), Cur::Default);
            crate::timer::fmt(timer.shown(hikari_px::time::unix_now()))
        }
        "media" if !st.media.title.is_empty() && r.w >= 18 && r.h >= 18 => {
            let side = r.w.min(r.h).min(30);
            let btn = R::new(r.x, r.cy()-side/2, side, side);
            let playing=st.media.playing();
            if r.w >= side+34 {
                ui.button(btn, "", if playing {"pause"} else {"play"}, Tone::Primary,
                    false, true, Act::MediaPlay);
                let text = R::new(btn.right()+4, r.y, (r.right()-btn.right()-4).max(0), r.h);
                ui.text_in(font::px(12), text, &st.media.title, t.text_hi);
            } else {
                let btn = R::new(r.x+(r.w-side)/2, btn.y,side,side);
                ui.button(btn, "", if playing {"pause"} else {"play"}, Tone::Primary,
                    false, true, Act::MediaPlay);
            }
            return;
        }
        "graph" => match w.source.as_str() {
            "ram" => format!("{:.0}%", st.sys.mem * 100.0),
            "temp" => format!("{:.0}°", st.sys.temp),
            "gpu" if !st.sys.gpu_sleep => format!("{:.0}%", st.sys.gpu_load * 100.0),
            _ => format!("{:.0}%", st.sys.cpu * 100.0),
        },
        "net" => crate::sys::rate(st.sys.rx),
        _ => String::new(),
    };
    for face in [PX, font::px(12), font::px(10)] {
        if !label.is_empty() && ui.f.width(face, &label) <= time_area.w
            && ui.f.line(face) <= time_area.h {
            ui.text_center(face, time_area, &label, t.text_hi);
            return;
        }
    }
    // Значок круглых часов, календаря и остальных укладывается в квадрат:
    // широкое произвольное окно не растягивает круглые элементы.
    let side = time_area.w.min(time_area.h);
    if side >= 10 {
        let q = R::new(time_area.x + (time_area.w-side)/2, time_area.cy()-side/2, side, side);
        ui.cv.icon_in(kind_icon(&w.kind), q, if side >= 20 {2} else {1}, c);
    }
}

fn widget_content_rect(sw: i32, sh: i32) -> R {
    R::new(0, 0, (sw - 4).max(0), (sh - 4).max(0))
}

pub(crate) fn widget_uses_shell_font(st: &State, w: &Widget, sw: i32, sh: i32) -> bool {
    w.kind == "cal" && calendar_uses_day_tile(st, w, widget_content_rect(sw, sh))
}

fn draw_widget(
    ui: &mut Ui, st: &State, w: &Widget, sw: i32, sh: i32,
    contrast: Option<&crate::widget_clock_contrast::Source<'_>>,
) {
    let id = w.id;
    let t = ui.t;
    let r = widget_content_rect(sw, sh);
    if r.empty() {
        return;
    }
    let c = widget_color(&t, st, w);
    let compact_cal = w.kind == "cal" && calendar_uses_day_tile(st, w, r);
    let custom_panel = w.kind == crate::screen_time_ui::KIND || w.kind == "photo" || compact_cal || w.kind == "tileclock" || styled_media(w);
    if !custom_panel {
        panel(ui, w, r);
    }
    // Тень может выступать, содержимое и его реальные зоны ввода — никогда.
    ui.cv.push_clip(r);
    match w.kind.as_str() {
        "photo" => crate::widget_photo::draw(ui, st, w, r, c),
        crate::screen_time_ui::KIND => crate::screen_time_ui::widget(ui, st, r, c),
        "tileclock" => crate::widget_clock_tiles::draw(ui, r, &w.tile_clock),
        "btbattery" => {
            if crate::widget_bt_battery::has_connected(&st.bt) {
                crate::widget_bt_battery::draw(ui, &st.bt, r, w.bt_fixed_slots);
            } else if editing_widget(st, id) && w.on {
                crate::widget_bt_battery::draw_editor_placeholder(ui, r);
            }
        }
        "cal" if compact_cal => calendar_day_tile(ui, r, &local_now(), crate::i18n::en(), w.frame),
        "media" if styled_media(w) => {
            let before = ui.zones.len();
            crate::widget_media_styles::draw(ui, st, r, media_look(w), c, id);
            if st.editing {
                ui.zones.truncate(before);
            }
        }
        _ if widget_is_compact(st, w, r) => compact_widget(ui, st, w, r, c),
        _ => draw_widget_content(ui, st, w, r, c, contrast),
    }
    // режим расстановки: рамка, весь виджет — ручка; выбранный — с боковыми ручками; ПКМ —
    // настройки
    if editing_widget(st, id) {
        // спрятанный: на столе его нет, в редакторе — затемнён и закрытый глаз
        if !w.on {
            ui.cv.fill(r, t.bg.alpha(0.72));
            ui.cv.icon("eye_off", r.x + r.w / 2 - 7, r.y + r.h / 2 - 7, 2, t.text_dim);
        }
        let sel = st.sel_widget == id;
        if sel {
            ui.cv.fill(r, t.red.fade(0.10));
            ui.cv.outline(r, t.red, 2);
        } else {
            ui.cv.fill(r, t.red.fade(0.04));
            ui.cv.ants(r, t.red.fade(0.7), 4, 0);
        }
        ui.zone(r, Act::WDrag(id), Cur::Grab);
    }
    ui.cv.pop_clip();
}

fn draw_widget_content(
    ui: &mut Ui, st: &State, w: &Widget, r: R, c: C,
    contrast: Option<&crate::widget_clock_contrast::Source<'_>>,
) {
    let id = w.id;
    let t = ui.t;
    let phase = st.sys_phase();
    match w.kind.as_str() {
        "clock" => {
            clock_fit_with_contrast(ui, w, r, c, contrast);
        }
        "graph" => {
            let (ser, full) = st.sys.series(&w.source);
            let data: Vec<f32> = ser.tail(160).iter().map(|v| v / full).collect();
            let (label, val) = match w.source.as_str() {
                "ram" => (
                    "память",
                    crate::tf!(
                        "{:.0}%  {:.1}/{:.0} ГБ",
                        "{:.0}%  {:.1}/{:.0} GB",
                        st.sys.mem * 100.0,
                        st.sys.mem_used,
                        st.sys.mem_total
                    ),
                ),
                "temp" => ("температура", format!("{:.0}°C", st.sys.temp)),
                "gpu" if st.sys.gpu_sleep => ("видеокарта", "сон".into()),
                "gpu" => (
                    "видеокарта",
                    format!("{:.0}°C  {:.0}%", st.sys.gpu_temp, st.sys.gpu_load * 100.0),
                ),
                _ => ("процессор", format!("{:.0}%", st.sys.cpu * 100.0)),
            };
            let pad = if w.frame { 10 } else { 2 };
            let mut gy = pad;
            if w.label {
                ui.cv.icon(
                    match w.source.as_str() {
                        "ram" => "ram",
                        "temp" | "gpu" => "temp",
                        _ => "cpu",
                    },
                    pad,
                    pad + 1,
                    2,
                    c,
                );
                let room=r.w-2*pad-24-ui.w(PX,&val);
                if room>=ui.w(PX,label) {
                    ui.text_in(PX,R::new(pad+20,pad,room,18),label,t.text_dim);
                }
                ui.text_right(PX, R::new(pad, pad, r.w - 2 * pad, 18), &val, t.text);
                gy += 24;
            }
            graph(
                ui,
                R::new(pad, gy, r.w - 2 * pad, r.h - gy - pad),
                &data,
                &w.style,
                &w.anim,
                phase,
                c,
                None,
            );
        }
        "net" => {
            let full = st.sys.h_rx.max().max(st.sys.h_tx.max()).max(64.0 * 1024.0);
            let rx: Vec<f32> = st.sys.h_rx.tail(160).iter().map(|v| v / full).collect();
            let tx: Vec<f32> = st.sys.h_tx.tail(160).iter().map(|v| v / full).collect();
            let pad = if w.frame { 10 } else { 2 };
            let mut gy = pad;
            if w.label {
                ui.cv.icon("net", pad, pad + 1, 2, c);
                let s = crate::tf!("↓{}/с", "↓{}/s", crate::sys::rate(st.sys.rx));
                let s2 = crate::tf!("↑{}/с", "↑{}/s", crate::sys::rate(st.sys.tx));
                let aw=r.w-2*pad-20;
                let space=(aw-6).max(0);
                let a=ui.w(PX,&s).min(space/2); let b=ui.w(PX,&s2).min(space-a);
                ui.text_in(PX,R::new(pad+20,pad,a,18),&s,c);
                ui.text_in(PX,R::new(pad+26+a,pad,b,18),&s2,t.text_dim);
                let left=pad+32+a+b;
                if r.right()-pad-left>=ui.w(PX,&st.sys.iface) {
                    ui.text_right(PX,R::new(left,pad,r.right()-pad-left,18),&st.sys.iface,t.text_faint);
                }
                gy += 24;
            }
            graph(
                ui,
                R::new(pad, gy, r.w - 2 * pad, r.h - gy - pad),
                &rx,
                &w.style,
                &w.anim,
                phase,
                c,
                Some((&tx, t.text_dim)),
            );
        }
        "media" if media_look(w) == "card" => {
            crate::vinyl::card(ui, st, w, r, c);
        }
        "media" => {
            if r.w != r.h && (r.h < 108 || r.w < 228) {
                compact_media(ui,st,w,r,c);
            } else if r.w == r.h {
                media_square(ui, st, R::new(12, 12, r.w - 24, r.h - 24), &w.style, c);
            } else {
                media_card(
                    ui,
                    st,
                    R::new(10, 10, r.w - 20, r.h - 20),
                    &w.style,
                    c,
                    w.label,
                    true,
                );
            }
        }
        "plugin" => {
            crate::plugins::widget(ui, st, &w.source, r, c, w.frame);
        }
        "cal" => {
            let pad = if w.frame { 12 } else { 2 };
            calendar(
                ui,
                st,
                R::new(pad, pad, r.w - 2 * pad, r.h - 2 * pad),
                0,
                c,
                false,
            );
        }
        "timer" => {
            let pad = if w.frame {(r.w.min(r.h)/18).clamp(4,12)} else {4};
            crate::timer::draw(
                ui,
                st,
                id,
                &w.size,
                R::new(pad, pad, r.w - 2 * pad, r.h - 2 * pad),
                c,
            );
        }
        "notes" => {
            let pad = if w.frame { 12 } else { 4 };
            crate::notes::draw(
                ui,
                st,
                id,
                R::new(pad, pad, r.w - 2 * pad, r.h - 2 * pad),
                c,
            );
        }
        _ => {}
    }

}

/// карточка музыки: обложка, трек, полоса, кнопки, эквалайзер
/// плеер: обложка (show_art; без неё строки начинаются от края), название, исполнитель, кнопки,
/// полоса позиции и под ними эквалайзер стилем style ("off" — без него)
#[allow(clippy::too_many_arguments)]
pub fn media_card(ui: &mut Ui, st: &State, r: R, style: &str, c: C, label: bool, show_art: bool) {
    let t = ui.t;
    let m = &st.media;
    if m.title.is_empty() {
        ui.cv.icon("music", r.x, r.y + 2, 2, t.text_faint);
        ui.text_in(
            PX,
            R::new(r.x + 22, r.y, r.w, 18),
            "тишина — ничего не играет",
            t.text_faint,
        );
        if style != "off" {
            viz(
                ui,
                R::new(r.x, r.bottom() - 24, r.w, 24),
                &[],
                style,
                t.border,
                true,
            );
        }
        return;
    }
    let art = st.art.get(&m.art).cloned().flatten();
    let side = (r.h - 30).clamp(32, 64);
    let mut x = r.x;
    if show_art {
        let a = R::new(r.x, r.y, side, side);
        match &art {
            Some(img) => {
                ui.cv.image_scaled(img, a, 1.0);
                ui.cv.outline(a, t.border, 1);
            }
            None => {
                ui.cv.pxbox(a, &BoxStyle::new(t.surface, t.border));
                ui.cv.icon_in("music", a, 3, t.dim);
            }
        }
        x += side + 10;
    }
    let tw = r.right() - x;
    ui.text_in(PX, R::new(x, r.y, tw, 18), &m.title, t.text);
    if label || !m.artist.is_empty() {
        ui.text_in(
            PX,
            R::new(x, r.y + 20, tw, 18),
            if m.artist.is_empty() {
                &m.player
            } else {
                &m.artist
            },
            t.text_dim,
        );
    }
    // кнопки
    let by = r.y + side - 22;
    ui.button(
        R::new(x, by, 26, 22),
        "",
        "prev",
        Tone::Ghost,
        false,
        true,
        Act::MediaPrev,
    );
    ui.button(
        R::new(x + 30, by, 30, 22),
        "",
        if m.playing() { "pause" } else { "play" },
        Tone::Primary,
        false,
        true,
        Act::MediaPlay,
    );
    ui.button(
        R::new(x + 64, by, 26, 22),
        "",
        "next",
        Tone::Ghost,
        false,
        true,
        Act::MediaNext,
    );
    if m.length > 0.0 && r.right() - x - 100 > 40 {
        seek_bar(
            ui,
            st,
            R::new(x + 100, by, r.right() - x - 100, 22),
            c,
            false,
        );
    } else if m.live && r.right() - x - 100 > 40 {
        live_mark(ui, R::new(x + 100, by, r.right() - x - 100, 22), c, t.text_dim, t.border);
    }
    let vy = r.y + side + 6;
    if style != "off" && r.bottom() - vy >= 8 {
        viz(
            ui,
            R::new(r.x, vy, r.w, r.bottom() - vy),
            &st.viz_now(),
            style,
            c,
            st.viz.is_empty() || !m.playing(),
        );
    }
}

/// Компактная полоса для плотной сетки: управление не перекрывает длинное название.
pub(crate) fn compact_media(ui:&mut Ui, st:&State,w:&Widget,r:R,c:C) {
    let t=ui.t; let r=r.inset(if w.frame {6}else{3});
    if r.w<24 || r.h<24 {return}
    let live=!st.media.title.is_empty();
    let side=(r.h-8).clamp(24,64).min((r.w/3).max(1));
    let art=R::new(r.x,r.cy()-side/2,side,side);
    if media_look(w)=="card" && crate::vinyl::has_disc(w) {
        crate::vinyl::compact_disc(ui,st,w,art,c);
    } else if let Some(img)=st.art.get(&st.media.art).cloned().flatten() {
        ui.cv.image_scaled(&img,art,1.0);
    } else { ui.cv.icon_in("music",art,2,t.dim); }
    let col=R::new(art.right()+6,r.y,(r.right()-art.right()-6).max(1),r.h);
    ui.text_in(PX,R::new(col.x,col.y,col.w,18),if live {&st.media.title}else{"тишина"},t.text_hi);
    if col.h>=54 {
        ui.text_in(PX,R::new(col.x,col.y+18,col.w,17),&st.media.artist,t.text_dim);
    }
    let bw=(col.h/3).clamp(20,28).min(col.w);
    let play=R::new(col.x,col.bottom()-bw,bw,bw);
    ui.button(play,"",if st.media.playing(){"pause"}else{"play"},Tone::Primary,false,live,Act::MediaPlay);
    let mut x=play.right()+4;
    if col.w>=198 {
        for (ico,act) in [("prev",Act::MediaPrev),("next",Act::MediaNext)] {
            ui.button(R::new(x,play.y,bw,bw),"",ico,Tone::Ghost,false,live,act); x+=bw+3;
        }
    }
    let sw=col.right()-x;
    if live && st.media.length>0.0 && sw>=24 {
        let seek=R::new(x,play.y,sw,bw);
        if media_look(w)=="card" {
            crate::vinyl::compact_progress(ui,st,w,seek,c);
        } else { seek_bar(ui,st,seek,c,false); }
    } else if live && st.media.live && sw>=60 {
        live_mark(ui,R::new(x+4,play.y,sw-4,bw),c,t.text_dim,t.border);
    }
    if media_look(w)=="eq" && w.style!="off" && play.y-col.y>44 {
        viz(ui,R::new(col.x,col.y+38,col.w,play.y-col.y-40),&st.viz_now(),&w.style,c,
            st.viz.is_empty() || !st.media.playing());
    }
}

/// квадратный виджет музыки: обложка по центру, название и исполнитель, кнопки, перемотка,
/// внизу — эквалайзер
fn media_square(ui: &mut Ui, st: &State, r: R, style: &str, c: C) {
    let t = ui.t;
    let m = &st.media;
    if m.title.is_empty() {
        ui.cv
            .icon_in("music", R::new(r.x, r.y, r.w, r.h - 30), 6, t.text_faint);
        ui.text_center(
            PX,
            R::new(r.x, r.bottom() - 24, r.w, 18),
            "тишина — ничего не играет",
            t.text_faint,
        );
        return;
    }
    let side = (r.h-105).clamp(28,112).min(r.w.max(1));
    let a = R::new(r.x + (r.w - side) / 2, r.y, side, side);
    match st.art.get(&m.art).cloned().flatten() {
        Some(img) => {
            ui.cv.image_scaled(&img, a, 1.0);
            ui.cv.outline(a, t.border, 1);
        }
        None => {
            ui.cv.pxbox(a, &BoxStyle::new(t.surface, t.border));
            ui.cv.icon_in("music", a, 4, t.dim);
        }
    }
    let mut y = a.bottom() + 8;
    ui.text_center(PX, R::new(r.x, y, r.w, 18), &m.title, t.text);
    y += 20;
    ui.text_center(
        PX,
        R::new(r.x, y, r.w, 18),
        if m.artist.is_empty() {
            &m.player
        } else {
            &m.artist
        },
        t.text_dim,
    );
    y += 24;
    let bx = r.x + (r.w - 98) / 2;
    ui.button(
        R::new(bx, y, 30, 24),
        "",
        "prev",
        Tone::Ghost,
        false,
        true,
        Act::MediaPrev,
    );
    ui.button(
        R::new(bx + 34, y, 30, 24),
        "",
        if m.playing() { "pause" } else { "play" },
        Tone::Primary,
        false,
        true,
        Act::MediaPlay,
    );
    ui.button(
        R::new(bx + 68, y, 30, 24),
        "",
        "next",
        Tone::Ghost,
        false,
        true,
        Act::MediaNext,
    );
    y += 28;
    if m.length > 0.0 {
        seek_bar(ui, st, R::new(r.x, y, r.w, 16), c, false);
    } else if m.live {
        live_mark(ui, R::new(r.x, y, r.w, 16), c, t.text_dim, t.border);
    }
    y += 20;
    if style != "off" && r.bottom() - y >= 8 {
        viz(
            ui,
            R::new(r.x, y, r.w, r.bottom() - y),
            &st.viz_now(),
            style,
            c,
            st.viz.is_empty() || !m.playing(),
        );
    }
}

/// прямой эфир — вместо полосы позиции: точка, «эфир» и черта до правого края; перематывать нечего
pub(crate) fn live_mark(ui: &mut Ui, r: R, dot: C, text: C, line: C) {
    let mid = r.y + r.h / 2;
    ui.cv.fill(R::new(r.x, mid - 3, 6, 6), dot);
    let w = ui.text_in(PX, R::new(r.x + 12, mid - 9, (r.w - 12).max(0), 18), "эфир", text);
    let x = r.x + 12 + w + 8;
    if r.right() - x > 6 {
        ui.cv.fill(R::new(x, mid - 1, r.right() - x, 2), line);
    }
}

/// полоса позиции трека: щёлкнуть или потянуть — перемотка (пока тянут, бегунок там, где
/// курсор); big — толстая, с крупным бегунком (вкладка музыки)
pub fn seek_bar(ui: &mut Ui, st: &State, r: R, c: C, big: bool) {
    let t = ui.t;
    let m = &st.media;
    let k = st
        .seek
        .unwrap_or((m.now_pos() / m.length.max(0.001)) as f32)
        .clamp(0.0, 1.0);
    let hov = ui.hover(r) || st.seek.is_some();
    let th = if big { 4 } else { 2 };
    let ty = r.y + (r.h - th) / 2;
    let kx = r.x + (r.w as f32 * k) as i32;
    let track = if big {
        t.code_bg.lerp(t.border, 0.6)
    } else if hov {
        t.text_faint
    } else {
        t.border
    };
    ui.cv.fill(R::new(r.x, ty, r.w, th), track);
    ui.cv.fill(R::new(r.x, ty, kx - r.x, th), c);
    if big {
        ui.cv.fill(
            R::new(kx - 4, ty - 4, 8, th + 8),
            if hov { t.ember } else { t.text_hi },
        );
    } else {
        ui.cv.fill(
            R::new(
                kx - 2,
                ty - if hov { 3 } else { 2 },
                4,
                if hov { 8 } else { 6 },
            ),
            t.ember,
        );
    }
    ui.zone(r, Act::MediaSeek, Cur::Pointer);
}

fn calendar_uses_day_tile(st: &State, w: &Widget, r: R) -> bool {
    use crate::widget_layout::{Position, Span};
    let spec = crate::widget_layout::catalog(w);
    if !spec.content_fits(r.w, r.h) {
        return true;
    }
    let one = Span::new(1, 1);
    st.set.widget_grid.as_ref().and_then(|l| l.entries.get(&w.id)).is_some_and(|e| {
        // У свободного размера важна рамка, не запомненный до Shift span.
        if matches!(e.position, Position::Free { size: Some(_), .. }) {
            return false;
        }
        st.widget_frames.get(&w.id)
            .and_then(|(out, _)| st.widget_grids.get(out))
            .and_then(|g| g.size(one))
            .map_or(e.span == one, |size| size == (r.w, r.h))
    })
}

fn calendar_weekday(wday: u32, english: bool) -> &'static str {
    let labels = if english {
        ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"]
    } else {
        ["ВС", "ПН", "ВТ", "СР", "ЧТ", "ПТ", "СБ"]
    };
    labels.get(wday as usize).copied().unwrap_or("")
}

fn calendar_accent(accent: C, background: C) -> C {
    let luminance = |c: C| {
        let (r, g, b) = c.rgbf();
        let srgb = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * srgb(r) + 0.7152 * srgb(g) + 0.0722 * srgb(b)
    };
    let bg = luminance(background);
    let toward = C::hex(if bg < 0.179 { 0xffffff } else { 0x000000 });
    // Оставляем акцент как есть, если читается, иначе слегка меняем яркость, не тему.
    (0..=16).map(|i| accent.lerp(toward, i as f32 / 16.0)).find(|&c| {
        let l = luminance(c);
        (l.max(bg) + 0.05) / (l.min(bg) + 0.05) >= 4.5
    }).unwrap_or(toward)
}

fn calendar_face(size: i32) -> font::Face {
    // PX (16) — динамический кегль строк интерфейса, а здесь размер задаёт рамка.
    let px = if size == i32::from(PX.px) { PX.px - 1 } else { size as u16 };
    font::px(px)
}

pub(crate) fn compact_tile_radius(r: R) -> f32 {
    (r.w.min(r.h) as f32 * 0.12).clamp(2.0, 28.0)
}

pub(crate) fn compact_tile_inset(r: R) -> i32 {
    (r.w.min(r.h) / 11).max(2)
}

/// Общий корпус компактной плитки: ни рамки, ни наружной тени.
fn compact_tile_body(ui: &mut Ui, r: R) {
    ui.cv.smooth_rect(r, compact_tile_radius(r), ui.t.bg, C(0), 0.0);
}

/// Одна клетка: только число и день недели, как печатная плитка.
fn calendar_day_tile(ui: &mut Ui, r: R, now: &hikari_px::time::Tm, english: bool, frame: bool) {
    let side = r.w.min(r.h);
    if side < 12 {
        return;
    }
    if frame {
        compact_tile_body(ui, r);
    }
    let saved_shade = ui.cv.text_shade;
    if frame {
        ui.cv.text_shade = None;
    }
    let fg = ui.t.text_hi;
    let accent = calendar_accent(ui.t.alert, ui.t.bg);
    let inset = compact_tile_inset(r);
    let wd = calendar_weekday(now.wday, english);
    let label_y = r.y + inset;
    let max_w = r.w - 2 * inset;
    let weekday_h = (8..=(side / 7).clamp(8, 36)).rev().find_map(|size| {
        let face = calendar_face(size);
        let (top, h, left, w) = ink(ui.f, face, wd);
        if w <= 0 || w > max_w || h <= 0 || h > side / 4 {
            return None;
        }
        ui.cv.text(ui.f, face, r.right() - inset - left - w, label_y - top, wd, accent);
        Some(h)
    }).unwrap_or(0);

    let day = now.day.to_string();
    let top = label_y + weekday_h + (side / 20).max(1);
    let bottom = r.bottom() - inset;
    let max_h = (r.h * 54 / 100).min(bottom - top);
    let (_, h, _, w) = ink_exact(ui.f, font::px(24), &day);
    let estimate = (24 * max_h / h.max(1)).min(24 * max_w / w.max(1));
    // Только конечный набор кеглей: окно не наполняет кеш на каждом пикселе Shift.
    let capped = (estimate.saturating_add(4).clamp(8, 192) / 4) * 4;
    for size in (8..=capped).rev().step_by(4) {
        let face = calendar_face(size);
        let (it, ih, il, iw) = ink_exact(ui.f, face, &day);
        if ih > 0 && ih <= max_h && iw > 0 && iw <= max_w {
            let x = r.x + (r.w - iw) / 2 - il;
            let y = (r.y + r.h * 57 / 100 - ih / 2).clamp(top, bottom - ih) - it;
            ui.cv.text(ui.f, face, x, y, &day, fg);
            break;
        }
    }
    ui.cv.text_shade = saved_shade;
}

/// месяц сеткой: сегодня — в акценте, выходные — тусклее
pub fn calendar(ui: &mut Ui, st: &State, r: R, month_shift: i32, c: C, nav: bool) {
    let t = ui.t;
    let now = local_now();
    let mut y = now.year;
    let mut m = now.mon as i32 - 1 + month_shift;
    y += m.div_euclid(12);
    m = m.rem_euclid(12);
    let title = format!("{} {}", crate::i18n::tr(RU_MON_NOM[m as usize]), y);
    let head = R::new(r.x, r.y, r.w, 22);
    if nav {
        ui.button(
            R::new(head.x, head.y, 24, 22),
            "",
            "left",
            Tone::Ghost,
            false,
            true,
            Act::CalMonth(-1),
        );
        ui.button(
            R::new(head.right() - 24, head.y, 24, 22),
            "",
            "right",
            Tone::Ghost,
            false,
            true,
            Act::CalMonth(1),
        );
        ui.text_center(PX, head, &title, if month_shift == 0 { t.text } else { c });
        ui.zone(
            R::new(head.x + 30, head.y, head.w - 60, head.h),
            Act::CalMonth(0),
            Cur::Pointer,
        );
    } else {
        ui.text_in(PX, head, &title, t.text);
    }
    let cw = r.w / 7;
    let ch = ((r.h - 50) / 6).max(16);
    for (i, d) in ["пн", "вт", "ср", "чт", "пт", "сб", "вс"]
        .iter()
        .enumerate()
    {
        ui.text_center(
            PX,
            R::new(r.x + i as i32 * cw, r.y + 26, cw, 18),
            d,
            if i >= 5 {
                t.red.fade(0.7)
            } else {
                t.text_faint
            },
        );
    }
    // первый день месяца
    let first = days_from_civil(y, m as u32 + 1, 1);
    let wd = ((first + 3).rem_euclid(7)) as i32; // 0 = пн
    let dim = days_in_month(y, m as u32 + 1);
    let gy = r.y + 48;
    for d in 1..=dim as i32 {
        let cell = d - 1 + wd;
        let (cx, cy) = (r.x + (cell % 7) * cw, gy + (cell / 7) * ch);
        let rr = R::new(cx + 1, cy, cw - 2, ch - 2);
        let today = month_shift == 0 && d == now.day as i32;
        let day = first + d as i64 - 1;
        let picked = nav && st.cal_pick == Some(day);
        if today {
            ui.cv.pxbox(rr, &BoxStyle::new(c, t.ember).bevel(true));
        } else if picked {
            ui.cv.pxbox(rr, &BoxStyle::new(t.surface_hi, c));
        } else if nav && ui.hover(rr) {
            ui.cv.fill(rr, t.surface_hi);
        }
        let col = if today {
            t.on_accent
        } else if picked {
            t.text_hi
        } else if cell % 7 >= 5 {
            t.red.lerp(t.text, 0.4)
        } else {
            t.text
        };
        ui.text_center(PX, rr, &d.to_string(), col);
        // во всплывашке день выбирается щелчком: сверху — через сколько он
        if nav {
            ui.zone(rr, Act::CalDay(day), Cur::Pointer);
        }
    }
}

/// подпись к выбранному дню: «завтра», «через 13 дней», «3 дня назад»; сегодня — пусто
pub fn days_until(d: i64) -> String {
    let n = d.abs();
    // 1 день, 2–4 дня, 5–20 дней; 21 день, 22 дня…
    let word = match (n % 10, n % 100) {
        (1, x) if x != 11 => "день",
        (2..=4, x) if !(12..=14).contains(&x) => "дня",
        _ => "дней",
    };
    match d {
        0 => String::new(),
        1 => crate::i18n::tr("завтра").into(),
        -1 => crate::i18n::tr("вчера").into(),
        d if d > 0 => crate::tf!(
            "через {} {}",
            "in {} {}",
            n,
            if crate::i18n::en() { "days" } else { word }
        ),
        _ => crate::tf!(
            "{} {} назад",
            "{} {} ago",
            n,
            if crate::i18n::en() { "days" } else { word }
        ),
    }
}

pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// значок вида виджета (каталог, миниатюры)
pub fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "clock" | "wallclock" | "tileclock" => "clock",
        "photo" => "image",
        crate::screen_time_ui::KIND => "chart",
        "btbattery" => "bt",
        "graph" => "chart",
        "net" => "net",
        "media" => "music",
        "vinyl" => "vinyl",
        "plugin" => "grid",
        "cal" => "cal",
        "timer" => "timer",
        "notes" => "pen",
        _ => "grid",
    }
}

/// ширина панели редактора (поверхность — на 4 px шире под тень)
pub const EDITBAR_W: i32 = 556;

impl State {
    /// доля секунды с последнего замера датчиков — для бегущих графиков
    pub fn sys_phase(&self) -> f32 {
        self.sys
            .at
            .map(|a| a.elapsed().as_secs_f32().min(1.0))
            .unwrap_or(0.0)
    }
}

impl App {
    /// какие виджеты без подложки стоят на светлых обоях: замер по готовой картинке обоев под
    /// каждым (после новых обоев, перестановки, смены настроек). Порог с запасом в обе стороны,
    /// чтобы виджет на границе не мигал темой при каждом пересчёте
    pub fn widget_contrast(&mut self) {
        let wc_id = crate::wallclock::widget(&self.st).map(|w| w.id);
        let fallback_rgb = self.st.wall_cands.first().copied();
        let mut res_bg = std::collections::HashMap::new();
        let mut res_tint = std::collections::HashMap::new();
        for s in self.surfs.values().filter(|s| !s.closing) {
            let id = match s.kind {
                SKind::Widget(id) => id,
                SKind::WallClock => match wc_id {
                    Some(id) => id,
                    None => continue,
                },
                _ => continue,
            };
            let r = visible_rect(s);
            let (ow, oh) = self.output_size(&s.output);
            let sample = match crate::wall::image_on(&self.st, &s.output) {
                Some(img) => wall_sample(img, ow, oh, r),
                None => Some((if self.st.t.light { 0.9 } else { 0.1 }, None)),
            };
            let Some((l, hue_sat)) = sample else { continue };
            let was = self.st.widget_bg.get(&id).copied();
            let light = match was {
                Some(true) => l > 0.45,
                Some(false) => l > 0.58,
                None => l > 0.52,
            };
            res_bg.insert(id, light);
            let tint = match hue_sat {
                Some((h, sat)) => {
                    let v = if light { 0.45 } else { 0.88 };
                    C(0xff00_0000 | crate::wall::hsv(h, sat.clamp(0.55, 0.90), v))
                }
                None => match fallback_rgb {
                    Some(rgb) => {
                        let base = C(0xff00_0000 | rgb);
                        if light {
                            base.lerp(C::hex(0x0b0909), 0.35)
                        } else {
                            base
                        }
                    }
                    None => {
                        if light {
                            C::hex(0x3a3a42)
                        } else {
                            C::hex(0xd0d4dc)
                        }
                    }
                },
            };
            res_tint.insert(id, tint);
        }
        if res_bg != self.st.widget_bg || res_tint != self.st.widget_tint {
            self.st.widget_bg = res_bg;
            self.st.widget_tint = res_tint;
            self.dirty_where(|k| matches!(k, SKind::Widget(_) | SKind::WallClock));
            if self.st.menu.as_ref().is_some_and(|m| m.widget.is_some()) {
                self.dirty(&SKind::Menu);
            }
        }
    }

    /// выбрать виджет в редакторе и перерисовать рамку, угловые ручки и панель
    pub fn select_widget(&mut self, id: u32) {
        if self.st.sel_widget == id {
            return;
        }
        let prev = self.st.sel_widget;
        self.st.sel_widget = id;
        if prev != 0 {
            self.dirty(&SKind::Widget(prev));
        }
        self.dirty(&SKind::Widget(id));
        self.dirty(&SKind::WallClock);
        self.dirty(&SKind::EditGrid);
        self.dirty(&SKind::EditHandles);
        self.dirty(&SKind::EditBar);
    }

    pub fn sync_widgets(&mut self) {
        if self.st.editing && (self.st.locked || self.output_obj(&self.st.widget_edit_out).is_none()) {
            if self.st.locked { self.st.edit_reopen = false; }
            self.set_editing(false);
            return;
        }
        self.res.widget_fonts.retain(&self.st.set.widgets);
        let old_frames=std::mem::take(&mut self.st.widget_frames);
        self.widget_refresh_frames();
        self.st.music_pages_sync();
        let wc_id=crate::wallclock::widget(&self.st).map(|w|w.id);
        let mut wanted:std::collections::BTreeMap<String,Vec<(u64,u32,R)>>=Default::default();
        for (&id,(out,r)) in &self.st.widget_frames {
            if wc_id==Some(id) || self.st.flow_hide_widget(id) {continue}
            let z=self.st.set.widget_grid.as_ref().and_then(|l|l.entries.get(&id)).map_or(0,|e|e.z);
            wanted.entry(out.clone()).or_default().push((z,id,*r));
        }
        for ws in wanted.values_mut() {
            // Временная рамка пластинки не мешает остальным. При появлении
            // добавляем её в конец слоя, не пересоздавая давно видимые поверхности.
            ws.sort_by_key(|&(z,id,_)| {
                let flow = self.st.flow_platform.show_vinyl && self.st.set.widgets.iter()
                    .find(|w| w.id == id)
                    .is_some_and(|w| crate::flow_extras::vinyl_revealed(&self.st, w));
                (flow, z, id)
            });
        }
        let mut existing:std::collections::BTreeMap<String,Vec<(u32,u32)>>=Default::default();
        let prev:Vec<_>=self.surfs.iter().filter_map(|(&sid,s)|if let SKind::Widget(id)=s.kind{
            (!s.closing).then(|| (sid,id,s.output.clone()))
        }else{None}).collect();
        for (sid,id,out) in prev {
            if !wanted.get(&out).is_some_and(|ws|ws.iter().any(|&(_,v,_)|v==id)) {
                if wc_id==Some(id) && self.st.widget_frames.get(&id).is_some_and(|(o,_)|*o==out) {
                    self.retire(sid,SKind::WallClock);
                } else { self.close(sid); }
            } else { existing.entry(out).or_default().push((sid,id)); }
        }
        let mut added=false;
        for (out, ws) in wanted {
            let live = existing.get(&out).map_or(&[][..], Vec::as_slice);
            let plan = crate::widget_runtime::stack_plan(live, ws.iter().map(|&(_, id, _)| id));
            for ((_, id, r), placement) in ws.into_iter().zip(plan) {
                use crate::widget_runtime::StackPlacement;
                let (ww, wh) = (r.w + 4, r.h + RISE + 4);
                let (x, sy) = (r.x, r.y - RISE);
                match placement {
                    StackPlacement::Reuse(sid) => {
                        self.sync_widget_frame(sid, R::new(x, sy, ww, wh));
                    }
                    StackPlacement::Create { replace } => {
                        // Raise сдержан: старая плитка держит текущий буфер
                        // до появления нового и не проигрывает подъём снова.
                        let entrance = replace.and_then(|sid| self.surfs.get(&sid))
                            .map(|s| (s.born, s.fresh));
                        if let Some(old) = replace { self.retire(old,SKind::Widget(id)); }
                        let kb=if (self.st.editing && out==self.st.widget_edit_out) || self.st.set.widgets.iter().any(|w|w.id==id && w.kind=="notes") {
                            KeyboardInteractivity::OnDemand
                        } else {KeyboardInteractivity::None};
                        let sid=self.mk(SKind::Widget(id),&out,Layer::Bottom,"hikari-widget",
                            Anchor::TOP|Anchor::LEFT,(ww,wh),(sy,0,0,x),-1,kb);
                        if let Some(s)=self.surfs.get_mut(&sid) {
                            s.margin = (x, sy);
                            s.applied = (x, sy);
                            if let Some((born, fresh)) = entrance {
                                s.born = born;
                                s.fresh = fresh;
                            }
                        }
                        added |= out == self.st.widget_edit_out;
                    }
                }
            }
        }
        // При входе в редактор часы из-под объекта тоже поднимаются на Bottom.
        if self.st.editing && wc_id.and_then(|id|self.st.widget_frames.get(&id))
            .is_some_and(|(o,_)|o==&self.st.widget_edit_out)
            && !self.surfs.values().any(|s|s.kind==SKind::WallClock && !s.closing
                && s.output==self.st.widget_edit_out && s.anchor_side=="edit") {
            added=true;
        }
        self.sync_wallclock_surface();
        if added && self.st.editing {
            for id in self.find(&SKind::EditHandles) {self.destroy(id);}
            self.sync_edit_handles();
        }
        if old_frames!=self.st.widget_frames {
            self.dirty(&SKind::EditGrid);
            self.desk_relayout();
        }
        self.widget_contrast();
    }

    pub fn sync_edit_grid(&mut self) {
        if !self.st.editing {
            return;
        }
        self.sync_edit_handles();
        if self
            .find(&SKind::EditGrid)
            .into_iter()
            .any(|id| !self.st.stale_grids.contains(&id))
        {
            return;
        }
        let out = self.st.widget_edit_out.clone();
        let id = self.mk(
            SKind::EditGrid,
            &out,
            Layer::Background,
            "hikari-grid",
            Anchor::all(),
            (0, 0),
            (0, 0, 0, 0),
            -1,
            KeyboardInteractivity::None,
        );
        // мышь сквозь сетку — к виджетам и столу
        if let Some(s) = self.surfs.get_mut(&id) {
            s.input = Some(vec![]);
        }
    }

    /// ручки выбранного виджета — своя поверхность во весь экран на слое виджетов (Bottom, под
    /// окнами), созданная после них: соседний виджет их не заслоняет. Мышь ловят только ручки
    fn sync_edit_handles(&mut self) {
        if !self.find(&SKind::EditHandles).is_empty() {
            return;
        }
        let out = self.st.widget_edit_out.clone();
        let id = self.mk(
            SKind::EditHandles,
            &out,
            Layer::Bottom,
            "hikari-handles",
            Anchor::all(),
            (0, 0),
            (0, 0, 0, 0),
            -1,
            KeyboardInteractivity::OnDemand,
        );
        if let Some(s) = self.surfs.get_mut(&id) {
            // до первого кадра — сквозь: иначе пустой слой во весь экран заберёт все щелчки
            s.pass_through(&self.compositor);
            s.layer.commit();
        }
    }

    pub fn set_editing(&mut self, on: bool) {
        let was = self.st.editing;
        if on && !was {
            // A previous async photo import belongs to the saved album, not to this draft.
            if self.st.photo.importing {
                self.toast_note("Фото", "Дождитесь окончания добавления фото");
                return;
            }
            if let Err(e) = self.widget_prepare_persisted_baseline() {
                self.toast_note("Виджеты", &e.to_string());
                return;
            }
            self.st.widget_edit_out = self.focus_out();
            self.widget_history_begin();
        }
        if !on && was {
            self.widget_editor_cancel();
            self.widget_history_abandon();
        }
        self.st.editing = on;
        if on {
            // окно настроек уходит на время расстановки и вернётся на той же вкладке
            if self.st.settings_shown {
                self.st.edit_reopen = true;
                self.close_settings();
            }
            let out = self.st.widget_edit_out.clone();
            self.sync_edit_grid();
            if self.find(&SKind::EditBar).is_empty() {
                // по центру под баром; панель можно утащить за заголовок (Act::EditBarDrag)
                let top = self.bar_bottom(&out) + 12;
                let (ow, _) = self.output_size(&out);
                let width = (EDITBAR_W + 4).min(ow.max(1));
                let x = (ow - width) / 2;
                // слой Top и клавиатура по требованию: панель не перекрывает скриншотилку и не
                // забирает у неё клавиши; Esc и Enter — после щелчка по панели
                let id = self.mk(
                    SKind::EditBar,
                    &out,
                    Layer::Top,
                    "hikari-menu",
                    Anchor::TOP | Anchor::LEFT,
                    (width, 52),
                    (top, 0, 0, x),
                    -1,
                    KeyboardInteractivity::OnDemand,
                );
                if let Some(s) = self.surfs.get_mut(&id) {
                    s.margin = (x, top);
                    s.applied = (x, top);
                }
            }
        } else {
            self.close_kind(&SKind::EditBar);
            self.close_kind(&SKind::EditGrid);
            for id in self.find(&SKind::EditHandles) {
                self.destroy(id);
            }
            for id in std::mem::take(&mut self.st.stale_grids) {
                self.destroy(id);
            }
            self.st.widget_edit_out.clear();
            if was && std::mem::take(&mut self.st.edit_reopen) {
                self.open_settings();
            }
        }
        self.sync_widgets();
        if self.st.editing && !self.st.widget_frames.get(&self.st.sel_widget)
            .is_some_and(|(o, _)| o == &self.st.widget_edit_out)
        {
            // Вызов редактора на другом выходе не должен выбирать или удалять чужой виджет.
            let first = self.st.set.widgets.iter().find(|w| {
                self.st.widget_frames.get(&w.id)
                    .is_some_and(|(o, _)| o == &self.st.widget_edit_out)
            }).map_or(0, |w| w.id);
            self.select_widget(first);
        }
        // плашка плеера на пустом столе прячется на время расстановки
        self.ovmedia_sync();
        // при расстановке щелчок по виджету даёт шеллу клавиатуру: Shift (без магнитов) виден
        let notes: Vec<u32> = self
            .st
            .set
            .widgets
            .iter()
            .filter(|w| w.kind == "notes")
            .map(|w| w.id)
            .collect();
        for s in self
            .surfs
            .values_mut()
            .filter(|s| matches!(s.kind, SKind::Widget(_)) && !s.closing)
        {
            let keep = matches!(s.kind, SKind::Widget(id) if notes.contains(&id));
            s.layer.set_keyboard_interactivity(if (on && s.output==self.st.widget_edit_out) || keep {
                KeyboardInteractivity::OnDemand
            } else {
                KeyboardInteractivity::None
            });
            s.layer.commit();
        }
        self.dirty_where(|k| matches!(k, SKind::Widget(_)));
    }

    /// левый верхний угол панели редактора (её можно утащить)
    fn editbar_pos(&self) -> (i32, i32) {
        self.surfs
            .values()
            .find(|s| s.kind == SKind::EditBar)
            .map(|s| s.margin)
            .unwrap_or((100, 60))
    }

    pub fn open_widget_menu(&mut self, id: u32) {
        let Some(w) = self.st.set.widgets.iter().find(|w| w.id == id).cloned() else {
            return;
        };
        let (x, y, ww) = self
            .surfs
            .values()
            .find(|s| {
                !s.closing
                    && (s.kind == SKind::Widget(id)
                        || (w.kind == "wallclock" && s.kind == SKind::WallClock))
            })
            .map(|s| {
                let r = visible_rect(s);
                (r.x, r.y, r.w)
            })
            .unwrap_or_else(|| {
                let (a, _) = size_of(&w, &mut self.res.wfonts);
                (100, 100, a - 4)
            });
        let out = if self.st.editing { self.st.widget_edit_out.clone() } else {
            self.st.widget_frames.get(&id).map(|(out,_)|out.clone()).unwrap_or_else(||self.focus_out())
        };
        let title = crate::tf!(
            "виджет: {}",
            "widget: {}",
            crate::i18n::tr(name_of(KINDS, &w.kind))
        );
        // в редакторе — под его панелью, у её левого края; иначе — у самого виджета
        let (mx, my) = if self.st.editing {
            let (bx, by) = self.editbar_pos();
            (bx, by + 52)
        } else {
            (x + ww - 30, y + 30)
        };
        let mut m = MenuState::new(&out, mx, my, &title, widget_menu(&w));
        m.widget = Some(id);
        m.panel = Some(w.clone());
        if w.color.starts_with('#') {
            self.st.w_hex.set(&w.color);
        } else {
            self.st.w_hex.wipe();
        }
        self.open_menu(m);
    }


}

#[cfg(test)]
mod tests {
    use super::*;

    /// все виджеты и циферблаты одним листом в обеих темах — снимок по просьбе стенда
    #[test]
    fn sheet_of_every_widget() {
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let mut list: Vec<Widget> = vec![];
        let mut add = |kind: &str, set: &dyn Fn(&mut Widget)| {
            let mut w = Widget::new(list.len() as u32 + 1, kind);
            set(&mut w);
            list.push(w);
        };
        for (style, _) in CLOCK_STYLES {
            add("clock", &|w| w.style = style.to_string());
        }
        for (look, _) in MEDIA_LOOKS {
            add("media", &|w| w.look = look.to_string());
        }
        for (style, _) in STYLES {
            add("graph", &|w| w.style = style.to_string());
        }
        for (kind, _) in KINDS.iter().filter(|k| !["clock", "media", "graph", "plugin", "wallclock"].contains(&k.0)) {
            add(kind, &|w| w.text = "купить хлеб\nпозвонить".into());
        }
        let grid = crate::widget_layout::Grid::new(crate::widget_layout::Preset::Medium, (1920, 1080), R::new(0, 0, 1920, 1080)).unwrap();
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        (st.media.title, st.media.artist, st.media.length) = ("Resonance".into(), "HOME".into(), 212.0);
        for i in 0..90 {
            st.sys.h_cpu.push(0.4 + 0.3 * (i as f32 * 0.4).sin());
        }
        st.set.widgets = list;
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            let mut img = image::RgbImage::from_fn(1500, 2700, |x, y| image::Rgb([70 + (x / 24) as u8, 84 + (y / 40) as u8, 104]));
            let (mut x, mut y, mut low) = (12, 12, 0);
            for w in &st.set.widgets {
                let span = crate::widget_layout::catalog(w).default;
                let r = grid.rect(0, 0, span).unwrap();
                if x + r.w > 1488 {
                    (x, y, low) = (12, y + low + 12, 0);
                }
                let (ww, hh) = (r.w + 4, r.h + 4);
                let mut buf = vec![0u32; (ww * hh) as usize];
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut buf, ww, hh), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                draw(&mut ui, &st, w.id, ww, hh);
                for (i, v) in buf.iter().enumerate() {
                    let (px, py) = (x + i as i32 % ww, y + i as i32 / ww);
                    if px < 1500 && py < 2700 {
                        let q = img.get_pixel_mut(px as u32, py as u32);
                        let a = v >> 24;
                        for (c, s) in q.0.iter_mut().zip([16, 8, 0]) {
                            *c = ((v >> s & 255) + *c as u32 * (255 - a) / 255).min(255) as u8;
                        }
                    }
                }
                x += r.w + 12;
                low = low.max(r.h);
            }
            img.save(format!("{dir}/widgets-{}.png", if light { "light" } else { "dark" })).unwrap();
        }
    }

    #[test]
    fn days_until_reads_in_russian() {
        assert_eq!(days_until(0), "");
        assert_eq!(days_until(13), "через 13 дней");
        assert_eq!(days_until(21), "через 21 день");
        assert_eq!(days_until(22), "через 22 дня");
        assert_eq!(days_until(-3), "3 дня назад");
        assert_eq!(days_until(-11), "11 дней назад");
    }

    #[test]
    fn clock_defaults_without_weather_and_sizes_include_rise() {
        let mut f = crate::font::Fonts::new();
        let clk = Widget::new(1, "clock");
        assert!(!clk.weather);

        let mut stretched = Widget::new(2, "cal");
        stretched.w = 240;
        stretched.h = 200;
        assert_eq!(size_of(&stretched, &mut f), (244, 204 + RISE));

        let wc = Widget::new(3, "wallclock");
        assert_eq!(size_of(&wc, &mut f), crate::wallclock::frame_size(&wc, &mut f));

        let mut s: crate::config::Settings =
            serde_json::from_str(r#"{"widgets":[{"id":1,"kind":"clock","weather":true}]}"#)
                .unwrap();
        s.sanitize();
        assert!(!s.widgets[0].weather);
    }

    #[test]
    fn new_faces_default_to_no_date_but_old_explicit_dates_round_trip() {
        for kind in ["clock", "wallclock"] {
            let w = &mut Widget::new(1, kind);
            assert!(w.clock_date(), "дата обычного старого циферблата остаётся");
            for style in ["matrix", "monoblock", "standby", "expressive"] {
                set_opt(w, "style", style);
                assert!(!w.clock_date(), "{kind}/{style}");
            }
            set_opt(w, "style", "terminal");
            assert_eq!(w.style, "matrix");
            set_opt(w, "date", "");
            assert_eq!(w.date, Some(true));
            let saved = serde_json::to_string(w).unwrap();
            let reloaded: Widget = serde_json::from_str(&saved).unwrap();
            assert!(reloaded.clock_date());
        }
        let legacy: Widget = serde_json::from_str(
            r#"{"id":73,"kind":"wallclock","style":"matrix","date":false,"seconds":true}"#,
        ).unwrap();
        assert_eq!(legacy.id, 73);
        assert_eq!(clock_style_of(&legacy), "matrix");
        assert!(!legacy.clock_date());
        assert!(legacy.seconds && clock_face_shows_seconds(&legacy));
    }

    fn calendar_font_raster(
        f: &mut font::Fonts, t: Theme, day: u32, english: bool, w: i32, h: i32,
    ) -> Vec<u32> {
        let mut ic = crate::icons::Icons::new("");
        let (ww, hh) = (w + 8, h + 8);
        let r = R::new(4, 4, w, h);
        let mut px = vec![0; (ww * hh) as usize];
        let mut ui = Ui { cv: crate::gfx::Canvas::new(&mut px, ww, hh),
            f, ic: &mut ic, t, zones: Vec::new(), ptr: None,
            down: false, anim: false, blink: false, tr: crate::i18n::tr };
        let now = hikari_px::time::Tm { day, year: 2026, mon: 12, hour: 12, min: 0, sec: 0, wday: 6 };
        calendar_day_tile(&mut ui, r, &now, english, true);
        assert!(ui.zones.is_empty());
        drop(ui);
        // сглаженные тонкие буквы редко дают чистый цвет: день недели узнаём по красноте,
        // число — по тому, что оно заметно отличается от плитки
        let ch = |p: u32, s: u32| (p >> s & 255) as i32;
        let red = |p: u32| ch(p, 16) > ch(p, 8) + 40 && ch(p, 16) > ch(p, 0) + 40;
        let ink = |p: u32| (ch(p, 8) - ch(t.bg.0, 8)).abs() > 90;
        let mut label = false;
        let mut numeral = false;
        for y in 0..hh {
            for x in 0..ww {
                let p = px[(y * ww + x) as usize];
                assert!(p == 0 || r.contains(f64::from(x), f64::from(y)));
                label |= p >> 24 == 255 && red(p) && y < r.y + r.h / 3 && x > r.x + r.w / 2;
                numeral |= p >> 24 == 255 && ink(p) && y > r.y + r.h / 3;
            }
        }
        assert!(label && numeral, "{day}/{english}/{w}×{h}");
        assert_eq!(px[(r.y * ww + r.x) as usize], 0);
        assert_eq!(px[(r.cy() * ww + r.x + 1) as usize], t.bg.premul());
        px
    }

    #[test]
    fn calendar_day_tile_uses_local_weekday_and_keeps_ink_in_frame() {
        assert_eq!(calendar_weekday(6, false), "СБ");
        assert_eq!(calendar_weekday(6, true), "SAT");
        assert_eq!(calendar_weekday(0, false), "ВС");
        for name in ["Geist", "serif", "Hikari Nonexistent Calendar Test Font"] {
            let mut f = font::Fonts::with(name);
            f.set_ui_size(29); // эта величина не должна обрезать кегль в маленькой плитке
            for (day, english, w, h) in [
                (19, false, 93, 93), (7, true, 93, 93), (19, true, 36, 32), (7, false, 36, 32),
            ] {
                for (accent, light) in [(0xee424a, false), (0x4ab7f0, true)] {
                    let t = Theme::new(accent, 0.85, 0.3, 0.4, 0.2, light);
                    calendar_font_raster(&mut f, t, day, english, w, h);
                }
            }
        }
    }

    #[test]
    fn calendar_uses_current_ui_face_for_both_digit_and_weekday() {
        let t = Theme::new(0xee424a, 0.3, 0.9, 0.4, 1.0, false);
        let frame = |name| calendar_font_raster(&mut font::Fonts::with(name), t, 19, true, 93, 93);
        let first = frame("Geist");
        assert_eq!(first, frame("Hikari Nonexistent Calendar Test Font"));
        let row = 93 + 8;
        // второго шрифта может не быть в системе — тогда сравнивать не с чем
        if font::Fonts::for_widget("DejaVu Serif").is_none() {
            return;
        }
        let next = frame("DejaVu Serif");
        assert_ne!(&first[5*row..34*row], &next[5*row..34*row]); // день недели
        assert_ne!(&first[35*row..82*row], &next[35*row..82*row]); // цифры
    }

    #[test]
    fn unknown_clock_face_keeps_widget_identity_and_uses_neutral_digits() {
        let w: Widget = serde_json::from_str(
            r#"{"id":91,"kind":"wallclock","style":"unavailable_face","date":false,"auto":false}"#,
        ).unwrap();
        assert_eq!(clock_style_of(&w), "digits");
        assert_eq!(w.id, 91);
        assert_eq!(w.kind, "wallclock");
        assert!(!w.clock_date());
        assert!(!w.auto);
        assert!(crate::widget_layout::catalog(&w).default.w > 0);
    }

    #[test]
    fn new_clock_options_do_not_change_any_other_widget_setting() {
        let t = Theme::new(0x4ab79d, 0.3, 0.9, 0.4, 1.0, false);
        let mut w = Widget::new(4,"clock");
        set_opt(&mut w, "style", "expressive");
        let initially = expressive_inks(&t, &w);
        set_opt(&mut w, "expressive_hours", "#fc618d");
        let after_hours = expressive_inks(&t, &w);
        assert_eq!(after_hours, [C::hex(0xfc618d), initially[1]]);
        set_opt(&mut w, "expressive_minutes", "#93abfe");
        assert_eq!(expressive_inks(&t, &w), [C::hex(0xfc618d), C::hex(0x93abfe)]);
        set_opt(&mut w, "style", "matrix");
        set_opt(&mut w, "terminal_ink", "black");
        assert!(w.terminal_black);
        assert_eq!(w.expressive_hours_color, "#fc618d");
        assert_eq!(w.expressive_minutes_color, "#93abfe");
        assert_eq!(w.color, "accent");
        assert!(!w.clock_date());
    }

    #[test]
    fn old_widget_spots_move_to_visible_frame_once() {
        let mut s: crate::config::Settings = serde_json::from_str(
            r#"{"widgets":[
                {"id":1,"kind":"cal","x":100,"y":200,"w":240,"h":300},
                {"id":2,"kind":"clock"},
                {"id":3,"kind":"wallclock","x":50,"y":60}
            ]}"#,
        )
        .unwrap();
        s.sanitize();
        assert_eq!((s.widgets[0].y, s.widgets[0].h), (200 + RISE, 300 - RISE));
        assert_eq!((s.widgets[1].x, s.widgets[1].y), (-1, -1));
        assert_eq!(s.widgets[2].y, 60);
        // второй раз — без сдвига
        s.sanitize();
        assert_eq!(s.widgets[0].y, 200 + RISE);
    }
}
