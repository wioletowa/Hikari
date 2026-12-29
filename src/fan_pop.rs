//! Всплывашка веера: подложка-карта растёт из ближнего к выбранной карте угла, форматы раздаются из
//! неё маленькими картами, выбранная влетает обратно, а подложка ужимается в ход, «готово» или ошибку.

use crate::app::State;
use crate::cardfan::{self, Corner};
use crate::font::{px, PX};
use crate::gfx::{Tilt, TiltFill, C, R};
use crate::motion::{out, CALM, LIVELY, QUICK};
use crate::shelf::{FanAct, Kind, Mode};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

pub const WIDE: i32 = 212;
/// маленькая карта формата
const MW: i32 = 44;
const MH: i32 = 56;
const GAP: i32 = 6;
const HEAD: i32 = 40;
/// шаг раздачи и время одной карты
const DEAL: f32 = 0.025;
const FLY: f32 = 0.24;

fn rows(n: usize) -> i32 {
    n.div_ceil(4).min(2) as i32
}

fn high(mode: &Mode, n: usize) -> i32 {
    match mode {
        Mode::Pick if n == 0 => HEAD + 40,
        Mode::Pick => HEAD + rows(n) * (MH + GAP) - GAP + 10 + 30 + 10,
        Mode::Work { .. } => 60,
        Mode::Done { .. } => 46,
        Mode::Err { .. } => 66,
        Mode::Fan => 0,
    }
}

/// где подложка высотой h: ближним углом — на диагонали за выбранной картой
pub fn rect(c: Corner, h: i32) -> R {
    let (x, y) = c.pos(45.0, 234.0);
    let x = if c.right { x as i32 - WIDE } else { x as i32 };
    let y = if c.bottom { y as i32 - h } else { y as i32 };
    R::new(x.clamp(0, cardfan::W - WIDE), y.clamp(0, cardfan::H - h), WIDE, h)
}

/// место i-й маленькой карты из n в подложке p
pub fn slot(p: R, i: usize, n: usize) -> R {
    let row = (i / 4) as i32;
    let here = (n - row as usize * 4).min(4) as i32;
    let x = p.x + (p.w - (here * MW + (here - 1) * GAP)) / 2 + (i % 4) as i32 * (MW + GAP);
    R::new(x, p.y + HEAD + row * (MH + GAP), MW, MH)
}

fn kind_of(f: &str) -> Kind {
    if f == "ico" {
        return Kind::Image;
    }
    crate::shelf::kind(std::path::Path::new(&format!("a.{f}")))
}

/// лицо маленькой карты, вдвое крупнее
fn mini(ui: &mut Ui, f: &str, hot: bool) -> crate::gfx::Img {
    cardfan::offscreen(ui, MW * 2, MH * 2, |ui| {
        let t = ui.t;
        let all = R::new(0, 0, MW * 2, MH * 2);
        let (back, ink) = if hot { (t.red, t.on_accent) } else { (t.surface_hi, t.text_hi) };
        ui.cv.fill(all, back.alpha(1.0));
        ui.cv.text_center(ui.f, px(28), R::new(0, 16, MW * 2, 44), f, ink);
        let icon = match kind_of(f) {
            Kind::Video => "play",
            Kind::Image => "image",
            Kind::Audio => "music",
            Kind::Other => "text",
        };
        ui.cv.icon_px(icon, MW - 17, 66, 34, ink.fade(0.65));
    })
}

/// маленькая карта с центром at
fn put(ui: &mut Ui, f: &str, hot: bool, at: (f32, f32), scale: f32, ang: f32, alpha: f32) {
    let face = mini(ui, f, hot);
    let t = Tilt::new(at.0, at.1, MW as f32 * scale, MH as f32 * scale, 11.0 * scale, ang);
    let shade = ui.t.shade.alpha(0.35 * alpha);
    ui.cv.tilt_shadow(&Tilt { cy: t.cy + 3.0, ..t }, 6.0, shade, None);
    ui.cv.tilt(&t, TiltFill::Img(&face, 1.0), alpha, None);
}

fn mid(r: R) -> (f32, f32) {
    (r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0)
}

fn between(a: (f32, f32), b: (f32, f32), k: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k)
}

/// наклон i-й карты в покое
fn lean(i: usize) -> f32 {
    [-3.0f32, 2.0, -1.5, 3.0][i % 4].to_radians()
}

/// Нарисовать всплывашку; возвращает, где она ловит мышь
pub fn draw(ui: &mut Ui, st: &State, c: Corner) -> Option<R> {
    let s = &st.shelf;
    let (kk, kh) = (crate::motion::key(0x5e1f, 3), crate::motion::key(0x5e1f, 4));
    if s.mode == Mode::Fan || s.pull.is_some() || s.room() {
        s.motion.forget(kk);
        s.motion.forget(kh);
        return None;
    }
    let n = s.items.get(s.cur).map_or(0, |p| crate::shelf::formats(p).len());
    let formats = s.items.get(s.cur).map(|p| crate::shelf::formats(p)).unwrap_or_default();
    let want = high(&s.mode, n);
    let h = s.motion.one(ui, st, kh, want as f32, want as f32, CALM).round() as i32;
    let k = s.motion.one(ui, st, kk, 0.0, 1.0, LIVELY);
    let full = rect(c, h);
    // растёт из угла, что ближе к карте
    let grow = 0.6 + 0.4 * k;
    let (gw, gh) = ((full.w as f32 * grow) as i32, (full.h as f32 * grow) as i32);
    let p = R::new(if c.right { full.right() - gw } else { full.x }, if c.bottom { full.bottom() - gh } else { full.y }, gw, gh);
    let old = ui.cv.opacity;
    ui.cv.opacity = old * k.clamp(0.0, 1.0);
    let t = ui.t;
    let under = Tilt::new(mid(p).0, mid(p).1 + 8.0, p.w as f32, p.h as f32, 24.0, 0.0);
    ui.cv.tilt_shadow(&under, 17.0, t.shade.alpha(0.45), None);
    ui.cv.smooth_rect(p, 23.0, t.surface.alpha(0.98), CLEAR, 0.0);
    ui.zone(p, Act::Fan(FanAct::Panel), Cur::Default);
    ui.cv.push_clip(p);

    let secs = s.since.map_or(9.0, |x| x.elapsed().as_secs_f32());
    let secs = if st.animations() { secs / st.set.anim_speed.max(0.1) / crate::debug::slow() } else { 9.0 };
    let name = |p: &std::path::Path| p.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    let title = |ui: &mut Ui, text: &str, ink: C, right: i32| {
        ui.cv.text_in(ui.f, PX, R::new(p.x + 16, p.y + 10, p.w - 32 - right, 24), text, ink);
    };
    match &s.mode {
        Mode::Pick => {
            title(ui, &s.items.get(s.cur).map(|p| name(p)).unwrap_or_default(), t.text, 0);
            if n == 0 {
                button(ui, R::new(p.x + 12, p.y + HEAD, p.w - 24, 30), "показать", FanAct::Show);
            } else {
                let q = R::new(p.x + 10, p.y + HEAD + rows(n) * (MH + GAP) - GAP + 10, p.w - 20, 30);
                quality(ui, st, q);
            }
        }
        Mode::Work { to, k: done, .. } => {
            let cancel = ui.w(PX, "отмена");
            title(ui, &crate::tf!("в {}", "to {}", to), t.text_hi, cancel + 8);
            link(ui, R::new(p.right() - 16 - cancel, p.y + 10, cancel, 24), "отмена", FanAct::Cancel);
            let done = s.motion.one(ui, st, crate::motion::key(0x5e1f, 2), 0.0, *done, QUICK).clamp(0.0, 1.0);
            let bar = R::new(p.x + 16, p.y + 42, p.w - 32, 6);
            ui.cv.smooth_rect(bar, 3.0, t.surface_hi.alpha(1.0), CLEAR, 0.0);
            let w = (bar.w as f32 * done).round() as i32;
            if w > 0 {
                ui.cv.smooth_rect(R::new(bar.x, bar.y, w.max(6), 6), 3.0, t.red, CLEAR, 0.0);
            }
        }
        Mode::Done { out: file, .. } => {
            let show = ui.w(PX, "показать");
            ui.cv.text_in(ui.f, PX, R::new(p.x + 16, p.y + 11, p.w - 40 - show, 24), &name(file), t.text);
            link(ui, R::new(p.right() - 16 - show, p.y + 11, show, 24), "показать", FanAct::Show);
        }
        Mode::Err { text, .. } => {
            title(ui, (ui.tr)("не вышло"), t.alert, 0);
            ui.cv.text_in(ui.f, px(14), R::new(p.x + 16, p.y + 34, p.w - 32, 22), text, t.alert);
        }
        Mode::Fan => {}
    }
    ui.cv.pop_clip();

    // маленькие карты: раздача из выбранной, а после выбора — обратно в неё
    let card = cardfan::tilt(c, 45.0, 176.0, 1.06);
    let from = (card.cx, card.cy);
    let deck = rect(c, high(&Mode::Pick, n));
    match &s.mode {
        Mode::Pick => {
            for (i, f) in formats.iter().enumerate().take(8) {
                let o = out((secs - i as f32 * DEAL) / FLY);
                if o <= 0.0 {
                    ui.anim = true;
                    continue;
                }
                let r = slot(deck, i, n.min(8));
                let over = o > 0.6 && (ui.hover(r) || s.hot == Some(i));
                let up = s.motion.one(ui, st, crate::motion::key(0x5e20, i as u32), 0.0, if over { 1.0 } else { 0.0 }, QUICK);
                let at = between(from, (mid(r).0, mid(r).1 - 4.0 * up), o);
                let ang = card.ang + (lean(i) * (1.0 - up) - card.ang) * o;
                put(ui, f, over, at, 0.5 + 0.5 * o, ang, (o * 2.0).min(1.0) * k.clamp(0.0, 1.0));
                if o > 0.6 {
                    ui.zone(r, Act::Fan(FanAct::Format(i)), Cur::Pointer);
                }
            }
            ui.anim |= secs < n.min(8) as f32 * DEAL + FLY;
        }
        Mode::Work { .. } if secs < 0.32 => {
            let all = crate::shelf::formats(s.items.get(s.cur)?);
            for (i, f) in all.iter().enumerate().take(8) {
                let chosen = s.chosen == Some(i);
                let e = out(secs / if chosen { 0.3 } else { 0.2 });
                let r = slot(deck, i, n.min(8));
                let at = between(mid(r), from, e);
                let (scale, alpha) = if chosen { (1.0 - 0.3 * e, 1.0 - e * e * e) } else { (1.0 - 0.5 * e, 1.0 - e) };
                if alpha > 0.01 {
                    put(ui, f, chosen, at, scale, lean(i) + (card.ang - lean(i)) * e, alpha);
                }
            }
            ui.anim = true;
        }
        _ => {}
    }
    ui.cv.opacity = old;
    Some(full)
}

/// слово-ссылка справа
fn link(ui: &mut Ui, r: R, text: &str, act: FanAct) {
    let ink = if ui.hover(r) { ui.t.text_hi } else { ui.t.text_dim };
    ui.text_in(PX, r, text, ink);
    ui.zone(R::new(r.x - 8, r.y - 4, r.w + 16, r.h + 8), Act::Fan(act), Cur::Pointer);
}

fn button(ui: &mut Ui, r: R, text: &str, act: FanAct) {
    let t = ui.t;
    let fill = if ui.hover(r) { t.red } else { t.surface_hi };
    let ink = if ui.hover(r) { t.on_accent } else { t.text };
    ui.cv.smooth_rect(r, r.h as f32 / 2.0, fill.alpha(1.0), CLEAR, 0.0);
    ui.text_center(PX, r, text, ink);
    ui.zone(r, Act::Fan(act), Cur::Pointer);
}

/// качество — сегментами под картами
fn quality(ui: &mut Ui, st: &State, r: R) {
    const LIST: [(&str, &str); 3] = [("low", "низкое"), ("mid", "среднее"), ("high", "высокое")];
    let t = ui.t;
    ui.cv.smooth_rect(r, r.h as f32 / 2.0, t.surface_hi.alpha(1.0), CLEAR, 0.0);
    let w = r.w / 3;
    let cells: Vec<(R, Act)> = LIST.iter().enumerate().map(|(i, (id, _))| (R::new(r.x + i as i32 * w, r.y, if i == 2 { r.w - 2 * w } else { w }, r.h), Act::SPick("shelf_quality", id))).collect();
    let now = LIST.iter().position(|(id, _)| *id == st.set.shelf_quality);
    crate::glide::track(ui, st, "fan-quality", &cells, now, t.text_dim, &|ui, i, r, ink| {
        ui.text_center(px(14), r, LIST[i].1, ink);
    });
}
