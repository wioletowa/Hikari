// Вкладка «автоматизация» нового окна. Список — плитки правил: работающее сейчас залито главным
// цветом. Внутри правила — маршрут: «когда», «если», «сделать» кружками на одной линии, и линия
// горит до того места, где условия уже верны. Правка и запись — flow_ui.rs, сами правила — flow.rs.

use crate::app::State;
use crate::barpop::round;
use crate::ctlpanel::{blob, icon_mid};
use crate::flow::{Flow, Hold, Once, Rule, Trigger};
use crate::flow_ui::{act, editing, naming, Add, Edit, Part, Pick, UiAct};
use crate::flow_when::{hm, Cond, Event, DAY_NAMES, EVERY_DAY, WORKDAYS};
use crate::font::{px, PX};
use crate::gfx::{C, R};
use crate::i18n::{cap, tr};
use crate::motion::{key, out, CALM, QUICK};
use crate::setnew::{caption, pill, switch};
use crate::ui::{Cur, Ui};

const RAD: i32 = 26;
const GAP: i32 = 12;
/// плитка правила
const TILE: i32 = 148;
/// линия маршрута: кружок и отступ карточки за ним
const NODE: i32 = 44;
const LEFT: i32 = NODE + 14;
/// строка карточки
const HEAD: i32 = 44;
/// плитка выбора
const CELL: i32 = 78;
/// части для motion::key
const LIT: u32 = 1;
const OPEN: u32 = 2;
const WIRE: u32 = 3;

// ── слова и значки ──────────────────────────────────────────────────────────

pub(crate) fn cond_icon(c: &Cond) -> &'static str {
    match c {
        Cond::Time { .. } => "clock",
        Cond::Dark => "moon",
        Cond::Game => "dev_pad",
        Cond::Fullscreen => "full",
        Cond::App { .. } => "window",
        Cond::Headphones => "dev_headphones",
        Cond::Wifi { .. } => "wifi",
        Cond::OnBattery => "bolt",
        Cond::OnPower => "power_plug",
        Cond::BatteryBelow { .. } => "gauge",
        Cond::Sharing => "screen",
        Cond::Idle { .. } => "coffee",
        Cond::Music => "music",
    }
}

fn event_icon(e: &Event) -> &'static str {
    match e {
        Event::Login => "user",
        Event::Unlocked => "lock",
        Event::Woke => "eye",
        Event::At { .. } => "timer",
        Event::Sunset { .. } => "cloudsun",
        Event::Sunrise { .. } => "sun",
        Event::PowerIn => "power_plug",
        Event::Monitor => "dev_pc",
        Event::Manual => "play",
    }
}

fn hold_icon(h: &Hold) -> &'static str {
    match h {
        Hold::HideBar => "eye_off",
        Hold::HideDock => "tile",
        Hold::Quiet => "bellx",
        Hold::PauseWallpaper => "pause",
        Hold::NoAnimations => "repeat",
        Hold::NightLight => "bulb",
        Hold::HidePhotos => "camera",
        Hold::ShowVinyl => "vinyl",
        Hold::PowerSaver => "leaf",
        Hold::Performance => "bolt",
        Hold::Volume { .. } => "speaker",
        Hold::Brightness { .. } => "sun",
    }
}

fn once_icon(o: &Once) -> &'static str {
    match o {
        Once::Launch { .. } => "window",
        Once::Wallpaper { .. } => "image",
        Once::Notify { .. } => "bell",
    }
}

pub(crate) fn icon(r: &Rule) -> &'static str {
    match &r.when {
        Trigger::State(c) => cond_icon(c),
        Trigger::Event(e) => event_icon(e),
    }
}

/// дни словами: «пн–пт», «сб, вс»; каждый день — пусто
fn days_text(d: u8) -> String {
    match d & EVERY_DAY {
        EVERY_DAY => String::new(),
        WORKDAYS => format!("{}–{}", tr(DAY_NAMES[0]), tr(DAY_NAMES[4])),
        d => (0..7).filter(|i| d & (1 << i) != 0).map(|i| tr(DAY_NAMES[i])).collect::<Vec<_>>().join(", "),
    }
}

fn with_days(s: String, d: u8) -> String {
    let d = days_text(d);
    if d.is_empty() { s } else { format!("{s}, {d}") }
}

fn app_name(st: &State, id: &str) -> Option<String> {
    st.apps.iter().find(|a| a.id == id).map(|a| a.name.clone())
}

/// когда правило сработает — одной короткой фразой
pub(crate) fn phrase(st: &State, r: &Rule) -> String {
    match &r.when {
        Trigger::State(c) => match c {
            Cond::Time { from, to, days } => with_days(format!("{}–{}", hm(*from), hm(*to)), *days),
            Cond::App { app } => app_name(st, app).map_or(tr(c.title()).into(), |n| crate::tf!("открыт {}", "{} is open", n)),
            Cond::Wifi { name, .. } if !name.is_empty() => name.clone(),
            Cond::BatteryBelow { pct } => crate::tf!("заряд ниже {} %", "battery below {}%", pct),
            Cond::Idle { min } => crate::tf!("нет активности {} мин", "idle for {} min", min),
            Cond::Dark => tr("от заката до рассвета").into(),
            _ => tr(c.title()).into(),
        },
        Trigger::Event(Event::At { at, days }) => with_days(hm(*at), *days),
        Trigger::Event(e) => tr(e.title()).into(),
    }
}

/// правило сейчас наложено
pub(crate) fn working(st: &State, r: &Rule) -> bool {
    r.enabled && st.flow.live.get(&r.id).is_some_and(|l| l.held)
}

/// верно ли состояние прямо сейчас (по тем же наблюдениям, что у правил)
fn truth(st: &State, c: &Cond) -> bool {
    crate::flow_when_sources::cond(st, c, crate::flow_time::now().as_ref()) == Some(true)
}

/// готовая строка: в окне настроек — с большой буквы, без перевода
fn say(ui: &mut Ui, size: u16, r: R, s: &str, c: C) {
    ui.cv.text_in(ui.f, px(size), r, &cap(s), c);
}

// ── вкладка ─────────────────────────────────────────────────────────────────

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.flow_ui;
    // страница сменилась: новая проявляется и подъезжает со своей стороны
    let k = s.turned.filter(|_| st.animations()).map_or(1.0, |t| out(t.elapsed().as_secs_f32() / 0.3));
    ui.anim |= k < 1.0;
    let rule = s.open.and_then(|id| st.flow.rule(id));
    let (was, ox) = (ui.cv.opacity, ui.cv.ox);
    ui.cv.opacity = was * k;
    ui.cv.ox += ((1.0 - k) * if rule.is_some() { 36.0 } else { -36.0 }) as i32;
    match rule {
        Some(r) => editor(ui, st, b, r),
        None => list(ui, st, b),
    }
    ui.cv.opacity = was;
    ui.cv.ox = ox;
}

/// беда с файлом или последней правкой — строкой сверху
fn trouble(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let file = st.flow.error.as_ref().map(|e| {
        crate::tf!("файл правил не читается ({}), изменения не сохранятся", "the rules file cannot be read ({}), changes will not be saved", e)
    });
    let Some(m) = file.or_else(|| st.flow_ui.trouble().map(String::from)) else { return y };
    let m = cap(&m);
    let h = ui.f.wrap_height(PX, &m, b.w - 60, 3) + 20;
    let r = R::new(b.x, y, b.w, h);
    blob(ui, r, RAD.min(h / 2), ui.t.surface);
    icon_mid(ui, R::new(r.x + 10, r.y, 32, h), "about", 20, ui.t.alert);
    ui.cv.text_wrap(ui.f, PX, R::new(r.x + 48, r.y + 10, b.w - 60, h - 20), &m, ui.t.alert, 3);
    y + h + GAP
}

fn list(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let live = st.flow.error.is_none();
    let mut y = trouble(ui, st, b, b.y);
    let cols = if b.w >= 780 { 3 } else { 2 };
    let w = (b.w - GAP * (cols - 1)) / cols;
    let cell = |i: i32, y: i32| R::new(b.x + i % cols * (w + GAP), y + i / cols * (TILE + GAP), w, TILE);
    let mut n = 0;
    for r in &st.flow.rules {
        tile(ui, st, cell(n, y), r);
        n += 1;
    }
    // последней — пустая плитка с плюсом
    let r = cell(n, y);
    let hov = live && ui.hover(r);
    ui.cv.smooth_rect(r, RAD as f32, if hov { t.surface } else { crate::theme::CLEAR }, t.border, 2.0);
    icon_mid(ui, R::new(r.x, r.y + 28, r.w, 48), "plus", 34, if live { t.text_hi } else { t.text_faint });
    ui.text_center(PX, R::new(r.x, r.y + 88, r.w, 24), "новое правило", if live { t.text } else { t.text_faint });
    if live {
        ui.zone(r, act(UiAct::New), Cur::Pointer);
    }
    y = r.bottom() + GAP + 4;

    y = caption(ui, b.x, y, b.w, "заготовки");
    let (h, gap) = (56, 8);
    let w = (b.w - gap * (cols - 1)) / cols;
    for i in 0..Flow::TEMPLATES {
        let Some(tp) = Flow::template(i) else { continue };
        let k = i as i32;
        let r = R::new(b.x + k % cols * (w + gap), y + k / cols * (h + gap), w, h);
        let hov = live && ui.hover(r);
        blob(ui, r, h / 2, if hov { t.surface_hi } else { t.surface });
        let c = R::new(r.x + 8, r.y + 8, 40, 40);
        blob(ui, c, 20, if hov { t.red } else { t.surface_hi.alpha(1.0) });
        icon_mid(ui, c, icon(&tp), 20, if hov { t.on_accent } else { t.text_hi });
        ui.text_in(PX, R::new(r.x + 58, r.y, r.w - 98, h), &tp.name, if live { t.text } else { t.text_faint });
        icon_mid(ui, R::new(r.right() - 40, r.y, 28, h), "plus", 18, t.text_dim);
        if live {
            ui.zone(r, act(UiAct::Take(i as u8)), Cur::Pointer);
        }
        ui.cv.reach = ui.cv.reach.max(r.bottom());
    }
}

/// плитка правила: значок, имя, когда сработает и что сделает
fn tile(ui: &mut Ui, st: &State, r: R, rule: &Rule) {
    let t = ui.t;
    let on = working(st, rule);
    let k = st.flow_ui.motion.one(ui, st, key(LIT, rule.id), on as i32 as f32, on as i32 as f32, QUICK).clamp(0.0, 1.0);
    let hov = ui.hover(r);
    let base = if hov { t.surface_hi } else { t.surface };
    blob(ui, r, RAD, base.lerp(t.red, k));
    let ink = |c: C| c.lerp(t.on_accent, k);
    ui.zone(r, act(UiAct::Open(rule.id)), Cur::Pointer);

    let c = R::new(r.x + 14, r.y + 14, NODE, NODE);
    blob(ui, c, NODE / 2, t.surface_hi.alpha(1.0).lerp(t.on_accent, k));
    icon_mid(ui, c, icon(rule), 22, t.text_hi.lerp(t.red, k));
    let sw = R::new(r.right() - 56, r.y + 24, 42, 24);
    if on {
        // на залитой плитке свой переключатель слился бы с ней
        blob(ui, sw, 12, t.on_accent);
        blob(ui, R::new(sw.right() - 21, sw.y + 3, 18, 18), 9, t.red);
    } else {
        switch(ui, sw, rule.enabled);
    }
    ui.zone(sw.inset(-6), act(UiAct::Toggle(rule.id)), Cur::Pointer);
    if rule.enabled && matches!(rule.event(), Some(Event::Manual)) {
        round(ui, R::new(sw.x - 44, r.y + 18, 36, 36), "play", 20, false, act(UiAct::Run(rule.id)));
    }

    let w = r.w - 32;
    // имя — как назвали, без перевода
    ui.cv.text_in(ui.f, px(17), R::new(r.x + 16, r.y + 66, w, 24), &rule.name, ink(if rule.enabled { t.text_hi } else { t.text }));
    match rule.problem() {
        Some(p) => ui.text_in(px(14), R::new(r.x + 16, r.y + 90, w, 20), p, t.alert),
        None => {
            say(ui, 14, R::new(r.x + 16, r.y + 90, w, 20), &phrase(st, rule), ink(t.text_dim));
            0
        }
    };
    // действия — рядом мелких значков; не влезли — числом
    let icons: Vec<&str> = rule.holds.iter().map(hold_icon).chain(rule.once.iter().map(once_icon)).collect();
    let fit = ((w - 20) / 26).max(1) as usize;
    let (mut x, y) = (r.x + 16, r.y + 116);
    for name in icons.iter().take(fit) {
        icon_mid(ui, R::new(x, y, 18, 18), name, 18, ink(if rule.enabled { t.text } else { t.text_dim }));
        x += 26;
    }
    if icons.len() > fit {
        ui.cv.text_in(ui.f, px(14), R::new(x, y, 40, 18), &format!("+{}", icons.len() - fit), ink(t.text_dim));
    }
}

// ── правило: маршрут ────────────────────────────────────────────────────────

/// что настраивается у части правила
enum Param {
    None,
    /// с, по, дни
    Range(u16, u16, u8),
    /// время, дни
    At(u16, u8),
    Pct(u8),
    /// минуты и слово перед ними
    Min(u16, &'static str),
    /// выбор из списка: что выбрано и что попросить
    Choose(Option<String>, &'static str, Pick),
    Text(String),
}

fn cond_param(st: &State, c: &Cond, part: Part) -> Param {
    match c {
        Cond::Time { from, to, days } => Param::Range(*from, *to, *days),
        Cond::App { app } => Param::Choose(app_name(st, app), "выбери программу", Pick::App(part)),
        Cond::Wifi { uuid, name } => Param::Choose((!uuid.is_empty()).then(|| name.clone()), "выбери сеть", Pick::Wifi(part)),
        Cond::BatteryBelow { pct } => Param::Pct(*pct),
        Cond::Idle { min } => Param::Min(*min, "сколько ждать"),
        _ => Param::None,
    }
}

fn event_param(e: &Event) -> Param {
    match e {
        Event::At { at, days } => Param::At(*at, *days),
        Event::Sunset { before } => Param::Min(*before, "раньше на"),
        Event::Sunrise { after } => Param::Min(*after, "позже на"),
        _ => Param::None,
    }
}

fn once_param(st: &State, o: &Once, n: u8) -> Param {
    match o {
        Once::Launch { app } => Param::Choose(app_name(st, app), "выбери программу", Pick::App(Part::Once(n))),
        Once::Wallpaper { path } => {
            let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned());
            Param::Choose(name, "выбери картинку", Pick::Wall(n))
        }
        Once::Notify { text } => Param::Text(text.clone()),
    }
}

/// места, которые проходит линия: середина кружка, его радиус и горит ли путь до него
struct Rail {
    x: i32,
    stops: Vec<(i32, i32, bool)>,
}

/// одна остановка: значок, название, что под ним настраивается
struct Stop<'a> {
    icon: &'a str,
    title: String,
    /// бледное слово у правого края: «пока верно», «один раз»
    tag: &'static str,
    note: Option<String>,
    param: Param,
    part: Part,
    lit: bool,
    /// щелчок по названию
    click: Option<UiAct>,
}

fn editor(ui: &mut Ui, st: &State, b: R, r: &Rule) {
    let t = ui.t;
    let s = &st.flow_ui;
    let mut y = top(ui, st, b, r);
    y = trouble(ui, st, b, y);
    let mut rail = Rail { x: b.x + NODE / 2, stops: vec![] };
    let state = matches!(r.when, Trigger::State(_));

    // когда
    y = head(ui, b, y, "когда");
    let (when, note, param) = match &r.when {
        Trigger::State(c) => (c.title(), crate::flow_platform::cond_unavailable(st, c), cond_param(st, c, Part::When)),
        Trigger::Event(e) => (e.title(), crate::flow_platform::event_unavailable(st, e), event_param(e)),
    };
    let mut lit = match &r.when {
        Trigger::State(c) => truth(st, c),
        Trigger::Event(_) => false,
    };
    y = stop(ui, st, b, y, r.id, &mut rail, Stop {
        icon: icon(r),
        title: tr(when).into(),
        tag: if state { "" } else { "в один момент" },
        note: note.map(String::from),
        param,
        part: Part::When,
        lit,
        click: Some(UiAct::Unfold(Add::When)),
    });
    y = unfold(ui, st, b, y, r, Add::When);

    // если
    y = head(ui, b, y + 4, "если");
    for (i, c) in r.only.iter().enumerate() {
        let part = Part::Cond(i as u8);
        let ok = truth(st, c);
        lit &= ok || !state;
        y = stop(ui, st, b, y, r.id, &mut rail, Stop {
            icon: cond_icon(c),
            title: tr(c.title()).into(),
            tag: "",
            note: crate::flow_platform::cond_unavailable(st, c).map(String::from),
            param: cond_param(st, c, part),
            part,
            lit: if state { lit } else { ok },
            click: None,
        });
    }
    if r.only.len() < crate::flow::MAX_CONDS {
        y = plus(ui, st, b, y, &mut rail, if r.only.is_empty() { "любое время, без условий" } else { "ещё условие" }, Add::Cond, lit);
        y = unfold(ui, st, b, y, r, Add::Cond);
    }

    // сделать
    y = head(ui, b, y + 4, "сделать");
    let held = working(st, r);
    for (i, h) in r.holds.iter().enumerate() {
        let part = Part::Hold(i as u8);
        let note = crate::flow_platform::unavailable(st, h).or_else(|| held.then(|| st.flow_platform.device_note(h)).flatten());
        y = stop(ui, st, b, y, r.id, &mut rail, Stop {
            icon: hold_icon(h),
            title: tr(h.title()).into(),
            tag: "пока верно",
            note: note.map(String::from),
            param: match h {
                Hold::Volume { pct } | Hold::Brightness { pct } => Param::Pct(*pct),
                _ => Param::None,
            },
            part,
            lit: held,
            click: None,
        });
    }
    for (i, o) in r.once.iter().enumerate() {
        y = stop(ui, st, b, y, r.id, &mut rail, Stop {
            icon: once_icon(o),
            title: tr(o.title()).into(),
            tag: "один раз",
            note: None,
            param: once_param(st, o, i as u8),
            part: Part::Once(i as u8),
            lit: held,
            click: None,
        });
    }
    y = plus(ui, st, b, y, &mut rail, "добавить действие", Add::Act, held);
    y = unfold(ui, st, b, y, r, Add::Act);

    // линия — в просветах между кружками; горящая часть дотекает до последней верной остановки
    for (i, w) in rail.stops.windows(2).enumerate() {
        let ((y0, r0, on), (y1, r1, next)) = (w[0], w[1]);
        let seg = R::new(rail.x - 2, y0 + r0 + 2, 4, y1 - r1 - y0 - r0 - 4);
        if seg.h <= 0 {
            continue;
        }
        blob(ui, seg, 2, t.dim);
        let to = (on && next) as i32 as f32;
        let k = s.motion.one(ui, st, key(WIRE, i as u32), to, to, CALM).clamp(0.0, 1.0);
        let h = (seg.h as f32 * k) as i32;
        if h > 3 {
            blob(ui, R::new(seg.x, seg.y, 4, h), 2, t.red);
        }
    }
    ui.cv.reach = ui.cv.reach.max(y);
}

/// шапка правила: назад, имя, состояние; справа — запуск, корзина, переключатель
fn top(ui: &mut Ui, st: &State, b: R, r: &Rule) -> i32 {
    let t = ui.t;
    let s = &st.flow_ui;
    let c = R::new(b.x, b.y, NODE, NODE);
    blob(ui, c, NODE / 2, if ui.hover(c) { t.surface_hi } else { t.surface });
    icon_mid(ui, c, "left", 22, t.text_hi);
    ui.zone(c, act(UiAct::Back), Cur::Pointer);
    let mut right = b.right();
    if s.removing(r.id) {
        // второй щелчок удаляет, любой другой — нет
        for (name, a, main) in [("оставить", UiAct::KeepRule, false), ("удалить", UiAct::Remove(r.id), true)] {
            let w = ui.w(PX, name) + 32;
            let p = R::new(right - w, b.y + 5, w, 34);
            if main {
                blob(ui, p, 17, t.alert);
                ui.text_center(PX, p, name, crate::theme::WHITE);
                ui.zone(p, act(a), Cur::Pointer);
            } else {
                pill(ui, p, name, false, true, act(a));
            }
            right = p.x - 8;
        }
    } else {
        let sw = R::new(right - 46, b.y + 10, 42, 24);
        switch(ui, sw, r.enabled);
        let ready = r.problem().is_none();
        ui.zone(sw.inset(-6), act(UiAct::Toggle(r.id)), if ready { Cur::Pointer } else { Cur::Default });
        right = sw.x - 48;
        round(ui, R::new(right, b.y + 4, 36, 36), "trash", 20, false, act(UiAct::AskRemove(r.id)));
        if matches!(r.event(), Some(Event::Manual)) && r.enabled {
            right -= 40;
            round(ui, R::new(right, b.y + 4, 36, 36), "play", 20, false, act(UiAct::Run(r.id)));
        }
    }
    let x = b.x + LEFT;
    let w = (right - x - 12).max(40);
    if naming(st, r.id) {
        ui.field(R::new(x - 12, b.y, w, NODE - 4), s.field(), "", true, false, act(UiAct::Edit(r.id, Edit::Name)));
    } else {
        let n = R::new(x, b.y - 2, w, 28);
        ui.cv.text_in(ui.f, px(19), n, &r.name, if ui.hover(n) { t.text } else { t.text_hi });
        ui.zone(n, act(UiAct::Edit(r.id, Edit::Name)), Cur::Text);
        let line = R::new(x, b.y + 26, w, 18);
        match (r.problem(), r.enabled) {
            (Some(p), _) => ui.text_in(px(14), line, p, t.alert),
            (_, false) => ui.text_in(px(14), line, "выключено", t.text_dim),
            _ if working(st, r) => ui.text_in(px(14), line, "работает сейчас", t.ok),
            _ => {
                let s = match st.flow.live.get(&r.id).and_then(|l| l.fired).and_then(clock) {
                    Some(at) => crate::tf!("ждёт, последний раз — в {}", "waiting, last ran at {}", at),
                    None => tr("ждёт своего часа").into(),
                };
                say(ui, 14, line, &s, t.text_dim);
                0
            }
        };
    }
    b.y + NODE + 14
}

fn clock(at: std::time::SystemTime) -> Option<String> {
    let unix = at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    crate::flow_time::at(i64::try_from(unix).ok()?).map(|c| hm(c.minute))
}

fn head(ui: &mut Ui, b: R, y: i32, name: &str) -> i32 {
    ui.text_in(px(14), R::new(b.x + LEFT + 4, y, b.w - LEFT, 20), name, ui.t.text_dim);
    y + 24
}

fn param_h(p: &Param) -> i32 {
    match p {
        Param::None => 0,
        Param::Range(..) => 88,
        _ => 46,
    }
}

/// остановка: кружок на линии и карточка справа от него
fn stop(ui: &mut Ui, st: &State, b: R, y: i32, id: u32, rail: &mut Rail, o: Stop) -> i32 {
    let t = ui.t;
    let note = o.note.map(|n| cap(&n));
    let (x, w) = (b.x + LEFT, b.w - LEFT);
    let nh = note.as_ref().map_or(0, |n| ui.f.wrap_height(px(14), n, w - 32, 3) + 10);
    let h = HEAD + param_h(&o.param) + nh;
    let r = R::new(x, y, w, h);
    let bar = R::new(x, y, w, HEAD);
    let hot = o.click.is_some() && ui.hover(bar);
    blob(ui, r, 22, if hot { t.surface_hi } else { t.surface });

    let c = R::new(b.x, y, NODE, NODE);
    let k = st.flow_ui.motion.one(ui, st, key(LIT, 1 << 16 | (rail.stops.len() as u32)), o.lit as i32 as f32, o.lit as i32 as f32, QUICK).clamp(0.0, 1.0);
    blob(ui, c, NODE / 2, t.surface_hi.alpha(1.0).lerp(t.red, k));
    icon_mid(ui, c, o.icon, 22, t.text_hi.lerp(t.on_accent, k));
    rail.stops.push((c.cy(), NODE / 2, o.lit));

    let mut right = r.right() - 8;
    if let Some(a) = o.click {
        let open = st.flow_ui.adding == Some(Add::When);
        icon_mid(ui, R::new(right - 28, y, 24, HEAD), if open { "up" } else { "down" }, 20, t.text_dim);
        ui.zone(bar, act(a), Cur::Pointer);
        right -= 34;
    } else {
        round(ui, R::new(right - 30, y + 7, 30, 30), "close", 18, false, act(UiAct::Drop(id, o.part)));
        right -= 36;
    }
    if !o.tag.is_empty() {
        let tw = ui.w(px(14), o.tag);
        ui.text_in(px(14), R::new(right - tw, y, tw + 2, HEAD), o.tag, t.text_dim);
        right -= tw + 10;
    }
    say(ui, 16, R::new(x + 16, y, right - x - 16, HEAD), &o.title, t.text_hi);
    let p = R::new(x + 12, y + HEAD - 2, w - 24, param_h(&o.param));
    param(ui, st, p, id, o.part, o.icon, &o.param);
    if let Some(n) = note {
        ui.cv.text_wrap(ui.f, px(14), R::new(x + 16, r.bottom() - nh, w - 32, nh), &n, t.warn, 3);
    }
    r.bottom() + 10
}

/// время капсулой: щелчок — вписать
fn time(ui: &mut Ui, st: &State, r: R, id: u32, part: Part, i: u8, min: u16) {
    let t = ui.t;
    let a = act(UiAct::Edit(id, Edit::Param(part, i)));
    if editing(st, id, part, i) {
        ui.field(r, st.flow_ui.field(), "", true, false, a);
        return;
    }
    blob(ui, r, r.h / 2, if ui.hover(r) { t.dim } else { t.border });
    ui.cv.text_center(ui.f, px(17), r, &hm(min), t.text_hi);
    ui.zone(r, a, Cur::Text);
}

fn days(ui: &mut Ui, r: R, id: u32, part: Part, days: u8) {
    let t = ui.t;
    let step = (r.w / 7).min(42);
    for (i, name) in DAY_NAMES.iter().enumerate() {
        let c = R::new(r.x + i as i32 * step, r.y, step.min(36), 34);
        let on = days & (1 << i) != 0;
        blob(ui, c, 17, if on { t.red } else if ui.hover(c) { t.dim } else { t.border });
        // дни недели везде пишутся с маленькой
        ui.cv.text_center(ui.f, px(14), c, tr(name), if on { t.on_accent } else { t.text_dim });
        ui.zone(c, act(UiAct::Day(id, part, i as u8)), Cur::Pointer);
    }
}

/// крупный ползунок процентов; значок и число меняют цвет по краю заливки
fn level(ui: &mut Ui, r: R, icon: &str, v: u8) {
    let t = ui.t;
    let edge = r.x + r.w * i32::from(v) / 100;
    for (half, fill, ink) in [
        (R::new(r.x, r.y, edge - r.x, r.h), t.red, t.on_accent),
        (R::new(edge, r.y, r.right() - edge, r.h), t.border, t.text),
    ] {
        if half.w > 0 {
            ui.cv.push_clip(half);
            blob(ui, r, r.h / 2, fill);
            icon_mid(ui, R::new(r.x + 4, r.y, r.h, r.h), icon, 20, ink);
            ui.cv.text_right(ui.f, PX, R::new(r.x, r.y, r.w - 16, r.h), &format!("{v} %"), ink);
            ui.cv.pop_clip();
        }
    }
}

fn param(ui: &mut Ui, st: &State, b: R, id: u32, part: Part, icon: &str, p: &Param) {
    let t = ui.t;
    match p {
        Param::None => {}
        Param::Range(from, to, d) => {
            time(ui, st, R::new(b.x, b.y, 78, 34), id, part, 0, *from);
            time(ui, st, R::new(b.right() - 78, b.y, 78, 34), id, part, 1, *to);
            // сутки полосой: залит промежуток, точка — сейчас
            let day = R::new(b.x + 92, b.y + 12, b.w - 184, 10);
            blob(ui, day, 5, t.border);
            let at = |m: u16| day.x + day.w * i32::from(m) / 1440;
            let parts = if from < to { vec![(at(*from), at(*to))] } else { vec![(day.x, at(*to)), (at(*from), day.right())] };
            for (a, z) in parts {
                if z > a {
                    ui.cv.push_clip(R::new(a, day.y, z - a, day.h));
                    blob(ui, day, 5, t.red);
                    ui.cv.pop_clip();
                }
            }
            if let Some(now) = crate::flow_time::now() {
                let x = at(now.minute).clamp(day.x + 5, day.right() - 5);
                blob(ui, R::new(x - 7, day.cy() - 7, 14, 14), 7, t.surface.alpha(1.0));
                blob(ui, R::new(x - 4, day.cy() - 4, 8, 8), 4, t.alert);
            }
            days(ui, R::new(b.x, b.y + 42, b.w, 34), id, part, *d);
        }
        Param::At(at, d) => {
            time(ui, st, R::new(b.x, b.y, 78, 34), id, part, 0, *at);
            days(ui, R::new(b.x + 90, b.y, b.w - 90, 34), id, part, *d);
        }
        Param::Pct(v) => {
            let r = R::new(b.x, b.y, b.w, 34);
            level(ui, r, icon, *v);
            ui.zone(r, act(UiAct::Level(id, part)), Cur::Pointer);
        }
        Param::Min(m, name) => {
            ui.text_in(PX, R::new(b.x + 4, b.y, b.w - 160, 34), name, t.text_dim);
            let v = crate::tf!("{} мин", "{} min", m);
            crate::setnew::stepper(ui, R::new(b.right() - 146, b.y + 2, 146, 30), &v, act(UiAct::Nudge(id, part, false)), act(UiAct::Nudge(id, part, true)));
        }
        Param::Choose(now, ask, pick) => {
            let r = R::new(b.x, b.y, b.w, 34);
            blob(ui, r, 17, if ui.hover(r) { t.dim } else { t.border });
            let line = R::new(r.x + 16, r.y, r.w - 52, r.h);
            match now {
                // имена программ, сетей и файлов — как есть
                Some(n) => ui.cv.text_in(ui.f, PX, line, n, t.text_hi),
                None => ui.text_in(PX, line, ask, t.alert),
            };
            icon_mid(ui, R::new(r.right() - 36, r.y, 24, r.h), "down", 20, t.text_dim);
            ui.zone(r, act(UiAct::Pick(id, *pick)), Cur::Pointer);
        }
        Param::Text(s) => {
            let r = R::new(b.x, b.y, b.w, 34);
            let a = act(UiAct::Edit(id, Edit::Param(part, 0)));
            let on = editing(st, id, part, 0);
            let mut own = crate::ui::Field::default();
            own.set(s);
            ui.field(r, if on { st.flow_ui.field() } else { &own }, "напиши текст", on, false, a);
        }
    }
}

/// маленький кружок с плюсом: раскрывает выбор
fn plus(ui: &mut Ui, st: &State, b: R, y: i32, rail: &mut Rail, name: &str, add: Add, lit: bool) -> i32 {
    let t = ui.t;
    let r = R::new(b.x, y, b.w, 36);
    let open = st.flow_ui.adding == Some(add);
    let hov = ui.hover(r);
    let c = R::new(b.x + NODE / 2 - 16, y + 2, 32, 32);
    blob(ui, c, 16, if open { t.red } else if hov { t.dim } else { t.surface_hi.alpha(1.0) });
    icon_mid(ui, c, if open { "close" } else { "plus" }, 18, if open { t.on_accent } else { t.text_hi });
    rail.stops.push((c.cy(), 16, lit));
    ui.text_in(PX, R::new(b.x + LEFT + 4, y, b.w - LEFT, 36), name, if hov || open { t.text_hi } else { t.text_dim });
    ui.zone(r, act(UiAct::Unfold(add)), Cur::Pointer);
    y + 36 + 10
}

/// выбор под остановкой: сетка значков, раскрывается по высоте
fn unfold(ui: &mut Ui, st: &State, b: R, y: i32, r: &Rule, add: Add) -> i32 {
    let s = &st.flow_ui;
    let open = s.adding == Some(add);
    let id = key(OPEN, add as u32);
    if !open && !s.motion.has(id) {
        return y;
    }
    let k = s.motion.one(ui, st, id, 0.0, open as i32 as f32, CALM).clamp(0.0, 1.0);
    if !open && k < 0.01 {
        s.motion.forget(id);
        return y;
    }
    type Set = (&'static str, Vec<(&'static str, &'static str, bool, UiAct)>);
    let conds = |pick: Pick, now: &str| {
        Cond::catalog().iter().map(|c| (cond_icon(c), c.title(), c.key() == now, UiAct::Choose(r.id, pick, 'c', c.key()))).collect::<Vec<_>>()
    };
    let sets: Vec<Set> = match add {
        Add::When => {
            let (c, e) = match &r.when {
                Trigger::State(c) => (c.key(), ""),
                Trigger::Event(e) => ("", e.key()),
            };
            let events = Event::catalog().iter().map(|x| (event_icon(x), x.title(), x.key() == e, UiAct::Choose(r.id, Pick::When, 'e', x.key()))).collect();
            vec![("пока длится", conds(Pick::When, c)), ("в один момент", events)]
        }
        Add::Cond => vec![("", conds(Pick::AddCond, ""))],
        Add::Act => {
            let holds: Vec<_> = Hold::catalog()
                .iter()
                .filter(|h| !r.holds.iter().any(|x| x.key() == h.key()))
                .map(|h| (hold_icon(h), h.title(), false, UiAct::Choose(r.id, Pick::AddHold, 'h', h.key())))
                .collect();
            let once = Once::catalog().iter().map(|o| (once_icon(o), o.title(), false, UiAct::Choose(r.id, Pick::AddOnce, 'o', o.key()))).collect();
            let mut v: Vec<Set> = vec![];
            // у события нет «пока»: оно длится мгновение
            if matches!(r.when, Trigger::State(_)) && !holds.is_empty() {
                v.push(("пока верно", holds));
            }
            if r.once.len() < crate::flow::MAX_ONCE {
                v.push(("один раз", once));
            }
            v
        }
    };
    let t = ui.t;
    let (x, w) = (b.x + LEFT, b.w - LEFT);
    let inner = w - 20;
    let cols = (inner / 128).max(2);
    let cw = (inner - (cols - 1) * 6) / cols;
    let full: i32 = 20 + sets.iter().map(|(name, v)| if name.is_empty() { 0 } else { 24 } + (v.len() as i32 + cols - 1) / cols * (CELL + 6)).sum::<i32>() - 6;
    let h = (full as f32 * k) as i32;
    let card = R::new(x, y, w, h);
    ui.cv.push_clip(card);
    let zones = ui.zones.len();
    blob(ui, R::new(x, y + h - full, w, full), 22, t.surface);
    let mut at = y + h - full + 10;
    for (name, v) in &sets {
        if !name.is_empty() {
            ui.text_in(px(14), R::new(x + 14, at, inner, 20), name, t.text_dim);
            at += 24;
        }
        for (i, (icon, title, on, a)) in v.iter().enumerate() {
            let i = i as i32;
            let c = R::new(x + 10 + i % cols * (cw + 6), at + i / cols * (CELL + 6), cw, CELL);
            let hov = ui.hover(c);
            blob(ui, c, 18, if *on { t.red } else if hov { t.dim } else { t.border });
            let ink = if *on { t.on_accent } else { t.text_hi };
            icon_mid(ui, R::new(c.x, c.y + 8, c.w, 26), icon, 22, ink);
            let words = cap(tr(title));
            let one = ui.f.wrap(px(13), &words, c.w - 12, 2).len() < 2;
            let ty = c.y + 38 + if one { ui.f.line(px(13)) / 2 } else { 0 };
            centered(ui, R::new(c.x + 6, ty, c.w - 12, 36), &words, ink);
            ui.zone(c, act(*a), Cur::Pointer);
        }
        at += (v.len() as i32 + cols - 1) / cols * (CELL + 6);
    }
    ui.cv.pop_clip();
    if !open {
        ui.zones.truncate(zones);
    }
    y + h + (10.0 * k) as i32
}

/// подпись плитки по середине, до двух строк
fn centered(ui: &mut Ui, r: R, s: &str, c: C) {
    let face = px(13);
    let h = ui.f.line(face);
    for (i, l) in ui.f.wrap(face, s, r.w, 2).iter().enumerate() {
        ui.cv.text_center(ui.f, face, R::new(r.x, r.y + i as i32 * h, r.w, h), l, c);
    }
}

// ── окошко модуля бара ──────────────────────────────────────────────────────

pub const LINE: i32 = 60;

/// правила для окошка: работающие сейчас и те, что запускают рукой
pub(crate) fn quick(st: &State) -> Vec<&Rule> {
    if st.locked || st.screen_time.suspended || st.config_test.is_some() {
        return vec![];
    }
    let hand = |r: &&Rule| r.enabled && matches!(r.event(), Some(Event::Manual));
    st.flow.rules.iter().filter(|r| working(st, r)).chain(st.flow.rules.iter().filter(hand)).collect()
}

pub(crate) fn popup(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let all = quick(st);
    if all.is_empty() {
        icon_mid(ui, R::new(b.x, b.y + 8, b.w, 48), "faders", 40, t.text_faint);
        ui.text_center(PX, R::new(b.x, b.y + 64, b.w, 24), "сейчас ничего не работает", t.text_dim);
        return;
    }
    ui.cv.push_clip(b);
    for (i, r) in all.iter().enumerate() {
        let c = R::new(b.x, b.y + i as i32 * (LINE + 8), b.w, LINE);
        let on = working(st, r);
        let hov = !on && ui.hover(c);
        let tile = crate::ctlpanel::pal(ui).tile;
        blob(ui, c, 22, if on { t.red } else if hov { t.surface_hi.alpha(1.0) } else { tile });
        let ink = if on { t.on_accent } else { t.text_hi };
        icon_mid(ui, R::new(c.x + 12, c.y, 32, c.h), icon(r), 24, ink);
        ui.cv.text_in(ui.f, PX, R::new(c.x + 54, c.y + 9, c.w - 104, 22), &r.name, ink);
        let sub = if on { phrase(st, r) } else { tr("запустить").into() };
        ui.cv.text_in(ui.f, px(14), R::new(c.x + 54, c.y + 32, c.w - 104, 18), &sub, if on { ink.fade(0.7) } else { t.text_dim });
        if !on {
            icon_mid(ui, R::new(c.right() - 46, c.y, 32, c.h), "play", 22, ink);
            ui.zone(c, crate::ui::Act::FlowBarRun(r.id), Cur::Pointer);
        }
    }
    ui.cv.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Act;

    fn state(light: bool) -> State {
        let mut st = State::new(Default::default(), Default::default());
        st.flow = Flow::detached();
        st.flow.error = None;
        (st.set_new, st.stab) = (true, "flow");
        st.set.light = light;
        st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
        for i in 0..Flow::TEMPLATES {
            let mut r = Flow::template(i).unwrap();
            (r.id, r.enabled) = (i as u32 + 1, i != 2);
            st.flow.rules.push(r);
        }
        let mut hand = Rule::new("Кино", Trigger::Event(Event::Manual));
        (hand.id, hand.enabled) = (6, true);
        hand.once = vec![Once::Launch { app: "mpv".into() }];
        st.flow.rules.push(hand);
        st.flow.live.entry(2).or_default().held = true;
        st
    }

    fn shot(st: &mut State, w: i32, h: i32, name: &str) -> Vec<Act> {
        let z = crate::setnew::tests::zones(st, w, h);
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            let mode = if st.t.light { "light" } else { "dark" };
            let _ = std::fs::rename(format!("{dir}/set-flow-{w}-{mode}.png"), format!("{dir}/flow-{name}-{w}-{mode}.png"));
        }
        z
    }

    #[test]
    fn list_and_route_offer_every_edit() {
        let has = |z: &[Act], a: UiAct| z.contains(&Act::Flow(a));
        for light in [false, true] {
            for (w, h) in [(1240, 1100), (800, 1100), (640, 420)] {
                let mut st = state(light);
                let z = shot(&mut st, w, h, "list");
                assert!(has(&z, UiAct::Open(1)) && has(&z, UiAct::Toggle(1)), "{w}");
                if h > 1000 {
                    assert!(has(&z, UiAct::New) && has(&z, UiAct::Take(4)) && has(&z, UiAct::Run(6)));
                }
                st.flow_ui.open = Some(2);
                st.flow.rules[1].only = vec![Cond::BatteryBelow { pct: 40 }, Cond::App { app: String::new() }];
                st.flow.rules[1].once = vec![Once::Notify { text: "Пора спать".into() }];
                let z = shot(&mut st, w, h, "rule");
                assert!(has(&z, UiAct::Back) && has(&z, UiAct::Unfold(Add::When)));
                if h > 1000 {
                    for a in [UiAct::Day(2, Part::When, 6), UiAct::Edit(2, Edit::Param(Part::When, 1)), UiAct::Level(2, Part::Cond(0)),
                        UiAct::Pick(2, Pick::App(Part::Cond(1))), UiAct::Drop(2, Part::Cond(1)), UiAct::Unfold(Add::Cond), UiAct::Level(2, Part::Hold(0))] {
                        assert!(has(&z, a), "{a:?} {w}");
                    }
                }
            }
        }
    }

    #[test]
    fn grids_hold_the_whole_catalogue() {
        let mut st = state(false);
        st.set.animations = false;
        st.flow_ui.open = Some(4);
        st.flow_ui.adding = Some(Add::When);
        let z = shot(&mut st, 1239, 1400, "when");
        let kinds = |z: &[Act], c: char| z.iter().filter(|a| matches!(a, Act::Flow(UiAct::Choose(_, _, k, _)) if *k == c)).count();
        assert_eq!((kinds(&z, 'c'), kinds(&z, 'e')), (Cond::catalog().len(), Event::catalog().len()));
        st.flow_ui.adding = Some(Add::Act);
        let z = shot(&mut st, 1239, 1400, "act");
        // два действия у правила уже есть
        assert_eq!((kinds(&z, 'h'), kinds(&z, 'o')), (Hold::catalog().len() - 2, Once::catalog().len()));
        // у события «пока верно» не бывает
        st.flow_ui.open = Some(5);
        let z = shot(&mut st, 1239, 1400, "event");
        assert_eq!((kinds(&z, 'h'), kinds(&z, 'o')), (0, Once::catalog().len()));
    }

    #[test]
    fn popup_shows_working_rules_and_runs_manual_ones() {
        for light in [false, true] {
            let st = state(light);
            let z = crate::barpop::tests::paint(&st, "flow", &format!("flow-{light}"));
            assert!(z.iter().any(|x| x.0 == Act::FlowBarRun(6)) && !z.iter().any(|x| x.0 == Act::FlowBarRun(2)));
            assert!(z.iter().any(|x| x.0 == Act::FlowBarSettings));
        }
    }
}
