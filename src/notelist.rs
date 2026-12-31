// Список уведомлений справа от календаря (окошко часов, barpop.rs), вид — как в шторке Nothing OS. Склеены разделы:
// разговоры сверху, под ними всё прочее, хоть от разных программ. У каждого чата своя строка; несколько сообщений чата — одна
// строка со счётчиком, стрелка раскрывает её на месте. Строку смахивают вбок: пока она «примагничена»,
// соседи тянутся следом, дальше порога — отрывается, и они мягко отпускают (Pull, общий с карточками
// на экране, notif.rs).

use crate::app::{App, SKind, State};
use crate::btsheet::ease;
use crate::ctlpanel::{blob, follow, pal};
use crate::font::{self, px, PX};
use crate::gfx::R;
use crate::notif::{self, Mode, Note};
use crate::ui::{Act, Cur, Ui};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;

/// свёрнутая строка
pub const ROW: i32 = 68;
/// между строками раздела и между разделами
const SEAM: i32 = 2;
const GAP: i32 = 16;
/// скругление снаружи раздела и на стыке строк
pub const OUTER: i32 = 24;
pub const INNER: i32 = 4;
/// место под «Очистить все»
const FOOT: i32 = 50;
const FOLD: f32 = 0.28;
const FLY: f32 = 0.3;

/// пружина: место и скорость
#[derive(Clone, Copy, Default, Debug)]
struct Spring {
    p: f32,
    v: f32,
}

impl Spring {
    fn step(mut self, to: f32, stiff: f32, damp: f32, dt: f32) -> Spring {
        // мелкими шагами: на редком кадре жёсткая пружина иначе разлетится
        let n = (dt / 0.004).ceil().max(1.0);
        for _ in 0..n as i32 {
            self.v += ((to - self.p) * stiff - self.v * damp) * dt / n;
            self.p += self.v * dt / n;
        }
        self
    }

    fn rest(&self, to: f32) -> bool {
        (self.p - to).abs() < 0.4 && self.v.abs() < 8.0
    }
}

/// отрывается дальше этого, примагничивается обратно ближе того
const TEAR: f32 = 56.0;
const CATCH: f32 = 34.0;
/// дальше этого — смахнули
const THROW: f32 = 110.0;

/// уведомление тянут вбок (или его только что отпустили)
pub struct Pull {
    pub id: u32,
    /// карточка на экране, а не строка списка
    pub toast: bool,
    raw: f32,
    held: bool,
    loose: bool,
    x: Cell<Spring>,
    tug: Cell<Spring>,
    free: Cell<f32>,
    at: Cell<Instant>,
}

/// куда всё сдвинуто в этом кадре
#[derive(Clone, Copy)]
pub struct Shift {
    pub id: u32,
    /// сама строка, соседи; free — насколько она оторвалась (углы у стыка скругляются)
    pub x: f32,
    pub tug: f32,
    pub free: f32,
}

impl Pull {
    fn new(id: u32, toast: bool) -> Pull {
        Pull {
            id,
            toast,
            raw: 0.0,
            held: true,
            loose: false,
            x: Cell::default(),
            tug: Cell::default(),
            free: Cell::new(0.0),
            at: Cell::new(Instant::now()),
        }
    }

    fn drag(&mut self, dx: f32) {
        self.raw = dx;
        self.held = true;
        self.loose = if self.loose { dx.abs() > CATCH } else { dx.abs() > TEAR };
    }

    /// кадр: (сдвиги, движется ли ещё)
    fn frame(&self, animated: bool) -> (Shift, bool) {
        let dt = self.at.replace(Instant::now()).elapsed().as_secs_f32().min(0.033);
        self.advance(if animated { dt } else { 10.0 })
    }

    fn advance(&self, dt: f32) -> (Shift, bool) {
        let stuck = self.held && !self.loose;
        // примагниченная идёт за рукой туго, оторванная — вровень
        let to = match (self.held, self.loose) {
            (true, true) => self.raw,
            (true, false) => self.raw * 0.75,
            _ => 0.0,
        };
        let tug_to = if stuck { self.raw * 0.25 } else { 0.0 };
        let free_to = if self.held && self.loose { 1.0 } else { 0.0 };
        if dt < 1.0 {
            let (k, c) = if self.held { (1500.0, 72.0) } else { (330.0, 27.0) };
            self.x.set(self.x.get().step(to, k, c, dt));
            // соседи отпускаются мягко, с лёгким перелётом
            let (k, c) = if stuck { (1500.0, 72.0) } else { (260.0, 21.0) };
            self.tug.set(self.tug.get().step(tug_to, k, c, dt));
            let f = self.free.get();
            self.free.set(f + (free_to - f) * (1.0 - (-dt / 0.05).exp()));
        }
        let (x, tug, free) = (self.x.get(), self.tug.get(), self.free.get());
        let still = x.rest(to) && tug.rest(tug_to) && (free - free_to).abs() < 0.02;
        if dt >= 1.0 || still {
            self.x.set(Spring { p: to, v: 0.0 });
            self.tug.set(Spring { p: tug_to, v: 0.0 });
            self.free.set(free_to);
        }
        let s = Shift { id: self.id, x: self.x.get().p, tug: self.tug.get().p, free: self.free.get() };
        (s, !still && dt < 1.0)
    }
}

/// сдвиги этого кадра для карточек на экране (toast) или для списка
pub fn shift(ui: &mut Ui, st: &State, toast: bool) -> Option<Shift> {
    let p = st.note_pull.as_ref().filter(|p| p.toast == toast)?;
    let (s, moving) = p.frame(st.animations());
    ui.anim |= moving;
    Some(s)
}

/// сдвиг строки i, когда тянут строку at; joined(a) — склеены ли строки a и a + 1
pub fn offset(s: &Shift, i: usize, at: usize, joined: impl Fn(usize) -> bool) -> f32 {
    let (a, b) = (i.min(at), i.max(at));
    if a == b {
        s.x
    } else if (a..b).all(joined) {
        // тянет ближних, дальних — едва
        s.tug / (1 << (2 * (b - a - 1)).min(8)) as f32
    } else {
        0.0
    }
}

/// скругление у стыка: склеены — почти прямой угол, оторвалась — как у отдельной
pub fn seam(joined: bool, free: f32, outer: i32) -> i32 {
    if joined {
        INNER + ((outer - INNER) as f32 * free).round() as i32
    } else {
        outer
    }
}

/// насколько видна смахиваемая
pub fn fade(x: f32, w: i32) -> f32 {
    (1.0 - x.abs() / w.max(1) as f32 * 0.95).clamp(0.0, 1.0)
}

/// смахнутая строка: долетает, и место под ней закрывается
struct Ghost {
    note: Note,
    count: usize,
    /// какой по счёту стояла
    row: usize,
    h: i32,
    x: f32,
    at: Instant,
}

#[derive(Default)]
pub struct List {
    folds: RefCell<HashMap<String, (bool, Option<Instant>)>>,
    /// строки последнего кадра: номер первого уведомления и высота
    seen: RefCell<Vec<(u32, i32)>>,
    ghosts: Vec<Ghost>,
    scroll: i32,
    max: Cell<i32>,
    shown: Cell<Option<(f32, Instant)>>,
}

struct Chat<'a> {
    key: String,
    /// новые первыми
    notes: Vec<&'a Note>,
}

/// Разделы: разговоры, затем прочее; внутри чаты по самому новому сообщению. В коротком режиме
/// раздел один: что это переписка, он не выдаёт
fn groups(st: &State) -> Vec<Vec<Chat<'_>>> {
    let full = Mode::get(&st.set).full();
    let mut chats: Vec<Chat> = vec![];
    for n in &st.notifs.history {
        let key = n.chat_key(full);
        match chats.iter_mut().find(|c| c.key == key) {
            Some(c) => c.notes.push(n),
            None => chats.push(Chat { key, notes: vec![n] }),
        }
    }
    // чат — разговор целиком: одно сообщение без пометки не переносит его к прочим
    let talk = |c: &Chat| full && c.notes.iter().any(|n| n.is_talk());
    let (talks, rest): (Vec<_>, Vec<_>) = chats.into_iter().partition(talk);
    [talks, rest].into_iter().filter(|g| !g.is_empty()).collect()
}

fn flying(st: &State) -> impl Iterator<Item = &Ghost> {
    let on = st.animations();
    st.note_list.ghosts.iter().filter(move |g| on && g.at.elapsed().as_secs_f32() < FLY)
}

/// насколько раскрыта строка
fn fold(st: &State, key: &str) -> f32 {
    let open = st.notifs.expanded.contains(key);
    let mut all = st.note_list.folds.borrow_mut();
    let f = all.entry(key.to_string()).or_insert((open, None));
    if f.0 != open {
        *f = (open, Some(Instant::now()));
    }
    let k = f.1.filter(|_| st.animations()).map_or(1.0, |at| ease(at, FOLD));
    if open { k } else { 1.0 - k }
}

fn folding(st: &State) -> bool {
    let moving = |f: &(bool, Option<Instant>)| f.1.is_some_and(|at| at.elapsed().as_secs_f32() < FOLD);
    st.animations() && st.note_list.folds.borrow().values().any(moving)
}

/// есть ли что показать сверх свёрнутой строки: другие сообщения, перенос текста, действия
fn has_more(f: &mut font::Fonts, c: &Chat, w: i32) -> bool {
    let (n, tw) = (c.notes[0], text_w(w));
    !notif::act_labels(n).is_empty()
        || !apart(c).0.is_empty()
        || big(c)
        || lines(c).len() > 1
        || n.message().contains('\n')
        || f.width(PX, &n.message()) > tw
        || f.width(PX, n.title()) > tw - 130 - CROSS
}

/// Сколько уведомлений стопки видно в раскрытой строке
const MOST: usize = 8;

/// Уведомления стопки, которым нужен свой блок, от нового к старому (без самого нового: он наверху), и
/// сколько не поместилось. Переписка — просто текст под одним именем — идёт строками, блоки ей не
/// нужны; а снимки экрана, загрузки и прочее без текста или с картинкой иначе не видны вовсе
fn apart<'a>(c: &Chat<'a>) -> (Vec<&'a Note>, usize) {
    let own = |n: &&Note| n.message().is_empty() || n.title() != c.notes[0].title() || photo(n).is_some();
    if c.notes.len() < 2 || !c.notes.iter().any(own) {
        return (vec![], 0);
    }
    let rest: Vec<&Note> = c.notes[1..].iter().take(MOST - 1).copied().collect();
    let left = c.notes.len() - 1 - rest.len();
    (rest, left)
}

/// картинка уведомления, если она не лицо
fn photo(n: &Note) -> Option<&crate::gfx::Img> {
    n.image.as_deref().filter(|i| !notif::square(i))
}

/// просвет перед блоком и предел высоты его картинки
const BLOCK: i32 = 12;
const PHOTO: i32 = 96;

fn small_size(i: &crate::gfx::Img, w: i32) -> (i32, i32) {
    let k = (w as f32 / i.w.max(1) as f32).min(PHOTO as f32 / i.h.max(1) as f32);
    (((i.w as f32 * k) as i32).max(1), ((i.h as f32 * k) as i32).max(1))
}

fn block_h(f: &mut font::Fonts, n: &Note, w: i32) -> i32 {
    let s = n.message();
    let text = if s.is_empty() { 0 } else { f.wrap_height(PX, &s, w, 4) };
    BLOCK + 22 + text + photo(n).map_or(0, |i| 6 + small_size(i, w).1)
}

fn apart_h(f: &mut font::Fonts, c: &Chat, w: i32) -> i32 {
    let (v, left) = apart(c);
    v.into_iter().map(|n| block_h(f, n, w)).sum::<i32>() + if left > 0 { BLOCK + 20 } else { 0 }
}

/// текст раскрытой строки: сообщения чата от старых к новым, не больше восьми последних; у стопки
/// блоками — только нового
fn lines(c: &Chat) -> Vec<String> {
    let take = if apart(c).0.is_empty() { MOST } else { 1 };
    let mut v: Vec<String> = c.notes.iter().take(take).map(|n| n.message()).filter(|s| !s.is_empty()).collect();
    v.reverse();
    v
}

fn text_w(w: i32) -> i32 {
    w - 14 - notif::TEXT_X - 16
}

/// у раскрытой картинка крупно (лицо остаётся в кружке)
fn big(c: &Chat) -> bool {
    c.notes[0].image.as_deref().is_some_and(|i| !notif::square(i))
}

fn shown_size(i: &crate::gfx::Img, w: i32) -> (i32, i32) {
    let k = (w as f32 / i.w.max(1) as f32).min(150.0 / i.h.max(1) as f32);
    (((i.w as f32 * k) as i32).max(1), ((i.h as f32 * k) as i32).max(1))
}

/// ряды действий или поле ответа вместо них
fn acts_h(st: &State, n: &Note, rows: i32) -> i32 {
    match rows {
        0 => 0,
        _ if crate::reply::on(st, n, true).is_some() => 8 + crate::reply::H,
        _ => 8 + rows * notif::ACT_H,
    }
}

fn open_h(f: &mut font::Fonts, st: &State, c: &Chat, w: i32) -> i32 {
    let tw = text_w(w);
    let text: i32 = lines(c).iter().map(|s| f.wrap_height(PX, s, tw, 4)).sum();
    let labels = notif::act_labels(c.notes[0]);
    let labels: Vec<&str> = labels.iter().map(|a| a.1).collect();
    let acts = notif::act_rows(f, &labels, tw).len() as i32;
    let title = f.wrap_height(PX, c.notes[0].title(), tw, 4);
    let photo = c.notes[0].image.as_deref().filter(|_| big(c)).map_or(0, |i| 8 + shown_size(i, tw).1);
    let h = 12 + 20 + title + 2 + text + photo + acts_h(st, c.notes[0], acts) + apart_h(f, c, tw) + 12;
    h.max(ROW)
}

struct Item<'a> {
    chat: Option<Chat<'a>>,
    ghost: Option<&'a Ghost>,
    y: i32,
    h: i32,
    /// склеена со следующей строкой
    joined: bool,
    open: f32,
}

/// строки с местами и вся высота
fn items<'a>(f: &mut font::Fonts, st: &'a State, w: i32) -> (Vec<Item<'a>>, i32) {
    let mut v: Vec<Item> = vec![];
    for g in groups(st) {
        let n = g.len();
        for (i, c) in g.into_iter().enumerate() {
            let open = if hidden(st) { 0.0 } else { fold(st, &c.key) };
            let h = if open > 0.0 {
                ROW + ((open_h(f, st, &c, w) - ROW) as f32 * open).round() as i32
            } else {
                ROW
            };
            v.push(Item { chat: Some(c), ghost: None, y: 0, h, joined: i + 1 < n, open });
        }
    }
    for g in flying(st) {
        let at = g.row.min(v.len());
        let h = (g.h as f32 * (1.0 - ease(g.at, FLY))).round() as i32;
        v.insert(at, Item { chat: None, ghost: Some(g), y: 0, h, joined: false, open: 0.0 });
    }
    let mut y = 0;
    let n = v.len();
    for (i, it) in v.iter_mut().enumerate() {
        it.y = y;
        y += it.h;
        if i + 1 < n {
            // промежуток смахнутой закрывается вместе с ней
            y += match it.ghost {
                Some(g) => (GAP as f32 * (1.0 - ease(g.at, FLY))).round() as i32,
                None if it.joined => SEAM,
                None => GAP,
            };
        }
    }
    (v, y)
}

/// «тихо» и показ экрана: текст не для чужих глаз
fn hidden(st: &State) -> bool {
    st.quiet() || st.wm.casting || !Mode::get(&st.set).full()
}

/// где в списке у календаря стоит чат: с этого места его и показать
pub fn top_of(f: &mut font::Fonts, st: &State, key: &str) -> i32 {
    let (v, _) = items(f, st, crate::barpop::LIST_W);
    v.iter().find(|i| i.chat.as_ref().is_some_and(|c| c.key == key)).map_or(0, |i| i.y)
}

/// список на экране: рядом с календарём или большим видом островка
pub fn open(st: &State) -> bool {
    st.popup_is("cal") || st.popup_is("island") && st.island.big.as_ref().is_some_and(|b| b.kind == "notifs" && !b.back)
}

pub fn draw(ui: &mut Ui, st: &State, r: R, side: i32) {
    let t = ui.t;
    let (v, total) = items(ui.f, st, r.w);
    // и в самом первом кадре раскрытия, где ещё ничего не сдвинулось: дальше кадров никто не попросит
    ui.anim |= flying(st).next().is_some() || folding(st);
    let area = R::new(r.x - side, r.y, r.w + 2 * side, r.h - FOOT);
    let max = (total - area.h).max(0);
    st.note_list.max.set(max);
    let to = st.note_list.scroll.clamp(0, max) as f32;
    let at = match st.note_list.shown.get().filter(|_| st.animations()) {
        Some((s, at)) => follow(s, to, at, 0.07),
        None => to,
    };
    ui.anim |= at != to;
    st.note_list.shown.set(Some((at, Instant::now())));
    let top = r.y - at.round() as i32;
    *st.note_list.seen.borrow_mut() =
        v.iter().filter_map(|i| i.chat.as_ref().map(|c| (c.notes[0].id, i.h))).collect();
    let s = shift(ui, st, false);
    let pulled = s.and_then(|s| {
        v.iter().position(|i| i.chat.as_ref().is_some_and(|c| c.notes.iter().any(|n| n.id == s.id))).map(|i| (s, i))
    });
    ui.cv.push_clip(area);
    ui.zone(area, Act::NotifList, Cur::Default);
    for (i, it) in v.iter().enumerate() {
        if top + it.y > area.bottom() || top + it.y + it.h < area.y {
            continue;
        }
        let row = R::new(r.x, top + it.y, r.w, it.h);
        if let Some(g) = it.ghost {
            let k = ease(g.at, FLY);
            let x = g.x + (r.w as f32 * 0.9 * g.x.signum() - g.x) * k;
            let rr = R::new(r.x + x as i32, row.y, r.w, g.h);
            let was = std::mem::replace(&mut ui.cv.opacity, fade(x, r.w) * (1.0 - k));
            let z = ui.zones.len();
            blob(ui, rr, OUTER, pal(ui).tile);
            closed(ui, st, &g.note, g.count, rr);
            ui.zones.truncate(z);
            ui.cv.opacity = was;
            continue;
        }
        let Some(c) = &it.chat else { continue };
        let before = i > 0 && v[i - 1].joined;
        let (mut x, mut free_up, mut free_down) = (0.0, 0.0, 0.0);
        if let Some((s, p)) = &pulled {
            x = offset(s, i, *p, |a| v[a].joined);
            // углы раскрываются у самой строки и у соседей с её стороны
            if i == *p || i == p + 1 {
                free_up = s.free;
            }
            if i == *p || i + 1 == *p {
                free_down = s.free;
            }
        }
        let rr = R::new(row.x + x.round() as i32, row.y, row.w, row.h);
        let own = pulled.is_some_and(|(_, p)| p == i);
        let was = ui.cv.opacity;
        if own {
            ui.cv.opacity = was * fade(x, r.w);
        }
        let hov = ui.hover(rr) && !own;
        let base = pal(ui).tile;
        let fill = if hov { base.lerp(t.dim, 0.14) } else { base };
        notif::plate(ui, rr, seam(before, free_up, OUTER), seam(it.joined, free_down, OUTER), fill, 0);
        ui.zone(rr, Act::NotifClick(c.notes[0].id), Cur::Pointer);
        content(ui, st, c, rr, it.open);
        ui.cv.opacity = was;
    }
    ui.cv.pop_clip();
    footer(ui, st, R::new(r.x, r.bottom() - 40, r.w, 40));
}

/// низ списка: очистить и рядом «не беспокоить»
fn footer(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let live = !st.notifs.history.is_empty();
    let w = ui.w(PX, "очистить") + 36;
    crate::setnew::pill(ui, R::new(r.x, r.y, w, r.h), "очистить", false, live, Act::NotifClear);
    let on = st.set.dnd;
    let c = R::new(r.x + w + 8, r.y, 40, 40);
    let fill = match (on, ui.hover(c)) {
        (true, _) => t.red,
        (_, true) => t.dim,
        _ => t.border,
    };
    blob(ui, c, 20, fill);
    crate::ctlpanel::icon_mid(ui, c, if on { "bellx" } else { "bell" }, 20, if on { t.on_accent } else { t.text });
    ui.zone(c, Act::Dnd, Cur::Pointer);
}

fn face_rect(r: R) -> R {
    R::new(r.x + 14, r.y + (ROW - notif::FACE) / 2, notif::FACE, notif::FACE)
}

/// место крестика справа от стрелки
const CROSS: i32 = 26;

/// строка без места крестика
fn free(r: R) -> R {
    R::new(r.x, r.y, r.w - CROSS, r.h)
}

/// крестик в первой строке: убирает весь чат
fn cross(ui: &mut Ui, r: R, y: i32, act: Act) {
    let t = ui.t;
    let c = R::new(r.right() - 36, y - 3, 26, 26);
    let hov = ui.hover(c);
    if hov {
        blob(ui, c, 13, t.surface_hi.alpha(1.0));
    }
    crate::ctlpanel::icon_mid(ui, c, "close", 18, if hov { t.text_hi } else { t.seed });
    ui.zone(c, act, Cur::Pointer);
}

/// стрелка со счётчиком; возвращает, сколько места остаётся слева от неё
fn arrow(ui: &mut Ui, r: R, y: i32, count: usize, open: bool, act: Option<Act>) -> i32 {
    let t = ui.t;
    // раскрывать нечего — остаётся только счётчик
    let mut x = r.right() - if act.is_some() { 32 } else { 14 };
    let hot = R::new(r.right() - 60, y - 10, 58, 40);
    let ink = if act.is_some() && ui.hover(hot) { t.text_hi } else { t.seed };
    if act.is_some() {
        ui.cv.icon_px(if open { "up" } else { "down" }, x, y + 1, 18, ink);
    }
    if count > 1 {
        let s = count.to_string();
        x -= ui.f.width(px(15), &s) + 4;
        ui.cv.text_in(ui.f, px(15), R::new(x, y, 40, 20), &s, ink);
    }
    if let Some(a) = act {
        ui.zone(hot, a, Cur::Pointer);
    }
    x - 8
}

/// свёрнутая: «имя • 3 мин.» и последнее сообщение одной строкой
fn closed(ui: &mut Ui, st: &State, n: &Note, count: usize, r: R) {
    let fill = pal(ui).tile;
    let secret = hidden(st);
    notif::avatar(ui, n, face_rect(r), !secret && st.set.notif_images, fill);
    let y = first_line(n, r, secret);
    let right = arrow(ui, free(r), y, count, false, None);
    cross(ui, r, y, Act::NotifFly(n.id));
    let right = mini(ui, st, n, r, right, secret);
    closed_text(ui, n, r, right, secret);
}

/// картинка из уведомления справа, перед стрелкой; возвращает, где теперь кончается текст
fn mini(ui: &mut Ui, st: &State, n: &Note, r: R, right: i32, secret: bool) -> i32 {
    if secret {
        return right;
    }
    let Some(img) = notif::look(ui.f, n, st.set.notif_images).photo else { return right };
    let b = R::new(right - 44, r.y + (ROW - 44) / 2, 44, 44);
    notif::thumb(ui, img, b, 9);
    b.x - 8
}

/// верх первой строки: без текста заголовок стоит посередине
fn first_line(n: &Note, r: R, secret: bool) -> i32 {
    r.y + if secret || n.message().is_empty() { (ROW - 20) / 2 } else { 12 }
}

fn closed_text(ui: &mut Ui, n: &Note, r: R, right: i32, secret: bool) {
    let t = ui.t;
    let x = r.x + 14 + notif::TEXT_X;
    let title = if secret { notif::app_name(&n.app) } else { n.title() };
    let text = if secret { String::new() } else { n.message().replace('\n', " ") };
    let y = first_line(n, r, secret);
    notif::heading(ui, R::new(x, y, right - x, 20), title, &n.when(), t.text_hi);
    if !text.is_empty() {
        // текст идёт до края, под стрелкой; с картинкой — до неё
        let end = if right < r.right() - 80 - CROSS { right } else { r.right() - 16 };
        ui.cv
            .text_in(ui.f, PX, R::new(x, y + 23, end - x, 20), &text, t.text);
    }
}

fn content(ui: &mut Ui, st: &State, c: &Chat, r: R, open: f32) {
    let n = c.notes[0];
    let secret = hidden(st);
    ui.cv.push_clip(r);
    let more = !secret && (open > 0.0 || has_more(ui.f, c, r.w));
    let act = more.then(|| Act::NotifStackOpen(c.key.clone()));
    let y = first_line(n, r, secret);
    let y = y + ((r.y + 12 - y) as f32 * open).round() as i32;
    let right = arrow(ui, free(r), y, c.notes.len(), open > 0.5, act);
    if open < 1.0 {
        let bare = (open > 0.0).then(|| ui.cv.snap(r));
        let right = mini(ui, st, n, r, right, secret);
        closed_text(ui, n, r, right, secret);
        if let Some(s) = bare {
            ui.cv.unsnap(&s, 1.0 - open);
        }
    }
    if open > 0.0 {
        let bare = (open < 1.0).then(|| ui.cv.snap(r));
        opened(ui, st, c, r, right, open >= 1.0);
        if let Some(s) = bare {
            ui.cv.unsnap(&s, open);
        }
    }
    let fill = pal(ui).tile;
    notif::avatar(ui, n, face_rect(r), !secret && st.set.notif_images, fill);
    cross(ui, r, y, Act::NotifFly(n.id));
    ui.cv.pop_clip();
}

/// раскрытая: программа, имя, все сообщения и действия
fn opened(ui: &mut Ui, st: &State, c: &Chat, r: R, right: i32, ready: bool) {
    let t = ui.t;
    let n = c.notes[0];
    let x = r.x + 14 + notif::TEXT_X;
    let tw = text_w(r.w);
    let mut y = r.y + 12;
    notif::heading(ui, R::new(x, y, right - x, 20), notif::app_name(&n.app), &n.when(), t.text_dim);
    y += 20;
    y += ui.cv.text_wrap(ui.f, PX, R::new(x, y, tw, 80), n.title(), t.text_hi, 4) + 2;
    for s in lines(c) {
        y += ui.cv.text_wrap(ui.f, PX, R::new(x, y, tw, 80), &s, t.text, 4);
    }
    if let Some(i) = n.image.as_deref().filter(|_| big(c)) {
        let (w, h) = shown_size(i, tw);
        notif::thumb(ui, i, R::new(x, y + 8, w, h), 12);
        y += 8 + h;
    }
    let z = ui.zones.len();
    match crate::reply::on(st, n, true) {
        Some(p) => crate::reply::draw(ui, p, R::new(x, y + 8, tw, crate::reply::H)),
        None => notif::actions(ui, n, x, y + 8, tw),
    }
    let labels = notif::act_labels(n);
    let labels: Vec<&str> = labels.iter().map(|a| a.1).collect();
    let acts = notif::act_rows(ui.f, &labels, tw).len() as i32;
    y += acts_h(st, n, acts);
    let (rest, left) = apart(c);
    for o in rest {
        let h = block_h(ui.f, o, tw);
        let b = R::new(x, y + BLOCK, tw, h - BLOCK);
        ui.zone(b, Act::NotifClick(o.id), Cur::Pointer);
        let ink = if ui.hover(b) { t.text_hi } else { t.text };
        ui.cv.fill(R::new(x, y + BLOCK / 2, tw, 1), t.dim.fade(0.6));
        notif::heading(ui, R::new(x, b.y, tw, 20), o.title(), &o.when(), ink);
        let mut by = b.y + 22;
        let s = o.message();
        if !s.is_empty() {
            by += ui.cv.text_wrap(ui.f, PX, R::new(x, by, tw, 80), &s, t.text_dim, 4);
        }
        if let Some(i) = photo(o) {
            let (w, h) = small_size(i, tw);
            notif::thumb(ui, i, R::new(x, by + 6, w, h), 10);
        }
        y += h;
    }
    if left > 0 {
        let s = crate::tf!("и ещё {}", "and {} more", left);
        ui.cv.text_in(ui.f, PX, R::new(x, y + BLOCK, tw, 20), &s, t.text_dim);
    }
    if !ready {
        ui.zones.truncate(z);
    }
}

impl App {
    /// уведомление тянут вбок
    pub(crate) fn note_pull(&mut self, id: u32, toast: bool, dx: f64) {
        if self.st.note_pull.as_ref().is_none_or(|p| (p.id, p.toast) != (id, toast) || !p.held) {
            self.st.note_pull = Some(Pull::new(id, toast));
        }
        if let Some(p) = &mut self.st.note_pull {
            p.drag(dx as f32);
        }
        self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Notifs(_)));
    }

    /// отпустили: далеко — смахнуть, нет — вернётся само. true — это было движение, а не нажатие
    pub(crate) fn note_let_go(&mut self) -> bool {
        self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Notifs(_)));
        let Some(p) = &mut self.st.note_pull else { return false };
        if !p.held {
            return false;
        }
        p.held = false;
        let (id, toast, raw, x) = (p.id, p.toast, p.raw, p.x.get().p);
        if !p.loose || raw.abs() < THROW {
            return raw.abs() >= 6.0;
        }
        self.st.note_pull = None;
        if toast {
            self.notif_throw(id, x);
            return true;
        }
        self.note_fly(id, x);
        true
    }

    /// убрать из списка весь чат уведомления: строка улетает вбок с места x
    pub(crate) fn note_fly(&mut self, id: u32, x: f32) {
        let Some(head) = self.st.notifs.get(id).cloned() else { return };
        let full = Mode::get(&self.st.set).full();
        let key = head.chat_key(full);
        let chat = |n: &Note| n.app_key == head.app_key && n.chat_key(full) == key;
        let ids: Vec<u32> = self.st.notifs.history.iter().filter(|n| chat(n)).map(|n| n.id).collect();
        let place = {
            let seen = self.st.note_list.seen.borrow();
            // тянуть могли и за блок внутри стопки: строку знают по самому новому
            seen.iter().position(|s| ids.contains(&s.0)).map(|i| (i, seen[i].1))
        };
        let (row, h) = place.unwrap_or((0, ROW));
        let l = &mut self.st.note_list;
        l.ghosts.retain(|g| g.at.elapsed().as_secs_f32() < FLY);
        // улетает свёрнутой: раскрытая на лету всё равно не читается
        l.ghosts.push(Ghost { note: head, count: ids.len(), row, h, x, at: Instant::now() });
        self.st.notifs.remove_many(&ids, true, true);
        for id in ids {
            crate::dbus::notif_closed(id, 2);
        }
        self.sync_notifs();
        self.dirty(&SKind::Popup);
    }

    pub(crate) fn note_scroll(&mut self, up: bool) {
        let max = self.st.note_list.max.get();
        let s = &mut self.st.note_list.scroll;
        *s = ((*s).min(max) + if up { -60 } else { 60 }).clamp(0, max);
        self.dirty(&SKind::Popup);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &Pull, ms: i32) -> Shift {
        let mut s = p.advance(0.0).0;
        for _ in 0..ms / 8 {
            s = p.advance(0.008).0;
        }
        s
    }

    #[test]
    fn neighbours_follow_then_let_go_softly_and_catch_again() {
        let mut p = Pull::new(1, false);
        p.drag(-48.0);
        let s = run(&p, 300);
        assert!((s.x + 36.0).abs() < 1.0 && (s.tug + 12.0).abs() < 1.0, "{} {}", s.x, s.tug);
        assert!(s.free < 0.05);
        // дальше порога — оторвалась: идёт вровень с рукой, соседи плавно возвращаются
        p.drag(-90.0);
        let soon = run(&p, 40);
        assert!(soon.tug < -2.0, "не рывком: {}", soon.tug);
        let s = run(&p, 600);
        assert!((s.x + 90.0).abs() < 1.0 && s.tug.abs() < 0.5 && s.free > 0.95);
        // назад — держится до CATCH, ближе — снова тянет соседей
        p.drag(-45.0);
        assert!(run(&p, 400).tug.abs() < 0.5);
        p.drag(-30.0);
        assert!((run(&p, 400).tug + 7.5).abs() < 1.0);
        p.held = false;
        let s = run(&p, 900);
        assert!(s.x == 0.0 && s.tug == 0.0);
        assert!(!p.advance(0.008).1, "в покое кадров не просит");
    }

    #[test]
    fn magnet_works_only_inside_the_group() {
        let s = Shift { id: 1, x: -40.0, tug: -12.0, free: 0.0 };
        let joined = |a: usize| a < 2;
        assert_eq!(offset(&s, 1, 1, joined), -40.0);
        assert_eq!(offset(&s, 0, 1, joined), -12.0);
        assert_eq!(offset(&s, 2, 1, joined), -12.0);
        assert_eq!(offset(&s, 2, 0, joined), -3.0);
        assert_eq!(offset(&s, 3, 1, joined), 0.0);
    }

    fn with_chats() -> State {
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let mut id = 0;
        for (app, who, text) in [
            ("Почта", "Сборка", "Готово, можно ставить"),
            ("Чат", "bin", "первое"),
            ("Чат", "bin", "второе"),
            ("Чат", "Аня", "Привет! Как дела, что нового, когда увидимся?"),
            ("Чат", "bin", "третье"),
            ("Чат", "Работа", "Созвон в три"),
            ("Запись", "Видео с экрана сохранено", "Нажмите, чтобы посмотреть"),
        ] {
            id += 1;
            let mut n = notif::fake_note(Instant::now());
            n.id = id;
            (n.app, n.app_key, n.icon) = (app.into(), format!("name:{app}"), String::new());
            (n.sender, n.summary, n.body) = (None, who.into(), text.into());
            if app == "Чат" {
                n.actions = vec![("inline-reply".into(), "Ответить".into())];
            }
            if app == "Запись" {
                let px = (0..160 * 90).map(|i| 0xff20_3040 + (i as u32 % 160) * 0x0001_0100).collect();
                n.image = Some(std::rc::Rc::new(crate::gfx::Img { w: 160, h: 90, px }));
            }
            st.notifs.history.insert(0, n);
        }
        st
    }

    #[test]
    fn talks_are_one_section_everything_else_another_and_a_chat_is_one_row() {
        let mut st = with_chats();
        let g = groups(&st);
        assert_eq!(g.len(), 2);
        let chats: Vec<_> = g[0].iter().map(|c| (c.notes[0].title(), c.notes.len())).collect();
        assert_eq!(chats, [("Работа", 1), ("bin", 3), ("Аня", 1)]);
        // разные программы, но обычные уведомления — вместе
        let rest: Vec<_> = g[1].iter().map(|c| c.notes[0].app.as_str()).collect();
        assert_eq!(rest, ["Запись", "Почта"]);
        assert_eq!(lines(&g[0][1]), ["первое", "второе", "третье"]);
        // короткий показ не выдаёт, что чаты разные
        st.set.notif_mode = Mode::Sender.id().into();
        let g = groups(&st);
        assert_eq!((g.len(), g[0].len()), (1, 3));
    }

    /// значок программы занимает всё место аватара
    #[test]
    fn app_icon_fills_the_avatar() {
        let mut st = with_chats();
        for (n, icon) in st.notifs.history.iter_mut().zip(["discord", "org.gnome.Nautilus", "org.telegram.desktop", "claude-desktop"]) {
            n.icon = icon.into();
        }
        assert!(!crate::barpop::tests::paint(&st, "cal", "notes-icons").is_empty());
    }

    #[test]
    fn unfolded_stack_shows_every_notification() {
        let mut st = with_chats();
        st.ctl_room = 1000;
        let shot = st.notifs.history.iter().find(|n| n.app == "Запись").cloned().unwrap();
        st.notifs.history.clear();
        // пять снимков экрана: одинаковый заголовок, текста нет, у каждого своя картинка
        for id in 1..=5 {
            let mut n = shot.clone();
            (n.id, n.summary, n.body) = (id, "скриншот в буфере обмена".into(), String::new());
            st.notifs.history.insert(0, n);
        }
        let key = groups(&st)[0][0].key.clone();
        let mut f = font::Fonts::new();
        let shut = items(&mut f, &st, 356).1;
        st.notifs.expanded.insert(key.clone());
        let old = Instant::now() - std::time::Duration::from_secs(2);
        st.note_list.folds.borrow_mut().insert(key.clone(), (true, Some(old)));
        assert!(items(&mut f, &st, 356).1 > shut + 4 * PHOTO);
        // все до единого рисуются и открываются: до нижних долистывают
        let mut seen = std::collections::BTreeSet::new();
        for scroll in (0..1200).step_by(120) {
            st.note_list.scroll = scroll;
            st.note_list.shown.set(None);
            let z = crate::barpop::tests::paint(&st, "cal", &format!("notes-stack-{scroll}"));
            seen.extend(z.iter().filter_map(|x| if let Act::NotifClick(id) = x.0 { Some(id) } else { None }));
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        // переписка по-прежнему строками, без блоков; длинная стопка говорит, сколько осталось
        st = with_chats();
        assert!(apart(&groups(&st)[0][1]).0.is_empty());
        st.notifs.history.clear();
        for id in 1..=12 {
            let mut n = shot.clone();
            n.id = id;
            st.notifs.history.insert(0, n);
        }
        let g = groups(&st);
        let (v, left) = apart(&g[0][0]);
        assert_eq!((v.len(), left), (MOST - 1, 12 - MOST));
    }

    #[test]
    fn unfolding_asks_for_frames_from_the_first_one_and_shows_the_whole_title() {
        let mut st = with_chats();
        st.ctl_room = 1000;
        let long = "Очень длинный заголовок без текста, который целиком виден только раскрытым";
        for n in &mut st.notifs.history {
            (n.summary, n.body) = (long.into(), String::new());
            n.actions.clear();
            n.image = None;
        }
        let key = groups(&st)[0][0].key.clone();
        let moves = |st: &State, s: &str| crate::barpop::tests::paint_moving(st, "cal", s).1;
        assert!(!moves(&st, "notes-long"));
        let mut f = font::Fonts::new();
        let was = items(&mut f, &st, 356).1;
        for open in [true, false] {
            if open {
                st.notifs.expanded.insert(key.clone());
            } else {
                st.notifs.expanded.remove(&key);
            }
            assert!(moves(&st, "notes-fold"), "первый кадр, open={open}");
            std::thread::sleep(std::time::Duration::from_millis(320));
            assert!(!moves(&st, if open { "notes-title" } else { "notes-fold" }));
            assert_eq!(items(&mut f, &st, 356).1 > was, open);
        }
        // одиночному короткому без текста и кнопок раскрывать нечего; у стопки есть что: остальные
        st.notifs.history.truncate(1);
        for n in &mut st.notifs.history {
            n.summary = "Готово".into();
        }
        let z = crate::barpop::tests::paint(&st, "cal", "notes-short");
        assert!(!z.iter().any(|x| matches!(x.0, Act::NotifStackOpen(_))));
    }

    #[test]
    fn notifications_live_next_to_the_calendar_and_not_in_the_panel() {
        let mut st = with_chats();
        st.ctl_room = 1000;
        let has = |z: &[(Act, R)]| z.iter().any(|x| matches!(x.0, Act::NotifClear | Act::NotifList));
        let full = crate::barpop::size("cal", &st);
        assert!(has(&crate::barpop::tests::paint(&st, "cal", "notes")));
        let panel = crate::ctlpanel::size(&st);
        assert!(!has(&crate::ctlpanel::tests::paint(&st, "no-notes")));
        st.notifs.history.clear();
        // пусто — размеры прежние: окошко не прыгает
        assert_eq!(crate::barpop::size("cal", &st), full);
        assert_eq!(crate::ctlpanel::size(&st), panel);
        // чистить нечего
        assert!(!crate::barpop::tests::paint(&st, "cal", "notes-none").iter().any(|x| x.0 == Act::NotifClear));
    }

    #[test]
    fn list_fits_and_shows_every_state() {
        let mut st = with_chats();
        st.net.wifi_present = true;
        st.ctl_room = 1000;
        let (w, h) = crate::barpop::size("cal", &st);
        let old = Instant::now() - std::time::Duration::from_secs(2);
        let key = groups(&st)[0][1].key.clone();
        for (name, open, pull) in [("plain", false, 0.0), ("open", true, 0.0), ("magnet", false, -48.0), ("torn", false, -100.0)] {
            st.notifs.expanded.clear();
            st.note_list = List::default();
            if open {
                st.notifs.expanded.insert(key.clone());
                st.note_list.folds.borrow_mut().insert(key.clone(), (true, Some(old)));
            }
            st.note_pull = (pull != 0.0).then(|| {
                let mut p = Pull::new(5, false);
                p.drag(pull);
                run(&p, 600);
                p
            });
            let z = crate::barpop::tests::paint(&st, "cal", &format!("notes-{name}"));
            assert!(z.iter().any(|x| x.0 == Act::NotifClear));
            assert!(z.iter().any(|x| x.0 == Act::NotifStackOpen(key.clone())));
            assert_eq!(open, z.iter().any(|x| matches!(x.0, Act::NotifAct(..))), "{name}");
            for (a, r) in &z {
                assert!(r.x >= 0 && r.y >= 0 && r.right() <= w && r.bottom() <= h, "{a:?} {r:?}");
            }
        }
    }
}
