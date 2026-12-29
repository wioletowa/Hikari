// Вкладка «уведомления» нового окна: место на мини-экране, вид, когда приходят, сколько висят и история.
// Настоящую карточку на настоящем месте показывает сам шелл (notif.rs), пока вкладка открыта.

use crate::app::State;
use crate::config::Settings;
use crate::ctlpanel::blob;
use crate::font::PX;
use crate::gfx::{C, R};
use crate::motion::{key, CALM};
use crate::notif::{self, Mode};
use crate::setnew::{caption, card, flag, plate, row, wallpaper, Kind};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

/// карточка на мини-экране, у которого ширина 420
fn dims(mode: Mode) -> (i32, i32) {
    match mode {
        Mode::Sender => (94, 30),
        Mode::Normal => (112, 48),
    }
}

/// схема карточки: аватар, строки и картинка — сколько их в этом виде
pub(crate) fn sketch(ui: &mut Ui, r: R, mode: Mode, image: bool, ink: C) {
    let pad = r.h.min(24) / 4 + 1;
    let head = if mode.full() { r.h * 5 / 9 } else { r.h };
    // по дороге к другому виду карточка бывает выше своего размера
    let d = (head - 2 * pad).min(18);
    blob(ui, R::new(r.x + pad, r.y + (head - d) / 2, d, d), d / 2, ink);
    let x = r.x + 2 * pad + d;
    let w = r.right() - pad - x;
    let mid = r.y + head / 2;
    blob(ui, R::new(x, mid - 6, w * 3 / 5, 4), 2, ink);
    blob(ui, R::new(x, mid + 2, w * 2 / 5, 4), 2, ink.fade(0.55));
    if mode.full() {
        let (y, h) = (r.y + head, r.h - head - pad);
        let from = if image { h * 4 / 3 + pad } else { 0 };
        if image {
            blob(ui, R::new(r.x + pad, y, h * 4 / 3, h), 4, ink.fade(0.45));
        }
        let (x, w) = (r.x + pad + from, r.w - 2 * pad - from);
        blob(ui, R::new(x, y + 2, w, 3), 1, ink.fade(0.55));
        blob(ui, R::new(x, y + 8, w * 2 / 3, 3), 1, ink.fade(0.55));
    }
}

/// где карточка w×h стоит на мини-экране p; отступы — в его масштабе
fn spot(s: &Settings, pos: &str, p: R, (w, h): (i32, i32)) -> R {
    let (dx, dy) = notif::side(pos);
    // поле, чтобы и нулевой отступ не прилипал к скруглению
    let off = |key: &str, screen: i32, len: i32, room: i32| (10 + s.num(key) * len / screen).min(room.max(0));
    let mid = (p.w - w) / 2;
    let x = match dx {
        -1 => p.x + off("notif_offset_x", 1920, p.w, mid),
        1 => p.right() - w - off("notif_offset_x", 1920, p.w, mid),
        _ => p.x + mid,
    };
    let y = off("notif_offset", 1080, p.h, p.h - h - 10);
    R::new(x, if dy > 0 { p.bottom() - h - y } else { p.y + y }, w, h)
}

/// Мини-экран с обоями: щелчок ставит уведомления в эту шестую часть; возвращает низ
fn place(ui: &mut Ui, st: &State, b: R) -> i32 {
    let (t, s) = (ui.t, &st.set);
    let w = (b.w - 32).min(420);
    let h = w * 9 / 16;
    let c = R::new(b.x, b.y, b.w, h + 60);
    plate(ui, c, true, true, t.surface);
    let p = R::new(c.x + (c.w - w) / 2, c.y + 16, w, h);
    if st.notif_settings_focus == 1 {
        // место выбирают стрелками
        ui.cv.smooth_rect(p.inset(-4), 20.0, CLEAR, t.red, 2.0);
    }
    crate::barpop::picture(ui, p, 16, |ui| {
        wallpaper(ui, st, p);
        ui.cv.fill(p, t.bg.alpha(0.35));
    });
    let mode = Mode::get(s);
    let small = |(cw, ch): (i32, i32)| (cw * w / 420, ch * w / 420);
    let size = small(dims(mode));
    for (i, pos) in notif::POSITIONS.into_iter().enumerate() {
        let (col, line) = (i as i32 % 3, i as i32 / 3);
        let cell = R::new(p.x + col * p.w / 3, p.y + line * p.h / 2, p.w / 3, p.h / 2);
        if s.notif_pos != pos {
            let k = if ui.hover(cell) { 0.55 } else { 0.25 };
            let q = spot(s, pos, p, small((78, 20)));
            ui.cv.smooth_rect(q, q.h as f32 / 2.0, t.surface.alpha(k), t.text.alpha(k), 1.0);
        }
        ui.zone(cell, Act::SNotifPos(pos), Cur::Pointer);
    }
    // едет к новому месту и меняет размер, а не перескакивает
    let to = spot(s, &s.notif_pos, p, size);
    // в долях мини-экрана: сжали окно — карточка остаётся на месте
    let k = 420.0 / w as f32;
    let goal = [to.x - p.x, to.y - p.y, to.w, to.h].map(|v| v as f32 * k);
    let at = st.pop.note.rect(ui, st, key(1, 0), goal, goal, CALM).map(|v| (v / k).round() as i32);
    let r = R::new(p.x + at[0], p.y + at[1], at[2], at[3]);
    ui.cv.push_clip(p);
    // сколько ещё поместится на экране сразу
    let low = notif::side(&s.notif_pos).1 > 0;
    for i in 1..s.notif_max.clamp(1, 8) as i32 {
        let y = if low { r.y - i * 7 } else { r.bottom() + i * 7 - 3 };
        if y > p.y + 4 && y + 3 < p.bottom() - 4 {
            blob(ui, R::new(r.x + 10, y, r.w - 20, 3), 1, t.surface.alpha(0.8));
        }
    }
    blob(ui, r, (r.h / 2).min(14), t.surface.alpha(1.0));
    sketch(ui, r, mode, s.notif_images, t.text_hi);
    ui.cv.pop_clip();
    let name = crate::widgets::name_of(notif::POS, &s.notif_pos);
    ui.text_center(PX, R::new(c.x, p.bottom() + 10, c.w, 24), name, t.text_dim);
    c.bottom() + 12
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = place(ui, st, b);

    let mut rows = vec![row("сверху / снизу", Kind::Step(s.num("notif_offset").to_string(), "notif_offset"))];
    // по центру сбоку отступать не от чего
    if notif::side(&s.notif_pos).0 != 0 {
        rows.push(row("от края экрана", Kind::Step(s.num("notif_offset_x").to_string(), "notif_offset_x")));
    }
    let y = card(ui, st, b.x, y, b.w, rows);

    let now = Mode::get(s);
    let looks = Mode::ALL.map(|m| (m.id(), m.label(), m == now, Act::SNotifMode(m)));
    let y = card(ui, st, b.x, y, b.w, vec![
        row("вид уведомлений", Kind::Pics("notif_mode", looks.into())),
        flag("картинки в сообщениях", s.notif_images, "notif_images"),
        row("на экране сразу", Kind::Pick(s.notif_max.to_string(), Act::Drop("notif_max"))),
    ]);

    let y = caption(ui, b.x, y, b.w, "когда показывать");
    let y = card(ui, st, b.x, y, b.w, vec![
        flag("не беспокоить", s.dnd, "dnd"),
        flag("тихо при демонстрации", s.cast_dnd, "cast_dnd"),
    ]);

    let y = caption(ui, b.x, y, b.w, "сколько висят");
    let y = card(ui, st, b.x, y, b.w, vec![
        row(
            "время на экране",
            Kind::Slider(
                (s.notif_timeout as f32 - 2.0) / 28.0,
                crate::tf!("{} с", "{} s", s.notif_timeout),
                Act::SSlider("notif_timeout", 2.0, 30.0, 14),
            ),
        ),
        flag("пауза под курсором", s.notif_hover_pause, "notif_hover_pause"),
        flag("срочные — до закрытия", s.notif_critical_stay, "notif_critical_stay"),
    ]);

    let y = caption(ui, b.x, y, b.w, "история уведомлений");
    let y = card(ui, st, b.x, y, b.w, vec![
        row("в истории", Kind::Pick(s.notif_history.to_string(), Act::Drop("notif_history"))),
    ]);
    if !s.notif_history_only.is_empty() {
        let y = caption(ui, b.x, y, b.w, "только в истории");
        let again = crate::i18n::tr_cap("снова показывать");
        let rows = s
            .notif_history_only
            .iter()
            .map(|(id, name)| row(name, Kind::Pills(vec![(again.to_string(), false, true, Act::NotifMuteApp(id.clone()))])))
            .collect();
        card(ui, st, b.x, y, b.w, rows);
    }
}

/// стрелки: место и вид, если фокус на них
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
            if !matches!(key, K::Left | K::Up | K::Right | K::Down) {
                return None;
            }
            Mode::ALL.into_iter().find(|&m| m != Mode::get(s)).map(Act::SNotifMode)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_stays_on_the_little_screen_at_any_offset() {
        let mut s = Settings::default();
        let p = R::new(100, 50, 420, 236);
        for (x, y) in [(0, 0), (120, 60), (800, 400)] {
            (s.notif_offset_x, s.notif_offset) = (x, y);
            for pos in notif::POSITIONS {
                for mode in Mode::ALL {
                    let r = spot(&s, pos, p, dims(mode));
                    assert_eq!(r.inter(&p), r, "{pos} {mode:?} {x} {y}");
                    let (dx, dy) = notif::side(pos);
                    assert!(dx <= 0 || r.x >= p.x + (p.w - r.w) / 2);
                    assert_eq!(dy > 0 && y == 0, r.cy() > p.cy() && y == 0);
                }
            }
        }
    }
}
