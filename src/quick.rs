// Окошки панели управления по правой кнопке: у громкости — выходы и микрофоны, у яркости — экраны
// и подсветка клавиатур. Каркас (подложка, заголовок, прокрутка, появление) — общий с окошком
// Bluetooth (btsheet.rs).

use crate::app::{App, SKind, State};
use crate::audio::Dev;
use crate::ctlpanel::{blob, follow, icon_mid, pal, CtlAct};
use crate::btsheet::ease;
use crate::font::{px, PX};
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Ui};
use std::cell::{Cell, RefCell};
use std::time::Instant;

/// отступ окошка от краёв панели
pub const OUT: i32 = 10;
const IN: i32 = 14;
pub const TITLE: i32 = 60;
pub const FOOT: i32 = 54;
const GAP: i32 = 10;
const HEAD: i32 = 30;
const BAR: i32 = 54;
const ROW: i32 = 62;
pub const SWITCH: i32 = 58;
const TIME: i32 = 52;
pub(crate) const PASS: i32 = 104;
/// столько держат значок до его настроек
const HOLD: std::time::Duration = std::time::Duration::from_millis(500);
/// теплота ночного света: подпись и кельвины
const WARM: [(&str, i32); 3] = [("слабо", 5000), ("обычно", 4000), ("сильно", 3000)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Sound,
    Light,
    Coffee,
    Dnd,
    Wifi,
    Night,
    Theme,
    Battery,
    Rec,
    Calc,
    Weather,
}

/// чем ведёт лежачий ползунок; у подсветки — номер в State.lights
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slide {
    Out,
    Mic,
    Light(u8),
}

/// прокрутка окошка: куда, предел и где она на экране
#[derive(Default)]
pub struct Roll {
    pub to: i32,
    max: Cell<i32>,
    seen: Cell<Option<(f32, Instant)>>,
}

impl Roll {
    pub fn by(&mut self, up: bool) {
        let max = self.max.get();
        self.to = (self.to.min(max) + if up { -48 } else { 48 }).clamp(0, max);
    }
}

#[derive(Default)]
pub struct Quick {
    sheet: Option<(What, bool, Instant)>,
    pub(crate) roll: Roll,
    /// заливка ползунков на экране: догоняет настоящую
    fills: RefCell<Vec<(Slide, f32, Instant)>>,
    /// с какого момента держат значок плитки
    held: Option<Instant>,
}

/// подписи и кнопки каркаса
pub struct Frame<'a> {
    pub title: &'a str,
    pub ink: C,
    pub height: i32,
    pub open: bool,
    pub at: Instant,
    pub close: Act,
    pub foot: Option<(&'a str, Act)>,
}

/// Окошко поверх панели: проступает и гаснет на месте. body рисует всё между заголовком и нижней
/// кнопкой; второе число — насколько уже проступил список
pub fn frame(ui: &mut Ui, st: &State, panel: R, f: Frame, body: impl FnOnce(&mut Ui, R, f32)) {
    let k = if st.animations() { ease(f.at, 0.2) } else { 1.0 };
    ui.anim |= k < 1.0;
    // список проступает следом за самим окошком
    let late = if f.open && st.animations() {
        ((f.at.elapsed().as_secs_f32() - 0.1) / 0.16).clamp(0.0, 1.0)
    } else {
        1.0
    };
    ui.anim |= late < 1.0;
    let k = if f.open { k } else { 1.0 - k };
    if k <= 0.0 {
        return;
    }
    let t = ui.t;
    let under = (k < 1.0).then(|| ui.cv.snap(panel));
    blob(ui, panel, 38, C::hex(0x000000).alpha(0.6));
    if f.open {
        ui.zone(panel, f.close, Cur::Default);
    }
    // Панель ещё растёт или уже сжимается: содержимое окошка сразу на своём месте, а видно его
    // настолько, насколько панель открылась
    let (gw, gh) = st.ctl_anim.goal.get();
    // закрытое гаснет там, где стояло, хоть панель уже едет к своей высоте
    let gh = if f.open { gh } else { gh.max(f.height + 2 * OUT).min(crate::ctlpanel::size(st).1) };
    let h = f.height.min(gh - 2 * OUT);
    let y = (gh - h) / 2 + ((1.0 - k) * 9.0).round() as i32;
    let r = R::new(OUT, y, gw - 2 * OUT, h);
    let seen = r.inter(&R::new(panel.x + OUT, panel.y + OUT, panel.w - 2 * OUT, panel.h - 2 * OUT));
    if seen.empty() {
        if let Some(s) = under {
            ui.cv.unsnap(&s, k);
        }
        return;
    }
    ui.cv.push_clip(panel);
    let from = ui.zones.len();
    let tile = pal(ui).tile;
    blob(ui, seen, 32.min(seen.w / 2).min(seen.h / 2), tile);
    ui.zone(r, Act::Block, Cur::Default);
    ui.cv.push_clip(seen);
    // без заголовка содержимое начинается сразу
    let top = if f.title.is_empty() { IN } else { TITLE };
    ui.text_center(px(19), R::new(r.x + IN, r.y + 4, r.w - 2 * IN, TITLE - 4), f.title, f.ink);
    let low = r.bottom() - if f.foot.is_some() { FOOT } else { IN };
    body(ui, R::new(r.x + IN, r.y + top, r.w - 2 * IN, low - r.y - top), late);
    if let Some((name, act)) = f.foot {
        let foot = R::new(r.x + IN, low, r.w - 2 * IN, FOOT);
        ui.cv.fill(R::new(foot.x + 16, foot.y, foot.w - 32, 1), t.dim);
        let hov = ui.hover(foot);
        ui.text_center(px(17), foot, name, if hov { t.text } else { t.text_hi });
        ui.zone(foot, act, Cur::Pointer);
    }
    ui.cv.pop_clip();
    ui.cv.pop_clip();
    if let Some(s) = under {
        ui.cv.unsnap(&s, k);
    }
    // закрывающееся не нажимается
    if !f.open {
        ui.zones.truncate(from);
    }
}

/// часть окошка, которая листается: full — высота содержимого
pub fn rolled(ui: &mut Ui, st: &State, roll: &Roll, area: R, full: i32, late: f32, body: impl FnOnce(&mut Ui, R)) {
    let max = (full - area.h).max(0);
    roll.max.set(max);
    // уехавшее за край не нажимается: зоны режет сам холст
    ui.cv.push_clip(area);
    let to = roll.to.min(max) as f32;
    let at = match roll.seen.get().filter(|_| st.animations()) {
        Some((v, at)) => follow(v, to, at, 0.07),
        None => to,
    };
    ui.anim |= at != to;
    roll.seen.set(Some((at, Instant::now())));
    let bare = (late < 1.0).then(|| ui.cv.snap(area));
    body(ui, R::new(area.x, area.y - at.round() as i32, area.w, full));
    if let Some(s) = bare {
        ui.cv.unsnap(&s, late);
    }
    ui.cv.pop_clip();
}

pub fn is_open(st: &State) -> bool {
    st.ctl_quick.sheet.is_some_and(|s| s.1)
}

pub fn calc_open(st: &State) -> bool {
    matches!(st.ctl_quick.sheet, Some((What::Calc, true, _)))
}

/// строка выбора устройства
pub struct Pick {
    pub icon: &'static str,
    pub name: String,
    pub sub: String,
    pub on: bool,
    pub act: Act,
}

fn icon_for(mic: bool, name: &str, port: &str) -> &'static str {
    let s = format!("{name} {port}").to_lowercase();
    let has = |l: &[&str]| l.iter().any(|x| s.contains(x));
    match mic {
        true if has(&["bluez", "headset"]) => "dev_headset",
        true if has(&["webcam", "camera"]) => "camera",
        true => "mic",
        _ if has(&["hdmi", "displayport"]) => "screen",
        _ if has(&["headset"]) => "dev_headset",
        _ if has(&["bluez", "headphone"]) => "dev_headphones",
        _ => "speaker",
    }
}

/// Устройства строками. У выбранного выхода с двумя разъёмами (колонки и наушники) каждый разъём —
/// своя строка
fn picks(st: &State, mic: bool) -> Vec<Pick> {
    let a = &st.audio;
    let (list, now) = if mic { (&a.sources, &a.source) } else { (&a.sinks, &a.sink) };
    let active = || crate::i18n::tr("активно").to_string();
    let one = |d: &Dev| {
        let name = crate::audio::label(&st.set, d);
        let on = d.name == *now;
        if on && !mic && d.ports.len() > 1 {
            return d
                .ports
                .iter()
                .map(|p| {
                    let own = p.name == d.port;
                    Pick {
                        icon: icon_for(false, &d.name, &p.name),
                        name: p.desc.clone(),
                        sub: if own { active() } else { name.clone() },
                        on: own,
                        act: Act::SinkPort(d.name.clone(), p.name.clone()),
                    }
                })
                .collect::<Vec<_>>();
        }
        let port = d.ports.iter().find(|p| p.name == d.port).map(|p| p.desc.clone());
        let act = if mic { Act::Source(d.name.clone()) } else { Act::Sink(d.name.clone()) };
        vec![Pick {
            icon: icon_for(mic, &d.name, &d.port),
            sub: if on { active() } else { port.filter(|p| *p != name).unwrap_or_default() },
            name,
            on,
            act,
        }]
    };
    list.iter().flat_map(one).collect()
}

/// подсветка строками: ползунок, значок, название, доля и число ступеней (0 — гладко)
fn lights(st: &State) -> Vec<(Slide, &'static str, String, f32, u32)> {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let main = st.leds.bright.unwrap_or(0.0);
    let count = |kbd: bool| st.lights.iter().filter(|l| l.kbd == kbd).count();
    let mut v: Vec<_> = st
        .lights
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let (icon, name) = if l.kbd { ("dev_kbd", tr("клавиатура")) } else { ("sun", tr("экран")) };
            // несколько одинаковых различают по имени устройства
            let name = if count(l.kbd) > 1 {
                format!("{name} · {}", l.name.split(':').next().unwrap_or(&l.name))
            } else {
                name
            };
            let first = first_screen(st) == Some(i);
            let val = if first { main } else { l.now as f32 / l.max.max(1) as f32 };
            let steps = if l.max <= 10 { l.max as u32 } else { 0 };
            (Slide::Light(i as u8), icon, name, val, steps)
        })
        .collect();
    v.sort_by_key(|x| x.1 != "sun");
    if first_screen(st).is_none() {
        v.insert(0, (Slide::Light(u8::MAX), "sun", tr("экран"), main, 0));
    }
    v
}

/// экран, которым ведёт сама плитка яркости
fn first_screen(st: &State) -> Option<usize> {
    st.lights.iter().position(|l| !l.kbd)
}

fn part_h(rows: usize, slider: bool) -> i32 {
    HEAD + if slider { BAR + GAP } else { 0 } + rows.max(1) as i32 * ROW
}

pub(crate) fn body_h(st: &State, w: What) -> i32 {
    match w {
        What::Sound => {
            let (o, m) = (picks(st, false).len(), picks(st, true).len());
            part_h(o, o > 0) + GAP + part_h(m, m > 0)
        }
        What::Light => lights(st).len() as i32 * (HEAD + BAR + GAP) - GAP,
        What::Coffee | What::Dnd | What::Night => SWITCH + GAP + HEAD + TIME,
        What::Theme => TIME + GAP + HEAD + TIME,
        What::Battery => battery_h(st),
        What::Rec => 2 * (TIME + GAP) + 2 * SWITCH + GAP,
        What::Calc => crate::calc::TALL,
        What::Weather => crate::weather_ui::body_h(st),
        What::Wifi => {
            let pass = if st.wifi_target.is_empty() { 0 } else { PASS + GAP };
            let n = if st.net.wifi_on { nets(st).len().max(1) as i32 } else { 0 };
            let wires = st.net.wires().len() as i32;
            let wired = if wires > 0 { wires * ROW + GAP } else { 0 };
            // без Wi-Fi остаётся список, а нет и его — строка «не подключено»
            wired + if radio(st) { SWITCH + GAP + pass + n * ROW } else if wires > 0 { 0 } else { ROW }
        }
    }
}

/// нижняя кнопка: полные настройки
fn foot(w: What) -> Option<(&'static str, Act)> {
    let tab = |name, t| Some((name, Act::Ctl(CtlAct::Tab(t))));
    match w {
        What::Sound => tab("настройки звука", "sound"),
        What::Dnd => tab("настройки уведомлений", "notif"),
        What::Night => tab("время и место", "place"),
        What::Theme => tab("тема и цвет", "color"),
        What::Weather => tab("место и погода", "place"),
        What::Wifi => Some(("все подключения", Act::NetEditor)),
        What::Rec => Some(("начать запись", Act::Ctl(CtlAct::RecStart))),
        What::Light | What::Coffee | What::Battery | What::Calc => None,
    }
}

pub fn height(st: &State) -> i32 {
    match st.ctl_quick.sheet {
        Some((What::Calc, ..)) => 2 * IN + body_h(st, What::Calc),
        Some((w, ..)) => TITLE + body_h(st, w) + if foot(w).is_some() { GAP + FOOT } else { IN },
        None => 0,
    }
}

pub fn draw(ui: &mut Ui, st: &State, panel: R) {
    let Some((what, open, at)) = st.ctl_quick.sheet else { return };
    let f = Frame {
        title: match what {
            What::Sound => "звук",
            What::Light => "яркость",
            What::Coffee => "кофеин",
            What::Dnd => "не беспокоить",
            What::Night => "ночной свет",
            What::Theme => "тема",
            What::Battery => "батарея",
            What::Rec => "запись",
            // чем занят или почему не вышло — на месте заголовка
            What::Wifi if !st.net.msg.is_empty() => &st.net.msg,
            What::Wifi => "сеть",
            What::Calc => "",
            What::Weather => crate::weather::ready(st).map_or("погода", |w| &w.place),
        },
        ink: if what == What::Wifi && !st.net.msg.is_empty() && !st.net.busy { ui.t.alert } else { ui.t.text_hi },
        height: height(st),
        open,
        at,
        close: Act::Ctl(CtlAct::Quick(what, false)),
        foot: foot(what),
    };
    frame(ui, st, panel, f, |ui, area, late| {
        let area = if foot(what).is_some() { R::new(area.x, area.y, area.w, area.h - GAP) } else { area };
        rolled(ui, st, &st.ctl_quick.roll, area, body_h(st, what), late, |ui, r| body(ui, st, what, r));
    });
}

/// содержимое окошка: то же показывают и окошки бара (barpop.rs)
pub(crate) fn body(ui: &mut Ui, st: &State, what: What, r: R) {
    match what {
            What::Sound => sound_body(ui, st, r),
            What::Light => light_body(ui, st, r),
            What::Coffee => {
                let c = &st.caffeine;
                let act = |m| Act::Ctl(CtlAct::Coffee(m));
                timer_body(ui, st, r, ("не засыпать", c.on, c.left_note()), Act::Caffeine, st.set.caffeine_mins, &act)
            }
            What::Dnd => {
                let on = st.set.dnd;
                let left = crate::caffeine::dnd_left(on, st.set.dnd_until).map(crate::caffeine::left_text);
                let act = |m| Act::Ctl(CtlAct::DndFor(m));
                timer_body(ui, st, r, ("без карточек", on, left), Act::CtlTile("dnd".into()), st.set.dnd_mins, &act)
            }
            What::Night => night_body(ui, st, r),
            What::Theme => theme_body(ui, st, r),
            What::Battery => battery_body(ui, st, r),
            What::Rec => {
                let p = &st.set.record_settings;
                let list = [30, 60].map(|n| (format!("{n} FPS"), Act::Ctl(CtlAct::RecFps(n))));
                choice(ui, st, r, r.y, "fps", &list, Some(usize::from(p.rate() == 60)));
                use crate::record_opts::Format::{Mkv, Mp4, Webm};
                let all = [(Webm, "WebM"), (Mp4, "MP4"), (Mkv, "MKV")];
                let list = all.map(|(f, name)| (name.to_string(), Act::Ctl(CtlAct::RecFormat(f))));
                choice(ui, st, r, r.y + TIME + GAP, "format", &list, all.iter().position(|x| x.0 == p.format));
                for (i, (name, on, mic)) in [("звук системы", p.sound_system, false), ("микрофон", p.sound_mic, true)].into_iter().enumerate() {
                    let y = r.y + 2 * (TIME + GAP) + i as i32 * (SWITCH + GAP);
                    switch_row(ui, R::new(r.x, y, r.w, SWITCH), name, on, Act::RecordSound(mic));
                }
            }
            What::Wifi => wifi_body(ui, st, r),
            What::Calc => crate::calc::draw(ui, st, r),
            What::Weather => crate::weather_ui::body(ui, st, r),
    }
}

/// показывает ли что-нибудь сейчас батарею подробно: окошко бара или плитка панели
pub fn battery_open(st: &State) -> bool {
    st.popup_is("bat") || st.popup_is("control") && matches!(st.ctl_quick.sheet, Some((What::Battery, true, _)))
}

const CHARGE: i32 = 92;
const MODES: i32 = 64;
const CHART: i32 = 172;
const TOTAL: i32 = 96;
const APP: i32 = 50;
/// программ в списке
const APPS: usize = 5;

/// время в программах: за выбранный блок графика или за все сутки
fn used(st: &State) -> Vec<(&str, u64)> {
    use crate::battery_history::{first_block, STEP};
    let first = first_block();
    match st.pop.hours.filter(|h| *h >= first) {
        Some(h) => st.screen_time.between(h, h + STEP),
        None => st.screen_time.between(first, first + 24),
    }
}

/// место под списком программ: по всем суткам, чтобы окошко не прыгало от выбора часов
fn apps_rows(st: &State) -> i32 {
    let first = crate::battery_history::first_block();
    st.screen_time.between(first, first + 24).len().clamp(1, APPS) as i32
}

fn battery_h(st: &State) -> i32 {
    let modes = if st.profiles.is_some() { MODES + GAP } else { 0 };
    if st.sys.bat.is_none() {
        return modes;
    }
    let limit = if st.bat_limit.is_some() { HEAD + TIME + GAP } else { 0 };
    let time = if st.screen_time.enabled() { TOTAL + apps_rows(st) * APP } else { CHARGE };
    CHARGE + GAP + modes + limit + CHART + GAP + time
}

fn battery_body(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let card = if t.light { pal(ui).knob } else { t.surface_hi.alpha(1.0) };
    let mut y = r.y;
    if let Some(b) = st.sys.bat {
        let c = R::new(r.x, y, r.w, CHARGE);
        blob(ui, c, 22, card);
        let low = b.pct <= 15 && !b.charging && !b.plugged;
        let ink = if low { t.alert } else { t.text_hi };
        let num = format!("{}%", b.pct);
        let w = ui.cv.text_in(ui.f, px(28), R::new(c.x + 18, c.y + 14, 120, 36), &num, ink);
        let state = crate::i18n::tr(if b.charging { "заряжается" } else if b.plugged { "от сети" } else { "от батареи" });
        // мощность — только когда её правда меряют
        let state = if b.watts >= 0.1 && !b.plugged {
            crate::tf!("{}, {:.0} Вт", "{}, {:.0} W", state, b.watts)
        } else {
            state.to_string()
        };
        ui.cv.text_in(ui.f, PX, R::new(c.x + 28 + w, c.y + 16, 150, 34), &state, t.text_dim);
        if let Some(m) = b.mins {
            let left = crate::screen_time_ui::duration(u64::from(m) * 60_000);
            ui.cv.text_right(ui.f, PX, R::new(c.x, c.y + 16, c.w - 18, 34), &left, t.text);
        }
        let bar = R::new(c.x + 18, c.bottom() - 28, c.w - 36, 10);
        blob(ui, bar, 5, t.dim);
        blob(ui, R::new(bar.x, bar.y, (bar.w * i32::from(b.pct) / 100).max(10), bar.h), 5, ink);
        y += CHARGE + GAP;
    }
    if st.profiles.is_some() {
        crate::ctlpanel::profile(ui, st, R::new(r.x, y, r.w, MODES), "bat-profile", card);
        y += MODES + GAP;
    }
    let Some(b) = st.sys.bat else { return };
    // предел заряда: только если ноутбук его умеет
    if let Some(lim) = st.bat_limit {
        y = caption(ui, r, y, "заряжать до");
        let steps = crate::batlimit::STEPS;
        let act = |v| if st.bat_limit_busy { Act::Block } else { Act::BatLimit(v) };
        let list = steps.map(|v| (format!("{v}%"), act(v)));
        choice(ui, st, r, y, "limit", &list, steps.iter().position(|v| *v == lim));
        y += TIME + GAP;
    }
    let c = R::new(r.x, y, r.w, CHART);
    blob(ui, c, 22, card);
    let first = crate::battery_history::first_block();
    let picked = st.pop.hours.filter(|h| *h >= first);
    crate::battery_history::chart(ui, c, &st.battery_history, b.pct, picked, &|h| Act::Ctl(CtlAct::Hours(h)));
    y += CHART + GAP;
    if !st.screen_time.enabled() {
        let c = R::new(r.x, y, r.w, CHARGE);
        blob(ui, c, 22, card);
        let bw = ui.w(PX, "включить") + 32;
        let live = st.screen_time.available;
        let tr = R::new(c.x + 18, c.y + 18, c.w - bw - 48, 24);
        ui.text_in(PX, tr, "время в программах", t.text_hi);
        let why = if live { "учёт выключен, хранится только здесь" } else { "здесь недоступно" };
        ui.wrap(px(14), R::new(tr.x, tr.bottom(), tr.w, 40), why, t.text_dim, 2);
        crate::setnew::pill(ui, R::new(c.right() - 16 - bw, c.cy() - 18, bw, 36), "включить", live, live, Act::Ctl(CtlAct::Track));
        return;
    }
    let list = used(st);
    let total: u64 = list.iter().map(|a| a.1).sum();
    let when = match picked {
        Some(h) => {
            let (a, z) = (h.rem_euclid(24), (h + crate::battery_history::STEP).rem_euclid(24));
            crate::tf!("в программах с {:02}:00 до {:02}:00", "in apps from {:02}:00 to {:02}:00", a, z)
        }
        None => crate::i18n::tr("в программах за сутки").to_string(),
    };
    ui.cv.text_in(ui.f, PX, R::new(r.x + 6, y, r.w - 12, 22), &when, t.text_dim);
    big_time(ui, R::new(r.x + 6, y + 24, r.w - 12, 58), total / 60_000);
    y += TOTAL;
    let n = apps_rows(st);
    if list.is_empty() {
        let c = R::new(r.x, y, r.w, APP);
        blob(ui, c, 22, card);
        ui.text_center(PX, c, "в эти часы ничего", t.text_dim);
        return;
    }
    let shown = list.len().min(n as usize);
    for (i, (id, ms)) in list.into_iter().take(shown).enumerate() {
        let c = R::new(r.x, y, r.w, APP - 2);
        crate::setnew::plate(ui, c, i == 0, i + 1 == shown, card);
        let app = st.apps.iter().find(|a| a.id.eq_ignore_ascii_case(id) || a.wm_class.eq_ignore_ascii_case(id));
        let icon = crate::icons::icon_for(&st.apps, id);
        let k = R::new(c.x + 14, c.cy() - 15, 30, 30);
        if ui.ic.has_app(&icon) {
            ui.app_icon(&icon, k.x, k.y, 30, 1.0);
        } else {
            blob(ui, k, 15, t.dim);
            icon_mid(ui, k, "grid", 16, t.text_hi);
        }
        // имена программ — как есть; ярлыка нет — последнее слово из org.kde.kate
        let name = app.map(|a| a.name.as_str()).filter(|s| !s.is_empty()).unwrap_or(id.rsplit('.').next().unwrap_or(id));
        let time = crate::screen_time_ui::duration(ms);
        let tw = ui.f.width(PX, &time);
        ui.cv.text_right(ui.f, PX, R::new(c.x, c.y, c.w - 18, c.h), &time, t.text_dim);
        ui.cv.text_in(ui.f, PX, R::new(k.right() + 12, c.y, c.right() - k.right() - tw - 42, c.h), name, t.text);
        y += APP;
    }
}

/// крупное время: цифры большие, подписи мелкие по их нижнему краю
pub(crate) fn big_time(ui: &mut Ui, r: R, mins: u64) {
    let t = ui.t;
    let big = px(46);
    let mut parts = vec![];
    if mins >= 60 {
        parts.push(((mins / 60).to_string(), "ч"));
    }
    parts.push(((mins % 60).to_string(), "мин"));
    let mut x = r.x;
    for (num, unit) in parts {
        x += ui.cv.text_in(ui.f, big, R::new(x, r.y, r.right() - x, r.h), &num, t.text_hi) + 5;
        // единицы — с маленькой и в настройках
        x += ui.cv.text_in(ui.f, px(14), R::new(x, r.bottom() - 25, 40, 20), crate::i18n::tr(unit), t.text_dim) + 12;
    }
}

/// громкость крупным ползунком; значок глушит
pub(crate) fn volume(ui: &mut Ui, st: &State, b: R) {
    let a = &st.audio;
    bar(ui, st, b, Slide::Out, crate::status::sound_icon(a.volume, a.muted), if a.muted { 0.0 } else { a.volume as f32 }, 0);
    ui.zone(R::new(b.x, b.y, b.h, b.h), Act::VolMute, Cur::Pointer);
}

fn caption(ui: &mut Ui, r: R, y: i32, s: &str) -> i32 {
    let c = ui.t.text_dim;
    ui.text_in(PX, R::new(r.x + 6, y, r.w - 12, HEAD - 4), s, c);
    y + HEAD
}

fn sound_body(ui: &mut Ui, st: &State, r: R) {
    let a = &st.audio;
    let mut y = r.y;
    for mic in [false, true] {
        let list = picks(st, mic);
        y = caption(ui, r, y, if mic { "микрофон" } else { "вывод" });
        if list.is_empty() {
            let c = ui.t.text_dim;
            let s = if mic { "нет микрофонов" } else { "нет устройств" };
            ui.text_center(PX, R::new(r.x, y, r.w, ROW), s, c);
            y += ROW + GAP;
            continue;
        }
        let (slide, icon, v, off, mute) = if mic {
            (Slide::Mic, if a.mic_muted { "micx" } else { "mic" }, a.mic, a.mic_muted, Act::MicMute)
        } else {
            (Slide::Out, if a.muted { "note_off" } else { "music" }, a.volume, a.muted, Act::VolMute)
        };
        let b = R::new(r.x, y, r.w, BAR);
        bar(ui, st, b, slide, icon, if off { 0.0 } else { v as f32 }, 0);
        // значок глушит и возвращает, остальное — ползунок
        ui.zone(R::new(b.x, b.y, BAR, BAR), mute, Cur::Pointer);
        y += BAR + GAP;
        let key = if mic { "mics" } else { "outs" };
        y = rows(ui, st, key, R::new(r.x, y, r.w, 0), list) + GAP;
    }
}

fn light_body(ui: &mut Ui, st: &State, r: R) {
    let mut y = r.y;
    for (slide, icon, name, v, steps) in lights(st) {
        y = caption(ui, r, y, &name);
        bar(ui, st, R::new(r.x, y, r.w, BAR), slide, icon, v, steps);
        y += BAR + GAP;
    }
}

/// главный переключатель окошка: название и выключатель на своей карточке
pub fn switch_row(ui: &mut Ui, r: R, name: &str, on: bool, act: Act) {
    let t = ui.t;
    let card = if t.light { pal(ui).knob } else { t.surface_hi.alpha(1.0) };
    blob(ui, r, 22, card);
    ui.text_in(px(17), R::new(r.x + 18, r.y, r.w - 110, r.h), name, t.text_hi);
    let pill = R::new(r.right() - 62, r.cy() - 14, 46, 28);
    ui.cv.fill(R::new(pill.x - 16, r.y + 17, 1, r.h - 34), t.dim);
    let (back, ball) = if on { (t.red, t.on_accent) } else { (t.dim, t.text) };
    blob(ui, pill, 14, back);
    let bx = if on { pill.right() - 25 } else { pill.x + 3 };
    blob(ui, R::new(bx, pill.y + 3, 22, 22), 11, ball);
    ui.zone(r, act, Cur::Pointer);
}

/// варианты капсулой во всю ширину окошка
fn choice(ui: &mut Ui, st: &State, r: R, y: i32, key: &str, list: &[(String, Act)], now: Option<usize>) {
    let t = ui.t;
    let all = R::new(r.x, y, r.w, TIME);
    let back = if t.light { pal(ui).off } else { t.surface_hi.alpha(1.0) };
    blob(ui, all, TIME / 2, back);
    let n = list.len() as i32;
    let left = |i: i32| all.x + 4 + i * (all.w - 8) / n;
    let cells: Vec<(R, Act)> = list
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let i = i as i32;
            (R::new(left(i), y + 4, left(i + 1) - left(i), TIME - 8), x.1.clone())
        })
        .collect();
    crate::glide::track(ui, st, key, &cells, now, t.text, &|ui, i, c, ink| {
        ui.text_center(PX, c, &list[i].0, ink);
    });
}

/// включатель и время, через которое выключится само; под таймером видно, сколько осталось
fn timer_body(ui: &mut Ui, st: &State, r: R, (name, on, left): (&str, bool, Option<String>), flip: Act, mins: u32, act: &dyn Fn(u32) -> Act) {
    let name = match left {
        Some(s) => crate::tf!("осталось {}", "{} left", s),
        None => crate::i18n::tr(name).to_string(),
    };
    switch_row(ui, R::new(r.x, r.y, r.w, SWITCH), &name, on, flip);
    let y = caption(ui, r, r.y + SWITCH + GAP, "выключить через, минут");
    let list = crate::caffeine::MINS.map(|m| (if m == 0 { "вечно".to_string() } else { m.to_string() }, act(m)));
    let now = crate::caffeine::MINS.iter().position(|m| *m == mins);
    choice(ui, st, r, y, "mins", &list, now);
}

fn night_body(ui: &mut Ui, st: &State, r: R) {
    let on = st.night.on;
    switch_row(ui, R::new(r.x, r.y, r.w, SWITCH), "вечером теплее", on, Act::CtlTile("night".into()));
    let y = caption(ui, r, r.y + SWITCH + GAP, "теплота");
    let list = WARM.map(|(name, k)| (name.to_string(), Act::Ctl(CtlAct::Warm(k))));
    // своё значение из настроек — к ближайшему
    let now = (0..WARM.len()).min_by_key(|i| (WARM[*i].1 - st.set.night_temp).abs());
    choice(ui, st, r, y, "warm", &list, now);
}

fn theme_body(ui: &mut Ui, st: &State, r: R) {
    let s = &st.set;
    let list = [
        ("тёмная".to_string(), Act::SCycle("theme_dark")),
        ("светлая".to_string(), Act::SCycle("theme_light")),
    ];
    choice(ui, st, r, r.y, "theme", &list, Some(usize::from(s.light)));
    let y = caption(ui, r, r.y + TIME + GAP, "тон");
    let t = ui.t;
    let all = R::new(r.x, y, r.w, TIME);
    let back = if t.light { pal(ui).off } else { t.surface_hi.alpha(1.0) };
    blob(ui, all, TIME / 2, back);
    let own = !s.accent.is_empty() || s.wall_accent;
    let list = crate::theme::PRESETS;
    let w = (all.w - 16) / (list.len() as i32 + 1);
    let cell = |i: i32| {
        let c = R::new(all.x + 8 + i * w, y, w, TIME);
        (c, R::new(c.x + (w - 30) / 2, c.cy() - 15, 30, 30))
    };
    // первый — «А»: тон сам берётся с обоев; кружок уже этого цвета
    let (c, dot) = cell(0);
    let from = st.wall_cands.first().copied().or(crate::theme::parse_hex(&s.accent).filter(|_| s.wall_accent));
    let color = from.map_or(t.dim, |h| C(0xff00_0000 | h));
    crate::setnew::swatch(ui, dot, color, s.wall_accent);
    let ink = if crate::theme::lightness(color) > 0.5 { 0x000000 } else { 0xffffff };
    ui.cv.text_center(ui.f, px(14), dot, "А", C::hex(ink));
    ui.zone(c, if s.wall_accent { Act::Block } else { Act::SWall("accent") }, Cur::Pointer);
    for (i, p) in list.iter().enumerate() {
        let (c, dot) = cell(i as i32 + 1);
        crate::setnew::swatch(ui, dot, C(0xff00_0000 | p.accent), !own && s.palette == p.id);
        ui.zone(c, Act::SPreset(i), Cur::Pointer);
    }
}

/// сети: подключённая первой, остальные как пришли — по силе сигнала
pub(crate) fn nets(st: &State) -> Vec<&crate::net::WifiNet> {
    let mut v: Vec<_> = st.net.nets.iter().filter(|n| !n.ssid.is_empty()).collect();
    v.sort_by_key(|n| !n.active);
    v
}

pub fn wifi_open(st: &State) -> bool {
    st.popup_is("net") || st.popup_is("control") && matches!(st.ctl_quick.sheet, Some((What::Wifi, true, _)))
}

/// есть ли Wi-Fi; пока система не ответила — считаем, что есть
fn radio(st: &State) -> bool {
    st.net.wifi_present || !st.net.loaded
}

/// кабель, модем, VPN строками; с галочкой то, через которое идёт интернет
fn wire_rows(ui: &mut Ui, st: &State, r: R) -> i32 {
    let main = st.net.wire(&st.sys.iface, st.sys.mobile);
    let list: Vec<Pick> = st
        .net
        .wires()
        .into_iter()
        .map(|n| Pick {
            icon: match n.kind.as_str() {
                crate::net::MOBILE => "cell",
                crate::net::BT_NET => "bt",
                crate::net::VPN => "lock",
                _ => "lan",
            },
            name: n.name.clone(),
            sub: st.net.kind_name(n),
            on: main == Some(n),
            act: Act::Block,
        })
        .collect();
    if list.is_empty() { r.y } else { rows(ui, st, "wires", R::new(r.x, r.y, r.w, 0), list) + GAP }
}

fn wifi_body(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let on = st.net.wifi_on;
    let top = wire_rows(ui, st, r);
    if !radio(st) {
        if top == r.y {
            ui.text_center(PX, R::new(r.x, r.y, r.w, ROW), "не подключено", t.text_dim);
        }
        return;
    }
    switch_row(ui, R::new(r.x, top, r.w, SWITCH), "Wi-Fi", on, Act::Wifi(!on));
    let mut y = top + SWITCH + GAP;
    if !on {
        return;
    }
    if !st.wifi_target.is_empty() {
        // пароль — сразу под переключателем: к нему не листать
        let card = if t.light { pal(ui).knob } else { t.surface_hi.alpha(1.0) };
        let c = R::new(r.x, y, r.w, PASS);
        blob(ui, c, 22, card);
        let s = crate::tf!("пароль от {}", "password for {}", st.wifi_target);
        pass_card(ui, st, c, &s);
        y += PASS + GAP;
    }
    let list = nets(st);
    if list.is_empty() {
        let s = if st.net.loaded { "сетей не видно" } else { "ищу сети…" };
        ui.text_center(PX, R::new(r.x, y, r.w, ROW), s, t.text_dim);
        return;
    }
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let hide = st.auto_quiet();
    let picks = list
        .iter()
        .enumerate()
        .map(|(i, n)| {
            // имена сетей скрыты настройкой — видно только то, что под мышью
            let seen = !hide || ui.hover(R::new(r.x, y + i as i32 * ROW, r.w, ROW));
            Pick {
                icon: if n.secure && !n.known { "lock" } else { "wifi" },
                name: if seen { n.ssid.clone() } else { "••••••••".into() },
                sub: match (n.active, n.known, n.secure) {
                    (true, ..) => tr("подключено"),
                    (_, true, _) => crate::tf!("сохранена · {} %", "saved · {} %", n.signal),
                    (_, _, true) => crate::tf!("с паролем · {} %", "password · {} %", n.signal),
                    _ => crate::tf!("открытая · {} %", "open · {} %", n.signal),
                },
                on: n.active,
                act: if st.net.busy { Act::Block } else { Act::WifiNet(n.ssid.clone()) },
            }
        })
        .collect();
    rows(ui, st, "nets", R::new(r.x, y, r.w, 0), picks);
}

/// поле пароля и «войти» на готовой подложке c высотой PASS: в окошке панели и в настройках
pub(crate) fn pass_card(ui: &mut Ui, st: &State, c: R, title: &str) {
    let ink = ui.t.text_hi;
    ui.cv.text_in(ui.f, PX, R::new(c.x + 18, c.y + 12, c.w - 36, 22), title, ink);
    let bw = ui.w(PX, "войти") + 32;
    let f = R::new(c.x + 14, c.y + 48, c.w - 36 - bw, 40);
    ui.field(f, &st.wifi_pass, "пароль", st.field_focus == Some("wifi"), true, Act::SField("wifi"));
    let live = !st.net.busy && !st.wifi_pass.text.is_empty();
    let b = R::new(f.right() + 8, f.y, bw, 40);
    crate::setnew::pill(ui, b, "войти", live, live, Act::WifiNet(st.wifi_target.clone()));
}

/// строки устройств; карточка выбранного переезжает на новое. Возвращает низ
pub fn rows(ui: &mut Ui, st: &State, key: &str, b: R, list: Vec<Pick>) -> i32 {
    let t = ui.t;
    let c = if t.light { pal(ui).knob } else { t.surface_hi.alpha(1.0) };
    let at = |i: usize| R::new(b.x, b.y + i as i32 * ROW, b.w, ROW);
    let spans: Vec<(i32, i32)> = (0..list.len()).map(|i| (at(i).y, at(i).bottom())).collect();
    let now = list.iter().position(|p| p.on);
    let band = crate::glide::band(ui, st, key, b.y, &spans, now);
    for (i, p) in list.iter().enumerate() {
        if !p.on && ui.hover(at(i)) {
            blob(ui, at(i), 22, c.fade(0.5));
        }
    }
    if let Some((lo, hi)) = band {
        blob(ui, R::new(b.x, lo, b.w, hi - lo), 22, c);
    }
    let n = list.len();
    for (i, p) in list.into_iter().enumerate() {
        let r = at(i);
        // доля строки под карточкой: кружок и галочка проступают вместе с ней
        let k = band.map_or(0.0, |(lo, hi)| (r.bottom().min(hi) - r.y.max(lo)).max(0) as f32 / ROW as f32);
        row(ui, r, p, k);
    }
    b.y + n as i32 * ROW
}

fn row(ui: &mut Ui, r: R, p: Pick, k: f32) {
    let t = ui.t;
    let knob = R::new(r.x + 12, r.cy() - 19, 38, 38);
    blob(ui, knob, 19, t.dim.lerp(t.red, k));
    icon_mid(ui, knob, p.icon, 21, t.text_hi.lerp(t.on_accent, k));
    let x = knob.right() + 12;
    let w = r.right() - x - if p.on { 46 } else { 14 };
    let ink = t.text.lerp(t.text_hi, k);
    // названия устройств — как есть, без перевода
    if p.sub.is_empty() {
        ui.cv.text_in(ui.f, PX, R::new(x, r.y, w, r.h), &p.name, ink);
    } else {
        ui.cv.text_in(ui.f, PX, R::new(x, r.cy() - 21, w, 22), &p.name, ink);
        ui.cv.text_in(ui.f, px(14), R::new(x, r.cy() + 2, w, 18), &p.sub, t.text_dim);
    }
    if k > 0.0 {
        icon_mid(ui, R::new(r.right() - 44, r.y, 32, r.h), "check", 20, t.text_hi.fade(k));
    }
    if !p.on {
        ui.zone(r, p.act, Cur::Pointer);
    }
}

/// Лежачий ползунок: заливка слева, значок и число поверх двухцветные, как у стоячих плиток
fn bar(ui: &mut Ui, st: &State, r: R, slide: Slide, icon: &str, to: f32, steps: u32) {
    let to = to.clamp(0.0, 1.0);
    let v = {
        let mut all = st.ctl_quick.fills.borrow_mut();
        let was = all.iter().position(|f| f.0 == slide).map(|i| all.swap_remove(i));
        let v = match was.filter(|_| st.animations()) {
            Some((_, v, at)) => follow(v, to, at, 0.05),
            None => to,
        };
        all.push((slide, v, Instant::now()));
        v
    };
    ui.anim |= v != to;
    face(ui, r, icon, v, to, steps);
    ui.zone(r, Act::Ctl(CtlAct::Slide(slide)), Cur::Grab);
}

/// вид лежачего ползунка: v — где заливка сейчас, to — число, к которому она едет
pub fn face(ui: &mut Ui, r: R, icon: &str, v: f32, to: f32, steps: u32) {
    let t = ui.t;
    let p = pal(ui);
    let rad = r.h / 2;
    let back = if t.light { p.off } else { t.surface_hi.alpha(1.0) };
    blob(ui, r, rad, back);
    let edge = r.x + (r.w as f32 * v).round() as i32;
    let sides = [
        (R::new(r.x, r.y, edge - r.x, r.h), p.knob_ink, true),
        (R::new(edge, r.y, r.right() - edge, r.h), t.text, false),
    ];
    let num = format!("{:.0}", to * 100.0);
    for (half, ink, full) in sides {
        if half.w <= 0 {
            continue;
        }
        ui.cv.push_clip(half);
        if full {
            blob(ui, r, rad, p.knob);
        }
        icon_mid(ui, R::new(r.x, r.y, r.h, r.h), icon, 22, ink);
        // у подсветки в несколько ступеней видно, где они
        for i in 1..steps as i32 {
            let x = r.x + r.w * i / steps as i32;
            blob(ui, R::new(x - 2, r.cy() - 2, 4, 4), 2, ink.fade(0.45));
        }
        let w = ui.f.width(PX, &num);
        ui.cv
            .text_in(ui.f, PX, R::new(r.right() - 20 - w, r.y, w + 2, r.h), &num, ink);
        ui.cv.pop_clip();
    }
}

impl App {
    pub(crate) fn quick_sheet(&mut self, what: What, open: bool) {
        // запись уже идёт: выбирать нечего, плитка её заканчивает
        if what == What::Rec && open && self.st.record.is_some() {
            self.record_stop(false);
            self.dirty(&SKind::Popup);
            return;
        }
        let q = &mut self.st.ctl_quick;
        q.sheet = Some((what, open, Instant::now()));
        if open {
            q.roll = Roll::default();
            q.fills.borrow_mut().clear();
        }
        if what == What::Wifi {
            self.st.wifi_target.clear();
            self.st.wifi_pass.clear();
            self.st.field_focus = None;
            if open && self.st.net.wifi_on {
                self.wifi_look();
            }
        }
        if what == What::Battery && open {
            self.st.pop.hours = None;
            self.battery_refresh();
        }
        self.resize_popup();
        self.dirty(&SKind::Popup);
    }

    /// свежие режим питания, предел заряда и история
    pub(crate) fn battery_refresh(&mut self) {
        self.power_profiles(None);
        if self.st.sys.bat.is_some() {
            self.bat_limit_read();
            self.battery_history_opened();
        }
    }

    /// правая кнопка по плитке: её быстрые настройки; true — нажатие съедено
    pub(crate) fn quick_open(&mut self, a: &Act) -> bool {
        let what = match a {
            Act::CtlVol => What::Sound,
            Act::CtlBright => What::Light,
            Act::Caffeine => What::Coffee,
            Act::Ctl(CtlAct::Rec) => What::Rec,
            Act::Ctl(CtlAct::Quick(w, true)) => *w,
            Act::CtlTile(k) => match crate::ctlpanel::sheet_of(k) {
                Some(w) => w,
                None => return false,
            },
            _ => return false,
        };
        if !self.st.popup_is("control") || is_open(&self.st) {
            return false;
        }
        self.quick_sheet(what, true);
        true
    }

    /// значок плитки нажали и держат: через полсекунды откроется его раздел настроек
    pub(crate) fn quick_hold(&mut self, act: &Act, zone: R, y: f64) {
        self.st.ctl_quick.held = None;
        if !self.st.popup_is("control") || self.st.ctl_edit.is_some() || is_open(&self.st) || crate::btsheet::is_open(&self.st) {
            return;
        }
        let Some(tab) = crate::ctlpanel::settings_of(act, zone, y) else { return };
        let at = Instant::now();
        self.st.ctl_quick.held = Some(at);
        let act = act.clone();
        let _ = self.handle.insert_source(calloop::timer::Timer::from_duration(HOLD), move |_, _, app: &mut App| {
            let still = app.press.as_ref().is_some_and(|p| !p.moved && p.act == act);
            if app.st.ctl_quick.held == Some(at) && still {
                app.st.ctl_quick.held = None;
                // отпускание после этого уже ничего не нажимает
                app.press = None;
                if tab.is_empty() {
                    app.on_click(Act::NetEditor, 0x110, 0, R::new(0, 0, 0, 0));
                } else {
                    app.ctl_act(CtlAct::Tab(tab));
                }
            }
            calloop::timer::TimeoutAction::Drop
        });
    }

    /// ползунок ведут: v — доля ширины
    pub(crate) fn quick_slide(&mut self, s: Slide, v: f32) {
        let v = v.clamp(0.0, 1.0);
        match s {
            Slide::Out => return self.ctl_volume(v as f64),
            Slide::Mic => {
                // тянут заглушённый — значит, хотят говорить
                if self.st.audio.mic_muted {
                    self.st.audio.mic_muted = false;
                    crate::audio::toggle_mic();
                }
                self.st.audio.mic = v as f64;
                crate::audio::set_mic(v as f64);
            }
            Slide::Light(i) => {
                let i = i as usize;
                if first_screen(&self.st).is_none_or(|f| f == i) {
                    return self.ctl_brightness(v);
                }
                let Some(l) = self.st.lights.get_mut(i) else { return };
                let least = u64::from(!l.kbd);
                let to = ((v * l.max as f32).round() as u64).max(least);
                if to == l.now {
                    return;
                }
                l.now = to;
                crate::leds::set_light(l);
            }
        }
        // запоздалый ответ системы не дёргает ползунок назад
        self.st.ctl_hold = Some(Instant::now() + std::time::Duration::from_millis(1200));
        self.dirty(&SKind::Popup);
    }

    /// колесо: над ползунком — его шаг, иначе список
    pub(crate) fn quick_wheel(&mut self, a: &Act, up: bool) {
        let slide = match a {
            Act::Ctl(CtlAct::Slide(s)) => Some(*s),
            Act::VolMute => Some(Slide::Out),
            Act::MicMute => Some(Slide::Mic),
            _ => None,
        };
        let Some(s) = slide else {
            self.st.ctl_quick.roll.by(up);
            return self.dirty(&SKind::Popup);
        };
        let (now, step) = match s {
            Slide::Out => (self.st.audio.volume as f32, 0.05),
            Slide::Mic => (self.st.audio.mic as f32, 0.05),
            Slide::Light(_) => lights(&self.st)
                .iter()
                .find(|l| l.0 == s)
                .map_or((0.0, 0.05), |l| (l.3, if l.4 > 0 { 1.0 / l.4 as f32 } else { 0.05 })),
        };
        self.quick_slide(s, now + if up { step } else { -step });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::audio::Port;
    use crate::leds::Light;
    use crate::{config::Settings, wm::Wm};

    pub(crate) fn fill(st: &mut State) {
        let port = |n: &str, d: &str| Port { name: n.into(), desc: d.into() };
        let dev = |name: &str, desc: &str, ports: Vec<Port>| Dev {
            name: name.into(),
            desc: desc.into(),
            port: ports.first().map_or(String::new(), |p| p.name.clone()),
            ports,
            ..Default::default()
        };
        let a = &mut st.audio;
        a.sinks = vec![
            dev("alsa_output.pci", "Built-in Audio", vec![port("analog-output-speaker", "Speakers"), port("analog-output-headphones", "Headphones")]),
            dev("bluez_output.1", "CMF Headphone Pro", vec![]),
        ];
        a.sink = "alsa_output.pci".into();
        a.sources = vec![
            dev("alsa_input.usb", "fifine Microphone", vec![]),
            dev("alsa_input.pci", "Built-in Audio", vec![port("analog-input", "Analog Input")]),
        ];
        a.source = "alsa_input.usb".into();
        (a.volume, a.mic) = (0.45, 0.8);
        st.leds.bright = Some(0.72);
        st.lights = vec![
            Light { kbd: false, name: "intel_backlight".into(), max: 1000, now: 720 },
            Light { kbd: true, name: "tpacpi::kbd_backlight".into(), max: 2, now: 1 },
        ];
    }

    pub(crate) fn opened(st: &mut State, what: What) {
        st.ctl_quick.sheet = Some((what, true, Instant::now() - std::time::Duration::from_secs(2)));
    }

    pub(crate) fn closed(st: &mut State, what: What) {
        st.ctl_quick.sheet = Some((what, false, Instant::now()));
    }

    #[test]
    fn devices_and_ports_become_rows() {
        let mut st = State::new(Settings::default(), Wm::default());
        fill(&mut st);
        let v = picks(&st, false);
        // разъёмы выбранного — своими строками, активна одна
        let names: Vec<_> = v.iter().map(|p| (p.name.as_str(), p.icon, p.on)).collect();
        assert_eq!(names, [
            ("Speakers", "speaker", true),
            ("Headphones", "dev_headphones", false),
            ("CMF Headphone Pro", "dev_headphones", false),
        ]);
        assert_eq!(v[1].act, Act::SinkPort("alsa_output.pci".into(), "analog-output-headphones".into()));
        assert_eq!(v[2].act, Act::Sink("bluez_output.1".into()));
        assert_eq!(picks(&st, true).iter().filter(|p| p.on).count(), 1);
    }

    #[test]
    fn only_the_screen_is_left_when_nothing_else_glows() {
        let mut st = State::new(Settings::default(), Wm::default());
        fill(&mut st);
        let v = lights(&st);
        assert_eq!(v.iter().map(|l| (l.1, l.3, l.4)).collect::<Vec<_>>(), [("sun", 0.72, 0), ("dev_kbd", 0.5, 2)]);
        st.lights.truncate(1);
        assert_eq!(lights(&st).len(), 1);
        // список подсветок ещё не пришёл — экран всё равно есть
        st.lights.clear();
        assert_eq!(lights(&st)[0].0, Slide::Light(u8::MAX));
    }
}
