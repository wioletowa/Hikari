//! Расстановка виджетов. До отпускания кнопки меняется только предпросмотр.
pub(crate) mod history;
mod paint;
// новый экран редактора: пока только в снимках
#[cfg_attr(not(test), allow(dead_code))]
mod stage;
pub use paint::{draw_grid, draw_handles, draw_miniature, draw_toolbar};

use crate::app::{App, SKind, State};
use crate::config::Widget;
use crate::gfx::R;
use crate::menu::{MAct, MItem, MenuState};
use crate::ui::Act;
use crate::widget_layout::{Grid, Position, Preset, Span, MIN_FREE_H, MIN_FREE_W};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

#[derive(Clone, Copy, PartialEq)]
enum Motion {
    Move,
    Edge(u8),
    Choose(Span),
}

#[derive(Clone)]
struct Gesture {
    id: u32,
    output: String,
    from: R,
    motion: Motion,
    dx: i32,
    dy: i32,
}

struct View {
    output: String,
    requested: Option<R>,
    target: Option<R>,
    intersections: Vec<R>,
}

#[derive(Default)]
pub struct Editor {
    gesture: Option<Gesture>,
    view: Option<View>,
    notice: bool,
    px_preview: Option<(u32, R)>,
    history: Option<history::History>,
    removed_photos: std::collections::BTreeSet<String>,
    last_id: u32,
}

// Часы за объектом остаются слоем обычных часов, а не отдельным пунктом добавления.
fn addable_widget_kinds() -> impl Iterator<Item = (&'static str, &'static str)> {
    crate::widgets::KINDS.iter().copied().filter(|(kind, _)| *kind != "wallclock")
}

fn span_px(grid: &Grid, span: Span) -> Option<(i32, i32)> {
    grid.size(span)
}

pub(crate) fn actual_span(st: &State, widget: &Widget) -> Span {
    let spec = crate::widget_runtime::span_spec(st, widget);
    let preferred = st
        .set
        .widget_grid
        .as_ref()
        .and_then(|l| l.entries.get(&widget.id))
        .map(|e| e.span);
    if let Some((out, r)) = st.widget_frames.get(&widget.id) {
        if let Some(g) = st.widget_grids.get(out) {
            if let Some(span) = spec
                .allowed
                .iter()
                .copied()
                .find(|&s| spec.fits(g, s) && span_px(g, s) == Some((r.w, r.h)))
            {
                return span;
            }
        }
    }
    preferred
        .filter(|s| spec.allowed.contains(s))
        .unwrap_or(spec.default)
}

fn is_custom(p: Position) -> bool {
    matches!(p, Position::Free { size: Some(_), .. })
}

fn widget_custom(st: &State, id: u32) -> bool {
    st.set
        .widget_grid
        .as_ref()
        .and_then(|l| l.entries.get(&id))
        .is_some_and(|e| is_custom(e.position))
}

pub(crate) fn size_label(st: &State, w: &Widget) -> String {
    let custom = st
        .widget_editor
        .px_preview
        .filter(|(id, _)| *id == w.id)
        .map(|(_, r)| r)
        .or_else(|| {
            widget_custom(st, w.id)
                .then(|| st.widget_frames.get(&w.id).map(|(_, r)| *r))
                .flatten()
        });
    if let Some(r) = custom {
        return format!("{}×{} px", r.w, r.h);
    }
    let s = actual_span(st, w);
    format!("{}×{}", s.w, s.h)
}

pub(crate) fn resize_moved(edge: u8, dx: f64, dy: f64) -> bool {
    match edge {
        0 | 2 => dx.round() != 0.0,
        1 | 3 => dy.round() != 0.0,
        _ => false,
    }
}

/// При Shift едет только одна координата границы. Cоседняя ось и противоположная
/// грань остаются на месте, даже если упёрлись в минимум или край safe bounds.
fn free_edge(bounds: R, from: R, edge: u8, dx: i32, dy: i32) -> Option<R> {
    let l = from.x;
    let t = from.y;
    let r = from.right();
    let b = from.bottom();
    // Снимок начала жеста может устареть, если подключили/отключили выход.
    let within = from.w >= MIN_FREE_W
        && from.h >= MIN_FREE_H
        && l >= bounds.x
        && t >= bounds.y
        && r <= bounds.right()
        && b <= bounds.bottom();
    if !within {
        return None;
    }
    let (a, c, z, v) = match edge {
        0 => (
            l.saturating_add(dx).clamp(bounds.x, r - MIN_FREE_W),
            t,
            r,
            b,
        ),
        1 => (
            l,
            t.saturating_add(dy).clamp(bounds.y, b - MIN_FREE_H),
            r,
            b,
        ),
        2 => (
            l,
            t,
            r.saturating_add(dx).clamp(l + MIN_FREE_W, bounds.right()),
            b,
        ),
        3 => (
            l,
            t,
            r,
            b.saturating_add(dy).clamp(t + MIN_FREE_H, bounds.bottom()),
        ),
        _ => return None,
    };
    Some(R::new(a, c, z - a, v - c))
}

/// Грань: слева, сверху, справа, снизу. Для квадратного вида вторая ось растёт от центра.
fn anchored(r: R, edge: u8, w: i32, h: i32) -> (i32, i32) {
    match edge {
        0 => (r.right() - w, r.y + (r.h - h).div_euclid(2)),
        1 => (r.x + (r.w - w).div_euclid(2), r.bottom() - h),
        2 => (r.x, r.y + (r.h - h).div_euclid(2)),
        _ => (r.x + (r.w - w).div_euclid(2), r.y),
    }
}
fn edge_span(
    grid: &Grid,
    from: R,
    edge: u8,
    delta: (i32, i32),
    allowed: impl IntoIterator<Item = Span>,
) -> Option<Span> {
    let horizontal = edge == 0 || edge == 2;
    let desired = match edge {
        0 => from.w.saturating_sub(delta.0),
        2 => from.w.saturating_add(delta.0),
        1 => from.h.saturating_sub(delta.1),
        _ => from.h.saturating_add(delta.1),
    };
    allowed
        .into_iter()
        .filter_map(|s| {
            let (w, h) = span_px(grid, s)?;
            let (a, b) = if horizontal {
                (desired.abs_diff(w), from.h.abs_diff(h))
            } else {
                (desired.abs_diff(h), from.w.abs_diff(w))
            };
            Some(((a, b, s.w, s.h), s))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, s)| s)
}

/// Рамки, которые виджету нельзя перекрыть. Визуализатор ложится поверх кого угодно и сам не мешает
fn obstacles(st: &State, w: &Widget, out: &str) -> Vec<R> {
    use crate::widget_layout::floats;
    if floats(&w.kind) {
        return vec![];
    }
    st.widget_frames
        .iter()
        .filter(|(id, (o, _))| {
            **id != w.id && o == out && !st.set.widgets.iter().any(|x| x.id == **id && floats(&x.kind))
        })
        .map(|(_, (_, r))| *r)
        .collect()
}

/// Переполнение и отключённые выходы не одно и то же. Выключенные пользователем
/// виджеты не считаем потерянными при обычном просмотре рабочего стола.
fn missing<'a>(st: &'a State, out: &'a str) -> impl Iterator<Item = (&'a Widget, bool)> {
    st.set.widgets.iter().filter_map(move |w| {
        if st.locked
            || !st.set.widgets_shown
            || (!w.on && !(st.editing && st.widget_edit_out == out))
            || st.widget_frames.contains_key(&w.id)
        {
            return None;
        }
        let entry = st
            .set
            .widget_grid
            .as_ref()
            .filter(|l| l.version == 1)?
            .entries
            .get(&w.id)?;
        let offline = !st.widget_grids.contains_key(&entry.output);
        (offline || entry.output == out).then_some((w, offline))
    })
}
fn calculate(
    st: &State,
    g: &Gesture,
    shift: bool,
) -> Option<(Span, crate::widget_layout::Proposal)> {
    let w = st.set.widgets.iter().find(|w| w.id == g.id)?;
    let grid = st.widget_grids.get(&g.output)?;
    let current = actual_span(st, w);
    let spec = crate::widget_runtime::span_spec(st, w);
    let custom = widget_custom(st, g.id);
    let others = obstacles(st, w, &g.output);
    if shift {
        let exact = match g.motion {
            Motion::Edge(edge) => Some(free_edge(grid.bounds, g.from, edge, g.dx, g.dy)?),
            Motion::Move if custom => Some(R::new(
                g.from.x.saturating_add(g.dx),
                g.from.y.saturating_add(g.dy),
                g.from.w,
                g.from.h,
            )),
            _ => None,
        };
        if let Some(rect) = exact {
            return Some((current, grid.propose_free_rect(rect, &others)));
        }
    }

    let (span, x, y, free) = match g.motion {
        Motion::Move => {
            let span = if !custom && spec.fits(grid, current) {
                current
            } else {
                spec.closest(grid, g.from.w, g.from.h)?
            };
            (
                span,
                g.from.x.saturating_add(g.dx),
                g.from.y.saturating_add(g.dy),
                shift,
            )
        }
        Motion::Edge(edge) => {
            let options = spec.allowed.iter().copied().filter(|&s| spec.fits(grid, s));
            let span = edge_span(grid, g.from, edge, (g.dx, g.dy), options)?;
            let (w, h) = span_px(grid, span)?;
            let (x, y) = anchored(g.from, edge, w, h);
            (span, x, y, false)
        }
        Motion::Choose(span) => {
            if !spec.fits(grid, span) {
                return None;
            }
            (span, g.from.x, g.from.y, false)
        }
    };
    Some((span, grid.propose(span, x, y, free, &others)))
}

fn keeps_auto(w: &Widget, motion: Motion, pos: Position) -> bool {
    w.kind == "wallclock" && w.auto && motion != Motion::Move && !is_custom(pos)
}

fn commit_gesture(st: &mut State, g: &Gesture, shift: bool) -> bool {
    if st.set.widget_grid.as_ref().is_none_or(|l| l.version != 1) {
        return false;
    }
    let Some((span, p)) = calculate(st, g, shift) else {
        return false;
    };
    let Some((pos, _)) = p.target else {
        return false;
    };
    let Some(w) = st.set.widget_mut(g.id) else {
        return false;
    };
    let auto = keeps_auto(w, g.motion, pos);
    if w.kind == "wallclock" {
        w.auto = auto;
    }
    let Some(l) = st.set.widget_grid.as_mut() else {
        return false;
    };
    l.apply(
        g.id,
        &g.output,
        span,
        if auto { Position::AutoObject } else { pos },
    );
    true
}
impl Editor {
    pub(crate) fn release_committed_history(&mut self) {
        self.history = None;
    }

    pub(crate) fn next_widget_id(&self, s: &crate::config::Settings) -> u32 {
        let id = s.next_widget_id();
        if self.history.is_some() {
            id.max(self.last_id.saturating_add(1))
        } else {
            id
        }
    }
}

impl App {
    pub(crate) fn widget_history_begin(&mut self) {
        let e = &mut self.st.widget_editor;
        *e = Editor::default();
        e.history = Some(history::History::new(&self.st.set));
    }

    pub(crate) fn widget_history_abandon(&mut self) {
        if self.st.widget_editor.history.take().is_some() {
            // An explicit save for an unrelated action may already have loaded newer
            // on-disk widgets while keeping the draft visible. Never re-save stale entry data.
            history::Contents::read(&self.set_saved).install(&mut self.st.set);
        }
        self.st.widget_editor = Editor::default();
    }

    pub(crate) fn widget_history_note(&mut self) {
        let Some(h) = self.st.widget_editor.history.as_mut() else { return };
        if h.note(&self.st.set) {
            self.dirty(&SKind::EditBar);
        }
    }

    pub(crate) fn widget_history_remove_photos(&mut self, names: &[String]) {
        if self.st.widget_editor.history.is_some() {
            self.st.widget_editor.removed_photos.extend(names.iter().cloned());
        } else {
            self.st.photo.mark_removal(names);
        }
    }

    pub(crate) fn widget_editor_finish(&mut self) {
        let Some(history) = self.st.widget_editor.history.as_ref() else { return };
        let before = history.entry.clone();
        let photos: Vec<_> = self.st.widget_editor.removed_photos.iter().cloned().collect();
        if let Err(e) = self.widget_save_transaction(&before, &photos) {
            self.toast_note("Виджеты не сохранены", &e.to_string());
            return;
        }
        self.close_menu();
        self.set_editing(false);
        self.settings_changed();
    }

    pub(crate) fn widget_editor_abandon(&mut self) {
        self.close_menu();
        self.set_editing(false);
    }

    pub(crate) fn widget_editor_history_key(&mut self, e: &KeyEvent) -> bool {
        if self.st.config_test.is_some()
            || !self.st.editing || !self.mods.ctrl || self.mods.alt || self.mods.logo
            || self.st.field_focus.is_some() || crate::keys::latin_letter(e) != Some('Z')
        {
            return false;
        }
        // During a gesture the visible proposal is not part of history.
        if self.st.widget_editor.gesture.is_some()
            || self.press.as_ref().is_some_and(|p| matches!(p.act, Act::WDrag(_) | Act::WResize(..)))
        {
            return true;
        }
        let Some(h) = self.st.widget_editor.history.as_mut() else { return true };
        if h.replay(self.mods.shift, &mut self.st.set) {
            self.st.widget_editor.notice = false;
            if self.st.set.widget_mut(self.st.sel_widget).is_none() {
                self.select_widget(0);
            }
            if self.st.menu.as_ref().and_then(|m| m.widget).is_some_and(|id|
                !self.st.set.widgets.iter().any(|w| w.id == id))
            {
                self.close_menu();
            }
            self.sync_widgets();
            self.desk_relayout();
            self.menu_refresh();
            self.photo_tick();
            self.dirty(&SKind::EditGrid);
            self.dirty(&SKind::EditHandles);
            self.dirty(&SKind::EditBar);
            // Appearance-only changes have the same frame and may have no focus;
            // compositor surface reuse alone therefore won't redraw them.
            self.dirty_where(|k| matches!(k, SKind::Widget(_) | SKind::WallClock));
            self.dirty(&SKind::Settings);
        }
        true
    }

    pub fn widget_editor_cancel(&mut self) {
        if self
            .press
            .as_ref()
            .is_some_and(|p| matches!(p.act, Act::WDrag(_) | Act::WResize(..)))
        {
            self.press = None;
        }
        let e = &mut self.st.widget_editor;
        e.gesture = None; e.view = None; e.px_preview = None; e.notice = false;
        self.dirty(&SKind::EditHandles);
        self.dirty(&SKind::EditBar);
    }

    fn widget_space_warning(&mut self) {
        self.st.widget_editor.notice = true;
        self.dirty(&SKind::EditBar);
    }

    pub(crate) fn widget_editor_motion(&mut self, id: u32, edge: Option<u8>, dx: f64, dy: f64) {
        if !self.st.editing {
            return;
        }
        if self.st.widget_editor.gesture.is_none() {
            let output = self.st.widget_edit_out.clone();
            let Some(from) = self.widget_editor_painted_rect(id, &output) else {
                return;
            };
            self.st.widget_editor.gesture = Some(Gesture {
                id,
                output,
                from,
                motion: edge.map(Motion::Edge).unwrap_or(Motion::Move),
                dx: 0,
                dy: 0,
            });
        }
        let Some(g) = self.st.widget_editor.gesture.as_mut() else { return };
        if g.id != id {
            return;
        }
        (g.dx, g.dy) = (dx.round() as i32, dy.round() as i32);
        self.widget_editor_modifiers_changed();
    }

    pub fn widget_editor_modifiers_changed(&mut self) {
        let Some(g) = self.st.widget_editor.gesture.clone() else {
            return;
        };
        let id = g.id;
        let output = g.output.clone();
        let mut px_preview = None;
        let view = calculate(&self.st, &g, self.mods.shift).map(|(span, mut p)| {
            px_preview = p.target.filter(|(pos, _)| is_custom(*pos)).map(|(_, r)| (id, r));
            let auto = p.target.and_then(|(pos, _)| {
                self.st.set.widgets.iter().find(|w| w.id == id && keeps_auto(w, g.motion, pos)).cloned()
            });
            if let Some(w) = auto {
                if let Some(grid) = self.st.widget_grids.get(&output).copied() {
                    if let Some(r) = self.widget_auto_object_frame(&w, &output, &grid, span) {
                        // Точка обычной привязки не сохраняется в режиме «за объектом».
                        p.requested = None;
                        p.target = Some((Position::AutoObject, r));
                        p.intersections = self.st.widget_frames.iter()
                            .filter(|(other, (out, _))| **other != id && out == &output)
                            .map(|(_, (_, placed))| r.inter(placed))
                            .filter(|r| !r.empty())
                            .collect();
                    }
                }
            }
            View {
                output,
                requested: p.requested,
                target: p.target.map(|(_, r)| r),
                intersections: p.intersections,
            }
        });
        self.st.widget_editor.px_preview = px_preview;
        self.st.widget_editor.notice = view.as_ref().is_none_or(|v| v.target.is_none());
        self.st.widget_editor.view = view;
        self.dirty(&SKind::EditHandles);
        self.dirty(&SKind::EditBar);
    }

    fn widget_apply_gesture(&mut self, g: &Gesture, shift: bool) -> bool {
        if !commit_gesture(&mut self.st, g, shift) {
            return false;
        }
        // В отличие от settings_changed, движение не должно перекрашивать прочие программы.
        self.sync_widgets();
        self.desk_relayout();
        self.dirty(&SKind::EditHandles);
        self.dirty(&SKind::EditBar);
        self.dirty(&SKind::Menu);
        self.widget_history_note();
        true
    }

    pub(crate) fn widget_editor_drop(&mut self) {
        let Some(g) = self.st.widget_editor.gesture.take() else {
            return;
        };
        self.st.widget_editor.view = None;
        self.st.widget_editor.px_preview = None;
        self.st.widget_editor.notice = !self.widget_apply_gesture(&g, self.mods.shift);
        self.dirty(&SKind::EditHandles);
        self.dirty(&SKind::EditBar);
    }
    pub(crate) fn widget_editor_size(&mut self, id: u32, span: Span) {
        let Some((output, from)) = self.st.widget_frames.get(&id).cloned() else {
            return;
        };
        self.st.widget_editor.notice = !self.widget_apply_gesture(
            &Gesture {
                id,
                output,
                from,
                motion: Motion::Choose(span),
                dx: 0,
                dy: 0,
            },
            false,
        );
        self.dirty(&SKind::EditBar);
    }
    pub(crate) fn widget_editor_key(&mut self, e: &KeyEvent) {
        if !self.st.editing {
            return;
        }
        if self.widget_editor_history_key(e) { return }
        match e.keysym {
            Keysym::Escape if self.st.widget_editor.gesture.is_some() => {
                self.widget_editor_cancel()
            }
            Keysym::Escape => self.widget_editor_abandon(),
            Keysym::Return | Keysym::KP_Enter => self.widget_editor_finish(),
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                let mut ids: Vec<_> = self
                    .st
                    .widget_frames
                    .iter()
                    .filter(|(_, (out, _))| out == &self.st.widget_edit_out)
                    .map(|(id, _)| *id)
                    .collect();
                ids.sort_unstable();
                if !ids.is_empty() {
                    let i = ids.iter().position(|&id| id == self.st.sel_widget);
                    let back = self.mods.shift || e.keysym == Keysym::ISO_Left_Tab;
                    let j = match i {
                        Some(i) if back => (i + ids.len() - 1) % ids.len(),
                        Some(i) => (i + 1) % ids.len(),
                        None if back => ids.len() - 1,
                        None => 0,
                    };
                    self.select_widget(ids[j]);
                }
            }
            Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down => {
                if self.st.widget_editor.gesture.is_some() {
                    return;
                }
                let id = self.st.sel_widget;
                let Some((output, from)) = self.st.widget_frames.get(&id).cloned() else {
                    return;
                };
                if output != self.st.widget_edit_out {
                    return;
                }
                let Some(grid) = self.st.widget_grids.get(&output) else {
                    return;
                };
                let step = grid.cell + grid.gap;
                let (dx, dy) = match e.keysym {
                    Keysym::Left => (-step, 0),
                    Keysym::Right => (step, 0),
                    Keysym::Up => (0, -step),
                    _ => (0, step),
                };
                if !self.widget_apply_gesture(
                    &Gesture {
                        id,
                        output,
                        from,
                        motion: Motion::Move,
                        dx,
                        dy,
                    },
                    false,
                ) {
                    self.widget_space_warning();
                }
            }
            _ => {}
        }
    }
    /// Смена вида/слоя и размеров — одна транзакция: не прячем плитку, если
    /// подходящее место для нового вида отсутствует. Остальные стоят на месте.
    pub(crate) fn widget_change_kind_or_style(&mut self, id: u32, key: &str, val: &str) {
        let Some(old) = self.st.set.widgets.iter().find(|w| w.id == id).cloned() else {
            return;
        };
        let mut next = old.clone();
        let tile_geometry = old.kind == "tileclock"
            && matches!(key, "tile_direction" | "tile_seconds" | "reset");
        let mut changed = Vec::new();
        if key == "layer" {
            if old.kind == val || !matches!(val, "clock" | "wallclock") {
                return;
            }
            if val == "wallclock" {
                for mut other in self
                    .st
                    .set
                    .widgets
                    .iter()
                    .filter(|w| w.id != id && w.kind == "wallclock")
                    .cloned()
                {
                    other.kind = "clock".into();
                    other.auto = false;
                    changed.push(other);
                }
            }
            next.kind = val.into();
            next.auto = false;
        } else {
            crate::widgets::set_opt(&mut next, key, val);
        }
        if old == next && changed.is_empty() {
            return;
        }
        changed.push(next);
        let Some(layout) = self.st.set.widget_grid.as_ref().filter(|l| l.version == 1) else {
            return;
        };
        let mut placements = Vec::new();
        let mut reserved: Vec<(String, R)> = self
            .st
            .widget_frames
            .iter()
            .filter(|(id, _)| !changed.iter().any(|w| w.id == **id))
            .filter(|(id, _)| {
                let kind = self.st.set.widgets.iter().find(|w| w.id == **id).map(|w| w.kind.as_str());
                !kind.is_some_and(crate::widget_layout::floats)
            })
            .map(|(_, (o, r))| (o.clone(), *r))
            .collect();
        for w in &changed {
            let Some(entry) = layout.entries.get(&w.id) else {
                return;
            };
            let Some((output, from)) = self.st.widget_frames.get(&w.id) else {
                self.widget_space_warning();
                return;
            };
            let Some(grid) = self.st.widget_grids.get(output) else {
                return;
            };
            let spec = crate::widget_runtime::span_spec(&self.st, w);
            let auto = w.kind == "wallclock" && w.auto;
            let occupied: Vec<R> = reserved
                .iter()
                .filter(|(o, _)| o == output && !crate::widget_layout::floats(&w.kind))
                .map(|(_, r)| *r)
                .collect();
            // Меняем оформление, а не размеры выбранной вручную плитки.
            if is_custom(entry.position) && !auto && !tile_geometry {
                let Some((pos, r)) = grid.propose_free_rect(*from, &occupied).target else {
                    self.widget_space_warning();
                    return;
                };
                let fallback = if spec.allowed.contains(&entry.span) {
                    entry.span
                } else {
                    spec.default
                };
                reserved.push((output.clone(), r));
                placements.push((w.id, output.clone(), fallback, pos));
                continue;
            }
            let mut candidates: Vec<_> = spec
                .allowed
                .iter()
                .copied()
                .filter(|&s| spec.fits(grid, s))
                .collect();
            candidates.sort_by_key(|&s| {
                let rank = if s == entry.span { 0 } else { 1 };
                let distance = span_px(grid, s).map_or(i64::MAX, |(a, b)| {
                    i64::from(a.abs_diff(from.w))
                        .pow(2)
                        .saturating_add(i64::from(b.abs_diff(from.h)).pow(2))
                });
                (rank, distance, s.w, s.h)
            });
            let free = (!tile_geometry && matches!(entry.position, Position::Free { .. })) || auto;
            let target = candidates.into_iter().find_map(|s| {
                grid.propose(s, from.x, from.y, free, &occupied)
                    .target
                    .map(|(p, r)| (s, p, r))
            });
            let Some((s, pos, r)) = target else {
                self.widget_space_warning();
                return;
            };
            let pos = if auto { Position::AutoObject } else { pos };
            // Не поднимайте уже лежащий свободный виджет без фактического перемещения.
            reserved.push((output.clone(), r));
            placements.push((w.id, output.clone(), s, pos));
        }
        if let Some(l) = self.st.set.widget_grid.as_mut() {
            for (id, o, s, p) in placements {
                l.apply(id, &o, s, p);
            }
        }
        for w in changed {
            if let Some(current) = self.st.set.widget_mut(w.id) {
                *current = w;
            }
        }
        // Свой стиль не должен перезапускать темы, курсоры, обои и док.
        self.sync_widgets();
        self.media_sync();
        self.dirty(&SKind::Widget(id));
        self.dirty(&SKind::WallClock);
        self.dirty(&SKind::Settings);
        self.dirty(&SKind::EditBar);
    }

    pub(crate) fn widget_grid_preset(&mut self, preset: Preset) {
        self.widget_editor_cancel();
        if self.st.set.widget_grid.is_none() {
            self.sync_widgets();
        }
        let Some(l) = self.st.set.widget_grid.as_mut() else {
            return;
        };
        if l.version != 1 || l.preset == preset {
            return;
        }
        l.preset = preset;
        self.sync_widgets();
        self.desk_relayout();
        self.dirty(&SKind::EditGrid);
        self.dirty(&SKind::EditHandles);
        self.dirty(&SKind::Settings);
        self.widget_history_note();
    }

    pub(crate) fn widget_size_menu(&mut self, id: u32, sid: u32, zone: R) {
        let Some(w) = self.st.set.widgets.iter().find(|w| w.id == id) else {
            return;
        };
        let spec = crate::widget_runtime::span_spec(&self.st, w);
        let cur = (!widget_custom(&self.st, id)).then(|| actual_span(&self.st, w));
        let Some(s) = self.surfs.get(&sid) else {
            return;
        };
        let frame = self.st.widget_frames.get(&id);
        let mut items = vec![];
        let Some(grid) = frame.and_then(|(o, _)| self.st.widget_grids.get(o)) else {
            return;
        };
        for span in spec.allowed.iter().copied().filter(|&s| spec.fits(grid, s)) {
            let mut item = MItem::new(
                &format!("{}×{}", span.w, span.h),
                "",
                MAct::WidgetSpan(id, span),
            )
            .check(Some(span) == cur);
            item.enabled = frame.is_some_and(|(output, from)| {
                calculate(
                    &self.st,
                    &Gesture {
                        id,
                        output: output.clone(),
                        from: *from,
                        motion: Motion::Choose(span),
                        dx: 0,
                        dy: 0,
                    },
                    false,
                )
                .is_some_and(|(_, p)| p.target.is_some())
            });
            items.push(item);
        }
        let m = MenuState::new(
            &s.output,
            s.margin.0 + zone.x,
            s.margin.1 + zone.bottom(),
            "размер",
            items,
        );
        self.open_menu(m);
    }
    pub(crate) fn widget_catalog(&mut self, sid: u32, zone: R) {
        if !self.st.editing {
            return;
        }
        let Some(s) = self.surfs.get(&sid) else {
            return;
        };
        let mut items = vec![];
        for (kind, name) in addable_widget_kinds() {
            if kind == "plugin" {
                let mut children = vec![];
                for p in &self.st.plug.list {
                    for part in &p.man.widget {
                        let label = crate::plugins::lang(&part.name, &part.name_en);
                        let name = if label.is_empty() {
                            part.id.as_str()
                        } else {
                            label
                        };
                        children.push(MItem::new(
                            &format!("{} · {}", p.man.title(&p.id), name),
                            "grid",
                            MAct::WidgetPlugin(format!("{}:{}", p.id, part.id)),
                        ));
                    }
                }
                items.push(submenu("плагин", "grid", children));
            } else {
                items.push(MItem::new(
                    name,
                    crate::widgets::kind_icon(kind),
                    MAct::WidgetAdd(kind),
                ));
            }
        }
        let out = &self.st.widget_edit_out;
        let mut parked = vec![];
        let mut offline = vec![];
        for (w, is_offline) in missing(&self.st, out) {
            let name = crate::widgets::name_of(crate::widgets::KINDS, &w.kind);
            let mut description = format!("{} #{}", crate::i18n::tr(name), w.id);
            if is_offline {
                if let Some(e) = self
                    .st
                    .set
                    .widget_grid
                    .as_ref()
                    .and_then(|l| l.entries.get(&w.id))
                {
                    description.push_str(&format!(" · {}", e.output));
                }
            }
            let item = MItem::new(
                &description,
                crate::widgets::kind_icon(&w.kind),
                MAct::WidgetPlace(w.id),
            );
            if is_offline {
                offline.push(item);
            } else {
                parked.push(item);
            }
        }
        if !parked.is_empty() || !offline.is_empty() {
            items.push(MItem::sep());
        }
        for (label, list) in [
            ("не размещено", parked),
            ("монитор отключён · перенести сюда", offline),
        ] {
            if !list.is_empty() {
                let title = format!("{} ({})", crate::i18n::tr(label), list.len());
                items.push(submenu(&title, "grid", list));
            }
        }
        let m = MenuState::new(
            &s.output,
            s.margin.0 + zone.x,
            s.margin.1 + zone.bottom(),
            "добавить виджет",
            items,
        );
        self.open_menu(m);
    }
    pub(crate) fn widget_place_new(&mut self, w: Widget) -> bool {
        self.widget_place_by(w, None)
    }
    pub(crate) fn widget_place_by(&mut self, w: Widget, source: Option<u32>) -> bool {
        if w.id == 0 || w.id >= crate::timer::LAUNCH {
            self.widget_space_warning();
            return false;
        }
        let output = if self.st.editing {
            self.st.widget_edit_out.clone()
        } else {
            self.focus_out()
        };
        let Some(grid) = self.st.widget_grids.get(&output) else {
            return false;
        };
        let spec = crate::widget_runtime::span_spec(&self.st, &w);
        let all = obstacles(&self.st, &w, &output);
        let Some(layout) = self.st.set.widget_grid.as_ref().filter(|l| l.version == 1) else {
            return false;
        };
        let id = source.unwrap_or(w.id);
        let entry = layout.entries.get(&id);
        let desired = entry.map(|e| e.span).unwrap_or(spec.default);
        let span = if spec.fits(grid, desired) {
            desired
        } else {
            let axis = |n: u8| i32::from(n) * (grid.cell + grid.gap) - grid.gap;
            let Some(s) = spec.closest(grid, axis(desired.w), axis(desired.h)) else {
                self.widget_space_warning();
                return false;
            };
            s
        };
        // Новый — от начала сетки, дубликат — как можно ближе к исходнику,
        // возвращённый из «вне сетки» — ближе к его прежней позиции.
        let (x, y) = self
            .st
            .widget_frames
            .get(&id)
            .filter(|(o, _)| o == &output)
            .map(|(_, r)| (r.x, r.y))
            .or_else(|| {
                entry
                    .and_then(|e| grid.project(e.position, span))
                    .map(|r| (r.x, r.y))
            })
            .unwrap_or(grid.origin);
        // новый визуализатор сначала ищет свободное место, а на полном столе ложится поверх
        let busy: Vec<R> = self.st.widget_frames.values().filter(|(o, _)| o == &output).map(|(_, r)| *r).collect();
        let clear = all.is_empty().then(|| grid.propose(span, x, y, false, &busy).target).flatten();
        let Some((pos, _)) = clear.or_else(|| grid.propose(span, x, y, false, &all).target) else {
            self.widget_space_warning();
            return false;
        };
        let Some(layout) = self.st.set.widget_grid.as_mut() else {
            return false;
        };
        let id = w.id;
        let pos = if w.kind == "wallclock" && w.auto {
            Position::AutoObject
        } else {
            pos
        };
        layout.apply(id, &output, span, pos);
        let media = matches!(w.kind.as_str(), "media" | crate::widget_viz::KIND);
        if let Some(prev) = self.st.set.widget_mut(id) {
            *prev = w;
        } else {
            self.st.set.widgets.push(w);
        }
        self.select_widget(id);
        if self.st.editing {
            self.st.widget_editor.last_id = self.st.widget_editor.last_id.max(id);
        }
        self.st.widget_editor.notice = false;
        // Здесь не меняются темы, обои и док; кадры виджетов и маску настенных
        // часов синхронизирует sync_widgets, а раскладку иконок — при изменении кадров.
        self.sync_widgets();
        self.dirty(&SKind::Settings);
        self.dirty(&SKind::EditBar);
        if media {
            // Плеер может впервые сделать эквалайзер видимым уже во время трека.
            self.media_sync();
        }
        self.widget_history_note();
        true
    }
}
fn submenu(label: &str, icon: &str, mut children: Vec<MItem>) -> MItem {
    if children.len() > 12 {
        let mut node = vec![];
        let mut i = 0;
        while i < children.len() {
            let end = (i + 10).min(children.len());
            node.push(MItem::sub(
                &format!("{}–{}", i + 1, end),
                "",
                children[i..end].to_vec(),
            ));
            i = end;
        }
        children = node;
    }
    let enabled = !children.is_empty();
    let mut m = MItem::sub(label, icon, children);
    m.enabled = enabled;
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_catalog_hides_only_behind_object_clock() {
        let expected: Vec<_> = crate::widgets::KINDS
            .iter().copied().filter(|(kind, _)| *kind != "wallclock").collect();
        assert_eq!(addable_widget_kinds().collect::<Vec<_>>(), expected);
        assert!(crate::widgets::KINDS.iter().any(|&(kind, _)| kind == "wallclock"));
        assert!(addable_widget_kinds().any(|(kind, _)| kind == "clock"));
        assert!(addable_widget_kinds().any(|(kind, _)| kind == "notes"));
    }

    fn screen() -> Grid {
        Grid::new(Preset::Dense, (1280, 720), R::new(0, 32, 1280, 688)).unwrap()
    }
    fn resize_fixture(kind: &str, span: Span, automatic: bool) -> (State, Grid, Gesture) {
        use crate::widget_layout::Layout;
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let grid = screen();
        let out = "fixture";
        st.editing = true;
        st.widget_edit_out = out.into();
        st.widget_grids.insert(out.into(), grid);
        let mut w = Widget::new(1, kind);
        w.auto = automatic;
        st.set.widgets = vec![w];
        let r = grid.rect(3, 2, span).unwrap();
        let mut layout = Layout::default();
        let pos = if automatic {
            Position::AutoObject
        } else {
            grid.propose(span, r.x, r.y, false, &[]).target.unwrap().0
        };
        layout.apply(1, out, span, pos);
        st.set.widget_grid = Some(layout);
        st.widget_frames.insert(1, (out.into(), r));
        (
            st,
            grid,
            Gesture {
                id: 1,
                output: out.into(),
                from: r,
                motion: Motion::Edge(2),
                dx: 0,
                dy: 0,
            },
        )
    }

    fn result(st: &State, grid: &Grid) -> (Position, R) {
        let entry = &st.set.widget_grid.as_ref().unwrap().entries[&1];
        (
            entry.position,
            grid.project(entry.position, entry.span).unwrap(),
        )
    }

    #[test]
    fn shift_all_four_sides_are_exact_and_keep_the_opposite_edge() {
        for edge in 0..4 {
            let (mut st, grid, mut g) = resize_fixture("photo", Span::new(2, 2), false);
            let f = g.from;
            g.motion = Motion::Edge(edge);
            g.dx = 13;
            g.dy = 29;
            let expected = match edge {
                0 => R::new(f.x + 13, f.y, f.w - 13, f.h),
                1 => R::new(f.x, f.y + 29, f.w, f.h - 29),
                2 => R::new(f.x, f.y, f.w + 13, f.h),
                _ => R::new(f.x, f.y, f.w, f.h + 29),
            };
            let (_, normal) = calculate(&st, &g, false).unwrap();
            assert!(matches!(normal.target.unwrap().0, Position::Grid { .. }));
            let (_, exact) = calculate(&st, &g, true).unwrap();
            assert_eq!(exact.target.unwrap().1, expected);
            assert!(commit_gesture(&mut st, &g, true));
            let (p, r) = result(&st, &grid);
            assert!(is_custom(p));
            assert_eq!(r, expected);
            st.widget_frames.insert(1, (g.output, r));
            assert_eq!(
                size_label(&st, &st.set.widgets[0]),
                format!("{}×{} px", r.w, r.h)
            );
        }
    }

    #[test]
    fn shift_sides_clamp_independently_at_safe_bounds_and_tiny_minima() {
        let b = R::new(20, 30, 640, 520);
        let f = R::new(90, 110, 170, 130);
        for (edge, x1, y1, x2, y2, large, small) in [
            (
                0,
                -9999,
                9999,
                9999,
                -9999,
                R::new(b.x, f.y, f.right() - b.x, f.h),
                R::new(f.right() - MIN_FREE_W, f.y, MIN_FREE_W, f.h),
            ),
            (
                1,
                9999,
                -9999,
                -9999,
                9999,
                R::new(f.x, b.y, f.w, f.bottom() - b.y),
                R::new(f.x, f.bottom() - MIN_FREE_H, f.w, MIN_FREE_H),
            ),
            (
                2,
                9999,
                9999,
                -9999,
                -9999,
                R::new(f.x, f.y, b.right() - f.x, f.h),
                R::new(f.x, f.y, MIN_FREE_W, f.h),
            ),
            (
                3,
                9999,
                9999,
                -9999,
                -9999,
                R::new(f.x, f.y, f.w, b.bottom() - f.y),
                R::new(f.x, f.y, f.w, MIN_FREE_H),
            ),
        ] {
            assert_eq!(free_edge(b, f, edge, x1, y1), Some(large));
            assert_eq!(free_edge(b, f, edge, x2, y2), Some(small));
        }
        for edge in 0..4 {
            if edge % 2 == 0 {
                assert!(resize_moved(edge, 1., 0.));
                assert!(!resize_moved(edge, 0., 30.));
            } else {
                assert!(resize_moved(edge, 0., -1.));
                assert!(!resize_moved(edge, 30., 0.));
            }
        }
    }

    #[test]
    fn bluetooth_shift_can_grow_beyond_one_cell_and_shrink_to_safe_minimum() {
        let (mut st, grid, mut g) = resize_fixture("btbattery", Span::new(1, 1), false);
        g.motion = Motion::Edge(2);
        g.dx = grid.cell / 2;
        g.dy = 0;
        let (span, p) = calculate(&st, &g, true).unwrap();
        let (position, frame) = p.target.unwrap();
        assert_eq!(span, Span::new(1,1));
        assert_eq!((frame.w, frame.h), (grid.cell + g.dx, grid.cell));
        assert_eq!((frame.x, frame.y), (g.from.x, g.from.y));
        assert_eq!(grid.project(position, span), Some(frame));
        st.set.widget_grid.as_mut().unwrap().apply(g.id, &g.output, span, position);
        st.widget_frames.insert(g.id, (g.output.clone(), frame));
        g.from = frame;
        g.dx = -1000;
        assert_eq!(calculate(&st, &g, true).unwrap().1.target.unwrap().1.w, MIN_FREE_W);
        g.motion = Motion::Choose(Span::new(2,1));
        assert!(calculate(&st, &g, false).is_none());
    }

    #[test]
    fn shift_resize_overlap_and_release_modifier_are_not_taken_from_stale_preview() {
        let (mut st, grid, mut g) = resize_fixture("photo", Span::new(2, 2), false);
        g.dx = 134;
        g.dy = 99;
        let f = g.from;
        let neighbour = R::new(f.right() + 12, f.y, 41, f.h);
        st.widget_frames.insert(2, (g.output.clone(), neighbour));
        let (_, exact) = calculate(&st, &g, true).unwrap();
        assert_eq!(exact.intersections, vec![neighbour]);
        st.widget_editor.view = Some(View {
            output: g.output.clone(),
            requested: exact.requested,
            target: exact.target.map(|(_, r)| r),
            intersections: exact.intersections,
        });
        // Shift отпустили: даже если кадр предпросмотра свободного ещё не сменился, drop защёлкивается.
        assert!(commit_gesture(&mut st, &g, false));
        let (p, r) = result(&st, &grid);
        assert!(matches!(p, Position::Grid { .. }));
        assert_eq!(r.inter(&neighbour).w * r.inter(&neighbour).h, 0);
        // Shift нажали в самый последний момент: сохраняем точные размеры и позволяем overlap.
        assert!(commit_gesture(&mut st, &g, true));
        let (p, r) = result(&st, &grid);
        assert!(is_custom(p));
        assert_eq!(r, R::new(f.x, f.y, f.w + 134, f.h));
        assert_eq!(r.inter(&neighbour), neighbour);
    }

    #[test]
    fn custom_move_keeps_pixels_with_shift_and_catalog_restores_a_grid_span() {
        let (mut st, grid, mut g) = resize_fixture("photo", Span::new(2, 2), false);
        g.dx = -9999;
        assert!(commit_gesture(&mut st, &g, true));
        let (_, r) = result(&st, &grid);
        assert_eq!(r.w, MIN_FREE_W);
        st.widget_frames.insert(1, (g.output.clone(), r));
        g.from = r;
        g.motion = Motion::Edge(3);
        g.dx = 0;
        g.dy = -9999;
        assert!(commit_gesture(&mut st, &g, true));
        let (_, r) = result(&st, &grid);
        assert_eq!((r.w, r.h), (MIN_FREE_W, MIN_FREE_H));
        st.widget_frames.insert(1, (g.output.clone(), r));
        g.from = r;
        g.motion = Motion::Move;
        g.dx = 37;
        g.dy = 15;
        assert!(commit_gesture(&mut st, &g, true));
        let (pos, moved) = result(&st, &grid);
        assert!(is_custom(pos));
        assert_eq!(moved, R::new(r.x + 37, r.y + 15, r.w, r.h));
        st.widget_frames.insert(1, (g.output.clone(), moved));
        g.from = moved;
        g.dx = 17;
        let (_, snapped) = calculate(&st, &g, false).unwrap();
        assert!(matches!(snapped.target.unwrap().0, Position::Grid { .. }));
        g.motion = Motion::Choose(Span::new(2, 2));
        g.dx = 0;
        g.dy = 0;
        assert!(commit_gesture(&mut st, &g, true)); // меню использует сетку даже с Shift
        let (pos, snapped) = result(&st, &grid);
        assert!(matches!(pos, Position::Grid { .. }));
        assert_eq!((snapped.w, snapped.h), grid.size(Span::new(2, 2)).unwrap());
    }

    #[test]
    fn auto_wallclock_only_becomes_manual_for_free_resize() {
        let (mut st, grid, mut g) = resize_fixture("wallclock", Span::new(3, 2), true);
        st.set.widgets[0].style = "monoblock".into();
        let mut history = history::History::new(&st.set);
        g.dx = grid.bounds.right() - g.from.right();
        let (span, preview) = calculate(&st, &g, false).unwrap();
        assert_eq!(span, Span::new(4, 2));
        assert!(keeps_auto(&st.set.widgets[0], g.motion, preview.target.unwrap().0));
        assert!(commit_gesture(&mut st, &g, false));
        assert!(history.note(&st.set));
        assert!(st.set.widgets[0].auto);
        assert_eq!(
            st.set.widget_grid.as_ref().unwrap().entries[&1].position,
            Position::AutoObject
        );
        let saved = serde_json::to_value(&st.set).unwrap();
        let (_, preview) = calculate(&st, &g, true).unwrap();
        assert_eq!(serde_json::to_value(&st.set).unwrap(), saved);
        assert!(!keeps_auto(&st.set.widgets[0], g.motion, preview.target.unwrap().0));
        assert!(commit_gesture(&mut st, &g, true));
        assert!(history.note(&st.set));
        assert!(!st.set.widgets[0].auto);
        let (p, r) = result(&st, &grid);
        assert!(is_custom(p));
        assert_eq!(r, R::new(g.from.x, g.from.y, g.from.w + g.dx, g.from.h));
        assert!(history.replay(false, &mut st.set));
        assert!(st.set.widgets[0].auto);
        assert_eq!(st.set.widget_grid.as_ref().unwrap().entries[&1].position, Position::AutoObject);
        assert!(history.replay(true, &mut st.set));
        assert!(!st.set.widgets[0].auto);
        assert_eq!(result(&st, &grid), (p, r));
    }

    #[test]
    fn release_computes_from_final_pointer_and_modifiers_not_preview() {
        use crate::widget_layout::Layout;
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let g = screen();
        let out = "fixture";
        st.editing = true;
        st.widget_edit_out = out.into();
        st.widget_grids.insert(out.into(), g);
        st.set.widgets = vec![Widget::new(1, "photo"), Widget::new(2, "photo")];
        let one = Span::new(1, 1);
        let mut layout = Layout::default();
        for (id, c) in [(1, 0), (2, 2)] {
            let r = g.rect(c, 0, one).unwrap();
            let (position, _) = g.propose(one, r.x, r.y, false, &[]).target.unwrap();
            layout.apply(id, out, one, position);
            st.widget_frames.insert(id, (out.into(), r));
        }
        st.set.widget_grid = Some(layout);
        let start = st.widget_frames[&1].1;
        let other = st.widget_frames[&2].1;
        let drop = Gesture {
            id: 1,
            output: out.into(),
            from: start,
            motion: Motion::Move,
            dx: other.x - start.x + 3,
            dy: 2,
        };
        assert!(st.widget_editor.view.is_none());
        let prior = st.set.widget_grid.as_ref().unwrap().entries[&2].clone();
        assert!(commit_gesture(&mut st, &drop, false));
        let current = st.set.widget_grid.as_ref().unwrap().entries[&1].position;
        let landed = g.project(current, one).unwrap();
        assert!(matches!(current, Position::Grid { .. }));
        assert_ne!(landed, start);
        assert_ne!(landed, other);
        assert_eq!(prior, st.set.widget_grid.as_ref().unwrap().entries[&2]);
        // Вычисленная обычная цель не может переиграть Shift, нажатый перед release.
        let (_, snap) = calculate(&st, &drop, false).unwrap();
        st.widget_editor.view = Some(View {
            output: out.into(),
            requested: snap.requested,
            target: snap.target.map(|(_, r)| r),
            intersections: snap.intersections,
        });
        assert!(commit_gesture(&mut st, &drop, true));
        let current = st.set.widget_grid.as_ref().unwrap().entries[&1].position;
        assert!(matches!(current, Position::Free { .. }));
        let overlap = g.project(current, one).unwrap();
        assert_eq!((overlap.x, overlap.y), (other.x + 3, other.y + 2));
        st.widget_frames.insert(1, (out.into(), overlap));
        // Все возможные клетки уже заняты другими объектами, в том числе под
        // прозрачной свободной плиткой. Отмена обычного drop сохраняет весь layout.
        for row in 0..g.rows {
            for col in 0..g.cols {
                let id = 100 + u32::from(row) * u32::from(g.cols) + u32::from(col);
                st.widget_frames
                    .insert(id, (out.into(), g.rect(col, row, one).unwrap()));
            }
        }
        let saved = st.set.widget_grid.clone();
        let full = Gesture {
            from: overlap,
            ..drop
        };
        assert!(!commit_gesture(&mut st, &full, false));
        assert_eq!(st.set.widget_grid, saved);
    }
    #[test]
    fn dense_720_picker_and_grip_use_the_resolved_render_rect() {
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let g = screen();
        let out = "fixture";
        st.widget_grids.insert(out.into(), g);
        for (id, kind, span) in [
            (1, "photo", Span::new(1, 1)),
            (2, "media", Span::new(2, 1)),
            (3, "cal", Span::new(2, 2)),
        ] {
            let mut w = Widget::new(id, kind);
            if kind == "media" {
                w.look = "eq".into();
            }
            let r = g.rect(1, 1, span).unwrap();
            st.set.widgets = vec![w.clone()];
            st.widget_frames.clear();
            st.widget_frames.insert(id, (out.into(), r));
            assert_eq!(actual_span(&st, &w), span);
            for motion in [
                Motion::Choose(span),
                Motion::Edge(0),
                Motion::Edge(1),
                Motion::Edge(2),
                Motion::Edge(3),
            ] {
                let (s, p) = calculate(
                    &st,
                    &Gesture {
                        id,
                        output: out.into(),
                        from: r,
                        motion,
                        dx: 0,
                        dy: 0,
                    },
                    false,
                )
                .unwrap();
                assert_eq!(s, span);
                assert_eq!(p.target.unwrap().1, r);
            }
        }
    }
    #[test]
    fn editor_rejects_spans_below_renderer_floor() {
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let g = Grid {
            cell: 58,
            ..screen()
        };
        st.widget_grids.insert("fixture".into(), g);
        let mut w = Widget::new(1, "media");
        w.look = "eq".into();
        st.set.widgets = vec![w.clone()];
        let former = g.rect(1, 1, Span::new(2, 1)).unwrap();
        st.widget_frames.insert(1, ("fixture".into(), former));
        let gesture = Gesture {
            id: 1,
            output: "fixture".into(),
            from: former,
            motion: Motion::Choose(Span::new(2, 1)),
            dx: 0,
            dy: 0,
        };
        assert!(calculate(&st, &gesture, false).is_none());
        let grip = Gesture {
            motion: Motion::Edge(3),
            ..gesture
        };
        if let Some((s, _)) = calculate(&st, &grip, false) {
            assert!(crate::widget_runtime::span_spec(&st, &w).fits(&g, s));
        }
    }
    #[test]
    fn side_resize_uses_discrete_spans_and_keeps_opposite_edge() {
        let g = screen();
        let initial = g.rect(1, 1, Span::new(2, 1)).unwrap();
        let candidates = [Span::new(2, 1), Span::new(3, 1), Span::new(3, 2)];
        let s = edge_span(&g, initial, 0, (-95, 3), candidates).unwrap();
        assert_eq!(s, Span::new(3, 1));
        let (w, h) = span_px(&g, s).unwrap();
        let (x, y) = anchored(initial, 0, w, h);
        assert_eq!((x + w, y), (initial.right(), initial.y));
        assert_eq!(
            edge_span(&g, initial, 3, (1, 99), candidates),
            Some(Span::new(3, 2))
        );
    }
    #[test]
    fn square_follows_one_side_without_flattening() {
        let g = screen();
        let r = g.rect(2, 2, Span::new(1, 1)).unwrap();
        let s = edge_span(
            &g,
            r,
            2,
            (g.cell + g.gap, 0),
            [Span::new(1, 1), Span::new(2, 2)],
        )
        .unwrap();
        assert_eq!(s, Span::new(2, 2));
        let (w, h) = span_px(&g, s).unwrap();
        let (x, y) = anchored(r, 2, w, h);
        assert_eq!(w, h);
        assert_eq!(x, r.x);
        assert!(((y * 2 + h) - (r.y * 2 + r.h)).abs() <= 1);
    }
    #[test]
    fn empty_plugin_catalog_is_disabled_and_long_catalog_is_paged() {
        assert!(!submenu("плагин", "grid", vec![]).enabled);
        let children = (0..23)
            .map(|i| MItem::new(&format!("#{}", i), "", MAct::WidgetPlace(i)))
            .collect();
        let m = submenu("плагин", "grid", children);
        assert_eq!(
            m.children
                .iter()
                .map(|n| n.children.len())
                .collect::<Vec<_>>(),
            [10, 10, 3]
        );
    }
}
