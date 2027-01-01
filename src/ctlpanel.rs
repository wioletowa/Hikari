// Панель управления в духе Nothing OS (всплывашка «control»): шапка с часами, музыка, сетка плиток
// в четыре колонки и последние уведомления. У Bluetooth своё окошко поверх
// панели (btsheet.rs). Карандаш включает правку: «−» убирает плитку, уголок меняет размер,
// «+» открывает список, плитку тащат в любую клетку, соседи расступаются вниз; запоминает «Сохранить».

use crate::app::{App, SKind, State};
use crate::btsheet::ease;
use crate::font::{px, PX};
use crate::gfx::{BoxStyle, C, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};
use std::cell::{Cell, RefCell};
use std::time::Instant;

pub const COLS: i32 = 4;
const PAD: i32 = 20;
const GAP: i32 = 12;
/// сторона клетки, когда места хватает
const CELL: i32 = 80;
const HEAD: i32 = 48;
const MUSIC: i32 = 88;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtlAct {
    Edit,
    Save,
    Reset,
    Gallery(bool),
    Del(&'static str),
    Size(&'static str),
    Add(&'static str),
    Move(&'static str),
    /// плитка Bluetooth: окошко открыть или закрыть; кружок — подключить или отключить устройство
    Sheet(bool),
    BtKnob,
    /// окошко звука или яркости (quick.rs): открыть, закрыть; его ползунок; настройки звука
    Quick(crate::quick::What, bool),
    Slide(crate::quick::Slide),
    /// закрыть панель и открыть эту вкладку настроек
    Tab(&'static str),
    /// кофеин на столько минут, 0 — вечно
    Coffee(u32),
    /// показывать ли это на кнопке панели в баре
    Show(&'static str),
    /// показывать ли это в модуле «система»
    Load(&'static str),
    /// место OSD на мини-экране: тащат или щёлкают
    OsdPlace,
    /// блок графика батареи: его первый час; второй раз — снять выбор
    Hours(i64),
    /// включить учёт времени в программах
    Track,
    /// ступень вентилятора (клетка fan::Fan::apply)
    Fan(u8),
    DndFor(u32),
    /// теплота ночного света, K
    Warm(i32),
    Snap,
    Rec,
    /// частота кадров и формат записи
    RecFps(u8),
    RecFormat(crate::record_opts::Format),
    /// выделить зону и писать
    RecStart,
    NextProfile,
    Close,
}

pub struct Kind {
    pub key: &'static str,
    name: &'static str,
    icon: &'static str,
    sizes: &'static [(i32, i32)],
}

const SMALL: &[(i32, i32)] = &[(1, 1), (2, 1)];
const fn kind(key: &'static str, name: &'static str, icon: &'static str, sizes: &'static [(i32, i32)]) -> Kind {
    Kind { key, name, icon, sizes }
}

pub const KINDS: &[Kind] = &[
    kind("wifi", "сеть", "wifi", SMALL),
    kind("bt", "Bluetooth", "bt", &[(1, 1), (2, 1), (2, 2)]),
    kind("vol", "громкость", "music", &[(1, 2)]),
    kind("bright", "яркость", "sun", &[(1, 2)]),
    kind("mic", "микрофон", "mic", SMALL),
    kind("mute", "звук", "speaker", SMALL),
    kind("profile", "питание", "balance", SMALL),
    kind("dnd", "не беспокоить", "bellx", SMALL),
    kind("night", "ночной свет", "moon", SMALL),
    kind("theme", "тёмная тема", "shade", SMALL),
    kind("coffee", "кофеин", "coffee", SMALL),
    kind("snap", "снимок", "shot", SMALL),
    kind("rec", "запись", "rec", SMALL),
    kind("lock", "блокировка", "lock", SMALL),
    kind("wall", "обои", "image", SMALL),
    kind("calc", "калькулятор", "calc", SMALL),
    kind("weather", "погода", "cloudsun", SMALL),
];

/// раскладка первого запуска
const DEFAULT: &[&str] = &[
    "bt:2x2@0,0", "mic:1x1@2,0", "bright:1x2@3,0", "vol:1x2@2,1", "profile:2x1@0,2", "dnd:1x1@3,2", "night:1x1@0,3",
    "theme:1x1@1,3", "coffee:2x1@2,3", "snap:1x1@0,4", "rec:1x1@1,4", "wifi:2x1", "wall:1x1@2,4",
];

pub fn default_tiles() -> Vec<String> {
    DEFAULT.iter().map(|s| s.to_string()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub key: &'static str,
    pub w: i32,
    pub h: i32,
    /// клетка левого верхнего угла; None — встанет сама на первое свободное место
    pub at: Option<(i32, i32)>,
}

fn find(key: &str) -> Option<&'static Kind> {
    if key.starts_with("plugin/") {
        return own(key);
    }
    KINDS.iter().find(|k| k.key == key)
}

/// Плитка плагина: её ключ — строка из настроек, а вид живёт до конца работы, как и встроенные.
/// Имя и значок — из объявления плагина (plugins::tile_of), здесь только размеры
fn own(key: &str) -> Option<&'static Kind> {
    use std::sync::Mutex;
    static ALL: Mutex<Vec<&'static Kind>> = Mutex::new(vec![]);
    crate::plugins::tile_split(key)?;
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = all.iter().find(|k| k.key == key) {
        return Some(k);
    }
    let k: &'static Kind = Box::leak(Box::new(kind(crate::snapbar::intern(key), "плагин", "puzzle", SMALL)));
    all.push(k);
    Some(k)
}

/// имя плитки: своё переводим, плагинное — как есть
fn name_of(st: &State, k: &Kind) -> String {
    match crate::plugins::tile_of(st, k.key) {
        Some((p, _)) => crate::plugins::or_id(crate::plugins::lang(&p.name, &p.name_en), &p.id).to_string(),
        None => crate::i18n::tr(k.name).to_string(),
    }
}

/// «ключ:ШxВ» или «ключ:ШxВ@x,y» из настроек; чужие ключи, размеры и повторы отбрасываются
pub fn parse(list: &[String]) -> Vec<Tile> {
    let mut out: Vec<Tile> = vec![];
    for s in list {
        let (key, size) = s.split_once(':').unwrap_or((s, ""));
        let (size, at) = size.split_once('@').unwrap_or((size, ""));
        let Some(k) = find(key) else { continue };
        if out.iter().any(|t| t.key == k.key) {
            continue;
        }
        let want = size
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        let (w, h) = want.filter(|s| k.sizes.contains(s)).unwrap_or(k.sizes[0]);
        let at = at
            .split_once(',')
            .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
            .filter(|&(x, y): &(i32, i32)| x >= 0 && x + w <= COLS && (0..MOST).contains(&y));
        out.push(Tile { key: k.key, w, h, at });
    }
    out
}

fn format(tiles: &[Tile]) -> Vec<String> {
    let one = |t: &Tile| {
        let at = t.at.map_or(String::new(), |(x, y)| format!("@{x},{y}"));
        format!("{}:{}x{}{at}", t.key, t.w, t.h)
    };
    tiles.iter().map(one).collect()
}

/// правка панели: пока не сохранили, настройки прежние
pub struct Edit {
    pub tiles: Vec<Tile>,
    pub gallery: bool,
    pub drag: Option<Drag>,
    /// рядов показано: растёт, но не сжимается до конца правки — окно не дёргается
    rows: i32,
    /// больше рядов на экран не помещается
    most: i32,
}

/// плитку тащат
pub struct Drag {
    pub key: &'static str,
    /// за какую её точку взялись и где сейчас мышь (на поверхности)
    grab: (f64, f64),
    ptr: (f64, f64),
    /// раскладка до того, как взялись: соседи возвращаются на неё, когда плитку уносят
    base: Vec<Tile>,
}

/// есть ли у машины то, чем управляет плитка
fn available(st: &State, key: &str) -> bool {
    match key {
        k if k.starts_with("plugin/") => crate::plugins::tile_of(st, k).is_some(),
        // пока система не ответила, плитку не прячем: до сети добираются через неё
        "wifi" => st.net.wifi_present || !st.net.loaded || wire(st).is_some(),
        "bt" => st.bt.present,
        "bright" => st.leds.bright.is_some(),
        "profile" => st.profiles.is_some(),
        "snap" => crate::features::SNAP,
        "rec" => crate::features::RECORD,
        _ => true,
    }
}

fn tiles(st: &State) -> Vec<Tile> {
    match &st.ctl_edit {
        Some(e) => e.tiles.clone(),
        None => parse(&st.set.ctl_tiles),
    }
    .into_iter()
    .filter(|t| available(st, t.key))
    .collect()
}

/// больше рядов не бывает ни на каком экране
const MOST: i32 = 12;

/// занятые клетки
#[derive(Default)]
struct Busy(Vec<[bool; COLS as usize]>);

impl Busy {
    fn free(&self, t: &Tile, x: i32, y: i32) -> bool {
        (y..y + t.h).all(|j| self.0.get(j as usize).is_none_or(|r| (x..x + t.w).all(|i| !r[i as usize])))
    }

    fn take(&mut self, t: &Tile, x: i32, y: i32) {
        while (self.0.len() as i32) < y + t.h {
            self.0.push([false; COLS as usize]);
        }
        for j in y..y + t.h {
            for i in x..x + t.w {
                self.0[j as usize][i as usize] = true;
            }
        }
    }

    /// в своём столбце, на своём ряду или ниже
    fn drop_in(&mut self, t: &Tile, x: i32, y: i32) -> (i32, i32) {
        let y = (y..).find(|y| self.free(t, x, *y)).unwrap_or(y);
        self.take(t, x, y);
        (x, y)
    }
}

/// Где стоит каждая плитка; второе — сколько рядов занято. Своё место держит та, у кого оно есть
/// (занято — ниже), остальные встают на первое свободное сверху слева
fn pack(tiles: &[Tile]) -> (Vec<(Tile, i32, i32)>, i32) {
    let mut busy = Busy::default();
    let mut at: Vec<Option<(i32, i32)>> = tiles
        .iter()
        .map(|t| t.at.map(|(x, y)| busy.drop_in(t, x.min(COLS - t.w), y)))
        .collect();
    for (t, at) in tiles.iter().zip(&mut at) {
        if at.is_none() {
            let spot = (0..).find_map(|y| (0..=COLS - t.w).find(|x| busy.free(t, *x, y)).map(|x| (x, y)));
            let (x, y) = spot.unwrap_or((0, 0));
            busy.take(t, x, y);
            *at = Some((x, y));
        }
    }
    let out = tiles.iter().zip(at).map(|(t, at)| at.map_or((*t, 0, 0), |(x, y)| (*t, x, y))).collect();
    (out, busy.0.len() as i32)
}

/// Пустые ряды и столбцы схлопываются: остальное сдвигается к левому верхнему углу. Второе —
/// сколько осталось столбцов и рядов
fn squeeze(mut placed: Vec<(Tile, i32, i32)>, rows: i32) -> (Vec<(Tile, i32, i32)>, (i32, i32)) {
    let no_col: Vec<i32> = (0..COLS).filter(|c| !placed.iter().any(|(t, x, _)| (*x..x + t.w).contains(c))).collect();
    let no_row: Vec<i32> = (0..rows).filter(|r| !placed.iter().any(|(t, _, y)| (*y..y + t.h).contains(r))).collect();
    let before = |empty: &[i32], v: i32| empty.iter().filter(|e| **e < v).count() as i32;
    for p in &mut placed {
        (p.1, p.2) = (p.1 - before(&no_col, p.1), p.2 - before(&no_row, p.2));
    }
    (placed, (COLS - no_col.len() as i32, rows - no_row.len() as i32))
}

/// где плитки стоят сейчас: в правке — как расставлены, иначе без пустых рядов и столбцов
fn placed(st: &State) -> (Vec<(Tile, i32, i32)>, (i32, i32)) {
    let (list, rows) = pack(&tiles(st));
    // плиток нет совсем — ширина обычная
    if st.ctl_edit.is_some() || list.is_empty() { (list, (COLS, rows)) } else { squeeze(list, rows) }
}

/// Плитка key встаёт в клетку to, остальные — на своих местах из base; кому мешает — уходит ниже
fn settle(base: &[Tile], key: &str, to: (i32, i32)) -> Vec<Tile> {
    let mut busy = Busy::default();
    let mut out = base.to_vec();
    if let Some(t) = out.iter_mut().find(|t| t.key == key) {
        let to = (to.0.clamp(0, COLS - t.w), to.1.max(0));
        busy.take(t, to.0, to.1);
        t.at = Some(to);
    }
    // сверху вниз: верхние сдвигаются первыми и толкают нижних
    let mut order: Vec<usize> = (0..out.len()).filter(|i| out[*i].key != key && out[*i].at.is_some()).collect();
    order.sort_by_key(|i| out[*i].at.map(|(x, y)| (y, x)));
    for i in order {
        if let Some((x, y)) = out[i].at {
            out[i].at = Some(busy.drop_in(&out[i], x, y));
        }
    }
    out
}

fn rows_of(tiles: &[Tile]) -> i32 {
    tiles.iter().filter_map(|t| t.at.map(|a| a.1 + t.h)).max().unwrap_or(0)
}

/// чего на панели ещё нет
fn spare(st: &State) -> Vec<&'static Kind> {
    let used = tiles(st);
    let mine: Vec<&'static Kind> = st
        .plug
        .list
        .iter()
        .flat_map(|p| p.man.tile.iter().filter_map(|t| find(&crate::plugins::tile_key(&p.id, &t.id))))
        .collect();
    KINDS
        .iter()
        .chain(mine)
        .filter(|k| available(st, k.key) && !used.iter().any(|t| t.key == k.key))
        .collect()
}

struct Layout {
    cell: i32,
    cols: i32,
    rows: i32,
}

const GAL_ROW: i32 = 104;

fn grid_h(cell: i32, rows: i32) -> i32 {
    (rows * (cell + GAP) - GAP).max(0)
}

/// ширина панели без открытого окошка
fn own_w(l: &Layout) -> i32 {
    let w = |cell: i32| l.cols * (cell + GAP) - GAP;
    // кнопки шапки помещаются всегда
    w(l.cell).max(w(64)).max(4 * SLIM) + 2 * PAD
}

/// высота панели без открытого окошка и правки
fn own_h(st: &State, l: &Layout) -> i32 {
    2 * PAD + head_h(st, l.cols) + GAP + music_h(st) + grid_h(l.cell, l.rows)
}

/// сторона кнопки шапки на узкой панели
const SLIM: i32 = 43;

/// на двух столбцах батарея и кнопки в один ряд не помещаются: шапка в два ряда
fn head_h(st: &State, cols: i32) -> i32 {
    if cols < 3 && st.ctl_edit.is_none() && st.sys.bat.is_some() { 2 * HEAD } else { HEAD }
}

/// место под музыку вместе с зазором; ничего не играет — плашки нет совсем
fn music_h(st: &State) -> i32 {
    if st.media.title.is_empty() {
        0
    } else {
        MUSIC + GAP
    }
}

/// на низком экране клетки мельчают
fn layout(st: &State) -> Layout {
    let (cols, rows) = placed(st).1;
    let room = if st.ctl_room > 0 { st.ctl_room } else { 1000 };
    // музыка считается и в правке: клетки в ней того же размера
    let fixed = 2 * PAD + head_h(st, cols) + GAP + music_h(st);
    let cell = if rows > 0 {
        ((room - fixed + GAP) / rows - GAP).clamp(48, CELL)
    } else {
        CELL
    };
    // в правке снизу всегда есть свободный ряд, куда плитку можно унести
    let rows = match &st.ctl_edit {
        Some(e) => (rows + 1).min(e.most).max(e.rows).max(rows),
        None => rows,
    };
    Layout { cell, cols, rows }
}

/// сколько рядов влезает на экран вместе с музыкой
fn most_rows(st: &State) -> i32 {
    let room = if st.ctl_room > 0 { st.ctl_room } else { 1000 };
    ((room - 2 * (PAD + GAP) - HEAD - MUSIC + GAP) / (CELL + GAP)).clamp(1, MOST)
}

/// Размер поверхности: сразу на всю свободную высоту и полную ширину, панель растёт и сжимается внутри
/// неё. Композитор меняет размер рывком: пока не нарисован новый кадр, на новом месте стоит старый —
/// у нижнего бара панель подпрыгивала к середине экрана
pub fn size(st: &State) -> (i32, i32) {
    let (w, h) = goal(st);
    (w.max(FULL), if st.ctl_anim.opened.is_some() { h.max(st.ctl_room) } else { h })
}

/// размер самой панели, к которому она едет
fn goal(st: &State) -> (i32, i32) {
    let l = layout(st);
    let mut w = own_w(&l);
    let mut h = 2 * PAD + head_h(st, l.cols) + GAP;
    match &st.ctl_edit {
        // в правке поверхность сразу на все ряды: панель растёт внутри неё плавно
        Some(e) => {
            let all = grid_h(l.cell, e.most.max(l.rows)).max(gallery_h(st));
            h += all;
        }
        None => {
            h += music_h(st) + grid_h(l.cell, l.rows);
        }
    }
    if let Some(sheet) = sheet_h(st) {
        let room = if st.ctl_room > 0 { st.ctl_room } else { 1000 };
        h = h.max(sheet.min(room));
        w = w.max(FULL);
    }
    (w, h)
}

fn gallery_h(st: &State) -> i32 {
    let n = spare(st).len() as i32;
    44 + ((n + COLS - 1) / COLS).max(1) * GAL_ROW
}

/// ширина на четыре столбца: столько нужно окошкам поверх панели
pub(crate) const FULL: i32 = COLS * CELL + (COLS - 1) * GAP + 2 * PAD;

/// высота открытого поверх панели окошка вместе с полями
fn sheet_h(st: &State) -> Option<i32> {
    let h = if crate::btsheet::is_open(st) {
        crate::btsheet::height(st)
    } else if crate::quick::is_open(st) {
        crate::quick::height(st)
    } else {
        return None;
    };
    Some(h + 2 * crate::quick::OUT)
}

/// цвета плиток. В тёмной теме включённое белое на тёмной плитке; в светлой включённая плитка
/// светлее фона, а выключенная темнее
pub(crate) struct Pal {
    pub tile: C,
    pub off: C,
    pub knob: C,
    pub knob_ink: C,
    pub knob_off: C,
}

pub(crate) fn pal(ui: &Ui) -> Pal {
    let t = ui.t;
    if t.light {
        Pal {
            tile: t.surface.alpha(1.0),
            off: t.surface_hi.alpha(1.0),
            knob: C::hex(0xffffff),
            knob_ink: t.text_hi,
            knob_off: t.bg,
        }
    } else {
        Pal {
            tile: t.surface.alpha(1.0),
            off: t.surface.alpha(1.0),
            knob: t.red,
            knob_ink: t.on_accent,
            knob_off: t.surface_hi.alpha(1.0),
        }
    }
}

pub(crate) fn blob(ui: &mut Ui, r: R, rad: i32, c: C) {
    ui.cv.pxbox(r, &BoxStyle::new(c, CLEAR).radius(rad));
}

pub(crate) fn icon_mid(ui: &mut Ui, r: R, icon: &str, size: i32, c: C) {
    ui.cv
        .icon_px(icon, r.x + (r.w - size) / 2, r.y + (r.h - size) / 2, size, c);
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let l = layout(st);
    let mut to = goal(st);
    if let Some(e) = &st.ctl_edit {
        let inner = if e.gallery { gallery_h(st) } else { grid_h(l.cell, l.rows.max(1)) };
        to.1 = 2 * PAD + HEAD + GAP + inner;
    }
    // поверхность меняет размер позже, чем пустеет список
    let to = R::new(0, 0, to.0.min(w), to.1.min(h));
    st.ctl_anim.goal.set((w, to.h));
    let now = if st.ctl_anim.opened.is_some() || st.ctl_edit.is_some() {
        glide(ui, st, "@panel", to, if st.ctl_edit.is_some() { CALM } else { GROW })
    } else {
        to
    };
    let (pw, ph) = (now.w.min(w), now.h.min(h));
    // у нижнего бара панель стоит на нём, у верхнего — висит под ним; пустое место — мимо панели
    if ph < h || pw < w {
        ui.zone(R::new(0, 0, w, h), Act::Ctl(CtlAct::Close), Cur::Default);
    }
    let top = match st.ctl_anim.mid_y {
        // у бокового бара — напротив своей кнопки
        Some(y) => (y - ph / 2).clamp(0, h - ph),
        None if crate::bar::low(&st.set) => h - ph,
        None => 0,
    };
    let fr = R::new(aside(st, w, pw), 0, pw, ph);
    st.ctl_shade.set(R::new(fr.x, top, pw, ph));
    ui.cv.oy += top;
    panel(ui, st, w, fr);
    ui.cv.oy -= top;
}

/// левый край панели шириной pw на поверхности шириной w: середина — под кнопкой, что её открыла
fn aside(st: &State, w: i32, pw: i32) -> i32 {
    (st.ctl_anim.mid - pw / 2).clamp(0, (w - pw).max(0))
}

/// Шторка панели: доля открытого. Замерено на телефоне: вниз за 240 мс с торможением, вверх за 220
pub(crate) fn shade_at(st: &State, born: Instant, closing: bool) -> (f32, bool) {
    if !st.animations() {
        return (if closing { 0.0 } else { 1.0 }, true);
    }
    let dur = if closing { 0.22 } else { 0.24 } * st.set.anim_speed.max(0.1) * crate::debug::slow();
    let t = (born.elapsed().as_secs_f32() / dur).min(1.0);
    (shade_curve(t, closing), t >= 1.0)
}

/// скругление панели
const ROUND: i32 = 38;

/// размытие под открытой частью шторки: у едущего края область сужается по скруглению
pub(crate) fn shade_blur(all: &[R], r: R, shown: i32, up: bool) -> Vec<R> {
    const STEP: i32 = 2;
    let shown = shown.clamp(0, r.h);
    let rad = ROUND.min(shown).min(r.w / 2);
    // полоса от закреплённого края: отступ off, высота h, поля по бокам in
    let band = |off: i32, h: i32, inset: i32| {
        let y = if up { r.bottom() - off - h } else { r.y + off };
        R::new(r.x + inset, y, r.w - 2 * inset, h)
    };
    let mut seen = vec![band(0, shown - rad, 0)];
    let mut d = 0;
    while d < rad {
        let h = STEP.min(rad - d);
        let v = (d + h) as f32;
        let inset = rad as f32 - ((rad * rad) as f32 - v * v).max(0.0).sqrt();
        seen.push(band(shown - rad + d, h, inset.ceil() as i32));
        d += h;
    }
    let cut = |s: &R| all.iter().map(|b| b.inter(s)).filter(|b| !b.empty()).collect::<Vec<_>>();
    seen.iter().flat_map(cut).collect()
}

fn shade_curve(t: f32, closing: bool) -> f32 {
    let brake = |u: f32| 1.0 - (1.0 - u).powi(3);
    // вверх сперва трогается, потом летит
    if closing { 1.0 - brake(t.powf(1.4)) } else { brake(t) }
}

fn panel(ui: &mut Ui, st: &State, w: i32, fr: R) {
    ui.cv.pxbox(
        fr,
        &BoxStyle::new(ui.t.glass_bg(), CLEAR).shadow(4).radius(38),
    );
    ui.zone(fr, Act::Block, Cur::Default);
    // правка, список плиток и обратно: новое проступает на месте прежнего
    if let Some(at) = st.ctl_anim.turned.filter(|t| st.animations() && t.elapsed().as_secs_f32() < TURN) {
        let bare = ui.cv.snap(fr);
        content(ui, st, w, fr);
        ui.cv.unsnap(&bare, ease(at, TURN));
        ui.anim = true;
    } else {
        content(ui, st, w, fr);
    }
}
const TURN: f32 = 0.24;

fn content(ui: &mut Ui, st: &State, all: i32, fr: R) {
    let l = layout(st);
    // панель шире и уже, а плитки стоят на месте: их открывает и закрывает её край
    let w = own_w(&l).min(all);
    let x = aside(st, all, w);
    // нажатия за её краем холст отбрасывает сам
    ui.cv.push_clip(fr);
    // у нижнего бара панель растёт вверх: её содержимое под окошком остаётся внизу
    let up = st.ctl_anim.mid_y.is_none() && crate::bar::low(&st.set) && st.ctl_edit.is_none();
    let y = if up { (fr.h - own_h(st, &l)).max(0) } else { 0 };
    let b = R::new(x + PAD, y + PAD, w - 2 * PAD, fr.h - y - 2 * PAD);
    let gx = b.x + (b.w - (l.cols * (l.cell + GAP) - GAP)) / 2;
    let hh = head_h(st, l.cols);
    let mut y = b.y + hh + GAP;
    if let Some(e) = &st.ctl_edit {
        edit_head(ui, e, R::new(b.x, b.y, b.w, HEAD));
        if e.gallery {
            gallery(ui, st, R::new(b.x, y, b.w, b.bottom() - y));
        } else {
            grid(ui, st, gx, y, &l);
        }
        ui.cv.pop_clip();
        return;
    }
    head(ui, st, R::new(b.x, b.y, b.w, hh));
    if music_h(st) > 0 {
        music(ui, st, R::new(b.x, y, b.w, MUSIC));
        y += music_h(st);
    }
    grid(ui, st, gx, y, &l);
    ui.cv.pop_clip();
    crate::btsheet::draw(ui, st, fr);
    crate::quick::draw(ui, st, fr);
}

/// круглая кнопка шапки без подложки
fn round_btn(ui: &mut Ui, r: R, icon: &str, act: Act) {
    let t = ui.t;
    if ui.hover(r) {
        blob(ui, r, r.h / 2, t.surface_hi);
    }
    icon_mid(ui, r, icon, 24, t.text_hi);
    ui.zone(r, act, Cur::Pointer);
}

/// шапка: слева батарея (раскрывается), справа круглые кнопки
fn head(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let p = pal(ui);
    // узкая панель: поля и кнопки теснее, на двух столбцах кнопки под батареей
    let slim = r.w < 320;
    let two = r.h > HEAD;
    let mut taken = 0;
    if let Some(b) = st.sys.bat {
        let num = format!("{}%", b.pct);
        let pad = if slim && !two { 11 } else { 18 };
        let w = pad + crate::status::BAT + 8 + ui.f.width(px(17), &num) + pad;
        taken = if two { 0 } else { w };
        let c = R::new(r.x, r.y + 2, w, 44);
        let c0 = if ui.hover(c) { p.off.lerp(t.dim, 0.35) } else { p.off };
        blob(ui, c, 22, c0);
        let low = b.pct <= 15 && !b.charging && !b.plugged;
        let ink = if low { t.alert } else { t.text_hi };
        crate::status::battery(ui, c.x + pad, c.cy(), &b, ink, c0);
        ui.cv.text_in(ui.f, px(17), R::new(c.x + pad + 8 + crate::status::BAT, c.y, w, c.h), &num, ink);
        ui.zone(c, Act::Ctl(CtlAct::Quick(crate::quick::What::Battery, true)), Cur::Pointer);
    }
    let btns: [(&str, Act); 4] = [
        ("pen", Act::Ctl(CtlAct::Edit)),
        ("lock", Act::CtlTile("lock".into())),
        ("gear", Act::CtlSettings),
        ("power", Act::CtlTile("power".into())),
    ];
    let n = btns.len() as i32;
    let bw = if slim { ((r.w - taken) / n - 2).clamp(36, 44) } else { 44 };
    let gap = if two { (r.w - n * bw) / (n - 1) } else { ((r.w - taken) / n - bw).clamp(0, 8) };
    let top = r.bottom() - HEAD + 2 + (44 - bw) / 2;
    let mut x = r.right() - btns.len() as i32 * (bw + gap) + gap;
    for (icon, act) in btns {
        let c = R::new(x, top, bw, bw);
        let fill = if ui.hover(c) { p.off.lerp(t.dim, 0.35) } else { p.off };
        blob(ui, c, bw / 2, fill);
        icon_mid(ui, c, icon, 22, t.text_hi);
        ui.zone(c, act, Cur::Pointer);
        x += bw + gap;
    }
}

fn edit_head(ui: &mut Ui, e: &Edit, r: R) {
    let t = ui.t;
    let plus = R::new(r.x, r.y + 4, 72, 40);
    let hov = ui.hover(plus);
    blob(ui, plus, 20, if e.gallery { t.red } else if hov { t.surface_hi } else { t.surface });
    let (icon, ink) = if e.gallery { ("left", t.on_accent) } else { ("plus", t.text_hi) };
    icon_mid(ui, plus, icon, 24, ink);
    ui.zone(plus, Act::Ctl(CtlAct::Gallery(!e.gallery)), Cur::Pointer);
    let undo = R::new(plus.right() + 8, r.y + 4, 40, 40);
    let hov = ui.hover(undo);
    blob(ui, undo, 20, if hov { t.dim } else { t.surface_hi });
    icon_mid(ui, undo, "undo", 22, t.text_hi);
    ui.zone(undo, Act::Ctl(CtlAct::Reset), Cur::Pointer);
    let bw = ui.w(PX, "сохранить") + 36;
    let save = R::new(r.right() - bw, r.y + 4, bw, 40);
    let hov = ui.hover(save);
    blob(ui, save, 20, if hov { t.text } else { t.red });
    ui.text_center(PX, save, "сохранить", t.on_accent);
    ui.zone(save, Act::Ctl(CtlAct::Save), Cur::Pointer);
}

fn music(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let p = pal(ui);
    let m = &st.media;
    blob(ui, r, 28, p.tile);
    let a = R::new(r.x + 9, r.y + 9, r.h - 18, r.h - 18);
    let art = st.art.get(&m.art).cloned().flatten();
    if let Some(img) = art {
        // обложку режут круглые углы: поверх кладётся рамка цвета плитки
        ui.cv.image_scaled(&img, a, 1.0);
        ui.cv.round_corners(a, 20, p.tile);
    } else {
        blob(ui, a, 20, t.surface_hi);
        icon_mid(ui, a, "music", 30, t.text_dim);
    }
    let bx = r.right() - 92;
    let tr = R::new(a.right() + 14, r.y, bx - a.right() - 18, r.h);
    // названия — как есть, без перевода интерфейса
    // на двух столбцах остаются обложка и кнопки
    if tr.w >= 40 {
        ui.cv
            .text_in(ui.f, px(18), R::new(tr.x, r.y + 20, tr.w, 24), &m.title, t.text_hi);
        ui.cv
            .text_in(ui.f, PX, R::new(tr.x, r.y + 45, tr.w, 20), &m.artist, t.text_dim);
    }
    let play = R::new(bx, r.cy() - 20, 40, 40);
    let icon = if m.status == "Playing" { "pause" } else { "play" };
    round_btn(ui, play, icon, Act::MediaPlay);
    round_btn(ui, R::new(bx + 42, play.y, 40, 40), "next", Act::MediaNext);
}

/// движение панели: что нажато, куда едут плитки в правке, что загорается
#[derive(Default)]
pub struct Anim {
    /// когда панель открыли: от него бегут длинные имена
    pub opened: Option<Instant>,
    /// точка поверхности, у которой стоит середина узкой панели; за краем — панель у края
    pub mid: i32,
    /// у бокового бара — высота на поверхности, напротив которой стоит середина панели
    pub mid_y: Option<i32>,
    /// ширина поверхности и высота, к которой панель едет: по ним стоит окошко поверх неё
    pub goal: Cell<(i32, i32)>,
    /// когда вошли в правку, вышли или открыли список плиток
    pub turned: Option<Instant>,
    press: Cell<Option<(&'static str, f32, Instant)>>,
    moves: RefCell<Vec<Move>>,
    /// сетка под плитками, пока одну тащат: насколько проступила
    net: Cell<Option<(f32, Instant)>>,
    /// плитка, что была в руке: пока не легла, рисуется поверх соседей
    top: Cell<&'static str>,
    /// начало сетки на поверхности и сторона клетки
    origin: Cell<(i32, i32, i32)>,
    glow: RefCell<Vec<(&'static str, f32, Instant)>>,
}

/// шаг к цели за время с прошлого кадра; tau — за сколько секунд проходит две трети пути
pub(crate) fn follow(v: f32, to: f32, at: Instant, tau: f32) -> f32 {
    // стояло — прошлый кадр был давно: не прыгать
    let dt = at.elapsed().as_secs_f32().min(0.033);
    let v = v + (to - v) * (1.0 - (-dt / tau).exp());
    if (to - v).abs() < 0.01 {
        to
    } else {
        v
    }
}

/// Нажатая плитка раздувается вместе с содержимым и стоит так, пока держат; отпустили или увели
/// мышь — сдувается. Замерено на телефоне: по 5 % клетки в каждую сторону, туда за 70 мс, обратно
/// за 150
fn swell(ui: &mut Ui, st: &State, key: &'static str, r: R, cell: i32) -> R {
    let down = ui.down && ui.hover(r) && sheet_h(st).is_none();
    let slot = &st.ctl_anim.press;
    let (k, at) = match slot.get() {
        Some((s, k, at)) if s == key => (k, at),
        _ if down => (0.0, Instant::now()),
        _ => return r,
    };
    if !st.animations() {
        return r;
    }
    let to = if down { 1.0 } else { 0.0 };
    let k = follow(k, to, at, if down { 0.028 } else { 0.05 });
    ui.anim |= k != to;
    slot.set((down || k > 0.0).then(|| (key, k, Instant::now())));
    let d = (cell as f32 * 0.054 * k).round() as i32;
    R::new(r.x - d, r.y - d, r.w + 2 * d, r.h + 2 * d)
}

/// Где плитка на экране в правке: пружина без перелёта. Скорость не обрывается, когда цель меняется
/// на ходу, поэтому ни старта рывком, ни углов в движении нет
struct Move {
    key: &'static str,
    at: [f32; 4],
    speed: [f32; 4],
    seen: Instant,
}

/// шаг пружины с критическим затуханием; w — жёсткость
fn spring(v: f32, speed: f32, to: f32, w: f32, dt: f32) -> (f32, f32) {
    let (x, fade) = (v - to, (-w * dt).exp());
    let k = speed + w * x;
    let (x, speed) = ((x + k * dt) * fade, (speed - w * k * dt) * fade);
    if x.abs() < 0.2 && speed.abs() < 4.0 { (to, 0.0) } else { (to + x, speed) }
}
/// панель меняет размер под окошко
const GROW: f32 = 20.0;
/// плитка едет на место; плитка идёт за рукой
const CALM: f32 = 13.0;
const HAND: f32 = 38.0;

/// правка: плитка едет к to и растягивается до его размера
fn glide(ui: &mut Ui, st: &State, key: &'static str, to: R, w: f32) -> R {
    if !st.animations() {
        return to;
    }
    let goal = [to.x, to.y, to.w, to.h].map(|v| v as f32);
    let mut all = st.ctl_anim.moves.borrow_mut();
    let Some(m) = all.iter_mut().find(|m| m.key == key) else {
        all.push(Move { key, at: goal, speed: [0.0; 4], seen: Instant::now() });
        return to;
    };
    // стояла — прошлый кадр был давно: трогается с одного кадра, не прыжком
    let past = m.seen.elapsed().as_secs_f32();
    let dt = if past > 0.05 { 0.008 } else { past } / st.set.anim_speed.max(0.1) / crate::debug::slow();
    for i in 0..4 {
        (m.at[i], m.speed[i]) = spring(m.at[i], m.speed[i], goal[i], w, dt);
    }
    m.seen = Instant::now();
    ui.anim |= m.at != goal;
    let [x, y, w, h] = m.at.map(|v| v.round() as i32);
    R::new(x, y, w, h)
}

/// где плитка сейчас, без шага
fn moved(st: &State, key: &str, to: R) -> R {
    let all = st.ctl_anim.moves.borrow();
    all.iter().find(|m| m.key == key && st.animations()).map_or(to, |m| {
        let [x, y, w, h] = m.at.map(|v| v.round() as i32);
        R::new(x, y, w, h)
    })
}

/// Сетка клеток и место, куда плитка ляжет: проступают, пока её держат
fn net(ui: &mut Ui, st: &State, gx: i32, gy: i32, l: &Layout, spot: Option<R>) {
    let to = f32::from(spot.is_some());
    let k = match st.ctl_anim.net.get().filter(|_| st.animations()) {
        Some((v, at)) => follow(v, to, at, 0.07),
        None => to,
    };
    st.ctl_anim.net.set(Some((k, Instant::now())));
    ui.anim |= k != to;
    if k <= 0.0 {
        st.ctl_anim.moves.borrow_mut().retain(|m| m.key != "@");
        return;
    }
    let t = ui.t;
    let step = l.cell + GAP;
    let all = R::new(gx - GAP / 2, gy - GAP / 2, COLS * step, l.rows * step);
    let line = t.dim.fade(0.7 * k);
    ui.cv.pxbox(all, &BoxStyle::new(CLEAR, line).radius(26));
    for i in 1..COLS {
        ui.cv.fill(R::new(all.x + i * step, all.y, 1, all.h), line);
    }
    for j in 1..l.rows {
        ui.cv.fill(R::new(all.x, all.y + j * step, all.w, 1), line);
    }
    // уходящая подсветка гаснет там, где была
    let spot = spot.map_or_else(|| moved(st, "@", R::new(0, 0, 0, 0)), |s| glide(ui, st, "@", s, 20.0));
    if !spot.empty() {
        blob(ui, spot, 24, t.dim.fade(0.75 * k));
    }
}

/// плитка загорается и гаснет плавно: доля «включено»
fn glow(ui: &mut Ui, st: &State, key: &'static str, on: bool) -> f32 {
    let to = f32::from(on);
    let mut all = st.ctl_anim.glow.borrow_mut();
    let Some(g) = all.iter_mut().find(|g| g.0 == key) else {
        all.push((key, to, Instant::now()));
        return to;
    };
    let k = if st.animations() { follow(g.1, to, g.2, 0.042) } else { to };
    ui.anim |= k != to;
    *g = (key, k, Instant::now());
    k
}

/// Имя, что не влезло, бежит строкой: постоит, проедет до своего повтора и снова стоит. Края
/// тают в цвет плитки base
fn running(ui: &mut Ui, st: &State, r: R, s: &str, c: C, base: C, since: Option<Instant>) {
    const GAP: i32 = 40;
    const SPEED: f32 = 30.0;
    const WAIT: f32 = 1.6;
    let w = ui.f.width(PX, s);
    let Some(since) = since.filter(|_| w > r.w && st.animations()) else {
        ui.cv.text_in(ui.f, PX, r, s, c);
        return;
    };
    let turn = WAIT + (w + GAP) as f32 / SPEED;
    let x = ((since.elapsed().as_secs_f32() % turn - WAIT).max(0.0) * SPEED) as i32;
    ui.anim = true;
    ui.cv.push_clip(r);
    for at in [r.x - x, r.x - x + w + GAP] {
        ui.cv.text_in(ui.f, PX, R::new(at, r.y, w + 2, r.h), s, c);
    }
    const EDGE: i32 = 14;
    for i in 0..EDGE {
        let k = 1.0 - i as f32 / EDGE as f32;
        ui.cv.fill(R::new(r.right() - 1 - i, r.y, 1, r.h), base.fade(k));
        if x > 0 {
            ui.cv.fill(R::new(r.x + i, r.y, 1, r.h), base.fade(k));
        }
    }
    ui.cv.pop_clip();
}

/// где на сетке плитка (угол сетки — gx, gy)
fn tile_rect(gx: i32, gy: i32, cell: i32, t: &(Tile, i32, i32)) -> R {
    let (k, x, y) = t;
    R::new(
        gx + x * (cell + GAP),
        gy + y * (cell + GAP),
        k.w * (cell + GAP) - GAP,
        k.h * (cell + GAP) - GAP,
    )
}

fn grid(ui: &mut Ui, st: &State, gx: i32, gy: i32, l: &Layout) {
    let placed = placed(st).0;
    let edit = st.ctl_edit.as_ref();
    let drag = edit.and_then(|e| e.drag.as_ref());
    if edit.is_some() {
        st.ctl_anim.origin.set((gx + ui.cv.ox, gy + ui.cv.oy, l.cell));
        let spot = drag.and_then(|d| placed.iter().find(|p| p.0.key == d.key));
        let spot = spot.map(|p| {
            let r = tile_rect(gx, gy, l.cell, p);
            R::new(r.x - GAP / 2 + 1, r.y - GAP / 2 + 1, r.w + GAP - 2, r.h + GAP - 2)
        });
        net(ui, st, gx, gy, l, spot);
    }
    // поднятая плитка — поверх остальных и их значков, и ещё немного, пока ложится на место
    if let Some(d) = drag {
        st.ctl_anim.top.set(d.key);
    }
    let lifted = |p: &&(Tile, i32, i32)| edit.is_some() && st.ctl_anim.top.get() == p.0.key;
    let put = |ui: &mut Ui, p: &(Tile, i32, i32)| {
        let to = tile_rect(gx, gy, l.cell, p);
        let r = match drag.filter(|d| d.key == p.0.key) {
            Some(d) => {
                // чуть крупнее и с тенью: видно, что она в руке
                let at = |v: f64, o: i32, g: f64| (v - g).round() as i32 - o;
                let hand = R::new(at(d.ptr.0, ui.cv.ox, d.grab.0) - 3, at(d.ptr.1, ui.cv.oy, d.grab.1) - 3, to.w + 6, to.h + 6);
                let r = glide(ui, st, p.0.key, hand, HAND);
                let rad = l.cell.min(r.h) / 2;
                for (d, a) in [(6, 0.10), (3, 0.16)] {
                    blob(ui, R::new(r.x - d, r.y - d + 5, r.w + 2 * d, r.h + 2 * d), rad + d, C::hex(0x000000).alpha(a));
                }
                r
            }
            None if edit.is_some() => glide(ui, st, p.0.key, to, CALM),
            None => swell(ui, st, p.0.key, to, l.cell),
        };
        let from = ui.zones.len();
        tile(ui, st, r, p.0, l.cell);
        if edit.is_none() {
            return;
        }
        // в правке плитки не нажимаются — только тащатся
        ui.zones.truncate(from);
        // ловит уже на новом месте: иначе едущие соседи менялись бы под рукой туда-обратно
        ui.zone(to, Act::Ctl(CtlAct::Move(p.0.key)), Cur::Grab);
        let there = |a: R, b: R| (a.x, a.y, a.w, a.h) == (b.x, b.y, b.w, b.h);
        if drag.is_none() && there(r, to) && st.ctl_anim.top.get() == p.0.key {
            st.ctl_anim.top.set("");
            ui.anim = true;
        }
    };
    for p in placed.iter().filter(|p| !lifted(p)) {
        put(ui, p);
    }
    if edit.is_none() {
        st.ctl_anim.moves.borrow_mut().retain(|m| m.key == "@panel");
        st.ctl_anim.net.set(None);
        return;
    }
    // «−» и уголки вырастают, когда плитки уже проступили
    let grown = match st.ctl_anim.turned.filter(|_| st.animations()) {
        Some(t) => ((t.elapsed().as_secs_f32() - 0.16) / 0.16).clamp(0.0, 1.0),
        None => 1.0,
    };
    ui.anim |= grown < 1.0;
    let mark = |r: R| {
        let s = (r.w as f32 * grown).round() as i32;
        R::new(r.x + (r.w - s) / 2, r.y + (r.h - s) / 2, s, s)
    };
    // значки правки — последними: они выходят за плитку и должны лежать поверх соседей
    let t = ui.t;
    for p in placed.iter().filter(|p| !lifted(p)) {
        let r = moved(st, p.0.key, tile_rect(gx, gy, l.cell, p));
        let del = R::new(r.x - 4, r.y - 4, 24, 24);
        let c = if ui.hover(del) { t.alert } else { t.text_dim };
        blob(ui, mark(del), 12, c);
        icon_mid(ui, del, "min", (18.0 * grown) as i32, t.bg.alpha(1.0));
        ui.zone(del, Act::Ctl(CtlAct::Del(p.0.key)), Cur::Pointer);
        let sizes = find(p.0.key).map_or(1, |k| k.sizes.len());
        if sizes > 1 {
            let s = R::new(r.right() - 22, r.bottom() - 22, 26, 26);
            let c = if ui.hover(s) { t.text_dim } else { t.dim };
            blob(ui, mark(s), 13, c);
            let last = find(p.0.key).and_then(|k| k.sizes.last()) == Some(&(p.0.w, p.0.h));
            icon_mid(ui, s, if last { "shrink" } else { "grow" }, (18.0 * grown) as i32, t.text_hi);
            ui.zone(s, Act::Ctl(CtlAct::Size(p.0.key)), Cur::Pointer);
        }
    }
    if let Some(p) = placed.iter().find(lifted) {
        put(ui, p);
    }
}

/// подключение не по Wi-Fi, через которое идёт интернет
fn wire(st: &State) -> Option<&crate::net::ActiveNet> {
    st.net.wire(&st.sys.iface, st.sys.mobile)
}

/// горит ли плитка
fn lit(st: &State, key: &str) -> bool {
    match key {
        "wifi" if wire(st).is_some() => true,
        "theme" => !st.set.light,
        "coffee" => st.caffeine.on,
        "rec" => st.record.is_some(),
        k if k.starts_with("plugin/") => crate::plugins::tile_of(st, k).and_then(|t| t.1).is_some_and(|o| o.on),
        k => crate::control::on(st, k),
    }
}

/// главное действие плитки
fn press(key: &'static str) -> Act {
    match key {
        "coffee" => Act::Caffeine,
        "snap" => Act::Ctl(CtlAct::Snap),
        "rec" => Act::Ctl(CtlAct::Rec),
        "profile" => Act::Ctl(CtlAct::NextProfile),
        "calc" | "weather" => page(key),
        "wall" => Act::CtlWall,
        "bt" => Act::Ctl(CtlAct::BtKnob),
        k if k.starts_with("plugin/") => Act::PlugTile(k.into()),
        k => Act::CtlTile(k.into()),
    }
}

/// быстрые настройки плитки
pub(crate) fn sheet_of(key: &str) -> Option<crate::quick::What> {
    use crate::quick::What;
    Some(match key {
        "coffee" => What::Coffee,
        "mic" | "mute" => What::Sound,
        "wifi" => What::Wifi,
        "dnd" => What::Dnd,
        "night" => What::Night,
        "theme" => What::Theme,
        "rec" => What::Rec,
        "calc" => What::Calc,
        "weather" => What::Weather,
        _ => return None,
    })
}

/// раздел настроек плитки, чей значок держат; пустой — внешний редактор сетей
pub(crate) fn settings_of(act: &Act, zone: R, y: f64) -> Option<&'static str> {
    let tab = match act {
        Act::CtlTile(k) => match k.as_str() {
            "wifi" => return Some(""),
            "mic" | "mute" => "sound",
            "dnd" => "notif",
            "night" => "place",
            "theme" => "color",
            "lock" => "system",
            _ => return None,
        },
        Act::Caffeine => "system",
        Act::CtlWall => "wall",
        Act::Ctl(CtlAct::BtKnob | CtlAct::Sheet(true)) => "bt",
        Act::Ctl(CtlAct::Snap | CtlAct::Rec) => "snap",
        Act::CtlVol if on_icon(zone, y) => "sound",
        _ => return None,
    };
    // раздела может не быть в этой сборке — тогда это обычное нажатие
    crate::setnew::has(tab).then_some(tab)
}

/// куда ведёт подпись широкой плитки: к быстрым настройкам, если они у неё есть
fn page(key: &'static str) -> Act {
    match key {
        "bt" => Act::Ctl(CtlAct::Sheet(true)),
        k => sheet_of(k).map_or_else(|| press(k), |w| Act::Ctl(CtlAct::Quick(w, true))),
    }
}

/// Кружок плитки. У сети он выключает Wi-Fi, но интернет не по нему — открывает подключения
fn knob(st: &State, key: &'static str) -> Act {
    match key {
        "wifi" if wire(st).is_some() || st.net.loaded && !st.net.wifi_present => page(key),
        k => press(k),
    }
}

/// подпись под названием
fn note(st: &State, key: &str) -> String {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    match key {
        "wifi" if wire(st).is_some() => wire(st).map_or(String::new(), |n| match n.kind.as_str() {
            // у модема имя подключения — оператор
            crate::net::MOBILE => format!("{} · {}", st.net.kind_name(n), n.name),
            _ => st.net.kind_name(n),
        }),
        "wifi" if !st.net.wifi_on => tr("выключено"),
        "wifi" => st
            .net
            .current_wifi(&st.sys.iface)
            .map_or_else(|| tr("нет сети"), |n| n.name.clone()),
        "bt" if !st.bt.powered => tr("выключено"),
        "bt" => crate::btsheet::current(st).map_or_else(|| tr("не подключено"), |d| crate::btsheet::note(st, d)),
        "snap" | "lock" | "wall" | "calc" => String::new(),
        "weather" => crate::weather::ready(st).map_or_else(|| tr(crate::weather_ui::why(st)), |w| crate::weather::deg(w.temp)),
        "coffee" if st.caffeine.left_note().is_some() => st.caffeine.left_note().unwrap_or_default(),
        "dnd" if crate::caffeine::dnd_left(st.set.dnd, st.set.dnd_until).is_some() => {
            crate::caffeine::dnd_left(true, st.set.dnd_until).map_or(String::new(), crate::caffeine::left_text)
        }
        "rec" => tr(if st.record.is_some() { "идёт" } else { "выключено" }),
        k if k.starts_with("plugin/") => crate::plugins::tile_of(st, k).and_then(|t| t.1).map_or(String::new(), |o| o.text.clone()),
        k => tr(if lit(st, k) { "включено" } else { "выключено" }),
    }
}

fn tile(ui: &mut Ui, st: &State, r: R, k: Tile, cell: i32) {
    let Some(kd) = find(k.key) else { return };
    let t = ui.t;
    let p = pal(ui);
    match k.key {
        "vol" => {
            let a = &st.audio;
            let mark = Mark::Sound(waves(ui, st, st.ctl_touch.filter(|c| !c.bright).map(|c| c.last)));
            let f = flow(ui, st, false, a.volume as f32, a.muted);
            return level(ui, r, mark, f, Act::CtlVol);
        }
        "bright" => {
            let v = st.leds.bright.unwrap_or(0.0);
            let f = flow(ui, st, true, v, false);
            return level(ui, r, Mark::Sun, f, Act::CtlBright);
        }
        "profile" if k.w == 2 => return profile(ui, st, r, "profile", p.tile),
        _ => {}
    }
    let hot = k.key == "rec";
    let (on_c, on_i) = if hot {
        (t.alert, C::hex(0xffffff))
    } else {
        (p.knob, p.knob_ink)
    };
    let hov = ui.hover(r);
    if (k.w, k.h) == (1, 1) {
        let g = glow(ui, st, k.key, lit(st, k.key));
        let c = p.off.lerp(on_c, g);
        let c = if hov { c.lerp(t.dim, 0.25) } else { c };
        blob(ui, r, cell / 2, c);
        icon_mid(ui, r, icon_of(st, kd), cell * 2 / 5, t.text.lerp(on_i, g));
        // маленькая плитка Bluetooth — просто значок: открывает окошко
        let act = if k.key == "bt" { page(k.key) } else { knob(st, k.key) };
        ui.zone(r, act, Cur::Pointer);
        return;
    }
    let dev = if k.key == "bt" { crate::btsheet::current(st) } else { None };
    let on = dev.map_or_else(|| lit(st, k.key), |d| d.connected);
    let base = if on || !t.light { p.tile } else { p.off };
    let base = if hov { base.lerp(t.dim, 0.18) } else { base };
    let rad = if k.h > 1 { 34.min(cell / 2) } else { cell / 2 };
    blob(ui, r, rad, base);
    ui.zone(r, page(k.key), Cur::Pointer);
    ui.zone(knob_rect(r, k, cell), knob(st, k.key), Cur::Pointer);
    let small = px(14);
    if dev.is_none() {
        let g = glow(ui, st, k.key, on);
        let look = Face {
            icon: icon_of(st, kd),
            knob: p.knob_off.lerp(on_c, g),
            ink: t.text.lerp(on_i, g),
            name: name_of(st, kd),
            sub: note(st, k.key),
        };
        return look.draw(ui, st, r, k, cell, base, small, st.ctl_anim.opened);
    }
    // устройства листаются целыми страницами: уходящая и входящая едут вместе, по форме плитки
    let pages = crate::btsheet::strip(ui, st, r.h);
    let shape = (pages.len() > 1 || pages.iter().any(|x| x.1 != 0)).then(|| ui.cv.snap(r));
    ui.cv.push_clip(r);
    // листание цвет не переливает: у каждой страницы он свой
    if shape.is_some() {
        st.ctl_anim.glow.borrow_mut().retain(|g| g.0 != k.key);
    }
    for (d, dy) in pages {
        let g = match shape {
            Some(_) => f32::from(d.connected),
            None => glow(ui, st, k.key, d.connected),
        };
        let look = Face {
            icon: crate::net::bt_icon(&d.icon, &d.name),
            knob: p.knob_off.lerp(p.knob, g),
            ink: t.text.lerp(p.knob_ink, g),
            name: d.name.clone(),
            sub: crate::btsheet::note(st, d),
        };
        let since = crate::btsheet::since(st).or(st.ctl_anim.opened);
        look.draw(ui, st, R::new(r.x, r.y + dy, r.w, r.h), k, cell, base, small, since);
    }
    ui.cv.pop_clip();
    if let Some(s) = shape {
        ui.cv.unsnap_corners(&s, r, rad);
    }
    crate::btsheet::dots(ui, st, r);
}

fn icon_of(st: &State, kd: &Kind) -> &'static str {
    match kd.key {
        "wifi" => match wire(st) {
            Some(n) if n.kind == crate::net::MOBILE => "cell",
            Some(n) if n.kind == crate::net::BT_NET => "bt",
            Some(_) => "lan",
            None => kd.icon,
        },
        "weather" => crate::weather_ui::short(st).0,
        "dnd" if !lit(st, "dnd") => "bell",
        "mic" if !lit(st, "mic") => "micx",
        "mute" if !lit(st, "mute") => "mute",
        "profile" => profile_icon(st.profiles.as_ref().map_or("", |p| p.active())),
        k if k.starts_with("plugin/") => {
            let icon = crate::plugins::tile_of(st, k).map_or("", |(p, o)| o.map(|o| o.icon.as_str()).filter(|i| !i.is_empty()).unwrap_or(&p.icon));
            if hikari_px::glyphs::has_icon(icon) { crate::snapbar::intern(icon) } else { kd.icon }
        }
        _ => kd.icon,
    }
}

fn knob_rect(r: R, k: Tile, cell: i32) -> R {
    let inset = if k.h > 1 { 14 } else { 8 };
    // нажатая плитка раздута: кружок растёт вместе с ней, зазоры вокруг него прежние
    let side = cell - 16 + r.h - (k.h * (cell + GAP) - GAP);
    R::new(r.x + inset, r.y + inset, side, side)
}

/// содержимое широкой плитки: кружок со значком и две подписи
struct Face {
    icon: &'static str,
    knob: C,
    ink: C,
    name: String,
    sub: String,
}

impl Face {
    #[allow(clippy::too_many_arguments)]
    fn draw(self, ui: &mut Ui, st: &State, r: R, k: Tile, cell: i32, base: C, small: crate::font::Face, since: Option<Instant>) {
        let t = ui.t;
        let knob = knob_rect(r, k, cell);
        blob(ui, knob, knob.w / 2, self.knob);
        icon_mid(ui, knob, self.icon, knob.w / 2, self.ink);
        let (nr, sr) = if k.h > 1 {
            let x = r.x + 18;
            let w = r.w - 34;
            (R::new(x, r.bottom() - 54, w, 22), R::new(x, r.bottom() - 32, w, 18))
        } else {
            let x = knob.right() + 10;
            let w = r.right() - 20 - x;
            (R::new(x, r.cy() - 20, w, 20), R::new(x, r.cy() + 1, w, 18))
        };
        // имена сетей и устройств — как есть
        if self.sub.is_empty() {
            let mid = R::new(nr.x, r.cy() - 10, nr.w, 20);
            running(ui, st, mid, &self.name, t.text, base, since);
        } else {
            running(ui, st, nr, &self.name, t.text, base, since);
            ui.cv.text_in(ui.f, small, sr, &self.sub, t.text_dim);
        }
    }
}

/// Ползунок трогают: когда сдвинули в последний раз и держат ли ещё
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    bright: bool,
    last: Instant,
    held: bool,
}

/// нижняя часть ползунка, где значок: нажатие здесь без движения — выключить или вернуть
pub fn on_icon(r: R, y: f64) -> bool {
    y >= (r.bottom() - r.w * 2 / 5 - 32) as f64
}

/// волн от динамика при полной громкости
const WAVES: f32 = 3.0;
/// столько волн в секунду уходит, пока громкость меняют
const WAVE_PACE: f32 = 2.2;
/// столько секунд после последнего сдвига волны ещё идут
const WAVE_TAIL: f32 = 0.35;

/// На какую долю шага волны отошли от динамика. last — когда громкость меняли в последний раз. Её меняют — идут, перестали — доходят до
/// следующего места и встают
pub(crate) fn waves(ui: &mut Ui, st: &State, last: Option<Instant>) -> f32 {
    let now = Instant::now();
    if !st.animations() {
        return 0.0;
    }
    let live = last.is_some_and(|t| now.saturating_duration_since(t).as_secs_f32() < WAVE_TAIL);
    let (at, seen) = st.ctl_waves.get().unwrap_or((0.0, now));
    if !live && at == 0.0 {
        st.ctl_waves.set(None);
        return 0.0;
    }
    let to = at + now.saturating_duration_since(seen).as_secs_f32().min(0.05) * WAVE_PACE;
    let to = if live { to.fract() } else if to >= 1.0 { 0.0 } else { to };
    st.ctl_waves.set(Some((to, now)));
    ui.anim = true;
    to
}

/// заливка ползунка на экране: догоняет настоящую, поэтому и ведётся, и падает плавно
#[derive(Clone, Copy, Debug)]
pub struct Fill {
    v: f32,
    /// доля «выключено»: 0 — обычный значок, 1 — перечёркнутый
    off: f32,
    at: Instant,
    moving: bool,
}

impl Fill {
    fn step(mut self, v: f32, off: f32, held: bool, now: Instant) -> Fill {
        // стояла — прошлый кадр был давно, считаем с одного кадра
        let dt = if self.moving {
            now.saturating_duration_since(self.at).as_secs_f32().min(0.05)
        } else {
            0.012
        };
        // под рукой догоняет быстро, сама (нажали на значок, колесо) едет заметно
        let k = 1.0 - (-dt / if held { 0.04 } else { 0.08 }).exp();
        self.v += (v - self.v) * k;
        self.off += (off - self.off) * k;
        self.moving = (v - self.v).abs() > 0.002 || (off - self.off).abs() > 0.01;
        if !self.moving {
            (self.v, self.off) = (v, off);
        }
        self.at = now;
        self
    }
}

/// где заливка в этом кадре: (высота, доля «выключено»)
fn flow(ui: &mut Ui, st: &State, bright: bool, v: f32, muted: bool) -> (f32, f32) {
    let v = if muted { 0.0 } else { v.clamp(0.0, 1.0) };
    let off = f32::from(muted);
    let mut all = st.ctl_fill.get();
    let slot = &mut all[usize::from(bright)];
    let now = Instant::now();
    let f = match *slot {
        Some(f) if st.animations() => {
            let held = st.ctl_touch.is_some_and(|c| c.bright == bright && c.held);
            f.step(v, off, held, now)
        }
        _ => Fill { v, off, at: now, moving: false },
    };
    *slot = Some(f);
    st.ctl_fill.set(all);
    ui.anim |= f.moving;
    (f.v, f.off)
}

/// на столько градусов поворачиваются лучи солнца от нуля до полной яркости
const SPIN: f32 = 240.0;

/// солнце яркости: лучи крутятся вслед за ползунком, вверх — по часовой. rad — до конца луча
fn sun(ui: &mut Ui, r: R, rad: f32, v: f32, ink: C) {
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    crate::smooth::line(ui, (cx, cy), (cx, cy), rad * 1.08, ink);
    let w = rad * 0.16;
    for i in 0..8 {
        let a = (i as f32 * 45.0 + v * SPIN).to_radians();
        let at = |k: f32| (cx + a.sin() * rad * k, cy - a.cos() * rad * k);
        crate::smooth::line(ui, at(0.79), at(0.92), w, ink);
    }
}

/// насколько видна волна на месте p (0 — ближняя), когда их всего n: рождается у динамика, гаснет за последней
fn wave_seen(p: f32, n: f32) -> f32 {
    (1.0 + p.min(0.0)).powi(2) * ((n - p) * 1.5).clamp(0.0, 1.0)
}

/// Динамик громкости: чем громче, тем больше волн; step — на сколько они отошли, off — доля
/// «выключено» (крестик вместо волн). u — единица рисунка, сам он 24×24
fn speaker(ui: &mut Ui, r: R, u: f32, (v, off): (f32, f32), step: f32, ink: C) {
    let v = v.min(1.0);
    let n = v * WAVES;
    // рисунок по середине вместе с волнами: громче — динамик отъезжает влево
    let right = 12.8 + (10.0 * v).max(8.0 * off);
    let x0 = r.x as f32 + r.w as f32 / 2.0 - (2.2 + right) / 2.0 * u;
    let y0 = r.y as f32 + r.h as f32 / 2.0 - 12.0 * u;
    let at = |x: f32, y: f32| (x0 + x * u, y0 + y * u);
    let body = [(3.0, 9.8), (7.2, 9.8), (11.2, 5.8), (11.2, 18.2), (7.2, 14.2), (3.0, 14.2)].map(|p| at(p.0, p.1));
    crate::smooth::poly(ui, &body, 0.9 * u, ink);
    for i in 0..=WAVES as i32 {
        let p = i as f32 - 1.0 + step;
        let k = wave_seen(p, n);
        if k > 0.0 {
            crate::smooth::arc(ui, at(11.0, 12.0), (4.6 + 3.2 * p) * u, 1.7 * u, 48.0, 84.0, ink.fade(k));
        }
    }
    if off > 0.0 {
        for (a, b) in [((15.0, 9.6), (19.8, 14.4)), ((15.0, 14.4), (19.8, 9.6))] {
            crate::smooth::line(ui, at(a.0, a.1), at(b.0, b.1), 1.7 * u, ink.fade(off));
        }
    }
}

/// живой значок громкости или яркости: внизу ползунка и на OSD
#[derive(Clone, Copy)]
pub(crate) enum Mark {
    /// динамик; число — на сколько отошли волны (waves)
    Sound(f32),
    Sun,
}

impl Mark {
    /// по середине r; side — сторона обычного значка на этом месте
    pub(crate) fn draw(self, ui: &mut Ui, r: R, side: i32, (v, off): (f32, f32), ink: C) {
        match self {
            Mark::Sound(step) => speaker(ui, r, side as f32 * 0.055, (v, off), step, ink),
            Mark::Sun => sun(ui, r, side as f32 * 0.55, v, ink),
        }
    }
}

/// стоячий ползунок: заливка снизу, внизу живой значок.
/// Он двухцветный: на заливке — цвет для неё, выше края заливки — для плитки
fn level(ui: &mut Ui, r: R, mark: Mark, (v, off): (f32, f32), act: Act) {
    let t = ui.t;
    let p = pal(ui);
    let rad = r.w / 2;
    blob(ui, r, rad, p.tile);
    // край заливки не прыгает по пикселям: неполная строка — смесь цветов
    let edge = r.bottom() as f32 - r.h as f32 * v;
    let top = edge.ceil() as i32;
    for (y, h, k) in [(top - 1, 1, top as f32 - edge), (top, r.bottom() - top, 1.0)] {
        if h > 0 && k > 0.0 {
            ui.cv.push_clip(R::new(r.x, y, r.w, h).inter(&r));
            blob(ui, r, rad, p.tile.lerp(p.knob, k));
            ui.cv.pop_clip();
        }
    }
    let is = r.w * 2 / 5;
    let iy = r.bottom() - is - 20;
    let cut = (edge.round() as i32).clamp(r.y, r.bottom());
    let halves = [
        (R::new(r.x, r.y, r.w, cut - r.y), t.text),
        (R::new(r.x, cut, r.w, r.bottom() - cut), p.knob_ink),
    ];
    let ir = R::new(r.x, iy, r.w, is);
    for (half, ink) in halves {
        if half.h <= 0 {
            continue;
        }
        ui.cv.push_clip(half);
        mark.draw(ui, ir, is, (v, off), ink);
        ui.cv.pop_clip();
    }
    ui.zone(r, act, Cur::Grab);
}

/// плитки для образца стиля: ползунок, широкая, круглые включённая и выключенная. Не нажимаются
pub(crate) fn sample(ui: &mut Ui, r: R, on: bool, v: f32) {
    let t = ui.t;
    let p = pal(ui);
    let from = ui.zones.len();
    // ряды панели: клетка 80 и зазор
    let at = |x: i32, y: i32, w: i32| R::new(r.x + x * (CELL + GAP), r.y + y * (CELL + GAP), w * (CELL + GAP) - GAP, CELL);
    level(ui, R::new(r.x, r.y, CELL, 2 * CELL + GAP), Mark::Sound(0.0), (v, 0.0), Act::Block);
    for (y, on) in [(0, on), (1, !on)] {
        let w = at(1, y, 2);
        blob(ui, w, CELL / 2, if on || !t.light { p.tile } else { p.off });
        let k = R::new(w.x + 8, w.y + 8, CELL - 16, CELL - 16);
        blob(ui, k, k.w / 2, if on { p.knob } else { p.knob_off });
        icon_mid(ui, k, "coffee", 32, if on { p.knob_ink } else { t.text });
        let x = k.right() + 10;
        ui.text_in(PX, R::new(x, w.cy() - 20, w.right() - 16 - x, 20), "кофеин", t.text);
        ui.text_in(px(14), R::new(x, w.cy() + 1, w.right() - 16 - x, 18), if on { "включено" } else { "выключено" }, t.text_dim);
        let s = at(3, y, 1);
        if s.right() <= r.right() {
            blob(ui, s, CELL / 2, if on { p.knob } else { p.off });
            icon_mid(ui, s, "moon", 32, if on { p.knob_ink } else { t.text });
        }
    }
    ui.zones.truncate(from);
}

fn profile_icon(id: &str) -> &'static str {
    match id {
        "power-saver" => "leaf",
        "performance" => "gauge",
        _ => "balance",
    }
}

/// питание: выбранный режим — кружок со значком, остальные — точки на своих местах
/// режимы питания значками; key — чья это заливка: ряд бывает и на плитке, и в окошке батареи
pub(crate) fn profile(ui: &mut Ui, st: &State, r: R, key: &str, back: C) {
    let t = ui.t;
    let p = pal(ui);
    blob(ui, r, r.h / 2, back);
    let Some(ps) = &st.profiles else { return };
    let ids = ps.ids();
    let ks = r.h - 10;
    let n = ids.len().max(1) as i32;
    // середины мест: крайние кружки касаются закруглений плитки
    let (a, z) = (r.x + 5 + ks / 2, r.right() - 5 - ks / 2);
    let mid = |i: i32| if n > 1 { a + (z - a) * i / (n - 1) } else { (a + z) / 2 };
    let spans: Vec<(i32, i32)> = (0..n).map(|i| (mid(i) - ks / 2, mid(i) + ks / 2)).collect();
    let now = ids.iter().position(|id| *id == ps.active());
    for i in 0..ids.len() as i32 {
        blob(ui, R::new(mid(i) - 4, r.cy() - 4, 8, 8), 4, t.text_faint);
    }
    // кружок перетекает к новому режиму, значки открываются под его краем
    if let Some((lo, hi)) = crate::glide::band(ui, st, key, r.x, &spans, now) {
        let k = R::new(lo, r.y + 5, hi - lo, ks);
        blob(ui, k, ks / 2, p.knob);
        ui.cv.push_clip(k);
        for (i, id) in ids.iter().enumerate() {
            let c = R::new(mid(i as i32) - ks / 2, k.y, ks, ks);
            // соседний значок краем не выглядывает: проступает, когда накрыт больше чем наполовину
            let over = (c.right().min(hi) - c.x.max(lo)).max(0) as f32 / ks as f32;
            let seen = ((over - 0.5) * 2.0).clamp(0.0, 1.0);
            if seen > 0.0 {
                icon_mid(ui, c, profile_icon(id), ks / 2, p.knob_ink.fade(seen));
            }
        }
        ui.cv.pop_clip();
    }
    let w = r.w / n;
    let cells: Vec<(R, Act)> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (R::new(r.x + i as i32 * w, r.y, w, r.h), Act::PowerProfile(id)))
        .collect();
    for (z, act) in &cells {
        ui.zone(*z, act.clone(), Cur::Pointer);
    }
    crate::glide::drags(ui, st, key, &cells);
}

fn gallery(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let list = spare(st);
    let hint = if list.is_empty() {
        "все плитки уже на панели"
    } else {
        "нажми, чтобы добавить"
    };
    ui.text_center(PX, R::new(r.x, r.y, r.w, 32), hint, t.text_dim);
    let cw = r.w / COLS;
    for (i, k) in list.iter().enumerate() {
        let (c, row) = (i as i32 % COLS, i as i32 / COLS);
        let b = R::new(r.x + c * cw, r.y + 44 + row * GAL_ROW, cw, GAL_ROW - 6);
        let ks = 60;
        let knob = R::new(b.x + (cw - ks) / 2, b.y, ks, ks);
        let hov = ui.hover(b);
        blob(ui, knob, ks / 2, if hov { t.dim } else { t.surface_hi });
        icon_mid(ui, knob, icon_of(st, k), 28, t.text_hi);
        let name = name_of(st, k);
        ui.cv.text_center(ui.f, px(14), R::new(b.x, b.y + ks + 6, cw, 20), &name, t.text);
        ui.zone(b, Act::Ctl(CtlAct::Add(k.key)), Cur::Pointer);
    }
}

/// яркость по нажатию на солнце: (новая, что запомнить). Первое — в минимум, второе — назад;
/// запоминать нечего, а уже темно — до половины, чтобы экран можно было вернуть
fn dim(now: f32, saved: Option<f32>) -> (f32, Option<f32>) {
    match saved {
        Some(v) => (v, None),
        None if now <= LOWEST => (0.5, None),
        None => (LOWEST, Some(now)),
    }
}
const LOWEST: f32 = 0.01;

impl App {
    /// ползунок сдвинули (мышью или колесом): оживить значок
    pub(crate) fn ctl_touched(&mut self, bright: bool) {
        let now = Instant::now();
        let held = self
            .press
            .as_ref()
            .is_some_and(|p| matches!(p.act, Act::CtlVol | Act::CtlBright));
        self.st.ctl_touch = Some(Touch { bright, last: now, held });
    }

    /// отпустили ползунок
    pub(crate) fn ctl_released(&mut self) {
        if let Some(c) = &mut self.st.ctl_touch {
            (c.held, c.last) = (false, Instant::now());
        }
        self.dirty(&SKind::Popup);
    }

    /// нажали на значок ползунка: выключить, ещё раз — вернуть как было
    pub(crate) fn ctl_icon(&mut self, bright: bool) {
        if bright {
            let (v, keep) = dim(self.st.leds.bright.unwrap_or(0.5), self.st.ctl_dim);
            self.ctl_brightness(v);
            self.st.ctl_dim = keep;
        } else {
            // громкость система помнит сама: глушение её не меняет
            self.st.audio.muted = !self.st.audio.muted;
            crate::audio::toggle_mute();
        }
        self.st.ctl_touch = None;
        self.dirty(&SKind::Popup);
    }

    pub fn ctl_act(&mut self, a: CtlAct) {
        if matches!(a, CtlAct::Edit | CtlAct::Save | CtlAct::Gallery(_) | CtlAct::Add(_)) {
            self.st.ctl_anim.turned = Some(Instant::now());
        }
        match a {
            CtlAct::Edit => {
                let list = parse(&self.st.set.ctl_tiles);
                self.st.ctl_edit = Some(Edit::new(&self.st, list));
            }
            CtlAct::Save => {
                if let Some(e) = self.st.ctl_edit.take() {
                    self.st.set.ctl_tiles = format(&e.tiles);
                    self.settings_changed();
                }
            }
            CtlAct::Close => return self.close_popup(),
            CtlAct::Sheet(on) => self.bt_sheet(on),
            CtlAct::BtKnob => self.bt_knob(),
            CtlAct::Quick(what, on) => self.quick_sheet(what, on),
            CtlAct::Slide(_) | CtlAct::OsdPlace => return,
            CtlAct::Coffee(mins) => return self.caffeine_for(mins),
            CtlAct::Tab(tab) => {
                self.close_popup();
                return self.open_settings_tab(tab);
            }
            CtlAct::Show(k) => {
                let l = &mut self.st.set.shade_show;
                match l.iter().position(|x| x == k) {
                    Some(i) => {
                        l.remove(i);
                    }
                    None => l.push(k.into()),
                }
                return self.settings_changed();
            }
            CtlAct::Load(k) => {
                let l = &mut self.st.set.load_show;
                match l.iter().position(|x| x == k) {
                    Some(i) => {
                        l.remove(i);
                    }
                    None => l.push(k.into()),
                }
                return self.settings_changed();
            }
            CtlAct::Hours(h) => {
                let p = &mut self.st.pop.hours;
                *p = if *p == Some(h) { None } else { Some(h) };
            }
            CtlAct::Track => self.screen_time_switch(true),
            CtlAct::Fan(cell) => self.st.fan.apply(cell as usize),
            CtlAct::DndFor(mins) => return self.dnd_for(mins),
            CtlAct::Warm(k) => {
                self.st.set.night_temp = k;
                self.settings_changed();
                self.night_sync();
            }
            CtlAct::Snap => {
                self.drop_popup();
                #[cfg(feature = "snap")]
                self.snap_ipc("");
                return;
            }
            CtlAct::Rec => {
                if self.st.record.is_some() {
                    self.record_stop(false);
                } else {
                    return self.record_pick();
                }
            }
            CtlAct::RecFps(fps) => {
                self.st.set.record_settings.fps = fps;
                self.settings_changed();
            }
            CtlAct::RecFormat(f) => {
                self.st.set.record_settings.format = f;
                self.settings_changed();
            }
            CtlAct::RecStart => return self.record_pick(),
            CtlAct::NextProfile => {
                let next = self.st.profiles.as_ref().and_then(|p| {
                    let ids = p.ids();
                    let i = ids.iter().position(|x| *x == p.active())?;
                    Some(ids[(i + 1) % ids.len()])
                });
                if let Some(id) = next {
                    self.power_profiles(Some(id));
                }
            }
            CtlAct::Reset => {
                // плитки того, чего у машины нет, мест не занимают
                let fresh = Edit::new(&self.st, parse(&default_tiles()));
                if let Some(e) = &mut self.st.ctl_edit {
                    e.tiles = fresh.tiles;
                }
            }
            _ => {
                if let Some(e) = &mut self.st.ctl_edit {
                    e.change(a);
                }
            }
        }
        self.resize_popup();
        self.dirty(&SKind::Popup);
    }

    /// тащат плитку: ложится в ближайшую клетку, кому мешает — уходит ниже. press — где взялись
    pub(crate) fn ctl_tile_drag(&mut self, key: &'static str, press: (f64, f64), x: f64, y: f64) {
        let (gx, gy, cell) = self.st.ctl_anim.origin.get();
        let Some(e) = &mut self.st.ctl_edit else { return };
        let step = (cell + GAP).max(1);
        if e.drag.as_ref().is_none_or(|d| d.key != key) {
            let Some((cx, cy)) = e.at(key).and_then(|i| e.tiles[i].at) else { return };
            let corner = ((gx + cx * step) as f64, (gy + cy * step) as f64);
            e.drag = Some(Drag {
                key,
                grab: (press.0 - corner.0, press.1 - corner.1),
                ptr: (x, y),
                base: e.tiles.clone(),
            });
        }
        let Some(d) = &mut e.drag else { return };
        d.ptr = (x, y);
        let near = |v: f64, o: i32| ((v - o as f64) / step as f64).round() as i32;
        let to = (near(x - d.grab.0, gx), near(y - d.grab.1, gy));
        e.put(key, to);
        self.dirty(&SKind::Popup);
    }

    pub(crate) fn ctl_tile_drop(&mut self) {
        if let Some(e) = &mut self.st.ctl_edit {
            e.drag = None;
            e.rows = e.rows.max((rows_of(&e.tiles) + 1).min(e.most));
        }
        self.resize_popup();
        self.dirty(&SKind::Popup);
    }
}

impl Edit {
    /// места плиток становятся явными: дальше их двигают по клеткам
    fn new(st: &State, list: Vec<Tile>) -> Edit {
        let (have, none): (Vec<Tile>, Vec<Tile>) = list.into_iter().partition(|t| available(st, t.key));
        let (placed, used) = pack(&have);
        let mut tiles: Vec<Tile> = placed.into_iter().map(|(t, x, y)| Tile { at: Some((x, y)), ..t }).collect();
        // чего у машины сейчас нет, встанет само, когда появится
        tiles.extend(none.into_iter().map(|t| Tile { at: None, ..t }));
        let most = most_rows(st).max(used);
        Edit { tiles, gallery: false, drag: None, rows: (used + 1).min(most), most }
    }

    fn at(&self, key: &str) -> Option<usize> {
        self.tiles.iter().position(|t| t.key == key)
    }

    /// поставить в клетку; не помещается на экран — остаётся как было
    fn put(&mut self, key: &str, to: (i32, i32)) {
        let base = self.drag.as_ref().map_or(&self.tiles, |d| &d.base);
        let h = base.iter().find(|t| t.key == key).map_or(1, |t| t.h);
        let low = self.rows.max(rows_of(base));
        let next = settle(base, key, (to.0, to.1.clamp(0, (low - h).max(0))));
        if rows_of(&next) <= self.most {
            self.rows = self.rows.max(rows_of(&next));
            self.tiles = next;
        }
    }

    fn change(&mut self, a: CtlAct) {
        match a {
            CtlAct::Gallery(on) => self.gallery = on,
            CtlAct::Del(k) => self.tiles.retain(|t| t.key != k),
            CtlAct::Add(k) => {
                if let (None, Some(kd)) = (self.at(k), find(k)) {
                    let (w, h) = kd.sizes[0];
                    let mut all: Vec<Tile> = self.tiles.iter().copied().filter(|t| t.at.is_some()).collect();
                    all.push(Tile { key: kd.key, w, h, at: None });
                    let spot = pack(&all).0.last().map(|p| (p.1, p.2));
                    self.tiles.push(Tile { key: kd.key, w, h, at: spot });
                }
                self.gallery = false;
            }
            CtlAct::Size(k) => {
                if let (Some(i), Some(kd)) = (self.at(k), find(k)) {
                    let was = self.tiles.clone();
                    let t = &mut self.tiles[i];
                    let n = kd.sizes.iter().position(|s| *s == (t.w, t.h)).unwrap_or(0);
                    (t.w, t.h) = kd.sizes[(n + 1) % kd.sizes.len()];
                    // у правого края растёт влево, соседи расступаются
                    let at = t.at.unwrap_or((0, 0));
                    let next = settle(&self.tiles, k, at);
                    self.tiles = if rows_of(&next) <= self.most { next } else { was };
                }
            }
            _ => {}
        }
        self.rows = self.rows.max((rows_of(&self.tiles) + 1).min(self.most));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{config::Settings, font::Fonts, gfx::Canvas, wm::Wm};

    fn state() -> State {
        let mut st = State::new(Settings::default(), Wm::default());
        st.net.wifi_present = true;
        st.net.wifi_on = true;
        st.bt.present = true;
        st.bt.powered = true;
        st.leds.bright = Some(0.72);
        st.audio.volume = 0.45;
        st.media.title = "Back in the Game".into();
        st.media.artist = "Solar Fields".into();
        st
    }

    pub(crate) fn paint(st: &State, name: &str) -> Vec<(Act, R)> {
        paint_moving(st, name).0
    }

    /// зоны и просит ли панель следующий кадр
    pub(crate) fn paint_moving(st: &State, name: &str) -> (Vec<(Act, R)>, bool) {
        let (w, h) = size(st);
        let mut f = Fonts::new();
        let mut icons = crate::icons::Icons::new("hicolor");
        let mut buf = vec![0; (w * h) as usize];
        let mut ui = Ui {
            cv: Canvas::new(&mut buf, w, h),
            f: &mut f,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        draw(&mut ui, st, w, h);
        let moving = ui.anim;
        let z = ui.zones.into_iter().map(|z| (z.act, z.r)).collect();
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                let p = buf[(y as i32 * w + x as i32) as usize];
                image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
            });
            img.save(format!("{dir}/ctl-{name}.png")).unwrap();
        }
        (z, moving)
    }

    #[test]
    fn louder_means_more_waves_and_they_are_born_at_the_speaker() {
        let count = |v: f32| (0..3).filter(|i| wave_seen(*i as f32, v * WAVES) > 0.9).count();
        assert_eq!([0.0, 0.3, 0.6, 1.0].map(count), [0, 1, 2, 3]);
        assert_eq!(wave_seen(-1.0, 3.0), 0.0);
        assert_eq!(wave_seen(3.0, 3.0), 0.0);
        // шаг кончился — вид тот же, с какого начался: волны идут без скачка
        for p in [0.0, 1.0, 2.0] {
            assert!((wave_seen(p - 0.001, 3.0) - wave_seen(p, 3.0)).abs() < 0.01);
        }
    }

    #[test]
    fn sun_dims_and_brings_the_old_brightness_back() {
        let (v, keep) = dim(0.72, None);
        assert_eq!((v, keep), (LOWEST, Some(0.72)));
        assert_eq!(dim(v, keep), (0.72, None));
        assert_eq!(dim(LOWEST, None), (0.5, None));
        let r = R::new(10, 20, 80, 172);
        assert!(on_icon(r, 180.0) && !on_icon(r, 100.0));
    }

    /// плитка Wi-Fi пропадает, только когда система ответила, что его нет
    #[test]
    fn wifi_tile_waits_for_the_answer() {
        let mut st = state();
        let there = |st: &State| tiles(st).iter().any(|t| t.key == "wifi");
        st.net = Default::default();
        assert!(there(&st), "ещё не спросили");
        st.net.loaded = true;
        assert!(!there(&st), "Wi-Fi нет");
        st.net.wifi_present = true;
        assert!(there(&st));
        (st.net.wifi_on, st.media.title) = (true, String::new());
        paint(&st, "first-low");
        // то же, но Wi-Fi сверху
        st.set.ctl_tiles = std::iter::once("wifi:2x1@0,0".to_string())
            .chain(["bt:2x2@0,1", "mic:1x1@2,0", "bright:1x2@3,0", "vol:1x2@2,1", "dnd:1x1@3,2", "profile:2x1@0,3", "night:1x1@2,3",
                "theme:1x1@3,3", "coffee:2x1@0,4", "snap:1x1@2,4", "rec:1x1@3,4", "wall:1x1@0,5"].map(String::from))
            .collect();
        paint(&st, "first-top");
    }

    /// плитки без своих мест: встают сами
    fn loose() -> Vec<String> {
        ["wifi:2x1", "bt:2x2", "mic:1x1", "bright:1x2", "vol:1x2", "profile:2x1", "dnd:1x1", "night:1x1",
            "theme:1x1", "coffee:2x1", "snap:1x1", "rec:1x1"].map(String::from).to_vec()
    }

    #[test]
    fn first_run_keeps_every_tile_in_its_place() {
        let list = parse(&default_tiles());
        assert_eq!(list.len(), DEFAULT.len());
        let (p, _) = pack(&list);
        assert_eq!(p.len(), DEFAULT.len());
        for (t, x, y, ..) in &p {
            assert!(t.at.is_none_or(|at| at == (*x, *y)), "{}", t.key);
        }
    }

    #[test]
    fn loose_tiles_fill_the_grid_by_themselves() {
        let (p, rows) = pack(&parse(&loose()));
        assert_eq!(rows, 5);
        let at = |k: &str| p.iter().find(|t| t.0.key == k).map(|t| (t.1, t.2)).unwrap();
        for (k, pos) in [
            ("wifi", (0, 0)), ("bt", (2, 0)), ("mic", (0, 1)), ("bright", (1, 1)), ("vol", (0, 2)),
            ("profile", (2, 2)), ("dnd", (1, 3)), ("night", (2, 3)), ("theme", (3, 3)),
            ("coffee", (0, 4)), ("snap", (2, 4)), ("rec", (3, 4)),
        ] {
            assert_eq!(at(k), pos, "{k}");
        }
    }

    #[test]
    fn empty_rows_take_no_place() {
        let mut st = state();
        st.media.title.clear();
        st.set.ctl_tiles = ["mic:1x1@0,1", "vol:1x2@3,3", "dnd:1x1@0,6"].map(String::from).to_vec();
        let (p, rows) = placed(&st);
        assert_eq!(p.iter().map(|t| (t.0.key, t.1, t.2)).collect::<Vec<_>>(), [("mic", 0, 0), ("vol", 1, 1), ("dnd", 0, 3)]);
        st.sys.bat = None;
        assert_eq!((rows, goal(&st).1), ((2, 4), 2 * PAD + HEAD + GAP + grid_h(CELL, 4)));
        paint(&st, "squeezed");
        // в правке ряды на своих местах: в пустой можно поставить плитку
        st.ctl_edit = Some(Edit::new(&st, parse(&st.set.ctl_tiles)));
        assert_eq!((placed(&st).1, goal(&st).0), ((COLS, 7), FULL));
    }

    #[test]
    fn empty_columns_make_the_panel_narrower() {
        let list = [
            (1, vec!["mic:1x1@2,0", "dnd:1x1@2,1"]),
            (2, vec!["wifi:2x1@0,0", "mic:1x1@0,1", "vol:1x2@1,2"]),
            (3, vec!["wifi:2x1@0,0", "vol:1x2@3,0", "mic:1x1@0,1", "calc:1x1@1,1"]),
        ];
        let mut last = 0;
        for (cols, keys) in list {
            let mut st = state();
            st.set.ctl_tiles = keys.iter().map(|s| s.to_string()).collect();
            st.sys.bat = Some(crate::sys::Bat { pct: 100, ..Default::default() });
            assert_eq!(placed(&st).1.0, cols);
            for (n, music) in [("", true), ("-quiet", false)] {
                if !music {
                    st.media.title.clear();
                }
                let (w, h) = size(&st);
                let z = paint(&st, &format!("cols-{cols}{n}"));
                assert!(z.iter().all(|(_, r)| r.x >= 0 && r.right() <= w && r.bottom() <= h), "{cols}");
                // кнопки шапки и батарея друг на друга не заходят
                let head: Vec<R> = z.iter().filter(|x| matches!(&x.0, Act::CtlSettings | Act::Ctl(CtlAct::Edit | CtlAct::Quick(crate::quick::What::Battery, _)))
                    || matches!(&x.0, Act::CtlTile(k) if k == "lock" || k == "power")).map(|x| x.1).collect();
                assert_eq!(head.len(), 5);
                for (i, a) in head.iter().enumerate() {
                    assert!(head[i + 1..].iter().all(|b| a.inter(b).empty()), "{cols} {a:?}");
                }
            }
            let w = goal(&st).0;
            assert!(w > last && w < FULL, "{w}");
            last = if cols == 1 { w - 1 } else { w };
            // окошку поверх нужна полная ширина
            crate::quick::tests::opened(&mut st, crate::quick::What::Calc);
            assert_eq!(goal(&st).0, FULL);
            paint(&st, &format!("cols-{cols}-sheet"));
        }
    }

    /// У нижнего бара: поверхность прежняя, низ панели и плитки стоят, верх плавно едет к окошку
    #[test]
    fn low_panel_grows_up_and_its_tiles_stand_still() {
        let mut st = state();
        st.media.title.clear();
        st.set.bar_pos = "bottom".into();
        st.ctl_room = 900;
        st.set.ctl_tiles = ["mic:1x1@0,0", "calc:1x1@1,0", "dnd:1x1@2,0"].map(String::from).to_vec();
        st.ctl_anim.opened = Some(Instant::now() - std::time::Duration::from_secs(5));
        st.ctl_anim.mid = 9999;
        let before = size(&st);
        let tile = |z: &[(Act, R)]| z.iter().find(|x| x.0 == Act::CtlTile("mic".into())).map(|x| x.1);
        let stood = tile(&paint(&st, "low-0"));
        let mut last = st.ctl_shade.get();
        // нажимается там, где нарисована: внизу поверхности, внутри панели
        assert!(stood.is_some_and(|r| r.h == CELL && r.y > last.y && r.bottom() < 900) && before.1 == 900, "{stood:?}");
        assert_eq!(last.bottom(), 900);
        crate::quick::tests::opened(&mut st, crate::quick::What::Calc);
        assert_eq!(size(&st), before);
        for i in 0..120 {
            let (z, moving) = paint_moving(&st, &format!("low-{}", if i == 8 { 1 } else { 2 }));
            let r = st.ctl_shade.get();
            assert!(r.h >= last.h && r.h - last.h < 120 && r.bottom() == 900, "{last:?} {r:?}");
            assert_eq!(tile(&z), stood);
            last = r;
            if !moving {
                assert!(z.iter().any(|x| x.0 == Act::CalcKey("=") && x.1.h > 40), "кнопки окошка");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        assert_eq!(last.h, goal(&st).1);
        // закрыли — плитки снова под рукой
        crate::quick::tests::closed(&mut st, crate::quick::What::Calc);
        for _ in 0..120 {
            let (z, moving) = paint_moving(&st, "low-back");
            if !moving {
                assert_eq!(tile(&z), stood);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }

    /// Окошко открылось: поверхность не меняется, панель растёт в ней влево, правый край стоит
    #[test]
    fn narrow_panel_grows_smoothly_under_a_sheet() {
        let mut st = state();
        st.media.title.clear();
        st.ctl_room = 900;
        st.set.ctl_tiles = ["wifi:2x1@0,0", "mic:1x1@0,1", "calc:1x1@1,1"].map(String::from).to_vec();
        st.ctl_anim.opened = Some(Instant::now() - std::time::Duration::from_secs(5));
        st.ctl_anim.mid = 9999;
        let before = size(&st);
        paint(&st, "grow-0");
        let narrow = st.ctl_shade.get();
        assert_eq!((before.0, narrow.right()), (FULL, FULL));
        crate::quick::tests::opened(&mut st, crate::quick::What::Calc);
        let (mut last, mut steps, mut shot) = (narrow, 0, 1);
        for i in 0..120 {
            let (_, moving) = paint_moving(&st, &format!("grow-{shot}"));
            if i % 5 == 0 && shot < 5 {
                shot += 1;
            }
            let r = st.ctl_shade.get();
            assert!(r.w >= last.w && r.h >= last.h && r.w - last.w < 80 && r.right() == FULL, "{last:?} {r:?}");
            steps += i32::from(r.w > last.w);
            last = r;
            if !moving {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        assert!(steps > 5, "{steps}");
        assert_eq!((last.w, last.h), goal(&st));
        // закрыли — поверхность прежняя, панель едет обратно
        let tall = size(&st);
        crate::quick::tests::closed(&mut st, crate::quick::What::Calc);
        assert_eq!(size(&st), tall);
        for _ in 0..120 {
            if !paint_moving(&st, "grow-back").1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        assert_eq!(st.ctl_shade.get(), narrow);
    }

    #[test]
    fn mobile_and_cable_are_shown_in_the_network_tile() {
        use crate::net::{ActiveNet, CABLE, MOBILE};
        let net = |kind: &str, name: &str, device: &str| ActiveNet {
            name: name.into(), kind: kind.into(), device: device.into(), uuid: String::new(), path: String::new(),
        };
        let mut st = state();
        st.set.ctl_tiles = ["wifi:2x1@0,0", "calc:1x1@2,0", "mic:1x1@3,0"].map(String::from).to_vec();
        (st.net.loaded, st.net.wifi_present, st.net.wifi_on) = (true, false, false);
        assert!(!available(&st, "wifi"));
        st.net.active = vec![net(MOBILE, "Operator", "cdc-wdm0")];
        st.net.tech = "LTE".into();
        (st.sys.iface, st.sys.mobile, st.sys.online, st.sys.wifi) = ("wwan0".into(), true, true, false);
        assert_eq!((note(&st, "wifi").as_str(), lit(&st, "wifi")), ("LTE · Operator", true));
        assert_eq!((icon_of(&st, find("wifi").unwrap()), crate::status::net_icon(&st)), ("cell", "cell"));
        let z = paint(&st, "net-lte");
        assert!(!z.iter().any(|x| x.0 == Act::CtlTile("wifi".into())), "Wi-Fi нет, выключать нечего");
        crate::quick::tests::opened(&mut st, crate::quick::What::Wifi);
        paint(&st, "net-lte-sheet");
        // Wi-Fi подключён, а интернет по кабелю — на плитке кабель; наоборот — Wi-Fi
        (st.net.wifi_present, st.net.wifi_on, st.sys.mobile) = (true, true, false);
        st.net.active = vec![net("wi-fi", "Home", "wlan0"), net(CABLE, "Wired", "eth0")];
        st.sys.iface = "eth0".into();
        assert_eq!(st.net.wire("eth0", false).map(|n| n.name.as_str()), Some("Wired"));
        assert!(st.net.wire("wlan0", false).is_none());
        paint(&st, "net-cable-sheet");
    }

    #[test]
    fn broken_settings_never_break_the_grid() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let t = parse(&s(&["wifi:9x9", "nope:1x1", "wifi:1x1", "vol", "bt:2x2x", "mic:-1x0"]));
        assert_eq!(format(&t), ["wifi:1x1", "vol:1x2", "bt:1x1", "mic:1x1"]);
        assert_eq!(pack(&[]).1, 0);
    }

    #[test]
    fn editing_changes_nothing_until_saved_and_every_tile_has_its_handles() {
        let mut st = state();
        st.set.ctl_tiles = loose();
        let before = st.set.ctl_tiles.clone();
        let mut e = Edit::new(&st, parse(&before));
        e.change(CtlAct::Del("mic"));
        e.change(CtlAct::Size("wifi"));
        e.put("rec", (0, 1));
        let at = |e: &Edit, k: &str| e.at(k).and_then(|i| e.tiles[i].at);
        assert_eq!((at(&e, "rec"), at(&e, "wifi")), (Some((0, 1)), Some((0, 0))));
        assert_eq!(e.tiles[e.at("wifi").unwrap()].w, 1);
        e.change(CtlAct::Add("lock"));
        e.change(CtlAct::Add("lock"));
        assert_eq!(e.tiles.iter().filter(|t| t.key == "lock").count(), 1);
        st.ctl_edit = Some(e);
        assert_eq!(st.set.ctl_tiles, before);
        let z = paint(&st, "edit");
        for t in tiles(&st) {
            assert!(z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Move(t.key))));
            assert!(z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Del(t.key))));
        }
        // в правке случайное нажатие ничего не переключит
        assert!(!z.iter().any(|x| matches!(x.0, Act::CtlTile(_) | Act::CtlVol | Act::Caffeine)));
        st.ctl_edit.as_mut().unwrap().change(CtlAct::Gallery(true));
        let z = paint(&st, "gallery");
        assert!(z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Add("mic"))));
        assert!(!z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Add("lock"))));
    }

    #[test]
    fn dragged_tile_pushes_neighbours_down_and_they_come_back() {
        let st = state();
        let mut e = Edit::new(&st, parse(&loose()));
        let start = e.tiles.clone();
        let at = |e: &Edit, k: &str| e.tiles[e.at(k).unwrap()].at.unwrap();
        e.drag = Some(Drag { key: "vol", grab: (0.0, 0.0), ptr: (0.0, 0.0), base: start.clone() });
        // встаёт поверх яркости: та и всё под ней уходят ниже, соседние столбцы стоят
        e.put("vol", (1, 1));
        assert_eq!((at(&e, "vol"), at(&e, "bright")), ((1, 1), (1, 3)));
        assert_eq!((at(&e, "bt"), at(&e, "mic"), at(&e, "night")), ((2, 0), (0, 1), (3, 2)));
        // никто ни на ком не стоит
        for _ in 0..2 {
            let mut busy = Busy::default();
            for t in e.tiles.iter().filter(|t| t.at.is_some()) {
                let (x, y) = t.at.unwrap();
                assert!(busy.free(t, x, y), "{}", t.key);
                busy.take(t, x, y);
            }
            // унесли обратно — все вернулись
            e.put("vol", (0, 2));
        }
        assert_eq!(e.tiles, start);
        // можно оставить с пустотой вокруг, и настройки это помнят
        e.put("rec", (1, 5));
        assert_eq!(at(&e, "rec"), (1, 5));
        let saved = format(&e.tiles);
        assert!(saved.contains(&"rec:1x1@1,5".to_string()), "{saved:?}");
        assert_eq!(parse(&saved), e.tiles);
        let (p, rows) = pack(&parse(&saved));
        assert_eq!(rows, 6);
        assert!(p.iter().any(|t| (t.0.key, t.1, t.2) == ("rec", 1, 5)));
        // за край не вынести
        e.put("rec", (9, 99));
        assert_eq!(at(&e, "rec").0, 3);
        assert!(rows_of(&e.tiles) <= e.most);
    }

    #[test]
    fn spring_is_soft_and_keeps_its_speed() {
        let (mut v, mut s, mut frames, mut top) = (0.0f32, 0.0f32, 0, 0.0f32);
        let mut last = 0.0;
        while v != 100.0 {
            let was = s;
            (v, s) = spring(v, s, 100.0, CALM, 0.0083);
            assert!(v >= last - 0.01 && v <= 100.0, "без перелёта: {v}");
            // скорость меняется плавно, без рывка в первом кадре
            assert!((s - was).abs() < 160.0, "{was} {s}");
            (last, top, frames) = (v, top.max(s), frames + 1);
            assert!(frames < 200);
        }
        assert!((45..110).contains(&frames), "{frames} кадров по 8 мс");
        assert!(top < 520.0);
    }

    #[test]
    fn lifted_tile_shows_the_net_and_the_spot() {
        let mut st = state();
        let list = parse(&loose());
        st.ctl_edit = Some(Edit::new(&st, list));
        paint(&st, "edit-still");
        let e = st.ctl_edit.as_mut().unwrap();
        e.drag = Some(Drag { key: "vol", grab: (30.0, 60.0), ptr: (215.0, 300.0), base: e.tiles.clone() });
        e.put("vol", (1, 1));
        assert!(paint_moving(&st, "edit-drag").1);
        for _ in 0..60 {
            std::thread::sleep(std::time::Duration::from_millis(12));
            paint(&st, "edit-drag");
        }
        assert!(!paint_moving(&st, "edit-drag").1, "успокоилось");
        st.ctl_edit.as_mut().unwrap().drag = None;
        assert!(paint_moving(&st, "edit-drop").1);
    }

    #[test]
    fn everything_stays_inside_at_any_screen_height() {
        for (room, light) in [(1000, false), (1000, true), (760, false), (560, false)] {
            let mut st = state();
            st.ctl_room = room;
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let (w, h) = size(&st);
            assert!(h <= room, "{h} > {room}");
            let z = paint(&st, &format!("{room}-{}", if light { "light" } else { "dark" }));
            for (a, r) in &z {
                assert!(r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h, "{a:?} {r:?}");
            }
            assert!(z.iter().any(|x| x.0 == Act::CtlVol));
        }
        let mut st = state();
        let now = Instant::now();
        for (v, step) in [(0.0, 0.0), (0.25, 0.0), (0.6, 0.0), (1.0, 0.0), (1.0, 0.3), (1.0, 0.7)] {
            st.audio.volume = v;
            st.ctl_fill.set([None; 2]);
            st.ctl_touch = (step > 0.0).then_some(Touch { bright: false, last: now, held: true });
            st.ctl_waves.set(Some((step, now)));
            paint(&st, &format!("wave-{:.0}-{:.0}", v * 100.0, step * 10.0));
        }
        (st.audio.volume, st.audio.muted, st.ctl_touch) = (0.6, true, None);
        st.ctl_fill.set([None; 2]);
        paint(&st, "wave-off");
        st.audio.muted = false;
        // на половине край заливки проходит через значок: верх светлый, низ тёмный
        st.audio.volume = 0.2;
        st.ctl_fill.set([None; 2]);
        paint(&st, "cut");
        // солнце яркости: лучи повёрнуты на своё для каждой высоты, числа нет
        for (v, held) in [(0.0, false), (0.22, true), (0.5, true), (0.55, true), (0.6, true), (1.0, true)] {
            st.leds.bright = Some(v);
            st.ctl_fill.set([None; 2]);
            st.ctl_touch = Some(Touch { bright: true, last: now, held });
            paint(&st, &format!("sun-{:.0}", v * 100.0));
        }
        crate::btsheet::tests::fill(&mut st);
        let z = paint(&st, "bt");
        assert!(z.iter().any(|x| x.0 == Act::Ctl(CtlAct::BtKnob)));
        // прежняя панель не вызывается ниоткуда
        crate::btsheet::tests::pulled(&mut st, -0.45);
        paint(&st, "bt-half");
        crate::btsheet::tests::pulled(&mut st, 0.0);
        crate::btsheet::tests::opened(&mut st, "/k");
        for room in [1000, 560] {
            st.ctl_room = room;
            let (w, h) = size(&st);
            let z = paint(&st, &format!("sheet-{room}"));
            assert!(z.iter().any(|x| x.0 == Act::BtDev("/k".into())));
            for (a, r) in &z {
                assert!(r.empty() || r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h, "{a:?} {r:?}");
            }
        }
    }

    #[test]
    fn sound_and_brightness_sheets_fit_and_offer_everything() {
        use crate::quick::{tests as q, Slide, What};
        for light in [false, true] {
            for (room, what, name) in [(1000, What::Sound, "sound"), (560, What::Sound, "sound-low"), (1000, What::Light, "light")] {
                let mut st = state();
                st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
                st.ctl_room = room;
                q::fill(&mut st);
                q::opened(&mut st, what);
                let (w, h) = size(&st);
                assert!(h <= room);
                let (z, moving) = paint_moving(&st, &format!("{name}-{light}"));
                assert!(!moving, "{name}");
                for (a, r) in &z {
                    assert!(r.empty() || r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h, "{a:?} {r:?}");
                }
                let has = |a: Act| z.iter().any(|x| x.0 == a);
                assert!(has(Act::Ctl(CtlAct::Quick(what, false))));
                if name == "sound-low" {
                    // нижнее ушло за край: до него листают
                    assert!(has(Act::Ctl(CtlAct::Slide(Slide::Out))) && !has(Act::Source("alsa_input.pci".into())));
                } else if what == What::Sound {
                    assert!(has(Act::Sink("bluez_output.1".into())) && has(Act::Source("alsa_input.pci".into())));
                    assert!(has(Act::Ctl(CtlAct::Slide(Slide::Mic))) && has(Act::MicMute));
                    // выбранное уже выбрано
                    assert!(!has(Act::Source("alsa_input.usb".into())));
                } else {
                    assert!(has(Act::Ctl(CtlAct::Slide(Slide::Light(0)))) && has(Act::Ctl(CtlAct::Slide(Slide::Light(1)))));
                }
            }
        }
    }

    #[test]
    fn shade_follows_the_measured_curve() {
        // открытие с видео: 50 % на 49 мс, 83 % на 101, 95 % на 149
        for (ms, k) in [(49.0, 0.50), (101.0, 0.81), (149.0, 0.945)] {
            let got = shade_curve(ms / 240.0, false);
            assert!((got - k).abs() < 0.03, "{ms}: {got}");
        }
        assert_eq!((shade_curve(0.0, true), shade_curve(1.0, true)), (1.0, 0.0));
        // размытие не вылезает за открытую часть ни в одну сторону, и на углах тоже
        let (full, r) = ([R::new(0, 12, 396, 648)], R::new(0, 12, 396, 648));
        for up in [false, true] {
            for shown in [0, 10, 200, 648] {
                let b = shade_blur(&full, r, shown, up);
                let (lo, hi) = if up { (r.bottom() - shown, r.bottom()) } else { (r.y, r.y + shown) };
                assert!(b.iter().all(|b| b.y >= lo && b.bottom() <= hi), "{up} {shown}");
                assert_eq!(b.iter().map(|b| b.h).sum::<i32>(), if shown == 0 { 0 } else { b.iter().map(|b| b.bottom()).max().unwrap() - b.iter().map(|b| b.y).min().unwrap() });
            }
        }
        assert!(shade_blur(&full, r, 200, false).last().unwrap().x > 20);
        // кружок стоит посередине плитки и в покое, и раздутый нажатием
        let k = Tile { key: "coffee", w: 2, h: 1, at: None };
        for d in [0, 4] {
            let r = R::new(100 - d, 50 - d, 172 + 2 * d, 80 + 2 * d);
            let c = knob_rect(r, k, 80);
            assert_eq!((c.y - r.y, c.x - r.x), (r.bottom() - c.bottom(), 8));
        }
        let (w, h) = (100, 200);
        let mut buf = vec![0xffffffffu32; (w * h) as usize];
        Canvas::new(&mut buf, w, h).curtain(R::new(0, 10, w, 180), 90, 20, false);
        let at = |x: i32, y: i32| buf[(y * w + x) as usize];
        assert_eq!((at(50, 99), at(50, 100), at(0, 99)), (0xffffffff, 0, 0));
        assert_eq!(at(0, 70), 0xffffffff);
        // у нижнего бара край идёт вверх
        let mut buf = vec![0xffffffffu32; (w * h) as usize];
        Canvas::new(&mut buf, w, h).curtain(R::new(0, 0, w, h), 90, 20, true);
        let at = |x: i32, y: i32| buf[(y * w + x) as usize];
        assert_eq!((at(50, 109), at(50, 110), at(0, 110), at(0, 199)), (0, 0xffffffff, 0, 0xffffffff));
    }

    #[test]
    fn every_tile_with_options_has_its_sheet_and_settings() {
        use crate::quick::{tests as q, What};
        let zone = R::new(0, 0, 80, 172);
        for (key, act, tab) in [
            ("coffee", Act::Caffeine, "system"), ("wifi", press("wifi"), ""), ("dnd", press("dnd"), "notif"),
            ("night", press("night"), "place"), ("theme", press("theme"), "color"), ("mic", press("mic"), "sound"),
            ("mute", press("mute"), "sound"), ("bt", press("bt"), "bt"), ("wall", press("wall"), "wall"),
        ] {
            assert_eq!(settings_of(&act, zone, 10.0), Some(tab), "{key}");
            // подпись ведёт не туда же, куда значок
            assert!(key == "wall" || page(kind_key(key)) != press(kind_key(key)), "{key}");
        }
        assert_eq!(settings_of(&Act::CtlVol, zone, 160.0), Some("sound"));
        assert_eq!(settings_of(&Act::CtlVol, zone, 20.0), None);

        let mut st = state();
        st.set.dnd = true;
        st.set.dnd_mins = 60;
        st.set.dnd_until = u64::MAX / 2;
        st.net.loaded = true;
        st.wall_cands = vec![0xb03a2e, 0x3f6f73];
        let net = |ssid: &str, active, known, secure, signal| crate::net::WifiNet {
            ssid: ssid.into(), active, known, secure, signal, ..Default::default()
        };
        st.net.nets = vec![net("Соседи", false, false, true, 81), net("Дом 5G", true, true, true, 74), net("Кафе", false, false, false, 40)];
        use crate::record_opts::Format;
        for (what, name) in [(What::Dnd, "dnd"), (What::Night, "night"), (What::Theme, "theme"), (What::Rec, "rec"), (What::Wifi, "wifi")] {
            st.set.dnd_until = 0;
            q::opened(&mut st, what);
            for light in [false, true] {
                st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
                let (w, h) = size(&st);
                let (z, moving) = paint_moving(&st, &format!("quick-{name}-{light}"));
                assert!(!moving, "{name}");
                for (a, r) in &z {
                    assert!(r.empty() || r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h, "{a:?} {r:?}");
                }
                let has = |a: Act| z.iter().any(|x| x.0 == a);
                match what {
                    What::Dnd => assert!(has(Act::Ctl(CtlAct::DndFor(15))) && has(Act::Ctl(CtlAct::Tab("notif")))),
                    What::Night => assert!(has(Act::Ctl(CtlAct::Warm(3000))) && has(Act::CtlTile("night".into()))),
                    What::Theme => assert!(has(Act::SCycle("theme_light")) && has(Act::SPreset(2)) && has(Act::SWall("accent"))),
                    What::Rec => {
                        assert!(has(Act::Ctl(CtlAct::RecFps(30))) && has(Act::Ctl(CtlAct::RecFps(60))));
                        assert!([Format::Webm, Format::Mp4, Format::Mkv].into_iter().all(|f| has(Act::Ctl(CtlAct::RecFormat(f)))));
                        assert!(has(Act::RecordSound(true)) && has(Act::RecordSound(false)) && has(Act::Ctl(CtlAct::RecStart)));
                    }
                    // к подключённой второй раз не подключаются
                    _ => assert!(has(Act::WifiNet("Соседи".into())) && !has(Act::WifiNet("Дом 5G".into())) && has(Act::NetEditor)),
                }
            }
        }
        st.wifi_target = "Соседи".into();
        st.wifi_pass.set("12345678");
        let z = paint(&st, "quick-wifi-pass");
        assert!(z.iter().any(|x| x.0 == Act::SField("wifi")));
    }

    fn kind_key(key: &str) -> &'static str {
        find(key).unwrap().key
    }

    #[test]
    fn coffee_label_opens_its_sheet_and_shows_the_time_left() {
        use crate::quick::{tests as q, What};
        let mut st = state();
        let open = Act::Ctl(CtlAct::Quick(What::Coffee, true));
        let z = paint(&st, "coffee-off");
        assert!(z.iter().any(|x| x.0 == open) && z.iter().any(|x| x.0 == Act::Caffeine));
        // кружок лежит поверх подписи: включает сразу
        let at = |a: &Act| z.iter().position(|x| x.0 == *a).unwrap();
        assert!(at(&Act::Caffeine) > at(&open));
        st.caffeine = crate::caffeine::tests::running(30);
        st.set.caffeine_mins = 30;
        assert_eq!(note(&st, "coffee"), "30 мин");
        paint(&st, "coffee-on");
        q::opened(&mut st, What::Coffee);
        let z = paint(&st, "coffee-sheet");
        for m in crate::caffeine::MINS {
            assert!(z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Coffee(m))), "{m}");
        }
        st.caffeine = Default::default();
        assert_eq!(note(&st, "coffee"), crate::i18n::tr("выключено"));
    }

    #[test]
    fn bluetooth_card_asks_for_frames_as_soon_as_it_is_pressed() {
        let mut st = state();
        crate::btsheet::tests::fill(&mut st);
        crate::btsheet::tests::opened(&mut st, "/k");
        assert!(!paint_moving(&st, "sheet-still").1);
        st.bt_open = "/h".into();
        assert!(paint_moving(&st, "sheet-turn").1);
    }

    #[test]
    fn fill_glides_down_after_a_press_and_settles() {
        let t0 = Instant::now();
        let mut f = Fill { v: 0.8, off: 0.0, at: t0, moving: false };
        let mut last = f.v;
        let mut frames = 0;
        for i in 1..200 {
            f = f.step(0.0, 1.0, false, t0 + std::time::Duration::from_millis(16 * i));
            assert!(f.v <= last);
            last = f.v;
            if !f.moving {
                break;
            }
            frames += 1;
        }
        assert_eq!((f.v, f.off), (0.0, 1.0));
        assert!((20..60).contains(&frames), "{frames}");
    }

    #[test]
    fn small_bluetooth_tile_is_a_plain_icon_that_opens_the_sheet() {
        let mut st = state();
        crate::btsheet::tests::fill(&mut st);
        st.set.ctl_tiles = vec!["bt:1x1".into()];
        let z = paint(&st, "bt-small");
        assert!(z.iter().any(|x| x.0 == Act::Ctl(CtlAct::Sheet(true))));
        assert!(!z.iter().any(|x| x.0 == Act::Ctl(CtlAct::BtKnob)));
    }
}
