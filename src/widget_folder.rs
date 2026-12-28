//! Папка приложений на рабочем столе: закрытая (клетка или мини) и раскрытая из своего места.
use crate::app::{App, SKind, State};
use crate::config::Widget;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::px;
use crate::gfx::{Canvas, Img, R};
use crate::motion::{self, key, Feel, Motion, CALM, LIVELY, QUICK};
use crate::ui::{Act, Cur, Field, Ui};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const KIND: &str = "folder";
pub const STYLES: &[(&str, &str)] = &[("", "по умолчанию"), ("grid", "макет"), ("ring", "круг"), ("cover", "обложка")];
/// значки обложки
pub const COVERS: &[(&str, &str)] = &[
    ("dev_pad", "игры"), ("music", "музыка"), ("image", "фото"), ("text", "работа"), ("net", "сеть"), ("leaf", "разное"),
];

/// приложение в папке. Ярлыка нет среди установленных — помнит о себе всё само
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub exec: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Set {
    pub apps: Vec<Entry>,
    /// четверть клетки
    pub mini: bool,
    pub cover: String,
}

/// раскрытая папка
pub struct Open {
    pub id: u32,
    pub from: R,
    /// приложение, которое ведут мышью: номер и где указатель
    drag: Option<(usize, (f64, f64))>,
    pub name: Field,
    /// запущенное приложение, пока папка закрывается
    ran: Option<usize>,
    motion: Motion,
}

#[cfg(test)]
pub fn opened(id: u32, from: R) -> Open {
    Open { id, from, drag: None, name: Field::default(), ran: None, motion: Motion::default() }
}

pub struct Folder<'a> {
    pub name: &'a str,
    /// пусто | grid | ring | cover
    pub style: &'a str,
    /// значок обложки
    pub cover: &'a str,
    /// имена значков приложений
    pub apps: &'a [String],
}

/// меньше этого папка — мини: только четыре значка или обложка
const MINI: i32 = 110;

/// Значок всегда берётся в одном размере и сжимается на месте: иначе на каждом кадре раскрытия он
/// готовился бы заново
const SOURCE: i32 = 128;

pub fn icon(ui: &mut Ui, name: &str, x: f32, y: f32, side: f32, k: f32) {
    if let Some(img) = ui.ic.app_color(name, SOURCE) {
        ui.cv.image_smooth_at(&img, x, y, side, side, k);
    }
}

/// значок в рамке, увеличенный от своей середины
fn icon_at(ui: &mut Ui, name: &str, [x, y, w, _]: [f32; 4], grow: f32, k: f32) {
    let side = w * grow;
    icon(ui, name, x + (w - side) / 2.0, y + (w - side) / 2.0, side, k);
}

/// постоянный номер приложения: при перестановке пружина остаётся за ним
fn mark(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

type Slot = (f32, f32, f32);

/// ячейки n×n в квадрате; лишние значки собираются в последней мелкой сеткой 2×2
fn cells(count: usize, (x, y, side): Slot, n: usize, gap: f32) -> Vec<Slot> {
    let one = (side - gap * (n - 1) as f32) / n as f32;
    let full = n * n;
    let at = |i: usize| (x + (i % n) as f32 * (one + gap), y + (i / n) as f32 * (one + gap), one);
    if count <= full {
        return (0..count).map(at).collect();
    }
    let mut all: Vec<Slot> = (0..full - 1).map(at).collect();
    let (x, y, _) = at(full - 1);
    let inner = one * 0.08;
    let small = (one - inner) / 2.0;
    let rest = (count - (full - 1)).min(4);
    all.extend((0..rest).map(|i| (x + (i % 2) as f32 * (small + inner), y + (i / 2) as f32 * (small + inner), small)));
    all
}

fn square(r: R) -> R {
    let side = r.w.min(r.h);
    R::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side)
}

fn radius(f: &Folder, r: R) -> i32 {
    if f.style == "grid" && r.w >= MINI { 26 } else { r.w / 2 }
}

/// где лежат значки закрытой папки; видны первые, остальным места нет
fn slots(f: &Folder, r: R) -> Vec<Slot> {
    let mini = r.w < MINI;
    let s = r.w as f32;
    let (x, y) = (r.x as f32, r.y as f32);
    match f.style {
        "cover" => vec![],
        "grid" if !mini => cells(f.apps.len(), (x + s * 0.11, y + s * 0.11, s * 0.78), 3, s * 0.05),
        "ring" if !mini => {
            let n = f.apps.len().min(8);
            let one = if n > 6 { s * 0.21 } else { s * 0.25 };
            let rad = s * 0.31;
            (0..n)
                .map(|i| {
                    let turn = std::f32::consts::TAU * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
                    (x + s / 2.0 + rad * turn.cos() - one / 2.0, y + s / 2.0 + rad * turn.sin() - one / 2.0, one)
                })
                .collect()
        }
        // четыре значка помещаются в круг квадратом
        _ => cells(f.apps.len(), (x + s * 0.20, y + s * 0.20, s * 0.60), 2, s * 0.06),
    }
}

pub fn draw(ui: &mut Ui, f: &Folder, r: R) {
    let t = ui.t;
    let r = square(r);
    blob(ui, r, radius(f, r), t.surface.alpha(1.0));
    if f.style == "cover" {
        icon_mid(ui, r, f.cover, r.w * 9 / 20, t.text_hi);
    }
    for (a, (x, y, side)) in f.apps.iter().zip(slots(f, r)) {
        icon(ui, a, x, y, side, 1.0);
    }
}

/// ячейка раскрытой папки, поля и строка названия
const CELL: i32 = 96;
const PAD: i32 = 16;
const HEAD: i32 = 44;
const ICON: i32 = 56;

fn cols(count: usize) -> i32 {
    (count as i32).clamp(2, 4)
}

/// раскрытая папка растёт из середины закрытой, но не выходит за край экрана
pub fn open_rect(count: usize, from: R, (w, h): (i32, i32)) -> R {
    let n = count.max(1) as i32;
    let cols = cols(count);
    let rows = (n + cols - 1) / cols;
    let (cw, ch) = (cols * CELL + 2 * PAD, rows * CELL + HEAD + 2 * PAD);
    let fit = |mid: i32, len: i32, room: i32| (mid - len / 2).min(room - len - PAD).max(PAD);
    R::new(fit(from.x + from.w / 2, cw, w), fit(from.cy(), ch, h), cw, ch)
}

/// ячейка приложения в раскрытой папке
fn cell(to: R, count: usize, i: usize) -> R {
    let (n, cols) = (i as i32, cols(count));
    R::new(to.x + PAD + n % cols * CELL, to.y + PAD + HEAD + n / cols * CELL, CELL, CELL)
}

/// Раскрытие из своего места: k — 0 закрыта, 1 раскрыта, линейно по времени. Стол вокруг не меняется,
/// значки отправляются по очереди. ran — запущенное приложение: оно вспыхивает и гаснет
pub fn draw_open(ui: &mut Ui, f: &Folder, from: R, screen: (i32, i32), k: f32, closing: bool, ran: Option<usize>) {
    let t = ui.t;
    let from = square(from);
    let to = open_rect(f.apps.len(), from, screen);
    let e = if closing { k.powi(3) } else { motion::out(k) };
    let l = |a: i32, b: i32| (a as f32 + (b - a) as f32 * e).round() as i32;
    let r = R::new(l(from.x, to.x), l(from.y, to.y), l(from.w, to.w), l(from.h, to.h));
    blob(ui, r, l(radius(f, from), 32), t.surface.alpha(1.0));
    let late = ((e - 0.55) / 0.45).clamp(0.0, 1.0);
    if f.style == "cover" && e < 0.5 {
        icon_mid(ui, r, f.cover, from.w * 9 / 20, t.text_hi.fade(1.0 - e * 2.0));
    }
    head(ui, f, r, late);
    let slots = slots(f, from);
    for (i, a) in f.apps.iter().enumerate() {
        let own = if closing { e } else { motion::out((k - i.min(8) as f32 * 0.035) / 0.72) };
        let c = place(to, f.apps.len(), i);
        let mix = |a: f32, b: f32| a + (b - a) * own;
        let (grow, dim) = if ran == Some(i) { (1.0 + 0.5 * (1.0 - k), k) } else { (1.0, 1.0) };
        match slots.get(i) {
            Some(s) => icon_at(ui, a, [mix(s.0, c[0]), mix(s.1, c[1]), mix(s.2, c[2]), 0.0], grow, dim),
            None => icon_at(ui, a, c, grow * (0.6 + 0.4 * own), dim * if closing { late } else { own }),
        }
    }
}

/// название и подсказка пустой папки
fn head(ui: &mut Ui, f: &Folder, r: R, a: f32) {
    let t = ui.t;
    let title = R::new(r.x + PAD, r.y + PAD, r.w - 2 * PAD, HEAD - 8);
    ui.cv.push_clip(title);
    ui.cv.text_center(ui.f, px(19), title, f.name, t.text_hi.fade(a));
    ui.cv.pop_clip();
    if f.apps.is_empty() {
        let c = R::new(r.x + PAD, title.bottom(), r.w - 2 * PAD, CELL);
        ui.text_center(px(14), c, "перетащи приложения сюда", t.text_dim.fade(a));
    }
}

/// значок в своей ячейке
fn place(to: R, count: usize, i: usize) -> [f32; 4] {
    let c = cell(to, count, i);
    [(c.x + (CELL - ICON) / 2) as f32, (c.y + (CELL - ICON) / 2) as f32, ICON as f32, ICON as f32]
}

/// Куда встанет приложение, которое ведут: ближайшая ячейка; за карточкой — никуда, его уберут
fn landing(to: R, count: usize, (x, y): (f64, f64)) -> Option<usize> {
    if !to.contains(x, y) {
        return None;
    }
    let far = |i: &usize| {
        let c = cell(to, count, *i);
        (f64::from(c.x + CELL / 2) - x).hypot(f64::from(c.cy()) - y)
    };
    (0..count).min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// части раскрытой папки
const APP: u32 = 1;
const GROW: u32 = 2;
const FADE: u32 = 3;
const CARD: u64 = key(4, 0);
const PLATE: u64 = key(5, 0);
const LIT: u64 = key(6, 0);

/// раскрытая и стоящая: значки расступаются перед тем, который ведут
fn draw_still(ui: &mut Ui, st: &State, o: &Open, f: &Folder, ids: &[String], to: R) {
    let t = ui.t;
    let m = &o.motion;
    let known = m.has(CARD);
    let goal = [to.x, to.y, to.w, to.h].map(|v| v as f32);
    let at = m.rect(ui, st, CARD, goal, goal, CALM).map(|v| v.round() as i32);
    let card = R::new(at[0], at[1], at[2], at[3]);
    blob(ui, card, 32, t.surface.alpha(1.0));
    let n = f.apps.len();
    let hover = (0..n).find(|i| o.drag.is_none() && ui.hover(cell(to, n, *i)));
    // подсветка перетекает к приложению под мышью
    if let Some(i) = hover {
        let c = cell(to, n, i);
        let c = [c.x, c.y, c.w, c.h].map(|v| v as f32);
        if m.get(LIT).is_none_or(|a| a[0] < 0.05) {
            m.put(PLATE, c);
        }
        m.rect(ui, st, PLATE, c, c, Feel(32.0, 1.0));
    }
    let lit = m.one(ui, st, LIT, 0.0, if hover.is_some() { 1.0 } else { 0.0 }, QUICK);
    if let Some(p) = m.get(PLATE).filter(|_| lit > 0.01) {
        let p = p.map(|v| v.round() as i32);
        blob(ui, R::new(p[0], p[1], p[2], p[3]), 22, t.surface_hi.alpha(lit));
    }
    head(ui, f, card, 1.0);
    let held = o.drag.map(|d| (d.0, landing(to, n, d.1), d.1));
    let mut order: Vec<usize> = (0..n).filter(|i| held.is_none_or(|h| h.0 != *i)).collect();
    if let Some((i, Some(at), _)) = held {
        order.insert(at.min(order.len()), i);
    }
    for (spot, &i) in order.iter().enumerate() {
        if held.is_some_and(|h| h.0 == i) {
            continue;
        }
        let id = mark(&ids[i]);
        let c = place(to, n, spot);
        let new = known && !m.has(key(APP, id));
        let at = m.rect(ui, st, key(APP, id), c, c, Feel(22.0, 0.85));
        let size = match hover {
            Some(h) if h == i => if ui.down { 0.88 } else { 1.07 },
            _ => 1.0,
        };
        let grow = m.one(ui, st, key(GROW, id), if new { 0.2 } else { 1.0 }, size, LIVELY);
        let a = m.one(ui, st, key(FADE, id), if new { 0.0 } else { 1.0 }, 1.0, QUICK);
        icon_at(ui, &f.apps[i], at, grow, a);
    }
    // тот, что в руке, — поверх
    if let Some((i, spot, (px, py))) = held.filter(|h| h.0 < n) {
        let id = mark(&ids[i]);
        let c = [px as f32 - ICON as f32 / 2.0, py as f32 - ICON as f32 / 2.0, ICON as f32, ICON as f32];
        let at = m.rect(ui, st, key(APP, id), c, c, Feel(75.0, 1.0));
        let grow = m.one(ui, st, key(GROW, id), 1.0, if spot.is_some() { 1.18 } else { 0.9 }, LIVELY);
        let a = m.one(ui, st, key(FADE, id), 1.0, if spot.is_some() { 1.0 } else { 0.45 }, QUICK);
        icon_at(ui, &f.apps[i], at, grow, a);
    }
}

fn app<'a>(st: &'a State, e: &Entry) -> Option<&'a crate::icons::App> {
    st.apps.iter().find(|a| a.id == e.id)
}

fn icons(st: &State, set: &Set) -> Vec<String> {
    set.apps.iter().map(|e| if e.icon.is_empty() { app(st, e).map_or(e.id.clone(), |a| a.icon.clone()) } else { e.icon.clone() }).collect()
}

fn title(w: &Widget) -> String {
    if w.text.is_empty() { crate::i18n::tr("папка").to_string() } else { w.text.clone() }
}

/// для карточки в редакторе: программы из дока, их там точно узнают
fn sample(st: &State) -> Vec<String> {
    let mut all: Vec<String> = st.dock_items.iter().filter(|i| i.pinned && !i.icon.is_empty()).map(|i| i.icon.clone()).collect();
    all.extend(st.apps.iter().filter(|a| !a.icon.is_empty()).map(|a| a.icon.clone()));
    let mut seen = std::collections::BTreeSet::new();
    all.retain(|i| seen.insert(i.clone()));
    all.truncate(7);
    all
}

/// четыре значка квадратом для списка виджетов
pub fn thumb(ui: &mut Ui, st: &State) -> Img {
    let mut px = vec![0u32; 224 * 224];
    let mut own = Ui {
        cv: Canvas::new(&mut px, 224, 224), f: ui.f, ic: ui.ic, t: ui.t, zones: vec![],
        ptr: None, down: false, anim: false, blink: false, tr: ui.tr,
    };
    let apps = sample(st);
    for (a, (x, y, side)) in apps.iter().zip(cells(apps.len().min(4), (0.0, 0.0, 224.0), 2, 24.0)) {
        icon(&mut own, a, x, y, side, 1.0);
    }
    drop(own);
    Img { w: 224, h: 224, px }
}

/// закрытая папка на столе
pub fn widget(ui: &mut Ui, st: &State, w: &Widget, r: R) {
    // образец в списке редактора пустым не показываем
    let apps = if w.id == 0 && w.folder.apps.is_empty() { sample(st) } else { icons(st, &w.folder) };
    let cover = if w.folder.cover.is_empty() { "leaf" } else { &w.folder.cover };
    let f = Folder { name: "", style: &w.style, cover, apps: &apps };
    let q = square(r);
    let t = ui.t;
    // в редакторе и в списке это просто картинка
    if st.editing || w.id == 0 {
        draw(ui, &f, r);
        if apps.is_empty() && w.style != "cover" {
            icon_mid(ui, q, "plus", q.w * 2 / 5, t.text_faint);
        }
        return;
    }
    let m = &st.folder_motion;
    let part = |p: u32| w.id.wrapping_mul(8).wrapping_add(p);
    let over = m.one(ui, st, key(part(0), 0), 0.0, if st.folder_over == Some(w.id) { 1.0 } else { 0.0 }, QUICK);
    let push = if ui.down && ui.hover(q) { 0.95 } else { 1.0 };
    let size = m.one(ui, st, key(part(0), 1), 1.0, push - 0.06 * over, LIVELY);
    // всё содержимое сжимается от середины вместе с подложкой
    let (cx, cy) = (q.x as f32 + q.w as f32 / 2.0, q.y as f32 + q.h as f32 / 2.0);
    let side = (q.w as f32 * size).round() as i32;
    let p = R::new((cx - side as f32 / 2.0).round() as i32, (cy - side as f32 / 2.0).round() as i32, side, side);
    let rad = (radius(&f, q) as f32 * size).round() as i32;
    blob(ui, p, rad, t.surface.alpha(1.0).lerp(t.surface_hi.alpha(1.0), over));
    if f.style == "cover" {
        icon_mid(ui, p, f.cover, side * 9 / 20, t.text_hi);
    } else if apps.is_empty() {
        icon_mid(ui, p, "plus", side * 2 / 5, t.text_faint);
    }
    let known = m.has(key(part(0), 2));
    for ((a, e), (x, y, s)) in apps.iter().zip(&w.folder.apps).zip(slots(&f, q)) {
        let id = mark(&e.id);
        // новое приложение вырастает на своём месте, остальные сдвигаются
        let new = known && !m.has(key(part(1), id));
        let at = m.rect(ui, st, key(part(1), id), [x, y, s, s], [x, y, s, s], CALM);
        let grow = m.one(ui, st, key(part(2), id), if new { 0.0 } else { 1.0 }, 1.0, LIVELY);
        let at = [cx + (at[0] - cx) * size, cy + (at[1] - cy) * size, at[2] * size, at[3] * size];
        icon_at(ui, a, at, grow, 1.0);
    }
    m.one(ui, st, key(part(0), 2), 1.0, 1.0, QUICK);
    if over > 0.01 {
        ui.cv.smooth_rect(p, rad as f32, crate::theme::CLEAR, t.red.alpha(over), 3.0);
    }
    ui.zone(q, Act::FolderOpen(w.id), Cur::Pointer);
    if q.w < MINI {
        return;
    }
    // крупный значок запускает сразу, мелкие только раскрывают
    let slots = slots(&f, q);
    let big = slots.iter().map(|s| s.2).fold(0.0, f32::max);
    for (i, s) in slots.iter().enumerate().filter(|(_, s)| s.2 > big * 0.9) {
        ui.zone(R::new(s.0 as i32, s.1 as i32, s.2 as i32, s.2 as i32), Act::FolderRun(w.id, i), Cur::Pointer);
    }
}

/// поверхность раскрытой папки: во весь экран, видна только карточка
pub fn draw_screen(ui: &mut Ui, st: &State, w: i32, h: i32, k: f32, closing: bool) {
    let Some(o) = &st.folder else { return };
    let Some(x) = st.set.widgets.iter().find(|x| x.id == o.id) else { return };
    let apps = icons(st, &x.folder);
    let cover = if x.folder.cover.is_empty() { "leaf" } else { &x.folder.cover };
    let to = open_rect(apps.len(), square(o.from), (w, h));
    let typing = st.field_focus == Some("folder_name");
    // под мышью приложение — в заголовке его имя
    let near = (k >= 1.0 && !typing && o.drag.is_none())
        .then(|| (0..apps.len()).find(|i| ui.hover(cell(to, apps.len(), *i))))
        .flatten()
        .map(|i| {
            let e = &x.folder.apps[i];
            if e.name.is_empty() { app(st, e).map_or(e.id.clone(), |a| a.name.clone()) } else { e.name.clone() }
        });
    let name = if typing { String::new() } else { near.unwrap_or_else(|| title(x)) };
    if k >= 1.0 {
        ui.zone(R::new(0, 0, w, h), Act::FolderClose, Cur::Default);
        ui.zone(to, Act::Block, Cur::Default);
    }
    let f = Folder { name: &name, style: &x.style, cover, apps: &apps };
    if k < 1.0 || closing {
        return draw_open(ui, &f, o.from, (w, h), k, closing, o.ran);
    }
    let ids: Vec<String> = x.folder.apps.iter().map(|e| e.id.clone()).collect();
    draw_still(ui, st, o, &f, &ids, to);
    let head = R::new(to.x + PAD, to.y + PAD, to.w - 2 * PAD, HEAD - 8);
    if typing {
        ui.field(head, &o.name, "папка", true, false, Act::SField("folder_name"));
    } else {
        ui.zone(head, Act::FolderName, Cur::Text);
    }
    for i in 0..apps.len() {
        ui.zone(cell(to, apps.len(), i), Act::FolderApp(i), Cur::Pointer);
    }
}

/// ярлык из файла: установленная программа — по имени, прочие запоминаются целиком
fn entry_of(st: &State, p: &Path) -> Option<Entry> {
    if p.extension().is_none_or(|e| e != "desktop") {
        return None;
    }
    let id = p.file_stem()?.to_string_lossy().to_string();
    if st.apps.iter().any(|a| a.id == id) {
        return Some(Entry { id, ..Default::default() });
    }
    let it = crate::desk::launcher_file(p)?;
    Some(Entry { id: p.display().to_string(), name: it.label.clone(), icon: it.icons.first().cloned().unwrap_or_default(), exec: it.exec? })
}

impl App {
    /// папка под указателем перетаскивания
    pub(crate) fn folder_surface(&self, s: &wayland_client::protocol::wl_surface::WlSurface) -> Option<u32> {
        let x = self.surfs.values().find(|x| !x.closing && x.layer.wl_surface() == s)?;
        let id = match x.kind {
            SKind::Widget(id) => id,
            SKind::Folder => self.st.folder.as_ref()?.id,
            _ => return None,
        };
        (!self.st.editing && self.st.set.widgets.iter().any(|w| w.id == id && w.kind == KIND)).then_some(id)
    }

    pub(crate) fn folder_hover(&mut self, id: Option<u32>) {
        if self.st.folder_over != id {
            self.st.folder_over = id;
            self.dirty_where(|k| matches!(k, SKind::Widget(_)));
        }
    }

    pub fn folder_add(&mut self, id: u32, paths: &[PathBuf]) {
        let new: Vec<Entry> = paths.iter().filter_map(|p| entry_of(&self.st, p)).collect();
        self.folder_put(id, new);
    }

    pub(crate) fn folder_put(&mut self, id: u32, new: Vec<Entry>) {
        let Some(w) = self.st.set.widget_mut(id) else { return };
        for e in new {
            if !w.folder.apps.iter().any(|x| x.id == e.id) {
                w.folder.apps.push(e);
            }
        }
        self.dirty(&SKind::Widget(id));
        self.dirty(&SKind::Folder);
    }

    /// папка на столе под точкой экрана, если стол там не закрыт окнами
    pub(crate) fn folder_at(&self, out: &str, x: f64, y: f64) -> Option<u32> {
        if self.st.editing || !crate::ovmedia::desk_empty(&self.st, out) {
            return None;
        }
        self.st
            .widget_frames
            .iter()
            .find(|(id, (o, r))| {
                o == out && r.contains(x, y) && self.st.set.widgets.iter().any(|w| w.id == **id && w.kind == KIND)
            })
            .map(|(id, _)| *id)
    }

    fn folder_run(&mut self, id: u32, i: usize) {
        let Some(e) = self.st.set.widgets.iter().find(|w| w.id == id).and_then(|w| w.folder.apps.get(i)).cloned() else {
            return;
        };
        let (exec, term) = match app(&self.st, &e) {
            Some(a) => (a.exec.clone(), a.terminal),
            None => (e.exec, false),
        };
        let mut argv = crate::icons::exec_argv(&exec);
        if argv.is_empty() {
            return;
        }
        if term {
            argv.insert(0, "kitty".into());
        }
        App::spawn(&argv);
    }

    pub(crate) fn folder_open(&mut self, id: u32) {
        use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
        let Some((out, from)) = self.st.widget_frames.get(&id).cloned() else { return };
        for old in self.find(&SKind::Folder) {
            self.destroy(old);
        }
        self.st.folder = Some(Open { id, from, drag: None, name: Field::default(), ran: None, motion: Motion::default() });
        // часть стола: на слое виджетов, под окнами; клавиатуру не берёт
        self.mk(SKind::Folder, &out, Layer::Bottom, "hikari-folder", Anchor::all(), (0, 0), (0, 0, 0, 0), -1, KeyboardInteractivity::None);
    }

    pub(crate) fn folder_close(&mut self) {
        self.folder_rename();
        if let Some(o) = self.st.folder.as_mut() {
            o.drag = None;
        }
        self.close_kind(&SKind::Folder);
        if !self.surfs.values().any(|s| s.kind == SKind::Folder) {
            self.st.folder = None;
        }
    }

    /// записать набранное название
    fn folder_rename(&mut self) {
        if self.st.field_focus != Some("folder_name") {
            return;
        }
        self.st.field_focus = None;
        let Some((id, name)) = self.st.folder.as_ref().map(|o| (o.id, o.name.text.trim().to_string())) else { return };
        if let Some(w) = self.st.set.widget_mut(id) {
            w.text = name;
        }
        self.folder_keys(false);
        self.dirty(&SKind::Folder);
    }

    /// Клавиатура нужна, только пока печатают название. Слою под окнами niri её не даёт, поэтому берёт
    /// невидимая точка сверху; щёлкнули в другое окно — она её теряет, и название записано
    fn folder_keys(&mut self, on: bool) {
        use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
        for id in self.find(&SKind::FolderKeys) {
            self.destroy(id);
        }
        let out = self.st.folder.as_ref().and_then(|o| self.st.widget_frames.get(&o.id)).map(|f| f.0.clone());
        if let (true, Some(out)) = (on, out) {
            let id = self.mk(
                SKind::FolderKeys, &out, Layer::Top, "hikari-folder", Anchor::TOP | Anchor::LEFT,
                (1, 1), (0, 0, 0, 0), -1, KeyboardInteractivity::OnDemand,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.pass_through(&self.compositor);
                s.layer.commit();
            }
        }
    }

    /// клавиатура ушла от папки
    pub(crate) fn folder_blur(&mut self, sid: u32) {
        if self.surf_kind(sid) == Some(SKind::FolderKeys) {
            self.folder_rename();
        }
    }

    pub(crate) fn folder_key(&mut self, e: &smithay_client_toolkit::seat::keyboard::KeyEvent) {
        use smithay_client_toolkit::seat::keyboard::Keysym;
        if self.st.field_focus != Some("folder_name") {
            return;
        }
        match e.keysym {
            Keysym::Return | Keysym::KP_Enter | Keysym::Escape => self.folder_rename(),
            _ => {
                if let Some(o) = self.st.folder.as_mut() {
                    App::edit_field(&mut o.name, e, &self.mods);
                }
            }
        }
        self.dirty(&SKind::Folder);
    }

    /// true — щелчок по папке
    pub(crate) fn folder_click(&mut self, a: &Act, button: u32) -> bool {
        match a {
            Act::FolderOpen(id) | Act::FolderRun(id, _) if button == crate::click::RMB => self.open_widget_menu(*id),
            Act::FolderOpen(id) => self.folder_open(*id),
            Act::FolderRun(id, i) => {
                self.folder_run(*id, *i);
                // значок поджимается и отскакивает: нажатие принято
                if let Some(e) = self.st.set.widgets.iter().find(|w| w.id == *id).and_then(|w| w.folder.apps.get(*i)) {
                    self.st.folder_motion.put(key(id.wrapping_mul(8).wrapping_add(2), mark(&e.id)), [0.7; 4]);
                }
                self.dirty(&SKind::Widget(*id));
            }
            Act::FolderClose => self.folder_close(),
            Act::FolderApp(i) => {
                if let Some(id) = self.st.folder.as_ref().map(|o| o.id) {
                    self.folder_run(id, *i);
                    self.folder_close();
                    if let Some(o) = self.st.folder.as_mut() {
                        o.ran = Some(*i);
                    }
                }
            }
            Act::FolderName => {
                let now = self.st.folder.as_ref().and_then(|o| self.st.set.widgets.iter().find(|w| w.id == o.id)).map(|w| w.text.clone());
                if let (Some(o), Some(now)) = (self.st.folder.as_mut(), now) {
                    o.name.set(&now);
                    self.st.field_focus = Some("folder_name");
                    self.folder_keys(true);
                }
                self.dirty(&SKind::Folder);
            }
            _ => return false,
        }
        true
    }

    /// приложение ведут внутри раскрытой папки: на другое место или наружу
    pub(crate) fn folder_drag(&mut self, i: usize, x: f64, y: f64) {
        if let Some(o) = self.st.folder.as_mut() {
            o.drag = Some((i, (x, y)));
        }
        self.dirty(&SKind::Folder);
    }

    pub(crate) fn folder_drop(&mut self) {
        let Some((id, from, i, (x, y))) = self.st.folder.as_mut().and_then(|o| o.drag.take().map(|d| (o.id, o.from, d.0, d.1))) else {
            return;
        };
        let out = self.st.widget_frames.get(&id).map(|f| f.0.clone()).unwrap_or_default();
        let screen = self.output_size(&out);
        if let Some(w) = self.st.set.widget_mut(id).filter(|w| i < w.folder.apps.len()) {
            let n = w.folder.apps.len();
            let to = open_rect(n, square(from), screen);
            let e = w.folder.apps.remove(i);
            // вынесли за карточку — убрать из папки
            if let Some(at) = landing(to, n, (x, y)) {
                w.folder.apps.insert(at.min(n - 1), e);
            }
        }
        self.dirty(&SKind::Folder);
        self.dirty(&SKind::Widget(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_folder_grows_around_itself_and_stays_on_screen() {
        let screen = (1280, 720);
        let mid = R::new(600, 300, 100, 100);
        let r = open_rect(6, mid, screen);
        assert_eq!((r.x + r.w / 2, r.cy()), (650, 350));
        for from in [R::new(0, 0, 60, 60), R::new(1220, 660, 60, 60)] {
            let r = open_rect(12, from, screen);
            assert!(r.x >= PAD && r.y >= PAD && r.right() <= screen.0 - PAD && r.bottom() <= screen.1 - PAD);
        }
    }

    #[test]
    fn old_widgets_do_not_mention_folders_and_apps_survive_saving() {
        assert!(serde_json::to_value(Widget::new(1, "clock")).unwrap().get("folder").is_none());
        let mut w = Widget::new(1, KIND);
        w.folder.mini = true;
        w.folder.apps = vec![Entry { id: "firefox".into(), ..Default::default() }];
        let back: Widget = serde_json::from_value(serde_json::to_value(&w).unwrap()).unwrap();
        assert_eq!(back, w);
        assert!(crate::widget_layout::mini(&back));
    }

    #[test]
    fn four_minis_share_a_cell_and_keep_their_quarters() {
        use crate::widget_layout::{resolve_widgets, Grid, Layout, Position, Preset, Span};
        let grid = Grid::new(Preset::Medium, (1920, 1080), R::new(0, 0, 1920, 1080)).unwrap();
        let cell = grid.rect(2, 1, Span::new(1, 1)).unwrap();
        let mut taken = vec![];
        let mut s = crate::config::Settings::default();
        s.widgets = vec![];
        let mut l = Layout::default();
        for id in 1..=4 {
            let (pos, r) = grid.propose_mini(cell.x + 45, cell.y + 45, &taken).target.unwrap();
            assert_eq!(r.inter(&cell), r, "четвёртый ещё в той же клетке");
            taken.push(r);
            let Position::Grid { col, row, .. } = pos else { panic!() };
            let mut w = Widget::new(id, KIND);
            w.folder.mini = true;
            s.widgets.push(w);
            l.apply(id, "A", Span::new(1, 1), pos);
            l.set_quarter(id, grid.quarter_of(col, row, r));
        }
        s.widget_grid = Some(l);
        let got = resolve_widgets(&s, "A", &grid, &[], false);
        assert_eq!((1..=4).map(|i| got[&i]).collect::<Vec<_>>(), taken);
        // пятый уходит в соседнюю клетку
        let (_, r) = grid.propose_mini(cell.x, cell.y, &taken).target.unwrap();
        assert!(r.inter(&cell).empty());
    }

    #[test]
    fn extra_apps_share_the_last_cell() {
        assert_eq!(cells(4, (0.0, 0.0, 100.0), 2, 4.0).len(), 4);
        assert_eq!(cells(5, (0.0, 0.0, 100.0), 2, 4.0).len(), 5);
        assert_eq!(cells(20, (0.0, 0.0, 100.0), 2, 4.0).len(), 7);
    }
}
