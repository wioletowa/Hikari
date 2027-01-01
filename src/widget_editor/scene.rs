//! Живой экран редактора: картинки виджетов, список слева, прокрутка, вход и выход.
//! Рисунок деталей — stage.rs, расчёт места и история — mod.rs.
use super::stage::{self, Card, Look, Page, Pane, Stage, GROUPS};
use super::Motion;
use crate::app::{App, SKind, State};
use crate::config::Widget;
use crate::gfx::{Canvas, Img, R};
use crate::motion::{key, Feel, Motion as Springs, CALM, LIVELY, QUICK};
use crate::ui::{Act, Cur, Field, Ui};
use crate::widget_layout::Span;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

/// виджеты «не на столе»: им не хватило места или их монитор отключён
const LOST: usize = GROUPS.len();

/// стиль или плагин из списка: его тащат на стол
pub struct Item {
    pub name: String,
    pub size: String,
    pub widget: Widget,
    pub span: Span,
    /// картинка для списка и для стола в его масштабе
    pub img: Img,
    pub tile: Rc<Img>,
}

#[derive(Default)]
pub struct Scene {
    /// выход, размер, обои, тема: от чего зависят фон и стол
    key: String,
    base: Option<Rc<Img>>,
    /// виджеты в масштабе стола и в настоящую величину: вторые — для входа и выхода
    pics: HashMap<u32, Rc<Img>>,
    raws: HashMap<u32, Rc<Img>>,
    pics_at: Option<Instant>,
    pub stale: bool,
    /// на столе есть окна: они растворяются и проступают медленнее, чем пустой стол
    pub windows: bool,
    thumbs: Vec<Option<Img>>,
    /// открытый вид; None — список видов. page — какой вид на второй странице, пока она уезжает
    group: Option<usize>,
    page: usize,
    plugins: bool,
    items: Vec<Item>,
    items_key: String,
    pub find: Field,
    /// прокрутка каждой страницы своя
    scroll: [i32; 2],
    full: Cell<[i32; 2]>,
    /// где остановился вход: 0 — обычный стол, 1 — редактор открыт
    went: Cell<f32>,
    /// когда страница сменилась
    turned: Cell<Option<Instant>>,
    pub motion: Springs,
    /// список картинкой: на входе и выходе он только едет
    side: RefCell<Option<Rc<Img>>>,
    /// обои с виджетами одной картинкой, тоже на время пути; число — с каких обоев снята
    flat: RefCell<Option<(usize, Rc<Img>)>>,
    /// в этом кадре готовились картинки для пути
    pub warmed: Cell<bool>,
    /// последняя картинка каждого виджета: удалённый ещё уменьшается и гаснет
    faces: RefCell<HashMap<u32, Rc<Img>>>,
    /// уже был спокойный кадр: виджет, которого в нём не было, появляется, а не стоит сразу
    ready: Cell<bool>,
    /// где вели виджет в последний раз: сетка гаснет там же
    last: Cell<Option<R>>,
    noticed: Cell<Option<Instant>>,
}

/// части экрана, у которых своя пружина
const TILE: u32 = 1;
const GROW: u32 = 2;
const ALPHA: u32 = 3;
const HANDLES: u32 = 4;
/// подложка часов за объектом
const BEHIND: u32 = 20;
/// по одной на экран
const GLOW: u64 = key(5, 0);
const TARGET: u64 = key(6, 0);
const CHROME: u64 = key(7, 0);
const TURN: u64 = key(8, 0);
const BIN: u64 = key(9, 0);
const OVER: u64 = key(10, 0);
const NOTICE: u64 = key(11, 0);
const RIM: u64 = key(12, 0);
const SCROLL: u32 = 13;

fn blank(st: &State, w: i32, h: i32, f: &mut crate::font::Fonts, ic: &mut crate::icons::Icons, body: impl FnOnce(&mut Ui)) -> Img {
    let mut px = vec![0u32; (w.max(1) * h.max(1)) as usize];
    let mut ui = Ui {
        cv: Canvas::new(&mut px, w.max(1), h.max(1)),
        f,
        ic,
        t: st.t,
        zones: vec![],
        ptr: None,
        down: false,
        anim: false,
        blink: false,
        tr: crate::i18n::tr,
    };
    body(&mut ui);
    drop(ui);
    Img { w: w.max(1), h: h.max(1), px }
}

/// картинка в масштабе стола; дальше её только переставляют
fn shrink(img: &Img, k: f32) -> Img {
    let (w, h) = (((img.w as f32 * k).round() as i32).max(1), ((img.h as f32 * k).round() as i32).max(1));
    let mut px = vec![0u32; (w * h) as usize];
    Canvas::new(&mut px, w, h).image_smooth(img, R::new(0, 0, w, h), 1.0);
    Img { w, h, px }
}

/// что лежит внутри вида: название, виджет, размер
fn looks(st: &State, group: usize) -> Vec<(String, Widget, Span)> {
    use crate::widgets::{CLOCK_STYLES, MEDIA_LOOKS, STYLES};
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let mut out: Vec<(String, Widget, Span)> = vec![];
    let mut add = |name: String, w: Widget, span: Option<Span>| {
        let span = span.unwrap_or_else(|| crate::widget_runtime::span_spec(st, &w).default);
        out.push((name, w, span));
    };
    if group == LOST {
        for (w, _) in super::missing(st, &st.widget_edit_out) {
            let name = crate::widgets::name_of(crate::widgets::KINDS, &w.kind);
            add(format!("{} #{}", tr(name), w.id), w.clone(), None);
        }
        return out;
    }
    let Some(g) = GROUPS.get(group) else { return out };
    let new = |kind: &str, style: &str| {
        let mut w = Widget::new(0, kind);
        if !style.is_empty() {
            w.style = style.into();
        }
        w
    };
    for kind in g.2 {
        match *kind {
            "clock" => {
                for (style, name) in CLOCK_STYLES {
                    let mut w = new(kind, style);
                    if *style == "plain" {
                        (w.seconds, w.date) = (false, Some(false));
                    }
                    add(tr(name), w, None);
                }
            }
            "graph" => STYLES.iter().for_each(|s| add(tr(s.1), new(kind, s.0), None)),
            "net" => add(tr("сеть"), new(kind, "line"), None),
            "media" => {
                for (look, name) in MEDIA_LOOKS {
                    let mut w = new(kind, "bars");
                    w.look = look.to_string();
                    add(tr(name), w, None);
                }
            }
            crate::widget_viz::KIND => {
                crate::widget_viz::STYLES.iter().for_each(|s| add(tr(s.1), new(kind, s.0), None))
            }
            crate::widget_folder::KIND => {
                for (style, name) in crate::widget_folder::STYLES {
                    add(tr(name), new(kind, style), None);
                }
                for style in ["", "cover"] {
                    let mut w = new(kind, style);
                    w.folder.mini = true;
                    add(tr(if style.is_empty() { "мини" } else { "мини, обложка" }), w, None);
                }
            }
            "tileclock" => add(tr("плиточные часы"), new(kind, ""), None),
            _ => add(tr(g.0), new(kind, ""), None),
        }
    }
    out
}

/// виджеты плагинов
fn plugged(st: &State) -> Vec<(String, Widget, Span)> {
    let mut out = vec![];
    for p in &st.plug.list {
        for part in &p.man.widget {
            let label = crate::plugins::lang(&part.name, &part.name_en);
            let label = if label.is_empty() { part.id.as_str() } else { label };
            let mut w = Widget::new(0, "plugin");
            w.source = format!("{}:{}", p.id, part.id);
            let span = crate::widget_runtime::span_spec(st, &w).default;
            out.push((format!("{} · {}", p.man.title(&p.id), label), w, span));
        }
    }
    out
}

/// номера видов, которые подходят под поиск
fn found(st: &State, find: &str) -> Vec<usize> {
    let q = find.trim().to_lowercase();
    let mut all: Vec<usize> = (0..GROUPS.len())
        .filter(|&i| {
            let name = crate::i18n::tr(GROUPS[i].0).to_lowercase();
            q.is_empty() || name.contains(&q) || looks(st, i).iter().any(|l| l.0.to_lowercase().contains(&q))
        })
        .collect();
    if q.is_empty() && super::missing(st, &st.widget_edit_out).next().is_some() {
        all.push(LOST);
    }
    all
}

impl Scene {
    /// держит картинки во весь экран
    pub(crate) fn heavy(&self) -> bool {
        self.base.is_some() || self.flat.borrow().is_some()
    }

    /// картинки готовы, вход тронулся
    pub(crate) fn under_way(&self) -> bool {
        self.flat.borrow().is_some() || self.went.get() >= 1.0
    }
}

impl App {
    /// картинки пути для слоёв
    pub(crate) fn scene_way(&mut self, out: &str, size: (i32, i32), closing: bool) -> Option<Way> {
        let fonts = self.res.widget_fonts.pick(None, true, self.st.set.font_size, &mut self.res.fonts, &mut self.res.wfonts);
        let st = &self.st;
        let mut got = None;
        blank(st, 1, 1, fonts, &mut self.res.icons, |ui| got = way(ui, st, out, &Stage::new(size.0, size.1), size, closing));
        st.scene.warmed.set(false);
        got
    }

    /// есть ли окна на столе, который накрывает редактор
    pub(crate) fn scene_windows(&self) -> bool {
        let wm = &self.st.wm;
        wm.active_ws(&self.st.widget_edit_out).is_some_and(|w| wm.has_windows(w.id))
    }

    pub(crate) fn scene_open(&mut self) {
        self.st.scene = Scene { stale: true, windows: self.scene_windows(), ..Default::default() };
        self.wall_need();
        let out = self.st.widget_edit_out.clone();
        self.wall_extra_need(&out);
    }

    /// Всё тяжёлое — до кадра: фон один раз, картинки виджетов не чаще раза в секунду и не на ходу
    pub(crate) fn scene_prepare(&mut self) {
        let out = self.st.widget_edit_out.clone();
        let (w, h) = self.output_size(&out);
        if !self.st.editing || w <= 0 || h <= 0 {
            return;
        }
        let s = Stage::new(w, h);
        let wall = crate::air::under(&self.st, &out);
        let seen = wall.map_or(0, |i| i.px.as_ptr() as usize);
        let key = format!("{out}|{w}×{h}|{seen}|{}|{:?}", self.st.set.light, self.st.t.bg.0);
        // обои дочитались посреди входа: подменить их после него, чтобы не споткнуться
        let entering = self.st.scene.went.get() < 1.0 && self.st.scene.base.is_some();
        if key != self.st.scene.key && !entering {
            let flat = Img { w: 1, h: 1, px: vec![self.st.t.bg.alpha(1.0).premul()] };
            let soft = stage::backdrop(wall.unwrap_or(&flat), w, h);
            let (f, ic) = (&mut self.res.fonts, &mut self.res.icons);
            let back = blank(&self.st, w, h, f, ic, |ui| stage::back(ui, &soft, w, h));
            let base = blank(&self.st, w, h, f, ic, |ui| {
                ui.cv.blit(&back, 0, 0);
                stage::board(ui, &s, wall);
            });
            let sc = &mut self.st.scene;
            (sc.base, sc.key) = (Some(Rc::new(base)), key);
            sc.stale = true;
            (sc.items_key, sc.thumbs) = (String::new(), vec![]);
        }
        let moving = self.st.widget_editor.gesture.is_some();
        let old = self.st.scene.pics_at.is_none_or(|t| t.elapsed().as_millis() > 900);
        if !moving && !entering && (old || self.st.scene.stale) {
            let ids: Vec<(u32, R)> =
                self.st.widget_frames.iter().filter(|(_, (o, _))| *o == out).map(|(id, (_, r))| (*id, *r)).collect();
            let (mut pics, mut raws) = (HashMap::new(), HashMap::new());
            for (id, r) in ids {
                let Some(w) = self.st.set.widgets.iter().find(|w| w.id == id).cloned() else { continue };
                let raw = self.scene_picture(&w, (r.w, r.h));
                pics.insert(id, Rc::new(shrink(&raw, s.k)));
                raws.insert(id, Rc::new(raw));
            }
            let sc = &mut self.st.scene;
            (sc.pics, sc.raws, sc.pics_at, sc.stale) = (pics, raws, Some(Instant::now()), false);
        }
        if self.st.scene.thumbs.is_empty() {
            let mut all = vec![];
            for g in GROUPS {
                let fonts = self.res.widget_fonts.pick(None, false, self.st.set.font_size, &mut self.res.fonts, &mut self.res.wfonts);
                let st = &self.st;
                let mut img = None;
                blank(st, 1, 1, fonts, &mut self.res.icons, |ui| img = stage::thumb(ui, st, g.2[0]));
                all.push(img);
            }
            self.st.scene.thumbs = all;
        }
        self.scene_items(&s);
    }

    /// открытый вид или вкладка плагинов: их картинки
    fn scene_items(&mut self, s: &Stage) {
        let sc = &self.st.scene;
        let preset = self.st.set.widget_grid.as_ref().map(|l| l.preset);
        let key = match (sc.group, sc.plugins) {
            (Some(g), _) => format!("{g}|{preset:?}|{}", if g == LOST { super::missing(&self.st, &self.st.widget_edit_out).count() } else { 0 }),
            (_, true) => format!("plugins|{preset:?}"),
            // стили ещё уезжают: пусть остаются
            _ => return,
        };
        if key == sc.items_key {
            return;
        }
        let list = match (sc.group, sc.plugins) {
            (Some(g), _) => looks(&self.st, g),
            (_, true) => plugged(&self.st),
            _ => vec![],
        };
        let grid = self.st.widget_grids.get(&self.st.widget_edit_out).copied();
        let mut items = vec![];
        for (name, widget, span) in list {
            let Some(g) = grid else { break };
            let mini = crate::widget_layout::mini(&widget);
            let size = if mini { Some((g.half(), g.half())) } else { g.size(span) };
            let Some(size) = size else { continue };
            let img = self.scene_picture(&widget, size);
            let tile = Rc::new(shrink(&img, s.k));
            // сразу в размере карточки: в кадре её только переставляют
            let img = stage::trim(img);
            let (bw, bh) = stage::look_box(s);
            let k = (bw as f32 / img.w as f32).min(bh as f32 / img.h as f32).min(1.0);
            let img = if k < 1.0 { shrink(&img, k) } else { img };
            let size = if mini { "¼".to_string() } else { format!("{}×{}", span.w, span.h) };
            items.push(Item { name, size, widget, span, img, tile });
        }
        let sc = &mut self.st.scene;
        (sc.items, sc.items_key) = (items, key);
    }

    /// виджет своим шрифтом в настоящую величину
    fn scene_picture(&mut self, w: &Widget, size: (i32, i32)) -> Img {
        let shell = crate::widgets::widget_uses_shell_font(w);
        let fonts = self.res.widget_fonts.pick(
            Some(w), shell, self.st.set.font_size, &mut self.res.fonts, &mut self.res.wfonts,
        );
        let st = &self.st;
        let mut img = None;
        blank(st, 1, 1, fonts, &mut self.res.icons, |ui| img = Some(stage::picture(ui, st, w, size)));
        img.unwrap()
    }

    pub(crate) fn scene_scroll(&mut self, x: f64, y: f64, d: f64) {
        let (w, h) = self.output_size(&self.st.widget_edit_out.clone());
        let s = Stage::new(w, h);
        if !s.side.contains(x, y) {
            return;
        }
        let i = self.st.scene.page() as usize;
        let room = stage::room(&s, self.st.scene.tabs(&self.st));
        // у стилей нет поиска: места больше
        let h = if i == 1 { room.h + 56 } else { room.h };
        let sc = &mut self.st.scene;
        sc.scroll[i] = (sc.scroll[i] + (d * 90.0).round() as i32).clamp(0, (sc.full.get()[i] - h).max(0));
        self.dirty(&SKind::EditStage);
    }

    /// щелчки по списку; true — разобрались
    pub(crate) fn scene_click(&mut self, a: &Act, button: u32) -> bool {
        match a {
            Act::EditGroup(i) => {
                let sc = &mut self.st.scene;
                sc.group = *i;
                if let Some(i) = *i {
                    sc.page = i;
                    sc.scroll[1] = 0;
                    sc.motion.put(key(SCROLL, 1), [0.0; 4]);
                    sc.turned.set(Some(Instant::now()));
                }
                self.st.field_focus = None;
            }
            Act::EditPlugins(on) => {
                let sc = &mut self.st.scene;
                sc.plugins = *on;
                sc.scroll[0] = 0;
                sc.turned.set(Some(Instant::now()));
            }
            // щелчок без переноса: на первое свободное место
            Act::EditNew(i) if button == 0x110 => {
                let Some(it) = self.st.scene.items.get(*i) else { return true };
                let (mut w, span) = (it.widget.clone(), it.span);
                if w.id == 0 {
                    w.id = self.st.widget_editor.next_widget_id(&self.st.set);
                }
                self.widget_place_sized(w, Some(span));
            }
            _ => return false,
        }
        self.dirty(&SKind::EditStage);
        true
    }

    /// повели мышью: виджет на столе, его край или новый из списка. dx, dy — на экране
    pub(crate) fn scene_drag(&mut self, act: &Act, press: (f64, f64), x: f64, y: f64) {
        let (w, h) = self.output_size(&self.st.widget_edit_out.clone());
        let s = Stage::new(w, h);
        let over = s.side.contains(x, y);
        let k = f64::from(s.k);
        let (dx, dy) = ((x - press.0) / k, (y - press.1) / k);
        match act {
            Act::WDrag(id) => self.widget_editor_motion(*id, Motion::Move, over, dx, dy),
            Act::WResize(id, edge) => self.widget_editor_motion(*id, Motion::Edge(*edge), false, dx, dy),
            Act::EditNew(i) => {
                if self.st.widget_editor.gesture.is_none() {
                    let Some(it) = self.st.scene.items.get(*i) else { return };
                    let (mut w, span, tile) = (it.widget.clone(), it.span, it.tile.clone());
                    if w.id == 0 {
                        w.id = self.st.widget_editor.next_widget_id(&self.st.set);
                    }
                    let at = s.back_to((press.0, press.1));
                    self.widget_editor_fresh(w, span, at, tile);
                }
                let id = self.st.widget_editor.gesture.as_ref().map_or(0, |g| g.id);
                self.widget_editor_motion(id, Motion::Move, over, dx, dy);
            }
            _ => {}
        }
    }
}

impl Scene {
    /// кадр закрасит весь холст
    pub fn covers(&self) -> bool {
        self.base.is_some()
    }

    fn tabs(&self, st: &State) -> bool {
        st.plug.list.iter().any(|p| !p.man.widget.is_empty())
    }

    fn page(&self) -> bool {
        self.group.is_some()
    }
}

fn quad(r: R) -> [f32; 4] {
    [r.x, r.y, r.w, r.h].map(|v| v as f32)
}

fn lerp(a: R, b: R, k: f32) -> [f32; 4] {
    let (a, b) = (quad(a), quad(b));
    [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * k)
}

fn whole([x, y, w, h]: [f32; 4]) -> R {
    R::new(x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32)
}

/// насколько видны в редакторе часы, ушедшие под картинку
const DEEP: f32 = 0.45;

fn under(st: &State, id: u32) -> bool {
    st.set.widgets.iter().any(|w| w.id == id && w.kind == "wallclock")
}

/// Виджеты на столе редактора снизу вверх: номер, рамка, показан ли
fn stack(st: &State, out: &str) -> Vec<(u32, R, bool)> {
    let mut all: Vec<_> = st
        .widget_frames
        .iter()
        .filter(|(_, (o, _))| o == out)
        .filter_map(|(id, (_, r))| {
            let w = st.set.widgets.iter().find(|w| w.id == *id)?;
            let z = st.set.widget_grid.as_ref().and_then(|l| l.entries.get(id)).map_or(0, |e| e.z);
            Some(((crate::widget_layout::floats(&w.kind), z, *id), (*id, *r, w.on)))
        })
        .collect();
    all.sort_by_key(|t| t.0);
    all.into_iter().map(|t| t.1).collect()
}

/// k — 0 обычный стол, 1 открытый редактор
pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32, k: f32, closing: bool) {
    let s = Stage::new(w, h);
    if k < 1.0 || closing {
        travel(ui, st, out, &s, (w, h), k, closing);
    } else {
        rest(ui, st, out, &s, (w, h));
    }
}

/// доля пути, за которую экран редактора проступает поверх стола, ещё не двигаясь
pub const FADE: f32 = 0.10;

/// Ход входа и выхода: трогается мягко, без рывка, и мягко садится
fn glide(k: f32) -> f32 {
    let at = |x: f32| 1.0 - (1.0 + 9.0 * x) * (-9.0 * x).exp();
    at(k.clamp(0.0, 1.0)) / at(1.0)
}

/// картинка для пути: без мыши и без зон
fn still(ui: &mut Ui, w: i32, h: i32, body: impl FnOnce(&mut Ui)) -> Img {
    let mut px = vec![0u32; (w * h) as usize];
    let mut own = Ui {
        cv: Canvas::new(&mut px, w, h), f: &mut *ui.f, ic: &mut *ui.ic, t: ui.t, zones: vec![],
        ptr: None, down: false, anim: false, blink: false, tr: ui.tr,
    };
    body(&mut own);
    drop(own);
    Img { w, h, px }
}

/// сколько пути прошло по времени, ровно: 0 — обычный стол, 1 — открытый редактор; и доиграно ли
pub fn clock(st: &State, born: Instant, closing: bool) -> (f32, bool) {
    if !st.animations() {
        return (if closing { 0.0 } else { 1.0 }, true);
    }
    let t = born.elapsed().as_secs_f32() / st.set.anim_speed.max(0.1) / crate::debug::slow();
    course(t, closing, st.scene.windows)
}

/// То же по секундам: экран проступает за своё время, остальное — путь стола
fn course(t: f32, closing: bool, windows: bool) -> (f32, bool) {
    let fade = if windows { 0.24 } else { 0.12 };
    let way = if closing { 0.43 } else { 0.56 };
    if t >= fade + way {
        return (if closing { 0.0 } else { 1.0 }, true);
    }
    let k = match closing {
        false if t < fade => FADE * t / fade,
        false => FADE + (1.0 - FADE) * (t - fade) / way,
        true if t < way => 1.0 - (1.0 - FADE) * t / way,
        true => FADE * (1.0 - (t - way) / fade),
    };
    (k, false)
}

/// Где на пути стол и насколько выехал список
pub fn spot(sc: &Scene, (w, h): (i32, i32), k: f32, closing: bool) -> ([f32; 4], i32) {
    let e = if closing {
        // вышли посреди входа — обратно с того же места
        sc.went.get() * (1.0 - glide((1.0 - k) / (1.0 - FADE)))
    } else {
        let e = glide((k - FADE) / (1.0 - FADE));
        sc.went.set(e);
        e
    };
    let s = Stage::new(w, h);
    (lerp(R::new(0, 0, w, h), s.desk, e), -((1.0 - e) * (s.side.right() + 8) as f32).round() as i32)
}

/// картинки, из которых складывается путь
pub struct Way {
    /// фон с тенью под уменьшенным столом: едущий стол открывает её сам, в конце ничего не вспыхивает
    pub back: Rc<Img>,
    /// обои с виджетами, углы уже круглые
    pub desk: Rc<Img>,
    pub side: Rc<Img>,
}

/// Готовит картинки пути один раз, дальше отдаёт те же
fn way(ui: &mut Ui, st: &State, out: &str, s: &Stage, (w, h): (i32, i32), closing: bool) -> Option<Way> {
    let sc = &st.scene;
    let back = sc.base.clone()?;
    let wall = crate::air::under(st, out);
    let seen = wall.map_or(0, |i| i.px.as_ptr() as usize);
    if sc.flat.borrow().as_ref().is_none_or(|f| f.0 != seen) {
        let img = still(ui, w, h, |own| {
            let (all, rad) = (R::new(0, 0, w, h), 32.0 / s.k);
            let flat = own.t.bg.alpha(1.0);
            own.cv.rounded(all, rad.round() as i32, |cv| match wall {
                Some(img) => cv.image_cover(img, 0.0, 0.0, w as f32, h as f32),
                None => cv.fill(all, flat),
            });
            stage::soft_rim(own, all, rad.round(), s.k);
            for (id, r, on) in stack(st, out) {
                let Some(img) = sc.raws.get(&id) else { continue };
                // спрятанного на обычном столе нет: он проступает вместе с редактором
                let deep = under(st, id);
                let a = if on { 1.0 } else { 0.35 };
                if deep {
                    stage::behind(own, r, a, s.k);
                }
                stage::paint(own, img, quad(r), 4.0, 1.0, if deep { a * DEEP } else { a });
                if !on {
                    let ink = own.t.text_hi;
                    crate::ctlpanel::icon_mid(own, r, "eye_off", (24.0 / s.k) as i32, ink);
                }
                // уходят вместе со столом, а появляются, когда он уже встал
                if closing {
                    stage::cog(own, r, Act::WMenu(id), 1.0, s.k);
                }
            }
        });
        *sc.flat.borrow_mut() = Some((seen, Rc::new(img)));
        sc.warmed.set(true);
    }
    let desk = sc.flat.borrow().as_ref().map(|f| f.1.clone())?;
    let side = sc.side.borrow_mut().get_or_insert_with(|| Rc::new(still(ui, s.side.right() + 8, h, |own| pane(own, st, s, None)))).clone();
    // шестерёнки проступают, когда стол уже встал
    if !closing {
        sc.motion.put(CHROME, [0.0; 4]);
        sc.motion.put(RIM, [0.0; 4]);
    }
    Some(Way { back, desk, side })
}

/// Вход и выход: стол уменьшается от полного экрана и обратно, список выезжает сбоку. k — по времени, ровно.
/// Так рисуется начало и конец, пока экран проступает; сам путь — слоями (layers.rs), если они есть
fn travel(ui: &mut Ui, st: &State, out: &str, s: &Stage, (w, h): (i32, i32), k: f32, closing: bool) {
    let (d, slide) = spot(&st.scene, (w, h), k, closing);
    let Some(p) = way(ui, st, out, s, (w, h), closing) else { return };
    ui.cv.blit(&p.back, 0, 0);
    if whole(d) == R::new(0, 0, w, h) {
        ui.cv.image(&p.desk, 0, 0, 1.0);
    } else {
        ui.cv.image_quick(&p.desk, d[0], d[1], d[2], d[3], 1.0);
    }
    ui.cv.image(&p.side, slide, 0, 1.0);
}

fn rest(ui: &mut Ui, st: &State, out: &str, s: &Stage, (w, h): (i32, i32)) {
    let (sc, ed) = (&st.scene, &st.widget_editor);
    let m = &sc.motion;
    sc.went.set(1.0);
    sc.side.take();
    sc.flat.take();
    if let Some(b) = &sc.base {
        ui.cv.blit(b, 0, 0);
    }
    let sharp = m.one(ui, st, RIM, 1.0, 1.0, QUICK);
    stage::rim(ui, s.desk, sharp);
    ui.zone(R::new(0, 0, w, h), Act::EditDone, Cur::Default);
    ui.zone(s.desk, Act::EditDesk, Cur::Default);
    let edge = 4.0 * s.k;
    let gesture = ed.gesture.as_ref();
    let moving = gesture.filter(|g| g.motion == Motion::Move);
    let sizing = gesture.filter(|g| matches!(g.motion, Motion::Edge(_)));
    let target = ed.view.as_ref().and_then(|v| v.target);
    let shown = |on: bool| if on { 1.0 } else { 0.0 };

    // сетка вокруг переносимого: проявляется, следует и гаснет на месте посадки
    let near = gesture.filter(|g| !g.over);
    if let Some(g) = near {
        let at = if sizing.is_some() { target.unwrap_or(g.from) } else { R::new(g.from.x + g.dx, g.from.y + g.dy, g.from.w, g.from.h) };
        sc.last.set(Some(at));
    }
    let glow = m.one(ui, st, GLOW, 0.0, shown(near.is_some()), QUICK);
    if let (true, Some(at), Some(grid)) = (glow > 0.01, sc.last.get(), st.widget_grids.get(out)) {
        stage::near_grid(ui, s, grid, at, glow);
    }
    // рамка посадки перетекает из клетки в клетку
    if glow == 0.0 || sizing.is_some() {
        m.forget(TARGET);
    }
    let landing = match target.filter(|_| moving.is_some_and(|g| !g.over)) {
        Some(r) => Some(m.rect(ui, st, TARGET, quad(s.put(r)), quad(s.put(r)), Feel(34.0, 1.0))),
        None => m.get(TARGET),
    };
    if let Some(at) = landing {
        stage::landing(ui, s, at, glow, 0.20);
    }

    let chrome = m.one(ui, st, CHROME, 0.0, shown(gesture.is_none()), QUICK);
    let tiles = stack(st, out);
    // удалённые: уменьшаются и гаснут; утащенный на список — в корзину
    let gone: Vec<(u32, Rc<Img>)> = {
        let held = |id: u32| moving.is_some_and(|g| g.id == id);
        sc.faces.borrow().iter().filter(|(id, _)| !held(**id) && !tiles.iter().any(|t| t.0 == **id)).map(|(id, i)| (*id, i.clone())).collect()
    };
    let mut fading = vec![];
    for (id, img) in gone {
        let at = m.get(key(TILE, id)).unwrap_or_default();
        let (cx, cy) = (at[0] + at[2] / 2.0, at[1] + at[3] / 2.0);
        let binned = s.side.contains(f64::from(cx), f64::from(cy));
        let to = if binned { stage::bin(s) } else { (cx, cy) };
        let at = m.rect(ui, st, key(TILE, id), at, [to.0 - at[2] / 2.0, to.1 - at[3] / 2.0, at[2], at[3]], CALM);
        let grow = m.one(ui, st, key(GROW, id), 1.0, if binned { 0.05 } else { 0.6 }, CALM);
        let a = m.one(ui, st, key(ALPHA, id), 1.0, 0.0, CALM);
        if a <= 0.01 {
            sc.faces.borrow_mut().remove(&id);
            [TILE, GROW, ALPHA, HANDLES, BEHIND].iter().for_each(|p| m.forget(key(*p, id)));
        } else {
            fading.push((img, at, grow, a));
        }
    }
    for (img, at, grow, a) in &fading {
        stage::paint(ui, img, *at, edge, *grow, *a);
    }
    let mut busy = None;
    for (id, r, on) in tiles {
        if moving.is_some_and(|g| g.id == id) {
            continue;
        }
        let Some(img) = sc.pics.get(&id) else { continue };
        let stretched = sizing.is_some_and(|g| g.id == id);
        let to = quad(s.put(r));
        let base = if on { 1.0 } else { 0.35 };
        let new = sc.ready.get() && !m.has(key(TILE, id));
        // новый размер встаёт сразу: картинку не тянет
        if m.get(key(TILE, id)).is_some_and(|a| (a[2] - to[2]).abs() > 1.5 || (a[3] - to[3]).abs() > 1.5) {
            m.put(key(TILE, id), to);
        }
        let at = m.rect(ui, st, key(TILE, id), to, to, CALM);
        let grow = m.one(ui, st, key(GROW, id), if new { 0.6 } else { 1.0 }, 1.0, LIVELY);
        let a = m.one(ui, st, key(ALPHA, id), if new { 0.0 } else { base }, base, QUICK);
        // только что поставленный ещё опускается: тень гаснет вместе с ним
        let lift = ((grow - 1.0) / 0.06).clamp(0.0, 1.0);
        if lift > 0.02 {
            stage::shade(ui, at, grow, lift);
        }
        // часы за объектом: темнее и на подложке, чтобы было видно, что они ушли под картинку
        let back = shown(under(st, id));
        let deep = m.one(ui, st, key(BEHIND, id), back, back, QUICK);
        if deep > 0.01 {
            stage::behind(ui, whole(at), deep * a, 1.0);
        }
        stage::paint(ui, img, at, edge, grow, a * (1.0 - (1.0 - DEEP) * deep));
        sc.faces.borrow_mut().insert(id, img.clone());
        let r = whole(at);
        ui.zone(r, Act::WDrag(id), Cur::Grab);
        if !on {
            let ink = ui.t.text_hi;
            crate::ctlpanel::icon_mid(ui, r, "eye_off", 24, ink);
        }
        // один размер — тянуть не за что
        let grows = st.set.widgets.iter().find(|w| w.id == id).is_some_and(|w| crate::widget_runtime::span_spec(st, w).allowed.len() > 1);
        let under = ui.ptr.is_some_and(|p| r.inset(-14).contains(p.0, p.1));
        let hold = grows && (stretched || st.sel_widget == id && gesture.is_none() && under);
        let h = m.one(ui, st, key(HANDLES, id), 0.0, shown(hold), QUICK);
        if stretched {
            busy = Some((r, id, h));
        } else {
            if h > 0.01 {
                stage::handles(ui, r, id, h);
            }
            stage::gear(ui, r, Act::WMenu(id), chrome);
        }
    }
    sc.ready.set(true);
    // виджет стоит как был, новый размер — рамкой поверх него
    if let Some((r, id, h)) = busy {
        if let Some(to) = target {
            stage::landing(ui, s, quad(s.put(to)), 1.0, 0.10);
        }
        stage::handles(ui, r, id, h);
    }

    pane(ui, st, s, moving.filter(|g| g.fresh.is_none() && (g.over || ui.ptr.is_some_and(|p| s.near_bin(p.0)))).map(|g| g.over));

    // поднятый — поверх всего
    if let Some(g) = moving {
        let img = match &g.fresh {
            Some(_) => g.tile.as_ref(),
            None => sc.pics.get(&g.id),
        };
        if let Some(img) = img {
            let mut to = quad(s.put(R::new(g.from.x + g.dx, g.from.y + g.dy, g.from.w, g.from.h)));
            let binned = g.over && g.fresh.is_none();
            if let (true, Some(p)) = (binned, ui.ptr) {
                (to[0], to[1]) = (p.0 as f32 - to[2] / 2.0, p.1 as f32 - to[3] / 2.0);
            }
            let new = !m.has(key(TILE, g.id));
            let at = m.rect(ui, st, key(TILE, g.id), to, to, Feel(75.0, 1.0));
            let size = if binned { stage::tiny(to[2], to[3]) } else { 1.06 };
            let grow = m.one(ui, st, key(GROW, g.id), if new { 0.6 } else { 1.0 }, size, LIVELY);
            let a = m.one(ui, st, key(ALPHA, g.id), if new { 0.0 } else { 1.0 }, 0.96, QUICK);
            stage::shade(ui, at, grow, a);
            stage::paint(ui, img, at, edge, grow, a);
            sc.faces.borrow_mut().insert(g.id, img.clone());
        }
    }

    // «нет места» само уходит через пару секунд
    if ed.notice != sc.noticed.get().is_some() {
        sc.noticed.set(ed.notice.then(Instant::now));
    }
    let fresh = sc.noticed.get().is_some_and(|t| t.elapsed().as_millis() < 2500);
    let a = m.one(ui, st, NOTICE, 0.0, shown(fresh), QUICK);
    if a > 0.01 {
        stage::notice(ui, s, "нет места", a);
    }
}

/// drop — к списку несут виджет со стола; true — он уже над ним
fn pane(ui: &mut Ui, st: &State, s: &Stage, drop: Option<bool>) {
    let sc = &st.scene;
    let m = &sc.motion;
    let shown = |on: bool| if on { 1.0 } else { 0.0 };
    let name = GROUPS.get(sc.page).map_or("не на столе", |g| g.0);
    let looks: Vec<Look> = sc
        .items
        .iter()
        .enumerate()
        .map(|(i, it)| Look { name: &it.name, size: &it.size, img: &it.img, act: Act::EditNew(i) })
        .collect();
    let tabs = sc.tabs(st);
    let cards: Vec<Card> = if tabs && sc.plugins {
        let q = sc.find.text.trim().to_lowercase();
        sc.items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.name.to_lowercase().contains(&q))
            .map(|(i, it)| Card { kind: "plugin", name: &it.name, icon: "puzzle", img: Some(&it.img), act: Act::EditNew(i) })
            .collect()
    } else {
        found(st, &sc.find.text)
            .into_iter()
            .map(|i| match GROUPS.get(i) {
                Some(g) => Card {
                    kind: g.2[0],
                    name: g.0,
                    icon: g.1,
                    img: sc.thumbs.get(i).and_then(|t| t.as_ref()),
                    act: Act::EditGroup(Some(i)),
                },
                None => Card { kind: "lost", name: "не на столе", icon: "grid", img: None, act: Act::EditGroup(Some(LOST)) },
            })
            .collect()
    };
    let scroll = [0, 1].map(|i| {
        let to = [sc.scroll[i] as f32; 4];
        m.rect(ui, st, key(SCROLL, i as u32), to, to, Feel(26.0, 1.0))[0]
    });
    let view = Pane {
        kinds: Page::Kinds { cards: &cards, find: &sc.find, plugins: tabs.then_some(sc.plugins) },
        looks: Page::Looks { name, looks: &looks },
        turn: m.one(ui, st, TURN, shown(sc.page()), shown(sc.page()), Feel(20.0, 1.0)),
        on_looks: sc.page(),
        secs: sc.turned.get().map_or(9.0, |t| t.elapsed().as_secs_f32() / st.set.anim_speed.max(0.1) / crate::debug::slow()).max(if st.animations() { 0.0 } else { 9.0 }),
        scroll,
        bin: m.one(ui, st, BIN, 0.0, shown(drop.is_some()), QUICK),
        over: m.one(ui, st, OVER, 0.0, shown(drop == Some(true)), QUICK),
        preset: st.set.widget_grid.as_ref().map(|l| l.preset).unwrap_or_default(),
    };
    let full = stage::side(ui, st, s, &view);
    // страницу, которой сейчас не видно, не меряли: её высота прежняя
    let was = sc.full.get();
    sc.full.set([0, 1].map(|i| if full[i] > 0 { full[i] } else { was[i] }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::C;
    use crate::widget_folder::{draw_open, Entry, Folder};
    use crate::widget_layout::{Grid, Layout, Position, Preset};

    fn wall() -> Img {
        let (w, h) = (1920, 1080);
        let px = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                let hill = 0.62 + 0.10 * (x * 7.0).sin() + 0.04 * (x * 19.0).cos();
                let c = if y > hill { C::hex(0x1d3040) } else { C::hex(0x2c4f7c).lerp(C::hex(0xd99a7c), y / hill) };
                c.0 | 0xff00_0000
            })
            .collect();
        Img { w, h, px }
    }

    fn state(light: bool, (w, h): (i32, i32)) -> (State, Grid) {
        let grid = Grid::new(Preset::Medium, (w, h), R::new(0, 0, w, h)).unwrap();
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        st.set.light = light;
        st.set.anim_speed = 1.0;
        st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
        (st.media.title, st.media.artist, st.media.length) = ("Resonance".into(), "HOME".into(), 212.0);
        for i in 0..90 {
            st.sys.h_cpu.push(0.4 + 0.3 * (i as f32 * 0.4).sin());
            st.sys.h_rx.push(3e6 + 2e6 * (i as f32 * 0.23).sin());
        }
        st.viz_push(crate::widget_viz::tests::sound());
        st.wall = Some(Rc::new(wall()));
        (st.editing, st.widget_edit_out) = (true, "A".into());
        st.widget_grids.insert("A".into(), grid);
        let apps = ["firefox", "org.gnome.Nautilus", "org.gnome.Settings", "org.gnome.Calculator", "org.gnome.Loupe", "org.gnome.TextEditor"];
        let apps: Vec<Entry> = apps.iter().map(|a| Entry { id: a.to_string(), icon: a.to_string(), ..Default::default() }).collect();
        let mut l = Layout::default();
        st.set.widgets = vec![];
        for (i, (kind, style, col, row, sw, sh, q)) in [
            ("clock", "stack", 0, 0, 2, 2, None), ("cal", "", 2, 0, 1, 1, None), ("graph", "bars", 0, 3, 2, 1, None),
            ("viz", "wave", 5, 3, 4, 1, None), ("folder", "", 3, 3, 1, 1, None), ("folder", "ring", 4, 3, 1, 1, None),
            ("folder", "", 4, 1, 1, 1, Some(0)), ("folder", "cover", 4, 1, 1, 1, Some(1)), ("folder", "", 4, 1, 1, 1, Some(2)),
            ("media", "bars", 7, 0, 3, 1, None), ("wallclock", "serif", 7, 1, 2, 1, None),
        ].into_iter().enumerate() {
            let id = i as u32 + 1;
            let mut w = Widget::new(id, kind);
            w.style = style.into();
            w.on = id != 3;
            w.folder.apps = apps.clone();
            w.folder.mini = q.is_some();
            st.set.widgets.push(w);
            let span = Span::new(sw, sh);
            l.apply(id, "A", span, Position::Grid { col, row, cols: grid.cols, rows: grid.rows });
            l.set_quarter(id, q);
        }
        st.set.widget_grid = Some(l);
        let got = crate::widget_layout::resolve_widgets(&st.set, "A", &grid, &[], true);
        st.widget_frames = got.into_iter().map(|(id, r)| (id, ("A".into(), r))).collect();
        (st, grid)
    }

    /// то же, что scene_prepare, но без App
    fn prepare(st: &mut State, (w, h): (i32, i32), f: &mut crate::font::Fonts, ic: &mut crate::icons::Icons) {
        let s = Stage::new(w, h);
        let wall = st.wall.clone().unwrap();
        let soft = stage::backdrop(&wall, w, h);
        let back = blank(st, w, h, f, ic, |ui| stage::back(ui, &soft, w, h));
        let base = blank(st, w, h, f, ic, |ui| {
            ui.cv.blit(&back, 0, 0);
            stage::board(ui, &s, Some(&wall));
        });
        let (mut pics, mut raws) = (HashMap::new(), HashMap::new());
        for w in &st.set.widgets {
            let r = st.widget_frames[&w.id].1;
            let mut img = None;
            blank(st, 1, 1, f, ic, |ui| img = Some(stage::picture(ui, st, w, (r.w, r.h))));
            let raw = img.unwrap();
            pics.insert(w.id, Rc::new(shrink(&raw, s.k)));
            raws.insert(w.id, Rc::new(raw));
        }
        let mut thumbs = vec![];
        for g in GROUPS {
            let mut img = None;
            blank(st, 1, 1, f, ic, |ui| img = stage::thumb(ui, st, g.2[0]));
            thumbs.push(img);
        }
        let mut items = vec![];
        let list = st.scene.group.map(|g| looks(st, g)).unwrap_or_default();
        for (name, widget, span) in list {
            let g = st.widget_grids["A"];
            let size = if crate::widget_layout::mini(&widget) { (g.half(), g.half()) } else { g.size(span).unwrap() };
            let mut img = None;
            blank(st, 1, 1, f, ic, |ui| img = Some(stage::picture(ui, st, &widget, size)));
            let img = img.unwrap();
            let tile = Rc::new(shrink(&img, s.k));
            items.push(Item { name, size: format!("{}×{}", span.w, span.h), widget, span, img: stage::trim(img), tile });
        }
        let sc = &mut st.scene;
        sc.page = sc.group.unwrap_or(0);
        (sc.base, sc.pics, sc.raws, sc.thumbs, sc.items) = (Some(Rc::new(base)), pics, raws, thumbs, items);
    }

    /// живой экран: вход, покой, перенос, новый из списка, удаление, стили; действия на своих местах
    #[test]
    fn scene_looks() {
        let size = (1920, 1080);
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        for light in [false, true] {
            // корзина — только у списка, а не с первого движения
            let s = Stage::new(1920, 1080);
            assert!(s.near_bin(600.0) && !s.near_bin(640.0) && s.near_bin(f64::from(s.side.x)));
            for shot in ["enter", "still", "hover", "drag", "resize", "new", "drop", "looks", "folders", "graphs"] {
                let (mut st, grid) = state(light, size);
                st.scene.group = match shot {
                    "looks" | "new" => Some(1),
                    "folders" => Some(0),
                    "graphs" => Some(2),
                    _ => None,
                };
                prepare(&mut st, size, &mut f, &mut icons);
                let s = Stage::new(size.0, size.1);
                let from = st.widget_frames[&2].1;
                if ["drag", "drop"].contains(&shot) {
                    let mut g = super::super::Gesture::new(2, "A".into(), from, Motion::Move);
                    (g.dx, g.dy, g.over) = if shot == "drag" { (400, 330, false) } else { (-900, 300, true) };
                    st.widget_editor.view = super::super::calculate(&st, &g, false).map(|(_, p)| super::super::View { target: p.target.map(|t| t.1) });
                    st.widget_editor.gesture = Some(g);
                }
                if shot == "resize" {
                    // музыка 3×1 ужата: рамка нового размера лежит поверх виджета, сам он прежний
                    let from = st.widget_frames[&10].1;
                    let mut g = super::super::Gesture::new(10, "A".into(), from, Motion::Edge(2));
                    g.dx = -grid.cell;
                    let (_, p) = super::super::calculate(&st, &g, false).unwrap();
                    let target = p.target.unwrap().1;
                    assert!(target.w < from.w && target.x == from.x);
                    st.widget_editor.view = Some(super::super::View { target: Some(target) });
                    st.widget_editor.gesture = Some(g);
                }
                if shot == "new" {
                    let it = &st.scene.items[3];
                    let (sw, sh) = grid.size(it.span).unwrap();
                    let mut g = super::super::Gesture::new(99, "A".into(), R::new(700, 690, sw, sh), Motion::Move);
                    (g.fresh, g.span, g.tile) = (Some(it.widget.clone()), Some(it.span), Some(it.tile.clone()));
                    st.widget_editor.view = super::super::calculate(&st, &g, false).map(|(_, p)| super::super::View { target: p.target.map(|t| t.1) });
                    st.widget_editor.gesture = Some(g);
                }
                st.scene.motion.put(GLOW, [1.0; 4]);
                st.set.animations = false;
                st.sel_widget = 2;
                let mut buf = vec![0u32; (size.0 * size.1) as usize];
                let at = s.put(from);
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, size.0, size.1), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: Some(if shot == "hover" { (330.0, 650.0) } else { ((at.x + 40) as f64, (at.y + 80) as f64) }), down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                draw(&mut ui, &st, "A", size.0, size.1, if shot == "enter" { 0.25 } else { 1.0 }, false);
                let hit = |x: i32, y: i32| ui.zones.iter().rev().find(|z| z.r.contains(x as f64, y as f64)).map(|z| z.act.clone());
                match shot {
                    "enter" => assert!(ui.zones.is_empty(), "пока едет, нажимать нечего"),
                    "still" => {
                        assert_eq!(hit(at.x + 40, at.y + 80), Some(Act::WDrag(2)));
                        assert_eq!(hit(at.right() - 6, at.y + 6), Some(Act::WMenu(2)));
                        // у календаря размер один: ручек нет
                        assert!(!ui.zones.iter().any(|z| matches!(z.act, Act::WResize(..))));
                        assert_eq!(hit(s.desk.right() + 6, 6), Some(Act::EditDone));
                        assert_eq!(hit(s.desk.right() - 20, s.desk.bottom() - 20), Some(Act::EditDesk));
                        assert!(ui.zones.iter().any(|z| z.act == Act::EditGroup(Some(1))));
                    }
                    "looks" => assert!(ui.zones.iter().any(|z| z.act == Act::EditNew(0))),
                    _ => {}
                }
                drop(ui);
                if shot == "hover" {
                    // карточка под мышью (вторая в третьем ряду): угол её окошка остаётся круглым
                    let px = |x: usize, y: usize| buf[y * size.0 as usize + x];
                    let (x, y) = (232 + 50 - 6, 552 + 50 - 6);
                    assert_eq!(px(x + 1, y + 1), px(x - 8, y + 1), "в углу виден фон карточки");
                    assert_ne!(px(x + 40, y + 2), px(x + 40, y - 3), "верх окошка на месте");
                }
                save(&buf, size, &format!("editor-{shot}-{}", if light { "light" } else { "dark" }));
            }
        }
    }

    /// вход: ни рывка на старте, ни скачка в конце, где кадр входа сменяется обычным
    #[test]
    fn entering_starts_softly_and_ends_without_a_jump() {
        let steps: Vec<f32> = (0..=33).map(|i| glide(i as f32 / 33.0)).collect();
        assert_eq!((steps[0], steps[33]), (0.0, 1.0));
        let most = steps.windows(2).map(|p| p[1] - p[0]).fold(0.0, f32::max);
        assert!(steps[1] < 0.04 && most < 0.11, "{} {most}", steps[1]);

        let size = (1920, 1080);
        let (mut st, _) = state(false, size);
        let (mut f, mut icons) = (crate::font::Fonts::new(), crate::icons::Icons::new("Adwaita"));
        prepare(&mut st, size, &mut f, &mut icons);
        st.set.animations = false;
        let shots: Vec<Vec<u32>> = [(0.08, false), (0.22, false), (0.35, false), (0.999, false), (1.0, false), (1.0, true)]
            .into_iter()
            .map(|(k, closing)| {
                if closing {
                    st.scene.went.set(1.0);
                }
                let img = blank(&st, size.0, size.1, &mut f, &mut icons, |ui| draw(ui, &st, "A", size.0, size.1, k, closing));
                save(&img.px, size, &format!("travel-{}-{closing}", (k * 1000.0) as i32));
                img.px
            })
            .collect();
        for (i, name) in [(3, "вход"), (5, "выход")] {
            // уменьшенные картинки чуть отличаются резкостью; заметная разница — это скачок
            let far = |a: u32, b: u32| [16, 8, 0].iter().any(|s| (a >> s & 255).abs_diff(b >> s & 255) > 48);
            let n = shots[i].iter().zip(&shots[4]).filter(|(a, b)| far(**a, **b)).count();
            // на входе шестерёнок ещё нет: их девять
            assert!(n < 12000, "{name}: {n} точек");
        }
    }

    #[test]
    fn the_course_runs_evenly_to_the_end() {
        for (closing, windows) in [(false, false), (false, true), (true, false), (true, true)] {
            let all: Vec<f32> = (0..=100).map(|i| course(i as f32 / 100.0, closing, windows).0).collect();
            let (from, to) = if closing { (1.0, 0.0) } else { (0.0, 1.0) };
            assert_eq!((all[0], all[100]), (from, to));
            assert!(all.windows(2).all(|p| if closing { p[1] <= p[0] } else { p[1] >= p[0] }));
            assert!(all.windows(2).all(|p| (p[1] - p[0]).abs() < 0.03));
        }
    }

    /// край стола на ходу: яркость линии почти не зависит от того, на какую долю пикселя он встал
    #[test]
    fn the_moving_rim_does_not_shimmer() {
        let k = 0.75;
        let n = 64;
        let mut px = vec![0u32; n * n];
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        let (st, _) = state(false, (1920, 1080));
        let img = blank(&st, 60, 60, &mut f, &mut icons, |ui| stage::soft_rim(ui, R::new(0, 0, 60, 60), 8.0, k));
        // строка через середину с прозрачным полем, как в layers.rs
        (0..60).for_each(|x| px[x + 2] = img.px[30 * 60 + x] >> 24);
        let at = |x: f32| {
            let (i, t) = (x.floor().max(0.0) as usize, x - x.floor());
            px[i] as f32 * (1.0 - t) + px[i + 1] as f32 * t
        };
        // вся линия на экране: сумма проб через 1/k пикселя картинки
        let sums: Vec<f32> = (0..16).map(|p| (0..8).map(|i| at((i as f32 + p as f32 / 16.0) / k)).sum()).collect();
        let (lo, hi) = sums.iter().fold((f32::MAX, 0.0f32), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(hi / lo < 1.3, "{sums:?}");
        assert!((60.0..85.0).contains(&((lo + hi) / 2.0)), "яркость как у линии в покое: {sums:?}");
    }

    fn save(buf: &[u32], (w, h): (i32, i32), name: &str) {
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let rgb = buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(format!("{dir}/{name}.png")).unwrap();
    }

    /// папка: закрыта, на полпути, раскрыта, у края экрана
    #[test]
    fn folder_looks() {
        let (w, h) = (1920, 1080);
        let (st, grid) = state(false, (w, h));
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        let apps: Vec<String> = st.set.widgets[4].folder.apps.iter().map(|a| a.icon.clone()).collect();
        let img = blank(&st, w, h, &mut f, &mut icons, |ui| {
            ui.cv.image_smooth(st.wall.as_ref().unwrap(), R::new(0, 0, w, h), 1.0);
            let f = Folder { style: "", cover: "", apps: &apps };
            for (col, row, k) in [(1, 1, 0.0), (3, 1, 0.4), (6, 1, 1.0), (9, 4, 1.0)] {
                draw_open(ui, &f, grid.rect(col, row, Span::new(1, 1)).unwrap(), (w, h), k, |_| k, None);
            }
        });
        save(&img.px, (w, h), "folder");
    }

    /// замер кадра: `cargo test frame_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "замер времени"]
    fn frame_cost() {
        let size = (1920, 1080);
        let (mut st, _) = state(false, size);
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        prepare(&mut st, size, &mut f, &mut icons);
        st.folder = Some(crate::widget_folder::opened(5, st.widget_frames[&5].1));
        let mut buf = vec![0u32; (size.0 * size.1) as usize];
        {
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, size.0, size.1), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            let s = Stage::new(size.0, size.1);
            st.set.animations = false;
            let wall = st.wall.clone().unwrap();
            let d = quad(s.desk);
            let base = st.scene.base.clone().unwrap();
            let grid = st.widget_grids["A"];
            let mut time = |name: &str, body: &mut dyn FnMut(&mut Ui)| {
                body(&mut ui);
                let t = Instant::now();
                (0..10).for_each(|_| body(&mut ui));
                println!("  {name}: {:.2} мс", t.elapsed().as_secs_f32() * 100.0);
            };
            time("фон", &mut |ui| ui.cv.blit(&base, 0, 0));
            time("обои на ходу", &mut |ui| ui.cv.image_cover(&wall, d[0], d[1], d[2], d[3]));
            time("угасание", &mut |ui| ui.cv.fade_all(0.9));
            time("список", &mut |ui| pane(ui, &st, &s, None));
            time("подложка списка", &mut |ui| { let c = ui.t.bg.alpha(0.94); crate::ctlpanel::blob(ui, s.side, 38, c) });
            time("подложка сплошная", &mut |ui| { let c = ui.t.bg.alpha(1.0); crate::ctlpanel::blob(ui, s.side, 38, c) });
            time("сетка", &mut |ui| stage::near_grid(ui, &s, &grid, R::new(700, 300, 300, 300), 1.0));
            time("тень", &mut |ui| stage::shade(ui, [700.0, 300.0, 300.0, 300.0], 1.0, 1.0));
            time("виджеты", &mut |ui| st.scene.pics.values().for_each(|i| stage::paint(ui, i, [500.5, 300.0, i.w as f32, i.h as f32], 0.0, 1.0, 1.0)));
            st.set.animations = true;
        }
        for (name, what) in [("вход", 0), ("покой", 1), ("папка", 2)] {
            let mut all = vec![];
            for i in 0..24 {
                let k = (i as f32 + 0.5) / 24.0;
                let t = Instant::now();
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, size.0, size.1), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: Some((900.0 + i as f64, 500.0)), down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                ui.cv.clear(crate::theme::CLEAR);
                match what {
                    0 => draw(&mut ui, &st, "A", size.0, size.1, k, false),
                    1 => draw(&mut ui, &st, "A", size.0, size.1, 1.0, false),
                    _ => { crate::widget_folder::draw_screen(&mut ui, &st, size.0, size.1); }
                }
                all.push(t.elapsed().as_secs_f32() * 1000.0);
            }
            let max = all.iter().copied().fold(0.0, f32::max);
            println!("{name}: в среднем {:.1} мс, худший {max:.1} мс", all.iter().sum::<f32>() / all.len() as f32);
        }
    }

    #[test]
    fn search_finds_groups_by_their_styles_too() {
        let (st, _) = state(false, (1920, 1080));
        assert_eq!(found(&st, "").len(), GROUPS.len());
        assert_eq!(found(&st, "плиточ"), [1]);
        assert_eq!(found(&st, "сеть"), [2]);
        assert!(found(&st, "такого нет").is_empty());
    }
}
