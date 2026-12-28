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
    ("папка", "folder", &["folder"]),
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
        "clock" => {
            w.style = "standby".into();
            (420, 150)
        }
        "graph" => (BIG, 130),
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
        ("graph", Some(img)) => ui.cv.image_smooth_at(img, (b.x + 20) as f32, (b.y - 22) as f32, img.w as f32, img.h as f32, 1.0),
        ("cal", Some(img)) => ui.cv.image_smooth_at(img, (b.x + 14) as f32, (b.y + 12) as f32, img.w as f32, img.h as f32, 1.0),
        ("folder", Some(img)) => ui.cv.image_smooth(img, at(40, 32, 112, 112), 1.0),
        (_, Some(img)) => ui.cv.image_smooth_at(img, b.x as f32, b.y as f32, img.w as f32, img.h as f32, 1.0),
        ("media", _) => {
            blob(ui, at(18, 18, 74, 74), 16, lit);
            icon_mid(ui, at(18, 18, 74, 74), "music", 38, t.text_hi);
            blob(ui, at(106, 34, 90, 12), 6, t.text_hi);
            blob(ui, at(106, 58, 60, 10), 5, t.text_faint);
            blob(ui, at(18, 106, 200, 6), 3, t.text_faint);
            blob(ui, at(18, 106, 64, 6), 3, t.text_hi);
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

pub struct Tile<'a> {
    pub id: u32,
    pub at: R,
    pub img: &'a Img,
    pub hidden: bool,
}

pub fn back(ui: &mut Ui, blurred: &Img, w: i32, h: i32) {
    ui.cv.image_smooth(blurred, R::new(0, 0, w, h), 1.0);
    let veil = ui.t.bg.alpha(0.42);
    ui.cv.fill(R::new(0, 0, w, h), veil);
    ui.zone(R::new(0, 0, w, h), Act::EditDone, Cur::Default);
}

pub fn desk(ui: &mut Ui, s: &Stage, wall: Option<&Img>, grid: &Grid, tiles: &[Tile], held: Option<&Held>) {
    let t = ui.t;
    let d = s.desk;
    for grow in (1..=18).step_by(2) {
        let a = 0.022;
        let r = R::new(d.x - grow, d.y - grow + 4, d.w + 2 * grow, d.h + 2 * grow);
        ui.cv.smooth_rect(r, 32.0 + grow as f32, C(0xff000000).alpha(a), CLEAR, 0.0);
    }
    crate::barpop::picture(ui, d, 32, |ui| match wall {
        Some(img) => ui.cv.image_smooth(img, d, 1.0),
        None => ui.cv.fill(d, t.bg),
    });
    ui.cv.smooth_rect(d, 32.0, CLEAR, C(0xffffffff).alpha(0.28), 1.5);
    ui.zone(d, Act::Block, Cur::Default);
    if let Some(h) = held {
        near_grid(ui, s, grid, h);
    }
    for w in tiles {
        tile(ui, s, w);
    }
}

fn tile(ui: &mut Ui, s: &Stage, w: &Tile) {
    let t = ui.t;
    let r = s.put(w.at);
    let full = s.put(R::new(w.at.x, w.at.y, w.img.w, w.img.h));
    ui.cv.image_smooth(w.img, full, if w.hidden { 0.35 } else { 1.0 });
    ui.zone(r, Act::WDrag(w.id), Cur::Grab);
    if w.hidden {
        icon_mid(ui, r, "eye_off", 24, t.text_hi);
    }
    gear(ui, r, Act::WMenu(w.id));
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
fn near_grid(ui: &mut Ui, s: &Stage, g: &Grid, h: &Held) {
    let ink = C(0xffffffff);
    let step = (g.cell + g.gap) as f32;
    for row in 0..g.rows {
        for col in 0..g.cols {
            let Some(c) = g.rect(col, row, Span::new(1, 1)) else { continue };
            let k = 1.0 - away(c, h.at) / step / REACH;
            if k > 0.0 {
                ui.cv.smooth_rect(s.put(c), s.rad(26.0), ink.alpha(0.05 * k), ink.alpha(0.42 * k), 1.5);
            }
        }
    }
    if let Some(r) = h.target {
        ui.cv.smooth_rect(s.put(r), s.rad(26.0), ink.alpha(0.20), ink.alpha(0.95), 2.5);
    }
}

/// расстояние между рамками, 0 — касаются или пересекаются
fn away(a: R, b: R) -> f32 {
    let gap = |a0: i32, a1: i32, b0: i32, b1: i32| (b0 - a1).max(a0 - b1).max(0) as f32;
    gap(a.x, a.right(), b.x, b.right()).hypot(gap(a.y, a.bottom(), b.y, b.bottom()))
}

/// поднятый виджет — поверх всего, чуть крупнее; над списком — маленький, чтобы не закрыть корзину
pub fn lifted(ui: &mut Ui, s: &Stage, at: R, img: &Img, over: bool) {
    if over {
        let c = s.put(at);
        let k = (PIC.0 as f32 / img.w as f32).min(PIC.1 as f32 / img.h as f32).min(s.k);
        let (w, h) = (img.w as f32 * k, img.h as f32 * k);
        let (x, y) = (c.x as f32 + (c.w as f32 - w) / 2.0, c.y as f32 + (c.h as f32 - h) / 2.0);
        return ui.cv.image_smooth_at(img, x, y, w, h, 0.9);
    }
    let r = s.put(R::new(at.x, at.y, img.w, img.h));
    let (gx, gy) = (r.w / 40, r.h / 40);
    ui.cv.image_smooth(img, R::new(r.x - gx, r.y - gy, r.w + 2 * gx, r.h + 2 * gy), 0.96);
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
                let cells = ["own", "plugins"].iter().enumerate();
                let cells: Vec<_> = cells
                    .map(|(i, v)| (R::new(x + 4 + i as i32 * half, top + 4, half, 36), Act::SPick("edit_tab", v)))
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
            ui.zone(r, Act::SPick("edit_kind", ""), Cur::Pointer);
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
        ui.zone(seen, card.act.clone(), Cur::Pointer);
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
    use crate::widget_folder::{self as folder, Folder};

    #[test]
    fn stage_keeps_the_screen_shape_and_leaves_room_for_the_list() {
        for (w, h) in [(1920, 1080), (1280, 720), (2560, 1440), (1080, 1920)] {
            let s = Stage::new(w, h);
            assert!(s.desk.x > s.side.right() && s.desk.right() < w && s.desk.y > 0);
            assert_eq!(s.put(R::new(0, 0, w, h)), s.desk);
        }
    }

    #[test]
    fn grid_distance_is_zero_inside_and_grows_outside() {
        let r = R::new(100, 100, 50, 50);
        assert_eq!(away(R::new(120, 120, 10, 10), r), 0.0);
        assert_eq!(away(R::new(180, 100, 10, 10), r), 30.0);
    }

    fn wall() -> Img {
        let (w, h) = (1920, 1080);
        let px = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                let hill = 0.62 + 0.10 * (x * 7.0).sin() + 0.04 * (x * 19.0).cos();
                let c = if y > hill { C::hex(0x1d3040) } else { C::hex(0x2c4f7c).lerp(C::hex(0xd99a7c), y / hill) };
                c.0 | 0xff00_0000
            })
            .collect();
        Img { w, h, px }
    }

    /// снимки: покой, перенос по столу, удаление, раскрытая папка; обе темы
    #[test]
    fn stage_looks() {
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let (w, h) = (1920, 1080);
        let grid = Grid::new(Preset::Medium, (w, h), R::new(0, 0, w, h)).unwrap();
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        (st.media.title, st.media.artist, st.media.length) = ("Resonance".into(), "HOME".into(), 212.0);
        st.seek = Some(0.4);
        for i in 0..90 {
            st.sys.h_cpu.push(0.4 + 0.3 * (i as f32 * 0.4).sin());
            st.sys.h_rx.push(3e6 + 2e6 * (i as f32 * 0.23).sin());
        }
        let wall = wall();
        let blurred = backdrop(&wall, w, h);
        let apps: Vec<String> = [
            "org.gnome.Nautilus", "org.gnome.Settings", "firefox", "org.gnome.Calculator", "org.gnome.Calendar",
            "org.gnome.TextEditor", "org.gnome.Loupe", "org.gnome.Console", "org.gnome.Software", "org.gnome.Maps",
        ]
        .map(String::from)
        .into();
        let mini = (grid.cell - grid.gap) / 2;
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            for shot in ["still", "plugins", "looks", "graphs", "drag", "drop", "folder"] {
                let mut buf = vec![0u32; (w * h) as usize];
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                if shot == "folder" {
                    // одна и та же папка: закрыта, на полпути, раскрыта; у края экрана
                    ui.cv.image_smooth(&wall, R::new(0, 0, w, h), 1.0);
                    let f = Folder { name: "Папка", style: "", cover: "", apps: &apps[..7] };
                    for (col, row, k) in [(1, 1, 0.0), (3, 1, 0.4), (6, 1, 1.0), (9, 4, 1.0)] {
                        let r = grid.rect(col, row, Span::new(1, 1)).unwrap();
                        folder::draw_open(&mut ui, &f, r, (w, h), k);
                    }
                } else {
                    let s = Stage::new(w, h);
                    back(&mut ui, &blurred, w, h);
                    let mut made: Vec<(R, Img)> = vec![];
                    for (kind, col, row, sw, sh) in [("clock", 0, 0, 2, 2), ("cal", 2, 0, 2, 2), ("media", 7, 0, 3, 2), ("graph", 0, 3, 2, 1), ("notes", 7, 3, 3, 2)] {
                        let mut x = Widget::new(0, kind);
                        x.text = "купить хлеб\nпозвонить".into();
                        let r = grid.rect(col, row, Span::new(sw, sh)).unwrap();
                        made.push((r, picture(&mut ui, &st, &x, (r.w, r.h))));
                    }
                    let mut put = |ui: &mut Ui, r: R, style: &str, cover: &str, n: usize| {
                        let mut px = vec![0u32; (r.w * r.h) as usize];
                        let mut own = Ui {
                            cv: Canvas::new(&mut px, r.w, r.h), f: ui.f, ic: ui.ic, t: st.t, zones: vec![],
                            ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                        };
                        folder::draw(&mut own, &Folder { name: "", style, cover, apps: &apps[..n] }, R::new(0, 0, r.w, r.h));
                        drop(own);
                        made.push((r, Img { w: r.w, h: r.h, px }));
                    };
                    for (i, (style, n)) in [("", 10), ("grid", 10), ("ring", 6), ("cover", 4)].into_iter().enumerate() {
                        put(&mut ui, grid.rect(3 + i as u8, 3, Span::new(1, 1)).unwrap(), style, "leaf", n);
                    }
                    let c = grid.rect(4, 1, Span::new(1, 1)).unwrap();
                    for (i, (style, icon, n)) in [("", "", 4), ("", "", 2), ("cover", "dev_pad", 4), ("cover", "music", 4)].into_iter().enumerate() {
                        let i = i as i32;
                        let r = R::new(c.x + i % 2 * (mini + grid.gap), c.y + i / 2 * (mini + grid.gap), mini, mini);
                        put(&mut ui, r, style, icon, n);
                    }
                    let skip = if ["drag", "drop"].contains(&shot) { 1 } else { usize::MAX };
                    let tiles: Vec<Tile> = made
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != skip)
                        .map(|(i, (r, img))| Tile { id: i as u32 + 1, at: *r, img, hidden: i == 3 })
                        .collect();
                    let to = grid.rect(5, 1, Span::new(2, 2)).unwrap();
                    let held = Held { at: R::new(to.x + 46, to.y - 38, to.w, to.h), target: Some(to) };
                    desk(&mut ui, &s, Some(&wall), &grid, &tiles, (shot == "drag").then_some(&held));
                    let shown = |ui: &mut Ui, x: &Widget| {
                        let span = crate::widget_layout::catalog(x).default;
                        let img = trim(picture(ui, &st, x, grid.size(span).unwrap()));
                        (img, format!("{}×{}", span.w, span.h))
                    };
                    let pic = folder::thumb(&mut ui, &apps[..4]);
                    let mut imgs: Vec<Option<Img>> = GROUPS.iter().map(|g| thumb(&mut ui, &st, g.2[0])).collect();
                    imgs[0] = Some(pic);
                    let cards: Vec<Card> = GROUPS
                        .iter()
                        .zip(&imgs)
                        .map(|(g, img)| Card { kind: g.2[0], name: g.0, icon: g.1, img: img.as_ref(), act: Act::EditAdd })
                        .collect();
                    // часы вместе с плиточными, графики вместе с сетью
                    let mut inside: Vec<(&str, Widget)> = vec![];
                    if shot == "graphs" {
                        inside.extend(crate::widgets::STYLES.iter().map(|(style, name)| {
                            let mut x = Widget::new(0, "graph");
                            x.style = style.to_string();
                            (*name, x)
                        }));
                        inside.push(("сеть", Widget::new(0, "net")));
                    } else {
                        inside.extend(crate::widgets::CLOCK_STYLES.iter().map(|(style, name)| {
                            let mut x = Widget::new(0, "clock");
                            x.style = style.to_string();
                            // белые точки рассчитаны на тёмную подложку, на светлой карточке нужны чёрные
                            x.terminal_black = light;
                            (*name, x)
                        }));
                        inside.push(("плиточные часы", Widget::new(0, "tileclock")));
                    }
                    let made_looks: Vec<(&str, (Img, String))> = inside.iter().map(|(name, x)| (*name, shown(&mut ui, x))).collect();
                    let looks: Vec<Look> =
                        made_looks.iter().map(|(name, (img, size))| Look { name, size, img, act: Act::EditAdd }).collect();
                    let page = match shot {
                        "looks" => Page::Looks { name: "часы", looks: &looks },
                        "graphs" => Page::Looks { name: "графики", looks: &looks },
                        "drop" => Page::Drop(true),
                        "drag" => Page::Drop(false),
                        // виджеты плагинов здесь изображает музыка
                        "plugins" => Page::Kinds { cards: &cards[3..4], find: &st.set_search, plugins: Some(true) },
                        _ => Page::Kinds { cards: &cards, find: &st.set_search, plugins: None },
                    };
                    side(&mut ui, &st, &s, &page, match shot {
                        "graphs" => 420,
                        "still" if light => 240,
                        _ => 0,
                    }, Preset::Medium);
                    match shot {
                        "drag" => lifted(&mut ui, &s, held.at, &made[1].1, false),
                        "drop" => lifted(&mut ui, &s, R::new(-540, 560, to.w, to.h), &made[1].1, true),
                        _ => {}
                    }
                }
                drop(ui);
                let rgb = buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                let img = image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap();
                img.save(format!("{dir}/editor-{shot}-{}.png", if light { "light" } else { "dark" })).unwrap();
            }
        }
    }
}
