//! Личные стопки фотографий. На диске только собственные копии; рисование не читает файлы.
use crate::app::{App, Msg, SKind, State};
use crate::config::{Settings, Widget};
use crate::gfx::{Img, C, R};
use crate::ui::{Act, Cur, Ui};
use serde::{Deserialize, Serialize};
use smithay_client_toolkit::data_device_manager::{data_offer::DragOffer, ReadPipe};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_surface::WlSurface;

const MAX_STACK: usize = 64;
const BATCH: usize = 16;
const MAX_INPUT: u64 = 24 << 20;
const MAX_PIXELS: u64 = 28_000_000;
const STORE_BYTES: u64 = 384 << 20;
const SLIDE: Duration = Duration::from_millis(210);
const DOTS: Duration = Duration::from_secs(3);
const SCROLL_GAP: Duration = Duration::from_millis(200);

#[derive(Clone, Copy)]
pub(crate) enum PhotoStep {
    Swipe,
    Scroll,
}


#[derive(Clone, Copy)]
struct PrintFrame {
    outer: R,
    face: R,
    outer_radius: i32,
    inner_radius: i32,
}

impl PrintFrame {
    fn new(outer: R) -> Self {
        let short = outer.w.min(outer.h).max(0);
        // Пропорции образца: 26 px окантовки и 53 px внешнего радиуса на 448 px.
        let scaled = |n: i64| ((i64::from(short) * n + 224) / 448) as i32;
        let edge = scaled(26).min(short.saturating_sub(1) / 2);
        let outer_radius = scaled(53).min(short / 2);
        Self {
            outer,
            face: outer.inset(edge),
            outer_radius,
            inner_radius: (outer_radius - edge).max(0),
        }
    }

    fn draw(self, cv: &mut crate::gfx::Canvas<'_>, mat: C, paint: impl FnOnce(&mut crate::gfx::Canvas<'_>)) {
        use crate::widget_media_styles::round_mask;

        // Фото кладём на один сплошной мат: полупиксели внутреннего скругления
        // смешиваются с бумагой, а не с обоями. Между снимком и рамкой нет щели.
        round_mask(cv, self.outer, self.outer_radius, |cv| {
            cv.fill(self.outer, mat);
            round_mask(cv, self.face, self.inner_radius, paint);
        });
    }
}

pub const TIMES: &[(&str, &str)] = &[
    ("0", "выкл"), ("30", "30 с"), ("60", "1 мин"), ("custom", "свой"),
];
const MAX_MINUTES: u16 = 999;

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(untagged)]
enum Interval {
    Seconds(u8),
    Mode(Mode),
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Custom,
}

impl Default for Interval {
    fn default() -> Self {
        Self::Seconds(0)
    }
}

fn read_interval<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Interval, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    // В ранней версии были 5/15 секунд. Ближайший новый интервал оставляет автосмену включённой.
    Ok(match (v.as_u64(), v.as_str()) {
        (Some(5 | 15 | 30), _) => Interval::Seconds(30),
        (Some(60), _) => Interval::Seconds(60),
        (_, Some("custom")) => Interval::Mode(Mode::Custom),
        _ => Interval::default(),
    })
}

pub(crate) fn photo_minutes(s: &str) -> Option<u16> {
    if !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse::<u16>().ok().filter(|n| (1..=MAX_MINUTES).contains(n))
    } else {
        None
    }
}

fn omitted_minutes(n: &u64) -> bool {
    *n == 0
}
pub const PIXELS: &[(&str, &str)] = &[("1", "выкл"), ("2", "2 px"), ("3", "3 px"), ("4", "4 px")];

#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Album {
    pub images: Vec<String>,
    pub tone: String,
    pub pixel: u8,
    #[serde(default, deserialize_with = "read_interval")]
    interval: Interval,
    #[serde(skip_serializing_if = "omitted_minutes")]
    custom_minutes: u64,
    /// Поздний результат импорта не попадёт в новый виджет с переиспользованным id.
    tag: u64,
}
pub fn read_album<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Album, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let mut a: Album = serde_json::from_value(value).unwrap_or_default();
    a.sanitize();
    Ok(a)
}
impl Album {
    pub fn empty(&self) -> bool {
        self.images.is_empty()
            && self.tone.is_empty()
            && self.pixel <= 1
            && self.interval == Interval::default()
            && self.custom_minutes == 0
            && self.tag == 0
    }
    pub fn sanitize(&mut self) {
        self.images.retain(|name| valid_name(name));
        self.images.truncate(MAX_STACK);
        if !matches!(self.tone.as_str(), "" | "palette" | "tint") {
            self.tone.clear();
        }
        self.pixel = self.pixel.min(4);
        self.custom_minutes = self.custom_minutes.min(u64::from(MAX_MINUTES));
    }
    pub(crate) fn interval_mode(&self) -> &'static str {
        match self.interval {
            Interval::Mode(Mode::Custom) => "custom",
            Interval::Seconds(30) => "30",
            Interval::Seconds(60) => "60",
            Interval::Seconds(_) => "0",
        }
    }
    pub(crate) fn set_interval_mode(&mut self, mode: &str) {
        self.interval = match mode {
            "30" => Interval::Seconds(30),
            "60" => Interval::Seconds(60),
            "custom" => Interval::Mode(Mode::Custom),
            _ => Interval::default(),
        };
    }
    pub(crate) fn minutes(&self) -> u64 {
        self.custom_minutes.clamp(1, u64::from(MAX_MINUTES))
    }
    pub(crate) fn set_minutes(&mut self, n: u16) -> bool {
        if self.interval != Interval::Mode(Mode::Custom) || !(1..=MAX_MINUTES).contains(&n) {
            return false;
        }
        let changed = self.minutes() != u64::from(n);
        self.custom_minutes = u64::from(n);
        changed
    }
    fn interval_seconds(&self) -> u64 {
        match self.interval {
            Interval::Mode(Mode::Custom) => self.minutes() * 60,
            Interval::Seconds(s) => u64::from(s),
        }
    }
}

fn root() -> PathBuf {
    crate::config::data_dir().join("hikari/photos")
}
fn valid_name(s: &str) -> bool {
    s.len() == 34
        && s.starts_with("photo-")
        && s.ends_with(".png")
        && s[6..s.len() - 4].bytes().all(|c| c.is_ascii_hexdigit())
}
fn make_name() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let n = NEXT.fetch_add(1, Ordering::Relaxed) as u32 ^ std::process::id();
    format!("photo-{stamp:016x}{n:08x}.png")
}
fn retained(s: &Settings) -> HashSet<&str> {
    s.widgets
        .iter()
        .filter(|w| w.kind == "photo")
        .flat_map(|w| w.photo.images.iter().map(String::as_str))
        .filter(|n| valid_name(n))
        .collect()
}
fn forget(dir: &Path, n: &str) {
    if valid_name(n) && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        let _ = std::fs::remove_file(dir.join(n));
    }
}
fn store_dir(dir: &Path) -> Option<()> {
    std::fs::create_dir_all(dir.parent()?).ok()?;
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => Some(()),
        Err(e)
            if e.kind() == std::io::ErrorKind::AlreadyExists
                && dir.symlink_metadata().ok()?.is_dir() =>
        {
            Some(())
        }
        _ => None,
    }
}
fn decoded(bytes: &[u8]) -> Option<image::DynamicImage> {
    let fmt = image::guess_format(bytes).ok()?;
    if !matches!(
        fmt,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
    ) {
        return None;
    }
    let reader = || {
        let mut r = image::ImageReader::with_format(Cursor::new(bytes), fmt);
        let mut l = image::Limits::default();
        l.max_image_width = Some(16384);
        l.max_image_height = Some(16384);
        l.max_alloc = Some(160 << 20);
        r.limits(l);
        r
    };
    let (w, h) = reader().into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    use image::ImageDecoder;
    let mut dec = reader().into_decoder().ok()?;
    let orientation = dec
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(dec).ok()?;
    img.apply_orientation(orientation);
    Some(img)
}
fn import_one(src: &Path, dir: &Path, used: &mut u64) -> Option<String> {
    // Только обычный локальный файл; набор кодеков тот же, что для обоев.
    if !src.is_absolute() {
        return None;
    }
    let bytes = hikari_px::paths::read_capped(src, MAX_INPUT)?;
    let img = decoded(&bytes)?;
    drop(bytes);
    // Держим независимую копию в разрешении виджета, без EXIF/геоданных; исходник не переписываем.
    let small = if img.width() > 1200 || img.height() > 1200 {
        img.thumbnail(1200, 1200)
    } else {
        img
    };
    let mut buf = Cursor::new(Vec::new());
    small.write_to(&mut buf, image::ImageFormat::Png).ok()?;
    let bytes = buf.into_inner();
    if used.saturating_add(bytes.len() as u64) > STORE_BYTES {
        return None;
    }
    let name = make_name();
    let path = dir.join(&name);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .ok()?;
    if f.write_all(&bytes).and_then(|_| f.sync_data()).is_err() {
        forget(dir, &name);
        return None;
    }
    *used += bytes.len() as u64;
    Some(name)
}
fn import_batch(paths: Vec<PathBuf>, limit: usize, dir: &Path) -> (Vec<String>, usize) {
    let count = paths.len();
    if count == 0 || store_dir(dir).is_none() {
        return (vec![], count);
    }
    let mut used = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| valid_name(&e.file_name().to_string_lossy()))
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .fold(0u64, u64::saturating_add);
    let mut names = vec![];
    for p in paths.into_iter().take(BATCH) {
        if names.len() >= limit || used >= STORE_BYTES {
            break;
        }
        if let Some(n) = import_one(&p, dir, &mut used) {
            names.push(n);
        }
    }
    let skipped = count - names.len();
    (names, skipped)
}
fn uri_paths(data: &str) -> Vec<PathBuf> {
    data.lines()
        .map(str::trim)
        .filter(|s| s.starts_with("file:///") || s.starts_with("file://localhost/"))
        .filter_map(hikari_px::icons::uri_path)
        .filter(|p| p.is_absolute())
        .take(BATCH)
        .collect()
}
fn read_uris(mut p: ReadPipe) -> Option<Vec<PathBuf>> {
    use std::os::fd::{AsFd, AsRawFd};
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut bytes = Vec::new();
    let mut b = [0u8; 4096];
    loop {
        let ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i32;
        let mut fd = libc::pollfd {
            fd: p.as_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        if ms == 0 || unsafe { libc::poll(&mut fd, 1, ms) } <= 0 {
            return None;
        }
        let n = p.read(&mut b).ok()?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > 64 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&b[..n]);
    }
    Some(uri_paths(std::str::from_utf8(&bytes).ok()?))
}

#[derive(Clone, PartialEq, Debug)]
pub struct PreviewKey {
    name: String,
    w: u32,
    h: u32,
    pixel: u8,
    tone: String,
    ramp: [u32; 6],
}
impl PreviewKey {
    fn new(w: &Widget, idx: usize, fr: R, st: &State, cap: u32) -> Option<Self> {
        let name = w.photo.images.get(idx)?.clone();
        if !valid_name(&name) {
            return None;
        }
        let pixel = w.photo.pixel.clamp(1, 4);
        // Cover обрезает под проём рамки, а не под внешний прямоугольник.
        let face = PrintFrame::new(fr).face;
        let (a, b) = (
            (face.w.max(1) as u32 / u32::from(pixel)).max(1),
            (face.h.max(1) as u32 / u32::from(pixel)).max(1),
        );
        let k = f64::from(cap) / f64::from(a.max(b)).max(f64::from(cap));
        let t = st.t;
        let c = crate::widgets::widget_color(&t, st, w);
        let ramp = if w.photo.tone.is_empty() {
            [0; 6]
        } else {
            [t.bg.0, t.dim.0, t.blood.0, c.0, t.ember.0, t.text.0]
        };
        Some(Self {
            name,
            w: (f64::from(a) * k).round().max(1.) as u32,
            h: (f64::from(b) * k).round().max(1.) as u32,
            pixel,
            tone: w.photo.tone.clone(),
            ramp,
        })
    }
}
fn preview(key: &PreviewKey, dir: &Path) -> Option<Img> {
    if !valid_name(&key.name) {
        return None;
    }
    let bytes = hikari_px::paths::read_capped_nofollow(&dir.join(&key.name), 8 << 20)?;
    let img = decoded(&bytes)?.to_rgba8();
    let (x, y, w, h) = crate::wall::cover_rect(img.width(), img.height(), key.w, key.h);
    let crop = image::imageops::crop_imm(&img, x, y, w, h);
    let mut thumb =
        image::imageops::resize(&*crop, key.w, key.h, image::imageops::FilterType::Triangle);
    crate::wall::tone_image(&mut thumb, &key.tone, key.ramp);
    Some(crate::icons::from_rgba(&thumb))
}
#[derive(Default)]
struct Page {
    index: usize,
    last_scroll_step: Option<Instant>,
    armed: bool,
    until: Option<Instant>,
    due: Option<Instant>,
    interval: u64,
    ready: Option<(PreviewKey, Option<Img>)>,
    past: Option<Img>,
    sliding: Option<Instant>,
    dir: i32,
    old_name: Option<String>,
}
#[derive(Default)]
pub struct Runtime {
    pages: HashMap<u32, Page>,
    pub importing: bool,
    // Только добровольный крестик / удаление всего виджета. Не выводим намерение из diff конфига.
    removals: HashSet<String>,
    loading: bool,
}

impl Runtime {
    pub fn mark_removal(&mut self, names: &[String]) {
        self.removals
            .extend(names.iter().filter(|n| valid_name(n)).cloned());
    }
    pub fn has_removals(&self) -> bool {
        !self.removals.is_empty()
    }
    // Вызывается после успешной записи и до отпускания общей блокировки settings.json.
    pub fn finalize_removals(&mut self, saved: &Settings) {
        if self.has_removals() {
            self.finalize_in(saved, &root());
        }
    }
    fn finalize_in(&mut self, saved: &Settings, dir: &Path) {
        let keep = retained(saved);
        for n in self.removals.drain() {
            if !keep.contains(n.as_str()) {
                forget(dir, &n);
            }
        }
    }
    pub fn next_ms(&self, ms: u64) -> u64 {
        let now = Instant::now();
        // При спрятанном/заблокированном виджете просроченная точка не будит шелл каждую мс.
        self.pages
            .values()
            .filter_map(|p| p.until?.checked_duration_since(now))
            .fold(ms, |m, d| m.min(d.as_millis().clamp(1, 1000) as u64))
    }
}
fn step(p: &mut Page, images: &[String], dir: i32, now: Instant) -> bool {
    let n = images.len();
    if n < 2 {
        return false;
    }
    p.index = p.index.min(n - 1);
    p.old_name = images.get(p.index).cloned();
    p.index = (p.index as i32 + dir).rem_euclid(n as i32) as usize;
    p.armed = false;
    p.until = Some(now + DOTS);
    p.due = None;
    p.dir = dir;
    p.sliding = None;
    p.past = None;
    true
}

fn input_step(p: &mut Page, images: &[String], dir: i32, now: Instant, source: PhotoStep) -> bool {
    let scroll = matches!(source, PhotoStep::Scroll);
    if scroll && p.last_scroll_step.is_some_and(|last|
        now.saturating_duration_since(last) < SCROLL_GAP)
    {
        // Отбрасываем лишний шаг: он не откладывается и не продлевает показ точек.
        return false;
    }
    if !step(p, images, dir, now) {
        return false;
    }
    if scroll {
        p.last_scroll_step = Some(now);
    }
    true
}

impl App {
    pub(crate) fn photo_drop_surface(&self, s: &WlSurface) -> Option<u32> {
        if self.st.locked || !self.st.set.widgets_shown {
            return None;
        }
        let id = self.surfs.values().find_map(|surf| {
            if !surf.closing && surf.layer.wl_surface() == s {
                if let SKind::Widget(id) = surf.kind {
                    Some(id)
                } else {
                    None
                }
            } else {
                None
            }
        })?;
        self.st
            .set
            .widgets
            .iter()
            .any(|w| w.on && w.id == id && w.kind == "photo")
            .then_some(id)
    }
    pub(crate) fn photo_drop_capacity(&self, id: u32) -> usize {
        self.st
            .set
            .widgets
            .iter()
            .find(|w| w.id == id && w.on && w.kind == "photo")
            .map_or(0, |w| {
                MAX_STACK.saturating_sub(w.photo.images.len()).min(BATCH)
            })
    }
    fn photo_start(&mut self, id: u32) -> Option<(u64, usize)> {
        let cap = self.photo_drop_capacity(id);
        if cap == 0 || self.st.photo.importing {
            return None;
        }
        let w = self.st.set.widget_mut(id)?;
        if w.photo.tag == 0 {
            w.photo.tag = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64
                | 1;
        }
        self.st.photo.importing = true;
        Some((w.photo.tag, cap))
    }
    pub(crate) fn photo_import_paths(&mut self, id: u32, paths: Vec<PathBuf>) {
        let Some((tag, cap)) = self.photo_start(id) else {
            return;
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let (names, skipped) = import_batch(paths, cap, &root());
            let _ = tx.send(Msg::PhotoImported(id, tag, names, skipped));
        });
    }
    pub(crate) fn photo_import_pipe(&mut self, id: u32, pipe: ReadPipe, offer: DragOffer) {
        let Some((tag, cap)) = self.photo_start(id) else {
            offer.destroy();
            return;
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let paths = read_uris(pipe);
            if paths.is_some() {
                offer.finish();
            }
            offer.destroy();
            let (names, skipped) = paths
                .map(|ps| import_batch(ps, cap, &root()))
                .unwrap_or((vec![], 1));
            let _ = tx.send(Msg::PhotoImported(id, tag, names, skipped));
        });
    }
    pub(crate) fn photo_imported(&mut self, id: u32, tag: u64, names: Vec<String>, skipped: usize) {
        self.st.photo.importing = false;
        let Some(w) = self
            .st
            .set
            .widget_mut(id)
            .filter(|w| w.kind == "photo" && w.photo.tag == tag)
        else {
            for n in names {
                forget(&root(), &n);
            }
            return;
        };
        let idx = w.photo.images.len();
        for n in names {
            if w.photo.images.len() < MAX_STACK {
                w.photo.images.push(n);
            } else {
                forget(&root(), &n);
            }
        }
        let added = w.photo.images.len() > idx;
        if added {
            let p = self.st.photo.pages.entry(id).or_default();
            p.index = idx;
            p.armed = false;
            p.due = None;
            p.old_name = None;
            p.sliding = None;
            p.past = None;
        }
        if !added || skipped > 0 {
            self.toast_note(
                "фото",
                if !added {
                    "фото не добавлено"
                } else {
                    "часть фото пропущена"
                },
            );
        }
        self.photo_tick();
        self.dirty(&SKind::Widget(id));
    }
    pub(crate) fn photo_arm(&mut self, id: u32) {
        if self.st.editing || self.st.locked {
            return;
        }
        let Some(w) = self
            .st
            .set
            .widgets
            .iter()
            .find(|w| w.id == id && w.on && w.kind == "photo" && !w.photo.images.is_empty())
        else {
            return;
        };
        let p = self.st.photo.pages.entry(id).or_default();
        p.index = p.index.min(w.photo.images.len() - 1);
        if !p
            .ready
            .as_ref()
            .is_some_and(|(k, _)| k.name == w.photo.images[p.index])
        {
            return;
        }
        p.armed = !p.armed;
        p.due = None;
        self.dirty(&SKind::Widget(id));
    }
    pub(crate) fn photo_remove(&mut self, id: u32, name: &str) {
        if self.st.editing || self.st.locked {
            return;
        }
        let Some(w) = self
            .st
            .set
            .widget_mut(id)
            .filter(|w| w.on && w.kind == "photo")
        else {
            return;
        };
        let Some(p) = self.st.photo.pages.get_mut(&id) else {
            return;
        };
        if !p.armed || w.photo.images.get(p.index).map(String::as_str) != Some(name) {
            return;
        }
        let removed = w.photo.images.remove(p.index);
        self.st.photo.removals.insert(removed);
        p.index = p.index.min(w.photo.images.len().saturating_sub(1));
        p.armed = false;
        p.ready = None;
        p.past = None;
        p.sliding = None;
        p.old_name = None;
        p.due = None;
        self.photo_tick();
        self.dirty(&SKind::Widget(id));
    }
    pub(crate) fn photo_step(&mut self, id: u32, dir: i32, now: Instant, source: PhotoStep) {
        if self.st.locked || self.st.editing || !self.st.set.widgets_shown {
            return;
        }
        let Some(w) = self
            .st
            .set
            .widgets
            .iter()
            .find(|w| w.id == id && w.on && w.kind == "photo")
        else {
            return;
        };
        let p = self.st.photo.pages.entry(id).or_default();
        if input_step(p, &w.photo.images, dir, now, source) {
            self.photo_tick();
            self.dirty(&SKind::Widget(id));
        }
    }
    pub(crate) fn photo_tick(&mut self) {
        let st = &mut self.st;
        if st.photo.pages.is_empty() && !st.set.widgets.iter().any(|w| w.kind == "photo") {
            return;
        }
        st.photo.pages.retain(|id, _| {
            st.widget_frames.contains_key(id)
                && st
                    .set
                    .widgets
                    .iter()
                    .any(|w| w.id == *id && w.kind == "photo" && w.on)
        });
        if !st.set.widgets_shown || st.locked {
            return;
        }
        let now = Instant::now();
        let mut dirty = vec![];
        let mut load = None;
        let count = st
            .set
            .widgets
            .iter()
            .filter(|w| w.kind == "photo" && w.on)
            .count()
            .max(1);
        // Не более приблизительно 16 МиБ пикселей на текущие кадры всех стопок.
        let cap = ((4_000_000f64 / count as f64).sqrt() as u32).clamp(64, 640);
        for w in st.set.widgets.iter().filter(|w| w.kind == "photo" && w.on) {
            let Some((_, fr)) = st.widget_frames.get(&w.id) else {
                continue;
            };
            let p = st.photo.pages.entry(w.id).or_default();
            if w.photo.images.is_empty() {
                *p = Default::default();
                continue;
            }
            p.index = p.index.min(w.photo.images.len() - 1);
            if p.until.is_some_and(|t| now >= t) {
                p.until = None;
                dirty.push(w.id);
            }
            if p.sliding
                .is_some_and(|t| now.saturating_duration_since(t) >= SLIDE)
            {
                p.past = None;
                p.sliding = None;
                dirty.push(w.id);
            }
            let interval = w.photo.interval_seconds();
            if p.interval != interval {
                p.interval = interval;
                p.due = None;
            }
            if interval > 0 && w.photo.images.len() > 1 && !p.armed && !st.editing {
                let due = p
                    .due
                    .get_or_insert(now + Duration::from_secs(interval));
                if now >= *due && step(p, &w.photo.images, 1, now) {
                    dirty.push(w.id);
                }
            } else {
                p.due = None;
            }
            let idx = p.index;
            if !st.photo.loading && load.is_none() {
                if let Some(k) = PreviewKey::new(w, idx, *fr, st, cap) {
                    if !st.photo.pages[&w.id]
                        .ready
                        .as_ref()
                        .is_some_and(|(key, _)| *key == k)
                    {
                        load = Some((w.id, k));
                    }
                }
            }
        }
        if let Some((id, key)) = load {
            st.photo.loading = true;
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let img = preview(&key, &root());
                let _ = tx.send(Msg::PhotoPreview(id, key, img));
            });
        }
        self.dirty_where(|k| matches!(k,SKind::Widget(id)if dirty.contains(id)));
    }
    pub(crate) fn photo_loaded(&mut self, id: u32, key: PreviewKey, img: Option<Img>) {
        self.st.photo.loading = false;
        let animate = self.st.animations();
        if let Some(p) = self.st.photo.pages.get_mut(&id) {
            if self
                .st
                .set
                .widgets
                .iter()
                .find(|w| w.id == id && w.kind == "photo")
                .and_then(|w| w.photo.images.get(p.index))
                == Some(&key.name)
            {
                let old = p.ready.take();
                p.past = None;
                p.sliding = None;
                if animate && img.is_some() {
                    if let Some((old_k, Some(old_img))) = old {
                        if Some(&old_k.name) == p.old_name.as_ref() {
                            p.past = Some(old_img);
                            p.sliding = Some(Instant::now());
                        }
                    }
                }
                p.ready = Some((key, img));
                p.old_name = None;
            }
        }
        self.dirty(&SKind::Widget(id));
        self.photo_tick();
    }
}

pub(crate) fn draw(ui: &mut Ui, st: &State, w: &Widget, r: R, c: C) {
    let t = ui.t;
    let now = Instant::now();
    let p = st.photo.pages.get(&w.id);
    let n = w.photo.images.len();
    let i = p.map_or(0, |p| p.index).min(n.saturating_sub(1));
    let frame = PrintFrame::new(r);
    // Тот же фон темы, что у плитки календаря 1×1.
    let mat = t.bg;
    let face = if n > 0 { frame.face } else { r };
    let img = p
        .and_then(|p| p.ready.as_ref())
        .and_then(|(_, i)| i.as_ref());
    let slide = p.and_then(|p| p.sliding).map(|tm| {
        (now.saturating_duration_since(tm).as_secs_f32() / SLIDE.as_secs_f32()).clamp(0., 1.)
    });
    let move_img = |cv: &mut crate::gfx::Canvas<'_>, img: &Img, y: i32| {
        let dest = R::new(face.x, face.y + y, face.w, face.h);
        if w.photo.pixel > 1 {
            cv.image_scaled(img, dest, 1.);
        } else {
            cv.image_smooth(img, dest, 1.);
        }
    };
    if let Some(img) = img.filter(|_| n > 0) {
        frame.draw(&mut ui.cv, mat, |cv| {
            if let (Some(prog), Some(p), Some(old)) = (slide, p, p.and_then(|p| p.past.as_ref())) {
                let k = 1. - (1. - prog).powi(3);
                let off = (k * face.h as f32).round() as i32 * p.dir;
                move_img(cv, old, -off);
                move_img(cv, img, p.dir * face.h - off);
            } else {
                move_img(cv, img, 0);
            }
        });
        if slide.is_some_and(|k| k < 1.) {
            ui.anim = true;
        }
    } else {
        let paper = t.bg.lerp(c, 0.08);
        if n == 0 {
            let rad = (r.w.min(r.h) / 9).clamp(3, 28);
            ui.cv.smooth_rect(face, rad as f32, paper, C(0), 0.);
        } else {
            frame.draw(&mut ui.cv, mat, |cv| cv.fill(face, paper));
        }
        let text = if n == 0 {
            "перетащите фото"
        } else {
            "нет изображения"
        };
        let cell = (face.w.min(face.h) / 30).clamp(2, 7);
        let show_label = face.w > 104 && face.h > 78;
        let y = face.cy() - cell * 7 / 2 - if show_label { 9 } else { 0 };
        ui.cv
            .icon("image", face.x + (face.w - cell * 7) / 2, y, cell, c);
        if show_label {
            ui.text_center(
                crate::font::PX,
                R::new(face.x + 3, y + cell * 7 + 4, face.w - 6, 20),
                text,
                t.text,
            );
        }
    }
    if !st.editing {
        ui.zone(r, Act::Photo(w.id), Cur::Pointer);
        if n > 1 && p.is_some_and(|p| p.until.is_some_and(|tm| now < tm)) {
            // Показываем окно точек вокруг текущего снимка, если стопка очень длинная.
            let shown = n.min(7).min((face.h.max(8) / 9) as usize).max(1);
            let start = i.saturating_sub(shown / 2).min(n - shown);
            let x = face.right() - 11;
            let y = face.cy() - shown as i32 * 4;
            for k in 0..shown {
                let a = k + start == i;
                ui.cv.smooth_rect(
                    R::new(x, y + 8 * k as i32, 6, 6),
                    3.,
                    if a { t.text_hi } else { t.dim },
                    t.bg,
                    1.,
                );
            }
        }
        if n > 7
            && face.w >= 48
            && face.h >= 48
            && p.is_some_and(|p| p.until.is_some_and(|until| now < until))
        {
            let count = R::new(face.x + 4, face.bottom() - 22, 46.min(face.w - 8), 17);
            ui.cv.smooth_rect(count, 7., t.bg.alpha(0.82), C(0), 0.);
            ui.text_center(
                crate::font::px(10),
                count,
                &format!("{}/{}", i + 1, n),
                t.text_hi,
            );
        }
        if p.is_some_and(|p| p.armed) && n > 0 {
            let side = face.w.min(face.h).clamp(14, 32);
            let b = R::new(face.right() - side - 3, face.y + 3, side, side);
            ui.cv
                .smooth_rect(b, side as f32 / 2., C(0xffbd343c), C(0xff6a1114), 1.);
            ui.cv
                .icon_in("close", b, if side >= 24 { 2 } else { 1 }, C(0xffffffff));
            ui.zone(
                b,
                Act::PhotoRemove(w.id, w.photo.images[i].clone()),
                Cur::Pointer,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn photo_print_frame_has_equal_edges_and_two_concentric_roundings() {
        for (w, h) in [(448, 448), (672, 448), (448, 672), (338, 226)] {
            let outer = R::new(0, 0, w, h);
            let f = PrintFrame::new(outer);
            let edge = f.face.x;
            assert_eq!(edge, if w.min(h) == 448 { 26 } else { 13 });
            assert_eq!(f.face, outer.inset(edge));
            assert_eq!(f.outer_radius, if w.min(h) == 448 { 53 } else { 27 });
            assert_eq!(f.inner_radius + edge, f.outer_radius);

            let mat = if w > h { C::hex(0x211c19) } else { C::hex(0xf1eddc) };
            let image = C::hex(0x747daf);
            let mut px = vec![0; (w * h) as usize];
            let mut cv = crate::gfx::Canvas::new(&mut px, w, h);
            f.draw(&mut cv, mat, |cv| cv.fill(f.face, image));
            let rgba = |x, y| px[(y * w + x) as usize];
            for i in 0..edge {
                for (x, y) in [(w / 2, i), (w / 2, h - 1 - i), (i, h / 2), (w - 1 - i, h / 2)] {
                    assert_eq!(rgba(x, y), mat.0);
                }
            }
            for (x, y) in [
                (w / 2, edge), (w / 2, h - 1 - edge), (edge, h / 2), (w - 1 - edge, h / 2),
            ] {
                assert_eq!(rgba(x, y), image.0);
            }
            for (x, y) in [(0, 0), (0, h - 1), (w - 1, 0), (w - 1, h - 1)] {
                assert_eq!(rgba(x, y), 0);
            }
            for (x, y) in [
                (edge, edge), (edge, h - 1 - edge), (w - 1 - edge, edge), (w - 1 - edge, h - 1 - edge),
            ] {
                assert_eq!(rgba(x, y), mat.0);
            }
            for y in edge..h - edge {
                for x in edge..w - edge {
                    let p = rgba(x, y);
                    assert_eq!(p >> 24, 255, "зазор внутри рамки: {x}, {y}");
                    assert_eq!(p, rgba(w - 1 - x, h - 1 - y));
                }
            }
        }
        let tiny = PrintFrame::new(R::new(0, 0, 1, 1));
        assert_eq!((tiny.face.w, tiny.face.h), (1, 1));
    }

    #[test]
    fn photo_stack_copy_and_recolour_leave_original_untouched() {
        let t = tempfile::tempdir().unwrap();
        let orig = t.path().join("семья.jpg");
        image::RgbImage::from_fn(160, 100, |x, y| {
            image::Rgb([x as u8, y as u8, (x + y) as u8])
        })
        .save(&orig)
        .unwrap();
        let data = std::fs::read(&orig).unwrap();
        let dir = t.path().join("hikari/photos");
        let (names, n) = import_batch(vec![orig.clone()], 2, &dir);
        assert_eq!((names.len(), n), (1, 0));
        assert!(valid_name(&names[0]));
        assert_eq!(std::fs::read(&orig).unwrap(), data);
        std::fs::rename(&orig, t.path().join("переименовано.jpg")).unwrap();
        let mut key = PreviewKey {
            name: names[0].clone(),
            w: 64,
            h: 64,
            pixel: 1,
            tone: String::new(),
            ramp: [
                0xff202020, 0xff39393a, 0xff884030, 0xffc63441, 0xfffdd489, 0xffffffff,
            ],
        };
        let first = preview(&key, &dir).unwrap();
        key.tone = "palette".into();
        let recolor = preview(&key, &dir).unwrap();
        assert_ne!(first.px, recolor.px);
        let mut invalid = key.clone();
        invalid.name = "../переименовано.jpg".into();
        assert!(preview(&invalid, &dir).is_none());
        forget(&dir, &invalid.name);
        forget(&dir, &names[0]);
        assert!(!dir.join(&names[0]).exists());
        assert_eq!(
            std::fs::read(t.path().join("переименовано.jpg")).unwrap(),
            data
        );
    }
    #[test]
    fn photo_limits_and_save_roundtrip() {
        let mut w = Widget::new(1, "photo");
        assert!(w.photo.empty());
        w.photo.images = (0..MAX_STACK + 5).map(|_| make_name()).collect();
        w.photo.images.insert(0, "../../a.png".into());
        w.photo.pixel = 255;
        w.photo.tone = "other".into();
        w.photo.sanitize();
        assert_eq!(w.photo.images.len(), MAX_STACK);
        assert_eq!(w.photo.pixel, 4);
        assert_eq!(w.photo.interval_seconds(), 0);
        assert!(w.photo.tone.is_empty());
        crate::widgets::set_opt(&mut w, "photo_auto", "30");
        crate::widgets::set_opt(&mut w, "photo_tone", "tint");
        let saved = serde_json::to_string(&w).unwrap();
        let read: Widget = serde_json::from_str(&saved).unwrap();
        assert_eq!(read, w);
        let bad: Widget = serde_json::from_str(r#"{"kind":"photo","photo":"bad"}"#).unwrap();
        assert!(bad.photo.empty());
        assert!(!serde_json::to_string(&Widget::new(4, "media"))
            .unwrap()
            .contains("\"photo\""));
    }
    #[test]
    fn photo_intervals_migrate_and_remember_custom_minutes_per_widget() {
        for (old, secs) in [(0, 0), (5, 30), (15, 30), (30, 30), (60, 60)] {
            let w: Widget = serde_json::from_str(&format!(
                r#"{{"kind":"photo","photo":{{"interval":{old},"pixel":4}}}}"#
            )).unwrap();
            assert_eq!(w.photo.interval_seconds(), secs);
            assert_eq!(w.photo.pixel, 4);
        }
        let invalid: Widget = serde_json::from_str(
            r#"{"kind":"photo","photo":{"interval":[],"pixel":4}}"#
        ).unwrap();
        assert_eq!(invalid.photo.interval_seconds(), 0);
        assert_eq!(invalid.photo.pixel, 4);
        let mut a = Widget::new(1, "photo");
        let b = Widget::new(2, "photo");
        assert!(!a.photo.set_minutes(999));
        a.photo.set_interval_mode("custom");
        assert_eq!(a.photo.interval_seconds(), 60);
        assert!(a.photo.set_minutes(999));
        assert_eq!(a.photo.interval_seconds(), 59_940);
        assert!(!a.photo.set_minutes(1000));
        assert!(!a.photo.set_minutes(0));
        assert_eq!(a.photo.interval_seconds(), 59_940);
        a.photo.set_interval_mode("0");
        assert_eq!(a.photo.interval_seconds(), 0);
        assert_eq!(b.photo.minutes(), 1);
        let mut a: Widget = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        a.photo.set_interval_mode("custom");
        assert_eq!(a.photo.interval_seconds(), 59_940);
        let over: Widget = serde_json::from_str(
            r#"{"kind":"photo","photo":{"interval":"custom","customMinutes":100000,"pixel":4}}"#
        ).unwrap();
        assert_eq!(over.photo.interval_seconds(), 59_940);
        assert_eq!(over.photo.pixel, 4);
    }

    #[test]
    fn photo_custom_input_accepts_only_whole_bounded_minutes() {
        for (text, want) in [
            ("1", Some(1)), ("001", Some(1)), ("999", Some(999)), ("0", None),
            ("000", None), ("1000", None), ("-1", None), ("1.5", None),
            ("1min", None), ("", None), ("١٢", None), (" 8", None),
        ] { assert_eq!(photo_minutes(text), want, "{text}"); }
    }

    #[test]
    fn photo_external_restore_and_cloned_album_never_unlink_without_last_explicit_removal() {
        let dir = tempfile::tempdir().unwrap();
        let a = make_name();
        let b = make_name();
        for n in [&a, &b] {
            std::fs::write(dir.path().join(n), b"fixture").unwrap();
        }
        let mut r = Runtime::default();
        let external = Settings::default();
        // Новая/восстановленная конфигурация не содержит стопку: ни один файл не трогать.
        r.finalize_in(&external, dir.path());
        assert!(dir.path().join(&a).exists());
        assert!(dir.path().join(&b).exists());
        let mut with_copy = external.clone();
        let mut w = Widget::new(9, "photo");
        w.photo.images = vec![a.clone()];
        with_copy.widgets = vec![w];
        // Было явное удаление из одного виджета, но есть ссылка в продублированном.
        r.mark_removal(std::slice::from_ref(&a));
        r.finalize_in(&with_copy, dir.path());
        assert!(dir.path().join(&a).exists());
        // Последнее явное удаление a; b не назван и остаётся, хоть его тоже нет в конфиге.
        r.mark_removal(std::slice::from_ref(&a));
        r.finalize_in(&external, dir.path());
        assert!(!dir.path().join(a).exists());
        assert!(dir.path().join(b).exists());
        assert!(!r.has_removals());
    }
    #[test]
    fn photo_expired_deadline_does_not_spin_when_hidden() {
        let mut r = Runtime::default();
        r.pages.insert(
            4,
            Page {
                until: Some(Instant::now() - Duration::from_secs(2)),
                ..Default::default()
            },
        );
        assert_eq!(r.next_ms(1000), 1000);
        r.pages.get_mut(&4).unwrap().until = Some(Instant::now() + Duration::from_millis(150));
        assert!(r.next_ms(1000) <= 150);
    }
    #[test]
    fn photo_scroll_drops_burst_without_extending_dots_or_deferring_frames() {
        let images = ["one", "two", "three"].map(String::from);
        let mut p = Page::default();
        let t = Instant::now();
        assert!(!input_step(&mut p, &images[..1], 1, t, PhotoStep::Scroll));
        assert!(p.last_scroll_step.is_none());
        assert!(input_step(&mut p, &images, 1, t, PhotoStep::Scroll));
        assert_eq!((p.index, p.until), (1, Some(t + DOTS)));
        for ms in [1, 10, 25, 50, 100, 199] {
            assert!(!input_step(&mut p, &images, 1, t + Duration::from_millis(ms), PhotoStep::Scroll));
            assert_eq!((p.index, p.until), (1, Some(t + DOTS)));
        }
        let mut other = Page::default();
        assert!(input_step(&mut other, &images, 1, t + Duration::from_millis(199), PhotoStep::Scroll));
        assert!(input_step(&mut p, &images, 1, t + SCROLL_GAP, PhotoStep::Scroll));
        assert_eq!(p.index, 2);
        // Пауза не содержит очереди: следующий настоящий медленный щелчок один.
        assert!(input_step(&mut p, &images, 1, t + 3 * SCROLL_GAP, PhotoStep::Scroll));
        assert_eq!(p.index, 0);
        // Свайп и автосмена не зависят от ограничителя колеса.
        assert!(input_step(&mut p, &images, 1, t + 3 * SCROLL_GAP, PhotoStep::Swipe));
        assert!(step(&mut p, &images, 1, t + 3 * SCROLL_GAP));
        assert_eq!(p.index, 2);
        assert_eq!(p.last_scroll_step, Some(t + 3 * SCROLL_GAP));
    }

    #[test]
    fn photo_touchpad_retains_fractional_input_and_clears_on_stop() {
        use crate::widget_music_pages::MusicPages;

        let images = ["one", "two", "three"].map(String::from);
        let mut p = Page::default();
        let mut axis = MusicPages::default();
        let t = Instant::now();
        for (ms, delta, stop, index) in [
            (0, 8.0, false, 0), (10, 8.0, false, 0), (20, 0.0, true, 0),
            (25, 8.0, false, 0), (30, 8.0, false, 0), (45, 8.0, false, 1),
            (60, 0.0, true, 1), (70, 24.0, true, 1),
            (250, 12.0, false, 1), (270, 12.0, true, 2),
        ] {
            let now = t + Duration::from_millis(ms);
            if let Some(dir) = axis.axis((1, 1), delta, 24.0, true, stop, now) {
                input_step(&mut p, &images, if dir != 0 { 1 } else { -1 }, now, PhotoStep::Scroll);
            }
            assert_eq!(p.index, index, "event at {ms} ms");
        }
    }

    #[test]
    fn photo_cycles_shows_feedback_and_disarms() {
        let v = vec!["a".into(), "b".into(), "c".into()];
        let now = Instant::now();
        let mut p = Page {
            armed: true,
            ..Default::default()
        };
        assert!(step(&mut p, &v, -1, now));
        assert_eq!(p.index, 2);
        assert!(!p.armed);
        assert_eq!(p.until, Some(now + Duration::from_secs(3)));
        assert!(step(&mut p, &v, 1, now));
        assert_eq!(p.index, 0);
        assert!(!step(&mut p, &v[0..1], 1, now));
    }
    #[test]
    fn photo_accepts_only_local_uris_and_skips_non_images() {
        let p=uri_paths("file:///tmp/%D1%8F.png\r\nfile://localhost/tmp/a.jpg\nhttps://x/item.jpg\nfile://server/tmp/not-local.png\n# comment\n");
        assert_eq!(
            p,
            vec![PathBuf::from("/tmp/я.png"), PathBuf::from("/tmp/a.jpg")]
        );
        let dest = tempfile::tempdir().unwrap();
        let bad = dest.path().join("bad.png");
        std::fs::write(&bad, b"not a photo").unwrap();
        assert_eq!(
            import_batch(
                vec![bad, PathBuf::from("/dev/zero")],
                BATCH,
                &dest.path().join("files")
            ),
            (Vec::new(), 2)
        );
    }
}
