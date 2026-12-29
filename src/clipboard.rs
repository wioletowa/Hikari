// Менеджер буфера обмена (бывший Vortex): история копирований в пиксельном виде шелла.
// `hikari clipboard` открывает панель: карточки текста, кода, цветов, символов, картинок и
// файлов. Положение — сверху, снизу (лента карточек во всю ширину), слева, справа (колонка во
// всю высоту) или в центре (компактный список). Клавиши как в Vortex:
//   ↑↓←→, Tab — выбор, PgUp/PgDn — на пять, Home/End — края, Enter или пробел — скопировать и
//   закрыть, Ctrl+S — закрепить, Delete — удалить (закреплённые — Shift+Delete), печать — сразу
//   в поиск (пока в нём текст, ←→, Home, End, пробел и Backspace правят запрос), первый Esc
//   чистит запрос, второй закрывает. Щелчок мимо закрывает.
// Приват режим: запись на паузе; до наведения текст — «*» вместо букв, картинки — звёздочками
// своих цветов. Хранилище — clipstore.rs,
// слежение за буфером — clipwatch.rs (своя нить и Wayland-соединение). Превью картинок и
// файлов декодируются в фоне под размер карточки и живут, только пока панель открыта.
// i18n: inline pairs

use crate::app::{App, Modal, Msg, SKind, State};
use crate::clipstore::{self, Entry, Kind, Store};
use crate::clipwatch::{self, Event, Handle, Shared};
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, Img, C, R};
use crate::i18n::select;
use crate::ui::{Act, Cur, Tone, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::shell::wlr_layer::Anchor;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use hikari_launch::editor::LineEditor;

/// ширина колонки и центрального списка (с тенью — SHADOW больше)
const PANEL_W: i32 = 380;
/// предел высоты центрального списка
const CENTER_MAX: i32 = 560;
const STRIP_CARD_W: i32 = 260;
const STRIP_H: i32 = 180;
/// от края экрана
const EDGE: i32 = 8;
const PAD: i32 = 8;
const CTRL_H: i32 = 28;
const GAP: i32 = 8;
const SHADOW: i32 = 6;
const EMPTY_H: i32 = 64;
const HEAD_H: i32 = 20;
const PREVIEW_LINES: usize = 6;
const IMG_H: i32 = 120;
const FILE_ICON: i32 = 48;
const FILE_ROWS: usize = 3;
/// сколько буфер должен быть пуст, прежде чем вернуть последнюю запись
const RESTORE_DELAY: Duration = Duration::from_millis(300);
/// второй щелчок по корзине в это время — очистить
const CLEAR_CONFIRM: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Pos {
    Top,
    Bottom,
    Left,
    Right,
    #[default]
    Center,
}

impl Pos {
    pub fn of(s: &str) -> Pos {
        match s {
            "top" => Pos::Top,
            "bottom" => Pos::Bottom,
            "left" => Pos::Left,
            "right" => Pos::Right,
            _ => Pos::Center,
        }
    }
    /// сверху и снизу — лента карточек
    fn strip(self) -> bool {
        matches!(self, Pos::Top | Pos::Bottom)
    }
    /// кнопки — со стороны от края, к которому прижата панель
    fn controls_first(self) -> bool {
        matches!(self, Pos::Top | Pos::Left | Pos::Right)
    }
}

/// места панели для настроек
pub const POSITIONS: &[(&str, &str)] = &[
    ("center", "в центре"),
    ("top", "сверху"),
    ("bottom", "снизу"),
    ("left", "слева"),
    ("right", "справа"),
];

/// что узнали о файле (в фоне: файл может лежать на зависшем сетевом диске)
#[derive(Clone, Copy, Debug)]
pub struct FileInfo {
    pub exists: bool,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Default)]
pub struct Clip {
    pub store: Option<Store>,
    watch: Option<Handle>,
    pub shared: Shared,
    /// запрос поиска
    pub field: LineEditor,
    pub pinned_only: bool,
    /// что показано: id записей по порядку
    pub shown: Vec<u64>,
    pub sel: usize,
    /// прокрутка списка (px); follow — подвинуть так, чтобы выбранная была видна
    pub scroll: Cell<i32>,
    pub follow: Cell<bool>,
    /// какие карточки видны (первая, за последней) — превью грузятся только для них
    pub vis: Cell<(usize, usize)>,
    pub clear_armed: Option<Instant>,
    /// промежутки окон компоновщика (перечитываются при каждом открытии)
    pub gaps: i32,
    /// приват режим: карточка под курсором и с какого мига она открывается (сдвинут назад, если
    /// открытие началось не с нуля); карточка, с которой курсор ушёл, — так же, но закрывается
    hov: Cell<Option<(u64, Instant)>>,
    left: Cell<Option<(u64, Instant)>>,
    pub pos: Pos,
    /// превью: картинка записи «blob@ширина», значок файла «file:путь»; только пока открыто
    pub thumbs: HashMap<String, Img>,
    pub files: HashMap<String, FileInfo>,
    pending: HashSet<String>,
    /// номер открытия: ответы фоновой нити от прошлого — мимо
    job: u64,
}

impl Clip {
    pub fn private(&self) -> bool {
        self.shared.private.load(Ordering::SeqCst)
    }
    pub(crate) fn armed(&self) -> bool {
        self.clear_armed
            .is_some_and(|t| t.elapsed() < CLEAR_CONFIRM)
    }
    fn entries<'a>(&'a self) -> Vec<&'a Entry> {
        let Some(s) = &self.store else { return vec![] };
        self.shown.iter().filter_map(|id| s.get(*id)).collect()
    }
}

// ── размеры ─────────────────────────────────────────────────────────────────

/// поверхность панели: якорь, размер, поля (сверху, справа, снизу, слева)
/// Края рамки — ровно по краям окон: отступ от экрана и бара как `gaps` компоновщика. Модальные
/// поверхности шелла рисуются ниже на RISE (место под всплытие, render.rs), тень — справа и
/// снизу: поля поверхности на это поправлены, и рамка встаёт точно на линию окон
pub fn geometry(st: &State) -> (Anchor, (i32, i32), (i32, i32, i32, i32)) {
    let g = st.clip.gaps;
    let w = PANEL_W + SHADOW;
    let strip_h = PAD + CTRL_H + GAP + STRIP_H + PAD + SHADOW + RISE;
    let (top, right, bottom, left) = (g - RISE, g - SHADOW, g - SHADOW, g);
    match Pos::of(&st.set.clip_pos) {
        Pos::Top => (
            Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            (0, strip_h),
            (top, right, 0, left),
        ),
        Pos::Bottom => (
            Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            (0, strip_h),
            (0, right, bottom, left),
        ),
        Pos::Left => (
            Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT,
            (w, 0),
            (top, 0, bottom, left),
        ),
        Pos::Right => (
            Anchor::TOP | Anchor::BOTTOM | Anchor::RIGHT,
            (w, 0),
            (top, right, bottom, 0),
        ),
        // по центру: под самый высокий список, лишнее прозрачно и пропускает щелчки
        Pos::Center => (
            Anchor::empty(),
            (w, CENTER_MAX + SHADOW + RISE),
            (0, 0, 0, 0),
        ),
    }
}

/// сдвиг содержимого модальных поверхностей вниз (render.rs, rise у SKind::Modal)
const RISE: i32 = 12;

/// промежутки между окнами и до края экрана: `gaps` из конфига niri (по умолчанию у niri 16),
/// `layout.gap` у umbriel; у sway и Hyprland — EDGE
fn wm_gaps() -> i32 {
    #[cfg(feature = "umbriel")]
    return crate::wm::backend::config_get("layout.gap")
        .and_then(|v| v.as_i64())
        .map_or(EDGE, |g| g as i32);
    #[allow(unreachable_code)]
    if !crate::features::NIRI {
        return EDGE;
    }
    let path = std::env::var_os("NIRI_CONFIG")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| hikari_px::paths::config_dir().join("niri/config.kdl"));
    let Ok(text) = std::fs::read_to_string(path) else {
        return 16;
    };
    parse_gaps(&text).unwrap_or(16)
}

/// `gaps N` в блоке layout (комментарии `//` пропускаются)
fn parse_gaps(text: &str) -> Option<i32> {
    let mut depth = 0i32;
    let mut in_layout = false;
    for line in text.lines() {
        let l = line.split("//").next().unwrap_or("").trim();
        if depth == 0 && (l == "layout" || l.starts_with("layout ") || l.starts_with("layout{")) {
            in_layout = true;
        }
        if in_layout && depth == 1 {
            if let Some(v) = l.strip_prefix("gaps") {
                if let Ok(n) = v.trim().trim_end_matches(';').parse::<f32>() {
                    return Some(n.round() as i32);
                }
            }
        }
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
        if depth <= 0 {
            depth = 0;
            in_layout = false;
        }
    }
    None
}

/// ширина содержимого карточки
fn body_w(pos: Pos) -> i32 {
    if pos.strip() {
        STRIP_CARD_W - 16
    } else {
        PANEL_W - 2 * PAD - 16
    }
}

/// текст превью: первые строки, табуляции — пробелами
fn preview(text: &str) -> String {
    text.trim_end()
        .lines()
        .take(PREVIEW_LINES + 1)
        .map(|l| l.replace('\t', "    ").replace('\r', ""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// высота содержимого карточки в колонке
fn body_h(f: &mut crate::font::Fonts, e: &Entry, w: i32) -> i32 {
    let lh = f.line(PX) + 2;
    match e.kind {
        Kind::Text => {
            f.wrap(
                PX,
                &preview(e.text.as_deref().unwrap_or_default()),
                w,
                PREVIEW_LINES,
            )
            .len()
            .max(1) as i32
                * lh
        }
        Kind::Code => {
            preview(e.text.as_deref().unwrap_or_default())
                .lines()
                .count()
                .clamp(1, PREVIEW_LINES) as i32
                * lh
                + 8
        }
        Kind::Color => 40 + 6 + lh,
        Kind::Char => 56 + lh,
        Kind::Image => IMG_H,
        Kind::Files => match clipstore::file_paths(e).len() {
            // имя, папка, размер — три строки рядом со значком
            0 | 1 => FILE_ICON.max(3 * lh),
            n => n.min(FILE_ROWS) as i32 * 20 + if n > FILE_ROWS { lh } else { 0 },
        },
    }
}

fn card_h(f: &mut crate::font::Fonts, e: &Entry, pos: Pos) -> i32 {
    if pos.strip() {
        STRIP_H
    } else {
        6 + HEAD_H + 6 + body_h(f, e, body_w(pos)) + 8
    }
}

// ── подписи ─────────────────────────────────────────────────────────────────

fn plural(n: i64, one: &str, few: &str, many: &str) -> String {
    let form = match (n % 10, n % 100) {
        (1, r) if r != 11 => one,
        (2..=4, r) if !(12..=14).contains(&r) => few,
        _ => many,
    };
    format!("{n} {form}")
}

/// «только что», «5 минут назад»…
pub fn relative_time(ms: i64) -> String {
    let secs = ((clipstore::now() - ms) / 1000).max(0);
    if crate::i18n::en() {
        let (n, unit) = match secs {
            0..=44 => return "just now".into(),
            45..=3599 => ((secs + 30) / 60, "minute"),
            3600..=86_399 => (secs / 3600, "hour"),
            86_400..=2_591_999 => (secs / 86_400, "day"),
            _ => (secs / 2_592_000, "month"),
        };
        let n = n.max(1);
        return format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    }
    let (n, unit) = match secs {
        0..=44 => return "только что".into(),
        45..=3599 => ((secs + 30) / 60, ("минуту", "минуты", "минут")),
        3600..=86_399 => (secs / 3600, ("час", "часа", "часов")),
        86_400..=2_591_999 => (secs / 86_400, ("день", "дня", "дней")),
        _ => (secs / 2_592_000, ("месяц", "месяца", "месяцев")),
    };
    format!("{} назад", plural(n.max(1), unit.0, unit.1, unit.2))
}

/// 1,2 МБ (десятичные единицы, как у glib)
pub fn human_size(b: u64) -> String {
    let en = crate::i18n::en();
    if b < 1000 {
        return if en {
            format!("{b} bytes")
        } else {
            plural(b as i64, "байт", "байта", "байт")
        };
    }
    let units: [&str; 4] = if en {
        ["kB", "MB", "GB", "TB"]
    } else {
        ["кБ", "МБ", "ГБ", "ТБ"]
    };
    let mut v = b as f64 / 1000.0;
    let mut u = 0;
    while v >= 1000.0 && u < 3 {
        v /= 1000.0;
        u += 1;
    }
    let s = format!("{v:.1}");
    format!("{} {}", if en { s } else { s.replace('.', ",") }, units[u])
}

fn kind_label(e: &Entry, info: Option<&FileInfo>) -> String {
    match e.kind {
        Kind::Text => select("Текст", "Text").into(),
        Kind::Code => match clipstore::language(e.text.as_deref().unwrap_or_default())
            .filter(|l| *l != "code")
        {
            Some(l) => format!("{} · {l}", select("Код", "Code")),
            None => select("Код", "Code").into(),
        },
        Kind::Color => select("Цвет", "Colour").into(),
        Kind::Char => select("Символ", "Character").into(),
        Kind::Image => select("Картинка", "Image").into(),
        Kind::Files if info.is_some_and(|i| i.is_dir) => select("Папка", "Folder").into(),
        Kind::Files if clipstore::file_paths(e).len() > 1 => select("Файлы", "Files").into(),
        Kind::Files => select("Файл", "File").into(),
    }
}

fn kind_icon(k: Kind) -> &'static str {
    match k {
        Kind::Text => "text",
        Kind::Code => "term",
        Kind::Color => "drop",
        Kind::Char => "pen",
        Kind::Image => "image",
        Kind::Files => "folder",
    }
}

/// значок типа файла из темы — по расширению, без чтения файла
fn type_icon(path: &str) -> &'static str {
    let ext = std::path::Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "avif" | "heic" | "tiff" => {
            "image-x-generic"
        }
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" => "audio-x-generic",
        "mp4" | "mkv" | "webm" | "avi" | "mov" => "video-x-generic",
        "pdf" => "application-pdf",
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar" | "bz2" => "package-x-generic",
        "rs" | "py" | "js" | "ts" | "c" | "h" | "cpp" | "go" | "java" | "sh" | "lua" | "toml"
        | "json" | "yaml" | "yml" => "text-x-script",
        "html" | "htm" => "text-html",
        _ => "text-x-generic",
    }
}

fn file_name(p: &str) -> String {
    std::path::Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string())
}

/// многоточие в начале: у папки важен конец пути
fn elide_start(f: &mut crate::font::Fonts, s: &str, max: i32) -> String {
    if f.width(PX, s) <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let e = f.ellipsis;
    let mut w = f.width(PX, e);
    let mut i = chars.len();
    while i > 0 {
        let a = f.advance(PX, chars[i - 1]);
        if w + a > max {
            break;
        }
        w += a;
        i -= 1;
    }
    format!("{e}{}", chars[i..].iter().collect::<String>())
}

/// многоточие в середине: имя файла видно с обоих концов
fn elide_mid(f: &mut crate::font::Fonts, s: &str, max: i32) -> String {
    if f.width(PX, s) <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let e = f.ellipsis;
    let budget = max - f.width(PX, e);
    let (mut a, mut b) = (0usize, chars.len());
    let mut w = 0;
    let mut left = true;
    while a < b {
        let c = if left { chars[a] } else { chars[b - 1] };
        let cw = f.advance(PX, c);
        if w + cw > budget {
            break;
        }
        w += cw;
        if left {
            a += 1;
        } else {
            b -= 1;
        }
        left = !left;
    }
    format!(
        "{}{e}{}",
        chars[..a].iter().collect::<String>(),
        chars[b..].iter().collect::<String>()
    )
}

// ── рисование ───────────────────────────────────────────────────────────────

/// рисует панель; возвращает прямоугольник рамки — ввод только над ним
pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) -> R {
    let t = ui.t;
    let c = &st.clip;
    let pos = c.pos;
    let (fw, fh_max) = (w - SHADOW, h - SHADOW);
    let entries = c.entries();
    let heights: Vec<i32> = entries.iter().map(|e| card_h(ui.f, e, pos)).collect();
    let n = entries.len() as i32;
    let content = if n == 0 {
        EMPTY_H
    } else if pos.strip() {
        STRIP_H
    } else {
        heights.iter().sum::<i32>() + GAP * (n - 1)
    };
    let fh = if pos == Pos::Center {
        (PAD + CTRL_H + GAP + content + PAD).min(fh_max)
    } else {
        fh_max
    };
    let fy = if pos == Pos::Center {
        (fh_max - fh) / 2
    } else {
        0
    };
    let fr = R::new(0, fy, fw, fh);
    ui.cv.pxbox(
        fr,
        &BoxStyle::new(
            t.bg.alpha(if st.set.opaque {
                1.0
            } else {
                st.set.clip_opacity.clamp(0.3, 1.0)
            }),
            t.border,
        )
        .shadow(SHADOW),
    );
    ui.zone(fr, Act::Block, Cur::Default);
    if st.set.clip_blur {
        ui.cv.blur_rect(fr, 0);
    }
    let lw = fw - 2 * PAD;
    let lh = fh - 2 * PAD - CTRL_H - GAP;
    let (cr, lr) = if pos.controls_first() {
        (
            R::new(PAD, fy + PAD, lw, CTRL_H),
            R::new(PAD, fy + PAD + CTRL_H + GAP, lw, lh),
        )
    } else {
        (
            R::new(PAD, fy + fh - PAD - CTRL_H, lw, CTRL_H),
            R::new(PAD, fy + PAD, lw, lh),
        )
    };
    draw_controls(ui, st, cr);
    if n == 0 {
        let msg = match (c.pinned_only, c.field.text().is_empty()) {
            (_, false) => select("Ничего не найдено", "Nothing found"),
            (true, true) => select("Нет закреплённых", "No pinned items"),
            (false, true) => select("История пуста", "History is empty"),
        };
        ui.cv.text_center(ui.f, PX, lr, msg, t.text_faint);
        return fr;
    }

    // где карточки и сколько прокручивать
    let strip = pos.strip();
    let offs: Vec<i32> = if strip {
        (0..n).map(|i| i * (STRIP_CARD_W + GAP)).collect()
    } else {
        heights
            .iter()
            .scan(0, |acc, h| {
                let o = *acc;
                *acc += h + GAP;
                Some(o)
            })
            .collect()
    };
    let total = if strip {
        n * (STRIP_CARD_W + GAP) - GAP
    } else {
        content
    };
    let view = if strip { lr.w } else { lr.h };
    let max = (total - view).max(0);
    let mut scroll = c.scroll.get().clamp(0, max);
    if c.follow.replace(false) {
        let i = c.sel.min(n as usize - 1);
        let (a, len) = (offs[i], if strip { STRIP_CARD_W } else { heights[i] });
        if a < scroll {
            scroll = a;
        } else if a + len > scroll + view {
            scroll = (a + len - view).min(max);
        }
    }
    c.scroll.set(scroll);

    ui.zone(lr, Act::ClipList, Cur::Default);
    // видимые карточки: по ним грузятся превью (clip_request_previews)
    let first = offs
        .iter()
        .position(|&o| o + if strip { STRIP_CARD_W } else { 0 } >= scroll)
        .unwrap_or(0);
    let last = offs
        .iter()
        .position(|&o| o > scroll + view)
        .unwrap_or(offs.len());
    c.vis.set((first, last));
    ui.cv.push_clip(lr);
    for (i, e) in entries.iter().enumerate() {
        let r = if strip {
            R::new(lr.x + offs[i] - scroll, lr.y, STRIP_CARD_W, STRIP_H)
        } else {
            R::new(lr.x, lr.y + offs[i] - scroll, lr.w, heights[i])
        };
        let vis = if strip {
            r.right() > lr.x && r.x < lr.right()
        } else {
            r.bottom() > lr.y && r.y < lr.bottom()
        };
        if vis {
            draw_card(ui, st, e, i, r);
        }
    }
    ui.cv.pop_clip();

    // полоса прокрутки
    if max > 0 {
        let th = (view * view / total).max(16);
        let at = (view - th) * scroll / max;
        if strip {
            ui.cv
                .fill(R::new(lr.x + at, lr.bottom() + 2, th, 2), t.text_faint);
        } else {
            ui.cv.fill(R::new(fw - 5, lr.y + at, 2, th), t.text_faint);
        }
    }
    fr
}

fn draw_controls(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let c = &st.clip;
    let b = CTRL_H;
    ui.button(
        R::new(r.x, r.y, b, b),
        "",
        "gear",
        Tone::Ghost,
        false,
        true,
        Act::ClipSettings,
    );
    // приват режим включён — кнопка горит: запись на паузе
    ui.button(
        R::new(r.x + b + 6, r.y, b, b),
        "",
        "eye",
        Tone::Ghost,
        c.private(),
        true,
        Act::ClipPrivate,
    );
    let armed = c.armed();
    ui.button(
        R::new(r.right() - b, r.y, b, b),
        "",
        "trash",
        if armed { Tone::Danger } else { Tone::Ghost },
        armed,
        true,
        Act::ClipClear,
    );

    // поиск: лупа, запрос, справа — «только закреплённые»
    let s = R::new(r.x + 2 * (b + 6), r.y, r.w - 3 * (b + 6) - 0, b);
    let s = R::new(s.x, s.y, r.right() - b - 6 - s.x, b);
    let q = c.field.text();
    ui.cv.pxbox(
        s,
        &BoxStyle::new(t.code_bg, if q.is_empty() { t.border } else { t.red }),
    );
    ui.cv.icon(
        "search",
        s.x + 8,
        s.y + (b - 14) / 2,
        2,
        if q.is_empty() { t.text_faint } else { t.red },
    );
    let pin = R::new(s.right() - b, s.y, b, b);
    ui.button(
        pin,
        "",
        "pin",
        Tone::Ghost,
        c.pinned_only,
        true,
        Act::ClipPinOnly,
    );
    let tx = s.x + 30;
    let inner = R::new(tx, s.y, pin.x - tx - 4, b);
    let lh = ui.f.line(PX);
    let ty = s.y + (b - lh) / 2;
    ui.cv.push_clip(inner);
    if q.is_empty() {
        if ui.blink {
            ui.cv.fill(R::new(tx, ty, 2, lh), t.ember);
        }
        let hint = if armed {
            select(
                "ещё раз — очистить (закреплённые останутся)",
                "again to clear (pinned stay)",
            )
        } else if c.private() {
            select("Поиск · запись на паузе", "Search · recording paused")
        } else {
            select("Поиск", "Search")
        };
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(tx + 6, s.y, inner.w - 6, b),
            hint,
            if armed { t.warn } else { t.text_faint },
        );
    } else {
        let bw = ui.f.width(PX, &q[..c.field.cursor()]);
        let shift = (bw - (inner.w - 6)).max(0);
        if let Some(sel) = c.field.selection() {
            let a = ui.f.width(PX, &q[..sel.start]);
            let z = ui.f.width(PX, &q[..sel.end]);
            ui.cv.fill(
                R::new(tx - shift + a - 1, ty - 1, z - a + 2, lh + 2),
                t.selection,
            );
        }
        ui.cv.text(ui.f, PX, tx - shift, ty, q, t.text);
        if ui.blink {
            ui.cv.fill(R::new(tx - shift + bw, ty, 2, lh), t.ember);
        }
    }
    ui.cv.pop_clip();
}

fn draw_card(ui: &mut Ui, st: &State, e: &Entry, i: usize, r: R) {
    let t = ui.t;
    let c = &st.clip;
    let sel = i == c.sel;
    let hov = ui.hover(r);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(
            if sel {
                t.surface_hi
            } else if hov {
                t.surface
            } else {
                t.panel.alpha(0.6)
            },
            if sel { t.red } else { t.border },
        ),
    );
    if sel {
        ui.cv.fill(R::new(r.x + 1, r.y + 6, 3, r.h - 12), t.red);
    }
    ui.zone(r, Act::ClipCard(i), Cur::Pointer);

    // шапка: тип, время, удалить, закрепить
    let paths = if e.kind == Kind::Files {
        clipstore::file_paths(e)
    } else {
        vec![]
    };
    let info = match paths.as_slice() {
        [one] => c.files.get(one),
        _ => None,
    };
    let hy = r.y + 6;
    ui.cv.icon(
        kind_icon(e.kind),
        r.x + 10,
        hy + 3,
        2,
        if sel { t.red } else { t.text_dim },
    );
    let label = kind_label(e, info);
    let lx = r.x + 30;
    let lw = ui.f.width(PX, &label);
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx, hy, lw + 2, HEAD_H),
        &label,
        if sel { t.text_hi } else { t.text_dim },
    );
    let bx = r.right() - 8 - 2 * 22;
    let time = relative_time(e.used);
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx + lw + 8, hy, (bx - 4 - lx - lw - 8).max(0), HEAD_H),
        &time,
        t.text_faint,
    );
    ui.button(
        R::new(bx, hy, 20, 20),
        "",
        "trash",
        Tone::Ghost,
        false,
        true,
        Act::ClipDel(i),
    );
    let pr = R::new(bx + 22, hy, 20, 20);
    ui.button(pr, "", "pin", Tone::Ghost, false, true, Act::ClipPin(i));
    if e.pinned {
        ui.cv.icon("pin", pr.x + 3, pr.y + 3, 2, t.red);
    }

    let by = hy + HEAD_H + 6;
    let body = R::new(r.x + 8, by, r.w - 16, r.bottom() - 8 - by);
    // приват режим: текст — звёздочками вместо букв, картинки — полем звёздочек их цветов,
    // пока на карточку не навели; открывается и закрывается пиксельным растворением
    let k = if c.private() && st.set.clip_blur_private {
        reveal(c, e.id, hov, st.animations())
    } else {
        1.0
    };
    ui.cv.push_clip(body);
    if k >= 1.0 || k <= 0.0 {
        draw_body(ui, st, e, &paths, info, body, k <= 0.0);
    } else {
        // под карточкой — фон; поверх него обе версии, и по точкам выбирается одна из них
        let br = R::new(body.x + ui.cv.ox, body.y + ui.cv.oy, body.w, body.h)
            .inter(&ui.cv.clip_rect())
            .inter(&R::new(0, 0, ui.cv.w, ui.cv.h));
        let under = grab(&ui.cv, br);
        draw_body(ui, st, e, &paths, info, body, true);
        let stars = grab(&ui.cv, br);
        put(&mut ui.cv, br, &under);
        draw_body(ui, st, e, &paths, info, body, false);
        dissolve_into(&mut ui.cv, br, &stars, k);
        ui.anim = true;
    }
    ui.cv.pop_clip();
}

/// сколько длится открытие карточки в приват режиме
const REVEAL: f32 = 0.18;

/// насколько карточка открыта (0 — звёздочки, 1 — содержимое) и учёт наведения. Переход
/// продолжается с того места, где был: курсор ушёл посреди открытия — закрывается оттуда же
fn reveal(c: &Clip, id: u64, hov: bool, anim: bool) -> f32 {
    if !anim {
        return if hov { 1.0 } else { 0.0 };
    }
    let now = Instant::now();
    let k_of = |id: u64| -> f32 {
        match (c.hov.get(), c.left.get()) {
            (Some((h, t)), _) if h == id => (t.elapsed().as_secs_f32() / REVEAL).min(1.0),
            (_, Some((l, t))) if l == id => (1.0 - t.elapsed().as_secs_f32() / REVEAL).max(0.0),
            _ => 0.0,
        }
    };
    let back = |k: f32| {
        now.checked_sub(Duration::from_secs_f32(k * REVEAL))
            .unwrap_or(now)
    };
    let cur = c.hov.get().map(|h| h.0);
    if hov && cur != Some(id) {
        if let Some(p) = cur {
            c.left.set(Some((p, back(1.0 - k_of(p)))));
        }
        let k0 = k_of(id);
        c.hov.set(Some((id, back(k0))));
    } else if !hov && cur == Some(id) {
        let k1 = k_of(id);
        c.hov.set(None);
        c.left.set(Some((id, back(1.0 - k1))));
    }
    k_of(id)
}

fn grab(cv: &crate::gfx::Canvas, r: R) -> Vec<u32> {
    let mut v = Vec::with_capacity((r.w.max(0) * r.h.max(0)) as usize);
    for y in r.y..r.bottom() {
        v.extend_from_slice(&cv.buf[(y * cv.w + r.x) as usize..(y * cv.w + r.right()) as usize]);
    }
    v
}

fn put(cv: &mut crate::gfx::Canvas, r: R, v: &[u32]) {
    for (j, y) in (r.y..r.bottom()).enumerate() {
        let w = r.w as usize;
        cv.buf[(y * cv.w + r.x) as usize..(y * cv.w + r.right()) as usize]
            .copy_from_slice(&v[j * w..(j + 1) * w]);
    }
}

/// растворение по матрице Байера клетками 2×2: доля k точек — уже содержимое, остальное — звёздочки
fn dissolve_into(cv: &mut crate::gfx::Canvas, r: R, stars: &[u32], k: f32) {
    const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let w = r.w as usize;
    for (j, y) in (r.y..r.bottom()).enumerate() {
        for (i, x) in (r.x..r.right()).enumerate() {
            let th = (BAYER[((y / 2) & 3) as usize][((x / 2) & 3) as usize] as f32 + 0.5) / 16.0;
            if th > k {
                cv.buf[(y * cv.w + x) as usize] = stars[j * w + i];
            }
        }
    }
}

/// каждый видимый знак — «*», пробелы и переводы строк на месте: видна форма текста, не он сам
fn masked(s: &str, on: bool) -> std::borrow::Cow<'_, str> {
    if on {
        s.chars()
            .map(|c| if c.is_whitespace() { c } else { '*' })
            .collect::<String>()
            .into()
    } else {
        s.into()
    }
}

fn draw_body(
    ui: &mut Ui,
    st: &State,
    e: &Entry,
    paths: &[String],
    info: Option<&FileInfo>,
    b: R,
    mask: bool,
) {
    let t = ui.t;
    let c = &st.clip;
    let text = e.text.as_deref().unwrap_or_default();
    let lh = ui.f.line(PX) + 2;
    match e.kind {
        Kind::Text => {
            ui.cv.text_wrap(
                ui.f,
                PX,
                b,
                &masked(&preview(text), mask),
                t.text,
                PREVIEW_LINES,
            );
        }
        Kind::Code => {
            let p = preview(text);
            let lines: Vec<&str> = p.lines().take(PREVIEW_LINES).collect();
            let box_h = (lines.len() as i32 * lh + 8).min(b.h);
            ui.cv.pxbox(
                R::new(b.x, b.y, b.w, box_h),
                &BoxStyle::new(t.code_bg, t.border),
            );
            let nw = ui.f.width(PX, &lines.len().to_string()) + 8;
            for (k, l) in lines.iter().enumerate() {
                let y = b.y + 4 + k as i32 * lh;
                ui.cv.text_right(
                    ui.f,
                    PX,
                    R::new(b.x, y, nw, lh - 2),
                    &(k + 1).to_string(),
                    t.text_faint,
                );
                let s = ui.f.elide(PX, &masked(l, mask), b.w - nw - 14);
                ui.cv.text(ui.f, PX, b.x + nw + 6, y, &s, t.text);
            }
        }
        Kind::Color => {
            let v = text.trim();
            let [cr, cg, cb, ca] = clipstore::parse_color(v).unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let sw = R::new(b.x, b.y, b.w, 40);
            // шахматка под полупрозрачным цветом показывает прозрачность
            if ca < 1.0 {
                for y in (0..sw.h).step_by(8) {
                    for x in (0..sw.w).step_by(8) {
                        let light = (x / 8 + y / 8) % 2 == 0;
                        ui.cv.fill(
                            R::new(sw.x + x, sw.y + y, 8.min(sw.w - x), 8.min(sw.h - y)),
                            C::hex(if light { 0xcccccc } else { 0x8c8c8c }),
                        );
                    }
                }
            }
            ui.cv.fill(sw, C::from_f(cr, cg, cb).alpha(ca));
            if mask {
                stars(ui, sw);
            }
            ui.cv.outline(sw, t.border, 1);
            ui.cv
                .text(ui.f, PX, b.x, b.y + 46, &masked(v, mask), t.text);
        }
        Kind::Char => {
            let ch = text.trim();
            let ch = if mask { "*" } else { ch };
            ui.cv
                .text_center(ui.f, font::px(48), R::new(b.x, b.y, b.w, 56), ch, t.text_hi);
            let codes = ch
                .chars()
                .map(|c| format!("U+{:04X}", c as u32))
                .collect::<Vec<_>>()
                .join(" ");
            let codes = ui.f.elide(PX, &codes, b.w);
            ui.cv.text_center(
                ui.f,
                PX,
                R::new(b.x, b.y + 56, b.w, lh),
                &codes,
                t.text_faint,
            );
        }
        Kind::Image => {
            let key = format!("{}@{}", e.blob.as_deref().unwrap_or_default(), b.w);
            match c.thumbs.get(&key) {
                Some(img) => {
                    let ir = R::new(
                        b.x + (b.w - img.w) / 2,
                        b.y + (IMG_H.min(b.h) - img.h) / 2,
                        img.w,
                        img.h,
                    );
                    ui.cv.image(img, ir.x, ir.y, 1.0);
                    if mask {
                        stars(ui, ir);
                    }
                }
                None => {
                    ui.cv.pxbox(
                        R::new(b.x, b.y, b.w, IMG_H.min(b.h)),
                        &BoxStyle::new(t.code_bg, t.border),
                    );
                    ui.cv.text_center(
                        ui.f,
                        PX,
                        R::new(b.x, b.y, b.w, IMG_H.min(b.h)),
                        &format!("{} · {}", e.mime, human_size(e.size)),
                        t.text_faint,
                    );
                }
            }
        }
        Kind::Files => match paths {
            [one] => {
                let slot = R::new(b.x, b.y, FILE_ICON, FILE_ICON);
                if let Some(img) = c.thumbs.get(&format!("file:{one}")) {
                    let ir = R::new(
                        slot.x + (FILE_ICON - img.w) / 2,
                        slot.y + (FILE_ICON - img.h) / 2,
                        img.w,
                        img.h,
                    );
                    ui.cv.image(img, ir.x, ir.y, 1.0);
                    if mask {
                        stars(ui, ir);
                    }
                } else {
                    let name = if info.is_some_and(|i| i.is_dir) {
                        "folder"
                    } else {
                        type_icon(one)
                    };
                    match ui
                        .ic
                        .get(name, FILE_ICON)
                        .or_else(|| ui.ic.get("text-x-generic", FILE_ICON))
                    {
                        Some(img) => ui.cv.image(&img, slot.x, slot.y, 1.0),
                        None => ui.cv.icon_in(
                            if info.is_some_and(|i| i.is_dir) {
                                "folder"
                            } else {
                                "text"
                            },
                            slot,
                            3,
                            t.text_dim,
                        ),
                    }
                }
                let x = b.x + FILE_ICON + 10;
                let w = b.right() - x;
                let name = elide_mid(ui.f, &masked(&file_name(one), mask), w);
                ui.cv.text(ui.f, PX, x, b.y + 2, &name, t.text);
                let dir = std::path::Path::new(one)
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let dir = elide_start(ui.f, &masked(&dir, mask), w);
                ui.cv.text(ui.f, PX, x, b.y + 2 + lh, &dir, t.text_faint);
                let size = match info {
                    Some(FileInfo { exists: false, .. }) => {
                        select("не найден", "not found").to_string()
                    }
                    Some(FileInfo {
                        is_dir: false,
                        size,
                        ..
                    }) => human_size(*size),
                    _ => String::new(),
                };
                ui.cv.text(
                    ui.f,
                    PX,
                    x,
                    b.y + 2 + 2 * lh,
                    &size,
                    if info.is_some_and(|i| !i.exists) {
                        t.warn
                    } else {
                        t.text_faint
                    },
                );
            }
            _ => {
                for (k, p) in paths.iter().take(FILE_ROWS).enumerate() {
                    let y = b.y + k as i32 * 20;
                    match ui.ic.get(type_icon(p), 16) {
                        Some(img) => ui.cv.image(&img, b.x, y + 2, 1.0),
                        None => ui.cv.icon("text", b.x + 1, y + 3, 2, t.text_dim),
                    }
                    let name = elide_mid(ui.f, &masked(&file_name(p), mask), b.w - 24);
                    ui.cv.text(ui.f, PX, b.x + 24, y + 2, &name, t.text);
                }
                if paths.len() > FILE_ROWS {
                    let more = crate::tf!("…и ещё {}", "…and {} more", paths.len() - FILE_ROWS);
                    ui.cv.text(
                        ui.f,
                        PX,
                        b.x,
                        b.y + FILE_ROWS as i32 * 20 + 2,
                        &more,
                        t.text_faint,
                    );
                }
            }
        },
    }
}

/// приват режим, картинки и образцы цвета: стираются и закрываются звёздочками. Цвет каждой — среднее блока
/// BLOCK×BLOCK под ней: видно, что картинка розовая или тёмная, но не что на ней. Где блок
/// почти цвета фона — звёздочки цвета подписей
fn stars(ui: &mut Ui, r: R) {
    const BLOCK: i32 = 32;
    let t = ui.t;
    let cv = &mut ui.cv;
    let br = R::new(r.x + cv.ox, r.y + cv.oy, r.w, r.h)
        .inter(&cv.clip_rect())
        .inter(&R::new(0, 0, cv.w, cv.h));
    if br.empty() {
        return;
    }
    let (w, cols, rows) = (cv.w, (br.w + BLOCK - 1) / BLOCK, (br.h + BLOCK - 1) / BLOCK);
    let bg = t.code_bg;
    let lb = hikari_px::theme::lightness(bg);
    let mut avg = vec![t.text_dim; (cols * rows) as usize];
    for by in 0..rows {
        for bx in 0..cols {
            let (x0, y0) = (br.x + bx * BLOCK, br.y + by * BLOCK);
            let (x1, y1) = ((x0 + BLOCK).min(br.right()), (y0 + BLOCK).min(br.bottom()));
            let (mut a, mut rr, mut g, mut b) = (0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = cv.buf[(y * w + x) as usize];
                    a += (p >> 24) as u64;
                    rr += ((p >> 16) & 0xff) as u64;
                    g += ((p >> 8) & 0xff) as u64;
                    b += (p & 0xff) as u64;
                }
            }
            if a == 0 {
                continue;
            }
            // из предумноженного — обратно в обычный цвет, непрозрачный
            let un = |v: u64| ((v * 255 / a).min(255)) as u32;
            let c = C::hex(un(rr) << 16 | un(g) << 8 | un(b));
            if (hikari_px::theme::lightness(c) - lb).abs() > 0.08 {
                avg[(by * cols + bx) as usize] = c;
            }
        }
    }
    // стереть: под звёздочками ничего не просвечивает
    let solid = bg.premul() | 0xff00_0000;
    for y in br.y..br.bottom() {
        cv.buf[(y * w + br.x) as usize..(y * w + br.right()) as usize].fill(solid);
    }
    // плотно, почти вплотную: поле читается как цвет, а не как узор
    let step_x = ui.f.width(PX, "*").max(5) + 1;
    let step_y = (ui.f.line(PX) * 3 / 5).max(8);
    ui.cv.push_clip(r);
    let (ox, oy) = (ui.cv.ox, ui.cv.oy);
    let mut y = r.y - 4;
    while y < r.bottom() {
        let mut x = r.x + 1;
        while x < r.right() {
            let (bx, by) = (
                (x + ox + step_x / 2 - br.x) / BLOCK,
                (y + oy + step_y / 2 - br.y) / BLOCK,
            );
            let c = avg
                .get((by.clamp(0, rows - 1) * cols + bx.clamp(0, cols - 1)) as usize)
                .copied()
                .unwrap_or(t.text_dim);
            ui.cv.text(ui.f, PX, x, y, "*", c);
            x += step_x;
        }
        y += step_y;
    }
    ui.cv.pop_clip();
}

// ── превью в фоне ───────────────────────────────────────────────────────────

/// картинка под ширину карточки и высоту IMG_H, обрезанная по центру (как ContentFit::Cover);
/// маленькие не растягиваются
fn cover(path: &std::path::Path, w: i32, h: i32) -> Option<Img> {
    use image::GenericImageView;
    let data = hikari_px::paths::read_capped(path, 64 << 20)?;
    let img = hikari_px::icons::decode(&data, 512 << 20)?;
    let (iw, ih) = img.dimensions();
    let k = (w as f64 / iw as f64).max(h as f64 / ih as f64).min(1.0);
    let (sw, sh) = (
        ((iw as f64 * k).round() as u32).max(1),
        ((ih as f64 * k).round() as u32).max(1),
    );
    let small = img.resize_exact(sw, sh, image::imageops::FilterType::Triangle);
    let (cw, ch) = (sw.min(w as u32), sh.min(h as u32));
    let crop = small
        .crop_imm((sw - cw) / 2, (sh - ch) / 2, cw, ch)
        .to_rgba8();
    Some(hikari_px::icons::from_rgba(&crop))
}

fn file_info(p: &str) -> FileInfo {
    let m = std::fs::metadata(p).ok();
    FileInfo {
        exists: m.is_some(),
        is_dir: m.as_ref().is_some_and(|m| m.is_dir()),
        size: m.as_ref().map_or(0, |m| m.len()),
    }
}

fn file_thumb(p: &str) -> Option<Img> {
    let path = std::path::Path::new(p);
    if !type_icon(p).starts_with("image") {
        return None;
    }
    let m = std::fs::metadata(path).ok()?;
    if m.is_dir() || m.len() > 64 << 20 {
        return None;
    }
    let mtime = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64;
    let t = hikari_px::icons::thumb(path, mtime, FILE_ICON * 2)?;
    Some(hikari_px::icons::fit_in(t, FILE_ICON, FILE_ICON))
}

// ── поведение ───────────────────────────────────────────────────────────────


/// очередь превью истории: её задание (сменилось — нить бросает очередь)
static CLIP_JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl App {
    /// при старте шелла: история с диска и слежение за буфером
    pub fn clip_start(&mut self) {
        if !crate::features::CLIPBOARD {
            return;
        }
        let dir = clipstore::dir();
        let store = match Store::open(&dir) {
            Ok(s) => s,
            Err(e) => {
                self.toast_note("не вышло", &format!("clipboard: {e}"));
                return;
            }
        };
        self.st.clip.store = Some(store);
        self.clip_spawn_watch();
    }

    fn clip_spawn_watch(&mut self) {
        let Some(blobs) = self.st.clip.store.as_ref().map(|s| s.blobs().to_path_buf()) else {
            return;
        };
        match clipwatch::spawn(self.tx.clone(), self.st.clip.shared.clone(), blobs) {
            Ok(h) => self.st.clip.watch = Some(h),
            Err(e) => hikari_px::logln!("clipboard: {e}"),
        }
    }

    pub fn clip_event(&mut self, ev: Event) {
        match ev {
            Event::Captured(p) => {
                // чтение, хэш и запись картинки уже сделаны в другой нити
                if self.st.clip.private() {
                    return;
                }
                let limit = self.st.set.clip_limit.max(1) as usize;
                let Some(s) = self.st.clip.store.as_mut() else {
                    return;
                };
                s.add(p);
                s.trim(limit);
                if let Err(e) = s.save() {
                    self.toast_note("не вышло", &e.to_string());
                }
                self.clip_refresh();
            }
            // программы часто чистят выбор и тут же ставят новый: даём им время, а нить Wayland
            // сама не вернёт запись, если за это время что-то скопировали
            Event::Cleared => {
                let _ = self.handle.insert_source(
                    calloop::timer::Timer::from_duration(RESTORE_DELAY),
                    |_, _, app: &mut App| {
                        app.clip_restore_latest();
                        calloop::timer::TimeoutAction::Drop
                    },
                );
            }
            // без нити запись не идёт: через 5 с — заново
            Event::Died => {
                self.st.clip.watch = None;
                hikari_px::logln!("clipboard: lost the clipboard connection, retrying in 5 s");
                let _ = self.handle.insert_source(
                    calloop::timer::Timer::from_duration(Duration::from_secs(5)),
                    |_, _, app: &mut App| {
                        if app.st.clip.watch.is_none() {
                            app.clip_spawn_watch();
                        }
                        calloop::timer::TimeoutAction::Drop
                    },
                );
            }
        }
    }

    /// буфер опустел (владелец закрылся): вернуть последнюю запись. Секреты — никогда:
    /// менеджеры паролей чистят буфер нарочно
    fn clip_restore_latest(&mut self) {
        let c = &self.st.clip;
        if c.private() || !c.shared.is_empty() {
            return;
        }
        let (Some(s), Some(w)) = (&c.store, &c.watch) else {
            return;
        };
        let Some(e) = s.latest().filter(|e| !e.secret) else {
            return;
        };
        if let Some(p) = s.payload(e) {
            w.restore(p);
        }
    }

    // ── окно ────────────────────────────────────────────────────────────────

    /// `hikari clipboard`: открыть; открыто — закрыть
    pub fn clip_toggle(&mut self) {
        if !crate::features::CLIPBOARD {
            return;
        }
        if self.st.modal == Some(Modal::Clipboard) {
            self.close_modal();
        } else {
            self.clip_show();
        }
    }

    pub fn clip_show(&mut self) {
        if !crate::features::CLIPBOARD || self.st.modal == Some(Modal::Clipboard) {
            return;
        }
        let c = &mut self.st.clip;
        c.pos = Pos::of(&self.st.set.clip_pos);
        c.gaps = wm_gaps();
        c.field = LineEditor::default();
        c.pinned_only = false;
        c.clear_armed = None;
        c.sel = 0;
        c.scroll.set(0);
        c.job += 1;
        self.toggle_modal(Modal::Clipboard);
        if self.st.modal == Some(Modal::Clipboard) {
            self.clip_filter();
        }
    }

    /// окно закрылось: превью и запрос — из памяти
    pub fn clip_closed(&mut self) {
        let c = &mut self.st.clip;
        c.shown = Vec::new();
        c.thumbs = HashMap::new();
        c.files = HashMap::new();
        c.pending = HashSet::new();
        c.field = LineEditor::default();
        c.clear_armed = None;
        c.job += 1;
        c.vis.set((0, 0));
        CLIP_JOB.store(c.job, std::sync::atomic::Ordering::SeqCst);
        hikari_px::trim_heap();
    }

    /// пересобрать показанное: фильтр закреплённых и запрос; выбор — на первую
    fn clip_filter(&mut self) {
        let c = &mut self.st.clip;
        c.shown = match &c.store {
            Some(s) => clipstore::filter(
                s.items().iter().filter(|e| !c.pinned_only || e.pinned),
                c.field.text(),
            ),
            None => vec![],
        };
        c.sel = 0;
        c.scroll.set(0);
        c.follow.set(true);
        self.clip_request_previews();
        self.dirty(&SKind::Modal);
    }

    /// то же, но выбор остаётся на месте (новая копия, закрепили, удалили)
    fn clip_filter_keep(&mut self, idx: usize) {
        let scroll = self.st.clip.scroll.get();
        self.clip_filter();
        let c = &mut self.st.clip;
        c.sel = idx.min(c.shown.len().saturating_sub(1));
        c.scroll.set(scroll);
        c.follow.set(true);
    }

    /// новая запись в истории: открытое окно — перечитать
    fn clip_refresh(&mut self) {
        if self.st.modal == Some(Modal::Clipboard) {
            let sel = self.st.clip.sel;
            self.clip_filter_keep(sel);
        }
    }

    /// превью, которых ещё нет: картинки и файлы — в фоновой нити, по одной
    fn clip_request_previews(&mut self) {
        if self.st.modal != Some(Modal::Clipboard) {
            return;
        }
        let c = &mut self.st.clip;
        let Some(s) = &c.store else { return };
        let bw = body_w(c.pos);
        let mut images = vec![];
        let mut files = vec![];
        // только видимые и по паре соседних; окно ещё не рисовалось — первые восемь
        let (a, b) = match c.vis.get() {
            (0, 0) => (0, 8),
            (a, b) => (a.saturating_sub(2), b + 2),
        };
        let b = b.min(c.shown.len());
        let a = a.min(b);
        for id in &c.shown[a..b] {
            let Some(e) = s.get(*id) else { continue };
            match e.kind {
                Kind::Image => {
                    let key = format!("{}@{bw}", e.blob.as_deref().unwrap_or_default());
                    if !c.thumbs.contains_key(&key) && c.pending.insert(key.clone()) {
                        if let Some(p) = s.blob_path(e) {
                            images.push((key, p));
                        }
                    }
                }
                Kind::Files => {
                    if let [one] = clipstore::file_paths(e).as_slice() {
                        if !c.files.contains_key(one) && c.pending.insert(one.clone()) {
                            files.push(one.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        if images.is_empty() && files.is_empty() {
            return;
        }
        let job = c.job;
        CLIP_JOB.store(job, std::sync::atomic::Ordering::SeqCst);
        let live = move || CLIP_JOB.load(std::sync::atomic::Ordering::SeqCst) == job;
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("clip-previews".into())
            .spawn(move || {
                // сначала файлы (быстро), потом картинки
                for p in files {
                    if !live() {
                        return;
                    }
                    let info = file_info(&p);
                    let thumb = if info.exists && !info.is_dir {
                        file_thumb(&p)
                    } else {
                        None
                    };
                    if tx.send(Msg::ClipFile(job, p, info, thumb)).is_err() {
                        return;
                    }
                }
                for (key, p) in images {
                    // окно закрыли или открыли заново — очередь не нужна
                    if !live() {
                        return;
                    }
                    let img = cover(&p, bw, IMG_H);
                    if tx.send(Msg::ClipThumb(job, key, img)).is_err() {
                        return;
                    }
                }
                hikari_px::trim_heap();
            });
    }

    pub fn clip_thumb(&mut self, job: u64, key: String, img: Option<Img>) {
        let c = &mut self.st.clip;
        if job != c.job {
            return;
        }
        c.pending.remove(&key);
        if let Some(img) = img {
            c.thumbs.insert(key, img);
            self.dirty(&SKind::Modal);
        }
    }

    pub fn clip_file(&mut self, job: u64, path: String, info: FileInfo, thumb: Option<Img>) {
        let c = &mut self.st.clip;
        if job != c.job {
            return;
        }
        c.pending.remove(&path);
        if let Some(img) = thumb {
            c.thumbs.insert(format!("file:{path}"), img);
        }
        c.files.insert(path, info);
        self.dirty(&SKind::Modal);
    }

    // ── действия ────────────────────────────────────────────────────────────

    fn clip_id(&self, i: usize) -> Option<u64> {
        self.st.clip.shown.get(i).copied()
    }

    fn clip_step(&mut self, d: isize) {
        let c = &mut self.st.clip;
        let n = c.shown.len() as isize;
        c.sel = (c.sel as isize).saturating_add(d).clamp(0, (n - 1).max(0)) as usize;
        c.follow.set(true);
        // выбор ушёл за край — дальше видно другие карточки
        let (a, b) = c.vis.get();
        let sel = c.sel;
        c.vis.set((a.min(sel), b.max(sel + 1)));
        self.clip_request_previews();
        self.dirty(&SKind::Modal);
    }

    /// скопировать: шелл становится владельцем буфера, запись — наверх, окно закрывается
    pub fn clip_copy(&mut self, i: usize) {
        let Some(id) = self.clip_id(i) else { return };
        let c = &mut self.st.clip;
        let Some(s) = c.store.as_mut() else { return };
        let Some(e) = s.get(id) else { return };
        let Some(payload) = s.payload(e) else {
            hikari_px::logln!("clipboard: item {id} is gone from disk");
            return;
        };
        match &c.watch {
            Some(w) => w.set(payload),
            // нити нет (композитор без data-control): текст — через wl-copy
            None => {
                if let Some(t) = s.full_text(e) {
                    crate::launcher::copy_later(self.tx.clone(),t,crate::launcher::CopyDone::Plain);
                }
            }
        }
        s.touch(id);
        if let Err(e) = s.save() {
            self.toast_note("не вышло", &e.to_string());
        }
        self.close_modal();
    }

    pub fn clip_pin(&mut self, i: usize) {
        let Some(id) = self.clip_id(i) else { return };
        let Some(s) = self.st.clip.store.as_mut() else {
            return;
        };
        let on = !s.get(id).is_some_and(|e| e.pinned);
        s.set_pinned(id, on);
        if let Err(e) = s.save() {
            self.toast_note("не вышло", &e.to_string());
        }
        self.clip_filter_keep(i);
    }

    /// закреплённые — только с force (Shift+Delete, корзина на карточке)
    pub fn clip_delete(&mut self, i: usize, force: bool) {
        let Some(id) = self.clip_id(i) else { return };
        let Some(s) = self.st.clip.store.as_mut() else {
            return;
        };
        if s.get(id).is_some_and(|e| e.pinned) && !force {
            return;
        }
        s.delete(id);
        if let Err(e) = s.save() {
            self.toast_note("не вышло", &e.to_string());
        }
        self.clip_filter_keep(i);
    }

    /// корзина: первый щелчок — взвести, второй за 3 с — очистить (закреплённые остаются)
    pub fn clip_clear_click(&mut self) {
        if self.st.clip.armed() {
            self.st.clip.clear_armed = None;
            self.clip_clear(false);
            return;
        }
        self.st.clip.clear_armed = Some(Instant::now());
        self.dirty(&SKind::Modal);
        self.dirty(&SKind::Settings);
        let _ = self.handle.insert_source(
            calloop::timer::Timer::from_duration(CLEAR_CONFIRM),
            |_, _, app: &mut App| {
                app.dirty(&SKind::Modal);
                app.dirty(&SKind::Settings);
                calloop::timer::TimeoutAction::Drop
            },
        );
    }

    pub fn clip_clear(&mut self, all: bool) {
        if let Some(s) = self.st.clip.store.as_mut() {
            s.clear(all);
            if let Err(e) = s.save() {
                self.toast_note("не вышло", &e.to_string());
            }
        }
        if self.st.modal == Some(Modal::Clipboard) {
            self.clip_filter();
        }
        self.dirty(&SKind::Settings);
    }

    /// приват режим: Some — включить/выключить, None — переключить
    pub fn clip_private(&mut self, on: Option<bool>) {
        let p = &self.st.clip.shared.private;
        let v = on.unwrap_or(!p.load(Ordering::SeqCst));
        p.store(v, Ordering::SeqCst);
        self.dirty(&SKind::Modal);
        self.dirty(&SKind::Settings);
    }

    pub fn clip_pin_only(&mut self) {
        self.st.clip.pinned_only = !self.st.clip.pinned_only;
        self.clip_filter();
    }

    /// шестерёнка: окно держит клавиатуру — уйти с дороги настроек
    pub fn clip_settings(&mut self) {
        self.close_modal();
        self.open_settings_tab("clipboard");
    }

    pub fn clip_scroll(&mut self, up: bool) {
        let c = &self.st.clip;
        c.scroll
            .set((c.scroll.get() + if up { -60 } else { 60 }).max(0));
        c.follow.set(false);
        // видимое сдвигается: превью наперёд — на пару карточек в сторону прокрутки
        let (a, b) = c.vis.get();
        c.vis.set(if up { (a.saturating_sub(2), b) } else { (a, b + 2) });
        self.clip_request_previews();
        self.dirty(&SKind::Modal);
    }

    pub fn clip_key(&mut self, e: &KeyEvent) {
        let (ctrl, shift) = (self.mods.ctrl, self.mods.shift);
        let searching = !self.st.clip.field.text().is_empty();
        // пока набран запрос, клавиши правки — его
        if searching
            && !ctrl
            && matches!(
                e.keysym,
                Keysym::Left
                    | Keysym::Right
                    | Keysym::Home
                    | Keysym::End
                    | Keysym::space
                    | Keysym::Delete
                    | Keysym::KP_Delete
                    | Keysym::BackSpace
            )
        {
            let q = &mut self.st.clip.field;
            match e.keysym {
                Keysym::Left => q.left(shift),
                Keysym::Right => q.right(shift),
                Keysym::Home => q.home(shift),
                Keysym::End => q.end(shift),
                Keysym::space => q.insert(" "),
                Keysym::Delete | Keysym::KP_Delete => q.delete(),
                _ => q.backspace(),
            }
            self.clip_query_changed();
            return;
        }
        let i = self.st.clip.sel;
        match e.keysym {
            Keysym::Escape => {
                if searching {
                    self.st.clip.field = LineEditor::default();
                    self.clip_filter();
                } else {
                    self.close_modal();
                }
            }
            Keysym::Down | Keysym::Right | Keysym::Tab => self.clip_step(1),
            Keysym::Up | Keysym::Left | Keysym::ISO_Left_Tab => self.clip_step(-1),
            Keysym::Page_Down => self.clip_step(5),
            Keysym::Page_Up => self.clip_step(-5),
            Keysym::Home => self.clip_step(isize::MIN),
            Keysym::End => self.clip_step(isize::MAX),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => self.clip_copy(i),
            Keysym::Delete | Keysym::KP_Delete => self.clip_delete(i, shift),
            Keysym::BackSpace if ctrl => {
                self.st.clip.field.delete_word_back();
                self.clip_query_changed();
            }
            _ if ctrl => match crate::keys::latin_letter(e) {
                Some('S') => self.clip_pin(i),
                Some('V') => {
                    if let Some(t) = hikari_px::ui::paste() {
                        self.st.clip.field.insert(&t);
                        self.clip_query_changed();
                    }
                }
                Some('A') if searching => {
                    self.st.clip.field.select_all();
                    self.dirty(&SKind::Modal);
                }
                Some('U') => {
                    self.st.clip.field.delete_to_start();
                    self.clip_query_changed();
                }
                _ => {}
            },
            _ => {
                if let Some(t) = e
                    .utf8
                    .as_deref()
                    .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
                {
                    self.st.clip.field.insert(t);
                    self.clip_query_changed();
                }
            }
        }
    }

    fn clip_query_changed(&mut self) {
        self.clip_filter();
    }

    /// команды шеллу: clipboard [toggle|show|hide|private on|off|toggle|clear [all]];
    /// проверка без клавиатуры (nest.sh): query ТЕКСТ, key down|up|enter|esc|pin|del
    pub fn clip_ipc(&mut self, args: &str) {
        let mut w = args.split_whitespace();
        match w.next() {
            None | Some("toggle") => self.clip_toggle(),
            Some("show") => self.clip_show(),
            Some("hide") => {
                if self.st.modal == Some(Modal::Clipboard) {
                    self.close_modal();
                }
            }
            Some("private") => self.clip_private(match w.next() {
                Some("on") => Some(true),
                Some("off") => Some(false),
                _ => None,
            }),
            Some("clear") => self.clip_clear(w.next() == Some("all")),
            Some("query") => {
                let q = args
                    .trim_start()
                    .strip_prefix("query")
                    .unwrap_or("")
                    .trim_start()
                    .to_string();
                self.clip_show();
                let mut f = LineEditor::default();
                f.insert(&q);
                self.st.clip.field = f;
                self.clip_filter();
            }
            Some("key") => {
                let i = self.st.clip.sel;
                match w.next() {
                    Some("down") => self.clip_step(1),
                    Some("up") => self.clip_step(-1),
                    Some("enter") => self.clip_copy(i),
                    Some("pin") => self.clip_pin(i),
                    Some("del") => self.clip_delete(i, false),
                    Some("esc") => self.close_modal(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// команда понятна шеллу (cmd.rs msg_ok)
pub fn cmd_ok(mut w: std::str::SplitWhitespace) -> bool {
    match w.next() {
        None => true,
        Some("toggle" | "show" | "hide") => w.next().is_none(),
        Some("private") => {
            w.next()
                .is_none_or(|s| matches!(s, "on" | "off" | "toggle"))
                && w.next().is_none()
        }
        Some("clear") => w.next().is_none_or(|s| s == "all") && w.next().is_none(),
        Some("query") => true,
        Some("key") => w
            .next()
            .is_some_and(|k| matches!(k, "down" | "up" | "enter" | "esc" | "pin" | "del")),
        _ => false,
    }
}

/// `hikari clipboard list`: история с диска, без шелла
pub fn print_list() -> i32 {
    let s = match Store::read(&clipstore::dir()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    for e in s.items() {
        let pin = if e.pinned { "📌" } else { "  " };
        let body = match &e.text {
            Some(t) => t
                .chars()
                .take(70)
                .map(|c| if c == '\n' { '⏎' } else { c })
                .collect(),
            None => human_size(e.size),
        };
        println!(
            "{:>5} {pin} {:<6} {:<12} {body}",
            e.id,
            e.kind.as_str(),
            e.mime
        );
    }
    0
}

/// `hikari clipboard clear [--all]` без шелла: прямо в файле
pub fn clear_offline(all: bool) -> i32 {
    let dir = clipstore::dir();
    let mut s = match Store::read(&dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    s.clear(all);
    if let Err(e) = s.save() {
        eprintln!("{e}");
        return 1;
    }
    0
}

// ── вкладка настроек ────────────────────────────────────────────────────────

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    use crate::settings::{opt_btn, title};
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, select("панель", "panel"));
    opt_btn(
        ui,
        R::new(lx, y + 8, half, 26),
        select("положение", "position"),
        crate::widgets::name_of(POSITIONS, &s.clip_pos),
        Act::Drop("clip_pos"),
    );
    ui.slider(
        R::new(rx, y, half, 40),
        select("непрозрачность фона", "background opacity"),
        (s.clip_opacity - 0.5) / 0.5,
        &format!("{:.0}%", s.clip_opacity * 100.0),
        10,
        Act::SSlider("clip_opacity", 0.5, 1.0, 10),
    );
    y += 48;
    ui.toggle(
        R::new(lx, y, b.w, 26),
        select("размытие под панелью", "blur behind the panel"),
        "",
        s.clip_blur,
        Act::SBool("clip_blur"),
    );
    y += 36;
    y = title(ui, b.x, y, b.w, select("история", "history"));
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        select("сколько хранить", "items to keep"),
        &s.clip_limit.to_string(),
        Act::Drop("clip_limit"),
    );
    let armed = st.clip.armed();
    ui.button(
        R::new(rx, y, half, 26),
        if armed {
            select("ещё раз — очистить", "again to clear")
        } else {
            select("очистить историю", "clear history")
        },
        "trash",
        if armed { Tone::Danger } else { Tone::Plain },
        armed,
        true,
        Act::SCycle("clip_clear"),
    );
    y += 36;
    y = title(ui, b.x, y, b.w, select("приватность", "privacy"));
    ui.toggle(
        R::new(lx, y, half, 40),
        select("приват режим", "private mode"),
        select("буфер не записывается", "nothing is recorded"),
        st.clip.private(),
        Act::SCycle("clip_private"),
    );
    ui.toggle(
        R::new(rx, y, half, 40),
        select("звёздочки в приват режиме", "stars in private mode"),
        "",
        s.clip_blur_private,
        Act::SBool("clip_blur_private"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_from_layout() {
        let cfg = "input {\n  gaps 99\n}\nlayout {\n    // gaps 3\n    gaps 6\n    border {\n        width 2\n    }\n}\n";
        assert_eq!(parse_gaps(cfg), Some(6));
        assert_eq!(parse_gaps("layout {\n  border { width 4; }\n}\n"), None);
        assert_eq!(parse_gaps("layout {\n    gaps 12.0\n}"), Some(12));
    }

    #[test]
    fn reveal_continues_where_it_was() {
        let c = Clip::default();
        assert_eq!(reveal(&c, 1, false, true), 0.0, "not hovered: stars");
        assert!(reveal(&c, 1, true, true) < 0.05, "starts closed");
        std::thread::sleep(Duration::from_millis(90));
        let mid = reveal(&c, 1, true, true);
        assert!((0.3..0.8).contains(&mid), "half open: {mid}");
        // курсор ушёл посреди открытия — закрывается с того же места, а не с 1
        let back = reveal(&c, 1, false, true);
        assert!((back - mid).abs() < 0.15, "{back} vs {mid}");
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(reveal(&c, 1, false, true), 0.0);
        assert_eq!(reveal(&c, 2, true, false), 1.0, "no animations: instant");
    }
}
