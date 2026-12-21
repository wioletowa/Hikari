//! Flow: проверяем граф до записи; вычисление плана не запускает процессы и не меняет систему.
//! Состояние исполнения и разрешения не экспортируются вместе со сценарием.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const MAX_RULES: usize = 32;
const MAX_NODES: usize = 48;
const MAX_EDGES: usize = 80;
pub(crate) const MAX_IMPORT_BYTES: usize = 256 * 1024;
const MAX_STORE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Trigger {
    Game,
    LowBattery(u8),
    Sunset,
    Headphones,
    Sharing,
    Event(crate::flow_when::Event),
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Condition {
    Unplugged,
    OnBatteryBelow(u8),
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    HideBar,
    HideDock,
    Quiet,
    PauseWallpaper,
    HidePhotos,
    DisableAnimations,
    PowerSaver,
    Performance,
    Brightness(u8),
    Volume(u8),
    StartSpotify,
    ShowVinyl,
    NightLight,
    KeyboardLight,
    NightWallpaper(String),
    Theme(String),
    HidePrivateWindows,
    Plugin(String),
    Shell(String),
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    When(Trigger),
    If(Condition),
    Do(Action),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Port {
    Next,
    Yes,
    No,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edge {
    pub from: u32,
    pub port: Port,
    pub to: u32,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Node {
    pub id: u32,
    pub kind: Kind,
    pub x: i32,
    pub y: i32,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    #[serde(default)]
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub game: Option<bool>,
    pub battery: Option<u8>,
    pub unplugged: Option<bool>,
    pub sunset: Option<bool>,
    pub headphones: Option<bool>,
    pub sharing: Option<bool>,
    pub event: Option<bool>,
}

pub(crate) fn text_ok(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(|c| c.is_control() ||
        matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{feff}'))
}

impl Rule {
    fn is_event(&self) -> bool {
        self.nodes.iter().any(|n| matches!(&n.kind, Kind::When(Trigger::Event(_))))
    }

    fn external_denial(&self) -> Option<&'static str> {
        self.nodes.iter().find_map(|n| match &n.kind {
            Kind::Do(a) => crate::flow_external::blocked_reason(a).map(|why| why.message()),
            _ => None,
        })
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if !text_ok(&self.name, 128) {
            return Err("нужно короткое имя сценария".into());
        }
        if self.nodes.is_empty() || self.nodes.len() > MAX_NODES || self.edges.len() > MAX_EDGES {
            return Err("допустимо 1–48 блоков и до 80 связей".into());
        }
        let mut nodes = BTreeMap::new();
        let mut trigger = None;
        let mut actions = 0;
        let mut external = BTreeSet::new();
        for n in &self.nodes {
            if n.id == 0
                || nodes.insert(n.id, &n.kind).is_some()
                || !(-8192..=8192).contains(&n.x)
                || !(-8192..=8192).contains(&n.y)
            {
                return Err("повтор номера или недопустимая позиция блока".into());
            }
            match &n.kind {
                Kind::When(t) => {
                    if trigger.replace(n.id).is_some() {
                        return Err("нужен один начальный блок «Когда»".into());
                    }
                    if matches!(t, Trigger::LowBattery(0 | 101..=255)) {
                        return Err("порог заряда: 1–100%".into());
                    }
                    if let Trigger::Event(e) = t { e.validate()?; }
                }
                Kind::If(Condition::OnBatteryBelow(0 | 101..=255)) => {
                    return Err("порог заряда: 1–100%".into())
                }
                Kind::Do(a) => {
                    actions += 1;
                    match a {
                        Action::Brightness(v) | Action::Volume(v) if *v > 100 => {
                            return Err("значение должно быть 0–100%".into())
                        }
                        Action::Theme(s) | Action::Plugin(s) if !text_ok(s, 128) => {
                            return Err("недопустимое имя темы или плагина".into())
                        }
                        Action::NightWallpaper(s) if !text_ok(s, 2048) => {
                            return Err("выбери файл обоев".into())
                        }
                        Action::Shell(s) if !text_ok(s, 2048) => {
                            return Err("команда: одна видимая строка длиной до 2048 байт".into())
                        }
                        _ => {}
                    }
                    if matches!(a, Action::Shell(_) | Action::Plugin(_)) && !external.insert(a) {
                        return Err("одинаковое внешнее действие нельзя добавлять дважды".into());
                    }
                }
                _ => {}
            }
        }
        let Some(start) = trigger else {
            return Err("нет начального блока «Когда»".into());
        };
        if Self::is_event(self) && self.nodes.iter().any(|n| n.kind == Kind::Do(Action::StartSpotify)) {
            return Err(crate::i18n::select(
                "Одноразовые события не запускают внешние программы",
                "One-shot events do not launch external programs",
            ).into());
        }
        if actions == 0 {
            return Err("добавь хотя бы одно действие".into());
        }
        let mut links = BTreeSet::new();
        let mut counts: BTreeMap<u32, usize> = nodes.keys().map(|&id| (id, 0)).collect();
        for e in &self.edges {
            let Some(kind) = nodes.get(&e.from) else {
                return Err("начало связи не существует".into());
            };
            let Some(degree) = counts.get_mut(&e.to) else {
                return Err("конец связи не существует".into());
            };
            if e.from == e.to
                || e.to == start
                || !links.insert((e.from, e.port))
                || (matches!(kind, Kind::If(_)) == (e.port == Port::Next))
            {
                return Err("порт уже занят или соединение блоков недопустимо".into());
            }
            *degree += 1;
        }
        if counts.iter().any(|(&id, &n)| id != start && n == 0) {
            return Err("соедини все блоки со сценарием".into());
        }
        let mut queue = VecDeque::from([start]);
        let mut processed = 0;
        while let Some(id) = queue.pop_front() {
            processed += 1;
            for e in self.edges.iter().filter(|e| e.from == id) {
                let v = counts.get_mut(&e.to).unwrap();
                *v -= 1;
                if *v == 0 {
                    queue.push_back(e.to);
                }
            }
        }
        if processed != self.nodes.len() {
            return Err("цикл или недостижимый блок".into());
        }
        Ok(())
    }

    // Предусловие: валидный ациклический граф. При неизвестном датчике нет ветки по умолчанию.
    fn plan(&self, s: &Snapshot) -> Option<Vec<Action>> {
        let mut actions = Vec::new();
        for (_, a) in self.plan_nodes(s)? {
            if !actions.contains(&a) {
                actions.push(a);
            }
        }
        Some(actions)
    }
    fn plan_nodes(&self, s: &Snapshot) -> Option<Vec<(u32, Action)>> {
        let start = self
            .nodes
            .iter()
            .find(|n| matches!(n.kind, Kind::When(_)))?;
        let mut current = Some(start.id);
        let mut actions = vec![];
        while let Some(id) = current {
            let n = self.nodes.iter().find(|n| n.id == id)?;
            let port = match &n.kind {
                Kind::When(t) => {
                    let yes = match t {
                        Trigger::Game => s.game,
                        Trigger::LowBattery(v) => s.battery.map(|b| b < *v),
                        Trigger::Sunset => s.sunset,
                        Trigger::Headphones => s.headphones,
                        Trigger::Sharing => s.sharing,
                        Trigger::Event(_) => s.event,
                    }?;
                    if !yes {
                        return Some(vec![]);
                    }
                    Port::Next
                }
                Kind::If(c) => {
                    let b = match c {
                        Condition::Unplugged => s.unplugged,
                        Condition::OnBatteryBelow(v) => s.battery.map(|b| b < *v),
                    }?;
                    if b {
                        Port::Yes
                    } else {
                        Port::No
                    }
                }
                Kind::Do(a) => {
                    actions.push((id, a.clone()));
                    Port::Next
                }
            };
            current = self
                .edges
                .iter()
                .find(|e| e.from == id && e.port == port)
                .map(|e| e.to);
        }
        Some(actions)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Portable {
    format: String,
    version: u8,
    rule: Rule,
}

#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Db {
    version: u8,
    next: u32,
    generation: u64,
    rules: Vec<Rule>,
    revisions: BTreeMap<u32, u64>,
}
impl Db {
    fn empty() -> Self {
        Self {
            version: 1,
            next: 1,
            ..Default::default()
        }
    }
    fn check(&self) -> Result<(), String> {
        if self.version != 1
            || self.next == 0
            || self.rules.len() > MAX_RULES
            || self.revisions.len() != self.rules.len()
        {
            return Err("неизвестный или повреждённый файл Flow".into());
        }
        let mut ids = BTreeSet::new();
        for rule in &self.rules {
            if rule.id == 0
                || rule.id >= self.next
                || !ids.insert(rule.id)
                || !self
                    .revisions
                    .get(&rule.id)
                    .is_some_and(|&r| r > 0 && r <= self.generation)
            {
                return Err("повреждены идентификаторы Flow".into());
            }
            rule.validate()?;
        }
        Ok(())
    }
}
pub(crate) struct Flow {
    pub rules: Vec<Rule>,
    file: PathBuf,
    next: u32,
    generation: u64,
    revisions: BTreeMap<u32, u64>,
    pub error: Option<String>,
    previous: BTreeMap<u32, (u64, Vec<Action>)>,
    pub(crate) events: crate::flow_when::Edges,
    baseline: Db,
    unsaved_off: BTreeSet<u32>,
}

fn read_regular(path: &Path, limit: usize) -> io::Result<String> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    let m = f.metadata()?;
    if !m.is_file() || m.len() > limit as u64 {
        return Err(io::Error::other("не обычный файл или слишком большой"));
    }
    let mut s = String::new();
    f.take(limit as u64 + 1).read_to_string(&mut s)?;
    if s.len() > limit {
        return Err(io::Error::other("файл слишком большой"));
    }
    Ok(s)
}
fn load_db(path: &Path) -> Result<Db, String> {
    match read_regular(path, MAX_STORE_BYTES) {
        Ok(s) => {
            let d: Db = serde_json::from_str(&s).map_err(|e| e.to_string())?;
            d.check()?;
            Ok(d)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Db::empty()),
        Err(e) => Err(e.to_string()),
    }
}
impl Flow {
    pub(crate) fn load(path: PathBuf) -> Self {
        let (mut db, error) = match load_db(&path) {
            Ok(db) => (db, None),
            Err(e) => (Db::empty(), Some(e)),
        };
        let baseline = db.clone();
        // Даже вручную подменённый enabled не служит разрешением; не меняем файл на старте.
        for rule in &mut db.rules {
            if rule.external_denial().is_some()
                || rule.nodes.iter().any(|n| {
                    matches!(
                        n.kind,
                        Kind::Do(Action::StartSpotify | Action::Volume(_) | Action::Brightness(_))
                    )
                })
            {
                rule.enabled = false;
            }
        }
        Self {
            rules: db.rules,
            file: path,
            next: db.next,
            generation: db.generation,
            revisions: db.revisions,
            error,
            previous: BTreeMap::new(),
            events: Default::default(),
            baseline,
            unsaved_off: BTreeSet::new(),
        }
    }
    pub(crate) fn needs_disable_retry(&self, id: u32) -> bool {
        self.unsaved_off.contains(&id)
    }
    pub(crate) fn revision(&self, id: u32) -> u64 {
        self.revisions.get(&id).copied().unwrap_or(0)
    }
    fn db(&self) -> Db {
        Db {
            version: 1,
            next: self.next,
            generation: self.generation,
            rules: self.rules.clone(),
            revisions: self.revisions.clone(),
        }
    }
    fn save(&mut self, mut db: Db) -> Result<(), String> {
        if self.error.is_some() {
            return Err("файл Flow повреждён: ничего не перезаписано".into());
        }
        let dir = self.file.parent().ok_or("нет папки Flow")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(".flow-v1.lock"))
            .map_err(|e| e.to_string())?;
        if !lock.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("неверный файл блокировки Flow".into());
        }
        lock.try_lock()
            .map_err(|_| "Flow сохраняется в другом окне; повтори позже".to_string())?;
        let current = load_db(&self.file)?;
        if current != self.baseline {
            return Err("сценарии изменены в другой копии hikari; открой настройки заново после перезапуска".into());
        }
        db.generation = self
            .generation
            .checked_add(1)
            .ok_or("исчерпан номер редакции")?;
        db.check()?;
        let data = serde_json::to_vec(&db).map_err(|e| e.to_string())?;
        if data.len() > MAX_STORE_BYTES {
            return Err("хранилище Flow заполнено".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        tmp.write_all(&data)
            .and_then(|_| tmp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        tmp.persist(&self.file).map_err(|e| e.to_string())?;
        // rename уже завершён: состояние в памяти обязано ему соответствовать.
        let _ = File::open(dir).and_then(|f| f.sync_all());
        self.unsaved_off.clear();
        self.baseline = db.clone();
        self.rules = db.rules;
        self.revisions = db.revisions;
        self.next = db.next;
        self.generation = db.generation;
        Ok(())
    }
    pub(crate) fn put(&mut self, mut rule: Rule) -> Result<u32, String> {
        rule.validate()?;
        rule.enabled = false;
        let mut db = self.db();
        if rule.id == 0 {
            if db.rules.len() >= MAX_RULES {
                return Err("лимит: 32 сценария".into());
            }
            rule.id = db.next;
            db.next = db.next.checked_add(1).ok_or("исчерпаны номера сценариев")?;
            db.rules.push(rule.clone());
        } else {
            *db.rules
                .iter_mut()
                .find(|r| r.id == rule.id)
                .ok_or("нет сценария")? = rule.clone();
        }
        db.revisions.insert(
            rule.id,
            self.generation.checked_add(1).ok_or("исчерпаны редакции")?,
        );
        self.save(db)?;
        self.previous.remove(&rule.id);
        self.events.remove(rule.id);
        Ok(rule.id)
    }
    pub(crate) fn remove(&mut self, id: u32) -> Result<(), String> {
        let mut db = self.db();
        if db.revisions.remove(&id).is_none() {
            return Err("нет сценария".into());
        }
        db.rules.retain(|r| r.id != id);
        if let Err(e) = self.save(db) {
            self.disable_locally(id);
            return Err(format!(
                "Сценарий остановлен в этом сеансе, но удаление не записано: {e}"
            ));
        }
        self.previous.remove(&id);
        self.events.remove(id);
        Ok(())
    }
    fn disable_locally(&mut self, id: u32) {
        if let Some(r) = self.rules.iter_mut().find(|r| r.id == id) {
            r.enabled = false;
        }
        self.previous.remove(&id);
        self.events.remove(id);
        self.unsaved_off.insert(id);
    }
    pub(crate) fn set_enabled(&mut self, id: u32, on: bool) -> Result<(), String> {
        let mut db = self.db();
        let r = db
            .rules
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or("нет сценария")?;
        if on {
            if let Some(reason) = r.external_denial() {
                return Err(reason.into());
            }
        }
        if r.enabled == on && !self.unsaved_off.contains(&id) {
            return Ok(());
        }
        if on {
            r.validate()?;
        }
        r.enabled = on;
        if let Err(e) = self.save(db) {
            if !on {
                self.disable_locally(id);
                return Err(format!(
                    "Отключено в этом сеансе, но настройка не сохранена: {e}"
                ));
            }
            return Err(e);
        }
        if !on {
            self.previous.remove(&id);
        }
        self.events.remove(id);
        Ok(())
    }
    pub(crate) fn export(&self, id: u32) -> Result<String, String> {
        let mut rule = self
            .rules
            .iter()
            .find(|r| r.id == id)
            .ok_or("нет сценария")?
            .clone();
        rule.id = 0;
        rule.enabled = false;
        serde_json::to_string_pretty(&Portable {
            format: "hikari-flow".into(),
            version: 1,
            rule,
        })
        .map_err(|e| e.to_string())
    }
    pub(crate) fn import(&mut self, json: &str) -> Result<u32, String> {
        if json.len() > MAX_IMPORT_BYTES {
            return Err("сценарий больше 256 КиБ".into());
        }
        let mut p: Portable =
            serde_json::from_str(json).map_err(|e| format!("неверный файл Flow: {e}"))?;
        if p.format != "hikari-flow" || p.version != 1 {
            return Err("неподдерживаемая версия Flow".into());
        }
        p.rule.id = 0;
        p.rule.enabled = false;
        self.put(p.rule)
    }
    pub(crate) fn simulate(rule: &Rule, s: &Snapshot) -> Result<Vec<Action>, String> {
        rule.validate()?;
        rule.plan(s).ok_or_else(|| "нет данных от датчика".into())
    }
    /// One-shot edges are not inferred from held privacy levels. Preserve unknown telemetry as
    /// unknown, and distinguish two visually identical launch nodes on different branches.
    pub(crate) fn rule_event(rule: &Rule) -> Option<&crate::flow_when::Event> {
        rule.nodes.iter().find_map(|node| match &node.kind {
            Kind::When(Trigger::Event(event)) => Some(event),
            _ => None,
        })
    }

    fn rule_facts(&self, rule: &Rule, facts: &Snapshot) -> Snapshot {
        let mut own = facts.clone();
        if Self::rule_event(rule).is_some() {
            own.event = Some(self.events.level(rule.id, self.revision(rule.id), std::time::Instant::now()));
        }
        own
    }

    pub(crate) fn spotify_levels(
        &self,
        facts: &Snapshot,
    ) -> Vec<(crate::flow_launch::Key, Option<bool>)> {
        let mut out = Vec::new();
        for rule in self.rules.iter().filter(|r| r.enabled) {
            if !rule
                .nodes
                .iter()
                .any(|n| n.kind == Kind::Do(Action::StartSpotify))
            {
                continue;
            }
            let plan = rule
                .external_denial()
                .is_none()
                .then(|| rule.plan_nodes(&self.rule_facts(rule, facts)))
                .flatten();
            for n in rule
                .nodes
                .iter()
                .filter(|n| n.kind == Kind::Do(Action::StartSpotify))
            {
                let key = crate::flow_launch::Key {
                    rule: rule.id,
                    node: n.id,
                    revision: self.revision(rule.id),
                };
                out.push((
                    key,
                    plan.as_ref()
                        .map(|actions| actions.iter().any(|(id, _)| *id == n.id)),
                ));
            }
        }
        out
    }
    pub(crate) fn reconcile(&mut self, s: &Snapshot) -> Vec<(u32, Action)> {
        let mut out = vec![];
        self.previous
            .retain(|id, _| self.rules.iter().any(|r| r.id == *id && r.enabled));
        for r in self
            .rules
            .iter()
            .filter(|r| r.enabled && r.external_denial().is_none())
        {
            let rev = self.revision(r.id);
            let facts = self.rule_facts(r, s);
            let held = self.previous.entry(r.id).or_insert((rev, vec![]));
            if rev != held.0 {
                *held = (rev, vec![]);
            }
            if let Some(plan) = r.plan(&facts) {
                held.1 = plan;
            } else if Self::rule_event(r).is_some() {
                held.1.clear();
            }
            out.extend(held.1.iter().cloned().map(|a| (r.id, a)));
        }
        out
    }
    pub(crate) fn template(index: usize) -> Rule {
        use Action::*;
        let (name, t, c, acts): (&str, Trigger, Option<Condition>, Vec<Action>) = match index {
            0 => (
                "Игровой режим",
                Trigger::Game,
                None,
                vec![HideBar, HideDock, Quiet, PauseWallpaper],
            ),
            1 => (
                "Экономия батареи",
                Trigger::LowBattery(20),
                Some(Condition::Unplugged),
                vec![DisableAnimations],
            ),
            2 => ("Вечер", Trigger::Sunset, None, vec![NightLight]),
            3 => ("Музыка", Trigger::Headphones, None, vec![ShowVinyl]),
            _ => (
                "Начало трансляции",
                Trigger::Sharing,
                None,
                vec![HidePhotos, Quiet],
            ),
        };
        let mut kinds = vec![Kind::When(t)];
        if let Some(c) = c {
            kinds.push(Kind::If(c));
        }
        kinds.extend(acts.into_iter().map(Kind::Do));
        let nodes: Vec<_> = kinds
            .into_iter()
            .enumerate()
            .map(|(i, kind)| Node {
                id: i as u32 + 1,
                kind,
                x: 16 + 158 * (i as i32 % 3),
                y: 24 + 85 * (i as i32 / 3),
            })
            .collect();
        let edges = nodes
            .windows(2)
            .map(|p| Edge {
                from: p[0].id,
                to: p[1].id,
                port: if matches!(p[0].kind, Kind::If(_)) {
                    Port::Yes
                } else {
                    Port::Next
                },
            })
            .collect();
        Rule {
            id: 0,
            name: name.into(),
            enabled: false,
            nodes,
            edges,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("hikari/flow-v1.json")
    }
    fn rule0() -> Rule {
        Flow::template(0)
    }
    #[test]
    fn templates_are_valid_off_and_connected() {
        for i in 0..5 {
            let r = Flow::template(i);
            assert!(!r.enabled);
            assert_eq!(r.id, 0);
            r.validate().unwrap();
        }
    }
    #[test]
    fn off_cold_start_does_not_create_any_directory_or_file() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Flow::load(file(&d));
        assert!(f.error.is_none());
        assert!(f.rules.is_empty());
        assert!(f.reconcile(&Snapshot::default()).is_empty());
        assert!(!file(&d).parent().unwrap().exists());
    }
    #[test]
    fn no_branch_works_and_unknown_doesnt_choose_no() {
        let mut r = Flow::template(1);
        r.nodes.push(Node {
            id: 30,
            kind: Kind::Do(Action::Quiet),
            x: 200,
            y: 40,
        });
        r.edges.push(Edge {
            from: 2,
            port: Port::No,
            to: 30,
        });
        let mut s = Snapshot {
            battery: Some(19),
            ..Default::default()
        };
        assert!(Flow::simulate(&r, &s).is_err());
        s.unplugged = Some(false);
        assert_eq!(Flow::simulate(&r, &s).unwrap(), vec![Action::Quiet]);
        s.unplugged = Some(true);
        assert_eq!(
            Flow::simulate(&r, &s).unwrap(),
            vec![Action::DisableAnimations]
        );
        s.battery = Some(20);
        assert!(Flow::simulate(&r, &s).unwrap().is_empty());
    }
    #[test]
    fn cycles_duplicates_unreachable_missing_port_invalid_bounds_rejected() {
        let r = rule0();
        for f in [0, 1, 2, 3, 4, 5, 6, 7, 8] {
            let mut r = r.clone();
            match f {
                0 => r.edges[0].to = r.nodes[0].id,
                1 => r.edges.push(r.edges[0].clone()),
                2 => {
                    r.edges.remove(0);
                }
                3 => r.edges[0].port = Port::Yes,
                4 => r.nodes[1].id = r.nodes[0].id,
                5 => r.nodes[1].x = i32::MIN,
                6 => r.nodes[0].kind = Kind::When(Trigger::LowBattery(150)),
                7 => r.nodes[1].kind = Kind::Do(Action::Volume(255)),
                _ => r.nodes[1].kind = Kind::Do(Action::Shell("show\u{202e}different text".into())),
            }
            assert!(r.validate().is_err(), "{f}");
        }
        let mut r = r.clone();
        r.edges.push(Edge {
            from: r.nodes.last().unwrap().id,
            port: Port::Next,
            to: r.nodes[1].id,
        });
        assert!(r.validate().is_err());
    }
    #[test]
    fn imports_get_new_identity_disabled_and_no_grants() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Flow::load(file(&d));
        let mut r = Flow::template(4);
        r.enabled = true;
        let one = f.put(r).unwrap();
        assert!(!f.rules[0].enabled);
        f.set_enabled(one, true).unwrap();
        let mut e: serde_json::Value = serde_json::from_str(&f.export(one).unwrap()).unwrap();
        assert_eq!(e["rule"]["id"], 0);
        assert_eq!(e["rule"]["enabled"], false);
        e["rule"]["enabled"] = true.into();
        e["rule"]["id"] = one.into();
        let two = f.import(&e.to_string()).unwrap();
        assert_ne!(one, two);
        assert!(!f.rules[1].enabled);
        e["rule"]["grants"] = true.into();
        assert!(f.import(&e.to_string()).is_err());
        e.as_object_mut().unwrap().remove("rule");
        assert!(f.import(&e.to_string()).is_err());
    }
    #[test]
    fn active_sharing_holds_on_unknown_but_never_arms_from_unknown() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Flow::load(file(&d));
        let id = f.put(Flow::template(4)).unwrap();
        f.set_enabled(id, true).unwrap();
        assert!(f.reconcile(&Snapshot::default()).is_empty());
        let s = Snapshot {
            sharing: Some(true),
            ..Default::default()
        };
        let active = f.reconcile(&s);
        assert_eq!(active, vec![(id, Action::HidePhotos), (id, Action::Quiet)]);
        for _ in 0..100 {
            assert_eq!(f.reconcile(&s), active);
        }
        assert_eq!(f.reconcile(&Snapshot::default()), active);
        assert!(f
            .reconcile(&Snapshot {
                sharing: Some(false),
                ..Default::default()
            })
            .is_empty());
        f.set_enabled(id, false).unwrap();
        assert!(f.reconcile(&s).is_empty());
        f.set_enabled(id, true).unwrap();
        assert_eq!(f.reconcile(&s), active);
        f.remove(id).unwrap();
        assert!(f.reconcile(&s).is_empty());
    }
    #[test]
    fn edit_revision_never_reusable_even_after_revert_or_remove() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Flow::load(file(&d));
        let id = f.put(rule0()).unwrap();
        let first = f.revision(id);
        f.set_enabled(id, true).unwrap();
        assert_eq!(first, f.revision(id));
        let mut r = f.rules[0].clone();
        r.name.push_str(" 2");
        f.put(r.clone()).unwrap();
        assert!(!f.rules[0].enabled);
        assert!(f.revision(id) > first);
        let second = f.revision(id);
        r.name = rule0().name;
        f.put(r).unwrap();
        assert!(f.revision(id) > second);
        let mut reloaded = Flow::load(file(&d));
        assert_eq!(reloaded.revision(id), f.revision(id));
        reloaded.remove(id).unwrap();
        let next = reloaded.put(rule0()).unwrap();
        assert!(next > id);
    }
    #[test]
    fn corrupted_or_concurrently_modified_store_never_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let mut a = Flow::load(file(&d));
        let mut b = Flow::load(file(&d));
        let id = a.put(rule0()).unwrap();
        assert!(b.put(Flow::template(3)).is_err());
        let mut c = Flow::load(file(&d));
        assert_eq!(c.rules.len(), 1);
        assert_eq!(c.rules[0].id, id);
        std::fs::write(file(&d), b"broken").unwrap();
        assert!(c.remove(id).is_err());
        let mut c = Flow::load(file(&d));
        assert!(c.error.is_some());
        assert!(c.put(rule0()).is_err());
        assert_eq!(std::fs::read(file(&d)).unwrap(), b"broken");
    }
    #[test]
    fn oversized_import_format_version_and_graph_limits() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Flow::load(file(&d));
        assert!(f.import(&" ".repeat(MAX_IMPORT_BYTES + 1)).is_err());
        let id = f.put(rule0()).unwrap();
        let json = f.export(id).unwrap();
        let mut e: serde_json::Value = serde_json::from_str(&json).unwrap();
        e["version"] = 2.into();
        assert!(f.import(&e.to_string()).is_err());
        let mut r = rule0();
        r.nodes.resize(49, r.nodes[0].clone());
        assert!(r.validate().is_err());
    }
}

#[cfg(test)]
mod import_safety {
    use super::*;
    #[test]
    fn embedded_shell_or_plugin_cannot_arm_an_otherwise_native_graph() {
        let d = tempfile::tempdir().unwrap();
        for (i, act) in [
            Action::Shell("echo no".into()),
            Action::Plugin("unknown".into()),
        ]
        .into_iter()
        .enumerate()
        {
            let path = d.path().join(format!("case-{i}/flow-v1.json"));
            let mut f = Flow::load(path.clone());
            let mut r = Flow::template(4);
            r.nodes[1].kind = Kind::Do(act);
            let id = f.put(r).unwrap();
            assert!(f.set_enabled(id, true).is_err());
            let mut raw: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            raw["rules"][0]["enabled"] = true.into();
            std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
            let mut f = Flow::load(path);
            assert!(!f.rules[0].enabled);
            assert!(f
                .reconcile(&Snapshot {
                    sharing: Some(true),
                    ..Default::default()
                })
                .is_empty());
        }
    }
}

#[cfg(test)]
mod manual_disk_edit {
    use super::*;
    #[test]
    fn edit_without_advanced_generation_is_not_clobbered() {
        let d = tempfile::tempdir().unwrap();
        let pathname = d.path().join("flow-v1.json");
        let mut f = Flow::load(pathname.clone());
        let id = f.put(Flow::template(0)).unwrap();
        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&pathname).unwrap()).unwrap();
        raw["rules"][0]["name"] = "user renamed".into();
        let bytes = serde_json::to_vec(&raw).unwrap();
        std::fs::write(&pathname, &bytes).unwrap();
        assert!(f.remove(id).is_err());
        assert_eq!(std::fs::read(&pathname).unwrap(), bytes);
        let fresh = Flow::load(pathname);
        assert_eq!(fresh.rules[0].name, "user renamed");
    }
}

#[cfg(test)]
mod local_actions_tests {
    use super::*;
    #[test]
    fn failed_disable_releases_now_and_can_be_retried() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Flow::load(d.path().join("flow-v1.json"));
        let id = f.put(Flow::template(4)).unwrap();
        f.set_enabled(id, true).unwrap();
        let active = Snapshot {
            sharing: Some(true),
            ..Default::default()
        };
        assert!(!f.reconcile(&active).is_empty());
        let lock = File::open(d.path().join(".flow-v1.lock")).unwrap();
        lock.lock().unwrap();
        assert!(f.set_enabled(id, false).is_err());
        assert!(f.reconcile(&active).is_empty());
        assert!(Flow::load(d.path().join("flow-v1.json")).rules[0].enabled);
        drop(lock);
        f.set_enabled(id, false).unwrap();
        assert!(!Flow::load(d.path().join("flow-v1.json")).rules[0].enabled);
    }
    #[test]
    fn two_launch_nodes_do_not_share_edges_or_persist_consent() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("flow-v1.json");
        let mut f = Flow::load(path.clone());
        let mut r = Flow::template(1);
        r.nodes[2].kind = Kind::Do(Action::StartSpotify);
        r.nodes.push(Node {
            id: 7,
            x: 20,
            y: 160,
            kind: Kind::Do(Action::StartSpotify),
        });
        r.edges.push(Edge {
            from: 2,
            port: Port::No,
            to: 7,
        });
        let id = f.put(r).unwrap();
        f.set_enabled(id, true).unwrap();
        let mut s = Snapshot {
            battery: Some(10),
            unplugged: Some(true),
            ..Default::default()
        };
        let levels = |f: &Flow, s: &Snapshot| {
            f.spotify_levels(s)
                .into_iter()
                .map(|(k, l)| (k.node, l))
                .collect::<Vec<_>>()
        };
        assert_eq!(levels(&f, &s), vec![(3, Some(true)), (7, Some(false))]);
        s.unplugged = Some(false);
        assert_eq!(levels(&f, &s), vec![(3, Some(false)), (7, Some(true))]);
        s.unplugged = None;
        assert_eq!(levels(&f, &s), vec![(3, None), (7, None)]);
        assert!(
            !Flow::load(path).rules[0].enabled,
            "no approval survives restart"
        );
    }
}

#[cfg(test)]
mod hardware_consent_tests {
    use super::*;
    #[test]
    fn neither_native_level_action_survives_restart_or_import_armed() {
        let d = tempfile::tempdir().unwrap();
        for (index, action) in [Action::Volume(45), Action::Brightness(30)]
            .into_iter()
            .enumerate()
        {
            let path = d.path().join(format!("case-{index}/flow.json"));
            let mut f = Flow::load(path.clone());
            let mut r = Flow::template(4);
            r.nodes[1].kind = Kind::Do(action);
            let id = f.put(r).unwrap();
            f.set_enabled(id, true).unwrap();
            assert!(f.rules[0].enabled);
            let mut f = Flow::load(path);
            assert!(!f.rules[0].enabled);
            let mut exported: serde_json::Value =
                serde_json::from_str(&f.export(id).unwrap()).unwrap();
            exported["rule"]["enabled"] = true.into();
            let imported = f.import(&exported.to_string()).unwrap();
            assert!(f.rules.iter().any(|r| r.id == imported && !r.enabled));
        }
    }
    #[test]
    fn secretly_enabled_denied_external_graph_cannot_report_one_shot_level() {
        let d = tempfile::tempdir().unwrap();
        let mut f = Flow::load(d.path().join("flow.json"));
        let mut r = Flow::template(4);
        r.nodes[1].kind = Kind::Do(Action::StartSpotify);
        r.nodes[2].kind = Kind::Do(Action::Plugin("untrusted".into()));
        let _id = f.put(r).unwrap();
        // Simulate an in-memory programming error, not a bypass in the supported loader.
        f.rules[0].enabled = true;
        let s = Snapshot {
            sharing: Some(true),
            ..Default::default()
        };
        assert!(f.reconcile(&s).is_empty());
        assert_eq!(f.spotify_levels(&s)[0].1, None);
    }
}
