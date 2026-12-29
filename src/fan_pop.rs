//! Форматы — маленький веер вокруг выбранной карты: раздаются из неё по одной, выбранная влетает
//! обратно. Рядом с ней потом — плашка: ход, «готово» или ошибка.

use crate::app::State;
use crate::cardfan::{self, Corner};
use crate::font::{px, PX};
use crate::gfx::{Tilt, TiltFill, C, R};
use crate::motion::{out, CALM, LIVELY, QUICK};
use crate::shelf::{FanAct, Mode};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

pub const WIDE: i32 = 212;
/// маленькая карта формата
const MW: i32 = 46;
const MH: i32 = 60;
/// их дуга: радиус от угла экрана и шаг в градусах
const FAR: f32 = 278.0;
const STEP: f32 = 10.6;
const HEAD: i32 = 40;
/// шаг раздачи и время одной карты
const DEAL: f32 = 0.025;
const FLY: f32 = 0.24;

fn high(mode: &Mode) -> i32 {
    match mode {
        Mode::Pick => HEAD + 40,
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

/// место i-й маленькой карты из n: читаются слева направо у любого угла
pub fn slot(c: Corner, i: usize, n: usize) -> Tilt {
    let d = (i as f32 - (n as f32 - 1.0) / 2.0) * STEP;
    let th = 45.0 + if c.right { d } else { -d };
    let (x, y) = c.pos(th, FAR);
    Tilt::new(x, y, MW as f32, MH as f32, 12.0, c.rot(th))
}

/// что написано на карте формата
fn label(f: &str, st: &State) -> String {
    if f == crate::shelf::SMALL { crate::tf!("{} МБ", "{} MB", st.set.shelf_fit) } else { f.into() }
}

/// лицо маленькой карты, вдвое крупнее
fn mini(ui: &mut Ui, f: &str, hot: bool) -> crate::gfx::Img {
    cardfan::offscreen(ui, MW * 2, MH * 2, |ui| {
        let t = ui.t;
        let all = R::new(0, 0, MW * 2, MH * 2);
        let (back, ink) = if hot { (t.red, t.on_accent) } else { (t.surface_hi, t.text_hi) };
        ui.cv.fill(all, back.alpha(1.0));
        ui.cv.text_center(ui.f, px(if f.chars().count() > 4 { 25 } else { 30 }), all, f, ink);
    })
}

/// маленькая карта с центром at
fn put(ui: &mut Ui, f: &str, hot: bool, at: (f32, f32), scale: f32, ang: f32, alpha: f32) {
    let face = mini(ui, f, hot);
    let t = Tilt::new(at.0, at.1, MW as f32 * scale, MH as f32 * scale, 12.0 * scale, ang);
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

/// Нарисовать всплывашку; возвращает, где она ловит мышь
pub fn draw(ui: &mut Ui, st: &State, c: Corner) -> Vec<R> {
    let s = &st.shelf;
    let (kk, kh) = (crate::motion::key(0x5e1f, 3), crate::motion::key(0x5e1f, 4));
    if s.mode == Mode::Fan || s.pull.is_some() || s.room() {
        s.motion.forget(kk);
        s.motion.forget(kh);
        return vec![];
    }
    let formats = s.items.get(s.cur).map(|p| crate::shelf::formats(p, &st.set.shelf_formats)).unwrap_or_default();
    let n = formats.len();
    let secs = s.since.map_or(9.0, |x| x.elapsed().as_secs_f32());
    let secs = if st.animations() { secs / st.set.anim_speed.max(0.1) / crate::debug::slow() } else { 9.0 };
    if s.mode == Mode::Pick && n > 0 {
        s.motion.forget(kk);
        s.motion.forget(kh);
        return deal(ui, st, c, &formats, secs);
    }
    let want = high(&s.mode);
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

    let name = |p: &std::path::Path| p.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    let title = |ui: &mut Ui, text: &str, ink: C, right: i32| {
        ui.cv.text_in(ui.f, PX, R::new(p.x + 16, p.y + 10, p.w - 32 - right, 24), text, ink);
    };
    match &s.mode {
        Mode::Pick => {
            title(ui, &s.items.get(s.cur).map(|p| name(p)).unwrap_or_default(), t.text, 0);
            button(ui, R::new(p.x + 12, p.y + HEAD, p.w - 24, 30), "показать", FanAct::Show);
        }
        Mode::Work { to, k: done, .. } => {
            let cancel = ui.w(PX, "отмена");
            let to = if *to == crate::shelf::SMALL { crate::tf!("до {} МБ", "under {} MB", st.set.shelf_fit) } else { crate::tf!("в {}", "to {}", to) };
            title(ui, &to, t.text_hi, cancel + 8);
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

    ui.cv.opacity = old;
    if matches!(s.mode, Mode::Work { .. }) && secs < 0.32 {
        gather(ui, st, c, &formats, secs);
    }
    vec![full]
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
        put(ui, &label(f, st), over, at, 0.5 + 0.5 * o + 0.06 * up, card.ang + (to.ang - card.ang) * o, (o * 2.0).min(1.0));
        if o > 0.6 {
            ui.zone(R::new(to.cx as i32 - 23, to.cy as i32 - 25, 46, 50), Act::Fan(FanAct::Format(i)), Cur::Pointer);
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
            put(ui, &label(f, st), chosen, at, scale, from.ang + (card.ang - from.ang) * e, alpha);
        }
    }
    ui.anim = true;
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
