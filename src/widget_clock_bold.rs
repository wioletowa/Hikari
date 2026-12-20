//! Два гладких жирных циферблата. Общие оригинальные контуры цифр, разные
//! пропорции и набор: горизонтальная строка StandBy и двухцветная стопка.
use crate::font::px;
use crate::gfx::{tiny_skia as skia, Img, C, R};
use crate::ui::Ui;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

const HH: f32 = 100.0;
const ADVANCE: f32 = 76.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    StandBy,
    Expressive,
}

impl Face {
    fn size(self) -> (f32, f32) {
        match self {
            Self::StandBy => (399., HH),
            Self::Expressive => (136.2, 212.),
        }
    }
}

pub fn draw_standby(ui: &mut Ui, r: R, hm: [u32; 2], date: Option<&str>, ink: C) {
    draw(ui, r, hm, date, [ink; 2], Face::StandBy);
}

pub fn draw_expressive(ui: &mut Ui, r: R, hm: [u32; 2], date: Option<&str>, inks: [C; 2]) {
    draw(ui, r, hm, date, inks, Face::Expressive);
}

// Геометрия нарисована в условной табличной клетке 76×100. Не используем
// системный жирный шрифт: контуры и вес цифр одинаковы на всех установках.
fn oval(b: &mut skia::PathBuilder, x: f32, y: f32, w: f32, h: f32) {
    if let Some(r) = skia::Rect::from_xywh(x, y, w, h) {
        b.push_oval(r);
    }
}

fn outlines() -> &'static [skia::Path; 10] {
    static ALL: OnceLock<[skia::Path; 10]> = OnceLock::new();
    ALL.get_or_init(|| std::array::from_fn(outline))
}

fn outline(digit: usize) -> skia::Path {
    let mut b = skia::PathBuilder::new();
    macro_rules! m {
        ($x:expr,$y:expr) => {
            b.move_to($x, $y)
        };
    }
    macro_rules! l {
        ($x:expr,$y:expr) => {
            b.line_to($x, $y)
        };
    }
    macro_rules! c {
        ($x1:expr,$y1:expr,$x2:expr,$y2:expr,$x:expr,$y:expr) => {
            b.cubic_to($x1, $y1, $x2, $y2, $x, $y)
        };
    }
    match digit {
        0 => {
            oval(&mut b, 0., 0., 76., 100.);
            oval(&mut b, 22.75, 20.8, 30.5, 58.4);
        }
        1 => {
            m!(12., 26.);
            l!(34., 8.);
            l!(34., 0.);
            l!(59., 0.);
            l!(59., 100.);
            l!(34., 100.);
            l!(34., 32.);
            l!(12., 49.);
            b.close();
        }
        2 => {
            m!(0.8, 37.3);
            c!(0.8, 15.2, 15.1, 0., 38.1, 0.);
            c!(60.7, 0., 75.6, 13., 75.6, 31.7);
            c!(75.6, 47., 66.4, 56.9, 48.1, 71.8);
            l!(39.6, 78.6);
            l!(76., 78.6);
            l!(76., 100.);
            l!(1.7, 100.);
            l!(1.7, 81.0);
            l!(35.6, 52.3);
            c!(46.5, 43.2, 50.7, 38.0, 50.7, 31.8);
            c!(50.7, 25.0, 46.2, 20.9, 39.3, 20.9);
            c!(31.9, 20.9, 25.7, 26.8, 25.4, 37.3);
            b.close();
        }
        3 => {
            m!(1.3, 31.4);
            c!(2.9, 10.2, 17.1, 0., 38.9, 0.);
            c!(59.2, 0., 73.4, 10.8, 73.4, 27.7);
            c!(73.4, 37.6, 68.2, 45.1, 58.4, 48.3);
            c!(70.6, 51.9, 76., 60.0, 76., 71.6);
            c!(76., 89.7, 60.9, 100., 38., 100.);
            c!(15.8, 100., 1.4, 88.4, 0., 68.4);
            l!(23.7, 68.4);
            c!(24.6, 75.4, 29., 80., 38.1, 80.);
            c!(46.0, 80., 50.6, 76.2, 50.6, 69.9);
            c!(50.6, 63.5, 45.4, 58.9, 37.0, 58.9);
            l!(25.4, 58.9);
            l!(25.4, 41.1);
            l!(35.9, 41.1);
            c!(43.8, 41.1, 48.1, 36.8, 48.1, 31.0);
            c!(48.1, 24.7, 43.8, 20.4, 37.2, 20.4);
            c!(30.4, 20.4, 26.0, 24.4, 24.9, 31.4);
            b.close();
        }
        4 => {
            m!(41.0, 0.);
            l!(67.6, 0.);
            l!(67.6, 60.8);
            l!(76., 60.8);
            l!(76., 81.2);
            l!(67.6, 81.2);
            l!(67.6, 100.);
            l!(44.5, 100.);
            l!(44.5, 81.2);
            l!(0.5, 81.2);
            l!(0.5, 62.9);
            b.close();
            m!(44.5, 61.0);
            l!(44.5, 28.9);
            l!(24.3, 61.0);
            b.close();
        }
        5 => {
            m!(7.2, 0.);
            l!(70.6, 0.);
            l!(70.6, 20.5);
            l!(27.4, 20.5);
            l!(25.6, 37.);
            c!(30.5, 34.1, 35.9, 32.7, 42.6, 32.7);
            c!(62.4, 32.7, 76., 45.6, 76., 65.2);
            c!(76., 86.7, 60.9, 100., 38.5, 100.);
            c!(17.4, 100., 2.3, 89.8, 0.7, 70.7);
            l!(24.9, 70.7);
            c!(26.2, 76.4, 30.5, 79.8, 38.2, 79.8);
            c!(46.5, 79.8, 51.5, 74.9, 51.5, 66.1);
            c!(51.5, 58.0, 46.6, 52.5, 38.0, 52.5);
            c!(32.0, 52.5, 27.6, 55.0, 24.9, 59.2);
            l!(2.9, 58.0);
            b.close();
        }
        6 | 9 => {
            m!(74.5, 29.3);
            l!(50.9, 29.3);
            c!(49.4, 23.5, 45.3, 20.4, 39.5, 20.4);
            c!(29.1, 20.4, 24.2, 28.8, 23.8, 43.0);
            c!(28.3, 38.3, 35.1, 35.7, 43.4, 35.7);
            c!(62.1, 35.7, 76., 47.2, 76., 65.9);
            c!(76., 86.8, 61.5, 100., 39.5, 100.);
            c!(13.6, 100., 0., 82.3, 0., 52.0);
            c!(0., 19.5, 14.4, 0., 39.8, 0.);
            c!(59.1, 0., 72.3, 10.5, 74.5, 29.3);
            b.close();
            oval(&mut b, 25.6, 55.0, 27.1, 25.4);
        }
        7 => {
            m!(1., 0.);
            l!(75.7, 0.);
            l!(75.7, 17.2);
            l!(39., 100.);
            l!(11., 100.);
            l!(46.8, 21.5);
            l!(1., 21.5);
            b.close();
        }
        8 => {
            m!(38., 0.);
            c!(58.4, 0., 73.0, 9.3, 73.0, 27.4);
            c!(73.0, 38.6, 66.3, 45.9, 56.4, 48.5);
            c!(68.6, 51.4, 76., 60.2, 76., 72.5);
            c!(76., 90.5, 60.4, 100., 38.0, 100.);
            c!(15.6, 100., 0., 90.5, 0., 72.5);
            c!(0., 60.2, 7.4, 51.4, 19.5, 48.5);
            c!(9.6, 45.9, 3., 38.6, 3., 27.4);
            c!(3., 9.3, 17.5, 0., 38., 0.);
            b.close();
            oval(&mut b, 27.3, 18.5, 21.4, 20.9);
            oval(&mut b, 26.0, 58.0, 24.0, 24.6);
        }
        _ => unreachable!("one decimal digit"),
    }
    let path = b.finish().expect("non-empty digit");
    if digit == 9 {
        path.transform(skia::Transform::from_row(-1., 0., 0., -1., ADVANCE, HH))
            .expect("half-turn preserves contours")
    } else {
        path
    }
}

fn clock_digits(hm: [u32; 2]) -> [usize; 4] {
    [
        (hm[0] / 10 % 10) as usize,
        (hm[0] % 10) as usize,
        (hm[1] / 10 % 10) as usize,
        (hm[1] % 10) as usize,
    ]
}

fn colon() -> &'static skia::Path {
    static PATH: OnceLock<skia::Path> = OnceLock::new();
    PATH.get_or_init(|| {
        let mut b = skia::PathBuilder::new();
        oval(&mut b, 191.0, 23.2, 17.0, 19.5);
        oval(&mut b, 191.0, 59.3, 17.0, 19.5);
        b.finish().expect("two points")
    })
}

fn paint_for(c: C) -> skia::Paint<'static> {
    let mut paint = skia::Paint::default();
    let [a, r, g, b] = c.0.to_be_bytes();
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    paint
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Number {
    w: u32,
    h: u32,
    face: Face,
    digits: [usize; 4],
    inks: [C; 2],
}

fn raster(k: Number) -> Option<Img> {
    let mut out = skia::Pixmap::new(k.w, k.h)?;
    let (w, h) = k.face.size();
    let scale = (k.w as f32 / w).min(k.h as f32 / h);
    let offset = ((k.w as f32 - w * scale) / 2., (k.h as f32 - h * scale) / 2.);
    let at = |x: f32, y: f32, ratio: f32| {
        skia::Transform::from_row(
            scale * ratio,
            0.,
            0.,
            scale,
            offset.0 + x * scale,
            offset.1 + y * scale,
        )
    };
    let inks = k.inks.map(paint_for);
    for (i, &id) in k.digits.iter().enumerate() {
        let (x, y, shape) = match k.face {
            Face::StandBy => ([0., 93., 230., 323.][i], 0., 1.),
            Face::Expressive => ([0., 71.6][i % 2], [0., 112.][i / 2], 0.85),
        };
        out.fill_path(
            &outlines()[id],
            &inks[i / 2],
            skia::FillRule::EvenOdd,
            at(x, y, shape),
            None,
        );
    }
    if k.face == Face::StandBy {
        out.fill_path(
            colon(),
            &inks[0],
            skia::FillRule::EvenOdd,
            at(0., 0., 1.),
            None,
        );
    }
    Some(Img {
        w: k.w as i32,
        h: k.h as i32,
        px: out
            .pixels()
            .iter()
            .map(|p| u32::from_be_bytes([p.alpha(), p.red(), p.green(), p.blue()]))
            .collect(),
    })
}

fn clock_img(k: Number) -> Option<Rc<Img>> {
    // Только текущие два кадра, без роста от времени/цветов/перетаскивания.
    type Slot = Option<(Number, Rc<Img>)>;
    thread_local! {
        static CACHE:RefCell<[Slot;2]> = const { RefCell::new([None,None]) };
    }
    CACHE.with(|cache| {
        let mut slots = cache.borrow_mut();
        let i = usize::from(k.face == Face::Expressive);
        if let Some((a, img)) = &slots[i] {
            if *a == k {
                return Some(img.clone());
            }
        }
        let img = Rc::new(raster(k)?);
        slots[i] = Some((k, img.clone()));
        Some(img)
    })
}

fn layout(r: R, face: Face, dated: bool) -> (R, Option<(R, u16)>) {
    let pad = (r.w.min(r.h) / 20).clamp(1, 18);
    let inner = r.inset(pad);
    let date_font = (inner.h / 12).clamp(10, 21) as u16;
    let (gap, line) = ((inner.h / 19).clamp(3, 15), i32::from(date_font) + 2);
    // В свободной сверхмалой рамке выводим время, а не нечитабельную дату.
    let date_space = if dated && inner.w >= 72 && inner.h >= 45 {
        line + gap
    } else {
        0
    };
    let (w, h) = face.size();
    let k = (inner.w as f32 / w)
        .min((inner.h - date_space) as f32 / h)
        .max(0.);
    let (w, h) = ((w * k).round() as i32, (h * k).round() as i32);
    let top = inner.y + (inner.h - h - date_space) / 2;
    let clock = R::new(inner.x + (inner.w - w) / 2, top, w, h);
    let caption = (date_space > 0).then(|| {
        (
            R::new(inner.x, clock.bottom() + gap, inner.w, line),
            date_font,
        )
    });
    (clock, caption)
}

fn draw(ui: &mut Ui, r: R, hm: [u32; 2], date: Option<&str>, inks: [C; 2], face: Face) {
    let date = date.filter(|s| !s.trim().is_empty());
    let (target, caption) = layout(r, face, date.is_some());
    if target.empty() {
        return;
    }
    // Ограничиваем кэш даже когда Shift растянул плитку почти во весь экран.
    let scale = (960. / target.w as f32)
        .min(540. / target.h as f32)
        .min(1.0);
    let k = Number {
        w: (target.w as f32 * scale).round().max(1.) as u32,
        h: (target.h as f32 * scale).round().max(1.) as u32,
        face,
        digits: clock_digits(hm),
        inks,
    };
    ui.cv.push_clip(r);
    if let Some(img) = clock_img(k) {
        if (img.w, img.h) == (target.w, target.h) {
            ui.cv.image(&img, target.x, target.y, 1.);
        } else {
            ui.cv.image_smooth(&img, target, 1.);
        }
    }
    if let (Some((area, size)), Some(s)) = (caption, date) {
        ui.text_center(
            px(size),
            area,
            &s.to_uppercase(),
            inks[1].lerp(ui.t.text_hi, 0.26),
        );
    }
    ui.cv.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{font::Fonts, gfx::Canvas, icons::Icons, theme::Theme};

    const RED: C = C(0xffff6e60);
    const LILAC: C = C(0xffdfc1f7);
    const SKY: C = C(0xffb0d7fb);

    fn pixels(
        area: (i32, i32),
        region: R,
        face: Face,
        date: Option<&str>,
        background: Option<(C, C)>,
    ) -> Vec<u32> {
        let (w, h) = area;
        let mut buf = vec![0; (w * h) as usize];
        let mut fonts = Fonts::new();
        let mut icons = Icons::new("");
        let mut ui = Ui {
            cv: Canvas::new(&mut buf, w, h),
            f: &mut fonts,
            ic: &mut icons,
            t: Theme::new(0x60b5a6, 0.12, 0.9, 0.35, 0.4, false),
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        if let Some((desktop, matte)) = background {
            ui.cv.fill(R::new(0, 0, w, h), desktop);
            ui.cv
                .smooth_rect(region, 24., matte, desktop.lerp(matte, 0.4), 1.0);
        }
        match face {
            Face::StandBy => draw_standby(&mut ui, region, [20, 8], date, RED),
            Face::Expressive => draw_expressive(&mut ui, region, [20, 8], date, [LILAC, SKY]),
        }
        assert!(ui.zones.is_empty());
        buf
    }

    #[test]
    fn digit_outlines_are_distinct_filled_and_antialiased() {
        let mut previous = Vec::new();
        for digit in 0..10 {
            let k = Number {
                w: 399,
                h: 100,
                face: Face::StandBy,
                digits: [digit; 4],
                inks: [RED; 2],
            };
            let img = raster(k).unwrap();
            let left: Vec<_> = (0..img.h)
                .flat_map(|y| {
                    let x = (y * img.w) as usize;
                    img.px[x..x + 76].iter().copied()
                })
                .collect();
            assert!(left.iter().filter(|&&p| p == RED.0).count() > 1100);
            assert!(left.iter().any(|&p| p >> 24 > 0 && p >> 24 < 255));
            assert!(!previous.contains(&left), "duplicate shape {digit}");
            previous.push(left);
        }
    }

    #[test]
    fn express_inks_stay_in_separate_rows() {
        let r = R::new(4, 4, 183, 181);
        let buf = pixels((191, 189), r, Face::Expressive, None, None);
        let mut l = 0;
        let mut b = 0;
        for (i, p) in buf.into_iter().enumerate() {
            if p == LILAC.0 {
                assert!(i / 191 < r.cy() as usize);
                l += 1;
            }
            if p == SKY.0 {
                assert!(i / 191 > r.cy() as usize);
                b += 1;
            }
        }
        assert!(l > 1500 && b > 1500);
    }

    #[test]
    fn dense_and_free_shapes_do_not_clip_or_require_a_date() {
        for (w, h) in [(36, 32), (270, 91), (182, 185), (37, 230), (240, 33)] {
            let r = R::new(9, 8, w, h);
            for f in [Face::StandBy, Face::Expressive] {
                for date in [None, Some("пятница · 18 декабря")] {
                    let buf = pixels((w + 18, h + 16), r, f, date, None);
                    assert!(buf.iter().filter(|&&p| p >> 24 > 0).count() > 38);
                    for (i, p) in buf.into_iter().enumerate() {
                        let i = i as i32;
                        if p != 0 {
                            assert!(r.contains((i % (w + 18)) as f64, (i / (w + 18)) as f64));
                        }
                    }
                }
            }
        }
        let tiny = R::new(0, 0, 36, 32);
        assert!(layout(tiny, Face::Expressive, true).1.is_none());
        let large = R::new(0, 0, 250, 390);
        let (plain, none) = layout(large, Face::Expressive, false);
        let (number, date) = layout(large, Face::Expressive, true);
        assert!(none.is_none() && date.is_some());
        assert!(plain.h > number.h);
        assert!(number.bottom() < date.unwrap().0.y);
    }

    #[test]
    #[ignore = "opt-in: HIKARI_BOLD_CLOCK_PREVIEW_DIR=/path/to/new/output"]
    fn export_clock_bold_pngs() {
        let Some(dir) = std::env::var_os("HIKARI_BOLD_CLOCK_PREVIEW_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        for (name, area, region, face, date, background) in [
            (
                "hikari-standby.png",
                (900, 432),
                R::new(50, 72, 800, 288),
                Face::StandBy,
                Some("пятница · 18 декабря"),
                (C::hex(0x181519), C::hex(0x241a1e)),
            ),
            (
                "hikari-expressive-stack.png",
                (480, 660),
                R::new(64, 58, 352, 544),
                Face::Expressive,
                None,
                (C::hex(0x171728), C::hex(0x252238)),
            ),
        ] {
            let data = pixels(area, region, face, date, Some(background));
            let (w, h) = area;
            let mut rgb = Vec::with_capacity(data.len() * 3);
            for p in data {
                let [_, r, g, b] = p.to_be_bytes();
                rgb.extend([r, g, b]);
            }
            let rgb = image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap();
            let f = std::fs::File::create_new(dir.join(name)).unwrap();
            image::DynamicImage::ImageRgb8(rgb)
                .write_to(&mut std::io::BufWriter::new(f), image::ImageFormat::Png)
                .unwrap();
        }
    }
}
