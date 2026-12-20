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
const LABEL: f32 = 0.44;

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
        if !is_card(st, w) {
            continue;
        }
        if wave && w.progress != "flat" {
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

/// пройденная часть полосы: змейка, плоская или пиксельная волна; дальше — тонкая линия
#[allow(clippy::too_many_arguments)]
fn progress(ui: &mut Ui, st: &State, r: R, c: C, look: &str, amp: f32, phase: f32) {
    let t = ui.t;
    let m = &st.media;
    let k = st
        .seek
        .unwrap_or((m.now_pos() / m.length.max(0.001)) as f32)
        .clamp(0.0, 1.0);
    let hov = ui.hover(r) || st.seek.is_some();
    let mid = r.y + r.h / 2;
    let kx = r.x + (r.w as f32 * k) as i32;
    // остаток: тонкая линия
    if r.right() - kx > 6 {
        ui.cv.fill(
            R::new(kx + 6, mid - 1, r.right() - kx - 6, 2),
            if hov { t.text_faint } else { t.border },
        );
    }
    let a = (r.h / 2 - 3) as f32;
    let len = (r.h as f32 * 1.6).max(16.0);
    let end = kx - 4;
    // волна растёт от бегунка к началу и распрямляется от начала к бегунку: у каждой точки свой
    // ход, плавный в начале и в конце
    let span = (end - r.x).max(1) as f32;
    const SPREAD: f32 = 0.6;
    let wave = |x: i32| {
        let d = (end - x) as f32 / span;
        let k = ((amp * (1.0 + SPREAD) - d) / SPREAD).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        ((x - r.x) as f32 / len * std::f32::consts::TAU - phase).sin() * a * k
    };
    match look {
        "flat" => {
            if end > r.x {
                ui.cv.fill(R::new(r.x, mid - 2, end - r.x, 4), c);
            }
        }
        "pixel" => {
            let cell = 3;
            let mut prev: Option<i32> = None;
            let mut x = r.x;
            while x + cell <= end {
                let y = mid - cell / 2 + (wave(x + cell / 2) / cell as f32).round() as i32 * cell;
                // ступенька: дотянуть до прошлой клетки по вертикали
                let (y0, y1) = match prev {
                    Some(p) if p != y => (p.min(y), p.max(y)),
                    _ => (y, y),
                };
                ui.cv.fill(R::new(x, y0, cell, y1 - y0 + cell), c);
                prev = Some(y);
                x += cell;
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
    let kh = if hov { r.h } else { r.h - 4 };
    ui.cv.fill(R::new(kx - 2, mid - kh / 2, 4, kh), t.text_hi);
    ui.zone(r, Act::MediaSeek, Cur::Pointer);
}

/// стереть левые углы обложки снаружи скругления подложки (widgets::plate_corner)
fn cut_corners(ui: &mut Ui, w: &Widget, a: R) {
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
        let rad = r.h as f32 * 0.75;
        (rad, r.x as f32 + rad * 0.1, r.y as f32 + r.h as f32 / 2.0)
    } else {
        // центр — чуть внутри угла: видно больше четверти обложки; низ диска — над нижней рамкой
        let rad = (r.h - p - 4) as f32 / 1.12;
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
        progress(ui, st, pr, c, or(&w.progress, "snake"), a, now * 4.0);
    } else {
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
    progress(ui,st,r,c,or(&w.progress,"snake"),amp(st.media.playing()),phase*4.0);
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
        progress(ui, st, pr, c, or(&w.progress, "snake"), a, now * 4.0);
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
