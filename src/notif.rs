// Уведомления: карточки лентой у своего края (notifPos), новые — ближе к краю: въезжают с его
// стороны, уходят пиксельным распадом, как закрываются панели. ЛКМ — действие по
// умолчанию, × — убрать, наведение — не гаснет, срочные висят. Все — в истории (календарь).
// Тут же всплывашка громкости и раскладки (OSD).

use crate::app::{App, SKind, State};
use crate::clock::local_now;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, Img, R};
use crate::ui::{Act, Cur, Tone, Ui};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub use crate::dbus::Incoming;

pub const W: i32 = 370;
pub const POSITIONS: [&str; 6] = ["top-left", "top", "top-right", "bottom-left", "bottom", "bottom-right"];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Mode {
    Minimal,
    Sender,
    Normal,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Minimal, Self::Sender, Self::Normal];

    pub fn get(set: &crate::config::Settings) -> Self {
        match set.notif_mode.as_str() {
            "minimal" => Self::Minimal,
            "sender" => Self::Sender,
            _ => Self::Normal,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Sender => "sender",
            Self::Normal => "normal",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Minimal => "Минимальный",
            Self::Sender => "Только имя",
            Self::Normal => "Обычный",
        }
    }

    pub fn full(self) -> bool {
        self == Self::Normal
    }
}
/// поле вокруг ленты: на столько карточка въезжает со своего края (отступы места его вычитают)
const PAD: i32 = 12;
/// появление карточки, мс (как у всплывашек); уход — 0.7 от него
const DUR: f32 = 190.0;
/// самая большая картинка в карточке (превью скриншота); больше — уменьшается при отрисовке
pub const IMG_W: i32 = 112;
pub const IMG_H: i32 = 72;

/// место под картинку уведомления: её размер, вписанный в IMG_W×IMG_H
fn img_size(img: &Img) -> (i32, i32) {
    let (w, h) = (img.w.max(1), img.h.max(1));
    if w <= IMG_W && h <= IMG_H {
        return (w, h);
    }
    let k = (IMG_W as f32 / w as f32).min(IMG_H as f32 / h as f32);
    (
        ((w as f32 * k).round() as i32).max(1),
        ((h as f32 * k).round() as i32).max(1),
    )
}

#[derive(Clone)]
pub struct Note {
    pub id: u32,
    pub app_key: String,
    pub app: String,
    pub icon: String,
    pub summary: String,
    pub sender: Option<(String, Option<Rc<Img>>)>,
    pub body: String,
    pub actions: Vec<(String, String)>,
    pub critical: bool,
    pub image: Option<Rc<Img>>,
    pub born: Instant,
    pub time: String,
    pub life: f32,
    pub left: f32,
}

/// карточка, которая распадается: копия (из истории её могли уже стереть) и место в ленте
pub struct Leaving {
    note: Note,
    count: usize,
    at: Instant,
    slot: usize,
    layout: Option<PopupLayout>,
}

// Реальная лента хранит якорь и размеры до ухода карточек. Перетаскивание автопробы
// или изменение настроек не пересоздаёт её поверхность и не пересчитывает слоты.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Placement {
    output: String,
    pos: String,
    offset: i32,
    offset_x: i32,
}

impl Placement {
    fn new(s: &crate::config::Settings, output: String) -> Self {
        Self {
            output,
            pos: s.notif_pos.clone(),
            offset: s.num("notif_offset"),
            offset_x: s.num("notif_offset_x"),
        }
    }

    fn shell(&self, nudge: i32) -> (Anchor, (i32, i32, i32, i32)) {
        let o = self.offset + nudge;
        let x = self.offset_x;
        let (t, b, l, r) = (o - PAD, o - PAD - 4, x + 4 - PAD, x - PAD);
        match self.pos.as_str() {
            "top-left" => (Anchor::TOP | Anchor::LEFT, (t, 0, 0, l)),
            "top" => (Anchor::TOP, (t, 0, 0, 0)),
            "bottom-right" => (Anchor::BOTTOM | Anchor::RIGHT, (0, r, b, 0)),
            "bottom-left" => (Anchor::BOTTOM | Anchor::LEFT, (0, 0, b, l)),
            "bottom" => (Anchor::BOTTOM, (0, 0, b, 0)),
            _ => (Anchor::TOP | Anchor::RIGHT, (t, r, 0, 0)),
        }
    }

    fn rect(&self, work: R, (w,h): (i32, i32), nudge: i32) -> R {
        let (_, (t,r,b,l)) = self.shell(nudge);
        let (dx,dy) = side(&self.pos);
        let x = match dx {
            -1 => work.x + l,
            1 => work.right() - w - r,
            _ => work.x + (work.w - w) / 2,
        };
        let y = if dy > 0 { work.bottom() - h - b } else { work.y + t };
        R::new(x,y,w,h)
    }
}

struct Lane {
    placement: Placement,
    nudge: i32,
}

#[derive(Clone, Copy)]
struct PopupLayout {
    lane: u32,
    dims: (i32, i32),
    mode: Mode,
    // Въезд относится к видимому слоту, а не к каждой смене его содержимого.
    reveal: Instant,
}

#[derive(Default)]
pub struct Notifs {
    /// По одному представительному ID в каждом фиксированном слоте.
    pub popups: Vec<u32>,
    // Скрытые карточки той же плашки, от новых к старым. У каждой свой ID и таймер.
    older: BTreeMap<u32, Vec<u32>>,
    layouts: BTreeMap<u32, PopupLayout>,
    lanes: BTreeMap<u32, Lane>,
    next_lane: u32,
    pub leaving: Vec<Leaving>,
    /// Только локальный показ. Никогда не попадает в очередь реальных id или историю.
    test: Option<TestPreview>,
    pub history: Vec<Note>,
    pub expanded: std::collections::HashSet<String>,
    pub menu_app: Option<String>,
    pub hover: bool,
    last: Option<Instant>,
    /// когда историю последний раз открывали (всплывашка часов): пришедшее позже — непрочитанное
    pub seen: Option<Instant>,
}

const TEST_LIFE: Duration = Duration::from_secs(2);
const TEST_FADE: Duration = Duration::from_millis(170);

/// У одной пробной поверхности неизменяемые координаты, размеры и режим.
/// При следующей правке создаётся новый слой, а не переезжает этот.
struct TestPreview {
    note: Note,
    output: String,
    rect: R,
    mode: Mode,
    centered: bool,
    until: Instant,
}

impl TestPreview {
    fn plan(
        set: &crate::config::Settings,
        fonts: &mut font::Fonts,
        output: String,
        work: R,
        occupied: &[(u32, R)],
        now: Instant,
    ) -> Option<Self> {
        let mode = Mode::get(set);
        let note = fake_note(now);
        let (w,h) = card_dims(fonts, &note, mode, false);
        let size = (w + 2 * PAD + 4, h + 2 * PAD + 4);
        let place = Placement::new(set, output);
        let (_,rect) = nonoverlap(&place,work,size,occupied)?;
        Some(Self { note, output: place.output, rect, mode, centered: side(&place.pos).0 == 0, until: now + TEST_LIFE })
    }

    fn remaining(&self, now: Instant) -> Duration {
        self.until.saturating_duration_since(now)
    }

    /// Проверка неподвижной поверхности и последнего размера от configure.
    /// При новой коллизии убираем её, а не двигаем вслед за настоящей лентой.
    fn fits(&self, work: R, occupied: &[(u32,R)], configured: Option<(i32,i32)>) -> bool {
        let mut r = self.rect;
        if let Some((w,h)) = configured {
            r.w = r.w.max(w);
            r.h = r.h.max(h);
        }
        fits_lane(work,r) && occupied.iter().all(|&(_,o)| r.inter(&o.inset(-4)).empty())
    }
}

fn fake_note(now: Instant) -> Note {
    Note {
        app_key: "internal:preview".into(),
        id: 0, // id не участвует в действиях, истории, D-Bus и реальной ленте
        app: "hikari".into(),
        icon: "hikari".into(),
        summary: crate::i18n::tr("Тестовое уведомление").into(),
        sender: Some((crate::i18n::tr("Настройки").into(), None)),
        body: crate::i18n::tr("В историю не добавляется.").into(),
        actions: vec![],
        critical: false,
        image: None,
        born: now,
        time: hikari_px::time::hm(&local_now(), false),
        life: 0.0,
        left: 0.0,
    }
}

/// Снимок только значений этой вкладки. Открытие окна, reload и тот же tick ползунка
/// не проходят сюда как правка; в Settings не хранится состояние самого теста.
#[derive(PartialEq, Eq)]
pub(crate) struct SettingsStamp {
    pos: String,
    mode: Mode,
    numbers: [i32; 5],
    flags: [bool; 5],
}

pub(crate) fn toggle_images(s: &mut crate::config::Settings) {
    s.notif_images = !s.notif_images;
}

impl From<&crate::config::Settings> for SettingsStamp {
    fn from(s: &crate::config::Settings) -> Self {
        Self {
            pos: s.notif_pos.clone(),
            mode: Mode::get(s),
            numbers: [s.notif_offset, s.notif_offset_x, s.notif_timeout as i32, s.notif_max as i32, s.notif_history as i32],
            flags: [s.dnd, s.cast_dnd, s.notif_hover_pause, s.notif_critical_stay, s.notif_images],
        }
    }
}

/// Freedesktop desktop-entry is an app ID, not a path. Keep its case as in the
/// desktop filename. Fallback namespaces cannot collide with desktop IDs.
pub(crate) fn app_key(desktop: Option<&str>, app: &str, sender: &str, id: u32) -> String {
    if let Some(key) = desktop
        .map(str::trim)
        .map(|k| k.strip_suffix(".desktop").unwrap_or(k))
        .filter(|k| {
            (1..=255).contains(&k.len())
                && k.as_bytes()[0].is_ascii_alphanumeric()
                && k.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        })
    {
        format!("desktop:{key}")
    } else if !app.trim().is_empty() {
        // Если клиент не прислал desktop-entry, лучшая стабильная подсказка — app_name.
        format!("name:{}", app.trim())
    } else if !sender.is_empty() {
        format!("session:{sender}")
    } else {
        format!("anonymous:{id}")
    }
}

pub(crate) fn can_mute(key: &str) -> bool {
    ["desktop:", "name:", "internal:"].iter().any(|prefix| key.starts_with(*prefix))
}

/// Секция строится по данным, а не хранит копии карточек. Порядок задаётся
/// самым новым сообщением; ключ и счётчик не зависят от заголовка.
fn stacks<'a>(notes: impl Iterator<Item = &'a Note>) -> Vec<Vec<&'a Note>> {
    let mut groups: Vec<Vec<&Note>> = Vec::new();
    let mut indices = std::collections::HashMap::new();
    for note in notes {
        let i = *indices.entry(note.app_key.as_str()).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[i].push(note);
    }
    groups
}

pub(crate) fn should_popup(history_only: bool, quiet: bool, critical: bool, locked: bool) -> bool {
    !history_only && !locked && (!quiet || critical)
}

impl Notifs {
    pub fn has_test(&self) -> bool {
        self.test.is_some()
    }

    fn expire_test(&mut self, now: Instant) -> bool {
        let expired = self.test.as_ref().is_some_and(|test| test.remaining(now).is_zero());
        if expired { self.test = None; }
        expired
    }

    pub fn get(&self, id: u32) -> Option<&Note> {
        self.history.iter().find(|n| n.id == id)
    }
    pub fn remove(&mut self, id: u32, from_history: bool) {
        self.remove_many(&[id], from_history, true);
    }

    pub(crate) fn remove_many(&mut self, ids: &[u32], from_history: bool, animate: bool) {
        if ids.is_empty() { return; }
        let ids: std::collections::HashSet<_> = ids.iter().copied().collect();
        // При снятии нескольких карточек сразу сохраняем порядок и позиции
        // базового алгоритма распада: обходим слоты от края.
        for head in self.popups.clone() {
            if !ids.contains(&head)
                && self.older.get(&head).is_none_or(|v| !v.iter().any(|id| ids.contains(id)))
            {
                continue;
            }
            let mut ids_left = self.stack_ids(head);
            ids_left.retain(|id| !ids.contains(id));
            if let Some((&new_head, tail)) = ids_left.split_first() {
                let slot = self.popups.iter().position(|&id| id == head).unwrap();
                self.replace_head(slot, new_head, tail.to_vec());
            } else {
                self.leave_slot(head, animate);
            }
        }
        if from_history {
            self.history.retain(|n| !ids.contains(&n.id));
        }
        self.prune_history_ui();
    }

    fn prune_history_ui(&mut self) {
        if self.expanded.is_empty() && self.menu_app.is_none() { return; }
        let keys: std::collections::HashSet<_> = self.history.iter().map(|n| n.app_key.as_str()).collect();
        self.expanded.retain(|k| keys.contains(k.as_str()));
        if self.menu_app.as_deref().is_some_and(|k| !keys.contains(k)) {
            self.menu_app = None;
        }
    }

    pub(crate) fn history_rows(&self) -> Vec<(&Note, Option<usize>)> {
        let mut rows = Vec::new();
        for group in stacks(self.history.iter()) {
            let note = group[0];
            rows.push((note, Some(group.len())));
            if self.expanded.contains(&note.app_key) {
                rows.extend(group[1..].iter().copied().map(|n| (n, None)));
            }
        }
        rows
    }

    fn store(&mut self, note: Note, limit: usize) {
        self.history.retain(|n| n.id != note.id);
        self.history.insert(0, note);
        let gone: Vec<_> = self.history.iter().skip(limit).map(|n| n.id).collect();
        self.remove_many(&gone, true, false);
    }

    fn stack_head(&self, key: &str) -> Option<u32> {
        self.popups.iter().copied().find(|&id| self.get(id).is_some_and(|n| n.app_key == key))
    }

    fn stack_ids(&self, head: u32) -> Vec<u32> {
        std::iter::once(head).chain(self.older.get(&head).into_iter().flatten().copied()).collect()
    }

    fn stash_live_for_flow(&mut self) {
        let ids = self.active_ids();
        self.remove_many(&ids, false, false);
        self.leaving.clear();
        self.forget_unused_lanes();
    }

    fn active_ids(&self) -> Vec<u32> {
        self.popups.iter().flat_map(|&head|
            std::iter::once(head).chain(self.older.get(&head).into_iter().flatten().copied())
        ).collect()
    }

    fn member_count(&self, head: u32) -> usize {
        1 + self.older.get(&head).map_or(0, Vec::len)
    }

    fn replace_head(&mut self, slot: usize, new_head: u32, tail: Vec<u32>) {
        let former = std::mem::replace(&mut self.popups[slot], new_head);
        if former != new_head {
            if let Some(layout) = self.layouts.remove(&former) {
                // Абсолютно тот же якорь, слот и размеры, даже если новое тело длиннее.
                self.layouts.insert(new_head, layout);
            }
        }
        self.older.remove(&former);
        if !tail.is_empty() {
            self.older.insert(new_head, tail);
        }
    }

    fn join_stack(&mut self, id: u32, key: &str) -> bool {
        let Some(head) = self.stack_head(key) else { return false; };
        if head == id { return true; }
        let slot = self.popups.iter().position(|&x| x == head).unwrap();
        let mut older = self.stack_ids(head);
        older.retain(|&x| x != id);
        self.replace_head(slot, id, older);
        true
    }
    /// есть уведомления, пришедшие после того, как историю смотрели
    pub fn unread(&self) -> bool {
        self.history
            .iter()
            .any(|n| self.seen.is_none_or(|s| n.born > s))
    }
    /// Новое уведомление идёт в текущий якорь. У замены те же слот и положение.
    fn show(&mut self, id: u32, layout: PopupLayout) {
        if self.popups.contains(&id) { return; }
        self.layouts.insert(id, layout);
        self.popups.insert(0, id);
        for l in &mut self.leaving {
            if l.layout.map_or(0, |p| p.lane) == layout.lane {
                l.slot += 1;
            }
        }
    }

    fn allocate_lane(&mut self, placement: Placement, nudge: i32) -> u32 {
        self.next_lane += 1;
        let id = self.next_lane;
        self.lanes.insert(id, Lane { placement, nudge });
        id
    }

    fn forget_unused_lanes(&mut self) {
        self.layouts.retain(|id, _| self.popups.contains(id));
        self.lanes.retain(|id, _| self.layouts.values().any(|p| p.lane == *id)
            || self.leaving.iter().any(|l| l.layout.is_some_and(|p| p.lane == *id)));
    }

    /// карточку — с экрана: распадается на своём месте (sync_notifs убирает дошедшие)
    #[cfg(test)]
    pub fn leave(&mut self, id: u32) {
        self.remove_many(&[id], false, true);
    }

    fn leave_slot(&mut self, id: u32, animate: bool) {
        let Some(index) = self.popups.iter().position(|x| *x == id) else { return };
        let layout = self.layouts.remove(&id);
        let lane = layout.map_or(0, |p| p.lane);
        let slot = self.popups[..index].iter().filter(|n|
            self.layouts.get(n).map_or(0, |p| p.lane) == lane).count();
        let count = self.member_count(id);
        self.popups.remove(index);
        self.older.remove(&id);
        if animate {
            if let Some(n) = self.get(id) {
                self.leaving.push(Leaving { note: n.clone(), count, at: Instant::now(), slot, layout });
            }
        }
    }
    pub fn resume(&mut self) {
        self.last = Some(Instant::now());
    }
}

/// поля карточки: слева — за полосой акцента, справа, сверху и снизу (снизу — полоса времени)
const IN_L: i32 = 16;
const IN_R: i32 = 12;
const IN_T: i32 = 10;
const IN_B: i32 = 14;
/// кнопки действий: высота, промежуток, поля подписи
const BTN_H: i32 = 22;
const BTN_GAP: i32 = 6;
const BTN_PAD: i32 = 12;

/// длинные подписи частых действий — короче, чтобы влезали в ряд
fn act_label(s: &str) -> &str {
    match s.trim().to_lowercase().as_str() {
        "пометить как прочитанное" | "отметить как прочитанное" | "mark as read" | "mark read" => {
            "Прочитано"
        }
        _ => s,
    }
}

/// кнопки по рядам: подписи шириной по тексту, ряд растянут на всю ширину;
/// не влезла — переносится, слишком длинная — одна на ряд (подпись обрежется)
fn act_rows(f: &mut font::Fonts, labels: &[&str], w: i32) -> Vec<Vec<i32>> {
    let mut rows: Vec<Vec<i32>> = vec![];
    let mut cur: Vec<i32> = vec![];
    let mut used = 0;
    for l in labels {
        let bw = (f.width(PX, l) + 2 * BTN_PAD).min(w);
        let need = if cur.is_empty() { bw } else { used + BTN_GAP + bw };
        if !cur.is_empty() && need > w {
            rows.push(std::mem::take(&mut cur));
            used = 0;
        }
        used = if cur.is_empty() { bw } else { used + BTN_GAP + bw };
        cur.push(bw);
    }
    if !cur.is_empty() {
        rows.push(cur);
    }
    // остаток ряда — поровну всем кнопкам, последней — что не поделилось
    for row in &mut rows {
        let n = row.len() as i32;
        let free = w - row.iter().sum::<i32>() - BTN_GAP * (n - 1);
        for b in row.iter_mut() {
            *b += free / n;
        }
        if let Some(b) = row.last_mut() {
            *b += free % n;
        }
    }
    rows
}

fn act_h(rows: usize) -> i32 {
    if rows == 0 {
        0
    } else {
        8 + rows as i32 * BTN_H + (rows as i32 - 1) * BTN_GAP
    }
}

fn act_labels(n: &Note) -> Vec<(&str, &str)> {
    n.actions
        .iter()
        .filter(|a| a.0 != "default")
        .map(|a| (a.0.as_str(), act_label(&a.1)))
        .collect()
}

// Для компактных режимов рендер получает отдельный срез: в нём нет summary, body,
// вложения, времени, действий и срочности. Аватар относится только к явно указанному имени.
struct Compact<'a> {
    app: &'a str,
    icon: &'a str,
    sender: Option<(&'a str, Option<&'a Img>)>,
}

fn compact(n: &Note, mode: Mode) -> Compact<'_> {
    Compact {
        app: &n.app,
        icon: &n.icon,
        sender: (mode == Mode::Sender)
            .then(|| n.sender.as_ref().map(|(name, avatar)| (name.as_str(), avatar.as_deref())))
            .flatten(),
    }
}

fn app_name(app: &str) -> &str {
    if app.is_empty() { "система" } else { app }
}

pub(crate) fn draw_app_icon(ui: &mut Ui, app: &str, icon: &str, x: i32, y: i32) {
    let name = if icon.is_empty() { app } else { icon };
    if let Some(img) = ui.ic.app_color(name, 16) {
        ui.cv.image(&img, x, y, 1.0);
    }
}

pub(crate) fn draw_compact(ui: &mut Ui, n: &Note, mode: Mode, r: R) {
    draw_compact_insets(ui, n, mode, r, 0);
}

pub(crate) fn draw_compact_insets(ui: &mut Ui, n: &Note, mode: Mode, r: R, right_inset: i32) {
    let view = compact(n, mode);
    draw_app_icon(ui, view.app, view.icon, r.x, r.y + 1);
    ui.text_in(PX, R::new(r.x + 22, r.y, (r.w - 22 - right_inset).max(0), 18), app_name(view.app), ui.t.text);
    if let Some((name, avatar)) = view.sender {
        draw_sender(ui, name, avatar, R::new(r.x, r.y + 20, r.w, 18));
    }
}

fn draw_compact_stack(ui: &mut Ui, n: &Note, mode: Mode, r: R, count: usize) {
    if count <= 1 {
        draw_compact(ui, n, mode, r);
        return;
    }
    // В компактном режиме только число и действие «открыть историю», без
    // скрытого времени, заголовка, картинки или действий приложения.
    let badge = format!("×{count}");
    let bw = ui.w(PX, &badge) + 12;
    draw_compact_insets(ui, n, mode, r, bw + 2);
    ui.button(R::new(r.right() - bw, r.y, bw, 18), &badge, "",
        Tone::Ghost, false, true, Act::NotifStackOpen(n.app_key.clone()));
}


pub(crate) fn draw_sender(ui: &mut Ui, name: &str, avatar: Option<&Img>, r: R) {
    if let Some(img) = avatar {
        ui.cv.image_smooth(img, R::new(r.x, r.y + 1, 16, 16), 1.0);
    }
    let indent = if avatar.is_some() { 22 } else { 0 };
    ui.text_in(PX, R::new(r.x + indent, r.y, r.w - indent, 18), name, ui.t.text);
}

pub(crate) fn compact_h(n: &Note, mode: Mode) -> i32 {
    if compact(n, mode).sender.is_some() { 38 } else { 18 }
}

fn card_dims(f: &mut font::Fonts, n: &Note, mode: Mode, images: bool) -> (i32, i32) {
    if mode.full() {
        return (W, card_h(f, n, images));
    }
    let v = compact(n, mode);
    let name_w = f.width(PX, app_name(v.app)) + 22;
    let sender_w = v.sender.map_or(0, |(name, img)| f.width(PX, name) + if img.is_some() { 22 } else { 0 });
    ((name_w.max(sender_w) + IN_L + IN_R).clamp(94, W), compact_h(n, mode) + IN_T + 8)
}

fn live_card_dims(f: &mut font::Fonts, n: &Note, mode: Mode, images: bool) -> (i32, i32) {
    let (w,h) = card_dims(f, n, mode, images);
    // Резервируем место для счётчика заранее, не растягивая слот на втором
    // уведомлении. Автопроба по-прежнему использует только card_dims.
    let extra = if mode.full() { 0 } else { f.width(PX, "×500") + 14 };
    ((w + extra).min(W), h)
}

/// высота карточки
fn card_h(ui_f: &mut font::Fonts, n: &Note, images: bool) -> i32 {
    let (iw, ih) = n.image.as_deref().filter(|_| images).map(img_size).unwrap_or((0, 0));
    let cw = W - IN_L - IN_R;
    let tw = cw - if iw > 0 { iw + 10 } else { 0 };
    let mut h = IN_T + 18 + 6 + if n.sender.is_some() { 20 } else { 0 };
    let mut body = ui_f.wrap_height(PX, &n.summary, tw, 2);
    if !n.body.is_empty() {
        body += 3 + ui_f.wrap_height(PX, &n.body, tw, 4);
    }
    h += body.max(ih);
    let labels: Vec<&str> = act_labels(n).iter().map(|a| a.1).collect();
    h += act_h(act_rows(ui_f, &labels, cw).len());
    h + IN_B
}

/// откуда въезжает карточка: (-1 слева, 1 справа, 0 — по центру; -1 сверху, 1 снизу)
pub(crate) fn side(pos: &str) -> (i32, i32) {
    let dx = if pos.ends_with("left") {
        -1
    } else if pos.ends_with("right") {
        1
    } else {
        0
    };
    (dx, if pos.starts_with("bottom") { 1 } else { -1 })
}

fn lane_pos(st: &State, lane: u32) -> &str {
    st.notifs.lanes.get(&lane).map_or(st.set.notif_pos.as_str(), |l| l.placement.pos.as_str())
}

/// Сетка от края из сохранённых слотов, включая распад. Длина текста или текущий режим
/// не используются для пересчёта существующих слотов после правки.
fn cards(st: &State, lane: u32) -> Vec<(&Note, Option<Instant>, Option<PopupLayout>, usize)> {
    let ns = &st.notifs;
    let mut v: Vec<_> = ns.popups.iter().filter_map(|id| {
        let p = ns.layouts.get(id).copied();
        if p.map_or(0, |p| p.lane) != lane { return None; }
        ns.get(*id).map(|n| (n, None, p, ns.member_count(*id)))
    }).collect();
    for l in ns.leaving.iter().rev().filter(|l| l.layout.map_or(0, |p| p.lane) == lane) {
        v.insert(l.slot.min(v.len()), (&l.note, Some(l.at), l.layout, l.count));
    }
    if side(lane_pos(st, lane)).1 > 0 { v.reverse(); }
    v
}

fn size(st: &State, f: &mut font::Fonts, lane: u32) -> (i32, i32) {
    let mut w = 1;
    let mut h = 0;
    for (n, _, p, _) in cards(st, lane) {
        let (cw, ch) = p.map_or_else(|| card_dims(f, n, Mode::get(&st.set), st.set.notif_images), |p| p.dims);
        w = w.max(cw);
        h += ch + 8;
    }
    (w + 2 * PAD + 4, (h - 8).max(1) + 2 * PAD + 4)
}

/// ввод — прямоугольник живых карточек (None — все уходят)
pub fn draw(ui: &mut Ui, st: &State, w: i32, _h: i32, lane: u32) -> Option<R> {
    let t = ui.t;
    let (dx, dy) = side(lane_pos(st, lane));
    let mut y = PAD;
    let mut slots = vec![];
    let setting = Mode::get(&st.set);
    for (n, gone, p, count) in cards(st, lane) {
        // Урезается немедленно даже давно пришедшая. При возврате к обычному старый
        // минимальный слот не расширяется и не начинает выдавать скрытый ранее контент.
        let mode = p.map_or(setting, |p| setting.min(p.mode));
        let (cw,ch) = p.map_or_else(|| card_dims(ui.f,n,mode,st.set.notif_images), |p| p.dims);
        // Старую карточку не двигаем даже на несколько пикселей: её рамка остаётся целой,
        // редукция сразу убирает содержимое. Размер нового режима показывает пробная.
        let x = match dx {
            -1 => PAD,
            1 => (w - PAD - 4 - cw).max(PAD),
            _ => ((w - 4 - cw) / 2).max(PAD),
        };
        let (k, fin) = match gone {
            Some(at) => crate::render::reveal_at(&st.set, at, true, DUR),
            None => crate::render::reveal_at(&st.set, p.map_or(n.born, |p| p.reveal), false, DUR),
        };
        slots.push((n, gone.is_some(), R::new(x, y, cw, ch), k, fin, mode, count));
        y += ch + 8;
    }
    // с промежутками: курсор, переходящий с карточки на карточку, не уходит с поверхности
    let live = slots
        .iter()
        .filter(|s| !s.1)
        .map(|s| s.2)
        .reduce(|a, b| {
            let x = a.x.min(b.x);
            R::new(x, a.y, a.right().max(b.right()) - x, b.bottom() - a.y)
        });
    // анимированные — первыми: въезжающая заходит на соседнюю, а распад стёр бы её пиксели
    slots.sort_by_key(|s| s.4);
    for (n, gone, r, k, fin, mode, count) in slots {
        if !fin {
            ui.anim = true;
        }
        // появление — как у панелей (проявление и всплытие), но со своего края и угла;
        // уход — распад на месте
        let off = if gone {
            0
        } else {
            ((1.0 - k) * PAD as f32).round() as i32
        };
        (ui.cv.ox, ui.cv.oy) = (dx * off, dy * off);
        ui.cv.opacity = (0.35 + 0.65 * k).min(1.0);
        let (z, b) = (ui.zones.len(), ui.cv.blur.len());
        let hov = !gone && ui.hover(r);
        ui.cv.pxbox(
            r,
            &BoxStyle::new(
                t.glass_panel(),
                if mode.full() && n.critical {
                    t.ember
                } else if hov {
                    t.red
                } else {
                    t.border
                },
            )
            .shadow(4),
        );
        let centered = dx == 0;
        stripe(ui, r, centered, if mode.full() && n.critical { t.ember } else { t.red });
        if (mode.full() || centered) && !gone && (!n.critical || !st.set.notif_critical_stay) && n.life > 0.0 {
            // остаток — по часам, а не по тику (100 мс): полоса идёт шагами по 2 px каждый кадр;
            // под курсором время стоит, и перерисовывать нечего
            let ticking = !(st.set.notif_hover_pause && st.notifs.hover);
            let left = n.left - if ticking { st.notifs.last.map_or(0.0, |l| l.elapsed().as_secs_f32()) } else { 0.0 };
            progress(ui, r, centered, left / n.life);
            if ticking {
                ui.anim = true;
            }
        }
        ui.zone(r, Act::NotifClick(n.id), Cur::Pointer);
        let body = R::new(r.x + IN_L, r.y + IN_T, r.w - IN_L - IN_R, r.h - IN_T - IN_B);
        ui.cv.push_clip(r);
        if mode.full() {
            draw_card(ui, n, body, true, st.set.notif_images, count);
        } else {
            draw_compact_stack(ui, n, mode, body, count);
        }
        ui.cv.pop_clip();
        if gone {
            ui.zones.truncate(z);
        }
        // размытие под карточкой — как у панелей: с трети проявления, при уходе гаснет там же
        if k < 0.35 {
            ui.cv.blur.truncate(b);
        }
        ui.cv
            .dissolve_rect(R::new(r.x, r.y, r.w + 4, r.h + 4), k, 2);
    }
    (ui.cv.ox, ui.cv.oy) = (0, 0);
    ui.cv.opacity = 1.0;
    live
}

fn stripe(ui: &mut Ui, r: R, centered: bool, color: crate::gfx::C) {
    let edge = if centered {
        R::new(r.x + 5, r.bottom() - 4, r.w - 9, 2)
    } else {
        R::new(r.x + 2, r.y + 2, 3, r.h - 4)
    };
    ui.cv.fill(edge, color);
}

fn progress(ui: &mut Ui, r: R, centered: bool, rest: f32) {
    let w = (((r.w - 9) as f32 * rest.clamp(0.0, 1.0)) / 2.0).round() as i32 * 2;
    let y = if centered { r.y + 3 } else { r.bottom() - 4 };
    ui.cv.fill(R::new(r.x + 5, y, w, 2), ui.t.red.fade(0.6));
}

pub(crate) fn draw_test(ui: &mut Ui, st: &State, w: i32, h: i32, now: Instant) {
    let Some(test) = st.notifs.test.as_ref().filter(|_| test_allowed(st)) else { return };
    let left = test.remaining(now);
    if left.is_zero() { return; }
    let mode = test.mode;
    let center = test.centered;
    let r = R::new(PAD, PAD, (w - PAD * 2 - 4).max(1), (h - PAD * 2 - 4).max(1));
    let fade = if st.animations() { (left.as_secs_f32() / TEST_FADE.as_secs_f32()).min(1.0) } else { 1.0 };
    if fade < 1.0 {
        ui.cv.opacity = fade;
    }
    ui.cv.pxbox(r, &BoxStyle::new(ui.t.glass_panel(), ui.t.border).shadow(4));
    stripe(ui, r, center, ui.t.red);
    if mode.full() || center {
        progress(ui, r, center, left.as_secs_f32() / TEST_LIFE.as_secs_f32());
    }
    let body = R::new(r.x + IN_L, r.y + IN_T, r.w - IN_L - IN_R, r.h - IN_T - IN_B);
    if mode.full() { draw_card(ui, &test.note, body, false, false, 1); }
    else { draw_compact(ui, &test.note, mode, body); }
    ui.cv.opacity = 1.0;
    // Кадры композитора нужны только для финального затухания, не для движения.
    ui.anim = st.animations() && left <= TEST_FADE;
}

fn test_allowed(st: &State) -> bool {
    st.settings_shown && st.stab == "notif" && !st.locked && !st.wm.casting
        && !st.flow_platform.quiet
}

fn preview_changed(st: &State, before: &SettingsStamp) -> bool {
    test_allowed(st) && *before != SettingsStamp::from(&st.set)
}

fn fits_lane(work: R, r: R) -> bool {
    r.x >= work.x - PAD && r.y >= work.y - PAD
        && r.right() <= work.right() + PAD && r.bottom() <= work.bottom() + PAD
}

/// В той же колонке пробуем ближайшее свободное место от выбранного края.
/// Границы считаются по целой ленте, включая её зазоры, тени и въезд.
fn nonoverlap(place: &Placement, work: R, dims: (i32,i32), occupied: &[(u32,R)]) -> Option<(i32,R)> {
    let (_,dy) = side(&place.pos);
    let mut pad = 0;
    for _ in 0..=occupied.len() {
        let q = place.rect(work,dims,pad);
        if !fits_lane(work,q) { return None; }
        let next = occupied.iter()
            .map(|&(_, r)| r.inset(-4))
            .filter(|r| !q.inter(r).empty())
            .map(|r| if dy > 0 { q.bottom() - r.y } else { r.bottom() - q.y })
            .max().unwrap_or(0);
        if next == 0 { return Some((pad,q)); }
        pad += next;
    }
    None
}

/// содержимое карточки (и в истории внутри календаря)
fn draw_card(ui: &mut Ui, n: &Note, r: R, close: bool, images: bool, count: usize) {
    let t = ui.t;
    draw_app_icon(ui, &n.app, &n.icon, r.x, r.y + 1);
    let x = r.x + 22;
    let app = app_name(&n.app);
    let badge = format!("×{count}");
    let badge_w = if count > 1 { ui.w(PX, &badge) + 35 } else { 0 };
    if count > 1 {
        ui.button(R::new(r.right() - badge_w - 22, r.y, badge_w, 18),
            &badge, "down", Tone::Ghost, false, true, Act::NotifStackOpen(n.app_key.clone()));
    }
    let right = r.right() - if close { badge_w + 24 } else { 0 };
    let time_w = ui.w(PX, &n.time);
    let aw = ui.text_in(
        PX,
        R::new(x, r.y, (right - x - time_w - 8).max(0).min(r.w / 2), 18),
        app,
        if n.critical { t.ember } else { t.red },
    );
    if x + aw + 8 + time_w <= right {
        ui.text_in(PX, R::new(x + aw + 8, r.y, time_w, 18), &n.time, t.text_faint);
    }
    if close {
        ui.button(
            R::new(r.right() - 18, r.y, 18, 18),
            "",
            "close",
            Tone::Ghost,
            false,
            true,
            if count > 1 { Act::NotifDismissStack(n.app_key.clone()) } else { Act::NotifDel(n.id) },
        );
    }
    let mut y = r.y + 24;
    if let Some((name, avatar)) = &n.sender {
        draw_sender(ui, name, avatar.as_deref(), R::new(r.x, y, r.w, 18));
        y += 20;
    }
    let content_top = y;
    let mut tx = r.x;
    let image = n.image.as_deref().filter(|_| images);
    let (iw, ih) = image.map(img_size).unwrap_or((0, 0));
    if let Some(img) = image {
        if (iw, ih) == (img.w, img.h) {
            ui.cv.image(img, r.x, y, 1.0);
        } else {
            ui.cv.image_scaled(img, R::new(r.x, y, iw, ih), 1.0);
        }
        tx += iw + 10;
    }
    let tw = r.right() - tx;
    y += ui.wrap(PX, R::new(tx, y, tw, 40), &n.summary, t.text, 2);
    if !n.body.is_empty() {
        y += 3;
        y += ui.wrap(PX, R::new(tx, y, tw, 80), &n.body, t.text, 4);
    }
    y = y.max(content_top + ih);
    let acts = act_labels(n);
    let labels: Vec<&str> = acts.iter().map(|a| a.1).collect();
    let rows = act_rows(ui.f, &labels, r.w);
    y += 8;
    let mut i = 0;
    for row in rows {
        let mut ax = r.x;
        for bw in row {
            let (k, label) = acts[i];
            i += 1;
            ui.button(
                R::new(ax, y, bw, BTN_H),
                label,
                "",
                Tone::Plain,
                false,
                true,
                Act::NotifAct(n.id, k.to_string()),
            );
            ax += bw + BTN_GAP;
        }
        y += BTN_H + BTN_GAP;
    }
}

pub fn switch_osd(st: &State, kind: &str) -> Option<(&'static str, &'static str, bool)> {
    match kind {
        "caps" => Some(("up", "Caps Lock", st.leds.caps)),
        "num" => Some(("calc", "Num Lock", st.leds.num)),
        "touchpad" => Some(("dev_tablet", "тачпад", st.touchpad_on)),
        _ => None,
    }
}

pub fn draw_osd(ui: &mut Ui, st: &State, w: i32, _h: i32) {
    let t = ui.t;
    let Some((kind, _)) = st.osd else { return };
    let fr = R::new(0, 0, w - 8, 56);
    ui.cv
        .pxbox(fr, &BoxStyle::new(t.glass_panel(), t.border).shadow(4));
    // шкала: значок, подпись, значение справа, полоса
    let gauge = |ui: &mut Ui, icon: &str, label: &str, val: &str, k: f32, off: bool| {
        ui.cv
            .icon(icon, 12, 11, 2, if off { t.text_faint } else { t.red });
        ui.text_in(PX, R::new(34, 8, 140, 20), label, t.text_dim);
        ui.text_right(
            PX,
            R::new(12, 8, fr.w - 24, 20),
            val,
            if off { t.text_faint } else { t.text },
        );
        ui.cv.gauge(
            R::new(12, 34, fr.w - 24, 10),
            20,
            if off { 0.0 } else { k.min(1.0) },
            if k > 1.0 { t.ember } else { t.red },
            t.surface_hi.lerp(t.border, 0.45),
            2,
        );
    };
    // вкл/выкл: значок в плашке и надпись
    let state = |ui: &mut Ui, icon: &str, label: &str, on: bool| {
        let b = R::new(10, 12, 44, 32);
        ui.cv.pxbox(
            b,
            &BoxStyle::new(
                if on { t.red } else { t.surface },
                if on { t.ember } else { t.border },
            )
            .bevel(true),
        );
        ui.cv.icon(
            icon,
            b.x + 15,
            b.y + 9,
            2,
            if on { t.on_accent } else { t.text_faint },
        );
        ui.text_in(PX, R::new(66, 10, fr.w - 76, 20), label, t.text);
        ui.text_in(
            PX,
            R::new(66, 30, fr.w - 76, 18),
            if on {
                "включён"
            } else {
                "выключен"
            },
            if on { t.red } else { t.text_faint },
        );
    };
    let pct = |v: f64| format!("{}%", (v * 100.0).round());
    if kind == "volume" {
        let a = &st.audio;
        gauge(
            ui,
            if a.muted { "mute" } else { "speaker" },
            "звук",
            &if a.muted {
                crate::i18n::tr("тишина").to_string()
            } else {
                pct(a.volume)
            },
            a.volume as f32,
            a.muted,
        );
    } else if kind == "mic" {
        let a = &st.audio;
        gauge(
            ui,
            "mic",
            "микрофон",
            &if a.mic_muted {
                crate::i18n::tr("выключен").to_string()
            } else {
                pct(a.mic)
            },
            a.mic as f32,
            a.mic_muted,
        );
    } else if kind == "bright" {
        let b = st.leds.screen_osd.or(st.leds.bright).unwrap_or(0.0);
        gauge(ui, "sun", "яркость", &pct(b as f64), b, false);
    } else if kind == "kbd" {
        let b = st.leds.kbd;
        gauge(ui, "dev_kbd", "подсветка", &pct(b as f64), b, false);
    } else if let Some((icon, label, on)) = switch_osd(st, kind) {
        state(ui, icon, label, on);
    } else {
        let b = R::new(10, 12, 44, 32);
        ui.cv.pxbox(b, &BoxStyle::new(t.red, t.ember).bevel(true));
        ui.text_center(font::PX24, b, &st.wm.kb_short(), t.on_accent);
        let name = st
            .wm
            .kb_names
            .get(st.wm.kb_idx)
            .cloned()
            .unwrap_or_default();
        ui.text_in(PX, R::new(66, 10, fr.w - 76, 20), &name, t.text);
        let mut x = 66;
        for i in 0..st.wm.kb_names.len() {
            let on = i == st.wm.kb_idx;
            ui.cv.fill(
                R::new(x, 36, if on { 16 } else { 8 }, 4),
                if on { t.red } else { t.border },
            );
            x += if on { 20 } else { 12 };
        }
    }
}

impl App {
    /// своё уведомление шелла (батарея, ошибки): в общий поток, как пришедшее по D-Bus
    pub fn toast_note(&mut self, summary: &str, body: &str) {
        let n = crate::dbus::Incoming {
            sender: None,
            id: 9_000_000 + (self.st.started.elapsed().as_millis() % 1_000_000) as u32,
            app_key: "internal:hikari".into(),
            app: "hikari".into(),
            icon: String::new(),
            summary: crate::i18n::tr(summary).into(),
            body: crate::i18n::tr(body).into(),
            actions: vec![],
            urgency: 1,
            image: None,
            timeout: -1,
        };
        self.on_notif(n);
    }

    pub fn on_notif(&mut self, n: Incoming) {
        self.plug_notify(&n.app, &n.summary, &n.body);
        let tm = local_now();
        let critical = n.urgency >= 2;
        // своё время программы — только если так выбрано, и не дольше минуты
        let own = (self.st.set.notif_app_timeout && n.timeout > 0)
            .then(|| (n.timeout as f32 / 1000.0).min(60.0));
        let life = own.unwrap_or(self.st.set.notif_timeout as f32);
        let mut note = Note {
            id: n.id,
            app_key: n.app_key,
            app: n.app,
            icon: n.icon,
            summary: n.summary,
            sender: n.sender.map(|(name, img)| (name, img.map(Rc::new))),
            body: n.body,
            actions: n.actions,
            critical,
            image: n.image.filter(|_| self.st.set.notif_images).map(Rc::new),
            born: Instant::now(),
            time: hikari_px::time::hm(&tm, false),
            life,
            left: life,
        };
        let id = note.id;
        if let Some(old) = self.st.notifs.get(id) {
            // D-Bus подтверждает того же владельца replaces_id. Обновление не
            // переносит приложение в другой видимый слот и не сбрасывает unread.
            note.born = old.born;
            note.app_key.clone_from(&old.app_key);
        }
        let key = note.app_key.clone();
        let history_only = self.st.set.notif_history_only.contains_key(&key);
        let show = !self.st.flow_platform.quiet
            && should_popup(history_only, self.quiet(), critical, self.st.locked);
        let mode = Mode::get(&self.st.set);
        let dims = live_card_dims(&mut self.res.fonts, &note, mode, self.st.set.notif_images);
        let reveal = note.born;
        let ns = &mut self.st.notifs;
        ns.leaving.retain(|l| l.note.id != id);
        ns.store(note, self.st.set.notif_history.clamp(10, 500) as usize);
        if show && !ns.join_stack(id, &key) {
            if let Some(lane) = self.choose_notif_lane(Placement::new(&self.st.set, self.focus_out()), dims) {
                let ns = &mut self.st.notifs;
                ns.show(id, PopupLayout { lane, dims, mode, reveal });
                // Лимит считается по видимым слотам. Лишняя стопка остаётся в истории.
                while ns.popups.len() > self.st.set.notif_max.clamp(1, 8) as usize {
                    let last = ns.popups[ns.popups.len() - 1];
                    ns.leave_slot(last, true);
                }
                ns.resume();
            }
        } else if history_only {
            ns.remove_many(&[id], false, false);
        }
        self.sync_notifs();
        self.dirty(&SKind::Bar);
        self.dirty(&SKind::Popup);
    }

    /// таймер: жизнь карточек; true — что-то истекло
    pub fn notif_tick(&mut self) -> bool {
        self.tick_notif_test(Instant::now());
        // распавшиеся — из ленты
        if !self.st.notifs.leaving.is_empty() {
            self.sync_notifs();
        }
        let ns = &mut self.st.notifs;
        if ns.popups.is_empty() {
            ns.last = None;
            return false;
        }
        let now = Instant::now();
        let dt = ns
            .last
            .map(|l| now.duration_since(l).as_secs_f32())
            .unwrap_or(0.0);
        ns.last = Some(now);
        let mut gone = vec![];
        // «наведено» — только пока курсор правда над карточками: карточка, пропавшая под курсором,
        // не присылает выхода, и таймер стоял бы у всех навсегда
        let over = self.ptr.is_some_and(|(id, x, y)| {
            self.surfs.get(&id).is_some_and(|s| matches!(s.kind, SKind::Notifs(_))
                && s.zones.iter().any(|z| matches!(z.act, Act::NotifClick(_)) && z.r.contains(x, y)))
        });
        let ns = &mut self.st.notifs;
        ns.hover = over;
        let (pause, stay) = (
            self.st.set.notif_hover_pause,
            self.st.set.notif_critical_stay,
        );
        if !(pause && ns.hover) {
            for id in ns.active_ids() {
                if let Some(n) = ns.history.iter_mut().find(|n| n.id == id) {
                    if n.critical && stay {
                        continue;
                    }
                    n.left -= dt;
                    if n.left <= 0.0 {
                        gone.push(id);
                    }
                }
            }
        }
        ns.remove_many(&gone, false, true);
        for id in &gone {
            crate::dbus::notif_closed(*id, 1);
        }
        self.dirty_where(|k| matches!(k, SKind::Notifs(_)));
        !gone.is_empty()
    }

    fn notif_work(&self, output: &str) -> R {
        let (w,h) = self.output_size(output);
        let (mut t, mut r, mut b, mut l) = self.bar_reserve(output);
        if self.st.set.dock_hide == "never" && self.find_on(&SKind::Dock, output).is_some() {
            let n = crate::dock::thick(&self.st) + self.st.set.dock_margin;
            match self.st.set.dock_side.as_str() {
                "left" => l = n,
                "right" => r = n,
                "top" => t += n,
                _ => b += n,
            }
        }
        R::new(l,t,(w-l-r).max(1),(h-t-b).max(1))
    }

    fn lane_bounds(&mut self, output: &str, work: R) -> Vec<(u32,R)> {
        let mut result = Vec::new();
        for (&lane, p) in &self.st.notifs.lanes {
            if p.placement.output != output { continue; }
            let desired = size(&self.st, &mut self.res.fonts, lane);
            // Меряем весь запрошенный рендер, в том числе длинные и распадающиеся
            // карточки. Старая конфигурация может быть больше — резервируем обе.
            let dims = self.find_on(&SKind::Notifs(lane), output).and_then(|id| self.surfs.get(&id))
                .map_or(desired, |s| (desired.0.max(s.w), desired.1.max(s.h)));
            result.push((lane, p.placement.rect(work, dims, p.nudge)));
        }
        result
    }

    fn choose_notif_lane(&mut self, placement: Placement, dims: (i32,i32)) -> Option<u32> {
        if placement.output.is_empty() { return None; }
        let work = self.notif_work(&placement.output);
        let others = self.lane_bounds(&placement.output, work);
        for (&id, lane) in &self.st.notifs.lanes {
            if lane.placement != placement { continue; }
            let cur = size(&self.st, &mut self.res.fonts, id);
            let next = (cur.0.max(dims.0 + PAD * 2 + 4), cur.1 + dims.1 + 8);
            let bounds = placement.rect(work, next, lane.nudge);
            if fits_lane(work,bounds) && others.iter().all(|&(i,r)| i == id || bounds.inter(&r).empty()) {
                return Some(id);
            }
        }
        let single = (dims.0 + PAD * 2 + 4, dims.1 + PAD * 2 + 4);
        let (nudge,_) = nonoverlap(&placement, work, single, &others)?;
        Some(self.st.notifs.allocate_lane(placement,nudge))
    }

    /// Другие всплывашки сохраняют привычный пересоздаваемый якорь.
    pub fn renew_notif(&mut self, kind: SKind) {
        for id in self.find(&kind) { self.destroy(id); }
    }

    pub fn sync_notifs(&mut self) {
        let close = self.st.animations() && self.st.set.anim_close && !self.st.locked;
        let (set, ns) = (&self.st.set, &mut self.st.notifs);
        ns.leaving.retain(|l| close && !crate::render::reveal_at(set, l.at, true, DUR).1);
        ns.forget_unused_lanes();
        let gone: Vec<_> = self.surfs.iter().filter_map(|(&sid,s)| match s.kind {
            SKind::Notifs(lane) if self.st.locked || !self.st.notifs.lanes.contains_key(&lane) => Some(sid),
            _ => None,
        }).collect();
        for id in gone { self.destroy(id); }
        if self.st.locked || self.st.notifs.lanes.is_empty() {
            self.st.notifs.hover = false;
            return;
        }

        // Ещё до нового коммита реальных карточек убираем пробу, если выросла лента и
        // новое зарезервированное место пересекло её текущий участок или движение.
        self.cancel_test_on_collision();
        let keys: Vec<u32> = self.st.notifs.lanes.keys().copied().collect();
        for lane in keys {
            let p = &self.st.notifs.lanes[&lane];
            let out = p.placement.output.clone();
            if self.output_obj(&out).is_none() {
                continue;
            }
            let (w,h) = size(&self.st, &mut self.res.fonts, lane);
            let kind = SKind::Notifs(lane);
            let request = format!("{w}x{h}");
            if let Some(id) = self.find_on(&kind, &out) {
                if let Some(s) = self.surfs.get_mut(&id) {
                    // configure асинхронный: не отправляем тот же запрос заново только
                    // потому, что s.w/s.h ещё старые (или сервер уже ограничил размер).
                    if s.anchor_side != request {
                        s.layer.set_size(w as u32,h as u32);
                        s.layer.commit();
                        s.anchor_side = request;
                    }
                    s.dirty = true;
                }
            } else {
                let (anchor, margin) = p.placement.shell(p.nudge);
                let id = self.mk(kind, &out, Layer::Overlay, "hikari-notif", anchor, (w,h), margin, 0, KeyboardInteractivity::None);
                if let Some(s) = self.surfs.get_mut(&id) { s.anchor_side = request; }
            }
        }
    }

    pub(crate) fn notif_edit_capture(&self, related: bool) -> Option<SettingsStamp> {
        (related && test_allowed(&self.st)).then(|| SettingsStamp::from(&self.st.set))
    }

    pub(crate) fn notif_edit_finished(&mut self, before: Option<SettingsStamp>) {
        let Some(before) = before else { return };
        if !preview_changed(&self.st, &before) { return; }
        // Сначала убрать прежний слой, даже если новый кадр ещё не настроен или
        // больше не помещается. Обработчик configure ищет точный живой LayerSurface:
        // callback от уничтоженного слоя не может поменять новую карточку.
        self.dismiss_notif_test();
        let output = self.focus_out();
        if output.is_empty() { return; }
        let work = self.notif_work(&output);
        let occupied = self.lane_bounds(&output, work);
        let Some(test) = TestPreview::plan(&self.st.set, &mut self.res.fonts, output, work,
            &occupied, Instant::now()) else { return };
        let q = test.rect;
        let id = self.mk(SKind::NotifSample, &test.output, Layer::Top, "hikari-notif-preview",
            Anchor::TOP | Anchor::LEFT, (q.w,q.h), (q.y,0,0,q.x), -1, KeyboardInteractivity::None);
        if let Some(s) = self.surfs.get_mut(&id) {
            s.pass_through(&self.compositor);
        }
        self.st.notifs.test = Some(test);
    }

    pub(crate) fn dismiss_notif_test(&mut self) {
        self.st.notifs.test = None;
        for id in self.find(&SKind::NotifSample) {
            self.destroy(id);
        }
    }

    fn cancel_test_on_collision(&mut self) {
        let Some(test) = &self.st.notifs.test else { return };
        let output = test.output.clone();
        let Some(configured) = self.find_on(&SKind::NotifSample,&output)
            .and_then(|i| self.surfs.get(&i)).map(|s| (s.w,s.h)) else {
            self.dismiss_notif_test();
            return;
        };
        let work = self.notif_work(&output);
        let occupied = self.lane_bounds(&output, work);
        if self.st.notifs.test.as_ref().is_some_and(|t| !t.fits(work,&occupied,Some(configured))) {
            self.dismiss_notif_test();
        }
    }

    fn tick_notif_test(&mut self, now: Instant) {
        if !self.st.notifs.has_test() {
            return;
        }
        if !test_allowed(&self.st) || self.st.notifs.expire_test(now) {
            self.dismiss_notif_test();
        } else {
            self.cancel_test_on_collision();
            self.dirty(&SKind::NotifSample);
        }
    }

    pub(crate) fn notif_clear(&mut self, key: Option<&str>) {
        let ids = self.st.notifs.history.iter()
            .filter(|n| key.is_none_or(|key| key == n.app_key))
            .map(|n| n.id).collect::<Vec<_>>();
        self.st.notifs.remove_many(&ids, true, true);
        for id in ids {
            crate::dbus::notif_closed(id, 2);
        }
        self.sync_notifs();
        self.resize_popup();
    }

    pub(crate) fn notif_dismiss_stack(&mut self, key: &str) {
        let ns = &mut self.st.notifs;
        let Some(head) = ns.stack_head(key) else { return; };
        let ids = ns.stack_ids(head);
        ns.remove_many(&ids, false, true);
        for id in ids {
            crate::dbus::notif_closed(id, 2);
        }
        self.sync_notifs();
    }

    pub(crate) fn notif_toggle_history_only(&mut self, key: &str) {
        if self.st.set.notif_history_only.remove(key).is_none() {
            if !can_mute(key) { return; }
            let Some(note) = self.st.notifs.history.iter().find(|n| n.app_key == key) else { return; };
            let name = if note.app.trim().is_empty() {
                key.strip_prefix("desktop:").unwrap_or(key)
            } else {
                note.app.as_str()
            };
            self.st.set.notif_history_only.insert(key.to_owned(), name.to_owned());
            self.notif_hide_muted();
        }
        self.st.notifs.menu_app = None;
        // Штатное сохранение настроек; ни звуки приложения, ни общие настройки темы не трогаем.
        self.dirty(&SKind::Settings);
        self.dirty(&SKind::Popup);
    }

    pub(crate) fn flow_quiet_enter(&mut self) {
        self.st.notifs.stash_live_for_flow();
        self.dismiss_notif_test();
        self.sync_notifs();
        if self.st.popup_is("cal") {
            self.close_popup_now();
        }
    }

    pub(crate) fn notif_hide_muted(&mut self) {
        let ns = &mut self.st.notifs;
        let muted = &self.st.set.notif_history_only;
        let hide = |n: &Note| muted.contains_key(&n.app_key);
        let ids: Vec<_> = ns.active_ids().into_iter()
            .filter(|&id| ns.get(id).is_some_and(hide)).collect();
        let before = ns.leaving.len();
        ns.leaving.retain(|l| !hide(&l.note));
        if !ids.is_empty() || ns.leaving.len() != before {
            ns.remove_many(&ids, false, false);
            self.sync_notifs();
        }
    }

    pub fn notif_click(&mut self, id: u32, default: bool) {
        if default && Mode::get(&self.st.set).full() {
            if let Some(n) = self.st.notifs.get(id) {
                if n.actions.iter().any(|a| a.0 == "default")
                    && !self.own_note_action(id, "default")
                {
                    crate::dbus::notif_action(id, "default");
                }
            }
        }
        self.st.notifs.remove(id, false);
        crate::dbus::notif_closed(id, 2);
        self.sync_notifs();
    }
}

/// места карточек уведомлений (notifPos) и OSD (osdPos) по кругу в настройках: значение, подпись
pub const POS: &[(&str, &str)] = &[
    ("top-right", "справа сверху"),
    ("top-left", "слева сверху"),
    ("top", "сверху по центру"),
    ("bottom-right", "справа снизу"),
    ("bottom-left", "слева снизу"),
    ("bottom", "снизу по центру"),
];
pub const OSD_POS: &[(&str, &str)] = &[
    ("bottom", "снизу по центру"),
    ("bottom-left", "слева снизу"),
    ("bottom-right", "справа снизу"),
    ("top", "сверху по центру"),
    ("top-left", "слева сверху"),
    ("top-right", "справа сверху"),
    ("center", "в центре экрана"),
];
/// на что OSD может отвечать: ключ, подпись в настройках
pub const OSD_KINDS: &[(&str, &str)] = &[
    ("volume", "громкость"),
    ("mic", "микрофон"),
    ("bright", "яркость"),
    ("kbd", "подсветка клавиш"),
    ("layout", "раскладка"),
    ("caps", "Caps Lock"),
    ("num", "Num Lock"),
    ("touchpad", "тачпад"),
];

impl App {
    /// Одновременные изменения показываем по очереди, выключенные пропускаем сразу.
    pub(crate) fn next_led_osd(&mut self) {
        while let Some(kind) = self.st.pending_leds.pop_front() {
            self.show_osd(kind);
            if self.st.osd.is_some_and(|(k, _)| k == kind)
                || matches!(&self.st.island.live, Some((crate::island::Live::Osd(k),_)) if *k == kind)
            {
                break;
            }
        }
    }

    /// OSD выбранных событий (osdKinds, osdPos)
    pub fn show_osd(&mut self, kind: &'static str) {
        if self.st.locked {
            return;
        }
        // громкость и яркость меняют в панели управления: она сама их показывает
        if matches!(kind, "volume" | "bright")
            && (self.ctl_holding() || self.st.popup_is("control"))
        {
            return;
        }
        // островок показывает это сам, раздвигаясь (свои события — island_events)
        if self.island_live(crate::island::Live::Osd(kind)) {
            return;
        }
        if !self.st.set.osd_kinds.iter().any(|k| k == kind) {
            return;
        }
        let fresh = self.st.osd.is_none();
        self.st.osd = Some((kind, Instant::now()));
        if fresh || self.find(&SKind::Osd).is_empty() {
            let out = self.focus_out();
            // osdPos: край и угол; отступ — от бара (или низа) по вертикали и от края экрана в углах
            let off = self.st.set.num("osd_offset");
            let pos = self.st.set.osd_pos.clone();
            let (bt, br, bb, bl) = self.bar_reserve(&out);
            let (top, bottom) = (bt + off, bb + off);
            // в углах — от края экрана, а у бокового бара — от него
            let side = off.max(12);
            let (left, right) = (bl + side, br + side);
            let (anchor, margin) = match pos.as_str() {
                "center" => (Anchor::empty(), (0, 0, 0, 0)),
                "top" => (Anchor::TOP, (top, 0, 0, 0)),
                "top-left" => (Anchor::TOP | Anchor::LEFT, (top, 0, 0, left)),
                "top-right" => (Anchor::TOP | Anchor::RIGHT, (top, right, 0, 0)),
                "bottom-left" => (Anchor::BOTTOM | Anchor::LEFT, (0, 0, bottom, left)),
                "bottom-right" => (Anchor::BOTTOM | Anchor::RIGHT, (0, right, bottom, 0)),
                _ => (Anchor::BOTTOM, (0, 0, bottom, 0)),
            };
            let id = self.mk(
                SKind::Osd,
                &out,
                Layer::Overlay,
                "hikari-osd",
                anchor,
                (308, 64 + 8),
                margin,
                -1,
                KeyboardInteractivity::None,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.pass_through(&self.compositor);
            }
        }
        self.dirty(&SKind::Osd);
    }
}

#[cfg(test)]
mod mode_tests {
    use super::*;
    use crate::{config::Settings, gfx::Canvas, wm::Wm};

    fn sample() -> Note {
        Note {
            id: 20,
            app_key: "desktop:fixture".into(),
            app: "fixture".into(),
            icon: "fixture".into(),
            sender: None,
            summary: "Unique ledger summary".into(),
            body: "Unique ledger body".into(),
            actions: vec![("default".into(),"Open".into()),("inline-reply".into(),"Reply SECRET".into())],
            critical: false,
            image: None,
            born: Instant::now() - std::time::Duration::from_secs(2),
            time: "16:42".into(),
            life: 0.0,
            left: 0.0,
        }
    }

    fn raster(st: &State, entry: u8) -> (Vec<u32>, Vec<Act>) {
        let mut f = font::Fonts::new();
        let mut icons = crate::icons::Icons::new("hicolor");
        let (w,h) = if entry != 0 { (420,240) } else { size(st, &mut f, 0) };
        let mut pixels = vec![st.t.bg.premul(); (w*h) as usize];
        let mut ui = Ui {
            cv: Canvas::new(&mut pixels,w,h), f: &mut f, ic: &mut icons,
            t: st.t, zones: vec![], ptr: None, down: false, anim: false, blink: false,
            tr: crate::i18n::tr,
        };
        match entry {
            1 => crate::popups::notif_cards(&mut ui, st, R::new(0,0,w,h), 0, 0, 0),
            2 => crate::island::notifs(&mut ui, st, R::new(0,0,w,h)),
            _ => { draw(&mut ui, st,w,h,0); }
        }
        let zones = ui.zones.into_iter().map(|z| z.act).collect();
        (pixels,zones)
    }

    #[test]
    fn hidden_inputs_cannot_change_pixels_or_add_reply_actions() {
        let mut base = State::new(Settings::default(),Wm::default());
        let mut changed = State::new(Settings::default(),Wm::default());
        let note = sample();
        let mut secret = note.clone();
        secret.summary = "Different sensitive subject".into();
        secret.body = "Different sensitive body".into();
        secret.time = "22:01".into();
        secret.image = Some(Rc::new(Img { w: 1, h: 1, px: vec![0xffff33cc] }));
        secret.actions = vec![("inline-reply".into(), "Private action".into())];
        base.notifs.history.push(note);
        changed.notifs.history.push(secret);
        base.notifs.popups.push(20);
        changed.notifs.popups.push(20);
        for mode in Mode::ALL {
            base.set.notif_mode = mode.id().into();
            changed.set.notif_mode = mode.id().into();
            for entry in [0,1,2] {
                let (p0, zones) = raster(&base,entry);
                let (p1, changes) = raster(&changed,entry);
                if mode.full() {
                    assert_ne!(p0,p1);
                } else {
                    assert_eq!(p0,p1,"{mode:?} entry={entry}");
                    assert_eq!(zones,changes);
                    assert!(!zones.iter().any(|z| matches!(z,Act::NotifAct(..) | Act::ReplySend)));
                }
            }
        }
        let redacted = compact(&changed.notifs.history[0], Mode::Sender);
        assert!(redacted.sender.is_none(),"summary must not serve as a sender");
        assert_eq!(changed.notifs.history[0].summary,"Different sensitive subject");
    }

    fn stack_note(id: u32, key: &str) -> Note {
        let mut n = sample();
        n.id = id;
        n.app_key = key.into();
        n
    }

    #[test]
    fn stack_replaces_content_without_moving_old_or_other_lane_and_keeps_each_timer() {
        let mut st = State::new(Settings::default(), Wm::default());
        let a = st.notifs.allocate_lane(Placement::new(&st.set, "A".into()),0);
        let b = st.notifs.allocate_lane(Placement::new(&st.set, "B".into()),18);
        let n = stack_note(1,"desktop:Chat");
        let reveal = n.born;
        st.notifs.store(n, 50);
        st.notifs.show(1, PopupLayout { lane:a, dims:(370,82), mode:Mode::Normal, reveal });
        st.notifs.store(stack_note(2,"desktop:Mail"), 50);
        st.notifs.show(2, PopupLayout { lane:b, dims:(230,42), mode:Mode::Minimal, reveal });
        let mut f = font::Fonts::new();
        let geometry = (size(&st,&mut f,a),size(&st,&mut f,b));
        let mut latest = stack_note(3,"desktop:Chat");
        latest.born = Instant::now();
        latest.body = "Намного длиннее старого содержимого. ".repeat(20);
        latest.left = 4.0;
        st.notifs.store(latest, 50);
        assert!(st.notifs.join_stack(3,"desktop:Chat"));
        assert_eq!(st.notifs.popups,[2,3], "same index, same other head");
        assert_eq!(st.notifs.active_ids(),[2,3,1]);
        assert_eq!(st.notifs.layouts[&3].reveal,reveal, "no re-entry animation");
        assert_eq!(st.notifs.layouts[&3].lane,a);
        assert_eq!(st.notifs.layouts[&2].lane,b);
        assert_eq!(geometry,(size(&st,&mut f,a),size(&st,&mut f,b)));
        assert_eq!(st.notifs.get(3).unwrap().left,4.0);
        assert_eq!(st.notifs.get(1).unwrap().left,0.0);
        st.notifs.leave(3);
        assert_eq!(st.notifs.popups,[2,1], "the surviving member takes over exactly the same slot");
        assert!(st.notifs.leaving.is_empty());
        assert_eq!(geometry,(size(&st,&mut f,a),size(&st,&mut f,b)));
        st.notifs.remove_many(&[1,3],true,true);
        assert_eq!(st.notifs.popups,[2]);
        assert_eq!(st.notifs.history_rows()[0].0.id,2);
        assert_eq!(st.notifs.leaving[0].layout.unwrap().lane,a);
    }

    #[test]
    fn collapsed_stack_badge_has_a_real_zone_without_leaking_compact_content() {
        let key = "desktop:Chat";
        let snapshot = |mode: Mode, sensitive: bool| {
            let mut st = State::new(Settings::default(), Wm::default());
            st.set.notif_mode = mode.id().into();
            let first = stack_note(1,key);
            let mut f = font::Fonts::new();
            let dims = live_card_dims(&mut f, &first, mode, true);
            let reveal = first.born;
            st.notifs.store(first,50);
            st.notifs.show(1, PopupLayout { lane:0, dims, mode, reveal });
            let mut second = stack_note(2,key);
            if sensitive {
                second.summary = "Different sensitive subject".into();
                second.body = "Different private body".into();
                second.time = "22:01".into();
                second.actions = vec![("inline-reply".into(),"Not to be shown".into())];
                second.image = Some(Rc::new(Img { w: 1, h: 1, px: vec![0xffff33cc] }));
            }
            st.notifs.store(second,50);
            assert!(st.notifs.join_stack(2,key));
            [raster(&st,0),raster(&st,1)]
        };
        for mode in Mode::ALL {
            let frames = snapshot(mode,false);
            let changed = snapshot(mode,true);
            for (i, ((pixels,zones), (other,other_zones))) in frames.iter().zip(&changed).enumerate() {
                assert!(zones.contains(&Act::NotifStackOpen(key.into())), "{mode:?} entry={i}");
                if !mode.full() {
                    assert_eq!(pixels,other);
                    assert_eq!(zones,other_zones);
                    assert!(!zones.iter().any(|a| matches!(a, Act::NotifAct(..) | Act::ReplySend)));
                }
            }
        }
        assert!(!should_popup(true,false,true,false));
        assert!(should_popup(false,true,true,false));
    }

    #[test]
    fn desktop_key_not_display_name_controls_grouping_and_muting() {
        let mut ns = Notifs::default();
        let a = app_key(Some("org.example.Chat.desktop"),"Same",":1.1",1);
        let b = app_key(Some("org.example.Mail"),"Same",":1.2",2);
        assert_ne!(a,b);
        assert_eq!(a,app_key(Some("org.example.Chat"),"Other name",":1.3",3));
        assert!(!can_mute(&app_key(None,"",":1.4",4)));
        for (i, k) in [(1,&a),(2,&b),(3,&a)] {
            ns.store(stack_note(i,k),50);
        }
        let rows = |ns: &Notifs| ns.history_rows().iter().map(|(n,c)| (n.id,*c)).collect::<Vec<_>>();
        assert_eq!(rows(&ns),[(3,Some(2)),(2,Some(1))]);
        ns.expanded.insert(a);
        assert_eq!(rows(&ns),[(3,Some(2)),(1,None),(2,Some(1))]);
    }

    #[test]
    fn sender_is_used_only_when_explicit_and_never_uses_attachment_as_avatar() {
        let mut n = sample();
        let img = Rc::new(Img { w: 1, h: 1, px: vec![0xffcc7733] });
        n.image = Some(img.clone());
        assert!(compact(&n,Mode::Sender).sender.is_none());
        n.sender = Some(("Actual sender".into(),None));
        assert!(compact(&n,Mode::Minimal).sender.is_none());
        assert_eq!(compact(&n,Mode::Sender).sender.unwrap().0,"Actual sender");
        assert!(compact(&n,Mode::Sender).sender.unwrap().1.is_none());
        n.sender = Some(("Actual sender".into(),Some(img)));
        assert!(compact(&n,Mode::Sender).sender.unwrap().1.is_some());
    }

    #[test]
    fn test_replaces_itself_and_does_not_touch_real_queue_history_or_unread() {
        let mut st = State::new(Settings::default(),Wm::default());
        let now = Instant::now();
        st.notifs.history.push(sample());
        st.notifs.popups.push(20);
        st.notifs.seen = Some(now);
        st.set.notif_max = 1;
        let old_raster = raster(&st,0);
        let ms = |n| Duration::from_millis(n);
        let mut f = font::Fonts::new();
        let work = R::new(0,0,1280,720);
        st.notifs.test = TestPreview::plan(&st.set,&mut f,"QA".into(),work,&[],now);
        let first = st.notifs.test.as_ref().unwrap();
        assert_eq!(first.until,now+TEST_LIFE);
        st.set.notif_pos = "bottom-left".into();
        st.notifs.test = TestPreview::plan(&st.set,&mut f,"QA".into(),work,&[],now+ms(150));
        let next = st.notifs.test.as_ref().unwrap();
        let (w,h) = (next.rect.w,next.rect.h);
        let expected = Placement::new(&st.set,"QA".into()).rect(work,(w,h),0);
        assert_eq!((next.rect.x,next.rect.y),(expected.x,expected.y));
        assert_eq!(next.note.born,now+ms(150));
        assert_eq!(cards(&st,0).len(), 1);
        assert_eq!(old_raster, raster(&st,0), "independent sample cannot alter real pixels or zones");
        assert_eq!(st.notifs.history.len(),1);
        assert!(!st.notifs.unread());
        assert_eq!(st.notifs.popups,[20]);
        assert!(!st.notifs.expire_test(now + ms(2149)));
        assert!(st.notifs.expire_test(now + ms(2150)));
        assert_eq!(st.notifs.popups,[20]);
        assert!(!st.notifs.has_test());
        assert_eq!(st.notifs.history[0].summary,"Unique ledger summary");
    }

    #[test]
    fn test_detects_actual_notif_edits_only_on_the_visible_tab() {
        let mut st = State::new(Settings::default(), Wm::default());
        assert!(!test_allowed(&st));
        st.settings_shown = true;
        assert!(!test_allowed(&st));
        st.stab = "notif";
        assert!(test_allowed(&st));
        let base = SettingsStamp::from(&st.set);
        let now = Instant::now();
        let mut f = font::Fonts::new();
        let work = R::new(0,0,1280,720);
        st.notifs.test = TestPreview::plan(&st.set,&mut f,"QA".into(),work,&[],now);
        let orig = st.notifs.test.as_ref().unwrap().rect;
        for _ in 0..50 {
            st.set.notif_pos = st.set.notif_pos.clone();
            st.set.notif_mode = Mode::get(&st.set).id().into();
            assert!(!preview_changed(&st,&base));
        }
        let active = st.notifs.test.as_ref().unwrap();
        assert_eq!((active.rect.x,active.rect.y),(orig.x,orig.y));
        assert_eq!(active.note.born,now);
        assert_eq!(active.until,now+TEST_LIFE);
        let same_tick = st.set.notif_timeout as f32 + 0.1;
        crate::prefs::settings_set_f32(&mut st.set, "notif_timeout", same_tick);
        assert!(base == SettingsStamp::from(&st.set));
        st.set.notif_timeout += 1;
        assert!(base != SettingsStamp::from(&st.set));
        st.set.notif_timeout -= 1;
        st.set.icon_style = "rounded".into();
        assert!(base == SettingsStamp::from(&st.set));
        st.locked = true;
        assert!(!test_allowed(&st));
        st.locked = false;
        st.wm.casting = true;
        assert!(!test_allowed(&st));
    }

    #[test]
    fn centered_stripes_and_timer_stay_on_opposite_edges_in_all_modes() {
        let mut st = State::new(Settings::default(), Wm::default());
        let now = Instant::now();
        let mut n = sample();
        n.life = 7.0;
        n.left = 3.5;
        st.notifs.history.push(n);
        st.notifs.popups.push(20);
        for pos in POSITIONS {
            for mode in Mode::ALL {
                st.set.notif_pos = pos.to_string();
                st.set.notif_mode = mode.id().to_string();
                let mut f = font::Fonts::new();
                let (w,h) = size(&st, &mut f, 0);
                let (frame,_) = raster(&st,0);
                let rgba = st.t.red.premul();
                let px = |x,y| frame[(y*w+x) as usize];
                let centered = side(pos).0 == 0;
                let x = PAD;
                let y = PAD;
                let center_strip = px(x+5,h-PAD-8);
                let side_strip = px(x+2,y+2);
                assert_eq!(center_strip == rgba, centered, "{pos} {mode:?}");
                assert_eq!(side_strip == rgba, !centered, "{pos} {mode:?}");
                if centered {
                    st.notifs.history[0].left = 0.0;
                    let off = raster(&st,0).0;
                    assert_ne!(frame[((y+3)*w+(x+5)) as usize],off[((y+3)*w+(x+5)) as usize]);
                    st.notifs.history[0].left = 3.5;
                }
                let screen = (1920,1080);
                let q = Placement::new(&st.set, "QA".into()).rect(R::new(0,30,screen.0,screen.1-80),(w,h),0);
                let (x,y) = (q.x,q.y);
                assert_eq!(x == (screen.0-w)/2, centered);
                assert_eq!(y > screen.1/2, side(pos).1 > 0);
            }
        }
        // Elapsed zero still produces a separate, non-interactive canvas.
        let mut f = font::Fonts::new();
        let n = fake_note(now);
        let (w,h) = card_dims(&mut f, &n, Mode::Normal, false);
        let (w,h) = (w + 2 * PAD + 4, h + 2 * PAD + 4);
        st.settings_shown = true;
        st.stab = "notif";
        st.notifs.test = TestPreview::plan(&st.set,&mut f,"QA".into(),R::new(0,0,1280,720),&[],now);
        let mut pixels = vec![0; (w*h) as usize];
        let mut icons = crate::icons::Icons::new("hicolor");
        let mut ui = Ui { cv: Canvas::new(&mut pixels,w,h), f: &mut f, ic: &mut icons,
            t: st.t, zones: vec![], ptr: None, down: false, anim:false, blink:false, tr: crate::i18n::tr };
        draw_test(&mut ui, &st, w, h, now);
        assert!(ui.zones.is_empty());
        assert!(!ui.anim, "stationary test draw must not request compositor callbacks");
    }

    fn realistic_bottom_stack(st: &mut State) -> u32 {
        st.set.notif_pos = "bottom-right".into();
        let placement = Placement::new(&st.set,"QA".into());
        let lane = st.notifs.allocate_lane(placement,0);
        let mut f = font::Fonts::with("Inter");
        for (i, app) in ["notify-send", "ChatGPT", "notify-send"].into_iter().enumerate() {
            let mut n = sample();
            n.id += i as u32;
            n.app = app.into();
            if i == 1 { n.body = "Long notification body, wrapping across several lines. ".repeat(7); }
            let dims = card_dims(&mut f, &n, Mode::Normal, true);
            st.notifs.show(n.id, PopupLayout { lane, dims, mode:Mode::Normal, reveal: n.born });
            st.notifs.history.push(n);
        }
        lane
    }

    #[test]
    fn flow_stashes_visible_notifications_without_replaying_or_erasing_history() {
        let mut st = State::new(Settings::default(), Wm::default());
        let lane = realistic_bottom_stack(&mut st);
        let ids: Vec<_> = st.notifs.history.iter().map(|n| n.id).collect();
        assert_eq!(st.notifs.active_ids().len(), 3);
        assert!(st.notifs.lanes.contains_key(&lane));
        st.notifs.stash_live_for_flow();
        assert!(st.notifs.active_ids().is_empty());
        assert!(st.notifs.leaving.is_empty() && st.notifs.lanes.is_empty());
        assert_eq!(st.notifs.history.iter().map(|n| n.id).collect::<Vec<_>>(), ids);
        st.notifs.stash_live_for_flow(); // repeated signals neither revive nor duplicate cards
        assert!(st.notifs.active_ids().is_empty());
        assert_eq!(st.notifs.history.len(), 3);
    }

    #[test]
    fn mode_and_position_edits_do_not_resize_or_reanchor_existing_stack() {
        let mut st = State::new(Settings::default(), Wm::default());
        let lane = realistic_bottom_stack(&mut st);
        let mut fonts = font::Fonts::with("Inter");
        let work = R::new(0,32,1280,688);
        let (w,h) = size(&st,&mut fonts,lane);
        let initial = st.notifs.lanes[&lane].placement.rect(work,(w,h),0);
        // Старый расчёт в центре экрана, так же, как при смене настроек, читал текущий режим
        // и заново мерил все три карточки. Длинная средняя особенно сильно двигала соседей.
        let old_compact_height: i32 = st.notifs.history.iter().map(|n|card_dims(&mut fonts,n,Mode::Minimal,true).1+8).sum::<i32>()
            + PAD*2+4-8;
        assert!(h > old_compact_height + 50, "fixture reproduces old relayout");
        let hit_geometry = |st: &State| {
            let mut px = vec![0; (w*h) as usize];
            let mut f = font::Fonts::with("Inter");
            let mut icons = crate::icons::Icons::new("hicolor");
            let mut ui = Ui { cv:Canvas::new(&mut px,w,h),f:&mut f,ic:&mut icons,t:st.t,
                zones:vec![],ptr:None,down:false,anim:false,blink:false,tr:crate::i18n::tr };
            draw(&mut ui,st,w,h,lane);
            let rects: Vec<_> = ui.zones.iter().filter_map(|z| match z.act {
                Act::NotifClick(id) => Some((id,z.r.x,z.r.y,z.r.w,z.r.h)),
                _ => None,
            }).collect();
            let acts: Vec<_> = ui.zones.into_iter().map(|z| z.act).collect();
            (rects,acts)
        };
        let (rects,_) = hit_geometry(&st);
        st.set.notif_mode = "minimal".into();
        st.set.notif_pos = "top".into();
        st.set.notif_offset += 46;
        st.set.notif_offset_x += 32;
        let frozen = size(&st,&mut fonts,lane);
        assert_eq!(frozen,(w,h));
        let p = &st.notifs.lanes[&lane].placement;
        let after = p.rect(work,frozen,0);
        assert_eq!((after.x,after.y,after.w,after.h),(initial.x,initial.y,initial.w,initial.h));
        assert_eq!(p.pos,"bottom-right");
        let (after_zones, acts) = hit_geometry(&st);
        assert_eq!(rects,after_zones,"the real hit rectangles cannot move or resize");
        assert!(!acts.iter().any(|a| matches!(a,Act::NotifAct(..)| Act::ReplySend)));
        let new = st.notifs.allocate_lane(Placement::new(&st.set,"QA".into()),0);
        let mut n = sample();
        n.id = 42;
        let small = card_dims(&mut fonts,&n,Mode::Minimal,true);
        st.notifs.show(n.id, PopupLayout { lane:new, dims:small, mode:Mode::Minimal, reveal: n.born });
        st.notifs.history.push(n);
        assert_eq!(lane_pos(&st,new),"top");
        assert_eq!(cards(&st,lane).len(),3);
        assert_eq!(cards(&st,new).len(),1);
    }

    #[test]
    fn sample_is_created_outside_the_entire_real_stack_or_omitted() {
        let mut st = State::new(Settings::default(),Wm::default());
        let lane = realistic_bottom_stack(&mut st);
        let mut f = font::Fonts::with("Inter");
        let work = R::new(0,32,1280,688);
        let real = st.notifs.lanes[&lane].placement.rect(work,size(&st,&mut f,lane),0);
        let current = Placement::new(&st.set,"QA".into());
        let dims = (398,112);
        let legacy = current.rect(work,dims,0);
        assert!(!legacy.inter(&real).empty(),"fixture shows old overlap at same edge");
        let occupied = [(lane,real)];
        let (_, chosen) = nonoverlap(&current,work,dims,&occupied).unwrap();
        assert!(chosen.bottom() <= real.y - 4);
        let preview = TestPreview::plan(&st.set,&mut f,"QA".into(),work,&occupied,Instant::now()).unwrap();
        assert!(preview.rect.bottom() <= real.y - 4);
        assert!(preview.fits(work,&occupied,None));
        assert!(!preview.fits(work,&occupied,Some((preview.rect.w,preview.rect.h + 250))),
            "a stale or enlarged buffer must leave rather than overlap");
        let too_full = [(lane,R::new(real.x,work.y,real.w,work.h))];
        assert!(nonoverlap(&current,work,dims,&too_full).is_none());
        assert!(TestPreview::plan(&st.set,&mut f,"QA".into(),work,&too_full,Instant::now()).is_none());
    }

    #[test]
    fn native_overlap_regression_fixture() {
        let Some(dir) = std::env::var_os("HIKARI_NOTIF_NATIVE_QA") else { return };
        let mut settings = Settings::default();
        settings.accent="#77cabe".into();
        let mut st = State::new(settings,Wm::default());
        st.stab = "notif";
        st.settings_shown = true;
        let lane = realistic_bottom_stack(&mut st);
        let work = R::new(0,0,630,760);
        let (w,h)=(work.w,work.h);
        let now=Instant::now();
        let mut px = vec![st.t.bg.premul(); (w*h) as usize];
        let mut f=font::Fonts::with("Inter");
        let mut icons=crate::icons::Icons::new("hicolor");
        let dims = size(&st,&mut f,lane);
        let p = &st.notifs.lanes[&lane].placement;
        let occupied = p.rect(work,dims,0);
        let test = TestPreview::plan(&st.set,&mut f,"QA".into(),work,&[(lane,occupied)],now).unwrap();
        let q = test.rect;
        let test_dims = (q.w,q.h);
        st.notifs.test = Some(test);
        let mut ui=Ui {cv:Canvas::new(&mut px,w,h),f:&mut f,ic:&mut icons,t:st.t,zones:vec![],ptr:None,down:false,
            anim:false,blink:false,tr:crate::i18n::tr};
        ui.cv.ox=q.x; ui.cv.oy=q.y;
        draw_test(&mut ui,&st,test_dims.0,test_dims.1,now+Duration::from_secs(1));
        let mut rpx = vec![0; (dims.0*dims.1) as usize];
        let mut rui=Ui {cv:Canvas::new(&mut rpx,dims.0,dims.1),f:&mut f,ic:&mut icons,t:st.t,zones:vec![],ptr:None,
            down:false,anim:false,blink:false,tr:crate::i18n::tr};
        draw(&mut rui,&st,dims.0,dims.1,lane);
        for y in 0..dims.1 {
            for x in 0..dims.0 {
                let col = rpx[(y*dims.0+x) as usize];
                let (tx,ty) = (occupied.x+x,occupied.y+y);
                if col >> 24 != 0 && (0..w).contains(&tx) && (0..h).contains(&ty) {
                    px[(ty*w+tx) as usize] = col;
                }
            }
        }
        let out = image::RgbaImage::from_fn(w as u32,h as u32,|x,y| {
            let p = px[(y*w as u32+x) as usize];
            image::Rgba([(p >> 16) as u8,(p >> 8) as u8,p as u8,255])
        });
        out.save(std::path::PathBuf::from(dir).join("native-notifications-no-overlap.png")).unwrap();
    }

    #[test]
    fn rapid_toggle_burst_only_draws_fresh_samples_at_their_final_targets() {
        let mut st=State::new(Settings::default(),Wm::default());
        let lane=realistic_bottom_stack(&mut st);
        st.stab="notif";
        st.settings_shown=true;
        let work=R::new(0,0,900,760);
        let now=Instant::now();
        st.notifs.seen=Some(now);
        let mut f=font::Fonts::with("Inter");
        let real_size=size(&st,&mut f,lane);
        let real=st.notifs.lanes[&lane].placement.rect(work,real_size,0);
        let baseline_ids=st.notifs.popups.clone();
        let occupied=[(lane,real)];
        let mut stamps=0;
        let draw=|st: &State, sample: &TestPreview, frame: Instant| {
            let r=sample.rect;
            let mut px=vec![0; (r.w*r.h) as usize];
            let mut fonts=font::Fonts::with("Inter");
            let mut icons=crate::icons::Icons::new("hicolor");
            let mut ui=Ui {cv:Canvas::new(&mut px,r.w,r.h),f:&mut fonts,ic:&mut icons,t:st.t,
                zones:vec![],ptr:None,down:false,anim:false,blink:false,tr:crate::i18n::tr};
            draw_test(&mut ui,st,r.w,r.h,frame);
            assert!(ui.zones.is_empty());
            drop(ui);
            let mut span=None::<(i32,i32,i32,i32)>;
            for (i,p) in px.into_iter().enumerate().filter(|(_,p)| p>>24 != 0) {
                let (x,y)=(i as i32%r.w+r.x,i as i32/r.w+r.y);
                span=Some(span.map_or((x,y,x,y),|(l,t,d,b)|(l.min(x),t.min(y),d.max(x),b.max(y))));
                assert!(p!=0);
            }
            span
        };
        // 36 фактических изменений с паузой 12 мс: каждое создаёт ровно одну пробу в
        // конечном месте. Чередуем также флажок, который использует та же ветка клика.
        for _ in 0..2 {
            for mode in Mode::ALL {
                for pos in POSITIONS {
                    let before=SettingsStamp::from(&st.set);
                    st.set.notif_pos=pos.to_owned();
                    st.set.notif_mode=mode.id().into();
                    if stamps%4 == 0 { toggle_images(&mut st.set); }
                    assert!(preview_changed(&st,&before));
                    stamps+=1;
                    let at=now+Duration::from_millis(stamps*12);
                    st.notifs.test=None;
                    let candidate=TestPreview::plan(&st.set,&mut f,"QA".into(),work,&occupied,at).unwrap();
                    let expected=nonoverlap(&Placement::new(&st.set,"QA".into()),work,(candidate.rect.w,candidate.rect.h),&occupied).unwrap().1;
                    assert_eq!((candidate.rect.x,candidate.rect.y),(expected.x,expected.y));
                    assert_eq!(candidate.mode,mode);
                    assert_eq!(candidate.note.born,at);
                    assert_eq!(candidate.until,at+TEST_LIFE);
                    assert!(candidate.fits(work,&occupied,None));
                    st.notifs.test=Some(candidate);
                    let active=st.notifs.test.as_ref().unwrap();
                    let first=draw(&st,active,at).unwrap();
                    for t in [12,95,190,500,1300] {
                        assert_eq!(draw(&st,active,at+Duration::from_millis(t)),Some(first),
                            "draw unexpectedly moved between frames at {pos} {mode:?}");
                    }
                    assert_eq!(draw(&st,active,at+TEST_LIFE),None,"no frame at expiry");
                    let repeat=SettingsStamp::from(&st.set);
                    st.set.notif_pos=pos.to_owned();
                    assert!(!preview_changed(&st,&repeat));
                    assert_eq!(st.notifs.popups,baseline_ids);
                    assert_eq!(size(&st,&mut f,lane),real_size);
                    assert!(!st.notifs.unread());
                }
            }
        }
        assert_eq!(stamps,36);
        let expires=st.notifs.test.as_ref().unwrap().until;
        assert!(!st.notifs.expire_test(expires-Duration::from_millis(1)));
        assert!(st.notifs.expire_test(expires));
        assert!(!st.notifs.has_test());
        assert_eq!(st.notifs.history.len(),3);
    }

    #[test]
    fn native_sample_capture_fixture() {
        let Some(dir) = std::env::var_os("HIKARI_NOTIF_NATIVE_QA") else { return };
        let dir = std::path::Path::new(&dir);
        let mut cnf = Settings::default();
        cnf.accent = "#77cabe".into();
        cnf.notif_pos = "top".into();
        cnf.notif_mode = Mode::Minimal.id().into();
        let mut st = State::new(cnf, Wm::default());
        st.settings_shown = true;
        st.stab = "notif";
        let now = Instant::now();
        let mut f = font::Fonts::with("Inter");
        let test = TestPreview::plan(&st.set,&mut f,"QA".into(),R::new(0,0,1280,720),&[],now).unwrap();
        let (w,h) = (test.rect.w,test.rect.h);
        st.notifs.test = Some(test);
        let mut pixels = vec![st.t.bg.premul(); (w*h) as usize];
        let mut icons = crate::icons::Icons::new("hicolor");
        let mut ui = Ui { cv: Canvas::new(&mut pixels,w,h), f: &mut f, ic: &mut icons,
            t: st.t, zones: vec![], ptr: None, down: false, anim:false, blink:false, tr: crate::i18n::tr };
        draw_test(&mut ui, &st, w, h, now + Duration::from_secs(1));
        let out = image::RgbaImage::from_fn(w as u32,h as u32,|x,y| {
            let p = pixels[y as usize * w as usize + x as usize];
            image::Rgba([(p >> 16) as u8,(p >> 8) as u8,p as u8,255])
        });
        out.save(dir.join("native-centered-sample.png")).unwrap();
    }
}
