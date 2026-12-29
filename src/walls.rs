// Выбор обоев (Modal::Walls, #11): сетка миниатюр папки обоев (wallDir; пусто — ~/Pictures/Wallpapers,
// папка текущих обоев или ~/Pictures), первая клетка — пиксельные из палитры, за ней — вложенные
// папки (щелчок — войти, «вверх» в шапке — назад), потом картинки. В режиме «папка» шапка ещё
// предлагает сделать открытую папку папкой обоев. Папку читает одна
// нить, миниатюры — другая, через кеш миниатюр (hikari-px icons::thumb): сперва видимые
// строки, потом по две соседних, в памяти — не больше нескольких десятков. Правая кнопка
// разворачивает картинку на всё окно (wallbig.rs). Щелчок ставит обои и возвращает в настройки, если выбор открыли оттуда; закрылся — миниатюры отпущены.

use crate::app::{App, Modal, Msg, SKind, State};
use crate::config;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::{px, PX};
use crate::theme::CLEAR;
use crate::gfx::{BoxStyle, Img, R};
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex};

pub const SIZE: (i32, i32) = (704, 512);
pub const COLS: usize = 4;
pub const ROWS: usize = 4;
/// клетка 16:9 и зазор между клетками
pub const TW: i32 = 161;
pub const TH: i32 = 90;
pub const GAP: i32 = 8;
/// откуда начинается сетка
pub const GX: i32 = 18;
pub const GY: i32 = 66;
/// высота верхней строки и низа
pub const HEAD: i32 = 36;
pub const FOOT: i32 = 32;
/// больше картинок из одной папки не показываем
const MAX: usize = 500;
/// строк про запас сверху и снизу видимых
const SPARE: usize = 2;

/// очередь нити миниатюр: первая видимая строка, что уже сделано, пора ли выйти
struct Q {
    top: usize,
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
    /// выбираем папку обоев (кнопка «эта папка» в шапке), а не картинку
    pub dir_mode: bool,
    /// Из настроек — выбранный выход, иначе общие обои.
    pub target: String,
    pub thumbs: HashMap<usize, Option<Rc<Img>>>,
    /// клетка под клавиатурой
    pub cur: usize,
    /// первая видимая строка
    pub top: usize,
    /// открыт из настроек: туда и вернуться
    pub back: bool,
    /// сколько картинок не поместилось в MAX
    pub more: usize,
    /// вкладка Wallhaven вместо своих картинок
    pub web: bool,
    /// картинка, развёрнутая на всё окно
    pub big: Option<crate::wallbig::Big>,
    /// где строки на экране: догоняют top
    seen: std::cell::Cell<Option<(f32, std::time::Instant)>>,
    /// где окно между вкладками: 0 — свои, ширина окна — Wallhaven
    tab_at: std::cell::Cell<Option<(f32, std::time::Instant)>>,
    worker: Option<Worker>,
}

/// папка обоев: своя из настроек (wallDir), иначе Wallpapers в «Изображениях», папка текущих
/// обоев, сами «Изображения», дом. Трогает диск (сетевая папка может думать): только в нити
pub(crate) fn dir(wall_dir: &str, cur: Option<&Path>) -> PathBuf {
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
pub(crate) fn list(dir: &Path, newest: bool) -> (Vec<PathBuf>, Vec<PathBuf>, usize) {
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
fn window(top: usize, n: usize, spare: usize) -> std::ops::Range<usize> {
    (top.saturating_sub(spare) * COLS).min(n)..((top + ROWS + spare) * COLS).min(n)
}

/// миниатюра под клетку: обрезка по центру до 16:9 и уменьшение ровно до размера окна клетки
fn make(p: &Path) -> Option<Img> {
    let mtime = std::fs::metadata(p).ok()?.mtime();
    let t = crate::icons::thumb(p, mtime, 192)?;
    let (w, h) = (TW as u32, TH as u32);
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
                        let (top, n) = (g.top, tiles.len());
                        if let Some(i) = window(top, n, 0)
                            .chain(window(top, n, SPARE))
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

/// карточка картинки: круглые углы, кольцо у выбранной и у той, что под мышью или клавиатурой
pub fn tile(ui: &mut Ui, r: R, on: bool, near: bool, body: impl FnOnce(&mut Ui, R)) {
    let t = ui.t;
    if on || near {
        let ring = R::new(r.x - 4, r.y - 4, r.w + 8, r.h + 8);
        ui.cv.smooth_rect(ring, 20.0, CLEAR, if on { t.red } else { t.text_faint }, 2.0);
    }
    crate::barpop::picture(ui, r, 16, |ui| body(ui, r));
}

/// подпись в углу картинки
pub fn label(ui: &mut Ui, r: R, s: &str) {
    let t = ui.t;
    let w = (ui.f.width(px(14), s) + 20).min(r.w - 12);
    let b = R::new(r.x + 6, r.bottom() - 30, w, 24);
    blob(ui, b, 12, t.bg.alpha(0.82));
    ui.cv.text_center(ui.f, px(14), R::new(b.x + 6, b.y, b.w - 12, b.h), s, t.text_hi);
}

/// круглая кнопка окна
fn round(ui: &mut Ui, r: R, icon: &str, live: bool, act: Act) {
    let t = ui.t;
    let c = if live && ui.hover(r) { t.dim } else { t.surface_hi.alpha(1.0) };
    blob(ui, r, r.h / 2, c);
    icon_mid(ui, r, icon, 20, if live { t.text_hi } else { t.text_faint });
    if live {
        ui.zone(r, act, Cur::Pointer);
    }
}

/// место сетки обеих вкладок
pub fn grid() -> R {
    R::new(GX, GY, COLS as i32 * (TW + GAP) - GAP, ROWS as i32 * (TH + GAP) - GAP)
}

/// нижняя строка окна
pub fn foot(fr: R) -> R {
    R::new(GX, fr.bottom() - 16 - FOOT, fr.w - 2 * GX, FOOT)
}

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let t = ui.t;
    let wl = &st.walls;
    let fr = R::new(0, 0, w, h);
    ui.cv.pxbox(fr, &BoxStyle::new(t.glass_bg(), CLEAR).shadow(4).radius(38));
    ui.zone(fr, Act::Block, Cur::Default);
    // одна строка: вкладки, поиск или путь папки, закрыть
    let y = 16;
    let close = R::new(fr.right() - GX - HEAD, y, HEAD, HEAD);
    round(ui, close, "close", true, Act::WallsBack);
    let mut x = GX;
    if crate::features::WALLHAVEN && !wl.dir_mode {
        let items = [("мои", !wl.web, Act::WallsWeb(false)), ("wallhaven", wl.web, Act::WallsWeb(true))];
        x += options(ui, st, "walls", x, y, HEAD, &items) + 8;
    }
    let mid = R::new(x, y, close.x - 8 - x, HEAD);
    // вкладки лежат рядом, и окно съезжает от одной к другой вслед за их капсулой
    let to = if wl.web { w as f32 } else { 0.0 };
    let at = match wl.tab_at.get().filter(|_| st.animations()) {
        Some((v, seen)) => crate::ctlpanel::follow(v, to, seen, 0.055),
        None => to,
    };
    wl.tab_at.set(Some((at, std::time::Instant::now())));
    ui.anim |= at != to;
    let whole = ui.cv.opacity;
    for web in [false, true] {
        let off = ((if web { w as f32 } else { 0.0 }) - at).round() as i32;
        if off.abs() >= w {
            continue;
        }
        let n = ui.zones.len();
        ui.cv.opacity = whole * (1.0 - off.abs() as f32 / w as f32);
        ui.cv.ox += off;
        // верхняя строка едет только в своём месте: вкладки и крестик стоят
        ui.cv.push_clip(R::new(mid.x - off, 0, mid.w, GY - 6));
        page_head(ui, st, mid, web);
        ui.cv.pop_clip();
        ui.cv.push_clip(R::new(6 - off, GY - 6, w - 12, h - GY));
        page(ui, st, fr, web);
        ui.cv.pop_clip();
        ui.cv.ox -= off;
        // нажимается только та, к которой едем
        if web != wl.web {
            ui.zones.truncate(n);
        }
    }
    ui.cv.opacity = whole;
    crate::wallbig::draw(ui, st, fr);
    crate::dropdown::draw(ui, st, &SKind::Modal, w, h);
}

/// своё место вкладки в верхней строке: поиск или путь папки
fn page_head(ui: &mut Ui, st: &State, mid: R, web: bool) {
    let wl = &st.walls;
    if web {
        crate::wallhaven::head(ui, st, mid);
    } else {
        // путь папки — как есть (не переводится)
        let mut path = hikari_px::paths::pretty(&wl.dir);
        if !wl.target.is_empty() {
            path = format!("{} · {path}", wl.target);
        }
        let c = ui.t.text_dim;
        ui.cv.text_in(ui.f, PX, R::new(mid.x + 8, mid.y, mid.w - 8, HEAD), &path, c);
    }
}

/// содержимое вкладки под верхней строкой
fn page(ui: &mut Ui, st: &State, fr: R, web: bool) {
    if web {
        crate::wallhaven::draw(ui, st, fr);
    } else {
        mine(ui, st, fr);
    }
}

/// варианты капсулой по ширине подписей; возвращает её ширину
fn options(ui: &mut Ui, st: &State, key: &str, x: i32, y: i32, h: i32, items: &[(&str, bool, Act)]) -> i32 {
    let t = ui.t;
    let mut cx = x + 3;
    let cells: Vec<(R, Act)> = items
        .iter()
        .map(|i| {
            let w = ui.w(PX, i.0) + 24;
            cx += w;
            (R::new(cx - w, y + 3, w, h - 6), i.2.clone())
        })
        .collect();
    blob(ui, R::new(x, y, cx + 3 - x, h), h / 2, t.surface.alpha(1.0));
    let now = items.iter().position(|i| i.1);
    crate::glide::track(ui, st, key, &cells, now, t.text, &|ui, i, c, ink| {
        ui.text_center(PX, c, items[i].0, ink);
    });
    cx + 3 - x
}

fn mine(ui: &mut Ui, st: &State, fr: R) {
    let t = ui.t;
    let wl = &st.walls;
    let s = &st.set;
    let loading = wl.tiles.is_empty();
    let area = grid();
    ui.zone(area, Act::WallsScroll, Cur::Default);
    // строки едут к своему месту, а не перескакивают
    let to = wl.top as f32;
    let at = match wl.seen.get().filter(|_| st.animations()) {
        Some((v, at)) => crate::ctlpanel::follow(v, to, at, 0.07),
        None => to,
    };
    ui.anim |= at != to;
    wl.seen.set(Some((at, std::time::Instant::now())));
    let own = crate::wall::source_on(s, &wl.target);
    let mut hovered = None;
    // кольцо выходит за клетку на 4
    let view = R::new(area.x - 5, area.y - 5, area.w + 10, area.h + 10);
    ui.cv.push_clip(view);
    let step = TH + GAP;
    let first = at.floor() as usize;
    for i in (first * COLS).min(wl.tiles.len())..((first + ROWS + 1) * COLS).min(wl.tiles.len()) {
        let y = area.y + ((i / COLS) as f32 * step as f32 - at * step as f32).round() as i32;
        let r = R::new(area.x + (i % COLS) as i32 * (TW + GAP), y, TW, TH);
        let seen = r.inter(&view);
        if seen.empty() {
            continue;
        }
        let folder = i >= 1 && i <= wl.dirs;
        let on = if i == 0 { own.is_none() } else { own.as_deref() == Some(wl.tiles[i].as_path()) };
        let hov = ui.hover(seen);
        if hov {
            hovered = Some(i);
        }
        tile(ui, r, on, hov || wl.cur == i, |ui, r| {
            ui.cv.fill(r, t.surface.alpha(1.0));
            if folder {
                icon_mid(ui, R::new(r.x, r.y, r.w, r.h - 24), "folder", 34, if hov { t.text_hi } else { t.text_dim });
                let line = R::new(r.x + 12, r.bottom() - 34, r.w - 24, 24);
                ui.cv.text_center(ui.f, px(14), line, &file_name(&wl.tiles[i]), t.text);
                return;
            }
            match wl.thumbs.get(&i) {
                Some(Some(img)) => ui.cv.image(img, r.x, r.y, 1.0),
                // не вышло (битая или огромная): значок, щёлкнуть всё равно можно
                Some(None) => icon_mid(ui, r, "image", 26, t.text_faint),
                None => icon_mid(ui, r, "image", 26, t.dim),
            }
            if i == 0 {
                label(ui, r, crate::i18n::tr("из палитры"));
            }
        });
        if on && !folder {
            let c = R::new(r.right() - 32, r.y + 8, 24, 24);
            blob(ui, c, 12, t.red);
            icon_mid(ui, c, "check", 16, t.on_accent);
        }
        ui.zone(seen, Act::WallPick(i), Cur::Pointer);
    }
    ui.cv.pop_clip();
    let mid = R::new(area.x, area.y + TH + GAP + 20, area.w, 24);
    if loading {
        ui.text_center(PX, mid, "читаю папку…", t.text_dim);
    } else if wl.tiles.len() == 1 {
        ui.text_center(PX, mid, "здесь нет картинок и папок", t.text_dim);
    }
    // полоса прокрутки, если строк больше, чем видно
    let rows = wl.tiles.len().div_ceil(COLS) as i32;
    crate::bars::bar(ui, st, crate::bars::Bar::Walls, R::new(area.right() + 7, area.y, 4, area.h), (ROWS as i32, rows), at, t.text_dim);
    // низ: слева окраска, справа папка вверх, порядок и (выбор папки) «эта папка»
    let b = foot(fr);
    let mut x = b.right();
    if wl.dir_mode {
        let w = ui.w(PX, "эта папка") + 28;
        x -= w;
        crate::setnew::pill(ui, R::new(x, b.y, w, b.h), "эта папка", true, !loading, Act::WallsHere);
        x -= 6;
    }
    let sort = if s.walls_sort == "name" { "по имени" } else { "сначала новые" };
    let w = ui.w(PX, sort) + 28;
    x -= w;
    crate::setnew::pill(ui, R::new(x, b.y, w, b.h), sort, false, true, Act::WallsSort);
    x -= 6 + b.h;
    round(ui, R::new(x, b.y, b.h, b.h), "up", wl.dir.parent().is_some(), Act::WallsUp);
    let name = match hovered {
        Some(i) if i > 0 => wl.tiles.get(i).map(|p| file_name(p)).unwrap_or_default(),
        _ if wl.more > 0 => crate::tf!("ещё {}", "{} more", wl.more),
        _ => String::new(),
    };
    let tones: Vec<(&str, bool, Act)> =
        crate::wall::TONES.iter().map(|x| (x.1, x.0 == s.wall_tone, Act::SPick("wall_tone", x.0))).collect();
    let nx = b.x + options(ui, st, "wall-tone", b.x, b.y, b.h, &tones) + 10;
    ui.cv.text_in(ui.f, px(14), R::new(nx, b.y, x - nx - 8, b.h), &name, t.text_dim);
}

impl App {
    /// открыть выбор (или закрыть, если открыт): back — из настроек, вернуться туда; dir_mode —
    /// выбрать папку обоев, а не картинку
    pub fn walls_open(&mut self, back: bool, dir_mode: bool) {
        if self.st.modal == Some(Modal::Walls) {
            self.walls_back();
            return;
        }
        self.walls_start(back, dir_mode, None);
    }

    /// открыть (уже открытый — заново, на новой папке): папку читает нить, клетки придут в
    /// walls_listed. Wayland-нить диск не ждёт: в ~/Pictures бывают тысячи фото, папка — сетевой
    fn walls_start(&mut self, back: bool, dir_mode: bool, go: Option<PathBuf>) {
        if self.st.modal != Some(Modal::Walls) {
            self.toggle_modal(Modal::Walls);
            if self.st.modal != Some(Modal::Walls) {
                return;
            }
        }
        let gen = self.st.walls.gen + 1;
        let web = self.st.walls.web;
        let shown = go.clone().unwrap_or_default();
        let target = if go.is_some() {
            self.st.walls.target.clone()
        } else if back {
            self.st.wall_edit_out.clone()
        } else {
            String::new()
        };
        self.st.walls = Walls {
            gen,
            back,
            dir_mode,
            target,
            dir: shown,
            web,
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
            crate::wall::source_on(&self.st.set, &self.st.walls.target),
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
        if gen != self.st.walls.gen || self.st.modal != Some(Modal::Walls) {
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
        let own = crate::wall::source_on(&self.st.set, &self.st.walls.target);
        let cur = own
            .and_then(|p| {
                tiles
                    .iter()
                    .skip(1 + nd)
                    .position(|t| *t == p)
                    .map(|i| i + 1 + nd)
            })
            .unwrap_or(0);
        let top = (cur / COLS + 1).saturating_sub(ROWS);
        // миниатюры нужны только картинкам: палитра рисуется здесь, у папок — значок
        let mut have = vec![false; tiles.len()];
        for h in have.iter_mut().take(1 + nd) {
            *h = true;
        }
        let q = Arc::new((
            Mutex::new(Q {
                top,
                have,
                stop: false,
            }),
            Condvar::new(),
        ));
        let tx = self.tx.clone();
        spawn(tiles.clone(), q.clone(), move |i, img| {
            tx.send(Msg::WallThumb(gen, i, img)).is_ok()
        });
        let (back, dir_mode, web) = (self.st.walls.back, self.st.walls.dir_mode, self.st.walls.web);
        let target = self.st.walls.target.clone();
        let t = &self.st.t;
        let pal = crate::wall::generate(t.bg, t.red, t.border, t.light);
        let small = image::imageops::resize(
            &pal,
            TW as u32,
            TH as u32,
            image::imageops::FilterType::Triangle,
        );
        let mut thumbs = HashMap::new();
        thumbs.insert(0, Some(Rc::new(crate::icons::from_rgba(&small))));
        self.st.walls = Walls {
            big: None,
            gen,
            dir,
            tiles,
            dirs: nd,
            dir_mode,
            target,
            cur,
            top,
            back,
            more,
            thumbs,
            web,
            seen: Default::default(),
            // папка дочиталась посреди перехода: он доедет
            tab_at: std::mem::take(&mut self.st.walls.tab_at),
            worker: Some(Worker(q)),
        };
        self.dirty_panels();
    }

    /// закрыть; открыт из настроек — вернуться на вкладку «обои»
    pub fn walls_back(&mut self) {
        let back = self.st.walls.back;
        self.close_modal();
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
        let wl = &mut self.st.walls;
        if gen != wl.gen || self.st.modal != Some(Modal::Walls) {
            return;
        }
        if window(wl.top, wl.tiles.len(), SPARE).contains(&i) {
            wl.thumbs.insert(i, img.map(Rc::new));
            // запасные строки не видны: перерисовывать нечего
            if tile_rect(i, wl.top).is_some() {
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
        let row = i / COLS;
        if row < wl.top {
            wl.top = row;
        } else if row >= wl.top + ROWS {
            wl.top = row + 1 - ROWS;
        }
        self.walls_sync();
    }

    /// окно сдвинулось: лишние миниатюры — отпустить, нити — новое окно
    fn walls_sync(&mut self) {
        let wl = &mut self.st.walls;
        let win = window(wl.top, wl.tiles.len(), SPARE);
        let gone: Vec<usize> = wl
            .thumbs
            .keys()
            .copied()
            .filter(|i| !win.contains(i))
            .collect();
        for i in &gone {
            wl.thumbs.remove(i);
        }
        if let Some(w) = &wl.worker {
            if let Ok(mut q) = w.0 .0.lock() {
                q.top = wl.top;
                for i in gone {
                    q.have[i] = false;
                }
            }
            w.0 .1.notify_all();
        }
        self.dirty_panels();
    }

    pub fn walls_scroll(&mut self, d: i32) {
        self.walls_to(self.st.walls.top as i32 + d);
    }

    /// верхний видимый ряд
    pub(crate) fn walls_to(&mut self, row: i32) {
        let wl = &mut self.st.walls;
        let max = wl.tiles.len().div_ceil(COLS).saturating_sub(ROWS);
        let top = row.clamp(0, max as i32) as usize;
        if top != wl.top {
            wl.top = top;
            self.walls_sync();
        }
    }

    /// поставить обои отсюда (пусто — пиксельные)
    fn walls_set(&mut self, p: &str) {
        let out = self.st.walls.target.clone();
        self.set_wall_for(&out, p);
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

    /// модули «обои» и Wallhaven в баре: выбор под баром у курсора, своим размером, без затемнения
    pub fn walls_at(&mut self, out: &str, at: (i32, i32), web: bool) {
        if self.st.modal == Some(Modal::Walls) {
            if self.st.walls.web == web || self.st.walls.dir_mode {
                self.close_modal();
            } else {
                // зовут другую вкладку: окно на месте, меняется она
                self.walls_web(web);
                self.dirty(&SKind::Bar);
            }
            return;
        }
        self.close_all();
        if self.st.locked {
            return;
        }
        let (w, h) = SIZE;
        let (x, y) = self.bar_beside(out, at, w, h, 6);
        let low = self.bar_reserve_bottom(out);
        let (anchor, margin) = if low > 0 {
            (Anchor::BOTTOM | Anchor::LEFT, (0, 0, low + 6, x))
        } else {
            (Anchor::TOP | Anchor::LEFT, (y, 0, 0, x))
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
        self.st.walls.web = web;
        self.walls_start(false, false, None);
        if web {
            self.wh_opened();
        }
    }

    /// вкладка окна: свои картинки или Wallhaven
    pub fn walls_web(&mut self, on: bool) {
        self.st.walls.web = on;
        self.st.field_focus = None;
        if on {
            self.wh_opened();
        }
        self.dirty_panels();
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

    pub fn walls_key(&mut self, e: &KeyEvent) {
        // большой просмотр закрывает любая клавиша, окно остаётся
        if self.wall_big_close() {
            return;
        }
        if self.st.drop.is_some() && e.keysym == Keysym::Escape {
            return self.drop_close();
        }
        if self.st.walls.web {
            if !self.wh_key(e) && e.keysym == Keysym::Escape {
                self.walls_back();
            }
            return;
        }
        let n = self.st.walls.tiles.len();
        let cur = self.st.walls.cur;
        let to = match e.keysym {
            Keysym::Escape => return self.walls_back(),
            Keysym::BackSpace => return self.walls_up(),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => return self.walls_pick(cur),
            Keysym::Right | Keysym::Tab => cur + 1,
            Keysym::Left | Keysym::ISO_Left_Tab => cur.saturating_sub(1),
            Keysym::Down => cur + COLS,
            Keysym::Up => cur.saturating_sub(COLS),
            Keysym::Page_Down => cur + COLS * ROWS,
            Keysym::Page_Up => cur.saturating_sub(COLS * ROWS),
            Keysym::Home => 0,
            Keysym::End => n,
            _ => return,
        };
        self.st.walls.cur = to.min(n.saturating_sub(1));
        let c = self.st.walls.cur;
        self.walls_show(c);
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
            assert_eq!((img.w, img.h), (TW, TH), "{}", p.display());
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

    #[test]
    fn both_tabs_offer_their_pictures() {
        use crate::{config::Settings, font::Fonts, gfx::Canvas, wm::Wm};
        let pic = |n: u32| {
            let i = image::RgbaImage::from_fn(TW as u32, TH as u32, |x, y| {
                image::Rgba([(x * 255 / 184) as u8, (y * 2) as u8, (n * 37 % 255) as u8, 255])
            });
            Some(Rc::new(crate::icons::from_rgba(&i)))
        };
        let paint = |st: &State, name: &str| {
            let (w, h) = SIZE;
            let mut f = Fonts::new();
            let mut ic = crate::icons::Icons::new("hicolor");
            let mut buf = vec![0; (w * h) as usize];
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut ic, t: st.t, zones: vec![], ptr: None,
                down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            draw(&mut ui, st, w, h);
            let z: Vec<Act> = ui.zones.into_iter().map(|z| z.act).collect();
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = buf[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                img.save(format!("{dir}/walls-{name}.png")).unwrap();
            }
            z
        };
        for light in [false, true] {
            let mut st = State::new(Settings::default(), Wm::default());
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let names = ["", "/w/аниме", "/w/леса"].map(PathBuf::from).into_iter();
            st.walls.tiles = names.chain((0..30).map(|i| PathBuf::from(format!("/w/{i}.png")))).collect();
            st.walls.dirs = 2;
            st.walls.dir = "/w".into();
            st.set.wallpaper = "/w/2.png".into();
            st.walls.cur = 5;
            for i in 0..20 {
                st.walls.thumbs.insert(i, pic(i as u32));
            }
            let z = paint(&st, &format!("mine-{light}"));
            assert_eq!(z.iter().filter(|a| matches!(a, Act::WallPick(_))).count(), COLS * ROWS);
            assert!(z.contains(&Act::WallsUp) && z.contains(&Act::WallsSort) && !z.contains(&Act::WallsHere));
            assert_eq!(z.contains(&Act::WallsWeb(true)), crate::features::WALLHAVEN);
            // без перехода: он проверяется ниже
            st.walls.web = true;
            st.walls.tab_at.set(None);
            for i in 0..16 {
                let id = format!("a{i}");
                st.wh.items.push(crate::wallhaven::Item {
                    id: id.clone(), thumb: String::new(), big: String::new(), full: String::new(), res: "3840x2160".into(),
                    purity: if i == 3 { "sketchy" } else { "sfw" }.into(),
                });
                st.wh.thumbs.insert(id, pic(i));
            }
            st.wh.last = 9;
            let z = paint(&st, &format!("web-{light}"));
            assert_eq!(z.iter().filter(|a| matches!(a, Act::WhPick(_))).count(), 16);
            // отбор спрятан, пока его не позвали
            assert!(z.contains(&Act::WhSearch) && z.contains(&Act::WhTune) && !z.contains(&Act::WhCat(2)));
            st.wh.tune = true;
            let z = paint(&st, &format!("tune-{light}"));
            for a in [Act::WhSearch, Act::WhCat(2), Act::WhPurity(1), Act::WhOrder, Act::WhExact, Act::WhPage(1), Act::Drop("wh_sort"), Act::Drop("wh_ratio"), Act::SField("wh_w")] {
                assert!(z.contains(&a), "{a:?}");
            }
            // большой просмотр: поверх всего, нажать можно только «свернуть»
            st.wh.tune = false;
            let wide = |w: u32, h: u32| {
                Rc::new(crate::icons::from_rgba(&image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255]))))
            };
            for (name, img) in [("wide", Some(wide(668, 376))), ("tall", Some(wide(268, 476))), ("wait", None)] {
                st.pop.note.forget(crate::motion::key(4, 0));
                st.walls.big = Some(crate::wallbig::demo(R::new(GX, GY, TW, TH), pic(7).unwrap(), img));
                let z = paint(&st, &format!("big-{name}-{light}"));
                assert_eq!(z.last(), Some(&Act::WallBigClose), "{name}");
            }
            assert!(crate::wallbig::is_open(&st));
            st.walls.big = None;
            // переход: обе вкладки на экране, а нажимается только та, к которой едем
            st.walls.web = false;
            st.walls.tab_at.set(None);
            paint(&st, &format!("move0-{light}"));
            st.walls.web = true;
            for i in 1..4 {
                std::thread::sleep(std::time::Duration::from_millis(16));
                let z = paint(&st, &format!("move{i}-{light}"));
                assert!(!z.iter().any(|a| matches!(a, Act::WallPick(_))), "кадр {i}");
                assert!(z.contains(&Act::WallsWeb(false)) && z.contains(&Act::WallsBack));
            }
            // без ключа 18+ не включить
            assert!(!z.contains(&Act::WhPurity(2)));
        }
    }
}
