//! Portable configuration. A plan is pure: no subprocesses, global theme updates or writes.
use crate::config::{Settings, Widget};
use serde_json::{Map, Value};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
};

const LIMIT: usize = 256 * 1024;
const FIELDS: &[&str] = &[
    "palette",
    "accent",
    "light",
    "tint",
    "glass",
    "opaque",
    "lift",
    "inner",
    "fontSize",
    "animations",
    "barPos",
    "barFloat",
    "barWidthPc",
    "barMargin",
    "barGap",
    "barPadL",
    "barPadR",
    "barLeft",
    "barCenter",
    "barRight",
    "dock",
    "dockSide",
    "dockSize",
    "dockGap",
    "dockPad",
    "dockMargin",
    "dockLabels",
    "dockDots",
    "widgetsShown",
    "widgets",
];
const WIDGET_FIELDS: &[&str] = &[
    "id", "kind", "on", "x", "y", "size", "frame", "date", "seconds", "source", "style", "color",
];
const PALETTE: &[&str] = &[
    "palette", "accent", "light", "tint", "glass", "opaque", "lift", "inner",
];
type Object = Map<String, Value>;

#[derive(Clone, Debug)]
pub struct ConfigChange {
    pub key: String,
    pub old: String,
    pub new: String,
}
#[derive(Clone)]
pub struct ConfigPlan {
    pub filename: String,
    pub changes: Vec<ConfigChange>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub(crate) base: Settings,
    pub(crate) candidate: Settings,
    pub(crate) patch: Object,
    pub(crate) revision: Option<Vec<u8>>,
}
impl ConfigPlan {
    pub fn can_apply(&self) -> bool {
        self.errors.is_empty() && !self.changes.is_empty()
    }
}

fn tr(ru: &str, en: &str) -> String {
    crate::i18n::select(ru, en).to_string()
}
fn safe_key(k: &str) -> String {
    k.chars().filter(|c| !c.is_control()).take(80).collect()
}
fn invalid(k: &str) -> String {
    format!(
        "{}: {}",
        safe_key(k),
        tr("недопустимое значение", "invalid value or range")
    )
}
fn skipped(k: &str) -> String {
    format!(
        "{}: {}",
        safe_key(k),
        tr(
            "непереносимая настройка, пропущена",
            "non-portable or unsupported setting; skipped"
        )
    )
}
fn integer(v: &Value, lo: i64, hi: i64) -> bool {
    v.as_i64().is_some_and(|n| (lo..=hi).contains(&n))
}
fn range(v: &Value, lo: f64, hi: f64) -> bool {
    v.as_f64()
        .is_some_and(|n| n.is_finite() && (lo..=hi).contains(&n))
}
fn one(v: &Value, names: &[&str]) -> bool {
    v.as_str().is_some_and(|s| names.contains(&s))
}
fn widget_safe(w: &Widget) -> bool {
    matches!(w.kind.as_str(), "clock" | "graph" | "net" | "media" | "cal") && w.text.is_empty()
}
fn widget_value(v: &Value) -> bool {
    let Some(o) = v.as_object() else { return false };
    o.contains_key("id")
        && o.contains_key("kind")
        && o.iter().all(|(k, v)| match k.as_str() {
            "id" => integer(v, 1, 1_000_000),
            "kind" => one(v, &["clock", "graph", "net", "media", "cal"]),
            "on" | "frame" | "date" | "seconds" => v.is_boolean(),
            "x" => integer(v, -1, 4096),
            "y" => integer(v, -1, 2160),
            "size" => one(v, &["s", "m", "l"]),
            "source" => one(v, &["cpu", "ram", "temp", "gpu", "swap"]),
            "style" => one(v, &["bars", "line", "blocks", "wave", "dots"]),
            "color" => one(
                v,
                &[
                    "accent", "bright", "blue", "cyan", "teal", "ok", "warn", "orange", "coral",
                    "pink", "violet", "text",
                ],
            ),
            _ => false,
        })
}
fn portable_widget(w: &Widget) -> Option<Value> {
    if !widget_safe(w) {
        return None;
    }
    let mut o = serde_json::to_value(w).ok()?.as_object()?.clone();
    o.retain(|k, _| WIDGET_FIELDS.contains(&k.as_str()));
    let v = Value::Object(o);
    widget_value(&v).then_some(v)
}
fn portable_widgets(s: &Settings) -> Value {
    Value::Array(s.widgets.iter().filter_map(portable_widget).collect())
}
fn valid(k: &str, v: &Value) -> bool {
    match k {
        "palette" => v
            .as_str()
            .is_some_and(|s| crate::theme::PRESETS.iter().any(|p| p.id == s)),
        "accent" => v.as_str().is_some_and(|s| {
            s.is_empty()
                || (s.len() == 7
                    && s.starts_with('#')
                    && s[1..].bytes().all(|c| c.is_ascii_hexdigit()))
        }),
        "light" | "opaque" | "animations" | "barFloat" | "dock" | "dockLabels" | "dockDots"
        | "widgetsShown" => v.is_boolean(),
        "tint" => range(v, 0., 2.),
        "glass" => range(v, 0.15, 1.),
        "lift" => range(v, 0., 1.),
        "inner" => range(v, 0.2, 1.),
        "fontSize" => integer(v, 12, 20),
        "barPos" => one(v, &["top", "bottom"]),
        "barWidthPc" => integer(v, 30, 100),
        "barMargin" | "barGap" | "dockGap" => integer(v, 0, 32),
        "barPadL" | "barPadR" => integer(v, 0, 64),
        "barLeft" | "barCenter" | "barRight" => v.as_array().is_some_and(|a| {
            a.len() <= 20
                && a.iter().all(|v| {
                    v.as_str().is_some_and(|id| {
                        let m = crate::config::bar_module_kind(id);
                        crate::config::ALL_MODULES.iter().any(|(id, _)| *id == m)
                            && crate::features::module_on(m)
                            && m != "wallhaven"
                    })
                })
        }),
        "dockSide" => one(v, &["top", "bottom", "left", "right"]),
        "dockSize" => integer(v, 24, 96),
        "dockPad" => integer(v, 4, 24),
        "dockMargin" => integer(v, 0, 16),
        _ => false,
    }
}
fn migrate_portable_separators(raw: &mut Object) {
    if !raw.get("barHidden").and_then(Value::as_array).is_some_and(|a| a.iter().any(|v| v.as_str() == Some("sep"))) {
        return;
    }
    // Старое barHidden не импортирует прочую локальную скрытость. Переносим только
    // флаг разделителей и только для зон, явно содержащихся в импортируемом файле.
    for key in ["barLeft", "barCenter", "barRight"] {
        if let Some(list) = raw.get_mut(key).and_then(Value::as_array_mut) {
            for id in list.iter_mut().filter(|id| id.as_str() == Some("sep")) {
                *id = Value::String(crate::config::BAR_HIDDEN_SEPARATOR.into());
            }
        }
    }
}

pub fn portable(s: &Settings) -> Value {
    let mut raw = serde_json::to_value(s).unwrap_or_default();
    if let Some(raw) = raw.as_object_mut() {
        migrate_portable_separators(raw);
    }
    let mut settings = Object::new();
    for k in FIELDS {
        if *k == "widgets" {
            if s.widget_grid.is_none() && s.widgets.iter().all(|w| portable_widget(w).is_some()) {
                settings.insert((*k).into(), portable_widgets(s));
            }
        } else if raw.get(*k).is_some_and(|v| valid(k, v)) {
            settings.insert((*k).into(), raw[*k].clone());
        }
    }
    serde_json::json!({"format":"hikari-config","version":1,"hikari":env!("CARGO_PKG_VERSION"),"settings":settings})
}
/// A repeated key is ambiguous, including inside a nested object.
pub(crate) fn parse_unique(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    use serde::de::{self, MapAccess, SeqAccess, Visitor};
    struct Unique(Value);
    struct V;
    impl<'de> serde::Deserialize<'de> for Unique {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            d.deserialize_any(V)
        }
    }
    impl<'de> Visitor<'de> for V {
        type Value = Unique;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("unambiguous JSON")
        }
        fn visit_bool<E: de::Error>(self, v: bool) -> Result<Unique, E> {
            Ok(Unique(Value::Bool(v)))
        }
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Unique, E> {
            Ok(Unique(v.into()))
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Unique, E> {
            Ok(Unique(v.into()))
        }
        fn visit_f64<E: de::Error>(self, v: f64) -> Result<Unique, E> {
            Ok(Unique(serde_json::json!(v)))
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Unique, E> {
            Ok(Unique(v.into()))
        }
        fn visit_unit<E: de::Error>(self) -> Result<Unique, E> {
            Ok(Unique(Value::Null))
        }
        fn visit_none<E: de::Error>(self) -> Result<Unique, E> {
            self.visit_unit()
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
            let mut v = Vec::new();
            while let Some(x) = a.next_element::<Unique>()? {
                v.push(x.0)
            }
            Ok(Unique(Value::Array(v)))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
            let mut v = Object::new();
            while let Some((k, x)) = a.next_entry::<String, Unique>()? {
                if v.insert(k, x.0).is_some() {
                    return Err(de::Error::custom("duplicate field"));
                }
            }
            Ok(Unique(Value::Object(v)))
        }
    }
    serde_json::from_slice::<Unique>(bytes).map(|v| v.0)
}

/// Set just one allowlisted field. Do not re-deserialize unrelated runtime/legacy fields.
fn apply_field(s: &mut Settings, k: &str, v: Value) {
    macro_rules! fields { ($( $key:literal => $field:ident ),* $(,)?) => {match k {
        $($key=>{s.$field=serde_json::from_value(v).expect("validated field");},)*
        _=>unreachable!("not allowlisted")
    }}}
    fields! {
        "palette"=>palette,"accent"=>accent,"light"=>light,"tint"=>tint,"glass"=>glass,"opaque"=>opaque,
        "lift"=>lift,"inner"=>inner,"fontSize"=>font_size,"animations"=>animations,
        "barPos"=>bar_pos,"barFloat"=>bar_float,"barWidthPc"=>bar_width_pc,"barMargin"=>bar_margin,
        "barGap"=>bar_gap,"barPadL"=>bar_pad_l,"barPadR"=>bar_pad_r,"barLeft"=>bar_left,"barCenter"=>bar_center,"barRight"=>bar_right,
        "dock"=>dock,"dockSide"=>dock_side,"dockSize"=>dock_size,"dockGap"=>dock_gap,"dockPad"=>dock_pad,
        "dockMargin"=>dock_margin,"dockLabels"=>dock_labels,"dockDots"=>dock_dots,"widgetsShown"=>widgets_shown,
        "widgets"=>widgets
    }
}
pub fn plan(text: &[u8], base: &Settings, revision: Option<Vec<u8>>) -> ConfigPlan {
    let mut p = ConfigPlan {
        filename: String::new(),
        changes: vec![],
        warnings: vec![],
        errors: vec![],
        base: base.clone(),
        candidate: base.clone(),
        patch: Object::new(),
        revision,
    };
    if text.len() > LIMIT {
        p.errors
            .push(tr("файл слишком большой", "file exceeds 256 KiB"));
        return p;
    }
    let Ok(Value::Object(mut o)) = parse_unique(text) else {
        p.errors
            .push(tr("некорректный JSON", "invalid JSON object"));
        return p;
    };
    let wrapped = o.contains_key("format");
    if wrapped {
        if o.get("format").and_then(Value::as_str) != Some("hikari-config")
            || o.get("version").and_then(Value::as_u64) != Some(1)
        {
            p.errors
                .push(tr("неподдерживаемый формат", "unsupported format/version"));
            return p;
        }
        let Some(Value::Object(settings)) = o.remove("settings") else {
            p.errors
                .push(tr("нет объекта settings", "missing settings object"));
            return p;
        };
        if o.get("hikari")
            .and_then(Value::as_str)
            .is_some_and(|v| v != env!("CARGO_PKG_VERSION"))
        {
            p.warnings.push(tr(
                "другая версия Hikari; проверены только известные поля",
                "different Hikari version; only known fields validated",
            ));
        }
        o = settings;
    } else {
        p.warnings.push(tr(
            "старый формат settings.json; совместимость не гарантирована",
            "raw settings.json; compatibility not guaranteed",
        ));
    }
    migrate_portable_separators(&mut o);
    if o.len() > 512 {
        p.errors.push(tr("слишком много полей", "too many fields"));
        return p;
    }
    let mut raw = serde_json::to_value(base)
        .expect("Settings serializable")
        .as_object()
        .unwrap()
        .clone();
    let mut extra_skipped = 0usize;
    let mut skipped_count = 0usize;
    for (k, v) in o {
        if !FIELDS.contains(&k.as_str()) {
            if skipped_count < 32 {
                p.warnings.push(skipped(&k));
            } else {
                extra_skipped += 1;
            }
            skipped_count += 1;
            continue;
        }
        if PALETTE.contains(&k.as_str())
            && (!base.theme_apps.is_empty() || base.icon_style != "orig" || base.wall_accent)
        {
            p.warnings.push(format!(
                "{}: {}",
                k,
                tr(
                    "внешнее оформление активно, пропущено",
                    "external theme or auto accent active; skipped"
                )
            ));
            continue;
        }
        if k == "widgets" {
            if base.widget_grid.is_some() {
                p.warnings.push(tr(
                    "современная раскладка и виджеты остаются локальными; старый список пропущен",
                    "the modern widget grid and widgets stay local; the legacy list was skipped",
                ));
                continue;
            }
            let Some(list) = v.as_array() else {
                p.errors.push(invalid(&k));
                continue;
            };
            // The native settings file contains fields that are deliberately
            // absent from the portable widget schema. Preserve the entire local
            // list rather than interpreting an incomplete/unsafe raw widget.
            if !wrapped
                && list.iter().all(Value::is_object)
                && list.iter().any(|w| {
                    w.as_object()
                        .unwrap()
                        .keys()
                        .any(|k| !WIDGET_FIELDS.contains(&k.as_str()))
                        || w.get("kind").and_then(Value::as_str).is_some_and(|kind| {
                            !matches!(kind, "clock" | "graph" | "net" | "media" | "cal")
                        })
                })
            {
                p.warnings.push(tr(
                    "список виджетов исходного файла непереносим; локальные виджеты сохранены",
                    "raw widget list is non-portable; local widgets preserved",
                ));
                continue;
            }
            if list.len() > 12 || !list.iter().all(widget_value) {
                p.errors.push(invalid(&k));
                continue;
            }
            let unknown_nested = p
                .revision
                .as_ref()
                .and_then(|b| serde_json::from_slice::<Value>(b).ok())
                .and_then(|v| v.get("widgets").cloned())
                .and_then(|v| v.as_array().cloned())
                .is_some_and(|a| {
                    a.iter().any(|w| {
                        w.as_object().is_none_or(|o| {
                            let known = serde_json::to_value(Widget::default()).unwrap();
                            o.keys().any(|k| k != "contrast" && known.get(k).is_none())
                        })
                    })
                });
            if unknown_nested || base.widgets.iter().any(|w| portable_widget(w).is_none()) {
                p.warnings.push(tr(
                    "локальные виджеты сохранены; импорт списка пропущен",
                    "local/stateful widgets preserved; widget list skipped",
                ));
                continue;
            }
            let mut ids = std::collections::HashSet::new();
            let mut imported = Vec::new();
            for w in list {
                let id = w["id"].as_u64().unwrap() as u32;
                let mut values = base
                    .widgets
                    .iter()
                    .find(|old| old.id == id && portable_widget(old).is_some())
                    .map(|old| {
                        serde_json::to_value(old)
                            .unwrap()
                            .as_object()
                            .unwrap()
                            .clone()
                    })
                    .unwrap_or_default();
                values.extend(w.as_object().unwrap().clone());
                let w: Widget =
                    serde_json::from_value(Value::Object(values)).expect("validated widget");
                if !ids.insert(w.id) {
                    p.errors.push(tr(
                        "повторяющийся ID виджета",
                        "duplicate or stateful widget ID",
                    ));
                    break;
                }
                imported.push(w);
            }
            if imported.len() != list.len() {
                continue;
            }
            let old = portable_widgets(base);
            // Portable widgets never carry paths or timer/plugin data.
            let mut candidate = base.clone();
            candidate.widgets = imported;
            let new = portable_widgets(&candidate);
            if old != new {
                p.changes.push(ConfigChange {
                    key: k.clone(),
                    old: old.to_string(),
                    new: new.to_string(),
                });
                let value = serde_json::to_value(&candidate.widgets).unwrap();
                raw.insert(k.clone(), value.clone());
                apply_field(&mut p.candidate, &k, value.clone());
                p.patch.insert(k, value);
            }
            continue;
        }
        if !valid(&k, &v) {
            if !wrapped
                && matches!(k.as_str(), "barLeft" | "barCenter" | "barRight")
                && v.as_array()
                    .is_some_and(|a| a.len() <= 20 && a.iter().all(Value::is_string))
            {
                p.warnings.push(format!(
                    "{}: {}",
                    k,
                    tr(
                        "непереносимые модули; локальная раскладка сохранена",
                        "non-portable modules; local layout preserved",
                    )
                ));
            } else {
                p.errors.push(invalid(&k));
            }
            continue;
        }
        if !raw.get(&k).is_some_and(|old| valid(&k, old)) {
            p.warnings.push(format!(
                "{}: {}",
                k,
                tr(
                    "локальное значение сохранено",
                    "local/non-portable value preserved"
                )
            ));
            continue;
        }
        if raw.get(&k) == Some(&v) {
            continue;
        }
        let old = raw.get(&k).map(Value::to_string).unwrap_or_default();
        p.changes.push(ConfigChange {
            key: k.clone(),
            old,
            new: v.to_string(),
        });
        raw.insert(k.clone(), v.clone());
        apply_field(&mut p.candidate, &k, v.clone());
        p.patch.insert(k, v);
    }
    if extra_skipped > 0 {
        p.warnings.push(crate::tf!(
            "Ещё {} непереносимых полей пропущено",
            "{} additional non-portable fields skipped",
            extra_skipped
        ));
    }
    // Legacy array migration changes effective geometry; do not promise a different result on restart.
    if let Some(bytes) = &p.revision {
        if let Ok(raw) = serde_json::from_slice::<Object>(bytes) {
            if p.patch.contains_key("widgets")
                && raw.get("widgetsV").and_then(Value::as_u64) != Some(base.widgets_v as u64)
            {
                p.errors.push(tr(
                    "устаревшая версия списка виджетов",
                    "legacy widget layout; normalize current settings first",
                ));
            }
            if ["barLeft", "barCenter", "barRight"]
                .iter()
                .any(|k| p.patch.contains_key(*k))
                && raw.get("barV").and_then(Value::as_u64) != Some(base.bar_v as u64)
            {
                p.errors.push(tr(
                    "устаревшая версия раскладки бара",
                    "legacy bar layout; normalize current settings first",
                ));
            }
            // Confirm effective accepted values survive the same migration/sanitize path on reload.
            let mut merged = raw;
            merged.extend(p.patch.clone());
            let reloaded = serde_json::to_value(Settings::parse_disk(merged)).unwrap();
            let expected = serde_json::to_value(&p.candidate).unwrap();
            for k in p.patch.keys() {
                if reloaded.get(k) != expected.get(k) {
                    p.errors.push(format!(
                        "{}: {}",
                        k,
                        tr("изменится после перезапуска", "would change on restart")
                    ));
                }
            }
        }
    }
    p
}

/// Never open FIFOs/devices, never follow a symlink, never grow beyond the input limit.
pub fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "config exceeds 256 KiB",
        ));
    }
    Ok(bytes)
}
pub fn revision(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match read_bounded(path) {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
/// Private, immutable snapshot of the raw committed file or explicit absent marker.
pub fn backup_raw(current: &Option<Vec<u8>>) -> io::Result<()> {
    backup_raw_in(
        &crate::config::state_dir().join("config-import-backups"),
        current,
    )
}

fn backup_raw_in(dir: &Path, current: &Option<Vec<u8>>) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    if !fs::symlink_metadata(dir)?.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsafe backup directory",
        ));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let suffix = if current.is_some() {
        ".json"
    } else {
        ".absent"
    };
    for ent in fs::read_dir(dir)?.filter_map(Result::ok).take(128) {
        let name = ent.file_name().to_string_lossy().into_owned();
        if name.starts_with("settings-")
            && name.ends_with(suffix)
            && read_bounded(&ent.path()).ok().as_deref() == Some(current.as_deref().unwrap_or(b""))
        {
            return Ok(());
        }
    }
    let tmp = tempfile::Builder::new()
        .prefix("settings-")
        .suffix(suffix)
        .tempfile_in(dir)?;
    use std::io::Write;
    (&tmp).write_all(current.as_deref().unwrap_or(b""))?;
    tmp.as_file().sync_all()?;
    tmp.keep().map_err(|e| e.error)?;
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum CommitOutcome {
    Busy,
    Saved { durable: bool },
}

/// Write only a confirmed immutable patch, preserving every other raw key.
pub fn commit(path: &Path, p: &ConfigPlan) -> io::Result<CommitOutcome> {
    commit_with(path, p, &crate::config::config_dir(), backup_raw)
}

fn commit_with(
    path: &Path,
    p: &ConfigPlan,
    lock_dir: &Path,
    backup: impl FnOnce(&Option<Vec<u8>>) -> io::Result<()>,
) -> io::Result<CommitOutcome> {
    if p.revision.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "save current settings before importing",
        ));
    }
    if !p.can_apply() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid or empty plan",
        ));
    }
    let Some(_guard) = crate::config::try_settings_lock(lock_dir)? else {
        return Ok(CommitOutcome::Busy);
    };
    let current = revision(path)?;
    if current != p.revision {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "settings changed externally",
        ));
    }
    let mut raw: Object = match &current {
        Some(b) => serde_json::from_slice(b)?,
        None => Object::new(),
    };
    raw.extend(p.patch.clone());
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("no settings directory"))?;
    fs::create_dir_all(parent)?;
    backup(&current)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    use std::io::Write;
    let mut bytes = serde_json::to_vec_pretty(&raw)?;
    bytes.push(b'\n');
    if bytes.len() > LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "merged config exceeds 256 KiB",
        ));
    }
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    if revision(path)? != p.revision {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "settings changed externally",
        ));
    }
    tmp.persist(path).map_err(|e| e.error)?;
    let durable = fs::File::open(parent)
        .and_then(|dir| dir.sync_all())
        .is_ok();
    if revision(path)? != Some(bytes) {
        return Err(io::Error::other(
            "committed configuration changed before verification",
        ));
    }
    Ok(CommitOutcome::Saved { durable })
}
#[cfg(test)]
pub(crate) fn commit_fixture(path: &Path, p: &ConfigPlan, dir: &Path) -> io::Result<CommitOutcome> {
    commit_with(path, p, dir, |current| {
        backup_raw_in(&dir.join("backups"), current)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_plan_and_private_export() {
        let b = Settings {
            launcher_cmd: "SECRET".into(),
            wallhaven_key: "PRIVATE".into(),
            wall_accent: false,
            ..Settings::default()
        };
        let p = plan(
            br#"{"barGap":12,"launcherCmd":"SECRET2","wallhavenKey":"KEY"}"#,
            &b,
            None,
        );
        assert!(p.can_apply());
        assert_eq!(p.changes.len(), 1);
        assert_eq!(p.warnings.len(), 3);
        assert_eq!(p.candidate.bar_gap, 12);
        assert_eq!(b.bar_gap, Settings::default().bar_gap);
        let export = portable(&b).to_string();
        assert!(!export.contains("SECRET"));
        assert!(!export.contains("PRIVATE"));
    }
    #[test]
    fn modern_grid_and_photo_refs_stay_local_through_review_and_keep() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut b = Settings::default();
        b.widgets = vec![Widget::new(1, "photo")];
        b.widgets[0]
            .photo
            .images
            .push("photo-0123456789ab0123456789ab.png".into());
        b.widget_grid = Some(crate::widget_layout::Layout::default());
        let before = b.to_json().into_bytes();
        fs::write(&path, &before).unwrap();
        let p = plan(
            br#"{"format":"hikari-config","version":1,"settings":{"barGap":12,"widgets":[{"id":2,"kind":"cal"}],"widgetGrid":{"version":1}}}"#,
            &b,
            Some(before.clone()),
        );
        assert!(p.can_apply(), "{:?}", p.errors);
        assert!(
            p.warnings
                .iter()
                .any(|w| w.contains("legacy") || w.contains("старый список"))
        );
        assert_eq!(p.candidate.widgets, b.widgets);
        assert_eq!(p.candidate.widget_grid, b.widget_grid);
        assert!(portable(&b)["settings"].get("widgets").is_none());
        assert!(portable(&b)["settings"].get("widgetGrid").is_none());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(matches!(
            commit_fixture(&path, &p, dir.path()).unwrap(),
            CommitOutcome::Saved { .. }
        ));
        let disk = Settings::parse_disk(serde_json::from_slice(&fs::read(path).unwrap()).unwrap());
        assert_eq!(disk.bar_gap, 12);
        assert_eq!(disk.widgets, b.widgets);
        assert_eq!(disk.widget_grid, b.widget_grid);
    }

    #[test]
    fn omitted_local_fields_and_duplicates() {
        let b = Settings {
            snow_density: 0.77,
            ..Settings::default()
        };
        let p = plan(br#"{"barGap":12}"#, &b, None);
        let mut want = b.clone();
        want.bar_gap = 12;
        assert_eq!(p.candidate, want);
        assert!(!plan(br#"{"barGap":12,"barGap":14}"#, &b, None).can_apply());
        assert!(!plan(br#"{"widgets":[{"id":1,"id":2,"kind":"clock"}]}"#, &b, None).can_apply());
    }
    #[test]
    fn full_native_settings_review_preserves_local_fields() {
        let base = Settings::default();
        let source = Settings {
            bar_gap: 12,
            launcher_cmd: "PRIVATE_COMMAND".into(),
            ..base.clone()
        };
        let text = source.to_json();
        assert!(
            serde_json::from_str::<Value>(&text)
                .unwrap()
                .as_object()
                .unwrap()
                .len()
                > 128
        );
        let p = plan(text.as_bytes(), &base, None);
        assert!(p.can_apply(), "{:?}", p.errors);
        assert_eq!(p.candidate.bar_gap, 12);
        assert_eq!(p.candidate.launcher_cmd, base.launcher_cmd);
        assert_eq!(p.candidate.widgets, base.widgets);
        assert!(p.warnings.len() < 64);
        assert!(!p.warnings.join(" ").contains("PRIVATE_COMMAND"));
    }
    struct CommitFixture {
        dir: tempfile::TempDir,
        original: Vec<u8>,
        plan: ConfigPlan,
    }

    impl CommitFixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let original = b"{\n  \"barGap\" : 8, \"futureField\": {\"kept\": true}\n}\n".to_vec();
            fs::create_dir(dir.path().join("hikari")).unwrap();
            fs::write(dir.path().join("hikari/settings.json"), &original).unwrap();
            let plan = plan(
                br#"{"barGap":12}"#,
                &Settings::default(),
                Some(original.clone()),
            );
            assert!(plan.can_apply(), "{:?}", plan.errors);
            Self {
                dir,
                original,
                plan,
            }
        }

        fn path(&self) -> std::path::PathBuf {
            self.dir.path().join("hikari/settings.json")
        }

        fn backups(&self) -> std::path::PathBuf {
            self.dir.path().join("backups")
        }

        fn hold_lock(&self) -> fs::File {
            let lock = fs::File::create(self.dir.path().join(".hikari.lock")).unwrap();
            lock.lock().unwrap();
            lock
        }

        fn commit(&self) -> io::Result<CommitOutcome> {
            commit_with(&self.path(), &self.plan, self.dir.path(), |current| {
                backup_raw_in(&self.backups(), current)
            })
        }

        fn assert_busy(&self, lock: fs::File) -> fs::File {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::scope(|s| {
                s.spawn(move || tx.send(self.commit()).unwrap());
                let outcome = match rx.recv_timeout(std::time::Duration::from_secs(2)) {
                    Ok(outcome) => outcome,
                    Err(_) => {
                        drop(lock); // При регрессии не оставляем тестовую нить висеть на lock().
                        panic!("import waited for the settings lock");
                    }
                };
                assert_eq!(outcome.unwrap(), CommitOutcome::Busy);
                lock
            })
        }
    }

    #[test]
    fn held_settings_lock_returns_busy_without_writes_and_allows_retry() {
        let f = CommitFixture::new();
        let lock = f.assert_busy(f.hold_lock());
        assert_eq!(fs::read(f.path()).unwrap(), f.original);
        assert_eq!(fs::read_dir(f.path().parent().unwrap()).unwrap().count(), 1);
        assert!(!f.backups().exists());

        drop(lock);
        assert!(matches!(f.commit().unwrap(), CommitOutcome::Saved { .. }));
        let backups = fs::read_dir(f.backups())
            .unwrap()
            .map(|entry| fs::read(entry.unwrap().path()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(backups, vec![f.original.clone()]);
        let raw: Value = serde_json::from_slice(&fs::read(f.path()).unwrap()).unwrap();
        assert_eq!(
            raw,
            serde_json::json!({"barGap":12,"futureField":{"kept":true}})
        );
    }

    #[test]
    fn retry_after_external_write_still_requires_the_reviewed_bytes() {
        let f = CommitFixture::new();
        let lock = f.assert_busy(f.hold_lock());
        // Снаружи поменяли только форматирование JSON: проверяем точную ревизию, а не значения.
        let mut external = f.original.clone();
        external.push(b'\n');
        fs::write(f.path(), &external).unwrap();
        drop(lock);

        assert_eq!(f.commit().unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(f.path()).unwrap(), external);
        assert!(!f.backups().exists());
    }

    #[test]
    fn malformed_and_oversized_fields_block() {
        let b = Settings::default();
        for src in [
            br#"{"barGap":2147483647}"#.as_slice(),
            br#"{"dockSize":-1}"#,
            br#"{"format":"hikari-config","version":2}"#,
            br#"{"widgets":[{"id":1,"kind":"notes","text":"/tmp/file"}]}"#,
        ] {
            assert!(!plan(src, &b, None).can_apply());
        }
    }
}

#[cfg(test)]
mod separator_export_tests {
    use super::*;
    #[test]
    fn separator_portable_config_preserves_duplicates_and_legacy_visibility() {
        let expected = ["cpu", "sep:hidden", "ram", "sep:hidden", "temp", "sep"];
        let mut s = Settings::default();
        s.bar_right = expected.iter().map(|m| m.to_string()).collect();
        let exported = portable(&s);
        assert_eq!(exported["settings"]["barRight"], serde_json::json!(expected));
        let p = plan(&serde_json::to_vec(&exported).unwrap(), &Settings::default(), None);
        assert!(p.can_apply(), "{:?}", p.errors);
        assert_eq!(p.candidate.bar_right, expected);
        let p = plan(br#"{"barRight":["cpu","sep","ram","sep"],"barHidden":["cpu","sep"]}"#, &Settings::default(), None);
        assert!(p.can_apply(), "{:?}", p.errors);
        assert_eq!(p.candidate.bar_right, ["cpu", "sep:hidden", "ram", "sep:hidden"]);
        assert!(!p.candidate.bar_module_hidden("cpu"));
    }
}
