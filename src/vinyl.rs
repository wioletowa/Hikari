// Карточка музыки (виджет стола): слева обложка или пиксельная пластинка — «из угла» или
// «крупно», в центре диска обложка трека, крутится, пока играет. Справа название, исполнитель,
// полоса (змейка, плоская или пиксельная волна) и кнопки. Щелчок по диску — пауза, колесо —
// следующий / прошлый трек.

use crate::app::State;
use crate::config::Widget;
use crate::font::PX;
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Tone, Ui};

/// сторона одного «пикселя» пластинки
const CELL: i32 = 3;
/// 6 оборотов в минуту: медленно, обложку видно
const RPS: f64 = 6.0 / 60.0;
/// доля радиуса под обложку
const LABEL: f32 = 0.60;

fn is_card(st: &State, w: &Widget) -> bool {
    (w.on || crate::flow_extras::vinyl_revealed(st, w))
        && w.kind == "media" && crate::widgets::media_look(w) == "card"
}

/// виджетам музыки нужны частые кадры (tick.rs): шаг в мс и какие виджеты. Пластинка
/// крутится ~12 кадров в секунду; змейка карточки бежит, пока играет, и распрямляется после паузы
pub fn frames(st: &State) -> Option<(u64, Vec<u32>)> {
    if st.media.title.is_empty() {
        return None;
    }
    let playing = st.media.playing();
    let wave = playing || amp(false) > 0.0;
    let mut ids = vec![];
    let mut step = u64::MAX;
    for w in &st.set.widgets {
        // «обложка»: диска нет, змейка — пока известна длина трека и если размер её вмещает
        if w.on && w.kind == "media" && crate::widgets::media_look(w) == "cover" {
            let fits = st
                .widget_frames
                .get(&w.id)
                .is_some_and(|(_, r)| crate::widget_media_styles::cover_has_snake(*r));
            if wave && st.media.length > 0.0 && fits {
                ids.push(w.id);
                step = step.min(33);
            }
            continue;
        }
        if !is_card(st, w) {
            continue;
        }
        if wave && w.progress != "flat" && st.media.length > 0.0 {
            ids.push(w.id);
            step = step.min(33);
        } else if playing && has_disc(w) {
            ids.push(w.id);
            step = step.min(80);
        }
    }
    (!ids.is_empty()).then_some((step, ids))
}

/// пиксельный винил в квадрате disc (сторона кратна CELL), только клетки внутри clip; в центре —
/// обложка трека, крутится по позиции; shadow — тень под диском (без подложки)
fn paint_disc(ui: &mut Ui, st: &State, disc: R, clip: R, c: C, shadow: bool, pixel: bool) {
    let t = ui.t;
    let m = &st.media;
    let d = disc.w;
    let inside = |q: R| q.x >= clip.x && q.y >= clip.y && q.right() <= clip.right() && q.bottom() <= clip.bottom();
    let live = !m.title.is_empty();
    let art = if live {
        cover(st, pixel)
    } else {
        None
    };
    let smooth = !pixel && art.as_ref().is_some_and(|i| i.w > 0 && i.h > 0);
    let ang = if live {
        (m.now_pos() * RPS * std::f64::consts::TAU) as f32
    } else {
        0.0
    };
    let (sa, ca) = ang.sin_cos();

    let n = d / CELL;
    let half = n as f32 / 2.0;
    let vinyl = C::hex(0x131313);
    let groove = C::hex(0x1c1c1c);
    let rim = C::hex(0x2a2a2a);
    let lead = C::hex(0x0c0c0c);
    let shine = C::hex(0xd8d8d8);
    // тень под диском: без подложки он висит прямо над обоями
    if shadow {
        for j in 0..n {
            for i in 0..n {
                let (dx, dy) = (i as f32 + 0.5 - half, j as f32 + 0.5 - half);
                let q = R::new(disc.x + i * CELL + CELL, disc.y + j * CELL + CELL, CELL, CELL);
                if (dx * dx + dy * dy).sqrt() / half <= 1.0 && inside(q) {
                    ui.cv.fill(q, C(0xff000000).alpha(0.3));
                }
            }
        }
    }
    for j in 0..n {
        for i in 0..n {
            let (dx, dy) = (i as f32 + 0.5 - half, j as f32 + 0.5 - half);
            let rr = (dx * dx + dy * dy).sqrt() / half;
            if rr > 1.0 {
                continue;
            }
            let cell = R::new(disc.x + i * CELL, disc.y + j * CELL, CELL, CELL);
            if !inside(cell) {
                continue;
            }
            // гладкая обложка рисуется отдельно, попиксельно (ниже)
            if smooth && rr < LABEL {
                continue;
            }
            let col = if rr < 0.06 {
                // ось проигрывателя
                t.text_dim
            } else if rr < LABEL {
                // обложка, повёрнутая вместе с диском
                let u = (dx * ca + dy * sa) / (half * LABEL);
                let v = (-dx * sa + dy * ca) / (half * LABEL);
                match &art {
                    Some(img) if img.w > 0 && img.h > 0 => {
                        // вписанный в круг квадрат обложки растянут до круга: углы срезаны
                        let k = std::f32::consts::FRAC_1_SQRT_2;
                        let sx = (((u * k + 1.0) / 2.0) * img.w as f32) as i32;
                        let sy = (((v * k + 1.0) / 2.0) * img.h as f32) as i32;
                        let px = img.px[(sy.clamp(0, img.h - 1) * img.w + sx.clamp(0, img.w - 1))
                            as usize];
                        C(0xff000000 | (px & 0xffffff))
                    }
                    // без обложки — бумажная наклейка цветом виджета с кольцом и меткой
                    _ => {
                        let base = if live { c } else { c.lerp(vinyl, 0.75) };
                        if (0.78..0.86).contains(&(rr / LABEL)) || (u > 0.5 && v.abs() < 0.12) {
                            base.lerp(C::hex(0x000000), 0.35)
                        } else {
                            base
                        }
                    }
                }
            } else if rr > 0.965 {
                rim
            } else if rr < LABEL + 0.05 || rr > 0.92 {
                // гладкие дорожки у наклейки и у края
                lead
            } else if (i + j) % 2 == 0 && ((rr * half) as i32) % 2 == 0 {
                groove
            } else if ((rr * half) as i32) % 2 == 0 {
                groove.lerp(vinyl, 0.5)
            } else {
                vinyl
            };
            // блик: две полосы света крест-накрест, неподвижные — диск крутится под ними
            let col = if rr >= LABEL + 0.05 && rr <= 0.965 {
                let th = dy.atan2(dx) + 0.75;
                let s = (2.0 * th).cos().max(0.0).powi(10);
                if s > 0.05 {
                    col.lerp(shine, s * 0.22)
                } else {
                    col
                }
            } else {
                col
            };
            ui.cv.fill(cell, col);
        }
    }
    // без пикселизации: обложка в середине — по пикселю, повёрнутая, с ровным краем круга
    if let (true, Some(img)) = (smooth, &art) {
        let lr = d as f32 / 2.0 * LABEL;
        let (cx, cy) = (disc.x as f32 + d as f32 / 2.0, disc.y as f32 + d as f32 / 2.0);
        let k = std::f32::consts::FRAC_1_SQRT_2;
        let n = lr.ceil() as i32;
        for py in -n..n {
            for px in -n..n {
                let (dx, dy) = (px as f32 + 0.5, py as f32 + 0.5);
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > lr + 0.5 {
                    continue;
                }
                let q = R::new(cx as i32 + px, cy as i32 + py, 1, 1);
                if !inside(q) {
                    continue;
                }
                let col = if dist < lr * 0.06 / LABEL {
                    t.text_dim
                } else {
                    let u = (dx * ca + dy * sa) / lr;
                    let v = (-dx * sa + dy * ca) / lr;
                    let sx = (((u * k + 1.0) / 2.0) * img.w as f32) as i32;
                    let sy = (((v * k + 1.0) / 2.0) * img.h as f32) as i32;
                    let p = img.px[(sy.clamp(0, img.h - 1) * img.w + sx.clamp(0, img.w - 1)) as usize];
                    C(0xff000000 | (p & 0xffffff))
                };
                // край круга сглажен
                let cov = (lr + 0.5 - dist).clamp(0.0, 1.0);
                ui.cv.fill(q, if cov < 1.0 { col.alpha(cov) } else { col });
            }
        }
    }
    // колесо и щелчок — по видимой части диска
    let vis = R::new(
        disc.x.max(clip.x),
        disc.y.max(clip.y),
        disc.right().min(clip.right()) - disc.x.max(clip.x),
        disc.bottom().min(clip.bottom()) - disc.y.max(clip.y),
    );
    ui.zone(vis, Act::Vinyl, Cur::Pointer);
}

thread_local! {
    static WHEEL_AT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

impl crate::app::App {
    /// колесо над пластинкой: вниз — следующий трек, вверх — прошлый; тачпад сыплет шагами,
    /// поэтому не чаще раза в 0.4 с
    pub fn vinyl_wheel(&mut self, up: bool) {
        let now = std::time::Instant::now();
        let busy = WHEEL_AT.with(|c| c.get().is_some_and(|t| now.duration_since(t).as_millis() < 400));
        if busy {
            return;
        }
        WHEEL_AT.with(|c| c.set(Some(now)));
        self.media_ctl(if up { "previous" } else { "next" });
    }
}

// ───── карточка: обложка слева, справа название, исполнитель, полоса и кнопки ─────

/// размер карточки без запаса рамки
pub fn card_size(size: &str) -> (i32, i32) {
    match size {
        "s" => (360, 120),
        "l" => (600, 200),
        _ => (460, 152),
    }
}

thread_local! {
    /// играло ли в прошлый раз и когда это сменилось: змейка выпрямляется и изгибается плавно
    static PLAY: std::cell::Cell<(bool, Option<std::time::Instant>)> =
        const { std::cell::Cell::new((false, None)) };
    static T0: std::time::Instant = std::time::Instant::now();
    /// бегунок и растяжка волны: общие у всех карточек, идут плавно
    static REEL: std::cell::Cell<Reel> = const { std::cell::Cell::new(Reel::NEW) };
    /// подъём полосы под мышью — у каждого виджета свой: мышь над одним не шевелит другой
    static LIFT: std::cell::RefCell<std::collections::HashMap<u32, (std::time::Instant, Spring)>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// величина на пружине без перелёта: мягко трогается и мягко встаёт, цель можно менять на ходу
#[derive(Clone, Copy)]
struct Spring {
    x: f32,
    v: f32,
}

impl Spring {
    /// w — резкость: до цели доходит примерно за 5/w секунд
    fn go(&mut self, to: f32, w: f32, dt: f32) {
        let d = self.x - to;
        let k = (self.v + w * d) * dt;
        let e = (-w * dt).exp();
        self.v = (self.v - w * k) * e;
        self.x = to + (d + k) * e;
    }
}

/// полоса в движении; место — доля длины 0..1
#[derive(Clone, Copy)]
struct Reel {
    at: Option<std::time::Instant>,
    /// бегунок
    head: Spring,
    /// до какого места волна ещё волнистая: дальше, до бегунка, нить растянута
    edge: Spring,
    /// где был бегунок, когда начали тянуть
    base: Option<f32>,
}

impl Reel {
    const NEW: Reel = Reel {
        at: None,
        head: Spring { x: 0.0, v: 0.0 },
        edge: Spring { x: 0.0, v: 0.0 },
        base: None,
    };

    /// шаг на dt секунд: k — где трек (или мышь), seeking — тянут, pace — доля трека в секунду,
    /// пока играет. true — всё встало на места, частые кадры не нужны
    fn step(&mut self, k: f32, seeking: bool, pace: f32, dt: f32) -> bool {
        // место, где взялись, — до того как бегунок тронулся к мыши
        let base = *self.base.get_or_insert(self.head.x);
        // за мышью — живо, к новому месту после щелчка или скачка плеера — мягче
        self.head.go(k, if seeking { 30.0 } else { 14.0 }, dt);
        if seeking {
            // тянут вперёд — волна расходуется на нить; назад — нить не натянута
            let to = if k > base { (base - (k - base) / 1.2).max(0.0) } else { k };
            self.edge.go(to, 12.0, dt);
        } else {
            self.base = None;
            self.edge.go(self.head.x, 5.0, dt);
        }
        // волна не заходит за бегунок
        self.edge.x = self.edge.x.min(self.head.x);
        // за идущим треком пружина держится чуть позади, на 2·pace/w: это уже покой, иначе на
        // коротких треках кадры не кончались бы. Запас — на округление
        let lag = |w: f32| pace * 2.2 / w;
        (self.head.x - k).abs() < 0.002 + lag(14.0)
            && (seeking || self.head.x - self.edge.x < 0.004 + lag(5.0))
    }
}

/// подъём полосы виджета id к этому кадру: 1 в покое, выше под мышью и при перемотке.
/// Второе — встал на место
fn lift(id: u32, seeking: bool, hov: bool) -> (f32, bool) {
    let to = if seeking { 1.4 } else if hov { 1.2 } else { 1.0 };
    LIFT.with(|c| {
        let mut c = c.borrow_mut();
        let now = std::time::Instant::now();
        let (at, s) = c.entry(id).or_insert((now, Spring { x: 1.0, v: 0.0 }));
        s.go(to, 14.0, now.duration_since(*at).as_secs_f32().min(0.05));
        *at = now;
        (s.x, (s.x - to).abs() < 0.01)
    })
}

/// за сколько секунд змейка выпрямляется на паузе и изгибается после неё
const BEND: f32 = 0.9;

/// ход змейки 0..1 (линейно); playing — что сейчас (смена запоминается)
fn amp(playing: bool) -> f32 {
    PLAY.with(|c| {
        let (was, at) = c.get();
        let now = std::time::Instant::now();
        let at = if was != playing {
            c.set((playing, Some(now)));
            Some(now)
        } else {
            at
        };
        let k = at.map_or(1.0, |t| (now.duration_since(t).as_secs_f32() / BEND).min(1.0));
        if playing {
            k
        } else {
            1.0 - k
        }
    })
}

/// круг из клеток cell: «пиксельный кружок»
fn px_disc(ui: &mut Ui, cx: i32, cy: i32, rad: i32, cell: i32, col: C) {
    let n = (rad / cell).max(1);
    let half = n as f32;
    for j in -n..n {
        for i in -n..n {
            let (dx, dy) = (i as f32 + 0.5, j as f32 + 0.5);
            if (dx * dx + dy * dy).sqrt() <= half {
                ui.cv.fill(R::new(cx + i * cell, cy + j * cell, cell, cell), col);
            }
        }
    }
}

/// заглушка без обложки: пиксельная кассета цветом виджета, катушки крутятся, пока играет
fn cassette(ui: &mut Ui, a: R, c: C, t: &crate::theme::Theme, turn: f32) {
    let cell = (a.w / 32).max(2);
    let dark = C::hex(0x101010);
    // фон: сверху вниз от приглушённого цвета виджета к тёмному, полосами по клетке
    let rows = (a.h + cell - 1) / cell;
    for j in 0..rows {
        let k = j as f32 / rows.max(1) as f32;
        let y = a.y + j * cell;
        ui.cv.fill(
            R::new(a.x, y, a.w, cell.min(a.bottom() - y)),
            c.lerp(dark, 0.55 + 0.3 * k),
        );
    }
    let n = a.w / cell;
    let g = |i: i32| i * cell;
    // корпус
    let (bx, by, bw, bh) = (n * 3 / 20, n * 3 / 10, n * 14 / 20, n * 9 / 20);
    let body = R::new(a.x + g(bx), a.y + g(by), g(bw), g(bh));
    ui.cv.fill(body.inset(-cell), dark.alpha(0.5));
    ui.cv.fill(body, c);
    // наклейка и окошко
    let lab = R::new(body.x + g(1), body.y + g(1), body.w - g(2), g(bh * 2 / 3));
    ui.cv.fill(lab, c.lerp(WHITE_ISH, 0.55));
    ui.cv.fill(R::new(lab.x, lab.y + g(1), lab.w, cell), c.lerp(dark, 0.2));
    let win = R::new(lab.x + g(bw / 5), lab.y + g(2), lab.w - g(bw * 2 / 5), lab.h - g(3));
    ui.cv.fill(win, dark);
    // две катушки со спицами
    let rr = (win.h / 2 - cell).max(cell);
    for cx in [win.x + win.h / 2, win.right() - win.h / 2] {
        let cy = win.y + win.h / 2;
        px_disc(ui, cx, cy, rr, cell, c.lerp(t.text_hi, 0.3));
        for s in 0..3 {
            let th = turn + s as f32 * std::f32::consts::TAU / 3.0;
            let (sx, sy) = (th.cos(), th.sin());
            let d = (rr - cell) as f32;
            ui.cv.fill(
                R::new(
                    cx + (sx * d) as i32 / cell * cell - cell / 2,
                    cy + (sy * d) as i32 / cell * cell - cell / 2,
                    cell,
                    cell,
                ),
                dark,
            );
        }
        ui.cv.fill(R::new(cx - cell / 2, cy - cell / 2, cell, cell), dark);
    }
    // нижняя трапеция с отверстиями
    let fy = body.bottom() - g(2);
    ui.cv.fill(R::new(body.x + g(3), fy, body.w - g(6), g(2)), c.lerp(dark, 0.35));
    for hx in [body.x + g(5), body.right() - g(6)] {
        ui.cv.fill(R::new(hx, fy + cell / 2, cell, cell), dark);
    }
}
const WHITE_ISH: C = C(0xfff4f0ea);

/// клетка пиксельной волны
const PIX: i32 = 2;

/// пройденная часть полосы: змейка, плоская или пиксельная волна; дальше — тонкая линия.
/// id — чей подъём под мышью; zone — где ловить мышь (None — перемотать нельзя)
#[allow(clippy::too_many_arguments)]
fn progress(ui: &mut Ui, st: &State, id: u32, r: R, zone: Option<R>, c: C, look: &str, amp: f32, phase: f32) {
    let t = ui.t;
    let m = &st.media;
    let k = st
        .seek
        .unwrap_or((m.now_pos() / m.length.max(0.001)) as f32)
        .clamp(0.0, 1.0);
    let hov = zone.is_some_and(|z| ui.hover(z)) || st.seek.is_some();
    let mid = r.y + r.h / 2;
    let reel = REEL.with(|c| {
        let mut q = c.get();
        let now = std::time::Instant::now();
        let gap = q.at.map(|t| now.duration_since(t).as_secs_f32());
        q.at = Some(now);
        match gap {
            // полосу давно не рисовали: сразу на место
            None | Some(2.0..) => {
                q = Reel { at: q.at, ..Reel::NEW };
                q.head.x = k;
                q.edge.x = k;
            }
            Some(dt) => {
                let pace = if m.playing() { (1.0 / m.length.max(1.0)) as f32 } else { 0.0 };
                if !q.step(k, st.seek.is_some(), pace, dt.min(0.05)) {
                    ui.anim = true;
                }
            }
        }
        c.set(q);
        q
    });
    let (lift, still) = lift(id, st.seek.is_some(), hov);
    if !still {
        ui.anim = true;
    }
    let kx = r.x + (r.w as f32 * reel.head.x).round() as i32;
    // остаток: тонкая линия, у пиксельной волны — точки по её же сетке
    if look == "pixel" {
        let mut x = kx + 5;
        x += (r.x - x).rem_euclid(PIX * 4);
        while x + PIX <= r.right() {
            let col = if hov { t.text_dim } else { t.text_faint };
            ui.cv.fill(R::new(x, mid - PIX / 2, PIX, PIX), col);
            x += PIX * 4;
        }
    } else if r.right() - kx > 6 {
        ui.cv.fill(
            R::new(kx + 6, mid - 1, r.right() - kx - 6, 2),
            if hov { t.text_faint } else { t.border },
        );
    }
    let len = (r.h as f32 * 1.6).max(16.0);
    let end = kx - 4;
    // перемотка вперёд — как нить: волна у бегунка распрямляется, чем дальше тянут, тем больше;
    // отпустили — плавно сворачивается обратно. Переход к прямой — шириной в полторы горки
    let edge_x = r.x as f32 + r.w as f32 * reel.edge.x;
    let taut = ((kx as f32 - edge_x) / len).clamp(0.0, 1.0);
    let coil = move |x: i32| -> f32 {
        let f = ((x as f32 - edge_x) / (len * 0.75)).clamp(0.0, 1.0);
        1.0 - f * f * (3.0 - 2.0 * f) * taut
    };
    // в самом начале трека пройдено меньше одной волны — змейка растёт с длиной, а не торчит «V»
    let grown = ((end - r.x) as f32 / len).clamp(0.0, 1.0);
    let swing: f32 = (0.8 * lift).min(1.0);
    let a = (r.h / 2 - 3) as f32 * swing * grown;
    // волна растёт от бегунка к началу и распрямляется от начала к бегунку: у каждой точки свой
    // ход, плавный в начале и в конце
    let span = (end - r.x).max(1) as f32;
    const SPREAD: f32 = 0.6;
    let env = |x: i32| {
        let d = (end - x) as f32 / span;
        let k = ((amp * (1.0 + SPREAD) - d) / SPREAD).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        // концы сходят на нет: змейка не обрывается у начала и плавно входит в бегунок
        let half = len / 2.0;
        let edge = ((x - r.x) as f32 / half).min((end - x) as f32 / half).clamp(0.0, 1.0);
        let edge = edge * edge * (3.0 - 2.0 * edge);
        k * edge * coil(x)
    };
    let wave = |x: i32| ((x - r.x) as f32 / len * std::f32::consts::TAU - phase).sin() * a * env(x);
    match look {
        "flat" => {
            if end > r.x {
                ui.cv.fill(R::new(r.x, mid - 2, end - r.x, 4), c);
            }
        }
        "pixel" => {
            // узор сдвигается ровно на клетку: ступеньки едут как спрайт, а не дрожат от округления
            const PERIOD: i32 = 14;
            let shift = (phase / std::f32::consts::TAU * PERIOD as f32) as i32 % PERIOD;
            // в покое гребень — 2 клетки (в низкой полосе меньше), на ударе — вдвое выше
            let unit = r.h as f32 / 18.0;
            // удар бежит от бегунка назад по волне и гаснет
            let hits = if amp > 0.0 { crate::audio::beats() } else { vec![] };
            let hit = |x: i32| {
                hits.iter()
                    .map(|&(age, v)| {
                        let d = ((end - x) as f32 - age * 190.0) / 22.0;
                        v * (-d * d).exp() * (1.0 - age / 1.1).max(0.0)
                    })
                    .fold(0.0, f32::max)
            };
            let (light, dark) = (C(0xffffffff), C(0xff000000));
            let mut prev: Option<i32> = None;
            for i in 0..(end - r.x).max(0) / PIX {
                let x = r.x + i * PIX;
                let (e, b) = (env(x) * grown * unit, hit(x));
                let s = ((i - shift) as f32 / PERIOD as f32 * std::f32::consts::TAU).sin();
                let up = (s * (2.0 * swing / 0.8 + 1.3 * b) + 0.7 * b) * e;
                let y = mid - PIX - up.round() as i32 * PIX;
                // крутой склон: закрыть просвет до прошлого столбика
                let (y0, y1) = match prev {
                    Some(p) if p < y => (p + PIX, y),
                    Some(p) if p > y => (y, p - PIX),
                    _ => (y, y),
                };
                // верхняя клетка светлее, нижняя темнее — лента с объёмом; удар подсвечивает
                let c = c.lerp(light, 0.4 * b * e.min(1.0));
                ui.cv.fill(R::new(x, y0, PIX, y1 - y0 + PIX * 2), c.lerp(dark, 0.28));
                ui.cv.fill(R::new(x, y0, PIX, y1 - y0 + PIX), c.lerp(light, 0.14));
                prev = Some(y);
            }
        }
        _ => {
            let th = 4;
            let mut prev: Option<i32> = None;
            for x in r.x..end.max(r.x) {
                let y = mid + wave(x).round() as i32;
                let (y0, y1) = match prev {
                    Some(p) => (p.min(y), p.max(y)),
                    None => (y, y),
                };
                ui.cv.fill(R::new(x, y0 - th / 2, 1, y1 - y0 + th), c);
                prev = Some(y);
            }
        }
    }
    // бегунок — вертикальная черта
    let kh = r.h - 4 + (((lift - 1.0) * 10.0).round() as i32).clamp(0, 2) * 2;
    ui.cv.fill(R::new(kx - 2, mid - kh / 2, 4, kh), t.text_hi);
    if let Some(z) = zone {
        ui.zone(z, Act::MediaSeek, Cur::Pointer);
    }
}

/// стереть левые углы обложки снаружи скругления подложки (widgets::plate_corner)
fn cut_corners(ui: &mut Ui, w: &Widget, a: R) {
    if crate::widgets::plate_smooth(w) {
        crate::widget_media_styles::fade_left_corners(
            &mut ui.cv, a, crate::widgets::compact_tile_radius(a),
        );
        return;
    }
    let (rad, cell) = crate::widgets::plate_corner(w);
    if rad == 0 {
        return;
    }
    let rf = rad as f32;
    for j in 0..rad {
        for i in 0..rad {
            // центр клетки от центра скругления
            let dx = rf - i as f32 - 0.5;
            let dy = rf - j as f32 - 0.5;
            if dx * dx + dy * dy > rf * rf {
                let x = a.x + i * cell;
                ui.cv.set(R::new(x, a.y + j * cell, cell, cell), C(0));
                ui.cv.set(R::new(x, a.bottom() - (j + 1) * cell, cell, cell), C(0));
            }
        }
    }
}

/// обложка играющего трека: пиксельная или гладкая крупная
fn cover(st: &State, pixel: bool) -> Option<std::rc::Rc<crate::gfx::Img>> {
    let url = &st.media.art;
    if pixel {
        st.art.get(url).cloned().flatten()
    } else {
        st.art_big.get(url).cloned()
    }
}

/// слева у карточки пластинка, а не обложка
pub fn has_disc(w: &Widget) -> bool {
    matches!(w.disc.as_str(), "corner" | "big")
}

/// кегль названия, сторона кнопок и высота полосы — по высоте колонки
fn metrics(hh: i32) -> (u16, i32, i32) {
    if hh >= 170 {
        (32, 44, 18)
    } else if hh >= 120 {
        (24, 36, 18)
    } else {
        (16, 30, 14)
    }
}

/// карточка с пластинкой: «из угла» — диск выглядывает из верхнего левого угла, не касаясь
/// низа; «крупно» — большой диск слева, срезан сверху и снизу. Полоса выходит из-под диска
fn card_disc(ui: &mut Ui, st: &State, w: &Widget, r: R, c: C) {
    let t = ui.t;
    let m = &st.media;
    let live = !m.title.is_empty();
    let p = if w.frame { 14 } else { 4 };
    let inner = r.inset(p);
    let (fs, bs, ph) = metrics(inner.h);
    let face = crate::font::px(fs);
    let th = fs as i32 + 4;

    let (rad, cx, cy) = if w.disc == "big" {
        let rad = r.h as f32 * 0.70;
        (rad, r.x as f32 + rad * 0.1, r.y as f32 + r.h as f32 / 2.0)
    } else {
        // центр — чуть внутри угла: видно больше четверти обложки; низ диска — над нижней рамкой
        let rad = (r.h - p - 4) as f32 / 1.12 * 0.92;
        (rad, r.x as f32 + rad * 0.12, r.y as f32 + rad * 0.12)
    };
    let d = ((rad * 2.0) as i32 / CELL * CELL).max(CELL * 8);
    let disc = R::new(cx as i32 - d / 2, cy as i32 - d / 2, d, d);
    let (rad, cx, cy) = (
        d as f32 / 2.0,
        disc.x as f32 + d as f32 / 2.0,
        disc.y as f32 + d as f32 / 2.0,
    );
    // правый край диска в полосе строк y0..y1 (без диска там — левый край колонки)
    let gap = 14;
    let after = |y0: i32, y1: i32| -> i32 {
        let (a, b) = (y0 as f32 - cy, y1 as f32 - cy);
        let dy = if a <= 0.0 && b >= 0.0 { 0.0 } else { a.abs().min(b.abs()) };
        if dy >= rad {
            inner.x
        } else {
            ((cx + (rad * rad - dy * dy).sqrt()).ceil() as i32 + gap).max(inner.x)
        }
    };

    let col_h = th + 2 + 18 + 10 + ph + 8 + bs;
    let ty = inner.y + ((inner.h - col_h) / 2).max(0);
    let ay = ty + th + 2;
    let py = ay + 18 + 10;
    let by = py + ph + 8;

    // полоса от левого края: её начало уходит под пластинку
    let pr = R::new(inner.x, py, inner.w, ph);
    if live && m.length > 0.0 {
        let now = T0.with(|t0| t0.elapsed().as_secs_f32());
        let a = amp(m.playing());
        progress(ui, st, w.id, pr, Some(pr), c, or(&w.progress, "snake"), a, now * 4.0);
    } else if !m.live {
        ui.cv.fill(R::new(pr.x, py + ph / 2 - 1, pr.w, 2), t.border);
    }
    paint_disc(ui, st, disc, r, c, !w.frame, w.pixel_art);
    if w.frame {
        cut_corners(ui, w, r);
    }

    let tx = after(ty, ty + th);
    let ax = after(ay, ay + 18);
    if !live {
        ui.text_in(face, R::new(tx, ty, inner.right() - tx, th), "тишина", t.text_faint);
        ui.text_in(PX, R::new(ax, ay, inner.right() - ax, 18), "ничего не играет", t.text_faint);
        return;
    }
    ui.text_in(face, R::new(tx, ty, inner.right() - tx, th), &m.title, t.text);
    if w.label || !m.artist.is_empty() {
        let who = if m.artist.is_empty() { &m.player } else { &m.artist };
        ui.text_in(PX, R::new(ax, ay, inner.right() - ax, 18), who, t.text_dim);
    }
    if m.live {
        let x = after(py, py + ph).max(tx.min(ax));
        crate::widgets::live_mark(ui, R::new(x, py, inner.right() - x, ph), c, t.text_dim, t.border);
    }
    // по центру колонки справа от диска
    let left = after(by, by + bs).max(tx.min(ax));
    buttons(ui, st, R::new(left, by, inner.right() - left, bs), c);
}

/// назад, пауза, вперёд — кнопками шелла, как во всплывашке плеера (popups.rs: 36 / 44 / 36
/// при высоте 32), ряд по центру r по ширине и высоте
fn buttons(ui: &mut Ui, st: &State, r: R, c: C) {
    // залитая кнопка — цветом виджета: на время ряда подменить акцент темы
    let saved = ui.t;
    ui.t.red = c;
    ui.t.ember = c.lerp(saved.text_hi, 0.3);
    ui.t.on_accent = if crate::theme::lightness(c) > 0.6 {
        C::hex(0x111111)
    } else {
        C::hex(0xffffff)
    };
    let h = if r.h >= 34 { 32 } else { 26 };
    let (wg, wp, gap) = if h == 32 { (36, 44, 14) } else { (30, 36, 10) };
    let total = wg * 2 + wp + gap * 2;
    let x = r.x + ((r.w - total) / 2).max(0);
    let y = r.y + (r.h - h) / 2;
    ui.button(R::new(x, y, wg, h), "", "prev", Tone::Ghost, false, true, Act::MediaPrev);
    ui.button(
        R::new(x + wg + gap, y, wp, h),
        "",
        if st.media.playing() { "pause" } else { "play" },
        Tone::Primary,
        false,
        true,
        Act::MediaPlay,
    );
    ui.button(
        R::new(x + wg + gap + wp + gap, y, wg, h),
        "",
        "next",
        Tone::Ghost,
        false,
        true,
        Act::MediaNext,
    );
    ui.t = saved;
}

pub(crate) fn compact_disc(ui:&mut Ui,st:&State,w:&Widget,r:R,c:C) {
    paint_disc(ui,st,r,r,c,false,w.pixel_art);
}

pub(crate) fn compact_progress(ui:&mut Ui,st:&State,w:&Widget,r:R,c:C) {
    let phase=T0.with(|t|t.elapsed().as_secs_f32());
    progress(ui,st,w.id,r,Some(r),c,or(&w.progress,"snake"),amp(st.media.playing()),phase*4.0);
}

/// змейка поверх обложки (виджет музыки «обложка»): светлая, своей темы у картинки нет
pub(crate) fn cover_progress(ui: &mut Ui, st: &State, id: u32, r: R, seek: bool, c: C) {
    let saved = ui.t;
    ui.t.border = c.alpha(0.28);
    ui.t.text_faint = c.alpha(0.45);
    ui.t.text_hi = c;
    // высокая полоса — ради мыши, сама змейка не выше 22
    let h = r.h.min(22);
    let strip = R::new(r.x, r.y + (r.h - h) / 2, r.w, h);
    let phase = T0.with(|t| t.elapsed().as_secs_f32()) * 4.0;
    progress(ui, st, id, strip, seek.then_some(r), c, "snake", amp(st.media.playing()), phase);
    ui.t = saved;
}

pub fn card(ui: &mut Ui, st: &State, w: &Widget, r: R, c: C) {
    if r.h<125 || r.w<246 {
        crate::widgets::compact_media(ui,st,w,r,c);
        return;
    }
    if has_disc(w) {
        card_disc(ui, st, w, r, c);
        return;
    }
    let t = ui.t;
    let m = &st.media;
    let live = !m.title.is_empty();
    let p = if w.frame { 14 } else { 4 };
    let inner = r.inset(p);
    // с подложкой обложка встаёт вплотную к её краям (слева, сверху, снизу); без неё —
    // квадрат во всю высоту с отступом. Колонке справа остаётся не меньше 180
    let flush = w.frame;
    let side = if flush {
        r.h.min(r.w - p - 16 - 180)
    } else {
        inner.h.min(inner.w - 16 - 180)
    }
    .max(32);
    let gap = (side / 8).clamp(10, 28);
    // кегль и кнопки — по высоте колонки, а не обложки (с подложкой та во всю высоту)
    let hh = side.min(inner.h);
    let (fs, bs) = if hh >= 170 {
        (32u16, 44)
    } else if hh >= 120 {
        (24, 36)
    } else {
        (16, 30)
    };
    let face = crate::font::px(fs);
    let th = fs as i32 + 4;
    let ph = if hh >= 120 { 18 } else { 14 };
    let col_h = th + 2 + 18 + 10 + ph + 8 + bs;
    // обложка с колонкой — по центру рамки
    let colw_max = (side as f32 * 2.6) as i32;
    let (art_r, colw) = if flush {
        let a = R::new(r.x, r.y + (r.h - side) / 2, side, side);
        (a, (inner.right() - a.right() - gap).max(60))
    } else {
        let colw = (inner.w - side - gap).min(colw_max).max(60);
        let left = inner.x + (inner.w - (side + gap + colw)).max(0) / 2;
        (R::new(left, inner.y + (inner.h - side) / 2, side, side), colw)
    };
    let art = if live {
        cover(st, w.pixel_art)
    } else {
        None
    };
    let playing = m.playing() && live;
    let now = T0.with(|t0| t0.elapsed().as_secs_f32());
    match &art {
        Some(img) => {
            ui.cv.image_scaled(img, art_r, 1.0);
            if !flush {
                ui.cv.outline(art_r, t.border, 1);
            }
        }
        None => {
            // катушки крутятся по позиции трека: на паузе стоят
            let turn = if live { (m.now_pos() as f32) * 2.0 } else { 0.0 };
            cassette(ui, art_r, if live { c } else { c.lerp(t.bg, 0.6) }, &t, turn);
        }
    }
    // вплотную к подложке: левые углы обложки — по форме её углов
    if flush && art_r.x == r.x {
        cut_corners(ui, w, art_r);
    }
    ui.zone(art_r, Act::Vinyl, Cur::Pointer);

    let x = art_r.right() + gap;
    let cw = colw.min(inner.right() - x);
    let mut y = inner.y + ((inner.h - col_h) / 2).max(0);
    if !live {
        ui.text_in(face, R::new(x, y, cw, th), "тишина", t.text_faint);
        y += th + 2;
        ui.text_in(PX, R::new(x, y, cw, 18), "ничего не играет", t.text_faint);
        y += 18 + 10;
        ui.cv.fill(R::new(x, y + ph / 2 - 1, cw, 2), t.border);
        return;
    }
    ui.text_in(face, R::new(x, y, cw, th), &m.title, t.text);
    y += th + 2;
    if w.label || !m.artist.is_empty() {
        let who = if m.artist.is_empty() { &m.player } else { &m.artist };
        ui.text_in(PX, R::new(x, y, cw, 18), who, t.text_dim);
    }
    y += 18 + 10;
    let pr = R::new(x, y, cw, ph);
    if m.length > 0.0 {
        let a = amp(playing);
        progress(ui, st, w.id, pr, Some(pr), c, or(&w.progress, "snake"), a, now * 4.0);
    } else if m.live {
        crate::widgets::live_mark(ui, pr, c, t.text_dim, t.border);
    } else {
        ui.cv.fill(R::new(x, y + ph / 2 - 1, cw, 2), t.border);
    }
    y += ph + 8;
    // кнопки под полосой, по центру колонки
    buttons(ui, st, R::new(x, y, cw, bs), c);
}

fn or<'a>(v: &'a str, d: &'a str) -> &'a str {
    if v.is_empty() {
        d
    } else {
        v
    }
}

#[cfg(test)]
mod reel_tests {
    use super::*;
    const DT: f32 = 1.0 / 60.0;

    fn at(k: f32) -> Reel {
        let mut q = Reel::NEW;
        q.head.x = k;
        q.edge.x = k;
        q
    }

    /// прыжок трека, растяжка, отпускание и новый захват на полпути: ни одного рывка за кадр
    #[test]
    fn head_and_stretch_never_jump() {
        let mut q = at(0.2);
        let mut all = |k: f32, seeking: bool, n: usize| {
            for _ in 0..n {
                let (h, e) = (q.head.x, q.edge.x);
                q.step(k, seeking, 0.0, DT);
                assert!((q.head.x - h).abs() < 0.13, "head {h} -> {}", q.head.x);
                assert!((q.edge.x - e).abs() < 0.06, "edge {e} -> {}", q.edge.x);
                assert!(q.edge.x <= q.head.x);
            }
            q
        };
        let end = all(0.8, false, 60);
        assert!((end.head.x - 0.8).abs() < 0.002);
        all(0.3, false, 60);
        let q = all(0.6, true, 60);
        // протянули на 0.3: волна кончается раньше места, где взялись
        assert!((q.edge.x - 0.05).abs() < 0.01, "{}", q.edge.x);
        all(0.6, false, 12);
        all(0.7, true, 12);
        let q = all(0.7, false, 180);
        assert!(q.head.x - q.edge.x < 0.004);
    }

    #[test]
    fn settles_so_frames_can_stop() {
        let mut q = at(0.2);
        assert!(!q.step(0.7, false, 0.0, DT));
        assert!((0..240).any(|_| q.step(0.7, false, 0.0, DT)));
        assert!(q.step(0.7, false, 0.0, DT));
    }

    /// трек идёт: отставание пружин от него — не повод рисовать каждый кадр, даже на коротком
    #[test]
    fn settles_while_a_short_track_plays() {
        for len in [5.0f32, 30.0, 60.0, 300.0] {
            for dt in [1.0 / 30.0, DT, 1.0 / 144.0] {
                let (mut q, mut k, mut t) = (at(0.1), 0.1, 0.0);
                let mut still = false;
                while t < 3.0 {
                    t += dt;
                    k += dt / len;
                    still = q.step(k, false, 1.0 / len, dt);
                }
                assert!(still, "{len} s, dt {dt}");
            }
        }
    }

    /// первый же кадр после простоя просит следующий: бегунок под мышью подрастает; соседний
    /// виджет при этом стоит
    #[test]
    fn hover_lifts_only_its_own_widget() {
        assert_eq!(lift(1, false, false), (1.0, true));
        assert!(!lift(1, false, true).1);
        let mut x = (1.0, false);
        for _ in 0..60 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            x = lift(1, false, true);
            assert_eq!(lift(2, false, false), (1.0, true));
        }
        assert!(x.1 && x.0 > 1.18, "{x:?}");
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    /// эфир: вместо полосы — метка, перемотки нет и частых кадров она не просит; у трека — есть
    #[test]
    fn live_stream_has_a_mark_and_no_seek() {
        let mut st = State::new(crate::config::Settings::default(), crate::wm::Wm::default());
        st.media.title = "stream".into();
        st.media.artist = "Artist".into();
        st.media.status = "Playing".into();
        let mut w = Widget::new(1, "media");
        w.look = "card".into();
        w.on = true;
        for disc in ["cover", "corner", "big"] {
            w.disc = disc.into();
            st.set.widgets = vec![w.clone()];
            for live in [true, false] {
                (st.media.live, st.media.length) = (live, if live { 0.0 } else { 60.0 });
                let (ww, hh) = (504, 174);
                let mut f = crate::font::Fonts::new();
                let mut ic = crate::icons::Icons::new("");
                let mut data = vec![0; (ww * hh) as usize];
                let mut ui = Ui {
                    cv: crate::gfx::Canvas::new(&mut data, ww, hh),
                    f: &mut f,
                    ic: &mut ic,
                    t: st.t,
                    zones: vec![],
                    ptr: None,
                    down: false,
                    anim: false,
                    blink: false,
                    tr: crate::i18n::tr,
                };
                crate::widgets::draw(&mut ui, &st, 1, ww, hh);
                assert_eq!(ui.zones.iter().any(|z| z.act == Act::MediaSeek), !live, "{disc}");
                drop(ui);
                if let Some(d) = std::env::var_os("HIKARI_SHOT") {
                    let img = image::RgbaImage::from_fn(ww as u32, hh as u32, |x, y| {
                        let p = data[(y * ww as u32 + x) as usize];
                        image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                    });
                    img.save(std::path::Path::new(&d).join(format!("{disc}-{live}.png"))).unwrap();
                }
                assert_eq!(frames(&st).is_some_and(|f| f.0 == 33), !live, "{disc}");
            }
        }
    }
}
