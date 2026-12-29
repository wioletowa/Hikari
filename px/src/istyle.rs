// стили значков программ в духе Dux Icons (идея, не код): плитка-скруглённый квадрат и на ней
// рисунок программы — в своих цветах (color), в двух тонах своей плитки (tinted), одним знаком
// в цвет акцента (themed), на нейтральной серой плитке (mono), на полупрозрачном стекле (glass)
// или в своих цветах на нейтральной плитке с кольцом цвета программы (ring)
use crate::gfx::Img;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// как в теме значков, без плитки
    Orig,
    Color,
    Tinted,
    Themed,
    Mono,
    Glass,
    Ring,
}

impl Style {
    pub fn from_id(s: &str) -> Style {
        match s {
            "color" => Style::Color,
            "tinted" => Style::Tinted,
            "themed" => Style::Themed,
            "mono" => Style::Mono,
            "glass" => Style::Glass,
            "ring" => Style::Ring,
            _ => Style::Orig,
        }
    }
    pub const IDS: [&'static str; 7] =
        ["orig", "color", "tinted", "themed", "mono", "glass", "ring"];
    /// нужен ли одноцветный знак (символьный значок темы лучше вырезки)
    pub fn glyph(self) -> bool {
        matches!(self, Style::Themed | Style::Mono | Style::Glass)
    }
}

type Px = [f32; 4]; // r g b a, 0..1, без предумножения

fn unpack(p: u32) -> Px {
    let a = (p >> 24) as f32 / 255.0;
    if a <= 0.0 {
        return [0.0; 4];
    }
    let c = |s: u32| (((p >> s) & 255) as f32 / 255.0 / a).min(1.0);
    [c(16), c(8), c(0), a]
}

fn pack(p: Px) -> u32 {
    let a = p[3].clamp(0.0, 1.0);
    let c = |v: f32| ((v.clamp(0.0, 1.0) * a * 255.0).round() as u32).min(255);
    ((a * 255.0).round() as u32) << 24 | c(p[0]) << 16 | c(p[1]) << 8 | c(p[2])
}

fn rgb(h: u32) -> [f32; 3] {
    [
        ((h >> 16) & 255) as f32 / 255.0,
        ((h >> 8) & 255) as f32 / 255.0,
        (h & 255) as f32 / 255.0,
    ]
}

fn lum(c: &[f32]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn to_hsl(c: [f32; 3]) -> [f32; 3] {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let l = (mx + mn) / 2.0;
    if mx - mn < 1e-4 {
        return [0.0, 0.0, l];
    }
    let d = mx - mn;
    let s = if l > 0.5 {
        d / (2.0 - mx - mn)
    } else {
        d / (mx + mn)
    };
    let h = if mx == c[0] {
        (c[1] - c[2]) / d + if c[1] < c[2] { 6.0 } else { 0.0 }
    } else if mx == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    [h / 6.0, s, l]
}

pub fn from_hsl([h, s, l]: [f32; 3]) -> [f32; 3] {
    if s <= 0.0 {
        return [l; 3];
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0)]
}

/// покрытие плитки (суперэллипс n=5, «сквиркл») в точке, 4×4 подвыборки; inset — отступ в px
fn tile_cov(x: i32, y: i32, size: f32, inset: f32) -> f32 {
    let r = size / 2.0 - inset;
    if r <= 0.0 {
        return 0.0;
    }
    let mut n = 0;
    for sy in 0..4 {
        for sx in 0..4 {
            let px = (x as f32 + (sx as f32 + 0.5) / 4.0 - size / 2.0) / r;
            let py = (y as f32 + (sy as f32 + 0.5) / 4.0 - size / 2.0) / r;
            if px.abs().powi(5) + py.abs().powi(5) <= 1.0 {
                n += 1;
            }
        }
    }
    n as f32 / 16.0
}

/// цвет «подложки» рисунка (Edge Match): если у значка своя ровная плитка — её цвет. Пробы по
/// кольцу на 18% от края: почти все непрозрачны и близки по цвету — это плитка
fn plate(src: &Img) -> Option<[f32; 3]> {
    let (w, h) = (src.w as f32, src.h as f32);
    let mut s = Vec::new();
    for i in 0..32 {
        let t = i as f32 / 32.0 * std::f32::consts::TAU;
        let (x, y) = (w / 2.0 + t.cos() * w * 0.32, h / 2.0 + t.sin() * h * 0.32);
        // и по углам ближе к краю — квадратные плитки
        let p = unpack(src.px[(y as i32 * src.w + x as i32) as usize]);
        s.push(p);
    }
    let opaque: Vec<&Px> = s.iter().filter(|p| p[3] > 0.9).collect();
    if opaque.len() < 26 {
        return None;
    }
    let mut avg = [0.0f32; 3];
    for p in &opaque {
        for i in 0..3 {
            avg[i] += p[i] / opaque.len() as f32;
        }
    }
    let close = opaque
        .iter()
        .filter(|p| (0..3).map(|i| (p[i] - avg[i]).abs()).sum::<f32>() < 0.18)
        .count();
    (close * 10 >= opaque.len() * 7).then_some(avg)
}

/// главный цвет рисунка: средний по насыщенным непрозрачным пикселям (взвешено насыщенностью)
pub fn dominant(src: &Img) -> [f32; 3] {
    let (mut acc, mut wsum) = ([0.0f32; 3], 0.0f32);
    let (mut all, mut n) = ([0.0f32; 3], 0.0f32);
    for &p in &src.px {
        let c = unpack(p);
        if c[3] < 0.5 {
            continue;
        }
        let hsl = to_hsl([c[0], c[1], c[2]]);
        let w = hsl[1] * (1.0 - (hsl[2] - 0.5).abs() * 2.0) + 0.01;
        for i in 0..3 {
            acc[i] += c[i] * w;
            all[i] += c[i];
        }
        wsum += w;
        n += 1.0;
    }
    if wsum > n * 0.08 && wsum > 0.0 {
        acc.map(|v| v / wsum)
    } else if n > 0.0 {
        all.map(|v| v / n)
    } else {
        [0.5; 3]
    }
}

/// одноцветный знак из цветного значка: альфа-маска. Своя плитка — убрать её (знак — что
/// отличается от плитки); смесь светлого и тёмного — меньшая часть вырезается, чтобы
/// сквозь неё было видно плитку (как в Dux Icons)
fn glyph_mask(src: &Img) -> Vec<f32> {
    let px: Vec<Px> = src.px.iter().map(|&p| unpack(p)).collect();
    if let Some(pl) = plate(src) {
        let m: Vec<f32> = px
            .iter()
            .map(|p| {
                let d = (0..3).map(|i| (p[i] - pl[i]).abs()).fold(0.0, f32::max);
                p[3] * ((d - 0.12) / 0.2).clamp(0.0, 1.0)
            })
            .collect();
        if m.iter().sum::<f32>() > px.len() as f32 * 0.02 {
            return m;
        }
    }
    // светлое против тёмного: порог — средняя яркость
    let (mut s, mut n) = (0.0, 0.0);
    for p in &px {
        s += lum(p) * p[3];
        n += p[3];
    }
    let mid = if n > 0.0 { s / n } else { 0.5 };
    let (mut light, mut dark) = (0.0, 0.0);
    for p in &px {
        if lum(p) >= mid {
            light += p[3];
        } else {
            dark += p[3];
        }
    }
    let small = light.min(dark) / n.max(1.0);
    // меньшая часть заметна, но не половина — вырезать; иначе знак — силуэт
    if (0.08..0.45).contains(&small) {
        let cut_light = light < dark;
        px.iter()
            .map(|p| {
                let k = ((lum(p) - mid) / 0.08).clamp(-1.0, 1.0) * 0.5 + 0.5;
                p[3] * if cut_light { 1.0 - k } else { k }
            })
            .collect()
    } else {
        px.iter().map(|p| p[3]).collect()
    }
}

/// маска вышла пятном: не вырезано почти ничего, а внутри значка есть и светлое, и тёмное
fn blob(src: &Img, mask: &[f32]) -> bool {
    let (mut all, mut kept, mut sum, mut sq, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for (&p, &m) in src.px.iter().zip(mask) {
        let p = unpack(p);
        all += p[3];
        kept += p[3].min(m);
        if p[3] > 0.9 {
            let l = lum(&p);
            (sum, sq, n) = (sum + l, sq + l * l, n + 1.0);
        }
    }
    n > 0.0 && kept > all * 0.85 && sq / n - (sum / n).powi(2) > 0.18 * 0.18
}

/// знак в полутонах вместо пятна: яркость исходника задаёт плотность знака. Тёмная плитка самого
/// значка убирается; в светлой теме знак тёмный, поэтому плотнее тёмные места
fn tone_mask(src: &Img, light: bool) -> Vec<f32> {
    let px: Vec<Px> = src.px.iter().map(|&p| unpack(p)).collect();
    let mut v: Vec<f32> = px.iter().filter(|p| p[3] > 0.9).map(|p| lum(p)).collect();
    v.sort_by(f32::total_cmp);
    let mut bins = [0usize; 16];
    for l in &v {
        bins[((l * 16.0) as usize).min(15)] += 1;
    }
    let top = (0..16).max_by_key(|&i| bins[i]).unwrap_or(0);
    let bg = (top as f32 + 0.5) / 16.0;
    // плитка — только серая: цветной тёмный кусок рисунка убирать нельзя
    let grey = px.iter().filter(|p| p[3] > 0.9 && (lum(&p[..]) * 16.0) as usize == top);
    let grey = grey.filter(|p| p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]) < 0.1);
    let plated = bins[top] * 10 > v.len() * 3 && bg < 0.35 && grey.count() * 2 > bins[top];
    let at = |k: usize| v.get(v.len().saturating_sub(1) * k / 100).copied().unwrap_or(0.0);
    let lo = if plated { bg + 0.12 } else { at(2) };
    let span = (at(98) - lo).max(0.1);
    px.iter()
        .map(|p| {
            let t = ((lum(p) - lo) / span).clamp(0.0, 1.0);
            let t = if plated {
                t
            } else {
                0.25 + 0.75 * (if light { 1.0 - t } else { t }).powf(1.3)
            };
            p[3] * t
        })
        .collect()
}

/// вписать картинку (size_src) в квадрат dst с центром, билинейно; None за пределами
fn sample(src: &Img, x: f32, y: f32) -> Px {
    let (x, y) = (x - 0.5, y - 0.5);
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let get = |xx: i32, yy: i32| -> [f32; 4] {
        if xx < 0 || yy < 0 || xx >= src.w || yy >= src.h {
            return [0.0; 4];
        }
        // предумноженные — для честной интерполяции
        let p = src.px[(yy * src.w + xx) as usize];
        [
            ((p >> 16) & 255) as f32,
            ((p >> 8) & 255) as f32,
            (p & 255) as f32,
            (p >> 24) as f32,
        ]
    };
    let (a, b, c, d) = (
        get(x0, y0),
        get(x0 + 1, y0),
        get(x0, y0 + 1),
        get(x0 + 1, y0 + 1),
    );
    let mut o = [0.0f32; 4];
    for i in 0..4 {
        o[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
    }
    let al = o[3] / 255.0;
    if al <= 0.001 {
        return [0.0; 4];
    }
    [o[0] / 255.0 / al, o[1] / 255.0 / al, o[2] / 255.0 / al, al]
}

fn over(dst: Px, src: Px) -> Px {
    let a = src[3] + dst[3] * (1.0 - src[3]);
    if a <= 0.0 {
        return [0.0; 4];
    }
    let c = |i: usize| (src[i] * src[3] + dst[i] * dst[3] * (1.0 - src[3])) / a;
    [c(0), c(1), c(2), a]
}

/// значок программы в стиле. src — исходник (как правило крупнее size); sym — символьный
/// значок программы из темы, если есть (для знаковых стилей лучше вырезки); accent — акцент
/// темы, light — светлая тема
pub fn stylize(
    src: &Img,
    sym: Option<&Img>,
    size: i32,
    style: Style,
    accent: u32,
    light: bool,
) -> Img {
    let n = size.max(1);
    let sz = n as f32;
    let pl = plate(src);
    let dom = dominant(src);
    let acc = rgb(accent);
    // плитка, рисунок и его масштаб по стилю
    let inset = (sz * 0.04).max(0.5);
    let ring = matches!(style, Style::Ring);
    let ring_w = (sz * 0.07).max(1.5);
    // рисунок занимает долю плитки: знак меньше, цветной — с полями, если у него нет своей плитки
    let art_k = match style {
        Style::Color if pl.is_some() => 0.92,
        Style::Color | Style::Tinted => 0.72,
        Style::Ring => {
            if pl.is_some() {
                0.74
            } else {
                0.62
            }
        }
        _ => 0.52,
    };
    let (dark_tone, light_tone) = {
        let h = to_hsl(pl.unwrap_or(dom));
        let hd = to_hsl(dom);
        let hue = if hd[1] > 0.15 { hd[0] } else { h[0] };
        let sat = hd[1].max(h[1]).clamp(0.0, 0.6);
        (
            from_hsl([hue, sat, 0.2]),
            from_hsl([hue, (sat + 0.1).min(0.7), 0.78]),
        )
    };
    let tile: [f32; 3] = match style {
        Style::Color => pl.unwrap_or_else(|| mix(dom, [0.08; 3], 0.75)),
        Style::Tinted => dark_tone,
        Style::Themed => {
            let h = to_hsl(acc);
            from_hsl([h[0], h[1].min(0.45), if light { 0.62 } else { 0.42 }])
        }
        Style::Mono => {
            // цвета плиток темы: тон тот же, что у виджетов и дока
            let t = crate::theme::Theme::new(accent, 1.0, 1.0, 0.0, 1.0, light);
            rgb(t.surface.0)
        }
        Style::Glass => mix(acc, if light { [1.0; 3] } else { [0.08; 3] }, 0.55),
        Style::Ring => {
            if light {
                [0.92; 3]
            } else {
                [0.15; 3]
            }
        }
        Style::Orig => [0.0; 3],
    };
    let glyph_col: [f32; 3] = match style {
        Style::Themed => mix(acc, [1.0; 3], 0.88),
        Style::Mono => {
            if light {
                [0.09; 3]
            } else {
                [0.96; 3]
            }
        }
        Style::Glass => {
            if light {
                [0.12; 3]
            } else {
                [0.97; 3]
            }
        }
        _ => [1.0; 3],
    };
    let ring_col = {
        let h = to_hsl(dom);
        from_hsl([h[0], h[1].clamp(0.35, 0.8), 0.68])
    };
    // знак: символьный значок или вырезка
    let mask_src;
    let mask: Option<(&Img, Vec<f32>)> = if style.glyph() {
        mask_src = sym.cloned().unwrap_or_else(|| Img {
            w: src.w,
            h: src.h,
            px: src.px.clone(),
        });
        let m = if sym.is_some() {
            mask_src
                .px
                .iter()
                .map(|&p| (p >> 24) as f32 / 255.0)
                .collect()
        } else {
            let m = glyph_mask(&mask_src);
            if blob(&mask_src, &m) {
                tone_mask(&mask_src, light)
            } else {
                m
            }
        };
        Some((&mask_src, m))
    } else {
        None
    };
    // рисунок вписывается по своему исходнику; свою плитку цветной стиль «растягивает» на всю
    let art = mask.as_ref().map(|m| m.0).unwrap_or(src);
    let art_px = sz * art_k;
    // знак вписывается по своим границам (символьные значки бывают с широкими полями)
    let (bx, by, side) = match &mask {
        Some((img, m)) => {
            let (mut x0, mut y0, mut x1, mut y1) = (img.w, img.h, -1, -1);
            for y in 0..img.h {
                for x in 0..img.w {
                    if m[(y * img.w + x) as usize] > 0.1 {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                    }
                }
            }
            if x1 < x0 {
                (0.0, 0.0, img.w as f32)
            } else {
                let s = (x1 - x0 + 1).max(y1 - y0 + 1) as f32;
                (
                    (x0 + x1 + 1) as f32 / 2.0 - s / 2.0,
                    (y0 + y1 + 1) as f32 / 2.0 - s / 2.0,
                    s,
                )
            }
        }
        None => (0.0, 0.0, art.w as f32),
    };
    let kx = side / art_px;
    let ky = side / art_px;
    let off = (sz - art_px) / 2.0;
    let mut out = vec![0u32; (n * n) as usize];
    for y in 0..n {
        for x in 0..n {
            let cov = if style == Style::Mono {
                let r = sz / 2.0;
                let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
            } else {
                tile_cov(x, y, sz, inset)
            };
            if cov <= 0.0 {
                continue;
            }
            let fy = (y as f32 + 0.5) / sz;
            // плитка: лёгкий градиент сверху вниз
            let mut base = tile;
            let grad = match style {
                Style::Glass => 0.18,
                Style::Mono => 0.0,
                _ => 0.07,
            };
            base = mix(
                base,
                if fy < 0.5 { [1.0; 3] } else { [0.0; 3] },
                (0.5 - fy).abs() * grad * 2.0,
            );
            let tile_a = match style {
                // стекло непрозрачное: «стеклом» его делают блик, градиент и светлый обод
                Style::Glass => 1.0,
                _ => 1.0,
            };
            let mut p: Px = [base[0], base[1], base[2], tile_a];
            // кольцо цвета программы внутри края / яркий обод стекла
            if ring || matches!(style, Style::Glass) {
                let inner = tile_cov(
                    x,
                    y,
                    sz,
                    inset + if ring { ring_w } else { (sz * 0.025).max(1.0) },
                );
                let rim = (1.0 - inner / cov.max(1e-3)).clamp(0.0, 1.0);
                if rim > 0.0 {
                    let (c, a) = if ring {
                        (ring_col, 1.0)
                    } else {
                        ([1.0; 3], (0.55 - fy * 0.45).max(0.08))
                    };
                    p = over(p, [c[0], c[1], c[2], a * rim]);
                }
            }
            // рисунок
            let ax = bx + (x as f32 + 0.5 - off) * kx;
            let ay = by + (y as f32 + 0.5 - off) * ky;
            if ax >= 0.0 && ay >= 0.0 && ax < art.w as f32 && ay < art.h as f32 {
                match (&mask, style) {
                    (Some((_, m)), _) => {
                        // маска — ближайшая (исходник крупнее, поэтому усреднить 2×2 по шагу)
                        let mut a = 0.0;
                        let mut cnt = 0.0;
                        for dy in 0..2 {
                            for dx in 0..2 {
                                let sx = (ax + (dx as f32 - 0.5) * kx * 0.5) as i32;
                                let sy = (ay + (dy as f32 - 0.5) * ky * 0.5) as i32;
                                if sx >= 0 && sy >= 0 && sx < art.w && sy < art.h {
                                    a += m[(sy * art.w + sx) as usize];
                                }
                                cnt += 1.0;
                            }
                        }
                        let a = a / cnt;
                        if a > 0.0 {
                            p = over(p, [glyph_col[0], glyph_col[1], glyph_col[2], a]);
                        }
                    }
                    (None, Style::Tinted) => {
                        let s = sample(art, ax, ay);
                        if s[3] > 0.0 {
                            // яркость рисунка → тон между тёмным и светлым своей плитки (с контрастом)
                            let l = ((lum(&s) - 0.5) * 1.4 + 0.5).clamp(0.0, 1.0);
                            let c =
                                mix(mix(dark_tone, [0.0; 3], 0.25), light_tone, 0.25 + l * 0.75);
                            p = over(p, [c[0], c[1], c[2], s[3]]);
                        }
                    }
                    _ => {
                        let s = sample(art, ax, ay);
                        if s[3] > 0.0 {
                            p = over(p, s);
                        }
                    }
                }
            }
            p[3] *= cov;
            out[(y * n + x) as usize] = pack(p);
        }
    }
    Img {
        w: n,
        h: n,
        px: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc(size: i32, c: u32) -> Img {
        let mut px = vec![0; (size * size) as usize];
        for y in 0..size {
            for x in 0..size {
                let (dx, dy) = (x - size / 2, y - size / 2);
                if dx * dx + dy * dy < size * size / 9 {
                    px[(y * size + x) as usize] = c;
                }
            }
        }
        Img {
            w: size,
            h: size,
            px,
        }
    }

    #[test]
    fn every_style_fills_a_tile() {
        let src = disc(64, 0xff20c060);
        for id in Style::IDS {
            let s = Style::from_id(id);
            if s == Style::Orig {
                continue;
            }
            let o = stylize(&src, None, 32, s, 0x8060c0, false);
            assert_eq!(o.px.len(), 32 * 32);
            // угол прозрачен, центр — нет
            assert_eq!(o.px[0] >> 24, 0, "{id}");
            assert!(o.px[16 * 32 + 16] >> 24 > 100, "{id}");
        }
    }
}
