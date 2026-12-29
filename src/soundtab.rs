// Настройки → звук: замена pavucontrol. Подвкладки: программы (громкость и выход каждой), устройства
// (громкости, разъёмы, режимы карт), микрофон (уровень, «слышать себя»), эквалайзер.
// Сами процессы обработки — soundfx.rs, разговор с сервером — audio.rs.

use crate::app::{App, SKind, State};
use crate::audio::{self, Dev, Stream};
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::settings::{opt_btn, title};
use crate::soundfx::{self, eq_key, BANDS, FREQS, LEVEL_CELLS, MAX_DB, PRESETS};
use crate::ui::{Act, Cur, Tone, Ui};

pub const DROP: &str = "sound_pick";
pub(crate) const PAGES: &[(&str, &str)] =
    &[("apps", "программы"), ("devs", "устройства"), ("mic", "микрофон"), ("eq", "эквалайзер"), ("players", "плееры")];

/// какой список открыт: программа, устройство или карта — по имени
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Out(String),
    Mic(String),
    Port(String),
    Card(String),
    EqDev,
    EqPreset,
}

/// true в Vol, Mute, Default, Forget — микрофон, false — выход
#[derive(Clone, Debug, PartialEq)]
pub enum SndAct {
    Page(&'static str),
    Pick(Pick),
    Vol(bool, String),
    Mute(bool, String),
    /// громкость и тишина программы: воспроизведение или запись, номер потока
    AppVol(bool, u32),
    AppMute(bool, u32),
    Default(bool, String),
    Forget(bool, String),
    Hear,
    /// запрет программам менять громкость микрофона
    LockMic,
    /// перезапустить службы: false — звук, true — bluetooth
    Restart(bool),
    EqOn,
    EqBand(u8),
    EqSave,
    EqDel,
}

#[derive(Default)]
pub struct Tab {
    pub page: &'static str,
    pick: Option<Pick>,
    /// чей эквалайзер на экране; пусто — выхода по умолчанию
    eq_dev: String,
    /// уровень микрофона, клеток
    pub level: i32,
    pub hear: bool,
    /// запрет менять громкость микрофона: включён ли и переспросили ли (рвёт звук на секунду)
    pub lock: bool,
    pub lock_armed: bool,
    pub fail: Option<&'static str>,
    /// перезапуск: о каком переспросили и какой идёт
    pub armed: Option<bool>,
    pub busy: Option<bool>,
}

pub(crate) fn act(a: SndAct) -> Act {
    Act::Sound(a)
}

pub(crate) fn page(st: &State) -> &'static str {
    if st.sound.page.is_empty() { "apps" } else { st.sound.page }
}

fn shown(st: &State, p: &str) -> bool {
    st.settings_shown && st.stab == "sound" && page(st) == p
}

pub(crate) fn dev_label(st: &State, l: &[Dev], name: &str) -> Option<String> {
    l.iter().find(|d| d.name == name).map(|d| audio::label(&st.set, d))
}

pub(crate) fn eq_dev(st: &State) -> Option<&Dev> {
    let l = &st.audio.sinks;
    l.iter()
        .find(|d| d.name == st.sound.eq_dev)
        .or_else(|| l.iter().find(|d| d.name == st.audio.sink))
        .or(l.first())
}

pub(crate) fn eq_of(st: &State) -> soundfx::Eq {
    eq_dev(st).and_then(|d| st.set.audio_eq.get(&eq_key(d))).cloned().unwrap_or_default()
}

/// готовый или свой пресет с такими же полосами: (ключ для списка, имя)
pub(crate) fn preset_of(st: &State, g: &soundfx::Gains) -> Option<(String, String)> {
    if let Some(i) = PRESETS.iter().position(|p| p.1 == *g) {
        return Some((format!("p:{i}"), PRESETS[i].0.into()));
    }
    let own = st.set.audio_eq_presets.iter().find(|p| p.1 == g)?;
    Some((format!("o:{}", own.0), own.0.clone()))
}

/// варианты и текущее значение открытого списка (dropdown.rs по ключу DROP)
pub fn drop_spec(st: &State) -> Option<(Vec<(String, String)>, String)> {
    let a = &st.audio;
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let devs = |l: &[Dev]| -> Vec<(String, String)> {
        l.iter().map(|d| (d.name.clone(), audio::label(&st.set, d))).collect()
    };
    // запомненное устройство отключено — всё равно в списке, чтобы было видно, что выбрано
    let route = |l: &[Dev], cur: Option<&String>| {
        let mut v = vec![(String::new(), tr("по умолчанию"))];
        v.extend(devs(l));
        let cur = cur.cloned().unwrap_or_default();
        if !v.iter().any(|x| x.0 == cur) {
            v.push((cur.clone(), format!("{} · {}", short(&cur), tr("не подключено"))));
        }
        (v, cur)
    };
    let ports = |l: &[audio::Port]| l.iter().map(|p| (p.name.clone(), p.desc.clone())).collect();
    Some(match st.sound.pick.as_ref()? {
        Pick::Out(k) => route(&a.sinks, st.set.audio_routes.get(k)),
        Pick::Mic(k) => route(&a.sources, st.set.audio_mics.get(k)),
        Pick::Port(s) => {
            let d = a.sinks.iter().find(|d| d.name == *s)?;
            (ports(&d.ports), d.port.clone())
        }
        Pick::Card(c) => {
            let c = a.cards.iter().find(|x| x.name == *c)?;
            (ports(&c.profiles), c.profile.clone())
        }
        Pick::EqDev => (devs(&a.sinks), eq_dev(st)?.name.clone()),
        Pick::EqPreset => {
            let mut v: Vec<_> =
                PRESETS.iter().enumerate().map(|(i, p)| (format!("p:{i}"), tr(p.0))).collect();
            v.extend(st.set.audio_eq_presets.keys().map(|n| (format!("o:{n}"), n.clone())));
            (v, preset_of(st, &eq_of(st).gains).map(|p| p.0).unwrap_or_default())
        }
    })
}

/// имя узла без служебной приставки: описания у отключённого устройства не спросить
pub(crate) fn short(name: &str) -> &str {
    let s = name.split_once('.').map_or(name, |x| x.1);
    match s.char_indices().nth(24) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

// ── рисование ───────────────────────────────────────────────────────────────

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    // «плееры» здесь отдельной вкладкой окна
    let pages = &PAGES[..PAGES.len() - 1];
    let (n, gap) = (pages.len() as i32, 6);
    let bw = (b.w - gap * (n - 1)) / n;
    let cur = page(st);
    for (i, (id, name)) in pages.iter().enumerate() {
        let r = R::new(b.x + i as i32 * (bw + gap), b.y, bw, 26);
        let tone = if cur == *id { Tone::Primary } else { Tone::Plain };
        ui.button(r, name, "", tone, false, true, act(SndAct::Page(id)));
    }
    let mut b = R::new(b.x, b.y + 46, b.w, b.h);
    if !st.audio.ready || (st.audio.sinks.is_empty() && st.audio.sources.is_empty()) {
        note(ui, b, "звуковой сервер не отвечает");
        return rescue(ui, st, R::new(b.x, b.y + 34, b.w, b.h));
    }
    if let Some(f) = st.sound.fail {
        ui.text_in(PX, R::new(b.x, b.y, b.w, 20), f, ui.t.ember);
        b.y += 28;
    }
    match cur {
        "devs" => devices(ui, st, b),
        "mic" => mic(ui, st, b),
        "eq" => eq(ui, st, b),
        _ => apps(ui, st, b),
    }
}

fn note(ui: &mut Ui, r: R, s: &str) {
    ui.text_in(PX, R::new(r.x, r.y, r.w, 20), s, ui.t.text_faint);
}

fn app_icon(ui: &mut Ui, st: &State, s: &Stream, x: i32, y: i32) {
    let names: Vec<String> =
        s.icon.iter().map(|n| crate::icons::icon_for(&st.apps, n)).collect();
    if let Some(n) = names.iter().find(|n| ui.ic.has_app(n)).or(names.first()) {
        ui.app_icon(n, x, y, 16, if s.muted { 0.4 } else { 1.0 });
    }
}

fn stream_label(s: &Stream) -> String {
    if s.title.is_empty() || s.title == s.app {
        s.app.clone()
    } else {
        format!("{} — {}", s.app, s.title)
    }
}

pub(crate) fn percent(v: f64, muted: bool) -> String {
    if muted {
        crate::i18n::tr("тихо").into()
    } else {
        format!("{:.0}%", v * 100.0)
    }
}

/// красный перегруза — свой, а не темы: акцент бывает любым
const OVER: C = C(0xffff2a2a);

/// ползунок громкости до 150%: до 100% обычный, выше — красный хвост, на 100% — отметка
fn volume(ui: &mut Ui, r: R, text: &str, v: f64, muted: bool, a: SndAct) {
    const CELLS: i32 = 30;
    let t = ui.t;
    let hot = v > 1.005;
    ui.text_in(PX, R::new(r.x, r.y, r.w - 60, 20), text, t.text);
    let c = if hot && !muted { OVER } else { t.red };
    ui.text_right(PX, R::new(r.x, r.y, r.w, 20), &percent(v, muted), c);
    let z = R::new(r.x, r.y + 18, r.w, 22);
    let hov = ui.hover(z);
    let (on, off) = if hov { (t.ember, t.surface_hi) } else { (t.red, t.surface.lerp(t.border, 0.3)) };
    let (on, over) = if muted { (t.text_faint, t.text_faint) } else { (on, OVER) };
    let hundred = (CELLS as f64 / audio::MAX_VOL).round() as i32;
    let at = |i: i32| r.x + i * r.w / CELLS;
    let fill = v.min(audio::MAX_VOL) / audio::MAX_VOL * CELLS as f64;
    for i in 0..CELLS {
        let cell = R::new(at(i), r.y + 24, at(i + 1) - at(i) - 2, 12);
        ui.cv.fill(cell, off);
        let w = (cell.w as f64 * (fill - i as f64).clamp(0.0, 1.0)).round() as i32;
        if w > 0 {
            ui.cv.fill(R::new(cell.x, cell.y, w, cell.h), if i >= hundred { over } else { on });
        }
    }
    // выше и ниже полоски, в промежутке между клетками
    let x = at(hundred) - 2;
    ui.cv.fill(R::new(x, r.y + 20, 2, 20), t.text_hi);
    ui.cv.fill(R::new(x - 2, r.y + 20, 6, 2), t.text_hi);
    ui.zone(z, act(a), Cur::Pointer);
}

/// место на ползунке → громкость; у самой отметки прилипает к 100%
fn at_slider(frac: f64) -> f64 {
    let v = frac.clamp(0.0, 1.0) * audio::MAX_VOL;
    // вокруг отметки ползунок стоит, дальше трогается с неё же: без прыжка вдогонку за мышью
    const STICK: f64 = 0.03;
    let far = |d: f64, room: f64| (d - STICK).max(0.0) * room / (room - STICK);
    if v < 1.0 { 1.0 - far(1.0 - v, 1.0) } else { 1.0 + far(v - 1.0, audio::MAX_VOL - 1.0) }
}

/// почему программа там, где она есть; true — не там, где просили
pub(crate) fn whence(st: &State, l: &[Dev], saved: Option<&String>, at: &str, main: &str) -> (String, bool) {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    match saved {
        Some(s) if s == at => (tr("запомнено"), false),
        Some(s) => match dev_label(st, l, s) {
            Some(n) => (crate::tf!("запомнено другое: {}", "remembered another: {}", n), true),
            None => (tr("запомненное не подключено"), true),
        },
        None if at.is_empty() => (tr("ещё не подключено"), false),
        None if at == main => (tr("по умолчанию"), false),
        None => (tr("выбрано не здесь"), false),
    }
}

/// программы одного рода: громкость, тишина и устройство, где они сейчас на самом деле
fn app_rows(ui: &mut Ui, st: &State, b: R, mut y: i32, mic: bool) -> i32 {
    let a = &st.audio;
    let (bw, bx) = app_col(ui, st, b);
    let sw = bx - b.x - 26 - 28 - 14;
    let (l, devs, main, routes) = if mic {
        (&a.records, &a.sources, &a.source, &st.set.audio_mics)
    } else {
        (&a.streams, &a.sinks, &a.sink, &st.set.audio_routes)
    };
    for s in l {
        app_icon(ui, st, s, b.x + 2, y + 20);
        volume(ui, R::new(b.x + 26, y, sw, 40), &stream_label(s), s.vol, s.muted, SndAct::AppVol(mic, s.idx));
        let icon = match (s.muted, mic) {
            (true, _) => "mute",
            (_, true) => "mic",
            _ => "speaker",
        };
        ui.ghost(R::new(b.x + 26 + sw + 4, y + 18, 24, 22), icon, act(SndAct::AppMute(mic, s.idx)));
        let at = if mic { a.source_of(s) } else { a.sink_of(s) };
        let val = dev_label(st, devs, at).unwrap_or_else(|| "—".into());
        let pick = if mic { Pick::Mic(s.key.clone()) } else { Pick::Out(s.key.clone()) };
        opt_btn(ui, R::new(bx, y + 1, bw, 26), "", &val, act(SndAct::Pick(pick)));
        let (why, astray) = whence(st, devs, routes.get(&s.key), at, main);
        let c = if astray { ui.t.ember } else { ui.t.text_faint };
        ui.text_in(PX, R::new(bx + 8, y + 28, bw - 8, 16), &why, c);
        y += 52;
    }
    y
}

/// правый столбец программ: ширина — по самому длинному имени устройства — и левый край
fn app_col(ui: &mut Ui, st: &State, b: R) -> (i32, i32) {
    let a = &st.audio;
    let at = a.streams.iter().map(|s| (&a.sinks, a.sink_of(s)));
    let names = at.chain(a.records.iter().map(|s| (&a.sources, a.source_of(s))));
    let widest = names.filter_map(|(l, n)| dev_label(st, l, n)).map(|n| ui.w(PX, &n)).max();
    // 46 — поля и стрелка кнопки (opt_btn)
    let bw = (widest.unwrap_or(0) + 46).clamp(140, 210);
    (bw, b.right() - bw)
}

/// «звук сломался»: перезапуск служб, вторым щелчком — чтобы не оборвать разговор случайно
fn rescue(ui: &mut Ui, st: &State, b: R) {
    let half = (b.w - 20) / 2;
    let y = title(ui, b.x, b.y, b.w, "если что-то сломалось");
    for (bt, x, name) in [(false, b.x, "перезапустить звук"), (true, b.x + half + 20, "перезапустить bluetooth")] {
        let armed = st.sound.armed == Some(bt);
        let text = match st.sound.busy {
            Some(k) if k == bt => "перезапускаю…",
            _ if armed => "точно? связь прервётся",
            _ => name,
        };
        let tone = if armed { Tone::Danger } else { Tone::Plain };
        let icon = if armed { "" } else { "reboot" };
        ui.button(R::new(x, y, half, 28), text, icon, tone, false, st.sound.busy.is_none(), act(SndAct::Restart(bt)));
        note(ui, R::new(x, y + 34, half, 16), if bt { "спросит пароль" } else { "PipeWire и WirePlumber, без пароля" });
    }
}

fn apps(ui: &mut Ui, st: &State, b: R) {
    let a = &st.audio;
    let (bw, bx) = app_col(ui, st, b);
    let mut y = title(ui, b.x, b.y, b.w, "играют сейчас");
    if a.streams.is_empty() {
        note(ui, R::new(b.x, y, b.w, 20), "тишина: включи музыку или игру, и программа появится здесь");
        y += 28;
    }
    y = app_rows(ui, st, b, y, false);
    y = title(ui, b.x, y + 6, b.w, "слушают микрофон");
    if a.records.is_empty() {
        note(ui, R::new(b.x, y, b.w, 20), "никто не записывает");
        y += 28;
    }
    y = app_rows(ui, st, b, y, true);
    // кого сейчас не слышно, но чьё место запомнено
    let idle = |routes: &std::collections::BTreeMap<String, String>, l: &[Stream], mic: bool| {
        routes
            .iter()
            .filter(|(k, _)| !l.iter().any(|s| s.key == **k))
            .map(|(k, v)| (mic, k.clone(), v.clone()))
            .collect::<Vec<_>>()
    };
    let mut kept = idle(&st.set.audio_routes, &a.streams, false);
    kept.extend(idle(&st.set.audio_mics, &a.records, true));
    if kept.is_empty() {
        return;
    }
    y = title(ui, b.x, y + 6, b.w, "запомнено");
    for (mic, key, dev) in kept {
        let l = if mic { &a.sources } else { &a.sinks };
        ui.cv.icon(if mic { "mic" } else { "speaker" }, b.x + 3, y + 6, 2, ui.t.text_dim);
        ui.text_in(PX, R::new(b.x + 26, y, bx - b.x - 36, 26), &key, ui.t.text);
        let to = dev_label(st, l, &dev).unwrap_or_else(|| short(&dev).into());
        ui.text_in(PX, R::new(bx + 8, y, bw - 40, 26), &to, ui.t.text_dim);
        ui.ghost(R::new(b.right() - 26, y + 2, 24, 22), "trash", act(SndAct::Forget(mic, key)));
        y += 30;
    }
}

/// устройства одного рода: точка — выбрать основным, громкость, тишина
fn dev_rows(ui: &mut Ui, st: &State, b: R, mut y: i32, mic: bool) -> i32 {
    let a = &st.audio;
    let (l, cur) = if mic { (&a.sources, &a.source) } else { (&a.sinks, &a.sink) };
    for d in l {
        let on = d.name == *cur;
        let dot = R::new(b.x, y + 16, 24, 24);
        ui.button(dot, "", "", Tone::Ghost, on, true, act(SndAct::Default(mic, d.name.clone())));
        let c = if on { ui.t.ember } else { ui.t.border };
        ui.cv.fill(R::new(dot.x + 9, dot.cy() - 3, 6, 6), c);
        let w = b.w - 32 - 32;
        let name = audio::label(&st.set, d);
        volume(ui, R::new(b.x + 32, y, w, 40), &name, d.vol, d.muted, SndAct::Vol(mic, d.name.clone()));
        let icon = match (d.muted, mic) {
            (true, _) => "mute",
            (_, true) => "mic",
            _ => "speaker",
        };
        ui.ghost(R::new(b.right() - 26, y + 18, 24, 22), icon, act(SndAct::Mute(mic, d.name.clone())));
        y += 46;
        if !mic && d.ports.len() > 1 {
            let val = d.ports.iter().find(|p| p.name == d.port).map_or("", |p| &p.desc);
            opt_btn(ui, R::new(b.x + 32, y, w, 26), "разъём", val, act(SndAct::Pick(Pick::Port(d.name.clone()))));
            y += 36;
        }
    }
    y
}

fn devices(ui: &mut Ui, st: &State, b: R) {
    let mut y = title(ui, b.x, b.y, b.w, "выходы");
    y = dev_rows(ui, st, b, y, false);
    if !st.audio.cards.is_empty() {
        y = title(ui, b.x, y + 6, b.w, "режимы карт");
    }
    for c in &st.audio.cards {
        let val = c.profiles.iter().find(|p| p.name == c.profile).map_or(c.profile.as_str(), |p| &p.desc);
        opt_btn(ui, R::new(b.x, y, b.w, 26), &c.desc, val, act(SndAct::Pick(Pick::Card(c.name.clone()))));
        y += 34;
    }
    rescue(ui, st, R::new(b.x, y + 6, b.w, b.h));
}

/// микрофон, чей уровень можно показать. Запись с bluetooth включила бы наушникам режим
/// гарнитуры с плохим звуком — ради полоски не стоит
pub(crate) fn level_source(st: &State) -> Option<&Dev> {
    let a = &st.audio;
    a.sources.iter().find(|d| d.name == a.source).filter(|d| !d.bluetooth())
}

fn mic(ui: &mut Ui, st: &State, b: R) {
    let mut y = title(ui, b.x, b.y, b.w, "микрофоны");
    if st.audio.sources.is_empty() {
        return note(ui, R::new(b.x, y, b.w, 20), "микрофонов нет");
    }
    y = dev_rows(ui, st, b, y, true);
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "уровень основного", ui.t.text);
    if level_source(st).is_some() {
        let v = st.sound.level as f32 / LEVEL_CELLS as f32;
        let (hot, bg) = (ui.t.ember, ui.t.surface.lerp(ui.t.border, 0.3));
        ui.cv.gauge(R::new(b.x, y + 24, b.w, 12), LEVEL_CELLS, v, hot, bg, 2);
    } else {
        note(ui, R::new(b.x, y + 22, b.w, 16), "у bluetooth не показываем: включился бы режим гарнитуры");
    }
    y += 46;
    ui.toggle(
        R::new(b.x, y, b.w, 40),
        "слышать себя",
        "только в наушниках: колонки засвистят. С вкладки уйдёшь — выключится",
        st.sound.hear,
        act(SndAct::Hear),
    );
    if !st.audio.pipewire {
        return;
    }
    y += 48;
    let hint = if st.sound.busy.is_some() {
        "перезапускаю…"
    } else if st.sound.lock_armed {
        "точно? звук и звонки прервутся на секунду — щёлкни ещё раз"
    } else {
        ""
    };
    ui.toggle(
        R::new(b.x, y, b.w, 40),
        "запрет авто снижения громкости",
        hint,
        st.sound.lock,
        act(SndAct::LockMic),
    );
}

/// 250 → «250», 4000 → «4k»
pub(crate) fn freq(f: f32) -> String {
    if f < 1000.0 { format!("{f:.0}") } else { format!("{:.0}k", f / 1000.0) }
}

fn eq(ui: &mut Ui, st: &State, b: R) {
    let mut y = title(ui, b.x, b.y, b.w, "эквалайзер");
    if !st.audio.pipewire {
        return note(ui, R::new(b.x, y, b.w, 20), "нужен PipeWire");
    }
    let Some(d) = eq_dev(st) else { return };
    let half = (b.w - 20) / 2;
    let rx = b.x + half + 20;
    let e = eq_of(st);
    opt_btn(ui, R::new(b.x, y, b.w, 26), "устройство", &audio::label(&st.set, d), act(SndAct::Pick(Pick::EqDev)));
    y += 36;
    // у колонок и наушников одной карты эквалайзеры разные — видно, чей на экране
    let port = d.ports.iter().find(|p| p.name == d.port).filter(|_| d.ports.len() > 1);
    let hint = port.map_or("", |p| &p.desc);
    ui.toggle(R::new(b.x, y, half, 40), "включён", hint, e.on, act(SndAct::EqOn));
    let preset = preset_of(st, &e.gains);
    let name = preset.as_ref().map_or("свой", |p| &p.1);
    opt_btn(ui, R::new(rx, y, half, 26), "пресет", name, act(SndAct::Pick(Pick::EqPreset)));
    y += 48;
    bands(ui, R::new(b.x, y, b.w, 200), &e);
    y += 212;
    let own = preset.as_ref().is_some_and(|p| p.0.starts_with("o:"));
    if own {
        ui.button(R::new(b.x, y, half, 28), "удалить пресет", "trash", Tone::Plain, false, true, act(SndAct::EqDel));
    } else {
        ui.button(R::new(b.x, y, half, 28), "сохранить пресет", "save", Tone::Plain, false, preset.is_none(), act(SndAct::EqSave));
    }
    note(ui, R::new(rx, y + 4, half, 20), "у каждого устройства свой");
}

/// десять вертикальных ползунков: клетка — 1 дБ, от нуля вверх и вниз
fn bands(ui: &mut Ui, r: R, e: &soundfx::Eq) {
    const CELL: i32 = 6;
    let t = ui.t;
    let steps = MAX_DB as i32;
    let col = r.w / BANDS as i32;
    let track = r.y + 24;
    let zero = track + steps * CELL;
    for (i, g) in e.gains.iter().enumerate() {
        let c = R::new(r.x + i as i32 * col, r.y, col, r.h);
        let z = R::new(c.x + 4, track, c.w - 8, steps * CELL * 2);
        let hov = ui.hover(z);
        let v = g.round() as i32;
        let live = if !e.on { t.text_faint } else if hov { t.ember } else { t.red };
        let bg = if hov { t.surface_hi } else { t.surface.lerp(t.border, 0.3) };
        let bar = R::new(c.x + c.w / 2 - 8, 0, 16, CELL - 2);
        for s in 0..steps {
            let up = if v > s { live } else { bg };
            let down = if -v > s { live } else { bg };
            ui.cv.fill(R::new(bar.x, zero - (s + 1) * CELL, bar.w, bar.h), up);
            ui.cv.fill(R::new(bar.x, zero + s * CELL + 2, bar.w, bar.h), down);
        }
        ui.cv.fill(R::new(bar.x - 4, zero - 1, bar.w + 8, 2), t.border);
        // ручка на значении
        let hy = zero - v * CELL;
        ui.cv.pxbox(R::new(bar.x - 3, hy - 4, bar.w + 6, 8), &BoxStyle::new(if e.on { t.text } else { t.text_dim }, t.border));
        let s = if v > 0 { format!("+{v}") } else { v.to_string() };
        ui.text_center(PX, R::new(c.x, r.y, c.w, 18), &s, if v == 0 { t.text_faint } else { t.text });
        ui.text_center(PX, R::new(c.x, z.bottom() + 8, c.w, 18), &freq(FREQS[i]), t.text_dim);
        ui.zone(z, act(SndAct::EqBand(i as u8)), Cur::Pointer);
    }
}

// ── действия ────────────────────────────────────────────────────────────────

impl App {
    /// привести процессы звука к настройкам и открытой вкладке
    pub fn sound_sync(&mut self) {
        let open = self.st.settings_shown && self.st.stab == "sound";
        audio::detail(open);
        let on_mic = shown(&self.st, "mic");
        if on_mic {
            self.st.sound.lock = soundfx::mic_locked();
        } else {
            self.st.sound.hear = false;
            self.st.sound.lock_armed = false;
        }
        if !open {
            self.st.sound.armed = None;
        }
        let level = level_source(&self.st).filter(|_| on_mic).map_or("", |d| &d.name);
        soundfx::level_of(level);
        let (s, a) = (&self.st.set, &self.st.audio);
        if !a.ready {
            return;
        }
        soundfx::sync(soundfx::Want {
            eq: if a.pipewire { soundfx::eq_wants(&s.audio_eq, a) } else { vec![] },
            hear: self.st.sound.hear.then(|| a.source.clone()),
        });
    }

    /// свежее состояние звука: вернуть программам их места
    pub fn sound_audio(&mut self, old: &audio::AudioState) {
        audio::apply_routes(&self.st.set, old, &self.st.audio);
        audio::limit(&self.st.audio);
        self.sound_sync();
        if self.st.settings_shown && self.st.stab == "sound" {
            self.dirty(&SKind::Settings);
        }
    }

    fn sound_saved(&mut self) {
        self.sound_sync();
        self.dirty(&SKind::Settings);
    }

    /// службы перезапущены (или нет); None — передумали в окне пароля
    pub fn sound_restarted(&mut self, bluetooth: bool, ok: Option<bool>) {
        self.st.sound.busy = None;
        let what = crate::i18n::tr(if bluetooth { "bluetooth" } else { "звук" });
        match ok {
            Some(true) => self.toast_note(what, crate::i18n::tr("перезапущен")),
            Some(false) => self.toast_note(what, crate::i18n::tr("перезапустить не вышло")),
            None => {}
        }
        if !bluetooth {
            soundfx::forgive();
        }
        self.sound_saved();
    }

    pub fn sound_click(&mut self, a: SndAct, sid: u32, zone: R) {
        let armed = self.st.sound.armed.take();
        let lock_armed = std::mem::take(&mut self.st.sound.lock_armed);
        match a {
            SndAct::Page(p) => {
                self.st.sound.page = p;
                self.st.sscroll = (0, self.st.stab);
            }
            SndAct::Pick(p) => {
                self.st.sound.pick = Some(p);
                return self.drop_open(DROP, sid, zone);
            }
            // ползунки — в sound_drag
            SndAct::Vol(..) | SndAct::AppVol(..) | SndAct::EqBand(_) => return,
            SndAct::AppMute(true, i) => audio::mute_record(i),
            SndAct::AppMute(false, i) => audio::mute_stream(i),
            SndAct::Mute(mic, n) => audio::mute_dev(mic, &n),
            SndAct::Default(true, n) => audio::set_source(&n),
            SndAct::Default(false, n) => audio::set_sink(&n),
            SndAct::Forget(true, k) => drop(self.st.set.audio_mics.remove(&k)),
            SndAct::Forget(false, k) => drop(self.st.set.audio_routes.remove(&k)),
            SndAct::Hear => self.st.sound.hear ^= true,
            SndAct::LockMic if self.st.sound.busy.is_some() => return,
            SndAct::LockMic if lock_armed => match soundfx::lock_mic(!soundfx::mic_locked(), self.tx.clone()) {
                Ok(()) => self.st.sound.busy = Some(false),
                Err(e) => {
                    eprintln!("запрет громкости микрофона: {e}");
                    self.toast_note(crate::i18n::tr("микрофон"), crate::i18n::tr("не удалось записать настройку PipeWire"));
                }
            },
            SndAct::LockMic => self.st.sound.lock_armed = true,
            SndAct::Restart(bt) if armed == Some(bt) => {
                self.st.sound.busy = Some(bt);
                soundfx::restart(bt, self.tx.clone());
            }
            SndAct::Restart(bt) => self.st.sound.armed = Some(bt),
            SndAct::EqOn => self.eq_edit(|e| e.on ^= true),
            SndAct::EqSave => {
                let g = eq_of(&self.st).gains;
                let l = &mut self.st.set.audio_eq_presets;
                let name = (1..)
                    .map(|i| crate::tf!("свой {}", "custom {}", i))
                    .find(|n| !l.contains_key(n))
                    .unwrap_or_default();
                l.insert(name, g);
            }
            SndAct::EqDel => {
                let g = eq_of(&self.st).gains;
                self.st.set.audio_eq_presets.retain(|_, v| *v != g);
            }
        }
        self.sound_saved();
    }

    fn eq_edit(&mut self, f: impl FnOnce(&mut soundfx::Eq)) {
        if let Some(k) = eq_dev(&self.st).map(eq_key) {
            f(self.st.set.audio_eq.entry(k).or_default());
        }
    }

    /// тянут ползунок вкладки: доля по ширине и по высоте (снизу вверх)
    pub fn sound_drag(&mut self, a: &SndAct, frac: f64, vfrac: f64) {
        match a {
            SndAct::Vol(mic, n) => {
                let v = at_slider(frac);
                // сразу на экран: ответ сервера придёт позже
                let au = &mut self.st.audio;
                let l = if *mic { &mut au.sources } else { &mut au.sinks };
                if let Some(d) = l.iter_mut().find(|d| d.name == *n) {
                    d.vol = v;
                }
                // сперва утихают громкие программы, потом поднимается само устройство
                audio::limit(&self.st.audio);
                audio::set_dev_volume(*mic, n, v);
                self.dirty(&SKind::Settings);
            }
            SndAct::AppVol(mic, i) => {
                let au = &mut self.st.audio;
                let l = if *mic { &au.records } else { &au.streams };
                let Some(at) = l.iter().position(|s| s.idx == *i) else { return };
                let v = at_slider(frac).min(audio::stream_cap(au.dev_vol(&l[at], *mic)));
                if *mic {
                    au.records[at].vol = v;
                    audio::set_record(*i, v);
                } else {
                    au.streams[at].vol = v;
                    audio::set_stream(*i, v);
                }
                self.dirty(&SKind::Settings);
            }
            SndAct::EqBand(i) => {
                let v = (vfrac as f32 * 2.0 * MAX_DB - MAX_DB).round();
                if eq_of(&self.st).gains[*i as usize] == v {
                    return;
                }
                self.eq_edit(|e| {
                    e.gains[*i as usize] = v;
                    e.on = true;
                });
                self.sound_saved();
            }
            _ => {}
        }
    }

    /// выбор в выпадающем списке вкладки
    pub fn sound_pick(&mut self, v: String) {
        let Some(pick) = self.st.sound.pick.take() else { return };
        match pick {
            Pick::Out(k) => {
                let to = if v.is_empty() { audio::DEFAULT_SINK } else { &v };
                for s in self.st.audio.streams.iter().filter(|s| s.key == k) {
                    audio::move_stream(s.idx, to);
                }
                remember(&mut self.st.set.audio_routes, k, v);
            }
            Pick::Mic(k) => {
                let to = if v.is_empty() { audio::DEFAULT_SOURCE } else { &v };
                for s in self.st.audio.records.iter().filter(|s| s.key == k) {
                    audio::move_record(s.idx, to);
                }
                remember(&mut self.st.set.audio_mics, k, v);
            }
            Pick::Port(s) => audio::set_port(&s, &v),
            Pick::Card(c) => audio::set_card(&c, &v),
            Pick::EqDev => self.st.sound.eq_dev = v,
            Pick::EqPreset => {
                let g = match v.split_once(':') {
                    Some(("p", i)) => i.parse().ok().and_then(|i: usize| PRESETS.get(i)).map(|p| p.1),
                    Some(("o", n)) => self.st.set.audio_eq_presets.get(n).copied(),
                    _ => None,
                };
                if let Some(g) = g {
                    self.eq_edit(|e| {
                        e.gains = g;
                        e.on = true;
                    });
                }
            }
        }
        self.sound_saved();
    }
}

fn remember(l: &mut std::collections::BTreeMap<String, String>, key: String, dev: String) {
    if dev.is_empty() {
        l.remove(&key);
    } else {
        l.insert(key, dev);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn short_names_and_frequencies() {
        assert_eq!(short("bluez_output.2C_BE.1"), "2C_BE.1");
        assert_eq!(short("просто"), "просто");
        assert_eq!((freq(250.0), freq(16000.0)), ("250".into(), "16k".into()));
    }

    #[test]
    fn slider_ends_at_the_limit_and_sticks_to_hundred() {
        assert_eq!((at_slider(0.0), at_slider(5.0)), (0.0, audio::MAX_VOL));
        assert_eq!((at_slider(0.66), at_slider(0.68)), (1.0, 1.0));
        assert!(at_slider(0.75) > 1.1);
        // нигде не прыгает: шаг мыши — такой же шаг громкости
        for i in 0..1000 {
            let step = at_slider((i + 1) as f64 / 1000.0) - at_slider(i as f64 / 1000.0);
            assert!((0.0..0.0017).contains(&step), "{i}: {step}");
        }
    }

    #[test]
    fn row_tells_where_the_app_really_is() {
        let mut st = State::new(Default::default(), crate::wm::Wm::default());
        st.set.lang = "ru".into();
        let l = [Dev { name: "a".into(), desc: "А".into(), ..Default::default() }];
        let astray = |saved: Option<&str>, at: &str| whence(&st, &l, saved.map(String::from).as_ref(), at, "a").1;
        assert!(!astray(None, "a") && !astray(None, "b") && !astray(Some("a"), "a"));
        assert!(astray(Some("a"), "b") && astray(Some("gone"), "a"));
        assert_ne!(whence(&st, &l, None, "a", "a").0, whence(&st, &l, None, "b", "a").0);
    }

    #[test]
    fn empty_choice_forgets_the_route() {
        let mut l = Default::default();
        remember(&mut l, "Discord".into(), "phones".into());
        assert_eq!(l["Discord"], "phones");
        remember(&mut l, "Discord".into(), String::new());
        assert!(l.is_empty());
    }

    /// компьютер с колонками, наушниками, микрофоном и тремя играющими программами
    pub(crate) fn sample() -> State {
        let dev = |idx, name: &str, desc: &str, vol| Dev {
            idx,
            name: name.into(),
            desc: desc.into(),
            vol,
            ..Default::default()
        };
        let port = |n: &str, d: &str| audio::Port { name: n.into(), desc: d.into() };
        let app = |idx, dev, key: &str, title: &str| Stream {
            idx,
            dev,
            key: key.into(),
            app: key.into(),
            title: title.into(),
            vol: 0.7,
            ..Default::default()
        };
        let mut st = State::new(Default::default(), crate::wm::Wm::default());
        let a = &mut st.audio;
        (a.ready, a.pipewire) = (true, true);
        a.sinks = vec![dev(1, "card", "Встроенное аудио", 0.6), dev(2, "bluez_output.1", "AirPods Pro", 0.35)];
        a.sinks[0].ports = vec![port("spk", "Динамики"), port("hp", "Наушники")];
        a.sinks[0].port = "spk".into();
        a.sink = "card".into();
        a.sources = vec![dev(3, "mic", "fifine Microphone", 0.8)];
        a.source = "mic".into();
        a.streams = vec![app(11, 1, "Spotify", "Resonance"), app(12, 2, "Discord", ""), app(13, 1, "Minecraft", "")];
        a.streams[2].muted = true;
        a.streams[0].vol = 1.3;
        a.sources[0].vol = 1.2;
        a.records = vec![app(21, 3, "Discord", "")];
        a.cards = vec![audio::Card {
            name: "c".into(),
            desc: "AirPods Pro".into(),
            profiles: vec![port("a2dp", "Высокое качество (A2DP, AAC)"), port("hfp", "Гарнитура (HFP)")],
            profile: "a2dp".into(),
        }];
        st.set.lang = "ru".into();
        st.set.audio_routes = [("Discord", "bluez_output.1"), ("mpv", "bluez_output.gone")]
            .map(|(k, v)| (k.into(), v.into()))
            .into();
        st.set.audio_eq = [("card#spk".into(), soundfx::Eq { on: true, gains: PRESETS[2].1 })].into();
        st.stab = "sound";
        (st.settings_shown, st.sound.level) = (true, 19);
        st
    }

    /// Настоящее окно настроек на всех подвкладках: нужные кнопки на месте. С HIKARI_SOUND_QA=папка
    /// кладёт туда снимки.
    #[test]
    fn every_page_draws_its_controls() {
        let mut st = sample();
        let want = [
            ("apps", vec![SndAct::Pick(Pick::Out("Discord".into())), SndAct::Pick(Pick::Mic("Discord".into())), SndAct::AppVol(true, 21), SndAct::AppMute(true, 21), SndAct::Forget(false, "mpv".into())]),
            ("devs", vec![SndAct::Default(false, "bluez_output.1".into()), SndAct::Pick(Pick::Port("card".into())), SndAct::Pick(Pick::Card("c".into())), SndAct::Restart(false), SndAct::Restart(true)]),
            ("mic", vec![SndAct::Vol(true, "mic".into()), SndAct::Hear, SndAct::LockMic]),
            ("eq", vec![SndAct::EqOn, SndAct::EqBand(0), SndAct::EqBand(9), SndAct::Pick(Pick::EqPreset)]),
            ("players", vec![]),
            ("notif", vec![]),
            ("config", vec![]),
        ];
        for (page, acts) in want {
            st.sound.page = page;
            st.stab = match page {
                "players" => "media",
                "notif" | "config" => page,
                _ => "sound",
            };
            let (w, h) = (800, 1300);
            let mut px = vec![st.t.bg.premul(); (w * h) as usize];
            let mut fonts = crate::font::Fonts::with("Inter");
            let mut icons = crate::icons::Icons::new("hicolor");
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut px, w, h),
                f: &mut fonts,
                ic: &mut icons,
                t: st.t,
                zones: vec![],
                ptr: None,
                down: false,
                anim: false,
                blink: false,
                tr: crate::i18n::tr,
            };
            crate::settings::draw(&mut ui, &st, w, h);
            for a in acts {
                assert!(ui.zones.iter().any(|z| z.act == Act::Sound(a.clone())), "{page}: {a:?}");
            }
            // влившиеся вкладки: их кнопки есть на новом месте
            if page == "notif" {
                assert!(ui.zones.iter().any(|z| z.act == Act::SCycle("osd_test")));
            }
            if page == "config" {
                assert!(ui.zones.iter().any(|z| z.act == Act::SCycle("open_config")));
            }
            if page == "players" {
                assert!(ui.zones.iter().any(|z| z.act == Act::SBool("ovm")));
                assert!(ui.zones.iter().any(|z| z.act == Act::SBool("pip_follow")));
            }
            if let Some(dir) = std::env::var_os("HIKARI_SOUND_QA") {
                let out = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                    let p = px[(y * w as u32 + x) as usize];
                    image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                });
                out.save(std::path::Path::new(&dir).join(format!("{page}.png"))).unwrap();
            }
        }
        // чьё устройство отключено — по-прежнему видно в списке
        st.sound.pick = Some(Pick::Out("mpv".into()));
        let (l, cur) = drop_spec(&st).unwrap();
        assert_eq!((l.len(), cur.as_str()), (4, "bluez_output.gone"));
    }
}
