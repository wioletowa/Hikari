// Иконки из темы (freedesktop: index.theme, Inherits, каталоги по размерам) и программы из
// .desktop-файлов. Иконка рисуется один раз нужного размера и живёт в кэше.

use crate::gfx::Img;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct ThemeDir {
    path: PathBuf,
    size: i32,
    scalable: bool,
    /// какая это тема в цепочке Inherits (0 — выбранная): значок берётся из первой, где он есть
    theme: u16,
}

// Трей может выдавать новый путь для каждого обновления индикатора.
const MAX_FILE_ICONS: usize = 256;
struct FileIcon {
    used: std::time::Instant,
    modified: std::time::SystemTime,
    image: Option<std::rc::Rc<Img>>,
}

pub struct Icons {
    files: HashMap<(PathBuf, i32), FileIcon>,
    dirs: Vec<ThemeDir>,
    found: HashMap<(String, i32), Option<PathBuf>>,
    imgs: HashMap<(String, i32), Option<std::rc::Rc<Img>>>,
    /// тона палитры от тёмного к светлому: ими рисуется запасной значок
    ramp: [u32; 5],
    /// стиль значков программ (istyle): плитка и рисунок; акцент и светлая тема для него
    style: crate::istyle::Style,
    accent: u32,
    light: bool,
    /// тема, из которой собраны dirs (для forget_missing)
    theme: String,
    /// программы, чей значок не нашёлся (показан запасной): после установки их значков
    /// forget_missing ищет заново
    misses: std::collections::HashSet<String>,
}

pub fn icon_roots() -> Vec<PathBuf> {
    let h = crate::paths::home();
    let mut v = vec![crate::paths::data_dir().join("icons"), h.join(".icons")];
    v.extend(
        crate::paths::data_dirs()
            .into_iter()
            .map(|d| d.join("icons")),
    );
    v.push("/var/lib/flatpak/exports/share/icons".into());
    v
}

/// значки вне тем: pixmaps каждой папки данных (на NixOS /usr/share нет, программы кладут их в
/// /run/current-system/sw/share/pixmaps) и обычная /usr/share/pixmaps
fn pixmap_dirs(data: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    for d in data.into_iter().chain(["/usr/share".into()]) {
        let p = d.join("pixmaps");
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

pub fn parse_ini(text: &str) -> Vec<(String, HashMap<String, String>)> {
    let mut out: Vec<(String, HashMap<String, String>)> = vec![];
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') && l.ends_with(']') {
            out.push((l[1..l.len() - 1].to_string(), HashMap::new()));
        } else if let Some((k, v)) = l.split_once('=') {
            if let Some(last) = out.last_mut() {
                last.1
                    .entry(k.trim().to_string())
                    .or_insert_with(|| v.trim().to_string());
            }
        }
    }
    out
}

/// набор значков системы, когда в настройках «авто»: тот, что выбран для GTK (settings.ini), иначе
/// у KDE (kdeglobals), иначе Adwaita. gsettings не спрашиваем: это процесс на каждом старте
pub fn system_theme() -> String {
    let cfg = crate::paths::config_dir();
    let mut got = None;
    for v in ["gtk-4.0", "gtk-3.0"] {
        let Ok(t) = std::fs::read_to_string(cfg.join(v).join("settings.ini")) else {
            continue;
        };
        got = t
            .lines()
            .find_map(|l| {
                l.trim().strip_prefix("gtk-icon-theme-name").map(|r| {
                    r.trim_start()
                        .trim_start_matches('=')
                        .trim()
                        .trim_matches('"')
                        .to_string()
                })
            })
            .filter(|s| !s.is_empty());
        if got.is_some() {
            break;
        }
    }
    if got.is_none() {
        if let Ok(t) = std::fs::read_to_string(cfg.join("kdeglobals")) {
            got = parse_ini(&t)
                .into_iter()
                .find(|(n, _)| n == "Icons")
                .and_then(|(_, m)| m.get("Theme").cloned())
                .filter(|s| !s.is_empty());
        }
    }
    let roots = icon_roots();
    let have = |t: &str| roots.iter().any(|r| r.join(t).join("index.theme").exists());
    got.filter(|t| have(t)).unwrap_or_else(|| {
        if have("Adwaita") {
            "Adwaita".into()
        } else {
            "hicolor".into()
        }
    })
}

impl Icons {
    pub fn new(theme: &str) -> Icons {
        let mut ic = Icons {
            files: HashMap::new(),
            dirs: vec![],
            found: HashMap::new(),
            imgs: HashMap::new(),
            ramp: [0xff000000, 0xff404040, 0xff808080, 0xffb0b0b0, 0xffe0e0e0],
            style: crate::istyle::Style::Orig,
            accent: 0,
            light: false,
            theme: theme.to_string(),
            misses: Default::default(),
        };
        let roots = icon_roots();
        let mut order: Vec<String> = vec![];
        let mut queue: Vec<String> = vec![if theme.is_empty() {
            system_theme()
        } else {
            theme.to_string()
        }];
        while let Some(t) = queue.pop() {
            if order.contains(&t) || t.is_empty() || t.contains('/') {
                continue;
            }
            order.push(t.clone());
            let n = order.len() as u16 - 1;
            // index.theme — из первого корня, где он есть; папки по нему ищутся во всех корнях
            // (свои значки в ~/.local/share/icons/hicolor живут без своего index.theme)
            let Some(txt) = roots
                .iter()
                .find_map(|r| std::fs::read_to_string(r.join(&t).join("index.theme")).ok())
            else {
                if queue.is_empty() && !order.iter().any(|x| x == "hicolor") {
                    queue.push("hicolor".into());
                }
                continue;
            };
            let ini = parse_ini(&txt);
            let head = ini.iter().find(|(n, _)| n == "Icon Theme");
            let mut inherits: Vec<String> = head
                .and_then(|(_, m)| m.get("Inherits"))
                .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
                .unwrap_or_default();
            inherits.reverse();
            queue.extend(inherits);
            let dirs: Vec<String> = head
                .and_then(|(_, m)| m.get("Directories"))
                .map(|s| {
                    s.split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            for d in dirs {
                let Some((_, m)) = ini.iter().find(|(n, _)| *n == d) else {
                    continue;
                };
                let size = m.get("Size").and_then(|s| s.parse().ok()).unwrap_or(48);
                let scale: i32 = m.get("Scale").and_then(|s| s.parse().ok()).unwrap_or(1);
                if scale != 1 {
                    continue;
                }
                let ctx = m.get("Context").map(|s| s.as_str()).unwrap_or("");
                if !matches!(
                    ctx,
                    "Applications"
                        | "Apps"
                        | "Status"
                        | "Devices"
                        | "Places"
                        | "Actions"
                        | "Panel"
                        | "Categories"
                        // значки типов файлов: стол показывает их у файлов без миниатюры
                        | "MimeTypes"
                        | "Mimetypes"
                        | ""
                ) {
                    continue;
                }
                let scalable = m.get("Type").map(|t| t == "Scalable").unwrap_or(false);
                for r in &roots {
                    let path = r.join(&t).join(&d);
                    if path.is_dir() {
                        ic.dirs.push(ThemeDir {
                            path,
                            size,
                            scalable,
                            theme: n,
                        });
                    }
                }
            }
            if queue.is_empty() && !order.iter().any(|x| x == "hicolor") {
                queue.push("hicolor".into());
            }
        }
        ic.dirs.extend(pixmap_dirs(crate::paths::data_dirs()).into_iter().map(|path| ThemeDir {
            path,
            size: 48,
            scalable: false,
            theme: u16::MAX,
        }));
        ic
    }

    /// файл значка под размер want: первая тема цепочки, где он есть, а в ней — ровно этого
    /// размера, векторный (мелким — после ручных 16–24 px) или ближайший крупнее; мельче
    /// нужного — в последнюю очередь (растянутый вышел бы мыльным или кубиками)
    pub fn find(&mut self, name: &str, want: i32) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        let key = (name.to_string(), want);
        if let Some(p) = self.found.get(&key) {
            return p.clone();
        }
        let r = if name.starts_with('/') {
            Path::new(name).exists().then(|| PathBuf::from(name))
        } else {
            let mut best: Option<(i32, u16, PathBuf)> = None;
            for d in &self.dirs {
                if let Some((_, th, _)) = &best {
                    if *th != d.theme {
                        break;
                    }
                }
                let Some(p) = ["svg", "png"]
                    .iter()
                    .map(|e| d.path.join(format!("{name}.{e}")))
                    .find(|p| p.exists())
                else {
                    continue;
                };
                let score = if d.scalable {
                    if want > 24 {
                        0
                    } else {
                        3
                    }
                } else if d.size == want {
                    0
                } else if d.size > want {
                    1 + (d.size - want) / 16
                } else {
                    100 + want - d.size
                };
                if best.as_ref().map(|(s, _, _)| score < *s).unwrap_or(true) {
                    best = Some((score, d.theme, p));
                }
            }
            best.map(|b| b.2)
        };
        self.found.insert(key, r.clone());
        r
    }

    /// иконка по имени (или пути) нужного размера; нет — None
    pub fn get(&mut self, name: &str, size: i32) -> Option<std::rc::Rc<Img>> {
        let key = (name.to_string(), size);
        if let Some(i) = self.imgs.get(&key) {
            return i.clone();
        }
        let img = self
            .find(name, size)
            .and_then(|p| load_file(&p, size))
            .map(std::rc::Rc::new);
        self.imgs.insert(key, img.clone());
        img
    }

    /// значок из файла (IconThemePath у программ трея): кеш по пути и времени изменения, чтобы
    /// не читать и не декодировать его на каждой перерисовке бара
    pub fn file(&mut self, p: &Path, size: i32) -> Option<std::rc::Rc<Img>> {
        let at = std::fs::metadata(p).ok()?.modified().ok()?;
        // Обновляем запись по месту: мигающий значок трея может менять
        // файл каждую секунду. Не хранить отдельную картинку на каждый mtime.
        let key = (p.to_path_buf(), size);
        let used = std::time::Instant::now();
        if let Some(i) = self.files.get_mut(&key) {
            if i.modified == at {
                i.used = used;
                return i.image.clone();
            }
        } else if self.files.len() >= MAX_FILE_ICONS {
            if let Some(oldest) = self
                .files
                .iter()
                .min_by_key(|(_, i)| i.used)
                .map(|(k, _)| k.clone())
            {
                self.files.remove(&oldest);
            }
        }
        let image = load_file(p, size).map(std::rc::Rc::new);
        self.files.insert(
            key,
            FileIcon {
                used,
                modified: at,
                image: image.clone(),
            },
        );
        image
    }

    /// тона палитры для запасного значка
    pub fn set_ramp(&mut self, ramp: [u32; 5]) {
        if self.ramp != ramp {
            self.ramp = ramp;
            self.imgs.retain(|k, _| !k.0.starts_with('\0'));
        }
    }

    /// стиль значков программ (iconStyle): как в теме или на плитке (istyle)
    pub fn set_look(&mut self, style: &str, accent: u32, light: bool) {
        let st = crate::istyle::Style::from_id(style);
        if (self.style, self.accent, self.light) != (st, accent, light) {
            (self.style, self.accent, self.light) = (st, accent, light);
            self.imgs.retain(|k, _| !k.0.starts_with('\0'));
        }
    }

    /// значок программы в выбранном стиле; нет ни в теме, ни запасного — простое окошко в тонах
    /// палитры, чтобы в доке не было дыры
    pub fn app(&mut self, name: &str, size: i32) -> Option<std::rc::Rc<Img>> {
        if self.style != crate::istyle::Style::Orig {
            return self.app_styled(name, size);
        }
        self.app_raw(name, size).or_else(|| self.generic(size))
    }

    /// значок в этом стиле, какой бы ни был выбран (образцы в настройках)
    pub fn app_in(&mut self, name: &str, size: i32, style: &str) -> Option<std::rc::Rc<Img>> {
        let was = std::mem::replace(&mut self.style, crate::istyle::Style::from_id(style));
        let img = if self.style == crate::istyle::Style::Orig {
            self.app_raw(name, size).or_else(|| self.generic(size))
        } else {
            self.app_styled(name, size)
        };
        self.style = was;
        img
    }

    /// значок на плитке выбранного стиля; знаковым стилям — символьный значок темы, если есть
    fn app_styled(&mut self, name: &str, size: i32) -> Option<std::rc::Rc<Img>> {
        let key = (format!("\0s{:?}{name}", self.style), size);
        if let Some(i) = self.imgs.get(&key) {
            return i.clone();
        }
        let src = (size * 3).clamp(96, 192);
        let raw = self
            .app_path(name, src)
            .and_then(|p| load_file(&p, src))
            .or_else(|| self.generic(src).map(|g| (*g).clone()));
        let sym = if self.style.glyph() {
            // у «Файлов» свой символьный значок — шкафчик; нужна папка
            let name = if name.eq_ignore_ascii_case("org.gnome.Nautilus") { "folder" } else { name };
            let low = name.to_lowercase();
            self.find(&format!("{name}-symbolic"), src)
                .or_else(|| self.find(&format!("{low}-symbolic"), src))
                .and_then(|p| symbolic(&p, src))
        } else {
            None
        };
        let img = raw.map(|r| {
            std::rc::Rc::new(crate::istyle::stylize(
                &r,
                sym.as_ref(),
                size,
                self.style,
                self.accent,
                self.light,
            ))
        });
        self.imgs.insert(key, img.clone());
        img
    }

    /// файл значка программы с запасными вариантами: имя, в нижнем регистре, «программа»
    /// у программы есть свой значок (не общий «программа»): выбрать из нескольких имён
    pub fn has_app(&mut self, name: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        let low = name.to_lowercase();
        self.find(name, 16).is_some() || (low != name && self.find(&low, 16).is_some())
    }

    fn app_path(&mut self, name: &str, size: i32) -> Option<PathBuf> {
        let low = name.to_lowercase();
        let own = self.find(name, size).or_else(|| {
            if low != name {
                self.find(&low, size)
            } else {
                None
            }
        });
        if own.is_none() {
            self.misses.insert(name.to_string());
        }
        own.or_else(|| self.find("application-x-executable", size))
    }

    /// Исходные цвета, даже если для остальных поверхностей выбран тонированный стиль.
    pub fn app_color(&mut self, name: &str, size: i32) -> Option<std::rc::Rc<Img>> {
        self.app_raw(name, size).or_else(|| self.generic(size))
    }

    fn app_raw(&mut self, name: &str, size: i32) -> Option<std::rc::Rc<Img>> {
        let key = (name.to_string(), size);
        if let Some(i) = self.imgs.get(&key) {
            return i.clone();
        }
        let img = self
            .app_path(name, size)
            .and_then(|p| load_file(&p, size))
            .map(std::rc::Rc::new);
        self.imgs.insert(key, img.clone());
        img
    }

    /// запасной значок: окошко с полосой заголовка в тонах палитры
    fn generic(&mut self, size: i32) -> Option<std::rc::Rc<Img>> {
        let key = ("\0\0generic".to_string(), size);
        if let Some(i) = self.imgs.get(&key) {
            return i.clone();
        }
        let img = (size > 0).then(|| {
            let mut px = vec![0u32; (size * size) as usize];
            let mut cv = crate::gfx::Canvas::new(&mut px, size, size);
            let ink = |c: u32| crate::gfx::C(c | 0xff00_0000);
            let s = size as f32;
            let part = |x: f32, y: f32, w: f32, h: f32| {
                let l = |v: f32| (v * s).round() as i32;
                crate::gfx::R::new(l(x), l(y), l(w).max(1), l(h).max(1))
            };
            let none = crate::gfx::C(0);
            cv.smooth_rect(part(0.08, 0.12, 0.84, 0.76), s * 0.16, ink(self.ramp[1]), none, 0.0);
            cv.smooth_rect(part(0.18, 0.22, 0.3, 0.08), s * 0.04, ink(self.ramp[3]), none, 0.0);
            cv.smooth_rect(part(0.18, 0.4, 0.64, 0.36), s * 0.08, ink(self.ramp[2]), none, 0.0);
            drop(cv);
            std::rc::Rc::new(Img { w: size, h: size, px })
        });
        self.imgs.insert(key, img.clone());
        img
    }

    pub fn drop_cache(&mut self) {
        self.files.clear();
        self.imgs.clear();
        self.found.clear();
    }

    /// забыть промахи: значки, которых не было, ищутся заново, а папки темы — перечитываются
    /// (поставили программу при работающем шелле — её значок и, бывает, новая папка размера в
    /// hicolor появились только сейчас). Найденное остаётся в кэше. false — промахов не было
    pub fn forget_missing(&mut self) -> bool {
        if self.misses.is_empty() && !self.found.values().any(Option::is_none) {
            return false;
        }
        self.dirs = Icons::new(&self.theme).dirs;
        self.found.retain(|_, p| p.is_some());
        let misses = std::mem::take(&mut self.misses);
        self.imgs
            .retain(|(n, _), _| !misses.contains(n.trim_start_matches('\0')));
        true
    }
}

/// потолки для картинок со стороны (значки уведомлений, обложки, значки трея): файл и память декодера
pub const MAX_FILE: u64 = 16 << 20;
pub const MAX_DECODE: u64 = 64 << 20;

/// картинка из байтов с потолком памяти и размеров: «бомба» (100000×100000 в маленьком png) не
/// раздует процесс, декодер просто откажется
pub fn decode(data: &[u8], max_alloc: u64) -> Option<image::DynamicImage> {
    let mut rd = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut lim = image::Limits::default();
    lim.max_alloc = Some(max_alloc);
    lim.max_image_width = Some(8192);
    lim.max_image_height = Some(8192);
    rd.limits(lim);
    rd.decode().ok()
}

/// кеш миниатюр: не открытые 120 дней уходят, и всего не больше 512 МБ (раз в сутки, из нити)
pub fn thumbs_tidy() {
    crate::paths::tidy(
        &crate::paths::cache_dir().join("hikari/thumbs"),
        120,
        512 << 20,
    );
}

/// где лежит миниатюра (~/.cache/hikari/thumbs): ключ — путь, время изменения и размер
pub fn thumb_path(path: &Path, mtime: i64, size: i32) -> PathBuf {
    let h = crate::fnv(
        crate::FNV0,
        format!("{}|{}|{}", path.display(), mtime, size).as_bytes(),
    );
    crate::paths::cache_dir()
        .join("hikari/thumbs")
        .join(format!("{h:016x}.png"))
}

/// миниатюра картинки, не больше size по большей стороне. Кеш общий у стола и выбора обоев:
/// второй раз картинка не декодируется. Гигантские (больше 40 Мпикс) не декодируются вовсе
pub fn thumb(path: &Path, mtime: i64, size: i32) -> Option<image::RgbaImage> {
    let cp = thumb_path(path, mtime, size);
    if let Ok(img) = image::open(&cp) {
        // нужная миниатюра молодеет (раз в неделю, не на каждое чтение): уборка кеша
        // (paths::tidy) убирает по времени изменения только то, что давно не открывали
        if let Ok(m) = std::fs::metadata(&cp).and_then(|m| m.modified()) {
            if m.elapsed()
                .map(|d| d.as_secs() > 7 * 86_400)
                .unwrap_or(false)
            {
                let _ = std::fs::File::options()
                    .write(true)
                    .open(&cp)
                    .and_then(|f| f.set_modified(std::time::SystemTime::now()));
            }
        }
        return Some(img.into_rgba8());
    }
    let rd = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let (w, h) = rd.into_dimensions().ok()?;
    if (w as u64) * (h as u64) > 40_000_000 {
        return None;
    }
    // полное декодирование большого фото — сотня МиБ пикселей на время: не больше одного разом
    // на весь шелл (стол, выбор обоев), иначе пики складываются
    static DECODE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = DECODE.lock().unwrap_or_else(|e| e.into_inner());
    // пока ждали, миниатюру мог сделать другой
    if let Ok(img) = image::open(&cp) {
        return Some(img.into_rgba8());
    }
    let mut rd = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut lim = image::Limits::default();
    lim.max_alloc = Some(256 << 20);
    rd.limits(lim);
    let t = rd
        .decode()
        .ok()?
        .thumbnail(size as u32, size as u32)
        .to_rgba8();
    let _ = std::fs::create_dir_all(cp.parent()?);
    let _ = t.save(&cp);
    Some(t)
}

pub fn load_file(p: &Path, size: i32) -> Option<Img> {
    let data = crate::paths::read_capped(p, MAX_FILE)?;
    if p.extension()
        .map(|e| e == "svg" || e == "svgz")
        .unwrap_or(false)
    {
        return svg(&data, size);
    }
    Some(fit(decode(&data, MAX_DECODE)?.to_rgba8(), size))
}

/// символьный значок: заливка «context-fill» и currentColor — чёрным, иначе resvg его не рисует;
/// пустой — None (тогда знак вырезается из цветного)
pub fn symbolic(p: &Path, size: i32) -> Option<Img> {
    let data = crate::paths::read_capped(p, MAX_FILE)?;
    let text = String::from_utf8_lossy(&data)
        .replace("context-fill-opacity", "1")
        .replace("context-fill", "#000")
        .replace("context-stroke", "#000")
        .replace("currentColor", "#000");
    let img = svg(text.as_bytes(), size)?;
    img.px.iter().any(|p| p >> 24 > 64).then_some(img)
}

pub fn svg(data: &[u8], size: i32) -> Option<Img> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).ok()?;
    let s = tree.size();
    let k = size as f32 / s.width().max(s.height());
    let mut pm = tiny_skia::Pixmap::new(size as u32, size as u32)?;
    let dx = (size as f32 - s.width() * k) / 2.0;
    let dy = (size as f32 - s.height() * k) / 2.0;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_row(k, 0.0, 0.0, k, dx, dy),
        &mut pm.as_mut(),
    );
    let px = pm
        .data()
        .chunks_exact(4)
        .map(|c| (c[3] as u32) << 24 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32)
        .collect();
    Some(Img {
        w: size,
        h: size,
        px,
    })
}

/// вписать в квадрат size без сглаживания (пиксели остаются пикселями)
/// вписать в mw×mh с сохранением пропорций, без полей (превью скриншота)
pub fn fit_in(img: image::RgbaImage, mw: i32, mh: i32) -> Img {
    let (w, h) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let k = (mw as f32 / w).min(mh as f32 / h).min(1.0);
    let (nw, nh) = (
        ((w * k).round() as u32).max(1),
        ((h * k).round() as u32).max(1),
    );
    let r = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
    let px = r
        .pixels()
        .map(|p| {
            let [cr, cg, cb, ca] = p.0;
            let a = ca as u32;
            let m = |v: u8| (v as u32 * a + 127) / 255;
            a << 24 | m(cr) << 16 | m(cg) << 8 | m(cb)
        })
        .collect();
    Img {
        w: nw as i32,
        h: nh as i32,
        px,
    }
}

pub fn fit(img: image::RgbaImage, size: i32) -> Img {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let k = size as f32 / w.max(h) as f32;
    let (nw, nh) = (
        ((w as f32 * k).round() as i32).max(1),
        ((h as f32 * k).round() as i32).max(1),
    );
    let filter = if k < 1.0 {
        image::imageops::FilterType::Triangle
    } else {
        image::imageops::FilterType::CatmullRom
    };
    let r = image::imageops::resize(&img, nw as u32, nh as u32, filter);
    let mut px = vec![0u32; (size * size) as usize];
    let (ox, oy) = ((size - nw) / 2, (size - nh) / 2);
    for (x, y, p) in r.enumerate_pixels() {
        let [cr, cg, cb, ca] = p.0;
        let a = ca as u32;
        let m = |v: u8| (v as u32 * a + 127) / 255;
        px[((y as i32 + oy) * size + x as i32 + ox) as usize] =
            a << 24 | m(cr) << 16 | m(cg) << 8 | m(cb);
    }
    Img {
        w: size,
        h: size,
        px,
    }
}

/// картинка как есть (обои, обложки), в предумноженный ARGB
pub fn from_rgba(img: &image::RgbaImage) -> Img {
    let px = img
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0;
            let a32 = a as u32;
            let m = |v: u8| (v as u32 * a32 + 127) / 255;
            a32 << 24 | m(r) << 16 | m(g) << 8 | m(b)
        })
        .collect();
    Img {
        w: img.width() as i32,
        h: img.height() as i32,
        px,
    }
}

// ── программы ───────────────────────────────────────────────────────────────
#[derive(Clone, Debug, Default)]
pub struct App {
    pub id: String,
    pub name: String,
    pub generic: String,
    pub comment: String,
    pub keywords: String,
    pub icon: String,
    pub exec: String,
    pub terminal: bool,
    pub wm_class: String,
    /// MimeType из .desktop: что программа умеет открывать
    pub mime: Vec<String>,
    /// в Exec есть %f/%F/%u/%U — принимает файлы
    pub takes_files: bool,
}

fn app_dirs() -> Vec<PathBuf> {
    let mut v = vec![crate::paths::data_dir().join("applications")];
    v.extend(
        crate::paths::data_dirs()
            .into_iter()
            .map(|d| d.join("applications")),
    );
    v.push("/var/lib/flatpak/exports/share/applications".into());
    v.push(crate::paths::data_dir().join("flatpak/exports/share/applications"));
    v
}

fn localized(m: &HashMap<String, String>, key: &str) -> String {
    let lang = std::env::var("LANG").unwrap_or_default();
    let short: String = lang
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    for k in [
        format!("{key}[{}]", lang.split('.').next().unwrap_or("")),
        format!("{key}[{short}]"),
        key.to_string(),
    ] {
        if let Some(v) = m.get(&k) {
            return v.clone();
        }
    }
    String::new()
}

/// путь к исполняемому файлу: абсолютный или из PATH
fn on_path(bin: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let ok = |p: &std::path::Path| {
        std::fs::metadata(p)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    };
    if bin.contains('/') {
        return ok(std::path::Path::new(bin));
    }
    std::env::var_os("PATH")
        .map(|ps| std::env::split_paths(&ps).any(|d| ok(&d.join(bin))))
        .unwrap_or(false)
}

/// первое слово Exec без кавычек; `env VAR=x prog` — сама prog
fn exec_program(exec: &str) -> Option<String> {
    let mut words = exec_words(exec).into_iter();
    let mut first = words.next()?;
    if first == "env" || first.ends_with("/env") {
        first = words.find(|w| !w.contains('=') && !w.starts_with('-'))?;
    }
    Some(first.replace("%%", "%"))
}

/// TryExec по спецификации; иначе — есть ли программа из Exec.
/// Пустой Exec (DBusActivatable) не отсеиваем.
fn runnable(try_exec: Option<&String>, exec: Option<&String>) -> bool {
    if let Some(t) = try_exec.filter(|t| !t.trim().is_empty()) {
        return on_path(t.trim());
    }
    match exec.and_then(|e| exec_program(e)) {
        Some(p) => on_path(&p),
        None => true,
    }
}

pub fn load_apps() -> Vec<App> {
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut out = vec![];
    for d in app_dirs() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        // подкаталоги (kde4/…) — на один уровень
        let subs: Vec<PathBuf> = files.iter().filter(|p| p.is_dir()).cloned().collect();
        for s in subs {
            if let Ok(rd) = std::fs::read_dir(&s) {
                files.extend(rd.flatten().map(|e| e.path()));
            }
        }
        for p in files {
            if p.extension().map(|e| e != "desktop").unwrap_or(true) {
                continue;
            }
            let id = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if seen.contains_key(&id) {
                continue;
            }
            seen.insert(id.clone(), ());
            let Ok(txt) = std::fs::read_to_string(&p) else {
                continue;
            };
            let ini = parse_ini(&txt);
            let Some((_, m)) = ini.iter().find(|(n, _)| n == "Desktop Entry") else {
                continue;
            };
            if m.get("Type").map(|t| t != "Application").unwrap_or(false) {
                continue;
            }
            let yes = |k: &str| m.get(k).map(|v| v == "true").unwrap_or(false);
            if yes("NoDisplay") || yes("Hidden") {
                continue;
            }
            // программу удалили, а ярлык остался (DaVinci Resolve и т. п.)
            if !runnable(m.get("TryExec"), m.get("Exec")) {
                continue;
            }
            if let Some(only) = m.get("OnlyShowIn") {
                if !only.split(';').any(|x| x == "niri" || x.is_empty()) {
                    continue;
                }
            }
            out.push(App {
                id,
                name: localized(m, "Name"),
                generic: localized(m, "GenericName"),
                comment: localized(m, "Comment"),
                keywords: localized(m, "Keywords").replace(';', " "),
                icon: m.get("Icon").cloned().unwrap_or_default(),
                exec: m.get("Exec").cloned().unwrap_or_default(),
                terminal: yes("Terminal"),
                wm_class: m.get("StartupWMClass").cloned().unwrap_or_default(),
                mime: m
                    .get("MimeType")
                    .map(|v| {
                        v.split(';')
                            .filter(|x| !x.is_empty())
                            .map(|x| x.to_string())
                            .collect()
                    })
                    .unwrap_or_default(),
                takes_files: m
                    .get("Exec")
                    .map(|e| ["%f", "%F", "%u", "%U"].iter().any(|c| e.contains(c)))
                    .unwrap_or(false),
            });
        }
    }
    // ключ — один раз на программу, а не две строки на каждое сравнение
    out.sort_by_cached_key(|a| a.name.to_lowercase());
    out
}

/// Последний кусок id, если он что-то говорит о программе. Общие слова не в счёт: по «desktop»
/// окно com.metrolist.desktop принималось за ai.opencode.desktop.
fn telling_tail(low: &str) -> Option<&str> {
    let tail = low.rsplit('.').next().unwrap_or(low);
    let common = ["desktop", "app", "application", "client", "gui", "gtk", "linux", "main"];
    (!tail.is_empty() && !common.contains(&tail)).then_some(tail)
}

/// программа окна: .desktop с тем же id, StartupWMClass, последний кусок id, имя
pub fn app_for<'a>(apps: &'a [App], app_id: &str) -> Option<&'a App> {
    let low = app_id.to_lowercase();
    let tail = telling_tail(&low);
    apps.iter()
        .find(|a| a.id.to_lowercase() == low)
        .or_else(|| {
            apps.iter()
                .find(|a| !a.wm_class.is_empty() && a.wm_class.to_lowercase() == low)
        })
        .or_else(|| {
            let tail = tail?;
            apps.iter()
                .find(|a| a.id.to_lowercase().rsplit('.').next() == Some(tail))
        })
        .or_else(|| apps.iter().find(|a| a.name.to_lowercase() == low))
}

/// Когда менялись папки с .desktop: другое значение — программу поставили или убрали.
pub fn apps_stamp() -> Vec<Option<std::time::SystemTime>> {
    app_dirs()
        .iter()
        .map(|d| d.metadata().and_then(|m| m.modified()).ok())
        .collect()
}

/// иконка окна по app_id: из .desktop его программы, иначе сам app_id
pub fn icon_for(apps: &[App], app_id: &str) -> String {
    if app_id.is_empty() {
        return String::new();
    }
    if let Some(n) = app_id.strip_prefix("steam_app_") {
        return format!("steam_icon_{n}");
    }
    match app_for(apps, app_id) {
        Some(a) if !a.icon.is_empty() => a.icon.clone(),
        _ => app_id.to_string(),
    }
}

/// Exec из .desktop → слова: кавычки и \\-экранирование внутри них (спецификация Desktop Entry).
/// Без оболочки: программа запускается напрямую, имена файлов не разбираются как команды.
fn exec_words(exec: &str) -> Vec<String> {
    let mut v = vec![];
    let mut cur = String::new();
    let mut q = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => q = !q,
            '\\' if q => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ' ' if !q => {
                if !cur.is_empty() {
                    v.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        v.push(cur);
    }
    v
}

/// команда из Exec без %-кодов
pub fn exec_argv(exec: &str) -> Vec<String> {
    exec_words(exec)
        .into_iter()
        .filter(|a| !(a.len() == 2 && a.starts_with('%')))
        .map(|a| a.replace("%%", "%"))
        .collect()
}

/// команда из Exec с файлами: %f/%u — по одному (вернёт несколько команд), %F/%U — все разом;
/// кодов нет — файлы в конец
pub fn exec_with(exec: &str, files: &[PathBuf]) -> Vec<Vec<String>> {
    let raw = exec_words(exec);
    let uri = |p: &PathBuf| file_uri(p);
    let path = |p: &PathBuf| p.to_string_lossy().to_string();
    let multi = raw.iter().any(|a| a == "%F" || a == "%U");
    let single = raw.iter().any(|a| a == "%f" || a == "%u");
    let build = |set: &[PathBuf]| -> Vec<String> {
        let mut out = vec![];
        for a in &raw {
            match a.as_str() {
                "%F" => out.extend(set.iter().map(path)),
                "%U" => out.extend(set.iter().map(uri)),
                "%f" => out.extend(set.first().map(path)),
                "%u" => out.extend(set.first().map(uri)),
                x if x.len() == 2 && x.starts_with('%') => {}
                x => out.push(x.replace("%%", "%")),
            }
        }
        out
    };
    if multi || files.is_empty() {
        vec![build(files)]
    } else if single {
        files
            .iter()
            .map(|f| build(std::slice::from_ref(f)))
            .collect()
    } else {
        let mut v = build(&[]);
        v.extend(files.iter().map(path));
        vec![v]
    }
}

/// file:// с процентным кодированием
pub fn file_uri(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    // байты пути как есть: имя не в UTF-8 не превращается в «�»
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// обратно из file:// (другие схемы — None)
pub fn uri_path(u: &str) -> Option<PathBuf> {
    let rest = u.trim().strip_prefix("file://")?;
    let rest = if rest.starts_with('/') {
        rest
    } else {
        rest.split_once('/').map(|(_, r)| r).unwrap_or("")
    };
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len() + 1);
    if !rest.starts_with('/') {
        out.push(b'/');
    }
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

#[cfg(test)]
mod tests {
    /// NixOS: Helium лежит только в pixmaps системного профиля
    #[test]
    fn pixmaps_of_every_data_dir_are_searched() {
        let d = tempfile::tempdir().unwrap();
        let (user, sys) = (d.path().join("user"), d.path().join("sw/share"));
        std::fs::create_dir_all(sys.join("pixmaps")).unwrap();
        let png = sys.join("pixmaps/helium.png");
        image::RgbaImage::from_pixel(256, 256, image::Rgba([9, 9, 9, 255])).save(&png).unwrap();
        let dirs = super::pixmap_dirs(vec![user, sys, "/usr/share".into()]);
        assert_eq!(dirs.len(), 3);
        assert_eq!(dirs[2], std::path::Path::new("/usr/share/pixmaps"));
        let mut icons = super::Icons::new("hicolor");
        icons.dirs = dirs
            .into_iter()
            .map(|path| super::ThemeDir { path, size: 48, scalable: false, theme: u16::MAX })
            .collect();
        assert_eq!(icons.find("helium", 48), Some(png));
        assert!(icons.get("helium", 48).is_some());
    }

    #[test]
    fn tray_file_replaces_previous_version() {
        let mut icons = super::Icons::new("hicolor");
        let path =
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/hikari.svg"));
        let first = icons.file(path, 16).unwrap();
        let key = (path.to_path_buf(), 16);
        icons.files.get_mut(&key).unwrap().modified = std::time::UNIX_EPOCH;
        let next = icons.file(path, 16).unwrap();
        assert!(!std::rc::Rc::ptr_eq(&first, &next));
        assert!(std::rc::Rc::ptr_eq(&next, &icons.file(path, 16).unwrap()));
        assert_eq!(icons.files.len(), 1);
        // Старые пути сменяющегося значка, даже если сам файл уже удалён.
        for i in 1..super::MAX_FILE_ICONS {
            icons.files.insert(
                (i.to_string().into(), 16),
                super::FileIcon {
                    used: std::time::Instant::now(),
                    modified: std::time::UNIX_EPOCH,
                    image: None,
                },
            );
        }
        icons.file(path, 24).unwrap();
        assert_eq!(icons.files.len(), super::MAX_FILE_ICONS);
        assert!(!icons.files.contains_key(&key));
        icons.drop_cache();
        assert!(icons.files.is_empty());
    }

    /// PNG внутри SVG (так сделан значок Rio): без raster-images у resvg — пустой квадрат
    #[test]
    fn svg_with_embedded_png() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image width="10" height="10" xlink:href="data:image/png;base64,{png}"/></svg>"#
        );
        let img = super::svg(svg.as_bytes(), 16).expect("svg");
        assert!(
            img.px.iter().any(|p| p >> 24 > 0),
            "embedded PNG was not drawn"
        );
    }
}

#[cfg(test)]
mod runnable_tests {
    use super::*;

    #[test]
    fn exec_program_forms() {
        assert_eq!(exec_program("firefox %u").as_deref(), Some("firefox"));
        assert_eq!(
            exec_program("env GDK_BACKEND=x11 /opt/resolve/bin/resolve %u").as_deref(),
            Some("/opt/resolve/bin/resolve")
        );
        assert_eq!(
            exec_program("\"/opt/My App/run\" %f").as_deref(),
            Some("/opt/My App/run")
        );
        assert_eq!(
            exec_program("env A=b \"/opt/My App/100%%\" %u").as_deref(),
            Some("/opt/My App/100%")
        );
        assert_eq!(exec_program("").as_deref(), None);
    }

    #[test]
    fn a_common_last_word_does_not_match_another_program() {
        let app = |id: &str| App { id: id.into(), icon: id.into(), ..Default::default() };
        let mut apps = vec![app("ai.opencode.desktop"), app("org.gnome.Nautilus")];
        assert!(app_for(&apps, "com.metrolist.desktop").is_none());
        assert_eq!(icon_for(&apps, "com.metrolist.desktop"), "com.metrolist.desktop");
        // своё имя целиком и говорящий последний кусок — по-прежнему сходятся
        assert_eq!(app_for(&apps, "ai.opencode.desktop").unwrap().id, "ai.opencode.desktop");
        assert_eq!(app_for(&apps, "nautilus").unwrap().id, "org.gnome.Nautilus");
        apps.push(app("com.metrolist.desktop"));
        assert_eq!(app_for(&apps, "com.metrolist.desktop").unwrap().id, "com.metrolist.desktop");
    }

    #[test]
    fn missing_program_is_hidden() {
        let s = |v: &str| Some(v.to_string());
        assert!(runnable(None, s("sh -c true").as_ref()));
        assert!(!runnable(
            None,
            s("/opt/resolve/bin/resolve-gone %u").as_ref()
        ));
        assert!(!runnable(
            s("no-such-binary-hikari").as_ref(),
            s("sh").as_ref()
        ));
        assert!(runnable(None, None));
    }
}
