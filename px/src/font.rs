// Шрифты: вшитый Geist, вместо него — любой установленный (fontconfig). Пиксельные рисуются без
// сглаживания — покрытие ≥ ½ становится целым пикселем. Чего в шрифте нет (иероглифы, эмодзи,
// редкие знаки) — из системных.

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont};
use std::collections::HashMap;
use std::process::Command;

#[derive(Clone, Copy, Hash, Eq, PartialEq, Debug)]
pub enum Kind {
    Px,
    Jp,
    /// крупные цифры часов замка (DIGITS_BOLD)
    Num,
    /// Geist, каким бы ни был основной: дата замка
    Geist,
}

#[derive(Clone, Copy, Hash, Eq, PartialEq, Debug)]
pub struct Face {
    pub kind: Kind,
    pub px: u16,
}

pub const PX: Face = Face {
    kind: Kind::Px,
    px: 16,
};
pub const PX24: Face = Face {
    kind: Kind::Px,
    px: 24,
};

pub fn px(size: u16) -> Face {
    Face {
        kind: Kind::Px,
        px: size,
    }
}
pub struct Glyph {
    pub(crate) smooth: bool,
    pub w: i32,
    pub h: i32,
    pub left: i32,
    pub top: i32,
    pub adv: i32,
    pub cov: Vec<u8>,
    /// цветной глиф (эмодзи из PNG внутри шрифта): готовые точки ARGB с умноженной альфой, cov пуст
    pub rgba: Vec<u32>,
}

struct Src {
    font: FontRef<'static>,
    /// файл шрифта и номер в нём: цветные векторные глифы (color.rs); у вшитых их нет
    file: Option<(&'static [u8], u32)>,
    pixel: bool,
    /// множитель кегля: свой (не пиксельный) шрифт подгоняется по высоте прописных к Geist,
    /// чтобы вёрстка панелей не поехала
    k: f32,
}

/// пиксельный ли шрифт (по имени): такие рисуются без сглаживания и без подгонки кегля
pub fn is_pixel_family(f: &str) -> bool {
    let f = f.to_lowercase();
    [
        "pixel",
        "monocraft",
        "terminess",
        "dotgothic",
        "silkscreen",
        "press start",
        "unifont",
        "bitmap",
        "tamzen",
        "cozette",
    ]
    .iter()
    .any(|p| f.contains(p))
}

/// высота прописной H в долях кегля; у шрифта из одних цифр — высота «1»
fn cap(font: &FontRef<'static>) -> Option<f32> {
    let id = ['H', '1'].map(|c| font.glyph_id(c)).into_iter().find(|g| g.0 != 0)?;
    let o = font.outline(id)?;
    Some((o.bounds.max.y - o.bounds.min.y).abs() / font.units_per_em()?)
}

pub struct Fonts {
    ui_size: u16,
    srcs: Vec<Src>,
    // индексы в srcs: порядок поиска глифа для каждого вида
    chain_px: Vec<usize>,
    chain_jp: Vec<usize>,
    chain_num: Vec<usize>,
    chain_geist: Vec<usize>,
    cache: HashMap<(Face, char, u16), Option<Glyph>>,
    adv_cache: HashMap<(Face, char), i32>,
    /// общая рамка цифр по начертаниям (digit_box)
    digit_boxes: HashMap<Face, Option<(i32, i32, i32, i32)>>,
    pub ellipsis: &'static str,
    /// У каждого семейства виджета свой кэш; ограничиваем суммарный размер крупных растров.
    widget_bytes: Option<usize>,
}

/// найденное fc-match за время жизни процесса: смена шрифта (ползунок «пиксельности» ходит
/// туда-обратно) не запускает его заново по семь раз в нити Wayland. Промахи не запоминаются:
/// только что поставленный шрифт найдётся со второй попытки
static FOUND: std::sync::Mutex<Vec<(String, Option<String>, (String, u32))>> =
    std::sync::Mutex::new(Vec::new());

fn fc_find(pattern: &str, want: Option<&str>) -> Option<(String, u32)> {
    if let Some(hit) = FOUND
        .lock()
        .ok()?
        .iter()
        .find(|(p, w, _)| (p.as_str(), w.as_deref()) == (pattern, want))
        .map(|x| x.2.clone())
    {
        return Some(hit);
    }
    let r = fc_match(pattern, want)?;
    if let Ok(mut f) = FOUND.lock() {
        f.push((pattern.to_string(), want.map(str::to_string), r.clone()));
    }
    Some(r)
}

fn fc_match(pattern: &str, want: Option<&str>) -> Option<(String, u32)> {
    // веб-шрифты (woff) не читаем, а чужое правило fontconfig может поставить такой первым на любое имя:
    // тогда выбранный пользователем шрифт молча не применялся
    let plain = if pattern.contains("fontwrapper") { pattern.to_string() } else { format!("{pattern}:fontwrapper=SFNT") };
    let out = Command::new("fc-match")
        .args(["-f", "%{family}|%{file}|%{index}", &plain])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    let mut it = s.split('|');
    let fam = it.next()?.to_lowercase();
    let file = it.next()?.to_string();
    let idx = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    if let Some(w) = want {
        if !fam.contains(&w.to_lowercase()) {
            return None;
        }
    }
    Some((file, idx))
}

/// уже отображённые файлы: отображение живёт до конца процесса, поэтому смена шрифта
/// (Fonts::with заново) берёт те же страницы, а не отображает файлы ещё раз
static MAPPED: std::sync::Mutex<Vec<(String, &'static [u8])>> = std::sync::Mutex::new(Vec::new());

static GEIST: &[u8] = include_bytes!("../../fonts/Geist-Regular.otf");
/// шрифт экрана блокировки: Inter полужирный, только нужные буквы
static INTER: &[u8] = include_bytes!("../../fonts/Inter-Lock.ttf");
/// имя, под которым его просят у Fonts::with
pub const LOCK: &str = "hikari lock";
/// цифры с засечками: только 0–9, остальное — из следующего шрифта
static NUMS: &[u8] = include_bytes!("../../fonts/GeometricDigits-Regular.ttf");
/// они же жирные: вертикали толще на 36/1000 кегля, горизонтали тонкие, как были
static NUMS_BOLD: &[u8] = include_bytes!("../../fonts/GeometricDigits-Bold.ttf");
pub const DIGITS: &str = "Geometric Digits";
pub const DIGITS_BOLD: &str = "Geometric Digits Bold";
/// высота прописной, под которую сделана вёрстка: к ней подгоняется кегль любого шрифта
const CAP: f32 = 0.625;

fn embedded(pat: &str) -> Option<FontRef<'static>> {
    match pat {
        "Geist" => FontRef::try_from_slice(GEIST).ok(),
        LOCK => FontRef::try_from_slice(INTER).ok(),
        DIGITS => FontRef::try_from_slice(NUMS).ok(),
        DIGITS_BOLD => FontRef::try_from_slice(NUMS_BOLD).ok(),
        _ => None,
    }
}

/// шрифт по умолчанию; «dotgothic16» — из настроек прежних версий
fn is_default(f: &str) -> bool {
    ["", "geist", "dotgothic16"].contains(&f.to_lowercase().as_str())
}

/// шрифт отображается в память, а не читается: в RSS попадают только страницы нужных
/// глифов (CJK и эмодзи весят десятки мегабайт, а нужны из них единицы)
fn load(file: &str, idx: u32) -> Option<(FontRef<'static>, &'static [u8])> {
    use std::os::unix::io::AsRawFd;
    let mut maps = MAPPED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, data)) = maps.iter().find(|(f, _)| f == file) {
        return Some((FontRef::try_from_slice_and_index(data, idx).ok()?, data));
    }
    let f = std::fs::File::open(file).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    if len == 0 {
        return None;
    }
    let data: &'static [u8] = unsafe {
        let p = libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ,
            libc::MAP_PRIVATE,
            f.as_raw_fd(),
            0,
        );
        if p == libc::MAP_FAILED {
            return None;
        }
        std::slice::from_raw_parts(p as *const u8, len)
    };
    maps.push((file.to_string(), data));
    Some((FontRef::try_from_slice_and_index(data, idx).ok()?, data))
}

/// Убрать из процесса прочитанные страницы файлов шрифтов: растры уже в кеше, а новый знак возьмёт
/// страницу из кеша системы без чтения с диска. Отображения только для чтения — терять нечего
pub fn unmap() {
    for (_, data) in MAPPED.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        unsafe {
            libc::madvise(data.as_ptr() as *mut libc::c_void, data.len(), libc::MADV_DONTNEED);
        }
    }
}

impl Fonts {
    /// Geist и запасные
    pub fn new() -> Fonts {
        Fonts::with("")
    }

    /// свой основной шрифт (семейство fontconfig); "" — вшитый Geist
    pub fn with(family: &str) -> Fonts {
        Self::build(family, false).expect("у шрифта интерфейса всегда есть запасные")
    }

    /// Шрифт отдельного виджета. Если семейство исчезло, вызывающая сторона
    /// возвращает исходный шрифт виджета, а не случайную подстановку fontconfig.
    pub fn for_widget(family: &str) -> Option<Fonts> {
        Self::build(family, true)
    }

    fn build(family: &str, widget: bool) -> Option<Fonts> {
        let family = family.trim();
        let mut srcs: Vec<Src> = vec![];
        let add =
            |pat: &str, want: Option<&str>, pixel: bool, srcs: &mut Vec<Src>| -> Option<usize> {
                // Geist вшит в бинарник: fontconfig для него не нужен
                if let Some(font) = embedded(pat) {
                    srcs.push(Src {
                        font,
                        file: None,
                        pixel,
                        k: 1.0,
                    });
                    return Some(srcs.len() - 1);
                }
                let (f, i) = fc_find(pat, want)?;
                let (font, data) = load(&f, i)?;
                srcs.push(Src {
                    font,
                    file: Some((data, i)),
                    pixel,
                    k: 1.0,
                });
                Some(srcs.len() - 1)
            };
        // общее семейство (sans, serif) — что fontconfig даст; имя найденного может быть любым
        let generic = matches!(
            family.to_lowercase().as_str(),
            "sans" | "sans-serif" | "serif" | "monospace"
        );
        let custom = if is_default(family) {
            None
        } else {
            add(
                family,
                (!generic).then_some(family),
                !generic && is_pixel_family(family),
                &mut srcs,
            )
        };
        if widget && custom.is_none() && !is_default(family) {
            return None;
        }
        let geist = add("Geist", Some("geist"), false, &mut srcs);
        let nums = if family == DIGITS_BOLD { custom } else { add(DIGITS_BOLD, None, false, &mut srcs) };
        for i in [custom, geist, nums].into_iter().flatten() {
            if !srcs[i].pixel {
                if let Some(c) = cap(&srcs[i].font) {
                    srcs[i].k = (CAP / c).clamp(0.5, 1.5);
                }
            }
        }
        // Запасные ищем по знаку, а не только по имени: fontconfig, где sans-serif перебит
        // чужим правилом, отдаёт первый попавшийся файл — веб-шрифт со значками без букв
        let mut fallback = |pats: &[&str], probe: char| -> Option<usize> {
            pats.iter().find_map(|p| {
                let i = add(p, None, false, &mut srcs)?;
                if srcs[i].font.glyph_id(probe).0 != 0 {
                    return Some(i);
                }
                srcs.pop();
                None
            })
        };
        let sans = fallback(
            &["sans-serif:lang=ru:fontwrapper=SFNT", "Noto Sans", "DejaVu Sans"],
            'Ж',
        );
        let cjk = fallback(
            &[
                "sans-serif:lang=ja:charset=754c:fontwrapper=SFNT",
                ":charset=754c:fontwrapper=SFNT",
            ],
            '界',
        );
        let emoji = fallback(
            &[
                "emoji:charset=1f600:fontwrapper=SFNT",
                ":charset=1f600:fontwrapper=SFNT",
            ],
            '😀',
        );
        let chain = |xs: &[Option<usize>]| -> Vec<usize> {
            let mut v: Vec<usize> = vec![];
            for x in xs.iter().flatten() {
                if !v.contains(x) {
                    v.push(*x);
                }
            }
            v
        };
        let chain_px = chain(&[custom, geist, sans, cjk, emoji]);
        let chain_jp = chain(&[cjk, geist, sans]);
        let chain_num = chain(&[nums, custom, geist]);
        let mut f = Fonts {
            ui_size: PX.px,
            srcs,
            chain_px,
            chain_jp,
            chain_num,
            chain_geist: chain(&[geist, sans]),
            cache: HashMap::new(),
            adv_cache: HashMap::new(),
            digit_boxes: HashMap::new(),
            ellipsis: "…",
            widget_bytes: widget.then_some(0),
        };
        if let Some(&first) = f.chain_px.first() {
            if f.srcs[first].font.glyph_id('…').0 == 0 {
                f.ellipsis = "..";
            }
        }
        Some(f)
    }

    fn chain(&self, k: Kind) -> &[usize] {
        match k {
            Kind::Px => &self.chain_px,
            Kind::Jp => &self.chain_jp,
            Kind::Num => &self.chain_num,
            Kind::Geist => &self.chain_geist,
        }
    }

    fn scale(font: &FontRef<'static>, em: f32) -> PxScale {
        let upem = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(em * font.height_unscaled() / upem)
    }

    /// размер кегля для вида: Monocraft чёток, когда его пиксель — целый
    fn em(&self, face: Face) -> f32 {
        if face == PX {
            self.ui_size as f32
        } else {
            face.px as f32
        }
    }

    /// Не меняем явные размеры заголовков и часов. Метрики и растры
    /// обычного текста зависят от одного и того же кегля.
    pub fn set_ui_size(&mut self, size: u16) {
        if size != self.ui_size {
            self.ui_size = size;
            self.cache.retain(|(face, _, _), _| *face != PX);
            if let Some(bytes) = &mut self.widget_bytes {
                *bytes = self.cache.values().map(|g| Self::glyph_bytes(g.as_ref())).sum();
            }
            self.adv_cache.retain(|(face, _), _| *face != PX);
            self.digit_boxes.remove(&PX);
        }
    }

    fn primary(&self, face: Face) -> Option<&Src> {
        self.chain(face.kind).first().map(|&i| &self.srcs[i])
    }

    pub fn ascent(&self, face: Face) -> i32 {
        match self.primary(face) {
            Some(src) => src
                .font
                .as_scaled(Self::scale(&src.font, self.em(face) * src.k))
                .ascent()
                .round() as i32,
            None => face.px as i32,
        }
    }
    pub fn line(&self, face: Face) -> i32 {
        match self.primary(face) {
            Some(src) => {
                let s = src
                    .font
                    .as_scaled(Self::scale(&src.font, self.em(face) * src.k));
                (s.ascent() - s.descent()).round() as i32
            }
            None => face.px as i32 + 4,
        }
    }

    fn pick(&self, face: Face, ch: char) -> Option<(usize, GlyphId)> {
        for &i in self.chain(face.kind) {
            let g = self.srcs[i].font.glyph_id(ch);
            if g.0 != 0 {
                return Some((i, g));
            }
        }
        None
    }

    pub fn advance(&mut self, face: Face, ch: char) -> i32 {
        if let Some(a) = self.adv_cache.get(&(face, ch)) {
            return *a;
        }
        // Ограничиваем и кеш измерений: поиск и длинные тексты могут измерить
        // намного больше символов, чем дойдёт до растеризации.
        if self.adv_cache.len() >= if self.widget_bytes.is_some() { 2048 } else { 12000 } {
            self.adv_cache.clear();
        }
        // невидимые части эмодзи: выбор вида (FE0F), склейка (200D), оттенки кожи — без места
        if matches!(ch as u32, 0xFE00..=0xFE0F | 0x200D | 0x200B | 0x1F3FB..=0x1F3FF) {
            self.adv_cache.insert((face, ch), 0);
            return 0;
        }
        let a = match self.pick(face, ch) {
            Some((i, g)) => {
                let src = &self.srcs[i];
                let own = src
                    .font
                    .as_scaled(Self::scale(&src.font, self.em(face) * src.k))
                    .h_advance(g);
                self.digit_cell(face, ch).unwrap_or(own).round() as i32
            }
            None => (face.px / 2) as i32,
        };
        self.adv_cache.insert((face, ch), a);
        a
    }

    /// Общий шаг цифр сглаженного шрифта — по самой широкой: во многих шрифтах «1» уже «8», и
    /// время с секундами дёргалось на каждой смене цифры. Пиксельные шрифты не трогаем.
    fn digit_cell(&self, face: Face, ch: char) -> Option<f32> {
        if !ch.is_ascii_digit() || self.pick(face, ch).is_none_or(|(i, _)| self.srcs[i].pixel) {
            return None;
        }
        ('0'..='9')
            .filter_map(|d| {
                let (i, g) = self.pick(face, d)?;
                let src = &self.srcs[i];
                let scale = Self::scale(&src.font, self.em(face) * src.k);
                Some(src.font.as_scaled(scale).h_advance(g))
            })
            .reduce(f32::max)
    }

    /// Общая рамка чернил всех цифр: (слева от пера, справа от пера, верх от базовой, низ).
    /// По ней ставятся меняющиеся числа, чтобы место не зависело от самих цифр.
    pub fn digit_box(&mut self, face: Face) -> Option<(i32, i32, i32, i32)> {
        if let Some(b) = self.digit_boxes.get(&face) {
            return *b;
        }
        let mut b: Option<(i32, i32, i32, i32)> = None;
        for ch in '0'..='9' {
            let Some(g) = self.glyph(face, ch) else {
                continue;
            };
            if g.w > 0 && g.h > 0 {
                let n = (g.left, g.left + g.w, g.top, g.top + g.h);
                b = Some(b.map_or(n, |b| {
                    (b.0.min(n.0), b.1.max(n.1), b.2.min(n.2), b.3.max(n.3))
                }));
            }
        }
        self.digit_boxes.insert(face, b);
        b
    }

    pub fn glyph(&mut self, face: Face, ch: char) -> Option<&Glyph> {
        self.glyph_at(face, ch, 120)
    }

    fn glyph_bytes(g: Option<&Glyph>) -> usize {
        128 + g.map_or(0, |g| g.cov.capacity() + g.rgba.capacity() * 4)
    }

    // Масштаб в единицах wp_fractional_scale. Шаг пера остаётся логическим.
    pub(crate) fn glyph_at(&mut self, face: Face, ch: char, scale: u16) -> Option<&Glyph> {
        let key = (face, ch, scale);
        if !self.cache.contains_key(&key) {
            let g = self.raster(face, ch, scale as f32 / 120.0);
            if let Some(bytes) = &mut self.widget_bytes {
                let added = Self::glyph_bytes(g.as_ref());
                if *bytes + added > 2 * 1024 * 1024 {
                    self.cache.clear();
                    *bytes = 0;
                }
                *bytes += added; // Один особенно крупный глиф всё равно нужен вызывающему.
            } else if self.cache.len() >= 6000 {
                // Не вытеснять только что запрошенный глиф до возврата его вызывающему.
                self.cache
                    .retain(|k, _| (k.1 as u32) < 0x500 && k.0 == PX && k.2 == 120);
            }
            self.cache.insert(key, g);
        }
        self.cache.get(&key).and_then(|g| g.as_ref())
    }

    fn raster(&mut self, face: Face, ch: char, density: f32) -> Option<Glyph> {
        let adv = self.advance(face, ch);
        if adv == 0 && matches!(ch as u32, 0xFE00..=0xFE0F | 0x200D | 0x200B | 0x1F3FB..=0x1F3FF) {
            return Some(Glyph {
                smooth: false,
                w: 0,
                h: 0,
                left: 0,
                top: 0,
                adv: 0,
                cov: vec![],
                rgba: vec![],
            });
        }
        let (i, gid) = match self.pick(face, ch) {
            Some(x) => x,
            None => {
                // нет нигде — пустой квадратик нужной ширины
                return Some(Glyph {
                    smooth: false,
                    w: 0,
                    h: 0,
                    left: 0,
                    top: 0,
                    adv,
                    cov: vec![],
                    rgba: vec![],
                });
            }
        };
        let src = &self.srcs[i];
        // векторный цветной глиф — раньше контура: у Segoe UI Emoji есть и чёрно-белый
        if let Some(g) = src.file.and_then(|f| Self::vector_glyph(f, gid, self.em(face), adv)) {
            return Some(g);
        }
        let scale = Self::scale(&src.font, self.em(face) * src.k * density);
        // цифра уже общего шага — по середине своей клетки
        let dx = self.digit_cell(face, ch).map_or(0.0, |cell| {
            (cell * density - src.font.as_scaled(scale).h_advance(gid)) / 2.0
        });
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(dx, 0.0));
        let Some(og) = src.font.outline_glyph(glyph) else {
            // контура нет: цветные эмодзи (Noto Color Emoji) хранят картинку PNG
            return Some(
                Self::color_glyph(&src.font, gid, self.em(face), adv).unwrap_or(Glyph {
                    smooth: false,
                    w: 0,
                    h: 0,
                    left: 0,
                    top: 0,
                    adv,
                    cov: vec![],
                    rgba: vec![],
                }),
            );
        };
        let b = og.px_bounds();
        let w = b.width().ceil() as i32;
        let h = b.height().ceil() as i32;
        let mut cov = vec![0u8; (w * h).max(0) as usize];
        let pixel = src.pixel;
        og.draw(|x, y, c| {
            let idx = (y as i32 * w + x as i32) as usize;
            if idx < cov.len() {
                cov[idx] = if pixel {
                    if c >= 0.5 {
                        255
                    } else {
                        0
                    }
                } else {
                    (c.clamp(0.0, 1.0) * 255.0) as u8
                };
            }
        });
        Some(Glyph {
            smooth: !pixel,
            w,
            h,
            left: b.min.x.round() as i32,
            top: b.min.y.round() as i32,
            adv,
            cov,
            rgba: vec![],
        })
    }

    /// эмодзи картинкой: PNG из шрифта, уменьшенный до кегля, на базовой линии как прописная
    fn color_glyph(font: &FontRef<'static>, gid: GlyphId, em: f32, adv: i32) -> Option<Glyph> {
        let img = font.glyph_raster_image2(gid, em.ceil() as u16)?;
        if !matches!(img.format, ab_glyph::GlyphImageFormat::Png) {
            return None;
        }
        let src = image::load_from_memory_with_format(img.data, image::ImageFormat::Png)
            .ok()?
            .to_rgba8();
        let side = (em * 0.95).round().max(1.0) as u32;
        let k = side as f32 / src.height().max(1) as f32;
        let w = ((src.width() as f32 * k).round() as u32).max(1);
        let small = image::imageops::resize(&src, w, side, image::imageops::FilterType::Triangle);
        let rgba = small
            .pixels()
            .map(|p| {
                let a = p[3] as u32;
                let m = |c: u8| c as u32 * a / 255;
                a << 24 | m(p[0]) << 16 | m(p[1]) << 8 | m(p[2])
            })
            .collect();
        Some(Self::picture(w, side, adv, rgba))
    }

    /// эмодзи слоями контуров (COLR): того же размера и на том же месте, что картинкой
    fn vector_glyph((data, idx): (&[u8], u32), gid: GlyphId, em: f32, adv: i32) -> Option<Glyph> {
        let side = (em * 0.95).round().max(1.0) as u32;
        let (w, rgba) = crate::color::render(data, idx, gid.0, side)?;
        Some(Self::picture(w, side, adv, rgba))
    }

    fn picture(w: u32, side: u32, adv: i32, rgba: Vec<u32>) -> Glyph {
        Glyph {
            smooth: false,
            w: w as i32,
            h: side as i32,
            left: 0,
            // низ картинки — чуть ниже базовой линии, как у эмодзи в обычном тексте
            top: -((side as f32 * 0.84).round() as i32),
            adv: adv.max(w as i32 + 1),
            cov: vec![],
            rgba,
        }
    }

    pub fn width(&mut self, face: Face, s: &str) -> i32 {
        s.chars()
            .filter(|c| *c != '\n')
            .map(|c| self.advance(face, c))
            .sum()
    }

    /// где в строке нарисованное: отступ первой точки от пера и ширина до последней: «1» уже
    /// остальных цифр, и по шагу «11» уезжает влево
    ///
    /// У сглаженных шрифтов и у времени («12:41») вместо самой цифры берётся общая рамка цифр:
    /// строка по центру не ездит при их смене.
    pub fn ink(&mut self, face: Face, s: &str) -> Option<(i32, i32)> {
        let smooth = self.digit_cell(face, '0').is_some();
        self.ink_with(face, s, smooth || s.contains(':'))
    }

    /// `ink` для меняющихся чисел в любом шрифте: цифры — всегда по общей рамке
    pub fn ink_steady(&mut self, face: Face, s: &str) -> Option<(i32, i32)> {
        self.ink_with(face, s, true)
    }

    fn ink_with(&mut self, face: Face, s: &str, steady: bool) -> Option<(i32, i32)> {
        let digits = if steady && s.contains(|c: char| c.is_ascii_digit()) {
            self.digit_box(face)
        } else {
            None
        };
        let (mut pen, mut lo, mut hi) = (0, i32::MAX, i32::MIN);
        for ch in s.chars().filter(|c| *c != '\n') {
            let (left, w, adv) = match self.glyph(face, ch) {
                Some(g) => (g.left, g.w, g.adv),
                None => (0, 0, self.advance(face, ch)),
            };
            let (left, w) = match digits {
                Some((l, r, ..)) if ch.is_ascii_digit() => (l, r - l),
                _ => (left, w),
            };
            if w > 0 {
                lo = lo.min(pen + left);
                hi = hi.max(pen + left + w);
            }
            pen += adv;
        }
        // then_some посчитал бы hi - lo и у строки без точек (MIN - MAX)
        if lo < hi {
            Some((lo, hi - lo))
        } else {
            None
        }
    }

    /// строка, урезанная до max px с многоточием; влезает — как есть
    pub fn elide(&mut self, face: Face, s: &str, max: i32) -> String {
        if self.width(face, s) <= max {
            return s.to_string();
        }
        let e = self.ellipsis;
        let ew = self.width(face, e);
        let mut w = 0;
        let mut out = String::new();
        for ch in s.chars() {
            let a = self.advance(face, ch);
            if w + a + ew > max {
                break;
            }
            w += a;
            out.push(ch);
        }
        out.push_str(e);
        out
    }

    pub fn wrap(&mut self, face: Face, s: &str, max: i32, max_lines: usize) -> Vec<String> {
        let mut lines: Vec<String> = vec![];
        let space = self.advance(face, ' ');
        'outer: for para in s.split('\n') {
            let mut cur = String::new();
            let mut cw = 0;
            for word in para.split(' ') {
                let ww = self.width(face, word);
                if cw > 0 && cw + space + ww > max {
                    lines.push(std::mem::take(&mut cur));
                    cw = 0;
                    if lines.len() >= max_lines {
                        break 'outer;
                    }
                }
                if ww > max {
                    // длинное слово режем по буквам
                    for ch in word.chars() {
                        let a = self.advance(face, ch);
                        if cw + a > max && cw > 0 {
                            lines.push(std::mem::take(&mut cur));
                            cw = 0;
                            if lines.len() >= max_lines {
                                break 'outer;
                            }
                        }
                        cur.push(ch);
                        cw += a;
                    }
                    continue;
                }
                if cw > 0 {
                    cur.push(' ');
                    cw += space;
                }
                cur.push_str(word);
                cw += ww;
            }
            lines.push(cur);
            if lines.len() >= max_lines {
                break;
            }
        }
        if lines.len() >= max_lines {
            // последняя строка — с многоточием, если текст не влез
            let total: usize = lines.iter().map(|l| l.chars().count()).sum();
            if total + lines.len() < s.chars().count() {
                let last = lines.pop().unwrap_or_default();
                let el = self.elide(face, &(last + " "), max);
                lines.push(el);
            }
        }
        lines
    }

    pub fn wrap_height(&mut self, face: Face, s: &str, max: i32, max_lines: usize) -> i32 {
        self.wrap(face, s, max, max_lines).len() as i32 * (self.line(face) + 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_size_updates_layout_and_rasters_together() {
        let mut f = Fonts::new();
        let large = f.line(PX24);
        let original = f.width(PX, "настройки");
        let adv = f.glyph(PX, 'Ш').unwrap().adv;
        f.set_ui_size(20);
        assert!(f.width(PX, "настройки") > original);
        assert!(f.glyph(PX, 'Ш').unwrap().adv > adv);
        assert_eq!(f.line(PX24), large);
        f.set_ui_size(16);
        assert_eq!(f.width(PX, "настройки"), original);
    }

    #[test]
    fn fractional_text_respects_clip_and_paint_order() {
        use crate::gfx::{upscale, Canvas, C, R};
        // Используем контур встроенного шрифта, не требуем системных шрифтов в CI.
        let mut f = Fonts::new();
        let primary = f.chain_px[0];
        f.srcs[primary].pixel = false;
        f.srcs[primary].k = 0.93;
        let mut buf = vec![0; 100 * 40];
        let mut cv = Canvas::new(&mut buf, 100, 40);
        cv.text_layer.enabled = true;
        cv.oy = 2;
        cv.push_clip(R::new(10, 0, 60, 35));
        let w = cv.text(&mut f, PX, 0, 4, "тест 12345678", C::hex(0xffffff));
        assert_eq!(w, f.width(PX, "тест 12345678"));
        cv.pop_clip();
        let cover = C::hex(0x005577);
        cv.fill(R::new(30, 0, 12, 38), cover);
        let layer = cv.text_layer;
        let mut old = vec![0; 145 * 58];
        upscale(&buf, 100, 40, &mut old, 145, 58);
        let mut dst = vec![0; old.len()];
        layer.render(&mut f, &mut buf, (100, 40), &mut dst, (145, 58));
        assert_ne!(old, dst);
        for (i, pixel) in dst.iter().enumerate() {
            let x = (i % 145) * 100 / 145;
            if !(10..70).contains(&x) {
                assert_eq!(*pixel, 0);
            } else if (30..42).contains(&x) && i / 145 >= 3 {
                assert_eq!(*pixel, cover.premul());
            }
        }
    }

    #[test]
    fn changing_digits_never_move_the_text() {
        for family in ["", "sans-serif", "serif"] {
            let mut f = Fonts::with(family);
            for face in [PX, PX24, px(96)] {
                let (w, ink) = (f.width(face, "00:00:00"), f.ink(face, "00:00:00"));
                for d in '0'..='9' {
                    let s = "00:00:00".replace('0', &d.to_string());
                    assert_eq!(f.width(face, &s), w, "{family} {s}");
                    assert_eq!(f.ink(face, &s), ink, "{family} {s}");
                    let two = format!("0{d}");
                    assert_eq!(f.ink_steady(face, &two), f.ink_steady(face, "00"));
                }
            }
        }
    }

    #[test]
    fn ink_skips_trailing_column_and_narrow_one() {
        let mut f = Fonts::new();
        // цифры стоят в клетках одной ширины, а рамка — по нарисованному, без пустых краёв
        let w = f.width(PX, "11");
        assert_eq!(w, f.width(PX, "88"));
        let (lo, ink) = f.ink(PX, "11").unwrap();
        assert!(lo >= 0 && ink > 0 && lo + ink <= w + 1, "{lo} {ink} {w}");
        assert_eq!(f.ink(PX, " "), None);
    }
}
