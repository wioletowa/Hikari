// Экран блокировки (ext-session-lock) в духе macOS: чистые обои, сверху дата и крупное время, снизу
// аватар, имя и капсула пароля. Ошибка — капсула качает головой. Остальные мониторы — только время.

use crate::app::*;
use crate::app::{App, State};
use crate::ctlpanel::{blob, icon_mid};
use crate::font::{px, Face};
use crate::gfx::{Canvas, Img, C, R};
use crate::motion::{key, Feel, QUICK};
use crate::ui::{Act, Cur, Ui};
use std::rc::Rc;
use std::time::Instant;

use smithay_client_toolkit::{
    seat::keyboard::{KeyEvent, Keysym},
    shm::slot::SlotPool,
};
use wayland_client::protocol::wl_shm;

const CHECKING: &str = "проверяю…";
/// капсула пароля
const FIELD: (i32, i32) = (224, 36);
/// карточки справа: плеер и уведомления
const SIDE: i32 = 340;
/// шаг точек
const STEP: f32 = 12.0;
/// что движется в капсуле: точки, их ряд, курсор, кнопка, круг проверки, подсказка
const DOT: u32 = 1;
const ROW: u32 = 2;
const CARET: u32 = 3;
const GO: u32 = 4;
const SPIN: u32 = 5;
const HINT: u32 = 6;
/// появление точки и кнопки: быстро и с заметным перелётом
const POP: Feel = Feel(30.0, 0.5);
/// столько секунд точки сыплются при ошибке
const SPILL: f32 = 0.5;
/// больше точек в капсулу не влезает
const DOTS: usize = 13;

fn white(a: f32) -> C {
    C(0xffffffff).alpha(a)
}

/// Матовая подложка: обои под ней расплываются, поэтому на пёстрых она не грязная
fn plate(ui: &mut Ui, r: R, rad: i32) {
    let under = ui.cv.snap(r);
    blur(ui, r, 14);
    ui.cv.unsnap_corners(&under, r, rad);
    blob(ui, r, rad, C(0xff000000).alpha(0.16));
    blob(ui, r, rad, white(0.15));
}

/// размыть холст в r
fn blur(ui: &mut Ui, r: R, rad: i32) {
    let w = ui.cv.w as usize;
    let r = r.inter(&R::new(0, 0, ui.cv.w, ui.cv.h));
    let a = blurred(ui, r, rad);
    for (y, row) in a.chunks_exact(r.w.max(1) as usize).enumerate() {
        let at = (r.y as usize + y) * w + r.x as usize;
        ui.cv.buf[at..at + row.len()].copy_from_slice(row);
    }
}

/// размытый кусок холста
fn blurred(ui: &Ui, r: R, rad: i32) -> Vec<u32> {
    hikari_px::field::blurred(ui.cv.buf, ui.cv.w, r, rad)
}

/// Надпись из самих обоев, как в macOS: под буквами они расплываются и светлеют, оттенок остаётся.
/// Прибавка света одна на все цвета, на тёмных обоях больше — иначе буквы не прочесть
fn vibrant(ui: &mut Ui, r: R, paint: impl FnOnce(&mut Ui)) {
    let r = r.inter(&R::new(0, 0, ui.cv.w, ui.cv.h));
    if r.empty() {
        return;
    }
    let mut mask = vec![0u32; (r.w * r.h) as usize];
    let mut own = Ui {
        cv: Canvas::new(&mut mask, r.w, r.h), f: ui.f, ic: ui.ic, t: ui.t, zones: vec![],
        ptr: None, down: false, anim: false, blink: false, tr: ui.tr,
    };
    (own.cv.ox, own.cv.oy) = (-r.x, -r.y);
    paint(&mut own);
    drop(own);
    let soft = blurred(ui, r, 22);
    let seen = ui.cv.opacity;
    for (y, (m, b)) in mask.chunks_exact(r.w as usize).zip(soft.chunks_exact(r.w as usize)).enumerate() {
        let at = ((r.y as usize + y) * ui.cv.w as usize) + r.x as usize;
        for ((m, b), p) in m.iter().zip(b).zip(&mut ui.cv.buf[at..]) {
            let k = (m >> 24) as f32 / 255.0 * seen;
            if k <= 0.0 {
                continue;
            }
            let c = [16, 8, 0].map(|s| (b >> s & 255) as f32);
            let add = (LIT - (c[0] * 0.30 + c[1] * 0.59 + c[2] * 0.11)).max(GLOW);
            *p = [16, 8, 0].iter().zip(c).fold(0xff000000, |o, (s, c)| {
                let was = (*p >> s & 255) as f32;
                o | ((was + ((c + add).min(255.0) - was) * k).round() as u32) << s
            });
        }
    }
}

/// на столько надпись светлее обоев под собой
const GLOW: f32 = 98.0;
/// и до такой яркости — самое меньшее
const LIT: f32 = 196.0;

/// размеры экрана, под которые свёрстано, — 1080 по высоте
/// где стоят крупные часы: середина по ширине, строка цифр и кегль
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub cx: i32,
    pub cy: i32,
    pub size: i32,
}

impl Spot {
    /// обычное место на экране w×h
    fn usual(w: i32, h: i32) -> Spot {
        let l = |v: i32| (v as f32 * scale(h)).round() as i32;
        Spot { cx: w / 2, cy: l(230), size: l(210) }
    }

    /// По виджету часов: размер его, а стоит он сверху посередине — то и место его. Тогда при входе
    /// часы не прыгают, меняется только фон. Виджет в углу или внизу места на замке не меняет
    fn after(self, w: i32, h: i32) -> Spot {
        let usual = Spot::usual(w, h);
        let size = self.size.clamp(usual.size / 2, usual.size * 3 / 2);
        let near = (self.cx - w / 2).abs() * 7 <= w && self.cy > self.size * 2 / 3 && self.cy + self.size / 2 < h / 2;
        if near && size == self.size { self } else { Spot { size, ..usual } }
    }
}

/// Проверки пароля. Отменённая ещё идёт в своей нити, но её ответ уже ничего не значит
#[derive(Default)]
pub struct Tries {
    now: u64,
    runs: usize,
    waits: bool,
}

impl Tries {
    /// Сколько проверок идёт разом: после отказа система нарочно медлит, и отменами эту паузу
    /// не обойти
    const MOST: usize = 3;

    /// новая попытка: её номер, если запускать уже сейчас
    fn go(&mut self) -> Option<u64> {
        self.now += 1;
        self.waits = self.runs >= Self::MOST;
        (!self.waits).then(|| {
            self.runs += 1;
            self.now
        })
    }

    fn cancel(&mut self) {
        self.now += 1;
        self.waits = false;
    }

    /// пришёл ответ: нужен ли он ещё и какую попытку теперь запустить из ожидавших
    fn done(&mut self, n: u64) -> (bool, Option<u64>) {
        self.runs = self.runs.saturating_sub(1);
        let next = std::mem::take(&mut self.waits).then(|| {
            self.runs += 1;
            self.now
        });
        (n == self.now && next.is_none(), next)
    }
}

fn scale(h: i32) -> f32 {
    (h as f32 / 1080.0).clamp(0.6, 1.8)
}

/// Яркость полосы обоев от a до b по высоте: чем светлее, тем плотнее тень под белыми буквами
fn light(img: &Img, a: f32, b: f32) -> f32 {
    let (mut sum, mut n) = (0u32, 0u32);
    for i in 0..12 {
        let y = ((a + (b - a) * i as f32 / 12.0) * img.h as f32) as i32;
        for k in 0..32 {
            let x = img.w * (k + 32) / 96;
            let Some(p) = img.px.get((y * img.w + x) as usize) else { continue };
            sum += ((p >> 16 & 255) * 30 + (p >> 8 & 255) * 59 + (p & 255) * 11) / 100;
            n += 1;
        }
    }
    sum as f32 / n.max(1) as f32 / 255.0
}

/// тень сходит на нет к середине экрана: сверху под временем, снизу под именем
fn shades(ui: &mut Ui, img: Option<&Img>, w: i32, h: i32) {
    let (top, low) = img.map_or((0.0, 0.0), |i| (light(i, 0.03, 0.27), light(i, 0.74, 0.97)));
    let deep = h * 36 / 100;
    // Затемняем сами: заливка строк прозрачным цветом на гладком небе даёт видимые полосы. Порог из
    // сетки 4×4 размывает ступени между соседними оттенками
    const GRID: [u32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    for y in 0..deep {
        let k = 1.0 - y as f32 / deep as f32;
        let k = k * k * (3.0 - 2.0 * k);
        for (row, a) in [(y, 0.10 + 0.45 * top), (h - 1 - y, 0.14 + 0.45 * low)] {
            let keep = ((1.0 - k * a) * 65536.0) as u32;
            let at = (row * w) as usize;
            for (x, p) in ui.cv.buf[at..at + w as usize].iter_mut().enumerate() {
                let add = GRID[(row as usize % 4) * 4 + x % 4] * 4096 + 2048;
                let dim = |b: u32| ((*p >> b & 255) * keep + add) >> 16;
                *p = 0xff000000 | dim(16) << 16 | dim(8) << 8 | dim(0);
            }
        }
    }
}

pub(crate) fn date(tm: &crate::clock::Tm) -> String {
    // коротко: «Ср, 30 дек.»
    const MON: [&str; 12] = ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."];
    let day = crate::i18n::tr(crate::clock::RU_DAY[tm.wday as usize % 7]);
    let mon = crate::i18n::tr(MON[(tm.mon as usize).clamp(1, 12) - 1]);
    let mut s = format!("{day}, {} {mon}", tm.day);
    // в начале строки — с большой буквы
    if let Some(c) = s.chars().next() {
        s.replace_range(..c.len_utf8(), &c.to_uppercase().to_string());
    }
    s
}

/// Знаки крупного времени: что рисовать, левый отступ знака в шрифте, его ширина
fn marks(f: &mut crate::font::Fonts, size: i32, s: &str) -> Vec<(String, i32, i32)> {
    let face = Face { kind: crate::font::Kind::Num, px: size as u16 };
    // двоеточия в этом шрифте нет: две маленькие точки, вокруг них чуть просторнее
    let (dot, side) = colon(size);
    s.chars()
        .map(|c| {
            if c == ':' {
                return (c.to_string(), 0, dot + 2 * side);
            }
            // своя ширина знака, а не общая рамка цифр: иначе «1» отстаёт от соседей
            let (lo, iw) = f.glyph(face, c).map_or((0, 0), |g| (g.left, g.w));
            (c.to_string(), lo, iw)
        })
        .collect()
}

/// точка двоеточия и поле по бокам от неё
fn colon(size: i32) -> (i32, i32) {
    ((size * 35 / 1000).max(2), size * 15 / 1000)
}

/// просвет между цифрами один и тот же, как бы широк ни был их шаг в шрифте
fn gap(size: i32) -> i32 {
    size * 45 / 1000
}

/// ширина крупного времени
pub(crate) fn clock_w(f: &mut crate::font::Fonts, size: i32, s: &str) -> i32 {
    marks(f, size, s).iter().map(|m| m.2 + gap(size)).sum::<i32>() - gap(size)
}

/// Крупное время серединой в (cx, cy)
pub(crate) fn clock(ui: &mut Ui, cx: i32, cy: i32, size: i32, s: &str, c: C) {
    let face = Face { kind: crate::font::Kind::Num, px: size as u16 };
    let (dot, side) = colon(size);
    let mut x = cx - clock_w(ui.f, size, s) / 2;
    let y = cy - ui.f.line(face) / 2;
    for (m, lo, iw) in marks(ui.f, size, s) {
        if m == ":" {
            // цифры высотой 0.625 кегля стоят на строке шрифта: точки — на четверти и двух третях
            let foot = y + ui.f.ascent(face);
            for part in [26, 66] {
                let mid = foot as f32 - size as f32 * 0.625 * part as f32 / 100.0;
                ui.cv.smooth_dot((x + side) as f32, mid - dot as f32 / 2.0, dot as f32, c);
            }
        } else {
            ui.text(face, x - lo, y, &m, c);
        }
        x += iw + gap(size);
    }
}

/// строка по середине нарисованного
pub(crate) fn middle(ui: &mut Ui, face: Face, cx: i32, cy: i32, s: &str, c: C) {
    let (lo, iw) = ui.f.ink(face, s).unwrap_or((0, ui.w(face, s)));
    ui.text(face, cx - iw / 2 - lo, cy - ui.f.line(face) / 2, s, c);
}

/// Готовый фон экрана блокировки: обои с тенью, а когда надписи проступили — и со временем. От буквы
/// к букве он не меняется, а рисовать его заново — десятки миллисекунд
pub struct Base {
    key: (usize, i32, i32, String, Spot),
    img: Img,
}

pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32, main: bool) {
    let come = match st.lock_at {
        Some(at) if st.animations() => (at.elapsed().as_secs_f32() / 0.45).min(1.0),
        _ => 1.0,
    };
    ui.anim |= come < 1.0;
    let k = scale(h);
    let wall = crate::wall::image_on(st, out);
    let tm = crate::clock::local_now();
    let time = hikari_px::time::digits(&tm);
    let day = date(&tm);
    // значок и градусы
    let sky = crate::weather::ready(st).map(|w| (crate::weather::icon(w.code, w.day), crate::weather::deg(w.temp)));
    let seen = wall.map_or(0, |i| i.px.as_ptr() as usize);
    // пока надписи проступают, в готовом фоне их нет
    let spot = st.lock_clock.get(out).map_or(Spot::usual(w, h), |s| s.after(w, h));
    let key = (seen, w, h, if come < 1.0 { String::new() } else { format!("{day} {time} {sky:?}") }, spot);
    let mut all = st.lock_base.borrow_mut();
    if all.get(out).is_none_or(|b| b.key != key) {
        match wall {
            Some(img) => hikari_px::face::cover(ui, img, w, h),
            None => ui.cv.clear(ui.t.bg.alpha(1.0)),
        }
        shades(ui, wall, w, h);
        if come >= 1.0 {
            stamp(ui, spot, &day, &time, &sky);
        }
        all.insert(out.to_string(), Base { key, img: Img { w, h, px: ui.cv.buf.to_vec() } });
    } else if let Some(b) = all.get(out) {
        ui.cv.buf.copy_from_slice(&b.img.px);
    }
    drop(all);
    let was = ui.cv.opacity;
    ui.cv.opacity = was * come * come * (3.0 - 2.0 * come);
    if come < 1.0 {
        stamp(ui, spot, &day, &time, &sky);
    }
    if main {
        enter(ui, st, w, h, k);
        corner(ui, st, w);
        side(ui, st, R::new(w - SIDE - 24, 64, SIDE, h - 64 - 24));
    }
    ui.cv.opacity = was;
}

/// дата стоит над цифрами: её кегль и на сколько выше их строки, в долях кегля цифр
pub(crate) const DAY: (f32, f32) = (0.138, 0.581);

/// дата, время и погода
fn stamp(ui: &mut Ui, at: Spot, day: &str, time: &str, sky: &Option<(&str, String)>) {
    let part = |v: f32| (at.size as f32 * v).round() as i32;
    let (face, y) = day_at(at);
    let half = part(1.24);
    vibrant(ui, R::new(at.cx - half, y - part(0.105), half * 2, part(0.21)), |ui| middle(ui, face, at.cx, y, day, white(1.0)));
    let half = part(1.72);
    vibrant(ui, R::new(at.cx - half, at.cy - part(0.49), half * 2, part(0.94)), |ui| clock(ui, at.cx, at.cy, at.size, time, white(1.0)));
    let Some((icon, text)) = sky else { return };
    // над датой: там тень под буквами самая плотная; у самого края экрана — под цифрами
    let (up, down) = (y - part(0.17), at.cy + part(0.5));
    let y = if up >= part(0.13) { up } else { down };
    let (side, gap) = (part(0.13), part(0.03));
    let w = side + gap + ui.w(face, text);
    let x = at.cx - w / 2;
    vibrant(ui, R::new(x - gap, y - side, w + 2 * gap, 2 * side), |ui| {
        ui.cv.icon_px(icon, x, y - side / 2, side, white(1.0));
        ui.text(face, x + side + gap, y - ui.f.line(face) / 2, text, white(1.0));
    });
}

/// шрифт даты и середина её строки
pub(crate) fn day_at(at: Spot) -> (Face, i32) {
    let k = at.size as f32;
    (Face { kind: crate::font::Kind::Geist, px: ((k * DAY.0).round() as i32).clamp(8, 90) as u16 }, at.cy - (k * DAY.1).round() as i32)
}

/// аватар, имя и пароль
fn enter(ui: &mut Ui, st: &State, w: i32, h: i32, k: f32) {
    let l = |v: i32| (v as f32 * k).round() as i32;
    let d = l(76);
    let a = R::new((w - d) / 2, h - l(248), d, d);
    match &st.lock_face {
        Some(img) => {
            let under = ui.cv.snap(a);
            ui.cv.image_smooth(img, a, 1.0);
            ui.cv.unsnap_corners(&under, a, d / 2);
        }
        None => {
            plate(ui, a, d / 2);
            let first: String = st.lock_name.chars().take(1).flat_map(char::to_uppercase).collect();
            ui.cv.text_center(ui.f, px(l(34) as u16), a, &first, white(0.95));
        }
    }
    let y = a.bottom() + l(12);
    ui.cv.text_center(ui.f, px(l(19) as u16), R::new(0, y, w, l(26)), &st.lock_name, white(0.96));
    // нет — качает головой: размах гаснет
    let mut dx = 0;
    if let Some(e) = st.lock_shake.map(|s| s.elapsed().as_secs_f32() / 0.55).filter(|e| *e < 1.0) {
        dx = ((e * std::f32::consts::TAU * 3.0).sin() * 13.0 * (1.0 - e)).round() as i32;
        ui.anim = true;
    }
    let f = R::new((w - FIELD.0) / 2 + dx, y + l(38), FIELD.0, FIELD.1);
    field(ui, st, f);
    spilled(ui, st, f);
    if st.lock_fails > 0 && st.lock_status.is_empty() && st.lock_field.text.is_empty() {
        let since = st.lock_shake.filter(|_| st.animations()).map_or(9.0, |s| s.elapsed().as_secs_f32());
        let k = ((since - SPILL * 0.7) / 0.25).clamp(0.0, 1.0);
        ui.anim |= k < 1.0;
        ui.text_center(px(15), R::new(0, f.bottom() + 10, w, 20), "неверный пароль", white(0.85 * k));
    }
}

/// неверный пароль: точки высыпаются из капсулы
fn spilled(ui: &mut Ui, st: &State, f: R) {
    let Some(t) = st.lock_shake.filter(|_| st.animations()).map(|s| s.elapsed().as_secs_f32()) else { return };
    let n = st.lock_lost;
    for i in 0..n {
        // у каждой свой толчок, один и тот же от раза к разу
        let odd = (i * 37 % 11) as f32 / 10.0;
        let t = t - odd * 0.12;
        let k = 1.0 - (t / 0.6).clamp(0.0, 1.0);
        if k <= 0.0 {
            continue;
        }
        let t = t.max(0.0);
        let x = (f.x + 14 + f.right() - f.h) as f32 / 2.0 + (i as f32 - (n as f32 - 1.0) / 2.0) * STEP;
        let y = f.y as f32 + f.h as f32 / 2.0 - 70.0 * (1.0 - odd * 0.6) * t + 420.0 * t * t;
        dot(ui, (x + (odd - 0.5) * 90.0 * t, y), 4.0, white(0.95 * k).lerp(ui.t.alert.alpha(k), 0.75));
        ui.anim = true;
    }
}

fn dot(ui: &mut Ui, at: (f32, f32), rad: f32, c: C) {
    crate::smooth::line(ui, at, at, rad * 2.0, c);
}

fn field(ui: &mut Ui, st: &State, f: R) {
    let busy = st.lock_status == CHECKING;
    plate(ui, f, f.h / 2);
    ui.zone(f, Act::LockField, Cur::Text);
    let n = st.lock_field.text.chars().count();
    // длинный пароль: видны последние точки, счёт букв не показываем
    let seen = n.min(DOTS);
    let m = &st.lock_motion;
    let shown = |on: bool| if on { 1.0 } else { 0.0 };
    // после ошибки подсказка ждёт, пока точки высыплются
    let falling = st.animations() && st.lock_shake.is_some_and(|s| s.elapsed().as_secs_f32() < SPILL);
    let hint = m.one(ui, st, key(HINT, 0), shown(n == 0), shown(n == 0 && !falling), QUICK).clamp(0.0, 1.0);
    if hint > 0.01 {
        ui.text_center(px(15), f, "введите пароль", white(0.78 * hint));
    }
    // ряд держится по середине: с каждой буквой он чуть отъезжает, освобождая место новой точке
    let half = m.one(ui, st, key(ROW, 0), 0.0, seen as f32 * STEP / 2.0, Feel(24.0, 1.0));
    let mid = (f.x + 14 + f.right() - f.h) as f32 / 2.0;
    let (x0, cy) = (mid - half + STEP / 2.0, f.y as f32 + f.h as f32 / 2.0);
    if st.lock_field.all {
        blob(ui, R::new((mid - half) as i32 - 3, f.y + 9, (half * 2.0) as i32 + 6, f.h - 18), 5, white(0.28));
    }
    // больше точек не помещается: на новую букву вздрагивает последняя
    if n > DOTS && n > st.lock_seen.get() && st.animations() {
        m.put(key(DOT, DOTS as u32 - 1), [0.5; 4]);
    }
    st.lock_seen.set(n);
    let beat = st.started.elapsed().as_secs_f32();
    for i in 0..DOTS {
        // новая выпрыгивает чуть крупнее себя и садится, стёртая сжимается на месте
        let k = m.one(ui, st, key(DOT, i as u32), 0.0, shown(i < seen), if i < seen { POP } else { QUICK });
        if k <= 0.02 {
            continue;
        }
        // пока система проверяет, по точкам бежит волна
        let up = if busy && st.animations() { (beat * 7.0 - i as f32 * 0.6).sin().max(0.0) * 4.0 } else { 0.0 };
        let y = cy - up + (1.0 - k.min(1.0)) * 7.0;
        dot(ui, (x0 + i as f32 * STEP, y), 4.0 * k, white(0.95 * k.min(1.0)));
    }
    let cur = st.lock_field.cur.saturating_sub(n - seen) as f32;
    let caret = m.one(ui, st, key(CARET, 0), 0.0, cur * STEP, Feel(32.0, 1.0));
    if ui.blink && !busy && n > 0 && !st.lock_field.all {
        ui.cv.fill(R::new((mid - half + caret + 1.0).round() as i32, f.y + 10, 1, f.h - 20), white(0.9));
    }
    let go = R::new(f.right() - f.h + 4, f.y + 4, f.h - 8, f.h - 8);
    let at = (go.x as f32 + go.w as f32 / 2.0, go.y as f32 + go.h as f32 / 2.0);
    let ready = n > 0 && !busy;
    let k = m.one(ui, st, key(GO, 0), 0.0, shown(ready), if ready { POP } else { QUICK });
    if k > 0.02 {
        let hot = m.one(ui, st, key(GO, 1), 0.0, shown(ui.hover(go)), QUICK);
        dot(ui, at, go.w as f32 / 2.0 * k * (1.0 + 0.06 * hot), white((0.88 + 0.12 * hot) * k.min(1.0)));
        icon_mid(ui, go, "right", (18.0 * k).round() as i32, C(0xff303030).fade(k.min(1.0)));
        if ready {
            ui.zone(go, Act::LockGo, Cur::Pointer);
        }
    }
    let spin = m.one(ui, st, key(SPIN, 0), 0.0, shown(busy), QUICK).clamp(0.0, 1.0);
    if spin > 0.02 {
        crate::smooth::arc(ui, at, 8.0, 2.2, beat * 400.0 % 360.0, 40.0 + 220.0 * spin, white(0.9 * spin));
        ui.anim |= st.animations();
    }
    ui.anim |= falling;
    if st.leds.caps {
        icon_mid(ui, R::new(f.right() - 2 * f.h + 6, f.y, f.h - 4, f.h), "up", 18, white(0.8));
    }
}

/// правый верхний угол: раскладка и батарея. При блокировке раскладка английская, но пароль бывает и
/// русским; хоткеи компоновщика под замком не работают — щелчок и Alt+Shift / Ctrl+Shift / Super+Space
fn corner(ui: &mut Ui, st: &State, w: i32) {
    let mut x = w - 24;
    if let Some(b) = &st.sys.bat {
        let s = format!("{} %", b.pct);
        let sw = ui.w(px(15), &s);
        x -= sw;
        ui.cv.text_in(ui.f, px(15), R::new(x, 14, sw + 2, 24), &s, white(0.92));
        x -= crate::status::BAT + 6;
        crate::status::battery(ui, x, 26, b, white(0.92), C(0xff404040));
        x -= 18;
    }
    if st.wm.kb_names.len() > 1 {
        let s = st.wm.kb_short();
        let sw = crate::bar::kb_width(ui, st, px(15), &s);
        let r = R::new(x - sw - 16, 13, sw + 16, 26);
        if ui.hover(r) {
            plate(ui, r, 8);
        }
        ui.cv.text_center(ui.f, px(15), r, &s, white(0.92));
        ui.zone(r, Act::Kb, Cur::Pointer);
    }
}

/// справа под часами в углу: плеер и пришедшее, пока заперто
fn side(ui: &mut Ui, st: &State, mut r: R) {
    if !st.media.title.is_empty() {
        player(ui, st, R::new(r.x, r.y, r.w, 72));
        (r.y, r.h) = (r.y + 82, r.h - 82);
    }
    notes(ui, st, r);
}

/// маленький плеер: обложка, название, исполнитель, назад · пауза · вперёд
fn player(ui: &mut Ui, st: &State, r: R) {
    let m = &st.media;
    plate(ui, r, 18);
    let a = R::new(r.x + 10, r.y + 10, 52, 52);
    match st.art.get(&m.art).cloned().flatten() {
        Some(img) => {
            let under = ui.cv.snap(a);
            ui.cv.image_scaled(&img, a, 1.0);
            ui.cv.unsnap_corners(&under, a, 10);
        }
        None => {
            blob(ui, a, 10, white(0.18));
            icon_mid(ui, a, "music", 24, white(0.8));
        }
    }
    let (x, bx) = (a.right() + 12, r.right() - 12 - 3 * 34);
    ui.cv.text_in(ui.f, px(15), R::new(x, r.y + 15, bx - x - 8, 20), &m.title, white(0.96));
    let who = if m.artist.is_empty() { &m.player } else { &m.artist };
    ui.cv.text_in(ui.f, px(13), R::new(x, r.y + 37, bx - x - 8, 18), who, white(0.68));
    let play = if m.playing() { "pause" } else { "play" };
    for (i, (icon, act)) in [("prev", Act::MediaPrev), (play, Act::MediaPlay), ("next", Act::MediaNext)].into_iter().enumerate() {
        let b = R::new(bx + i as i32 * 34, r.cy() - 17, 34, 34);
        if ui.hover(b) {
            blob(ui, b, 17, white(0.16));
        }
        icon_mid(ui, b, icon, if i == 1 { 26 } else { 22 }, white(0.95));
        ui.zone(b, act, Cur::Pointer);
    }
}

/// уведомления, пришедшие пока заперто: только программа, её значок и время — текста нет
fn notes(ui: &mut Ui, st: &State, r: R) {
    const ROW: i32 = 48;
    let Some(since) = st.lock_at else { return };
    let list: Vec<&crate::notif::Note> = st.notifs.history.iter().filter(|n| n.born >= since).collect();
    let mut y = r.y;
    let mut left = list.len();
    for n in list.iter().take(5) {
        if y + ROW > r.bottom() {
            break;
        }
        let row = R::new(r.x, y, r.w, ROW);
        plate(ui, row, 16);
        let mut x = row.x + 14;
        if !n.icon.is_empty() {
            ui.app_icon(&n.icon, x, row.y + 12, 24, 1.0);
            x += 36;
        }
        let app = if n.app.is_empty() { crate::i18n::tr("система") } else { &n.app };
        let del = R::new(row.right() - 38, row.cy() - 14, 28, 28);
        ui.cv.text_in(ui.f, px(15), R::new(x, row.y, del.x - x - 56, ROW), app, white(0.96));
        ui.cv.text_right(ui.f, px(13), R::new(row.x, row.y, del.x - 6 - row.x, ROW), &n.time, white(0.62));
        let hov = ui.hover(del);
        if hov {
            blob(ui, del, 14, white(0.16));
        }
        icon_mid(ui, del, "close", 18, white(if hov { 0.95 } else { 0.7 }));
        ui.zone(del, Act::NotifDel(n.id), Cur::Pointer);
        y += ROW + 8;
        left -= 1;
    }
    if left > 0 && y > r.y {
        ui.text_center(px(13), R::new(r.x, y, r.w, 20), &crate::tf!("и ещё {}", "and {} more", left), white(0.7));
    }
}

/// имя для экрана блокировки: полное из учётной записи, нет — логин
fn who() -> (String, String) {
    // SAFETY: getpwuid отдаёт указатель на статическую запись, строки копируем сразу
    let (login, full) = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        let text = |p: *const libc::c_char| {
            if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }
        };
        if pw.is_null() { Default::default() } else { (text((*pw).pw_name), text((*pw).pw_gecos)) }
    };
    let login = if login.is_empty() { std::env::var("USER").unwrap_or_default() } else { login };
    let full = full.split(',').next().unwrap_or("").trim().to_string();
    (login.clone(), if full.is_empty() { login } else { full })
}

/// картинка пользователя: ~/.face или то, что выбрано в настройках системы
fn portrait(login: &str) -> Option<Img> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    let own = [home.join(".face"), home.join(".face.icon")];
    let system = std::path::Path::new("/var/lib/AccountsService/icons").join(login);
    let img = own.into_iter().chain([system]).find_map(|p| {
        // расширения у этих файлов нет: вид узнаём по содержимому
        image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.decode().ok()
    })?;
    let side = 272;
    let img = img.resize_to_fill(side, side, image::imageops::FilterType::Triangle).to_rgba8();
    let px = img
        .pixels()
        .map(|p| C(u32::from_be_bytes([p[3], p[0], p[1], p[2]])).premul())
        .collect();
    Some(Img { w: side as i32, h: side as i32, px })
}

/// смена раскладки под замком: Super+Space, Alt+Shift, Ctrl+Shift (вторая клавиша при зажатой первой)
fn lock_layout_combo(k: Keysym, m: &smithay_client_toolkit::seat::keyboard::Modifiers) -> bool {
    let shift = matches!(k, Keysym::Shift_L | Keysym::Shift_R);
    let alt = matches!(k, Keysym::Alt_L | Keysym::Alt_R);
    let ctrl = matches!(k, Keysym::Control_L | Keysym::Control_R);
    (k == Keysym::space && m.logo)
        || (shift && (m.alt || m.ctrl))
        || (alt && m.shift)
        || (ctrl && m.shift)
}

impl App {
    pub fn lock_key(&mut self, e: &KeyEvent) {
        if self.st.lock_status == CHECKING {
            // передумали: проверка отброшена, набранное стёрто, можно писать заново
            if e.keysym == Keysym::Escape {
                self.st.lock_tries.cancel();
                self.st.lock_status.clear();
                self.st.lock_field.wipe();
                for l in self.lock_surfs.iter_mut() {
                    l.dirty = true;
                }
            }
            return;
        }
        match e.keysym {
            Keysym::Return | Keysym::KP_Enter => self.lock_go(),
            Keysym::Escape => self.st.lock_field.clear(),
            _ if lock_layout_combo(e.keysym, &self.mods) => {
                self.st.wm.kb(crate::wm::Kb::Next);
            }
            _ => {
                let mods = self.mods;
                App::edit_field(&mut self.st.lock_field, e, &mods);
            }
        }
        for l in self.lock_surfs.iter_mut() {
            l.dirty = true;
        }
    }

    /// проверить набранное: Enter или кнопка в капсуле
    pub(crate) fn lock_go(&mut self) {
        if self.st.lock_field.text.is_empty() || self.st.lock_status == CHECKING {
            return;
        }
        self.st.lock_status = CHECKING.into();
        if let Some(n) = self.st.lock_tries.go() {
            self.lock_check(n);
        }
        for l in self.lock_surfs.iter_mut() {
            l.dirty = true;
        }
    }

    fn lock_check(&mut self, n: u64) {
        let mut pass = self.st.lock_field.text.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let ok = crate::pam::check(&pass);
            hikari_px::ui::wipe(&mut pass);
            let _ = tx.send(crate::app::Msg::Pam(n, ok));
        });
    }

    pub fn on_pam(&mut self, n: u64, ok: bool) {
        let (needed, next) = self.st.lock_tries.done(n);
        if let Some(next) = next {
            self.lock_check(next);
        }
        // ответ отменённой проверки: даже верный пароль уже не открывает
        if !needed || !self.st.locked {
            return;
        }
        self.st.lock_status.clear();
        if ok {
            self.st.lock_fails = 0;
            self.unlock();
            self.sync_widgets();
            self.sync_dock();
        } else {
            self.st.lock_fails += 1;
            // набранное высыпается, сами точки больше не нужны
            self.st.lock_lost = self.st.lock_field.text.chars().count().min(DOTS);
            (0..DOTS as u32).for_each(|i| self.st.lock_motion.forget(key(DOT, i)));
            self.st.lock_field.wipe();
            self.st.lock_shake = Some(Instant::now());
            for l in self.lock_surfs.iter_mut() {
                l.dirty = true;
            }
        }
    }
}

impl App {
    // ── блокировка ──────────────────────────────────────────────────────────
    pub fn lock_now(&mut self) {
        if self.lock.is_some() || self.st.locked {
            return;
        }
        self.st.lock_clock = self.widget_clock_spots();
        // Ending a settings preview refreshes Flow. Announce real lock intent first
        // so that refresh cannot arm a launch or restore a pending device write.
        self.st.locked = true;
        #[cfg(all(feature = "connect-preview", target_os = "linux"))]
        self.connect_discovery_reset();
        self.st.flow_power.set_suspended(true);
        self.flow_suspend_local_actions(true);
        self.config_end_test();
        self.annotate_close();
        // Остановить источник; уже снятые кадры завершаются штатным EOS.
        self.record_stop(false);
        self.close_all();
        // оверлей скриншота держит экран со всем, что на нём, — под замок его не оставлять
        if self.st.snap.is_some() {
            self.snap_close();
        }
        self.screen_time_reset_input();
        self.dismiss_notif_test();
        self.st.lock_at = Some(Instant::now());
        if let Some(en) = self
            .st
            .wm
            .kb_english()
            .filter(|&en| en != self.st.wm.kb_idx)
        {
            self.st.lock_kb = Some(self.st.wm.kb_idx);
            self.st.wm.kb(crate::wm::Kb::Index(en));
        }
        // первый кадр — на копии обоев, полная догонит
        self.wall_need();
        for out in self.output_names() {
            self.wall_extra_need(&out);
        }
        self.st.lock_field.wipe();
        self.st.lock_status.clear();
        self.st.lock_tries.cancel();
        (self.st.lock_fails, self.st.lock_shake) = (0, None);
        self.st.lock_motion = Default::default();
        self.st.lock_seen.set(0);
        let (login, name) = who();
        self.st.lock_name = name;
        self.st.lock_face = portrait(&login).map(Rc::new);
        match self.lock_state.lock(&self.qh) {
            Ok(l) => {
                self.lock = Some(l);
                self.sync_lock_surfs();
                self.air_lock();
            }
            Err(_) => {
                self.st.locked = false;
                self.st.flow_power.set_suspended(false);
                self.flow_suspend_local_actions(false);
                self.restore_kb();
            }
        }
    }

    /// экран блокировки на каждом мониторе, и на подключённом уже под блокировкой. Номера
    /// поверхностей — индексы в lock_surfs, поэтому ушедшие мониторы не вынимаются до разблокировки
    pub(crate) fn sync_lock_surfs(&mut self) {
        let Some(l) = self.lock.as_ref() else { return };
        for o in self.outputs.outputs().collect::<Vec<_>>() {
            if self.lock_surfs.iter().any(|ls| ls.wl == o) || self.lock_surfs.len() >= 64 {
                continue;
            }
            let name = self
                .outputs
                .info(&o)
                .and_then(|i| i.name.clone())
                .unwrap_or_default();
            let surface = self.compositor.create_surface(&self.qh);
            let sid = LOCK_BASE + self.lock_surfs.len() as u32;
            let frac = self
                .frac_mgr
                .as_ref()
                .map(|m| m.get_fractional_scale(&surface, &self.qh, sid));
            let vp = self
                .viewporter
                .as_ref()
                .map(|v| v.get_viewport(&surface, &self.qh, ()));
            let ls = l.create_lock_surface(surface, &o, &self.qh);
            self.lock_surfs.push(LockSurf {
                s: ls,
                wl: o,
                output: name,
                w: 0,
                h: 0,
                pool: None,
                zones: vec![],
                dirty: false,
                scale: 1.0,
                frac,
                vp,
            });
        }
    }
    pub fn unlock(&mut self) {
        if let Some(l) = self.lock.take() {
            l.unlock();
        }
        self.drop_lock_surfs();
        self.st.locked = false;
        self.st.flow_power.set_suspended(false);
        self.flow_suspend_local_actions(false);
        self.st.lock_field.wipe();
        // до следующего раза картинка и крупные буквы не нужны
        self.st.lock_face = None;
        self.st.lock_base.borrow_mut().clear();
        self.res.lfonts = None;
        self.restore_kb();
        // обои под замком чёткие: отсюда они и расплываются
        self.air_hop(true);
        let _ = self.conn.roundtrip();
        self.dirty_all();
    }

    /// вернуть раскладку, что была до блокировки, если на экране пароля её не меняли
    fn restore_kb(&mut self) {
        let Some(prev) = self.st.lock_kb.take() else {
            return;
        };
        if self.st.wm.kb_english() == Some(self.st.wm.kb_idx) {
            self.st.wm.kb(crate::wm::Kb::Index(prev));
        }
    }

    /// поверхности блокировки — со своими масштабом и viewport
    pub(crate) fn drop_lock_surfs(&mut self) {
        for l in self.lock_surfs.drain(..) {
            if let Some(f) = l.frac {
                f.destroy();
            }
            if let Some(v) = l.vp {
                v.destroy();
            }
        }
    }

    pub(crate) fn draw_lock(&mut self, i: usize) {
        let main = self.lock_surfs[i].output == self.focus_out() || self.lock_surfs.len() == 1;
        let ls = &mut self.lock_surfs[i];
        ls.dirty = false;
        let (w, h) = (ls.w, ls.h);
        if w <= 0 || h <= 0 {
            return;
        }
        let (pw, ph) = if ls.vp.is_none() || ls.scale == 1.0 {
            (w, h)
        } else {
            crate::gfx::phys(w, h, ls.scale)
        };
        let up = (pw, ph) != (w, h);
        let need = (pw * ph * 4) as usize;
        if ls.pool.as_ref().map(|p| p.len() < need).unwrap_or(true) {
            ls.pool = SlotPool::new(need * 2, &self.shm).ok();
        }
        let Some(pool) = ls.pool.as_mut() else { return };
        let Ok((buffer, bytes)) = pool.create_buffer(pw, ph, pw * 4, wl_shm::Format::Argb8888)
        else {
            return;
        };
        let (out_ptr, out_len) = (bytes.as_mut_ptr() as *mut u32, bytes.len() / 4);
        let mut scratch: Vec<u32> = if up {
            vec![0; (w * h) as usize]
        } else {
            vec![]
        };
        let buf: &mut [u32] = if up {
            &mut scratch
        } else {
            unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) }
        };
        let sid = LOCK_BASE + i as u32;
        let ptr = self.ptr.filter(|p| p.0 == sid).map(|p| (p.1, p.2));
        let mut ui = Ui {
            cv: Canvas::new(buf, w, h),
            f: self.res.lfonts.get_or_insert_with(|| crate::font::Fonts::with(crate::font::LOCK)),
            ic: &mut self.res.icons,
            t: self.st.t,
            zones: vec![],
            ptr,
            down: false,
            anim: false,
            blink: self.st.blink,
            tr: crate::i18n::tr,
        };
        crate::lock::draw(&mut ui, &self.st, &ls.output, w, h, main);
        let anim = ui.anim;
        ls.zones = std::mem::take(&mut ui.zones);
        drop(ui);
        if up {
            crate::gfx::upscale(
                &scratch,
                w,
                h,
                unsafe { std::slice::from_raw_parts_mut(out_ptr, out_len) },
                pw,
                ph,
            );
        }
        let surf = ls.s.wl_surface().clone();
        if let Some(vp) = &ls.vp {
            vp.set_destination(w, h);
        }
        surf.damage_buffer(0, 0, pw, ph);
        if anim {
            surf.frame(&self.qh, surf.clone());
        }
        let _ = buffer.attach_to(&surf);
        surf.commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks() {
        let dir = std::env::var("HIKARI_TEST_SHOTS").ok();
        // свои обои для снимка: LOCK_WALL=путь; без них — светлый и тёмный переход
        let own = std::env::var("LOCK_WALL").ok().and_then(|p| image::open(p).ok()).map(|i| i.resize_to_fill(1920, 1080, image::imageops::FilterType::Triangle).to_rgb8());
        let mut f = crate::font::Fonts::with(crate::font::LOCK);
        let mut icons = crate::icons::Icons::new("Adwaita");
        for (name, lum, (w, h)) in [("dark", 60, (1920, 1080)), ("light", 225, (1920, 1080)), ("small", 90, (1280, 720)), ("tall", 90, (1080, 1920))] {
            let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
            st.set.animations = false;
            st.wall = Some(match &own {
                Some(i) => Img { w: 1920, h: 1080, px: i.pixels().map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])).collect() },
                None => Img { w: 64, h: 36, px: (0..64 * 36).map(|i| 0xff000000 | (lum - i / 64) << 16 | lum << 8 | (lum + 20)).collect() },
            }.into());
            st.lock_name = "Имя Фамилия".into();
            st.wm.kb_names = vec!["English (US)".into(), "Russian".into()];
            st.sys.bat = Some(crate::sys::Bat { pct: 82, ..Default::default() });
            st.set.weather_city = "Берлин".into();
            st.weather = crate::weather::Weather { key: crate::weather::key(&st.set), ..crate::weather_ui::example() };
            st.lock_at = Some(Instant::now());
            for shot in ["rest", "typing", "wrong", "busy"] {
                st.lock_field.set(match shot { "typing" => "12345678", "busy" => "очень длинный пароль целиком", _ => "" });
                st.lock_fails = u32::from(shot == "wrong") as _;
                st.lock_status = if shot == "busy" { CHECKING.into() } else { String::new() };
                if shot == "typing" {
                    (st.media.title, st.media.artist) = ("Resonance".into(), "HOME".into());
                }
                let mut buf = vec![0u32; (w * h) as usize];
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: true, tr: crate::i18n::tr,
                };
                draw(&mut ui, &st, "t", w, h, true);
                let has = |a: Act| ui.zones.iter().any(|z| z.act == a);
                assert!(has(Act::LockField) && has(Act::Kb), "{name} {shot}");
                assert_eq!(has(Act::LockGo), shot == "typing", "{name} {shot}");
                for z in &ui.zones {
                    assert!(z.r.x >= 0 && z.r.y >= 0 && z.r.right() <= w && z.r.bottom() <= h, "{name} {shot} {:?}", z.act);
                }
                drop(ui);
                if let Some(dir) = &dir {
                    let rgb = buf.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                    image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(format!("{dir}/lock-{name}-{shot}.png")).unwrap();
                }
            }
        }
    }

    /// раскадровка: набор, стирание, проверка и ошибка
    #[test]
    fn typing_is_alive_and_settles() {
        let mut f = crate::font::Fonts::with(crate::font::LOCK);
        let mut icons = crate::icons::Icons::new("Adwaita");
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let (w, h) = (300, 150);
        let mut sheet = image::RgbImage::new(300 * 6, 150 * 5);
        let mut frame = |st: &State| {
            let mut buf = vec![0xff3a5a78u32; (w * h) as usize];
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            let r = R::new(38, 40, FIELD.0, FIELD.1);
            field(&mut ui, st, r);
            spilled(&mut ui, st, r);
            let anim = ui.anim;
            drop(ui);
            (anim, buf)
        };
        let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
        frame(&st);
        for row in 0..5u32 {
            match row {
                0 => st.lock_field.set("a"),
                1 => st.lock_field.set("abcdef"),
                2 => st.lock_field.set("ab"),
                3 => {
                    st.lock_field.set("abcdefgh");
                    st.lock_status = CHECKING.into();
                }
                _ => {
                    st.lock_status.clear();
                    st.lock_lost = 8;
                    st.lock_field.set("");
                    st.lock_shake = Some(Instant::now());
                }
            }
            for col in 0..6u32 {
                for _ in 0..3 {
                    wait(12);
                    let (anim, buf) = frame(&st);
                    assert!(anim || col > 1, "ряд {row}: замерло сразу");
                    for (i, p) in buf.iter().enumerate() {
                        let (x, y) = (i as u32 % 300 + col * 300, i as u32 / 300 + row * 150);
                        sheet.put_pixel(x, y, image::Rgb([(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
                    }
                }
            }
        }
        // всё доехало — кадры больше не нужны
        for _ in 0..80 {
            wait(12);
            frame(&st);
        }
        assert!(!frame(&st).0, "в покое кадров быть не должно");
        if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
            sheet.save(format!("{dir}/lock-typing-frames.png")).unwrap();
        }
    }

    #[test]
    fn cancelled_checks_do_not_open_or_pile_up() {
        let mut t = Tries::default();
        let a = t.go().unwrap();
        t.cancel();
        let b = t.go().unwrap();
        // ответ отменённой не нужен, даже если пришёл последним
        assert_eq!(t.done(a), (false, None));
        assert_eq!(t.done(b), (true, None));
        assert_eq!(t.done(a), (false, None));
        // три идут — четвёртая ждёт, пока одна не закончится
        let old: Vec<u64> = (0..3).map(|_| { let n = t.go().unwrap(); t.cancel(); n }).collect();
        assert_eq!(t.go(), None);
        let (needed, next) = t.done(old[0]);
        assert!(!needed);
        assert_eq!(t.done(old[1]), (false, None));
        assert_eq!(t.done(next.unwrap()), (true, None));
        // отменили ожидавшую — запускать нечего
        let mut t = Tries::default();
        let old: Vec<u64> = (0..3).map(|_| t.go().unwrap()).collect();
        t.go();
        t.cancel();
        assert_eq!(t.done(old[2]), (false, None));
    }

    /// часы замка встают на место виджета, а от виджета в углу берут только размер
    #[test]
    fn clock_follows_the_widget() {
        let (w, h) = (1920, 1080);
        let top = Spot { cx: 960, cy: 250, size: 180 };
        assert_eq!(top.after(w, h), top);
        let side = Spot { cx: 300, cy: 250, size: 180 };
        assert_eq!(side.after(w, h), Spot { size: 180, ..Spot::usual(w, h) });
        assert_eq!(Spot { size: 20, ..top }.after(w, h).size, 105);
        assert_eq!(Spot { cy: 900, ..top }.after(w, h), Spot { size: 180, ..Spot::usual(w, h) });
        // виджет и замок рисуют цифры точка в точку
        let mut f = crate::font::Fonts::with(crate::font::LOCK);
        let mut icons = crate::icons::Icons::new("");
        let st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        let r = R::new(560, 80, 800, 260);
        let spot = crate::widget_clock_serif::place(&mut f, r, true);
        assert_eq!(spot.after(w, h), spot);
        let mut shot = |body: &mut dyn FnMut(&mut Ui)| {
            let mut buf = vec![0xff101010u32; (w * h) as usize];
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            body(&mut ui);
            drop(ui);
            let lit: Vec<(i32, i32)> = buf.iter().enumerate().filter(|(_, p)| (*p & 255) > 100).map(|(i, _)| (i as i32 % w, i as i32 / w)).collect();
            let (x, y) = (lit.iter().map(|p| p.0), lit.iter().map(|p| p.1));
            (x.clone().min(), x.max(), y.clone().min(), y.max())
        };
        // ночь с нулём впереди, день, вечер; однозначное и двузначное число
        for (day, hour, min) in [(1, 3, 13), (1, 13, 5), (31, 19, 13), (8, 0, 0)] {
            let tm = crate::clock::Tm { day, hour, min, ..crate::clock::local_now() };
            let time = hikari_px::time::digits(&tm);
            let a = shot(&mut |ui| stamp(ui, spot, &date(&tm), &time, &None));
            let b = shot(&mut |ui| crate::widget_clock_serif::draw(ui, r, &tm, true, white(1.0)));
            let ends = |e: (Option<i32>, Option<i32>, Option<i32>, Option<i32>)| [e.0, e.1, e.2, e.3].map(Option::unwrap);
            // замок подсвечивает буквы фоном: бледная кромка даты может не дотянуть до порога
            assert!(ends(a).iter().zip(ends(b)).all(|(a, b)| (a - b).abs() <= 1), "{hour}:{min} {a:?} {b:?}");
        }
    }

    #[test]
    fn date_starts_with_a_capital_letter() {
        let s = date(&crate::clock::local_now());
        assert!(s.chars().next().unwrap().is_uppercase(), "{s}");
    }

    #[test]
    #[ignore]
    fn frame_cost() {
        let (w, h) = (1920, 1080);
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        st.wall = Some(Img { w, h, px: (0..w * h).map(|i| 0xff304050 + (i % 97) as u32).collect() }.into());
        st.lock_field.set("abcdef");
        let mut f = crate::font::Fonts::with(crate::font::LOCK);
        let mut icons = crate::icons::Icons::new("Adwaita");
        let mut buf = vec![0u32; (w * h) as usize];
        let at = Instant::now();
        for _ in 0..40 {
            let mut ui = Ui {
                cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: true, tr: crate::i18n::tr,
            };
            draw(&mut ui, &st, "t", w, h, true);
        }
        println!("блокировка: {:.1} мс на кадр", at.elapsed().as_secs_f32() * 25.0);
    }
}
