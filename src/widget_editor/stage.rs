//! Экран нового редактора виджетов: размытые обои, уменьшенный стол справа, список виджетов слева.
//! Здесь только геометрия и рисунок; жесты и сохранение — в mod.rs.
use crate::app::State;
use crate::config::Widget;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::{px, PX};
use crate::motion::{self, key, Motion};
use crate::gfx::{Canvas, Img, C, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Field, Ui};
use crate::widget_layout::{Grid, Preset, Span};

/// ширина списка слева и его отступ от краёв экрана
const SIDE: i32 = 420;
const EDGE: i32 = 16;
/// высота карточки вида, шапки и низа списка
const CARD: i32 = 168;
/// высота карточки стиля: у всех одна
const LOOK: i32 = 196;
const HEAD: i32 = 60;
const FOOT: i32 = 76;
/// виджет, поднесённый к списку, уменьшается до такого размера
const PIC: (i32, i32) = (116, 88);
/// на сколько клеток вокруг виджета видна сетка
const REACH: f32 = 3.0;

/// Где на экране стоит уменьшенный стол
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub desk: R,
    pub side: R,
    pub k: f32,
}

impl Stage {
    pub fn new(w: i32, h: i32) -> Stage {
        let side = R::new(EDGE, EDGE, SIDE.min(w * 2 / 5), h - 2 * EDGE);
        let left = side.right() + 24;
        let room = (w - left - 24, h - 56);
        let k = (room.0 as f32 / w as f32).min(room.1 as f32 / h as f32);
        let l = |v: i32| (v as f32 * k).round() as i32;
        let desk = R::new(left + (room.0 - l(w)) / 2, (h - l(h)) / 2, l(w), l(h));
        Stage { desk, side, k }
    }

    /// указатель подошёл к списку: пора показывать корзину. Дальше на столе список как был
    pub fn near_bin(&self, x: f64) -> bool {
        x < f64::from(self.side.right() + self.desk.w * 13 / 100)
    }

    /// с настоящего стола на уменьшенный
    pub fn put(&self, r: R) -> R {
        let l = |v: i32| (v as f32 * self.k).round() as i32;
        let (x, y) = (l(r.x), l(r.y));
        R::new(self.desk.x + x, self.desk.y + y, l(r.right()) - x, l(r.bottom()) - y)
    }

    /// с экрана — в координаты настоящего стола
    pub fn back_to(&self, (x, y): (f64, f64)) -> (i32, i32) {
        let k = f64::from(self.k);
        (((x - f64::from(self.desk.x)) / k).round() as i32, ((y - f64::from(self.desk.y)) / k).round() as i32)
    }

    fn rad(&self, v: f32) -> f32 {
        v * self.k
    }
}

/// Обои, размытые в мелкой картинке: при растягивании переходы остаются мягкими
pub fn backdrop(wall: &Img, w: i32, h: i32) -> Img {
    let (sw, sh) = ((w / 12).max(8), (h / 12).max(8));
    let mut buf = vec![0u32; (sw * sh) as usize];
    Canvas::new(&mut buf, sw, sh).image_smooth(wall, R::new(0, 0, sw, sh), 1.0);
    for _ in 0..3 {
        buf = soften(&buf, sw as usize, sh as usize, 5);
        // второй проход идёт по повёрнутой картинке, то есть по столбцам
        buf = soften(&buf, sh as usize, sw as usize, 5);
    }
    Img { w: sw, h: sh, px: buf }
}

/// среднее по строке; на выходе картинка повёрнута: строки стали столбцами
fn soften(src: &[u32], w: usize, h: usize, rad: usize) -> Vec<u32> {
    let mut out = vec![0u32; src.len()];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let mut sum = [0u32; 4];
            for i in 0..=2 * rad {
                let p = row[(x + i).saturating_sub(rad).min(w - 1)];
                for (s, sh) in sum.iter_mut().zip([24, 16, 8, 0]) {
                    *s += p >> sh & 255;
                }
            }
            let n = 2 * rad as u32 + 1;
            out[x * h + y] = sum.iter().zip([24, 16, 8, 0]).fold(0, |a, (s, sh)| a | (s / n) << sh);
        }
    }
    out
}

/// Рисунок виджета в его настоящую величину, без зон нажатия
pub fn picture(ui: &mut Ui, st: &State, w: &Widget, size: (i32, i32)) -> Img {
    let (pw, ph) = (size.0 + 4, size.1 + 4);
    let mut buf = vec![0u32; (pw * ph) as usize];
    let mut own = Ui {
        cv: Canvas::new(&mut buf, pw, ph),
        f: ui.f,
        ic: ui.ic,
        t: ui.t,
        zones: vec![],
        ptr: None,
        down: false,
        anim: false,
        blink: false,
        tr: ui.tr,
    };
    crate::widgets::draw_alone(&mut own, st, w, pw, ph);
    drop(own);
    Img { w: pw, h: ph, px: buf }
}

/// Картинка без пустых краёв: по середине встаёт то, что видно, а не невидимая рамка
pub fn trim(img: Img) -> Img {
    let (mut x0, mut y0, mut x1, mut y1) = (img.w, img.h, 0, 0);
    for (i, p) in img.px.iter().enumerate() {
        // бледная тень краем не считается
        if p >> 24 > 60 {
            let (x, y) = (i as i32 % img.w, i as i32 / img.w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x0 >= x1 || (x0, y0, x1, y1) == (0, 0, img.w, img.h) {
        return img;
    }
    let row = |y: i32| ((y * img.w + x0) as usize)..((y * img.w + x1) as usize);
    Img { w: x1 - x0, h: y1 - y0, px: (y0..y1).flat_map(|y| img.px[row(y)].iter().copied()).collect() }
}

/// место под картинку стиля
pub fn look_box(s: &Stage) -> (i32, i32) {
    (s.side.w - 2 * EDGE - 48, LOOK - 76)
}

/// целиком и по середине места
fn fit(ui: &mut Ui, img: &Img, r: R, grow: f32) {
    let k = (r.w as f32 / img.w as f32).min(r.h as f32 / img.h as f32).min(1.0) * grow;
    let (w, h) = (img.w as f32 * k, img.h as f32 * k);
    ui.cv.image_quick(img, r.x as f32 + (r.w as f32 - w) / 2.0, r.y as f32 + (r.h as f32 - h) / 2.0, w, h, 1.0);
}

/// Виды в списке: название, значок и какие виджеты внутри
pub const GROUPS: &[(&str, &str, &[&str])] = &[
    ("папка", "folder", &[crate::widget_folder::KIND]),
    ("часы", "clock", &["clock", "tileclock"]),
    ("графики", "chart", &["graph", "net"]),
    ("музыка", "music", &["media"]),
    ("визуализатор", "speaker", &[crate::widget_viz::KIND]),
    ("календарь", "cal", &["cal"]),
    ("погода", "cloudsun", &[crate::weather_ui::KIND]),
    ("заметки", "pen", &["notes"]),
    ("фото", "image", &["photo"]),
    ("экранное время", "screen", &[crate::screen_time_ui::KIND]),
    ("заряд Bluetooth", "bt", &["btbattery"]),
];

/// сторона виджета в карточке: он крупнее окошка и уходит за его край
const BIG: i32 = 192;
/// сторона циферблата: правый и нижний край с рисками уходят за окошко, цифры по высоте видны
const DIAL: i32 = 184;

/// Готовая картинка для карточки, если содержимое рисует сам виджет
pub fn thumb(ui: &mut Ui, st: &State, kind: &str) -> Option<Img> {
    let mut w = Widget::new(0, kind);
    (w.frame, w.label, w.seconds, w.date, w.contrast) = (false, false, false, Some(false), Some(false));
    let size = match kind {
        crate::widget_folder::KIND => return Some(crate::widget_folder::thumb(ui, st)),
        "clock" => {
            w.style = "dial".into();
            (DIAL - 4, DIAL - 4)
        }
        "cal" => (BIG, BIG),
        _ => return None,
    };
    let img = picture(ui, st, &w, size);
    Some(img)
}

fn quick(ui: &mut Ui, img: &Img, r: R) {
    ui.cv.image_quick(img, r.x as f32, r.y as f32, r.w as f32, r.h as f32, 1.0);
}

/// содержимое крупного виджета; b — весь виджет, видна только его часть
fn big(ui: &mut Ui, card: &Card, b: R) {
    let t = ui.t;
    let dark = t.bg.alpha(1.0);
    let lit = t.surface_hi.alpha(1.0);
    let round = card.kind == "folder";
    blob(ui, b, if round { b.w / 2 } else { 26 }, dark);
    let at = |x: i32, y: i32, w: i32, h: i32| R::new(b.x + x, b.y + y, w, h);
    match (card.kind, card.img) {
        // левый верхний кусок циферблата
        ("clock", Some(img)) => quick(ui, img, at(0, 0, DIAL, DIAL)),
        ("cal", Some(img)) => quick(ui, img, at(0, -6, BIG * 4 / 5, BIG * 4 / 5)),
        ("folder", Some(img)) => quick(ui, img, at(40, 32, 112, 112)),
        ("plugin", Some(img)) => {
            let k = (150.0 / img.w as f32).max(110.0 / img.h as f32).min(1.0);
            ui.cv.image_quick(img, (b.x + 14) as f32, (b.y + 14) as f32, img.w as f32 * k, img.h as f32 * k, 1.0);
        }
        (_, Some(img)) => ui.cv.image_quick(img, b.x as f32, b.y as f32, img.w as f32, img.h as f32, 1.0),
        ("media", _) => {
            blob(ui, at(18, 18, 74, 74), 16, lit);
            icon_mid(ui, at(18, 18, 74, 74), "music", 38, t.text_hi);
            blob(ui, at(106, 34, 90, 12), 6, t.text_hi);
            blob(ui, at(106, 58, 60, 10), 5, t.text_faint);
            blob(ui, at(18, 106, 200, 6), 3, t.text_faint);
            blob(ui, at(18, 106, 64, 6), 3, t.text_hi);
        }
        // образец, а не свежие данные: сразу после запуска график пуст
        ("graph", _) => {
            for (i, h) in [26, 40, 34, 58, 80, 66, 92, 74, 88, 60].into_iter().enumerate() {
                blob(ui, at(18 + i as i32 * 13, 122 - h, 9, h), 4, if i == 6 { t.text_hi } else { t.text_faint });
            }
        }
        (crate::widget_viz::KIND, _) => {
            for (i, h) in [8, 14, 30, 58, 82, 92, 78, 50, 26, 20, 44, 80, 96].into_iter().enumerate() {
                blob(ui, at(16 + i as i32 * 12, 58 - h / 2, 9, h), 4, t.text_hi);
            }
        }
        ("notes", _) => {
            for (i, w) in [150, 90, 170, 120].into_iter().enumerate() {
                let y = 22 + i as i32 * 30;
                blob(ui, at(20, y, 16, 16), 8, if i == 0 { t.text_hi } else { lit });
                blob(ui, at(48, y + 3, w, 10), 5, if i == 0 { t.text_faint } else { t.text });
            }
        }
        // солнце над холмами
        ("photo", _) => {
            blob(ui, at(26, 22, 34, 34), 17, t.text_hi);
            blob(ui, at(58, 48, 170, 170), 85, t.text_faint);
            blob(ui, at(-34, 74, 150, 150), 75, lit);
        }
        // виджет плагина — как есть, целиком: что в нём, заранее не известно
        ("lost", _) => icon_mid(ui, at(0, 0, 134, 114), card.icon, 44, t.text_hi),
        // часы по дням, сегодняшний светлый
        (crate::screen_time_ui::KIND, _) => {
            for (i, h) in [54, 96, 72, 118, 84].into_iter().enumerate() {
                blob(ui, at(20 + i as i32 * 32, 140 - h, 22, h + 20), 11, if i == 1 { t.text_hi } else { lit });
            }
        }
        // круги устройств, как в самом виджете: следующие видны краешком
        ("btbattery", _) => {
            for (x, y, icon) in [(14, 14, "dev_headphones"), (106, 14, "dev_mouse"), (14, 106, "dev_kbd")] {
                blob(ui, at(x, y, 82, 82), 41, lit);
                icon_mid(ui, at(x, y, 82, 82), icon, 40, t.text_hi);
            }
        }
        _ => icon_mid(ui, at(6, 6, BIG, BIG), card.icon, 124, t.text_hi),
    }
}

/// размытые обои под дымкой
pub fn back(ui: &mut Ui, blurred: &Img, w: i32, h: i32) {
    ui.cv.image_smooth(blurred, R::new(0, 0, w, h), 1.0);
    let veil = ui.t.bg.alpha(0.42);
    ui.cv.fill(R::new(0, 0, w, h), veil);
}

/// уменьшенный стол без виджетов: тень и обои; край — rim
pub fn board(ui: &mut Ui, s: &Stage, wall: Option<&Img>) {
    let t = ui.t;
    let d = s.desk;
    for grow in (1..=18).step_by(2) {
        let a = 0.022;
        let r = R::new(d.x - grow, d.y - grow + 4, d.w + 2 * grow, d.h + 2 * grow);
        ui.cv.smooth_rect(r, 32.0 + grow as f32, C(0xff000000).alpha(a), CLEAR, 0.0);
    }
    crate::barpop::picture(ui, d, 32, |ui| match wall {
        Some(img) => ui.cv.image_smooth(img, d, 1.0),
        None => ui.cv.fill(d, t.bg.alpha(1.0)),
    });
}

/// Край стола в покое: sharp — 0 мягкий, как на ходу, 1 — чёткая линия в пиксель
pub fn rim(ui: &mut Ui, d: R, sharp: f32) {
    for (i, (soft, crisp)) in [(0.12, 0.28), (0.12, 0.0), (0.04, 0.0)].into_iter().enumerate() {
        let a = soft + (crisp - soft) * sharp;
        if a > 0.004 {
            ui.cv.smooth_rect(d.inset(i as i32), 32.0 - i as f32, CLEAR, C(0xffffffff).alpha(a), 1.0);
        }
    }
}

/// Край стола для пути. Линию в пиксель композитор при сжатии то ловит, то теряет, и она рябит:
/// здесь та же яркость разложена на три пикселя и на любом дробном месте почти одинакова
pub fn soft_rim(ui: &mut Ui, r: R, rad: f32, k: f32) {
    for (i, part) in [0.27, 0.46, 0.27].into_iter().enumerate() {
        ui.cv.smooth_rect(r.inset(i as i32), rad - i as f32, CLEAR, C(0xffffffff).alpha(0.28 / k * part), 1.0);
    }
}

/// ручки по серединам сторон: зона и капсула
fn grips(r: R) -> [(R, R); 4] {
    let (hx, hy) = ((r.w / 6).clamp(4, 16), (r.h / 6).clamp(4, 16));
    let (mx, my) = (r.x + r.w / 2, r.cy());
    let tall = |x: i32| (R::new(x - 9, my - hy - 4, 18, 2 * hy + 8), R::new(x - 3, my - hy, 6, 2 * hy));
    let wide = |y: i32| (R::new(mx - hx - 4, y - 9, 2 * hx + 8, 18), R::new(mx - hx, y - 3, 2 * hx, 6));
    [tall(r.x), wide(r.y), tall(r.right()), wide(r.bottom())]
}

/// рамка и ручки виджета под мышью; a — насколько проявились
pub fn handles(ui: &mut Ui, r: R, id: u32, a: f32) {
    let t = ui.t;
    let rad = (r.w.min(r.h) as f32 / 2.0).min(24.0);
    ui.cv.smooth_rect(R::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6), rad, CLEAR, C(0xffffffff).alpha(0.75 * a), 2.0);
    for (edge, (hit, cap)) in grips(r).into_iter().enumerate() {
        blob(ui, R::new(cap.x - 1, cap.y - 1, cap.w + 2, cap.h + 2), 4, t.bg.alpha(0.5 * a));
        blob(ui, cap, 3, C(0xffffffff).alpha(a));
        if a > 0.4 {
            ui.zone(hit, Act::WResize(id, edge as u8), Cur::Resize);
        }
    }
}

/// короткое слово внизу стола
pub fn notice(ui: &mut Ui, s: &Stage, text: &str, a: f32) {
    let t = ui.t;
    let w = ui.w(PX, text) + 36;
    let r = R::new(s.desk.x + (s.desk.w - w) / 2, s.desk.bottom() - 56 + ((1.0 - a) * 16.0) as i32, w, 36);
    blob(ui, r, 18, t.bg.alpha(0.92 * a));
    ui.text_center(PX, r, text, t.text_hi.fade(a));
}

/// шестерёнка в правом верхнем углу; a — насколько видна: на время переноса уходит
pub fn gear(ui: &mut Ui, r: R, act: Act, a: f32) {
    cog(ui, r, act, a, 1.0);
}

/// то же на столе в настоящую величину: k — во сколько раз он потом сожмётся
pub fn cog(ui: &mut Ui, r: R, act: Act, a: f32, k: f32) {
    if a <= 0.02 {
        return;
    }
    let t = ui.t;
    let l = |v: i32| (v as f32 / k).round() as i32;
    let full = l(if (r.w.min(r.h) as f32 * k) < 80.0 { 22 } else { 28 });
    let b = R::new(r.right() - full + l(6), r.y - l(6), full, full);
    let near = ui.hover(b);
    let d = (full as f32 * (0.5 + 0.5 * a)).round() as i32;
    let v = R::new(b.x + (full - d) / 2, b.y + (full - d) / 2, d, d);
    blob(ui, R::new(v.x - 1, v.y - 1, d + 2, d + 2), d / 2 + 1, t.dim.fade(a));
    blob(ui, v, d / 2, if near { t.dim } else { t.bg }.alpha(a));
    icon_mid(ui, v, "gear", d * 4 / 7, t.text_hi.fade(a));
    if a > 0.5 {
        ui.zone(b, act, Cur::Pointer);
    }
}

/// клетки вокруг виджета: чем дальше, тем бледнее
pub fn near_grid(ui: &mut Ui, s: &Stage, g: &Grid, at: R, glow: f32) {
    let ink = C(0xffffffff);
    let step = (g.cell + g.gap) as f32;
    for row in 0..g.rows {
        for col in 0..g.cols {
            let Some(c) = g.rect(col, row, Span::new(1, 1)) else { continue };
            let k = (1.0 - away(c, at) / step / REACH) * glow;
            if k > 0.0 {
                ui.cv.smooth_rect(s.put(c), s.rad(26.0), ink.alpha(0.05 * k), ink.alpha(0.42 * k), 1.0);
            }
        }
    }
}

/// Куда встанет виджет. lit — светлая заливка: при растягивании рамка лежит поверх самого виджета
pub fn landing(ui: &mut Ui, s: &Stage, [x, y, w, h]: [f32; 4], a: f32, lit: f32) {
    let r = R::new(x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32);
    let ink = C(0xffffffff);
    let rad = s.rad(26.0).min(r.w.min(r.h) as f32 / 2.0);
    // тёмный кант держит рамку видимой и на светлом виджете
    ui.cv.smooth_rect(R::new(r.x - 1, r.y - 1, r.w + 2, r.h + 2), rad + 1.0, CLEAR, C(0xff000000).alpha(0.35 * a), 1.0);
    ui.cv.smooth_rect(r, rad, ink.alpha(lit * a), ink.alpha(0.95 * a), 2.0);
}

/// расстояние между рамками, 0 — касаются или пересекаются
fn away(a: R, b: R) -> f32 {
    let gap = |a0: i32, a1: i32, b0: i32, b1: i32| (b0 - a1).max(a0 - b1).max(0) as f32;
    gap(a.x, a.right(), b.x, b.right()).hypot(gap(a.y, a.bottom(), b.y, b.bottom()))
}

/// Виджет в рамке at, увеличенный в grow раз от середины. edge — поле под тень в самой картинке
pub fn paint(ui: &mut Ui, img: &Img, [x, y, w, h]: [f32; 4], edge: f32, grow: f32, a: f32) {
    let (kx, ky) = (w / (img.w as f32 - edge).max(1.0) * grow, h / (img.h as f32 - edge).max(1.0) * grow);
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    // разница меньше пикселя — от округления: рисовать один в один, чтобы текст в покое не мылился
    let near = |to: f32, own: i32| if (to - own as f32).abs() < 1.01 { own as f32 } else { to };
    let (iw, ih) = (near(img.w as f32 * kx, img.w), near(img.h as f32 * ky, img.h));
    ui.cv.image_quick(img, cx - w * grow / 2.0, cy - h * grow / 2.0, iw, ih, a);
}

/// подложка часов за объектом
pub fn behind(ui: &mut Ui, r: R, a: f32, k: f32) {
    let line = ui.t.text_hi.alpha(0.22 * a);
    ui.cv.smooth_rect(r, 14.0 / k, C(0xff000000).alpha(0.32 * a), line, 1.0 / k);
}

/// мягкая тень под поднятым
pub fn shade(ui: &mut Ui, [x, y, w, h]: [f32; 4], grow: f32, a: f32) {
    let (gw, gh) = (w * grow, h * grow);
    let (x, y) = (x + (w - gw) / 2.0, y + (h - gh) / 2.0);
    for d in [14, 9, 4] {
        let r = R::new(x as i32 - d, y as i32 - d + 8, gw as i32 + 2 * d, gh as i32 + 2 * d);
        ui.cv.smooth_rect(r, 24.0 + d as f32, C(0xff000000).alpha(0.07 * a), CLEAR, 0.0);
    }
}

/// во сколько раз сжать виджет над списком, чтобы он не закрыл корзину
pub fn tiny(w: f32, h: f32) -> f32 {
    (PIC.0 as f32 / w).min(PIC.1 as f32 / h).min(1.0)
}

/// середина корзины на списке
pub fn bin(s: &Stage) -> (f32, f32) {
    ((s.side.x + s.side.w / 2) as f32, (s.side.cy() - 18) as f32)
}

/// вид виджета в списке
pub struct Card<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub icon: &'static str,
    /// см. thumb; без картинки содержимое рисует big
    pub img: Option<&'a Img>,
    pub act: Act,
}

/// один стиль внутри вида: его и тащат на стол
pub struct Look<'a> {
    pub name: &'a str,
    pub size: &'a str,
    pub img: &'a Img,
    pub act: Act,
}

pub enum Page<'a> {
    /// plugins: None — таких виджетов нет, вкладки не видны; Some(true) — открыта вкладка плагинов
    Kinds { cards: &'a [Card<'a>], find: &'a Field, plugins: Option<bool> },
    Looks { name: &'a str, looks: &'a [Look<'a>] },
}

/// что сейчас показывает список и чем он занят
pub struct Pane<'a> {
    pub kinds: Page<'a>,
    pub looks: Page<'a>,
    /// 0 — виды, 1 — стили; между ними страницы проезжают друг мимо друга
    pub turn: f32,
    pub on_looks: bool,
    /// сколько секунд странице: карточки появляются по очереди
    pub secs: f32,
    pub scroll: [f32; 2],
    /// со стола держат виджет: насколько список стал корзиной и насколько виджет над ней
    pub bin: f32,
    pub over: f32,
    pub preset: Preset,
}

/// видимая часть списка; tabs — есть ли вкладки «виджеты» и «плагины»
pub fn room(s: &Stage, tabs: bool) -> R {
    let b = s.side;
    let top = b.y + HEAD + 56 + if tabs { 56 } else { 0 };
    R::new(b.x + EDGE, top, b.w - 2 * EDGE, b.bottom() - FOOT - top)
}

/// Список слева. Возвращает полную высоту обеих страниц — для прокрутки
pub fn side(ui: &mut Ui, st: &State, s: &Stage, p: &Pane) -> [i32; 2] {
    let t = ui.t;
    let b = s.side;
    blob(ui, b, 38, t.bg.alpha(0.94));
    ui.zone(b, Act::Block, Cur::Default);
    let mut full = [0; 2];
    let was = ui.cv.opacity;
    if p.bin < 0.99 {
        ui.cv.opacity = was * (1.0 - p.bin);
        foot(ui, st, b, p.preset);
        for (i, page) in [&p.kinds, &p.looks].into_iter().enumerate() {
            let here = if i == 0 { 1.0 - p.turn } else { p.turn };
            let active = (i == 1) == p.on_looks;
            // прежняя страница гаснет раньше, чем проявится новая: вместе они превращаются в кашу
            let seen = if active { (here - 0.3) / 0.7 } else { (here - 0.55) / 0.45 }.clamp(0.0, 1.0);
            if seen <= 0.01 {
                continue;
            }
            let zones = ui.zones.len();
            let ox = ui.cv.ox;
            ui.cv.push_clip(R::new(b.x + 2, b.y, b.w - 4, b.h));
            ui.cv.ox += ((1.0 - here) * if i == 0 { -72.0 } else { 72.0 }).round() as i32;
            ui.cv.opacity = was * (1.0 - p.bin) * seen;
            full[i] = content(ui, st, s, page, p.scroll[i].round() as i32, if active { p.secs } else { 9.0 });
            ui.cv.ox = ox;
            ui.cv.pop_clip();
            // нажимают ту страницу, к которой едем
            if !active {
                ui.zones.truncate(zones);
            }
        }
    }
    ui.cv.opacity = was;
    if p.bin > 0.01 {
        ui.cv.opacity = was * p.bin;
        let ink = t.text_dim.lerp(t.alert, p.over);
        if p.over > 0.01 {
            ui.cv.smooth_rect(b, 38.0, t.alert.alpha(0.16 * p.over), t.alert.alpha(p.over), 2.0);
        }
        let size = 32 + (10.0 * p.over).round() as i32;
        let (cx, cy) = bin(s);
        icon_mid(ui, R::new(cx as i32 - 30, cy as i32 - 30, 60, 60), "trash", size, ink);
        ui.text_center(px(17), R::new(b.x, b.cy() + 14, b.w, 26), "удалить", ink);
        ui.cv.opacity = was;
    }
    full
}

fn content(ui: &mut Ui, st: &State, s: &Stage, page: &Page, scroll: i32, secs: f32) -> i32 {
    let t = ui.t;
    let b = s.side;
    let x = b.x + EDGE;
    let w = b.w - 2 * EDGE;
    let head = R::new(b.x, b.y + 10, b.w, HEAD - 14);
    let mut top = b.y + HEAD;
    let title = match page {
        Page::Looks { name, .. } => name,
        _ => "виджеты",
    };
    ui.text_center(px(19), head, title, t.text_hi);
    match page {
        Page::Kinds { find, plugins, .. } => {
            let on = st.field_focus == Some("edit_search");
            search(ui, R::new(x, top, w, 44), find, on);
            top += 44 + 12;
            if let Some(now) = plugins {
                let all = R::new(x, top, w, 44);
                blob(ui, all, 22, t.surface);
                let half = (w - 8) / 2;
                let cells: Vec<_> = (0..2)
                    .map(|i| (R::new(x + 4 + i * half, top + 4, half, 36), Act::EditPlugins(i == 1)))
                    .collect();
                crate::glide::track(ui, st, "edit-tab", &cells, Some(*now as usize), t.text, &|ui, i, r, c| {
                    ui.text_center(PX, r, ["виджеты", "плагины"][i], c);
                });
                top += 44 + 12;
            }
        }
        Page::Looks { .. } => {
            let r = R::new(b.x + 14, b.y + 14, 40, 40);
            let c = if ui.hover(r) { t.dim } else { t.surface_hi.alpha(1.0) };
            blob(ui, r, 20, c);
            icon_mid(ui, r, "left", 20, t.text_hi);
            ui.zone(r, Act::EditGroup(None), Cur::Pointer);
        }
    }
    let room = R::new(x, top, w, b.bottom() - FOOT - top);
    let m = &st.scene.motion;
    ui.cv.push_clip(room);
    let full = match page {
        Page::Kinds { cards, .. } => kinds(ui, st, m, cards, room, scroll, secs),
        Page::Looks { looks, .. } => looks_list(ui, st, m, looks, room, scroll, secs),
    };
    ui.cv.pop_clip();
    // под низом список тает, а не обрывается
    if full - scroll > room.h {
        for i in 0..28 {
            ui.cv.fill(R::new(b.x, room.bottom() - 28 + i, b.w, 1), t.bg.alpha(0.94 * i as f32 / 28.0));
        }
    }
    full
}

/// карточка появляется снизу вверх, каждая следующая чуть позже; вернуть прежнюю прозрачность
fn arrive(ui: &mut Ui, r: R, secs: f32, i: usize) -> (R, f32) {
    let a = motion::turn(secs, i);
    let was = ui.cv.opacity;
    ui.cv.opacity *= a;
    ui.anim |= a < 1.0;
    (R::new(r.x, r.y + ((1.0 - a) * 26.0).round() as i32, r.w, r.h), was)
}

/// части списка, которые отзываются на мышь
const CARDS: u32 = 20;
const LOOKS: u32 = 21;

/// поиск: капсула со значком; пустой — подсказка посередине
fn search(ui: &mut Ui, r: R, f: &Field, on: bool) {
    let t = ui.t;
    blob(ui, r, 22, t.surface_hi.alpha(1.0));
    ui.cv.icon_px("search", r.x + 14, r.cy() - 11, 22, t.text_hi);
    let b = R::new(r.x + 46, r.y, r.w - 92, r.h);
    if f.text.is_empty() && !on {
        ui.text_center(PX, b, "поиск виджетов", t.text_dim);
    } else {
        let before: String = f.text.chars().take(f.cur).collect();
        let bw = ui.f.width(PX, &before);
        let shift = (bw - (b.w - 10)).max(0);
        let line = ui.f.line(PX);
        ui.cv.push_clip(b);
        ui.cv.text(ui.f, PX, b.x - shift, r.cy() - line / 2, &f.text, t.text_hi);
        if on && ui.blink {
            ui.cv.fill(R::new(b.x - shift + bw + 1, r.cy() - line / 2, 2, line), t.text_hi);
        }
        ui.cv.pop_clip();
    }
    ui.zone(r, Act::SField("edit_search"), Cur::Text);
}

/// низ списка: плотность сетки и галочка
fn foot(ui: &mut Ui, st: &State, b: R, preset: Preset) {
    let t = ui.t;
    let ok = R::new(b.right() - EDGE - 44, b.bottom() - EDGE - 44, 44, 44);
    let c = if ui.hover(ok) { t.text } else { t.red };
    blob(ui, ok, 22, c);
    icon_mid(ui, ok, "check", 24, t.on_accent);
    ui.zone(ok, Act::EditDone, Cur::Pointer);
    let all = [(Preset::Large, "8×4"), (Preset::Medium, "10×5"), (Preset::Dense, "12×6")];
    let tr = R::new(b.x + EDGE, ok.y, ok.x - 12 - b.x - EDGE, 44);
    blob(ui, tr, 22, t.surface);
    let one = (tr.w - 8) / 3;
    let cells: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(i, p)| (R::new(tr.x + 4 + i as i32 * one, tr.y + 4, one, 36), Act::WidgetGridPreset(p.0)))
        .collect();
    let now = all.iter().position(|p| p.0 == preset);
    crate::glide::track(ui, st, "edit-grid", &cells, now, t.text, &|ui, i, r, c| {
        ui.text_center(PX, r, all[i].1, c);
    });
}

/// карточки в два столбца: значок в углу, сам виджет выглядывает справа снизу
fn kinds(ui: &mut Ui, st: &State, m: &Motion, cards: &[Card], room: R, scroll: i32, secs: f32) -> i32 {
    let t = ui.t;
    let w = (room.w - 12) / 2;
    let step = CARD + 42;
    if cards.is_empty() {
        ui.text_center(PX, R::new(room.x, room.y + 20, room.w, 30), "ничего не нашлось", t.text_dim);
    }
    for (i, card) in cards.iter().enumerate() {
        let i = i as i32;
        let r = R::new(room.x + i % 2 * (w + 12), room.y + i / 2 * step - scroll, w, CARD);
        let seen = R::new(r.x, r.y, r.w, step - 8).inter(&room);
        if seen.empty() {
            continue;
        }
        let on = ui.hover(seen);
        let near = m.one(ui, st, key(CARDS, i as u32), 0.0, if on { 1.0 } else { 0.0 }, motion::QUICK);
        let (r, was) = arrive(ui, r, secs, i as usize);
        blob(ui, r, 26, t.surface_hi.alpha(1.0).lerp(t.dim.alpha(1.0), near));
        ui.cv.icon_px(card.icon, r.x + 16, r.y + 16, 22, t.text_hi);
        // окошко у всех одно, прижато к правому нижнему углу; что не влезло, уходит за край
        // под мышью окошко выдвигается вверх и влево целиком: содержимое в нём стоит, угол остаётся круглым
        let peek = (near * 6.0).round() as i32;
        let win = R::new(r.x + 50 - peek, r.y + 50 - peek, r.w - 54 + peek, r.h - 54 + peek);
        let under = ui.cv.snap(win);
        ui.cv.push_clip(win);
        big(ui, card, R::new(win.x, win.y, BIG, BIG));
        ui.cv.pop_clip();
        // срезать только угол карточки: остальные углы рамки лежат в стороне от окошка
        ui.cv.unsnap_corners(&under, R::new(win.x - 40, win.y - 40, win.w + 40, win.h + 40), 22);
        ui.text_center(PX, R::new(r.x, r.bottom() + 6, r.w, 24), card.name, t.text);
        ui.cv.opacity = was;
        let cur = if card.kind == "plugin" { Cur::Grab } else { Cur::Pointer };
        ui.zone(seen, card.act.clone(), cur);
    }
    (cards.len() as i32 + 1) / 2 * step
}

/// стили одного вида столбцом: сам виджет, под ним название и размер
fn looks_list(ui: &mut Ui, st: &State, m: &Motion, looks: &[Look], room: R, scroll: i32, secs: f32) -> i32 {
    let t = ui.t;
    let mut y = room.y - scroll;
    for (i, l) in looks.iter().enumerate() {
        let r = R::new(room.x, y, room.w, LOOK);
        y += r.h + 12;
        let seen = r.inter(&room);
        if seen.empty() {
            continue;
        }
        let on = ui.hover(seen);
        let near = m.one(ui, st, key(LOOKS, i as u32), 0.0, if on { 1.0 } else { 0.0 }, motion::QUICK);
        let (r, was) = arrive(ui, r, secs, i);
        blob(ui, r, 26, t.surface_hi.alpha(1.0).lerp(t.dim.alpha(1.0), near));
        fit(ui, l.img, R::new(r.x + 24, r.y + 20, r.w - 48, LOOK - 20 - 56), 1.0 + 0.05 * near);
        let low = R::new(r.x + 18, r.bottom() - 36, r.w - 36, 24);
        ui.text_in(PX, low, l.name, t.text);
        ui.text_right(px(14), low, l.size, t.text_dim);
        ui.cv.opacity = was;
        ui.zone(seen, l.act.clone(), Cur::Grab);
    }
    y + scroll - room.y - 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_keeps_the_screen_shape_and_leaves_room_for_the_list() {
        for (w, h) in [(1920, 1080), (1280, 720), (2560, 1440), (1080, 1920)] {
            let s = Stage::new(w, h);
            assert!(s.desk.x > s.side.right() && s.desk.right() < w && s.desk.y > 0);
            assert_eq!(s.put(R::new(0, 0, w, h)), s.desk);
            let (x, y) = s.back_to((s.desk.x as f64, s.desk.bottom() as f64));
            assert!(x == 0 && (y - h).abs() <= 1);
        }
    }

    #[test]
    fn grid_distance_is_zero_inside_and_grows_outside() {
        let r = R::new(100, 100, 50, 50);
        assert_eq!(away(R::new(120, 120, 10, 10), r), 0.0);
        assert_eq!(away(R::new(180, 100, 10, 10), r), 30.0);
    }

    #[test]
    fn grips_leave_the_middle_for_dragging() {
        let r = R::new(100, 100, 60, 60);
        for (hit, _) in grips(r) {
            assert!(!hit.contains(130.0, 130.0));
        }
    }
}
