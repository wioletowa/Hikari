//! Пружины для интерфейса: значение едет к цели, которая может смениться на ходу, и скорость при этом
//! не обрывается. Ключ — кто едет; держит их тот, чей это экран (редактор виджетов, папка).
use crate::app::State;
use crate::ui::Ui;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

/// жёсткость и затухание: меньше 1 — с перелётом
#[derive(Clone, Copy)]
pub struct Feel(pub f32, pub f32);

/// спокойно, без перелёта: переезд, сетка, размер
pub const CALM: Feel = Feel(17.0, 1.0);
/// быстро и ровно: наведение, проявление
pub const QUICK: Feel = Feel(30.0, 1.0);
/// живо, с небольшим перелётом: подняли, поставили, появилось
pub const LIVELY: Feel = Feel(21.0, 0.62);

struct Item {
    at: [f32; 4],
    speed: [f32; 4],
    seen: Instant,
}

#[derive(Default)]
pub struct Motion(RefCell<HashMap<u64, Item>>);

/// ключ: часть интерфейса и номер в ней
pub const fn key(part: u32, id: u32) -> u64 {
    (part as u64) << 32 | id as u64
}

/// шаг пружины: коротким тактом, чтобы жёсткая не разлетелась на редком кадре
fn step(at: &mut f32, speed: &mut f32, to: f32, Feel(w, z): Feel, dt: f32, eps: f32) {
    let n = (dt / 0.004).ceil().max(1.0);
    let h = dt / n;
    for _ in 0..n as i32 {
        *speed += (w * w * (to - *at) - 2.0 * z * w * *speed) * h;
        *at += *speed * h;
    }
    if (to - *at).abs() < eps && speed.abs() < eps * w {
        (*at, *speed) = (to, 0.0);
    }
}

impl Motion {
    fn go(&self, ui: &mut Ui, st: &State, key: u64, from: [f32; 4], to: [f32; 4], feel: Feel, eps: f32) -> [f32; 4] {
        if !st.animations() {
            self.put(key, to);
            return to;
        }
        let mut all = self.0.borrow_mut();
        let m = all.entry(key).or_insert_with(|| Item { at: from, speed: [0.0; 4], seen: Instant::now() });
        // стояло — прошлый кадр был давно: трогается с одного кадра, не прыжком
        let past = m.seen.elapsed().as_secs_f32();
        let dt = if past > 0.05 { 0.016 } else { past } / st.set.anim_speed.max(0.1) / crate::debug::slow();
        for i in 0..4 {
            step(&mut m.at[i], &mut m.speed[i], to[i], feel, dt, eps);
        }
        m.seen = Instant::now();
        ui.anim |= m.at != to;
        m.at
    }

    /// рамка в пикселях; from — откуда появляется, если её ещё не было
    pub fn rect(&self, ui: &mut Ui, st: &State, key: u64, from: [f32; 4], to: [f32; 4], feel: Feel) -> [f32; 4] {
        self.go(ui, st, key, from, to, feel, 0.2)
    }

    /// доля, масштаб, прозрачность
    pub fn one(&self, ui: &mut Ui, st: &State, key: u64, from: f32, to: f32, feel: Feel) -> f32 {
        self.go(ui, st, key, [from; 4], [to; 4], feel, 0.003)[0]
    }

    pub fn has(&self, key: u64) -> bool {
        self.0.borrow().contains_key(&key)
    }

    /// поставить сразу: ведут рукой
    pub fn put(&self, key: u64, at: [f32; 4]) {
        self.0.borrow_mut().insert(key, Item { at, speed: [0.0; 4], seen: Instant::now() });
    }

    pub fn get(&self, key: u64) -> Option<[f32; 4]> {
        self.0.borrow().get(&key).map(|m| m.at)
    }

    pub fn forget(&self, key: u64) {
        self.0.borrow_mut().remove(&key);
    }
}

/// быстрое начало и мягкая остановка
pub fn out(k: f32) -> f32 {
    1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(4)
}

/// доля появления i-го в ряду: каждый следующий чуть позже
pub fn turn(secs: f32, i: usize) -> f32 {
    out((secs - i.min(12) as f32 * 0.028) / 0.34)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_whatever_the_frame_rate_and_only_lively_overshoots() {
        for (feel, jumps) in [(CALM, false), (QUICK, false), (LIVELY, true)] {
            for dt in [0.004, 0.016, 0.05] {
                let (mut at, mut speed, mut top, mut n) = (0.0, 0.0, 0.0f32, 0);
                while at != 100.0 {
                    step(&mut at, &mut speed, 100.0, feel, dt, 0.2);
                    top = top.max(at);
                    n += 1;
                    assert!(n < 600, "не останавливается");
                }
                assert_eq!(top > 101.0, jumps, "{} {top}", feel.0);
                assert!(top < 112.0 && n as f32 * dt < 1.0);
            }
        }
    }

    #[test]
    fn later_items_start_later_and_all_finish() {
        assert!(turn(0.1, 0) > turn(0.1, 3));
        assert_eq!(turn(0.0, 0), 0.0);
        assert_eq!(turn(1.0, 40), 1.0);
    }
}
