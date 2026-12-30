// Питание: столбик кнопок.
// Стрелки/Tab — выбор, Enter — выполнить, буква — сразу, Esc — закрыть.

use crate::app::{App, State};
use crate::ctlpanel::{blob, icon_mid};
use crate::font::px;
use crate::gfx::R;
use crate::ui::{Act, Cur, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym};

pub const SIZE: (i32, i32) = (286, 2 * PAD + 5 * (ROW + GAP) - GAP + 6);

pub const ACTIONS: &[(&str, &str, &str, &str)] = &[
    ("lock", "заблокировать", "L", "lock"),
    ("moon", "сон", "S", "sleep"),
    ("exit", "выйти", "E", "logout"),
    ("reboot", "перезагрузка", "R", "reboot"),
    ("power", "выключить", "P", "poweroff"),
];

/// поля окошка, строка и её зазор
const PAD: i32 = 16;
const ROW: i32 = 48;
const GAP: i32 = 4;

pub fn draw(ui: &mut Ui, st: &State, w: i32, h: i32) {
    let t = ui.t;
    let fr = R::new(0, 0, w - 6, h - 6);
    ui.frame(fr);
    let rows: Vec<R> = (0..ACTIONS.len() as i32).map(|i| R::new(PAD, PAD + i * (ROW + GAP), fr.w - 2 * PAD, ROW)).collect();
    let line = |ui: &mut Ui, i: usize, over: bool| {
        let (icon, text, key, act) = ACTIONS[i];
        let r = rows[i];
        let ink = match (over, act) {
            (true, _) => t.on_accent,
            (_, "poweroff") => t.alert,
            _ => t.text_hi,
        };
        icon_mid(ui, R::new(r.x + 14, r.y, 24, r.h), icon, 22, ink);
        ui.text_in(px(17), R::new(r.x + 52, r.y, r.w - 92, r.h), text, ink);
        ui.cv.text_right(ui.f, px(14), R::new(r.x, r.y, r.w - 18, r.h), key, if over { t.on_accent.alpha(0.6) } else { t.text_dim });
    };
    for i in 0..rows.len() {
        line(ui, i, false);
        ui.zone(rows[i], Act::PowerDo(i), Cur::Pointer);
    }
    // заливка перетекает к выбранной строке, подпись меняет цвет ровно по её краю
    let spans: Vec<(i32, i32)> = rows.iter().map(|r| (r.y, r.bottom())).collect();
    if let Some((lo, hi)) = crate::glide::band(ui, st, "power", PAD, &spans, Some(st.power_cur)) {
        let b = R::new(PAD, lo, rows[0].w, hi - lo);
        blob(ui, b, 22, t.red);
        ui.cv.push_clip(b);
        for i in 0..rows.len() {
            line(ui, i, true);
        }
        ui.cv.pop_clip();
    }
}

impl App {
    pub fn power_do(&mut self, i: usize) {
        self.close_modal();
        if let Some(a) = ACTIONS.get(i) {
            self.sys_action(a.3);
        }
    }

    /// действие меню питания (и строки ACTIONS)
    pub fn sys_action(&mut self, a: &str) {
        match a {
            "lock" => self.lock_now(),
            "sleep" => {
                self.lock_now();
                App::sh("sleep 0.6; systemctl suspend");
            }
            "logout" => self.st.wm.act(crate::wm::Do::Quit),
            "reboot" => App::spawn(&["systemctl".into(), "reboot".into()]),
            "poweroff" => App::spawn(&["systemctl".into(), "poweroff".into()]),
            _ => {}
        }
    }

    pub fn power_key(&mut self, e: &KeyEvent) {
        let n = ACTIONS.len();
        match e.keysym {
            Keysym::Escape => self.close_modal(),
            Keysym::Down | Keysym::Right | Keysym::Tab => {
                self.st.power_cur = (self.st.power_cur + 1) % n
            }
            Keysym::Up | Keysym::Left | Keysym::ISO_Left_Tab => {
                self.st.power_cur = (self.st.power_cur + n - 1) % n
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                let c = self.st.power_cur;
                self.power_do(c);
            }
            _ => {
                // буква — и в русской раскладке (по месту клавиши), и в AZERTY (по подписи)
                if let Some(c) = crate::keys::latin_letter(e) {
                    if let Some(i) = ACTIONS.iter().position(|a| a.2.starts_with(c)) {
                        self.power_do(i);
                    }
                }
            }
        }
        self.dirty_panels();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_its_row() {
        for light in [false, true] {
            let mut st = State::new(Default::default(), Default::default());
            st.t = crate::theme::Theme::new(0xa8d0ad, 1.0, 1.0, 0.0, 1.0, light);
            st.power_cur = 1;
            let z = crate::barpop::tests::paint_with(&st, SIZE, &format!("power-{light}"), |ui, st| draw(ui, st, SIZE.0, SIZE.1));
            for i in 0..ACTIONS.len() {
                assert!(z.iter().any(|x| x.0 == Act::PowerDo(i) && x.1.h == ROW));
            }
        }
    }
}
