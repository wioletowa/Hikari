//! Оформления существующего музыкального виджета.
//! Источник, обложка, состояние и маршруты нажатий остаются общими с плеером.
use crate::app::State;
use crate::font::{px, Face};
use crate::gfx::{over, Canvas, Img, C, R};
use crate::theme::Theme;
use crate::ui::{Act, Cur, Ui};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

const WHITE: C = C(0xfff7f8fb);
const DIM: C = C(0xffbec4cf);
const DARK: C = C(0xff101217);

pub fn draw(ui: &mut Ui, st: &State, r: R, look: &str, accent: C, id: u32) {
    if r.w < 1 || r.h < 1 {
        return;
    }
    ui.cv.push_clip(r);
    match look {
        "cover" => cover(ui, st, r, accent, id),
        "poster" => poster(ui, st, r, accent, id),
        "dot" => {
            use crate::widget_music_pages::MusicFeedback;
            let snap = st.widget_music_pages.snapshot(id, &st.set, &st.media);
            let f = DotFrame {
                page: snap.page,
                from: snap.from,
                progress: snap.progress,
                dots_visible: snap.dots_visible,
                feedback: snap.feedback.map(|f| {
                    (
                        match f {
                            MusicFeedback::Play => "play",
                            MusicFeedback::Pause => "pause",
                        },
                        snap.feedback_opacity,
                    )
                }),
                marquee: snap.marquee_elapsed,
            };
            dot(ui, st, r, accent, id, f);
        }
        _ => {}
    }
    ui.cv.pop_clip();
}

fn radius(r: R, fraction: i32) -> i32 {
    (r.w.min(r.h) / fraction).clamp(2, 28)
}

fn rounded(ui: &mut Ui, r: R, k: i32, color: C) {
    ui.cv.smooth_rect(r, k as f32, color, C(0), 0.0);
}

fn playing_icon(st: &State) -> &'static str {
    if st.media.playing() {
        "pause"
    } else {
        "play"
    }
}

fn action(ui: &mut Ui, st: &State, r: R, icon: &str, act: Act, tone: Option<C>) {
    if r.w.min(r.h) < 14 {
        return;
    }
    let available = st.media.can_widget(&act);
    let interactive = available && !st.editing;
    let hover = interactive && ui.hover(r);
    if let Some(bg) = tone {
        rounded(
            ui,
            r,
            radius(r, 3),
            if !available {
                C::hex(0x373c46)
            } else if hover {
                bg.lerp(WHITE, if ui.down { 0.4 } else { 0.2 })
            } else {
                bg
            },
        );
    } else if hover {
        rounded(
            ui,
            r,
            radius(r, 5),
            WHITE.alpha(if ui.down { 0.22 } else { 0.12 }),
        );
    }
    let ink = if !available {
        DIM.alpha(0.65)
    } else if tone.is_some() {
        DARK
    } else {
        WHITE
    };
    ui.cv.icon_in(icon, r, (r.w.min(r.h) / 12).clamp(1, 5), ink);
    if interactive {
        ui.zone(r, act, Cur::Pointer);
    }
}

fn progress(st: &State) -> Option<f32> {
    let len = st.media.length;
    if !len.is_finite() || len <= 0.0 || st.media.title.is_empty() {
        return None;
    }
    let p = st.seek.unwrap_or((st.media.now_pos() / len) as f32);
    Some(if p.is_finite() {
        p.clamp(0.0, 1.0)
    } else {
        0.0
    })
}

/// snake — id виджета, если полоса — змейка
fn track(ui: &mut Ui, st: &State, r: R, color: C, snake: Option<u32>) {
    if r.w < 18 || r.h < 5 {
        return;
    }
    if st.media.live && !st.media.title.is_empty() && r.w >= 48 {
        crate::widgets::live_mark(ui, r, color, color, color.alpha(0.28));
        return;
    }
    let k = progress(st);
    let seek = k.is_some() && !st.editing && st.media.can_widget(&Act::MediaSeek);
    if let Some(id) = snake.filter(|_| k.is_some() && snake_fits(r)) {
        crate::vinyl::cover_progress(ui, st, id, r, seek, color);
        return;
    }
    let hover = seek && (ui.hover(r) || st.seek.is_some());
    let f = k.unwrap_or(0.0);
    let played = ((r.w as f32 * f).round() as i32).clamp(0, r.w);
    let mid = r.cy();
    let height = if r.w >= 240 { 3 } else { 2 };
    let ink = if hover {
        color.lerp(WHITE, 0.45)
    } else {
        color
    };
    rounded(
        ui,
        R::new(r.x, mid - height / 2, r.w, height),
        1,
        WHITE.alpha(0.24),
    );
    if played > 0 {
        rounded(ui, R::new(r.x, mid - height / 2, played, height), 1, ink);
    }
    if seek {
        ui.zone(r, Act::MediaSeek, Cur::Pointer);
    }
}

fn source(st: &State) -> &str {
    st.media.player.trim()
}

fn source_badge(ui: &mut Ui, st: &State, r: R, plate: C, ink: C) {
    if r.w.min(r.h) < 10 {
        return;
    }
    rounded(ui, r, r.w.min(r.h) / 2, plate);
    if source(st).eq_ignore_ascii_case("spotify") || st.media.inst.starts_with("spotify") {
        // Узнаваемые три волны, рисуются как часть значка: файлов/шрифтов не нужно.
        let s = r.w.min(r.h);
        for (i, ratio) in [(0, 60), (1, 50), (2, 41)] {
            let w = (s * ratio / 100).max(3);
            let x = r.x + (r.w - w) / 2;
            let y = r.y + r.h / 2 - s / 5 + i * (s / 7).max(2);
            let th = (s / 16).max(1);
            for j in 0..w {
                let u = (2 * j + 1 - w) as f32 / w as f32;
                ui.cv.fill(
                    R::new(x + j, y + (u * u * (s as f32 / 13.0)).round() as i32, 1, th),
                    ink,
                );
            }
        }
    } else if let Some(letter) = source(st).chars().find(|c| c.is_alphanumeric()) {
        let c = letter.to_uppercase().collect::<String>();
        ui.text_center(px((r.h * 2 / 3).clamp(8, 24) as u16), r, &c, ink);
    } else {
        ui.cv.icon_in("music", r, (r.w / 12).max(1), ink);
    }
}

// Одинаковое масштабирование по обеим осям. При широкой плитке берём полосу
// по центру обложки, при высокой — её центральную колонку; пользовательские
// пропорции никогда не растягивают лица или текст на обложке.
fn sample_span(sw: i32, sh: i32, dw: i32, dh: i32) -> (f64, f64, f64, f64) {
    let scale = (dw as f64 / sw as f64).max(dh as f64 / sh as f64);
    let (w, h) = (dw as f64 / scale, dh as f64 / scale);
    ((sw as f64 - w) * 0.5, (sh as f64 - h) * 0.42, w, h)
}

struct Back {
    source: Weak<Img>,
    w: i32,
    h: i32,
    radius: i32,
    tint: C,
    target: (i32, i32),
    raster: Rc<Img>,
}
thread_local! {
    static BACKS: RefCell<VecDeque<Back>> = const { RefCell::new(VecDeque::new()) };
}

fn photo(st: &State) -> Option<&Rc<Img>> {
    let art = &st.media.art;
    st.art_big
        .get(art)
        .or_else(|| st.art_hd.get(art))
        .or_else(|| st.art.get(art)?.as_ref())
}

fn make_back(img: &Img, w: i32, h: i32, radius: i32, tint: C, target: (i32, i32)) -> Img {
    let mut px = Vec::with_capacity((w * h) as usize);
    let (ox, oy, sx, sy) = sample_span(img.w, img.h, target.0, target.1);
    let base = DARK.lerp(tint, 0.11).premul();
    for y in 0..h {
        let ay = oy + (y as f64 + 0.5) * sy / h as f64 - 0.5;
        let y0 = (ay.floor() as i32).clamp(0, img.h - 1);
        let y1 = (y0 + 1).min(img.h - 1);
        let fy = (ay - y0 as f64).clamp(0.0, 1.0) as f32;
        let v = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let rad = radius as f32;
            let qx = ((x as f32 + 0.5) - w as f32 / 2.0).abs() - (w as f32 / 2.0 - rad);
            let qy = ((y as f32 + 0.5) - h as f32 / 2.0).abs() - (h as f32 / 2.0 - rad);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
            let a = (0.5 - d).clamp(0.0, 1.0);
            if a <= 0.0 {
                px.push(0);
                continue;
            }
            let ax = ox + (x as f64 + 0.5) * sx / w as f64 - 0.5;
            let x0 = (ax.floor() as i32).clamp(0, img.w - 1);
            let x1 = (x0 + 1).min(img.w - 1);
            let fx = (ax - x0 as f64).clamp(0.0, 1.0) as f32;
            let at = |x: i32, y: i32| C(img.px[(y * img.w + x) as usize]);
            let p = at(x0, y0)
                .lerp(at(x1, y0), fx)
                .lerp(at(x0, y1).lerp(at(x1, y1), fx), fy);
            let p = C(over(base, p.0));
            let shadow = (0.25 + 0.59 * (1.0 - u).powi(2) + 0.30 * v.powi(3)).clamp(0.30, 0.94);
            px.push(p.lerp(C(0xff06070b), shadow).alpha(a).premul());
        }
    }
    Img { w, h, px }
}

fn cover_back(ui: &mut Ui, st: &State, r: R, tint: C) {
    let corner = radius(r, 7);
    let Some(img) = photo(st).filter(|i| {
        i.w > 0
            && i.h > 0
            && (i.w as usize)
                .checked_mul(i.h as usize)
                .is_some_and(|n| i.px.len() >= n)
    }) else {
        rounded(ui, r, corner, DARK.lerp(tint, 0.13));
        return;
    };
    // Постоянный объём памяти и нет повторной подготовки фоновой картинки от
    // mouse hover, seek или тика прогресса. Старый исходник не удерживается.
    let scale = (512.0 / r.w as f64).min(256.0 / r.h as f64).min(1.0);
    let w = (r.w as f64 * scale).round().max(1.0) as i32;
    let h = (r.h as f64 * scale).round().max(1.0) as i32;
    let rad = ((corner as f64 * scale).round() as i32).min(w.min(h) / 2);
    let src = Rc::downgrade(img);
    let target = (r.w, r.h);
    let raster = BACKS.with(|back| {
        let mut back = back.borrow_mut();
        if let Some(i) = back.iter().position(|b| {
            b.source.ptr_eq(&src)
                && (b.w, b.h, b.radius, b.tint, b.target) == (w, h, rad, tint, target)
        }) {
            let item = back.remove(i).unwrap();
            let raster = item.raster.clone();
            back.push_back(item);
            return raster;
        }
        let raster = Rc::new(make_back(img, w, h, rad, tint, target));
        if back.len() >= 3 {
            back.pop_front();
        }
        back.push_back(Back {
            source: src,
            w,
            h,
            radius: rad,
            tint,
            target,
            raster: raster.clone(),
        });
        raster
    });
    ui.cv.image_scaled(&raster, r, 1.0);
}

fn tiny(ui: &mut Ui, st: &State, r: R, accent: C) {
    let inner = r.inset(3);
    let s = inner.w.min(inner.h).min(27);
    if s < 14 {
        return;
    }
    let has_title = inner.w >= s + 36;
    let ax = if has_title {
        inner.x
    } else {
        inner.x + (inner.w - s) / 2
    };
    let label = R::new(ax + s + 5, inner.y, (inner.w - s - 5).max(0), inner.h);
    action(
        ui,
        st,
        R::new(ax, inner.cy() - s / 2, s, s),
        playing_icon(st),
        Act::MediaPlay,
        Some(accent.lerp(WHITE, 0.68)),
    );
    if has_title && !st.media.title.is_empty() {
        ui.text_in(px(12), label, &st.media.title, WHITE);
    }
}

fn snake_fits(track: R) -> bool {
    track.w >= 48 && track.h >= 14
}

/// «обложка» мельче — одна кнопка, без полосы
fn cover_is_tiny(r: R) -> bool {
    r.w < 132 || r.h < 56
}

fn cover_inner(r: R) -> R {
    r.inset((r.h / 10).clamp(6, 24).min(r.w / 10))
}

/// нижний ряд «обложки»: ширина кнопок по краям и полоса между ними
fn cover_track(q: R) -> (i32, R) {
    let bar_h = (q.h / 6).clamp(17, 35);
    let nav = (bar_h * 5 / 4).min(q.w / 7);
    let track = R::new(q.x + nav + 4, q.bottom() - bar_h, (q.w - 2 * nav - 8).max(0), bar_h);
    (nav, track)
}

/// в виджете такого размера есть змейка — ей нужны частые кадры (vinyl::frames)
pub(crate) fn has_snake(r: R, look: &str) -> bool {
    if look == "poster" {
        return !poster_is_tiny(r) && snake_fits(Poster::new(r).track);
    }
    !cover_is_tiny(r) && snake_fits(cover_track(cover_inner(r)).1)
}

fn poster_is_tiny(r: R) -> bool {
    r.w < 156 || r.h < 76
}

/// «Постер»: обложка во всю высоту слева тает в подложку, справа название, змейка и кнопки
struct Poster {
    art: R,
    title: R,
    artist: R,
    track: R,
    play: R,
    /// ширина и высота соседних кнопок и зазор до них
    side: i32,
    gap: i32,
}

impl Poster {
    fn new(r: R) -> Self {
        // в высокой рамке содержимое не разъезжается, а стоит по середине
        let h = r.h.min(r.w / 2);
        let y = r.y + (r.h - h) / 2;
        let pad = (h / 9).clamp(8, 24);
        let art = R::new(r.x, r.y, (r.h * 6 / 5).min(r.w * 9 / 20), r.h);
        // обложка к своему краю уже прозрачна: текст начинается чуть раньше него
        let x = art.right() - art.w / 10;
        let w = (r.right() - pad - x).max(1);
        let big = (h * 17 / 100).clamp(13, 34);
        let small = (big * 4 / 5).max(12);
        let title = R::new(x, y + pad, w, big + 4);
        let artist = R::new(x, title.bottom(), w, small + 4);
        let ph = (h * 27 / 100).clamp(22, 64);
        let pw = ph * 5 / 4;
        let low = y + h - pad;
        let play = R::new(x + (w - pw) / 2, low - ph, pw, ph);
        // змейка — ровно посередине между подписью и кнопками
        let room = play.y - artist.bottom();
        let th = room.clamp(0, 26);
        let track = R::new(x, artist.bottom() + (room - th) / 2, w, th);
        Poster { art, title, artist, track, play, side: ph, gap: (ph / 2).min(w / 12) }
    }
}

thread_local! {
    /// обложки, уже срезанные и растворённые: по одной на виджет, прежние вытесняются
    static POSTERS: RefCell<VecDeque<(Weak<Img>, i32, i32, i32, Rc<Img>)>> = const { RefCell::new(VecDeque::new()) };
}

/// обложка на w×h: углы слева круглые, к правому краю тает
fn make_poster(img: &Img, w: i32, h: i32, rad: i32) -> Img {
    let (ox, oy, sx, sy) = sample_span(img.w, img.h, w, h);
    let mut px = vec![0u32; (w * h) as usize];
    Canvas::new(&mut px, w, h).image_smooth_at(
        img,
        (-ox * w as f64 / sx) as f32,
        (-oy * h as f64 / sy) as f32,
        (img.w as f64 * w as f64 / sx) as f32,
        (img.h as f64 * h as f64 / sy) as f32,
        1.0,
    );
    let rad = rad as f32;
    for (i, p) in px.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % w) as f32 + 0.5, (i as i32 / w) as f32 + 0.5);
        let u = ((x / w as f32 - 0.42) / 0.58).clamp(0.0, 1.0);
        let melt = 1.0 - u * u * (3.0 - 2.0 * u);
        let (dx, dy) = ((rad - x).max(0.0), (rad - y).max(y - (h as f32 - rad)).max(0.0));
        let edge = (rad + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
        let k = (melt * edge * 256.0) as u32;
        // умноженный цвет: гаснут все четыре доли сразу
        *p = [24, 16, 8, 0].iter().fold(0, |a, s| a | ((*p >> s & 255) * k >> 8) << s);
    }
    Img { w, h, px }
}

fn poster_art(ui: &mut Ui, st: &State, r: R, rad: i32) -> bool {
    let whole = |i: &&Rc<Img>| i.w > 0 && i.h > 0 && i.px.len() >= i.w as usize * i.h as usize;
    let Some(img) = photo(st).filter(whole) else { return false };
    let src = Rc::downgrade(img);
    let made = POSTERS.with(|all| {
        let mut all = all.borrow_mut();
        if let Some(p) = all.iter().find(|p| p.0.ptr_eq(&src) && (p.1, p.2, p.3) == (r.w, r.h, rad)) {
            return p.4.clone();
        }
        let made = Rc::new(make_poster(img, r.w, r.h, rad));
        if all.len() >= 3 {
            all.pop_front();
        }
        all.push_back((src, r.w, r.h, rad, made.clone()));
        made
    });
    ui.cv.image(&made, r.x, r.y, 1.0);
    true
}

fn poster(ui: &mut Ui, st: &State, r: R, accent: C, id: u32) {
    let t = ui.t;
    let rad = radius(r, 5);
    rounded(ui, r, rad, t.surface.alpha(1.0));
    if poster_is_tiny(r) {
        tiny(ui, st, r, accent);
        return;
    }
    let p = Poster::new(r);
    if !poster_art(ui, st, p.art, rad) {
        let side = p.art.w.min(p.art.h) * 2 / 5;
        crate::ctlpanel::icon_mid(ui, R::new(p.art.x, p.art.y, p.art.w * 9 / 10, p.art.h), "music", side, t.text_faint);
    }
    let m = &st.media;
    let title = if m.title.is_empty() { crate::i18n::tr("тишина") } else { m.title.as_str() };
    ui.text_in(px((p.title.h - 4) as u16), p.title, title, t.text_hi);
    ui.text_in(px((p.artist.h - 4) as u16), p.artist, &m.artist, t.text_dim);
    track(ui, st, p.track, accent, Some(id));

    // чернила на кнопке — по её цвету, а не по теме: цвет виджета бывает любым
    let light = |c: C| [(16, 0.30), (8, 0.59), (0, 0.11)].iter().map(|(s, k)| (c.0 >> s & 255) as f32 * k).sum::<f32>() > 140.0;
    let mut key = |b: R, icon: &str, act: Act, main: bool| {
        let live = m.can_widget(&act);
        let hot = live && !st.editing && ui.hover(b);
        if main {
            let fill = if live { accent } else { t.dim };
            rounded(ui, b, b.h * 3 / 10, if hot { fill.lerp(t.surface.alpha(1.0), 0.18) } else { fill });
        } else if hot {
            rounded(ui, b, b.h / 2, t.surface_hi);
        }
        let ink = match (live, main) {
            (false, _) => t.text_faint,
            (_, true) if light(accent) => DARK,
            (_, true) => WHITE,
            _ => t.text_hi,
        };
        crate::ctlpanel::icon_mid(ui, b, icon, b.h * 3 / 5, ink);
        if live && !st.editing {
            ui.zone(b, act, Cur::Pointer);
        }
    };
    let b = p.play;
    key(R::new(b.x - p.gap - p.side, b.y, p.side, b.h), "prev", Act::MediaPrev, false);
    key(b, playing_icon(st), Act::MediaPlay, true);
    key(R::new(b.right() + p.gap, b.y, p.side, b.h), "next", Act::MediaNext, false);
}

fn cover(ui: &mut Ui, st: &State, r: R, accent: C, id: u32) {
    cover_back(ui, st, r, accent);
    if cover_is_tiny(r) {
        tiny(ui, st, r, accent);
        return;
    }
    let q = cover_inner(r);
    let (nav, bar) = cover_track(q);
    let bar_h = bar.h;
    let header = if r.h >= 82 {
        let len = (r.h / 9).clamp(12, 27);
        let source_size = len.clamp(10, 24);
        source_badge(
            ui, st, R::new(q.x, q.y, source_size, source_size), WHITE, DARK,
        );
        let txt = R::new(q.right() - (q.w * 2 / 5), q.y, q.w * 2 / 5, len);
        if !source(st).is_empty() {
            ui.text_right(px((len * 4 / 5).max(10) as u16), txt, source(st), DIM);
        }
        len + 3
    } else {
        0
    };
    let button_h = (q.h * 3 / 10)
        .clamp(20, 66)
        .min(q.h - header - bar_h - 2)
        .max(14);
    let button_w = (button_h * 5 / 4).min(q.w / 4);
    let body = R::new(q.x, q.y + header, q.w, q.h - header - bar_h);
    let play = R::new(
        q.right() - button_w,
        body.cy() - button_h / 2,
        button_w,
        button_h,
    );
    let label_w = (play.x - q.x - 8).max(1);
    let title_px = (body.h / 2).clamp(12, 30);
    let two = body.h >= 32 && !st.media.artist.is_empty();
    let y = body.cy()
        - if two {
            (title_px * 8 / 5) / 2
        } else {
            title_px / 2
        };
    let title = if st.media.title.is_empty() {
        crate::i18n::tr("тишина")
    } else {
        st.media.title.as_str()
    };
    ui.text_in(
        px(title_px as u16),
        R::new(q.x, y, label_w, title_px),
        title,
        WHITE,
    );
    if two {
        let sub = (title_px * 3 / 4).max(11);
        ui.text_in(
            px(sub as u16),
            R::new(q.x, y + title_px + 1, label_w, sub),
            &st.media.artist,
            DIM,
        );
    }
    action(
        ui,
        st,
        play,
        playing_icon(st),
        Act::MediaPlay,
        Some(accent.lerp(WHITE, 0.65)),
    );
    let start = bar.y;
    action(
        ui,
        st,
        R::new(q.x, start, nav, bar_h),
        "prev",
        Act::MediaPrev,
        None,
    );
    action(
        ui,
        st,
        R::new(q.right() - nav, start, nav, bar_h),
        "next",
        Act::MediaNext,
        None,
    );
    track(ui, st, bar, WHITE, Some(id));
}

const NOTE: [&[u8; 8]; 9] = [
    b".#######",
    b".#######",
    b".#.....#",
    b".#.....#",
    b".#.....#",
    b".#.....#",
    b".#....##",
    b"##....##",
    b"##......",
];

fn dotted_note(ui: &mut Ui, r: R, color: C) {
    let p = (r.w.min(r.h) / 13).max(1);
    let d = (p * 4 / 5).max(1);
    // за последней точкой зазора нет: иначе нота стоит левее и выше середины
    let (x, y) = (r.x + (r.w - 7 * p - d) / 2, r.y + (r.h - 8 * p - d) / 2);
    for (j, row) in NOTE.iter().enumerate() {
        for (i, &on) in row.iter().enumerate() {
            if on == b'#' {
                rounded(
                    ui,
                    R::new(x + i as i32 * p, y + j as i32 * p, d, d),
                    d / 2,
                    color,
                );
            }
        }
    }
}

fn dot_secondary(t: Theme) -> C {
    // При сильно осветлённом тёмном фоне обычный цвет текста уже слишком тусклый.
    t.text.lerp(t.text_hi, 0.42)
}

// Почти ровная линия: спокойный знак тишины, а не прогресс и не анимация.
const SILENCE_WAVE: [i32; 11] = [0, 0, 0, -1, -1, 0, 1, 1, 0, 0, 0];

fn dot_placeholder(ui: &mut Ui, r: R, has_track: bool) {
    let n = r.w.min(r.h);
    if has_track {
        if n >= 9 {
            dotted_note(ui, r, ui.t.text_hi);
        }
    } else if n >= SILENCE_WAVE.len() as i32 {
        let step = (n / 19).max(1);
        let stroke = (step / 2).clamp(1, 3);
        let amplitude = (step / 2).clamp(1, 4);
        let x = r.x + (r.w - SILENCE_WAVE.len() as i32 * step) / 2;
        let y = r.cy() - stroke / 2;
        let mut last = 0;
        let ink = dot_secondary(ui.t);
        for (i, &offset) in SILENCE_WAVE.iter().enumerate() {
            let at = x + i as i32 * step;
            ui.cv.fill(R::new(at, y + offset * amplitude, step, stroke), ink);
            if offset != last {
                // На вертикальном перепаде соединяем соседние отрезки.
                let top = y + offset.min(last) * amplitude;
                let rise = (offset - last).abs() * amplitude + stroke;
                ui.cv.fill(R::new(at, top, stroke, rise), ink);
            }
            last = offset;
        }
    }
}

fn dot_track_title(st: &State) -> Option<&str> {
    let title = st.media.title.as_str();
    (!title.trim().is_empty()).then_some(title)
}

#[derive(Clone, Copy)]
struct DotFrame {
    page: u8,
    from: u8,
    progress: f32,
    dots_visible: bool,
    feedback: Option<(&'static str, f32)>,
    marquee: Option<f32>,
}

fn square(r: R) -> R {
    let n = r.w.min(r.h);
    R::new(r.x + (r.w - n) / 2, r.y + (r.h - n) / 2, n, n)
}

fn shifted(r: R, dy: i32) -> R {
    R::new(r.x, r.y + dy, r.w, r.h)
}

fn px_fraction(n: i32, percent: i32) -> i32 {
    (n * percent + 50) / 100
}

struct Detail {
    art: R,
    source: R,
    title: R,
    artist: R,
    track: R,
}

fn detail_geometry(r: R) -> Detail {
    let n = r.w;
    let pad = px_fraction(n, 9).max(1);
    let art_side = px_fraction(n, 41).max(1);
    let source_side = px_fraction(n, 15).max(8).min(n / 3);
    let x = r.x + pad;
    let y = r.y + pad;
    let w = n - 2 * pad;
    let top = r.y + px_fraction(n, 58);
    let lower = r.y + px_fraction(n, 81);
    let h = lower - top;
    let title_h = if n >= 54 { (h * 11 + 19) / 20 } else { h };
    let seek_h = (n / 9).clamp(7, 22);
    Detail {
        art: R::new(x, y, art_side, art_side),
        source: R::new(r.right() - pad - source_side, y, source_side, source_side),
        title: R::new(x, top, w, title_h),
        artist: R::new(x, top + title_h, w, h - title_h),
        track: R::new(x, r.y + px_fraction(n, 89) - seek_h / 2, w, seek_h),
    }
}

// Альфа применяется к уже нарисованному квадрату только в углах. Такой clip
// фиксирован относительно плитки и не влечёт создание второго frame buffer.
fn save_corners(cv: &Canvas<'_>, r: R, radius: i32) -> Vec<(usize, u32, u32)> {
    let clip = cv.clip_rect();
    let mut previous = Vec::new();
    let radius = radius.min(r.w.min(r.h) / 2);
    if radius > 0 {
        let x = r.x + cv.ox;
        let y = r.y + cv.oy;
        let (w, h) = (r.w, r.h);
        for dy in 0..radius {
            for dx in 0..radius {
                let d = ((radius - dx) as f32 - 0.5).hypot((radius - dy) as f32 - 0.5);
                let a = ((radius as f32 + 0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u32;
                if a == 255 {
                    continue;
                }
                for (u, v) in [
                    (dx, dy),
                    (w - 1 - dx, dy),
                    (dx, h - 1 - dy),
                    (w - 1 - dx, h - 1 - dy),
                ] {
                    let u = x + u;
                    let v = y + v;
                    if u >= clip.x && v >= clip.y && u < clip.right() && v < clip.bottom() {
                        let i = v as usize * cv.w as usize + u as usize;
                        previous.push((i, cv.buf[i], a));
                    }
                }
            }
        }
    }
    previous
}

fn restore_corners(cv: &mut Canvas<'_>, previous: Vec<(usize, u32, u32)>) {
    for (i, before, a) in previous {
        let after = cv.buf[i];
        let mix = |s: u32| {
            ((((after >> s) & 255) * a + ((before >> s) & 255) * (255 - a) + 127) / 255) << s
        };
        cv.buf[i] = mix(24) | mix(16) | mix(8) | mix(0);
    }
}

pub(crate) fn round_mask(cv: &mut Canvas<'_>, r: R, radius: i32, paint: impl FnOnce(&mut Canvas<'_>)) {
    let before = save_corners(cv, r, radius);
    cv.push_clip(r);
    paint(cv);
    cv.pop_clip();
    restore_corners(cv, before);
}

fn art_into(cv: &mut Canvas<'_>, r: R, image: &Img) {
    if image.w <= 0 || image.h <= 0 {
        return;
    }
    let scale = (r.w as f32 / image.w as f32).max(r.h as f32 / image.h as f32);
    let (w, h) = (image.w as f32 * scale, image.h as f32 * scale);
    let (x, y) = (
        r.x as f32 + (r.w as f32 - w) * 0.5,
        r.y as f32 + (r.h as f32 - h) * 0.5,
    );
    cv.push_clip(r);
    cv.image_smooth_at(image, x, y, w, h, 1.0);
    cv.pop_clip();
}

fn art_image(st: &State, width: i32) -> Option<&Rc<Img>> {
    let name = &st.media.art;
    [
        st.art_hd.get(name),
        st.art.get(name).and_then(Option::as_ref),
        st.art_big.get(name),
    ]
    .into_iter()
    .flatten()
    .filter(|i| {
        i.w > 0
            && i.h > 0
            && (i.w as usize)
                .checked_mul(i.h as usize)
                .is_some_and(|n| i.px.len() >= n)
    })
    .min_by_key(|i| {
        let q = i.w.min(i.h);
        if q >= width {
            (false, q)
        } else {
            (true, -q)
        }
    })
}

fn marquee_distance(elapsed: f32, period: i32) -> i32 {
    const START: f32 = 0.9;
    const SPEED: f32 = 27.0;
    if period <= 0 || !elapsed.is_finite() {
        return 0;
    }
    (((elapsed - START).max(0.0) * SPEED).floor() as i32).rem_euclid(period)
}

fn marquee_text(ui: &mut Ui, face: Face, r: R, s: &str, c: C, clock: Option<f32>) {
    if r.w < 1 || r.h < 8 || s.is_empty() {
        return;
    }
    let measured = ui.w(face, s);
    ui.cv.push_clip(r);
    if let Some(t) = clock.filter(|_| measured > r.w) {
        let gap = (r.w / 4).clamp(14, 32);
        let period = measured + gap;
        let shift = marquee_distance(t, period);
        let y = r.y + (r.h - ui.f.line(face)) / 2;
        ui.text(face, r.x - shift, y, s, c);
        if period - shift < r.w {
            ui.text(face, r.x + period - shift, y, s, c);
        }
        let edge = (r.w / 12).clamp(2, 7);
        for i in 0..edge {
            let fade = 0.82 * (edge - i) as f32 / edge as f32;
            if shift > 0 {
                ui.cv
                    .fill(R::new(r.x + i, r.y, 1, r.h), ui.t.bg.alpha(fade));
            }
            ui.cv
                .fill(R::new(r.right() - 1 - i, r.y, 1, r.h), ui.t.bg.alpha(fade));
        }
        ui.anim = true;
    } else {
        ui.text_in(face, r, s, c);
    }
    ui.cv.pop_clip();
}

fn dot_caption_faces(side: i32, d: &Detail) -> [Face; 2] {
    // Маленькая плитка рисуется как раньше; на большой размер текста растёт
    // медленнее самой карточки, а исполнитель остаётся второстепенным.
    let growth = (side - 140).max(0);
    let title_max = (19 + growth / 65).min(22);
    let artist_max = (15 + growth / 75).min(17);
    [px((d.title.h + 1).clamp(9, title_max) as u16),
     px((d.artist.h + 1).clamp(9, artist_max) as u16)]
}

fn dot_feedback(ui: &mut Ui, region: R, round: i32, feedback: Option<(&'static str, f32)>) {
    if let Some((ico, alpha)) = feedback.filter(|&(_, a)| a > 0.0) {
        rounded(ui, region, round, DARK.alpha(0.56 * alpha));
        ui.cv.icon_in(ico, region, (region.w / 15).clamp(1, 7), WHITE.alpha(alpha));
    }
}

fn dot_detail(ui: &mut Ui, st: &State, r: R, accent: C, f: DotFrame) {
    ui.cv.fill(r, ui.t.bg);
    let d = detail_geometry(r);
    let round = px_fraction(d.art.w, 12).max(1);
    let title = dot_track_title(st);
    if let Some(img) = title.and_then(|_| art_image(st, d.art.w)) {
        round_mask(&mut ui.cv, d.art, round, |cv| {
            cv.fill(d.art, ui.t.bg);
            art_into(cv, d.art, img);
        });
    } else {
        rounded(ui, d.art, round, ui.t.surface_hi.alpha(1.0).lerp(accent, 0.10));
        dot_placeholder(ui, d.art, title.is_some());
    }
    dot_feedback(ui, d.art, round, f.feedback);
    let [title_face, artist_face] = dot_caption_faces(r.w, &d);
    if let Some(title) = title {
        source_badge(ui, st, d.source, ui.t.text_hi, ui.t.bg);
        marquee_text(ui, title_face, d.title, title, ui.t.text_hi, f.marquee);
        marquee_text(
            ui, artist_face, d.artist, &st.media.artist, dot_secondary(ui.t), f.marquee,
        );
    } else {
        marquee_text(
            ui, title_face, d.title, crate::i18n::tr("тишина"), ui.t.text_hi, None,
        );
    }
    if title.is_some() && st.media.live && d.track.w >= 48 {
        let ink = ui.t.text_hi;
        crate::widgets::live_mark(ui, d.track, accent, ink, ink.alpha(0.35));
        return;
    }
    let height = (r.w / 93).clamp(1, 4);
    let ty = d.track.cy() - height / 2;
    rounded(
        ui,
        R::new(d.track.x, ty, d.track.w, height),
        1,
        ui.t.text_hi.alpha(0.35),
    );
    if let Some(k) = title.and_then(|_| progress(st)) {
        let w = (k * d.track.w as f32).round() as i32;
        rounded(ui, R::new(d.track.x, ty, w, height), 1, ui.t.text_hi);
    }
}

fn dot_large(ui: &mut Ui, st: &State, r: R) {
    let title = dot_track_title(st);
    ui.cv.fill(r, ui.t.bg);
    if let Some(img) = title.and_then(|_| art_image(st, r.w)) {
        art_into(&mut ui.cv, r, img);
    } else {
        let n = px_fraction(r.w, 64);
        // той же чётности, что плитка: иначе середина уходит на точку от двойного округления
        let n = n + (r.w - n) % 2;
        dot_placeholder(
            ui,
            R::new(r.x + (r.w - n) / 2, r.y + (r.h - n) / 2, n, n),
            title.is_some(),
        );
    }
}

fn dot_targets(r: R) -> Option<[R; 2]> {
    if r.w < 30 {
        return None;
    }
    let hit = (r.w / 11).clamp(14, 32).min(r.w / 2);
    let x = r.right() - hit - 1;
    let y = r.cy() - hit;
    Some([R::new(x, y, hit, hit), R::new(x, y + hit, hit, hit)])
}

fn remove_rect(r: R, cut: R) -> [R; 4] {
    let k = r.inter(&cut);
    if k.empty() {
        return [r, R::default(), R::default(), R::default()];
    }
    [
        R::new(r.x, r.y, r.w, k.y - r.y),
        R::new(r.x, k.bottom(), r.w, r.bottom() - k.bottom()),
        R::new(r.x, k.y, k.x - r.x, k.h),
        R::new(k.right(), k.y, r.right() - k.right(), k.h),
    ]
}

fn dot_body_targets(r: R, rad: i32, exclude: &[R]) -> Vec<R> {
    let mut parts = vec![R::new(r.x, r.y + rad, r.w, r.h - 2 * rad)];
    for j in 0..rad {
        let dy = rad as f32 - j as f32 - 0.5;
        let dx = ((rad as f32).powi(2) - dy * dy).max(0.0).sqrt();
        let cut = (rad as f32 - dx).ceil() as i32;
        for y in [r.y + j, r.bottom() - 1 - j] {
            parts.push(R::new(r.x + cut, y, r.w - 2 * cut, 1));
        }
    }
    for &zone in exclude {
        parts = parts
            .into_iter()
            .flat_map(|b| remove_rect(b, zone))
            .filter(|b| !b.empty())
            .collect();
    }
    parts.into_iter().filter(|b| !b.empty()).collect()
}

fn dot(ui: &mut Ui, st: &State, r: R, accent: C, id: u32, mut f: DotFrame) {
    let r = square(r);
    let rad = px_fraction(r.w, 12).clamp(1, 48).min(r.w / 2);
    if !st.animations() {
        f.progress = 1.0;
        f.marquee = None;
    }
    if st.editing {
        f.marquee = None;
        f.feedback = None;
    }
    let go = if f.progress.is_finite() {
        f.progress.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let moving = f.page != f.from && go < 1.0;
    let dy = (go * r.h as f32).round() as i32;
    // Скрытый индикатор не отнимает часть зоны клика/свайпа у обложки.
    let targets = if f.dots_visible { dot_targets(r) } else { None };

    // HiDPI-повтор текста в скользящем кадре рисовал бы его поверх угла маски.
    let text_layer = ui.cv.text_layer.enabled;
    ui.cv.text_layer.enabled &= !moving;
    // Подложка и обе страницы выводятся в одном неизменном скруглённом контуре.
    // round_mask принимает Canvas; переносим маску наружу, пока рисуем текст через Ui.
    let corners = save_corners(&ui.cv, r, rad);
    ui.cv.push_clip(r);
    if moving {
        let dir = if f.page > f.from { 1 } else { -1 };
        for (page, rect) in [
            (f.from, shifted(r, -dir * dy)),
            (f.page, shifted(r, dir * (r.h - dy))),
        ] {
            ui.cv.push_clip(rect);
            if page == 0 {
                dot_large(ui, st, rect);
            } else {
                dot_detail(
                    ui,
                    st,
                    rect,
                    accent,
                    DotFrame {
                        marquee: None,
                        feedback: None,
                        ..f
                    },
                );
            }
            ui.cv.pop_clip();
        }
    } else if f.page == 0 {
        dot_large(ui, st, r);
        let side = (r.w / 3).clamp(18, 82).min(r.w);
        let badge = R::new(r.x + (r.w - side) / 2, r.y + (r.h - side) / 2, side, side);
        dot_feedback(ui, badge, radius(badge, 4), f.feedback);
    } else {
        dot_detail(ui, st, r, accent, f);
    }
    if let Some(dots) = targets {
        // На обложке сохраняем независимый от фотографии светлый знак с тёмной обводкой.
        let art = dot_track_title(st).is_some() && art_image(st, r.w).is_some();
        let cover_bottom = if moving {
            if f.page == 0 { r.y + dy } else { r.bottom() - dy }
        } else if f.page == 0 {
            r.bottom()
        } else {
            r.y
        };
        let d = px_fraction(r.w, 2).clamp(3, 8);
        for (page, t) in dots.into_iter().enumerate() {
            let active = page as u8 == f.page;
            let x = t.x + (t.w - d) / 2;
            let y = if page == 0 {
                t.bottom() - d - 1
            } else {
                t.y + 1
            };
            let (rim, ink) = if art && y - 1 < cover_bottom { (DARK, WHITE) }
                else { (ui.t.bg, ui.t.text_hi) };
            let hover = !st.editing && ui.hover(t);
            rounded(
                ui,
                R::new(x - 1, y - 1, d + 2, d + 2),
                (d + 2) / 2,
                rim.alpha(if hover { 0.52 } else { 0.35 }),
            );
            rounded(
                ui,
                R::new(x, y, d, d),
                d / 2,
                ink.alpha(if active || hover { 1.0 } else { 0.46 }),
            );
        }
    }
    ui.cv.pop_clip();
    restore_corners(&mut ui.cv, corners);
    ui.cv.text_layer.enabled = text_layer;
    if st.animations() && (moving || f.feedback.is_some()) {
        ui.anim = true;
    }
    if st.editing {
        return;
    }
    let mut used = vec![];
    if let Some(dots) = targets {
        for (page, t) in dots.into_iter().enumerate() {
            used.push((t, Act::WidgetMusicPage(id, page as u8)));
        }
    }
    if !moving && f.page != 0 {
        let d = detail_geometry(r);
        if d.art.w >= 12 && st.media.can_widget(&Act::MediaPlay) {
            used.push((d.art, Act::WidgetMusicToggle(id, 1)));
        }
        if d.track.w >= 18 && progress(st).is_some() && st.media.can_widget(&Act::MediaSeek) {
            used.push((d.track, Act::MediaSeek));
        }
    }
    let exclude: Vec<_> = used.iter().map(|(r, _)| *r).collect();
    let cover_click = !moving && f.page == 0 && st.media.can_widget(&Act::MediaPlay);
    for b in dot_body_targets(r, rad, &exclude) {
        let (act, cursor) = if cover_click {
            (Act::WidgetMusicToggle(id, 0), Cur::Pointer)
        } else {
            (Act::WidgetMusicScroll(id), Cur::Default)
        };
        ui.zone(b, act, cursor);
    }
    for (b, act) in used {
        ui.zone(b, act, Cur::Pointer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounded_clip_uses_actual_height_and_does_not_leave_an_extra_ring() {
        for (w, h) in [(31, 23), (23, 31)] {
            let face = R::new(0, 0, w, h);
            let mut px = vec![0u32; (w * h) as usize];
            let mut cv = Canvas::new(&mut px, w, h);
            let ink = C(0xffe6c193);
            round_mask(&mut cv, face, 6, |cv| cv.fill(face, ink));
            let at = |x, y| px[(y * w + x) as usize];
            for (x, y) in [(0, 0), (0, h - 1), (w - 1, 0), (w - 1, h - 1)] {
                assert_eq!(at(x, y), 0);
            }
            for (x, y) in [(w / 2, 0), (w / 2, h - 1), (0, h / 2), (w - 1, h / 2)] {
                assert_eq!(at(x, y), ink.0);
            }
            for y in 0..h {
                for x in 0..w {
                    assert_eq!(at(x, y), at(w - 1 - x, h - 1 - y));
                }
            }
        }
    }

    use crate::{config::Settings, media::WidgetControls, wm::Wm};

    fn media() -> State {
        let mut st = State::new(Settings::default(), Wm::default());
        let m = &mut st.media;
        m.inst = "demo-widget".into();
        m.player = "Hikari Demo".into();
        m.status = "Paused".into();
        m.title = "Evening skyline".into();
        m.artist = "Studio fixtures".into();
        m.art = "synthetic cache key".into();
        m.length = 180.;
        m.pos = 70.;
        m.widget_controls = WidgetControls {
            control: true,
            play: true,
            pause: true,
            previous: true,
            next: true,
            seek: true,
            ..Default::default()
        };
        let ramp = (0..4096)
            .map(|p| 0xff1a0014 | ((p % 64) << 10) | ((p / 64) << 2))
            .collect();
        st.art.insert(
            m.art.clone(),
            Some(Rc::new(Img {
                w: 64,
                h: 64,
                px: ramp,
            })),
        );
        st
    }

    fn raster(st: &State, w: i32, h: i32, look: &str) -> (Vec<u32>, Vec<crate::ui::Zone>) {
        let (data, z, _) = raster_frame(st, w, h, look, None);
        (data, z)
    }

    fn detail() -> DotFrame {
        DotFrame {
            page: 1,
            from: 1,
            progress: 1.0,
            dots_visible: true,
            feedback: None,
            marquee: None,
        }
    }

    fn raster_frame(
        st: &State,
        w: i32,
        h: i32,
        look: &str,
        frame: Option<DotFrame>,
    ) -> (Vec<u32>, Vec<crate::ui::Zone>, bool) {
        let mut f = crate::font::Fonts::new();
        let mut ic = crate::icons::Icons::new("");
        let mut data = vec![0; ((w + 14) * (h + 18)) as usize];
        let mut ui = Ui {
            cv: crate::gfx::Canvas::new(&mut data, w + 14, h + 18),
            f: &mut f,
            ic: &mut ic,
            t: st.t,
            zones: vec![],
            ptr: Some((8., 10.)),
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        let r = R::new(7, 9, w, h);
        let tint = C::hex(0x53c2ce);
        if let Some(frame) = frame {
            dot(&mut ui, st, r, tint, 7, frame);
        } else {
            draw(&mut ui, st, r, look, tint, 7);
        }
        (ui.cv.buf.to_vec(), ui.zones, ui.anim)
    }

    /// постер: обложка слева, справа ничего не налезает друг на друга; снимок — обе темы и размеры
    #[test]
    fn poster_parts_keep_apart_at_every_size() {
        for (w, h) in [(156, 76), (240, 96), (340, 164), (516, 164), (692, 164), (692, 340), (860, 340), (1040, 340)] {
            let r = R::new(3, 5, w, h);
            let p = Poster::new(r);
            let left = R::new(p.play.x - p.gap - p.side, p.play.y, p.side, p.play.h);
            let right = R::new(p.play.right() + p.gap, p.play.y, p.side, p.play.h);
            for q in [p.art, p.title, p.artist, p.track, p.play, left, right] {
                assert_eq!(q.inter(&r), q, "{w}×{h}: {q:?}");
            }
            assert!(p.title.bottom() <= p.artist.y && p.artist.bottom() <= p.track.y && p.track.bottom() <= p.play.y, "{w}×{h}");
            assert!(left.x >= p.title.x - 4, "{w}×{h}: кнопка на обложке");
            assert!(w < 340 || snake_fits(p.track), "{w}×{h}: змейке тесно");
        }
        let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") else { return };
        for light in [false, true] {
            let mut st = media();
            st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
            // обложка поярче заглушки теста
            let img = Img { w: 300, h: 300, px: (0..90000).map(|i| {
                let (x, y) = (i % 300, i / 300);
                let ring = (((x - 150) * (x - 150) + (y - 130) * (y - 130)) as f32).sqrt();
                if ring < 70.0 { 0xfff2_c14e } else { 0xff00_0000 | (40 + y as u32 / 3) << 16 | 40 << 8 | (110 + x as u32 / 3) }
            }).collect() };
            st.art_big.insert(st.media.art.clone(), Rc::new(img));
            (st.media.title, st.media.artist) = ("All I Want for Christmas Is You".into(), "Mariah Carey".into());
            let (sw, sh) = (1100, 720);
            let mut data = vec![if light { 0xffd0_c8c8 } else { 0xff7a_3040u32 }; (sw * sh) as usize];
            let (mut f, mut ic) = (crate::font::Fonts::new(), crate::icons::Icons::new(""));
            let mut ui = Ui {
                cv: Canvas::new(&mut data, sw, sh), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            let c = st.t.red;
            for (n, q) in [R::new(10, 10, 516, 164), R::new(540, 10, 340, 164), R::new(890, 10, 200, 90),
                R::new(10, 190, 692, 164), R::new(10, 370, 692, 340)].into_iter().enumerate() {
                draw(&mut ui, &st, q, "poster", if n == 1 { C::hex(0xa8d0ad) } else { c }, 7);
            }
            drop(ui);
            let rgb = data.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
            image::RgbImage::from_raw(sw as u32, sh as u32, rgb).unwrap()
                .save(format!("{dir}/poster-{}.png", if light { "light" } else { "dark" })).unwrap();
        }
    }

    #[test]
    fn artwork_crop_preserves_proportions_and_rounded_alpha() {
        for (dw, dh) in [(710, 89), (200, 300), (36, 32), (3000, 36), (38, 2300)] {
            let (x, y, w, h) = sample_span(64, 64, dw, dh);
            assert!((w / h - dw as f64 / dh as f64).abs() < 1e-8);
            assert!(x >= 0.0 && y >= 0.0 && x + w <= 64.001 && y + h <= 64.001);
        }
        let st = media();
        let art = photo(&st).unwrap();
        let converted = make_back(art, 180, 90, 12, C::hex(0x337799), (180, 90));
        assert_eq!(converted.px[0], 0);
        assert_ne!(converted.px[converted.px.len() / 2 + 80], 0);
        let draw_with = raster(&st, 180, 90, "cover").0;
        let mut st = st;
        st.art.clear();
        let flat = raster(&st, 180, 90, "cover").0;
        assert_ne!(draw_with, flat);
    }

    #[test]
    fn hidden_dots_leave_their_zones_to_the_cover_and_keep_it_idle() {
        let st = media();
        let (initial, hidden, anim) = raster_frame(&st, 93, 93, "dot", None);
        let (active, visible, _) = raster_frame(
            &st, 93, 93, "dot", Some(DotFrame { page: 0, from: 0, ..detail() }),
        );
        assert!(!anim);
        assert_ne!(initial, active);
        assert!(hidden.iter().all(|z| !matches!(z.act, Act::WidgetMusicPage(..))));
        let dots: Vec<_> = visible.iter().filter(|z| matches!(z.act, Act::WidgetMusicPage(..))).collect();
        assert_eq!(dots.len(), 2);
        for dot in dots {
            assert!(hidden.iter().any(|z| z.act == Act::WidgetMusicToggle(7, 0)
                && z.r.contains((dot.r.x + dot.r.w / 2) as f64, dot.r.cy() as f64)));
        }
    }

    /// мелкая «обложка» без полосы частых кадров не просит
    #[test]
    fn only_a_cover_with_a_track_has_a_snake() {
        assert!(!has_snake(R::new(0, 0, 120, 50), "cover"));
        assert!(!has_snake(R::new(0, 0, 131, 90), "cover"));
        assert!(has_snake(R::new(0, 0, 180, 90), "cover"));
    }

    /// играет — змейка изогнута по всей пройденной части, а не только у бегунка; пауза — прямая
    #[test]
    fn cover_snake_waves_along_the_whole_played_part() {
        let mut st = media();
        st.media.length = 1e6;
        st.media.pos = 9e5;
        // сколько рядов занимает змейка в каждой четверти пройденного
        let rows = |st: &State| {
            let (w, h) = (300, 40);
            let mut f = crate::font::Fonts::new();
            let mut ic = crate::icons::Icons::new("");
            let mut data = vec![0; (w * h) as usize];
            let mut ui = Ui {
                cv: crate::gfx::Canvas::new(&mut data, w, h),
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
            track(&mut ui, st, R::new(0, 0, w, h), WHITE, Some(1));
            let px = ui.cv.buf.to_vec();
            [0, 1, 2, 3].map(|q| {
                (0..h)
                    .filter(|y| {
                        (q * 64 + 4..q * 64 + 60).any(|x| px[(y * w + x) as usize] == WHITE.premul())
                    })
                    .count()
            })
        };
        assert_eq!(rows(&st), [4; 4]);
        st.media.status = "Playing".into();
        rows(&st);
        std::thread::sleep(std::time::Duration::from_millis(1000));
        let wavy = rows(&st);
        assert!(wavy.iter().all(|&n| n >= 10), "{wavy:?}");
    }

    #[test]
    fn hit_regions_respect_mpris_capabilities_and_editor_mode() {
        let mut st = media();
        let (_, z) = raster(&st, 182, 89, "cover");
        for act in [
            Act::MediaPlay,
            Act::MediaPrev,
            Act::MediaNext,
            Act::MediaSeek,
        ] {
            assert!(z.iter().any(|z| z.act == act), "{act:?}");
        }
        let (_, cover) = raster(&st, 93, 93, "dot");
        assert!(cover.iter().all(|z| matches!(
            z.act,
            Act::WidgetMusicPage(7, _) | Act::WidgetMusicToggle(7, 0)
        )));
        assert!(cover.iter().any(|z| z.act == Act::WidgetMusicToggle(7, 0)
            && z.r.contains(48., 47.)));
        let (_, z, _) = raster_frame(&st, 93, 93, "dot", Some(detail()));
        assert!(z.iter().any(|z| z.act == Act::WidgetMusicToggle(7, 1)));
        assert!(z.iter().any(|z| z.act == Act::MediaSeek));
        assert!(z
            .iter()
            .filter(|z| matches!(z.act, Act::WidgetMusicPage(7, _)))
            .all(|z| z.r.w >= 14 && z.r.h >= 14));
        st.media.widget_controls.seek = false;
        st.media.widget_controls.previous = false;
        let (_, z) = raster(&st, 182, 89, "cover");
        assert!(z
            .iter()
            .all(|z| !matches!(z.act, Act::MediaSeek | Act::MediaPrev)));
        st.media.widget_controls.play = false;
        st.media.status = "Playing".into();
        assert!(raster_frame(&st, 93, 93, "dot", Some(detail()))
            .1
            .iter()
            .any(|z| z.act == Act::WidgetMusicToggle(7, 1))); // Pause
        assert!(raster(&st, 292, 292, "dot").1.iter()
            .any(|z| z.act == Act::WidgetMusicToggle(7, 0)));
        st.media.widget_controls.pause = false;
        assert!(!raster(&st, 292, 292, "dot").1.iter()
            .any(|z| z.act == Act::WidgetMusicToggle(7, 0)));
        assert!(raster_frame(&st, 93, 93, "dot", Some(detail()))
            .1
            .iter()
            .all(|z| z.act != Act::WidgetMusicToggle(7, 1)));
        st.media.widget_controls.control = false;
        assert!(raster(&st, 182, 89, "cover").1.is_empty());
        st.editing = true;
        st.media.widget_controls = media().media.widget_controls;
        assert!(raster(&st, 182, 89, "cover").1.is_empty());
        assert!(raster(&st, 88, 88, "dot").1.is_empty());
    }

    #[test]
    fn compact_and_extreme_shapes_never_paint_or_click_outside_card() {
        let mut st = media();
        for (n, (w, h)) in [
            (36, 32),
            (60, 59),
            (86, 86),
            (154, 80),
            (690, 260),
            (36, 390),
            (396, 32),
        ]
        .into_iter()
        .enumerate()
        {
            if n == 3 {
                st.media.length = f64::NAN;
            }
            for style in ["cover", "poster", "dot"] {
                let r = R::new(7, 9, w, h);
                let (data, z) = raster(&st, w, h, style);
                assert!(data.iter().any(|&p| p != 0));
                for (i, p) in data.into_iter().enumerate() {
                    let i = i as i32;
                    if !r.contains((i % (w + 14)) as f64, (i / (w + 14)) as f64) {
                        assert_eq!(p, 0);
                    }
                }
                for zone in &z {
                    assert_eq!(zone.r.inter(&r), zone.r);
                }
                for (i, zone) in z.iter().enumerate() {
                    for other in &z[i + 1..] {
                        assert!(zone.r.inter(&other.r).empty());
                    }
                }
                if !st.media.length.is_finite() {
                    assert!(z.iter().all(|z| z.act != Act::MediaSeek));
                }
            }
        }
    }
    #[test]
    fn slide_and_square_keep_fixed_round_clip() {
        let mut st = media();
        st.set.animations = true;
        let (w, h) = (174, 93);
        let r = R::new(7, 9, w, h);
        let q = square(r);
        assert_eq!((q.w, q.h), (93, 93));
        let base = DotFrame {
            page: 1,
            from: 0,
            progress: 0.0,
            ..detail()
        };
        let (cover, _, _) = raster_frame(&st, w, h, "dot", Some(DotFrame { page: 0, ..base }));
        let (details, z, _) = raster_frame(&st, w, h, "dot", Some(detail()));
        let mut previous = None;
        for p in [0.0, 0.2, 0.5, 0.75, 1.0] {
            let frame = DotFrame {
                progress: p,
                ..base
            };
            let (data, z, anim) = raster_frame(&st, w, h, "dot", Some(frame));
            let at = |x: i32, y: i32| data[(y * (w + 14) + x) as usize];
            for (x, y) in [
                (q.x, q.y),
                (q.right() - 1, q.y),
                (q.x, q.bottom() - 1),
                (q.right() - 1, q.bottom() - 1),
                (q.x - 1, q.cy()),
                (q.right(), q.cy()),
            ] {
                assert_eq!(at(x, y), 0, "leak at {p} ({x},{y})");
                assert!(z.iter().all(|z| !z.r.contains(x as f64, y as f64)));
            }
            if p < 1.0 {
                assert!(anim);
                assert!(z.iter().all(|z| matches!(
                    z.act,
                    Act::WidgetMusicPage(7, _) | Act::WidgetMusicScroll(7)
                )));
            } else {
                assert!(!anim);
                assert_eq!(data, details);
            }
            if let Some(prev) = previous {
                assert_ne!(data, prev);
            }
            previous = Some(data);
        }
        assert_ne!(cover, details);
        for (i, zi) in z.iter().enumerate() {
            assert_eq!(zi.r.inter(&q), zi.r);
            for zj in &z[i + 1..] {
                assert!(zi.r.inter(&zj.r).empty());
            }
        }
        st.set.animations = false;
        let (no_anim, _, running) = raster_frame(&st, w, h, "dot", Some(base));
        assert_eq!(no_anim, details);
        assert!(!running);
    }

    #[test]
    fn font_stays_compact_and_cover_feedback_does_not_change_hit_regions() {
        let mut st = media();
        for n in [93, 140] {
            let d = detail_geometry(R::new(0, 0, n, n));
            let [title, artist] = dot_caption_faces(n, &d);
            assert_eq!(title.px, (d.title.h + 1).clamp(9, 39) as u16);
            assert_eq!(artist.px, (d.artist.h + 1).clamp(9, 39) as u16);
        }
        for n in [292, 515] {
            let d = detail_geometry(R::new(0, 0, n, n));
            let [title, artist] = dot_caption_faces(n, &d);
            assert!((18..=22).contains(&title.px) && (14..=17).contains(&artist.px));
            assert!(title.px > artist.px);
        }
        let n = 292;
        let cover = DotFrame { page: 0, from: 0, ..detail() };
        let posted = DotFrame { feedback: Some(("pause", 0.8)), ..cover };
        let (still, before, anim0) = raster_frame(&st, n, n, "dot", Some(cover));
        let (pressed, after, anim1) = raster_frame(&st, n, n, "dot", Some(posted));
        assert_ne!(pressed, still);
        assert!(!anim0);
        assert_eq!(anim1, st.animations());
        assert_eq!(before.len(), after.len());
        assert!(before.iter().zip(&after).all(|(p, q)| p.act == q.act && p.r == q.r));
        let r = R::new(7, 9, n, n);
        for (i, z) in after.iter().enumerate() {
            assert_eq!(z.r, r.inter(&z.r));
            assert!(!z.r.contains(f64::from(r.x), f64::from(r.y)));
            assert!(after[i + 1..].iter().all(|q| z.r.inter(&q.r).empty()));
        }
        st.set.animations = false;
        let (reduced, _, needs_frames) = raster_frame(&st, n, n, "dot", Some(posted));
        assert_ne!(reduced, still); // краткий статичный знак, без фоновых кадров
        assert!(!needs_frames);
    }

    #[test]
    fn marquee_only_runs_for_overflowing_details_after_initial_pause() {
        let mut st = media();
        st.set.animations = true;
        st.media.title = "Long title for narrow pixels on a very small screen".into();
        st.media.artist = "Al".into();
        let f = DotFrame {
            marquee: Some(0.3),
            ..detail()
        };
        let (a, _, anim) = raster_frame(&st, 93, 93, "dot", Some(f));
        assert!(anim);
        let (b, _, _) = raster_frame(
            &st,
            93,
            93,
            "dot",
            Some(DotFrame {
                marquee: Some(0.8),
                ..f
            }),
        );
        assert_eq!(a, b);
        let (c, _, _) = raster_frame(
            &st,
            93,
            93,
            "dot",
            Some(DotFrame {
                marquee: Some(2.4),
                ..f
            }),
        );
        assert_ne!(a, c);

        // Длинный пробел оставляет чистый фон под движущейся маской по обеим кромкам.
        st.t = Theme::new(0x49b6d6, 0.88, 0.4, 0.2, 0.35, true);
        let n = 140;
        st.media.title = format!("{}Title", " ".repeat(120));
        let shifted = DotFrame { marquee: Some(2.4), ..detail() };
        let (data, _, anim) = raster_frame(&st, n, n, "dot", Some(shifted));
        assert!(anim);
        let title = detail_geometry(R::new(7, 9, n, n)).title;
        for x in [title.x, title.right() - 1] {
            for y in title.y..title.bottom() {
                assert_eq!(data[(y * (n + 14) + x) as usize], st.t.bg.premul());
            }
        }
        let geo = detail_geometry(R::new(7, 9, 93, 93));
        let range = |r: R| (r.y * 107) as usize..(r.bottom() * 107) as usize;
        assert_eq!(&a[range(geo.artist)], &c[range(geo.artist)]);
        st.media.title = "Hi".into();
        assert!(!raster_frame(&st, 93, 93, "dot", Some(f)).2);
        st.media.title = "A long title that doesn't fit".into();
        st.editing = true;
        assert!(!raster_frame(&st, 93, 93, "dot", Some(f)).2);
    }

    #[test]
    fn silence_wave_is_thin_centered_static_and_fits_the_tiny_art_square() {
        let st = media();
        for n in [13, 20, 38, 90] {
            let size = n + 4;
            let r = R::new(2, 2, n, n);
            let mut px = vec![0; (size * size) as usize];
            let mut f = crate::font::Fonts::new();
            let mut ic = crate::icons::Icons::new("");
            let mut ui = Ui {
                cv: Canvas::new(&mut px, size, size),
                f: &mut f, ic: &mut ic, t: st.t, zones: vec![], ptr: None,
                down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            dot_placeholder(&mut ui, r, false);
            assert!(!ui.anim && ui.zones.is_empty());
            drop(ui);
            let (mut x0, mut x1, mut y0, mut y1) = (size, 0, size, 0);
            for (i, &c) in px.iter().enumerate() {
                if c != 0 {
                    let i = i as i32;
                    let (x, y) = (i % size, i / size);
                    assert!(r.contains(f64::from(x), f64::from(y)));
                    assert_eq!(c, dot_secondary(st.t).premul());
                    (x0, x1) = (x0.min(x), x1.max(x));
                    (y0, y1) = (y0.min(y), y1.max(y));
                }
            }
            assert!(x1 - x0 >= 10 && y1 - y0 >= 2 && (y1 - y0) * 3 <= x1 - x0);
            assert!((x0 + x1 + 1 - (2 * r.x + r.w)).abs() <= 1);
            assert!((y0 + y1 + 1 - (2 * r.y + r.h)).abs() <= 1);
        }
    }

    #[test]
    fn silence_hides_stale_art_and_badge_but_a_track_without_art_keeps_its_source() {
        let cover = DotFrame { page: 0, from: 0, ..detail() };
        for (w, h) in [(93, 93), (36, 32)] {
            let r = R::new(7, 9, w, h);
            let d = detail_geometry(square(r));
            let mut st = media();
            st.media.player = "Firefox".into();
            let with_art = raster_frame(&st, w, h, "dot", Some(cover)).0;
            st.media.title = " \t".into();
            let silent = [cover, detail()].map(|f| raster_frame(&st, w, h, "dot", Some(f)).0);
            st.art.clear();
            st.media = Default::default();
            let no_player = [cover, detail()].map(|f| raster_frame(&st, w, h, "dot", Some(f)).0);
            assert_eq!(silent, no_player);
            assert_ne!(silent[0], with_art);

            st.media.title = "Test track".into();
            st.media.status = "Paused".into();
            st.media.player = "Firefox".into();
            let paused = [cover, detail()].map(|f| raster_frame(&st, w, h, "dot", Some(f)).0);
            st.media.status = "Playing".into();
            assert_eq!(paused, [cover, detail()].map(|f| raster_frame(&st, w, h, "dot", Some(f)).0));
            let at = |data: &[u32], x: i32, y: i32| data[(y * (w + 14) + x) as usize];
            let sub = |data: &[u32], r: R| {
                (r.y..r.bottom()).flat_map(|y| (r.x..r.right()).map(move |x| at(data, x, y))).collect::<Vec<_>>()
            };
            assert_ne!(silent[0], paused[0]);
            let wave = sub(&silent[1], d.art);
            assert!(wave.contains(&dot_secondary(st.t).premul()) && !wave.contains(&st.t.text_hi.premul()));
            assert_ne!(wave, sub(&paused[1], d.art));
            assert!(sub(&silent[1], d.source).iter().all(|&p| p == st.t.bg.premul()));
            if w == 93 {
                let badge = sub(&paused[1], d.source);
                assert!(badge.contains(&st.t.text_hi.premul()));
                st.media.player = "Spotify".into();
                let spotify = raster_frame(&st, w, h, "dot", Some(detail())).0;
                let spotify_badge = sub(&spotify, d.source);
                assert!(spotify_badge.contains(&st.t.text_hi.premul()));
                assert_ne!(spotify_badge, badge);
            }

            for data in &silent {
                for (i, &p) in data.iter().enumerate() {
                    let i = i as i32;
                    if !square(r).contains((i % (w + 14)) as f64, (i / (w + 14)) as f64) {
                        assert_eq!(p, 0);
                    }
                }
            }
        }
    }

    #[test]
    fn square_pages_use_shell_palette_without_recoloring_artwork_or_wide_style() {
        let n = 140;
        let r = R::new(7, 9, n, n);
        let d = detail_geometry(r);
        let mut st = media();
        let cover = DotFrame { page: 0, from: 0, ..detail() };
        let raster_dot = |st: &State, f: DotFrame| raster_frame(st, n, n, "dot", Some(f)).0;
        let dark = crate::theme::Theme::new(0xbf5145, 0.8, 0.4, 0.22, 0.35, false);
        let light = crate::theme::Theme::new(0x49b6d6, 0.88, 0.4, 0.2, 0.35, true);
        let at = |data: &[u32], x, y| data[(y * (n + 14) + x) as usize];
        let mut first_art = None;
        let mut first_wide = None;
        for t in [dark, light] {
            st.t = t;
            let with_art = raster_dot(&st, cover);
            let wide = raster(&st, 270, 130, "cover").0;
            if let Some(before) = first_art.replace(with_art.clone()) {
                assert_eq!(with_art, before);
            }
            if let Some(before) = first_wide.replace(wide.clone()) {
                assert_eq!(wide, before);
            }

            let detail_art = raster_dot(&st, detail());
            let saved = std::mem::take(&mut st.art);
            let no_art = raster_dot(&st, detail());
            assert_ne!(at(&no_art, d.art.x + d.art.w / 2, d.art.cy()), at(&detail_art, d.art.x + d.art.w / 2, d.art.cy()));
            assert!(no_art.contains(&t.text_hi.premul()));
            assert_eq!(at(&no_art, r.x + r.w / 2, r.y + 2), t.bg.premul());
            let played = at(&no_art, d.track.x + d.track.w / 5, d.track.cy());
            let tail = at(&no_art, d.track.right() - 3, d.track.cy());
            assert_eq!(played, t.text_hi.premul());
            assert_ne!(tail, t.bg.premul());
            assert_ne!(played, tail);
            st.art = saved;

            let title = std::mem::take(&mut st.media.title); // Даже со старой обложкой в кеше.
            for f in [cover, detail()] {
                let idle = raster_dot(&st, f);
                assert_eq!(at(&idle, r.x + r.w / 2, r.y + 2), t.bg.premul());
                assert_eq!(at(&idle, d.source.x + d.source.w / 2, d.source.cy()), t.bg.premul());
                let (tiny, _, _) = raster_frame(&st, 36, 32, "dot", Some(f));
                assert_eq!(tiny[0], 0);
                assert!(tiny.contains(&t.bg.premul()));
            }
            st.media.title = title;
        }
    }

    #[test]
    fn silent_and_tiny_shift_frame_keeps_both_targets() {
        let mut st = media();
        st.art.clear();
        st.media.title.clear();
        st.media.widget_controls = WidgetControls::default();
        for (w, h) in [(36, 32), (32, 440), (440, 32), (92, 93)] {
            let (a, z, _) = raster_frame(
                &st,
                w,
                h,
                "dot",
                Some(DotFrame {
                    page: 0,
                    from: 0,
                    ..detail()
                }),
            );
            assert!(a.iter().any(|&p| p != 0));
            let (b, detail_hit, _) = raster_frame(&st, w, h, "dot", Some(detail()));
            assert_ne!(a, b);
            for hits in [&z, &detail_hit] {
                assert_eq!(
                    hits.iter()
                        .filter(|z| matches!(z.act, Act::WidgetMusicPage(7, _)))
                        .count(),
                    2
                );
                for (i, zi) in hits.iter().enumerate() {
                    assert!(matches!(
                        zi.act,
                        Act::WidgetMusicPage(7, _) | Act::WidgetMusicScroll(7)
                    ));
                    for zj in &hits[i + 1..] {
                        assert!(zi.r.inter(&zj.r).empty());
                    }
                }
            }
        }
        st.media.title = "Track".into();
        st.media.widget_controls = media().media.widget_controls;
        let (clean, _, _) = raster_frame(&st, 93, 93, "dot", Some(detail()));
        let (feedback, _, _) = raster_frame(
            &st,
            93,
            93,
            "dot",
            Some(DotFrame {
                feedback: Some(("pause", 0.9)),
                ..detail()
            }),
        );
        assert_ne!(feedback, clean);
    }
}
