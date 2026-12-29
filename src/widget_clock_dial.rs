//! Часы «циферблат»: 60 рисок по краю скруглённого квадрата с тающим следом секунды,
//! в середине — цифры или стрелки (щелчок по виджету меняет).

use crate::clock::local_now;
use crate::config::Widget;
use crate::gfx::{C, R};
use crate::ui::Ui;

/// шаг кадров: след секунды идёт плавно
const STEP_MS: u64 = 40;
/// самая бледная риска — та, до которой секунда ещё не дошла
const FAINT: f32 = 0.14;

/// у каких виджетов на экране идёт след секунды
pub fn frames(st: &crate::app::State) -> Option<(u64, Vec<u32>)> {
    if !st.set.widgets_shown {
        return None;
    }
    let ids: Vec<u32> = st
        .set
        .widgets
        .iter()
        .filter(|w| w.on && matches!(w.kind.as_str(), "clock" | "wallclock") && crate::widgets::clock_style_of(w) == "dial")
        .map(|w| w.id)
        .collect();
    (!ids.is_empty()).then_some((STEP_MS, ids))
}

/// секунда с долями
fn second() -> f32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (t.as_secs() % 60) as f32 + t.subsec_millis() as f32 / 1000.0
}

/// насколько видна риска n, когда секунда в точке sec
fn fade(n: usize, sec: f32) -> f32 {
    let age = (sec - n as f32).rem_euclid(60.0);
    // следующая риска разгорается, пока секунда до неё идёт
    if age > 59.0 {
        return FAINT + (1.0 - FAINT) * (age - 59.0);
    }
    1.0 - (1.0 - FAINT) * age / 59.0
}

/// точка скруглённого прямоугольника (полуоси a×b, радиус q) на луче из середины
fn edge((dx, dy): (f32, f32), a: f32, b: f32, q: f32) -> f32 {
    let (mut lo, mut hi) = (0.0, a.hypot(b));
    for _ in 0..16 {
        let m = (lo + hi) / 2.0;
        let (x, y) = ((dx * m).abs() - (a - q), (dy * m).abs() - (b - q));
        let out = x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) > q;
        if out {
            hi = m;
        } else {
            lo = m;
        }
    }
    lo
}

fn turn(deg: f32) -> (f32, f32) {
    let a = deg.to_radians();
    (a.sin(), -a.cos())
}

pub fn draw(ui: &mut Ui, w: &Widget, r: R, c: C) {
    let tm = local_now();
    let sec = second();
    let s = r.w.min(r.h) as f32;
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let inset = s * 0.05;
    let (a, b) = (r.w as f32 / 2.0 - inset, r.h as f32 / 2.0 - inset);
    let q = (s * 0.1).min(a).min(b);
    for n in 0..60 {
        let d = turn(n as f32 * 6.0);
        let out = edge(d, a, b, q);
        let (len, thick) = if n % 5 == 0 { (s * 0.056, s * 0.019) } else { (s * 0.034, s * 0.011) };
        let thick = thick.max(1.0);
        let at = |k: f32| (cx + d.0 * k, cy + d.1 * k);
        crate::smooth::line(ui, at(out - thick / 2.0), at(out - len), thick, c.fade(fade(n, sec)));
    }
    let hour = hikari_px::time::hour(&tm);
    if w.clock_hands {
        let hand = |ui: &mut Ui, deg: f32, len: f32, thick: f32| {
            let d = turn(deg);
            crate::smooth::line(ui, (cx, cy), (cx + d.0 * len, cy + d.1 * len), thick.max(1.5), c);
        };
        hand(ui, ((hour % 12) as f32 + tm.min as f32 / 60.0) * 30.0, s * 0.29, s * 0.062);
        hand(ui, (tm.min as f32 + sec / 60.0) * 6.0, s * 0.37, s * 0.036);
        return;
    }
    // жирные цифры — те же, что у StandBy; рамка с запасом на их собственные поля
    let (dw, dh) = ((s * 0.72) as i32, (s * 0.24) as i32);
    let at = R::new((cx - dw as f32 / 2.0).round() as i32, (cy - dh as f32 / 2.0).round() as i32, dw, dh);
    crate::widget_clock_bold::draw_standby(ui, at, [hour, tm.min], None, c);
}

impl crate::app::App {
    /// true — щелчок по циферблату: цифры и стрелки меняются местами
    pub(crate) fn clock_click(&mut self, a: &crate::ui::Act, button: u32) -> bool {
        let crate::ui::Act::ClockFace(id) = *a else { return false };
        if button == crate::click::RMB {
            self.open_widget_menu(id);
        } else if let Some(w) = self.st.set.widgets.iter_mut().find(|w| w.id == id) {
            w.clock_hands = !w.clock_hands;
            self.save_settings_if_changed();
            self.dirty(&crate::app::SKind::Widget(id));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks() {
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        let (w, h) = (1000, 280);
        for (light, name) in [(false, "dark"), (true, "light")] {
            let mut st = crate::app::State::new(crate::config::Settings::default(), crate::wm::Wm::default());
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            let mut px = vec![0u32; (w * h) as usize];
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut px, w, h), f: &mut f, ic: &mut icons, t: st.t,
                zones: vec![], ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            let back = if light { C(0xff9fb4c8) } else { C(0xff3a5060) };
            ui.cv.fill(R::new(0, 0, w, h), back);
            for (x, side, hands) in [(10, 260, false), (290, 260, true), (570, 160, false), (750, 160, true), (930, 64, false)] {
                let mut clock = Widget::new(1, "clock");
                (clock.style, clock.clock_hands) = ("dial".into(), hands);
                let r = R::new(x, 10, side, side);
                crate::widgets::panel(&mut ui, &clock, r);
                let ink = ui.t.text_hi;
                draw(&mut ui, &clock, r, ink);
            }
            drop(ui);
            let rgb = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(format!("{dir}/dial-{name}.png")).unwrap();
        }
    }

    #[test]
    fn trail_is_darkest_at_the_second_and_rises_smoothly_ahead_of_it() {
        assert_eq!(fade(10, 10.0), 1.0);
        assert!(fade(9, 10.0) > fade(5, 10.0));
        assert!((fade(11, 10.0) - FAINT).abs() < 0.01);
        assert!(fade(11, 10.5) > 0.5 && fade(11, 10.999) > 0.99);
    }
}
