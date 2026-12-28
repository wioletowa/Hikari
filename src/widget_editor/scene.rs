//! Живой экран редактора: картинки виджетов, список слева, прокрутка, вход и выход.
//! Рисунок деталей — stage.rs, расчёт места и история — mod.rs.
use super::stage::{self, Card, Held, Look, Page, Stage, GROUPS};
use super::Motion;
use crate::app::{App, SKind, State};
use crate::config::Widget;
use crate::ctlpanel::follow;
use crate::gfx::{Canvas, Img, R};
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
    back: Option<Rc<Img>>,
    base: Option<Rc<Img>>,
    pics: HashMap<u32, Rc<Img>>,
    pics_at: Option<Instant>,
    pub stale: bool,
    thumbs: Vec<Option<Img>>,
    /// открытый вид; None — список видов
    group: Option<usize>,
    plugins: bool,
    items: Vec<Item>,
    items_key: String,
    pub find: Field,
    scroll: i32,
    shown: Cell<(f32, Option<Instant>)>,
    full: Cell<i32>,
    /// где виджеты на экране сейчас: к своему месту они доезжают
    at: RefCell<HashMap<u32, (f32, f32)>>,
    drawn: Cell<Option<Instant>>,
    /// сетка вокруг переносимого проявляется и гаснет
    glow: Cell<f32>,
    last: RefCell<Option<Held>>,
}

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
            "clock" => CLOCK_STYLES.iter().for_each(|s| add(tr(s.1), new(kind, s.0), None)),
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

impl App {
    pub(crate) fn scene_open(&mut self) {
        self.st.scene = Scene { stale: true, ..Default::default() };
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
        let wall = crate::wall::image_on(&self.st, &out);
        let seen = wall.map_or(0, |i| i.px.as_ptr() as usize);
        let key = format!("{out}|{w}×{h}|{seen}|{}|{:?}", self.st.set.light, self.st.t.bg.0);
        if key != self.st.scene.key {
            let flat = Img { w: 1, h: 1, px: vec![self.st.t.bg.alpha(1.0).premul()] };
            let soft = stage::backdrop(wall.unwrap_or(&flat), w, h);
            let (f, ic) = (&mut self.res.fonts, &mut self.res.icons);
            let back = blank(&self.st, w, h, f, ic, |ui| stage::back(ui, &soft, w, h));
            let base = blank(&self.st, w, h, f, ic, |ui| {
                ui.cv.blit(&back, 0, 0);
                stage::board(ui, &s, wall);
            });
            let sc = &mut self.st.scene;
            (sc.back, sc.base, sc.key) = (Some(Rc::new(back)), Some(Rc::new(base)), key);
            sc.stale = true;
            (sc.items_key, sc.thumbs) = (String::new(), vec![]);
        }
        let moving = self.st.widget_editor.gesture.is_some();
        let old = self.st.scene.pics_at.is_none_or(|t| t.elapsed().as_millis() > 900);
        if !moving && (old || self.st.scene.stale) {
            let ids: Vec<(u32, R)> =
                self.st.widget_frames.iter().filter(|(_, (o, _))| *o == out).map(|(id, (_, r))| (*id, *r)).collect();
            let mut pics = HashMap::new();
            for (id, r) in ids {
                let Some(w) = self.st.set.widgets.iter().find(|w| w.id == id).cloned() else { continue };
                pics.insert(id, Rc::new(shrink(&self.scene_picture(&w, (r.w, r.h)), s.k)));
            }
            let sc = &mut self.st.scene;
            (sc.pics, sc.pics_at, sc.stale) = (pics, Some(Instant::now()), false);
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
            _ => String::new(),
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
            let img = stage::trim(img);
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
        let room = stage::room(&s, self.st.scene.tabs(&self.st));
        let sc = &mut self.st.scene;
        sc.scroll = (sc.scroll + (d * 90.0).round() as i32).clamp(0, (sc.full.get() - room.h).max(0));
        self.dirty(&SKind::EditStage);
    }

    /// щелчки по списку; true — разобрались
    pub(crate) fn scene_click(&mut self, a: &Act, button: u32) -> bool {
        match a {
            Act::EditGroup(i) => {
                self.st.scene.group = *i;
                self.st.scene.scroll = 0;
                self.st.scene.shown.set((0.0, None));
                self.st.field_focus = None;
            }
            Act::EditPlugins(on) => {
                self.st.scene.plugins = *on;
                self.st.scene.scroll = 0;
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
    fn tabs(&self, st: &State) -> bool {
        self.group.is_none() && st.plug.list.iter().any(|p| !p.man.widget.is_empty())
    }

    fn page(&self) -> bool {
        self.group.is_some()
    }
}

fn lerp(a: R, b: R, k: f32) -> R {
    let l = |a: i32, b: i32| (a as f32 + (b - a) as f32 * k).round() as i32;
    R::new(l(a.x, b.x), l(a.y, b.y), l(a.w, b.w), l(a.h, b.h))
}

/// k — 0 обычный стол, 1 открытый редактор
pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32, k: f32) {
    let sc = &st.scene;
    let s = Stage::new(w, h);
    let e = 1.0 - (1.0 - k).powi(3);
    let dt = sc.drawn.replace(Some(Instant::now())).map_or(0.0, |t| t.elapsed().as_secs_f32().min(0.05));
    let still = k >= 1.0;
    let ed = &st.widget_editor;
    if still {
        if let Some(b) = &sc.base {
            ui.cv.blit(b, 0, 0);
        }
        ui.zone(R::new(0, 0, w, h), Act::EditDone, Cur::Default);
        ui.zone(s.desk, Act::EditDesk, Cur::Default);
    } else {
        if let Some(b) = &sc.back {
            ui.cv.blit(b, 0, 0);
        }
        // стол уменьшается от полного экрана
        let d = lerp(R::new(0, 0, w, h), s.desk, e);
        crate::barpop::picture(ui, d, (32.0 * e) as i32, |ui| match crate::wall::image_on(st, out) {
            Some(img) => ui.cv.image_fast(img, d),
            None => ui.cv.fill(d, ui.t.bg.alpha(1.0)),
        });
    }
    let gesture = ed.gesture.as_ref();
    let target = ed.view.as_ref().and_then(|v| v.target);
    let held = gesture.filter(|g| !g.over).map(|g| Held {
        at: if g.motion == Motion::Move { R::new(g.from.x + g.dx, g.from.y + g.dy, g.from.w, g.from.h) } else { target.unwrap_or(g.from) },
        target,
    });
    if still {
        // сетка вокруг переносимого: проявляется, следует и гаснет на месте посадки
        let to = if held.is_some() { 1.0 } else { 0.0 };
        let g = sc.glow.get();
        let g = if !st.animations() || (g - to).abs() < 0.02 { to } else { g + (to - g) * (1.0 - (-dt / 0.07).exp()) };
        sc.glow.set(g);
        ui.anim |= g != to;
        if let Some(h) = held {
            *sc.last.borrow_mut() = Some(h);
        }
        if let (Some(h), Some(grid)) = (sc.last.borrow().as_ref(), st.widget_grids.get(out)) {
            if g > 0.0 {
                stage::near_grid(ui, &s, grid, h, g);
            }
        }
    }
    let mut tiles: Vec<(bool, u64, u32, R)> = st
        .widget_frames
        .iter()
        .filter(|(_, (o, _))| o == out)
        .filter_map(|(id, (_, r))| {
            let w = st.set.widgets.iter().find(|w| w.id == *id)?;
            let z = st.set.widget_grid.as_ref().and_then(|l| l.entries.get(id)).map_or(0, |e| e.z);
            Some((crate::widget_layout::floats(&w.kind), z, *id, *r))
        })
        .collect();
    tiles.sort_by_key(|t| (t.0, t.1, t.2));
    let mut at = sc.at.borrow_mut();
    at.retain(|id, _| tiles.iter().any(|t| t.2 == *id) || gesture.is_some_and(|g| g.id == *id));
    let moving = gesture.filter(|g| g.motion == Motion::Move);
    for (_, _, id, r) in &tiles {
        if moving.is_some_and(|g| g.id == *id) {
            continue;
        }
        let Some(img) = sc.pics.get(id) else { continue };
        let on = st.set.widgets.iter().any(|w| w.id == *id && w.on);
        let alpha = if on { 1.0 } else { 0.35 };
        let to = s.put(*r);
        if !still {
            // спрятанного на обычном столе нет: он проступает вместе с редактором
            let from = R::new(r.x, r.y, r.w, r.h);
            let c = lerp(from, to, e);
            let (iw, ih) = (img.w as f32 * c.w as f32 / to.w.max(1) as f32, img.h as f32 * c.h as f32 / to.h.max(1) as f32);
            ui.cv.image_smooth_at(img, c.x as f32, c.y as f32, iw, ih, if on { 1.0 } else { 0.35 * e });
            continue;
        }
        let was = at.get(id).copied().unwrap_or((to.x as f32, to.y as f32));
        let go = |a: f32, b: f32| if !st.animations() || (a - b).abs() < 0.6 { b } else { a + (b - a) * (1.0 - (-dt / 0.055).exp()) };
        let now = (go(was.0, to.x as f32), go(was.1, to.y as f32));
        ui.anim |= now != (to.x as f32, to.y as f32);
        at.insert(*id, now);
        let r = R::new(now.0.round() as i32, now.1.round() as i32, to.w, to.h);
        ui.cv.image(img, r.x, r.y, alpha);
        ui.zone(r, Act::WDrag(*id), Cur::Grab);
        if !on {
            let ink = ui.t.text_hi;
            crate::ctlpanel::icon_mid(ui, r, "eye_off", 24, ink);
        }
        // один размер — тянуть не за что
        let grows = st.set.widgets.iter().find(|w| w.id == *id).is_some_and(|w| crate::widget_runtime::span_spec(st, w).allowed.len() > 1);
        if grows && st.sel_widget == *id && gesture.is_none() && ui.ptr.is_some_and(|p| r.contains(p.0, p.1) || r.inset(-14).contains(p.0, p.1)) {
            stage::handles(ui, r, *id);
        }
        stage::gear(ui, r, Act::WMenu(*id));
    }
    // список
    let slide = ((1.0 - e) * -(s.side.right() + 8) as f32).round() as i32;
    let ox = ui.cv.ox;
    ui.cv.ox += slide;
    let zones = ui.zones.len();
    let (mut pos, seen) = sc.shown.get();
    pos = match seen {
        Some(t) if st.animations() => follow(pos, sc.scroll as f32, t, 0.06),
        _ => sc.scroll as f32,
    };
    if (pos - sc.scroll as f32).abs() < 0.6 {
        pos = sc.scroll as f32;
    }
    ui.anim |= pos != sc.scroll as f32;
    sc.shown.set((pos, Some(Instant::now())));
    let preset = st.set.widget_grid.as_ref().map(|l| l.preset).unwrap_or_default();
    let drop = moving.filter(|g| g.fresh.is_none()).map(|g| g.over);
    let full = side(ui, st, &s, pos.round() as i32, preset, drop);
    if drop.is_none() {
        sc.full.set(full);
    }
    if !still {
        ui.zones.truncate(zones);
    }
    ui.cv.ox = ox;
    // поднятый — поверх всего
    if let Some(g) = moving {
        let img = match &g.fresh {
            Some(_) => g.tile.as_ref(),
            None => sc.pics.get(&g.id),
        };
        if let Some(img) = img {
            let r = R::new(g.from.x + g.dx, g.from.y + g.dy, g.from.w, g.from.h);
            let c = s.put(r);
            at.insert(g.id, (c.x as f32, c.y as f32));
            stage::lifted(ui, c, img, g.over && g.fresh.is_none());
        }
    }
    if ed.notice && still {
        stage::notice(ui, &s, "нет места");
    }
}

fn side(ui: &mut Ui, st: &State, s: &Stage, scroll: i32, preset: crate::widget_layout::Preset, drop: Option<bool>) -> i32 {
    let sc = &st.scene;
    if let Some(over) = drop {
        return stage::side(ui, st, s, &Page::Drop(over), scroll, preset);
    }
    if sc.page() {
        let name = sc.group.and_then(|g| GROUPS.get(g)).map_or("не на столе", |g| g.0);
        let looks: Vec<Look> = sc
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| Look { name: &it.name, size: &it.size, img: &it.img, act: Act::EditNew(i) })
            .collect();
        return stage::side(ui, st, s, &Page::Looks { name, looks: &looks }, scroll, preset);
    }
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
    let page = Page::Kinds { cards: &cards, find: &sc.find, plugins: tabs.then_some(sc.plugins) };
    stage::side(ui, st, s, &page, scroll, preset)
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
            ("media", "bars", 7, 0, 3, 1, None),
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
        let mut pics = HashMap::new();
        for w in &st.set.widgets {
            let r = st.widget_frames[&w.id].1;
            let mut img = None;
            blank(st, 1, 1, f, ic, |ui| img = Some(stage::picture(ui, st, w, (r.w, r.h))));
            pics.insert(w.id, Rc::new(shrink(&img.unwrap(), s.k)));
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
        (sc.back, sc.base, sc.pics, sc.thumbs, sc.items) = (Some(Rc::new(back)), Some(Rc::new(base)), pics, thumbs, items);
    }

    /// живой экран: вход, покой, перенос, новый из списка, удаление, стили; действия на своих местах
    #[test]
    fn scene_looks() {
        let size = (1920, 1080);
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        for light in [false, true] {
            for shot in ["enter", "still", "drag", "new", "drop", "looks", "folders", "graphs"] {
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
                if shot == "new" {
                    let it = &st.scene.items[3];
                    let (sw, sh) = grid.size(it.span).unwrap();
                    let mut g = super::super::Gesture::new(99, "A".into(), R::new(700, 690, sw, sh), Motion::Move);
                    (g.fresh, g.span, g.tile) = (Some(it.widget.clone()), Some(it.span), Some(it.tile.clone()));
                    st.widget_editor.view = super::super::calculate(&st, &g, false).map(|(_, p)| super::super::View { target: p.target.map(|t| t.1) });
                    st.widget_editor.gesture = Some(g);
                }
                st.scene.glow.set(1.0);
                st.sel_widget = 2;
                let mut buf = vec![0u32; (size.0 * size.1) as usize];
                let at = s.put(from);
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, size.0, size.1), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: Some(((at.x + 40) as f64, (at.y + 80) as f64)), down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                draw(&mut ui, &st, "A", size.0, size.1, if shot == "enter" { 0.25 } else { 1.0 });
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
                save(&buf, size, &format!("editor-{shot}-{}", if light { "light" } else { "dark" }));
            }
        }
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
            let f = Folder { name: "Папка", style: "", cover: "", apps: &apps };
            for (col, row, k) in [(1, 1, 0.0), (3, 1, 0.4), (6, 1, 1.0), (9, 4, 1.0)] {
                draw_open(ui, &f, grid.rect(col, row, Span::new(1, 1)).unwrap(), (w, h), k, None);
            }
        });
        save(&img.px, (w, h), "folder");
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
