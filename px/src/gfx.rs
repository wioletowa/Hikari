// Пиксельная графика в shm-буфер: только целые пиксели, без сглаживания.
// Буфер — ARGB8888 с предумноженной альфой (как ждёт wl_shm), цвет C — обычный 0xAARRGGBB.

mod hidpi;
pub use hidpi::TextLayer;
// Та же растеризация со сглаживанием, что используется для SVG-значков.
pub use resvg::tiny_skia;

use crate::font::{Face, Fonts};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct C(pub u32);

impl C {
    pub const fn hex(rgb: u32) -> C {
        C(0xff000000 | rgb)
    }
    pub fn from_f(r: f32, g: f32, b: f32) -> C {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        C(0xff000000 | q(r) << 16 | q(g) << 8 | q(b))
    }
    pub fn a(self) -> u32 {
        self.0 >> 24
    }
    pub fn rgbf(self) -> (f32, f32, f32) {
        (
            ((self.0 >> 16) & 255) as f32 / 255.0,
            ((self.0 >> 8) & 255) as f32 / 255.0,
            (self.0 & 255) as f32 / 255.0,
        )
    }
    pub fn alpha(self, a: f32) -> C {
        C(self.0 & 0xffffff | ((a.clamp(0.0, 1.0) * 255.0).round() as u32) << 24)
    }
    /// умножить прозрачность
    pub fn fade(self, k: f32) -> C {
        C(self.0 & 0xffffff | ((self.a() as f32 * k.clamp(0.0, 1.0)).round() as u32) << 24)
    }
    pub fn lerp(self, o: C, t: f32) -> C {
        let t = t.clamp(0.0, 1.0);
        let ch = |s: u32| {
            let a = ((self.0 >> s) & 255) as f32;
            let b = ((o.0 >> s) & 255) as f32;
            ((a + (b - a) * t).round() as u32) << s
        };
        C(ch(24) | ch(16) | ch(8) | ch(0))
    }
    pub fn hex_str(self) -> String {
        format!("#{:06x}", self.0 & 0xffffff)
    }
    /// предумноженное значение для буфера
    pub fn premul(self) -> u32 {
        let a = self.a();
        if a == 255 {
            return self.0;
        }
        let m = |s: u32| (((self.0 >> s) & 255) * a + 127) / 255;
        a << 24 | m(16) << 16 | m(8) << 8 | m(0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl R {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> R {
        R { x, y, w, h }
    }
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x as f64
            && py >= self.y as f64
            && px < (self.x + self.w) as f64
            && py < (self.y + self.h) as f64
    }
    pub fn inset(&self, d: i32) -> R {
        R::new(
            self.x + d,
            self.y + d,
            (self.w - 2 * d).max(0),
            (self.h - 2 * d).max(0),
        )
    }
    pub fn inter(&self, o: &R) -> R {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        R::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn cy(&self) -> i32 {
        self.y + self.h / 2
    }
    pub fn empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

/// сумма двух цветов, умноженных на альфу (доли одного пикселя): по каналам, не больше 255
pub fn add_premul(a: u32, b: u32) -> u32 {
    let ch = |s: u32| (((a >> s) & 255) + ((b >> s) & 255)).min(255) << s;
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// Готовая картинка: предумноженные ARGB-пиксели
#[derive(Clone)]
pub struct Img {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Img {
    fn valid(&self) -> bool {
        self.w > 0
            && self.h > 0
            && (self.w as usize)
                .checked_mul(self.h as usize)
                .is_some_and(|n| n <= self.px.len())
    }
}

const CLEAR_C: C = C(0);

/// кусок холста, каким он был (Canvas::snap)
pub struct Snap {
    r: R,
    px: Vec<u32>,
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: i32,
    pub h: i32,
    pub ox: i32,
    pub oy: i32,
    clip: R,
    clips: Vec<R>,
    /// общая прозрачность (ступенчатое появление панелей)
    pub opacity: f32,
    /// где под поверхностью размывать фон: только сами стеклянные панели, без полей под тенью
    pub blur: Vec<R>,
    /// самый нижний край зон Ui с последнего сброса (до обрезки): так окно с прокруткой узнаёт,
    /// сколько содержимого нарисовала вкладка
    pub reach: i32,
    /// пробный проход: ничего не рисуем (обрезка пустая), а зоны Ui пишутся без обрезки — так
    /// узнают, где на вкладке нужная строка, даже если она за краем
    pub probe: bool,
    /// цвет жёсткой тени (из темы, set_shade)
    pub shade: C,
    /// тень у букв (виджеты прямо на обоях): каждая буква сначала этим цветом на «пиксель
    /// шрифта» ниже и правее
    pub text_shade: Option<C>,
    pub text_layer: TextLayer,
}

/// цвет тени для всех новых холстов процесса: тема одна на процесс, а холстов много
static SHADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0xb4000000);

pub fn set_shade(c: C) {
    SHADE.store(c.0, std::sync::atomic::Ordering::Relaxed);
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u32], w: i32, h: i32) -> Canvas<'a> {
        Canvas {
            buf,
            w,
            h,
            ox: 0,
            oy: 0,
            clip: R::new(0, 0, w, h),
            clips: vec![],
            probe: false,
            opacity: 1.0,
            blur: vec![],
            reach: 0,
            shade: C(SHADE.load(std::sync::atomic::Ordering::Relaxed)),
            text_shade: None,
            text_layer: TextLayer::default(),
        }
    }

    /// Появление панели: растёт с 92 % и проступает. (ax, ay) — точка роста в долях холста:
    /// сторона, где кнопка панели
    pub fn appear(&mut self, k: f32, ax: f32, ay: f32) {
        let r = R::new(-self.ox, -self.oy, self.w, self.h);
        self.appear_in(r, k, ax, ay, 0);
    }

    /// то же только внутри r (карточка уведомления, меню внутри окна)
    pub fn appear_rect(&mut self, r: R, k: f32, ax: f32, ay: f32) {
        self.appear_in(r, k, ax, ay, 0);
    }

    /// Шторка: от r видно только shown строк от верхнего края (up — от нижнего), дальше пусто; углы
    /// у идущего края скруглены. Координаты — самого холста, без сдвига
    pub fn curtain(&mut self, r: R, shown: i32, rad: i32, up: bool) {
        let shown = shown.clamp(0, r.h);
        let rad = rad.min(shown).min(r.w / 2);
        for y in 0..self.h {
            // сколько строк до идущего края: меньше единицы — уже за ним
            let left = if up { y - (r.bottom() - shown) + 1 } else { r.y + shown - y };
            let row = (y * self.w) as usize;
            let line = &mut self.buf[row..row + self.w as usize];
            if left <= 0 {
                line.fill(0);
            } else if left <= rad {
                let dy = rad as f32 - left as f32 + 0.5;
                for i in 0..rad {
                    let dx = rad as f32 - i as f32 - 0.5;
                    let k = (rad as f32 - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
                    if k >= 1.0 {
                        break;
                    }
                    for x in [r.x + i, r.right() - 1 - i] {
                        if (0..self.w).contains(&x) {
                            line[x as usize] = scale_premul(line[x as usize], k);
                        }
                    }
                }
            }
        }
    }

    /// кружок диаметром d с дробным местом (точечные матрицы): края сглажены
    pub fn smooth_dot(&mut self, x: f32, y: f32, d: f32, c: C) {
        let col = self.eff(c);
        let r = d / 2.0;
        let (mx, my) = (x + r, y + r);
        for py in y.floor() as i32..=(y + d).ceil() as i32 {
            for px in x.floor() as i32..=(x + d).ceil() as i32 {
                let far = ((px as f32 + 0.5 - mx).powi(2) + (py as f32 + 0.5 - my).powi(2)).sqrt();
                let k = (r - far + 0.5).clamp(0.0, 1.0);
                if k > 0.0 {
                    self.put(px, py, scale_premul(col, k));
                }
            }
        }
    }

    /// запомнить кусок холста, чтобы новое поверх него проступало (unsnap) или обрезалось по
    /// скруглению (unsnap_corners)
    pub fn snap(&self, r: R) -> Snap {
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h).inter(&R::new(0, 0, self.w, self.h));
        let mut px = Vec::with_capacity((r.w.max(0) * r.h.max(0)) as usize);
        if !r.empty() {
            for y in r.y..r.bottom() {
                let row = (y * self.w + r.x) as usize;
                px.extend_from_slice(&self.buf[row..row + r.w as usize]);
            }
        }
        Snap { r, px }
    }

    /// k — доля нарисованного после snap: 0 — вернуть как было, 1 — оставить
    pub fn unsnap(&mut self, s: &Snap, k: f32) {
        if k >= 1.0 || s.r.empty() {
            return;
        }
        let k = (k.max(0.0) * 256.0) as u32;
        for (j, old) in s.px.chunks_exact(s.r.w as usize).enumerate() {
            let row = ((s.r.y + j as i32) * self.w + s.r.x) as usize;
            for (p, &o) in self.buf[row..row + old.len()].iter_mut().zip(old) {
                *p = mix_premul(o, *p, k);
            }
        }
    }

    /// вернуть запомненное за скруглёнными углами r: нарисованное обрезается по форме плитки
    pub fn unsnap_corners(&mut self, s: &Snap, r: R, rad: i32) {
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h);
        let rad = rad.min(r.w / 2).min(r.h / 2);
        for y in 0..rad {
            for x in 0..rad {
                let (dx, dy) = (rad as f32 - x as f32 - 0.5, rad as f32 - y as f32 - 0.5);
                let k = ((dx * dx + dy * dy).sqrt() - rad as f32 + 0.5).clamp(0.0, 1.0);
                if k <= 0.0 {
                    continue;
                }
                for (px, py) in [
                    (r.x + x, r.y + y),
                    (r.right() - 1 - x, r.y + y),
                    (r.x + x, r.bottom() - 1 - y),
                    (r.right() - 1 - x, r.bottom() - 1 - y),
                ] {
                    if px < s.r.x || py < s.r.y || px >= s.r.right() || py >= s.r.bottom() {
                        continue;
                    }
                    let old = s.px[((py - s.r.y) * s.r.w + px - s.r.x) as usize];
                    let p = &mut self.buf[(py * self.w + px) as usize];
                    *p = mix_premul(*p, old, (k * 256.0) as u32);
                }
            }
        }
    }

    /// проступание поверх фона bg без роста (обои при запуске)
    pub fn fade_from(&mut self, k: f32, bg: C) {
        if k >= 1.0 {
            return;
        }
        let (k, bg) = (k.clamp(0.0, 1.0), bg.premul());
        for p in self.buf.iter_mut() {
            *p = mix_premul(bg, *p, (k * 256.0) as u32);
        }
    }

    fn appear_in(&mut self, r: R, k: f32, ax: f32, ay: f32, hidden: u32) {
        if k >= 1.0 {
            return;
        }
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h).inter(&R::new(0, 0, self.w, self.h));
        if r.empty() {
            return;
        }
        let k = k.clamp(0.0, 1.0);
        let grow = 0.92 + 0.08 * k;
        // видно уже с первых кадров, полностью — к двум третям пути
        let alpha = ((k * 1.5).min(1.0) * 256.0) as u32;
        let (w, h) = (r.w as usize, r.h as usize);
        let mut src = Vec::with_capacity(w * h);
        for y in r.y..r.bottom() {
            let row = (y * self.w + r.x) as usize;
            src.extend_from_slice(&self.buf[row..row + w]);
        }
        let (px, py) = (ax * r.w as f32, ay * r.h as f32);
        // исходная точка каждого столбца заранее: (целая часть, доля 0..256)
        let at = |i: usize, p: f32| {
            let v = (i as f32 + 0.5 - p) / grow + p - 0.5;
            let f = v.floor();
            (f as i32, ((v - f) * 256.0) as u32)
        };
        let xs: Vec<(i32, u32)> = (0..w).map(|i| at(i, px)).collect();
        let get = |x: i32, y: i32| -> u32 {
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                0
            } else {
                src[y as usize * w + x as usize]
            }
        };
        for j in 0..h {
            let (sy, fy) = at(j, py);
            let row = ((r.y + j as i32) * self.w + r.x) as usize;
            for (p, &(sx, fx)) in self.buf[row..row + w].iter_mut().zip(&xs) {
                let quad = [get(sx, sy), get(sx + 1, sy), get(sx, sy + 1), get(sx + 1, sy + 1)];
                let v = if quad == [quad[0]; 4] {
                    quad[0]
                } else {
                    mix_premul(
                        mix_premul(quad[0], quad[1], fx),
                        mix_premul(quad[2], quad[3], fx),
                        fy,
                    )
                };
                *p = mix_premul(hidden, v, alpha);
            }
        }
    }

    /// пунктир по контуру («бегущие муравьи»): phase сдвигает штрихи
    pub fn ants(&mut self, r: R, c: C, dash: i32, phase: i32) {
        let d = dash.max(1);
        let on = |i: i32| ((i + phase).rem_euclid(2 * d)) < d;
        for i in 0..r.w {
            if on(i) {
                self.fill(R::new(r.x + i, r.y, 1, 1), c);
            }
            if on(i + r.h) {
                self.fill(R::new(r.right() - 1 - i, r.bottom() - 1, 1, 1), c);
            }
        }
        for j in 0..r.h {
            if on(j + r.w) {
                self.fill(R::new(r.right() - 1, r.y + j, 1, 1), c);
            }
            if on(j) {
                self.fill(R::new(r.x, r.bottom() - 1 - j, 1, 1), c);
            }
        }
    }

    pub fn clear(&mut self, c: C) {
        let v = c.premul();
        self.buf.fill(v);
    }
    /// clear только в прямоугольнике (координаты буфера): цвет как есть, без смешивания
    pub fn clear_rect(&mut self, r: R, c: C) {
        let r = r.inter(&R::new(0, 0, self.w, self.h));
        if r.empty() {
            return;
        }
        let (v, w) = (c.premul(), self.w as usize);
        for y in r.y..r.y + r.h {
            let row = y as usize * w;
            self.buf[row + r.x as usize..row + (r.x + r.w) as usize].fill(v);
        }
    }

    pub fn push_clip(&mut self, r: R) {
        self.clips.push(self.clip);
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h);
        self.clip = self.clip.inter(&r);
    }
    /// текущая обрезка в координатах буфера (как у зон Ui)
    pub fn clip_rect(&self) -> R {
        self.clip
    }
    pub fn pop_clip(&mut self) {
        if let Some(c) = self.clips.pop() {
            self.clip = c;
        }
    }

    #[inline]
    fn blend_at(&mut self, i: usize, src: u32) {
        self.buf[i] = over(self.buf[i], src);
    }

    fn eff(&self, c: C) -> u32 {
        if self.opacity >= 1.0 {
            c.premul()
        } else {
            c.fade(self.opacity).premul()
        }
    }

    pub fn fill(&mut self, r: R, c: C) {
        if c.a() == 0 {
            return;
        }
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h).inter(&self.clip);
        if r.empty() {
            return;
        }
        let src = self.eff(c);
        let w = self.w as usize;
        for y in r.y..r.y + r.h {
            let row = y as usize * w;
            if src >> 24 == 255 {
                self.buf[row + r.x as usize..row + (r.x + r.w) as usize].fill(src);
            } else {
                for x in r.x..r.x + r.w {
                    self.blend_at(row + x as usize, src);
                }
            }
        }
    }

    /// заменить пиксели (без смешивания) — «дырка» в прозрачность
    pub fn set(&mut self, r: R, c: C) {
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h).inter(&self.clip);
        if r.empty() {
            return;
        }
        let src = c.premul();
        let w = self.w as usize;
        for y in r.y..r.y + r.h {
            let row = y as usize * w;
            self.buf[row + r.x as usize..row + (r.x + r.w) as usize].fill(src);
        }
    }

    /// пиксель с готовой (уже предумноженной) альфой — для текста и картинок
    #[inline]
    fn put(&mut self, x: i32, y: i32, src: u32) {
        let x = x + self.ox;
        let y = y + self.oy;
        if x < self.clip.x
            || y < self.clip.y
            || x >= self.clip.x + self.clip.w
            || y >= self.clip.y + self.clip.h
        {
            return;
        }
        let i = y as usize * self.w as usize + x as usize;
        self.blend_at(i, src);
    }

    pub fn outline(&mut self, r: R, c: C, s: i32) {
        self.fill(R::new(r.x, r.y, r.w, s), c);
        self.fill(R::new(r.x, r.bottom() - s, r.w, s), c);
        self.fill(R::new(r.x, r.y + s, s, r.h - 2 * s), c);
        self.fill(R::new(r.right() - s, r.y + s, s, r.h - 2 * s), c);
    }

    /// размыть фон под r (углы с фаской n остаются чистыми)
    pub fn blur_rect(&mut self, r: R, n: i32) {
        let r = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h);
        if self
            .blur
            .iter()
            .any(|b| b.x <= r.x && b.y <= r.y && b.right() >= r.right() && b.bottom() >= r.bottom())
        {
            return;
        }
        if n > 0 {
            self.blur.push(R::new(r.x, r.y + n, r.w, r.h - 2 * n));
            self.blur.push(R::new(r.x + n, r.y, r.w - 2 * n, r.h));
        } else {
            self.blur.push(r);
        }
    }

    /// Только полностью покрытые пиксели. Одинаковые соседние строки
    /// объединяем в один wl_region.add, включая длинную середину панели.
    pub fn blur_rounded(&mut self, r: R, radius: i32) {
        let rad = radius.min(r.w.min(r.h) / 2).max(0);
        self.blur_rows(r, |y| {
            let d = (rad - (y - r.y).min(r.bottom() - 1 - y)).max(0);
            let cut = rad - ((rad * rad - d * d) as f32).sqrt() as i32;
            Some((r.x + cut, r.right() - cut))
        });
    }

    fn blur_rows(&mut self, r: R, span: impl Fn(i32) -> Option<(i32, i32)>) {
        for y in r.y..r.bottom() {
            let Some((a, b)) = span(y) else { continue };
            if a >= b {
                continue;
            }
            let row = R::new(a + self.ox, y + self.oy, b - a, 1);
            if let Some(prev) = self.blur.last_mut() {
                if prev.x == row.x && prev.w == row.w && prev.bottom() == row.y {
                    prev.h += 1;
                    continue;
                }
            }
            self.blur.push(row);
        }
    }

    /// прямоугольник со сглаженными круглыми углами (радиус rad px): заливка и обводка в stroke px.
    /// Пиксели угла — долей покрытия (4×4 подвыборки), как у macOS-дока, а не ступенями
    pub fn smooth_rect(&mut self, r: R, rad: f32, fill: C, outline: C, stroke: f32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let rad = rad.clamp(0.0, (r.w.min(r.h) as f32) / 2.0);
        // расстояние со знаком до края скруглённого прямоугольника (минус — внутри)
        let sd = |px: f32, py: f32| -> f32 {
            let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
            let (hx, hy) = (r.w as f32 / 2.0 - rad, r.h as f32 / 2.0 - rad);
            let (qx, qy) = ((px - cx).abs() - hx, (py - cy).abs() - hy);
            let (ox, oy) = (qx.max(0.0), qy.max(0.0));
            (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - rad
        };
        // До крайней из 4×4 проб от центра меньше 0.531 px. Если обе
        // границы дальше, у всех проб одно покрытие (включая обводку).
        const REACH: f32 = 0.531;
        let solid = self.eff(fill);
        let border = self.eff(outline);
        // всё, кроме углов, — сплошные полосы: большие панели иначе считались бы по пикселю
        let s = stroke.round() as i32;
        let c = (rad.ceil() as i32).max(s) + 1;
        let bands = (stroke - s as f32).abs() < 1e-3 && r.w > 2 * c && r.h > 2 * c;
        if bands {
            self.fill(R::new(r.x + c, r.y + s, r.w - 2 * c, c - s), fill);
            self.fill(R::new(r.x + c, r.bottom() - c, r.w - 2 * c, c - s), fill);
            self.fill(R::new(r.x + s, r.y + c, r.w - 2 * s, r.h - 2 * c), fill);
            if s > 0 {
                self.fill(R::new(r.x + c, r.y, r.w - 2 * c, s), outline);
                self.fill(R::new(r.x + c, r.bottom() - s, r.w - 2 * c, s), outline);
                self.fill(R::new(r.x, r.y + c, s, r.h - 2 * c), outline);
                self.fill(R::new(r.right() - s, r.y + c, s, r.h - 2 * c), outline);
            }
            // четыре угла одинаковы, а радиусов в интерфейсе немного: доли покрытия помнятся
            let mask = corner(c, rad, stroke);
            let whole = self.opacity;
            let part = |cl: C, k: f32| if k > 0.0 && cl.a() > 0 { cl.fade(k * whole).premul() } else { 0 };
            // 17 долей заливки на 17 долей обводки: цвет каждой пары считается один раз
            let mut ink = [[None; 17]; 17];
            for y in 0..c {
                for x in 0..c {
                    let (cov, ring) = mask[(y * c + x) as usize];
                    if cov == 0 {
                        continue;
                    }
                    let v = *ink[cov as usize][ring as usize].get_or_insert_with(|| match (cov, ring) {
                        (16, 0) => solid,
                        (16, 16) => border,
                        _ => add_premul(part(fill, (cov - ring) as f32 / 16.0), part(outline, ring as f32 / 16.0)),
                    });
                    if v >> 24 > 0 {
                        let (far, low) = (r.right() - 1 - x, r.bottom() - 1 - y);
                        for (px, py) in [(r.x + x, r.y + y), (far, r.y + y), (r.x + x, low), (far, low)] {
                            self.put(px, py, v);
                        }
                    }
                }
            }
            return;
        }
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                let d = sd(x as f32 + 0.5, y as f32 + 0.5);
                if d > REACH {
                    continue;
                }
                if d < -stroke - REACH {
                    self.put(x, y, solid);
                    continue;
                }
                if d < -REACH && d > -stroke + REACH {
                    self.put(x, y, border);
                    continue;
                }
                let (cov, ring) = {
                    let (mut n, mut m) = (0, 0);
                    for sy in 0..4 {
                        for sx in 0..4 {
                            let d = sd(
                                x as f32 + (sx as f32 + 0.5) / 4.0,
                                y as f32 + (sy as f32 + 0.5) / 4.0,
                            );
                            if d <= 0.0 {
                                n += 1;
                                if d > -stroke {
                                    m += 1;
                                }
                            }
                        }
                    }
                    (n as f32 / 16.0, m as f32 / 16.0)
                };
                if cov <= 0.0 {
                    continue;
                }
                let inner = (cov - ring).max(0.0);
                // заливка и обводка делят пиксель: вклады складываются, а не кладутся друг на
                // друга — иначе полностью покрытый пиксель на стыке получал бы альфу 192 из 255 и
                // сквозь него просвечивали бы обои
                let part = |c: C, k: f32| {
                    if k > 0.0 && c.a() > 0 {
                        c.fade(k * self.opacity).premul()
                    } else {
                        0
                    }
                };
                let px = add_premul(part(fill, inner), part(outline, ring));
                if px >> 24 > 0 {
                    self.put(x, y, px);
                }
            }
        }
    }

    /// плашка, у которой скруглены только выбранные углы (бар у края экрана, вкладки)
    pub fn round_box(&mut self, r: R, b: &RoundBox) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let rad = b.radius(r);
        let [tl, tr, bl, br] = b.corners;
        // прямые углы: плашка продолжается за край, а лишнее срезает обрезка
        let (up, down) = (!tl && !tr, !bl && !br);
        let (left, right) = (!tl && !bl, !tr && !br);
        let big = R::new(
            r.x - if left { rad } else { 0 },
            r.y - if up { rad } else { 0 },
            r.w + (left as i32 + right as i32) * rad,
            r.h + (up as i32 + down as i32) * rad,
        );
        if b.fill.a() < 255 && b.shadow > 0 {
            if tl && tr && bl && br {
                self.blur_rounded(r, rad);
            } else {
                self.blur_rect(r, 0);
            }
        }
        let stroke = if b.outline.a() > 0 { 1.0 } else { 0.0 };
        self.push_clip(r);
        self.smooth_rect(big, rad as f32, b.fill, b.outline, stroke);
        self.pop_clip();
    }

    /// закрасить цветом c уголки за скруглением: так картинка с прямыми углами становится круглой
    pub fn round_corners(&mut self, r: R, rad: i32, c: C) {
        let col = self.eff(c);
        let rad = rad.min(r.w / 2).min(r.h / 2);
        for y in 0..rad {
            for x in 0..rad {
                let (dx, dy) = (rad as f32 - x as f32 - 0.5, rad as f32 - y as f32 - 0.5);
                let k = ((dx * dx + dy * dy).sqrt() - rad as f32 + 0.5).clamp(0.0, 1.0);
                if k <= 0.0 {
                    continue;
                }
                let p = scale_premul(col, k);
                for (px, py) in [
                    (r.x + x, r.y + y),
                    (r.right() - 1 - x, r.y + y),
                    (r.x + x, r.bottom() - 1 - y),
                    (r.right() - 1 - x, r.bottom() - 1 - y),
                ] {
                    self.put(px, py, p);
                }
            }
        }
    }

    /// плашка: гладкая, радиус по размеру (мелкое — капсула, панели — крупный)
    pub fn pxbox(&mut self, r: R, st: &BoxStyle) {
        let rad = st.radius.unwrap_or_else(|| auto_radius(r, st.shadow));
        if st.shadow > 0 && st.fill.a() < 255 {
            self.blur_rounded(r, rad);
        }
        // у парящих панелей рамки нет: их отделяет от фона сам цвет
        let stroke = if st.outline.a() > 0 && st.shadow < 3 { st.stroke } else { 0 };
        self.smooth_rect(r, rad as f32, st.fill, st.outline, stroke as f32);
    }

    /// значок в клетке 7·cell px. У Material Symbols вокруг рисунка есть поля, поэтому сам
    /// глиф крупнее клетки: видимая часть занимает её целиком
    pub fn icon(&mut self, name: &str, x: i32, y: i32, cell: i32, c: C) {
        let box_ = 7 * cell;
        let size = box_ + (box_ + 2) / 4;
        let d = (size - box_) / 2;
        self.icon_px(name, x - d, y - d, size, c);
    }

    /// значок в квадрате size×size px вместе с полями
    pub fn icon_px(&mut self, name: &str, x: i32, y: i32, size: i32, c: C) {
        let Some(m) = crate::glyphs::mask(name, size) else {
            return;
        };
        let col = self.eff(c);
        for j in 0..m.h {
            for i in 0..m.w {
                match m.cov[(j * m.w + i) as usize] {
                    0 => {}
                    255 => self.put(x + m.left + i, y + m.top + j, col),
                    k => self.put(x + m.left + i, y + m.top + j, scale_premul(col, k as f32 / 255.0)),
                }
            }
        }
    }

    /// батарейка как на телефоне: сплошная капсула 11×7 клеток, залитая на долю заряда, и «пипка»
    pub fn battery(&mut self, x: i32, y: i32, cell: i32, frac: f32, body: C, fill: C, empty: C) {
        let r = R::new(x, y, 10 * cell, 7 * cell);
        let rad = 2.0 * cell as f32;
        self.smooth_rect(r, rad, empty, CLEAR_C, 0.0);
        let fw = (r.w as f32 * frac.clamp(0.0, 1.0)).ceil() as i32;
        if fw > 0 {
            self.push_clip(R::new(r.x, r.y, fw, r.h));
            self.smooth_rect(r, rad, fill, CLEAR_C, 0.0);
            self.pop_clip();
        }
        self.smooth_rect(
            R::new(r.right() + 1, y + 2 * cell, cell.max(2) - 1, 3 * cell),
            cell as f32 / 2.0,
            body,
            CLEAR_C,
            0.0,
        );
    }
    /// иконка по центру прямоугольника
    pub fn icon_in(&mut self, name: &str, r: R, cell: i32, c: C) {
        let s = 7 * cell;
        self.icon(name, r.x + (r.w - s) / 2, r.y + (r.h - s) / 2, cell, c);
    }

    pub fn image(&mut self, img: &Img, x: i32, y: i32, k: f32) {
        let k = k * self.opacity;
        if !img.valid() || k <= 0.0 {
            return;
        }
        let (x, y) = (x + self.ox, y + self.oy);
        let d = self.clip.inter(&R::new(x, y, img.w, img.h));
        if d.empty() {
            return;
        }
        for row in d.y..d.bottom() {
            let from = (row - y) as usize * img.w as usize + (d.x - x) as usize;
            let to = row as usize * self.w as usize + d.x as usize;
            for (i, &p) in img.px[from..from + d.w as usize].iter().enumerate() {
                if p >> 24 != 0 {
                    self.blend_at(to + i, if k >= 1.0 { p } else { scale_premul(p, k) });
                }
            }
        }
    }

    /// Картинка в дробном прямоугольнике для движущихся кадров: переход между двумя соседними
    /// пикселями, в целых числах. В разы быстрее image_smooth_at; сжимать ею больше чем вдвое не стоит
    pub fn image_quick(&mut self, img: &Img, x: f32, y: f32, w: f32, h: f32, k: f32) {
        let k = (k * self.opacity).min(1.0);
        if !img.valid() || k <= 0.0 || w < 0.5 || h < 0.5 {
            return;
        }
        let (x, y) = (x + self.ox as f32, y + self.oy as f32);
        let box_ = R::new(x.floor() as i32, y.floor() as i32, (x + w).ceil() as i32 - x.floor() as i32, (y + h).ceil() as i32 - y.floor() as i32);
        let d = self.clip.inter(&box_);
        if d.empty() {
            return;
        }
        // левый из двух соседей (со сдвигом на 1: слева и справа от картинки — пусто) и доля правого
        let axis = |from: i32, n: i32, start: f32, len: f32, size: i32| -> Vec<(usize, u32)> {
            (from..from + n)
                .map(|v| {
                    let u = ((v as f32 + 0.5 - start) * size as f32 / len - 0.5).clamp(-1.0, size as f32);
                    let i = u.floor();
                    ((i as i32 + 1) as usize, ((u - i) * 256.0) as u32)
                })
                .collect()
        };
        let xs = axis(d.x, d.w, x, w, img.w);
        let ys = axis(d.y, d.h, y, h, img.h);
        let (iw, a) = (img.w as usize, (k * 256.0) as u32);
        let empty = vec![0u32; iw];
        // строка исходника, растянутая по ширине; соседним строкам холста она нужна снова
        let across = |i: usize, out: &mut Vec<u32>| {
            let r: &[u32] = if i == 0 || i > img.h as usize { &empty } else { &img.px[(i - 1) * iw..i * iw] };
            let at = |i: usize| if i == 0 || i > iw { 0 } else { r[i - 1] };
            out.clear();
            out.extend(xs.iter().map(|&(i, k)| mix_premul(at(i), at(i + 1), k)));
        };
        let mut rows = Rows::default();
        for (j, &(yi, yk)) in ys.iter().enumerate() {
            let (top, low) = rows.get(yi, yi + 1, &across);
            let row = (d.y as usize + j) * self.w as usize + d.x as usize;
            for ((p, &t), &l) in self.buf[row..row + d.w as usize].iter_mut().zip(top).zip(low) {
                let v = mix_premul(t, l, yk);
                let v = if a < 256 { mix_premul(0, v, a) } else { v };
                match v >> 24 {
                    0 => {}
                    255 => *p = v,
                    va => *p = v.wrapping_add(mix_premul(0, *p, 256 - va - (va >> 7))),
                }
            }
        }
    }

    /// Непрозрачная картинка на всю r для движущихся кадров: без смешивания с фоном
    pub fn image_cover(&mut self, img: &Img, x: f32, y: f32, w: f32, h: f32) {
        let r = R::new(x.round() as i32 + self.ox, y.round() as i32 + self.oy, w.round() as i32, h.round() as i32);
        let d = self.clip.inter(&r);
        if !img.valid() || d.empty() {
            return;
        }
        let axis = |from: i32, n: i32, start: f32, len: f32, size: i32| -> Vec<(usize, usize, u32)> {
            (from..from + n)
                .map(|v| {
                    let u = ((v as f32 + 0.5 - start) * size as f32 / len - 0.5).clamp(0.0, (size - 1) as f32);
                    let i = u as usize;
                    (i, (i + 1).min(size as usize - 1), ((u - i as f32) * 256.0) as u32)
                })
                .collect()
        };
        let xs = axis(d.x, d.w, x + self.ox as f32, w, img.w);
        let ys = axis(d.y, d.h, y + self.oy as f32, h, img.h);
        let iw = img.w as usize;
        let (width, x0) = (self.w as usize, d.x as usize);
        let paint = |rows_: &mut [u32], ys: &[(usize, usize, u32)]| {
            let across = |i: usize, out: &mut Vec<u32>| {
                let r = &img.px[i * iw..(i + 1) * iw];
                out.clear();
                out.extend(xs.iter().map(|&(l, n, k)| mix_premul(r[l], r[n], k)));
            };
            let mut rows = Rows::default();
            for (line, &(a, b, yk)) in rows_.chunks_mut(width).zip(ys) {
                let (top, low) = rows.get(a, b, &across);
                for ((p, &t), &l) in line[x0..x0 + xs.len()].iter_mut().zip(top).zip(low) {
                    *p = mix_premul(t, l, yk);
                }
            }
        };
        let area = &mut self.buf[d.y as usize * width..d.bottom() as usize * width];
        // во весь экран одной нити не хватает на 60 кадров
        let parts = if d.w * d.h > 400_000 { 4 } else { 1 };
        let each = ys.len().div_ceil(parts);
        std::thread::scope(|sc| {
            let mut all = area.chunks_mut(each * width).zip(ys.chunks(each));
            let first = all.next();
            let paint = &paint;
            for (rows, ys) in all {
                sc.spawn(move || paint(rows, ys));
            }
            if let Some((rows, ys)) = first {
                paint(rows, ys);
            }
        });
    }

    /// весь холст бледнеет до k
    pub fn fade_all(&mut self, k: f32) {
        let k = (k.clamp(0.0, 1.0) * 256.0) as u32;
        for p in self.buf.iter_mut() {
            *p = mix_premul(0, *p, k);
        }
    }

    /// Нарисовать body и срезать углы r. Как snap и unsnap_corners, но помнит только сами углы:
    /// на большой картинке это заметно дешевле
    pub fn rounded(&mut self, r: R, rad: i32, body: impl FnOnce(&mut Self)) {
        let rad = rad.min(r.w / 2).min(r.h / 2).max(0);
        let (far, low) = (r.right() - rad, r.bottom() - rad);
        let corners = [(r.x, r.y), (far, r.y), (r.x, low), (far, low)].map(|(x, y)| self.snap(R::new(x, y, rad, rad)));
        self.push_clip(r);
        body(self);
        self.pop_clip();
        for c in &corners {
            self.unsnap_corners(c, r, rad);
        }
    }

    /// непрозрачная картинка 1:1 — построчным копированием (замороженный экран)
    pub fn blit(&mut self, img: &Img, x: i32, y: i32) {
        if !img.valid() {
            return;
        }
        let x = x + self.ox;
        let y = y + self.oy;
        let c = self.clip.inter(&R::new(x, y, img.w, img.h));
        if c.empty() {
            return;
        }
        let w = self.w as usize;
        for row in c.y..c.bottom() {
            let sy = (row - y) as usize;
            let sx = (c.x - x) as usize;
            let src = &img.px[sy * img.w as usize + sx..sy * img.w as usize + sx + c.w as usize];
            let d = row as usize * w + c.x as usize;
            self.buf[d..d + c.w as usize].copy_from_slice(src);
        }
    }

    /// картинка, сжатая в r со сглаживанием (см. image_smooth_at)
    pub fn image_smooth(&mut self, img: &Img, r: R, k: f32) {
        self.image_smooth_at(img, r.x as f32, r.y as f32, r.w as f32, r.h as f32, k);
    }

    /// картинка в дробный прямоугольник (x, y, w, h): каждый пиксель холста — среднее исходника по
    /// своей площади (точный box-фильтр, края — долей покрытия). Растущий и плывущий значок дока
    /// меняется на доли пикселя за кадр, а не ступенями по целому — без дрожи при 60 fps
    pub fn image_smooth_at(&mut self, img: &Img, x: f32, y: f32, w: f32, h: f32, k: f32) {
        let k = k * self.opacity;
        if !img.valid() || k <= 0.0 || w < 0.5 || h < 0.5 {
            return;
        }
        let (sx, sy) = (img.w as f32 / w, img.h as f32 / h);
        // растягивают — между пикселями исходника плавный переход, а не клетки
        if sx < 1.0 || sy < 1.0 {
            return self.image_grow(img, (x, y, w, h), k);
        }
        // Один массив весов на ось вместо выделения памяти на каждый
        // столбец и каждую строку каждого значка в кадре дока.
        struct Spans {
            ranges: Vec<std::ops::Range<usize>>,
            weights: Vec<(usize, f32)>,
        }
        fn spans(d0: i32, d1: i32, o: f32, scale: f32, n: i32) -> Spans {
            let len = (d1 - d0) as usize;
            let mut ranges = Vec::with_capacity(len);
            let mut weights = Vec::with_capacity(len + n as usize);
            for d in d0..d1 {
                let a = ((d as f32 - o) * scale).max(0.0);
                let b = ((d as f32 + 1.0 - o) * scale).min(n as f32);
                let start = weights.len();
                for i in a.floor() as i32..(b.ceil() as i32).min(n) {
                    let weight = b.min(i as f32 + 1.0) - a.max(i as f32);
                    if weight > 0.0 {
                        weights.push((i as usize, weight));
                    }
                }
                ranges.push(start..weights.len());
            }
            Spans { ranges, weights }
        }
        let x0 = (x.floor() as i32).max(self.clip.x - self.ox);
        let x1 = ((x + w).ceil() as i32).min(self.clip.right() - self.ox);
        let y0 = (y.floor() as i32).max(self.clip.y - self.oy);
        let y1 = ((y + h).ceil() as i32).min(self.clip.bottom() - self.oy);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let cols = spans(x0, x1, x, sx, img.w);
        let rows = spans(y0, y1, y, sy, img.h);
        // площадь пикселя холста в пикселях исходника: недобор — прозрачный край
        let area = sx * sy;
        for (dy, rv) in rows.ranges.iter().enumerate() {
            let dst = ((y0 + self.oy) as usize + dy) * self.w as usize + (x0 + self.ox) as usize;
            for (dx, cv) in cols.ranges.iter().enumerate() {
                let mut s = [0.0f32; 4];
                let xs = &cols.weights[cv.clone()];
                for &(iy, wy) in &rows.weights[rv.clone()] {
                    let row = iy * img.w as usize;
                    for &(ix, wx) in xs {
                        let p = img.px[row + ix];
                        if p == 0 {
                            continue;
                        }
                        let q = wx * wy;
                        s[0] += (p >> 24) as f32 * q;
                        s[1] += ((p >> 16) & 255) as f32 * q;
                        s[2] += ((p >> 8) & 255) as f32 * q;
                        s[3] += (p & 255) as f32 * q;
                    }
                }
                let s = s.map(|v| v / area);
                if s[0] < 0.5 {
                    continue;
                }
                let c = |v: f32| (v.round() as u32).min(255);
                let p = c(s[0]) << 24 | c(s[1]) << 16 | c(s[2]) << 8 | c(s[3]);
                let p = if k >= 1.0 { p } else { scale_premul(p, k) };
                self.blend_at(dst + dx, p);
            }
        }
    }

    /// увеличение: цвет между четырьмя соседними пикселями исходника, края — долей покрытия
    fn image_grow(&mut self, img: &Img, (x, y, w, h): (f32, f32, f32, f32), k: f32) {
        let x0 = (x.floor() as i32).max(self.clip.x - self.ox);
        let x1 = ((x + w).ceil() as i32).min(self.clip.right() - self.ox);
        let y0 = (y.floor() as i32).max(self.clip.y - self.oy);
        let y1 = ((y + h).ceil() as i32).min(self.clip.bottom() - self.oy);
        // для точки холста: два соседа, доля второго (0..256) и сколько точки накрыто
        let axis = |d: i32, o: f32, size: f32, n: i32| {
            let s = ((d as f32 + 0.5 - o) * n as f32 / size - 0.5).clamp(0.0, (n - 1) as f32);
            let a = s.floor() as i32;
            let cover = ((d + 1) as f32).min(o + size) - (d as f32).max(o);
            (a as usize, (a + 1).min(n - 1) as usize, ((s - a as f32) * 256.0) as u32, cover.clamp(0.0, 1.0))
        };
        let xs: Vec<_> = (x0..x1).map(|d| axis(d, x, w, img.w)).collect();
        for dy in y0..y1 {
            let (a, b, fy, cy) = axis(dy, y, h, img.h);
            let (up, down) = (a * img.w as usize, b * img.w as usize);
            let to = (dy + self.oy) as usize * self.w as usize + (x0 + self.ox) as usize;
            for (i, &(l, r, fx, cx)) in xs.iter().enumerate() {
                let quad = [img.px[up + l], img.px[up + r], img.px[down + l], img.px[down + r]];
                let p = if quad == [quad[0]; 4] {
                    quad[0]
                } else {
                    mix_premul(mix_premul(quad[0], quad[1], fx), mix_premul(quad[2], quad[3], fx), fy)
                };
                let k = k * cx * cy;
                if p >> 24 != 0 && k > 0.0 {
                    self.blend_at(to + i, if k >= 1.0 { p } else { scale_premul(p, k) });
                }
            }
        }
    }

    /// картинка в прямоугольник любого размера, всегда сглаженная (обои, обложки)
    pub fn image_scaled(&mut self, img: &Img, r: R, k: f32) {
        if img.w == r.w && img.h == r.h {
            return self.image(img, r.x, r.y, k);
        }
        self.image_smooth(img, r, k);
    }

    /// картинка на весь r без прозрачности (обои на весь экран). Того же размера — копия строк,
    /// на 1080p это ~1 мс; другого — сглаженная
    pub fn image_fast(&mut self, img: &Img, r: R) {
        if !img.valid() || r.empty() {
            return;
        }
        if (img.w, img.h) != (r.w, r.h) {
            return self.image_smooth(img, r, 1.0);
        }
        let o = R::new(r.x + self.ox, r.y + self.oy, r.w, r.h);
        let d = o.inter(&self.clip);
        if d.empty() {
            return;
        }
        let (w, n, iw) = (self.w as usize, d.w as usize, img.w as usize);
        for y in d.y..d.bottom() {
            let row = y as usize * w + d.x as usize;
            let from = (y - o.y) as usize * iw + (d.x - o.x) as usize;
            self.buf[row..row + n].copy_from_slice(&img.px[from..from + n]);
        }
    }

    // ── текст ───────────────────────────────────────────────────────────────
    /// строка от левого края; y — верх строки высотой face.line(). Возвращает ширину.
    pub fn text(&mut self, fonts: &mut Fonts, face: Face, x: i32, y: i32, s: &str, c: C) -> i32 {
        if let Some(sh) = self.text_shade.take() {
            // тень, а не вторая надпись: у крупных цифр она не растёт вместе с кеглем
            let d = (fonts.line(face) / 16).clamp(1, 2);
            self.text(fonts, face, x + d, y + d, s, sh);
            self.text_shade = Some(sh);
        }
        let col = self.eff(c);
        let mut pen = x;
        let base = y + fonts.ascent(face);
        for ch in s.chars() {
            if ch == '\n' {
                continue;
            }
            let g = fonts.glyph(face, ch);
            if let Some(g) = g {
                let gx = pen + g.left;
                let gy = base + g.top;
                if !g.rgba.is_empty() {
                    // цветной (эмодзи): свои цвета, прозрачность панели — как у текста
                    let k = self.opacity;
                    for j in 0..g.h {
                        for i in 0..g.w {
                            let p = g.rgba[(j * g.w + i) as usize];
                            if p >> 24 != 0 {
                                self.put(
                                    gx + i,
                                    gy + j,
                                    if k >= 1.0 { p } else { scale_premul(p, k) },
                                );
                            }
                        }
                    }
                    pen += g.adv;
                    continue;
                }
                let record = if g.smooth && self.text_layer.enabled && g.w > 0 && g.h > 0 {
                    let bounds = R::new(gx + self.ox - 1, gy + self.oy - 1, g.w + 2, g.h + 2)
                        .inter(&self.clip);
                    if bounds.empty() {
                        pen += g.adv;
                        continue;
                    }
                    self.text_layer.begin(
                        self.buf,
                        self.w,
                        bounds,
                        (pen + self.ox, base + self.oy),
                        (face, ch),
                        col,
                    )
                } else {
                    false
                };
                for j in 0..g.h {
                    for i in 0..g.w {
                        let cov = g.cov[(j * g.w + i) as usize];
                        if cov == 0 {
                            continue;
                        }
                        let p = if cov == 255 {
                            col
                        } else {
                            scale_premul(col, cov as f32 / 255.0)
                        };
                        self.put(gx + i, gy + j, p);
                    }
                }
                if record {
                    self.text_layer.end(self.buf, self.w);
                }
                pen += g.adv;
            }
        }
        pen - x
    }

    /// текст, отцентрированный по вертикали в r; обрезается многоточием по ширине r
    pub fn text_in(&mut self, fonts: &mut Fonts, face: Face, r: R, s: &str, c: C) -> i32 {
        let y = r.y + (r.h - fonts.line(face)) / 2;
        if fonts.width(face, s) <= r.w {
            self.text(fonts, face, r.x, y, s, c)
        } else {
            let e = fonts.elide(face, s, r.w);
            self.text(fonts, face, r.x, y, &e, c)
        }
    }
    pub fn text_center(&mut self, fonts: &mut Fonts, face: Face, r: R, s: &str, c: C) -> i32 {
        // влезает — по середине нарисованного, а не шага: цифры в ячейках встают ровно
        if fonts.width(face, s) <= r.w {
            if let Some((lo, w)) = fonts.ink(face, s) {
                let y = r.y + (r.h - fonts.line(face)) / 2;
                return self.text(fonts, face, r.x + (r.w - w) / 2 - lo, y, s, c);
            }
        }
        let w = fonts.width(face, s).min(r.w);
        self.text_in(fonts, face, R::new(r.x + (r.w - w) / 2, r.y, w, r.h), s, c)
    }
    pub fn text_right(&mut self, fonts: &mut Fonts, face: Face, r: R, s: &str, c: C) -> i32 {
        // правый край нарисованного — у края r, без пустого столбца после знака
        if fonts.width(face, s) <= r.w {
            if let Some((lo, w)) = fonts.ink(face, s) {
                let y = r.y + (r.h - fonts.line(face)) / 2;
                return self.text(fonts, face, r.right() - w - lo, y, s, c);
            }
        }
        let w = fonts.width(face, s).min(r.w);
        self.text_in(fonts, face, R::new(r.right() - w, r.y, w, r.h), s, c)
    }
    /// перенос по словам; возвращает высоту
    pub fn text_wrap(
        &mut self,
        fonts: &mut Fonts,
        face: Face,
        r: R,
        s: &str,
        c: C,
        max_lines: usize,
    ) -> i32 {
        let lines = fonts.wrap(face, s, r.w, max_lines);
        let lh = fonts.line(face) + 2;
        for (i, l) in lines.iter().enumerate() {
            self.text(fonts, face, r.x, r.y + i as i32 * lh, l, c);
        }
        lines.len() as i32 * lh
    }

    // ── составные элементы ───────────────────────────────────────────────
    /// шкала-капсула; segments и gap остались от вызовов, где шкала делилась на клетки
    pub fn gauge(&mut self, r: R, _segments: i32, value: f32, c: C, empty: C, _gap: i32) {
        let rad = r.h.min(r.w) as f32 / 2.0;
        self.smooth_rect(r, rad, empty, CLEAR_C, 0.0);
        let v = value.clamp(0.0, 1.0);
        if v > 0.0 {
            let fw = ((r.w as f32 * v).round() as i32).clamp(r.h.min(r.w), r.w);
            self.smooth_rect(R::new(r.x, r.y, fw, r.h), rad, c, CLEAR_C, 0.0);
        }
    }

    /// разделитель бара: одна точка
    pub fn sep(&mut self, x: i32, cy: i32, c: C) {
        self.smooth_rect(R::new(x - 1, cy - 2, 4, 4), 2.0, c, CLEAR_C, 0.0);
    }
}

type Corner = std::rc::Rc<Vec<(u8, u8)>>;

/// Угол скруглённого прямоугольника c×c: сколько из 16 проб пикселя внутри и сколько на обводке
fn corner(c: i32, rad: f32, stroke: f32) -> Corner {
    thread_local! {
        static SEEN: std::cell::RefCell<std::collections::HashMap<(i32, u32, u32), Corner>> = Default::default();
    }
    SEEN.with_borrow_mut(|seen| {
        if seen.len() > 256 {
            seen.clear();
        }
        let made = seen.entry((c, rad.to_bits(), stroke.to_bits())).or_insert_with(|| {
            // расстояние до края со знаком: у угла прямой край сверху и слева
            let sd = |x: f32, y: f32| {
                let (qx, qy) = (rad - x, rad - y);
                qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
            };
            let probe = |i: i32, k: i32| i as f32 + (k as f32 + 0.5) / 4.0;
            let one = |x: i32, y: i32| {
                let (mut n, mut m) = (0, 0);
                for k in 0..16 {
                    let d = sd(probe(x, k % 4), probe(y, k / 4));
                    n += (d <= 0.0) as u8;
                    m += (d <= 0.0 && d > -stroke) as u8;
                }
                (n, m)
            };
            std::rc::Rc::new((0..c * c).map(|i| one(i % c, i / c)).collect())
        });
        made.clone()
    })
}

/// две последние растянутые строки картинки (image_quick, image_cover)
#[derive(Default)]
struct Rows {
    all: [(Option<usize>, Vec<u32>); 2],
}

impl Rows {
    fn get(&mut self, a: usize, b: usize, make: &impl Fn(usize, &mut Vec<u32>)) -> (&[u32], &[u32]) {
        // нижняя строка прошлого раза обычно верхняя в этом
        if self.all[0].0 != Some(a) {
            self.all.swap(0, 1);
        }
        for (slot, i) in self.all.iter_mut().zip([a, b]) {
            if slot.0 != Some(i) {
                make(i, &mut slot.1);
                slot.0 = Some(i);
            }
        }
        (&self.all[0].1, &self.all[1].1)
    }
}

/// между a и b (предумножены), t — 0..256
#[inline]
pub fn mix_premul(a: u32, b: u32, t: u32) -> u32 {
    let s = 256 - t;
    let rb = (((a & 0x00ff_00ff) * s + (b & 0x00ff_00ff) * t) >> 8) & 0x00ff_00ff;
    let ag = (((a >> 8) & 0x00ff_00ff) * s + ((b >> 8) & 0x00ff_00ff) * t) & 0xff00_ff00;
    rb | ag
}

/// src поверх d (оба предумножены)
#[inline]
pub fn over(d: u32, src: u32) -> u32 {
    let sa = src >> 24;
    if sa == 255 {
        return src;
    }
    if sa == 0 {
        return d;
    }
    let inv = 255 - sa;
    let ch = |s: u32| {
        let sv = (src >> s) & 255;
        let dv = (d >> s) & 255;
        ((sv + (dv * inv + 127) / 255).min(255)) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

#[inline]
pub fn scale_premul(p: u32, k: f32) -> u32 {
    let m = |s: u32| ((((p >> s) & 255) as f32 * k).round() as u32).min(255) << s;
    m(24) | m(16) | m(8) | m(0)
}

#[derive(Clone, Copy)]
pub struct BoxStyle {
    pub fill: C,
    pub outline: C,
    /// None — по размеру (auto_radius)
    pub radius: Option<i32>,
    pub stroke: i32,
    pub shadow: i32,
    pub bevel: bool,
    pub pressed: bool,
}

impl BoxStyle {
    pub fn new(fill: C, outline: C) -> BoxStyle {
        BoxStyle {
            fill,
            outline,
            radius: None,
            stroke: 1,
            shadow: 0,
            bevel: false,
            pressed: false,
        }
    }
    pub fn shadow(mut self, s: i32) -> Self {
        self.shadow = s;
        self
    }
    pub fn radius(mut self, r: i32) -> Self {
        self.radius = Some(r);
        self
    }
    pub fn bevel(mut self, b: bool) -> Self {
        self.bevel = b;
        self
    }
    pub fn pressed(mut self, b: bool) -> Self {
        self.pressed = b;
        self
    }
}

pub use crate::glyphs::has_icon;

/// скруглённый прямоугольник под углом: центр, размер, радиус, угол по часовой стрелке (радианы)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub rad: f32,
    pub ang: f32,
}

impl Tilt {
    pub fn new(cx: f32, cy: f32, w: f32, h: f32, rad: f32, ang: f32) -> Tilt {
        Tilt { cx, cy, w, h, rad, ang }
    }
    /// точка экрана в осях самого прямоугольника (начало — центр)
    pub fn local(&self, x: f32, y: f32) -> (f32, f32) {
        let (s, c) = self.ang.sin_cos();
        let (dx, dy) = (x - self.cx, y - self.cy);
        (dx * c + dy * s, -dx * s + dy * c)
    }
    /// расстояние до края со знаком: внутри — меньше нуля
    pub fn dist(&self, x: f32, y: f32) -> f32 {
        let (lx, ly) = self.local(x, y);
        self.dist_local(lx, ly)
    }
    #[inline]
    fn dist_local(&self, lx: f32, ly: f32) -> f32 {
        let rad = self.rad.min(self.w.min(self.h) / 2.0);
        let (qx, qy) = (lx.abs() - (self.w / 2.0 - rad), ly.abs() - (self.h / 2.0 - rad));
        if qx <= 0.0 || qy <= 0.0 {
            qx.max(qy) - rad
        } else {
            (qx * qx + qy * qy).sqrt() - rad
        }
    }
    pub fn holds(&self, x: f32, y: f32) -> bool {
        self.dist(x, y) <= 0.0
    }
    /// рамка по осям экрана, с полями pad
    pub fn bounds(&self, pad: f32) -> R {
        let (s, c) = self.ang.sin_cos();
        let hw = (self.w * c.abs() + self.h * s.abs()) / 2.0 + pad;
        let hh = (self.w * s.abs() + self.h * c.abs()) / 2.0 + pad;
        let (x, y) = ((self.cx - hw).floor() as i32, (self.cy - hh).floor() as i32);
        R::new(x, y, (self.cx + hw).ceil() as i32 - x, (self.cy + hh).ceil() as i32 - y)
    }
}

/// срез прямой: видно только то, где nx·x + ny·y >= at (край сглажен)
#[derive(Clone, Copy, Debug)]
pub struct Half {
    pub nx: f32,
    pub ny: f32,
    pub at: f32,
}

impl Half {
    #[inline]
    fn cover(&self, x: f32, y: f32) -> f32 {
        (self.nx * x + self.ny * y - self.at + 0.5).clamp(0.0, 1.0)
    }
}

/// чем заливать наклонный прямоугольник
#[derive(Clone, Copy)]
pub enum TiltFill<'a> {
    Color(C),
    /// картинка растянута на весь прямоугольник; второе — яркость 0..1
    Img(&'a Img, f32),
}

impl Canvas<'_> {
    /// пиксели рамки, что видны на холсте (в координатах рисунка)
    fn seen(&self, r: R) -> R {
        let c = self.clip;
        r.inter(&R::new(c.x - self.ox, c.y - self.oy, c.w, c.h))
    }

    /// Скруглённый прямоугольник под углом со сглаженным краем; картинка — с билинейной выборкой
    pub fn tilt(&mut self, t: &Tilt, fill: TiltFill, alpha: f32, cut: Option<Half>) {
        let alpha = (alpha * self.opacity).clamp(0.0, 1.0);
        if alpha <= 0.0 || t.w <= 0.0 || t.h <= 0.0 {
            return;
        }
        let b = self.seen(t.bounds(1.0));
        let (s, c) = t.ang.sin_cos();
        let color = match fill {
            TiltFill::Color(col) => col.premul(),
            TiltFill::Img(img, _) if !img.valid() => return,
            TiltFill::Img(..) => 0,
        };
        for y in b.y..b.bottom() {
            let py = y as f32 + 0.5;
            for x in b.x..b.right() {
                let px = x as f32 + 0.5;
                let (dx, dy) = (px - t.cx, py - t.cy);
                let (lx, ly) = (dx * c + dy * s, -dx * s + dy * c);
                let mut cov = (0.5 - t.dist_local(lx, ly)).clamp(0.0, 1.0);
                if let Some(h) = cut {
                    cov *= h.cover(px, py);
                }
                if cov <= 0.0 {
                    continue;
                }
                let src = match fill {
                    TiltFill::Color(_) => color,
                    TiltFill::Img(img, light) => {
                        let u = ((lx / t.w + 0.5) * img.w as f32 - 0.5).clamp(0.0, (img.w - 1) as f32);
                        let v = ((ly / t.h + 0.5) * img.h as f32 - 0.5).clamp(0.0, (img.h - 1) as f32);
                        let (x0, y0) = (u as i32, v as i32);
                        let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
                        let (fx, fy) = (((u - x0 as f32) * 256.0) as u32, ((v - y0 as f32) * 256.0) as u32);
                        let at = |x: i32, y: i32| img.px[(y * img.w + x) as usize];
                        let p = mix_premul(mix_premul(at(x0, y0), at(x1, y0), fx), mix_premul(at(x0, y1), at(x1, y1), fx), fy);
                        if light < 1.0 {
                            let m = |s: u32| (((p >> s) & 255) as f32 * light) as u32;
                            (p & 0xff00_0000) | (m(16) << 16) | (m(8) << 8) | m(0)
                        } else {
                            p
                        }
                    }
                };
                let k = cov * alpha;
                self.put(x, y, if k >= 0.999 { src } else { scale_premul(src, k) });
            }
        }
    }

    /// мягкая тень того же прямоугольника: spread — на сколько расплывается
    pub fn tilt_shadow(&mut self, t: &Tilt, spread: f32, col: C, cut: Option<Half>) {
        if col.a() == 0 || self.opacity <= 0.0 {
            return;
        }
        let src = col.fade(self.opacity).premul();
        let b = self.seen(t.bounds(spread));
        for y in b.y..b.bottom() {
            let py = y as f32 + 0.5;
            for x in b.x..b.right() {
                let px = x as f32 + 0.5;
                let d = t.dist(px, py);
                let q = (0.5 - d / (2.0 * spread)).clamp(0.0, 1.0);
                let mut k = q * q * (3.0 - 2.0 * q);
                if let Some(h) = cut {
                    k *= h.cover(px, py);
                }
                if k > 0.004 {
                    self.put(x, y, scale_premul(src, k));
                }
            }
        }
    }

    /// обводка внутри края; dash > 0 — пунктиром с таким шагом
    pub fn tilt_ring(&mut self, t: &Tilt, width: f32, col: C, dash: f32) {
        if col.a() == 0 || self.opacity <= 0.0 {
            return;
        }
        let src = col.fade(self.opacity).premul();
        let b = self.seen(t.bounds(1.0));
        for y in b.y..b.bottom() {
            for x in b.x..b.right() {
                let (lx, ly) = t.local(x as f32 + 0.5, y as f32 + 0.5);
                let d = t.dist_local(lx, ly);
                let mut k = (0.5 - d).clamp(0.0, 1.0) * (d + width + 0.5).clamp(0.0, 1.0);
                if dash > 0.0 {
                    // вдоль той стороны, что ближе
                    let along = if t.w / 2.0 - lx.abs() < t.h / 2.0 - ly.abs() { ly } else { lx };
                    k *= (((along / dash).rem_euclid(1.0) - 0.5).abs() * dash - dash * 0.22).clamp(0.0, 1.0);
                }
                if k > 0.004 {
                    self.put(x, y, scale_premul(src, k));
                }
            }
        }
    }
}

/// Размер буфера в физических пикселях для логического w×h при масштабе вывода `scale`
/// (1.0, 1.25, 2.0 — из wp_fractional_scale, preferred_scale / 120).
pub fn phys(w: i32, h: i32, scale: f64) -> (i32, i32) {
    (
        ((w as f64) * scale).round().max(1.0) as i32,
        ((h as f64) * scale).round().max(1.0) as i32,
    )
}

/// Пиксельно-точное увеличение (ближайший сосед) логического холста src (w×h) в буфер dst
/// (pw×ph): на 4K с масштабом 2 каждый пиксель шелла — ровно 2×2, без мыла от
/// билинейного растяжения композитором. Дробный масштаб даёт чуть неровные клетки, но чётко.
pub fn upscale(src: &[u32], w: i32, h: i32, dst: &mut [u32], pw: i32, ph: i32) {
    let (w, h, pw, ph) = (w as usize, h as usize, pw as usize, ph as usize);
    if w == 0 || h == 0 || src.len() < w * h || dst.len() < pw * ph {
        return;
    }
    if pw % w == 0 && ph % h == 0 && pw / w == ph / h {
        // целый масштаб: строку растянуть один раз, потом копировать
        let k = pw / w;
        for y in 0..h {
            let row = &src[y * w..y * w + w];
            let first = y * k * pw;
            {
                let out = &mut dst[first..first + pw];
                for (x, &p) in row.iter().enumerate() {
                    out[x * k..x * k + k].fill(p);
                }
            }
            for r in 1..k {
                dst.copy_within(first..first + pw, first + r * pw);
            }
        }
        return;
    }
    let xs: Vec<usize> = (0..pw).map(|x| (x * w / pw).min(w - 1)).collect();
    let mut last = usize::MAX;
    for y in 0..ph {
        let sy = (y * h / ph).min(h - 1);
        let out = y * pw;
        if sy == last {
            dst.copy_within(out - pw..out, out);
            continue;
        }
        last = sy;
        let row = &src[sy * w..sy * w + w];
        for (x, &sx) in xs.iter().enumerate() {
            dst[out + x] = row[sx];
        }
    }
}

/// плашка с выбором скруглённых углов
pub struct RoundBox {
    /// клетка ступеньки, px
    pub cell: i32,
    /// радиус в клетках (1..8)
    pub rad: i32,
    /// какие углы скруглены: левый верх, правый верх, левый низ, правый низ
    pub corners: [bool; 4],
    pub fill: C,
    pub outline: C,
    pub shadow: i32,
}

impl RoundBox {
    fn radius(&self, r: R) -> i32 {
        (self.cell.max(1) * self.rad.max(0) * 3 / 2).min(r.w.min(r.h) / 2)
    }
}

/// радиус плашки по размеру: строки и кнопки — капсулы, карточки и панели — крупные углы
pub fn auto_radius(r: R, shadow: i32) -> i32 {
    let m = r.w.min(r.h);
    if shadow >= 4 && m > 64 {
        28
    } else if m <= 40 {
        m / 2
    } else if m <= 96 {
        20
    } else {
        26
    }
}

#[cfg(test)]
mod rounded_tests {
    use super::*;

    #[test]
    fn appearing_starts_empty_and_ends_untouched() {
        let (w, h) = (94, 61);
        let source = vec![0xffa0_90f0; (w * h) as usize];
        let mut first = source.clone();
        Canvas::new(&mut first, w, h).appear(0.0, 0.5, 0.0);
        assert!(first.iter().all(|&p| p == 0));
        let mut last = source.clone();
        Canvas::new(&mut last, w, h).appear(1.0, 0.5, 0.0);
        assert!(last == source);
        // на полпути середина уже видна, а нижний край ещё не дорос
        let mut mid = source.clone();
        Canvas::new(&mut mid, w, h).appear(0.3, 0.5, 0.0);
        assert!(mid[(h / 2 * w + w / 2) as usize] >> 24 > 100);
        assert_eq!(mid[((h - 1) * w + w / 2) as usize], 0);
        let bg = C::hex(0x261533);
        let mut faded = source.clone();
        Canvas::new(&mut faded, w, h).fade_from(0.0, bg);
        assert!(faded.iter().all(|&p| p == bg.0));
    }

    #[test]
    fn smooth_rect_seam_between_fill_and_stroke_is_opaque() {
        // непрозрачные заливка и обводка: внутри фигуры ни один пиксель не просвечивает, в том
        // числе на стыке, где пиксель делят обе (там было 192 из 255)
        let (w, h) = (40, 30);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut cv = Canvas::new(&mut buf, w, h);
        cv.smooth_rect(
            R::new(2, 2, 36, 26),
            9.0,
            C(0xff20_3040),
            C(0xffa0_b0c0),
            1.5,
        );
        // строка через середину: от края до края только непрозрачные точки
        for x in 3..37 {
            let a = cv.buf[(15 * w + x) as usize] >> 24;
            assert_eq!(a, 255, "x={x}");
        }
    }

    #[test]
    fn images_respect_clip_offset_and_short_buffers() {
        let mut img = Img {
            w: 3,
            h: 2,
            px: vec![],
        };
        let mut buf = [0; 20];
        let mut cv = Canvas::new(&mut buf, 5, 4);
        cv.ox = 1;
        cv.oy = -1;
        cv.push_clip(R::new(1, 2, 2, 1));
        let dest = R::new(0, 0, 6, 4);
        cv.image(&img, 0, 2, 1.0);
        cv.blit(&img, 0, 2);
        cv.image_scaled(&img, dest, 1.0);
        cv.image_smooth(&img, dest, 1.0);
        assert_eq!(cv.buf, &[0; 20]);
        img.px = (1..=6).map(|v| 0xff000000 | v).collect();
        for smooth in [false, true] {
            cv.buf.fill(0);
            if smooth {
                cv.image_smooth(&img, dest, 1.0);
            } else {
                cv.image_scaled(&img, dest, 1.0);
            }
            // между соседними цветами, а не копия одного: клеток нет
            assert!(cv.buf[7..9].iter().all(|p| (0xff000001..=0xff000006).contains(p)));
            assert_eq!(cv.buf.iter().filter(|&&p| p != 0).count(), 2);
        }
        cv.image_scaled(&img, R::new(0, 2, 3, 2), 1.0);
        assert_eq!(&cv.buf[7..9], &img.px[1..3]);
    }

    #[test]
    fn enlarged_picture_has_no_cells() {
        let img = Img { w: 2, h: 1, px: vec![0xff000000, 0xffffffff] };
        let mut buf = [0; 16];
        Canvas::new(&mut buf, 16, 1).image_scaled(&img, R::new(0, 0, 16, 1), 1.0);
        let v: Vec<u32> = buf.iter().map(|p| p & 255).collect();
        assert!(v.windows(2).all(|p| p[0] <= p[1] && p[1] - p[0] < 40), "{v:?}");
        assert!(v.iter().collect::<std::collections::HashSet<_>>().len() > 6);
    }

    #[test]
    fn clearing_a_rectangle_beyond_the_last_row_is_a_noop() {
        let mut buf = [0; 16];
        Canvas::new(&mut buf, 4, 4).clear_rect(R::new(10, 3, 2, 3), C::hex(1));
        assert_eq!(buf, [0; 16]);
    }

    #[test]
    fn blur_stays_inside_round_panel() {
        for (w, h, rad) in [(130, 58, 29), (58, 130, 29), (79, 41, 12), (64, 32, 0)] {
            let mut pixels = vec![0; (w * (h + 8)) as usize];
            let mut cv = Canvas::new(&mut pixels, w, h + 8);
            cv.oy = 8;
            let r = R::new(0, 0, w, h);
            cv.blur_rounded(r, rad);
            cv.smooth_rect(r, rad as f32, C::hex(0), C(0), 0.);
            assert!(cv
                .blur
                .iter()
                .any(|q| q.contains((w / 2) as f64, (h / 2 + 8) as f64)));
            for q in &cv.blur {
                for y in q.y..q.bottom() {
                    for x in q.x..q.right() {
                        assert_eq!(cv.buf[(y * w + x) as usize] >> 24, 255);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod quick_tests {
    use super::*;

    fn picture() -> Img {
        let px = (0..40 * 30).map(|i| 0xff00_0000 | (i * 40) as u32 & 0xff_ffff).collect();
        Img { w: 40, h: 30, px }
    }

    #[test]
    fn quick_image_in_place_is_an_exact_copy_and_stays_inside() {
        let img = picture();
        for cover in [false, true] {
            let mut buf = vec![0u32; 60 * 50];
            let mut cv = Canvas::new(&mut buf, 60, 50);
            if cover { cv.image_cover(&img, 5.0, 7.0, 40.0, 30.0) } else { cv.image_quick(&img, 5.0, 7.0, 40.0, 30.0, 1.0) }
            for y in 0..50 {
                for x in 0..60 {
                    let inside = (5..45).contains(&x) && (7..37).contains(&y);
                    let want = if inside { img.px[(y - 7) * 40 + x - 5] } else { 0 };
                    assert_eq!(buf[y * 60 + x], want, "{cover} {x} {y}");
                }
            }
        }
    }

    /// запомненные углы дают тот же рисунок, что и прямой счёт
    #[test]
    fn remembered_corners_match_the_plain_ones() {
        for (rad, stroke) in [(26.0, 0.0), (12.5, 1.0), (38.0, 2.0), (0.0, 1.0), (7.0, 3.0)] {
            let draw = |stroke: f32| {
                let mut buf = vec![0xff10_2030u32; 120 * 110];
                let mut cv = Canvas::new(&mut buf, 120, 110);
                let line = if stroke < 0.5 { CLEAR_C } else { C::hex(0xffcc00) };
                cv.smooth_rect(R::new(5, 6, 101, 93), rad, C::hex(0x3366ff).alpha(0.8), line, stroke);
                buf
            };
            // чуть дробная обводка идёт прямым счётом по всем пикселям
            let (fast, plain) = (draw(stroke), draw(stroke + 0.002));
            let far = fast.iter().zip(&plain).filter(|(a, b)| (0..4).any(|i| (**a >> (i * 8) & 255).abs_diff(**b >> (i * 8) & 255) > 14)).count();
            assert!(far < 12, "радиус {rad}, обводка {stroke}: разошлось {far}");
        }
    }

    #[test]
    fn half_pixel_shift_softens_the_edge_and_fading_never_overflows() {
        let img = Img { w: 10, h: 10, px: vec![0xffff_ffff; 100] };
        let mut buf = vec![0xff40_8020u32; 20 * 20];
        let mut cv = Canvas::new(&mut buf, 20, 20);
        cv.image_quick(&img, 4.5, 4.0, 10.0, 10.0, 1.0);
        cv.image_quick(&img, 2.0, 2.0, 16.0, 16.0, 0.37);
        assert!(buf.iter().all(|p| p >> 24 >= 250), "фон остаётся непрозрачным");
        let red = |x: usize| buf[8 * 20 + x] >> 16 & 255;
        assert!(red(4) > red(3) && red(4) < red(7));
    }
}

#[cfg(test)]
mod tilt_tests {
    use super::*;

    fn draw(t: Tilt) -> Vec<u32> {
        let mut px = vec![0u32; 100 * 100];
        Canvas::new(&mut px, 100, 100).tilt(&t, TiltFill::Color(C::hex(0xffffff)), 1.0, None);
        px
    }

    /// без наклона — тот же рисунок, что и обычная скруглённая заливка (с точностью до сглаживания)
    #[test]
    fn flat_tilt_matches_a_plain_rounded_rect() {
        let a = draw(Tilt::new(50.0, 50.0, 60.0, 80.0, 15.0, 0.0));
        let mut b = vec![0u32; 100 * 100];
        Canvas::new(&mut b, 100, 100).smooth_rect(R::new(20, 10, 60, 80), 15.0, C::hex(0xffffff), C(0), 0.0);
        let off: u32 = a.iter().zip(&b).map(|(a, b)| (a >> 24).abs_diff(b >> 24)).max().unwrap();
        assert!(off < 70, "{off}");
        let area = |v: &[u32]| v.iter().map(|p| (p >> 24) as f32 / 255.0).sum::<f32>();
        assert!((area(&a) - area(&b)).abs() < 8.0, "{} {}", area(&a), area(&b));
    }

    /// край под углом сглажен: есть доли, а площадь та же
    #[test]
    fn tilted_edge_is_smooth_and_keeps_its_area() {
        let flat = draw(Tilt::new(50.0, 50.0, 40.0, 56.0, 9.0, 0.0));
        let turned = draw(Tilt::new(50.0, 50.0, 40.0, 56.0, 9.0, 0.7));
        let area = |v: &[u32]| v.iter().map(|p| (p >> 24) as f32 / 255.0).sum::<f32>();
        assert!((area(&flat) - area(&turned)).abs() < 12.0);
        assert!(turned.iter().filter(|p| !matches!(**p >> 24, 0 | 255)).count() > 60);
    }

    #[test]
    fn a_cut_hides_one_side() {
        let mut px = vec![0u32; 100 * 100];
        let t = Tilt::new(50.0, 50.0, 60.0, 60.0, 0.0, 0.0);
        Canvas::new(&mut px, 100, 100).tilt(&t, TiltFill::Color(C::hex(0xffffff)), 1.0, Some(Half { nx: 0.0, ny: -1.0, at: -50.0 }));
        assert_eq!((px[30 * 100 + 50] >> 24, px[70 * 100 + 50] >> 24), (255, 0));
    }
}
