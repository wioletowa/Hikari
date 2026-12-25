// ПРОТОТИП. Хранилка файлов: бар растекается вниз пиксельной жидкостью (shelf_liquid.rs), средние
// модули уступают место файлам (превью). Колесо и протяжка в стороны листают, вниз — вытаскивают
// файл наружу. Щелчок по текущему — капли форматов; выбранная влетает в файл, он наполняется, пока
// идёт конвертация рядом с исходным (ffmpeg, magick), и делится на два. Хранятся ссылки, а не копии,
// и только до перезапуска шелла. Перетаскивание — dnd.rs.
// Вторая страница — «снятое»: ролики, записанные шеллом за этот сеанс (список — в XDG_RUNTIME_DIR,
// выход из сеанса его стирает).
// Хранилка — часть бара, а не окошко над ним: пока открыта, поверхность бара толще вглубь экрана
// (bar_place), рисуются они одним кадром. Поэтому она у любого края и прячется вместе с баром.

use crate::app::{App, Msg, SKind, State, BAR_H};
use crate::font::PX;
use crate::gfx::{Canvas, C, R};
use crate::shelf_liquid::{Aim, Liquid, Seat, GAP, H, NB, NX, NY, P, W};
use crate::ui::{Cur, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// px протяжки на один файл
const STEP: f64 = GAP as f64;
const CELL: i32 = 3;
/// превью: столько клеток по 2 px; верх ряда
const TH: i32 = 20;
const TOP: i32 = 10;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Video,
    Image,
    Audio,
    Other,
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn kind(p: &Path) -> Kind {
    match ext(p).as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mts" | "m2ts" => Kind::Video,
        "png" | "jpg" | "jpeg" | "webp" | "avif" | "gif" | "bmp" | "tif" | "tiff" | "heic" => Kind::Image,
        "mp3" | "flac" | "wav" | "opus" | "ogg" | "m4a" | "aac" => Kind::Audio,
        _ => Kind::Other,
    }
}

fn formats(p: &Path) -> Vec<&'static str> {
    // ходовые — третьими: эти капли ближе к середине
    let all: &[&str] = match kind(p) {
        Kind::Video => &["gif", "mp3", "mp4", "webm", "mkv", "mov", "wav"],
        // живые картинки: форматы, что сохранят движение, — ближе к середине
        Kind::Image if ext(p) == "gif" => &["jpg", "png", "webp", "mp4", "webm", "ico"],
        Kind::Image if ext(p) == "webp" => &["avif", "jpg", "gif", "png", "tiff", "bmp", "ico"],
        Kind::Image => &["avif", "webp", "jpg", "png", "tiff", "bmp", "ico"],
        Kind::Audio => &["wav", "flac", "mp3", "opus", "ogg", "m4a"],
        Kind::Other => &[],
    };
    let own = ext(p);
    let own = match own.as_str() {
        "jpeg" => "jpg",
        "tif" => "tiff",
        o => o,
    };
    all.iter().copied().filter(|f| *f != own).collect()
}

fn glyph(k: Kind) -> [&'static str; 7] {
    match k {
        Kind::Video => ["#######", "#.#.#.#", "#######", "#..#..#", "#######", "#.#.#.#", "#######"],
        Kind::Image => [".......", "#######", "#.....#", "#.#...#", "#...#.#", "#..####", "#######"],
        Kind::Audio => ["..#####", "..#...#", "..#...#", "..#...#", "###.###", "###.###", "......."],
        Kind::Other => ["#####..", "#...##.", "#....#.", "#.##.#.", "#.##.#.", "#....#.", "######."],
    }
}

fn draw_glyph(cv: &mut Canvas, k: Kind, x: i32, y: i32, c: C) {
    for (j, row) in glyph(k).iter().enumerate() {
        for (i, b) in row.bytes().enumerate() {
            if b == b'#' {
                cv.fill(R::new(x + i as i32 * CELL, y + j as i32 * CELL, CELL, CELL), c);
            }
        }
    }
}

struct Grab {
    x: f64,
    y: f64,
    to: f32,
    hit: Option<usize>,
    pan: bool,
}

type Outcome = Result<(PathBuf, PathBuf), String>;

#[derive(Default)]
pub struct Shelf {
    /// открыта и в чьём баре. Бар толще и дольше: пока жидкость не вернулась (grown)
    open: bool,
    out: String,
    grown: bool,
    seat: RefCell<HashMap<String, Seat>>,
    /// рисуется сам бар, а не его предпросмотр в настройках: у того свои размеры, и хранилка,
    /// слушая оба, металась бы между ними и не отпускала бар
    own: Cell<bool>,
    /// поверхность бара уже выросла под хранилку. Композитор меняет размер не сразу: до того бар
    /// рисуется обычным
    wide: Cell<bool>,
    /// курсор над хранилкой; ушёл — когда ей закрыться самой
    inside: bool,
    leave: Option<Instant>,
    /// сколько файлов видно (для мыши)
    seen: Cell<usize>,
    items: Vec<PathBuf>,
    cur: usize,
    /// открыта страница «снятое»; items — всегда открытая страница, other — вторая
    clips: bool,
    other: Vec<PathBuf>,
    other_cur: usize,
    /// список снятого прочитан
    loaded: bool,
    /// идёт конвертация; готовый ответ ждёт, пока файл дольётся
    busy: bool,
    done: Option<(Instant, Outcome)>,
    /// капля под курсором или выбранная стрелками
    hot: Option<usize>,
    /// курсор над хранилкой (x — от её левого края, y — вглубь): какой файл под ним, решает каждый
    /// кадр — ряд ездит и меняется и без движения мыши
    ptr: Option<(f64, f64)>,
    /// превью: TH×TH; пусто — снять не вышло, рисуем значок
    thumbs: HashMap<PathBuf, Vec<C>>,
    /// над хранилкой держат файл
    pub over: bool,
    /// сколько брошенного ещё читается или качается: место под него в ряду уже есть
    loading: usize,
    /// открылась сама от перетаскивания: унесли мимо — закроется
    auto: bool,
    grab: Option<Grab>,
    /// недокрученное колесо (тачпад)
    wheel: f64,
    liquid: RefCell<Liquid>,
}

#[derive(Clone, Debug)]
pub enum ShelfMsg {
    /// брошенное: файлы (картинка из браузера — уже скачанная) или почему не вышло
    Drop(Result<Vec<PathBuf>, &'static str>),
    /// своя папка для картинок из браузера выбрана
    WebDir(Result<Option<String>, crate::record_opts::PickError>),
    AutoClose,
    Prog(f32),
    Thumb(PathBuf, Vec<C>),
    Done(Outcome),
}

impl Shelf {
    /// открытая и успокоившаяся: для снимков в тестах других модулей
    #[cfg(test)]
    pub fn opened(&mut self, out: &str) {
        (self.out, self.open, self.grown) = (out.into(), true, true);
        let aim = self.aim();
        for _ in 0..240 {
            self.liquid.get_mut().step(&self.items, aim, 1.0 / 60.0);
        }
    }
    #[cfg(test)]
    pub fn shelf_shut(&mut self) {
        (self.open, self.grown) = (false, false);
    }
    pub fn on_clips(&self) -> bool {
        self.clips
    }
    fn aim(&self) -> Aim {
        Aim { cur: self.cur, open: self.open, over: self.room() }
    }
    /// курсор и перетаскивание больше ни при чём: иначе открытая заново помнила бы прошлый раз
    fn let_go(&mut self) {
        (self.over, self.auto, self.grab, self.hot, self.ptr) = (false, false, None, None, None);
        (self.inside, self.leave) = (false, None);
    }
    /// ряду нужно место ещё под один файл
    fn room(&self) -> bool {
        self.over || self.loading > 0
    }
    fn settle(&mut self) {
        self.cur = self.cur.min(self.items.len().saturating_sub(1));
    }
    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        if !(TOP as f64 - 4.0..(TOP + 2 * TH) as f64 + 4.0).contains(&y) {
            return None;
        }
        let l = self.liquid.borrow();
        self.items.iter().position(|p| {
            let (cx, k) = l.place(p, self.items.len());
            k > 0.5 && (x - cx as f64).abs() < GAP as f64 / 2.0
        })
    }
    fn hover(&self) -> Option<usize> {
        self.ptr.and_then(|(x, y)| self.hit(x, y))
    }
    fn formats(&self) -> Vec<&'static str> {
        self.items.get(self.cur).map(|p| formats(p)).unwrap_or_default()
    }
    /// идёт конвертация, и её видно: бару хватает редких кадров (tick.rs)
    pub fn pouring(&self) -> bool {
        self.open && self.busy && self.liquid.borrow().pouring()
    }
    /// монитор, в чьём баре хранилка открыта
    pub fn open_on(&self, out: &str) -> bool {
        self.open && self.out == out
    }
    pub fn out(&self) -> &str {
        &self.out
    }
    /// жидкость движется: бару тоже нужны кадры
    pub fn live(&self, out: &str) -> bool {
        self.own.get() && self.grown && self.out == out && self.liquid.borrow().live
    }
    /// сдвиг средних модулей бара; None — их не видно
    pub fn lift(&self, out: &str) -> Option<i32> {
        if self.out != out || !self.own.get() || !self.wide.get() {
            return Some(0);
        }
        let v = self.liquid.borrow().mods.v.round() as i32;
        (v.abs() < BAR_H).then_some(v)
    }
    /// plate — начало и конец средней плашки раздельного бара, len — длина бара
    pub fn sit(&self, out: &str, plate: (i32, i32), len: i32, room: i32, round: i32) {
        let (a, b) = plate;
        self.seated(out, Seat { mid: (a + b - len) / 2, half: (b - a).max(0) / 2, room, round, ..Default::default() });
    }
    pub fn seated(&self, out: &str, seat: Seat) {
        if self.own.get() {
            self.seat.borrow_mut().insert(out.into(), seat);
        }
    }
    /// докуда вглубь видны модули бара: в раздутой плашке — до её дна
    pub fn floor(&self, out: &str) -> i32 {
        let l = self.liquid.borrow();
        if self.hole(out).is_some() && l.isle { l.inside().2 } else { BAR_H }
    }
    /// на сколько бар монитора толще обычного
    pub fn extra(&self, out: &str) -> i32 {
        if self.grown && self.out == out { H - BAR_H } else { 0 }
    }
    /// Сколько от середины бара занято хранилкой: модулей, которые сюда заходят, пока не видно
    pub fn hole(&self, out: &str) -> Option<i32> {
        (self.own.get() && self.wide.get() && self.extra(out) > 0).then(|| self.liquid.borrow().taken(self.items.len(), self.room()).ceil() as i32 + 4)
    }
    /// Край группы модулей, пока бар раздувается или садится: от оставшихся (kept) до всех (all).
    /// Плашка раздельного бара растёт вместе с возвратом модулей, но не заходит на среднюю
    pub fn regrow(&self, kept: i32, all: i32, stop: impl Fn(i32, i32) -> i32) -> i32 {
        let (t, from, to) = self.liquid.borrow().eased();
        let at = kept + ((all - kept) as f32 * t).round() as i32;
        let stop = stop(from, to);
        if all > kept { at.min(stop).max(kept) } else { at.max(stop).min(kept) }
    }
    /// открыта в этом баре
    pub fn at(&self, s: &crate::app::Surf) -> bool {
        self.open && s.kind == SKind::Bar && !s.closing && s.output == self.out
    }
    /// вернулась в бар целиком
    pub fn gone(&self) -> bool {
        self.grown && !self.open && !self.liquid.borrow().live
    }
}

/// Как место хранилки (x — вдоль бара, y — вглубь экрана от его внешнего края) ложится на поверхность
/// бара у этого края экрана.
#[derive(Clone, Copy, Debug)]
pub struct View {
    edge: &'static str,
    /// середина бара вдоль края
    mid: i32,
    /// внешний край бара у нижнего и правого
    far: i32,
    /// на сколько поверхность толще обычной
    extra: i32,
    /// раздельный бар; плавающий; с тенью
    isle: bool,
    float: bool,
    shade: bool,
}

impl View {
    /// по размеру поверхности бара или островка
    pub fn new(set: &crate::config::Settings, w: i32, h: i32) -> View {
        let island = crate::island::on(set);
        let (long, deep) = if crate::bar::vert(set) { (h, w) } else { (w, h) };
        let thin = crate::bar::geo(set, long).2;
        let extra = (deep - thin).max(0);
        // плашка короче поверхности на тень — её середина чуть раньше
        // плашка островка одна — она и раздувается; висящий вплотную к краю и без тени
        let float = if island { !set.island_hang } else { set.bar_float };
        let shade = if island { float } else { thin > BAR_H };
        View {
            edge: crate::bar::edge(set),
            mid: (long - if shade || island { crate::bar::SHADE } else { 0 }) / 2,
            // висящий островок лежит у самого края поверхности, у остальных за плашкой ещё тень
            far: extra + if island && !float { thin } else { BAR_H },
            extra,
            isle: island || crate::bar::split(set),
            float,
            shade,
        }
    }
    fn side(&self) -> bool {
        matches!(self.edge, "left" | "right")
    }
    fn r(&self, x: i32, y: i32, w: i32, h: i32) -> R {
        let x = self.mid + x - W / 2;
        match self.edge {
            "bottom" => R::new(x, self.far - y - h, w, h),
            "left" => R::new(y, x, h, w),
            "right" => R::new(self.far - y - h, x, h, w),
            _ => R::new(x, y, w, h),
        }
    }
    /// точка поверхности — в (от середины бара, вглубь)
    pub fn back(&self, x: f64, y: f64) -> (f64, f64) {
        let (mid, far) = (self.mid as f64, self.far as f64);
        match self.edge {
            "bottom" => (x - mid, far - y),
            "left" => (y - mid, x),
            "right" => (y - mid, far - x),
            _ => (x - mid, y),
        }
    }
    /// сдвиг самого бара: у нижнего и правого он за хранилкой
    fn shift(&self) -> (i32, i32) {
        match self.edge {
            "bottom" => (0, self.extra),
            "right" => (self.extra, 0),
            _ => (0, 0),
        }
    }
}

/// убрать нарисованное: рамка и тень бара там, где он растёкся
fn wipe(cv: &mut Canvas, r: R) {
    let r = r.inter(&R::new(0, 0, cv.w, cv.h));
    for y in r.y..r.bottom() {
        let at = (y * cv.w) as usize;
        cv.buf[at + r.x as usize..at + r.right().max(r.x) as usize].fill(0);
    }
}

/// Бар вместе с хранилкой; возвращает, где он ловит мышь (None — всей поверхностью).
pub fn draw_bar(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) -> Option<Vec<R>> {
    st.shelf.own.set(true);
    let input = bar_and_shelf(ui, st, out, w, h);
    st.shelf.own.set(false);
    input
}

fn bar_and_shelf(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) -> Option<Vec<R>> {
    let v = View::new(&st.set, w, h);
    st.shelf.wide.set(v.extra > 0 && st.shelf.extra(out) > 0);
    if !st.shelf.wide.get() {
        // хранилка уже ушла, а поверхность ещё не сжалась: бар — у своего края
        let ((dx, dy), side) = (v.shift(), v.side());
        let (w, h) = if side { (w - v.extra, h) } else { (w, h - v.extra) };
        (ui.cv.ox, ui.cv.oy) = (dx, dy);
        let r = crate::bar::draw(ui, st, out, w, h);
        (ui.cv.ox, ui.cv.oy) = (0, 0);
        let r = r.or((v.extra > 0).then_some(R::new(0, 0, w, h)));
        return r.map(|r| vec![R::new(r.x + dx, r.y + dy, r.w, r.h)]);
    }
    // сперва шаг жидкости: сдвиг модулей бара — из того же кадра
    {
        let s = &st.shelf;
        let mut l = s.liquid.borrow_mut();
        l.sit(v.side(), v.isle, !v.float, s.seat.borrow().get(out).copied());
        s.seen.set(l.seen());
        l.tick(&s.items, s.aim(), st.set.anim_speed, st.animations());
        ui.anim |= l.live;
    }
    let (dx, dy) = v.shift();
    let (bw, bh) = if v.side() { (w - v.extra, h) } else { (w, h - v.extra) };
    let mut input = vec![];
    let clip = v.r(0, 0, W, H);
    // островок ловит мышь только собой, бар — всей полосой
    let bar = |ui: &mut Ui| {
        (ui.cv.ox, ui.cv.oy) = (dx, dy);
        let r = crate::bar::draw(ui, st, out, bw, bh).unwrap_or(R::new(0, 0, bw, bh));
        (ui.cv.ox, ui.cv.oy) = (0, 0);
        R::new(r.x + dx, r.y + dy, r.w, r.h)
    };
    // раздутая плашка — подложка своих модулей, а волна растекается из уже нарисованного бара
    if !v.isle {
        input.push(bar(ui));
    }
    ui.cv.push_clip(clip);
    input.extend(flow(ui, st, &v));
    ui.cv.pop_clip();
    if v.isle {
        input.push(bar(ui));
    }
    ui.cv.push_clip(clip);
    input.extend(files(ui, st, &v));
    ui.cv.pop_clip();
    Some(input)
}

/// Жидкость и капли; возвращает, где они ловят мышь.
fn flow(ui: &mut Ui, st: &State, v: &View) -> Vec<R> {
    let s = &st.shelf;
    let t = ui.t;
    let l = s.liquid.borrow();
    let bg = t.glass_panel();
    let blur = bg.a() < 255 && st.set.blur_on();
    let cells = l.cells();
    let at = |i: i32, j: i32| Liquid::index(i, j).and_then(|n| cells[n]);
    // клетки одного рода в ряду — одной полосой
    let mut runs: Vec<(R, Option<u8>)> = vec![];
    for j in -NB..NY {
        let mut from = 0;
        for i in 1..=NX {
            if i < NX && at(i, j) == at(from, j) {
                continue;
            }
            if let Some(kind) = at(from, j) {
                runs.push((v.r(from * P, BAR_H + j * P, (i - from) * P, P), kind));
            }
            from = i;
        }
    }
    if !v.isle {
        // где бар растёкся, его рамки и тени нет: дальше сразу жидкость
        for i in (0..NX).filter(|&i| at(i, 0).is_some()) {
            wipe(&mut ui.cv, v.r(i * P, BAR_H - 1, P, 1 + crate::bar::SHADE));
            ui.cv.fill(v.r(i * P, BAR_H - 1, P, 1), bg);
        }
    }
    // жёсткая тень — как у самой плашки, со сдвигом вправо и вниз; на бар она не ложится
    if v.shade {
        let top = if v.isle { 0 } else { BAR_H };
        ui.cv.push_clip(v.r(0, top, W, H - top));
        let (d, c) = (crate::bar::SHADE, ui.cv.shade);
        // под рыхлым краем тени нет: у отдельных клеток она торчала бы чёрными крошками
        let firm = (1.0 - l.shaggy() / 3.0).max(0.0);
        for (r, kind) in &runs {
            let c = if kind.is_none() { c.fade(firm) } else { c };
            ui.cv.fill(R::new(r.x + d, r.y + d, r.w, r.h), c);
        }
        ui.cv.pop_clip();
        for (r, _) in &runs {
            wipe(&mut ui.cv, *r);
        }
    }
    for (r, kind) in &runs {
        let c = match kind.and_then(|n| Some((n, l.drops.get(n as usize)?))) {
            Some((_, d)) if d.go => t.ember,
            Some((n, _)) if s.hot == Some(n as usize) => t.surface_hi,
            _ => bg,
        };
        ui.cv.fill(*r, c);
        if blur {
            ui.cv.blur.push(*r);
        }
    }
    // кромка в 1 px; у сплошного бара её продолжает его собственная рамка
    for j in -NB..NY {
        let y = BAR_H + j * P;
        // граница с баром и край экрана — не кромка
        let open = if v.isle { j == -NB && !v.float } else { j == 0 };
        for i in (0..NX).filter(|&i| at(i, j).is_some()) {
            let x = i * P;
            if at(i, j + 1).is_none() {
                ui.cv.fill(v.r(x, y + P - 1, P, 1), t.border);
            }
            if !open && at(i, j - 1).is_none() {
                ui.cv.fill(v.r(x, y, P, 1), t.border);
            }
            if at(i - 1, j).is_none() {
                ui.cv.fill(v.r(x, y, 1, P), t.border);
            }
            if at(i + 1, j).is_none() {
                ui.cv.fill(v.r(x + P - 1, y, 1, P), t.border);
            }
        }
    }
    runs.into_iter().map(|r| r.0).collect()
}

/// Подписи капель и ряд файлов поверх жидкости; возвращает, где они ловят мышь.
fn files(ui: &mut Ui, st: &State, v: &View) -> Vec<R> {
    let s = &st.shelf;
    let t = ui.t;
    let mid = W / 2;
    let l = s.liquid.borrow();
    let mut input = vec![];
    let bg = t.glass_panel();
    let blur = bg.a() < 255 && st.set.blur_on();
    // квадрат стороной n с серединой в (x, y): значки и превью не поворачиваются
    let square = |x: i32, y: i32, n: i32| v.r(x - n / 2, y - n / 2, n, n);
    for (i, d) in l.drops.iter().enumerate() {
        let k = d.label();
        if k > 0.0 {
            let c = if d.go { t.bg } else if s.hot == Some(i) { t.text_hi } else { t.text };
            let (x, y) = (mid + d.x.v.round() as i32, d.y.v.round() as i32);
            let q = square(x, y, 2);
            ui.text_center(PX, R::new(q.x - 27, q.y - 9, 56, 20), d.f, c.fade(k));
        }
    }

    // ряд файлов: улетает за верхний край и падает оттуда же
    let n = s.items.len();
    if s.open {
        let half = (n.clamp(1, l.seen()) as i32 * GAP as i32) / 2;
        input.push(v.r(mid - half, 0, 2 * half, BAR_H));
    }
    // пока бар растёт или сжимается, файлы видны только в нём самом
    let (from, to, floor) = l.inside();
    let hover = s.hover();
    ui.cv.push_clip(v.r(mid + from, 0, (to - from).max(0), floor));
    for (i, p) in s.items.iter().enumerate() {
        let (cx, seen) = l.place(p, n);
        let Some(look) = l.vis.get(p).filter(|_| seen > 0.0) else { continue };
        let size = (2.0 * TH as f32 * look.k.v.max(0.1)).round() as i32;
        let y = TOP + TH + l.rise(cx).round() as i32;
        if y + size / 2 <= 0 {
            continue;
        }
        let r = square(cx.round() as i32, y, size);
        let k = seen * if i == s.cur || hover == Some(i) { 1.0 } else { 0.6 };
        let whole = size == 2 * TH;
        match s.thumbs.get(p).filter(|v| !v.is_empty()) {
            Some(v) => draw_thumb(&mut ui.cv, v, r, k),
            None => {
                ui.cv.fill(r, t.surface.fade(k));
                if whole {
                    draw_glyph(&mut ui.cv, kind(p), r.x + TH - 10, r.y + TH - 10, t.text.fade(k));
                }
            }
        }
        if look.fill > 0.0 {
            pour(&mut ui.cv, r, look.fill, l.time, t.ember, t.text_hi);
        }
        if i == s.cur && whole {
            for q in [
                R::new(r.x + 2, r.y, r.w - 4, 2),
                R::new(r.x + 2, r.bottom() - 2, r.w - 4, 2),
                R::new(r.x, r.y + 2, 2, r.h - 4),
                R::new(r.right() - 2, r.y + 2, 2, r.h - 4),
            ] {
                ui.cv.fill(q, t.text_hi);
            }
        }
    }
    let drop = l.up.v.round() as i32;
    if n == 0 && drop > -60 {
        slot(ui, square(mid, TOP + TH + drop, 2 * TH), s.clips, s.room());
    } else if s.loading > 0 && !s.clips && n < l.seen() {
        // качается: сюда и упадёт
        let x = mid + ((n as f32 - l.off.v) * GAP).round() as i32;
        slot(ui, square(x, TOP + TH + drop, 2 * TH), false, true);
    }
    ui.cv.pop_clip();
    // две страницы: точки у дна, яркая — открытая
    if st.set.shelf_clips && s.open && l.deep.v > 28.0 {
        for (x, clips) in [(mid - 8, false), (mid + 4, true)] {
            ui.cv.fill(v.r(x, 56, 4, 4), if s.clips == clips { t.text } else { t.text_faint });
        }
    }
    // имя под курсором — своей каплей под жидкостью
    // пока ряд едет, имена под стоящим курсором мелькали бы
    let still = (l.off.v - l.off.to).abs() < 0.1;
    let tip = hover.and_then(|i| s.items.get(i)).filter(|_| still && s.open && l.drops.is_empty() && s.grab.is_none());
    if let Some(p) = tip {
        // сбоку имя ложится поперёк: места вглубь меньше, чем вдоль
        let max = if v.side() { H - BAR_H - 48 - 24 } else { 220.min(2 * v.mid - 24) };
        let text = shorten(ui, &p.file_name().unwrap_or_default().to_string_lossy(), max);
        let w = (ui.w(PX, &text) + 20 + P - 1) / P * P;
        let (long, deep) = if v.side() { (5 * P, w) } else { (w, 5 * P) };
        // короткий бар кончается раньше самой хранилки
        let lo = (W / 2 - v.mid).max(0);
        let x = (l.place(p, n).0.round() as i32 - long / 2).clamp(lo, (W - lo - long).max(lo));
        let r = v.r(x, BAR_H + 48, long, deep);
        for q in [R::new(r.x + P, r.y, r.w - 2 * P, r.h), R::new(r.x, r.y + P, P, r.h - 2 * P), R::new(r.right() - P, r.y + P, P, r.h - 2 * P)] {
            ui.cv.fill(q, bg);
            if blur {
                ui.cv.blur.push(q);
            }
        }
        ui.text_center(PX, r, &text, t.text);
    }
    input
}

/// длинное имя — с многоточием в середине: конец с расширением важнее
fn shorten(ui: &mut Ui, name: &str, max: i32) -> String {
    let l: Vec<char> = name.chars().collect();
    let (mut text, mut keep) = (name.to_string(), l.len());
    while keep > 8 && ui.w(PX, &text) > max {
        keep -= 1;
        let tail = (keep / 2).max(6);
        text = l[..keep - tail].iter().chain(&['…']).chain(&l[l.len() - tail..]).collect();
    }
    text
}

/// жидкость в файле: клетки по 2 px, поверхность ходит волной, внутри пузырьки
fn pour(cv: &mut Canvas, r: R, fill: f32, time: f32, c: C, crest: C) {
    let n = r.w / 2;
    let phase = (time * 9.0) as i32;
    for i in 0..n {
        let x = i as f32;
        let wave = (x * 0.55 + time * 6.0).sin() * 0.9 + (x * 0.23 - time * 4.0).sin() * 0.7;
        let top = (n as f32 - (n as f32 + 1.5) * fill + wave).round().max(0.0) as i32;
        for j in top..n {
            if (i == 0 || i == n - 1) && (j == 0 || j == n - 1) {
                continue;
            }
            let bubble = (i * 7 + j * 13 + phase * 5) % 41 == 0;
            let c = if j == top { c.lerp(crest, 0.55) } else if bubble { c.lerp(crest, 0.3) } else { c.alpha(0.88) };
            cv.fill(R::new(r.x + i * 2, r.y + j * 2, 2, 2), c);
        }
    }
}

/// пустая страница: пунктирное место под файл и стрелка в него; у снятого — кружок записи
fn slot(ui: &mut Ui, r: R, clips: bool, over: bool) {
    let c = if over { ui.t.text_hi } else { ui.t.text_dim };
    for i in (0..10).filter(|i| i % 3 != 2) {
        let d = i * 4;
        for q in [
            R::new(r.x + d, r.y, 4, 2),
            R::new(r.x + d, r.bottom() - 2, 4, 2),
            R::new(r.x, r.y + d, 2, 4),
            R::new(r.right() - 2, r.y + d, 2, 4),
        ] {
            ui.cv.fill(q, c);
        }
    }
    let g = if clips {
        ["..###..", ".#...#.", "#.###.#", "#.###.#", "#.###.#", ".#...#.", "..###.."]
    } else {
        ["...#...", "...#...", "...#...", "#..#..#", ".#.#.#.", "..###..", "...#..."]
    };
    for (j, row) in g.iter().enumerate() {
        for (i, _) in row.bytes().enumerate().filter(|b| b.1 == b'#') {
            ui.cv.fill(R::new(r.x + 10 + i as i32 * CELL, r.y + 10 + j as i32 * CELL, CELL, CELL), c);
        }
    }
}

/// превью в r: в покое клетка — 2 px, при росте и прыжке — сколько выйдет
fn draw_thumb(cv: &mut Canvas, v: &[C], r: R, k: f32) {
    let edge = |i: i32, len: i32| i * len / TH;
    for (n, c) in v.iter().enumerate() {
        let (i, j) = (n as i32 % TH, n as i32 / TH);
        // углы срезаны на клетку, как у остальных пиксельных рамок
        if (i == 0 || i == TH - 1) && (j == 0 || j == TH - 1) {
            continue;
        }
        let (x, y) = (edge(i, r.w), edge(j, r.h));
        cv.fill(R::new(r.x + x, r.y + y, edge(i + 1, r.w) - x, edge(j + 1, r.h) - y), c.fade(k));
    }
}

/// Превью содержимого: картинка, кадр ролика, обложка трека или его волна, страница PDF.
fn thumb(src: &Path) -> Vec<C> {
    let n = TH.to_string();
    let fit = format!("scale={n}:{n}:force_original_aspect_ratio=increase:flags=area,crop={n}:{n}");
    let ffmpeg = |before: &[&str], after: &[&str]| {
        let mut c = Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "error"]).args(before).arg("-i").arg(src).args(after);
        c.args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"]);
        pixels(c)
    };
    match kind(src) {
        Kind::Video => {
            // первые кадры часто чёрные
            let at = format!("{:.2}", seconds(src).unwrap_or(0.0) * 0.1);
            ffmpeg(&["-ss", &at], &["-vf", &fit])
        }
        Kind::Audio => {
            let cover = ffmpeg(&[], &["-map", "0:v:0", "-vf", &fit]);
            if !cover.is_empty() {
                return cover;
            }
            ffmpeg(&[], &["-filter_complex", &format!("showwavespic=s={n}x{n}:colors=white:split_channels=0")])
        }
        Kind::Image => magick_thumb(src, &n),
        Kind::Other if ext(src) == "pdf" => magick_thumb(src, &n),
        Kind::Other => vec![],
    }
}

/// путь для magick: «%d» в имени он принял бы за номер кадра
fn magick_path(p: &Path, tail: &str) -> std::ffi::OsString {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let mut v = vec![];
    for &b in p.as_os_str().as_bytes() {
        v.push(b);
        if b == b'%' {
            v.push(b);
        }
    }
    v.extend(tail.bytes());
    std::ffi::OsString::from_vec(v)
}

fn no_tool(pkg: &str, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        crate::tf!("поставьте пакет {}", "install the {} package", pkg)
    } else {
        format!("{pkg}: {e}")
    }
}

fn magick_thumb(src: &Path, n: &str) -> Vec<C> {
    let mut c = Command::new("magick");
    c.arg(magick_path(src, "[0]")).args(["-auto-orient", "-thumbnail", &format!("{n}x{n}^"), "-gravity", "center"]);
    c.args(["-background", "none", "-extent", &format!("{n}x{n}"), "-depth", "8", "RGBA:-"]);
    pixels(c)
}

fn pixels(mut c: Command) -> Vec<C> {
    let o = crate::proc::owned(c.stdin(Stdio::null()).stderr(Stdio::null())).output();
    let v = o.map(|o| o.stdout).unwrap_or_default();
    if v.len() != (TH * TH * 4) as usize {
        return vec![];
    }
    v.chunks_exact(4)
        .map(|p| C((p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32))
        .collect()
}

// ── конвертация ─────────────────────────────────────────────────────────────

/// папка для результата: рядом с исходным, а если туда нельзя (песочница, чужая папка) — «Загрузки»
fn target_dir(src: &Path) -> PathBuf {
    let probe = |d: &Path| {
        let c = std::ffi::CString::new(d.as_os_str().as_encoded_bytes()).ok()?;
        // SAFETY: строка с нулём на конце живёт до конца вызова
        (unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0).then(|| d.to_path_buf())
    };
    src.parent()
        .filter(|d| !d.starts_with("/run/user") && !d.starts_with("/tmp/.mount"))
        .and_then(probe)
        .unwrap_or_else(downloads)
}

/// «Загрузки» могут зваться иначе
fn downloads() -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let d = Command::new("xdg-user-dir").arg("DOWNLOAD").stderr(Stdio::null()).output().ok();
    let d = d.map(|o| PathBuf::from(std::ffi::OsString::from_vec(o.stdout.trim_ascii_end().to_vec())));
    let d = d.filter(|d| d.is_absolute()).unwrap_or_else(|| crate::config::home().join("Downloads"));
    let _ = std::fs::create_dir_all(&d);
    d
}

/// куда складывать картинки из браузера; своей папки больше нет — «Загрузки»
pub fn web_dir(s: &crate::config::Settings) -> PathBuf {
    match s.shelf_web.as_str() {
        "desktop" => crate::desk::desktop_dir(),
        "folder" if Path::new(&s.shelf_web_dir).is_dir() => PathBuf::from(&s.shelf_web_dir),
        _ => downloads(),
    }
}

/// имя результата, которого в папке ещё нет: «клип.mp4», «клип (1).mp4»…
fn free_name(dir: &Path, src: &Path, to: &str) -> PathBuf {
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    (0..)
        .map(|i| if i == 0 { format!("{stem}.{to}") } else { format!("{stem} ({i}).{to}") })
        .map(|n| dir.join(n))
        .find(|p| p.symlink_metadata().is_err())
        .unwrap_or_default()
}

fn seconds(src: &Path) -> Option<f32> {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(src)
        .output()
        .ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}

/// качество из настроек: crf x264, crf vp9, качество картинки, -q:a mp3
type Quality = [&'static str; 4];
fn quality(s: &str) -> Quality {
    match s {
        "low" => ["28", "42", "70", "5"],
        "high" => ["18", "26", "95", "0"],
        _ => ["23", "34", "85", "2"],
    }
}

fn convert(src: &Path, to: &str, q: Quality, prog: impl Fn(f32)) -> Result<PathBuf, String> {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = target_dir(src);
    // пишем в скрытый файл: недоделанный результат не примут за готовый
    let n = N.fetch_add(1, Ordering::Relaxed);
    let part = dir.join(format!(".hikari-{}-{n}.{to}", std::process::id()));
    // шелл закроют посреди работы — убрать недоделанное будет некому, кроме следующего запуска (sweep)
    let note = part_note();
    if let Err(e) = std::fs::write(&note, part.as_os_str().as_encoded_bytes()) {
        eprintln!("хранилка: {e}");
    }
    let r = run(src, to, &part, q, prog).and_then(|()| {
        let out = free_name(&dir, src, to);
        std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
        Ok(out)
    });
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    let _ = std::fs::remove_file(&note);
    r
}

/// где записано, какой файл сейчас недоделан: переживает и выход, и перезагрузку
fn part_note() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("hikari-shelf-part-{}", std::process::id()));
    }
    crate::config::state_dir().join("shelf-part")
}

/// При запуске: файл, который прошлый шелл не доделал, — прочь.
pub fn sweep() {
    sweep_note(&part_note());
}

fn sweep_note(note: &Path) {
    use std::os::unix::ffi::OsStringExt;
    let Ok(b) = std::fs::read(note) else { return };
    let part = PathBuf::from(std::ffi::OsString::from_vec(b));
    let name = part.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // только своё имя: .hikari-PID-N.формат
    let pid = name.strip_prefix(".hikari-").and_then(|n| n.split('-').next()).and_then(|p| p.parse::<u32>().ok());
    if let Some(pid) = pid.filter(|_| part.is_absolute()) {
        // его ещё пишет другой живой шелл (перезапуск — exec: pid тот же, а писать уже некому)
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if pid != std::process::id() && comm.trim() == "hikari" {
            return;
        }
        let _ = std::fs::remove_file(&part);
    }
    let _ = std::fs::remove_file(note);
}

fn run(src: &Path, to: &str, part: &Path, q: Quality, prog: impl Fn(f32)) -> Result<(), String> {
    if kind(src) == Kind::Image && kind(part) == Kind::Image {
        let mut c = Command::new("magick");
        // gif и webp умеют двигаться оба: все кадры, развёрнутые целиком. Остальным — первый
        let moves = matches!((ext(src).as_str(), to), ("gif", "webp") | ("webp", "gif"));
        if moves {
            // со входа, а не по имени: без номера кадра «%d» в имени magick понял бы по-своему
            c.arg(format!("{}:-", ext(src))).arg("-coalesce");
        } else {
            c.arg(magick_path(src, "[0]"));
        }
        c.args(["-auto-orient", "-quality", q[2]]);
        if matches!(to, "jpg" | "bmp") {
            // прозрачности там нет: без подложки она станет чёрной
            c.args(["-background", "white", "-alpha", "remove", "-alpha", "off"]);
        }
        if to == "ico" {
            // больше 256 px в ico не бывает
            c.args(["-resize", "256x256>"]);
        }
        c.arg(magick_path(part, ""));
        let input = if moves { std::fs::File::open(src).map_err(|e| e.to_string())?.into() } else { Stdio::null() };
        let o = crate::proc::owned(c.stdin(input)).output().map_err(|e| no_tool("imagemagick", e))?;
        return if o.status.success() { Ok(()) } else { Err(last_line(&o.stderr)) };
    }
    // gif сперва собирает палитру по всему ролику и до самого конца молчит: доли у него нет
    let total = if to == "gif" { 0.0 } else { seconds(src).unwrap_or(0.0) };
    if total > 0.0 {
        prog(0.0);
    }
    let opts: &[&str] = match to {
        "mp4" | "mkv" | "mov" => &["-c:v", "libx264", "-preset", "veryfast", "-crf", q[0], "-pix_fmt", "yuv420p", "-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2", "-c:a", "aac", "-b:a", "160k", "-sn"],
        "webm" => &["-c:v", "libvpx-vp9", "-crf", q[1], "-b:v", "0", "-deadline", "realtime", "-cpu-used", "6", "-row-mt", "1", "-c:a", "libopus", "-ac", "2", "-sn"],
        "gif" => &["-vf", "fps=15,scale='min(640,iw)':-2:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse"],
        "mp3" => &["-vn", "-c:a", "libmp3lame", "-q:a", q[3]],
        "opus" | "ogg" => &["-vn", "-c:a", "libopus", "-ac", "2", "-b:a", "128k"],
        "m4a" => &["-vn", "-c:a", "aac", "-b:a", "192k"],
        _ => &["-vn"],
    };
    let mut c = Command::new("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-progress", "pipe:1", "-i"]).arg(src).args(opts);
    if ext(src) == "gif" && to == "webm" {
        // палитру gif vp9 сам не берёт; так и прозрачность цела
        c.args(["-pix_fmt", "yuva420p"]);
    }
    c.arg(part);
    let mut child = crate::proc::owned(c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))
        .spawn()
        .map_err(|e| no_tool("ffmpeg", e))?;
    // ошибки читаем отдельно: полная труба остановила бы ffmpeg
    let err = child.stderr.take().map(|mut e| {
        std::thread::spawn(move || {
            let mut v = vec![];
            let _ = std::io::Read::read_to_end(&mut e, &mut v);
            v
        })
    });
    for l in child.stdout.take().into_iter().flat_map(|o| std::io::BufReader::new(o).lines()).map_while(Result::ok) {
        if let Some(us) = l.strip_prefix("out_time_us=").and_then(|v| v.parse::<f32>().ok()) {
            if total > 0.0 {
                prog((us / 1e6 / total).clamp(0.0, 1.0));
            }
        }
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    let err = err.and_then(|e| e.join().ok()).unwrap_or_default();
    if ok { Ok(()) } else { Err(last_line(&err)) }
}

fn last_line(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("?").chars().take(160).collect()
}

// ── действия ────────────────────────────────────────────────────────────────

impl App {
    pub fn shelf_open(&mut self, auto: bool) {
        let out = self.focus_out();
        self.shelf_open_on(out, auto);
    }

    fn shelf_open_on(&mut self, out: String, auto: bool) {
        if self.st.shelf.open || self.st.locked {
            return;
        }
        // без бара хранилки нет: спрятанный или закрытый окном — сначала поднять
        if self.st.bar_hidden || !self.bar_on(&out) || !self.st.set.shelf {
            return;
        }
        if !self.st.peek.on && (self.st.game.fullscreen || self.bar_tucked(&out)) {
            self.peek_set(true);
            self.st.peek.leave = None;
        }
        // всплывашка у бара стоит на том же месте, и ловец под ней забрал бы щелчки
        if self.st.popup.as_ref().is_some_and(|p| p.out == out) {
            self.close_popup();
        }
        self.close_menu();
        self.shelf_load();
        self.shelf_prune();
        self.shelf_thumbs();
        // ещё втягивается — просто растечётся снова; в другом баре — заново
        let s = &mut self.st.shelf;
        if (!s.grown && !s.busy) || s.out != out {
            *s.liquid.get_mut() = Liquid::default();
        }
        (s.open, s.grown, s.auto, s.out) = (true, true, auto, out);
        self.shelf_wake();
        self.sync_bar();
        // открыли командой, а курсор так и не пришёл
        self.shelf_leave(5000);
    }

    /// жидкость вернулась: поверхность бара снова обычной толщины
    pub fn shelf_shrink(&mut self) {
        self.st.shelf.grown = false;
        self.sync_bar();
    }

    /// жидкость пошла: бару нужны кадры
    fn shelf_wake(&mut self) {
        // закрытую никто не рисует и не успокоит: бар просил бы кадры вечно
        if !self.st.shelf.grown {
            return;
        }
        self.st.shelf.liquid.get_mut().live = true;
        self.dirty(&SKind::Bar);
    }

    pub fn shelf_close(&mut self) {
        let s = &mut self.st.shelf;
        s.let_go();
        if std::mem::replace(&mut s.open, false) {
            let l = s.liquid.get_mut();
            l.suck();
            l.turn();
            self.shelf_wake();
            // подняли бар над полноэкранным ради хранилки, а курсора на нём нет — пусть прячется
            let on_bar = self.ptr.is_some_and(|p| self.surfs.get(&p.0).is_some_and(|s| s.kind == SKind::Bar));
            if self.st.peek.on && self.st.peek.leave.is_none() && !on_bar {
                self.st.peek.leave = Some(Instant::now());
            }
        }
    }

    /// бар спрятался или ушёл с монитора — хранилка вместе с ним
    pub fn shelf_follow(&mut self) {
        let s = &self.st.shelf;
        if !s.grown {
            return;
        }
        if self.find_on(&SKind::Bar, &s.out).is_none() {
            self.shelf_reset();
            self.sync_bar();
        } else if !self.st.set.shelf {
            self.shelf_close();
        }
    }

    /// закрыть сразу, без анимации
    pub fn shelf_reset(&mut self) {
        let s = &mut self.st.shelf;
        s.let_go();
        (s.open, s.grown) = (false, false);
        *s.liquid.get_mut() = Liquid::default();
    }

    /// бросок принят: пока он читается и качается, хранилка не закрывается сама
    pub(crate) fn shelf_loading(&mut self) {
        self.st.shelf.loading += 1;
        self.shelf_wake();
    }

    /// своя папка для картинок из браузера: системный диалог
    pub(crate) fn shelf_choose_dir(&mut self) {
        if std::mem::replace(&mut self.st.record_dir_picking, true) {
            return;
        }
        let (set, tx) = (self.st.set.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Shelf(ShelfMsg::WebDir(crate::record_opts::pick_dir(&web_dir(&set)))));
        });
    }

    /// идёт конвертация, и её рисуют; без анимаций хватает кадра на каждую новую долю (ShelfMsg::Prog)
    pub(crate) fn shelf_pours(&self) -> bool {
        self.st.shelf.pouring() && self.st.animations()
    }

    /// бар не прятать: над хранилкой держат файл
    pub fn shelf_busy(&self) -> bool {
        self.st.shelf.over || self.st.shelf.grab.is_some()
    }

    /// снятое за сеанс: переживает перезапуск шелла, но не выход
    fn shelf_load(&mut self) {
        if std::mem::replace(&mut self.st.shelf.loaded, true) {
            return;
        }
        let l = clips_file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
        let l: Vec<PathBuf> = l.lines().map(PathBuf::from).filter(|p| p.is_file()).collect();
        let s = &mut self.st.shelf;
        *(if s.clips { &mut s.items } else { &mut s.other }) = l;
    }

    /// превью — когда их есть кому показать: снятое не трогаем, пока его страница выключена
    fn shelf_thumbs(&mut self) {
        let (s, clips) = (&self.st.shelf, self.st.set.shelf_clips);
        let l = [(&s.items, s.clips), (&s.other, !s.clips)];
        let l: Vec<PathBuf> = l.into_iter().filter(|x| clips || !x.1).flat_map(|x| x.0.clone()).collect();
        for p in &l {
            self.shelf_thumb(p);
        }
    }

    /// удалённые и переехавшие с прошлого раза — прочь; пока идёт конвертация, список не трогаем
    fn shelf_prune(&mut self) {
        let s = &mut self.st.shelf;
        if s.busy {
            return;
        }
        s.items.retain(|p| p.is_file());
        s.other.retain(|p| p.is_file());
        s.other_cur = s.other_cur.min(s.other.len().saturating_sub(1));
        s.settle();
    }

    fn shelf_save(&self) {
        let s = &self.st.shelf;
        let l = if s.clips { &s.items } else { &s.other };
        if let Some(f) = clips_file().filter(|_| s.loaded) {
            let l: Vec<_> = l.iter().map(|p| p.to_string_lossy()).collect();
            if let Err(e) = std::fs::write(f, l.join("\n")) {
                eprintln!("хранилка: {e}");
            }
        }
    }

    /// шелл записал ролик: ссылка на него — в начало снятого
    pub fn shelf_clip(&mut self, p: &Path) {
        self.shelf_load();
        let show = self.st.set.shelf && self.st.set.shelf_clips;
        if show {
            self.shelf_thumb(p);
        }
        let s = &mut self.st.shelf;
        let l = if s.clips { &mut s.items } else { &mut s.other };
        l.retain(|x| x != p);
        l.insert(0, p.to_path_buf());
        if s.clips {
            s.cur = 0;
        } else {
            s.other_cur = 0;
        }
        self.shelf_leaves(false);
        self.shelf_save();
        // сама поверх открытой всплывашки не лезет
        if show && self.st.set.shelf_clip_open && self.st.popup.is_none() {
            self.shelf_page(true);
            self.shelf_open(true);
            self.shelf_leave(4000);
        }
    }

    pub fn shelf_page(&mut self, clips: bool) {
        let s = &mut self.st.shelf;
        if s.clips == clips || s.busy {
            return;
        }
        s.clips = clips;
        std::mem::swap(&mut s.items, &mut s.other);
        std::mem::swap(&mut s.cur, &mut s.other_cur);
        s.settle();
        // новая страница падает из-за верхнего края
        let l = s.liquid.get_mut();
        (l.up.v, l.up.s) = (-70.0, 0.0);
        l.splash(60.0);
        self.shelf_leaves(false);
        if self.st.shelf.open {
            self.shelf_thumbs();
        }
    }

    /// закрыться самой через ms, если за это время не вернутся. Открылась от пронесённого мимо файла
    /// — всегда, иначе по настройке
    fn shelf_leave(&mut self, ms: u64) {
        if !self.st.shelf.auto && !self.st.set.shelf_autoclose {
            return;
        }
        self.st.shelf.leave = Some(Instant::now() + Duration::from_millis(ms));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms + 20));
            let _ = tx.send(Msg::Shelf(ShelfMsg::AutoClose));
        });
    }

    /// выпустить капли форматов текущего файла или втянуть их
    fn shelf_leaves(&mut self, on: bool) {
        let s = &mut self.st.shelf;
        s.hot = None;
        let f = s.formats();
        let l = s.liquid.get_mut();
        if on && !f.is_empty() {
            l.spill(&f);
        } else {
            l.suck();
        }
        self.shelf_wake();
    }

    fn shelf_thumb(&mut self, p: &Path) {
        if self.st.shelf.thumbs.contains_key(p) {
            return;
        }
        // пусто — уже снимается: второй раз не просить
        self.st.shelf.thumbs.insert(p.into(), vec![]);
        let (p, tx) = (p.to_path_buf(), self.tx.clone());
        std::thread::spawn(move || {
            // по одному: сотня брошенных файлов не должна запустить сотню ffmpeg
            static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let v = {
                let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
                thumb(&p)
            };
            let _ = tx.send(Msg::Shelf(ShelfMsg::Thumb(p, v)));
        });
    }

    pub fn shelf_ipc(&mut self, cmd: &str) {
        match cmd.trim() {
            "" if !self.st.shelf.open => self.shelf_open(false),
            "" => self.shelf_close(),
            // проверка без мыши (nest.sh)
            "next" => self.shelf_step(1),
            "page" => self.shelf_page(!self.st.shelf.clips),
            "tap" => self.shelf_tap(self.st.shelf.cur),
            "leaf" => self.shelf_convert(2),
            c => {
                if let Some(p) = c.strip_prefix("add ") {
                    self.shelf_open(false);
                    self.shelf_add(vec![PathBuf::from(p)]);
                }
            }
        }
    }

    fn shelf_add(&mut self, paths: Vec<PathBuf>) {
        self.shelf_page(false);
        self.shelf_leaves(false);
        let (files, rest): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.is_file());
        if files.is_empty() {
            if !rest.is_empty() {
                self.toast_note("в хранилку не положить", "папки она не берёт, только файлы");
            }
            // открылась ради этого — сама и закроется
            self.shelf_leave(1500);
            return;
        }
        for p in files {
            self.shelf_thumb(&p);
            let s = &mut self.st.shelf;
            // пока идёт конвертация, страница не переключается: файл всё равно — в «файлы»
            let (l, cur) = if s.clips { (&mut s.other, &mut s.other_cur) } else { (&mut s.items, &mut s.cur) };
            *cur = l.iter().position(|x| *x == p).unwrap_or_else(|| {
                l.push(p);
                l.len() - 1
            });
        }
        let s = &mut self.st.shelf;
        s.auto = false;
        s.liquid.get_mut().splash(170.0);
        if !self.st.shelf.inside {
            self.shelf_leave(4000);
        }
        self.dirty(&SKind::Bar);
    }

    pub fn shelf_remove(&mut self, p: &Path) {
        let s = &mut self.st.shelf;
        s.items.retain(|x| x != p);
        s.thumbs.remove(p);
        s.settle();
        self.shelf_leaves(false);
        self.shelf_save();
    }

    fn shelf_step(&mut self, d: i32) {
        let s = &mut self.st.shelf;
        let cur = (s.cur as i32 + d).clamp(0, (s.items.len() as i32 - 1).max(0)) as usize;
        if !s.busy && cur != s.cur {
            s.cur = cur;
            self.shelf_leaves(false);
        }
    }

    /// щелчок: по соседнему файлу — выбрать его, по текущему — капли форматов
    fn shelf_tap(&mut self, i: usize) {
        let s = &mut self.st.shelf;
        if s.busy || i >= s.items.len() || !s.open {
            return;
        }
        let on = i == s.cur && !s.liquid.get_mut().spilled();
        s.cur = i;
        self.shelf_leaves(on);
    }

    fn shelf_convert(&mut self, drop: usize) {
        let s = &mut self.st.shelf;
        let l = s.liquid.get_mut();
        let Some(f) = s.items.get(s.cur).cloned() else { return };
        let Some(to) = l.drops.get(drop).filter(|d| !d.back && !d.go).map(|d| d.f) else { return };
        if s.busy {
            return;
        }
        l.choose(drop, &f, s.cur);
        (s.busy, s.hot) = (true, None);
        let q = quality(&self.st.set.shelf_quality);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = convert(&f, to, q, |k| {
                let _ = tx.send(Msg::Shelf(ShelfMsg::Prog(k)));
            });
            let _ = tx.send(Msg::Shelf(ShelfMsg::Done(r.map(|o| (f, o)))));
        });
        self.shelf_wake();
    }

    /// Готово: ждём, пока файл дольётся доверху. Кадров может и не быть (закрыта, под полноэкранным
    /// окном) — тогда дольше трёх секунд не ждём.
    fn shelf_finish(&mut self) -> bool {
        let shown = self.st.shelf.open;
        let s = &mut self.st.shelf;
        let l = s.liquid.get_mut();
        let Some((since, r)) = &s.done else { return true };
        if r.is_ok() && shown && !l.full() && since.elapsed() < Duration::from_secs(3) {
            return false;
        }
        let r = r.clone();
        (s.done, s.busy) = (None, false);
        match r {
            Ok((src, out)) => {
                let i = s.items.iter().position(|p| *p == src).map_or(s.items.len(), |i| i + 1);
                s.items.insert(i, out.clone());
                s.cur = i;
                l.finish(Some(&out));
                self.shelf_thumb(&out);
                self.shelf_save();
            }
            Err(e) => {
                l.finish(None);
                self.toast_note("не сконвертировалось", &e);
            }
        }
        // пока конвертировалось, не закрывалась
        if !self.st.shelf.inside {
            self.shelf_leave(4000);
        }
        self.shelf_wake();
        true
    }

    pub fn shelf_msg(&mut self, m: ShelfMsg) {
        match m {
            ShelfMsg::Drop(r) => {
                self.st.shelf.loading = self.st.shelf.loading.saturating_sub(1);
                match r {
                    Ok(p) => self.shelf_add(p),
                    Err(e) => {
                        self.toast_note("картинка не скачалась", e);
                        self.shelf_wake();
                        self.shelf_leave(1500);
                    }
                }
            }
            ShelfMsg::WebDir(r) => {
                self.st.record_dir_picking = false;
                match r {
                    Ok(Some(p)) => {
                        self.st.set.shelf_web = "folder".into();
                        self.st.set.shelf_web_dir = p;
                        self.settings_changed();
                    }
                    Ok(None) => {}
                    Err(e) => self.pick_failed(e),
                }
                self.dirty(&SKind::Settings);
            }
            ShelfMsg::AutoClose => {
                let s = &self.st.shelf;
                let idle = !s.room() && !s.busy && s.grab.is_none() && !s.inside;
                if idle && s.leave.is_some_and(|t| t <= Instant::now()) {
                    self.shelf_close();
                }
            }
            ShelfMsg::Prog(k) => {
                self.st.shelf.liquid.get_mut().progress(k);
            }
            ShelfMsg::Thumb(p, v) => drop(self.st.shelf.thumbs.insert(p, v)),
            ShelfMsg::Done(r) => {
                self.st.shelf.liquid.get_mut().progress(1.0);
                self.st.shelf.done = Some((Instant::now(), r));
                let timer = calloop::timer::Timer::from_duration(Duration::from_millis(30));
                let _ = self.handle.insert_source(timer, |_, _, app: &mut App| {
                    if app.shelf_finish() {
                        calloop::timer::TimeoutAction::Drop
                    } else {
                        calloop::timer::TimeoutAction::ToDuration(Duration::from_millis(30))
                    }
                });
            }
        }
        self.dirty(&SKind::Bar);
    }

    /// файл держат над хранилкой или баром / унесли
    /// x — от середины бара: там он и вспухнет
    pub fn shelf_drag_over(&mut self, on: Option<String>, x: f32) {
        self.st.shelf.over = on.is_some();
        if let Some(out) = on {
            // открыта на другом мониторе — переезжает к файлу
            if self.st.shelf.out != out {
                self.st.shelf.open = false;
            }
            if !self.st.shelf.open {
                self.shelf_open_on(out, true);
                self.st.shelf.liquid.get_mut().touch(x);
            }
            self.shelf_leaves(false);
        } else {
            // между баром и хранилкой поверхность меняется: закрываемся не сразу
            let ms = if self.st.shelf.auto { 700 } else { 1500 };
            self.shelf_leave(ms);
        }
        self.dirty(&SKind::Bar);
    }

    /// мышь на баре: true — это место хранилки, модулям события не нужны
    pub(crate) fn shelf_pointer(&mut self, sid: u32, e: &PointerEvent) -> bool {
        let Some(s) = self.surfs.get(&sid).filter(|s| self.st.shelf.at(s)) else { return false };
        let v = View::new(&self.st.set, s.w, s.h);
        let raw = e.position;
        let (along, y) = v.back(raw.0, raw.1);
        let x = along + W as f64 / 2.0;
        // в толще бара — только ряд файлов, дальше от края — всё
        let half = self.st.shelf.items.len().clamp(1, self.st.shelf.seen.get().max(1)) as f64 * GAP as f64 / 2.0;
        let mine = y >= BAR_H as f64 || along.abs() < half;
        let leave = matches!(e.kind, PointerEventKind::Leave { .. });
        if leave || (!mine && self.st.shelf.grab.is_none()) {
            let s = &mut self.st.shelf;
            s.grab = None;
            if s.ptr.take().is_some() | s.hot.take().is_some() {
                self.mark(sid);
            }
            // просветы между каплями — тоже «ушёл»: закрываемся с запасом
            if std::mem::replace(&mut self.st.shelf.inside, false) {
                self.shelf_leave(1500);
            }
            return false;
        }
        (self.st.shelf.inside, self.st.shelf.leave) = (true, None);
        self.st.shelf.ptr = Some((x, y));
        // с модуля — прямо в хранилку: поверхность та же, и ухода курсора его подсказка не дождётся
        if self.st.tip.is_some() {
            self.privacy_tip_close();
        }
        self.shelf_mouse(sid, e, raw, x, y);
        // вход разбирает и бар: поднятый над полноэкранным не прячется, курсор меняется
        !matches!(e.kind, PointerEventKind::Enter { .. })
    }

    fn shelf_mouse(&mut self, sid: u32, e: &PointerEvent, raw: (f64, f64), x: f64, y: f64) {
        match e.kind {
            PointerEventKind::Press { button: 0x110, serial, .. } if !self.st.shelf.busy => {
                self.press_serial = serial;
                let s = &mut self.st.shelf;
                s.grab = Some(Grab { x, y, to: s.cur as f32, hit: s.hit(x, y), pan: false });
            }
            PointerEventKind::Motion { .. } => {
                self.ptr = Some((sid, raw.0, raw.1));
                self.st.shelf.auto = false;
                let pages = self.st.set.shelf_clips;
                let s = &mut self.st.shelf;
                s.hot = s.liquid.get_mut().drop_at(x as f32, y as f32);
                let hover = s.hit(x, y);
                let over = s.hot.is_some() || hover.is_some() || (pages && page_at(x, y).is_some());
                self.set_cursor(if over { Cur::Pointer } else { Cur::Default });
                self.mark(sid);
                let s = &mut self.st.shelf;
                let Some(g) = &mut s.grab else { return };
                let (dx, dy) = (x - g.x, y - g.y);
                if !g.pan {
                    if dx.hypot(dy) < 7.0 {
                        return;
                    }
                    // вниз — файл наружу
                    if let Some(p) = g.hit.filter(|_| dy > dx.abs()).and_then(|i| s.items.get(i)).cloned() {
                        s.grab = None;
                        self.shelf_dnd_start(p);
                        return;
                    }
                    g.pan = true;
                }
                let to = (g.to - (dx / STEP) as f32).round().max(0.0) as i32;
                let d = to - s.cur as i32;
                self.shelf_step(d);
            }
            PointerEventKind::Release { button: 0x110, .. } => match self.st.shelf.grab.take() {
                Some(g) if g.pan => {}
                Some(_) if self.st.set.shelf_clips && page_at(x, y).is_some() => {
                    self.shelf_page(page_at(x, y) == Some(true))
                }
                Some(Grab { hit: Some(i), .. }) => self.shelf_tap(i),
                Some(_) => match self.st.shelf.liquid.get_mut().drop_at(x as f32, y as f32) {
                    Some(d) => self.shelf_convert(d),
                    None => self.shelf_leaves(false),
                },
                None => {}
            },
            PointerEventKind::Axis { vertical, horizontal, .. } => {
                let d = [
                    vertical.discrete as f64,
                    vertical.value120 as f64 / 120.0,
                    vertical.absolute / 15.0,
                    horizontal.absolute / 15.0,
                ]
                .into_iter()
                .find(|d| d.abs() >= 0.01);
                if let Some(d) = d {
                    // тачпад шлёт мелкие доли: копим до целого файла
                    let s = &mut self.st.shelf;
                    s.wheel += d;
                    let n = s.wheel.trunc();
                    s.wheel -= n;
                    self.shelf_step(n as i32);
                }
                if vertical.stop || horizontal.stop {
                    self.st.shelf.wheel = 0.0;
                }
            }
            _ => {}
        }
        self.mark(sid);
    }

    pub(crate) fn shelf_key(&mut self, e: &KeyEvent) {
        if !self.st.shelf.open {
            return;
        }
        let s = &mut self.st.shelf;
        let (cur, clips, hot) = (s.cur, s.clips, s.hot);
        let l = s.liquid.get_mut();
        let (drops, spilled) = (l.drops.len(), l.spilled());
        match e.keysym {
            Keysym::Escape if spilled => self.shelf_leaves(false),
            Keysym::Escape => self.shelf_close(),
            Keysym::Tab if self.st.set.shelf_clips => self.shelf_page(!clips),
            // капли выпущены — стрелки ходят по ним
            Keysym::Left | Keysym::Up if spilled => s.hot = Some(hot.map_or(drops / 2, |h| h.saturating_sub(1))),
            Keysym::Right | Keysym::Down if spilled => s.hot = Some(hot.map_or(drops / 2, |h| (h + 1).min(drops - 1))),
            Keysym::Left | Keysym::Up => self.shelf_step(-1),
            Keysym::Right | Keysym::Down => self.shelf_step(1),
            Keysym::Return if spilled => self.shelf_convert(hot.unwrap_or(drops / 2)),
            Keysym::Return => self.shelf_tap(cur),
            Keysym::Delete if !s.busy => {
                if let Some(p) = s.items.get(cur).cloned() {
                    self.shelf_remove(&p);
                }
            }
            _ => {}
        }
    }
}

fn clips_file() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("hikari-shelf-clips"))
}

/// точка страницы под курсором: true — «снятое»
fn page_at(x: f64, y: f64) -> Option<bool> {
    let d = x - W as f64 / 2.0;
    ((52.0..66.0).contains(&y) && d.abs() < 22.0).then_some(d > 0.0)
}

/// Настройки → хранилка (черновая вкладка)
pub fn tab(ui: &mut Ui, st: &State, b: R) {
    use crate::ui::{Act, Tone};
    let s = &st.set;
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, "хранилка");
    let row = |ui: &mut Ui, y: &mut i32, text, hint, on, key| {
        ui.toggle(R::new(b.x, *y, b.w, 40), text, hint, on, Act::SBool(key));
        *y += 48;
    };
    row(ui, &mut y, "хранилка под баром", "файлы под рукой и конвертер; прячется вместе с баром", s.shelf, "shelf");
    if !s.shelf {
        return;
    }
    row(ui, &mut y, "открывать, когда файл поднесли к бару", "", s.shelf_drag, "shelf_drag");
    row(ui, &mut y, "закрывать, когда курсор ушёл", "через полторы секунды", s.shelf_autoclose, "shelf_autoclose");
    row(ui, &mut y, "убирать файл, когда его вытащили", "сам файл остаётся на месте", s.shelf_take, "shelf_take");
    y = crate::settings::title(ui, b.x, y + 6, b.w, "картинки из браузера");
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "куда сохранять брошенное на хранилку", ui.t.text_dim);
    y += 26;
    let w = (b.w - 12) / 3;
    for (i, (id, name)) in [("downloads", "загрузки"), ("desktop", "рабочий стол"), ("folder", "своя папка…")].into_iter().enumerate() {
        let on = s.shelf_web == id;
        let r = R::new(b.x + i as i32 * (w + 6), y, w, 28);
        // папку выбирают в окне: щелчок открывает его и у уже выбранной
        let act = if id == "folder" { Act::SCycle("shelf_web_choose") } else { Act::SPick("shelf_web", id) };
        let free = id != "folder" || !st.record_dir_picking;
        ui.button(r, name, "", if on { Tone::Primary } else { Tone::Plain }, false, free, act);
    }
    y += 34;
    if s.shelf_web == "folder" {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), &hikari_px::paths::pretty(Path::new(&s.shelf_web_dir)), ui.t.text_dim);
        y += 26;
    }
    y = crate::settings::title(ui, b.x, y + 6, b.w, "снятое");
    row(ui, &mut y, "страница «снятое»", "видео, записанные за этот сеанс", s.shelf_clips, "shelf_clips");
    if s.shelf_clips {
        row(ui, &mut y, "показывать, когда видео снято", "откроется на 4 секунды", s.shelf_clip_open, "shelf_clip_open");
    }
    y = crate::settings::title(ui, b.x, y + 6, b.w, "качество конвертации");
    let w = (b.w - 12) / 3;
    for (i, (id, name)) in [("low", "лёгкое"), ("mid", "обычное"), ("high", "высокое")].into_iter().enumerate() {
        let tone = if s.shelf_quality == id { Tone::Primary } else { Tone::Plain };
        let r = R::new(b.x + i as i32 * (w + 6), y, w, 28);
        ui.button(r, name, "", tone, false, true, Act::SPick("shelf_quality", id));
    }
}

/// картинка под курсором, когда файл тянут наружу
pub fn drag_icon(px: &mut [u32], st: &State, p: &Path) {
    let mut cv = Canvas::new(px, ICON, ICON);
    match st.shelf.thumbs.get(p).filter(|v| !v.is_empty()) {
        Some(v) => draw_thumb(&mut cv, v, R::new(0, 0, ICON, ICON), 0.9),
        None => draw_glyph(&mut cv, kind(p), TH - 10, TH - 10, st.t.text_hi),
    }
}
pub const ICON: i32 = 2 * TH;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_never_replaces_a_file() {
        let d = std::env::temp_dir().join(format!("hikari-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let src = d.join("клип.mov");
        assert_eq!(free_name(&d, &src, "mp4"), d.join("клип.mp4"));
        std::fs::write(d.join("клип.mp4"), "x").unwrap();
        assert_eq!(free_name(&d, &src, "mp4"), d.join("клип (1).mp4"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// то, на чём спотыкались: «%d» в имени, прозрачность в jpg, звук 5.1 в webm
    #[test]
    fn awkward_files_convert() {
        if !crate::proc::which("magick") || !crate::proc::which("ffmpeg") {
            return;
        }
        let d = std::env::temp_dir().join(format!("hikari-conv-%d-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let png = d.join("а%03d [1].png");
        image::RgbaImage::new(8, 8).save(&png).unwrap();
        let jpg = convert(&png, "jpg", quality("mid"), |_| ()).unwrap();
        assert_eq!(jpg, d.join("а%03d [1].jpg"));
        assert!(image::open(&jpg).unwrap().to_rgb8().get_pixel(4, 4).0.iter().all(|&c| c > 250), "чёрный фон");
        assert_eq!(thumb(&png).len(), (TH * TH) as usize);
        let mkv = d.join("кино.mkv");
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc=d=0.3:s=65x49", "-f", "lavfi", "-i", "sine=d=0.3"]);
        c.args(["-af", "aformat=channel_layouts=5.1(side)", "-c:a", "ac3", "-c:v", "ffv1"]).arg(&mkv);
        assert!(c.status().unwrap().success());
        // живая картинка остаётся живой
        let gif = d.join("кот%d [2].gif");
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc=d=0.5:s=33x21:r=10"]).arg(&gif);
        assert!(c.status().unwrap().success());
        let frames = |p: &Path| {
            let input = std::fs::File::open(p).unwrap();
            let o = Command::new("magick").args(["identify", &format!("{}:-", ext(p))]).stdin(input).output().unwrap();
            o.stdout.iter().filter(|&&b| b == b'\n').count()
        };
        let webp = convert(&gif, "webp", quality("mid"), |_| ()).unwrap();
        let back = convert(&webp, "gif", quality("mid"), |_| ()).unwrap();
        assert_eq!((frames(&gif), frames(&webp), frames(&back)), (5, 5, 5));
        for to in ["mp4", "webm"] {
            let v = convert(&gif, to, quality("mid"), |_| ()).unwrap();
            assert!(seconds(&v).unwrap() > 0.4, "{to}");
        }
        for to in ["webm", "opus", "mp4"] {
            let src = if to == "opus" { d.join("кино.webm") } else { mkv.clone() };
            convert(&src, to, quality("low"), |_| ()).unwrap_or_else(|e| panic!("{to}: {e}"));
        }
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(".hikari")).collect();
        assert!(left.is_empty() && !part_note().exists(), "остались недоделанные файлы");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// сколько стоит кадр бара с хранилкой, пока идёт конвертация: --ignored --nocapture
    #[test]
    #[ignore]
    fn frame_cost() {
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let s = &mut st.shelf;
        s.items = (0..40).map(|i| PathBuf::from(format!("/нет/{i}.mov"))).collect();
        (s.out, s.open, s.grown) = ("test".into(), true, true);
        let (w, h) = (1920, H);
        let mut px = vec![0u32; (w * h) as usize];
        let mut fonts = crate::font::Fonts::with("Inter");
        let mut icons = crate::icons::Icons::new("hicolor");
        for name in ["ряд", "капли", "конвертация"] {
            let (f, cur) = (st.shelf.formats(), st.shelf.items[0].clone());
            match name {
                "капли" => st.shelf.liquid.get_mut().spill(&f),
                "конвертация" => st.shelf.liquid.get_mut().choose(2, &cur, 0),
                _ => {}
            }
            let at = Instant::now();
            for _ in 0..200 {
                px.fill(0);
                let mut ui = Ui {
                    cv: Canvas::new(&mut px, w, h), f: &mut fonts, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                draw_bar(&mut ui, &st, "test", w, h);
            }
            println!("{name}: {:.2} мс на кадр", at.elapsed().as_secs_f32() * 1000.0 / 200.0);
        }
    }

    /// шелл закрыли посреди конвертации: следующий убирает кусок, но только свой
    #[test]
    fn next_start_sweeps_the_unfinished_file() {
        let d = std::env::temp_dir().join(format!("hikari-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let note = d.join("note");
        for (name, gone) in [(format!(".hikari-{}-0.webm", std::process::id()), true), ("отпуск.mov".into(), false)] {
            let p = d.join(name);
            std::fs::write(&p, "x").unwrap();
            std::fs::write(&note, p.as_os_str().as_encoded_bytes()).unwrap();
            sweep_note(&note);
            assert_eq!((p.exists(), note.exists()), (!gone, false));
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// ряд уехал под стоящим курсором — под ним уже другой файл; закрытая сразу ничего не помнит
    #[test]
    fn hover_follows_the_row() {
        let mut s = Shelf { items: (0..9).map(|i| PathBuf::from(format!("/нет/{i}.mov"))).collect(), ..Default::default() };
        s.opened("t");
        s.ptr = Some((W as f64 / 2.0 + 25.0, 30.0));
        let was = s.hover().unwrap();
        s.cur = 6;
        s.opened("t");
        assert_eq!(s.hover(), Some(was + 3));
        (s.inside, s.over) = (true, true);
        s.let_go();
        assert!(!s.inside && !s.over && s.hover().is_none());
    }

    #[test]
    fn own_format_is_not_offered() {
        assert!(!formats(Path::new("/a.JPEG")).contains(&"jpg"));
        assert!(formats(Path::new("/a.pdf")).is_empty());
    }

    /// место хранилки переводится на поверхность бара и обратно у каждого края
    #[test]
    fn view_maps_every_edge_both_ways() {
        for edge in ["top", "bottom", "left", "right"] {
            for (float, pc) in [(false, 100), (true, 100), (true, 60)] {
                let mut set = crate::config::Settings::default();
                set.bar_pos = edge.into();
                (set.bar_float, set.bar_width_pc) = (float, pc);
                let deep = crate::bar::geo(&set, 1000).2 + H - BAR_H;
                let (w, h) = if crate::bar::vert(&set) { (deep, 1000) } else { (1000, deep) };
                let v = View::new(&set, w, h);
                let r = v.r(100, 40, 8, 4);
                assert!(r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h, "{edge} {r:?}");
                let (x, y) = v.back(r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
                assert_eq!((x + W as f64 / 2.0, y), (104.0, 42.0), "{edge} {float}");
                // бар — у своего края поверхности
                let (dx, dy) = v.shift();
                let bar = v.r(W / 2, 0, 1, BAR_H);
                let at = if crate::bar::vert(&set) { bar.x == dx } else { bar.y == dy };
                assert!(at, "{edge} {float}: {bar:?} {:?}", (dx, dy));
            }
        }
    }

    /// предпросмотр бара в настройках рисуется тем же кодом, но хранилку не трогает
    #[test]
    fn preview_does_not_disturb_the_shelf() {
        let mut set = crate::config::Settings::default();
        (set.bar_split, set.bar_center) = (true, vec!["clock".into()]);
        let mut st = State::new(set, crate::wm::Wm::default());
        (st.shelf.out, st.shelf.open, st.shelf.grown) = ("t".into(), true, true);
        let mut fonts = crate::font::Fonts::with("Inter");
        let mut icons = crate::icons::Icons::new("hicolor");
        let mut paint = |st: &State, w: i32, real: bool| {
            let mut px = vec![0u32; (w * H) as usize];
            let mut ui = Ui {
                cv: Canvas::new(&mut px, w, H), f: &mut fonts, ic: &mut icons, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            if real {
                draw_bar(&mut ui, st, "t", w, H);
            } else {
                crate::bar::draw(&mut ui, st, "t", w, BAR_H);
                assert!(!ui.anim, "предпросмотр просит кадры из-за хранилки");
            }
        };
        paint(&st, 1600, true);
        let seat = st.shelf.seat.borrow()["t"];
        paint(&st, 500, false);
        assert_eq!(st.shelf.seat.borrow()["t"], seat);
    }

    /// Размер поверхности меняет композитор, и не сразу. Хранилка уже открыта, а поверхность прежняя —
    /// бар рисуется обычным; уже закрыта, а поверхность ещё толстая — он на своём месте у края.
    #[test]
    fn bar_does_not_blink_while_the_surface_changes_size() {
        let mut fonts = crate::font::Fonts::with("Inter");
        let mut icons = crate::icons::Icons::new("hicolor");
        for (edge, island, split) in [
            ("top", true, false), ("bottom", true, false), ("top", false, true), ("bottom", false, true),
            ("bottom", false, false), ("left", false, true), ("right", false, false),
        ] {
            let mut set = crate::config::Settings::default();
            (set.bar_pos, set.island_edge) = (edge.into(), edge.into());
            (set.bar_island, set.bar_split) = (island, split);
            (set.bar_center, set.island_mods) = (vec!["kb".into()], vec!["kb".into()]);
            let side = crate::bar::vert(&set);
            let thin = crate::bar::geo(&set, 760).2;
            let mut st = State::new(set, crate::wm::Wm::default());
            st.shelf.out = "t".into();
            let mut paint = |st: &State, deep: i32| {
                let (w, h) = if side { (deep, 760) } else { (760, deep) };
                let mut px = vec![0u32; (w * h) as usize];
                let mut ui = Ui {
                    cv: Canvas::new(&mut px, w, h), f: &mut fonts, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                draw_bar(&mut ui, st, "t", w, h);
                (px, w, h)
            };
            let (calm, w, h) = paint(&st, thin);
            let (thick, tw, th) = paint(&st, thin + H - BAR_H);
            let (dx, dy) = (if edge == "right" { tw - w } else { 0 }, if edge == "bottom" { th - h } else { 0 });
            for y in 0..h {
                for x in 0..w {
                    let (a, b) = (calm[(y * w + x) as usize], thick[((y + dy) * tw + x + dx) as usize]);
                    assert_eq!(a, b, "{edge} {island} {split}: бар съехал в {x} {y}");
                }
            }
            (st.shelf.open, st.shelf.grown) = (true, true);
            assert!(paint(&st, thin).0 == calm, "{edge} {island} {split}: мигнул в первом кадре");
        }
    }

    /// Бар с хранилкой у каждого края. HIKARI_SHELF_QA=папка с файлами: снимки — в неё.
    #[test]
    fn qa_bar_with_shelf_on_each_edge() {
        let Some(dir) = std::env::var_os("HIKARI_SHELF_QA").map(PathBuf::from) else { return };
        let files = ["обои.png", "отпуск.mov", "голос.flac", "смета.pdf"].map(|n| dir.join(n));
        let thumbs: Vec<_> = files.iter().map(|p| thumb(p)).collect();
        for (edge, look) in [
            ("top", "split-off"), ("top", ""), ("bottom", ""), ("left", ""), ("right", ""), ("top", "float"), ("bottom", "float"),
            ("top", "split"), ("bottom", "split"), ("left", "split"), ("top", "split-float"), ("right", "split-float"),
            ("top", "island-hang"), ("top", "island"), ("bottom", "island"), ("bottom", "island-hang"),
            ("top", "tight"), ("bottom", "tight-split"), ("left", "tight"), ("right", "tight-split"),
        ] {
            let mut set = crate::config::Settings::default();
            set.lang = "ru".into();
            set.bar_pos = edge.into();
            (set.bar_float, set.bar_split) = (look.contains("float"), look.contains("split"));
            set.bar_center = vec!["clock".into()];
            set.bar_right = ["cpu", "ram"].map(String::from).into();
            if look.contains("off") {
                // часы по центру, модули при них — справа: плашка смещена
                set.bar_center = ["clock", "cpu"].map(String::from).into();
                set.bar_center_align = "clock".into();
            }
            if look.contains("tight") {
                // модулей до самой середины: те, что под файлами, должны уйти
                set.bar_left = ["launcher", "cpu", "ram", "sep", "disk", "battery"].map(String::from).into();
                set.bar_right = ["disk", "cpu", "ram", "power"].map(String::from).into();
            }
            if look.contains("island") {
                (set.bar_island, set.island_hang, set.island_edge) = (true, look.contains("hang"), edge.into());
            }
            let side = crate::bar::vert(&set);
            let thin = crate::bar::geo(&set, 760).2;
            let mut st = State::new(set, crate::wm::Wm::default());
            let s = &mut st.shelf;
            s.items = files.to_vec();
            s.thumbs = files.iter().cloned().zip(thumbs.iter().cloned()).collect();
            (s.out, s.open, s.grown, s.cur) = ("test".into(), true, true, 1);
            s.liquid.get_mut().side = side;
            let go = |st: &mut State, secs: f32| {
                for _ in 0..(secs * 60.0) as i32 {
                    let (a, items) = (st.shelf.aim(), st.shelf.items.clone());
                    st.shelf.liquid.get_mut().step(&items, a, 1.0 / 60.0);
                }
            };
            let snap = |st: &State, name: &str| {
                let deep = thin + st.shelf.extra("test");
                let (w, h) = if side { (deep, 760) } else { (760, deep) };
                let mut px = vec![0u32; (w * h) as usize];
                let mut fonts = crate::font::Fonts::with("Inter");
                let mut icons = crate::icons::Icons::new("hicolor");
                let mut ui = Ui {
                    cv: Canvas::new(&mut px, w, h), f: &mut fonts, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                let input = draw_bar(&mut ui, st, "test", w, h);
                // мышь ловится только внутри поверхности и не вся: под хранилкой живут окна
                for r in input.iter().flatten() {
                    assert!(r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h, "{edge} {look}: {r:?} в {w}x{h}");
                }
                // под файлами чужих модулей нет: ни вида, ни щелчка
                st.shelf.own.set(true);
                if let Some(hole) = st.shelf.hole("test").filter(|_| st.shelf.open && st.shelf.lift("test").is_none()) {
                    for z in ui.zones.iter().filter(|z| z.act != crate::ui::Act::BarBg && !z.r.empty()) {
                        let (a, b) = if side { (z.r.y, z.r.bottom()) } else { (z.r.x, z.r.right()) };
                        assert!(b <= 380 - hole + 4 || a >= 380 + hole - 4, "{edge} {look}: {:?} под файлами", z.r);
                    }
                }
                st.shelf.own.set(false);
                image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = px[(y * w as u32 + x) as usize];
                    let k = 255 - (p >> 24);
                    let mix = |s: u32, b: u32| ((p >> s & 255) + b * k / 255).min(255) as u8;
                    image::Rgba([mix(16, 0x22), mix(8, 0x35), mix(0, 0x5a), 255])
                })
                .save(dir.join(format!("edge-{edge}{look}-{name}.png")))
                .unwrap();
            };
            // бар сообщает форму первым кадром
            snap(&st, "0start");
            go(&mut st, 0.1);
            snap(&st, "0swell");
            go(&mut st, 3.0);
            let f = st.shelf.formats();
            st.shelf.liquid.get_mut().spill(&f);
            go(&mut st, 3.0);
            snap(&st, "1drops");
            st.shelf.liquid.get_mut().suck();
            go(&mut st, 2.0);
            // над вторым файлом из четырёх
            st.shelf.ptr = Some((W as f64 / 2.0 - GAP as f64 / 2.0, 30.0));
            snap(&st, "2name");
            st.shelf.ptr = None;
            st.shelf.open = false;
            st.shelf.liquid.get_mut().turn();
            go(&mut st, 0.08);
            snap(&st, "3early");
            go(&mut st, 0.1);
            snap(&st, "3closing");
            go(&mut st, 4.0);
            assert!(st.shelf.gone(), "{edge}: не вернулась в бар");
            snap(&st, "3last");
            st.shelf.grown = false;
            snap(&st, "4closed");
        }
    }
}
