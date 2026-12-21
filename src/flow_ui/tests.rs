use super::*;
use crate::{config::Settings, gfx::Canvas, icons::Icons};

#[test]
fn branches_reconnect_independently_and_reject_cycles() {
    let mut r = blank();
    let mut e = Editor::default();
    e.begin(r.clone());
    e.add(Kind::If(Condition::Unplugged));
    e.add(Kind::Do(Action::Quiet));
    e.add(Kind::Do(Action::HideDock));
    r = e.draft.take().unwrap();
    assert!(link(&mut r, 1, Port::Next, 2).unwrap());
    assert!(link(&mut r, 2, Port::Yes, 3).unwrap());
    assert!(link(&mut r, 2, Port::No, 4).unwrap());
    assert_eq!(r.edges.len(), 3);
    assert!(!link(&mut r, 2, Port::No, 4).unwrap());
    assert!(link(&mut r, 2, Port::Next, 4).is_err());
    assert!(link(&mut r, 3, Port::Next, 2).is_err());
    assert!(link(&mut r, 3, Port::Next, 1).is_err());
    r.validate().unwrap();
    let yes = Snapshot {
        game: Some(true),
        unplugged: Some(true),
        ..Default::default()
    };
    let no = Snapshot {
        unplugged: Some(false),
        ..yes.clone()
    };
    assert_eq!(Flow::simulate(&r, &yes).unwrap(), vec![Action::Quiet]);
    assert_eq!(Flow::simulate(&r, &no).unwrap(), vec![Action::HideDock]);
}

#[test]
fn unchanged_drafts_including_every_template_leave_in_one_step() {
    let mut existing = template(0);
    existing.id = 42;
    for rule in (0..5).map(template).chain([blank(), existing]) {
        let mut editor = Editor::default();
        editor.begin(rule.clone());
        assert_eq!(editor.revision().as_ref(), Some(&rule));
        assert!(!editor.dirty);
        // Выбор, смена группы и возврат каретки не меняют данные.
        editor.select(rule.nodes.last().unwrap().id);
        editor.changed();
        assert!(!editor.dirty);
        editor.back();
        assert!(editor.draft.is_none());
        assert!(!editor.confirm_discard);
    }
}

#[test]
fn leave_page_retains_only_actual_edits_and_reverting_clears_dirty() {
    let mut e = Editor::default();
    let mut rule = template(2);
    rule.id = 27;
    rule.name = format!("  {}  ", "x".repeat(90));
    e.begin(rule.clone());
    e.leave_page();
    assert!(e.draft.is_none());

    e.begin(rule.clone());
    let p = rule.nodes[0].clone();
    e.place(p.id, p.x + 5, p.y);
    assert!(e.dirty);
    // В т. ч. при сохранении другой правки имя не обрезается.
    assert_eq!(e.revision().unwrap().name, rule.name);
    e.title.set("Оставить черновик");
    e.changed();
    e.back();
    assert!(e.confirm_discard);
    e.leave_page();
    assert!(!e.confirm_discard);
    assert_eq!(e.revision().unwrap().name, "Оставить черновик");
    e.title.set(&rule.name);
    e.changed();
    assert!(e.dirty);
    e.place(p.id, p.x, p.y);
    assert!(!e.dirty);
    assert_eq!(e.revision().unwrap(), rule);
    e.back();
    assert!(e.draft.is_none());
}

#[test]
fn confirmation_only_offers_stay_save_and_discard_even_in_small_settings() {
    let mut st = fixture(false);
    st.flow_ui.title.set("Changed");
    st.flow_ui.changed();
    st.flow_ui.back();
    for size in [(600, 360), (800, 600)] {
        let (_, zones) = native(&st, size);
        let zone = |a| zones.iter().find(|z| z.act == act(a)).map(|z| z.r);
        let keep = zone(UiAct::KeepEditing).unwrap();
        let save = zone(UiAct::Save).unwrap();
        let discard = zone(UiAct::Discard).unwrap();
        assert!(keep.bottom() <= save.y && save.bottom() <= discard.y);
        assert!(keep.y >= 0 && discard.bottom() <= size.1);
        assert!(zone(UiAct::Back).is_none());
        assert!(zone(UiAct::FocusTitle).is_none());
        assert!(zone(UiAct::AddAction).is_none());
    }
}

#[test]
fn reselecting_a_catalogue_item_preserves_configured_values_and_is_not_an_edit() {
    use crate::flow_when::Event;
    for k in [
        Kind::When(Trigger::Event(Event::Schedule("21:35 67".into()))),
        Kind::When(Trigger::Event(Event::AppOpened("example.Editor".into()))),
        Kind::When(Trigger::Event(Event::ChargeAbove(74))),
        Kind::When(Trigger::LowBattery(17)), Kind::If(Condition::OnBatteryBelow(27)),
        Kind::Do(Action::Volume(71)), Kind::Do(Action::Theme("dusk".into())),
    ] {
        let mut r = blank();
        r.nodes[0].kind = k.clone();
        let mut e = Editor::default();
        e.begin(r);
        e.picker = true;
        e.pick_group = when_group(&k);
        let i = choices(&k).iter().position(|choice| same_choice(choice, &k)).unwrap();
        e.pick_choice(i);
        assert_eq!(&e.node().unwrap().kind, &k);
        assert!(!e.dirty && !e.picker);
    }
}

#[test]
fn picker_validates_visible_group_and_never_switches_to_unavailable_fullscreen() {
    use crate::flow_when::Event;
    let mut e = Editor::default();
    e.begin(blank());
    let list = choices(&e.node().unwrap().kind);
    let full = list.iter().position(|k| k == &Kind::When(Trigger::Event(Event::FullscreenOn))).unwrap();
    let focus = list.iter().position(|k| k == &Kind::When(Trigger::Event(Event::AppFocused(String::new())))).unwrap();
    e.picker = true;
    e.pick_group = 0;
    e.pick_choice(focus);
    assert!(!e.dirty && e.picker);
    e.pick_group = 1;
    e.pick_choice(full);
    assert!(!e.dirty && e.picker);
    e.pick_choice(focus);
    assert!(e.dirty && !e.picker);
    assert_eq!(&e.node().unwrap().kind, &list[focus]);
}

#[test]
fn selecting_a_block_reopens_its_inspector_from_simulation() {
    let mut st = fixture(true);
    let current = st.flow_ui.selected.unwrap();
    st.flow_ui.select(current);
    assert!(st.flow_ui.preview == Preview::Closed);
    assert!(native(&st, (900, 675)).1.iter().any(|z| z.act == act(UiAct::OpenPicker)));
}

#[test]
fn native_scrolled_picker_has_separate_hit_zones_and_reflows_when_closed() {
    use crate::flow_when::Event;
    for (w, h) in [(640, 430), (1030, 575)] {
        let mut st = fixture(false);
        let e = &mut st.flow_ui;
        e.select(1);
        e.picker = true;
        e.pick_group = 1;
        let list = choices(&e.node().unwrap().kind);
        let app = list.iter().position(|k| k == &Kind::When(Trigger::Event(Event::AppOpened(String::new())))).unwrap();
        let full = list.iter().position(|k| k == &Kind::When(Trigger::Event(Event::FullscreenOn))).unwrap();
        // Стартуем с большого сдвига, как после смены размера окна или закрытия длинного списка.
        st.sscroll = (1600, "flow");
        st.flow_ui.scroll_reflow.set(true);
        let (_, zones) = native(&st, (w,h));
        assert!(crate::settings::scroll_of(&st) < 1600);
        let mut opts = zones.iter().filter(|z| matches!(z.act, Act::Flow(UiAct::Pick(_))));
        let app_zone = opts.clone().find(|z| z.act == act(UiAct::Pick(app))).unwrap();
        assert!(app_zone.r.x >= 0 && app_zone.r.right() <= w && app_zone.r.bottom() <= h);
        assert!(!opts.clone().any(|z| z.act == act(UiAct::Pick(full))));
        while let Some(z) = opts.next() {
            for next in opts.clone() {
                let both = z.r.inter(&next.r);
                assert!(both.w == 0 || both.h == 0);
            }
        }
        let old_scroll = crate::settings::scroll_of(&st);
        st.flow_ui.pick_choice(app);
        st.flow_ui.scroll_reflow.set(true);
        let (_, zones) = native(&st, (w,h));
        assert!(crate::settings::scroll_of(&st) < old_scroll);
        assert!(zones.iter().any(|z| z.act == act(UiAct::FocusValue)));
    }
}

#[test]
fn all_when_categories_share_the_event_columns_at_each_width() {
    // Полноценная вкладка настроек, включая боковую панель и весь редактор.
    let mut st = fixture(false);
    st.flow_ui.select(1);
    st.flow_ui.picker = true;
    let mut f = crate::font::Fonts::new();
    let widest = choices(&st.flow_ui.node().unwrap().kind)
        .iter()
        .map(|k| f.width(crate::font::PX, &describe(k)))
        .max()
        .unwrap();
    // 233 px занимает боковая панель с полями. Между ячейками зазор 6 px.
    let min_for = |n| 233 + (widest + 18) * n - 6;
    for (width, expected) in [(min_for(2) - 1, 1), (min_for(2), 2),
                              (min_for(3) - 1, 2), (min_for(3), 3)] {
        let mut reference = Vec::new();
        for group in 0..6 {
            st.flow_ui.pick_group = group;
            let (_, zones) = native(&st, (width, 1180));
            let bounds = |z: &crate::ui::Zone| (z.r.x, z.r.w);
            let cats: Vec<_> = zones.iter().filter(|z| matches!(z.act, Act::Flow(UiAct::PickGroup(_)))).collect();
            let events: Vec<_> = zones.iter().filter(|z| matches!(z.act, Act::Flow(UiAct::Pick(_)))).collect();
            assert_eq!(cats.len(), 6);
            let columns: Vec<_> = cats.iter().filter(|z| z.r.y == cats[0].r.y)
                .map(|z| bounds(z)).collect();
            assert_eq!(columns.len(), expected, "window width {width}, group {group}");
            assert!(cats.last().unwrap().r.bottom() + 10 <= events[0].r.y);
            for (i, z) in events.iter().enumerate() {
                assert_eq!(bounds(z), columns[i % expected], "event {i}, group {group}");
            }
            if group == 0 { reference = columns; } else { assert_eq!(columns, reference); }
        }
    }
}

#[test]
fn drag_is_absolute_preserves_edges_and_clamps_to_graph() {
    let mut e = Editor::default();
    e.begin(template(1));
    e.graph.set(Some(Graph {
        area: R::new(230, 150, 470, 220),
    }));
    let before = e.draft.as_ref().unwrap().clone();
    let id = before.nodes[1].id;
    e.move_by(id, 47., 22.);
    let first = (e.node().unwrap().x, e.node().unwrap().y);
    e.move_by(id, 47., 22.);
    assert_eq!((e.node().unwrap().x, e.node().unwrap().y), first);
    assert_ne!(first, (before.nodes[1].x, before.nodes[1].y));
    e.move_by(id, f64::MAX, f64::MAX);
    assert_eq!(
        (e.node().unwrap().x, e.node().unwrap().y),
        (XMAX - NODE_W - 9, YMAX - NODE_H - 9)
    );
    assert_eq!(e.draft.as_ref().unwrap().edges, before.edges);
    assert!(e.dirty);
}

#[test]
fn export_cannot_overwrite_existing_file_or_follow_link() {
    use std::{fs, os::unix::fs::symlink};
    let temp = std::env::temp_dir().join(format!(
        "hikari-flow-ui-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&temp).unwrap();
    let p = temp.join("test.json");
    export_new(&p, "first").unwrap();
    assert!(export_new(&p, "changed").is_err());
    let link = temp.join("symlink.json");
    symlink(&p, &link).unwrap();
    assert!(export_new(&link, "changed").is_err());
    assert!(crate::config_plan::read_bounded(&link).is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), "first");
    fs::remove_dir_all(&temp).unwrap();
}

fn fixture(preview: bool) -> State {
    let mut st = State::with_sys(Settings::default(), Default::default(), Default::default());
    st.stab = "flow";
    st.flow_ui.begin(template(1));
    st.flow_ui.selected = Some(2);
    if preview {
        st.flow_ui.snapshot.battery = Some(16);
        st.flow_ui.snapshot.unplugged = Some(true);
        st.flow_ui.trace =
            Flow::simulate(&st.flow_ui.revision().unwrap(), &st.flow_ui.snapshot).unwrap();
        st.flow_ui.preview = Preview::Result;
    }
    st
}

fn native(st: &State, size: (i32, i32)) -> (Vec<u32>, Vec<crate::ui::Zone>) {
    let (w, h) = size;
    let mut buf = vec![0; (w * h) as usize];
    let mut fonts = crate::font::Fonts::new();
    let mut icons = Icons::new("hicolor");
    let mut ui = Ui {
        cv: Canvas::new(&mut buf, w, h),
        f: &mut fonts,
        ic: &mut icons,
        t: st.t,
        zones: vec![],
        ptr: None,
        down: false,
        anim: false,
        blink: false,
        tr: crate::i18n::tr,
    };
    crate::settings::draw(&mut ui, st, w, h);
    let zones = std::mem::take(&mut ui.zones);
    drop(ui);
    (buf, zones)
}

#[test]
fn settings_draw_exposes_both_branch_ports_and_real_inspector() {
    let st = fixture(false);
    let (pixels, zones) = native(&st, (800, 600));
    let r = st.flow_ui.draft.as_ref().unwrap();
    let cond = r
        .nodes
        .iter()
        .find(|n| matches!(n.kind, Kind::If(_)))
        .unwrap()
        .id;
    let has = |a: UiAct| zones.iter().any(|z| z.act == act(a));
    assert!(has(UiAct::Output(cond, Port::Yes)));
    assert!(has(UiAct::Output(cond, Port::No)));
    let port_zone = |p| zones.iter().find(|z| z.act == act(UiAct::Output(cond, p))).unwrap().r;
    assert!(port_zone(Port::Yes).bottom() <= port_zone(Port::No).y);
    assert!(has(UiAct::Input(cond)));
    assert!(has(UiAct::OpenPicker));
    assert!(has(UiAct::RunPreview));
    assert!(has(UiAct::Save));
    assert!(pixels.iter().filter(|&&p| p != 0).count() > 38_000);
    let g = st.flow_ui.graph.get().unwrap();
    assert!(g.area.w < 800 && g.area.h < 600);
    let _ = native(&st, (600, 360));
    let g = st.flow_ui.graph.get().unwrap();
    assert!(g.area.w < 600);
}

#[test]
fn narrow_settings_keeps_title_back_and_saved_toggle_reachable() {
    let mut st = fixture(false);
    let draft = st.flow_ui.draft.as_mut().unwrap();
    draft.id = 42;
    draft.enabled = true;
    st.flow_ui.dirty = false;
    for size in [(800, 600), (600, 360)] {
        let (_, zones) = native(&st, size);
        let zone = |a: UiAct| zones.iter().find(|z| z.act == act(a)).map(|z| z.r).unwrap();
        let back = zone(UiAct::Back);
        let title = zone(UiAct::FocusTitle);
        let enabled = zone(UiAct::Enable);
        let export = zone(UiAct::Export);
        let mut f = crate::font::Fonts::new();
        assert!(back.w >= f.width(crate::font::PX, l("Правила", "Rules")) + 29);
        assert!(enabled.w >= f.width(crate::font::PX, l("Выключить", "Disable")) + 29);
        assert!(back.right() <= title.x);
        assert!(title.w >= 60);
        assert!(enabled.right() < export.x);
        assert!(export.right() < size.0);
    }
}

#[test]
#[ignore = "opt-in: native Canvas UI frames without compositor, FLOW_UI_PNG_DIR"]
fn export_automation_frames() {
    let dir =
        std::path::PathBuf::from(std::env::var_os("FLOW_UI_PNG_DIR").expect("output directory"));
    let (w, h) = (900, 675);
    for (p, name) in [
        (false, "hikari-flow-editor.png"),
        (true, "hikari-flow-simulation.png"),
    ] {
        let st = fixture(p);
        let (px, _) = native(&st, (w, h));
        let rgb: Vec<_> = px
            .into_iter()
            .flat_map(|p| {
                let [_, r, g, b] = p.to_be_bytes();
                [r, g, b]
            })
            .collect();
        image::RgbImage::from_raw(w as u32, h as u32, rgb)
            .unwrap()
            .save(dir.join(name))
            .unwrap();
    }
}

#[test]
fn spotify_review_key_is_bound_to_exact_saved_disabled_rule_node_and_revision() {
    let mut r = template(0);
    r.id = 71;
    let node = r.nodes[1].id;
    r.nodes[1].kind = Kind::Do(Action::StartSpotify);
    let key = LaunchKey {
        rule: 71,
        node,
        revision: 8,
    };
    let eligible = |draft: &Rule, saved: &Rule, rev, u, dirty| {
        spotify_review_key(Some(draft), Some(saved), rev, u, dirty)
    };
    assert_eq!(eligible(&r, &r, 8, node, false), Some(key));
    assert_ne!(eligible(&r, &r, 9, node, false), Some(key));
    assert!(eligible(&r, &r, 0, node, false).is_none());
    assert!(eligible(&r, &r, 8, node, true).is_none());
    assert!(eligible(&r, &r, 8, r.nodes[0].id, false).is_none());
    assert!(spotify_review_key(Some(&r), None, 8, node, false).is_none());

    let mut changed = r.clone();
    changed.nodes[1].x += 1;
    assert!(eligible(&changed, &r, 8, node, false).is_none());
    let mut running = r.clone();
    running.enabled = true;
    assert!(eligible(&running, &running, 8, node, false).is_none());
    let mut created = r.clone();
    created.id = 0;
    assert!(eligible(&created, &created, 8, node, false).is_none());
}

#[test]
fn only_native_gate_may_review_approve_or_enable_spotify() {
    let key = LaunchKey {
        rule: 1,
        node: 2,
        revision: 3,
    };
    let mut rule = template(0);
    assert!(!needs_local_enable(&rule));
    for action in [
        Action::StartSpotify,
        Action::Brightness(60),
        Action::Volume(40),
    ] {
        rule.nodes[1].kind = Kind::Do(action);
        assert!(needs_local_enable(&rule));
    }
    assert!(UiAct::ReviewSpotify(2).requires_local_consent());
    assert!(UiAct::GrantSpotify(key).requires_local_consent());
    assert!(UiAct::EnableLocal.requires_local_consent());
    for a in [
        UiAct::Import,
        UiAct::RunPreview,
        UiAct::Validate,
        UiAct::CancelSpotify,
        UiAct::Enable,
    ] {
        assert!(!a.requires_local_consent());
    }
}

#[test]
fn editor_offers_a_ten_percent_brightness_floor_without_mutating_imports() {
    let mut imported = Kind::Do(Action::Brightness(0));
    let mut volume = Kind::Do(Action::Volume(0));
    let (b, b_min) = amount(&mut imported).unwrap();
    assert_eq!((*b, b_min), (0, 10));
    let (v, v_min) = amount(&mut volume).unwrap();
    assert_eq!((*v, v_min), (0, 0));
}

fn consent_pixels(
    size: (i32, i32),
    limit: i32,
    program: &str,
    argv: &[&str],
    fresh: bool,
) -> (Vec<u32>, Vec<crate::ui::Zone>) {
    let (w, h) = size;
    let st = State::with_sys(Settings::default(), Default::default(), Default::default());
    let mut buf = vec![st.t.bg.0; (w * h) as usize];
    let mut fonts = crate::font::Fonts::new();
    let mut icons = Icons::new("hicolor");
    let mut ui = Ui {
        cv: Canvas::new(&mut buf, w, h),
        f: &mut fonts,
        ic: &mut icons,
        t: st.t,
        zones: vec![],
        ptr: None,
        down: false,
        anim: false,
        blink: false,
        tr: crate::i18n::tr,
    };
    let key = LaunchKey {
        rule: 1,
        node: 2,
        revision: 3,
    };
    ui.cv.push_clip(R::new(0, 0, w, limit));
    paint::draw_spotify_review_fixture(
        &mut ui,
        R::new(25, 18, w - 50, h - 36),
        program,
        argv,
        fresh,
        key,
    );
    ui.cv.pop_clip();
    let zones = std::mem::take(&mut ui.zones);
    drop(ui);
    (buf, zones)
}

#[test]
fn native_spotify_review_hides_permission_when_literal_is_clipped_or_review_expired() {
    let p = "/usr/bin/spotify";
    let key = LaunchKey {
        rule: 1,
        node: 2,
        revision: 3,
    };
    let allowed = |z: &[crate::ui::Zone]| z.iter().any(|z| z.act == act(UiAct::GrantSpotify(key)));
    let (px, valid) = consent_pixels((600, 385), 385, p, &[], true);
    assert!(allowed(&valid));
    assert!(!px.is_empty());
    assert!(!allowed(&consent_pixels((600, 385), 385, p, &[], false).1));
    let long = "p".repeat(900);
    assert!(!allowed(
        &consent_pixels((600, 385), 385, &long, &[], true).1
    ));
    assert!(!allowed(
        &consent_pixels((600, 385), 385, p, &[&long], true).1
    ));
    assert!(!allowed(&consent_pixels((600, 385), 88, p, &[], true).1));
}

#[test]
#[ignore = "opt-in: native synthetic Spotify consent page; does not create, confirm, or use a grant"]
fn export_spotify_review_frame() {
    let dir =
        std::path::PathBuf::from(std::env::var_os("FLOW_UI_PNG_DIR").expect("output directory"));
    let (w, h) = (700, 470);
    let (px, _) = consent_pixels((w, h), h, "/usr/bin/spotify", &[], true);
    let rgb: Vec<_> = px
        .into_iter()
        .flat_map(|p| {
            let [_, r, g, b] = p.to_be_bytes();
            [r, g, b]
        })
        .collect();
    image::RgbImage::from_raw(w as u32, h as u32, rgb)
        .unwrap()
        .save(dir.join("hikari-flow-spotify-review.png"))
        .unwrap();
}
