// Задачи (модуль бара `jobs`): кольцо, пока что-то идёт — пакетник, сборка, загрузка браузера,
// curl / wget / git, таймер. Процент — где он известен (pacman: пакеты по его журналу, таймер —
// оставшееся), иначе по кольцу бежит дуга. Несколько задач — несколько дуг и «×N». Закончилось —
// галочка (или крестик) и уведомление.
// ЛКМ — свой список: чей процесс, в каком окне (щелчок — фокус на это окно), стоп сборки или
// скачивания, открыть скачанное, пауза и крестик у таймера.
//
// Процессы и загрузки ищет своя нить раз в секунду (/proc, папка загрузок), пока модуль стоит в баре
// или островке. Только процессы с терминалом (у пакетника — любые: его зовут и из графических
// программ): фоновые curl служб и `cargo check` редактора задачами не считаются. Таймеры — те же,
// что у виджета (timer.rs, одно хранилище); из лаунчера их задают фразой («5m чай»).

use crate::app::{App, Msg, SKind, State};
use crate::font::{px, PX};
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Ui};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// сторона кольца, px
pub const SIZE: i32 = 16;
/// появление и исчезновение, мс
const POP_MS: f32 = 240.0;
/// «готово»: значок появляется и гаснет, мс
const FIN_MS: u128 = 1500;
/// процесс моложе — ещё не задача (быстрые git status, pacman -Qi)
const MIN_AGE: f64 = 2.0;
/// законченные в списке — столько, потом уходят сами
const DONE_KEEP: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pkg,
    Build,
    Fetch,
    Dl,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// процесс: «p<pid>:<старт>», загрузка: «d<путь>»
    pub key: String,
    pub kind: Kind,
    /// «pacman -Syu», «cargo build», имя файла
    pub name: String,
    /// «установка 12 из 40», «12.3M · 2.1M/с»
    pub detail: String,
    pub pid: u32,
    /// процесс и его предки: по ним ищется окно (терминал, в котором идёт сборка)
    pub chain: Vec<u32>,
    /// начало, unix с
    pub start: u64,
    pub progress: Option<f32>,
    /// загрузка: каким файлом станет
    pub file: Option<PathBuf>,
}

/// законченная задача в списке
pub struct Done {
    pub job: Job,
    pub ok: bool,
    pub at: Instant,
    pub secs: u64,
}

pub struct Jobs {
    pub list: Vec<Job>,
    pub done: Vec<Done>,
    /// нити — искать ли (модуль поставлен)
    pub want: Arc<AtomicBool>,
    /// последнее «закончилось»: удачно ли и когда (вспышка на колесе)
    pub flash: Option<(bool, Instant)>,
    /// кольцо видно (есть задачи) и с какого мига: появление и исчезновение
    pub shown: std::cell::Cell<(bool, Instant)>,
    /// своё уведомление → файл и окно для его кнопок
    pub notes: HashMap<u32, (Option<PathBuf>, Option<u64>)>,
    /// процессы, которым послан SIGINT отсюда: ушли — «прервано», а не «готово»
    pub stopped: HashSet<String>,
    seq: u32,
}

impl Default for Jobs {
    fn default() -> Self {
        Jobs {
            list: vec![],
            done: vec![],
            want: Default::default(),
            flash: None,
            shown: std::cell::Cell::new((false, Instant::now() - Duration::from_secs(10))),
            notes: HashMap::new(),
            stopped: HashSet::new(),
            seq: 0,
        }
    }
}

/// модуль стоит в баре или островке
pub fn placed(s: &crate::config::Settings) -> bool {
    s.on_bar("jobs")
        || s.island_mods
            .iter()
            .chain(&s.island_left)
            .chain(&s.island_right)
            .any(|m| m == "jobs")
}

fn kind_on(s: &crate::config::Settings, k: Kind) -> bool {
    match k {
        Kind::Pkg => s.jobs_pkg,
        Kind::Build => s.jobs_build,
        Kind::Fetch => s.jobs_fetch,
        Kind::Dl => s.jobs_dl,
    }
}

// ── что идёт ────────────────────────────────────────────────────────────────

/// строка списка: задача-процесс, загрузка или таймер
pub enum Item<'a> {
    Job(&'a Job),
    Timer(u32, &'a crate::timer::Timer),
}

/// идущее сейчас: задачи по настройкам, потом таймеры (идут или на паузе)
pub fn active(st: &State) -> Vec<Item<'_>> {
    let mut v: Vec<Item> = st
        .jobs
        .list
        .iter()
        .filter(|j| kind_on(&st.set, j.kind))
        // сборка обновления шелла — своей задачей (ниже), её cargo не повторять
        .filter(|j| st.upd.job.as_ref().is_none_or(|u| !j.chain.contains(&u.pid)))
        .map(Item::Job)
        .collect();
    if let Some(j) = &st.upd.job {
        v.insert(0, Item::Job(j));
    }
    if st.set.jobs_timers {
        let mut ts: Vec<(&u32, &crate::timer::Timer)> = st
            .timers
            .iter()
            .filter(|(_, t)| t.running() || t.left > 0)
            .collect();
        ts.sort_by_key(|(id, _)| **id);
        v.extend(ts.into_iter().map(|(id, t)| Item::Timer(*id, t)));
    }
    v
}

/// что рисует колесо
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Face {
    Idle,
    /// хвосты бегут (сколько их)
    Spin(usize),
    /// заполнено на долю; таймер — своим цветом
    Fill(f32, bool),
    /// закончилось: удачно ли, сколько мс назад
    Fin(bool, u128),
}

/// доля и подпись одного таймера: обратный отсчёт убывает, секундомер — круг в минуту
fn timer_face(t: &crate::timer::Timer, now: u64) -> (f32, String) {
    let shown = t.shown(now);
    if t.stopwatch() {
        ((shown % 60) as f32 / 60.0, crate::timer::fmt(shown))
    } else {
        (shown as f32 / t.set.max(1) as f32, crate::timer::fmt(shown))
    }
}

/// колесо и подпись модуля
pub fn face(st: &State) -> (Face, String) {
    let items = active(st);
    let now = hikari_px::time::unix_now();
    match items.len() {
        0 => match st.jobs.flash {
            Some((ok, at)) if at.elapsed().as_millis() < FIN_MS => {
                (Face::Fin(ok, at.elapsed().as_millis()), String::new())
            }
            _ => (Face::Idle, String::new()),
        },
        1 => {
            let pct = st.set.jobs_label == "pct";
            match &items[0] {
                Item::Timer(_, t) => {
                    let (v, s) = timer_face(t, now);
                    (
                        Face::Fill(v.clamp(0.0, 1.0), true),
                        if pct { s } else { String::new() },
                    )
                }
                Item::Job(j) => match j.progress {
                    Some(p) => (
                        Face::Fill(p.clamp(0.0, 1.0), false),
                        if pct {
                            format!("{}%", (p * 100.0).round())
                        } else {
                            String::new()
                        },
                    ),
                    None => (Face::Spin(1), String::new()),
                },
            }
        }
        n => (
            Face::Spin(n.min(3)),
            if st.set.jobs_label == "off" {
                String::new()
            } else {
                format!("×{n}")
            },
        ),
    }
}

/// Кольцо крутится: бару нужны кадры (tick_interval). 25 в секунду хватает для плавности, а сборка
/// идёт долго — полный темп зря грел бы процессор
pub fn step_ms(st: &State) -> Option<u64> {
    if !placed(&st.set) {
        return None;
    }
    match face(st).0 {
        Face::Spin(_) => Some(40),
        _ => None,
    }
}

/// оборот дуги, мс
fn speed(s: &crate::config::Settings) -> u64 {
    match s.jobs_speed.as_str() {
        "slow" => 1700,
        "fast" => 800,
        _ => 1200,
    }
}

fn color(ui: &Ui, s: &crate::config::Settings) -> C {
    let t = ui.t;
    match s.jobs_color.as_str() {
        "accent2" => t.accent2,
        "text" => t.text,
        _ => t.red,
    }
}

/// как рисовать кольцо: цвета задачи и таймера, заливка внутри (jobs_pct = sector), оборот и время
#[derive(Clone, Copy)]
struct Look {
    col: C,
    timer: C,
    sector: bool,
    turn: u64,
    ms: u128,
}

impl Look {
    fn new(ui: &Ui, st: &State) -> Look {
        Look { col: color(ui, &st.set), timer: ui.t.warn, sector: st.set.jobs_pct != "dots", turn: speed(&st.set), ms: st.started.elapsed().as_millis() }
    }
}

/// Кольцо в квадрате r. pres — доля появления, dim — пустое видно бледно
fn wheel(ui: &mut Ui, r: R, f: Face, pres: f32, dim: bool, k: Look) {
    use crate::smooth::arc;
    let t = ui.t;
    let mid = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let thick = (r.w as f32 * 0.15).max(2.0);
    // появляется, вырастая из середины
    let rad = (r.w as f32 - thick) / 2.0 * (0.6 + 0.4 * pres);
    match f {
        Face::Fin(ok, age) => {
            let grow = (age as f32 / 180.0).min(1.0);
            let a = if age < 900 { grow } else { 1.0 - (age - 900) as f32 / (FIN_MS - 900) as f32 };
            let side = (r.w as f32 * (0.7 + 0.45 * grow)) as i32;
            let c = if ok { t.ok } else { t.alert };
            crate::ctlpanel::icon_mid(ui, r, if ok { "check" } else { "close" }, side, c.fade(a.clamp(0.0, 1.0)));
        }
        Face::Idle => {
            let a = (if dim { 0.28f32 } else { 0.0 }).max(pres * 0.5);
            if a > 0.01 {
                arc(ui, mid, rad, thick, 0.0, 360.0, k.col.fade(a));
            }
        }
        Face::Spin(n) => {
            arc(ui, mid, rad, thick, 0.0, 360.0, k.col.fade(0.18 * pres));
            let head = (k.ms % k.turn as u128) as f32 / k.turn as f32 * 360.0;
            // задач несколько — дуг столько же, покороче
            let span = [100.0, 74.0, 54.0][n.clamp(1, 3) - 1];
            for i in 0..n {
                arc(ui, mid, rad, thick, (head + 360.0 / n as f32 * i as f32) % 360.0, span, k.col.fade(pres));
            }
        }
        Face::Fill(v, timer) => {
            let c = if timer { k.timer } else { k.col };
            arc(ui, mid, rad, thick, 0.0, 360.0, c.fade(0.22 * pres));
            arc(ui, mid, rad, thick, 0.0, 360.0 * v, c.fade(pres));
            if k.sector {
                let inner = rad - thick * 1.4;
                // круг, срезанный по долю: середина, дальше точки по краю
                let n = (24.0 * v).ceil().max(1.0) as i32;
                let mut pts = vec![mid];
                pts.extend((0..=n).map(|i| {
                    let a = (360.0 * v * i as f32 / n as f32 - 90.0).to_radians();
                    (mid.0 + inner * a.cos(), mid.1 + inner * a.sin())
                }));
                if v > 0.0 {
                    crate::smooth::poly(ui, &pts, 0.0, c.fade(0.55 * pres));
                }
            }
        }
    }
}

/// модуль бара: рисует (или меряет) с левого края x, возвращает ширину
/// кольцо задач в боковом баре (столбец шириной w с x0): кольцо и под ним подпись, сколько влезет;
/// возвращает высоту
pub fn vmodule(ui: &mut Ui, st: &State, x0: i32, w: i32, y: i32, measure: bool) -> i32 {
    // то же появление и та же подпись, что у верхнего бара: меряем его модулем
    let hw = module(ui, st, 0, crate::app::BAR_H, true);
    if hw == 0 {
        return 0;
    }
    let (f, label) = face(st);
    let h = SIZE + if label.is_empty() { 0 } else { 16 };
    if measure {
        return h;
    }
    // колесо — модулем верхнего бара без подписи: холст сдвинут так, что оно встаёт по центру
    let (ox, oy) = (ui.cv.ox, ui.cv.oy);
    ui.cv.push_clip(R::new(x0 + (w - SIZE) / 2, y, SIZE, SIZE));
    ui.cv.ox += x0 + (w - SIZE) / 2;
    ui.cv.oy += y - ((crate::app::BAR_H - 1) / 2 - SIZE / 2);
    module(ui, st, 0, crate::app::BAR_H, false);
    ui.cv.ox = ox;
    ui.cv.oy = oy;
    ui.cv.pop_clip();
    if !label.is_empty() {
        let t = ui.t;
        let timer = matches!(f, Face::Fill(_, true));
        let hov = ui.hover(R::new(x0, y - 2, w, h + 4)) || st.popup_is("jobs");
        let c = if timer {
            t.warn
        } else if hov {
            t.text_hi
        } else {
            t.text
        };
        let mut s = String::new();
        for ch in label.chars() {
            s.push(ch);
            if ui.w(PX, &s) > w - 2 {
                s.pop();
                break;
            }
        }
        ui.text_center(PX, R::new(x0, y + SIZE + 2, w, 14), &s, c);
    }
    ui.zone(R::new(x0, y - 2, w, h + 4), Act::Popup("jobs"), Cur::Pointer);
    h
}

pub fn module(ui: &mut Ui, st: &State, x: i32, h: i32, measure: bool) -> i32 {
    let (f, label) = face(st);
    let on = f != Face::Idle;
    // появление и исчезновение — от мига, когда задачи пришли или ушли
    let (was, at) = st.jobs.shown.get();
    let at = if was != on {
        let now = Instant::now();
        // не доиграло — с того же места назад
        let k = (at.elapsed().as_millis() as f32 / POP_MS).min(1.0);
        let back = now - Duration::from_millis(((1.0 - k) * POP_MS) as u64);
        st.jobs.shown.set((on, back));
        back
    } else {
        at
    };
    let anim = st.animations();
    let k = if anim {
        (at.elapsed().as_millis() as f32 / (POP_MS * st.set.anim_speed.max(0.1))).min(1.0)
    } else {
        1.0
    };
    let pres = if on { k } else { 1.0 - k };
    let dim = st.set.jobs_idle == "dim";
    if !on && pres <= 0.0 && !dim && !st.popup_is("jobs") {
        return 0;
    }
    let lw = if label.is_empty() {
        0
    } else {
        4 + ui.w(PX, &label)
    };
    let w = SIZE + lw;
    if measure {
        return w;
    }
    if k < 1.0 || matches!(f, Face::Fin(..)) {
        ui.anim = true;
    }
    let t = ui.t;
    let r = R::new(x - 4, 0, w + 8, h - 1);
    let hov = ui.hover(r) || st.popup_is("jobs");
    let mut look = Look::new(ui, st);
    if hov && f == Face::Idle {
        look.col = t.text;
    }
    wheel(ui, R::new(x, (h - 1) / 2 - SIZE / 2, SIZE, SIZE), f, pres, dim, look);
    if !label.is_empty() {
        let timer = matches!(f, Face::Fill(_, true));
        ui.text_in(
            PX,
            R::new(x + SIZE + 4, 0, lw, h - 1),
            &label,
            if timer {
                t.warn
            } else if hov {
                t.text_hi
            } else {
                t.text
            },
        );
    }
    ui.zone(r, Act::Popup("jobs"), Cur::Pointer);
    w
}

// ── окно задачи ─────────────────────────────────────────────────────────────

/// браузеры: окно загрузки — последнее из них в фокусе
const BROWSERS: &[&str] = &[
    "firefox",
    "librewolf",
    "floorp",
    "zen",
    "waterfox",
    "chrom",
    "brave",
    "vivaldi",
    "helium",
    "opera",
    "edge",
    "yandex",
    "thorium",
];

pub fn window(st: &State, j: &Job) -> Option<u64> {
    let wins = &st.wm.wins;
    let best = |f: &dyn Fn(&crate::wm::Win) -> bool| {
        wins.iter()
            .filter(|w| f(w))
            .max_by(|a, b| a.ts.total_cmp(&b.ts))
            .map(|w| w.id)
    };
    if j.kind == Kind::Dl {
        return best(&|w| {
            let a = w.app_id.to_lowercase();
            BROWSERS.iter().any(|b| a.contains(b))
        });
    }
    j.chain
        .iter()
        .find_map(|p| best(&|w| w.pid == *p && *p > 1))
}

// ── список (всплывашка) ─────────────────────────────────────────────────────

/// строка и зазор под ней
const ROW: i32 = 60;
const GAP: i32 = 8;
const CAP: i32 = 28;

/// высота содержимого окошка (barpop.rs)
pub fn high(st: &State) -> i32 {
    let (live, done) = (active(st).len() as i32, st.jobs.done.len() as i32);
    if live + done == 0 {
        return 150;
    }
    (live + done) * (ROW + GAP) - GAP + if done > 0 { CAP } else { 0 }
}

/// список задач в окошке бара
pub fn draw(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let items = active(st);
    if items.is_empty() && st.jobs.done.is_empty() {
        let ring = R::new(b.x + b.w / 2 - 26, b.y + 14, 52, 52);
        let look = Look { col: t.text, ..Look::new(ui, st) };
        wheel(ui, ring, Face::Idle, 1.0, true, look);
        ui.text_center(PX, R::new(b.x, ring.bottom() + 14, b.w, 22), "сейчас ничего не идёт", t.text);
        ui.text_center(px(14), R::new(b.x, ring.bottom() + 38, b.w, 20), "таймер — из лаунчера: «5m чай»", t.text_dim);
        return;
    }
    let now = hikari_px::time::unix_now();
    ui.cv.push_clip(b);
    let mut y = b.y;
    for it in &items {
        let r = R::new(b.x, y, b.w, ROW);
        match it {
            Item::Job(j) => {
                let win = window(st, j);
                let f = j.progress.map_or(Face::Spin(1), |p| Face::Fill(p, false));
                let mut btns: Vec<(&str, Act)> = vec![];
                if win.is_some() {
                    btns.push(("window", Act::JobFocus(j.key.clone())));
                }
                if matches!(j.kind, Kind::Build | Kind::Fetch) {
                    btns.push(("stop", Act::JobStop(j.key.clone())));
                }
                let mut sub = vec![j.detail.clone(), crate::timer::fmt(now.saturating_sub(j.start) as u32)];
                if let Some(w) = win.and_then(|id| st.wm.win(id)) {
                    sub.push(if w.title.is_empty() { w.app_id.clone() } else { w.title.clone() });
                }
                sub.retain(|s| !s.is_empty());
                row(ui, st, r, f, &j.name, &sub.join(" · "), &btns, Act::JobRow(j.key.clone()));
            }
            Item::Timer(id, tm) => {
                let (v, s) = timer_face(tm, now);
                let name = match (tm.kind.as_str(), tm.label.is_empty()) {
                    ("stopwatch", true) => crate::i18n::tr("секундомер").to_string(),
                    ("alarm", true) => crate::i18n::tr("будильник").to_string(),
                    (_, true) => crate::i18n::tr("таймер").to_string(),
                    _ => tm.label.clone(),
                };
                let runs = tm.end > 0 || tm.start > 0;
                let state = crate::i18n::tr(if !runs { "пауза" } else if tm.stopwatch() { "идёт" } else { "осталось" });
                let btns = [(if runs { "pause" } else { "play" }, Act::TimerGo(*id)), ("close", Act::JobTimerDel(*id))];
                row(ui, st, r, Face::Fill(v.clamp(0.0, 1.0), true), &name, &format!("{s} · {state}"), &btns, Act::TimerGo(*id));
            }
        }
        y += ROW + GAP;
    }
    if !st.jobs.done.is_empty() {
        ui.text_in(px(14), R::new(b.x + 4, y, b.w - 8, 20), "закончилось", t.text_dim);
        y += CAP;
    }
    for d in &st.jobs.done {
        let key = d.job.key.clone();
        let mut btns: Vec<(&str, Act)> = vec![];
        if d.ok && d.job.file.as_ref().is_some_and(|f| f.exists()) {
            btns.push(("folder", Act::JobOpen(key.clone())));
        }
        btns.push(("close", Act::JobDismiss(key.clone())));
        let ago = d.at.elapsed().as_secs();
        let when = if ago < 60 { crate::i18n::tr("только что").to_string() } else { crate::tf!("{} мин назад", "{} min ago", ago / 60) };
        let what = crate::i18n::tr(if d.ok {
            "готово"
        } else if st.jobs.stopped.contains(&key) {
            "прервано"
        } else {
            "не вышло"
        });
        let sub = format!("{what} · {} · {when}", crate::timer::fmt(d.secs as u32));
        // законченное — значок стоит, не гаснет
        row(ui, st, R::new(b.x, y, b.w, ROW), Face::Fin(d.ok, 500), &d.job.name, &sub, &btns, Act::JobRow(format!("done:{key}")));
        y += ROW + GAP;
    }
    ui.cv.pop_clip();
}

/// строка списка: кольцо, название, подпись, кнопки справа; щелчок по строке — act
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, st: &State, r: R, f: Face, name: &str, sub: &str, btns: &[(&str, Act)], act: Act) {
    let t = ui.t;
    let tile = crate::ctlpanel::pal(ui).tile;
    crate::ctlpanel::blob(ui, r, 22, if ui.hover(r) { t.surface_hi.alpha(1.0) } else { tile });
    ui.zone(r, act, Cur::Pointer);
    let look = Look::new(ui, st);
    wheel(ui, R::new(r.x + 16, r.cy() - 13, 26, 26), f, 1.0, false, look);
    let bw = btns.len() as i32 * 38;
    let tx = r.x + 56;
    let w = r.right() - 10 - bw - 8 - tx;
    // названия команд и файлов — как есть
    ui.cv.text_in(ui.f, PX, R::new(tx, r.y + 9, w, 22), name, t.text);
    ui.cv.text_in(ui.f, px(14), R::new(tx, r.y + 32, w, 18), sub, t.text_dim);
    let mut bx = r.right() - 10 - bw;
    for (icon, a) in btns {
        crate::barpop::round(ui, R::new(bx + 2, r.cy() - 18, 36, 36), icon, 20, false, a.clone());
        bx += 38;
    }
}

// ── поиск: процессы ─────────────────────────────────────────────────────────

struct P {
    ppid: u32,
    tty: i64,
    /// старт, тиков с загрузки
    start: u64,
    argv: Vec<String>,
}

/// обёртки, за которыми — сама команда
const RUNNERS: &[&str] = &[
    "sudo", "doas", "run0", "pkexec", "env", "nice", "ionice", "time", "nohup", "node", "python",
    "python3", "chrt", "taskset",
];

/// задача ли эта команда: вид и короткое имя
pub fn classify(argv: &[String]) -> Option<(Kind, String)> {
    let base = |s: &str| s.rsplit('/').next().unwrap_or(s).to_string();
    let mut a: &[String] = argv;
    while let Some(first) = a.first() {
        if !RUNNERS.contains(&base(first).as_str()) {
            break;
        }
        a = &a[1..];
        // флаги обёртки (sudo -E) и присваивания env (FOO=1)
        while a
            .first()
            .is_some_and(|x| x.starts_with('-') || (x.contains('=') && !x.starts_with('/')))
        {
            a = &a[1..];
        }
    }
    let cmd = base(a.first()?);
    let rest = &a[1..];
    let sub = rest
        .iter()
        .find(|x| !x.starts_with('-'))
        .map(|s| s.as_str())
        .unwrap_or("");
    let first = rest.first().map(|s| s.as_str()).unwrap_or("");
    let named = |s: &str| {
        if s.is_empty() {
            cmd.clone()
        } else {
            format!("{cmd} {s}")
        }
    };
    Some(match cmd.as_str() {
        "pacman" => {
            let op = rest
                .iter()
                .find(|x| x.starts_with('-') && !x.starts_with("--"))?;
            let letters = &op[1..];
            let main = letters.chars().next()?;
            match main {
                // -Ss, -Si, -Sl, -Sg, -Sp, -Sc — справки и чистка, не установка
                'S' if letters.chars().any(|c| "silgpc".contains(c)) => return None,
                'S' | 'U' | 'R' => (Kind::Pkg, named(op)),
                _ => return None,
            }
        }
        "paru" | "yay" | "pikaur" | "aura" => {
            if first.starts_with("-Q")
                || first.starts_with("-Ss")
                || first.starts_with("-Si")
                || first.starts_with("-G")
                || first.starts_with("-P")
                || first.starts_with("-F")
                || first == "--help"
                || first == "-h"
            {
                return None;
            }
            (Kind::Pkg, named(first))
        }
        "flatpak"
            if matches!(
                sub,
                "install" | "update" | "upgrade" | "uninstall" | "remove"
            ) =>
        {
            (Kind::Pkg, named(sub))
        }
        "makepkg" => (Kind::Pkg, cmd),
        "cargo"
            if matches!(
                sub,
                "build"
                    | "b"
                    | "test"
                    | "t"
                    | "install"
                    | "check"
                    | "c"
                    | "clippy"
                    | "bench"
                    | "doc"
            ) =>
        {
            (Kind::Build, named(sub))
        }
        "make" | "ninja" | "gmake" => (Kind::Build, cmd),
        "cmake" if rest.iter().any(|x| x == "--build") => (Kind::Build, named("--build")),
        "meson" if matches!(sub, "compile" | "install") => (Kind::Build, named(sub)),
        "npm" | "pnpm" | "bun"
            if matches!(sub, "install" | "i" | "ci" | "add" | "build" | "update") =>
        {
            (Kind::Build, named(sub))
        }
        "yarn" if sub.is_empty() || matches!(sub, "install" | "add" | "build") => {
            (Kind::Build, named(sub))
        }
        "docker" | "podman" if matches!(sub, "build" | "pull") => (Kind::Build, named(sub)),
        "gradle" | "gradlew" | "mvn" | "go" | "zig" | "dotnet"
            if matches!(
                sub,
                "build" | "install" | "test" | "assemble" | "package" | ""
            ) =>
        {
            (Kind::Build, named(sub))
        }
        "curl" | "wget" | "wget2" | "aria2c" | "yt-dlp" | "rsync" | "scp" => {
            // что качают: имя файла из адреса (или сам адрес)
            let url = rest
                .iter()
                .rev()
                .find(|x| x.contains("://"))
                .or(rest.iter().rev().find(|x| !x.starts_with('-')));
            let what = url
                .map(|u| {
                    u.trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(u)
                        .chars()
                        .take(40)
                        .collect::<String>()
                })
                .unwrap_or_default();
            (Kind::Fetch, named(&what))
        }
        "git" if matches!(sub, "clone" | "fetch" | "pull" | "push") => (Kind::Fetch, named(sub)),
        _ => return None,
    })
}

/// pacman, paru, yay: прогресс — по журналу pacman
fn pacman_like(name: &str) -> bool {
    ["pacman", "paru", "yay", "pikaur", "aura"]
        .iter()
        .any(|p| name.starts_with(p))
}

/// обновление всей системы (-Syu, -Su; paru и yay без аргументов): сколько ставить — по pacman -Qu
fn sysupgrade(name: &str) -> bool {
    let mut it = name.split_whitespace();
    let cmd = it.next().unwrap_or("");
    match it.next() {
        None => cmd != "pacman",
        Some(op) => op.starts_with("-S") && op.contains('u'),
    }
}

/// что журнал pacman говорит о транзакции с такого-то времени
#[derive(Debug, Default, PartialEq)]
pub struct Pac {
    pub started: bool,
    /// пакетов сделано
    pub n: u32,
    pub hooks: bool,
    /// закончилась: удачно ли
    pub ended: Option<bool>,
}

pub fn pacman_state(log: &str, since: i64) -> Pac {
    let mut p = Pac::default();
    for line in log.lines() {
        let Some(ts) = parse_ts(line) else { continue };
        if ts < since {
            continue;
        }
        let Some(msg) = line.split_once("] [ALPM] ").map(|x| x.1) else {
            continue;
        };
        if msg.starts_with("transaction started") {
            p = Pac {
                started: true,
                ..Default::default()
            };
        } else if msg.starts_with("transaction completed") {
            p.ended = Some(true);
        } else if msg.starts_with("transaction failed")
            || msg.starts_with("transaction interrupted")
        {
            p.ended = Some(false);
        } else if p.started
            && [
                "installed ",
                "upgraded ",
                "removed ",
                "reinstalled ",
                "downgraded ",
            ]
            .iter()
            .any(|k| msg.starts_with(k))
        {
            p.n += 1;
        } else if p.started && msg.starts_with("running '") {
            p.hooks = true;
        }
    }
    p
}

/// «[2026-12-09T10:00:00+0300] …» → unix, с
fn parse_ts(line: &str) -> Option<i64> {
    let s = line.strip_prefix('[')?.get(..24)?;
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (
        num(0, 4)?,
        num(5, 7)?,
        num(8, 10)?,
        num(11, 13)?,
        num(14, 16)?,
        num(17, 19)?,
    );
    let sign = match s.as_bytes().get(19)? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let off = sign * (num(20, 22)? * 3600 + num(22, 24)? * 60);
    let days = crate::widgets::days_from_civil(y as i32, mo as u32, d as u32);
    Some(days * 86400 + h * 3600 + mi * 60 + se - off)
}

fn read_tail(p: &Path, max: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(p) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(max)));
    let mut buf = Vec::new();
    let _ = f.take(max).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

const PACMAN_LOG: &str = "/var/log/pacman.log";

#[derive(Default)]
struct Scan {
    hz: f64,
    /// загрузки: размер, когда смотрели, скорость, когда появилась
    dl: HashMap<PathBuf, (u64, Instant, f64, u64)>,
    /// pacman: сколько всего пакетов (по pid), посчитано, когда транзакция началась
    total: HashMap<u32, u32>,
}

impl Scan {
    fn procs(&mut self) -> Vec<Job> {
        let up = std::fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0);
        let now = hikari_px::time::unix_now();
        let mut all: HashMap<u32, P> = HashMap::new();
        let Ok(rd) = std::fs::read_dir("/proc") else {
            return vec![];
        };
        for e in rd.flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some(after) = stat.rsplit_once(") ").map(|x| x.1) else {
                continue;
            };
            let f: Vec<&str> = after.split(' ').collect();
            if f.len() < 20 {
                continue;
            }
            let argv: Vec<String> = std::fs::read(format!("/proc/{pid}/cmdline"))
                .map(|b| {
                    b.split(|c| *c == 0)
                        .filter(|s| !s.is_empty())
                        .map(|s| String::from_utf8_lossy(s).into_owned())
                        .collect()
                })
                .unwrap_or_default();
            all.insert(
                pid,
                P {
                    ppid: f[1].parse().unwrap_or(0),
                    tty: f[4].parse().unwrap_or(0),
                    start: f[19].parse().unwrap_or(0),
                    argv,
                },
            );
        }
        let me = std::process::id();
        let chain = |pid: u32| {
            let mut v = vec![pid];
            let mut p = pid;
            while let Some(x) = all.get(&p) {
                if x.ppid <= 1 || v.len() > 64 {
                    break;
                }
                v.push(x.ppid);
                p = x.ppid;
            }
            v
        };
        // предки, под которыми задача — не задача: сам шелл (его curl погоды) и редакторы
        let quiet = |c: &[u32]| {
            c.iter().any(|p| {
                *p == me
                    || all.get(p).and_then(|x| x.argv.first()).is_some_and(|a| {
                        let b = a.rsplit('/').next().unwrap_or(a);
                        b.contains("rust-analyzer")
                            || b == "code"
                            || b.starts_with("jetbrains")
                            || b == "zed"
                            || b == "makepkg-wrapper"
                    })
            })
        };
        let mut found: Vec<(u32, Kind, String, Vec<u32>, f64)> = vec![];
        for (pid, p) in &all {
            let Some((kind, name)) = classify(&p.argv) else {
                continue;
            };
            if kind != Kind::Pkg && p.tty == 0 {
                continue;
            }
            let age = up - p.start as f64 / self.hz;
            if age < MIN_AGE {
                continue;
            }
            let c = chain(*pid);
            if quiet(&c) {
                continue;
            }
            found.push((*pid, kind, name, c, age));
        }
        // только верхние: make под make, pacman под paru, pacman под sudo — одна задача
        let pids: HashSet<u32> = found.iter().map(|f| f.0).collect();
        let mut out = vec![];
        for (pid, kind, name, c, age) in &found {
            if c[1..].iter().any(|a| pids.contains(a)) {
                continue;
            }
            let start = now.saturating_sub(*age as u64);
            let mut j = Job {
                key: format!("p{pid}:{}", all.get(pid).map_or(0, |p| p.start)),
                kind: *kind,
                name: name.clone(),
                detail: String::new(),
                pid: *pid,
                chain: c.clone(),
                start,
                progress: None,
                file: None,
            };
            if *kind == Kind::Pkg && pacman_like(name) {
                self.pacman(&mut j);
            }
            out.push(j);
        }
        out.sort_by_key(|j| j.start);
        let live: HashSet<u32> = out.iter().map(|j| j.pid).collect();
        self.total.retain(|p, _| live.contains(p));
        out
    }

    /// pacman: скачивание (сколько уже) или установка n из всего
    fn pacman(&mut self, j: &mut Job) {
        let log = read_tail(Path::new(PACMAN_LOG), 512 * 1024);
        let p = pacman_state(&log, j.start as i64 - 2);
        if !p.started {
            let got: u64 = std::fs::read_dir("/var/cache/pacman/pkg")
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("download-"))
                .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
                .filter_map(|e| e.metadata().ok().map(|m| m.len()))
                .sum();
            j.detail = if got > 0 {
                crate::tf!(
                    "скачивание · {}",
                    "downloading · {}",
                    crate::sys::rate(got as f64)
                )
            } else {
                crate::i18n::tr("подготовка").to_string()
            };
            return;
        }
        let total = *self.total.entry(j.pid).or_insert_with(|| {
            if sysupgrade(&j.name) {
                // ещё не обновлённые + уже сделанные
                let left = std::process::Command::new("pacman")
                    .arg("-Qu")
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).lines().count() as u32)
                    .unwrap_or(0);
                left + p.n
            } else {
                0
            }
        });
        let total = total.max(p.n);
        if total > 0 {
            j.progress = Some(p.n as f32 / total as f32);
            j.detail = if p.hooks && p.n >= total {
                crate::i18n::tr("хуки").to_string()
            } else {
                crate::tf!("установка {} из {}", "installing {} of {}", p.n, total)
            };
        } else {
            j.detail = if p.hooks {
                crate::i18n::tr("хуки").to_string()
            } else {
                crate::tf!("установлено {}", "{} done", p.n)
            };
        }
    }

    /// недокачанные файлы в папке загрузок: имя, размер, скорость
    fn downloads(&mut self) -> Vec<Job> {
        let dir = hikari_px::paths::xdg_dir("DOWNLOAD")
            .unwrap_or_else(|| hikari_px::paths::home().join("Downloads"));
        let mut out = vec![];
        let mut seen = HashSet::new();
        let now = Instant::now();
        let unix = hikari_px::time::unix_now();
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = [".crdownload", ".part", ".download", ".!qB"]
                .iter()
                .find_map(|s| name.strip_suffix(s))
            else {
                continue;
            };
            let Ok(m) = e.metadata() else { continue };
            // брошенный хвост давней загрузки — не задача
            if m.modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d > Duration::from_secs(600))
            {
                continue;
            }
            let path = e.path();
            let size = m.len();
            let (speed, first) = match self.dl.get(&path) {
                Some(&(ps, pt, sp, first)) => {
                    let dt = now.duration_since(pt).as_secs_f64().max(0.2);
                    let cur = size.saturating_sub(ps) as f64 / dt;
                    (sp * 0.6 + cur * 0.4, first)
                }
                None => (0.0, unix),
            };
            self.dl.insert(path.clone(), (size, now, speed, first));
            seen.insert(path.clone());
            // Chromium до подтверждения: «Unconfirmed 123456.crdownload»
            let shown =
                if stem.starts_with("Unconfirmed ") || stem.starts_with(".com.google.Chrome") {
                    crate::i18n::tr("загрузка").to_string()
                } else {
                    stem.to_string()
                };
            let detail = if speed > 512.0 {
                format!(
                    "{} · {}/{}",
                    crate::sys::rate(size as f64),
                    crate::sys::rate(speed),
                    crate::i18n::select("с", "s")
                )
            } else {
                crate::sys::rate(size as f64)
            };
            out.push(Job {
                key: format!("d{}", path.display()),
                kind: Kind::Dl,
                name: shown,
                detail,
                pid: 0,
                chain: vec![],
                start: first,
                progress: None,
                file: Some(dir.join(stem)),
            });
        }
        self.dl.retain(|p, _| seen.contains(p));
        out
    }
}

/// нить поиска: раз в секунду, пока модуль стоит; шлёт список, когда он изменился
pub fn spawn(tx: calloop::channel::Sender<Msg>, want: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new()
        .name("jobs".into())
        .spawn(move || {
            // SAFETY: sysconf без побочных эффектов
            let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
            let mut sc = Scan {
                hz: if hz > 0 { hz as f64 } else { 100.0 },
                ..Default::default()
            };
            let mut last: Vec<Job> = vec![];
            loop {
                if !want.load(Ordering::Relaxed) {
                    if !last.is_empty() {
                        last.clear();
                        sc.dl.clear();
                        if tx.send(Msg::Jobs(vec![])).is_err() {
                            return;
                        }
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                let mut now = sc.procs();
                now.extend(sc.downloads());
                if now != last {
                    last = now.clone();
                    if tx.send(Msg::Jobs(now)).is_err() {
                        return;
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
}

// ── шелл ────────────────────────────────────────────────────────────────────

impl App {
    /// из тика: нити — искать ли; законченные — со временем из списка; крутится — кадр бару
    pub fn jobs_tick(&mut self) {
        let s = self.st.runtime_settings();
        let want = placed(s) && (s.jobs_pkg || s.jobs_build || s.jobs_dl || s.jobs_fetch);
        self.st.jobs.want.store(want, Ordering::Relaxed);
        let n = self.st.jobs.done.len();
        self.st.jobs.done.retain(|d| d.at.elapsed() < DONE_KEEP);
        if self.st.jobs.done.len() != n && self.st.popup_is("jobs") {
            self.dirty(&SKind::Popup);
        }
        if step_ms(&self.st).is_some() {
            self.dirty(&SKind::Bar);
            if self.st.popup_is("jobs") {
                self.dirty(&SKind::Popup);
            }
        }
    }

    /// нить прислала список: ушедшие — закончились
    pub fn on_jobs(&mut self, list: Vec<Job>) {
        let keys: HashSet<&str> = list.iter().map(|j| j.key.as_str()).collect();
        let gone: Vec<Job> = self
            .st
            .jobs
            .list
            .iter()
            .filter(|j| !keys.contains(j.key.as_str()))
            .cloned()
            .collect();
        // поиск выключили (модуль убрали) — не «закончилось»
        let quiet = list.is_empty() && !self.st.jobs.want.load(Ordering::Relaxed);
        self.st.jobs.list = list;
        if !quiet {
            for j in gone {
                self.job_finished(j);
            }
        }
        self.dirty(&SKind::Bar);
        if self.st.popup_is("jobs") {
            self.dirty(&SKind::Popup);
        }
    }

    fn job_finished(&mut self, j: Job) {
        if !kind_on(&self.st.set, j.kind) {
            return;
        }
        let stopped = self.st.jobs.stopped.remove(&j.key);
        let ok = !stopped
            && match j.kind {
                // загрузка: стал ли файл целым (отменённая просто исчезает)
                Kind::Dl => j.file.as_ref().is_some_and(|f| f.exists()),
                Kind::Pkg if pacman_like(&j.name) => {
                    pacman_state(
                        &read_tail(Path::new(PACMAN_LOG), 512 * 1024),
                        j.start as i64 - 2,
                    )
                    .ended
                        != Some(false)
                }
                _ => true,
            };
        if stopped {
            self.st.jobs.stopped.insert(j.key.clone());
        }
        let secs = hikari_px::time::unix_now().saturating_sub(j.start);
        let win = window(&self.st, &j);
        self.st.jobs.flash = Some((ok, Instant::now()));
        if self.st.set.jobs_notify {
            let summary = if ok {
                crate::tf!("{} — готово", "{} — done", j.name)
            } else if stopped {
                crate::tf!("{} — прервано", "{} — stopped", j.name)
            } else {
                crate::tf!("{} — не вышло", "{} — failed", j.name)
            };
            let body = match (&j.file, ok) {
                (Some(f), true) => hikari_px::paths::pretty(f),
                _ => crate::tf!("за {}", "took {}", crate::timer::fmt(secs as u32)),
            };
            let mut actions = vec![];
            if ok && j.file.is_some() {
                actions.push((
                    "default".to_string(),
                    crate::i18n::tr("открыть").to_string(),
                ));
                actions.push(("folder".to_string(), crate::i18n::tr("в папке").to_string()));
            } else if win.is_some() {
                actions.push(("default".to_string(), crate::i18n::tr("к окну").to_string()));
            }
            self.st.jobs.seq = self.st.jobs.seq.wrapping_add(1);
            let id = 9_700_000 + self.st.jobs.seq % 200_000;
            let live: Vec<u32> = self.st.notifs.history.iter().map(|n| n.id).collect();
            self.st.jobs.notes.retain(|k, _| live.contains(k));
            self.st
                .jobs
                .notes
                .insert(id, (j.file.clone().filter(|_| ok), win));
            let n = crate::dbus::Incoming {
                sender: None,
                id,
                app_key: "internal:jobs".into(),
                app: crate::i18n::tr("задачи").into(),
                icon: String::new(),
                summary,
                body,
                actions,
                urgency: 1,
                talk: false,
                image: None,
                timeout: -1,
            };
            self.on_notif(n);
        }
        self.st.jobs.done.insert(
            0,
            Done {
                job: j,
                ok,
                at: Instant::now(),
                secs,
            },
        );
        self.st.jobs.done.truncate(8);
    }

    /// таймер из лаунчера прозвенел (timer.rs): вспышка и в «закончилось»
    pub fn jobs_timer_rang(&mut self, t: &crate::timer::Timer) {
        self.st.jobs.flash = Some((true, Instant::now()));
        let name = if t.label.is_empty() {
            crate::i18n::tr(if t.kind == "alarm" {
                "будильник"
            } else {
                "таймер"
            })
            .to_string()
        } else {
            t.label.clone()
        };
        self.st.jobs.seq = self.st.jobs.seq.wrapping_add(1);
        let job = Job {
            key: format!("t{}", self.st.jobs.seq),
            kind: Kind::Build,
            name,
            detail: String::new(),
            pid: 0,
            chain: vec![],
            start: 0,
            progress: None,
            file: None,
        };
        self.st.jobs.done.insert(
            0,
            Done {
                job,
                ok: true,
                at: Instant::now(),
                secs: t.set as u64,
            },
        );
        self.st.jobs.done.truncate(8);
        self.dirty(&SKind::Bar);
    }

    /// кнопки своих уведомлений: шелла (скриншот) и задач. true — обработано
    pub fn own_note_action(&mut self, id: u32, key: &str) -> bool {
        if self.record_draft_action(id, key) || self.shot_note_action(id, key) {
            return true;
        }
        let Some((file, win)) = self.st.jobs.notes.get(&id).cloned() else {
            return false;
        };
        match (key, file, win) {
            ("folder", Some(f), _) => App::open_dir(f.display().to_string()),
            (_, Some(f), _) => App::spawn(&["xdg-open".into(), f.display().to_string()]),
            (_, None, Some(w)) => self.job_focus_win(w),
            _ => {}
        }
        true
    }

    /// фокус на окно задачи (только по щелчку человека): свёрнутое — вернуть
    fn job_focus_win(&mut self, id: u64) {
        let min = self.st.wm.win(id).is_some_and(|w| self.st.wm.is_min(w));
        if min {
            self.st.wm.restore(id);
        } else {
            self.st.wm.focus(id);
        }
    }

    /// щелчки списка задач; true — обработано
    pub fn job_click(&mut self, a: &Act) -> bool {
        let find = |st: &State, key: &str| st.jobs.list.iter().find(|j| j.key == key).cloned();
        match a {
            Act::JobRow(key) if key.starts_with("done:") => {
                let k = &key[5..];
                // скачанное — открыть; остальное — к окну, если оно ещё есть
                let Some(d) = self.st.jobs.done.iter().find(|d| d.job.key == k) else {
                    return true;
                };
                let (file, ok, job) = (d.job.file.clone(), d.ok, d.job.clone());
                match file {
                    Some(f) if ok && f.exists() => {
                        App::spawn(&["xdg-open".into(), f.display().to_string()]);
                        self.close_popup();
                    }
                    _ => {
                        if let Some(w) = window(&self.st, &job) {
                            self.job_focus_win(w);
                            self.close_popup();
                        }
                    }
                }
            }
            Act::JobRow(key) | Act::JobFocus(key) => {
                if let Some(w) = find(&self.st, key).and_then(|j| window(&self.st, &j)) {
                    self.job_focus_win(w);
                    self.close_popup();
                }
            }
            Act::JobStop(key) => {
                if let Some(j) = find(&self.st, key)
                    .filter(|j| j.pid > 1 && matches!(j.kind, Kind::Build | Kind::Fetch))
                {
                    // как Ctrl+C в терминале: сборка и curl сами доберут хвосты
                    // SAFETY: kill с pid своего пользователя; чужой просто откажет
                    unsafe {
                        libc::kill(j.pid as i32, libc::SIGINT);
                    }
                    self.st.jobs.stopped.insert(j.key);
                }
            }
            Act::JobOpen(key) => {
                if let Some(f) = self
                    .st
                    .jobs
                    .done
                    .iter()
                    .find(|d| d.job.key == *key)
                    .and_then(|d| d.job.file.clone())
                {
                    App::open_dir(f.display().to_string());
                    self.close_popup();
                }
            }
            Act::JobDismiss(key) => {
                self.st.jobs.done.retain(|d| d.job.key != *key);
                self.st.jobs.stopped.remove(key);
            }
            Act::JobsClear => {
                self.st.jobs.done.clear();
                self.st.jobs.stopped.clear();
            }
            Act::JobTimerDel(id) => self.timer_remove(*id),
            _ => return false,
        }
        self.dirty(&SKind::Popup);
        self.dirty(&SKind::Bar);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn what_counts_as_a_job() {
        assert_eq!(
            classify(&v("sudo pacman -Syu")),
            Some((Kind::Pkg, "pacman -Syu".into()))
        );
        assert_eq!(
            classify(&v("/usr/bin/pacman -S foo")),
            Some((Kind::Pkg, "pacman -S".into()))
        );
        assert_eq!(classify(&v("pacman -Ss foo")), None);
        assert_eq!(classify(&v("pacman -Qi foo")), None);
        assert_eq!(classify(&v("paru")), Some((Kind::Pkg, "paru".into())));
        assert_eq!(classify(&v("paru -Ss x")), None);
        assert_eq!(
            classify(&v("cargo build --release")),
            Some((Kind::Build, "cargo build".into()))
        );
        assert_eq!(classify(&v("cargo run")), None);
        assert_eq!(
            classify(&v("node /usr/bin/npm install")),
            Some((Kind::Build, "npm install".into()))
        );
        assert_eq!(classify(&v("npm run dev")), None);
        assert_eq!(
            classify(&v("curl -LO https://x.org/a/file.iso")),
            Some((Kind::Fetch, "curl file.iso".into()))
        );
        assert_eq!(
            classify(&v("git clone https://github.com/a/b")),
            Some((Kind::Fetch, "git clone".into()))
        );
        assert_eq!(classify(&v("git status")), None);
        assert_eq!(
            classify(&v("env FOO=1 make -j8")),
            Some((Kind::Build, "make".into()))
        );
    }

    #[test]
    fn pacman_log_progress() {
        let log = "[2026-12-09T10:00:00+0300] [PACMAN] Running 'pacman -Syu'\n\
                   [2026-12-09T10:00:05+0300] [ALPM] transaction started\n\
                   [2026-12-09T10:00:06+0300] [ALPM] upgraded a (1 -> 2)\n\
                   [2026-12-09T10:00:07+0300] [ALPM] installed b (1)\n\
                   [2026-12-09T10:00:08+0300] [ALPM] running '30-systemd-update.hook'...\n";
        let since = parse_ts("[2026-12-09T09:59:59+0300]").unwrap();
        let p = pacman_state(log, since);
        assert_eq!(
            p,
            Pac {
                started: true,
                n: 2,
                hooks: true,
                ended: None
            }
        );
        let done = format!("{log}[2026-12-09T10:00:09+0300] [ALPM] transaction completed\n");
        assert_eq!(pacman_state(&done, since).ended, Some(true));
        // старая транзакция — до начала задачи — не в счёт
        assert_eq!(pacman_state(log, since + 3600), Pac::default());
        assert_eq!(parse_ts("[1970-01-01T03:00:00+0300] x"), Some(0));
    }

    #[test]
    fn upgrade_or_not() {
        assert!(sysupgrade("pacman -Syu"));
        assert!(sysupgrade("paru"));
        assert!(!sysupgrade("pacman -S"));
        assert!(!sysupgrade("pacman"));
    }

    #[test]
    fn list_of_jobs_in_the_popup() {
        let job = |key: &str, kind, name: &str, detail: &str, progress| Job {
            key: key.into(), kind, name: name.into(), detail: detail.into(), pid: 1, chain: vec![], start: hikari_px::time::unix_now() - 73, progress, file: None,
        };
        for light in [false, true] {
            let mut st = State::new(Default::default(), Default::default());
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            st.ctl_room = 900;
            assert!(crate::barpop::tests::paint(&st, "jobs", &format!("jobs-empty-{light}")).iter().all(|z| !matches!(z.0, Act::JobRow(_))));
            st.jobs.list = vec![job("p1", Kind::Pkg, "pacman -Syu", "установка 12 из 40", Some(0.3)), job("p2", Kind::Build, "cargo build", "", None)];
            for (ok, key) in [(true, "a"), (false, "b")] {
                st.jobs.done.push(Done { job: job(key, Kind::Fetch, "git clone", "", None), ok, at: Instant::now(), secs: 42 });
            }
            let z = crate::barpop::tests::paint(&st, "jobs", &format!("jobs-{light}"));
            let has = |a: Act| z.iter().any(|x| x.0 == a);
            assert!(has(Act::JobStop("p2".into())) && !has(Act::JobStop("p1".into())), "пакетник посреди работы не прерывают");
            assert!(has(Act::JobRow("p1".into())) && has(Act::JobDismiss("a".into())) && has(Act::JobsClear));
        }
    }
}
