//! Экран нового редактора виджетов: размытые обои, уменьшенный стол справа, список виджетов слева.
//! Здесь только геометрия и рисунок; жесты и сохранение — в mod.rs.
use crate::app::State;
use crate::config::Widget;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::{px, PX};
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

/// целиком и по середине места
fn fit(ui: &mut Ui, img: &Img, r: R) {
    let k = (r.w as f32 / img.w as f32).min(r.h as f32 / img.h as f32).min(1.0);
    let (w, h) = (img.w as f32 * k, img.h as f32 * k);
    ui.cv.image_smooth_at(img, r.x as f32 + (r.w as f32 - w) / 2.0, r.y as f32 + (r.h as f32 - h) / 2.0, w, h, 1.0);
}

/// Виды в списке: название, значок и какие виджеты внутри
pub const GROUPS: &[(&str, &str, &[&str])] = &[
    ("папка", "folder", &[crate::widget_folder::KIND]),
    ("часы", "clock", &["clock", "tileclock"]),
    ("графики", "chart", &["graph", "net"]),
    ("музыка", "music", &["media"]),
    ("визуализатор", "speaker", &[crate::widget_viz::KIND]),
    ("календарь", "cal", &["cal"]),
    ("заметки", "pen", &["notes"]),
    ("фото", "image", &["photo"]),
    ("экранное время", "screen", &[crate::screen_time_ui::KIND]),
    ("заряд Bluetooth", "bt", &["btbattery"]),
];

/// сторона виджета в карточке: он крупнее окошка и уходит за его край
const BIG: i32 = 192;

/// Готовая картинка для карточки, если содержимое рисует сам виджет
pub fn thumb(ui: &mut Ui, st: &State, kind: &str) -> Option<Img> {
    let mut w = Widget::new(0, kind);
    (w.frame, w.label, w.seconds, w.date, w.contrast) = (false, false, false, Some(false), Some(false));
    let size = match kind {
        crate::widget_folder::KIND => return Some(crate::widget_folder::thumb(ui, st)),
        "clock" => {
            w.style = "standby".into();
            (420, 150)
        }
        "cal" => (BIG, BIG),
        _ => return None,
    };
    let img = picture(ui, st, &w, size);
    Some(if kind == "clock" { trim(img) } else { img })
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
        // цифры во весь виджет, вторая половина за краем
        ("clock", Some(img)) => {
            let h = 92.0;
            ui.cv.image_smooth_at(img, (b.x + 22) as f32, (b.y + 40) as f32, img.w as f32 * h / img.h as f32, h, 1.0);
        }
        ("cal", Some(img)) => ui.cv.image_smooth(img, at(0, -6, BIG * 4 / 5, BIG * 4 / 5), 1.0),
        ("folder", Some(img)) => ui.cv.image_smooth(img, at(40, 32, 112, 112), 1.0),
        ("plugin", Some(img)) => {
            let k = (150.0 / img.w as f32).max(110.0 / img.h as f32).min(1.0);
            ui.cv.image_smooth_at(img, (b.x + 14) as f32, (b.y + 14) as f32, img.w as f32 * k, img.h as f32 * k, 1.0);
        }
        (_, Some(img)) => ui.cv.image_smooth_at(img, b.x as f32, b.y as f32, img.w as f32, img.h as f32, 1.0),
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

/// виджет, который ведут мышью: рамка на столе и место, куда он встанет
pub struct Held {
    pub at: R,
    pub target: Option<R>,
}

/// размытые обои под дымкой
pub fn back(ui: &mut Ui, blurred: &Img, w: i32, h: i32) {
    ui.cv.image_smooth(blurred, R::new(0, 0, w, h), 1.0);
    let veil = ui.t.bg.alpha(0.42);
    ui.cv.fill(R::new(0, 0, w, h), veil);
}

/// уменьшенный стол без виджетов: тень, обои, край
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
    ui.cv.smooth_rect(d, 32.0, CLEAR, C(0xffffffff).alpha(0.28), 1.5);
}

/// ручки по серединам сторон: зона и капсула
fn grips(r: R) -> [(R, R); 4] {
    let (hx, hy) = ((r.w / 6).clamp(4, 16), (r.h / 6).clamp(4, 16));
    let (mx, my) = (r.x + r.w / 2, r.cy());
    let tall = |x: i32| (R::new(x - 9, my - hy - 4, 18, 2 * hy + 8), R::new(x - 3, my - hy, 6, 2 * hy));
    let wide = |y: i32| (R::new(mx - hx - 4, y - 9, 2 * hx + 8, 18), R::new(mx - hx, y - 3, 2 * hx, 6));
    [tall(r.x), wide(r.y), tall(r.right()), wide(r.bottom())]
}

/// рамка и ручки виджета под мышью
pub fn handles(ui: &mut Ui, r: R, id: u32) {
    let t = ui.t;
    let rad = (r.w.min(r.h) as f32 / 2.0).min(24.0);
    ui.cv.smooth_rect(R::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6), rad, CLEAR, C(0xffffffff).alpha(0.75), 2.0);
    for (edge, (hit, cap)) in grips(r).into_iter().enumerate() {
        blob(ui, R::new(cap.x - 1, cap.y - 1, cap.w + 2, cap.h + 2), 4, t.bg.alpha(0.5));
        blob(ui, cap, 3, C(0xffffffff));
        ui.zone(hit, Act::WResize(id, edge as u8), Cur::Resize);
    }
}

/// короткое слово внизу стола
pub fn notice(ui: &mut Ui, s: &Stage, text: &str) {
    let t = ui.t;
    let w = ui.w(PX, text) + 36;
    let r = R::new(s.desk.x + (s.desk.w - w) / 2, s.desk.bottom() - 56, w, 36);
    blob(ui, r, 18, t.bg.alpha(0.92));
    ui.text_center(PX, r, text, t.text_hi);
}

/// шестерёнка в правом верхнем углу
pub fn gear(ui: &mut Ui, r: R, act: Act) {
    let t = ui.t;
    let d = if r.w.min(r.h) < 80 { 22 } else { 28 };
    let b = R::new(r.right() - d + 6, r.y - 6, d, d);
    let c = if ui.hover(b) { t.dim } else { t.bg };
    blob(ui, R::new(b.x - 1, b.y - 1, d + 2, d + 2), d / 2 + 1, t.dim);
    blob(ui, b, d / 2, c.alpha(1.0));
    icon_mid(ui, b, "gear", d * 4 / 7, t.text_hi);
    ui.zone(b, act, Cur::Pointer);
}

/// клетки вокруг виджета: чем дальше, тем бледнее; место посадки — рамкой
pub fn near_grid(ui: &mut Ui, s: &Stage, g: &Grid, h: &Held, glow: f32) {
    let ink = C(0xffffffff);
    let step = (g.cell + g.gap) as f32;
    for row in 0..g.rows {
        for col in 0..g.cols {
            let Some(c) = g.rect(col, row, Span::new(1, 1)) else { continue };
            let k = (1.0 - away(c, h.at) / step / REACH) * glow;
            if k > 0.0 {
                ui.cv.smooth_rect(s.put(c), s.rad(26.0), ink.alpha(0.05 * k), ink.alpha(0.42 * k), 1.5);
            }
        }
    }
    if let Some(r) = h.target {
        let rad = s.rad(26.0).min(s.put(r).w as f32 / 2.0);
        ui.cv.smooth_rect(s.put(r), rad, ink.alpha(0.20 * glow), ink.alpha(0.95 * glow), 2.5);
    }
}

/// расстояние между рамками, 0 — касаются или пересекаются
fn away(a: R, b: R) -> f32 {
    let gap = |a0: i32, a1: i32, b0: i32, b1: i32| (b0 - a1).max(a0 - b1).max(0) as f32;
    gap(a.x, a.right(), b.x, b.right()).hypot(gap(a.y, a.bottom(), b.y, b.bottom()))
}

/// поднятый виджет — поверх всего, чуть крупнее; над списком — маленький, чтобы не закрыть корзину
pub fn lifted(ui: &mut Ui, r: R, img: &Img, over: bool) {
    let (iw, ih) = (img.w as f32, img.h as f32);
    let k = if over { (PIC.0 as f32 / iw).min(PIC.1 as f32 / ih).min(1.0) } else { 1.04 };
    let (w, h) = (iw * k, ih * k);
    let (x, y) = (r.x as f32 + (r.w as f32 - w) / 2.0, r.y as f32 + (r.h as f32 - h) / 2.0);
    ui.cv.image_smooth_at(img, x, y, w, h, if over { 0.9 } else { 0.96 });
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
    /// со стола держат виджет: отпустить над списком — удалить; true — уже над ним
    Drop(bool),
}

/// видимая часть списка; tabs — есть ли вкладки «виджеты» и «плагины»
pub fn room(s: &Stage, tabs: bool) -> R {
    let b = s.side;
    let top = b.y + HEAD + 56 + if tabs { 56 } else { 0 };
    R::new(b.x + EDGE, top, b.w - 2 * EDGE, b.bottom() - FOOT - top)
}

/// Список слева. Возвращает полную высоту содержимого — для прокрутки
pub fn side(ui: &mut Ui, st: &State, s: &Stage, page: &Page, scroll: i32, preset: Preset) -> i32 {
    let t = ui.t;
    let b = s.side;
    blob(ui, b, 38, t.bg.alpha(0.94));
    ui.zone(b, Act::Block, Cur::Default);
    if let Page::Drop(over) = page {
        let ink = if *over { t.alert } else { t.text_dim };
        if *over {
            ui.cv.smooth_rect(b, 38.0, t.alert.alpha(0.16), t.alert, 2.0);
        }
        icon_mid(ui, R::new(b.x, b.cy() - 40, b.w, 44), "trash", 32, ink);
        ui.text_center(px(17), R::new(b.x, b.cy() + 10, b.w, 26), "удалить", ink);
        return 0;
    }
    foot(ui, st, b, preset);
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
        _ => {
            let r = R::new(b.x + 14, b.y + 14, 40, 40);
            let c = if ui.hover(r) { t.dim } else { t.surface_hi.alpha(1.0) };
            blob(ui, r, 20, c);
            icon_mid(ui, r, "left", 20, t.text_hi);
            ui.zone(r, Act::EditGroup(None), Cur::Pointer);
        }
    }
    let room = R::new(x, top, w, b.bottom() - FOOT - top);
    ui.cv.push_clip(room);
    let full = match page {
        Page::Kinds { cards, .. } => kinds(ui, cards, room, scroll),
        Page::Looks { looks, .. } => looks_list(ui, looks, room, scroll),
        Page::Drop(_) => 0,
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
fn kinds(ui: &mut Ui, cards: &[Card], room: R, scroll: i32) -> i32 {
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
        let plate = if ui.hover(seen) { t.dim } else { t.surface_hi };
        blob(ui, r, 26, plate.alpha(1.0));
        ui.cv.icon_px(card.icon, r.x + 16, r.y + 16, 22, t.text_hi);
        // окошко у всех одно, прижато к правому нижнему углу; что не влезло, уходит за край
        let win = R::new(r.x + 50, r.y + 50, r.w - 54, r.h - 54);
        let under = ui.cv.snap(win);
        ui.cv.push_clip(win);
        big(ui, card, R::new(win.x, win.y, BIG, BIG));
        ui.cv.pop_clip();
        // срезать только угол карточки: остальные углы рамки лежат в стороне от окошка
        ui.cv.unsnap_corners(&under, R::new(win.x - 40, win.y - 40, win.w + 40, win.h + 40), 22);
        ui.text_center(PX, R::new(r.x, r.bottom() + 6, r.w, 24), card.name, t.text);
        let cur = if card.kind == "plugin" { Cur::Grab } else { Cur::Pointer };
        ui.zone(seen, card.act.clone(), cur);
    }
    (cards.len() as i32 + 1) / 2 * step
}

/// стили одного вида столбцом: сам виджет, под ним название и размер
fn looks_list(ui: &mut Ui, looks: &[Look], room: R, scroll: i32) -> i32 {
    let t = ui.t;
    let mut y = room.y - scroll;
    for l in looks {
        let r = R::new(room.x, y, room.w, LOOK);
        y += r.h + 12;
        let seen = r.inter(&room);
        if seen.empty() {
            continue;
        }
        let plate = if ui.hover(seen) { t.dim } else { t.surface_hi };
        blob(ui, r, 26, plate.alpha(1.0));
        fit(ui, l.img, R::new(r.x + 24, r.y + 20, r.w - 48, LOOK - 20 - 56));
        let low = R::new(r.x + 18, r.bottom() - 36, r.w - 36, 24);
        ui.text_in(PX, low, l.name, t.text);
        ui.text_right(px(14), low, l.size, t.text_dim);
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
