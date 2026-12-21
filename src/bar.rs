// Бар: тёмная матовая панель у верхнего или нижнего края (bar_pos), тонкая линия со стороны стола.
// Модули и их порядок — в настройках (bar_left / bar_center / bar_right).

use crate::app::{App, SKind, State, BAR_H};
use crate::clock::{local_now, RU_DAY};
use crate::config::Settings;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, RoundBox, C, R};
use crate::icons;
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Tone, Ui};

const H: i32 = BAR_H;

/// тень плашки бара (плавает или уже экрана), px
pub const SHADE: i32 = 3;

/// где бар на мониторе шириной ow: (отступ от своего края, отступ по бокам, высота поверхности).
/// Якорь — свой край (верх или низ, bar_pos) и оба бока, ширина — отступами по бокам: так бар остаётся первым у niri и не
/// сужается чужими исключёнными зонами. Полоса во всю ширину — вплотную к краю, как раньше;
/// плашка (плавает или уже экрана) — с тенью, поверхность выше на её размер
pub fn geo(s: &Settings, ow: i32) -> (i32, i32, i32) {
    // островок: поверхность посередине, шире самого широкого события; плашка внутри по содержимому
    if crate::island::on(s) {
        let m = if s.island_hang {
            0
        } else {
            s.num("bar_margin")
        };
        let w = crate::island::MAX_W.min(ow);
        return (m, (ow - w) / 2, H + SHADE);
    }
    let m = if s.bar_float { s.num("bar_margin") } else { 0 };
    let pc = s.num("bar_width_pc");
    if strip(s) {
        return (0, 0, H);
    }
    let side = if pc >= 100 {
        m
    } else {
        // ширина плашки — доля монитора, не уже 240 px и не шире места между отступами
        // (на узком мониторе с большим отступом нижняя граница уступает верхней)
        let hi = (ow - 2 * m).max(1);
        let w = (ow * pc / 100).clamp(240.min(hi), hi);
        ((ow - w - SHADE) / 2).max(m)
    };
    // прижатый к нижнему краю: тень ушла бы вниз и оставила щель под баром — без неё
    (m, side, if low(s) && !s.bar_float { H } else { H + SHADE })
}

#[cfg(test)]
mod tests {
    #[test]
    fn shapes() {
        let mut s = crate::config::Settings::default();
        assert_eq!(super::geo(&s, 1920), (0, 0, super::H));
        s.bar_float = true;
        assert_eq!(super::geo(&s, 1920), (6, 6, super::H + super::SHADE));
        s.bar_width_pc = 60;
        let (top, side, _) = super::geo(&s, 1920);
        // 60 % монитора; поля по бокам одинаковые, поэтому ±1 px
        assert_eq!(top, 6);
        assert!((1920 - 2 * side - super::SHADE - 1152).abs() <= 1);
        // узкий монитор и большой отступ — без паники, плашка в пределах экрана
        s.bar_margin = 32;
        s.bar_width_pc = 30;
        for ow in [0, 1, 100, 250, 300] {
            assert!(super::geo(&s, ow).1 >= 0);
        }
        for ow in [640, 1280, 3840] {
            let (_, side, _) = super::geo(&s, ow);
            assert!(side >= 32 && 2 * side + 240 <= ow, "{ow}");
        }
    }
}

/// бар у нижнего края экрана
pub fn low(s: &Settings) -> bool {
    if crate::island::on(s) {
        crate::island::edge(s) == crate::island::Edge::Bottom
    } else {
        s.bar_pos == "bottom"
    }
}

/// бар — полоса во всю ширину вплотную к краю (не плашка)
pub fn strip(s: &Settings) -> bool {
    !crate::island::on(s) && !s.bar_float && s.num("bar_width_pc") >= 100
}

/// «раздельный»: левая, средняя и правая части — отдельные плашки (островку не нужен)
pub fn split(s: &Settings) -> bool {
    s.bar_split && !crate::island::on(s)
}

/// плашка одной части раздельного бара: у края экрана — вплотную и без тени, иначе как плашка
fn plate(ui: &mut Ui, set: &Settings, r: R) {
    let t = ui.t;
    let flush = strip(set) || (low(set) && !set.bar_float);
    let shadow = if flush { 0 } else { SHADE };
    let rad = set.num("bar_radius");
    if rad > 0 {
        let (top, bot) = (set.bar_float || low(set), set.bar_float || !low(set));
        ui.cv.round_box(
            r,
            &RoundBox {
                cell: 2,
                rad,
                corners: [top, top, bot, bot],
                fill: t.glass_panel(),
                outline: t.border,
                shadow,
            },
        );
    } else {
        ui.cv
            .pxbox(r, &BoxStyle::new(t.glass_panel(), t.border).shadow(shadow));
    }
}

/// бар; у островка — где ловить мышь (вне плашки клики идут насквозь)
pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) -> Option<R> {
    let t = ui.t;
    let set = &st.set;
    if crate::island::on(set) {
        return Some(crate::island::draw_bar(ui, st, out, w, h));
    }
    let split = split(set);
    let w = if split {
        // «раздельный»: фон у каждой части свой — рисуется ниже, когда известны их ширины
        w - if strip(set) || (low(set) && !set.bar_float) {
            0
        } else {
            SHADE
        }
    } else if strip(set) {
        ui.cv.blur_rect(R::new(0, 0, w, H), 0);
        ui.cv.fill(R::new(0, 0, w, H), t.glass_panel());
        // линия — со стороны стола: снизу у верхнего бара, сверху у нижнего
        ui.cv
            .fill(R::new(0, if low(set) { 0 } else { H - 1 }, w, 1), t.border);
        w
    } else {
        // плашка: рамка со всех сторон, фаска на углах, жёсткая тень (место под неё — справа и снизу);
        // прижатая к нижнему краю — без тени, вплотную к краю
        let flush = low(set) && !set.bar_float;
        let pw = w - if flush { 0 } else { SHADE };
        let shadow = if flush { 0 } else { SHADE };
        let rad = set.num("bar_radius");
        if rad > 0 {
            // ступеньками по 2 px — сетка шрифта и значков; у края экрана углы прямые
            let (top, bot) = (set.bar_float || low(set), set.bar_float || !low(set));
            ui.cv.round_box(
                R::new(0, 0, pw, H),
                &RoundBox {
                    cell: 2,
                    rad,
                    corners: [top, top, bot, bot],
                    fill: t.glass_panel(),
                    outline: t.border,
                    shadow,
                },
            );
        } else {
            ui.cv.pxbox(
                R::new(0, 0, pw, H),
                &BoxStyle::new(t.glass_panel(), t.border).shadow(shadow),
            );
        }
        pw
    };

    // весь бар: ПКМ — панель управления; модули ложатся сверху своими зонами
    if !split {
        ui.zone(R::new(0, 0, w, H), Act::BarBg, Cur::Default);
    }
    // наведение — по одной горизонтали: курсор у самого края экрана (или на тени) подсвечивает
    // модуль так же, как посередине; зоны растянуты на всю высоту в конце
    if let Some((px, _)) = ui.ptr {
        ui.ptr = Some((px, ((H - 1) / 2) as f64));
    }
    // середина строк 1..H-1 (линия сверху: плашка, нижняя полоса), а модули рисуют от (H-1)/2 —
    // как у верхней полосы, где линия снизу. Сдвиг холста на 1 px; зоны всё равно во всю высоту
    ui.cv.oy = if split || !strip(set) || low(set) {
        1
    } else {
        0
    };
    let mid = set.num("bar_mid");
    let (mut pad_l, mut pad_r) = (set.num("bar_pad_l"), set.num("bar_pad_r"));
    if split {
        // поля внутри раздельных плашек: при нуле кнопка (и тень активного стола) выходила за рамку
        pad_l = pad_l.max(6);
        pad_r = pad_r.max(6);
    }
    // окна стола (#28) — модуль как все, в любой группе: своя ширина по числу окон, а когда места
    // не хватает, сжимается он один (кнопки уже, заголовки короче). Достаётся первой группе с ним
    let has = |l: &[String]| l.iter().any(|m| m == "tasks");
    let at = if has(&set.bar_left) {
        0
    } else if has(&set.bar_center) {
        1
    } else if has(&set.bar_right) {
        2
    } else {
        3
    };
    let recording = st.record_bar_label();
    let rec = recording
        .as_deref()
        .map_or(0, |label| crate::record::bar_button_width(ui, label));
    let rec_gap = |have| if rec > 0 && have { set.num("bar_gap") } else { 0 };
    let nat = tasks_width(st, out, i32::MAX);
    let tw = |g: usize, full: i32| if g == at { full } else { 0 };
    let mut grow = |full: i32| {
        let lw = row(
            ui,
            st,
            out,
            &mut set.bar_left.iter(),
            0,
            1,
            false,
            tw(0, full),
        );
        let cw = row(
            ui,
            st,
            out,
            &mut set.bar_center.iter(),
            0,
            1,
            false,
            tw(1, full),
        );
        let rw = row(
            ui,
            st,
            out,
            &mut set.bar_right.iter(),
            0,
            1,
            false,
            tw(2, full),
        );
        let rw = rw + rec + rec_gap(rw > 0);
        let mids = mid * ((lw > 0 && (cw > 0 || rw > 0)) as i32 + (cw > 0 && rw > 0) as i32);
        lw + cw + rw + mids
    };
    let over = if at < 3 && nat > 0 {
        grow(nat) - (w - pad_l - pad_r)
    } else {
        0
    };
    let tw_now = if over > 0 {
        tasks_width(st, out, nat - over)
    } else {
        nat
    };
    let left_end = row(
        ui,
        st,
        out,
        &mut set.bar_left.iter(),
        pad_l,
        1,
        false,
        tw(0, tw_now),
    );
    let right_modules = row(
        ui,
        st,
        out,
        &mut set.bar_right.iter().rev(),
        w - pad_r,
        -1,
        false,
        tw(2, tw_now),
    );

    // Остановка доступна даже когда правые модули заняли больше ширины бара.
    let rec_x = (w - pad_r - rec).max(0);
    let right_edge = if rec == 0 {
        w - pad_r
    } else {
        rec_x - rec_gap(right_modules < w - pad_r)
    };
    let right_start = right_modules - (w - pad_r - right_edge);
    // середина: между левыми и правыми модулями
    let x0 = if left_end > pad_l {
        left_end + mid
    } else {
        left_end
    };
    let x1 = if right_start < w - pad_r {
        right_start - mid
    } else {
        right_start
    };
    let ctw = tw(1, tw_now);
    let gw = row(ui, st, out, &mut set.bar_center.iter(), 0, 1, false, ctw);
    // по центру бара, как часы в большинстве шеллов; длинная левая группа (трек в «музыке»)
    // сдвигает середину ровно настолько, чтобы не наехать
    let clock_at = set.bar_center.iter().position(|m| m == "clock");
    let cx = match (set.bar_center_align.as_str(), clock_at) {
        // часы ровно по центру бара, модули до них — левее, после — правее
        ("clock", Some(ci)) => {
            let upto = row(ui, st, out, &mut set.bar_center[..=ci].iter(), 0, 1, false, ctw);
            let clock_w = row(ui, st, out, &mut set.bar_center[ci..=ci].iter(), 0, 1, false, ctw);
            let before = upto - clock_w;
            (w / 2 - clock_w / 2 - before).clamp(x0, (x1 - gw).max(x0))
        }
        _ => (w / 2 - gw / 2).clamp(x0, (x1 - gw).max(x0)),
    };
    if split {
        // плашки частей; пустая часть — без плашки. Поля внутри — как у краёв бара
        let pc = (pad_l + pad_r) / 2;
        let mut parts = vec![];
        if left_end > pad_l {
            parts.push(R::new(0, 0, left_end + pad_l, H));
        }
        if gw > 0 {
            let l = (cx - pc).max(if left_end > pad_l { left_end + pad_l + 2 } else { 0 });
            let r = (cx + gw + pc).min(if right_start < w - pad_r {
                right_start - pad_r - 2
            } else {
                w
            });
            parts.push(R::new(l, 0, (r - l).max(0), H));
        }
        if right_start < w - pad_r {
            let l = right_start - pad_r;
            parts.push(R::new(l, 0, w - l, H));
        }
        let oy = ui.cv.oy;
        ui.cv.oy = 0;
        for p in parts {
            plate(ui, set, p);
            ui.zone(p, Act::BarBg, Cur::Default);
        }
        ui.cv.oy = oy;
    }
    row(
        ui,
        st,
        out,
        &mut set.bar_left.iter(),
        pad_l,
        1,
        true,
        tw(0, tw_now),
    );
    row(
        ui,
        st,
        out,
        &mut set.bar_right.iter().rev(),
        right_edge,
        -1,
        true,
        tw(2, tw_now),
    );
    if let Some(label) = recording {
        crate::record::stop_button(ui, R::new(rec_x, 0, rec.min(w - rec_x), H - 1), &label);
    }
    ui.cv.push_clip(R::new(x0, 0, (x1 - x0).max(0), H));
    row(ui, st, out, &mut set.bar_center.iter(), cx, 1, true, ctw);
    ui.cv.pop_clip();
    // модули ловят мышь на всю высоту бара — и у самого края экрана, и на нижней линии;
    // рисуются они как раньше, растягиваются только зоны
    for z in ui.zones.iter_mut().filter(|z| z.act != Act::BarBg) {
        z.r = R::new(z.r.x, 0, z.r.w, H + SHADE);
    }
    ui.cv.oy = 0;
    None
}

/// ряд модулей от x0 в сторону dir (1 — вправо, -1 — влево). Разделитель — только между двумя
/// видимыми модулями: без пар и висячих по краям. Возвращает внешний край последнего модуля (x0,
/// если модулей нет); draw = false — только меряет; tw — ширина окон стола в этом ряду (0 — их нет)
pub(crate) fn row(
    ui: &mut Ui,
    st: &State,
    out: &str,
    list: &mut dyn Iterator<Item = &String>,
    x0: i32,
    dir: i32,
    draw: bool,
    tw: i32,
) -> i32 {
    let (gap, sw) = (st.set.num("bar_gap"), st.set.num("bar_sep_w"));
    let mut x = x0;
    let (mut pending, mut any) = (false, false);
    for m in list {
        if st.set.bar_module_hidden(m) {
            continue;
        }
        if m == "sep" {
            pending = any;
            continue;
        }
        let mw = if m == "tasks" {
            tw
        } else {
            module(ui, st, out, m, 0, true)
        };
        if mw == 0 {
            continue;
        }
        if any {
            x += dir * gap;
        }
        if pending {
            if draw {
                sep(ui, st, if dir > 0 { x } else { x - sw }, sw);
            }
            x += dir * (sw + gap);
            pending = false;
        }
        if draw {
            let mx = if dir > 0 { x } else { x - mw };
            if m == "tasks" {
                tasks(ui, st, out, R::new(mx, 0, mw, H - 1));
            } else {
                module(ui, st, out, m, mx, false);
            }
        }
        x += dir * mw;
        any = true;
    }
    x
}

/// разделитель шириной w от x: точки, черта, клетки или просто место
fn sep(ui: &mut Ui, st: &State, x: i32, w: i32) {
    let t = ui.t;
    let c = match st.set.bar_sep_color.as_str() {
        "accent" => t.red,
        "dim" => t.text_faint,
        _ => t.border,
    };
    let cx = x + w / 2 - 1;
    match st.set.bar_sep.as_str() {
        "line" => ui.cv.fill(R::new(cx, 7, 1, H - 14), c),
        "blocks" => {
            for i in 0..3 {
                ui.cv.fill(R::new(cx, H / 2 - 7 + i * 5, 3, 3), c);
            }
        }
        "gap" => {}
        _ => ui.cv.sep(cx, H / 2, c),
    }
}

/// значок программы трея 16×16 с левым верхним углом в x, y (бар и всплывашка `tray`)
/// значок программы трея; `pixel` (trayPixel, #19) — клетками в тонах палитры, как в доке и
/// лаунчере со «значками пиксельными»
pub fn tray_icon(ui: &mut Ui, it: &crate::dbus::TrayItem, x: i32, y: i32, pixel: bool) {
    let t = ui.t;
    // свой файл программы, потом имя в теме значков, потом её картинка (IconPixmap)
    let name = &it.icon;
    // пиксельному — исходник крупнее: сетка усредняется по площади
    let src = if pixel { 64 } else { 16 };
    let img = it
        .file
        .as_ref()
        .and_then(|f| ui.ic.file(std::path::Path::new(f), src))
        .or_else(|| {
            if name.is_empty() {
                None
            } else {
                ui.ic.get(name, src)
            }
        })
        .or_else(|| it.pixmap.clone());
    match img {
        Some(img) if pixel => {
            let p = ui.ic.pixeled(&img, 16);
            ui.cv.image(&p, x, y, 1.0);
        }
        Some(img) => ui.cv.image(&img, x, y, 1.0),
        None => ui.cv.icon("dots", x + 1, y + 1, 2, t.text_dim),
    }
}

/// красный пиксельный треугольник «требует внимания» (срочное окно на столе): вершиной вверх, 7×4
fn attention(ui: &mut Ui, x: i32, y: i32) {
    let red = C(0xffe0302a);
    for row in 0..4 {
        ui.cv
            .fill(R::new(x + 3 - row, y + row * 2, 1 + row * 2, 2), red);
    }
}

thread_local! {
    /// обзор на каждом мониторе: был ли включён и когда сменился — для перехода квадрат ↔ тире
    static OV_ANIM: std::cell::RefCell<std::collections::HashMap<String, (bool, std::time::Instant)>> =
        Default::default();
}

/// насколько активный стол уже стал тире обзора: 0 — квадрат, 1 — тире; второе — идёт ли переход
fn ov_k(st: &State, out: &str) -> (f32, bool) {
    let on = st.wm.overview;
    let at = OV_ANIM.with(|m| {
        let mut m = m.borrow_mut();
        match m.get(out) {
            Some(&(was, at)) if was == on => at,
            Some(_) => {
                let now = std::time::Instant::now();
                m.insert(out.to_owned(), (on, now));
                now
            }
            // первый кадр — без перехода
            None => {
                m.insert(out.to_owned(), (on, st.started));
                st.started
            }
        }
    });
    let dur = if st.animations() {
        200.0 * st.set.anim_speed.max(0.1)
    } else {
        0.0
    };
    let k = if dur == 0.0 {
        1.0
    } else {
        (at.elapsed().as_millis() as f32 / dur).min(1.0)
    };
    // плавно в начале и в конце
    let e = k * k * (3.0 - 2.0 * k);
    (if on { e } else { 1.0 - e }, k < 1.0)
}

/// прямоугольник между квадратом (w0×h0) и тире (w1×h1) вокруг (cx, cy) — ступенями по 2 px
fn morph(cx: i32, cy: i32, (w0, h0): (i32, i32), (w1, h1): (i32, i32), k: f32) -> R {
    let step = |a: i32, b: i32| a + (((b - a) as f32 * k / 2.0).round() as i32) * 2;
    let (w, h) = (step(w0, w1), step(h0, h1));
    R::new(cx - w / 2, cy - h / 2, w, h)
}

/// столы точками: пустой — тусклая точка, с окнами — светлая, активный — квадрат цвета акцента,
/// в который точка вырастает ступенями по 2 px (и обратно у прошлого); в обзоре — тире
pub(crate) fn workspace_dots(
    ui: &mut Ui,
    st: &State,
    out: &str,
    list: &[crate::wm::Ws],
    x: i32,
    cy: i32,
) {
    let t = ui.t;
    let active = list.iter().find(|w| w.active).map_or(0, |w| w.id);
    // У каждого монитора свой активный стол. Общий таймер перезапускался
    // на каждом кадре при чередовании двух баров.
    let mut animations = st.ws_anim.borrow_mut();
    let (mut cur, mut prev, mut at) = animations.get(out).copied().unwrap_or((0, 0, st.started));
    if active != cur {
        (prev, cur, at) = (cur, active, std::time::Instant::now());
        animations.insert(out.to_owned(), (cur, prev, at));
    }
    let dur = if st.animations() {
        180.0 * st.set.anim_speed.max(0.1)
    } else {
        0.0
    };
    let k = if dur == 0.0 {
        1.0
    } else {
        (at.elapsed().as_millis() as f32 / dur).min(1.0)
    };
    if k < 1.0 {
        ui.anim = true;
    }
    // размер ступенями: точка 4 px → квадрат 14 px
    let size = |grow: f32| 4 + ((grow * 5.0).round() as i32) * 2;
    for (i, ws) in list.iter().enumerate() {
        let r = R::new(x + i as i32 * 18, cy - 9, 18, 18);
        let busy = st.wm.has_windows(ws.id);
        let hov = ui.hover(r);
        let grow = if ws.id == cur {
            k
        } else if ws.id == prev {
            1.0 - k
        } else {
            0.0
        };
        let (cx, cyy) = (r.x + 7, r.cy());
        // обзор: квадрат активного стола сплющивается в тире и обратно
        let (ov, moving) = if ws.active { ov_k(st, out) } else { (0.0, false) };
        if moving {
            ui.anim = true;
        }
        if ws.active && ov > 0.0 {
            let sz = size(grow);
            let rr = morph(cx, cyy, (sz, sz), (14, 4), ov);
            ui.cv.fill(rr, t.red);
            if ov < 1.0 {
                ui.cv.fill(R::new(rr.x, rr.y, rr.w, 2.min(rr.h)), t.ember);
            }
        } else {
            let sz = size(grow);
            let base = if hov {
                t.text
            } else if busy {
                t.text_dim
            } else {
                t.border
            };
            let c = if grow > 0.0 {
                base.lerp(t.red, grow)
            } else {
                base
            };
            ui.cv.fill(R::new(cx - sz / 2, cyy - sz / 2, sz, sz), c);
            if grow >= 1.0 {
                // у активного — светлая фаска сверху слева, как у пиксельных кнопок
                ui.cv
                    .fill(R::new(cx - sz / 2, cyy - sz / 2, sz, 2), t.ember);
            }
        }
        if ws.urgent && !ws.active {
            attention(ui, cx - 3, r.y - 1);
        }
        ui.zone(r, Act::Ws(ws.id), Cur::Pointer);
    }
}

const GPU_SEPARATOR: &str = " | ";

struct GpuReadout {
    cells: Vec<(String, i32)>,
    separator: i32,
    width: i32,
    asleep: bool,
}

impl GpuReadout {
    fn draw(&self, ui: &mut Ui, mut x: i32, col: C) {
        if self.asleep {
            ui.text_right(PX, R::new(x, 0, self.width, H - 1), "сон", col);
            return;
        }
        for (i, (text, width)) in self.cells.iter().enumerate() {
            if i != 0 {
                ui.text_center(PX, R::new(x, 0, self.separator, H - 1), "|", col);
                x += self.separator;
            }
            ui.text_right(PX, R::new(x, 0, *width, H - 1), text, col);
            x += *width;
        }
    }
}

/// Фиксированные числовые ячейки: соседние модули и разделители не двигаются.
/// Запас внутри каждой ячейки слева от числа, не пустым хвостом за видеокартой.
fn gpu_readout(cfg: &Settings, s: &crate::sys::Sys, mut width: impl FnMut(&str) -> i32) -> GpuReadout {
    let digit = ('0'..='9').map(|c| width(c.encode_utf8(&mut [0; 4]))).max().unwrap();
    // Шрифты оболочки бывают пропорциональными: «100» может быть уже «88».
    let pct = width("100%").max(2 * digit + width("%")).max(width("—%"));
    let temp = ((3 * digit).max(width("-") + 2 * digit) + width("°C")).max(width("—°C"));
    let digits = if s.gpu_vram_width_digits > 0 {
        s.gpu_vram_width_digits
    } else {
        s.gpu_vram_total.or(s.gpu_vram_used).unwrap_or(9999).checked_ilog10().unwrap_or(0) + 1
    };
    let number = (digit * digits as i32).max(width("—"));
    let used = s.gpu_vram_used;
    let total = s.gpu_vram_total;
    let (used_w, total_w) = (number + width("MiB"), 2 * number + width("/MiB"));
    let percent_w = width("VRAM ") + pct;
    let separator = width(GPU_SEPARATOR);
    let sleep_w = width("сон");
    let mut cells = Vec::with_capacity(3);
    let mut add = |text: String, reserve: i32| {
        let w = reserve.max(width(&text));
        cells.push((text, w));
    };
    if cfg.gpu_show_load {
        add(
            if s.gpu_load_valid { format!("{:.0}%", s.gpu_load * 100.0) } else { "—%".into() },
            pct,
        );
    }
    if cfg.gpu_show_temp {
        add(
            if s.gpu_temp_valid { format!("{:.0}°C", s.gpu_temp) } else { "—°C".into() },
            temp,
        );
    }
    let mib = |n: Option<u64>| n.map_or_else(|| "—".into(), |n| n.to_string());
    match cfg.gpu_vram.as_str() {
        "used" => add(format!("{}MiB", mib(used)), used_w),
        "total" => add(format!("{}/{}MiB", mib(used), mib(total)), total_w),
        "percent" => add(
            if let Some((u, t)) = used.zip(total).filter(|(_, t)| *t > 0) {
                format!("VRAM {:.0}%", (100.0 * u as f64 / t as f64).clamp(0.0, 100.0))
            } else {
                "VRAM —%".into()
            },
            percent_w,
        ),
        _ => {}
    }
    let width = cells.iter().map(|(_, w)| w).sum::<i32>()
        + (cells.len().saturating_sub(1) as i32) * separator;
    let width = if let Some((_, first_width)) = cells.first_mut() {
        let extra = (sleep_w - width).max(0);
        *first_width += extra;
        width + extra
    } else { 0 };
    GpuReadout { cells, separator, width, asleep: s.gpu_sleep }
}

/// модуль бара: рисует (или только меряет) с левого края x, возвращает ширину
pub(crate) fn module(ui: &mut Ui, st: &State, out: &str, m: &str, x: i32, measure: bool) -> i32 {
    let t = ui.t;
    let cy = (H - 1) / 2;
    if m.starts_with("plugin:") {
        return crate::plugins::bar_module(ui, st, m, x, H, measure);
    }
    match m {
        "flow" => {
            if !measure {
                let r = R::new(x, 0, 24, H - 1);
                let color = if ui.hover(r) { t.red } else { t.text };
                ui.cv.icon("faders", x + 5, cy - 7, 2, color);
                ui.zone(r, Act::OpenFlow, Cur::Pointer);
            }
            24
        }
        // своя команда лаунчера (launcherCmd): не задана — модуля нет
        "launcher" => {
            if st.set.launcher_cmd.trim().is_empty() && !crate::features::LAUNCHER {
                return 0;
            }
            if !measure {
                let r = R::new(x, 0, 26, H - 1);
                let hov = ui.hover(r);
                for i in 0..4 {
                    let c = if i == 0 || hov { t.red } else { t.dim };
                    ui.cv
                        .fill(R::new(x + 6 + (i % 2) * 8, cy - 7 + (i / 2) * 8, 6, 6), c);
                }
                ui.zone(r, Act::Launcher, Cur::Pointer);
            }
            26
        }
        "workspaces" => {
            let list = st.wm.bar_ws(out);
            let dots = st.set.ws_style == "dots";
            let step = if dots { 18 } else { 26 };
            let w = list.len() as i32 * step - 4;
            if measure {
                return w.max(0);
            }
            if dots {
                workspace_dots(ui, st, out, &list, x, cy);
            } else {
                let mut wx = x;
                for ws in list {
                    let r = R::new(wx, cy - 11, 22, 22);
                    let busy = st.wm.has_windows(ws.id);
                    let hov = ui.hover(r);
                    let (ov, moving) = if ws.active { ov_k(st, out) } else { (0.0, false) };
                    if moving {
                        ui.anim = true;
                    }
                    if ws.active && ov > 0.0 {
                        // обзор: активный стол сплющивается в пиксельное тире (и обратно)
                        let rr = morph(r.x + 11, r.cy(), (22, 22), (16, 4), ov);
                        ui.cv.fill(rr, t.red);
                        if ov < 1.0 {
                            ui.cv.fill(R::new(rr.x, rr.y, rr.w, 2.min(rr.h)), t.ember);
                        }
                    } else {
                        let fill = if ws.active {
                            t.red
                        } else if hov {
                            t.surface_hi
                        } else if busy {
                            t.surface
                        } else {
                            CLEAR
                        };
                        let outline = if ws.active {
                            t.ember
                        } else if busy {
                            t.border
                        } else {
                            t.border.fade(0.5)
                        };
                        ui.cv.pxbox(
                            r,
                            &BoxStyle::new(fill, outline)
                                .bevel(ws.active || busy)
                                .shadow(if ws.active { 2 } else { 0 }),
                        );
                        // номер — позиция стола, как у Mod+N (focus-workspace N)
                        let c = if ws.active {
                            t.on_accent
                        } else if busy {
                            t.text
                        } else {
                            t.text_faint
                        };
                        ui.text_center(PX, r, &ws.idx.to_string(), c);
                    }
                    if ws.urgent && !ws.active {
                        attention(ui, r.right() - 7, r.y - 2);
                    }
                    ui.zone(r, Act::Ws(ws.id), Cur::Pointer);
                    wx += step;
                }
            }
            w
        }
        // трей стрелкой: одна кнопка, значки — во всплывашке (popups.rs `tray`); точка — кто-то зовёт
        // трей: значки в баре (все или закреплённые) и стрелка со всплывашкой для остальных
        "tray" => {
            let icons: Vec<&crate::dbus::TrayItem> = crate::popups::tray_items(st)
                .filter(|it| crate::popups::tray_in_bar(st, it))
                .collect();
            let rest: Vec<&crate::dbus::TrayItem> = crate::popups::tray_items(st)
                .filter(|it| !crate::popups::tray_in_bar(st, it))
                .collect();
            let arrow = !rest.is_empty();
            // ширина — по нарисованному: рамки наведения свисают на 3 px с краёв
            let w = icons.len() as i32 * 24
                + if arrow {
                    22 + if icons.is_empty() { 0 } else { 2 }
                } else {
                    -2
                }
                - 6;
            if measure || w <= 0 {
                return w.max(0);
            }
            // стрелка первой, закреплённые значки — за ней
            let mut ix = x - 3;
            if arrow {
                // стрелка: точка — кто-то из спрятанных зовёт
                let r = R::new(ix, cy - 11, 22, 22);
                let open = st.popup_is("tray");
                let hov = ui.hover(r);
                if hov || open {
                    ui.cv.pxbox(
                        r,
                        &BoxStyle::new(t.surface_hi, if open { t.red } else { t.border }),
                    );
                }
                ui.cv.icon(
                    if open { "up" } else { "down" },
                    ix + 4,
                    cy - 7,
                    2,
                    if hov || open { t.text_hi } else { t.text_dim },
                );
                if rest.iter().any(|i| i.status == "NeedsAttention") {
                    ui.cv.fill(R::new(ix + 17, cy - 9, 4, 4), t.ember);
                }
                ui.zone(r, Act::Popup("tray"), Cur::Pointer);
                ix += 22 + if icons.is_empty() { 0 } else { 2 };
            }
            for it in &icons {
                let r = R::new(ix, cy - 11, 22, 22);
                if ui.hover(r) {
                    ui.cv.pxbox(r, &BoxStyle::new(t.surface_hi, t.red));
                }
                tray_icon(ui, it, ix + 3, cy - 8, st.set.tray_pixel);
                ui.zone(r, Act::Tray(it.service.clone()), Cur::Pointer);
                ix += 24;
            }
            w
        }
        "net" => {
            // значок wi-fi или кабеля: точка рядом с треем читалась как ещё один его значок (#8)
            let off = !st.sys.online;
            // по маршруту по умолчанию (sys.rs), а не по списку nmcli: тот есть, только пока открыта всплывашка
            let wifi = st.sys.wifi;
            let w = if off {
                14 + 6 + ui.w(PX, "нет сети")
            } else {
                14
            };
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let c = if off {
                    t.ember
                } else if hov {
                    t.text_hi
                } else {
                    t.text
                };
                ui.cv
                    .icon(if wifi { "wifi" } else { "lan" }, x, cy - 7, 2, c);
                if off {
                    ui.text_in(PX, R::new(x + 20, 0, w, H - 1), "нет сети", t.ember);
                }
                ui.zone(r, Act::Popup("net"), Cur::Pointer);
            }
            w
        }
        "netspeed" => {
            let s = format!(
                "↓{} ↑{}",
                crate::sys::rate(st.sys.rx),
                crate::sys::rate(st.sys.tx)
            );
            let w = ui.w(PX, "↓8888K ↑8888K");
            if !measure {
                let r = R::new(x, 0, w, H - 1);
                ui.text_in(PX, r, &s, if ui.hover(r) { t.text } else { t.text_dim });
                ui.zone(r, Act::Popup("net"), Cur::Pointer);
            }
            w
        }
        "bt" => {
            if !st.bt.present {
                return 0;
            }
            let n = st.bt.devices.iter().filter(|d| d.connected).count();
            let label = if n > 0 { n.to_string() } else { String::new() };
            let w = 14 + if n > 0 { 4 + ui.w(PX, &label) } else { 0 };
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let c = if !st.bt.powered {
                    t.text_faint
                } else if hov {
                    t.text_hi
                } else if n > 0 {
                    t.red
                } else {
                    t.text_dim
                };
                ui.cv.icon("bt", x, cy - 7, 2, c);
                if n > 0 {
                    ui.text_in(PX, R::new(x + 18, 0, 40, H - 1), &label, t.text);
                }
                ui.zone(r, Act::Popup("bt"), Cur::Pointer);
            }
            w
        }
        "bat" => {
            use crate::profiles::BarPower;
            let bat = match crate::profiles::bar_mode(st.sys.bat, st.profiles.is_some(), st.set.bat_hide_full) {
                BarPower::Hidden => return 0,
                BarPower::Mains => return crate::profiles::bar_mains(ui, x, H, measure),
                BarPower::Battery(bat) => bat,
            };
            // время до разряда или до полного заряда, кратко: 4ч42м, 35м
            let txt = match bat.mins.filter(|_| st.set.bat_time) {
                Some(m) if m >= 60 => crate::tf!("{}ч{}м", "{}h{}m", m / 60, m % 60),
                Some(m) => crate::tf!("{}м", "{}m", m),
                None => format!("{}%", bat.pct),
            };
            let bw = if bat.charging { 16 } else { 0 };
            let w = bw + 22 + 6 + ui.w(PX, &txt);
            if measure {
                return w;
            }
            let r = R::new(x - 2, 0, w + 4, H - 1);
            let hov = ui.hover(r);
            let low = bat.pct <= 15 && !bat.charging && !bat.plugged;
            let col = if low {
                t.ember
            } else if bat.charging || bat.plugged {
                t.ok
            } else {
                t.red
            };
            if bat.charging {
                ui.cv
                    .icon("bolt", x, cy - 7, 2, if hov { t.text_hi } else { t.ok });
            }
            let body = if low {
                t.ember
            } else if hov {
                t.text_hi
            } else {
                t.text_dim
            };
            ui.cv.battery(
                x + bw,
                cy - 7,
                2,
                bat.pct as f32 / 100.0,
                body,
                col,
                t.surface_hi.lerp(t.border, 0.45),
            );
            ui.text_in(
                PX,
                R::new(x + bw + 28, 0, w, H - 1),
                &txt,
                if low {
                    t.ember
                } else if hov {
                    t.text
                } else {
                    t.text_dim
                },
            );
            ui.zone(r, Act::Popup("bat"), Cur::Pointer);
            w
        }
        "kb" => {
            let s = st.wm.kb_short();
            let s = if s.is_empty() { "??".to_string() } else { s };
            // без рамки, как шестерёнка: рамка — только при наведении и свисает за буквы
            let w = ui.w(PX, &s);
            if !measure {
                ui.button(
                    R::new(x - 6, cy - 11, w + 12, 22),
                    &s,
                    "",
                    Tone::Ghost,
                    false,
                    true,
                    Act::Kb,
                );
            }
            w
        }
        // температура коротко: столбик-градусник и число, без подписи и шкалы
        "temp" if st.set.temp_style == "compact" => {
            let txt = format!("{}°", st.sys.temp.round());
            let hot = st.sys.temp > 80.0;
            let tw = ui.w(PX, "88°").max(ui.w(PX, &txt));
            let w = 4 + 5 + tw;
            if measure {
                return w;
            }
            let r = R::new(x, 0, w, H - 1);
            let hov = ui.hover(r);
            // 7 клеток по 2 px: целые пиксели, без полутонов
            let cells = ((st.sys.temp / 100.0).clamp(0.0, 1.0) * 7.0).round() as i32;
            ui.cv
                .fill(R::new(x, cy - 7, 4, 14), t.surface_hi.lerp(t.border, 0.45));
            ui.cv.fill(
                R::new(x, cy + 7 - cells * 2, 4, cells * 2),
                if hot { t.ember } else { t.red },
            );
            ui.text_in(
                PX,
                R::new(x + 9, 0, tw, H - 1),
                &txt,
                if hot {
                    t.ember
                } else if hov {
                    t.text
                } else {
                    t.text_dim
                },
            );
            ui.zone(r, Act::Popup("sys"), Cur::Pointer);
            w
        }
        "cpu" | "ram" | "temp" | "gpu" | "disk" => {
            // видеокарту нечем спросить (нет amdgpu и nvidia-smi) — модуля нет
            if m == "gpu" && (!st.sys.has_gpu || !st.set.gpu_metrics_enabled()) {
                return 0;
            }
            let s = &st.sys;
            let gpu = (m == "gpu").then(|| gpu_readout(&st.set, s, |v| ui.w(PX, v)));
            let (label, v, txt, hot) = match m {
                "cpu" => (
                    "cpu",
                    s.cpu,
                    format!("{}%", (s.cpu * 100.0).round()),
                    s.cpu > 0.85,
                ),
                "ram" => (
                    "ram",
                    s.mem,
                    format!("{}%", (s.mem * 100.0).round()),
                    s.mem > 0.85,
                ),
                "gpu" => (
                    "gpu",
                    s.gpu_load,
                    String::new(),
                    !s.gpu_sleep && ((s.gpu_load_valid && s.gpu_load > 0.95)
                        || (s.gpu_temp_valid && s.gpu_temp > 85.0)),
                ),
                "disk" => (
                    "disk",
                    s.disk,
                    format!("{}%", (s.disk * 100.0).round()),
                    s.disk > 0.9,
                ),
                _ => (
                    "t°",
                    (s.temp / 100.0).min(1.0),
                    format!("{}°", s.temp.round()),
                    s.temp > 80.0,
                ),
            };
            let gpu_icon = m == "gpu" && st.set.gpu_icon;
            let lw = if gpu_icon { 14 } else { ui.w(PX, label) };
            // у диска истории нет: «график» — шкалой
            let style = if m == "gpu" {
                st.set.gpu_bar_style()
            } else if m == "disk" && st.set.cpu_style == "graph" {
                "gauge"
            } else {
                st.set.cpu_style.as_str()
            };
            let gw = if style == "number" { 0 } else { 48 };
            let nw = gpu.as_ref().map_or_else(|| ui.w(PX, &txt).max(ui.w(PX, "88%")), |v| v.width);
            let w = lw + 6 + gw + if gw > 0 { 6 } else { 0 } + nw;
            if measure {
                return w;
            }
            let r = R::new(x, 0, w, H - 1);
            let hov = ui.hover(r);
            if gpu_icon {
                ui.cv.icon("dev_tv", x, cy - 7, 2, if hov { t.text } else { t.red });
            } else {
                ui.text_in(
                    PX,
                    R::new(x, 0, lw, H - 1),
                    label,
                    if hov { t.text_dim } else { t.text_faint },
                );
            }
            let gx = x + lw + 6;
            let col = if hot { t.ember } else { t.red };
            let can_draw = m != "gpu" || (s.gpu_load_valid && !s.gpu_sleep);
            if style == "graph" && can_draw {
                let src = match m {
                    "cpu" => "cpu",
                    "ram" => "ram",
                    "gpu" => "gpu_load",
                    _ => "temp",
                };
                let (ser, full) = st.sys.series(src);
                let pts = ser.tail(24);
                for (i, p) in pts.iter().enumerate() {
                    let hh = ((p / full).clamp(0.0, 1.0) * 14.0).round() as i32;
                    ui.cv.fill(
                        R::new(gx + i as i32 * 2, cy + 7 - hh.max(1), 2, hh.max(1)),
                        if i == pts.len() - 1 {
                            t.ember
                        } else {
                            col.fade(0.8)
                        },
                    );
                }
                ui.cv.fill(R::new(gx, cy + 8, 48, 1), t.border);
            } else if style == "gauge" && can_draw {
                ui.cv.gauge(
                    R::new(gx, cy - 5, 48, 10),
                    6,
                    v,
                    col,
                    t.surface_hi.lerp(t.border, 0.45),
                    2,
                );
            }
            let tx = gx + gw + if gw > 0 { 6 } else { 0 };
            let fg = if hot { t.ember } else { t.text_dim };
            if let Some(gpu) = gpu {
                gpu.draw(ui, tx, fg);
            } else {
                ui.text_in(PX, R::new(tx, 0, nw, H - 1), &txt, fg);
            }
            ui.zone(r, Act::Popup("sys"), Cur::Pointer);
            w
        }
        "vol" => {
            let a = &st.audio;
            let s = if a.muted {
                "—".to_string()
            } else {
                format!("{}", (a.volume * 100.0).round())
            };
            // слот по двузначному, как у чисел нагрузки
            let w = 14 + 5 + ui.w(PX, &s).max(ui.w(PX, "88"));
            if !measure {
                let r = R::new(x, 0, w, H - 1);
                let hov = ui.hover(r);
                ui.cv.icon(
                    if a.muted { "mute" } else { "speaker" },
                    x,
                    cy - 7,
                    2,
                    if a.muted {
                        t.text_faint
                    } else if hov {
                        t.text_hi
                    } else {
                        t.text
                    },
                );
                ui.text_in(
                    PX,
                    R::new(x + 19, 0, w - 19, H - 1),
                    &s,
                    if a.muted { t.text_faint } else { t.text },
                );
                ui.zone(r, Act::Popup("sound"), Cur::Pointer);
            }
            w
        }
        "media" => {
            let me = &st.media;
            if me.title.is_empty() {
                return 0;
            }
            let label = if me.artist.is_empty() {
                me.title.clone()
            } else {
                format!("{} — {}", me.artist, me.title)
            };
            // не шире названия: короткий трек не оставляет дыры до соседей
            let w = (20 + ui.w(PX, &label)).min(200);
            if !measure {
                let r = R::new(x, 0, w, H - 1);
                let hov = ui.hover(r);
                // маленький эквалайзер: 5 столбиков (mediaViz = off — без него, #13)
                let eq = st.set.media_viz != "off";
                if eq {
                    // тем же видом, что выбран (столбики, линия, клетки, волна, точки) — общий
                    // рисовальщик виджета и всплывашки, только 5 полос в клетке 15×14
                    let bands: Vec<f32> = (0..5)
                        .map(|i| st.viz.get(i * 4 + 2).copied().unwrap_or(0.0))
                        .collect();
                    crate::widgets::viz(
                        ui,
                        R::new(x, cy - 7, 15, 14),
                        &bands,
                        &st.set.media_viz,
                        t.red,
                        !me.playing(),
                    );
                } else {
                    ui.cv.icon(
                        "music",
                        x,
                        cy - 6,
                        2,
                        if me.playing() { t.red } else { t.text_faint },
                    );
                }
                ui.text_in(
                    PX,
                    R::new(x + 20, 0, w - 20, H - 1),
                    &label,
                    if hov { t.text_hi } else { t.text_dim },
                );
                ui.zone(r, Act::Popup("media"), Cur::Pointer);
            }
            w
        }
        "clock" => {
            let tm = local_now();
            let time = hikari_px::time::hm(&tm, st.set.clock_seconds);
            let date = format!(
                "{} {:02}.{:02}",
                crate::i18n::tr(RU_DAY[tm.wday as usize]),
                tm.day,
                tm.mon
            );
            let tw = ui.w(PX, &time);
            let dw = if st.set.clock_date {
                ui.w(PX, &date) + 6
            } else {
                0
            };
            // поля по 4 px с обеих сторон — время ровно посередине; точка непрочитанного
            // стоит в левом поле (вместе с отступом плашки) и ничего не сдвигает
            const PAD: i32 = 4;
            let w = PAD + tw + dw + PAD;
            if !measure {
                let r = R::new(x - 4, 0, w + 8, H - 1);
                let hov = ui.hover(r) || st.popup_is("cal");
                if hov {
                    // у островка снизу — вплотную к краю экрана: там у плашки нет рамки
                    let uy = if crate::island::on(&st.set) && low(&st.set) {
                        H - 2
                    } else {
                        H - 3
                    };
                    ui.cv.fill(R::new(x - 4, uy, w + 8, 2), t.red);
                }
                // непрочитанные уведомления: акцентом, при «не беспокоить» — красной
                if st.notifs.unread() && !st.popup_is("cal") {
                    let c = if st.quiet() {
                        crate::privacy::RED
                    } else {
                        t.red
                    };
                    ui.cv.fill(R::new(x - 3, cy - 2, 4, 4), c);
                }
                let x = x + PAD;
                ui.text_in(
                    PX,
                    R::new(x, 0, tw, H - 1),
                    &time,
                    if hov { t.text_hi } else { t.text },
                );
                if st.set.clock_date {
                    ui.text_in(PX, R::new(x + tw + 6, 0, dw, H - 1), &date, t.text_dim);
                }
                ui.zone(r, Act::Popup("cal"), Cur::Pointer);
            }
            w
        }
        // задачи (jobs.rs): колесо задач
        "jobs" => crate::jobs::module(ui, st, x, H, measure),
        "night" | "caffeine" => {
            if !measure {
                let (active, icon, act) = if m == "caffeine" {
                    (st.caffeine.on, "coffee", Act::Caffeine)
                } else {
                    (st.night.on, "moon", Act::NightToggle)
                };
                let r = R::new(x - 2, 0, 18, H - 1);
                let hov = ui.hover(r);
                let c = if hov {
                    t.text_hi
                } else if active {
                    t.warn
                } else {
                    t.text_faint
                };
                ui.cv.icon(icon, x, cy - 7, 2, c);
                ui.zone(r, act, Cur::Pointer);
            }
            14
        }
        // вентилятор ThinkPad (fan.rs): значок и обороты; цвет значка — кто ведёт
        "fan" => {
            let f = &st.fan;
            if !f.present {
                return 0;
            }
            // шкала или график — как у цп и памяти: подпись, заполнение, процент работы вентиляторов
            if st.set.fan_style != "rpm" {
                let label = "fan";
                let lw = ui.w(PX, label);
                let gw = if st.set.fan_style == "number" { 0 } else { 48 };
                let txt = format!("{}%", (f.pct() * 100.0).round());
                let nw = ui.w(PX, &txt).max(ui.w(PX, "88%"));
                let w = lw + 6 + gw + if gw > 0 { 6 } else { 0 } + nw;
                if measure {
                    return w;
                }
                let r = R::new(x, 0, w, H - 1);
                let hov = ui.hover(r);
                ui.text_in(
                    PX,
                    R::new(x, 0, lw, H - 1),
                    label,
                    if hov { t.text_dim } else { t.text_faint },
                );
                let gx = x + lw + 6;
                let col = if f.critical { t.ember } else { t.red };
                if st.set.fan_style == "graph" {
                    let pts = f.h_pct.tail(24);
                    for (i, p) in pts.iter().enumerate() {
                        let hh = ((p.clamp(0.0, 1.0) * 14.0).round() as i32).max(1);
                        ui.cv.fill(
                            R::new(gx + i as i32 * 2, cy + 7 - hh, 2, hh),
                            if i == pts.len() - 1 {
                                t.ember
                            } else {
                                col.fade(0.8)
                            },
                        );
                    }
                    ui.cv.fill(R::new(gx, cy + 8, 48, 1), t.border);
                } else if gw > 0 {
                    ui.cv.gauge(
                        R::new(gx, cy - 5, 48, 10),
                        6,
                        f.pct(),
                        col,
                        t.surface_hi.lerp(t.border, 0.45),
                        2,
                    );
                }
                let tx = gx + gw + if gw > 0 { 6 } else { 0 };
                ui.text_in(
                    PX,
                    R::new(tx, 0, nw, H - 1),
                    &txt,
                    if f.critical { t.ember } else { t.text_dim },
                );
                ui.zone(r, Act::Popup("fan"), Cur::Pointer);
                return w;
            }
            let txt = f.rpm.map_or("—".to_string(), |r| r.to_string());
            let w = 14 + 5 + ui.w(PX, "8888").max(ui.w(PX, &txt));
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let c = if f.critical {
                    t.ember
                } else if st.popup_is("fan") || hov {
                    t.text_hi
                } else if f.curve {
                    t.red
                } else {
                    t.text
                };
                ui.cv.icon("fan", x, cy - 7, 2, c);
                ui.text_in(
                    PX,
                    R::new(x + 19, 0, w - 19, H - 1),
                    &txt,
                    if f.critical { t.ember } else { t.text },
                );
                ui.zone(r, Act::Popup("fan"), Cur::Pointer);
            }
            w
        }
        // выбор обоев и Wallhaven — под баром у курсора
        "walls" | "wallhaven" => {
            if m == "wallhaven" && !crate::features::WALLHAVEN {
                return 0;
            }
            if !measure {
                let r = R::new(x - 2, 0, 18, H - 1);
                let open = if m == "walls" {
                    st.modal == Some(crate::app::Modal::Walls) && st.walls_anchored
                } else {
                    st.popup_is("wallhaven")
                };
                let c = if open {
                    t.red
                } else if ui.hover(r) {
                    t.text_hi
                } else {
                    t.text_dim
                };
                ui.cv.icon(
                    if m == "walls" { "image" } else { "cloud" },
                    x,
                    cy - 7,
                    2,
                    c,
                );
                ui.zone(
                    r,
                    if m == "walls" {
                        Act::BarWalls
                    } else {
                        Act::Popup("wallhaven")
                    },
                    Cur::Pointer,
                );
            }
            14
        }
        // индикаторы: видны, только пока кто-то пишет микрофон, показывает экран или держит камеру
        "privacy_mic" | "privacy_screen" | "privacy_cam" => {
            let (kind, icon) = match m {
                "privacy_mic" => ("mic", "mic"),
                "privacy_screen" => ("screen", "screen"),
                _ => ("cam", "camera"),
            };
            if crate::privacy::users(st, kind).is_empty() {
                return 0;
            }
            if !measure {
                let r = R::new(x - 2, 0, 18, H - 1);
                ui.cv.icon(icon, x, cy - 7, 2, crate::privacy::RED);
                ui.zone(r, Act::Privacy(kind), Cur::Default);
            }
            14
        }
        // цель динамического потока niri (set-dynamic-cast-window / -monitor): что сейчас видят
        // в трансляции; виден, только пока такой поток есть
        "cast" => {
            use crate::wm::CastTarget;
            let Some(target) = st.wm.dynamic_cast() else {
                return 0;
            };
            let win = match target {
                CastTarget::Window(id) => st.wm.win(*id),
                _ => None,
            };
            // цель сброшена — один тусклый значок
            let idle = *target == CastTarget::Nothing;
            let label = match target {
                CastTarget::Window(_) => win
                    .map(|w| {
                        if w.title.is_empty() {
                            w.app_id.clone()
                        } else {
                            w.title.clone()
                        }
                    })
                    .unwrap_or_default(),
                CastTarget::Output(n) => n.clone(),
                CastTarget::Nothing => String::new(),
            };
            let tw = ui.w(PX, &label).min(160);
            let w = if idle {
                14
            } else {
                14 + 6 + if win.is_some() { 22 } else { 0 } + tw
            };
            if !measure {
                ui.cv.icon(
                    "screen",
                    x,
                    cy - 7,
                    2,
                    if idle {
                        t.text_faint
                    } else {
                        crate::privacy::RED
                    },
                );
                let mut tx = x + 20;
                if let Some(w) = win {
                    let icon = crate::dock::app_for_win(&st.apps, w)
                        .filter(|a| !a.icon.is_empty())
                        .map(|a| a.icon.clone())
                        .unwrap_or_else(|| icons::icon_for(&st.apps, &w.app_id));
                    ui.app_icon(&icon, tx, cy - 8, 16, 1.0);
                    tx += 22;
                }
                if !idle {
                    ui.text_in(PX, R::new(tx, 0, tw, H - 1), &label, t.text);
                }
            }
            w
        }
        // замок приватности (hide.rs): виден всегда — тусклый, пока ничего не спрятано из
        // трансляции, акцентом — когда спрятано
        "privacy_hidden" => {
            if !crate::features::PRIVACY {
                return 0;
            }
            if !measure {
                let r = R::new(x - 2, 0, 18, H - 1);
                let c = if st.popup_is("hidden") || ui.hover(r) {
                    t.text_hi
                } else if st.set.hide_apps.is_empty() {
                    t.text_dim
                } else {
                    t.red
                };
                ui.cv.icon("lock", x, cy - 7, 2, c);
                ui.zone(r, Act::Popup("hidden"), Cur::Pointer);
            }
            14
        }
        "notif" => {
            let n = st.notifs.history.len();
            let w = 14
                + if n > 0 {
                    4 + ui.w(PX, &n.to_string())
                } else {
                    0
                };
            if !measure {
                let r = R::new(x - 2, 0, w + 4, H - 1);
                let hov = ui.hover(r);
                let quiet = st.quiet();
                let c = if quiet {
                    t.text_faint
                } else if hov {
                    t.text_hi
                } else if n > 0 {
                    t.red
                } else {
                    t.text_dim
                };
                ui.cv
                    .icon(if quiet { "bellx" } else { "bell" }, x, cy - 7, 2, c);
                if n > 0 {
                    ui.text_in(PX, R::new(x + 18, 0, 30, H - 1), &n.to_string(), t.text);
                }
                ui.zone(r, Act::Popup("cal"), Cur::Pointer);
            }
            w
        }
        "settings" => {
            if !measure {
                ui.button(
                    R::new(x, cy - 11, 26, 22),
                    "",
                    "gear",
                    Tone::Ghost,
                    st.settings_shown,
                    true,
                    Act::Settings,
                );
            }
            // кнопка шириной 26: столько и занимает, чтобы соседние не слипались
            26
        }
        "power" => {
            if !measure {
                ui.button(
                    R::new(x, cy - 11, 26, 22),
                    "",
                    "power",
                    Tone::Danger,
                    st.modal == Some(crate::app::Modal::Power),
                    true,
                    Act::Power,
                );
            }
            // кнопка шириной 26: столько и занимает, чтобы соседние не слипались
            26
        }
        _ => 0,
    }
}

/// окна стола на мониторе: на его активном столе и свёрнутые
fn task_list(st: &State, out: &str) -> Vec<crate::wm::Win> {
    let Some(ws) = st.wm.active_ws(out) else {
        return Vec::new();
    };
    let mut list = st.wm.windows_on(ws.id);
    list.extend(st.wm.minimized());
    list
}

/// ширина окон стола не больше max: кнопки по taskWidth, теснее — уже, но не меньше MIN_TASK
/// (тогда влезают не все); 0 — окон нет или нет места даже под одну кнопку
const MIN_TASK: i32 = 24;
fn tasks_width(st: &State, out: &str, max: i32) -> i32 {
    let n = task_list(st, out).len() as i32;
    if n == 0 {
        return 0;
    }
    let tg = st.set.num("bar_task_gap");
    let iw = st
        .set
        .num("task_width")
        .min((max.saturating_add(tg)) / n - tg)
        .max(MIN_TASK);
    let fit = (max.saturating_add(tg) / (iw + tg)).clamp(0, n);
    if fit == 0 {
        return 0;
    }
    fit * iw + (fit - 1) * tg
}

/// окна стола: активное — в акценте с яркой полоской, свёрнутое — блёклое, со значком
fn tasks(ui: &mut Ui, st: &State, out: &str, area: R) {
    let t = ui.t;
    let list = task_list(st, out);
    if list.is_empty() || area.w <= 0 {
        return;
    }
    let n = list.len() as i32;
    let tg = st.set.num("bar_task_gap");
    let iw = st
        .set
        .num("task_width")
        .min((area.w + tg) / n - tg)
        .max(MIN_TASK);
    ui.cv.push_clip(area);
    let mut x = area.x;
    for w in list {
        let r = R::new(x, area.cy() - 12, iw, 24);
        let hidden = st.wm.is_min(&w);
        let hov = ui.hover(r);
        let fill = if w.focused {
            t.selection
        } else if hov {
            t.surface_hi
        } else if hidden {
            CLEAR
        } else {
            t.surface
        };
        let outline = if w.focused || hov {
            t.red
        } else if hidden {
            t.border.fade(0.6)
        } else {
            t.border
        };
        ui.cv.pxbox(
            r,
            &BoxStyle::new(fill, outline)
                .bevel(!hidden)
                .shadow(if w.focused { 2 } else { 0 }),
        );
        if w.focused {
            ui.cv
                .fill(R::new(r.x + 4, r.bottom() - 3, r.w - 8, 1), t.ember);
        }
        if w.urgent && !w.focused {
            ui.cv.outline(r, t.ember, 1);
        }
        let mut cx = r.x + 6;
        let icon = crate::dock::app_for_win(&st.apps, &w)
            .filter(|a| !a.icon.is_empty())
            .map(|a| a.icon.clone())
            .unwrap_or_else(|| icons::icon_for(&st.apps, &w.app_id));
        ui.app_icon(&icon, cx, r.cy() - 8, 16, if hidden { 0.45 } else { 1.0 });
        cx += 22;
        if hidden {
            ui.cv.icon("min", cx, r.cy() - 7, 2, t.text_faint);
            cx += 20;
        }
        let title = if w.title.is_empty() {
            &w.app_id
        } else {
            &w.title
        };
        let c = if w.focused {
            t.text_hi
        } else if hidden {
            t.text_faint
        } else {
            t.text
        };
        ui.text_in(font::PX, R::new(cx, r.y, r.right() - cx - 6, r.h), title, c);
        ui.zone(r, Act::Task(w.id), Cur::Pointer);
        x += iw + tg;
    }
    ui.cv.pop_clip();
}

impl App {
    /// поверхность бара на мониторе
    pub fn mk_bar(&mut self, out: &str) {
        use smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity;
        let p = self.bar_place(out);
        let id = self.mk(
            SKind::Bar,
            out,
            self.bar_layer(),
            "hikari-bar",
            p.anchor,
            p.size,
            p.margin,
            self.bar_excl(out),
            KeyboardInteractivity::None,
        );
        if let Some(s) = self.surfs.get_mut(&id) {
            s.anchor_side = p.key;
            // mk считает верх по отступу сверху, а у нижнего бара он снизу
            s.margin = p.origin;
            s.applied = p.origin;
        }
    }

    /// якорь, отступы и левый верхний угол поверхности бара на мониторе
    fn bar_place(&self, out: &str) -> BarPlace {
        use smithay_client_toolkit::shell::wlr_layer::Anchor;
        let (ow, oh) = self.output_size(out);
        let (m, side, h) = geo(&self.st.set, ow);
        let edge = if crate::island::on(&self.st.set) {
            self.st.set.island_edge.as_str()
        } else {
            self.st.set.bar_pos.as_str()
        };
        let key = format!(
            "{} {edge} {m} {side} {h} {oh}",
            if crate::island::on(&self.st.set) {
                "island"
            } else {
                "bar"
            }
        );
        if low(&self.st.set) {
            BarPlace {
                anchor: Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                margin: (0, side, m, side),
                size: (0, h),
                origin: (side, oh - m - h),
                key,
            }
        } else {
            BarPlace {
                anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                margin: (m, side, 0, side),
                size: (0, h),
                origin: (side, m),
                key,
            }
        }
    }

    /// форма бара сменилась (настройки, размер монитора): поверхность меняется на месте, не
    /// пересоздаётся — у niri бар остаётся первым и не уступает место доку сбоку
    pub fn sync_bar(&mut self) {
        let mut moved = false;
        for id in self.find(&SKind::Bar) {
            let out = self
                .surfs
                .get(&id)
                .map(|s| s.output.clone())
                .unwrap_or_default();
            let p = self.bar_place(&out);
            let excl = self.bar_excl(&out);
            let Some(s) = self.surfs.get_mut(&id) else {
                continue;
            };
            if s.anchor_side == p.key {
                continue;
            }
            // бар ↔ островок: прежний рассыпается, новый проявляется (ниже, sync_bar_outputs) —
            // а не перекраивается на месте рывком
            if s.anchor_side.split(' ').next() != p.key.split(' ').next() {
                self.close(id);
                moved = true;
                continue;
            }
            s.anchor_side = p.key;
            s.layer.set_anchor(p.anchor);
            s.layer.set_size(p.size.0 as u32, p.size.1 as u32);
            s.layer
                .set_margin(p.margin.0, p.margin.1, p.margin.2, p.margin.3);
            s.layer.set_exclusive_zone(excl);
            s.layer.commit();
            s.margin = p.origin;
            s.applied = p.origin;
            s.dirty = true;
            moved = true;
        }
        if moved {
            self.sync_bar_outputs();
            // всё, что встаёт под баром, — на новое место
            self.close_popup();
            self.close_menu();
            self.sync_dock();
            self.sync_widgets();
        }
    }

    pub fn bar_on(&self, out: &str) -> bool {
        !self.st.flow_platform.hide_bar
            && shown_on(&self.st.set.bar_outputs, &self.output_names(), out)
    }

    /// бары по barOutputs: лишние убрать, недостающие создать
    pub fn sync_bar_outputs(&mut self) {
        let names = self.output_names();
        for n in names {
            let have = self.find_on(&SKind::Bar, &n);
            // автоскрытие: спрятанного нет вовсе, у края ждёт полоса (peek.rs)
            let want = !self.st.bar_hidden
                && self.bar_on(&n)
                && !(self.bar_tucked(&n) && !self.st.peek.on);
            match (have, want) {
                (Some(id), false) => {
                    self.close(id);
                    self.close_popup();
                    self.close_menu();
                }
                (None, true) => self.mk_bar(&n),
                _ => {}
            }
        }
    }

    /// место, что бар держит у окон: выехавший из автоскрытия — поверх окон, места не занимает,
    /// и поднятый над полноэкранным — тоже: он поверх, а не рядом
    fn bar_excl(&self, out: &str) -> i32 {
        if self.bar_tucked(out) || self.st.peek.on {
            0
        } else {
            H
        }
    }

    /// сколько бар занимает сверху (0 — бара нет или он снизу): док сверху, виджеты, заголовки
    /// окон и всё, что встаёт под верхний край, — ниже этого
    pub fn bar_bottom(&self, out: &str) -> i32 {
        if low(&self.st.set) {
            return 0;
        }
        self.bar_span(out)
    }

    /// сколько бар занимает снизу (0 — бара нет или он сверху): док, OSD и всплывашки — выше
    pub fn bar_reserve_bottom(&self, out: &str) -> i32 {
        if !low(&self.st.set) {
            return 0;
        }
        self.bar_span(out)
    }

    /// от своего края экрана до дальнего края бара (0 — бара на мониторе нет)
    fn bar_span(&self, out: &str) -> i32 {
        // спрятан автоскрытием — места нет (выехал — всплывашки всё равно под ним)
        if self.st.bar_hidden || !self.bar_on(out) || (self.bar_tucked(out) && !self.st.peek.on) {
            return 0;
        }
        let (ow, _) = self.output_size(out);
        geo(&self.st.set, ow).0 + H
    }
}

struct BarPlace {
    anchor: smithay_client_toolkit::shell::wlr_layer::Anchor,
    /// сверху, справа, снизу, слева — как у set_margin
    margin: (i32, i32, i32, i32),
    /// размер поверхности (0 — по якорям)
    size: (i32, i32),
    origin: (i32, i32),
    key: String,
}

/// бар на экране out (barOutputs = list, present — экраны сейчас): список пуст — везде; ни одного
/// экрана из списка нет (ноутбук без своего монитора) — тоже везде, иначе бара не осталось бы нигде
pub fn shown_on(list: &[String], present: &[String], out: &str) -> bool {
    list.is_empty() || list.iter().any(|o| o == out) || !present.iter().any(|n| list.contains(n))
}

#[cfg(test)]
mod gpu_tests {
    use super::*;

    #[test]
    fn defaults_and_independent_style() {
        let mut cfg: Settings = serde_json::from_str(r#"{"cpuStyle":"graph"}"#).unwrap();
        assert!(cfg.gpu_metrics_enabled());
        assert_eq!(cfg.gpu_bar_style(), "graph");
        assert!(!cfg.gpu_show_temp);
        assert_eq!(cfg.gpu_vram, "off");
        cfg.gpu_style = "number".into();
        assert_eq!(cfg.gpu_bar_style(), "number");
        assert_eq!(cfg.cpu_style, "graph");
        cfg.gpu_show_load = false;
        cfg.gpu_style = "gauge".into();
        assert!(!cfg.gpu_metrics_enabled());
        assert_eq!(cfg.gpu_bar_style(), "number");
    }

    #[test]
    fn gpu_readout_keeps_width_and_has_no_tail_for_digits_and_toggles() {
        use crate::font::Fonts;
        use crate::gfx::Canvas;
        for family in ["Tiny5", "sans"] {
            let mut fonts = Fonts::with(family);
            for size in [12, 16, 20] {
                fonts.set_ui_size(size);
                for (load, temp, vram) in [
                    (true, true, "total"), (true, false, "used"), (false, true, "off"),
                    (false, false, "percent"), (true, false, "off"), (false, false, "total"),
                ] {
                    let mut cfg = Settings::default();
                    cfg.gpu_show_load = load;
                    cfg.gpu_show_temp = temp;
                    cfg.gpu_vram = vram.into();
                    for capacity in [512u64, 4096, 24576] {
                        let mut sys = crate::sys::Sys::default();
                        sys.gpu_vram_width_digits = capacity.ilog10() + 1;
                        let mut expected = None;
                        for (state, used, pct, deg) in [(0, 7, 0.0, 42.0), (0, 99, 0.88, 88.0),
                            (0, capacity, 1.0, 105.0), (0, 123, 0.12, -9.0),
                            (1, 0, 0.0, 0.0), (2, 0, 0.0, 0.0)] {
                            sys.gpu_vram_total = (state == 0).then_some(capacity);
                            sys.gpu_vram_used = (state == 0).then_some(used);
                            sys.gpu_load_valid = state == 0;
                            sys.gpu_temp_valid = state == 0;
                            sys.gpu_sleep = state == 2;
                            sys.gpu_load = pct;
                            sys.gpu_temp = deg;
                            let readout = gpu_readout(&cfg, &sys, |v| fonts.width(PX, v));
                            assert_eq!(*expected.get_or_insert(readout.width), readout.width,
                                "{family} {size} {vram} {state}");
                            for (v, width) in &readout.cells { assert!(fonts.width(PX, v) <= *width); }
                            assert_eq!(
                                readout.cells.iter().map(|(_, w)| w).sum::<i32>()
                                    + (readout.cells.len() - 1) as i32 * readout.separator,
                                readout.width,
                            );
                            let x = 7;
                            let ww = x + readout.width + 12;
                            let mut pixels = vec![0x0u32; (ww * H) as usize];
                            let mut icons = crate::icons::Icons::new("");
                            let mut ui = Ui { cv: Canvas::new(&mut pixels, ww, H), f: &mut fonts, ic: &mut icons,
                                t: crate::theme::Theme::new(0x779ebd, 0.0, 0.0, 0.0, 0.0, false),
                                zones: vec![], ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr };
                            readout.draw(&mut ui, x, C(0xffffffff));
                            drop(ui);
                            let end = pixels.chunks_exact(ww as usize)
                                .filter_map(|line| line.iter().rposition(|&p| p != 0))
                                .max().unwrap() as i32;
                            assert!((x + readout.width - 2..x + readout.width).contains(&end),
                                "{family} {size} {vram} state {state}: right ink {end}, end {}", x + readout.width);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn formatting_selected_and_missing_metrics() {
        let gpu_text = |cfg: &Settings, s: &crate::sys::Sys| {
            gpu_readout(cfg, s, |v| v.chars().count() as i32).cells.into_iter()
                .map(|(text, _)| text).collect::<Vec<_>>().join(GPU_SEPARATOR)
        };
        let mut cfg = Settings::default();
        let mut s = crate::sys::Sys::default();
        s.gpu_load = 0.37;
        s.gpu_temp = 54.0;
        s.gpu_load_valid = true;
        s.gpu_temp_valid = true;
        s.gpu_vram_used = Some(2048);
        s.gpu_vram_total = Some(8192);
        assert_eq!(gpu_text(&cfg, &s), "37%");
        cfg.gpu_show_temp = true;
        cfg.gpu_vram = "used".into();
        assert_eq!(gpu_text(&cfg, &s), "37% | 54°C | 2048MiB");
        cfg.gpu_show_load = false;
        cfg.gpu_vram = "total".into();
        assert_eq!(gpu_text(&cfg, &s), "54°C | 2048/8192MiB");
        cfg.gpu_vram = "percent".into();
        assert_eq!(gpu_text(&cfg, &s), "54°C | VRAM 25%");
        s.gpu_vram_total = None;
        s.gpu_temp_valid = false;
        assert_eq!(gpu_text(&cfg, &s), "—°C | VRAM —%");
        cfg.gpu_show_temp = false;
        cfg.gpu_vram = "off".into();
        assert_eq!(gpu_text(&cfg, &s), "");
    }
}
