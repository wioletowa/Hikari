// Векторные цветные глифы (таблица COLR): слои контуров с заливками и градиентами. Так устроен
// новый Noto Color Emoji (COLRv1), Segoe UI Emoji и Twemoji из Mozilla (COLRv0) — картинок PNG,
// как в старом Noto (CBDT), в них нет.

use resvg::tiny_skia::{
    BlendMode, FillRule, Mask, Path, PathBuilder, Pixmap, PixmapPaint, PremultipliedColorU8, Transform,
};
use ttf_parser::colr::{self, ClipBox, ColorStop, CompositeMode, GradientExtend, Paint};
use ttf_parser::{Face, GlyphId, NormalizedCoordinate, RgbaColor};

/// глиф высотой side (от верхнего до нижнего края строки шрифта): ширина и точки ARGB,
/// умноженные на прозрачность. None — цветного глифа в шрифте нет
pub(crate) fn render(data: &[u8], index: u32, gid: u16, side: u32) -> Option<(u32, Vec<u32>)> {
    let face = Face::parse(data, index).ok()?;
    let gid = GlyphId(gid);
    if !face.is_color_glyph(gid) {
        return None;
    }
    // у Segoe UI Emoji рисунок выше строки по hhea — тогда помещается в границы для Windows
    let (wt, wb) = face
        .tables()
        .os2
        .map_or((0, 0), |o| (o.windows_ascender(), o.windows_descender()));
    let (top, bottom) = (face.ascender().max(wt) as f32, face.descender().min(wb) as f32);
    let adv = face.glyph_hor_advance(gid)? as f32;
    if top <= bottom || adv <= 0.0 {
        return None;
    }
    let k = side as f32 / (top - bottom);
    let w = ((adv * k).round() as u32).clamp(1, side * 4);
    let mut p = Painter {
        face: &face,
        path: None,
        ts: vec![Transform::from_row(k, 0.0, 0.0, -k, 0.0, top * k)],
        clips: vec![],
        layers: vec![(Pixmap::new(w, side)?, BlendMode::SourceOver)],
    };
    face.paint_color_glyph(gid, 0, RgbaColor::new(0, 0, 0, 255), &mut p)?;
    while p.layers.len() > 1 {
        colr::Painter::pop_layer(&mut p);
    }
    let px = p.layers.pop()?.0;
    let px = px
        .pixels()
        .iter()
        .map(|c| {
            (c.alpha() as u32) << 24 | (c.red() as u32) << 16 | (c.green() as u32) << 8 | c.blue() as u32
        })
        .collect();
    Some((w, px))
}

struct Painter<'f, 'a> {
    face: &'f Face<'a>,
    /// последний контур, уже в точках картинки
    path: Option<Path>,
    ts: Vec<Transform>,
    clips: Vec<Mask>,
    layers: Vec<(Pixmap, BlendMode)>,
}

struct Outline(PathBuilder);

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Painter<'_, '_> {
    fn now(&self) -> Transform {
        self.ts.last().copied().unwrap_or_default()
    }

    /// маска path внутри прежней обрезки; пустой контур не пропускает ничего
    fn mask(&self, path: Option<&Path>) -> Option<Mask> {
        let (w, h) = (self.layers[0].0.width(), self.layers[0].0.height());
        let Some(path) = path else { return Mask::new(w, h) };
        match self.clips.last() {
            Some(m) => {
                let mut m = m.clone();
                m.intersect_path(path, FillRule::Winding, true, Transform::identity());
                Some(m)
            }
            None => {
                let mut m = Mask::new(w, h)?;
                m.fill_path(path, FillRule::Winding, true, Transform::identity());
                Some(m)
            }
        }
    }

    fn clip(&mut self, path: Option<Path>) {
        if let Some(m) = self.mask(path.as_ref()) {
            self.clips.push(m);
        }
    }
}

impl<'a> colr::Painter<'a> for Painter<'_, 'a> {
    fn outline_glyph(&mut self, gid: GlyphId) {
        let mut b = Outline(PathBuilder::new());
        self.face.outline_glyph(gid, &mut b);
        self.path = b.0.finish().and_then(|p| p.transform(self.now()));
    }

    fn paint(&mut self, paint: Paint<'a>) {
        // COLRv1 красит всю обрезку, COLRv0 — сам контур
        let mask = match self.clips.last() {
            Some(m) => m.clone(),
            None => match self.mask(self.path.as_ref()) {
                Some(m) => m,
                None => return,
            },
        };
        let Some(back) = self.now().invert() else { return };
        let (w, h) = (mask.width(), mask.height());
        let Some(mut img) = Pixmap::new(w, h) else { return };
        let shade = Shade::new(&paint, self.face.variation_coordinates());
        for (i, out) in img.pixels_mut().iter_mut().enumerate() {
            if mask.data()[i] == 0 {
                continue;
            }
            let (x, y) = ((i as u32 % w) as f32 + 0.5, (i as u32 / w) as f32 + 0.5);
            let (x, y) = (
                back.sx * x + back.kx * y + back.tx,
                back.ky * x + back.sy * y + back.ty,
            );
            if let Some(c) = shade.at(x, y) {
                *out = c;
            }
        }
        if let Some((l, _)) = self.layers.last_mut() {
            l.draw_pixmap(0, 0, img.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&mask));
        }
    }

    fn push_clip(&mut self) {
        let p = self.path.clone();
        self.clip(p);
    }

    fn push_clip_box(&mut self, b: ClipBox) {
        let mut p = PathBuilder::new();
        p.move_to(b.x_min, b.y_min);
        p.line_to(b.x_max, b.y_min);
        p.line_to(b.x_max, b.y_max);
        p.line_to(b.x_min, b.y_max);
        p.close();
        let p = p.finish().and_then(|p| p.transform(self.now()));
        self.clip(p);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        let (w, h) = (self.layers[0].0.width(), self.layers[0].0.height());
        if let Some(p) = Pixmap::new(w, h) {
            self.layers.push((p, blend(mode)));
        }
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        let Some((top, blend_mode)) = self.layers.pop() else { return };
        if let Some((l, _)) = self.layers.last_mut() {
            let paint = PixmapPaint { blend_mode, ..PixmapPaint::default() };
            l.draw_pixmap(0, 0, top.as_ref(), &paint, Transform::identity(), None);
        }
    }

    fn push_transform(&mut self, t: ttf_parser::Transform) {
        let t = Transform::from_row(t.a, t.b, t.c, t.d, t.e, t.f);
        self.ts.push(self.now().pre_concat(t));
    }

    fn pop_transform(&mut self) {
        self.ts.pop();
    }
}

fn blend(m: CompositeMode) -> BlendMode {
    use CompositeMode as M;
    match m {
        M::Clear => BlendMode::Clear,
        M::Source => BlendMode::Source,
        M::Destination => BlendMode::Destination,
        M::SourceOver => BlendMode::SourceOver,
        M::DestinationOver => BlendMode::DestinationOver,
        M::SourceIn => BlendMode::SourceIn,
        M::DestinationIn => BlendMode::DestinationIn,
        M::SourceOut => BlendMode::SourceOut,
        M::DestinationOut => BlendMode::DestinationOut,
        M::SourceAtop => BlendMode::SourceAtop,
        M::DestinationAtop => BlendMode::DestinationAtop,
        M::Xor => BlendMode::Xor,
        M::Plus => BlendMode::Plus,
        M::Screen => BlendMode::Screen,
        M::Overlay => BlendMode::Overlay,
        M::Darken => BlendMode::Darken,
        M::Lighten => BlendMode::Lighten,
        M::ColorDodge => BlendMode::ColorDodge,
        M::ColorBurn => BlendMode::ColorBurn,
        M::HardLight => BlendMode::HardLight,
        M::SoftLight => BlendMode::SoftLight,
        M::Difference => BlendMode::Difference,
        M::Exclusion => BlendMode::Exclusion,
        M::Multiply => BlendMode::Multiply,
        M::Hue => BlendMode::Hue,
        M::Saturation => BlendMode::Saturation,
        M::Color => BlendMode::Color,
        M::Luminosity => BlendMode::Luminosity,
    }
}

/// заливка: цвет в точке шрифтовых координат. Свои градиенты, а не tiny-skia: там нет кругового
/// (sweep) и радиального с внутренним радиусом
struct Shade {
    kind: Kind,
    stops: Vec<ColorStop>,
    extend: GradientExtend,
}

enum Kind {
    Solid(RgbaColor),
    /// начало и вектор, вдоль которого идёт цвет
    Linear([f32; 2], [f32; 2]),
    /// центр, радиус, сдвиг центра, рост радиуса
    Radial([f32; 2], f32, [f32; 2], f32),
    /// центр, начальный и конечный угол в градусах
    Sweep([f32; 2], f32, f32),
}

impl Shade {
    fn new(p: &Paint, coords: &[NormalizedCoordinate]) -> Shade {
        let (kind, mut stops, extend) = match p {
            Paint::Solid(c) => (Kind::Solid(*c), vec![], GradientExtend::Pad),
            Paint::LinearGradient(g) => {
                // p2 поворачивает градиент: цвет идёт поперёк p0–p2
                let (dx, dy) = (g.x1 - g.x0, g.y1 - g.y0);
                let (nx, ny) = (g.y2 - g.y0, -(g.x2 - g.x0));
                let nn = nx * nx + ny * ny;
                let d = if nn > 0.0 {
                    let k = (dx * nx + dy * ny) / nn;
                    [nx * k, ny * k]
                } else {
                    [dx, dy]
                };
                (Kind::Linear([g.x0, g.y0], d), g.stops(0, coords).collect(), g.extend)
            }
            Paint::RadialGradient(g) => (
                Kind::Radial([g.x0, g.y0], g.r0, [g.x1 - g.x0, g.y1 - g.y0], g.r1 - g.r0),
                g.stops(0, coords).collect(),
                g.extend,
            ),
            // углы в шрифте — доли от 180° со сдвигом на −1
            Paint::SweepGradient(g) => (
                Kind::Sweep(
                    [g.center_x, g.center_y],
                    (g.start_angle + 1.0) * 180.0,
                    (g.end_angle + 1.0) * 180.0,
                ),
                g.stops(0, coords).collect::<Vec<_>>(),
                g.extend,
            ),
        };
        stops.sort_by(|a, b| a.stop_offset.total_cmp(&b.stop_offset));
        Shade { kind, stops, extend }
    }

    fn at(&self, x: f32, y: f32) -> Option<PremultipliedColorU8> {
        let t = match &self.kind {
            Kind::Solid(c) => return Some(premul([c.red, c.green, c.blue, c.alpha].map(|v| v as f32))),
            Kind::Linear(o, d) => {
                let dd = d[0] * d[0] + d[1] * d[1];
                if dd <= 0.0 {
                    return None;
                }
                ((x - o[0]) * d[0] + (y - o[1]) * d[1]) / dd
            }
            Kind::Radial(c, r0, d, dr) => {
                // наибольшее t, при котором точка лежит на круге с центром c+t·d и радиусом r0+t·dr ≥ 0
                let (px, py) = (x - c[0], y - c[1]);
                let a = d[0] * d[0] + d[1] * d[1] - dr * dr;
                let b = px * d[0] + py * d[1] + r0 * dr;
                let cc = px * px + py * py - r0 * r0;
                let ok = |t: f32| t.is_finite() && r0 + t * dr >= 0.0;
                if a.abs() < 1e-6 {
                    Some(cc / (2.0 * b)).filter(|t| ok(*t))?
                } else {
                    let q = b * b - a * cc;
                    if q < 0.0 {
                        return None;
                    }
                    let (t1, t2) = ((b + q.sqrt()) / a, (b - q.sqrt()) / a);
                    [t1.max(t2), t1.min(t2)].into_iter().find(|t| ok(*t))?
                }
            }
            Kind::Sweep(c, a0, a1) => {
                if a1 == a0 {
                    return None;
                }
                let a = (y - c[1]).atan2(x - c[0]).to_degrees().rem_euclid(360.0);
                (a - a0) / (a1 - a0)
            }
        };
        self.color(t)
    }

    fn color(&self, t: f32) -> Option<PremultipliedColorU8> {
        let (first, last) = (self.stops.first()?, self.stops.last()?);
        let (lo, len) = (first.stop_offset, last.stop_offset - first.stop_offset);
        let t = match self.extend {
            _ if len <= 0.0 => t,
            GradientExtend::Pad => t,
            GradientExtend::Repeat => lo + (t - lo).rem_euclid(len),
            GradientExtend::Reflect => {
                let v = (t - lo).rem_euclid(2.0 * len);
                lo + if v > len { 2.0 * len - v } else { v }
            }
        };
        let rgba = |s: &ColorStop| [s.color.red, s.color.green, s.color.blue, s.color.alpha].map(|v| v as f32);
        let i = self.stops.partition_point(|s| s.stop_offset <= t);
        if i == 0 {
            return Some(premul(rgba(first)));
        }
        let Some(b) = self.stops.get(i) else { return Some(premul(rgba(last))) };
        let a = &self.stops[i - 1];
        let k = (t - a.stop_offset) / (b.stop_offset - a.stop_offset);
        let (ca, cb) = (rgba(a), rgba(b));
        Some(premul(std::array::from_fn(|j| ca[j] + (cb[j] - ca[j]) * k)))
    }
}

fn premul(c: [f32; 4]) -> PremultipliedColorU8 {
    let a = c[3].round().clamp(0.0, 255.0);
    let m = |v: f32| (v * a / 255.0).round().clamp(0.0, a) as u8;
    PremultipliedColorU8::from_rgba(m(c[0]), m(c[1]), m(c[2]), a as u8)
        .unwrap_or(PremultipliedColorU8::TRANSPARENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shade(kind: Kind, extend: GradientExtend) -> Shade {
        let stop = |stop_offset, v| ColorStop { stop_offset, color: RgbaColor::new(v, v, v, 255) };
        Shade { kind, stops: vec![stop(0.0, 0), stop(1.0, 200)], extend }
    }

    #[test]
    fn gradients_follow_the_spec() {
        let red = |s: &Shade, x, y| s.at(x, y).map(|c| c.red());
        let l = shade(Kind::Linear([0.0, 0.0], [10.0, 0.0]), GradientExtend::Pad);
        assert_eq!((red(&l, 5.0, 3.0), red(&l, -4.0, 0.0), red(&l, 40.0, 0.0)), (Some(100), Some(0), Some(200)));
        let l = shade(Kind::Linear([0.0, 0.0], [10.0, 0.0]), GradientExtend::Reflect);
        assert_eq!(red(&l, 15.0, 0.0), Some(100));
        // внутренний радиус 2, внешний 12
        let r = shade(Kind::Radial([0.0, 0.0], 2.0, [0.0, 0.0], 10.0), GradientExtend::Pad);
        assert_eq!((red(&r, 7.0, 0.0), red(&r, 1.0, 0.0), red(&r, 0.0, 50.0)), (Some(100), Some(0), Some(200)));
        let s = shade(Kind::Sweep([0.0, 0.0], 0.0, 360.0), GradientExtend::Pad);
        assert_eq!(red(&s, -1.0, 0.0), Some(100));
    }
}
