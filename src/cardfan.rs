//! Полка-веер из угла экрана: геометрия, движение и рисование карт. Что лежит на полке и что с этим
//! делают — shelf.rs, всплывашка с форматами — fan_pop.rs.
//!
//! Всё считается в полярных координатах вокруг угла: th — градусы от горизонтального края внутрь
//! экрана, r — расстояние центра карты от угла. Четыре угла — одно и то же, отражённое.

use crate::app::State;
use crate::font::px;
use crate::gfx::{Canvas, Half, Img, Tilt, TiltFill, C, R};
use crate::motion::{Feel, CALM, LIVELY, QUICK};
use crate::shelf::{Kind, Mode, Slide};
use crate::theme::CLEAR;
use crate::ui::Ui;
use std::path::Path;
use std::rc::Rc;

/// карта
pub const CW: f32 = 76.0;
pub const CH: f32 = 98.0;
pub const RAD: f32 = 15.0;
/// поверхность: хватает на веер, имя и самую высокую всплывашку
pub const W: i32 = 460;
pub const H: i32 = 430;
/// угол, что ловит мышь, пока веер спрятан
pub const HOT: i32 = 14;
/// а у раскрытой — вся середина веера у самого угла
const NEAR: i32 = 96;
/// шаг веера в градусах и радиус
pub const STEP: f32 = 19.0;
pub const R_FAN: f32 = 156.0;
/// столько курсор ведёт карту, пока та не вышла из веера целиком
pub const PULL: f32 = 44.0;
/// а она сама за это время уезжает на столько
pub const AWAY: f32 = 58.0;
/// на столько градусов расступаются соседи вынутой
const APART: f32 = 5.0;
/// дуги режимов у самого угла: радиус, толщина, края нижней в градусах
const ARC: f32 = 82.0;
const THICK: f32 = 6.0;
const SPAN: (f32, f32) = (9.0, 41.0);
/// холсты лиц карт — вдвое крупнее карты: наклон выбирается из них без ступенек
pub const FACE_W: i32 = 152;
pub const FACE_H: i32 = 196;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Corner {
    pub right: bool,
    pub bottom: bool,
}

impl Corner {
    pub fn of(id: &str) -> Corner {
        Corner { right: id.ends_with('r'), bottom: id.starts_with('b') }
    }

    /// сам угол на поверхности
    pub fn at(&self) -> (f32, f32) {
        (if self.right { W as f32 } else { 0.0 }, if self.bottom { H as f32 } else { 0.0 })
    }

    /// точка веера на поверхности
    pub fn pos(&self, th: f32, r: f32) -> (f32, f32) {
        let (s, c) = th.to_radians().sin_cos();
        let (x, y) = self.at();
        (x + if self.right { -c } else { c } * r, y + if self.bottom { -s } else { s } * r)
    }

    /// наклон карты (радианы, по часовой): у нижних углов верх смотрит от угла, у верхних — низ,
    /// так что картинка никогда не стоит вверх ногами
    pub fn rot(&self, th: f32) -> f32 {
        let (s, c) = th.to_radians().sin_cos();
        let x = if self.right { -c } else { c };
        let y = if self.bottom { -s } else { s };
        if self.bottom { x.atan2(-y) } else { (-x).atan2(y) }
    }

    /// прямоугольник со стороной side×side в самом углу
    pub fn square(&self, side: i32) -> R {
        R::new(if self.right { W - side } else { 0 }, if self.bottom { H - side } else { 0 }, side, side)
    }
}

/// чем занят веер
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// спрятан в угол
    Rest,
    /// несут файл: карты расступаются
    Incoming,
    Fan,
    /// выбрана карта (и конвертация, и ошибка)
    Big,
    /// готовый файл рядом с исходным: второй — новый
    Done(usize),
}

/// где и какая карта
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub th: f32,
    pub r: f32,
    pub scale: f32,
    pub show: bool,
    /// затемнение соседей выбранной
    pub dim: f32,
    pub z: i32,
}

fn in_view(th: f32) -> bool {
    th > -8.0 && th < 98.0
}

/// докуда крутится веер: любая карта встаёт в середину
pub fn limits(n: usize) -> (f32, f32) {
    (0.0, n.saturating_sub(1) as f32)
}

pub fn place(phase: Phase, i: usize, off: f32, sel: usize, hover: Option<usize>) -> Place {
    let d = i as f32 - off;
    let z = 10 + i as i32;
    let p = |th: f32, r: f32| Place { th, r, scale: 1.0, show: in_view(th), dim: 0.0, z };
    match phase {
        Phase::Rest => {
            Place { show: false, ..p(45.0 + d.clamp(-3.0, 3.0) * 11.0, -70.0) }
        }
        Phase::Incoming => {
            // посередине — проход для нового листа
            let th = if d >= 0.0 { 74.0 + d * 11.0 } else { 27.0 + d * 11.0 };
            Place { show: (-3.0..2.5).contains(&d), z: 10 - d.abs().round() as i32, ..p(th, 144.0) }
        }
        Phase::Fan => {
            let th = 45.0 + d * STEP;
            if hover == Some(i) {
                Place { scale: 1.08, z: 40, ..p(th, 176.0) }
            } else {
                p(th, R_FAN)
            }
        }
        Phase::Big => {
            if i == sel {
                return Place { scale: 1.06, z: 40, show: true, ..p(45.0, 176.0) };
            }
            let k = i as f32 - sel as f32;
            Place { dim: 0.55, ..p(45.0 + k * STEP, 150.0) }
        }
        Phase::Done(new) => {
            if i == new {
                return Place { z: 41, show: true, ..p(34.0, 180.0) };
            }
            if i == sel {
                return Place { z: 40, show: true, ..p(56.0, 176.0) };
            }
            // новая карта в счёт не идёт: остальные стоят по старым местам и чуть расступаются
            let at = if i > new { i - 1 } else { i };
            let was = if sel > new { sel - 1 } else { sel };
            let k = at as f32 - was as f32;
            Place { dim: 0.55, ..p(45.0 + k * STEP + 11.0 * k.signum(), 150.0) }
        }
    }
}

/// карта на поверхности
pub fn tilt(c: Corner, th: f32, r: f32, scale: f32) -> Tilt {
    let (x, y) = c.pos(th, r);
    Tilt::new(x, y, CW * scale, CH * scale, RAD * scale, c.rot(th))
}

/// Какая карта под точкой. Берутся места без наведения (и выехавшая — где она сейчас): иначе
/// карта выезжала бы из-под курсора и тут же возвращалась
pub fn hit(c: Corner, phase: Phase, n: usize, off: f32, sel: usize, was: Option<usize>, (x, y): (f64, f64)) -> Option<usize> {
    let (x, y) = (x as f32, y as f32);
    if let Some(i) = was.filter(|i| *i < n && phase == Phase::Fan) {
        let p = place(phase, i, off, sel, Some(i));
        if p.show && tilt(c, p.th, p.r, p.scale).holds(x, y) {
            return Some(i);
        }
    }
    (0..n)
        .filter_map(|i| {
            let p = place(phase, i, off, sel, None);
            (p.show && tilt(c, p.th, p.r, p.scale).holds(x, y)).then_some((p.z, i))
        })
        .max()
        .map(|p| p.1)
}

// ── лицо карты ──────────────────────────────────────────────────────────────

fn glyph(k: Kind) -> &'static str {
    match k {
        Kind::Video => "play",
        Kind::Image => "image",
        Kind::Audio => "music",
        Kind::Other => "text",
    }
}

/// нарисовать на своём холсте w×h теми же шрифтами и значками
pub fn offscreen(ui: &mut Ui, w: i32, h: i32, draw: impl FnOnce(&mut Ui)) -> Img {
    let mut buf = vec![0u32; (w * h) as usize];
    {
        let mut other = Ui {
            cv: Canvas::new(&mut buf, w, h),
            f: &mut *ui.f,
            ic: &mut *ui.ic,
            t: ui.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: ui.tr,
        };
        draw(&mut other);
    }
    Img { w, h, px: buf }
}

/// Лицо карты: превью (или крупный значок) и метка формата в дальнем от края экрана углу
pub fn face(ui: &mut Ui, ext: &str, kind: Kind, thumb: Option<&Img>, chip: bool, c: Corner) -> Img {
    offscreen(ui, FACE_W, FACE_H, |ui| {
        let t = ui.t;
        let all = R::new(0, 0, FACE_W, FACE_H);
        match thumb {
            Some(img) => {
                ui.cv.fill(all, t.surface_hi.alpha(1.0));
                // прозрачная картинка ложится на карту, а не просвечивает насквозь
                ui.cv.image(img, 0, 0, 1.0);
            }
            None => {
                ui.cv.fill(all, t.surface_hi.alpha(1.0));
                ui.cv.icon_px(glyph(kind), FACE_W / 2 - 40, FACE_H / 2 - 40, 80, t.text_hi);
            }
        }
        if chip && !ext.is_empty() {
            let name: String = ext.chars().take(5).collect();
            let face = px(20);
            let w = ui.w(face, &name) + 28;
            let x = if c.right { 16 } else { FACE_W - 16 - w };
            let y = if c.bottom { 16 } else { FACE_H - 16 - 32 };
            let r = R::new(x, y, w, 32);
            ui.cv.smooth_rect(r, 16.0, t.bg.alpha(0.85), CLEAR, 0.0);
            ui.cv.text_center(ui.f, face, r, &name, t.text);
        }
    })
}

/// картинка под курсором: тот же лист того же размера, с тенью. Возвращает и поле вокруг листа
pub const PAD: i32 = 24;

pub fn icon(ui: &mut Ui, face: &Img) {
    let t = Tilt::new(PAD as f32 + CW / 2.0, PAD as f32 + CH / 2.0, CW, CH, RAD, 0.0);
    sheet(ui, &t, face, 1.0, 0.0);
}

fn shadow(ui: &mut Ui, t: &Tilt, k: f32) {
    let under = Tilt { cy: t.cy + 7.0, ..*t };
    ui.cv.tilt_shadow(&under, 13.0, ui.t.shade.alpha(0.42 * k), None);
}

/// лист (или целая карта) с тенью
fn sheet(ui: &mut Ui, t: &Tilt, face: &Img, alpha: f32, dim: f32) {
    shadow(ui, t, alpha);
    ui.cv.tilt(t, TiltFill::Img(face, 1.0 - dim), alpha, None);
}

/// Где вынимаемая карта. k — насколько вышла (1 — вся, больше — отлетела дальше), lat — увод в
/// сторону. По дороге она выпрямляется и становится обычного размера
pub fn leaving(card: &Tilt, c: Corner, k: f32, lat: f32) -> Tilt {
    let axis = axis(card, c);
    let flat = k.clamp(0.0, 1.0);
    let d = AWAY * k.max(0.0).powf(1.2);
    let scale = card.w / CW;
    let scale = scale + (1.0 - scale) * flat;
    let (x, y) = (card.cx + axis.0 * d - axis.1 * lat, card.cy + axis.1 * d + axis.0 * lat);
    Tilt::new(x, y, CW * scale, CH * scale, RAD * scale, card.ang * (1.0 - flat))
}

/// от угла вдоль карты
pub fn axis(card: &Tilt, c: Corner) -> (f32, f32) {
    let (s, co) = card.ang.sin_cos();
    if c.bottom { (s, -co) } else { (-s, co) }
}

// ── рисование ───────────────────────────────────────────────────────────────

/// ключ пружины: монитор, угол и файл
fn spring_key(out: &str, p: &Path) -> u64 {
    let h = hikari_px::fnv(hikari_px::fnv(hikari_px::FNV0, out.as_bytes()), p.as_os_str().as_encoded_bytes());
    crate::motion::key(0x5e1f, (h ^ (h >> 32)) as u32)
}

/// [угол, радиус, масштаб×100, видимость×100]
fn glide(ui: &mut Ui, st: &State, key: u64, to: [f32; 4], feel: Feel) -> [f32; 4] {
    // новая карта раскрывается из самого угла
    st.shelf.motion.rect(ui, st, key, [45.0, 0.0, 100.0, 0.0], to, feel)
}

fn ghost(ui: &mut Ui, t: &Tilt, k: f32) {
    let th = ui.t;
    shadow(ui, t, 0.6 * k);
    ui.cv.tilt(t, TiltFill::Color(th.surface.alpha(0.88)), k, None);
    ui.cv.tilt_ring(t, 1.5, th.text_faint.alpha(k), 9.0);
}

/// подпись капсулой поверх обоев
fn tag(ui: &mut Ui, at: (f32, f32), text: &str, k: f32) {
    let t = ui.t;
    let w = (ui.w(px(14), text) + 22).min(220);
    let x = (at.0 as i32 - w / 2).clamp(2, W - w - 2);
    let y = (at.1 as i32 - 13).clamp(2, H - 28);
    let r = R::new(x, y, w, 26);
    let old = ui.cv.opacity;
    ui.cv.opacity = old * k;
    ui.cv.smooth_rect(r, 13.0, t.surface.alpha(0.96), CLEAR, 0.0);
    let inner = R::new(r.x + 11, r.y, r.w - 22, r.h);
    // длинное имя обрезается многоточием, короткое стоит посередине
    if ui.f.width(px(14), text) <= inner.w {
        ui.cv.text_center(ui.f, px(14), inner, text, t.text);
    } else {
        ui.cv.text_in(ui.f, px(14), inner, text, t.text);
    }
    ui.cv.opacity = old;
}

/// мягкая тень вокруг угла под раскрытым веером, чтобы карты читались на светлых обоях
fn glow(ui: &mut Ui, c: Corner, k: f32) {
    if k <= 0.01 {
        return;
    }
    let (cx, cy) = c.at();
    let base = ui.t.shade;
    // ступени альфы считаются один раз: пиксель берёт готовый цвет по квадрату расстояния
    const N: usize = 128;
    const FAR: f32 = 380.0;
    let lut: [u32; N] = std::array::from_fn(|i| {
        let d = (i as f32 / (N - 1) as f32).sqrt();
        base.alpha(0.38 * k * (1.0 - d) * (1.0 - d)).premul()
    });
    let (ox, oy) = (ui.cv.ox, ui.cv.oy);
    for y in 0..ui.cv.h {
        let dy = y as f32 + 0.5 - cy - oy as f32;
        let row = &mut ui.cv.buf[(y * ui.cv.w) as usize..((y + 1) * ui.cv.w) as usize];
        for (x, p) in row.iter_mut().enumerate() {
            let dx = x as f32 + 0.5 - cx - ox as f32;
            let q = (dx * dx + dy * dy) / (FAR * FAR);
            if q < 1.0 {
                *p = crate::gfx::over(*p, lut[(q * (N - 1) as f32) as usize]);
            }
        }
    }
}

/// Нарисовать полку монитора; возвращает, где ловить мышь
pub fn draw(ui: &mut Ui, st: &State, out: &str) -> Vec<R> {
    let s = &st.shelf;
    let c = Corner::of(&st.set.shelf_corner);
    let open = s.open_on(out);
    let mut input = vec![];
    let phase = if open { s.phase() } else { Phase::Rest };
    let n = s.items.len();

    // веер крутится пружиной: колесо меняет цель, а не место
    let target = if open && !matches!(phase, Phase::Big | Phase::Done(_)) { s.off } else { s.sel_off() };
    let off = if open { st.shelf.motion.one(ui, st, crate::motion::key(0x5e1f, 1), target, target, CALM) } else { s.off };

    let shade = st.shelf.motion.one(ui, st, spring_key(out, Path::new("glow")), 0.0, if open { 1.0 } else { 0.0 }, QUICK);
    glow(ui, c, shade);

    // вынимаемая карта остаётся выехавшей, как под курсором
    let held = s.pull.as_ref().map(|q| &q.path).or(s.carried.as_ref()).filter(|_| open);
    let held = held.and_then(|p| s.items.iter().position(|x| x == p));
    let hover = match phase {
        Phase::Fan => held.or_else(|| s.hovered(c, out)),
        _ => None,
    };
    // место вынутой: соседи чуть расступаются
    let gap = held.filter(|_| matches!(phase, Phase::Fan));
    let spread = |i: usize, p: Place| match gap {
        Some(g) if i != g => Place { th: p.th + APART * (i as f32 - g as f32).signum(), ..p },
        _ => p,
    };
    // порядок: дальние сначала; та, что в пути, — поверх соседей
    let moving = |i: usize| s.slide.as_ref().is_some_and(|q| q.path == s.items[i] && q.k(st) > 0.001);
    let mut order: Vec<(i32, usize)> = (0..n).map(|i| (if moving(i) { 45 } else { place(phase, i, off, s.cur, hover).z }, i)).collect();
    order.sort_unstable();
    let feel = if phase == Phase::Rest { CALM } else { LIVELY };
    // пока колода меняется, старая складывается в угол
    let folding = open && s.folding();
    for (_, i) in order {
        let p = spread(i, place(phase, i, off, s.cur, hover));
        let path = &s.items[i];
        let key = spring_key(out, path);
        // ту, что сейчас тянут, несут или возвращают
        let pulling = s.pull.as_ref().filter(|q| open && q.path == *path);
        let slide = s.slide.as_ref().filter(|q| q.path == *path);
        let carried = s.carried.as_deref() == Some(path.as_path());
        let show = p.show && !folding;
        let at = glide(ui, st, key, [p.th, if folding { 0.0 } else { p.r }, p.scale * 100.0, if show { 100.0 } else { 0.0 }], feel);
        let (th, r, scale, alpha) = (at[0], at[1], at[2] / 100.0, (at[3] / 100.0).clamp(0.0, 1.0));
        if alpha <= 0.01 {
            continue;
        }
        let card = tilt(c, th, r, scale);
        let chip = phase != Phase::Rest;
        let face = s.face(ui, path, chip, c);
        // в input — куда карта встанет: область не меняется каждый кадр
        if show {
            input.push(tilt(c, p.th, p.r, p.scale).bounds(0.0));
        }
        let old = ui.cv.opacity;
        ui.cv.opacity = old * alpha;
        if let Some(q) = pulling {
            sheet(ui, &leaving(&card, c, q.k, q.lat), &face, 1.0, 0.0);
        } else if let Some(k) = slide.map(|q| q.k(st)).filter(|k| *k > 0.001) {
            ui.anim = true;
            sheet(ui, &leaving(&card, c, k, 0.0), &face, 1.0, p.dim);
        } else if !carried {
            sheet(ui, &card, &face, 1.0, p.dim);
        }
        if open && i == s.cur {
            progress(ui, st, &card, c);
        }
        ui.cv.opacity = old;
    }

    if folding {
        // файл над веером не должен из него выпасть, пока колода меняется
        return vec![c.square(if s.room() { 300 } else { NEAR })];
    }

    // место под файл, что несут или качают
    if open && s.room() {
        let gap = tilt(c, 48.0, 144.0, 1.0);
        let k = st.shelf.motion.one(ui, st, spring_key(out, Path::new("room")), 0.0, 1.0, LIVELY);
        ghost(ui, &Tilt { w: CW * k, h: CH * k, ..gap }, k.clamp(0.0, 1.0));
        ui.cv.icon_px("plus", gap.cx as i32 - 12, gap.cy as i32 - 12, 24, ui.t.text_dim);
    } else {
        st.shelf.motion.forget(spring_key(out, Path::new("room")));
    }

    if open && n == 0 && !s.room() {
        let (x, y) = c.pos(45.0, R_FAN);
        let card = Tilt::new(x, y, 112.0, 130.0, 20.0, 0.0);
        ghost(ui, &card, 1.0);
        input.push(card.bounds(0.0));
        let empty = if s.clips { ["записей", "пока нет", ""] } else { ["перетащи", "сюда", "файлы"] };
        for (j, line) in empty.iter().enumerate() {
            let r = R::new(card.bounds(0.0).x, y as i32 - 30 + j as i32 * 20, 112, 20);
            ui.text_center(px(14), r, line, ui.t.text_dim);
        }
    }

    // имя: под курсором, а без него — той, что посередине
    if open && phase == Phase::Fan && n > 0 && held.is_none() {
        let i = hover.unwrap_or((off.round().max(0.0) as usize).min(n - 1));
        let name = s.items[i].file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let th = (45.0 + (i as f32 - off) * STEP).clamp(14.0, 76.0);
        // выехавшей карте имя уступает место
        let far = st.shelf.motion.one(ui, st, crate::motion::key(0x5e1f, 5), 252.0, if hover.is_some() { 282.0 } else { 252.0 }, QUICK);
        tag(ui, c.pos(th, far), &name, 1.0);
    }

    // «файлы / снятое»
    if open && two_pages(s) {
        pages(ui, st, c);
    }

    if open {
        input.extend(crate::fan_pop::draw(ui, st, c));
    }

    if open && s.room() {
        input.push(c.square(300));
    }
    // у раскрытой угол шире: курсор, что ждал на кончиках, не должен считаться ушедшим — иначе
    // закрылась бы и раскрылась снова
    input.push(c.square(if open { NEAR } else { HOT }));
    // лист над веером: здесь его видно поверх карт, дальше — несёт композитор. Область шире карт:
    // пока лист их касается, вести его надо самим
    let near = if open && s.carried.is_some() { 56 } else { 0 };
    if let Some((path, (grip, at))) = s.carried.as_ref().filter(|_| open).zip(s.carry) {
        let face = s.face(ui, path, true, c);
        sheet(ui, &Tilt::new(at.0 - grip.0, at.1 - grip.1, CW, CH, RAD, 0.0), &face, 1.0, 0.0);
    }
    let screen = R::new(0, 0, W, H);
    input.iter().map(|r| r.inset(-near).inter(&screen)).filter(|r| !r.empty()).collect()
}

/// доля конвертации прямо на карте: заливка поднимается от угла
fn progress(ui: &mut Ui, st: &State, card: &Tilt, c: Corner) {
    let Mode::Work { k, .. } = &st.shelf.mode else { return };
    let k = st.shelf.motion.one(ui, st, crate::motion::key(0x5e1f, 2), 0.0, *k, QUICK).clamp(0.0, 1.0);
    let axis = axis(card, c);
    let limit = axis.0 * card.cx + axis.1 * card.cy - card.h / 2.0 + card.h * k;
    ui.cv.tilt(card, TiltFill::Color(C(0x46ff_ffff)), 1.0, Some(Half { nx: -axis.0, ny: -axis.1, at: -limit }));
    let text = format!("{} %", (k * 100.0).round() as i32);
    let w = ui.w(px(16), &text) + 20;
    let r = R::new(card.cx as i32 - w / 2, card.cy as i32 - 13, w, 26);
    ui.cv.smooth_rect(r, 13.0, ui.t.bg.alpha(0.82), CLEAR, 0.0);
    ui.cv.text_center(ui.f, px(16), r, &text, ui.t.text);
}

/// есть ли на что переключать
fn two_pages(s: &crate::shelf::Shelf) -> bool {
    s.clips || !s.other.is_empty()
}

/// края дуги страницы в градусах: «файлы» — нижняя, «снятое» — верхняя
fn span(c: Corner, clips: bool) -> (f32, f32) {
    // у верхних углов ниже на экране та, что дальше от горизонтального края
    if c.bottom != clips { SPAN } else { (90.0 - SPAN.1, 90.0 - SPAN.0) }
}

/// дуга режима под точкой
pub fn page_at(c: Corner, s: &crate::shelf::Shelf, (x, y): (f64, f64)) -> Option<bool> {
    let (cx, cy) = c.at();
    let (dx, dy) = ((x as f32 - cx).abs(), (y as f32 - cy).abs());
    let r = dx.hypot(dy);
    if !two_pages(s) || !(ARC - 22.0..ARC + 18.0).contains(&r) {
        return None;
    }
    let th = dy.atan2(dx).to_degrees();
    [false, true].into_iter().find(|p| {
        let (a, b) = span(c, *p);
        (a - 4.0..b + 4.0).contains(&th)
    })
}

/// переключатель страниц: две дуги у самого угла, открытая — яркая
fn pages(ui: &mut Ui, st: &State, c: Corner) {
    let s = &st.shelf;
    let over = s.ptr.as_ref().and_then(|p| page_at(c, s, (p.1, p.2)));
    // несут файл — он всё равно ляжет в «файлы»
    let now = s.clips && !s.room();
    for clips in [false, true] {
        let n = clips as u32;
        let lit = st.shelf.motion.one(ui, st, crate::motion::key(0x5e21, n), 0.0, if clips == now { 1.0 } else { 0.0 }, CALM);
        let hot = st.shelf.motion.one(ui, st, crate::motion::key(0x5e22, n), 0.0, if over == Some(clips) { 1.0 } else { 0.0 }, QUICK);
        let ink = ui.t.text_hi.alpha(0.28 + 0.14 * hot + (0.72 - 0.14 * hot) * lit.clamp(0.0, 1.0));
        arc(ui, c, span(c, clips), THICK + 3.0 * hot, ink);
        if hot > 0.02 && s.pull.is_none() {
            let (a, b) = span(c, clips);
            tag(ui, c.pos((a + b) / 2.0, ARC - 34.0), (ui.tr)(if clips { "снятое" } else { "файлы" }), hot.clamp(0.0, 1.0));
        }
    }
}

/// дуга вокруг угла с круглыми концами
fn arc(ui: &mut Ui, c: Corner, (a, b): (f32, f32), thick: f32, ink: C) {
    let (cx, cy) = c.at();
    let end = |th: f32| (ARC * th.to_radians().cos(), ARC * th.to_radians().sin());
    let (p, q) = (end(a), end(b));
    let (lo, hi) = (a.to_radians(), b.to_radians());
    let (ox, oy) = (ui.cv.ox as f32, ui.cv.oy as f32);
    let reach = (ARC + thick) as i32 + 2;
    let area = c.square(reach);
    let k = ui.cv.opacity;
    for y in area.y.max(0)..area.bottom().min(ui.cv.h) {
        for x in area.x.max(0)..area.right().min(ui.cv.w) {
            let (dx, dy) = ((x as f32 + 0.5 - ox - cx).abs(), (y as f32 + 0.5 - oy - cy).abs());
            let th = dy.atan2(dx);
            let d = if th < lo {
                (dx - p.0).hypot(dy - p.1)
            } else if th > hi {
                (dx - q.0).hypot(dy - q.1)
            } else {
                (dx.hypot(dy) - ARC).abs()
            };
            let cover = (thick / 2.0 - d + 0.5).clamp(0.0, 1.0);
            if cover > 0.0 {
                let i = (y * ui.cv.w + x) as usize;
                ui.cv.buf[i] = crate::gfx::over(ui.cv.buf[i], ink.fade(cover * k).premul());
            }
        }
    }
}

/// лист только что принесли или вернули
impl Slide {
    /// сколько ещё вытянут
    pub fn k(&self, st: &State) -> f32 {
        if !st.animations() {
            return 0.0;
        }
        let t = self.at.elapsed().as_secs_f32() / (self.secs * st.set.anim_speed.max(0.1) * crate::debug::slow());
        self.from * (1.0 - t.clamp(0.0, 1.0)).powi(3)
    }
}

pub type Face = Rc<Img>;
