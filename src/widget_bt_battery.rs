//! Заряд Bluetooth-периферии: читаем уже полученный снимок BlueZ.
use crate::gfx::{C, R};
use crate::net::{bt_icon, BtDev, BtState};
use crate::ui::Ui;
use std::f32::consts::TAU;

const CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Icon {
    System(&'static str),
    Watch,
    Buds,
    Case,
}

fn icon(d: &BtDev) -> Icon {
    if matches!(d.icon.as_str(), "watch" | "phone-watch" | "wearable-watch") {
        return Icon::Watch;
    }
    let alias = d.name.to_ascii_lowercase();
    if matches!(d.icon.as_str(), "" | "audio-headset" | "audio-headphones") {
        if alias.contains("charging case") || alias.contains("earbuds case") {
            return Icon::Case;
        }
        if alias.contains("buds") || alias.contains("airpods") {
            return Icon::Buds;
        }
    }
    Icon::System(bt_icon(&d.icon, &d.name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tile<'a> {
    path: &'a str,
    icon: Icon,
    pct: Option<u8>,
}

fn percentage(d: &BtDev) -> Option<u8> {
    d.battery.filter(|p| *p <= 100)
}

pub(crate) fn has_connected(s: &BtState) -> bool {
    s.devices.iter().any(|d| d.connected)
}

fn tiles(s: &BtState) -> Vec<Tile<'_>> {
    // ID BlueZ, а не процент или имя: показания не передвигают устройство.
    let mut devices: Vec<_> = s.devices.iter().filter(|d| d.connected).collect();
    devices.sort_unstable_by_key(|d| (d.path.as_str(), std::cmp::Reverse(percentage(d))));
    devices.dedup_by(|a, b| !a.path.is_empty() && a.path == b.path);
    devices
        .into_iter()
        .take(CAPACITY)
        .map(|d| Tile {
            path: &d.path,
            icon: icon(d),
            pct: percentage(d),
        })
        .collect()
}

/// UI обновляется только когда изменился видимый набор и процент.
pub fn changed(before: &BtState, after: &BtState) -> bool {
    tiles(before) != tiles(after)
}

/// Квадраты с центрированием каждой строки. Пустых ячеек нет; 3-й круг
/// в две строки встаёт снизу по центру. Сжатая широкая плашка может стать рядом.
fn cells(r: R, count: usize, fixed: bool) -> Vec<R> {
    if count == 0 || r.empty() {
        return Vec::new();
    }
    let n = if fixed { CAPACITY } else { count.min(CAPACITY) } as i32;
    let short = r.w.min(r.h);
    let r = r.inset(crate::widgets::compact_tile_inset(r));
    let gap = (short / 17).clamp(2, 9);
    let fit = |dim: i32, steps: i32| (dim - gap * (steps - 1)).div_euclid(steps);
    let (side, cols, rows) = if fixed {
        (fit(r.w, 2).min(fit(r.h, 2)), 2, 2)
    } else {
        (1..=n)
            .map(|cols| {
                let rows = (n + cols - 1) / cols;
                (fit(r.w, cols).min(fit(r.h, rows)), cols, rows)
            })
            .max_by_key(|&(side, cols, rows)| (side, -(cols - rows).abs(), cols))
            .unwrap()
    };
    if side < 7 {
        return Vec::new();
    }
    let stride = side + gap;
    let y = r.y + (r.h - rows * stride + gap) / 2;
    (0..n)
        .map(|i| {
            let row = i / cols;
            let row_cols = (n - row * cols).min(cols);
            let x = r.x + (r.w - row_cols * stride + gap) / 2;
            R::new(x + (i % cols) * stride, y + row * stride, side, side)
        })
        .collect()
}

fn ring(ui: &mut Ui, r: R, pct: Option<u8>, track: C, accent: C) {
    // Аналитическое сглаживание границ/капсул дуги; ничего не масштабируется
    // отдельно по Y, даже когда можно свободно сжать весь виджет.
    let side = r.w as f32;
    let center = side / 2.0;
    let half = (side * 0.045).clamp(0.7, 5.0);
    let radius = (center - half - 0.75).max(0.0);
    let (inner, outer) = ((radius - half - 0.7).max(0.0), radius + half + 0.7);
    let progress = pct.unwrap_or(0);
    let angle = progress as f32 / 100.0 * TAU;
    let (end_sin, end_cos) = angle.sin_cos();
    let (ex, ey) = (end_sin * radius, -end_cos * radius);
    let coverage = |d: f32| (half + 0.55 - d).clamp(0.0, 1.0);
    for iy in 0..r.h {
        let y = iy as f32 + 0.5 - center;
        for ix in 0..r.w {
            let x = ix as f32 + 0.5 - center;
            let d2 = x.mul_add(x, y * y);
            if d2 < inner * inner || d2 > outer * outer {
                continue;
            }
            let d = (d2.sqrt() - radius).abs();
            let base = coverage(d);
            if base <= 0.0 {
                continue;
            }
            let active = if progress == 0 {
                0.0
            } else if progress == 100 || x.atan2(-y).rem_euclid(TAU) <= angle {
                base
            } else {
                let start = (x * x + (y + radius) * (y + radius)).sqrt();
                let end = ((x - ex) * (x - ex) + (y - ey) * (y - ey)).sqrt();
                coverage(start.min(end)).min(base)
            };
            let pixel = R::new(r.x + ix, r.y + iy, 1, 1);
            ui.cv.fill(pixel, track.fade(base));
            if active > 0.0 {
                ui.cv.fill(pixel, accent.fade(active));
            }
        }
    }
}

fn glyph(ui: &mut Ui, r: R, icon: Icon, c: C) {
    let size = (r.w * 4 / 10 / 7).clamp(1, 5);
    let rows = match icon {
        Icon::System(name) => {
            ui.cv.icon_in(name, r, size, c);
            return;
        }
        Icon::Watch => [
            "..###..", ".#####.", ".#...#.", ".#.###.", ".#...#.", ".#####.", "..###..",
        ],
        Icon::Buds => [
            "###.###", "###.###", ".##.##.", "..#.#..", "..#.#..", "..#.#..", ".......",
        ],
        Icon::Case => [
            ".#####.", "#######", "#######", ".......", "###.###", "#######", ".#####.",
        ],
    };
    let x = r.x + (r.w - 7 * size) / 2;
    let y = r.y + (r.h - 7 * size) / 2;
    for (row, bits) in rows.iter().enumerate() {
        for (column, bit) in bits.bytes().enumerate() {
            if bit == b'#' {
                ui.cv.fill(
                    R::new(x + column as i32 * size, y + row as i32 * size, size, size),
                    c,
                );
            }
        }
    }
}

pub fn draw(ui: &mut Ui, snapshot: &BtState, r: R, fixed: bool) {
    let tiles = tiles(snapshot);
    let rects = cells(r, tiles.len(), fixed);
    if rects.is_empty() {
        return;
    }
    ui.cv.push_clip(r);
    let t = ui.t;
    for (i, rect) in rects.into_iter().enumerate() {
        let Some(tile) = tiles.get(i) else {
            // Vacancy: neutral circle and genuinely empty center.
            ring(ui, rect, None, t.text_dim.fade(0.30), t.ok);
            continue;
        };
        let (track, ink) = match tile.pct {
            // A real zero is distinguishable from missing telemetry.
            Some(0) => (t.warn.fade(0.60), t.warn),
            Some(_) => (t.text_dim.fade(0.30), t.text_hi),
            None => (t.text_dim.fade(0.42), t.text_dim),
        };
        ring(ui, rect, tile.pct, track, t.ok);
        glyph(ui, rect, tile.icon, ink);
    }
    ui.cv.pop_clip();
}

pub(crate) fn draw_editor_placeholder(ui: &mut Ui, r: R) {
    let text = crate::i18n::tr("нет подключений");
    let ink = ui.t.text_dim;
    let face = [crate::font::PX, crate::font::px(12)]
        .into_iter()
        .find(|&face| r.w >= ui.f.width(face, text) + 10 && r.h >= 54);
    if let Some(face) = face {
        let icon = R::new(r.x, r.y + r.h / 6, r.w, r.h / 2);
        ui.cv.icon_in("bt", icon, 2, ink);
        let hint = R::new(r.x + 5, icon.bottom(), r.w - 10, r.h / 4);
        ui.text_center(face, hint, text, ink);
    } else {
        ui.cv.icon_in("bt", r, (r.h.min(r.w) / 16).clamp(1, 2), ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dev(path: &str, connected: bool, battery: Option<u8>) -> BtDev {
        BtDev {
            path: path.into(),
            name: "Generic".into(),
            connected,
            battery,
            ..Default::default()
        }
    }

    #[test]
    fn connected_devices_keep_zero_and_unknown_battery_distinct() {
        let s = BtState {
            devices: vec![
                dev("f", true, Some(90)),
                dev("d", true, Some(4)),
                dev("z", false, Some(100)),
                dev("c", true, Some(80)),
                dev("a", true, Some(100)),
                dev("j", true, None),
                dev("g", true, Some(101)),
                dev("b", true, Some(0)),
                dev("e", true, Some(1)),
            ],
            ..Default::default()
        };
        assert_eq!(
            tiles(&s)
                .iter()
                .map(|t| (t.path, t.pct))
                .collect::<Vec<_>>(),
            [
                ("a", Some(100)),
                ("b", Some(0)),
                ("c", Some(80)),
                ("d", Some(4))
            ]
        );
        let s = BtState {
            devices: vec![
                dev("a", true, None),
                dev("b", true, Some(0)),
                dev("c", true, Some(101)),
                dev("d", false, Some(88)),
            ],
            ..Default::default()
        };
        assert_eq!(
            tiles(&s)
                .iter()
                .map(|t| (t.path, t.pct))
                .collect::<Vec<_>>(),
            [("a", None), ("b", Some(0)), ("c", None)]
        );
        assert!(has_connected(&s));
    }

    #[test]
    fn no_refresh_from_noise_but_disconnect_and_charge_are_visible() {
        let mut a = BtState {
            devices: vec![dev("a", true, Some(1)), dev("b", false, Some(55))],
            ..Default::default()
        };
        let mut b = a.clone();
        b.devices.reverse();
        b.devices[0].battery = Some(54);
        assert!(!changed(&a, &b));
        b.devices[1].battery = Some(2);
        assert!(changed(&a, &b));
        a.devices.clear();
        b.devices[1].connected = false;
        assert!(!changed(&a, &b));
    }

    #[test]
    fn circles_stay_square_non_overlapping_and_inside_tiny_frame() {
        for size in [(36, 32), (84, 84), (184, 32), (36, 110), (200, 180)] {
            let r = R::new(3, 5, size.0, size.1);
            for count in 0..=4 {
                let cells = cells(r, count, false);
                assert_eq!(cells.len(), count);
                for (i, c) in cells.iter().enumerate() {
                    assert_eq!(c.w, c.h);
                    assert_eq!(c.inter(&r), *c);
                    assert!(cells[..i].iter().all(|other| other.inter(c).empty()));
                }
            }
        }
    }
    #[test]
    fn fixed_geometry_is_always_two_by_two_after_first_connection() {
        for (w, h) in [(36, 32), (32, 96), (180, 34), (172, 172)] {
            let frame = R::new(0, 0, w, h);
            assert!(cells(frame, 0, true).is_empty());
            let full = cells(frame, 4, true);
            assert_eq!(full.len(), 4);
            for count in 1..=4 {
                assert_eq!(cells(frame, count, true), full);
            }
            assert_eq!(full[0].y, full[1].y);
            assert_eq!(full[2].y, full[3].y);
            assert_eq!(full[0].x, full[2].x);
            assert_eq!(full[1].x, full[3].x);
            assert_ne!(full[0].y, full[2].y);
        }
    }

    #[test]
    fn one_connected_without_telemetry_changes_the_rendered_state() {
        let empty = BtState::default();
        let missing = BtState {
            devices: vec![dev("only", true, None)],
            ..Default::default()
        };
        let zero = BtState {
            devices: vec![dev("only", true, Some(0))],
            ..Default::default()
        };
        assert!(changed(&empty, &missing));
        assert!(changed(&missing, &zero));
        assert!(!changed(&missing, &missing));
    }

    fn fixture_devices(count: usize) -> BtState {
        let mut devices = Vec::new();
        for (path, name, icon, charge) in [
            ("01", "Phone", "phone", Some(88)),
            ("02", "Watch", "watch", Some(62)),
            ("03", "Earbuds Case", "audio-headset", Some(36)),
            ("04", "Keyboard", "input-keyboard", None),
        ]
        .into_iter()
        .take(count)
        {
            devices.push(BtDev {
                path: path.into(),
                name: name.into(),
                icon: icon.into(),
                connected: true,
                battery: charge,
                ..Default::default()
            });
        }
        BtState {
            devices,
            ..Default::default()
        }
    }

    fn fixture_scene(light: bool) -> crate::app::State {
        let mut widget = crate::config::Widget::new(1, "btbattery");
        widget.bt_fixed_slots = true;
        widget.frame = true;
        widget.plate_shape = "round".into();
        widget.plate_tone = "surface".into();
        widget.plate_shadow = "soft".into();
        let set = crate::config::Settings {
            light,
            widgets: vec![widget],
            ..Default::default()
        };
        let mut st = crate::app::State::new(set, crate::wm::Wm::default());
        let r = R::new(0, 0, 156, 156);
        st.widget_frames.insert(1, ("QA".into(), r));
        st.widget_edit_out = "QA".into();
        st.sel_widget = 1;
        st
    }

    fn write_png(path: &std::path::Path, width: u32, height: u32, pixels: &[u32]) {
        let mut rgb = Vec::with_capacity(pixels.len() * 3);
        for &p in pixels {
            rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
        let img = image::RgbImage::from_raw(width, height, rgb).unwrap();
        let f = std::fs::File::create_new(path).unwrap();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::BufWriter::new(f), image::ImageFormat::Png)
            .unwrap();
    }

    #[test]
    #[ignore = "opt-in: explicit synthetic XDG dirs and HIKARI_BT_WIDGET_QA output directory"]
    fn native_canvas_bt_slots_and_plate() {
        use crate::{app::State, font::PX, gfx::Canvas, ui::Act};
        let root = std::path::PathBuf::from(std::env::var_os("HIKARI_BT_WIDGET_QA").unwrap());
        for v in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
        ] {
            let path = std::path::PathBuf::from(std::env::var_os(v).unwrap())
                .canonicalize()
                .unwrap();
            assert!(
                path.starts_with(root.canonicalize().unwrap()),
                "{v} outside synthetic home"
            );
        }
        let (mut fonts, mut icons) = (crate::font::Fonts::new(), crate::icons::Icons::new(""));
        let mut render_tile = |st: &State, (w, h): (i32, i32)| {
            let mut pixels = vec![0u32; (w * h) as usize];
            let mut ui = Ui {
                cv: Canvas::new(&mut pixels, w, h),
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
            crate::widgets::draw(&mut ui, st, 1, w, h);
            let hit = ui.zones.iter().any(|z| z.act == Act::WDrag(1));
            let blur = ui.cv.blur.len();
            drop(ui);
            let frame = R::new(0, 0, w - 4, h - 4);
            let input = crate::render::widget_input_regions(st, st.set.widgets.first(), frame, &[]);
            (pixels, hit, blur, input)
        };
        let mut st = fixture_scene(false);
        // No contents, shadow or blur even when all of them are enabled in settings.
        let (empty, hit, blur, input) = render_tile(&st, (160, 160));
        assert!(empty.iter().all(|&p| p == 0));
        assert!(!hit && blur == 0 && input.is_empty());
        let widget = &st.set.widgets[0];
        assert!(crate::widgets::widget_idle_hidden(&st, widget));
        st.editing = true;
        let (editor, hit, _, input) = render_tile(&st, (160, 160));
        assert!(editor.iter().any(|&p| p != 0));
        assert!(hit);
        assert_eq!(input, vec![R::new(0, 0, 156, 156)]);
        assert!(!crate::widgets::widget_idle_hidden(&st, &st.set.widgets[0]));
        st.widget_edit_out = "SECOND-OUTPUT".into();
        assert!(crate::widgets::widget_idle_hidden(&st, &st.set.widgets[0]));
        let (other, hit, _, input) = render_tile(&st, (160, 160));
        assert!(other.iter().all(|&p| p == 0) && !hit && input.is_empty());
        st.editing = false;
        // Real renderer: all connection counts and all supported panel choices are visible.
        for light in [false, true] {
            let mut st = fixture_scene(light);
            for n in 1..=4 {
                st.bt = fixture_devices(n);
                let (framed, _, _, _) = render_tile(&st, (160, 160));
                assert!(framed.iter().any(|&p| p != 0));
                assert_eq!(framed[14 * 160 + 14], st.t.surface.premul());
                st.set.widgets[0].frame = false;
                let (clear, _, _, _) = render_tile(&st, (160, 160));
                assert!(clear.iter().any(|&p| p != 0));
                assert_eq!(clear[14 * 160 + 14], 0);
                assert_ne!(clear, framed);
                st.set.widgets[0].frame = true;
            }
        }
        // An unknown device still has a center glyph; a vacancy never has one.
        let mut st = fixture_scene(false);
        st.bt = fixture_devices(4);
        let c = cells(R::new(0, 0, 156, 156), 4, true)[3];
        let r = c.inset(c.w / 3);
        let (unknown, _, _, _) = render_tile(&st, (160, 160));
        st.bt = fixture_devices(3);
        let (vacancy, _, _, _) = render_tile(&st, (160, 160));
        assert!((r.y..r.bottom()).any(|y| (r.x..r.right()).any(|x| {
            let i = (y * 160 + x) as usize;
            unknown[i] != vacancy[i]
        })));

        // Two separate images from Hikari's own widget and settings renderers.
        let (mut fonts, mut icons) = (crate::font::Fonts::new(), crate::icons::Icons::new(""));
        let (width, height) = (825, 474);
        let mut pixels = vec![0u32; (width * height) as usize];
        let mut st = fixture_scene(false);
        {
            let mut ui = Ui {
                cv: Canvas::new(&mut pixels, width, height),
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
            ui.cv.fill(R::new(0, 0, width, height), C::hex(0x17181c));
            ui.text_in(
                crate::font::px(24),
                R::new(24, 16, width - 48, 36),
                "заряд Bluetooth",
                st.t.text_hi,
            );
            let titles = [
                "нет устройств",
                "1 устройство",
                "3 устройства",
                "4 · без данных у клавиатуры",
            ];
            for (i, title) in titles.into_iter().enumerate() {
                let x = 26 + i as i32 * 200;
                let count = [0, 1, 3, 4][i];
                st.bt = fixture_devices(count);
                ui.text_in(PX, R::new(x, 68, 185, 24), title, st.t.text_hi);
                (ui.cv.ox, ui.cv.oy) = (x, 104);
                crate::widgets::draw(&mut ui, &st, 1, 160, 160);
                (ui.cv.ox, ui.cv.oy) = (0, 0);
            }
            ui.text_in(
                PX,
                R::new(26, 276, 220, 28),
                "в редакторе · нет устройств",
                st.t.text_hi,
            );
            st.bt = BtState::default();
            st.editing = true;
            (ui.cv.ox, ui.cv.oy) = (26, 308);
            crate::widgets::draw(&mut ui, &st, 1, 140, 140);
            (ui.cv.ox, ui.cv.oy) = (0, 0);
            ui.text_in(
                PX,
                R::new(226, 276, 240, 28),
                "авто · три устройства",
                st.t.text_hi,
            );
            st.bt = fixture_devices(3);
            st.editing = false;
            st.set.widgets[0].bt_fixed_slots = false;
            (ui.cv.ox, ui.cv.oy) = (226, 308);
            crate::widgets::draw(&mut ui, &st, 1, 140, 140);
        }
        write_png(
            &root.join("01-bt-slots-dark.png"),
            width as u32,
            height as u32,
            &pixels,
        );

        let mut st = fixture_scene(true);
        st.bt = fixture_devices(3);
        let mut menu = crate::menu::MenuState::new("QA", 0, 0, "заряд Bluetooth", vec![]);
        menu.widget = Some(1);
        menu.panel = Some(st.set.widgets[0].clone());
        menu.nav.plate_open = true;
        let (pw, ph) = crate::wpanel::size(&st.set.widgets[0], menu.nav, 0);
        st.menu = Some(menu);
        let (w, h) = (pw + 260, (ph + 40).max(320));
        let mut pixels = vec![0u32; (w * h) as usize];
        {
            let mut ui = Ui {
                cv: Canvas::new(&mut pixels, w, h),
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
            ui.cv.fill(R::new(0, 0, w, h), C::hex(0xe4e2dc));
            (ui.cv.ox, ui.cv.oy) = (26, 60);
            crate::widgets::draw(&mut ui, &st, 1, 184, 184);
            (ui.cv.ox, ui.cv.oy) = (238, 16);
            crate::wpanel::draw(&mut ui, &st, 1, pw, ph + 8).unwrap();
            assert!(ui
                .zones
                .iter()
                .any(|z| z.act == Act::WSet(1, "bt_fixed_slots", "")));
            for key in ["plate_shape", "plate_tone", "plate_shadow"] {
                assert!(ui
                    .zones
                    .iter()
                    .any(|z| z.act == Act::WSet(1, "_panel", key)));
            }
        }
        write_png(
            &root.join("02-bt-settings-light.png"),
            w as u32,
            h as u32,
            &pixels,
        );
    }
    #[test]
    fn old_empty_values_are_calendar_defaults_but_explicit_choices_stay() {
        use crate::{
            config::Widget,
            widgets::{plate_preset, plate_shadow, plate_shape, plate_tone},
        };
        let new = Widget::new(1, "btbattery");
        let saved: Widget = serde_json::from_str(
            r#"{"id":1,"kind":"btbattery","frame":true,"plateShape":"","plateTone":"","plateShadow":""}"#,
        ).unwrap();
        for w in [new, saved] {
            assert!(w.frame);
            assert_eq!(
                (plate_shape(&w), plate_tone(&w), plate_shadow(&w)),
                ("round", "calendar", "none")
            );
            assert_eq!(plate_preset(&w), Some("tile"));
        }
        let custom: Widget = serde_json::from_str(
            r#"{"id":1,"kind":"btbattery","frame":false,"plateShape":"square","plateTone":"glass","plateShadow":"hard"}"#,
        ).unwrap();
        assert!(!custom.frame);
        assert_eq!(
            (
                plate_shape(&custom),
                plate_tone(&custom),
                plate_shadow(&custom)
            ),
            ("square", "glass", "hard")
        );
        // заготовки открыты и остальным виджетам; вид по умолчанию у них — стекло
        let mut cal = Widget::new(2, "notes");
        assert_eq!(plate_preset(&cal), Some("glass"));
        crate::widgets::set_opt(&mut cal, "plate", "tile");
        assert_eq!((plate_preset(&cal), cal.frame), (Some("tile"), true));
    }

    #[test]
    #[ignore = "opt-in: explicit synthetic XDG dirs and HIKARI_BT_WIDGET_QA output directory"]
    fn native_canvas_bt_body_matches_calendar() {
        use crate::widget_layout::{Layout, Position, Span};
        use crate::{app::State, config::Widget, font::PX, gfx::Canvas};
        let root = std::path::PathBuf::from(std::env::var_os("HIKARI_BT_WIDGET_QA").unwrap());
        for v in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
        ] {
            let path = std::path::PathBuf::from(std::env::var_os(v).unwrap())
                .canonicalize()
                .unwrap();
            assert!(path.starts_with(root.canonicalize().unwrap()));
        }
        let (mut fonts, mut icons) = (crate::font::Fonts::new(), crate::icons::Icons::new(""));
        let compare_scene = |light: bool, persisted: bool| {
            let mut st = fixture_scene(light);
            st.bt = fixture_devices(3);
            let mut bt = if persisted {
                serde_json::from_str::<Widget>(
                    r#"{"id":1,"kind":"btbattery","frame":true,"plateShape":"","plateTone":"","plateShadow":"","btFixedSlots":true}"#,
                ).unwrap()
            } else {
                Widget::new(1, "btbattery")
            };
            bt.bt_fixed_slots = true;
            st.set.widgets = vec![bt, Widget::new(2, "cal")];
            let mut layout = Layout::default();
            layout.apply(
                2,
                "QA",
                Span::new(1, 1),
                Position::Grid {
                    col: 2,
                    row: 1,
                    cols: 10,
                    rows: 5,
                },
            );
            st.set.widget_grid = Some(layout);
            st.widget_frames
                .insert(2, ("QA".into(), R::new(0, 0, 156, 156)));
            st
        };
        {
            let mut tile = |st: &State, id: u32| -> Vec<u32> {
                let mut pixels = vec![0u32; 160 * 160];
                let mut ui = Ui {
                    cv: Canvas::new(&mut pixels, 160, 160),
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
                crate::widgets::draw(&mut ui, st, id, 160, 160);
                drop(ui);
                pixels
            };
            for light in [false, true] {
                for persisted in [false, true] {
                    let st = compare_scene(light, persisted);
                    let bt = tile(&st, 1);
                    let cal = tile(&st, 2);
                    assert_ne!(bt, cal, "different contents");
                    assert_eq!(bt[0], 0);
                    assert_eq!(bt[65 * 160], st.t.bg.premul());
                    assert!(
                        bt.iter().any(|&p| (1..=254).contains(&(p >> 24))),
                        "smooth antialias"
                    );
                    for y in 0..160 {
                        for x in 0..160 {
                            let i = y * 160 + x;
                            assert_eq!(bt[i] >> 24, cal[i] >> 24, "alpha at ({x},{y})");
                            if x < 12 || y < 12 || x >= 144 || y >= 144 {
                                assert_eq!(bt[i], cal[i], "body rim at ({x},{y})");
                            }
                            if x >= 156 || y >= 156 {
                                assert_eq!(bt[i], 0, "no shadow beyond frame");
                            }
                        }
                    }
                }
            }
            let mut st = compare_scene(false, true);
            st.set.widgets[0].plate_shadow = "hard".into();
            assert_ne!(tile(&st, 1)[80 * 160 + 158], 0, "explicit shadow");
            st.set.widgets[0].plate_shadow.clear();
            st.set.widgets[0].plate_shape = "square".into();
            assert_eq!(
                tile(&st, 1)[4 * 160 + 4],
                st.t.bg.premul(),
                "explicit square"
            );
            st.set.widgets[0].plate_shape.clear();
            assert_eq!(tile(&st, 1)[4 * 160 + 4], 0, "calendar corner");
            st.set.widgets[0].plate_shape.clear();
            st.set.widgets[0].plate_tone = "clear".into();
            let clear = tile(&st, 1);
            // Interior not on a slot; the explicit outline is rendered with no fill.
            assert_eq!(clear[15 * 160 + 78], 0);
            st.set.widgets[0].frame = false;
            let no_frame = tile(&st, 1);
            assert_eq!(no_frame[60 * 160], 0);
            assert!(no_frame.iter().any(|&p| p != 0));
            st.bt = BtState::default();
            assert!(tile(&st, 1).iter().all(|&p| p == 0));
        }

        // Same native widget entry points as desktop; only the wallpaper is a fixture.
        let st = compare_scene(false, true);
        let (width, height) = (552, 434);
        let mut pixels = vec![0u32; (width * height) as usize];
        let mut ui = Ui {
            cv: Canvas::new(&mut pixels, width, height),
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
        for (row, wall, ink, title) in [
            (0, C::hex(0xdce3ec), C::hex(0x283244), "Светлые обои"),
            (1, C::hex(0x222836), C::hex(0xe4e8f0), "Тёмные обои"),
        ] {
            let y = 217 * row;
            ui.cv.fill(R::new(0, y, width, 217), wall);
            ui.text_in(PX, R::new(20, y + 7, 230, 25), title, ink);
            ui.text_center(PX, R::new(64, y + 182, 160, 28), "Bluetooth", ink);
            ui.text_center(PX, R::new(326, y + 182, 160, 28), "Календарь 1×1", ink);
            for (id, x) in [(1, 64), (2, 326)] {
                (ui.cv.ox, ui.cv.oy) = (x, y + 34);
                crate::widgets::draw(&mut ui, &st, id, 148, 148);
            }
            (ui.cv.ox, ui.cv.oy) = (0, 0);
        }
        drop(ui);
        write_png(
            &root.join("bluetooth-calendar-native.png"),
            width as u32,
            height as u32,
            &pixels,
        );
    }
}
