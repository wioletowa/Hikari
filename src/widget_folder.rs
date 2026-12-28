//! Папка приложений на рабочем столе: закрытая (клетка или мини) и раскрытая.
use crate::ctlpanel::{blob, icon_mid};
use crate::font::px;
use crate::gfx::{Canvas, Img, R};
use crate::ui::{Act, Cur, Ui};

pub struct Folder<'a> {
    pub name: &'a str,
    /// пусто | grid | ring | cover
    pub style: &'a str,
    /// значок обложки
    pub cover: &'a str,
    /// имена значков приложений
    pub apps: &'a [String],
}

/// меньше этого папка — мини: только четыре значка или обложка
const MINI: i32 = 110;

fn icon(ui: &mut Ui, name: &str, x: f32, y: f32, side: f32, k: f32) {
    // исходник крупнее, чтобы на уменьшенном столе не мылился
    if let Some(img) = ui.ic.app_color(name, (side * 2.0).ceil() as i32) {
        ui.cv.image_smooth_at(&img, x, y, side, side, k);
    }
}

type Slot = (f32, f32, f32);

/// ячейки n×n в квадрате; лишние значки собираются в последней мелкой сеткой 2×2
fn cells(count: usize, (x, y, side): Slot, n: usize, gap: f32) -> Vec<Slot> {
    let one = (side - gap * (n - 1) as f32) / n as f32;
    let full = n * n;
    let at = |i: usize| (x + (i % n) as f32 * (one + gap), y + (i / n) as f32 * (one + gap), one);
    if count <= full {
        return (0..count).map(at).collect();
    }
    let mut all: Vec<Slot> = (0..full - 1).map(at).collect();
    let (x, y, _) = at(full - 1);
    let inner = one * 0.08;
    let small = (one - inner) / 2.0;
    let rest = (count - (full - 1)).min(4);
    all.extend((0..rest).map(|i| (x + (i % 2) as f32 * (small + inner), y + (i / 2) as f32 * (small + inner), small)));
    all
}

fn square(r: R) -> R {
    let side = r.w.min(r.h);
    R::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side)
}

fn radius(f: &Folder, r: R) -> i32 {
    if f.style == "grid" && r.w >= MINI { 26 } else { r.w / 2 }
}

/// где лежат значки закрытой папки; видны первые, остальным места нет
fn slots(f: &Folder, r: R) -> Vec<Slot> {
    let mini = r.w < MINI;
    let s = r.w as f32;
    let (x, y) = (r.x as f32, r.y as f32);
    match f.style {
        "cover" => vec![],
        "grid" if !mini => cells(f.apps.len(), (x + s * 0.11, y + s * 0.11, s * 0.78), 3, s * 0.05),
        "ring" if !mini => {
            let n = f.apps.len().min(8);
            let one = if n > 6 { s * 0.21 } else { s * 0.25 };
            let rad = s * 0.31;
            (0..n)
                .map(|i| {
                    let turn = std::f32::consts::TAU * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
                    (x + s / 2.0 + rad * turn.cos() - one / 2.0, y + s / 2.0 + rad * turn.sin() - one / 2.0, one)
                })
                .collect()
        }
        // четыре значка помещаются в круг квадратом
        _ => cells(f.apps.len(), (x + s * 0.20, y + s * 0.20, s * 0.60), 2, s * 0.06),
    }
}

/// четыре значка квадратом для карточки в списке виджетов
pub fn thumb(ui: &mut Ui, apps: &[String]) -> Img {
    let mut px = vec![0u32; 200 * 200];
    let mut own = Ui {
        cv: Canvas::new(&mut px, 200, 200), f: ui.f, ic: ui.ic, t: ui.t, zones: vec![],
        ptr: None, down: false, anim: false, blink: false, tr: ui.tr,
    };
    for (a, (x, y, side)) in apps.iter().zip(cells(apps.len().min(4), (0.0, 0.0, 200.0), 2, 24.0)) {
        icon(&mut own, a, x, y, side, 1.0);
    }
    drop(own);
    Img { w: 200, h: 200, px }
}

pub fn draw(ui: &mut Ui, f: &Folder, r: R) {
    let t = ui.t;
    let r = square(r);
    blob(ui, r, radius(f, r), t.surface.alpha(1.0));
    if f.style == "cover" {
        icon_mid(ui, r, f.cover, r.w * 9 / 20, t.text_hi);
    }
    for (a, (x, y, side)) in f.apps.iter().zip(slots(f, r)) {
        icon(ui, a, x, y, side, 1.0);
    }
}

/// ячейка раскрытой папки, поля и строка названия
const CELL: i32 = 96;
const PAD: i32 = 16;
const HEAD: i32 = 44;
const ICON: i32 = 56;

/// раскрытая папка растёт из середины закрытой, но не выходит за край экрана
pub fn open_rect(count: usize, from: R, (w, h): (i32, i32)) -> R {
    let n = count.max(1) as i32;
    let cols = n.clamp(2, 4);
    let rows = (n + cols - 1) / cols;
    let (cw, ch) = (cols * CELL + 2 * PAD, rows * CELL + HEAD + 2 * PAD);
    let fit = |mid: i32, len: i32, room: i32| (mid - len / 2).min(room - len - PAD).max(PAD);
    R::new(fit(from.x + from.w / 2, cw, w), fit(from.cy(), ch, h), cw, ch)
}

/// Раскрытие из своего места: k — 0 закрыта, 1 раскрыта. Стол вокруг не меняется
pub fn draw_open(ui: &mut Ui, f: &Folder, from: R, screen: (i32, i32), k: f32) {
    let t = ui.t;
    let from = square(from);
    let to = open_rect(f.apps.len(), from, screen);
    let mix = |a: f32, b: f32| a + (b - a) * k;
    let l = |a: i32, b: i32| mix(a as f32, b as f32).round() as i32;
    let r = R::new(l(from.x, to.x), l(from.y, to.y), l(from.w, to.w), l(from.h, to.h));
    blob(ui, r, l(radius(f, from), 32), t.surface.alpha(1.0));
    ui.zone(r, Act::Block, Cur::Default);
    // название и то, чего в закрытой не было, проступают во второй половине
    let late = ((k - 0.5) * 2.0).clamp(0.0, 1.0);
    if f.style == "cover" && k < 0.5 {
        icon_mid(ui, r, f.cover, from.w * 9 / 20, t.text_hi.fade(1.0 - k * 2.0));
    }
    ui.text_center(px(19), R::new(r.x + PAD, r.y + PAD, r.w - 2 * PAD, HEAD - 8), f.name, t.text_hi.fade(late));
    let cols = (to.w - 2 * PAD) / CELL;
    let slots = slots(f, from);
    for (i, a) in f.apps.iter().enumerate() {
        let n = i as i32;
        let c = R::new(r.x + PAD + n % cols * CELL, r.y + PAD + HEAD + n / cols * CELL, CELL, CELL);
        if k >= 1.0 && ui.hover(c) {
            blob(ui, c, 22, t.surface_hi.alpha(1.0));
        }
        let end = |a: i32| (a + PAD + (CELL - ICON) / 2) as f32;
        let (x, y) = (end(to.x) + (n % cols * CELL) as f32, end(to.y) + (HEAD + n / cols * CELL) as f32);
        match slots.get(i) {
            Some(s) => icon(ui, a, mix(s.0, x), mix(s.1, y), mix(s.2, ICON as f32), 1.0),
            None if late > 0.0 => icon(ui, a, x, y, ICON as f32, late),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_folder_grows_around_itself_and_stays_on_screen() {
        let screen = (1280, 720);
        let mid = R::new(600, 300, 100, 100);
        let r = open_rect(6, mid, screen);
        assert_eq!((r.x + r.w / 2, r.cy()), (650, 350));
        for from in [R::new(0, 0, 60, 60), R::new(1220, 660, 60, 60)] {
            let r = open_rect(12, from, screen);
            assert!(r.x >= PAD && r.y >= PAD && r.right() <= screen.0 - PAD && r.bottom() <= screen.1 - PAD);
        }
    }

    #[test]
    fn extra_apps_share_the_last_cell() {
        assert_eq!(cells(4, (0.0, 0.0, 100.0), 2, 4.0).len(), 4);
        assert_eq!(cells(5, (0.0, 0.0, 100.0), 2, 4.0).len(), 5);
        assert_eq!(cells(20, (0.0, 0.0, 100.0), 2, 4.0).len(), 7);
    }
}
