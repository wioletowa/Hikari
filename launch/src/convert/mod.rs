//! Converter: currencies and units from free-form queries ("100 рублей в доллар",
//! "5 км в милях", "30°C"). Rates come from the network in the background.

pub mod currency;
mod parse;
mod units;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::base::{
    Action, Config, Icon, Item, Provider, Waker,
    number::{format_number, locale_uses_comma},
};
use currency::Rates;
use parse::{Lookup, Thing};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    enabled: bool,
    /// Targets for a lone currency ("100 долларов"); the source is left out.
    home_currencies: Vec<String>,
    /// What "¥" means: "JPY" or "CNY".
    yen_symbol: String,
    /// Minutes between rate refreshes; 0 never fetches and uses the cache only.
    refresh_minutes: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            home_currencies: vec!["RUB".into(), "USD".into(), "EUR".into()],
            yen_symbol: "JPY".into(),
            refresh_minutes: 60,
        }
    }
}

/// `[convert]`: `enabled`, `home_currencies`, `yen_symbol`, `refresh_minutes`.
pub fn from_config(config: &Config) -> Result<Option<Box<dyn Provider>>, String> {
    let s: Settings = config.provider("convert")?;
    if !s.enabled {
        return Ok(None);
    }
    let yen = match s.yen_symbol.to_ascii_uppercase().as_str() {
        "JPY" => "JPY",
        "CNY" => "CNY",
        other => {
            return Err(format!(
                "[convert]: yen_symbol must be \"JPY\" or \"CNY\", not {other:?}"
            ));
        }
    };
    let home = s
        .home_currencies
        .iter()
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty())
        .collect();
    Ok(Some(Box::new(Convert::new(home, yen, s.refresh_minutes))))
}

struct Shared {
    rates: Mutex<Rates>,
    fetching: AtomicBool,
    last_attempt: Mutex<Option<Instant>>,
    last_error: Mutex<Option<String>>,
}

pub struct Convert {
    home: Vec<String>,
    yen: &'static str,
    refresh: Option<Duration>,
    shared: Arc<Shared>,
    waker: Option<Waker>,
    comma: bool,
    russian: bool,
}

impl Convert {
    fn new(home: Vec<String>, yen: &'static str, refresh_minutes: u64) -> Self {
        let rates = currency::load_cache().unwrap_or_default();
        let lang = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default();
        Self {
            home,
            yen,
            refresh: (refresh_minutes > 0).then(|| Duration::from_secs(refresh_minutes * 60)),
            shared: Arc::new(Shared {
                rates: Mutex::new(rates),
                fetching: AtomicBool::new(false),
                last_attempt: Mutex::new(None),
                last_error: Mutex::new(None),
            }),
            waker: None,
            comma: locale_uses_comma(),
            russian: lang.starts_with("ru"),
        }
    }

    /// Starts a background fetch when the rates are older than the refresh interval
    /// (and the last failed attempt was over five minutes ago).
    fn ensure_fresh(&self, from: &str, targets: &[String]) {
        let Some(refresh) = self.refresh else { return };
        let stale = {
            let r = self.shared.rates.lock().unwrap();
            r.fetched == 0
                || r.age() > refresh
                || !r.per_eur.contains_key(from)
                || targets.iter().any(|c| !r.per_eur.contains_key(c))
        };
        let recent_try = self
            .shared
            .last_attempt
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(300));
        if !stale || recent_try || self.shared.fetching.swap(true, Ordering::SeqCst) {
            return;
        }
        *self.shared.last_attempt.lock().unwrap() = Some(Instant::now());
        let shared = self.shared.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let old = shared.rates.lock().unwrap().clone();
            let t = Instant::now();
            match currency::fetch(&old) {
                Ok(new) => {
                    log::info!(
                        "{} exchange rates fetched in {:?}",
                        new.per_eur.len(),
                        t.elapsed()
                    );
                    currency::save_cache(&new);
                    *shared.rates.lock().unwrap() = new;
                    *shared.last_error.lock().unwrap() = None;
                }
                Err(e) => {
                    log::warn!("exchange rates: {e}");
                    *shared.last_error.lock().unwrap() = Some(e);
                }
            }
            shared.fetching.store(false, Ordering::SeqCst);
            if let Some(w) = waker {
                w();
            }
        });
    }

    fn fmt(&self, v: f64, precision: usize) -> String {
        format_number(v, precision, self.comma, true)
    }

    fn unit_name(&self, u: &units::Unit) -> &'static str {
        if self.russian { u.ru } else { u.en }
    }

    fn unit_rows(&self, amount: f64, from: &'static units::Unit, to: &[Thing]) -> Vec<Item> {
        let auto;
        let targets: Vec<&units::Unit> = if to.is_empty() {
            auto = units::by_id(from.auto);
            auto.into_iter().collect()
        } else {
            to.iter()
                .filter_map(|t| {
                    if let Thing::Unit(u) = t {
                        Some(*u)
                    } else {
                        None
                    }
                })
                .collect()
        };
        targets
            .into_iter()
            .filter_map(|t| {
                let v = units::convert(amount, from, t)?;
                // Temperatures read best with one decimal; the rest with 6 significant digits.
                let shown = if from.cat == units::Cat::Temperature {
                    format_number((v * 10.0).round() / 10.0, 10, self.comma, true)
                } else {
                    self.fmt(v, 6)
                };
                // Heights read as feet and inches: "6,16798 фт (6′2″)".
                let feet_inches = if t.id == "ft" && v > 0.0 && v < 100.0 {
                    let inches = (v * 12.0).round() as u64;
                    format!(" ({}′{}″)", inches / 12, inches % 12)
                } else {
                    String::new()
                };
                Some(Item::new(
                    format!("convert:{}:{}", from.id, t.id),
                    format!("{shown} {}{feet_inches}", self.unit_name(t)),
                    format!(
                        "{} {} → {} · Enter — скопировать",
                        self.fmt(amount, 10),
                        self.unit_name(from),
                        self.unit_name(t)
                    ),
                    Icon::Builtin("swap"),
                    Action::Copy(format_number(v, 6, false, false)),
                ))
            })
            .collect()
    }

    fn currency_rows(&self, amount: f64, from: &str, to: &[Thing]) -> Vec<Item> {
        let targets: Vec<String> = if to.is_empty() {
            self.home
                .iter()
                .filter(|c| c.as_str() != from)
                .cloned()
                .collect()
        } else {
            to.iter()
                .filter_map(|t| {
                    if let Thing::Cur(c) = t {
                        Some(c.to_string())
                    } else {
                        None
                    }
                })
                .collect()
        };
        self.ensure_fresh(from, &targets);
        let rates = self.shared.rates.lock().unwrap();
        let fetching = self.shared.fetching.load(Ordering::SeqCst);
        targets
            .iter()
            .map(|to| match rates.convert(amount, from, to) {
                Some(v) => {
                    let crypto = currency::CRYPTO.iter().any(|(c, _)| c == to);
                    // Money: two decimals; crypto and tiny sums: significant digits.
                    let precision = if crypto || v.abs() < 1.0 {
                        6
                    } else {
                        (v.abs().log10().floor() as usize + 1) + 2
                    };
                    let provenance = rates.attribution(from, to, self.russian);
                    Item::new(
                        format!("convert:{from}:{to}"),
                        format!("{} {}", self.fmt(v, precision), currency::sign(to)),
                        format!("{} {from} → {to} · {provenance}", self.fmt(amount, 10)),
                        Icon::Glyph(currency::sign(to)),
                        Action::Copy(format_number(v, precision, false, false)),
                    )
                }
                None => {
                    let why = if fetching {
                        "загружаю курсы…".to_owned()
                    } else {
                        self.shared.last_error.lock().unwrap().clone().map_or_else(
                            || "нет курса для этой валюты".to_owned(),
                            |e| format!("курсы недоступны: {e}"),
                        )
                    };
                    let mut item = Item::new(
                        format!("convert:{from}:{to}"),
                        format!("{from} → {to}"),
                        why,
                        Icon::Glyph(currency::sign(to)),
                        Action::None,
                    );
                    item.busy = fetching;
                    item
                }
            })
            .collect()
    }
}

impl Provider for Convert {
    fn id(&self) -> &'static str {
        "convert"
    }

    fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    fn answer(&mut self, query: &str) -> Vec<Item> {
        let known = {
            let r = self.shared.rates.lock().unwrap();
            r.per_eur
                .keys()
                .cloned()
                .collect::<std::collections::HashSet<String>>()
        };
        let look = Lookup {
            known_code: &|c| known.contains(c),
            yen: self.yen,
        };
        let Some(p) = parse::parse(query, &look) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for (from, to) in &p.pairs {
            match from {
                Thing::Unit(u) => rows.extend(self.unit_rows(p.amount, u, to)),
                Thing::Cur(c) => rows.extend(self.currency_rows(p.amount, c, to)),
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use currency::Source;

    fn conv() -> Convert {
        let mut c = Convert::new(vec!["RUB".into(), "USD".into(), "EUR".into()], "JPY", 0);
        let mut r = Rates {
            fetched: 1_700_000_000,
            ..Rates::default()
        };
        for (code, v, s) in [
            ("EUR", 1.0, Source::Ecb),
            ("USD", 1.1, Source::Ecb),
            ("JPY", 160.0, Source::Ecb),
            ("RUB", 99.0, Source::Cbr),
            ("GBP", 0.85, Source::Ecb),
        ] {
            r.per_eur.insert(code.into(), (v, s));
        }
        c.shared = Arc::new(Shared {
            rates: Mutex::new(r),
            fetching: AtomicBool::new(false),
            last_attempt: Mutex::new(None),
            last_error: Mutex::new(None),
        });
        c.comma = true;
        c.russian = true;
        c
    }

    fn titles(q: &str) -> Vec<String> {
        conv().answer(q).into_iter().map(|i| i.title).collect()
    }

    #[test]
    fn currency_rows() {
        assert_eq!(titles("100 рублей в доллар"), ["1,11 $"]);
        assert_eq!(titles("24 йен рубль"), ["14,85 ₽"]);
        assert_eq!(
            titles("100 usd"),
            ["9000 ₽", "90,91 €"],
            "home currencies minus the source"
        );
        assert_eq!(titles("500 рублей"), ["5,56 $", "5,05 €"]);
        let row = conv().answer("100 usd в rub").pop().unwrap();
        assert!(
            row.subtitle.starts_with("100 USD → RUB · ЕЦБ + ЦБ РФ, "),
            "{}",
            row.subtitle
        );
        assert_eq!(row.action, Action::Copy("9000".into()));
    }

    #[test]
    fn launcher_forms_with_mirror_timeout() {
        let r = currency::fetch_with(&Rates::default(), 1_797_724_800, |url| {
            let json = if url.contains("/v1/latest") {
                r#"{"date":"2026-12-18","base":"EUR","rates":{"USD":1.25}}"#
            } else if url.ends_with("/UAH?providers=NBU") {
                r#"{"date":"2026-12-19","base":"EUR","quote":"UAH","rate":50}"#
            } else if url.ends_with("/RUB?providers=CBR") {
                r#"{"date":"2026-12-18","base":"EUR","quote":"RUB","rate":100}"#
            } else {
                return Err("timeout".into());
            };
            Ok(json.into())
        })
        .unwrap();
        let mut c = conv();
        c.home = ["UAH", "USD", "EUR", "RUB"].map(str::to_owned).to_vec();
        *c.shared.rates.lock().unwrap() = r;
        let rows = c.answer("100 usd");
        let titles: Vec<_> = rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["4000 ₴", "80 €", "8000 ₽"]);
        assert_eq!(rows[0].subtitle, "100 USD → UAH · ЕЦБ + НБУ, 2026-12-18");
        assert_eq!(rows[2].subtitle, "100 USD → RUB · ЕЦБ + ЦБ РФ, 2026-12-18");
        let row = c.answer("100 usd to uah").pop().unwrap();
        assert_eq!(row.action, Action::Copy("4000".into()));
    }

    #[test]
    fn unit_rows() {
        assert_eq!(titles("5 km in mi"), ["3,10686 миль"]);
        assert_eq!(titles("30°C"), ["86 °F"]);
        assert_eq!(titles("10 км"), ["6,21371 миль"]);
        assert_eq!(titles("6'2 в метры"), ["1,8796 м"]);
        assert_eq!(titles("188 см в футах"), ["6,16798 фт (6′2″)"]);
        assert_eq!(
            titles("100 фунтов"),
            ["11\u{202f}647,06 ₽", "129,41 $", "117,65 €", "45,3592 кг"],
            "GBP and lb readings"
        );
    }

    #[test]
    fn missing_rate_row() {
        let rows = conv().answer("100 usd в kzt");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].action, Action::None);
        assert_eq!(rows[0].subtitle, "нет курса для этой валюты");
    }
}
