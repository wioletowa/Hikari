// Список настроек для модулей nix: nix/options.json — ключ, тип, значение по умолчанию и пояснение.
// Собирается из полей Settings (config.rs), чтобы не вести его руками. Поле добавили или поменяли —
// тест падает; обновить: HIKARI_NIX_OPTIONS=write ./check.sh nix_options

use crate::config::Settings;
use serde_json::{json, Map, Value};

/// служебное: шелл ведёт это сам, объявлять нечего
const OWN: &[&str] = &["fxV", "widgetsV", "updLast", "newsSeen", "dndUntil", "wallLastDir", "iconThemePrev", "cutOver"];

fn camel(s: &str) -> String {
    let mut up = false;
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '_' => up = true,
            c if up => {
                out.extend(c.to_uppercase());
                up = false;
            }
            c => out.push(c),
        }
    }
    out
}

/// тип поля → имя типа в nix/settings.nix
fn kind(ty: &str) -> &'static str {
    match ty {
        "bool" | "Option<bool>" => "bool",
        "String" => "str",
        "f32" => "number",
        "i32" => "int",
        "u8" | "u16" | "u32" | "u64" => "unsigned",
        "Vec<String>" => "strings",
        "std::collections::BTreeMap<String, String>" => "stringMap",
        "std::collections::BTreeMap<String, bool>" => "boolMap",
        t if t.starts_with("std::collections::BTreeMap<") => "attrs",
        t if t.starts_with("Vec<") => "list",
        _ => "any",
    }
}

/// f32 в JSON длиннее, чем задумано: 0.35, а не 0.3499999940395355
fn short(v: &Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => json!(format!("{}", n.as_f64().unwrap() as f32).parse::<f64>().unwrap()),
        Value::Array(a) => a.iter().map(short).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), short(v))).collect::<Map<_, _>>().into(),
        v => v.clone(),
    }
}

fn options() -> Map<String, Value> {
    let src = include_str!("config.rs");
    let body = src.split_once("pub struct Settings {\n").unwrap().1.split_once("\n}\n").unwrap().0;
    let Value::Object(def) = serde_json::to_value(Settings::default()).unwrap() else { unreachable!() };
    let mut out = Map::new();
    let (mut doc, mut skip) = (String::new(), false);
    for line in body.lines().map(str::trim) {
        if let Some(d) = line.strip_prefix("///") {
            doc = format!("{doc} {}", d.trim()).trim().to_string();
        } else if line.starts_with("#[serde(skip_serializing)]") || line.starts_with("#[serde(flatten)]") {
            skip = true;
        } else if let Some((name, ty)) = line.strip_prefix("pub ").and_then(|l| l.split_once(": ")) {
            let key = camel(name);
            if !std::mem::take(&mut skip) && !OWN.contains(&key.as_str()) {
                let ty = ty.split(" //").next().unwrap().trim_end_matches(',');
                let default = short(def.get(&key).unwrap_or(&Value::Null));
                out.insert(key, json!({"type": kind(ty), "default": default, "description": doc}));
            }
            doc.clear();
        } else if line.is_empty() || line.starts_with("//") {
            doc.clear();
        }
    }
    // погоды и прочее, что лежит в Settings вложенной структурой: по значению
    for (key, v) in def.iter().filter(|(k, _)| !OWN.contains(&k.as_str())) {
        if !out.contains_key(key) {
            let ty = match v {
                Value::Bool(_) => "bool",
                Value::Number(_) => "number",
                Value::String(_) => "str",
                Value::Object(_) => "attrs",
                _ => "any",
            };
            out.insert(key.clone(), json!({"type": ty, "default": short(v), "description": ""}));
        }
    }
    out
}

#[test]
fn nix_options_match_settings() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/nix/options.json");
    let mut now = options();
    now.sort_keys();
    let now = serde_json::to_string_pretty(&now).unwrap() + "\n";
    if std::env::var("HIKARI_NIX_OPTIONS").is_ok_and(|v| v == "write") {
        std::fs::write(path, &now).unwrap();
    }
    let was = std::fs::read_to_string(path).unwrap_or_default();
    assert!(was == now, "nix/options.json устарел: HIKARI_NIX_OPTIONS=write ./check.sh nix_options");
}

/// каждое значение по умолчанию подходит под свой тип, а шелл его понимает
#[test]
fn nix_defaults_have_their_types() {
    let all = options();
    assert!(all.len() > 200 && all.contains_key("barLeft") && all.contains_key("glass"), "{}", all.len());
    for (k, o) in &all {
        let d = &o["default"];
        let ok = match o["type"].as_str().unwrap() {
            "bool" => d.is_boolean() || d.is_null(),
            "str" => d.is_string(),
            "number" => d.is_number(),
            "int" => d.is_i64(),
            "unsigned" => d.is_u64(),
            "strings" | "list" => d.is_array(),
            "stringMap" | "boolMap" | "attrs" => d.is_object(),
            _ => true,
        };
        assert!(ok, "{k}: {o}");
    }
}
