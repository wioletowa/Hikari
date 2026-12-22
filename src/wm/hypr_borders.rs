// Временные цвета только в текущем экземпляре Hyprland. Файлы пользователя не открываем.
use std::sync::Mutex;

const KEYS: [&str; 2] = ["active_border", "inactive_border"];

#[derive(Debug, PartialEq)]
struct Gradient {
    colors: Vec<u32>,
    angle: i32,
    whole: bool,
}

impl Gradient {
    // getoption выдаёт AARRGGBB без ведущих нулей, затем угол в градусах.
    fn parse(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let angle = words.next_back()?.strip_suffix("deg")?.parse().ok()?;
        let mut whole = false;
        let mut colors = vec![];
        for word in words {
            if word == "whole_monitor" {
                whole = true;
            } else {
                colors.push(u32::from_str_radix(word, 16).ok()?);
            }
        }
        (!colors.is_empty()).then_some(Self {
            colors,
            angle,
            whole,
        })
    }

    fn solid(rgb: u32) -> Self {
        Self {
            colors: vec![rgb | 0xff000000],
            angle: 0,
            whole: false,
        }
    }

    fn command(&self, key: &str, lua: bool) -> String {
        let colors = self
            .colors
            .iter()
            .map(|argb| format!("rgba({:08x})", argb.rotate_left(8)));
        if lua {
            let values = colors
                .map(|c| format!("'{c}'"))
                .collect::<Vec<_>>()
                .join(",");
            let whole = if self.whole {
                ",whole_monitor=true"
            } else {
                ""
            };
            let gradient = format!("{{colors={{{values}}},angle={}{whole}}}", self.angle);
            format!("/eval hl.config({{['general.col.{key}']={gradient}}})")
        } else {
            let values = colors.collect::<Vec<_>>().join(" ");
            format!("/keyword general:col.{key} {values} {}deg", self.angle)
        }
    }
}

struct Applied {
    original: Gradient,
    current: Gradient,
}

#[derive(Default)]
struct Borders {
    stopped: bool,
    desired: Option<[u32; 2]>,
    applied: [Option<Applied>; 2],
}

static STATE: Mutex<Borders> = Mutex::new(Borders {
    stopped: false,
    desired: None,
    applied: [None, None],
});

pub fn set_borders(colors: Option<[u32; 2]>) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !state.stopped && state.desired != colors {
        state.desired = colors;
        state.sync(super::request);
    }
}

// При штатном выходе восстанавливаем рамки до потери снимка, в том числе перед exec.
pub fn reset_borders() {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.stopped = true;
    state.desired = None;
    state.sync(super::request);
}

// После перечитывания конфига базовые цвета могли измениться.
pub(super) fn refresh(reloaded: bool) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if state.stopped {
        return;
    }
    if reloaded {
        state.applied = [None, None];
    }
    state.sync(super::request);
}

impl Borders {
    fn sync(&mut self, mut ipc: impl FnMut(&str) -> Option<String>) {
        for (i, key) in KEYS.iter().enumerate() {
            let target = self.desired.map(|colors| Gradient::solid(colors[i]));
            if let Err(e) = update(key, &mut self.applied[i], target, &mut ipc) {
                hikari_px::logln!("hikari: Hyprland {key}: {e}");
            }
        }
    }
}

fn update(
    key: &str,
    saved: &mut Option<Applied>,
    target: Option<Gradient>,
    ipc: &mut impl FnMut(&str) -> Option<String>,
) -> Result<(), String> {
    if target.is_none() && saved.is_none() {
        return Ok(());
    }
    let mut value = None;
    for name in [format!("general.col.{key}"), format!("general:col.{key}")] {
        let reply = ipc(&format!("j/getoption {name}")).ok_or("IPC")?;
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&reply) {
            let lua = v.get("gradient").is_some();
            if let Some(g) = v
                .get("gradient")
                .or_else(|| v.get("custom"))
                .and_then(|v| v.as_str())
                .and_then(Gradient::parse)
            {
                value = Some((lua, g));
                break;
            }
        }
    }
    let (lua, current) = value.ok_or("getoption")?;
    // Если цвет изменили извне, старый снимок больше не относится к этой рамке.
    if saved.as_ref().is_some_and(|s| s.current != current) {
        *saved = None;
    }
    let next = match (&target, saved.as_ref()) {
        (Some(t), _) => t,
        (None, Some(s)) => &s.original,
        (None, None) => return Ok(()),
    };
    if *next != current {
        let mut reply = ipc(&next.command(key, lua)).ok_or("IPC")?;
        // В переходных версиях формат ответа и выбранный язык могут отличаться.
        if (lua && reply.contains("only supported with the lua config manager"))
            || (!lua && reply.trim().eq_ignore_ascii_case("unknown request"))
        {
            reply = ipc(&next.command(key, !lua)).ok_or("IPC")?;
        }
        if reply.trim() != "ok" {
            return Err(reply);
        }
    }
    *saved = target.map(|next| Applied {
        original: saved.take().map_or(current, |s| s.original),
        current: next,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_does_not_contact_compositor() {
        Borders::default().sync(|_| panic!("IPC"));
    }

    #[test]
    fn lua_gradient_keeps_alpha_angle_and_monitor() {
        let g = Gradient::parse("ee123456 1234 whole_monitor 45deg").unwrap();
        assert_eq!(g.command(KEYS[0], true),
            "/eval hl.config({['general.col.active_border']={colors={'rgba(123456ee)','rgba(00123400)'},angle=45,whole_monitor=true}})");
    }

    #[test]
    fn legacy_palette_changes_restore_original_gradient() {
        let mut saved = None;
        let mut commands = Vec::new();
        let mut change = |text: &str, target| {
            update(KEYS[1], &mut saved, target, &mut |cmd| {
                Some(if cmd == "j/getoption general:col.inactive_border" {
                    serde_json::json!({"custom":text}).to_string()
                } else if cmd.starts_with("j/") {
                    "no such option".to_string()
                } else {
                    commands.push(cmd.to_string());
                    "ok".to_string()
                })
            })
            .unwrap();
        };
        change("eeaabbcc 11223344 90deg", Some(Gradient::solid(0x123456)));
        change("ff123456 0deg", Some(Gradient::solid(0x123456)));
        change("ff123456 0deg", Some(Gradient::solid(0xaaaaaa)));
        change("ffaaaaaa 0deg", None);
        assert!(saved.is_none());
        assert_eq!(
            commands,
            [
                "/keyword general:col.inactive_border rgba(123456ff) 0deg",
                "/keyword general:col.inactive_border rgba(aaaaaaff) 0deg",
                "/keyword general:col.inactive_border rgba(aabbccee) rgba(22334411) 90deg",
            ]
        );
    }

    #[test]
    fn external_change_survives_disable() {
        let mut state = Borders {
            desired: Some([0x123456, 0xabcdef]),
            ..Default::default()
        };
        let mut writes = vec![];
        for on in [true, false] {
            if !on {
                state.desired = None;
            }
            state.sync(|cmd| {
                if cmd.starts_with("j/") {
                    let color = if on {
                        "ff000000"
                    } else if cmd.contains("inactive_border") {
                        "ffabcdef"
                    } else {
                        "ff001122"
                    };
                    return Some(
                        serde_json::json!({"gradient":format!("{color} 0deg")}).to_string(),
                    );
                }
                writes.push(cmd.to_owned());
                Some("ok".into())
            });
        }
        assert_eq!(writes.len(), 3);
        assert!(writes[2].contains("inactive_border"));
        assert!(writes[2].contains("rgba(000000ff)"));
        assert!(state.applied.iter().all(Option::is_none));
    }

    #[test]
    fn missing_or_rejected_value_is_not_claimed() {
        let mut saved = None;
        let mut writes = 0;
        for value in ["invalid", "ff120000 0deg"] {
            let r = update(
                KEYS[0],
                &mut saved,
                Some(Gradient::solid(0x123456)),
                &mut |cmd| {
                    if cmd.starts_with("j/") {
                        Some(serde_json::json!({"gradient":value}).to_string())
                    } else {
                        writes += 1;
                        Some("failed".into())
                    }
                },
            );
            assert!(r.is_err());
            assert!(saved.is_none());
        }
        assert_eq!(writes, 1);
    }
}
