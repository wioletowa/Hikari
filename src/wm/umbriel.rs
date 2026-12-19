// umbriel по IPC-сокету ($UMBRIEL_SOCKET): запрос — строка JSON {"cmd": …}, ответ — {"ok": …} или
// {"err": …}. Поток событий (`subscribe`) шлёт каждый раз весь список: окна, столы, раскладки,
// обзор, цель трансляции — как у sway и Hyprland, только сразу готовым срезом.
//
// id окна у umbriel — 32 hex-знака, стола — «ws-N»: шелл держит их числами (первые 16 hex-знаков
// и N), а для действий помнит строку. Свёрнутое окно — родное свёрнутое umbriel: он сворачивает
// только плавающие, поэтому плитку сначала делаем плавающей, а при возврате — обратно плиткой.
// Действия «окно на стол» umbriel делает только с окном в фокусе: сперва фокус, потом перенос.

use super::{Cast, CastTarget, Do, Ev, Kb, Layout, Win, Wm, Ws};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;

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
    Kb(Vec<String>, usize),
    Overview(bool),
    /// цель трансляции; None — трансляции нет
    Cast(Option<(u64, CastTarget)>),
    CastUnknown,
}

/// что нужно нити действий: строковые id и свежие мелочи состояния
#[derive(Default)]
struct Shared {
    /// окно: строковый id, стол, плавает ли, в фокусе ли
    wins: HashMap<u64, (String, Option<u64>, bool, bool)>,
    /// стол: номер, монитор, активен, в фокусе
    ws: HashMap<u64, (u32, String, bool, bool)>,
    kb: (usize, usize),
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

/// действие umbriel (как `umbriel msg`): поля — аргументы; ошибка — в журнал
fn action(name: &str, args: Value) {
    let mut req = json!({"cmd": "action", "action": name});
    if let (Some(m), Value::Object(a)) = (req.as_object_mut(), args) {
        m.extend(a);
    }
    if let Some(e) = request(&req).and_then(|v| v.get("err").cloned()) {
        eprintln!("umbriel: {name} → {e}");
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
        eprintln!("umbriel: config set {key} → {e}");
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

/// нить: читает поток событий, при обрыве переподключается
pub fn spawn_stream(send: impl Fn(Raw) + Send + 'static) {
    std::thread::Builder::new()
        .name("umbriel-events".into())
        .spawn(move || loop {
            if let Some(mut s) = socket().and_then(|p| UnixStream::connect(p).ok()) {
                let req = json!({"cmd": "subscribe", "events": ["windows", "workspaces", "keyboard_layout", "overview", "screencast"]});
                if s.write_all(format!("{req}\n").as_bytes()).is_ok() {
                    let mut last: Option<Vec<Key>> = None;
                    for line in BufReader::new(s).lines() {
                        let Ok(line) = line else { break };
                        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                        let d = &v["data"];
                        let raw = match v["event"].as_str().unwrap_or("") {
                            "windows" => {
                                let arr = d.as_array().cloned().unwrap_or_default();
                                let wins: Vec<Win> = arr.iter().map(parse_win).collect();
                                let minimized: Vec<u64> = arr.iter().zip(&wins).filter(|(v, _)| v["minimized"] == true).map(|(_, w)| w.id).collect();
                                shared(|s| {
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
                            "screencast" => Raw::CastUnknown,
                            _ => continue,
                        };
                        send(raw);
                    }
                    send(Raw::CastUnknown);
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

/// app-id окна в фокусе — для «скрыть из трансляции» (прицела, как у niri, у umbriel нет)
pub fn focused_app() -> Option<String> {
    query("focused-window")
        .and_then(|w| w["app_id"].as_str().map(String::from))
        .filter(|a| !a.is_empty())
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
            // переносит только окно в фокусе; потом — обратно на стол, где были
            let back = focused_ws();
            focus(&s);
            action(
                "window-move-to-workspace-silent",
                ws_ref(ws.idx, &ws.output),
            );
            if let Some((idx, out)) = back {
                if focused_ws().is_none_or(|f| f != (idx, out.clone())) {
                    action("workspace-switch", ws_ref(idx, &out));
                }
            }
        }
        Do::Minimize { id, .. } => {
            let Some(s) = sid(id) else { return };
            let floating = shared(|x| x.wins.get(id).map(|w| w.2)).unwrap_or(false);
            if !floating {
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
        Do::CloseOverview => action("overview-close", json!({})),
    }
}

/// свёрнутые самим umbriel в прошлом срезе (main-нить): по переходам видно, кто свернул или
/// вернул окно мимо шелла (клавишей umbriel)
static WAS_MIN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

impl Wm {
    // ── поток событий ───────────────────────────────────────────────────────
    pub fn handle(&mut self, r: Raw) -> Vec<Ev> {
        let mut out = vec![Ev::Changed];
        match r {
            Raw::Wins {
                wins, minimized, ..
            } => {
                let first = !self.synced;
                self.synced = true;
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
            Raw::Ws(ws) => self.ws = ws,
            Raw::Kb(names, idx) => {
                if self.kb_idx != idx && !self.kb_names.is_empty() {
                    out.push(Ev::KbSwitched);
                }
                self.kb_names = names;
                self.kb_idx = idx;
            }
            Raw::Overview(open) => self.overview = open,
            Raw::CastUnknown => self.cast_known = false,
            Raw::Cast(c) => {
                self.cast_known = true;
                self.casts = c
                    .map(|(id, target)| {
                        vec![Cast {
                            id,
                            pid: None,
                            target,
                            dynamic: true,
                        }]
                    })
                    .unwrap_or_default();
                self.casting = !self.casts.is_empty();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(ws_num("ws-12"), 12);
        assert_eq!(
            win_num("bf4350713122fe5611a5c85a0055cab6"),
            0xbf4350713122fe56
        );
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
        spawn_stream(move |r| {
            let _ = tx.send(r);
        });
        let mut wm = Wm::default();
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
}
