// Обои: своя картинка или пиксельные из палитры (generate: свечение акцента дизерингом). Своя
// готовится в нити — декод, обрезка или вписывание под экран, клетки, окраска в палитру,
// затемнение — и приходит в Msg::Wall уже готовой: экран рисует её без пересчёта. Здесь же
// вкладка «обои».

use crate::app::{App, Msg, SKind, State};
use crate::config::Settings;
use crate::font::PX;
use crate::gfx::{BoxStyle, Img, C, R};
use crate::settings::{num_btn, opt_btn, title};
use crate::theme::Theme;
use crate::ui::{Act, Cur, Tone, Ui};
use image::RgbaImage;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

/// Готовая картинка отдельного выхода. Как и главные обои, позже ужимается до превью.
pub struct ExtraWall {
    key: String,
    job: u64,
    image: Option<Rc<Img>>,
    parked: bool,
    loading: bool,
    at: Instant,
}

/// Смена набора обоев из IPC за одно изменение настроек.
#[derive(serde::Deserialize)]
pub struct WallSet {
    pub primary: String,
    pub paths: BTreeMap<String, String>,
}

pub fn valid_output(out: &str) -> bool {
    !out.is_empty() && out.len() <= 128
        && !out.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn image_path(p: &str) -> Option<String> {
    let p = hikari_px::paths::expand(p);
    // Рабочие папки клиента и шелла могут различаться.
    if !p.is_absolute() {
        return None;
    }
    let p = std::fs::canonicalize(p).ok()?;
    (p.is_file() && decodable(&p)).then(|| p.to_string_lossy().into_owned())
}

pub fn parse_wall_set(txt: &str) -> Option<WallSet> {
    let mut s: WallSet = serde_json::from_str(txt.trim()).ok()?;
    if !valid_output(&s.primary) || !s.paths.contains_key(&s.primary)
        || s.paths.keys().any(|out| !valid_output(out)) {
        return None;
    }
    for p in s.paths.values_mut() {
        if !p.is_empty() {
            *p = image_path(p)?;
        }
    }
    Some(s)
}

/// Без пути — вернуть общие обои, --palette — свои пиксельные.
pub fn parse_wall_output(txt: &str) -> Option<(String, Option<String>)> {
    let txt = txt.trim();
    let (out, path) = txt.split_once(char::is_whitespace).unwrap_or((txt, ""));
    if !valid_output(out) {
        return None;
    }
    let path = match path.trim() {
        "" => None,
        "--palette" => Some(String::new()),
        p => Some(image_path(p)?),
    };
    Some((out.to_string(), path))
}

/// Пустой ключ не является выходом: это общие обои.
pub fn source_on(s: &Settings, out: &str) -> Option<PathBuf> {
    match s.wall_outputs.get(out) {
        Some(p) if p.trim().is_empty() => None,
        Some(p) => Some(hikari_px::paths::expand(p.trim())),
        None => own(s),
    }
}

/// У другого изображения своя геометрия; маска главного сюда не переносится.
pub fn shared_image(st: &State, out: &str) -> bool {
    !st.wall_extra.contains_key(out)
}

/// Используется для обоев, блокировки и контраста виджетов.
pub fn image_on<'a>(st: &'a State, out: &str) -> Option<&'a Img> {
    st.wall_extra.get(out)
        .and_then(|e| e.image.as_deref())
        .or(st.wall.as_deref())
}

fn edit_source(st: &State) -> Option<PathBuf> {
    source_on(&st.set, &st.wall_edit_out)
}

fn preview(st: &State) -> Option<&Img> {
    if !st.wall_edit_out.is_empty() {
        return image_on(st, &st.wall_edit_out);
    }
    // Общие обои могут не быть показаны ни на одном подключённом экране.
    if source(st) == own(&st.set) {
        return st.wall.as_deref();
    }
    st.wall_output_names.iter()
        .find(|out| source_on(&st.set, out) == own(&st.set))
        .and_then(|out| st.wall_extra.get(out))
        .and_then(|e| e.image.as_deref())
}

pub const FITS: &[(&str, &str)] = &[("fill", "заполнить"), ("fit", "вписать")];
pub const TONES: &[(&str, &str)] = &[
    ("", "как есть"),
    ("tint", "оттенок акцента"),
    ("palette", "тона палитры"),
];
const BAYER4: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/// размер клетки в пикселях экрана для wallPixel 1..8
pub fn cell(p: i32) -> u32 {
    [1, 2, 3, 4, 6, 8, 12, 16][(p.clamp(1, 8) - 1) as usize]
}

/// картинки, которые шелл декодирует сам: обои, выбор обоев
pub const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp"];

pub fn decodable(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| IMAGES.contains(&e.to_string_lossy().to_ascii_lowercase().as_str()))
}

/// «как обложка»: наибольший кусок из середины картинки sw×sh с пропорциями tw×th — x, y, ширина, высота
pub fn cover_rect(sw: u32, sh: u32, tw: u32, th: u32) -> (u32, u32, u32, u32) {
    let (cw, ch) = if sw as u64 * th as u64 > sh as u64 * tw as u64 {
        ((sh as u64 * tw as u64 / th as u64) as u32, sh)
    } else {
        (sw, (sw as u64 * th as u64 / tw as u64) as u32)
    };
    let (cw, ch) = (cw.clamp(1, sw.max(1)), ch.clamp(1, sh.max(1)));
    ((sw - cw.min(sw)) / 2, (sh - ch.min(sh)) / 2, cw, ch)
}

/// своя картинка (с раскрытым ~) или None — пиксельные из палитры
pub fn own(s: &Settings) -> Option<PathBuf> {
    let p = s.wallpaper.trim();
    if p.is_empty() {
        return None;
    }
    Some(hikari_px::paths::expand(p))
}

/// что рисовать: своя картинка или None — пиксельные из палитры
pub fn source(st: &State) -> Option<PathBuf> {
    source_on(&st.set, &st.wall_main_out)
}

/// акцент берётся из картинки: «палитра из обоев»
fn accent_from_image(s: &Settings) -> bool {
    s.wall_accent
}

/// пиксельные обои в четверть экрана (шелл растягивает их ×4 без сглаживания): свечение акцента
/// из правого нижнего угла и слабее из левого верхнего, ступенями по Байеру; редкая точечная сетка
pub fn generate(bg: C, accent: C, dot: C, light: bool) -> RgbaImage {
    let (w, h) = (480u32, 270u32);
    let (levels, peak) = (7.0f32, if light { 0.3 } else { 0.2 });
    let diag = ((w * w + h * h) as f32).sqrt();
    let (r1, r2) = (diag * 0.75, diag * 0.45);
    let ch = |c: C| {
        [
            ((c.0 >> 16) & 255) as f32,
            ((c.0 >> 8) & 255) as f32,
            (c.0 & 255) as f32,
        ]
    };
    let (b, a, d) = (ch(bg), ch(accent), ch(dot));
    RgbaImage::from_fn(w, h, |x, y| {
        let (xf, yf) = (x as f32, y as f32);
        let ga = (1.0 - ((w as f32 - xf).powi(2) + (h as f32 - yf).powi(2)).sqrt() / r1).max(0.0);
        let gb = (1.0 - (xf * xf + yf * yf).sqrt() / r2).max(0.0);
        let g = ga * ga + gb * gb * 0.4;
        let q = (g * levels + BAYER4[((y & 3) * 4 + (x & 3)) as usize] as f32 / 16.0).floor()
            / levels
            * peak;
        let mut c = [0.0f32; 3];
        for i in 0..3 {
            c[i] = b[i] + (a[i] - b[i]) * q;
            if x % 10 == 5 && y % 10 == 5 {
                c[i] += (d[i] - c[i]) * 0.6;
            }
        }
        image::Rgba([
            c[0].round() as u8,
            c[1].round() as u8,
            c[2].round() as u8,
            255,
        ])
    })
}

fn name_of(list: &[(&str, &'static str)], id: &str) -> &'static str {
    list.iter()
        .find(|x| x.0 == id)
        .map(|x| x.1)
        .unwrap_or(list[0].1)
}

/// всё, от чего зависит готовая картинка; одинаковый ключ — пересчитывать нечего
pub struct Job {
    path: PathBuf,
    own: bool,
    w: u32,
    h: u32,
    cell: u32,
    fit: bool,
    tone: String,
    dim: f32,
    accent: bool,
    /// тона палитры от фона к тексту
    ramp: [u32; 6],
    /// точки сетки пиксельных обоев и светлая ли тема
    border: u32,
    light: bool,
}

impl Job {
    /// src — картинка (wall::source) или None: пиксельные из палитры
    pub fn new(s: &Settings, t: &Theme, w: i32, h: i32, src: Option<PathBuf>) -> Job {
        let own = src;
        Job {
            own: own.is_some(),
            path: own.unwrap_or_default(),
            w: w.max(1) as u32,
            h: h.max(1) as u32,
            cell: cell(s.wall_pixel),
            fit: s.wall_fit == "fit",
            tone: s.wall_tone.clone(),
            dim: s.wall_dim.clamp(0.0, 0.8),
            accent: accent_from_image(s),
            ramp: [t.bg.0, t.dim.0, t.blood.0, t.red.0, t.ember.0, t.text.0],
            border: t.border.0,
            light: t.light,
        }
    }

    pub fn key(&self) -> String {
        let m = std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok();
        // цвета темы — в ключе, только когда они меняют картинку: свои обои «как есть», без
        // затемнения и полей от темы не зависят. Иначе новый акцент из этих же обоев запускал бы их
        // подготовку заново, и смена обоев обрывалась на середине
        let themed = !self.own || !self.tone.is_empty() || self.dim > 0.0 || self.fit;
        let theme = if themed {
            format!("{:x?}|{:x}|{}", self.ramp, self.border, self.light)
        } else {
            String::new()
        };
        // и «палитра из обоев»: включили её на той же картинке — акцент надо вычислить заново
        format!(
            "{:?}|{m:?}|{}|{}x{}|{}|{}|{}|{}|{}|{theme}",
            self.path,
            self.own,
            self.w,
            self.h,
            self.cell,
            self.fit,
            self.tone,
            self.dim,
            self.accent
        )
    }
}

/// Подготовка без отмены — для тестов; выходы шелла готовят рабочие потоки с отменой.
#[cfg(test)]
fn prepare_image(j: &Job, colors: bool) -> (Option<Img>, Vec<u32>) {
    let source = stable_palette_source(j);
    prepare_from(j, source.as_deref().unwrap_or(&j.path), &|| true, colors).unwrap_or((None, vec![]))
}

/// Внешний None — запрос отменён; (None, []) — актуальный файл не удалось прочитать.
fn prepare_from(
    j: &Job,
    source: &Path,
    current: &impl Fn() -> bool,
    colors: bool,
) -> Option<(Option<Img>, Vec<u32>)> {
    if !current() {
        return None;
    }
    // Большие фото при декодировании занимают много памяти: готовим выходы по одному.
    static DECODE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = DECODE.lock().unwrap_or_else(|e| e.into_inner());
    // Пока ждали очереди, могли выбрать другие обои: устаревшее не декодируем.
    if !current() {
        return None;
    }
    let bg = C(j.ramp[0]);
    if !j.own {
        // сгенерированные уже в палитре и в четверть экрана: только затемнение
        let mut i = generate(bg, C(j.ramp[3]), C(j.border), j.light);
        if !dim_while(&mut i, bg, j.dim, current) {
            return None;
        }
        let img = crate::icons::from_rgba(&i);
        return current().then(|| (Some(img), vec![]));
    }
    let src = if source == j.path.as_path() {
        image::open(source)
    } else {
        // Расширение ссылки могло задавать формат файла: не теряем его при нормализации пути.
        image::ImageFormat::from_path(&j.path).and_then(|format| {
            let mut reader = image::ImageReader::open(source)?;
            reader.set_format(format);
            reader.decode()
        })
    };
    // Декодер работает синхронно: устаревший результат бросаем сразу после его возврата.
    if !current() {
        return None;
    }
    let Ok(src) = src else {
        return Some((None, vec![]));
    };
    let src = src.into_rgba8();
    if !current() {
        return None;
    }
    // цвета нужны и без «палитры из обоев»: вкладка цвета показывает их образцами
    let accent = if colors {
        candidates(&image::imageops::thumbnail(&src, 64, 64))
    } else {
        vec![]
    };
    if !current() {
        return None;
    }
    let (sw, sh) = src.dimensions();
    let (tw, th) = ((j.w / j.cell).max(1), (j.h / j.cell).max(1));
    let filt = image::imageops::FilterType::Triangle;
    let mut out = if j.fit {
        let k = (tw as f32 / sw as f32).min(th as f32 / sh as f32);
        let (rw, rh) = (
            ((sw as f32 * k).round() as u32).clamp(1, tw),
            ((sh as f32 * k).round() as u32).clamp(1, th),
        );
        let mut pic = image::imageops::resize(&src, rw, rh, filt);
        drop(src);
        if !tone_while(&mut pic, &j.tone, j.ramp, current) {
            return None;
        }
        let (r, g, b) = bg.rgbf();
        let mut o = RgbaImage::from_pixel(
            tw,
            th,
            image::Rgba([(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, 255]),
        );
        if !current() {
            return None;
        }
        image::imageops::overlay(&mut o, &pic, ((tw - rw) / 2) as i64, ((th - rh) / 2) as i64);
        o
    } else {
        // «как обложка»: вырезать из середины кусок с пропорциями экрана
        let (cx, cy, cw, ch) = cover_rect(sw, sh, tw, th);
        let crop = image::imageops::crop_imm(&src, cx, cy, cw, ch);
        let mut o = image::imageops::resize(&*crop, tw, th, filt);
        drop(src);
        if !tone_while(&mut o, &j.tone, j.ramp, current) {
            return None;
        }
        o
    };
    if !dim_while(&mut out, bg, j.dim, current) {
        return None;
    }
    let img = crate::icons::from_rgba(&out);
    current().then_some((Some(img), accent))
}

fn lum(p: &image::Rgba<u8>) -> f32 {
    (0.299 * p.0[0] as f32 + 0.587 * p.0[1] as f32 + 0.114 * p.0[2] as f32) / 255.0
}

pub(crate) fn tone_image(i: &mut RgbaImage, mode: &str, ramp: [u32;6]) {
    tone_while(i, mode, ramp, &|| true);
}

/// Проверка партии пикселей, а не каждого в отдельности.
const CANCEL_CHECK_PIXELS: usize = 8192;

/// окраска: яркость картинки → тона палитры (растянутая между 2-м и 98-м процентилем)
fn tone_while(
    i: &mut RgbaImage,
    mode: &str,
    ramp: [u32; 6],
    current: &impl Fn() -> bool,
) -> bool {
    if mode != "tint" && mode != "palette" {
        return current();
    }
    let mut hist = [0u32; 256];
    for (k, p) in i.pixels().enumerate() {
        if k % CANCEL_CHECK_PIXELS == 0 && !current() {
            return false;
        }
        hist[(lum(p) * 255.0) as usize] += 1;
    }
    let n = i.width() * i.height();
    let at = |q: f32| {
        let (mut acc, lim) = (0, (n as f32 * q) as u32);
        hist.iter()
            .position(|c| {
                acc += c;
                acc > lim
            })
            .unwrap_or(0) as f32
            / 255.0
    };
    let (lo, hi) = (at(0.02), at(0.98));
    let span = (hi - lo).max(0.1);
    let r = ramp.map(C);
    let w = i.width();
    for (k, p) in i.pixels_mut().enumerate() {
        if k % CANCEL_CHECK_PIXELS == 0 && !current() {
            return false;
        }
        let l = ((lum(p) - lo) / span).clamp(0.0, 1.0);
        let c = if mode == "palette" {
            // клетка = пиксель картинки: байеровский дизеринг между соседними тонами
            let (x, y) = (k as u32 % w, k as u32 / w);
            let d = BAYER4[((y & 3) * 4 + (x & 3)) as usize] as f32 / 16.0 - 0.47;
            r[(l * 5.0 + d).round().clamp(0.0, 5.0) as usize]
        } else if l < 0.6 {
            r[0].lerp(r[3], l / 0.6)
        } else {
            r[3].lerp(r[5], (l - 0.6) / 0.4)
        };
        let (cr, cg, cb) = c.rgbf();
        p.0 = [
            (cr * 255.0) as u8,
            (cg * 255.0) as u8,
            (cb * 255.0) as u8,
            255,
        ];
    }
    current()
}

fn dim_while(i: &mut RgbaImage, bg: C, k: f32, current: &impl Fn() -> bool) -> bool {
    if k <= 0.0 {
        return current();
    }
    let (r, g, b) = bg.rgbf();
    let to = [r * 255.0, g * 255.0, b * 255.0];
    for (i, p) in i.pixels_mut().enumerate() {
        if i % CANCEL_CHECK_PIXELS == 0 && !current() {
            return false;
        }
        for c in 0..3 {
            p.0[c] = (p.0[c] as f32 + (to[c] - p.0[c] as f32) * k).round() as u8;
        }
    }
    current()
}

/// серый акцент для бесцветных обоев: читается на тёмных панелях, без оттенка
const GREY: u32 = 0xb4b4b4;

/// корзины по 15° оттенка: вес и взвешенная сумма цвета. Пиксель голосует, если он не темнее
/// min_v и не серее min_s; вес — насыщенность² × яркость (яркость — от самой светлой точки
/// картинки, чтобы тёмные обои голосовали наравне со светлыми). Второе — сколько пикселей цветные
fn hue_bins(i: &RgbaImage, min_v: f32, min_s: f32, top_v: f32) -> ([(f32, [f32; 3]); 24], usize) {
    let mut bins = [(0f32, [0f32; 3]); 24];
    let mut coloured = 0;
    for p in i.pixels() {
        let [r, g, b] = [
            p.0[0] as f32 / 255.0,
            p.0[1] as f32 / 255.0,
            p.0[2] as f32 / 255.0,
        ];
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let s = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        if mx < min_v || s < min_s {
            continue;
        }
        coloured += 1;
        let h = hue(r, g, b, mx, mn);
        let wt = s * s * (mx / top_v.max(1e-3)).min(1.0);
        let bin = &mut bins[((h / 15.0) as usize).min(23)];
        bin.0 += wt;
        for (c, v) in bin.1.iter_mut().zip([r, g, b]) {
            *c += v * wt;
        }
    }
    (bins, coloured)
}

/// цвета картинки по весу, до 5: тона среди насыщенных пикселей, каждый доведён до яркости, на
/// которой акцент читается на тёмных панелях. Первый — главный. Тёмные обои (красный узор по
/// чёрному) — второй проход с низким порогом яркости; цвета нет вовсе — серый; цвета мало — серый
/// последним вариантом
fn candidates(i: &RgbaImage) -> Vec<u32> {
    let n = (i.width() * i.height()).max(1) as usize;
    let top_v = i
        .pixels()
        .map(|p| p.0[0].max(p.0[1]).max(p.0[2]))
        .max()
        .unwrap_or(0) as f32
        / 255.0;
    // обычный проход: тёмное и серое не голосует
    let (mut bins, mut coloured) = hue_bins(i, 0.15, 0.2, 1.0);
    // цветных почти нет — тёмные обои: голосует всё, что не чёрное и заметно окрашено
    if coloured * 100 < n {
        (bins, coloured) = hue_bins(i, 0.03, 0.3, top_v);
    }
    if coloured * 100 < n {
        return vec![GREY];
    }
    // соседние корзины вместе: тон на границе не делится пополам
    let mut order: Vec<(usize, f32)> = (0..24)
        .map(|k| {
            (
                k,
                bins[(k + 23) % 24].0 * 0.5 + bins[k].0 + bins[(k + 1) % 24].0 * 0.5,
            )
        })
        .collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = order[0].1;
    // картинка в основном серая — серый тоже вариант, последним
    let grey = coloured * 4 < n;
    let room = if grey { 4 } else { 5 };
    let mut taken: Vec<usize> = vec![];
    let mut out = vec![];
    for (k, wt) in order {
        if out.len() == room || wt < top * 0.04 {
            break;
        }
        // соседка уже взятой — тот же тон, не новый кандидат
        if bins[k].0 <= 0.0
            || taken
                .iter()
                .any(|&t| (k + 24 - t) % 24 <= 1 || (t + 24 - k) % 24 <= 1)
        {
            continue;
        }
        taken.push(k);
        let sum = bins[k];
        let [r, g, b] = sum.1.map(|v| v / sum.0);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let h = hue(r, g, b, mx, mn);
        let s = ((mx - mn) / mx.max(1e-3)).clamp(0.55, 0.9);
        let v = mx.clamp(0.7, 0.92);
        out.push(hsv(h, s, v));
    }
    if grey || out.is_empty() {
        out.push(GREY);
    }
    out
}

/// второй акцент к выбранному кандидату: самый весомый из далёких по тону (от 60°); таких нет —
/// None, тема возьмёт противоположный
pub fn second(cands: &[u32], pick: usize) -> Option<u32> {
    let h = |c: u32| {
        let [r, g, b] = [
            ((c >> 16) & 255) as f32 / 255.0,
            ((c >> 8) & 255) as f32 / 255.0,
            (c & 255) as f32 / 255.0,
        ];
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        hue(r, g, b, mx, mn)
    };
    let base = h(*cands.get(pick)?);
    cands
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != pick)
        .map(|(_, c)| *c)
        .find(|c| {
            let d = (h(*c) - base).abs();
            d.min(360.0 - d) >= 60.0
        })
}

pub(crate) fn hue(r: f32, g: f32, b: f32, mx: f32, mn: f32) -> f32 {
    let d = (mx - mn).max(1e-6);
    let h = if mx == r {
        (g - b) / d
    } else if mx == g {
        2.0 + (b - r) / d
    } else {
        4.0 + (r - g) / d
    };
    (h * 60.0).rem_euclid(360.0)
}

pub(crate) fn hsv(h: f32, s: f32, v: f32) -> u32 {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    C::from_f(r + v - c, g + v - c, b + v - c).0 & 0xffffff
}

/// длинная сторона копии обоев, что остаётся в памяти (wall_park)
const PARK: i32 = 640;

/// уменьшение в целое число раз средним по квадрату k×k
fn shrink(img: &Img, max: i32) -> Img {
    if img.w <= 0 || img.h <= 0 || img.px.len() < (img.w * img.h) as usize {
        return Img {
            w: 1,
            h: 1,
            px: vec![0xff00_0000],
        };
    }
    let k = ((img.w.max(img.h) + max - 1) / max).max(1);
    // по узкой стороне квадрат не шире самой картинки (полоса 4000×3 не выйдет за буфер)
    let (kx, ky) = (k.min(img.w), k.min(img.h));
    let (w, h) = (img.w / kx, img.h / ky);
    let n = (kx * ky) as u32;
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let [mut a, mut r, mut g, mut b] = [0u32; 4];
            for j in 0..ky {
                let row = ((y * ky + j) * img.w + x * kx) as usize;
                for &p in &img.px[row..row + kx as usize] {
                    a += p >> 24;
                    r += (p >> 16) & 255;
                    g += (p >> 8) & 255;
                    b += p & 255;
                }
            }
            px.push((a / n) << 24 | (r / n) << 16 | (g / n) << 8 | b / n);
        }
    }
    Img { w, h, px }
}

/// картинка в другом размере ближайшим соседом (прошлые обои для смены, если были уменьшены)
fn stretch(img: &Img, w: i32, h: i32) -> Img {
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let sy = ((y as i64 * img.h as i64) / h.max(1) as i64) as i32;
        let row = (sy.min(img.h - 1) * img.w) as usize;
        for x in 0..w {
            let sx = ((x as i64 * img.w as i64) / w.max(1) as i64) as usize;
            px.push(img.px[row + sx.min(img.w as usize - 1)]);
        }
    }
    Img { w, h, px }
}

/// обои на весь экран «как обложка» (картинка уже в пропорциях экрана — без обрезки)
pub fn cover(ui: &mut Ui, img: &Img, w: i32, h: i32) {
    hikari_px::face::cover(ui, img, w, h);
}

/// узоры смены обоев: ключ, подпись
pub const FADES: &[(&str, &str)] = &[
    ("dither", "дизеринг"),
    ("noise", "шум"),
    ("scan", "развёртка"),
    ("wipe", "диагональ"),
    ("blocks", "крупные блоки"),
    ("none", "сразу"),
];

/// шагов смены: клетки открываются ступенями, около 30 в секунду — длинная смена не дробится
/// на редкие кадры, короткая не меньше 12 ступеней
fn fade_steps(st: &State) -> i32 {
    ((fade_secs(st) * 30.0).round() as i32).clamp(12, 120)
}

/// сколько идёт смена обоев, с
pub fn fade_secs(st: &State) -> f32 {
    st.set.wall_fade_time.clamp(0.3, 4.0)
}

/// доля смены обоев 0..1 по времени; None — не идёт
pub fn fade_k(st: &State) -> Option<f32> {
    let t = st.wall_fade?;
    st.wall_prev.as_ref()?;
    Some((t.elapsed().as_secs_f32() / fade_secs(st)).min(1.0))
}

/// считать смену законченной (последний шаг), не рисуя её
pub fn finish_fade(st: &State) {
    st.wall_step.set(fade_steps(st));
}

/// смена закончилась: показан последний шаг
pub fn fade_done(st: &State) -> bool {
    st.wall_step.get() >= fade_steps(st)
}

fn hash(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^ (h >> 12)
}

/// порог клетки 0..256 по узору смены
fn threshold(style: &str, cx: i32, cy: i32, cols: i32, rows: i32) -> i32 {
    const BAYER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let b = BAYER[(cy & 3) as usize][(cx & 3) as usize];
    match style {
        "noise" => (hash(cx, cy) & 255) as i32,
        "scan" => {
            [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15][(cy & 15) as usize] * 16
                + (cx * 7 / cols.max(1)).min(15)
        }
        "wipe" => ((cx + cy) * 220 / (cols + rows).max(1)) + b * 2,
        _ => b * 16 + (hash(cx, cy) & 15) as i32,
    }
}

/// что сейчас на обоях: во время смены — новые, проступающие клетками сквозь старые, иначе просто
/// картинка. Тот же кадр берёт карточка панели управления
pub fn shown(st: &State) -> Option<std::rc::Rc<Img>> {
    let new = st.wall.clone()?;
    let (Some(k), Some(old)) = (fade_k(st), st.wall_prev.as_ref()) else {
        return Some(new);
    };
    if old.w != new.w || old.h != new.h || st.set.wall_fade == "none" {
        st.wall_step.set(fade_steps(st));
        return Some(new);
    }
    let steps = fade_steps(st);
    // по времени, но не больше шага за кадр: медленный кадр растягивает смену, а не выбрасывает ступени
    let step = ((k * steps as f32) as i32)
        .min(st.wall_step.get() + 1)
        .max(1);
    if step >= steps {
        st.wall_step.set(steps);
        return Some(new);
    }
    if let Some((s, img)) = st.wall_mix.borrow().as_ref() {
        if *s == step {
            return Some(img.clone());
        }
    }
    st.wall_step.set(step);
    // клетка — в точках экрана, а картинка обоев уменьшена в cell раз
    let big = if st.set.wall_fade == "blocks" { 4 } else { 1 };
    let cell = ((st.set.num("wall_fade_cell") * big) / cell(st.set.wall_pixel) as i32).max(1);
    let (cols, rows) = ((new.w + cell - 1) / cell, (new.h + cell - 1) / cell);
    let lvl = step * 256 / steps;
    let style = st.set.wall_fade.as_str();
    let mut px = Vec::with_capacity(new.px.len());
    // пороги — по ряду клеток один раз, дальше копирование кусками
    let mut show = vec![false; cols as usize];
    for y in 0..new.h {
        if y % cell == 0 {
            for (cx, v) in show.iter_mut().enumerate() {
                *v = threshold(style, cx as i32, y / cell, cols, rows) < lvl;
            }
        }
        let row = (y * new.w) as usize;
        for (cx, &v) in show.iter().enumerate() {
            let a = row + cx * cell as usize;
            let e = (a + cell as usize).min(row + new.w as usize);
            px.extend_from_slice(if v { &new.px[a..e] } else { &old.px[a..e] });
        }
    }
    let img = std::rc::Rc::new(Img {
        w: new.w,
        h: new.h,
        px,
    });
    *st.wall_mix.borrow_mut() = Some((step, img.clone()));
    Some(img)
}

/// Стартовый эффект живёт на поверхности, а не в задании декодера: готовый кадр может
/// прийти раньше configure одного из выходов или сильно позже первого пустого кадра.
#[derive(Clone, Copy, Default)]
pub enum StartupReveal {
    #[default]
    Off,
    Armed,
    Playing { at: Instant, duration_ms: f32 },
}

impl StartupReveal {
    pub fn pending(self) -> bool {
        !matches!(self, Self::Off)
    }

    fn frame(&mut self, set: &Settings, has_image: bool, replacing: bool) -> Option<f32> {
        // Если обычная смена началась до первого кадра, не накладываем на неё запуск.
        // Уже идущее проявление не обрываем: новая картинка сменится под той же маской.
        if (replacing && matches!(self, Self::Armed)) || (!set.anim() && has_image) {
            *self = Self::Off;
        }
        if !has_image {
            return None;
        }
        match *self {
            Self::Off => None,
            Self::Armed => {
                // Взять скорость при старте кадра: быстрый reload не откатывает уже
                // показанные клетки и не зацикливает анимацию с битым значением.
                *self = Self::Playing {
                    at: Instant::now(),
                    duration_ms: 600.0 * set.anim_speed.max(0.1).min(4.0),
                };
                Some(0.0)
            }
            Self::Playing { at, duration_ms } => {
                let (k, done) = crate::render::reveal_timed(at, false, duration_ms);
                if done {
                    *self = Self::Off;
                    None
                } else {
                    Some(k)
                }
            }
        }
    }
}

fn paint(ui: &mut Ui, w: i32, h: i32, img: Option<&Img>, start: Option<f32>) {
    let bg = ui.t.bg;
    ui.cv.fill(R::new(0, 0, w, h), bg);
    if let Some(img) = img.filter(|_| start != Some(0.0)) {
        cover(ui, img, w, h);
        if let Some(k) = start {
            // Узор из настроек шелла, как у панелей; под скрытыми клетками свой фон,
            // а не чужой слой. Видимые пиксели сохраняют исходную прозрачность PNG.
            ui.cv.dissolve_to(k, 4, bg);
        }
    }
}

pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32, startup: &mut StartupReveal) {
    if !st.animations() || st.flow_platform.pause_wallpaper {
        *startup = StartupReveal::Off;
    }
    if let Some(extra) = st.wall_extra.get(out) {
        // Своя картинка выхода: прежняя остаётся до готовности новой, до первой — общие.
        let img = extra.image.as_deref().or(st.wall.as_deref());
        let start = startup.frame(&st.set, img.is_some(), false);
        paint(ui, w, h, img, start);
        ui.anim |= start.is_some();
        return;
    }
    let img = shown(st);
    let fading = fade_k(st).is_some() && !fade_done(st);
    let start = startup.frame(&st.set, img.is_some(), fading);
    paint(ui, w, h, img.as_deref(), start);
    ui.anim |= start.is_some() || fading;
}

// ── вкладка «обои» ──────────────────────────────────────────────────────────
pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let half = (b.w - 20) / 2;
    let mut y = title(ui, b.x, b.y, b.w, "картинка");
    if !st.wall_output_names.is_empty() {
        let selected = if st.wall_edit_out.is_empty() {
            crate::i18n::tr("общие обои")
        } else {
            &st.wall_edit_out
        };
        opt_btn(ui, R::new(b.x, y, b.w, 26), "монитор", selected, Act::Drop("wall_target"));
        y += 34;
        if st.wall_output_names.len() > 1 || !s.wall_primary.is_empty() {
            let primary = if s.wall_primary.is_empty() {
                crate::i18n::tr("авто")
            } else {
                &s.wall_primary
            };
            opt_btn(ui, R::new(b.x, y, b.w, 26),
                "монитор палитры и часов", primary, Act::Drop("wall_primary"));
            y += 34;
        }
        if !st.wall_edit_out.is_empty() {
            ui.button(R::new(b.x, y, b.w, 26), "использовать общие обои", "",
                Tone::Plain, false, s.wall_outputs.contains_key(&st.wall_edit_out),
                Act::SWall("inherit"));
            y += 34;
        }
    }
    // превью в пропорциях экрана — то, что сейчас на рабочем столе
    let pv = R::new(b.x, y, 256, 144);
    ui.cv.pxbox(pv, &BoxStyle::new(t.code_bg, t.border));
    let inner = pv.inset(3);
    ui.cv.push_clip(inner);
    ui.cv.fill(inner, t.bg);
    if let Some(img) = preview(st) {
        let k = (inner.w as f32 / img.w as f32).max(inner.h as f32 / img.h as f32);
        let (dw, dh) = (
            (img.w as f32 * k).ceil() as i32,
            (img.h as f32 * k).ceil() as i32,
        );
        ui.cv.image_scaled(
            img,
            R::new(
                inner.x + (inner.w - dw) / 2,
                inner.y + (inner.h - dh) / 2,
                dw,
                dh,
            ),
            1.0,
        );
    }
    ui.cv.pop_clip();
    // щелчок по превью — выбрать картинку
    let hov = ui.hover(pv);
    if hov {
        ui.cv.outline(pv, t.red, 2);
        let band = R::new(inner.x, inner.bottom() - 20, inner.w, 20);
        ui.cv.fill(band, t.bg.alpha(0.8));
        ui.text_center(PX, band, "выбрать картинку", t.text);
    }
    ui.zone(pv, Act::SWall("pick"), Cur::Pointer);
    let (rx, rw) = (pv.right() + 16, b.right() - pv.right() - 16);
    let mut ry = y + 2;
    match edit_source(st) {
        Some(p) => {
            // имя файла — как есть, без перевода
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let f = &mut *ui.f;
            ui.cv.push_clip(R::new(rx, ry, rw, 20));
            ui.cv.text(f, PX, rx, ry, &name, t.text);
            ui.cv.pop_clip();
            ry += 20;
            let what = if p.is_file() {
                "своя картинка"
            } else {
                "файл не найден"
            };
            ui.text_in(
                PX,
                R::new(rx, ry, rw, 18),
                what,
                if p.is_file() { t.text_faint } else { t.warn },
            );
        }
        None => {
            ui.text_in(PX, R::new(rx, ry, rw, 20), "пиксельные из палитры", t.text);
            ry += 20;
            ui.text_in(
                PX,
                R::new(rx, ry, rw, 18),
                "рисуются заново при смене цвета",
                t.text_faint,
            );
        }
    }
    ry += 30;
    ui.button(
        R::new(rx, ry, rw, 28),
        "выбрать папку…",
        "folder",
        Tone::Primary,
        false,
        true,
        Act::SWall("dir"),
    );
    ry += 34;
    ui.button(
        R::new(rx, ry, rw, 28),
        "пиксельные из палитры",
        "image",
        Tone::Plain,
        false,
        edit_source(st).is_some(),
        Act::SWall("reset"),
    );
    ry += 34;
    let folder = if s.wall_dir.trim().is_empty() {
        crate::i18n::tr("папка обоев: ~/Pictures/Wallpapers или папка картинки").to_string()
    } else {
        crate::tf!("папка обоев: {}", "wallpaper folder: {}", s.wall_dir)
    };
    ui.cv
        .text_in(ui.f, PX, R::new(rx, ry, rw, 18), &folder, t.text_faint);
    y = pv.bottom() + 10;
    let focused = st.field_focus == Some("wall");
    ui.field(
        R::new(b.x, y, b.w - 130, 30),
        &st.wall_field,
        "или путь к файлу",
        focused,
        false,
        Act::SField("wall"),
    );
    ui.button(
        R::new(b.right() - 120, y + 2, 120, 26),
        "применить",
        "check",
        Tone::Primary,
        false,
        true,
        Act::SCycle("wall_apply"),
    );
    y += 44;
    y = title(ui, b.x, y, b.w, "как показывать");
    opt_btn(
        ui,
        R::new(b.x, y, half, 26),
        "подгонка",
        name_of(FITS, &s.wall_fit),
        Act::Drop("wall_fit"),
    );
    opt_btn(
        ui,
        R::new(b.x + half + 20, y, half, 26),
        "окраска",
        name_of(TONES, &s.wall_tone),
        Act::Drop("wall_tone"),
    );
    y += 38;
    let c = cell(s.wall_pixel);
    let ct = if c == 1 {
        crate::i18n::tr("как есть").to_string()
    } else {
        format!("{c} px")
    };
    ui.slider(
        R::new(b.x, y, half, 40),
        "пиксельные клетки",
        (s.wall_pixel as f32 - 1.0) / 7.0,
        &ct,
        7,
        Act::SSlider("wall_pixel", 1.0, 8.0, 7),
    );
    ui.slider(
        R::new(b.x + half + 20, y, half, 40),
        "затемнение",
        s.wall_dim / 0.8,
        &format!("{:.0}%", s.wall_dim * 100.0),
        16,
        Act::SSlider("wall_dim", 0.0, 0.8, 16),
    );
    y += 54;
    y = title(ui, b.x, y, b.w, "цвета");
    ui.toggle(
        R::new(b.x, y, half, 26),
        "палитра из обоев",
        "",
        s.wall_accent,
        Act::SWall("accent"),
    );
    y += 36;
    y = title(ui, b.x, y, b.w, "смена обоев");
    opt_btn(
        ui,
        R::new(b.x, y, half, 26),
        "узор",
        name_of(FADES, &s.wall_fade),
        Act::Drop("wall_fade"),
    );
    num_btn(
        ui,
        R::new(b.x + half + 20, y, half, 26),
        "клетка",
        s.num("wall_fade_cell"),
        "wall_fade_cell",
    );
    y += 34;
    if s.wall_fade != "none" {
        ui.slider(
            R::new(b.x, y, b.w, 40),
            "длительность",
            (s.wall_fade_time - 0.3) / 3.7,
            &crate::tf!("{:.1} с", "{:.1} s", s.wall_fade_time),
            37,
            Act::SSlider("wall_fade_time", 0.3, 4.0, 37),
        );
        y += 48;
    }
    // Wallhaven: модуль бара; ключ — для NSFW и большего числа запросов
    if !crate::features::WALLHAVEN {
        return;
    }
    y = title(ui, b.x, y, b.w, "Wallhaven");
    let kf = st.field_focus == Some("wh_key");
    let kh = if s.wallhaven_key.is_empty() {
        "ключ API (wallhaven.cc → настройки аккаунта)"
    } else {
        "ключ сохранён"
    };
    ui.field(
        R::new(b.x, y, b.w - 130, 28),
        &st.wh_key_field,
        kh,
        kf,
        !kf,
        Act::SField("wh_key"),
    );
    ui.button(
        R::new(b.right() - 120, y + 1, 120, 26),
        "сохранить",
        "check",
        Tone::Primary,
        false,
        true,
        Act::SCycle("wh_key_apply"),
    );
    y += 36;
    let df = st.field_focus == Some("wh_dir");
    let dh = if s.wallhaven_dir.is_empty() {
        "куда качать: папка обоев"
    } else {
        s.wallhaven_dir.as_str()
    };
    ui.field(
        R::new(b.x, y, b.w - 130, 28),
        &st.wh_dir_field,
        dh,
        df,
        false,
        Act::SField("wh_dir"),
    );
    ui.button(
        R::new(b.right() - 120, y + 1, 120, 26),
        "применить",
        "check",
        Tone::Plain,
        false,
        true,
        Act::SCycle("wh_dir_apply"),
    );
}


const PALETTE_CHOICES: usize = 128;
const PALETTE_PATH_BYTES: usize = 4096;
// В JSON один байт пути может занять до шести (экранирование управляющих символов).
const PALETTE_MAX_FILE: u64 = ((6 * PALETTE_PATH_BYTES + 64) * PALETTE_CHOICES + 2) as u64;

#[derive(serde::Serialize, serde::Deserialize)]
struct PaletteChoice {
    path: String,
    rgb: u32,
}

/// Локальная память выбора, отдельно от настроек и экспорта тем.
#[derive(Default)]
pub(crate) struct PaletteMemory {
    choices: Vec<PaletteChoice>,
    shown: Option<String>,
    save_pending: bool,
}

impl PaletteMemory {
    fn path() -> PathBuf {
        hikari_px::paths::state_dir().join("wall-palette.json")
    }

    pub(crate) fn read() -> Self {
        Self::read_from(&Self::path())
    }

    fn read_from(path: &Path) -> Self {
        use std::{io::Read, os::unix::fs::OpenOptionsExt};
        // Локальное состояние можно править руками, но FIFO/устройство не должно
        // останавливать запуск шелла или заставлять нас читать бесконечно.
        let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
        else {
            return Self::default();
        };
        if !file.metadata().is_ok_and(|m| m.is_file() && m.len() <= PALETTE_MAX_FILE) {
            return Self::default();
        }
        let mut bytes = Vec::new();
        if file.take(PALETTE_MAX_FILE + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > PALETTE_MAX_FILE
        {
            return Self::default();
        }
        let choices: Vec<PaletteChoice> = serde_json::from_slice(&bytes).unwrap_or_default();
        let mut memory = Self::default();
        for entry in choices.into_iter().rev() {
            if valid_palette_key(&entry.path) && entry.rgb <= 0xffffff {
                memory.remember(&entry.path, entry.rgb);
            }
        }
        memory.save_pending = false;
        memory
    }

    fn save_to(&mut self, path: &Path) -> std::io::Result<()> {
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        serde_json::to_writer(&mut tmp, &self.choices)?;
        tmp.flush()?;
        tmp.persist(path)?;
        self.save_pending = false;
        Ok(())
    }

    fn remember(&mut self, path: &str, rgb: u32) -> bool {
        if let Some(i) = self.choices.iter().position(|c| c.path == path) {
            if i == 0 && self.choices[0].rgb == rgb {
                return false;
            }
            self.choices.remove(i);
        }
        self.choices.insert(0, PaletteChoice { path: path.into(), rgb });
        self.choices.truncate(PALETTE_CHOICES);
        self.save_pending = true;
        true
    }

    fn automatic(
        &self, enabled: bool, path: Option<&str>, cands: &mut Vec<u32>, rank: u32,
    ) -> Option<usize> {
        if !enabled || cands.is_empty() {
            return None;
        }
        let remembered = path.and_then(|path| self.choices.iter().find(|c| c.path == path));
        let Some(choice) = remembered else {
            return Some((rank as usize).min(cands.len() - 1));
        };
        if let Some(i) = cands.iter().position(|&c| c == choice.rgb) {
            return Some(i);
        }
        // Файл заменили или список оттенков изменился: точный цвет остаётся образцом,
        // но не занимает шестое место (вкладка цветов рассчитана на пять).
        if cands.len() >= 5 {
            cands.pop();
        }
        cands.push(choice.rgb);
        Some(cands.len() - 1)
    }
}

fn valid_palette_key(path: &str) -> bool {
    path.len() <= PALETTE_PATH_BYTES && Path::new(path).is_absolute()
}

fn stable_palette_source(job: &Job) -> Option<PathBuf> {
    if !job.own {
        return None;
    }
    std::fs::canonicalize(&job.path).ok()
}

fn current_palette_click(
    click_job: u64, displayed_job: u64, requested_job: u64, shown: &Path, wanted: Option<&Path>,
) -> bool {
    click_job == displayed_job && displayed_job == requested_job && wanted == Some(shown)
}

impl App {
    /// пересчитать обои, если изменилось то, от чего они зависят (настройки, палитра, файл,
    /// размер экрана). Пока тянут ползунок обоев — ждём, когда отпустят.
    pub fn wallpaper_output(&self) -> String {
        let primary = &self.st.set.wall_primary;
        let names = self.output_names();
        if !primary.is_empty() && names.contains(primary) {
            primary.clone()
        } else if (!self.st.set.wall_outputs.is_empty() || !primary.is_empty())
            && names.contains(&self.st.wall_main_out)
        {
            self.st.wall_main_out.clone()
        } else {
            self.focus_out()
        }
    }

    pub fn sync_wall(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        if matches!(&self.press, Some(p) if matches!(p.act, Act::SSlider(k, ..) if k.starts_with("wall")))
        {
            return;
        }
        self.st.wall_main_out = self.wallpaper_output();
        self.sync_cut();
        let (w, h) = self.output_size(&self.st.wall_main_out);
        let job = Job::new(&self.st.set, &self.st.t, w, h, source(&self.st));
        let key = job.key();
        self.sync_extra_walls(&key);
        let key = if self.st.set.wall_primary.is_empty() && self.st.set.wall_outputs.is_empty() {
            key
        } else {
            format!("{}|{key}", self.st.wall_main_out)
        };
        if key == self.wall_key {
            return;
        }
        if self.wall_job != 0 && self.wall_job_path != job.path {
            // Пользователь успел выбрать другой файл: это обычная смена, не стартовый эффект.
            self.finish_wall_startup(false);
        }
        self.wall_key = key;
        self.wall_job += 1;
        self.wall_job_path = job.path.clone();
        let n = self.wall_job;
        if self.wall_worker.is_none() {
            let tx = self.tx.clone();
            match crate::wall_worker::Worker::spawn(move |n, job: Job, ticket| {
                // Ключ и декод берутся из одного источника, даже если исходная ссылка изменится.
                let source = stable_palette_source(&job);
                let key = source
                    .as_deref()
                    .and_then(Path::to_str)
                    .filter(|s| valid_palette_key(s))
                    .map(str::to_owned);
                let prepared = prepare_from(
                    &job,
                    source.as_deref().unwrap_or(&job.path),
                    &|| ticket.current(),
                    true,
                );
                // Буферы декодирования (в том числе отменённого) уже освобождены.
                if job.own {
                    hikari_px::trim_heap();
                }
                let Some((img, accent)) = prepared else {
                    return true;
                };
                !ticket.current() || tx.send(Msg::Wall(n, img, accent, key)).is_ok()
            }) {
                Ok(worker) => self.wall_worker = Some(worker),
                Err(err) => hikari_px::logln!("hikari: wallpaper worker: {err}"),
            }
        }
        if !self.wall_worker.as_ref().is_some_and(|worker| worker.submit(n, job)) {
            // Следующая смена сможет поднять рабочий поток; ту же ошибку не повторяем по кругу.
            self.wall_worker = None;
            self.wall_ready(n, None, vec![], None);
        }
    }

    /// Одинаковый источник и размер — общая картинка. Остальные готовятся независимо.
    fn sync_extra_walls(&mut self, main_key: &str) {
        let mut keep = Vec::new();
        let enabled = !self.st.set.wall_primary.is_empty() || !self.st.set.wall_outputs.is_empty();
        if enabled {
            for out in self.output_names() {
                if out == self.st.wall_main_out {
                    continue;
                }
                let (w, h) = self.output_size(&out);
                let job = Job::new(&self.st.set, &self.st.t, w, h, source_on(&self.st.set, &out));
                let key = job.key();
                if key == main_key {
                    continue;
                }
                keep.push(out.clone());
                if self.st.wall_extra.get(&out).is_some_and(|e| e.key == key) {
                    continue;
                }
                self.wall_extra_job += 1;
                let n = self.wall_extra_job;
                let old = self.st.wall_extra.remove(&out);
                let parked = old.as_ref().is_some_and(|e| e.parked);
                self.st.wall_extra.insert(out.clone(), ExtraWall {
                    key, job: n, image: old.and_then(|e| e.image),
                    parked, loading: true, at: Instant::now(),
                });
                if !self.wall_extra_workers.contains_key(&out) {
                    let (tx, name) = (self.tx.clone(), out.clone());
                    match crate::wall_worker::Worker::spawn(move |n, job: Job, ticket| {
                        let source = stable_palette_source(&job);
                        let prepared = prepare_from(
                            &job,
                            source.as_deref().unwrap_or(&job.path),
                            &|| ticket.current(),
                            false,
                        );
                        // None — задание устарело: ответа не будет, ждём следующее
                        let Some((img, _)) = prepared else { return true };
                        !ticket.current() || tx.send(Msg::WallExtra(name.clone(), n, img)).is_ok()
                    }) {
                        Ok(worker) => {
                            self.wall_extra_workers.insert(out.clone(), worker);
                        }
                        Err(err) => hikari_px::logln!("hikari: wallpaper worker for {out}: {err}"),
                    }
                }
                let sent = self.wall_extra_workers.get(&out).is_some_and(|w| w.submit(n, job));
                if !sent {
                    // Поток не поднялся или закрылся: в следующий раз начнём заново, а пока —
                    // прежняя картинка или общие обои.
                    self.wall_extra_workers.remove(&out);
                    if let Some(extra) = self.st.wall_extra.get_mut(&out) {
                        extra.loading = false;
                    }
                }
            }
        }
        let removed: Vec<String> = self.st.wall_extra.keys()
            .filter(|out| !keep.contains(out)).cloned().collect();
        let changed = !removed.is_empty();
        // Выход больше не нужен отдельно: его поток закрывается вместе с Worker.
        self.wall_extra_workers.retain(|out, _| keep.contains(out));
        for out in removed {
            self.st.wall_extra.remove(&out);
            self.st.wall_preview_stamp += 1;
            self.dirty_wall_output(&out);
        }
        if changed {
            self.fxprev_changed();
            self.dirty(&SKind::Settings);
        }
    }

    fn dirty_wall_output(&mut self, out: &str) {
        for s in self.surfs.values_mut() {
            if s.kind == SKind::Wall && s.output == out {
                s.dirty = true;
                s.frame_pending = false;
            }
        }
        for l in &mut self.lock_surfs {
            if l.output == out {
                l.dirty = true;
            }
        }
    }

    pub fn wall_extra_ready(&mut self, out: String, n: u64, img: Option<Img>) {
        let Some(extra) = self.st.wall_extra.get_mut(&out) else { return; };
        if extra.job != n {
            return;
        }
        extra.loading = false;
        extra.parked = false;
        extra.at = Instant::now();
        if let Some(img) = img {
            extra.image = Some(Rc::new(img));
        } else {
            // Оставляем прежнюю картинку или общие; не зацикливаем неудачное декодирование.
            hikari_px::logln!("hikari: wallpaper could not be decoded on {out}");
        }
        self.st.wall_preview_stamp += 1;
        self.fxprev_changed();
        self.dirty_wall_output(&out);
        self.dirty(&SKind::Settings);
        self.widget_contrast();
    }

    fn wall_park_extras(&mut self) {
        if self.st.locked {
            return;
        }
        let mut freed = false;
        for (out, e) in &mut self.st.wall_extra {
            if e.parked || e.loading || e.at.elapsed().as_secs() < 20
                || self.surfs.values().any(|s| s.kind == SKind::Wall && &s.output == out
                    && (s.dirty || s.pool.is_some() || s.presented_pool.is_some()))
            {
                continue;
            }
            if let Some(img) = &e.image {
                if img.w.max(img.h) > PARK {
                    e.image = Some(Rc::new(shrink(img, PARK)));
                    e.parked = true;
                    freed = true;
                }
            }
        }
        if freed {
            hikari_px::trim_heap();
        }
    }

    /// Нужен полный кадр отложенной картинки. До ответа нити оставляем предыдущий wl_buffer.
    pub fn wall_extra_need(&mut self, out: &str) -> bool {
        let Some(e) = self.st.wall_extra.get_mut(out) else { return false; };
        if !e.parked {
            return false;
        }
        if !e.loading {
            e.key.clear();
            self.sync_wall();
        }
        self.st.wall_extra.get(out).is_some_and(|e| e.parked)
    }

    pub fn wall_ready(
        &mut self, n: u64, img: Option<Img>, mut cands: Vec<u32>, key: Option<String>,
    ) {
        if n != self.wall_job || source(&self.st).unwrap_or_default() != self.wall_job_path {
            return;
        }
        let new = img.map(std::rc::Rc::new);
        if new.is_none() {
            // Ошибка чтения оставляет штатный однотонный фон. Поздний ручной выбор не запуск.
            self.finish_wall_startup(true);
        }
        // Сначала акцент. Если картинка зависит от темы, сюда придёт пересчитанная
        // цель, а эта не подменит кадр и образцы посреди смены.
        let pick = self.wall_palette.automatic(
            accent_from_image(&self.st.set), key.as_deref(), &mut cands, self.st.set.wall_pick,
        );
        if let Some(i) = pick {
            self.apply_wall_palette(cands[i], second(&cands, i), None);
            if self.wall_job != n {
                return;
            }
        }
        let same = self.wall_job_path == self.wall_shown_path;
        self.wall_shown_path = self.wall_job_path.clone();
        self.st.wall_cands = cands;
        self.st.wall_cands_job = n;
        self.wall_palette.shown = key;
        // та же картинка, перекрашенная (тон, затемнение от новой темы), пока идёт смена: подменить
        // цель, а смену вести дальше с того же шага — не начинать заново с середины
        let fading =
            self.st.wall_fade.is_some() && self.st.wall_prev.is_some() && !fade_done(&self.st);
        if same && fading {
            if let (Some(n), Some(o)) = (&new, &self.st.wall_prev) {
                if n.w == o.w && n.h == o.h {
                    self.st.wall = new;
                    *self.st.wall_mix.borrow_mut() = None;
                    self.wall_shown();
                    return;
                }
            }
        }
        // смена обоев: новые проступают клетками сквозь прошлые. Прошлые могли быть отложены в
        // уменьшенной копии (wall_park, пока листали выбор обоев) — растянуть её до размера новых
        // отложенную копию тех же обоев перечитали в полный размер — это не смена, проявлять нечего
        let reload = same && self.wall_reload;
        // посреди прошлой смены — от того, что сейчас на экране (её кадр), а не от её цели: иначе
        // ещё не проступившие клетки перескочили бы разом
        let from = if fading { shown(&self.st) } else { None };
        let cur = self.st.wall.take();
        let old = from
            .or(cur)
            .filter(|_| !reload && self.st.animations() && !self.st.flow_platform.pause_wallpaper
                && self.st.set.wall_fade != "none")
            .and_then(|o| {
                let n = new.as_ref()?;
                if o.w == n.w && o.h == n.h {
                    Some(o)
                } else {
                    Some(std::rc::Rc::new(stretch(&o, n.w, n.h)))
                }
            });
        self.st.wall_fade = old.is_some().then(std::time::Instant::now);
        self.st.wall_step.set(0);
        self.st.wall_prev = old;
        *self.st.wall_mix.borrow_mut() = None;
        self.st.wall = new;
        self.wall_shown();
    }

    pub(crate) fn flow_finish_wall_animation(&mut self) {
        self.finish_wall_startup(true);
        self.st.wall_fade = None;
        self.st.wall_prev = None;
        *self.st.wall_mix.borrow_mut() = None;
        self.dirty(&SKind::Wall);
    }

    fn finish_wall_startup(&mut self, stop_playing: bool) {
        self.wall_initialising = false;
        let mut changed = false;
        for s in self.surfs.values_mut().filter(|s| match s.wall_startup {
            StartupReveal::Off => false,
            StartupReveal::Armed => true,
            StartupReveal::Playing { .. } => stop_playing,
        }) {
            s.wall_startup = StartupReveal::Off;
            s.dirty = true;
            changed = true;
        }
        if changed {
            self.dirty(&SKind::WallObj);
        }
    }

    /// новая картинка обоев на месте: поверхности, блокировка, панели, виджеты — перерисовать
    fn wall_shown(&mut self) {
        self.st.wall_parked = false;
        // карточка часов панели управления — на тех же обоях
        self.dirty(&SKind::Popup);
        self.wall_reload = false;
        self.wall_at = std::time::Instant::now();
        self.st.wall_stamp += 1;
        self.st.wall_preview_stamp += 1;
        self.fxprev_changed();
        for s in self.surfs.values_mut() {
            if s.kind == SKind::Wall && self.st.wall_extra.get(&s.output)
                .is_none_or(|e| e.image.is_none())
            {
                s.dirty = true;
                s.frame_pending = false;
            }
        }
        for l in &mut self.lock_surfs {
            if self.st.wall_extra.get(&l.output).is_none_or(|e| e.image.is_none()) {
                l.dirty = true;
            }
        }
        self.dirty_panels();
        // новые обои: виджеты на них — в тон
        self.widget_contrast();
        // Цвет Моноблока может измениться при том же среднем тоне прямоугольника.
        let local: Vec<u32> = self.st.set.widgets.iter()
            .filter(|w| crate::widgets::local_clock_contrast(w, self.st.set.widget_contrast))
            .map(|w| w.id).collect();
        if !local.is_empty() {
            self.dirty_where(|k| match k {
                SKind::WallClock => true,
                SKind::Widget(id) => local.contains(id),
                _ => false,
            });
        }
        // большие часы: заплатка объекта — с новой картинки
        self.sync_wallclock();
    }

    /// Явный выбор образца. Старую кнопку после смены картинки не применяем.
    pub fn wall_pick(&mut self, i: usize, job: u64) {
        if !current_palette_click(
            job, self.st.wall_cands_job, self.wall_job,
            &self.wall_shown_path, own(&self.st.set).as_deref(),
        ) {
            return;
        }
        let cands = &self.st.wall_cands;
        let Some(&rgb) = cands.get(i) else {
            return;
        };
        let second = second(cands, i);
        if let Some(path) = self.wall_palette.shown.clone() {
            self.wall_palette.remember(&path, rgb);
            if self.wall_palette.save_pending {
                if let Err(e) = self.wall_palette.save_to(&PaletteMemory::path()) {
                    hikari_px::logln!("hikari: wall-palette: {e}");
                }
            }
        }
        self.apply_wall_palette(rgb, second, Some(i as u32));
    }

    fn apply_wall_palette(&mut self, rgb: u32, second: Option<u32>, manual_rank: Option<u32>) {
        let hex = format!("#{rgb:06x}");
        let hex2 = second.map(|c| format!("#{c:06x}")).unwrap_or_default();
        let s = &mut self.st.set;
        let changed = hex != s.accent || hex2 != s.accent2 || !s.wall_accent
            || manual_rank.is_some_and(|rank| s.wall_pick != rank);
        s.wall_accent = true;
        if let Some(rank) = manual_rank {
            s.wall_pick = rank;
        }
        s.accent = hex.clone();
        s.accent2 = hex2;
        if changed {
            self.st.hex.set(&hex);
            self.settings_changed();
        }
    }

    /// обои уже у niri: держать полную картинку незачем (1080p — 8 МБ, 4K — 33 МБ). Остаётся копия
    /// не больше PARK точек по длинной стороне: превью во вкладке, замер под виджетами, первый кадр
    /// блокировки. Полную пересчитывает wall_need, когда она снова нужна
    pub fn wall_park(&mut self) {
        self.wall_park_extras();
        let Some(img) = self.st.wall.as_ref() else {
            return;
        };
        if self.st.wall_parked || self.st.locked || img.w.max(img.h) <= PARK {
            return;
        }
        // пока обои не показаны (буфер ещё свой) или их только что сменили — рано
        if self.wall_at.elapsed().as_secs() < 20
            || self.surfs.values().any(|s| {
                s.kind == SKind::Wall && (s.dirty || s.pool.is_some() || s.presented_pool.is_some())
            })
        {
            return;
        }
        let small = shrink(img, PARK);
        self.st.wall = Some(std::rc::Rc::new(small));
        self.st.wall_parked = true;
        hikari_px::trim_heap();
    }

    /// полная картинка снова нужна (обои перерисовать, блокировка): пересчитать её в нити
    pub fn wall_need(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        if !self.st.wall_parked || self.wall_reload {
            return;
        }
        self.wall_reload = true;
        self.wall_key.clear();
        self.sync_wall();
    }

    /// Общая картинка (не меняет сохранённые обои отдельных мониторов).
    pub fn set_wall(&mut self, p: &str) {
        self.set_wall_for("", p);
    }

    pub fn set_wall_for(&mut self, out: &str, p: &str) {
        let p = p.trim();
        let p = if p.is_empty() {
            String::new()
        } else {
            hikari_px::paths::expand(p).to_string_lossy().to_string()
        };
        if out.is_empty() {
            self.st.set.wallpaper = p;
        } else {
            if !valid_output(out) {
                return;
            }
            self.st.set.wall_outputs.insert(out.to_string(), p);
        }
        self.wall_field_sync();
        self.st.field_focus = None;
        self.settings_changed();
    }

    pub fn wall_field_sync(&mut self) {
        let p = edit_source(&self.st)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.st.wall_field.set(&p);
    }

    pub fn set_wall_target(&mut self, out: String) {
        if !out.is_empty() && !self.st.wall_output_names.contains(&out) {
            self.dirty_panels();
            return;
        }
        self.st.wall_edit_out = out;
        self.st.field_focus = None;
        self.wall_field_sync();
        self.dirty_panels();
    }

    pub fn set_wall_set(&mut self, txt: &str) {
        let Some(mut pair) = parse_wall_set(txt) else { return; };
        let Some(main) = pair.paths.remove(&pair.primary) else { return; };
        self.st.set.wall_primary = pair.primary;
        self.st.set.wall_outputs = pair.paths;
        self.set_wall(&main);
        let _ = self.save_now();
    }

    pub fn set_wall_output(&mut self, txt: &str) {
        let Some((out, path)) = parse_wall_output(txt) else { return; };
        if let Some(path) = path {
            self.set_wall_for(&out, &path);
        } else {
            self.st.set.wall_outputs.remove(&out);
            self.wall_field_sync();
            self.settings_changed();
        }
        let _ = self.save_now();
    }

    pub fn wall_click(&mut self, a: &Act) -> bool {
        let Act::SWall(k) = a else { return false };
        let s = &mut self.st.set;
        match *k {
            // сетка картинок папки обоев (walls.rs): картинку или саму папку
            "pick" | "dir" => {
                self.walls_open(true, *k == "dir");
                return true;
            }
            "reset" => {
                let out = self.st.wall_edit_out.clone();
                self.set_wall_for(&out, "");
                return true;
            }
            "inherit" => {
                if !self.st.wall_edit_out.is_empty() {
                    s.wall_outputs.remove(&self.st.wall_edit_out);
                }
                self.wall_field_sync();
                self.settings_changed();
                return true;
            }
            "accent" => {
                s.wall_accent = !s.wall_accent;
                if !s.wall_accent {
                    s.accent2.clear();
                }
            }
            _ => return false,
        }
        self.settings_changed();
        true
    }
}

#[cfg(test)]
mod tests {
    use hikari_px::gfx::{Img, C};

    #[test]
    fn wallpaper_palette_remembers_exact_colours_across_restart() {
        use super::{stable_palette_source, Job, PaletteMemory, Settings, Theme};
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("one");
        let b = tmp.path().join("two");
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        let a = a.join("same.png");
        let b = b.join("same.png");
        std::fs::write(&a, "").unwrap();
        std::fs::write(&b, "").unwrap();
        let alias = tmp.path().join("alias.png");
        std::os::unix::fs::symlink(&a, &alias).unwrap();
        let state = tmp.path().join("wall-palette.json");
        let settings = Settings::default();
        let theme = Theme::new(0x123456, 0.8, 0.6, 0.3, 0.8, false);
        let key = |path| {
            stable_palette_source(&Job::new(&settings, &theme, 64, 64, path))
                .map(|p| p.into_os_string().into_string().unwrap())
        };
        let ka = key(Some(a)).unwrap();
        let kb = key(Some(b)).unwrap();
        assert_ne!(ka, kb);
        assert_eq!(key(Some(alias)).as_deref(), Some(ka.as_str()));
        assert!(key(None).is_none());
        let mut original = PaletteMemory::default();
        assert!(original.remember(&ka, 0xff8800));
        assert!(original.remember(&kb, 0x2266dd));
        original.save_to(&state).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&state).unwrap().permissions().mode() & 0o777, 0o600);

        let stored = std::fs::read(&state).unwrap();
        let reloaded = PaletteMemory::read_from(&state);
        let mut ca = vec![0x999999, 0xff8800];
        let mut cb = vec![0x2266dd, 0x888888];
        let a = reloaded.automatic(true, Some(&ka), &mut ca, 0).unwrap();
        let b = reloaded.automatic(true, Some(&kb), &mut cb, 1).unwrap();
        assert_eq!((ca[a], cb[b]), (0xff8800, 0x2266dd));
        assert_eq!(std::fs::read(&state).unwrap(), stored);
    }

    #[test]
    fn wallpaper_palette_symlink_retains_original_image_format() {
        use super::{prepare_from, stable_palette_source, Job, Settings, Theme};
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("no-extension");
        let alias = tmp.path().join("wall.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([90, 160, 30, 255]))
            .save_with_format(&data, image::ImageFormat::Png)
            .unwrap();
        std::os::unix::fs::symlink(&data, &alias).unwrap();
        let settings = Settings::default();
        let theme = Theme::new(0x123456, 0.8, 0.6, 0.3, 0.8, false);
        let job = Job::new(&settings, &theme, 16, 16, Some(alias));
        let stable = stable_palette_source(&job).unwrap();
        assert_eq!(stable, data);
        let (img, colors) = prepare_from(&job, &stable, &|| true, true).unwrap();
        assert!(img.is_some() && !colors.is_empty());
    }

    #[test]
    #[ignore = "uses two authored UHD fixtures and the real image decoder"]
    fn rapid_4k_changes_cancel_after_decode_and_render_only_latest_file() {
        use super::{prepare_from, stable_palette_source, Job, Settings, Theme};
        use crate::wall_worker::Worker;
        use std::{cell::Cell, sync::mpsc, time::Duration};

        const WAIT: Duration = Duration::from_secs(30);
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("old.jpg");
        let b = tmp.path().join("new.jpg");
        let alias = tmp.path().join("selected.jpg");
        for (path, rgb) in [(&a, [212, 40, 35]), (&b, [12, 144, 227])] {
            image::RgbImage::from_pixel(3840, 2160, image::Rgb(rgb))
                .save(path)
                .unwrap();
        }
        std::os::unix::fs::symlink(&b, &alias).unwrap();

        let settings = Settings {
            wall_pixel: 1,
            wall_fit: "fill".into(),
            wall_tone: String::new(),
            wall_dim: 0.0,
            ..Settings::default()
        };
        let theme = Theme::new(0x123456, 0.8, 0.6, 0.3, 0.8, false);
        let (entered, observed) = mpsc::channel();
        let (decoded, decoded_at) = mpsc::channel();
        let (release, blocker) = mpsc::channel();
        let (finished, results) = mpsc::channel();
        let worker = Worker::spawn(move |id, job: Job, ticket| {
            entered.send(id).unwrap();
            let stable = stable_palette_source(&job).unwrap();
            let n = Cell::new(0);
            let result = prepare_from(&job, &stable, &|| {
                n.set(n.get() + 1);
                if id == 1 && n.get() == 2 {
                    decoded.send(id).unwrap();
                    blocker.recv_timeout(WAIT).unwrap();
                }
                ticket.current()
            }, true);
            let done = n.get();
            let result = result.map(|(img, colors)| {
                let img = img.unwrap();
                let center = img.px[(img.w * (img.h / 2) + img.w / 2) as usize];
                (img.w, img.h, center, colors, stable)
            });
            finished.send((id, done, result)).is_ok()
        }).unwrap();
        let job = |p| Job::new(&settings, &theme, 3840, 2160, Some(p));
        assert!(worker.submit(1, job(a.clone())));
        assert_eq!(decoded_at.recv_timeout(WAIT).unwrap(), 1);
        for id in 2..16 {
            let path = if id % 2 == 0 { &b } else { &a };
            assert!(worker.submit(id, job(path.clone())));
        }
        assert!(worker.submit(16, job(alias)));
        release.send(()).unwrap();

        assert_eq!(results.recv_timeout(WAIT).unwrap(), (1, 2, None));
        let (id, _, result) = results.recv_timeout(WAIT).unwrap();
        let (w, h, center, colors, stable) = result.unwrap();
        assert_eq!((id, w, h, stable), (16, 3840, 2160, b));
        assert_eq!(center >> 24, 255);
        assert!(center >> 16 & 255 < 20 && center >> 8 & 255 > 130 && center & 255 > 215);
        assert!(colors.iter().any(|c| c >> 16 < 30 && c & 255 > 200));
        assert_eq!(observed.recv_timeout(WAIT).unwrap(), 1);
        assert_eq!(observed.recv_timeout(WAIT).unwrap(), 16);
        assert!(observed.try_recv().is_err());
    }

    #[test]
    fn wallpaper_palette_does_not_record_fallback_and_preserves_old_rgb() {
        use super::PaletteMemory;
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("wall-palette.json");
        let mut memory = PaletteMemory::read_from(&state);
        let mut c = vec![0x000010, 0x000020, 0x000030, 0x000040, 0x000050];
        assert_eq!(memory.automatic(true, Some("/new"), &mut c, 2), Some(2));
        assert_eq!(memory.automatic(true, None, &mut c, 100), Some(4));
        assert!(memory.choices.is_empty());
        assert!(!state.exists());
        memory.remember("/old", 0x987654);
        let before = c.clone();
        assert_eq!(memory.automatic(false, Some("/old"), &mut c, 2), None);
        assert_eq!(c, before);
        assert_eq!(memory.automatic(true, Some("/old"), &mut c, 2), Some(4));
        assert_eq!(c.len(), 5);
        assert_eq!(c[4], 0x987654);
        assert_eq!(memory.automatic(true, Some("/old"), &mut vec![], 2), None);
    }

    #[test]
    fn wallpaper_palette_rejects_stale_clicks_and_removed_wallpaper() {
        use super::current_palette_click;
        use std::path::Path;
        let a = Path::new("/a");
        let b = Path::new("/b");
        assert!(current_palette_click(4, 4, 4, a, Some(a)));
        assert!(!current_palette_click(3, 4, 4, a, Some(a)));
        assert!(!current_palette_click(4, 4, 5, a, Some(a)));
        assert!(!current_palette_click(4, 4, 4, a, Some(b)));
        assert!(!current_palette_click(4, 4, 4, a, None));
    }

    #[test]
    fn wallpaper_palette_retries_same_choice_after_failed_write() {
        use super::PaletteMemory;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("not-created");
        let state = dir.join("wall-palette.json");
        let mut memory = PaletteMemory::default();
        assert!(memory.remember("/same.jpg", 0x112233));
        assert!(memory.save_to(&state).is_err());
        assert!(!memory.remember("/same.jpg", 0x112233));
        assert!(memory.save_pending);
        std::fs::create_dir(dir).unwrap();
        memory.save_to(&state).unwrap();
        assert!(!memory.save_pending);
        let reloaded = PaletteMemory::read_from(&state);
        assert!(!reloaded.save_pending);
        assert_eq!(reloaded.choices[0].rgb, 0x112233);
    }

    #[test]
    fn wallpaper_palette_bounds_history_and_ignores_damaged_state() {
        use super::{PALETTE_CHOICES, PaletteMemory};
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("wall-palette.json");
        std::fs::write(&state, "{misshapen").unwrap();
        let mut memory = PaletteMemory::read_from(&state);
        assert!(memory.choices.is_empty());
        for i in 0..=PALETTE_CHOICES {
            memory.remember(&format!("/image/{i}"), i as u32);
        }
        assert_eq!(memory.choices.len(), PALETTE_CHOICES);
        assert!(!memory.choices.iter().any(|c| c.path == "/image/0"));
        assert!(!memory.remember(&format!("/image/{PALETTE_CHOICES}"), PALETTE_CHOICES as u32));
        assert!(memory.remember("/image/1", 0xffffff));
        memory.save_to(&state).unwrap();
        let loaded = PaletteMemory::read_from(&state);
        assert_eq!(loaded.choices.len(), PALETTE_CHOICES);
        assert_eq!((loaded.choices[0].path.as_str(), loaded.choices[0].rgb), ("/image/1", 0xffffff));
    }

    #[test]
    fn per_output_fallback() {
        let mut s = crate::config::Settings::default();
        s.wallpaper = "/main.png".into();
        s.wall_outputs.insert("HDMI-A-1".into(), "/other.jpg".into());
        assert_eq!(super::source_on(&s, "DP-3").unwrap(), std::path::PathBuf::from("/main.png"));
        assert_eq!(super::source_on(&s, "HDMI-A-1").unwrap(), std::path::PathBuf::from("/other.jpg"));
        assert_eq!(super::source_on(&s, "unknown").unwrap(), std::path::PathBuf::from("/main.png"));
        s.wall_outputs.insert("DP-3".into(), String::new());
        assert!(super::source_on(&s, "DP-3").is_none());
        s.wall_outputs.remove("DP-3");
        assert_eq!(super::source_on(&s, "DP-3"), super::own(&s));
    }

    #[test]
    fn output_commands_reset_and_palette() {
        assert_eq!(super::parse_wall_output("DP-1"), Some(("DP-1".into(), None)));
        assert_eq!(super::parse_wall_output("DP-1 --palette"),
            Some(("DP-1".into(), Some(String::new()))));
        assert!(super::parse_wall_output("").is_none());
        assert!(super::parse_wall_output("DP-1 relative.png").is_none());
        assert!(super::parse_wall_set(r#"{"primary":"DP-1","paths":{"HDMI-A-1":""}}"#).is_none());
        let pair = super::parse_wall_set(r#"{"primary":"DP-1","paths":{"DP-1":"","HDMI-A-1":""}}"#).unwrap();
        assert_eq!(pair.paths.len(), 2);
    }

    #[test]
    fn separate_images_and_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("first image.png");
        let b = dir.path().join("second image.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([230, 70, 30, 255]))
            .save(&a).unwrap();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([30, 70, 230, 255]))
            .save(&b).unwrap();
        let mut s = crate::config::Settings::default();
        s.wallpaper = a.to_string_lossy().into_owned();
        s.wall_outputs.insert("HDMI-A-1".into(), b.to_string_lossy().into_owned());
        let (out, parsed) = super::parse_wall_output(&format!("DP-1 {}", a.display())).unwrap();
        assert_eq!(out, "DP-1");
        assert_eq!(parsed.unwrap(), a.canonicalize().unwrap().to_string_lossy().into_owned());
        let t = crate::theme::Theme::new(0x404040, 0.5, 0.5, 0.5, 0.5, false);
        let (main, _) = super::prepare_image(
            &super::Job::new(&s, &t, 64, 36, super::source_on(&s, "DP-1")),
            true,
        );
        let (other, colors) = super::prepare_image(
            &super::Job::new(&s, &t, 36, 64, super::source_on(&s, "HDMI-A-1")),
            false,
        );
        let (main, other) = (main.unwrap(), other.unwrap());
        assert_eq!((main.w, main.h), (64, 36));
        assert_eq!((other.w, other.h), (36, 64));
        assert_eq!(main.px[0] & 0xffffff, 0xe6461e);
        assert_eq!(other.px[0] & 0xffffff, 0x1e46e6);
        assert!(colors.is_empty());
    }

    #[test]
    fn output_settings_roundtrip() {
        let old: crate::config::Settings = serde_json::from_str(r#"{"wallpaper":"/default.png"}"#).unwrap();
        assert!(old.wall_outputs.is_empty());
        let mut new = old;
        new.wall_primary = "DP-1".into();
        new.wall_outputs.insert("HDMI-A-1".into(), "/other.png".into());
        let result: crate::config::Settings = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(new.wall_outputs, result.wall_outputs);
        assert_eq!(new.wall_primary, result.wall_primary);
    }

    #[test]
    fn wallpaper_colours_by_weight_and_a_far_second() {
        // три четверти оранжевого, четверть синего, серое не голосует
        let img = image::RgbaImage::from_fn(64, 64, |x, y| match (x < 48, y < 60) {
            (_, false) => image::Rgba([120, 120, 120, 255]),
            (true, _) => image::Rgba([230, 140, 40, 255]),
            (false, _) => image::Rgba([40, 110, 230, 255]),
        });
        let c = super::candidates(&img);
        assert_eq!(c.len(), 2, "{c:x?}");
        let hue = |v: u32| {
            if (v >> 16) & 255 > v & 255 {
                "warm"
            } else {
                "cold"
            }
        };
        assert_eq!((hue(c[0]), hue(c[1])), ("warm", "cold"));
        assert_eq!(super::second(&c, 0), Some(c[1]));
        assert_eq!(super::second(&c, 1), Some(c[0]));
        assert_eq!(super::second(&c[..1], 0), None);
        // серая картинка — серый акцент, а не «ничего»
        assert_eq!(
            super::candidates(&image::RgbaImage::from_pixel(
                8,
                8,
                image::Rgba([90, 90, 90, 255])
            )),
            vec![super::GREY]
        );
        // тёмно-красный узор по чёрному (ярче 13% нет ничего) — красный главный, серый последним
        let dark = image::RgbaImage::from_fn(64, 64, |x, y| {
            if (x * 7 + y * 3) % 5 == 0 {
                image::Rgba([30, 2, 2, 255])
            } else {
                image::Rgba([3, 0, 0, 255])
            }
        });
        let c = super::candidates(&dark);
        assert!(
            c.len() >= 2 && c[0] != super::GREY && *c.last().unwrap() == super::GREY,
            "{c:x?}"
        );
        assert!(
            (c[0] >> 16) & 255 > 150 && (c[0] >> 8) & 255 < 60,
            "{:06x}",
            c[0]
        );
    }
    #[test]
    fn startup_waits_for_image_and_is_independent_per_surface() {
        use super::{Settings, StartupReveal};
        use std::time::{Duration, Instant};
        let set = Settings {
            animations: true,
            anim_speed: 1.0,
            ..Default::default()
        };
        let mut a = StartupReveal::Armed;
        let mut b = StartupReveal::Armed;
        assert_eq!(a.frame(&set, false, false), None);
        assert!(a.pending());
        assert_eq!(a.frame(&set, true, false), Some(0.0));
        a = StartupReveal::Playing {
            at: Instant::now() - Duration::from_secs(2),
            duration_ms: 600.0,
        };
        assert_eq!(a.frame(&set, true, false), None);
        assert!(!a.pending());
        assert_eq!(b.frame(&set, true, false), Some(0.0));
        assert_eq!(a.frame(&set, true, false), None); // пересоздание буфера не новый запуск
    }

    #[test]
    fn startup_respects_animation_speed_and_does_not_replace_wall_change() {
        use super::{Settings, StartupReveal};
        use std::time::{Duration, Instant};
        let set = Settings {
            animations: true,
            anim_speed: 4.0,
            ..Default::default()
        };
        let mut a = StartupReveal::Armed;
        assert_eq!(a.frame(&set, true, false), Some(0.0));
        let StartupReveal::Playing { duration_ms, .. } = a else { panic!("expected a reveal") };
        assert_eq!(duration_ms, 2400.0);
        a = StartupReveal::Playing {
            at: Instant::now() - Duration::from_millis(800),
            duration_ms,
        };
        assert!(a.frame(&set, true, false).is_some_and(|k| (0.0..1.0).contains(&k)));
        assert!(a.frame(&set, true, true).is_some()); // уже идущий эффект не перескакивает
        let mut not_yet_shown = StartupReveal::Armed;
        assert_eq!(not_yet_shown.frame(&set, true, true), None);
        assert!(!not_yet_shown.pending());
        let no_motion = Settings { animations: false, ..set };
        let mut b = StartupReveal::Armed;
        assert_eq!(b.frame(&no_motion, true, false), None);
        assert!(!b.pending());
    }

    #[test]
    fn startup_wallpaper_frames() {
        use crate::gfx::Canvas;
        use crate::theme::Theme;
        use crate::ui::Ui;
        let t = Theme::new(0x9b69f5, 0.6, 0.8, 0.0, 1.0, false);
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("hicolor");
        let mut render = |image: &Img, progress| {
            let (w, h) = (image.w, image.h);
            let mut px = vec![0; (w * h) as usize];
            super::paint(
                &mut Ui {
                    cv: Canvas::new(&mut px, w, h),
                    f: &mut f,
                    ic: &mut icons,
                    t,
                    zones: vec![],
                    ptr: None,
                    down: false,
                    anim: false,
                    blink: false,
                    tr: |s| s,
                },
                w,
                h,
                Some(image),
                progress,
            );
            px
        };
        let img = Img {
            w: 96,
            h: 64,
            px: (0..96 * 64)
                .map(|p| if p / 96 < 32 { 0 } else { 0xff70_22d4 })
                .collect(),
        };
        let bg = t.bg.premul();
        let first = render(&img, Some(0.0));
        let mid = render(&img, Some(0.5));
        let last = render(&img, None);
        assert!(first.iter().all(|&p| p == bg));
        assert!(mid.contains(&bg) && mid.contains(&0) && mid.contains(&0xff70_22d4));
        assert!(mid.iter().zip(&img.px).all(|(&p, &orig)| p == orig || p == bg));
        assert_eq!(last, img.px);

        // По запросу тестового стенда сохраняем кадры действительного рендера, без Wayland.
        if let Some(dir) = std::env::var_os("HIKARI_TEST_WALL_FRAMES").map(std::path::PathBuf::from) {
            let src = image::open(dir.join("input.png")).unwrap().into_rgba8();
            let image = crate::icons::from_rgba(&src);
            for (file, progress) in [
                ("start.png", Some(0.0)),
                ("middle.png", Some(0.55)),
                ("end.png", None),
            ] {
                let pixels = render(&image, progress);
                let frame = image::RgbaImage::from_fn(src.width(), src.height(), |x, y| {
                    let p = pixels[(y * src.width() + x) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                frame.save(dir.join(file)).unwrap();
            }
        }
    }

    #[test]
    fn generated_wallpaper_glows_in_the_accent() {
        let (bg, acc) = (C(0xff101010), C(0xffd0352d));
        let img = super::generate(bg, acc, C(0xff303030), false);
        assert_eq!(img.dimensions(), (480, 270));
        // правый нижний угол светится акцентом, середина — почти фон
        let corner = img.get_pixel(478, 268).0;
        let mid = img.get_pixel(240, 136).0;
        assert!(corner[0] > mid[0] && corner[0] > 0x10);
        assert!(mid[0] <= 0x30 && mid[1] <= 0x20);
    }

    #[test]
    fn shrink_odd_sizes() {
        for (w, h) in [(4000, 3), (3, 4000), (1, 1), (1920, 1080), (641, 2)] {
            let img = Img {
                w,
                h,
                px: vec![0xff10_2030; (w * h) as usize],
            };
            let s = super::shrink(&img, 640);
            assert!(
                s.w >= 1
                    && s.h >= 1
                    && s.w <= 640
                    && s.h <= 640
                    && s.px.len() == (s.w * s.h) as usize
            );
            assert_eq!(s.px[0], 0xff10_2030);
        }
    }
}
