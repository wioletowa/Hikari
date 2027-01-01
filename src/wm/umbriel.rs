// umbriel по IPC-сокету ($UMBRIEL_SOCKET): запрос — строка JSON {"cmd": …}, ответ — {"ok": …} или
// {"err": …}. Поток событий (`subscribe`) шлёт каждый раз весь список: окна, столы, раскладки,
// обзор, цель изменяемого показа — как у sway и Hyprland, только сразу готовым срезом.
//
// id окна у umbriel — 32 hex-знака, стола — «ws-N»: шелл держит их числами (первые 16 hex-знаков
// и N), а для действий помнит строку. Свёрнутое окно — родное свёрнутое umbriel: он сворачивает
// только плавающие, поэтому плитку сначала делаем плавающей, а при возврате — обратно плиткой.
// Действия «окно на стол» umbriel делает только с окном в фокусе: сперва фокус, потом перенос.

#[path = "umbriel_cast.rs"]
mod cast;

use super::{Cast, CastTarget, Do, Ev, Kb, Layout, Win, Wm, Ws};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Mutex, Weak};
use std::time::{Duration, Instant};

pub const NAME: &str = "umbriel";
/// где посмотреть app-id окна
pub const APPID_HINT: &str = "umbriel windows";

/// событие umbriel, уже разобранное нитью потока
pub enum Raw {
    /// окна и какие из них свёрнуты самим umbriel; layout — поменялись только места и размеры
    Wins {
        wins: Vec<Win>,
        minimized: Vec<u64>,
        layout: bool,
    },
    Ws(Vec<Ws>),
    OutputFocus {
        output: String,
        generation: u64,
    },
    Kb(Vec<String>, usize),
    Overview(bool),
    /// показ с изменяемой целью; None — такого нет
    Cast(Option<(u64, CastTarget)>),
    /// все показы экрана (umbriel_cast.rs); None — неизвестно
    Shares(Option<cast::Shares>),
    /// связь с umbriel оборвалась
    Gone,
}

/// что нужно нити действий: строковые id и свежие мелочи состояния
#[derive(Default)]
struct Shared {
    /// окно: строковый id, стол, плавает ли, в фокусе ли
    wins: HashMap<u64, (String, Option<u64>, bool, bool)>,
    /// стол: номер, монитор, активен, в фокусе
    ws: HashMap<u64, (u32, String, bool, bool)>,
    kb: (usize, usize),
    /// плитка: колонка и одна ли она в ней
    cols: HashMap<u64, (u32, bool)>,
    /// свёрнутые плитки: в какую колонку вернуть
    back: HashMap<u64, u32>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

fn shared<T>(f: impl FnOnce(&mut Shared) -> T) -> T {
    let mut g = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Shared::default))
}

fn socket() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("UMBRIEL_SOCKET") {
        return Some(PathBuf::from(p));
    }
    let rt = std::env::var_os("XDG_RUNTIME_DIR")?;
    let disp = std::env::var("WAYLAND_DISPLAY").ok()?;
    let disp = disp.rsplit('/').next().unwrap_or(&disp).to_string();
    Some(PathBuf::from(rt).join(format!("umbriel-{disp}.sock")))
}

fn request(req: &Value) -> Option<Value> {
    let mut s = UnixStream::connect(socket()?).ok()?;
    let mut line = req.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).ok()?;
    let mut out = String::new();
    BufReader::new(s).read_line(&mut out).ok()?;
    serde_json::from_str(&out).ok()
}

fn query(cmd: &str) -> Option<Value> {
    request(&json!({ "cmd": cmd })).and_then(|mut v| v.get_mut("ok").map(Value::take))
}

/// Окна и координаты запрашиваются один раз на снимок вне нити интерфейса.
#[cfg(feature = "snap")]
pub(crate) fn snap_info(fallback_focus: String) -> crate::snapniri::Info {
    use std::io::Read;
    use std::time::Duration;

    fn read(cmd: &str) -> Option<Value> {
        let mut stream = UnixStream::connect(socket()?).ok()?;
        let limit = Some(Duration::from_millis(300));
        stream.set_read_timeout(limit).ok()?;
        stream.set_write_timeout(limit).ok()?;
        writeln!(stream, "{}", json!({"cmd": cmd})).ok()?;
        // Ответ по этому протоколу — одна строка JSON.
        let mut line = Vec::new();
        BufReader::new(stream)
            .take(4 * 1024 * 1024)
            .read_until(b'\n', &mut line)
            .ok()?;
        if line.last() != Some(&b'\n') {
            return None;
        }
        let mut reply: Value = serde_json::from_slice(&line).ok()?;
        Some(reply.get_mut("ok")?.take())
    }

    let outputs = read("outputs").unwrap_or_default();
    let wins = read("windows").unwrap_or_default();
    let focus = outputs
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["focused"] == true && o["enabled"] == true && o["powered"] == true)
        .and_then(|o| o["name"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or(fallback_focus);
    crate::snapniri::Info {
        wins: snap_windows(&outputs, &wins),
        focus,
    }
}

/// Umbriel сообщает логические координаты всего рабочего стола; оверлей — локальные.
/// Вырезается видимая часть окна из кадра монитора, а не содержимое скрытого окна.
#[cfg(feature = "snap")]
fn snap_windows(outputs: &Value, wins: &Value) -> Vec<(String, crate::gfx::R, String)> {
    use crate::gfx::R;

    let mut bounds = HashMap::new();
    for o in outputs.as_array().into_iter().flatten() {
        let Some((name, x, y, w, h)) = (|| {
            let name = o["name"].as_str().filter(|s| !s.is_empty())?;
            let x = o["position"]["x"].as_i64()?;
            let y = o["position"]["y"].as_i64()?;
            let w = i32::try_from(o["logical_size"]["width"].as_i64()?).ok()?;
            let h = i32::try_from(o["logical_size"]["height"].as_i64()?).ok()?;
            Some((name, x, y, w, h))
        })() else {
            continue;
        };
        if w > 0 && h > 0 && o["enabled"] == true && o["powered"] == true {
            bounds.insert(name, (x, y, i64::from(w), i64::from(h)));
        }
    }

    let mut candidates: Vec<_> = wins
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|win| {
            if win["visible"] != true || win["minimized"] == true || win["tab_hidden"] == true {
                return None;
            }
            let name = win["output"].as_str()?;
            let &(ox, oy, ow, oh) = bounds.get(name)?;
            let (x, y, w, h) = (
                win["x"].as_i64()?.saturating_sub(ox),
                win["y"].as_i64()?.saturating_sub(oy),
                win["w"].as_i64()?,
                win["h"].as_i64()?,
            );
            let (left, top) = (x.max(0), y.max(0));
            let (right, bottom) = (x.saturating_add(w).min(ow), y.saturating_add(h).min(oh));
            if right <= left || bottom <= top {
                return None;
            }
            let r = R::new(
                left as i32,
                top as i32,
                (right - left) as i32,
                (bottom - top) as i32,
            );
            let title = win["title"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| win["app_id"].as_str())
                .unwrap_or_default()
                .to_owned();
            // Точный порядок композиции IPC не передаёт; закреплённые и плавающие поверх плиток.
            let priority = (
                win["pinned"] == true,
                win["fullscreen"] == true,
                win["floating"] == true || win["parent"].as_str().is_some_and(|s| !s.is_empty()),
                win["active"] == true,
            );
            Some((priority, (name.to_owned(), r, title)))
        })
        .collect();
    candidates.sort_by_key(|(priority, _)| std::cmp::Reverse(*priority));
    candidates.into_iter().map(|(_, win)| win).collect()
}

/// действие umbriel (как `umbriel msg`): поля — аргументы; ошибка — в журнал
fn action(name: &str, args: Value) {
    let mut req = json!({"cmd": "action", "action": name});
    if let (Some(m), Value::Object(a)) = (req.as_object_mut(), args) {
        m.extend(a);
    }
    if let Some(e) = request(&req).and_then(|v| v.get("err").cloned()) {
        hikari_px::logln!("umbriel: {name} → {e}");
    }
}

/// значение ключа конфига (`umbriel config get`)
pub fn config_get(key: &str) -> Option<Value> {
    request(&json!({"cmd": "config-get", "args": [key]}))
        .and_then(|v| v["ok"].get("value").cloned())
}

fn config_set(key: &str, val: &str) {
    if let Some(e) = request(&json!({"cmd": "config-set", "args": [key, val]}))
        .and_then(|v| v.get("err").cloned())
    {
        hikari_px::logln!("umbriel: config set {key} → {e}");
    }
}

// ── id ──────────────────────────────────────────────────────────────────────

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

/// окно: первые 16 hex-знаков id (их 32), иначе хеш
fn win_num(s: &str) -> u64 {
    s.get(..16)
        .and_then(|h| u64::from_str_radix(h, 16).ok())
        .unwrap_or_else(|| fnv(s))
}

/// стол: N из «ws-N», иначе хеш
fn ws_num(s: &str) -> u64 {
    s.strip_prefix("ws-")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| fnv(s))
}

fn win_sid(id: u64) -> Option<String> {
    shared(|s| s.wins.get(&id).map(|w| w.0.clone()))
}

// ── разбор ──────────────────────────────────────────────────────────────────

fn parse_win(v: &Value) -> Win {
    let n = |k: &str| v[k].as_f64().unwrap_or(0.0);
    let col = match (v["column"].as_i64(), v["row"].as_i64()) {
        (Some(c), Some(r)) if c >= 0 && r >= 0 && v["floating"] != true => {
            Some((c as u32, r as u32))
        }
        _ => None,
    };
    Win {
        id: win_num(v["id"].as_str().unwrap_or("")),
        title: v["title"].as_str().unwrap_or("").to_string(),
        app_id: v["app_id"].as_str().unwrap_or("").to_string(),
        ws: v["workspace"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(ws_num),
        floating: v["floating"].as_bool().unwrap_or(false),
        // focused — окно в фокусе своего стола, active — в фокусе вообще
        focused: v["active"].as_bool().unwrap_or(false),
        urgent: v["urgent"].as_bool().unwrap_or(false),
        ts: 0.0,
        pid: v["pid"].as_u64().unwrap_or(0) as u32,
        layout: Layout {
            size: (n("w"), n("h")),
            col,
        },
    }
}

fn parse_ws(v: &Value) -> Ws {
    let id = v["id"].as_str().unwrap_or("");
    let idx = v["index"].as_u64().unwrap_or(0) as u32;
    let name = v["name"].as_str().unwrap_or("");
    Ws {
        id: ws_num(id),
        idx,
        // безымянные столы umbriel зовёт по номеру
        name: (v["named"] == true && !name.is_empty()).then(|| name.to_string()),
        output: v["output"].as_str().unwrap_or("").to_string(),
        active: v["active"].as_bool().unwrap_or(false),
        focused: v["focused"].as_bool().unwrap_or(false),
        urgent: v["urgent"].as_bool().unwrap_or(false),
    }
}

/// цель трансляции: clear — её нет; output / window — что показывают
fn parse_cast(d: &Value) -> Option<(u64, CastTarget)> {
    let kind = d["kind"].as_str().unwrap_or("clear");
    if kind == "clear" {
        return None;
    }
    let s = |k: &str| {
        d[k].as_str()
            .or_else(|| d["target"][k].as_str())
            .or_else(|| d["target"].as_str())
            .map(String::from)
    };
    let target = match kind {
        "output" => s("output").map(CastTarget::Output).unwrap_or_default(),
        "window" => s("window")
            .map(|w| CastTarget::Window(win_num(&w)))
            .unwrap_or_default(),
        _ => CastTarget::Nothing,
    };
    Some((d["serial"].as_u64().unwrap_or(0), target))
}

/// что в окне важно бару и доку (без мест и размеров)
type Key = (u64, String, String, Option<u64>, bool, bool, bool, bool);

const FOCUS_BURST_STEP: Duration = Duration::from_millis(250);
const FOCUS_SETTLE: Duration = Duration::from_secs(3);
const FOCUS_IDLE_STEP: Duration = Duration::from_millis(1500);
const FOCUS_IO_BUDGET: Duration = Duration::from_millis(150);
const FOCUS_REPLY_LIMIT: usize = 256 * 1024;

/// Владеет Wm. Поток держит Weak; до чтения сокета блокировка отпускается.
#[derive(Default)]
pub(super) struct FocusPolicy {
    generation: u64,
    outputs: Vec<String>,
    burst_until: Option<Instant>,
}

impl FocusPolicy {
    fn update(&mut self, names: &[String], now: Instant) -> bool {
        let mut eligible = names.to_vec();
        eligible.sort_unstable();
        eligible.dedup();
        if eligible.len() < 2 {
            eligible.clear();
        }
        if self.outputs == eligible {
            return false;
        }
        self.outputs = eligible;
        self.generation = self.generation.wrapping_add(1);
        self.burst_until = (!self.outputs.is_empty()).then_some(now + FOCUS_SETTLE);
        true
    }

    fn accepts(&self, generation: u64, output: &str) -> bool {
        self.generation == generation && self.outputs.iter().any(|name| name == output)
    }

    fn snapshot(&self, now: Instant) -> Option<(u64, bool)> {
        self.burst_until.map(|until| (self.generation, now < until))
    }
}

/// Резервный маленький запрос в фоновой нити. Неблокирующий connect (если слушатель
/// перегружен, повторим позже) и один deadline для всей строки, включая короткие куски.
fn request_output_focus() -> Option<Value> {
    use rustix::net::{
        connect, socket_with, AddressFamily, SocketAddrUnix, SocketFlags, SocketType,
    };

    let end = Instant::now() + FOCUS_IO_BUDGET;
    let addr = SocketAddrUnix::new(socket()?).ok()?;
    let fd = socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
        None,
    )
    .ok()?;
    connect(&fd, &addr).ok()?;
    let mut sock = UnixStream::from(fd);
    sock.set_nonblocking(false).ok()?;
    let remaining = end
        .checked_duration_since(Instant::now())?
        .max(Duration::from_micros(1));
    sock.set_write_timeout(Some(remaining)).ok()?;
    sock.write_all(b"{\"cmd\":\"outputs\"}\n").ok()?;
    let mut reader = BufReader::new(sock);
    let mut reply = Vec::new();
    loop {
        let remaining = end
            .checked_duration_since(Instant::now())?
            .max(Duration::from_micros(1));
        reader.get_ref().set_read_timeout(Some(remaining)).ok()?;
        let chunk = reader.fill_buf().ok()?;
        let newline = chunk.iter().position(|b| *b == b'\n');
        let n = newline.map_or(chunk.len(), |at| at + 1);
        if n == 0 || reply.len() + n > FOCUS_REPLY_LIMIT {
            return None;
        }
        reply.extend_from_slice(&chunk[..n]);
        if newline.is_some() {
            return serde_json::from_slice(&reply).ok();
        }
        reader.consume(n);
    }
}

fn confirmed_output(data: &Value) -> Option<&str> {
    data.as_array()?
        .iter()
        .find(|o| o["focused"] == true && o["enabled"] != false && o["powered"] != false)?
        .get("name")?
        .as_str()
        .filter(|s| !s.is_empty())
}

fn output_focus_event(
    data: &Value,
    last: &mut Option<String>,
    policy: &FocusPolicy,
    generation: u64,
) -> Option<Raw> {
    let output = confirmed_output(data)?;
    if !policy.accepts(generation, output) || last.as_deref() == Some(output) {
        return None;
    }
    let output = output.to_owned();
    *last = Some(output.clone());
    Some(Raw::OutputFocus { output, generation })
}

impl Wm {
    pub(crate) fn follow_output_focus(&mut self, names: &[String]) {
        let changed = self
            .umbriel_focus
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .update(names, Instant::now());
        if changed {
            self.output_focus = None;
        }
    }

    fn accepts_focus(&self, output: &str, generation: u64) -> bool {
        let known = self.output_focus.as_deref().or_else(|| {
            self.ws
                .iter()
                .find(|w| w.focused)
                .map(|w| w.output.as_str())
        });
        known != Some(output)
            && self
                .umbriel_focus
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .accepts(generation, output)
    }

    /// Отбросить старый/повторный резервный ответ до обновления бара, дока и обоев.
    pub(crate) fn accepts_focus_sample(&self, raw: &Raw) -> bool {
        match raw {
            Raw::OutputFocus { output, generation } => self.accepts_focus(output, *generation),
            _ => true,
        }
    }
}

/// нить: читает поток событий, при обрыве переподключается
pub(super) fn spawn_stream(focus: Weak<Mutex<FocusPolicy>>, send: impl Fn(Raw) + Send + 'static) {
    let to = std::sync::Arc::new(Mutex::new(send));
    let send = {
        let to = to.clone();
        move |r| to.lock().unwrap_or_else(|e| e.into_inner())(r)
    };
    let alive = focus.clone();
    std::thread::Builder::new()
        .name("umbriel-shares".into())
        .spawn(move || cast::watch(
            || alive.strong_count() != 0,
            |s| to.lock().unwrap_or_else(|e| e.into_inner())(Raw::Shares(s)),
        ))
        .ok();
    std::thread::Builder::new()
        .name("umbriel-events".into())
        .spawn(move || while focus.strong_count() != 0 {
            if let Some(mut s) = socket().and_then(|p| UnixStream::connect(p).ok()) {
                let req = json!({"cmd": "subscribe", "events": ["windows", "workspaces", "keyboard_layout", "overview", "screencast"]});
                if s.write_all(format!("{req}\n").as_bytes()).is_ok()
                    && s.set_read_timeout(Some(Duration::from_secs(1))).is_ok()
                {
                    let mut last: Option<Vec<Key>> = None;
                    let mut last_focus = None;
                    let mut next = Instant::now();
                    let mut generation_seen = None;
                    let mut failures = 0u8;
                    let mut read_timeout = Duration::from_secs(1);
                    let mut stream = BufReader::new(s);
                    let mut line = Vec::new();
                    loop {
                        let now = Instant::now();
                        let sample = match focus.upgrade() {
                            Some(control) => {
                                let policy = control.lock().unwrap_or_else(|e| e.into_inner());
                                policy.snapshot(now)
                            }
                            None => return,
                        };
                        let timeout = match sample {
                            Some((_, true)) => FOCUS_BURST_STEP,
                            Some((_, false)) => Duration::from_millis(500),
                            None => Duration::from_secs(1),
                        };
                        if timeout != read_timeout {
                            read_timeout = timeout;
                            let _ = stream.get_ref().set_read_timeout(Some(timeout));
                        }
                        let generation = sample.map(|(g, _)| g);
                        if generation != generation_seen {
                            generation_seen = generation;
                            // Старая подсказка не могла обновить фокус после смены выходов.
                            // Начальный workspaces остаётся быстрым путём.
                            last_focus = None;
                            failures = 0;
                            next = now;
                        }
                        if let Some((g, burst)) = sample.filter(|_| now >= next) {
                            let result = request_output_focus();
                            let answer = result.as_ref().map(|v| &v["ok"]).filter(|v| v.is_array());
                            if let Some(data) = answer {
                                failures = 0;
                                if let Some(control) = focus.upgrade() {
                                    let policy = control.lock().unwrap_or_else(|e| e.into_inner());
                                    let event = output_focus_event(data, &mut last_focus, &policy, g);
                                    drop(policy);
                                    if let Some(raw) = event {
                                        let focused = confirmed_output(data);
                                        shared(|s| {
                                            for (_, (_, name, active, is_focused)) in s.ws.iter_mut() {
                                                *is_focused = *active && focused == Some(name.as_str());
                                            }
                                        });
                                        send(raw);
                                    }
                                }
                            } else {
                                failures = failures.saturating_add(1).min(2);
                            }
                            let step = if burst && failures == 0 {
                                FOCUS_BURST_STEP
                            } else {
                                FOCUS_IDLE_STEP * (1 << failures)
                            };
                            next = now + step;
                        }
                        match stream.read_until(b'\n', &mut line) {
                            Ok(0) => break,
                            Ok(_) => {}
                            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
                            Err(_) => break,
                        }
                        let v = serde_json::from_slice::<Value>(&line);
                        line.clear();
                        let Ok(v) = v else { continue };
                        let d = &v["data"];
                        let raw = match v["event"].as_str().unwrap_or("") {
                            "windows" => {
                                let arr = d.as_array().cloned().unwrap_or_default();
                                let wins: Vec<Win> = arr.iter().map(parse_win).collect();
                                let minimized: Vec<u64> = arr.iter().zip(&wins).filter(|(v, _)| v["minimized"] == true).map(|(_, w)| w.id).collect();
                                shared(|s| {
                                    s.cols = wins
                                        .iter()
                                        .filter_map(|w| {
                                            let col = w.layout.col?.0;
                                            let alone = wins.iter().filter(|o| o.ws == w.ws && o.layout.col.is_some_and(|c| c.0 == col)).count() == 1;
                                            Some((w.id, (col, alone)))
                                        })
                                        .collect();
                                    s.wins = arr.iter().zip(&wins).map(|(v, w)| (w.id, (v["id"].as_str().unwrap_or("").to_string(), w.ws, w.floating, w.focused))).collect();
                                });
                                let key: Vec<Key> = wins.iter().map(|w| (w.id, w.title.clone(), w.app_id.clone(), w.ws, w.floating, w.focused, w.urgent, minimized.contains(&w.id))).collect();
                                let layout = last.as_ref() == Some(&key);
                                last = Some(key);
                                Raw::Wins { wins, minimized, layout }
                            }
                            "workspaces" => {
                                let mut ws: Vec<Ws> = d.as_array().map(|a| a.iter().map(parse_ws).collect()).unwrap_or_default();
                                ws.sort_by(|a, b| a.output.cmp(&b.output).then(a.idx.cmp(&b.idx)));
                                if let Some(w) = ws.iter().find(|w| w.focused) {
                                    last_focus = Some(w.output.clone());
                                }
                                shared(|s| s.ws = ws.iter().map(|w| (w.id, (w.idx, w.output.clone(), w.active, w.focused))).collect());
                                Raw::Ws(ws)
                            }
                            "keyboard_layout" => {
                                let names: Vec<String> = d["names"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
                                let idx = d["current_index"].as_u64().unwrap_or(0) as usize;
                                shared(|s| s.kb = (idx, names.len()));
                                Raw::Kb(names, idx)
                            }
                            "overview" => Raw::Overview(d["open"].as_bool().unwrap_or(false)),
                            "screencast" if d["kind"].is_string() => Raw::Cast(parse_cast(d)),
                            _ => continue,
                        };
                        send(raw);
                    }
                    send(Raw::Gone);
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        })
        .ok();
}

/// поменялись только размеры и места окон: столы и док перерисовывать незачем
pub fn layout_only(r: &Raw) -> bool {
    matches!(r, Raw::Wins { layout: true, .. })
}

/// в фокусе игра или окно на весь экран
pub fn game_focused() -> bool {
    let Some(w) = query("focused-window") else {
        return false;
    };
    let id = w["app_id"].as_str().unwrap_or("");
    id.starts_with("steam_app_")
        || id == "gamescope"
        || id.ends_with(".exe")
        || w["fullscreen"] == true
}

// ── конфиг umbriel ──────────────────────────────────────────────────────────

pub fn config_dir() -> PathBuf {
    hikari_px::paths::config_dir().join("umbriel")
}

/// подключить наш файл к config.toml: в список `files` таблицы [include.optional] (umbriel
/// ставит подключённое поверх своего). Уже есть — ничего; нет таблицы — дописать в конец
fn with_include(t: &str, file: &str) -> Option<String> {
    let quoted = format!("\"{file}\"");
    if t.contains(&quoted) {
        return None;
    }
    let mut lines: Vec<String> = t.lines().map(String::from).collect();
    if let Some(h) = lines.iter().position(|l| l.trim() == "[include.optional]") {
        let end = lines
            .iter()
            .skip(h + 1)
            .position(|l| l.trim_start().starts_with('['))
            .map_or(lines.len(), |i| i + h + 1);
        match (h + 1..end)
            .find(|&i| lines[i].trim_start().starts_with("files") && lines[i].contains('['))
        {
            Some(i) => {
                let l = &lines[i];
                let at = l.find('[')? + 1;
                let rest = l[at..].trim_start();
                let sep = if rest.starts_with(']') || rest.is_empty() {
                    ""
                } else {
                    ", "
                };
                lines[i] = format!("{}{quoted}{sep}{}", &l[..at], &l[at..]);
            }
            None => lines.insert(h + 1, format!("files = [{quoted}]")),
        }
    } else {
        lines.extend([
            String::new(),
            "# hikari: files the shell writes".into(),
            "[include.optional]".into(),
            format!("files = [{quoted}]"),
        ]);
    }
    Some(lines.join("\n") + "\n")
}

/// записать наш файл рядом с config.toml и подключить его; umbriel перечитывает сам, но
/// подключённый файл мог появиться только сейчас — попросить перечитать
pub fn write_include(file: &str, text: &str) {
    let dir = config_dir();
    let conf = dir.join("config.toml");
    let Ok(t) = std::fs::read_to_string(&conf) else {
        return;
    };
    let changed = std::fs::read_to_string(dir.join(file)).ok().as_deref() != Some(text);
    if changed {
        let _ = hikari_px::paths::write_atomic(&dir.join(file), text);
    }
    if let Some(nt) = with_include(&t, file) {
        let bak = conf.with_extension("toml.hikari-bak");
        if !bak.exists() {
            let _ = std::fs::copy(&conf, &bak);
        }
        // ссылку из dotfiles не рвать
        if conf.is_symlink() {
            let _ = std::fs::write(&conf, nt);
        } else {
            let _ = hikari_px::paths::write_atomic(&conf, &nt);
        }
    } else if !changed {
        return;
    }
    action("config-reload", json!({}));
}

/// строка TOML в кавычках
pub fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// тема курсора: сразу — `config set`, после перезапуска — из нашего подключённого файла
pub fn set_cursor(theme: &str, size: i32) {
    config_set("input.cursor.theme", theme);
    config_set("input.cursor.size", &size.to_string());
    write_include("hikari-cursor.toml", &format!("# hikari: cursor theme from the shell; rewritten on every change\n[input.cursor]\ntheme = {}\nsize = {size}\n", toml_str(theme)));
}

// ── действия ────────────────────────────────────────────────────────────────

fn focus(sid: &str) {
    action("window-focus", json!({"window": sid}));
}

/// стол по номеру на мониторе
fn ws_ref(idx: u32, output: &str) -> Value {
    json!({"workspace": idx, "output": output})
}

/// стол в фокусе: номер и монитор
fn focused_ws() -> Option<(u32, String)> {
    shared(|s| s.ws.values().find(|w| w.3).map(|w| (w.0, w.1.clone())))
}

/// строковый id окна у umbriel
pub fn raw_id(id: u64) -> Option<String> {
    shared(|s| s.wins.get(&id).map(|w| w.0.clone()))
}

/// окно для снимка: строковый id и что о нём нужно знать
pub fn shot_target(id: Option<u64>) -> Option<(String, crate::winshot::Win)> {
    let all = query("windows")?;
    let v = all.as_array()?.iter().find(|w| match id {
        Some(id) => w["id"].as_str().map(win_num) == Some(id),
        None => w["active"] == true,
    })?;
    let w = parse_win(v);
    Some((
        v["id"].as_str()?.to_string(),
        crate::winshot::Win { id: w.id, app_id: w.app_id, title: w.title, w: w.layout.size.0 },
    ))
}

/// колонка окна сейчас
fn column_of(sid: &str) -> Option<u32> {
    let all = query("windows")?;
    let w = all.as_array()?.iter().find(|w| w["id"] == sid)?;
    parse_win(w).layout.col.map(|c| c.0)
}

/// действие шелла — действиями umbriel (зовётся из нити действий)
pub fn exec(a: &Do) {
    let sid = |id: &u64| win_sid(*id);
    match a {
        Do::Focus(id) => {
            if let Some(s) = sid(id) {
                focus(&s);
            }
        }
        Do::Close(id) => {
            if let Some(s) = sid(id) {
                action("window-close", json!({"window": s}));
            }
        }
        // своего «фокус на монитор» по имени нет: активный стол того монитора
        Do::FocusOutput(o) => {
            if let Some(idx) = shared(|s| s.ws.values().find(|w| w.1 == *o && w.2).map(|w| w.0)) {
                action("workspace-switch", ws_ref(idx, o));
            }
        }
        Do::FocusWs(ws) => action("workspace-switch", ws_ref(ws.idx, &ws.output)),
        Do::WsStep(up) => action(
            if *up {
                "workspace-previous"
            } else {
                "workspace-next"
            },
            json!({}),
        ),
        Do::MoveToWs(id, ws) => {
            let Some(s) = sid(id) else { return };
            // переносит только окно в фокусе; потом — обратно к окну и столу, где были
            let back = focused_ws();
            let was = shared(|x| x.wins.values().find(|w| w.3).map(|w| w.0.clone())).filter(|w| *w != s);
            focus(&s);
            action(
                "window-move-to-workspace-silent",
                ws_ref(ws.idx, &ws.output),
            );
            if let Some(w) = was {
                focus(&w);
            } else if let Some((idx, out)) = back {
                if focused_ws().is_none_or(|f| f != (idx, out.clone())) {
                    action("workspace-switch", ws_ref(idx, &out));
                }
            }
        }
        Do::Minimize { id, .. } => {
            let Some(s) = sid(id) else { return };
            let floating = shared(|x| x.wins.get(id).map(|w| w.2)).unwrap_or(false);
            if !floating {
                shared(|x| match x.cols.get(id).copied() {
                    Some((col, true)) => x.back.insert(*id, col),
                    _ => x.back.remove(id),
                });
                action("window-toggle-floating", json!({"window": s}));
            }
            action("window-minimize", json!({"window": s}));
        }
        Do::Restore { id, ws, floating } => {
            let Some(s) = sid(id) else { return };
            // фокус возвращает свёрнутое (на его стол)
            focus(&s);
            if !*floating {
                action("window-toggle-floating", json!({"window": s}));
            }
            let at = shared(|x| x.wins.get(id).and_then(|w| w.1));
            if let Some(ws) = ws {
                if at != Some(ws.id) {
                    action("window-move-to-workspace", ws_ref(ws.idx, &ws.output));
                    return;
                }
            }
            // плитка встала рядом с соседом: вернуть её в свою колонку
            let back = shared(|x| x.back.remove(id)).filter(|_| !*floating);
            if let (Some(to), Some(now)) = (back, column_of(&s)) {
                let dir = if to < now { "column-move-left" } else { "column-move-right" };
                for _ in 0..to.abs_diff(now).min(32) {
                    action(dir, json!({}));
                }
            }
        }
        Do::Maximize { id, .. } => {
            if let Some(s) = sid(id) {
                focus(&s);
                action("window-toggle-maximize", json!({}));
            }
        }
        Do::Fullscreen(id) => {
            if let Some(s) = sid(id) {
                focus(&s);
                action("window-toggle-fullscreen", json!({}));
            }
        }
        Do::ToggleFloat(id) => {
            if let Some(s) = sid(id) {
                action("window-toggle-floating", json!({"window": s}));
            }
        }
        Do::Center(id) => {
            let Some(s) = sid(id) else { return };
            let floating = shared(|x| x.wins.get(id).map(|w| w.2)).unwrap_or(false);
            focus(&s);
            action(
                if floating {
                    "window-center"
                } else {
                    "column-center"
                },
                json!({}),
            );
        }
        // у umbriel только «следующая»: к нужной — по кругу
        Do::Kb(k) => {
            let (cur, n) = shared(|s| s.kb);
            if n == 0 {
                return;
            }
            let steps = match k {
                Kb::Next => 1,
                Kb::Prev => n - 1,
                Kb::Index(i) => (i % n + n - cur) % n,
            };
            for _ in 0..steps {
                action("keyboard-layout-next", json!({}));
            }
        }
        Do::Quit => action("session-quit", json!({"skip_confirmation": true})),
        Do::MonitorsOff => action("dpms-off", json!({})),
        Do::MonitorsOn => action("dpms-on", json!({})),
        // закреплено — видно на всех столах монитора; у umbriel это переключатель окна в фокусе
        Do::Pin(id) => {
            let Some(s) = sid(id) else { return };
            let pinned = query("windows").is_some_and(|v| {
                v.as_array().is_some_and(|a| a.iter().any(|w| w["id"] == s.as_str() && w["pinned"] == true))
            });
            if pinned {
                return;
            }
            let was = shared(|x| x.wins.values().find(|w| w.3).map(|w| w.0.clone())).filter(|w| *w != s);
            focus(&s);
            action("window-toggle-pinned", json!({}));
            if let Some(w) = was {
                focus(&w);
            }
        }
        Do::CloseOverview => action("overview-close", json!({})),
    }
}

/// свёрнутые самим umbriel в прошлом срезе (main-нить): по переходам видно, кто свернул или
/// вернул окно мимо шелла (клавишей umbriel)
static WAS_MIN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

impl Wm {
    /// показы экрана: все — от PipeWire, цель изменяемого — от самого umbriel
    fn casts_sync(&mut self) {
        self.cast_known = self.shares.is_some();
        self.casts = self
            .shares
            .iter()
            .flatten()
            .enumerate()
            .map(|(i, pid)| Cast { id: i as u64, pid: *pid, target: CastTarget::Nothing, dynamic: false })
            .collect();
        if let Some((id, target)) = &self.cast_target {
            if self.casts.is_empty() {
                self.casts.push(Cast::default());
            }
            let c = &mut self.casts[0];
            (c.id, c.target, c.dynamic) = (*id, target.clone(), true);
        }
        self.casting = !self.casts.is_empty();
    }

    // ── поток событий ───────────────────────────────────────────────────────
    pub fn handle(&mut self, r: Raw) -> Vec<Ev> {
        let mut out = vec![Ev::Changed];
        match r {
            Raw::Wins {
                wins, minimized, ..
            } => {
                let first = !self.synced;
                self.synced = true;
                self.windows_ready = true;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0);
                let mut wins = wins;
                for w in wins.iter_mut() {
                    match self.wins.iter().find(|o| o.id == w.id) {
                        Some(o) => w.ts = if w.focused && !o.focused { now } else { o.ts },
                        None => {
                            if w.focused {
                                w.ts = now;
                            }
                            if !first {
                                out.push(Ev::NewWindow(w.id));
                            }
                        }
                    }
                }
                let gone: Vec<u64> = self
                    .wins
                    .iter()
                    .filter(|o| !wins.iter().any(|w| w.id == o.id))
                    .map(|o| o.id)
                    .collect();
                for id in gone {
                    self.forget(id);
                }
                // свернули или вернули мимо шелла: только по переходу, иначе свёрнутое шеллом
                // мигало бы, пока umbriel не догнал
                let mut was = WAS_MIN.lock().unwrap_or_else(|e| e.into_inner());
                let was = was.get_or_insert_with(HashSet::new);
                for id in &minimized {
                    if !was.contains(id) && !self.hidden.contains(id) {
                        self.hidden.push(*id);
                        self.min_order.retain(|x| x != id);
                        self.min_order.push(*id);
                        // свёрнуто umbriel — значит, плавало
                        self.min_float.retain(|x| x != id);
                        self.min_float.push(*id);
                    }
                }
                for id in was.iter() {
                    if !minimized.contains(id) && wins.iter().any(|w| w.id == *id) {
                        self.hidden.retain(|x| x != id);
                        self.min_order.retain(|x| x != id);
                        self.min_float.retain(|x| x != id);
                    }
                }
                *was = minimized.into_iter().collect();
                self.wins = wins;
            }
            Raw::Ws(ws) => {
                if ws.iter().any(|w| w.focused) {
                    self.output_focus = None;
                }
                self.ws = ws;
            }
            Raw::OutputFocus { output, generation } => {
                if self.accepts_focus(&output, generation) {
                    for ws in &mut self.ws {
                        ws.focused = ws.active && ws.output == output;
                    }
                    self.output_focus = Some(output);
                }
            }
            Raw::Kb(names, idx) => {
                if self.kb_idx != idx && !self.kb_names.is_empty() {
                    out.push(Ev::KbSwitched);
                }
                self.kb_names = names;
                self.kb_idx = idx;
            }
            Raw::Overview(open) => self.overview = open,
            Raw::Gone => {
                self.windows_ready = false;
                self.cast_target = None;
                self.casts_sync();
            }
            Raw::Cast(c) => {
                self.cast_target = c;
                self.casts_sync();
            }
            Raw::Shares(s) => {
                self.shares = s;
                self.casts_sync();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "snap")]
    #[test]
    fn snap_uses_layout_coordinates_and_visible_clipped_windows() {
        use crate::gfx::R;
        let outputs = json!([
            {"name":"left","enabled":true,"powered":true,"position":{"x":-1280,"y":-300},"logical_size":{"width":1280,"height":720},"scale":1.0},
            {"name":"right","enabled":true,"powered":true,"position":{"x":0,"y":80},"logical_size":{"width":853,"height":480},"scale":1.5},
            {"name":"disabled","enabled":false,"powered":true,"position":{"x":0,"y":0},"logical_size":{"width":853,"height":480}},
            {"name":"asleep","enabled":true,"powered":false,"position":{"x":0,"y":0},"logical_size":{"width":853,"height":480}}
        ]);
        let wins = json!([
            {"output":"left","x":-1210,"y":-220,"w":300,"h":400,"visible":true,"title":"Left tile"},
            {"output":"right","x":812,"y":527,"w":100,"h":90,"visible":true,"active":true,"app_id":"fallback-app"},
            {"output":"left","x":-1300,"y":-310,"w":90,"h":70,"visible":true,"floating":true,"title":"Top float"},
            {"output":"right","x":120,"y":90,"w":50,"h":50,"visible":false},
            {"output":"right","x":120,"y":90,"w":50,"h":50,"visible":true,"minimized":true},
            {"output":"right","x":120,"y":90,"w":50,"h":50,"visible":true,"tab_hidden":true},
            {"output":"right","x":120,"y":90,"w":0,"h":50,"visible":true},
            {"output":"right","x":120,"y":90,"h":50,"visible":true},
            {"output":"right","x":900,"y":90,"w":50,"h":50,"visible":true},
            {"output":"unknown","x":120,"y":90,"w":50,"h":50,"visible":true},
            {"output":"disabled","x":120,"y":90,"w":50,"h":50,"visible":true},
            {"output":"asleep","x":120,"y":90,"w":50,"h":50,"visible":true}
        ]);
        assert_eq!(
            snap_windows(&outputs, &wins),
            vec![
                ("left".into(), R::new(0, 0, 70, 60), "Top float".into()),
                (
                    "right".into(),
                    R::new(812, 447, 41, 33),
                    "fallback-app".into()
                ),
                ("left".into(), R::new(70, 80, 300, 400), "Left tile".into()),
            ]
        );
        assert!(snap_windows(&Value::Null, &wins).is_empty());
        assert!(snap_windows(&outputs, &Value::Null).is_empty());
    }

    #[test]
    fn ids() {
        assert_eq!(ws_num("ws-12"), 12);
        assert_eq!(
            win_num("bf4350713122fe5611a5c85a0055cab6"),
            0xbf4350713122fe56
        );
    }

    #[test]
    fn bar_shows_one_empty_workspace_after_the_busy_ones() {
        let ws = |i: u32, out: &str, active| {
            parse_ws(&json!({"id": format!("ws-{i}"), "output": out, "index": i, "active": active}))
        };
        let list = |wm: &Wm| wm.bar_ws("A").iter().map(|w| w.idx).collect::<Vec<_>>();
        let mut wm = Wm {
            ws: vec![ws(1, "A", true), ws(2, "A", false), ws(3, "A", false), ws(4, "A", false), ws(5, "B", true)],
            ..Wm::default()
        };
        // пустой активный — без второго пустого
        assert_eq!(list(&wm), [1]);
        let win = |ws: &Ws| Win { ws: Some(ws.id), ..parse_win(&json!({"id": "a"})) };
        wm.wins = vec![win(&wm.ws[0]), win(&wm.ws[1])];
        assert_eq!(list(&wm), [1, 2, 3]);
        // ушли на пустой: он показан как активный, следующего нет
        wm.ws[0].active = false;
        wm.ws[2].active = true;
        assert_eq!(list(&wm), [1, 2, 3]);
    }

    #[test]
    fn missing_workspace_event_does_not_leave_other_output_focused() {
        let mut wm = Wm::default();
        let names = ["QA-A".into(), "QA-B".into()];
        wm.follow_output_focus(&names);
        let workspaces = json!([
            {"id":"ws-2","output":"QA-B","index":1,"active":true,"focused":true},
            {"id":"ws-1","output":"QA-A","index":1,"active":true,"focused":false}
        ]);
        wm.handle(Raw::Ws(
            workspaces
                .as_array()
                .unwrap()
                .iter()
                .map(parse_ws)
                .collect(),
        ));
        assert_eq!(wm.focused_output(), "QA-B");
        let mut last = Some("QA-B".to_string());
        let reply = json!([
            {"name":"QA-B","focused":false,"enabled":true,"powered":true},
            {"name":"QA-A","focused":true,"enabled":true,"powered":true}
        ]);
        let make = |wm: &Wm, last: &mut Option<String>| {
            let policy = wm.umbriel_focus.lock().unwrap();
            output_focus_event(&reply, last, &policy, policy.generation)
        };
        let event = make(&wm, &mut last).unwrap();
        assert!(wm.accepts_focus_sample(&event));
        assert!(!layout_only(&event));
        wm.handle(event);
        assert!(wm.ws.iter().any(|w| w.output == "QA-A" && w.focused));
        assert_eq!(wm.focused_output(), "QA-A");
        assert!(make(&wm, &mut last).is_none());
        let duplicate = make(&wm, &mut None).unwrap();
        assert!(!wm.accepts_focus_sample(&duplicate));
        wm.handle(Raw::Ws(
            workspaces
                .as_array()
                .unwrap()
                .iter()
                .map(parse_ws)
                .collect(),
        ));
        assert_eq!(wm.focused_output(), "QA-B"); // обычное событие сразу побеждает
        wm.follow_output_focus(&names[1..]);
        assert!(!wm.accepts_focus_sample(&duplicate)); // образец с отключённого A
    }

    #[test]
    fn focus_probe_dormant_on_one_screen_and_rejects_stale_unknown_or_asleep() {
        let now = Instant::now();
        let mut p = FocusPolicy::default();
        let a = "QA-A".to_string();
        let b = "QA-B".to_string();
        let names = [a.clone(), b.clone()];
        assert!(!p.update(std::slice::from_ref(&a), now));
        assert!(!p.update(&[a.clone(), a.clone()], now));
        assert!(p.snapshot(now).is_none());
        assert!(p.update(&names, now));
        let generation = p.snapshot(now).unwrap().0;
        assert!(!p.update(&[b.clone(), a.clone()], now));
        assert_eq!(
            p.snapshot(now + Duration::from_secs(8)),
            Some((generation, false))
        );
        assert!(p.accepts(generation, &a));
        assert!(!p.accepts(generation, "QA-C"));
        assert!(confirmed_output(
            &json!([{"name":"QA-B","focused":true,"enabled":true,"powered":false}])
        )
        .is_none());
        assert!(p.update(std::slice::from_ref(&a), now));
        assert!(p.snapshot(now).is_none());
        assert!(p.update(&names, now));
        assert!(!p.accepts(generation, &a));
    }

    /// против живого umbriel (./nest.sh umbriel … с двумя окнами foot, одно — app-id «two»):
    /// UMBRIEL_SOCKET=target/nest/run/umbriel-wayland-0.sock cargo test --features umbriel live -- --ignored
    #[test]
    #[ignore]
    fn live_nest() {
        use std::sync::mpsc;
        use std::time::Duration;
        // только вложенный: этот тест сворачивает и двигает окна — в настоящем сеансе нельзя
        let sock = std::env::var("UMBRIEL_SOCKET").unwrap_or_default();
        assert!(
            sock.contains("/target/nest/run/") && std::path::Path::new(&sock).exists(),
            "UMBRIEL_SOCKET должен указывать на вложенный umbriel из nest.sh, а не на сеанс"
        );
        let (tx, rx) = mpsc::channel::<Raw>();
        let mut wm = Wm::default();
        wm.watch(move |r| {
            let _ = tx.send(r);
        });
        let pump = |wm: &mut Wm, ms: u64| {
            let end = std::time::Instant::now() + Duration::from_millis(ms);
            while let Ok(r) =
                rx.recv_timeout(end.saturating_duration_since(std::time::Instant::now()))
            {
                wm.handle(r);
            }
        };
        let raw = |id: u64| {
            query("windows")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .find(|v| win_num(v["id"].as_str().unwrap()) == id)
                .cloned()
                .unwrap()
        };
        pump(&mut wm, 500);
        let two = wm
            .wins
            .iter()
            .find(|w| w.app_id == "two")
            .expect("окно two")
            .id;
        assert!(!wm.ws.is_empty());

        // свернуть плитку: родное свёрнутое, бар прячет
        wm.minimize(two);
        exec(&Do::Minimize { id: two, last: 0 });
        pump(&mut wm, 400);
        assert_eq!(raw(two)["minimized"], true);
        assert!(wm.is_min(wm.win(two).unwrap()), "шелл помнит свёрнутым");

        // вернуть: снова плитка, не свёрнуто
        let ws = wm.active_ws(&wm.focused_output()).cloned();
        wm.hidden.retain(|x| *x != two);
        exec(&Do::Restore {
            id: two,
            ws,
            floating: false,
        });
        pump(&mut wm, 400);
        let v = raw(two);
        assert_eq!(v["minimized"], false);
        assert_eq!(v["floating"], false);
        assert!(!wm.is_min(wm.win(two).unwrap()));

        // свернули мимо шелла (клавишей umbriel): бар тоже прячет
        let sid = win_sid(two).unwrap();
        action("window-toggle-floating", json!({"window": sid}));
        action("window-minimize", json!({"window": sid}));
        pump(&mut wm, 400);
        assert!(
            wm.is_min(wm.win(two).unwrap()),
            "свёрнутое umbriel видно шеллу"
        );
        focus(&sid);
        action("window-toggle-floating", json!({"window": sid}));
        pump(&mut wm, 400);
        assert!(!wm.is_min(wm.win(two).unwrap()), "и возвращённое");

        // раскладка по номеру
        if wm.kb_names.len() > 1 {
            let to = (wm.kb_idx + 1) % wm.kb_names.len();
            exec(&Do::Kb(Kb::Index(to)));
            pump(&mut wm, 300);
            assert_eq!(wm.kb_idx, to);
        }

        // на другой стол без ухода со своего
        let here = wm.ws.iter().find(|w| w.focused).cloned().unwrap();
        let other = wm
            .ws
            .iter()
            .find(|w| w.output == here.output && w.id != here.id)
            .cloned()
            .expect("второй стол");
        exec(&Do::MoveToWs(two, other.clone()));
        pump(&mut wm, 400);
        assert_eq!(wm.win(two).unwrap().ws, Some(other.id));
        assert_eq!(
            wm.ws.iter().find(|w| w.focused).map(|w| w.id),
            Some(here.id),
            "остались на своём столе"
        );
        // и обратно
        exec(&Do::MoveToWs(two, here.clone()));
        pump(&mut wm, 400);
        assert_eq!(wm.win(two).unwrap().ws, Some(here.id));

        // обзор
        action("overview-open", json!({}));
        pump(&mut wm, 400);
        assert!(wm.overview);
        exec(&Do::CloseOverview);
        pump(&mut wm, 400);
        assert!(!wm.overview);
    }

    #[test]
    fn include_added_once() {
        let t = "[include]\nfiles = []\n\n[include.optional]\nfiles = [\"hikari-colors.toml\"]\n\n[general]\n";
        let n = with_include(t, "hikari-cursor.toml").unwrap();
        assert!(
            n.contains("files = [\"hikari-cursor.toml\", \"hikari-colors.toml\"]"),
            "{n}"
        );
        assert!(with_include(&n, "hikari-cursor.toml").is_none());
        let e = with_include("[include.optional]\nfiles = []\n", "a.toml").unwrap();
        assert!(e.contains("files = [\"a.toml\"]"), "{e}");
        let none = with_include("[general]\nx = 1\n", "a.toml").unwrap();
        assert!(
            none.ends_with("[include.optional]\nfiles = [\"a.toml\"]\n"),
            "{none}"
        );
    }

    /// Против отдельного umbriel с тремя плитками на одном столе (UMBRIEL_SOCKET=… cargo test … live_windows
    /// -- --ignored). Настоящий сеанс — сокет в /run/user — не трогает.
    #[test]
    #[ignore]
    fn live_windows_keep_their_place_and_focus() {
        let sock = std::env::var("UMBRIEL_SOCKET").unwrap_or_default();
        assert!(!sock.is_empty() && !sock.starts_with("/run/user/"), "только отдельный umbriel");
        let mut wm = Wm::new();
        let (tx, rx) = std::sync::mpsc::channel();
        wm.watch(move |r| {
            let _ = tx.send(r);
        });
        let settle = |wm: &mut Wm| {
            while let Ok(r) = rx.recv_timeout(Duration::from_millis(1200)) {
                wm.handle(r);
            }
        };
        settle(&mut wm);
        assert!(wm.windows_ready && wm.cast_known);
        let cols = |wm: &Wm| {
            let mut v: Vec<_> = wm.wins.iter().filter_map(|w| Some((w.layout.col?.0, w.id))).collect();
            v.sort_unstable();
            v
        };
        let before = cols(&wm);
        assert_eq!(before.len(), 3, "нужны три плитки");
        let mid = before[1].1;
        wm.act(Do::Minimize { id: mid, last: 0 });
        settle(&mut wm);
        assert_eq!(cols(&wm).len(), 2);
        let ws = wm.ws.iter().find(|w| w.focused).cloned();
        wm.act(Do::Restore { id: mid, ws, floating: false });
        settle(&mut wm);
        assert_eq!(cols(&wm), before, "плитка вернулась в свою колонку");

        // чужое окно уходит на другой стол, а фокус и стол — на месте
        wm.act(Do::Focus(before[0].1));
        settle(&mut wm);
        let here = wm.ws.iter().find(|w| w.focused).cloned().unwrap();
        let there = Ws { idx: here.idx + 1, ..here.clone() };
        wm.act(Do::MoveToWs(before[2].1, there));
        settle(&mut wm);
        assert_ne!(wm.win(before[2].1).unwrap().ws, Some(here.id));
        assert_eq!(wm.focused_win().map(|w| w.id), Some(before[0].1));
        assert_eq!(wm.ws.iter().find(|w| w.focused).map(|w| w.id), Some(here.id));
    }
}
