// Снегопад на столе: круглые снежинки в три слоя глубины (дальние мельче, тусклее и медленнее),
// ветер порывами, сугроб у нижнего края и шапки на виджетах с подложкой и значках стола; курсор
// расталкивает снег, резкое движение мыши закручивает его следом, а проведённый по сугробу или
// шапке курсор раскидывает снег. Сугроб и шапки невысокие и понемногу тают.
//
// Поверхность — во весь монитор, на слое обоев сразу над ними и под значками стола (или, «над
// значками», на нижнем слое поверх виджетов) — окна программ всегда выше. Рисуется она мимо общего
// пути render.rs: два буфера в физических пикселях, в каждом стирается только то, что он показывал
// в прошлый раз, и композитору отдаются только сменившиеся клетки — кадр стоит десятки
// микросекунд, а не перерисовку экрана. Кадры — своим таймером (15 / 30 / 60 / частота монитора);
// стол закрыт окнами или окном на весь экран, экран заперт — снег замирает и не считается.
//
// Вид — снег, дождь, гроза, листья, сакура, по сезону или по погоде (MODES). Всё рисуется гладко:
// снежинка — кружок, струя — тающая черта, лист — лист. Настройки — во вкладке «стол».

use crate::app::{App, SKind};
use crate::fxset::View;
use crate::gfx::{C, R};
use calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_shm;

pub const MODES: &[(&str, &str)] = &[
    ("off", "выкл"),
    ("snow", "снег"),
    ("rain", "дождь"),
    ("storm", "гроза — дождь с молниями"),
    ("leaves", "листья"),
    ("sakura", "сакура"),
    (
        "season",
        "по сезону — зимой снег, весной сакура, осенью листья",
    ),
    ("weather", "по погоде — что идёт за окном"),
];

/// что падает
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Kind {
    #[default]
    Snow,
    Rain,
    Leaves,
    Sakura,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Snow => "снег",
            Kind::Rain => "дождь",
            Kind::Leaves => "листья",
            Kind::Sakura => "сакура",
        }
    }
    /// сколько частиц от снежной плотности
    fn share(self) -> f32 {
        match self {
            Kind::Snow => 1.0,
            Kind::Rain => 1.6,
            Kind::Leaves => 0.22,
            Kind::Sakura => 0.32,
        }
    }
}

/// имя вида для настроек (fxset): гроза — свои настройки, хоть это и дождь
pub fn kind_id(k: Kind, storm: bool) -> &'static str {
    match (k, storm) {
        (Kind::Rain, true) => "storm",
        (Kind::Rain, false) => "rain",
        (Kind::Leaves, _) => "leaves",
        (Kind::Sakura, _) => "sakura",
        _ => "snow",
    }
}

/// настройки того, что идёт сейчас (ничего не идёт — снега)
pub fn prefs<'a>(st: &View<'a>) -> &'a crate::fxset::Precip {
    crate::fxset::get(
        st.cfg,
        kind(st).map(|(k, s)| kind_id(k, s)).unwrap_or("snow"),
    )
}

/// свой цвет из настроек вида: None — цвет вида по умолчанию
fn custom_color(st: &View<'_>) -> Option<C> {
    let c = &prefs(st).color;
    if c == "accent" {
        Some(st.t.red)
    } else {
        crate::theme::parse_hex(c).map(|v| C(0xff00_0000 | v))
    }
}

/// что идёт сейчас по режиму: вид и гроза ли (молнии); None — ничего
pub fn kind(st: &View<'_>) -> Option<(Kind, bool)> {
    // превью в настройках показывает свою подвкладку, что бы ни шло на столе
    let mode = match st.force {
        Some(id) => id,
        None => st.cfg.snow_mode.as_str(),
    };
    match mode {
        "snow" => Some((Kind::Snow, false)),
        "rain" => Some((Kind::Rain, false)),
        "storm" => Some((Kind::Rain, true)),
        "leaves" => Some((Kind::Leaves, false)),
        "sakura" => Some((Kind::Sakura, false)),
        "season" => match hikari_px::time::local_now().mon {
            12 | 1 | 2 => Some((Kind::Snow, false)),
            3..=5 => Some((Kind::Sakura, false)),
            9..=11 => Some((Kind::Leaves, false)),
            _ => None,
        },
        "weather" if st.weather.at > 0 => match st.weather.code {
            71..=77 | 85 | 86 => Some((Kind::Snow, false)),
            95..=99 => Some((Kind::Rain, true)),
            51..=67 | 80..=82 => Some((Kind::Rain, false)),
            _ => None,
        },
        _ => None,
    }
}

/// дождь: скорость падения слоёв (px/с), длина струйки, яркость
const RAIN_VY: [(f32, f32); 3] = [(420.0, 520.0), (600.0, 760.0), (850.0, 1050.0)];
const RAIN_LEN: [i32; 3] = [5, 8, 12];
const RAIN_ALPHA: [f32; 3] = [0.3, 0.5, 0.75];
/// листья и лепестки: скорость падения, размер клетки
const LEAF_VY: [(f32, f32); 3] = [(16.0, 26.0), (28.0, 40.0), (44.0, 58.0)];
const LEAF_SIZE: [f32; 3] = [3.0, 5.0, 7.0];
const LEAF_ALPHA: [f32; 3] = [0.55, 0.8, 1.0];
const LEAVES: [u32; 5] = [0xd9822b, 0xc0392b, 0xe5b437, 0x9c5a2b, 0xb5651d];
const PETALS: [u32; 3] = [0xf7c6d9, 0xf4a7c1, 0xffe0ec];
/// сколько листьев лежит одновременно
const REST_MAX: usize = 160;
pub const FPS: &[(&str, &str)] = &[
    ("15", "15 кадров"),
    ("30", "30 кадров"),
    ("60", "60 кадров"),
    ("0", "как у монитора"),
];

/// слои глубины: размер клетки (логические px), скорость падения от и до (px/с), доля ветра,
/// яркость, доля снежинок
const SIZE: [f32; 3] = [1.0, 2.0, 3.0];
const VY: [(f32, f32); 3] = [(14.0, 22.0), (26.0, 38.0), (44.0, 62.0)];
const WIND: [f32; 3] = [0.45, 0.75, 1.0];
const ALPHA: [f32; 3] = [0.42, 0.7, 0.95];
const SHARE: [f32; 3] = [0.45, 0.35, 0.20];

/// сугроб: колонка, высшая точка; шапки — то же
const DC: i32 = 3;
const DRIFT_MAX: f32 = 24.0;
const CC: i32 = 2;
const CAP_MAX: f32 = 6.0;
/// шапка на объекте обоев: он крупнее виджета — и снега держит больше
const OBJ_CAP_MAX: f32 = 9.0;
/// лужи дождя: вода по колонке, px; высыхание, px/с
const PUDDLE_MAX: f32 = 4.0;
const DRY: f32 = 0.12;
/// таяние, px/с: полный сугроб без снега сходит минут за десять
const MELT: f32 = 0.04;
/// сколько высоты даёт севшая снежинка (на её площадь)
const PILE: f32 = 2.5;
/// курсор: радиус, где снежинки обтекают, и где их подхватывает порыв
const PUSH_R: f32 = 70.0;
const GUST_R: f32 = 130.0;

struct Flake {
    x: f32,
    y: f32,
    vy: f32,
    /// покачивание: размах (px/с), частота, фаза
    sway: f32,
    freq: f32,
    ph: f32,
    /// толчок курсора и порыва: гаснет сам
    ix: f32,
    iy: f32,
    layer: u8,
    /// взлетела из сугроба: сядет — исчезнет, а не начнёт сверху
    extra: bool,
    /// сколько снега она унесла (px² площади): сядет — вернёт ровно столько, из ничего не растёт
    mass: f32,
    /// цвет листа или лепестка (номер в палитре); наклон струйки дождя (px вбок на px вниз)
    col: u8,
    slant: f32,
}

/// лёгший лист или лепесток: где, цвет, размер, сколько лежит
struct Rest {
    x: f32,
    y: f32,
    col: u32,
    size: f32,
    age: f32,
}

/// брызга дождя: летит и падает доли секунды
struct Spark {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
}

/// капля, стекающая по боку объекта обоев: сторона (−1 — левый край, 1 — правый), скорость, срок
struct Runner {
    x: f32,
    y: f32,
    side: f32,
    vy: f32,
    life: f32,
}

struct Cap {
    r: R,
    cols: Vec<f32>,
    /// предел высоты по колонкам: к краям подложки шапка сходит на нет
    max: Vec<f32>,
    /// земля по колонкам: у виджета одинаковая, у объекта обоев — по контуру
    gnd: Vec<f32>,
    /// через какой уступ земли снег ещё пересыпается к соседу
    step: f32,
}

/// верх нижнего бара: от, до по x, высота верха, радиус скругления углов (px)
type Ledge = (i32, i32, i32, i32);

/// плавный спуск к краю: 0 у самого края, 1 — дальше len px
fn taper(d: f32, len: f32) -> f32 {
    let t = (d / len).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// снег одного монитора
#[derive(Default)]
struct Field {
    w: i32,
    h: i32,
    flakes: Vec<Flake>,
    /// сугроб по колонкам; земля под каждой (низ экрана или верх бара по его скруглению) и предел
    drift: Vec<f32>,
    gnd: Vec<f32>,
    dmax: Vec<f32>,
    ledge: Option<Ledge>,
    caps: Vec<Cap>,
    /// заслон обоев (cutout::occlusion): уровни по клеткам, столбцов, от чего посчитан
    occ: Vec<u8>,
    occ_cols: i32,
    occ_key: (u64, u64, i32, i32, bool, i32),
    /// шапка по верхнему контуру объекта обоев (из той же карты заслона)
    ocap: Option<Cap>,
    /// бока объекта по рядам клеток: левый и правый край (px); дальний план — куски рядов для молнии
    edges: Vec<Option<(f32, f32)>>,
    far: Vec<R>,
    kind: Kind,
    /// предел сугроба (или воды) по середине, от которого посчитан dmax
    dmax_top: f32,
    rest: Vec<Rest>,
    sparks: Vec<Spark>,
    runners: Vec<Runner>,
}

/// шапка по верху объекта: в каждой колонке земля — первая сверху клетка объекта (уровень 2),
/// сглаженная медианой (пряди волос не дают зубцов). На крутых склонах снег не держится: предел
/// высоты падает с крутизной до нуля; у края экрана сверху и мимо объекта — тоже ноль
fn object_cap(occ: &[u8], cols: i32, h: i32, hmul: f32) -> Option<Cap> {
    let cell = crate::cutout::OCC_CELL;
    if cols <= 0 || occ.is_empty() || cell != CC {
        return None;
    }
    let rows = occ.len() as i32 / cols;
    let raw: Vec<Option<f32>> = (0..cols)
        .map(|i| {
            (0..rows)
                .find(|&j| occ[(j * cols + i) as usize] >= 2)
                .map(|j| (j * cell) as f32)
        })
        .collect();
    let x0 = raw.iter().position(|g| g.is_some())?;
    let x1 = raw.iter().rposition(|g| g.is_some())? + 1;
    let n = x1 - x0;
    let g: Vec<Option<f32>> = (x0..x1)
        .map(|i| {
            raw[i]?;
            let mut v: Vec<f32> = (i.saturating_sub(3)..(i + 4).min(raw.len()))
                .filter_map(|k| raw[k])
                .collect();
            v.sort_by(|a, b| a.total_cmp(b));
            Some(v[v.len() / 2])
        })
        .collect();
    // и среднее по соседям: ступеньки медианы сглаживаются в склон
    let g: Vec<Option<f32>> = (0..n)
        .map(|i| {
            let y = g[i]?;
            let v: Vec<f32> = (i.saturating_sub(2)..(i + 3).min(n))
                .filter_map(|k| g[k])
                .filter(|v| (v - y).abs() < 12.0)
                .collect();
            Some(v.iter().sum::<f32>() / v.len() as f32)
        })
        .collect();
    let hf = h as f32;
    let gnd: Vec<f32> = g.iter().map(|v| v.unwrap_or(hf)).collect();
    let max = (0..n)
        .map(|i| {
            let Some(y) = g[i] else { return 0.0 };
            // крутизна по соседям через две колонки: на 1 px вбок сколько вниз
            let side = |k: Option<usize>| k.and_then(|k| g.get(k).copied().flatten()).unwrap_or(hf);
            let (l, r) = (side(i.checked_sub(4)), side(Some(i + 4)));
            let slope = (l - y).abs().max((r - y).abs()) / (4 * CC) as f32;
            let flat = (1.0 - slope / 1.6).clamp(0.0, 1.0);
            if y < 4.0 {
                0.0
            } else {
                OBJ_CAP_MAX * hmul * flat.sqrt()
            }
        })
        .collect();
    let top = gnd.iter().copied().fold(hf, f32::min);
    let r = R::new(
        x0 as i32 * CC,
        top as i32,
        n as i32 * CC,
        (hf - top).max(1.0) as i32,
    );
    Some(Cap {
        r,
        cols: vec![0.0; n],
        max,
        gnd,
        step: 8.0,
    })
}

impl Field {
    /// карта заслона под нынешние обои, маску и размер; пересчёт — только когда что-то сменилось
    fn sync_occ(&mut self, st: &View<'_>, shared: bool) {
        let on = shared && st.cut.data.is_some();
        let hmul = prefs(st).height;
        let key = (
            st.cut.job,
            st.wall_stamp,
            self.w,
            self.h,
            on,
            (hmul * 10.0) as i32,
        );
        if key == self.occ_key {
            return;
        }
        self.occ_key = key;
        (self.occ, self.occ_cols) = if on {
            crate::cutout::occlusion(st, self.w, self.h)
        } else {
            (vec![], 0)
        };
        // объект сменился — снег с прошлого слетел
        self.ocap = object_cap(&self.occ, self.occ_cols, self.h, hmul);
        // бока объекта по рядам и дальний план (уровень 0) кусками рядов
        let (cols, cell) = (self.occ_cols.max(1), crate::cutout::OCC_CELL);
        let rows = if self.occ.is_empty() {
            0
        } else {
            self.occ.len() as i32 / cols
        };
        self.edges = (0..rows)
            .map(|j| {
                let row = &self.occ[(j * cols) as usize..((j + 1) * cols) as usize];
                let l = row.iter().position(|v| *v >= 2)?;
                let r = row.iter().rposition(|v| *v >= 2)?;
                Some(((l as i32 * cell) as f32, ((r + 1) as i32 * cell) as f32))
            })
            .collect();
        self.far.clear();
        for j in 0..rows {
            let row = &self.occ[(j * cols) as usize..((j + 1) * cols) as usize];
            let mut i = 0;
            while i < row.len() {
                if row[i] != 0 {
                    i += 1;
                    continue;
                }
                let a = i;
                while i < row.len() && row[i] == 0 {
                    i += 1;
                }
                // ряд ниже — тот же кусок: вытянуть его, а не плодить прямоугольники
                let r = R::new(a as i32 * cell, j * cell, (i - a) as i32 * cell, cell);
                match self
                    .far
                    .iter_mut()
                    .rev()
                    .take(64)
                    .find(|q| q.x == r.x && q.w == r.w && q.bottom() == r.y)
                {
                    Some(q) => q.h += cell,
                    None => self.far.push(r),
                }
            }
        }
    }

    /// сколько слоёв снега спрятано в точке (логические px)
    fn hidden(&self, x: f32, y: f32) -> u8 {
        if self.occ.is_empty() || x < 0.0 || y < 0.0 {
            return 0;
        }
        let (i, j) = (
            x as i32 / crate::cutout::OCC_CELL,
            y as i32 / crate::cutout::OCC_CELL,
        );
        if i >= self.occ_cols {
            return 0;
        }
        self.occ
            .get((j * self.occ_cols + i) as usize)
            .copied()
            .unwrap_or(0)
    }
}

/// буфер поверхности и то, что в нём нарисовано (это и стирается, когда он снова пойдёт в дело)
struct SBuf {
    b: Buffer,
    painted: Vec<R>,
}

struct Bufs {
    size: (i32, i32),
    list: Vec<SBuf>,
    /// что показывает последний отданный кадр: его клетки тоже меняются
    shown: Vec<R>,
}

#[derive(Clone, Copy)]
struct Cursor {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

#[derive(Default)]
pub struct Snow {
    fields: HashMap<String, Field>,
    bufs: HashMap<u32, Bufs>,
    timer: Option<calloop::RegistrationToken>,
    rng: u64,
    /// время снегопада (ветер), прошлый кадр
    t: f32,
    at: Option<Instant>,
    /// курсор: монитор, место, когда; скорость (сглаженная)
    ptr: Option<(String, f32, f32, Instant)>,
    pv: (f32, f32),
    /// гроза и частота кадров — отдельно для каждого выхода
    lightning: HashMap<String, Lightning>,
    frames: HashMap<String, Instant>,
    /// площадь для числа снежинок не меньше этой (превью)
    min_area: f32,
    /// с каких пор стол под поверхностью закрыт окнами (по поверхностям)
    hid: HashMap<u32, Instant>,
    /// прозрачная точка вместо буферов (snow_free)
    dots: HashMap<u32, Buffer>,
}

#[derive(Default)]
struct Lightning {
    flash: Option<f32>,
    next: f32,
}

/// стол закрыт дольше — два полноэкранных буфера отдаются, на их месте прозрачная точка
const HIDE_FREE: Duration = Duration::from_secs(3);

/// яркость молнии по времени от начала: вспышка, провал, вторая и угасание
fn flash_k(t: f32) -> f32 {
    match t {
        t if t < 0.07 => 1.0,
        t if t < 0.14 => 0.15,
        t if t < 0.22 => 0.75,
        t if t < 0.7 => 0.75 * (1.0 - (t - 0.22) / 0.48),
        _ => 0.0,
    }
}

impl Snow {
    /// буферы поверхностей — прочь (их пересоздают), снег мониторов остаётся
    pub fn drop_bufs(&mut self) {
        self.bufs.clear();
        self.dots.clear();
    }

    fn update_flash(&mut self, out: &str, st: &View<'_>, dt: f32) {
        if !kind(st).is_some_and(|k| k.1) {
            self.lightning.remove(out);
            return;
        }
        let mut l = self.lightning.remove(out).unwrap_or_default();
        match l.flash {
            Some(t) if t + dt > 0.7 => l.flash = None,
            Some(t) => l.flash = Some(t + dt),
            None => {
                l.next -= dt;
                if l.next <= 0.0 {
                    l.flash = Some(0.0);
                    l.next = (6.0 + self.rnd() * 14.0) / prefs(st).flash_rate.max(0.1);
                }
            }
        }
        self.lightning.insert(out.to_string(), l);
    }

    fn flash(&self, out: &str, st: &View<'_>) -> f32 {
        self.lightning.get(out).and_then(|l| l.flash)
            .map(flash_k).unwrap_or(0.0) * prefs(st).flash_bright
    }

    fn rnd(&mut self) -> f32 {
        if self.rng == 0 {
            self.rng = (Instant::now().elapsed().as_nanos() as u64)
                ^ 0x9e37_79b9_7f4a_7c15
                ^ (std::process::id() as u64) << 17;
        }
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        ((x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32) / (1u64 << 24) as f32
    }

    fn flake(&mut self, kind: Kind, w: f32, h: f32, layer: u8, anywhere: bool) -> Flake {
        let l = layer as usize;
        let (lo, hi) = match kind {
            Kind::Snow => VY[l],
            Kind::Rain => RAIN_VY[l],
            Kind::Leaves | Kind::Sakura => LEAF_VY[l],
        };
        let vy = lo + (hi - lo) * self.rnd();
        let x = self.rnd() * (w + 120.0) - 60.0;
        let y = if anywhere {
            self.rnd() * h
        } else {
            -4.0 - self.rnd() * 40.0
        };
        let (sway, freq) = match kind {
            Kind::Snow => (6.0 + self.rnd() * 14.0, 0.5 + self.rnd() * 1.1),
            Kind::Rain => (0.0, 0.0),
            // листья кружат шире и медленнее
            Kind::Leaves | Kind::Sakura => (24.0 + self.rnd() * 36.0, 0.35 + self.rnd() * 0.6),
        };
        let col = match kind {
            Kind::Leaves => (self.rnd() * LEAVES.len() as f32) as u8,
            Kind::Sakura => (self.rnd() * PETALS.len() as f32) as u8,
            _ => 0,
        };
        Flake {
            x,
            y,
            vy,
            sway,
            freq,
            ph: self.rnd() * std::f32::consts::TAU,
            ix: 0.0,
            iy: 0.0,
            layer,
            extra: false,
            mass: 0.0,
            col,
            slant: 0.0,
        }
    }
}

/// идёт ли снег по настройке и времени года
pub fn on(st: &View<'_>) -> bool {
    if !crate::features::WEATHER || st.flow_platform.pause_wallpaper {
        return false;
    }
    kind(st).is_some()
}

/// ветер: три синуса разных периодов — затишья и порывы то влево, то вправо
fn wind(t: f32) -> f32 {
    24.0 * ((t * 0.05).sin() * 0.6 + (t * 0.13 + 1.3).sin() * 0.3 + (t * 0.37 + 2.1).sin() * 0.15)
}

fn colors(st: &View<'_>) -> C {
    custom_color(st).unwrap_or(C::hex(0xf2f6ff))
}

impl App {
    /// поверхности снега: по одной на монитор, пока он идёт; слой — по «над значками». Под значками
    /// снег должен быть создан раньше стола, над ними — позже виджетов: иначе пересоздаётся
    pub fn sync_snow(&mut self) {
        let outputs: Vec<_> = self.output_names().into_iter()
            .filter(|out| on(&View::new(&self.st, out))).collect();
        for id in self.find(&SKind::Snow) {
            if !outputs.contains(&self.surfs[&id].output) {
                self.destroy(id);
            }
        }
        self.st.snow.fields.retain(|out, _| outputs.contains(out));
        self.st.snow.frames.retain(|out, _| outputs.contains(out));
        self.st.snow.lightning.retain(|out, _| outputs.contains(out));
        self.st.snow.bufs.retain(|id, _| self.surfs.contains_key(id));
        self.st.snow.dots.retain(|id, _| self.surfs.contains_key(id));
        self.st.snow.hid.retain(|id, _| self.surfs.contains_key(id));
        if outputs.is_empty() {
            self.st.snow.fields.clear();
            self.st.snow.at = None;
            self.st.snow.bufs.clear();
            self.st.snow.dots.clear();
            self.st.snow.hid.clear();
            if let Some(t) = self.st.snow.timer.take() {
                self.handle.remove(t);
            }
            return;
        }
        let mut desk_redo = false;
        for out in outputs {
            let over = prefs(&View::new(&self.st, &out)).over;
            let side = if over { "over" } else { "under" };
            let have = self.find_on(&SKind::Snow, &out);
            let stale = have.is_some_and(|id| {
                let s = &self.surfs[&id];
                // над значками: виджет, созданный позже, оказался бы над снегом
                s.anchor_side != side
                    || (over
                        && self.surfs.iter().any(|(i, w)| {
                            *i > id
                                && w.output == out
                                && matches!(w.kind, SKind::Widget(_))
                                && !w.closing
                        }))
            });
            if have.is_some() && !stale {
                continue;
            }
            if let Some(id) = have {
                self.destroy(id);
            }
            self.st.snow.bufs.retain(|k, _| Some(*k) != have);
            self.st.snow.dots.retain(|k, _| Some(*k) != have);
            self.st.snow.hid.retain(|k, _| Some(*k) != have);
            let layer = if over {
                Layer::Bottom
            } else {
                Layer::Background
            };
            // во весь экран (-1): координаты — экранные, как у стола и виджетов
            // под значками — в фон обзора вместе с обоями (hikari-wall): в обзоре осадки одни на все
            // столы, а не своя копия на каждом
            let ns = if over {
                "hikari-snow"
            } else {
                crate::atmo::WALL_NS
            };
            let id = self.mk(
                SKind::Snow,
                &out,
                layer,
                ns,
                Anchor::all(),
                (0, 0),
                (0, 0, 0, 0),
                -1,
                KeyboardInteractivity::None,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.anchor_side = side.into();
                // над значками мышь — сквозь снег, к виджетам и столу; под ними — к снегу (курсор
                // расталкивает его), если стола нет, а есть — курсор знает стол
                if over {
                    s.pass_through(&self.compositor);
                }
                s.layer.commit();
            }
            // под значками: стол, созданный раньше, теперь под снегом — заново, над ним
            if !over && self.find_on(&SKind::Desk, &out).is_some() {
                for d in self.find(&SKind::Desk) {
                    self.destroy(d);
                }
                desk_redo = true;
            }
        }
        if desk_redo {
            self.sync_desk();
        }
        if self.st.snow.timer.is_none() {
            let t = self
                .handle
                .insert_source(
                    Timer::from_duration(Duration::from_millis(30)),
                    |_, _, app: &mut App| {
                        let next = app.snow_frame();
                        TimeoutAction::ToDuration(next)
                    },
                )
                .ok();
            self.st.snow.timer = t;
        }
    }

    /// кадров в секунду по настройке выбранного выхода
    fn snow_fps(&self, out: &str) -> u32 {
        match self.st.set.fx_for(out).snow_fps {
            0 => {
                let hz = self
                    .outputs
                    .outputs()
                    .filter_map(|o| self.outputs.info(&o))
                    .filter(|i| i.name.as_deref() == Some(out))
                    .filter_map(|i| i.modes.iter().find(|m| m.current).map(|m| m.refresh_rate))
                    .max()
                    .unwrap_or(60_000);
                ((hz as f32 / 1000.0).round() as u32).clamp(15, 240)
            }
            f => f.clamp(5, 240),
        }
    }

    /// стол этого монитора не виден: окно на весь экран или окна закрывают его целиком
    pub(crate) fn snow_covered(&self, out: &str, w: i32, h: i32) -> bool {
        if self.st.locked {
            return true;
        }
        if self.st.wm.overview {
            return false;
        }
        if self.st.game.fullscreen && self.focus_out() == out {
            return true;
        }
        let Some(ws) = self.st.wm.active_ws(out) else {
            return false;
        };
        // колонки ленты: ширина — самого широкого окна в ней, высота — сумма окон
        let mut cols: Vec<(u32, f64, f64)> = vec![];
        for (k, win) in self
            .st
            .wm
            .windows_on(ws.id)
            .iter()
            .filter(|w| !w.floating)
            .enumerate()
        {
            let c = win.layout.col.map(|c| c.0).unwrap_or(10_000 + k as u32);
            let (ww, wh) = win.layout.size;
            match cols.iter_mut().find(|e| e.0 == c) {
                Some(e) => {
                    e.1 = e.1.max(ww);
                    e.2 += wh;
                }
                None => cols.push((c, ww, wh)),
            }
        }
        let tw: f64 = cols.iter().map(|c| c.1).sum();
        let th = cols.iter().map(|c| c.2).fold(0.0, f64::max);
        tw >= w as f64 * 0.9 && th >= h as f64 * 0.8
    }

    /// курсор над столом этого монитора: место на экране (снег, стол, виджет)
    fn snow_ptr(&self) -> Option<(String, f32, f32)> {
        let (sid, x, y) = self.ptr?;
        let s = self.surfs.get(&sid)?;
        if !matches!(s.kind, SKind::Snow | SKind::Desk | SKind::Widget(_)) {
            return None;
        }
        Some((
            s.output.clone(),
            s.applied.0 as f32 + x as f32,
            s.applied.1 as f32 + y as f32,
        ))
    }

    /// нижний бар, на который ложится сугроб: плашка без тени, верхние углы скруглены; островок и
    /// верхний бар — нет (снег уходит за низ экрана)
    fn snow_ledge(&self, out: &str, w: i32, h: i32) -> Option<Ledge> {
        let s = &self.st.set;
        if crate::island::on(s) || !crate::bar::low(s) || self.bar_reserve_bottom(out) == 0 {
            return None;
        }
        if crate::bar::strip(s) {
            return Some((0, w, h - crate::bar::thick(s), 0));
        }
        let (m, side, bh) = crate::bar::geo(s, w);
        let shadow = if s.bar_float { crate::bar::SHADE } else { 0 };
        Some((side, w - side - shadow, h - m - bh, s.num("bar_radius") * 2))
    }

    /// на что садится снег: подложки виджетов и значки стола этого монитора
    fn snow_obstacles(&self, out: &str) -> Vec<R> {
        let mut v = vec![];
        for s in self.surfs.values() {
            let SKind::Widget(id) = s.kind else { continue };
            if s.output != out || s.closing || s.fresh {
                continue;
            }
            // без подложки шапке не на что лечь
            if !self.st.set.widgets.iter().any(|w| w.id == id && w.frame) {
                continue;
            }
            // подложка: ниже места под всплытие появления, без полей под тень
            v.push(R::new(
                s.applied.0,
                s.applied.1 + crate::widgets::RISE,
                s.w - 4,
                s.h - crate::widgets::RISE - 4,
            ));
        }
        if self.find_on(&SKind::Desk, out).is_some() {
            v.extend(crate::desk::icon_rects(&self.st));
        }
        v.retain(|r| r.w >= 6 && r.h > 0);
        v
    }

    /// кадр снега: шаг на всех мониторах, где стол виден, и отрисовка. Возвращает, когда следующий
    fn snow_frame(&mut self) -> Duration {
        if self.find(&SKind::Snow).is_empty() {
            return Duration::from_secs(1);
        }
        let now = Instant::now();
        let mut sn = std::mem::take(&mut self.st.snow);
        let dt = sn
            .at
            .map_or(0.0, |a| now.duration_since(a).as_secs_f32())
            .min(0.1);
        sn.at = Some(now);
        // курсор: скорость по сдвигу с прошлого кадра, сглаженная
        let p = self.snow_ptr();
        let cur = match (&p, &sn.ptr) {
            (Some((o, x, y)), Some((po, px, py, pt))) if o == po => {
                let d = now.duration_since(*pt).as_secs_f32().max(0.001);
                let k = (dt * 12.0).min(1.0);
                sn.pv.0 += ((x - px) / d - sn.pv.0) * k;
                sn.pv.1 += ((y - py) / d - sn.pv.1) * k;
                Some((
                    o.clone(),
                    Cursor {
                        x: *x,
                        y: *y,
                        vx: sn.pv.0,
                        vy: sn.pv.1,
                    },
                ))
            }
            (Some((o, x, y)), _) => {
                sn.pv = (0.0, 0.0);
                Some((
                    o.clone(),
                    Cursor {
                        x: *x,
                        y: *y,
                        vx: 0.0,
                        vy: 0.0,
                    },
                ))
            }
            _ => None,
        };
        sn.ptr = p.map(|(o, x, y)| (o, x, y, now));
        let ids: Vec<u32> = self.find(&SKind::Snow);
        let mut active = false;
        let mut resync = false;
        let mut next = Duration::from_secs(1);
        for id in ids {
            let Some(s) = self.surfs.get(&id) else {
                continue;
            };
            if !s.configured || s.w <= 0 || s.h <= 0 {
                continue;
            }
            let (out, w, h) = (s.output.clone(), s.w, s.h);
            let fx = View::new(&self.st, &out);
            if !on(&fx) {
                resync = true;
                continue;
            }
            if s.anchor_side == "over"
                && self.surfs.iter().any(|(i, x)| {
                    *i > id && x.output == out && matches!(x.kind, SKind::Widget(_)) && !x.closing
                })
            {
                resync = true;
            }
            // вид осадков сменился (сезон, погода), а с ним и слой: над значками или под ними
            if (s.anchor_side == "over") != prefs(&fx).over {
                resync = true;
            }
            if self.snow_covered(&out, w, h) {
                sn.frames.remove(&out);
                let since = *sn.hid.entry(id).or_insert(now);
                if now.duration_since(since) >= HIDE_FREE && sn.bufs.contains_key(&id) {
                    self.snow_free(&mut sn, id);
                }
                continue;
            }
            sn.hid.remove(&id);
            active = true;
            let interval = Duration::from_micros(1_000_000 / self.snow_fps(&out) as u64);
            let elapsed = sn.frames.get(&out).map(|at| now.duration_since(*at));
            if let Some(wait) = elapsed.and_then(|t| interval.checked_sub(t)) {
                if wait > Duration::from_micros(500) {
                    next = next.min(wait);
                    continue;
                }
            }
            next = next.min(interval);
            let dt = elapsed.map_or(0.0, |t| t.as_secs_f32()).min(0.1);
            sn.frames.insert(out.clone(), now);
            // без сугробов садиться не на что
            let obst = self.snow_obstacles(&out);
            let c = cur.as_ref().filter(|c| c.0 == out).map(|c| c.1);
            let ledge = self.snow_ledge(&out, w, h);
            step(&mut sn, &fx, &out, w, h, ledge, dt, &obst, c);
            if let Some(f) = sn.fields.get_mut(&out) {
                f.sync_occ(&fx, crate::wall::shared_image(&self.st, &out));
            }
            sn.update_flash(&out, &fx, dt);
            self.snow_draw(&mut sn, id);
        }
        if active {
            sn.t += dt;
        } else {
            // всё замерло: дальше счёт с места, без скачка
            sn.at = None;
        }
        self.st.snow = sn;
        if resync {
            self.sync_snow();
        }
        let _ = self.conn.flush();
        if active {
            next.saturating_sub(now.elapsed()).max(Duration::from_millis(1))
        } else {
            Duration::from_millis(400)
        }
    }

    /// стол давно закрыт: буферы снега — прочь. Остаётся прозрачная точка 1×1, растянутая на весь
    /// экран (viewport); откроют стол — snow_draw заведёт буферы заново. Без viewport точку не
    /// растянуть — тогда буферы остаются
    fn snow_free(&mut self, sn: &mut Snow, id: u32) {
        let Some(s) = self.surfs.get_mut(&id) else {
            return;
        };
        let Some(vp) = &s.viewport else { return };
        let Ok(mut pool) = SlotPool::new(4, &self.shm) else {
            return;
        };
        let Ok((b, bytes)) = pool.create_buffer(1, 1, 4, wl_shm::Format::Argb8888) else {
            return;
        };
        bytes.fill(0);
        let surf = s.layer.wl_surface().clone();
        vp.set_destination(s.w.max(1), s.h.max(1));
        let _ = b.attach_to(&surf);
        surf.damage_buffer(0, 0, 1, 1);
        s.layer.commit();
        // старый пул уходит вместе с буферами; новый держит точку, пока она на экране
        s.pool = Some(pool);
        sn.bufs.remove(&id);
        // буфер точки жив, пока жив пул: держать и его
        sn.dots.insert(id, b);
    }

    /// отдать кадр поверхности: в свободный буфер, стерев в нём прошлое, с повреждением только
    /// сменившихся клеток
    fn snow_draw(&mut self, sn: &mut Snow, id: u32) {
        let Some(s) = self.surfs.get_mut(&id) else {
            return;
        };
        let Some(f) = sn.fields.get(&s.output) else {
            return;
        };
        let scale = if s.viewport.is_some() { s.scale } else { 1.0 };
        let (pw, ph) = crate::gfx::phys(s.w, s.h, scale);
        let fx = View::new(&self.st, &s.output);
        let flash = sn.flash(&s.output, &fx);
        let bufs = sn.bufs.entry(id).or_insert(Bufs {
            size: (0, 0),
            list: vec![],
            shown: vec![],
        });
        if bufs.size != (pw, ph) || s.pool.is_none() {
            bufs.list.clear();
            bufs.shown.clear();
            bufs.size = (pw, ph);
            let need = (pw * ph * 4) as usize;
            s.pool = SlotPool::new(need * 2, &self.shm).ok();
            let Some(pool) = s.pool.as_mut() else { return };
            for _ in 0..2 {
                if let Ok((b, bytes)) = pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888)
                {
                    bytes.fill(0);
                    bufs.list.push(SBuf { b, painted: vec![] });
                }
            }
        }
        let Some(pool) = s.pool.as_mut() else { return };
        // свободный буфер: тот, что композитор уже отпустил; оба заняты — кадр пропускается
        let Some(i) = (0..bufs.list.len()).find(|&i| bufs.list[i].b.canvas(pool).is_some()) else {
            return;
        };
        let sb = &mut bufs.list[i];
        let Some(bytes) = sb.b.canvas(pool) else {
            return;
        };
        let px: &mut [u32] = unsafe {
            std::slice::from_raw_parts_mut(bytes.as_mut_ptr() as *mut u32, bytes.len() / 4)
        };
        for r in sb.painted.drain(..) {
            fill(px, pw, ph, r, 0);
        }
        let mut painted = vec![];
        render(f, &fx, px, pw, ph, scale as f32, flash, &mut painted);
        let surf = s.layer.wl_surface().clone();
        // мелких клеток — сотни за кадр, и композитор тратит на каждую отдельный проход;
        // крупными плитками выходит в десятки раз меньше прямоугольников при той же картинке
        let dmg = coarse(bufs.shown.iter().chain(painted.iter()), pw, ph);
        for r in &dmg {
            surf.damage_buffer(r.x, r.y, r.w, r.h);
        }
        sb.painted = painted.clone();
        bufs.shown = painted;
        if let Some(vp) = &s.viewport {
            vp.set_destination(s.w.max(1), s.h.max(1));
        }
        let _ = sb.b.attach_to(&surf);
        s.layer.commit();
        // точка, стоявшая вместо буферов, больше не на экране
        sn.dots.remove(&id);
    }
}

/// превью в настройках (fxprev.rs): свой снегопад размером с кадр, тем же шагом и той же
/// отрисовкой, что на столе. px — w×h, ARGB с умноженной альфой, стирается здесь же
pub fn preview(sn: &mut Snow, st: &View<'_>, w: i32, h: i32, dt: f32, px: &mut [u32], shared: bool) {
    px.fill(0);
    if kind(st).is_none() || w <= 0 || h <= 0 {
        sn.fields.clear();
        sn.lightning.clear();
        return;
    }
    sn.min_area = 1920.0 * 1080.0 * 0.3;
    step(sn, st, "preview", w, h, None, dt, &[], None);
    if let Some(f) = sn.fields.get_mut("preview") {
        f.sync_occ(st, shared);
    }
    sn.update_flash("preview", st, dt);
    sn.t += dt;
    let Some(f) = sn.fields.get("preview") else {
        return;
    };
    let flash = sn.flash("preview", st);
    let mut painted = vec![];
    render(f, st, px, w, h, 1.0, flash, &mut painted);
}

/// шаг снега монитора: ветер, курсор, падение, сугроб и шапки
#[allow(clippy::too_many_arguments)]
fn step(
    sn: &mut Snow,
    st: &View<'_>,
    out: &str,
    w: i32,
    h: i32,
    ledge: Option<Ledge>,
    dt: f32,
    obst: &[R],
    cur: Option<Cursor>,
) {
    let p = prefs(st);
    let speed = p.speed.clamp(0.2, 3.0);
    let (wf, hf) = (w as f32, h as f32);
    let mut f = sn.fields.remove(out).unwrap_or_default();
    let (kind, _) = kind(st).unwrap_or_default();
    // сменился вид осадков: прошлые частицы — прочь, новые сразу по всему экрану
    if f.kind != kind {
        f.kind = kind;
        // сугроб не становится лужей: земля и шапки — с нуля
        f.drift.iter_mut().for_each(|v| *v = 0.0);
        for c in f.caps.iter_mut().chain(f.ocap.iter_mut()) {
            c.cols.iter_mut().for_each(|v| *v = 0.0);
        }
        f.flakes.clear();
        f.rest.clear();
        f.sparks.clear();
        f.runners.clear();
    }
    let snow = kind == Kind::Snow;
    let fresh = f.w != w || f.h != h;
    if fresh {
        f.w = w;
        f.h = h;
        f.drift = vec![0.0; (w / DC + 1) as usize];
        f.gnd = vec![hf; f.drift.len()];
        f.dmax = vec![DRIFT_MAX; f.drift.len()];
        f.ledge = None;
        f.flakes.clear();
    }
    // земля по колонкам: над баром — его верх, в углах опущенный по скруглению, к концам плашки
    // сугроб сходит на нет; мимо бара — низ экрана
    let top_max = match kind {
        Kind::Snow => DRIFT_MAX * p.height,
        Kind::Rain => PUDDLE_MAX * p.height,
        _ => 0.0,
    };
    if fresh || f.ledge != ledge || f.dmax_top != top_max {
        f.dmax_top = top_max;
        for i in 0..f.drift.len() {
            let cx = (i as i32 * DC + DC / 2) as f32;
            let (g, mx) = match ledge {
                Some((x0, x1, top, rad)) if cx >= x0 as f32 && cx < x1 as f32 => {
                    let d = (cx - x0 as f32).min(x1 as f32 - cx);
                    let r = rad as f32;
                    let dip = if d < r {
                        r - (r * r - (r - d) * (r - d)).max(0.0).sqrt()
                    } else {
                        0.0
                    };
                    (top as f32 + dip, top_max * taper(d, 18.0 + r))
                }
                _ => (hf, top_max),
            };
            // земля ушла (бар спрятался, сдвинулся) — снег с неё тоже
            if (f.gnd[i] - g).abs() > 0.5 {
                f.drift[i] = 0.0;
            }
            f.gnd[i] = g;
            f.dmax[i] = mx;
        }
        f.ledge = ledge;
    }
    // сколько снежинок: плотность на площадь экрана (500 на 1080p при полной)
    // (превью в настройках считает площадь не меньше своей: в маленьком кадре иначе пусто)
    let area = (wf * hf).max(sn.min_area);
    let want = (p.density.clamp(0.0, 1.0) * 500.0 * kind.share() * area / (1920.0 * 1080.0))
        .round() as usize;
    let mut have = [0usize; 3];
    for fl in f.flakes.iter().filter(|f| !f.extra) {
        have[fl.layer as usize] += 1;
    }
    for l in 0..3u8 {
        let n = (want as f32 * SHARE[l as usize]).round() as usize;
        let k = have[l as usize];
        if k < n {
            for _ in k..n {
                let fl = sn.flake(kind, wf, hf, l, true);
                f.flakes.push(fl);
            }
        } else if k > n {
            let mut drop = k - n;
            f.flakes.retain(|fl| {
                if drop > 0 && fl.layer == l && !fl.extra {
                    drop -= 1;
                    false
                } else {
                    true
                }
            });
        }
    }
    // шапки: по месту препятствия; сдвинули виджет — шапка с него слетела
    let mut caps = Vec::with_capacity(obst.len());
    for r in obst {
        match f.caps.iter().position(|c| c.r == *r) {
            Some(i) => caps.push(f.caps.swap_remove(i)),
            None => {
                let n = (r.w / CC).max(1) as usize;
                let max = (0..n)
                    .map(|i| {
                        let cx = (i as i32 * CC + CC / 2) as f32;
                        CAP_MAX * p.height * taper(cx.min(r.w as f32 - cx), 8.0)
                    })
                    .collect();
                caps.push(Cap {
                    r: *r,
                    cols: vec![0.0; n],
                    max,
                    gnd: vec![r.y as f32; n],
                    step: 3.0,
                })
            }
        }
    }
    f.caps = caps;
    // таяние
    // без сугробов: что лежало — сразу прочь, снег идёт насквозь
    if !p.ground {
        f.drift.iter_mut().for_each(|v| *v = 0.0);
    }
    // не снег — сугробы и шапки сходят быстро
    let melt = dt
        * match kind {
            Kind::Snow => MELT,
            Kind::Rain => DRY,
            _ => MELT * 25.0,
        };
    for (v, mx) in f.drift.iter_mut().zip(&f.dmax) {
        *v = (*v - melt).clamp(0.0, *mx);
    }
    for c in f.caps.iter_mut().chain(f.ocap.iter_mut()) {
        for v in c.cols.iter_mut() {
            *v = (*v - melt * 1.5).max(0.0);
        }
    }
    // курсор по сугробу или шапке — снег разлетается
    let mut kicked: Vec<(f32, f32, f32)> = vec![];
    if let Some(c) = cur {
        let sp = (c.vx * c.vx + c.vy * c.vy).sqrt();
        if sp > 120.0 {
            let take = |cols: &mut [f32],
                        gnd: &[f32],
                        x0: f32,
                        cw: f32,
                        kicked: &mut Vec<(f32, f32, f32)>| {
                let ci = ((c.x - x0) / cw) as i32;
                let reach = (18.0 / cw).ceil() as i32;
                for i in (ci - reach).max(0)..(ci + reach + 1).min(cols.len() as i32) {
                    let base = gnd[i as usize];
                    let v = &mut cols[i as usize];
                    let top = base - *v;
                    if *v <= 0.0 || c.y < top - 8.0 || c.y > base + 4.0 {
                        continue;
                    }
                    let d = ((x0 + (i as f32 + 0.5) * cw) - c.x).abs();
                    let k = (1.0 - d / 18.0).max(0.0);
                    let t = (k * sp * dt * 0.06).min(*v);
                    *v -= t;
                    if t > 0.0 {
                        kicked.push((x0 + i as f32 * cw, top, t * cw));
                    }
                }
            };
            take(&mut f.drift, &f.gnd, 0.0, DC as f32, &mut kicked);
            for cap in f.caps.iter_mut().chain(f.ocap.iter_mut()) {
                if c.x >= cap.r.x as f32 - 18.0 && c.x < cap.r.right() as f32 + 18.0 {
                    take(
                        &mut cap.cols,
                        &cap.gnd,
                        cap.r.x as f32,
                        CC as f32,
                        &mut kicked,
                    );
                }
            }
        }
    }
    // унесённое — поровну на взлетевшие снежинки (не больше шести за кадр, не мельче точки)
    let total: f32 = kicked.iter().map(|k| k.2).sum();
    let n_kick = kicked.len().min(6).min((total / 2.0) as usize);
    let step_k = if n_kick > 0 { kicked.len() / n_kick } else { 1 };
    for &(x, y, _) in kicked.iter().step_by(step_k.max(1)).take(n_kick) {
        let mut fl = sn.flake(Kind::Snow, wf, hf, 2, false);
        fl.x = x + sn.rnd() * 4.0;
        fl.y = y - 2.0;
        let c = cur.unwrap_or(Cursor {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
        });
        fl.ix = c.vx * 0.35 + (sn.rnd() - 0.5) * 80.0;
        fl.iy = -(120.0 + sn.rnd() * 160.0);
        fl.extra = true;
        fl.mass = total / n_kick as f32;
        f.flakes.push(fl);
    }
    let wind = wind(sn.t) * speed * p.wind;
    let decay = (-1.8 * dt).exp();
    let mut respawn: Vec<usize> = vec![];
    let mut gone: Vec<usize> = vec![];
    for (i, fl) in f.flakes.iter_mut().enumerate() {
        let l = fl.layer as usize;
        if let Some(c) = cur {
            let (dx, dy) = (fl.x - c.x, fl.y - c.y);
            let d2 = dx * dx + dy * dy;
            if d2 < GUST_R * GUST_R {
                let d = d2.sqrt().max(1.0);
                // обтекают курсор: дальние слои — слабее, они «за стеклом»
                if d < PUSH_R {
                    let k = 1.0 - d / PUSH_R;
                    let push = k * k * 900.0 * dt * (0.4 + 0.3 * l as f32);
                    fl.ix += dx / d * push;
                    fl.iy += dy / d * push * 0.6;
                }
                // порыв от мыши: несёт следом и закручивает поперёк хода
                let k = (1.0 - d / GUST_R) * dt;
                let side = if dx * c.vy - dy * c.vx > 0.0 {
                    1.0
                } else {
                    -1.0
                };
                fl.ix += c.vx * k * 2.2 - c.vy * k * 0.9 * side;
                fl.iy += c.vy * k * 1.2 + c.vx * k * 0.9 * side;
            }
        }
        fl.ix *= decay;
        fl.iy *= decay;
        fl.ph += fl.freq * dt;
        let py = fl.y;
        // дождь косит ветром сильнее и не качается; листья — шире
        let vx = match kind {
            Kind::Snow => wind * WIND[l] + fl.ph.sin() * fl.sway + fl.ix,
            Kind::Rain => wind * WIND[l] * 4.0 + fl.ix,
            Kind::Leaves | Kind::Sakura => wind * WIND[l] * 1.5 + fl.ph.sin() * fl.sway + fl.ix,
        };
        fl.slant = vx / (fl.vy * speed).max(1.0);
        fl.x += vx * dt;
        fl.y += (fl.vy * speed + fl.iy) * dt;
        if fl.x < -60.0 {
            fl.x += wf + 120.0;
        } else if fl.x > wf + 60.0 {
            fl.x -= wf + 120.0;
        }
        if fl.y < -80.0 && fl.extra {
            gone.push(i);
            continue;
        }
        let size = match kind {
            Kind::Snow => SIZE[l] * p.size,
            Kind::Rain => 1.0,
            Kind::Leaves | Kind::Sakura => LEAF_SIZE[l] * p.size,
        };
        let land = |fl: &Flake| fl.x >= 0.0 && fl.x < wf;
        // садятся ближние и средние, дальние уходят за край. Снег — только при сугробах; на шапки
        // виджетов из снега — одни ближние
        if l >= 1 && land(fl) {
            let mut sat = false;
            let wcaps = if l == 2 || !snow {
                &mut f.caps[..]
            } else {
                &mut []
            };
            let nw = wcaps.len();
            for (k, cap) in wcaps.iter_mut().chain(f.ocap.iter_mut()).enumerate() {
                let r = cap.r;
                if fl.x < r.x as f32 || fl.x >= r.right() as f32 {
                    continue;
                }
                let ci = (((fl.x - r.x as f32) / CC as f32) as usize).min(cap.cols.len() - 1);
                let top = cap.gnd[ci] - cap.cols[ci];
                if !(py + size <= top && fl.y + size > top) {
                    continue;
                }
                let steep = cap.max[ci] < 0.5;
                match kind {
                    // шапки выключены или склон, где снег не держится, — летит дальше
                    Kind::Snow if steep || !p.caps => continue,
                    Kind::Snow => {
                        let area = if fl.extra {
                            fl.mass
                        } else {
                            size * size * PILE
                        };
                        pile(
                            &mut cap.cols,
                            &cap.gnd,
                            &cap.max,
                            ci,
                            area / CC as f32,
                            cap.step,
                        );
                    }
                    // о бок объекта: капля стекает по нему (не каждая), о верх — брызги
                    Kind::Rain if steep && k >= nw => {
                        if p.runs && sn.rnd() < 0.35 {
                            if let Some((le, re)) = f
                                .edges
                                .get((fl.y as i32 / crate::cutout::OCC_CELL).max(0) as usize)
                                .copied()
                                .flatten()
                            {
                                let side = if fl.x - le < re - fl.x { -1.0 } else { 1.0 };
                                f.runners.push(Runner {
                                    x: fl.x,
                                    y: top,
                                    side,
                                    vy: 30.0 + sn.rnd() * 50.0,
                                    life: 1.5 + sn.rnd() * 3.0,
                                });
                            }
                        } else {
                            continue;
                        }
                    }
                    Kind::Rain if steep || !p.splash => continue,
                    Kind::Rain => {
                        for _ in 0..2 + (sn.rnd() * 2.0) as usize {
                            f.sparks.push(Spark {
                                x: fl.x,
                                y: top - 1.0,
                                vx: (sn.rnd() - 0.5) * 120.0 + fl.slant * 40.0,
                                vy: -(60.0 + sn.rnd() * 90.0),
                                age: 0.0,
                            });
                        }
                    }
                    Kind::Leaves | Kind::Sakura if steep || !p.caps => continue,
                    Kind::Leaves | Kind::Sakura => {
                        let col = if kind == Kind::Leaves {
                            LEAVES[fl.col as usize % LEAVES.len()]
                        } else {
                            PETALS[fl.col as usize % PETALS.len()]
                        };
                        f.rest.push(Rest {
                            x: fl.x,
                            y: top - size,
                            col,
                            size,
                            age: 0.0,
                        });
                    }
                }
                sat = true;
                break;
            }
            if sat {
                if fl.extra {
                    gone.push(i)
                } else {
                    respawn.push(i)
                }
                continue;
            }
            // земля: низ экрана или верх бара (со снегом — верх сугроба)
            let ci = ((fl.x / DC as f32) as usize).min(f.drift.len() - 1);
            let ground = f.gnd[ci] - f.drift[ci];
            // без сугробов, луж и листьев на земле — пролетает за край
            if fl.y + size >= ground && p.ground {
                match kind {
                    Kind::Snow => {
                        let area = if fl.extra {
                            fl.mass
                        } else {
                            size * size * PILE
                        };
                        pile(&mut f.drift, &f.gnd, &f.dmax, ci, area / DC as f32, 3.0);
                    }
                    Kind::Rain => {
                        // вода в лужу; брызги — над баром всегда, у низа экрана изредка
                        pile(&mut f.drift, &f.gnd, &f.dmax, ci, 0.35 / DC as f32, 3.0);
                        if p.splash && (f.gnd[ci] < hf - 1.0 || sn.rnd() < 0.3) {
                            for _ in 0..2 {
                                f.sparks.push(Spark {
                                    x: fl.x,
                                    y: ground - 1.0,
                                    vx: (sn.rnd() - 0.5) * 120.0,
                                    vy: -(50.0 + sn.rnd() * 80.0),
                                    age: 0.0,
                                });
                            }
                        }
                    }
                    Kind::Leaves | Kind::Sakura => {
                        let col = if kind == Kind::Leaves {
                            LEAVES[fl.col as usize % LEAVES.len()]
                        } else {
                            PETALS[fl.col as usize % PETALS.len()]
                        };
                        f.rest.push(Rest {
                            x: fl.x,
                            y: ground - size,
                            col,
                            size,
                            age: 0.0,
                        });
                    }
                }
                if fl.extra {
                    gone.push(i)
                } else {
                    respawn.push(i)
                }
                continue;
            }
        }
        if fl.y > hf + 4.0 {
            if fl.extra {
                gone.push(i)
            } else {
                respawn.push(i)
            }
        }
    }
    // брызги: летят и падают, четверть секунды
    for sp in f.sparks.iter_mut() {
        sp.age += dt;
        sp.vy += 700.0 * dt;
        sp.x += sp.vx * dt;
        sp.y += sp.vy * dt;
    }
    f.sparks.retain(|sp| sp.age < 0.28);
    if f.sparks.len() > 400 {
        let n = f.sparks.len() - 400;
        f.sparks.drain(..n);
    }
    // капли по боку объекта: вниз по краю силуэта; край ушёл (сорвалась) — пропадает
    let edges = std::mem::take(&mut f.edges);
    f.runners.retain_mut(|r| {
        r.life -= dt;
        r.vy = (r.vy + 25.0 * dt).min(160.0);
        r.y += r.vy * dt;
        let Some((le, re)) = edges
            .get((r.y as i32 / crate::cutout::OCC_CELL).max(0) as usize)
            .copied()
            .flatten()
        else {
            return false;
        };
        let nx = if r.side < 0.0 { le - 1.0 } else { re };
        if (nx - r.x).abs() > 10.0 {
            return false;
        }
        r.x = nx;
        r.life > 0.0 && r.y < hf
    });
    f.edges = edges;
    // лёгшие листья: лежат и тают; шапку сдвинули — те, что на ней, всё равно доживут свой срок
    for r in f.rest.iter_mut() {
        r.age += dt;
    }
    f.rest.retain(|r| r.age < p.lie);
    if f.rest.len() > REST_MAX {
        let n = f.rest.len() - REST_MAX;
        f.rest.drain(..n);
    }
    for i in respawn {
        let l = f.flakes[i].layer;
        f.flakes[i] = sn.flake(kind, wf, hf, l, false);
    }
    for i in gone.into_iter().rev() {
        f.flakes.swap_remove(i);
    }
    sn.fields.insert(out.to_string(), f);
}

/// снежинка села в колонку i: высота растёт до предела колонки, лишнее осыпается к соседям
/// (крутизна — 2 px на колонку). Сравниваются верхи снега, а не высоты: земля под колонками разная;
/// через уступ выше step (конец бара) снег не пересыпается
fn pile(cols: &mut [f32], gnd: &[f32], max: &[f32], i: usize, amount: f32, step: f32) {
    cols[i] = (cols[i] + amount).min(max[i]);
    let n = cols.len();
    for _ in 0..2 {
        for j in (i.saturating_sub(6))..(i + 7).min(n) {
            for k in [j.wrapping_sub(1), j + 1] {
                if k >= n || (gnd[k] - gnd[j]).abs() > step {
                    continue;
                }
                // насколько верх у j выше, чем у k
                let d = (gnd[k] - cols[k]) - (gnd[j] - cols[j]);
                if d > 2.0 {
                    let m = ((d - 2.0) * 0.5)
                        .min(cols[j])
                        .min((max[k] - cols[k]).max(0.0));
                    cols[j] -= m;
                    cols[k] += m;
                }
            }
        }
    }
}

/// плитка повреждения, физические px
const TILE: i32 = 32;

/// повреждение кадра плитками TILE: занятые плитки ряда — полосой, одинаковые полосы соседних
/// рядов — одним прямоугольником
fn coarse<'a>(rs: impl Iterator<Item = &'a R>, pw: i32, ph: i32) -> Vec<R> {
    let tile = TILE;
    let (cols, rows) = ((pw + tile - 1) / tile, (ph + tile - 1) / tile);
    if cols <= 0 || rows <= 0 {
        return vec![];
    }
    let mut on = vec![false; (cols * rows) as usize];
    for r in rs {
        let (x0, y0) = (r.x.max(0) / tile, r.y.max(0) / tile);
        let (x1, y1) = (
            ((r.x + r.w).min(pw) - 1) / tile,
            ((r.y + r.h).min(ph) - 1) / tile,
        );
        for ty in y0..=y1.min(rows - 1) {
            for tx in x0..=x1.min(cols - 1) {
                on[(ty * cols + tx) as usize] = true;
            }
        }
    }
    // полосы рядов: (ряд, от, до)
    let mut out: Vec<R> = vec![];
    let mut open: Vec<(i32, i32, usize)> = vec![]; // от, до, индекс в out — полосы прошлого ряда
    for ty in 0..rows {
        let mut next = vec![];
        let mut tx = 0;
        while tx < cols {
            if !on[(ty * cols + tx) as usize] {
                tx += 1;
                continue;
            }
            let a = tx;
            while tx < cols && on[(ty * cols + tx) as usize] {
                tx += 1;
            }
            let (x, w) = (a * tile, (tx * tile).min(pw) - a * tile);
            let h = ((ty + 1) * tile).min(ph) - ty * tile;
            match open.iter().find(|o| o.0 == a && o.1 == tx) {
                Some(&(_, _, i)) => {
                    out[i].h += h;
                    next.push((a, tx, i));
                }
                None => {
                    out.push(R::new(x, ty * tile, w, h));
                    next.push((a, tx, out.len() - 1));
                }
            }
        }
        open = next;
    }
    out
}

fn fill(px: &mut [u32], pw: i32, ph: i32, r: R, c: u32) {
    let x0 = r.x.max(0);
    let x1 = (r.x + r.w).min(pw);
    let y0 = r.y.max(0);
    let y1 = (r.y + r.h).min(ph);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for y in y0..y1 {
        let row = (y * pw) as usize;
        px[row + x0 as usize..row + x1 as usize].fill(c);
    }
}

/// полупрозрачный прямоугольник поверх того, что уже в буфере (c — с умноженной альфой)
fn blend(px: &mut [u32], pw: i32, r: R, c: u32) {
    let a = 255 - (c >> 24);
    for y in r.y..r.bottom() {
        let row = (y * pw) as usize;
        for p in &mut px[row + r.x as usize..row + r.right() as usize] {
            let d = *p;
            let mix = |s: u32| (((d >> s) & 255) * a / 255 + ((c >> s) & 255)).min(255) << s;
            *p = mix(24) | mix(16) | mix(8) | mix(0);
        }
    }
}

/// цвет c поверх точки, видимый на долю k
fn over(px: &mut u32, c: C, k: f32) {
    let v = c.alpha((c.0 >> 24) as f32 / 255.0 * k).premul();
    let (a, d) = (255 - (v >> 24), *px);
    let mix = |s: u32| (((d >> s) & 255) * a / 255 + ((v >> s) & 255)).min(255) << s;
    *px = mix(24) | mix(16) | mix(8) | mix(0);
}

/// Гладкая фигура в рамке (x0, y0)–(x1, y1): cover — какая доля точки закрыта. Возвращает занятое место
fn shape(px: &mut [u32], (pw, ph): (i32, i32), at: [f32; 4], c: C, cover: impl Fn(f32, f32) -> f32) -> Option<R> {
    let (x0, y0) = ((at[0].floor() as i32 - 1).max(0), (at[1].floor() as i32 - 1).max(0));
    let (x1, y1) = ((at[2].ceil() as i32 + 1).min(pw), (at[3].ceil() as i32 + 1).min(ph));
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            let k = cover(x as f32 + 0.5, y as f32 + 0.5).min(1.0);
            if k > 0.01 {
                over(&mut px[(y * pw + x) as usize], c, k);
            }
        }
    }
    Some(R::new(x0, y0, x1 - x0, y1 - y0))
}

/// круглая снежинка: середина (x, y), радиус r
fn dot(px: &mut [u32], size: (i32, i32), (x, y): (f32, f32), r: f32, c: C) -> Option<R> {
    shape(px, size, [x - r, y - r, x + r, y + r], c, |a, b| r + 0.5 - (a - x).hypot(b - y))
}

/// струя дождя: тонкая черта от головы a к хвосту b, к хвосту тает
fn streak(px: &mut [u32], size: (i32, i32), a: (f32, f32), b: (f32, f32), r: f32, c: C) -> Option<R> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let full = (dx * dx + dy * dy).max(0.01);
    let at = [a.0.min(b.0) - r, a.1.min(b.1) - r, a.0.max(b.0) + r, a.1.max(b.1) + r];
    shape(px, size, at, c, |x, y| {
        let k = (((x - a.0) * dx + (y - a.1) * dy) / full).clamp(0.0, 1.0);
        (r + 0.5 - (x - a.0 - dx * k).hypot(y - a.1 - dy * k)).min(1.0) * (1.0 - 0.85 * k)
    })
}

/// Лист или лепесток: половина длины и ширины, поворот; vein — цвет жилки
fn leaf(px: &mut [u32], size: (i32, i32), (x, y): (f32, f32), (l, w): (f32, f32), turn: f32, c: C, vein: Option<C>) -> Option<R> {
    let (sin, cos) = turn.sin_cos();
    let own = |a: f32, b: f32| ((a - x) * cos + (b - y) * sin, (b - y) * cos - (a - x) * sin);
    let at = [x - l, y - l, x + l, y + l];
    let got = shape(px, size, at, c, |a, b| {
        let (u, v) = own(a, b);
        let k = u / l;
        // шире к одному краю, к другому острый
        let half = w * (1.0 - k * k).max(0.0) * (1.0 + 0.35 * k);
        (half + 0.5 - v.abs()).min(l + 0.5 - u.abs())
    });
    if let Some(vein) = vein.filter(|_| l >= 3.0 && w >= 1.5) {
        shape(px, size, at, vein, |a, b| {
            let (u, v) = own(a, b);
            (0.9 - v.abs()).min(l * 0.7 - u.abs())
        });
    }
    got
}

/// нарисовать снег монитора в буфер (физические пиксели); painted — где что-то легло
#[allow(clippy::too_many_arguments)]
fn render(
    f: &Field,
    st: &View<'_>,
    px: &mut [u32],
    pw: i32,
    ph: i32,
    scale: f32,
    flash: f32,
    painted: &mut Vec<R>,
) {
    let base = colors(st);
    let p = prefs(st);
    let clip = |r: R| -> Option<R> {
        let x0 = r.x.max(0);
        let y0 = r.y.max(0);
        let x1 = (r.x + r.w).min(pw);
        let y1 = (r.y + r.h).min(ph);
        (x0 < x1 && y0 < y1).then(|| R::new(x0, y0, x1 - x0, y1 - y0))
    };
    let sc = |v: f32| (v * scale).floor() as i32;
    // молния: дальний план светлеет (объект остаётся силуэтом); без объектов — весь экран
    if flash > 0.01 {
        let c = C::hex(0xdfe8ff).alpha(0.42 * flash).premul();
        let full = [R::new(0, 0, f.w, f.h)];
        let rects: &[R] = if f.far.is_empty() || f.occ.is_empty() {
            &full
        } else {
            &f.far
        };
        for q in rects {
            let r = R::new(
                sc(q.x as f32),
                sc(q.y as f32),
                sc(q.right() as f32) - sc(q.x as f32),
                sc(q.bottom() as f32) - sc(q.y as f32),
            );
            if let Some(r) = clip(r) {
                blend(px, pw, r, c);
                painted.push(r);
            }
        }
    }
    let size = (pw, ph);
    let at = |x: f32, y: f32| (x * scale, y * scale);
    // дальние — первыми: ближние ложатся поверх
    for l in 0..3u8 {
        let li = l as usize;
        match f.kind {
            Kind::Snow => {
                let lc = base.alpha(ALPHA[li]);
                let half = SIZE[li] * p.size / 2.0;
                for fl in f.flakes.iter().filter(|fl| fl.layer == l) {
                    // за объектом обоев: снежинка летит дальше, но её не видно
                    if p.behind && f.hidden(fl.x + half, fl.y + half) > l {
                        continue;
                    }
                    // круг чуть больше клетки, в которой снежинка считается: иначе снег редеет
                    painted.extend(dot(px, size, at(fl.x + half, fl.y + half), (half * 1.15 * scale).max(0.6), lc));
                }
            }
            Kind::Rain => {
                let lc = custom_color(st).unwrap_or(C::hex(0xb4c6e0)).alpha(RAIN_ALPHA[li]);
                let len = (RAIN_LEN[li] as f32 * p.size).max(2.0);
                for fl in f.flakes.iter().filter(|fl| fl.layer == l) {
                    if p.behind && f.hidden(fl.x, fl.y) > l {
                        continue;
                    }
                    let tail = at(fl.x - fl.slant * len, fl.y - len);
                    painted.extend(streak(px, size, at(fl.x, fl.y), tail, 0.45 * scale, lc));
                }
            }
            Kind::Leaves | Kind::Sakura => {
                let leaves = f.kind == Kind::Leaves;
                let pal: &[u32] = if leaves { &LEAVES } else { &PETALS };
                for fl in f.flakes.iter().filter(|fl| fl.layer == l) {
                    let half = LEAF_SIZE[li] * p.size / 2.0;
                    if p.behind && f.hidden(fl.x + half, fl.y + half) > l {
                        continue;
                    }
                    // свой цвет — оттенками вокруг него, а не палитрой вида
                    let col = match custom_color(st) {
                        Some(c) => c.lerp(
                            C::hex(if fl.col % 2 == 0 { 0xffffff } else { 0x000000 }),
                            0.12 * (fl.col % 3) as f32,
                        ),
                        None => C::hex(pal[fl.col as usize % pal.len()]),
                    };
                    let vein = leaves.then(|| col.lerp(C::hex(0xffffff), 0.35).alpha(LEAF_ALPHA[li] * 0.7));
                    // вертится: ширина ходит от полной до полоски, сам лист покачивается
                    let long = half * 1.3 * scale;
                    let wide = long * if leaves { 0.5 } else { 0.62 } * (0.25 + 0.75 * (fl.ph * 1.7).cos().abs());
                    let turn = fl.col as f32 * 1.3 + fl.ph.sin() * 0.9;
                    painted.extend(leaf(px, size, at(fl.x + half, fl.y + half), (long, wide), turn, col.alpha(LEAF_ALPHA[li]), vein));
                }
            }
        }
    }
    // лёгшие листья: последние секунды тают
    for r in &f.rest {
        let a = ((p.lie - r.age) / 5.0).clamp(0.0, 1.0);
        let half = r.size / 2.0;
        let long = half * 1.3 * scale;
        // лежат почти плашмя, каждый по-своему
        let turn = (r.x * 0.37).sin() * 0.5;
        painted.extend(leaf(px, size, at(r.x + half, r.y + half * 0.67), (long, long * 0.45), turn, C::hex(r.col).alpha(a), None));
    }
    // капли на боку объекта и брызги
    let drop = C::hex(0xdfe9f7).alpha(0.85);
    for r in &f.runners {
        painted.extend(streak(px, size, at(r.x + 0.5, r.y + 1.5), at(r.x + 0.5, r.y - 1.0), 0.6 * scale, drop));
    }
    for sp in &f.sparks {
        let a = (1.0 - sp.age / 0.28).clamp(0.0, 1.0) * 0.8;
        painted.extend(dot(px, size, at(sp.x + 0.5, sp.y + 0.5), 0.6 * scale, C::hex(0xc8d6ea).alpha(a)));
    }
    // сугроб и шапки: тело чуть темнее, верхний ряд — ярким
    // лужи — полупрозрачная вода с бликом поверху; сугроб — тело чуть темнее, верх ярким
    let (body, top) = if f.kind == Kind::Rain {
        let w = custom_color(st).unwrap_or(C::hex(0x8fa8c8));
        (
            w.alpha(0.35),
            w.lerp(C::hex(0xffffff), 0.4).alpha(0.7),
        )
    } else {
        (
            base.lerp(C::hex(0x8090a8), 0.18).alpha(0.94),
            base,
        )
    };
    let mut heap = |cols: &[f32], gnd: &[f32], x0: f32, cw: i32| {
        let n = cols.len() as i32;
        let (mut hi, mut lo) = (f32::MAX, f32::MIN);
        for (v, g) in cols.iter().zip(gnd) {
            if *v > 0.3 {
                hi = hi.min(g - v);
                lo = lo.max(*g);
            }
        }
        if hi == f32::MAX {
            return;
        }
        let (xa, xb) = ((x0 * scale).floor() as i32, ((x0 + (n * cw) as f32) * scale).ceil() as i32);
        for x in xa.max(0)..xb.min(pw) {
            // высота плавно переходит от столбика к столбику
            let u = ((x as f32 + 0.5) / scale - x0) / cw as f32 - 0.5;
            let i = (u.floor() as i32).clamp(0, n - 1) as usize;
            let k = (u - i as f32).clamp(0.0, 1.0);
            let j = (i + 1).min(n as usize - 1);
            let near = if k < 0.5 { i } else { j };
            // у края опоры соседний столбик стоит на другой высоте: с ним не смешивать
            let same = (gnd[i] - gnd[j]).abs() < 3.0;
            let (hgt, foot) = if same {
                (cols[i] + (cols[j] - cols[i]) * k, gnd[i] + (gnd[j] - gnd[i]) * k)
            } else {
                (cols[near], gnd[near])
            };
            if hgt <= 0.3 {
                continue;
            }
            let (ya, yb) = ((foot - hgt) * scale, (foot * scale).round() as i32);
            for y in (ya.floor() as i32).max(0)..yb.min(ph) {
                let deep = y as f32 + 1.0 - ya;
                // верхняя кромка сглажена и ярче, дальше — тело
                let c = if deep < 1.0 + scale { top } else { body };
                over(&mut px[(y * pw + x) as usize], c, deep.min(1.0));
            }
        }
        let ya = (hi * scale).floor() as i32 - 1;
        if let Some(r) = clip(R::new(xa, ya, xb - xa, (lo * scale).ceil() as i32 + 1 - ya)) {
            painted.push(r);
        }
    };
    heap(&f.drift, &f.gnd, 0.0, DC);
    for c in f.caps.iter().chain(f.ocap.iter()) {
        heap(&c.cols, &c.gnd, c.r.x as f32, CC);
    }
}

#[cfg(test)]
mod coarse_tests {
    use super::*;

    #[test]
    fn many_drops_become_few_tiles_that_cover_them() {
        let drops: Vec<R> = (0..1500)
            .map(|i| R::new((i * 37) % 1900, (i * 53) % 1060, 2, 14))
            .collect();
        let out = coarse(drops.iter(), 1920, 1080);
        assert!(out.len() < drops.len() / 3, "{} rects", out.len());
        for d in &drops {
            for (x, y) in [(d.x, d.y), (d.right() - 1, d.bottom() - 1)] {
                assert!(
                    out.iter()
                        .any(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom()),
                    "drop {d:?} not covered"
                );
            }
        }
        // одна капля — одна плитка, у края экрана обрезана
        let one = coarse([R::new(1910, 1075, 5, 5)].iter(), 1920, 1080);
        assert_eq!(one.len(), 1);
        assert!(one[0].right() <= 1920 && one[0].bottom() <= 1080);
    }
}

#[cfg(test)]
mod looks {
    use super::*;

    #[test]
    fn shapes_are_smooth_and_stay_inside() {
        let size = (240, 80);
        let mut px = vec![0u32; (size.0 * size.1) as usize];
        let white = C(0xffffffff);
        let mut got = vec![];
        for (i, r) in [0.6, 1.2, 1.8, 3.0].into_iter().enumerate() {
            got.extend(dot(&mut px, size, (12.0 + 14.0 * i as f32, 20.3), r, white));
        }
        for i in 0..5 {
            let x = 80.0 + 12.0 * i as f32;
            got.extend(streak(&mut px, size, (x, 34.0), (x - 4.0, 12.0 + i as f32 * 3.0), 0.5, white));
        }
        for i in 0..5 {
            let c = C::hex(LEAVES[i]);
            got.extend(leaf(&mut px, size, (20.0 + 24.0 * i as f32, 58.0), (9.0, 4.5), i as f32 * 0.7, c, Some(white.alpha(0.4))));
        }
        // за краем экрана — ничего и без паники
        assert!(dot(&mut px, size, (-20.0, 10.0), 3.0, white).is_none());
        assert!(streak(&mut px, size, (238.0, 2.0), (250.0, -9.0), 0.5, white).is_some());
        // есть полутона, и всё нарисованное внутри занятого места
        assert!(px.iter().any(|p| (40..200).contains(&(p >> 24))));
        for (i, p) in px.iter().enumerate().filter(|(_, p)| **p != 0) {
            let (x, y) = (i as i32 % size.0, i as i32 / size.0);
            let near = x > 230 && y < 8;
            assert!(near || got.iter().any(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom()), "{x} {y} {p:x}");
        }
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let k = 4;
        image::RgbImage::from_fn(size.0 as u32 * k, size.1 as u32 * k, |x, y| {
            let p = px[(y / k * size.0 as u32 + x / k) as usize];
            image::Rgb([16, 8, 0].map(|s| ((p >> s & 255) + 40 * (255 - (p >> 24)) / 255).min(255) as u8))
        })
        .save(format!("{dir}/fall-shapes.png"))
        .unwrap();
    }
}
