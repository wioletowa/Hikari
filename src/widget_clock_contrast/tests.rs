use super::*;
use crate::{
    app::State,
    config::{Settings, Widget},
    gfx::Canvas,
    icons::Icons,
    ui::Ui,
};
use std::rc::Rc;

#[test]
fn crop_coordinates_use_the_same_integer_cover_as_canvas() {
    let img = Img {
        w: 13,
        h: 11,
        px: (0..143).map(|p| 0xff000000 | p).collect(),
    };
    for (w, h) in [(7, 13), (13, 7), (21, 17), (13, 11)] {
        let k = (w as f32 / 13.).max(h as f32 / 11.);
        let (dw, dh) = ((13. * k).ceil() as i32, (11. * k).ceil() as i32);
        let mut buf = vec![0; (w * h) as usize];
        Canvas::new(&mut buf, w, h).image_fast(&img, R::new((w - dw) / 2, (h - dh) / 2, dw, dh));
        for y in 0..h {
            for x in 0..w {
                let (own, drawn) = (cover_pixel(&img, (w, h), (x, y)).unwrap(), buf[(y * w + x) as usize]);
                // на экране картинка сглажена: точка та же, цвет — с соседними (строка — 13)
                assert!(own.abs_diff(drawn) <= 14, "{own:x} {drawn:x}");
                assert!((w, h) != (13, 11) || own == drawn);
            }
        }
    }
}

#[test]
fn cache_hits_and_wall_mask_and_origin_each_invalidate() {
    let (w, h) = (800, 400);
    let coat = Img {
        w: 16,
        h: 8,
        px: vec![0xffc28ab5; 128],
    };
    let mut px = vec![0; 128];
    px[0] = 0xffc28ab5;
    let mask = Img { w: 16, h: 8, px };
    let ink = C::hex(0xd084b4);
    let plot = R::new(0, 0, 16, 16);
    let cache = Cache::default();
    let calls = Cell::new(0);
    let points = || {
        calls.set(calls.get() + 1);
        (0..5).map(|i| (0, 10 + i, 10)).collect()
    };
    let palette = [0xffebe4e6, 0xff292429, 0xff9a9397, 0xff595259];
    for (stamp, subject, x, expect) in [
        (1, None, 0, 1),
        (1, None, 0, 1),
        (2, None, 0, 2),
        (2, Some((&mask, 0)), 0, 3),
        (2, Some((&mask, 0)), 0, 3),
        (2, Some((&mask, 1)), 0, 4),
        (2, Some((&mask, 1)), 64, 5),
    ] {
        let src = Source::new(
            &coat,
            subject,
            (w, h),
            (x, 0),
            stamp,
            0xff000000,
            palette,
            &cache,
        );
        let pick = src.digits(ink, plot, [12, 34], 4, points);
        if subject.is_some() && x == 0 {
            assert_eq!(
                pick, ink,
                "The fully hidden digit cannot trigger a new fill"
            );
        }
        assert_eq!(calls.get(), expect);
    }
}

#[test]
fn every_visible_digit_matters_and_white_is_not_required() {
    let mut s = Groups::default();
    let base = C::hex(0x438ae3);
    for group in &mut s.0[..3] {
        *group = vec![lum(0xff171937); 90];
    }
    s.0[3] = vec![lum(0xff4182d7); 6];
    let x = choose(
        base,
        &s,
        [0xffeee6ed, 0xff282230, 0xffa19da7, 0xff4a4352],
        false,
        None,
    );
    assert_ne!(base, x);
    assert_ne!(x.0, 0xffffffff);
    assert!(score(x, &s, 3.).worst > score(base, &s, 3.).worst);
}

const SCREEN: (i32, i32) = (720, 412);
const CLOCK: (i32, i32) = (640, 254);
const AT: (i32, i32) = (40, 48);
fn canvas<T>(
    px: &mut [u32],
    w: i32,
    h: i32,
    t: crate::theme::Theme,
    f: impl FnOnce(&mut Ui) -> T,
) -> T {
    let mut fonts = Fonts::new();
    let mut icons = Icons::new("hicolor");
    let mut ui = Ui {
        cv: Canvas::new(px, w, h),
        f: &mut fonts,
        ic: &mut icons,
        t,
        zones: vec![],
        ptr: None,
        down: false,
        anim: false,
        blink: false,
        tr: crate::i18n::tr,
    };
    f(&mut ui)
}

fn stage(kind: &str, rgb: &str, colors: (u32, u32), silhouette: bool) -> State {
    let mut set = Settings::default();
    let mut w = Widget::new(123, kind);
    w.style = "monoblock".into();
    w.color = rgb.into();
    w.date = Some(true);
    w.contrast = Some(true);
    set.widgets = vec![w];
    set.widgets_shown = true;
    let mut st = State::with_sys(set, Default::default(), Default::default());
    let (w, h) = SCREEN;
    let (mut wall, mut mask) = (Vec::new(), Vec::new());
    for y in 0..h {
        for x in 0..w {
            let wave = ((x as f32 / 116. + y as f32 / 83.).sin() * 0.16 + 0.63).clamp(0., 1.);
            let px = C::hex(colors.0).lerp(C::hex(colors.1), wave).0;
            let ellipse = |cx: i32, cy: i32, rx: i32, ry: i32| {
                ((x - cx) as f32 / rx as f32).powi(2) + ((y - cy) as f32 / ry as f32).powi(2) < 1.
            };
            let head = ellipse(485, 225, 47, 51);
            let spine = ellipse(490, 385, 132, 116);
            let wing = ellipse(445, 290, 100, 35) && x - y / 3 > 290;
            let layer = if head || spine {
                C::hex(0x29304d).0
            } else if wing {
                C::hex(0x355481).0
            } else {
                0
            };
            mask.push(if silhouette { layer } else { 0 });
            wall.push(if !silhouette && layer != 0 {
                C(px).lerp(C(layer), 0.17).0
            } else {
                px
            });
        }
    }
    st.wall = Some(Rc::new(Img { w, h, px: wall }));
    st.wall_stamp = 1;
    if silhouette {
        st.cut.data = Some(Rc::new(crate::cutout::Cut {
            w,
            h,
            mask: mask.iter().map(|p| (p >> 24) as u8).collect(),
            depth: Vec::new(),
            bad: None,
        }));
        st.wallobj.img = Some(Rc::new(Img { w, h, px: mask }));
    }
    st
}

fn paint(st: &State, behind: bool, use_fix: bool) -> Vec<u32> {
    let (w, h) = CLOCK;
    let mut buf = vec![0; (w * h) as usize];
    let cache = Cache::default();
    let pick = use_fix
        .then(|| Source::for_widget(st, &st.set.widgets[0], SCREEN, AT, behind, &cache))
        .flatten();
    canvas(&mut buf, w, h, st.t, |ui| {
        if behind {
            crate::wallclock::draw_with_clock_contrast(ui, st, w, h, pick.as_ref());
        } else {
            crate::widgets::draw_with_clock_contrast(ui, st, 123, w, h, pick.as_ref());
        }
    });
    buf
}

fn packed(buf: &[u32]) -> u32 {
    let mut counts = std::collections::BTreeMap::new();
    for &p in buf.iter().filter(|p| **p >> 24 == 255) {
        *counts.entry(p).or_insert(0usize) += 1;
    }
    counts.into_iter().max_by_key(|(_, n)| *n).unwrap().0
}

fn match_coverage(st: &State, before: &[u32], after: &[u32]) -> (f32, f32, u32, u32) {
    let w = CLOCK.0 as usize;
    let c0 = packed(before);
    let c1 = packed(after);
    let wall = st.wall.as_ref().unwrap();
    let mask = st.wallobj.img.as_deref();
    let mut hit = (0, 0, 0);
    for (i, &p) in before.iter().enumerate() {
        assert_eq!(
            before[i] >> 24,
            after[i] >> 24,
            "glyph shape/coverage changed at {i}"
        );
        if p != c0 || after[i] != c1 {
            continue;
        }
        let (x, y) = (i % w + AT.0 as usize, i / w + AT.1 as usize);
        let j = y * SCREEN.0 as usize + x;
        if mask.is_some_and(|m| m.px[j] >> 24 >= 160) {
            continue;
        }
        let l = lum(wall.px[j]);
        let ratio = |c| {
            let v = lum(c);
            (v.max(l) + 0.05) / (v.min(l) + 0.05)
        };
        hit.0 += usize::from(ratio(c0) >= 3.);
        hit.1 += usize::from(ratio(c1) >= 3.);
        hit.2 += 1;
    }
    assert!(hit.2 > 1500);
    (
        hit.0 as f32 / hit.2 as f32,
        hit.1 as f32 / hit.2 as f32,
        c0,
        c1,
    )
}

#[test]
fn both_desktop_paint_paths_change_only_color_in_the_failing_cases() {
    for (behind, raw, colors) in [
        (false, "#DF78A9", (0xe18ab1, 0xed9bbf)),
        (true, "#3968C2", (0x234f97, 0x335ca6)),
    ] {
        let mut st = stage(
            if behind { "wallclock" } else { "clock" },
            raw,
            colors,
            behind,
        );
        let before = paint(&st, behind, false);
        let after = paint(&st, behind, true);
        let (l, r, c0, c1) = match_coverage(&st, &before, &after);
        println!(
            "{raw} behind={behind} coverage {l:.3} -> {r:.3}; #{:06x} -> #{:06x}",
            c0 & 0xffffff,
            c1 & 0xffffff
        );
        assert!(l < 0.25 && r > 0.85);
        let (base, tinted) = (to_lab(c0), to_lab(c1));
        assert!((base[1].atan2(base[2]) - tinted[1].atan2(tinted[2])).abs() < 0.045);
        assert_eq!(st.set.widgets[0].color, raw);
        st.set.widgets[0].color = "wall".into();
        st.widget_tint.insert(123, C(c0));
        assert_eq!(paint(&st, behind, true), after);
        st.set.widgets[0].contrast = Some(false);
        assert_eq!(paint(&st, behind, true), before);
        assert_eq!(st.set.widgets[0].color, "wall");
    }
}

#[test]
fn gold_on_dark_does_not_change_large_ink() {
    let st = stage("clock", "#F7CD6A", (0x20172e, 0x282548), false);
    assert_eq!(packed(&paint(&st, false, true)), 0xfff7cd6a);
}

#[test]
#[ignore = "opt-in: synthetic native Canvas comparisons; no session required"]
fn export_color_comparisons() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("HIKARI_TEST_CLOCK_PNG").expect("output directory"),
    );
    for (behind, file, name, raw, colors) in [
        (
            true,
            "contrast-blue.png",
            "Синий моноблок за объектом",
            "#3968C2",
            (0x234f97, 0x335ca6),
        ),
        (
            false,
            "contrast-pink.png",
            "Розовый моноблок над обоями",
            "#DF78A9",
            (0xe18ab1, 0xed9bbf),
        ),
    ] {
        let st = stage(
            if behind { "wallclock" } else { "clock" },
            raw,
            colors,
            behind,
        );
        let before = paint(&st, behind, false);
        let after = paint(&st, behind, true);
        let (a, b, c0, c1) = match_coverage(&st, &before, &after);
        let (w, h) = SCREEN;
        let width = (2 * w + 42) as usize;
        let height = (h + 99) as usize;
        let mut image = vec![0xff17171c; width * height];
        for (frame, x0) in [(&before, 14), (&after, w + 28)] {
            let wall = st.wall.as_ref().unwrap();
            let subject = st.wallobj.img.as_deref();
            for y in 0..h {
                for x in 0..w {
                    let j = (y * w + x) as usize;
                    let mut t = wall.px[j];
                    let (dx, dy) = (x - AT.0, y - AT.1);
                    if dx >= 0 && dy >= 0 && dx < CLOCK.0 && dy < CLOCK.1 {
                        t = over(t, frame[(dy * CLOCK.0 + dx) as usize]);
                    }
                    if let Some(subject) = subject {
                        t = over(t, subject.px[j]);
                    }
                    image[(y as usize + 58) * width + (x + x0) as usize] = t;
                }
            }
        }
        canvas(&mut image, width as i32, height as i32, st.t, |ui| {
            ui.text(crate::font::px(19), 14, 11, name, C::hex(0xeee9ee));
            ui.text(
                crate::font::px(14),
                14,
                37,
                &format!(
                    "До   #{:06X} · {:.0}% достаточно контрастных штрихов",
                    c0 & 0xffffff,
                    a * 100.
                ),
                C::hex(0xc8bcc5),
            );
            ui.text(
                crate::font::px(14),
                w + 28,
                37,
                &format!(
                    "После   #{:06X} · {:.0}% достаточно контрастных штрихов",
                    c1 & 0xffffff,
                    b * 100.
                ),
                C::hex(0xc8bcc5),
            );
            ui.text(
                crate::font::px(14),
                14,
                h + 70,
                "Тестовые обои · одна и та же геометрия, без тени и обводки",
                C::hex(0xc8bcc5),
            );
        });
        let rgb: Vec<_> = image
            .into_iter()
            .flat_map(|p| {
                let [_, r, g, b] = p.to_be_bytes();
                [r, g, b]
            })
            .collect();
        let image = image::RgbImage::from_raw(width as u32, height as u32, rgb).unwrap();
        image.save(dir.join(file)).unwrap();
    }
}
