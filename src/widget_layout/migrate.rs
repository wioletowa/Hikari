use super::{catalog, Grid, Layout, Legacy, Position, Span, SpanSpec};
use crate::{
    config::{Settings, Widget},
    gfx::R,
};
use std::collections::{BTreeMap, BTreeSet};

type Specs = BTreeMap<u32, SpanSpec>;
fn spec(w: &Widget, specs: &Specs) -> SpanSpec {
    specs.get(&w.id).cloned().unwrap_or_else(|| catalog(w))
}

/// При новой форме («карточка» вместо «квадрата»), тесном мониторе и т.п.
/// меняем только временную проекцию, а не сохранённое желание пользователя.
pub(crate) fn effective_span(grid: &Grid, spec: &SpanSpec, s: Span) -> Option<Span> {
    if spec.fits(grid, s) {
        return Some(s);
    }
    let len = |n: u8| {
        (i64::from(n) * i64::from(grid.cell + grid.gap) - i64::from(grid.gap))
            .clamp(0, i64::from(i32::MAX)) as i32
    };
    spec.closest(grid, len(s.w), len(s.h))
}

#[allow(dead_code)]
pub fn seed_widgets(
    s: &mut Settings,
    output: &str,
    grid: &Grid,
    legacy_frames: &[(u32, R)],
) -> bool {
    seed_widgets_with_specs(s, output, grid, legacy_frames, &Specs::new())
}
/// Перенос выполняется при первом реальном выходе, не в Settings::from_disk:
/// на этой стадии ещё неизвестны масштаб, отступы и геометрия панелей.
pub fn seed_widgets_with_specs(
    s: &mut Settings,
    output: &str,
    grid: &Grid,
    legacy_frames: &[(u32, R)],
    specs: &Specs,
) -> bool {
    if output.is_empty() || s.widget_grid.as_ref().is_some_and(|l| l.version != 1) {
        return false;
    }
    let fresh = s.widget_grid.is_none();
    if !fresh
        && s.widgets
            .iter()
            .all(|w| s.widget_grid.as_ref().unwrap().entries.contains_key(&w.id))
    {
        return false;
    }
    let frames: BTreeMap<_, _> = legacy_frames.iter().copied().collect();
    let mut occupied: Vec<_> =
        resolve_widgets_with_specs(s, output, grid, legacy_frames, true, specs)
            .into_iter()
            .filter(|(id, _)| !s.widgets.iter().any(|w| w.id == *id && super::floats(&w.kind)))
            .map(|(_, r)| r)
            .collect();
    let l = s.widget_grid.get_or_insert_with(Layout::default);
    let backup = fresh || (l.entries.is_empty() && l.legacy.is_empty());
    let mut widgets: Vec<_> = s
        .widgets
        .iter()
        .filter(|w| !l.entries.contains_key(&w.id))
        .collect();
    // Уже показанные — до скрытых, старые явно расставленные — до авто.
    widgets.sort_by_key(|w| (!w.on, w.x == -1 && w.y == -1, w.id));
    let mut changed = fresh;
    for w in widgets {
        if l.entries.contains_key(&w.id) {
            continue;
        }
        if backup {
            l.legacy.entry(w.id).or_insert_with(|| Legacy {
                x: w.x,
                y: w.y,
                w: w.w,
                h: w.h,
                size: w.size.clone(),
                auto: w.auto,
            });
        }
        let spec = spec(w, specs);
        let frame = frames.get(&w.id).copied();
        let wanted = if w.w > 0 && w.h > 0 {
            spec.closest(grid, w.w, w.h).unwrap_or(spec.default)
        } else if w.size != "m" && w.size != "sq" {
            frame
                .and_then(|r| spec.closest(grid, r.w, r.h))
                .unwrap_or(spec.default)
        } else {
            spec.default
        };
        let usable = effective_span(grid, &spec, wanted);
        let span = usable.unwrap_or(wanted);
        let (x, y) = if w.x != -1 || w.y != -1 {
            (w.x, w.y)
        } else if let Some((sw, _)) = usable.and_then(|s| grid.size(s)).filter(|_| crate::widgets::is_serif_clock(w)) {
            // часы с засечками без своего места — сверху посередине, как на экране блокировки
            (grid.bounds.x + (grid.bounds.w - sw) / 2, grid.origin.1)
        } else {
            frame.map_or(grid.origin, |f| (f.x, f.y))
        };
        let (pos, deferred) = if w.kind == "wallclock" && w.auto {
            if let Some(f) = frame.filter(|f| usable.is_some() && !f.empty()) {
                occupied.push(f);
            }
            (Position::AutoObject, false)
        } else {
            let over = super::floats(&w.kind);
            let taken: &[R] = if over { &[] } else { &occupied };
            let target = usable.and_then(|s| grid.propose(s, x, y, false, taken).target);
            if let Some((pos, r)) = target {
                if !over {
                    occupied.push(r);
                }
                (pos, false)
            } else {
                // На заполненном экране ID остаётся в модели. Если появится место,
                // резолвер сможет показать его без повторной миграции.
                let pos = grid
                    .propose(span, x, y, false, &[])
                    .target
                    .map(|p| p.0)
                    .unwrap_or(Position::Grid {
                        col: 0,
                        row: 0,
                        cols: grid.cols,
                        rows: grid.rows,
                    });
                (pos, true)
            }
        };
        l.apply(w.id, output, span, pos);
        if deferred {
            l.entries.get_mut(&w.id).unwrap().deferred = true;
        }
        changed = true;
    }
    changed
}

#[allow(dead_code)]
pub fn resolve_widgets(
    s: &Settings,
    output: &str,
    grid: &Grid,
    auto_frames: &[(u32, R)],
    include_hidden: bool,
) -> BTreeMap<u32, R> {
    resolve_widgets_with_specs(s, output, grid, auto_frames, include_hidden, &Specs::new())
}
/// Не меняет настройки при временной смене разрешения, масштаба или экрана.
/// Уже сохранённый Shift-нахлёст оставляем: свободный виджет не толкает соседей.
pub fn resolve_widgets_with_specs(
    s: &Settings,
    output: &str,
    grid: &Grid,
    auto_frames: &[(u32, R)],
    include_hidden: bool,
    specs: &Specs,
) -> BTreeMap<u32, R> {
    let mut result = BTreeMap::new();
    let Some(l) = s.widget_grid.as_ref().filter(|l| l.version == 1) else {
        return result;
    };
    let autos: BTreeMap<_, _> = auto_frames.iter().copied().collect();
    let mut regular = Vec::new();
    let mut free = Vec::new();
    for w in s.widgets.iter().filter(|w| w.on || include_hidden) {
        let Some(e) = l.entries.get(&w.id).filter(|e| e.output == output) else {
            continue;
        };
        let span = if matches!(e.position, Position::Free { size: Some(_), .. }) {
            // Произвольная рамка не должна зависеть от каталога и текущего шага сетки.
            e.span
        } else {
            let Some(span) = effective_span(grid, &spec(w, specs), e.span) else {
                continue;
            };
            span
        };
        if super::floats(&w.kind) {
            if let Some(r) = grid.project(e.position, span) {
                result.insert(w.id, r);
            }
            continue;
        }
        match e.position {
            Position::AutoObject => {
                if let Some(&r) = autos.get(&w.id).filter(|r| !r.empty()) {
                    let (fw, fh) = grid.size(span).unwrap();
                    let actual = R::new(
                        r.x.clamp(grid.bounds.x, grid.bounds.right() - fw),
                        r.y.clamp(grid.bounds.y, grid.bounds.bottom() - fh),
                        fw,
                        fh,
                    );
                    result.insert(w.id, actual);
                    free.push((!w.on, actual));
                }
            }
            Position::Free { .. } => {
                if let Some(r) = grid.project(e.position, span) {
                    result.insert(w.id, r);
                    free.push((!w.on, r));
                }
            }
            Position::Grid { cols, rows, .. } => {
                if let Some(r) = grid.project(e.position, span) {
                    let mini = super::mini(w);
                    let r = if mini { grid.quarter(r, e.quarter.unwrap_or(0)) } else { r };
                    regular.push((
                        !w.on,
                        e.deferred,
                        cols != grid.cols || rows != grid.rows,
                        w.id,
                        (span, mini),
                        r,
                    ));
                }
            }
        }
    }
    // Сначала зафиксировать все свободные родные места, потом размещать тех,
    // чьи места при пересчёте столкнулись. Иначе один перенос сдвинет цепочку соседей.
    regular.sort_by_key(|v| (v.0, v.1, v.2, v.3));
    let mut reserved: Vec<R> = Vec::new();
    let mut free_in_view = Vec::new();
    for hidden in [false, true] {
        // Открытие редактора добавляет скрытые виджеты только ПОСЛЕ полной
        // расстановки видимых, в том числе тех, которым пришлось искать место.
        free_in_view.extend(
            free.iter()
                .filter(|(off, _)| *off == hidden)
                .map(|(_, r)| *r),
        );
        let mut pending = Vec::new();
        for &(_, deferred, projected, id, span, r) in regular.iter().filter(|v| v.0 == hidden) {
            if deferred
                || reserved.iter().any(|b| !r.inter(b).empty())
                || (projected && free_in_view.iter().any(|b| !r.inter(b).empty()))
            {
                pending.push((id, span, r));
            } else {
                result.insert(id, r);
                reserved.push(r);
            }
        }
        let mut occupied = reserved.clone();
        occupied.extend_from_slice(&free_in_view);
        for (id, (span, mini), r) in pending {
            let next = if mini { grid.propose_mini(r.x, r.y, &occupied) } else { grid.propose(span, r.x, r.y, false, &occupied) };
            if let Some((_, alt)) = next.target {
                result.insert(id, alt);
                reserved.push(alt);
                occupied.push(alt);
            }
        }
        if !include_hidden {
            break;
        }
    }
    result
}

/// При удалении виджета старый сокет/переключённый выход не участвуют: сверяем
/// только со всем списком конфигурации, не с текущим составом wl_surface.
pub(crate) fn retain_current(s: &mut Settings) {
    if let Some(l) = s.widget_grid.as_mut().filter(|l| l.version == 1) {
        let ids: BTreeSet<_> = s.widgets.iter().map(|w| w.id).collect();
        l.entries.retain(|id, _| ids.contains(id));
    }
}
