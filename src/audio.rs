// Звук через PulseAudio-совместимый слой PipeWire: `pactl subscribe` будит, `pactl -f json`
// отдаёт устройства, громкости и потоки программ. Эквалайзер — свой: parec снимает звук с
// монитора выхода, БПФ раскладывает на полосы. Пишет звук только пока его кто-то видит.

use crate::app::Msg;
use calloop::channel::Sender;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Dev {
    pub idx: u64,
    pub name: String,
    pub desc: String,
    pub vol: f64,
    pub muted: bool,
    /// разъёмы карты, куда сейчас можно переключиться (колонки, наушники), и выбранный
    pub ports: Vec<Port>,
    pub port: String,
    /// каналы по порядку, как их зовёт PulseAudio (front-left…)
    pub channels: Vec<String>,
}

impl Dev {
    pub fn bluetooth(&self) -> bool {
        self.name.starts_with("bluez")
    }
}

/// звуковая карта и её режимы (стерео, HDMI, гарнитура): только те, что сейчас доступны
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    pub desc: String,
    pub profiles: Vec<Port>,
    pub profile: String,
}

/// фильтр эквалайзера (soundfx.rs) среди выходов: в списках его нет, программы внутри него —
/// на самом деле на устройстве dev
#[derive(Clone, Default, Debug, PartialEq)]
pub struct EqNode {
    pub idx: u64,
    pub dev: String,
    /// номер узла PipeWire и метка запуска: номера достаются новым узлам повторно
    pub id: u32,
    pub run: String,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Port {
    pub name: String,
    pub desc: String,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Stream {
    pub idx: u32,
    /// программа для запоминания маршрута (app_key) и номер устройства, где звук сейчас
    pub key: String,
    pub dev: u64,
    pub app: String,
    pub title: String,
    /// имена, по которым искать значок, — по порядку (icon_names)
    pub icon: Vec<String>,
    pub vol: f64,
    pub muted: bool,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct AudioState {
    pub ready: bool,
    pub volume: f64,
    pub muted: bool,
    pub sink: String,
    /// Existing pactl info verified a local, canonical server for the Flow volume route.
    pub(crate) flow_cookie: Option<String>,
    pub sinks: Vec<Dev>,
    pub source: String,
    pub sources: Vec<Dev>,
    pub mic: f64,
    pub mic_muted: bool,
    pub streams: Vec<Stream>,
    /// кто пишет с микрофона (записи не с мониторов: эквалайзер шелла, cava и пики — мимо)
    pub recorders: Vec<String>,
    /// те же записи поштучно: вкладка «звук» меняет им микрофон
    pub records: Vec<Stream>,
    pub cards: Vec<Card>,
    pub eq_nodes: Vec<EqNode>,
    /// сервер — PipeWire: эквалайзер есть только у него
    pub pipewire: bool,
}

/// узлы самого шелла (фильтры, индикатор уровня): людям их не показывать
pub const OWN: &str = "hikari_";
pub const EQ_NODE: &str = "hikari_eq.";

impl AudioState {
    /// на каком выходе играет программа; эквалайзер прозрачен — под ним его устройство
    pub fn sink_of(&self, s: &Stream) -> &str {
        self.sinks
            .iter()
            .find(|d| d.idx == s.dev)
            .map(|d| d.name.as_str())
            .or_else(|| self.eq_nodes.iter().find(|e| e.idx == s.dev).map(|e| e.dev.as_str()))
            .unwrap_or("")
    }

    pub fn source_of(&self, s: &Stream) -> &str {
        self.sources.iter().find(|d| d.idx == s.dev).map_or("", |d| &d.name)
    }

    /// громкость устройства под программой
    pub fn dev_vol(&self, s: &Stream, mic: bool) -> f64 {
        let (l, at) =
            if mic { (&self.sources, self.source_of(s)) } else { (&self.sinks, self.sink_of(s)) };
        l.iter().find(|d| d.name == at).map_or(1.0, |d| d.vol)
    }
}

type Routes = std::collections::BTreeMap<String, String>;

/// кого вернуть на запомненное место: программа только что зазвучала или её устройство только что
/// подключили. Остальных не трогать — человек мог переставить их в другой программе
fn returning(
    routes: &Routes,
    (was, now): (&[Stream], &[Stream]),
    (had, have): (&[Dev], &[Dev]),
    at: impl Fn(&Stream) -> String,
) -> Vec<(u32, String)> {
    now.iter()
        .filter_map(|s| {
            let to = routes.get(&s.key)?;
            let there = |l: &[Dev]| l.iter().any(|d| d.name == *to);
            let fresh = !was.iter().any(|o| o.idx == s.idx) || !there(had);
            (there(have) && fresh && at(s) != *to).then(|| (s.idx, to.clone()))
        })
        .collect()
}

/// вернуть программам запомненные выходы и микрофоны
pub fn apply_routes(set: &crate::config::Settings, old: &AudioState, new: &AudioState) {
    let outs = returning(
        &set.audio_routes,
        (&old.streams, &new.streams),
        (&old.sinks, &new.sinks),
        |s| new.sink_of(s).into(),
    );
    for (idx, to) in outs {
        move_stream(idx, &to);
    }
    let mics = returning(
        &set.audio_mics,
        (&old.records, &new.records),
        (&old.sources, &new.sources),
        |s| new.source_of(s).into(),
    );
    for (idx, to) in mics {
        move_record(idx, &to);
    }
}

pub(crate) fn pactl_json(args: &[&str]) -> Value {
    // числа в JSON pactl пишет по локали (в ru_RU — «0,000000»): JSON ломается. Числа — по C,
    // названия устройств остаются на языке системы (LC_ALL перекрыл бы LC_NUMERIC — переносим в LANG)
    let mut c = Command::new("pactl");
    if let Ok(all) = std::env::var("LC_ALL") {
        c.env_remove("LC_ALL").env("LANG", all);
    }
    // The info record has localized yes/no values. Read it in C without
    // changing the descriptions in the device and stream lists.
    if args == ["info"] {
        c.env("LC_MESSAGES", "C");
    }
    let o = c
        .env("LC_NUMERIC", "C")
        .arg("-f")
        .arg("json")
        .args(args)
        .output();
    o.ok()
        .and_then(|o| serde_json::from_slice(&o.stdout).ok())
        .unwrap_or(Value::Null)
}

fn vol_of(v: &Value) -> f64 {
    let Some(m) = v["volume"].as_object() else {
        return 0.0;
    };
    let vals: Vec<f64> = m.values().filter_map(|c| c["value"].as_f64()).collect();
    if vals.is_empty() {
        0.0
    } else {
        vals.iter().sum::<f64>() / vals.len() as f64 / 65536.0
    }
}

fn dev(v: &Value) -> Dev {
    Dev {
        idx: v["index"].as_u64().unwrap_or(0),
        name: v["name"].as_str().unwrap_or("").into(),
        desc: v["description"].as_str().unwrap_or("").into(),
        vol: vol_of(v),
        muted: v["mute"].as_bool().unwrap_or(false),
        ports: ports(v),
        port: v["active_port"].as_str().unwrap_or("").into(),
        channels: v["channel_map"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect(),
    }
}

/// разъёмы без «not available» (наушники не воткнуты — их нет): выбирать есть из чего, только
/// когда их два и больше. Выбранный остаётся, даже если пропал
fn ports(v: &Value) -> Vec<Port> {
    let on = v["active_port"].as_str().unwrap_or("");
    let Some(a) = v["ports"].as_array() else {
        return vec![];
    };
    a.iter()
        .filter_map(|p| {
            let name = p["name"].as_str().filter(|n| !n.is_empty())?;
            if name != on && p["availability"].as_str() == Some("not available") {
                return None;
            }
            let desc = p["description"]
                .as_str()
                .filter(|d| !d.is_empty() && *d != "(null)")
                .unwrap_or(name);
            Some(Port {
                name: name.into(),
                desc: desc.into(),
            })
        })
        .collect()
}

/// как показывать устройство: своё имя из настроек (audioNames) или описание PipeWire
pub fn label(set: &crate::config::Settings, d: &Dev) -> String {
    set.audio_names
        .get(&d.name)
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| d.desc.clone())
}

fn flow_local_cookie(info: &Value, runtime: Option<&std::path::Path>) -> Option<String> {
    let path = runtime?.join("pulse/native");
    if !path.is_absolute() || !matches!(info.get("is_local").and_then(Value::as_str), Some("yes")) {
        return None;
    }
    let endpoint = info.get("server_string")?.as_str()?;
    if endpoint.strip_prefix("unix:").unwrap_or(endpoint) != path.to_str()? {
        return None;
    }
    let cookie = info.get("cookie")?.as_str()?;
    (cookie.len() == 9
        && cookie.bytes().enumerate().all(|(i, b)| {
            if i == 4 {
                b == b':'
            } else {
                b.is_ascii_hexdigit()
            }
        }))
    .then(|| cookie.to_owned())
}
fn defaults() -> (String, String, Option<String>, bool) {
    let info = pactl_json(&["info"]);
    (
        info["default_sink_name"].as_str().unwrap_or("").to_string(),
        info["default_source_name"]
            .as_str()
            .unwrap_or("")
            .to_string(),
        flow_local_cookie(
            &info,
            std::env::var_os("XDG_RUNTIME_DIR")
                .as_deref()
                .map(std::path::Path::new),
        ),
        info["server_name"].as_str().is_some_and(|n| n.contains("PipeWire")),
    )
}
/// выходы и отдельно — фильтры эквалайзера
fn sinks() -> (Vec<Dev>, Vec<EqNode>) {
    split_sinks(&pactl_json(&["list", "sinks"]))
}
fn split_sinks(v: &Value) -> (Vec<Dev>, Vec<EqNode>) {
    let (mut devs, mut eq) = (vec![], vec![]);
    for x in v.as_array().into_iter().flatten() {
        let d = dev(x);
        let p = &x["properties"];
        if let Some(real) = d.name.strip_prefix(EQ_NODE) {
            eq.push(EqNode {
                idx: d.idx,
                dev: real.into(),
                id: p["object.id"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
                run: p["hikari.run"].as_str().unwrap_or("").into(),
            });
        } else if !d.name.starts_with(OWN) {
            devs.push(d);
        }
    }
    (devs, eq)
}
fn cards() -> Vec<Card> {
    pactl_json(&["list", "cards"])
        .as_array()
        .map(|a| a.iter().map(card).collect())
        .unwrap_or_default()
}
fn card(v: &Value) -> Card {
    let name = v["name"].as_str().unwrap_or("").to_string();
    let on = v["active_profile"].as_str().unwrap_or("");
    let mut l: Vec<(u64, Port)> = v["profiles"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, p)| *k == on || p["available"].as_bool() != Some(false))
        .map(|(k, p)| {
            let desc = p["description"].as_str().filter(|d| !d.is_empty()).unwrap_or(k);
            (p["priority"].as_u64().unwrap_or(0), Port { name: k.clone(), desc: desc.into() })
        })
        .collect();
    l.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    Card {
        desc: v["properties"]["device.description"].as_str().unwrap_or(&name).into(),
        profiles: l.into_iter().map(|x| x.1).collect(),
        profile: on.into(),
        name,
    }
}
fn sources() -> Vec<Dev> {
    pactl_json(&["list", "sources"])
        .as_array()
        .map(|a| {
            a.iter()
                .map(dev)
                .filter(|d| !d.name.ends_with(".monitor"))
                .collect()
        })
        .unwrap_or_default()
}
/// по чему узнавать программу после перезапуска: бинарник, а у общих запускателей — имя
fn app_key(p: &Value) -> String {
    const SHARED: &[&str] = &["electron", "java", "python", "node", "wine", "bwrap", "gjs", "mono"];
    let name = p["application.name"].as_str().unwrap_or("");
    let bin = p["application.process.binary"].as_str().unwrap_or("");
    if bin.is_empty() || (!name.is_empty() && SHARED.iter().any(|s| bin.starts_with(s))) {
        name.into()
    } else {
        bin.into()
    }
}

/// потоки программ (play — `sink-inputs`, запись — `source-outputs`) без узлов самого шелла
fn parse_streams(v: &Value, dev: &str) -> Vec<Stream> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            let p = &x["properties"];
            let own = |k: &str| p[k].as_str().is_some_and(|n| n.starts_with(OWN));
            if own("node.name") || own("application.name") {
                return None;
            }
            Some(Stream {
                idx: x["index"].as_u64().unwrap_or(0) as u32,
                key: app_key(p),
                dev: x[dev].as_u64().unwrap_or(u64::MAX),
                app: p["application.name"]
                    .as_str()
                    .or(p["application.process.binary"].as_str())
                    .unwrap_or("?")
                    .into(),
                title: p["media.name"].as_str().unwrap_or("").into(),
                icon: icon_names(p),
                vol: vol_of(x),
                muted: x["mute"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

fn streams() -> Vec<Stream> {
    parse_streams(&pactl_json(&["list", "sink-inputs"]), "sink")
}

/// пишет звук другой программы, а не микрофон (демонстрация экрана в Discord): цель — номер потока,
/// источника у такой записи нет. Без цели — обычная запись, которую ещё не подключили
fn taps_app(x: &Value) -> bool {
    x["source"].as_u64().is_none_or(|s| s == u32::MAX as u64)
        && x["properties"]["target.object"].as_str().is_some_and(|t| t.parse::<u64>().is_ok())
}

/// записи с микрофонов: те, что слушают мониторы выходов и другие программы, — мимо
fn records() -> Vec<Stream> {
    let monitors: Vec<u64> = pactl_json(&["list", "sources"])
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|s| s["name"].as_str().is_some_and(|n| n.ends_with(".monitor")))
                .filter_map(|s| s["index"].as_u64())
                .collect()
        })
        .unwrap_or_default();
    let mut l = {
        let mut v = pactl_json(&["list", "source-outputs"]);
        if let Some(a) = v.as_array_mut() {
            a.retain(|x| !taps_app(x));
        }
        parse_streams(&v, "source")
    };
    l.retain(|s| !monitors.contains(&s.dev));
    l
}

fn names_of(l: &[Stream]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for s in l {
        if !out.contains(&s.app) {
            out.push(s.app.clone());
        }
    }
    out
}

/// что поменялось (по строкам `pactl subscribe`): переспрашивается только оно
const SINK: u8 = 1;
const SOURCE: u8 = 2;
const STREAM: u8 = 4;
const SERVER: u8 = 8;
const REC: u8 = 16;
const CARD: u8 = 32;
const ALL: u8 = SINK | SOURCE | STREAM | SERVER | REC | CARD;

/// открыта вкладка «звук»: ей нужны и перемены в записях (сменился микрофон), не только их начало
static DETAIL: AtomicBool = AtomicBool::new(false);
static REFRESH: std::sync::Mutex<Option<mpsc::Sender<u8>>> = std::sync::Mutex::new(None);

pub fn detail(on: bool) {
    if !DETAIL.swap(on, Ordering::SeqCst) && on {
        if let Some(tx) = REFRESH.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(ALL);
        }
    }
}

/// «Event 'change' on sink-input #12» → что переспросить; записи программ (source-output) — для
/// индикатора микрофона, только появление и уход; клиенты и модули шеллу не нужны
fn facility(l: &str) -> u8 {
    match l
        .split(" on ")
        .nth(1)
        .and_then(|r| r.split_whitespace().next())
    {
        Some("sink") => SINK,
        Some("source") => SOURCE,
        Some("sink-input") => STREAM,
        Some("server") => SERVER,
        Some("card") => SERVER | CARD,
        Some("source-output") if !l.contains("'change'") || DETAIL.load(Ordering::SeqCst) => REC,
        _ => 0,
    }
}

/// переспросить отмеченное, остальное взять из прошлого состояния
fn refresh(mut a: AudioState, what: u8) -> AudioState {
    if what & SERVER != 0 {
        (a.sink, a.source, a.flow_cookie, a.pipewire) = defaults();
    }
    if what & (SINK | SERVER) != 0 {
        (a.sinks, a.eq_nodes) = sinks();
    }
    if what & (SOURCE | SERVER) != 0 {
        a.sources = sources();
    }
    if what & STREAM != 0 {
        a.streams = streams();
    }
    if what & REC != 0 {
        a.records = records();
        a.recorders = names_of(&a.records);
    }
    if what & CARD != 0 {
        a.cards = cards();
    }
    let d = a
        .sinks
        .iter()
        .find(|s| s.name == a.sink)
        .cloned()
        .unwrap_or_default();
    let m = a
        .sources
        .iter()
        .find(|s| s.name == a.source)
        .cloned()
        .unwrap_or_default();
    (a.volume, a.muted, a.mic, a.mic_muted, a.ready) = (d.vol, d.muted, m.vol, m.muted, true);
    a
}

pub fn query() -> AudioState {
    refresh(AudioState::default(), ALL)
}

static SET: OnceLock<mpsc::Sender<Vec<String>>> = OnceLock::new();

/// громче не бывает — ни у устройства, ни у программы, ни у них вместе: программа на 150% в
/// колонках на 150% звучала бы на 225%
pub const MAX_VOL: f64 = 1.5;

/// до скольки можно поднять программу на устройстве с такой громкостью
pub fn stream_cap(dev: f64) -> f64 {
    MAX_VOL / dev.clamp(1.0, MAX_VOL)
}

fn pct(v: f64) -> String {
    format!("{}%", (v.clamp(0.0, MAX_VOL) * 100.0).round())
}

/// что громче потолка — команды вернуть вниз. Громкость могли поднять и не мы: клавиши
/// компоновщика, сама программа, или её переставили на громкое устройство
fn too_loud(a: &AudioState) -> Vec<Vec<String>> {
    // запас на округление до процента: иначе поправка гонялась бы сама за собой
    const SLACK: f64 = 0.011;
    let mut out = vec![];
    for (l, cmd) in [(&a.sinks, "set-sink-volume"), (&a.sources, "set-source-volume")] {
        for d in l.iter().filter(|d| d.vol > MAX_VOL + SLACK) {
            out.push(vec![cmd.into(), d.name.clone(), pct(MAX_VOL)]);
        }
    }
    for (l, mic) in [(&a.streams, false), (&a.records, true)] {
        for s in l {
            let cap = stream_cap(a.dev_vol(s, mic));
            if s.vol > cap + SLACK {
                out.push(vec![stream_cmd(mic, "volume"), s.idx.to_string(), pct(cap)]);
            }
        }
    }
    out
}

pub fn limit(a: &AudioState) {
    too_loud(a).into_iter().for_each(run_pactl);
}

fn stream_cmd(mic: bool, what: &str) -> String {
    format!("set-{}-{what}", if mic { "source-output" } else { "sink-input" })
}

const STEP: &str = "step";

/// «front-left: 39322 / 60% / …» и направление → новая громкость, %
fn step_to(now: &str, up: bool) -> Option<i64> {
    let v: i64 = now.split_whitespace().find_map(|w| w.strip_suffix('%')?.parse().ok())?;
    Some((v + if up { 5 } else { -5 }).clamp(0, (MAX_VOL * 100.0) as i64))
}

fn exec(a: &[String]) {
    if a[0] != STEP {
        let _ = Command::new("pactl").args(a).status();
        return;
    }
    let now = Command::new("pactl").args(["get-sink-volume", DEFAULT_SINK]).output();
    if let Some(v) = now.ok().and_then(|o| step_to(&String::from_utf8_lossy(&o.stdout), a[1] == "+")) {
        let _ = Command::new("pactl").args(["set-sink-volume", DEFAULT_SINK, &format!("{v}%")]).status();
    }
}

/// команды pactl по очереди, подряд идущие одинаковые — схлопываются (ползунок)
fn run_pactl(args: Vec<String>) {
    if let Some(tx) = SET.get() {
        let _ = tx.send(args);
    }
}

pub fn set_volume(v: f64) {
    run_pactl(vec![
        "set-sink-volume".into(),
        "@DEFAULT_SINK@".into(),
        pct(v),
    ]);
}
pub fn step_volume(d: i32) {
    // «+5%» самого pactl потолка не знает: шаг считает нить команд (step_to)
    run_pactl(vec![STEP.into(), if d > 0 { "+" } else { "-" }.into()]);
}
pub fn toggle_mute() {
    run_pactl(vec![
        "set-sink-mute".into(),
        "@DEFAULT_SINK@".into(),
        "toggle".into(),
    ]);
}
pub fn set_mic(v: f64) {
    run_pactl(vec![
        "set-source-volume".into(),
        "@DEFAULT_SOURCE@".into(),
        pct(v),
    ]);
}
pub fn toggle_mic() {
    run_pactl(vec![
        "set-source-mute".into(),
        "@DEFAULT_SOURCE@".into(),
        "toggle".into(),
    ]);
}
pub fn set_stream(idx: u32, v: f64) {
    run_pactl(vec![
        "set-sink-input-volume".into(),
        idx.to_string(),
        pct(v),
    ]);
}
/// то же для записи программы: её доля микрофона
pub fn set_record(idx: u32, v: f64) {
    run_pactl(vec![stream_cmd(true, "volume"), idx.to_string(), pct(v)]);
}
pub fn mute_record(idx: u32) {
    run_pactl(vec![stream_cmd(true, "mute"), idx.to_string(), "toggle".into()]);
}
pub fn mute_stream(idx: u32) {
    run_pactl(vec![
        "set-sink-input-mute".into(),
        idx.to_string(),
        "toggle".into(),
    ]);
}
pub fn set_sink(name: &str) {
    run_pactl(vec!["set-default-sink".into(), name.into()]);
}
pub fn set_port(sink: &str, port: &str) {
    run_pactl(vec!["set-sink-port".into(), sink.into(), port.into()]);
}
pub fn set_source(name: &str) {
    run_pactl(vec!["set-default-source".into(), name.into()]);
}

/// «выход по умолчанию» для move_*: программа снова ходит за ним
pub const DEFAULT_SINK: &str = "@DEFAULT_SINK@";
pub const DEFAULT_SOURCE: &str = "@DEFAULT_SOURCE@";

pub fn move_stream(idx: u32, sink: &str) {
    run_pactl(vec!["move-sink-input".into(), idx.to_string(), sink.into()]);
}
pub fn move_record(idx: u32, source: &str) {
    run_pactl(vec!["move-source-output".into(), idx.to_string(), source.into()]);
}
/// громкость и тишина любого устройства: mic — микрофон, иначе выход
pub fn set_dev_volume(mic: bool, name: &str, v: f64) {
    let cmd = if mic { "set-source-volume" } else { "set-sink-volume" };
    run_pactl(vec![cmd.into(), name.into(), pct(v)]);
}
pub fn mute_dev(mic: bool, name: &str) {
    let cmd = if mic { "set-source-mute" } else { "set-sink-mute" };
    run_pactl(vec![cmd.into(), name.into(), "toggle".into()]);
}
pub fn set_card(card: &str, profile: &str) {
    run_pactl(vec!["set-card-profile".into(), card.into(), profile.into()]);
}

pub fn spawn(tx: Sender<Msg>) {
    let (stx, srx) = mpsc::channel::<Vec<String>>();
    let _ = SET.set(stx);
    std::thread::spawn(move || {
        while let Ok(mut a) = srx.recv() {
            // ползунок: берём только последнюю из накопившихся похожих
            while let Ok(b) = srx.try_recv() {
                if b.first() != a.first() || b.get(1) != a.get(1) {
                    exec(&a);
                }
                a = b;
            }
            exec(&a);
        }
    });
    let tx2 = tx.clone();
    std::thread::Builder::new()
        .name("audio".into())
        .spawn(move || {
            // пауза перед новым pactl: 2 с, а если он раз за разом сразу выходит (звукового сервера
            // нет) — вдвое дольше, до 30 с. Сервер, поднявшийся чуть позже шелла, подхватится быстро
            let mut wait = 2u64;
            loop {
                let t0 = std::time::Instant::now();
                let mut last = query();
                let _ = tx2.send(Msg::Audio(last.clone()));
                let Ok(mut c) = crate::proc::owned(
                    Command::new("pactl")
                        .arg("subscribe")
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null()),
                )
                .spawn() else {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    continue;
                };
                // stdout у piped-ребёнка есть всегда; паники в потоке звука не будет в любом случае
                let Some(out) = c.stdout.take() else {
                    let _ = c.kill();
                    let _ = c.wait();
                    continue;
                };
                let (ltx, lrx) = mpsc::channel::<u8>();
                // вкладка «звук» просит свежее; свой конец снимаем, когда pactl уйдёт, — иначе
                // цикл ниже ждал бы вечно
                *REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some(ltx.clone());
                std::thread::spawn(move || {
                    for l in BufReader::new(out).lines() {
                        let Ok(l) = l else { break };
                        let f = facility(&l);
                        if f != 0 {
                            let _ = ltx.send(f);
                        }
                    }
                    REFRESH.lock().unwrap_or_else(|e| e.into_inner()).take();
                });
                while let Ok(mut what) = lrx.recv() {
                    // пачка событий → один запрос того, что в ней задето
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    while let Ok(f) = lrx.try_recv() {
                        what |= f;
                    }
                    let a = refresh(last.clone(), what);
                    if a != last {
                        last = a.clone();
                        let _ = tx2.send(Msg::Audio(a));
                    }
                }
                let _ = c.kill();
                let _ = c.wait();
                wait = if t0.elapsed().as_secs() < 10 {
                    (wait * 2).min(30)
                } else {
                    2
                };
                std::thread::sleep(std::time::Duration::from_secs(wait));
            }
        })
        .ok();
    viz_thread(tx);
}

// ── эквалайзер ──────────────────────────────────────────────────────────────
impl crate::app::State {
    /// новый замер спектра: столбики поедут к нему от того места, где они сейчас
    pub fn viz_push(&mut self, v: Vec<f32>) {
        let gap = self.viz_got.elapsed().as_secs_f32();
        self.viz_from = if v.len() == self.viz.len() { self.viz_mix() } else { v.clone() };
        // замеры идут неровно (звук приходит пачками): шаг — по среднему, после паузы — заново
        self.viz_gap = if gap > 0.1 { 0.016 } else { self.viz_gap * 0.9 + gap * 0.1 };
        self.viz = v;
        self.viz_got = std::time::Instant::now();
    }

    fn viz_mix(&self) -> Vec<f32> {
        let k = (self.viz_got.elapsed().as_secs_f32() / self.viz_gap.max(0.001)).min(1.0);
        self.viz_from.iter().zip(&self.viz).map(|(a, b)| a + (b - a) * k).collect()
    }

    /// полосы к этому кадру. Пока играет, поверхность перерисовывается в частоту своего монитора;
    /// анимации выключены — как приходят замеры, без лишних кадров
    pub fn viz_now(&self) -> Vec<f32> {
        if !self.animations() {
            return self.viz.clone();
        }
        // замеры прекратились (звук отвалился) — не крутить кадры вхолостую: новый замер разбудит
        if self.viz_fresh() {
            self.viz_live.set(true);
        }
        self.viz_mix()
    }

    /// то же для визуализатора: он идёт за любым звуком, даже если плеер молчит
    pub fn viz_any(&self) -> Vec<f32> {
        if !self.animations() {
            return self.viz.clone();
        }
        if !self.viz.is_empty() && self.viz_got.elapsed().as_millis() < 250 {
            self.viz_live.set(true);
        }
        self.viz_mix()
    }

    pub fn viz_fresh(&self) -> bool {
        self.media.playing() && !self.viz.is_empty() && self.viz_got.elapsed().as_millis() < 250
    }

    /// высоты мелких столбиков бара (клетка 14 px) с точностью до половины пикселя
    pub fn viz_key(&self) -> Vec<u8> {
        let all = self.viz_mix();
        let q = |v: &f32| (v * 28.0).round() as u8;
        if crate::island::on(&self.set) {
            all.iter().map(q).collect()
        } else {
            // те же полосы, что берёт модуль «музыка» (bar.rs)
            (0..5).filter_map(|i| all.get(i * 4 + 2)).map(q).collect()
        }
    }
}

static VIZ_ON: AtomicBool = AtomicBool::new(false);
/// нить эквалайзера спит (park), пока его никто не видит: ни одного пробуждения без музыки
static VIZ_THREAD: OnceLock<std::thread::Thread> = OnceLock::new();

pub fn viz_wanted(on: bool) {
    VIZ_ON.store(on, Ordering::SeqCst);
    if on {
        if let Some(t) = VIZ_THREAD.get() {
            t.unpark();
        }
    }
}

pub const BANDS: usize = 24;
const N: usize = 1024;
const RATE: f32 = 44100.0;

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for i in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (ar, ai) = (re[i + k], im[i + k]);
                let (br, bi) = (
                    re[i + k + len / 2] * cr - im[i + k + len / 2] * ci,
                    re[i + k + len / 2] * ci + im[i + k + len / 2] * cr,
                );
                re[i + k] = ar + br;
                im[i + k] = ai + bi;
                re[i + k + len / 2] = ar - br;
                im[i + k + len / 2] = ai - bi;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// последние удары баса: когда и насколько сильный (0.5..1) — от них подпрыгивает змейка
/// карточки музыки (vinyl.rs)
static BEATS: std::sync::Mutex<std::collections::VecDeque<(std::time::Instant, f32)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

/// удары за последние секунды: (сколько секунд назад, сила)
pub fn beats() -> Vec<(f32, f32)> {
    let b = BEATS.lock().unwrap_or_else(|e| e.into_inner());
    b.iter().map(|(t, v)| (t.elapsed().as_secs_f32(), *v)).collect()
}

/// ищет удары: бас резко вырос над своим средним за последние полсекунды
#[derive(Default)]
struct BeatFinder {
    avg: f32,
    prev: f32,
    since: f32,
}

impl BeatFinder {
    /// bass — громкость 40–130 Гц в этом кадре, dt — секунд с прошлого
    fn push(&mut self, bass: f32, dt: f32) -> Option<f32> {
        self.since += dt;
        let over = bass / self.avg.max(1e-3);
        // не чаще ~250 ударов в минуту; тишина и шорохи не в счёт
        let hit = self.avg > 0.0
            && bass > 1.5
            && over > 1.35
            && bass > self.prev * 1.08
            && self.since > 0.24;
        self.avg += (bass - self.avg) * (dt / 0.5).min(1.0);
        self.prev = bass;
        if !hit {
            return None;
        }
        self.since = 0.0;
        Some((0.5 + (over - 1.35) * 0.4).min(1.0))
    }
}

fn viz_thread(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("viz".into())
        .spawn(move || {
            let _ = VIZ_THREAD.set(std::thread::current());
            // границы полос: логарифмически от 40 Гц до 14 кГц
            let edges: Vec<usize> = (0..=BANDS)
                .map(|i| {
                    ((40.0f32 * (14000.0f32 / 40.0).powf(i as f32 / BANDS as f32)) / RATE
                        * N as f32)
                        .round() as usize
                })
                .collect();
            let win: Vec<f32> = (0..N)
                .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (N - 1) as f32).cos())
                .collect();
            // кусок ~6 мс: кадр каймы по краям — каждые ~16 мс (60 fps)
            const CHUNK: usize = 256;
            let (mut ring, mut re, mut im) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
            let mut buf = vec![0u8; CHUNK * 2];
            loop {
                if !VIZ_ON.load(Ordering::SeqCst) {
                    std::thread::park();
                    continue;
                }
                let Ok(mut c) = crate::proc::owned(
                    Command::new("parec")
                        .args([
                            "--raw",
                            "--format=s16le",
                            "--rate=44100",
                            "--channels=1",
                            "--latency-msec=20",
                            "-d",
                            "@DEFAULT_MONITOR@",
                        ])
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null()),
                )
                .spawn() else {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    continue;
                };
                let Some(mut out) = c.stdout.take() else {
                    let _ = c.kill();
                    let _ = c.wait();
                    continue;
                };
                ring.fill(0.0);
                let mut smooth = vec![0f32; BANDS];
                let mut bands = [0f32; BANDS];
                let mut peak = 1e-3f32;
                let mut beat = BeatFinder::default();
                let mut last_send = std::time::Instant::now();
                let mut quiet = false;
                while VIZ_ON.load(Ordering::SeqCst) {
                    if out.read_exact(&mut buf).is_err() {
                        break;
                    }
                    // кольцо: старое влево, новые отсчёты в хвост — без выделений на каждые 12 мс
                    ring.copy_within(CHUNK.., 0);
                    for (d, b) in ring[N - CHUNK..].iter_mut().zip(buf.chunks_exact(2)) {
                        *d = i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0;
                    }
                    // спектр — раз в кадр (~16 мс, 60 fps), а не на каждый кусок
                    if last_send.elapsed().as_millis() < 16 {
                        continue;
                    }
                    let dt = last_send.elapsed().as_secs_f32();
                    last_send = std::time::Instant::now();
                    for i in 0..N {
                        re[i] = ring[i] * win[i];
                        im[i] = 0.0;
                    }
                    fft(&mut re, &mut im);
                    let bass = (1..4).map(|k| re[k].hypot(im[k])).sum::<f32>();
                    if let Some(v) = beat.push(bass, dt) {
                        let mut q = BEATS.lock().unwrap_or_else(|e| e.into_inner());
                        if q.len() >= 6 {
                            q.pop_front();
                        }
                        q.push_back((last_send, v));
                    }
                    for b in 0..BANDS {
                        let (lo, hi) = (
                            edges[b].max(1),
                            edges[b + 1].max(edges[b].max(1) + 1).min(N / 2),
                        );
                        let mut m = 0f32;
                        for k in lo..hi {
                            m = m.max(re[k] * re[k] + im[k] * im[k]);
                        }
                        // верхние полосы тише — подтягиваем
                        bands[b] = m.sqrt() * (1.0 + b as f32 * 0.12);
                    }
                    let mx = bands.iter().copied().fold(0.0, f32::max);
                    peak = (peak * 0.993).max(mx).max(1e-3);
                    for b in 0..BANDS {
                        let v = (bands[b] / peak).sqrt().min(1.0);
                        // быстро вверх, медленно вниз — как стрелочные индикаторы
                        smooth[b] = if v > smooth[b] {
                            v
                        } else {
                            smooth[b] * 0.76 + v * 0.24
                        };
                    }
                    // тишина: столбики легли — один нулевой замер, и до звука никого не будим
                    let still = smooth.iter().all(|v| *v < 0.01);
                    if still {
                        smooth.fill(0.0);
                    }
                    if !(still && quiet) {
                        let _ = tx.send(Msg::Viz(smooth.clone()));
                    }
                    quiet = still;
                }
                let _ = c.kill();
                let _ = c.wait();
                let _ = tx.send(Msg::Viz(vec![]));
                // захват оборвался сам (звуковой сервер перезапускают): не плодить процессы без паузы
                if VIZ_ON.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
        })
        .ok();
}

/// имена значка потока по порядку: свой application.icon_name, бинарник (и он же без -bin —
/// zen-bin это zen), имя программы, имя узла PipeWire. Не у всех есть первые: Spotify шлёт одно имя
fn icon_names(p: &serde_json::Value) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    let mut add = |s: &str| {
        let s = s.trim().to_lowercase();
        if !s.is_empty() && !v.contains(&s) {
            v.push(s);
        }
    };
    for k in ["application.icon_name", "application.process.binary"] {
        if let Some(s) = p[k].as_str() {
            add(s);
            for suf in ["-bin", "-wrapped", ".bin"] {
                if let Some(base) = s.strip_suffix(suf) {
                    add(base);
                }
            }
        }
    }
    for k in ["application.name", "node.name"] {
        if let Some(s) = p[k].as_str() {
            add(s);
        }
    }
    v
}

#[cfg(test)]
mod beat_finder {
    use super::*;
    /// бочка 120 ударов в минуту поверх ровного баса: по удару на каждую, между ними тихо
    #[test]
    fn eq_filters_are_hidden_and_transparent() {
        let v = serde_json::json!([
            {"index": 5, "name": "speakers", "channel_map": "front-left,front-right"},
            {"index": 9, "name": "hikari_eq.speakers",
             "properties": {"object.id": "77", "hikari.run": "3"}},
        ]);
        let (sinks, eq_nodes) = split_sinks(&v);
        assert_eq!(sinks.len(), 1);
        assert_eq!(sinks[0].channels, ["front-left", "front-right"]);
        assert_eq!((eq_nodes[0].id, eq_nodes[0].run.as_str()), (77, "3"));
        let a = AudioState { sinks, eq_nodes, ..Default::default() };
        let at = |dev| a.sink_of(&Stream { dev, ..Default::default() }).to_string();
        assert_eq!((at(5), at(9), at(1)), ("speakers".into(), "speakers".into(), String::new()));
    }

    #[test]
    fn streams_skip_own_nodes_and_know_the_app() {
        let v = serde_json::json!([
            {"index": 1, "sink": 5, "properties": {"application.name": "WEBRTC VoiceEngine",
             "application.process.binary": "Discord"}},
            {"index": 2, "sink": 5, "properties": {"application.name": "Minecraft",
             "application.process.binary": "java"}},
            {"index": 3, "sink": 5, "properties": {"node.name": "hikari_eq_out.speakers"}},
        ]);
        let keys: Vec<String> = parse_streams(&v, "sink").into_iter().map(|s| s.key).collect();
        assert_eq!(keys, ["Discord", "Minecraft"]);
    }

    #[test]
    fn screen_share_audio_is_not_a_microphone() {
        let x = |source: u64, target: Option<&str>| {
            taps_app(&serde_json::json!({"source": source, "properties": {"target.object": target}}))
        };
        assert!(x(4294967295, Some("19160")));
        assert!(!x(4294967295, None) && !x(4294967295, Some("alsa_input.usb")));
        assert!(!x(12913, Some("12913")));
    }

    #[test]
    fn nothing_gets_louder_than_the_limit() {
        let mut a = AudioState {
            sinks: vec![Dev { idx: 1, name: "s".into(), vol: 1.5, ..Default::default() }],
            sources: vec![Dev { idx: 2, name: "m".into(), vol: 3.0, ..Default::default() }],
            streams: vec![Stream { idx: 7, dev: 1, vol: 1.5, ..Default::default() }],
            records: vec![Stream { idx: 8, dev: 2, vol: 0.9, ..Default::default() }],
            ..Default::default()
        };
        let cmds: Vec<String> = too_loud(&a).iter().map(|c| c.join(" ")).collect();
        assert_eq!(cmds, ["set-source-volume m 150%", "set-sink-input-volume 7 100%"]);
        // после любой поправки повторной не нужно: округление не выходит за запас
        a.sources[0].vol = 1.0;
        for dev in 0..=150 {
            a.sinks[0].vol = dev as f64 / 100.0;
            a.streams[0].vol = (stream_cap(a.sinks[0].vol) * 100.0).round() / 100.0;
            assert!(too_loud(&a).is_empty(), "{dev}");
            assert!(a.sinks[0].vol.max(1.0) * a.streams[0].vol < 1.51);
        }
        assert_eq!(pct(9.0), "150%");
        let now = |v| format!("Volume: front-left: 1 / {v}% / 0 dB");
        assert_eq!(step_to(&now(148), true), Some(150));
        assert_eq!(step_to(&now(300), true), Some(150));
        assert_eq!(step_to(&now(3), false), Some(0));
        assert_eq!(step_to("", true), None);
    }

    #[test]
    fn routes_return_only_new_streams_and_devices() {
        let dev = |idx, name: &str| Dev { idx, name: name.into(), ..Default::default() };
        let app = |idx, dev| Stream { idx, dev, key: "Discord".into(), ..Default::default() };
        let routes = Routes::from([("Discord".into(), "phones".into())]);
        let both = [dev(1, "speakers"), dev(2, "phones")];
        let at = |s: &Stream| if s.dev == 2 { "phones".into() } else { "speakers".to_string() };
        let go = |was: &[Stream], now: &[Stream], had: &[Dev], have: &[Dev]| {
            returning(&routes, (was, now), (had, have), at)
        };
        // новая программа и вернувшиеся наушники — на место
        assert_eq!(go(&[], &[app(7, 1)], &both, &both), [(7, "phones".to_string())]);
        assert_eq!(go(&[app(7, 1)], &[app(7, 1)], &both[..1], &both).len(), 1);
        // уже там, устройства нет, переставлена руками — не трогать
        assert!(go(&[], &[app(7, 2)], &both, &both).is_empty());
        assert!(go(&[], &[app(7, 1)], &both, &both[..1]).is_empty());
        assert!(go(&[app(7, 2)], &[app(7, 1)], &both, &both).is_empty());
    }

    #[test]
    fn card_lists_only_available_profiles() {
        let c = card(&serde_json::json!({
            "name": "c", "active_profile": "off", "properties": {"device.description": "Card"},
            "profiles": {
                "off": {"description": "Off", "priority": 0, "available": true},
                "hdmi": {"description": "HDMI", "priority": 10, "available": false},
                "stereo": {"description": "Stereo", "priority": 50, "available": true},
            }
        }));
        let l: Vec<&str> = c.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!((l, c.desc.as_str()), (vec!["stereo", "off"], "Card"));
    }

    #[test]
    fn finds_every_kick_and_ignores_steady_bass() {
        let dt = 1.0 / 60.0;
        let run = |kick: f32| {
            let mut f = BeatFinder::default();
            (0..600)
                .filter(|i| {
                    let t = (i % 30) as f32 * dt;
                    f.push(10.0 + kick * (-t * 12.0).exp(), dt).is_some()
                })
                .count()
        };
        assert!((18..=20).contains(&run(60.0)), "{}", run(60.0));
        assert_eq!(run(0.0), 0);
    }
    #[test]
    fn silence_has_no_beats() {
        let mut f = BeatFinder::default();
        assert!((0..300).all(|i| f.push(if i % 30 == 0 { 0.5 } else { 0.0 }, 0.016).is_none()));
    }
}

#[cfg(test)]
mod flow_local_endpoint {
    use super::*;
    #[test]
    fn accept_only_default_private_socket_and_matching_cookie_format() {
        let dir = Some(std::path::Path::new("/run/user/1001"));
        let mut v = serde_json::json!({"is_local":"yes","server_string":"unix:/run/user/1001/pulse/native","cookie":"cafe:0123"});
        assert_eq!(flow_local_cookie(&v, dir).as_deref(), Some("cafe:0123"));
        for endpoint in [
            "tcp:192.0.2.1:4713",
            "/run/user/1002/pulse/native",
            "unix:/tmp/custom.sock",
        ] {
            v["server_string"] = endpoint.into();
            assert_eq!(flow_local_cookie(&v, dir), None);
        }
        v["server_string"] = "/run/user/1001/pulse/native".into();
        v["is_local"] = "no".into();
        assert_eq!(flow_local_cookie(&v, dir), None);
        v["is_local"] = "yes".into();
        v["cookie"] = "different".into();
        assert_eq!(flow_local_cookie(&v, dir), None);
    }
}
