// Скриншоты (--features snap, бывший ysnap): экран замораживается (wlr-screencopy, запасной путь —
// grim; snapcap.rs), поверх — оверлей на каждом мониторе в пиксельном стиле: вуаль со строками
// развёртки, выделение «бегущими муравьями» с ручками, лупа с пиксельной сеткой и пипеткой,
// панель инструментов (перо, рамка, стрелка, маркер, размытие трёх видов, номерки со стрелкой,
// пипетка), палитра и меню «другие цвета». Enter — готово: в буфер и/или в папку, уведомление
// шелла с миниатюрой. Режимы: область, окно (по раскладке niri), экран; снимок окна с рамкой
// и тенью из конфига niri — winshot.rs; текст (tesseract) — в буфер; QR (zbarimg) — под кодом в выделении.
//
//   hikari snap [area|window|screen] [--delay N]   (Print, Alt+Print, Ctrl+Print в конфиге niri)

use crate::app::{App, Msg, SKind};
use crate::config::Settings;
use crate::gfx::{Canvas, Img, C, R};
pub use crate::snapdraw::{draw, paint};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Area,
    Window,
    Screen,
}

impl Mode {
    pub(crate) fn allows_recording(self, r: R, (w, h): (i32, i32)) -> bool {
        self == Self::Area || (self == Self::Screen && r == R::new(0, 0, w, h))
    }

    fn requires_window_hit(self) -> bool {
        crate::features::UMBRIEL && self == Self::Window
    }

    fn click_rect(self, window: Option<R>, full: R) -> Option<R> {
        if self.requires_window_hit() {
            return window.filter(|r| !r.empty());
        }
        match (self, window) {
            (Self::Window, Some(rect)) => Some(rect),
            // Геометрия Umbriel нужна режиму «окно», а обычную область не меняет.
            (Self::Area, Some(rect)) if !crate::features::UMBRIEL => Some(rect),
            _ => Some(full),
        }
    }
}

fn window_hint() -> &'static str {
    crate::i18n::select("наведи курсор на видимое окно", "point at a visible window")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Pen,
    Rect,
    Arrow,
    Marker,
    Mosaic,
    Count,
    /// пипетка: щелчок копирует цвет точки как #rrggbb
    Pick,
    /// лупа: прямоугольник, внутри которого увеличена его середина
    Zoom,
    /// инструмент плагина: его действие, «t:plugin:папка:id» (snapplug.rs)
    Plug(&'static str),
}

pub const TOOLS: &[(Tool, &str, &str, &str)] = &[
    (Tool::Select, "cursor", "t:select", "выделение"),
    (Tool::Pen, "pen", "t:pen", "перо"),
    (Tool::Rect, "rect", "t:rect", "рамка"),
    (Tool::Arrow, "arrow", "t:arrow", "стрелка"),
    (Tool::Marker, "marker", "t:marker", "маркер"),
    (Tool::Mosaic, "mosaic", "t:mosaic", "мозаика"),
    (Tool::Count, "count", "t:count", "номерок"),
    (Tool::Pick, "drop", "t:pick", "пипетка"),
    (Tool::Zoom, "search", "t:zoom", "лупа"),
];
/// клавиши инструментов в порядке TOOLS (V P R A M B N I Z): коды evdev, раскладка не важна
const TOOL_KEYS: [u32; 9] = [47, 25, 19, 30, 50, 48, 49, 23, 44];
/// имена клавиш для `snap key` (проверка без клавиатуры): код и нужен ли ctrl
const KEY_NAMES: [(&str, u32, bool); 24] = [
    ("1", 2, false), ("2", 3, false), ("3", 4, false), ("4", 5, false), ("5", 6, false),
    ("6", 7, false), ("7", 8, false), ("8", 9, false), ("9", 10, false),
    ("z", 44, false),
    ("v", 47, false), ("p", 25, false), ("r", 19, false), ("a", 30, false),
    ("m", 50, false), ("b", 48, false), ("n", 49, false), ("i", 23, false),
    ("o", 24, false), ("g", 34, false), ("[", 26, false), ("]", 27, false),
    ("ctrl+a", 30, true), ("ctrl+r", 19, true),
];
const STEPS: [i32; 3] = [2, 4, 8];
const ZOOMS: [i32; 3] = [2, 3, 4];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Menu {
    /// «другие цвета»
    Colors,
    /// «ещё»: сохранить как, распознать текст
    Extra,
}

pub(crate) const COLOR_ACTS: [&str; 7] = ["c:0", "c:1", "c:2", "c:3", "c:4", "c:5", "c:6"];
/// меню «другие цвета»: набор и недавние (config::RECENT)
pub const MORE: [u32; 16] = [
    0xe02424, 0xf06a1d, 0xf5c518, 0x4caf50, 0x1fb5a8, 0x2f80ed, 0x7b4fe0, 0xd63aa0, //
    0xffffff, 0xc8c8c8, 0x8a8a8a, 0x4a4a4a, 0x0b0909, 0x8b5a2b, 0x9b0000, 0x00334d,
];
pub(crate) const MORE_ACTS: [&str; 16] = [
    "p:0", "p:1", "p:2", "p:3", "p:4", "p:5", "p:6", "p:7", "p:8", "p:9", "p:10", "p:11", "p:12",
    "p:13", "p:14", "p:15",
];
/// недавних цветов в меню
pub const RECENT: usize = 8;
pub(crate) const RECENT_ACTS: [&str; RECENT] =
    ["r:0", "r:1", "r:2", "r:3", "r:4", "r:5", "r:6", "r:7"];

#[derive(Clone, Debug)]
pub struct Mark {
    pub tool: Tool,
    pub pts: Vec<(i32, i32)>,
    pub color: C,
    pub size: i32,
    pub n: u32,
    /// готовое лёгкое размытие (snapdraw::blur): ключ — область, сдвиг, масштаб, радиус
    pub cache: std::cell::RefCell<Option<(BlurKey, Vec<u32>)>>,
    /// метка плагина: что он велел нарисовать
    pub plug: Option<crate::snapplug::PlugMark>,
}

pub type BlurKey = (R, i32, i32, (i32, i32), u32, u32, i32);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Drag {
    New(i32, i32),
    Move(i32, i32, R),
    /// ручка: 0..8 по часовой с левого верхнего угла, исходный прямоугольник
    Handle(u8, R),
    Draw,
    /// панель инструментов за шеститочие: смещение курсора от её угла
    Bar(i32, i32),
}

pub struct Snap {
    pub outputs: HashMap<String, wayland_client::protocol::wl_output::WlOutput>,
    pub imgs: HashMap<String, Arc<Img>>,
    pub mode: Mode,
    pub sel: Option<(String, R)>,
    pub(crate) drag: Option<Drag>,
    pub tool: Tool,
    /// кнопка цвета в панели; usize::MAX — цвет из меню
    pub color: usize,
    /// цвет новых меток
    pub cur: C,
    pub menu: Option<Menu>,
    pub size: i32,
    /// вид размытия: 2 — мягкое, 4 — мозаика, 8 — крупная
    pub blur: i32,
    /// кратность лупы
    pub zoom: i32,
    /// лупу (её номер в marks) отпустили только что: увеличение наезжает
    pub zoomed: Option<(usize, Instant)>,
    /// последний цвет пипетки
    pub picked: Option<C>,
    pub marks: Vec<Mark>,
    pub redo: Vec<Mark>,
    pub ptr: Option<(String, i32, i32)>,
    pub flash: Option<Instant>,
    /// окна на видимых рабочих столах: монитор, рамка, заголовок
    pub wins: Vec<(String, R, String)>,
    pub busy: bool,
    pub record_fps: u8,
    /// выбирают зону записи: ни панели, ни меток, отпустил мышь — пошла запись
    pub rec: bool,
    pub record_error: Option<&'static str>,
    pub hint: Option<(String, Instant)>,
    pub translation: Option<crate::snaptranslate::Panel>,
    pub ocr: bool,
    pub qr: Option<crate::snapqr::Session>,
    /// панель инструментов перетащена сюда (точки монитора выделения); None — под выделением
    pub bar: Option<(i32, i32)>,
    /// где панель нарисована в последнем кадре (snapdraw::toolbar) — от неё считается перетаскивание
    pub bar_rect: std::cell::Cell<Option<R>>,
}

impl Snap {
    pub(crate) fn read_selected_qr(&mut self, size: (i32, i32), tx: calloop::channel::Sender<Msg>) {
        self.qr = None;
        if self.rec || self.mode == Mode::Screen || self.busy || self.flash.is_some()
            || self.drag.is_some() || self.translation.is_some() {
            return;
        }
        let Some((out, sel)) = &self.sel else { return };
        if let Some(img) = self.imgs.get(out) {
            self.qr = crate::snapqr::Session::start(out, *sel, size, img, tx);
        }
    }

    /// цвет, толщина и размытие прошлого снимка. Инструмент — нет: каждый раз начинаем с «выделения»
    fn recall(&mut self, st: &crate::app::State) {
        let (s, t) = (&st.set, &st.t);
        let colors = Self::colors(t);
        if let Some(i) = COLOR_ACTS.iter().position(|a| *a == s.shot_color) {
            (self.color, self.cur) = (i, colors[i]);
        } else if let Some(c) = crate::theme::parse_hex(&s.shot_color) {
            self.pick_color(C::hex(c), t);
        }
        let step = |v: i32| if STEPS.contains(&v) { v } else { 4 };
        (self.size, self.blur) = (step(s.shot_size), step(s.shot_blur));
        self.zoom = if ZOOMS.contains(&s.shot_zoom) { s.shot_zoom } else { 2 };
    }

    /// цвет не из панели; совпал с её кнопкой — подсветить её
    fn pick_color(&mut self, c: C, t: &crate::theme::Theme) {
        self.color = Self::colors(t)
            .iter()
            .position(|x| x.0 & 0xffffff == c.0 & 0xffffff)
            .unwrap_or(usize::MAX);
        self.cur = c;
    }

    pub fn colors(t: &crate::theme::Theme) -> [C; 7] {
        [
            C::hex(0xe02424),
            t.red,
            C::hex(0xffffff),
            C::hex(0x0b0909),
            t.ok,
            t.warn,
            C::hex(0x3a9fd0),
        ]
    }
    pub(crate) fn cur_sel(&self, out: &str) -> Option<R> {
        self.sel.as_ref().filter(|s| s.0 == out).map(|s| s.1)
    }
}

/// grim -t ppm: P6, ширина, высота, 255, RGB
pub(crate) fn parse_ppm(b: &[u8]) -> Option<Img> {
    let mut fields = vec![];
    let mut i = 0;
    while fields.len() < 4 && i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) == Some(&b'#') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let s = i;
        while i < b.len() && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(String::from_utf8_lossy(&b[s..i]).to_string());
    }
    i += 1;
    if fields.first().map(|f| f != "P6").unwrap_or(true) {
        return None;
    }
    let w: i32 = fields.get(1)?.parse().ok()?;
    let h: i32 = fields.get(2)?.parse().ok()?;
    let data = b.get(i..i + (w * h * 3) as usize)?;
    let px = data
        .chunks_exact(3)
        .map(|p| 0xff000000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32)
        .collect();
    Some(Img { w, h, px })
}

/// монитор через grim (запасной путь снимка); cursor — с курсором (-c)
pub fn grab(out: &str, cursor: bool) -> Option<Img> {
    let mut c = std::process::Command::new("grim");
    if cursor {
        c.arg("-c");
    }
    let o = c.args(["-o", out, "-t", "ppm", "-"]).output().ok()?;
    if !o.status.success() {
        return None;
    }
    parse_ppm(&o.stdout)
}

/// окна видимых рабочих столов в координатах их мониторов
pub(crate) fn niri_windows(
    ws: &serde_json::Value,
    wins: &serde_json::Value,
) -> Vec<(String, R, String)> {
    let mut active: HashMap<u64, String> = HashMap::new();
    for w in ws.as_array().into_iter().flatten() {
        if w["is_active"].as_bool().unwrap_or(false) {
            if let (Some(id), Some(out)) = (w["id"].as_u64(), w["output"].as_str()) {
                active.insert(id, out.to_string());
            }
        }
    }
    let mut v = vec![];
    for w in wins.as_array().into_iter().flatten() {
        let Some(out) = w["workspace_id"].as_u64().and_then(|i| active.get(&i)) else {
            continue;
        };
        let l = &w["layout"];
        let (Some(px), Some(py)) = (
            l["tile_pos_in_workspace_view"][0].as_f64(),
            l["tile_pos_in_workspace_view"][1].as_f64(),
        ) else {
            continue;
        };
        let ox = l["window_offset_in_tile"][0].as_f64().unwrap_or(0.0);
        let oy = l["window_offset_in_tile"][1].as_f64().unwrap_or(0.0);
        let ww = l["window_size"][0].as_f64().unwrap_or(0.0);
        let wh = l["window_size"][1].as_f64().unwrap_or(0.0);
        let r = R::new(
            (px + ox).round() as i32,
            (py + oy).round() as i32,
            ww as i32,
            wh as i32,
        );
        // сверху — фокусное и плавающие
        let title = w["title"].as_str().unwrap_or("").to_string();
        if w["is_floating"].as_bool().unwrap_or(false) || w["is_focused"].as_bool().unwrap_or(false)
        {
            v.insert(0, (out.clone(), r, title));
        } else {
            v.push((out.clone(), r, title));
        }
    }
    v
}

/// конец прямой от a к b, повёрнутой к ближайшему из углов через 45°
pub(crate) fn snap45(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    let (dx, dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
    let step = std::f32::consts::FRAC_PI_4;
    let ang = (dy.atan2(dx) / step).round() * step;
    let len = (dx * dx + dy * dy).sqrt();
    // по диагонали — длина по проекции, чтобы конец шёл за курсором
    let len = if (ang / step).round() as i32 % 2 != 0 {
        (dx.abs() + dy.abs()) / 2.0 * std::f32::consts::SQRT_2
    } else {
        len
    };
    (
        a.0 + (len * ang.cos()).round() as i32,
        a.1 + (len * ang.sin()).round() as i32,
    )
}

/// конец квадрата от a в сторону b: сторона — бо́льшая из сторон
pub(crate) fn square(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let s = dx.abs().max(dy.abs());
    let sg = |v: i32| if v < 0 { -1 } else { 1 };
    (a.0 + sg(dx) * s, a.1 + sg(dy) * s)
}

pub(crate) fn norm(x0: i32, y0: i32, x1: i32, y1: i32) -> R {
    R::new(
        x0.min(x1),
        y0.min(y1),
        (x1 - x0).abs() + 1,
        (y1 - y0).abs() + 1,
    )
}

pub(crate) fn handles(r: R) -> [R; 8] {
    let s = 8;
    let (x0, x1, xm) = (r.x - s / 2, r.right() - s / 2, r.x + r.w / 2 - s / 2);
    let (y0, y1, ym) = (r.y - s / 2, r.bottom() - s / 2, r.y + r.h / 2 - s / 2);
    [
        R::new(x0, y0, s, s),
        R::new(xm, y0, s, s),
        R::new(x1, y0, s, s),
        R::new(x1, ym, s, s),
        R::new(x1, y1, s, s),
        R::new(xm, y1, s, s),
        R::new(x0, y1, s, s),
        R::new(x0, ym, s, s),
    ]
}

// ── настройки ──────────────────────────────────────────────────────────────
pub const DEFAULT_PATH: &str = "~/Pictures/Screenshots/%d-%m-%y %H-%M-%S.png";

/// куда идёт готовый снимок (shotSave): буфер, папка или оба
pub fn save_copy(s: &Settings) -> bool {
    s.shot_save != "folder"
}
pub fn save_file(s: &Settings) -> bool {
    s.shot_save != "clipboard"
}

/// недавние цвета меню, новые — первыми
pub fn recent(s: &Settings) -> Vec<C> {
    s.shot_recent
        .iter()
        .filter_map(|c| crate::theme::parse_hex(c))
        .map(C::hex)
        .take(RECENT)
        .collect()
}

/// цвет — в начало недавних (без повторов)
pub fn remember(s: &mut Settings, c: C) {
    let hex = format!("#{:06x}", c.0 & 0xffffff);
    s.shot_recent.retain(|x| !x.eq_ignore_ascii_case(&hex));
    s.shot_recent.insert(0, hex);
    s.shot_recent.truncate(RECENT);
}

/// время по шаблону strftime (libc: те же коды, что у screenshot-path niri)
pub fn strftime(fmt: &str) -> String {
    let Ok(f) = std::ffi::CString::new(fmt) else {
        return fmt.to_string();
    };
    let mut buf = vec![0u8; 4096];
    // SAFETY: localtime_r в свой tm, strftime пишет не больше buf.len() байт
    let n = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        libc::strftime(
            buf.as_mut_ptr() as *mut libc::c_char,
            buf.len(),
            f.as_ptr(),
            &tm,
        )
    };
    if n == 0 && !fmt.is_empty() {
        return fmt.to_string();
    }
    String::from_utf8_lossy(&buf[..n]).to_string()
}

/// папка и имя файла для снимка сейчас (shotPath); файл уже есть — « (2)», « (3)»…
pub fn target(s: &Settings) -> (PathBuf, String) {
    let tpl = if s.shot_path.trim().is_empty() {
        DEFAULT_PATH
    } else {
        s.shot_path.as_str()
    };
    let full = hikari_px::paths::expand(&strftime(tpl));
    let dir = full
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_else(hikari_px::paths::pictures);
    let name = full
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| strftime("%Y-%m-%d %H-%M-%S.png"));
    let (stem, ext) = match name.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")),
        _ => (name.clone(), String::new()),
    };
    let mut pick = name;
    for i in 2..1000 {
        if !dir.join(&pick).exists() {
            break;
        }
        pick = format!("{stem} ({i}){ext}");
    }
    (dir, pick)
}

/// первый запуск: настройки отдельного ysnap (~/.config/ysnap.json) — в настройки шелла, один раз
pub fn import_ysnap(s: &mut Settings) -> bool {
    if s.shot_imported {
        return false;
    }
    s.shot_imported = true;
    let Some(v) = std::fs::read_to_string(hikari_px::paths::config_dir().join("ysnap.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    else {
        return true;
    };
    let st = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(str::to_string)
    };
    if let Some(x) = st("save").filter(|x| matches!(x.as_str(), "both" | "folder" | "clipboard")) {
        s.shot_save = x;
    }
    if let Some(x) = st("screenshotPath") {
        s.shot_path = x;
    }
    if let Some(x) = st("shotConfirm").filter(|x| matches!(x.as_str(), "enter" | "instant")) {
        s.shot_confirm = x;
    }
    let b = |k: &str, d: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(d);
    s.shot_loupe = b("shotLoupe", s.shot_loupe);
    s.shot_notify = b("shotNotify", s.shot_notify);
    s.shot_pointer = b("showPointer", s.shot_pointer);
    if let Some(a) = v.get("recentColors").and_then(|x| x.as_array()) {
        s.shot_recent = a
            .iter()
            .filter_map(|c| c.as_str())
            .filter(|c| crate::theme::parse_hex(c).is_some())
            .map(str::to_string)
            .take(RECENT)
            .collect();
    }
    true
}

// ── поведение ──────────────────────────────────────────────────────────────
/// инструмент по действию кнопки: встроенный или работающего плагина
fn tool_of(st: &crate::app::State, a: &str) -> Option<Tool> {
    if let Some(t) = TOOLS.iter().find(|t| t.2 == a) {
        return Some(t.0);
    }
    (crate::snapbar::is_tool(a) && crate::snapplug::part(st, a).is_some())
        .then(|| Tool::Plug(crate::snapbar::intern(a)))
}

/// кнопка плагина («t:plugin:папка:id», «x:plugin:папка:id»): есть ли такая, знает только шелл
fn plug_act(a: &str) -> bool {
    a.strip_prefix("t:").or(a.strip_prefix("x:")).and_then(crate::plugins::split).is_some()
}

/// имя кнопки панели из IPC → то же &'static str, что у зоны (snap_btn сравнивает строки)
fn btn_act(a: &str) -> Option<&'static str> {
    const OTHER: [&str; 18] = [
        "z:2", "z:3", "z:4",
        "redo", "extra", "b:2", "b:4", "b:8", "more", "undo", "copy", "save", "saveas", "ocr", "qr", "close", "s:2", "s:4",
    ];
    TOOLS
        .iter()
        .map(|t| t.2)
        .chain(COLOR_ACTS)
        .chain(MORE_ACTS)
        .chain(RECENT_ACTS)
        .chain(OTHER)
        .chain(["s:8", "annotate", "translate"])
        .chain(crate::snaptranslate::ACTIONS.iter().copied())
        .chain(hikari_launch::translate::languages::LANGS.iter().map(|l| l.code))
        .find(|x| *x == a)
}

/// команда `snap …` понятна шеллу (cmd::msg_ok)
pub fn cmd_ok(mut w: std::str::SplitWhitespace) -> bool {
    let rest: Vec<&str> = w.by_ref().collect();
    match rest.first().copied() {
        None => true,
        Some("drag") => rest.len() == 5 && rest[1..].iter().all(|x| x.parse::<f64>().is_ok()),
        Some("btn") => rest.len() == 2 && (btn_act(rest[1]).is_some() || plug_act(rest[1])),
        Some("key") => rest.len() == 2 && (matches!(rest[1], "enter" | "esc" | "space" | "tab")
            || KEY_NAMES.iter().any(|k| k.0 == rest[1])),
        Some(m) => {
            let tail = &rest[if matches!(m, "area" | "window" | "screen") {
                1
            } else {
                0
            }..];
            match tail {
                [] => true,
                ["--delay", n] => n.parse::<u32>().is_ok(),
                _ => false,
            }
        }
    }
}

pub(crate) fn copy_text(s: &str) {
    use std::io::Write;
    if let Ok(mut ch) = std::process::Command::new("wl-copy")
        .stdin(std::process::Stdio::piped())
        .spawn()
    {
        if let Some(i) = ch.stdin.as_mut() {
            let _ = i.write_all(s.as_bytes());
        }
        drop(ch.stdin.take());
        let _ = ch.wait();
    }
}

/// снимок сделан (flash): оверлей сразу прозрачен и закрывается; курсор в углу — ждём, пока уйдёт,
/// не дольше стольких мс
const HOLD: u128 = 4000;

/// курсор у угла экрана (горячий угол niri — пиксель в углу; берём с запасом)
fn in_corner(x: i32, y: i32, w: i32, h: i32) -> bool {
    let near = |v: i32, max: i32| v <= 2 || v >= max - 3;
    near(x, w) && near(y, h)
}

/// PNG в файл (если путь есть) и/или в буфер; Some — ошибка записи
pub(crate) fn store(png: &[u8], path: Option<&std::path::Path>, copy: bool) -> Option<String> {
    let mut err = None;
    if let Some(p) = path {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(p, png) {
            err = Some(e.to_string());
        }
    }
    if copy {
        use std::io::Write;
        if let Ok(mut ch) = std::process::Command::new("wl-copy")
            .args(["-t", "image/png"])
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(i) = ch.stdin.as_mut() {
                let _ = i.write_all(png);
            }
            drop(ch.stdin.take());
            let _ = ch.wait();
        }
    }
    err
}

pub(crate) enum Picked {
    Path(PathBuf),
    Cancel,
    NoDialog,
}

/// «сохранить как…»: zenity, иначе kdialog
pub(crate) fn pick_save(dir: &std::path::Path, name: &str) -> Picked {
    let start = dir.join(name);
    let mut c = if crate::proc::which("zenity") {
        let mut c = std::process::Command::new("zenity");
        c.args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            "--file-filter=PNG | *.png",
        ])
        .arg(format!("--filename={}", start.display()));
        c
    } else if crate::proc::which("kdialog") {
        let mut c = std::process::Command::new("kdialog");
        c.arg("--getsavefilename").arg(&start).arg("*.png");
        c
    } else {
        return Picked::NoDialog;
    };
    let out = c
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match out
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| !p.is_empty())
    {
        Some(p) => Picked::Path(PathBuf::from(p)),
        None => Picked::Cancel,
    }
}

impl App {
    pub fn on_snap_ready(
        &mut self,
        imgs: HashMap<String, Img>,
        wins: Vec<(String, R, String)>,
        mode: Mode,
        focus: String,
    ) {
        self.st.snap_wait = false;
        let rec = std::mem::take(&mut self.st.snap_record);
        if imgs.is_empty() {
            self.toast_note("скриншот не вышел", "нужен grim (пакет grim)");
            return;
        }
        // пока снимали, заперли экран — оверлей поверх замка не нужен
        if self.st.locked {
            return;
        }
        let outs: Vec<String> = imgs.keys().cloned().collect();
        let mut sn = Snap {
            outputs: outs.iter().filter_map(|s| Some((s.clone(), self.output_obj(s)?))).collect(),
            imgs: imgs.into_iter().map(|(k, v)| (k, Arc::new(v))).collect(),
            mode,
            sel: None,
            drag: None,
            tool: Tool::Select,
            color: 0,
            cur: Snap::colors(&self.st.t)[0],
            menu: None,
            size: 4,
            blur: 4,
            zoom: 2,
            zoomed: None,
            picked: None,
            marks: vec![],
            redo: vec![],
            ptr: None,
            flash: None,
            wins,
            busy: false,
            record_fps: self.st.set.record_settings.rate(),
            rec,
            record_error: None,
            hint: None,
            translation: None,
            ocr: crate::proc::which("tesseract"),
            qr: None,
            bar: None,
            bar_rect: Default::default(),
        };
        sn.recall(&self.st);
        // фокус niri неизвестен — первый монитор
        let focus = if sn.imgs.contains_key(&focus) {
            focus
        } else {
            outs[0].clone()
        };
        if mode == Mode::Screen {
            let (w, h) = self.snap_out_size(&focus);
            sn.sel = Some((focus.clone(), R::new(0, 0, w, h)));
        }
        self.st.snap = Some(sn);
        // мгновенный режим: снимок экрана — без оверлея, сразу в буфер и/или в папку
        if mode == Mode::Screen && (self.st.snap_instant || self.st.set.shot_confirm == "instant") {
            self.snap_done();
            self.snap_close();
            return;
        }
        for o in outs {
            let kb = if o == focus {
                KeyboardInteractivity::Exclusive
            } else {
                KeyboardInteractivity::None
            };
            self.mk(
                SKind::Snap,
                &o,
                Layer::Overlay,
                "hikari-screenshot",
                Anchor::all(),
                (0, 0),
                (0, 0, 0, 0),
                -1,
                kb,
            );
        }
    }

    pub fn snap_close(&mut self) {
        self.snap_press = None;
        self.st.snap = None;
        for id in self.find(&SKind::Snap) {
            self.destroy(id);
        }
    }

    /// логический размер монитора: поверхность оверлея, иначе xdg_output
    pub fn snap_out_size(&self, name: &str) -> (i32, i32) {
        if let Some(s) = self
            .surfs
            .values()
            .find(|s| s.kind == SKind::Snap && s.output == name && s.w > 0)
        {
            return (s.w, s.h);
        }
        self.output_size(name)
    }

    /// мышь над оверлеем (input.rs отдаёт сюда всё, что над SKind::Snap): протяжка, рисование и
    /// лупа — snap_pointer; кнопки панелей — зоны (нажал и отпустил на той же)
    pub fn snap_on_pointer(&mut self, id: u32, e: &PointerEvent) {
        use crate::ui::{Act, Cur};
        let prev = self.ptr.map(|p| p.0);
        let (x, y) = e.position;
        let zone = self.zone_at(id, x, y);
        let on_btn = zone
            .as_ref()
            .is_some_and(|z| matches!(z.act, Act::SnapBtn(_)));
        if matches!(e.kind, PointerEventKind::Press { button: 0x110, .. })
            && zone.as_ref().is_some_and(|z| z.act == Act::SnapBtn("tr-grip"))
        {
            if let Some(p) = self.st.snap.as_mut().and_then(|s| s.translation.as_mut()) {
                p.start_grip(x, y);
            }
            self.snap_press = None;
            self.ptr = Some((id, x, y));
            self.snap_cursor(Shape::Grabbing);
            self.mark(id);
            return;
        }
        // шеститочие панели: левой кнопкой — тащить панель
        if matches!(e.kind, PointerEventKind::Press { button: 0x110, .. })
            && zone.as_ref().is_some_and(|z| z.act == Act::SnapBtn("grip"))
        {
            self.snap_grip(x, y);
            self.ptr = Some((id, x, y));
            self.mark(id);
            return;
        }
        let took = match e.kind {
            PointerEventKind::Motion { .. } => self.snap_pointer(id, 0, x, y, 0, on_btn),
            PointerEventKind::Press { button, .. } => {
                self.snap_pointer(id, 1, x, y, button, on_btn)
            }
            PointerEventKind::Release { button, .. } if self.snap_press.is_none() => {
                self.snap_pointer(id, 2, x, y, button, on_btn)
            }
            PointerEventKind::Axis { vertical, .. } => {
                let d = if vertical.value120 != 0 {
                    vertical.value120.signum()
                } else if vertical.discrete != 0 {
                    vertical.discrete.signum()
                } else { self.st.snap.as_mut().and_then(|s| s.translation.as_mut()).map_or(0, |p| p.wheel_delta(vertical.absolute)) };
                if d != 0 {
                    self.snap_wheel(d);
                }
                true
            }
            _ => false,
        };
        if self.surfs.contains_key(&id) {
            self.ptr = Some((id, x, y));
        }
        match e.kind {
            PointerEventKind::Enter { serial } => {
                self.enter_serial = serial;
                self.cursor_now = None;
                self.snap_cursor(Shape::Crosshair);
            }
            PointerEventKind::Leave { .. } => {
                if let Some(p) = self.st.snap.as_mut().and_then(|s| s.translation.as_mut()) {
                    p.end_grip();
                    p.end_text();
                }

                if self.ptr.map(|p| p.0) == Some(id) {
                    self.ptr = None;
                }
                self.snap_press = None;
            }
            PointerEventKind::Motion { .. } => {
                let p=self.st.snap.as_ref().filter(|sn|sn.sel.as_ref().is_some_and(|(out,_)|self.surfs.get(&id).is_some_and(|s|&s.output==out))).and_then(|s|s.translation.as_ref());
                let shape=if p.is_some_and(|p|p.gripping()){Shape::Grabbing}
                else if p.is_some_and(|p|p.text_dragging() || !on_btn && p.hit_text(x,y)){Shape::Text}
                else {match self.zone_at(id,x,y).map(|z|z.cur){
                    Some(Cur::Pointer)=>Shape::Pointer,
                    Some(Cur::Grab)=>Shape::Grab,
                    Some(Cur::Default) if on_btn=>Shape::Default,
                    _=>Shape::Crosshair,
                }};
                self.snap_cursor(shape);
            }
            PointerEventKind::Press { button, .. } if !took && button == 0x110 => {
                self.snap_press = self.zone_at(id, x, y).and_then(|z| {
                    let Act::SnapBtn(b) = z.act else { return None };
                    let qr_click = if b.starts_with("qr-") {
                        let out = &self.surfs.get(&id)?.output;
                        Some(self.st.snap.as_ref()?.qr.as_ref()?.click(out)?)
                    } else { None };
                    Some((id, b, qr_click))
                });
            }
            PointerEventKind::Release { button, .. } => {
                if let Some((pid, b, qr_click)) = self.snap_press.take() {
                    if pid == id && self.zone_at(id, x, y).is_some_and(|z| z.act == Act::SnapBtn(b)) {
                        if let Some(click) = qr_click {
                            if button == 0x110 { self.snap_qr_click(id, b, &click); }
                        } else { self.snap_btn(b); }
                    }
                }
            }
            _ => {}
        }
        // мышь меняет только свой монитор (и тот, откуда ушла: там гаснут лупа и перекрестье)
        for sid in [Some(id), prev].into_iter().flatten() {
            if let Some(s) = self.surfs.get_mut(&sid).filter(|s| s.kind == SKind::Snap) {
                s.dirty = true;
            }
        }
    }

    /// форма курсора над оверлеем (перекрестье — его нет среди Cur шелла)
    pub(crate) fn snap_cursor(&mut self, c: Shape) {
        if self.cursor_now == Some(c) {
            return;
        }
        self.cursor_now = Some(c);
        if let Some(d) = &self.cursor_dev {
            d.set_shape(self.enter_serial, c);
        }
    }

    /// перерисовать оверлей одного монитора
    pub(crate) fn snap_dirty_out(&mut self, name: &str) {
        for s in self
            .surfs
            .values_mut()
            .filter(|s| s.kind == SKind::Snap && s.output == name)
        {
            s.dirty = true;
        }
    }

    /// `snap [area|window|screen] [--delay N]` из IPC: оверлей открыт — закрыть; идёт запись —
    /// завершить её. Для проверки без
    /// мыши и клавиатуры (nest.sh): drag X0 Y0 X1 Y1 — протяжка на мониторе в фокусе, btn ДЕЙСТВИЕ —
    /// кнопка панели (t:pen, c:1, s:8, save…), key enter|esc|space|tab|p|ctrl+a… (KEY_NAMES)
    pub fn snap_ipc(&mut self, args: &str) {
        let w: Vec<&str> = args.split_whitespace().collect();
        match w.first().copied() {
            Some("drag") => {
                let v: Vec<f64> = w[1..].iter().filter_map(|x| x.parse().ok()).collect();
                let out = self
                    .st
                    .snap
                    .as_ref()
                    .and_then(|s| s.sel.as_ref().map(|x| x.0.clone()))
                    .unwrap_or_else(|| self.focus_out());
                if let (Some(sid), &[x0, y0, x1, y1]) = (self.find_on(&SKind::Snap, &out), &v[..]) {
                    self.snap_pointer(sid, 1, x0, y0, 0x110, false);
                    self.snap_pointer(sid, 0, (x0 + x1) / 2.0, (y0 + y1) / 2.0, 0, false);
                    self.snap_pointer(sid, 0, x1, y1, 0, false);
                    self.snap_pointer(sid, 2, x1, y1, 0x110, false);
                }
                return;
            }
            Some("btn") => {
                if let Some(a) = w.get(1).filter(|a| btn_act(a).is_some() || plug_act(a)) {
                    self.snap_btn(a);
                }
                return;
            }
            Some("key") => {
                if let Some(&(_, raw_code, ctrl)) = KEY_NAMES.iter().find(|k| Some(k.0) == w.get(1).copied()) {
                    let was = std::mem::replace(&mut self.mods.ctrl, ctrl);
                    self.snap_key(&KeyEvent { time: 0, raw_code, keysym: Keysym::NoSymbol, utf8: None });
                    self.mods.ctrl = was;
                    return;
                }
                let ks = match w.get(1).copied() {
                    Some("enter") => Keysym::Return,
                    Some("esc") => Keysym::Escape,
                    Some("space") => Keysym::space,
                    Some("tab") => Keysym::Tab,
                    _ => return,
                };
                self.snap_key(&KeyEvent {
                    time: 0,
                    raw_code: 0,
                    keysym: ks,
                    utf8: None,
                });
                return;
            }
            _ => {}
        }
        if self.record_stop_from_snap() {
            return;
        }
        let delay = w
            .iter()
            .position(|a| *a == "--delay")
            .and_then(|i| w.get(i + 1))
            .and_then(|d| d.parse().ok())
            .unwrap_or(0u32)
            .min(60);
        if self.st.snap.is_some() {
            self.snap_close();
            return;
        }
        if self.st.annotate.as_ref().is_some_and(|a| a.drawing) { self.annotate_mode(false); }
        match w
            .iter()
            .find(|a| !a.starts_with('-') && a.parse::<u32>().is_err())
            .copied()
        {
            // окно в фокусе сразу, без оверлея (как screenshot-window)
            Some("window") if crate::features::NIRI => self.window_shot(None),
            Some("window") => self.snap_start(Mode::Window, delay, false),
            Some("screen") => self.snap_start(Mode::Screen, delay, true),
            _ => self.snap_start(Mode::Area, delay, false),
        }
    }

    pub(crate) fn snap_hint(&mut self, s: &str) {
        if let Some(sn) = &mut self.st.snap {
            sn.hint = Some((s.to_string(), Instant::now()));
        }
    }

    /// мышь над оверлеем; true — событие наше
    pub fn snap_pointer(
        &mut self,
        sid: u32,
        kind: u8,
        x: f64,
        y: f64,
        button: u32,
        on_btn: bool,
    ) -> bool {
        let Some(out) = self.surfs.get(&sid).map(|s| s.output.clone()) else {
            return false;
        };
        let (w, h) = self.surfs.get(&sid).map(|s| (s.w, s.h)).unwrap_or((0, 0));
        let shift = self.mods.shift;
        // чем метит инструмент плагина; None — выбран встроенный
        let plug = match self.st.snap.as_ref().map(|s| s.tool) {
            Some(Tool::Plug(a)) => crate::snapplug::part(&self.st, a).map(|p| crate::snapplug::shape(p.1)),
            _ => None,
        };
        let Some(sn) = &mut self.st.snap else {
            return false;
        };
        if let Some(p) = sn.translation.as_mut() {
            if !sn.sel.as_ref().is_some_and(|(name,_)|name==&out){return !on_btn;}
            if p.gripping() {
                if kind == 0 { p.move_grip(x, y); }
                if kind == 2 && button == 0x110 { p.end_grip(); }
                return true;
            }
            if p.text_dragging(){
                if kind==0 || kind==2&&button==0x110{p.move_text(x,y);}
                if kind==2&&button==0x110{p.end_text();}
                return true;
            }
            if kind==1 && button==0x110 && !on_btn{
                p.start_text(x,y);
                return true;
            }
            return !on_btn;
        }
        let (xi, yi) = ((x as i32).clamp(0, w - 1), (y as i32).clamp(0, h - 1));
        if sn.flash.is_some() || sn.busy {
            // снимок сделан: курсор нужен только snap_tick — ушёл ли он из угла
            sn.ptr = Some((out, xi, yi));
            return true;
        }
        let prev = sn.ptr.as_ref().map(|p| p.0.clone()).filter(|p| *p != out);
        sn.ptr = Some((out.clone(), xi, yi));
        // Выделение на другом мониторе тоже потеряет прежнюю подпись.
        let old_sel = (kind == 1 && button == 0x110 && !on_btn)
            .then(|| sn.sel.as_ref().map(|(name, _)| name.clone())).flatten();
        if let Some(name) = old_sel.filter(|name| name != &out) {
            self.snap_dirty_out(&name);
        }
        self.snap_dirty_out(&out);
        if let Some(p) = prev {
            self.snap_dirty_out(&p);
        }
        let Some(sn) = &mut self.st.snap else {
            return false;
        };
        match kind {
            // движение
            0 => {
                let Some(d) = sn.drag else { return false };
                match d {
                    Drag::New(_, _) if sn.mode.requires_window_hit() => {}
                    Drag::New(x0, y0) => sn.sel = Some((out, norm(x0, y0, xi, yi))),
                    Drag::Move(dx, dy, r0) => {
                        let nx = (xi - dx).clamp(0, w - r0.w);
                        let ny = (yi - dy).clamp(0, h - r0.h);
                        sn.sel = Some((out, R::new(nx, ny, r0.w, r0.h)));
                    }
                    Drag::Handle(k, r0) => {
                        let (mut x0, mut y0, mut x1, mut y1) =
                            (r0.x, r0.y, r0.right() - 1, r0.bottom() - 1);
                        match k {
                            0 => (x0, y0) = (xi, yi),
                            1 => y0 = yi,
                            2 => (x1, y0) = (xi, yi),
                            3 => x1 = xi,
                            4 => (x1, y1) = (xi, yi),
                            5 => y1 = yi,
                            6 => (x0, y1) = (xi, yi),
                            _ => x0 = xi,
                        }
                        sn.sel = Some((out, norm(x0, y0, x1, y1)));
                    }
                    Drag::Bar(dx, dy) => sn.bar = Some((xi - dx, yi - dy)),
                    Drag::Draw => {
                        if let Some(m) = sn.marks.last_mut() {
                            // Shift: стрелки (и стрелка номерка) — по 45°, рамка, маркер и размытие — квадрат
                            use crate::snapplug::Shape;
                            let shape = m.plug.as_ref().map(|p| p.shape);
                            if shape == Some(Shape::Point) {
                                m.pts[0] = (xi, yi);
                                return true;
                            }
                            let to = match (shift, m.tool) {
                                (true, Tool::Plug(_)) if shape == Some(Shape::Line) => snap45(m.pts[0], (xi, yi)),
                                (true, Tool::Plug(_)) => square(m.pts[0], (xi, yi)),
                                (true, Tool::Arrow | Tool::Count) => snap45(m.pts[0], (xi, yi)),
                                (true, Tool::Rect | Tool::Marker | Tool::Mosaic | Tool::Zoom) => {
                                    square(m.pts[0], (xi, yi))
                                }
                                _ => (xi, yi),
                            };
                            if m.tool == Tool::Pen && shift {
                                // Shift: прямая от начала штриха, по 45°
                                let a = m.pts[0];
                                m.pts = vec![a, snap45(a, (xi, yi))];
                            } else if m.tool == Tool::Pen {
                                if m.pts.last() != Some(&(xi, yi)) {
                                    m.pts.push((xi, yi));
                                }
                            } else if m.pts.len() >= 2 {
                                m.pts[1] = to;
                            } else {
                                m.pts.push(to);
                            }
                        }
                    }
                }
                true
            }
            // нажатие
            1 => {
                if on_btn {
                    return false;
                }
                // правая и прочие кнопки ничего не делают (отмена — Esc)
                if button != 0x110 {
                    return true;
                }
                // щелчок мимо меню закрывает его, и только
                if sn.menu.take().is_some() {
                    return true;
                }
                let sel = sn.cur_sel(&out);
                if sn.tool == Tool::Pick {
                    // цвет точки снимка: снимок в физических пикселях, масштаб бывает дробным (1.25)
                    if let Some(img) = sn.imgs.get(&out) {
                        let px = ((x * img.w as f64 / w.max(1) as f64) as i32).clamp(0, img.w - 1);
                        let py = ((y * img.h as f64 / h.max(1) as f64) as i32).clamp(0, img.h - 1);
                        let c = img.px[(py * img.w + px) as usize] & 0xffffff;
                        copy_text(&format!("#{c:06x}"));
                        sn.picked = Some(C::hex(c));
                        remember(&mut self.st.set, C::hex(c));
                        // с выделением цвет показан в ряду пипетки под панелью
                        if sn.sel.is_none() {
                            self.snap_hint(&crate::tf!(
                                "цвет #{:06x} скопирован",
                                "colour #{:06x} copied",
                                c
                            ));
                        }
                    }
                    return true;
                }
                if let Some(r) = sel {
                    if let Some(k) = handles(r).iter().position(|hr| hr.inset(-3).contains(x, y)) {
                        sn.qr = None;
                        sn.drag = Some(Drag::Handle(k as u8, r));
                        return true;
                    }
                    if sn.tool == Tool::Select && r.contains(x, y) {
                        sn.qr = None;
                        sn.drag = Some(Drag::Move(xi - r.x, yi - r.y, r));
                        return true;
                    }
                }
                // инструмент рисования: где угодно на мониторе выделения, и за рамкой тоже (в файл
                // попадёт то, что внутри неё)
                if sn.tool != Tool::Select {
                    // плагин выключили, пока оверлей открыт: метить нечем
                    let gone = matches!(sn.tool, Tool::Plug(_)) && plug.is_none();
                    if !gone && sn.sel.as_ref().is_some_and(|s| s.0 == out) {
                        let n =
                            sn.marks.iter().filter(|m| m.tool == Tool::Count).count() as u32 + 1;
                        sn.marks.push(Mark {
                            tool: sn.tool,
                            pts: vec![(xi, yi)],
                            color: sn.cur,
                            size: match sn.tool {
                                Tool::Mosaic => sn.blur,
                                Tool::Zoom => sn.zoom,
                                _ => sn.size,
                            },
                            n,
                            cache: Default::default(),
                            plug: plug.map(crate::snapplug::PlugMark::new),
                        });
                        sn.redo.clear();
                        // номерок тоже тянется: протяжка — стрелка от него к курсору
                        sn.drag = Some(Drag::Draw);
                    }
                    // выделение на другом мониторе: его метки здесь не рисуются — щелчок ничего не делает
                    if sn.sel.is_some() {
                        return true;
                    }
                }
                sn.qr = None;
                // новое выделение; метки (в координатах экрана) остаются
                match sn.mode {
                    Mode::Screen => sn.sel = Some((out.clone(), R::new(0, 0, w, h))),
                    _ => {
                        sn.sel = None;
                        sn.drag = Some(Drag::New(xi, yi));
                    }
                }
                true
            }
            // отпускание: только левой (правая не обрывает начатое)
            _ => {
                if button != 0x110 {
                    return true;
                }
                let Some(d) = sn.drag.take() else {
                    return false;
                };
                let picked = matches!(d, Drag::New(..));
                if let Drag::New(x0, y0) = d {
                    // В режиме окна Umbriel нет подмены целым экраном или произвольной областью.
                    if sn.mode.requires_window_hit() || (x0 - xi).abs() < 4 && (y0 - yi).abs() < 4 {
                        let win = sn
                            .wins
                            .iter()
                            .find(|(o, r, _)| *o == out && r.contains(x, y))
                            .map(|(_, r, _)| r.inter(&R::new(0, 0, w, h)));
                        sn.sel = sn.mode.click_rect(win, R::new(0, 0, w, h))
                            .map(|r| (out, r));
                        if sn.mode.requires_window_hit() && sn.sel.is_none() {
                            sn.hint = Some((window_hint().to_owned(), Instant::now()));
                        }
                    }
                }
                if let Drag::Draw = d {
                    if sn.marks.last().is_some_and(|m| m.tool == Tool::Zoom && m.pts.len() > 1) {
                        sn.zoomed = Some((sn.marks.len() - 1, Instant::now()));
                    }
                    // нулевая рамка/стрелка — убрать
                    if let Some(m) = sn.marks.last_mut() {
                        if let Some(p) = &m.plug {
                            // метка плагина: дрогнувший щелчок — не область
                            let (a, b) = (m.pts[0], m.pts[m.pts.len() - 1]);
                            if p.shape != crate::snapplug::Shape::Point
                                && (a.0 - b.0).abs() < 4 && (a.1 - b.1).abs() < 4
                            {
                                sn.marks.pop();
                            } else {
                                self.snap_plug_ask();
                            }
                            return true;
                        }
                        if m.tool != Tool::Pen && m.tool != Tool::Count && m.pts.len() < 2 {
                            sn.marks.pop();
                        } else if m.tool == Tool::Count && m.pts.len() >= 2 {
                            // протянул не дальше края номерка — просто номерок
                            let (a, b) = (m.pts[0], m.pts[1]);
                            let r = crate::snapdraw::count_side(m.size) / 2 + 4;
                            if (b.0 - a.0).pow(2) + (b.1 - a.1).pow(2) <= r * r {
                                m.pts.truncate(1);
                            }
                        }
                    }
                }
                if sn.rec {
                    if picked {
                        self.record_area();
                    }
                    return true;
                }
                // мгновенный режим: выделил (протянул или щёлкнул по окну) — снимок готов
                if picked && sn.sel.is_some() && self.st.set.shot_confirm == "instant" {
                    self.snap_done();
                } else if matches!(d, Drag::New(..) | Drag::Handle(..) | Drag::Move(..)) {
                    sn.read_selected_qr((w, h), self.tx.clone());
                }
                true
            }
        }
    }

    /// нажали на шеститочие панели: дальше её тащит курсор (Drag::Bar)
    pub fn snap_grip(&mut self, x: f64, y: f64) {
        let Some(sn) = &mut self.st.snap else { return };
        if let Some(r) = sn.bar_rect.get() {
            sn.drag = Some(Drag::Bar(x as i32 - r.x, y as i32 - r.y));
        }
    }

    pub fn snap_wheel(&mut self, d: i32) {
        if let Some(tr) = self.st.snap.as_mut().and_then(|s| s.translation.as_mut()) {
            tr.scroll(d); self.dirty(&SKind::Snap); return;
        }
        if let Some(sn) = &mut self.st.snap {
            let (v, steps) = match sn.tool {
                Tool::Select | Tool::Pick => return,
                Tool::Mosaic => (&mut sn.blur, STEPS),
                Tool::Zoom => (&mut sn.zoom, ZOOMS),
                _ => (&mut sn.size, STEPS),
            };
            let i = steps.iter().position(|s| s == v).unwrap_or(1) as i32;
            *v = steps[(i - d).clamp(0, 2) as usize];
            (self.st.set.shot_size, self.st.set.shot_blur) = (sn.size, sn.blur);
            self.st.set.shot_zoom = sn.zoom;
            self.dirty(&SKind::Snap);
        }
    }

    fn snap_qr_click(&mut self, sid: u32, action: &str, click: &crate::snapqr::Click) {
        let Some(out) = self.surfs.get(&sid).filter(|s| s.kind == SKind::Snap)
            .map(|s| s.output.clone()) else { return };
        let Some(qr) = self.st.snap.as_mut()
            .filter(|s| !s.busy && s.menu.is_none() && s.flash.is_none() && s.drag.is_none() && s.translation.is_none())
            .and_then(|s| s.qr.as_mut()) else { return };
        if !qr.is_current(&out, click) { return }
        if let Some(url) = qr.action(&out, action) {
            self.snap_close();
            std::thread::spawn(move || {
                if !crate::snapqr::open_web_with("xdg-open".as_ref(), &url) {
                    hikari_px::logln!("hikari: не удалось открыть QR-ссылку");
                }
            });
        } else {
            self.snap_dirty_out(&out);
        }
    }

    pub fn snap_btn(&mut self, a: &str) {
        if self.st.snap.as_ref().is_some_and(|s| s.translation.is_some()) {
            self.translate_btn(a); return;
        }
        if a == "annotate" && self.st.snap.is_some() {
            let out = self.ptr.and_then(|(id, _, _)| self.surfs.get(&id))
                .filter(|s| s.kind == SKind::Snap).map(|s| s.output.clone()).unwrap_or_else(|| self.focus_out());
            self.snap_close();
            self.annotate_open(&out);
            return;
        }
        if a.starts_with("x:") {
            return self.snap_plug_action(a);
        }
        let tool = tool_of(&self.st, a);
        let Some(sn) = &mut self.st.snap else { return };
        if let Some(t) = tool {
            sn.tool = t;
            sn.menu = None;
        } else if let Some(c) = a.strip_prefix("c:") {
            let colors = Snap::colors(&self.st.t);
            sn.color = c.parse::<usize>().unwrap_or(0).min(colors.len() - 1);
            sn.cur = colors[sn.color];
            sn.menu = None;
            self.st.set.shot_color = COLOR_ACTS[sn.color].into();
            if sn.tool == Tool::Select || sn.tool == Tool::Mosaic || sn.tool == Tool::Pick {
                sn.tool = Tool::Pen;
            }
        } else if let Some(c) = a
            .strip_prefix("p:")
            .and_then(|i| MORE.get(i.parse::<usize>().ok()?))
            .map(|c| C::hex(*c))
            .or_else(|| {
                a.strip_prefix("r:")
                    .and_then(|i| recent(&self.st.set).get(i.parse::<usize>().ok()?).copied())
            })
        {
            // цвет из меню: в недавние
            sn.pick_color(c, &self.st.t);
            sn.menu = None;
            self.st.set.shot_color = format!("#{:06x}", c.0 & 0xffffff);
            if sn.tool == Tool::Select || sn.tool == Tool::Mosaic || sn.tool == Tool::Pick {
                sn.tool = Tool::Pen;
            }
            remember(&mut self.st.set, c);
        } else if let Some(s) = a.strip_prefix("s:") {
            sn.size = s.parse().unwrap_or(4);
            self.st.set.shot_size = sn.size;
        } else if let Some(s) = a.strip_prefix("b:") {
            sn.blur = s.parse().unwrap_or(4);
            self.st.set.shot_blur = sn.blur;
        } else if let Some(s) = a.strip_prefix("z:") {
            sn.zoom = s.parse().unwrap_or(2);
            self.st.set.shot_zoom = sn.zoom;
        } else {
            match a {
                "more" | "extra" => {
                    let m = if a == "more" { Menu::Colors } else { Menu::Extra };
                    sn.menu = if sn.menu == Some(m) { None } else { Some(m) };
                }
                "rec-fps" if !sn.busy && sn.mode != Mode::Window && crate::features::NIRI => {
                    sn.record_fps = if sn.record_fps == 60 { 30 } else { 60 };
                    sn.record_error = None;
                }
                "rec-start" => {
                    let fps = sn.record_fps;
                    self.record_start(fps);
                }
                "undo" => {
                    if let Some(m) = sn.marks.pop() {
                        // отменённая метка — без готового размытия: при возврате пересчитается
                        m.cache.take();
                        sn.redo.push(m);
                    }
                }
                "redo" => {
                    if let Some(m) = sn.redo.pop() {
                        sn.marks.push(m);
                    }
                }
                "copy" => self.snap_finish(true, false, false),
                "save" => {
                    self.snap_done();
                }
                "saveas" => self.snap_finish(false, false, true),
                "translate" if sn.ocr && !sn.busy && sn.sel.is_some() => {
                    sn.menu = None; sn.translation = Some(Default::default()); self.run_translation();
                }
                "qr" if !crate::proc::which("zbarimg") =>
                    self.snap_hint(crate::i18n::select("для QR нужен zbarimg", "QR scanning needs zbarimg")),
                "ocr" | "qr" => self.snap_read(a == "qr"),
                "close" => self.snap_close(),
                _ => {}
            }
        }
        self.dirty(&SKind::Snap);
    }

    pub fn snap_key(&mut self, e: &KeyEvent) {
        if let Some(panel) = self.st.snap.as_ref().and_then(|s| s.translation.as_ref()) {
            match e.keysym {
                Keysym::Escape if panel.picking() => self.translate_btn("tr-dismiss"),
                Keysym::Escape => self.translate_btn("tr-back"),
                Keysym::Return | Keysym::KP_Enter if !panel.picking() => self.translate_btn("tr-run"),
                _ if self.mods.ctrl && (e.raw_code == 46 || matches!(e.keysym, Keysym::c | Keysym::C)) => self.translate_btn("tr-copy"),
                Keysym::Down => self.snap_wheel(1),
                Keysym::Up => self.snap_wheel(-1),
                _ => {}
            }
            return;
        }
        let (ctrl, shift) = (self.mods.ctrl, self.mods.shift);
        let places = crate::snapbar::tools(&self.st);
        let qr_size = if matches!(e.keysym, Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down) {
            self.st.snap.as_ref().and_then(|s| s.sel.as_ref()).map(|(out, _)| self.snap_out_size(out))
        } else { None };

        let (ptr_w, ptr_h) = self
            .st
            .snap
            .as_ref()
            .and_then(|s| s.ptr.as_ref())
            .map(|p| self.snap_out_size(&p.0))
            .unwrap_or((1, 1));
        let Some(sn) = &mut self.st.snap else { return };
        // снимок уже сделан (вспышка) или ждёт диалога: второй пробел, enter или автоповтор
        // клавиши не делают второй снимок (#13)
        if sn.flash.is_some() || sn.busy {
            return;
        }
        if sn.rec {
            match e.keysym {
                Keysym::Escape => self.snap_close(),
                // весь монитор под курсором
                Keysym::Return | Keysym::KP_Enter => {
                    let out = sn.ptr.as_ref().map(|p| p.0.clone());
                    self.snap_whole(out);
                    self.record_area();
                }
                Keysym::space => {
                    self.st.set.shot_loupe = !self.st.set.shot_loupe;
                    self.dirty(&SKind::Snap);
                }
                _ => {}
            }
            return;
        }
        let raw = e.raw_code;
        match e.keysym {
            Keysym::Escape => {
                // открытое меню закрывается первым
                if sn.menu.take().is_none() {
                    self.snap_close();
                    return;
                }
            }
            // лупа у курсора: вкл/выкл (запоминается в конфиге)
            Keysym::space => self.st.set.shot_loupe = !self.st.set.shot_loupe,
            Keysym::Return | Keysym::KP_Enter => {
                if sn.sel.is_none() {
                    // окно под курсором или весь монитор
                    let p = sn.ptr.clone();
                    let out = p
                        .as_ref()
                        .map(|p| p.0.clone())
                        .unwrap_or_else(|| sn.imgs.keys().next().cloned().unwrap_or_default());
                    let win = p
                        .as_ref()
                        .and_then(|(o, x, y)| {
                            sn.wins
                                .iter()
                                .find(|(wo, r, _)| wo == o && r.contains(*x as f64, *y as f64))
                        })
                        .map(|w| w.1);
                    let full = sn
                        .imgs
                        .get(&out)
                        .map(|i| R::new(0, 0, i.w, i.h))
                        .unwrap_or_default();
                    if sn.mode.requires_window_hit() {
                        let Some(r) = win.map(|r| r.inter(&R::new(0, 0, ptr_w, ptr_h)))
                            .filter(|r| !r.empty())
                        else {
                            self.snap_hint(window_hint());
                            self.dirty(&SKind::Snap);
                            return;
                        };
                        sn.sel = Some((out, r));
                        self.snap_done();
                        return;
                    }
                    sn.sel = Some((
                        out,
                        if sn.mode == Mode::Window {
                            win.unwrap_or(full)
                        } else {
                            full
                        },
                    ));
                }
                self.snap_done();
                return;
            }
            Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down => {
                if let Some((_, r)) = &mut sn.sel {
                    let d = if shift { 10 } else { 1 };
                    let (dx, dy) = match e.keysym {
                        Keysym::Left => (-d, 0),
                        Keysym::Right => (d, 0),
                        Keysym::Up => (0, -d),
                        _ => (0, d),
                    };
                    if ctrl {
                        r.w = (r.w + dx).max(4);
                        r.h = (r.h + dy).max(4);
                    } else {
                        r.x += dx;
                        r.y += dy;
                    }
                }
                if let Some(size) = qr_size { sn.read_selected_qr(size, self.tx.clone()); }
            }
            Keysym::Tab => {
                sn.qr = None;
                sn.mode = match sn.mode {
                    Mode::Area => Mode::Window,
                    Mode::Window => Mode::Screen,
                    Mode::Screen => Mode::Area,
                };
                let m = sn.mode;
                if m.requires_window_hit() {
                    sn.sel = None;
                    sn.drag = None;
                }
                self.snap_hint(match m {
                    Mode::Area => "область",
                    Mode::Window => "окно",
                    Mode::Screen => "экран",
                });
            }
            _ if ctrl => match raw {
                44 => {
                    // ctrl+z / ctrl+shift+z
                    if shift {
                        if let Some(m) = sn.redo.pop() {
                            sn.marks.push(m);
                        }
                    } else if let Some(m) = sn.marks.pop() {
                        // отменённая метка — без готового размытия: при возврате пересчитается
                        m.cache.take();
                        sn.redo.push(m);
                    }
                }
                21 => {
                    if let Some(m) = sn.redo.pop() {
                        sn.marks.push(m);
                    }
                }
                46 => {
                    if sn.sel.is_some() {
                        self.snap_finish(true, false, false);
                        return;
                    }
                    // без выделения — цвет под курсором
                    if let Some((o, x, y)) = sn.ptr.clone() {
                        if let Some(img) = sn.imgs.get(&o) {
                            let k = img.w as f32 / ptr_w.max(1) as f32;
                            let (cx, cy) = ((x as f32 * k) as i32, (y as f32 * k) as i32);
                            let c = img.px[(cy.clamp(0, img.h - 1) * img.w + cx.clamp(0, img.w - 1))
                                as usize]
                                & 0xffffff;
                            copy_text(&format!("#{c:06x}"));
                            self.snap_hint(&crate::tf!(
                                "цвет #{:06x} скопирован",
                                "colour #{:06x} copied",
                                c
                            ));
                        }
                    }
                }
                31 => {
                    self.snap_finish(false, false, true);
                    return;
                }
                // ctrl+a — весь монитор под курсором
                30 => {
                    let out = sn.ptr.as_ref().map(|p| &p.0).or(sn.sel.as_ref().map(|s| &s.0)).cloned();
                    self.snap_whole(out);
                    return;
                }
                19 => {
                    let fps = sn.record_fps;
                    self.record_start(fps);
                    return;
                }
                _ => {}
            },
            _ => {
                // цифры — места в тулбаре, буквы — сами инструменты; убранный из тулбара молчит
                let letter = TOOL_KEYS.iter().position(|k| *k == raw).map(|i| TOOLS[i].2);
                let tool = match raw {
                    2..=10 => places.get(raw as usize - 2),
                    _ => places.iter().find(|s| Some(s.act) == letter),
                };
                if let Some(s) = tool {
                    self.snap_btn(s.act);
                    return;
                }
                match raw {
                    26 => return self.snap_wheel(1),
                    27 => return self.snap_wheel(-1),
                    24 if sn.ocr => return self.snap_btn("ocr"),
                    34 => return self.snap_btn("translate"),
                    _ => {}
                }
                if raw == 33 && sn.sel.is_none() {
                    // f — весь монитор под курсором
                    sn.mode = Mode::Screen;
                } else if raw == 17 {
                    if sn.mode != Mode::Window && Mode::Window.requires_window_hit() {
                        sn.sel = None;
                        sn.drag = None;
                        sn.qr = None;
                    }
                    sn.mode = Mode::Window;
                }
            }
        }
        self.dirty(&SKind::Snap);
    }

    /// выделить монитор целиком; режим «окно» сменяется областью — иначе его нечем записать
    fn snap_whole(&mut self, out: Option<String>) {
        let out = out.unwrap_or_else(|| self.focus_out());
        let (w, h) = self.snap_out_size(&out);
        let tx = self.tx.clone();
        let Some(sn) = self.st.snap.as_mut().filter(|s| s.imgs.contains_key(&out)) else {
            return;
        };
        if sn.mode == Mode::Window {
            sn.mode = Mode::Area;
        }
        (sn.drag, sn.menu, sn.bar) = (None, None, None);
        sn.sel = Some((out, R::new(0, 0, w, h)));
        sn.read_selected_qr((w, h), tx);
        self.dirty(&SKind::Snap);
    }

    /// Общие пиксели результата: масштаб выделения и все видимые метки (включая мозаику).
    pub(crate) fn snap_pixels(&mut self) -> Option<image::RgbaImage> {
        let sn = self.st.snap.as_ref()?;
        let (out, r) = sn.sel.clone()?;
        let all = sn.marks.len();
        self.snap_area(&out, r, all)
    }

    /// область монитора с первыми upto метками, в пикселях снимка
    pub(crate) fn snap_area(&mut self, out: &str, r: R, upto: usize) -> Option<image::RgbaImage> {
        let sn = self.st.snap.as_ref()?;
        let img = sn.imgs.get(out)?.clone();
        // снимок — в физических пикселях, выделение — в точках экрана; масштаб бывает дробным
        // (1.25, 1.5): целая часть отношения вырезала бы не тот кусок
        let (ow, oh) = self.snap_out_size(out);
        let k = img.w as f32 / ow.max(1) as f32;
        // На дробном масштабе логические ширина и высота округлены независимо.
        let ky = if sn.mode.requires_window_hit() {
            img.h as f32 / oh.max(1) as f32
        } else {
            k
        };
        let px = |v: i32| (v as f32 * k).round() as i32;
        let py = |v: i32| (v as f32 * ky).round() as i32;
        let (x0, y0) = (px(r.x).clamp(0, img.w), py(r.y).clamp(0, img.h));
        let (x1, y1) = (
            px(r.right()).clamp(0, img.w),
            py(r.bottom()).clamp(0, img.h),
        );
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0 || h <= 0 {
            return None;
        }
        // лупа берёт готовые пиксели вокруг себя, и за краем выделения тоже (под мозаикой там
        // остаётся мозаика): рисуем монитор целиком, лишнее отрежем
        let whole = sn.marks[..upto].iter().any(|m| m.tool == Tool::Zoom);
        let (cx, cy, cw, ch) = if whole { (0, 0, img.w, img.h) } else { (x0, y0, w, h) };
        let from = if whole { (0, 0) } else { (r.x, r.y) };
        let mut buf = vec![0u32; (cw * ch) as usize];
        {
            let mut cv = Canvas::new(&mut buf, cw, ch);
            cv.blit(&img, -cx, -cy);
            for m in &sn.marks[..upto] {
                paint(
                    &mut cv,
                    &mut self.res.fonts,
                    m,
                    &img,
                    from,
                    k,
                    ky,
                    self.st.t.on_accent,
                );
            }
        }
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in y0 - cy..y0 - cy + h {
            let i = (y * cw + x0 - cx) as usize;
            for p in &buf[i..i + w as usize] {
                rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
            }
        }
        image::RgbaImage::from_raw(w as u32, h as u32, rgba)
    }

    fn snap_render(&mut self) -> Option<(Vec<u8>, Img)> {
        use image::ImageEncoder as _;
        let pixels = self.snap_pixels()?;
        let mut png = vec![];
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, pixels.width(), pixels.height(), image::ExtendedColorType::Rgba8)
            .ok()?;
        let thumb = crate::icons::fit_in(pixels, crate::notif::IMG_W, crate::notif::IMG_H);
        Some((png, thumb))
    }

    /// распознать выделенное: текст (ocr.rs: подготовка картинки и три прогона tesseract) или QR
    /// (zbarimg); результат — в буфер обмена и уведомлением. Оверлей закрывается сразу, работа — в нити.
    pub fn snap_read(&mut self, qr: bool) {
        let Some((png, _)) = self.snap_render() else {
            return;
        };
        self.snap_close();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if !qr {
                let text = image::load_from_memory(&png)
                    .ok()
                    .and_then(|i| crate::ocr::recognize(&i));
                if let Some(t) = &text {
                    copy_text(t);
                }
                let _ = tx.send(Msg::SnapText(false, text));
                return;
            }
            // снимок экрана — только в свой каталог 0700, не в общий /tmp
            let Ok(dir) = hikari_px::paths::private_tmp("hikari-read") else {
                let _ = tx.send(Msg::SnapText(qr, None));
                return;
            };
            let tmp = dir.join("shot.png");
            if std::fs::write(&tmp, &png).is_err() {
                let _ = std::fs::remove_dir_all(&dir);
                let _ = tx.send(Msg::SnapText(qr, None));
                return;
            }
            let out = std::process::Command::new("zbarimg")
                .args(["--raw", "--nodbus", "-q", "-Sdisable", "-Sqrcode.enable"])
                .arg(&tmp)
                .output();
            let _ = std::fs::remove_dir_all(&dir);
            let text = out
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|t| !t.is_empty());
            if let Some(t) = &text {
                copy_text(t);
            }
            let _ = tx.send(Msg::SnapText(qr, text));
        });
    }

    pub fn on_snap_text(&mut self, qr: bool, text: Option<String>) {
        let title = if qr {
            "QR-код"
        } else {
            "текст со снимка"
        };
        match text {
            Some(t) => {
                // В QR может быть пароль; содержимое не должно попасть в историю уведомлений.
                let short: String = if qr { String::new() } else { t.chars().take(160).collect() };
                self.toast_note(
                    &crate::tf!("{} — в буфере", "{}: copied", crate::i18n::tr(title)),
                    &short,
                );
            }
            None => self.toast_note(
                title,
                if qr {
                    "QR-код не найден"
                } else {
                    "текст не распознан"
                },
            ),
        }
    }

    /// готово по настройкам (save: буфер, папка или оба)
    fn snap_done(&mut self) {
        let (c, f) = (save_copy(&self.st.set), save_file(&self.st.set));
        self.snap_finish(c, f, false);
    }

    /// готово: copy — в буфер, save — в папку, ask — спросить место диалогом (zenity или kdialog)
    pub fn snap_finish(&mut self, copy: bool, save: bool, ask: bool) {
        // один снимок на один оверлей: кнопка панели, клавиша и мгновенный режим сходятся сюда
        if self
            .st
            .snap
            .as_ref()
            .is_some_and(|s| s.flash.is_some() || s.busy)
        {
            return;
        }
        if self.snap_plug_busy() {
            return;
        }
        let Some((png, thumb)) = self.snap_render() else {
            return;
        };
        let (dir, name) = target(&self.st.set);
        let tx = self.tx.clone();
        if let Some(sn) = &mut self.st.snap {
            sn.busy = ask;
            if !ask {
                sn.flash = Some(Instant::now());
            }
        }
        if ask {
            // диалог должен быть виден: убираем оверлей сразу
            self.snap_close();
        }
        self.dirty(&SKind::Snap);
        // вспышки нет: оверлей закрывается сразу (если курсор не в горячем углу)
        self.snap_tick();
        let notify = self.st.set.shot_notify;
        std::thread::spawn(move || {
            let mut path: Option<PathBuf> = None;
            if ask {
                let _ = std::fs::create_dir_all(&dir);
                match pick_save(&dir, &name) {
                    // диалога нет — в папку снимков, как «сохранить»
                    Picked::NoDialog => path = Some(dir.join(&name)),
                    Picked::Path(p) => path = Some(p),
                    Picked::Cancel => {
                        let _ = tx.send(Msg::SnapDone {
                            path: None,
                            copied: false,
                            err: None,
                            thumb: None,
                        });
                        return;
                    }
                }
            } else if save {
                path = Some(dir.join(&name));
            }
            let err = store(&png, path.as_deref(), copy);
            let _ = tx.send(Msg::SnapDone {
                path,
                copied: copy,
                err,
                thumb: notify.then_some(thumb),
            });
        });
    }

    pub fn on_snap_done(
        &mut self,
        path: Option<PathBuf>,
        copied: bool,
        err: Option<String>,
        thumb: Option<Img>,
    ) {
        if let Some(e) = err {
            self.toast_note("скриншот не сохранился", &e);
            return;
        }
        let Some(thumb) = thumb else { return };
        if path.is_none() && !copied {
            return;
        }
        let summary = match (&path, copied) {
            (Some(_), true) => crate::i18n::tr("скриншот сохранён и скопирован"),
            (Some(_), false) => crate::i18n::tr("скриншот сохранён"),
            _ => crate::i18n::tr("скриншот в буфере обмена"),
        };
        let body = path
            .as_deref()
            .map(hikari_px::paths::pretty)
            .unwrap_or_default();
        let id = 9_500_000 + (self.st.started.elapsed().as_millis() % 400_000) as u32;
        let actions = if path.is_some() {
            vec![
                (
                    "default".to_string(),
                    crate::i18n::tr("открыть").to_string(),
                ),
                ("open".to_string(), crate::i18n::tr("открыть").to_string()),
                ("folder".to_string(), crate::i18n::tr("в папке").to_string()),
            ]
        } else {
            vec![]
        };
        if let Some(p) = path {
            // действия есть только у карточек в истории: старые пути не храним
            let live: Vec<u32> = self.st.notifs.history.iter().map(|n| n.id).collect();
            self.st.shot_files.retain(|k, _| live.contains(k));
            self.st.shot_files.insert(id, p);
        }
        let n = crate::dbus::Incoming {
            sender: None,
            id,
            app_key: "internal:hikari-screenshot".into(),
            app: "hikari-screenshot".into(),
            icon: String::new(),
            summary: summary.into(),
            body,
            actions,
            urgency: 1,
            talk: false,
            image: Some(thumb),
            timeout: -1,
        };
        self.on_notif(n);
    }

    /// уведомление скриншота: открыть файл или его папку (true — обработано)
    pub fn shot_note_action(&mut self, id: u32, key: &str) -> bool {
        let Some(p) = self.st.shot_files.get(&id).cloned() else {
            return false;
        };
        match key {
            // у записи экрана здесь сама папка
            _ if key == "folder" || p.is_dir() => App::open_dir(p.display().to_string()),
            _ => App::open_image(p),
        }
        true
    }

    /// раз в тик: вспышка догорела — закрыть оверлей. Курсор в углу экрана — подождать, пока уйдёт
    /// (не дольше HOLD): там горячий угол niri, и оверлей, пока он под курсором, его глушит. Без
    /// оверлея первое же движение мыши в углу открыло бы обзор — так и было в мгновенном режиме,
    /// когда выделение тянут до угла экрана (#15)
    pub fn snap_tick(&mut self) {
        self.snap_plug_tick();
        let Some(sn) = &self.st.snap else { return };
        let Some(ms) = sn.flash.map(|f| f.elapsed().as_millis()) else {
            return;
        };
        let cornered = sn.ptr.as_ref().is_some_and(|(o, x, y)| {
            let (w, h) = self.snap_out_size(o);
            in_corner(*x, *y, w, h)
        });
        if !cornered || ms > HOLD {
            self.snap_close();
        }
    }
}

// ── вкладка настроек «скриншоты» ───────────────────────────────────────────
/// куда снимок (shotSave) и когда он готов (shotConfirm): значение, подпись
pub const SAVES: &[(&str, &str)] = &[
    ("both", "в папку и в буфер"),
    ("folder", "только в папку"),
    ("clipboard", "только в буфер"),
];
pub const CONFIRMS: &[(&str, &str)] = &[
    ("enter", "выделил, потом Enter"),
    ("instant", "отпустил мышь — готово"),
];

pub fn tab(ui: &mut crate::ui::Ui, st: &crate::app::State, b: R) {
    use crate::font::PX;
    use crate::i18n::select;
    use crate::settings::{opt_btn, title};
    use crate::ui::{Act, Tone};
    let s = &st.set;
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let top = crate::snapbar::editor(ui, st, b);
    let mut y = title(ui, b.x, top, b.w, select("снимок", "shot"));
    opt_btn(
        ui,
        R::new(lx, y + 8, half, 26),
        select("куда", "where to"),
        crate::widgets::name_of(SAVES, &s.shot_save),
        Act::Drop("shot_save"),
    );
    opt_btn(
        ui,
        R::new(rx, y + 8, half, 26),
        select("когда готов", "when done"),
        crate::widgets::name_of(CONFIRMS, &s.shot_confirm),
        Act::Drop("shot_confirm"),
    );
    y += 48;
    let pf = st.field_focus == Some("shot_path");
    let ph = if s.shot_path.trim().is_empty() {
        DEFAULT_PATH
    } else {
        s.shot_path.as_str()
    };
    ui.field(
        R::new(lx, y, b.w - 130, 28),
        &st.shot_path_field,
        ph,
        pf,
        false,
        Act::SField("shot_path"),
    );
    ui.button(
        R::new(b.right() - 120, y + 1, 120, 26),
        select("применить", "apply"),
        "check",
        Tone::Plain,
        false,
        true,
        Act::SCycle("shot_path_apply"),
    );
    y += 32;
    let (dir, name) = target(s);
    ui.cv.text_in(ui.f, PX, R::new(lx, y, b.w, 20), select("шаблон strftime, как screenshot-path у niri (%d %m %y %Y %H %M %S); ~ — домашняя папка", "a strftime template like niri's screenshot-path (%d %m %y %Y %H %M %S); ~ is home"), t.text_faint);
    y += 20;
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx, y, b.w, 20),
        &crate::tf!(
            "следующий снимок: {}",
            "next shot: {}",
            hikari_px::paths::pretty(&dir.join(name))
        ),
        t.text_faint,
    );
    y += 30;
    ui.toggle(
        R::new(lx, y, half, 26),
        select("лупа у курсора", "magnifier at the cursor"),
        "",
        s.shot_loupe,
        Act::SBool("shot_loupe"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        select("курсор на снимке", "pointer in the shot"),
        "",
        s.shot_pointer,
        Act::SBool("shot_pointer"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        select("уведомление", "notification"),
        "",
        s.shot_notify,
        Act::SBool("shot_notify"),
    );
    // Объясняем, какие функции недоступны без внешних программ.
    let mut miss = Vec::new();
    if !crate::proc::which("tesseract") {
        miss.push(select(
            "нет tesseract: кнопки «текст» не будет",
            "no tesseract: no text button",
        ));
    }
    if !crate::proc::which("zbarimg") {
        miss.push(select(
            "нет zbarimg: автоматическое чтение QR недоступно",
            "no zbarimg: automatic QR scanning unavailable",
        ));
    }
    if !miss.is_empty() {
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(lx, y + 52, b.w, 20),
            &miss.join(" · "),
            t.text_faint,
        );
    }
    crate::record_opts::tab(ui, st, R::new(b.x, y + if miss.is_empty() { 55 } else { 82 }, b.w, 0));
    crate::snapbar::held(ui, st);
}


#[cfg(all(test, feature = "umbriel"))]
mod umbriel_window_tests {
    use super::*;

    #[test]
    fn click_outside_window_never_selects_monitor_in_window_mode() {
        let full = R::new(0, 0, 853, 480);
        let win = R::new(35, 40, 390, 350);
        assert_eq!(Mode::Window.click_rect(None, full), None);
        assert_eq!(Mode::Window.click_rect(Some(win), full), Some(win));
        assert_eq!(Mode::Window.click_rect(Some(R::default()), full), None);
        assert_eq!(Mode::Area.click_rect(None, full), Some(full));
        assert_eq!(Mode::Area.click_rect(Some(win), full), Some(full));
        assert_eq!(Mode::Screen.click_rect(Some(win), full), Some(full));
    }
}
