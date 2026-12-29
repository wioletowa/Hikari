//! Выбирает только цвет заливки. Ни тени, ни контура, ни подложки.
//! Цвет в настройках и поверхность маски обоев не меняются.
use crate::font::{Face, Fonts};
use crate::gfx::{over, Img, C, R};
use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::OnceLock;

type Samples = Vec<(usize, i32, i32)>;
const GROUPS: usize = 6;
const MAX_DELTA: u8 = 27;

#[derive(Clone, Copy, Hash)]
struct Basis {
    screen: (i32, i32),
    origin: (i32, i32),
    wall: u64,
    subject: Option<u64>,
    fallback: u32,
    palette: [u32; 4],
    font: u64,
}

#[derive(Default)]
pub(crate) struct Cache {
    digits: Cell<Option<Entry>>,
    footer: Cell<Option<Entry>>,
}

#[derive(Clone, Copy)]
struct Entry {
    basis: u64,
    shape: u64,
    color: C,
}

pub(crate) struct Source<'a> {
    wall: &'a Img,
    subject: Option<&'a Img>,
    basis: Basis,
    cache: &'a Cache,
}

impl<'a> Source<'a> {
    pub(crate) fn for_widget(
        st: &'a crate::app::State,
        w: &crate::config::Widget,
        screen: (i32, i32),
        origin: (i32, i32),
        behind: bool,
        cache: &'a Cache,
    ) -> Option<Self> {
        if !crate::widgets::local_clock_contrast(w, st.set.widget_contrast)
            || (st.editing
                && st
                    .widget_frames
                    .get(&w.id)
                    .is_some_and(|(o, _)| o == &st.widget_edit_out))
        {
            return None;
        }
        let air = st.air.values().next().filter(|_| st.set.wall_air);
        let wall = air.map(|a| &*a.still).or(st.wall.as_deref())?;
        let subject = if behind && crate::wallobj::on(st) {
            st.wallobj.img.as_deref().map(|img| (img, st.cut.job))
        } else {
            None
        };
        let s = &st.set;
        let theme = |light| {
            crate::theme::Theme::new(s.accent_rgb(), s.tint, s.glass_v(), s.lift, s.inner, light)
                .with_accent2(s.accent2_rgb())
                .apply()
        };
        let dark = theme(false);
        let light = theme(true);
        // Обычные цвета текста, а не белый/чёрный text_hi.
        let palette = [dark.text, light.text, dark.text_dim, light.text_dim].map(|c| c.0);
        let mut out = Self::new(
            wall,
            subject,
            screen,
            origin,
            st.wall_stamp,
            st.t.bg.0,
            palette,
            cache,
        );
        let mut font = DefaultHasher::new();
        (&s.font_widgets, &s.font_shell, s.font_size).hash(&mut font);
        out.basis.font = font.finish();
        Some(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        wall: &'a Img,
        subject: Option<(&'a Img, u64)>,
        screen: (i32, i32),
        origin: (i32, i32),
        stamp: u64,
        fallback: u32,
        palette: [u32; 4],
        cache: &'a Cache,
    ) -> Self {
        Self {
            wall,
            subject: subject.map(|(img, _)| img),
            basis: Basis {
                screen,
                origin,
                wall: stamp,
                subject: subject.map(|(_, revision)| revision),
                fallback,
                palette,
                font: 0,
            },
            cache,
        }
    }

    fn backdrop(&self, x: i32, y: i32) -> Option<f32> {
        let p = (x + self.basis.origin.0, y + self.basis.origin.1);
        let (w, h) = self.basis.screen;
        if p.0 < 0 || p.1 < 0 || p.0 >= w || p.1 >= h {
            return None;
        }
        if self
            .subject
            .and_then(|m| cover_pixel(m, self.basis.screen, p))
            .is_some_and(|p| p >> 24 >= 160)
        {
            return None;
        }
        let p = cover_pixel(self.wall, self.basis.screen, p)
            .map_or(self.basis.fallback, |p| over(self.basis.fallback, p));
        Some(lum(p))
    }

    pub(crate) fn digits(
        &self,
        ink: C,
        frame: R,
        hm: [u32; 2],
        step: i32,
        points: impl FnOnce() -> Samples,
    ) -> C {
        self.pick(false, ink, (rect(frame), hm, step), points)
    }

    pub(crate) fn footer(&self, f: &mut Fonts, face: Face, r: R, text: &str, ink: C) -> C {
        self.pick(true, ink, (rect(r), face, text), || {
            text_points(f, face, r, text)
        })
    }

    fn pick(&self, footer: bool, ink: C, shape: impl Hash, points: impl FnOnce() -> Samples) -> C {
        if ink.a() != 255 {
            return ink;
        }
        let mut h = DefaultHasher::new();
        self.basis.hash(&mut h);
        ink.0.hash(&mut h);
        let basis = h.finish();
        let mut h = DefaultHasher::new();
        shape.hash(&mut h);
        let shape = h.finish();
        let slot = if footer {
            &self.cache.footer
        } else {
            &self.cache.digits
        };
        let last = slot.get().filter(|old| old.basis == basis);
        if let Some(entry) = last.filter(|old| old.shape == shape) {
            return entry.color;
        }
        let mut samples = Groups::default();
        for (i, x, y) in points() {
            if let Some(l) = self.backdrop(x, y) {
                if let Some(g) = samples.0.get_mut(i) {
                    g.push(l);
                }
            }
        }
        let color = choose(
            ink,
            &samples,
            self.basis.palette,
            footer,
            last.map(|entry| entry.color),
        );
        slot.set(Some(Entry {
            basis,
            shape,
            color,
        }));
        color
    }
}

fn rect(r: R) -> (i32, i32, i32, i32) {
    (r.x, r.y, r.w, r.h)
}

/// То же целочисленное округление, что в hikari_px::face::cover / Canvas::image_fast.
fn cover_pixel(img: &Img, (w, h): (i32, i32), (x, y): (i32, i32)) -> Option<u32> {
    if img.w <= 0 || img.h <= 0 || w <= 0 || h <= 0 {
        return None;
    }
    let k = (w as f32 / img.w as f32).max(h as f32 / img.h as f32);
    let dw = (img.w as f32 * k).ceil() as i32;
    let dh = (img.h as f32 * k).ceil() as i32;
    let (a, b) = (x - (w - dw) / 2, y - (h - dh) / 2);
    if a < 0 || a >= dw || b < 0 || b >= dh {
        return None;
    }
    let ix = (i64::from(a) * i64::from(img.w) / i64::from(dw)) as usize;
    let iy = (i64::from(b) * i64::from(img.h) / i64::from(dh)) as usize;
    img.px.get(iy * img.w as usize + ix).copied()
}

fn text_points(f: &mut Fonts, face: Face, r: R, text: &str) -> Samples {
    if r.empty() || f.width(face, text) > r.w {
        // Не оцениваем обрезанную/элидированную строку по несуществующим буквам.
        return vec![];
    }
    let Some((lo, w)) = f.ink(face, text) else {
        return vec![];
    };
    let mut x = r.x + (r.w - w) / 2 - lo;
    let y = r.y + (r.h - f.line(face)) / 2 + f.ascent(face);
    let mut p = Vec::new();
    for ch in text.chars().take(64) {
        let Some(g) = f.glyph(face, ch) else {
            continue;
        };
        let group = (3 * (x - r.x) / r.w.max(1)).clamp(0, 2) as usize;
        let stride = (g.w * g.h / 25).max(1) as usize;
        for i in (0..g.cov.len()).step_by(stride) {
            if g.cov[i] >= 180 {
                let (px, py) = (x + g.left + i as i32 % g.w, y + g.top + i as i32 / g.w);
                if px >= r.x && px < r.right() && py >= r.y && py < r.bottom() {
                    p.push((group, px, py));
                }
            }
        }
        x += g.adv;
    }
    p
}

#[derive(Default)]
struct Groups([Vec<f32>; GROUPS]);

#[derive(Clone, Copy, Debug)]
struct Score {
    worst: f32,
    visible: f32,
    loss: f32,
    groups: usize,
}

impl Score {
    fn passes(self) -> bool {
        self.worst >= 0.79 && self.visible >= 0.89
    }
    fn quality(self) -> f32 {
        0.55 * self.worst + 0.45 * self.visible - 0.25 * self.loss
    }
}

fn score(color: C, s: &Groups, target: f32) -> Score {
    let l = lum(color.0);
    let mut out = Score {
        worst: 1.,
        visible: 0.,
        loss: 0.,
        groups: 0,
    };
    for group in s.0.iter().filter(|g| g.len() >= 4) {
        let mut pass = 0;
        let mut loss = 0.;
        for &bg in group {
            let ratio = (l.max(bg) + 0.05) / (l.min(bg) + 0.05);
            pass += usize::from(ratio >= target);
            loss += (1.0 - ratio / target).max(0.).powi(2);
        }
        let v = pass as f32 / group.len() as f32;
        out.worst = out.worst.min(v);
        out.visible += v;
        out.loss += loss / group.len() as f32;
        out.groups += 1;
    }
    out.visible /= out.groups.max(1) as f32;
    out.loss /= out.groups.max(1) as f32;
    out
}

fn choose(ink: C, s: &Groups, palette: [u32; 4], caption: bool, previous: Option<C>) -> C {
    let target = if caption { 4.5 } else { 3.0 };
    let raw = score(ink, s, target);
    // Гистерезис на соседних значениях времени; при новых обоях/месте сбрасывается.
    let was_adjusted = previous.is_some_and(|c| c != ink);
    if raw.groups == 0 || raw.passes() && (!was_adjusted || score(ink, s, target + 0.13).passes()) {
        return ink;
    }
    let mut best = (raw.quality(), ink);
    let wanted = to_lab(ink.0);
    for n in 1..=if caption { 10 } else { MAX_DELTA } {
        for d in [-(n as f32) / 100., n as f32 / 100.] {
            let l = wanted[0] + d;
            if !(0.18..=0.93).contains(&l) {
                continue;
            }
            for c in [1.0, 0.96, 0.92, 0.88, 0.84] {
                if let Some(p) = from_lab([l, wanted[1] * c, wanted[2] * c]) {
                    let p = C::hex(p);
                    let a = score(p, s, target);
                    if a.passes() {
                        return p;
                    }
                    if a.quality() > best.0 {
                        best = (a.quality(), p);
                    }
                    break;
                }
            }
        }
    }
    let mut fallback = None::<(f32, C)>;
    for color in palette {
        let c = C::hex(color & 0x00ffffff);
        // Не превращаем цветные часы в чисто белые даже на самом тёмном фоне.
        let s = score(c, s, target);
        if s.passes() && fallback.is_none_or(|(q, _)| s.quality() > q) {
            fallback = Some((s.quality(), c));
        }
        if s.quality() > best.0 + 0.06 {
            best = (s.quality(), c);
        }
    }
    if let Some((_, c)) = fallback {
        return c;
    }
    if !caption && best.0 < raw.quality() + 0.12 {
        return ink;
    }
    if caption && best.0 < raw.quality() + 0.08 {
        return ink;
    }
    best.1
}

fn lin(x: usize) -> f32 {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    })[x]
}
fn lum(x: u32) -> f32 {
    0.2126 * lin((x >> 16 & 255) as usize)
        + 0.7152 * lin((x >> 8 & 255) as usize)
        + 0.0722 * lin((x & 255) as usize)
}

// OKLab: двигаем светлоту, не меняя цветовой тон. Снижение хромы допустимо
// только небольшое и только когда исходная хрома не помещается в gamut sRGB.
fn to_lab(c: u32) -> [f32; 3] {
    let (r, g, b) = (
        lin((c >> 16 & 255) as usize),
        lin((c >> 8 & 255) as usize),
        lin((c & 255) as usize),
    );
    let l = (0.41222147 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}
fn from_lab([l, a, b]: [f32; 3]) -> Option<u32> {
    let l3 = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
    let m = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
    let s3 = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
    let r = 4.0767417 * l3 - 3.3077116 * m + 0.23096994 * s3;
    let g = -1.268438 * l3 + 2.6097574 * m - 0.3413194 * s3;
    let b = -0.0041960863 * l3 - 0.7034186 * m + 1.7076147 * s3;
    if [r, g, b]
        .iter()
        .any(|&v| !(-0.00001..=1.00001).contains(&v))
    {
        return None;
    }
    let encode = |v: f32| {
        let v = v.clamp(0., 1.);
        ((if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }) * 255.)
            .round() as u32
    };
    Some(encode(r) << 16 | encode(g) << 8 | encode(b))
}

#[cfg(test)]
mod tests;
