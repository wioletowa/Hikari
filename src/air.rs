//! Атмосфера обоев, как в Nothing OS. На столе вместо картинки — её цвета: несколько кусочков обоев
//! расплываются, разлетаются по экрану и застывают мягкими пятнами под зерном. На экране блокировки
//! картинка остаётся чёткой, поэтому вход в систему — переход одного в другое. Места пятен каждый
//! раз новые: после входа и после окна на весь экран.
//!
//! Поле мягкое и считается по редкой сетке, а на экран растягивается здесь же: зерну нужен полный
//! размер, оно же прячет ступени градиента.

use crate::app::{App, SKind, State};
use crate::gfx::Img;
use crate::ui::Ui;
use std::rc::Rc;
use std::time::Instant;

/// кусочков обоев на экране
const N: usize = 5;
/// сетка поля по высоте; по ширине — сколько выйдет по форме экрана
const ROWS: usize = 60;
/// чуть размытая картинка между чёткой и полем
const NEAR: usize = 270;
/// размах зерна, ступеней яркости
const GRAIN: f32 = 7.0;
/// сколько идёт переход от чёткой картинки и простой перелёт на новые места, с
const OPEN: f32 = 2.0;
const HOP: f32 = 1.7;
/// за столько чёткая картинка успевает расплыться
const MELT: f32 = 0.45;

type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k)
}

fn far(a: Rgb, b: Rgb) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

fn smooth(k: f32) -> f32 {
    let k = k.clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// трогается мягко, садится долго
fn glide(k: f32) -> f32 {
    1.0 - (1.0 - smooth(k)).powf(2.4)
}

/// цвета по сетке; крайние точки лежат на краях экрана
struct Grid {
    w: usize,
    h: usize,
    px: Vec<Rgb>,
}

impl Grid {
    /// картинка, обрезанная под экран так же, как её кладут обои
    fn of(img: &Img, ratio: f32, h: usize) -> Grid {
        let w = ((h - 1) as f32 * ratio).round() as usize + 1;
        let (iw, ih) = (img.w as f32, img.h as f32);
        let k = (ratio / iw).max(1.0 / ih);
        let (vw, vh) = (ratio / k, 1.0 / k);
        let (x0, y0) = ((iw - vw) / 2.0, (ih - vh) / 2.0);
        let (sx, sy) = (vw / (w - 1) as f32, vh / (h - 1) as f32);
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut c = [0.0; 3];
                for i in 0..9 {
                    let at = |c: f32, step: f32, o: i32, top: i32| ((c + (o - 1) as f32 * step / 3.0) as i32).clamp(0, top - 1);
                    let ix = at(x0 + x as f32 * sx, sx, i % 3, img.w);
                    let iy = at(y0 + y as f32 * sy, sy, i / 3, img.h);
                    let p = img.px[(iy * img.w + ix) as usize];
                    for (c, s) in c.iter_mut().zip([16, 8, 0]) {
                        *c += (p >> s & 255) as f32 / 9.0;
                    }
                }
                px.push(c);
            }
        }
        Grid { w, h, px }
    }

    /// три прохода средним по строкам и столбцам
    fn blur(mut self, rad: usize) -> Grid {
        for _ in 0..3 {
            for _ in 0..2 {
                // на выходе сетка повёрнута, второй такой проход возвращает её на место
                let (w, h) = (self.w, self.h);
                let mut out = vec![[0.0; 3]; w * h];
                let n = (2 * rad + 1) as f32;
                for y in 0..h {
                    let row = &self.px[y * w..(y + 1) * w];
                    let get = |i: isize| row[i.clamp(0, w as isize - 1) as usize];
                    let mut sum = [0.0; 3];
                    for i in -(rad as isize)..=rad as isize {
                        (0..3).for_each(|c| sum[c] += get(i)[c]);
                    }
                    for x in 0..w {
                        out[x * h + y] = sum.map(|v| v / n);
                        let (a, b) = (get((x + rad + 1) as isize), get(x as isize - rad as isize));
                        (0..3).for_each(|c| sum[c] += a[c] - b[c]);
                    }
                }
                self = Grid { w: h, h: w, px: out };
            }
        }
        self
    }

    /// цвет в точке; единица — высота экрана
    fn at(&self, x: f32, y: f32) -> Rgb {
        let s = (self.h - 1) as f32;
        let (x, y) = ((x * s).clamp(0.0, (self.w - 1) as f32), (y * s).clamp(0.0, s));
        let (i, j) = ((x as usize).min(self.w - 2), (y as usize).min(self.h - 2));
        let p = |i: usize, j: usize| self.px[j * self.w + i];
        let (fx, fy) = (x - i as f32, y - j as f32);
        mix(mix(p(i, j), p(i + 1, j), fx), mix(p(i, j + 1), p(i + 1, j + 1), fx), fy)
    }
}

/// простой генератор: места пятен и зерно
struct Dice(u64);

impl Dice {
    fn new() -> Dice {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Dice(t | 1)
    }

    /// от a до b
    fn roll(&mut self, a: f32, b: f32) -> f32 {
        // splitmix64: соседние броски не связаны, иначе в зерне проступает косой узор
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        a + (b - a) * (((z ^ z >> 31) >> 40) as f32 / (1u64 << 24) as f32)
    }
}

/// где пятно: середина, размер, сплюснутость, поворот, плотность
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot([f32; 6]);

/// кусочек обоев: откуда взят и какого он цвета
#[derive(Clone, Copy)]
struct Piece {
    from: (f32, f32),
    color: Rgb,
}

pub struct Air {
    ratio: f32,
    /// чем похожа на другую картинку: перечитанные те же обои атмосферу не сбрасывают
    print: Vec<Rgb>,
    /// чуть размытая картинка: нужна только на пути от чёткой к пятнам, в покое её нет (1.5 МБ)
    near: Option<Grid>,
    soft: Grid,
    ground: Rgb,
    pieces: [Piece; N],
    was: [Spot; N],
    to: [Spot; N],
    /// в какую сторону пятно огибает прямой путь
    bend: [f32; N],
    /// перелёт: когда начался и с чёткой ли картинки
    fly: Option<(Instant, bool)>,
    /// застывшее поле без зерна: по нему меряют цвет букв у виджетов
    pub still: Rc<Img>,
}

/// Грубый отпечаток картинки: средний цвет клеток. Именно средний, а не цвет редких точек: у полной
/// картинки и её уменьшенной копии (wall_park) точки разные, и те же обои казались бы новыми
fn print(img: &Img, ratio: f32) -> Vec<Rgb> {
    const FINE: usize = 40;
    let rows = 9;
    let cols = (rows as f32 * ratio).round().max(1.0) as usize;
    let (iw, ih) = (img.w as f32, img.h as f32);
    let k = (ratio / iw).max(1.0 / ih);
    let (vw, vh) = (ratio / k, 1.0 / k);
    let (x0, y0) = ((iw - vw) / 2.0, (ih - vh) / 2.0);
    let (nx, ny) = (cols * FINE, rows * FINE);
    let mut px = vec![[0.0; 3]; cols * rows];
    for y in 0..ny {
        let iy = ((y0 + (y as f32 + 0.5) / ny as f32 * vh) as i32).clamp(0, img.h - 1);
        for x in 0..nx {
            let ix = ((x0 + (x as f32 + 0.5) / nx as f32 * vw) as i32).clamp(0, img.w - 1);
            let p = img.px[(iy * img.w + ix) as usize];
            let cell: &mut Rgb = &mut px[y / FINE * cols + x / FINE];
            for (c, s) in cell.iter_mut().zip([16, 8, 0]) {
                *c += (p >> s & 255) as f32 / (FINE * FINE) as f32;
            }
        }
    }
    px
}

/// Кусочки, непохожие друг на друга, и основной цвет — тот, которого больше всего
fn pick(soft: &Grid) -> (Rgb, [Piece; N]) {
    let (cw, ch) = (10, 6);
    let s = (soft.h - 1) as f32;
    let width = (soft.w - 1) as f32 / s;
    let cells: Vec<Piece> = (0..cw * ch)
        .map(|i| {
            let from = ((i % cw) as f32 + 0.5, (i / cw) as f32 + 0.5);
            let from = (from.0 / cw as f32 * width, from.1 / ch as f32);
            Piece { from, color: soft.at(from.0, from.1) }
        })
        .collect();
    // сколько вокруг таких же: случайная мелочь не должна занять пол-экрана
    let mass: Vec<f32> = cells
        .iter()
        .map(|a| cells.iter().map(|b| (-(far(a.color, b.color) / 34.0).powi(2)).exp()).sum::<f32>() / cells.len() as f32)
        .collect();
    let best = (0..cells.len()).max_by(|a, b| mass[*a].total_cmp(&mass[*b])).unwrap_or(0);
    let ground = cells[best].color;
    let mut near: Vec<f32> = cells.iter().map(|c| far(c.color, ground) + 1.0).collect();
    let pieces = [0; N].map(|_| {
        let score = |i: usize| near[i] * (0.25 + mass[i]);
        let i = (0..cells.len()).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(0);
        for (n, c) in near.iter_mut().zip(&cells) {
            *n = n.min(far(c.color, cells[i].color) + 0.01);
        }
        cells[i]
    });
    (ground, pieces)
}

/// Новые места: из многих бросков берётся самый далёкий от уже занятых
fn scatter(d: &mut Dice, ratio: f32) -> [Spot; N] {
    let mut all: Vec<Spot> = vec![];
    for _ in 0..N {
        let spot = (0..14)
            .map(|_| {
                let (x, y) = (d.roll(-0.05, ratio + 0.05), d.roll(-0.08, 1.08));
                let room = all.iter().map(|s| (s.0[0] - x).hypot((s.0[1] - y) * 1.3)).fold(9.0, f32::min);
                (room, x, y)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or((0.0, 0.0), |s| (s.1, s.2));
        all.push(Spot([spot.0, spot.1, d.roll(0.34, 0.60), d.roll(0.55, 1.0), d.roll(-1.6, 1.6), d.roll(0.80, 1.0)]));
    }
    std::array::from_fn(|i| all[i])
}

impl Air {
    pub fn new(img: &Img, ratio: f32) -> Air {
        let near = Some(Grid::of(img, ratio, NEAR).blur(3));
        let soft = Grid::of(img, ratio, ROWS).blur(3);
        let (ground, pieces) = pick(&soft);
        let mut d = Dice::new();
        let mut a = Air {
            ratio,
            print: print(img, ratio),
            near,
            soft,
            ground,
            pieces,
            was: [Spot([0.0; 6]); N],
            to: scatter(&mut d, ratio),
            bend: [0.0; N],
            fly: None,
            still: Rc::new(Img { w: 0, h: 0, px: vec![] }),
        };
        a.was = a.home();
        a.settle();
        a
    }

    /// та же ли это картинка для экрана той же формы
    pub fn fits(&self, img: &Img, ratio: f32) -> bool {
        let p = print(img, ratio);
        (ratio - self.ratio).abs() < 0.01
            && p.len() == self.print.len()
            && p.iter().zip(&self.print).map(|(a, b)| far(*a, *b)).sum::<f32>() / (p.len() as f32) < 5.0
    }

    /// пятна там, откуда кусочки взяты
    fn home(&self) -> [Spot; N] {
        self.pieces.map(|p| Spot([p.from.0, p.from.1, 0.13, 1.0, 0.0, 0.0]))
    }

    fn settle(&mut self) {
        let g = self.field(1.0, &self.to, 180);
        let px = g.px.iter().map(|c| 0xff000000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
        self.still = Rc::new(Img { w: g.w as i32, h: g.h as i32, px });
    }

    /// раскидать заново: sharp — от чёткой картинки, иначе с тех мест, где пятна сейчас
    pub fn hop(&mut self, sharp: bool, animated: bool) {
        self.was = if sharp { self.home() } else { self.spots() };
        let mut d = Dice::new();
        self.to = scatter(&mut d, self.ratio);
        self.bend = [0; N].map(|_| d.roll(0.18, 0.42) * if d.roll(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 });
        self.fly = animated.then(|| (Instant::now(), sharp));
        self.settle();
    }

    /// перед уходом от чёткой картинки: размытая копия, если её уже отпустили
    fn warm(&mut self, img: &Img) {
        if self.near.is_none() {
            self.near = Some(Grid::of(img, self.ratio, NEAR).blur(3));
        }
    }

    /// летит ли ещё
    pub fn flying(&self) -> bool {
        self.fly.is_some_and(|(at, sharp)| at.elapsed().as_secs_f32() < if sharp { OPEN } else { HOP })
    }

    /// прошедшая доля перелёта
    fn way(&self) -> f32 {
        self.fly.map_or(1.0, |(at, sharp)| {
            let (wait, all) = if sharp { (0.18, OPEN) } else { (0.0, HOP) };
            glide((at.elapsed().as_secs_f32() - wait) / (all - wait))
        })
    }

    fn spots(&self) -> [Spot; N] {
        self.spots_at(self.way())
    }

    fn spots_at(&self, k: f32) -> [Spot; N] {
        std::array::from_fn(|i| {
            let (a, b) = (self.was[i].0, self.to[i].0);
            let mut s: [f32; 6] = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * k);
            // путь выгнут: кусочки кружат, а не едут по линейке
            let arc = (k * std::f32::consts::PI).sin() * self.bend[i];
            s[0] += (a[1] - b[1]) * arc;
            s[1] += (b[0] - a[0]) * arc;
            // плотность набирает раньше, чем доедет
            s[5] = a[5] + (b[5] - a[5]) * smooth(k * 3.0);
            Spot(s)
        })
    }

    /// Поле цвета. loose: 0 — это ещё размытая картинка, 1 — только пятна на основном цвете
    fn field(&self, loose: f32, spots: &[Spot; N], h: usize) -> Grid {
        let w = ((h - 1) as f32 * self.ratio).round() as usize + 1;
        let turn = spots.map(|s| s.0[4].sin_cos());
        let s = 1.0 / (h - 1) as f32;
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            let y = y as f32 * s;
            // книзу основной цвет чуть темнее: плоская заливка мертва
            let ground = self.ground.map(|c| c * (1.02 - 0.16 * y));
            for x in 0..w {
                let x = x as f32 * s;
                let mut c = if loose < 1.0 { mix(self.soft.at(x, y), ground, loose) } else { ground };
                for ((p, s), (sin, cos)) in self.pieces.iter().zip(spots).zip(turn) {
                    let (dx, dy) = (x - s.0[0], y - s.0[1]);
                    let (u, v) = ((dx * cos + dy * sin) / s.0[2], (dy * cos - dx * sin) / (s.0[2] * s.0[3]));
                    let d = u * u + v * v;
                    if d > 7.0 {
                        continue;
                    }
                    let own = if loose < 1.0 { mix(self.soft.at(p.from.0 + dx * 0.6, p.from.1 + dy * 0.6), p.color, loose) } else { p.color };
                    c = mix(c, own, (-d).exp() * s.0[5]);
                }
                px.push(c);
            }
        }
        Grid { w, h, px }
    }
}

/// зерно: один квадрат, положенный плиткой
fn grain() -> &'static [f32; 65536] {
    static TILE: std::sync::OnceLock<Box<[f32; 65536]>> = std::sync::OnceLock::new();
    TILE.get_or_init(|| {
        let mut d = Dice(0x9e37_79b9_7f4a_7c15);
        let mut t = Box::new([0.0; 65536]);
        // сумма бросков — почти колокол, без резких выбросов
        t.iter_mut().for_each(|v| *v = (0..4).map(|_| d.roll(-1.0, 1.0)).sum::<f32>() * 0.5);
        t
    })
}

/// положить сетку на весь холст с плотностью k и зерном размаха noise
fn lay(buf: &mut [u32], w: usize, h: usize, g: &Grid, k: f32, noise: f32) {
    hikari_px::field::lay(buf, (w, h), (&g.px, g.w, g.h), k, grain(), noise);
}

/// Обои стола: заперто — чёткая картинка, иначе атмосфера. false — её для этого выхода ещё нет
pub fn draw(ui: &mut Ui, st: &State, out: &str, img: &Img, w: i32, h: i32) -> bool {
    let Some(a) = st.air.get(out).filter(|_| st.set.wall_air) else { return false };
    if st.locked {
        crate::wall::cover(ui, img, w, h);
        return true;
    }
    let secs = a.fly.filter(|f| f.1 && a.flying()).map(|f| f.0.elapsed().as_secs_f32());
    paint(ui, a, img, (w, h), secs, a.way());
    ui.anim |= a.flying();
    true
}

/// secs — сколько прошло от чёткой картинки (None — её уже не видно), way — доля перелёта
fn paint(ui: &mut Ui, a: &Air, img: &Img, (w, h): (i32, i32), secs: Option<f32>, way: f32) {
    let (uw, uh) = (w as usize, h as usize);
    let melt = secs.map_or(1.0, |s| (s / MELT).min(1.0));
    if melt < 0.5 {
        // сперва картинка теряет резкость
        crate::wall::cover(ui, img, w, h);
        if let Some(near) = &a.near {
            lay(ui.cv.buf, uw, uh, near, smooth(melt * 2.0), 0.0);
        }
        return;
    }
    let loose = if secs.is_some() { smooth(way * 1.5) } else { 1.0 };
    let field = a.field(loose, &a.spots_at(way), ROWS);
    if let Some(near) = a.near.as_ref().filter(|_| melt < 1.0) {
        lay(ui.cv.buf, uw, uh, near, 1.0, 0.0);
    }
    lay(ui.cv.buf, uw, uh, &field, smooth(melt * 2.0 - 1.0), GRAIN * smooth(melt * 2.0 - 1.0));
}

/// то, что лежит на столе под виджетами: застывшее поле или сама картинка
pub fn under<'a>(st: &'a State, out: &str) -> Option<&'a Img> {
    match st.air.get(out).filter(|_| st.set.wall_air) {
        Some(a) => Some(&a.still),
        None => crate::wall::image_on(st, out),
    }
}

impl App {
    /// Обои сменились или атмосферу включили: собрать её для каждого монитора. Перечитанные те же
    /// обои ничего не меняют
    pub(crate) fn air_sync(&mut self) {
        if !self.st.set.wall_air {
            if !self.st.air.is_empty() {
                self.st.air.clear();
                self.air_changed();
            }
            return;
        }
        let names = self.output_names();
        // монитор пропал ненадолго (сон, кабель): его атмосфера ждёт, а не строится потом заново
        let live = self.st.animations() && !self.st.flow_platform.pause_wallpaper;
        let mut changed = false;
        for out in names {
            let (w, h) = self.output_size(&out);
            if w <= 0 || h <= 0 {
                continue;
            }
            let ratio = w as f32 / h as f32;
            let Some(img) = crate::wall::image_on(&self.st, &out).filter(|i| i.w > 1 && i.h > 1) else { continue };
            if self.st.air.get(&out).is_some_and(|a| a.fits(img, ratio)) {
                continue;
            }
            let mut a = Air::new(img, ratio);
            a.hop(true, live && !self.st.locked);
            self.st.air.insert(out, a);
            changed = true;
        }
        if changed {
            self.air_changed();
        }
    }

    /// на столе теперь другое: обои, слой объекта и цвет букв у виджетов
    fn air_changed(&mut self) {
        self.st.wall_stamp += 1;
        for s in self.surfs.values_mut().filter(|s| matches!(s.kind, SKind::Wall | SKind::WallObj)) {
            s.dirty = true;
            s.frame_pending = false;
        }
        self.widget_contrast();
        self.dirty(&SKind::WallClock);
    }

    /// раскидать пятна заново: sharp — вошли в систему, иначе открылся стол
    pub(crate) fn air_hop(&mut self, sharp: bool) {
        if !self.st.set.wall_air || self.st.air.is_empty() {
            return;
        }
        let live = self.st.animations() && !self.st.flow_platform.pause_wallpaper;
        if sharp {
            self.air_warm();
        }
        self.st.air.values_mut().for_each(|a| a.hop(sharp, live));
        self.air_changed();
    }

    /// размытые копии для ухода от чёткой картинки: хватает и отложенных обоев
    fn air_warm(&mut self) {
        let mut air = std::mem::take(&mut self.st.air);
        for (out, a) in &mut air {
            if let Some(img) = crate::wall::image_on(&self.st, out).filter(|i| i.w > 1 && i.h > 1) {
                a.warm(img);
            }
        }
        self.st.air = air;
    }

    /// заперли: пока стола не видно, положить на него чёткую картинку — вход начнётся с неё
    pub(crate) fn air_lock(&mut self) {
        for a in self.st.air.values_mut() {
            a.fly = None;
        }
        if self.st.set.wall_air {
            // заранее: вход не должен ждать размытия
            self.air_warm();
            for s in self.surfs.values_mut().filter(|s| s.kind == SKind::Wall) {
                s.dirty = true;
                s.frame_pending = false;
            }
        }
    }

    /// кадры перелёта — по таймеру: обои под окнами компоновщик будит редко
    pub(crate) fn air_tick(&mut self) {
        let hidden = self.st.game.fullscreen;
        let mut on = false;
        for a in self.st.air.values_mut().filter(|a| a.fly.is_some()) {
            on = true;
            // долетели или стол закрыт целиком — дорисовать застывшее один раз
            if hidden || !a.flying() {
                a.fly = None;
            }
        }
        // долетели: до следующей блокировки размытая копия не нужна
        if !self.st.locked {
            for a in self.st.air.values_mut().filter(|a| a.fly.is_none()) {
                a.near = None;
            }
        }
        if on {
            for s in self.surfs.values_mut().filter(|s| s.kind == SKind::Wall) {
                s.dirty = true;
                s.frame_pending = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall() -> Img {
        if let Some(i) = std::env::var("LOCK_WALL").ok().and_then(|p| image::open(p).ok()) {
            let i = i.resize_to_fill(1920, 1080, image::imageops::FilterType::Triangle).to_rgb8();
            return Img { w: 1920, h: 1080, px: i.pixels().map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])).collect() };
        }
        // небо, луг и солнце
        let px = (0..640 * 360i32).map(|i| {
            let (x, y) = (i % 640, i / 640);
            if (x - 460).pow(2) + (y - 90).pow(2) < 2500 { 0xfff2d080 } else if y > 240 { 0xff2f5a38 } else { 0xff3f6fa8 + y as u32 / 4 }
        });
        Img { w: 640, h: 360, px: px.collect() }
    }

    /// обои отложили в уменьшенную копию и перечитали: это те же обои, перелёт не начинается
    #[test]
    fn parked_copy_is_the_same_wallpaper() {
        let ratio = 16.0 / 9.0;
        let mut d = Dice(7);
        // мелкие резкие детали: соседние точки ничего не говорят друг о друге
        let px = (0..1920 * 1080).map(|_| if d.roll(0.0, 1.0) < 0.5 { 0xff10_1820 } else { 0xffe0_d0c0 }).collect();
        let mut all = vec![("шум".to_string(), Img { w: 1920, h: 1080, px })];
        // свои картинки: AIR_WALLS=папка
        if let Some(dir) = std::env::var_os("AIR_WALLS") {
            for p in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
                let Ok(i) = image::open(&p) else { continue };
                let i = i.resize_to_fill(1920, 1080, image::imageops::FilterType::Triangle).to_rgb8();
                let px = i.pixels().map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])).collect();
                all.push((p.file_name().unwrap().to_string_lossy().into(), Img { w: 1920, h: 1080, px }));
            }
        }
        let gap = |a: &[Rgb], b: &[Rgb]| a.iter().zip(b).map(|(a, b)| far(*a, *b)).sum::<f32>() / a.len() as f32;
        for (name, img) in &all {
            let small = crate::wall::shrink(img, 640);
            let was = gap(&Grid::of(img, ratio, 9).px, &Grid::of(&small, ratio, 9).px);
            println!("GAP {name}: точки {was:.1}, средние {:.2}", gap(&print(img, ratio), &print(&small, ratio)));
            assert!(Air::new(&small, ratio).fits(img, ratio), "{name}");
            assert!(Air::new(img, ratio).fits(&small, ratio), "{name}");
        }
        assert!(!Air::new(&wall(), ratio).fits(&all[0].1, ratio));
    }

    /// размытую копию в покое отпускают; перед уходом от чёткой картинки она та же самая
    #[test]
    fn near_is_rebuilt_on_demand() {
        let img = wall();
        let mut a = Air::new(&img, 16.0 / 9.0);
        let was = a.near.take().unwrap().px;
        a.warm(&img);
        assert_eq!(a.near.as_ref().unwrap().px, was);
    }

    #[test]
    fn pieces_come_from_the_wallpaper_and_differ() {
        let a = Air::new(&wall(), 16.0 / 9.0);
        for p in a.pieces {
            assert!(far(p.color, a.soft.at(p.from.0, p.from.1)) < 1.0);
        }
        assert!(far(a.pieces[0].color, a.pieces[1].color) > 20.0);
        // та же картинка в отложенной копии — те же обои, другая — нет
        let img = wall();
        let half = Img { w: img.w / 2, h: img.h / 2, px: (0..img.w / 2 * (img.h / 2)).map(|i| img.px[(i / (img.w / 2) * 2 * img.w + i % (img.w / 2) * 2) as usize]).collect() };
        assert!(a.fits(&half, 16.0 / 9.0) && !a.fits(&half, 1.0));
        let other = Img { w: 2, h: 2, px: vec![0xffaa2020; 4] };
        assert!(!a.fits(&other, 16.0 / 9.0));
    }

    #[test]
    fn hops_start_where_the_spots_are_and_land_elsewhere() {
        let mut a = Air::new(&wall(), 16.0 / 9.0);
        a.hop(false, false);
        let old = a.to;
        a.hop(false, true);
        assert!(a.flying());
        let same = |a: &[Spot; N], b: &[Spot; N]| a.iter().zip(b).all(|(a, b)| a.0.iter().zip(b.0).all(|(a, b)| (a - b).abs() < 0.001));
        assert!(same(&a.was, &old) && same(&a.spots_at(1.0), &a.to));
        assert_ne!(a.to, old);
        // у перелёта от чёткой картинки первый кадр — ещё сама размытая картинка
        a.hop(true, true);
        let g = a.field(0.0, &a.spots_at(0.0), ROWS);
        assert!(far(g.at(0.4, 0.4), a.soft.at(0.4, 0.4)) < 1.0);
    }

    /// раскадровка входа: чёткая картинка → размытие → пятна; и застывшее поле целиком
    #[test]
    fn frames() {
        let (w, h) = (1920, 1080);
        let img = wall();
        let mut a = Air::new(&img, w as f32 / h as f32);
        a.hop(true, true);
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        let t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, false);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut sheet = image::RgbImage::new(480 * 4, 270 * 3);
        let mut worst = 0.0f32;
        for n in 0..12 {
            let secs = n as f32 * OPEN / 11.0;
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            let at = Instant::now();
            paint(&mut ui, &a, &img, (w, h), Some(secs), glide((secs - 0.18) / (OPEN - 0.18)));
            worst = worst.max(at.elapsed().as_secs_f32() * 1000.0);
            drop(ui);
            for (x, y) in (0..270).flat_map(|y| (0..480).map(move |x| (x, y))) {
                let p = buf[((y * 4) * w as u32 + x * 4) as usize];
                sheet.put_pixel(x + n % 4 * 480, y + n / 4 * 270, image::Rgb([(p >> 16) as u8, (p >> 8) as u8, p as u8]));
            }
        }
        println!("кадр атмосферы, худший: {worst:.1} мс");
        // зерно есть, но среднее не уводит
        let g = a.field(1.0, &a.to, ROWS);
        let c = g.at(w as f32 / h as f32 / 2.0, 0.5);
        let mid = |s: u32| (0..64 * 64).map(|i| buf[((h / 2 - 32 + i / 64) * w + w / 2 - 32 + i % 64) as usize] >> s & 255).sum::<u32>() as f32 / 4096.0;
        for (c, s) in c.iter().zip([16, 8, 0]) {
            assert!((c - mid(s)).abs() < 4.0, "{c} {}", mid(s));
        }
        let shades: std::collections::HashSet<u32> = buf[5000..5200].iter().map(|p| p & 255).collect();
        assert!(shades.len() > 5, "зерна нет: {shades:?}");
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            sheet.save(format!("{dir}/air-frames.png")).unwrap();
            let rgb = buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(format!("{dir}/air-still.png")).unwrap();
        }
    }

    /// цена кадра: cargo test --features full frame_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn frame_cost() {
        let (w, h) = (1920, 1080);
        let img = wall();
        let at = Instant::now();
        let mut a = Air::new(&img, w as f32 / h as f32);
        println!("сборка: {:.1} мс", at.elapsed().as_secs_f32() * 1000.0);
        a.hop(true, true);
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        let t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, false);
        let mut buf = vec![0u32; (w * h) as usize];
        // процессор считаем по всем нитям, а не по часам
        let cpu = || {
            // SAFETY: getrusage заполняет переданную структуру
            let u = unsafe {
                let mut u: libc::rusage = std::mem::zeroed();
                libc::getrusage(libc::RUSAGE_SELF, &mut u);
                u
            };
            (u.ru_utime.tv_sec + u.ru_stime.tv_sec) as f32 * 1000.0 + (u.ru_utime.tv_usec + u.ru_stime.tv_usec) as f32 / 1000.0
        };
        let (at, used) = (Instant::now(), cpu());
        for _ in 0..40 {
            std::hint::black_box(a.field(1.0, &a.spots_at(0.5), ROWS));
        }
        println!("поле: {:.1} мс, процессора {:.1} мс", at.elapsed().as_secs_f32() * 25.0, (cpu() - used) / 40.0);
        let g = a.field(1.0, &a.to, ROWS);
        let (at, used) = (Instant::now(), cpu());
        for _ in 0..40 {
            lay(&mut buf, w as usize, h as usize, &g, 1.0, GRAIN);
        }
        println!("на экран: {:.1} мс, процессора {:.1} мс", at.elapsed().as_secs_f32() * 25.0, (cpu() - used) / 40.0);
        for (name, secs, way) in [("картинка теряет резкость", Some(0.1), 0.0), ("размытая → пятна", Some(0.35), 0.1), ("кусочки отрываются", Some(0.7), 0.4), ("перелёт", None, 0.5)] {
            let (at, used) = (Instant::now(), cpu());
            for _ in 0..40 {
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                paint(&mut ui, &a, &img, (w, h), secs, way);
            }
            println!("{name}: {:.1} мс на кадр, процессора {:.1} мс", at.elapsed().as_secs_f32() * 25.0, (cpu() - used) / 40.0);
        }
    }
}
