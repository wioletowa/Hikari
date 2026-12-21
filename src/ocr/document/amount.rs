// Цена/величина может не содержать букв и всё равно быть полным полем.
// Голые числа, проценты и счётчики не поднимаем в блоки перевода.
use super::{Row, Token};

fn decimal(s: &str) -> bool {
    let s = s.trim().trim_start_matches(['-', '−', '+']);
    if s.is_empty() || s.len() > 25 {
        return false;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    // Десятичный разделитель зависит от языка. Пробелы/запятые/точки
    // между тысячами допустимы только в группах ровно по три.
    let thousands = |s: &str| {
        let mut groups = s.split([' ', '\u{a0}', '\u{202f}', ',', '.']);
        let Some(first) = groups.next().filter(|s| digits(s) && s.len() <= 3) else {
            return false;
        };
        !first.is_empty() && groups.all(|g| digits(g) && g.len() == 3)
    };
    if digits(s) {
        return true;
    }
    if let Some((whole, fraction)) = s.rsplit_once([',', '.']) {
        if fraction.len() <= 3 && digits(fraction) && (digits(whole) || thousands(whole)) {
            return true;
        }
    }
    thousands(s)
}
fn amount(s: &str) -> bool {
    const MONEY: &[&str] = &[
        "€", "$", "£", "¥", "₽", "₴", "₺", "₹", "₩", "USD", "EUR", "RUB", "GBP", "JPY", "UAH",
        "CAD", "AUD", "CHF", "PLN",
    ];
    const UNITS: &[&str] = &[
        "mm", "cm", "km", "kg", "mg", "g", "ml", "mL", "L", "ms", "min", "W", "kW", "V", "Hz",
        "kHz", "MHz", "kWh", "°C", "°F", "кг", "мг", "г", "мл", "л", "мм", "см", "км", "Вт", "кВт",
        "Гц", "МГц", "°С",
    ];
    MONEY
        .iter()
        .any(|m| s.strip_prefix(m).is_some_and(decimal) || s.strip_suffix(m).is_some_and(decimal))
        || UNITS.iter().any(|u| s.strip_suffix(u).is_some_and(decimal))
}

fn well_read(t: &Token) -> bool {
    t.conf >= 70.0
}
fn label(t: &Token) -> bool {
    t.conf >= 70.
        && !super::link(&t.text)
        && t.text.chars().filter(|c| c.is_alphabetic()).count() >= 3
        && !amount(&t.text)
}

pub(super) fn contextual(words: &[Token], neighbors: [Option<&Row>; 2], h: i32) -> Vec<bool> {
    let mut matched = vec![false; words.len()];
    if !words
        .iter()
        .any(|w| w.text.bytes().any(|b| b.is_ascii_digit()))
    {
        return matched;
    }
    let label_row =
        neighbors.map(|r| r.filter(|r| r.words.iter().filter(|t| label(t)).count() >= 2));
    let span = |r: &Row| r.bounds();
    let near = |a: crate::gfx::R, b: crate::gfx::R| {
        let dy = (b.y - a.bottom()).max(a.y - b.bottom());
        let dx = (b.x - a.right()).max(a.x - b.right());
        dy <= h * 5 / 2 && dx <= h
    };
    let adjacent = |a: &Token, b: &Token| {
        b.bbox.x - a.bbox.right() <= h * 5 / 4
            && a.bbox.bottom().min(b.bbox.bottom()) > a.bbox.y.max(b.bbox.y)
    };
    for i in 0..words.len() {
        if matched[i] || !well_read(&words[i]) {
            continue;
        }
        for j in (i + 1..=(i + 4).min(words.len())).rev() {
            let pair = &words[i..j];
            if pair.iter().all(well_read)
                && pair.windows(2).all(|p| adjacent(&p[0], &p[1]))
                && valid(pair)
            {
                let b = pair.iter().map(|t| t.bbox).reduce(super::union).unwrap();
                // Подпись того же ряда либо полноценная соседняя строка,
                // стоящая над/под этим полем. Нет автоматического объединения колонок.
                let same_row = words.iter().enumerate().any(|(i, w)| {
                    !matched[i] && label(w) && b.bottom().min(w.bbox.bottom()) > b.y.max(w.bbox.y)
                });
                if same_row || label_row.iter().flatten().any(|r| near(b, span(r))) {
                    matched[i..j].fill(true);
                    break;
                }
            }
        }
    }
    matched
}
pub(super) fn valid(words: &[Token]) -> bool {
    !words.is_empty()
        && words.len() <= 4
        && amount(
            &words
                .iter()
                .map(|t| t.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        )
}
