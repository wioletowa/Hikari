// Проекция OCR на замороженное выделение. Готовим только полосы под текстом, один раз,
// в рабочей нити. Только перевод целиком попадает на сервер, не геометрия и не картинка.
use super::selection;
use crate::font::{self, Face, Fonts};
use crate::gfx::{Img, C, R};
use crate::ui::Ui;
use std::cell::RefCell;
use unicode_segmentation::UnicodeSegmentation;
pub(super) struct Preview {
    size: (u32, u32),
    runs: Vec<Run>,
    layout: RefCell<Option<Layout>>,
    extra: Option<R>,
}
struct Run {
    bounds: R,
    /// Additional glyph space only; never included in the blurred layer.
    spare: i32,
    image: Img,
    fg: C,
}
struct Line {
    shaped: std::cell::OnceCell<Shaped>,
    bounds: R,
    blur: R,
    face: Face,
    text: String,
    abbreviated: bool,
    run: usize,
    paint_blur: bool,
}
pub(super) fn needs_shaping(s: &str) -> bool {
    use unicode_bidi::{bidi_class, BidiClass::{AL, R}};
    s.chars().any(|c| matches!(bidi_class(c), AL | R))
}

struct Shaped {
    ink: Img,
    cells: Vec<(std::ops::Range<usize>, R, bool)>,
}
thread_local! { static FONTS: RefCell<cosmic_text::FontSystem> = RefCell::new(cosmic_text::FontSystem::new()); }
impl Shaped {
    fn new(text: &str, face: Face, dest: R, fg: C) -> Self {
        use cosmic_text::{Attrs, Buffer, Color, Metrics, Shaping, SwashCache, Wrap};
        let w = dest.w.clamp(1,8192);
        let h = dest.h.clamp(1,128);
        FONTS.with_borrow_mut(|fs| {
            let mut buffer = Buffer::new(fs, Metrics::new(f32::from(face.px), h as f32));
            let mut b = buffer.borrow_with(fs);
            b.set_wrap(Wrap::None);
            b.set_size(None, Some(h as f32));
            b.set_text(text, &Attrs::new(), Shaping::Advanced, None);
            let mut cells = vec![];
            let mut left = 0.;
            let mut k = 1.;
            if let Some(run) = b.layout_runs().next() {
                let natural = run.line_w.max(1.);
                k = (w as f32 / natural).min(1.);
                left = if run.rtl { (w as f32 - natural * k).max(0.) } else { 0. };
                for g in run.glyphs {
                    let x = (left + g.x*k).round() as i32;
                    let end = (left + (g.x+g.w)*k).round() as i32;
                    let rect = R::new(x,0,(end-x).max(1),h).inter(&R::new(0,0,w,h));
                    if !rect.empty() && text.get(g.start..g.end).is_some() {
                        cells.push((g.start..g.end, rect, g.level.is_rtl()));
                    }
                }
            }
            let mut ink = Img {w,h,px:vec![0; (w*h) as usize]};
            b.draw(&mut SwashCache::new(), Color(fg.0), |x,y,dx,dy,color| {
                let x1 = ((left+x as f32*k).floor() as i32).clamp(0,w);
                let x2 = ((left+(x as f32+dx as f32)*k).ceil() as i32).clamp(0,w);
                for yy in y.max(0)..(y+dy as i32).min(h) {
                    for xx in x1..x2 {
                        let p = &mut ink.px[(yy*w+xx) as usize];
                        if color.a() as u32 >= *p>>24 { *p = C(color.0).premul(); }
                    }
                }
            });
            Self { ink, cells }
        })
    }
}
pub(super) fn draw_complex(ui: &mut Ui, dest: R, text: &str, fg:C) -> bool {
    if !needs_shaping(text) { return false; }
    let shaped = Shaped::new(text, crate::font::PX, dest, fg);
    ui.cv.image(&shaped.ink, dest.x, dest.y, 1.);
    true
}
impl Line {
    fn shape(&self, dest:R, fg:C) -> Option<&Shaped> {
        needs_shaping(&self.text).then(|| self.shaped.get_or_init(|| Shaped::new(&self.text,self.face,dest,fg)))
    }
}
struct Layout {
    size: (i32, i32),
    lines: Vec<Line>,
    overflow: bool,
}
/// Widen just the right edge of a last line inside a short, visually uniform stretch of
/// the frozen image. Stop before OCR ink (including a link/badge) or the first pixel at
/// a different level. Textured backgrounds and edge collisions keep the old tight box.
fn clear_right(img: &image::RgbaImage, r: R, guards: &[R]) -> i32 {
    let edge = r.right();
    let mut limit = (edge + (r.h * 10).clamp(12, 180)).min(img.width() as i32);
    if edge >= limit {
        return 0;
    }
    for g in guards {
        if g.right() > edge && g.bottom() > r.y && g.y < r.bottom() {
            limit = limit.min((g.x - 3).max(edge));
        }
    }
    if limit - edge < 8 {
        return 0;
    }
    let mut back = [0u8; 3];
    for c in 0..3 {
        let mut sample: Vec<_> = (r.y..r.bottom())
            .map(|y| img.get_pixel(edge as u32, y as u32)[c])
            .collect();
        sample.sort_unstable();
        back[c] = sample[sample.len() / 2];
    }
    let uniform = |x: i32| {
        (r.y..r.bottom()).all(|y| {
            let p = img.get_pixel(x as u32, y as u32);
            (0..3).all(|c| p[c].abs_diff(back[c]) <= 12)
        })
    };
    let end = (edge..limit).find(|&x| !uniform(x)).unwrap_or(limit);
    (end - edge - 2).max(0)
}

/// Продолжение только под однострочной подписью: полный размер строки, тот же цвет
/// фона, зазор от соседних OCR-блоков/неподвижной рамки. Без размытия в этой области.
fn clear_under(img: &image::RgbaImage, r: R, guards: &[R]) -> Option<R> {
    let extra = R::new(r.x, r.bottom() + 2, r.w, r.h);
    if extra.bottom() + 2 > img.height() as i32
        || extra.right() > img.width() as i32
        || !(24..=512).contains(&extra.w)
        || !(10..=64).contains(&extra.h)
    {
        return None;
    }
    let test = R::new(extra.x, r.bottom(), extra.w, extra.h + 4);
    if guards.iter().any(|g| !g.inter(&test).empty()) {
        return None;
    }
    let bg = img.get_pixel(extra.x as u32, r.bottom() as u32);
    let uniform = |x: i32, y: i32| {
        let p = img.get_pixel(x as u32, y as u32);
        p[3] == 255 && (0..3).all(|c| p[c].abs_diff(bg[c]) <= 10)
    };
    // Сравниваем и левое поле исходной рамки, чтобы не принять чужой однотонный чип за место.
    if bg[3] != 255
        || ![r.y, r.y + r.h / 2, r.bottom() - 1]
            .into_iter()
            .all(|y| uniform(r.x, y))
    {
        return None;
    }
    (test.y..test.bottom())
        .all(|y| (test.x..test.right()).all(|x| uniform(x, y)))
        .then_some(extra)
}

impl Preview {
    pub fn with_scale(img: &image::RgbaImage, spans: &[R], guards: &[R], k: f64) -> Self {
        let size = img.dimensions();
        let extent = R::new(0, 0, size.0 as i32, size.1 as i32);
        let bounds: Vec<_> = spans
            .iter()
            .map(|r| {
                let p = (r.h / 8).clamp(2, 7);
                R::new(r.x - p, r.y - p, r.w + p * 2, r.h + p * 2).inter(&extent)
            })
            .filter(|r| !r.empty())
            .collect();
        let last = bounds.len().saturating_sub(1);
        let runs: Vec<_> = bounds
            .into_iter()
            .enumerate()
            .map(|(i, r)| {
                let w = (r.w as f64 * k).round().max(1.) as u32;
                let h = (r.h as f64 * k).round().max(1.) as u32;
                let small = image::RgbaImage::from_fn(w, h, |x, y| {
                    let sx = r.x as u32 + (u64::from(x) * r.w as u64 / u64::from(w)) as u32;
                    let sy = r.y as u32 + (u64::from(y) * r.h as u64 / u64::from(h)) as u32;
                    *img.get_pixel(sx, sy)
                });
                let blur = image::imageops::fast_blur(&small, (h as f32 * 0.43).clamp(2., 24.));
                let (n, sum) = blur.pixels().step_by(13).fold((0u64, 0u64), |(n, a), p| {
                    (
                        n + 1,
                        a + u64::from(p[0]) * 3 + u64::from(p[1]) * 6 + u64::from(p[2]),
                    )
                });
                let fg = if sum >= n * 1260 {
                    C::hex(0x12141a)
                } else {
                    C::hex(0xf7f9fa)
                };
                Run {
                    bounds: r,
                    spare: if i == last {
                        clear_right(img, r, guards)
                    } else {
                        0
                    },
                    image: crate::icons::from_rgba(&blur),
                    fg,
                }
            })
            .collect();
        let extra = (runs.len() == 1)
            .then(|| {
                let r = &runs[0];
                clear_under(
                    img,
                    R::new(r.bounds.x, r.bounds.y, r.bounds.w + r.spare, r.bounds.h),
                    guards,
                )
            })
            .flatten();
        Self {
            size,
            runs,
            extra,
            layout: RefCell::default(),
        }
    }
    pub fn invalidate(&self) {
        self.layout.take();
    }
    fn lines(&self, f: &mut Fonts, size: (i32, i32), text: &str) -> Layout {
        let tight = self.fit_lines(f, size, text, false);
        if tight.overflow && self.extra.is_some() {
            let folded = self.fit_lines(f, size, text, true);
            if !folded.overflow {
                return folded;
            }
        }
        tight
    }
    fn fit_lines(&self, f: &mut Fonts, size: (i32, i32), text: &str, folded: bool) -> Layout {
        let map =
            |v: i32, from: u32, to: i32| (v as f64 * to as f64 / from.max(1) as f64).round() as i32;
        let project = |r: R| {
            let x = map(r.x, self.size.0, size.0);
            let y = map(r.y, self.size.1, size.1);
            R::new(
                x,
                y,
                map(r.right(), self.size.0, size.0) - x,
                map(r.bottom(), self.size.1, size.1) - y,
            )
        };
        let mut rects: Vec<_> = self
            .runs
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let bounds = project(r.bounds);
                (
                    bounds,
                    project(R::new(
                        r.bounds.x,
                        r.bounds.y,
                        r.bounds.w + r.spare,
                        r.bounds.h,
                    )),
                    i,
                    true,
                )
            })
            .collect();
        if let Some(extra) = self.extra.filter(|_| folded) {
            let r = project(extra);
            rects.push((r, r, 0, false));
        }
        let separate: Vec<_> = text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if rects.len() > 1 && separate.len() == rects.len() {
            for factor in [1.0, 0.87, 0.73] {
                let mut lines = Vec::with_capacity(rects.len());
                for (&(blur, bounds, run, paint_blur), &s) in rects.iter().zip(&separate) {
                    let face =
                        font::px((bounds.h as f32 * 0.92 * factor).round().clamp(10., 44.) as u16);
                    if f.width(face, s) > bounds.w - 4 {
                        break;
                    }
                    lines.push(Line {
                        shaped: Default::default(),
                        face,
                        blur,
                        bounds,
                        text: s.into(),
                        abbreviated: false,
                        run,
                        paint_blur,
                    });
                }
                if lines.len() == rects.len() {
                    return Layout {
                        size,
                        lines,
                        overflow: false,
                    };
                }
            }
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        // Reflow whole translation in OCR reading order; never claim per-line semantic correspondence.
        // Reduce type modestly before falling back to the full, scrollable text.
        let mut last = None;
        for scale in [1.0, 0.87, 0.73] {
            let mut rest = text.as_str();
            let mut lines = Vec::with_capacity(rects.len());
            for &(blur, r, run, paint_blur) in &rects {
                let face = font::px((r.h as f32 * 0.92 * scale).round().clamp(10., 44.) as u16);
                let mut end = 0;
                let mut last_gap = None;
                let mut width = 0;
                for (i, ch) in rest.grapheme_indices(true) {
                    let dx = f.width(face, ch);
                    if width + dx > (r.w - 4).max(0) {
                        break;
                    }
                    width += dx;
                    end = i + ch.len();
                    if ch.chars().all(char::is_whitespace) {
                        last_gap = Some(i);
                    }
                }
                if end < rest.len() && !rest[end..].starts_with(char::is_whitespace) {
                    if let Some(gap) = last_gap.filter(|x| *x > 0) {
                        end = gap;
                    }
                }
                lines.push(Line {
                    shaped: Default::default(),
                    blur,
                    bounds: r,
                    face,
                    text: rest[..end].trim().into(),
                    abbreviated: false,
                    run,
                    paint_blur,
                });
                rest = rest[end..].trim_start();
            }
            let overflow = !rest.is_empty();
            let mut result = Layout {
                size,
                lines,
                overflow,
            };
            if !overflow {
                return result;
            }
            if let Some(line) = result.lines.last_mut() {
                let width = (line.bounds.w - 4).max(1);
                let mut used = f.width(line.face, "…");
                if used <= width {
                    let mut end = 0;
                    for (i, g) in line.text.grapheme_indices(true) {
                        used += f.width(line.face, g);
                        if used > width {
                            break;
                        }
                        end = i + g.len();
                    }
                    line.text.truncate(end);
                    line.text.push('…');
                    line.abbreviated = true;
                }
            }
            last = Some(result);
        }
        last.unwrap()
    }
    /// An overlong result remains available in the separate full-text view.
    pub fn draw(
        &self,
        ui: &mut Ui,
        sel: R,
        text: &str,
        section: usize,
        rows: Option<&mut Vec<selection::Row>>,
    ) -> bool {
        let size = (sel.w, sel.h);
        let mut cache = self.layout.borrow_mut();
        if cache.as_ref().is_none_or(|v| v.size != size) {
            *cache = Some(self.lines(ui.f, size, text));
        }
        let Some(layout) = cache.as_ref() else {
            return false;
        };
        let dest_for = |b: R| R::new(sel.x + b.x + 2, sel.y + b.y, (b.w - 4).max(1), b.h);
        if let Some(rows) = rows {
            for (i, line) in layout.lines.iter().enumerate() {
                if line.text.is_empty() {
                    continue;
                }
                let visible = if line.abbreviated {
                    line.text.strip_suffix('…').unwrap_or(&line.text)
                } else {
                    &line.text
                };
                let dest = dest_for(line.bounds);
                let row = if let Some(s) = line.shape(dest, self.runs[line.run].fg) {
                    selection::Row::shaped(section,i,visible,dest,&s.cells)
                } else {
                    selection::Row::translated(section,i,visible,dest,line.face,ui.f)
                };
                if !row.empty() {
                    rows.push(row);
                }
            }
        }
        {
            ui.cv.push_clip(sel);
            for line in &layout.lines {
                let r = &self.runs[line.run];
                if line.text.is_empty() || !line.paint_blur {
                    continue;
                }
                let b = line.blur;
                let dest = R::new(sel.x + b.x, sel.y + b.y, b.w, b.h);
                if r.image.w == dest.w && r.image.h == dest.h {
                    ui.cv.blit(&r.image, dest.x, dest.y);
                } else {
                    ui.cv.image_scaled(&r.image, dest, 1.);
                }
            }
            for line in &layout.lines {
                let r = &self.runs[line.run];
                if line.text.is_empty() {
                    continue;
                }
                let dest = dest_for(line.bounds);
                ui.cv.push_clip(dest);
                if let Some(shaped) = line.shape(dest, r.fg) {
                    ui.cv.image(&shaped.ink,dest.x,dest.y,1.);
                    ui.cv.pop_clip();
                    continue;
                }
                // One subdued outline keeps mixed wallpaper readable without an opaque plaque.
                let halo = if r.fg.0 & 0xff > 128 {
                    C::hex(0x030609).alpha(0.7)
                } else {
                    C::hex(0xffffff).alpha(0.7)
                };
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    ui.cv.text_in(
                        ui.f,
                        line.face,
                        R::new(dest.x + dx, dest.y + dy, dest.w, dest.h),
                        &line.text,
                        halo,
                    );
                }
                ui.cv.text_in(ui.f, line.face, dest, &line.text, r.fg);
                ui.cv.pop_clip();
            }
            ui.cv.pop_clip();
        }
        layout.overflow
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rtl_ink_and_clusters_come_from_same_shaped_line() {
        let s = "سلام test 12";
        let d = R::new(0,0,180,28);
        let shaped = Shaped::new(s,crate::font::px(20),d,C::hex(0xffffff));
        assert!(shaped.ink.px.iter().any(|v| *v != 0));
        let ranges = &shaped.cells;
        assert!(ranges.iter().any(|v| v.2) && ranges.iter().any(|v| !v.2));
        let start = ranges.iter().find(|c| c.0.start == 0).unwrap();
        let row = selection::Row::shaped(0,0,s,d,ranges);
        let rows = [row];
        let mut pick = selection::Selection::default();
        pick.start(selection::hit(&rows, f64::from(start.1.right()-1),10.,false));
        pick.move_to(selection::hit(&rows,f64::from(start.1.x+1),10.,false));
        assert_eq!(pick.copy(&rows).as_deref(), Some(&s[start.0.clone()]));
    }
    #[test]
    fn text_runway_stops_before_unrecognized_pixels_or_protected_link() {
        let src = image::RgbaImage::from_fn(160, 60, |x, y| {
            let p = if x == 112 && (20..40).contains(&y) {
                97
            } else {
                20
            };
            image::Rgba([p, p, p, 255])
        });
        let r = R::new(18, 20, 40, 20);
        assert!(clear_right(&src, r, &[]) > 35);
        assert!(r.right() + clear_right(&src, r, &[]) < 112);
        let link = R::new(94, 24, 51, 14);
        assert!(r.right() + clear_right(&src, r, &[link]) < 94);
        let v = Preview::with_scale(&src, &[r], &[link], 1.);
        assert_ne!(v.runs[0].spare, 0);
        // Pixel layer still exactly the OCR box + a fixed two-pixel margin.
        assert_eq!(v.runs[0].image.w, r.w + 4);
    }

    #[test]
    fn wraps_one_short_chip_only_in_verified_empty_space_at_both_scales() {
        for k in [1.0, 1.25] {
            let px = |n: i32| (n as f64 * k).round() as i32;
            let source = image::RgbaImage::from_pixel(
                px(200) as u32,
                px(90) as u32,
                image::Rgba([31, 32, 33, 255]),
            );
            let span = R::new(px(17), px(18), px(87), px(15));
            let neighbor = R::new(px(112), px(18), px(30), px(36));
            let goal = "Подарочные подписки";
            let v = Preview::with_scale(&source, &[span], &[neighbor], 1.);
            let mut f = Fonts::new();
            assert!(v.fit_lines(&mut f, (200, 90), goal, false).overflow);
            let got = v.lines(&mut f, (200, 90), goal);
            assert!(!got.overflow);
            assert_eq!(
                got.lines
                    .iter()
                    .map(|l| l.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                goal
            );
            assert!(!got.lines[1].paint_blur);
            assert!(got.lines[1].bounds.right() <= 112);
            let below = R::new(px(20), px(39), px(30), px(12));
            let v = Preview::with_scale(&source, &[span], &[neighbor, below], 1.);
            let got = v.lines(&mut f, (200, 90), goal);
            assert!(got.overflow);
            assert_eq!(got.lines.len(), 1);
        }
    }

    #[test]
    fn overflow_flag_does_not_confuse_original_ellipsis_with_clipping() {
        let clear = image::RgbaImage::from_pixel(120, 60, image::Rgba([42, 42, 42, 255]));
        let p = Preview::with_scale(&clear, &[R::new(8, 10, 90, 16)], &[], 1.);
        let mut f = Fonts::new();
        let got = p.lines(&mut f, (120, 60), "Далее…");
        assert!(!got.overflow);
        assert_eq!(got.lines[0].text, "Далее…");
        assert!(!got.lines[0].abbreviated);
    }

    #[test]
    fn caches_only_locally_blurred_ink_not_the_surroundings() {
        let size = (200, 120);
        let image = image::RgbaImage::from_fn(size.0, size.1, |x, y| {
            let v = if (20..104).contains(&x) && (36..59).contains(&y) && x % 8 < 3 {
                0
            } else {
                240
            };
            image::Rgba([v, v, v, 255])
        });
        let preview = Preview::with_scale(&image, &[R::new(20, 36, 84, 23)], &[], 1.0);
        assert_eq!(preview.runs.len(), 1);
        let run = &preview.runs[0];
        assert!(!run.bounds.contains(11., 11.));
        assert!(run.bounds.contains(21., 40.));
        assert!(run.image.w * run.image.h < (size.0 * size.1 / 4) as i32);
        let ys = (45 - run.bounds.y) * run.image.w;
        let px = |x: i32| (run.image.px[(ys + x - run.bounds.x) as usize] & 255) as i32;
        // Nearby black/white stripe was softened, not replaced by a uniform UI fill.
        assert!((px(40) - px(43)).abs() < 50);
        assert!(px(40) > 15 && px(43) < 235);
        assert_ne!(px(run.bounds.x), px(43));
    }
}
