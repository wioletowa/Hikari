use super::{size_label, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::ui::{Act, Cur, Tone, Ui};
use crate::widget_layout::Span;

pub fn draw_grid(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) {
    if !st.editing || out != st.widget_edit_out {
        return;
    }
    let Some(g) = st.widget_grids.get(out) else {
        return;
    };
    ui.cv.fill(R::new(0, 0, w, h), ui.t.bg.alpha(0.30));
    for row in 0..g.rows {
        for col in 0..g.cols {
            if let Some(r) = g.rect(col, row, Span { w: 1, h: 1 }) {
                ui.cv.outline(r, ui.t.text.alpha(0.22), 1);
            }
        }
    }
}

/// Небольшой пассивный предпросмотр самой сетки; точки привязки и рамки
/// берутся с одного настоящего выхода, не перехватывая управление настроек.
pub fn draw_miniature(ui: &mut Ui, st: &State, box_: R) {
    let Some((out, g)) = st
        .widget_grids
        .get_key_value(&st.widget_edit_out)
        .or_else(|| st.widget_grids.iter().min_by_key(|(out, _)| *out))
    else {
        return;
    };
    let one = Span::new(1, 1);
    let Some(first) = g.rect(0, 0, one) else {
        return;
    };
    let Some(last) = g.rect(g.cols - 1, g.rows - 1, one) else {
        return;
    };
    let (gw, gh) = (last.right() - first.x, last.bottom() - first.y);
    let scale = ((box_.w - 4) as f64 / gw as f64).min((box_.h - 4) as f64 / gh as f64);
    if scale <= 0. {
        return;
    }
    let (ox, oy) = (
        box_.x + (box_.w - (gw as f64 * scale).round() as i32) / 2,
        box_.y + (box_.h - (gh as f64 * scale).round() as i32) / 2,
    );
    let proj = |r: R| {
        R::new(
            ox + ((r.x - first.x) as f64 * scale).round() as i32,
            oy + ((r.y - first.y) as f64 * scale).round() as i32,
            (r.w as f64 * scale).round().max(1.) as i32,
            (r.h as f64 * scale).round().max(1.) as i32,
        )
    };
    ui.cv.push_clip(box_);
    for row in 0..g.rows {
        for col in 0..g.cols {
            if let Some(r) = g.rect(col, row, one) {
                ui.cv.outline(proj(r), ui.t.border, 1);
            }
        }
    }
    for (_, r) in st.widget_frames.values().filter(|(name, _)| name == out) {
        ui.cv.fill(proj(*r), ui.t.red.alpha(0.42));
    }
    ui.cv.pop_clip();
}

fn handles(r: R) -> [(R, R); 4] {
    // Четыре непересекающиеся зоны. У маленькой рамки ручки сокращаются
    // соответственно длинам сторон; центр остаётся доступен для переноса.
    let (hx, hy) = ((r.w / 4).clamp(1, 13), (r.h / 4).clamp(1, 13));
    let horizontal = |cx, cy| {
        let cap = hx.min(10);
        (
            R::new(cx - hx, cy - hy.min(11), hx * 2, hy.min(11) * 2),
            R::new(cx - cap, cy - 2, cap * 2, 5),
        )
    };
    let vertical = |cx, cy| {
        let cap = hy.min(10);
        (
            R::new(cx - hx.min(11), cy - hy, hx.min(11) * 2, hy * 2),
            R::new(cx - 2, cy - cap, 5, cap * 2),
        )
    };
    [
        vertical(r.x, r.cy()),
        horizontal(r.x + r.w / 2, r.y),
        vertical(r.right(), r.cy()),
        horizontal(r.x + r.w / 2, r.bottom()),
    ]
}
pub fn draw_handles(ui: &mut Ui, st: &State, out: &str, sel: Option<R>) -> Vec<R> {
    if !st.editing || out != st.widget_edit_out {
        return Vec::new();
    }
    if let Some(v) = st.widget_editor.view.as_ref().filter(|v| v.output == out) {
        if let Some(r) = v.requested {
            ui.cv.ants(r, ui.t.text_hi.alpha(0.62), 4, 0);
        }
        if let Some(r) = v.target {
            ui.cv.fill(r, ui.t.red.alpha(0.09));
            ui.cv.outline(r, ui.t.red.alpha(0.85), 2);
        }
        // Только площадь реального пересечения. Рамку соседа целиком не заливаем.
        for &r in &v.intersections {
            if r.w > 0 && r.h > 0 {
                ui.cv.fill(r, C::hex(0xf6ae55).alpha(0.30));
                ui.cv.outline(r, C::hex(0xffc777).alpha(0.65), 1);
            }
        }
    }
    let mut input = vec![];
    if let Some(r) = sel {
        ui.cv.outline(r, ui.t.red.alpha(0.75), 1);
        for (edge, (hit, cap)) in handles(r).into_iter().enumerate() {
            ui.cv.fill(cap, ui.t.red);
            ui.zone(hit, Act::WResize(st.sel_widget, edge as u8), Cur::Resize);
            input.push(hit);
        }
    }
    input
}
pub fn draw_toolbar(ui: &mut Ui, st: &State, w: i32, _h: i32) {
    if !st.editing {
        return;
    }
    let t = ui.t;
    let r = R::new(0, 0, (w - 4).max(1), 44);
    ui.cv
        .pxbox(r, &BoxStyle::new(t.glass_panel(), t.border).shadow(4));
    ui.zone(r, Act::Block, Cur::Default);
    let mut x = 6;
    if r.w >= 430 {
        let grip = R::new(x, 7, 28, 30);
        ui.cv.icon_in("drag", grip, 2, t.text_dim);
        ui.zone(grip, Act::EditBarDrag, Cur::Grab);
        x += 34;
    }
    let done_w = if r.w < 390 { 34 } else { 90 };
    let done_x = r.right() - 6 - done_w;
    let cancel_w = if r.w < 530 {
        28
    } else {
        (ui.w(PX, crate::i18n::tr("отмена")) + 34).clamp(90, 106)
    };
    let dx = done_x - cancel_w - 4;
    let mut aw = ui.w(PX, "добавить") + 39;
    if r.w < 320 {
        aw = 86.min((dx - x - 4).max(22));
    }
    let extra = super::missing(st, &st.widget_edit_out).count();
    let label = if extra > 0 && r.w >= 390 {
        format!("{} · {}", crate::i18n::tr("добавить"), extra)
    } else {
        crate::i18n::tr("добавить").to_owned()
    };
    if extra > 0 && r.w >= 390 {
        aw = (ui.w(PX, &label) + 35).min((dx - x - 4).max(22));
    }
    let add = R::new(x, 7, aw, 28);
    ui.button(add, &label, "", Tone::Plain, false, true, Act::EditAdd);
    if aw >= 78 {
        ui.cv.icon_in(
            "down",
            R::new(add.right() - 18, add.y, 16, add.h),
            1,
            t.text_dim,
        );
    }
    x += aw + 6;
    let sel = st.set.widgets.iter().find(|w| {
        w.id == st.sel_widget
            && st
                .widget_frames
                .get(&w.id)
                .is_some_and(|(o, _)| o == &st.widget_edit_out)
    });
    if let Some(widget) = sel {
        let label = size_label(st, widget);
        let b = R::new(x, 7, (ui.w(PX, &label) + 20).max(64), 28);
        if b.right() + 8 <= dx {
            ui.button(
                b,
                &label,
                "",
                Tone::Plain,
                false,
                true,
                Act::GridSizeMenu(widget.id),
            );
            x = b.right() + 8;
        }
        for (icon, act, tone) in [
            ("gear", Act::WMenu(widget.id), Tone::Plain),
            ("copy", Act::WSet(widget.id, "dup", ""), Tone::Plain),
            (
                if widget.on { "eye" } else { "eye_off" },
                Act::WSet(widget.id, "on", ""),
                Tone::Plain,
            ),
            ("trash", Act::WDel(widget.id), Tone::Danger),
        ] {
            if x + 30 > dx - 3 {
                break;
            }
            ui.button(R::new(x, 7, 28, 28), "", icon, tone, false, true, act);
            x += 32;
        }
    }
    // Короткое состояние прямо в панели, не подсказка у нижней границы стола.
    if st.widget_editor.notice && dx - x > 65 {
        ui.text_in(PX, R::new(x, 7, dx - x - 2, 28), "нет места", t.warn);
    }
    ui.button(
        R::new(dx, 7, cancel_w, 28),
        if cancel_w < 40 { "" } else { "отмена" },
        "close",
        Tone::Plain,
        false,
        true,
        Act::EditCancel,
    );
    ui.button(
        R::new(done_x, 7, done_w, 28),
        if done_w < 40 { "" } else { "готово" },
        "check",
        Tone::Primary,
        false,
        true,
        Act::EditDone,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlay_paints_only_in_editor_and_only_intersections_are_amber() {
        use crate::widget_layout::{Grid, Preset};
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let size = (640, 360);
        let out = "fixture";
        st.widget_edit_out = out.into();
        let g = Grid::new(Preset::Medium, size, R::new(0, 24, 640, 336)).unwrap();
        st.widget_grids.insert(out.into(), g);
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut data = vec![0; 640 * 360];
        let mut ui = Ui {
            cv: crate::gfx::Canvas::new(&mut data, 640, 360),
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
        draw_grid(&mut ui, &st, out, 640, 360);
        let box_ = R::new(140, 90, 90, 66);
        assert!(draw_handles(&mut ui, &st, out, Some(box_)).is_empty());
        draw_toolbar(&mut ui, &st, 550, 48);
        assert!(ui.cv.buf.iter().all(|v| *v == 0));
        assert!(ui.zones.is_empty());
        st.editing = true;
        draw_grid(&mut ui, &st, "another", 640, 360);
        assert!(ui.cv.buf.iter().all(|v| *v == 0));
        draw_grid(&mut ui, &st, out, 640, 360);
        let first = g.rect(0, 0, Span::new(1, 1)).unwrap();
        let px = |x: i32, y: i32| (y * 640 + x) as usize;
        assert_ne!(
            ui.cv.buf[px(first.x, first.y)],
            ui.cv.buf[px(first.x + 4, first.y + 4)]
        );
        ui.cv.buf.fill(0);
        st.widget_editor.view = Some(super::super::View {
            output: out.into(),
            target: None,
            requested: None,
            intersections: vec![box_],
        });
        assert!(draw_handles(&mut ui, &st, out, None).is_empty());
        assert_eq!(ui.cv.buf[px(box_.x - 1, box_.cy())], 0);
        assert_ne!(ui.cv.buf[px(box_.x + 3, box_.cy())], 0);
        assert_eq!(ui.cv.buf[px(box_.right(), box_.cy())], 0);
        assert!(ui.zones.is_empty());
        let hit = draw_handles(&mut ui, &st, out, Some(box_));
        assert_eq!(hit.len(), 4);
        assert!(ui.zones.iter().all(|z| matches!(z.act, Act::WResize(..))));
        draw_toolbar(&mut ui, &st, 550, 48);
        assert!(ui.zones.iter().any(|z| z.act == Act::EditAdd));
        assert!(ui.zones.iter().any(|z| z.act == Act::EditDone));
        assert!(ui.zones.iter().any(|z| z.act == Act::EditCancel));
    }
    // Отдельная, явно запрошенная выгрузка. Не снимает экран, не использует
    // Wayland; обычный cargo test никогда не пишет PNG. Не перезаписываем файл.
    #[test]
    #[ignore = "opt-in: HIKARI_WIDGET_GRID_PREVIEW=/path/to/new.png"]
    fn export_dense_editor_png() {
        use crate::config::{Settings, Widget};
        use crate::widget_layout::{Grid, Preset};
        let Some(path) = std::env::var_os("HIKARI_WIDGET_GRID_PREVIEW") else {
            return;
        };
        let (width, height) = (1280, 720);
        let mut settings = Settings::default();
        settings.bar_island = false;
        settings.bar_left = vec!["workspaces".into()];
        settings.bar_center.clear();
        settings.bar_right.clear();
        settings.widgets = vec![];
        let mut st = State::new(settings, crate::wm::Wm::default());
        let out = "DEMO";
        st.editing = true;
        st.widget_edit_out = out.into();
        st.sel_widget = 2;
        st.media.player = "Hikari Demo".into();
        st.media.title = "Northern Lights".into();
        st.media.artist = "Hikari Ensemble".into();
        st.media.status = "Paused".into();
        st.media.length = 184.;
        st.media.pos = 54.;
        st.media.art.clear();
        let g = Grid::new(
            Preset::Dense,
            (width, height),
            R::new(0, 32, width, height - 32),
        )
        .unwrap();
        st.widget_grids.insert(out.into(), g);
        for (id, kind, col, row, w, h) in [
            (1, "timer", 1, 1, 1, 1),
            (2, "media", 3, 2, 2, 1),
            (3, "cal", 7, 2, 2, 2),
        ] {
            let mut item = Widget::new(id, kind);
            item.frame = true;
            if kind == "media" {
                item.look = "eq".into();
            }
            st.set.widgets.push(item);
            let r = g.rect(col, row, Span::new(w, h)).unwrap();
            st.widget_frames.insert(id, (out.into(), r));
        }
        let from = st.widget_frames[&2].1;
        let req = g.rect(6, 2, Span::new(2, 1)).unwrap();
        let motion = super::super::Gesture {
            id: 2,
            output: out.into(),
            from,
            motion: super::super::Motion::Move,
            dx: req.x - from.x,
            dy: req.y - from.y,
        };
        let (_, preview) = super::super::calculate(&st, &motion, false).unwrap();
        assert!(!preview.intersections.is_empty());
        st.widget_editor.view = Some(super::super::View {
            output: out.into(),
            requested: preview.requested,
            target: preview.target.map(|(_, r)| r),
            intersections: preview.intersections,
        });
        write_canvas_preview(&st, out, width, height, std::path::Path::new(&path));
    }

    #[test]
    #[ignore = "opt-in: HIKARI_WIDGET_HISTORY_PREVIEW=/path/to/private/output-dir"]
    fn export_widget_undo_pngs() {
        use crate::config::{Settings, Widget};
        use crate::widget_layout::{Grid, Layout, Position, Preset};
        use super::super::{commit_gesture, history::History, Gesture, Motion};
        let Some(dir) = std::env::var_os("HIKARI_WIDGET_HISTORY_PREVIEW") else { return };
        let dir = std::path::Path::new(&dir);
        let (width, height) = (1280, 720);
        let out = "DEMO";
        let g = Grid::new(Preset::Dense, (width, height), R::new(0, 32, width, height - 32)).unwrap();
        let mut settings = Settings::default();
        settings.widgets = vec![Widget::new(1, "timer"), Widget::new(2, "cal")];
        settings.bar_island = false;
        settings.bar_left = vec!["workspaces".into()];
        settings.bar_center.clear();
        settings.bar_right.clear();
        let span = Span::new(2, 2);
        let at = |col, row| Position::Grid {col, row, cols: 12, rows: 6};
        let mut layout = Layout { preset: Preset::Dense, ..Layout::default() };
        layout.apply(1, out, Span::new(1, 1), at(1, 1));
        layout.apply(2, out, span, at(3, 2));
        settings.widget_grid = Some(layout);
        let mut st = State::new(settings, crate::wm::Wm::default());
        st.editing = true;
        st.sel_widget = 2;
        st.widget_edit_out = out.into();
        st.widget_grids.insert(out.into(), g);
        let refresh = |st: &mut State| {
            st.widget_frames = st.set.widget_grid.as_ref().unwrap().entries.iter()
                .map(|(&id, e)| (id, (out.into(), g.project(e.position, e.span).unwrap())))
                .collect();
        };
        refresh(&mut st);
        let mut history = History::new(&st.set);
        let from = st.widget_frames[&2].1;
        let to = g.rect(7, 2, span).unwrap();
        let moved = commit_gesture(&mut st, &Gesture { id: 2, output: out.into(), from,
            motion: Motion::Move, dx: to.x - from.x, dy: to.y - from.y }, false);
        assert!(moved);
        assert!(history.note(&st.set));
        refresh(&mut st);
        assert_ne!(from, st.widget_frames[&2].1);
        write_canvas_preview(&st, out, width, height, &dir.join("01-before-undo.png"));
        assert!(history.replay(false, &mut st.set));
        refresh(&mut st);
        assert_eq!(from, st.widget_frames[&2].1);
        write_canvas_preview(&st, out, width, height, &dir.join("02-after-undo.png"));
    }

    fn write_canvas_preview(st: &State, out: &str, width: i32, height: i32, path: &std::path::Path) {
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut pixels = vec![0xff172926u32; (width * height) as usize];
        let mut ui = Ui {
            cv: crate::gfx::Canvas::new(&mut pixels, width, height),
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
        // Фон испытания однотонный, никаких пользовательских обоев или снимков.
        draw_grid(&mut ui, st, out, width, height);
        // боковой бар — столбцом у своего края, как на экране
        let (bx, bw, bh) = match st.set.bar_pos.as_str() {
            "left" if crate::bar::vert(&st.set) => (0, 32, height),
            "right" if crate::bar::vert(&st.set) => (width - 32, 32, height),
            _ => (0, width, 32),
        };
        ui.cv.ox = bx;
        ui.cv.push_clip(R::new(0, 0, bw, bh));
        crate::bar::draw(&mut ui, st, out, bw, bh);
        ui.cv.pop_clip();
        ui.cv.ox = 0;
        for id in st.set.widgets.iter().map(|w| w.id) {
            let r = st.widget_frames[&id].1;
            (ui.cv.ox, ui.cv.oy) = (r.x, r.y);
            ui.cv.push_clip(R::new(0, 0, r.w + 4, r.h + 4));
            crate::widgets::draw(&mut ui, st, id, r.w + 4, r.h + 4);
            ui.cv.pop_clip();
        }
        (ui.cv.ox, ui.cv.oy) = (0, 0);
        draw_handles(&mut ui, st, out, st.widget_frames.get(&st.sel_widget).map(|p| p.1));
        (ui.cv.ox, ui.cv.oy) = ((width - 560) / 2, 43);
        draw_toolbar(&mut ui, st, 560, 52);
        let mut rgb = Vec::with_capacity(pixels.len() * 3);
        for p in pixels {
            rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        let img = image::RgbImage::from_raw(width as u32, height as u32, rgb).unwrap();
        let dest = std::fs::File::create_new(path).unwrap();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::BufWriter::new(dest), image::ImageFormat::Png)
            .unwrap();
    }
    #[test]
    fn resize_handles_follow_the_painted_clock_not_the_pending_layout() {
        use crate::config::{Settings, Widget};
        use crate::render::{screen_widget_frame, widget_painted_zone};
        let (width, height) = (1280, 720);
        let out = "DEMO";
        let small = R::new(58, 95, 424, 175);
        let stretched = R::new(58, 413, 1167, 232);
        for kind in ["wallclock", "clock"] {
            let mut item = Widget::new(1, kind);
            item.style = "monoblock".into();
            let mut settings = Settings::default();
            settings.widgets = vec![item];
            settings.widgets_shown = true;
            let mut st = State::new(settings, crate::wm::Wm::default());
            st.editing = true;
            st.widget_edit_out = out.into();
            st.sel_widget = 1;
            let grid = crate::widget_layout::Grid::new(
                crate::widget_layout::Preset::Dense,
                (width, height),
                R::new(0, 0, width, height),
            ).unwrap();
            st.widget_grids.insert(out.into(), grid);
            let mut fonts = crate::font::Fonts::new();
            let mut icons = crate::icons::Icons::new("");
            for actual in [small, stretched] {
                // Проверяем оба направления, не подменяя видимый буфер логической целью.
                let stale = if actual == small { stretched } else { small };
                st.widget_frames.insert(1, (out.into(), stale));
                let mut data = vec![0xff171c24; (width * height) as usize];
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut data, width, height),
                    f: &mut fonts, ic: &mut icons, t: st.t,
                    zones: vec![], ptr: None, down: false, anim: false, blink: false,
                    tr: crate::i18n::tr,
                };
                let shadow = if kind == "wallclock" { 0 } else { 4 };
                let rise = if kind == "wallclock" { 0 } else { crate::widgets::RISE };
                let margin = (actual.x, actual.y - rise);
                let mut paint = |r: R| {
                    let mut tile = vec![0; ((r.w + shadow) * (r.h + rise + shadow)) as usize];
                    let mut local = Ui {
                        cv: crate::gfx::Canvas::new(
                            &mut tile, r.w + shadow, r.h + rise + shadow,
                        ),
                        f: ui.f, ic: ui.ic, t: st.t, zones: vec![], ptr: None,
                        down: false, anim: false, blink: false, tr: crate::i18n::tr,
                    };
                    local.cv.oy = rise;
                    if kind == "wallclock" {
                        crate::wallclock::draw(&mut local, &st, r.w, r.h);
                    } else {
                        crate::widgets::draw(&mut local, &st, 1, r.w + shadow, r.h + shadow);
                    }
                    let painted = widget_painted_zone(&local.zones);
                    (painted, crate::gfx::Img {
                        w: r.w + shadow, h: r.h + rise + shadow, px: tile,
                    })
                };
                let (painted, tile) = paint(actual);
                assert!(screen_widget_frame(painted, margin, 2).is_none());
                let selected = screen_widget_frame(painted, margin, 1);
                assert_eq!(selected, Some(actual));
                draw_grid(&mut ui, &st, out, width, height);
                ui.cv.image_scaled(&tile, R::new(margin.0, margin.1, tile.w, tile.h), 1.0);
                let hits = draw_handles(&mut ui, &st, out, selected);
                assert_eq!(hits.len(), 4);
                for (idx, (x, y)) in [
                    (actual.x, actual.cy()),
                    (actual.x + actual.w / 2, actual.y),
                    (actual.right(), actual.cy()),
                    (actual.x + actual.w / 2, actual.bottom()),
                ].into_iter().enumerate() {
                    assert!(hits[idx].contains(x.into(), y.into()));
                    assert!(ui.zones.iter().any(|z| z.act == Act::WResize(1, idx as u8)
                        && z.r.contains(x.into(), y.into())));
                }
                assert!(!hits.iter().any(|r| r.contains(stale.right().into(), stale.cy().into())));
                if actual == stretched && kind == "wallclock" {
                    // Только по явному запросу тестового снимка, без настоящего экрана.
                    if let Some(path) = std::env::var_os("HIKARI_CLOCK_FRAME_PREVIEW") {
                        let rgb: Vec<u8> = ui.cv.buf.iter()
                            .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
                            .collect();
                        let img = image::RgbImage::from_raw(width as u32, height as u32, rgb).unwrap();
                        let dest = std::fs::File::create_new(path).unwrap();
                        image::DynamicImage::ImageRgb8(img)
                            .write_to(&mut std::io::BufWriter::new(dest), image::ImageFormat::Png)
                            .unwrap();
                    }
                }
            }
        }
    }

    #[test]
    fn tiny_widget_keeps_four_separate_grips_and_a_drag_center() {
        use crate::widget_layout::{MIN_FREE_H, MIN_FREE_W};
        let r = R::new(50, 60, MIN_FREE_W, MIN_FREE_H);
        let hits = handles(r);
        for (i, (hit, _)) in hits.iter().enumerate() {
            assert!(!hit.contains((r.x + r.w / 2) as f64, r.cy() as f64));
            for (other, _) in &hits[i + 1..] {
                let overlap = hit.inter(other);
                assert!(overlap.w == 0 || overlap.h == 0);
            }
        }
    }

    #[test]
    fn four_handles_are_centered_on_sides_not_corners() {
        let r = R::new(80, 60, 194, 93);
        let h = handles(r);
        for (i, (x, y)) in [
            (80, r.cy()),
            ((r.x + r.w / 2), 60),
            (274, r.cy()),
            ((r.x + r.w / 2), 153),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(h[i].0.contains(x as f64, y as f64));
        }
        for (x, y) in [(80, 60), (274, 60), (80, 153), (274, 153)] {
            assert!(!h.iter().any(|(b, _)| b.contains(x as f64, y as f64)));
        }
    }
}
