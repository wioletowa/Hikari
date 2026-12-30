//! Вкладка «автоматизация»: список правил-карточек. Каждая правка сразу записывается.
mod paint;

use crate::app::{App, SKind, State};
use crate::flow::{Flow, Hold, Once, Rule, Trigger};
use crate::flow_when::{Cond, Event};
use crate::gfx::R;
use crate::ui::{Act, Field};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

pub(crate) use paint::tab;

const FIELD: &str = "flow_field";
pub(crate) const DROP: &str = "flow_pick";

/// Часть правила: триггер, условие, действие «пока» или «один раз» (по номеру).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    When,
    Cond(u8),
    Hold(u8),
    Once(u8),
}

/// Что выбирается в выпадающем списке.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pick {
    Template,
    When,
    AddCond,
    Cond(u8),
    AddHold,
    AddOnce,
    App(Part),
    Wifi(Part),
    Wall(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Edit {
    Name,
    Param(Part, u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UiAct {
    New,
    Toggle(u32),
    AskRemove(u32),
    Remove(u32),
    KeepRule,
    Run(u32),
    Pick(u32, Pick),
    Edit(u32, Edit),
    Day(u32, Part, u8),
    Drop(u32, Part),
    /// открыть правило и вернуться к списку
    Open(u32),
    Back,
    /// заготовка сразу открытым правилом
    Take(u8),
    Unfold(Add),
    /// выбранное в сетке: что меняем, вид (c, e, h, o) и ключ
    Choose(u32, Pick, char, &'static str),
    /// ползунок процентов, минуты по ступеням
    Level(u32, Part),
    Nudge(u32, Part, bool),
}

/// раскрытая сетка выбора в правиле
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Add {
    When,
    Cond,
    Act,
}

/// ступени минут для «−» и «+»
const STEPS: [u16; 15] = [0, 1, 2, 3, 5, 10, 15, 20, 30, 45, 60, 90, 120, 180, 240];

#[derive(Default)]
pub(crate) struct Editor {
    /// правила, запущенные вручную до следующего шага
    pub(crate) manual: Vec<u32>,
    /// открытое правило (flownew.rs) и раскрытый в нём выбор
    pub(crate) open: Option<u32>,
    pub(crate) adding: Option<Add>,
    /// когда сменили страницу
    pub(crate) turned: Option<std::time::Instant>,
    pub(crate) motion: crate::motion::Motion,
    pick: Option<(u32, Pick)>,
    edit: Option<(u32, Edit)>,
    field: Field,
    confirm_remove: Option<u32>,
    status: Option<(bool, String)>,
    wifi: Option<Vec<(String, String)>>,
    wifi_job: Option<Receiver<Vec<(String, String)>>>,
    walls: Option<Vec<PathBuf>>,
    walls_job: Option<Receiver<Vec<PathBuf>>>,
    /// карточка удалена: прокрутка настроек могла остаться за концом списка
    scroll_reflow: std::cell::Cell<bool>,
}

impl Editor {
    pub(crate) fn take_scroll_reflow(&self) -> bool {
        self.scroll_reflow.replace(false)
    }

    pub(crate) fn field(&self) -> &Field {
        &self.field
    }

    pub(crate) fn removing(&self, id: u32) -> bool {
        self.confirm_remove == Some(id)
    }

    /// последняя неудача правки
    pub(crate) fn trouble(&self) -> Option<&str> {
        self.status.as_ref().filter(|s| s.0).map(|s| s.1.as_str())
    }

    fn turn(&mut self, open: Option<u32>) {
        (self.open, self.adding, self.turned) = (open, None, Some(std::time::Instant::now()));
        self.motion = Default::default();
        self.scroll_reflow.set(false);
    }

    pub(crate) fn leave_page(&mut self) {
        (self.open, self.adding, self.turned) = (None, None, None);
        self.pick = None;
        self.edit = None;
        self.confirm_remove = None;
        self.status = None;
        // списки сетей и обоев перечитываются при следующем открытии
        self.wifi = None;
        self.walls = None;
    }
}

pub(crate) fn act(a: UiAct) -> Act {
    Act::Flow(a)
}

fn cond_at(r: &Rule, part: Part) -> Option<&Cond> {
    match (part, &r.when) {
        (Part::When, Trigger::State(c)) => Some(c),
        (Part::Cond(i), _) => r.only.get(i as usize),
        _ => None,
    }
}

fn cond_at_mut(r: &mut Rule, part: Part) -> Option<&mut Cond> {
    match (part, &mut r.when) {
        (Part::When, Trigger::State(c)) => Some(c),
        (Part::Cond(i), _) => r.only.get_mut(i as usize),
        _ => None,
    }
}

/// Текст редактируемого значения (для поля ввода).
fn param(r: &Rule, part: Part, i: u8) -> Option<String> {
    if let Some(c) = cond_at(r, part) {
        return match (c, i) {
            (Cond::Time { from, .. }, 0) => Some(crate::flow_when::hm(*from)),
            (Cond::Time { to, .. }, 1) => Some(crate::flow_when::hm(*to)),
            (Cond::BatteryBelow { pct }, 0) => Some(pct.to_string()),
            (Cond::Idle { min }, 0) => Some(min.to_string()),
            _ => None,
        };
    }
    match (part, &r.when) {
        (Part::When, Trigger::Event(Event::At { at, .. })) => Some(crate::flow_when::hm(*at)),
        (Part::When, Trigger::Event(Event::Sunset { before: m } | Event::Sunrise { after: m })) => {
            Some(m.to_string())
        }
        (Part::Hold(n), _) => match r.holds.get(n as usize)? {
            Hold::Volume { pct } | Hold::Brightness { pct } => Some(pct.to_string()),
            _ => None,
        },
        (Part::Once(n), _) => match r.once.get(n as usize)? {
            Once::Notify { text } => Some(text.clone()),
            Once::Wallpaper { path } => Some(path.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// поле этого значения сейчас вписывают
pub(crate) fn editing(st: &State, id: u32, part: Part, i: u8) -> bool {
    st.field_focus == Some(FIELD) && st.flow_ui.edit == Some((id, Edit::Param(part, i)))
}

pub(crate) fn naming(st: &State, id: u32) -> bool {
    st.field_focus == Some(FIELD) && st.flow_ui.edit == Some((id, Edit::Name))
}

/// проценты части правила и наименьшие из допустимых
fn level_mut(r: &mut Rule, part: Part) -> Option<(&mut u8, u8)> {
    if let Part::Hold(n) = part {
        return match r.holds.get_mut(n as usize)? {
            Hold::Volume { pct } => Some((pct, 0)),
            Hold::Brightness { pct } => Some((pct, 10)),
            _ => None,
        };
    }
    match cond_at_mut(r, part)? {
        Cond::BatteryBelow { pct } => Some((pct, 5)),
        _ => None,
    }
}

/// минуты части правила и их пределы
fn minutes_mut(r: &mut Rule, part: Part) -> Option<(&mut u16, u16, u16)> {
    let c = match (part, &mut r.when) {
        (Part::When, Trigger::Event(Event::Sunset { before: m } | Event::Sunrise { after: m })) => {
            return Some((m, 0, crate::flow_when::MAX_SUN_OFFSET))
        }
        (Part::When, Trigger::State(c)) => c,
        (Part::Cond(i), _) => r.only.get_mut(i as usize)?,
        _ => return None,
    };
    match c {
        Cond::Idle { min } => Some((min, 1, 240)),
        _ => None,
    }
}

fn number(s: &str, low: u32, high: u32) -> Result<u32, String> {
    let n: u32 = s.trim().trim_end_matches(['%', ' ']).trim().parse().map_err(|_| {
        crate::tf!("нужно число {}–{}", "enter a number {}–{}", low, high)
    })?;
    if (low..=high).contains(&n) {
        Ok(n)
    } else {
        Err(crate::tf!("нужно число {}–{}", "enter a number {}–{}", low, high))
    }
}

fn set_param(r: &mut Rule, part: Part, i: u8, text: &str) -> Result<(), String> {
    let time = || crate::flow_when::parse_hm(text).ok_or_else(|| crate::i18n::tr("время — ЧЧ:ММ, например 23:00").to_string());
    if let Some(c) = cond_at_mut(r, part) {
        match (c, i) {
            (Cond::Time { from, .. }, 0) => *from = time()?,
            (Cond::Time { to, .. }, 1) => *to = time()?,
            (Cond::BatteryBelow { pct }, 0) => *pct = number(text, 1, 100)? as u8,
            (Cond::Idle { min }, 0) => *min = number(text, 1, 240)? as u16,
            _ => {}
        }
        return Ok(());
    }
    match (part, &mut r.when) {
        (Part::When, Trigger::Event(Event::At { at, .. })) => *at = time()?,
        (Part::When, Trigger::Event(Event::Sunset { before: m } | Event::Sunrise { after: m })) => {
            *m = number(text, 0, u32::from(crate::flow_when::MAX_SUN_OFFSET))? as u16
        }
        (Part::Hold(n), _) => match r.holds.get_mut(n as usize) {
            Some(Hold::Volume { pct }) => *pct = number(text, 0, 100)? as u8,
            Some(Hold::Brightness { pct }) => *pct = number(text, 10, 100)? as u8,
            _ => {}
        },
        (Part::Once(n), _) => match r.once.get_mut(n as usize) {
            Some(Once::Notify { text: t }) => *t = text.trim().to_string(),
            Some(Once::Wallpaper { path }) => *path = text.trim().to_string(),
            _ => {}
        },
        _ => {}
    }
    Ok(())
}

fn days_mut(r: &mut Rule, part: Part) -> Option<&mut u8> {
    if matches!(cond_at(r, part), Some(Cond::Time { .. })) {
        return match cond_at_mut(r, part) {
            Some(Cond::Time { days, .. }) => Some(days),
            _ => None,
        };
    }
    match (part, &mut r.when) {
        (Part::When, Trigger::Event(Event::At { days, .. })) => Some(days),
        _ => None,
    }
}

fn template_names() -> Vec<String> {
    (0..Flow::TEMPLATES).filter_map(Flow::template).map(|r| r.name).collect()
}

/// Варианты и текущее значение открытого списка (dropdown.rs по ключу DROP).
pub(crate) fn drop_spec(st: &State) -> Option<(Vec<(String, String)>, String)> {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let (id, pick) = st.flow_ui.pick?;
    let rule = st.flow.rule(id);
    let conds = || Cond::catalog().into_iter().map(|c| (format!("c:{}", c.key()), tr(c.title())));
    Some(match pick {
        Pick::Template => (
            template_names().into_iter().enumerate().map(|(i, n)| (format!("t:{i}"), tr(&n))).collect(),
            String::new(),
        ),
        Pick::When => {
            let r = rule?;
            let cur = match &r.when {
                Trigger::State(c) => format!("c:{}", c.key()),
                Trigger::Event(e) => format!("e:{}", e.key()),
            };
            let events = Event::catalog().into_iter().map(|e| {
                (format!("e:{}", e.key()), crate::tf!("событие: {}", "event: {}", crate::i18n::tr(e.title())))
            });
            (conds().chain(events).collect(), cur)
        }
        Pick::AddCond => (conds().collect(), String::new()),
        Pick::Cond(i) => (conds().collect(), format!("c:{}", rule?.only.get(i as usize)?.key())),
        Pick::AddHold => {
            let r = rule?;
            let list = Hold::catalog()
                .into_iter()
                .filter(|h| !r.holds.iter().any(|x| x.key() == h.key()))
                .map(|h| (format!("h:{}", h.key()), tr(h.title())))
                .collect();
            (list, String::new())
        }
        Pick::AddOnce => (
            Once::catalog().into_iter().map(|o| (format!("o:{}", o.key()), tr(o.title()))).collect(),
            String::new(),
        ),
        Pick::App(part) => {
            let r = rule?;
            let cur = match part {
                Part::Once(n) => match r.once.get(n as usize)? {
                    Once::Launch { app } => app.clone(),
                    _ => String::new(),
                },
                _ => match cond_at(r, part)? {
                    Cond::App { app } => app.clone(),
                    _ => String::new(),
                },
            };
            let mut apps: Vec<_> = st.apps.iter().filter(|a| !a.exec.is_empty()).collect();
            apps.sort_by_key(|a| a.name.to_lowercase());
            apps.dedup_by(|a, b| a.id == b.id);
            (apps.into_iter().map(|a| (format!("a:{}", a.id), a.name.clone())).collect(), format!("a:{cur}"))
        }
        Pick::Wifi(part) => {
            let cur = match cond_at(rule?, part)? {
                Cond::Wifi { uuid, .. } => format!("w:{uuid}"),
                _ => String::new(),
            };
            let list = match &st.flow_ui.wifi {
                None => vec![(String::new(), tr("читаю сохранённые сети…"))],
                Some(v) if v.is_empty() => vec![(String::new(), tr("нет сохранённых сетей Wi-Fi"))],
                Some(v) => v.iter().map(|(uuid, ssid)| (format!("w:{uuid}"), ssid.clone())).collect(),
            };
            (list, cur)
        }
        Pick::Wall(n) => {
            let cur = match rule?.once.get(n as usize)? {
                Once::Wallpaper { path } => format!("p:{path}"),
                _ => String::new(),
            };
            let list = match &st.flow_ui.walls {
                None => vec![(String::new(), tr("читаю папку обоев…"))],
                Some(v) if v.is_empty() => vec![(String::new(), tr("в папке обоев нет картинок"))],
                Some(v) => v
                    .iter()
                    .map(|p| {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        (format!("p:{}", p.to_string_lossy()), name)
                    })
                    .collect(),
            };
            (list, cur)
        }
    })
}

impl App {
    fn flow_result(&mut self, r: Result<(), String>) {
        self.st.flow_ui.status = r.err().map(|e| (true, e));
        self.flow_refresh();
        self.dirty(&SKind::Settings);
    }

    fn flow_edit(&mut self, id: u32, f: impl FnOnce(&mut Rule)) {
        let r = self.st.flow.edit(id, f);
        self.flow_result(r);
    }

    /// Списки, которые читаются в нити: сети Wi-Fi и папка обоев.
    pub(crate) fn flow_ui_poll(&mut self) {
        let ui = &mut self.st.flow_ui;
        let mut got = false;
        if let Some(v) = ui.wifi_job.as_ref().and_then(|j| j.try_recv().ok()) {
            ui.wifi = Some(v);
            ui.wifi_job = None;
            got = true;
        }
        if let Some(v) = ui.walls_job.as_ref().and_then(|j| j.try_recv().ok()) {
            ui.walls = Some(v);
            ui.walls_job = None;
            got = true;
        }
        if got {
            self.dirty_where(|k| matches!(k, SKind::Settings | SKind::Popup | SKind::Modal));
        }
    }

    fn flow_load_lists(&mut self, pick: Pick) {
        let ui = &mut self.st.flow_ui;
        if matches!(pick, Pick::Wifi(_)) && ui.wifi.is_none() && ui.wifi_job.is_none() {
            let (tx, rx) = mpsc::channel();
            ui.wifi_job = Some(rx);
            let _ = std::thread::Builder::new().name("flow-wifi-list".into()).spawn(move || {
                let mut v: Vec<_> = crate::net::known_wifi().into_iter().map(|(ssid, (uuid, _))| (uuid, ssid)).collect();
                v.sort_by_key(|(_, s)| s.to_lowercase());
                let _ = tx.send(v);
            });
        }
        if matches!(pick, Pick::Wall(_)) && ui.walls.is_none() && ui.walls_job.is_none() {
            let (tx, rx) = mpsc::channel();
            ui.walls_job = Some(rx);
            let wall_dir = self.st.set.wall_dir.clone();
            let _ = std::thread::Builder::new().name("flow-walls-list".into()).spawn(move || {
                let d = crate::walls::dir(&wall_dir, None);
                let (_, files, _) = crate::walls::list(&d, false);
                let _ = tx.send(files.into_iter().take(300).collect());
            });
        }
    }

    fn flow_commit_field(&mut self) {
        let Some((id, edit)) = self.st.flow_ui.edit.take() else { return };
        if self.st.field_focus == Some(FIELD) {
            self.st.field_focus = None;
        }
        let text = self.st.flow_ui.field.text.clone();
        let Some(mut r) = self.st.flow.rule(id).cloned() else { return };
        let res = match edit {
            Edit::Name => {
                if !text.trim().is_empty() {
                    r.name = text.trim().to_string();
                }
                Ok(())
            }
            Edit::Param(part, i) => set_param(&mut r, part, i, &text),
        };
        match res {
            Ok(()) => self.flow_edit(id, move |x| *x = r),
            Err(e) => {
                self.st.flow_ui.status = Some((true, e));
                self.dirty(&SKind::Settings);
            }
        }
    }

    fn flow_add(&mut self, rule: Rule) {
        let r = self.st.flow.add(rule);
        // в новом окне правило сразу открывается
        if let (Ok(id), true) = (&r, self.st.set_new) {
            self.flow_turn(Some(*id));
        }
        self.flow_result(r.map(|_| ()));
    }

    fn flow_turn(&mut self, open: Option<u32>) {
        self.st.flow_ui.turn(open);
        self.st.flow_ui.status = None;
        self.st.sscroll = (0, "flow");
        self.st.flash_off.set(None);
        self.st.bars.fresh(crate::bars::Bar::Page);
        self.dirty(&SKind::Settings);
    }

    /// ползунок процентов ведут: шаг 5
    pub(crate) fn flow_level(&mut self, id: u32, part: Part, k: f32) {
        let Some(mut r) = self.st.flow.rule(id).cloned() else { return };
        let Some((pct, low)) = level_mut(&mut r, part) else { return };
        let v = (((k * 20.0).round() * 5.0) as u8).clamp(low, 100);
        if *pct != v {
            *pct = v;
            self.flow_edit(id, move |x| *x = r);
        }
    }

    /// колесо над ползунком и минутами
    pub(crate) fn flow_wheel(&mut self, a: UiAct, up: bool) {
        match a {
            UiAct::Level(id, part) => {
                let now = self.st.flow.rule(id).cloned().and_then(|mut r| level_mut(&mut r, part).map(|p| *p.0));
                if let Some(v) = now {
                    self.flow_level(id, part, (f32::from(v) + if up { 5.0 } else { -5.0 }).clamp(0.0, 100.0) / 100.0);
                }
            }
            UiAct::Nudge(id, part, _) => self.flow_nudge(id, part, up),
            _ => {}
        }
    }

    fn flow_nudge(&mut self, id: u32, part: Part, up: bool) {
        self.flow_edit(id, |r| {
            if let Some((m, low, high)) = minutes_mut(r, part) {
                let next = if up { STEPS.iter().find(|s| **s > *m) } else { STEPS.iter().rev().find(|s| **s < *m) };
                *m = next.copied().unwrap_or(*m).clamp(low, high);
            }
        });
    }

    pub(crate) fn flow_ui_click(&mut self, a: UiAct, sid: u32, zone: R) {
        if !matches!(a, UiAct::Edit(..)) {
            self.flow_commit_field();
        }
        if !matches!(a, UiAct::Remove(_) | UiAct::AskRemove(_)) {
            self.st.flow_ui.confirm_remove = None;
        }
        match a {
            UiAct::New => {
                let rule = Rule::new(crate::i18n::tr("Новое правило"), Trigger::State(Cond::catalog().remove(0)));
                self.flow_add(rule);
                // начинают с выбора «когда»
                if self.st.flow_ui.open.is_some() {
                    self.st.flow_ui.adding = Some(Add::When);
                }
            }
            UiAct::Take(i) => {
                if let Some(mut rule) = Flow::template(i as usize) {
                    rule.name = crate::i18n::tr(&rule.name).to_string();
                    self.flow_add(rule);
                }
            }
            UiAct::Open(id) => self.flow_turn(Some(id)),
            UiAct::Back => self.flow_turn(None),
            UiAct::Unfold(a) => {
                let s = &mut self.st.flow_ui;
                s.adding = if s.adding == Some(a) { None } else { Some(a) };
                self.dirty(&SKind::Settings);
            }
            UiAct::Choose(id, pick, kind, key) => {
                self.st.flow_ui.pick = Some((id, pick));
                self.st.flow_ui.adding = None;
                self.flow_pick(format!("{kind}:{key}"));
            }
            UiAct::Level(..) => {}
            UiAct::Nudge(id, part, up) => self.flow_nudge(id, part, up),
            UiAct::Toggle(id) => {
                let on = !self.st.flow.rule(id).is_some_and(|r| r.enabled);
                let r = self.st.flow.set_enabled(id, on);
                self.flow_result(r);
            }
            UiAct::AskRemove(id) => {
                self.st.flow_ui.confirm_remove = Some(id);
                self.dirty(&SKind::Settings);
            }
            UiAct::KeepRule => self.dirty(&SKind::Settings),
            UiAct::Remove(id) => {
                self.st.flow_ui.confirm_remove = None;
                let r = self.st.flow.remove(id);
                self.st.flow_ui.scroll_reflow.set(true);
                if self.st.flow_ui.open == Some(id) {
                    self.flow_turn(None);
                }
                self.flow_result(r);
            }
            UiAct::Run(id) => {
                if !self.flow_run_manual(id) {
                    self.st.flow_ui.status = Some((true, crate::i18n::tr("сначала включи правило").into()));
                }
                self.dirty(&SKind::Settings);
            }
            UiAct::Pick(id, pick) => {
                self.flow_load_lists(pick);
                self.st.flow_ui.pick = Some((id, pick));
                self.drop_open(DROP, sid, zone);
            }
            UiAct::Edit(id, edit) => {
                if self.st.flow_ui.edit == Some((id, edit)) && self.st.field_focus == Some(FIELD) {
                    return;
                }
                self.flow_commit_field();
                let Some(r) = self.st.flow.rule(id) else { return };
                let text = match edit {
                    Edit::Name => Some(r.name.clone()),
                    Edit::Param(part, i) => param(r, part, i),
                };
                let Some(text) = text else { return };
                self.st.flow_ui.field.set(&text);
                self.st.flow_ui.field.select_all();
                self.st.flow_ui.edit = Some((id, edit));
                self.st.field_focus = Some(FIELD);
                self.dirty(&SKind::Settings);
            }
            UiAct::Day(id, part, day) => self.flow_edit(id, |r| {
                if let Some(d) = days_mut(r, part) {
                    *d ^= 1 << (day % 7);
                }
            }),
            UiAct::Drop(id, part) => self.flow_edit(id, |r| match part {
                Part::Cond(i) if (i as usize) < r.only.len() => {
                    r.only.remove(i as usize);
                }
                Part::Hold(i) if (i as usize) < r.holds.len() => {
                    r.holds.remove(i as usize);
                }
                Part::Once(i) if (i as usize) < r.once.len() => {
                    r.once.remove(i as usize);
                }
                _ => {}
            }),
        }
    }

    /// Выбор в выпадающем списке вкладки.
    pub(crate) fn flow_pick(&mut self, v: String) {
        let Some((id, pick)) = self.st.flow_ui.pick.take() else { return };
        let Some((kind, value)) = v.split_once(':') else { return };
        let value = value.to_string();
        if pick == Pick::Template {
            let rule = value.parse().ok().and_then(Flow::template);
            if let Some(mut rule) = rule {
                rule.name = crate::i18n::tr(&rule.name).to_string();
                let r = self.st.flow.add(rule).map(|_| ());
                self.flow_result(r);
            }
            return;
        }
        let apps = &self.st.apps;
        let app_name = apps.iter().find(|a| a.id == value).map(|a| a.name.clone());
        let wifi_name = self.st.flow_ui.wifi.as_ref().and_then(|v| v.iter().find(|w| w.0 == value).map(|w| w.1.clone()));
        self.flow_edit(id, move |r| match (pick, kind) {
            (Pick::When, "c") => {
                if let Some(c) = Cond::from_key(&value) {
                    if !matches!(&r.when, Trigger::State(x) if x.key() == c.key()) {
                        r.when = Trigger::State(c);
                    }
                }
            }
            (Pick::When, "e") => {
                if let Some(e) = Event::from_key(&value) {
                    if !matches!(&r.when, Trigger::Event(x) if x.key() == e.key()) {
                        r.when = Trigger::Event(e);
                    }
                }
            }
            (Pick::AddCond, "c") => {
                if let Some(c) = Cond::from_key(&value) {
                    if r.only.len() < crate::flow::MAX_CONDS {
                        r.only.push(c);
                    }
                }
            }
            (Pick::Cond(i), "c") => {
                if let (Some(c), Some(slot)) = (Cond::from_key(&value), r.only.get_mut(i as usize)) {
                    if slot.key() != c.key() {
                        *slot = c;
                    }
                }
            }
            (Pick::AddHold, "h") => {
                if let Some(h) = Hold::from_key(&value) {
                    r.holds.push(h);
                }
            }
            (Pick::AddOnce, "o") => {
                if let Some(o) = Once::from_key(&value) {
                    if r.once.len() < crate::flow::MAX_ONCE {
                        r.once.push(o);
                    }
                }
            }
            (Pick::App(part), "a") if app_name.is_some() => match part {
                Part::Once(n) => {
                    if let Some(o) = r.once.get_mut(n as usize) {
                        *o = Once::Launch { app: value };
                    }
                }
                _ => {
                    if let Some(c) = cond_at_mut(r, part) {
                        *c = Cond::App { app: value };
                    }
                }
            },
            (Pick::Wifi(part), "w") => {
                if let (Some(c), Some(name)) = (cond_at_mut(r, part), wifi_name) {
                    *c = Cond::Wifi { uuid: value, name };
                }
            }
            (Pick::Wall(n), "p") => {
                if let Some(o) = r.once.get_mut(n as usize) {
                    *o = Once::Wallpaper { path: value };
                }
            }
            _ => {}
        });
    }

    pub(crate) fn flow_key(&mut self, e: &KeyEvent) -> bool {
        if self.st.stab != "flow" || self.st.field_focus != Some(FIELD) || self.st.flow_ui.edit.is_none() {
            return false;
        }
        match e.keysym {
            Keysym::Escape => {
                self.st.flow_ui.edit = None;
                self.st.field_focus = None;
            }
            Keysym::Return | Keysym::KP_Enter => self.flow_commit_field(),
            _ => {
                let field = &mut self.st.flow_ui.field;
                if App::edit_field(field, e, &self.mods) && field.text.chars().count() > 300 {
                    let s: String = field.text.chars().take(300).collect();
                    field.set(&s);
                }
            }
        }
        self.dirty(&SKind::Settings);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> Rule {
        let mut r = Rule::new("t", Trigger::State(Cond::Time { from: 0, to: 60, days: 1 }));
        r.only = vec![Cond::BatteryBelow { pct: 20 }];
        r.holds = vec![Hold::Brightness { pct: 50 }];
        r.once = vec![Once::Notify { text: "a".into() }];
        r
    }

    #[test]
    fn params_read_and_write_back() {
        let mut r = rule();
        assert_eq!(param(&r, Part::When, 1).as_deref(), Some("01:00"));
        set_param(&mut r, Part::When, 0, "22:30").unwrap();
        set_param(&mut r, Part::Cond(0), 0, "35 %").unwrap();
        set_param(&mut r, Part::Hold(0), 0, "70").unwrap();
        set_param(&mut r, Part::Once(0), 0, "  привет ").unwrap();
        assert_eq!(r.when, Trigger::State(Cond::Time { from: 1350, to: 60, days: 1 }));
        assert_eq!(r.only[0], Cond::BatteryBelow { pct: 35 });
        assert_eq!(r.holds[0], Hold::Brightness { pct: 70 });
        assert_eq!(r.once[0], Once::Notify { text: "привет".into() });
    }

    #[test]
    fn bad_values_are_refused_not_clamped_silently() {
        let mut r = rule();
        assert!(set_param(&mut r, Part::When, 0, "25:00").is_err());
        assert!(set_param(&mut r, Part::Hold(0), 0, "5").is_err());
        assert!(set_param(&mut r, Part::Cond(0), 0, "abc").is_err());
        assert_eq!(r, rule());
    }

    #[test]
    fn day_toggles_reach_times_and_schedules() {
        let mut r = rule();
        *days_mut(&mut r, Part::When).unwrap() ^= 2;
        assert_eq!(r.when, Trigger::State(Cond::Time { from: 0, to: 60, days: 3 }));
        r.when = Trigger::Event(Event::At { at: 0, days: 0 });
        assert!(days_mut(&mut r, Part::When).is_some());
        assert!(days_mut(&mut r, Part::Cond(0)).is_none());
    }
}
