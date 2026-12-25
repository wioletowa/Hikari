// Жидкость хранилки (shelf.rs): бар провисает одной волной, форматы отрываются от него каплями,
// выбранная влетает в файл и наполняет его. Поле гладкое, но собрано из клеток P×P: пока край
// движется, клетки вырастают вразнобой (по Байеру), успокоился — ложатся ровными ступенями.
// Координаты свои: x — вдоль бара (W/2 — его середина), y — вглубь экрана от внешнего края бара. На
// какую сторону это ляжет, решает shelf::View.

use crate::app::BAR_H;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// чётное число клеток: середина поля — на границе двух, и нарисованное не съезжает вбок
pub const W: i32 = 656;
pub const H: i32 = 216;
/// клетка
pub const P: i32 = 4;
/// шаг файлов в ряду и сколько их видно сразу, если место есть
pub const GAP: f32 = 50.0;
pub const SEEN: usize = 6;
pub const NX: i32 = W / P;
const _: () = assert!(NX % 2 == 0);
pub const NY: i32 = (H - BAR_H) / P;
/// рядов клеток в толще бара: нужны раздельному, где плашка раздувается целиком
pub const NB: i32 = BAR_H / P;
const B: f32 = BAR_H as f32;
/// длина склона волны и глубина провиса
const SLOPE: f32 = 150.0;
const DEEP: f32 = 34.0;
/// просвет от края до повисшей капли
const HANG: f32 = 14.0;
/// ширина слияния капли с баром (шейка); заметно меньше HANG, иначе повисшая не отлипнет
const NECK: f32 = 16.0;

/// пружина: q — упругость, z — затухание (меньше 1 — колышется)
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub v: f32,
    pub to: f32,
    pub s: f32,
    q: f32,
    z: f32,
}

impl Spring {
    fn new(v: f32, q: f32, z: f32) -> Spring {
        Spring { v, to: v, s: 0.0, q, z }
    }
    fn at(mut self, to: f32) -> Spring {
        self.to = to;
        self
    }
    /// true — ещё движется; eps — ближе этого уже на месте
    fn step(&mut self, dt: f32, eps: f32) -> bool {
        self.s += ((self.to - self.v) * self.q - 2.0 * self.z * self.q.sqrt() * self.s) * dt;
        self.v += self.s * dt;
        if (self.to - self.v).abs() < eps && self.s.abs() < eps * 4.0 {
            (self.v, self.s) = (self.to, 0.0);
            return false;
        }
        true
    }
}

pub struct Drop {
    pub f: &'static str,
    pub x: Spring,
    pub y: Spring,
    k: Spring,
    /// на сколько ниже первого ряда капель: на коротком баре они в несколько рядов
    row: f32,
    wait: f32,
    /// втягивается обратно
    pub back: bool,
    /// выбрана: летит в файл
    pub go: bool,
}

/// файл в ряду: место (в файлах), размер и уровень жидкости
pub struct Vis {
    pub x: Spring,
    pub k: Spring,
    pub fill: f32,
    drain: bool,
}

struct Job {
    path: PathBuf,
    /// доля готового и сколько времени идёт
    done: f32,
    age: f32,
    /// доля настоящая, от ffmpeg: уровень идёт по ней
    known: bool,
    /// капля уже в файле
    inside: bool,
}

/// что сейчас должно быть: отсюда пружины берут цели
#[derive(Clone, Copy)]
pub struct Aim {
    pub cur: usize,
    pub open: bool,
    pub over: bool,
}

/// что бар сообщил о месте хранилки, px
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Seat {
    /// плашка в покое: середина (от середины бара) и полуширина
    pub mid: i32,
    pub half: i32,
    /// от середины до конца бара
    pub room: i32,
    /// скругление плашки в покое
    pub round: i32,
    /// ушки висящего островка
    pub ears: i32,
}

pub struct Liquid {
    pub deep: Spring,
    half: Spring,
    cx: Spring,
    pub off: Spring,
    /// сдвиг файлов (улетают вверх) и средних модулей бара (въезжают снизу)
    pub up: Spring,
    pub mods: Spring,
    pub drops: Vec<Drop>,
    pub vis: HashMap<PathBuf, Vis>,
    job: Option<Job>,
    at: Option<Instant>,
    pub time: f32,
    pub live: bool,
    /// форму бара уже знаем
    seated: bool,
    /// раздельный бар: вместо волны раздувается средняя плашка
    pub isle: bool,
    /// она у самого края экрана: внешние углы прямые
    pub flush: bool,
    /// где середина плашки в покое (от середины бара): часы по центру, а модули при них — сбоку
    pub mid: f32,
    /// полуширина плашки в покое и сколько места есть до конца бара
    pub base: f32,
    pub room: f32,
    round: f32,
    ears: f32,
    /// рыхлость края: у плашки — только дна, бока всегда ровные
    loose: f32,
    /// бар сбоку: капли лежат поперёк ряда, а не вдоль
    pub side: bool,
}

impl Default for Liquid {
    fn default() -> Liquid {
        Liquid {
            deep: Spring::new(0.0, 130.0, 0.55),
            half: Spring::new(8.0, 120.0, 0.7),
            cx: Spring::new(0.0, 110.0, 0.8),
            off: Spring::new(0.0, 200.0, 0.9),
            up: Spring::new(-70.0, 120.0, 0.78),
            mods: Spring::new(0.0, 130.0, 0.8),
            drops: vec![],
            vis: HashMap::new(),
            job: None,
            at: None,
            time: 0.0,
            live: false,
            seated: false,
            isle: false,
            flush: true,
            mid: 0.0,
            base: 40.0,
            room: W as f32 / 2.0,
            round: 5.0,
            ears: 0.0,
            loose: 0.0,
            side: false,
        }
    }
}

/// плавное слияние двух полей: пока капля близко, к бару тянется шейка
fn melt(a: f32, b: f32, q: f32) -> f32 {
    let h = (q - (a - b).abs()).max(0.0) / q;
    a.min(b) - h * h * q / 4.0
}

/// полуширина дна волны под рядом файлов такой полуширины
fn swell(row: f32) -> f32 {
    (row - 34.0).max(8.0)
}

/// волна: длинные склоны и чуть провисшее дно, без углов
fn wave(x: f32, h: f32, slope: f32, deep: f32) -> f32 {
    let t = ((h + slope - x.abs()) / slope).clamp(0.0, 1.0);
    let u = x / (h + slope);
    B + deep * (t * t * (3.0 - 2.0 * t) * 0.86 + 0.2 * (1.0 - u * u).max(0.0).powi(3))
}

fn pill(x: f32, y: f32, d: &Drop, side: bool) -> f32 {
    let r = 14.0 * (d.k.v * 0.6 + 0.4).min(1.15);
    let w = (14.0 * (d.k.v * 1.6 - 0.6)).max(0.0);
    let (long, short) = if side { (y - d.y.v, x - d.x.v) } else { (x - d.x.v, y - d.y.v) };
    (long.abs() - w).max(0.0).hypot(short) - r
}

const BAYER: [i32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

impl Liquid {
    /// длина склона при такой полуширине дна: на коротком баре круче, чтобы волна не вышла за него
    fn slope(&self, half: f32) -> f32 {
        (self.room - half).clamp(30.0, SLOPE)
    }
    /// край жидкости в x (от середины)
    fn edge(&self, x: f32) -> f32 {
        if self.isle {
            let u = ((x - self.cx.v) / self.half.v.max(1.0)).clamp(-1.0, 1.0);
            return B + self.deep.v * (0.94 + 0.12 * (1.0 - u * u));
        }
        wave(x - self.cx.v, self.half.v, self.slope(self.half.v.max(self.half.to)), self.deep.v)
    }
    fn hang(&self) -> f32 {
        HANG + if self.side { 28.0 } else { 14.0 }
    }
    /// где капле висеть в x: по изгибу края, каким он станет, — средние ниже, крайние выше
    fn level(&self, x: f32) -> f32 {
        // за краями раздутой плашки капли поднимаются той же дугой
        let half = if self.isle { (self.half.to - 24.0).max(0.0) } else { self.half.to };
        wave(x, half, self.slope(half), self.deep.to) + self.hang()
    }
    /// раздутая плашка: скруглённый прямоугольник от внешнего края бара до дна
    /// b — узор клетки (−½…½): сдвигает край того, что сейчас рыхло
    fn blob(&self, x: f32, y: f32, b: f32) -> f32 {
        let swell = (self.deep.v / DEEP).clamp(0.0, 1.0);
        let r = (self.round + (20.0 - self.round).max(0.0) * swell).min(self.half.v);
        let (top, floor) = (if self.flush { -60.0 } else { 0.0 }, self.edge(x));
        // ушки: вогнутая четверть круга у края экрана
        let e = self.ears;
        let ear = if y < e { e - (y * (2.0 * e - y)).max(0.0).sqrt() } else { 0.0 };
        let qx = (x - self.cx.v).abs() - (self.half.v + ear - r);
        let qy = (y - (top + floor) / 2.0).abs() - ((floor - top) / 2.0 - r);
        let amp = if qy > qx && y > (top + floor) / 2.0 { self.shaggy() } else { 0.0 };
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r + b * amp
    }
    /// насколько рыхлый край: чем быстрее движется, тем больше
    pub fn shaggy(&self) -> f32 {
        // почти стоит — край ровный, иначе по нему мигают одиночные клетки
        if self.loose < 1.5 { 0.0 } else { self.loose }
    }
    /// где внутри бара сейчас можно рисовать файлы: от и до (от середины), низ. Край раздутой плашки
    /// рыхлый, поэтому с запасом
    pub fn inside(&self) -> (i32, i32, i32) {
        let half = if self.isle { (self.half.v - 5.0).max(0.0) } else { W as f32 / 2.0 };
        let cx = if self.isle { self.cx.v } else { 0.0 };
        ((cx - half).ceil() as i32, (cx + half).floor() as i32, (B + self.deep.v.max(0.0) * 0.86) as i32)
    }
    /// насколько бар уже вернулся к себе (0 — раздут, 1 — в покое) и где сейчас края плашки
    pub fn eased(&self) -> (f32, i32, i32) {
        let t = 1.0 - (self.deep.v / DEEP).clamp(0.0, 1.0);
        (t, (self.cx.v - self.half.v).floor() as i32, (self.cx.v + self.half.v).ceil() as i32)
    }
    /// сколько файлов помещается между соседними модулями
    pub fn seen(&self) -> usize {
        (((self.room - 12.0) * 2.0 / GAP) as usize).clamp(1, SEEN)
    }

    /// сколько места в самом баре она занимает от середины: волна со склонами (их последние 24 px
    /// почти ровные) или раздутая плашка
    pub fn taken(&self, n: usize, over: bool) -> f32 {
        let row = (n + over as usize).clamp(1, self.seen()) as f32 * GAP / 2.0;
        if self.isle {
            return (row + 14.0).max(self.base).min(self.room.max(40.0));
        }
        let half = swell(row);
        half + self.slope(half) - 24.0
    }

    /// клетка (i, j); j < 0 — в толще бара
    pub fn index(i: i32, j: i32) -> Option<usize> {
        ((0..NX).contains(&i) && (-NB..NY).contains(&j)).then(|| ((j + NB) * NX + i) as usize)
    }

    /// клетки: None — пусто, Some(None) — жидкость бара, Some(Some(i)) — капля i
    pub fn cells(&self) -> Vec<Option<Option<u8>>> {
        let mut out = vec![None; (NX * (NY + NB)) as usize];
        let amp = self.shaggy();
        for i in 0..NX {
            let x = ((i - NX / 2) as f32 + 0.5) * P as f32;
            let e = self.edge(x);
            let lean = 1.0 / 1f32.hypot((self.edge(x + 1.0) - self.edge(x - 1.0)) / 2.0);
            let loose = ((e - B) / 8.0).clamp(0.0, 1.0);
            // узор края зеркальный: слева и справа одинаковый
            let m = if i >= NX / 2 { i - NX / 2 } else { NX / 2 - 1 - i };
            for j in if self.isle { -NB } else { 0 }..NY {
                let y = B + (j as f32 + 0.5) * P as f32;
                let b = (BAYER[((j & 3) * 4 + (m & 3)) as usize] as f32 + 0.5) / 16.0 - 0.5;
                let bar = if self.isle {
                    self.blob(x, y, b)
                } else {
                    (y - e) * lean + b * amp * loose
                };
                let (mut near, mut nd) = (None, f32::MAX);
                for (n, d) in self.drops.iter().enumerate().filter(|d| d.1.wait <= 0.0) {
                    let p = pill(x, y, d, self.side) + b * (d.y.s.abs() * 0.02).min(3.0);
                    if p < nd {
                        (near, nd) = (Some(n as u8), p);
                    }
                }
                let field = if near.is_some() { melt(bar, nd, NECK) } else { bar };
                if field < 0.0 {
                    out[((j + NB) * NX + i) as usize] = Some(near.filter(|_| nd < 0.0));
                }
            }
        }
        if amp > 0.0 {
            self.trim(&mut out);
        }
        out
    }

    /// Рыхлый край — зубцы, а не россыпь: клетки, что держатся за бар лишь уголком или оторвались, —
    /// прочь, дырки внутри — залить
    fn trim(&self, cells: &mut [Option<Option<u8>>]) {
        let mut kept = vec![false; cells.len()];
        let mut todo = vec![];
        for j in -NB..NY {
            for i in 0..NX {
                let Some(n) = Liquid::index(i, j) else { continue };
                // растёт всё от самого бара (у плашки — от её середины) и от капель
                let x = ((i - NX / 2) as f32 + 0.5) * P as f32;
                let root = if self.isle { j == -NB / 2 && (x - self.cx.v).abs() < P as f32 } else { j == 0 };
                if matches!(cells[n], Some(k) if root || k.is_some()) {
                    kept[n] = true;
                    todo.push((i, j));
                }
            }
        }
        while let Some((i, j)) = todo.pop() {
            for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                if let Some(n) = Liquid::index(i + di, j + dj).filter(|&n| cells[n].is_some() && !kept[n]) {
                    kept[n] = true;
                    todo.push((i + di, j + dj));
                }
            }
        }
        for (c, k) in cells.iter_mut().zip(kept) {
            if !k {
                *c = None;
            }
        }
        // пустое, до которого снаружи не дойти, — дырка
        let mut free = vec![false; cells.len()];
        let mut todo: Vec<_> = (0..NX).map(|i| (i, NY - 1)).collect();
        todo.extend((-NB..NY).flat_map(|j| [(0, j), (NX - 1, j)]));
        while let Some((i, j)) = todo.pop() {
            if let Some(n) = Liquid::index(i, j).filter(|&n| cells[n].is_none() && !free[n]) {
                free[n] = true;
                todo.extend([(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)]);
            }
        }
        let from = if self.isle { 0 } else { (NB * NX) as usize };
        for (c, free) in cells.iter_mut().zip(free).skip(from) {
            if c.is_none() && !free {
                *c = Some(None);
            }
        }
    }

    /// цели пружин и шаг времени от прошлого кадра
    pub fn tick(&mut self, items: &[PathBuf], aim: Aim, speed: f32, anim: bool) {
        let now = Instant::now();
        // файл наливается редкими кадрами (pouring): время между ними идёт целиком
        let most = if self.job.is_some() { 0.1 } else { 1.0 / 30.0 };
        let dt = self.at.replace(now).map_or(1.0 / 60.0, |a| (now - a).as_secs_f32()).min(most);
        self.step(items, aim, if anim { dt / speed.max(0.1) } else { 10.0 });
        if !self.live && self.job.is_none() {
            self.at = None;
        }
    }
    /// файл наливается: пружины стоят, движутся только рябь и уровень — хватает редких кадров (tick.rs)
    pub fn pouring(&self) -> bool {
        self.job.is_some()
    }

    pub fn step(&mut self, items: &[PathBuf], aim: Aim, dt: f32) {
        let n = items.len();
        let seen = self.seen();
        let shown = (n + aim.over as usize).clamp(1, seen) as f32;
        self.deep.to = match (aim.open, aim.over) {
            (false, _) => 0.0,
            (_, true) => DEEP + 10.0,
            _ => DEEP,
        };
        self.half.to = match (self.isle, aim.open) {
            (true, true) => self.taken(n, aim.over),
            (true, false) => self.base,
            (_, true) => swell(shown * GAP / 2.0),
            _ => 8.0,
        };
        // открытая — посередине, где файлы; закрытая возвращается ровно на место плашки
        self.cx.to = if self.isle && !aim.open { self.mid } else { 0.0 };
        self.up.to = if aim.open { 0.0 } else { -70.0 };
        self.mods.to = if aim.open { -B - 4.0 } else { 0.0 };
        let side = (seen as f32 - 1.0) / 2.0;
        // открывается — с раскачкой, закрывается — сразу на место: проскочив его, плашка на миг
        // становилась меньше самой себя
        for (s, q, z) in [
            (&mut self.deep, 130.0, 0.55),
            (&mut self.half, 120.0, 0.7),
            (&mut self.cx, 110.0, 0.8),
            (&mut self.mods, 130.0, 0.8),
        ] {
            (s.q, s.z) = if aim.open { (q, z) } else { (200.0, 1.0) };
        }
        if self.isle {
            // вширь плашка не качается: её бока ездили бы туда-сюда
            (self.half.z, self.cx.z) = (1.0, 1.0);
        }
        self.off.to = if n > seen {
            (aim.cur as f32).clamp(side, n as f32 - 1.0 - side)
        } else {
            (n as f32 - 1.0 + aim.over as u8 as f32) / 2.0
        };
        self.vis.retain(|p, _| items.contains(p));
        for (i, p) in items.iter().enumerate() {
            let v = self.vis.entry(p.clone()).or_insert_with(|| Vis {
                x: Spring::new(i as f32, 150.0, 0.6),
                k: Spring::new(1.0, 190.0, 0.42),
                fill: 0.0,
                drain: false,
            });
            v.x.to = i as f32;
        }
        self.time += dt.min(0.1);
        // мелкими шагами: жёсткая пружина на длинном кадре разлетелась бы
        let mut left = dt;
        let mut moving = true;
        while left > 0.0 && (moving || self.job.is_some()) {
            let u = left.min(1.0 / 120.0);
            left -= u;
            moving = false;
            for s in [&mut self.deep, &mut self.half, &mut self.cx, &mut self.up, &mut self.mods] {
                moving |= s.step(u, 0.05);
            }
            if !aim.open && self.deep.v < 0.0 {
                (self.deep.v, self.deep.s) = (0.0, 0.0);
            }
            // от скорости, но спадает плавно: плашка покачивается, и без этого край на каждом качке
            // разглаживался бы и рыхлел заново
            let mut rush = self.deep.s.abs() * 0.09;
            if !self.isle {
                rush += self.half.s.abs() * 0.03 + self.cx.s.abs() * 0.02;
            }
            self.loose = (self.loose * (-5.0 * u).exp()).max(rush.min(22.0));
            moving |= self.shaggy() > 0.0;
            moving |= self.off.step(u, 0.004);
            for v in self.vis.values_mut() {
                moving |= v.x.step(u, 0.004) | v.k.step(u, 0.004);
                if v.drain {
                    v.fill = (v.fill - u * 1.3).max(0.0);
                    v.drain = v.fill > 0.0;
                    moving = true;
                }
            }
            self.flow(u);
            moving |= !self.drops.is_empty() && self.drops.iter().any(|d| d.back || d.go || d.wait > 0.0 || d.stirs());
        }
        // закрытой ждать конвертацию незачем: бару пора обратно к обычной толщине
        // Закрытая уже села на место на глаз: последние доли пикселя не ждём, иначе бар ещё секунды
        // стоит в её форме, а потом дёргается в свою
        let near = |s: &Spring, d: f32| (s.v - s.to).abs() < d && s.s.abs() < d * 12.0;
        if !aim.open
            && self.drops.is_empty()
            && near(&self.deep, 1.0)
            && near(&self.half, 1.5)
            && near(&self.cx, 1.5)
            && near(&self.mods, 0.5)
            && near(&self.up, 8.0)
            && self.shaggy() == 0.0
        {
            for s in [&mut self.deep, &mut self.half, &mut self.cx, &mut self.up, &mut self.mods] {
                (s.v, s.s) = (s.to, 0.0);
            }
            self.loose = 0.0;
            moving = false;
        }
        // готовый файл доливается до конца плавно
        self.live = moving || (aim.open && self.job.as_ref().is_some_and(|j| j.done >= 1.0));
    }

    /// капли и наполнение файла
    fn flow(&mut self, u: f32) {
        let mut kick = 0.0;
        // бар провис иначе (файлов стало больше) — капли переезжают следом
        let levels: Vec<f32> = self.drops.iter().map(|d| self.level(d.x.to) + d.row).collect();
        for (d, level) in self.drops.iter_mut().zip(levels) {
            d.wait -= u;
            if d.wait > 0.0 {
                continue;
            }
            if !d.back && !d.go {
                d.y.to = level;
            }
            d.x.step(u, 0.05);
            d.y.step(u, 0.05);
            d.k.step(u, 0.004);
        }
        // выбранная влетела: файл подпрыгнул, поверхность качнулась
        let landed = self.drops.iter().any(|d| d.go && d.y.v < B + 9.0);
        let edges: Vec<f32> = self.drops.iter().map(|d| self.edge(d.x.v)).collect();
        let mut edge = edges.iter();
        self.drops.retain(|d| {
            let e = edge.next().copied().unwrap_or(B);
            if d.go { d.y.v >= B + 9.0 } else { !(d.back && d.y.v < e - 7.0) }
        });
        if let Some(j) = &mut self.job {
            if landed {
                j.inside = true;
                kick += 70.0;
            }
            if let Some(v) = self.vis.get_mut(&j.path) {
                if landed {
                    v.k.s += 7.0;
                }
                if j.inside {
                    j.age += u;
                    // у картинок доли нет: ползём сами, но полным без ответа не становится. А где она
                    // есть — по ней; на донышке видно и самое начало
                    let own = if j.known { 0.06 } else { (j.age * 0.35).min(0.85) };
                    let to = j.done.max(own);
                    v.fill += (to - v.fill).clamp(0.0, u * 1.2);
                }
            }
        }
        self.deep.s += kick;
    }

    /// форма бара: сбоку ли он, раздельный ли, у самого ли края; плашка в покое и место вокруг.
    /// Раздуваться плашка начинает от своего размера
    pub fn sit(&mut self, side: bool, isle: bool, flush: bool, seat: Option<Seat>) {
        (self.side, self.isle, self.flush) = (side, isle, flush);
        if let Some(s) = seat {
            // целыми клетками: сев, плашка не уже настоящей
            (self.mid, self.base, self.room) = (s.mid as f32, ((s.half + P - 1) / P * P) as f32, s.room as f32);
            (self.round, self.ears) = (s.round as f32, s.ears as f32);
        }
        if seat.is_some() && !std::mem::replace(&mut self.seated, true) && isle {
            (self.cx.v, self.half.v) = (self.mid, self.base);
        }
    }
    /// бар вспух там, где его коснулись файлом
    pub fn touch(&mut self, x: f32) {
        // плашка раздельного бара стоит на месте: вспухает целиком
        if !self.isle {
            let lim = (self.room - 60.0).clamp(0.0, 165.0);
            (self.cx.v, self.half.v) = (x.clamp(-lim, lim), 8.0);
        }
    }
    pub fn splash(&mut self, s: f32) {
        self.deep.s += s;
    }
    /// закрытие: модулям въезжать снизу, хотя ушли они вверх
    pub fn turn(&mut self) {
        if self.mods.v < 0.0 {
            (self.mods.v, self.mods.s) = (B, 0.0);
        }
    }

    pub fn spill(&mut self, formats: &[&'static str]) {
        self.live = true;
        let mid = (formats.len() as f32 - 1.0) / 2.0;
        let reach = self.reach();
        // вдоль бара: полуширина капли, обычный шаг и самый тесный; вглубь — шаг рядов
        let (half, step, tight, down) = if self.side { (14.0, 38.0, 32.0, 62.0) } else { (28.0, 66.0, 60.0, 34.0) };
        let span = (self.room - half).max(0.0) * 2.0;
        // не влезают в ряд — ещё ряд ниже, поровну
        let rows = formats.len().div_ceil((span / tight) as usize + 1).max(1);
        let per = formats.len().div_ceil(rows).max(1);
        let gap = (span / (per as f32 - 1.0).max(1.0)).min(step);
        self.drops = formats
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let (r, n) = (i / per, i % per);
                let x = (n as f32 - (per.min(formats.len() - r * per) as f32 - 1.0) / 2.0) * gap;
                let row = r as f32 * down;
                let y = self.level(x) + row;
                Drop {
                    f,
                    x: Spring::new(x.clamp(-reach, reach), 90.0, 1.0).at(x),
                    // короткий ход из-под края, без раскачки
                    y: Spring::new(y - 22.0, 160.0, 1.0).at(y),
                    k: Spring::new(0.8, 160.0, 1.0).at(1.0),
                    row,
                    wait: (i as f32 - mid).abs() * 0.02,
                    back: false,
                    go: false,
                }
            })
            .collect();
    }
    /// докуда вдоль бара есть откуда капать: у плашки — не дальше её краёв
    fn reach(&self) -> f32 {
        if self.isle { (self.half.to - 20.0).max(0.0) } else { W as f32 }
    }
    /// капли — обратно в бар, кроме выбранной
    pub fn suck(&mut self) {
        self.live |= !self.drops.is_empty();
        let reach = self.reach();
        for (i, d) in self.drops.iter_mut().filter(|d| !d.go && !d.back).enumerate() {
            d.back = true;
            d.x.to = d.x.to.clamp(-reach, reach);
            d.wait = i as f32 * 0.01;
            d.y = Spring { q: 120.0, z: 1.0, ..d.y }.at(B - 12.0);
            d.k.to = 0.7;
        }
    }
    pub fn spilled(&self) -> bool {
        self.drops.iter().any(|d| !d.back && !d.go)
    }
    pub fn choose(&mut self, i: usize, path: &Path, at: usize) {
        let x = (at as f32 - self.off.v) * GAP;
        if let Some(d) = self.drops.get_mut(i) {
            d.go = true;
            d.wait = 0.05;
            d.x = Spring { q: 150.0, ..d.x }.at(x);
            d.y = Spring { q: 70.0, z: 0.5, s: 70.0, ..d.y }.at(20.0);
            d.k.to = 0.35;
        }
        self.live = true;
        self.job = Some(Job { path: path.into(), done: 0.0, age: 0.0, known: false, inside: false });
        self.suck();
    }
    /// доля готового: ноль сразу — значит, дальше пойдёт настоящая; одна единица в конце — её не было
    pub fn progress(&mut self, k: f32) {
        if let Some(j) = &mut self.job {
            j.known |= k < 1.0;
            j.done = j.done.max(k);
        }
    }
    /// файл налит доверху — можно показывать готовый
    pub fn full(&self) -> bool {
        self.job.as_ref().is_none_or(|j| j.inside && self.vis.get(&j.path).is_none_or(|v| v.fill > 0.98))
    }
    /// полный файл делится: новый выскальзывает из него и стекает. Не вышло — просто стекает сам
    pub fn finish(&mut self, new: Option<&Path>) {
        let Some(j) = self.job.take() else { return };
        self.live = true;
        self.drops.retain(|d| !d.go);
        let Some(v) = self.vis.get_mut(&j.path) else { return };
        let Some(new) = new else {
            v.drain = true;
            return;
        };
        v.fill = 0.0;
        v.k.s -= 6.0;
        let x = v.x.v;
        self.vis.insert(
            new.into(),
            Vis { x: Spring::new(x, 120.0, 0.55), k: Spring::new(0.35, 190.0, 0.42).at(1.0), fill: 1.0, drain: true },
        );
        self.deep.s += 90.0;
    }

    pub fn drop_at(&self, x: f32, y: f32) -> Option<usize> {
        self.drops.iter().position(|d| !d.back && !d.go && pill(x - W as f32 / 2.0, y, d, self.side) < 3.0)
    }
    /// середина файла по x и насколько он виден: крайние гаснут у края ряда
    pub fn place(&self, p: &Path, n: usize) -> (f32, f32) {
        let at = self.vis.get(p).map_or(0.0, |v| v.x.v);
        let x = (at - self.off.v) * GAP;
        let lim = n.min(self.seen()) as f32 * GAP / 2.0;
        let k = if n > self.seen() { ((lim + 6.0 - x.abs()) / 14.0).clamp(0.0, 1.0) } else { 1.0 };
        (W as f32 / 2.0 + x, k)
    }
    /// файл при отлёте вверх: крайние опережают средних
    pub fn rise(&self, x: f32) -> f32 {
        let far = (x - W as f32 / 2.0) / GAP;
        self.up.v - if self.up.v < 0.0 { far * far * 0.9 * (self.up.v.abs() / 20.0).min(1.0) } else { 0.0 }
    }
}

impl Drop {
    fn stirs(&self) -> bool {
        [&self.x, &self.y, &self.k].iter().any(|s| s.v != s.to || s.s != 0.0)
    }
    /// подпись: проступает у места, гаснет, когда каплю втягивает
    pub fn label(&self) -> f32 {
        let k = match (self.back, self.go) {
            (true, _) => (self.k.v - 0.85) / 0.15,
            (_, true) => (self.y.v - B - 28.0) / 10.0,
            _ if self.wait > 0.0 => 0.0,
            _ => 1.0 - (self.y.to - self.y.v) / 12.0,
        };
        k.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<PathBuf> {
        (0..n).map(|i| format!("/v/{i}.mov").into()).collect()
    }
    const OPEN: Aim = Aim { cur: 1, open: true, over: false };

    fn run(l: &mut Liquid, it: &[PathBuf], a: Aim, secs: f32) {
        for _ in 0..(secs * 60.0) as i32 {
            l.step(it, a, 1.0 / 60.0);
        }
    }

    #[test]
    fn opens_settles_and_leaves_nothing_behind() {
        let (mut l, it) = (Liquid::default(), items(4));
        run(&mut l, &it, OPEN, 4.0);
        assert!(!l.live, "успокоилась — кадры не нужны");
        assert!((l.deep.v - DEEP).abs() < 0.1 && l.up.v == 0.0);
        l.spill(&["gif", "mp4", "webm"]);
        run(&mut l, &it, OPEN, 0.3);
        l.suck();
        l.turn();
        run(&mut l, &it, Aim { open: false, ..OPEN }, 4.0);
        assert!(!l.live && l.drops.is_empty() && l.mods.v == 0.0);
        assert!(l.cells().iter().all(|c| c.is_none()), "бар снова ровный");
    }

    /// в макете анимация вставала, когда файл дозаполнялся: капля, наполнение, новый файл — до конца
    #[test]
    fn conversion_runs_to_the_end_without_a_click() {
        let (mut l, mut it) = (Liquid::default(), items(3));
        run(&mut l, &it, OPEN, 3.0);
        l.spill(&["gif", "mp4", "webm"]);
        run(&mut l, &it, OPEN, 3.0);
        assert_eq!(l.drops.len(), 3);
        l.choose(2, &it[1].clone(), 1);
        l.progress(1.0);
        assert!(!l.full());
        for _ in 0..600 {
            assert!(l.live, "встала на полпути");
            if l.full() {
                break;
            }
            l.step(&it, OPEN, 1.0 / 60.0);
        }
        assert!(l.full() && l.drops.is_empty());
        let new = PathBuf::from("/v/1.webm");
        l.finish(Some(&new));
        it.insert(2, new.clone());
        run(&mut l, &it, Aim { cur: 2, ..OPEN }, 4.0);
        assert!(!l.live && l.vis[&new].fill == 0.0 && l.vis[&new].x.v == 2.0);
    }

    #[test]
    fn long_stall_does_not_blow_it_up() {
        let (mut l, it) = (Liquid::default(), items(9));
        l.step(&it, OPEN, 10.0);
        assert!(!l.live && (l.deep.v - DEEP).abs() < 0.1);
    }

    /// капли висят по изгибу края и отлипли от него
    #[test]
    fn drops_hang_along_the_edge() {
        for (files, side) in [(1, false), (4, false), (9, false), (1, true), (4, true), (9, true)] {
            let (mut l, it) = (Liquid { side, ..Default::default() }, items(files));
            run(&mut l, &it, OPEN, 3.0);
            l.spill(&["a", "b", "c", "d", "e", "f", "g"]);
            run(&mut l, &it, OPEN, 3.0);
            assert!(!l.live && l.drops[3].y.v > l.drops[0].y.v + 2.0, "средняя ниже крайней");
            let c = l.cells();
            for d in &l.drops {
                let i = ((d.x.v + W as f32 / 2.0) / P as f32) as i32;
                let col: Vec<bool> = (0..NY).map(|j| Liquid::index(i, j).is_some_and(|n| c[n].is_some())).collect();
                let gaps = col.windows(2).filter(|w| w[0] && !w[1]).count();
                assert!(gaps >= 1 && col.windows(2).any(|w| !w[0] && w[1]), "{files}: {} прилипла", d.f);
                assert!(d.y.v + 28.0 < H as f32);
            }
        }
    }

    /// короткий бар: волна, капли и файлы целиком в его пределах, и до каждой капли можно достать
    #[test]
    fn short_bar_holds_everything() {
        for (room, side) in [(110.0, false), (195.0, false), (110.0, true)] {
            let (mut l, it) = (Liquid { side, room, ..Default::default() }, items(9));
            run(&mut l, &it, OPEN, 3.0);
            l.spill(&["a", "b", "c", "d", "e", "f", "g"]);
            run(&mut l, &it, OPEN, 3.0);
            let c = l.cells();
            for (n, _) in c.iter().enumerate().filter(|c| c.1.is_some()) {
                let x = (n as i32 % NX - NX / 2) * P;
                assert!(x >= -room as i32 - P && x + P <= room as i32 + P, "{room} {side}: клетка в {x}");
            }
            for (i, d) in l.drops.iter().enumerate() {
                assert_eq!(l.drop_at(d.x.v + W as f32 / 2.0, d.y.v), Some(i), "{room} {side}: капли друг на друге");
                assert!(d.y.v + if side { 28.0 } else { 14.0 } < H as f32, "{room} {side}: капля за краем");
            }
        }
    }

    /// успокоившаяся жидкость симметрична и на холсте: клетки поровну по обе стороны от середины
    #[test]
    fn liquid_is_centred() {
        for isle in [true, false] {
            let (mut l, it) = (Liquid { isle, ..Default::default() }, items(3));
            run(&mut l, &it, OPEN, 4.0);
            let c = l.cells();
            let row: Vec<i32> = (0..NX).filter(|&i| Liquid::index(i, 2).is_some_and(|n| c[n].is_some())).collect();
            let (a, b) = (row[0] * P - W / 2, (row[row.len() - 1] + 1) * P - W / 2);
            assert_eq!(-a, b, "{isle}");
        }
    }

    /// конвертация не гонит кадры на полной частоте, но уровень между редкими кадрами растёт
    #[test]
    fn long_conversion_needs_only_rare_frames() {
        let (mut l, it) = (Liquid::default(), items(3));
        run(&mut l, &it, OPEN, 3.0);
        l.spill(&["gif", "mp4", "webm"]);
        run(&mut l, &it, OPEN, 3.0);
        l.choose(1, &it[1].clone(), 1);
        run(&mut l, &it, OPEN, 4.0);
        assert!(!l.live && l.pouring());
        let was = l.vis[&it[1]].fill;
        l.progress(0.95);
        l.step(&it, OPEN, 0.08);
        assert!(l.vis[&it[1]].fill > was + 0.05);
        l.progress(1.0);
        l.step(&it, OPEN, 0.01);
        assert!(l.live, "готовый доливается плавно");
    }

    /// уровень видео — настоящая доля, а не выдуманные 85 %
    #[test]
    fn level_follows_the_real_share() {
        for (share, level) in [(Some(0.05), 0.06), (Some(0.4), 0.4), (None, 0.85)] {
            let (mut l, it) = (Liquid::default(), items(3));
            run(&mut l, &it, OPEN, 3.0);
            l.spill(&["gif", "mp4", "webm"]);
            run(&mut l, &it, OPEN, 3.0);
            l.choose(1, &it[1].clone(), 1);
            if let Some(k) = share {
                l.progress(0.0);
                l.progress(k);
            }
            run(&mut l, &it, OPEN, 6.0);
            assert!((l.vis[&it[1]].fill - level).abs() < 0.01, "{share:?}: {}", l.vis[&it[1]].fill);
            l.progress(1.0);
            run(&mut l, &it, OPEN, 2.0);
            assert!(l.full(), "{share:?}");
        }
    }

    /// пока плашка раздувается и садится, отдельных клеток вокруг неё нет, а края зеркальны
    #[test]
    fn loose_edge_never_sheds_cells() {
        for isle in [true, false] {
            let mut l = Liquid { isle, base: 60.0, room: 300.0, ..Default::default() };
            l.half.v = if isle { 60.0 } else { 8.0 };
            let it = items(3);
            for f in 0..80 {
                run(&mut l, &it, Aim { open: f < 40, ..OPEN }, 1.0 / 60.0);
                let c = l.cells();
                let on = |i, j| Liquid::index(i, j).is_some_and(|n| c[n].is_some());
                for j in -NB..NY {
                    for i in (0..NX).filter(|&i| on(i, j)) {
                        let near = on(i - 1, j) || on(i + 1, j) || on(i, j - 1) || on(i, j + 1);
                        assert!(near || (!isle && j == 0), "кадр {f}: клетка {i} {j} сама по себе");
                        let mirror = NX / 2 * 2 - 1 - i;
                        assert!(mirror < 0 || on(mirror, j), "кадр {f}: край не зеркален");
                    }
                }
            }
        }
    }

    /// край успокаивается один раз: ни одна клетка у боков плашки не мигает туда-сюда
    #[test]
    fn edge_cells_do_not_flicker() {
        // ширина та же (модулей больше, чем файлов) и растёт под файлы
        for (base, n) in [(120, 1), (60, 4)] {
            let mut l = Liquid::default();
            l.sit(false, true, true, Some(Seat { half: base, room: 300, round: 6, ears: 8, ..Default::default() }));
            let it = items(n);
            for open in [true, false] {
                let mut was = l.cells();
                let mut flips = vec![0; was.len()];
                for _ in 0..180 {
                    run(&mut l, &it, Aim { open, ..OPEN }, 1.0 / 60.0);
                    let now = l.cells();
                    for (k, (a, b)) in was.iter().zip(&now).enumerate() {
                        flips[k] += (a.is_some() != b.is_some()) as i32;
                    }
                    was = now;
                }
                // верхние ряды: появилась и пропала — самое большее
                let most = flips[..(NB * NX) as usize].iter().max().copied().unwrap_or(0);
                assert!(most <= 2, "{base} {n} {open}: клетка мигнула {most} раз");
                assert!(!l.live, "{base} {n} {open}: не успокоилась");
            }
        }
    }

    /// плашка не посередине: закрытая хранилка садится точно на неё и отпускает бар без задержки
    #[test]
    fn closed_isle_lands_on_an_offset_plate_quickly() {
        let mut l = Liquid { isle: true, ..Default::default() };
        l.sit(false, true, true, Some(Seat { mid: 37, half: 105, room: 400, round: 5, ..Default::default() }));
        assert_eq!((l.cx.v, l.half.v), (37.0, 108.0));
        let it = items(1);
        run(&mut l, &it, OPEN, 3.0);
        assert_eq!(l.cx.v, 0.0);
        // открытая вмещает ряд целиком
        let (from, to, floor) = l.inside();
        assert!(from <= -25 && to >= 25 && floor >= 50, "{from} {to} {floor}");
        l.turn();
        for _ in 0..60 {
            run(&mut l, &it, Aim { open: false, ..OPEN }, 1.0 / 60.0);
            assert!(l.deep.v >= 0.0 && l.half.v > 106.0, "плашка стала меньше самой себя");
        }
        assert!(!l.live, "через секунду ещё держит бар");
        assert_eq!((l.cx.v, l.half.v, l.deep.v), (37.0, 108.0, 0.0));
    }

    /// раздельный бар: плашка раздувается с круглыми углами, не задевает соседей и садится обратно
    #[test]
    fn isle_swells_within_its_room_and_returns_to_the_plate() {
        for flush in [true, false] {
            let mut l = Liquid { isle: true, flush, base: 60.0, room: 130.0, ..Default::default() };
            let it = items(9);
            run(&mut l, &it, OPEN, 4.0);
            assert!(!l.live && l.seen() == 4);
            let c = l.cells();
            let on = |x: i32, y: i32| Liquid::index(x / P + NX / 2, (y - BAR_H) / P - (y < BAR_H && y % P != 0) as i32).is_some_and(|n| c[n].is_some());
            let widest = (-NB..NY).flat_map(|j| (0..NX).map(move |i| (i, j)));
            for (i, j) in widest.filter(|&(i, j)| c[Liquid::index(i, j).unwrap()].is_some()) {
                assert!(((i - NX / 2) * P).abs() <= 132, "залезла на соседей: {i} {j}");
            }
            let bottom = BAR_H + 32;
            assert!(on(0, bottom - 4) && !on(110, bottom - 4), "нижние углы скруглены");
            assert_eq!(on(110, 0), flush, "у края экрана внешние углы прямые, у плавающего — круглые");
            run(&mut l, &it, Aim { open: false, ..OPEN }, 4.0);
            assert!(!l.live && l.half.v == 60.0 && l.deep.v == 0.0);
        }
    }
}
