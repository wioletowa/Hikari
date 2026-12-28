//! Визуализатор: полосы любого звука в системе, как в cava. Спектр считает audio.rs.
use crate::app::State;
use crate::config::Widget;
use crate::ctlpanel::blob;
use crate::gfx::{C, R};
use crate::ui::Ui;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

pub const KIND: &str = "viz";
pub const STYLES: &[(&str, &str)] =
    &[("wave", "волна"), ("bars", "столбики"), ("line", "линия"), ("dots", "точки"), ("ring", "кольцо")];
pub const BARS: &[(&str, &str)] = &[("few", "мало"), ("mid", "средне"), ("many", "много")];
pub const GAINS: &[(&str, &str)] = &[("low", "ниже"), ("mid", "средне"), ("high", "выше")];
pub const PACES: &[(&str, &str)] = &[("fast", "резко"), ("mid", "средне"), ("soft", "плавно")];

/// настройки; пустая строка — среднее
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Visual {
    pub bars: String,
    pub gain: String,
    pub pace: String,
    /// басы в середине, верха по краям
    pub mirror: bool,
}

impl Visual {
    pub fn get(&self, key: &str) -> &str {
        let v = match key {
            "viz_bars" => &self.bars,
            "viz_gain" => &self.gain,
            _ => &self.pace,
        };
        if v.is_empty() { "mid" } else { v }
    }

    pub fn set(&mut self, key: &str, val: &str) {
        match key {
            "viz_bars" => self.bars = val.into(),
            "viz_gain" => self.gain = val.into(),
            "viz_pace" => self.pace = val.into(),
            "viz_mirror" => self.mirror = !self.mirror,
            _ => {}
        }
    }
}

/// где столбики каждого визуализатора были в прошлом кадре: к новому месту они едут
pub type Held = std::cell::RefCell<HashMap<u32, (Instant, Vec<f32>)>>;

pub fn style(w: &Widget) -> &str {
    STYLES.iter().find(|s| s.0 == w.style).map_or("wave", |s| s.0)
}

/// значение на доле u ширины: между полосами спектра — плавно
fn at(bands: &[f32], u: f32) -> f32 {
    if bands.is_empty() {
        return 0.0;
    }
    let p = u.clamp(0.0, 1.0) * (bands.len() - 1) as f32;
    let (i, k) = (p as usize, p.fract());
    // кривая через четыре соседние точки: без изломов на самих точках
    let get = |j: isize| bands[(i as isize + j).clamp(0, bands.len() as isize - 1) as usize];
    let (p0, p1, p2, p3) = (get(-1), get(0), get(1), get(2));
    let v = p1 + 0.5 * k * (p2 - p0 + k * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + k * (3.0 * (p1 - p2) + p3 - p0)));
    v.clamp(0.0, 1.0)
}

/// n столбиков 0..1 из полос спектра
fn columns(bands: &[f32], n: usize, v: &Visual) -> Vec<f32> {
    let gain = match v.get("viz_gain") {
        "low" => 0.65,
        "high" => 1.45,
        _ => 1.0,
    };
    (0..n)
        .map(|i| {
            let u = (i as f32 + 0.5) / n.max(1) as f32;
            let u = if v.mirror { (u - 0.5).abs() * 2.0 } else { u };
            (at(bands, u) * gain).clamp(0.0, 1.0)
        })
        .collect()
}

/// плавность: столбики догоняют звук, вверх вдвое быстрее, чем вниз
fn chase(ui: &mut Ui, st: &State, id: u32, to: Vec<f32>, pace: &str) -> Vec<f32> {
    let tau = match pace {
        "fast" => 0.0,
        "soft" => 0.16,
        _ => 0.05,
    };
    let mut all = st.viz_held.borrow_mut();
    let now = Instant::now();
    let out = match all.get(&id) {
        Some((seen, was)) if tau > 0.0 && was.len() == to.len() && st.animations() => {
            let dt = seen.elapsed().as_secs_f32().min(0.05);
            was.iter()
                .zip(&to)
                .map(|(a, b)| {
                    let tau = if b > a { tau / 2.0 } else { tau };
                    let v = a + (b - a) * (1.0 - (-dt / tau).exp());
                    if (v - b).abs() < 0.004 { *b } else { v }
                })
                .collect()
        }
        _ => to.clone(),
    };
    ui.anim |= out != to;
    all.insert(id, (now, out.clone()));
    out
}

/// шаг столбиков в пикселях
fn pitch(v: &Visual) -> i32 {
    match v.get("viz_bars") {
        "few" => 18,
        "many" => 7,
        _ => 11,
    }
}

pub fn draw(ui: &mut Ui, st: &State, w: &Widget, r: R, c: C) {
    let look = style(w);
    let side = r.w.min(r.h);
    if w.frame {
        let plate = ui.t.bg.alpha(1.0);
        if look == "ring" {
            // кольцу — круг, а не растянутая капсула
            blob(ui, R::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side), side / 2, plate);
        } else {
            blob(ui, r, (side / 2).min(90), plate);
        }
    }
    let bands = st.viz_any();
    let v = &w.visual;
    if look == "ring" {
        return ring(ui, st, w, r, side, &bands, c);
    }
    // капсула круглая: у краёв столбикам нужно больше места, чем сверху
    let (px, py) = if w.frame { ((side / 3).min(60), (side / 5).clamp(6, 40)) } else { (2, 2) };
    let b = R::new(r.x + px, r.y + py, (r.w - 2 * px).max(1), (r.h - 2 * py).max(1));
    let step = pitch(v).min(b.w);
    let n = (b.w / step).max(1);
    let x0 = b.x + (b.w - n * step) / 2;
    if look == "line" {
        let vals = chase(ui, st, w.id, columns(&bands, (n as usize / 2).max(4), v), v.get("viz_pace"));
        let room = (b.h - 6).max(0) as f32;
        crate::barpop::curve(
            ui,
            b,
            &|x| Some(b.bottom() as f32 - 3.0 - at(&vals, x / b.w as f32) * room),
            &|_| c,
        );
        return;
    }
    let vals = chase(ui, st, w.id, columns(&bands, n as usize, v), v.get("viz_pace"));
    for (i, v) in vals.iter().enumerate() {
        let x = x0 + i as i32 * step;
        match look {
            "bars" => {
                let bw = (step * 7 / 10).max(2);
                let h = ((v * b.h as f32).round() as i32).max(bw).min(b.h);
                blob(ui, R::new(x + (step - bw) / 2, b.bottom() - h, bw, h), bw / 2, c);
            }
            "dots" => {
                let d = (step * 7 / 10).max(2);
                let rows = (b.h / step).max(1);
                let lit = ((v * rows as f32).round() as i32).max(1);
                for k in 0..rows {
                    let ink = if k < lit { c } else { c.fade(0.12) };
                    let y = b.bottom() - k * step - (step + d) / 2;
                    ui.cv.smooth_dot((x + (step - d) / 2) as f32, y as f32, d as f32, ink);
                }
            }
            // волна: столбики от середины, к краям тоньше и бледнее
            _ => {
                let u = (i as f32 + 0.5) / n as f32;
                let edge = ((1.0 - (2.0 * u - 1.0).abs()) * 2.6).clamp(0.0, 1.0);
                let edge = edge * edge * (3.0 - 2.0 * edge);
                let full = (step - 1).max(2) as f32;
                let bw = ((full * (0.35 + 0.65 * edge)).round() as i32).max(2);
                let h = ((v * b.h as f32 / 2.0).round() as i32 * 2).max(bw).min(b.h);
                let ink = c.fade((0.4 + 0.45 * edge + 0.15 * v).min(1.0));
                blob(ui, R::new(x + (step - bw) / 2, b.cy() - h / 2, bw, h), bw / 2, ink);
            }
        }
    }
}

/// лучи по кругу; половины одинаковые, чтобы круг замыкался без ступеньки
fn ring(ui: &mut Ui, st: &State, w: &Widget, r: R, side: i32, bands: &[f32], c: C) {
    let v = &w.visual;
    let s = side as f32;
    let (cx, cy) = (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
    let inner = s * 0.22;
    let room = s * 0.22;
    let n = ((std::f32::consts::TAU * inner / (pitch(v) as f32 * 0.8)) as usize).clamp(12, 120) / 2 * 2;
    let one = Visual { mirror: false, ..v.clone() };
    let half = chase(ui, st, w.id, columns(bands, n / 2, &one), v.get("viz_pace"));
    let thick = (std::f32::consts::TAU * inner / n as f32 * 0.6).clamp(1.5, 8.0);
    for i in 0..n {
        let val = half[if i < n / 2 { i } else { n - 1 - i }];
        let turn = std::f32::consts::TAU * (i as f32 + 0.5) / n as f32 + std::f32::consts::FRAC_PI_2;
        let (dx, dy) = (turn.cos(), turn.sin());
        let far = inner + val * room;
        crate::smooth::line(ui, (cx + dx * inner, cy + dy * inner), (cx + dx * far, cy + dy * far), thick, c);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// спектр для снимков: два горба, как на фото-образце
    pub(crate) fn sound() -> Vec<f32> {
        (0..24)
            .map(|i| {
                let u = i as f32 / 23.0;
                let hump = |at: f32, wide: f32, h: f32| h * (-((u - at) / wide).powi(2)).exp();
                (hump(0.27, 0.09, 0.85) + hump(0.55, 0.12, 0.95) + hump(0.86, 0.1, 0.35) + 0.05).min(1.0)
            })
            .collect()
    }

    #[test]
    fn mirror_puts_bass_in_the_middle_and_gain_never_overflows() {
        let bands = [1.0, 0.5, 0.0];
        let m = Visual { mirror: true, gain: "high".into(), ..Default::default() };
        let v = columns(&bands, 9, &m);
        assert_eq!(v[4], 1.0);
        assert!(v[0] < v[4] && (v[0] - v[8]).abs() < 1e-6);
        assert!(v.iter().all(|x| (0.0..=1.0).contains(x)));
        assert_eq!(columns(&[], 3, &m), [0.0; 3]);
    }

    #[test]
    fn old_settings_stay_untouched_and_choices_survive_saving() {
        let mut w = Widget::new(1, KIND);
        assert!(serde_json::to_value(&w).unwrap().get("visual").is_none());
        w.visual.set("viz_bars", "many");
        w.visual.set("viz_mirror", "");
        let back: Widget = serde_json::from_value(serde_json::to_value(&w).unwrap()).unwrap();
        assert_eq!(back, w);
        assert_eq!((back.visual.get("viz_bars"), back.visual.get("viz_gain")), ("many", "mid"));
    }

    /// визуализатор и виджет под ним остаются на своих местах, а мышь над чужим виджетом — его
    #[test]
    fn lies_over_other_widgets_without_moving_them() {
        use crate::widget_layout::{resolve_widgets, Grid, Layout, Position, Preset, Span};
        let grid = Grid::new(Preset::Medium, (1920, 1080), R::new(0, 0, 1920, 1080)).unwrap();
        let mut s = crate::config::Settings::default();
        s.widgets_shown = true;
        s.widgets = vec![Widget::new(1, KIND), Widget::new(2, "photo"), Widget::new(3, "photo")];
        let at = |col, row| Position::Grid { col, row, cols: grid.cols, rows: grid.rows };
        let mut l = Layout::default();
        l.apply(1, "A", Span::new(4, 1), at(1, 1));
        l.apply(2, "A", Span::new(2, 2), at(1, 1));
        l.apply(3, "A", Span::new(2, 2), at(1, 1));
        s.widget_grid = Some(l);
        let got = resolve_widgets(&s, "A", &grid, &[], false);
        assert_eq!(got[&1], grid.rect(1, 1, Span::new(4, 1)).unwrap());
        assert_eq!(got[&2], grid.rect(1, 1, Span::new(2, 2)).unwrap());
        // обычные виджеты друг с другом по-прежнему расходятся
        assert!(got[&3].inter(&got[&2]).empty());

        let mut st = State::new(s, crate::wm::Wm::default());
        st.widget_frames = got.iter().filter(|g| *g.0 < 3).map(|(id, r)| (*id, ("A".to_string(), *r))).collect();
        let (own, under) = (got[&1], got[&2]);
        let frame = R::new(0, 16, own.w, own.h);
        let hit = |x: i32| {
            crate::render::widget_input_regions(&st, Some(&st.set.widgets[0]), frame, &[])
                .iter()
                .any(|r| r.contains(x as f64, 30.0))
        };
        assert!(!hit(under.w / 2) && hit(under.w + 20));
    }

    /// все стили на обоях, обе темы; внизу — тишина
    #[test]
    fn viz_looks() {
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        let (w, h) = (1500, 860);
        let mut f = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("Adwaita");
        for light in [false, true] {
            let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
            st.set.light = light;
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            let mut buf: Vec<u32> = (0..w * h)
                .map(|i| {
                    let u = (i % w) as f32 / w as f32 + (i / w) as f32 / h as f32;
                    C::hex(0x26366a).lerp(C::hex(0x8fa3bd), (u * 2.4).sin().abs()).0 | 0xff00_0000
                })
                .collect();
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            let c = st.t.red;
            let mut id = 0;
            let mut put = |ui: &mut Ui, st: &State, look: &str, r: R, set: &[(&str, &str)]| {
                id += 1;
                let mut x = Widget::new(id, KIND);
                x.style = look.into();
                for (k, v) in set {
                    x.visual.set(k, v);
                }
                x.frame = !set.contains(&("bare", ""));
                draw(ui, st, &x, r, c);
            };
            st.viz_push(sound());
            put(&mut ui, &st, "wave", R::new(20, 20, 716, 170), &[]);
            put(&mut ui, &st, "bars", R::new(760, 20, 716, 170), &[]);
            put(&mut ui, &st, "line", R::new(20, 210, 716, 170), &[]);
            put(&mut ui, &st, "dots", R::new(760, 210, 716, 170), &[]);
            put(&mut ui, &st, "ring", R::new(20, 400, 352, 352), &[]);
            put(&mut ui, &st, "ring", R::new(390, 400, 170, 170), &[("viz_bars", "many")]);
            put(&mut ui, &st, "wave", R::new(580, 400, 352, 170), &[("viz_mirror", ""), ("viz_bars", "many")]);
            put(&mut ui, &st, "wave", R::new(950, 400, 526, 170), &[("viz_bars", "few")]);
            put(&mut ui, &st, "bars", R::new(390, 590, 540, 170), &[("bare", "")]);
            st.viz_push(vec![0.0; 24]);
            st.viz_from.clone_from(&st.viz);
            put(&mut ui, &st, "wave", R::new(950, 590, 526, 170), &[]);
            drop(ui);
            let rgb = buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            let img = image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap();
            img.save(format!("{dir}/viz-{}.png", if light { "light" } else { "dark" })).unwrap();
        }
    }
}
