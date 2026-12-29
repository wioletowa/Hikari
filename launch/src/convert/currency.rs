//! Currency names and exchange rates. Rates are units per 1 EUR, from the ECB (via
//! frankfurter), the Bank of Russia (RUB and what the ECB lacks) and CoinGecko (crypto),
//! cached on disk and refreshed in the background.

use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

pub struct Currency {
    pub code: &'static str,
    pub symbols: &'static [&'static str],
    pub exact: &'static [&'static str],
    /// Word stems in any case form: "рубл" → рубль, рублей, рублях.
    pub stems: &'static [&'static str],
}

macro_rules! c {
    ($code:literal, [$($sym:literal),*], [$($e:literal),*], [$($s:literal),*]) => {
        Currency { code: $code, symbols: &[$($sym),*], exact: &[$($e),*], stems: &[$($s),*] }
    };
}

pub static CURRENCIES: &[Currency] = &[
    c!(
        "RUB",
        ["₽"],
        ["р", "руб", "rur", "ruble", "rubles", "rouble", "roubles"],
        ["рубл"]
    ),
    c!(
        "USD",
        ["$"],
        ["dollar", "dollars", "buck", "bucks"],
        ["доллар", "долл", "долар", "бакс"]
    ),
    c!("EUR", ["€"], ["евро", "эвро", "euro", "euros"], []),
    c!("GBP", ["£"], ["pound", "pounds", "quid"], ["фунт"]),
    c!("JPY", ["¥"], ["yen"], ["йен", "иен"]),
    c!("CNY", [], ["yuan", "rmb", "renminbi"], ["юан"]),
    c!("UAH", ["₴"], ["грн", "hryvnia", "hryvnias"], ["гривн", "гривен"]),
    c!("KZT", ["₸"], ["тенге", "тнг", "tenge"], []),
    c!("BYN", [], [], []),
    c!("PLN", [], ["zloty", "zlotys"], ["злот"]),
    c!("TRY", ["₺"], ["lira", "lire"], ["лир"]),
    c!("KRW", ["₩"], ["won"], ["вон"]),
    c!("INR", ["₹"], ["rupee", "rupees"], ["рупи"]),
    c!("CHF", [], ["franc", "francs"], ["франк"]),
    c!("GEL", ["₾"], ["лари", "lari"], []),
    c!("AMD", ["֏"], ["dram", "drams"], ["драм"]),
    c!("AED", [], ["dirham", "dirhams"], ["дирхам"]),
    c!("THB", ["฿"], ["бат", "бата", "баты", "батов", "батах", "baht"], []),
    c!("ILS", ["₪"], ["shekel", "shekels"], ["шекел"]),
    c!("CAD", [], [], []),
    c!("AUD", [], [], []),
    c!("HKD", [], [], []),
    c!("SGD", [], [], []),
    c!("NZD", [], [], []),
    c!(
        "BTC",
        ["₿"],
        ["btc", "bitcoin", "bitcoins"],
        ["биткоин", "биток"]
    ),
    c!("ETH", ["Ξ"], ["eth", "ether", "ethereum"], ["эфир"]),
    c!("CZK", [], ["koruna"], ["крон"]),
    c!("SEK", [], [], []),
    c!("NOK", [], [], []),
    c!("DKK", [], [], []),
    c!("MDL", [], ["лей", "лея", "леи", "леев", "леях"], []),
    c!("AZN", ["₼"], [], ["манат"]),
    c!("UZS", [], ["сум", "сума", "сумы", "сумов", "сумах"], []),
    c!("KGS", [], ["сом", "сома", "сомы", "сомов", "сомах"], []),
    c!("RSD", [], [], ["динар"]),
    c!("HUF", [], ["forint"], ["форинт"]),
    c!("VND", ["₫"], ["dong"], ["донг"]),
    c!("BRL", [], [], ["реал"]),
    c!("MXN", [], ["песо"], []),
];

/// Adjectives that turn a dollar (or ruble) into another country's.
static ADJECTIVES: &[(&str, &str, &str)] = &[
    ("канадск", "USD", "CAD"),
    ("canadian", "USD", "CAD"),
    ("австралийск", "USD", "AUD"),
    ("australian", "USD", "AUD"),
    ("гонконгск", "USD", "HKD"),
    ("сингапурск", "USD", "SGD"),
    ("новозеландск", "USD", "NZD"),
    ("американск", "USD", "USD"),
    ("белорусск", "RUB", "BYN"),
    ("швейцарск", "CHF", "CHF"),
    ("чешск", "CZK", "CZK"),
    ("шведск", "CZK", "SEK"),
    ("норвежск", "CZK", "NOK"),
    ("датск", "CZK", "DKK"),
];

/// CoinGecko ids of the crypto codes.
pub static CRYPTO: &[(&str, &str)] = &[("BTC", "bitcoin"), ("ETH", "ethereum")];

/// The currency a word names: a symbol, an ISO code, an alias or a stem.
pub fn lookup(
    word: &str,
    known_codes: &dyn Fn(&str) -> bool,
) -> Option<std::borrow::Cow<'static, str>> {
    if let Some(c) = CURRENCIES
        .iter()
        .find(|c| c.symbols.contains(&word) || c.exact.contains(&word))
    {
        return Some(c.code.into());
    }
    if word.len() == 3 && word.chars().all(|c| c.is_ascii_alphabetic()) {
        let up = word.to_ascii_uppercase();
        if let Some(c) = CURRENCIES.iter().find(|c| c.code == up) {
            return Some(c.code.into());
        }
        if known_codes(&up) {
            return Some(up.into());
        }
    }
    CURRENCIES
        .iter()
        .flat_map(|c| c.stems.iter().map(move |s| (s, c)))
        .filter(|(s, _)| word.starts_with(**s))
        .max_by_key(|(s, _)| s.chars().count())
        .map(|(_, c)| c.code.into())
}

/// The currency a word being typed most likely starts: "ев" → EUR, "грив" → UAH. The table
/// goes from the common ones to the rare; `skip` is the one being converted already.
pub fn guess(word: &str, skip: &str) -> Option<&'static str> {
    if word.is_empty() || !word.chars().all(char::is_alphabetic) {
        return None;
    }
    CURRENCIES
        .iter()
        .filter(|c| c.code != skip)
        .find(|c| {
            c.exact.iter().chain(c.stems).any(|n| n.starts_with(word))
                || c.code.to_lowercase().starts_with(word)
        })
        .map(|c| c.code)
}

/// `канадских` + USD → CAD.
pub fn adjective(word: &str, base: &str) -> Option<&'static str> {
    ADJECTIVES
        .iter()
        .find(|(a, b, _)| word.starts_with(a) && *b == base)
        .map(|(_, _, c)| *c)
}

/// The symbol to show after an amount, else the code.
pub fn sign(code: &str) -> String {
    CURRENCIES
        .iter()
        .find(|c| c.code == code)
        .and_then(|c| c.symbols.first())
        .map_or_else(|| code.to_owned(), |s| (*s).to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Ecb,
    Cbr,
    CoinGecko,
    Nbu,
}

impl Source {
    pub fn name(self, russian: bool) -> &'static str {
        match (self, russian) {
            (Self::Ecb, true) => "ЕЦБ",
            (Self::Ecb, false) => "ECB",
            (Self::Cbr, true) => "ЦБ РФ",
            (Self::Cbr, false) => "CBR",
            (Self::Nbu, true) => "НБУ",
            (Self::Nbu, false) => "NBU",
            (Self::CoinGecko, _) => "CoinGecko",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Rates {
    pub per_eur: HashMap<String, (f64, Source)>,
    /// Момент получения хотя бы одной актуальной котировки, для интервала опроса.
    pub fetched: u64,
    /// Дата котировки каждой валюты; у старого кэша она неизвестна.
    #[serde(default)]
    pub as_of: HashMap<String, u64>,
}

fn valid(v: f64) -> bool {
    v.is_finite() && v > 0.0
}

impl Rates {
    pub fn convert(&self, amount: f64, from: &str, to: &str) -> Option<f64> {
        let (a, _) = self.per_eur.get(from)?;
        let (b, _) = self.per_eur.get(to)?;
        let v = amount / a * b;
        (valid(*a) && valid(*b) && v.is_finite()).then_some(v)
    }

    /// EUR — общая база (ровно 1); у кросс-курса могут быть два источника.
    pub fn attribution(&self, from: &str, to: &str, russian: bool) -> String {
        let mut sources = Vec::new();
        let mut as_of = Some(u64::MAX);
        for code in [from, to].into_iter().filter(|c| *c != "EUR") {
            if let Some((_, source)) = self.per_eur.get(code) {
                let name = source.name(russian);
                if !sources.contains(&name) {
                    sources.push(name);
                }
            }
            as_of = as_of.zip(self.as_of.get(code)).map(|(a, b)| a.min(*b));
        }
        let date = as_of
            .filter(|d| *d != u64::MAX)
            .and_then(utc_date)
            .unwrap_or_else(|| {
                if russian {
                    "дата неизвестна".into()
                } else {
                    "date unknown".into()
                }
            });
        format!("{}, {date}", sources.join(" + "))
    }

    pub fn age(&self) -> Duration {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Duration::from_secs(now.saturating_sub(self.fetched))
    }
}

/// `$XDG_CACHE_HOME/hikari/rates.json`.
pub fn cache_path() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".cache")
        });
    base.join("hikari/rates.json")
}

pub fn load_cache() -> Option<Rates> {
    serde_json::from_str(&std::fs::read_to_string(cache_path()).ok()?).ok()
}

pub fn save_cache(r: &Rates) {
    let p = cache_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(r) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

const ECB: &str = "https://api.frankfurter.dev/v1/latest?base=EUR";
const CBR: &str = "https://www.cbr-xml-daily.ru/daily_json.js";
const UAH: &str = "https://api.frankfurter.dev/v2/rate/EUR/UAH?providers=NBU";
const RUB: &str = "https://api.frankfurter.dev/v2/rate/EUR/RUB?providers=CBR";
const DAY: u64 = 86400;

fn utc_date(at: u64) -> Option<String> {
    let at = libc::time_t::try_from(at).ok()?;
    // SAFETY: gmtime_r writes only to our tm.
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::gmtime_r(&at, &mut t) }.is_null() {
        return None;
    }
    Some(format!(
        "{:04}-{:02}-{:02}",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday
    ))
}

/// Проверяем дату источника, а не день загрузки: например, у ЦБ возможны длинные каникулы.
fn published(date: &str, now: u64) -> Option<u64> {
    let fields = date.as_bytes();
    if fields.len() != 10
        || fields[4] != b'-'
        || fields[7] != b'-'
        || !fields
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return None;
    }
    // SAFETY: timegm only normalizes this local tm; reject invalid dates via round-trip.
    let mut t: libc::tm = unsafe { std::mem::zeroed() };
    t.tm_year = date[..4].parse::<i32>().ok()? - 1900;
    t.tm_mon = date[5..7].parse::<i32>().ok()? - 1;
    t.tm_mday = date[8..].parse().ok()?;
    let at = u64::try_from(unsafe { libc::timegm(&mut t) }).ok()?;
    (utc_date(at).as_deref() == Some(date)
        && at / DAY <= now / DAY + 1
        && (now / DAY).saturating_sub(at / DAY) <= 14)
        .then_some(at)
}

#[derive(Deserialize)]
struct Ecb {
    base: String,
    date: String,
    rates: HashMap<String, f64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CbrValute {
    nominal: f64,
    value: f64,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Cbr {
    date: String,
    valute: HashMap<String, CbrValute>,
}
#[derive(Deserialize)]
struct Quote {
    base: String,
    quote: String,
    rate: f64,
    date: String,
}

pub fn fetch(old: &Rates) -> Result<Rates, String> {
    let agent = |secs| {
        crate::http::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(secs)))
            .build()
            .new_agent()
    };
    let (main, fallback) = (agent(8), agent(4));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    fetch_with(old, now, |url| {
        let agent = if matches!(url, RUB | UAH) {
            &fallback
        } else {
            &main
        };
        agent
            .get(url)
            .call()
            .and_then(|mut r| r.body_mut().read_to_string())
            .map_err(|e| e.to_string())
    })
}

pub(super) fn fetch_with(
    old: &Rates,
    now: u64,
    get: impl Fn(&str) -> Result<String, String>,
) -> Result<Rates, String> {
    let mut next = old.clone();
    let mut updated = std::collections::HashSet::new();
    let mut errors = Vec::new();
    fn read<T: serde::de::DeserializeOwned>(
        body: Result<String, String>,
        errors: &mut Vec<String>,
        name: &str,
    ) -> Option<T> {
        match body.and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string())) {
            Ok(x) => Some(x),
            Err(e) => {
                errors.push(format!("{name}: {e}"));
                None
            }
        }
    }
    let store = |rates: &mut Rates,
                 updated: &mut std::collections::HashSet<String>,
                 code: &str,
                 value: f64,
                 src: Source,
                 date: u64| {
        if code.len() != 3
            || !code.bytes().all(|b| b.is_ascii_uppercase())
            || !valid(value)
            || rates.as_of.get(code).is_some_and(|d| *d > date)
        {
            return;
        }
        rates.per_eur.insert(code.into(), (value, src));
        rates.as_of.insert(code.into(), date);
        updated.insert(code.to_owned());
    };
    if let Some(ecb) = read::<Ecb>(get(ECB), &mut errors, "ECB")
        && ecb.base == "EUR"
        && let Some(date) = published(&ecb.date, now)
    {
        for (code, v) in ecb.rates {
            if code != "EUR" {
                store(&mut next, &mut updated, &code, v, Source::Ecb, date);
            }
        }
    }
    if let Some(cbr) = read::<Cbr>(get(CBR), &mut errors, "CBR")
        && let Some(date) = cbr.date.split('T').next().and_then(|d| published(d, now))
    {
        let rub_per = |c: &CbrValute| {
            (valid(c.value) && valid(c.nominal))
                .then(|| c.value / c.nominal)
                .filter(|v| valid(*v))
        };
        if let Some(eur) = cbr.valute.get("EUR").and_then(rub_per) {
            store(&mut next, &mut updated, "RUB", eur, Source::Cbr, date);
            for (code, c) in &cbr.valute {
                if code == "EUR"
                    || code == "RUB"
                    || matches!(next.per_eur.get(code), Some((_, Source::Ecb)))
                {
                    continue;
                }
                if let Some(r) = rub_per(c) {
                    store(&mut next, &mut updated, code, eur / r, Source::Cbr, date);
                }
            }
        }
    }
    // ECB не публикует эти валюты. Обходим недоступное зеркало только для пропущенных пар.
    for (code, url, source) in [("UAH", UAH, Source::Nbu), ("RUB", RUB, Source::Cbr)] {
        if !updated.contains(code)
            && let Some(q) = read::<Quote>(get(url), &mut errors, code)
            && q.base == "EUR"
            && q.quote == code
            && let Some(date) = published(&q.date, now)
        {
            store(&mut next, &mut updated, code, q.rate, source, date);
        }
    }
    let ids = CRYPTO
        .iter()
        .map(|(_, id)| *id)
        .collect::<Vec<_>>()
        .join(",");
    let url = format!("https://api.coingecko.com/api/v3/simple/price?ids={ids}&vs_currencies=eur");
    if let Some(prices) =
        read::<HashMap<String, HashMap<String, f64>>>(get(&url), &mut errors, "CoinGecko")
    {
        for (code, id) in CRYPTO {
            if let Some(v) = prices
                .get(*id)
                .and_then(|p| p.get("eur"))
                .filter(|v| valid(**v))
            {
                store(
                    &mut next,
                    &mut updated,
                    code,
                    1.0 / v,
                    Source::CoinGecko,
                    now,
                );
            }
        }
    }
    if updated.is_empty() {
        return Err(if errors.is_empty() {
            "нет актуальных курсов".into()
        } else {
            errors.join("; ")
        });
    }
    if !errors.is_empty() {
        log::warn!("some rate sources failed: {}", errors.join("; "));
    }
    // Сама база не является источником котировки: EUR→EUR всегда 1, даже без ECB.
    let src = next
        .per_eur
        .get("EUR")
        .map(|(_, s)| *s)
        .unwrap_or(Source::Ecb);
    next.per_eur.insert("EUR".into(), (1.0, src));
    next.fetched = now;
    Ok(next)
}

/// "21.11 12:00" in local time.
pub fn local_time(unix: u64) -> String {
    let t = unix as libc::time_t;
    // SAFETY: localtime_r only writes into the tm we own.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return String::new();
    }
    format!(
        "{:02}.{:02} {:02}:{:02}",
        tm.tm_mday,
        tm.tm_mon + 1,
        tm.tm_hour,
        tm.tm_min
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let none = |_: &str| false;
        for (w, c) in [
            ("рублей", "RUB"),
            ("рублях", "RUB"),
            ("р", "RUB"),
            ("₽", "RUB"),
            ("долларов", "USD"),
            ("баксов", "USD"),
            ("$", "USD"),
            ("евро", "EUR"),
            ("€", "EUR"),
            ("йен", "JPY"),
            ("иены", "JPY"),
            ("юаней", "CNY"),
            ("usd", "USD"),
            ("eur", "EUR"),
            ("гривен", "UAH"),
            ("биткоинов", "BTC"),
            ("фунтов", "GBP"),
        ] {
            assert_eq!(lookup(w, &none).as_deref(), Some(c), "{w}");
        }
        assert_eq!(lookup("sek", &|c| c == "SEK").as_deref(), Some("SEK"));
        assert_eq!(lookup("abc", &none), None);
        assert_eq!(lookup("мир", &none), None);
        assert_eq!(adjective("канадских", "USD"), Some("CAD"));
        assert_eq!(adjective("белорусских", "RUB"), Some("BYN"));
        assert_eq!(adjective("канадских", "RUB"), None);
    }

    /// Hits the real APIs: `cargo test -p dart-convert -- --ignored live_fetch --nocapture`.
    #[test]
    #[ignore]
    fn live_fetch() {
        let r = fetch(&Rates::default()).unwrap();
        for code in ["EUR", "USD", "RUB", "JPY", "KZT", "UAH", "BTC", "ETH"] {
            let (v, s) = r.per_eur[code];
            println!("1 EUR = {v} {code} ({s:?})");
        }
        let usd_rub = r.convert(1.0, "USD", "RUB").unwrap();
        println!(
            "1 USD = {usd_rub} RUB, source {:?}",
            r.attribution("USD", "RUB", true)
        );
        assert!(usd_rub > 30.0 && usd_rub < 300.0);
    }

    const NOW: u64 = 1_797_724_800;
    const ECB_DATA: &str = r#"{"date":"2026-12-18","base":"EUR","rates":{"USD":1.25}}"#;
    const MIRROR: &str = r#"{"Date":"2026-12-19T11:30:00+03:00","Valute":{"EUR":{"Value":100,"Nominal":1},"UAH":{"Value":20,"Nominal":10},"USD":{"Value":80,"Nominal":1}}}"#;
    const GOOD: &str = r#"{"date":"2026-12-18","base":"EUR","quote":"UAH","rate":48}"#;
    fn fixtures(r: &Rates, data: &[(&str, &str)]) -> Result<Rates, String> {
        fetch_with(r, NOW, |u| {
            data.iter()
                .find(|(k, _)| *k == u)
                .map(|(_, v)| v.to_string())
                .ok_or_else(|| "timeout".into())
        })
    }
    #[test]
    fn primary_values_win_and_no_fallback_is_requested() {
        let r = fetch_with(&Rates::default(), NOW, |url| match url {
            ECB => Ok(ECB_DATA.into()),
            CBR => Ok(MIRROR.into()),
            UAH | RUB => panic!("unnecessary fallback"),
            _ => Err("timeout".into()),
        })
        .unwrap();
        assert_eq!(r.per_eur["UAH"], (50., Source::Cbr));
        assert_eq!(r.per_eur["RUB"], (100., Source::Cbr));
        assert_eq!(r.per_eur["USD"], (1.25, Source::Ecb));
    }
    #[test]
    fn missing_primary_value_does_not_skip_other_currency() {
        let cbr = MIRROR.replace(r#""Value":20,"Nominal":10"#, r#""Value":20,"Nominal":0"#);
        let r = fixtures(&Rates::default(), &[(CBR, &cbr), (UAH, GOOD)]).unwrap();
        assert_eq!(r.per_eur["RUB"], (100., Source::Cbr));
        assert_eq!(r.per_eur["UAH"], (48., Source::Nbu));
        assert_eq!(r.convert(1., "EUR", "UAH"), Some(48.));
    }
    #[test]
    fn reject_stale_misdirected_invalid_and_empty_without_losing_cache() {
        let old = fixtures(&Rates::default(), &[(ECB, ECB_DATA), (CBR, MIRROR)]).unwrap();
        for bad in [
            GOOD.replace("UAH", "RUB"),
            GOOD.replace("EUR", "GBP"),
            GOOD.replace("2026-12-18", "2022-03-01"),
            GOOD.replace("2026-12-18", "2026-99-99"),
            GOOD.replace("2026-12-18", "2027-01-01"),
            GOOD.replace(":48", ":0"),
            GOOD.replace(":48", ":-3"),
            GOOD.to_owned(),
        ] {
            let r = fixtures(&old, &[(ECB, ECB_DATA), (UAH, &bad)]).unwrap();
            assert_eq!(r.per_eur["UAH"], old.per_eur["UAH"]);
            assert_eq!(r.as_of["UAH"], old.as_of["UAH"]);
            assert!(fixtures(&old, &[(UAH, &bad)]).is_err());
        }
        let missing = fixtures(&Rates::default(), &[(ECB, ECB_DATA)]).unwrap();
        assert_eq!(missing.convert(1., "USD", "UAH"), None);
        assert!(fixtures(&old, &[]).is_err());
        assert!(
            fixtures(
                &old,
                &[(ECB, r#"{"date":"2026-12-18","base":"EUR","rates":{}}"#)]
            )
            .is_err()
        );
    }
    #[test]
    fn old_cache_migrates_without_fabricating_quote_dates() {
        let old: Rates =
            serde_json::from_str(r#"{"per_eur":{"RUB":[81,"Cbr"]},"fetched":1000}"#).unwrap();
        let r = fixtures(&old, &[(ECB, ECB_DATA)]).unwrap();
        assert_eq!(r.fetched, NOW);
        assert_eq!(
            r.attribution("USD", "RUB", false),
            "ECB + CBR, date unknown"
        );
        let round: Rates = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(r.as_of, round.as_of);
        assert_eq!(r.per_eur, round.per_eur);
    }

    #[test]
    fn cross_rates() {
        let mut r = Rates::default();
        r.per_eur.insert("EUR".into(), (1.0, Source::Ecb));
        r.per_eur.insert("USD".into(), (1.1, Source::Ecb));
        r.per_eur.insert("RUB".into(), (99.0, Source::Cbr));
        assert!((r.convert(110.0, "USD", "EUR").unwrap() - 100.0).abs() < 1e-9);
        assert!((r.convert(1.0, "USD", "RUB").unwrap() - 90.0).abs() < 1e-9);
        assert!(r.attribution("USD", "EUR", true).starts_with("ЕЦБ, "));
        assert!(
            r.attribution("USD", "RUB", true)
                .starts_with("ЕЦБ + ЦБ РФ, ")
        );
        assert!(r.convert(1.0, "USD", "XXX").is_none());
    }
}
