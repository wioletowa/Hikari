//! Форматы — маленький веер вокруг выбранной карты: раздаются из неё по одной, выбранная влетает
//! обратно. Рядом с ней потом — плашка: ход, «готово» или ошибка.

use crate::app::State;
use crate::cardfan::{self, Corner};
use crate::font::px;
use crate::gfx::{Tilt, TiltFill, R};
use crate::motion::{out, CALM, LIVELY, QUICK};
use crate::shelf::{FanAct, Mode};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

/// плашка рядом с выбранной картой
const WIDE: f32 = 212.0;
/// маленькая карта формата
const MW: i32 = 46;
const MH: i32 = 60;
/// их дуга: радиус от угла экрана и шаг в градусах
const FAR: f32 = 278.0;
const STEP: f32 = 10.6;
/// шаг раздачи и время одной карты
const DEAL: f32 = 0.025;
const FLY: f32 = 0.24;

fn high(mode: &Mode) -> f32 {
    match mode {
        Mode::Work { .. } => 60.0,
        Mode::Err { .. } => 64.0,
        _ => 46.0,
    }
}

/// плашка высотой h: за выбранной картой, под тем же углом
fn slab(c: Corner, h: f32) -> Tilt {
    // у края плашка лежит ровно, шириной от карты
    let (x, y) = c.pos(45.0, if c.mid { 230.0 + WIDE / 2.0 } else { 238.0 + h / 2.0 });
    Tilt::new(x, y, WIDE, h, 22.0, c.rot(45.0))
}

/// под точкой ли плашка
pub fn over(c: Corner, s: &crate::shelf::Shelf, (x, y): (f64, f64)) -> bool {
    matches!(s.mode, Mode::Work { .. } | Mode::Done { .. } | Mode::Err { .. }) && slab(c, high(&s.mode)).holds(x as f32, y as f32)
}

/// место i-й маленькой карты из n: читаются слева направо у любого угла, сверху вниз — у края
pub fn slot(c: Corner, i: usize, n: usize) -> Tilt {
    let d = (i as f32 - (n as f32 - 1.0) / 2.0) * if c.mid { 12.5 } else { STEP };
    let th = 45.0 + if c.right || c.mid { d } else { -d };
    let (x, y) = c.pos(th, FAR);
    // у края лежат боком: надпись и так ровная
    let (w, h) = if c.mid { (MH, MW) } else { (MW, MH) };
    Tilt::new(x, y, w as f32, h as f32, 12.0, c.rot(th))
}

/// что написано на карте формата
fn label(f: &str, st: &State) -> String {
    match f {
        crate::shelf::SMALL => crate::i18n::tr("сжать").into(),
        f if f.starts_with("plugin:") => crate::plugins::file_action_name(st, f),
        f => f.into(),
    }
}

/// Лицо маленькой карты, вдвое крупнее. Надпись идёт вдоль карты — туда, где она не вверх ногами
fn mini(ui: &mut Ui, f: &str, hot: bool, ang: f32, flat_on: bool) -> crate::gfx::Img {
    let (w, h) = (MH * 2, MW * 2);
    let flat = cardfan::offscreen(ui, w, h, |ui| {
        let t = ui.t;
        let all = R::new(0, 0, w, h);
        let (back, ink) = if hot { (t.red, t.on_accent) } else { (t.surface_hi, t.text_hi) };
        ui.cv.fill(all, back.alpha(1.0));
        // длинное имя действия — мельче, а совсем длинное обрежется
        let face = if ui.f.width(px(32), f) > w - 12 { px(26) } else { px(32) };
        if ui.f.width(face, f) > w - 12 {
            ui.cv.text_in(ui.f, face, all.inset(8), f, ink);
        } else {
            ui.cv.text_center(ui.f, face, all, f, ink);
        }
    });
    if flat_on {
        return flat;
    }
    let mut px = vec![0u32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let (tx, ty) = if ang < 0.0 { (h - 1 - y, x) } else { (y, w - 1 - x) };
            px[(ty * h + tx) as usize] = flat.px[(y * w + x) as usize];
        }
    }
    crate::gfx::Img { w: h, h: w, px }
}

/// маленькая карта с центром at
fn put(ui: &mut Ui, c: Corner, f: &str, hot: bool, at: (f32, f32), scale: f32, ang: f32, alpha: f32) {
    let face = mini(ui, f, hot, ang, c.mid);
    let (w, h) = if c.mid { (MH, MW) } else { (MW, MH) };
    let t = Tilt::new(at.0, at.1, w as f32 * scale, h as f32 * scale, 12.0 * scale, ang);
    let shade = ui.t.shade.alpha(0.35 * alpha);
    ui.cv.tilt_shadow(&Tilt { cy: t.cy + 3.0, ..t }, 6.0, shade, None);
    ui.cv.tilt(&t, TiltFill::Img(&face, 1.0), alpha, None);
}

fn between(a: (f32, f32), b: (f32, f32), k: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k)
}

/// Нарисовать всплывашку; возвращает, где она ловит мышь
pub fn draw(ui: &mut Ui, st: &State, c: Corner) -> Vec<R> {
    let s = &st.shelf;
    let (kk, kh) = (crate::motion::key(0x5e1f, 3), crate::motion::key(0x5e1f, 4));
    if s.mode == Mode::Fan || s.pull.is_some() || s.room() {
        s.motion.forget(kk);
        s.motion.forget(kh);
        return vec![];
    }
    let formats = s.items.get(s.cur).map(|p| crate::shelf::offers(st, p)).unwrap_or_default();
    let n = formats.len();
    let secs = s.since.map_or(9.0, |x| x.elapsed().as_secs_f32());
    let secs = if st.animations() { secs / st.set.anim_speed.max(0.1) / crate::debug::slow() } else { 9.0 };
    if s.mode == Mode::Pick && n > 0 {
        s.motion.forget(kk);
        s.motion.forget(kh);
        return deal(ui, st, c, &formats, secs);
    }
    let want = high(&s.mode);
    let h = s.motion.one(ui, st, kh, want, want, CALM);
    let k = s.motion.one(ui, st, kk, 0.0, 1.0, LIVELY);
    let full = slab(c, h);
    // вырастает от карты
    let axis = cardfan::axis(&full, c);
    let (grow, back) = (0.6 + 0.4 * k, 26.0 * (1.0 - k));
    let p = Tilt::new(full.cx - axis.0 * back, full.cy - axis.1 * back, full.w * grow, full.h * grow, full.rad * grow, full.ang);
    let name = |p: &std::path::Path| p.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    let (mut ink, mut sub, mut bar) = (ui.t.text, None, None);
    let mut link = Some(("показать", FanAct::Show));
    let title = match &s.mode {
        Mode::Work { to, k: done, .. } => {
            link = Some(("отмена", FanAct::Cancel));
            bar = Some(s.motion.one(ui, st, crate::motion::key(0x5e1f, 2), 0.0, *done, QUICK).clamp(0.0, 1.0));
            if *to == crate::shelf::SMALL || to.starts_with("plugin:") { label(to, st) } else { crate::tf!("в {}", "to {}", to) }
        }
        Mode::Done { out: file, .. } => name(file),
        Mode::Err { text, .. } => {
            (ink, link, sub) = (ui.t.alert, None, Some(text.clone()));
            (ui.tr)("не вышло").to_string()
        }
        _ => s.items.get(s.cur).map(|p| name(p)).unwrap_or_default(),
    };
    // всё, что на плашке, — вдвое крупнее на своём холсте, потом под углом
    let (w, hh) = (WIDE as i32 * 2, (h * 2.0).round() as i32);
    let lw = link.map_or(0, |l| ui.w(px(28), l.0));
    // ссылка на экране: её середина, повёрнутая вместе с плашкой
    let at = |x: f32, y: f32| {
        let (sin, cos) = full.ang.sin_cos();
        (full.cx + x * cos - y * sin, full.cy + x * sin + y * cos)
    };
    let mid = at(WIDE / 2.0 - 16.0 - lw as f32 / 4.0, 23.0 - h / 2.0);
    let near = Tilt::new(mid.0, mid.1, lw as f32 / 2.0 + 20.0, 32.0, 8.0, full.ang);
    let hot = ui.ptr.is_some_and(|(x, y)| near.holds(x as f32, y as f32));
    let face = cardfan::offscreen(ui, w, hh, |ui| {
        let t = ui.t;
        ui.cv.fill(R::new(0, 0, w, hh), t.surface.alpha(1.0));
        ui.cv.text_in(ui.f, px(28), R::new(32, 20, w - 64 - lw - if lw > 0 { 16 } else { 0 }, 52), &title, ink);
        if let Some((text, _)) = link {
            ui.text_in(px(28), R::new(w - 32 - lw, 20, lw + 4, 52), text, if hot { t.text_hi } else { t.text_dim });
        }
        if let Some(sub) = &sub {
            ui.cv.text_in(ui.f, px(26), R::new(32, 68, w - 64, 44), sub, t.alert);
        }
        if let Some(done) = bar {
            let r = R::new(32, 84, w - 64, 12);
            ui.cv.smooth_rect(r, 6.0, t.surface_hi.alpha(1.0), CLEAR, 0.0);
            let fill = (r.w as f32 * done).round() as i32;
            if fill > 0 {
                ui.cv.smooth_rect(R::new(r.x, r.y, fill.max(12), 12), 6.0, t.red, CLEAR, 0.0);
            }
        }
    });
    let a = k.clamp(0.0, 1.0);
    let shade = ui.t.shade.alpha(0.45 * a);
    ui.cv.tilt_shadow(&Tilt { cy: p.cy + 8.0, ..p }, 17.0, shade, None);
    ui.cv.tilt(&p, TiltFill::Img(&face, 1.0), a * 0.98, None);
    if let Some((_, act)) = link {
        ui.zone(near.bounds(0.0), Act::Fan(act), Cur::Pointer);
    }
    if matches!(s.mode, Mode::Work { .. }) && secs < 0.32 {
        gather(ui, st, c, &formats, secs);
    }
    vec![full.bounds(0.0)]
}

fn chosen_card(c: Corner) -> Tilt {
    cardfan::tilt(c, 45.0, 176.0, 1.06)
}

/// раздача: карты вылетают из выбранной и ложатся дугой; под курсором — приподнимается
fn deal(ui: &mut Ui, st: &State, c: Corner, formats: &[&'static str], secs: f32) -> Vec<R> {
    let s = &st.shelf;
    let card = chosen_card(c);
    let n = formats.len();
    let mut input = vec![];
    let hot = ui.ptr.and_then(|(x, y)| (0..n).rev().find(|i| slot(c, *i, n).holds(x as f32, y as f32))).or(s.hot);
    for (i, f) in formats.iter().enumerate() {
        let to = slot(c, i, n);
        input.push(to.bounds(6.0));
        let o = out((secs - i as f32 * DEAL) / FLY);
        if o <= 0.0 {
            continue;
        }
        let over = o > 0.6 && hot == Some(i);
        let up = s.motion.one(ui, st, crate::motion::key(0x5e20, i as u32), 0.0, if over { 1.0 } else { 0.0 }, QUICK);
        let axis = cardfan::axis(&to, c);
        let at = between((card.cx, card.cy), (to.cx + axis.0 * 7.0 * up, to.cy + axis.1 * 7.0 * up), o);
        put(ui, c, &label(f, st), over, at, 0.5 + 0.5 * o + 0.06 * up, card.ang + (to.ang - card.ang) * o, (o * 2.0).min(1.0));
        if o > 0.6 {
            let (w, h) = if c.mid { (56, 46) } else { (46, 50) };
            ui.zone(R::new(to.cx as i32 - w / 2, to.cy as i32 - h / 2, w, h), Act::Fan(FanAct::Format(i)), Cur::Pointer);
        }
    }
    ui.anim |= secs < n as f32 * DEAL + FLY;
    input
}

/// выбранная влетает в карту файла, остальные складываются туда же
fn gather(ui: &mut Ui, st: &State, c: Corner, formats: &[&'static str], secs: f32) {
    let card = chosen_card(c);
    for (i, f) in formats.iter().enumerate() {
        let chosen = st.shelf.chosen == Some(i);
        let e = out(secs / if chosen { 0.3 } else { 0.2 });
        let from = slot(c, i, formats.len());
        let at = between((from.cx, from.cy), (card.cx, card.cy), e);
        let (scale, alpha) = if chosen { (1.0 - 0.3 * e, 1.0 - e * e * e) } else { (1.0 - 0.5 * e, 1.0 - e) };
        if alpha > 0.01 {
            put(ui, c, &label(f, st), chosen, at, scale, from.ang + (card.ang - from.ang) * e, alpha);
        }
    }
    ui.anim = true;
}
