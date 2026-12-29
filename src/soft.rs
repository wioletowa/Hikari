//! Детали парящих панелей: скриншотилка, рисование поверх окон, перевод, буфер обмена, лаунчер.
//! Подложка без рамок, круглые кнопки со значком, подпись капсулой.
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

/// подложка поверх чужой картинки: почти непрозрачная, край держит бледная линия
pub fn float(ui: &mut Ui, r: R, rad: i32) {
    let t = ui.t;
    ui.cv.pxbox(r, &BoxStyle::new(t.panel.alpha(0.97), CLEAR).radius(rad));
    ui.cv.smooth_rect(r, rad as f32, CLEAR, t.text.alpha(0.10), 1.0);
}

/// круглая кнопка во всю r; on — выбрана, live — её можно нажать
pub fn key(ui: &mut Ui, r: R, icon: &str, on: bool, live: bool, act: Act) {
    let t = ui.t;
    let hot = live && ui.hover(r);
    let d = r.w.min(r.h);
    let c = R::new(r.x + (r.w - d) / 2, r.y + (r.h - d) / 2, d, d);
    if on || hot {
        let fill = match (on, hot) {
            (true, true) => t.red.lerp(t.panel, 0.15),
            (true, _) => t.red,
            _ if ui.down => t.dim,
            _ => t.surface_hi,
        };
        blob(ui, c, d / 2, fill);
    }
    let ink = match (live, on) {
        (false, _) => t.text_faint,
        (_, true) => t.on_accent,
        _ if hot => t.text_hi,
        _ => t.text,
    };
    icon_mid(ui, c, icon, (d * 5 / 9).clamp(9, 22), ink);
    if live {
        ui.zone(r, act, Cur::Pointer);
    }
}

/// капсула со словом: выбор из нескольких
pub fn word(ui: &mut Ui, r: R, text: &str, on: bool, live: bool, act: Act) {
    let t = ui.t;
    let hot = live && ui.hover(r);
    if on || hot {
        blob(ui, r, r.h / 2, if on { t.red } else { t.surface_hi });
    }
    let ink = match (live, on) {
        (false, _) => t.text_faint,
        (_, true) => t.on_accent,
        _ => t.text,
    };
    ui.text_center(PX, r, text, ink);
    if live {
        ui.zone(r, act, Cur::Pointer);
    }
}

/// подсказка: капсула цветом наоборот, её не спутать с панелью
pub fn tag(ui: &mut Ui, r: R, text: &str, bad: bool) {
    let t = ui.t;
    blob(ui, r, r.h / 2, if bad { t.alert } else { t.text });
    ui.text_center(PX, r, text, if bad { C(0xffffffff) } else { t.bg.alpha(1.0) });
}

/// шеститочие: за него панель тащат
pub fn grip(ui: &mut Ui, r: R, hot: bool) {
    let c = if hot { ui.t.text_hi } else { ui.t.text_dim };
    for i in 0..6 {
        let (x, y) = (r.x + r.w / 2 - 5 + i % 2 * 6, r.cy() - 8 + i / 2 * 6);
        ui.cv.smooth_dot(x as f32, y as f32, 4.0, c);
    }
}

/// кружок цвета; выбранный — в кольце
pub fn bead(ui: &mut Ui, r: R, c: C, on: bool, hot: bool) {
    let t = ui.t;
    if on || hot {
        let ring = r.inset(-4);
        ui.cv.smooth_rect(ring, ring.w as f32 / 2.0, CLEAR, if on { t.text_hi } else { t.dim }, 2.0);
    }
    blob(ui, r, r.w / 2, c);
    ui.cv.smooth_rect(r, r.w as f32 / 2.0, CLEAR, t.text.alpha(0.22), 1.0);
}

/// поле поиска капсулой: лупа, набранное с выделением, курсор
pub fn search(ui: &mut Ui, r: R, (text, cursor, sel): (&str, usize, Option<std::ops::Range<usize>>), hint: &str, blink: bool, size: u16) {
    let t = ui.t;
    let face = crate::font::px(size);
    let empty = text.is_empty();
    ui.cv.icon_px("search", r.x + 14, r.cy() - 10, 20, if empty { t.text_dim } else { t.text_hi });
    let b = R::new(r.x + 44, r.y, (r.w - 56).max(1), r.h);
    let lh = ui.f.line(face);
    let y = r.cy() - lh / 2;
    ui.cv.push_clip(b);
    let at = |ui: &mut Ui, n: usize| ui.f.width(face, &text[..n]);
    let end = at(ui, cursor);
    let x = b.x - (end - (b.w - 8)).max(0);
    if empty {
        ui.cv.text_in(ui.f, face, R::new(b.x + 6, r.y, b.w - 6, r.h), hint, t.text_dim);
    } else {
        if let Some(sel) = sel {
            let (a, z) = (at(ui, sel.start), at(ui, sel.end));
            blob(ui, R::new(x + a - 2, y - 1, z - a + 4, lh + 2), 6, t.dim);
        }
        // набранное — как есть, без перевода интерфейса
        ui.cv.text(ui.f, face, x, y, text, t.text_hi);
    }
    if blink {
        blob(ui, R::new(x + end, y + 1, 2, lh - 2), 1, t.text_hi);
    }
    ui.cv.pop_clip();
}
