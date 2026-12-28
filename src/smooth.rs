// Гладкие фигуры для виджетов: отрезок, дуга и круглый контур с переменным радиусом. Края сглажены
// долей покрытия пикселя, концы линий круглые.

use crate::gfx::{C, R};
use crate::ui::Ui;

fn plot(ui: &mut Ui, x: i32, y: i32, k: f32, c: C) {
    if k > 0.0 {
        ui.cv.fill(R::new(x, y, 1, 1), if k < 1.0 { c.fade(k) } else { c });
    }
}

/// отрезок толщиной w с круглыми концами
pub fn line(ui: &mut Ui, (x0, y0): (f32, f32), (x1, y1): (f32, f32), w: f32, c: C) {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let h = w / 2.0;
    let pad = h + 1.0;
    for y in (y0.min(y1) - pad).floor() as i32..=(y0.max(y1) + pad).ceil() as i32 {
        for x in (x0.min(x1) - pad).floor() as i32..=(x0.max(x1) + pad).ceil() as i32 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let k = (((px - x0) * dx + (py - y0) * dy) / len2).clamp(0.0, 1.0);
            let d = (px - x0 - k * dx).hypot(py - y0 - k * dy);
            plot(ui, x, y, (h - d + 0.5).clamp(0.0, 1.0), c);
        }
    }
}

/// дуга радиусом rad (по середине линии) толщиной w: от from на span градусов по часовой, 0 — вверх
#[allow(clippy::too_many_arguments)]
pub fn arc(ui: &mut Ui, (cx, cy): (f32, f32), rad: f32, w: f32, from: f32, span: f32, c: C) {
    if span <= 0.0 || rad <= 0.0 {
        return;
    }
    let h = w / 2.0;
    let out = rad + h + 1.0;
    let end = |deg: f32| {
        let a = (deg - 90.0).to_radians();
        (cx + rad * a.cos(), cy + rad * a.sin())
    };
    let ends = [end(from), end(from + span)];
    for y in (cy - out).floor() as i32..=(cy + out).ceil() as i32 {
        for x in (cx - out).floor() as i32..=(cx + out).ceil() as i32 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let ring = ((px - cx).hypot(py - cy) - rad).abs();
            if ring > h + 0.5 {
                continue;
            }
            let deg = (py - cy).atan2(px - cx).to_degrees() + 90.0;
            let d = if span >= 360.0 || (deg - from).rem_euclid(360.0) <= span {
                ring
            } else {
                ends.iter().map(|e| (px - e.0).hypot(py - e.1)).fold(f32::MAX, f32::min)
            };
            plot(ui, x, y, (h - d + 0.5).clamp(0.0, 1.0), c);
        }
    }
}

/// контур, радиус которого меняется с углом (в радианах от верха по часовой): заливка и линия
/// толщиной w цветом ink от угла; max — самый большой радиус
pub fn outline(ui: &mut Ui, (cx, cy): (f32, f32), max: f32, at: &dyn Fn(f32) -> f32, fill: C, w: f32, ink: &dyn Fn(f32) -> C) {
    let out = max + w / 2.0 + 1.0;
    for y in (cy - out).floor() as i32..=(cy + out).ceil() as i32 {
        for x in (cx - out).floor() as i32..=(cx + out).ceil() as i32 {
            let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let r = dx.hypot(dy);
            if r > out {
                continue;
            }
            let a = (dy.atan2(dx) + std::f32::consts::FRAC_PI_2).rem_euclid(std::f32::consts::TAU);
            // на склоне расстояние до линии меньше, чем разница радиусов
            const E: f32 = 0.01;
            let edge = at(a);
            let slope = (at(a + E) - at(a - E)) / (2.0 * E) / edge.max(1.0);
            let d = (r - edge) / (1.0 + slope * slope).sqrt();
            plot(ui, x, y, (0.5 - d).clamp(0.0, 1.0), fill);
            plot(ui, x, y, (w / 2.0 - d.abs() + 0.5).clamp(0.0, 1.0), ink(a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_stay_near_their_lines() {
        let (mut f, mut ic) = (crate::font::Fonts::new(), crate::icons::Icons::new("hicolor"));
        let mut run = |body: &dyn Fn(&mut Ui)| {
            let mut buf = vec![0u32; 100 * 100];
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut buf, 100, 100), f: &mut f, ic: &mut ic,
                t: crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, false), zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            body(&mut ui);
            buf
        };
        let c = C::hex(0xffffff);
        let on = |b: &[u32], x: usize, y: usize| b[y * 100 + x] >> 24;
        // четверть круга вверху справа: внизу слева и в середине пусто
        let b = run(&|ui| arc(ui, (50.0, 50.0), 40.0, 6.0, 0.0, 90.0, c));
        assert_eq!((on(&b, 78, 21), on(&b, 21, 78), on(&b, 50, 50)), (255, 0, 0));
        let b = run(&|ui| line(ui, (10.0, 50.0), (90.0, 50.0), 4.0, c));
        assert_eq!((on(&b, 50, 50), on(&b, 50, 54), on(&b, 4, 50)), (255, 0, 0));
        let b = run(&|ui| outline(ui, (50.0, 50.0), 30.0, &|_| 30.0, c.fade(0.2), 2.0, &|_| c));
        assert!(on(&b, 50, 20) > 200 && (1..255).contains(&on(&b, 50, 50)) && on(&b, 50, 10) == 0);
    }
}
