//! Автоматизация: список простых правил «когда · если · сделать».
//! Правило — триггер (состояние или событие), условия (все сразу) и действия двух видов:
//! «на это время» (накладываются поверх настроек и снимаются сами) и «один раз».
//! Хранятся в hikari/flow-rules.json; старый граф (flow-v1.json) не читается и не трогается.
use crate::flow_when::{Cond, Event};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::SystemTime;

pub(crate) const MAX_RULES: usize = 32;
pub(crate) const MAX_CONDS: usize = 6;
pub(crate) const MAX_HOLDS: usize = 12;
pub(crate) const MAX_ONCE: usize = 6;
const MAX_FILE: u64 = 512 * 1024;
const FILE: &str = "hikari/flow-rules.json";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Trigger {
    State(Cond),
    Event(Event),
}

/// Действие «на это время»: снимается, когда правило перестало быть верным.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Hold {
    HideBar,
    HideDock,
    Quiet,
    PauseWallpaper,
    NoAnimations,
    NightLight,
    HidePhotos,
    ShowVinyl,
    PowerSaver,
    Performance,
    Volume { pct: u8 },
    Brightness { pct: u8 },
}

/// Действие «один раз».
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Once {
    /// id файла .desktop установленной программы
    Launch { app: String },
    Wallpaper { path: String },
    Notify { text: String },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Rule {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    pub when: Trigger,
    #[serde(default)]
    pub only: Vec<Cond>,
    #[serde(default)]
    pub holds: Vec<Hold>,
    #[serde(default)]
    pub once: Vec<Once>,
}

impl Hold {
    pub(crate) fn catalog() -> Vec<Hold> {
        use Hold::*;
        vec![
            HideBar,
            HideDock,
            Quiet,
            PauseWallpaper,
            NoAnimations,
            NightLight,
            HidePhotos,
            ShowVinyl,
            PowerSaver,
            Performance,
            Volume { pct: 30 },
            Brightness { pct: 40 },
        ]
    }

    pub(crate) fn key(&self) -> &'static str {
        use Hold::*;
        match self {
            HideBar => "hide_bar",
            HideDock => "hide_dock",
            Quiet => "quiet",
            PauseWallpaper => "pause_wallpaper",
            NoAnimations => "no_animations",
            NightLight => "night_light",
            HidePhotos => "hide_photos",
            ShowVinyl => "show_vinyl",
            PowerSaver => "power_saver",
            Performance => "performance",
            Volume { .. } => "volume",
            Brightness { .. } => "brightness",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Hold> {
        Self::catalog().into_iter().find(|h| h.key() == key)
    }

    pub(crate) fn title(&self) -> &'static str {
        use Hold::*;
        match self {
            HideBar => "спрятать бар",
            HideDock => "спрятать док",
            Quiet => "уведомления только в историю",
            PauseWallpaper => "остановить живые обои",
            NoAnimations => "без анимаций",
            NightLight => "ночной свет",
            HidePhotos => "спрятать фото-виджеты",
            ShowVinyl => "показать карточку музыки",
            PowerSaver => "экономия энергии",
            Performance => "производительность",
            Volume { .. } => "громкость",
            Brightness { .. } => "яркость",
        }
    }

    fn sanitize(&mut self) {
        match self {
            Hold::Volume { pct } => *pct = (*pct).min(100),
            Hold::Brightness { pct } => *pct = (*pct).clamp(10, 100),
            _ => {}
        }
    }
}

impl Once {
    pub(crate) fn catalog() -> Vec<Once> {
        vec![
            Once::Launch { app: String::new() },
            Once::Wallpaper { path: String::new() },
            Once::Notify { text: String::new() },
        ]
    }

    pub(crate) fn key(&self) -> &'static str {
        match self {
            Once::Launch { .. } => "launch",
            Once::Wallpaper { .. } => "wallpaper",
            Once::Notify { .. } => "notify",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Once> {
        Self::catalog().into_iter().find(|o| o.key() == key)
    }

    pub(crate) fn title(&self) -> &'static str {
        match self {
            Once::Launch { .. } => "запустить программу",
            Once::Wallpaper { .. } => "поменять обои",
            Once::Notify { .. } => "показать уведомление",
        }
    }

    fn problem(&self) -> Option<&'static str> {
        match self {
            Once::Launch { app } if app.is_empty() => Some("выбери программу"),
            Once::Wallpaper { path } if path.trim().is_empty() => Some("выбери обои"),
            Once::Notify { text } if text.trim().is_empty() => Some("напиши текст уведомления"),
            _ => None,
        }
    }

    fn sanitize(&mut self) {
        let (s, max) = match self {
            Once::Launch { app } => (app, 256),
            Once::Wallpaper { path } => (path, 4096),
            Once::Notify { text } => (text, 300),
        };
        if s.len() > max {
            let mut end = max;
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            s.truncate(end);
        }
    }
}

impl Rule {
    pub(crate) fn new(name: &str, when: Trigger) -> Self {
        Self { id: 0, name: name.into(), enabled: false, when, only: vec![], holds: vec![], once: vec![] }
    }

    pub(crate) fn event(&self) -> Option<&Event> {
        match &self.when {
            Trigger::Event(e) => Some(e),
            Trigger::State(_) => None,
        }
    }

    /// Чего не хватает правилу, чтобы его включить (по-русски, перевод — по таблице).
    pub(crate) fn problem(&self) -> Option<&'static str> {
        let when = match &self.when {
            Trigger::State(c) => c.problem(),
            Trigger::Event(e) => e.problem(),
        };
        when.or_else(|| self.only.iter().find_map(Cond::problem))
            .or_else(|| self.once.iter().find_map(Once::problem))
            .or_else(|| (self.holds.is_empty() && self.once.is_empty()).then_some("добавь действие"))
    }

    /// Приводит значения к допустимым: файл мог быть поправлен руками.
    pub(crate) fn sanitize(&mut self) {
        let mut name: String = self.name.chars().filter(|c| !c.is_control()).take(60).collect();
        if name.trim().is_empty() {
            name = "правило".into();
        }
        self.name = name;
        match &mut self.when {
            Trigger::State(c) => c.sanitize(),
            Trigger::Event(e) => {
                e.sanitize();
                // у события нет «пока»: оно длится мгновение
                self.holds.clear();
            }
        }
        self.only.truncate(MAX_CONDS);
        self.only.iter_mut().for_each(Cond::sanitize);
        let mut seen = vec![];
        self.holds.retain(|h| {
            let fresh = !seen.contains(&h.key());
            seen.push(h.key());
            fresh
        });
        self.holds.truncate(MAX_HOLDS);
        self.holds.iter_mut().for_each(Hold::sanitize);
        self.once.truncate(MAX_ONCE);
        self.once.iter_mut().for_each(Once::sanitize);
        if self.problem().is_some() {
            self.enabled = false;
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Store {
    version: u8,
    next: u32,
    rules: Vec<Rule>,
}

/// Состояние правила в памяти: как давно верно, когда сработало.
#[derive(Clone, Debug, Default)]
pub(crate) struct Live {
    /// последнее известное значение «триггер и условия верны»
    pub active: Option<bool>,
    /// действия «на это время» сейчас наложены
    pub held: bool,
    /// последнее наблюдение события (счётчик или номер минуты)
    seen: Option<u64>,
    pub fired: Option<SystemTime>,
}

/// Что движку известно о мире на этом шаге.
pub(crate) struct Inputs<'a> {
    pub cond: &'a dyn Fn(&Cond) -> Option<bool>,
    /// событие как растущий счётчик / номер минуты; 0 — сейчас не происходит, None — неизвестно
    pub event: &'a dyn Fn(&Event) -> Option<u64>,
    /// правила, запущенные вручную с прошлого шага
    pub manual: &'a [u32],
    /// идёт настоящий вход в сессию: уже верные правила «один раз» тоже срабатывают
    pub login: bool,
    /// предпросмотр настроек, экранное время: «один раз» не выполняется
    pub blocked: bool,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Step {
    pub holds: Vec<(u32, Hold)>,
    pub once: Vec<(u32, String, Once)>,
}

fn all(values: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    let mut known = true;
    for v in values {
        match v {
            Some(false) => return Some(false),
            None => known = false,
            Some(true) => {}
        }
    }
    known.then_some(true)
}

pub(crate) struct Flow {
    pub rules: Vec<Rule>,
    next: u32,
    file: PathBuf,
    /// файл не читается: ничего не перезаписываем
    pub error: Option<String>,
    pub live: BTreeMap<u32, Live>,
    login_at: Option<std::time::Instant>,
}

impl Flow {
    pub(crate) fn load_default() -> Self {
        Self::load(crate::config::config_dir().join(FILE))
    }

    /// Пустая заглушка без файла: на время шага, пока настоящий Flow вынут из State.
    pub(crate) fn detached() -> Self {
        Self { rules: vec![], next: 1, file: PathBuf::new(), error: Some(String::new()), live: BTreeMap::new(), login_at: None }
    }

    pub(crate) fn load(file: PathBuf) -> Self {
        let mut flow = Self { rules: vec![], next: 1, file, error: None, live: BTreeMap::new(), login_at: None };
        let read = std::fs::metadata(&flow.file).and_then(|m| {
            if m.len() > MAX_FILE {
                Err(std::io::Error::other("файл больше 512 КиБ"))
            } else {
                std::fs::read_to_string(&flow.file)
            }
        });
        match read {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => flow.error = Some(e.to_string()),
            Ok(text) => match serde_json::from_str::<Store>(&text) {
                Ok(store) if store.version == 2 => {
                    let mut ids = std::collections::BTreeSet::new();
                    for mut r in store.rules.into_iter().take(MAX_RULES) {
                        if r.id == 0 || !ids.insert(r.id) {
                            continue;
                        }
                        r.sanitize();
                        flow.rules.push(r);
                    }
                    flow.next = store.next.max(ids.last().map_or(1, |m| m + 1));
                }
                Ok(_) => flow.error = Some("неизвестная версия файла".into()),
                Err(e) => flow.error = Some(e.to_string()),
            },
        }
        flow
    }

    pub(crate) fn save(&self) -> Result<(), String> {
        if let Some(e) = &self.error {
            return Err(crate::tf!(
                "файл правил не читается ({}): он не будет перезаписан",
                "the rules file cannot be read ({}): it will not be overwritten",
                e
            ));
        }
        let dir = self.file.parent().ok_or("нет папки")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let store = Store { version: 2, next: self.next, rules: self.rules.clone() };
        let data = serde_json::to_vec_pretty(&store).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        tmp.write_all(&data).and_then(|_| tmp.as_file().sync_all()).map_err(|e| e.to_string())?;
        tmp.persist(&self.file).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub(crate) fn rule(&self, id: u32) -> Option<&Rule> {
        self.rules.iter().find(|r| r.id == id)
    }

    /// Правка правила: значения приводятся к допустимым, его прошлое состояние забывается.
    pub(crate) fn edit(&mut self, id: u32, f: impl FnOnce(&mut Rule)) -> Result<(), String> {
        let r = self.rules.iter_mut().find(|r| r.id == id).ok_or("нет правила")?;
        let before = r.clone();
        f(r);
        r.id = id;
        r.sanitize();
        if *r == before {
            return Ok(());
        }
        let keep_enabled = r.enabled == before.enabled;
        if !keep_enabled || r.when != before.when || r.only != before.only {
            self.live.remove(&id);
        }
        self.save()
    }

    pub(crate) fn add(&mut self, mut rule: Rule) -> Result<u32, String> {
        if self.rules.len() >= MAX_RULES {
            return Err(crate::tf!("не больше {} правил", "at most {} rules", MAX_RULES));
        }
        rule.id = self.next;
        rule.enabled = false;
        rule.sanitize();
        self.next += 1;
        self.rules.push(rule);
        if let Err(e) = self.save() {
            self.rules.pop();
            self.next -= 1;
            return Err(e);
        }
        Ok(self.next - 1)
    }

    pub(crate) fn remove(&mut self, id: u32) -> Result<(), String> {
        let at = self.rules.iter().position(|r| r.id == id).ok_or("нет правила")?;
        let gone = self.rules.remove(at);
        if let Err(e) = self.save() {
            self.rules.insert(at, gone);
            return Err(e);
        }
        self.live.remove(&id);
        Ok(())
    }

    pub(crate) fn set_enabled(&mut self, id: u32, on: bool) -> Result<(), String> {
        if on {
            if let Some(p) = self.rule(id).and_then(Rule::problem) {
                return Err(crate::i18n::tr(p).into());
            }
        }
        self.edit(id, |r| r.enabled = on)
    }

    /// Настоящий вход в сессию: первые минуты правила, которые уже верны, тоже срабатывают.
    pub(crate) fn start_login(&mut self) {
        self.login_at = Some(std::time::Instant::now());
    }

    pub(crate) fn logging_in(&self) -> bool {
        self.login_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(120))
    }

    /// Для модуля бара: событие правила (ручной запуск — Event::Manual).
    pub(crate) fn rule_event(rule: &Rule) -> Option<&Event> {
        rule.event()
    }

    /// Один шаг: что держать сейчас и что выполнить один раз.
    pub(crate) fn step(&mut self, inp: &Inputs) -> Step {
        let mut out = Step::default();
        let login = inp.login;
        self.live.retain(|id, _| self.rules.iter().any(|r| r.id == *id && r.enabled));
        for r in self.rules.iter().filter(|r| r.enabled) {
            let live = self.live.entry(r.id).or_default();
            let only = all(r.only.iter().map(|c| (inp.cond)(c)));
            let fire = match &r.when {
                Trigger::State(c) => {
                    let now = all([(inp.cond)(c), only]);
                    let mut fire = false;
                    if let Some(v) = now {
                        fire = v && (live.active == Some(false) || (live.active.is_none() && login));
                        live.active = Some(v);
                        live.held = v;
                    }
                    if live.held {
                        out.holds.extend(r.holds.iter().map(|h| (r.id, h.clone())));
                    }
                    fire
                }
                Trigger::Event(e) => {
                    let happened = match e {
                        Event::Manual => inp.manual.contains(&r.id),
                        Event::Login => {
                            let first = login && live.seen.is_none();
                            if first {
                                live.seen = Some(1);
                            }
                            first
                        }
                        _ => {
                            let seen = (inp.event)(e);
                            let hit = matches!((live.seen, seen), (Some(a), Some(b)) if b != 0 && b != a);
                            if seen.is_some() {
                                live.seen = seen;
                            }
                            hit
                        }
                    };
                    live.active = Some(happened);
                    happened && only == Some(true)
                }
            };
            if fire && !inp.blocked && !r.once.is_empty() {
                live.fired = Some(SystemTime::now());
                out.once.extend(r.once.iter().map(|o| (r.id, r.name.clone(), o.clone())));
            }
        }
        out
    }

    /// Заготовки: ни одна не привязана к конкретной программе.
    pub(crate) fn template(i: usize) -> Option<Rule> {
        use crate::flow_when::{EVERY_DAY, WORKDAYS};
        let (name, when, only, holds, once): (&str, Trigger, Vec<Cond>, Vec<Hold>, Vec<Once>) = match i {
            0 => (
                "Игра",
                Trigger::State(if crate::features::WINDOWS { Cond::Game } else { Cond::Sharing }),
                vec![],
                vec![Hold::HideBar, Hold::HideDock, Hold::Quiet, Hold::PauseWallpaper],
                vec![],
            ),
            1 => (
                "Ночь",
                Trigger::State(Cond::Time { from: 23 * 60, to: 7 * 60, days: EVERY_DAY }),
                vec![],
                vec![Hold::Volume { pct: 30 }, Hold::NightLight, Hold::Quiet],
                vec![],
            ),
            2 => (
                "Мало заряда",
                Trigger::State(Cond::BatteryBelow { pct: 20 }),
                vec![Cond::OnBattery],
                vec![Hold::PowerSaver, Hold::NoAnimations, Hold::PauseWallpaper],
                vec![Once::Notify { text: "Заряд ниже 20 %: включена экономия".into() }],
            ),
            3 => (
                "Показ экрана",
                Trigger::State(Cond::Sharing),
                vec![],
                vec![Hold::Quiet, Hold::HidePhotos],
                vec![],
            ),
            4 => (
                "Начало рабочего дня",
                Trigger::Event(Event::At { at: 9 * 60, days: WORKDAYS }),
                vec![],
                vec![],
                vec![Once::Notify { text: "Пора за работу".into() }],
            ),
            _ => return None,
        };
        let mut r = Rule::new(name, when);
        r.only = only;
        r.holds = holds;
        r.once = once;
        Some(r)
    }

    pub(crate) const TEMPLATES: usize = 5;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow_when::EVERY_DAY;

    fn flow() -> (tempfile::TempDir, Flow) {
        let d = tempfile::tempdir().unwrap();
        let f = Flow::load(d.path().join(FILE));
        (d, f)
    }

    fn rule(when: Trigger) -> Rule {
        let mut r = Rule::new("t", when);
        r.holds = vec![Hold::HideBar];
        r.once = vec![Once::Notify { text: "hi".into() }];
        r
    }

    fn step(f: &mut Flow, cond: &dyn Fn(&Cond) -> Option<bool>, event: &dyn Fn(&Event) -> Option<u64>) -> Step {
        f.step(&Inputs { cond, event, manual: &[], login: false, blocked: false })
    }

    #[test]
    fn missing_file_is_empty_and_save_roundtrips() {
        let (d, mut f) = flow();
        assert!(f.error.is_none() && f.rules.is_empty());
        assert!(!d.path().join(FILE).exists());
        let id = f.add(rule(Trigger::State(Cond::Dark))).unwrap();
        f.set_enabled(id, true).unwrap();
        let back = Flow::load(d.path().join(FILE));
        assert_eq!(back.rules, f.rules);
        assert!(back.rules[0].enabled);
    }

    #[test]
    fn broken_or_old_file_is_never_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join(FILE);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{ not json").unwrap();
        let mut f = Flow::load(p.clone());
        assert!(f.error.is_some());
        assert!(f.add(rule(Trigger::State(Cond::Dark))).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ not json");
        // старый граф лежит рядом в другом файле и не читается
        std::fs::write(p.with_file_name("flow-v1.json"), "{}").unwrap();
        std::fs::remove_file(&p).unwrap();
        assert!(Flow::load(p).rules.is_empty());
    }

    #[test]
    fn incomplete_rules_cannot_be_enabled() {
        let (_d, mut f) = flow();
        let id = f.add(Rule::new("пусто", Trigger::State(Cond::Dark))).unwrap();
        assert!(f.set_enabled(id, true).is_err());
        f.edit(id, |r| r.once.push(Once::Launch { app: String::new() })).unwrap();
        assert!(f.set_enabled(id, true).is_err());
        f.edit(id, |r| r.once[0] = Once::Launch { app: "org.kde.kate".into() }).unwrap();
        f.set_enabled(id, true).unwrap();
        // правка, после которой правило неполное, выключает его
        f.edit(id, |r| r.once.clear()).unwrap();
        assert!(!f.rule(id).unwrap().enabled);
    }

    #[test]
    fn state_rule_holds_while_true_and_fires_once_on_rise() {
        let (_d, mut f) = flow();
        let id = f.add(rule(Trigger::State(Cond::Dark))).unwrap();
        f.set_enabled(id, true).unwrap();
        let none = |_: &Event| None;
        // уже верно при включении: держим, но «один раз» ждёт перехода
        let s = step(&mut f, &|_| Some(true), &none);
        assert_eq!(s.holds, vec![(id, Hold::HideBar)]);
        assert!(s.once.is_empty());
        // датчик пропал: прежнее состояние держится
        assert_eq!(step(&mut f, &|_| None, &none).holds.len(), 1);
        assert!(step(&mut f, &|_| Some(false), &none).holds.is_empty());
        let s = step(&mut f, &|_| Some(true), &none);
        assert_eq!(s.once.len(), 1);
        assert!(step(&mut f, &|_| Some(true), &none).once.is_empty());
    }

    #[test]
    fn login_fires_already_true_states_once() {
        let (_d, mut f) = flow();
        let id = f.add(rule(Trigger::State(Cond::Time { from: 0, to: 0, days: EVERY_DAY }))).unwrap();
        f.set_enabled(id, true).unwrap();
        let none = |_: &Event| None;
        let inp = |login| Inputs { cond: &|_| Some(true), event: &none, manual: &[], login, blocked: false };
        assert_eq!(f.step(&inp(true)).once.len(), 1);
        assert!(f.step(&inp(true)).once.is_empty(), "вход — однажды");
        // без входа уже верное состояние ждёт перехода
        f.live.clear();
        assert!(f.step(&inp(false)).once.is_empty());
    }

    #[test]
    fn conditions_gate_and_unknown_is_not_false() {
        let (_d, mut f) = flow();
        let mut r = rule(Trigger::State(Cond::Dark));
        r.only = vec![Cond::OnBattery];
        let id = f.add(r).unwrap();
        f.set_enabled(id, true).unwrap();
        let none = |_: &Event| None;
        let s = step(&mut f, &|c| Some(*c == Cond::Dark), &none);
        assert!(s.holds.is_empty());
        // триггер ложен — правило ложно, даже если условие неизвестно
        let s = step(&mut f, &|c| if *c == Cond::Dark { Some(false) } else { None }, &none);
        assert!(s.holds.is_empty());
        assert_eq!(step(&mut f, &|_| Some(true), &none).once.len(), 1);
    }

    #[test]
    fn events_need_a_baseline_and_fire_on_change_only() {
        let (_d, mut f) = flow();
        let mut r = rule(Trigger::Event(Event::Woke));
        r.holds.clear();
        let id = f.add(r).unwrap();
        f.set_enabled(id, true).unwrap();
        let yes = |_: &Cond| Some(true);
        assert!(step(&mut f, &yes, &|_| Some(3)).once.is_empty());
        assert!(step(&mut f, &yes, &|_| Some(3)).once.is_empty());
        assert_eq!(step(&mut f, &yes, &|_| Some(4)).once.len(), 1);
        // минута «в 9:00» → 0: не событие
        assert!(step(&mut f, &yes, &|_| Some(0)).once.is_empty());
        // заблокировано: не выполняется и не копится
        let s = f.step(&Inputs { cond: &yes, event: &|_| Some(5), manual: &[], login: false, blocked: true });
        assert!(s.once.is_empty());
        assert!(step(&mut f, &yes, &|_| Some(5)).once.is_empty());
    }

    #[test]
    fn manual_runs_only_the_named_rule_and_respects_conditions() {
        let (_d, mut f) = flow();
        let mut r = rule(Trigger::Event(Event::Manual));
        r.only = vec![Cond::OnPower];
        let a = f.add(r.clone()).unwrap();
        let b = f.add(r).unwrap();
        f.set_enabled(a, true).unwrap();
        f.set_enabled(b, true).unwrap();
        let none = |_: &Event| None;
        let run = |f: &mut Flow, power| {
            f.step(&Inputs { cond: &move |_| Some(power), event: &none, manual: &[a], login: false, blocked: false })
        };
        assert!(run(&mut f, false).once.is_empty());
        let s = run(&mut f, true);
        assert_eq!(s.once.iter().map(|o| o.0).collect::<Vec<_>>(), vec![a]);
        assert!(f.rule(a).unwrap().holds.is_empty(), "у события нет «пока»");
    }

    #[test]
    fn templates_are_complete_and_bound_to_no_program() {
        for i in 0..Flow::TEMPLATES {
            let r = Flow::template(i).unwrap();
            assert_eq!(r.problem(), None, "{}", r.name);
            assert!(!r.once.iter().any(|o| matches!(o, Once::Launch { .. })));
        }
        assert!(Flow::template(Flow::TEMPLATES).is_none());
    }

    #[test]
    fn hand_edited_values_are_clamped() {
        let mut r = rule(Trigger::State(Cond::Idle { min: 9999 }));
        r.holds = vec![Hold::Brightness { pct: 1 }, Hold::Volume { pct: 250 }, Hold::Brightness { pct: 50 }];
        r.sanitize();
        assert_eq!(r.when, Trigger::State(Cond::Idle { min: 240 }));
        assert_eq!(r.holds, vec![Hold::Brightness { pct: 10 }, Hold::Volume { pct: 100 }]);
    }
}
