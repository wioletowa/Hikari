// Полка файлов: веер карт из угла экрана (cardfan.rs), свой слой у каждого монитора. В покое его
// не видно; задержал мышь в углу — веер раскрылся. Колесо и протяжка вдоль веера крутят его,
// наружу вынимается карта — это перетаскивание (dnd.rs). Щелчок по карте — форматы маленьким веером
// (fan_pop.rs), конвертация рядом с исходным (ffmpeg, magick). Хранятся ссылки, а не
// копии, и только до перезапуска шелла.
// Вторая страница — «снятое»: ролики, записанные шеллом за этот сеанс (список — в XDG_RUNTIME_DIR,
// выход из сеанса его стирает).

use crate::app::{App, Msg, SKind, State};
use crate::cardfan::{self, Corner, Face, Phase};
use crate::gfx::{Img, R};
use crate::ui::{Act, Cur};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// сколько держать мышь в углу
const HOLD: Duration = Duration::from_millis(500);
/// превью под лицо карты
const TW: u32 = cardfan::FACE_W as u32;
const TH: u32 = cardfan::FACE_H as u32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Video,
    Image,
    Audio,
    Other,
}

pub(crate) fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub(crate) fn kind(p: &Path) -> Kind {
    match ext(p).as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mts" | "m2ts" => Kind::Video,
        "png" | "jpg" | "jpeg" | "webp" | "avif" | "gif" | "bmp" | "tif" | "tiff" | "heic" => Kind::Image,
        "mp3" | "flac" | "wav" | "opus" | "ogg" | "m4a" | "aac" => Kind::Audio,
        _ => Kind::Other,
    }
}

/// не формат, а сжатие в mp4 до размера из настроек (shelf_fit)
pub const SMALL: &str = "small";

/// Все форматы по видам исходного, ходовые первыми: из них в настройках выбирают нужные
pub const FORMATS: [(&str, &str, &[(&str, &str)]); 3] = [
    ("video", "видео", &[("video.small", SMALL), ("video.mp4", "mp4"), ("video.webm", "webm"), ("video.gif", "gif"), ("video.mp3", "mp3"), ("video.mkv", "mkv"), ("video.mov", "mov"), ("video.wav", "wav")]),
    ("image", "картинки", &[("image.jpg", "jpg"), ("image.png", "png"), ("image.webp", "webp"), ("image.avif", "avif"), ("image.tiff", "tiff"), ("image.bmp", "bmp"), ("image.ico", "ico")]),
    ("audio", "звук", &[("audio.mp3", "mp3"), ("audio.wav", "wav"), ("audio.flac", "flac"), ("audio.opus", "opus"), ("audio.ogg", "ogg"), ("audio.m4a", "m4a")]),
];

/// включены с самого начала
pub const USUAL: [&str; 11] = ["video.small", "video.mp4", "video.webm", "video.gif", "video.mp3", "image.jpg", "image.png", "image.webp", "audio.mp3", "audio.wav", "audio.flac"];

/// во что предложить перевести: из включённых в настройках
pub(crate) fn formats(p: &Path, on: &[String]) -> Vec<&'static str> {
    let own = ext(p);
    let own = match own.as_str() {
        "jpeg" => "jpg",
        "tif" => "tiff",
        o => o,
    };
    let (video, image, audio) = (FORMATS[0].2, FORMATS[1].2, FORMATS[2].2);
    let pick = |l: &[(&'static str, &'static str)], only: &[&str]| -> Vec<&'static str> {
        l.iter().filter(|(k, f)| (only.is_empty() || only.contains(f)) && *f != own && on.iter().any(|x| x == k)).map(|x| x.1).collect()
    };
    match kind(p) {
        Kind::Video => pick(video, &[]),
        // живые картинки: форматы, что сохранят движение, — вперёд
        Kind::Image if own == "gif" => [pick(video, &["mp4", "webm"]), pick(image, &["webp", "jpg", "png", "ico"])].concat(),
        Kind::Image if own == "webp" => [pick(image, &[]), pick(video, &["gif"])].concat(),
        Kind::Image => pick(image, &[]),
        Kind::Audio => pick(audio, &[]),
        Kind::Other => vec![],
    }
}

/// всё, что можно сделать с файлом: форматы, за ними — действия плагинов
pub(crate) fn offers(st: &State, p: &Path) -> Vec<&'static str> {
    let mut v = formats(p, &st.set.shelf_formats);
    let kind = match kind(p) {
        Kind::Video => "video",
        Kind::Image => "image",
        Kind::Audio => "audio",
        Kind::Other => "",
    };
    let own = crate::plugins::file_actions(st, kind, &ext(p));
    // дуга вмещает восемь карт: форматы уступают плагинам
    v.truncate(8usize.saturating_sub(own.len().min(4)));
    v.extend(own.into_iter().take(4));
    v
}

/// Сделанное плагином — рядом с исходным: имя исходного, расширение нового. Запускаемым оно не бывает
pub(crate) fn adopt(src: &Path, made: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let e: String = ext(made).chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    let dir = target_dir(src);
    let out = free_name(&dir, src, if e.is_empty() { "bin" } else { &e });
    std::fs::copy(made, &out).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644));
    let _ = std::fs::remove_file(made);
    Ok(out)
}

/// что нажато во всплывашке и переключателе страниц
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FanAct {
    /// подложка: щелчок по ней ничего не делает
    Panel,
    Format(usize),
    Cancel,
    Show,
    Page(bool),
    /// корзина: первое нажатие взводит, второе убирает всё с этой страницы
    Clear,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mode {
    Fan,
    Pick,
    Work { id: u32, src: PathBuf, to: &'static str, k: f32 },
    Done { src: PathBuf, out: PathBuf },
    Err { src: PathBuf, text: String },
}

/// лист едет обратно в карту: вернулся из перетаскивания, отпущен до отрыва или только принесён
pub struct Slide {
    pub path: PathBuf,
    pub from: f32,
    pub secs: f32,
    pub at: Instant,
    /// откуда летит: середина листа там, где его отпустили; None — выезжает вдоль своей карты
    pub start: Option<(f32, f32)>,
    /// отпустили далеко от веера: лист по дороге проявляется
    pub fade: bool,
}

/// лист, который тянут прямо сейчас
pub struct Pull {
    pub path: PathBuf,
    /// насколько вытянут, 0..1
    pub k: f32,
    pub lat: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Undecided,
    Pan,
    Pull,
}

struct Grab {
    x: f64,
    y: f64,
    card: Option<usize>,
    act: Option<Act>,
    way: Way,
    off: f32,
}

/// отмена конвертации: флаг и pid того, кто сейчас работает
#[derive(Default)]
pub struct Stop(Mutex<(bool, u32)>);

impl Stop {
    pub fn kill(&self) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.0 = true;
        if s.1 != 0 {
            // SAFETY: pid своего ещё не дождавшегося ребёнка
            unsafe { libc::kill(s.1 as libc::pid_t, libc::SIGKILL) };
        }
    }
    fn stopped(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).0
    }
    /// запустить под присмотром: отменённое не запускается
    fn spawn(&self, c: &mut Command) -> std::io::Result<Option<std::process::Child>> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.0 {
            return Ok(None);
        }
        let child = c.spawn()?;
        s.1 = child.id();
        Ok(Some(child))
    }
    fn forget(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).1 = 0;
    }
}

type Outcome = Result<PathBuf, String>;

#[derive(Default)]
pub struct Shelf {
    /// раскрыта и на каком мониторе
    open: bool,
    out: String,
    pub(crate) items: Vec<PathBuf>,
    /// выбранная (всплывашка) и куда докручен веер
    pub(crate) cur: usize,
    pub(crate) off: f32,
    /// открыта страница «снятое»; items — всегда открытая страница, other — вторая
    pub(crate) clips: bool,
    pub(crate) other: Vec<PathBuf>,
    other_cur: usize,
    /// список снятого прочитан
    loaded: bool,
    pub(crate) mode: Mode,
    /// когда начался нынешний вид всплывашки и с какого формата он начался
    pub(crate) since: Option<Instant>,
    pub(crate) chosen: Option<usize>,
    /// формат, выбранный стрелками
    pub(crate) hot: Option<usize>,
    /// курсор на поверхности веера: монитор и точка
    pub(crate) ptr: Option<(String, f64, f64)>,
    /// карта под курсором в прошлом кадре
    was: Cell<Option<usize>>,
    /// превью: пусто — снять не вышло, рисуем значок
    thumbs: HashMap<PathBuf, Option<Rc<Img>>>,
    /// собранные лица карт: путь, метка, угол — и цвет темы, под который собраны
    faces: RefCell<HashMap<(PathBuf, bool, bool, bool, bool), (u32, Face)>>,
    pub(crate) motion: crate::motion::Motion,
    /// над полкой держат файл
    pub over: bool,
    /// сколько брошенного ещё читается или качается: место под него уже есть
    loading: usize,
    /// открылась сама от перетаскивания: унесли мимо — закроется
    pub(crate) auto: bool,
    inside: bool,
    leave: Option<Instant>,
    grab: Option<Grab>,
    pub(crate) pull: Option<Pull>,
    /// лист унесли из карты: пока он в пути, кармашек пуст
    pub(crate) carried: Option<PathBuf>,
    /// где он над самим веером: точка захвата от середины листа и курсор. umbriel кладёт
    /// перетаскиваемое под верхние панели — поверх карт лист рисует сама полка
    pub(crate) carry: Option<((f32, f32), (f32, f32))>,
    /// где лист видели над веером в последний раз (его середина) и когда
    last: Option<((f32, f32), Instant)>,
    pub(crate) slide: Option<Slide>,
    /// недокрученное колесо (тачпад)
    wheel: f64,
    stop: Option<Arc<Stop>>,
    /// курсор держат в углу: монитор и таймер
    held: Option<(String, calloop::RegistrationToken)>,
    /// уже открывали: снова — только когда курсор уйдёт из угла
    spent: bool,
    /// колода меняется: складывается, и по этому времени подменяется
    swap: Option<bool>,
    /// в настройках раскрыт список форматов; его высота в прошлом кадре
    pub(crate) list_open: bool,
    /// когда нажали корзину в первый раз
    arm: Option<Instant>,
    /// колода складывается, чтобы опустеть
    wipe: bool,
    /// открыт предпросмотр: клавиши — ему
    looking: bool,
    pub(crate) list_h: Cell<i32>,
    /// области ввода веера в прошлом кадре: ловец щелчков мимо их обходит
    pub(crate) holes: RefCell<Vec<R>>,
    /// отступ веера от краёв экрана у его угла: полоса бара
    inset: (i32, i32),
    /// Мониторы, где веер отодвинут баром: угол экрана там ловят сам бар и поверхность ShelfEdge.
    /// Здесь — её части, не закрытые баром
    pub(crate) edges: HashMap<String, Vec<R>>,
    /// веер раскрыт, а курсор ещё в углу экрана, на баре
    at_edge: bool,
}

impl Default for Mode {
    fn default() -> Mode {
        Mode::Fan
    }
}

#[derive(Clone, Debug)]
pub enum ShelfMsg {
    /// брошенное: файлы (картинка из браузера — уже скачанная) или почему не вышло
    Drop(Result<Vec<PathBuf>, &'static str>),
    AutoClose,
    Prog(u32, f32),
    Thumb(PathBuf, Vec<u32>),
    Done(u32, Outcome),
    /// плагин закончил, но файла не делал
    Quiet(u32),
    /// старая колода сложилась
    Swap,
}

impl Shelf {
    pub fn open_on(&self, out: &str) -> bool {
        self.open && self.out == out
    }
    pub(crate) fn room(&self) -> bool {
        self.over || self.loading > 0
    }
    pub(crate) fn folding(&self) -> bool {
        self.swap.is_some()
    }
    pub(crate) fn phase(&self) -> Phase {
        if self.room() {
            return Phase::Incoming;
        }
        match &self.mode {
            Mode::Fan => Phase::Fan,
            Mode::Done { out, .. } => match self.items.iter().position(|p| p == out) {
                Some(i) => Phase::Done(i),
                None => Phase::Fan,
            },
            _ => Phase::Big,
        }
    }
    pub(crate) fn sel_off(&self) -> f32 {
        self.cur as f32
    }
    /// корзина ждёт второго нажатия
    pub(crate) fn armed(&self) -> bool {
        self.arm.is_some_and(|t| t.elapsed().as_secs_f32() < cardfan::ARM)
    }
    /// карта, что выехала под курсором в прошлом кадре
    pub(crate) fn raised(&self) -> Option<usize> {
        self.was.get()
    }
    /// карта под курсором
    pub(crate) fn hovered(&self, c: Corner, out: &str) -> Option<usize> {
        let p = self.ptr.as_ref().filter(|p| p.0 == out)?;
        if cardfan::bin_at(c, self, (p.1, p.2)) {
            self.was.set(None);
            return None;
        }
        let i = cardfan::hit(c, self.phase(), self.items.len(), self.off, self.cur, self.was.get(), (p.1, p.2));
        self.was.set(i);
        i
    }
    /// лицо карты: превью с меткой формата
    pub(crate) fn face(&self, ui: &mut crate::ui::Ui, p: &Path, chip: bool, c: Corner) -> Face {
        let key = (p.to_path_buf(), chip, c.right, c.bottom, c.mid);
        let stamp = ui.t.surface_hi.0 ^ ui.t.bg.0.rotate_left(8);
        if let Some((s, f)) = self.faces.borrow().get(&key) {
            if *s == stamp {
                return f.clone();
            }
        }
        let thumb = self.thumbs.get(p).and_then(|t| t.clone());
        let f: Face = Rc::new(cardfan::face(ui, &ext(p), kind(p), thumb.as_deref(), chip, c));
        self.faces.borrow_mut().insert(key, (stamp, f.clone()));
        f
    }
    fn settle(&mut self) {
        self.cur = self.cur.min(self.items.len().saturating_sub(1));
        let (lo, hi) = cardfan::limits(self.items.len());
        self.off = self.off.clamp(lo, hi);
    }
    /// курсор и перетаскивание больше ни при чём: иначе открытая заново помнила бы прошлый раз
    fn let_go(&mut self) {
        (self.over, self.auto, self.grab, self.hot, self.pull) = (false, false, None, None, None);
        (self.inside, self.leave, self.arm, self.looking) = (false, None, None, false);
    }
    fn set_mode(&mut self, m: Mode) {
        (self.mode, self.since, self.hot, self.chosen) = (m, Some(Instant::now()), None, None);
    }
}

// ── превью ──────────────────────────────────────────────────────────────────

/// сырые RGBA TW×TH из внешней программы — предумноженными
fn pixels(mut c: Command) -> Vec<u32> {
    let o = crate::proc::owned(c.stdin(Stdio::null()).stderr(Stdio::null())).output();
    let v = o.map(|o| o.stdout).unwrap_or_default();
    if v.len() != (TW * TH * 4) as usize {
        return vec![];
    }
    premul(&v)
}

fn premul(v: &[u8]) -> Vec<u32> {
    v.chunks_exact(4).map(|p| crate::gfx::C((p[3] as u32) << 24 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).premul()).collect()
}

/// Превью содержимого под карту, обрезкой по центру: картинка, кадр ролика, обложка трека, страница
/// PDF. Пусто — нечем: будет значок.
fn thumb(src: &Path) -> Vec<u32> {
    let (w, h) = (TW, TH);
    let fit = format!("scale={w}:{h}:force_original_aspect_ratio=increase:flags=area,crop={w}:{h}");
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
        Kind::Audio => ffmpeg(&[], &["-map", "0:v:0", "-vf", &fit]),
        Kind::Image => photo_thumb(src).unwrap_or_else(|| magick_thumb(src)),
        Kind::Other if ext(src) == "pdf" => magick_thumb(src),
        Kind::Other => vec![],
    }
}

/// фото — общим с рабочим столом кэшем миниатюр
fn photo_thumb(src: &Path) -> Option<Vec<u32>> {
    let mtime = src.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let img = hikari_px::icons::thumb(src, mtime as i64, 512)?;
    let img = image::DynamicImage::ImageRgba8(img).resize_to_fill(TW, TH, image::imageops::FilterType::Triangle);
    Some(premul(img.to_rgba8().as_raw()))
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

fn magick_thumb(src: &Path) -> Vec<u32> {
    let size = format!("{TW}x{TH}");
    let mut c = Command::new("magick");
    c.arg(magick_path(src, "[0]")).args(["-auto-orient", "-thumbnail", &format!("{size}^"), "-gravity", "center"]);
    c.args(["-background", "none", "-extent", &size, "-depth", "8", "RGBA:-"]);
    pixels(c)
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
pub(crate) fn downloads_path() -> PathBuf {
    hikari_px::paths::xdg_dir("DOWNLOAD").unwrap_or_else(|| crate::config::home().join("Downloads"))
}

fn downloads() -> PathBuf {
    let d = downloads_path();
    let _ = std::fs::create_dir_all(&d);
    d
}

/// куда складывать картинки из браузера: путь из настроек, а пустой или непонятный — «Загрузки»
pub fn web_dir(s: &crate::config::Settings) -> PathBuf {
    let p = hikari_px::paths::expand(&s.shelf_dir);
    if p.is_absolute() { p } else { downloads() }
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

/// fit — до скольких мегабайт сжимать (to == SMALL)
fn convert(src: &Path, to: &str, q: Quality, fit: u64, stop: &Stop, prog: impl Fn(f32)) -> Result<PathBuf, String> {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = target_dir(src);
    let small = to == SMALL;
    let to = if small { "mp4" } else { to };
    // пишем в скрытый файл: недоделанный результат не примут за готовый
    let n = N.fetch_add(1, Ordering::Relaxed);
    let part = dir.join(format!(".hikari-{}-{n}.{to}", std::process::id()));
    // шелл закроют посреди работы — убрать недоделанное будет некому, кроме следующего запуска (sweep)
    let note = part_note();
    if let Err(e) = std::fs::write(&note, part.as_os_str().as_encoded_bytes()) {
        eprintln!("полка: {e}");
    }
    let done = if small { shrink(src, &part, fit, stop, prog) } else { run(src, to, &part, q, stop, prog) };
    let r = done.and_then(|()| {
        if stop.stopped() {
            return Err("отменено".into());
        }
        let named = if small { src.with_file_name(format!("{} {fit}MB.x", src.file_stem().unwrap_or_default().to_string_lossy())) } else { src.into() };
        let out = free_name(&dir, &named, to);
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

fn run(src: &Path, to: &str, part: &Path, q: Quality, stop: &Stop, prog: impl Fn(f32)) -> Result<(), String> {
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
        let child = stop
            .spawn(crate::proc::owned(c.stdin(input).stdout(Stdio::null()).stderr(Stdio::piped())))
            .map_err(|e| no_tool("imagemagick", e))?;
        let Some(child) = child else { return Err("отменено".into()) };
        let o = child.wait_with_output();
        stop.forget();
        let o = o.map_err(|e| e.to_string())?;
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
    ffmpeg(c, total, stop, prog)
}

/// запустить ffmpeg с `-progress pipe:1` и дождаться; total — длина ролика (0 — доли не будет)
fn ffmpeg(mut c: Command, total: f32, stop: &Stop, prog: impl Fn(f32)) -> Result<(), String> {
    let child = stop
        .spawn(crate::proc::owned(c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())))
        .map_err(|e| no_tool("ffmpeg", e))?;
    let Some(mut child) = child else { return Err("отменено".into()) };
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
    stop.forget();
    let err = err.and_then(|e| e.join().ok()).unwrap_or_default();
    if ok { Ok(()) } else { Err(last_line(&err)) }
}

/// Чем сжимать, чтобы ролик длиной secs влез в bytes: битрейт картинки и звука (кбит/с), предел
/// высоты и кадров. None — слишком длинный: вышла бы каша
fn plan(bytes: f32, secs: f32) -> Option<(u32, u32, u32, u32)> {
    let all = bytes * 8.0 / 1000.0 / secs.max(0.1);
    let sound = if all < 250.0 { 48.0 } else if all < 700.0 { 64.0 } else { 128.0 };
    let video = all - sound;
    if video < 60.0 {
        return None;
    }
    let (high, fps) = match video as u32 {
        0..300 => (360, 24),
        300..800 => (480, 30),
        800..2500 => (720, 30),
        2500..5000 => (1080, 30),
        _ => (1080, 60),
    };
    // короткому ролику весь предел ни к чему: файл раздулся бы без пользы
    Some((video.min(12_000.0) as u32, sound as u32, high, fps))
}

/// Сжать ролик в mp4 не больше fit мегабайт: два прохода x264 под нужный битрейт
fn shrink(src: &Path, part: &Path, fit: u64, stop: &Stop, prog: impl Fn(f32)) -> Result<(), String> {
    let limit = fit * 1_000_000;
    let size = |p: &Path| p.metadata().map(|m| m.len()).unwrap_or(0);
    if size(src) <= limit && ext(src) == "mp4" {
        return Err(crate::tf!("он и так меньше {} МБ", "it is already under {} MB", fit));
    }
    let secs = seconds(src).filter(|s| *s > 0.0).ok_or_else(|| crate::i18n::tr("не понять длину ролика").to_string())?;
    let log = part.with_extension("pass");
    // запас на обёртку; не угадали — ещё раз, строже
    let mut r = Ok(());
    for spare in [0.95, 0.82] {
        let Some((video, sound, high, fps)) = plan(limit as f32 * spare, secs) else {
            r = Err(crate::tf!("слишком длинный для {} МБ", "too long for {} MB", fit));
            break;
        };
        for pass in [1, 2] {
            let mut c = Command::new("ffmpeg");
            c.args(["-nostdin", "-v", "error", "-progress", "pipe:1", "-y", "-i"]).arg(src);
            // меньшая сторона — не больше high; меньшее не растягиваем
            c.arg("-vf").arg(format!("scale='if(gt(iw,ih),-2,min({high},trunc(iw/2)*2))':'if(gt(iw,ih),min({high},trunc(ih/2)*2),-2)'"));
            c.args(["-fpsmax", &fps.to_string(), "-c:v", "libx264", "-preset", "fast", "-pix_fmt", "yuv420p", "-b:v", &format!("{video}k")]);
            c.args(["-pass", &pass.to_string(), "-passlogfile"]).arg(&log).arg("-sn");
            if pass == 1 {
                c.args(["-an", "-f", "null", "-"]);
            } else {
                c.args(["-c:a", "aac", "-ac", "2", "-b:a", &format!("{sound}k"), "-movflags", "+faststart"]).arg(part);
            }
            r = ffmpeg(c, secs, stop, |k| prog((k + (pass - 1) as f32) / 2.0));
            if r.is_err() || stop.stopped() {
                break;
            }
        }
        if r.is_err() || stop.stopped() || size(part) <= limit {
            break;
        }
        r = Err(crate::tf!("не влез в {} МБ", "did not fit into {} MB", fit));
    }
    if let (Some(dir), Some(name)) = (log.parent(), log.file_name()) {
        let name = name.to_string_lossy().into_owned();
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(&name)) {
            let _ = std::fs::remove_file(f.path());
        }
    }
    r
}

fn last_line(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    s.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("?").chars().take(160).collect()
}

// ── действия ────────────────────────────────────────────────────────────────

/// якоря угла; без верха и низа композитор ставит посередине края
fn anchor(c: Corner) -> Anchor {
    let side = if c.right { Anchor::RIGHT } else { Anchor::LEFT };
    if c.mid { side } else { side | if c.bottom { Anchor::BOTTOM } else { Anchor::TOP } }
}

/// Всё, кроме дыр: прямоугольники, что вместе с дырами составляют w×h
pub(crate) fn around(w: i32, h: i32, holes: &[R]) -> Vec<R> {
    let mut left = vec![R::new(0, 0, w, h)];
    for hole in holes {
        let mut next = vec![];
        for r in left {
            let x = r.inter(hole);
            if x.empty() {
                next.push(r);
                continue;
            }
            for part in [
                R::new(r.x, r.y, r.w, x.y - r.y),
                R::new(r.x, x.bottom(), r.w, r.bottom() - x.bottom()),
                R::new(r.x, x.y, x.x - r.x, x.h),
                R::new(x.right(), x.y, r.right() - x.right(), x.h),
            ] {
                if !part.empty() {
                    next.push(part);
                }
            }
        }
        left = next;
    }
    left
}

/// ловец щелчков мимо: где он ловит
pub(crate) fn catch_input(st: &State, w: i32, h: i32) -> Vec<R> {
    let s = &st.shelf;
    // несут файл наружу — под ним должны быть окна, а не ловец
    if !s.open || s.carried.is_some() || s.pull.is_some() {
        return vec![];
    }
    let c = Corner::of(&st.set.shelf_corner);
    let (ix, iy) = s.inset;
    let (sw, sh) = c.size();
    let dy = if c.mid { (h - sh) / 2 } else if c.bottom { h - sh - iy } else { iy };
    let dx = if c.right { w - sw - ix } else { ix };
    let holes: Vec<R> = s.holes.borrow().iter().map(|r| R::new(r.x + dx, r.y + dy, r.w, r.h)).collect();
    around(w, h, &holes)
}

impl App {
    /// полки мониторов: по одной на каждый, пока включена; у другого угла — заново
    pub fn shelf_sync(&mut self) {
        let want = self.st.set.shelf && !self.st.locked;
        let c = Corner::of(&self.st.set.shelf_corner);
        let outs = self.output_names();
        let key = |inset: (i32, i32)| format!("{} {inset:?}", self.st.set.shelf_corner);
        let keys: HashMap<String, String> = outs.iter().map(|o| (o.clone(), key(self.shelf_inset(o)))).collect();
        for id in self.find(&SKind::Shelf) {
            let gone = self.surfs.get(&id).is_some_and(|s| !want || keys.get(&s.output) != Some(&s.anchor_side));
            if gone {
                self.destroy(id);
                self.st.shelf.motion = Default::default();
            }
        }
        // монитор, на котором была раскрыта, отключили
        if !want || (self.st.shelf.open && !outs.contains(&self.st.shelf.out)) {
            self.shelf_reset();
        }
        self.shelf_edges(want, &outs);
        if !want {
            return;
        }
        for out in outs {
            if self.find_on(&SKind::Shelf, &out).is_some() {
                continue;
            }
            // место других панелей (док) веер не обходит: он в самом углу. Только бар — своим отступом
            let (x, y) = self.shelf_inset(&out);
            let id = self.mk(SKind::Shelf, &out, Layer::Top, "hikari-shelf", anchor(c), c.size(), (y, x, y, x), -1, KeyboardInteractivity::None);
            if let Some(s) = self.surfs.get_mut(&id) {
                s.anchor_side = keys.get(&out).cloned().unwrap_or_default();
            }
        }
    }

    /// Угол экрана у бара: сам бар слушает свою часть (shelf_edge_move), а зазор между ним и краем —
    /// поверхность ShelfEdge. Веер под баром там свой угол не слушает
    fn shelf_edges(&mut self, want: bool, outs: &[String]) {
        let c = Corner::of(&self.st.set.shelf_corner);
        let mut edges = HashMap::new();
        for out in outs.iter().filter(|o| want && self.shelf_inset(o) != (0, 0)) {
            let hot = c.hot_on(self.output_size(out));
            // островок занимает лишь середину своей полосы: угол весь свободен
            let bar = self.bar_rect(out).filter(|_| !crate::island::on(&self.st.set));
            let holes: Vec<R> = bar.iter().map(|b| R::new(b.x - hot.x, b.y - hot.y, b.w, b.h)).collect();
            edges.insert(out.clone(), around(hot.w, hot.h, &holes));
        }
        let key = |r: &[R]| format!("{} {r:?}", self.st.set.shelf_corner);
        let keys: HashMap<String, String> = edges.iter().filter(|e| !e.1.is_empty()).map(|(o, r)| (o.clone(), key(r))).collect();
        for id in self.find(&SKind::ShelfEdge) {
            if self.surfs.get(&id).is_some_and(|s| keys.get(&s.output) != Some(&s.anchor_side)) {
                self.destroy(id);
            }
        }
        if self.st.shelf.edges != edges {
            self.st.shelf.edges = edges;
            self.dirty(&SKind::Shelf);
        }
        for (out, key) in keys {
            if self.find_on(&SKind::ShelfEdge, &out).is_some() {
                continue;
            }
            let id = self.mk(SKind::ShelfEdge, &out, Layer::Top, "hikari-shelf-edge", anchor(c), (c.hot().w, c.hot().h), (0, 0, 0, 0), -1, KeyboardInteractivity::None);
            if let Some(s) = self.surfs.get_mut(&id) {
                s.anchor_side = key;
            }
        }
    }

    /// сколько у угла веера занимает бар: (по ширине, по высоте)
    fn shelf_inset(&self, out: &str) -> (i32, i32) {
        let c = Corner::of(&self.st.set.shelf_corner);
        let (t, r, b, l) = self.bar_reserve(out);
        // середина края — посередине всего экрана: бар сверху или снизу ей не мешает
        (if c.right { r } else { l }, if c.mid { 0 } else if c.bottom { b } else { t })
    }

    /// клавиатура — только раскрытой, ловец щелчков мимо — пока раскрыта не от перетаскивания
    fn shelf_layers(&mut self) {
        for id in self.find(&SKind::Shelf) {
            let Some(s) = self.surfs.get_mut(&id) else { continue };
            let on = self.st.shelf.open_on(&s.output);
            // OnDemand композитор даёт только щелчком: Tab и стрелки до него молчали бы. Принесённому файлу
            // и предпросмотру клавиши не нужны — они остаются у окон
            let keys = match on {
                false => KeyboardInteractivity::None,
                true if self.st.shelf.auto || self.st.shelf.looking => KeyboardInteractivity::OnDemand,
                true => KeyboardInteractivity::Exclusive,
            };
            s.layer.set_keyboard_interactivity(keys);
            s.layer.commit();
            s.dirty = true;
        }
        let want = (self.st.shelf.open && !self.st.shelf.auto).then(|| self.st.shelf.out.clone());
        for id in self.find(&SKind::ShelfCatch) {
            if self.surfs.get(&id).is_some_and(|s| want.as_deref() != Some(s.output.as_str())) {
                self.destroy(id);
            }
        }
        if let Some(out) = want {
            self.st.shelf.inset = self.shelf_inset(&out);
            if self.find_on(&SKind::ShelfCatch, &out).is_none() {
                let all = Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT;
                self.mk(SKind::ShelfCatch, &out, Layer::Top, "hikari-shelf-catch", all, (0, 0), (0, 0, 0, 0), -1, KeyboardInteractivity::None);
            }
        }
    }

    /// перерисовать веер (и ловца: его дыры ходят за картами)
    pub(crate) fn shelf_dirty(&mut self) {
        self.dirty(&SKind::Shelf);
        self.dirty(&SKind::ShelfCatch);
    }

    /// монитор, где курсор
    fn shelf_here(&self) -> String {
        self.ptr.and_then(|p| self.surfs.get(&p.0)).map(|s| s.output.clone()).unwrap_or_else(|| self.focus_out())
    }

    pub fn shelf_open(&mut self, auto: bool) {
        let out = self.shelf_here();
        self.shelf_open_on(out, auto);
    }

    pub(crate) fn shelf_open_on(&mut self, out: String, auto: bool) {
        if self.st.shelf.open || self.st.locked || !self.st.set.shelf {
            return;
        }
        self.close_menu();
        self.shelf_load();
        self.shelf_prune();
        self.shelf_thumbs();
        self.shelf_sync();
        let s = &mut self.st.shelf;
        (s.open, s.auto, s.out) = (true, auto, out);
        if !matches!(s.mode, Mode::Work { .. }) {
            s.set_mode(Mode::Fan);
        }
        s.settle();
        self.shelf_layers();
        // открыли командой, а курсор так и не пришёл
        self.shelf_leave(5000);
    }

    pub fn shelf_close(&mut self) {
        let s = &mut self.st.shelf;
        if !s.open {
            return;
        }
        s.let_go();
        s.open = false;
        if let Some(to) = s.swap.take() {
            self.shelf_swap(to);
        }
        let s = &mut self.st.shelf;
        if !matches!(s.mode, Mode::Work { .. }) {
            s.set_mode(Mode::Fan);
        }
        self.shelf_layers();
    }

    /// закрыть сразу
    pub fn shelf_reset(&mut self) {
        self.shelf_unhold();
        self.shelf_close();
        for id in self.find(&SKind::ShelfCatch) {
            self.destroy(id);
        }
    }

    /// бросок принят: пока он читается и качается, полка не закрывается сама
    pub(crate) fn shelf_loading(&mut self) {
        self.st.shelf.loading += 1;
        self.shelf_dirty();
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

    /// превью обеих страниц — только открытой: выключенной показывать их некому
    fn shelf_thumbs(&mut self) {
        let s = &self.st.shelf;
        let l: Vec<PathBuf> = s.items.iter().chain(&s.other).cloned().collect();
        for p in &l {
            self.shelf_thumb(p);
        }
    }

    /// удалённые и переехавшие с прошлого раза — прочь; пока идёт конвертация, список не трогаем
    fn shelf_prune(&mut self) {
        let s = &mut self.st.shelf;
        if matches!(s.mode, Mode::Work { .. }) {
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
                eprintln!("полка: {e}");
            }
        }
    }

    /// шелл записал ролик: ссылка на него — в начало снятого
    pub fn shelf_clip(&mut self, p: &Path) {
        self.shelf_load();
        let show = self.st.set.shelf;
        if show {
            self.shelf_thumb(p);
        }
        let s = &mut self.st.shelf;
        let l = if s.clips { &mut s.items } else { &mut s.other };
        l.retain(|x| x != p);
        l.insert(0, p.to_path_buf());
        if s.clips {
            (s.cur, s.off) = (0, 0.0);
            s.settle();
        } else {
            s.other_cur = 0;
        }
        self.shelf_save();
        self.shelf_dirty();
        // сама поверх открытой всплывашки не лезет
        if show && self.st.set.shelf_clip_open && self.st.popup.is_none() {
            self.shelf_page(true);
            self.shelf_open(true);
            self.shelf_leave(4000);
        }
    }

    pub fn shelf_page(&mut self, clips: bool) {
        let animated = self.st.animations();
        let s = &mut self.st.shelf;
        if s.clips == clips || matches!(s.mode, Mode::Work { .. }) || s.swap.is_some() {
            return;
        }
        if !s.open || !animated {
            self.shelf_swap(clips);
            self.shelf_dirty();
            return;
        }
        // старая колода сперва складывается в угол
        self.shelf_fold(clips);
        self.shelf_dirty();
    }

    /// корзина: сами файлы не трогаем — уходят только ссылки
    fn shelf_clear(&mut self) {
        let animated = self.st.animations();
        let s = &mut self.st.shelf;
        if s.mode != Mode::Fan || s.swap.is_some() || s.items.is_empty() {
            return;
        }
        if !s.armed() {
            s.arm = Some(Instant::now());
            return self.shelf_dirty();
        }
        (s.arm, s.wipe) = (None, true);
        let page = s.clips;
        if animated {
            self.shelf_fold(page);
        } else {
            self.shelf_swap(page);
        }
        self.shelf_dirty();
    }

    /// сложить колоду в угол и тогда показать страницу to
    fn shelf_fold(&mut self, to: bool) {
        self.st.shelf.swap = Some(to);
        self.st.shelf.set_mode(Mode::Fan);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(170));
            let _ = tx.send(Msg::Shelf(ShelfMsg::Swap));
        });
    }

    /// правая кнопка: предпросмотр (Sushi), второй раз — закрыть
    fn shelf_look(&mut self, i: usize) {
        let Some(p) = self.st.shelf.items.get(i).cloned() else { return };
        if !crate::desk::sushi::available() {
            self.toast_note("нечем показать", "для предпросмотра нужен пакет sushi");
            return;
        }
        crate::desk::sushi::toggle(&p);
        self.st.shelf.looking = true;
        self.shelf_layers();
    }

    fn shelf_swap(&mut self, clips: bool) {
        if std::mem::take(&mut self.st.shelf.wipe) {
            let s = &mut self.st.shelf;
            s.items.clear();
            (s.cur, s.off) = (0, 0.0);
            s.set_mode(Mode::Fan);
            self.shelf_save();
        }
        let s = &mut self.st.shelf;
        if s.clips == clips {
            return;
        }
        s.clips = clips;
        std::mem::swap(&mut s.items, &mut s.other);
        std::mem::swap(&mut s.cur, &mut s.other_cur);
        s.off = s.cur as f32;
        s.settle();
        s.set_mode(Mode::Fan);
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

    fn shelf_thumb(&mut self, p: &Path) {
        if self.st.shelf.thumbs.contains_key(p) {
            return;
        }
        // пусто — уже снимается: второй раз не просить
        self.st.shelf.thumbs.insert(p.into(), None);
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
            "tap" => self.shelf_tap(self.st.shelf.off.round().max(0.0) as usize),
            "leaf" => self.shelf_convert(0),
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
        if let Some(to) = self.st.shelf.swap.take() {
            self.shelf_swap(to);
        }
        let (files, rest): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.is_file());
        if files.is_empty() {
            if !rest.is_empty() {
                self.toast_note("в карман не положить", "папки он не берёт, только файлы");
            }
            // открылась ради этого — сама и закроется
            self.shelf_leave(1500);
            return;
        }
        let mut new = None;
        for p in files {
            self.shelf_thumb(&p);
            let s = &mut self.st.shelf;
            // пока идёт конвертация, страница не переключается: файл всё равно — в «файлы»
            let working = matches!(s.mode, Mode::Work { .. });
            let (l, cur) = if s.clips { (&mut s.other, &mut s.other_cur) } else { (&mut s.items, &mut s.cur) };
            let at = l.iter().position(|x| *x == p).unwrap_or_else(|| {
                l.push(p.clone());
                l.len() - 1
            });
            // идёт конвертация — выбранной остаётся та, что конвертируется
            if !working {
                *cur = at;
            }
            new = Some(p);
        }
        let s = &mut self.st.shelf;
        s.auto = false;
        if !matches!(s.mode, Mode::Work { .. }) {
            s.set_mode(Mode::Fan);
        }
        if !s.clips {
            s.off = s.cur as f32;
            s.settle();
        }
        // последний принесённый лист уезжает в свою карту
        s.slide = new.map(|path| Slide { path, from: 1.5, secs: 0.42, at: Instant::now(), start: None, fade: false });
        if !s.inside {
            self.shelf_leave(4000);
        }
        self.shelf_layers();
    }

    pub fn shelf_remove(&mut self, p: &Path) {
        let s = &mut self.st.shelf;
        s.items.retain(|x| x != p);
        s.thumbs.remove(p);
        s.faces.borrow_mut().retain(|k, _| k.0 != p);
        s.settle();
        if !matches!(s.mode, Mode::Work { .. }) {
            s.set_mode(Mode::Fan);
        }
        self.shelf_save();
        self.shelf_dirty();
    }

    /// покрутить веер на d карт
    fn shelf_step(&mut self, d: i32) {
        let s = &mut self.st.shelf;
        if matches!(s.mode, Mode::Work { .. }) || d == 0 {
            return;
        }
        if s.mode != Mode::Fan {
            s.set_mode(Mode::Fan);
        }
        let (lo, hi) = cardfan::limits(s.items.len());
        s.off = (s.off.round() + d as f32).clamp(lo, hi);
        s.cur = (s.off.round().max(0.0) as usize).min(s.items.len().saturating_sub(1));
        self.shelf_dirty();
    }

    /// щелчок по карте: выбрать её — всплывашка; по выбранной — убрать всплывашку
    fn shelf_tap(&mut self, i: usize) {
        let s = &mut self.st.shelf;
        if matches!(s.mode, Mode::Work { .. }) || i >= s.items.len() || !s.open {
            return;
        }
        if s.mode != Mode::Fan && s.cur == i {
            self.shelf_back();
            return;
        }
        s.cur = i;
        s.set_mode(Mode::Pick);
        self.shelf_dirty();
    }

    /// всплывашку убрать, веер оставить
    fn shelf_back(&mut self) {
        let s = &mut self.st.shelf;
        s.off = s.cur as f32;
        s.settle();
        s.set_mode(Mode::Fan);
        self.shelf_dirty();
    }

    pub(crate) fn shelf_convert(&mut self, i: usize) {
        let s = &mut self.st.shelf;
        if s.mode != Mode::Pick {
            return;
        }
        let Some(src) = s.items.get(s.cur).cloned() else { return };
        let Some(to) = offers(&self.st, &src).get(i).copied() else { return };
        let s = &mut self.st.shelf;
        static ID: AtomicU32 = AtomicU32::new(1);
        let id = ID.fetch_add(1, Ordering::Relaxed);
        s.set_mode(Mode::Work { id, src: src.clone(), to, k: 0.0 });
        s.chosen = Some(i);
        if to.starts_with("plugin:") {
            if !self.plug_file_start(id, &src, to) {
                self.shelf_msg(ShelfMsg::Done(id, Err(crate::i18n::tr("плагин не работает").into())));
            }
            return self.shelf_dirty();
        }
        let stop = Arc::new(Stop::default());
        s.stop = Some(stop.clone());
        let q = quality(&self.st.set.shelf_quality);
        let fit = self.st.set.shelf_fit as u64;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = convert(&src, to, q, fit, &stop, |k| {
                let _ = tx.send(Msg::Shelf(ShelfMsg::Prog(id, k)));
            });
            let _ = tx.send(Msg::Shelf(ShelfMsg::Done(id, r)));
        });
        self.shelf_dirty();
    }

    /// «отмена»: программу — убить, недописанное уберёт сама нить
    fn shelf_cancel(&mut self) {
        if let Some(s) = self.st.shelf.stop.take() {
            s.kill();
        }
        if let Mode::Work { id, .. } = self.st.shelf.mode {
            self.plug_file_cancel(id);
            self.st.shelf.set_mode(Mode::Pick);
        }
        self.shelf_dirty();
    }

    fn shelf_show(&mut self) {
        let s = &self.st.shelf;
        let p = match &s.mode {
            Mode::Done { out, .. } => Some(out.clone()),
            _ => s.items.get(s.cur).cloned(),
        };
        if let Some(p) = p {
            App::open_dir(p.display().to_string());
            self.shelf_close();
        }
    }

    fn shelf_done(&mut self, id: u32, r: Outcome) {
        let s = &mut self.st.shelf;
        let Mode::Work { id: now, src, .. } = &s.mode else { return };
        // ответ отменённой
        if *now != id {
            return;
        }
        let src = src.clone();
        s.stop = None;
        let open = s.open;
        match r {
            Ok(out) => {
                let i = s.items.iter().position(|p| *p == src).map_or(s.items.len(), |i| i + 1);
                s.items.insert(i, out.clone());
                s.cur = i.saturating_sub(1);
                s.off = s.cur as f32;
                s.settle();
                s.set_mode(if open { Mode::Done { src, out: out.clone() } } else { Mode::Fan });
                self.shelf_thumb(&out);
                self.shelf_save();
            }
            Err(e) => {
                s.set_mode(if open { Mode::Err { src, text: e.clone() } } else { Mode::Fan });
                if !open {
                    self.toast_note("не сконвертировалось", &e);
                }
            }
        }
        // пока конвертировалось, не закрывалась
        if !self.st.shelf.inside {
            self.shelf_leave(4000);
        }
    }

    pub fn shelf_msg(&mut self, m: ShelfMsg) {
        match m {
            ShelfMsg::Drop(r) => {
                self.st.shelf.loading = self.st.shelf.loading.saturating_sub(1);
                match r {
                    Ok(p) => self.shelf_add(p),
                    Err(e) => {
                        self.toast_note("картинка не скачалась", e);
                        self.shelf_leave(1500);
                    }
                }
            }
            ShelfMsg::AutoClose => {
                let s = &self.st.shelf;
                let working = matches!(s.mode, Mode::Work { .. }) && s.inside;
                let idle = !s.room() && !working && s.grab.is_none() && s.carried.is_none() && !s.inside;
                if idle && s.leave.is_some_and(|t| t <= Instant::now()) {
                    self.shelf_close();
                }
            }
            ShelfMsg::Prog(id, v) => {
                if let Mode::Work { id: now, k, .. } = &mut self.st.shelf.mode {
                    if *now == id {
                        *k = v;
                    }
                }
            }
            ShelfMsg::Thumb(p, v) => {
                let s = &mut self.st.shelf;
                s.faces.borrow_mut().retain(|k, _| k.0 != p);
                let img = (!v.is_empty()).then(|| Rc::new(Img { w: TW as i32, h: TH as i32, px: v }));
                s.thumbs.insert(p, img);
            }
            ShelfMsg::Done(id, r) => self.shelf_done(id, r),
            ShelfMsg::Quiet(id) => {
                if matches!(&self.st.shelf.mode, Mode::Work { id: now, .. } if *now == id) {
                    self.shelf_back();
                }
            }
            ShelfMsg::Swap => {
                if let Some(to) = self.st.shelf.swap.take() {
                    self.st.shelf.motion = Default::default();
                    self.shelf_swap(to);
                }
            }
        }
        self.shelf_dirty();
    }

    /// файл держат над полкой / унесли
    pub fn shelf_drag_over(&mut self, on: Option<String>) {
        self.st.shelf.over = on.is_some();
        if let Some(out) = on {
            // раскрыта на другом мониторе — переезжает к файлу
            if self.st.shelf.open && self.st.shelf.out != out {
                self.shelf_close();
                self.st.shelf.over = true;
            }
            if !self.st.shelf.open {
                self.shelf_open_on(out, true);
                self.st.shelf.over = true;
            }
            self.st.shelf.leave = None;
            // принесённое ложится в «файлы» — их и показать
            self.shelf_page(false);
        } else {
            let ms = if self.st.shelf.auto { 700 } else { 1500 };
            self.shelf_leave(ms);
        }
        self.shelf_dirty();
    }

    /// свой же лист над веером: ведём его за курсором; None — ушёл
    pub(crate) fn shelf_carry(&mut self, grip: Option<(f32, f32)>, at: Option<(f64, f64)>) {
        let s = &mut self.st.shelf;
        s.carry = grip.zip(at).map(|(g, (x, y))| (g, (x as f32, y as f32)));
        match (s.carry, &mut s.last) {
            (Some((g, p)), last) => *last = Some(((p.0 - g.0, p.1 - g.1), Instant::now())),
            // ушёл с веера: место то же, а время — нынешнее
            (None, Some(last)) => last.1 = Instant::now(),
            _ => {}
        }
        self.dirty(&SKind::Shelf);
    }

    /// перетаскивание из полки кончилось: взяли — карта уходит (dnd.rs), нет — лист влетает обратно
    pub(crate) fn shelf_dropped(&mut self, taken: bool) {
        self.st.shelf.carry = None;
        let Some(path) = self.st.shelf.carried.take() else { return };
        if !taken {
            // композитор сперва шлёт «ушёл с веера» и тут же «отменено»: место при этом свежее
            let last = self.st.shelf.last.take();
            let fade = last.is_none_or(|l| l.1.elapsed() > Duration::from_millis(150));
            self.st.shelf.slide = Some(Slide { path, from: 1.0, secs: 0.36, at: Instant::now(), start: last.map(|l| l.0), fade });
        }
        if !self.st.shelf.inside {
            self.shelf_leave(1500);
        }
        self.shelf_dirty();
    }

    // ── мышь ────────────────────────────────────────────────────────────────

    /// угол, где задерживают мышь
    fn shelf_calls(&self, x: f64, y: f64) -> bool {
        let c = Corner::of(&self.st.set.shelf_corner);
        c.hot().contains(x, y)
    }

    fn shelf_hold(&mut self, out: String) {
        let s = &self.st.shelf;
        if s.spent || self.press.is_some() || s.held.as_ref().is_some_and(|h| h.0 == out) {
            return;
        }
        self.shelf_unhold();
        let timer = calloop::timer::Timer::from_duration(HOLD);
        let t = self.handle.insert_source(timer, |_, _, app: &mut App| {
            if let Some((out, _)) = app.st.shelf.held.take() {
                app.st.shelf.spent = true;
                // поверх открытого меню или всплывашки сама не лезет
                if app.st.popup.is_none() && app.st.menu.is_none() && app.st.modal.is_none() && app.st.config_test.is_none() {
                    app.shelf_close();
                    app.shelf_open_on(out, false);
                    // курсор уже в ней
                    (app.st.shelf.inside, app.st.shelf.leave) = (true, None);
                }
            }
            calloop::timer::TimeoutAction::Drop
        });
        self.st.shelf.held = t.ok().map(|t| (out, t));
    }

    fn shelf_unhold(&mut self) {
        if let Some((_, t)) = self.st.shelf.held.take() {
            self.handle.remove(t);
        }
    }

    /// Точка поверхности — в углу экрана, где веер отодвинут баром? Отвечают бар, ShelfEdge и ловец
    /// щелчков мимо (он во весь экран); у остальных None
    fn shelf_edge_at(&self, sid: u32, x: f64, y: f64) -> Option<bool> {
        let s = self.surfs.get(&sid)?;
        if !self.st.shelf.edges.contains_key(&s.output) {
            return None;
        }
        let (mx, my) = match s.kind {
            SKind::ShelfEdge => return Some(true),
            SKind::ShelfCatch => (0, 0),
            SKind::Bar => s.margin,
            _ => return None,
        };
        let c = Corner::of(&self.st.set.shelf_corner);
        Some(c.calls(self.output_size(&s.output), x + f64::from(mx), y + f64::from(my)))
    }

    /// мышь над баром, над углом рядом с ним или над ловцом: подержали в углу экрана — веер раскрылся
    pub(crate) fn shelf_edge_pointer(&mut self, sid: u32, e: &PointerEvent) {
        let (x, y) = e.position;
        let Some(on) = self.shelf_edge_at(sid, x, y) else { return };
        let Some((out, kind)) = self.surfs.get(&sid).map(|s| (s.output.clone(), s.kind.clone())) else { return };
        match e.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } if kind == SKind::ShelfCatch => {
                // из угла ушли мимо веера — как если бы ушли с него самого
                if !on {
                    self.st.shelf.spent = false;
                    if std::mem::take(&mut self.st.shelf.at_edge) {
                        self.st.shelf.inside = false;
                        self.shelf_leave(1500);
                    }
                }
            }
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } if on => {
                if !self.st.shelf.open_on(&out) {
                    self.shelf_hold(out);
                    self.st.shelf.at_edge = true;
                }
            }
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                self.shelf_unhold();
                (self.st.shelf.spent, self.st.shelf.at_edge) = (false, false);
            }
            // раскрывшись, веер кладёт поверх бара ловца: дальше за углом следит он
            PointerEventKind::Leave { .. } if kind != SKind::ShelfCatch && !self.st.shelf.open => {
                self.shelf_unhold();
                (self.st.shelf.spent, self.st.shelf.at_edge) = (false, false);
            }
            // нажали кнопку бара в углу или закрыли веер щелчком: снова — когда курсор уйдёт и вернётся
            PointerEventKind::Press { .. } if on => {
                self.shelf_unhold();
                self.st.shelf.spent = true;
            }
            _ => {}
        }
    }

    /// файл несут над углом экрана у бара: веер раскрывается навстречу. true — это угол
    pub(crate) fn shelf_edge_drag(&mut self, s: &wayland_client::protocol::wl_surface::WlSurface, x: f64, y: f64) -> bool {
        let Some(sid) = self.surf_of(s) else { return false };
        if self.shelf_edge_at(sid, x, y) != Some(true) {
            return false;
        }
        if let Some(out) = self.surfs.get(&sid).map(|s| s.output.clone()) {
            self.shelf_drag_over(Some(out));
        }
        true
    }

    pub(crate) fn shelf_pointer(&mut self, sid: u32, e: &PointerEvent) {
        let Some(out) = self.surfs.get(&sid).map(|s| s.output.clone()) else { return };
        let (x, y) = e.position;
        match e.kind {
            PointerEventKind::Enter { serial } => {
                self.enter_serial = serial;
                self.shelf_move(sid, out, x, y);
            }
            PointerEventKind::Motion { .. } => self.shelf_move(sid, out, x, y),
            PointerEventKind::Leave { .. } => {
                self.pointer_left(sid, &SKind::Shelf);
                self.shelf_unhold();
                let s = &mut self.st.shelf;
                (s.ptr, s.spent, s.grab) = (None, false, None);
                if std::mem::replace(&mut s.inside, false) && s.open_on(&out) {
                    self.shelf_leave(1500);
                }
            }
            PointerEventKind::Press { button: 0x110, serial, .. } => {
                self.press_serial = serial;
                self.shelf_unhold();
                let c = Corner::of(&self.st.set.shelf_corner);
                let page = Some(&self.st.shelf).filter(|s| s.open_on(&out)).and_then(|s| cardfan::page_at(c, s, (x, y)));
                let bin = self.st.shelf.open_on(&out) && cardfan::bin_at(c, &self.st.shelf, (x, y));
                let slab = self.st.shelf.open_on(&out) && crate::fan_pop::over(c, &self.st.shelf, (x, y));
                let own = if bin { Some(FanAct::Clear) } else { page.map(FanAct::Page) }.map(Act::Fan);
                let act = own.or_else(|| self.zone_at(sid, x, y).map(|z| z.act)).or(slab.then_some(Act::Fan(FanAct::Panel)));
                let s = &mut self.st.shelf;
                let card = match (&act, s.open_on(&out)) {
                    (None, true) => cardfan::hit(c, s.phase(), s.items.len(), s.off, s.cur, s.was.get(), (x, y)),
                    _ => None,
                };
                s.grab = Some(Grab { x, y, card, act, way: Way::Undecided, off: s.off });
            }
            PointerEventKind::Release { button: 0x110, .. } => self.shelf_release(&out, x, y),
            // правая — посмотреть, средняя — убрать одну
            PointerEventKind::Press { button: b @ (0x111 | 0x112), .. } if self.st.shelf.open_on(&out) => {
                let c = Corner::of(&self.st.set.shelf_corner);
                if let Some(i) = self.st.shelf.hovered(c, &out) {
                    if b == 0x111 {
                        self.shelf_look(i);
                    } else if self.st.shelf.mode == Mode::Fan {
                        let p = self.st.shelf.items[i].clone();
                        self.shelf_remove(&p);
                    }
                }
            }
            PointerEventKind::Axis { vertical, horizontal, .. } if self.st.shelf.open_on(&out) => {
                let d = [
                    vertical.discrete as f64,
                    vertical.value120 as f64 / 120.0,
                    vertical.absolute / 15.0,
                    horizontal.absolute / 15.0,
                ]
                .into_iter()
                .find(|d| d.abs() >= 0.01);
                if let Some(d) = d {
                    // тачпад шлёт мелкие доли: копим до целой карты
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
        self.shelf_dirty();
    }

    fn shelf_move(&mut self, sid: u32, out: String, x: f64, y: f64) {
        self.ptr = Some((sid, x, y));
        let open = self.st.shelf.open_on(&out);
        let s = &mut self.st.shelf;
        s.ptr = Some((out.clone(), x, y));
        if open {
            (s.inside, s.leave, s.at_edge, s.spent) = (true, None, false, false);
        }
        if self.st.shelf.grab.is_some() {
            self.shelf_drag(sid, x, y);
            return;
        }
        if !open {
            if self.shelf_calls(x, y) {
                self.shelf_hold(out.clone());
            } else {
                self.shelf_unhold();
                self.st.shelf.spent = false;
            }
        }
        let c = Corner::of(&self.st.set.shelf_corner);
        let s = &self.st.shelf;
        let over = self.zone_at(sid, x, y).is_some_and(|z| z.act != Act::Fan(FanAct::Panel))
            || open && (s.hovered(c, &out).is_some() || cardfan::page_at(c, s, (x, y)).is_some() || cardfan::bin_at(c, s, (x, y)))
            || !open && self.shelf_calls(x, y);
        self.set_cursor(if over { Cur::Pointer } else { Cur::Default });
    }

    /// мышь с зажатой кнопкой: вдоль веера крутит его, наружу — вытягивает лист
    fn shelf_drag(&mut self, sid: u32, x: f64, y: f64) {
        let c = Corner::of(&self.st.set.shelf_corner);
        let s = &mut self.st.shelf;
        let Some(g) = &mut s.grab else { return };
        let (dx, dy) = ((x - g.x) as f32, (y - g.y) as f32);
        // направление от угла через точку нажатия
        let (cx, cy) = c.at();
        let (ox, oy) = (g.x as f32 - cx, g.y as f32 - cy);
        let len = ox.hypot(oy).max(1.0);
        let (ox, oy) = (ox / len, oy / len);
        if g.way == Way::Undecided {
            if dx.hypot(dy) < 8.0 {
                return;
            }
            let out = dx * ox + dy * oy;
            let along = dx * -oy + dy * ox;
            g.way = if g.card.is_some() && out > along.abs() && matches!(s.mode, Mode::Fan | Mode::Pick | Mode::Done { .. }) { Way::Pull } else { Way::Pan };
        }
        match g.way {
            Way::Pan => {
                if g.act.is_some() || !matches!(s.mode, Mode::Fan) {
                    return;
                }
                // угол, на который повернулась мышь вокруг угла экрана, — столько и веер
                let d = c.th(x as f32, y as f32) - c.th(g.x as f32, g.y as f32);
                let (lo, hi) = cardfan::limits(s.items.len());
                s.off = (g.off - d / cardfan::STEP).clamp(lo, hi);
                s.cur = (s.off.round().max(0.0) as usize).min(s.items.len().saturating_sub(1));
            }
            Way::Pull => {
                let i = g.card.unwrap_or(0);
                let Some(path) = s.items.get(i).cloned() else { return };
                // место карты в нынешнем кадре
                let p = cardfan::place(c, s.phase(), i, s.off, s.cur, Some(i));
                let card = cardfan::tilt(c, p.th, p.r, p.scale);
                let axis = cardfan::axis(&card, c);
                let ahead = dx * axis.0 + dy * axis.1;
                let lat = (dx * -axis.1 + dy * axis.0) * 0.35;
                let k = (ahead / cardfan::PULL).clamp(0.0, 1.0);
                s.pull = Some(Pull { path: path.clone(), k, lat: lat.clamp(-20.0, 20.0) });
                if ahead >= cardfan::PULL {
                    // где на вышедшей карте курсор
                    let leaf = cardfan::leaving(&card, c, 1.0, lat.clamp(-20.0, 20.0));
                    let grip = ((x as f32 - leaf.cx).clamp(-44.0, 44.0), (y as f32 - leaf.cy).clamp(-56.0, 56.0));
                    s.grab = None;
                    s.pull = None;
                    s.carried = Some(path.clone());
                    s.carry = Some((grip, (x as f32, y as f32)));
                    s.last = Some(((x as f32 - grip.0, y as f32 - grip.1), Instant::now()));
                    // всплывашка была о выбранной — веер остаётся на той, из которой достали
                    if s.mode != Mode::Fan {
                        (s.cur, s.off) = (i, i as f32);
                        s.set_mode(Mode::Fan);
                        s.settle();
                    }
                    self.shelf_dnd_start(path, sid, grip);
                }
            }
            Way::Undecided => {}
        }
    }

    fn shelf_release(&mut self, out: &str, x: f64, y: f64) {
        let Some(g) = self.st.shelf.grab.take() else { return };
        match g.way {
            Way::Pan => {
                let s = &mut self.st.shelf;
                s.off = s.off.round();
                s.settle();
            }
            Way::Pull => {
                // не дотянули: лист пружинит обратно, это не щелчок
                if let Some(p) = self.st.shelf.pull.take() {
                    self.st.shelf.slide = Some(Slide { path: p.path, from: p.k, secs: 0.2, at: Instant::now(), start: None, fade: false });
                }
            }
            Way::Undecided => {
                if let Some(Act::Fan(a)) = g.act {
                    self.shelf_click(a);
                } else if !self.st.shelf.open_on(out) {
                    if self.shelf_calls(x, y) {
                        self.shelf_close();
                        self.shelf_open_on(out.into(), false);
                        (self.st.shelf.inside, self.st.shelf.leave) = (true, None);
                    }
                } else if let Some(i) = g.card {
                    self.shelf_tap(i);
                } else if self.st.shelf.mode == Mode::Fan {
                    // пустое место у угла — тоже мимо
                    self.shelf_close();
                } else if !matches!(self.st.shelf.mode, Mode::Work { .. }) {
                    self.shelf_back();
                }
            }
        }
    }

    pub(crate) fn shelf_click(&mut self, a: FanAct) {
        match a {
            FanAct::Panel => {}
            FanAct::Format(i) => self.shelf_convert(i),
            FanAct::Cancel => self.shelf_cancel(),
            FanAct::Show => self.shelf_show(),
            FanAct::Page(clips) => self.shelf_page(clips),
            FanAct::Clear => self.shelf_clear(),
        }
    }

    pub(crate) fn shelf_key(&mut self, e: &KeyEvent) {
        if !self.st.shelf.open {
            return;
        }
        let s = &self.st.shelf;
        let keys = if s.mode == Mode::Pick { s.items.get(s.cur).map_or(0, |p| offers(&self.st, p).len()) } else { 0 };
        let s = &mut self.st.shelf;
        let (cur, clips) = (s.cur, s.clips);
        let n = keys;
        let centre = s.off.round().max(0.0) as usize;
        let mode = s.mode.clone();
        match e.keysym {
            Keysym::Escape if matches!(mode, Mode::Fan | Mode::Work { .. }) => self.shelf_close(),
            Keysym::Escape => self.shelf_back(),
            Keysym::Tab => self.shelf_page(!clips),
            // всплывашка открыта — стрелки ходят по форматам
            Keysym::Left | Keysym::Up if n > 0 => s.hot = Some(s.hot.map_or(0, |h| h.saturating_sub(1))),
            Keysym::Right | Keysym::Down if n > 0 => s.hot = Some(s.hot.map_or(0, |h| (h + 1).min(n - 1))),
            Keysym::Left | Keysym::Up => self.shelf_step(-1),
            Keysym::Right | Keysym::Down => self.shelf_step(1),
            Keysym::Return => match mode {
                Mode::Fan => self.shelf_tap(centre),
                Mode::Pick => {
                    let h = s.hot.unwrap_or(0);
                    self.shelf_convert(h);
                }
                Mode::Done { .. } => self.shelf_show(),
                _ => {}
            },
            Keysym::Delete if !matches!(mode, Mode::Work { .. }) => {
                let i = if mode == Mode::Fan { centre } else { cur };
                if let Some(p) = s.items.get(i).cloned() {
                    self.shelf_remove(&p);
                }
            }
            _ => {}
        }
        self.shelf_dirty();
    }
}

fn clips_file() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("hikari-shelf-clips"))
}

#[cfg(test)]
#[path = "shelf_tests.rs"]
mod tests;
