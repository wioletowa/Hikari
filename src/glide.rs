// Перетекание выбора: заливка не прыгает на новое место, а едет к нему — передний край убегает,
// задний догоняет. В группах, где это разрешено, выбор можно зажать и протащить мышью; что под ним,
// выберется, когда отпустят. Замерено по видео пользователя (вкладки приложения Claude).

use crate::app::State;
use crate::gfx::{BoxStyle, C, R};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};
use std::cell::RefCell;
use std::time::Instant;

/// за сколько секунд край проходит две трети пути
const LEAD: f32 = 0.045;
const TRAIL: f32 = 0.09;

struct Entry {
    key: String,
    /// края заливки от начала группы
    at: (f32, f32),
    base: i32,
    seen: Instant,
    /// зоны на поверхности и действия — для перетаскивания
    cells: Vec<(R, Act)>,
    now: usize,
}

#[derive(Default)]
pub struct Glide {
    all: RefCell<Vec<Entry>>,
    /// какую группу держат и повели ли уже
    hold: Option<(String, bool)>,
}

fn step(v: f32, to: f32, dt: f32, tau: f32) -> f32 {
    let v = v + (to - v) * (1.0 - (-dt / tau).exp());
    if (to - v).abs() < 0.4 { to } else { v }
}

/// новые края: тот, что впереди по ходу, быстрее
fn flow((lo, hi): (f32, f32), to: (f32, f32), dt: f32) -> (f32, f32) {
    let right = to.0 + to.1 > lo + hi;
    let (a, b) = if right { (TRAIL, LEAD) } else { (LEAD, TRAIL) };
    (step(lo, to.0, dt, a), step(hi, to.1, dt, b))
}

/// Ячейка now группы прокрутке не подчиняется: пока выбрана она, заливка стоит на экране, а не едет
/// вместе с началом группы. Звать перед `band` с тем же base
pub fn pinned(st: &State, key: &str, base: i32, now: usize) {
    if let Some(e) = st.glide.all.borrow_mut().iter_mut().find(|e| e.key == key && e.now == now) {
        let by = (e.base - base) as f32;
        (e.at, e.base) = ((e.at.0 + by, e.at.1 + by), base);
    }
}

/// Где заливка сейчас: края вдоль оси. base — начало группы (прокрутка его двигает, заливку — нет),
/// now — выбранная ячейка
pub fn band(ui: &mut Ui, st: &State, key: &str, base: i32, spans: &[(i32, i32)], now: Option<usize>) -> Option<(i32, i32)> {
    let mut all = st.glide.all.borrow_mut();
    let i = all.iter().position(|e| e.key == key);
    let Some(now) = now.filter(|n| *n < spans.len()) else {
        i.map(|i| all.swap_remove(i));
        return None;
    };
    let rel = |s: (i32, i32)| ((s.0 - base) as f32, (s.1 - base) as f32);
    let mut to = rel(spans[now]);
    // держат и ведут: заливка под мышью, шириной с ближайшую ячейку
    let held = st.glide.hold.as_ref().is_some_and(|h| h.0 == key && h.1);
    if let Some((px, _)) = ui.ptr.filter(|_| held) {
        let x = px as f32 - (ui.cv.ox + base) as f32;
        let near = spans.iter().map(|s| rel(*s)).min_by(|a, b| {
            let d = |s: &(f32, f32)| ((s.0 + s.1) / 2.0 - x).abs();
            d(a).total_cmp(&d(b))
        });
        let w = near.map_or(0.0, |s| s.1 - s.0);
        let (first, last) = (rel(spans[0]).0, rel(spans[spans.len() - 1]).1);
        let lo = (x - w / 2.0).clamp(first, (last - w).max(first));
        to = (lo, lo + w);
    }
    let at = match i {
        Some(i) if st.animations() => {
            // стояла — прошлый кадр был давно: не прыгать
            let dt = all[i].seen.elapsed().as_secs_f32().min(0.033);
            flow(all[i].at, to, dt)
        }
        _ => to,
    };
    ui.anim |= at != to;
    let seen = Instant::now();
    match i {
        Some(i) => {
            let e = &mut all[i];
            (e.at, e.base, e.seen, e.now) = (at, base, seen, now);
            e.cells.clear();
        }
        None => all.push(Entry { key: key.into(), at, base, seen, cells: vec![], now }),
    }
    Some((base + at.0.round() as i32, base + at.1.round() as i32))
}

/// Ряд вариантов с заливкой-капсулой. label рисует подпись ячейки данным цветом: сначала обычным,
/// потом поверх заливки — ровно до её края
pub fn track(ui: &mut Ui, st: &State, key: &str, cells: &[(R, Act)], now: Option<usize>, ink: C, label: &dyn Fn(&mut Ui, usize, R, C)) {
    let Some(first) = cells.first().map(|c| c.0) else { return };
    let t = ui.t;
    let spans: Vec<(i32, i32)> = cells.iter().map(|c| (c.0.x, c.0.right())).collect();
    let b = band(ui, st, key, first.x, &spans, now);
    let held = st.glide.hold.as_ref().is_some_and(|h| h.0 == key && h.1);
    for (i, (r, _)) in cells.iter().enumerate() {
        if ui.hover(*r) && now != Some(i) && !held {
            ui.cv
                .pxbox(*r, &BoxStyle::new(t.surface_hi, CLEAR).radius(r.h / 2));
        }
        label(ui, i, *r, ink);
    }
    if let Some((lo, hi)) = b {
        let p = R::new(lo, first.y, hi - lo, first.h);
        ui.cv.pxbox(p, &BoxStyle::new(t.red, CLEAR).radius(p.h / 2));
        ui.cv.push_clip(p);
        for (i, (r, _)) in cells.iter().enumerate() {
            if r.right() > lo && r.x < hi {
                label(ui, i, *r, t.on_accent);
            }
        }
        ui.cv.pop_clip();
    }
    for (r, act) in cells {
        ui.zone(*r, act.clone(), Cur::Pointer);
    }
    drags(ui, st, key, cells);
}

/// группу можно тащить мышью
pub fn drags(ui: &Ui, st: &State, key: &str, cells: &[(R, Act)]) {
    let mut all = st.glide.all.borrow_mut();
    if let Some(e) = all.iter_mut().find(|e| e.key == key) {
        let on = |r: &R| R::new(r.x + ui.cv.ox, r.y + ui.cv.oy, r.w, r.h);
        e.cells = cells.iter().map(|(r, a)| (on(r), a.clone())).collect();
    }
}

impl Glide {
    #[cfg(test)]
    pub fn places(&self) -> Vec<(String, (f32, f32))> {
        let mut v: Vec<_> = self.all.borrow().iter().map(|e| (e.key.clone(), e.at)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    /// нажали: не на группу ли
    pub fn press(&mut self, act: &Act, x: f64, y: f64) {
        let all = self.all.borrow();
        let e = all.iter().find(|e| e.cells.iter().any(|(r, a)| a == act && r.contains(x, y)));
        self.hold = e.map(|e| (e.key.clone(), false));
    }

    /// повели мышью
    pub fn drag(&mut self) {
        if let Some(h) = &mut self.hold {
            h.1 = true;
        }
    }

    /// отпустили. None — это не перетаскивание; иначе что выбрать (Some(None) — осталось прежнее)
    pub fn release(&mut self, x: f64) -> Option<Option<(Act, R)>> {
        let (key, moved) = self.hold.take()?;
        if !moved {
            return None;
        }
        let all = self.all.borrow();
        let e = all.iter().find(|e| e.key == key)?;
        let far = |r: &R| (r.x as f64 + r.w as f64 / 2.0 - x).abs();
        let (i, (r, a)) = e.cells.iter().enumerate().min_by(|a, b| far(&a.1.0).total_cmp(&far(&b.1.0)))?;
        Some((i != e.now).then(|| (a.clone(), *r)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leading_edge_runs_ahead_and_both_arrive() {
        let to = (200.0, 300.0);
        let mut at = (0.0, 100.0);
        let mut widest = 0.0f32;
        let mut frames = 0;
        while at != to {
            let next = flow(at, to, 0.016);
            assert!(next.0 >= at.0 && next.1 >= at.1 && next.1 <= to.1);
            at = next;
            widest = widest.max(at.1 - at.0);
            frames += 1;
            assert!(frames < 60);
        }
        assert!((130.0..200.0).contains(&widest), "растягивается по ходу: {widest}");
        assert!((18..45).contains(&frames), "{frames} кадров");
        // обратно впереди левый край
        let back = flow((200.0, 300.0), (0.0, 100.0), 0.016);
        assert!(200.0 - back.0 > 300.0 - back.1);
    }

    #[test]
    fn dragging_picks_the_nearest_and_a_plain_click_stays_a_click() {
        let cell = |x: i32, a: &'static str| (R::new(x, 0, 50, 30), Act::Upd(a));
        let entry = || Entry {
            key: "k".into(),
            at: (0.0, 50.0),
            base: 0,
            seen: Instant::now(),
            cells: vec![cell(0, "a"), cell(50, "b"), cell(100, "c")],
            now: 0,
        };
        let mut g = Glide { all: RefCell::new(vec![entry()]), hold: None };
        g.press(&Act::Upd("a"), 10.0, 10.0);
        assert!(g.release(120.0).is_none());
        g.press(&Act::Upd("a"), 10.0, 10.0);
        g.drag();
        assert_eq!(g.release(400.0).unwrap().unwrap().0, Act::Upd("c"));
        // вернули на место — ничего не меняется
        g.press(&Act::Upd("a"), 10.0, 10.0);
        g.drag();
        assert!(g.release(20.0).unwrap().is_none());
        // чужая кнопка
        g.press(&Act::Upd("z"), 10.0, 10.0);
        g.drag();
        assert!(g.release(120.0).is_none());
    }
}
