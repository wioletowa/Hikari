// Wallhaven (wallhaven.cc): вкладка окна обоев (walls.rs), как плагин Noctalia — теги,
// категории, чистота (NSFW — только с ключом API), сортировка, соотношение сторон, разрешение,
// страницы. Щелчок по миниатюре скачивает картинку в папку обоев и ставит её. Сеть — curl в нитях
// (только https); миниатюры — в кеше ~/.cache/hikari/wallhaven. Ключ — настройки → обои.

use crate::app::{App, Msg, SKind, State};
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::{Img, R};
use crate::setnew::pill;
use crate::ui::{Act, Cur, Field, Ui};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

const API: &str = "https://wallhaven.cc/api/v1/search";
/// сетка 4×4: своя страница — 16 картинок; у API страница — 24, своя собирается из одной-двух его
const COLS: i32 = crate::walls::COLS as i32;
const ROWS: i32 = crate::walls::ROWS as i32;
const PER: usize = (COLS * ROWS) as usize;
const API_PER: usize = 24;

pub const SORTS: &[(&str, &str)] = &[
    ("date_added", "дата добавления"),
    ("relevance", "по запросу"),
    ("random", "случайно"),
    ("views", "просмотры"),
    ("favorites", "в избранном"),
    ("toplist", "лучшие"),
    ("hot", "популярное"),
];
pub const RATIOS: &[(&str, &str)] = &[
    ("", "любое"),
    ("landscape", "широкие"),
    ("portrait", "вертикальные"),
    ("16x9", "16:9"),
    ("16x10", "16:10"),
    ("21x9", "21:9"),
    ("32x9", "32:9"),
    ("9x16", "9:16"),
    ("1x1", "1:1"),
    ("3x2", "3:2"),
    ("4x3", "4:3"),
];

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub thumb: String,
    /// превью с пропорциями самой картинки: для большого просмотра
    pub big: String,
    pub full: String,
    pub res: String,
    /// sfw | sketchy | nsfw: рамка у миниатюры
    pub purity: String,
}

/// состояние окна: фильтры, страница, найденное, миниатюры
pub struct Wh {
    pub query: Field,
    pub width: Field,
    pub height: Field,
    /// общее, аниме, люди
    pub cats: [bool; 3],
    /// SFW, сомнительно, NSFW
    pub purity: [bool; 3],
    pub sort: usize,
    pub desc: bool,
    pub ratio: usize,
    pub exact: bool,
    pub page: u32,
    pub last: u32,
    pub items: Vec<Item>,
    pub thumbs: HashMap<String, Option<Rc<Img>>>,
    pub loading: bool,
    /// раскрыт ли отбор
    pub tune: bool,
    pub err: String,
    /// качаем и ставим эту
    pub applying: Option<String>,
    /// номер запроса: ответы прошлых — мимо
    pub gen: u64,
}

impl Default for Wh {
    fn default() -> Wh {
        Wh {
            query: Field::default(),
            width: Field::default(),
            height: Field::default(),
            cats: [true, true, false],
            purity: [true, false, false],
            sort: 0,
            desc: true,
            ratio: 1,
            exact: false,
            page: 1,
            last: 1,
            items: vec![],
            thumbs: HashMap::new(),
            loading: false,
            tune: false,
            err: String::new(),
            applying: None,
            gen: 0,
        }
    }
}

fn bits(b: &[bool; 3]) -> String {
    b.iter().map(|x| if *x { '1' } else { '0' }).collect()
}

fn thumbs_dir() -> PathBuf {
    hikari_px::paths::cache_dir().join("hikari/wallhaven")
}

/// папка, куда ложатся скачанные обои: своя из настроек, иначе папка обоев, иначе ~/Pictures/Wallpapers
fn download_dir(st: &State) -> PathBuf {
    for d in [&st.set.wallhaven_dir, &st.set.wall_dir] {
        if !d.trim().is_empty() {
            return hikari_px::paths::expand(d);
        }
    }
    hikari_px::paths::pictures().join("Wallpapers")
}

/// запрос страницы: (найденное, последняя страница) или ошибка
fn search(params: &[(&'static str, String)], key: &str) -> Result<(Vec<Item>, u32), String> {
    let mut c = crate::proc::curl_get(20, 4 << 20, API, params);
    c.args(["-f", "-H", "Accept: application/json"]);
    if !key.is_empty() {
        c.arg("-H").arg(format!("X-API-Key: {key}"));
    }
    let out = c
        .output()
        .map_err(|_| crate::i18n::tr("нужен curl").to_string())?;
    if !out.status.success() {
        return Err(crate::i18n::tr("Wallhaven не ответил (сеть или неверный ключ)").to_string());
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| crate::i18n::tr("непонятный ответ Wallhaven").to_string())?;
    let items = v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let s = |k: &str| x[k].as_str().map(String::from);
                    // только картинки с самого wallhaven.cc
                    let full = s("path").filter(|u| u.starts_with("https://w.wallhaven.cc/"))?;
                    let thumb = x["thumbs"]["small"]
                        .as_str()
                        .filter(|u| u.starts_with("https://th.wallhaven.cc/"))?
                        .to_string();
                    let big = x["thumbs"]["original"].as_str().filter(|u| u.starts_with("https://th.wallhaven.cc/")).unwrap_or(&thumb).to_string();
                    let id = s("id").filter(|i| i.chars().all(|c| c.is_ascii_alphanumeric()))?;
                    Some(Item {
                        id,
                        thumb,
                        big,
                        full,
                        res: s("resolution").unwrap_or_default(),
                        purity: s("purity").unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    // всего найдено — из него число своих страниц
    Ok((items, v["meta"]["total"].as_u64().unwrap_or(0) as u32))
}

/// миниатюра: из кеша или скачать, потом вырезать под клетку
fn thumb(it: &Item, w: u32, h: u32) -> Option<Img> {
    let src = fetched(&it.id, &it.thumb)?;
    let (x, y, cw, ch) = crate::wall::cover_rect(src.width(), src.height(), w, h);
    let crop = image::imageops::crop_imm(&src, x, y, cw, ch).to_image();
    Some(crate::icons::from_rgba(&image::imageops::resize(
        &crop,
        w,
        h,
        image::imageops::FilterType::Triangle,
    )))
}

/// превью целиком, без обрезки
pub(crate) fn preview(it: &Item) -> Option<image::RgbaImage> {
    fetched(&format!("{}-big", it.id), &it.big)
}

/// маленькая картинка с сайта: из кеша или скачать
fn fetched(name: &str, url: &str) -> Option<image::RgbaImage> {
    let dir = thumbs_dir();
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join(format!("{name}.jpg"));
    if !p.is_file() {
        let tmp = p.with_extension("part");
        let ok = crate::proc::curl(20, 2 << 20)
            .arg("-f")
            .arg("-o")
            .arg(&tmp)
            .arg(url)
            .status()
            .is_ok_and(|s| s.success());
        if !ok || std::fs::rename(&tmp, &p).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
    }
    Some(image::open(&p).ok()?.to_rgba8())
}

/// клетка i на экране
fn cell(i: i32) -> R {
    use crate::walls::{GAP, TH, TW};
    let g = crate::walls::grid();
    R::new(g.x + (i % COLS) * (TW + GAP), g.y + i / COLS * (TH + GAP), TW, TH)
}

/// поиск и кнопка отбора в верхней строке окна обоев
pub fn head(ui: &mut Ui, st: &State, top: R) {
    let t = ui.t;
    let wh = &st.wh;
    // поиск: лупа в конце поля, за ним отбор
    let tune = R::new(top.right() - top.h, top.y, top.h, top.h);
    let f = R::new(top.x, top.y, tune.x - 8 - top.x, top.h);
    let on = st.field_focus == Some("wh_query");
    ui.field(f, &wh.query, "forest, night city…", on, false, Act::SField("wh_query"));
    let go = R::new(f.right() - f.h + 3, f.y + 3, f.h - 6, f.h - 6);
    blob(ui, go, go.h / 2, if wh.loading { t.border } else { t.red });
    icon_mid(ui, go, "search", 18, if wh.loading { t.text_faint } else { t.on_accent });
    ui.zone(go, if wh.loading { Act::Block } else { Act::WhSearch }, Cur::Pointer);
    let c = if wh.tune { t.red } else if ui.hover(tune) { t.dim } else { t.surface_hi.alpha(1.0) };
    blob(ui, tune, tune.h / 2, c);
    icon_mid(ui, tune, "faders", 20, if wh.tune { t.on_accent } else { t.text_hi });
    ui.zone(tune, Act::WhTune, Cur::Pointer);
}

/// вкладка «wallhaven» под верхней строкой; fr — всё окно
pub fn draw(ui: &mut Ui, st: &State, fr: R) {
    let t = ui.t;
    let wh = &st.wh;
    let g = crate::walls::grid();
    // отбор ложится поверх картинок: окно от него не растёт
    let card = R::new(g.x - 6, g.y - 6, g.w + 12, 96);
    let over = wh.tune && ui.hover(card);
    if wh.items.is_empty() {
        let (msg, ink) = if wh.loading {
            (crate::i18n::tr("ищу…"), t.text_dim)
        } else if !wh.err.is_empty() {
            (wh.err.as_str(), t.alert)
        } else {
            (crate::i18n::tr("ничего не нашлось"), t.text_dim)
        };
        ui.cv.text_center(ui.f, PX, R::new(g.x, g.cy() - 12, g.w, 24), msg, ink);
    }
    for (i, it) in wh.items.iter().take(PER).enumerate() {
        let r = cell(i as i32);
        let hov = ui.hover(r) && !over;
        let busy = wh.applying.as_deref() == Some(it.id.as_str());
        crate::walls::tile(ui, r, busy, hov, |ui, r| {
            ui.cv.fill(r, t.surface.alpha(1.0));
            match wh.thumbs.get(&it.id) {
                Some(Some(img)) => ui.cv.image(img, r.x, r.y, 1.0),
                Some(None) => icon_mid(ui, r, "image", 24, t.text_faint),
                None => icon_mid(ui, r, "image", 24, t.dim),
            }
            if busy {
                crate::walls::label(ui, r, crate::i18n::tr("ставлю…"));
            } else if hov {
                crate::walls::label(ui, r, &it.res);
            } else if matches!(it.purity.as_str(), "sketchy" | "nsfw") {
                crate::walls::label(ui, r, crate::i18n::tr(if it.purity == "nsfw" { "18+" } else { "смелые" }));
            }
        });
        ui.zone(r, Act::WhPick(it.id.clone()), Cur::Pointer);
    }
    if wh.tune {
        filters(ui, st, card);
    }
    // страницы
    let b = crate::walls::foot(fr);
    let text = crate::tf!("страница {} из {}", "page {} of {}", wh.page, wh.last);
    // картинка не скачалась, а список остался — сказать об этом здесь
    let (text, ink) = if !wh.err.is_empty() && !wh.items.is_empty() { (wh.err.clone(), t.alert) } else { (text, t.text_dim) };
    ui.cv.text_center(ui.f, PX, b, &text, ink);
    let w = ui.w(PX, "дальше").max(ui.w(PX, "назад")) + 32;
    pill(ui, R::new(b.x, b.y, w, b.h), "назад", false, !wh.loading && wh.page > 1, Act::WhPage(-1));
    pill(ui, R::new(b.right() - w, b.y, w, b.h), "дальше", false, !wh.loading && wh.page < wh.last, Act::WhPage(1));
}

/// отбор двумя строками на своей карточке
fn filters(ui: &mut Ui, st: &State, c: R) {
    const H: i32 = 32;
    let t = ui.t;
    let wh = &st.wh;
    let lift = R::new(c.x - 2, c.y + 2, c.w + 4, c.h + 4);
    blob(ui, lift, 24, crate::gfx::C::hex(0x000000).alpha(if t.light { 0.12 } else { 0.4 }));
    blob(ui, c, 22, t.surface.alpha(1.0));
    ui.zone(c, Act::Block, Cur::Default);
    let b = R::new(c.x + 12, c.y + 12, c.w - 24, c.h - 24);
    // что искать: каждая кнопка сама по себе
    let key = !st.set.wallhaven_key.trim().is_empty();
    let mut x = b.x;
    let chip = |ui: &mut Ui, x: &mut i32, name: &str, on: bool, live: bool, act: Act| {
        let w = ui.w(PX, name) + 24;
        pill(ui, R::new(*x, b.y, w, H), name, on, live, act);
        *x += w + 6;
    };
    for (i, n) in ["общее", "аниме", "люди"].iter().enumerate() {
        chip(ui, &mut x, n, wh.cats[i], true, Act::WhCat(i));
    }
    ui.cv.fill(R::new(x + 5, b.y + 8, 1, H - 16), t.dim);
    x += 17;
    for (i, n) in ["обычные", "смелые", "18+"].iter().enumerate() {
        // последние — только с ключом
        let live = i < 2 || key;
        chip(ui, &mut x, n, wh.purity[i] && live, live, Act::WhPurity(i));
    }
    // порядок, стороны, размер
    let y = b.y + H + 8;
    let mut x = b.x;
    for (name, act) in [
        (SORTS[wh.sort].1, Act::Drop("wh_sort")),
        (if wh.ratio == 0 { "любые стороны" } else { RATIOS[wh.ratio].1 }, Act::Drop("wh_ratio")),
    ] {
        let w = ui.w(PX, name) + 42;
        let r = R::new(x, y, w, H);
        blob(ui, r, H / 2, if ui.hover(r) { t.dim } else { t.border });
        ui.text_in(PX, R::new(r.x + 12, y, w - 34, H), name, t.text);
        icon_mid(ui, R::new(r.right() - 28, y, 22, H), "down", 18, t.text_dim);
        ui.zone(r, act, Cur::Pointer);
        x += w + 6;
    }
    let order = R::new(x, y, H, H);
    blob(ui, order, H / 2, if ui.hover(order) { t.dim } else { t.border });
    icon_mid(ui, order, if wh.desc { "down" } else { "up" }, 18, t.text_hi);
    ui.zone(order, Act::WhOrder, Cur::Pointer);
    let focus = |k: &str| st.field_focus == Some(k);
    let fw = 74;
    let mut x = b.right() - 2 * fw - 18;
    ui.field(R::new(x, y, fw, H), &wh.width, "ширина", focus("wh_w"), false, Act::SField("wh_w"));
    ui.text_center(PX, R::new(x + fw, y, 18, H), "×", t.text_dim);
    ui.field(R::new(x + fw + 18, y, fw, H), &wh.height, "высота", focus("wh_h"), false, Act::SField("wh_h"));
    let name = if wh.exact { "ровно" } else { "не меньше" };
    let w = ui.w(PX, name) + 24;
    x -= w + 6;
    pill(ui, R::new(x, y, w, H), name, false, true, Act::WhExact);
}

impl App {
    /// открыть: первый раз — сразу искать (последние добавленные)
    pub fn wh_opened(&mut self) {
        if self.st.wh.items.is_empty() && !self.st.wh.loading {
            self.wh_search(1);
        }
    }

    pub fn wh_search(&mut self, page: u32) {
        let wh = &mut self.st.wh;
        wh.page = page.max(1);
        wh.loading = true;
        wh.err.clear();
        wh.gen += 1;
        let key = self.st.set.wallhaven_key.trim().to_string();
        let mut purity = wh.purity;
        purity[2] &= !key.is_empty();
        if !purity.iter().any(|x| *x) {
            purity[0] = true;
        }
        let mut cats = wh.cats;
        if !cats.iter().any(|x| *x) {
            cats = [true; 3];
        }
        let sort = SORTS[wh.sort].0;
        let q = wh.query.text.trim().to_string();
        // без запроса «по запросу» отдаёт пустую первую страницу (как замечено в плагине Noctalia)
        let skip = (sort == "relevance" && q.is_empty()) as usize;
        let mut p: Vec<(&'static str, String)> = vec![
            ("categories", bits(&cats)),
            ("purity", bits(&purity)),
            ("sorting", sort.into()),
            ("order", if wh.desc { "desc" } else { "asc" }.into()),
        ];
        if !q.is_empty() {
            p.push(("q", q));
        }
        if !RATIOS[wh.ratio].0.is_empty() {
            p.push(("ratios", RATIOS[wh.ratio].0.into()));
        }
        let (w, h) = (
            wh.width.text.trim().parse::<u32>().ok(),
            wh.height.text.trim().parse::<u32>().ok(),
        );
        if let (Some(w), Some(h)) = (w.filter(|x| *x > 0), h.filter(|x| *x > 0)) {
            p.push((
                if wh.exact { "resolutions" } else { "atleast" },
                format!("{w}x{h}"),
            ));
        }
        // своя страница — картинки [from, from + PER) общего списка: одна-две страницы API
        let from = (wh.page as usize - 1) * PER;
        let (a1, a2) = (from / API_PER + 1, (from + PER - 1) / API_PER + 1);
        let (gen, tx) = (wh.gen, self.tx.clone());
        std::thread::spawn(move || {
            let mut all: Vec<Item> = vec![];
            let mut total = 0;
            let mut err = None;
            for a in a1..=a2 {
                let mut q = p.clone();
                q.push(("page", (a + skip).to_string()));
                match search(&q, &key) {
                    Ok((items, t)) => {
                        all.extend(items);
                        total = t;
                    }
                    Err(e) => {
                        err = Some(e);
                        break;
                    }
                }
            }
            let off = from - (a1 - 1) * API_PER;
            let page: Vec<Item> = all.into_iter().skip(off).take(PER).collect();
            let total = (total as usize).saturating_sub(skip * API_PER);
            let last = total.div_ceil(PER).max(1) as u32;
            let r = match err {
                Some(e) if page.is_empty() => Err(e),
                _ => Ok((page, last)),
            };
            let items = r.as_ref().map(|x| x.0.clone()).unwrap_or_default();
            let _ = tx.send(Msg::WhResults(gen, r));
            // миниатюры по одной, ровно под окно клетки сетки
            let (tw, th) = (crate::walls::TW as u32, crate::walls::TH as u32);
            for it in items {
                let img = thumb(&it, tw, th);
                if tx.send(Msg::WhThumb(gen, it.id.clone(), img)).is_err() {
                    return;
                }
            }
        });
        self.dirty(&SKind::Modal);
    }

    pub fn wh_results(&mut self, gen: u64, r: Result<(Vec<Item>, u32), String>) {
        let wh = &mut self.st.wh;
        if gen != wh.gen {
            return;
        }
        wh.loading = false;
        wh.thumbs.clear();
        match r {
            Ok((items, last)) => {
                wh.last = last;
                wh.items = items;
            }
            Err(e) => {
                wh.items.clear();
                wh.err = e;
            }
        }
        self.dirty(&SKind::Modal);
    }

    pub fn wh_thumb(&mut self, gen: u64, id: String, img: Option<Img>) {
        if gen == self.st.wh.gen {
            self.st.wh.thumbs.insert(id, img.map(Rc::new));
            self.dirty(&SKind::Modal);
        }
    }

    /// щелчок по миниатюре: скачать в папку обоев и поставить
    pub fn wh_pick(&mut self, id: &str) {
        let Some(it) = self.st.wh.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        if self.st.wh.applying.is_some() {
            return;
        }
        self.st.wh.applying = Some(it.id.clone());
        let dir = download_dir(&self.st);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let ext = it
                .full
                .rsplit('.')
                .next()
                .filter(|e| matches!(*e, "jpg" | "jpeg" | "png" | "webp"))
                .unwrap_or("jpg");
            let _ = std::fs::create_dir_all(&dir);
            let p = dir.join(format!("wallhaven-{}.{ext}", it.id));
            let r = if p.is_file() {
                Ok(p)
            } else {
                let tmp = p.with_extension("part");
                let ok = crate::proc::curl(180, 96 << 20)
                    .arg("-f")
                    .arg("-o")
                    .arg(&tmp)
                    .arg(&it.full)
                    .status()
                    .is_ok_and(|s| s.success());
                if ok && std::fs::rename(&tmp, &p).is_ok() {
                    Ok(p)
                } else {
                    let _ = std::fs::remove_file(&tmp);
                    Err(crate::i18n::tr("не скачалось").to_string())
                }
            };
            let _ = tx.send(Msg::WhApplied(r));
        });
        self.dirty(&SKind::Modal);
    }

    pub fn wh_applied(&mut self, r: Result<PathBuf, String>) {
        self.st.wh.applying = None;
        match r {
            Ok(p) => self.set_wall(&p.to_string_lossy()),
            Err(e) => self.st.wh.err = e,
        }
        self.dirty(&SKind::Modal);
    }

    /// клики всплывашки Wallhaven; true — обработано
    pub fn wh_click(&mut self, a: &Act) -> bool {
        let wh = &mut self.st.wh;
        match a {
            Act::WhSearch => {}
            Act::WhCat(i) => wh.cats[*i] = !wh.cats[*i],
            Act::WhPurity(i) => wh.purity[*i] = !wh.purity[*i],
            Act::WhOrder => wh.desc = !wh.desc,
            Act::WhExact => wh.exact = !wh.exact,
            Act::WhTune => {
                wh.tune = !wh.tune;
                self.dirty(&SKind::Modal);
                return true;
            }
            Act::WhPage(d) => {
                let p = (wh.page as i32 + d).clamp(1, wh.last as i32) as u32;
                self.wh_search(p);
                return true;
            }
            Act::WhPick(id) => {
                let id = id.clone();
                self.wh_pick(&id);
                return true;
            }
            _ => return false,
        }
        self.st.field_focus = None;
        self.wh_search(1);
        true
    }

    /// ввод в полях поиска: Enter — искать
    pub fn wh_key(&mut self, e: &smithay_client_toolkit::seat::keyboard::KeyEvent) -> bool {
        use smithay_client_toolkit::seat::keyboard::Keysym;
        let Some(f) = self.st.field_focus.filter(|f| f.starts_with("wh_")) else {
            return false;
        };
        match e.keysym {
            Keysym::Escape => self.st.field_focus = None,
            Keysym::Return | Keysym::KP_Enter => {
                self.st.field_focus = None;
                self.wh_search(1);
            }
            _ => {
                let mods = self.mods;
                let field = match f {
                    "wh_w" => &mut self.st.wh.width,
                    "wh_h" => &mut self.st.wh.height,
                    _ => &mut self.st.wh.query,
                };
                App::edit_field(field, e, &mods);
            }
        }
        self.dirty(&SKind::Modal);
        true
    }
}
