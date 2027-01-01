// Картинки настроек дока и вариантов: образец дока и маленькие схемы.
use crate::app::State;
use crate::font::PX;
use crate::gfx::{BoxStyle, Canvas, Img, C, R};
use crate::theme::Theme;
use crate::ui::Ui;
use std::cell::RefCell;
use std::rc::Rc;

/// готовые скругления угла дока плитками в настройках
pub(crate) fn corner(key: &str) -> i32 {
    match key {
        "straight" => 0,
        "soft" => 6,
        "capsule" => 24,
        _ => 12,
    }
}

struct Backdrop {
    sharp: Img,
    blur: Img,
}

type BackdropKey = (C, C, C, bool);
thread_local! {
    static BACKDROP: RefCell<Option<(BackdropKey, Rc<Backdrop>)>> = const { RefCell::new(None) };
}

/// Правый нижний участок штатных обоев. Без пользовательских обоев, снимков и виджетов.
fn backdrop(t: Theme) -> Rc<Backdrop> {
    let key = (t.bg, t.red, t.border, t.light);
    BACKDROP.with_borrow_mut(|cache| {
        if let Some((_, pic)) = cache.as_ref().filter(|(old, _)| *old == key) {
            return pic.clone();
        }
        let wall = crate::wall::generate(key.0, key.1, key.2, key.3);
        let (w, h) = (wall.width().min(224), wall.height().min(64));
        let crop =
            image::imageops::crop_imm(&wall, wall.width() - w, wall.height() - h, w, h).to_image();
        let pic = Rc::new(Backdrop {
            sharp: crate::icons::from_rgba(&crop),
            blur: crate::icons::from_rgba(&image::imageops::fast_blur(&crop, 1.6)),
        });
        *cache = Some((key, pic.clone()));
        pic
    })
}

fn app_icon(cv: &mut Canvas, img: &Img, x: i32, y: i32, side: i32) {
    let (w, h) = if img.w >= img.h {
        (side, (side * img.h / img.w.max(1)).max(1))
    } else {
        ((side * img.w / img.h.max(1)).max(1), side)
    };
    let r = R::new(x - w / 2, y - h, w, h);
    cv.image_smooth(img, r, 1.0);
}

fn paint(ui: &mut Ui, st: &State, frame: R, bg: Option<&Backdrop>) {
    let clip = ui.cv.clip_rect();
    if frame.empty()
        || R::new(frame.x + ui.cv.ox, frame.y + ui.cv.oy, frame.w, frame.h)
            .inter(&clip)
            .empty()
    {
        return;
    }
    let s = &st.set;
    let t = ui.t;
    let (w, h) = (frame.w, frame.h);
    let mut px = vec![0; w as usize * h as usize];
    let mut layer = Canvas::new(&mut px, w, h);
    let size = s.dock_size.clamp(24, 56).min((frame.w / 5).max(12));
    let pad = s.dock_pad.min(20);
    let cell = size + s.dock_gap.min(24);
    let count = ((frame.w - 24 - 2 * pad + s.dock_gap.min(24)) / cell).clamp(3, 7);
    let long = (count - 1) * cell + size + 2 * pad;
    let p = R::new(
        (frame.w - long) / 2,
        frame.h - size - 2 * pad - 14,
        long,
        size + 2 * pad + 5,
    );
    crate::dock::panel_bg(&mut layer, &t, s, p, s.dock_radius, None);
    let fallback = ["utilities-terminal", "web-browser", "system-file-manager"];
    for i in 0..count {
        let name = st
            .dock_items
            .iter()
            .filter(|it| !it.icon.is_empty())
            .nth(i as usize)
            .map_or(fallback[(i % 3) as usize], |it| it.icon.as_str());
        let x = p.x + pad + size / 2 + i * cell;
        if let Some(img) = ui.ic.app(name, size) {
            app_icon(&mut layer, &img, x, p.y + pad + size, size);
        }
        // Три окна, активное окно и закреплённый значок без открытых окон.
        if s.dock_dots && i < 2 {
            crate::dock::dots(
                &mut layer,
                &t,
                &s.dock_dot_style,
                "bottom",
                s.dock_pad,
                p,
                x,
                if i == 0 { 3 } else { 1 },
                if i == 1 { 1.0 } else { 0.0 },
                false,
                false,
                false,
            );
        }
    }

    let blur = std::mem::take(&mut layer.blur);
    ui.cv.push_clip(frame);
    ui.cv.fill(frame, t.bg);
    if let Some(bg) = bg {
        // Штатные обои растягиваются ×4 ближайшим соседом. Тот же рисунок и фаза во всех плитках.
        let (bw, bh) = ((bg.sharp.w * 4).max(frame.w), (bg.sharp.h * 4).max(frame.h));
        let dest = R::new(frame.right() - bw, frame.bottom() - bh, bw, bh);
        ui.cv.image_scaled(&bg.sharp, dest, 1.0);
        // Композитор не может размыть пиксели внутри окна: мягкий фон рисуем только
        // под теми же областями, которые выделяет штатный рендер дока.
        for r in blur {
            ui.cv.push_clip(R::new(frame.x + r.x, frame.y + r.y, r.w, r.h));
            ui.cv.image_smooth(&bg.blur, dest, 1.0);
            ui.cv.pop_clip();
        }
    }
    ui.cv.image_scaled(&Img { w, h, px }, frame, 1.0);
    ui.cv.pop_clip();
}

/// Пример дока для окна настроек: на гладком фоне со скруглёнными углами
pub(crate) fn stage(ui: &mut Ui, st: &State, r: R) {
    let under = ui.cv.snap(r);
    let bg = (!ui.cv.clip_rect().empty()).then(|| backdrop(ui.t));
    paint(ui, st, r, bg.as_deref());
    ui.cv.unsnap_corners(&under, r, 26);
}

/// Картинка варианта для нового окна: что будет с доком, если выбрать v у настройки key
pub(crate) fn picture(ui: &mut Ui, st: &State, r: R, key: &str, v: &str) {
    let t = ui.t;
    let under = ui.cv.snap(r);
    ui.cv.push_clip(r);
    ui.cv.fill(r, t.surface_hi.alpha(1.0));
    let blob = |ui: &mut Ui, r: R, rad: i32, c: C| {
        ui.cv.pxbox(r, &BoxStyle::new(c, crate::theme::CLEAR).radius(rad));
    };
    let ink = t.red;
    match key {
        "notif_mode" => {
            use crate::notif::Mode;
            let mode = Mode::ALL.into_iter().find(|m| m.id() == v).unwrap_or(Mode::Normal);
            let w = (r.w - 24).min(112);
            let h = match mode {
                Mode::Sender => 30,
                Mode::Normal => 48,
            };
            let c = R::new(r.x + (r.w - w) / 2, r.cy() - h / 2, w, h);
            blob(ui, c, (h / 2).min(14), t.bg.alpha(1.0));
            crate::notifnew::sketch(ui, c, mode, st.set.notif_images, t.text_hi);
        }
        // экран, а на нём док у своего края
        "dock_side" | "dock_hide" => {
            let w = (r.w - 24).min(r.h * 8 / 5).max(24);
            let scr = R::new(r.x + (r.w - w) / 2, r.y + 10, w, r.h - 20);
            blob(ui, scr, 8, t.bg.alpha(1.0));
            let side = if key == "dock_side" { v } else { "bottom" };
            let long = if matches!(side, "left" | "right") { scr.h } else { scr.w } / 2;
            let d = match side {
                "top" => R::new(scr.x + (scr.w - long) / 2, scr.y + 4, long, 5),
                "left" => R::new(scr.x + 4, scr.y + (scr.h - long) / 2, 5, long),
                "right" => R::new(scr.right() - 9, scr.y + (scr.h - long) / 2, 5, long),
                _ => R::new(scr.x + (scr.w - long) / 2, scr.bottom() - 9, long, 5),
            };
            if key == "dock_side" {
                blob(ui, d, 2, ink);
            } else {
                let win = |bottom: i32| R::new(scr.x + 6, scr.y + 6, scr.w - 12, bottom - scr.y - 6);
                match v {
                    // окно не достаёт до дока; дока не видно, пока есть окно; видна одна кромка
                    "never" => {
                        blob(ui, win(d.y - 4), 4, t.dim);
                        blob(ui, d, 2, ink);
                    }
                    "smart" => {
                        let half = R::new(scr.x + 6, scr.y + 6, scr.w / 2 - 8, scr.h - 24);
                        blob(ui, half, 4, t.dim);
                        blob(ui, d, 2, ink);
                    }
                    _ => {
                        blob(ui, win(scr.bottom() - 6), 4, t.dim);
                        blob(ui, R::new(d.x, scr.bottom() - 3, d.w, 2), 1, ink);
                    }
                }
            }
        }
        // экран с панелью задач: где программы, какой поиск, пуск и карточка окна
        "task_align" | "task_search" | "task_start" | "task_view" | "task_thumb" => {
            let w = (r.w - 24).min(r.h * 8 / 5).max(24);
            let scr = R::new(r.x + (r.w - w) / 2, r.y + 10, w, r.h - 20);
            blob(ui, scr, 8, t.bg.alpha(1.0));
            let bar = R::new(scr.x, scr.bottom() - 11, scr.w, 11);
            ui.cv.push_clip(bar);
            blob(ui, scr, 8, t.dim);
            ui.cv.pop_clip();
            let apps = |ui: &mut Ui, x: i32, c: C| {
                for i in 0..3 {
                    blob(ui, R::new(x + i * 9, bar.y + 3, 6, 6), 2, c);
                }
            };
            let left = scr.x + 6;
            match key {
                "task_align" => apps(ui, if v == "center" { scr.x + (scr.w - 24) / 2 } else { left }, ink),
                "task_search" => {
                    let w = match v {
                        "field" => scr.w / 3,
                        "icon" => 6,
                        _ => 0,
                    };
                    if w > 0 {
                        blob(ui, R::new(left, bar.y + 3, w, 6), 3, ink);
                    }
                    apps(ui, left + if w > 0 { w + 6 } else { 0 }, t.text_faint);
                }
                "task_thumb" => {
                    let w = scr.w * match v { "small" => 24, "medium" => 36, _ => 50 } / 100;
                    let h = w * 5 / 8;
                    apps(ui, scr.x + (scr.w - 24) / 2, t.text_faint);
                    blob(ui, R::new(scr.x + (scr.w - w) / 2, bar.y - 3 - h, w, h), 3, ink);
                }
                _ => {
                    let part = if key == "task_view" { 60 } else { crate::launcher::start_part(v) };
                    let grid = v == "grid" || v == "same" && crate::launcher::view(st).grid;
                    let h = (scr.h * part / 100).min(bar.y - scr.y - 4);
                    let p = R::new(scr.x + 3, bar.y - 2 - h, scr.w * if key == "task_view" { 45 } else { 30 } / 100, h);
                    blob(ui, p, 4, if key == "task_view" { t.dim } else { ink });
                    if key == "task_view" {
                        let (n, cw) = if grid { (3, (p.w - 8) / 3) } else { (1, p.w - 8) };
                        for y in 0..(p.h - 4) / 7 {
                            for i in 0..n {
                                blob(ui, R::new(p.x + 4 + i * cw + i, p.y + 4 + y * 7, if grid { 5 } else { cw }, if grid { 5 } else { 4 }), 2, ink);
                            }
                        }
                    }
                }
            }
        }
        // экран, а в углу его — веер
        "shelf_corner" => {
            let w = (r.w - 24).min(r.h * 8 / 5).max(24);
            let scr = R::new(r.x + (r.w - w) / 2, r.y + 10, w, r.h - 20);
            blob(ui, scr, 8, t.bg.alpha(1.0));
            let c = crate::cardfan::Corner::of(v);
            let (cx, cy) = (if c.right { scr.right() } else { scr.x } as f32, if c.bottom { scr.bottom() } else { scr.y } as f32);
            ui.cv.push_clip(scr);
            for th in [14.0f32, 45.0, 76.0] {
                let (s, co) = th.to_radians().sin_cos();
                let (x, y) = (cx + if c.right { -co } else { co } * 18.0, cy + if c.bottom { -s } else { s } * 18.0);
                let card = crate::gfx::Tilt::new(x, y, 13.0, 18.0, 4.0, c.rot(th));
                ui.cv.tilt(&card, crate::gfx::TiltFill::Color(ink), 1.0, None);
                ui.cv.tilt_ring(&card, 1.2, t.bg.alpha(1.0), 0.0);
            }
            ui.cv.pop_clip();
        }
        // верх экрана и бар на нём: во всю ширину, плашкой, частями, островком
        "bar_shape" => {
            let w = (r.w - 24).min(r.h * 8 / 5).max(24);
            let scr = R::new(r.x + (r.w - w) / 2, r.y + 10, w, r.h - 20);
            blob(ui, scr, 8, t.bg.alpha(1.0));
            let bar = |x: i32, w: i32| R::new(scr.x + x, scr.y + 5, w, 7);
            match v {
                "strip" => {
                    ui.cv.push_clip(R::new(scr.x, scr.y, scr.w, 9));
                    blob(ui, scr, 8, ink);
                    ui.cv.pop_clip();
                }
                "float" => blob(ui, bar(5, scr.w - 10), 3, ink),
                "split" => {
                    let k = scr.w / 5;
                    for (x, w) in [(5, k), ((scr.w - k) / 2, k), (scr.w - 5 - k, k)] {
                        blob(ui, bar(x, w), 3, ink);
                    }
                }
                _ => blob(ui, R::new(scr.x + scr.w / 3, scr.y + 4, scr.w / 3, 12), 6, ink),
            }
        }
        // правый нижний угол панели, крупно
        "dock_shape" => {
            let rad = corner(v);
            let q = R::new(r.x - 60, r.y - 60, r.w * 2 / 3 + 60, r.h * 2 / 3 + 60);
            blob(ui, q, rad, ink.fade(0.8));
            blob(ui, R::new(q.x, q.y, q.w - 2, q.h - 2), (rad - 2).max(0), t.bg.alpha(1.0));
        }
        // значок с меткой — настоящие, как в доке
        "dock_mark" => {
            let name = st.dock_items.iter().find(|i| !i.icon.is_empty());
            let name = name.map_or("utilities-terminal", |i| i.icon.as_str());
            let side = (r.h - 34).clamp(20, 44);
            let mid = r.w / 2;
            let mut px = vec![0; (r.w * r.h) as usize];
            let mut layer = Canvas::new(&mut px, r.w, r.h);
            let foot = r.h - 8;
            if let Some(img) = ui.ic.app(name, side) {
                app_icon(&mut layer, &img, mid, foot - 12, side);
            }
            if v != "none" {
                let p = R::new(0, 0, r.w, foot);
                crate::dock::dots(&mut layer, &t, v, "bottom", 8, p, mid, 3, 0.0, false, false, false);
            }
            ui.cv.image(&Img { w: r.w, h: r.h, px }, r.x, r.y, 1.0);
        }
        // панель на фоне: просвечивает, сплошная или её нет
        "dock_bg" => {
            let bg = backdrop(t);
            ui.cv.image_smooth(&bg.blur, R::new(r.right() - r.w * 2, r.bottom() - r.h * 2, r.w * 2, r.h * 2), 1.0);
            for (x, w) in [(0, r.w / 3), (r.w / 2, r.w / 5)] {
                blob(ui, R::new(r.x + x, r.y + r.h / 3, w, r.h), 10, t.dim);
            }
            let p = R::new(r.x + 14, r.y + (r.h - 30) / 2, r.w - 28, 30);
            match v {
                "glass" => blob(ui, p, 12, t.bg.alpha(0.55)),
                "solid" => blob(ui, p, 12, t.bg.alpha(1.0)),
                _ => {}
            }
            for i in 0..3 {
                blob(ui, R::new(p.x + p.w / 2 - 32 + i * 24, p.y + 7, 16, 16), 8, ink);
            }
        }
        // значок программы в этом стиле
        "icon_style" => {
            let name = st.dock_items.iter().find(|i| !i.icon.is_empty());
            let name = name.map_or("firefox", |i| i.icon.as_str());
            let side = (r.h - 24).min(r.w - 16).clamp(16, 56);
            if let Some(img) = ui.ic.app_in(name, side, v) {
                ui.cv.image(&img, r.x + (r.w - img.w) / 2, r.y + (r.h - img.h) / 2, 1.0);
            }
        }
        "dock_label_style" => {
            let name = st.dock_items.iter().map(|i| i.name.as_str()).find(|n| (3..=9).contains(&n.chars().count()));
            let name = name.unwrap_or("Firefox").to_string();
            let w = ui.f.width(PX, &name) + 22;
            let l = R::new(r.x + (r.w - w) / 2, r.y + (r.h - 24) / 2, w, 24);
            crate::dock::label_in(ui, v, l, &name, 1.0);
        }
        _ => {}
    }
    ui.cv.pop_clip();
    ui.cv.unsnap_corners(&under, r, 16);
}
