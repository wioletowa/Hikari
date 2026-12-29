// Вкладка «экранное время»: календарь, где виден каждый учтённый день, и сам выбранный день — по
// часам и по программам. Считает и хранит screen_time.rs, действия — screen_time_ui.rs.

use crate::app::State;
use crate::barpop::{date_of, month_of, round};
use crate::ctlpanel::{blob, icon_mid};
use crate::font::{px, PX};
use crate::gfx::R;
use crate::motion::{key, CALM};
use crate::screen_time::{View, DAYS};
use crate::screen_time_ui::duration;
use crate::setnew::{caption, card, hint, note, plate, row, Kind, Row, LINE, RAD};
use crate::ui::{Act, Cur, Ui};
use crate::widgets::{days_from_civil, days_in_month};

/// номер дня в истории идёт от 1.03.0000, у календаря — от 1970 года
const EPOCH: i64 = 719_468;
const CELL: i32 = 38;
const CAL_W: i32 = 7 * CELL + 28;
const CAL_H: i32 = 12 + 40 + 26 + 6 * CELL + 12;
const HOUR: u64 = 3_600_000;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let h = &st.screen_time;
    if !h.enabled() {
        return manage(ui, st, b, b.y);
    }
    let today = h.today();
    let day = shown(st);
    let view = h.day_view(day);
    // широкое окно: день рядом с календарём, узкое — под ним
    let wide = b.w >= 600;
    let cal = R::new(b.x, b.y, if wide { CAL_W } else { b.w }, CAL_H);
    calendar(ui, st, cal, today, day);
    let r = if wide {
        R::new(cal.right() + 12, b.y, b.right() - cal.right() - 12, CAL_H)
    } else {
        R::new(b.x, cal.bottom() + 12, b.w, 230)
    };
    one_day(ui, st, r, today, day, &view);
    let y = caption(ui, b.x, r.bottom() + 12, b.w, "программы");
    let y = apps(ui, st, R::new(b.x, y, b.w, b.h), &view);
    let y = caption(ui, b.x, y, b.w, "учёт");
    manage(ui, st, b, y);
}

/// какой день открыт: выбранный, пока он ещё в истории, иначе сегодня
pub(crate) fn shown(st: &State) -> i32 {
    let today = st.screen_time.today();
    st.screen_time.day.filter(|d| (today - DAYS + 1..=today).contains(d)).unwrap_or(today)
}

/// год и месяц дня истории
fn year_month(num: i32) -> (i32, i32) {
    let day = i64::from(num) - EPOCH;
    let year = (1970..).take_while(|y| days_from_civil(*y, 1, 1) <= day).last().unwrap_or(1970);
    (year, date_of(day).1 as i32)
}

/// месяц дня относительно нынешнего: 0 — этот, −1 — прошлый
fn month_from(today: i32, day: i32) -> i32 {
    let n = |d| {
        let (y, m) = year_month(d);
        y * 12 + m
    };
    n(day) - n(today)
}

/// самый ранний месяц, где ещё есть что открыть
pub(crate) fn first_month(st: &State) -> i32 {
    let today = st.screen_time.today();
    month_from(today, today - DAYS + 1)
}

// ── календарь ───────────────────────────────────────────────────────────────

fn calendar(ui: &mut Ui, st: &State, b: R, today: i32, day: i32) {
    let t = ui.t;
    ui.cv.pxbox(b, &crate::gfx::BoxStyle::new(t.surface, crate::theme::CLEAR).radius(RAD));
    let first = first_month(st);
    let month = st.screen_time.month.clamp(first, 0);
    // месяцы лентой, как в календаре бара
    let at = st.pop.note.one(ui, st, key(2, 0), month as f32, month as f32, CALM);
    let grid = R::new(b.x + (b.w - 7 * CELL) / 2, b.y + 52, 7 * CELL, CAL_H - 52);
    // самый занятый день — во всю длину чёрточки
    let max = (today - DAYS + 1..=today).map(|d| st.screen_time.day_total(d)).max().unwrap_or(0).max(1);
    ui.cv.push_clip(b);
    let low = at.floor() as i32;
    for m in [low, low + 1] {
        let off = ((m as f32 - at) * b.w as f32).round() as i32;
        if off.abs() >= b.w || !(first..=0).contains(&m) {
            continue;
        }
        let n = ui.zones.len();
        one_month(ui, st, m, (today, day, max), R::new(b.x + off, b.y, b.w, 52), R::new(grid.x + off, grid.y, grid.w, grid.h));
        // нажимаются дни только того месяца, к которому едем
        if m != month {
            ui.zones.truncate(n);
        }
    }
    ui.cv.pop_clip();
    if month > first {
        round(ui, R::new(b.x + 10, b.y + 8, 40, 40), "left", 22, false, Act::ScreenTimeMonth(-1));
    }
    if month < 0 {
        round(ui, R::new(b.right() - 50, b.y + 8, 40, 40), "right", 22, false, Act::ScreenTimeMonth(1));
    }
}

fn one_month(ui: &mut Ui, st: &State, shift: i32, (today, day, max): (i32, i32, u64), head: R, grid: R) {
    let t = ui.t;
    let (year, mon) = year_month(today);
    let (y, m) = month_of(year, mon, shift);
    let name = format!("{} {y}", crate::i18n::tr_cap(crate::clock::RU_MON_NOM[m as usize - 1]));
    ui.cv.text_center(ui.f, px(17), R::new(head.x + 50, head.y + 8, head.w - 100, 40), &name, t.text_hi);
    for (i, d) in ["пн", "вт", "ср", "чт", "пт", "сб", "вс"].iter().enumerate() {
        ui.text_center(px(14), R::new(grid.x + i as i32 * CELL, grid.y, CELL, 26), d, t.text_dim);
    }
    let first = days_from_civil(y, m, 1);
    let lead = (first + 3).rem_euclid(7);
    for i in 0..i64::from(days_in_month(y, m)) {
        let at = lead + i;
        let c = R::new(grid.x + (at % 7) as i32 * CELL, grid.y + 26 + (at / 7) as i32 * CELL, CELL, CELL);
        let dot = c.inset(1);
        let num = (first + i + EPOCH) as i32;
        let kept = (today - DAYS + 1..=today).contains(&num);
        let on = num == day;
        if on {
            blob(ui, dot, dot.h / 2, t.red);
        } else if kept && ui.hover(c) {
            blob(ui, dot, dot.h / 2, t.dim);
        } else if num == today {
            blob(ui, dot, dot.h / 2, t.border);
        }
        let ink = match (on, kept, at % 7 >= 5) {
            (true, ..) => t.on_accent,
            (_, false, _) => t.text_faint.fade(0.6),
            (_, _, true) => t.text_dim,
            _ => t.text_hi,
        };
        let total = if kept { st.screen_time.day_total(num) } else { 0 };
        // место под чёрточку есть у всех: числа в ряду на одной высоте
        let up = if on && total == 0 { 0 } else { 3 };
        ui.cv.text_center(ui.f, PX, R::new(dot.x, dot.y - up, dot.w, dot.h), &(i + 1).to_string(), ink);
        if total > 0 {
            let w = (18 * total / max).clamp(4, 18) as i32;
            blob(ui, R::new(c.x + (CELL - w) / 2, dot.bottom() - 9, w, 3), 1, ink);
        }
        if kept {
            ui.zone(c, Act::ScreenTimeDay(num), Cur::Pointer);
        }
    }
}

// ── день ────────────────────────────────────────────────────────────────────

fn one_day(ui: &mut Ui, st: &State, b: R, today: i32, day: i32, view: &View) {
    let t = ui.t;
    ui.cv.pxbox(b, &crate::gfx::BoxStyle::new(t.surface, crate::theme::CLEAR).radius(RAD));
    let (d, m, wd) = date_of(i64::from(day) - EPOCH);
    let tr = crate::i18n::tr;
    let when = match today - day {
        0 => tr("сегодня").to_string(),
        1 => tr("вчера").to_string(),
        _ => tr(crate::clock::RU_DAY_FULL[wd]).to_lowercase(),
    };
    let mut head = format!("{d} {}, {when}", tr(crate::clock::RU_MON[m - 1]));
    let mut mins = view.total / 60_000;
    // час: дорожка на 60 минут, заливка — сколько из них
    let area = R::new(b.x + 16, b.y + 96, b.w - 32, b.h - 96 - 38);
    let step = area.w as f32 / 24.0;
    let x = |i: i32| area.x + (i as f32 * step).round() as i32;
    for i in 0..24 {
        let ms: u64 = view.bars.get(i as usize).map_or(0, |a| a.values().sum());
        let col = R::new(x(i), area.y, x(i + 1) - x(i), area.h);
        let c = R::new(col.x + 1, col.y, (col.w - 3).clamp(3, 16), col.h);
        let c = R::new(col.x + (col.w - c.w) / 2, c.y, c.w, c.h);
        let hot = ui.hover(col);
        blob(ui, c, c.w / 2, if hot { t.dim } else { t.border });
        let to = (ms.min(HOUR) as f32 / HOUR as f32).max(0.0);
        let k = st.pop.note.one(ui, st, key(3, i as u32), 0.0, to, CALM);
        let fill = ((c.h as f32 * k).round() as i32).clamp(0, c.h);
        if fill > 0 && ms > 0 {
            // меньше кружка не бывает: иначе столбик не круглый
            let fill = fill.max(c.w);
            blob(ui, R::new(c.x, c.bottom() - fill, c.w, fill), c.w / 2, t.red);
        }
        if hot {
            head = format!("{i:02}:00 – {:02}:00", i + 1);
            mins = ms / 60_000;
        }
        // зона только ради наведения: над столбиком время показывает его час
        ui.zone(col, Act::ScreenTimeDay(day), Cur::Default);
        if i % 6 == 0 {
            ui.text_in(px(14), R::new(c.x, area.bottom() + 8, 44, 20), &format!("{i:02}:00"), t.text_dim);
        }
    }
    ui.cv.text_in(ui.f, PX, R::new(b.x + 16, b.y + 12, b.w - 32, 20), &head, t.text_dim);
    crate::quick::big_time(ui, R::new(b.x + 16, b.y + 32, b.w - 32, 52), mins);
}

/// программы дня: время и доля от самой долгой
fn apps(ui: &mut Ui, st: &State, b: R, view: &View) -> i32 {
    let t = ui.t;
    let Some(max) = view.apps.first().map(|a| a.1.max(1)) else {
        return hint(ui, b, "пока нет данных");
    };
    let name_w = b.w * 9 / 20;
    let (n, mut y) = (view.apps.len(), b.y);
    for (i, &(id, ms)) in view.apps.iter().enumerate() {
        let r = R::new(b.x, y, b.w, LINE + 4);
        plate(ui, r, i == 0, i + 1 == n, t.surface);
        y += LINE + 6;
        let app = st.apps.iter().find(|a| a.id.eq_ignore_ascii_case(id) || a.wm_class.eq_ignore_ascii_case(id));
        let icon = crate::icons::icon_for(&st.apps, id);
        let k = R::new(r.x + 14, r.cy() - 14, 28, 28);
        if ui.ic.has_app(&icon) {
            ui.app_icon(&icon, k.x, k.y, 28, 1.0);
        } else {
            blob(ui, k, 14, t.surface_hi);
            icon_mid(ui, k, "grid", 16, t.text_hi);
        }
        // имена программ — как есть; ярлыка нет — последнее слово из org.kde.kate
        let name = app.map(|a| a.name.as_str()).filter(|s| !s.is_empty()).unwrap_or(id.rsplit('.').next().unwrap_or(id));
        ui.cv.text_in(ui.f, PX, R::new(k.right() + 12, r.y, name_w - 60, r.h), name, t.text);
        let time = duration(ms);
        let bar = R::new(r.x + name_w + 4, r.cy() - 4, r.w - name_w - 4 - 124, 8);
        blob(ui, bar, 4, t.border);
        let w = (bar.w as u64 * ms / max) as i32;
        blob(ui, R::new(bar.x, bar.y, w.clamp(bar.h, bar.w.max(bar.h)), bar.h), 4, if i == 0 { t.red } else { t.text_dim });
        ui.cv.text_right(ui.f, PX, R::new(bar.right(), r.y, r.right() - 16 - bar.right(), r.h), &time, t.text);
    }
    y + 10
}

/// включить учёт и стереть историю
fn manage(ui: &mut Ui, st: &State, b: R, y: i32) {
    let h = &st.screen_time;
    let sub = if h.available { "только на этом устройстве, 31 день" } else { "доступно в niri и umbriel с поддержкой отслеживания простоя" };
    let act = if h.available || h.enabled() { Act::SBool("screen_time_enabled") } else { Act::Block };
    let mut rows = vec![Row { name: "учитывать экранное время", sub, icon: "", kind: Kind::Toggle(h.enabled(), act) }];
    if h.clear_pending {
        let word = |s| crate::i18n::tr_cap(s).to_string();
        rows.push(row("удалить всю историю?", Kind::Pills(vec![
            (word("отмена"), false, true, Act::SCycle("screen_time_cancel_clear")),
            (word("удалить"), true, true, Act::SCycle("screen_time_clear")),
        ])));
    } else if h.has_history() {
        rows.push(row("очистить историю", Kind::Press(Act::SCycle("screen_time_clear"))));
    }
    let y = card(ui, st, b.x, y, b.w, rows);
    let text = if h.consent_revoke_failed {
        "учёт остановлен, но не удалось сохранить отключение"
    } else if h.io_error {
        "не удалось прочитать или сохранить историю"
    } else if !h.enabled() {
        "пока выключено, ничего не учитывается"
    } else {
        "простой и блокировка не учитываются"
    };
    note(ui, b, y, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_are_counted_back_across_the_new_year() {
        let num = |y, m, d| (days_from_civil(y, m, d) + EPOCH) as i32;
        for (a, b, want) in [
            ((2026, 12, 29), (2026, 12, 1), 0),
            ((2026, 12, 29), (2026, 11, 29), -1),
            ((2027, 1, 1), (2026, 12, 31), -1),
            ((2027, 1, 31), (2027, 1, 1), 0),
            ((2027, 3, 1), (2027, 1, 30), -2),
            ((2028, 1, 1), (2027, 12, 2), -1),
        ] {
            assert_eq!(month_from(num(a.0, a.1, a.2), num(b.0, b.1, b.2)), want, "{a:?} {b:?}");
        }
    }
}
