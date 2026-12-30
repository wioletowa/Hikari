// Часы с засечками: те же крупные цифры и короткая дата над ними, что на экране блокировки.

use crate::font::{Face, Kind};
use crate::gfx::{C, R};
use crate::ui::Ui;

/// высота цифр в долях кегля
const TALL: f32 = 0.625;

/// время и дата, самые крупные для этой рамки
pub(crate) fn draw(ui: &mut Ui, r: R, tm: &crate::clock::Tm, with_date: bool, c: C) {
    let time = format!("{}:{:02}", hikari_px::time::hour(tm), tm.min);
    // всё считается от кегля цифр: дата и просвет под ней
    let (line, gap) = if with_date { (0.14, 0.13) } else { (0.0, 0.0) };
    // мерка — самая широкая строка: от минуты к минуте размер не меняется
    let wide = ('0'..='9').max_by_key(|d| crate::lock::clock_w(ui.f, 100, &d.to_string())).unwrap_or('0').to_string();
    let model = format!("{0}{0}:{0}{0}", wide);
    let full = crate::lock::clock_w(ui.f, 100, &model).max(1);
    let size = (r.w as f32 / full as f32 * 100.0).min(r.h as f32 / (TALL + line + gap)) * 0.97;
    let size = (size as i32).clamp(8, 900);
    let k = size as f32;
    let top = r.y as f32 + (r.h as f32 - k * (TALL + line + gap)) / 2.0;
    let cx = r.x + r.w / 2;
    if with_date {
        let face = Face { kind: Kind::Geist, px: ((k * line) as i32).clamp(8, 90) as u16 };
        let day = crate::lock::date(tm);
        let (lo, iw) = ui.f.ink(face, &day).unwrap_or((0, 0));
        let y = top + k * line / 2.0 - ui.f.line(face) as f32 / 2.0;
        ui.text(face, cx - iw / 2 - lo, y.round() as i32, &day, c);
    }
    // строка шрифта выше цифр: ставим по середине самих цифр
    let face = Face { kind: Kind::Num, px: size as u16 };
    let foot = ui.f.ascent(face) as f32;
    let mid = top + k * (line + gap + TALL);
    let cy = mid - foot + ui.f.line(face) as f32 / 2.0;
    crate::lock::clock(ui, cx, cy.round() as i32, size, &time, c);
}
