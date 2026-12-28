// Как пользоваться полкой — живая сценка над её настройками (shelf::tab): файл подносят к бару,
// щёлкают по нему, выбирают каплю формата, он наполняется и делится на два. Рисуется сама, а не
// картинкой: цвета — темы, размер — по окну. Идёт по кругу; щелчок слева — слайд назад, справа —
// вперёд. Кадры — своим таймером, пока страница полки на экране; без анимаций — слайды стоят.
//
// Сцена считается в крупных точках (Z×Z), подписи и курсор — поверх в точках окна.

use crate::app::{App, SKind, State};
use crate::font::px;
use crate::gfx::{Img, C, R};
use crate::theme::{Theme, WHITE};
use crate::ui::{Act, Cur, Ui};
use calloop::timer::{TimeoutAction, Timer};
use std::cell::Cell;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

/// высота сцены в её точках
const H: i32 = 156;
/// события сценария, секунды
const GRAB: f32 = 1.25;
const NEAR: f32 = 2.05;
const DROP: f32 = 2.95;
const TAP: f32 = 4.6;
const PICK: f32 = 6.75;
const FILL: f32 = 7.2;
const FULL: f32 = 9.5;
const SPLIT: f32 = 9.65;
const SHUT: f32 = 12.75;
const END: f32 = 14.0;
/// с какой секунды начинается слайд и какой её миг показать, если анимации выключены
const SLIDES: [f32; 5] = [0.0, 3.15, 4.5, 6.6, 9.5];
const STILLS: [f32; 5] = [2.4, 4.3, 6.4, 8.4, 11.6];
/// спокойнее, чем записан сценарий
const SPEED: f32 = 0.85;
const STEP: Duration = Duration::from_millis(30);
/// проявление слайда после щелчка
const FADE: f32 = 0.22;

/// как быстро перетекают отметки слайдов (доля пути за секунду, e-кратно)
const DOTS: f32 = 9.0;

/// капли: формат, сдвиг от середины, глубина; выбранная — PICKED
const DROPS: [(&str, f32, f32); 5] =
    [("gif", -116.0, 88.0), ("mp3", -60.0, 100.0), ("webm", 0.0, 106.0), ("mp4", 60.0, 100.0), ("wav", 116.0, 88.0)];
const PICKED: usize = 3;
/// имена до и после: одни на всех языках
const NAME: [&str; 2] = ["file.mov", "file.mp4"];
/// середина файла в полке
const FY: f32 = 37.0;
const FW: i32 = 22;
const FH: i32 = 28;

/// путь курсора: миг, сдвиг от середины, y
const PATH: [(f32, f32, f32); 17] = [
    (0.0, 90.0, 136.0),
    (0.35, 90.0, 136.0),
    (1.1, 6.0, 110.0),
    (1.35, 6.0, 110.0),
    (2.75, 6.0, 44.0),
    (3.3, 6.0, 44.0),
    (3.8, 72.0, 112.0),
    (4.05, 72.0, 112.0),
    (4.5, 6.0, 40.0),
    (5.55, 6.0, 40.0),
    (6.4, 64.0, 102.0),
    (6.95, 64.0, 102.0),
    (7.6, 105.0, 122.0),
    (10.4, 105.0, 122.0),
    (11.0, 26.0, 42.0),
    (12.0, 26.0, 42.0),
    (12.75, 90.0, 136.0),
];

const ARROW: [&str; 17] = [
    "#..........", "##.........", "#o#........", "#oo#.......", "#ooo#......", "#oooo#.....", "#ooooo#....", "#oooooo#...",
    "#ooooooo#..", "#oooooooo#.", "#ooooo#####", "#oo#oo#....", "#o#.#oo#...", "##..#oo#...", "#....#oo#..", ".....#oo#..",
    "......##...",
];

#[derive(Default)]
pub struct Demo {
    t: f32,
    last: Option<Instant>,
    jump: Option<Instant>,
    timer: Option<calloop::RegistrationToken>,
    /// отметки слайдов: насколько каждая вытянута и закрашена; к нужному подтягиваются плавно
    dots: [(f32, f32); 5],
    /// сцена не прокручена за край — есть что перерисовывать
    seen: Cell<bool>,
}

fn slide(t: f32) -> usize {
    SLIDES.iter().rposition(|s| t >= *s).unwrap_or(0)
}

/// какими отметкам быть на слайде: текущая длинная, пройденные закрашены
fn dots(now: usize) -> [(f32, f32); 5] {
    std::array::from_fn(|i| ((i == now) as i32 as f32, (i <= now) as i32 as f32))
}

impl Demo {
    /// шаг отметок к своему виду
    fn ease(&mut self, dt: f32) {
        let k = 1.0 - (-dt * DOTS).exp();
        for (d, to) in self.dots.iter_mut().zip(dots(slide(self.t))) {
            *d = (mix(d.0, to.0, k), mix(d.1, to.1, k));
        }
    }
    fn turn(&mut self, d: i32) {
        let n = SLIDES.len() as i32;
        self.t = SLIDES[(slide(self.t) as i32 + d).rem_euclid(n) as usize];
        self.jump = Some(Instant::now());
    }
}

fn sm(x: f32) -> f32 {
    let k = x.clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// от 0 к 1 с перелётом
fn spring(t: f32, f: f32, d: f32) -> f32 {
    if t <= 0.0 { 0.0 } else { 1.0 - (-d * t).exp() * (f * t).cos() }
}

/// мягкое слияние двух полей расстояний: жидкость тянется
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k / 4.0
}

fn cursor_at(t: f32) -> (f32, f32) {
    let i = PATH.iter().rposition(|p| t >= p.0).unwrap_or(0);
    let a = PATH[i];
    let Some(b) = PATH.get(i + 1) else { return (a.1, a.2) };
    let k = sm((t - a.0) / (b.0 - a.0));
    (mix(a.1, b.1, k), mix(a.2, b.2, k))
}

/// скруглённая плашка: середина, половины сторон, радиус
#[derive(Clone, Copy)]
struct Blob(f32, f32, f32, f32, f32);

impl Blob {
    /// расстояние до края (внутри — меньше нуля)
    fn d(&self, x: i32, y: i32) -> f32 {
        let Blob(cx, cy, hw, hh, r) = *self;
        let r = r.min(hw).min(hh);
        let qx = (x as f32 + 0.5 - cx).abs() - hw + r;
        let qy = (y as f32 + 0.5 - cy).abs() - hh + r;
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }
    fn bounds(&self, by: f32) -> [i32; 4] {
        let Blob(cx, cy, hw, hh, _) = *self;
        [cx - hw - by, cy - hh - by, cx + hw + by, cy + hh + by].map(|v| v.round() as i32)
    }
}

struct Pal {
    bg: C,
    dot: C,
    body: C,
    edge: C,
    acc: C,
    hi: C,
    paper: C,
    fold: C,
    ink: C,
    on: C,
    module: C,
}

impl Pal {
    fn new(t: &Theme) -> Pal {
        let o = |c: C| C(c.0 | 0xff00_0000);
        let (bg, acc, text) = (o(t.bg), o(t.red), o(t.text_hi));
        Pal {
            bg: bg.lerp(acc, 0.13).lerp(text, 0.04),
            dot: bg.lerp(acc, 0.19).lerp(text, 0.07),
            body: bg,
            edge: bg.lerp(acc, 0.65),
            acc,
            hi: acc.lerp(text, 0.45),
            paper: bg.lerp(text, 0.88),
            fold: bg.lerp(text, 0.6),
            ink: bg.lerp(text, 0.3),
            on: o(t.on_accent),
            module: bg.lerp(text, 0.2),
        }
    }
}

struct Pic {
    w: i32,
    px: Vec<C>,
}

impl Pic {
    fn dot(&mut self, x: i32, y: i32, c: C, a: f32) {
        if a > 0.0 && (0..self.w).contains(&x) && (0..H).contains(&y) {
            let p = &mut self.px[(y * self.w + x) as usize];
            *p = if a >= 1.0 { c } else { p.lerp(c, a) };
        }
    }
    fn rect(&mut self, x: f32, y: f32, w: i32, h: i32, c: C, a: f32) {
        let (x, y) = (x.round() as i32, y.round() as i32);
        for j in y..y + h {
            for i in x..x + w {
                self.dot(i, j, c, a);
            }
        }
    }
    fn blob(&mut self, b: Blob, c: C, a: f32) {
        let [x0, y0, x1, y1] = b.bounds(1.0);
        for y in y0..=y1 {
            for x in x0..=x1 {
                if b.d(x, y) < 0.0 {
                    self.dot(x, y, c, a);
                }
            }
        }
    }
    /// лист с загнутым углом; fill — докуда налит (None — сухой), k — размер
    #[allow(clippy::too_many_arguments)]
    fn sheet(&mut self, p: &Pal, cx: f32, cy: f32, a: f32, k: f32, fresh: bool, fill: Option<f32>, t: f32) {
        let (base, fold, ink) = if fresh { (p.acc, p.acc.lerp(p.body, 0.4), p.on) } else { (p.paper, p.fold, p.ink) };
        let (w, h) = ((FW as f32 * k).round().max(2.0) as i32, (FH as f32 * k).round().max(2.0) as i32);
        let (ox, oy) = ((cx - w as f32 / 2.0).round() as i32, (cy - h as f32 / 2.0).round() as i32);
        for j in 0..h {
            for i in 0..w {
                let (x, y) = (i * FW / w, j * FH / h);
                let cut = x - (FW - 7);
                if (y < 7 && cut >= y) || (x == 0 && (y == 0 || y == FH - 1)) || (x == FW - 1 && y == FH - 1) {
                    continue;
                }
                let line = match y {
                    6 | 7 => 11,
                    12 | 13 | 16 | 17 => 17,
                    20 | 21 => 13,
                    _ => 0,
                };
                let mut c = if y < 7 && cut >= 0 {
                    fold
                } else if (5..line).contains(&x) {
                    ink
                } else {
                    base
                };
                if let Some(f) = fill {
                    let fx = x as f32;
                    let top = FH as f32 - f * (FH + 3) as f32 + 1.4 * (fx * 0.55 + t * 9.0).sin() + 0.8 * (fx * 0.9 - t * 6.0).sin();
                    let deep = y as f32 - top.round();
                    if deep >= 0.0 {
                        // пузырьки: пять, каждый со своим столбцом и сдвигом
                        let bubble = (0..5).any(|n| {
                            let by = FH as f32 - (t * 22.0 + n as f32 * 9.0) % (FH + 4) as f32;
                            (0..2).contains(&(x - 3 - n * 7 % 17)) && (0..2).contains(&(y - by as i32)) && deep > 3.0
                        });
                        c = if deep < 2.0 || bubble { p.hi } else { c.lerp(p.acc, 0.82) };
                    }
                }
                self.dot(ox + i, oy + j, c, a);
            }
        }
    }
}

/// подпись поверх сцены: текст, середина (в точках сцены), цвет, видимость
type Label = (String, f32, f32, C, f32);

/// кадр сцены шириной w; tw — ширина подписи в точках сцены
fn scene(w: i32, t: f32, p: &Pal, mut tw: impl FnMut(&str) -> f32) -> (Pic, Vec<Label>) {
    let mid = w as f32 / 2.0;
    let mut pic = Pic { w, px: vec![p.bg; (w * H) as usize] };
    let mut labels: Vec<Label> = vec![];
    for y in (6..H).step_by(12) {
        for x in (6..w).step_by(12) {
            pic.rect(x as f32, y as f32, 2, 2, p.dot, 1.0);
        }
    }
    let shut = 1.0 - sm((t - SHUT) / 0.4);
    let open = spring(t - NEAR, 8.5, 5.5) * shut;
    let two = spring(t - SPLIT, 10.0, 5.5) * (1.0 - sm((t - SHUT) / 0.3));
    let wobble: f32 = [DROP, FILL, SPLIT]
        .iter()
        .filter(|q| t > **q)
        .map(|q| 4.5 * (-5.0 * (t - q)).exp() * (17.0 * (t - q)).sin())
        .sum();

    // ── жидкость: бар, его вздутие и капли одним полем ──
    let bar = Blob(mid, 21.0, mid - 14.0, 11.0, 5.0);
    let bulge = (open > 0.01).then(|| {
        let bottom = (32.0 + 30.0 * open + wobble).max(16.0);
        let half = (38.0 + 20.0 * two) * (0.45 + 0.55 * open).min(1.0) - wobble * 0.7;
        Blob(mid, (14.0 + bottom) / 2.0, half.max(1.0), (bottom - 14.0) / 2.0, 13.0)
    });
    // узкое окно: капли ближе друг к другу
    let spread = ((mid - 26.0) / 116.0).min(1.0);
    let mut drops = vec![];
    for (i, (f, dx, dy)) in DROPS.into_iter().enumerate() {
        let late = 0.05 + 0.05 * (i as f32 - 2.0).abs();
        let back = sm((t - PICK - if i == PICKED { 0.12 } else { 0.0 }) / 0.36);
        let out = spring(t - TAP - late, 8.5, 6.0);
        if out <= 0.0 || back >= 1.0 {
            continue;
        }
        let k = out * (1.0 - back);
        let sway = if back == 0.0 { 1.2 * (t * 2.6 + i as f32 * 1.3).sin() } else { 0.0 };
        let half = tw(f) / 2.0;
        let s = (0.35 + 0.65 * k).min(1.0);
        let b = Blob(mid + dx * spread * k, mix(48.0, dy, k) + sway, (half + 8.0) * s, 10.0 * s, 10.0);
        drops.push((i, b, half, k));
    }
    let mut field = vec![99.0f32; pic.px.len()];
    // ниже вздутия жидкости нет: там только капли
    for y in 10..100 {
        for x in 0..w {
            let mut d = if y < 60 { bar.d(x, y) } else { 99.0 };
            if let Some(b) = bulge.filter(|b| (x as f32 - mid).abs() < b.2 + 40.0) {
                d = smin(d, b.d(x, y), 26.0);
            }
            field[(y * w + x) as usize] = d;
        }
    }
    for (_, b, ..) in &drops {
        let [x0, y0, x1, y1] = b.bounds(16.0);
        for y in y0.max(10)..=y1.min(H - 1) {
            for x in x0.max(0)..=x1.min(w - 1) {
                let f = &mut field[(y * w + x) as usize];
                *f = smin(*f, b.d(x, y), 15.0);
            }
        }
    }
    let at = |x: i32, y: i32| if x < 0 || y < 10 { 99.0 } else { field[(y * w + x) as usize] };
    let shade = p.bg.lerp(C::hex(0), 0.3);
    for y in 10..H {
        for x in 0..w {
            let d = at(x, y);
            if d >= 0.0 {
                if at(x - 1, y - 3) < 0.0 {
                    pic.dot(x, y, shade, 1.0);
                }
            } else {
                pic.dot(x, y, if d >= -1.05 || y == 10 { p.edge } else { p.body }, 1.0);
            }
        }
    }

    // ── модули бара: средние уходят вверх, пока полка открыта ──
    let end = mid - 14.0;
    for (x, n) in [(end - 14.0, 12), (end - 32.0, 24), (end - 62.0, 8)] {
        pic.rect(mid - x, 17.0, n, 8, p.module, 1.0);
        pic.rect(mid + x - n as f32, 17.0, n, 8, p.module, 1.0);
    }
    let lift = (open.clamp(0.0, 1.0) * 24.0).round() as i32;
    for (x, n) in [(-44.0, 22), (-16.0, 32), (22.0, 22)] {
        let top = (17 - lift).max(11);
        pic.rect(mid + x, top as f32, n, (25 - lift - top).max(0), p.module, 1.0);
    }

    for (i, b, half, k) in &drops {
        let hot = *i == PICKED && t > 6.2;
        if hot {
            pic.blob(Blob(b.0, b.1, half + 6.0, 8.0, 8.0), p.acc, 1.0);
        }
        let c = if hot { p.on } else { p.paper };
        labels.push((DROPS[*i].0.into(), b.0, b.1, c, sm((k - 0.6) / 0.3)));
    }

    // ── файл ──
    let (cx, cy) = cursor_at(t);
    let gone = sm((t - SHUT + 0.1) / 0.3);
    if t < DROP {
        let hop = sm((t - GRAB) / 0.12);
        let (fx, fy) = if t < 1.35 { (mid, 104.0) } else { (mid + cx - 6.0, cy - 6.0) };
        let a = sm(t / 0.3);
        pic.blob(Blob(fx + 2.0, fy + 3.0 + 2.0 * hop, 11.0, 14.0, 2.0), shade, 0.7 * a);
        pic.sheet(p, fx, fy - 2.0 * hop, a, 1.0, false, None, t);
        labels.push((NAME[0].into(), fx, fy + 24.0, p.paper, a * (1.0 - hop)));
    } else if gone < 1.0 {
        let a = 1.0 - gone;
        if t < SPLIT {
            let q = spring(t - DROP, 9.0, 6.0);
            let y = mix(38.0, FY, q);
            let press = if (0.0..0.09).contains(&(t - TAP)) { 0.9 } else { 1.0 };
            let gulp = if t > FILL { 1.0 + 0.16 * (-6.0 * (t - FILL)).exp() * (16.0 * (t - FILL)).sin() } else { 1.0 };
            let k = press * gulp;
            let fill = (t >= FILL).then(|| 0.06 + 0.94 * ((t - FILL) / (FULL - FILL)).min(1.0).powf(0.9));
            pic.blob(Blob(mid, y, 13.0 * k, 16.0 * k, 3.0), if t > TAP - 0.35 { p.acc } else { p.edge }, 1.0);
            pic.blob(Blob(mid, y, 12.0 * k, 15.0 * k, 2.0), p.body, 1.0);
            pic.sheet(p, mid, y, a, k, false, fill, t);
        } else {
            let (d, s) = (17.0 * two, t - SPLIT);
            let (l, r) = (Blob(mid - d, FY, 11.0, 14.0, 3.0), Blob(mid + d, FY, 11.0, 14.0, 3.0));
            if s < 0.22 {
                // перемычка: файл делится, как капля
                let ([x0, y0, ..], [.., x1, y1]) = (l.bounds(4.0), r.bounds(4.0));
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        if smin(l.d(x, y), r.d(x, y), 16.0) < 0.0 {
                            pic.dot(x, y, p.acc, 1.0);
                        }
                    }
                }
            }
            pic.sheet(p, l.0, FY, a, 1.0, false, None, t);
            pic.blob(Blob(r.0, FY, 13.0, 16.0, 3.0), p.hi, a);
            pic.blob(Blob(r.0, FY, 12.0, 15.0, 2.0), p.body, a);
            pic.sheet(p, r.0, FY, a, 1.0 + 0.2 * (-6.0 * s).exp() * (12.0 * s).cos(), true, None, t);
            if s < 0.6 {
                let far = 16.0 + 46.0 * (1.0 - (-4.0 * s).exp());
                for i in 0..10 {
                    let (sin, cos) = (i as f32 * TAU / 10.0 + 0.3).sin_cos();
                    pic.rect(r.0 + cos * far, FY + 8.0 + sin.abs() * far * 0.75, 2, 2, p.hi, 1.0 - s / 0.6);
                }
            }
        }
        // плашка с именем — как под настоящей полкой
        let done = t > SPLIT;
        let (text, x, c) = if done { (NAME[1], mid + 17.0 * two, p.hi) } else { (NAME[0], mid, p.paper) };
        let vis = if done {
            sm((t - SPLIT - 0.35) / 0.2) * a
        } else {
            sm((t - DROP - 0.25) / 0.2) * (1.0 - sm((t - TAP) / 0.12))
        };
        if vis > 0.0 {
            let half = tw(text) / 2.0 + 8.0;
            pic.blob(Blob(x, 80.0, half, 9.0, 4.0), p.edge, vis);
            pic.blob(Blob(x, 80.0, half - 1.0, 8.0, 3.0), p.body, vis);
            labels.push((text.into(), x, 80.0, c, vis));
        }
    }

    (pic, labels)
}

/// высота сцены в окне при такой ширине
fn zoom(w: i32) -> i32 {
    if w >= 580 { 2 } else { 1 }
}

/// сцена с y на всю ширину вкладки; отдаёт y под ней
pub fn draw(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let z = zoom(b.w);
    let w = b.w / z;
    let r = R::new(b.x, y, w * z, H * z);
    let on_screen = !ui.cv.clip_rect().inter(&R::new(r.x + ui.cv.ox, r.y + ui.cv.oy, r.w, r.h)).empty();
    st.shelf_demo.seen.set(on_screen);
    let half = r.w / 2;
    let sides = [(R::new(r.x, r.y, half, r.h), -1, "left"), (R::new(r.x + half, r.y, r.w - half, r.h), 1, "right")];
    for (s, d, _) in &sides {
        ui.zone(*s, Act::ShelfDemo(*d), Cur::Pointer);
    }
    if !on_screen {
        return r.bottom() + 14;
    }
    let still = !st.animations();
    let t = if still { STILLS[slide(st.shelf_demo.t)] } else { st.shelf_demo.t };
    let p = Pal::new(&ui.t);
    let face = px(16 * z as u16);
    let (pic, labels) = scene(w, t, &p, |s| ui.f.width(face, s) as f32 / z as f32);
    // крупные точки; углы срезаны, как у плашек шелла
    let mut img = Img { w: r.w, h: r.h, px: Vec::with_capacity((r.w * r.h) as usize) };
    for row in pic.px.chunks_exact(w as usize) {
        let from = img.px.len();
        img.px.extend(row.iter().flat_map(|c| std::iter::repeat_n(c.0, z as usize)));
        for _ in 1..z {
            img.px.extend_from_within(from..from + r.w as usize);
        }
    }
    for (cx, cy) in [(0, 0), (r.w - 2, 0), (0, r.h - 2), (r.w - 2, r.h - 2)] {
        for i in 0..4 {
            img.px[((cy + i / 2) * r.w + cx + i % 2) as usize] = 0;
        }
    }
    ui.cv.image(&img, r.x, r.y, 1.0);
    ui.cv.push_clip(r);
    let zf = z as f32;
    for (s, x, y, c, a) in labels {
        let at = R::new(r.x + ((x - 80.0) * zf).round() as i32, r.y + ((y - 10.0) * zf).round() as i32, 160 * z, 20 * z);
        ui.cv.text_center(ui.f, face, at, &s, c.alpha(a));
    }
    if !still {
        pointer(ui, r, w, z, t);
    }
    // где мы: отметки в точках окна, а не сцены — тянутся без ступенек
    let marks = if still { dots(slide(t)) } else { st.shelf_demo.dots };
    let mut x = r.x as f32 + r.w as f32 / 2.0 - 35.0 * zf;
    for (long, lit) in marks {
        let n = (6.0 + 16.0 * long) * zf;
        let (a, e) = (x.round() as i32, (x + n).round() as i32);
        ui.cv.fill(R::new(a, r.bottom() - 10 * z, e - a, 3 * z), p.module.lerp(p.acc, lit));
        x += n + 6.0 * zf;
    }
    // стрелки по краям: под курсором — ярче
    for (s, _, icon) in &sides {
        let c = if ui.hover(*s) { p.acc } else { p.fold.alpha(0.5) };
        let x = if *icon == "left" { r.x + 10 } else { r.right() - 24 };
        ui.cv.icon(icon, x, r.bottom() - 22, 2, c);
    }
    // после щелчка слайд проявляется
    if let Some(k) = st.shelf_demo.jump.map(|j| j.elapsed().as_secs_f32() / FADE).filter(|k| *k < 1.0 && !still) {
        ui.cv.fill(r.inset(2), p.bg.alpha(1.0 - sm(k)));
    }
    ui.cv.pop_clip();
    r.bottom() + 14
}

/// курсор сценки и круг от его щелчка
fn pointer(ui: &mut Ui, r: R, w: i32, z: i32, t: f32) {
    let mid = w as f32 / 2.0;
    let dot = |ui: &mut Ui, x: i32, y: i32, c: C| ui.cv.fill(R::new(r.x + x * z, r.y + y * z, z, z), c);
    for q in [GRAB, TAP, PICK] {
        let s = (t - q) / 0.35;
        if (0.0..1.0).contains(&s) {
            let (x, y) = cursor_at(q);
            let rad = 4.0 + 14.0 * s;
            let n = (rad * 7.0) as i32;
            let mut last = (i32::MIN, 0);
            for i in 0..n {
                let (sin, cos) = (i as f32 * TAU / n as f32).sin_cos();
                let at = ((mid + x + cos * rad) as i32, (y + sin * rad) as i32);
                if at != last {
                    dot(ui, at.0, at.1, ui.t.text_hi.alpha(1.0 - s));
                    last = at;
                }
            }
        }
    }
    let down = (GRAB..DROP).contains(&t) || [TAP, PICK].iter().any(|q| (0.0..0.1).contains(&(t - q)));
    let (x, y) = cursor_at(t);
    let (x, y) = ((mid + x).round() as i32, y.round() as i32 + down as i32);
    for (j, row) in ARROW.iter().enumerate() {
        for (i, c) in row.bytes().enumerate().filter(|c| c.1 != b'.') {
            dot(ui, x + i as i32, y + j as i32, if c == b'#' { C::hex(0x101010) } else { WHITE });
        }
    }
}

impl App {
    fn shelf_demo_visible(&self) -> bool {
        self.st.settings_shown && self.st.stab == "bar" && self.st.bar_ed.shelf && self.st.animations()
    }

    /// пустить сценку с начала, если страница полки открыта; остановится таймер сам
    pub fn shelf_demo_sync(&mut self) {
        if !self.shelf_demo_visible() || self.st.shelf_demo.timer.is_some() {
            return;
        }
        self.st.shelf_demo.t = 0.0;
        self.st.shelf_demo.dots = dots(0);
        self.st.shelf_demo.last = None;
        self.st.shelf_demo.timer = self
            .handle
            .insert_source(Timer::immediate(), |_, _, app: &mut App| {
                if !app.shelf_demo_visible() {
                    app.st.shelf_demo.timer = None;
                    return TimeoutAction::Drop;
                }
                app.shelf_demo_frame();
                TimeoutAction::ToDuration(STEP)
            })
            .ok();
    }

    fn shelf_demo_frame(&mut self) {
        let d = &mut self.st.shelf_demo;
        let now = Instant::now();
        // кадр задержался — сценка не прыгает
        let dt = d.last.replace(now).map_or(0.0, |l| (now - l).as_secs_f32().min(0.1));
        if d.seen.get() {
            d.t = (d.t + dt * SPEED) % END;
            d.ease(dt);
            self.dirty_where(|k| matches!(k, SKind::Settings));
        }
    }

    /// щелчок по сценке: слайд назад или вперёд, дальше играет сама
    pub fn shelf_demo_turn(&mut self, d: i32) {
        self.st.shelf_demo.turn(d);
        self.dirty_where(|k| matches!(k, SKind::Settings));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_draws_at_any_width() {
        let p = Pal::new(&Theme::new(0xc4161c, 1., 1., 0., 1., false));
        for w in [150, 184, 357, 700] {
            for i in 0..(END * 10.0) as i32 {
                let (pic, labels) = scene(w, i as f32 / 10.0, &p, |s| s.chars().count() as f32 * 8.0);
                assert_eq!(pic.px.len(), (w * H) as usize);
                assert!(pic.px.iter().all(|c| c.a() == 255));
                assert!(labels.iter().all(|l| l.1.is_finite() && l.2.is_finite()));
            }
        }
    }

    /// сколько стоит кадр: cargo test --features full demo_frame_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn demo_frame_cost() {
        let p = Pal::new(&Theme::new(0xc4161c, 1., 1., 0., 1., false));
        let at = Instant::now();
        for i in 0..420 {
            std::hint::black_box(scene(357, i as f32 / 30.0, &p, |s| s.chars().count() as f32 * 8.0));
        }
        println!("кадр {:.2} мс", at.elapsed().as_secs_f32() * 1000.0 / 420.0);
    }

    #[test]
    fn dots_glide_to_the_slide() {
        let mut d = Demo { dots: dots(0), t: SLIDES[1], ..Default::default() };
        d.ease(0.03);
        assert!(d.dots[1].0 > 0.05 && d.dots[1].0 < 0.95);
        // пока перетекают, ряд не дышит шириной
        assert!((d.dots.iter().map(|d| d.0).sum::<f32>() - 1.0).abs() < 1e-4);
        for _ in 0..40 {
            d.ease(0.03);
        }
        assert!(d.dots[1].0 > 0.99 && d.dots[0].0 < 0.01);
    }

    #[test]
    fn slides_turn_both_ways_around() {
        let mut d = Demo::default();
        d.turn(-1);
        assert_eq!(slide(d.t), 4);
        d.turn(1);
        assert_eq!(slide(d.t), 0);
        d.t = 5.0;
        d.turn(1);
        assert_eq!(d.t, SLIDES[3]);
        for (i, s) in STILLS.iter().enumerate() {
            assert_eq!(slide(*s), i);
        }
    }
}
