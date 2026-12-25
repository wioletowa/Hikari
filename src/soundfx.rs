// Обработка звука — снаружи шелла: эквалайзер это модуль PipeWire в своём
// процессе (`pipewire -c …`), «слышать себя» — pw-loopback. Шелл только пишет им настройки, так
// что его нагрузка не даёт треска, а его падение возвращает звук напрямую на устройство.
//
// Эквалайзер — «умный фильтр» WirePlumber (0.5+): встаёт перед своим устройством сам, выход по
// умолчанию, громкость и разъёмы остаются за настоящим устройством.

use crate::app::Msg;
use crate::audio::EQ_NODE;
use calloop::channel::Sender;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const BANDS: usize = 10;
pub type Gains = [f32; BANDS];
pub const FREQS: [f32; BANDS] =
    [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
/// наибольшее усиление и ослабление полосы, дБ
pub const MAX_DB: f32 = 12.0;
/// ширина полосы: соседние (через октаву) смыкаются без провалов
const Q: f32 = 1.41;

/// эквалайзер одного устройства
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eq {
    pub on: bool,
    pub gains: Gains,
}

pub const PRESETS: &[(&str, Gains)] = &[
    ("ровный", [0.0; BANDS]),
    ("басы", [6.0, 5.0, 4.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("рок", [4.0, 3.0, 2.0, 0.0, -1.0, -1.0, 1.0, 2.0, 3.0, 3.0]),
    ("вокал", [-3.0, -2.0, -1.0, 1.0, 3.0, 4.0, 4.0, 3.0, 1.0, 0.0]),
    ("игры", [-2.0, -1.0, 0.0, 0.0, 1.0, 2.0, 4.0, 5.0, 3.0, 1.0]),
];

/// значения из файла: конечные и в пределах шкалы
pub fn clamp(g: &mut Gains) {
    for v in g {
        *v = if v.is_finite() { v.clamp(-MAX_DB, MAX_DB) } else { 0.0 };
    }
}

/// усиление полосы на частоте f, дБ (тот же фильтр bq_peaking, что в PipeWire)
fn band_db(f0: f32, gain: f32, f: f32) -> f32 {
    const RATE: f32 = 48000.0;
    let a = 10f32.powf(gain / 40.0);
    let w0 = std::f32::consts::TAU * f0 / RATE;
    let alpha = w0.sin() / (2.0 * Q);
    let w = std::f32::consts::TAU * f / RATE;
    let mag = |b0: f32, b1: f32, b2: f32| {
        let re = b0 + b1 * w.cos() + b2 * (2.0 * w).cos();
        let im = b1 * w.sin() + b2 * (2.0 * w).sin();
        re.hypot(im)
    };
    let mid = -2.0 * w0.cos();
    20.0 * (mag(1.0 + alpha * a, mid, 1.0 - alpha * a)
        / mag(1.0 + alpha / a, mid, 1.0 - alpha / a))
    .log10()
}

/// насколько приглушить вход, чтобы поднятые полосы не хрипели: самый высокий пик всей кривой
fn preamp(g: &Gains) -> f32 {
    let peak = (0..=200)
        .map(|i| 20.0 * 1000f32.powf(i as f32 / 200.0))
        .map(|f| FREQS.iter().zip(g).map(|(f0, v)| band_db(*f0, *v, f)).sum::<f32>())
        .fold(0.0, f32::max);
    10f32.powf(-peak / 20.0)
}

/// строка в кавычках для конфига PipeWire (его разбор понимает строки JSON)
fn quote(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

fn position(ch: &[String]) -> String {
    let one = |c: &String| {
        Some(match c.as_str() {
            "mono" => "MONO",
            "front-left" => "FL",
            "front-right" => "FR",
            "front-center" => "FC",
            "lfe" => "LFE",
            "rear-left" => "RL",
            "rear-right" => "RR",
            "rear-center" => "RC",
            "side-left" => "SL",
            "side-right" => "SR",
            _ => return None,
        })
    };
    let l: Option<Vec<&str>> = ch.iter().map(one).collect();
    l.filter(|l| !l.is_empty()).map_or("FL FR".into(), |l| l.join(" "))
}

/// общая часть конфига отдельного процесса PipeWire
const HEAD: &str = "context.properties = { log.level = 0 }
context.spa-libs = {
    audio.convert.* = audioconvert/libspa-audioconvert
    support.* = support/libspa-support
}
context.modules = [
    { name = libpipewire-module-rt flags = [ ifexists nofail ] }
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-client-node }
    { name = libpipewire-module-adapter }
";

/// эквалайзер устройства dev; run — метка запуска, по ней узнаём свой узел среди выходов
fn eq_conf(dev: &str, channels: &[String], g: &Gains, run: u64) -> String {
    let mut nodes = format!(
        "{{ type = builtin name = pre label = linear control = {{ \"Mult\" = {:.4} \"Add\" = 0.0 }} }}\n",
        preamp(g)
    );
    let mut links = String::new();
    let mut prev = "pre".to_string();
    for (i, (f, v)) in FREQS.iter().zip(g).enumerate() {
        nodes += &format!(
            "{{ type = builtin name = b{i} label = bq_peaking control = {{ \"Freq\" = {f:.1} \"Q\" = {Q} \"Gain\" = {v:.2} }} }}\n"
        );
        links += &format!("{{ output = \"{prev}:Out\" input = \"b{i}:In\" }}\n");
        prev = format!("b{i}");
    }
    let n = if channels.is_empty() { 2 } else { position(channels).split(' ').count() };
    let (name, out) = (quote(&format!("{EQ_NODE}{dev}")), quote(&format!("hikari_eq_out.{dev}")));
    format!(
        "{HEAD}{{ name = libpipewire-module-filter-chain args = {{
node.description = \"hikari EQ\"
media.name = \"hikari EQ\"
filter.graph = {{ nodes = [
{nodes}] links = [
{links}] }}
audio.channels = {n}
audio.position = [ {} ]
capture.props = {{ node.name = {name} media.class = Audio/Sink hikari.run = \"{run}\"
filter.smart = true filter.smart.name = {name} filter.smart.target = {{ node.name = {} }} }}
playback.props = {{ node.name = {out} node.passive = true }}
}} }}
]\n",
        position(channels),
        quote(dev),
    )
}

/// новые значения работающему фильтру: без перезапуска и щелчков
fn eq_params(g: &Gains) -> String {
    let mut s = format!("{{ params = [ \"pre:Mult\" {:.4}", preamp(g));
    for (i, v) in g.iter().enumerate() {
        s += &format!(" \"b{i}:Gain\" {v:.2}");
    }
    s + " ] }"
}

/// что должно работать сейчас
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Want {
    pub eq: Vec<EqWant>,
    /// слышать себя: с какого микрофона
    pub hear: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EqWant {
    pub dev: String,
    pub channels: Vec<String>,
    pub gains: Gains,
    /// узел фильтра, когда сервер его уже показал: номер и метка запуска
    pub node: Option<(u32, String)>,
}

static WANT: OnceLock<mpsc::Sender<Want>> = OnceLock::new();

/// звуковой сервер только что перезапустили: прошлые падения не в счёт
static FORGIVE: AtomicBool = AtomicBool::new(false);

pub fn forgive() {
    FORGIVE.store(true, Ordering::SeqCst);
}

/// перезапуск служб: звуковые — свои у пользователя, пароль им не нужен; bluetooth — системная,
/// пароль спросит polkit. Ответ — Msg::SoundRestart
pub fn restart(bluetooth: bool, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let run = |cmd: &str, args: &[&str]| {
            let o = Command::new(cmd).args(args).stdin(Stdio::null()).output();
            o.map_or((false, None), |o| (o.status.success(), o.status.code()))
        };
        let (ok, code) = if bluetooth {
            run("pkexec", &["systemctl", "restart", "bluetooth.service"])
        } else {
            // без PipeWire — старый PulseAudio
            let units: &[&str] = if run("systemctl", &["--user", "cat", "pipewire.service"]).0 {
                &["pipewire.service", "pipewire-pulse.service", "wireplumber.service"]
            } else {
                &["pulseaudio.service"]
            };
            // служба, что падала раз за разом, иначе не запустится
            run("systemctl", &[&["--user", "reset-failed"], units].concat());
            run("systemctl", &[&["--user", "restart"], units].concat())
        };
        // 126 — человек закрыл окно пароля: это не поломка
        let done = if ok { Some(true) } else if bluetooth && code == Some(126) { None } else { Some(false) };
        let _ = tx.send(Msg::SoundRestart(bluetooth, done));
    });
}

/// Запрет программам менять громкость микрофона. Браузеры и Discord крутят её сами (автоусиление
/// WebRTC) через pipewire-pulse, и тот по этому правилу им отказывает. Микшеры и pactl, которым
/// ходит шелл, — исключение: иначе громкость не сменил бы и сам человек.
const MIC_LOCK: &str = r#"# hikari: программы не меняют громкость микрофона (настройки → звук → микрофон)
pulse.rules = [
    {
        matches = [ { application.process.binary = "!~^(pactl|pamixer|pulsemixer|ncpamixer|pavucontrol|pavucontrol-qt)$" } ]
        actions = { quirks = [ block-source-volume ] }
    }
]
"#;

fn mic_lock_file() -> std::path::PathBuf {
    hikari_px::paths::config_dir().join("pipewire/pipewire-pulse.conf.d/90-hikari-mic-volume.conf")
}

/// включён ли запрет: сам файл и есть настройка, отдельной нет — разойтись им негде
pub fn mic_locked() -> bool {
    mic_lock_file().exists()
}

/// включить или снять запрет. Правила pipewire-pulse читает только при запуске, поэтому он
/// перезапускается (сам PipeWire — нет). Ответ — Msg::SoundRestart
pub fn lock_mic(on: bool, tx: Sender<Msg>) -> std::io::Result<()> {
    let p = mic_lock_file();
    if on {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, MIC_LOCK)?;
    } else {
        std::fs::remove_file(&p)?;
    }
    std::thread::spawn(move || {
        let ok = Command::new("systemctl")
            .args(["--user", "restart", "pipewire-pulse.service"])
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success());
        let _ = tx.send(Msg::SoundRestart(false, Some(ok)));
    });
    Ok(())
}

pub fn sync(w: Want) {
    if let Some(tx) = WANT.get() {
        let _ = tx.send(w);
    }
}

#[derive(Clone, PartialEq)]
enum Spec {
    Eq { dev: String, channels: Vec<String> },
    Hear(String),
}

struct Run {
    spec: Spec,
    child: Option<Child>,
    /// значения, что фильтр уже знает
    gains: Gains,
    run: u64,
    at: Instant,
    /// падений подряд: после третьего больше не пробуем
    fails: u32,
}

impl Run {
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn conf_file(run: u64, text: &str) -> std::io::Result<std::path::PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| std::io::Error::other("XDG_RUNTIME_DIR"))?;
    let p = dir.join(format!("hikari-sound-{}-{run}.conf", std::process::id()));
    std::fs::write(&p, text)?;
    Ok(p)
}

fn start(spec: &Spec, gains: &Gains, run: u64) -> std::io::Result<Child> {
    let mut c;
    match spec {
        Spec::Hear(from) => {
            c = Command::new("pw-loopback");
            c.args(["-n", "hikari_hear", "-l", "20", "-C", from]);
            c.args(["-i", "{ node.name = hikari_hear_in }", "-o", "{ node.name = hikari_hear_out }"]);
        }
        Spec::Eq { dev, channels } => {
            c = Command::new("pipewire");
            c.arg("-c").arg(conf_file(run, &eq_conf(dev, channels, gains, run))?);
        }
    }
    crate::proc::owned(c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())).spawn()
}

fn drop_conf(run: u64) {
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") {
        let name = format!("hikari-sound-{}-{run}.conf", std::process::id());
        let _ = std::fs::remove_file(std::path::Path::new(&d).join(name));
    }
}

/// WirePlumber старше 0.5 умных фильтров не знает: эквалайзер молча ничего бы не делал
fn smart_filters() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        let out = Command::new("wireplumber").arg("--version").output();
        out.map_or(false, |o| new_enough(&String::from_utf8_lossy(&o.stdout)))
    })
}

fn new_enough(version: &str) -> bool {
    version.split_whitespace().any(|w| {
        let mut n = w.split('.').map(|x| x.parse::<u32>().ok());
        match (n.next().flatten(), n.next().flatten()) {
            (Some(a), Some(b)) => (a, b) >= (0, 5),
            _ => false,
        }
    })
}

/// запустить недостающее, остановить лишнее, передать новые значения. Some — что показать человеку
fn reconcile(runs: &mut Vec<Run>, w: &Want, count: &mut u64) -> Option<&'static str> {
    if FORGIVE.swap(false, Ordering::SeqCst) {
        runs.iter_mut().for_each(|r| r.fails = 0);
    }
    let mut specs: Vec<(Spec, Gains, Option<(u32, String)>)> = vec![];
    let mut err = None;
    if !w.eq.is_empty() && !smart_filters() {
        err = Some("эквалайзеру нужен WirePlumber 0.5 или новее");
    } else {
        for e in &w.eq {
            let spec = Spec::Eq { dev: e.dev.clone(), channels: e.channels.clone() };
            specs.push((spec, e.gains, e.node.clone()));
        }
    }
    specs.extend(w.hear.clone().map(|h| (Spec::Hear(h), [0.0; BANDS], None)));

    runs.retain_mut(|r| {
        let keep = specs.iter().any(|s| s.0 == r.spec);
        if !keep {
            r.stop();
            drop_conf(r.run);
        }
        keep
    });
    for (spec, gains, node) in specs {
        let i = runs.iter().position(|r| r.spec == spec).unwrap_or_else(|| {
            runs.push(Run { spec, child: None, gains, run: 0, at: Instant::now(), fails: 0 });
            runs.len() - 1
        });
        let r = &mut runs[i];
        if let Some(c) = r.child.as_mut() {
            if !matches!(c.try_wait(), Ok(None)) {
                r.child = None;
                // поработал и ушёл (перезапустили PipeWire) — счёт заново
                r.fails = if r.at.elapsed().as_secs() > 60 { 1 } else { r.fails + 1 };
            }
        }
        if r.child.is_none() {
            if r.fails >= 3 {
                err = Some(match r.spec {
                    Spec::Eq { .. } => "эквалайзер не запустился",
                    Spec::Hear(_) => "не вышло вывести микрофон в наушники",
                });
                continue;
            }
            drop_conf(r.run);
            *count += 1;
            (r.run, r.gains, r.at) = (*count, gains, Instant::now());
            match start(&r.spec, &r.gains, r.run) {
                Ok(c) => r.child = Some(c),
                Err(_) => r.fails += 1,
            }
        } else if r.gains != gains {
            if let Some((id, _)) = node.filter(|n| n.1 == r.run.to_string()) {
                let ok = Command::new("pw-cli")
                    .args(["set-param", &id.to_string(), "Props", &eq_params(&gains)])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                if ok.is_ok_and(|s| s.success()) {
                    r.gains = gains;
                }
            }
        }
    }
    err
}

pub fn spawn(tx: Sender<Msg>) {
    let (wtx, wrx) = mpsc::channel::<Want>();
    let _ = WANT.set(wtx);
    let tx2 = tx.clone();
    let _ = std::thread::Builder::new().name("soundfx".into()).spawn(move || {
        let (mut runs, mut count, mut said) = (vec![], 0u64, None);
        let mut want = Want::default();
        loop {
            // пока что-то запущено — раз в пару секунд проверить, живо ли; иначе спать
            let got = if runs.is_empty() {
                wrx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
            } else {
                wrx.recv_timeout(Duration::from_secs(2))
            };
            match got {
                Ok(w) => want = w,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            // тянут ползунок: берём последнее
            while let Ok(w) = wrx.try_recv() {
                want = w;
            }
            let err = reconcile(&mut runs, &want, &mut count);
            if err != said {
                said = err;
                let _ = tx2.send(Msg::SoundFail(err));
            }
        }
    });
    level_thread(tx);
}

// ── уровень микрофона ───────────────────────────────────────────────────────
static LEVEL: Mutex<String> = Mutex::new(String::new());
static LEVEL_THREAD: OnceLock<std::thread::Thread> = OnceLock::new();

/// с какого микрофона показывать уровень; пустое имя — ни с какого
pub fn level_of(source: &str) {
    let mut l = LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    if *l != source {
        *l = source.into();
        if let Some(t) = LEVEL_THREAD.get() {
            t.unpark();
        }
    }
}

fn level_want() -> String {
    LEVEL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// клеток в полоске уровня
pub const LEVEL_CELLS: i32 = 32;

/// пик куска → доля полоски: −60 дБ пусто, 0 дБ полна
fn level(buf: &[u8]) -> f32 {
    let peak = buf
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
        .max()
        .unwrap_or(0) as f32
        / 32768.0;
    (1.0 + 20.0 * peak.max(1e-6).log10() / 60.0).clamp(0.0, 1.0)
}

/// данные пришли за четверть секунды? молчащий источник не должен держать нить
fn readable(f: &impl std::os::fd::AsRawFd) -> bool {
    let mut p = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: один pollfd на стеке, дескриптор жив, пока жив f
    unsafe { libc::poll(&mut p, 1, 250) > 0 }
}

fn level_thread(tx: Sender<Msg>) {
    let _ = std::thread::Builder::new().name("miclevel".into()).spawn(move || {
        let _ = LEVEL_THREAD.set(std::thread::current());
        loop {
            let src = level_want();
            if src.is_empty() {
                std::thread::park();
                continue;
            }
            let child = crate::proc::owned(
                Command::new("parec")
                    .args(["--raw", "--format=s16le", "--rate=16000", "--channels=1"])
                    .args(["--latency-msec=40", "--client-name=hikari_level", "-d", &src])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null()),
            )
            .spawn();
            let Ok(mut c) = child else {
                std::thread::sleep(Duration::from_secs(5));
                continue;
            };
            let mut shown = 0;
            if let Some(mut out) = c.stdout.take() {
                // 50 мс звука
                let mut buf = [0u8; 1600];
                let mut held = 0f32;
                while level_want() == src {
                    if !readable(&out) {
                        continue;
                    }
                    if out.read_exact(&mut buf).is_err() {
                        std::thread::sleep(Duration::from_secs(1));
                        break;
                    }
                    // вверх сразу, вниз плавно
                    held = level(&buf).max(held - 0.06);
                    let cells = (held * LEVEL_CELLS as f32).round() as i32;
                    if cells != shown {
                        shown = cells;
                        let _ = tx.send(Msg::MicLevel(cells));
                    }
                }
            }
            let _ = c.kill();
            let _ = c.wait();
            if shown != 0 {
                let _ = tx.send(Msg::MicLevel(0));
            }
        }
    });
}

/// какие фильтры нужны: включённые, чьё устройство подключено
pub fn eq_wants(set: &BTreeMap<String, Eq>, a: &crate::audio::AudioState) -> Vec<EqWant> {
    a.sinks
        .iter()
        .filter_map(|d| {
            let e = set.get(&eq_key(d)).filter(|e| e.on)?;
            Some(EqWant {
                dev: d.name.clone(),
                channels: d.channels.clone(),
                gains: e.gains,
                node: a.eq_nodes.iter().find(|n| n.dev == d.name).map(|n| (n.id, n.run.clone())),
            })
        })
        .collect()
}

/// у колонок и проводных наушников одна карта, но разные разъёмы — и эквалайзеры разные.
/// У bluetooth разъём меняется вместе с режимом гарнитуры, а наушники те же
pub fn eq_key(d: &crate::audio::Dev) -> String {
    if d.port.is_empty() || d.bluetooth() {
        d.name.clone()
    } else {
        format!("{}#{}", d.name, d.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioState, Dev, EqNode};

    #[test]
    fn band_peaks_at_its_frequency() {
        assert!((band_db(1000.0, 6.0, 1000.0) - 6.0).abs() < 0.05);
        assert!(band_db(1000.0, 6.0, 60.0).abs() < 0.2);
        assert!((band_db(125.0, -12.0, 125.0) + 12.0).abs() < 0.1);
    }

    #[test]
    fn preamp_leaves_no_room_for_clipping() {
        assert_eq!(preamp(&[0.0; BANDS]), 1.0);
        // только вниз — приглушать нечего; соседние подъёмы складываются выше +12
        assert!(preamp(&[-6.0; BANDS]) > 0.99);
        assert!(preamp(&[12.0; BANDS]) < 10f32.powf(-12.0 / 20.0));
    }

    #[test]
    fn config_quotes_names_and_chains_bands() {
        let ch = ["front-left".to_string(), "front-right".into()];
        let c = eq_conf("a\"b", &ch, &PRESETS[1].1, 4);
        assert!(c.contains(r#"filter.smart.target = { node.name = "a\"b" }"#));
        assert!(c.contains("audio.position = [ FL FR ]") && c.contains("audio.channels = 2"));
        assert!(c.contains(r#"{ output = "b8:Out" input = "b9:In" }"#));
        for (a, b) in [('{', '}'), ('[', ']')] {
            let n = |x| c.chars().filter(|c| *c == x).count();
            assert_eq!(n(a), n(b));
        }
        assert_eq!(position(&["mono".into()]), "MONO");
        // HIKARI_SOUND_QA=папка — оставить конфиг, чтобы проверить его spa-json-dump
        if let Some(dir) = std::env::var_os("HIKARI_SOUND_QA") {
            let dir = std::path::Path::new(&dir);
            std::fs::write(dir.join("eq.conf"), &c).unwrap();
        }
        assert_eq!(position(&["aux0".into()]), "FL FR");
    }

    #[test]
    fn eq_follows_the_port_but_not_bluetooth_mode() {
        let d = |name: &str, port: &str| Dev {
            name: name.into(),
            port: port.into(),
            ..Default::default()
        };
        assert_ne!(eq_key(&d("card", "speaker")), eq_key(&d("card", "headphones")));
        assert_eq!(eq_key(&d("bluez_output.1", "a")), eq_key(&d("bluez_output.1", "b")));
        let on = Eq { on: true, gains: PRESETS[1].1 };
        let set = BTreeMap::from([("card#speaker".into(), on), ("gone".into(), Eq::default())]);
        let node = EqNode { dev: "card".into(), id: 7, run: "1".into(), ..Default::default() };
        let mut a = AudioState { sinks: vec![d("card", "speaker")], ..Default::default() };
        a.eq_nodes = vec![node];
        assert_eq!(eq_wants(&set, &a)[0].node, Some((7, "1".into())));
        a.sinks[0].port = "headphones".into();
        assert!(eq_wants(&set, &a).is_empty());
    }

    #[test]
    fn wireplumber_versions() {
        assert!(new_enough("wireplumber\nCompiled with libwireplumber 0.5.19\n"));
        assert!(!new_enough("Compiled with libwireplumber 0.4.17"));
        assert!(!new_enough(""));
    }

    #[test]
    fn level_scale() {
        assert_eq!(level(&[0; 8]), 0.0);
        assert!(level(&i16::MIN.to_le_bytes()) > 0.99);
    }
}
