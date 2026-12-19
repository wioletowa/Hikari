// Выбор обоев (Modal::Walls, #11): сетка миниатюр папки обоев (wallDir; пусто — ~/Pictures/Wallpapers,
// папка текущих обоев или ~/Pictures), первая клетка — пиксельные из палитры, за ней — вложенные
// папки (щелчок — войти, «вверх» в шапке — назад), потом картинки. В режиме «папка» шапка ещё
// предлагает сделать открытую папку папкой обоев. Папку читает одна
// нить, миниатюры — другая, через кеш миниатюр (hikari-px icons::thumb): сперва видимые
// строки, потом по две соседних, в памяти — не больше нескольких десятков. Щелчок ставит обои и
// возвращает в настройки, если выбор открыли оттуда; закрылся — миниатюры отпущены.

use crate::app::{App, Modal, Msg, SKind, State};
use crate::config;
use crate::font::PX;
use crate::gfx::{BoxStyle, Img, R};
use crate::ui::{Act, Cur, Field, Tone, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};

const SIZE: (i32, i32) = (780, 574);
const COLS: usize = 4;
const ROWS: usize = 4;
/// клетка 16:9 и зазор между клетками
const TW: i32 = 172;
const TH: i32 = 97;
const GAP: i32 = 12;
/// откуда начинается сетка
const GX: i32 = 25;
const GY: i32 = 90;
/// больше картинок из одной папки не показываем
const MAX: usize = 500;
/// строк про запас сверху и снизу видимых
const SPARE: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Grid,
    Mosaic,
    Search,
}

impl Layout {
    fn from(id: &str) -> Self {
        match id {
            "mosaic" => Self::Mosaic,
            "search" => Self::Search,
            _ => Self::Grid,
        }
    }
    fn span(self) -> (usize, usize) {
        match self {
            Self::Grid => (COLS, ROWS),
            Self::Mosaic => (6, 2),
            Self::Search => (4, 1),
        }
    }
    fn window(self, top: usize, n: usize, spare: usize) -> std::ops::Range<usize> {
        let (cols, rows) = self.span();
        (top.saturating_sub(spare) * cols).min(n)..((top + rows + spare) * cols).min(n)
    }
    fn max_top(self, n: usize) -> usize {
        let (cols, rows) = self.span();
        n.div_ceil(cols).saturating_sub(rows)
    }
}

pub(crate) fn size(s: &config::Settings, output_w: i32) -> (i32, i32) {
    match Layout::from(&s.walls_layout) {
        Layout::Grid => SIZE,
        Layout::Mosaic => (780.min((output_w - 12).max(340)), 207),
        Layout::Search => (820.min((output_w - 12).max(340)), 254),
    }
}

fn matching(tiles: &[PathBuf], dirs: usize, layout: Layout, query: &str) -> Arc<[usize]> {
    let query = query.to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    if terms.is_empty() {
        if layout == Layout::Grid || tiles.is_empty() {
            return (0..tiles.len()).collect();
        }
        // Keep the storefront image-first, without hiding folders or the palette.
        let files = (1 + dirs).min(tiles.len());
        return (files..tiles.len())
            .chain(1..files)
            .chain(std::iter::once(0))
            .collect();
    }
    tiles
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(i, p)| {
            let name = file_name(p).to_lowercase();
            terms.iter().all(|q| name.contains(*q)).then_some(i)
        })
        .collect()
}

/// очередь нити миниатюр: первая видимая строка, что уже сделано, пора ли выйти
struct Q {
    top: usize,
    layout: Layout,
    order: Arc<[usize]>,
    have: Vec<bool>,
    stop: bool,
}

struct Worker(Arc<(Mutex<Q>, Condvar)>);

impl Drop for Worker {
    fn drop(&mut self) {
        if let Ok(mut q) = self.0 .0.lock() {
            q.stop = true;
        }
        self.0 .1.notify_all();
    }
}

#[derive(Default)]
pub struct Walls {
    /// номер открытия: ответы прошлого открытия выбрасываются
    pub gen: u64,
    pub dir: PathBuf,
    /// клетки: 0 — пиксельные из палитры, дальше вложенные папки (dirs штук), потом картинки;
    /// пусто, пока нить читает папку. Тот же список у нити миниатюр
    pub tiles: Arc<[PathBuf]>,
    pub dirs: usize,
    order: Arc<[usize]>,
    query: Field,
    search_focus: bool,
    /// выбираем папку обоев (кнопка «эта папка» в шапке), а не картинку
    pub dir_mode: bool,
    pub thumbs: HashMap<usize, Option<Rc<Img>>>,
    /// клетка под клавиатурой
    pub cur: usize,
    /// первая видимая строка
    pub top: usize,
    /// открыт из настроек: туда и вернуться
    pub back: bool,
    /// сколько картинок не поместилось в MAX
    pub more: usize,
    worker: Option<Worker>,
}

/// папка обоев: своя из настроек (wallDir), иначе Wallpapers в «Изображениях», папка текущих
/// обоев, сами «Изображения», дом. Трогает диск (сетевая папка может думать): только в нити
fn dir(wall_dir: &str, cur: Option<&Path>) -> PathBuf {
    let own = hikari_px::paths::expand(wall_dir);
    if !wall_dir.trim().is_empty() && own.is_dir() {
        return own;
    }
    let pics = Some(hikari_px::paths::pictures())
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| config::home().join("Pictures"));
    if let Some(d) = ["Wallpapers", "wallpapers", "Wallpaper", "wallpaper"]
        .iter()
        .map(|n| pics.join(n))
        .find(|d| d.is_dir())
    {
        return d;
    }
    if let Some(d) = cur
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .filter(|d| d.is_dir())
    {
        return d;
    }
    if pics.is_dir() {
        pics
    } else {
        config::home()
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// вложенные папки и картинки, которые шелл декодирует сам (без скрытых), по имени «естественно»;
/// сколько картинок отброшено сверх MAX
fn list(dir: &Path, newest: bool) -> (Vec<PathBuf>, Vec<PathBuf>, usize) {
    let all: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| !file_name(p).starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    let sort = |v: &mut Vec<PathBuf>| {
        v.sort_by(|a, b| {
            hikari_px::paths::natural(&file_name(a).to_lowercase(), &file_name(b).to_lowercase())
        })
    };
    let mut dirs: Vec<PathBuf> = all.iter().filter(|p| p.is_dir()).cloned().collect();
    sort(&mut dirs);
    dirs.truncate(MAX);
    let mut v: Vec<PathBuf> = all
        .into_iter()
        .filter(|p| crate::wall::decodable(p) && p.is_file())
        .collect();
    if newest {
        // сначала новые: по времени изменения файла
        let t = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let mut tv: Vec<(Option<std::time::SystemTime>, PathBuf)> =
            v.into_iter().map(|p| (t(&p), p)).collect();
        tv.sort_by(|a, b| b.0.cmp(&a.0));
        v = tv.into_iter().map(|x| x.1).collect();
    } else {
        sort(&mut v);
    }
    let more = v.len().saturating_sub(MAX);
    v.truncate(MAX);
    (dirs, v, more)
}

/// клетки строк top.. (видимых) и по spare строк сверху и снизу
#[cfg(test)]
fn window(top: usize, n: usize, spare: usize) -> std::ops::Range<usize> {
    Layout::Grid.window(top, n, spare)
}

/// миниатюра под клетку: обрезка по центру до 16:9 и уменьшение ровно до размера окна клетки
fn make(p: &Path) -> Option<Img> {
    let mtime = std::fs::metadata(p).ok()?.mtime();
    let t = crate::icons::thumb(p, mtime, 192)?;
    let (w, h) = ((TW - 6) as u32, (TH - 6) as u32);
    // наибольший кусок с пропорциями клетки, как обои «заполнить»
    let (x, y, cw, ch) = crate::wall::cover_rect(t.width(), t.height(), w, h);
    let crop = image::imageops::crop_imm(&t, x, y, cw, ch).to_image();
    let r = image::imageops::resize(&crop, w, h, image::imageops::FilterType::Triangle);
    Some(crate::icons::from_rgba(&r))
}

/// нить миниатюр: берёт несделанную клетку (видимые строки, потом запасные), ждёт, когда окно
/// сдвинут; send — отдать готовую (false — получателя нет, выйти)
fn spawn(
    tiles: Arc<[PathBuf]>,
    q: Arc<(Mutex<Q>, Condvar)>,
    send: impl Fn(usize, Option<Img>) -> bool + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("walls".into())
        .spawn(move || {
            let mut made = 0;
            loop {
                let i = {
                    let (m, cv) = &*q;
                    let Ok(mut g) = m.lock() else { return };
                    loop {
                        if g.stop {
                            hikari_px::trim_heap();
                            return;
                        }
                        let (top, n) = (g.top, g.order.len());
                        if let Some(i) = g
                            .layout
                            .window(top, n, 0)
                            .chain(g.layout.window(top, n, SPARE))
                            .map(|j| g.order[j])
                            .find(|&i| !g.have[i])
                        {
                            g.have[i] = true;
                            break i;
                        }
                        // делать нечего: память больших декодов — системе, пока ждём
                        if made > 0 {
                            made = 0;
                            hikari_px::trim_heap();
                        }
                        let Ok(n) = cv.wait(g) else { return };
                        g = n;
                    }
                };
                if !send(i, make(&tiles[i])) {
                    return;
                }
                made += 1;
                if made % 8 == 0 {
                    hikari_px::trim_heap();
                }
            }
        });
}

fn tile_rect(i: usize, top: usize) -> Option<R> {
    let row = i / COLS;
    if row < top || row >= top + ROWS {
        return None;
    }
    let (c, r) = ((i % COLS) as i32, (row - top) as i32);
    Some(R::new(GX + c * (TW + GAP), GY + r * (TH + GAP), TW, TH))
}

pub(crate) fn layout_buttons(ui: &mut Ui, r: R, id: &str) {
    let choices = [
        ("grid", crate::tf!("Сетка", "Grid")),
        ("mosaic", crate::tf!("Мозаика", "Mosaic")),
        ("search", crate::tf!("Поиск", "Search cards")),
    ];
    let bw = (r.w - 8) / 3;
    for (i, (key, label)) in choices.into_iter().enumerate() {
        let label = if bw < 90 && key == "search" {
            crate::tf!("Поиск", "Search")
        } else {
            label
        };
        ui.button(
            R::new(r.x + i as i32 * (bw + 4), r.y, bw, r.h),
            &label,
            "",
            Tone::Plain,
            Layout::from(id) == Layout::from(key),
            true,
            Act::WallsLayout(key),
        );
    }
}

fn compact_tiles(fr: R, layout: Layout) -> impl Iterator<Item = R> {
    let (cols, rows) = layout.span();
    let gap = if layout == Layout::Mosaic { 6 } else { 10 };
    let width = (fr.w - 24 - (cols as i32 - 1) * gap) / cols as i32;
    let height = if layout == Layout::Mosaic { 72 } else { 163 };
    let top = if layout == Layout::Mosaic { 38 } else { 56 };
    (0..cols * rows).map(move |i| {
        R::new(
            12 + (i % cols) as i32 * (width + gap),
            top + (i / cols) as i32 * (height + gap),
            width,
            height,
        )
    })
}

// A small fixed set of scanline clips rounds the picture without a second image or blur pass.
fn rounded_image(ui: &mut Ui, r: R, img: &Img) {
    let strips = [
        (r.y, 1, 4),
        (r.y + 1, 2, 2),
        (r.y + 3, r.h - 6, 0),
        (r.bottom() - 3, 2, 2),
        (r.bottom() - 1, 1, 4),
    ];
    for (y, h, inset) in strips {
        ui.cv.push_clip(R::new(r.x + inset, y, r.w - 2 * inset, h));
        ui.cv.image_fast(img, r);
        ui.cv.pop_clip();
    }
}

fn compact(ui: &mut Ui, st: &State, fr: R, layout: Layout, frame: bool) {
    let t = ui.t;
    let wl = &st.walls;
    if frame {
        ui.cv.smooth_rect(fr, 15.0, t.bg, t.border, 1.0);
    }
    let header_w = fr.w - if wl.dir_mode { 180 } else { 24 };
    if layout == Layout::Search {
        ui.field(
            R::new(12, 12, header_w, 32),
            &wl.query,
            &crate::tf!("Поиск обоев…", "Search wallpapers…"),
            wl.search_focus,
            false,
            Act::WallsSearch,
        );
    } else {
        ui.text_in(
            PX,
            R::new(13, 7, header_w, 25),
            &crate::tf!("Обои", "Wallpaper"),
            t.text_hi,
        );
    }
    // Folder selection is a separate flow launched explicitly from Settings.
    // The ordinary Super+T picker needs no subheader, footer or navigation chrome.
    if wl.dir_mode {
        ui.ghost(R::new(fr.right() - 153, 11, 23, 22), "up", Act::WallsUp);
        ui.button(
            R::new(fr.right() - 126, 11, 114, 24),
            &crate::tf!("Эта папка", "Use this folder"),
            "",
            Tone::Primary,
            false,
            !wl.tiles.is_empty(),
            Act::WallsHere,
        );
    }
    let own = crate::wall::own(&st.set);
    ui.zone(
        R::new(10, 37, fr.w - 20, fr.h - 43),
        Act::WallsScroll,
        Cur::Default,
    );
    let visible = layout.window(wl.top, wl.order.len(), 0);
    for (r, &i) in compact_tiles(fr, layout).zip(&wl.order[visible]) {
        let selected = wl.cur == i;
        let active = if i == 0 {
            own.is_none()
        } else {
            own.as_deref() == Some(wl.tiles[i].as_path())
        };
        let line = if selected {
            t.red
        } else if active {
            t.ember
        } else if ui.hover(r) {
            t.text_dim
        } else {
            t.border
        };
        ui.cv.smooth_rect(
            r,
            8.0,
            if selected { t.surface_hi } else { t.code_bg },
            if layout == Layout::Mosaic && !selected && !active && !ui.hover(r) {
                t.bg
            } else {
                line
            },
            1.0,
        );
        let picture = if layout == Layout::Search {
            let w = (r.w * 2 / 3).max(16);
            R::new(r.x + (r.w - w) / 2, r.y + 13, w, r.h - 44)
        } else {
            r.inset(if selected || active { 2 } else { 1 })
        };
        if let Some(Some(img)) = wl.thumbs.get(&i) {
            let photo = if layout == Layout::Search {
                let h = picture.h.min(picture.w * 9 / 16);
                R::new(picture.x, picture.y + (picture.h - h) / 2, picture.w, h)
            } else {
                picture
            };
            rounded_image(ui, photo, img);
        } else {
            ui.cv.icon_in(
                if i > 0 && i <= wl.dirs {
                    "folder"
                } else {
                    "image"
                },
                picture,
                2,
                t.text_dim,
            );
        }
        if layout == Layout::Search {
            let title = if i == 0 {
                crate::tf!("Из палитры", "From palette")
            } else {
                file_name(&wl.tiles[i])
            };
            let label = R::new(r.x + 6, r.bottom() - 23, r.w - 12, 18);
            let tw = ui.f.width(PX, &title).min(label.w);
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(label.x + (label.w - tw) / 2, label.y, tw, label.h),
                &title,
                t.text,
            );
        }
        ui.zone(r, Act::WallPick(i), Cur::Pointer);
    }
    if wl.order.is_empty() {
        let text = if wl.tiles.is_empty() {
            crate::tf!("Читаю папку…", "Reading folder…")
        } else {
            crate::tf!("Нет совпадений", "No matching wallpapers")
        };
        ui.text_center(PX, R::new(12, 80, fr.w - 24, 30), &text, t.text_dim);
    }
}

pub(crate) fn island_mosaic(ui: &mut Ui, st: &State, w: i32, h: i32) {
    compact(ui, st, R::new(0, 0, w, h), Layout::Mosaic, false);
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let layout = Layout::from(&st.set.walls_layout);
    if layout != Layout::Grid {
        compact(ui, st, R::new(0, 0, w - 6, h - 6), layout, true);
        return;
    }
    let t = ui.t;
    let wl = &st.walls;
    let loading = wl.tiles.is_empty();
    let fr = R::new(0, 0, w - 6, h - 6);
    ui.frame(fr, false);
    // путь папки — в шапке, как есть (не переводится)
    ui.header(
        R::new(1, 1, fr.w - 2, 30),
        "image",
        "обои",
        &hikari_px::paths::pretty(&wl.dir),
    );
    ui.ghost(R::new(fr.right() - 28, 5, 24, 22), "close", Act::WallsBack);
    // папка — как есть (путь не переводится), кнопки справа: «вверх» и (режим «папка») «эта папка»
    let up_w = ui.w(PX, "вверх") + 36;
    let here_w = if wl.dir_mode {
        ui.w(PX, "эта папка") + 36
    } else {
        0
    };
    let mut bx = fr.right() - GX;
    if wl.dir_mode {
        bx -= here_w;
        ui.button(
            R::new(bx, 48, here_w, 26),
            "эта папка",
            "check",
            Tone::Primary,
            false,
            !loading,
            Act::WallsHere,
        );
        bx -= 8;
    }
    bx -= up_w;
    ui.button(
        R::new(bx, 48, up_w, 26),
        "вверх",
        "up",
        Tone::Plain,
        false,
        wl.dir.parent().is_some(),
        Act::WallsUp,
    );
    let sort = if st.set.walls_sort == "name" {
        "по имени"
    } else {
        "сначала новые"
    };
    let sort_w = ui.w(PX, sort) + 36;
    bx -= sort_w + 8;
    ui.button(
        R::new(bx, 48, sort_w, 26),
        sort,
        "menu",
        Tone::Ghost,
        false,
        true,
        Act::WallsSort,
    );
    // слева — как показывать: окраска и пиксели, как во вкладке «обои»
    let s = &st.set;
    let room = bx - GX - 12;
    let tw = (room * 5 / 9).min(240);
    crate::settings::opt_btn(
        ui,
        R::new(GX, 48, tw, 26),
        "окраска",
        crate::widgets::name_of(crate::wall::TONES, &s.wall_tone),
        Act::Drop("wall_tone"),
    );
    let c = crate::wall::cell(s.wall_pixel);
    let ct = if c == 1 {
        crate::i18n::tr("как есть").to_string()
    } else {
        format!("{c} px")
    };
    ui.slider(
        R::new(GX + tw + 12, 38, (room - tw - 12).max(80), 40),
        "пиксели",
        (s.wall_pixel as f32 - 1.0) / 7.0,
        &ct,
        7,
        Act::SSlider("wall_pixel", 1.0, 8.0, 7),
    );
    // сетка: под клетками — зона для колеса
    let grid = R::new(
        GX,
        GY,
        COLS as i32 * (TW + GAP) - GAP,
        ROWS as i32 * (TH + GAP) - GAP,
    );
    ui.zone(grid, Act::WallsScroll, Cur::Default);
    let own = crate::wall::own(&st.set);
    let mut hovered = None;
    for &i in &wl.order[Layout::Grid.window(wl.top, wl.order.len(), 0)] {
        let Some(r) = tile_rect(i, wl.top) else {
            continue;
        };
        let folder = i >= 1 && i <= wl.dirs;
        let on = if i == 0 {
            own.is_none()
        } else {
            own.as_deref() == Some(wl.tiles[i].as_path())
        };
        let hov = ui.hover(r);
        if hov {
            hovered = Some(i);
        }
        ui.cv.pxbox(
            r,
            &BoxStyle::new(
                t.code_bg,
                if on {
                    t.red
                } else if hov {
                    t.text_dim
                } else {
                    t.border
                },
            )
            .shadow(if hov { 2 } else { 0 }),
        );
        let inner = r.inset(3);
        if folder {
            ui.cv.icon_in(
                "folder",
                R::new(inner.x, inner.y, inner.w, inner.h - 18),
                4,
                if hov { t.red } else { t.text_dim },
            );
            let band = R::new(inner.x, inner.bottom() - 18, inner.w, 18);
            ui.cv.fill(band, t.bg.alpha(0.78));
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(band.x + 6, band.y, band.w - 8, band.h),
                &file_name(&wl.tiles[i]),
                t.text,
            );
            if wl.cur == i {
                ui.cv
                    .outline(R::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6), t.ember, 1);
            }
            ui.zone(r, Act::WallPick(i), Cur::Pointer);
            continue;
        }
        match wl.thumbs.get(&i) {
            Some(Some(img)) => ui.cv.image(img, inner.x, inner.y, 1.0),
            // не вышло (битая или огромная): значок, щёлкнуть всё равно можно
            Some(None) => ui.cv.icon_in("image", inner, 2, t.text_faint),
            None => ui.cv.icon_in("image", inner, 2, t.border),
        }
        if i == 0 {
            // пиксельные: подпись на полосе внизу
            let band = R::new(inner.x, inner.bottom() - 18, inner.w, 18);
            ui.cv.fill(band, t.bg.alpha(0.78));
            ui.text_in(
                PX,
                R::new(band.x + 6, band.y, band.w - 8, band.h),
                "из палитры",
                t.text,
            );
        }
        if on {
            ui.cv
                .fill(R::new(inner.right() - 17, inner.y + 2, 15, 15), t.red);
            ui.cv
                .icon("check", inner.right() - 13, inner.y + 6, 1, t.on_accent);
        }
        if wl.cur == i {
            ui.cv
                .outline(R::new(r.x - 3, r.y - 3, r.w + 6, r.h + 6), t.ember, 1);
        }
        ui.zone(r, Act::WallPick(i), Cur::Pointer);
    }
    if loading {
        ui.text_center(
            PX,
            R::new(grid.x, GY + TH + GAP, grid.w, 24),
            "читаю папку…",
            t.text_faint,
        );
    } else if wl.tiles.len() == 1 {
        ui.text_center(
            PX,
            R::new(grid.x, GY + TH + GAP, grid.w, 24),
            "в папке нет картинок (png, jpg, webp) и папок",
            t.text_faint,
        );
        ui.text_center(
            PX,
            R::new(grid.x, GY + TH + GAP + 24, grid.w, 24),
            "«вверх» — на уровень выше",
            t.text_faint,
        );
    }
    // полоса прокрутки, если строк больше, чем видно
    let rows = wl.tiles.len().div_ceil(COLS);
    if rows > ROWS {
        let tr = R::new(grid.right() + 9, GY, 4, grid.h);
        ui.cv.fill(tr, t.border.fade(0.5));
        let th = (tr.h * ROWS as i32 / rows as i32).max(12);
        let ty = tr.y + (tr.h - th) * wl.top as i32 / (rows - ROWS) as i32;
        ui.cv.fill(R::new(tr.x, ty, 4, th), t.red);
    }
    // низ: имя картинки под курсором (или под клавиатурой), подсказка
    let fy = fr.bottom() - 34;
    ui.cv.fill(R::new(1, fy - 8, fr.w - 2, 1), t.border);
    let name = match hovered.unwrap_or(wl.cur) {
        _ if loading => String::new(),
        0 => crate::i18n::tr("пиксельные из палитры").to_string(),
        i => wl.tiles.get(i).map(|p| file_name(p)).unwrap_or_default(),
    };
    ui.cv
        .text_in(ui.f, PX, R::new(GX, fy, fr.w / 2, 24), &name, t.text);
    let hint = if wl.more > 0 {
        crate::tf!(
            "показаны первые {}, ещё {}",
            "the first {} shown, {} more",
            MAX,
            wl.more
        )
    } else {
        crate::i18n::tr("Enter — поставить или войти, Backspace — вверх, Esc — закрыть").to_string()
    };
    ui.cv.text_right(
        ui.f,
        PX,
        R::new(fr.w / 2, fy, fr.w / 2 - GX, 24),
        &hint,
        t.text_faint,
    );
    crate::dropdown::draw(ui, st, &SKind::Modal, w, h);
}

impl State {
    pub(crate) fn walls_on_island(&self) -> bool {
        self.island_mosaic_width.is_some() && self.popup_is("island")
    }

    fn walls_opened(&self) -> bool {
        self.modal == Some(Modal::Walls) || self.walls_on_island()
    }
}

impl App {
    /// открыть выбор (или закрыть, если открыт): back — из настроек, вернуться туда; dir_mode —
    /// выбрать папку обоев, а не картинку
    pub fn walls_open(&mut self, back: bool, dir_mode: bool) {
        if self.st.walls_opened() {
            self.walls_back();
            return;
        }
        let out = self.focus_out();
        if !back && !dir_mode && self.open_mosaic_in_island(&out) {
            return;
        }
        self.walls_start(back, dir_mode, None);
    }

    fn open_mosaic_in_island(&mut self, out: &str) -> bool {
        if self.st.set.walls_layout != "mosaic" || !crate::island::on(&self.st.set)
            || self.st.locked || self.st.bar_hidden
            || (self.st.game.fullscreen && !self.st.peek.on && self.focus_out() == out)
            || !self.surfs.values().any(|s| s.kind == SKind::Bar && s.output == out && !s.closing)
        {
            return false;
        }
        self.close_popup_now();
        let (ow, _) = self.output_size(out);
        let shell = 2 * crate::island::EAR + crate::bar::SHADE;
        self.st.island_mosaic_committed = false;
        self.st.island_mosaic_width = Some(size(&self.st.set, ow - shell).0 & !1);
        self.open_popup("island", out, ow / 2);
        if !self.st.walls_on_island() {
            self.st.island_mosaic_width = None;
            return false;
        }
        self.walls_start(false, false, None);
        true
    }

    /// открыть (уже открытый — заново, на новой папке): папку читает нить, клетки придут в
    /// walls_listed. Wayland-нить диск не ждёт: в ~/Pictures бывают тысячи фото, папка — сетевой
    fn walls_start(&mut self, back: bool, dir_mode: bool, go: Option<PathBuf>) {
        if !self.st.walls_opened() {
            self.toggle_modal(Modal::Walls);
            if !self.st.walls_opened() {
                return;
            }
        }
        let gen = self.st.walls.gen + 1;
        let shown = go.clone().unwrap_or_default();
        self.st.walls = Walls {
            gen,
            back,
            dir_mode,
            dir: shown,
            search_focus: Layout::from(&self.st.set.walls_layout) == Layout::Search,
            ..Default::default()
        };
        // последняя открытая папка, если она ещё есть; иначе папка обоев
        let last = hikari_px::paths::expand(&self.st.set.wall_last_dir);
        let wd = if !self.st.set.wall_last_dir.is_empty() && last.is_dir() {
            self.st.set.wall_last_dir.clone()
        } else {
            self.st.set.wall_dir.clone()
        };
        let (cur, tx, newest) = (
            crate::wall::own(&self.st.set),
            self.tx.clone(),
            self.st.set.walls_sort != "name",
        );
        let _ = std::thread::Builder::new()
            .name("walls-list".into())
            .spawn(move || {
                let d = go.unwrap_or_else(|| dir(&wd, cur.as_deref()));
                let (dirs, files, more) = list(&d, newest);
                let _ = tx.send(Msg::WallsListed(gen, d, dirs, files, more));
                // кеш миниатюр: убрать старое (раз в сутки), уже после списка
                crate::icons::thumbs_tidy();
            });
        self.dirty_panels();
    }

    /// папка прочитана: клетки, текущие обои под клавиатурой и видны, нить миниатюр — с их строк
    pub fn walls_listed(
        &mut self,
        gen: u64,
        dir: PathBuf,
        dirs: Vec<PathBuf>,
        files: Vec<PathBuf>,
        more: usize,
    ) {
        if gen != self.st.walls.gen || !self.st.walls_opened() {
            return;
        }
        // клетка 0 — пиксельные из палитры: пути нет, миниатюра рисуется здесь же
        // запомнить, где были (сохранится само; пересобирать тему ради этого незачем)
        self.st.set.wall_last_dir = hikari_px::paths::pretty(&dir);
        let nd = dirs.len();
        let tiles: Arc<[PathBuf]> = std::iter::once(PathBuf::new())
            .chain(dirs)
            .chain(files)
            .collect();
        let own = crate::wall::own(&self.st.set);
        let cur = own
            .and_then(|p| {
                tiles
                    .iter()
                    .skip(1 + nd)
                    .position(|t| *t == p)
                    .map(|i| i + 1 + nd)
            })
            .unwrap_or(0);
        let layout = Layout::from(&self.st.set.walls_layout);
        let query = std::mem::take(&mut self.st.walls.query);
        let search_focus = self.st.walls.search_focus;
        let order = matching(&tiles, nd, layout, &query.text);
        let cur = if !order.contains(&cur) || (cur == 0 && layout != Layout::Grid) {
            order.first().copied().unwrap_or(0)
        } else {
            cur
        };
        let pos = order.iter().position(|&i| i == cur).unwrap_or(0);
        let (cols, rows) = layout.span();
        let top = (pos / cols + 1)
            .saturating_sub(rows)
            .min(layout.max_top(order.len()));
        // миниатюры нужны только картинкам: палитра рисуется здесь, у папок — значок
        let mut have = vec![false; tiles.len()];
        for h in have.iter_mut().take(1 + nd) {
            *h = true;
        }
        let q = Arc::new((
            Mutex::new(Q {
                top,
                layout,
                order: order.clone(),
                have,
                stop: false,
            }),
            Condvar::new(),
        ));
        let tx = self.tx.clone();
        spawn(tiles.clone(), q.clone(), move |i, img| {
            tx.send(Msg::WallThumb(gen, i, img)).is_ok()
        });
        let (back, dir_mode) = (self.st.walls.back, self.st.walls.dir_mode);
        let t = &self.st.t;
        let pal = crate::wall::generate(t.bg, t.red, t.border, t.light);
        let small = image::imageops::resize(
            &pal,
            (TW - 6) as u32,
            (TH - 6) as u32,
            image::imageops::FilterType::Nearest,
        );
        let mut thumbs = HashMap::new();
        thumbs.insert(0, Some(Rc::new(crate::icons::from_rgba(&small))));
        self.st.walls = Walls {
            gen,
            dir,
            tiles,
            dirs: nd,
            order,
            query,
            search_focus,
            dir_mode,
            cur,
            top,
            back,
            more,
            thumbs,
            worker: Some(Worker(q)),
        };
        self.dirty_panels();
    }

    /// закрыть; открыт из настроек — вернуться на вкладку «обои»
    pub fn walls_back(&mut self) {
        let back = self.st.walls.back;
        if self.st.walls_on_island() { self.close_popup(); } else { self.close_modal(); }
        if back {
            self.open_settings_tab("wall");
        }
    }

    /// отпустить миниатюры и нить (close_modal)
    pub fn walls_free(&mut self) {
        let gen = self.st.walls.gen;
        self.st.walls = Walls {
            gen,
            ..Default::default()
        };
        hikari_px::trim_heap();
    }

    pub fn walls_thumb(&mut self, gen: u64, i: usize, img: Option<Img>) {
        let opened = self.st.walls_opened();
        let wl = &mut self.st.walls;
        if !opened || gen != wl.gen {
            return;
        }
        let layout = Layout::from(&self.st.set.walls_layout);
        if wl.order[layout.window(wl.top, wl.order.len(), SPARE)].contains(&i) {
            wl.thumbs.insert(i, img.map(Rc::new));
            // запасные строки не видны: перерисовывать нечего
            if wl.order[layout.window(wl.top, wl.order.len(), 0)].contains(&i) {
                self.dirty_panels();
            }
        } else if let Some(w) = &wl.worker {
            // пока делалась, её прокрутили из виду: понадобится — сделается снова
            if let Ok(mut q) = w.0 .0.lock() {
                q.have[i] = false;
            }
        }
    }

    /// прокрутить так, чтобы клетка i была видна
    fn walls_show(&mut self, i: usize) {
        let wl = &mut self.st.walls;
        let layout = Layout::from(&self.st.set.walls_layout);
        let (cols, rows) = layout.span();
        let row = wl.order.iter().position(|&j| j == i).unwrap_or(0) / cols;
        if row < wl.top {
            wl.top = row;
        } else if row >= wl.top + rows {
            wl.top = row + 1 - rows;
        }
        wl.top = wl.top.min(layout.max_top(wl.order.len()));
        self.walls_sync();
    }

    /// окно сдвинулось: лишние миниатюры — отпустить, нити — новое окно
    fn walls_sync(&mut self) {
        let wl = &mut self.st.walls;
        let layout = Layout::from(&self.st.set.walls_layout);
        let win = &wl.order[layout.window(wl.top, wl.order.len(), SPARE)];
        let gone: Vec<usize> = wl
            .thumbs
            .keys()
            .copied()
            .filter(|i| *i != 0 && !win.contains(i))
            .collect();
        for i in &gone {
            wl.thumbs.remove(i);
        }
        if let Some(w) = &wl.worker {
            if let Ok(mut q) = w.0 .0.lock() {
                q.top = wl.top;
                q.layout = layout;
                q.order = wl.order.clone();
                for i in gone {
                    q.have[i] = false;
                }
            }
            w.0 .1.notify_all();
        }
        self.dirty_panels();
    }

    pub fn walls_scroll(&mut self, d: i32) {
        let wl = &mut self.st.walls;
        let layout = Layout::from(&self.st.set.walls_layout);
        let max = layout.max_top(wl.order.len());
        let top = (wl.top as i32 + d).clamp(0, max as i32) as usize;
        if top != wl.top {
            wl.top = top;
            self.walls_sync();
        }
    }

    /// поставить обои отсюда (пусто — пиксельные)
    fn walls_set(&mut self, p: &str) {
        self.set_wall(p);
    }

    /// клетка выбрана: пиксельные (0), папка — войти в неё, картинка — поставить обоями
    pub fn walls_pick(&mut self, i: usize) {
        let Some(p) = self.st.walls.tiles.get(i).cloned() else {
            return;
        };
        if i >= 1 && i <= self.st.walls.dirs {
            return self.walls_go(p);
        }
        self.walls_set(&if i == 0 {
            String::new()
        } else {
            p.to_string_lossy().to_string()
        });
        self.walls_back();
    }

    /// модуль «обои» в баре: выбор под баром у курсора, своим размером, без затемнения
    pub fn walls_at(&mut self, out: &str, ax: i32) {
        if self.st.walls_opened() {
            self.walls_back();
            return;
        }
        self.close_all();
        if self.st.locked {
            return;
        }
        if self.open_mosaic_in_island(out) { return; }
        let (ow, _) = self.output_size(out);
        let (w, h) = size(&self.st.set, ow);
        let x = (ax - w / 2).clamp(6, (ow - w - 6).max(6));
        let low = self.bar_reserve_bottom(out);
        let (anchor, margin) = if low > 0 {
            (Anchor::BOTTOM | Anchor::LEFT, (0, 0, low + 6, x))
        } else {
            (
                Anchor::TOP | Anchor::LEFT,
                (self.bar_bottom(out) + 6, 0, 0, x),
            )
        };
        self.st.modal = Some(Modal::Walls);
        self.st.walls_anchored = true;
        self.mk_catcher(out);
        self.mk(
            SKind::Modal,
            out,
            Layer::Overlay,
            "hikari-walls",
            anchor,
            (w, h + 12),
            margin,
            -1,
            KeyboardInteractivity::Exclusive,
        );
        self.walls_start(false, false, None);
    }

    /// перейти в другую папку, не закрывая выбор
    pub fn walls_go(&mut self, d: PathBuf) {
        let (back, dir_mode) = (self.st.walls.back, self.st.walls.dir_mode);
        self.walls_start(back, dir_mode, Some(d));
    }

    /// на уровень выше
    pub fn walls_up(&mut self) {
        if let Some(p) = self.st.walls.dir.parent().map(Path::to_path_buf) {
            self.walls_go(p);
        }
    }

    /// режим «папка»: открытая папка — папка обоев (wallDir)
    pub fn walls_here(&mut self) {
        self.st.set.wall_dir = hikari_px::paths::pretty(&self.st.walls.dir);
        self.settings_changed();
        self.walls_back();
    }

    pub fn walls_search_focus(&mut self) {
        self.st.walls.search_focus = true;
        self.dirty_panels();
    }

    fn walls_filter(&mut self) {
        let wl = &mut self.st.walls;
        let layout = Layout::from(&self.st.set.walls_layout);
        wl.order = matching(&wl.tiles, wl.dirs, layout, &wl.query.text);
        if !wl.order.contains(&wl.cur) || (layout != Layout::Grid && wl.cur == 0) {
            wl.cur = wl.order.first().copied().unwrap_or(0);
        }
        wl.top = 0;
        self.walls_show(self.st.walls.cur);
    }

    pub fn walls_layout(&mut self, id: &str) {
        if !matches!(id, "grid" | "mosaic" | "search") || self.st.set.walls_layout == id {
            return;
        }
        self.st.set.walls_layout = id.into();
        let _ = self.save_now();
        if self.st.modal == Some(Modal::Walls) {
            let out = self
                .surfs
                .values()
                .find(|s| s.kind == SKind::Modal && !s.closing)
                .map(|s| s.output.clone())
                .unwrap_or_else(|| self.focus_out());
            let (w, h) = size(&self.st.set, self.output_size(&out).0);
            let centered = !self.st.walls_anchored;
            let bar_gap = self.bar_bottom(&out) + 6;
            for s in self
                .surfs
                .values_mut()
                .filter(|s| s.kind == SKind::Modal && !s.closing)
            {
                if centered {
                    s.layer.set_anchor(if id == "mosaic" {
                        Anchor::TOP
                    } else {
                        Anchor::empty()
                    });
                    s.layer
                        .set_margin(if id == "mosaic" { bar_gap } else { 0 }, 0, 0, 0);
                }
                s.layer.set_size(w as u32, (h + 12) as u32);
                s.layer.commit();
            }
            self.st.walls.query.clear();
            self.st.walls.search_focus = id == "search";
            self.walls_filter();
        }
        self.dirty_panels();
    }

    pub fn walls_key(&mut self, e: &KeyEvent) {
        if self.st.drop.is_some() && e.keysym == Keysym::Escape {
            return self.drop_close();
        }
        let layout = Layout::from(&self.st.set.walls_layout);
        let search = layout == Layout::Search && self.st.walls.search_focus;
        if search && e.keysym == Keysym::Escape && !self.st.walls.query.text.is_empty() {
            self.st.walls.query.clear();
            return self.walls_filter();
        }
        if search
            && !matches!(
                e.keysym,
                Keysym::Return
                    | Keysym::KP_Enter
                    | Keysym::Escape
                    | Keysym::Tab
                    | Keysym::ISO_Left_Tab
            )
            && Self::edit_field(&mut self.st.walls.query, e, &self.mods)
        {
            if self.st.walls.query.text.chars().count() > 160 {
                let q: String = self.st.walls.query.text.chars().take(160).collect();
                self.st.walls.query.set(&q);
            }
            return self.walls_filter();
        }
        let wl = &self.st.walls;
        let n = wl.order.len();
        let cur = wl.order.iter().position(|&i| i == wl.cur).unwrap_or(0);
        let (cols, rows) = layout.span();
        let to = match e.keysym {
            Keysym::Escape => return self.walls_back(),
            Keysym::BackSpace => return self.walls_up(),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                if let Some(&i) = wl.order.get(cur) {
                    self.walls_pick(i);
                }
                return;
            }
            Keysym::Right | Keysym::Tab => cur + 1,
            Keysym::Left | Keysym::ISO_Left_Tab => cur.saturating_sub(1),
            Keysym::Down => cur + cols,
            Keysym::Up => cur.saturating_sub(cols),
            Keysym::Page_Down => cur + cols * rows,
            Keysym::Page_Up => cur.saturating_sub(cols * rows),
            Keysym::Home => 0,
            Keysym::End => n,
            _ => return,
        };
        if let Some(&i) = wl.order.get(to.min(n.saturating_sub(1))) {
            self.st.walls.cur = i;
            self.walls_show(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hikari-walls-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn window_bounds() {
        assert_eq!(window(0, 100, SPARE), 0..24);
        assert_eq!(window(5, 100, SPARE), 12..44);
        assert_eq!(window(5, 30, SPARE), 12..30);
        assert_eq!(window(9, 3, SPARE), 3..3);
        assert_eq!(window(5, 100, 0), 20..36);
    }

    #[test]
    fn compact_order_filters_casefolds_and_retains_real_tile_ids() {
        let paths: Vec<_> = [
            "",
            "Папка",
            "Лавандовое поле.png",
            "Cloud Field.jpg",
            "Bamboo.jpeg",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(&*matching(&paths, 1, Layout::Grid, ""), &[0, 1, 2, 3, 4]);
        assert_eq!(&*matching(&paths, 1, Layout::Mosaic, ""), &[2, 3, 4, 1, 0]);
        assert_eq!(&*matching(&paths, 1, Layout::Search, "ЛАВАНДОВОЕ ПО"), &[2]);
        assert_eq!(&*matching(&paths, 1, Layout::Search, "field cloud"), &[3]);
        assert!(matching(&paths, 1, Layout::Search, "missing").is_empty());
        for layout in [Layout::Grid, Layout::Mosaic, Layout::Search] {
            assert!(layout.window(0, 500, SPARE).len() <= 24);
            assert!(layout.window(layout.max_top(500), 500, 0).contains(&499));
        }
    }

    #[test]
    fn native_corrected_picker_draws_exact_rows_and_search_entry() {
        let default = config::Settings::default();
        assert_eq!(default.walls_layout, "grid");
        let mut st = State::new(default, crate::wm::Wm::default());
        st.walls.dir = PathBuf::from("/qa/Wallpapers");
        st.walls.tiles = std::iter::once(PathBuf::new())
            .chain((1..=15).map(|i| st.walls.dir.join(format!("Landscape {i:02}.png"))))
            .collect();
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("hicolor");
        for n in 1..=15 {
            let w = 166;
            let h = 91;
            let px = (0..w * h)
                .map(|j| {
                    let x = j % w;
                    let y = j / w;
                    let land = y > 53 + (x * 3 + n * 17) % 14;
                    let shade = ((x + y * 2 + n * 11) % 44) as u32;
                    if land {
                        0xff1b410e + 0x010101 * shade
                    } else {
                        0xff254465 + 0x010101 * (shade + (n % 4) as u32 * 20)
                    }
                })
                .collect();
            st.walls
                .thumbs
                .insert(n as usize, Some(Rc::new(Img { w, h, px })));
        }
        for (id, layout, cols, rows) in [
            ("grid", Layout::Grid, 4, 4),
            ("mosaic", Layout::Mosaic, 6, 2),
            ("search", Layout::Search, 4, 1),
        ] {
            st.set.walls_layout = id.into();
            st.walls.order = matching(&st.walls.tiles, 0, layout, "");
            st.walls.cur = 2;
            let (w, h) = size(&st.set, 1200);
            let mut px = vec![0; (w * h) as usize];
            let zones = {
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut px, w, h),
                    f: &mut fonts,
                    ic: &mut icons,
                    t: st.t,
                    zones: Vec::new(),
                    ptr: None,
                    down: false,
                    anim: false,
                    blink: false,
                    tr: |s| s,
                };
                draw(&mut ui, &st, w, h);
                ui.zones
            };
            let cards: Vec<_> = zones
                .iter()
                .filter(|z| matches!(z.act, Act::WallPick(_)))
                .collect();
            assert_eq!(cards.len(), cols * rows);
            assert_eq!(
                cards
                    .iter()
                    .map(|z| z.r.y)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len(),
                rows
            );
            assert_eq!(
                zones.iter().any(|z| z.act == Act::WallsSearch),
                layout == Layout::Search
            );
            assert!(!zones.iter().any(|z| matches!(z.act, Act::WallsLayout(_))));
            if layout != Layout::Grid {
                assert!(!zones
                    .iter()
                    .any(|z| matches!(z.act, Act::WallsUp | Act::WallsBack | Act::WallsHere)));
            }
            assert!(cards
                .iter()
                .all(|z| z.r.x >= 0 && z.r.y >= 0 && z.r.right() <= w && z.r.bottom() <= h));
            if let Some(dir) = std::env::var_os("HIKARI_WALL_QA_DIR") {
                let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let v = px[(y * w as u32 + x) as usize];
                    image::Rgba([(v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8])
                });
                img.save(PathBuf::from(dir).join(format!("wallpaper-{id}.png")))
                    .unwrap();
            }
        }
        st.set.walls_layout = "search".into();
        let cfg: config::Settings = serde_json::from_str(&st.set.to_json()).unwrap();
        assert_eq!(cfg.walls_layout, "search");
    }

    #[test]
    fn list_and_thumbs() {
        let d = tmp("list");
        // кеш миниатюр — во временной папке, не в настоящем ~/.cache, и не внутри d: переменная
        // общая на процесс, параллельный тест может создать в ней папку кеша — она попала бы в
        // список папок. Переменная возвращается в конце
        let cache = tmp("list-cache");
        let was = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var("XDG_CACHE_HOME", &cache);
        image::RgbaImage::from_pixel(400, 300, image::Rgba([200, 40, 30, 255]))
            .save(d.join("b10.png"))
            .unwrap();
        image::RgbImage::from_pixel(1000, 200, image::Rgb([20, 40, 200]))
            .save(d.join("b2.jpg"))
            .unwrap();
        image::RgbaImage::from_pixel(90, 160, image::Rgba([0, 255, 0, 255]))
            .save(d.join("A1.png"))
            .unwrap();
        std::fs::write(d.join(".hidden.png"), b"x").unwrap();
        std::fs::write(d.join("notes.txt"), b"x").unwrap();
        std::fs::write(d.join("broken.png"), b"not a png").unwrap();
        std::fs::create_dir_all(d.join("sub 10")).unwrap();
        std::fs::create_dir_all(d.join("Sub 9")).unwrap();
        std::fs::create_dir_all(d.join(".cache")).unwrap();
        let (dirs, v, more) = list(&d, false);
        let dn: Vec<String> = dirs.iter().map(|p| file_name(p)).collect();
        assert_eq!(dn, ["Sub 9", "sub 10"]);
        let names: Vec<String> = v.iter().map(|p| file_name(p)).collect();
        assert_eq!(names, ["A1.png", "b2.jpg", "b10.png", "broken.png"]);
        assert_eq!(more, 0);
        // любая картинка — ровно в окно клетки, пропорции любые; битая — None
        for p in &v[..3] {
            let img = make(p).unwrap();
            assert_eq!((img.w, img.h), (TW - 6, TH - 6), "{}", p.display());
        }
        assert!(make(&v[3]).is_none());
        // второй раз — из кеша
        assert!(
            std::fs::read_dir(cache.join("hikari/thumbs"))
                .unwrap()
                .count()
                >= 3
        );
        match was {
            Some(v) => std::env::set_var("XDG_CACHE_HOME", v),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn worker_follows_the_window() {
        let d = tmp("worker");
        let tiles: Arc<[PathBuf]> = (0..60).map(|i| d.join(format!("{i}.png"))).collect();
        let q = Arc::new((
            Mutex::new(Q {
                top: 0,
                layout: Layout::Grid,
                order: (0..tiles.len()).collect(),
                have: vec![false; tiles.len()],
                stop: false,
            }),
            Condvar::new(),
        ));
        let (tx, rx) = std::sync::mpsc::channel();
        spawn(tiles, q.clone(), move |i, _| tx.send(i).is_ok());
        let w = Worker(q.clone());
        let got = |n: usize| -> Vec<usize> {
            (0..n)
                .map(|_| rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap())
                .collect()
        };
        // сначала видимые строки 0..4, потом запасные 4..6
        let a = got(24);
        let mut first = a[..16].to_vec();
        first.sort();
        assert_eq!(first, (0..16).collect::<Vec<_>>());
        let mut all = a;
        all.sort();
        assert_eq!(all, (0..24).collect::<Vec<_>>());
        assert!(rx
            .recv_timeout(std::time::Duration::from_millis(200))
            .is_err());
        // прокрутили к строке 8: окно 24..56, сделанное заново не делается
        q.0.lock().unwrap().top = 8;
        q.1.notify_all();
        let mut b = got(32);
        b.sort();
        assert_eq!(b, (24..56).collect::<Vec<_>>());
        // закрыли — нить выходит и роняет send
        drop(w);
        assert!(matches!(
            rx.recv_timeout(std::time::Duration::from_secs(5)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
        let _ = std::fs::remove_dir_all(&d);
    }
}
