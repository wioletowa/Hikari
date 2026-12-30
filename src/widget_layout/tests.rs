use super::*;
use crate::{
    config::{Settings, Widget},
    gfx::R,
};
use std::collections::BTreeMap;

fn grid(p: Preset, w: i32, h: i32) -> Grid {
    Grid::new(p, (w, h), R::new(0, 32, w, h - 32)).unwrap()
}
fn settings(ws: Vec<Widget>) -> Settings {
    Settings {
        widgets: ws,
        widget_grid: None,
        ..Settings::default()
    }
}

#[test]
fn three_fixed_counts_across_outputs_and_scale() {
    let sizes = [
        (1280, 720, [144, 113, 93]),
        (1920, 1080, [216, 170, 140]),
        (2560, 1440, [288, 227, 187]),
    ];
    for (w, h, pixels) in sizes {
        for (preset, px) in [Preset::Large, Preset::Medium, Preset::Dense]
            .into_iter()
            .zip(pixels)
        {
            let g = grid(preset, w, h);
            assert_eq!((g.cols, g.rows), preset.dims());
            assert_eq!(g.cell, px);
            assert!(g.origin.0 > 0 && g.origin.1 > 32);
            let last = g.rect(g.cols - 1, g.rows - 1, Span::new(1, 1)).unwrap();
            assert_eq!(last.w, last.h);
            assert!(last.right() < w && last.bottom() < h);
        }
    }
    let g = grid(Preset::Medium, 1080, 1920);
    assert_eq!((g.cols, g.rows), (5, 10));
}
#[test]
fn only_real_work_area_and_nonzero_cells() {
    let area = R::new(150, 72, 1600, 944);
    let g = Grid::new(Preset::Large, (1920, 1080), area).unwrap();
    assert!(
        g.bounds.x > area.x
            && g.bounds.y > area.y
            && g.bounds.right() < area.right()
            && g.bounds.bottom() < area.bottom()
    );
    assert!(Grid::new(Preset::Dense, (0, 0), area).is_none());
    assert!(Grid::new(Preset::Dense, (600, 400), R::new(120, 12, 1, 1)).is_none());
    assert!(Grid::new(
        Preset::Dense,
        (600, 400),
        R::new(i32::MAX - 1, i32::MAX - 1, 20, 20)
    )
    .is_none());
    assert!(g.rect(0, 0, Span::new(0, 2)).is_none());
    assert!(g.rect(g.cols - 1, g.rows - 1, Span::new(2, 2)).is_none());
}
#[test]
fn collision_reports_only_intersection_and_nearest_clear_footprint() {
    let g = grid(Preset::Medium, 1920, 1080);
    let s = Span::new(2, 1);
    let wanted = g.rect(2, 2, s).unwrap();
    let sliver = R::new(wanted.right() - 4, wanted.y, 10, wanted.h);
    let p = g.propose(s, wanted.x, wanted.y, false, &[sliver]);
    assert_eq!(
        p.intersections,
        vec![R::new(wanted.right() - 4, wanted.y, 4, wanted.h)]
    );
    assert_eq!(p.requested, Some(wanted));
    assert_eq!(p.target.unwrap().1, g.rect(2, 1, s).unwrap());
    assert_eq!(
        g.propose(s, wanted.x, wanted.y, false, &[g.bounds]).target,
        None
    );
    let touching = R::new(wanted.right(), wanted.y, 12, 12);
    assert_eq!(
        g.propose(s, wanted.x, wanted.y, false, &[touching])
            .target
            .unwrap()
            .1,
        wanted
    );
}
#[test]
fn free_is_exact_clamped_only_to_safety_and_projects_without_drift() {
    let g = grid(Preset::Medium, 1920, 1080);
    let span = Span::new(2, 2);
    let p = g.propose(span, g.origin.0 + 13, g.origin.1 + 37, true, &[g.bounds]);
    let (pos, r) = p.target.unwrap();
    assert_eq!(r.x, g.origin.0 + 13);
    assert_eq!(r.y, g.origin.1 + 37);
    assert_eq!(g.project(pos, span), Some(r));
    assert!(!p.intersections.is_empty());
    let other = grid(Preset::Dense, 1280, 720);
    let small = other.project(pos, span).unwrap();
    assert_eq!(small.inter(&other.bounds), small);
    assert_eq!(g.project(pos, span), Some(r));
    let edge = g
        .propose(span, i32::MAX, i32::MIN, true, &[])
        .target
        .unwrap()
        .1;
    assert_eq!((edge.right(), edge.y), (g.bounds.right(), g.bounds.y));
}
#[test]
fn assigned_frames_in_bounds_and_disjoint_for_all_origins_and_spans() {
    for (w, h) in [
        (640, 320),
        (1280, 720),
        (1920, 1080),
        (1440, 2560),
        (1000, 286),
    ] {
        for pr in [Preset::Large, Preset::Medium, Preset::Dense] {
            let g = grid(pr, w, h);
            for span in [
                Span::new(1, 1),
                Span::new(2, 1),
                Span::new(2, 2),
                Span::new(3, 2),
            ] {
                let mut occ = Vec::new();
                for i in 0..96 {
                    let p = g.propose(
                        span,
                        g.bounds.right() - i * 9,
                        g.bounds.y + i * 24,
                        false,
                        &occ,
                    );
                    let Some((pos, r)) = p.target else {
                        break;
                    };
                    assert_eq!(r.inter(&g.bounds), r);
                    assert_eq!(g.project(pos, span), Some(r));
                    assert!(occ.iter().all(|b| r.inter(b).empty()));
                    occ.push(r);
                }
            }
        }
    }
}
#[test]
fn nine_catalogs_and_plugin_metadata_are_discrete_and_valid() {
    for k in [
        "clock",
        "graph",
        "net",
        "media",
        "plugin",
        "photo",
        "notes",
        "wallclock",
    ] {
        for style in [
            "plain", "stack", "matrix", "monoblock", "standby", "serif",
        ] {
            let mut w = Widget::new(1, k);
            w.style = style.into();
            let spec = catalog(&w);
            assert!(spec.allowed.contains(&spec.default));
            assert!(spec.allowed.iter().all(|s| s.w > 0 && s.h > 0));
        }
    }
    let spec = SpanSpec::plugin(&[[0, 0], [1, 1], [9, 9], [1, 1], [2, 3]], Some([8, 8]));
    assert_eq!(spec.allowed, vec![Span::new(1, 1), Span::new(2, 3)]);
    assert_eq!(spec.default, Span::new(1, 1));
    assert_eq!(
        SpanSpec::plugin(&[[0, 0], [9, 7]], None),
        catalog(&Widget::new(3, "plugin"))
    );
}
#[test]
fn migration_preserves_raw_geometry_contents_ids_and_roundtrips() {
    let mut w = Widget::new(1, "notes");
    w.text = "моя заметка".into();
    w.x = 124;
    w.y = 102;
    w.w = 290;
    w.h = 296;
    let mut hidden = Widget::new(4, "media");
    hidden.on = false;
    let mut s = settings(vec![w.clone(), hidden, Widget::new(17, "wallclock")]);
    let old = s.widgets.clone();
    let g = grid(Preset::Medium, 1920, 1080);
    assert!(!seed_widgets(&mut s, "", &g, &[]));
    assert!(s.widget_grid.is_none());
    assert!(seed_widgets(&mut s, "eDP-1", &g, &[]));
    assert_eq!(s.widgets, old);
    let saved = s.widget_grid.clone().unwrap();
    assert_eq!(saved.legacy.len(), 3);
    assert_eq!(saved.legacy[&1].w, 290);
    assert_eq!(saved.entries[&17].position, Position::AutoObject);
    assert_eq!(
        serde_json::from_slice::<Layout>(&serde_json::to_vec(&saved).unwrap()).unwrap(),
        saved
    );
    assert!(!seed_widgets(&mut s, "DP-2", &g, &[]));
    assert!(resolve_widgets(&s, "DP-2", &g, &[], true).is_empty());
    let active = resolve_widgets(&s, "eDP-1", &g, &[], false);
    assert!(active.contains_key(&1));
    assert!(!active.contains_key(&4));
    assert!(resolve_widgets(&s, "eDP-1", &g, &[], true).contains_key(&4));
    assert_eq!(s.widget_grid.as_ref(), Some(&saved));
}
#[test]
fn shift_overlay_does_not_move_underlying_neighbors_after_reload() {
    let mut s = settings(vec![Widget::new(1, "graph"), Widget::new(2, "graph")]);
    let g = grid(Preset::Medium, 1920, 1080);
    seed_widgets(&mut s, "A", &g, &[]);
    let orig = resolve_widgets(&s, "A", &g, &[], false);
    let normal = orig[&1];
    let span = Span::new(2, 1);
    let (pos, r) = g
        .propose(span, normal.x + 7, normal.y + 3, true, &[normal])
        .target
        .unwrap();
    let l = s.widget_grid.as_mut().unwrap();
    l.apply(2, "A", span, pos);
    assert!(l.entries[&2].z > l.entries[&1].z);
    let shown = resolve_widgets(&s, "A", &g, &[], false);
    assert_eq!(shown[&1], normal);
    assert_eq!(shown[&2], r);
}
#[test]
fn no_space_does_not_delete_intent_and_hotplug_recovers() {
    let mut s = settings((1..=15).map(|i| Widget::new(i, "photo")).collect());
    let g = grid(Preset::Dense, 1920, 1080);
    seed_widgets(&mut s, "A", &g, &[]);
    let normal = resolve_widgets(&s, "A", &g, &[], false);
    assert_eq!(normal.len(), 15);
    let small = Grid::new(Preset::Dense, (140, 140), R::new(0, 0, 140, 140)).unwrap();
    let old = s.widget_grid.clone();
    let fewer = resolve_widgets(&s, "A", &small, &[], false);
    assert!(fewer.len() < normal.len());
    assert_eq!(s.widget_grid, old);
    assert_eq!(resolve_widgets(&s, "A", &g, &[], false), normal);
    assert!(resolve_widgets(&s, "B", &g, &[], false).is_empty());
}
#[test]
fn custom_plugin_span_survives_resolution() {
    let mut s = settings(vec![Widget::new(7, "plugin")]);
    let g = grid(Preset::Large, 1280, 720);
    let mut map = BTreeMap::new();
    map.insert(7, SpanSpec::plugin(&[[1, 3]], Some([1, 3])));
    seed_widgets_with_specs(&mut s, "A", &g, &[], &map);
    assert_eq!(
        s.widget_grid.as_ref().unwrap().entries[&7].span,
        Span::new(1, 3)
    );
    let pos = resolve_widgets_with_specs(&s, "A", &g, &[], false, &map);
    assert_eq!(pos[&7].w, g.cell);
    assert_eq!(pos[&7].h, g.cell * 3 + 2 * g.gap);
}

#[test]
fn editor_reveals_disabled_without_rearranging_active_widgets() {
    let mut s = settings((1..=3).map(|i| Widget::new(i, "clock")).collect());
    s.widgets[2].on = false;
    let g = grid(Preset::Medium, 1920, 1080);
    seed_widgets(&mut s, "A", &g, &[]);
    let l = s.widget_grid.as_mut().unwrap();
    // Два прежних места попали в одну точку. Скрытый виджет претендует
    // именно на ближайшую свободную альтернативу.
    for (id, row, col) in [(1, 2, 2), (2, 2, 2), (3, 1, 2)] {
        l.apply(
            id,
            "A",
            Span::new(2, 1),
            Position::Grid {
                row,
                col,
                cols: g.cols,
                rows: g.rows,
            },
        );
    }
    let desktop = resolve_widgets(&s, "A", &g, &[], false);
    let editor = resolve_widgets(&s, "A", &g, &[], true);
    for id in [1, 2] {
        assert_eq!(desktop[&id], editor[&id]);
    }
    assert!(editor[&2].inter(&editor[&3]).empty());
}

#[test]
fn dense_720_with_bar_and_dock_still_supports_compact_variants() {
    let g = Grid::new(Preset::Dense, (1280, 720), R::new(0, 32, 1280, 632)).unwrap();
    for (kind, style, look, span) in [
        ("clock", "stack", "", (1, 2)),
        ("clock", "matrix", "", (2, 1)),
        ("clock", "serif", "", (2, 1)),
        ("wallclock", "stack", "", (2, 2)),
        ("graph", "", "", (2, 1)),
        ("net", "", "", (2, 1)),
        ("media", "", "cover", (2, 1)),
        ("media", "", "card", (3, 1)),
        ("cal", "", "", (1, 1)),
        ("notes", "", "", (2, 2)),
    ] {
        let mut w = Widget::new(1, kind);
        w.style = style.into();
        w.look = look.into();
        assert!(
            catalog(&w).fits(&g, Span::new(span.0, span.1)),
            "{kind} {style} {look} {span:?}"
        );
    }
    assert!(SpanSpec::plugin(&[[1, 1]], None).fits(&g, Span::new(1, 1)));
}

#[test]
fn content_fit_falls_back_then_restores_the_original_span() {
    let wide = grid(Preset::Dense, 1280, 720);
    let tiny = grid(Preset::Dense, 320, 120);
    let wanted = Span::new(1, 1);
    let kind = crate::screen_time_ui::KIND;
    let small = catalog(&Widget::new(2, kind));
    assert!(tiny.size(wanted).is_some());
    assert!(!small.fits(&tiny, wanted));
    assert_eq!(small.closest(&tiny, 1, 1), Some(Span::new(2, 1)));
    assert_eq!(effective_span(&wide, &small, wanted), Some(wanted));

    let mut tall = Widget::new(1, "media");
    tall.look = "card".into();
    tall.x = 100;
    tall.y = 70;
    assert_eq!(catalog(&tall).closest(&tiny, 500, 500), None);
    let mut graph = Widget::new(3, "graph");
    graph.x = tall.x;
    graph.y = tall.y;
    let slot = tiny
        .propose(catalog(&graph).default, graph.x, graph.y, false, &[])
        .target
        .unwrap()
        .1;
    let mut s = settings(vec![tall, Widget::new(2, kind), graph]);
    // Плеер не влезает, но не занимает место читаемого графика.
    assert!(seed_widgets(&mut s, "A", &tiny, &[]));
    let rooms = resolve_widgets(&s, "A", &tiny, &[], false);
    assert!(!rooms.contains_key(&1));
    assert_eq!(rooms[&3], slot);
    let l = s.widget_grid.as_mut().unwrap();
    assert!(l.entries.contains_key(&1));
    let pos = l.entries[&2].position;
    l.apply(2, "A", wanted, pos);
    let preferred = s.widget_grid.clone();
    let rooms = resolve_widgets(&s, "A", &tiny, &[], false);
    assert_eq!(
        (rooms[&2].w, rooms[&2].h),
        tiny.size(Span::new(2, 1)).unwrap()
    );
    let rooms = resolve_widgets(&s, "A", &wide, &[], false);
    assert!(rooms.contains_key(&1));
    assert_eq!((rooms[&2].w, rooms[&2].h), wide.size(wanted).unwrap());
    assert_eq!(s.widget_grid, preferred);
}

#[test]
fn free_size_roundtrips_and_scales_each_axis_without_catalog() {
    let source = grid(Preset::Medium, 1920, 1080);
    let frame = R::new(source.bounds.right() - 179, source.bounds.y + 197, 73, 51);
    let obstruction = R::new(frame.right() - 3, frame.y, 30, frame.h);
    let p = source.propose_free_rect(frame, &[obstruction]);
    assert_eq!(p.intersections, vec![frame.inter(&obstruction)]);
    let (position, accepted) = p.target.unwrap();
    assert_eq!(accepted, frame);

    let mut s = settings(vec![Widget::new(1, "notes")]);
    let invalid_span = Span::new(9, 8);
    assert!(!catalog(&s.widgets[0]).content_fits(frame.w, frame.h));
    assert!(source.size(invalid_span).is_none());
    let mut layout = Layout::default();
    layout.apply(1, "A", invalid_span, position);
    let json = serde_json::to_string(&layout).unwrap();
    s.widget_grid = Some(serde_json::from_str(&json).unwrap());
    assert_eq!(s.widget_grid.as_ref(), Some(&layout));
    assert_eq!(resolve_widgets(&s, "A", &source, &[], false)[&1], frame);
    let dense = grid(Preset::Dense, 1920, 1080);
    assert_eq!(dense.project(position, invalid_span), Some(frame));

    let portrait = grid(Preset::Medium, 1080, 1920);
    let scaled = resolve_widgets(&s, "A", &portrait, &[], false)[&1];
    let pixels = |n, from, to| (f64::from(n) * f64::from(to) / f64::from(from)).round() as i32;
    assert_eq!(
        scaled.w,
        pixels(frame.w, source.bounds.w, portrait.bounds.w)
    );
    assert_eq!(
        scaled.h,
        pixels(frame.h, source.bounds.h, portrait.bounds.h)
    );
    assert_eq!(
        scaled.x - portrait.bounds.x,
        pixels(
            frame.x - source.bounds.x,
            source.bounds.w - frame.w,
            portrait.bounds.w - scaled.w
        )
    );
    assert_eq!(
        scaled.y - portrait.bounds.y,
        pixels(
            frame.y - source.bounds.y,
            source.bounds.h - frame.h,
            portrait.bounds.h - scaled.h
        )
    );
    assert_eq!(scaled.inter(&portrait.bounds), scaled);
    // Даже после нескольких проекций в файл не попадают округлённые пиксели.
    assert_eq!(resolve_widgets(&s, "A", &source, &[], false)[&1], frame);
}

#[test]
fn old_shift_positions_omit_size_and_free_resize_clamps_safely() {
    let g = grid(Preset::Medium, 1920, 1080);
    let span = Span::new(2, 1);
    let legacy: Position =
        serde_json::from_str(r#"{"mode":"free","x":11,"y":13,"refW":1460,"refH":814}"#).unwrap();
    assert!(matches!(legacy, Position::Free { size: None, .. }));
    assert!(serde_json::to_value(legacy).unwrap().get("size").is_none());
    let (w, h) = g.size(span).unwrap();
    let expected = g
        .propose(span, g.bounds.x + 11, g.bounds.y + 13, true, &[])
        .target
        .unwrap();
    assert_eq!(
        g.project(expected.0, span),
        Some(R::new(g.bounds.x + 11, g.bounds.y + 13, w, h))
    );
    assert_eq!(g.project(legacy, span).unwrap().w, w);

    let (min_pos, min) = g
        .propose_free_rect(R::new(i32::MAX, i32::MIN, 1, i32::MIN), &[])
        .target
        .unwrap();
    assert_eq!((min.w, min.h), (MIN_FREE_W, MIN_FREE_H));
    assert_eq!((min.right(), min.y), (g.bounds.right(), g.bounds.y));
    assert_eq!(g.project(min_pos, span), Some(min));
    let (max_pos, max) = g
        .propose_free_rect(R::new(i32::MAX, i32::MIN, i32::MAX, i32::MAX), &[])
        .target
        .unwrap();
    assert_eq!(max, g.bounds);
    assert_eq!(g.project(max_pos, span), Some(max));
    let tiny = Grid {
        bounds: R::new(0, 0, MIN_FREE_W - 1, MIN_FREE_H - 1),
        ..g
    };
    assert!(tiny.propose_free_rect(g.bounds, &[]).target.is_none());
    assert!(tiny.project(min_pos, span).is_none());
}

#[test]
fn new_layer_appends_without_reordering_old_layers_even_after_overflow() {
    let mut l = Layout::default();
    let snapped = Position::Grid {
        col: 0,
        row: 0,
        cols: 8,
        rows: 4,
    };
    let span = Span::new(1, 1);
    let g = grid(Preset::Large, 1920, 1080);
    let (free, _) = g
        .propose_free_rect(R::new(120, 120, 41, 79), &[])
        .target
        .unwrap();
    l.apply(7, "A", span, snapped);
    l.apply(9, "A", span, free);
    let old = (l.entries[&7].z, l.entries[&9].z);
    assert!(old.0 < old.1);
    l.apply(1, "A", span, snapped);
    assert_eq!((l.entries[&7].z, l.entries[&9].z), old);
    assert!(l.entries[&1].z > old.1);
    l.entries.get_mut(&1).unwrap().z = u64::MAX;
    l.entries.get_mut(&9).unwrap().z = u64::MAX;
    l.apply(2, "A", span, snapped);
    // До уплотнения 1 и 9 имели одинаковый z; порядок при этом по ID.
    let z = |id| l.entries[&id].z;
    assert!(z(7) < z(1) && z(1) < z(9) && z(9) < z(2));
}

#[test]
fn queued_new_widget_never_steals_a_projected_or_fallback_frame() {
    let g = Grid {
        bounds: R::new(10, 10, 390, 90),
        origin: (10, 10),
        cell: 90,
        gap: 10,
        cols: 4,
        rows: 1,
    };
    let span = Span::new(2, 1);
    let mut s = settings(vec![Widget::new(1, "graph"), Widget::new(2, "graph")]);
    let mut l = Layout::default();
    let pos = |cols| Position::Grid {
        col: 0,
        row: 0,
        cols,
        rows: 1,
    };
    l.apply(1, "A", span, pos(g.cols));
    // На прежней сетке было другое число клеток. Проекция пересеклась
    // с нативной рамкой №1, поэтому №2 уже пользуется запасным местом.
    l.apply(2, "A", span, pos(8));
    s.widget_grid = Some(l);
    let before = resolve_widgets(&s, "A", &g, &[], false);
    assert_eq!(before[&1], g.rect(0, 0, span).unwrap());
    assert_eq!(before[&2], g.rect(2, 0, span).unwrap());
    let mut newcomer = Widget::new(3, "graph");
    newcomer.x = before[&2].x;
    newcomer.y = before[&2].y;
    s.widgets.push(newcomer);
    assert!(seed_widgets(&mut s, "A", &g, &[]));
    let l = s.widget_grid.as_ref().unwrap();
    assert!(l.entries[&3].deferred);
    assert!(l.entries[&3].z > l.entries[&2].z);
    assert_eq!(resolve_widgets(&s, "A", &g, &[], false), before);
    s.widgets.remove(1);
    retain_current(&mut s);
    let freed = resolve_widgets(&s, "A", &g, &[], false);
    assert_eq!(freed[&1], before[&1]);
    assert_eq!(freed[&3], before[&2]);
}

/// первый запуск: часы сверху ровно посередине (стоячий экран не в счёт, там колонок нечётное число)
#[test]
fn first_clock_stands_at_the_top_center() {
    for (w, h) in [(1920, 1080), (2560, 1440), (3840, 2160), (1366, 768), (1280, 720), (3440, 1440)] {
        let mut s = Settings::parse_disk(Default::default());
        let g = Grid::new(Preset::default(), (w, h), R::new(0, 32, w, h - 32)).unwrap();
        assert!(seed_widgets(&mut s, "A", &g, &[(1, R::new(48, 72, 380, 190))]));
        let r = resolve_widgets(&s, "A", &g, &[], false)[&1];
        assert!((r.x + r.w / 2 - w / 2).abs() <= 1, "{w}×{h}: {r:?}");
        assert_eq!(r.y, g.origin.1, "{w}×{h}");
    }
}
