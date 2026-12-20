//! Язык интерфейса — общий для шелла и его программ. Надписи в коде русские; английский — по таблице
//! каждой программы, остальные языки — по её таблицам от английского (нет строки — остаётся английская,
//! так язык можно переводить по частям). Пусто — по LC_ALL, LC_MESSAGES, LANG (первое непустое);
//! незнакомый язык — английский.

use std::sync::atomic::{AtomicU8, Ordering};

/// языки: код для настроек и имя на самом языке; порядок — и порядок выбора в настройках
pub const LANGS: &[(&str, &str)] = &[
    ("en", "English"),
    ("ru", "Русский"),
    ("pt-BR", "Português (Brasil)"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("uk", "Українська"),
    ("pl", "Polski"),
];

const EN: u8 = 0;
const RU: u8 = 1;

/// номер в LANGS
static LANGUAGE: AtomicU8 = AtomicU8::new(RU);

/// значение для настроек: код из LANGS («pt» любой страны — «pt-BR»); пусто — язык системы
pub fn normalize(tag: &str) -> &'static str {
    let tag = tag
        .trim()
        .split(['.', '@'])
        .next()
        .unwrap_or("")
        .replace('_', "-")
        .to_ascii_lowercase();
    match tag.split('-').next().unwrap_or("") {
        "pt" => "pt-BR",
        "" => "",
        b => LANGS.iter().find(|l| l.0 == b).map_or("", |l| l.0),
    }
}

fn index(code: &str) -> Option<u8> {
    LANGS.iter().position(|l| l.0 == code).map(|i| i as u8)
}

fn resolve(explicit: &str, locales: &[&str]) -> u8 {
    let source = if explicit.is_empty() {
        locales
            .iter()
            .copied()
            .find(|s| !s.is_empty())
            .unwrap_or("")
    } else {
        explicit
    };
    index(normalize(source)).unwrap_or(EN)
}

pub fn set(lang: &str) {
    let locales: Vec<String> = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .map(|k| std::env::var(k).unwrap_or_default())
        .collect();
    let refs: Vec<&str> = locales.iter().map(String::as_str).collect();
    LANGUAGE.store(resolve(lang, &refs), Ordering::Relaxed);
}

/// код текущего языка («ru», «en», «pt-BR», «de»…)
pub fn code() -> &'static str {
    LANGS
        .get(LANGUAGE.load(Ordering::Relaxed) as usize)
        .map_or("en", |l| l.0)
}

pub fn pt_br() -> bool {
    code() == "pt-BR"
}

/// не русский: надписи идут через таблицы
pub fn translated() -> bool {
    LANGUAGE.load(Ordering::Relaxed) != RU
}

/// кусок шаблона формата: текст или {поле} (как написано, со спецификацией)
enum Piece<'a> {
    Text(String),
    Field(&'a str),
}

fn pieces(t: &str) -> Vec<Piece<'_>> {
    let (mut out, mut text, mut i) = (vec![], String::new(), 0);
    let b = t.as_bytes();
    while i < b.len() {
        match b[i] {
            b'{' if b.get(i + 1) == Some(&b'{') => {
                text.push('{');
                i += 2;
            }
            b'}' if b.get(i + 1) == Some(&b'}') => {
                text.push('}');
                i += 2;
            }
            b'{' => {
                let Some(j) = t[i..].find('}') else { break };
                if !text.is_empty() {
                    out.push(Piece::Text(std::mem::take(&mut text)));
                }
                out.push(Piece::Field(&t[i..i + j + 1]));
                i += j + 1;
            }
            _ => {
                let c = t[i..].chars().next().unwrap_or(' ');
                text.push(c);
                i += c.len_utf8();
            }
        }
    }
    if !text.is_empty() {
        out.push(Piece::Text(text));
    }
    out
}

/// строка с подстановками на другом языке без форматирования заново: out — что вышло по английскому
/// шаблону en; значения полей вынимаются из out между кусками текста en и встают в шаблон to на места
/// тех же {полей} (одинаковые поля — по порядку). Два поля подряд или out не по шаблону — None
/// (тогда остаётся английская строка)
pub fn refill(en: &str, out: &str, to: &str) -> Option<String> {
    let src = pieces(en);
    let mut vals: Vec<(&str, &str)> = vec![];
    let mut pos = 0;
    for (i, p) in src.iter().enumerate() {
        match p {
            Piece::Text(s) => {
                if !out[pos..].starts_with(s.as_str()) {
                    return None;
                }
                pos += s.len();
            }
            Piece::Field(f) => {
                let end = match src.get(i + 1) {
                    None => out.len(),
                    Some(Piece::Text(s)) => pos + out[pos..].find(s.as_str())?,
                    Some(Piece::Field(_)) => return None,
                };
                vals.push((f, &out[pos..end]));
                pos = end;
            }
        }
    }
    if pos != out.len() {
        return None;
    }
    let mut taken: Vec<&str> = vec![];
    let mut s = String::with_capacity(to.len() + out.len());
    for p in pieces(to) {
        match p {
            Piece::Text(t) => s.push_str(&t),
            Piece::Field(f) => {
                let k = taken.iter().filter(|x| **x == f).count();
                s.push_str(vals.iter().filter(|v| v.0 == f).nth(k)?.1);
                taken.push(f);
            }
        }
    }
    Some(s)
}
