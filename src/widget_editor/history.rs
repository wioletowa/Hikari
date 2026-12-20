//! History and three-way merge for a single widget editing session.
use crate::config::{Settings, Widget};
use crate::widget_layout::Layout;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::{io, sync::Arc};

const STEPS: usize = 48;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Contents {
    // Strings (including photo names) are shared with adjacent steps; no pixels.
    widgets: Vec<Arc<Widget>>,
    layout: Option<Layout>,
}

impl Contents {
    pub(crate) fn read(s: &Settings) -> Self {
        Self::with_previous(s, None)
    }

    fn with_previous(s: &Settings, previous: Option<&Self>) -> Self {
        let old: BTreeMap<_, _> = previous
            .into_iter()
            .flat_map(|p| &p.widgets)
            .map(|w| (w.id, w))
            .collect();
        Self {
            widgets: s
                .widgets
                .iter()
                .map(|w| match old.get(&w.id) {
                    Some(prior) if prior.as_ref() == w => Arc::clone(prior),
                    _ => Arc::new(w.clone()),
                })
                .collect(),
            layout: s.widget_grid.clone(),
        }
    }

    pub(crate) fn install(&self, s: &mut Settings) {
        s.widgets = self.widgets.iter().map(|w| w.as_ref().clone()).collect();
        s.widget_grid.clone_from(&self.layout);
    }
}

pub(super) struct History {
    pub(super) entry: Contents,
    current: Contents,
    undo: VecDeque<Contents>,
    redo: Vec<Contents>,
}

impl History {
    pub(super) fn new(s: &Settings) -> Self {
        let entry = Contents::read(s);
        Self {
            current: entry.clone(),
            entry,
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    pub(super) fn note(&mut self, s: &Settings) -> bool {
        let next = Contents::with_previous(s, Some(&self.current));
        if self.current == next {
            return false;
        }
        self.redo.clear();
        self.undo
            .push_back(std::mem::replace(&mut self.current, next));
        if self.undo.len() > STEPS {
            self.undo.pop_front();
        }
        true
    }

    pub(super) fn replay(&mut self, redo: bool, s: &mut Settings) -> bool {
        let option = if redo {
            self.redo.pop()
        } else {
            self.undo.pop_back()
        };
        let Some(next) = option else { return false };
        next.install(s);
        let old = std::mem::replace(&mut self.current, next);
        if redo {
            self.undo.push_back(old);
        } else {
            self.redo.push(old);
        }
        true
    }
}

fn conflict(path: &str) -> io::Error {
    io::Error::other(format!("Настройки виджета изменены извне: {path}"))
}

// Only merge disjoint object properties. Conflicting replacements/deletions,
// including reordered photo lists, are rejected before the settings write.
fn merge_value(
    before: Option<&Value>,
    local: Option<&Value>,
    disk: Option<&Value>,
    path: &str,
) -> io::Result<Option<Value>> {
    if before == local || disk == local {
        return Ok(disk.cloned());
    }
    if before == disk {
        return Ok(local.cloned());
    }
    if let (Some(Value::Object(b)), Some(Value::Object(l)), Some(Value::Object(d))) =
        (before, local, disk)
    {
        let keys: BTreeSet<_> = b.keys().chain(l.keys()).chain(d.keys()).collect();
        let mut out = Map::new();
        for key in keys {
            if let Some(value) =
                merge_value(b.get(key), l.get(key), d.get(key), &format!("{path}/{key}"))?
            {
                out.insert(key.clone(), value);
            }
        }
        return Ok(Some(Value::Object(out)));
    }
    Err(conflict(path))
}

fn widget_map(ws: &[Arc<Widget>]) -> io::Result<BTreeMap<u32, Value>> {
    ws.iter()
        .map(|w| Ok((w.id, serde_json::to_value(w.as_ref())?)))
        .collect()
}

fn entry(layout: &Option<Layout>, id: u32) -> Option<&crate::widget_layout::Entry> {
    layout.as_ref().and_then(|l| l.entries.get(&id))
}

pub(crate) fn merge_into(
    before: &Contents,
    local: &Contents,
    disk: &mut Settings,
) -> io::Result<()> {
    if before == local {
        return Ok(());
    }
    let b = widget_map(&before.widgets)?;
    let l = widget_map(&local.widgets)?;
    let disk_contents = Contents::read(disk);
    let d = widget_map(&disk_contents.widgets)?;
    let ids: BTreeSet<u32> = b.keys().chain(l.keys()).chain(d.keys()).copied().collect();
    let mut resolved = BTreeMap::<u32, Widget>::new();
    for id in ids {
        // Moving a widget and removing it is a conflict even though those
        // changes live in separate fields of settings.json.
        let (be, le, de) = (
            entry(&before.layout, id),
            entry(&local.layout, id),
            entry(&disk.widget_grid, id),
        );
        if b.contains_key(&id)
            && ((!l.contains_key(&id) && d.contains_key(&id) && be != de)
                || (!d.contains_key(&id) && l.contains_key(&id) && be != le))
        {
            return Err(conflict(&format!("#{id}/placement")));
        }
        if !b.contains_key(&id) && l.contains_key(&id) && d.contains_key(&id) {
            return Err(conflict(&format!("#{id}/id")));
        }
        // An edge resize and a move of the same tile are each one action.
        // Merging two different complete placements can manufacture a third,
        // never-previewed geometry (or combine sizes and free-position ratios).
        if le != be && de != be && le != de {
            return Err(conflict(&format!("#{id}/placement")));
        }
        if let (Some(bw), Some(lw), Some(dw)) = (b.get(&id), l.get(&id), d.get(&id)) {
            if (dw.get("kind") != bw.get("kind") && (lw != bw || le != be) && lw != dw)
                || (lw.get("kind") != bw.get("kind") && (dw != bw || de != be) && lw != dw)
            {
                return Err(conflict(&format!("#{id}/kind")));
            }
        }
        if let Some(value) = merge_value(b.get(&id), l.get(&id), d.get(&id), &format!("#{id}"))? {
            resolved.insert(id, serde_json::from_value(value)?);
        }
    }
    let encode_layout = |l: &Option<Layout>| l.as_ref().map(serde_json::to_value).transpose();
    let (b, l, d) = (
        encode_layout(&before.layout)?,
        encode_layout(&local.layout)?,
        encode_layout(&disk.widget_grid)?,
    );
    let layout = merge_value(b.as_ref(), l.as_ref(), d.as_ref(), "widgetGrid")?
        .map(serde_json::from_value)
        .transpose()?;
    // Keep on-disk ordering; append our additions in editor order.
    let widgets = disk
        .widgets
        .iter()
        .map(|w| w.id)
        .chain(local.widgets.iter().map(|w| w.id))
        .filter_map(|id| resolved.remove(&id))
        .collect();
    disk.widgets = widgets;
    disk.widget_grid = layout;
    Ok(())
}

// Diff normalized settings, but write only their changed pieces into the raw document:
// external/future keys and spellings on untouched controls don't disappear.
pub(crate) fn render_settings_delta(
    raw: Map<String, Value>,
    before: &Settings,
    after: &Settings,
) -> io::Result<String> {
    let b = serde_json::to_value(before)?;
    let a = serde_json::to_value(after)?;
    let value = overlay(Some(&Value::Object(raw)), Some(&b), Some(&a), "").unwrap_or(a);
    Ok(serde_json::to_string_pretty(&value)? + "\n")
}

fn overlay(raw: Option<&Value>, b: Option<&Value>, a: Option<&Value>, key: &str) -> Option<Value> {
    if b == a {
        return raw.cloned();
    }
    if let (Some(Value::Object(raw)), Some(Value::Object(old)), Some(Value::Object(new))) =
        (raw, b, a)
    {
        let mut out = raw.clone();
        let keys: BTreeSet<_> = old.keys().chain(new.keys()).collect();
        for key in keys {
            if old.get(key) == new.get(key) {
                continue;
            }
            if let Some(value) = overlay(raw.get(key), old.get(key), new.get(key), key) {
                out.insert(key.clone(), value);
            } else {
                out.remove(key);
            }
        }
        return Some(Value::Object(out));
    }
    if let (true, Some(Value::Array(raw)), Some(Value::Array(old)), Some(Value::Array(new))) =
        (key == "widgets", raw, b, a)
    {
        let id = |v: &Value| v.get("id").and_then(Value::as_u64);
        // Old configs without numeric IDs are reserialized as a whole; other
        // fields remain untouched. Numeric-ID rows preserve unknown metadata.
        if raw.iter().all(|v| id(v).is_some()) {
            let rows = new
                .iter()
                .map(|w| {
                    let prior = old.iter().find(|p| id(p) == id(w));
                    let source = raw.iter().find(|p| id(p) == id(w));
                    overlay(source, prior, Some(w), "").unwrap_or_else(|| w.clone())
                })
                .collect();
            return Some(Value::Array(rows));
        }
    }
    a.cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget_layout::{Position, Span};

    fn base() -> Settings {
        let mut s = Settings::default();
        s.widgets = vec![Widget::new(1, "clock"), Widget::new(2, "photo")];
        s.widget_grid = Some(Layout::default());
        place(&mut s, 1, 0);
        place(&mut s, 2, 1);
        s
    }

    fn place(s: &mut Settings, id: u32, col: u8) {
        s.widget_grid.as_mut().unwrap().apply(
            id,
            "A",
            Span::new(1, 1),
            Position::Grid {
                col,
                row: 0,
                cols: 10,
                rows: 5,
            },
        );
    }

    #[test]
    fn step_noop_and_branch() {
        let mut s = base();
        let mut h = History::new(&s);
        assert!(!h.note(&s));
        for col in 2..6 {
            place(&mut s, 1, col);
        }
        assert!(h.note(&s));
        s.widgets[0].color = "#777777".into();
        assert!(h.note(&s));
        assert!(h.replay(false, &mut s));
        assert_eq!(s.widgets[0].color, h.entry.widgets[0].color);
        assert!(h.replay(false, &mut s));
        assert_eq!(Contents::read(&s), h.entry);
        assert!(!h.replay(false, &mut s));
        assert!(h.replay(true, &mut s));
        assert!(!h.note(&s));
        assert!(!h.redo.is_empty());
        s.widgets.remove(1);
        assert!(h.note(&s));
        assert!(!h.replay(true, &mut s));
    }

    #[test]
    fn capped_history_keeps_session_entry() {
        let mut s = base();
        let mut h = History::new(&s);
        let original = h.entry.clone();
        for i in 0..STEPS + 10 {
            s.widgets[0].text = format!("note {i}");
            h.note(&s);
        }
        assert_eq!(h.undo.len(), STEPS);
        assert_eq!(h.entry, original);
        assert!(Arc::ptr_eq(&h.current.widgets[1], &h.entry.widgets[1]));
        h.entry.install(&mut s);
        assert_eq!(Contents::read(&s), original);
    }

    #[test]
    fn merge_preserves_disk_edits_and_merges_disjoint_fields_on_same_widget() {
        let s = base();
        let mut mine = s.clone();
        mine.widgets[0].color = "#777777".into();
        place(&mut mine, 1, 2);
        let mut disk = s.clone();
        disk.widgets[0].font_family = "Mono".into();
        disk.widgets.push(Widget::new(3, "calendar"));
        place(&mut disk, 3, 5);
        let out = disk.widget_grid.as_ref().unwrap().entries[&3].clone();
        merge_into(&Contents::read(&s), &Contents::read(&mine), &mut disk).unwrap();
        assert_eq!(disk.widgets[0].color, "#777777");
        assert_eq!(disk.widgets[0].font_family, "Mono");
        assert_eq!(disk.widgets.len(), 3);
        assert_eq!(disk.widget_grid.as_ref().unwrap().entries[&3], out);
        assert_eq!(
            disk.widget_grid.as_ref().unwrap().entries[&1],
            mine.widget_grid.unwrap().entries[&1]
        );
    }

    #[test]
    fn concurrent_new_id_and_incompatible_moves_fail() {
        let s = base();
        let mut mine = s.clone();
        let mut disk = s.clone();
        place(&mut mine, 1, 2);
        place(&mut disk, 1, 4);
        assert!(merge_into(&Contents::read(&s), &Contents::read(&mine), &mut disk).is_err());
        let mut mine = s.clone();
        let mut disk = s.clone();
        mine.widgets.push(Widget::new(8, "clock"));
        disk.widgets.push(Widget::new(8, "clock"));
        assert!(merge_into(&Contents::read(&s), &Contents::read(&mine), &mut disk).is_err());
    }

    #[test]
    #[ignore = "opt-in: explicit synthetic XDG_CONFIG_HOME (HIKARI_WIDGET_HISTORY_PREVIEW)"]
    fn widget_done_lock_is_nonblocking() {
        let root = std::env::var_os("HIKARI_WIDGET_HISTORY_PREVIEW").expect("synthetic QA root");
        let root = std::path::Path::new(&root).canonicalize().unwrap();
        let config = crate::config::config_dir().canonicalize().unwrap();
        assert!(config.starts_with(root));
        let held = crate::config::settings_try_lock().unwrap();
        let now = std::time::Instant::now();
        assert_eq!(
            crate::config::settings_try_lock().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(now.elapsed() < std::time::Duration::from_secs(1));
        drop(held);
        assert!(crate::config::settings_try_lock().is_ok());
    }

    #[test]
    fn writer_preserves_external_keys_and_untouched_widget_representations() {
        let raw = serde_json::json!({
            "futureField": {"arbitrary": 1},
            "widgets": [
                {"id": 41, "kind": "clock", "color": "accent", "futureWidgetField": "hello"},
                {"id": 42, "kind": "calendar", "futureWidgetField": 123}
            ]
        });
        let file = raw.as_object().unwrap().clone();
        let before = Settings::from_disk(file.clone());
        let mut after = before.clone();
        after.widget_mut(41).unwrap().color = "#777777".into();
        let text = render_settings_delta(file, &before, &after).unwrap();
        let actual: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(actual["futureField"], raw["futureField"]);
        assert_eq!(actual["widgets"][0]["futureWidgetField"], "hello");
        assert_eq!(actual["widgets"][0]["color"], "#777777");
        assert_eq!(actual["widgets"][1], raw["widgets"][1]);
    }

    #[test]
    fn photo_references_survive_delete_duplicate_and_redo() {
        let mut s = base();
        let name = "photo-0123456789ab0123456789ab.png".to_string();
        s.widgets[1].photo.images.push(name.clone());
        let mut history = History::new(&s);
        let mut duplicate = s.widgets[1].clone();
        duplicate.id = 3;
        s.widgets.push(duplicate);
        history.note(&s);
        s.widgets.remove(1);
        history.note(&s);
        assert!(history.replay(false, &mut s));
        assert_eq!(s.widgets[1].photo.images, vec![name.clone()]);
        assert_eq!(s.widgets[2].photo.images, vec![name.clone()]);
        assert!(history.replay(true, &mut s));
        assert_eq!(s.widgets[1].id, 3);
        assert_eq!(s.widgets[1].photo.images, vec![name.clone()]);
        history.entry.install(&mut s);
        assert_eq!(s.widgets[1].id, 2);
        assert_eq!(s.widgets[1].photo.images, vec![name]);
    }

    #[test]
    fn confirmed_import_rejects_stale_revision_after_widget_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let original = base();
        let raw = original.to_json().into_bytes();
        std::fs::write(&path, &raw).unwrap();
        let plan = crate::config_plan::plan(br#"{"barGap":12}"#, &original, Some(raw.clone()));
        assert!(plan.can_apply(), "{:?}", plan.errors);
        let mut draft = original.clone();
        let mut history = History::new(&draft);
        place(&mut draft, 1, 2);
        history.note(&draft);
        assert!(history.replay(false, &mut draft));
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        assert!(history.replay(true, &mut draft));
        let out = render_settings_delta(serde_json::from_slice(&raw).unwrap(), &original, &draft)
            .unwrap();
        crate::config::write_atomic(&path, &out).unwrap();
        let err = crate::config_plan::commit_fixture(&path, &plan, dir.path()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&path).unwrap(), out.as_bytes());
        let reloaded = Settings::parse_disk(serde_json::from_str(&out).unwrap());
        assert_eq!(reloaded.widget_grid, draft.widget_grid);
    }

    #[test]
    fn widget_save_keeps_confirmed_import_and_photos() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut original = base();
        original.widgets[1]
            .photo
            .images
            .push("photo-0123456789ab0123456789ab.png".into());
        let raw = original.to_json().into_bytes();
        std::fs::write(&path, &raw).unwrap();
        let p = crate::config_plan::plan(br#"{"barGap":12}"#, &original, Some(raw));
        assert!(matches!(
            crate::config_plan::commit_fixture(&path, &p, dir.path()).unwrap(),
            crate::config_plan::CommitOutcome::Saved { .. }
        ));
        let imported: Map<String, Value> =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let before_save = Settings::parse_disk(imported.clone());
        let mut merged = before_save.clone();
        let mut draft = original.clone();
        place(&mut draft, 1, 2);
        merge_into(
            &Contents::read(&original),
            &Contents::read(&draft),
            &mut merged,
        )
        .unwrap();
        let bytes = render_settings_delta(imported, &before_save, &merged).unwrap();
        crate::config::write_atomic(&path, &bytes).unwrap();
        let final_set =
            Settings::parse_disk(serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap());
        assert_eq!(final_set.bar_gap, 12);
        assert_eq!(final_set.widget_grid, draft.widget_grid);
        assert_eq!(
            final_set.widgets[1].photo.images,
            original.widgets[1].photo.images
        );
    }

    #[test]
    fn bluetooth_slot_and_plate_options_roundtrip_through_local_config_and_undo() {
        let mut draft = base();
        let old: Widget =
            serde_json::from_str(r#"{"kind":"btbattery","id":9,"frame":false}"#).unwrap();
        assert!(!old.bt_fixed_slots);
        draft.widgets.push(old);
        let mut h = History::new(&draft);
        let w = draft.widget_mut(9).unwrap();
        crate::widgets::set_opt(w, "bt_fixed_slots", "");
        crate::widgets::set_opt(w, "frame", "");
        crate::widgets::set_opt(w, "plate_shape", "round");
        assert!(h.note(&draft));
        let persisted = Settings::parse_disk(serde_json::from_str(&draft.to_json()).unwrap());
        assert_eq!(
            persisted.widgets.last().unwrap(),
            draft.widgets.last().unwrap()
        );
        assert!(h.replay(false, &mut draft));
        let w = draft.widget_mut(9).unwrap();
        assert!(!w.bt_fixed_slots && !w.frame);
        assert!(w.plate_shape.is_empty());
        assert!(h.replay(true, &mut draft));
        let w = draft.widget_mut(9).unwrap();
        assert!(w.bt_fixed_slots && w.frame);
        assert_eq!(w.plate_shape, "round");
        crate::widgets::set_opt(w, "reset", "");
        assert!(!w.bt_fixed_slots && w.frame);
    }

    #[test]
    fn same_field_and_move_delete_conflicts_are_atomic() {
        let s = base();
        let mut mine = s.clone();
        mine.widgets[0].color = "#777777".into();
        let mut disk = s.clone();
        disk.widgets[0].color = "#FFFFFF".into();
        let before = Contents::read(&disk);
        assert!(merge_into(&Contents::read(&s), &Contents::read(&mine), &mut disk).is_err());
        assert_eq!(Contents::read(&disk), before);
        disk = s.clone();
        mine = s.clone();
        mine.widgets.remove(1);
        mine.widget_grid.as_mut().unwrap().entries.remove(&2);
        place(&mut disk, 2, 4);
        let before = Contents::read(&disk);
        assert!(merge_into(&Contents::read(&s), &Contents::read(&mine), &mut disk).is_err());
        assert_eq!(Contents::read(&disk), before);
    }
}
