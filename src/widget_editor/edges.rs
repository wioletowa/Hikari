//! Бар и док на время редактора: уезжают за свой край экрана и выезжают обратно, когда он закрылся.
//! Сами поверхности стоят на месте (иначе окна подвинулись бы), едет только рисунок в них.
use crate::app::{App, SKind, State};
use std::time::Instant;

pub struct Edges {
    pub out: String,
    away: bool,
    at: Instant,
    /// откуда тронулись: 0 — на месте, 1 — за краем
    from: f32,
}

/// где они через t секунд после начала и доехали ли
fn place(away: bool, from: f32, t: f32) -> (f32, bool) {
    let t = (t / if away { 0.20 } else { 0.42 }).min(1.0);
    // туда — с разгоном, обратно — мягко садятся
    let e = if away { t * t } else { 1.0 - (1.0 - t).powi(3) };
    (from + (if away { 1.0 } else { 0.0 } - from) * e, t >= 1.0)
}

impl State {
    /// насколько бар и док на мониторе уехали за край и стоят ли
    pub fn edges_off(&self, out: &str) -> (f32, bool) {
        match &self.edges {
            Some(e) if e.out == out && self.animations() => {
                place(e.away, e.from, e.at.elapsed().as_secs_f32() / self.set.anim_speed.max(0.1) / crate::debug::slow())
            }
            _ => (0.0, true),
        }
    }
}

impl App {
    pub(crate) fn edges_go(&mut self, out: &str, away: bool) {
        let same = self.st.edges.as_ref().filter(|e| e.out == out);
        if same.map_or(!away, |e| e.away == away) {
            return;
        }
        let from = self.st.edges_off(out).0;
        self.st.edges = Some(Edges { out: out.to_string(), away, at: Instant::now(), from });
        self.dirty(&SKind::Bar);
        self.dirty(&SKind::Dock);
    }

    /// экран редактора ещё есть, хотя бы закрывается (find закрывающихся не видит)
    pub(crate) fn stage_up(&self) -> bool {
        self.surfs.values().any(|s| s.kind == SKind::EditStage)
    }

    /// редактора уже нет, а они ещё за краем: вернуть
    pub(crate) fn edges_back(&mut self) {
        if !self.st.editing && !self.stage_up() {
            if let Some(out) = self.st.edges.as_ref().map(|e| e.out.clone()) {
                self.edges_go(&out, false);
            }
        }
    }
}

/// Сдвигает готовый кадр w×h к краю side на d пикселей; освободившееся пусто, остальное бледнеет до a
pub fn shift(px: &mut [u32], (w, h): (i32, i32), side: &str, d: i32, a: f32) {
    let (w, h) = (w.max(0) as usize, h.max(0) as usize);
    let px = &mut px[..w * h];
    if px.is_empty() {
        return;
    }
    let d = d.max(0) as usize;
    match side {
        "left" | "right" => {
            let d = d.min(w);
            for row in px.chunks_exact_mut(w) {
                if side == "left" {
                    row.copy_within(d.., 0);
                    row[w - d..].fill(0);
                } else {
                    row.copy_within(..w - d, d);
                    row[..d].fill(0);
                }
            }
        }
        _ => {
            let d = d.min(h) * w;
            let all = px.len();
            if side == "top" {
                px.copy_within(d.., 0);
                px[all - d..].fill(0);
            } else {
                px.copy_within(..all - d, d);
                px[..d].fill(0);
            }
        }
    }
    if a < 1.0 {
        let k = (a.max(0.0) * 256.0) as u32;
        px.iter_mut().for_each(|p| *p = crate::gfx::mix_premul(0, *p, k));
    }
}

/// та же область после сдвига
pub fn moved(r: crate::gfx::R, side: &str, d: i32) -> crate::gfx::R {
    let (dx, dy) = match side {
        "left" => (-d, 0),
        "right" => (d, 0),
        "top" => (0, -d),
        _ => (0, d),
    };
    crate::gfx::R::new(r.x + dx, r.y + dy, r.w, r.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_slides_towards_its_own_edge() {
        let px: Vec<u32> = (1..=6).collect();
        let go = |side: &str, d: i32| {
            let mut p = px.clone();
            shift(&mut p, (3, 2), side, d, 1.0);
            p
        };
        assert_eq!(go("top", 1), [4, 5, 6, 0, 0, 0]);
        assert_eq!(go("bottom", 1), [0, 0, 0, 1, 2, 3]);
        assert_eq!(go("left", 1), [2, 3, 0, 5, 6, 0]);
        assert_eq!(go("right", 2), [0, 0, 1, 0, 0, 4]);
        assert!(["top", "bottom", "left", "right"].iter().all(|s| go(s, 99) == [0; 6] && go(s, 0) == px));
    }

    #[test]
    fn they_leave_and_come_back_from_where_they_were() {
        assert_eq!((place(true, 0.0, 0.0).0, place(true, 0.0, 9.0)), (0.0, (1.0, true)));
        assert_eq!((place(false, 0.4, 0.0).0, place(false, 0.4, 9.0)), (0.4, (0.0, true)));
    }
}
