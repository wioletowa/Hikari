//! Translation requests in natural language. Any of these works:
//!
//! | pattern                          | example                         |
//! |----------------------------------|---------------------------------|
//! | `<text> in/to/into <language>`   | `привет in english`             |
//! | `<text> на <language>`           | `рычаг на латышском`            |
//! | `<text> по-<language>ски`        | `спасибо по-немецки`            |
//! | `как будет <text> на <language>` | `как будет «кошка» на японском` |
//! | `переведи <text> [на <lang>]`    | `переведи доброе утро на испанский` |
//! | `перевод <text>`, `translate <text>` | default target              |
//! | `<text> -> <code>`, `<code>: <text>` | `good night -> lv`, `de: hallo` |
//! | `tr <text> [<code>]`             | `tr cat lv`                     |

use super::languages::{self, Lang};

#[derive(Debug, PartialEq)]
pub struct Request {
    pub text: String,
    /// None: pick by the text (Cyrillic → default target, else the fallback one).
    pub to: Option<&'static Lang>,
}

pub fn parse(q: &str) -> Option<Request> {
    let q = q.trim();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    let lower = q.to_lowercase();

    // `de: hallo`
    if let Some((code, text)) = q.split_once(':')
        && code.len() == 2
        && let Some(l) = languages::by_code(code)
    {
        return req(text, Some(l));
    }
    // `good night -> lv`
    if let Some((text, code)) = q.rsplit_once("->").or_else(|| q.rsplit_once('→')) {
        return languages::by_code(code.trim()).and_then(|l| req(text, Some(l)));
    }
    // `tr <text> [<code>]`
    if words[0].eq_ignore_ascii_case("tr") {
        let rest = &words[1..];
        if rest.len() >= 2
            && let Some(l) =
                languages::by_code(rest[rest.len() - 1]).filter(|_| rest[rest.len() - 1].len() == 2)
        {
            return req(&rest[..rest.len() - 1].join(" "), Some(l));
        }
        return req(&rest.join(" "), None);
    }
    // `перевод <text>`, `translate <text> [to <lang>]`, `переведи <text> [на <lang>]`
    let first = words[0].to_lowercase();
    let is_verb = first == "перевод"
        || first == "translate"
        || first.starts_with("перевед")
        || first.starts_with("перевест");
    if is_verb {
        let rest = words[1..].join(" ");
        return Some(target_suffix(&rest).unwrap_or(Request {
            text: unquote(&rest),
            to: None,
        }))
        .filter(|r| !r.text.is_empty());
    }
    // `как будет <text> на <lang>`, `как сказать …`
    for prefix in ["как будет ", "как сказать ", "как по "] {
        if lower.starts_with(prefix) {
            return target_suffix(&q[prefix.len()..]);
        }
    }
    target_suffix(q)
}

/// Longer than this a request does not fit into the address of the free service.
const PROSE_MAX: usize = 2000;

/// Whether a query that names no language is still a text to translate: several words that
/// look like a sentence, not like a command, a path or a list of options.
pub fn is_prose(q: &str, command: &dyn Fn(&str) -> bool) -> bool {
    let q = q.trim();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.len() < 4 || q.chars().count() > PROSE_MAX {
        return false;
    }
    if words.iter().any(|w| matches!(*w, "|" | "||" | "&&" | "&" | ">" | ">>" | "<" | "2>&1")) {
        return false;
    }
    let first = words[0];
    if first.starts_with(['/', '.', '~', '$', '-', '#', '!']) {
        return false;
    }
    let coded = words
        .iter()
        .filter(|w| {
            w.starts_with(['/', '~', '$', '`'])
                || (w.starts_with('-') && w.chars().nth(1).is_some_and(|c| c == '-' || c.is_alphanumeric()))
                || w.contains("://")
                || w.contains(['=', '{', '}', '\\', '|'])
        })
        .count();
    let plain = words.iter().filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() * 2 > w.chars().count()).count();
    if coded * 8 > words.len() || plain * 10 < words.len() * 7 {
        return false;
    }
    // "make sure that…" starts like a command too: then it has to be a clear sentence
    let sentence = words.len() >= 12 || (words.len() >= 6 && q.ends_with(['.', '!', '?', '…']));
    !command(first) || (coded == 0 && sentence)
}

/// `<text> на <lang>`, `<text> in/to/into <lang>`, `<text> по-<lang>ски`.
fn target_suffix(q: &str) -> Option<Request> {
    let words: Vec<&str> = q.split_whitespace().collect();
    let n = words.len();
    if n < 2 {
        return None;
    }
    let last = words[n - 1].trim_end_matches(['?', '!', '.']);
    let last_lower = last.to_lowercase();
    // по-немецки / по немецки
    if let Some(rest) = last_lower.strip_prefix("по-")
        && rest.ends_with("ки")
        && let Some(l) = languages::by_name(rest)
    {
        return req(&words[..n - 1].join(" "), Some(l));
    }
    if n >= 3
        && words[n - 2].eq_ignore_ascii_case("по")
        && last_lower.ends_with("ки")
        && let Some(l) = languages::by_name(&last_lower)
    {
        return req(&words[..n - 2].join(" "), Some(l));
    }
    if n >= 3 {
        let conn = words[n - 2].to_lowercase();
        if matches!(conn.as_str(), "на" | "in" | "to" | "into")
            && let Some(l) = languages::by_name(&last_lower)
        {
            return req(&words[..n - 2].join(" "), Some(l));
        }
    }
    None
}

fn req(text: &str, to: Option<&'static Lang>) -> Option<Request> {
    let text = unquote(text);
    (!text.is_empty()).then_some(Request { text, to })
}

fn unquote(s: &str) -> String {
    s.trim()
        .trim_matches(['«', '»', '"', '“', '”', '„', '\''])
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_are_prose_and_commands_are_not() {
        let cmd = |w: &str| matches!(w, "git" | "make" | "sudo" | "find" | "cp");
        for q in [
            "Сегодня мы пойдём гулять",
            "The quick brown fox jumps over the lazy dog.",
            "make sure that everything is ready before the meeting.",
            "find out more about our new and exciting products that we have released this very year",
            "See https://example.com for more details about how this thing works",
        ] {
            assert!(is_prose(q, &cmd), "{q}");
        }
        for q in [
            "привет",
            "visual studio code",
            "git commit all my changes",
            "git commit -m fix the bug in the parser that was found today by us",
            "sudo pacman -S firefox telegram-desktop kitty",
            "cat log.txt | grep error now",
            "/usr/bin/env python3 run my script",
            "cp one.txt two.txt three.txt four.txt",
            "foo --bar --baz --qux 1",
            "12 34 56 78 90",
        ] {
            assert!(!is_prose(q, &cmd), "{q}");
        }
        assert!(!is_prose(&"слово ".repeat(400), &cmd));
    }

    fn p(q: &str) -> Option<(String, Option<&'static str>)> {
        parse(q).map(|r| (r.text, r.to.map(|l| l.code)))
    }

    fn some(text: &str, to: &'static str) -> Option<(String, Option<&'static str>)> {
        Some((text.into(), Some(to)))
    }

    #[test]
    fn spec_examples() {
        assert_eq!(p("привет in english"), some("привет", "en"));
        assert_eq!(p("hello to russian"), some("hello", "ru"));
        assert_eq!(p("рычаг на латышском"), some("рычаг", "lv"));
        assert_eq!(p("рычаг на латышский"), some("рычаг", "lv"));
        assert_eq!(p("кот на англ"), some("кот", "en"));
        assert_eq!(p("спасибо по-немецки"), some("спасибо", "de"));
        assert_eq!(p("спасибо по-турецки"), some("спасибо", "tr"));
        assert_eq!(p("привет по латышски"), some("привет", "lv"));
        assert_eq!(p("как будет «кошка» на японском"), some("кошка", "ja"));
        assert_eq!(
            p("переведи доброе утро на испанский"),
            some("доброе утро", "es")
        );
        assert_eq!(p("перевод доброе утро"), Some(("доброе утро".into(), None)));
        assert_eq!(
            p("translate good morning"),
            Some(("good morning".into(), None))
        );
        assert_eq!(p("good night -> lv"), some("good night", "lv"));
        assert_eq!(p("de: hallo welt"), some("hallo welt", "de"));
        assert_eq!(p("tr cat lv"), some("cat", "lv"));
        assert_eq!(p("tr кошка"), Some(("кошка".into(), None)));
        assert_eq!(p("\"кошка\" на английском?"), some("кошка", "en"));
    }

    #[test]
    fn not_translations() {
        for q in [
            "zen",
            "5 km in mi",
            "100 usd to eur",
            "100 usd в rub",
            "2+2",
            "firefox",
            "на английском",
            "перевод",
            "tr",
            "a -> zz",
            "Visual Studio Code",
        ] {
            assert_eq!(p(q), None, "{q}");
        }
    }
}
