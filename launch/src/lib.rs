//! Лаунчер hikari — логика из dart без своего окна: провайдеры (приложения, калькулятор,
//! конвертер, перевод, питание, команда), fuzzy-поиск nucleo и история запусков. Рисует и
//! принимает клавиши шелл (src/launcher.rs), здесь — только что показать и что сделать.

pub mod base;
pub mod editor;
pub mod http;
pub mod matcher;

pub mod apps;
pub mod calc;
pub mod convert;
pub mod power;
pub mod shell;
pub mod translate;

pub use base::{Action, Config, Icon, Item, Provider, Spawn, Waker};

/// Все провайдеры по настройкам; порядок — порядок строк ответа и приоритет при совпадении
/// (`dedup`). Ошибки разбора секций — строками, остальные провайдеры работают.
pub fn providers(config: &Config) -> (Vec<Box<dyn Provider>>, Vec<String>) {
    type Ctor = fn(&Config) -> Result<Option<Box<dyn Provider>>, String>;
    let all: &[Ctor] = &[
        calc::from_config,
        convert::from_config,
        translate::from_config,
        apps::from_config,
        power::from_config,
        shell::from_config,
    ];
    let (mut providers, mut errors) = (Vec::new(), Vec::new());
    for ctor in all {
        match ctor(config) {
            Ok(Some(p)) => providers.push(p),
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }
    (providers, errors)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_provider_accepts_empty_settings() {
        let config = super::Config::from_json(&serde_json::Value::Null).unwrap();
        let (providers, errors) = super::providers(&config);
        assert!(errors.is_empty(), "{errors:?}");
        let ids: Vec<&str> = providers.iter().map(|p| p.id()).collect();
        assert_eq!(
            ids,
            ["calc", "convert", "translate", "apps", "power", "shell"]
        );
    }

    #[test]
    fn long_text_is_translated_only_when_allowed_and_money_is_never_a_text() {
        let ids = |auto: bool, q: &str| -> Vec<String> {
            // the pause is longer than the test: nothing goes to the network
            let config = serde_json::json!({
                "translate": {"auto": auto, "debounce_ms": 5000}, "apps": {"enabled": false}, "power": {"enabled": false},
                "convert": {"refresh_minutes": 0},
            });
            let (providers, errors) = super::providers(&super::Config::from_json(&config).unwrap());
            assert!(errors.is_empty(), "{errors:?}");
            let mut engine = super::matcher::Engine::new(providers, 50);
            engine.query(q).into_iter().map(|r| r.item.id).collect()
        };
        let text = "Сегодня мы пойдём гулять в парк";
        assert_eq!(ids(true, text), ["translate:en", "shell:run"]);
        assert_eq!(ids(false, text), ["shell:run"]);
        assert_eq!(ids(true, "привет"), ["shell:run"]);
        assert_eq!(ids(false, "tr привет"), ["translate:en"]);
        assert!(ids(true, "переведи 5 км в мили").iter().all(|i| i.starts_with("convert")));
    }
}
