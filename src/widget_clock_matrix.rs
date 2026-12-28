//! Терминальная матрица и слитные блочные цифры, без собственной подложки.
use crate::font::{self, Face, Fonts};
use crate::gfx::{Canvas, C, R};
use crate::ui::Ui;

// Пятирядная матрица шириной три точки. У нуля один цельный просвет,
// у восьмёрки два. Все штрихи соприкасаются по сторонам клеток.
const ROWS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Terminal,
    Monoblock,
}

#[derive(Clone, Copy)]
struct Metrics {
    w: i32,
    h: i32,
    starts: [i32; 6],
    colon_x: i32,
    colon_size: i32,
}

fn dot_side(step: i32) -> i32 {
    // Отдельные точки сохраняют зазор, пока для него есть хотя бы пиксель.
    ((step * 4 + 2) / 5).min(step - 1).max(1)
}

impl Look {
    fn metrics(self, step: i32, seconds: bool) -> Metrics {
        match self {
            Self::Terminal => {
                let dot = dot_side(step);
                Metrics {
                    w: (if seconds { 26 } else { 16 }) * step + dot,
                    h: 4 * step + dot,
                    starts: [0, 4 * step, 10 * step, 14 * step, 20 * step, 24 * step],
                    colon_x: 8 * step,
                    colon_size: dot,
                }
            }
            Self::Monoblock => {
                let n = 3 * step;
                let gap = ((step * 4 + 2) / 5).max(1);
                let colon = gap;
                let middle = n * 2 + gap + step;
                let right = middle + colon + step;
                Metrics {
                    w: right + n * 2 + gap,
                    h: 5 * step,
                    starts: [0, n + gap, right, right + n + gap, 0, 0],
                    colon_x: middle,
                    colon_size: colon,
                }
            }
        }
    }

    fn fit(self, w: i32, h: i32, seconds: bool) -> i32 {
        // Целый шаг: прямые края и просветы штрихов не прыгают внутри цифр.
        let (mut lo, mut hi) = (0, (w / 12).min(h / 4).clamp(0, 32768) + 1);
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            let m = self.metrics(mid, seconds);
            if m.w <= w && m.h <= h {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

/// на сколько строка y отступает слева и справа у круглых углов радиусом cut
fn bevel_span(y: i32, h: i32, cut: i32, [tl, tr, bl, br]: [bool; 4]) -> (i32, i32) {
    let side = |y: i32| {
        let d = cut as f32 - y as f32 - 0.5;
        if d <= 0.0 { 0 } else { (cut as f32 - ((cut * cut) as f32 - d * d).max(0.0).sqrt()).ceil() as i32 }
    };
    let (a, b) = (side(y), side(h - 1 - y));
    (
        (i32::from(tl) * a).max(i32::from(bl) * b),
        (i32::from(tr) * a).max(i32::from(br) * b),
    )
}

fn bevel(cv: &mut Canvas, r: R, cut: i32, corners: [bool; 4], ink: C) {
    if cut == 0 || !corners.into_iter().any(|v| v) {
        cv.fill(r, ink);
        return;
    }
    for y in 0..r.h {
        let (l, rr) = bevel_span(y, r.h, cut, corners);
        cv.fill(R::new(r.x + l, r.y + y, r.w - l - rr, 1), ink);
        // край угла — долей покрытия
        let near = if y < cut { y } else { r.h - 1 - y };
        let d = cut as f32 - near as f32 - 0.5;
        for (n, x0, dir) in [(l, r.x, 1), (rr, r.right() - 1, -1)] {
            for i in 0..n {
                let k = cut as f32 - (cut as f32 - i as f32 - 0.5).hypot(d) + 0.5;
                if k > 0.0 {
                    cv.fill(R::new(x0 + dir * i, r.y + y, 1, 1), ink.fade(k.min(1.0)));
                }
            }
        }
    }
}

fn octagon(cv: &mut Canvas, x: i32, y: i32, side: i32, ink: C) {
    let cut = if side >= 4 { side / 2 } else { 0 };
    bevel(cv, R::new(x, y, side, side), cut, [true; 4], ink);
}

/// радиус выпуклых углов «Моноблока»
fn corner(step: i32) -> i32 {
    (step * 2 / 5).min((step - 1) / 2)
}

fn on(rows: &[u8; 5], x: i32, y: i32) -> bool {
    (0..3).contains(&x) && (0..5).contains(&y) && (rows[y as usize] & (1 << (2 - x))) != 0
}

fn monoblock_corners(rows: &[u8; 5], x: i32, y: i32) -> [bool; 4] {
    let top = !on(rows, x, y - 1);
    let bottom = !on(rows, x, y + 1);
    let left = !on(rows, x - 1, y);
    let right = !on(rows, x + 1, y);
    [top && left, top && right, bottom && left, bottom && right]
}

fn glyph(cv: &mut Canvas, look: Look, x: i32, y: i32, step: i32, value: u32, ink: C) {
    let rows = &ROWS[(value % 10) as usize];
    let side = dot_side(step);
    let cut = corner(step);
    for row in 0..5 {
        for col in 0..3 {
            if !on(rows, col, row) {
                continue;
            }
            let (dx, dy) = (x + col * step, y + row * step);
            match look {
                Look::Terminal => octagon(cv, dx, dy, side, ink),
                Look::Monoblock => {
                    // Срезаем только выпуклые углы. Швы и прямые просветы не трогаем.
                    bevel(
                        cv,
                        R::new(dx, dy, step, step),
                        cut,
                        monoblock_corners(rows, col, row),
                        ink,
                    );
                }
            }
        }
    }
}

// Берём точки внутри только существующих закрашенных клеток, в тех же координатах,
// что glyph(). Пустые просветы, колонки и двоеточие на выбор краски не влияют.
fn monoblock_points(r: R, step: i32, hm: [u32; 2]) -> Vec<(usize, i32, i32)> {
    let m = Look::Monoblock.metrics(step, false);
    let mut result = Vec::with_capacity(4 * 15 * 9);
    for (i, digit) in [hm[0] / 10 % 10, hm[0] % 10, hm[1] / 10 % 10, hm[1] % 10]
        .into_iter()
        .enumerate()
    {
        let dx = r.x + m.starts[i];
        let rows = &ROWS[digit as usize];
        let offsets = [step / 5, step / 2, step - 1 - step / 5];
        for y in 0..5 {
            for x in 0..3 {
                if on(rows, x, y) {
                    let corners = monoblock_corners(rows, x, y);
                    let cut = corner(step);
                    let points = if step < 3 {
                        &offsets[1..2]
                    } else {
                        &offsets[..]
                    };
                    for &oy in points {
                        let (l, rr) = bevel_span(oy, step, cut, corners);
                        for &ox in points.iter().filter(|&&ox| l <= ox && ox < step - rr) {
                            result.push((i, dx + x * step + ox, r.y + y * step + oy));
                        }
                    }
                }
            }
        }
    }
    result
}

fn face(cv: &mut Canvas, look: Look, r: R, step: i32, content: Content<'_>, ink: C) {
    let seconds = content.sec.is_some() && look == Look::Terminal;
    let met = look.metrics(step, seconds);
    let hm = content.hm;
    let sec = content.sec.unwrap_or(0);
    let digits = [
        (hm[0] / 10) % 10,
        hm[0] % 10,
        (hm[1] / 10) % 10,
        hm[1] % 10,
        (sec / 10) % 10,
        sec % 10,
    ];
    let count = if seconds { 6 } else { 4 };
    for (x, n) in met.starts.into_iter().zip(digits).take(count) {
        glyph(cv, look, r.x + x, r.y, step, n, ink);
    }
    // Минуты и секунды отделены одинаковыми двоеточиями на той же сетке.
    for (col, row) in [met.colon_x, met.colon_x + 10 * step]
        .into_iter()
        .take(count / 2 - 1)
        .flat_map(|x| [1, 3].map(|y| (x, y)))
    {
        let x = r.x + col;
        let y = r.y + row * step;
        match look {
            Look::Terminal => octagon(cv, x, y, met.colon_size, ink),
            Look::Monoblock => {
                let side = met.colon_size;
                let chamfer = (side * 2 / 5).min((side - 1) / 2);
                bevel(
                    cv,
                    R::new(x, y + (step - side) / 2, side, side),
                    chamfer,
                    [true; 4],
                    ink,
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Content<'a> {
    hm: [u32; 2],
    date: Option<(&'a str, Face)>,
    sec: Option<u32>,
}

fn draw_face(
    cv: &mut Canvas,
    fonts: &mut Fonts,
    r: R,
    look: Look,
    content: Content<'_>,
    ink: C,
    contrast: Option<&crate::widget_clock_contrast::Source<'_>>,
) {
    let seconds = content.sec.is_some() && look == Look::Terminal;
    let bare_step = look.fit(r.w, r.h, seconds);
    if bare_step == 0 || ink.a() == 0 {
        return;
    }
    let date = content.date.filter(|(s, _)| !s.trim().is_empty());
    let mut footer_h = date.map_or(0, |(_, f)| fonts.line(f));
    let gap = bare_step.clamp(2, 34);
    let after_line = (bare_step / 3).clamp(2, 12);
    let reserve = if footer_h > 0 {
        gap + 1 + after_line + footer_h
    } else {
        0
    };
    let choice = look.fit(r.w, r.h - reserve, seconds);
    let (step, reserve) = if choice == 0 {
        footer_h = 0;
        (bare_step, 0)
    } else {
        (choice, reserve)
    };
    let m = look.metrics(step, seconds);
    let x = r.x + (r.w - m.w) / 2;
    let y = r.y + (r.h - m.h - reserve) / 2;
    cv.push_clip(r);
    let print = R::new(x, y, m.w, m.h);
    let digits = contrast.map_or(ink, |pick| {
        pick.digits(ink, print, content.hm, step, || {
            monoblock_points(print, step, content.hm)
        })
    });
    face(cv, look, print, step, content, digits);

    if footer_h > 0 {
        let line = y + m.h + gap;
        let top = line + 1 + after_line;
        cv.fill(R::new(r.x, line, r.w, 1), ink.fade(0.22));
        if let Some((date, f)) = date {
            let area = if look == Look::Terminal {
                R::new(x, top, m.w, footer_h)
            } else {
                R::new(r.x, top, r.w, footer_h)
            };
            let caption = contrast.map_or(ink, |pick| pick.footer(fonts, f, area, date, ink));
            cv.text_center(fonts, f, area, date, caption);
        }
    }
    cv.pop_clip();
}

fn date_face(height: i32) -> Face {
    font::px(if height < 44 {
        8
    } else {
        (height / 11).clamp(12, 28) as u16
    })
}

pub(crate) fn draw_terminal(
    ui: &mut Ui,
    r: R,
    hm: [u32; 2],
    sec: Option<u32>,
    date: Option<&str>,
    black: bool,
) {
    let ink = C::hex(if black { 0 } else { 0xffffff });
    let content = Content {
        hm,
        date: date.map(|d| (d, date_face(r.h))),
        sec,
    };
    draw_face(&mut ui.cv, ui.f, r, Look::Terminal, content, ink, None);
}

pub(crate) fn draw_monoblock(
    ui: &mut Ui,
    r: R,
    hm: [u32; 2],
    date: Option<&str>,
    ink: C,
    contrast: Option<&crate::widget_clock_contrast::Source<'_>>,
) {
    let content = Content {
        hm,
        date: date.map(|d| (d, date_face(r.h))),
        sec: None,
    };
    draw_face(&mut ui.cv, ui.f, r, Look::Monoblock, content, ink, contrast);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_only_draws_active_octagons_and_has_distinct_zero_and_eight() {
        let mut b = [0; 72 * 48];
        let white = C::hex(0xffffff);
        let mut cv = Canvas::new(&mut b, 72, 48);
        glyph(&mut cv, Look::Terminal, 5, 3, 8, 0, white);
        glyph(&mut cv, Look::Terminal, 39, 3, 8, 8, white);
        let pixel = |x: usize, y: usize| b[y * 72 + x];
        assert_eq!(pixel(5, 3), 0);
        assert_eq!(pixel(8, 6), white.0);
        assert_eq!(pixel(11, 6), 0);
        assert_eq!(pixel(16, 22), 0);
        assert_eq!(pixel(50, 22), white.0);
        // между точками пусто, края сглажены
        assert!(b.into_iter().any(|p| p == 0));
    }

    #[test]
    fn monoblock_keeps_strokes_joined_and_corners_open() {
        let mut b = [0; 72 * 48];
        let ink = C::hex(0x129aa0);
        let mut cv = Canvas::new(&mut b, 72, 48);
        glyph(&mut cv, Look::Monoblock, 5, 3, 8, 0, ink);
        glyph(&mut cv, Look::Monoblock, 39, 3, 8, 8, ink);
        let pixel = |x: usize, y: usize| b[y * 72 + x];
        assert_eq!(pixel(5, 3), 0);
        assert_eq!(pixel(12, 3), ink.0);
        assert_eq!(pixel(13, 3), ink.0);
        assert_eq!(pixel(16, 20), 0);
        assert_eq!(pixel(50, 20), ink.0);
        assert_eq!(pixel(50, 13), 0);
        assert_eq!(pixel(50, 29), 0);
    }

    #[test]
    fn time_and_independent_footer_are_clipped_at_normal_and_tiny_size() {
        let mut fonts = Fonts::new();
        for (w, h) in [(36, 32), (190, 93)] {
            let r = R::new(4, 3, w, h);
            for look in [Look::Terminal, Look::Monoblock] {
                let mut sample = |date, sec| {
                    let (ww, hh) = (w + 8, h + 6);
                    let mut b = vec![0; (ww * hh) as usize];
                    let mut cv = Canvas::new(&mut b, ww, hh);
                    let content = Content {
                        hm: [20, 8],
                        date,
                        sec,
                    };
                    draw_face(&mut cv, &mut fonts, r, look, content, C::hex(0), None);
                    assert!(b.iter().any(|&p| p == 0xff000000));
                    assert!(b.iter().enumerate().all(|(i, &p)| p == 0
                        || r.contains((i % ww as usize) as f64, (i / ww as usize) as f64)));
                    b
                };
                let bare = sample(None, None);
                let dated = sample(Some(("18.12", date_face(h))), None);
                assert_ne!(bare, dated);
                if look == Look::Terminal {
                    let seconds = sample(None, Some(56));
                    assert_ne!(bare, seconds);
                    assert_ne!(dated, seconds);
                    let full = sample(Some(("18.12", date_face(h))), Some(56));
                    assert_ne!(full, seconds);
                }
            }
        }
    }
}
