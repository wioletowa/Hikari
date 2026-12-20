// Отрисовка оверлея скриншотов: метки (общие для экрана и сохранённого файла), замороженный
// экран с выделением, лупа, верхняя панель и панель инструментов с подсказками.

use crate::app::State;
use crate::font::PX;
use crate::gfx::{BoxStyle, Canvas, Img, C, R};
use crate::snap::*;
use crate::ui::{Act, Cur, Tone, Ui};

// ── рисование меток (и на экране, и в файле) ───────────────────────────────
/// квадратная кисть size по линии Брезенхэма
pub(crate) fn line(cv: &mut Canvas, a: (i32, i32), b: (i32, i32), size: i32, c: C) {
    let (mut x, mut y) = a;
    let dx = (b.0 - x).abs();
    let dy = -(b.1 - y).abs();
    let sx = if x < b.0 { 1 } else { -1 };
    let sy = if y < b.1 { 1 } else { -1 };
    let mut err = dx + dy;
    let h = size / 2;
    loop {
        cv.set(R::new(x - h, y - h, size, size), c);
        if x == b.0 && y == b.1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

/// Обычные векторные инструменты не читают пиксели экрана.
pub(crate) fn shape(cv: &mut Canvas, m: &Mark, o: (i32,i32), k: f32) {
    let sc = |v: i32| (v as f32 * k).round() as i32;
    let tr = |p: (i32, i32)| (sc(p.0 - o.0), sc(p.1 - o.1));
    let size = sc(m.size).max(1);
    match m.tool {
        Tool::Pen => {
            for w in m.pts.windows(2) {
                line(cv, tr(w[0]), tr(w[1]), size, m.color);
            }
            if m.pts.len() == 1 {
                line(cv, tr(m.pts[0]), tr(m.pts[0]), size, m.color);
            }
        }
        Tool::Arrow => {
            let (Some(a), Some(b)) = (m.pts.first(), m.pts.last()) else {
                return;
            };
            let (a, b) = (tr(*a), tr(*b));
            line(cv, a, b, size, m.color);
            let ang = ((b.1 - a.1) as f32).atan2((b.0 - a.0) as f32);
            let len = (size as f32 * 4.0 + 10.0 * k)
                .min(((b.0 - a.0) as f32).hypot((b.1 - a.1) as f32));
            for d in [2.6f32, -2.6] {
                let e = (
                    b.0 + (len * (ang + d).cos()) as i32,
                    b.1 + (len * (ang + d).sin()) as i32,
                );
                line(cv, b, e, size, m.color);
            }
        }
        Tool::Rect => {
            if let (Some(a), Some(b)) = (m.pts.first(), m.pts.last()) {
                let (a,b) = (tr(*a), tr(*b));
                cv.outline(norm(a.0, a.1, b.0, b.1), m.color, size);
            }
        }
        _ => {}
    }
}

/// метка m; координаты экрана → буфер: (p - o) · k. sb — пикселей снимка на точку экрана (масштаб
/// монитора, бывает дробным: 1.25); на экране k = 1, в файле k = sb
pub fn paint(
    cv: &mut Canvas,
    fonts: &mut crate::font::Fonts,
    m: &Mark,
    base: &Img,
    o: (i32, i32),
    k: f32,
    sb: f32,
    on_accent: C,
) {
    let sc = |v: i32| (v as f32 * k).round() as i32;
    let tr = |p: (i32, i32)| (sc(p.0 - o.0), sc(p.1 - o.1));
    match m.tool {
        Tool::Pen | Tool::Arrow | Tool::Rect => shape(cv,m,o,k),
        Tool::Marker | Tool::Mosaic => {
            let (Some(a), Some(b)) = (m.pts.first(), m.pts.last()) else {
                return;
            };
            let (a, b) = (tr(*a), tr(*b));
            let r = norm(a.0, a.1, b.0, b.1);
            match m.tool {
                Tool::Marker => cv.fill(r, m.color.alpha(0.38)),
                // толщина 2 — лёгкое размытие (не прочесть, но мягко)
                _ if m.size <= 2 => blur(cv, m, r, base, o, k, sb, sc(6).max(2)),
                _ => {
                    // мозаика: средний цвет клетки исходника (база — в своём масштабе: экран × sb);
                    // толщина 4 — клетки как были, 8 — крупные
                    let cell = sc(if m.size >= 8 { 26 } else { 10 }).max(1);
                    let mut y = r.y;
                    while y < r.bottom() {
                        let mut x = r.x;
                        while x < r.right() {
                            let cw = cell.min(r.right() - x);
                            let ch = cell.min(r.bottom() - y);
                            // точка исходника: буфер → экран (÷k + o) → база (×sb)
                            let bx = (((x as f32 / k) + o.0 as f32) * sb)
                                .round()
                                .clamp(0.0, (base.w - 1) as f32)
                                as i32;
                            let by = (((y as f32 / k) + o.1 as f32) * sb)
                                .round()
                                .clamp(0.0, (base.h - 1) as f32)
                                as i32;
                            let (bw, bh) = (
                                (cw as f32 / k * sb).round().max(1.0) as i32,
                                (ch as f32 / k * sb).round().max(1.0) as i32,
                            );
                            let (mut rs, mut gs, mut bs, mut n) = (0u32, 0u32, 0u32, 0u32);
                            let mut yy = by;
                            while yy < (by + bh).min(base.h) {
                                let mut xx = bx;
                                while xx < (bx + bw).min(base.w) {
                                    let p = base.px[(yy * base.w + xx) as usize];
                                    rs += (p >> 16) & 255;
                                    gs += (p >> 8) & 255;
                                    bs += p & 255;
                                    n += 1;
                                    xx += 2;
                                }
                                yy += 2;
                            }
                            let n = n.max(1);
                            cv.set(
                                R::new(x, y, cw, ch),
                                C(0xff000000 | ((rs / n) << 16) | ((gs / n) << 8) | (bs / n)),
                            );
                            x += cell;
                        }
                        y += cell;
                    }
                }
            }
        }
        Tool::Count => {
            let Some(p) = m.pts.first() else { return };
            let p = tr(*p);
            let s = sc(count_side(m.size));
            // протянули: стрелка от края номерка к точке
            if let Some(q) = m.pts.get(1) {
                let q = tr(*q);
                let (dx, dy) = ((q.0 - p.0) as f32, (q.1 - p.1) as f32);
                let len = (dx * dx + dy * dy).sqrt().max(1.0);
                let a = (
                    p.0 + (dx / len * s as f32 / 2.0) as i32,
                    p.1 + (dy / len * s as f32 / 2.0) as i32,
                );
                let lw = sc(match m.size {
                    2 => 2,
                    8 => 5,
                    _ => 3,
                })
                .max(1);
                line(cv, a, q, lw, m.color);
                let ang = dy.atan2(dx);
                let head = (lw as f32 * 3.0 + 6.0 * k)
                    .min(len - s as f32 / 2.0)
                    .max(0.0);
                for d in [2.6f32, -2.6] {
                    let e = (
                        q.0 + (head * (ang + d).cos()) as i32,
                        q.1 + (head * (ang + d).sin()) as i32,
                    );
                    line(cv, q, e, lw, m.color);
                }
            }
            let r = R::new(p.0 - s / 2, p.1 - s / 2, s, s);
            cv.pxbox(r, &BoxStyle::new(m.color, C::hex(0x0b0909)).shadow(sc(2)));
            let fs = match m.size {
                2 => 12.0,
                8 => 26.0,
                _ => 16.0,
            };
            let face = crate::font::px((fs * k).round() as u16);
            let txt = m.n.to_string();
            let tc = if crate::theme::lightness(m.color) > 0.6 {
                C::hex(0x0b0909)
            } else {
                on_accent
            };
            cv.text_center(fonts, face, r, &txt, tc);
        }
        Tool::Select | Tool::Pick => {}
    }
}

/// сторона номерка (точки экрана) по толщине: 2 — мелкий, 4 — обычный, 8 — крупный
pub(crate) fn count_side(size: i32) -> i32 {
    match size {
        2 => 18,
        8 => 42,
        _ => 26,
    }
}

/// размытие области r буфера: пиксели исходника (буфер → экран ÷k + o → база ×sb), crate::blur.
/// Результат хранится в метке (m.cache) и пересчитывается, только когда меняются область, сдвиг
/// или масштаб: оверлей перерисовывается каждый кадр (бегущие муравьи), а размытие дорогое
#[allow(clippy::too_many_arguments)]
fn blur(cv: &mut Canvas, m: &Mark, r: R, base: &Img, o: (i32, i32), k: f32, sb: f32, rad: i32) {
    // область в пределах буфера (без обрезки: она меняется, а кеш — нет)
    let full = R::new(r.x + cv.ox, r.y + cv.oy, r.w, r.h).inter(&R::new(0, 0, cv.w, cv.h));
    if full.empty() {
        return;
    }
    let key = (full, cv.ox, cv.oy, o, k.to_bits(), sb.to_bits(), rad);
    let mut cache = m.cache.borrow_mut();
    if cache.as_ref().map(|c| c.0) != Some(key) {
        let (w, h) = (full.w as usize, full.h as usize);
        // по одному каналу: один массив f32 (и один временный в blur) вместо трёх разом
        let mut px = vec![0xff00_0000u32; w * h];
        let mut ch = vec![0f32; w * h];
        for shift in [16u32, 8, 0] {
            for y in 0..h {
                for x in 0..w {
                    let bx =
                        ((((full.x - cv.ox) as f32 + x as f32 + 0.5) / k + o.0 as f32) * sb) as i32;
                    let by =
                        ((((full.y - cv.oy) as f32 + y as f32 + 0.5) / k + o.1 as f32) * sb) as i32;
                    let p = base.px
                        [(by.clamp(0, base.h - 1) * base.w + bx.clamp(0, base.w - 1)) as usize];
                    ch[y * w + x] = ((p >> shift) & 255) as f32;
                }
            }
            crate::blur::box3(&mut ch, w, h, rad as usize);
            for (o, v) in px.iter_mut().zip(&ch) {
                *o |= (*v as u32).min(255) << shift;
            }
        }
        *cache = Some((key, px));
    }
    let Some((_, px)) = cache.as_ref() else {
        return;
    };
    let vis = full.inter(&cv.clip_rect());
    let bw = cv.w as usize;
    for y in vis.y..vis.bottom() {
        let src = (y - full.y) as usize * full.w as usize + (vis.x - full.x) as usize;
        let dst = y as usize * bw + vis.x as usize;
        cv.buf[dst..dst + vis.w as usize].copy_from_slice(&px[src..src + vis.w as usize]);
    }
}

// ── отрисовка оверлея ──────────────────────────────────────────────────────
pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) {
    let t = ui.t;
    let Some(sn) = &st.snap else { return };
    let Some(img) = sn.imgs.get(out) else { return };
    // снимок сделан (вспышки нет), курсор может быть в углу (snap_tick): оверлей прозрачен
    if sn.flash.is_some() {
        return;
    }
    if img.w == w && img.h == h {
        ui.cv.blit(img, 0, 0);
    } else {
        ui.cv.image_scaled(img, R::new(0, 0, w, h), 1.0);
    }
    let sel = sn.cur_sel(out);
    let veil = t.bg.alpha(0.52);
    match sel {
        Some(r) => {
            ui.cv.fill(R::new(0, 0, w, r.y), veil);
            ui.cv.fill(R::new(0, r.bottom(), w, h - r.bottom()), veil);
            ui.cv.fill(R::new(0, r.y, r.x, r.h), veil);
            ui.cv.fill(R::new(r.right(), r.y, w - r.right(), r.h), veil);
        }
        None => ui.cv.fill(R::new(0, 0, w, h), veil),
    }
    // строки развёртки по вуали
    for y in (0..h).step_by(4) {
        match sel {
            Some(r) if y >= r.y && y < r.bottom() => {
                ui.cv.fill(R::new(0, y, r.x, 1), C(0xff000000).alpha(0.16));
                ui.cv.fill(
                    R::new(r.right(), y, w - r.right(), 1),
                    C(0xff000000).alpha(0.16),
                );
            }
            _ => ui.cv.fill(R::new(0, y, w, 1), C(0xff000000).alpha(0.16)),
        }
    }
    let ph = (st.started.elapsed().as_millis() / 70) as i32;
    // режим «окно»: окно под курсором
    if sn.mode == Mode::Window && sn.drag.is_none() {
        if let Some((_, px, py)) = sn.ptr.as_ref().filter(|p| p.0 == out) {
            if let Some((_, r, title)) = sn
                .wins
                .iter()
                .find(|(o, r, _)| o == out && r.contains(*px as f64, *py as f64))
            {
                if sel.map(|s| s != *r).unwrap_or(true) {
                    ui.cv.fill(*r, t.red.alpha(0.12));
                    ui.cv.ants(*r, t.ember, 4, ph);
                    let tw = ui.f.width(PX, title).min(r.w - 20) + 20;
                    let tr = R::new(r.x + 8, r.y + 8, tw, 24);
                    ui.cv
                        .pxbox(tr, &BoxStyle::new(t.panel.alpha(0.95), t.red).shadow(2));
                    ui.cv.text_in(
                        ui.f,
                        PX,
                        R::new(tr.x + 10, tr.y, tr.w - 14, tr.h),
                        title,
                        t.text,
                    );
                }
            }
        }
    }
    // метки
    if let Some(r) = sel {
        // метки — и за рамкой: рисовать можно где угодно, в файл попадёт то, что внутри
        for m in &sn.marks {
            paint(
                &mut ui.cv,
                ui.f,
                m,
                img,
                (0, 0),
                1.0,
                img.w as f32 / w.max(1) as f32,
                t.on_accent,
            );
        }
        ui.cv
            .ants(R::new(r.x - 1, r.y - 1, r.w + 2, r.h + 2), t.ember, 4, ph);
        ui.anim |= sn.translation.is_none();
        if sn.tool == Tool::Select || sn.drag.is_some() {
            for hr in handles(r) {
                ui.cv.fill(hr, C::hex(0x0b0909));
                ui.cv.fill(hr.inset(1), t.ember);
            }
        }
        // размер
        let s = format!("{} × {}", r.w, r.h);
        let sw = ui.f.width(PX, &s) + 16;
        let ly = if r.y > 30 { r.y - 28 } else { r.y + 6 };
        let lr = R::new(r.x, ly, sw, 22);
        ui.cv
            .pxbox(lr, &BoxStyle::new(t.panel.alpha(0.95), t.border));
        ui.cv.text_center(ui.f, PX, lr, &s, t.text);
        if let Some(panel) = &sn.translation {
            crate::snaptranslate::draw(ui, panel, r, w, h); return;
        }
        toolbar(ui, sn, &crate::snap::recent(&st.set), r, w, h);
    }
    if sn.translation.is_some() { return; }
    // перекрестье и лупа
    if let Some((_, px, py)) = sn.ptr.as_ref().filter(|p| p.0 == out) {
        let (px, py) = (*px, *py);
        let on_bar = ui
            .zones
            .iter()
            .any(|z| matches!(z.act, Act::SnapBtn(_)) && z.r.contains(px as f64, py as f64));
        if sel.is_none() && sn.mode == Mode::Area {
            for x in (0..w).step_by(6) {
                ui.cv.fill(R::new(x, py, 3, 1), t.ember.alpha(0.55));
            }
            for y in (0..h).step_by(6) {
                ui.cv.fill(R::new(px, y, 1, 3), t.ember.alpha(0.55));
            }
        }
        if st.set.shot_loupe
            && !on_bar
            && sn
                .drag
                .map(|d| !matches!(d, Drag::Move(..) | Drag::Draw | Drag::Bar(..)))
                .unwrap_or(true)
        {
            loupe(ui, img, px, py, w, h);
        }
    }
    if sel.is_none() && sn.drag.is_none() {
        let bw = 228.min(w);
        ui.button(R::new((w-bw)/2, h-54, bw, 30), crate::i18n::select("рисовать поверх окон", "draw on live screen"), "pen", Tone::Plain, false, true, Act::SnapBtn("annotate"));
    }
    if let Some((s, t0)) = &sn.hint {
        if t0.elapsed().as_millis() < 1600 {
            let sw = ui.w(PX, s) + 32;
            let r = R::new((w - sw) / 2, h - 80, sw, 30);
            ui.cv
                .pxbox(r, &BoxStyle::new(t.panel.alpha(0.96), t.red).shadow(3));
            ui.text_center(PX, r, s, t.text);
            ui.anim = true;
        }
    }
    if sn.drag.is_none() && !sn.busy && !sn.menu && !sn.hint.as_ref().is_some_and(|(_,t)| t.elapsed().as_millis()<1600) {
        if let (Some(qr),Some(sel)) = (&sn.qr,sel) { qr.draw(ui, out, sel, w, h); }
    }
    ui.zone(R::new(0, 0, w, h), Act::Block, Cur::Default);
    // зоны кнопок должны быть поверх «фона»: переставим фон в начало
    if let Some(bg) = ui.zones.pop() {
        ui.zones.insert(0, bg);
    }
}

pub(crate) fn loupe(ui: &mut Ui, img: &Img, px: i32, py: i32, w: i32, h: i32) {
    let t = ui.t;
    let n = 15; // клеток по стороне
    let z = 8; // размер клетки
    let side = n * z;
    let mut x = px + 28;
    let mut y = py + 28;
    if x + side + 8 > w {
        x = px - 28 - side;
    }
    if y + side + 56 > h {
        y = py - 28 - side - 46;
    }
    let fr = R::new(x - 4, y - 4, side + 8, side + 52);
    ui.cv
        .pxbox(fr, &BoxStyle::new(t.panel.alpha(0.98), t.red).shadow(4));
    // масштаб снимка к экрану (HiDPI)
    let k = img.w as f32 / w.max(1) as f32;
    let (cx, cy) = ((px as f32 * k) as i32, (py as f32 * k) as i32);
    for j in 0..n {
        for i in 0..n {
            let sx = cx + i - n / 2;
            let sy = cy + j - n / 2;
            let c = if sx >= 0 && sy >= 0 && sx < img.w && sy < img.h {
                C(img.px[(sy * img.w + sx) as usize] | 0xff000000)
            } else {
                C::hex(0x000000)
            };
            ui.cv.set(R::new(x + i * z, y + j * z, z, z), c);
        }
    }
    // сетка и центральная клетка
    for i in 1..n {
        ui.cv
            .fill(R::new(x + i * z, y, 1, side), C(0xff000000).alpha(0.22));
        ui.cv
            .fill(R::new(x, y + i * z, side, 1), C(0xff000000).alpha(0.22));
    }
    let c0 = R::new(x + (n / 2) * z, y + (n / 2) * z, z, z);
    ui.cv.outline(
        R::new(c0.x - 1, c0.y - 1, z + 2, z + 2),
        C::hex(0x0b0909),
        1,
    );
    ui.cv.outline(c0, C(0xffffffff), 1);
    let col = if cx >= 0 && cy >= 0 && cx < img.w && cy < img.h {
        img.px[(cy * img.w + cx) as usize] & 0xffffff
    } else {
        0
    };
    ui.cv.fill(R::new(x, y + side + 8, 14, 14), C::hex(col));
    ui.cv.outline(R::new(x, y + side + 8, 14, 14), t.border, 1);
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(x + 20, y + side + 4, side - 20, 22),
        &format!("#{col:06x}"),
        t.text,
    );
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(x, y + side + 24, side, 20),
        &format!("{px}, {py}"),
        t.text_faint,
    );
}

const TOOLBAR_H: i32 = 44;
const TOOLBAR_PAD: i32 = 6;
const RECORD_DIV: i32 = 9;
const FPS_GAP: i32 = 5;

#[derive(Clone, Copy)]
struct Toolbar {
    button: i32,
    gap: i32,
    swatch: i32,
    divider: i32,
    grip: i32,
    fps: Option<i32>,
    width: i32,
}

impl Toolbar {
    fn new(w: i32, actions: i32, fps: Option<i32>) -> Self {
        let fit = |fps: Option<i32>, button: i32| {
            let gap = match button {
                22.. => 2,
                17..=21 => 1,
                _ => 0,
            };
            let swatch = (button * 22 / 30).max(10);
            let divider = (button / 3).max(4);
            let grip = (button * 16 / 30).max(10);
            let photo = 8 + grip + actions * (button + gap) + 3 * divider + 8 * swatch;
            let record = fps.map_or(0, |f| RECORD_DIV + button + FPS_GAP + f);
            Self {
                button,
                gap,
                swatch,
                divider,
                grip,
                fps,
                width: photo + record + 4,
            }
        };
        let available = (w - TOOLBAR_PAD * 2).max(1);
        // В обычном размере остаются прежние размеры фото-кнопок. Если экран узкий,
        // ужимаем всю строку, прежде чем отказываться от необязательного блока записи.
        for pair in [fps, None] {
            for b in (14..=30).rev() {
                let t = fit(pair, b);
                if t.width <= available {
                    return t;
                }
            }
        }
        let mut t = fit(None, 14);
        t.width = available;
        t
    }

    fn place(self, sel: R, moved: Option<(i32, i32)>, w: i32, h: i32) -> R {
        let (x, y) = moved.unwrap_or_else(|| {
            let mut y = sel.bottom() + 10;
            if y + TOOLBAR_H > h - TOOLBAR_PAD {
                y = sel.y - TOOLBAR_H - 34;
                if y < TOOLBAR_PAD {
                    y = sel.bottom() - TOOLBAR_H - 10;
                }
            }
            (sel.x + (sel.w - self.width) / 2, y)
        });
        R::new(
            x.clamp(TOOLBAR_PAD, (w - self.width - TOOLBAR_PAD).max(TOOLBAR_PAD)),
            y.clamp(TOOLBAR_PAD, (h - TOOLBAR_H - TOOLBAR_PAD).max(TOOLBAR_PAD)),
            self.width,
            TOOLBAR_H,
        )
    }
}

fn record_row(niri_snap: bool, mode: Mode, sel: R, size: (i32, i32)) -> bool {
    niri_snap && mode.allows_recording(sel, size)
}

pub(crate) fn toolbar(ui: &mut Ui, sn: &Snap, recent: &[C], sel: R, w: i32, h: i32) {
    let t = ui.t;
    let colors = Snap::colors(&t);
    let actions = TOOLS.len() as i32 + 3 + 5 + 2 * sn.ocr as i32;
    let fps = record_row(crate::features::NIRI && crate::features::SNAP, sn.mode, sel, (w, h))
        .then(|| (ui.w(PX, "30 FPS").max(ui.w(PX, "60 FPS")) + 16).max(70));
    let layout = Toolbar::new(w, actions, fps);
    let bs = layout.button;
    let mut r = layout.place(sel, sn.bar, w, h);
    // Если панель в автоматическом положении, оставим непосредственно под
    // прочитанным кодом строку адреса. Ручное положение панели остаётся прежним.
    if sn.bar.is_none() {
        if let Some(chip)=sn.qr.as_ref().and_then(|q|q.preferred(ui,sel,w,h)) {
            let overlap=r.inter(&chip.inset(-3));
            if overlap.w>0 && overlap.h>0 {
                if chip.bottom()+6+r.h<=h-TOOLBAR_PAD {r.y=chip.bottom()+6;}
                else if sel.y-r.h-32>=TOOLBAR_PAD {r.y=sel.y-r.h-32;}
            }
        }
    }
    sn.bar_rect.set(Some(r));
    ui.cv.pxbox(
        r,
        &BoxStyle::new(t.panel.alpha(0.97), t.border.lerp(t.red, 0.5)).shadow(4),
    );
    ui.zone(r, Act::SnapBtn("none"), Cur::Default);
    let by = r.y + 7;
    // Даже у крайне узкого выхода hit-зоны не выходят за видимую плашку.
    ui.cv.push_clip(r);
    let divider = |ui: &mut Ui, x| {
        ui.cv.fill(
            R::new(x + (layout.divider - 2) / 2, by + 4, 1, 22),
            t.border,
        )
    };
    let chip = layout.swatch - 4;
    let ring = if layout.swatch == 22 { 3 } else { 2 };
    // шеститочие: две колонки по три точки, за него панель тащат
    let gr = R::new(r.x + 4, by, layout.grip, 30);
    let dot = if ui.hover(gr) || matches!(sn.drag, Some(Drag::Bar(..))) {
        t.text
    } else {
        t.text_faint
    };
    for (cx, cy) in [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)] {
        ui.cv.fill(
            R::new(
                gr.x + (layout.grip - 8) / 2 + cx * 5,
                gr.y + 8 + cy * 5,
                3,
                3,
            ),
            dot,
        );
    }
    ui.zone(gr, Act::SnapBtn("grip"), Cur::Grab);
    let mut bx = r.x + 8 + layout.grip;
    for (tool, icon, act, _) in TOOLS {
        ui.button(
            R::new(bx, by, bs, 30),
            "",
            icon,
            Tone::Ghost,
            sn.tool == *tool,
            true,
            Act::SnapBtn(act),
        );
        bx += bs + layout.gap;
    }
    divider(ui, bx);
    bx += layout.divider;
    for (i, c) in colors.iter().enumerate() {
        let cr = R::new(bx + 2, by + (30 - chip) / 2, chip, chip);
        let hov = ui.hover(cr);
        if sn.color == i {
            ui.cv.outline(
                R::new(cr.x - ring, cr.y - ring, cr.w + ring * 2, cr.h + ring * 2),
                t.ember,
                2,
            );
        } else if hov {
            ui.cv
                .outline(R::new(cr.x - 2, cr.y - 2, cr.w + 4, cr.h + 4), t.border, 1);
        }
        ui.cv.fill(cr, *c);
        ui.cv.outline(cr, C::hex(0x0b0909), 1);
        ui.zone(
            R::new(cr.x - 2, by + 2, layout.swatch, 26),
            Act::SnapBtn(COLOR_ACTS[i]),
            Cur::Pointer,
        );
        bx += layout.swatch;
    }
    // другие цвета: «+», а когда выбран цвет из меню — он сам
    let mr = R::new(bx + 2, by + (30 - chip) / 2, chip, chip);
    let custom = sn.color == usize::MAX;
    if custom || sn.menu {
        ui.cv.outline(
            R::new(mr.x - ring, mr.y - ring, mr.w + ring * 2, mr.h + ring * 2),
            t.ember,
            2,
        );
    } else if ui.hover(mr) {
        ui.cv
            .outline(R::new(mr.x - 2, mr.y - 2, mr.w + 4, mr.h + 4), t.border, 1);
    }
    if custom {
        ui.cv.fill(mr, sn.cur);
        ui.cv.outline(mr, C::hex(0x0b0909), 1);
    } else {
        let scale = if chip >= 14 { 2 } else { 1 };
        let off = (chip - 7 * scale) / 2;
        ui.cv
            .icon("plus", mr.x + off, mr.y + off, scale, t.text_dim);
    }
    ui.zone(
        R::new(mr.x - 2, by + 2, layout.swatch, 26),
        Act::SnapBtn("more"),
        Cur::Pointer,
    );
    let more_x = mr.x;
    bx += layout.swatch;
    divider(ui, bx);
    bx += layout.divider;
    // толщина: три точки разного размера
    for (k, sz) in [(0, 2), (1, 4), (2, 8)] {
        let br = R::new(bx, by, bs, 30);
        let on = sn.size == [2, 4, 8][k];
        ui.button(
            br,
            "",
            "",
            Tone::Ghost,
            on,
            true,
            Act::SnapBtn(["s:2", "s:4", "s:8"][k]),
        );
        let d = sz.max(2);
        ui.cv.fill(
            R::new(br.x + (bs - d) / 2, br.y + (br.h - d) / 2, d, d),
            if on { C(0xffffffff) } else { t.text_dim },
        );
        bx += bs + layout.gap;
    }
    divider(ui, bx);
    bx += layout.divider;
    let mut acts: Vec<(&str, &str, bool)> = vec![("left", "undo", !sn.marks.is_empty())];
    // текст и перевод — только если есть OCR
    if sn.ocr {
        acts.push(("text", "ocr", true));
    }
    if sn.ocr { acts.push(("translate", "translate", true)); }
    acts.extend([
        ("copy", "copy", true),
        ("down", "save", true),
        ("folder", "saveas", true),
        ("close", "close", true),
    ]);
    for (icon, act, on) in acts {
        let tone = if act == "save" {
            Tone::Primary
        } else {
            Tone::Ghost
        };
        ui.button(
            R::new(bx, by, bs, 30),
            "",
            icon,
            tone,
            false,
            on && !sn.busy,
            Act::SnapBtn(act),
        );
        bx += bs + layout.gap;
    }
    if let Some(fps_w) = layout.fps {
        ui.cv.fill(R::new(bx + 1, by + 3, 1, 24), t.border);
        let x = bx + RECORD_DIV;
        let rec = R::new(x, by + (30 - bs) / 2, bs, bs);
        let fps_r = R::new(rec.right() + FPS_GAP, by, fps_w, 30);
        crate::record::menu(ui, sn, rec, fps_r);
    }
    ui.cv.pop_clip();
    if sn.menu {
        more_menu(ui, sn, recent, r, more_x, w);
    }
    // Отказ в запуске показываем рядом с полосой, не меняя её положение и высоту.
    let hovered = sn.ptr.as_ref().and_then(|(_, px, py)| {
        ui.zones
            .iter()
            .rev()
            .find(|z| z.r.contains(*px as f64, *py as f64))
            .and_then(|z| match &z.act {
                Act::SnapBtn(a) => tip_of(a).map(|tip| (tip, *px)),
                _ => None,
            })
    });
    let err = layout.fps.and(sn.record_error);
    let full_record = layout.fps.is_some() && sel == R::new(0, 0, w, h);
    let hint = full_record.then_some((
        "для остановки вызови скриншотилку ещё раз",
        (r.x + r.right()) / 2,
    ));
    if let Some((tip, center)) = err.map(|s| (s, r.right())).or(hovered).or(hint) {
        let tip_w = (ui.w(PX, tip) + 18).min((w - 8).max(1));
        let x = if err.is_some() {
            center - tip_w
        } else {
            center - tip_w / 2
        };
        let mut y = (if r.y > 34 { r.y - 28 } else { r.bottom() + 6 }).clamp(0, (h - 22).max(0));
        // Отдельная подсказка о режиме («экран») появляется выше панели.
        // Постоянную подсказку записи держим чуть выше, чтобы они не перекрывались.
        if err.is_none() && hovered.is_none() && y < h - 50 && y + 22 > h - 80 {
            y = (h - 106).max(0);
        }
        let tr = R::new(x.clamp(4, (w - tip_w - 4).max(4)), y, tip_w, 22);
        ui.cv.pxbox(tr, &BoxStyle::new(t.panel, t.red));
        ui.text_center(
            PX,
            tr.inset(3),
            tip,
            if err.is_some() { t.red } else { t.text },
        );
    }
}

/// меню «другие цвета»: набор 8×2 и полоса недавних; над панелью, если сверху есть место
fn more_menu(ui: &mut Ui, sn: &Snap, recent: &[C], bar: R, x: i32, w: i32) {
    let t = ui.t;
    let (cell, gap, pad) = (22, 4, 10);
    let mw = pad * 2 + 8 * cell + 7 * gap;
    let mh = pad * 2 + 2 * cell + gap + 26 + cell;
    let mx = (x - mw / 2).clamp(6, (w - mw - 6).max(6));
    let my = if bar.y - mh - 8 > 6 {
        bar.y - mh - 8
    } else {
        bar.bottom() + 8
    };
    let r = R::new(mx, my, mw, mh);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(t.panel.alpha(0.98), t.border.lerp(t.red, 0.5)).shadow(4),
    );
    ui.zone(r, Act::SnapBtn("none"), Cur::Default);
    let swatch = |ui: &mut Ui, cr: R, c: C, act: &'static str| {
        let on = sn.cur.0 & 0xffffff == c.0 & 0xffffff;
        if on {
            ui.cv
                .outline(R::new(cr.x - 3, cr.y - 3, cr.w + 6, cr.h + 6), t.ember, 2);
        } else if ui.hover(cr) {
            ui.cv
                .outline(R::new(cr.x - 2, cr.y - 2, cr.w + 4, cr.h + 4), t.border, 1);
        }
        ui.cv.fill(cr, c);
        ui.cv.outline(cr, C::hex(0x0b0909), 1);
        ui.zone(cr, Act::SnapBtn(act), Cur::Pointer);
    };
    for (i, c) in MORE.iter().enumerate() {
        let (col, row) = (i as i32 % 8, i as i32 / 8);
        let cr = R::new(
            r.x + pad + col * (cell + gap) + 2,
            r.y + pad + row * (cell + gap) + 2,
            cell - 4,
            cell - 4,
        );
        swatch(ui, cr, C::hex(*c), MORE_ACTS[i]);
    }
    let ly = r.y + pad + 2 * cell + gap + 2;
    ui.text_in(
        PX,
        R::new(r.x + pad, ly, mw - pad * 2, 22),
        "недавние",
        t.text_dim,
    );
    let ry = ly + 26;
    if recent.is_empty() {
        ui.text_in(
            PX,
            R::new(r.x + pad, ry, mw - pad * 2, cell),
            "пока пусто",
            t.text_faint,
        );
    }
    for (i, c) in recent.iter().take(RECENT_ACTS.len()).enumerate() {
        let cr = R::new(
            r.x + pad + i as i32 * (cell + gap) + 2,
            ry + 2,
            cell - 4,
            cell - 4,
        );
        swatch(ui, cr, *c, RECENT_ACTS[i]);
    }
}

pub(crate) fn tip_of(a: &str) -> Option<&'static str> {
    Some(match a {
        "t:select" => "выделение · 1",
        "t:pen" => "перо · 2",
        "t:rect" => "рамка · 3",
        "t:arrow" => "стрелка · 4",
        "t:marker" => "маркер · 5",
        "t:mosaic" => "мозаика · 6",
        "t:count" => "номерок · 7",
        "t:pick" => "пипетка: цвет в буфер · 8",
        "ocr" => "текст в буфер (tesseract)",
        "translate" => crate::i18n::select("перевести выделение", "translate selection"),
        "undo" => "отменить · ctrl+z",
        "copy" => "в буфер · ctrl+c",
        "save" => "сохранить · enter",
        "saveas" => "сохранить как… · ctrl+s",
        "close" => "отмена · esc",
        "rec-start" => "начать запись · для остановки вызови скриншотилку ещё раз",
        "rec-fps" => "переключить 30 / 60 FPS",
        "s:2" | "s:4" | "s:8" => "толщина · колесо",
        "more" => "другие цвета",
        "grip" => "тащи — переставить панель",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_toolbar_stays_on_screen_with_its_controls_at_the_end() {
        let selection = R::new(1580, 920, 329, 150);
        let full = Toolbar::new(1920, 18, Some(70));
        assert_eq!((full.width, full.button, full.fps), (924, 30, Some(70)));
        let row = full.place(selection, None, 1920, 1080);
        assert!(row.right() <= 1914 && row.bottom() < selection.y);
        assert_eq!(row.h, 44);
        let dragged = full.place(selection, Some((1900, 1060)), 1920, 1080);
        assert_eq!((dragged.right(), dragged.bottom()), (1914, 1074));

        for w in [960, 800, 640, 480] {
            let compact = Toolbar::new(w, 18, Some(70));
            assert!(compact.width <= w - 12 && compact.button >= 14);
            assert_eq!(compact.fps, Some(70));
            let row = compact.place(selection, Some((w, 0)), w, 600);
            assert_eq!(row.h, 44);
            assert!(row.right() <= w - 6);
        }
    }

    #[test]
    fn recording_buttons_in_area_and_full_screen_modes() {
        let size = (1920, 1080);
        let full = R::new(0, 0, 1920, 1080);
        let part = R::new(10, 10, 500, 300);
        assert!(record_row(true, Mode::Area, part, size));
        assert!(record_row(true, Mode::Area, full, size));
        assert!(record_row(true, Mode::Screen, full, size));
        assert!(!record_row(true, Mode::Screen, part, size));
        assert!(!record_row(true, Mode::Window, full, size));
        assert!(!record_row(false, Mode::Screen, full, size));
        assert_eq!(Toolbar::new(1920, 18, None).width, 810);
    }

    #[test]
    fn shift_pen_snaps_to_45_degrees() {
        assert_eq!(snap45((0, 0), (100, 7)), (100, 0));
        assert_eq!(snap45((0, 0), (-3, 80)), (0, 80));
        let (x, y) = snap45((0, 0), (90, 110));
        assert_eq!(x, y);
        assert_eq!(count_side(2) < count_side(4), count_side(4) < count_side(8));
        // Shift у рамки: квадрат в сторону курсора
        assert_eq!(square((10, 10), (40, 18)), (40, 40));
        assert_eq!(square((10, 10), (2, -50)), (-50, -50));
    }
}
