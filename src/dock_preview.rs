// Настройки дока: одинаковые вырезки на штатном пиксельном фоне и общий образец.
use crate::app::State;
use crate::font::PX;
use crate::gfx::{BoxStyle, Canvas, Img, C, R};
use crate::settings::title;
use crate::theme::Theme;
use crate::ui::{Act, Cur, Ui};
use std::cell::RefCell;
use std::rc::Rc;

const CORNERS: [(&str, &str); 4] = [
    ("pixel", "фаска"),
    ("steps", "ступени"),
    ("round", "гладкие"),
    ("straight", "прямые"),
];
const MARKS: [(Option<&str>, &str); 4] = [
    (Some("line"), "полоска"),
    (Some("dot"), "точка"),
    (Some("squares"), "квадратики"),
    (None, "без метки"),
];

/// У прямых углов уже есть представление в конфиге: гладкая форма с радиусом 0.
pub(crate) fn corner(key: &'static str, radius: i32) -> (&'static str, i32) {
    match key {
        "straight" => ("round", 0),
        // плитки нового окна: гладкие углы готовых размеров
        "soft" => ("round", 6),
        "smooth" => ("round", 12),
        "capsule" => ("round", 24),
        "round" | "steps" if radius == 0 => (key, 8),
        _ => (key, radius),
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

#[derive(Clone, Copy)]
enum Sample {
    Corner(&'static str),
    Mark(Option<&'static str>),
    Dock,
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

fn paint(ui: &mut Ui, st: &State, frame: R, which: Sample, bg: Option<&Backdrop>) {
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
    // Кадр угла увеличиваем целыми пикселями, а док и метки показываем в обычном масштабе.
    let zoom = if matches!(which, Sample::Corner(_)) {
        2
    } else {
        1
    };
    let (w, h) = ((frame.w + zoom - 1) / zoom, (frame.h + zoom - 1) / zoom);
    let mut px = vec![0; w as usize * h as usize];
    let mut layer = Canvas::new(&mut px, w, h);
    match which {
        Sample::Corner(shape) => {
            let (shape, rad) = corner(shape, s.dock_radius);
            let rad = (rad + 1) / 2;
            // Верхний и левый края панели уходят за вырезку: сравнивается только правый нижний угол.
            let p = R::new(-16, -24, w * 3 / 4 + 16, h * 2 / 3 + 24);
            // Контур только для сравнения формы. В общем образце рамка строго по настройке.
            crate::dock::panel_bg(&mut layer, &t, s, p, shape, rad, Some(t.red.fade(0.75)));
        }
        Sample::Mark(mark) => {
            let sample = st
                .dock_items
                .iter()
                .find(|it| !it.icon.is_empty())
                .map_or("utilities-terminal", |it| it.icon.as_str());
            let p = R::new(-12, -16, frame.w + 24, frame.h + 4);
            crate::dock::panel_bg(&mut layer, &t, s, p, &s.dock_shape, s.dock_radius, None);
            let mid = frame.w / 2;
            let edge = (s.dock_pad / 2 - 2).max(2);
            // значок целиком: от низа панели до верха кадра
            let icon = (frame.h - edge - 30).clamp(24, 64);
            if let Some(img) = ui.ic.app(sample, icon) {
                app_icon(
                    &mut layer,
                    &img,
                    mid,
                    p.bottom() - edge - 10,
                    icon,
                );
            }
            if let Some(style) = mark {
                // Три окна, но ни одно не в фокусе: квадраты не перетекают в черту.
                crate::dock::dots(
                    &mut layer, &t, style, "bottom", s.dock_pad, p, mid, 3, 0.0, false, false,
                    false,
                );
            }
        }
        Sample::Dock => {
            let size = s.dock_size.clamp(24, 56).min((frame.w / 5).max(12));
            let pad = s.dock_pad.min(20);
            let cell = size + s.dock_gap.min(24);
            let count = ((frame.w - 24 - 2 * pad + s.dock_gap.min(24)) / cell).clamp(3, 7);
            let w = (count - 1) * cell + size + 2 * pad;
            let p = R::new(
                (frame.w - w) / 2,
                frame.h - size - 2 * pad - 14,
                w,
                size + 2 * pad + 5,
            );
            crate::dock::panel_bg(&mut layer, &t, s, p, &s.dock_shape, s.dock_radius, None);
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
            ui.cv.push_clip(R::new(
                frame.x + r.x * zoom,
                frame.y + r.y * zoom,
                r.w * zoom,
                r.h * zoom,
            ));
            ui.cv.image_smooth(&bg.blur, dest, 1.0);
            ui.cv.pop_clip();
        }
    }
    ui.cv.image_scaled(&Img { w, h, px }, frame, 1.0);
    ui.cv.pop_clip();
}

fn tile(ui: &mut Ui, r: R, label: &str, active: bool, action: Act) {
    let t = ui.t;
    let hot = ui.hover(r);
    ui.cv.outline(
        R::new(r.x, r.y, r.w, r.h - 18),
        if active || hot { t.red } else { t.border },
        1,
    );
    ui.text_center(
        PX,
        R::new(r.x, r.bottom() - 17, r.w, 17),
        label,
        if active { t.text_hi } else { t.text_dim },
    );
    ui.zone(r, action, Cur::Pointer);
}

/// образец для плитки выбора: (ключ настройки, значение)
fn sample(ui: &mut Ui, r: R, key: &str, v: &str, bg: Option<&Backdrop>) {
    let t = ui.t;
    ui.cv.push_clip(r);
    ui.cv.fill(r, t.bg);
    if let Some(bg) = bg {
        let (bw, bh) = ((bg.sharp.w * 4).max(r.w), (bg.sharp.h * 4).max(r.h));
        ui.cv
            .image_scaled(&bg.sharp, R::new(r.right() - bw, r.bottom() - bh, bw, bh), 1.0);
    }
    let dock_c = t.red.fade(0.7);
    match key {
        // маленький экран и док у нужного края
        "dock_side" | "dock_hide" => {
            let scr = r.inset(8);
            ui.cv.outline(scr, t.border, 1);
            let side = if key == "dock_side" { v } else { "bottom" };
            let (l, th) = ((scr.w.min(scr.h) * 3 / 5).max(8), 4);
            let d = match side {
                "top" => R::new(scr.x + (scr.w - l) / 2, scr.y + 3, l, th),
                "left" => R::new(scr.x + 3, scr.y + (scr.h - l) / 2, th, l),
                "right" => R::new(scr.right() - 3 - th, scr.y + (scr.h - l) / 2, th, l),
                _ => R::new(scr.x + (scr.w - l) / 2, scr.bottom() - 3 - th, l, th),
            };
            if key == "dock_hide" {
                // окно: «никогда» — окно над доком, «умно» — пустой стол, «всегда» — док спрятан
                let win = R::new(scr.x + 6, scr.y + 5, scr.w - 12, scr.h - 16);
                match v {
                    "never" => {
                        ui.cv.fill(R::new(win.x, win.y, win.w, d.y - win.y - 3), t.surface);
                        ui.cv.fill(d, dock_c);
                    }
                    "always" => {
                        ui.cv.fill(win, t.surface);
                        ui.cv.fill(R::new(d.x, scr.bottom() - 2, d.w, 1), dock_c);
                    }
                    _ => ui.cv.fill(d, dock_c),
                }
            } else {
                ui.cv.fill(d, dock_c);
            }
        }
        // бар: маленький экран, полоса у верхнего или нижнего края; у автоскрытия — окно
        "bar_pos" | "bar_hide" => {
            let scr = r.inset(8);
            ui.cv.outline(scr, t.border, 1);
            let low = if key == "bar_pos" { v == "bottom" } else { false };
            let bar = |y: i32| R::new(scr.x + 2, y, scr.w - 4, 3);
            let top_bar = bar(scr.y + 2);
            let bot_bar = bar(scr.bottom() - 5);
            if key == "bar_pos" {
                let side = |x: i32| R::new(x, scr.y + 2, 3, scr.h - 4);
                let bar = match v {
                    "left" => side(scr.x + 2),
                    "right" => side(scr.right() - 5),
                    _ if low => bot_bar,
                    _ => top_bar,
                };
                ui.cv.fill(bar, dock_c);
            } else {
                let win = R::new(scr.x + 6, scr.y + 8, scr.w - 12, scr.h - 12);
                match v {
                    "never" => {
                        ui.cv.fill(top_bar, dock_c);
                        ui.cv.fill(win, t.surface);
                    }
                    "always" => {
                        ui.cv.fill(R::new(win.x, scr.y + 3, win.w, win.bottom() - scr.y - 3), t.surface);
                        ui.cv.fill(R::new(top_bar.x, scr.y + 1, top_bar.w, 1), dock_c);
                    }
                    _ => ui.cv.fill(top_bar, dock_c),
                }
            }
        }
        // середина бара: где встают её модули (часы — светлый квадрат, прочее — тусклые)
        "bar_center_align" => {
            let bar = R::new(r.x + 8, r.y + (r.h - 10) / 2, r.w - 16, 10);
            ui.cv.fill(bar, t.panel);
            ui.cv.outline(bar, t.border, 1);
            let cell = |ui: &mut Ui, x: i32, c| ui.cv.fill(R::new(x, bar.y + 3, 4, 4), c);
            // начало
            cell(ui, bar.x + 3, t.text_faint);
            cell(ui, bar.x + 9, t.text_faint);
            let mid = bar.x + bar.w / 2;
            let (clock, extra) = match v {
                "clock" => (mid - 2, mid + 4),
                _ => (mid - 5, mid + 1),
            };
            cell(ui, clock, dock_c);
            cell(ui, extra, t.text_dim);
            // середина экрана — пунктир
            for y in (r.y + 4..r.bottom() - 4).step_by(3) {
                ui.cv.fill(R::new(mid, y, 1, 1), t.border);
            }
        }
        // фон панели: стекло, сплошной, без фона; на нём три значка
        "dock_bg" => {
            let p = R::new(r.x + 10, r.bottom() - 26, r.w - 20, 18);
            match v {
                "glass" => {
                    if let Some(bg) = bg {
                        ui.cv.push_clip(p);
                        let (bw, bh) = ((bg.blur.w * 4).max(r.w), (bg.blur.h * 4).max(r.h));
                        ui.cv.image_smooth(
                            &bg.blur,
                            R::new(r.right() - bw, r.bottom() - bh, bw, bh),
                            1.0,
                        );
                        ui.cv.pop_clip();
                    }
                    ui.cv.fill(p, t.panel.alpha(0.45));
                    ui.cv.outline(p, t.border, 1);
                }
                "solid" => {
                    ui.cv.fill(p, t.panel);
                    ui.cv.outline(p, t.border, 1);
                }
                _ => {}
            }
            let n = 3;
            let s = 10;
            let gap = (p.w - n * s) / (n + 1);
            for i in 0..n {
                ui.cv
                    .fill(R::new(p.x + gap + i * (s + gap), p.y + 4, s, s), t.text_dim);
            }
        }
        // подпись над значком
        "dock_label_style" => {
            let w = 52.min(r.w - 8);
            let lr = R::new(r.x + (r.w - w) / 2, r.y + (r.h - 22) / 2, w, 22);
            crate::dock::label_in(ui, v, lr, "kitty", 1.0);
        }
        _ => {}
    }
    ui.cv.pop_clip();
}

/// ряд плиток выбора: подпись группы сверху, плитки с образцом и названием; низ ряда
pub(crate) fn pick_row(
    ui: &mut Ui,
    r: R,
    caption: &str,
    key: &'static str,
    cur: &str,
    items: &[(&'static str, &'static str)],
) -> i32 {
    let t = ui.t;
    ui.text_in(PX, R::new(r.x, r.y, r.w, 16), caption, t.text_dim);
    let y = r.y + 20;
    let gap = 6;
    let n = items.len() as i32;
    let w = (r.w - (n - 1) * gap).max(0);
    let bg = (!ui.cv.clip_rect().empty()).then(|| backdrop(ui.t));
    for (i, (v, label)) in items.iter().enumerate() {
        let i = i as i32;
        let x = r.x + i * w / n + i * gap;
        let tw = (i + 1) * w / n - i * w / n;
        let tr = R::new(x, y, tw, r.h + 18);
        sample(ui, R::new(x, y, tw, r.h).inset(1), key, v, bg.as_deref());
        tile(ui, tr, label, cur == *v, Act::SPick(key, v));
    }
    y + r.h + 18
}

pub(crate) fn draw(ui: &mut Ui, st: &State, b: R) -> i32 {
    let s = &st.set;
    let mut y = b.y + 4;
    let gap = 8;
    let w = (b.w - 3 * gap).max(0);
    let h = 88;
    let slot = |i: i32, y| {
        let x = i * w / 4;
        R::new(b.x + x + i * gap, y, (i + 1) * w / 4 - x, h + 18)
    };
    let bg = (!ui.cv.clip_rect().empty()).then(|| backdrop(ui.t));
    let active_corner = if s.dock_shape == "round" && s.dock_radius == 0 {
        "straight"
    } else {
        &s.dock_shape
    };
    y = title(ui, b.x, y - 4, b.w, "углы");
    for (i, (key, label)) in CORNERS.into_iter().enumerate() {
        let r = slot(i as i32, y);
        paint(
            ui,
            st,
            R::new(r.x, r.y, r.w, h).inset(1),
            Sample::Corner(key),
            bg.as_deref(),
        );
        tile(ui, r, label, active_corner == key, Act::SDockShape(key));
    }
    y = title(ui, b.x, y + h + 27, b.w, "метки под окнами");
    let active_mark = s.dock_dots.then_some(s.dock_dot_style.as_str());
    for (i, (key, label)) in MARKS.into_iter().enumerate() {
        let r = slot(i as i32, y);
        paint(
            ui,
            st,
            R::new(r.x, r.y, r.w, h).inset(1),
            Sample::Mark(key),
            bg.as_deref(),
        );
        tile(ui, r, label, active_mark == key, Act::SDockMark(key));
    }
    y = title(ui, b.x, y + h + 27, b.w, "предпросмотр");
    let frame = R::new(b.x, y, b.w, 102);
    paint(ui, st, frame.inset(1), Sample::Dock, bg.as_deref());
    ui.cv.outline(frame, ui.t.border, 1);
    frame.bottom()
}

/// Пример дока для нового окна: тот же, что в прежнем, на гладком фоне со скруглёнными углами
pub(crate) fn stage(ui: &mut Ui, st: &State, r: R) {
    let under = ui.cv.snap(r);
    let bg = (!ui.cv.clip_rect().empty()).then(|| backdrop(ui.t));
    paint(ui, st, r, Sample::Dock, bg.as_deref());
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
                Mode::Minimal => 20,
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
            let (_, rad) = corner(match v {
                "straight" => "straight",
                "soft" => "soft",
                "capsule" => "capsule",
                _ => "smooth",
            }, 0);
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

#[cfg(test)]
mod tests {
    use super::corner;

    #[test]
    fn corner_tiles_use_compatible_settings() {
        assert_eq!(corner("straight", 18), ("round", 0));
        assert_eq!(corner("round", 0), ("round", 8));
        assert_eq!(corner("steps", 0), ("steps", 8));
        assert_eq!(corner("steps", 20), ("steps", 20));
        assert_eq!(corner("pixel", 15), ("pixel", 15));
    }
}
