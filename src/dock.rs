// Док: закреплённые программы и открытые окна на краю экрана (снизу, сверху, слева, справа).
// Значки программ из темы, под ними — пиксельные огоньки окон; наведение — значки под курсором
// плавно крупнеют волной cos², ряд раздвигается (как в macOS), запуск — прыжки до окна. Скрытие: никогда (занимает
// место), всегда (выезжает у края), умно (виден на пустом столе, иначе — у края).
// ЛКМ — открыть или переключиться (ещё раз — свернуть, несколько окон — по кругу),
// СКМ — новое окно, колесо — окна по кругу, ПКМ — меню: окна, закрепить, закрыть все.

use crate::app::{App, SKind, State};
use crate::config::Settings;
use crate::font::PX;
use crate::gfx::{BoxStyle, Canvas, C, R};
use crate::theme::Theme;
use crate::icons::{self, App as DApp};
use crate::menu::{MAct, MItem, MenuState};
use crate::ui::{Act, Cur, Ui, Zone};
use crate::wm::Win;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::Instant;

/// место над панелью: подсказка и подъём значка
pub const SPARE: i32 = 34;
/// на сколько холст дока сдвинут вниз под всплытие (render.rs): на столько меньше высота рисования
pub const RISE: i32 = 8;
/// щель между соседями раскрывается и закрывается за столько мс
const GAP_MS: f32 = 170.0;

/// значок, который тащат курсором (как в macOS): за ним расходятся соседи
#[derive(Clone, Debug)]
pub struct Drag {
    pub id: String,
    pub icon: String,
    /// где поверхность дока на мониторе и курсор на ней: значок рисуется на своей поверхности во
    /// весь экран (DockDrag), а курсор держит док — менять док посреди протяжки нельзя, niri
    /// сдвинул бы отсчёт курсора
    pub org: (i32, i32),
    pub at: (f32, f32),
    /// размер значка сейчас: у дока — как под увеличением, вдали — обычный
    pub size: f32,
    /// размер, с которым значок нарисован на своей поверхности (сменился — перерисовать)
    pub drawn: f32,
    /// куда встанет, если отпустить; None — унесли от дока: отпустить — открепить
    pub target: Option<Slot>,
    /// щели в ряду: место, к чему идёт (0/1), откуда и когда пошла
    pub gaps: Vec<(Slot, f32, f32, Instant)>,
}

/// место в ряду: перед каким значком (None — в конце своей стороны) и сторона черты
/// (закреплённые?). По id, а не по номеру: окна открываются и закрываются посреди протяжки, номера
/// сдвигаются, а сосед остаётся тем же
pub type Slot = (Option<String>, bool);

/// номер места среди остальных значков (без перетаскиваемого); сосед пропал — конец стороны
fn slot_index(list: &[Item], skip: Option<usize>, slot: &Slot) -> usize {
    let rest = || (0..list.len()).filter(|&j| Some(j) != skip);
    let by_id = slot
        .0
        .as_ref()
        .and_then(|id| rest().position(|j| list[j].id == *id && list[j].pinned == slot.1));
    by_id.unwrap_or_else(|| {
        if slot.1 {
            rest().filter(|&j| list[j].pinned).count()
        } else {
            rest().count()
        }
    })
}

impl Drag {
    fn gap_now(g: &(Slot, f32, f32, Instant), speed: f32, anim: bool) -> f32 {
        if !anim {
            return g.1;
        }
        let k = g.3.elapsed().as_secs_f32() * 1000.0 / (GAP_MS * speed);
        g.2 + (g.1 - g.2) * smoother(k)
    }

    /// щель — сюда: прежняя закрывается с того места, где была, новая раскрывается
    fn aim(&mut self, to: Option<Slot>, speed: f32, anim: bool) {
        if self.target == to {
            return;
        }
        self.target = to.clone();
        let now = Instant::now();
        let mut found = false;
        for g in self.gaps.iter_mut() {
            let cur = Drag::gap_now(g, speed, anim);
            let goal = if to.as_ref() == Some(&g.0) {
                found = true;
                1.0
            } else {
                0.0
            };
            if g.1 != goal {
                *g = (g.0.clone(), goal, cur, now);
            }
        }
        if let (Some(k), false) = (to, found) {
            self.gaps.push((k, 1.0, 0.0, now));
        }
        // закрывшиеся — убрать
        self.gaps
            .retain(|g| g.1 > 0.0 || Drag::gap_now(g, speed, anim) > 0.001);
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: String,
    pub terminal: bool,
    pub pinned: bool,
    pub wins: Vec<Win>,
}

impl Item {
    pub fn focused(&self) -> bool {
        self.wins.iter().any(|w| w.focused)
    }
}

/// программа окна: .desktop с тем же id, StartupWMClass, последний кусок id
pub fn app_for<'a>(apps: &'a [DApp], app_id: &str) -> Option<&'a DApp> {
    let low = app_id.to_lowercase();
    let tail = low.rsplit('.').next().unwrap_or(&low).to_string();
    apps.iter()
        .find(|a| a.id.to_lowercase() == low)
        .or_else(|| {
            apps.iter()
                .find(|a| !a.wm_class.is_empty() && a.wm_class.to_lowercase() == low)
        })
        .or_else(|| {
            apps.iter()
                .find(|a| a.id.to_lowercase().rsplit('.').next() == Some(tail.as_str()))
        })
        .or_else(|| apps.iter().find(|a| a.name.to_lowercase() == low))
}

/// программа окна: по app_id, а если он ни с чем не сходится (Discord Phoenix: окно
/// com.discord.libdiscord, .desktop discord-phoenix) — по исполняемому файлу процесса окна и Exec
pub fn app_for_win<'a>(apps: &'a [DApp], w: &Win) -> Option<&'a DApp> {
    app_for(apps, &w.app_id).or_else(|| {
        if w.pid == 0 {
            return None;
        }
        let exe = std::fs::read_link(format!("/proc/{}/exe", w.pid)).ok()?;
        let base = exe.file_name()?.to_owned();
        apps.iter().find(|a| {
            let Some(first) = icons::exec_argv(&a.exec).into_iter().next() else {
                return false;
            };
            // процесс назван как сам .desktop (bin/discord-phoenix ↔ discord-phoenix.desktop)
            if base.to_string_lossy().eq_ignore_ascii_case(&a.id) {
                return true;
            }
            let p = std::path::Path::new(&first);
            if !p.is_absolute() {
                return p.file_name() == Some(base.as_os_str());
            }
            let Ok(c) = std::fs::canonicalize(p) else {
                return false;
            };
            if c == exe {
                return true;
            }
            // Exec — запускалка в папке программы, а окно у бинарника там же глубже
            // (…/discord-phoenix/DiscordDevelopment → …/discord-phoenix/bin/discord-phoenix);
            // общие папки программ (/usr/bin, ~/.local/bin) не в счёт
            c.parent().is_some_and(|dir| {
                !dir.ends_with("bin") && dir.components().count() > 3 && exe.starts_with(dir)
            })
        })
    })
}

fn key_of(apps: &[DApp], w: &Win) -> String {
    app_for_win(apps, w)
        .map(|a| a.id.clone())
        .unwrap_or_else(|| w.app_id.clone())
}

/// закреплённые (по порядку) + открытые, сгруппированные по программе
pub fn items(st: &State) -> Vec<Item> {
    let s = &st.set;
    let mut out: Vec<Item> = vec![];
    for id in &s.dock_pins {
        let a = st.apps.iter().find(|a| &a.id == id);
        // закреплённое, но не установленное — не показываем
        if a.is_none() && !st.wm.wins.iter().any(|w| key_of(&st.apps, w) == *id) {
            continue;
        }
        out.push(Item {
            id: id.clone(),
            name: a.map(|a| a.name.clone()).unwrap_or_else(|| id.clone()),
            icon: a.map(|a| a.icon.clone()).unwrap_or_else(|| id.clone()),
            exec: a.map(|a| a.exec.clone()).unwrap_or_default(),
            terminal: a.map(|a| a.terminal).unwrap_or(false),
            pinned: true,
            wins: vec![],
        });
    }
    let mut wins: Vec<Win> = st
        .wm
        .wins
        .iter()
        .filter(|w| !w.app_id.is_empty())
        .cloned()
        .collect();
    wins.sort_by_key(|w| w.id);
    for w in wins {
        let k = key_of(&st.apps, &w);
        if let Some(it) = out.iter_mut().find(|i| i.id == k) {
            it.wins.push(w);
            continue;
        }
        if !s.dock_running {
            continue;
        }
        let a = app_for_win(&st.apps, &w);
        out.push(Item {
            id: k,
            name: a
                .map(|a| a.name.clone())
                .unwrap_or_else(|| w.app_id.clone()),
            icon: a
                .map(|a| a.icon.clone())
                .unwrap_or_else(|| icons::icon_for(&st.apps, &w.app_id)),
            exec: a.map(|a| a.exec.clone()).unwrap_or_default(),
            terminal: a.map(|a| a.terminal).unwrap_or(false),
            pinned: false,
            wins: vec![w],
        });
    }
    out
}

pub fn vertical(st: &State) -> bool {
    matches!(st.set.dock_side.as_str(), "left" | "right")
}

/// размер значка с учётом ужатия: переполненный ряд (как в macOS) уменьшается целиком
pub fn icon_px(st: &State) -> i32 {
    ((st.set.dock_size as f32 * st.dock_fit).round() as i32).max(12)
}

/// место значка вдоль ряда: значок и промежуток (dockGap, ужимается вместе со значком)
fn cell(st: &State) -> i32 {
    icon_px(st) + (st.set.dock_gap as f32 * st.dock_fit).round() as i32
}

/// насколько ужать док, чтобы ряд без увеличения поместился в `avail` px вдоль края
fn fit_for(st: &State, list: &[Item], avail: i32) -> f32 {
    let full = st.set.dock_size + st.set.dock_gap;
    let n = slots(st, list.len()).max(1);
    let extra = base_len_with(st, list, 0);
    if n * full + extra <= avail {
        return 1.0;
    }
    ((avail - extra).max(1) as f32 / (n * full) as f32).clamp(0.3, 1.0)
}

/// толщина панели: значок и поля (dockPad) с обеих сторон
pub(crate) fn thick(st: &State) -> i32 {
    icon_px(st) + 2 * st.set.dock_pad
}

/// число мест: запуск, программы, корзина
fn slots(st: &State, n: usize) -> i32 {
    n as i32 + launcher(st) as i32 + st.set.dock_trash as i32
}

/// во сколько раз растёт значок под курсором: до dockMagnifySize px (1 — без увеличения)
fn mag_k(st: &State) -> f32 {
    if st.set.dock_anim == "magnify" {
        (st.set.dock_magnify_size as f32 / icon_px(st).max(1) as f32).max(1.0)
    } else {
        1.0
    }
}

/// длина ряда без увеличения: поля, места, разделители
fn base_len(st: &State, list: &[Item]) -> i32 {
    base_len_with(st, list, cell(st))
}

fn base_len_with(st: &State, list: &[Item], cell: i32) -> i32 {
    slots(st, list.len()) * cell
        + 16
        + if launcher(st) { 9 } else { 0 }
        + if st.set.dock_trash { 9 } else { 0 }
        + if pin_split(st, list).is_some() { 9 } else { 0 }
}

/// где черта между закреплёнными и просто открытыми (как в macOS): номер первой открытой, если
/// есть и те и другие и черта включена
fn pin_split(st: &State, list: &[Item]) -> Option<usize> {
    if !st.set.dock_sep {
        return None;
    }
    let i = list.iter().position(|it| !it.pinned)?;
    (i > 0).then_some(i)
}

/// насколько увеличенный ряд может стать длиннее (вдоль края) и значок — выше (поперёк):
/// волна cos² шириной в 2.6 места в каждую сторону даёт в сумме ≈ (k−1)·размер·2.6 + запас
fn grow_room(st: &State) -> (i32, i32) {
    // запас — под самое сильное увеличение (MAG_MAX), а не под текущее: иначе на каждый сдвиг
    // ползунка поверхность меняет размер и niri заново центрирует док — он скачет по сторонам
    let sz = icon_px(st) as f32;
    let k = if st.set.dock_anim == "magnify" {
        (crate::config::MAG_MAX as f32 / sz.max(1.0)).max(1.0)
    } else {
        1.0
    };
    let along = ((k - 1.0) * sz * 3.6).ceil() as i32;
    // поперёк: рост значка, прыжок при запуске (0.42 размера) и «чпок» ×1.2
    let across = ((k - 1.0) * sz).max(sz * 0.42).max(sz * 0.2).ceil() as i32;
    (along, across)
}

/// размер поверхности (длина вдоль края, толщина поперёк)
pub fn size(st: &State) -> (i32, i32) {
    let (along, across) = grow_room(st);
    // запас нужен и без увеличения: холст сдвинут на всплытие (RISE), и у дока сбоку, стоящего
    // впритык, срезало бы нижний край; остаток — под тень
    let len = base_len(st, &st.dock_items) + along.max(3 * RISE);
    let thick = self::thick(st) + SPARE + across;
    if vertical(st) {
        (thick + 140, len)
    } else {
        // ширина — и под подпись (до 278 px), даже когда значков мало и увеличение выключено
        (len.max(300), thick)
    }
}

/// панель без увеличения: по центру поверхности вдоль края, у края поперёк
pub fn panel(st: &State, w: i32, h: i32) -> R {
    let th = thick(st);
    let len = base_len(st, &st.dock_items);
    match st.set.dock_side.as_str() {
        "top" => R::new((w - len) / 2, 0, len, th),
        "left" => R::new(0, (h - len) / 2, th, len),
        "right" => R::new(w - th, (h - len) / 2, th, len),
        _ => R::new((w - len) / 2, h - th, len, th),
    }
}

/// увеличение под курсором (как в macOS): наведён ли курсор, когда это сменилось, сила
/// в тот момент (переход плавный в обе стороны) и где курсор вдоль ряда без увеличения
#[derive(Clone, Copy, Debug)]
pub struct Mag {
    pub on: bool,
    pub at: Instant,
    pub from: f32,
    pub m: f32,
}

impl Default for Mag {
    fn default() -> Mag {
        Mag {
            on: false,
            at: Instant::now(),
            from: 0.0,
            m: -1e4,
        }
    }
}

/// 6x⁵ − 15x⁴ + 10x³: мягкий старт и мягкая остановка, без рывка в середине
fn smoother(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

#[cfg(test)]
fn in_out_cubic(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

fn out_quad(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x) * (1.0 - x)
}

/// пружинка в конце (Easing.OutBack)
fn out_back(x: f32) -> f32 {
    let (c1, x) = (1.70158f32, x.clamp(0.0, 1.0));
    1.0 + (c1 + 1.0) * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

impl Mag {
    /// сила 0..1 сейчас: к цели (подъём 100 мс smootherstep, опадание 130 мс OutQuad — как в macOS)
    fn amount(&self, speed: f32) -> f32 {
        let to = if self.on { 1.0 } else { 0.0 };
        // въезд дольше выезда: курсор пришёл — значки поднимаются мягко, ушёл — быстро опадают
        // по кадрам macOS (быстрый проход, 60 fps): волна набирает силу ≈100 мс, пока курсор идёт
        // по доку, а ушёл вбок — опадает на месте ≈130 мс
        let (dur, ease): (f32, fn(f32) -> f32) = if self.on {
            (100.0, smoother)
        } else {
            (130.0, out_quad)
        };
        let k = self.at.elapsed().as_secs_f32() * 1000.0 / (dur * speed);
        self.from + (to - self.from) * ease(k)
    }
}

/// множитель значка на расстоянии d от курсора (вдоль ряда без увеличения): cos² до 2.6 мест
fn scale_at(d: f32, reach: f32, k: f32, amount: f32) -> f32 {
    if d >= reach {
        return 1.0;
    }
    let c = (d / reach * std::f32::consts::FRAC_PI_2).cos();
    1.0 + (k - 1.0) * amount * c * c
}

/// прыжок при запуске: вверх 300 мс OutQuad, вниз 300 мс InQuad, по кругу, на 0.42 размера
fn bounce(st: &State, id: &str) -> f32 {
    let Some(b) = st.dock_bounce.iter().find(|b| b.0 == id) else {
        return 0.0;
    };
    let ms = bounce_ms(st, b.1);
    if b.3.is_some_and(|end| ms >= end) {
        return 0.0;
    }
    let ph = ms % 600.0;
    let h = icon_px(st) as f32 * 0.42;
    if ph < 300.0 {
        h * out_quad(ph / 300.0)
    } else {
        let x = (ph - 300.0) / 300.0;
        h * (1.0 - x * x)
    }
}

/// сколько мс анимации прошло с начала прыжков (с учётом скорости анимаций)
fn bounce_ms(st: &State, t: Instant) -> f32 {
    t.elapsed().as_secs_f32() * 1000.0 / st.set.anim_speed.max(0.1)
}

/// «чпок» при щелчке: ×1.2 за 110 мс, обратно с пружинкой за 260
fn pop(st: &State, id: &str) -> f32 {
    let Some((pid, t)) = &st.dock_pop else {
        return 1.0;
    };
    if pid != id {
        return 1.0;
    }
    let ms = t.elapsed().as_secs_f32() * 1000.0 / st.set.anim_speed.max(0.1);
    if ms < 110.0 {
        1.0 + 0.2 * out_quad(ms / 110.0)
    } else if ms < 370.0 {
        1.2 - 0.2 * out_back((ms - 110.0) / 260.0)
    } else {
        1.0
    }
}

/// кнопка лаунчера: включена и есть своя команда (launcherCmd) или встроенный лаунчер
fn launcher(st: &State) -> bool {
    st.set.dock_launcher && (!st.set.launcher_cmd.trim().is_empty() || crate::features::LAUNCHER)
}

/// что стоит в ряду
#[derive(Clone, Copy, PartialEq)]
enum Tile {
    Launcher,
    App(usize),
    /// щель под перетаскиваемый значок: сторона черты и ширина 0..1
    Gap(bool, f32),
    Trash,
}

/// ряд без увеличения: где начинается каждое место (от начала ряда) и длина ряда с полями
fn row_layout(st: &State, seq: &[Tile], sides: &[Option<bool>]) -> (Vec<f32>, f32) {
    let c = cell(st) as f32;
    let mut at = Vec::with_capacity(seq.len());
    let mut pos = 8.0f32;
    for i in 0..seq.len() {
        if sep_at(st, seq, sides, i) {
            pos += 9.0;
        }
        at.push(pos);
        pos += c * tile_w(seq[i]);
    }
    (at, pos + 8.0)
}

/// доля места: щель — сколько раскрылась, остальное — целое место
fn tile_w(t: Tile) -> f32 {
    match t {
        Tile::Gap(_, f) => f,
        _ => 1.0,
    }
}

/// черта перед местом i: после лаунчера, перед корзиной, между закреплёнными и открытыми
fn sep_at(st: &State, seq: &[Tile], sides: &[Option<bool>], i: usize) -> bool {
    i > 0
        && (seq[i - 1] == Tile::Launcher
            || seq[i] == Tile::Trash
            || (st.set.dock_sep && sides[i] == Some(false) && sides[i - 1] == Some(true)))
}

/// ряд: лаунчер, значки (без перетаскиваемого — вместо него щели), корзина; и сторона черты
/// у каждого места
fn row_seq(
    st: &State,
    list: &[Item],
    skip: Option<usize>,
    gaps: &[(Slot, f32)],
) -> (Vec<Tile>, Vec<Option<bool>>) {
    // закрывшиеся щели не в счёт: иначе пустая щель «открытых» держала бы лишнюю черту
    let gaps: Vec<((usize, bool), f32)> = gaps
        .iter()
        .filter(|g| g.1 > 0.001)
        .map(|(s, f)| ((slot_index(list, skip, s), s.1), *f))
        .collect();
    let mut seq = vec![];
    let mut sides = vec![];
    if launcher(st) {
        seq.push(Tile::Launcher);
        sides.push(None);
    }
    let rest: Vec<usize> = (0..list.len()).filter(|&j| Some(j) != skip).collect();
    let put_gaps = |seq: &mut Vec<Tile>, sides: &mut Vec<Option<bool>>, r: usize, last: bool| {
        for side in [true, false] {
            for &((g, s), f) in &gaps {
                if s == side && (g == r || (last && g > r)) {
                    seq.push(Tile::Gap(s, f));
                    sides.push(Some(s));
                }
            }
        }
    };
    for (r, &j) in rest.iter().enumerate() {
        put_gaps(&mut seq, &mut sides, r, false);
        seq.push(Tile::App(j));
        sides.push(Some(list[j].pinned));
    }
    put_gaps(&mut seq, &mut sides, rest.len(), true);
    if st.set.dock_trash {
        seq.push(Tile::Trash);
        sides.push(None);
    }
    (seq, sides)
}


fn over_painted(zones: &[Zone], x: f64, y: f64) -> bool {
    zones.iter().any(|z| z.r.contains(x, y))
}

/// Узкий переход между двумя уже поднятыми соседями. Не выходит за меньший
/// из значков, за крайние плитки или внутрь обычных зон щелчка панели.
fn raised_seam(side: &str, panel: R, a: R, b: R) -> Option<R> {
    let vert = matches!(side, "left" | "right");
    let (begin, end, mut lo, mut hi) = if vert {
        (a.bottom(), b.y, a.x.max(b.x), a.right().min(b.right()))
    } else {
        (a.right(), b.x, a.y.max(b.y), a.bottom().min(b.bottom()))
    };
    match side {
        "left" => lo = lo.max(panel.right()),
        "right" => hi = hi.min(panel.x),
        "top" => lo = lo.max(panel.bottom()),
        _ => hi = hi.min(panel.y),
    }
    if end <= begin || hi <= lo {
        return None;
    }
    Some(if vert {
        R::new(lo, begin, hi - lo, end - begin)
    } else {
        R::new(begin, lo, end - begin, hi - lo)
    })
}

/// Рисует док; возвращает, захвачен ли курсор для перетаскивания.
pub fn draw(
    ui: &mut Ui,
    st: &State,
    w: i32,
    h: i32,
    owner: bool,
    painted: &[Zone],
) -> bool {
    let t = ui.t;
    let vert = vertical(st);
    let list = &st.dock_items;
    let base = panel(st, w, h);
    let c = cell(st);
    let sz = icon_px(st);
    let k = mag_k(st);
    let anim = st.animations();
    let speed = st.set.anim_speed.max(0.1);
    let (room_along, room_across) = grow_room(st);
    // Только для протяжки: сохраняем щель и размер значка вне видимой панели.
    let drag_hit = || {
        let (a, x) = (room_along / 2, room_across);
        match st.set.dock_side.as_str() {
            "top" => R::new(base.x - a, base.y, base.w + 2 * a, base.h + x),
            "left" => R::new(base.x, base.y - a, base.w + x, base.h + 2 * a),
            "right" => R::new(base.x - x, base.y - a, base.w + x, base.h + 2 * a),
            _ => R::new(base.x - a, base.y - x, base.w + 2 * a, base.h + x),
        }
    };
    // тащат значок: его место — щели, сам он — за курсором
    let drag = st.dock_drag.borrow().clone();
    let dj = drag
        .as_ref()
        .and_then(|d| list.iter().position(|it| it.id == d.id));
    let drag = drag.filter(|_| dj.is_some());
    let raw = ui
        .ptr
        .map(|(x, y)| (x as f32 - ui.cv.ox as f32, y as f32 - ui.cv.oy as f32));
    // вдоль ряда и от края, у которого док
    let along_of = |(x, y): (f32, f32)| if vert { y } else { x };
    let edge_of = |(x, y): (f32, f32)| match st.set.dock_side.as_str() {
        "top" => y - base.y as f32,
        "left" => x - base.x as f32,
        "right" => base.right() as f32 - x,
        _ => base.bottom() as f32 - y,
    };
    let center = if vert {
        base.y as f32 + base.h as f32 / 2.0
    } else {
        base.x as f32 + base.w as f32 / 2.0
    };
    if let (Some(d), Some(rp), true) = (drag.as_ref(), raw, owner) {
        // куда встанет: щель у ближайшего места, пока значок держат низко над доком; выше —
        // унесли (отпустить — открепить)
        let e = edge_of(rp);
        let near = e > -8.0
            && e < (thick(st) + room_across.max(sz)) as f32
            && (along_of(rp) - center).abs() < (base_len(st, list) + room_along) as f32 / 2.0 + 8.0;
        let to = if near {
            let j = dj.unwrap_or(0);
            let it = &list[j];
            // ряд без перетаскиваемого и без щели — один раз: где начинается каждый значок и где
            // кончаются закреплённые; щель на месте g начинается там, где сейчас g-й значок
            let (seq, sides) = row_seq(st, list, dj, &[]);
            let (at, len0) = row_layout(st, &seq, &sides);
            let apps: Vec<(usize, f32)> = seq
                .iter()
                .zip(&at)
                .filter_map(|(t, &a)| match t {
                    Tile::App(k) => Some((*k, a)),
                    _ => None,
                })
                .collect();
            let lead = if launcher(st) { c as f32 + 9.0 } else { 0.0 } + 8.0;
            let start_of = |r: usize| -> f32 {
                match apps.get(r) {
                    Some(&(_, a)) => a,
                    None => apps
                        .last()
                        .map(|&(_, a)| a + c as f32)
                        .unwrap_or(lead),
                }
            };
            let npin = apps.iter().filter(|&&(k, _)| list[k].pinned).count();
            // конец закреплённых — до черты
            let pin_end = if npin > 0 {
                apps[npin - 1].1 + c as f32
            } else {
                lead
            };
            let start0 = center - (len0 + c as f32) / 2.0;
            let m = along_of(rp);
            let mut best: Option<(Slot, f32)> = None;
            let mut try_slot = |slot: Slot, p: f32| {
                let d = (start0 + p + c as f32 / 2.0 - m).abs();
                if best.as_ref().map_or(true, |b| d < b.1) {
                    best = Some((slot, d));
                }
            };
            for g in 0..=npin {
                let p = if g < npin { start_of(g) } else { pin_end };
                let before = (g < npin).then(|| list[apps[g].0].id.clone());
                try_slot((before, true), p);
            }
            // к открытым — на своё место по порядку окон (там порядок задаёт не док)
            if st.set.dock_running && !it.wins.is_empty() {
                let me = it.wins.iter().map(|w| w.id).min().unwrap_or(0);
                let first = |k: usize| list[k].wins.iter().map(|w| w.id).min().unwrap_or(0);
                let g = npin
                    + apps[npin..]
                        .iter()
                        .filter(|&&(k, _)| first(k) < me)
                        .count();
                let before = apps.get(g).map(|&(k, _)| list[k].id.clone());
                let p = if g == npin { pin_end + 9.0 } else { start_of(g) };
                try_slot((before, false), p);
            }
            best.map(|b| b.0)
        } else {
            None
        };
        let mut cell_ = st.dock_drag.borrow_mut();
        if let Some(dd) = cell_.as_mut() {
            dd.aim(to, speed, anim);
        }
        let _ = d;
        drop(cell_);
    }
    let drag = st.dock_drag.borrow().clone().filter(|_| dj.is_some());
    let gaps: Vec<(Slot, f32)> = drag
        .as_ref()
        .map(|d| {
            d.gaps
                .iter()
                .map(|g| (g.0.clone(), Drag::gap_now(g, speed, anim)))
                .collect()
        })
        .unwrap_or_default();
    if drag
        .as_ref()
        .is_some_and(|d| d.gaps.iter().any(|g| (Drag::gap_now(g, speed, anim) - g.1).abs() > 0.001))
    {
        ui.anim = true;
    }
    // ряд: места и разделители; начало ряда без увеличения — по центру панели (пока тащат,
    // ряд короче или длиннее на щель)
    let (seq, sides) = row_seq(st, list, dj, &gaps);
    // курсор — от начала ряда в покое (base): во время протяжки длина ряда гуляет на ширину щели и
    // черту, и волна увеличения качалась бы под неподвижным курсором
    let b0 = if vert { base.y as f32 } else { base.x as f32 };
    // курсор: вдоль ряда, отсчёт от начала ряда без увеличения (а не живого — иначе растущие
    // значки двигали бы точку отсчёта и раскачивали сами себя)
    // Смотрим по областям последнего кадра в координатах поверхности: моментальный размер
    // ещё не отрисован, а запас под увеличение/подписи вообще не должен ловить курсор.
    let ptr = ui.ptr.and_then(|(x, y)| {
        let local = (x - f64::from(ui.cv.ox), y - f64::from(ui.cv.oy));
        let hit = if drag.is_some() {
            drag_hit().contains(local.0, local.1)
        } else {
            over_painted(painted, x, y)
        };
        (owner && hit).then_some(local)
    });
    let hovering = ptr.is_some() && st.menu.is_none() && k > 1.0;
    let mut mag = st.dock_mag.get();
    if owner && hovering != mag.on {
        mag.from = mag.amount(speed);
        mag.on = hovering;
        mag.at = Instant::now();
    }
    if let Some((x, y)) = ptr.filter(|_| owner) {
        mag.m = if vert { y as f32 - b0 } else { x as f32 - b0 };
    }
    if owner {
        st.dock_mag.set(mag);
    }
    let amount = if anim {
        mag.amount(speed)
    } else if mag.on {
        1.0
    } else {
        0.0
    };
    if (amount - if mag.on { 1.0 } else { 0.0 }).abs() > 0.001 {
        ui.anim = true;
    }
    let sep_before = |i: usize| -> bool { sep_at(st, &seq, &sides, i) };
    let reach = 2.6 * c as f32;
    let mut scales = Vec::with_capacity(seq.len());
    let mut pos = 8.0f32;
    let mut live = 16.0f32;
    for i in 0..seq.len() {
        if sep_before(i) {
            pos += 9.0;
        }
        let f = tile_w(seq[i]);
        let cx = pos + c as f32 * f / 2.0;
        let s = if k > 1.0 {
            scale_at((mag.m - cx).abs(), reach, k, amount)
        } else {
            1.0
        };
        scales.push(s);
        live += (c as f32 + sz as f32 * (s - 1.0)) * f + if sep_before(i) { 9.0 } else { 0.0 };
        pos += c as f32 * f;
    }
    // живая панель: по центру той же оси, толщина та же; увеличенные значки выходят за неё
    // начало ряда в дробных px: значки считаются от него, а не от округлённой панели — иначе
    // они дрожат на полпикселя, пока панель растёт
    let row0 = if vert {
        base.y as f32 + (base.h as f32 - live) / 2.0
    } else {
        base.x as f32 + (base.w as f32 - live) / 2.0
    };
    let live = live.round() as i32;
    let p = if vert {
        R::new(base.x, base.y + (base.h - live) / 2, base.w, live)
    } else {
        R::new(base.x + (base.w - live) / 2, base.y, live, base.h)
    };
    panel_bg(
        &mut ui.cv,
        &ui.t,
        &st.set,
        p,
        &st.set.dock_shape,
        st.set.dock_radius,
        None,
    );
    ui.zone(p, Act::Block, Cur::Default);
    // подъём от края
    let side = st.set.dock_side.as_str();
    let sep = |ui: &mut Ui, at: f32| {
        let at = at.round() as i32;
        if vert {
            ui.cv
                .fill(R::new(p.x + 8, p.y + at + 4, p.w - 16, 1), t.border);
        } else {
            ui.cv
                .fill(R::new(p.x + at + 4, p.y + 8, 1, p.h - 16), t.border);
        }
    };
    let mut tip: Option<(usize, R, String)> = None;
    let mut x = 8.0f32;
    let mut previous_icon = None;
    // кто под курсором: по живым местам
    for (i, tile) in seq.iter().enumerate() {
        if sep_before(i) {
            sep(ui, x);
            x += 9.0;
        }
        let s = scales[i];
        let span = (c as f32 + sz as f32 * (s - 1.0)) * tile_w(*tile);
        let (a0, a1) = (x.round() as i32, (x + span).round() as i32);
        // место (для щелчка и подсветки) — живое, на всю толщину панели
        let r = if vert {
            R::new(p.x, p.y + a0, p.w, a1 - a0)
        } else {
            R::new(p.x + a0, p.y, a1 - a0, p.h)
        };
        let mid = x + span / 2.0;
        x += span;
        let action = match tile {
            Tile::Launcher => Act::DockLauncher,
            Tile::Trash => Act::DockTrash,
            Tile::App(j) => Act::DockItem(*j),
            // щель: пустое место, куда встанет перетаскиваемый значок
            Tile::Gap(..) => continue,
        };
        let id = match tile {
            Tile::App(j) => list[*j].id.as_str(),
            Tile::Gap(..) => "",
            Tile::Launcher => "\0launcher",
            Tile::Trash => "\0trash",
        };
        // просит внимания: огонёк своего цвета и (по настройке) мягкие прыжки
        let urgent = matches!(tile, Tile::App(j) if list[*j].wins.iter().any(|w| w.urgent));
        let hop = urgent_hop(st, id, urgent, owner);
        if urgent && st.set.dock_urgent_bounce && anim {
            ui.anim = true;
        }
        let up = if anim { bounce(st, id).max(hop) } else { 0.0 };
        let ps = if anim { pop(st, id) } else { 1.0 };
        let isz_f = sz as f32 * s * ps;
        let isz = isz_f.round() as i32;
        // значок у края: низ на месте (14 px от края панели), растёт и прыгает от края
        // низ значка — на поле панели от её края (+2: место под огоньки окон)
        let base_off = st.set.dock_pad as f32 + 2.0 + up;
        let mid = row0 + mid;
        let a = (mid - isz_f / 2.0).round() as i32;
        let ic = match side {
            "top" => R::new(a, p.y + (base_off + 0.0).round() as i32 - 4, isz, isz),
            "left" => R::new(p.x + base_off.round() as i32 - 4, a, isz, isz),
            "right" => R::new(p.right() - base_off.round() as i32 + 4 - isz, a, isz, isz),
            _ => R::new(a, p.bottom() - base_off.round() as i32 - isz, isz, isz),
        };
        // При медленном проходе Wayland не должен отправлять leave в щели
        // между выросшими плитками. Переход не является кнопкой приложения.
        if mag.on && drag.is_none() {
            if let Some(seam) = previous_icon.and_then(|prev| raised_seam(side, p, prev, ic)) {
                ui.zone(seam, Act::Block, Cur::Default);
            }
        }
        previous_icon = Some(ic);
        // то же место в дробных px (для плавной отрисовки значка: без ступеней по целому пикселю)
        let af = mid - isz_f / 2.0;
        let icf: (f32, f32) = match side {
            "top" => (af, p.y as f32 + base_off - 4.0),
            "left" => (p.x as f32 + base_off - 4.0, af),
            "right" => (p.right() as f32 - base_off + 4.0 - isz_f, af),
            _ => (af, p.bottom() as f32 - base_off - isz_f),
        };
        // Над панелью реагирует только сам поднятый значок. Общая рамка места и значка
        // захватывала бы пустоты по бокам (или всю щель под подпрыгнувшим значком).
        if r.inter(&ic) != ic {
            ui.zone(ic, action.clone(), Cur::Pointer);
        }
        ui.zone(r, action, Cur::Pointer);
        let hov = ptr.is_some_and(|(x, y)| r.contains(x, y) || ic.contains(x, y))
            && st.menu.is_none();
        match tile {
            Tile::Gap(..) => {}
            Tile::Launcher => {
                let q = (isz / 2 - 3).max(4);
                for n in 0..4 {
                    let col = if n == 0 || hov { t.red } else { t.dim };
                    ui.cv.pxbox(
                        R::new(
                            ic.x + 2 + (n % 2) * (q + 4),
                            ic.y + 2 + (n / 2) * (q + 4),
                            q,
                            q,
                        ),
                        &BoxStyle::new(col, crate::theme::CLEAR).bevel(true),
                    );
                }
                if hov {
                    tip = Some((i, ic, crate::i18n::tr("программы").to_string()));
                }
            }
            Tile::Trash => {
                let full = st.trash_full;
                let kk = (isz / 7).max(2);
                let ti = R::new(
                    ic.x + (isz - 7 * kk) / 2,
                    ic.y + (isz - 7 * kk) / 2,
                    7 * kk,
                    7 * kk,
                );
                ui.cv.icon(
                    "trash",
                    ti.x,
                    ti.y,
                    kk,
                    if hov {
                        t.ember
                    } else if full {
                        t.red
                    } else {
                        t.text_dim
                    },
                );
                if full {
                    ui.cv
                        .fill(R::new(ti.right() - kk, ti.y - kk, kk * 2, kk * 2), t.ember);
                }
                if hov {
                    tip = Some((i, ic, crate::i18n::tr("корзина").to_string()));
                }
            }
            Tile::App(j) => {
                let it = &list[*j];
                let focused = it.focused();
                // подсветка места — размера места без увеличения, у края
                let hl = {
                    let half = c / 2 - 3;
                    let m = mid.round() as i32;
                    if vert {
                        R::new(p.x + 3, m - half, p.w - 6, half * 2)
                    } else {
                        R::new(m - half, p.y + 3, half * 2, p.h - 6)
                    }
                };
                if focused {
                    ui.cv.pxbox(
                        hl,
                        &BoxStyle::new(t.selection.alpha(0.55), crate::theme::CLEAR),
                    );
                } else if hov && k <= 1.0 {
                    ui.cv.pxbox(
                        hl,
                        &BoxStyle::new(t.surface_hi.alpha(0.7), crate::theme::CLEAR),
                    );
                }
                let dim = !it.wins.is_empty() && it.wins.iter().all(|w| st.wm.is_min(w));
                // один крупный исходник на все промежуточные размеры: плавно и без кэша на каждый px
                let src = ((sz as f32 * k.max(1.2)).ceil() as i32).max(sz);
                // крупный исходник — заранее, ещё в покое: иначе его загрузка (десятки мс, со стилем
                // значков — больше) приходится на первый кадр наведения и съедает половину подъёма
                if isz == sz && k > 1.0 {
                    let _ = ui.ic.app(&it.icon, src);
                }
                if let Some(img) = ui.ic.app(&it.icon, if isz == sz { sz } else { src }) {
                    let alpha = if dim { 0.5 } else { 1.0 };
                    let still = (isz_f - sz as f32).abs() < 0.01 && up == 0.0;
                    if still && img.w == isz {
                        ui.cv.image(&img, ic.x, ic.y, alpha);
                    } else {
                        ui.cv
                            .image_smooth_at(&img, icf.0, icf.1, isz_f, isz_f, alpha);
                    }
                }
                // огоньки окон: до трёх квадратиков, фокусное — широкой чертой
                let n = if st.set.dock_dots {
                    it.wins.len().min(3) as i32
                } else {
                    0
                };
                let k = focus_k(st, &it.id, focused, owner);
                if (k - if focused { 1.0 } else { 0.0 }).abs() > 0.001 {
                    ui.anim = true;
                }
                if n > 0 {
                    dots(
                        &mut ui.cv,
                        &ui.t,
                        &st.set.dock_dot_style,
                        &st.set.dock_side,
                        st.set.dock_pad,
                        p,
                        mid.round() as i32,
                        n,
                        k,
                        urgent,
                        dim,
                        vert,
                    );
                }
                if hov && st.set.dock_labels {
                    let label = if it.wins.len() == 1 && !it.wins[0].title.is_empty() {
                        it.wins[0].title.clone()
                    } else {
                        it.name.clone()
                    };
                    tip = Some((i, ic, label));
                }
            }
        }
    }
    // тащат — подписей нет
    if drag.is_some() {
        tip = None;
    }
    // подпись — над увеличенным значком (сбоку у вертикального дока). Как в macOS: появляется
    // сразу, а курсор ушёл — тает ≈100 мс на прежнем месте
    let shown: Option<(R, String, f32)> = {
        let mut last = st.dock_tip.borrow_mut();
        match tip {
            Some((_, r, s)) => {
                if owner {
                    *last = Some((r, s.clone(), None));
                }
                Some((r, s, 1.0))
            }
            None => {
                if owner {
                    if let Some(l) = last.as_mut() {
                        l.2.get_or_insert_with(Instant::now);
                    }
                }
                let fade = last.as_ref().and_then(|(r, s, gone)| {
                    let ms = (*gone)?.elapsed().as_secs_f32() * 1000.0 / speed;
                    (anim && ms < 100.0).then(|| (*r, s.clone(), 1.0 - ms / 100.0))
                });
                if fade.is_none() && owner {
                    *last = None;
                }
                fade
            }
        }
    };
    if let Some((r, s, a)) = shown {
        if a < 1.0 {
            ui.anim = true;
        }
        // не шире поверхности: длинный заголовок окна у узкого дока (без увеличения) иначе давал
        // clamp(0, w − tw) с отрицательной границей — паника и падение шелла при наведении
        let tw = (ui.w(PX, &s).min(260) + 18).min(w);
        let tr = match side {
            "top" => R::new(
                (r.x + r.w / 2 - tw / 2).clamp(0, (w - tw).max(0)),
                r.bottom() + 6,
                tw,
                22,
            ),
            "left" => R::new(r.right() + 8, r.y + (r.h - 22) / 2, tw, 22),
            "right" => R::new(r.x - tw - 8, r.y + (r.h - 22) / 2, tw, 22),
            _ => R::new(
                (r.x + r.w / 2 - tw / 2).clamp(0, (w - tw).max(0)),
                (r.y - 28).max(0),
                tw,
                22,
            ),
        };
        let o = ui.cv.opacity;
        ui.cv.opacity = o * a;
        label(ui, st, tr, &s, a);
        ui.cv.opacity = o;
    }
    // перетаскиваемый значок у дока — как под увеличением; унесли — держит последний размер
    // (рисует его draw_drag на своей поверхности)
    if owner && ptr.is_some() {
        if let Some(dd) = st.dock_drag.borrow_mut().as_mut() {
            dd.size = sz as f32 * (1.0 + (k - 1.0) * amount);
        }
    }
    if anim && (!st.dock_bounce.is_empty() || st.dock_pop.is_some()) {
        ui.anim = true;
    }
    drag.is_some()
}

/// значок, который тащат: поверхность во весь экран, курсор — у нижнего края значка (как в macOS)
pub fn draw_drag(ui: &mut Ui, st: &State, _w: i32, _h: i32) {
    let Some(d) = st.dock_drag.borrow().clone() else {
        return;
    };
    let n = drag_box(st) as f32;
    let isz = d.size.clamp(8.0, n);
    // в поверхности со значок: низ значка и курсор — там же, где у самого крупного
    let (x0, y0) = ((n - isz) / 2.0, (n - isz) * 0.85);
    let src = ((icon_px(st) as f32 * mag_k(st).max(1.2)).ceil() as i32).max(icon_px(st));
    if let Some(img) = ui.ic.app(&d.icon, src) {
        ui.cv.image_smooth_at(&img, x0, y0, isz, isz, 1.0);
    }
    if let Some(dd) = st.dock_drag.borrow_mut().as_mut() {
        dd.drawn = d.size;
    }
}

/// сторона поверхности перетаскиваемого значка: значок под самым сильным увеличением
fn drag_box(st: &State) -> i32 {
    (icon_px(st) as f32 * mag_k(st)).ceil() as i32 + 2
}

/// фон панели по настройкам: стекло темы / сплошной / без фона, прозрачность, размытие под ней,
/// углы (пиксельная фаска, ступени или гладкое скругление), рамка и тень
pub(crate) fn panel_bg(
    cv: &mut Canvas,
    t: &Theme,
    s: &Settings,
    p: R,
    shape: &str,
    radius: i32,
    guide: Option<C>,
) {
    let fill = match s.dock_bg.as_str() {
        "none" => crate::theme::CLEAR,
        "solid" => t.panel.fade(if s.opaque { 1.0 } else { s.dock_opacity }),
        _ => t
            .glass_bg()
            .fade(if s.opaque { 1.0 } else { s.dock_opacity }),
    };
    let line = guide.unwrap_or(if s.dock_border {
        t.border
    } else {
        crate::theme::CLEAR
    });
    let rad = radius.min(p.h.min(p.w) / 2).max(0);
    // Размытие за прямоугольными полями круглого дока просвечивало обоями поверх окон.
    let blur = s.dock_blur && s.blur_on() && fill.a() > 0 && fill.a() < 255;
    let before = cv.blur.len();
    match shape {
        "round" => {
            if blur {
                cv.blur_rounded(p, rad);
            }
            if s.dock_shadow {
                // мягкая тень: несколько всё более широких полупрозрачных слоёв ниже панели
                for k in 1..=4 {
                    let sh = R::new(p.x - k + 2, p.y + k + 1, p.w + 2 * k - 4, p.h);
                    cv.smooth_rect(
                        sh,
                        (rad + k) as f32,
                        crate::gfx::C(0x000000).alpha(0.05),
                        crate::theme::CLEAR,
                        0.0,
                    );
                }
            }
            cv.smooth_rect(
                p,
                rad as f32,
                fill,
                line,
                if line.a() > 0 { 1.0 } else { 0.0 },
            );
        }
        "steps" => {
            let cell = 2;
            let b = crate::gfx::RoundBox {
                cell,
                rad: (rad / cell).clamp(1, 8),
                corners: [true; 4],
                fill,
                outline: line,
                shadow: if s.dock_shadow { 4 } else { 0 },
            };
            if blur && b.shadow == 0 {
                cv.blur_rounded(p, crate::gfx::auto_radius(p, 0));
            }
            cv.round_box(p, &b);
        }
        _ => {
            let mut b = BoxStyle::new(fill, line);
            if blur && !s.dock_shadow {
                cv.blur_rounded(p, crate::gfx::auto_radius(p, 0));
            }
            if s.dock_shadow {
                b = b.shadow(4);
            }
            cv.pxbox(p, &b);
        }
    }
    // pxbox и round_box автоматически добавляют регион под полупрозрачной панелью с тенью.
    if !blur {
        cv.blur.truncate(before);
    }
}

/// сила фокуса программы 0..1 сейчас: смена фокуса — огонёк перетекает за 200 мс
fn focus_k(st: &State, id: &str, focused: bool, owner: bool) -> f32 {
    let to = if focused { 1.0 } else { 0.0 };
    if !st.animations() {
        return to;
    }
    let mut m = st.dock_focus.borrow_mut();
    let now = Instant::now();
    let cur = |e: &(f32, bool, Instant)| {
        let k = e.2.elapsed().as_secs_f32() * 1000.0 / (200.0 * st.set.anim_speed.max(0.1));
        let target = if e.1 { 1.0 } else { 0.0 };
        e.0 + (target - e.0) * smoother(k)
    };
    match m.get(id).copied() {
        // впервые видим — сразу в нужном состоянии (без мигания при запуске шелла)
        None => {
            if owner {
                m.insert(id.to_string(), (to, focused, now));
            }
            to
        }
        Some(e) if e.1 != focused => {
            let from = cur(&e);
            if owner {
                m.insert(id.to_string(), (from, focused, now));
            }
            from
        }
        Some(e) => cur(&e),
    }
}

/// мягкие прыжки, пока программа просит внимания: два подскока (0.2 и 0.1 размера) и пауза,
/// круг 1.4 с — заметно, но не скачет как при запуске
fn urgent_hop(st: &State, id: &str, urgent: bool, owner: bool) -> f32 {
    let mut m = st.dock_urgent.borrow_mut();
    if !urgent {
        if owner {
            m.remove(id);
        }
        return 0.0;
    }
    let t = match m.get(id) {
        Some(t) => *t,
        None => {
            let n = Instant::now();
            if owner {
                m.insert(id.to_string(), n);
            }
            n
        }
    };
    if !st.set.dock_urgent_bounce || !st.animations() {
        return 0.0;
    }
    let ms = (t.elapsed().as_secs_f32() * 1000.0 / st.set.anim_speed.max(0.1)) % 1400.0;
    let sz = icon_px(st) as f32;
    let arc = |x: f32| (x.clamp(0.0, 1.0) * std::f32::consts::PI).sin();
    if ms < 320.0 {
        sz * 0.2 * arc(ms / 320.0)
    } else if ms < 560.0 {
        sz * 0.1 * arc((ms - 320.0) / 240.0)
    } else {
        0.0
    }
}

/// огоньки окон программы: квадратики по окну (фокус — черта), одна точка или черта. k — сила
/// фокуса 0..1 (форма и цвет перетекают), urgent — просит внимания (свой цвет)
#[allow(clippy::too_many_arguments)]
pub(crate) fn dots(
    cv: &mut Canvas,
    t: &Theme,
    style: &str,
    side: &str,
    pad: i32,
    p: R,
    mid: i32,
    n: i32,
    k: f32,
    urgent: bool,
    dim: bool,
    vert: bool,
) {
    let base = if dim { t.text_faint } else { t.red };
    let col = if urgent {
        t.warn
    } else {
        base.lerp(t.ember, k)
    };
    let lerp = |a: f32, b: f32| (a + (b - a) * k).round() as i32;
    // от края панели: поле (dockPad) делит место со значком; огоньки — в его нижней трети
    let edge = (pad / 2 - 2).max(2);
    let sq_total = n * 4 + (n - 1) * 3;
    let (len, th) = match style {
        "dot" => (lerp(4.0, 10.0), 4),
        "line" => (lerp(10.0, 16.0), 3),
        _ => (lerp(sq_total as f32, 14.0), 4),
    };
    let at = |l: i32| match side {
        "top" => (mid - l / 2, p.y + edge),
        "left" => (p.x + edge, mid - l / 2),
        "right" => (p.right() - edge - th, mid - l / 2),
        _ => (mid - l / 2, p.bottom() - edge - th),
    };
    let rect = |l: i32, o: i32, w: i32| {
        let (dx, dy) = at(l);
        if vert {
            R::new(dx, dy + o, th, w)
        } else {
            R::new(dx + o, dy, w, th)
        }
    };
    match style {
        "dot" => cv.smooth_rect(rect(len, 0, len), 2.0, col, crate::theme::CLEAR, 0.0),
        "line" => cv.fill(rect(len, 0, len), col),
        _ => {
            // квадратики тают, черта фокуса растёт из них
            if k < 1.0 {
                for q in 0..n {
                    cv.fill(rect(sq_total, q * 7, 4), col.fade(1.0 - k));
                }
            }
            if k > 0.0 {
                cv.fill(rect(len, 0, len), col.fade(k));
            }
        }
    }
}

/// подпись над значком: плашка с рамкой, скруглённая или текст с тенью; a — непрозрачность
fn label(ui: &mut Ui, st: &State, tr: R, s: &str, a: f32) {
    label_in(ui, &st.set.dock_label_style, tr, s, a);
}

/// подпись значка в заданном стиле (и для образца в настройках)
pub fn label_in(ui: &mut Ui, style: &str, tr: R, s: &str, a: f32) {
    let t = ui.t;
    match style {
        "plain" => {
            let r = R::new(tr.x + 9, tr.y, tr.w - 14, tr.h);
            ui.text_in(
                PX,
                R::new(r.x + 1, r.y + 1, r.w, r.h),
                s,
                crate::gfx::C(0x000000).alpha(0.7 * a),
            );
            ui.text_in(PX, r, s, t.text.alpha(a));
        }
        "round" => {
            ui.cv.smooth_rect(
                tr,
                (tr.h / 2) as f32,
                t.panel.alpha(0.95 * a),
                t.border.alpha(a),
                1.0,
            );
            ui.text_in(
                PX,
                R::new(tr.x + 9, tr.y, tr.w - 14, tr.h),
                s,
                t.text.alpha(a),
            );
        }
        _ => {
            ui.cv
                .pxbox(tr, &BoxStyle::new(t.panel.alpha(0.97 * a), t.red.alpha(a)));
            ui.text_in(
                PX,
                R::new(tr.x + 9, tr.y, tr.w - 14, tr.h),
                s,
                t.text.alpha(a),
            );
        }
    }
}

/// Двухпиксельный край нужен, пока док скрыт или курсор ещё пересекает зазор
/// между ловцом и появляющейся панелью. Новый ловец поверх видимого дока не создаём.
fn needs_edge(pinned: bool, hover: bool, existing: bool, over_dock: bool) -> bool {
    !pinned && (!hover || (existing && !over_dock))
}

impl App {
    /// Видимость без курсора: для умного скрытия зависит от занятого стола.
    fn dock_pinned(&self, out: &str) -> bool {
        match self.st.set.dock_hide.as_str() {
            "never" => true,
            "smart" => self
                .st
                .wm
                .active_ws(out)
                .map(|ws| self.st.wm.windows_on(ws.id).is_empty())
                .unwrap_or(true),
            _ => false,
        }
    }

    fn dock_anchor(&self) -> Anchor {
        match self.st.set.dock_side.as_str() {
            "top" => Anchor::TOP,
            "left" => Anchor::LEFT,
            "right" => Anchor::RIGHT,
            _ => Anchor::BOTTOM,
        }
    }

    /// Полка растёт из бара у того же края — док на это время слоем ниже: иначе он лежал бы поверх
    /// неё. Прятать его нельзя: место, что он держит, двинуло бы окна
    fn dock_layer(&self, out: &str) -> Layer {
        if self.st.shelf.extra(out) > 0 && crate::bar::edge(&self.st.set) == self.st.set.dock_side {
            Layer::Bottom
        } else {
            Layer::Top
        }
    }

    /// полка открылась или ушла — док на свой слой
    pub fn dock_relayer(&mut self) {
        for (_, s) in self.surfs.iter().filter(|(_, s)| matches!(s.kind, SKind::Dock | SKind::DockEdge)) {
            s.layer.set_layer(self.dock_layer(&s.output));
            s.layer.commit();
        }
    }

    /// поверхности дока и полоски-ловца у края — по настройкам и окнам
    pub fn sync_dock(&mut self) {
        let out = self.focus_out();
        // под оверлеем скриншота док не убираем: оверлей его и так закрывает, а пересоздание после
        // снимка двигало окна (исключённая зона) и заново проявляло док
        let on = self.st.set.dock && !self.st.flow_platform.hide_dock
            && !self.st.locked && !out.is_empty();
        if !on {
            self.widget_dock_changed();
            self.dock_drag_reset();
            self.st.dock_items.clear();
            self.st.dock_focus.get_mut().clear();
            self.st.dock_urgent.get_mut().clear();
            for k in [SKind::Dock, SKind::DockEdge] {
                for id in self.find(&k) {
                    self.destroy(id);
                }
            }
            return;
        }
        // зовётся на каждое событие niri: корзину смотрим, только если док её показывает
        if self.st.set.dock_trash {
            self.st.trash_full = std::fs::read_dir(crate::config::data_dir().join("Trash/files"))
                .map(|mut r| r.next().is_some())
                .unwrap_or(false);
        }
        // Пересобираем ряд по событиям окон и настроек. В кадрах увеличения
        // не перечитываем /proc, не ищем .desktop и не копируем заголовки.
        let list = items(&self.st);
        let present = |id: &String| list.iter().any(|it| it.id == *id);
        self.st.dock_focus.get_mut().retain(|id, _| present(id));
        self.st.dock_urgent.get_mut().retain(|id, _| present(id));
        // переполненный ряд ужимается целиком, чтобы поместиться на экран
        let (ow, oh) = self.output_size(&out);
        // бар у соседнего края: док посередине не должен до него дотянуться (с обеих сторон — середина)
        let (bt, br, bb, bl) = self.bar_reserve(&out);
        let avail = if vertical(&self.st) {
            oh - 2 * bt.max(bb)
        } else {
            ow - 2 * bl.max(br)
        } - 32;
        self.st.dock_fit = fit_for(&self.st, &list, avail);
        self.st.dock_items = list;
        let pinned = self.dock_pinned(&out);
        let show = pinned || self.st.dock_hover;
        let (w, h) = size(&self.st);
        // запас под увеличение не должен вылезать за экран
        let (w, h) = if vertical(&self.st) {
            (w, h.min(oh))
        } else {
            (w.min(ow), h)
        };
        let anchor = self.dock_anchor();
        let vert = vertical(&self.st);
        // сверху — под баром (он может плавать с отступом), снизу — над нижним баром
        // бар у того же края: док и его полоса — за ним
        let at = |side: &str, v: i32| if self.st.set.dock_side == side { v } else { 0 };
        let (top_m, right_m, bot_m, left_m) = (at("top", bt), at("right", br), at("bottom", bb), at("left", bl));
        // отступ от края: док с исключённой зоной niri ставит уже под баром, без неё — от края экрана
        let side = self.st.set.dock_side.clone();
        let dock_m = self.st.set.dock_margin;
        let margin_of = |excl: i32| {
            let m = dock_m;
            match side.as_str() {
                "top" => (m + if excl > 0 { 0 } else { top_m }, 0, 0, 0),
                "left" => (0, 0, 0, m + if excl > 0 { 0 } else { left_m }),
                "right" => (0, m + if excl > 0 { 0 } else { right_m }, 0, 0),
                _ => (0, 0, m + if excl > 0 { 0 } else { bot_m }, 0),
            }
        };
        // на другом мониторе — пересоздать
        for k in [SKind::Dock, SKind::DockEdge] {
            for id in self.find(&k) {
                if self
                    .surfs
                    .get(&id)
                    .map(|s| s.output != out)
                    .unwrap_or(false)
                {
                    self.dock_drag_reset();
                    self.destroy(id);
                }
            }
        }
        let dock = self.find(&SKind::Dock).into_iter().next();
        let edge = self.find_on(&SKind::DockEdge, &out);
        let over_dock = dock.is_some_and(|id| self.ptr.is_some_and(|p| p.0 == id));
        if needs_edge(pinned, self.st.dock_hover, edge.is_some(), over_dock) {
            let (ew, eh) = if vert { (2, h) } else { (w, 2) };
            // Храним запрошенную геометрию, а не последний асинхронный configure.
            let key = format!("{side}:{ew}:{eh}:{top_m}:{right_m}:{bot_m}:{left_m}");
            if let Some(s) = edge.and_then(|id| self.surfs.get_mut(&id)) {
                if s.anchor_side != key {
                    s.layer.set_anchor(anchor);
                    s.layer.set_size(ew as u32, eh as u32);
                    s.layer.set_margin(top_m, right_m, bot_m, left_m);
                    s.layer.commit();
                    s.margin = (left_m, top_m);
                    s.applied = s.margin;
                    s.anchor_side = key;
                }
            } else {
                let id = self.mk(
                    SKind::DockEdge,
                    &out,
                    self.dock_layer(&out),
                    "hikari-dock-edge",
                    anchor,
                    (ew, eh),
                    (top_m, right_m, bot_m, left_m),
                    -1,
                    KeyboardInteractivity::None,
                );
                if let Some(s) = self.surfs.get_mut(&id) {
                    s.anchor_side = key;
                }
            }
        } else if let Some(id) = edge {
            self.destroy(id);
        }
        if show {
            let thick = self::thick(&self.st);
            let excl = if self.st.set.dock_hide == "never" {
                thick + self.st.set.dock_margin
            } else {
                -1
            };
            let p = panel(&self.st, w, h);
            match dock {
                Some(id) => {
                    if let Some(s) = self.surfs.get_mut(&id) {
                        let mg = margin_of(excl);
                        // ключ: край, все четыре отступа и исключённая зона — сменилось что-то из
                        // них (ползунок «расстояние снизу») — применить сразу, без перезапуска
                        let key = format!("{}:{:?}:{excl}", self.st.set.dock_side, mg);
                        if s.w != w || s.h != h || s.anchor_side != key {
                            s.layer.set_size(w as u32, h as u32);
                            s.layer.set_anchor(anchor);
                            s.layer.set_margin(mg.0, mg.1, mg.2, mg.3);
                            s.layer.set_exclusive_zone(excl);
                            s.layer.commit();
                            s.margin = (mg.3, mg.0);
                            s.applied = s.margin;
                            s.anchor_side = key;
                        }
                        s.input = Some(vec![p]);
                        s.dirty = true;
                    }
                }
                None => {
                    let margin = margin_of(excl);
                    let id = self.mk(
                        SKind::Dock,
                        &out,
                        self.dock_layer(&out),
                        "hikari-dock",
                        anchor,
                        (w, h),
                        margin,
                        excl,
                        KeyboardInteractivity::None,
                    );
                    if let Some(s) = self.surfs.get_mut(&id) {
                        s.input = Some(vec![p]);
                        s.anchor_side = format!("{}:{:?}:{excl}", self.st.set.dock_side, margin);
                    }
                }
            }
        } else if let Some(id) = dock {
            self.close(id);
        }
        self.widget_dock_changed();
    }

    /// курсор у края / над доком / ушёл
    pub fn dock_hover(&mut self, on: bool) {
        if on {
            self.st.dock_leave = None;
            if !self.st.dock_hover {
                self.st.dock_hover = true;
                self.sync_dock();
            } else if self.ptr.is_some_and(|p| self.surf_kind(p.0) == Some(SKind::Dock)) {
                // Фокус уже на самом доке: ловец больше не нужен, в том числе при отступе.
                for id in self.find(&SKind::DockEdge) {
                    self.destroy(id);
                }
            }
        } else if self.st.dock_hover && self.st.dock_leave.is_none() {
            self.st.dock_leave = Some(Instant::now());
        }
    }

    /// тик: курсор ушёл давно — спрятать
    pub fn dock_tick(&mut self) {
        if let Some(t) = self.st.dock_leave {
            if t.elapsed().as_millis() > 650 && self.st.menu.is_none() {
                self.st.dock_leave = None;
                self.st.dock_hover = false;
                self.sync_dock();
            }
        }
        // прыжки — пока у программы не появилось новое окно, не дольше 10 с; потом текущий
        // прыжок доводится до приземления, без обрыва в воздухе; «чпок» — 400 мс
        if !self.st.dock_bounce.is_empty() {
            let mut list = std::mem::take(&mut self.st.dock_bounce);
            for b in list.iter_mut() {
                if b.3.is_some() {
                    continue;
                }
                let wins = self
                    .st
                    .dock_items
                    .iter()
                    .find(|i| i.id == b.0)
                    .map(|i| i.wins.len())
                    .unwrap_or(0);
                if b.1.elapsed().as_secs() >= 10 || wins > b.2 {
                    let ms = bounce_ms(&self.st, b.1);
                    b.3 = Some((ms / 600.0).ceil().max(1.0) * 600.0);
                }
            }
            list.retain(|b| b.3.is_none_or(|end| bounce_ms(&self.st, b.1) < end));
            self.st.dock_bounce = list;
        }
        if self.st.dock_pop.as_ref().is_some_and(|p| {
            p.1.elapsed().as_secs_f32() > 0.4 * self.st.set.anim_speed.max(0.1) + 0.05
        }) {
            self.st.dock_pop = None;
        }
    }

    fn dock_launch(&mut self, it: &Item) {
        if it.exec.is_empty() {
            return;
        }
        let mut argv = icons::exec_argv(&it.exec);
        if it.terminal {
            argv.insert(0, "kitty".into());
        }
        App::spawn(&argv);
        self.st.dock_bounce.retain(|b| b.0 != it.id);
        if self.st.set.dock_bounce && self.st.animations() {
            self.st
                .dock_bounce
                .push((it.id.clone(), Instant::now(), it.wins.len(), None));
        }
    }

    pub fn dock_click(&mut self, i: usize, button: u32, sid: u32, zone: R) {
        // то же, что на экране: номер i — из него, а свежий items() мог уже сдвинуться
        let Some(it) = self.st.dock_items.get(i).cloned() else {
            return;
        };
        if self.st.animations() {
            self.st.dock_pop = Some((it.id.clone(), Instant::now()));
        }
        match button {
            0x112 => self.dock_launch(&it),
            0x111 => self.dock_menu(&it, sid, zone),
            _ => {
                if it.wins.is_empty() {
                    self.dock_launch(&it);
                    return;
                }
                let mut ws = it.wins.clone();
                ws.sort_by(|a, b| b.ts.partial_cmp(&a.ts).unwrap_or(std::cmp::Ordering::Equal));
                if let Some(f) = ws.iter().position(|w| w.focused) {
                    if ws.len() == 1 {
                        self.st.wm.toggle_minimize(ws[0].id);
                    } else {
                        // по кругу: следующее по id после фокусного
                        let mut by_id = it.wins.clone();
                        by_id.sort_by_key(|w| w.id);
                        let k = by_id.iter().position(|w| w.id == ws[f].id).unwrap_or(0);
                        let next = by_id[(k + 1) % by_id.len()].id;
                        self.st.wm.toggle_minimize(next);
                    }
                } else {
                    self.st.wm.toggle_minimize(ws[0].id);
                }
            }
        }
    }

    pub fn dock_wheel(&mut self, i: usize, up: bool) {
        let Some(it) = self.st.dock_items.get(i) else {
            return;
        };
        if it.wins.len() < 2 {
            return;
        }
        let mut by_id = it.wins.clone();
        by_id.sort_by_key(|w| w.id);
        let k = by_id.iter().position(|w| w.focused).unwrap_or(0) as i32;
        let n = by_id.len() as i32;
        let next = by_id[((k + if up { -1 } else { 1 }).rem_euclid(n)) as usize].id;
        self.st.wm.focus(next);
    }

    /// где поверхность дока на мониторе: она прибита к середине края, а не к углу
    fn dock_origin(&self, sid: u32) -> (String, i32, i32, R) {
        let Some(s) = self.surfs.get(&sid) else {
            return (self.focus_out(), 0, 0, R::default());
        };
        let (ow, oh) = self.output_size(&s.output);
        let (bt, br, bb, bl) = self.bar_reserve(&s.output);
        let mg = self.st.set.dock_margin;
        // с исключённой зоной niri ставит док посередине места без бара, без неё — экрана
        let zoned = self.st.set.dock_hide == "never";
        let (cx, cy) = if zoned {
            (bl + (ow - bl - br - s.w) / 2, bt + (oh - bt - bb - s.h) / 2)
        } else {
            ((ow - s.w) / 2, (oh - s.h) / 2)
        };
        let (x, y) = match self.st.set.dock_side.as_str() {
            "top" => (cx, mg + bt),
            "left" => (mg + bl, cy),
            "right" => (ow - mg - s.w - br, cy),
            _ => (cx, oh - mg - s.h - bb),
        };
        (s.output.clone(), x, y, panel(&self.st, s.w, s.h))
    }

    fn dock_menu(&mut self, it: &Item, sid: u32, zone: R) {
        let (out, ox, oy, p) = self.dock_origin(sid);
        let mut items = vec![];
        for w in &it.wins {
            let t = if w.title.is_empty() {
                it.name.clone()
            } else {
                w.title.clone()
            };
            let t: String = t.chars().take(40).collect();
            items.push(MItem::new(
                &t,
                if self.st.wm.is_min(w) { "min" } else { "max" },
                MAct::Win(w.id, "focus"),
            ));
        }
        if !items.is_empty() {
            items.push(MItem::sep());
        }
        if !it.exec.is_empty() {
            items.push(MItem::new(
                "новое окно",
                "plus",
                MAct::Dock(it.id.clone(), "new"),
            ));
        }
        // запертый док: закрепить и открепить нельзя
        if !self.st.set.dock_locked {
            items.push(MItem::new(
                if it.pinned {
                    "открепить"
                } else {
                    "закрепить"
                },
                "pin",
                MAct::Dock(it.id.clone(), "pin"),
            ));
        }
        if !it.wins.is_empty() {
            items.push(MItem::sep());
            items.push(
                MItem::new(
                    if it.wins.len() > 1 {
                        "закрыть все"
                    } else {
                        "закрыть"
                    },
                    "close",
                    MAct::Dock(it.id.clone(), "close"),
                )
                .danger(),
            );
        }
        let mut m = MenuState::new(&out, 0, 0, &it.name, items);
        // меню — у значка: над нижним доком, под верхним, сбоку у боковых
        let (mw, mh) = crate::menu::size(&m, &mut self.res.fonts);
        let cx = ox + zone.x + zone.w / 2;
        let cy = oy + zone.y + zone.h / 2;
        let (x, y) = match self.st.set.dock_side.as_str() {
            "top" => (cx - mw / 2, oy + p.bottom() + 6),
            "left" => (ox + p.right() + 6, cy - mh / 2),
            "right" => (ox + p.x - mw - 6, cy - mh / 2),
            _ => (cx - mw / 2, oy + p.y - mh - 6),
        };
        m.x = x;
        m.y = y;
        self.open_menu(m);
    }

    /// значок тащат курсором: первый сдвиг — оторвать (поверхность вырастает под него), дальше —
    /// перерисовка, щель считает draw
    pub fn dock_drag(&mut self, i: usize, sid: u32, x: f64, y: f64) {
        if self.st.set.dock_locked {
            return;
        }
        if self.st.dock_drag.borrow().is_none() {
            let list = &self.st.dock_items;
            let Some(it) = list.get(i) else {
                return;
            };
            // своё место: перед следующим значком той же стороны
            let next = list.get(i + 1).filter(|n| n.pinned == it.pinned);
            let key: Slot = (next.map(|n| n.id.clone()), it.pinned);
            let (id, icon) = (it.id.clone(), it.icon.clone());
            let (out, ox, oy, _) = self.dock_origin(sid);
            let size = icon_px(&self.st) as f32;
            *self.st.dock_drag.borrow_mut() = Some(Drag {
                id,
                icon,
                org: (ox, oy),
                at: (x as f32, y as f32),
                size,
                drawn: size,
                target: Some(key.clone()),
                // своё место — сразу раскрытая щель: ряд не дёргается
                gaps: vec![(key, 1.0, 1.0, Instant::now())],
            });
            self.st.dock_pop = None;
            // поверхность — со значок под самым сильным увеличением, у левого верхнего угла
            // монитора; дальше её только двигают отступом, без перерисовки
            let n = drag_box(&self.st);
            let (bx, by) = self.drag_pos();
            let d = self.mk(
                SKind::DockDrag,
                &out,
                Layer::Overlay,
                "hikari-dock-drag",
                Anchor::TOP | Anchor::LEFT,
                (n, n),
                (by, 0, 0, bx),
                -1,
                KeyboardInteractivity::None,
            );
            // курсор — сквозь: он у дока (захват протяжки)
            if let Some(s) = self.surfs.get_mut(&d) {
                s.input = Some(vec![]);
                s.margin = (bx, by);
            }
        }
        if let Some(d) = self.st.dock_drag.borrow_mut().as_mut() {
            d.at = (x as f32, y as f32);
        }
        self.mark(sid);
        let (bx, by) = self.drag_pos();
        for id in self.find(&SKind::DockDrag) {
            self.move_surface(id, bx, by);
        }
        // размер значка сменился (подошёл к доку / ушёл) — перерисовать, иначе только сдвиг
        if self
            .st
            .dock_drag
            .borrow()
            .as_ref()
            .is_some_and(|d| (d.size - d.drawn).abs() > 0.5)
        {
            self.dirty(&SKind::DockDrag);
        }
    }

    /// где поверхность значка на мониторе: курсор — у нижнего края значка, посередине
    fn drag_pos(&self) -> (i32, i32) {
        let n = drag_box(&self.st) as f32;
        self.st
            .dock_drag
            .borrow()
            .as_ref()
            .map(|d| {
                (
                    (d.org.0 as f32 + d.at.0 - n / 2.0).round() as i32,
                    (d.org.1 as f32 + d.at.1 - n * 0.85).round() as i32,
                )
            })
            .unwrap_or((0, 0))
    }

    /// бросить протяжку без последствий: док пропал (выключили, экран заперт, другой монитор) —
    /// отпускание до него уже не дойдёт, а значок не должен висеть поверх всего
    pub fn dock_drag_reset(&mut self) {
        if self.st.dock_drag.borrow_mut().take().is_none() {
            return;
        }
        for id in self.find(&SKind::DockDrag) {
            self.destroy(id);
        }
    }

    /// отпустили значок: встал в щель (закреплённые — новый порядок; за чертой — открепить) или
    /// унесён от дока — открепить
    pub fn dock_drop(&mut self) {
        let Some(d) = self.st.dock_drag.borrow_mut().take() else {
            return;
        };
        for id in self.find(&SKind::DockDrag) {
            self.destroy(id);
        }
        // отпустили над папкой на столе: приложение — в неё, в доке всё как было
        let (x, y) = (f64::from(d.org.0 as f32 + d.at.0), f64::from(d.org.1 as f32 + d.at.1));
        let out = self.focus_out();
        if let Some(id) = self.folder_at(&out, x, y) {
            if self.st.apps.iter().any(|a| a.id == d.id) {
                self.folder_put(id, vec![crate::widget_folder::Entry { id: d.id.clone(), ..Default::default() }]);
            }
            self.sync_dock();
            return;
        }
        let list = &self.st.dock_items;
        let pins = &self.st.set.dock_pins;
        let mut next = pins.clone();
        next.retain(|p| *p != d.id);
        if let Some((before, true)) = &d.target {
            // перед соседом; его нет (конец закреплённых) — за последним показанным закреплённым
            let at = before
                .as_ref()
                .and_then(|b| next.iter().position(|p| p == b))
                .unwrap_or_else(|| {
                    list.iter()
                        .filter(|it| it.pinned && it.id != d.id)
                        .last()
                        .and_then(|it| next.iter().position(|p| *p == it.id))
                        .map(|i| i + 1)
                        .unwrap_or(0)
                });
            next.insert(at.min(next.len()), d.id.clone());
        }
        if next != *pins {
            self.st.set.dock_pins = next;
            self.settings_changed();
        }
        self.sync_dock();
    }

    pub fn dock_op(&mut self, id: &str, op: &str) {
        let it = self.st.dock_items.iter().find(|i| i.id == id).cloned();
        let pins = &mut self.st.set.dock_pins;
        match op {
            "new" => {
                if let Some(it) = it {
                    self.dock_launch(&it);
                }
                return;
            }
            "pin" if self.st.set.dock_locked => return,
            "pin" => {
                if let Some(i) = pins.iter().position(|p| p == id) {
                    pins.remove(i);
                } else {
                    pins.push(id.to_string());
                }
            }
            "close" => {
                if let Some(it) = it {
                    for w in it.wins {
                        self.st.wm.close_window(w.id);
                    }
                }
                return;
            }
            _ => {}
        }
        self.settings_changed();
        self.sync_dock();
    }
}

#[cfg(test)]
mod mag_tests {
    use super::*;

    /// Без увеличения запаса на рост нет: док сбоку, сдвинутый всплытием, терял нижнюю рамку.
    #[test]
    fn panel_fits_surface_on_each_edge_with_and_without_magnify() {
        for side in ["left", "right", "top", "bottom"] {
            for anim in ["none", "magnify"] {
                let mut set = crate::config::Settings::default();
                set.dock_side = side.into();
                set.dock_anim = anim.into();
                let mut st = State::new(set, crate::wm::Wm::default());
                for n in [1, 4, 12] {
                    st.dock_items = (0..n)
                        .map(|i| Item {
                            id: format!("app{i}"),
                            name: String::new(),
                            icon: String::new(),
                            pinned: true,
                            wins: vec![],
                            exec: String::new(),
                            terminal: false,
                        })
                        .collect();
                    let (w, h) = size(&st);
                    // как в render.rs: высота без всплытия, холст ниже на него
                    let p = panel(&st, w, h - RISE);
                    let (top, bottom) = (p.y + RISE, p.bottom() + RISE);
                    assert!(
                        p.x >= 0 && p.right() <= w && top >= 0 && bottom <= h,
                        "{side} {anim} {n}: {p:?} в {w}x{h}"
                    );
                }
            }
        }
    }

    #[test]
    fn hidden_dock_keeps_trigger_until_pointer_reaches_panel() {
        assert!(needs_edge(false, false, false, false)); // скрыт
        assert!(needs_edge(false, true, true, false));   // неподвижно у края / в зазоре
        assert!(!needs_edge(false, true, true, true));   // передали фокус панели
        assert!(!needs_edge(false, true, false, false)); // не перехватывать клики при уходе
        assert!(!needs_edge(true, false, true, false));  // пустой стол или «никогда»
    }

    #[test]
    fn raised_seam_joins_neighbors_only_across_their_shared_height() {
        let p = R::new(0, 100, 300, 30);
        let a = R::new(10, 30, 94, 94);
        let b = R::new(110, 50, 74, 74);
        assert_eq!(raised_seam("bottom", p, a, b), Some(R::new(104, 50, 6, 50)));
        // За пределами пересечения по высоте и в слоте панели ввод не перехватываем.
        let z = raised_seam("bottom", p, a, b).unwrap();
        for (x,y) in [(107.,49.), (107.,100.), (104.,28.), (185.,60.)] {
            assert!(!z.contains(x,y));
        }
        assert!(z.contains(107.,72.));
        assert_eq!(raised_seam("bottom", p, a, R::new(110, 103, 21, 21)), None);
        assert_eq!(raised_seam("bottom", p, a, R::new(100, 50, 74, 74)), None);
        assert_eq!(raised_seam("top", R::new(0,0,300,30),
            R::new(10,6,94,94), R::new(110,6,74,74)), Some(R::new(104,30,6,50)));
        let tr = |r: R| R::new(r.y, r.x, r.h, r.w);
        assert_eq!(raised_seam("right", tr(p), tr(a), tr(b)), Some(tr(z)));
        assert_eq!(raised_seam("left", tr(R::new(0,0,300,30)),
            tr(R::new(10,6,94,94)), tr(R::new(110,6,74,74))),
            Some(tr(R::new(104,30,6,50))));
    }

    #[test]
    fn hover_only_hits_painted_panel_and_raised_icon_on_each_edge() {
        let zone = |r| Zone {
            r,
            act: Act::Block,
            cur: Cur::Default,
        };
        let examples = [
            // панель, выступивший значок, цель на значке, пустота сбоку, пустота дальше
            (R::new(40, 100, 120, 40), R::new(72, 64, 56, 64), (100., 80.), (67., 80.), (100., 63.)),
            (R::new(40, 0, 120, 40), R::new(72, 12, 56, 64), (100., 61.), (67., 61.), (100., 76.)),
            (R::new(0, 40, 40, 120), R::new(12, 72, 64, 56), (61., 100.), (61., 67.), (76., 100.)),
            (R::new(100, 40, 40, 120), R::new(64, 72, 64, 56), (80., 100.), (80., 67.), (63., 100.)),
        ];
        for (panel, icon, target, gap, outside) in examples {
            let painted = [zone(panel), zone(icon)];
            assert!(over_painted(&painted, target.0, target.1));
            assert!(over_painted(&painted, f64::from(panel.x + 1), f64::from(panel.y + 1)));
            assert!(!over_painted(&painted, gap.0, gap.1));
            assert!(!over_painted(&painted, outside.0, outside.1));
            // Ловец у края — другая поверхность, раньше первого кадра дока зон нет.
            assert!(!over_painted(&[], target.0, target.1));
        }
    }

    #[test]
    fn cos2_wave_peaks_under_cursor_and_fades_out() {
        let (k, reach) = (1.6, 2.6 * 52.0);
        assert!((scale_at(0.0, reach, k, 1.0) - 1.6).abs() < 1e-5);
        assert!(scale_at(52.0, reach, k, 1.0) < 1.6 && scale_at(52.0, reach, k, 1.0) > 1.3);
        assert_eq!(scale_at(reach, reach, k, 1.0), 1.0);
        // сила 0 — без увеличения
        assert_eq!(scale_at(0.0, reach, k, 0.0), 1.0);
        // волна всего ряда умещается в запас длины (grow_room: (k−1)·размер·3.6)
        let (sz, c) = (40.0f32, 52.0f32);
        let mut worst = 0.0f32;
        for m in 0..2000 {
            let m = m as f32 * 0.5;
            let extra: f32 = (0..20)
                .map(|i| {
                    sz * (scale_at((m - (i as f32 * c + c / 2.0)).abs(), 2.6 * c, k, 1.0) - 1.0)
                })
                .sum();
            worst = worst.max(extra);
        }
        assert!(worst <= (k - 1.0) * sz * 3.6, "{worst}");
    }

    #[test]
    fn pop_and_back_ease_end_at_rest() {
        assert!((out_back(1.0) - 1.0).abs() < 1e-5);
        assert!(out_back(0.0).abs() < 1e-5);
        assert!((in_out_cubic(1.0) - 1.0).abs() < 1e-6);
    }
}
