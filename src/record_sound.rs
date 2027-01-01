// Звук записи. GStreamer пишет два своих потока — звук системы и микрофон; шелл глушит и включает
// их на ходу через pactl, не трогая громкость и микрофон самой системы. Выключенный микрофон не
// занят вовсе: его поток стоит заглушённым на мониторе выхода и переходит на микрофон при включении.
use serde_json::Value;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SYSTEM: &str = "hikari_record_system";
const MIC: &str = "hikari_record_mic";

/// чего хочет пользователь; читает нить записи
#[derive(Default)]
pub struct Sound {
    system: AtomicBool,
    mic: AtomicBool,
    /// выход и микрофон по умолчанию: могут смениться посреди записи
    devices: Mutex<(String, String)>,
    /// потоки есть: глушить и включать можно
    live: AtomicBool,
}

#[derive(Clone, PartialEq, Default)]
struct Want {
    system: bool,
    mic: bool,
    sink: String,
    source: String,
}

impl Sound {
    pub fn new(system: bool, mic: bool) -> Arc<Self> {
        Arc::new(Self { system: system.into(), mic: mic.into(), ..Self::default() })
    }

    pub fn on(&self, mic: bool) -> bool {
        if mic { &self.mic } else { &self.system }.load(Ordering::Acquire)
    }

    pub fn set(&self, mic: bool, on: bool) {
        if mic { &self.mic } else { &self.system }.store(on, Ordering::Release);
    }

    pub fn devices(&self, sink: &str, source: &str) {
        let mut d = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        if (d.0.as_str(), d.1.as_str()) != (sink, source) {
            *d = (sink.into(), source.into());
        }
    }

    /// кнопке есть чем управлять
    pub fn live(&self, mic: bool) -> bool {
        self.live.load(Ordering::Acquire)
            && (!mic || !self.devices.lock().unwrap_or_else(|e| e.into_inner()).1.is_empty())
    }

    #[cfg(test)]
    pub fn ready(&self) {
        self.live.store(true, Ordering::Release);
    }

    fn want(&self) -> Want {
        let (sink, source) = self.devices.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // монитор выхода — не микрофон
        let mic = self.on(true) && !source.is_empty() && !source.ends_with(".monitor");
        Want { system: self.on(false), mic, sink, source }
    }

    /// Следить за желаемым, пока идёт запись. Своя нить: зависший звуковой сервер её не остановит
    pub fn follow(self: &Arc<Self>, gst: u32) -> Follow {
        let done = Arc::new(AtomicBool::new(false));
        let (sound, end) = (self.clone(), done.clone());
        std::thread::spawn(move || {
            let mut set: Option<Want> = None;
            while !end.load(Ordering::Acquire) {
                let want = sound.want();
                if set.as_ref() != Some(&want) {
                    match apply(gst, &want) {
                        Some(ready) => {
                            sound.live.store(true, Ordering::Release);
                            set = ready.then_some(want);
                        }
                        None => set = None,
                    }
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        });
        Follow(done)
    }
}

/// живёт столько же, сколько кодировщик
pub struct Follow(Arc<AtomicBool>);
impl Drop for Follow {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn quiet(name: &str, args: &[&str]) -> bool {
    Command::new(name)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// звуковой сервер отвечает
pub(super) fn server() -> bool {
    quiet("pactl", &["info"])
}

fn text(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), String::from)
}

struct Stream {
    idx: String,
    node: Option<String>,
    source: u64,
    muted: bool,
}

fn stream(list: &Value, gst: u32, name: &str) -> Option<Stream> {
    let x = list.as_array()?.iter().find(|x| {
        let p = &x["properties"];
        p["application.name"] == name && text(&p["application.process.id"]) == gst.to_string()
    })?;
    Some(Stream {
        idx: x["index"].as_u64()?.to_string(),
        node: x["properties"]["object.id"].as_str().map(String::from),
        source: x["source"].as_u64().unwrap_or(u64::MAX),
        muted: x["mute"].as_bool().unwrap_or(false),
    })
}

fn mute(s: &Stream, on: bool) -> bool {
    s.muted == on || quiet("pactl", &["set-source-output-mute", &s.idx, if on { "1" } else { "0" }])
}

/// перевести поток на источник; None — такого источника нет, Some(true) — уже на нём
fn place(s: &Stream, sources: &Value, name: &str) -> Option<bool> {
    let x = sources.as_array()?.iter().find(|x| x["name"] == name)?;
    if x["index"].as_u64() == Some(s.source) {
        return Some(true);
    }
    // move-source-output на устройство по умолчанию PipeWire понимает как «сними цель», и поток
    // остаётся, где был: цель называем ему прямо
    match (&s.node, x["properties"]["object.serial"].as_str()) {
        (Some(node), Some(serial)) => quiet("pw-metadata", &[node, "target.object", serial, "Spa:Id"]),
        _ => quiet("pactl", &["move-source-output", &s.idx, name]),
    };
    Some(false)
}

/// None — потоков ещё (или уже) нет; Some(false) — доделать в следующий заход
fn apply(gst: u32, want: &Want) -> Option<bool> {
    let list = crate::audio::pactl_json(&["list", "source-outputs"]);
    let (system, mic) = (stream(&list, gst, SYSTEM)?, stream(&list, gst, MIC)?);
    let sources = crate::audio::pactl_json(&["list", "sources"]);
    let monitor = format!("{}.monitor", want.sink);
    let mut ready = mute(&system, !want.system);
    ready &= place(&system, &sources, &monitor).unwrap_or(true);
    if want.mic {
        // слышно его становится только на микрофоне: иначе звук системы писался бы дважды
        let there = place(&mic, &sources, &want.source) == Some(true);
        ready &= mute(&mic, !there) && there;
    } else {
        ready &= mute(&mic, true);
        ready &= place(&mic, &sources, &monitor).unwrap_or(true);
    }
    Some(ready)
}

/// ветка звука для gst-launch: оба потока сразу, заглушёнными, в один Opus
pub(super) fn branch(mux: &str) -> Vec<String> {
    const CAPS: &str = "audio/x-raw,rate=48000,channels=2";
    let mut v: Vec<String> = ["audiomixer", "name=sound", "latency=200000000", "!", CAPS, "!", "audioconvert", "!", "opusenc", "bitrate=160000", "!"]
        .map(String::from)
        .into();
    // картинка может стоять, а звук идёт: очередь не должна его терять
    v.extend(["queue", "max-size-buffers=0", "max-size-bytes=0", "max-size-time=0", "!"].map(String::from));
    v.push(format!("{mux}."));
    for name in [SYSTEM, MIC] {
        v.extend(["pulsesrc", "provide-clock=false", "slave-method=re-timestamp", "device=@DEFAULT_MONITOR@", "mute=true"].map(String::from));
        v.push(format!("client-name={name}"));
        v.push("stream-properties=props,state.restore-props=(string)false,state.restore-target=(string)false".into());
        v.extend(["!", "audioconvert", "!", "audioresample", "!", CAPS, "!", "queue", "!", "sound."].map(String::from));
    }
    v
}

pub(super) const PLUGINS: &[&str] = &["pulsesrc", "audiomixer", "audioconvert", "audioresample", "opusenc"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_the_streams_of_its_own_encoder() {
        let one = |idx: u32, name: &str, pid: &str| {
            serde_json::json!({"index": idx, "source": 7, "mute": true, "properties":
                {"application.name": name, "application.process.id": pid, "object.id": "70"}})
        };
        let list = Value::Array(vec![one(1, MIC, "11"), one(2, SYSTEM, "12"), one(3, MIC, "12"), one(4, "Discord", "12")]);
        assert_eq!(stream(&list, 12, MIC).unwrap().idx, "3");
        assert_eq!(stream(&list, 12, SYSTEM).unwrap().idx, "2");
        assert!(stream(&list, 11, SYSTEM).is_none());
    }

    #[test]
    fn a_monitor_is_never_taken_for_a_microphone() {
        let s = Sound::new(true, true);
        assert!(!s.want().mic, "микрофона нет");
        s.devices("out", "out.monitor");
        assert!(!s.want().mic);
        s.devices("out", "webcam");
        assert!(s.want().mic && s.want().system);
        s.set(true, false);
        assert!(!s.want().mic && s.want().system && !s.live(true));
        s.ready();
        assert!(s.live(true));
    }
}
