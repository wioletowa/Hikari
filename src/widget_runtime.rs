//! Привязка чистой клеточной раскладки к выходам Wayland.
//! Размеры здесь логические: дробный scale меняет буфер, но не координаты мыши.
use crate::app::{App, State};
use crate::config::Widget;
use crate::gfx::R;
use crate::widget_layout::{self as layout, Grid, SpanSpec};
use std::collections::{BTreeMap, HashMap};

pub fn span_spec(st: &State, w: &Widget) -> SpanSpec {
    if w.kind == "plugin" {
        if let Some((plugin, part)) = w.source.split_once(':') {
            if let Some(p) = st
                .plug
                .list
                .iter()
                .find(|p| p.id == plugin)
                .and_then(|p| p.man.widget.iter().find(|p| p.id == part))
            {
                if let Some(s) = p.widget_spans() {
                    return s;
                }
            }
        }
    }
    layout::catalog(w)
}

/// Обе постоянные панели на одной стороне складываются; всплывший док не двигает рабочий стол.
fn work_area(size: (i32, i32), bar: Option<(bool, i32)>, dock: Option<(&str, i32)>) -> R {
    let (w, h) = size;
    let (mut l, mut r, mut t, mut b) = (0i32, 0i32, 0i32, 0i32);
    if let Some((low, n)) = bar {
        if low {
            b = n.max(0)
        } else {
            t = n.max(0)
        }
    }
    if let Some((edge, n)) = dock {
        let v = match edge {
            "left" => &mut l,
            "right" => &mut r,
            "top" => &mut t,
            _ => &mut b,
        };
        *v = v.saturating_add(n.max(0));
    }
    R::new(
        l,
        t,
        w.saturating_sub(l).saturating_sub(r).max(0),
        h.saturating_sub(t).saturating_sub(b).max(0),
    )
}

/// Wlr layer-shell не меняет порядок в слое. Уже упорядоченный префикс
/// оставляем, а вновь создаваемые поверхности идут только над ним.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StackPlacement {
    Reuse(u32),
    Create { replace: Option<u32> },
}

pub(crate) fn stack_plan(
    live: &[(u32, u32)], // (surface id, widget id)
    wanted: impl IntoIterator<Item = u32>,
) -> Vec<StackPlacement> {
    let by_widget: HashMap<_, _> = live.iter().map(|&(sid, widget)| (widget, sid)).collect();
    let mut last = None;
    let mut new_top = false;
    wanted.into_iter().map(move |widget| {
        let old = by_widget.get(&widget).copied();
        if let Some(sid) = old.filter(|&sid| !new_top && last.is_none_or(|p| p < sid)) {
            last = Some(sid);
            StackPlacement::Reuse(sid)
        } else {
            new_top = true;
            StackPlacement::Create { replace: old }
        }
    }).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameChange {
    Keep,
    Move,
    Configure { size_changed: bool },
}

type PendingMargin = (i32, i32, i32, i32, bool, bool);

fn frame_change(
    size: (i32, i32),
    margin: (i32, i32),
    pending: Option<PendingMargin>,
    target: R,
) -> FrameChange {
    let requested = (target.w, target.h);
    let at = (target.x, target.y);
    match pending {
        Some((x, y, w, h, false, false)) if (w, h) == requested => {
            if (x, y) == at { FrameChange::Keep }
            else { FrameChange::Configure { size_changed: false } }
        }
        // Даже при прежнем ещё видимом размере надо отменить запрошенный, но
        // пока не полученный configure другого размера.
        Some(_) => FrameChange::Configure { size_changed: true },
        None if size != requested => FrameChange::Configure { size_changed: true },
        None if margin != at => FrameChange::Move,
        None => FrameChange::Keep,
    }
}

impl App {
    pub(crate) fn widget_editor_painted_rect(&self, id: u32, output: &str) -> Option<R> {
        if self.st.widget_frames.get(&id).is_none_or(|(o, _)| o != output) {
            return None;
        }
        let wall_clock = crate::wallclock::widget(&self.st).is_some_and(|w| w.id == id);
        self.surfs.iter()
            .filter(|(_, s)| !s.closing && s.output == output)
            .filter_map(|(&sid, s)| {
                let r = s.widget_painted_rect(id)?;
                let expected_kind = if wall_clock {
                    s.kind == crate::app::SKind::WallClock
                } else {
                    s.kind == crate::app::SKind::Widget(id)
                };
                Some(((expected_kind, sid), r))
            })
            .max_by_key(|(k, _)| *k)
            .map(|(_, r)| r)
    }

    /// Один и тот же якорь используется при предпросмотре и публикации кадра.
    pub(crate) fn widget_auto_object_frame(
        &mut self, w: &Widget, out: &str, grid: &Grid, span: layout::Span,
    ) -> Option<R> {
        let span = layout::effective_span(grid, &layout::catalog(w), span)?;
        let frame = grid.rect(0, 0, span)?;
        let size = self.output_size(out);
        Some(self.widget_auto_clock_frame(w, out, size, grid.bounds, frame))
    }

    /// Вернуть true, пока для этого кадра ожидается configure. Уже запрошенные
    /// размеры не отправляем повторно на обычном добавлении или обновлении.
    pub(crate) fn sync_widget_frame(&mut self, sid: u32, target: R) -> bool {
        let Some(s) = self.surfs.get_mut(&sid) else { return false };
        match frame_change((s.w, s.h), s.margin, s.pending_margin, target) {
            FrameChange::Keep => s.pending_margin.is_some(),
            FrameChange::Move => {
                self.move_surface(sid, target.x, target.y);
                false
            }
            FrameChange::Configure { size_changed } => {
                s.pending_margin = Some((target.x, target.y, target.w, target.h, false, false));
                if size_changed {
                    s.pending_at = Some(std::time::Instant::now());
                    s.layer.set_size(target.w as u32, target.h as u32);
                    s.layer.commit();
                }
                true
            }
        }
    }

    /// Только постоянно закреплённый док влияет на сетку. При переносе дока на другой
    /// монитор пересчитываются оба; показ по наведению не меняет ни одной клетки.
    fn widget_pinned_dock(&self) -> Option<(String, String, i32)> {
        if self.st.set.dock && !self.st.locked && self.st.set.dock_hide == "never" {
            let out = self.focus_out();
            if !out.is_empty() {
                return Some((
                    out,
                    self.st.set.dock_side.clone(),
                    crate::dock::thick(&self.st).saturating_add(self.st.set.dock_margin),
                ));
            }
        }
        None
    }

    pub(crate) fn widget_dock_changed(&mut self) {
        if self.st.widget_dock_stamp != self.widget_pinned_dock() {
            self.sync_widgets();
        }
    }

    /// Отсутствие xdg-output — повод отложить миграцию, а не записать запасные 1920×1080.
    fn widget_outputs(&self) -> BTreeMap<String, (i32, i32)> {
        let mut infos = BTreeMap::new();
        for o in self.outputs.outputs() {
            if let Some(i) = self.outputs.info(&o) {
                if let Some(n) = i.name.filter(|s| !s.is_empty()) {
                    // Независим от порядка объявления wl_output; неоднозначный ключ не используем.
                    infos
                        .entry(n)
                        .and_modify(|v| *v = None)
                        .or_insert(i.logical_size.filter(|&(w, h)| w > 0 && h > 0));
                }
            }
        }
        infos
            .into_iter()
            .filter_map(|(name, v)| v.map(|size| (name, size)))
            .collect()
    }

    pub(crate) fn widget_refresh_frames(&mut self) {
        // Legacy migration may generate missing entries while projecting the
        // live preview. Never let rendering modify the immutable review plan.
        let preview_layout = self.st.config_test.is_some().then(|| self.st.set.widget_grid.clone());
        let outputs = self.widget_outputs();
        let preset = self
            .st
            .set
            .widget_grid
            .as_ref()
            .map(|l| l.preset)
            .unwrap_or_default();
        let focus = self.focus_out();
        self.st.widget_dock_stamp = self.widget_pinned_dock();
        let mut grids = HashMap::new();
        for (out, &size) in &outputs {
            let bar = (!self.st.bar_hidden && self.bar_on(out) && self.st.set.bar_hide == "never")
                .then(|| {
                    (
                        crate::bar::low(&self.st.set),
                        crate::bar::geo(&self.st.set, size.0).0 + crate::app::BAR_H,
                    )
                });
            let dock = self
                .st
                .widget_dock_stamp
                .as_ref()
                .filter(|(o, _, _)| o == out)
                .map(|(_, edge, n)| (edge.as_str(), *n));
            if let Some(g) = Grid::new(preset, size, work_area(size, bar, dock)) {
                grids.insert(out.clone(), g);
            }
        }
        let specs: BTreeMap<_, _> = self
            .st
            .set
            .widgets
            .iter()
            .filter(|w| w.kind == "plugin")
            .map(|w| (w.id, span_spec(&self.st, w)))
            .collect();
        let seed_out = if self.st.editing {
            &self.st.widget_edit_out
        } else {
            &focus
        };
        if let Some(g) = grids.get(seed_out) {
            let mut legacy = vec![];
            let mut ay = g.bounds.y + 40;
            for w in &self.st.set.widgets {
                if self
                    .st
                    .set
                    .widget_grid
                    .as_ref()
                    .is_some_and(|l| l.entries.contains_key(&w.id))
                {
                    continue;
                }
                let mut old = w.clone();
                old.w = old.w.clamp(0, 32768);
                old.h = old.h.clamp(0, 32768);
                let (ww, hh) = crate::widgets::size_of(&old, &mut self.res.wfonts);
                let (vw, vh) = if w.kind == "wallclock" {
                    (ww, hh)
                } else {
                    (ww - 4, hh - crate::widgets::RISE - 4)
                };
                let (x, y) = if w.x == -1 && w.y == -1 {
                    let y = ay;
                    ay = ay.saturating_add(vh + 16);
                    (48, y)
                } else {
                    (w.x, w.y)
                };
                legacy.push((w.id, R::new(x, y, vw, vh)));
            }
            layout::seed_widgets_with_specs(&mut self.st.set, seed_out, g, &legacy, &specs);
        }
        let wc = crate::wallclock::widget(&self.st).cloned();
        let auto = wc.as_ref().and_then(|w| {
            let e = self.st.set.widget_grid.as_ref()?.entries.get(&w.id)?;
            if !matches!(e.position, layout::Position::AutoObject) {
                return None;
            }
            let out = e.output.clone();
            let g = grids.get(&out)?;
            let anchored = self.widget_auto_object_frame(w, &out, g, e.span)?;
            Some((out, w.id, anchored))
        });
        let mut frames = HashMap::new();
        for (out, g) in &grids {
            let auto: Vec<_> = auto
                .iter()
                .filter(|(o, _, _)| o == out)
                .map(|(_, i, r)| (*i, *r))
                .collect();
            let placed = layout::resolve_widgets_with_specs(
                &self.st.set,
                out,
                g,
                &auto,
                self.st.editing && *out == self.st.widget_edit_out,
                &specs,
            );
            if self.st.set.widgets_shown && !self.st.locked {
                frames.extend(placed.into_iter().map(|(i, r)| (i, (out.clone(), r))));
            }
        }
        crate::flow_extras::apply_vinyl(&self.st, &grids, &mut frames);
        if let Some(saved) = preview_layout {
            self.st.set.widget_grid = saved;
        }
        self.st.widget_grids = grids;
        self.st.widget_frames = frames;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_final_layer_does_not_replace_old_surfaces() {
        use StackPlacement::{Create, Reuse};
        // Слоты/ID не обязаны быть в порядке объявления. Новый z сортирует
        // ID 9 в конец, даже когда 2 был поднят Shift до вставки.
        let live = [(11, 2), (7, 1)];
        let plan = |ids: &[u32]| stack_plan(&live, ids.iter().copied());
        assert_eq!(plan(&[1, 2, 9]), [Reuse(7), Reuse(11), Create { replace: None }]);
        assert_eq!(plan(&[1, 2]), [Reuse(7), Reuse(11)]); // #9 не влез.
        assert_eq!(plan(&[2, 1]), [Reuse(11), Create { replace: Some(7) }]); // реальный raise.
    }

    #[test]
    fn stable_widgets_do_not_request_geometry_on_add() {
        use FrameChange::{Configure, Keep};
        let r = R::new(4, 8, 104, 120);
        let pending = Some((r.x, r.y, r.w, r.h, false, false));
        assert_eq!(frame_change((104, 120), (4, 8), None, r), Keep);
        assert_eq!(frame_change((64, 72), (4, 8), pending, r), Keep);
        assert_eq!(frame_change((64, 72), (4, 8), pending, R::new(9, 8, 104, 120)),
            Configure { size_changed: false });
        assert_eq!(frame_change((64, 72), (4, 8), pending, R::new(4, 8, 64, 72)),
            Configure { size_changed: true });
    }

    fn fixture_home() -> std::path::PathBuf {
        use std::{env, path::PathBuf};
        let root = PathBuf::from(
            env::var_os("HIKARI_WIDGET_FIXTURE_HOME").expect("private temporary root"),
        );
        assert!(root.is_absolute() && root.is_dir());
        for v in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
        ] {
            let path = PathBuf::from(env::var_os(v).expect(v))
                .canonicalize()
                .unwrap();
            assert!(
                path.starts_with(root.canonicalize().unwrap()),
                "{v} outside synthetic home"
            );
        }
        root
    }

    #[test]
    #[ignore = "requires isolated HOME and XDG dirs (HIKARI_WIDGET_FIXTURE_HOME)"]
    fn free_tiny_widget_frames_are_drawn_and_inputs_stay_inside() {
        use crate::ui::{Act, Ui};
        use crate::widget_layout::{FreeSize, Layout, Position, Span};
        let _root = fixture_home();
        let mut settings = crate::config::Settings::default();
        settings.widgets_shown = true;
        settings.widgets = crate::widgets::KINDS.iter().enumerate()
            .map(|(i, &(kind, _))| Widget::new(i as u32 + 1, kind)).collect();
        let wc = settings.widgets.iter_mut().find(|w| w.kind == "wallclock").unwrap();
        wc.style = "analog".into();
        let mut st = State::new(settings, crate::wm::Wm::default());
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        st.media.title = "Demo track".into();
        st.media.length = 120.0;
        for (w, h) in [(36,32), (70,47), (110,36), (36,110)] {
            let frame = R::new(0,0,w,h);
            let mut l = Layout::default();
            for tile in &st.set.widgets {
                l.apply(tile.id, "synthetic", Span::new(2,2), Position::Free {
                    x: 0, y: 0, ref_w:640, ref_h:360,
                    size: Some(FreeSize {w, h, ref_w:640, ref_h:360}),
                });
                st.widget_frames.insert(tile.id, ("synthetic".into(), frame));
            }
            st.set.widget_grid = Some(l);
            st.widget_edit_out = "synthetic".into();
            for editing in [false, true] {
                st.editing = editing;
                for tile in &st.set.widgets {
                    st.sel_widget = tile.id;
                    let special = tile.kind == "wallclock";
                    let (ww, hh) = if special { (w, h) } else { (w+4, h+4) };
                    let mut pixels = vec![0u32;(ww*hh) as usize];
                    let mut ui = Ui { cv: crate::gfx::Canvas::new(&mut pixels, ww, hh),
                        f:&mut fonts, ic:&mut icons, t:st.t, zones:Vec::new(),
                        ptr:None, down:false, anim:false, blink:false, tr:crate::i18n::tr };
                    if special { crate::wallclock::draw(&mut ui, &st, ww, hh); }
                    else { crate::widgets::draw(&mut ui, &st, tile.id, ww, hh); }
                    let body = &tile.kind;
                    assert!(ui.zones.iter().all(|z| z.r == z.r.inter(&frame)),
                        "{body} overflow at {w}×{h}");
                    if body=="media" {
                        assert!(ui.zones.iter().any(|z| z.act == Act::MediaPlay));
                    }
                    if editing {
                        assert!(ui.zones.iter().any(|z|z.act == Act::WDrag(tile.id) && z.r==frame));
                    }
                    drop(ui);
                    assert!(pixels.iter().any(|&p|p>>24>0), "{body} empty at {w}×{h}");
                }
            }
        }
    }

    /// Настоящий растровый путь без Wayland. State::new читает данные шелла, поэтому
    /// фикстура запускается исключительно с явно выделенным временным HOME и XDG.
    #[test]
    #[ignore = "requires isolated HOME and XDG dirs (HIKARI_WIDGET_FIXTURE_HOME)"]
    fn dense_720_content_and_hit_targets() {
        use crate::ui::{Act, Ui};
        use crate::widget_layout::{Preset, Span};
        use std::env;
        let root = fixture_home();
        let size = (1280, 720);
        let work = work_area(size, Some((false, 32)), Some(("bottom", 56)));
        let grid = Grid::new(Preset::Dense, size, work).unwrap();
        let mut settings = crate::config::Settings::default();
        settings.widgets = vec![
            Widget::new(1, "timer"),
            Widget::new(2, "media"),
            Widget::new(3, "cal"),
        ];
        settings.widgets[1].look = "eq".into();
        let mut st = State::new(settings, crate::wm::Wm::default());
        st.media.title = "Demo track".into();
        st.media.artist = "Demo artist".into();
        st.media.length = 120.0;
        st.timers.insert(
            1,
            crate::timer::Timer {
                set: 300,
                ..Default::default()
            },
        );
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let mut img = image::RgbImage::from_pixel(1280, 720, image::Rgb([17, 22, 25]));
        for (i, s, begin) in [
            (1, Span::new(1, 1), (0, 1)),
            (2, Span::new(2, 1), (2, 1)),
            (3, Span::new(2, 2), (5, 1)),
        ] {
            let frame = grid.rect(begin.0, begin.1, s).unwrap();
            assert!(layout::catalog(&st.set.widgets[i as usize - 1])
                .allowed
                .contains(&s));
            let (ww, hh) = (frame.w + 4, frame.h + 4);
            let mut px = vec![0u32; (ww * hh) as usize];
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut px, ww, hh),
                f: &mut fonts,
                ic: &mut icons,
                t: st.t,
                zones: Vec::new(),
                ptr: None,
                down: false,
                anim: false,
                blink: false,
                tr: crate::i18n::tr,
            };
            crate::widgets::draw(&mut ui, &st, i, ww, hh);
            let local = R::new(0, 0, frame.w, frame.h);
            for z in &ui.zones {
                assert_eq!(
                    z.r,
                    z.r.inter(&local),
                    "action {:?} overflows {local:?}",
                    z.act
                );
            }
            let hit = |act: Act| {
                ui.zones
                    .iter()
                    .any(|z| z.act == act && z.r.w >= 12 && z.r.h >= 12)
            };
            match i {
                1 => assert!(
                    hit(Act::TimerGo(1)) && hit(Act::TimerReset(1)) && hit(Act::TimerWheel(1))
                ),
                2 => assert!(hit(Act::MediaPlay) && hit(Act::MediaSeek)),
                _ => assert!(
                    ui.zones.is_empty(),
                    "month grid is not a clickable calendar popup"
                ),
            }
            drop(ui);
            let ink = px
                .iter()
                .copied()
                .filter(|&p| p >> 24 > 0)
                .collect::<std::collections::BTreeSet<_>>();
            assert!(ink.len() > 4, "missing text/controls in widget {i}");
            for y in 0..hh {
                for x in 0..ww {
                    let v = px[(y * ww + x) as usize];
                    if v >> 24 > 0 {
                        img.put_pixel(
                            (frame.x + x) as u32,
                            (frame.y + y) as u32,
                            image::Rgb([(v >> 16) as u8, (v >> 8) as u8, v as u8]),
                        );
                    }
                }
            }
        }
        if env::var_os("HIKARI_WIDGET_SAVE_FIXTURE").is_some() {
            img.save(root.join("dense-720-content.png")).unwrap();
        }
    }

    #[test]
    fn nine_density_fixtures_use_logical_cells_and_stay_clear_of_real_chrome() {
        use layout::{Preset, Span};
        for size in [(1280, 720), (1920, 1080), (2560, 1440)] {
            let work = work_area(size, Some((false, 32)), Some(("right", 60)));
            for (p, cols, rows) in [
                (Preset::Large, 8, 4),
                (Preset::Medium, 10, 5),
                (Preset::Dense, 12, 6),
            ] {
                let g = Grid::new(p, size, work).unwrap();
                assert_eq!((g.cols, g.rows), (cols, rows));
                let first = g.rect(0, 0, Span { w: 1, h: 1 }).unwrap();
                let last = g.rect(cols - 1, rows - 1, Span { w: 1, h: 1 }).unwrap();
                assert_eq!(first.w, first.h);
                assert!(first.x > work.x && first.y > work.y);
                assert!(last.right() < work.right() && last.bottom() < work.bottom());
            }
        }
        // 1920x1080 при 1.5x — та же логическая геометрия, что 1280x720 при 1x.
        assert_eq!(
            work_area((1920 / 3 * 2, 1080 / 3 * 2), None, None),
            work_area((1280, 720), None, None)
        );
    }

    #[test]
    fn plugin_manifest_spans_are_optional_and_bounded() {
        use crate::plugins::Part;
        let old: Part = toml::from_str("id='one'").unwrap();
        assert!(old.widget_spans().is_none());
        let bad: Part = toml::from_str("id='one'\nallowed_spans=true").unwrap();
        assert!(bad.widget_spans().is_none());
        let p: Part =
            toml::from_str("allowed_spans=[[3,1],[9,9],[3,1],[2,2]]\ndefault_span=[2,2]").unwrap();
        let spec = p.widget_spans().unwrap();
        assert_eq!((spec.default.w, spec.default.h), (2, 2));
        assert_eq!(spec.allowed.len(), 2);
    }

    #[test]
    fn persistent_chrome_is_reserved_once_on_its_output() {
        let size = (1280, 720);
        assert_eq!(
            work_area(size, Some((false, 32)), Some(("top", 48))),
            R::new(0, 80, 1280, 640)
        );
        assert_eq!(
            work_area(size, Some((true, 32)), Some(("right", 48))),
            R::new(0, 0, 1232, 688)
        );
        assert_eq!(
            work_area(size, None, Some(("left", 48))),
            R::new(48, 0, 1232, 720)
        );
        assert_eq!(work_area(size, None, None), R::new(0, 0, 1280, 720));
    }
}
