//! Рисование вкладки: карточка правила — фраза из «плашек», плашки переносятся по ширине.
use super::*;
use crate::flow::Live;
use crate::font::PX;
use crate::gfx::{BoxStyle, C};
use crate::ui::{Cur, Tone, Ui};

const H: i32 = 24;
const GAP: i32 = 6;
const LABEL: i32 = 92;
const PAD: i32 = 12;

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    Main,
    Add,
}

/// Часть плашки: подпись и что делает щелчок по ней; edit — это поле сейчас редактируется.
struct Seg {
    text: String,
    act: Option<UiAct>,
    param: bool,
    warn: bool,
    edit: Option<i32>,
}

fn seg(text: impl Into<String>, act: Option<UiAct>) -> Seg {
    Seg { text: text.into(), act, param: false, warn: false, edit: None }
}

/// Раскладка строки плашек с переносом; draw = false — только меряет высоту.
struct Lay<'u, 'a, 'b> {
    ui: &'u mut Ui<'a, 'b>,
    field: &'u Field,
    draw: bool,
    x0: i32,
    right: i32,
    x: i32,
    y: i32,
}

impl Lay<'_, '_, '_> {
    fn seg_w(&mut self, s: &Seg) -> i32 {
        s.edit.unwrap_or_else(|| self.ui.w(PX, &s.text) + if s.param { 14 } else { 0 })
    }

    /// Плашка из частей; pick — стрелка ▾ у первой части, del — крестик справа.
    fn chip(&mut self, segs: &[Seg], look: Look, pick: bool, del: Option<UiAct>) {
        let mut w = 2 * 8 + if pick { 14 } else { 0 } + if del.is_some() { 20 } else { 0 };
        let widths: Vec<i32> = segs.iter().map(|s| self.seg_w(s)).collect();
        w += widths.iter().sum::<i32>() + GAP * (segs.len() as i32 - 1).max(0);
        let avail = self.right - self.x0;
        if self.x > self.x0 && self.x + w > self.right {
            self.x = self.x0;
            self.y += H + GAP;
        }
        let w = w.min(avail);
        let r = R::new(self.x, self.y, w, H);
        self.x += w + GAP;
        if !self.draw {
            return;
        }
        let ui = &mut *self.ui;
        let t = ui.t;
        let hov = ui.hover(r);
        let (fill, edge) = match look {
            Look::Main => (if hov { t.surface_hi } else { t.surface }, t.red.lerp(t.border, 0.35)),
            Look::Plain => (if hov { t.surface_hi } else { t.surface }, t.border),
            Look::Add => (if hov { t.surface } else { t.surface.alpha(0.0) }, if hov { t.red } else { t.border }),
        };
        ui.cv.pxbox(r, &BoxStyle::new(fill, edge));
        let mut x = r.x + 8;
        for (i, (s, sw)) in segs.iter().zip(&widths).enumerate() {
            let sr = R::new(x, r.y + 2, *sw, H - 4);
            if let Some(ew) = s.edit {
                let fr = R::new(x - 4, r.y + 1, ew + 8, H - 2);
                ui.field(fr, self.field, "", true, false, act(s.act.unwrap_or(UiAct::KeepRule)));
            } else {
                let c = if s.warn {
                    t.warn
                } else if s.param {
                    t.ember
                } else if look == Look::Add {
                    t.text_dim
                } else {
                    t.text
                };
                if s.param {
                    let pr = R::new(x, r.y + 3, *sw, H - 6);
                    let bg = if ui.hover(pr) { t.selection } else { t.code_bg };
                    ui.cv.fill(pr, bg);
                    ui.text_center(PX, pr, &s.text, c);
                } else {
                    ui.text_in(PX, R::new(x, r.y, *sw + 4, H), &s.text, c);
                }
                if i == 0 && pick {
                    ui.cv.icon("down", x + sw + 4, r.y + 9, 1, t.text_dim);
                }
                if let Some(a) = s.act {
                    let zr = if i == 0 && pick { R::new(sr.x - 6, r.y, sr.w + 22, H) } else { R::new(sr.x - 2, r.y, sr.w + 4, H) };
                    ui.zone(zr, act(a), if s.param { Cur::Text } else { Cur::Pointer });
                }
            }
            x += sw + GAP + if i == 0 && pick { 14 } else { 0 };
        }
        if let Some(d) = del {
            let dr = R::new(r.right() - 20, r.y, 20, H);
            let c = if ui.hover(dr) { t.red } else { t.text_faint };
            ui.cv.icon("close", dr.x + 6, dr.y + 8, 1, c);
            ui.zone(dr, act(d), Cur::Pointer);
        }
    }

    fn days(&mut self, id: u32, part: Part, days: u8) {
        let w = 7 * 24 + 6 * 2;
        if self.x > self.x0 && self.x + w > self.right {
            self.x = self.x0;
            self.y += H + GAP;
        }
        let (x, y) = (self.x, self.y);
        self.x += w + GAP;
        if !self.draw {
            return;
        }
        let ui = &mut *self.ui;
        let t = ui.t;
        for (i, name) in crate::flow_when::DAY_NAMES.iter().enumerate() {
            let r = R::new(x + i as i32 * 26, y, 24, H);
            let on = days & (1 << i) != 0;
            let hov = ui.hover(r);
            let fill = if on { t.red.lerp(t.surface, 0.25) } else if hov { t.surface_hi } else { t.code_bg };
            ui.cv.pxbox(r, &BoxStyle::new(fill, if on { t.red } else { t.border }));
            ui.text_center(PX, r, name, if on { t.on_accent } else { t.text_faint });
            ui.zone(r, act(UiAct::Day(id, part, i as u8)), Cur::Pointer);
        }
    }

    fn newline(&mut self) {
        self.x = self.x0;
        self.y += H + GAP;
    }
}

fn app_name(st: &State, id: &str) -> Option<String> {
    st.apps.iter().find(|a| a.id == id).map(|a| a.name.clone())
}

fn editing(st: &State, id: u32, part: Part, i: u8, w: i32) -> Option<i32> {
    (st.field_focus == Some(FIELD) && st.flow_ui.edit == Some((id, Edit::Param(part, i)))).then_some(w)
}

fn param_seg(st: &State, id: u32, part: Part, i: u8, text: String, w: i32) -> Seg {
    Seg { text, act: Some(UiAct::Edit(id, Edit::Param(part, i))), param: true, warn: false, edit: editing(st, id, part, i, w) }
}

/// Части плашки состояния (триггер или условие).
fn cond_segs(st: &State, id: u32, part: Part, c: &Cond, pick: UiAct) -> (Vec<Seg>, Option<u8>) {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let mut v = vec![seg(tr(c.title()), Some(pick))];
    let mut days = None;
    match c {
        Cond::Time { from, to, days: d } => {
            v[0].text = tr("с");
            v.push(param_seg(st, id, part, 0, crate::flow_when::hm(*from), 56));
            v.push(seg(tr("по"), None));
            v.push(param_seg(st, id, part, 1, crate::flow_when::hm(*to), 56));
            days = Some(*d);
        }
        Cond::App { app } => {
            let name = app_name(st, app);
            v.push(Seg {
                warn: name.is_none(),
                ..param_seg(st, id, part, 9, name.unwrap_or_else(|| tr("выбери программу")), 0)
            });
            v[1].act = Some(UiAct::Pick(id, Pick::App(part)));
        }
        Cond::Wifi { uuid, name } => {
            let empty = uuid.is_empty();
            v.push(Seg {
                warn: empty,
                ..param_seg(st, id, part, 9, if empty { tr("выбери сеть") } else { name.clone() }, 0)
            });
            v[1].act = Some(UiAct::Pick(id, Pick::Wifi(part)));
        }
        Cond::BatteryBelow { pct } => v.push(param_seg(st, id, part, 0, format!("{pct} %"), 48)),
        Cond::Idle { min } => v.push(param_seg(st, id, part, 0, crate::tf!("{} мин", "{} min", min), 48)),
        _ => {}
    }
    (v, days)
}

fn hold_segs(st: &State, id: u32, n: u8, h: &Hold) -> Vec<Seg> {
    let mut v = vec![seg(crate::i18n::tr(h.title()), None)];
    if let Hold::Volume { pct } | Hold::Brightness { pct } = h {
        v.push(param_seg(st, id, Part::Hold(n), 0, format!("{pct} %"), 48));
    }
    v[0].warn = crate::flow_platform::unavailable(st, h).is_some();
    v
}

fn once_segs(st: &State, id: u32, n: u8, o: &Once) -> Vec<Seg> {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let part = Part::Once(n);
    let mut v = vec![seg(tr(o.title()), None)];
    match o {
        Once::Launch { app } => {
            let name = app_name(st, app);
            let mut s = param_seg(st, id, part, 9, name.clone().unwrap_or_else(|| tr("выбери программу")), 0);
            s.warn = name.is_none();
            s.act = Some(UiAct::Pick(id, Pick::App(part)));
            s.edit = None;
            v[0].text = tr("запустить");
            v.push(s);
        }
        Once::Wallpaper { path } => {
            let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned());
            let mut s = param_seg(st, id, part, 9, name.clone().unwrap_or_else(|| tr("выбери картинку")), 0);
            s.warn = name.is_none();
            s.act = Some(UiAct::Pick(id, Pick::Wall(n)));
            s.edit = None;
            v[0].text = tr("обои");
            v.push(s);
        }
        Once::Notify { text } => {
            let shown = if text.is_empty() {
                tr("напиши текст")
            } else {
                let short: String = text.chars().take(32).collect();
                if short.len() < text.len() { format!("{short}…") } else { short }
            };
            let mut s = param_seg(st, id, part, 0, shown, 240);
            s.warn = text.is_empty();
            v[0].text = tr("уведомление");
            v.push(s);
        }
    }
    v
}

fn when_segs(st: &State, r: &Rule) -> (Vec<Seg>, Option<u8>) {
    let pick = UiAct::Pick(r.id, Pick::When);
    match &r.when {
        Trigger::State(c) => {
            let (mut v, d) = cond_segs(st, r.id, Part::When, c, pick);
            if matches!(c, Cond::Time { .. }) {
                // «промежуток времени ▾ с … по …»: тип — отдельной частью, чтобы его можно было сменить
                v.insert(0, seg(crate::i18n::tr(c.title()), Some(pick)));
                v[1].act = None;
            }
            (v, d)
        }
        Trigger::Event(e) => {
            let tr = |s: &str| crate::i18n::tr(s).to_string();
            let mut v = vec![seg(tr(e.title()), Some(pick))];
            let p = Part::When;
            let mut days = None;
            match e {
                Event::At { at, days: d } => {
                    v[0].text = tr("в");
                    v.insert(0, seg(tr(e.title()), Some(pick)));
                    v[1].act = None;
                    v.push(param_seg(st, r.id, p, 0, crate::flow_when::hm(*at), 56));
                    days = Some(*d);
                }
                Event::Sunset { before } => {
                    let s = if *before == 0 { tr("в момент") } else { crate::tf!("за {} мин", "{} min before", before) };
                    v.push(param_seg(st, r.id, p, 0, s, 48));
                }
                Event::Sunrise { after } => {
                    let s = if *after == 0 { tr("в момент") } else { crate::tf!("через {} мин", "{} min after", after) };
                    v.push(param_seg(st, r.id, p, 0, s, 48));
                }
                _ => {}
            }
            (v, days)
        }
    }
}

fn hhmm(t: std::time::SystemTime) -> Option<String> {
    let unix = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    crate::flow_time::at(i64::try_from(unix).ok()?).map(|c| crate::flow_when::hm(c.minute))
}

/// Чего не хватает или что не сработает (нужна настройка, устройство).
fn warn_line(st: &State, r: &Rule) -> Option<String> {
    if let Some(p) = r.problem() {
        return Some(crate::tf!("не хватает: {}", "missing: {}", crate::i18n::tr(p)));
    }
    let when_note = match &r.when {
        Trigger::State(c) => crate::flow_platform::cond_unavailable(st, c),
        Trigger::Event(e) => crate::flow_platform::event_unavailable(st, e),
    };
    when_note
        .or_else(|| r.only.iter().find_map(|c| crate::flow_platform::cond_unavailable(st, c)))
        .or_else(|| r.holds.iter().find_map(|h| crate::flow_platform::unavailable(st, h)))
        .map(str::to_string)
}

/// Строка под правилом: что с ним сейчас.
fn status_line(st: &State, r: &Rule) -> (String, C, C) {
    let t = &st.t;
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    if !r.enabled {
        return (tr("выключено"), t.text_faint, t.text_faint);
    }
    let live = st.flow.live.get(&r.id).cloned().unwrap_or_default();
    let fired = live.fired.and_then(hhmm);
    if let Some(n) = live.held.then(|| r.holds.iter().find_map(|h| st.flow_platform.device_note(h))).flatten() {
        return (n.to_string(), t.text_dim, t.ok);
    }
    match (&r.when, live) {
        (Trigger::Event(Event::Manual), _) => match fired {
            Some(at) => (crate::tf!("запускалось в {}", "last run at {}", at), t.text_dim, t.ok),
            None => (tr("ждёт запуска из бара или hikari msg flow-run"), t.text_dim, t.text_faint),
        },
        (Trigger::Event(_), _) => match fired {
            Some(at) => (crate::tf!("сработало в {}", "fired at {}", at), t.text_dim, t.ok),
            None => (tr("ждёт события"), t.text_dim, t.text_faint),
        },
        (Trigger::State(_), Live { active: Some(true), .. }) => match fired {
            Some(at) => (crate::tf!("сейчас верно · сработало в {}", "true now · fired at {}", at), t.text, t.ok),
            None => (tr("сейчас верно — действия «на это время» наложены"), t.text, t.ok),
        },
        (Trigger::State(_), Live { active: Some(false), .. }) => (tr("сейчас не верно — ждёт"), t.text_dim, t.text_faint),
        _ => (tr("нет данных от датчика"), t.text_dim, t.text_faint),
    }
}

/// Карточка правила; draw = false — только высота.
fn card(ui: &mut Ui, st: &State, b: R, y: i32, r: &Rule, draw: bool) -> i32 {
    let t = ui.t;
    let inner = R::new(b.x + PAD, y + PAD, b.w - 2 * PAD, 0);
    // шапка: переключатель, имя, справа — запуск и удаление
    if draw {
        let sw = R::new(inner.x, inner.y + 3, 34, 18);
        let hov = ui.hover(sw);
        ui.cv.pxbox(sw, &BoxStyle::new(if r.enabled { t.red.lerp(t.surface, 0.6) } else { t.code_bg }, if hov || r.enabled { t.red } else { t.border }));
        let knob = if r.enabled { R::new(sw.right() - 14, sw.y + 4, 10, 10) } else { R::new(sw.x + 4, sw.y + 4, 10, 10) };
        ui.cv.fill(knob, if r.enabled { t.ember } else { t.text_faint });
        ui.zone(R::new(sw.x - 2, inner.y, 38, 24), act(UiAct::Toggle(r.id)), Cur::Pointer);
        let mut right = inner.right();
        if st.flow_ui.confirm_remove == Some(r.id) {
            right -= 92;
            ui.button(R::new(right, inner.y, 92, 24), "оставить", "", Tone::Plain, false, true, act(UiAct::KeepRule));
            right -= 58;
            ui.button(R::new(right, inner.y, 52, 24), "да", "", Tone::Danger, false, true, act(UiAct::Remove(r.id)));
            right -= 90;
            ui.text_right(PX, R::new(right, inner.y, 84, 24), "удалить?", t.warn);
        } else {
            right -= 26;
            let tr = R::new(right, inner.y, 26, 24);
            ui.cv.icon("trash", tr.x + 6, tr.y + 5, 2, if ui.hover(tr) { t.red } else { t.text_faint });
            ui.zone(tr, act(UiAct::AskRemove(r.id)), Cur::Pointer);
            if matches!(r.event(), Some(Event::Manual)) {
                right -= 116;
                ui.button(R::new(right, inner.y, 110, 24), "запустить", "play", Tone::Plain, false, r.enabled, act(UiAct::Run(r.id)));
            }
        }
        let name_r = R::new(inner.x + 46, inner.y, (right - inner.x - 54).max(60), 24);
        if st.field_focus == Some(FIELD) && st.flow_ui.edit == Some((r.id, Edit::Name)) {
            ui.field(name_r, &st.flow_ui.field, "", true, false, act(UiAct::Edit(r.id, Edit::Name)));
        } else {
            ui.text_in(PX, R::new(name_r.x, name_r.y, name_r.w, 24), &r.name, if r.enabled { t.text_hi } else { t.text });
            ui.zone(name_r, act(UiAct::Edit(r.id, Edit::Name)), Cur::Text);
        }
    }
    let x0 = inner.x + LABEL;
    let mut lay = Lay { ui, field: &st.flow_ui.field, draw, x0, right: inner.right(), x: x0, y: inner.y + 24 + 10 };
    let label = |lay: &mut Lay, text: &str| {
        if lay.draw {
            let (x, y) = (b.x + PAD, lay.y);
            let c = lay.ui.t.text_dim;
            lay.ui.text_in(PX, R::new(x, y, LABEL - 6, H), text, c);
        }
    };
    // когда
    label(&mut lay, "когда");
    let (segs, days) = when_segs(st, r);
    lay.chip(&segs, Look::Main, true, None);
    if let Some(d) = days {
        let part = Part::When;
        lay.days(r.id, part, d);
    }
    lay.newline();
    // если
    label(&mut lay, "если");
    for (i, c) in r.only.iter().enumerate() {
        let part = Part::Cond(i as u8);
        let (mut segs, days) = cond_segs(st, r.id, part, c, UiAct::Pick(r.id, Pick::Cond(i as u8)));
        if matches!(c, Cond::Time { .. }) {
            segs.insert(0, seg(crate::i18n::tr(c.title()), Some(UiAct::Pick(r.id, Pick::Cond(i as u8)))));
            segs[1].act = None;
        }
        lay.chip(&segs, Look::Plain, true, Some(UiAct::Drop(r.id, part)));
        if let Some(d) = days {
            lay.days(r.id, part, d);
        }
    }
    if r.only.len() < crate::flow::MAX_CONDS {
        let text = if r.only.is_empty() { "+ условие (не обязательно)" } else { "+ условие" };
        lay.chip(&[seg(text, Some(UiAct::Pick(r.id, Pick::AddCond)))], Look::Add, false, None);
    }
    lay.newline();
    // на это время — только у состояний
    if matches!(r.when, Trigger::State(_)) {
        label(&mut lay, "на это время");
        for (i, h) in r.holds.iter().enumerate() {
            let segs = hold_segs(st, r.id, i as u8, h);
            lay.chip(&segs, Look::Plain, false, Some(UiAct::Drop(r.id, Part::Hold(i as u8))));
        }
        if r.holds.len() < crate::flow::MAX_HOLDS {
            lay.chip(&[seg("+ действие", Some(UiAct::Pick(r.id, Pick::AddHold)))], Look::Add, false, None);
        }
        lay.newline();
    }
    label(&mut lay, if matches!(r.when, Trigger::State(_)) { "один раз" } else { "сделать" });
    for (i, o) in r.once.iter().enumerate() {
        let segs = once_segs(st, r.id, i as u8, o);
        lay.chip(&segs, Look::Plain, false, Some(UiAct::Drop(r.id, Part::Once(i as u8))));
    }
    if r.once.len() < crate::flow::MAX_ONCE {
        lay.chip(&[seg("+ действие", Some(UiAct::Pick(r.id, Pick::AddOnce)))], Look::Add, false, None);
    }
    lay.newline();
    let y_status = lay.y + 2;
    let ui = lay.ui;
    let warn = warn_line(st, r);
    if draw {
        let (text, c, dot) = status_line(st, r);
        if r.problem().is_none() {
            ui.cv.fill(R::new(b.x + PAD, y_status + 8, 6, 6), dot);
            ui.text_in(PX, R::new(b.x + PAD + 14, y_status, b.w - 2 * PAD - 14, 22), &text, c);
        }
        if let Some(w) = &warn {
            let wy = if r.problem().is_none() { y_status + 22 } else { y_status };
            ui.cv.fill(R::new(b.x + PAD, wy + 8, 6, 6), t.warn);
            ui.text_in(PX, R::new(b.x + PAD + 14, wy, b.w - 2 * PAD - 14, 22), w, t.warn);
        }
    }
    let lines = if warn.is_some() && r.problem().is_none() { 2 } else { 1 };
    y_status + 22 * lines + PAD - y
}

pub(crate) fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.flow_ui;
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, "автоматизация");
    y += ui.wrap(
        PX,
        R::new(b.x, y, b.w, 40),
        "Правило читается как фраза: когда — если — сделать. Действия «на это время» сами снимаются, когда правило перестаёт быть верным.",
        t.text_dim,
        2,
    ) + 10;
    let w = 190;
    ui.button(R::new(b.x, y, w, 28), "новое правило", "plus", Tone::Primary, false, st.flow.error.is_none(), act(UiAct::New));
    ui.button(R::new(b.x + w + 8, y, 150, 28), "заготовки", "down", Tone::Plain, false, st.flow.error.is_none(), act(UiAct::Pick(0, Pick::Template)));
    y += 40;
    let problem = st.flow.error.as_ref().map(|e| {
        crate::tf!("Файл правил не читается ({}), изменения не сохранятся.", "The rules file cannot be read ({}); changes will not be saved.", e)
    });
    if let Some(m) = problem.or_else(|| s.status.as_ref().filter(|s| s.0).map(|s| s.1.clone())) {
        ui.cv.fill(R::new(b.x, y + 3, 2, 18), t.warn);
        y += ui.wrap(PX, R::new(b.x + 10, y, b.w - 10, 44), &m, t.warn, 2) + 8;
    }
    if st.flow.rules.is_empty() {
        let r = R::new(b.x, y, b.w, 64);
        ui.cv.pxbox(r, &BoxStyle::new(t.surface, t.border));
        ui.text_center(PX, R::new(r.x, r.y + 10, r.w, 22), "Правил пока нет", t.text);
        ui.text_center(PX, R::new(r.x, r.y + 32, r.w, 22), "создай новое или возьми заготовку", t.text_dim);
        y += 72;
    }
    for r in &st.flow.rules {
        let h = card(ui, st, b, y, r, false);
        let box_r = R::new(b.x, y, b.w, h);
        let edge = if st.flow_ui.confirm_remove == Some(r.id) {
            t.warn
        } else if r.enabled {
            t.red.lerp(t.border, 0.4)
        } else {
            t.border
        };
        ui.cv.pxbox(box_r, &BoxStyle::new(if r.enabled { t.surface.lerp(t.panel, 0.4) } else { t.panel }, edge).shadow(if r.enabled { 2 } else { 0 }));
        if r.enabled {
            ui.cv.fill(R::new(b.x, y, 3, h), t.red);
        }
        card(ui, st, b, y, r, true);
        y += h + 12;
    }
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "Новые правила и заготовки появляются выключенными.", t.text_faint);
    ui.cv.reach = ui.cv.reach.max(y + 28);
}
