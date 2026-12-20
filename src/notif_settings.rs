// Живой макет уведомлений: только геометрия, цвета темы и схематичные строки.

use crate::app::State;
use crate::config::Settings;
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::notif::{self, Mode};
use crate::ui::{Act, Cur, Ui};

const PREVIEW_H: i32 = 204;
const MODES_H: i32 = 91;

fn silhouette(ui: &mut Ui, r: R, mode: Mode, ink: C, image: bool) {
    let x = r.x + 8;
    let y = r.y + 6;
    let w = (r.w - 24).max(10);
    ui.cv.fill(R::new(x, y, 7, 7), ink);
    ui.cv.fill(R::new(x + 11, y + 2, w * 3 / 5, 3), ink);
    if mode != Mode::Minimal {
        ui.cv.fill(R::new(x + 1, y + 11, 5, 5), ink.fade(0.84));
        ui.cv.fill(R::new(x + 11, y + 12, w / 2, 3), ink.fade(0.84));
    }
    if mode.full() {
        let tx = x + if image { 19 } else { 0 };
        let tw = (w - if image { 8 } else { 0 }).max(8);
        if image {
            ui.cv.fill(R::new(x, y + 21, 14, 11), ink.fade(0.38));
        }
        let faint = ink.fade(0.65);
        ui.cv.fill(R::new(tx, y + 21, tw, 2), faint);
        ui.cv.fill(R::new(tx, y + 27, tw * 2 / 3, 2), faint);
    }
}

fn inside(s: &Settings, frame: R, w: i32, h: i32) -> R {
    let (dx, dy) = notif::side(&s.notif_pos);
    // Масштаб мини-экрана: 1920×1080, дополнительные поля — чтобы отступ 0 был виден.
    let off_x = 8 + s.num("notif_offset_x") * frame.w / 1920;
    let off_y = 8 + s.num("notif_offset") * frame.h / 1080;
    let lim_x = ((frame.w - w) / 2).max(0);
    let lim_y = (frame.h - h - 8).max(0);
    let x = match dx {
        -1 => frame.x + off_x.min(lim_x),
        1 => frame.right() - w - off_x.min(lim_x),
        _ => frame.x + lim_x,
    };
    let y = if dy > 0 {
        frame.bottom() - h - off_y.min(lim_y)
    } else {
        frame.y + off_y.min(lim_y)
    };
    R::new(x, y, w, h)
}

fn preview(ui: &mut Ui, s: &Settings, r: R, focused: bool) {
    let t = ui.t;
    let paper = t.bg;
    ui.cv.pxbox(r, &BoxStyle::new(paper, t.border));
    let mode = Mode::get(s);
    // Одинаковые серые зоны в шести позициях; в выбранном месте та же
    // зона рисуется в размерах и смещении выбранного режима, а не дублируется.
    let base_w = (r.w / 5).clamp(72, 112);
    let base_h = 26;
    let card_w = match mode {
        Mode::Minimal => base_w * 4 / 5,
        Mode::Sender => base_w,
        Mode::Normal => base_w + 14,
    };
    let card_h = match mode {
        Mode::Minimal => 22,
        Mode::Sender => 31,
        Mode::Normal => 45,
    };
    let selected = inside(s, r, card_w, card_h);
    let ink = t.text_dim.lerp(t.text, 0.30);
    let gray = t.surface.lerp(t.text_faint, 0.18);
    ui.cv.push_clip(R::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2));
    for &pos in &notif::POSITIONS {
        let (dx, dy) = notif::side(pos);
        let x = match dx {
            -1 => r.x + 8,
            1 => r.right() - 8 - base_w,
            _ => r.x + (r.w - base_w) / 2,
        };
        let y = if dy < 0 {
            r.y + 8
        } else {
            r.bottom() - 8 - base_h
        };
        let q = R::new(x, y, base_w, base_h);
        if s.notif_pos != pos {
            ui.cv.pxbox(
                q,
                &BoxStyle::new(gray, if ui.hover(q) { t.text_dim } else { t.border }),
            );
            ui.cv
                .fill(R::new(q.x + 10, q.y + 11, q.w / 2, 3), ink.fade(0.70));
        }
        ui.zone(q, Act::SNotifPos(pos), Cur::Pointer);
    }
    // Лимит показан только как тонкие полоски ёмкости под/над активной карточкой.
    // Это не дубликаты тестовых уведомлений и не элементы ввода.
    let (_, dy) = notif::side(&s.notif_pos);
    for i in 1..s.notif_max.clamp(1, 8) as i32 {
        let y = if dy > 0 {
            selected.y - i * 6
        } else {
            selected.bottom() + i * 6 - 3
        };
        if y > r.y + 2 && y + 2 < r.bottom() - 2 {
            ui.cv.fill(
                R::new(selected.x + 6, y, selected.w - 12, 2),
                t.text_faint.fade(0.64),
            );
        }
    }
    let accent = if focused { t.ember } else { t.red };
    ui.cv.pxbox(
        selected,
        &BoxStyle::new(t.glass_panel().lerp(t.selection, 0.38), accent),
    );
    silhouette(ui, selected, mode, ink, s.notif_images);
    if notif::side(&s.notif_pos).0 == 0 {
        // У центральных карточек акцент снизу, индикатор времени сверху.
        ui.cv.fill(
            R::new(selected.x + 5, selected.bottom() - 3, selected.w - 10, 2),
            accent,
        );
        ui.cv.fill(
            R::new(selected.x + 5, selected.y + 2, selected.w * 2 / 3, 1),
            accent.fade(0.65),
        );
    }
    if let Some(pos) = notif::POSITIONS.into_iter().find(|p| *p == s.notif_pos) {
        // Хитбокс следует за активной карточкой, исходный угол остаётся доступен тоже.
        ui.zone(selected, Act::SNotifPos(pos), Cur::Pointer);
    }
    ui.cv.pop_clip();
}

pub(crate) fn draw(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let half = (b.w - 12) / 2;
    let y = crate::settings::title(ui, b.x, b.y, b.w, "расположение");
    let r = R::new(b.x, y - 2, b.w, PREVIEW_H);
    preview(ui, &st.set, r, st.notif_settings_focus == 1);

    let row = crate::settings::title(ui, b.x, r.bottom() + 10, b.w, "вид уведомлений");
    let gap = 8;
    let w = (b.w - 2 * gap) / 3;
    let actual = Mode::get(&st.set);
    for (i, mode) in Mode::ALL.into_iter().enumerate() {
        let q = R::new(b.x + i as i32 * (w + gap), row - 2, w, MODES_H);
        let sel = mode == actual;
        let hov = ui.hover(q);
        let edge = if sel && st.notif_settings_focus == 2 {
            t.ember
        } else if sel || hov {
            t.red
        } else {
            t.border
        };
        ui.cv.pxbox(
            q,
            &BoxStyle::new(if sel { t.selection } else { t.surface }, edge),
        );
        let ink = t.text_dim.lerp(t.text, 0.35);
        let sk_w = (q.w - 28).clamp(36, 112);
        silhouette(
            ui,
            R::new(q.x + (q.w - sk_w) / 2, q.y + 10, sk_w, 48),
            mode,
            ink,
            false,
        );
        ui.cv
            .fill(R::new(q.x + 10, q.y + 60, q.w - 20, 1), t.border);
        ui.text_center(
            PX,
            R::new(q.x + 2, q.y + 64, q.w - 4, 23),
            mode.label(),
            if sel { t.text_hi } else { t.text },
        );
        ui.zone(q, Act::SNotifMode(mode), Cur::Pointer);
    }

    // Настройки оформления сразу под макетом; общий список сохраняет старые позиции по центру.
    let mut y = row + MODES_H + 7;
    crate::settings::num_btn(
        ui,
        R::new(b.x, y, half, 26),
        "сверху / снизу",
        st.set.num("notif_offset"),
        "notif_offset",
    );
    if notif::side(&st.set.notif_pos).0 != 0 {
        crate::settings::num_btn(
            ui,
            R::new(b.x + half + 12, y, half, 26),
            "от края экрана",
            st.set.num("notif_offset_x"),
            "notif_offset_x",
        );
    }
    y += 30;
    crate::settings::opt_btn(
        ui,
        R::new(b.x, y, half, 26),
        "на экране сразу",
        &st.set.notif_max.to_string(),
        Act::Drop("notif_max"),
    );
    ui.toggle(
        R::new(b.x + half + 12, y, half, 26),
        "картинки в сообщениях",
        "",
        st.set.notif_images,
        Act::SBool("notif_images"),
    );
    y + 34
}

pub(crate) fn key_action(
    s: &Settings,
    focus: u8,
    key: smithay_client_toolkit::seat::keyboard::Keysym,
) -> Option<Act> {
    use smithay_client_toolkit::seat::keyboard::Keysym as K;
    match focus {
        1 => {
            let i = notif::POSITIONS
                .iter()
                .position(|&p| p == s.notif_pos)
                .unwrap_or(2);
            let row = i / 3;
            let col = i % 3;
            let j = match key {
                K::Left => row * 3 + (col + 2) % 3,
                K::Right => row * 3 + (col + 1) % 3,
                K::Up | K::Down => (1 - row) * 3 + col,
                _ => return None,
            };
            Some(Act::SNotifPos(notif::POSITIONS[j]))
        }
        2 => {
            let i = Mode::ALL
                .iter()
                .position(|&m| m == Mode::get(s))
                .unwrap_or(2);
            let j = match key {
                K::Left | K::Up => (i + 2) % 3,
                K::Right | K::Down => (i + 1) % 3,
                _ => return None,
            };
            Some(Act::SNotifMode(Mode::ALL[j]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::State, font::Fonts, gfx::Canvas, wm::Wm};
    use smithay_client_toolkit::seat::keyboard::Keysym as K;

    fn render(st: &State, w: i32, h: i32, paint: impl FnOnce(&mut Ui)) -> (Vec<u32>, Vec<Act>) {
        let mut pixels = vec![st.t.bg.premul(); (w * h) as usize];
        let mut fonts = Fonts::with("Inter");
        let mut icons = crate::icons::Icons::new("hicolor");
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
        paint(&mut ui);
        let actions = ui.zones.into_iter().map(|z| z.act).collect();
        (pixels, actions)
    }

    #[test]
    fn layout_modes_positions_and_keyboard() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.stab = "notif";
        let mut seen = Vec::new();
        for pos in notif::POSITIONS {
            for mode in Mode::ALL {
                st.set.notif_pos = pos.to_string();
                st.set.notif_mode = mode.id().to_string();
                let (pixels, acts) =
                    render(&st, 800, 600, |ui| crate::settings::draw(ui, &st, 800, 600));
                for expected in notif::POSITIONS {
                    assert!(acts.contains(&Act::SNotifPos(expected)), "{pos} {mode:?}");
                }
                for expected in Mode::ALL {
                    assert!(acts.contains(&Act::SNotifMode(expected)), "{pos} {mode:?}");
                }

                assert!(!seen.contains(&pixels), "{pos} {mode:?} unchanged");
                seen.push(pixels);
            }
        }
        st.set.notif_pos = "top-right".into();
        st.set.notif_mode = "minimal".into();
        assert_eq!(
            key_action(&st.set, 1, K::Down),
            Some(Act::SNotifPos("bottom-right"))
        );
        assert_eq!(key_action(&st.set, 1, K::Left), Some(Act::SNotifPos("top")));
        assert_eq!(
            key_action(&st.set, 2, K::Right),
            Some(Act::SNotifMode(Mode::Sender))
        );
    }

    #[test]
    fn images_checkbox_and_label_hit_visible_controls_after_scroll() {
        let mut st = State::new(Settings::default(),Wm::default());
        st.stab = "notif";
        for off in [0, 144] {
            st.sscroll = (off, "notif");
            let (w,h) = (800,600);
            let mut px = vec![0; (w*h) as usize];
            let mut fonts = Fonts::with("Inter");
            let mut icons = crate::icons::Icons::new("hicolor");
            let mut ui = Ui { cv: Canvas::new(&mut px,w,h), f: &mut fonts, ic: &mut icons,
                t: st.t, zones: vec![], ptr: None, down:false, anim:false, blink:false, tr: crate::i18n::tr };
            crate::settings::draw(&mut ui,&st,w,h);
            let r = ui.zones.iter().find(|z| z.act == Act::SBool("notif_images")).unwrap().r;
            for x in [r.x + 8, r.x + 46] {
                assert_eq!(ui.zones.iter().rev().find(|z| z.r.contains(x as f64, r.cy() as f64)).map(|z| &z.act),
                    Some(&Act::SBool("notif_images")));
            }
        }
        let previous = crate::notif::SettingsStamp::from(&st.set);
        let before = st.set.notif_images;
        crate::notif::toggle_images(&mut st.set);
        assert_eq!(st.set.notif_images,!before);
        assert!(previous != crate::notif::SettingsStamp::from(&st.set));
    }

    #[test]
    fn visual_parameters_change_the_native_preview() {
        let mut st = State::new(Settings::default(), Wm::default());
        let rendered = |st: &State| {
            render(st, 570, PREVIEW_H, |ui| {
                preview(ui, &st.set, R::new(0, 0, 570, PREVIEW_H), false)
            })
            .0
        };
        let base = rendered(&st);
        st.set.notif_offset += 72;
        assert_ne!(base, rendered(&st));
        st.set.notif_offset -= 72;
        st.set.notif_offset_x += 98;
        assert_ne!(base, rendered(&st));
        st.set.notif_offset_x -= 98;
        st.set.notif_images = false;
        assert_ne!(base, rendered(&st));
        st.set.notif_images = true;
        st.set.notif_max += 2;
        assert_ne!(base, rendered(&st));
    }

    #[test]
    fn native_capture_fixture() {
        let Some(dir) = std::env::var_os("HIKARI_NOTIF_NATIVE_QA") else {
            return;
        };
        let dir = std::path::Path::new(&dir);
        let mut conf = Settings::default();
        conf.accent = "#77cabe".into();
        conf.lang = "ru".into();
        let mut st = State::new(conf, Wm::default());
        st.stab = "notif";
        for (name, mode) in [
            ("native-notifications-auto.png", Mode::Normal),
            ("native-sender-centered.png", Mode::Sender),
        ] {
            st.set.notif_mode = mode.id().into();
            st.set.notif_pos = if mode.full() { "top" } else { "bottom" }.into();
            let (w, h) = (800, 600);
            let (pixels, _) = render(&st, w, h, |ui| crate::settings::draw(ui, &st, w, h));
            let out = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                let p = pixels[y as usize * w as usize + x as usize];
                image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
            });
            out.save(dir.join(name)).unwrap();
        }
    }
}
