// Островок: бар узкой плашкой посередине верхнего края. Висит от края с плавными ушками или
// плавает; ширина — по своим модулям, на события (громкость, трек, зарядка…) ненадолго
// раздвигается. По щелчку вырастает вниз сеткой плиток (всплывашка "island"): край едет, плитки
// под ним проявляются.
// Идеи — из misland (github.com/cublae/misland, MIT), вид и код свои.

use crate::app::{App, State, BAR_H};
use crate::config::{ITile, Settings};
use crate::ctlpanel::blob;
use crate::font::{PX, PX24};
use crate::gfx::R;
use crate::ui::{Act, Cur, Tone, Ui};
use std::cell::Cell;
use std::time::{Duration, Instant};

const H: i32 = BAR_H;
/// клеток в ширину у раскрытого
pub const COLS: i32 = 4;
pub const CELL: i32 = 96;
pub const GAP: i32 = 8;
pub const PAD: i32 = 12;
/// строк в сетке раскрытого не больше
pub const MAX_ROWS: i32 = 4;
/// ушки висящего островка, px
pub const EAR: i32 = 8;
/// поверхность бара-островка: шире самого широкого события
pub const MAX_W: i32 = 720;
/// скругление плитки
const RAD: i32 = 22;

/// модули, что помещаются в свёрнутый
pub const MODS: &[&str] = &[
    "workspaces",
    "clock",
    "kb",
    "privacy_mic",
    "privacy_screen",
    "privacy_cam",
    "vol",
    "net",
    "bt",
    "bat",
    "notif",
    "night",
];

/// полоса раскрытого: посередине — часы и индикаторы (пустые не видны), по бокам — свои значки
pub const CENTER: &[&str] = &["privacy_cam", "clock", "privacy_mic", "privacy_screen"];
/// значков с каждой стороны полосы раскрытого не больше
pub const SLOT_MAX: usize = 4;
/// что можно поставить в слоты: ключ модуля бара и значок в редакторе
pub const SLOTS: &[(&str, &str)] = &[
    ("walls", "image"),
    ("wallhaven", "cloud"),
    ("tray", "dots"),
    ("power", "power"),
    ("night", "moon"),
    ("kb", "keys"),
    ("notif", "bell"),
];

/// плитки раскрытого: ключ, имя, наименьший и наибольший размер в клетках
pub const TILES: &[(&str, &str, (i32, i32), (i32, i32))] = &[
    ("music", "музыка", (1, 1), (4, 2)),
    ("calendar", "календарь", (1, 1), (4, 3)),
    ("clock", "часы", (1, 1), (2, 1)),
    ("load", "нагрузка", (1, 1), (4, 2)),
    ("sound", "звук и яркость", (1, 1), (2, 2)),
    ("notifs", "уведомления", (2, 1), (4, 3)),
    ("power", "питание", (2, 1), (4, 1)),
];

/// счётчики «нагрузки»
pub const COUNTERS: &[(&str, &str)] = &[
    ("cpu", "процессор"),
    ("fan", "вентилятор"),
    ("ram", "память"),
    ("temp", "температура"),
    ("gpu", "видеокарта"),
    ("disk", "диск"),
];

/// живые события: ключ, подпись в настройках
pub const EVENTS: &[(&str, &str)] = &[
    ("ws", "рабочие столы"),
    ("volume", "громкость"),
    ("bright", "яркость"),
    ("kbd", "подсветка клавиш"),
    ("mic", "микрофон"),
    ("track", "трек"),
    ("layout", "раскладка"),
    ("caps", "Caps Lock"),
    ("num", "Num Lock"),
    ("touchpad", "тачпад"),
    ("power", "зарядка"),
    ("bt", "Bluetooth"),
];

pub fn default_tiles() -> Vec<ITile> {
    let t = |kind: &str, x, y, w, h, opts: &[&str]| ITile {
        kind: kind.into(),
        x,
        y,
        w,
        h,
        opts: opts.iter().map(|s| s.to_string()).collect(),
    };
    vec![
        t("music", 0, 0, 2, 2, &[]),
        t("calendar", 2, 0, 2, 1, &[]),
        t("load", 2, 1, 1, 2, &["cpu", "fan", "ram"]),
        t("sound", 3, 1, 1, 2, &[]),
        t("power", 0, 2, 2, 1, &[]),
    ]
}

pub const EDGES: &[(&str, &str)] = &[("top", "сверху"), ("bottom", "снизу")];

pub fn tile_info(
    kind: &str,
) -> Option<&'static (&'static str, &'static str, (i32, i32), (i32, i32))> {
    TILES.iter().find(|t| t.0 == kind)
}

/// новая плитка на своём месте: x, y, w, h
fn new_tile(kind: &str, (x, y, w, h): (i32, i32, i32, i32)) -> ITile {
    let opts = if kind == "load" { vec!["cpu".into(), "fan".into(), "ram".into()] } else { vec![] };
    ITile { kind: kind.into(), x, y, w, h, opts }
}

/// островок включён (только у верхнего края)
pub fn on(s: &Settings) -> bool {
    s.bar_island && !crate::taskbar::on(s)
}

/// настройки из файла: известные модули и плитки, размеры в своих пределах, без наложений
pub fn validate(s: &mut Settings) {
    if s.island_edge != "bottom" {
        s.island_edge = "top".into();
    }
    s.island_mods
        .retain(|m| MODS.contains(&m.as_str()) && crate::features::module_on(m));
    s.island_mods.dedup();
    s.island_events.retain(|e| EVENTS.iter().any(|x| x.0 == e));
    for side in [&mut s.island_left, &mut s.island_right] {
        side.retain(|m| SLOTS.iter().any(|x| x.0 == m) && crate::features::module_on(m));
        side.dedup();
        side.truncate(SLOT_MAX);
        // трей — вся сторона
        if side.iter().any(|m| m == "tray") {
            *side = vec!["tray".into()];
        }
    }
    let mut ok: Vec<ITile> = vec![];
    for mut t in std::mem::take(&mut s.island_tiles) {
        let Some(info) = tile_info(&t.kind) else {
            continue;
        };
        t.w = t.w.clamp(info.2 .0, info.3 .0.min(COLS));
        t.h = t.h.clamp(info.2 .1, info.3 .1);
        t.x = t.x.clamp(0, COLS - t.w);
        t.y = t.y.max(0);
        if t.y + t.h > MAX_ROWS {
            continue;
        }
        if t.kind == "load" {
            t.opts.retain(|o| {
                COUNTERS.iter().any(|c| c.0 == o) || matches!(o.as_str(), "graph" | "number")
            });
        }
        if !ok.iter().any(|o| overlap(o, t.x, t.y, t.w, t.h)) {
            ok.push(t);
        }
    }
    compact(&mut ok);
    s.island_tiles = ok;
}

fn overlap(o: &ITile, x: i32, y: i32, w: i32, h: i32) -> bool {
    x < o.x + o.w && o.x < x + w && y < o.y + o.h && o.y < y + h
}

/// место (x, y, w, h) свободно от всех плиток, кроме skip, и в пределах ширины сетки
pub fn fits(tiles: &[ITile], skip: Option<usize>, x: i32, y: i32, w: i32, h: i32) -> bool {
    x >= 0
        && y >= 0
        && x + w <= COLS
        && y + h <= MAX_ROWS
        && !tiles
            .iter()
            .enumerate()
            .any(|(i, o)| Some(i) != skip && overlap(o, x, y, w, h))
}

/// пустые строки сетки убрать: всё ниже такой строки поднимается на одну. Плитки остаются там, куда
/// их поставили (в соседних клетках может быть пусто), но целиком пустых строк между ними нет
pub fn compact(tiles: &mut [ITile]) {
    let mut y = 0;
    while y < rows(tiles) {
        if tiles.iter().any(|t| t.y <= y && y < t.y + t.h) {
            y += 1;
            continue;
        }
        if !tiles.iter().any(|t| t.y > y) {
            break;
        }
        for t in tiles.iter_mut().filter(|t| t.y > y) {
            t.y -= 1;
        }
    }
}

/// строк в сетке (не меньше одной)
pub fn rows(tiles: &[ITile]) -> i32 {
    tiles.iter().map(|t| t.y + t.h).max().unwrap_or(1).max(1)
}

/// живое событие: что показать в раздвинутом островке
#[derive(Clone, Debug, PartialEq)]
pub enum Live {
    /// громкость, микрофон, яркость, раскладка, Caps, Num — как OSD
    Osd(&'static str),
    Track(String, String),
    /// зарядку подключили (true) или вынули; заряд
    Power(bool, u8),
    /// устройство: имя, подключилось ли
    Bt(String, bool),
    /// сменился рабочий стол: монитор, на котором он теперь
    Ws(String),
}

impl Live {
    fn key(&self) -> &'static str {
        match self {
            Live::Osd(k) => k,
            Live::Track(..) => "track",
            Live::Power(..) => "power",
            Live::Bt(..) => "bt",
            Live::Ws(_) => "ws",
        }
    }
    fn dur(&self, s: &Settings) -> Duration {
        Duration::from_secs_f32(match self {
            Live::Osd(_) => s.osd_time.max(1.0),
            Live::Track(..) => 4.0,
            Live::Power(..) => 2.5,
            Live::Bt(..) => 3.0,
            Live::Ws(_) => 1.2,
        })
    }
}

/// состояние островка
#[derive(Default)]
pub struct Isl {
    pub live: Option<(Live, Instant)>,
    /// ширина плашки: откуда, куда и когда началась смена
    pub wid: Cell<(i32, i32, Option<Instant>)>,
    /// раскрыт: когда (сборка вниз считается от этого)
    pub open_at: Option<Instant>,
    /// курсор ушёл с раскрытого: когда
    pub leave: Option<Instant>,
    /// какой ползунок плитки звука тянут (IslVol, IslBright) и когда последний раз: пока свежо,
    /// внутри полосы — процент
    pub held: Option<(bool, Instant)>,
    /// плитка, открытая на весь островок (календарь, музыка, нагрузка)
    pub big: Option<Big>,
    /// раскрытый сворачивается: когда начал
    pub closing: Option<Instant>,
    /// большой вид нагрузки показывает вентилятор (fan.rs) вместо системы
    pub fan_view: bool,
    /// прошлое состояние батареи и устройств bluetooth — события по разнице
    pub plugged: Option<bool>,
    pub bt: Vec<(String, String)>,
}

/// большой вид плитки: какой, когда начал расти (или сворачиваться обратно — back)
pub struct Big {
    pub kind: &'static str,
    pub at: Instant,
    pub back: bool,
}

/// плитки, у которых есть большой вид
const BIG: &[&str] = &["calendar", "music", "load", "notifs"];

/// плитка с большим видом по имени (`hikari msg island notifs`)
pub fn big_kind(k: &str) -> Option<&'static str> {
    BIG.iter().copied().find(|b| *b == k)
}

fn big_dur(s: &Settings) -> f32 {
    if s.anim() {
        220.0 * s.anim_speed.max(0.1)
    } else {
        0.0
    }
}

/// доля раскрытия большого вида (0 — плитка, 1 — весь островок) и идёт ли ещё анимация
fn big_k(s: &Settings, b: &Big) -> (f32, bool) {
    let dur = big_dur(s);
    let t = if dur == 0.0 {
        1.0
    } else {
        (b.at.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0)
    };
    let e = 1.0 - (1.0 - t).powi(3);
    (if b.back { 1.0 - e } else { e }, t < 1.0)
}

/// редактор островка во вкладке «бар»
#[derive(Default)]
pub struct IslEd {
    pub drag: Option<IDrag>,
    /// сетка редактора последнего кадра: левый верх, клетка, зазор
    pub grid: Cell<(i32, i32, i32, i32)>,
    /// фишки свёрнутого: прямоугольники без той, что в руке, и ряд целиком
    pub chips: std::cell::RefCell<Vec<R>>,
    pub chip_row: Cell<R>,
    /// модули свёрнутого стоят строками (новое окно), а не фишками в ряд
    pub lines: Cell<bool>,
    /// окошко настроек плитки и список «добавить модуль»
    pub gear: Option<usize>,
    pub add: bool,
    /// список значков для слота: какая сторона (0 — слева, 1 — справа)
    pub slot_add: Option<usize>,
}

#[derive(Clone, Debug)]
pub enum DragWhat {
    /// плитка: двигают или тянут за угол
    Move(usize),
    Size(usize),
    /// новая из палитры
    New(&'static str),
    /// фишка свёрнутого: со своего места или новая
    Mod(Option<usize>, String),
}

pub struct IDrag {
    pub what: DragWhat,
    pub x: i32,
    pub y: i32,
    /// где схватили (от левого верха того, что тащат)
    pub off: (i32, i32),
    /// куда ляжет: клетка и размер для плиток, индекс для фишек; None — мимо (убрать)
    pub cell: Option<(i32, i32, i32, i32)>,
    pub slot: Option<usize>,
}

// ── плашка ──────────────────────────────────────────────────────────────────

/// у какого края экрана островок
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edge {
    Top,
    Bottom,
}

pub fn edge(s: &Settings) -> Edge {
    match s.island_edge.as_str() {
        "bottom" => Edge::Bottom,
        _ => Edge::Top,
    }
}

/// место плашки: край и левый верх её прямоугольника (с ушками) на холсте
#[derive(Clone, Copy, Debug)]
pub struct Orient {
    pub edge: Edge,
    pub x: i32,
    pub y: i32,
}

/// раскрытие: от свёрнутой полосы w0×h0 (k = 0) до полного размера (k = 1), уже с торможением
#[derive(Clone, Copy)]
pub struct Build {
    pub w0: i32,
    pub h0: i32,
    pub k: f32,
    /// у свёрнутой свои ушки; без них они вырастают по ходу: под плашкой виден более широкий бар
    pub ears: bool,
}

/// Форма плашки: тело w×h от края экрана вглубь, посередине cx. Висит — у края ушки, дальний край
/// скруглён; плавает — скруглены все углы
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    edge: Edge,
    cx: f32,
    /// край, от которого плашка растёт, на холсте
    at: f32,
    w: f32,
    h: f32,
    rad: f32,
    /// ушки; у плавающей — None
    ear: Option<f32>,
}

impl Shape {
    /// доля пикселя (x, y) холста, занятая плашкой
    fn cover(&self, x: i32, y: i32) -> f32 {
        let u = (x as f32 + 0.5 - self.cx).abs() - self.w / 2.0;
        let y = y as f32 + 0.5;
        let v = match self.edge {
            Edge::Top => y - self.at,
            Edge::Bottom => self.at - y,
        };
        if v < 0.0 {
            return 0.0;
        }
        // до дальнего края; у плавающей — до ближнего из двух
        let far = if self.ear.is_some() { v - self.h } else { (v - self.h).max(-v) };
        let (qx, qy) = (u + self.rad, far + self.rad);
        let body = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - self.rad;
        let ear = match self.ear {
            Some(e) if u < e && v < e => e - (u - e).hypot(v - e),
            _ => 1.0,
        };
        (0.5 - body.min(ear)).clamp(0.0, 1.0)
    }

    /// ряды, где край прямой: их не нужно считать по пикселям
    fn straight(&self, y: i32) -> bool {
        let y = y as f32 + 0.5;
        let v = match self.edge {
            Edge::Top => y - self.at,
            Edge::Bottom => self.at - y,
        };
        v > self.ear.unwrap_or(self.rad) + 1.0 && v < self.h - self.rad - 1.0
    }

    /// тело плашки целыми пикселями
    fn body(&self) -> R {
        let (w, h) = (self.w.round() as i32, self.h.round() as i32);
        let y = match self.edge {
            Edge::Top => self.at as i32,
            Edge::Bottom => self.at as i32 - h,
        };
        R::new((self.cx - self.w / 2.0).round() as i32, y, w, h)
    }
}

/// Плашка шириной w и высотой h у края o; b — раскрывается (или сворачивается). Возвращает занятый
/// прямоугольник (с ушками) и маску: ею обрезают нарисованное поверх
pub fn plate(ui: &mut Ui, st: &State, o: Orient, w: i32, h: i32, b: Option<Build>) -> (R, Mask) {
    let hang = st.set.island_hang;
    let ear = if hang { EAR } else { 0 };
    let area = R::new(o.x, o.y, w + 2 * ear, h);
    let lerp = |a: i32, z: i32, k: f32| a as f32 + (z - a) as f32 * k;
    let (cw, ch, ek) = b.map_or((w as f32, h as f32, 1.0), |b| {
        (lerp(b.w0, w, b.k), lerp(b.h0, h, b.k), if b.ears { 1.0 } else { b.k })
    });
    // ширина — чётная: середина стоит на месте, прямые края остаются резкими
    let (cw, ch) = ((cw / 2.0).round() * 2.0, ch.round());
    let shape = Shape {
        edge: o.edge,
        cx: (o.x + ear + w / 2) as f32,
        at: match o.edge {
            Edge::Top => o.y,
            Edge::Bottom => o.y + h,
        } as f32,
        w: cw,
        h: ch,
        // свёрнутая полоса — со скруглением бара, раскрытая — панельным
        rad: ((st.set.bar_radius.max(3) * 2) as f32).max((ch - H as f32).min(30.0)).min(ch / 2.0),
        ear: hang.then_some(EAR as f32 * ek),
    };
    let fill = ui.t.glass_panel();
    let body = shape.body();
    if fill.a() < 255 {
        // у висящей верхние углы прямые: размытие заходит за край экрана
        let r = shape.rad as i32;
        let b = match (hang, o.edge) {
            (false, _) => body,
            (_, Edge::Top) => R::new(body.x, body.y - r, body.w, body.h + r),
            _ => R::new(body.x, body.y, body.w, body.h + r),
        };
        ui.cv.push_clip(area);
        ui.cv.blur_rounded(b, r);
        ui.cv.pop_clip();
    }
    for y in body.y..body.bottom() {
        if shape.straight(y) {
            ui.cv.fill(R::new(body.x, y, body.w, 1), fill);
            continue;
        }
        // середина ряда сплошная, по пикселям — только концы
        let side = shape.rad.max(1.0) as i32 + 1;
        let (l, r) = (body.x + side, body.right() - side);
        if r > l {
            ui.cv.fill(R::new(l, y, r - l, 1), fill);
        }
        for x in (area.x.min(body.x)..l.min(r.max(l))).chain(r.max(l)..area.right()) {
            let k = shape.cover(x, y);
            if k > 0.0 {
                ui.cv.fill(R::new(x, y, 1, 1), fill.fade(k));
            }
        }
    }
    (area, Mask { shape, area })
}

/// маска плашки (plate)
pub struct Mask {
    shape: Shape,
    area: R,
}

impl Mask {
    /// стереть нарисованное за пределами плашки (плитки, полоса), края — сглаженно
    pub fn cut(&self, ui: &mut Ui) {
        let (ox, oy) = (ui.cv.ox, ui.cv.oy);
        let cv = &mut ui.cv;
        let a = R::new(self.area.x + ox, self.area.y + oy, self.area.w, self.area.h).inter(&R::new(0, 0, cv.w, cv.h));
        let body = self.shape.body();
        for y in a.y..a.bottom() {
            let straight = self.shape.straight(y - oy);
            for x in a.x..a.right() {
                let u = x - ox;
                if straight && u >= body.x && u < body.right() {
                    continue;
                }
                let k = self.shape.cover(u, y - oy);
                if k < 1.0 {
                    let p = &mut cv.buf[(y * cv.w + x) as usize];
                    // своё у плашки уже сглажено: второй раз край не бледнеет
                    let keep = ((*p >> 24) as f32 / 255.0).min(k);
                    *p = crate::gfx::scale_premul(*p, if *p >> 24 == 0 { 0.0 } else { keep / ((*p >> 24) as f32 / 255.0) });
                }
            }
        }
    }
}

/// ширина плашки сейчас: переезжает к target
fn width_now(st: &State, target: i32, ui: &mut Ui) -> i32 {
    let (from, to, at) = st.island.wid.get();
    let dur = if st.animations() { 320.0 * st.set.anim_speed.max(0.1) } else { 0.0 };
    let now = |from: i32, to: i32, at: Option<Instant>| {
        let k = at.filter(|_| dur > 0.0).map_or(1.0, |a| (a.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0));
        (from + ((to - from) as f32 * crate::motion::out(k) / 2.0).round() as i32 * 2, k < 1.0)
    };
    if to != target {
        // смена посреди прошлой: от того, что видно сейчас
        let cur = if to == 0 { target } else { now(from, to, at).0 };
        st.island.wid.set((cur, target, Some(Instant::now())));
        ui.anim |= cur != target && dur > 0.0;
        return if dur > 0.0 { cur } else { target };
    }
    let (w, moving) = now(from, to, at);
    ui.anim |= moving && from != to;
    w
}

// ── свёрнутый: в поверхности бара ───────────────────────────────────────────

const SIDE_PAD: i32 = 14;

/// ширина содержимого свёрнутого: живое событие или модули
fn content_w(ui: &mut Ui, st: &State, out: &str) -> i32 {
    match &st.island.live {
        Some((l, _)) => live_w(ui, st, l),
        None => crate::bar::row(ui, st, out, &mut st.set.island_mods.iter(), 0, 1, false, 0),
    }
}

/// ширина плашки свёрнутого (без ушек)
pub fn collapsed_w(ui: &mut Ui, st: &State, out: &str) -> i32 {
    let stop = st.record_bar_label().as_deref().map_or(0, |label| {
        crate::record::bar_button_width(ui, label) + 6
    });
    ((content_w(ui, st, out) + stop + 2 * SIDE_PAD).max(96) + 1) / 2 * 2
}

/// бар-островок шириной поверхности w; возвращает, где ловить мышь
pub fn draw_bar(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) -> R {
    let e = edge(&st.set);
    let mut target = collapsed_w(ui, st, out).min(w - 2 * EAR - crate::bar::SHADE);
    // раскрыт — свёрнутый не шире раскрытого: иначе его края торчат по бокам «следом»
    // (сворачивается — уже раздвигается обратно, вместе с ним, а не после)
    if st.popup_is("island") && st.island.closing.is_none() {
        target = target.min(panel_wh(st).0);
    }
    let pw = width_now(st, target, ui);
    let ear = if st.set.island_hang { EAR } else { 0 };
    // посередине края; сверху — от верха поверхности, снизу — до её низа
    let c = (w - crate::bar::SHADE) / 2;
    let o = match e {
        Edge::Top => Orient {
            edge: e,
            x: c - pw / 2 - ear,
            y: 0,
        },
        Edge::Bottom => Orient {
            edge: e,
            x: c - pw / 2 - ear,
            y: h - H,
        },
    };
    // сворачивается — полоса уже своя: раскрытый шире свёрнутого не бывает, края — только здесь
    let open = st.popup_is("island") && st.island.closing.is_none();
    let (area, mask) = plate(ui, st, o, pw, H, None);
    // полоса на холсте: шириной l посередине, высотой H
    let strip_r = |l: i32| R::new(c - l / 2, o.y, l, H);
    // вся плашка раскрывает островок — зона первой, под модулями: щелчок берёт верхняя (у
    // модулей со своим делом — их зона)
    ui.zone(strip_r(pw), Act::Popup("island"), Cur::Pointer);
    // раскрытый рисует ту же полосу сам, поверх: здесь — только плашка
    if !open {
        // обрезка только вдоль края: поперёк полосы — до самого края экрана (подчёркивание часов
        // у островка снизу лежит в нижних пикселях)
        let sr = strip_r(pw);
        ui.cv.push_clip(R::new(sr.x + 2, sr.y, sr.w - 4, sr.h));
        let sr = if st.record_bar_has_stop() { sr } else { strip_r(target) };
        ui.cv.oy += sr.y;
        content(ui, st, out, R::new(sr.x, 0, sr.w, H));
        ui.cv.oy -= sr.y;
        ui.cv.pop_clip();
    }
    mask.cut(ui);
    area
}

/// полоса свёрнутого: живое событие или модули; щелчок по ним раскрывает островок (столы —
/// переключаются как в баре)
fn content(ui: &mut Ui, st: &State, out: &str, r: R) {
    if let Some(label) = st.record_bar_label() {
        let w = crate::record::bar_button_width(ui, &label).min((r.w - 8).max(0));
        let x = r.right() - w - 4;
        ui.cv.push_clip(R::new(r.x, r.y, (x - r.x - 4).max(0), r.h));
        content_modules(ui, st, out, R::new(r.x, r.y, (x - r.x - 4).max(0), r.h));
        ui.cv.pop_clip();
        crate::record::stop_button(ui, R::new(x, r.y, w, r.h), &label);
    } else {
        content_modules(ui, st, out, r);
    }
}

fn content_modules(ui: &mut Ui, st: &State, out: &str, r: R) {
    if let Some((l, _)) = &st.island.live {
        let n0 = ui.zones.len();
        let lw = live_w(ui, st, l);
        live_draw(ui, st, l, R::new(r.x + (r.w - lw) / 2, 0, lw, H));
        for z in ui.zones[n0..].iter_mut() {
            z.act = Act::Popup("island");
        }
        return;
    }
    // по модулю: у кого своё дело — оно (сеть, bluetooth, звук, батарея, замок, ночной свет,
    // раскладка, столы), уведомления — сразу их большим видом в раскрытом; остальное (часы с той
    // же всплывашкой календаря, индикаторы) — раскрыть островок
    let gap = st.set.num("bar_gap");
    let n_all = ui.zones.len();
    // наведение по одной горизонтали, как в баре: курсор у самого края экрана подсвечивает
    // модуль так же, как посередине полосы
    let ptr0 = ui.ptr;
    let oy = ui.cv.oy as f64;
    if let Some((px, py)) = ui.ptr {
        if py >= oy - 2.0 && py < oy + H as f64 + 2.0 {
            ui.ptr = Some((px, oy + ((H - 1) / 2) as f64));
        }
    }
    let cw = crate::bar::row(ui, st, out, &mut st.set.island_mods.iter(), 0, 1, false, 0);
    let mut x = r.x + (r.w - cw) / 2;
    for m in &st.set.island_mods {
        let w = crate::bar::row(ui, st, out, &mut std::iter::once(m), 0, 1, false, 0);
        if w == 0 {
            continue;
        }
        let n0 = ui.zones.len();
        crate::bar::row(ui, st, out, &mut std::iter::once(m), x, 1, true, 0);
        for z in ui.zones[n0..].iter_mut() {
            if m == "notif" {
                z.act = Act::IslBig("notifs");
            } else if !matches!(
                z.act,
                Act::Ws(_)
                    | Act::Kb
                    | Act::NightToggle
                    | Act::Caffeine
                    | Act::Popup("net" | "bt" | "sound" | "bat")
            ) {
                z.act = Act::Popup("island");
            }
        }
        x += w + gap;
    }
    // модули ловят мышь на всю высоту полосы — и у самого края экрана, как в баре
    let y0 = ui.cv.oy;
    for z in ui.zones[n_all..].iter_mut() {
        z.r = R::new(z.r.x, y0, z.r.w, H);
    }
    ui.ptr = ptr0;
}

// ── живые события ───────────────────────────────────────────────────────────

const GAUGE_W: i32 = 120;

fn osd_val(st: &State, k: &str) -> (&'static str, f32, String, bool) {
    let pct = |v: f64| format!("{}%", (v * 100.0).round());
    let a = &st.audio;
    match k {
        // выключенный звук или микрофон — просто 0%, без надписи
        "volume" => (
            crate::status::sound_icon(a.volume, a.muted),
            a.volume as f32,
            if a.muted { "0%".into() } else { pct(a.volume) },
            a.muted,
        ),
        "mic" => (
            "mic",
            a.mic as f32,
            if a.mic_muted { "0%".into() } else { pct(a.mic) },
            a.mic_muted,
        ),
        "kbd" => {
            let b = st.leds.kbd;
            ("dev_kbd", b, pct(b as f64), false)
        }
        _ => {
            let b = st.leds.screen_osd.or(st.leds.bright).unwrap_or(0.0);
            ("sun", b, pct(b as f64), false)
        }
    }
}

fn live_w(ui: &mut Ui, st: &State, l: &Live) -> i32 {
    match l {
        Live::Osd(k @ ("volume" | "mic" | "bright" | "kbd")) => {
            let (_, _, v, _) = osd_val(st, k);
            14 + 10 + GAUGE_W + 10 + ui.w(PX, &v).max(ui.w(PX, "100%"))
        }
        Live::Osd(k) => {
            if let Some((_, label, _)) = crate::notif::switch_osd(st, k) {
                return 14 + 10 + ui.w(PX, label) + 10 + ui.w(PX, "выключен");
            }
            let name = st
                .wm
                .kb_names
                .get(st.wm.kb_idx)
                .cloned()
                .unwrap_or_default();
            crate::bar::kb_width(ui, st, PX, &st.wm.kb_short()) + 12 + 10 + ui.w(PX, &name).min(260)
        }
        Live::Track(title, artist) => {
            16 + 10
                + ui.w(PX, title).min(260)
                + if artist.is_empty() {
                    0
                } else {
                    14 + ui.w(PX, artist).min(180)
                }
                + 10
                + 14
        }
        Live::Power(on, pct) => {
            14 + 10
                + ui.w(
                    PX,
                    if *on {
                        "зарядка"
                    } else {
                        "от батареи"
                    },
                )
                + 14
                + ui.w(PX, &format!("{pct}%"))
        }
        Live::Bt(name, on) => {
            14 + 10
                + ui.w(PX, name).min(220)
                + 14
                + ui.w(
                    PX,
                    if *on {
                        "подключено"
                    } else {
                        "отключено"
                    },
                )
        }
        Live::Ws(out) => (st.wm.bar_ws(out).len() as i32 * 18 - 4).max(14),
    }
}

fn live_draw(ui: &mut Ui, st: &State, l: &Live, r: R) {
    let t = ui.t;
    let cy = (H - 1) / 2;
    let x = r.x;
    match l {
        Live::Osd(k @ ("volume" | "mic" | "bright" | "kbd")) => {
            let (icon, v, txt, off) = osd_val(st, k);
            ui.cv
                .icon(icon, x, cy - 7, 2, if off { t.text_faint } else { t.red });
            let gx = x + 24;
            ui.cv.gauge(
                R::new(gx, cy - 4, GAUGE_W, 8),
                12,
                if off { 0.0 } else { v.min(1.0) },
                if v > 1.0 { t.alert } else { t.red },
                t.surface_hi.lerp(t.border, 0.45),
                2,
            );
            ui.text_in(
                PX,
                R::new(gx + GAUGE_W + 10, 0, r.right() - gx - GAUGE_W - 10, H - 1),
                &txt,
                if off { t.text_faint } else { t.text },
            );
        }
        Live::Osd(k) => {
            if let Some((icon, label, on)) = crate::notif::switch_osd(st, k) {
                ui.cv
                    .icon(icon, x, cy - 7, 2, if on { t.red } else { t.text_faint });
                let lw = ui.text_in(PX, R::new(x + 24, 0, r.w, H - 1), label, t.text);
                ui.text_in(
                    PX,
                    R::new(x + 34 + lw, 0, r.w, H - 1),
                    if on {
                        "включён"
                    } else {
                        "выключен"
                    },
                    if on { t.red } else { t.text_faint },
                );
                return;
            }
            let short = st.wm.kb_short();
            let bw = crate::bar::kb_width(ui, st, PX, &short) + 12;
            let b = R::new(x, cy - 10, bw, 20);
            blob(ui, b, 10, t.red);
            ui.text_center(PX, b, &short, t.on_accent);
            let name = st
                .wm
                .kb_names
                .get(st.wm.kb_idx)
                .cloned()
                .unwrap_or_default();
            ui.text_in(
                PX,
                R::new(x + bw + 10, 0, r.right() - x - bw - 10, H - 1),
                &name,
                t.text,
            );
        }
        Live::Track(title, artist) => {
            match st.art.get(&st.media.art).cloned().flatten() {
                Some(img) => {
                    let a = R::new(x, cy - 9, 18, 18);
                    crate::barpop::picture(ui, a, 5, |ui| ui.cv.image_scaled(&img, a, 1.0));
                }
                None => ui.cv.icon("music", x, cy - 6, 2, t.red),
            }
            let mut tx = x + 26;
            tx += ui.text_in(PX, R::new(tx, 0, 260, H - 1), title, t.text_hi);
            if !artist.is_empty() {
                blob(ui, R::new(tx + 5, cy - 2, 4, 4), 2, t.text_faint);
                tx += 14;
                tx += ui.text_in(PX, R::new(tx, 0, 180, H - 1), artist, t.text_dim);
            }
            eq(ui, st, R::new(tx + 10, cy - 7, 14, 14), 3);
        }
        Live::Power(on, pct) => {
            ui.cv
                .icon("bolt", x, cy - 7, 2, if *on { t.ok } else { t.text_dim });
            let lw = ui.text_in(
                PX,
                R::new(x + 24, 0, r.w, H - 1),
                if *on {
                    "зарядка"
                } else {
                    "от батареи"
                },
                t.text,
            );
            ui.text_in(
                PX,
                R::new(x + 38 + lw, 0, r.w, H - 1),
                &format!("{pct}%"),
                if *on { t.ok } else { t.text_dim },
            );
        }
        // столы точками, активный вырастает в квадрат — та же анимация, что у столов в баре
        Live::Ws(out) => crate::bar::workspace_dots(ui, st, out, &st.wm.bar_ws(out), x, cy),
        Live::Bt(name, on) => {
            ui.cv
                .icon("bt", x, cy - 7, 2, if *on { t.red } else { t.text_faint });
            let lw = ui.text_in(PX, R::new(x + 24, 0, 220, H - 1), name, t.text);
            ui.text_in(
                PX,
                R::new(x + 38 + lw, 0, r.w, H - 1),
                if *on {
                    "подключено"
                } else {
                    "отключено"
                },
                if *on { t.red } else { t.text_faint },
            );
        }
    }
}

/// маленький эквалайзер столбиками по 2 px (спектр, пока играет)
fn eq(ui: &mut Ui, st: &State, r: R, n: i32) {
    let t = ui.t;
    let playing = st.media.playing();
    let step = (r.w / n.max(1)).max(3);
    // спектр на все столбики поровну: столбик — наибольшая из своих полос (раньше брались
    // полосы через пять от начала — дальше конца спектра столбики стояли пустыми)
    let viz = st.viz_now();
    let len = viz.len() as i32;
    for i in 0..n {
        let (a, b) = (
            i * len / n.max(1),
            ((i + 1) * len / n.max(1))
                .max(i * len / n.max(1) + 1)
                .min(len),
        );
        let v = (a..b)
            .filter_map(|k| viz.get(k as usize))
            .fold(0.0f32, |m, &x| m.max(x));
        let hh = if playing {
            (v * r.h as f32).round().clamp(2.0, r.h as f32) as i32
        } else {
            2
        };
        blob(ui, R::new(r.x + i * step, r.bottom() - hh, step - 2, hh), (step - 2) / 2, t.red);
    }
}

// ── раскрытый: всплывашка "island" ──────────────────────────────────────────

/// ширина и высота плашки раскрытого (без ушек и тени)
pub fn panel_wh(st: &State) -> (i32, i32) {
    // (вдоль края, вглубь от него): полоса модулей у края, за ней сетка плиток
    let n = rows(&st.set.island_tiles);
    let (gw, gh) = (COLS * CELL + (COLS - 1) * GAP, n * CELL + (n - 1) * GAP);
    (gw + 2 * PAD, H + gh + PAD + 4)
}

/// размер поверхности раскрытого
pub fn panel_size(st: &State) -> (i32, i32) {
    let (a, d) = panel_wh(st);
    (a + 2 * EAR + crate::bar::SHADE, d + crate::bar::SHADE)
}

pub fn draw_panel(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) {
    let e = edge(&st.set);
    let (pw, ph) = panel_wh(st);
    let cx = (w - crate::bar::SHADE) / 2;
    let dur = if st.animations() {
        400.0 * st.set.anim_speed.max(0.1)
    } else {
        0.0
    };
    let k = st.island.open_at.map_or(1.0, |a| {
        if dur == 0.0 {
            1.0
        } else {
            (a.elapsed().as_secs_f32() * 1000.0 / dur).min(1.0)
        }
    });
    if k < 1.0 {
        ui.anim = true;
    }
    // ядро сборки — свёрнутый островок, каким он будет сейчас (не по прошлым ширинам: к концу
    // сворачивания плашка должна совпасть с баром под ней)
    let cw0 = collapsed_w(ui, st, out);
    let w0 = cw0.min(pw);
    let ears = cw0 <= pw;
    // сворачивается: тем же путём к свёрнутой полосе
    let kc = st.island.closing.map(|a| {
        if dur == 0.0 {
            1.0
        } else {
            (a.elapsed().as_secs_f32() * 1000.0 / (dur * 0.8)).min(1.0)
        }
    });
    let b = match kc {
        Some(kc) => {
            ui.anim = true;
            Some(Build {
                w0,
                h0: H,
                k: 1.0 - crate::motion::out(kc),
                ears,
            })
        }
        None => (k < 1.0).then_some(Build {
            w0,
            h0: H,
            k: crate::motion::out(k),
            ears,
        }),
    };
    // раскладка по краю: плашка, полоса модулей у края (strip), сетка плиток за ней (area)
    let ear = if st.set.island_hang { EAR } else { 0 };
    let n = rows(&st.set.island_tiles);
    let (gw, gh) = (COLS * CELL + (COLS - 1) * GAP, n * CELL + (n - 1) * GAP);
    let a0 = cx - pw / 2;
    let (o, strip_r, area) = match e {
        Edge::Top => (
            Orient {
                edge: e,
                x: a0 - ear,
                y: 0,
            },
            R::new(a0, 0, pw, H),
            R::new(a0 + PAD, H + 4, gw, gh),
        ),
        Edge::Bottom => {
            let y = h - ph;
            (
                Orient {
                    edge: e,
                    x: a0 - ear,
                    y,
                },
                R::new(a0, y + ph - H, pw, H),
                R::new(a0 + PAD, y + PAD, gw, gh),
            )
        }
    };
    let (_, mask) = plate(ui, st, o, pw, ph, b);
    // полоса у края; щелчок мимо значков — свернуть. Сворачивается — уже свёрнутая полоса, к ней
    // всё и сходится
    ui.zone(strip_r, Act::Popup("island"), Cur::Pointer);
    ui.cv
        .push_clip(R::new(strip_r.x + 2, strip_r.y, strip_r.w - 4, strip_r.h));
    ui.cv.oy += strip_r.y;
    if kc.is_some() {
        let cw = collapsed_w(ui, st, out);
        content(ui, st, out, R::new(cx - cw / 2, 0, cw, H));
    } else {
        strip(ui, st, out, a0, pw, cx);
    }
    ui.cv.oy -= strip_r.y;
    ui.cv.pop_clip();
    // настройки — в конце полосы; при сворачивании их нет сразу:
    // от раскрытого остаётся только свёрнутая полоса
    if kc.is_none() {
        let g = R::new(a0 + pw - PAD - 26, strip_r.y + (H - 26) / 2, 26, 26);
        ui.button(
            g,
            "",
            "gear",
            Tone::Ghost,
            st.settings_shown,
            true,
            Act::IslSettings,
        );
    }
    for tile in &st.set.island_tiles {
        let r = cell_rect(area.x, area.y, CELL, GAP, tile);
        draw_tile(ui, st, tile, r, true);
    }
    if let Some(big) = &st.island.big {
        // растёт из своей плитки; без плитки (уведомления из слота) — из-под полосы посередине
        let from = st
            .set
            .island_tiles
            .iter()
            .find(|t| t.kind == big.kind)
            .map_or(R::new(area.x + area.w / 2 - 24, area.y, 48, 24), |t| {
                cell_rect(area.x, area.y, CELL, GAP, t)
            });
        let (bk, moving) = big_k(&st.set, big);
        if moving {
            ui.anim = true;
        }
        if bk > 0.0 {
            let lerp = |a: i32, b: i32| a + ((b - a) as f32 * bk).round() as i32;
            let r = R::new(
                lerp(from.x, area.x),
                lerp(from.y, area.y),
                lerp(from.w, area.w),
                lerp(from.h, area.h),
            );
            // плитки под большим видом не ловят мышь и не просвечивают
            ui.zone(r, Act::Block, Cur::Default);
            blob(ui, r, RAD, ui.t.panel);
            blob(ui, r, RAD, ui.t.surface);
            // содержимое — по текущей рамке: перестраивается вместе с ней (обложка растёт из
            // плитки), а не обрезается от готовой большой раскладки — та в первом же кадре
            // подменяла плитку чужим куском
            // ближе к плитке — раскладка самой плитки в текущей рамке (в конце она совпадает с
            // настоящей плиткой — без скачка), ближе к островку — большая; на смене одна
            // растворяется в фон плитки, другая проявляется
            let tile = st.set.island_tiles.iter().find(|t| t.kind == big.kind);
            // фон рамки как он выходит на экране: полупрозрачная плитка поверх плотной подложки
            let sf = ui.t.surface;
            let bg =
                ui.t.panel
                    .lerp(sf.alpha(1.0), sf.a() as f32 / 255.0)
                    .alpha(1.0);
            ui.cv.push_clip(r.inset(2));
            match tile {
                Some(tile) if bk < 0.5 => {
                    draw_tile(ui, st, tile, r, false);
                    fade_to(ui, r.inset(7), ((0.5 - bk) / 0.2).min(1.0), bg);
                }
                _ => {
                    big_view(ui, st, big.kind, r.inset(10));
                    if tile.is_some() {
                        fade_to(ui, r.inset(7), ((bk - 0.5) / 0.2).min(1.0), bg);
                    }
                }
            }
            ui.cv.pop_clip();
        }
    }
    // плитки проявляются вслед за краем и гаснут в начале сворачивания
    let kk = match kc {
        Some(kc) => (1.0 - kc * 2.0).clamp(0.0, 1.0),
        None => ((k - 0.2) / 0.5).clamp(0.0, 1.0),
    };
    if kk < 1.0 {
        fade_to(
            ui,
            R::new(area.x - 2, area.y - 2, area.w + 4, area.h + 4),
            kk,
            ui.t.glass_panel(),
        );
    }
    if b.is_some() {
        mask.cut(ui);
    }
}

/// полоса раскрытого: часы и индикаторы посередине (щелчок — свернуть), значки слотов по бокам
/// (свои действия: трей, обои, питание…); справа после них — шестерёнка
fn strip(ui: &mut Ui, st: &State, out: &str, x0: i32, pw: i32, cx: i32) {
    let mid: Vec<String> = CENTER.iter().map(|s| s.to_string()).collect();
    // края: слоты от левого края и от шестерёнки; середина — по центру, но сдвигается, чтобы не
    // налезть на слоты; не хватает места — слоты обрезаются по своей половине
    let (left0, gear) = (x0 + PAD + 4, x0 + pw - PAD - 26 - 10);
    let stop = st.record_bar_label();
    let sw = stop.as_deref().map_or(0, |label| crate::record::bar_button_width(ui, label));
    let right0 = gear - sw - if sw > 0 { 4 } else { 0 };
    let lw = crate::bar::row(ui, st, out, &mut st.set.island_left.iter(), 0, 1, false, 0);
    let rw = crate::bar::row(ui, st, out, &mut st.set.island_right.iter(), 0, 1, false, 0);
    let cw = crate::bar::row(ui, st, out, &mut mid.iter(), 0, 1, false, 0);
    let gap = 12;
    let lo = left0 + lw + if lw > 0 { gap } else { 0 };
    let hi = right0 - rw - if rw > 0 { gap } else { 0 };
    let mx = (cx - cw / 2).clamp(lo, (hi - cw).max(lo));
    let n0 = ui.zones.len();
    if sw > 0 {
        ui.cv.push_clip(R::new(x0, 0, (right0 - x0).max(0), H));
    }
    crate::bar::row(ui, st, out, &mut mid.iter(), mx, 1, true, 0);
    if sw > 0 {
        ui.cv.pop_clip();
    }
    for z in ui.zones[n0..].iter_mut() {
        z.act = Act::Popup("island");
    }
    let n1 = ui.zones.len();
    let lclip = if sw > 0 { (mx - gap / 2).min(right0) } else { mx - gap / 2 };
    ui.cv.push_clip(R::new(x0, 0, (lclip - x0).max(0), H));
    crate::bar::row(
        ui,
        st,
        out,
        &mut st.set.island_left.iter(),
        left0,
        1,
        true,
        0,
    );
    ui.cv.pop_clip();
    let cr = mx + cw + gap / 2;
    ui.cv.push_clip(R::new(cr, 0, (x0 + pw - cr).max(0), H));
    crate::bar::row(
        ui,
        st,
        out,
        &mut st.set.island_right.iter(),
        right0,
        -1,
        true,
        0,
    );
    ui.cv.pop_clip();
    // всплывашки значков: уведомления — большим видом на всё место островка; трей — обычным
    // списком под стрелкой, островок остаётся; обои, Wallhaven, скрытые окна — своим окном
    // посередине под островком. Обрезанное не ловит мышь
    let rclip = cr;
    let tail: Vec<_> = ui
        .zones
        .drain(n1..)
        .filter(|z| z.r.x + z.r.w / 2 < lclip || z.r.x + z.r.w / 2 >= rclip)
        .collect();
    ui.zones.extend(tail);
    for z in ui.zones.iter_mut().skip(n1) {
        z.act = match &z.act {
            Act::Popup("cal") => Act::IslBig("notifs"),
            Act::Popup("tray") => Act::IslTray,
            Act::Popup(k) => Act::IslOpen(k),
            Act::BarWalls => Act::IslOpen("walls"),
            a => a.clone(),
        };
    }
    if let Some(label) = stop {
        crate::record::stop_button(ui, R::new(gear - sw, 0, sw, H), &label);
    }
}

/// сворачивание раскрытого кончилось
pub fn closed(st: &State) -> bool {
    let dur = if st.animations() {
        400.0 * 0.8 * st.set.anim_speed.max(0.1)
    } else {
        0.0
    };
    st.island
        .closing
        .is_some_and(|a| a.elapsed().as_secs_f32() * 1000.0 >= dur)
}

/// большой вид плитки на весь островок: стрелка назад и название сверху, ниже — что поместится
fn big_view(ui: &mut Ui, st: &State, kind: &str, b: R) {
    let t = ui.t;
    ui.ghost(R::new(b.x - 4, b.y - 5, 28, 28), "left", Act::IslBack);
    let name = tile_info(kind).map_or("", |x| x.1);
    let tw = ui.text_in(PX, R::new(b.x + 30, b.y, b.w - 30, 18), name, t.text);
    let body = R::new(b.x, b.y + 28, b.w, b.h - 28);
    match kind {
        "calendar" => {
            if body.h >= 160 {
                // дата и месяц на всю ширину, листается стрелками; без колонки уведомлений
                let now = crate::clock::local_now();
                let date = crate::tf!(
                    "{}, {} {}",
                    "{}, {} {}",
                    crate::i18n::tr(crate::clock::RU_DAY_FULL[now.wday as usize]),
                    now.day,
                    crate::i18n::tr(crate::clock::RU_MON[(now.mon - 1) as usize])
                );
                // дата — отдельной строкой под названием, справа от неё место под «через сколько»
                let dy = body.y - 4;
                let dw = ui.text_in(PX, R::new(b.x, dy, b.w, 18), &date, t.text_dim);
                // выбранный день: через сколько он (или сколько прошло), как во всплывашке
                if let Some(day) = st.cal_pick {
                    let left = crate::widgets::days_until(
                        day - crate::widgets::days_from_civil(now.year, now.mon, now.day),
                    );
                    let x = b.x + dw + 12;
                    ui.text_in(PX, R::new(x, dy, b.right() - x, 18), &left, t.text_faint);
                }
                crate::widgets::calendar(
                    ui,
                    st,
                    R::new(body.x, body.y + 22, body.w, body.h - 22),
                    st.cal_month,
                    t.red,
                    true,
                );
            } else {
                month(ui, body, crate::clock::local_now());
            }
        }
        "music" => big_music(ui, st, body),
        "notifs" => {
            if st.notifs.history.is_empty() {
                crate::ctlpanel::icon_mid(ui, R::new(body.x, body.cy() - 70, body.w, 48), if st.set.dnd { "bellx" } else { "bell" }, 44, t.text_faint);
                ui.text_center(PX, R::new(body.x, body.cy() - 14, body.w, 24), "нет уведомлений", t.text_dim);
            }
            crate::notelist::draw(ui, st, body, 0);
        }
        "load" => {
            // справа в строке названия — переключатель на вентилятор (ThinkPad, модуль fan)
            let fan = crate::features::FAN && st.fan.present;
            if fan {
                // одним значком: на системе — вентилятор, на вентиляторе — процессор
                ui.button(
                    R::new(b.right() - 28, b.y - 5, 28, 28),
                    "",
                    if st.island.fan_view { "cpu" } else { "fan" },
                    Tone::Ghost,
                    false,
                    true,
                    Act::IslFanView,
                );
            }
            if fan && st.island.fan_view {
                crate::fan::draw(ui, st, body);
            } else {
                let up = std::fs::read_to_string("/proc/uptime")
                    .ok()
                    .and_then(|x| {
                        x.split_whitespace()
                            .next()
                            .and_then(|v| v.parse::<f64>().ok())
                    })
                    .unwrap_or(0.0) as u64;
                ui.text_in(
                    PX,
                    R::new(b.x + 40 + tw, b.y, b.w - 40 - tw - 34, 18),
                    &crate::tf!(
                        "работает {} ч {} мин",
                        "up {} h {} min",
                        up / 3600,
                        up / 60 % 60
                    ),
                    t.text_faint,
                );
                big_sys(ui, st, body);
            }
        }
        _ => {}
    }
}

/// большой плеер: обложка посередине, за ней приглушённый эквалайзер во всю ширину; ниже
/// название и исполнитель, полоса перемотки со временем и кнопки — как в карточке всплывашки,
/// но без своей рамки (растёт из плитки так же, как остальные большие виды)
fn big_music(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let m = &st.media;
    let title = if m.title.is_empty() {
        crate::i18n::tr("тишина").to_string()
    } else {
        m.title.clone()
    };
    let sub = if m.artist.is_empty() {
        m.player.clone()
    } else {
        m.artist.clone()
    };
    // снизу вверх: кнопки, перемотка, подписи; обложка — на то, что осталось
    let by = b.bottom() - 30;
    let sy = by - 26;
    let ty = sy - 44;
    let top = R::new(b.x, b.y, b.w, ty - 8 - b.y);
    if top.h > 16 {
        // эквалайзер за обложкой: цвет акцента, приглушённый к фону плитки
        let n = (top.w / 8).max(4);
        let viz = st.viz_now();
        let len = viz.len() as i32;
        let step = top.w / n;
        let c = t.red.lerp(t.surface, 0.6);
        for i in 0..n {
            let (a, e) = (
                i * len / n,
                ((i + 1) * len / n).max(i * len / n + 1).min(len),
            );
            let v = (a..e)
                .filter_map(|k| viz.get(k as usize))
                .fold(0.0f32, |acc, &x| acc.max(x));
            let hh = if m.playing() {
                (v * top.h as f32).round().clamp(2.0, top.h as f32) as i32 / 2 * 2
            } else {
                2
            };
            blob(ui, R::new(top.x + i * step, top.bottom() - hh, step - 2, hh), (step - 2) / 2, c);
        }
        let side = top.h.min(top.w);
        let a = R::new(
            top.x + (top.w - side) / 2,
            top.y + (top.h - side) / 2,
            side,
            side,
        );
        match st.art.get(&m.art).cloned().flatten() {
            Some(img) => {
                crate::barpop::picture(ui, a, 16, |ui| ui.cv.image_scaled(&img, a, 1.0));
            }
            None => {
                blob(ui, a, 16, t.code_bg);
                ui.cv.icon_in("music", a, (side / 24).clamp(2, 5), t.dim);
            }
        }
    }
    ui.text_center(PX24, R::new(b.x, ty, b.w, 26), &title, t.text_hi);
    ui.text_center(PX, R::new(b.x, ty + 26, b.w, 18), &sub, t.text_dim);
    if m.length > 0.0 {
        let at = st.seek.map(|f| f as f64 * m.length).unwrap_or(m.now_pos());
        let lw = ui.text_in(
            PX,
            R::new(b.x, sy, 60, 20),
            &hikari_px::clock(at),
            if st.seek.is_some() { t.red } else { t.text_dim },
        );
        let rw = ui.text_right(
            PX,
            R::new(b.x, sy, b.w, 20),
            &hikari_px::clock(m.length),
            t.text_faint,
        );
        let px0 = b.x + lw + 10;
        let pw = b.right() - rw - 10 - px0;
        if pw > 40 {
            crate::widgets::seek_bar(ui, st, R::new(px0, sy - 1, pw, 22), t.red, true);
        }
    } else if m.live {
        crate::widgets::live_mark(ui, R::new(b.x, sy, b.w, 20), t.red, t.text_dim, t.border);
    }
    // повтор, назад, пауза, вперёд, перемешать — по центру
    let rep = m.repeat.as_str();
    let sel = |on: bool| if on { Tone::Primary } else { Tone::Ghost };
    let mut x = b.x + (b.w - (5 * 36 + 8 + 4 * 10)) / 2;
    ui.button(
        R::new(x, by, 36, 30),
        "",
        "repeat",
        sel(matches!(rep, "Playlist" | "Track")),
        false,
        !rep.is_empty(),
        Act::MediaRepeat,
    );
    x += 46;
    ui.button(
        R::new(x, by, 36, 30),
        "",
        "prev",
        Tone::Ghost,
        false,
        true,
        Act::MediaPrev,
    );
    x += 46;
    ui.button(
        R::new(x, by, 44, 30),
        "",
        if m.playing() { "pause" } else { "play" },
        Tone::Primary,
        false,
        !m.title.is_empty(),
        Act::MediaPlay,
    );
    x += 54;
    ui.button(
        R::new(x, by, 36, 30),
        "",
        "next",
        Tone::Ghost,
        false,
        true,
        Act::MediaNext,
    );
    x += 46;
    ui.button(
        R::new(x, by, 36, 30),
        "",
        "shuffle",
        sel(m.shuffle == Some(true)),
        false,
        m.shuffle.is_some(),
        Act::MediaShuffle,
    );
}

/// система: процессор, видеокарта, память, сеть — графиками; ниже процессы, сколько влезет
fn big_sys(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.sys;
    let gpu = if s.gpu_sleep {
        crate::i18n::tr("сон").to_string()
    } else if s.gpu_temp > 0.0 {
        format!("{:.0}%  {:.0}°", s.gpu_load * 100.0, s.gpu_temp)
    } else {
        "—".into()
    };
    let full = s.h_rx.max().max(s.h_tx.max()).max(64.0 * 1024.0);
    let cards: [(&str, &str, String, &str); 4] = [
        (
            "cpu",
            "CPU",
            format!("{:.0}%  {:.0}°", s.cpu * 100.0, s.temp),
            "cpu",
        ),
        ("bolt", "GPU", gpu, "gpu_load"),
        (
            "ram",
            "RAM",
            crate::tf!(
                "{:.1} / {:.0} ГБ",
                "{:.1} / {:.0} GB",
                s.mem_used,
                s.mem_total
            ),
            "ram",
        ),
        (
            "net",
            "NET",
            format!("↓ {}  ↑ {}", crate::sys::rate(s.rx), crate::sys::rate(s.tx)),
            "rx",
        ),
    ];
    // высоко — карточки 2×2 и процессы под ними; низко — карточки в ряд
    let two = b.h >= 200;
    let (cols, ch) = if two {
        (2, ((b.h - 8 - 90) / 2).clamp(56, 84))
    } else {
        (4, b.h.min(84))
    };
    let cw = (b.w - (cols - 1) * 10) / cols;
    for (i, (icon, label, val, src)) in cards.iter().enumerate() {
        let r = R::new(
            b.x + (i as i32 % cols) * (cw + 10),
            b.y + (i as i32 / cols) * (ch + 8),
            cw,
            ch,
        );
        blob(ui, r, 16, t.code_bg);
        let inr = r.inset(12);
        ui.cv.icon(icon, inr.x, inr.y + 3, 2, t.red);
        // узкая карточка: значение под подписью
        let narrow = ui.w(PX, label) + 28 + ui.w(PX, val) > inr.w;
        ui.text_in(PX, R::new(inr.x + 20, inr.y, 60, 20), label, t.text_dim);
        let gy = if narrow {
            ui.text_in(PX, R::new(inr.x, inr.y + 20, inr.w, 18), val, t.text);
            inr.y + 42
        } else {
            ui.text_right(PX, R::new(inr.x, inr.y, inr.w, 20), val, t.text);
            inr.y + 24
        };
        let gr = R::new(inr.x, gy, inr.w, inr.bottom() - gy);
        if gr.h < 8 {
            continue;
        }
        let tail = |ser: &crate::sys::Series, k: f32| {
            ser.tail(140).iter().map(|v| v / k).collect::<Vec<f32>>()
        };
        match *src {
            "cpu" => crate::widgets::graph(
                ui,
                gr,
                &tail(&s.h_cpu, 1.0),
                "line",
                "scroll",
                st.sys_phase(),
                if s.temp > 80.0 { t.alert } else { t.red },
                Some((&tail(&s.h_temp, 100.0), t.accent2)),
            ),
            "gpu_load" => crate::widgets::graph(
                ui,
                gr,
                &tail(&s.h_gpu_load, 1.0),
                "line",
                "scroll",
                st.sys_phase(),
                t.red,
                Some((&tail(&s.h_gpu, 100.0), t.accent2)),
            ),
            "rx" => crate::widgets::graph(
                ui,
                gr,
                &tail(&s.h_rx, full as f32),
                "line",
                "scroll",
                st.sys_phase(),
                t.red,
                Some((&tail(&s.h_tx, full as f32), t.accent2)),
            ),
            _ => {
                let (ser, k) = s.series(src);
                crate::widgets::graph(
                    ui,
                    gr,
                    &tail(ser, k),
                    "bars",
                    "scroll",
                    st.sys_phase(),
                    t.red,
                    None,
                );
            }
        }
    }
    let rows = (4 + cols - 1) / cols;
    let mut y = b.y + rows * (ch + 8) + 2;
    if y + 40 > b.bottom() {
        return;
    }
    let (cx, mx) = (b.right() - 150, b.right() - 70);
    ui.text_in(PX, R::new(b.x, y, 200, 18), "процессы", t.text_faint);
    ui.text_right(PX, R::new(cx, y, 70, 18), "CPU", t.text_faint);
    ui.text_right(PX, R::new(mx, y, 70, 18), "RAM", t.text_faint);
    y += 22;
    for p in &st.procs.top {
        if y + 18 > b.bottom() {
            break;
        }
        ui.text_in(PX, R::new(b.x, y, cx - b.x - 8, 18), &p.name, t.text);
        ui.text_right(
            PX,
            R::new(cx, y, 70, 18),
            &format!("{:.1}%", p.cpu * 100.0),
            if p.cpu > 0.5 { t.alert } else { t.text_dim },
        );
        ui.text_right(
            PX,
            R::new(mx, y, 70, 18),
            &crate::sys::rate(p.mem),
            t.text_dim,
        );
        y += 20;
    }
}

/// эквалайзер островка виден: раскрытый с музыкой или раздвинутый на смену трека
pub fn shows_viz(st: &State) -> bool {
    on(&st.set)
        && ((st.popup_is("island")
            && st.island.closing.is_none()
            && (st.set.island_tiles.iter().any(|t| t.kind == "music")
                || st.island.big.as_ref().is_some_and(|b| b.kind == "music")))
            || matches!(st.island.live, Some((Live::Track(..), _))))
}

/// открыт большой вид системы: процессы опрашиваются, как у всплывашки «система»
pub fn shows_sys(st: &State) -> bool {
    st.popup_is("island")
        && st
            .island
            .big
            .as_ref()
            .is_some_and(|b| b.kind == "load" && !b.back)
        && !st.island.fan_view
}

/// открыт вентилятор в большом виде нагрузки: опрашивается, как у всплывашки «fan»
pub fn shows_fan(st: &State) -> bool {
    st.popup_is("island")
        && st
            .island
            .big
            .as_ref()
            .is_some_and(|b| b.kind == "load" && !b.back)
        && st.island.fan_view
}

/// растворить нарисованное в r в цвет c (доля k видна). Пустое (за плашкой) остаётся пустым
fn fade_to(ui: &mut Ui, r: R, k: f32, c: crate::gfx::C) {
    if k >= 1.0 {
        return;
    }
    let cv = &mut ui.cv;
    let r = R::new(r.x + cv.ox, r.y + cv.oy, r.w, r.h).inter(&R::new(0, 0, cv.w, cv.h));
    let fill = c.premul();
    let k = (k.clamp(0.0, 1.0) * 256.0) as u32;
    // каналы попарно: предумноженные цвета смешиваются без переполнения
    let mix = |a: u32, b: u32| {
        let part = |s: u32| ((((a >> s) & 0xff00ff) * k + ((b >> s) & 0xff00ff) * (256 - k)) >> 8) & 0xff00ff;
        part(0) | part(8) << 8
    };
    for y in r.y..r.bottom() {
        let row = (y * cv.w) as usize;
        for p in &mut cv.buf[row + r.x as usize..row + r.right().max(r.x) as usize] {
            if *p >> 24 != 0 {
                *p = mix(*p, fill);
            }
        }
    }
}

pub fn cell_rect(x0: i32, y0: i32, cell: i32, gap: i32, t: &ITile) -> R {
    R::new(
        x0 + t.x * (cell + gap),
        y0 + t.y * (cell + gap),
        t.w * cell + (t.w - 1) * gap,
        t.h * cell + (t.h - 1) * gap,
    )
}

// ── плитки ──────────────────────────────────────────────────────────────────

/// плитка в прямоугольнике r; live = false — в редакторе (без своих кнопок)
pub fn draw_tile(ui: &mut Ui, st: &State, tile: &ITile, r: R, live: bool) {
    let t = ui.t;
    blob(ui, r, RAD, t.surface);
    let n0 = ui.zones.len();
    let b = r.inset(12);
    // щелчок по плитке (мимо её кнопок) — большой вид
    if live {
        if let Some(k) = BIG.iter().find(|k| **k == tile.kind) {
            ui.zone(r, Act::IslBig(k), Cur::Pointer);
        }
    }
    // плитка не вылезает к соседям, как бы ни была мала
    ui.cv.push_clip(r.inset(2));
    match tile.kind.as_str() {
        "music" => music(ui, st, b, tile),
        "calendar" => calendar(ui, b, tile),
        "clock" => clock(ui, b),
        "load" => load(ui, st, b, tile),
        "sound" => sound(ui, st, b),
        "notifs" => notifs(ui, st, b),
        "power" => power(ui, b),
        _ => {}
    }
    ui.cv.pop_clip();
    if !live {
        ui.zones.truncate(n0);
    }
}

fn music(ui: &mut Ui, st: &State, b: R, tile: &ITile) {
    let t = ui.t;
    let m = &st.media;
    let art = st.art.get(&m.art).cloned().flatten();
    let cover = |ui: &mut Ui, a: R| match &art {
        Some(img) => {
            crate::barpop::picture(ui, a, 14, |ui| ui.cv.image_scaled(img, a, 1.0));
        }
        None => {
            blob(ui, a, 14, t.code_bg);
            ui.cv.icon_in("music", a, (a.w / 24).clamp(2, 5), t.dim);
        }
    };
    let play = |ui: &mut Ui, r: R| {
        ui.button(
            r,
            "",
            if m.playing() { "pause" } else { "play" },
            Tone::Primary,
            false,
            !m.title.is_empty(),
            Act::MediaPlay,
        )
    };
    // назад, пауза, вперёд — от левого края x; 96 px
    let buttons = |ui: &mut Ui, x: i32, y: i32| {
        ui.button(
            R::new(x, y, 28, 26),
            "",
            "prev",
            Tone::Ghost,
            false,
            true,
            Act::MediaPrev,
        );
        play(ui, R::new(x + 32, y, 32, 26));
        ui.button(
            R::new(x + 68, y, 28, 26),
            "",
            "next",
            Tone::Ghost,
            false,
            true,
            Act::MediaNext,
        );
    };
    const BTN_W: i32 = 96;
    let title = if m.title.is_empty() {
        crate::i18n::tr("тишина").to_string()
    } else {
        m.title.clone()
    };
    let sub = if m.artist.is_empty() {
        m.player.clone()
    } else {
        m.artist.clone()
    };
    if tile.w == 1 && tile.h == 1 {
        // 1×1: обложка и пауза поверх
        cover(ui, b);
        play(ui, R::new(b.right() - 30, b.bottom() - 26, 30, 26));
        return;
    }
    if tile.w > tile.h || tile.h == 1 {
        // в ширину: обложка слева во всю высоту; справа сверху подписи, снизу кнопки, над ними
        // полоса, а между — эквалайзер, если осталось место
        let side = b.h.min(b.w / 2);
        let a = R::new(b.x, b.y + (b.h - side) / 2, side, side);
        cover(ui, a);
        let x = a.right() + 10;
        let r = R::new(x, b.y, b.right() - x, b.h);
        let big = r.h >= 120 && r.w >= 150;
        let mut y = r.y + 2;
        if big {
            ui.text_in(PX24, R::new(r.x, y, r.w, 26), &title, t.text_hi);
            y += 30;
        } else {
            ui.text_in(PX, R::new(r.x, y, r.w, 18), &title, t.text_hi);
            y += 20;
        }
        ui.text_in(PX, R::new(r.x, y, r.w, 18), &sub, t.text_dim);
        y += 20;
        if big && !m.album.is_empty() {
            ui.text_in(PX, R::new(r.x, y, r.w, 18), &m.album, t.text_faint);
            y += 20;
        }
        let by = r.bottom() - 26;
        if r.w >= BTN_W {
            buttons(ui, r.x, by);
        } else if r.w >= 84 {
            // тесно: те же три кнопки уже
            ui.button(
                R::new(r.x, by, 24, 26),
                "",
                "prev",
                Tone::Ghost,
                false,
                true,
                Act::MediaPrev,
            );
            play(ui, R::new(r.x + 28, by, 28, 26));
            ui.button(
                R::new(r.x + 60, by, 24, 26),
                "",
                "next",
                Tone::Ghost,
                false,
                true,
                Act::MediaNext,
            );
        } else {
            play(ui, R::new(r.x, by, 32, 26));
        }
        let mut low = by - 4;
        if r.h >= 100 && m.length > 0.0 {
            crate::widgets::seek_bar(ui, st, R::new(r.x, by - 20, r.w, 14), t.red, false);
            low = by - 24;
        } else if r.h >= 100 && m.live {
            crate::widgets::live_mark(ui, R::new(r.x, by - 20, r.w, 14), t.red, t.text_dim, t.border);
            low = by - 24;
        }
        if low - y >= 12 {
            eq(
                ui,
                st,
                R::new(r.x, y + 4, r.w, low - y - 4),
                (r.w / 6).max(3),
            );
        } else if r.w >= BTN_W + 40 {
            eq(
                ui,
                st,
                R::new(r.x + BTN_W + 10, by + 6, r.w - BTN_W - 10, 16),
                ((r.w - BTN_W - 10) / 6).clamp(3, 12),
            );
        }
        return;
    }
    // в высоту: обложка сверху, под ней подписи, кнопки, полоса и эквалайзер — что поместится
    let below = 18 + 18 + 32 + 16 + 14;
    let side = (b.h - below).min(b.w);
    let mut y = b.y;
    if side >= 32 {
        cover(ui, R::new(b.x + (b.w - side) / 2, y, side, side));
        y += side + 6;
    }
    ui.text_center(PX, R::new(b.x, y, b.w, 18), &title, t.text_hi);
    y += 18;
    ui.text_center(PX, R::new(b.x, y, b.w, 18), &sub, t.text_dim);
    y += 22;
    if y + 26 <= b.bottom() {
        buttons(ui, b.x + (b.w - BTN_W) / 2, y);
        y += 32;
    }
    if m.length > 0.0 && y + 14 <= b.bottom() {
        crate::widgets::seek_bar(ui, st, R::new(b.x, y, b.w, 14), t.red, false);
    } else if m.live && y + 14 <= b.bottom() {
        crate::widgets::live_mark(ui, R::new(b.x, y, b.w, 14), t.red, t.text_dim, t.border);
    }
    y += 16;
    if b.bottom() - y >= 6 {
        eq(
            ui,
            st,
            R::new(b.x, y, b.w, b.bottom() - y),
            (b.w / 6).max(3),
        );
    }
}

fn calendar(ui: &mut Ui, b: R, tile: &ITile) {
    let t = ui.t;
    let tm = crate::clock::local_now();
    let day = tm.day.to_string();
    let wday = crate::i18n::tr(crate::clock::RU_DAY[tm.wday as usize]);
    if tile.h >= 2 && tile.w >= 2 {
        month(ui, b, tm);
        return;
    }
    if tile.w == 1 {
        // одна клетка: только число, крупно, и день недели в правом верхнем углу
        let face = crate::font::px(if b.h >= 120 { 64 } else { 48 });
        ui.text_right(PX, R::new(b.x, b.y, b.w, 18), wday, t.red);
        ui.text_center(face, R::new(b.x, b.y + 10, b.w, b.h - 10), &day, t.text_hi);
        return;
    }
    ui.text_in(PX24, R::new(b.x, b.y, b.w, 26), &day, t.text_hi);
    let dw = ui.w(PX24, &day);
    ui.text_in(
        PX,
        R::new(b.x + dw + 8, b.y + 6, b.w - dw - 8, 18),
        wday,
        t.red,
    );
    // неделя: сегодня — в акценте
    let y = b.bottom() - 26;
    let n = 7;
    let cw = (b.w - (n - 1) * 4) / n;
    let wd = (tm.wday as i32 + 6) % 7;
    for i in 0..n {
        let r = R::new(b.x + i * (cw + 4), y, cw, 24);
        let off = i - wd;
        let d = crate::clock::local_tm(crate::clock::unix_now() as i64 + off as i64 * 86_400).day;
        let today = off == 0;
        blob(ui, r, r.w.min(r.h) / 2, if today { t.red } else { t.code_bg });
        ui.text_center(
            PX,
            r,
            &d.to_string(),
            if today { t.on_accent } else { t.text_dim },
        );
    }
}

/// месяц сеткой 7×6 в b: название, дни недели, сегодня — в акценте
fn month(ui: &mut Ui, b: R, tm: crate::clock::Tm) {
    let t = ui.t;
    let name = crate::i18n::tr(crate::clock::RU_MON_NOM[tm.mon as usize - 1]);
    ui.text_in(
        PX,
        R::new(b.x, b.y, b.w, 18),
        &format!("{name} {}", tm.year),
        t.text,
    );
    let cw = b.w / 7;
    let top = b.y + 22;
    for (i, d) in ["пн", "вт", "ср", "чт", "пт", "сб", "вс"]
        .iter()
        .enumerate()
    {
        ui.text_center(
            PX,
            R::new(b.x + i as i32 * cw, top, cw, 18),
            crate::i18n::tr(d),
            if i >= 5 { t.red } else { t.text_faint },
        );
    }
    let first = crate::widgets::days_from_civil(tm.year, tm.mon, 1);
    // 1970-01-01 — четверг: 0 = понедельник
    let lead = (first + 3).rem_euclid(7) as i32;
    let days = crate::widgets::days_in_month(tm.year, tm.mon) as i32;
    let weeks = (lead + days + 6) / 7;
    let ch = ((b.bottom() - top - 20) / weeks).min(24);
    for d in 1..=days {
        let k = lead + d - 1;
        let r = R::new(b.x + (k % 7) * cw, top + 20 + (k / 7) * ch, cw, ch);
        let today = d as u32 == tm.day;
        if today {
            let d = r.w.min(r.h);
            blob(ui, R::new(r.x + (r.w - d) / 2, r.cy() - d / 2, d, d), d / 2, t.red);
        }
        ui.text_center(
            PX,
            r,
            &d.to_string(),
            if today {
                t.on_accent
            } else if k % 7 >= 5 {
                t.text_dim
            } else {
                t.text
            },
        );
    }
}

fn clock(ui: &mut Ui, b: R) {
    let t = ui.t;
    let tm = crate::clock::local_now();
    ui.text_center(
        PX24,
        R::new(b.x, b.y, b.w, b.h - 18),
        &hikari_px::time::hm(&tm, false),
        t.text_hi,
    );
    ui.text_center(
        PX,
        R::new(b.x, b.bottom() - 20, b.w, 18),
        &format!(
            "{} {:02}.{:02}",
            crate::i18n::tr(crate::clock::RU_DAY[tm.wday as usize]),
            tm.day,
            tm.mon
        ),
        t.text_dim,
    );
}

/// счётчик «нагрузки»: подпись, значение 0..1, текст, горячо ли
fn counter(st: &State, k: &str) -> Option<(&'static str, f32, String, bool)> {
    let s = &st.sys;
    let pct = |v: f32| format!("{}%", (v * 100.0).round());
    Some(match k {
        "cpu" => ("cpu", s.cpu, pct(s.cpu), s.cpu > 0.85),
        "ram" => ("ram", s.mem, pct(s.mem), s.mem > 0.85),
        "temp" => (
            "t°",
            (s.temp / 100.0).min(1.0),
            format!("{}°", s.temp.round()),
            s.temp > 80.0,
        ),
        "gpu" if s.has_gpu => ("gpu", s.gpu_load, pct(s.gpu_load), s.gpu_load > 0.95),
        "disk" => ("disk", s.disk, pct(s.disk), s.disk > 0.9),
        "fan" if st.fan.present => (
            "fan",
            st.fan.pct(),
            st.fan.rpm.map_or(pct(st.fan.pct()), |r| r.to_string()),
            st.fan.critical,
        ),
        _ => return None,
    })
}

/// сетка счётчиков в прямоугольнике b: столбцов, строк, сколько поместилось. Клетки поровну;
/// из раскладок, где все клетки не меньше MIN, — с самой крупной клеткой
fn counter_grid(b: R, n: i32) -> (i32, i32, i32) {
    const MIN: (i32, i32) = (52, 34);
    let mut best: Option<(i32, i32, i32, i32)> = None;
    for shown in (1..=n).rev() {
        for cols in 1..=shown {
            let rows = (shown + cols - 1) / cols;
            let cw = (b.w - (cols - 1) * 10) / cols;
            let ch = (b.h - (rows - 1) * 6) / rows;
            if cw < MIN.0 || ch < MIN.1 {
                continue;
            }
            // крупнее — у которой меньшая сторона клетки (в долях желанной 90×46) больше
            let score = (cw * 100 / 90).min(ch * 100 / 46);
            if best.is_none_or(|b| score > b.3) {
                best = Some((cols, rows, shown, score));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map_or((1, 1, 1), |b| (b.0, b.1, b.2))
}

fn load(ui: &mut Ui, st: &State, b: R, tile: &ITile) {
    let t = ui.t;
    let list: Vec<_> = tile.opts.iter().filter_map(|o| counter(st, o)).collect();
    if list.is_empty() {
        ui.text_center(PX, b, "нет счётчиков", t.text_faint);
        return;
    }
    let number = tile.opts.iter().any(|o| o == "number");
    let (cols, rows, shown) = counter_grid(b, list.len() as i32);
    let cw = (b.w - (cols - 1) * 10) / cols;
    let ch = (b.h - (rows - 1) * 6) / rows;
    // вид один на все клетки: крупное число, в строку с подписью или под ней
    let widest = list
        .iter()
        .take(shown as usize)
        .map(|(l, _, v, _)| ui.w(PX, l) + 8 + ui.w(PX, v))
        .max()
        .unwrap_or(0);
    let big = ch >= 58 && cw >= 80;
    let one_line = !big && widest <= cw;
    // высота содержимого клетки: подпись, число, шкала — по середине клетки
    let gauge_h = if number { 0 } else { 8 };
    let body = if big {
        48 + gauge_h
    } else if one_line {
        22 + gauge_h
    } else {
        40 + gauge_h
    };
    let body = if gauge_h > 0 && body > ch {
        body - gauge_h
    } else {
        body
    };
    let dy = ((ch - body) / 2).max(0);
    // неполная последняя строка — по центру под полными
    let last = shown - (rows - 1) * cols;
    for (i, (label, v, txt, hot)) in list.iter().take(shown as usize).enumerate() {
        let (c, r) = (i as i32 % cols, i as i32 / cols);
        let shift = if r == rows - 1 && last < cols {
            (cols - last) * (cw + 10) / 2
        } else {
            0
        };
        let cell = R::new(
            b.x + shift + c * (cw + 10),
            b.y + r * (ch + 6) + dy,
            cw,
            ch - dy,
        );
        let col = if *hot { t.alert } else { t.red };
        let tc = if *hot { t.alert } else { t.text };
        ui.text_in(PX, R::new(cell.x, cell.y, cell.w, 18), label, t.text_faint);
        let gy = if big {
            ui.text_in(PX24, R::new(cell.x, cell.y + 18, cell.w, 26), txt, tc);
            cell.y + 48
        } else if one_line {
            ui.text_right(PX, R::new(cell.x, cell.y, cell.w, 18), txt, tc);
            cell.y + 22
        } else {
            ui.text_in(PX, R::new(cell.x, cell.y + 18, cell.w, 18), txt, tc);
            cell.y + 40
        };
        if !number && gy + 8 <= cell.bottom() {
            ui.cv.gauge(
                R::new(cell.x, gy, cell.w, 8),
                (cell.w / 8).max(4),
                *v,
                col,
                t.surface_hi.lerp(t.border, 0.45),
                2,
            );
        }
    }
}

fn sound(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let a = &st.audio;
    // звук и яркость (если есть подсветка): значок, значение, ползунок
    let mut list: Vec<(&str, f32, bool, Act, Act)> = vec![(
        crate::status::sound_icon(a.volume, a.muted),
        a.volume as f32,
        a.muted,
        Act::IslVol,
        Act::CtlVol,
    )];
    if let Some(br) = st.leds.bright {
        list.push(("sun", br, false, Act::IslBright, Act::CtlBright));
    }
    let n = list.len() as i32;
    if b.w > b.h {
        // в ширину — широкие полосы строками; процент — внутри полосы, пока её тянут: над
        // пустой частью акцентом, над заполненной — цветом фона
        let rh = ((b.h - (n - 1) * 8) / n).clamp(18, 30);
        let y0 = b.y + (b.h - (n * rh + (n - 1) * 8)) / 2;
        let held = st
            .island
            .held
            .filter(|h| h.1.elapsed() < Duration::from_millis(1000))
            .map(|h| h.0);
        for (i, (icon, v, off, act, _)) in list.into_iter().enumerate() {
            let y = y0 + i as i32 * (rh + 8);
            let cy = y + rh / 2;
            ui.cv.icon(
                icon,
                b.x,
                cy - 7,
                2,
                if off { t.text_faint } else { t.text_dim },
            );
            let bright = icon == "sun";
            if !bright {
                ui.zone(R::new(b.x - 2, y, 20, rh), Act::VolMute, Cur::Pointer);
            }
            let bar = R::new(b.x + 22, y, b.w - 22, rh);
            blob(ui, bar, rh / 2, t.code_bg);
            let inner = bar;
            let fw = (inner.w as f32 * v.clamp(0.0, 1.0)).round() as i32;
            let fillc = if off { t.text_faint } else { t.red };
            let filled = R::new(inner.x, inner.y, fw, inner.h);
            ui.cv.push_clip(filled);
            blob(ui, bar, rh / 2, fillc);
            ui.cv.pop_clip();
            if held == Some(bright) {
                let txt = format!("{}", (v * 100.0).round());
                ui.cv
                    .push_clip(R::new(inner.x + fw, inner.y, inner.w - fw, inner.h));
                ui.text_center(PX, inner, &txt, fillc);
                ui.cv.pop_clip();
                ui.cv.push_clip(filled);
                ui.text_center(PX, inner, &txt, t.bg);
                ui.cv.pop_clip();
            }
            ui.zone(bar, act, Cur::Pointer);
        }
        return;
    }
    // в высоту — столбики снизу вверх
    let cw = ((b.w - (n - 1) * 10) / n).clamp(14, 36);
    let x0 = b.x + (b.w - (n * cw + (n - 1) * 10)) / 2;
    for (i, (icon, v, off, _, act)) in list.into_iter().enumerate() {
        let x = x0 + i as i32 * (cw + 10);
        let r = R::new(x, b.y, cw, b.h - 22);
        blob(ui, r, cw / 2, t.code_bg);
        let fh = (r.h as f32 * v.clamp(0.0, 1.0)).round() as i32;
        ui.cv.push_clip(R::new(r.x, r.bottom() - fh, r.w, fh));
        blob(ui, r, cw / 2, if off { t.text_faint } else { t.red });
        ui.cv.pop_clip();
        ui.zone(r, act, Cur::Pointer);
        ui.cv.icon(
            icon,
            x + (cw - 14) / 2,
            b.bottom() - 16,
            2,
            if off { t.text_faint } else { t.text_dim },
        );
        if icon != "sun" {
            ui.zone(
                R::new(x, b.bottom() - 20, cw, 20),
                Act::VolMute,
                Cur::Pointer,
            );
        }
    }
}

pub(crate) fn notifs(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let list = &st.notifs.history;
    ui.cv.icon(
        if st.quiet() { "bellx" } else { "bell" },
        b.x,
        b.y + 2,
        2,
        t.red,
    );
    ui.text_in(
        PX,
        R::new(b.x + 22, b.y, b.w - 22, 18),
        &crate::tf!("уведомления · {}", "notifications · {}", list.len()),
        t.text,
    );
    if list.is_empty() {
        ui.text_center(
            PX,
            R::new(b.x, b.y + 20, b.w, b.h - 20),
            "пусто",
            t.text_faint,
        );
    }
    let hide = st.auto_quiet();
    let mode = crate::notif::Mode::get(&st.set);
    let mut y = b.y + 26;
    for (n, count) in st.notifs.history_rows().into_iter().filter_map(|(n, k)| k.map(|k| (n, k))) {
        if y + 20 > b.bottom() {
            break;
        }
        if !mode.full() {
            let h = crate::notif::compact_h(n, !hide);
            if y + h > b.bottom() {
                break;
            }
            let badge = (count > 1).then(|| format!("×{count}"));
            let extra = badge.as_ref().map_or(0, |s| ui.w(PX, s) + 8);
            crate::notif::draw_compact(ui, n, !hide, R::new(b.x, y, b.w, h), extra);
            if let Some(badge) = badge {
                ui.text_right(PX, R::new(b.x, y, b.w, 18), &badge, t.text_faint);
            }
            y += h + 4;
            continue;
        }
        // «тихо само» (показ экрана): вместо текста звёздочки той же длины
        let (app, sum) = if hide {
            (stars(&n.app), stars(&n.summary))
        } else {
            (n.app.clone(), n.summary.clone())
        };
        let app = if count > 1 { format!("{app} ×{count}") } else { app };
        let aw = ui.text_in(PX, R::new(b.x, y, b.w / 3, 18), &app, t.text_faint);
        ui.text_in(
            PX,
            R::new(b.x + aw + 8, y, b.w - aw - 8, 18),
            &sum,
            t.text_dim,
        );
        y += 20;
    }
}

/// текст звёздочками: столько же знаков, пробелы на месте
fn stars(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_whitespace() { ' ' } else { '*' })
        .collect()
}

fn power(ui: &mut Ui, b: R) {
    let t = ui.t;
    // три кнопки, пока каждая не уже 28 px; теснее — только выключение
    let items: &[(&str, &str)] = if b.w >= 3 * 28 + 12 {
        &[("lock", "lock"), ("moon", "sleep"), ("power", "poweroff")]
    } else {
        &[("power", "poweroff")]
    };
    let n = items.len() as i32;
    let bw = ((b.w - (n - 1) * 6) / n).min(90);
    let bh = b.h.min(40);
    let x0 = b.x + (b.w - (n * bw + (n - 1) * 6)) / 2;
    for (i, (icon, act)) in items.iter().enumerate() {
        let r = R::new(x0 + i as i32 * (bw + 6), b.y + (b.h - bh) / 2, bw, bh);
        let off = *act == "poweroff";
        blob(ui, r, bh / 2, if ui.hover(r) { t.surface_hi } else { t.code_bg });
        crate::ctlpanel::icon_mid(ui, r, icon, 20, if off { t.alert } else { t.text_hi });
        ui.zone(r, if off { Act::Power } else { Act::ISys(act) }, Cur::Pointer);
    }
}

// ── события и раскрытие ─────────────────────────────────────────────────────

impl App {
    /// живое событие в островок (если включён и это событие выбрано); true — показано
    pub fn island_live(&mut self, l: Live) -> bool {
        if !on(&self.st.set) || self.st.locked {
            return false;
        }
        if !self.st.set.island_events.iter().any(|e| e == l.key()) {
            // выключенное в островке событие не уходит и в OSD
            return true;
        }
        // раскрыт — там и так всё видно
        if self.st.popup_is("island") {
            return true;
        }
        self.st.island.live = Some((l, Instant::now()));
        self.viz_sync();
        self.dirty(&crate::app::SKind::Bar);
        true
    }

    /// тик: событие отжило своё; курсор давно ушёл с раскрытого; зарядка
    pub fn island_tick(&mut self) {
        // режим выключили (в том числе правкой файла) — раскрытый не оставлять
        if !on(&self.st.set) && (self.st.popup_is("island") || self.st.island.live.is_some()) {
            self.close_island();
        }
        if let Some((l, at)) = &self.st.island.live {
            if at.elapsed() > l.dur(&self.st.set) {
                self.st.island.live = None;
                self.viz_sync();
                self.dirty(&crate::app::SKind::Bar);
            }
        }
        if closed(&self.st) {
            self.close_popup_now();
        }
        // свернувшийся обратно большой вид — забыть
        if self
            .st
            .island
            .big
            .as_ref()
            .is_some_and(|b| b.back && !big_k(&self.st.set, b).1)
        {
            self.st.island.big = None;
            self.dirty(&crate::app::SKind::Popup);
        }
        if self
            .st
            .island
            .held
            .is_some_and(|h| h.1.elapsed() > Duration::from_millis(1000))
        {
            self.st.island.held = None;
            self.dirty(&crate::app::SKind::Popup);
        }
        // открыто меню (трея, программы) — не сворачивать, пока его не закроют
        if self
            .st
            .island
            .leave
            .is_some_and(|t| t.elapsed() > Duration::from_millis(1200))
            && self.st.popup_is("island")
            && self.st.drop.is_none()
            && self.st.menu.is_none()
        {
            self.st.island.leave = None;
            self.close_popup();
        }
        let plugged = self.st.sys.bat.map(|b| b.plugged || b.charging);
        if let (Some(old), Some(now)) = (self.st.island.plugged, plugged) {
            if old != now {
                let pct = self.st.sys.bat.map_or(0, |b| b.pct);
                self.island_live(Live::Power(now, pct));
            }
        }
        self.st.island.plugged = plugged;
    }

    /// niri сменил стол в фокусе (old — прошлый id): на каком мониторе теперь
    pub fn island_ws(&mut self, old: Option<u64>) {
        let now = self
            .st
            .wm
            .ws
            .iter()
            .find(|w| w.focused)
            .map(|w| (w.id, w.output.clone()));
        if let (Some(o), Some((id, out))) = (old, now) {
            if o != id {
                self.island_live(Live::Ws(out));
            }
        }
    }

    /// пришло состояние bluetooth: кто подключился или отвалился
    pub fn island_bt(&mut self) {
        let now: Vec<(String, String)> = self
            .st
            .bt
            .devices
            .iter()
            .filter(|d| d.connected)
            .map(|d| (d.path.clone(), d.name.clone()))
            .collect();
        let old = std::mem::replace(&mut self.st.island.bt, now.clone());
        if self.st.started.elapsed() < Duration::from_secs(3) {
            return;
        }
        if let Some((_, n)) = now.iter().find(|d| !old.iter().any(|o| o.0 == d.0)) {
            self.island_live(Live::Bt(n.clone(), true));
        } else if let Some((_, n)) = old.iter().find(|d| !now.iter().any(|o| o.0 == d.0)) {
            self.island_live(Live::Bt(n.clone(), false));
        }
    }

    /// сменился трек показанного плеера
    pub fn island_track(&mut self, old_title: &str) {
        let m = &self.st.media;
        if m.title.is_empty()
            || m.title == old_title
            || self.st.started.elapsed() < Duration::from_secs(3)
        {
            return;
        }
        let l = Live::Track(m.title.clone(), m.artist.clone());
        self.island_live(l);
    }
}

// ── редактор во вкладке «бар» ───────────────────────────────────────────────

impl App {
    /// щелчки редактора островка и переключателя режима; true — обработано
    pub fn island_click(&mut self, a: &Act) -> bool {
        let s = &mut self.st.set;
        match a {
            Act::IslBig(k) => {
                // из свёрнутого (уведомления) — сперва раскрыть
                if !self.st.popup_is("island") || self.st.island.closing.is_some() {
                    let out = self.focus_out();
                    self.open_popup("island", &out, (0, 0));
                }
                self.st.island.big = Some(Big {
                    kind: k,
                    at: Instant::now(),
                    back: false,
                });
                self.st.island.fan_view = false;
                self.st.notif_scroll = 0;
                // большой плеер без плитки музыки — захвату звука тоже есть для кого работать
                self.viz_sync();
                match *k {
                    "load" => {
                        self.st.procs.sample();
                        // есть ли вентилятор ThinkPad — сейчас, а не по давнему опросу
                        if crate::features::FAN {
                            self.st.fan.sample();
                        }
                    }
                    "calendar" => {
                        self.st.cal_month = 0;
                        self.st.cal_pick = None;
                    }
                    // история показана — прочитано, как в календаре всплывашки
                    "notifs" => self.st.notifs.seen = Some(Instant::now()),
                    _ => {}
                }
                self.dirty(&crate::app::SKind::Popup);
                return true;
            }
            Act::IslTray => {
                // список трея меню под стрелкой: меню живёт рядом с раскрытым, не вместо него
                let Some((sid, px, _)) = self.ptr else {
                    return true;
                };
                let Some(s) = self.surfs.get(&sid) else {
                    return true;
                };
                let (x, out) = (s.margin.0 + px as i32 - 12, s.output.clone());
                let y = s.margin.1 + H + 2;
                let items: Vec<crate::menu::MItem> = crate::popups::tray_items(&self.st)
                    .filter(|it| !crate::popups::tray_in_bar(&self.st, it))
                    .map(|it| {
                        crate::menu::MItem::new(
                            &crate::popups::tray_name(&self.st, it),
                            "",
                            crate::menu::MAct::TrayOpen(it.service.clone()),
                        )
                    })
                    .collect();
                if items.is_empty() {
                    return true;
                }
                self.open_menu(crate::menu::MenuState::new(&out, x, y, "трей", items));
                return true;
            }
            Act::IslOpen(k) => {
                // окно значка посередине под островком; островок уступает ему место
                let out = self
                    .st
                    .popup
                    .as_ref()
                    .map(|p| p.out.clone())
                    .unwrap_or_else(|| self.focus_out());
                let (ow, _) = self.output_size(&out);
                self.close_popup_now();
                if *k == "walls" {
                    self.walls_at(&out, (ow / 2, 0), false);
                } else {
                    self.open_popup(k, &out, (ow / 2, 0));
                }
                return true;
            }
            Act::IslFanView => {
                self.st.island.fan_view = !self.st.island.fan_view;
                if self.st.island.fan_view {
                    self.st.fan.sample();
                } else {
                    self.st.procs.sample();
                }
                self.dirty(&crate::app::SKind::Popup);
                return true;
            }
            Act::IslBack => {
                if let Some(b) = self.st.island.big.as_mut() {
                    b.back = true;
                    b.at = Instant::now();
                }
                self.dirty(&crate::app::SKind::Popup);
                return true;
            }
            Act::IslSettings => {
                // как шестерёнка в баре: настройки открыты — закрыть (островок остаётся), нет —
                // открыть сразу на вкладке «бар», раскрытый уступает им место
                if self.st.settings_shown {
                    self.close_settings();
                } else {
                    self.close_popup();
                    self.open_settings_tab("bar");
                }
                self.dirty(&crate::app::SKind::Popup);
                return true;
            }
            Act::IslHang(h) => s.island_hang = *h,
            // щелчок по плитке из списка: на первое свободное место, тесно — самой маленькой
            Act::IslNew(k) => {
                let Some(info) = tile_info(k) else { return true };
                let spot = [(2, 2), (2, 1), info.2]
                    .into_iter()
                    .map(|(w, h)| (w.clamp(info.2 .0, info.3 .0), h.clamp(info.2 .1, info.3 .1)))
                    .find_map(|(w, h)| {
                        (0..MAX_ROWS * COLS)
                            .map(|c| (c % COLS, c / COLS, w, h))
                            .find(|p| fits(&s.island_tiles, None, p.0, p.1, w, h))
                    });
                let Some(at) = spot.filter(|_| !s.island_tiles.iter().any(|t| t.kind == *k)) else {
                    return true;
                };
                s.island_tiles.push(new_tile(k, at));
                compact(&mut s.island_tiles);
            }
            Act::IslDel(i) => {
                if *i < s.island_tiles.len() {
                    s.island_tiles.remove(*i);
                }
                compact(&mut s.island_tiles);
                self.st.isl_ed.gear = None;
            }
            Act::IslGear(i) => {
                self.st.isl_ed.add = false;
                self.st.isl_ed.gear = Some(*i);
                self.dirty_panels();
                return true;
            }
            Act::IslOpt(i, k) => {
                let Some(tile) = s.island_tiles.get_mut(*i) else {
                    return true;
                };
                match *k {
                    "gauge" => tile.opts.retain(|o| o != "number"),
                    "number" => {
                        if !tile.opts.iter().any(|o| o == "number") {
                            tile.opts.push("number".into());
                        }
                    }
                    k => match tile.opts.iter().position(|o| o == k) {
                        Some(p) => {
                            tile.opts.remove(p);
                        }
                        None => {
                            // в порядке списка счётчиков
                            let at = COUNTERS.iter().position(|c| c.0 == k).unwrap_or(0);
                            let p = tile
                                .opts
                                .iter()
                                .position(|o| {
                                    COUNTERS
                                        .iter()
                                        .position(|c| c.0 == o)
                                        .is_some_and(|j| j > at)
                                })
                                .unwrap_or(tile.opts.len());
                            tile.opts.insert(p, k.to_string());
                        }
                    },
                }
            }
            Act::IslSlotAdd(side) => {
                self.st.isl_ed.gear = None;
                self.st.isl_ed.add = false;
                self.st.isl_ed.slot_add = if self.st.isl_ed.slot_add == Some(*side) {
                    None
                } else {
                    Some(*side)
                };
                self.dirty_panels();
                return true;
            }
            Act::IslSlotNew(side, m) => {
                let l = if *side == 0 {
                    &mut s.island_left
                } else {
                    &mut s.island_right
                };
                if *m == "tray" {
                    *l = vec!["tray".into()];
                } else if l.len() < SLOT_MAX {
                    l.push(m.to_string());
                }
                self.st.isl_ed.slot_add = None;
            }
            Act::IslSlotDel(side, i) => {
                let l = if *side == 0 {
                    &mut s.island_left
                } else {
                    &mut s.island_right
                };
                if *i < l.len() {
                    l.remove(*i);
                }
            }
            Act::IslClose => {
                self.st.isl_ed.slot_add = None;
                self.st.isl_ed.gear = None;
                self.st.isl_ed.add = false;
                self.dirty_panels();
                return true;
            }
            Act::IslModAdd => {
                self.st.isl_ed.gear = None;
                self.st.isl_ed.add = !self.st.isl_ed.add;
                self.dirty_panels();
                return true;
            }
            Act::IslModNew(m) => {
                s.island_mods.push(m.to_string());
                self.st.isl_ed.add = false;
            }
            Act::IslModDel(i) => {
                if *i < s.island_mods.len() {
                    s.island_mods.remove(*i);
                }
            }
            Act::IslEvent(k) => match s.island_events.iter().position(|e| e == k) {
                Some(p) => {
                    s.island_events.remove(p);
                }
                None => s.island_events.push(k.to_string()),
            },
            _ => return false,
        }
        if !self.st.set.bar_island {
            self.close_island();
        }
        self.settings_changed();
        true
    }

    /// раскрытый островок закрыть (режим выключили)
    fn close_island(&mut self) {
        if self.st.popup_is("island") {
            self.close_popup();
        }
        self.st.island.live = None;
    }

    /// тащат в редакторе: плитку, её угол, новую из палитры или фишку свёрнутого
    pub fn island_drag(&mut self, a: &Act, zone: R, press: (f64, f64), x: f64, y: f64) {
        let (x, y) = (x as i32, y as i32);
        let s = &self.st.set;
        if self.st.isl_ed.drag.is_none() {
            let what = match a {
                Act::IslTile(i) => DragWhat::Move(*i),
                Act::IslSize(i) => DragWhat::Size(*i),
                Act::IslNew(k) => DragWhat::New(k),
                Act::IslMod(i) => {
                    DragWhat::Mod(Some(*i), s.island_mods.get(*i).cloned().unwrap_or_default())
                }
                _ => return,
            };
            // плитку держим за то место, где схватили; новую — за левый верх клетки
            let off = match what {
                DragWhat::New(_) => (12, 12),
                _ => (press.0 as i32 - zone.x, press.1 as i32 - zone.y),
            };
            self.st.isl_ed.gear = None;
            self.st.isl_ed.add = false;
            self.st.isl_ed.drag = Some(IDrag {
                what,
                x,
                y,
                off,
                cell: None,
                slot: None,
            });
        }
        let (gx, gy, cell, gap) = self.st.isl_ed.grid.get();
        let step = cell + gap;
        let n = (rows(&s.island_tiles) + 1).min(MAX_ROWS);
        let grid = R::new(gx - 24, gy - 24, COLS * step + 48, n * step + 48);
        let Some(d) = self.st.isl_ed.drag.as_mut() else {
            return;
        };
        (d.x, d.y) = (x, y);
        match &d.what {
            DragWhat::Move(_) | DragWhat::New(_) => {
                let (w, h) = match &d.what {
                    DragWhat::Move(i) => s.island_tiles.get(*i).map_or((1, 1), |t| (t.w, t.h)),
                    DragWhat::New(k) => tile_info(k).map_or((1, 1), |t| t.2),
                    _ => (1, 1),
                };
                let (px, py) = (x - d.off.0, y - d.off.1);
                d.cell = grid.contains(x as f64, y as f64).then(|| {
                    let cx = ((px - gx) as f32 / step as f32).round() as i32;
                    let cy = ((py - gy) as f32 / step as f32).round() as i32;
                    (
                        cx.clamp(0, COLS - w),
                        cy.clamp(0, (MAX_ROWS - h).max(0)),
                        w,
                        h,
                    )
                });
            }
            DragWhat::Size(i) => {
                if let Some(t) = s.island_tiles.get(*i) {
                    let info = tile_info(&t.kind).map_or(((1, 1), (COLS, 4)), |x| (x.2, x.3));
                    let left = gx + t.x * step;
                    let top = gy + t.y * step;
                    let w = ((x - left + gap) as f32 / step as f32).ceil() as i32;
                    let h = ((y - top + gap) as f32 / step as f32).ceil() as i32;
                    let w = w.clamp(info.0 .0, info.1 .0.min(COLS - t.x));
                    let h = h.clamp(info.0 .1, info.1 .1.min(MAX_ROWS - t.y));
                    d.cell = Some((t.x, t.y, w, h));
                }
            }
            DragWhat::Mod(..) => {
                let row = self.st.isl_ed.chip_row.get();
                let near = R::new(row.x - 20, row.y - 30, row.w + 40, row.h + 60);
                let lines = self.st.isl_ed.lines.get();
                // по строкам: всё выше строки курсора и левее его в ней
                d.slot = near.contains(x as f64, y as f64).then(|| {
                    self.st
                        .isl_ed
                        .chips
                        .borrow()
                        .iter()
                        .filter(|r| {
                            if lines {
                                r.cy() < y
                            } else {
                                r.bottom() < y || (r.y <= y && r.x + r.w / 2 < x)
                            }
                        })
                        .count()
                });
            }
        }
        self.dirty_panels();
    }

    /// отпустили: положить, если место свободно; плитку или фишку мимо — убрать
    pub fn island_drop(&mut self) {
        let Some(d) = self.st.isl_ed.drag.take() else {
            return;
        };
        let s = &mut self.st.set;
        match d.what {
            DragWhat::Move(i) | DragWhat::Size(i) => match d.cell {
                Some((x, y, w, h)) => {
                    if fits(&s.island_tiles, Some(i), x, y, w, h) {
                        if let Some(t) = s.island_tiles.get_mut(i) {
                            (t.x, t.y, t.w, t.h) = (x, y, w, h);
                        }
                    }
                }
                None if matches!(d.what, DragWhat::Move(_)) => {
                    if i < s.island_tiles.len() {
                        s.island_tiles.remove(i);
                    }
                }
                None => {}
            },
            DragWhat::New(k) => {
                if let Some((x, y, w, h)) = d.cell {
                    if fits(&s.island_tiles, None, x, y, w, h) {
                        s.island_tiles.push(new_tile(k, (x, y, w, h)));
                    }
                }
            }
            DragWhat::Mod(from, name) => {
                if let Some(f) = from {
                    if f < s.island_mods.len() {
                        s.island_mods.remove(f);
                    }
                }
                if let Some(slot) = d.slot {
                    let at = slot.min(s.island_mods.len());
                    s.island_mods.insert(at, name);
                }
            }
        }
        compact(&mut s.island_tiles);
        self.settings_changed();
        self.dirty_panels();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles() {
        let mut s = Settings::default();
        // по умолчанию плитки не налезают друг на друга и влезают в сетку
        let d = s.island_tiles.clone();
        validate(&mut s);
        assert_eq!(s.island_tiles, d);
        let t = |kind: &str, x, y, w, h| ITile {
            kind: kind.into(),
            x,
            y,
            w,
            h,
            opts: vec![],
        };
        // чужая плитка, наложение, размер сверх предела, ниже последней строки
        s.island_tiles = vec![
            t("music", 0, 0, 2, 2),
            t("nope", 2, 0, 1, 1),
            t("clock", 1, 1, 1, 1),
            t("sound", 3, 2, 9, 9),
            t("power", 0, 5, 2, 1),
        ];
        validate(&mut s);
        let kinds: Vec<&str> = s.island_tiles.iter().map(|t| t.kind.as_str()).collect();
        assert_eq!(kinds, ["music", "sound"]);
        // «звук» обрезан до 2×2 и сдвинут в сетку; остаётся в своих строках — пустых между нет
        let snd = &s.island_tiles[1];
        assert_eq!((snd.x, snd.y, snd.w, snd.h), (2, 2, 2, 2));
        assert!(!fits(&s.island_tiles, None, 1, 1, 1, 1));
        assert!(fits(&s.island_tiles, None, 0, 2, 2, 2));
        assert!(!fits(&s.island_tiles, None, 0, 3, 4, 2));
        assert_eq!(rows(&s.island_tiles), 4);
        // целиком пустая строка убирается
        let mut gap = vec![t("music", 0, 0, 2, 1), t("clock", 0, 2, 1, 1)];
        compact(&mut gap);
        assert_eq!(gap[1].y, 1);
    }

    #[test]
    fn plate_grows_smoothly_and_looks_right() {
        let mut f = crate::font::Fonts::new();
        for (light, hang) in [(false, true), (true, false)] {
            let mut st = State::new(Settings::default(), Default::default());
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            st.set.island_hang = hang;
            st.media.title = "Everything In Its Right Place".into();
            st.media.artist = "Radiohead".into();
            (st.sys.cpu, st.sys.mem, st.sys.temp) = (0.42, 0.6, 61.0);
            let (w, h) = panel_size(&st);
            let mut icons = crate::icons::Icons::new("hicolor");
            let mut frame = |st: &State, name: &str, bar: bool| {
                let mut px = vec![0u32; (w * h) as usize];
                let mut ui = Ui {cv: crate::gfx::Canvas::new(&mut px, w, h), f: &mut f, ic: &mut icons, t: st.t,
                    zones: vec![], ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr};
                if bar { draw_bar(&mut ui, st, "", w, H); } else { draw_panel(&mut ui, st, "", w, h); }
                let anim = ui.anim;
                drop(ui);
                if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                    let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                        let p = px[(y as i32 * w + x as i32) as usize];
                        image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                    });
                    img.save(format!("{dir}/island-{name}-{light}.png")).unwrap();
                }
                (px.iter().filter(|p| **p >> 24 > 0).count(), anim)
            };
            let shut = frame(&st, "bar", true).0;
            let mut last = shut;
            for (ms, name) in [(60, "grow"), (160, "mid"), (600, "open")] {
                st.island.open_at = Some(Instant::now() - Duration::from_millis(ms));
                let (n, anim) = frame(&st, name, false);
                assert!(n > last, "{name}: плашка растёт");
                assert_eq!(anim, name != "open", "{name}");
                last = n;
            }
            st.island.closing = Some(Instant::now() - Duration::from_secs(1));
            // свернулась до полосы бара
            let n = frame(&st, "shut", false).0;
            assert!((n as i32 - shut as i32).abs() < 40, "{n} {shut}");
            st.island.closing = None;
            st.island.big = Some(Big { kind: "music", at: Instant::now() - Duration::from_secs(2), back: false });
            frame(&st, "music", false);
            st.island.big = Some(Big { kind: "load", at: Instant::now() - Duration::from_secs(2), back: false });
            frame(&st, "load", false);
            (st.fan.present, st.fan.level, st.fan.cpu, st.fan.rpm) = (true, "3".into(), Some(62.0), Some(3100));
            for i in 0..200 {
                st.fan.h_temp.push(55.0 + (i as f32 / 20.0).sin() * 8.0);
                st.fan.h_level.push((2 + i / 80) as f32);
            }
            st.island.fan_view = true;
            frame(&st, "fan", false);
            st.island.big = Some(Big { kind: "notifs", at: Instant::now() - Duration::from_secs(2), back: false });
            st.notifs.history.push(crate::notif::fake_note(Instant::now()));
            frame(&st, "notifs", false);
        }
    }
}
