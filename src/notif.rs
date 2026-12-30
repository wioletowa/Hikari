// Уведомления: карточки лентой у своего края (notifPos), новые — ближе к краю: въезжают с его
// стороны, уходят пиксельным распадом, как закрываются панели. ЛКМ — действие по
// умолчанию, × — убрать, наведение — не гаснет, срочные висят. Все — в истории (календарь).
// Тут же всплывашка громкости и раскладки (OSD).

use crate::app::{App, SKind, State};
use crate::clock::local_now;
use crate::ctlpanel::Mark;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, Img, C, R};
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub use crate::dbus::Incoming;

pub const W: i32 = 370;
pub const POSITIONS: [&str; 6] = ["top-left", "top", "top-right", "bottom-left", "bottom", "bottom-right"];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Mode {
    Sender,
    Normal,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::Sender, Self::Normal];

    pub fn get(set: &crate::config::Settings) -> Self {
        match set.notif_mode.as_str() {
            "sender" => Self::Sender,
            _ => Self::Normal,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Normal => "normal",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sender => "только имя",
            Self::Normal => "обычный",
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
    pub talk: bool,
    pub image: Option<Rc<Img>>,
    pub born: Instant,
    pub time: String,
    pub life: f32,
    pub left: f32,
}

impl Note {
    /// кто пишет: отправитель, если программа его назвала, иначе заголовок
    pub fn title(&self) -> &str {
        self.sender.as_ref().map_or(self.summary.as_str(), |s| s.0.as_str())
    }

    pub fn message(&self) -> String {
        let named = self.sender.as_ref().is_some_and(|s| s.0 != self.summary);
        let parts = [if named { self.summary.as_str() } else { "" }, self.body.as_str()];
        parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
    }

    /// Чат: программа и собеседник. В коротком режиме — только программа: что чаты разные, он не
    /// выдаёт
    pub fn chat_key(&self, full: bool) -> String {
        if full {
            format!("{}\n{}", self.app_key, self.title())
        } else {
            self.app_key.clone()
        }
    }

    /// Разговор: пишет человек, а не программа. Как на телефоне, разговоры стоят своей стопкой, всё
    /// прочее — другой, от скольких бы программ ни пришло
    pub fn is_talk(&self) -> bool {
        self.from_messenger() || self.sender.is_some() || self.actions.iter().any(|a| a.0 == "inline-reply")
    }

    /// Прислал мессенджер: заголовок у него — имя собеседника или чата
    fn from_messenger(&self) -> bool {
        const TALKERS: &[&str] = &[
            "telegram", "materialgram", "ayugram", "64gram", "discord", "vesktop", "signal", "element", "whatsapp",
            "zapzap", "slack", "viber", "fluffychat", "nheko", "dino", "gajim", "teams", "skype",
        ];
        let known = || {
            let key = self.app_key.to_lowercase();
            TALKERS.iter().any(|t| key.contains(t))
        };
        self.talk || known()
    }

    pub fn when(&self) -> String {
        match self.born.elapsed().as_secs() / 60 {
            0 => crate::i18n::tr("сейчас").to_string(),
            m if m < 60 => crate::tf!("{} мин.", "{} min", m),
            _ => self.time.clone(),
        }
    }
}

/// карточка, которая распадается: копия (из истории её могли уже стереть) и место в ленте
pub struct Leaving {
    note: Note,
    count: usize,
    at: Instant,
    slot: usize,
    layout: Option<PopupLayout>,
    /// смахнули вбок: откуда улетает
    off: f32,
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
    /// окно в фокусе и с какого времени; его уведомления ещё не убраны
    watch: Option<(u64, Instant)>,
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
        Some(Self { note, output: place.output, rect, mode, until: now + TEST_LIFE })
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

pub(crate) fn fake_note(now: Instant) -> Note {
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
        talk: false,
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

    pub(crate) fn lane_of(&self, id: u32) -> Option<u32> {
        self.layouts.get(&id).map(|p| p.lane)
    }
    pub(crate) fn output_of(&self, id: u32) -> Option<String> {
        self.lanes.get(&self.lane_of(id)?).map(|l| l.placement.output.clone())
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
        self.expanded.retain(|k| keys.contains(k.split('\n').next().unwrap_or(k)));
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
        self.popups.iter().copied().find(|&id| self.get(id).is_some_and(|n| n.app_key == key || n.chat_key(true) == key))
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
        // встаёт первой в своём разделе (разговоры или прочее), а не разрывает чужой
        let talk = self.get(id).map(Note::is_talk);
        let lane = |x: &u32| self.layouts.get(x).map_or(0, |p| p.lane) == layout.lane;
        let at = self.popups.iter()
            .position(|x| layout.mode.full() && lane(x) && self.get(*x).map(Note::is_talk) == talk)
            .unwrap_or(0);
        let slot = self.popups[..at].iter().filter(|x| lane(x)).count();
        self.layouts.insert(id, layout);
        self.popups.insert(at, id);
        for l in &mut self.leaving {
            if l.layout.map_or(0, |p| p.lane) == layout.lane && l.slot >= slot {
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
                self.leaving.push(Leaving { note: n.clone(), count, at: Instant::now(), slot, layout, off: 0.0 });
            }
        }
    }
    pub fn resume(&mut self) {
        self.last = Some(Instant::now());
    }
}

/// поля карточки (снизу — полоса времени)
const IN_L: i32 = 16;
const IN_R: i32 = 14;
const IN_T: i32 = 14;
const IN_B: i32 = 22;
/// кружок с аватаром и отступ текста за ним
pub(crate) const FACE: i32 = 44;
pub(crate) const TEXT_X: i32 = FACE + 14;
/// действия — словами цвета акцента: высота ряда и промежуток между ними
pub(crate) const ACT_H: i32 = 26;
const ACT_GAP: i32 = 26;

/// длинные подписи частых действий — короче, чтобы влезали в ряд
fn act_label(s: &str) -> &str {
    match s.trim().to_lowercase().as_str() {
        "пометить как прочитанное" | "отметить как прочитанное" | "mark as read" | "mark read" => {
            "пометить прочитанным"
        }
        _ => s,
    }
}

/// действия по рядам: не влезло — на следующий, слишком длинное — одно в ряду (обрежется)
pub(crate) fn act_rows(f: &mut font::Fonts, labels: &[&str], w: i32) -> Vec<Vec<i32>> {
    let mut rows: Vec<Vec<i32>> = vec![];
    let mut used = w;
    for l in labels {
        let bw = (f.width(PX, crate::i18n::tr(l)) + 2).min(w);
        if used + ACT_GAP + bw > w {
            rows.push(vec![]);
            used = -ACT_GAP;
        }
        used += ACT_GAP + bw;
        if let Some(r) = rows.last_mut() {
            r.push(bw);
        }
    }
    rows
}

pub(crate) fn act_labels(n: &Note) -> Vec<(&str, &str)> {
    n.actions
        .iter()
        .filter(|a| a.0 != "default")
        .map(|a| (a.0.as_str(), act_label(&a.1)))
        .collect()
}

// Для режима «только имя» рендер получает отдельный срез: в нём нет текста, вложения, времени,
// действий и срочности. Аватар относится только к явно указанному имени.
struct Compact<'a> {
    app: &'a str,
    icon: &'a str,
    sender: Option<(&'a str, Option<&'a Img>)>,
}

/// named — показать, кто пишет; иначе только программа (показ экрана)
fn compact(n: &Note, named: bool) -> Compact<'_> {
    let sender = match &n.sender {
        Some((name, avatar)) => Some((name.as_str(), avatar.as_deref())),
        // мессенджеры пишут имя в заголовок; у прочих программ там тема, её не показываем
        None if n.from_messenger() => Some((n.summary.as_str(), None)),
        None => None,
    };
    Compact { app: &n.app, icon: &n.icon, sender: sender.filter(|s| named && !s.0.is_empty() && s.0 != n.app) }
}

pub(crate) fn app_name(app: &str) -> &str {
    if app.is_empty() { "система" } else { app }
}

pub(crate) fn draw_app_icon(ui: &mut Ui, app: &str, icon: &str, x: i32, y: i32) {
    let name = if icon.is_empty() { app } else { icon };
    if let Some(img) = ui.ic.app_color(name, 16) {
        ui.cv.image(&img, x, y, 1.0);
    }
}

/// строка списка без текста: программа, под ней — кто пишет
pub(crate) fn draw_compact(ui: &mut Ui, n: &Note, named: bool, r: R, right_inset: i32) {
    let view = compact(n, named);
    draw_app_icon(ui, view.app, view.icon, r.x, r.y + 1);
    ui.text_in(PX, R::new(r.x + 22, r.y, (r.w - 22 - right_inset).max(0), 18), app_name(view.app), ui.t.text);
    if let Some((name, avatar)) = view.sender {
        draw_sender(ui, name, avatar, R::new(r.x, r.y + 20, r.w, 18));
    }
}

/// карточка «только имя»: значок, имя, под ним программа; снизу место под полоску времени
const SLIM_H: i32 = 66;
const SLIM_ICON: i32 = 34;
const SLIM_X: i32 = IN_L + SLIM_ICON + 12;

fn draw_slim(ui: &mut Ui, n: &Note, r: R, count: usize) {
    let t = ui.t;
    let v = compact(n, true);
    // полоска времени занимает низ: всё остальное — посередине того, что над ней
    let mid = r.y + (SLIM_H - 12) / 2;
    let face = R::new(r.x + IN_L, mid - SLIM_ICON / 2, SLIM_ICON, SLIM_ICON);
    avatar(ui, n, face, false, card_fill(ui, false));
    let x = r.x + SLIM_X;
    let mut right = r.right() - IN_R;
    if count > 1 {
        // только число: нажатие открывает историю
        let badge = format!("×{count}");
        let w = ui.w(PX, &badge) + 12;
        let b = R::new(right - w, mid - 13, w, 26);
        let ink = if ui.hover(b) { t.text_hi } else { t.text_dim };
        ui.text_center(PX, b, &badge, ink);
        ui.zone(b, Act::NotifStackOpen(n.app_key.clone()), Cur::Pointer);
        right = b.x - 4;
    }
    let line = |y: i32| R::new(x, y, (right - x).max(0), 20);
    match v.sender {
        Some((name, _)) => {
            ui.cv.text_in(ui.f, PX, line(mid - 20), name, t.text_hi);
            ui.cv.text_in(ui.f, PX, line(mid), app_name(v.app), t.text_dim);
        }
        None => {
            ui.cv.text_in(ui.f, PX, line(mid - 10), app_name(v.app), t.text_hi);
        }
    }
}

pub(crate) fn draw_sender(ui: &mut Ui, name: &str, avatar: Option<&Img>, r: R) {
    if let Some(img) = avatar {
        ui.cv.image_smooth(img, R::new(r.x, r.y + 1, 16, 16), 1.0);
    }
    let indent = if avatar.is_some() { 22 } else { 0 };
    ui.text_in(PX, R::new(r.x + indent, r.y, r.w - indent, 18), name, ui.t.text);
}

pub(crate) fn compact_h(n: &Note, named: bool) -> i32 {
    if compact(n, named).sender.is_some() { 38 } else { 18 }
}

fn card_dims(f: &mut font::Fonts, n: &Note, mode: Mode, images: bool) -> (i32, i32) {
    if mode.full() {
        return (W, card_h(f, n, images));
    }
    let v = compact(n, true);
    let text = f.width(PX, app_name(v.app)).max(v.sender.map_or(0, |s| f.width(PX, s.0)));
    ((SLIM_X + text + IN_R + 6).clamp(150, W), SLIM_H)
}

fn live_card_dims(f: &mut font::Fonts, n: &Note, mode: Mode, images: bool) -> (i32, i32) {
    let (w,h) = card_dims(f, n, mode, images);
    // Резервируем место для счётчика заранее, не растягивая слот на втором
    // уведомлении. Автопроба по-прежнему использует только card_dims.
    let extra = if mode.full() { 0 } else { f.width(PX, "×500") + 20 };
    ((w + extra).min(W), h)
}

/// что где в обычной карточке: аватар, заголовок, текст
pub(crate) struct Look<'a> {
    /// картинка-лицо (аватар от мессенджера) — в кружок; прочие картинки ложатся под текст
    face: Option<&'a Img>,
    pub(crate) photo: Option<&'a Img>,
    title: &'a str,
    /// длинный заголовок не встаёт в строку с временем: над ним программа, он — ниже, до двух строк
    long: bool,
    text: String,
}

/// почти квадратная картинка — лицо или обложка, в кружок
pub(crate) fn square(i: &Img) -> bool {
    i.w > 0 && i.h > 0 && (i.w - i.h).abs() * 5 <= i.w.max(i.h)
}

pub(crate) fn look<'a>(f: &mut font::Fonts, n: &'a Note, images: bool) -> Look<'a> {
    let image = n.image.as_deref().filter(|_| images);
    let avatar = n.sender.as_ref().and_then(|s| s.1.as_deref());
    let face = avatar.or(image.filter(|i| square(i)));
    let photo = image.filter(|i| !square(i));
    let (title, text) = (n.title(), n.message());
    let long = f.width(PX, title) > TITLE_W;
    Look { face, photo, title, long, text }
}
/// ширина текста и место под заголовок в одной строке с временем
const TEXT_W: i32 = W - IN_L - IN_R - TEXT_X;
const TITLE_W: i32 = TEXT_W - 124;

/// высота карточки
fn card_h(f: &mut font::Fonts, n: &Note, images: bool) -> i32 {
    let v = look(f, n, images);
    let mut h = 22;
    if v.long {
        h += f.wrap_height(PX, v.title, TEXT_W, 2);
    }
    if !v.text.is_empty() {
        h += 2 + f.wrap_height(PX, &v.text, TEXT_W, 4);
    }
    if let Some(i) = v.photo {
        h += 8 + img_size(i).1;
    }
    let labels: Vec<&str> = act_labels(n).iter().map(|a| a.1).collect();
    let rows = act_rows(f, &labels, TEXT_W).len() as i32;
    if rows > 0 {
        h += 8 + rows * ACT_H;
    }
    IN_T + h.max(FACE + 2) + IN_B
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
fn cards(st: &State, lane: u32) -> Vec<(&Note, Option<(Instant, f32)>, Option<PopupLayout>, usize)> {
    let ns = &st.notifs;
    let mut v: Vec<_> = ns.popups.iter().filter_map(|id| {
        let p = ns.layouts.get(id).copied();
        if p.map_or(0, |p| p.lane) != lane { return None; }
        ns.get(*id).map(|n| (n, None, p, ns.member_count(*id)))
    }).collect();
    for l in ns.leaving.iter().rev().filter(|l| l.layout.map_or(0, |p| p.lane) == lane) {
        v.insert(l.slot.min(v.len()), (&l.note, Some((l.at, l.off)), l.layout, l.count));
    }
    if side(lane_pos(st, lane)).1 > 0 { v.reverse(); }
    v
}

/// промежуток после карточки: склеен весь раздел, как в списке панели
fn gap(full: bool, a: &Note, next: Option<&Note>) -> i32 {
    if full && next.is_some_and(|b| a.is_talk() == b.is_talk()) { 2 } else { 8 }
}

/// режим, с которым карточка встала: от правки настроек место уже стоящих не меняется
fn born_full(st: &State, p: Option<PopupLayout>) -> bool {
    p.map_or_else(|| Mode::get(&st.set), |p| p.mode).full()
}

/// на сколько карточка подрастает под поле ответа: оно встаёт на место ряда действий
fn grow(st: &State, f: &mut font::Fonts, n: &Note, full: bool) -> i32 {
    if !full || crate::reply::on(st, n, false).is_none() {
        return 0;
    }
    let labels: Vec<&str> = act_labels(n).iter().map(|a| a.1).collect();
    (crate::reply::H - act_rows(f, &labels, TEXT_W).len() as i32 * ACT_H).max(0)
}

fn size(st: &State, f: &mut font::Fonts, lane: u32) -> (i32, i32) {
    let mut w = 1;
    let mut h = 0;
    let all = cards(st, lane);
    for (i, &(n, _, p, _)) in all.iter().enumerate() {
        let (cw, ch) = p.map_or_else(|| card_dims(f, n, Mode::get(&st.set), st.set.notif_images), |p| p.dims);
        w = w.max(cw);
        h += grow(st, f, n, born_full(st, p));
        h += ch + if i + 1 < all.len() { gap(born_full(st, p), n, Some(all[i + 1].0)) } else { 0 };
    }
    (w + 2 * PAD + 4, h.max(1) + 2 * PAD + 4)
}

/// ввод — прямоугольник живых карточек (None — все уходят)
pub fn draw(ui: &mut Ui, st: &State, w: i32, _h: i32, lane: u32) -> Option<R> {
    let t = ui.t;
    let (dx, dy) = side(lane_pos(st, lane));
    let mut y = PAD;
    let mut slots = vec![];
    let setting = Mode::get(&st.set);
    let all = cards(st, lane);
    let near: Vec<i32> = (0..all.len())
        .map(|i| gap(born_full(st, all[i].2), all[i].0, all.get(i + 1).map(|c| c.0)))
        .collect();
    let joined = |i: usize| near.get(i) == Some(&2);
    let pull = crate::notelist::shift(ui, st, true)
        .and_then(|s| all.iter().position(|c| c.1.is_none() && c.0.id == s.id).map(|i| (s, i)));
    for (i, &(n, gone, p, count)) in all.iter().enumerate() {
        // Урезается немедленно даже давно пришедшая. При возврате к обычному старый
        // короткий слот не расширяется и не начинает выдавать скрытый ранее контент.
        let mode = p.map_or(setting, |p| setting.min(p.mode));
        let (cw,ch) = p.map_or_else(|| card_dims(ui.f,n,mode,st.set.notif_images), |p| p.dims);
        let ch = ch + if gone.is_none() { grow(st, ui.f, n, born_full(st, p)) } else { 0 };
        // Старую карточку не двигаем даже на несколько пикселей: её рамка остаётся целой,
        // редукция сразу убирает содержимое. Размер нового режима показывает пробная.
        let x = match dx {
            -1 => PAD,
            1 => (w - PAD - 4 - cw).max(PAD),
            _ => ((w - 4 - cw) / 2).max(PAD),
        };
        let (k, fin) = match gone {
            Some((at, _)) => crate::render::reveal_at(&st.set, at, true, DUR),
            None => crate::render::reveal_at(&st.set, p.map_or(n.born, |p| p.reveal), false, DUR),
        };
        use crate::notelist::{offset, seam};
        let r = R::new(x, y, cw, ch);
        // тянут вбок: сама карточка, её соседи по группе и углы на стыках
        let pulled = pull.map_or(0.0, |(s, p)| offset(&s, i, p, joined));
        let side = match gone {
            // смахнутая долетает туда же, куда её вели
            Some((_, off)) if off != 0.0 => off + (1.0 - k) * 90.0 * off.signum(),
            _ => pulled,
        };
        let own = pull.is_some_and(|(_, p)| p == i) || gone.is_some_and(|g| g.1 != 0.0);
        let free = |mine: bool| if mine { pull.map_or(0.0, |(s, _)| s.free) } else { 0.0 };
        let at = pull.map(|x| x.1);
        let rad = card_rad(r);
        let up = seam(i > 0 && joined(i - 1), free(at == Some(i) || i > 0 && at == Some(i - 1)), rad);
        let down = seam(joined(i), free(at == Some(i) || at == Some(i + 1)), rad);
        slots.push((n, gone.is_some(), r, k, fin, mode, count, (side, own, up, down)));
        y += ch + near[i];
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
    for (n, gone, r, k, fin, mode, count, (side, own, up, down)) in slots {
        let r = R::new(r.x + side.round() as i32, r.y, r.w, r.h);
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
        ui.cv.opacity = (0.35 + 0.65 * k).min(1.0) * if own { crate::notelist::fade(side, r.w) } else { 1.0 };
        let (z, b) = (ui.zones.len(), ui.cv.blur.len());
        let hov = !gone && ui.hover(r);
        plate(ui, r, up, down, card_fill(ui, hov), 4);
        if !gone && (!n.critical || !st.set.notif_critical_stay) && n.life > 0.0 {
            // остаток — по часам, а не по тику (100 мс): полоса идёт шагами по 2 px каждый кадр;
            // под курсором время стоит, и перерисовывать нечего
            let reply = crate::reply::on(st, n, false).is_some();
            let ticking = !(reply || st.set.notif_hover_pause && st.notifs.hover);
            let left = n.left - if ticking { st.notifs.last.map_or(0.0, |l| l.elapsed().as_secs_f32()) } else { 0.0 };
            progress(ui, r, if mode.full() && n.critical { t.alert } else { t.seed }, left / n.life);
            if ticking {
                ui.anim = true;
            }
        }
        ui.zone(r, Act::NotifClick(n.id), Cur::Pointer);
        let body = R::new(r.x + IN_L, r.y + IN_T, r.w - IN_L - IN_R, r.h - IN_T - IN_B);
        ui.cv.push_clip(r);
        if mode.full() {
            let reply = crate::reply::on(st, n, false).filter(|_| !gone);
            draw_card(ui, n, body, true, st.set.notif_images, count, reply);
        } else {
            draw_slim(ui, n, r, count);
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
            .appear_rect(R::new(r.x, r.y, r.w + 4, r.h + 4), k, 0.5, 0.5);
    }
    (ui.cv.ox, ui.cv.oy) = (0, 0);
    ui.cv.opacity = 1.0;
    live
}

/// карточка — цвета плиток, под курсором чуть светлее
fn card_fill(ui: &Ui, hov: bool) -> C {
    let t = ui.t;
    let c = if t.light { C::hex(0xfcfcfc) } else { t.surface.alpha(1.0) };
    if hov { c.lerp(t.dim, 0.12) } else { c }
}

/// плашка с разным скруглением сверху и снизу: у склеенных стык почти прямой
pub(crate) fn plate(ui: &mut Ui, r: R, up: i32, down: i32, c: C, shadow: i32) {
    if up == down {
        ui.cv.pxbox(r, &BoxStyle::new(c, C(0)).shadow(shadow).radius(up));
        return;
    }
    const OUT: i32 = 24;
    let mid = r.y + r.h / 2;
    for (y, end, rad) in [(r.y - OUT, mid, up), (mid, r.bottom() + OUT, down)] {
        ui.cv.push_clip(R::new(r.x - OUT, y, r.w + 2 * OUT, end - y));
        ui.cv.pxbox(r, &BoxStyle::new(c, C(0)).shadow(shadow).radius(rad));
        ui.cv.pop_clip();
    }
}

fn card_rad(r: R) -> i32 {
    (r.h / 2).min(28)
}

/// сколько карточке осталось: полоска у нижнего края. Стоит с отступом от боков и сужается к середине
fn progress(ui: &mut Ui, r: R, color: C, rest: f32) {
    let full = r.w - 2 * BAR_IN;
    let w = ((full as f32 * rest.clamp(0.0, 1.0)) / 2.0).round() as i32 * 2;
    if w > 0 {
        let bar = R::new(r.x + (r.w - w) / 2, r.bottom() - 9, w, 4);
        ui.cv.pxbox(bar, &BoxStyle::new(color, C(0)).radius(2));
    }
}
const BAR_IN: i32 = 26;

pub(crate) fn draw_test(ui: &mut Ui, st: &State, w: i32, h: i32, now: Instant) {
    let Some(test) = st.notifs.test.as_ref().filter(|_| test_allowed(st)) else { return };
    let left = test.remaining(now);
    if left.is_zero() { return; }
    let mode = test.mode;
    let r = R::new(PAD, PAD, (w - PAD * 2 - 4).max(1), (h - PAD * 2 - 4).max(1));
    let fade = if st.animations() { (left.as_secs_f32() / TEST_FADE.as_secs_f32()).min(1.0) } else { 1.0 };
    if fade < 1.0 {
        ui.cv.opacity = fade;
    }
    ui.cv.pxbox(r, &BoxStyle::new(card_fill(ui, false), C(0)).shadow(4).radius(card_rad(r)));
    progress(ui, r, ui.t.seed, left.as_secs_f32() / TEST_LIFE.as_secs_f32());
    let body = R::new(r.x + IN_L, r.y + IN_T, r.w - IN_L - IN_R, r.h - IN_T - IN_B);
    if mode.full() { draw_card(ui, &test.note, body, false, false, 1, None); }
    else { draw_slim(ui, &test.note, r, 1); }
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

/// Аватар кружком и значок программы в углу, отрезанный кольцом цвета карточки fill. Картинки-лица
/// нет — значок программы во всё это место, без кружка
pub(crate) fn avatar(ui: &mut Ui, n: &Note, face: R, images: bool, fill: C) {
    let t = ui.t;
    let img = look(ui.f, n, images).face;
    let app = if n.icon.is_empty() { &n.app } else { &n.icon };
    let known = ui.ic.has_app(app);
    if let Some(img) = img {
        let under = ui.cv.snap(face);
        ui.cv.image_smooth(img, face, 1.0);
        ui.cv.unsnap_corners(&under, face, face.w / 2);
        if known {
            let d = face.w * 5 / 11;
            let b = R::new(face.right() - d + 3, face.bottom() - d + 3, d, d);
            let ring = R::new(b.x - 3, b.y - 3, d + 6, d + 6);
            ui.cv.pxbox(ring, &BoxStyle::new(fill, C(0)).radius(ring.w / 2));
            ui.app_icon(app, b.x, b.y, d, 1.0);
        }
    } else if known {
        // значок темы сам со своими полями и формой
        ui.app_icon(app, face.x, face.y, face.w, 1.0);
    } else {
        ui.cv.icon_px("bell", face.x + 8, face.y + 8, face.w - 16, t.text_hi);
    }
}

/// картинка квадратом: середина, лишнее обрезано
pub(crate) fn thumb(ui: &mut Ui, img: &Img, r: R, rad: i32) {
    let k = (r.w as f32 / img.w.max(1) as f32).max(r.h as f32 / img.h.max(1) as f32);
    let (w, h) = (img.w as f32 * k, img.h as f32 * k);
    let under = ui.cv.snap(r);
    ui.cv.push_clip(r);
    let (x, y) = (r.x as f32 - (w - r.w as f32) / 2.0, r.y as f32 - (h - r.h as f32) / 2.0);
    ui.cv.image_smooth_at(img, x, y, w, h, 1.0);
    ui.cv.pop_clip();
    ui.cv.unsnap_corners(&under, r, rad);
}

/// «имя • Сейчас» одной строкой: времени место есть всегда, длинное имя обрежется. Имя — как
/// прислали, без перевода интерфейса. Возвращает правый край
pub(crate) fn heading(ui: &mut Ui, r: R, name: &str, when: &str, ink: C) -> i32 {
    let tail = format!("• {when}");
    let tw = ui.f.width(PX, &tail);
    let hw = ui.f.width(PX, name).min((r.w - tw - 7).max(0));
    ui.cv.text_in(ui.f, PX, R::new(r.x, r.y, hw + 1, r.h), name, ink);
    let x = r.x + hw + 6;
    let dim = ui.t.text_dim;
    ui.cv.text_in(ui.f, PX, R::new(x, r.y, tw + 2, r.h), &tail, dim);
    x + tw
}

/// действия словами цвета акцента
pub(crate) fn actions(ui: &mut Ui, n: &Note, x: i32, mut y: i32, w: i32) {
    let t = ui.t;
    let acts = act_labels(n);
    let labels: Vec<&str> = acts.iter().map(|a| a.1).collect();
    let mut next = acts.iter();
    for row in act_rows(ui.f, &labels, w) {
        let mut ax = x;
        for bw in row {
            let Some((k, label)) = next.next() else { break };
            let b = R::new(ax, y, bw, ACT_H);
            let hov = ui.hover(b);
            ui.text_in(PX, b, label, if hov { t.text_hi } else { t.seed });
            ui.zone(b, Act::NotifAct(n.id, k.to_string()), Cur::Pointer);
            ax += bw + ACT_GAP;
        }
        y += ACT_H;
    }
}

/// содержимое карточки: аватар, «имя • Сейчас», текст, действия
fn draw_card(ui: &mut Ui, n: &Note, r: R, close: bool, images: bool, count: usize, reply: Option<&crate::reply::Reply>) {
    let t = ui.t;
    let fill = card_fill(ui, false);
    avatar(ui, n, R::new(r.x, r.y, FACE, FACE), images, fill);
    let v = look(ui.f, n, images);
    let x = r.x + TEXT_X;
    let mut right = r.right();
    let key = n.chat_key(true);
    if close {
        let c = R::new(r.right() - 22, r.y - 3, 26, 26);
        let hov = ui.hover(c);
        if hov {
            ui.cv
                .pxbox(c, &BoxStyle::new(t.surface_hi.alpha(1.0), C(0)).radius(13));
        }
        let ink = if hov { t.text_hi } else { t.seed };
        ui.cv.icon_px("close", c.x + 4, c.y + 4, 18, ink);
        let act = if count > 1 { Act::NotifDismissStack(key.clone()) } else { Act::NotifDel(n.id) };
        ui.zone(c, act, Cur::Pointer);
        right = c.x - 4;
    }
    if count > 1 {
        // сколько сообщений в чате; нажатие раскрывает его в панели
        let s = count.to_string();
        let w = ui.f.width(PX, &s) + 24;
        let b = R::new(right - w, r.y - 3, w, 26);
        let ink = if ui.hover(b) { t.text_hi } else { t.seed };
        ui.cv.text_in(ui.f, PX, R::new(b.x, r.y, w, 20), &s, ink);
        ui.cv.icon_px("down", b.right() - 20, r.y + 1, 18, ink);
        ui.zone(b, Act::NotifStackOpen(key), Cur::Pointer);
        right = b.x - 4;
    }
    let ink = match (n.critical, v.long) {
        (true, _) => t.alert,
        (_, true) => t.text_dim,
        _ => t.text_hi,
    };
    let head = if v.long { app_name(&n.app) } else { v.title };
    let end = heading(ui, R::new(x, r.y, right - x - 26, 20), head, &n.when(), ink);
    ui.cv.icon_px("ring", end + 7, r.y + 1, 17, t.text_dim);
    let mut y = r.y + 22;
    if v.long {
        y += ui.cv.text_wrap(ui.f, PX, R::new(x, y, TEXT_W, 40), v.title, t.text_hi, 2);
    }
    if !v.text.is_empty() {
        y += 2;
        y += ui.cv.text_wrap(ui.f, PX, R::new(x, y, TEXT_W, 80), &v.text, t.text, 4);
    }
    if let Some(img) = v.photo {
        let (w, h) = img_size(img);
        let p = R::new(x, y + 8, w, h);
        let under = ui.cv.snap(p);
        ui.cv.image_smooth(img, p, 1.0);
        ui.cv.unsnap_corners(&under, p, 10);
        y = p.bottom();
    }
    let y = (y + 8).max(r.y + 30);
    match reply {
        // место карточки могло достаться от сообщения короче: поле не уходит за её низ
        Some(p) => crate::reply::draw(ui, p, R::new(x, y.min(r.bottom() + 8 - crate::reply::H), TEXT_W, crate::reply::H)),
        None => actions(ui, n, x, y, TEXT_W),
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

/// размер капсулы громкости, микрофона, яркости
const OSD_TALL: (i32, i32) = (60, 250);
/// размер плашки переключателей (Caps Lock, раскладка)
const OSD_WIDE: (i32, i32) = (300, 56);

/// запас поверхности OSD внутрь экрана: пружинка на миг проскакивает место
const OSD_ROOM: i32 = 10;

/// Движение OSD: 0 — за краем экрана, 1 — на месте. Въезжает пружинкой — чуть дальше места и мягко
/// назад, — уезжает с разгоном
pub(crate) fn osd_slide(st: &State, born: Instant, closing: bool) -> (f32, bool) {
    if !st.animations() {
        return (if closing { 0.0 } else { 1.0 }, true);
    }
    let dur = if closing { 0.2 } else { 0.46 } * st.set.anim_speed.max(0.1) * crate::debug::slow();
    let t = (born.elapsed().as_secs_f32() / dur).min(1.0);
    (if closing { 1.0 - t * t * t } else { spring(t) }, t >= 1.0)
}

/// затухающая пружина за t 0..1: проскакивает примерно на 6 % и успокаивается
pub(crate) fn spring(t: f32) -> f32 {
    if t >= 1.0 {
        return 1.0;
    }
    const DAMP: f32 = 0.66;
    const FREQ: f32 = 11.0;
    let turn = FREQ * (1.0 - DAMP * DAMP).sqrt();
    let fade = (-DAMP * FREQ * t).exp();
    1.0 - fade * ((turn * t).cos() + DAMP * FREQ / turn * (turn * t).sin())
}

/// сдвиг холста OSD: side — «osd-край:отступ», surface — вместе с полем до края экрана. live —
/// рисуется сама капсула, а не снимок всей поверхности
pub(crate) fn osd_place(side: &str, w: i32, k: f32, live: bool) -> i32 {
    let (edge, gap) = side.trim_start_matches("osd-").split_once(':').unwrap_or(("right", "0"));
    let gap: i32 = gap.parse().unwrap_or(0);
    // путь — от места до полного ухода за край
    let out = ((1.0 - k) * (w - OSD_ROOM) as f32).round() as i32;
    let near = edge == "left";
    let base = if !live { 0 } else if near { gap } else { OSD_ROOM };
    base + if near { -out } else { out }
}

/// шкалы — стоячей капсулой, переключатели — лежачей плашкой
fn osd_tall(kind: &str) -> bool {
    matches!(kind, "volume" | "mic" | "bright" | "kbd")
}

/// значок под столбиком: обычный или живой, как на ползунках панели управления
#[derive(Clone, Copy)]
enum Badge {
    Icon(&'static str),
    /// второе — выключен ли: крестик проступает, когда столбик почти опустился
    Live(Mark, bool),
}

/// Стоячая капсула как на Nothing OS: сплошной столбик снизу, над ним точки до верха, под ним
/// значок. Громче 100 % — столбик красный; выключено — одни точки.
fn osd_level(ui: &mut Ui, look: Badge, v: f32, off: bool) {
    const STEP: i32 = 10;
    let t = ui.t;
    let (w, h) = OSD_TALL;
    let fr = R::new(0, 0, w, h);
    let fill = if t.light { C::hex(0xfcfcfc) } else { t.surface.alpha(1.0) };
    ui.cv.pxbox(fr, &BoxStyle::new(fill, C(0)).radius(w / 2));
    let (top, bottom) = (24, 190);
    let k = if off { 0.0 } else { v.clamp(0.0, 1.0) };
    let bar = 12;
    let len = if k > 0.0 {
        (((bottom - top) as f32 * k).round() as i32).max(bar)
    } else {
        0
    };
    // точки стоят на месте, столбик их накрывает
    let mut y = top + 2;
    while y + 2 <= bottom {
        if y + 6 <= bottom - len {
            ui.cv
                .pxbox(R::new(w / 2 - 2, y - 2, 4, 4), &BoxStyle::new(t.dim, C(0)));
        }
        y += STEP;
    }
    if len > 0 {
        ui.cv.pxbox(
            R::new((w - bar) / 2, bottom - len, bar, len),
            &BoxStyle::new(if v > 1.0 { t.alert } else { t.red }, C(0)),
        );
    }
    let s = 24;
    let ink = if off { t.text_faint } else { t.text_dim };
    match look {
        Badge::Icon(icon) => ui.cv.icon_px(icon, (w - s) / 2, 206, s, ink),
        Badge::Live(m, mute) => {
            let cross = if mute { (1.0 - v * 5.0).clamp(0.0, 1.0) } else { 0.0 };
            m.draw(ui, R::new(0, 206, w, s), 28, (if off { 0.0 } else { v }, cross), ink);
        }
    }
}

pub fn draw_osd(ui: &mut Ui, st: &State, _w: i32, _h: i32) {
    let t = ui.t;
    let Some((kind, shown)) = st.osd else { return };
    let a = &st.audio;
    // столбик не прыгает от нажатия к нажатию, а догоняет; выключили — опускается
    let level = |ui: &mut Ui, look: Badge, v: f32, off: bool| {
        let to = if off { 0.0 } else { v };
        let v = match st.osd_fill.get().filter(|f| f.0 == kind && st.animations()) {
            Some((_, was, at)) => crate::ctlpanel::follow(was, to, at, 0.06),
            None => to,
        };
        ui.anim |= v != to;
        st.osd_fill.set(Some((kind, v, Instant::now())));
        osd_level(ui, look, v, off && v == 0.0);
    };
    match kind {
        "volume" => {
            // каждое нажатие пускает волну
            let step = crate::ctlpanel::waves(ui, st, Some(shown));
            return level(ui, Badge::Live(Mark::Sound(step), a.muted), a.volume as f32, a.muted);
        }
        "mic" => {
            let icon = if a.mic_muted { "micx" } else { "mic" };
            return level(ui, Badge::Icon(icon), a.mic as f32, a.mic_muted);
        }
        "bright" => {
            let b = st.leds.screen_osd.or(st.leds.bright).unwrap_or(0.0);
            return level(ui, Badge::Live(Mark::Sun, false), b, false);
        }
        "kbd" => return level(ui, Badge::Icon("dev_kbd"), st.leds.kbd, false),
        _ => {}
    }
    let fr = R::new(0, 0, OSD_WIDE.0, OSD_WIDE.1);
    let fill = if t.light { C::hex(0xfcfcfc) } else { t.surface.alpha(1.0) };
    ui.cv
        .pxbox(fr, &BoxStyle::new(fill, C(0)).radius(fr.h / 2));
    // вкл/выкл: значок в плашке и надпись
    let state = |ui: &mut Ui, icon: &str, label: &str, on: bool| {
        let b = R::new(10, 12, 44, 32);
        ui.cv.pxbox(
            b,
            &BoxStyle::new(
                if on { t.red } else { t.surface_hi },
                C(0),
            ),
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
    if let Some((icon, label, on)) = switch_osd(st, kind) {
        state(ui, icon, label, on);
    } else {
        let b = R::new(10, 12, 44, 32);
        ui.cv.pxbox(b, &BoxStyle::new(t.red, C(0)));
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
            talk: false,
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
            talk: n.talk,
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
        // каждый чат — своя карточка, сообщения одного чата — в одной
        let chat = note.chat_key(Mode::get(&self.st.set).full());
        let history_only = self.st.set.notif_history_only.contains_key(&key);
        let show = !self.st.flow_platform.quiet
            && !self.st.popup_is("cal")
            && should_popup(history_only, self.quiet(), critical, self.st.locked);
        let mode = Mode::get(&self.st.set);
        let dims = live_card_dims(&mut self.res.fonts, &note, mode, self.st.set.notif_images);
        let reveal = note.born;
        let ns = &mut self.st.notifs;
        ns.leaving.retain(|l| l.note.id != id);
        ns.store(note, self.st.set.notif_history.clamp(10, 500) as usize);
        self.reply_follow(id);
        let ns = &mut self.st.notifs;
        if show && !ns.join_stack(id, &chat) {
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
        self.notif_seen();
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
            // пока пишут ответ, эта карточка не уходит
            let held = if self.st.reply.open && !self.st.reply.list { ns.stack_ids(self.st.reply.id) } else { vec![] };
            for id in ns.active_ids().into_iter().filter(|id| !held.contains(id)) {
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
        self.reply_check();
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
        self.reply_keys();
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

    /// панель со списком открыта — карточки с экрана уходят, в истории остаются
    pub(crate) fn notifs_to_panel(&mut self) {
        let ids = self.st.notifs.active_ids();
        self.st.notifs.remove_many(&ids, false, true);
        self.sync_notifs();
    }

    /// карточку смахнули вбок: улетает оттуда, где её отпустили
    pub(crate) fn notif_throw(&mut self, id: u32, off: f32) {
        let ns = &mut self.st.notifs;
        let ids = ns.stack_ids(id);
        ns.remove_many(&ids, false, true);
        if let Some(l) = ns.leaving.iter_mut().rev().find(|l| l.note.id == id) {
            l.off = off;
        }
        for id in ids {
            crate::dbus::notif_closed(id, 2);
        }
        self.sync_notifs();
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

    /// Нажали на уведомление, как на телефоне: программа открывает своё (нужный чат — её дело,
    /// действие «default»), её окно выходит вперёд, а прочитанный чат уходит из списка
    /// фокус перешёл к другому окну: его уведомления скоро станут прочитанными
    pub fn notif_focus(&mut self, before: Option<u64>) {
        let now = self.st.wm.focused_win().map(|w| w.id);
        if now != before {
            self.st.notifs.watch = now.map(|id| (id, Instant::now()));
        }
    }

    /// Как в GNOME: задержался в окне программы — всё, что она прислала до этого, просмотрено
    fn notif_seen(&mut self) {
        let Some((win, since)) = self.st.notifs.watch.filter(|_| !self.st.locked) else { return };
        if since.elapsed() < SEEN {
            return;
        }
        self.st.notifs.watch = None;
        let Some(w) = self.st.wm.win(win).filter(|w| w.focused) else { return };
        let ids = seen_ids(&self.st.apps, w, &self.st.notifs.history, since);
        if ids.is_empty() {
            return;
        }
        self.st.notifs.remove_many(&ids, true, true);
        for id in ids {
            crate::dbus::notif_closed(id, 2);
        }
        self.sync_notifs();
        self.dirty(&SKind::Bar);
        self.dirty(&SKind::Popup);
    }

    pub fn notif_click(&mut self, id: u32, default: bool) {
        let full = Mode::get(&self.st.set).full();
        let note = self.st.notifs.get(id).filter(|_| default && full).cloned();
        let mut ids = vec![id];
        if let Some(n) = note {
            let acts = n.actions.iter().any(|a| a.0 == "default");
            // свои уведомления шелла (снимок, запись) открывают своё сами и остаются в истории
            let own = acts && self.own_note_action(id, "default");
            if !own && !n.app_key.starts_with("internal:") {
                let alive = crate::dbus::notif_alive(id);
                if acts {
                    crate::dbus::notif_action(id, "default");
                }
                self.notif_raise(&n, acts && alive);
                let key = n.chat_key(true);
                ids = self.st.notifs.history.iter()
                    .filter(|x| x.chat_key(true) == key).map(|x| x.id).collect();
                self.st.notifs.remove_many(&ids, true, true);
            }
        }
        self.st.notifs.remove_many(&ids, false, true);
        for id in ids {
            crate::dbus::notif_closed(id, 2);
        }
        self.sync_notifs();
    }

    /// Окно программы — вперёд, со своим столом. Окна нет: если она сама откроет его по действию
    /// (answers), ждём её, иначе запускаем
    fn notif_raise(&mut self, n: &Note, answers: bool) {
        if let Some(w) = window_of(&self.st.apps, &self.st.wm.wins, n) {
            let (id, focused) = (w.id, w.focused);
            if !focused {
                // свёрнутое (стол свёрнутых) — вернуть, обычное — в фокус
                self.st.wm.toggle_minimize(id);
            }
            return;
        }
        if answers {
            return;
        }
        let Some(a) = app_of(&self.st.apps, n) else { return };
        let mut argv = crate::icons::exec_argv(&a.exec);
        if a.terminal {
            argv.insert(0, "kitty".into());
        }
        if !argv.is_empty() {
            App::spawn(&argv);
        }
    }
}

/// сколько пробыть в окне: проскочить мимо по Alt+Tab — ещё не прочитать
const SEEN: Duration = Duration::from_millis(1200);

/// уведомления программы окна w, пришедшие до since; важные остаются
fn seen_ids(apps: &[crate::icons::App], w: &crate::wm::Win, all: &[Note], since: Instant) -> Vec<u32> {
    let one = std::slice::from_ref(w);
    all.iter()
        .filter(|n| !n.critical && n.born <= since && !n.app_key.starts_with("internal:"))
        .filter(|n| window_of(apps, one, n).is_some())
        .map(|n| n.id)
        .collect()
}

/// чем программа могла назваться: id её .desktop, имя, значок
fn names(n: &Note) -> impl Iterator<Item = &str> {
    let key = n.app_key.split_once(':').filter(|k| k.0 != "session" && k.0 != "anonymous").map_or("", |k| k.1);
    [key, n.app.as_str(), n.icon.as_str()].into_iter().filter(|s| !s.is_empty() && !s.contains('/'))
}

fn app_of<'a>(apps: &'a [crate::icons::App], n: &Note) -> Option<&'a crate::icons::App> {
    names(n).find_map(|s| crate::dock::app_for(apps, s))
}

/// окно, откуда уведомление: у чата с отдельным окном — оно (имя в заголовке), иначе последнее
/// из окон программы
fn window_of<'a>(apps: &[crate::icons::App], wins: &'a [crate::wm::Win], n: &Note) -> Option<&'a crate::wm::Win> {
    let app = app_of(apps, n).map(|a| a.id.as_str());
    let mine = |w: &&crate::wm::Win| {
        names(n).any(|s| s.eq_ignore_ascii_case(&w.app_id))
            || app.is_some() && crate::dock::app_for_win(apps, w).map(|a| a.id.as_str()) == app
    };
    let chat = n.title().to_lowercase();
    let named = |w: &crate::wm::Win| !chat.is_empty() && w.title.to_lowercase().contains(&chat);
    wins.iter().filter(mine).max_by(|a, b| {
        (named(a), a.ts).partial_cmp(&(named(b), b.ts)).unwrap_or(std::cmp::Ordering::Equal)
    })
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
/// места OSD, как они лежат на экране: ряды сверху вниз
pub const OSD_GRID: [[&str; 2]; 3] = [
    ["top-left", "top-right"],
    ["left", "right"],
    ["bottom-left", "bottom-right"],
];
pub const OSD_POS: &[(&str, &str)] = &[
    ("right", "справа"),
    ("left", "слева"),
    ("bottom-left", "слева снизу"),
    ("bottom-right", "справа снизу"),
    ("top-left", "слева сверху"),
    ("top-right", "справа сверху"),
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
        // громкость, микрофон и подсветку меняют в панели управления: она сама их показывает
        if matches!(kind, "volume" | "bright" | "mic" | "kbd")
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
        // капсула и плашка разного размера: при смене — новая поверхность
        if self.st.osd.is_some_and(|(k, _)| osd_tall(k) != osd_tall(kind)) {
            self.renew_notif(SKind::Osd);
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
                "left" => (Anchor::LEFT, (0, 0, 0, left)),
                "top-left" => (Anchor::TOP | Anchor::LEFT, (top, 0, 0, left)),
                "top-right" => (Anchor::TOP | Anchor::RIGHT, (top, right, 0, 0)),
                "bottom-left" => (Anchor::BOTTOM | Anchor::LEFT, (0, 0, bottom, left)),
                "bottom-right" => (Anchor::BOTTOM | Anchor::RIGHT, (0, right, bottom, 0)),
                _ => (Anchor::RIGHT, (0, right, 0, 0)),
            };
            // поверхность тянется до своего края экрана: капсула въезжает из-за него целиком
            let (w, h) = if osd_tall(kind) { OSD_TALL } else { OSD_WIDE };
            let (mt, mr, mb, ml) = margin;
            let (edge, gap) = if pos.contains("left") { ("left", ml) } else { ("right", mr) };
            let (size, margin) = ((w + gap + OSD_ROOM, h), (mt, 0, mb, 0));
            let id = self.mk(
                SKind::Osd,
                &out,
                Layer::Overlay,
                "hikari-osd",
                anchor,
                size,
                margin,
                -1,
                KeyboardInteractivity::None,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.pass_through(&self.compositor);
                s.anchor_side = format!("osd-{edge}:{gap}");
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
            talk: false,
            image: None,
            born: Instant::now() - std::time::Duration::from_secs(2),
            time: "16:42".into(),
            life: 0.0,
            left: 0.0,
        }
    }

    #[test]
    fn osd_springs_in_from_its_own_edge() {
        let all: Vec<f32> = (0..=100).map(|i| spring(i as f32 / 100.0)).collect();
        assert!(all[0].abs() < 1e-3 && all[100] == 1.0);
        let top = all.iter().copied().fold(0.0, f32::max);
        assert!((1.03..1.09).contains(&top), "лёгкая пружинка: {top}");
        assert!((all[99] - 1.0).abs() < 0.005, "в конце не дёргается");
        // справа: поле 12, запас 10; сперва капсулы не видно, потом — у своего отступа
        let w = 60 + 12 + OSD_ROOM;
        assert_eq!(osd_place("osd-right:12", w, 0.0, true), w);
        assert_eq!(osd_place("osd-right:12", w, 1.0, true), OSD_ROOM);
        assert_eq!(osd_place("osd-left:12", w, 0.0, true), -60);
        assert_eq!(osd_place("osd-left:12", w, 1.0, true), 12);
        // проскочив место, из поверхности не выходит
        assert!(osd_place("osd-right:12", w, top, true) >= 0);
        assert!(osd_place("osd-left:12", w, top, true) + 60 <= w);
        // снимок при уходе уже стоит на месте
        assert_eq!(osd_place("osd-right:12", w, 1.0, false), 0);
    }

    #[test]
    fn osd_column_grows_with_the_level_and_dots_fill_the_rest() {
        let (w, h) = OSD_TALL;
        let draw = |look: Badge, name: &str, v: f32, off: bool| {
            let mut f = font::Fonts::new();
            let mut icons = crate::icons::Icons::new("hicolor");
            let t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, false);
            let mut px = vec![0u32; (w * h) as usize];
            let mut ui = Ui {
                cv: Canvas::new(&mut px, w, h), f: &mut f, ic: &mut icons,
                t, zones: vec![], ptr: None, down: false, anim: false, blink: false,
                tr: crate::i18n::tr,
            };
            osd_level(&mut ui, look, v, off);
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = px[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                });
                img.save(format!("{dir}/osd-{name}-{}-{off}.png", (v * 100.0) as i32)).unwrap();
            }
            // сплошная часть: строки, где белая полоса шириной хотя бы 10 px
            (0..200)
                .filter(|&y| (w / 2 - 5..w / 2 + 5).all(|x| px[(y * w + x) as usize] == t.red.0))
                .count()
        };
        let paint = |v: f32, off: bool| draw(Badge::Live(Mark::Sound(0.0), off), "vol", v, off);
        draw(Badge::Live(Mark::Sound(0.6), false), "wave", 1.0, false);
        // выключенный звук: столбик уже опустился
        draw(Badge::Live(Mark::Sound(0.0), true), "mute", 0.0, true);
        for v in [0.0, 0.4, 0.5, 1.0] {
            draw(Badge::Live(Mark::Sun, false), "sun", v, false);
        }
        let (low, half, full) = (paint(0.1, false), paint(0.5, false), paint(1.0, false));
        assert!(0 < low && low < half && half < full, "{low} {half} {full}");
        assert_eq!(paint(0.5, true), 0);
        assert_eq!(paint(0.0, false), 0);
        assert_eq!(paint(1.4, false), 0, "громче 100 % столбик красный");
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
    fn click_finds_the_window_the_note_came_from() {
        let win = |id, app: &str, title: &str, ts| crate::wm::Win {
            id, app_id: app.into(), title: title.into(), ts, ..Default::default()
        };
        let wins = [
            win(1, "org.telegram.desktop", "Telegram", 5.0),
            win(2, "org.telegram.desktop", "Аня", 1.0),
            win(3, "firefox", "bin — форум", 9.0),
        ];
        let mut n = sample();
        n.app_key = "desktop:org.telegram.desktop".into();
        let hit = |n: &Note| window_of(&[], &wins, n).map(|w| w.id);
        n.summary = "bin".into();
        assert_eq!(hit(&n), Some(1), "чужое окно с тем же именем не берём");
        n.summary = "Аня".into();
        assert_eq!(hit(&n), Some(2), "у чата своё окно");
        n.app_key = "name:Firefox".into();
        assert_eq!(hit(&n), Some(3));
        (n.app_key, n.app, n.icon) = ("session::1.7".into(), "нечто".into(), String::new());
        assert_eq!(hit(&n), None);
    }

    #[test]
    fn notes_of_the_opened_app_are_read() {
        let w = crate::wm::Win { id: 1, app_id: "org.telegram.desktop".into(), ..Default::default() };
        let since = Instant::now();
        let note = |id, key: &str, late: bool, critical| Note {
            id, app_key: key.into(), app: String::new(), icon: String::new(), critical,
            born: if late { since + Duration::from_secs(1) } else { since }, ..sample()
        };
        let tg = "desktop:org.telegram.desktop";
        let all = [
            note(1, tg, false, false),
            note(2, tg, true, false), // пришло, когда окно уже было открыто: могло быть из другого чата
            note(3, tg, false, true),
            note(4, "name:Firefox", false, false),
            note(5, "internal:hikari-screenshot", false, false),
        ];
        assert_eq!(seen_ids(&[], &w, &all, since), [1]);
    }

    #[test]
    fn card_follows_the_phone() {
        let mut st = State::new(Settings::default(),Wm::default());
        let side = 64;
        let face = Img { w: side, h: side, px: (0..side*side).map(|i| 0xff40_5070 + (i as u32 % 64) * 2).collect() };
        let wide = Img { w: 160, h: 90, px: vec![0xff30_6090; 160*90] };
        let mut n = Note {
            summary: "bin".into(), body: "тест".into(), icon: "telegram".into(), app: "Telegram".into(),
            image: Some(Rc::new(face)), life: 5.0, left: 4.0,
            actions: vec![("inline-reply".into(),"Ответить".into()),("read".into(),"Пометить как прочитанное".into())],
            ..sample()
        };
        st.notifs.history.push(n.clone());
        n.id = 21;
        n.summary = "Очень длинный заголовок, который не помещается в одну строку".into();
        (n.image, n.critical, n.left) = (Some(Rc::new(wide)), true, 2.0);
        st.notifs.history.push(n.clone());
        n.id = 22;
        (n.summary, n.body, n.image, n.critical) = ("Готово".into(), "Сборка закончена".into(), None, false);
        n.actions.clear();
        st.notifs.history.push(n);
        st.notifs.popups = vec![20, 21, 22];
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let mut f = font::Fonts::new();
            let (w,h) = size(&st, &mut f, 0);
            let (px,zones) = raster(&st,0);
            for id in [20, 21, 22] {
                assert!(zones.contains(&Act::NotifDel(id)));
            }
            assert!(zones.contains(&Act::NotifAct(20,"inline-reply".into())));
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = px[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                });
                img.save(format!("{dir}/note-{light}.png")).unwrap();
            }
        }
    }

    /// «только имя»: у мессенджера — кто пишет, у прочих — программа; полоска времени текста не касается
    #[test]
    fn reply_unfolds_in_the_card() {
        for light in [false, true] {
            let mut st = State::new(Settings::default(),Wm::default());
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let n = Note {
                summary: "bin".into(), body: "ты где? мы уже собрались".into(), app: "Telegram".into(), image: None, critical: false,
                actions: vec![("inline-reply".into(),"Ответить".into()),("read".into(),"Прочитано".into())],
                ..sample()
            };
            let id = n.id;
            st.notifs.history.push(n);
            st.notifs.popups = vec![id];
            let mut f = font::Fonts::new();
            let shut = size(&st, &mut f, 0);
            (st.reply.id, st.reply.open) = (id, true);
            let (w, h) = size(&st, &mut f, 0);
            assert_eq!((w, h), (shut.0, shut.1 + crate::reply::H - ACT_H), "карточка подросла под поле");
            let zones = raster(&st, 0).1;
            assert!(!zones.contains(&Act::ReplySend) && !zones.iter().any(|z| matches!(z, Act::NotifAct(..))), "пустой ответ не отправить");
            st.reply.field.set("иду, буду через пять минут");
            let (px, zones) = raster(&st, 0);
            assert!(zones.contains(&Act::ReplySend));
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = px[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                });
                img.save(format!("{dir}/note-reply-{light}.png")).unwrap();
            }
            st.set.notif_mode = "name".into();
            if !Mode::get(&st.set).full() {
                assert!(!raster(&st, 0).1.contains(&Act::ReplySend));
            }
        }
    }

    #[test]
    fn name_only_card_keeps_the_timer_clear_of_the_text() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.set.notif_mode = "sender".into();
        let mut n = Note {
            app_key: "desktop:io.github.materialgram".into(), app: "materialgram".into(), icon: "materialgram".into(),
            summary: "Аня".into(), actions: vec![], life: 5.0, left: 5.0, ..sample()
        };
        assert_eq!(compact(&n, true).sender.unwrap().0, "Аня");
        assert!(compact(&n, false).sender.is_none(), "при показе экрана имени нет");
        let face = Img { w: 64, h: 64, px: vec![0xff40_7090; 64 * 64] };
        st.notifs.history.push(n.clone());
        n.id = 21;
        n.sender = Some(("Очень длинное имя чата, которое не помещается в карточку целиком никак".into(), Some(Rc::new(face))));
        st.notifs.history.push(n.clone());
        n.id = 22;
        (n.sender, n.app_key, n.app) = (None, "desktop:build".into(), "Сборка".into());
        assert!(compact(&n, true).sender.is_none(), "тему письма или сборки не показываем");
        st.notifs.history.push(n);
        st.notifs.popups = vec![20, 21, 22];
        for light in [false, true] {
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            let mut f = font::Fonts::new();
            let (w, h) = size(&st, &mut f, 0);
            let (px, _) = raster(&st, 0);
            // между текстом и полоской — чистая карточка: строка одного цвета
            let y = PAD + SLIM_H - 11;
            let mid = |x: i32| px[(y * w + x) as usize];
            let x = w - PAD - 4 - 60;
            assert!((x - 40..x).all(|i| mid(i) == mid(x)), "полоска задевает текст");
            if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = px[(y as i32 * w + x as i32) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                });
                img.save(format!("{dir}/note-name-{light}.png")).unwrap();
            }
        }
    }

    #[test]
    fn removed_choices_move_to_the_nearest_ones() {
        for (old, new) in [("top", "top-right"), ("center", "right"), ("bottom", "bottom-right"), ("left", "left")] {
            let mut s = Settings { osd_pos: old.into(), notif_mode: "minimal".into(), ..Settings::default() };
            s.sanitize();
            assert_eq!((s.osd_pos.as_str(), s.notif_mode.as_str()), (new, "sender"));
        }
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
        let redacted = compact(&changed.notifs.history[0], true);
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
        st.notifs.show(2, PopupLayout { lane:b, dims:(230,42), mode:Mode::Sender, reveal });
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
                let own = format!("{key}\n{}", stack_note(2,key).summary);
                let own = if mode.full() && i == 0 { own } else { key.to_string() };
                assert!(zones.contains(&Act::NotifStackOpen(own)), "{mode:?} entry={i}");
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
        assert!(compact(&n,true).sender.is_none());
        n.sender = Some(("Actual sender".into(),None));
        assert!(compact(&n,false).sender.is_none());
        assert_eq!(compact(&n,true).sender.unwrap().0,"Actual sender");
        assert!(compact(&n,true).sender.unwrap().1.is_none());
        n.sender = Some(("Actual sender".into(),Some(img)));
        assert!(compact(&n,true).sender.unwrap().1.is_some());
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
    fn timer_bar_shrinks_to_the_middle_in_all_modes_and_places() {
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
                let bar = st.t.seed.premul();
                let centered = side(pos).0 == 0;
                let r = R::new(PAD, PAD, w-PAD*2-4, h-PAD*2-4);
                // полоска времени: внизу, с отступом от боков, половина срока — половина ширины
                let row = |f: &[u32]| (0..w).filter(|x| f[((r.bottom()-7)*w+x) as usize] == bar).collect::<Vec<_>>();
                let v = row(&frame);
                assert!(!v.is_empty(), "{pos} {mode:?}");
                assert!((v.len() as i32 - (r.w - 2*BAR_IN)/2).abs() <= 6, "{pos} {mode:?} {}", v.len());
                assert!((v[0] + v[v.len()-1] - (2*r.x + r.w - 1)).abs() <= 2, "сужается к середине");
                st.notifs.history[0].left = 7.0;
                let all = row(&raster(&st,0).0);
                assert!(all[0] >= r.x + BAR_IN && all[all.len()-1] < r.right() - BAR_IN);
                st.notifs.history[0].left = 3.5;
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
        let old_compact_height: i32 = st.notifs.history.iter().map(|n|card_dims(&mut fonts,n,Mode::Sender,true).1+8).sum::<i32>()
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
        st.set.notif_mode = "sender".into();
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
        let small = card_dims(&mut fonts,&n,Mode::Sender,true);
        st.notifs.show(n.id, PopupLayout { lane:new, dims:small, mode:Mode::Sender, reveal: n.born });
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
        assert_eq!(stamps as usize,2 * Mode::ALL.len() * POSITIONS.len());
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
        cnf.notif_mode = Mode::Sender.id().into();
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
