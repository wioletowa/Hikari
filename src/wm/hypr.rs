// Hyprland по своим сокетам ($XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE): .socket.sock —
// запросы (j/clients, dispatch …), один на соединение; .socket2.sock — события строками
// «имя>>данные». В событиях нет всего состояния: нить событий будит, вторая нить пачкой
// перечитывает мониторы, столы, окна и раскладки и шлёт срез целиком (Wm::apply).
//
// id окна — его адрес (0x…) числом. Свёрнутые окна — на спрятанном special:hikari. Обзора и
// потоков показа экрана у Hyprland нет; «срочное» приходит только событием — его помним сами.

use super::{Do, Ev, Kb, Layout, Snap, Win, Wm, Ws};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

#[path = "hypr_borders.rs"]
mod borders;
pub use borders::{reset_borders, set_borders};

pub const NAME: &str = "Hyprland";
/// где посмотреть app-id окна (class)
pub const APPID_HINT: &str = "hyprctl clients";
pub type Raw = Snap;

/// спрятанный стол свёрнутых
const MIN_WS: &str = "special:hikari";

fn dir() -> Option<PathBuf> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let rt = std::env::var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })));
    let p = rt.join("hypr").join(&sig);
    // до 0.40 сокеты жили в /tmp/hypr
    Some(if p.join(".socket.sock").exists() {
        p
    } else {
        PathBuf::from("/tmp/hypr").join(sig)
    })
}

fn request(cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(dir()?.join(".socket.sock")).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

fn query(what: &str) -> Option<Value> {
    serde_json::from_str(&request(&format!("j/{what}"))?).ok()
}

// Hyprland 0.55+ может работать как с Lua, так и с hyprlang. Версия сама
// по себе не определяет диалект IPC. Проверка ничего не меняет в компоновщике.
fn lua_dispatch(ipc: impl FnOnce(&str) -> Option<String>) -> Option<bool> {
    let reply = ipc("/eval return true")?;
    let reply = reply.trim();
    if reply == "ok" {
        Some(true)
    } else if reply.eq_ignore_ascii_case("unknown request")
        || reply.contains("only supported with the lua config manager")
    {
        Some(false)
    } else {
        None
    }
}

/// диспетчер Hyprland; ответ не «ok» — в журнал
fn dispatch(args: &str) {
    if let Some(r) = request(&format!("dispatch {args}")) {
        if r.trim() != "ok" {
            let name = args.split([' ', '(']).next().unwrap_or("");
            hikari_px::logln!("hyprland: {name} → {}", r.trim());
        }
    }
}

// Lua-строка, не выражение: имена мониторов могут содержать кавычки и пробелы.
fn lua_quote(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        if c == '"' || c == char::from(92) {
            out.push(char::from(92));
            out.push(c);
        } else if c.is_ascii_control() {
            out.push(char::from(92));
            out.push_str(&format!("{:03}", c as u32));
        } else {
            out.push(c);
        }
    }
    out.push('"');
    out
}

fn addr(v: &Value) -> u64 {
    v.as_str()
        .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0)
}

/// окно в аргументе диспетчера
fn win(id: &u64) -> String {
    format!("address:0x{id:x}")
}

/// имена раскладок по кодам xkb: Hyprland отдаёт полное имя только у текущей
fn layout_name(code: &str) -> String {
    match code.trim() {
        "us" => "English (US)",
        "gb" => "English (UK)",
        "ru" => "Russian",
        "ua" => "Ukrainian",
        "by" => "Belarusian",
        "kz" => "Kazakh",
        "de" => "German",
        "fr" => "French",
        "pl" => "Polish",
        c => c,
    }
    .to_string()
}

/// главная клавиатура (или первая)
fn main_kb(devs: &Value) -> Option<&Value> {
    let kbs = devs["keyboards"].as_array()?;
    kbs.iter().find(|k| k["main"] == true).or(kbs.first())
}

fn keyboard(devs: &Value) -> (Vec<String>, usize) {
    let Some(kb) = main_kb(devs) else {
        return (vec![], 0);
    };
    let mut names: Vec<String> = kb["layout"]
        .as_str()
        .unwrap_or("")
        .split(',')
        .filter(|c| !c.trim().is_empty())
        .map(layout_name)
        .collect();
    let active = kb["active_keymap"].as_str().unwrap_or("").to_string();
    // индекс есть с 0.42; раньше — искать по имени
    let idx = kb["active_layout_index"]
        .as_u64()
        .map(|i| i as usize)
        .or_else(|| names.iter().position(|n| *n == active))
        .unwrap_or(0);
    if let Some(n) = names.get_mut(idx) {
        if !active.is_empty() {
            *n = active;
        }
    }
    (names, idx)
}

fn snapshot(urgent: &[u64]) -> Option<Snap> {
    let mons = query("monitors")?;
    let mons = mons.as_array()?;
    let active = query("activewindow")
        .map(|v| addr(&v["address"]))
        .filter(|a| *a != 0);
    let mut wins: Vec<(Win, (i64, i64))> = query("clients")?
        .as_array()?
        .iter()
        .filter(|c| c["mapped"] != false)
        .map(|c| {
            let id = addr(&c["address"]);
            let wid = c["workspace"]["id"].as_i64().unwrap_or(-1);
            let p = |v: &Value, i: usize| v[i].as_i64().unwrap_or(0);
            let w = Win {
                id,
                title: c["title"].as_str().unwrap_or("").to_string(),
                app_id: c["class"].as_str().unwrap_or("").to_string(),
                // special-столы (отрицательные) — без стола
                ws: (wid > 0).then_some(wid as u64),
                floating: c["floating"].as_bool().unwrap_or(false),
                focused: Some(id) == active,
                urgent: urgent.contains(&id),
                ts: 0.0,
                pid: c["pid"].as_u64().unwrap_or(0) as u32,
                layout: Layout {
                    size: (p(&c["size"], 0) as f64, p(&c["size"], 1) as f64),
                    col: None,
                },
            };
            (w, (p(&c["at"], 0), p(&c["at"], 1)))
        })
        .collect();
    // порядок раскладки — по месту на экране: слева направо, сверху вниз
    wins.sort_by_key(|(_, at)| *at);
    let mut n = 0;
    let wins: Vec<Win> = wins
        .into_iter()
        .map(|(mut w, _)| {
            if !w.floating {
                w.layout.col = Some((n, 0));
                n += 1;
            }
            w
        })
        .collect();
    let mut ws: Vec<Ws> = query("workspaces")?
        .as_array()?
        .iter()
        .filter(|w| w["id"].as_i64().unwrap_or(0) > 0)
        .map(|w| {
            let id = w["id"].as_u64().unwrap_or(0);
            let name = w["name"].as_str().unwrap_or("").to_string();
            let output = w["monitor"].as_str().unwrap_or("").to_string();
            let mon = mons.iter().find(|m| m["name"].as_str() == Some(&output));
            let active = mon.is_some_and(|m| m["activeWorkspace"]["id"].as_u64() == Some(id));
            Ws {
                id,
                idx: id as u32,
                name: (name != id.to_string()).then_some(name),
                focused: active && mon.is_some_and(|m| m["focused"] == true),
                active,
                urgent: wins.iter().any(|x| x.urgent && x.ws == Some(id)),
                output,
            }
        })
        .collect();
    ws.sort_by(|a, b| a.output.cmp(&b.output).then(a.idx.cmp(&b.idx)));
    let (kb_names, kb_idx) = query("devices").map(|d| keyboard(&d)).unwrap_or_default();
    Some(Snap {
        ws,
        wins,
        kb_names,
        kb_idx,
    })
}

/// нити: события только будят (и несут «срочное»), срез собирается пачкой
pub fn spawn_stream(send: impl Fn(Raw) + Send + 'static) {
    let (tx, rx) = mpsc::channel::<Option<u64>>();
    std::thread::Builder::new()
        .name("hypr-events".into())
        .spawn(move || loop {
            if let Some(s) = dir().and_then(|d| UnixStream::connect(d.join(".socket2.sock")).ok()) {
                borders::refresh(false);
                let _ = tx.send(None);
                for line in BufReader::new(s).lines() {
                    let Ok(line) = line else { break };
                    if line.starts_with("configreloaded>>") {
                        borders::refresh(true);
                    }
                    let urgent = line
                        .strip_prefix("urgent>>")
                        .map(|a| addr(&Value::from(a.trim())));
                    let _ = tx.send(urgent);
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        })
        .ok();
    std::thread::Builder::new()
        .name("hypr-state".into())
        .spawn(move || {
            let mut urgent: Vec<u64> = vec![];
            while let Ok(first) = rx.recv() {
                std::thread::sleep(Duration::from_millis(15));
                for u in std::iter::once(first).chain(rx.try_iter()).flatten() {
                    urgent.push(u);
                }
                if let Some(s) = snapshot(&urgent) {
                    // срочное гаснет, когда окно в фокусе или его нет
                    urgent.retain(|u| s.wins.iter().any(|w| w.id == *u && !w.focused));
                    send(s);
                }
            }
        })
        .ok();
}

/// срез всегда целиком
pub fn layout_only(_: &Raw) -> bool {
    false
}

/// в фокусе игра или окно на весь экран
pub fn game_focused() -> bool {
    let Some(w) = query("activewindow") else {
        return false;
    };
    let id = w["class"].as_str().unwrap_or("");
    // fullscreen — число (режим) с 0.42, раньше — да/нет
    let full = w["fullscreen"]
        .as_u64()
        .map(|f| f > 0)
        .or(w["fullscreen"].as_bool())
        .unwrap_or(false);
    id.starts_with("steam_app_") || id == "gamescope" || id.ends_with(".exe") || full
}

/// тема курсора: Hyprland ставит её сам
pub fn set_cursor(theme: &str, size: i32) {
    let _ = request(&format!("setcursor {theme} {size}"));
}

// Параллельные варианты одного действия: старый синтаксис сохраняется для
// hyprlang, новый следует hl.dsp. Не повторяем действие при ошибке диспетчера.
fn dispatches(a: &Do, lua: bool) -> Vec<String> {
    let mut out = vec![];
    let mut add = |legacy: String, modern: String| {
        out.push(if lua { modern } else { legacy });
    };
    let quoted_win = |id: &u64| lua_quote(&win(id));
    let focus = |id: &u64| {
        (
            format!("focuswindow {}", win(id)),
            format!("hl.dsp.focus({{window={}}})", quoted_win(id)),
        )
    };
    let move_to = |id: &u64, ws: &str| {
        (
            format!("movetoworkspacesilent {ws},{}", win(id)),
            format!(
                "hl.dsp.window.move({{window={},workspace={},follow=false}})",
                quoted_win(id),
                lua_quote(ws)
            ),
        )
    };
    match a {
        Do::Focus(id) => {
            let (l, m) = focus(id);
            add(l, m);
        }
        Do::Close(id) => add(
            format!("closewindow {}", win(id)),
            format!("hl.dsp.window.close({{window={}}})", quoted_win(id)),
        ),
        Do::FocusOutput(o) => add(
            format!("focusmonitor {o}"),
            format!("hl.dsp.focus({{monitor={}}})", lua_quote(o)),
        ),
        Do::FocusWs(ws) => add(
            format!("workspace {}", ws.id),
            format!("hl.dsp.focus({{workspace={}}})", ws.id),
        ),
        Do::WsStep(up) => {
            let ws = if *up { "m-1" } else { "m+1" };
            add(
                format!("workspace {ws}"),
                format!("hl.dsp.focus({{workspace={}}})", lua_quote(ws)),
            );
        }
        Do::MoveToWs(id, ws) => {
            let (l, m) = move_to(id, &ws.id.to_string());
            add(l, m);
        }
        Do::Minimize { id, .. } => {
            let (l, m) = move_to(id, MIN_WS);
            add(l, m);
        }
        Do::Restore { id, ws, .. } => {
            if let Some(ws) = ws {
                let (l, m) = move_to(id, &ws.id.to_string());
                add(l, m);
            }
            let (l, m) = focus(id);
            add(l, m);
        }
        // fullscreen 1 — «развернуть» (бар и отступы остаются), 0 — на весь экран
        Do::Maximize { id, .. } | Do::Fullscreen(id) => {
            let (l, m) = focus(id);
            add(l, m);
            let maximize = matches!(a, Do::Maximize { .. });
            add(
                if maximize {
                    "fullscreen 1"
                } else {
                    "fullscreen 0"
                }
                .into(),
                format!(
                    "hl.dsp.window.fullscreen({{window={},mode={},action='toggle'}})",
                    quoted_win(id),
                    if maximize {
                        "'maximized'"
                    } else {
                        "'fullscreen'"
                    }
                ),
            );
        }
        Do::ToggleFloat(id) => add(
            format!("togglefloating {}", win(id)),
            format!(
                "hl.dsp.window.float({{window={},action='toggle'}})",
                quoted_win(id)
            ),
        ),
        Do::Center(id) => {
            let (l, m) = focus(id);
            add(l, m);
            add(
                "centerwindow".into(),
                format!("hl.dsp.window.center({{window={}}})", quoted_win(id)),
            );
        }
        Do::Quit => add("exit".into(), "hl.dsp.exit()".into()),
        Do::MonitorsOff => add("dpms off".into(), "hl.dsp.dpms({action='disable'})".into()),
        Do::MonitorsOn => add("dpms on".into(), "hl.dsp.dpms({action='enable'})".into()),
        Do::Kb(_) | Do::CloseOverview => {}
    }
    out
}

/// действие шелла — диспетчером Hyprland (зовётся из нити действий)
pub fn exec(a: &Do) {
    match a {
        Do::Kb(k) => {
            let to = match k {
                Kb::Next => "next".to_string(),
                Kb::Prev => "prev".to_string(),
                Kb::Index(i) => i.to_string(),
            };
            let dev = query("devices")
                .and_then(|d| main_kb(&d).and_then(|k| k["name"].as_str().map(String::from)))
                .unwrap_or_else(|| "all".into());
            let _ = request(&format!("switchxkblayout {dev} {to}"));
        }
        Do::CloseOverview => {}
        _ => {
            // На одну команду пользователя одна проверка; при смене конфига
            // через full-reset не остаётся кеша старого диалекта.
            let Some(lua) = lua_dispatch(request) else {
                hikari_px::logln!("hyprland: cannot determine dispatcher syntax");
                return;
            };
            for cmd in dispatches(a, lua) {
                dispatch(&cmd);
            }
        }
    }
}

impl Wm {
    pub fn handle(&mut self, s: Raw) -> Vec<Ev> {
        self.apply(s)
    }
}

#[cfg(test)]
mod dispatcher_tests {
    use super::*;

    #[test]
    fn detects_config_dialect_without_version_or_action() {
        for (reply, expected) in [
            ("ok\n", Some(true)),
            ("unknown request", Some(false)),
            (
                "eval is only supported with the lua config manager",
                Some(false),
            ),
            ("unexpected error", None),
        ] {
            assert_eq!(
                lua_dispatch(|cmd| {
                    assert_eq!(cmd, "/eval return true");
                    Some(reply.into())
                }),
                expected
            );
        }
        assert_eq!(lua_dispatch(|_| None), None);
    }

    #[test]
    fn both_dialects_preserve_action_order_and_semantics() {
        let ws = Ws {
            id: 4,
            ..Default::default()
        };
        let restore = Do::Restore {
            id: 0xab,
            ws: Some(ws.clone()),
            floating: false,
        };
        assert_eq!(
            dispatches(&restore, false),
            [
                "movetoworkspacesilent 4,address:0xab",
                "focuswindow address:0xab",
            ]
        );
        assert_eq!(
            dispatches(&restore, true),
            [
                r#"hl.dsp.window.move({window="address:0xab",workspace="4",follow=false})"#,
                r#"hl.dsp.focus({window="address:0xab"})"#,
            ]
        );
        assert_eq!(dispatches(&Do::FocusWs(ws), false), ["workspace 4"]);
        assert_eq!(
            dispatches(&Do::WsStep(true), true),
            [r#"hl.dsp.focus({workspace="m-1"})"#]
        );
        assert_eq!(
            dispatches(&Do::Minimize { id: 1, last: 4 }, true),
            [
                r#"hl.dsp.window.move({window="address:0x1",workspace="special:hikari",follow=false})"#
            ]
        );
        assert_eq!(
            dispatches(&Do::MonitorsOff, true),
            ["hl.dsp.dpms({action='disable'})"]
        );
        assert_eq!(dispatches(&Do::MonitorsOn, false), ["dpms on"]);
        assert!(dispatches(&Do::CloseOverview, true).is_empty());
        assert!(dispatches(&Do::Kb(Kb::Next), true).is_empty());
    }

    #[test]
    fn lua_strings_quote_untrusted_monitor_names() {
        use std::char::from_u32;
        let slash = from_u32(92).unwrap();
        let name = format!("DP-1{slash}\"\n9");
        let quoted = lua_quote(&name);
        let expected = format!("\"DP-1{slash}{slash}{slash}\"{slash}0109\"");
        assert_eq!(quoted, expected);
        assert_eq!(
            dispatches(&Do::FocusOutput(name), true),
            [format!("hl.dsp.focus({{monitor={quoted}}})")]
        );
    }
}
