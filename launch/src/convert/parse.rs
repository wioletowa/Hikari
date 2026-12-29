//! Free-form conversion queries in Russian and English:
//! `[сколько [будет]] <amount> <unit> [connector] [<target>[, <target>…]]`, with case
//! forms, symbols before or after the number, and no connector at all ("24 йен рубль").
//! A currency is guessed from its first letters ("100 рублей в ев"), and without an amount
//! it is one ("рубли в евро", "курс доллара").
//! Any word that is not part of that grammar makes it not a conversion.

use super::{
    currency,
    units::{self, Unit},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    Cur(std::borrow::Cow<'static, str>),
    Unit(&'static Unit),
}

impl Thing {
    fn compatible(&self, other: &Thing) -> bool {
        match (self, other) {
            (Thing::Cur(a), Thing::Cur(b)) => a != b,
            (Thing::Unit(a), Thing::Unit(b)) => a.cat == b.cat && a.id != b.id,
            _ => false,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub amount: f64,
    /// Each reading of the source with its targets; empty targets mean "the usual ones".
    /// "100 фунтов" has two readings: GBP and lb.
    pub pairs: Vec<(Thing, Vec<Thing>)>,
}

const FILLERS: &[&str] = &[
    "сколько",
    "будет",
    "это",
    "how",
    "much",
    "many",
    "is",
    "what",
    "convert",
    "конвертируй",
    "конвертировать",
    "переведи",
    "перевести",
    "перевод",
    "обменять",
    "обменяй",
    "поменять",
    RATE,
];
/// Asks for the price of one: needs neither an amount nor a target.
const RATE: &str = "курс";
const CONNECTORS: &[&str] = &["в", "во", "на", "к", "to", "in", "into", "as"];

pub struct Lookup<'a> {
    /// ISO codes the rate sources know beyond the built-in table.
    pub known_code: &'a dyn Fn(&str) -> bool,
    /// What "¥" means: JPY or CNY.
    pub yen: &'static str,
}

impl Lookup<'_> {
    fn things(&self, word: &str) -> Vec<Thing> {
        let mut out = Vec::new();
        // "руб." and "долл."
        let word = match word.strip_suffix('.') {
            Some(w) if !w.is_empty() && units::lookup(word).is_none() => w,
            _ => word,
        };
        if let Some(c) = currency::lookup(word, self.known_code) {
            out.push(Thing::Cur(if word == "¥" { self.yen.into() } else { c }));
        }
        if let Some(u) = units::lookup(word) {
            out.push(Thing::Unit(u));
        }
        out
    }

    /// One unit or currency starting at `t[i]`, with how many words it took:
    /// "канадских долларов", "fl oz", "градусов по фаренгейту".
    fn read(&self, t: &[String], i: usize) -> Option<(Vec<Thing>, usize)> {
        let w = t.get(i)?;
        if let Some(next) = t.get(i + 1) {
            for base in self.things(next) {
                if let Thing::Cur(code) = base
                    && let Some(c) = currency::adjective(w, &code)
                {
                    return Some((vec![Thing::Cur(c.into())], 2));
                }
            }
            if next.starts_with("стерлинг") && self.things(w).contains(&Thing::Cur("GBP".into())) {
                return Some((vec![Thing::Cur("GBP".into())], 2));
            }
            if w == "fl" && (next == "oz" || next == "oz.") {
                return Some((vec![Thing::Unit(units::by_id("floz")?)], 2));
            }
            if w.starts_with("градус")
                && next == "по"
                && let Some(u) = t
                    .get(i + 2)
                    .and_then(|s| units::lookup(s))
                    .filter(|u| u.cat == units::Cat::Temperature)
            {
                return Some((vec![Thing::Unit(u)], 3));
            }
        }
        let things = self.things(w);
        (!things.is_empty()).then_some((things, 1))
    }
}

/// Enough letters to guess the currency from, when nothing around says that it is one.
fn telling(w: &str) -> bool {
    w.chars().count() >= if w.is_ascii() { 3 } else { 2 }
}

/// Splits into words: lowercase, numbers apart from letters and symbols ("100usd",
/// "$100", "30°c" → "30 °c"), arrows as connectors, commas between targets as words.
fn tokens(q: &str) -> Vec<String> {
    let q = q
        .to_lowercase()
        .replace("->", " в ")
        .replace('→', " в ")
        .replace('=', " в ");
    let symbol = |c: char| "$€£¥₽₴₸₩₹₺₾֏฿₪₿Ξ".contains(c);
    let mut spaced = String::new();
    let mut prev: Option<char> = None;
    for c in q.chars() {
        if let Some(p) = prev {
            let digitish = |c: char| c.is_ascii_digit() || c == '.' || c == '_';
            let boundary = (digitish(p) && !digitish(c) && c != ',' && !c.is_whitespace())
                || (!digitish(p) && p != ',' && !p.is_whitespace() && c.is_ascii_digit())
                || symbol(c)
                || symbol(p);
            // "2,5" stays one number; "rub," splits the comma off.
            let comma_split =
                (c == ',' && !p.is_ascii_digit()) || (p == ',' && !c.is_ascii_digit());
            if boundary || comma_split {
                spaced.push(' ');
            }
        }
        spaced.push(c);
        prev = Some(c);
    }
    spaced
        .split_whitespace()
        .flat_map(|w| {
            // A trailing comma after a number ("100, eur") is a separator too.
            match w.strip_suffix(',') {
                Some(head) if !head.is_empty() => vec![head.to_owned(), ",".to_owned()],
                _ => vec![w.to_owned()],
            }
        })
        .collect()
}

fn number(w: &str) -> Option<f64> {
    if !w.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    w.replace('_', "")
        .replace(',', ".")
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

fn multiplier(w: &str) -> Option<f64> {
    match w {
        "k" | "к" | "тыс" | "тыс." | "thousand" | "thousands" => Some(1e3),
        "млн" | "mln" | "million" | "millions" => Some(1e6),
        "млрд" | "billion" | "billions" => Some(1e9),
        w if w.starts_with("тысяч") => Some(1e3),
        w if w.starts_with("миллион") => Some(1e6),
        w if w.starts_with("миллиард") => Some(1e9),
        _ => None,
    }
}

pub fn parse(q: &str, look: &Lookup) -> Option<Parsed> {
    let t = tokens(q);
    let mut i = 0;
    let mut rate = false;
    while t.get(i).is_some_and(|w| FILLERS.contains(&w.as_str())) {
        rate |= t[i] == RATE;
        i += 1;
    }

    // A symbol before the number: "$100".
    let mut from: Option<Vec<Thing>> = None;
    if let Some(w) = t.get(i)
        && number(w).is_none()
        && w.chars().count() == 1
        && let Some(c) = currency::lookup(w, look.known_code)
        && t.get(i + 1).and_then(|n| number(n)).is_some()
    {
        from = Some(vec![Thing::Cur(if w == "¥" {
            look.yen.into()
        } else {
            c
        })]);
        i += 1;
    }

    let counted = number(t.get(i)?);
    let mut amount = counted.unwrap_or(1.0);
    i += usize::from(counted.is_some());
    // Digit groups: "1 000 000".
    while counted.is_some()
        && amount.fract() == 0.0
        && t.get(i)
            .is_some_and(|w| w.len() == 3 && w.bytes().all(|b| b.is_ascii_digit()))
    {
        amount = amount * 1000.0 + number(&t[i])?;
        i += 1;
    }
    // "1k usd", "2,5 млн рублей"; but "300 k" alone is kelvin.
    if counted.is_some()
        && let Some(m) = t.get(i).and_then(|w| multiplier(w))
        && look.read(&t, i + 1).is_some()
    {
        amount *= m;
        i += 1;
    }

    let mut from = match from {
        Some(f) => f,
        None => {
            let (things, n) = look.read(&t, i).or_else(|| {
                let w = t.get(i).filter(|w| w.chars().count() >= 3)?;
                Some((vec![Thing::Cur(currency::guess(w, "")?.into())], 1))
            })?;
            i += n;
            things
        }
    };
    // Without an amount only money makes sense.
    if counted.is_none() {
        from.retain(|f| matches!(f, Thing::Cur(_)));
        if from.is_empty() {
            return None;
        }
    }

    // A second, smaller part of the same quantity: "6'2", "6 ft 2 in", "1 м 80 см",
    // "5 lb 3 oz". After feet a bare number is inches.
    if let Some(big) = from.iter().find_map(|f| {
        if let Thing::Unit(u) = f {
            Some(*u)
        } else {
            None
        }
    }) && let Some(n) = t.get(i).and_then(|w| number(w))
    {
        let small = look.read(&t, i + 1).and_then(|(things, k)| {
            things.into_iter().find_map(|x| match x {
                Thing::Unit(u) if u.cat == big.cat && u.factor < big.factor => Some((u, k)),
                _ => None,
            })
        });
        let ends = |j: usize| t.get(j).is_none_or(|w| CONNECTORS.contains(&w.as_str()));
        match small {
            Some((u, k)) => {
                amount += n * u.factor / big.factor;
                i += 1 + k;
                from = vec![Thing::Unit(big)];
            }
            None if big.id == "ft" && ends(i + 1) => {
                amount += n / 12.0;
                i += 1;
                from = vec![Thing::Unit(big)];
            }
            None => {}
        }
    }

    let named = t.get(i).is_some_and(|w| CONNECTORS.contains(&w.as_str()));
    i += usize::from(named);
    // "100 usd в" while still typing shows the usual ones; a lone "рубли" is just a word.
    if i >= t.len() && counted.is_none() && !rate {
        return None;
    }
    let source = from.iter().find_map(|f| match f {
        Thing::Cur(c) => Some(c.clone()),
        Thing::Unit(_) => None,
    });
    let mut targets: Vec<Thing> = Vec::new();
    while i < t.len() {
        let w = t[i].as_str();
        if w == "," || w == "и" || w == "and" {
            i += 1;
            continue;
        }
        let read = look.read(&t, i);
        let fits = read
            .as_ref()
            .is_some_and(|(things, _)| things.iter().any(|x| from.iter().any(|f| f.compatible(x))));
        // After "100 рублей в" one letter is enough, elsewhere it has to look like a name.
        let guessed = source
            .as_ref()
            .filter(|_| !fits && (telling(w) || named && counted.is_some()))
            .and_then(|s| currency::guess(w, s));
        if let Some(c) = guessed {
            targets.push(Thing::Cur(c.into()));
            i += 1;
            continue;
        }
        let (things, n) = read?;
        targets.extend(things);
        i += n;
    }

    let pairs: Vec<(Thing, Vec<Thing>)> = if targets.is_empty() {
        from.into_iter().map(|f| (f, Vec::new())).collect()
    } else {
        from.into_iter()
            .filter_map(|f| {
                let to: Vec<Thing> = targets
                    .iter()
                    .filter(|t| f.compatible(t))
                    .cloned()
                    .collect();
                (!to.is_empty()).then_some((f, to))
            })
            .collect()
    };
    (!pairs.is_empty()).then_some(Parsed { amount, pairs })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look() -> Lookup<'static> {
        Lookup {
            known_code: &|c| c == "SEK",
            yen: "JPY",
        }
    }

    /// "100 USD -> RUB, EUR" style summary of a parse, for compact assertions.
    fn p(q: &str) -> Option<String> {
        let r = parse(q, &look())?;
        let name = |t: &Thing| match t {
            Thing::Cur(c) => c.to_string(),
            Thing::Unit(u) => u.id.to_owned(),
        };
        let pairs: Vec<String> = r
            .pairs
            .iter()
            .map(|(f, to)| {
                format!(
                    "{} -> {}",
                    name(f),
                    to.iter().map(name).collect::<Vec<_>>().join(",")
                )
            })
            .collect();
        Some(format!("{} {}", r.amount, pairs.join(" | ")))
    }

    #[test]
    fn spec_examples_currency() {
        assert_eq!(p("100 рублей в доллар").as_deref(), Some("100 RUB -> USD"));
        assert_eq!(p("24 йен рубль").as_deref(), Some("24 JPY -> RUB"));
        assert_eq!(p("100 usd to eur").as_deref(), Some("100 USD -> EUR"));
        assert_eq!(p("100 usd в eur").as_deref(), Some("100 USD -> EUR"));
        assert_eq!(p("100$ eur").as_deref(), Some("100 USD -> EUR"));
        assert_eq!(p("$100").as_deref(), Some("100 USD -> "));
        assert_eq!(
            p("сколько будет 100 долларов в рублях").as_deref(),
            Some("100 USD -> RUB")
        );
        assert_eq!(
            p("100 usd в rub, eur, kzt").as_deref(),
            Some("100 USD -> RUB,EUR,KZT")
        );
        assert_eq!(
            p("100 usd в rub и eur").as_deref(),
            Some("100 USD -> RUB,EUR")
        );
        assert_eq!(p("1к usd").as_deref(), Some("1000 USD -> "));
        assert_eq!(p("2,5 млн рублей").as_deref(), Some("2500000 RUB -> "));
        assert_eq!(p("1 000 рублей").as_deref(), Some("1000 RUB -> "));
        assert_eq!(p("100usd->rub").as_deref(), Some("100 USD -> RUB"));
        assert_eq!(
            p("50 канадских долларов в рублях").as_deref(),
            Some("50 CAD -> RUB")
        );
        assert_eq!(p("10 sek в eur").as_deref(), Some("10 SEK -> EUR"));
        assert_eq!(p("0.5 btc в usd").as_deref(), Some("0.5 BTC -> USD"));
        assert_eq!(p("¥500").as_deref(), Some("500 JPY -> "));
    }

    #[test]
    fn spec_examples_units() {
        assert_eq!(p("5 km in mi").as_deref(), Some("5 km -> mi"));
        assert_eq!(p("5 км в милях").as_deref(), Some("5 km -> mi"));
        assert_eq!(p("30c to f").as_deref(), Some("30 c -> f"));
        assert_eq!(p("2 л в галлонах").as_deref(), Some("2 l -> gal"));
        assert_eq!(p("180 см в футах").as_deref(), Some("180 cm -> ft"));
        assert_eq!(p("10 км").as_deref(), Some("10 km -> "));
        assert_eq!(p("30°C").as_deref(), Some("30 c -> "));
        assert_eq!(p("30 градусов").as_deref(), Some("30 c -> "));
        assert_eq!(
            p("100 градусов по фаренгейту").as_deref(),
            Some("100 f -> ")
        );
        assert_eq!(p("6 ft").as_deref(), Some("6 ft -> "));
        assert_eq!(
            p("10 in").as_deref(),
            Some("10 in -> "),
            "in right after the number is inches"
        );
        assert_eq!(p("12 fl oz в мл").as_deref(), Some("12 floz -> ml"));
        assert_eq!(
            p("300 k").as_deref(),
            Some("300 k -> "),
            "k alone is kelvin"
        );
    }

    #[test]
    fn compound_quantities() {
        let ft = |q: &str| parse(q, &look()).map(|r| (r.amount * 1e6).round() / 1e6);
        assert_eq!(ft("6'2 в метры"), Some(6.166667));
        assert_eq!(ft("6'2\""), Some(6.166667));
        assert_eq!(ft("6′2″"), Some(6.166667));
        assert_eq!(ft("6 ft 2 in to m"), Some(6.166667));
        assert_eq!(ft("6 футов 2 дюйма"), Some(6.166667));
        assert_eq!(ft("5'"), Some(5.0));
        assert_eq!(ft("1 м 80 см"), Some(1.8));
        assert_eq!(ft("5 lb 8 oz"), Some(5.5));
        assert_eq!(
            p("6 фунтов 8 унций").as_deref(),
            Some("6.5 lb -> "),
            "the mass reading wins over money"
        );
        assert_eq!(
            p("6'2 в метры").as_deref(),
            Some("6.166666666666667 ft -> m")
        );
        assert_eq!(
            p("5 km 3"),
            None,
            "a bare number only means inches after feet"
        );
        assert_eq!(p("100 usd 2"), None);
    }

    #[test]
    fn ambiguity() {
        assert_eq!(
            p("100 фунтов").as_deref(),
            Some("100 GBP ->  | lb -> "),
            "both readings"
        );
        assert_eq!(p("100 фунтов в кг").as_deref(), Some("100 lb -> kg"));
        assert_eq!(p("100 usd в фунты").as_deref(), Some("100 USD -> GBP"));
        assert_eq!(p("100 usd в км"), None, "nothing compatible");
    }

    #[test]
    fn a_currency_is_guessed_from_its_first_letters() {
        for (q, to) in [
            ("100 рублей в ев", "100 RUB -> EUR"),
            ("100 рублей в е", "100 RUB -> EUR"),
            ("100 рублей ев", "100 RUB -> EUR"),
            ("100 руб. в дол", "100 RUB -> USD"),
            ("100 рублей в г", "100 RUB -> UAH"),
            ("100 рублей в грив", "100 RUB -> UAH"),
            ("100 грив в руб", "100 UAH -> RUB"),
            ("100 гри", "100 UAH -> "),
            ("500 грн в евро", "500 UAH -> EUR"),
            ("100 гривен", "100 UAH -> "),
            ("100 usd to eu", "100 USD -> EUR"),
            ("100 usd в rub, ев", "100 USD -> RUB,EUR"),
            ("100 usd в", "100 USD -> "),
            ("100 доларов в рубли", "100 USD -> RUB"),
            ("50 фунтов стерлингов в евро", "50 GBP -> EUR"),
            ("200 шведских крон в евро", "200 SEK -> EUR"),
            ("переведи 100 рублей в евро", "100 RUB -> EUR"),
        ] {
            assert_eq!(p(q).as_deref(), Some(to), "{q}");
        }
    }

    #[test]
    fn without_an_amount_it_is_one() {
        assert_eq!(p("рубли в ев").as_deref(), Some("1 RUB -> EUR"));
        assert_eq!(p("usd в rub").as_deref(), Some("1 USD -> RUB"));
        assert_eq!(p("usd uah").as_deref(), Some("1 USD -> UAH"));
        assert_eq!(p("курс доллара").as_deref(), Some("1 USD -> "));
        assert_eq!(p("курс евро к гривне").as_deref(), Some("1 EUR -> UAH"));
    }

    #[test]
    fn not_conversions() {
        for q in [
            "zen",
            "100",
            "firefox 2",
            "2+2",
            "привет in english",
            "100 usd мир",
            "рубли",
            "рубли в",
            "usd",
            "рубли в банке",
            "try to do",
            "5 минут",
            "3 ли",
            "5 км в кг",
        ] {
            assert_eq!(p(q), None, "{q}");
        }
    }
}
