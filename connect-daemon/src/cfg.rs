//! Настройки Hikari Connect. Перечитать их можно отдельной командой reload.

use hikari_px::paths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Cfg {
    /// служба включена (выключатель во вкладке шелла: выключенная выходит сразу)
    pub enabled: bool,
    /// как этот компьютер виден на телефоне; пусто — имя хоста
    pub name: String,
    /// куда класть присланное; пусто — «Загрузки»
    pub download_dir: String,
    /// открыть присланный файл сразу, если телефон так попросил
    pub open_received: bool,
    /// уведомления телефона здесь, с ответом и кнопками
    pub notifications: bool,
    /// приложения, чьи уведомления не показывать (имя приложения, как его шлёт телефон)
    pub mute_apps: Vec<String>,
    /// буфер обмена: с телефона сюда и отсюда на телефон
    pub clip_in: bool,
    pub clip_out: bool,
    /// звонок: показать, кто звонит, и поставить музыку на паузу
    pub calls: bool,
    pub pause_on_call: bool,
    /// телефон управляет здешней музыкой и громкостью
    pub media_remote: bool,
    pub volume_remote: bool,
    /// найти этот компьютер с телефона: громкий звук
    pub find_me: bool,
    /// заряд ноутбука — на телефон
    pub send_battery: bool,
    /// предупредить, когда у телефона мало заряда (процентов; 0 — молчать)
    pub low_battery: u8,
}

impl Default for Cfg {
    fn default() -> Cfg {
        Cfg {
            enabled: true,
            name: String::new(),
            download_dir: String::new(),
            open_received: false,
            notifications: false,
            mute_apps: vec![],
            clip_in: false,
            clip_out: false,
            calls: false,
            pause_on_call: false,
            media_remote: false,
            volume_remote: false,
            find_me: false,
            send_battery: false,
            low_battery: 0,
        }
    }
}

pub fn path() -> PathBuf {
    paths::config_dir().join("hikari/connect.json")
}

impl Cfg {
    pub fn load() -> Cfg {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// имя для телефона: своё или хоста
    pub fn device_name(&self) -> String {
        let n = crate::proto::clean_name(self.name.trim());
        if !n.is_empty() {
            return n;
        }
        let host = std::fs::read_to_string("/etc/hostname")
            .ok()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .or_else(|| std::env::var("HOSTNAME").ok());
        let n = crate::proto::clean_name(&host.unwrap_or_default());
        if n.is_empty() {
            "Hikari Connect".into()
        } else {
            n
        }
    }

    pub fn downloads(&self) -> PathBuf {
        let d = self.download_dir.trim();
        if d.is_empty() {
            paths::xdg_dir("DOWNLOAD").unwrap_or_else(|| paths::home().join("Downloads"))
        } else {
            paths::expand(d)
        }
    }
}

/// ноутбук ли это: у ноутбука есть батарея (на телефоне — свой значок)
pub fn device_type() -> &'static str {
    let laptop = std::fs::read_dir("/sys/class/power_supply")
        .map(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("BAT"))
        })
        .unwrap_or(false);
    if laptop {
        "laptop"
    } else {
        "desktop"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_personal_features_by_default_even_with_partial_configuration() {
        for cfg in [
            Cfg::default(),
            serde_json::from_str(r#"{"name":"PC","commands":[{"name":"test","command":"never"}]}"#)
                .unwrap(),
        ] {
            assert!(cfg.enabled);
            assert!(!cfg.clip_in && !cfg.clip_out && !cfg.open_received);
            assert!(!cfg.notifications && !cfg.calls && !cfg.pause_on_call);
            assert!(!cfg.media_remote && !cfg.volume_remote && !cfg.find_me && !cfg.send_battery);
            assert_eq!(cfg.low_battery, 0);
            assert!(serde_json::to_value(cfg).unwrap().get("commands").is_none());
        }
    }

    #[test]
    fn restricted_profile_equals_safe_defaults() {
        let cfg: Cfg =
            serde_json::from_str(include_str!("../../examples/connect/private.json")).unwrap();
        assert_eq!(cfg, Cfg::default());
    }

    #[test]
    fn remote_shell_not_advertised() {
        assert!(!crate::proto::INCOMING
            .iter()
            .chain(crate::proto::OUTGOING.iter())
            .any(|name| name.contains("runcommand")));
    }
}
