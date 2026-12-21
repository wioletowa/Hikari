// Атмосфера обоев: туман и свет по погоде и времени суток.
//
// Туман — дымка по глубине (дальний план тонет, объект с картинки остаётся чётким) и медленные
// клочья у земли. Свет — оттенок по погоде (солнце
// тёплое, дождь холодный и темнее, снег бледно-голубой) и по солнцу места: золотой час, сумерки,
// ночь заметно темнее. Фон меняется сильнее объекта.
//
// Всё мягкое, поэтому считается в четверть экрана по каждой стороне: поверхность над обоями (под
// значками) с буфером w/4 × h/4, а растягивает его композитор (wp_viewport). Кадры — своим таймером:
// ~10 в секунду, пока плывут клочья, иначе раз в секунду смотрит, не сменился ли свет.

use crate::app::{App, SKind, State};
use crate::fxset::{Effects, View};
use crate::gfx::R;
use crate::ui::{Act, Ui};
use calloop::timer::{TimeoutAction, Timer};
use serde::{Deserialize, Serialize};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_shm;

/// во сколько раз буфер меньше экрана по стороне
const Q: i32 = 4;

/// пространство имён всех слоёв эффектов обоев (атмосфера, часы, ореол, объект) — то же, что у
/// самих обоев: правило niri `place-within-backdrop` для hikari-wall держит их на месте вместе с
/// обоями. Иначе при смене стола и в обзоре они ехали бы со столом, а обои стояли — объект двоится
pub const WALL_NS: &str = "hikari-wall";

pub const MODES: &[(&str, &str)] = &[
    ("off", "выкл"),
    ("always", "всегда"),
    ("weather", "по погоде"),
];
pub const LIGHT_MODES: &[(&str, &str)] = &[
    ("off", "выкл"),
    ("always", "всегда — свои оттенки"),
    ("time", "по времени суток"),
    ("weather", "по погоде и времени суток"),
];

// ── настройки ───────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Fog {
    /// off | always | weather
    pub mode: String,
    /// 0.1–1
    pub density: f32,
    /// клочья у земли и их высота — доля экрана 0.1–0.6
    pub wisps: bool,
    pub wisp_h: f32,
    /// ×0.2–3
    pub speed: f32,
    /// default | accent | #rrggbb
    pub color: String,
    /// объект с картинки остаётся чётким
    pub keep_obj: bool,
}

impl Default for Fog {
    fn default() -> Self {
        Fog {
            mode: "off".into(),
            density: 0.5,
            wisps: true,
            wisp_h: 0.3,
            speed: 1.0,
            color: "default".into(),
            keep_obj: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Light {
    /// off | always (свои оттенки всегда) | time | weather (погода и время суток)
    pub mode: String,
    /// сила оттенков 0–1
    pub strength: f32,
    /// сумерки: насколько темнее 0–0.8 (старое «яркость ночью»; ночь теперь — свои оттенки ниже)
    pub night: f32,
    /// днём и в сумерки объект меняется меньше на 0–1
    pub obj: f32,
    /// свои оттенки фона и объекта: затемнение, синева, желтизна 0–1. В режиме «всегда» — всегда,
    /// по времени суток — это ночь
    pub bg_dark: f32,
    pub bg_blue: f32,
    pub bg_warm: f32,
    pub obj_dark: f32,
    pub obj_blue: f32,
    pub obj_warm: f32,
}

impl Default for Light {
    fn default() -> Self {
        Light {
            mode: "off".into(),
            strength: 0.7,
            night: 0.4,
            obj: 0.6,
            bg_dark: 0.45,
            bg_blue: 0.5,
            bg_warm: 0.0,
            obj_dark: 0.2,
            obj_blue: 0.2,
            obj_warm: 0.15,
        }
    }
}

fn fix_mode(m: &mut String, list: &[(&str, &str)]) {
    if !list.iter().any(|x| x.0 == m) {
        *m = "off".into();
    }
}

fn fix_color(c: &mut String) {
    let hex = c.starts_with('#') && crate::theme::parse_hex(c).is_some();
    if !hex && c != "accent" {
        *c = "default".into();
    }
}

/// значения в допустимых пределах (руками правленый файл)
pub fn clamp(s: &mut Effects) {
    let f = &mut s.fx_fog;
    fix_mode(&mut f.mode, MODES);
    fix_color(&mut f.color);
    f.density = f.density.clamp(0.1, 1.0);
    f.wisp_h = f.wisp_h.clamp(0.1, 0.6);
    f.speed = f.speed.clamp(0.2, 3.0);
    let l = &mut s.fx_light;
    fix_mode(&mut l.mode, LIGHT_MODES);
    l.strength = l.strength.clamp(0.0, 1.0);
    l.night = l.night.clamp(0.0, 0.8);
    l.obj = l.obj.clamp(0.0, 1.0);
    for v in [
        &mut l.bg_dark,
        &mut l.bg_blue,
        &mut l.bg_warm,
        &mut l.obj_dark,
        &mut l.obj_blue,
        &mut l.obj_warm,
    ] {
        *v = v.clamp(0.0, 1.0);
    }
}

/// ползунок: true — ключ наш
pub fn set_f32(s: &mut Effects, key: &str, v: f32) -> bool {
    let r = |v: f32, k: f32| (v * k).round() / k;
    match key {
        "fog.density" => s.fx_fog.density = r(v, 100.0),
        "fog.wispH" => s.fx_fog.wisp_h = r(v, 100.0),
        "fog.speed" => s.fx_fog.speed = r(v, 10.0),
        "light.strength" => s.fx_light.strength = r(v, 100.0),
        "light.obj" => s.fx_light.obj = r(v, 100.0),
        "light.bgDark" => s.fx_light.bg_dark = r(v, 100.0),
        "light.bgBlue" => s.fx_light.bg_blue = r(v, 100.0),
        "light.bgWarm" => s.fx_light.bg_warm = r(v, 100.0),
        "light.objDark" => s.fx_light.obj_dark = r(v, 100.0),
        "light.objBlue" => s.fx_light.obj_blue = r(v, 100.0),
        "light.objWarm" => s.fx_light.obj_warm = r(v, 100.0),
        _ => return false,
    }
    true
}

pub fn get_f32(s: &Effects, key: &str) -> Option<f32> {
    Some(match key {
        "fog.density" => s.fx_fog.density,
        "fog.wispH" => s.fx_fog.wisp_h,
        "fog.speed" => s.fx_fog.speed,
        "light.strength" => s.fx_light.strength,
        "light.obj" => s.fx_light.obj,
        "light.bgDark" => s.fx_light.bg_dark,
        "light.bgBlue" => s.fx_light.bg_blue,
        "light.bgWarm" => s.fx_light.bg_warm,
        "light.objDark" => s.fx_light.obj_dark,
        "light.objBlue" => s.fx_light.obj_blue,
        "light.objWarm" => s.fx_light.obj_warm,
        _ => return None,
    })
}

/// переключатель: true — ключ наш
pub fn toggle(s: &mut Effects, key: &str) -> bool {
    let b = match key {
        "fog.wisps" => &mut s.fx_fog.wisps,
        "fog.keepObj" => &mut s.fx_fog.keep_obj,
        _ => return false,
    };
    *b = !*b;
    true
}

/// список «когда» вида id: варианты и текущий
pub fn mode_opts(
    s: &Effects,
    id: &str,
) -> Option<(&'static [(&'static str, &'static str)], String)> {
    Some(match id {
        "fog" => (MODES, s.fx_fog.mode.clone()),
        "light" => (LIGHT_MODES, s.fx_light.mode.clone()),
        _ => return None,
    })
}

/// выбор из списка «когда»: true — ключ наш
pub fn set_mode(s: &mut Effects, key: &str, v: &str) -> bool {
    match key {
        "fog.mode" => s.fx_fog.mode = v.into(),
        "light.mode" => s.fx_light.mode = v.into(),
        _ => return false,
    }
    true
}

pub fn color<'a>(s: &'a Effects, id: &str) -> Option<&'a String> {
    match id {
        "fog" => Some(&s.fx_fog.color),
        _ => None,
    }
}

pub fn color_mut<'a>(s: &'a mut Effects, id: &str) -> Option<&'a mut String> {
    match id {
        "fog" => Some(&mut s.fx_fog.color),
        _ => None,
    }
}

// ── что сейчас по погоде ────────────────────────────────────────────────────

fn code(st: &State) -> Option<i32> {
    (st.weather.at > 0).then_some(st.weather.code)
}

fn rainy(c: i32) -> bool {
    matches!(c, 51..=67 | 80..=82 | 95..=99)
}

fn snowy(c: i32) -> bool {
    matches!(c, 71..=77 | 85 | 86)
}

/// густота тумана сейчас 0–1
pub fn fog_k(st: &View<'_>) -> f32 {
    // превью в настройках: туман — на своей подвкладке (выключен — во всю силу), на прочих — нет
    match st.force {
        Some("fog") if st.cfg.fx_fog.mode == "off" => return 1.0,
        Some("fog") | None => {}
        Some(_) => return 0.0,
    }
    match st.cfg.fx_fog.mode.as_str() {
        "always" => 1.0,
        "weather" => match code(st) {
            Some(45 | 48) => 1.0,
            Some(c) if snowy(c) => 0.45,
            Some(c) if rainy(c) => 0.35,
            _ => 0.0,
        },
        _ => 0.0,
    }
}

fn light_on(st: &View<'_>) -> bool {
    match st.force {
        Some("light") => st.cfg.fx_light.strength > 0.0,
        Some(_) => false,
        None => st.cfg.fx_light.mode != "off" && st.cfg.fx_light.strength > 0.0,
    }
}

/// свет «всегда — свои оттенки»; превью выключенного света показывает свои оттенки
fn light_always(st: &View<'_>) -> bool {
    let m = st.cfg.fx_light.mode.as_str();
    m == "always" || (m == "off" && st.force == Some("light"))
}

/// есть ли что рисовать на поверхности атмосферы
pub fn on(st: &View<'_>) -> bool {
    if !crate::features::WEATHER || st.flow_platform.pause_wallpaper {
        return false;
    }
    fog_k(st) > 0.0 || light_on(st)
}

/// плывёт ли что-то (нужны кадры)
pub fn animated(st: &View<'_>) -> bool {
    fog_k(st) > 0.0 && st.cfg.fx_fog.wisps
}

// ── солнце ──────────────────────────────────────────────────────────────────

/// откуда место: из погоды, иначе из ночного света
pub(crate) fn place(st: &State) -> Option<(f64, f64)> {
    if st.weather.at > 0 && (st.weather.lat != 0.0 || st.weather.lon != 0.0) {
        return Some((st.weather.lat, st.weather.lon));
    }
    crate::night::geo(&st.set.night_geo)
}

/// высота солнца над горизонтом в градусах (упрощённые формулы альманаха, точность ~1°)
pub fn sun_elev(lat: f64, lon: f64, unix: f64) -> f64 {
    let rad = std::f64::consts::PI / 180.0;
    let n = (unix - 946_728_000.0) / 86400.0;
    let l = (280.460 + 0.985_647_4 * n).rem_euclid(360.0);
    let g = ((357.528 + 0.985_600_3 * n).rem_euclid(360.0)) * rad;
    let lam = (l + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()) * rad;
    let eps = (23.439 - 0.000_000_4 * n) * rad;
    let ra = (eps.cos() * lam.sin()).atan2(lam.cos());
    let dec = (eps.sin() * lam.sin()).asin();
    let gmst = (18.697_374_558 + 24.065_709_824_419_08 * n).rem_euclid(24.0);
    let ha = (gmst * 15.0 + lon) * rad - ra;
    let la = lat * rad;
    (la.sin() * dec.sin() + la.cos() * dec.cos() * ha.cos()).asin() / rad
}

/// солнце сейчас: по месту; места нет — по часам (полдень высоко, полночь глубоко)
pub fn sun_now(st: &State) -> (f32, bool) {
    match place(st) {
        Some((lat, lon)) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            (sun_elev(lat, lon, now) as f32, true)
        }
        None => {
            let t = hikari_px::time::local_now();
            let h = t.hour as f32 + t.min as f32 / 60.0;
            (
                50.0 * ((h - 6.0) / 12.0 * std::f32::consts::PI).sin(),
                false,
            )
        }
    }
}

/// насколько сейчас ночь 0–1 (по солнцу)
fn night_w(elev: f32) -> f32 {
    ((-elev - 0.5) / 7.0).clamp(0.0, 1.0)
}

pub type Rgb = [f32; 3];

fn rgb(c: u32) -> Rgb {
    [
        ((c >> 16) & 255) as f32 / 255.0,
        ((c >> 8) & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
    ]
}

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

/// слой: цвет (не умноженный) и непрозрачность
#[derive(Clone, Copy, PartialEq, Debug)]
struct Tint {
    c: Rgb,
    a: f32,
}

impl Tint {
    const NONE: Tint = Tint {
        c: [0.0; 3],
        a: 0.0,
    };
    /// self, а поверх — top: одним слоем
    fn under(self, top: Tint) -> Tint {
        let a = 1.0 - (1.0 - self.a) * (1.0 - top.a);
        if a <= 0.0001 {
            return Tint::NONE;
        }
        let k = |i: usize| (self.c[i] * self.a * (1.0 - top.a) + top.c[i] * top.a) / a;
        Tint {
            c: [k(0), k(1), k(2)],
            a,
        }
    }

    /// слабее в k раз (0–1)
    fn scale(self, k: f32) -> Tint {
        Tint {
            c: self.c,
            a: self.a * k,
        }
    }

    /// между self и b на k (по умноженным на альфу цветам)
    fn lerp(self, b: Tint, k: f32) -> Tint {
        let a = self.a + (b.a - self.a) * k;
        if a <= 0.0001 {
            return Tint::NONE;
        }
        let c = |i: usize| (self.c[i] * self.a * (1.0 - k) + b.c[i] * b.a * k) / a;
        Tint {
            c: [c(0), c(1), c(2)],
            a,
        }
    }
}

/// свой оттенок: затемнение (почти чёрный с синим), поверх синева и желтизна
fn own_tint(dark: f32, blue: f32, warm: f32) -> Tint {
    Tint {
        c: rgb(0x04060c),
        a: dark * 0.85,
    }
    .under(Tint {
        c: rgb(0x2a48c8),
        a: blue * 0.38,
    })
    .under(Tint {
        c: rgb(0xffa040),
        a: warm * 0.32,
    })
}

/// оттенок времени суток по высоте солнца: ночь — тёмно-синяя, сумерки — сиреневые, золотой час
fn sky_tint(elev: f32, night: f32) -> Tint {
    let keys: [(f32, u32, f32); 6] = [
        (-12.0, 0x0a1230, night),
        (-6.0, 0x1c1a48, night * 0.85),
        (-2.0, 0x6a4486, 0.16 + night * 0.25),
        (1.5, 0xff7040, 0.2),
        (8.0, 0xffa850, 0.11),
        (18.0, 0xffe0a0, 0.0),
    ];
    if elev <= keys[0].0 {
        return Tint {
            c: rgb(keys[0].1),
            a: keys[0].2,
        };
    }
    for w in keys.windows(2) {
        let (e0, c0, a0) = w[0];
        let (e1, c1, a1) = w[1];
        if elev < e1 {
            let k = (elev - e0) / (e1 - e0);
            return Tint {
                c: mix(rgb(c0), rgb(c1), k),
                a: a0 + (a1 - a0) * k,
            };
        }
    }
    Tint::NONE
}

/// оттенок погоды
fn weather_tint(code: i32, day: f32) -> Tint {
    let (c, a) = match code {
        0 | 1 => (0xffd890, 0.07 * day),
        3 => (0x7a8490, 0.10),
        45 | 48 => (0xb8bec6, 0.08),
        95..=99 => (0x283040, 0.30),
        c if snowy(c) => (0xcfe0ff, 0.12),
        c if rainy(c) => (0x4a5c74, 0.18),
        _ => (0, 0.0),
    };
    Tint { c: rgb(c), a }
}

/// оттенки света сейчас: на фоне и на объекте
fn light_tints(st: &View<'_>, elev: f32) -> (Tint, Tint) {
    let l = &st.cfg.fx_light;
    if !light_on(st) {
        return (Tint::NONE, Tint::NONE);
    }
    let bg_own = own_tint(l.bg_dark, l.bg_blue, l.bg_warm);
    let obj_own = own_tint(l.obj_dark, l.obj_blue, l.obj_warm);
    let (mut bg, mut ob) = if light_always(st) {
        (bg_own, obj_own)
    } else {
        // день и сумерки — по солнцу, ночь — свои оттенки
        let nw = night_w(elev);
        let sky = sky_tint(elev, l.night);
        let (mut bg, mut ob) = (
            sky.lerp(bg_own, nw),
            sky.scale(1.0 - l.obj).lerp(obj_own, nw),
        );
        if l.mode == "weather" {
            if let Some(c) = code(st) {
                let w = weather_tint(c, 1.0 - nw);
                bg = bg.under(w);
                ob = ob.under(w.scale(1.0 - l.obj));
            }
        }
        (bg, ob)
    };
    bg.a = (bg.a * l.strength).min(0.95);
    ob.a = (ob.a * l.strength).min(0.95);
    (bg, ob)
}

/// свет для слоя объекта (он выше атмосферы и тонируется сам): оттенки фона и объекта,
/// умноженные на альфу — [r, g, b, a]. Смешивать их по точке так же, как атмосфера: mix_k
pub fn obj_tints(st: &State) -> Option<([f32; 4], [f32; 4])> {
    let (bg, ob) = light_tints(&View::new(st, &st.wall_main_out), sun_now(st).0);
    let p = |t: Tint| [t.c[0] * t.a, t.c[1] * t.a, t.c[2] * t.a, t.a];
    (bg.a > 0.003 || ob.a > 0.003).then(|| (p(bg), p(ob)))
}

/// сколько в точке оттенка объекта: маска, а ближний план — наполовину (m, d — 0–1)
pub fn mix_k(m: f32, d: f32) -> f32 {
    m.max(d * d * 0.5)
}

fn own_color(st: &State, c: &str, default: u32) -> Rgb {
    if c == "accent" {
        return rgb(st.t.red.0 & 0xff_ffff);
    }
    rgb(crate::theme::parse_hex(c).unwrap_or(default))
}

// ── шум ─────────────────────────────────────────────────────────────────────

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

fn vnoise(x: f32, y: f32) -> f32 {
    let (xf, yf) = (x.floor(), y.floor());
    let (fx, fy) = (x - xf, y - yf);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (xi, yi) = (xf as i32, yf as i32);
    let a = hash(xi, yi) + (hash(xi + 1, yi) - hash(xi, yi)) * ux;
    let b = hash(xi, yi + 1) + (hash(xi + 1, yi + 1) - hash(xi, yi + 1)) * ux;
    a + (b - a) * uy
}

fn fbm(x: f32, y: f32) -> f32 {
    vnoise(x, y) * 0.62
        + vnoise(x * 2.03 + 17.1, y * 2.03 + 3.7) * 0.28
        + vnoise(x * 4.1 + 5.3, y * 4.1 + 11.9) * 0.10
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ── поверхность ─────────────────────────────────────────────────────────────

/// глубина и маска монитора в разрешении буфера
#[derive(Default)]
struct Out {
    key: (u64, u64, i32, i32, String, bool),
    bw: i32,
    bh: i32,
    /// 0 — далеко, 255 — близко; без объектов — по высоте (низ ближе)
    depth: Vec<u8>,
    mask: Vec<u8>,
}

struct ABufs {
    size: (i32, i32),
    list: Vec<Buffer>,
}

#[derive(Default)]
pub struct Atmo {
    outs: HashMap<String, Out>,
    bufs: HashMap<u32, ABufs>,
    timer: Option<calloop::RegistrationToken>,
    t: f32,
    at: Option<Instant>,
    /// что нарисовано на поверхности (неподвижная картинка не перерисовывается)
    drawn: HashMap<u32, String>,
}

impl Atmo {
    pub fn drop_bufs(&mut self) {
        self.bufs.clear();
        self.drawn.clear();
    }
}

fn sample(st: &State, w: i32, h: i32, shared: bool) -> Out {
    let (bw, bh) = ((w + Q - 1) / Q, (h + Q - 1) / Q);
    let n = (bw * bh) as usize;
    let mut o = Out {
        bw,
        bh,
        depth: vec![0; n],
        mask: vec![0; n],
        ..Default::default()
    };
    let map = crate::cutout::ScreenMap::new(st, w, h);
    let cut = st.cut.data.as_ref().filter(|_| shared);
    for y in 0..bh {
        for x in 0..bw {
            let (sx, sy) = ((x as f32 + 0.5) * Q as f32, (y as f32 + 0.5) * Q as f32);
            let i = (y * bw + x) as usize;
            match (&map, cut) {
                (Some(m), Some(c)) => {
                    if let Some((u, v)) = m.uv(sx, sy) {
                        o.mask[i] = crate::cutout::mask_at(c, u, v);
                        let (ui, vi) = ((u as i32).min(c.w - 1), (v as i32).min(c.h - 1));
                        o.depth[i] = c.depth.get((vi * c.w + ui) as usize).copied().unwrap_or(0);
                    }
                }
                _ => {
                    // объектов нет: верх картинки — небо, к низу ближе
                    let yy = sy / h as f32;
                    o.depth[i] = (smooth(0.4, 1.0, yy) * 200.0) as u8;
                }
            }
        }
    }
    o
}

/// всё, от чего зависит неподвижная картинка: сменилось — перерисовать
fn scene_key(st: &View<'_>, elev: f32) -> String {
    let (f, l) = (&st.cfg.fx_fog, &st.cfg.fx_light);
    format!(
        "{:?}|{:?}|{:.2}|{}|{:x}|{:.1}",
        f,
        l,
        fog_k(st),
        code(st).unwrap_or(-1),
        st.t.red.0,
        (elev * 4.0).round() / 4.0
    )
}

/// один кадр атмосферы в буфер bw×bh (ARGB, умноженный на альфу)
fn render(st: &View<'_>, o: &Out, h: i32, t: f32, px: &mut [u32]) {
    let (f, l) = (&st.cfg.fx_fog, &st.cfg.fx_light);
    let (elev, _) = sun_now(st);
    let (bg, ob) = light_tints(st, elev);
    // умноженные на альфу: на пиксель — между фоном и объектом
    let pb = [bg.c[0] * bg.a, bg.c[1] * bg.a, bg.c[2] * bg.a];
    let po = [ob.c[0] * ob.a, ob.c[1] * ob.a, ob.c[2] * ob.a];
    let fk = fog_k(st) * f.density;
    // туман ночью темнеет вместе со светом (в «всегда» — по затемнению фона)
    let dark = if !light_on(st) {
        night_w(elev) * 0.5
    } else if light_always(st) {
        l.bg_dark * l.strength
    } else {
        night_w(elev) * 0.75
    };
    let fog_c = mix(own_color(st, &f.color, 0xdfe4ea), rgb(0x262c3c), dark);
    let wisps = f.wisps && fk > 0.0;
    let band0 = 1.0 - f.wisp_h;
    let wox = t * 14.0 * f.speed;
    let q = Q as f32;
    for y in 0..o.bh {
        let sy = (y as f32 + 0.5) * q;
        let yy = sy / h as f32;
        let band = if wisps {
            smooth(band0, 1.0 - f.wisp_h * 0.25, yy)
        } else {
            0.0
        };
        for x in 0..o.bw {
            let i = (y * o.bw + x) as usize;
            let sx = (x as f32 + 0.5) * q;
            let m = o.mask[i] as f32 / 255.0;
            let d = o.depth[i] as f32 / 255.0;
            let ok = mix_k(m, d);
            // (r, g, b) умноженные на альфу и альфа
            let mut out = [0.0f32; 4];
            let mut over = |col: Rgb, a: f32| {
                if a <= 0.002 {
                    return;
                }
                let a = a.min(1.0);
                for k in 0..3 {
                    out[k] = col[k] * a + out[k] * (1.0 - a);
                }
                out[3] = a + out[3] * (1.0 - a);
            };
            let ta = bg.a + (ob.a - bg.a) * ok;
            if ta > 0.002 {
                let c = |i: usize| (pb[i] + (po[i] - pb[i]) * ok) / ta;
                over([c(0), c(1), c(2)], ta);
            }
            if fk > 0.0 {
                let keep = if f.keep_obj { 1.0 - m } else { 1.0 };
                let far = 1.0 - d;
                over(fog_c, fk * 0.8 * far * far.sqrt() * keep);
                if band > 0.0 {
                    let n = fbm((sx - wox) / 260.0, sy / 70.0 + t * 0.03 * f.speed);
                    over(fog_c, fk * 0.75 * band * smooth(0.40, 0.78, n) * keep);
                }
            }
            let a = (out[3] * 255.0).round() as u32;
            px[i] = if a == 0 {
                0
            } else {
                a << 24
                    | ((out[0] * 255.0) as u32).min(a) << 16
                    | ((out[1] * 255.0) as u32).min(a) << 8
                    | ((out[2] * 255.0) as u32).min(a)
            };
        }
    }
}

/// превью в настройках (fxprev.rs): туман и свет кадра w×h. Возвращает буфер в клетках Q×Q
/// (ширина, высота, ARGB с умноженной альфой); None — рисовать нечего
pub fn preview(st: &View<'_>, w: i32, h: i32, t: f32, shared: bool) -> Option<(i32, i32, Vec<u32>)> {
    if !(fog_k(st) > 0.0 || light_on(st)) || w <= 0 || h <= 0 {
        return None;
    }
    let o = sample(st, w, h, shared);
    let mut px = vec![0u32; (o.bw * o.bh) as usize];
    render(st, &o, h, t, &mut px);
    Some((o.bw, o.bh, px))
}

/// сторона клетки буфера атмосферы, px
pub const CELL: i32 = Q;

impl App {
    /// поверхности атмосферы: по одной на монитор, на слое обоев сразу над обоями — под часами
    /// (туман не съедает цифры), ореолом, снегом и столом
    pub fn sync_atmo(&mut self) {
        let outputs: Vec<_> = self.output_names().into_iter()
            .filter(|out| on(&View::new(&self.st, out))).collect();
        for id in self.find(&SKind::Atmo) {
            if !outputs.contains(&self.surfs[&id].output) {
                self.destroy(id);
            }
        }
        self.st.atmo.outs.retain(|out, _| outputs.contains(out));
        self.st.atmo.bufs.retain(|id, _| self.surfs.contains_key(id));
        self.st.atmo.drawn.retain(|id, _| self.surfs.contains_key(id));
        if outputs.is_empty() {
            self.st.atmo.outs.clear();
            self.st.atmo.drop_bufs();
            if let Some(t) = self.st.atmo.timer.take() {
                self.handle.remove(t);
            }
            return;
        }
        let mut made = false;
        for out in outputs {
            if self.find_on(&SKind::Atmo, &out).is_some() {
                continue;
            }
            let id = self.mk(
                SKind::Atmo,
                &out,
                Layer::Background,
                WALL_NS,
                Anchor::all(),
                (0, 0),
                (0, 0, 0, 0),
                -1,
                KeyboardInteractivity::None,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.pass_through(&self.compositor);
                s.layer.commit();
            }
            made = true;
        }
        if made {
            // часы, ореол, объект, снег и стол — заново, выше атмосферы
            self.restack_above(&SKind::Atmo);
        }
        self.st.atmo.drawn.clear();
        if self.st.atmo.timer.is_none() {
            let t = self
                .handle
                .insert_source(
                    Timer::from_duration(Duration::from_millis(50)),
                    |_, _, app: &mut App| {
                        let next = app.atmo_frame();
                        TimeoutAction::ToDuration(next)
                    },
                )
                .ok();
            self.st.atmo.timer = t;
        }
    }

    fn atmo_frame(&mut self) -> Duration {
        if self.find(&SKind::Atmo).is_empty() {
            return Duration::from_secs(1);
        }
        let now = Instant::now();
        let mut a = std::mem::take(&mut self.st.atmo);
        let dt =
            a.at.map_or(0.0, |p| now.duration_since(p).as_secs_f32())
                .min(0.5);
        a.at = Some(now);
        let elev = sun_now(&self.st).0;
        let mut active = false;
        let mut relight = false;
        for id in self.find(&SKind::Atmo) {
            let Some(s) = self.surfs.get(&id) else {
                continue;
            };
            if !s.configured || s.w <= 0 || s.h <= 0 {
                continue;
            }
            let (out, w, h) = (s.output.clone(), s.w, s.h);
            let fx = View::new(&self.st, &out);
            if !on(&fx) {
                continue;
            }
            let anim = animated(&fx);
            let key = scene_key(&fx, elev);
            if anim && self.snow_covered(&out, w, h) {
                continue;
            }
            active |= anim;
            let shared = crate::wall::shared_image(&self.st, &out);
            let okey = (
                self.st.cut.job,
                self.st.wall_stamp,
                w,
                h,
                self.st.set.wall_fit.clone(),
                shared,
            );
            let fresh = a.outs.get(&out).is_none_or(|o| o.key != okey);
            if fresh {
                let mut o = sample(&self.st, w, h, shared);
                o.key = okey;
                a.outs.insert(out.clone(), o);
            }
            if !anim && !fresh && a.drawn.get(&id) == Some(&key) {
                continue;
            }
            // та же сцена, движутся только клочья: композитору — лишь их полоса внизу
            let band = (anim && !fresh && a.drawn.get(&id) == Some(&key))
                .then(|| 1.0 - fx.cfg.fx_fog.wisp_h);
            if self.atmo_draw(&mut a, id, band) {
                // свет сменился: слой объекта тонируется сам — и его заново
                if a.drawn.insert(id, key.clone()).is_none_or(|k| k != key) {
                    relight = true;
                }
            }
        }
        if active {
            a.t += dt;
        }
        self.st.atmo = a;
        if relight {
            self.dirty(&SKind::WallObj);
        }
        let _ = self.conn.flush();
        if active {
            Duration::from_millis(100)
        } else {
            // неподвижно: только сверить, не сменился ли свет (ползунки отзываются сразу)
            Duration::from_millis(200)
        }
    }

    /// кадр в свободный буфер; false — оба буфера заняты
    /// band — доля высоты, ниже которой что-то сменилось (None — весь кадр)
    fn atmo_draw(&mut self, a: &mut Atmo, id: u32, band: Option<f32>) -> bool {
        let Some(s) = self.surfs.get_mut(&id) else {
            return false;
        };
        let Some(o) = a.outs.get(&s.output) else {
            return false;
        };
        let (bw, bh) = (o.bw, o.bh);
        let bufs = a.bufs.entry(id).or_insert(ABufs {
            size: (0, 0),
            list: vec![],
        });
        if bufs.size != (bw, bh) || s.pool.is_none() {
            bufs.list.clear();
            bufs.size = (bw, bh);
            let need = (bw * bh * 4) as usize;
            s.pool = SlotPool::new(need * 2, &self.shm).ok();
            let Some(pool) = s.pool.as_mut() else {
                return false;
            };
            for _ in 0..2 {
                if let Ok((b, _)) = pool.create_buffer(bw, bh, bw * 4, wl_shm::Format::Argb8888) {
                    bufs.list.push(b);
                }
            }
        }
        let Some(pool) = s.pool.as_mut() else {
            return false;
        };
        let Some(i) = (0..bufs.list.len()).find(|&i| bufs.list[i].canvas(pool).is_some()) else {
            return false;
        };
        let b = &mut bufs.list[i];
        let Some(bytes) = b.canvas(pool) else {
            return false;
        };
        let px: &mut [u32] = unsafe {
            std::slice::from_raw_parts_mut(bytes.as_mut_ptr() as *mut u32, bytes.len() / 4)
        };
        render(&View::new(&self.st, &s.output), o, s.h, a.t, px);
        let surf = s.layer.wl_surface().clone();
        let y0 = band.map_or(0, |b| ((b * bh as f32).floor() as i32 - 1).clamp(0, bh));
        surf.damage_buffer(0, y0, bw, bh - y0);
        if let Some(vp) = &s.viewport {
            vp.set_destination(s.w.max(1), s.h.max(1));
        }
        let _ = b.attach_to(&surf);
        // буфер не в физических пикселях: масштаб задаёт вьюпорт
        surf.set_buffer_scale(1);
        s.layer.commit();
        true
    }
}

// ── подвкладки ──────────────────────────────────────────────────────────────

fn pct(v: f32) -> String {
    format!("{}%", (v * 100.0).round())
}

/// подвкладка тумана или света; возвращает низ
pub fn tab(ui: &mut Ui, st: &State, b: R, id: &'static str) -> i32 {
    use crate::settings::opt_btn;
    let s = st.set.fx_for(&st.fx_edit_out);
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let name = |l: &[(&'static str, &'static str)], v: &str| {
        crate::i18n::tr(l.iter().find(|x| x.0 == v).map(|x| x.1).unwrap_or(l[0].1))
    };
    match id {
        "fog" => {
            let f = &s.fx_fog;
            let mut y = b.y;
            opt_btn(
                ui,
                R::new(lx, y, half, 26),
                "когда",
                name(MODES, &f.mode),
                Act::Drop("fog.mode"),
            );
            y += 38;
            ui.slider(
                R::new(lx, y, half, 40),
                "густота",
                (f.density - 0.1) / 0.9,
                &pct(f.density),
                12,
                Act::SSlider("fog.density", 0.1, 1.0, 18),
            );
            y += 50;
            y = crate::fxset::color_row(ui, st, R::new(b.x, y, b.w, b.h), id);
            let (yy, open) = crate::wallfx::more(ui, st, b.x, y, b.w);
            if !open {
                return yy;
            }
            y = yy;
            ui.slider(
                R::new(lx, y, half, 40),
                "скорость клочьев",
                (f.speed - 0.2) / 2.8,
                &format!("×{:.1}", f.speed),
                12,
                Act::SSlider("fog.speed", 0.2, 3.0, 28),
            );
            y += 50;
            ui.toggle(
                R::new(rx, y, half, 40),
                "клочья у земли",
                "",
                f.wisps,
                Act::SBool("fog.wisps"),
            );
            ui.slider(
                R::new(rx, y, half, 40),
                "высота клочьев",
                (f.wisp_h - 0.1) / 0.5,
                &pct(f.wisp_h),
                12,
                Act::SSlider("fog.wispH", 0.1, 0.6, 10),
            );
            y += 50;
            ui.toggle(
                R::new(rx, y, half, 40),
                "объект остаётся чётким",
                "",
                f.keep_obj,
                Act::SBool("fog.keepObj"),
            );
            y + 50
        }
        _ => {
            let l = &s.fx_light;
            let mut y = b.y;
            opt_btn(
                ui,
                R::new(lx, y, half, 26),
                "когда",
                name(LIGHT_MODES, &l.mode),
                Act::Drop("light.mode"),
            );
            y += 38;
            let always = l.mode == "always";
            ui.slider(
                R::new(lx, y, half, 40),
                "сила оттенков",
                l.strength,
                &pct(l.strength),
                12,
                Act::SSlider("light.strength", 0.0, 1.0, 20),
            );
            if !always {
                ui.slider(
                    R::new(rx, y, half, 40),
                    "днём объект меняется меньше",
                    l.obj,
                    &pct(l.obj),
                    12,
                    Act::SSlider("light.obj", 0.0, 1.0, 20),
                );
            }
            y += 50;
            let (yy, open) = crate::wallfx::more(ui, st, b.x, y, b.w);
            if !open {
                return yy;
            }
            y = crate::settings::title(
                ui,
                b.x,
                yy,
                b.w,
                if always {
                    "свои оттенки"
                } else {
                    "ночь — свои оттенки"
                },
            );
            ui.text_in(
                crate::font::PX,
                R::new(lx, y, half, 18),
                crate::i18n::tr("фон"),
                t.text_dim,
            );
            ui.text_in(
                crate::font::PX,
                R::new(rx, y, half, 18),
                crate::i18n::tr("объект"),
                t.text_dim,
            );
            y += 24;
            let rows: [(&str, f32, f32, &'static str, &'static str); 3] = [
                (
                    "затемнение",
                    l.bg_dark,
                    l.obj_dark,
                    "light.bgDark",
                    "light.objDark",
                ),
                (
                    "синева",
                    l.bg_blue,
                    l.obj_blue,
                    "light.bgBlue",
                    "light.objBlue",
                ),
                (
                    "желтизна",
                    l.bg_warm,
                    l.obj_warm,
                    "light.bgWarm",
                    "light.objWarm",
                ),
            ];
            for (label, bv, ov, bk, okk) in rows {
                ui.slider(
                    R::new(lx, y, half, 40),
                    label,
                    bv,
                    &pct(bv),
                    12,
                    Act::SSlider(bk, 0.0, 1.0, 20),
                );
                ui.slider(
                    R::new(rx, y, half, 40),
                    label,
                    ov,
                    &pct(ov),
                    12,
                    Act::SSlider(okk, 0.0, 1.0, 20),
                );
                y += 50;
            }
            y
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sun_is_high_at_noon_and_low_at_midnight() {
        // Москва, 21 июня 2026: полдень ~12:30 по Москве (09:30 UTC) — солнце ~57°, полночь — под горизонтом
        let noon = 1_782_034_200.0; // 2026-06-21 09:30 UTC
        let e = super::sun_elev(55.75, 37.62, noon);
        assert!((54.0..60.0).contains(&e), "{e}");
        let e = super::sun_elev(55.75, 37.62, noon + 12.0 * 3600.0);
        assert!(e < -5.0, "{e}");
    }

    #[test]
    fn own_tints_split_background_and_object() {
        let mut s = super::Effects::default();
        assert!(super::set_f32(&mut s, "light.objWarm", 0.9));
        assert_eq!(super::get_f32(&s, "light.objWarm"), Some(0.9));
        // затемнение темнит, синева синит, желтизна желтит
        let d = super::own_tint(0.8, 0.0, 0.0);
        let b = super::own_tint(0.0, 1.0, 0.0);
        let w = super::own_tint(0.0, 0.0, 1.0);
        assert!(d.a > 0.6 && d.c[0] < 0.05);
        assert!(b.c[2] > b.c[0] && w.c[0] > w.c[2]);
    }

    #[test]
    fn night_is_darker_than_dusk() {
        let n = super::sky_tint(-15.0, 0.4);
        let d = super::sky_tint(10.0, 0.4);
        assert!(n.a > 0.35 && d.a < 0.15);
    }
}
