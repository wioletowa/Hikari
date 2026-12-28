//! Раскладка виджетов. Координаты — логические, без тени и поля анимации.
mod catalog;
mod geometry;
mod migrate;

pub use catalog::{catalog, SpanSpec};
pub use geometry::{Grid, Proposal, MIN_FREE_H, MIN_FREE_W};
pub(crate) use migrate::{effective_span, retain_current};
#[allow(unused_imports)]
pub use migrate::{resolve_widgets, seed_widgets};
pub use migrate::{resolve_widgets_with_specs, seed_widgets_with_specs};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[serde(rename = "8x4")]
    Large,
    #[default]
    #[serde(rename = "10x5")]
    Medium,
    #[serde(rename = "12x6")]
    Dense,
}
impl Preset {
    pub fn dims(self) -> (u8, u8) {
        match self {
            Self::Large => (8, 4),
            Self::Medium => (10, 5),
            Self::Dense => (12, 6),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub w: u8,
    pub h: u8,
}
impl Span {
    pub const fn new(w: u8, h: u8) -> Self {
        Self { w, h }
    }
}

/// Визуализатор лежит поверх остальных: места не занимает и никого не сдвигает
pub fn floats(kind: &str) -> bool {
    kind == crate::widget_viz::KIND
}

/// Мини-виджет занимает четверть клетки
pub fn mini(w: &crate::config::Widget) -> bool {
    w.kind == crate::widget_folder::KIND && w.folder.mini
}

/// Размер произвольной рамки в логических пикселях и исходная рабочая область.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeSize {
    pub w: i32,
    pub h: i32,
    pub ref_w: i32,
    pub ref_h: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "mode",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Position {
    Grid {
        col: u8,
        row: u8,
        cols: u8,
        rows: u8,
    },
    /// Смещение от safe bounds + исходные доступные расстояния перемещения.
    Free {
        x: i32,
        y: i32,
        ref_w: i32,
        ref_h: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<FreeSize>,
    },
    AutoObject,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub output: String,
    pub position: Position,
    pub span: Span,
    #[serde(default)]
    pub z: u64,
    /// Не хватило места при добавлении; пробовать только после старых мест.
    #[serde(default, skip_serializing_if = "is_false")]
    deferred: bool,
    /// Мини-виджет: четверть своей клетки (0 слева сверху, 1 справа сверху, 2, 3 — снизу).
    /// Отдельным полем, чтобы прежний hikari с теми же настройками прочитал файл.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quarter: Option<u8>,
}
fn is_false(value: &bool) -> bool {
    !*value
}
/// Положение и размер до первого переноса. Исходные поля Widget тоже оставляем
/// нетронутыми: прежняя версия Hikari всё ещё может прочитать файл.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Legacy {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub size: String,
    pub auto: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Layout {
    pub version: u32,
    pub preset: Preset,
    pub entries: BTreeMap<u32, Entry>,
    pub legacy: BTreeMap<u32, Legacy>,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            version: 1,
            preset: Preset::Medium,
            entries: BTreeMap::new(),
            legacy: BTreeMap::new(),
        }
    }
}
impl Layout {
    /// Запись только после отпускания мыши / выбора кнопки. Другие виджеты не двигаем.
    pub fn apply(&mut self, id: u32, output: &str, span: Span, position: Position) {
        if self.version != 1 || output.is_empty() || span.w == 0 || span.h == 0 {
            return;
        }
        let prev = self.entries.get(&id);
        let top = prev.is_none_or(|p| {
            matches!(position, Position::Free { .. })
                && (p.position != position || p.span != span || p.output != output)
        });
        let z = if top {
            self.next_z()
        } else {
            prev.map_or(0, |p| p.z)
        };
        self.entries.insert(
            id,
            Entry {
                output: output.to_owned(),
                span,
                position,
                z,
                deferred: false,
                quarter: None,
            },
        );
    }

    pub fn set_quarter(&mut self, id: u32, quarter: Option<u8>) {
        if let Some(e) = self.entries.get_mut(&id) {
            e.quarter = quarter;
        }
    }

    fn next_z(&mut self) -> u64 {
        let highest = self.entries.values().map(|p| p.z).max().unwrap_or(0);
        if let Some(z) = highest.checked_add(1) {
            return z;
        }
        // JSON можно отредактировать руками. После u64::MAX уплотняем
        // порядковые номера, сохраняя слой каждого виджета относительно соседей.
        let mut order: Vec<_> = self.entries.iter().map(|(&id, p)| (p.z, id)).collect();
        order.sort_unstable();
        for (i, &(_, id)) in order.iter().enumerate() {
            self.entries.get_mut(&id).unwrap().z = i as u64;
        }
        order.len() as u64
    }
}

#[cfg(test)]
mod tests;
