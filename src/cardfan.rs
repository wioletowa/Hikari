//! Полка-веер из угла экрана: геометрия, движение и рисование карт. Что лежит на полке и что с этим
//! делают — shelf.rs, всплывашка с форматами — fan_pop.rs.
//!
//! Всё считается в полярных координатах вокруг угла: th — градусы от горизонтального края внутрь
//! экрана, r — расстояние центра карты от угла. Четыре угла — одно и то же, отражённое. Середина
//! левого и правого края — те же градусы, но 45 там смотрит прямо внутрь экрана, а дуга пологая: её
//! центр за краем, карты стоят почти прямо и заходят под среднюю.

use crate::app::State;
use crate::font::px;
use crate::gfx::{Canvas, Img, Tilt, TiltFill, C, R};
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
/// поверхность угла: хватает на веер, имя и самую высокую всплывашку
const CORNER: (i32, i32) = (460, 430);
/// поверхность середины края
const SIDE: (i32, i32) = (460, 480);
/// угол, что ловит мышь, пока веер спрятан
const HOT: i32 = 14;
/// у середины края — узкая полоска вдоль него: под ней полосы прокрутки окон
const STRIP: (i32, i32) = (6, 160);
/// центр дуги у края — на столько за экраном
const BEYOND: f32 = 120.0;
/// и весь веер на столько ближе к краю, чем в углу
const CLOSER: f32 = 40.0;
/// шаг веера там — полкарты: соседи выглядывают из-под средней
const WIDER: f32 = 0.64;
/// наклоняются карты слабее, чем изгибается дуга
const LEAN: f32 = 0.5;
/// и к концам дуги мельчают: на столько с каждым шагом
const SHRINK: f32 = 0.12;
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
    /// не угол, а середина левого или правого края
    pub mid: bool,
}

impl Corner {
    pub fn of(id: &str) -> Corner {
        Corner { right: id.ends_with('r'), bottom: id.starts_with('b'), mid: id.len() == 1 }
    }

    /// размер поверхности
    pub fn size(&self) -> (i32, i32) {
        if self.mid { SIDE } else { CORNER }
    }

    /// сам угол (или середина края) на поверхности
    pub fn edge(&self) -> (f32, f32) {
        let (w, h) = self.size();
        let y = if self.mid { h / 2 } else if self.bottom { h } else { 0 };
        (if self.right { w as f32 } else { 0.0 }, y as f32)
    }

    /// центр дуги: угол экрана, а у края — точка далеко за ним
    pub fn at(&self) -> (f32, f32) {
        let (x, y) = self.edge();
        let far = if self.mid { BEYOND } else { 0.0 };
        (if self.right { x + far } else { x - far }, y)
    }

    /// сколько от центра дуги до её нулевого радиуса
    fn beyond(&self) -> f32 {
        if self.mid { BEYOND - CLOSER } else { 0.0 }
    }

    /// градусы веера — в настоящие радианы от горизонтали; у края вверх — минус
    fn real(&self, th: f32) -> f32 {
        if self.mid { ((th - 45.0) * WIDER).to_radians() } else { th.to_radians() }
    }

    /// и обратно: на каких градусах веера точка
    pub fn th(&self, x: f32, y: f32) -> f32 {
        let (cx, cy) = self.at();
        let dx = (x - cx).abs();
        if self.mid { (y - cy).atan2(dx).to_degrees() / WIDER + 45.0 } else { (y - cy).abs().atan2(dx).to_degrees() }
    }

    /// карта на этих градусах видна: по две с каждой стороны от средней
    fn in_view(&self, th: f32) -> bool {
        (th - 45.0).abs() < 53.0
    }

    /// точка веера на поверхности
    pub fn pos(&self, th: f32, r: f32) -> (f32, f32) {
        let (s, c) = self.real(th).sin_cos();
        let (x, y) = self.at();
        let r = r + self.beyond();
        (x + if self.right { -c } else { c } * r, y + if self.bottom { -s } else { s } * r)
    }

    /// наклон карты (радианы, по часовой): у нижних углов верх смотрит от угла, у верхних — низ,
    /// так что картинка никогда не стоит вверх ногами. У края средняя карта стоит прямо
    pub fn rot(&self, th: f32) -> f32 {
        if self.mid {
            return LEAN * if self.right { -self.real(th) } else { self.real(th) };
        }
        let (s, c) = th.to_radians().sin_cos();
        let x = if self.right { -c } else { c };
        let y = if self.bottom { -s } else { s };
        if self.bottom { x.atan2(-y) } else { (-x).atan2(y) }
    }

    /// что на мониторе ow×oh зовёт веер: сам угол или полоска посередине края
    pub fn calls(&self, (ow, oh): (i32, i32), x: f64, y: f64) -> bool {
        self.hot_on((ow, oh)).contains(x, y)
    }

    /// прямоугольник, что зовёт веер, на площади w×h, прижатой к тому же месту экрана
    pub fn hot_on(&self, (w, h): (i32, i32)) -> R {
        let (rw, rh) = if self.mid { STRIP } else { (HOT, HOT) };
        let y = if self.mid { (h - rh) / 2 } else if self.bottom { h - rh } else { 0 };
        R::new(if self.right { w - rw } else { 0 }, y, rw, rh)
    }

    /// он же на своей поверхности
    pub fn hot(&self) -> R {
        self.hot_on(self.size())
    }

    /// прямоугольник со стороной side×side в самом углу; у края — side в обе стороны от середины
    pub fn square(&self, side: i32) -> R {
        let (w, h) = self.size();
        let x = if self.right { w - side } else { 0 };
        if self.mid {
            let half = side.min(h / 2);
            return R::new(x, h / 2 - half, side, half * 2);
        }
        R::new(x, if self.bottom { h - side } else { 0 }, side, side)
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

/// докуда крутится веер: любая карта встаёт в середину
pub fn limits(n: usize) -> (f32, f32) {
    (0.0, n.saturating_sub(1) as f32)
}

pub fn place(c: Corner, phase: Phase, i: usize, off: f32, sel: usize, hover: Option<usize>) -> Place {
    let p = spot(c, phase, i, off, sel, hover);
    // у края ближе к середине — крупнее и поверх; выбранные и та, что под курсором, — как есть
    if !c.mid || p.z >= 40 {
        return p;
    }
    let far = (p.th - 45.0).abs() / STEP;
    Place { scale: p.scale * (1.0 - SHRINK * far), z: 30 - (far * 2.0).round() as i32, ..p }
}

fn spot(c: Corner, phase: Phase, i: usize, off: f32, sel: usize, hover: Option<usize>) -> Place {
    let d = i as f32 - off;
    let z = 10 + i as i32;
    let p = |th: f32, r: f32| Place { th, r, scale: 1.0, show: c.in_view(th), dim: 0.0, z };
    match phase {
        Phase::Rest => {
            Place { show: false, ..p(45.0 + d.clamp(-3.0, 3.0) * 11.0, -70.0) }
        }
        Phase::Incoming => {
            if c.mid {
                // целое место в ряду
                let th = 45.0 + STEP * if d >= 0.0 { d + 1.0 } else { d };
                return p(th, 150.0);
            }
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
            // у края обе стоят друг над другом целиком
            let off = if c.mid { 18.5 } else { 11.0 };
            if i == new {
                return Place { z: 41, show: true, ..p(45.0 - off, 180.0) };
            }
            if i == sel {
                return Place { z: 40, show: true, ..p(45.0 + off, 176.0) };
            }
            // новая карта в счёт не идёт: остальные стоят по старым местам и чуть расступаются
            let at = if i > new { i - 1 } else { i };
            let was = if sel > new { sel - 1 } else { sel };
            let k = at as f32 - was as f32;
            Place { dim: 0.55, ..p(45.0 + k * STEP + off * k.signum(), 150.0) }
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
        let p = place(c, phase, i, off, sel, Some(i));
        if p.show && tilt(c, p.th, p.r, p.scale).holds(x, y) {
            return Some(i);
        }
    }
    (0..n)
        .filter_map(|i| {
            let p = place(c, phase, i, off, sel, None);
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
            let y = if c.bottom || c.mid { 16 } else { FACE_H - 16 - 32 };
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

/// Лист летит на своё место оттуда, где его отпустили: k — сколько ещё осталось (1 — только отпустили).
/// Место может двигаться само (соседи сходятся, карта приподнимается) — лист приходит точно в него
pub fn homing(card: &Tilt, from: (f32, f32), k: f32) -> Tilt {
    let mix = |a: f32, b: f32| a + (b - a) * k;
    let scale = mix(card.w / CW, 1.0);
    Tilt::new(mix(card.cx, from.0), mix(card.cy, from.1), CW * scale, CH * scale, RAD * scale, card.ang * (1.0 - k))
}

/// от угла вдоль карты
pub fn axis(card: &Tilt, c: Corner) -> (f32, f32) {
    let (s, co) = card.ang.sin_cos();
    if c.mid {
        return if c.right { (-co, -s) } else { (co, s) };
    }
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

/// капсула с надписью под углом
fn chip(ui: &mut Ui, at: (f32, f32), ang: f32, text: &str, fill: C, k: f32) {
    let k = k.clamp(0.0, 1.0);
    if k <= 0.01 {
        return;
    }
    let w = (ui.w(px(28), text) + 44).min(440);
    // вдвое крупнее: наклон выбирает буквы из этого холста без ступенек
    let face = offscreen(ui, w, 52, |ui| {
        ui.cv.fill(R::new(0, 0, w, 52), fill.alpha(1.0));
        let inner = R::new(22, 0, w - 44, 52);
        let ink = ui.t.text;
        // длинное имя обрезается многоточием, короткое стоит посередине
        if ui.f.width(px(28), text) <= inner.w {
            ui.cv.text_center(ui.f, px(28), inner, text, ink);
        } else {
            ui.cv.text_in(ui.f, px(28), inner, text, ink);
        }
    });
    let t = Tilt::new(at.0, at.1, w as f32 / 2.0, 26.0, 13.0, ang);
    ui.cv.tilt(&t, TiltFill::Img(&face, 1.0), 0.96 * k, None);
}

/// подпись веера: наклонена, как карта на этом месте, и не вылезает за край экрана. У середины края
/// она всегда лежит ровно: side — от какой точки дуги и на сколько внутрь экрана
fn tag(ui: &mut Ui, c: Corner, th: f32, r: f32, side: (f32, f32), text: &str, k: f32) {
    let half = (ui.w(px(28), text) + 44).min(440) as f32 / 4.0 + 6.0;
    if c.mid {
        let (x, y) = c.pos(th, side.0);
        let half = half + side.1;
        let fill = ui.t.surface;
        return chip(ui, (if c.right { x - half } else { x + half }, y), 0.0, text, fill, k);
    }
    let low = half.atan2(r).to_degrees().min(45.0);
    let th = th.clamp(low, 90.0 - low);
    let fill = ui.t.surface;
    chip(ui, c.pos(th, r), c.rot(th), text, fill, k);
}

/// «+» под углом самой карты
fn plus(ui: &mut Ui, at: &Tilt, k: f32) {
    let ink = ui.t.text_dim;
    for (w, h) in [(24.0, 3.0), (3.0, 24.0)] {
        ui.cv.tilt(&Tilt { w: w * k, h: h * k, rad: 1.5, ..*at }, TiltFill::Color(ink), k, None);
    }
}

/// мягкая тень вокруг угла под раскрытым веером, чтобы карты читались на светлых обоях
fn glow(ui: &mut Ui, c: Corner, k: f32) {
    if k <= 0.01 {
        return;
    }
    let (cx, cy) = c.edge();
    let base = ui.t.shade;
    // ступени альфы считаются один раз: пиксель берёт готовый цвет по квадрату расстояния
    const N: usize = 128;
    let reach = if c.mid { 240.0 } else { 380.0f32 };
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
            let q = (dx * dx + dy * dy) / (reach * reach);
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
    let mut order: Vec<(i32, usize)> = (0..n).map(|i| (if moving(i) { 45 } else { place(c, phase, i, off, s.cur, hover).z }, i)).collect();
    order.sort_unstable();
    let feel = if phase == Phase::Rest { CALM } else { LIVELY };
    // пока колода меняется, старая складывается в угол
    let folding = open && s.folding();
    for (_, i) in order {
        let p = spread(i, place(c, phase, i, off, s.cur, hover));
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
        // у края метка — только на картах, что видны целиком: у соседей она пряталась бы под средней
        let chip = phase != Phase::Rest && (!c.mid || p.z >= 40 || (p.th - 45.0).abs() < STEP / 2.0);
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
            let q = slide.and_then(|q| q.start.map(|at| (at, q.fade)));
            match q {
                Some((at, fade)) => {
                    if fade {
                        ui.cv.opacity *= ((1.0 - k) * 3.0).clamp(0.0, 1.0);
                    }
                    sheet(ui, &homing(&card, at, k), &face, 1.0, p.dim);
                }
                None => sheet(ui, &leaving(&card, c, k, 0.0), &face, 1.0, p.dim),
            }
        } else if !carried {
            sheet(ui, &card, &face, 1.0, p.dim);
        }
        if open && i == s.cur {
            progress(ui, st, &card);
        }
        ui.cv.opacity = old;
    }

    pages(ui, st, c, open && two_pages(s));

    if folding {
        // файл над веером не должен из него выпасть, пока колода меняется
        return vec![c.square(if s.room() { 300 } else { NEAR })];
    }

    // место под файл, что несут или качают
    if open && s.room() {
        let gap = if c.mid { tilt(c, 45.0, 150.0, 1.0) } else { tilt(c, 48.0, 144.0, 1.0) };
        let k = st.shelf.motion.one(ui, st, spring_key(out, Path::new("room")), 0.0, 1.0, LIVELY);
        ghost(ui, &Tilt { w: CW * k, h: CH * k, ..gap }, k.clamp(0.0, 1.0));
        plus(ui, &gap, k.clamp(0.0, 1.0));
    } else {
        st.shelf.motion.forget(spring_key(out, Path::new("room")));
    }

    // пусто: место под первую карту выезжает из угла и туда же прячется
    if n == 0 {
        let show = open && !s.room();
        let k = st.shelf.motion.one(ui, st, crate::motion::key(0x5e1f, 7), 0.0, if show { 1.0 } else { 0.0 }, LIVELY);
        if k > 0.01 && !s.room() {
            let card = tilt(c, 45.0, R_FAN * k, 0.6 + 0.4 * k);
            ghost(ui, &card, k.clamp(0.0, 1.0));
            if !s.clips {
                plus(ui, &card, k.clamp(0.0, 1.0));
            }
        }
        if show {
            input.push(tilt(c, 45.0, R_FAN, 1.0).bounds(0.0));
        }
    }

    let bin = trash(ui, st, c, out, off, &mut input);

    // имя: под курсором, а без него — той, что посередине
    if open && phase == Phase::Fan && n > 0 && held.is_none() && !bin {
        let i = hover.unwrap_or((off.round().max(0.0) as usize).min(n - 1));
        let name = s.items[i].file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let th = 45.0 + (i as f32 - off) * STEP;
        // имя летящей карты проявляется, когда она уже почти на месте
        let way = s.slide.as_ref().filter(|q| q.path == s.items[i]).map_or(0.0, |q| q.k(st));
        let shown = (1.0 - way * 4.0).clamp(0.0, 1.0);
        // выехавшей карте имя уступает место
        let far = st.shelf.motion.one(ui, st, crate::motion::key(0x5e1f, 5), 252.0, if hover.is_some() { 282.0 } else { 252.0 }, QUICK);
        tag(ui, c, th, far, (156.0 + (far - 252.0) / 1.5, 46.0), &name, shown);
    }


    if open {
        input.extend(crate::fan_pop::draw(ui, st, c));
    }

    if open && s.room() {
        input.push(c.square(300));
    }
    // у раскрытой угол шире: курсор, что ждал на кончиках, не должен считаться ушедшим — иначе
    // закрылась бы и раскрылась снова
    if open || !s.edges.contains_key(out) {
        input.push(if open { c.square(NEAR) } else { c.hot() });
    }
    // лист над веером: здесь его видно поверх карт, дальше — несёт композитор. Область шире карт:
    // пока лист их касается, вести его надо самим
    let near = if open && s.carried.is_some() { 56 } else { 0 };
    if let Some((path, (grip, at))) = s.carried.as_ref().filter(|_| open).zip(s.carry) {
        let face = s.face(ui, path, true, c);
        sheet(ui, &Tilt::new(at.0 - grip.0, at.1 - grip.1, CW, CH, RAD, 0.0), &face, 1.0, 0.0);
    }
    let screen = R::new(0, 0, c.size().0, c.size().1);
    input.iter().map(|r| r.inset(-near).inter(&screen)).filter(|r| !r.empty()).collect()
}

/// Доля конвертации — жидкость в карте: карта наклонена, а уровень держится по горизонту и плещется
fn progress(ui: &mut Ui, st: &State, card: &Tilt) {
    let Mode::Work { k, .. } = &st.shelf.mode else { return };
    let k = st.shelf.motion.one(ui, st, crate::motion::key(0x5e1f, 2), 0.0, *k, QUICK).clamp(0.0, 1.0);
    let time = st.shelf.since.filter(|_| st.animations()).map_or(0.0, |t| t.elapsed().as_secs_f32());
    ui.anim |= st.animations();
    let b = card.bounds(1.0);
    let top = b.bottom() as f32 - 3.0 - (b.h as f32 - 6.0) * k;
    // у самого дна и у края волне негде разгуляться
    let swing = 4.5 * (k * 8.0).min((1.0 - k) * 8.0).clamp(0.0, 1.0);
    let front = |x: f32| top + swing * ((x * 0.075 + time * 3.1).sin() + 0.5 * (x * 0.14 - time * 4.3).sin());
    let rear = |x: f32| top - 3.0 * swing / 4.5 + swing * ((x * 0.06 - time * 2.4 + 1.7).sin() + 0.4 * (x * 0.17 + time * 3.6).sin());
    let (ox, oy) = (ui.cv.ox, ui.cv.oy);
    let a = ui.cv.opacity;
    for x in b.x..b.right() {
        let fx = x as f32 + 0.5;
        let (f, r) = (front(fx), rear(fx));
        for y in b.y.max(f.min(r) as i32 - 2)..b.bottom() {
            let (px, py) = (x + ox, y + oy);
            if px < 0 || py < 0 || px >= ui.cv.w || py >= ui.cv.h {
                continue;
            }
            let fy = y as f32 + 0.5;
            let inside = (0.5 - card.dist(fx, fy)).clamp(0.0, 1.0);
            if inside <= 0.0 {
                continue;
            }
            let wet = |level: f32| (fy - level + 0.5).clamp(0.0, 1.0);
            // дальняя волна, ближняя и светлая кромка на ней
            let rim = (1.6 - (fy - f - 0.8).abs()).clamp(0.0, 1.0);
            let far = 0.26 * wet(r);
            let near = 0.34 * wet(f);
            let cover = (1.0 - (1.0 - far) * (1.0 - near)).max(0.85 * rim * (swing / 4.5).max(0.35));
            if cover > 0.004 {
                let i = (py * ui.cv.w + px) as usize;
                ui.cv.buf[i] = crate::gfx::over(ui.cv.buf[i], C(0xffff_ffff).fade(cover * inside * a).premul());
            }
        }
    }
    let fill = ui.t.bg;
    chip(ui, (card.cx, card.cy), card.ang, &format!("{} %", (k * 100.0).round() as i32), fill, a);
}

// ── корзина ─────────────────────────────────────────────────────────────────

/// сколько ждать второго нажатия
pub const ARM: f32 = 2.5;

/// кружок корзины
const BIN: f32 = 34.0;

/// на сколько градусов она дальше карты
pub(crate) fn bin_gap(c: Corner) -> f32 {
    if c.mid { 26.5 } else { 21.5 }
}

/// Корзина — маленький кружок сразу за последней картой, когда карт хотя бы две. Видна, только если
/// до последней долистали
fn bin(c: Corner, n: usize, off: f32) -> Option<Tilt> {
    let last = n as f32 - 1.0 - off;
    let th = 45.0 + last * STEP + bin_gap(c);
    let (x, y) = c.pos(th, R_FAN);
    (n >= 2 && last < 0.6).then(|| Tilt::new(x, y, BIN, BIN, BIN / 2.0, c.rot(th)))
}

/// под точкой ли корзина; выехавшая карта её загораживает
pub fn bin_at(c: Corner, s: &crate::shelf::Shelf, (x, y): (f64, f64)) -> bool {
    let n = s.items.len();
    let front = s.raised().is_some_and(|i| {
        let p = place(c, Phase::Fan, i, s.off, s.cur, Some(i));
        i < n && p.show && tilt(c, p.th, p.r, p.scale).holds(x as f32, y as f32)
    });
    s.phase() == Phase::Fan && !front && bin(c, n, s.off).map(|t| Tilt { w: BIN + 10.0, h: BIN + 10.0, rad: BIN / 2.0 + 5.0, ..t }).is_some_and(|t| t.holds(x as f32, y as f32))
}

/// Нарисовать корзину; true — её подпись на экране, имени карты рядом не место
fn trash(ui: &mut Ui, st: &State, c: Corner, out: &str, off: f32, input: &mut Vec<R>) -> bool {
    let s = &st.shelf;
    let n = s.items.len();
    let show = s.open_on(out) && s.phase() == Phase::Fan && !s.folding() && bin(c, n, s.off).is_some() && s.carried.is_none() && s.pull.is_none();
    let key = |i: u32| crate::motion::key(0x5e23, i);
    let k = s.motion.one(ui, st, key(0), 0.0, if show { 1.0 } else { 0.0 }, LIVELY);
    let th = 45.0 + (n as f32 - 1.0 - off) * STEP + bin_gap(c);
    if k <= 0.01 || n < 2 {
        return false;
    }
    let over = show && s.ptr.as_ref().is_some_and(|p| p.0 == out && bin_at(c, s, (p.1, p.2)));
    let armed = show && s.armed();
    // взведённая ждёт недолго: кадры нужны, чтобы погасла сама
    ui.anim |= armed;
    let hot = s.motion.one(ui, st, key(1), 0.0, if over || armed { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
    let red = s.motion.one(ui, st, key(2), 0.0, if armed { 1.0 } else { 0.0 }, QUICK).clamp(0.0, 1.0);
    let t = ui.t;
    let back = t.surface.alpha(1.0).lerp(t.alert.alpha(1.0), red);
    let ink = t.text.lerp(C(0xffff_ffff), red);
    let side = BIN as i32 * 2;
    let face = offscreen(ui, side, side, |ui| {
        ui.cv.fill(R::new(0, 0, side, side), back);
        ui.cv.icon_px("trash", side / 2 - 17, side / 2 - 17, 34, ink);
    });
    let (x, y) = c.pos(th, R_FAN * k);
    let size = BIN * (0.6 + 0.4 * k) + 3.0 * hot;
    // пока не нужна — едва видна и без тени
    let a = k.clamp(0.0, 1.0);
    ui.cv.tilt(&Tilt::new(x, y, size, size, size / 2.0, c.rot(th)), TiltFill::Img(&face, 1.0), a * (0.45 + 0.55 * hot), None);
    if show {
        input.push(Tilt::new(x, y, BIN + 10.0, BIN + 10.0, 5.0, 0.0).bounds(0.0));
    }
    if over || armed {
        tag(ui, c, th, 212.0, (R_FAN, 20.0), (ui.tr)(if armed { "ещё раз — убрать всё" } else { "убрать всё" }), hot * a);
    }
    over || armed
}

/// есть ли на что переключать
fn two_pages(s: &crate::shelf::Shelf) -> bool {
    s.clips || !s.other.is_empty()
}

/// края дуги страницы в градусах: «файлы» — нижняя, «снятое» — верхняя
fn span(c: Corner, clips: bool) -> (f32, f32) {
    if c.mid {
        return if clips { (26.0, 41.7) } else { (48.3, 64.0) };
    }
    // у верхних углов ниже на экране та, что дальше от горизонтального края
    if c.bottom != clips { SPAN } else { (90.0 - SPAN.1, 90.0 - SPAN.0) }
}

/// дуга режима под точкой
pub fn page_at(c: Corner, s: &crate::shelf::Shelf, (x, y): (f64, f64)) -> Option<bool> {
    let (cx, cy) = c.at();
    let (dx, dy) = ((x as f32 - cx).abs(), (y as f32 - cy).abs());
    let r = dx.hypot(dy) - c.beyond();
    if !two_pages(s) || !(ARC - 22.0..ARC + 18.0).contains(&r) {
        return None;
    }
    let th = c.th(x as f32, y as f32);
    [false, true].into_iter().find(|p| {
        let (a, b) = span(c, *p);
        (a - 4.0..b + 4.0).contains(&th)
    })
}

/// переключатель страниц: две дуги у самого угла, открытая — яркая
fn pages(ui: &mut Ui, st: &State, c: Corner, show: bool) {
    let s = &st.shelf;
    // разбегаются из угла и туда же сворачиваются
    let k = s.motion.one(ui, st, crate::motion::key(0x5e1f, 6), 0.0, if show { 1.0 } else { 0.0 }, LIVELY);
    if k <= 0.01 {
        return;
    }
    let fade = k.clamp(0.0, 1.0);
    let over = s.ptr.as_ref().and_then(|p| page_at(c, s, (p.1, p.2)));
    // несут файл — он всё равно ляжет в «файлы»
    let now = s.clips && !s.room();
    for clips in [false, true] {
        let n = clips as u32;
        let lit = st.shelf.motion.one(ui, st, crate::motion::key(0x5e21, n), 0.0, if clips == now { 1.0 } else { 0.0 }, CALM);
        let hot = st.shelf.motion.one(ui, st, crate::motion::key(0x5e22, n), 0.0, if over == Some(clips) { 1.0 } else { 0.0 }, QUICK);
        let ink = ui.t.text_hi.alpha((0.28 + 0.14 * hot + (0.72 - 0.14 * hot) * lit.clamp(0.0, 1.0)) * fade);
        let (a, b) = span(c, clips);
        // из середины своей дуги — в обе стороны
        let (mid, half) = ((a + b) / 2.0, (b - a) / 2.0 * k);
        arc(ui, c, (mid - half, mid + half), ARC * (0.45 + 0.55 * k), THICK + 3.0 * hot, ink);
        if s.pull.is_none() {
            let name = (ui.tr)(if clips { "снятое" } else { "файлы" });
            if c.mid {
                // над дугами, у самого края
                let (x, y) = c.edge();
                let half = (ui.w(px(28), name) + 44) as f32 / 4.0 + 6.0;
                let fill = ui.t.surface;
                chip(ui, (if c.right { x - half } else { x + half }, y - 62.0), 0.0, name, fill, hot * fade);
            } else {
                tag(ui, c, 45.0, ARC - 38.0, (0.0, 0.0), name, hot * fade);
            }
        }
    }
}

/// дуга вокруг угла с круглыми концами
fn arc(ui: &mut Ui, c: Corner, (a, b): (f32, f32), rad: f32, thick: f32, ink: C) {
    let (cx, cy) = c.at();
    let reach = (rad + thick) as i32 + 2;
    let rad = rad + c.beyond();
    let (lo, hi) = (c.real(a), c.real(b));
    let end = |th: f32| (rad * th.cos(), rad * th.sin());
    let (p, q) = (end(lo), end(hi));
    let (ox, oy) = (ui.cv.ox as f32, ui.cv.oy as f32);
    let area = c.square(reach);
    let k = ui.cv.opacity;
    for y in area.y.max(0)..area.bottom().min(ui.cv.h) {
        for x in area.x.max(0)..area.right().min(ui.cv.w) {
            let (dx, dy) = ((x as f32 + 0.5 - ox - cx).abs(), y as f32 + 0.5 - oy - cy);
            let dy = if c.mid { dy } else { dy.abs() };
            let th = dy.atan2(dx);
            let d = if th < lo {
                (dx - p.0).hypot(dy - p.1)
            } else if th > hi {
                (dx - q.0).hypot(dy - q.1)
            } else {
                (dx.hypot(dy) - rad).abs()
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
        let t = t.clamp(0.0, 1.0);
        let left = (1.0 - t).powi(3);
        // отпущенный трогается с места мягко, остальные уже в движении
        self.from * if self.start.is_some() { left * (1.0 + 3.0 * t) } else { left }
    }
}

pub type Face = Rc<Img>;
