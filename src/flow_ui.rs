//! Временный редактор. Черновики не запускают правил и не пишут конфиг при движении мыши.
mod paint;
#[cfg(test)]
mod tests;

use crate::app::{App, SKind, State};
use crate::flow::{Action, Condition, Edge, Flow, Kind, Node, Port, Rule, Snapshot, Trigger};
use crate::flow_launch::{Key as LaunchKey, Review as LaunchReview};
use crate::gfx::R;
use crate::ui::{Act, Field, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

pub(crate) use paint::tab;

const XMAX: i32 = 576;
const YMAX: i32 = 300;
const NODE_W: i32 = 145;
const NODE_H: i32 = 61;
const MAX_NODES: usize = 12;
const FILE_LIMIT: u64 = 256 * 1024;
const TITLE: &str = "flow_title";
const REVIEW_LIFETIME: Duration = Duration::from_secs(120);
const PATH: &str = "flow_path";
const VALUE: &str = "flow_value";

fn l<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if crate::i18n::en() {
        en
    } else {
        ru
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UiAct {
    New,
    Template(usize),
    Open(u32),
    Back,
    KeepEditing,
    Discard,
    Save,
    Enable,
    ReviewSpotify(u32),
    GrantSpotify(LaunchKey),
    CancelSpotify,
    EnableLocal,
    AskRemove,
    Remove,
    Node(u32),
    Input(u32),
    Output(u32, Port),
    Disconnect,
    AddCondition,
    AddAction,
    RemoveNode,
    OpenPicker,
    PickGroup(u8),
    Pick(usize),
    RunManual(u32),
    Step(i32),
    FocusTitle,
    FocusValue,
    Validate,
    RunPreview,
    ClosePreview,
    ToggleSense(u8),
    Battery(i32),
    Import,
    Export,
    FocusPath,
    SubmitPath,
    CancelPath,
    ClearSelection,
}

impl UiAct {
    /// IPC click и горячие клавиши не имеют права подтверждать запуск.
    pub(crate) fn requires_local_consent(self) -> bool {
        matches!(
            self,
            Self::ReviewSpotify(_) | Self::GrantSpotify(_) | Self::EnableLocal | Self::RunManual(_)
        )
    }

    pub(crate) fn is_drag(self) -> bool {
        matches!(self, Self::Node(_) | Self::Output(..))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Import,
    Export(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Preview {
    Closed,
    Open,
    Result,
}

impl Default for Preview {
    fn default() -> Self {
        Self::Closed
    }
}

#[derive(Clone, Copy)]
struct Drag {
    id: u32,
    start: (i32, i32),
}

#[derive(Default)]
pub(crate) struct Editor {
    draft: Option<Rule>,
    baseline: Option<Rule>,
    selected: Option<u32>,
    link: Option<(u32, Port)>,
    drag: Option<Drag>,
    graph: Cell<Option<Graph>>,
    scroll_reflow: Cell<bool>,
    title: Field,
    value: Field,
    path: Field,
    transfer: Option<Transfer>,
    launch_review: Option<(LaunchReview, Instant)>,
    picker: bool,
    pick_group: u8,
    dirty: bool,
    confirm_discard: bool,
    confirm_remove: bool,
    preview: Preview,
    snapshot: Snapshot,
    trace: Vec<Action>,
    status: Option<(bool, String)>,
}

#[derive(Clone, Copy, Debug)]
struct Graph {
    area: R,
}

impl Graph {
    fn x(self, x: i32) -> i32 {
        self.area.x + x * self.area.w / XMAX
    }
    fn y(self, y: i32) -> i32 {
        self.area.y + y * self.area.h / YMAX
    }
    fn card(self, node: &Node) -> R {
        let x = node.x.clamp(9, XMAX - NODE_W - 9);
        let y = node.y.clamp(9, YMAX - NODE_H - 9);
        R::new(
            self.x(x),
            self.y(y),
            (NODE_W * self.area.w / XMAX).max(1),
            (NODE_H * self.area.h / YMAX).max(1),
        )
    }
    fn delta(self, dx: f64, dy: f64) -> (i32, i32) {
        (
            (dx * XMAX as f64 / self.area.w.max(1) as f64).round() as i32,
            (dy * YMAX as f64 / self.area.h.max(1) as f64).round() as i32,
        )
    }
}

impl Editor {
    pub(crate) fn take_scroll_reflow(&self) -> bool {
        self.scroll_reflow.replace(false)
    }

    pub(crate) fn linking(&self) -> bool {
        self.link.is_some()
    }

    pub(crate) fn cancel_launch_review(&mut self) {
        self.launch_review = None;
    }

    fn begin(&mut self, r: Rule) {
        self.cancel_launch_review();
        self.title.set(&r.name);
        self.selected = r.nodes.first().map(|n| n.id);
        self.baseline = Some(r.clone());
        self.draft = Some(r);
        self.link = None;
        self.drag = None;
        self.transfer = None;
        self.picker = false;
        self.dirty = false;
        self.confirm_discard = false;
        self.confirm_remove = false;
        self.preview = Preview::Closed;
        self.trace.clear();
        self.status = None;
        self.refresh_value();
    }

    fn home(&mut self) {
        self.cancel_launch_review();
        self.draft = None;
        self.baseline = None;
        self.selected = None;
        self.link = None;
        self.drag = None;
        self.picker = false;
        self.dirty = false;
        self.preview = Preview::Closed;
        self.transfer = None;
        self.status = None;
        self.confirm_discard = false;
        self.confirm_remove = false;
    }

    /// Открытие заготовки само по себе не меняет сценарий.
    fn back(&mut self) {
        if self.dirty {
            self.confirm_discard = true;
            self.confirm_remove = false;
            self.drag = None;
            self.link = None;
            self.picker = false;
        } else {
            self.home();
        }
    }

    /// Между вкладками держим реальные правки в памяти, но не пустой просмотр.
    pub(crate) fn leave_page(&mut self) {
        if self.dirty {
            self.cancel_launch_review();
            self.confirm_discard = false;
            self.confirm_remove = false;
            self.link = None;
            self.drag = None;
            self.transfer = None;
            self.picker = false;
            self.preview = Preview::Closed;
        } else {
            self.home();
        }
    }

    fn set_enabled_state(&mut self, enabled: bool) {
        if let Some(r) = &mut self.draft { r.enabled = enabled; }
        if let Some(r) = &mut self.baseline { r.enabled = enabled; }
    }

    fn revision(&self) -> Option<Rule> {
        let mut r = self.draft.clone()?;
        // Импортированные имена могут быть длиннее лимита набора. Простой
        // просмотр и сохранение другой правки не должны менять такое имя.
        if self.title.text.trim() != r.name.trim() {
            r.name = self.title.text.trim().to_owned();
        }
        Some(r)
    }

    fn changed(&mut self) {
        self.cancel_launch_review();
        // Сравниваем только сохраняемые данные, а не фокус, выделение или каретку.
        self.dirty = match (&self.draft, &self.baseline) {
            (Some(d), Some(b)) => {
                self.title.text.trim() != b.name.trim()
                    || d.nodes != b.nodes || d.edges != b.edges
            }
            _ => false,
        };
        self.status = None;
        self.confirm_discard = false;
        self.confirm_remove = false;
        if self.preview == Preview::Result {
            self.preview = Preview::Open;
            self.trace.clear();
        }
    }

    fn node(&self) -> Option<&Node> {
        self.draft
            .as_ref()?
            .nodes
            .iter()
            .find(|n| Some(n.id) == self.selected)
    }

    fn node_mut(&mut self) -> Option<&mut Node> {
        self.draft
            .as_mut()?
            .nodes
            .iter_mut()
            .find(|n| Some(n.id) == self.selected)
    }

    fn refresh_value(&mut self) {
        let v = match self.node().map(|n| &n.kind) {
            Some(Kind::Do(Action::NightWallpaper(s) | Action::Theme(s))) => s.clone(),
            Some(Kind::When(Trigger::Event(e))) => e.field().map(|(value, _)| value.to_owned()).unwrap_or_default(),
            _ => String::new(),
        };
        self.value.set(&v);
    }

    fn select(&mut self, id: u32) {
        if self
            .draft
            .as_ref()
            .is_some_and(|r| r.nodes.iter().any(|n| n.id == id))
        {
            self.preview = Preview::Closed;
            if self.selected != Some(id) {
                self.picker = false;
                self.selected = Some(id);
                self.refresh_value();
            }
        }
    }

    /// Каталог содержит начальные значения, а не значения открытого правила.
    fn pick_choice(&mut self, index: usize) {
        if !self.picker {
            return;
        }
        let Some(current) = self.node().map(|n| &n.kind) else { return };
        let Some(candidate) = choices(current).into_iter().nth(index) else { return };
        if (matches!(current, Kind::When(_)) && when_group(&candidate) != self.pick_group)
            || picker_unsupported(&candidate)
        {
            return;
        }
        let same = same_choice(current, &candidate);
        self.picker = false;
        if !same {
            self.node_mut().unwrap().kind = candidate;
            self.refresh_value();
            self.changed();
        }
    }

    fn place(&mut self, id: u32, x: i32, y: i32) {
        let x = x.clamp(9, XMAX - NODE_W - 9);
        let y = y.clamp(9, YMAX - NODE_H - 9);
        if let Some(n) = self
            .draft
            .as_mut()
            .and_then(|r| r.nodes.iter_mut().find(|n| n.id == id))
        {
            if (n.x, n.y) != (x, y) {
                n.x = x;
                n.y = y;
                self.changed();
            }
        }
    }

    fn move_by(&mut self, id: u32, dx: f64, dy: f64) {
        let Some(graph) = self.graph.get() else {
            return;
        };
        let Some(current) = self
            .draft
            .as_ref()
            .and_then(|r| r.nodes.iter().find(|n| n.id == id))
        else {
            return;
        };
        let start = match self.drag {
            Some(d) if d.id == id => d.start,
            _ => (current.x, current.y),
        };
        self.drag = Some(Drag { id, start });
        let (x, y) = graph.delta(dx, dy);
        self.select(id);
        self.place(id, start.0.saturating_add(x), start.1.saturating_add(y));
    }

    fn add(&mut self, kind: Kind) {
        let Some(r) = &mut self.draft else {
            return;
        };
        if r.nodes.len() >= MAX_NODES {
            return;
        }
        let id = (1..=MAX_NODES as u32 + 1)
            .find(|id| !r.nodes.iter().any(|n| n.id == *id))
            .unwrap_or(MAX_NODES as u32 + 1);
        let positions = [
            (18, 107),
            (203, 107),
            (396, 107),
            (396, 205),
            (203, 205),
            (18, 205),
            (396, 17),
            (203, 17),
            (18, 17),
        ];
        let i = positions.iter().position(|&(x, y)| {
            r.nodes
                .iter()
                .all(|n| (n.x - x).abs() >= 136 || (n.y - y).abs() >= 52)
        });
        let (x, y) = i.map_or((28 + (r.nodes.len() as i32 % 8) * 36, 22), |i| positions[i]);
        r.nodes.push(Node { id, kind, x, y });
        self.select(id);
        self.changed();
    }

    fn remove_node(&mut self) {
        let Some(id) = self.selected else {
            return;
        };
        let Some(r) = self.draft.as_mut() else {
            return;
        };
        if r.nodes
            .iter()
            .find(|n| n.id == id)
            .is_some_and(|n| matches!(n.kind, Kind::When(_)))
        {
            return;
        }
        r.nodes.retain(|n| n.id != id);
        r.edges.retain(|e| e.from != id && e.to != id);
        self.selected = None;
        self.link = None;
        self.picker = false;
        self.changed();
    }

    fn connect(&mut self, id: u32) {
        let Some((from, port)) = self.link.take() else {
            self.select(id);
            return;
        };
        let Some(r) = self.draft.as_mut() else {
            return;
        };
        match link(r, from, port, id) {
            Ok(true) => {
                self.select(id);
                self.changed();
            }
            Ok(false) => self.select(id),
            Err(e) => self.status = Some((true, e.into())),
        }
    }

    fn unplug_output(&mut self) {
        let Some((from, port)) = self.link.take() else {
            return;
        };
        let Some(r) = self.draft.as_mut() else {
            return;
        };
        let n = r.edges.len();
        r.edges.retain(|e| e.from != from || e.port != port);
        if n != r.edges.len() {
            self.changed();
        }
    }

    fn edit_value(&mut self) {
        let s: String = self.value.text.chars().take(512).collect();
        let Some(n) = self.node_mut() else {
            return;
        };
        let changed = match &mut n.kind {
            Kind::Do(Action::NightWallpaper(v) | Action::Theme(v)) if *v != s => { *v = s; true }
            Kind::When(Trigger::Event(e)) => e.set_field(s),
            _ => false,
        };
        if changed { self.changed(); }
    }
}

fn output(kind: &Kind, port: Port) -> bool {
    match kind {
        Kind::If(_) => matches!(port, Port::Yes | Port::No),
        _ => port == Port::Next,
    }
}

fn link(r: &mut Rule, from: u32, port: Port, to: u32) -> Result<bool, &'static str> {
    let bad = l("Порты не соединяются", "These ports cannot be connected");
    if from == to
        || !r
            .nodes
            .iter()
            .any(|n| n.id == from && output(&n.kind, port))
        || !r
            .nodes
            .iter()
            .any(|n| n.id == to && !matches!(n.kind, Kind::When(_)))
    {
        return Err(bad);
    }
    if r.edges
        .iter()
        .any(|e| e.from == from && e.port == port && e.to == to)
    {
        return Ok(false);
    }
    let mut pending = vec![to];
    let mut seen = BTreeSet::new();
    while let Some(node) = pending.pop() {
        if node == from {
            return Err(l(
                "Петля в правиле не допускается",
                "A rule cannot contain a cycle",
            ));
        }
        if !seen.insert(node) {
            continue;
        }
        pending.extend(r.edges.iter().filter(|e| e.from == node).map(|e| e.to));
    }
    r.edges.retain(|e| e.from != from || e.port != port);
    r.edges.push(Edge { from, port, to });
    Ok(true)
}

fn blank() -> Rule {
    Rule {
        id: 0,
        name: l("Новое правило", "New rule").into(),
        enabled: false,
        nodes: vec![Node {
            id: 1,
            kind: Kind::When(Trigger::Game),
            x: 18,
            y: 107,
        }],
        edges: vec![],
    }
}

fn kind_type(k: &Kind) -> u8 {
    match k {
        Kind::When(_) => 0,
        Kind::If(_) => 1,
        Kind::Do(_) => 2,
    }
}

fn choices(k: &Kind) -> Vec<Kind> {
    match k {
        Kind::When(_) => [
            Trigger::Game,
            Trigger::LowBattery(20),
            Trigger::Sunset,
            Trigger::Headphones,
            Trigger::Sharing,
        ]
        .into_iter()
        .chain(crate::flow_when::catalog().into_iter().map(Trigger::Event))
        .map(Kind::When)
        .collect(),
        Kind::If(_) => [Condition::Unplugged, Condition::OnBatteryBelow(20)]
            .into_iter()
            .map(Kind::If)
            .collect(),
        Kind::Do(_) => [
            Action::HideBar,
            Action::HideDock,
            Action::Quiet,
            Action::PauseWallpaper,
            Action::HidePhotos,
            Action::DisableAnimations,
            Action::PowerSaver,
            Action::Performance,
            Action::Brightness(35),
            Action::Volume(40),
            Action::StartSpotify,
            Action::ShowVinyl,
            Action::NightLight,
            Action::KeyboardLight,
            Action::NightWallpaper(String::new()),
            Action::Theme(String::new()),
        ]
        .into_iter()
        .map(Kind::Do)
        .collect(),
    }
}

/// Совпадение пункта каталога без сравнения введённого параметра.
fn same_choice(a: &Kind, b: &Kind) -> bool {
    use std::mem::discriminant as tag;
    match (a, b) {
        (Kind::When(Trigger::Event(a)), Kind::When(Trigger::Event(b))) => tag(a) == tag(b),
        (Kind::When(a), Kind::When(b)) => tag(a) == tag(b),
        (Kind::If(a), Kind::If(b)) => tag(a) == tag(b),
        (Kind::Do(a), Kind::Do(b)) => tag(a) == tag(b),
        _ => false,
    }
}

// Это не временная потеря датчика: сейчас Flow не получает точных fullscreen-переходов.
fn picker_unsupported(k: &Kind) -> bool {
    matches!(k, Kind::When(Trigger::Event(
        crate::flow_when::Event::FullscreenOn | crate::flow_when::Event::FullscreenOff
    )))
}

fn when_group(k: &Kind) -> u8 {
    match k {
        Kind::When(Trigger::Event(e)) => e.group(),
        Kind::When(Trigger::Game) => 1,
        Kind::When(Trigger::LowBattery(_) | Trigger::Headphones) => 3,
        Kind::When(Trigger::Sharing) => 4,
        Kind::When(Trigger::Sunset) => 5,
        _ => 0,
    }
}

fn amount(k: &mut Kind) -> Option<(&mut u8, u8)> {
    match k {
        Kind::When(Trigger::LowBattery(v) | Trigger::Event(crate::flow_when::Event::ChargeAbove(v))) | Kind::If(Condition::OnBatteryBelow(v)) => Some((v, 1)),
        Kind::Do(Action::Brightness(v)) => Some((v, crate::flow_brightness::MIN_PERCENT)),
        Kind::Do(Action::Volume(v)) => Some((v, 0)),
        _ => None,
    }
}

fn describe(k: &Kind) -> String {
    match k {
        Kind::When(Trigger::Game) => l("Открыто окно игры", "Game window is open").into(),
        Kind::When(Trigger::LowBattery(v)) => crate::tf!("Заряд ниже {}%", "Battery below {}%", v),
        Kind::When(Trigger::Sunset) => l("После заката", "After sunset").into(),
        Kind::When(Trigger::Headphones) => l("Подключены наушники", "Headphones connected").into(),
        Kind::When(Trigger::Sharing) => l("Идёт демонстрация", "Screen is shared").into(),
        Kind::When(Trigger::Event(crate::flow_when::Event::ChargeAbove(v))) =>
            crate::tf!("Заряд достиг {}%", "Battery reached {}%", v),
        Kind::When(Trigger::Event(e)) => e.title().into(),
        Kind::If(Condition::Unplugged) => l("Без питания от сети", "Unplugged").into(),
        Kind::If(Condition::OnBatteryBelow(v)) => {
            crate::tf!("Заряд ниже {}%", "Battery below {}%", v)
        }
        Kind::Do(a) => action_name(a),
    }
}

fn action_name(a: &Action) -> String {
    match a {
        Action::HideBar => l("Скрыть бар", "Hide bar").into(),
        Action::HideDock => l("Скрыть док", "Hide dock").into(),
        Action::Quiet => l("Не беспокоить", "Do not disturb").into(),
        Action::PauseWallpaper => l("Пауза эффектов обоев", "Pause wallpaper effects").into(),
        Action::HidePhotos => l("Скрыть фото-виджеты", "Hide photo widgets").into(),
        Action::DisableAnimations => {
            l("Отключить анимации Hikari", "Disable Hikari animations").into()
        }
        Action::PowerSaver => l("Экономить заряд", "Power saver").into(),
        Action::Performance => l("Производительность", "Performance profile").into(),
        Action::Brightness(v) => crate::tf!("Яркость {}%", "Brightness {}%", v),
        Action::Volume(v) => crate::tf!("Громкость {}%", "Volume {}%", v),
        Action::StartSpotify => l("Открыть Spotify", "Open Spotify").into(),
        Action::ShowVinyl => l("Показать винил", "Show vinyl widget").into(),
        Action::NightLight => l("Ночной свет", "Night light").into(),
        Action::KeyboardLight => l("Подсветка клавиатуры", "Keyboard backlight").into(),
        Action::NightWallpaper(_) => l("Ночные обои", "Night wallpaper").into(),
        Action::Theme(_) => l("Поменять тему", "Change theme").into(),
        Action::HidePrivateWindows => l("Скрыть приватные окна", "Hide private windows").into(),
        // Не показываем содержимое импортированных произвольных команд.
        Action::Plugin(_) | Action::Shell(_) => {
            l("Неподдерживаемое действие", "Unsupported action").into()
        }
    }
}

fn outcome(result: Result<(), String>, good: &str) -> (bool, String) {
    result.map_or_else(|e| (true, e), |_| (false, good.into()))
}

fn spotify_nodes(r: &Rule) -> impl Iterator<Item = u32> + '_ {
    r.nodes
        .iter()
        .filter_map(|n| matches!(n.kind, Kind::Do(Action::StartSpotify)).then_some(n.id))
}

fn needs_local_enable(r: &Rule) -> bool {
    r.nodes.iter().any(|n| {
        matches!(
            n.kind,
            Kind::Do(Action::StartSpotify | Action::Brightness(_) | Action::Volume(_))
        )
    })
}

/// Разрешается только сохранённый выключенный сценарий, совпадающий с открытым черновиком.
fn spotify_review_key(
    draft: Option<&Rule>,
    saved: Option<&Rule>,
    revision: u64,
    node: u32,
    dirty: bool,
) -> Option<LaunchKey> {
    let (draft, saved) = (draft?, saved?);
    if revision == 0
        || dirty
        || draft.id == 0
        || draft.enabled
        || saved.enabled
        || draft != saved
        || !spotify_nodes(saved).any(|id| id == node)
    {
        return None;
    }
    Some(LaunchKey {
        rule: saved.id,
        node,
        revision,
    })
}

fn review_key(st: &State, node: u32) -> Option<LaunchKey> {
    let draft = st.flow_ui.draft.as_ref()?;
    if st.flow.needs_disable_retry(draft.id) {
        return None;
    }
    let saved = st.flow.rules.iter().find(|r| r.id == draft.id);
    spotify_review_key(
        Some(draft),
        saved,
        st.flow.revision(draft.id),
        node,
        st.flow_ui.dirty,
    )
}

fn available(st: &State, r: &Rule) -> Result<(), String> {
    let snapshot = crate::flow_platform::snapshot(st);
    for n in &r.nodes {
        if matches!(n.kind, Kind::If(Condition::Unplugged)) && snapshot.unplugged.is_none() {
            return Err(l(
                "Недоступны данные о подключении питания",
                "AC power telemetry is unavailable",
            )
            .into());
        }
        if matches!(n.kind, Kind::If(Condition::OnBatteryBelow(_))) && snapshot.battery.is_none() {
            return Err(l(
                "Недоступен уровень заряда батареи",
                "Battery charge telemetry is unavailable",
            )
            .into());
        }
        if let Kind::When(t) = &n.kind {
            if let Some(e) = crate::flow_platform::trigger_unavailable(st, t) {
                return Err(e.into());
            }
        }
        if let Kind::Do(a) = &n.kind {
            if matches!(a, Action::StartSpotify) {
                let key = LaunchKey {
                    rule: r.id,
                    node: n.id,
                    revision: st.flow.revision(r.id),
                };
                if !st.flow_launch.approved(key) {
                    return Err(l(
                        "Проверь и отдельно разреши запуск в каждом блоке Spotify.",
                        "Review and separately approve every Spotify launch node.",
                    )
                    .into());
                }
                continue;
            }
            if matches!(
                a,
                Action::Plugin(_) | Action::Shell(_) | Action::HidePrivateWindows
            ) {
                return Err(l(
                    "Есть неподдерживаемые действия",
                    "The rule contains unsupported actions",
                )
                .into());
            }
            if let Some(e) = crate::flow_platform::unavailable(st, a) {
                return Err(e.into());
            }
        }
    }
    Ok(())
}

pub(crate) fn act(a: UiAct) -> Act {
    Act::Flow(a)
}

fn destination(raw: &str) -> Result<std::path::PathBuf, String> {
    use std::path::{Component, PathBuf};
    let raw = raw.trim();
    if raw.len() > 4096 || raw.chars().any(|c| c.is_control()) {
        return Err(l("Недопустимый путь", "Invalid path").into());
    }
    let p = if let Some(rest) = raw.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(rest)
    } else {
        PathBuf::from(raw)
    };
    if !p.is_absolute()
        || p.file_name().is_none()
        || p.components().any(|c| c == Component::ParentDir)
    {
        return Err(l(
            "Укажи абсолютный путь к JSON-файлу",
            "Enter an absolute path to a JSON file",
        )
        .into());
    }
    Ok(p)
}

fn export_new(p: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::{
        fs::OpenOptions,
        io::{self, Write},
        os::unix::fs::OpenOptionsExt,
    };
    if text.len() as u64 > FILE_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Flow exceeds 256 KiB",
        ));
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()
}

fn template(i: usize) -> Rule {
    let mut r = Flow::template(i);
    // Только начальное имя новой заготовки. Имена сохранённых правил не переводим.
    if crate::i18n::en() {
        if let Some(name) = ["Gaming mode", "Battery saver", "Evening", "Music", "Screen sharing"].get(i) {
            r.name = (*name).into();
        }
    }
    if i < 5 {
        let coords = [
            (15, 35),
            (199, 35),
            (385, 35),
            (385, 145),
            (199, 145),
            (15, 145),
            (15, 223),
            (199, 223),
            (385, 223),
        ];
        for (n, (x, y)) in r.nodes.iter_mut().zip(coords) {
            n.x = x;
            n.y = y;
        }
    }
    r
}

fn toggle_rule(st: &mut State, from_local_consent: bool) -> bool {
    let Some(r) = st
        .flow_ui
        .draft
        .clone()
        .filter(|r| r.id > 0 && !st.flow_ui.dirty)
    else {
        return false;
    };
    if !st.flow.rules.iter().any(|saved| saved == &r) {
        st.flow_ui.status = Some((
            true,
            l(
                "Открой сохранённое правило снова.",
                "Reopen the saved rule.",
            )
            .into(),
        ));
        return false;
    }
    let enabling = !r.enabled && !st.flow.needs_disable_retry(r.id);
    if enabling && needs_local_enable(&r) && !from_local_consent {
        // Тестовый IPC click не включает автоматический запуск или изменения устройств.
        return false;
    }
    if !enabling {
        // Отзываем до дисковой операции: неудачная запись не оставляет право запуска.
        st.flow_launch.revoke_rule(r.id);
    }
    let result = if enabling {
        available(st, &r).and_then(|_| st.flow.set_enabled(r.id, true))
    } else {
        st.flow.set_enabled(r.id, false)
    };
    let updated = result.is_ok();
    if let Some(saved) = st.flow.rules.iter().find(|saved| saved.id == r.id) {
        st.flow_ui.set_enabled_state(saved.enabled);
    }
    st.flow_ui.status = Some(outcome(
        result,
        if enabling {
            l("Правило включено", "Rule enabled")
        } else {
            l("Правило выключено", "Rule disabled")
        },
    ));
    updated || !enabling
}

impl App {
    /// Вызывается только подтверждённым отпусканием кнопки на поверхности настроек.
    pub(crate) fn flow_ui_local_click(&mut self, action: UiAct) {
        if self.st.stab != "flow" || self.st.config_test.is_some() || self.st.locked {
            return;
        }
        if self.st.flow_ui.confirm_discard { return; }
        if let UiAct::RunManual(id) = action {
            if self.st.flow_ui.dirty || self.st.flow_ui.launch_review.is_some()
                || self.st.flow_ui.transfer.is_some() || self.st.flow_ui.preview != Preview::Closed
                || self.st.flow_ui.draft.as_ref().map(|r| r.id) != Some(id)
            {
                return;
            }
            if self.flow_run_manual(id) {
                self.st.flow_ui.status = Some((false, l("Сценарий запущен", "Rule started").into()));
            }
            self.dirty(&SKind::Settings);
            return;
        }
        let s = &mut self.st;
        match action {
            UiAct::ReviewSpotify(node) => {
                if s.flow_ui.launch_review.is_some()
                    || s.flow_ui.transfer.is_some()
                    || s.flow_ui.preview != Preview::Closed
                {
                    return;
                }
                let requested = s
                    .flow_ui
                    .selected
                    .filter(|&selected| selected == node)
                    .and_then(|_| review_key(s, node));
                if let Some(key) = requested {
                    match s.flow_launch.review(key) {
                        Ok(review) => {
                            s.flow_ui.launch_review = Some((review, Instant::now()));
                            s.flow_ui.status = None;
                            s.field_focus = None;
                            s.sscroll = (0, "flow");
                        }
                        Err(e) => s.flow_ui.status = Some((true, e.message().into())),
                    }
                }
            }
            UiAct::GrantSpotify(key) => {
                let Some((review, opened)) = s.flow_ui.launch_review.take() else {
                    return;
                };
                if opened.elapsed() > REVIEW_LIFETIME
                    || review.key() != key
                    || review_key(s, key.node) != Some(key)
                {
                    s.flow_ui.status = Some((
                        true,
                        l(
                            "Проверка устарела. Открой её снова.",
                            "Review expired or changed. Open it again.",
                        )
                        .into(),
                    ));
                } else {
                    s.flow_ui.status = Some(match s.flow_launch.approve(key, &review) {
                        Ok(()) => (
                            false,
                            l(
                                "Запуск разрешён. Правило остаётся выключенным.",
                                "Launch approved. The rule is still disabled.",
                            )
                            .into(),
                        ),
                        Err(e) => (true, e.message().into()),
                    });
                }
                s.sscroll = (0, "flow");
            }
            UiAct::EnableLocal if s.flow_ui.launch_review.is_none() => {
                if s.flow_ui
                    .draft
                    .as_ref()
                    .is_some_and(|r| !r.enabled && needs_local_enable(r))
                    && toggle_rule(s, true)
                {
                    self.flow_refresh();
                }
            }
            _ => return,
        }
        self.dirty(&SKind::Settings);
    }

    pub(crate) fn flow_ui_click(&mut self, a: UiAct) {
        if self.st.stab != "flow" || self.st.config_test.is_some() || self.st.locked {
            return;
        }
        if a.requires_local_consent() {
            return;
        }
        if self.st.flow_ui.launch_review.is_some() {
            if a == UiAct::CancelSpotify {
                self.st.flow_ui.cancel_launch_review();
                self.st.sscroll = (0, "flow");
                self.dirty(&SKind::Settings);
            }
            return;
        }
        use UiAct::*;
        let s = &mut self.st;
        if s.flow_ui.confirm_discard && !matches!(a, KeepEditing | Discard | Save) {
            return;
        }
        let mut refresh = false;
        if matches!(
            a,
            New | Template(_) | Open(_) | Import | Export | SubmitPath | CancelPath
        ) {
            s.sscroll = (0, "flow");
        }

        match a {
            New if s.flow_ui.draft.is_none() => s.flow_ui.begin(blank()),
            Template(i) if i < 5 && s.flow_ui.draft.is_none() => s.flow_ui.begin(template(i)),
            Open(id) if s.flow_ui.draft.is_none() => {
                if let Some(r) = s.flow.rules.iter().find(|r| r.id == id).cloned() {
                    s.flow_ui.begin(r);
                }
            }
            Back if s.flow_ui.draft.is_some() => {
                s.flow_ui.back();
                s.field_focus = None;
                s.sscroll = (0, "flow");
            }
            KeepEditing if s.flow_ui.confirm_discard => {
                s.flow_ui.confirm_discard = false;
            }
            Discard if s.flow_ui.confirm_discard => {
                s.flow_ui.home();
                s.field_focus = None;
                s.sscroll = (0, "flow");
            }
            FocusTitle => s.field_focus = Some(TITLE),
            FocusValue => s.field_focus = Some(VALUE),
            FocusPath => s.field_focus = Some(PATH),
            Save => {
                let leave_after_save = s.flow_ui.confirm_discard;
                s.flow_ui.confirm_discard = false;
                if let Some(r) = s.flow_ui.revision() {
                    let previous = s.flow.rules.iter().find(|saved| saved.id == r.id);
                    let retry = s.flow.needs_disable_retry(r.id);
                    if previous == Some(&r) && !retry {
                        s.flow_ui.dirty = false;
                        if leave_after_save {
                            s.flow_ui.home();
                            s.field_focus = None;
                            s.sscroll = (0, "flow");
                        }
                        s.flow_ui.status = Some((false, l("Нет изменений", "No changes").into()));
                        self.dirty(&SKind::Settings);
                        return;
                    }
                    let revision = s.flow.revision(r.id);
                    let had_grant = previous.is_some_and(|rule| {
                        spotify_nodes(rule).any(|node| {
                            s.flow_launch.approved(LaunchKey {
                                rule: r.id,
                                node,
                                revision,
                            })
                        })
                    });
                    if had_grant {
                        s.flow_launch.revoke_rule(r.id);
                        refresh = true;
                    }
                    let result = s.flow.put(r);
                    match result {
                        Ok(id) => {
                            s.flow_launch.revoke_rule(id);
                            refresh = true;
                            if let Some(saved) = s.flow.rules.iter().find(|x| x.id == id).cloned() {
                                let selected = s.flow_ui.selected;
                                s.flow_ui.begin(saved);
                                if let Some(id) = selected {
                                    s.flow_ui.select(id);
                                }
                            }
                            if leave_after_save {
                                s.flow_ui.home();
                                s.sscroll = (0, "flow");
                            }
                            s.flow_ui.status = Some((
                                false,
                                l("Сохранено, правило выключено", "Saved; rule is disabled").into(),
                            ));
                            s.field_focus = None;
                        }
                        Err(mut e) => {
                            if had_grant {
                                e.insert_str(
                                    0,
                                    l(
                                        "Разрешение Spotify отозвано. ",
                                        "Spotify approval was revoked. ",
                                    ),
                                );
                            }
                            s.flow_ui.status = Some((true, e));
                        }
                    }
                }
            }
            Enable => refresh = toggle_rule(s, false),
            AskRemove => {
                s.flow_ui.confirm_remove = true;
                s.flow_ui.status = Some((
                    true,
                    l("Удалить сохранённое правило?", "Remove the saved rule?").into(),
                ));
            }
            Remove if s.flow_ui.confirm_remove => {
                if let Some(id) = s.flow_ui.draft.as_ref().map(|r| r.id).filter(|id| *id != 0) {
                    s.flow_launch.revoke_rule(id);
                    refresh = true;
                    match s.flow.remove(id) {
                        Ok(()) => {
                            s.flow_ui.home();
                            s.field_focus = None;
                        }
                        Err(e) => {
                            if let Some(saved) = s.flow.rules.iter().find(|r| r.id == id) {
                                s.flow_ui.set_enabled_state(saved.enabled);
                            }
                            s.flow_ui.status = Some((true, e));
                        }
                    }
                }
            }
            Node(id) => {
                if s.flow_ui.link.is_some() {
                    s.flow_ui.connect(id);
                } else {
                    s.flow_ui.select(id);
                }
                s.field_focus = None;
            }
            Input(id) => {
                s.flow_ui.connect(id);
                s.field_focus = None;
            }
            Output(id, port) => {
                s.flow_ui.link = if s.flow_ui.link == Some((id, port)) {
                    None
                } else {
                    Some((id, port))
                };
                s.flow_ui.select(id);
                s.field_focus = None;
            }
            Disconnect => s.flow_ui.unplug_output(),
            AddCondition | AddAction => {
                s.field_focus = None;
                s.flow_ui.add(if a == AddCondition {
                    Kind::If(Condition::Unplugged)
                } else {
                    Kind::Do(Action::Quiet)
                });
            }
            RemoveNode => {
                s.flow_ui.remove_node();
                s.field_focus = None;
            }
            OpenPicker => {
                s.flow_ui.picker = !s.flow_ui.picker;
                s.flow_ui.pick_group = s.flow_ui.node().map_or(0, |n| when_group(&n.kind));
                s.field_focus = None;
            }
            PickGroup(i) if i < 6 && s.flow_ui.picker => s.flow_ui.pick_group = i,
            Pick(i) => s.flow_ui.pick_choice(i),
            Step(d) => {
                if let Some(n) = s.flow_ui.node_mut() {
                    if let Some((v, min)) = amount(&mut n.kind) {
                        let next = (i32::from(*v) + d).clamp(i32::from(min), 100) as u8;
                        if *v != next {
                            *v = next;
                            s.flow_ui.changed();
                        }
                    }
                }
            }
            Validate => {
                if let Some(r) = s.flow_ui.revision() {
                    s.flow_ui.status = Some(outcome(
                        r.validate(),
                        l(
                            "Связи и параметры в порядке",
                            "Links and parameters are valid",
                        ),
                    ));
                }
            }
            RunPreview => {
                s.field_focus = None;
                s.flow_ui.link = None;
                if s.flow_ui.preview == Preview::Closed {
                    s.flow_ui.preview = Preview::Open;
                    s.flow_ui.picker = false;
                } else if let Some(r) = s.flow_ui.revision() {
                    match Flow::simulate(&r, &s.flow_ui.snapshot) {
                        Ok(actions) => {
                            s.flow_ui.trace = actions;
                            s.flow_ui.preview = Preview::Result;
                            s.flow_ui.status = None;
                        }
                        Err(e) => s.flow_ui.status = Some((true, e)),
                    }
                }
            }
            ClosePreview => s.flow_ui.preview = Preview::Closed,
            ToggleSense(i) => {
                let f = match i {
                    0 => Some(&mut s.flow_ui.snapshot.game),
                    1 => Some(&mut s.flow_ui.snapshot.unplugged),
                    2 => Some(&mut s.flow_ui.snapshot.sunset),
                    3 => Some(&mut s.flow_ui.snapshot.headphones),
                    4 => Some(&mut s.flow_ui.snapshot.sharing),
                    5 => Some(&mut s.flow_ui.snapshot.event),
                    _ => None,
                };
                if let Some(f) = f {
                    *f = match f {
                        None => Some(true),
                        Some(true) => Some(false),
                        Some(false) => None,
                    };
                    s.flow_ui.preview = Preview::Open;
                    s.flow_ui.trace.clear();
                }
            }
            Battery(d) => {
                let p = s.flow_ui.snapshot.battery;
                s.flow_ui.snapshot.battery = if d == 0 {
                    None
                } else {
                    Some((i32::from(p.unwrap_or(50)) + d).clamp(0, 100) as u8)
                };
                s.flow_ui.preview = Preview::Open;
                s.flow_ui.trace.clear();
            }
            Import if s.flow_ui.draft.is_none() => {
                s.flow_ui.transfer = Some(Transfer::Import);
                s.flow_ui.path.set("");
                s.field_focus = Some(PATH);
            }
            Export => {
                if let Some(id) = s
                    .flow_ui
                    .draft
                    .as_ref()
                    .filter(|_| !s.flow_ui.dirty)
                    .map(|r| r.id)
                    .filter(|id| *id > 0)
                {
                    s.flow_ui.transfer = Some(Transfer::Export(id));
                    s.flow_ui.path.set("");
                    s.field_focus = Some(PATH);
                }
            }
            CancelPath => {
                s.flow_ui.transfer = None;
                s.field_focus = None;
            }
            SubmitPath => {
                if let (Some(t), Some(p)) =
                    (s.flow_ui.transfer, Some(destination(&s.flow_ui.path.text)))
                {
                    let result: Result<Option<u32>, String> = p.and_then(|p| match t {
                        Transfer::Import => crate::config_plan::read_bounded(&p)
                            .map_err(|e| e.to_string())
                            .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
                            .and_then(|json| s.flow.import(&json))
                            .map(Some),
                        Transfer::Export(id) => s
                            .flow
                            .export(id)
                            .and_then(|json| export_new(&p, &json).map_err(|e| e.to_string()))
                            .map(|_| None),
                    });
                    match result {
                        Ok(Some(id)) => {
                            if let Some(r) = s.flow.rules.iter().find(|r| r.id == id).cloned() {
                                s.flow_ui.begin(r);
                            }
                            s.flow_ui.status = Some((
                                false,
                                l(
                                    "Импортировано выключенным. Проверь каждое действие.",
                                    "Imported disabled. Review every action.",
                                )
                                .into(),
                            ));
                            s.field_focus = None;
                        }
                        Ok(None) => {
                            s.flow_ui.transfer = None;
                            s.flow_ui.status =
                                Some((false, l("JSON сохранён", "JSON saved").into()));
                            s.field_focus = None;
                        }
                        Err(e) => s.flow_ui.status = Some((true, e)),
                    }
                }
            }
            ClearSelection => {
                s.flow_ui.link = None;
                s.flow_ui.selected = None;
                s.flow_ui.picker = false;
                s.field_focus = None;
            }
            _ => {}
        }
        s.flow_ui.scroll_reflow.set(true);
        if refresh {
            self.flow_refresh();
        }
        self.dirty(&SKind::Settings);
    }

    pub(crate) fn flow_motion(&mut self, a: UiAct, dx: f64, dy: f64) {
        if self.st.stab != "flow" || self.st.config_test.is_some() || self.st.locked {
            return;
        }
        if self.st.flow_ui.launch_review.is_some() || self.st.flow_ui.confirm_discard {
            return;
        }
        match a {
            UiAct::Node(id) => self.st.flow_ui.move_by(id, dx, dy),
            UiAct::Output(id, port) => self.st.flow_ui.link = Some((id, port)),
            _ => return,
        }
        self.dirty(&SKind::Settings);
    }

    pub(crate) fn flow_release(&mut self, a: UiAct, to: Option<UiAct>) {
        if self.st.stab != "flow" || self.st.config_test.is_some() || self.st.locked {
            return;
        }
        self.st.flow_ui.drag = None;
        if self.st.flow_ui.confirm_discard { return; }
        if let UiAct::Output(..) = a {
            match to {
                Some(UiAct::Input(id) | UiAct::Node(id)) => self.st.flow_ui.connect(id),
                _ => self.st.flow_ui.link = None,
            }
        }
        self.dirty(&SKind::Settings);
    }

    pub(crate) fn flow_key(&mut self, e: &KeyEvent) -> bool {
        if self.st.stab != "flow" {
            return false;
        }
        if self.st.flow_ui.launch_review.is_some() {
            if e.keysym == Keysym::Escape {
                self.flow_ui_click(UiAct::CancelSpotify);
            }
            // Ни Enter, ни Ctrl+S ничего не разрешают, пока открыт просмотр.
            return true;
        }
        // Поле поиска настроек не должно отправлять стрелки и Delete на холст.
        if self.st.field_focus.is_some_and(|f| !matches!(f, TITLE | VALUE | PATH)) {
            return false;
        }
        if self.st.flow_ui.confirm_discard {
            if e.keysym == Keysym::Escape {
                self.flow_ui_click(UiAct::KeepEditing);
            }
            return true;
        }
        if self.st.flow_ui.transfer.is_some() && e.keysym == Keysym::Escape {
            self.flow_ui_click(UiAct::CancelPath);
            return true;
        }
        if self.st.flow_ui.draft.is_some() && self.st.flow_ui.transfer.is_none()
            && self.mods.ctrl && crate::keys::latin_letter(e) == Some('S')
        {
            self.flow_ui_click(UiAct::Save);
            return true;
        }
        if let Some(f @ (TITLE | VALUE | PATH)) = self.st.field_focus {
            match e.keysym {
                Keysym::Escape => {
                    if f == PATH {
                        self.flow_ui_click(UiAct::CancelPath);
                    } else {
                        self.st.field_focus = None;
                    }
                }
                Keysym::Return | Keysym::KP_Enter => {
                    if f == PATH {
                        self.flow_ui_click(UiAct::SubmitPath);
                    } else {
                        self.st.field_focus = None;
                    }
                }
                _ => {
                    let field = match f {
                        TITLE => &mut self.st.flow_ui.title,
                        VALUE => &mut self.st.flow_ui.value,
                        _ => &mut self.st.flow_ui.path,
                    };
                    let before = field.text.clone();
                    if App::edit_field(field, e, &self.mods) && field.text != before {
                        let len = match f {
                            TITLE => 80,
                            VALUE => 512,
                            _ => 4096,
                        };
                        if field.text.chars().count() > len {
                            let s: String = field.text.chars().take(len).collect();
                            field.set(&s);
                        }
                        if f == TITLE {
                            self.st.flow_ui.changed();
                        }
                        if f == VALUE {
                            self.st.flow_ui.edit_value();
                        }
                    }
                }
            }
            self.dirty(&SKind::Settings);
            return true;
        }
        if self.st.flow_ui.draft.is_none() {
            return false;
        }
        if self.st.flow_ui.transfer.is_some() { return false; }
        let d = match e.keysym {
            Keysym::Left => Some((-12, 0)),
            Keysym::Right => Some((12, 0)),
            Keysym::Up => Some((0, -12)),
            Keysym::Down => Some((0, 12)),
            _ => None,
        };
        if let (Some((dx, dy)), Some(n)) = (d, self.st.flow_ui.node()) {
            let (id, x, y) = (n.id, n.x, n.y);
            self.st.flow_ui.place(id, x + dx, y + dy);
        } else {
            match e.keysym {
                Keysym::Escape if self.st.flow_ui.link.is_some() || self.st.flow_ui.picker => {
                    self.st.flow_ui.link = None;
                    self.st.flow_ui.picker = false;
                    self.st.flow_ui.scroll_reflow.set(true);
                }
                Keysym::Escape if self.st.flow_ui.preview != Preview::Closed => {
                    self.flow_ui_click(UiAct::ClosePreview);
                }
                Keysym::Escape => self.flow_ui_click(UiAct::Back),
                Keysym::Delete if self.st.flow_ui.selected.is_some() => {
                    self.st.flow_ui.remove_node()
                }
                _ => return false,
            }
        }
        self.dirty(&SKind::Settings);
        true
    }
}
