// Бар: тёмная матовая панель у любого края экрана (bar_pos: верх, низ, слева, справа), тонкая линия
// со стороны стола. Модули и их порядок — в настройках (bar_left / bar_center / bar_right); у бокового
// бара это верх, середина и низ столбца, а каждый модуль рисуется в узком виде (vmodule).
// Боковой бар — по образцу yami (MIT, github.com/Trendorin/yami): bar_reserve, vmodule, rate3.

use crate::app::{App, SKind, State, BAR_H};
use crate::clock::{local_now, RU_DAY};
use crate::config::Settings;
use crate::font::{self, PX};
use crate::gfx::{BoxStyle, RoundBox, C, R};
use crate::icons;
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

/// полоса, в которой живут модули: сам бар бывает выше или ниже (thick), она — по его середине
const H: i32 = BAR_H;

/// просвет между частями раздельного бара, меньше не бывает
const APART: i32 = 10;
/// поле от конца бара до модуля, меньше не бывает: подложка модуля под мышью шире него на 8
const EDGE: i32 = 12;

/// толщина бара: высота лежачего, ширина бокового. У островка своя
pub fn thick(s: &Settings) -> i32 {
    if crate::island::on(s) {
        H
    } else if vert(s) {
        // уже полосы модулей боковой не бывает: числа упёрлись бы в края
        s.num("bar_h").max(H)
    } else {
        s.num("bar_h")
    }
}

/// на сколько полоса модулей отступает от внешнего края бара
fn inset(s: &Settings) -> i32 {
    (thick(s) - H) / 2
}

/// скругление плашки, px: 0 в настройках — капсула
fn round_px(s: &Settings) -> i32 {
    let most = thick(s) / 2;
    match s.num("bar_radius") {
        0 => most,
        r => (r * 3).min(most),
    }
}

/// тень плашки бара (плавает или уже экрана), px
pub const SHADE: i32 = 3;

/// где бар на мониторе длиной ow вдоль своего края (ширина у верхнего и нижнего, высота у бокового):
/// (отступ от своего края, отступ по бокам, толщина поверхности).
/// Якорь — свой край (bar_pos) и оба соседних, длина — отступами по бокам: так бар остаётся первым у niri и не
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
    // раздельный сбоку — островки по всей высоте: верхний у верха, нижний у низа, середина посередине
    // экрана; доля длины на него не действует
    let pc = if split(s) && vert(s) { 100 } else { s.num("bar_width_pc") };
    if strip(s) {
        return (0, 0, thick(s));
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
    // прижатый к нижнему или правому краю: тень ушла бы к краю и оставила щель за баром — без неё
    (m, side, thick(s) + if far(s) && !s.bar_float { 0 } else { SHADE })
}

/// geo для монитора ow×oh: длина вдоль края — ширина или высота, смотря где бар
pub fn geo_on(s: &Settings, ow: i32, oh: i32) -> (i32, i32, i32) {
    geo(s, if vert(s) { oh } else { ow })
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

    #[test]
    fn every_shape_keeps_its_modules_inside_at_any_height() {
        use super::*;
        use crate::{font::Fonts, gfx::Canvas, wm::Wm};
        for tall in [28, 32, 44, 56] {
            for (name, float, split, edge) in
                [("strip", false, false, "top"), ("float", true, false, "top"), ("split", true, true, "bottom"), ("side", false, false, "left")]
            {
                let mut set = Settings::default();
                (set.bar_h, set.bar_float, set.bar_split, set.bar_pos) = (tall, float, split, edge.into());
                set.ws_style = if tall == 44 { "dots" } else { "boxes" }.into();
                set.bar_left = ["launcher", "workspaces", "tasks", "kb"].map(String::from).into();
                set.bar_center = vec!["clock".into()];
                set.bar_right = ["net", "sep", "load", "sep", "notif", "settings", "power", "shade"].map(String::from).into();
                let mut st = State::new(set, Wm::default());
                st.media.title = "Back in the Game".into();
                (st.sys.online, st.sys.wifi) = (true, true);
                st.sys.bat = Some(crate::sys::Bat { pct: 64, ..Default::default() });
                for i in 1..=5u64 {
                    st.wm.ws.push(crate::wm::Ws {
                        id: i, idx: i as u32, output: "t".into(), active: i == 2, focused: i == 2, urgent: i == 4, name: None,
                    });
                }
                for (i, ws) in [(1, 2), (2, 2), (3, 1), (4, 4)] {
                    let title = ["", "Почта", "hikari", "Чат", "Музыка"][i as usize].to_string();
                    st.wm.wins.push(crate::wm::Win { id: i, ws: Some(ws), title, focused: i == 1, ..Default::default() });
                }
                let deep = geo(&st.set, 1200).2;
                assert_eq!(deep - if float { SHADE } else { 0 }, if edge == "left" { tall.max(32) } else { tall }, "{name}");
                let (w, h) = if edge == "left" { (deep, 1200) } else { (1200, deep) };
                let mut f = Fonts::new();
                let mut ic = crate::icons::Icons::new("hicolor");
                let mut buf = vec![0; (w * h) as usize];
                let mut ui = Ui {
                    cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                };
                draw(&mut ui, &st, "t", w, h);
                if split {
                    // тесно от окон, а просветы между частями на месте
                    let mut parts: Vec<R> = ui.zones.iter().filter(|z| z.act == Act::BarBg).map(|z| z.r).collect();
                    parts.sort_by_key(|r| r.x);
                    assert_eq!(parts.len(), 3);
                    assert!(parts.windows(2).all(|p| p[1].x - p[0].right() >= APART), "{parts:?}");
                }
                assert!(ui.zones.iter().any(|z| z.act == Act::Popup("control")), "{name} {tall}");
                for z in &ui.zones {
                    assert!(z.r.right() > 0 && z.r.bottom() > 0 && z.r.x < w && z.r.y < h, "{name} {:?} {:?}", z.act, z.r);
                }
                if let Ok(dir) = std::env::var("HIKARI_TEST_SHOTS") {
                    let img = image::RgbaImage::from_fn(w as u32, h as u32, |x, y| {
                        let p = buf[(y as i32 * w + x as i32) as usize];
                        image::Rgba([(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8])
                    });
                    img.save(format!("{dir}/bar-{name}-{tall}.png")).unwrap();
                }
            }
        }
    }

    /// Любой край, вид, высота, длина экрана и сколько угодно модулей: у концов поле, части врозь,
    /// модули друг на друга не заходят, а поперёк бара ничего не касается его краёв
    #[test]
    fn nothing_touches_the_edges_or_sticks_out_anywhere() {
        use super::*;
        use crate::{font::Fonts, gfx::Canvas, wm::Wm};
        let few = [&["workspaces"][..], &["clock"], &["net", "shade"]];
        let many = [
            &["launcher", "workspaces", "tasks", "kb", "media", "netspeed", "notif", "walls"][..],
            &["night", "caffeine", "clock", "notif"],
            &["tray", "net", "netspeed", "load", "sep", "vol", "bat", "sep", "kb", "notif", "settings", "power", "shade"],
        ];
        let mut f = Fonts::new();
        let mut ic = crate::icons::Icons::new("hicolor");
        for edge in ["top", "bottom", "left", "right"] {
            for (float, split, pc) in [(false, false, 100), (true, false, 100), (true, false, 50), (false, false, 60), (true, true, 100), (false, true, 100)] {
                for tall in [28, 32, 56] {
                    for long in [420, 1100, 2560] {
                        for (full, groups) in [(false, few), (true, many)] {
                            let mut set = Settings::default();
                            (set.bar_pos, set.bar_float, set.bar_split) = (edge.into(), float, split);
                            (set.bar_width_pc, set.bar_h, set.bar_pad_l, set.bar_pad_r, set.bar_mid) = (pc, tall, 0, 0, 0);
                            let own = |i: usize| groups[i].iter().map(|m| m.to_string()).collect::<Vec<_>>();
                            (set.bar_left, set.bar_center, set.bar_right) = (own(0), own(1), own(2));
                            let mut st = State::new(set, Wm::default());
                            st.media.title = "Очень длинное название песни, которой не место в баре".into();
                            (st.sys.online, st.sys.wifi) = (true, true);
                            st.sys.bat = Some(crate::sys::Bat { pct: 100, plugged: true, ..Default::default() });
                            (st.sys.cpu, st.sys.mem) = (1.0, 1.0);
                            for i in 1..=6u64 {
                                let ws = crate::wm::Ws { id: i, idx: i as u32, output: "t".into(), active: i == 2, focused: i == 2, urgent: i == 4, name: None };
                                st.wm.ws.push(ws);
                                st.wm.wins.push(crate::wm::Win { id: i, ws: Some(2), title: format!("Окно {i}"), focused: i == 1, ..Default::default() });
                                st.wm.wins.push(crate::wm::Win { id: 10 + i, ws: Some(i), title: "x".into(), ..Default::default() });
                            }
                            let side = vert(&st.set);
                            let own = thick(&st.set);
                            let (_, margin, deep) = geo(&st.set, long);
                            let len = long - 2 * margin;
                            let (w, h) = if side { (deep, len) } else { (len, deep) };
                            let mut paint = |st: &State| {
                                let mut buf = vec![0; (w * h) as usize];
                                let mut ui = Ui {
                                    cv: Canvas::new(&mut buf, w, h), f: &mut f, ic: &mut ic, t: st.t, zones: vec![],
                                    ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
                                };
                                draw(&mut ui, st, "t", w, h);
                                let z: Vec<(Act, R)> = ui.zones.into_iter().map(|z| (z.act, z.r)).collect();
                                (buf, z)
                            };
                            // все подложки сразу: шире модуля бар ничего не рисует
                            st.popup = Some(crate::app::Popup { kind: "control", out: "t".into() });
                            let what = format!("{edge} float={float} split={split} {pc}% h={tall} long={long} full={full}");
                            let (buf, zones) = paint(&st);
                            let span = |r: &R| if side { (r.y, r.bottom()) } else { (r.x, r.right()) };
                            let mut plates: Vec<(i32, i32)> = zones.iter().filter(|z| z.0 == Act::BarBg).map(|z| span(&z.1)).collect();
                            plates.sort();
                            assert!(plates.windows(2).all(|p| p[1].0 - p[0].1 >= APART), "части сошлись: {what} {plates:?}");
                            let mut mods: Vec<(i32, i32, &Act)> =
                                zones.iter().filter(|z| z.0 != Act::BarBg).map(|z| (span(&z.1).0, span(&z.1).1, &z.0)).collect();
                            mods.sort_by_key(|m| (m.0, m.1));
                            // зоны крайних — до самого края, подложки их туда не доходят
                            let ends = plates.last().unwrap().1;
                            if long == 2560 && !full {
                                assert_eq!((mods[0].0, mods.iter().map(|m| m.1).max()), (0, Some(ends)), "зона не до края: {what}");
                            }
                            for (a, b, act) in &mods {
                                let inside = plates.iter().any(|p| (*a >= p.0 + 2 || *a == 0) && (*b <= p.1 - 2 || *b == ends));
                                assert!(inside, "у самого края: {what} {act:?} {a}..{b} в {plates:?}");
                            }
                            // подложки соседей могут соприкасаться краями, но не сами модули
                            for m in mods.windows(2) {
                                assert!(m[1].0 >= m[0].1 - 16, "наехали: {what} {:?} и {:?}", m[0], m[1]);
                            }
                            // шторку без её кнопки мышью не открыть: в тесноте уходят другие
                            assert!(mods.iter().any(|m| *m.2 == Act::Popup("control")), "{what}");
                            // на просторном экране ничего не спрятано
                            if long == 2560 && !full {
                                assert!(mods.iter().any(|m| *m.2 == Act::Popup("cal")), "{what}");
                            }
                            // поперёк: у самых краёв плашки ни точки сверх пустого бара
                            if !split {
                                for l in [&mut st.set.bar_left, &mut st.set.bar_center, &mut st.set.bar_right] {
                                    l.clear();
                                }
                                let bare = paint(&st).0;
                                for d in [0, own - 1] {
                                    for p in 0..len {
                                        let i = if side { p * w + d } else { d * w + p } as usize;
                                        assert_eq!(buf[i], bare[i], "вылезло за край: {what} {p}/{d}");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn side_edges() {
        let mut s = crate::config::Settings::default();
        s.bar_pos = "left".into();
        assert!(super::vert(&s));
        // левый плоский — вплотную, правый прижатый — без тени к краю
        assert_eq!(super::geo(&s, 1080), (0, 0, super::H));
        s.bar_pos = "right".into();
        s.bar_width_pc = 60;
        assert_eq!(super::geo(&s, 1080).2, super::H);
        s.bar_float = true;
        assert_eq!(super::geo(&s, 1080).2, super::H + super::SHADE);
        // островок — только сверху или снизу
        s.bar_island = true;
        assert!(!super::vert(&s));
    }

    #[test]
    fn rate_fits_three_signs() {
        use super::rate3;
        assert_eq!(rate3(0.0), "0K");
        assert_eq!(rate3(596.0 * 1024.0), ".6M");
        assert_eq!(rate3(12.0 * 1048576.0), "12M");
        for b in [0.0, 1e3, 1e5, 101_900.0, 1e6, 1e7, 1.04e8, 1e9, 1e11] {
            assert!(rate3(b).chars().count() <= 3, "{b} → {}", rate3(b));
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

/// бар у левого или правого края: столбец модулей. Островок — только сверху или снизу
pub fn vert(s: &Settings) -> bool {
    !crate::island::on(s) && matches!(s.bar_pos.as_str(), "left" | "right")
}

/// край экрана бара: top, bottom, left или right (у островка — его край)
pub fn edge(s: &Settings) -> &'static str {
    if crate::island::on(s) {
        return if low(s) { "bottom" } else { "top" };
    }
    match s.bar_pos.as_str() {
        "bottom" => "bottom",
        "left" => "left",
        "right" => "right",
        _ => "top",
    }
}

/// нижний или правый бар: тень плашки (вправо и вниз) легла бы между ней и краем экрана
fn far(s: &Settings) -> bool {
    matches!(edge(s), "bottom" | "right")
}

/// края экрана для бара: значение, подпись
pub const EDGES: [(&str, &str); 4] = [
    ("top", "сверху"),
    ("bottom", "снизу"),
    ("left", "слева"),
    ("right", "справа"),
];

/// какие углы плашки скруглены (левый верх, правый верх, левый низ, правый низ): у края экрана —
/// прямые, пока бар не плавает
fn corners(s: &Settings) -> [bool; 4] {
    let f = s.bar_float;
    match edge(s) {
        "bottom" => [true, true, f, f],
        "left" => [f, true, f, true],
        "right" => [true, f, true, f],
        _ => [f, f, true, true],
    }
}

/// бар — полоса во всю ширину вплотную к краю (не плашка)
pub fn strip(s: &Settings) -> bool {
    !crate::island::on(s) && !s.bar_float && (s.num("bar_width_pc") >= 100 || (split(s) && vert(s)))
}

/// «раздельный»: левая, средняя и правая части — отдельные плашки (островку не нужен)
pub fn split(s: &Settings) -> bool {
    s.bar_split && !crate::island::on(s)
}

/// плашка одной части раздельного бара: у края экрана — вплотную и без тени, иначе как плашка
fn plate(ui: &mut Ui, set: &Settings, r: R) {
    let t = ui.t;
    let flush = strip(set) || (far(set) && !set.bar_float);
    let shadow = if flush { 0 } else { SHADE };
    // без рамки: края плашки держит скругление
    let shape = RoundBox { cell: 2, rad: round_px(set) / 3, corners: corners(set), fill: t.glass_panel(), outline: CLEAR, shadow };
    ui.cv.round_box(r, &shape);
}

/// скругление плашки для полки: из него она раздувается и в него же садится
fn rest_round(s: &Settings) -> i32 {
    round_px(s).clamp(2, H / 2)
}

/// подложка модуля под мышью или с открытым окошком
fn hot_plate(ui: &mut Ui, r: R) {
    let c = ui.t.surface_hi.alpha(1.0);
    crate::ctlpanel::blob(ui, r, r.w.min(r.h) / 2, c);
}

/// Светлеет ли модуль целиком и насколько подложка шире него; второе — его окошко. Столы, трей, окна
/// и новые модули подсвечивают свои части сами
fn hot_of(m: &str) -> Option<(i32, &'static str)> {
    Some(match m {
        "flow" => (2, "flow"),
        "launcher" | "settings" | "power" => (1, ""),
        "net" | "netspeed" => (8, "net"),
        "bt" => (8, "bt"),
        "bat" => (8, "bat"),
        "cpu" | "ram" | "temp" | "gpu" | "disk" | "fan" => (8, "sys"),
        "vol" => (8, "sound"),
        "media" => (8, "media"),
        "clock" => (6, "cal"),
        "notif" => (8, "cal"),
        "kb" | "night" | "caffeine" | "walls" | "wallhaven" => (8, ""),
        "privacy_hidden" => (8, "hidden"),
        _ => return None,
    })
}

/// бар; у островка — где ловить мышь (вне плашки клики идут насквозь)
pub fn draw(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) -> Option<R> {
    let t = ui.t;
    let set = &st.set;
    // нижний бар с полкой лежит у дна поверхности, а не у её верха (shelf.rs)
    let by = ui.cv.oy;
    if crate::island::on(set) {
        return Some(crate::island::draw_bar(ui, st, out, w, h));
    }
    if vert(set) {
        draw_v(ui, st, out, w, h);
        return None;
    }
    let (th, off) = (thick(set), inset(set));
    let split = split(set);
    let w = if split {
        // «раздельный»: фон у каждой части свой — рисуется ниже, когда известны их ширины
        w - if strip(set) || (low(set) && !set.bar_float) {
            0
        } else {
            SHADE
        }
    } else if strip(set) {
        ui.cv.blur_rect(R::new(0, 0, w, th), 0);
        ui.cv.fill(R::new(0, 0, w, th), t.glass_panel());
        w
    } else {
        // прижатая к нижнему краю — без тени, вплотную к краю
        let pw = w - if low(set) && !set.bar_float { 0 } else { SHADE };
        plate(ui, set, R::new(0, 0, pw, th));
        pw
    };

    // весь бар: ПКМ — панель управления; модули ложатся сверху своими зонами
    if !split {
        ui.zone(R::new(0, 0, w, th), Act::BarBg, Cur::Default);
    }
    // наведение — по одной горизонтали: курсор у самого края экрана (или на тени) подсвечивает
    // модуль так же, как посередине; зоны растянуты на всю высоту в конце
    if let Some((px, _)) = ui.ptr {
        ui.ptr = Some((px, (by + off + (H - 1) / 2) as f64));
    }
    // модули — по середине толщины; зоны всё равно во всю высоту
    ui.cv.oy = by + off;
    let mut mid = set.num("bar_mid");
    let (mut pad_l, mut pad_r) = (set.num("bar_pad_l"), set.num("bar_pad_r"));
    (pad_l, pad_r) = (pad_l.max(EDGE), pad_r.max(EDGE));
    if split {
        // модули соседних частей разделяют поля обеих плашек и просвет между ними
        mid = mid.max(2 * pad_l.max(pad_r) + APART);
    } else if !strip(set) {
        // крайний модуль не заходит на скругление
        pad_l = pad_l.max(round_px(set) * 3 / 4);
        pad_r = pad_r.max(round_px(set) * 3 / 4);
    }
    // у самого края экрана подсвечивается крайний модуль: зона его доходит дотуда
    if let Some((px, py)) = ui.ptr {
        ui.ptr = Some((ends(px, w, set, pad_l, pad_r), py));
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
    // не влезает — лишние модули прячутся целиком: ничего не обрезано и не наезжает
    let own = rec + rec_gap(true);
    let (l_mods, r_mods) = share(&set.bar_left, &set.bar_right, w - pad_l - pad_r - own, mid, |l, g| {
        row(ui, st, out, &mut l.iter(), 0, 1, false, tw(g, tw_now))
    });
    let left_end = row(
        ui,
        st,
        out,
        &mut l_mods.iter(),
        pad_l,
        1,
        false,
        tw(0, tw_now),
    );
    let right_modules = row(
        ui,
        st,
        out,
        &mut r_mods.iter().rev(),
        w - pad_r,
        -1,
        false,
        tw(2, tw_now),
    );

    // запись экрана: «стоп» — в начале правой группы, модули от него не сдвигаются. Правые модули
    // заняли больше ширины бара — остаётся у левого края поверх них, чтобы запись можно было остановить
    let right_start = right_modules - rec - rec_gap(right_modules < w - pad_r);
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
    let c_mods = middle_of(&set.bar_center, x1 - x0, |l| row(ui, st, out, &mut l.iter(), 0, 1, false, ctw));
    let gw = row(ui, st, out, &mut c_mods.iter(), 0, 1, false, ctw);
    // по центру бара, как часы в большинстве шеллов; длинная левая группа (трек в «музыке»)
    // сдвигает середину ровно настолько, чтобы не наехать
    let clock_at = c_mods.iter().position(|m| m == "clock");
    let cx = match (set.bar_center_align.as_str(), clock_at) {
        // часы ровно по центру бара, модули до них — левее, после — правее
        ("clock", Some(ci)) => {
            let upto = row(ui, st, out, &mut c_mods[..=ci].iter(), 0, 1, false, ctw);
            let clock_w = row(ui, st, out, &mut c_mods[ci..=ci].iter(), 0, 1, false, ctw);
            let before = upto - clock_w;
            (w / 2 - clock_w / 2 - before).clamp(x0, (x1 - gw).max(x0))
        }
        _ => (w / 2 - gw / 2).clamp(x0, (x1 - gw).max(x0)),
    };
    // место от середины до конца бара; «стоп» записи остаётся на виду
    let ends = if split { 2 * pad_l.max(pad_r) } else { pad_l.max(pad_r) };
    let pc = (pad_l + pad_r) / 2;
    let plate_l = (cx - pc).max(if left_end > pad_l { left_end + pad_l + APART } else { 0 });
    let plate_r = (cx + gw + pc).min(if right_start < w - pad_r { right_start - pad_r - APART } else { w });
    let middle = if gw > 0 { (plate_l, plate_r) } else { (w / 2, w / 2) };
    st.shelf.sit(out, middle, w, w / 2 - ends - rec - 4, rest_round(set));
    // открыта полка: модули, что заходят на её место, уезжают вместе со средними
    let (left_all, right_all) = (left_end, right_modules);
    let (mut left_end, mut right_modules, mut right_start) = (left_end, right_modules, right_start);
    if let Some(hole) = st.shelf.hole(out) {
        let (l, r) = (l_mods, r_mods);
        let lim = w / 2 - hole;
        let end = |n: usize| row(ui, st, out, &mut l[..n].iter(), pad_l, 1, false, tw(0, tw_now));
        left_end = fits(l.len(), lim - if split { pad_l } else { 0 }, end);
        let lim = w / 2 + hole + if split { pad_r } else { 0 };
        let end = |n: usize| {
            let x = row(ui, st, out, &mut r.iter().rev().take(n), w - pad_r, -1, false, tw(2, tw_now));
            rec + rec_gap(x < w - pad_r) - x
        };
        right_start = -fits(r.len(), -lim, end);
        right_modules = right_start + rec;
        right_modules += rec_gap(right_modules < w - pad_r);
    }
    // докуда видны группы, пока модули уезжают и возвращаются
    let (mut left_vis, mut right_vis, mut start_vis) = (left_all, right_all, right_start);
    if st.shelf.hole(out).is_some() {
        if split {
            left_vis = st.shelf.regrow(left_end, left_all, |from, _| w / 2 + from - 2 - pad_l);
        }
        if split || rec > 0 {
            let own = rec + rec_gap(true);
            let stop = |_, to: i32| if split { w / 2 + to + 2 + pad_r + own } else { 0 };
            right_vis = st.shelf.regrow(right_modules, right_all, stop);
            start_vis = right_vis - rec - rec_gap(right_vis < w - pad_r);
        }
    }
    let rec_x = start_vis.max(0);
    if split {
        // плашки частей; пустая часть — без плашки. Поля внутри — как у краёв бара
        let mut parts = vec![];
        if left_vis > pad_l {
            parts.push(R::new(0, 0, left_vis + pad_l, th));
        }
        // место средней плашки — полке: открытая раздувает её сама (shelf.rs)
        if gw > 0 && st.shelf.hole(out).is_none() {
            parts.push(R::new(plate_l, 0, (plate_r - plate_l).max(0), th));
        }
        if start_vis < w - pad_r {
            let l = start_vis - pad_r;
            parts.push(R::new(l, 0, w - l, th));
        }
        let oy = ui.cv.oy;
        ui.cv.oy = by;
        for p in parts {
            plate(ui, set, p);
            ui.zone(p, Act::BarBg, Cur::Default);
        }
        ui.cv.oy = oy;
    }
    // ряд целиком; ушедшая под полку часть — отдельно, со сдвигом
    let mut side = |keep: R, gone: R, cut: bool, right: bool| {
        let draw = |ui: &mut Ui| {
            if right {
                row(ui, st, out, &mut r_mods.iter().rev(), w - pad_r, -1, true, tw(2, tw_now));
            } else {
                row(ui, st, out, &mut l_mods.iter(), pad_l, 1, true, tw(0, tw_now));
            }
        };
        if !cut {
            return draw(ui);
        }
        ui.cv.push_clip(keep);
        draw(ui);
        ui.cv.pop_clip();
        if let Some(dy) = st.shelf.lift(out) {
            let dy = if low(set) { -dy } else { dy };
            ui.cv.push_clip(gone);
            ui.cv.oy += dy;
            draw(ui);
            ui.cv.oy -= dy;
            ui.cv.pop_clip();
        }
    };
    side(R::new(0, -H, left_end + 1, 3 * H), R::new(left_end + 1, 0, (left_vis - left_end - 1).max(0), H), left_end < left_all, false);
    side(
        R::new(right_modules - 1, -H, w - right_modules + 1 + SHADE, 3 * H),
        R::new(right_vis, 0, (right_modules - 1 - right_vis).max(0), H),
        right_modules > right_all,
        true,
    );
    if let Some(label) = recording {
        crate::record::stop_button(ui, R::new(rec_x, 0, rec.min(w - rec_x), H - 1), &label);
    }
    let deep = st.shelf.floor(out);
    ui.cv.push_clip(R::new(x0, if low(set) { H - deep } else { 0 }, (x1 - x0).max(0), deep));
    // открыта полка — середина уезжает за край экрана, уступая место файлам
    if let Some(dy) = st.shelf.lift(out) {
        let dy = if low(set) { -dy } else { dy };
        ui.cv.oy += dy;
        row(ui, st, out, &mut c_mods.iter(), cx, 1, true, ctw);
        ui.cv.oy -= dy;
    }
    ui.anim |= st.shelf.live(out);
    ui.cv.pop_clip();
    // модули ловят мышь на всю высоту бара — и у самого края экрана, и на нижней линии;
    // рисуются они как раньше, растягиваются только зоны
    for z in ui.zones.iter_mut().filter(|z| z.act != Act::BarBg) {
        z.r = R::new(z.r.x, by, z.r.w, th + SHADE);
    }
    reach(ui, false, w, left_vis > pad_l, start_vis < w - pad_r);
    ui.cv.oy = by;
    None
}

/// указатель на поле у края бара — всё равно что на крайнем модуле
fn ends(p: f64, len: i32, set: &Settings, a: i32, b: i32) -> f64 {
    let p = if set.bar_left.is_empty() { p } else { p.max(f64::from(a + 1)) };
    if set.bar_right.is_empty() { p } else { p.min(f64::from(len - b - 2)) }
}

/// зоны крайних модулей — до самых концов бара: поле у края экрана тоже их
fn reach(ui: &mut Ui, tall: bool, len: i32, first: bool, last: bool) {
    let span = |r: &R| if tall { (r.y, r.bottom()) } else { (r.x, r.right()) };
    let set = |r: &mut R, a: i32, b: i32| {
        if tall {
            (r.y, r.h) = (a, b - a);
        } else {
            (r.x, r.w) = (a, b - a);
        }
    };
    let mods = || |z: &&mut crate::ui::Zone| z.act != Act::BarBg && !z.r.empty();
    if first {
        if let Some(z) = ui.zones.iter_mut().filter(mods()).min_by_key(|z| span(&z.r).0) {
            let b = span(&z.r).1;
            set(&mut z.r, 0, b);
        }
    }
    if last {
        if let Some(z) = ui.zones.iter_mut().filter(mods()).max_by_key(|z| span(&z.r).1) {
            let a = span(&z.r).0;
            set(&mut z.r, a, len);
        }
    }
}

/// Кому из крайних групп сколько модулей оставить, чтобы они разошлись на room с просветом gap. Каждой
/// положена половина, а чего одна не заняла — другой. Уходят дальние от своего края
fn share<'a>(
    left: &'a [String],
    right: &'a [String],
    room: i32,
    gap: i32,
    mut len: impl FnMut(&[String], usize) -> i32,
) -> (&'a [String], &'a [String]) {
    let (l, r) = (len(left, 0), len(right, 2));
    if l + r + if l > 0 && r > 0 { gap } else { 0 } <= room {
        return (left, right);
    }
    let half = ((room - gap) / 2).max(0);
    let lim_l = half.max(room - gap - r);
    let mut n = left.len();
    while n > 0 && len(&left[..n], 0) > lim_l {
        n -= 1;
    }
    let left = &left[..n];
    let used = len(left, 0);
    let lim_r = room - if used > 0 { used + gap } else { 0 };
    let mut k = 0;
    while k < right.len() && len(&right[k..], 2) > lim_r {
        k += 1;
    }
    (left, &right[k..])
}

/// Что оставить в середине: всё, что влезло; тесно — часы, ради них туда и смотрят, иначе первые
fn middle_of(list: &[String], room: i32, mut len: impl FnMut(&[String]) -> i32) -> &[String] {
    if len(list) <= room {
        return list;
    }
    if let Some(i) = list.iter().position(|m| m == "clock") {
        if len(&list[i..=i]) <= room {
            return &list[i..=i];
        }
    }
    let mut n = list.len();
    while n > 0 && len(&list[..n]) > room {
        n -= 1;
    }
    &list[..n]
}

/// край группы, если оставить столько первых модулей, сколько кончается не дальше lim (end — край
/// первых n)
fn fits(n: usize, lim: i32, mut end: impl FnMut(usize) -> i32) -> i32 {
    for k in (1..=n).rev() {
        let e = end(k);
        if e <= lim {
            return e;
        }
    }
    end(0)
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
                if let Some((over, own)) = hot_of(m) {
                    let r = R::new(mx - over, 3, mw + 2 * over, H - 7);
                    if ui.hover(r) || !own.is_empty() && st.popup_is(own) {
                        hot_plate(ui, r);
                    }
                }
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
        "line" => ui.cv.fill(R::new(cx, 9, 1, H - 19), c),
        "blocks" => {
            for i in -1..=1 {
                crate::ctlpanel::blob(ui, R::new(cx - 1, (H - 1) / 2 - 1 + i * 6, 3, 3), 1, c);
            }
        }
        "gap" => {}
        _ => ui.cv.sep(cx, (H - 1) / 2, c),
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

/// красная точка «требует внимания» (срочное окно на столе)
fn attention(ui: &mut Ui, x: i32, y: i32) {
    let c = ui.t.alert;
    crate::ctlpanel::blob(ui, R::new(x, y, 6, 6), 3, c);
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

/// Столы точками: пустой — тусклая, с окнами — светлее, активный — вытянут в капсулу, она перетекает
/// от прошлого к новому; в обзоре тоньше
pub(crate) fn workspace_dots(
    ui: &mut Ui,
    st: &State,
    out: &str,
    list: &[crate::wm::Ws],
    x: i32,
    cy: i32,
) {
    ws_dots(ui, st, out, list, x, cy, false);
}

/// точка, просвет между ними и на сколько активная длиннее
const DOT: i32 = 7;
const DOT_GAP: i32 = 8;
const DOT_LONG: i32 = 15;

fn dots_len(n: usize) -> i32 {
    if n == 0 { 0 } else { n as i32 * (DOT + DOT_GAP) - DOT_GAP + DOT_LONG }
}

/// от (x, cy) в ряд; down — столбиком у бокового бара: тогда x — середина, cy — верх
fn ws_dots(ui: &mut Ui, st: &State, out: &str, list: &[crate::wm::Ws], x: i32, cy: i32, down: bool) {
    let t = ui.t;
    let active = list.iter().find(|w| w.active).map_or(0, |w| w.id);
    // у каждого монитора свой активный стол: общий таймер перезапускался бы на каждом кадре
    let mut animations = st.ws_anim.borrow_mut();
    let (mut cur, mut prev, mut at) = animations.get(out).copied().unwrap_or((0, 0, st.started));
    if active != cur {
        (prev, cur, at) = (cur, active, std::time::Instant::now());
        animations.insert(out.to_owned(), (cur, prev, at));
    }
    let k = if st.animations() {
        crate::btsheet::ease(at, 0.24 * st.set.anim_speed.max(0.1))
    } else {
        1.0
    };
    ui.anim |= k < 1.0;
    let (ov, moving) = ov_k(st, out);
    ui.anim |= moving;
    let thin = DOT - (3.0 * ov).round() as i32;
    let mut p = 0.0f32;
    for ws in list {
        let grow = if ws.id == cur {
            k
        } else if ws.id == prev {
            1.0 - k
        } else {
            0.0
        };
        let long = DOT as f32 + DOT_LONG as f32 * grow;
        let (a, b) = (p.round() as i32, (p + long).round() as i32);
        p += long + DOT_GAP as f32;
        let half = DOT_GAP / 2;
        let (r, hit) = if down {
            (R::new(x - thin / 2, cy + a, thin, b - a), R::new(x - 11, cy + a - half, 22, b - a + DOT_GAP))
        } else {
            (R::new(x + a, cy - thin / 2, b - a, thin), R::new(x + a - half, cy - 11, b - a + DOT_GAP, 22))
        };
        let base = if ui.hover(hit) {
            t.text
        } else if st.wm.has_windows(ws.id) {
            t.text_dim
        } else {
            t.dim
        };
        let c = if ws.urgent && !ws.active { t.alert } else { base.lerp(t.red, grow) };
        crate::ctlpanel::blob(ui, r, thin / 2, c);
        ui.zone(hit, Act::Ws(ws.id), Cur::Pointer);
    }
}

/// столы номерами: кружок активного перетекает к новому; cells — их места
fn ws_nums(ui: &mut Ui, st: &State, out: &str, list: &[crate::wm::Ws], cells: &[R], down: bool) {
    let t = ui.t;
    let Some(first) = cells.first().copied() else { return };
    let spans: Vec<(i32, i32)> = cells.iter().map(|c| if down { (c.y, c.bottom()) } else { (c.x, c.right()) }).collect();
    let base = if down { first.y } else { first.x };
    let now = list.iter().position(|w| w.active);
    for (ws, r) in list.iter().zip(cells) {
        if !ws.active && ui.hover(*r) {
            hot_plate(ui, *r);
        }
    }
    let (ov, moving) = ov_k(st, out);
    ui.anim |= moving;
    if let Some((lo, hi)) = crate::glide::band(ui, st, &format!("ws-{out}"), base, &spans, now) {
        let r = if down { R::new(first.x, lo, first.w, hi - lo) } else { R::new(lo, first.y, hi - lo, first.h) };
        // в обзоре кружок становится кольцом: выбран, но не открыт
        crate::ctlpanel::blob(ui, r, r.w.min(r.h) / 2, t.red.lerp(t.dim, ov));
    }
    for (ws, r) in list.iter().zip(cells) {
        let c = if ws.active {
            t.on_accent.lerp(t.text_hi, ov)
        } else if st.wm.has_windows(ws.id) {
            t.text
        } else {
            t.text_faint
        };
        // номер — позиция стола, как у Mod+N (focus-workspace N)
        ui.text_center(PX, *r, &ws.idx.to_string(), c);
        if ws.urgent && !ws.active {
            attention(ui, r.right() - 7, r.y);
        }
        ui.zone(*r, Act::Ws(ws.id), Cur::Pointer);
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
        crate::status::ID => crate::status::module(ui, st, x, H, measure),
        crate::loadmod::ID => crate::loadmod::module(ui, st, x, H, measure),
        "flow" => {
            if !measure {
                let r = R::new(x, 0, 24, H - 1);
                let color = if ui.hover(r) { t.red } else { t.text };
                ui.cv.icon_px("faders", x + 5 - 1, cy - 8, 16, color);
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
                ui.cv.icon_px("grid", x + 4, cy - 9, 18, if hov { t.text_hi } else { t.text });
                ui.zone(r, Act::Launcher, Cur::Pointer);
            }
            26
        }
        "workspaces" => {
            let list = st.wm.bar_ws(out);
            let dots = st.set.ws_style == "dots";
            let w = if dots { dots_len(list.len()) } else { (list.len() as i32 * 26 - 2).max(0) };
            if measure {
                return w;
            }
            if dots {
                workspace_dots(ui, st, out, &list, x, cy);
            } else {
                let cells: Vec<R> = (0..list.len() as i32).map(|i| R::new(x + i * 26, cy - 12, 24, 24)).collect();
                ws_nums(ui, st, out, &list, &cells, false);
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
                    hot_plate(ui, r);
                }
                ui.cv.icon_px(if open { "up" } else { "down" }, ix + 4 - 1, cy - 8, 16,
                    if hov || open { t.text_hi } else { t.text_dim },
                );
                if rest.iter().any(|i| i.status == "NeedsAttention") {
                    attention(ui, ix + 16, cy - 10);
                }
                ui.zone(r, Act::Popup("tray"), Cur::Pointer);
                ix += 22 + if icons.is_empty() { 0 } else { 2 };
            }
            for it in &icons {
                let r = R::new(ix, cy - 11, 22, 22);
                if ui.hover(r) {
                    hot_plate(ui, r);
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
                    t.alert
                } else if hov {
                    t.text_hi
                } else {
                    t.text
                };
                ui.cv
                    .icon_px(if wifi { "wifi" } else { "lan" }, x - 1, cy - 8, 16, c);
                if off {
                    ui.text_in(PX, R::new(x + 20, 0, w, H - 1), "нет сети", t.alert);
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
                ui.cv.icon_px("bt", x - 1, cy - 8, 16, c);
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
            let w = crate::status::BAT + 6 + ui.w(PX, &txt);
            if measure {
                return w;
            }
            let r = R::new(x - 2, 0, w + 4, H - 1);
            let low = bat.pct <= 15 && !bat.charging && !bat.plugged;
            let ink = if low { t.alert } else { t.text_hi };
            crate::status::battery(ui, x, cy, &bat, ink, t.bg);
            ui.text_in(PX, R::new(x + crate::status::BAT + 6, 0, w, H - 1), &txt, ink);
            ui.zone(r, Act::Popup("bat"), Cur::Pointer);
            w
        }
        "kb" => {
            let s = st.wm.kb_short();
            let s = if s.is_empty() { "??".to_string() } else { s };
            // без рамки, как шестерёнка: рамка — только при наведении и свисает за буквы
            let w = ui.w(PX, &s);
            if !measure {
                let r = R::new(x - 6, 0, w + 12, H - 1);
                let c = if ui.hover(r) { t.text_hi } else { t.text };
                // код раскладки — как есть
                ui.cv.text_in(ui.f, PX, R::new(x, 0, w + 2, H - 1), &s, c);
                ui.zone(r, Act::Kb, Cur::Pointer);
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
                if hot { t.alert } else { t.red },
            );
            ui.text_in(
                PX,
                R::new(x + 9, 0, tw, H - 1),
                &txt,
                if hot {
                    t.alert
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
                ui.cv.icon_px("dev_tv", x - 1, cy - 8, 16, if hov { t.text } else { t.red });
            } else {
                ui.text_in(
                    PX,
                    R::new(x, 0, lw, H - 1),
                    label,
                    if hov { t.text_dim } else { t.text_faint },
                );
            }
            let gx = x + lw + 6;
            let col = if hot { t.alert } else { t.red };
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
                            t.alert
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
            let fg = if hot { t.alert } else { t.text_dim };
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
                ui.cv.icon_px(if a.muted { "mute" } else { "speaker" }, x - 1, cy - 8, 16,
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
                    let all = st.viz_now();
                    let bands: Vec<f32> = (0..5)
                        .map(|i| all.get(i * 4 + 2).copied().unwrap_or(0.0))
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
                // непрочитанные уведомления: точка; при «не беспокоить» — тусклая
                if st.notifs.unread() && !st.popup_is("cal") {
                    let c = if st.quiet() { t.text_faint } else { t.alert };
                    crate::ctlpanel::blob(ui, R::new(x - 4, cy - 2, 5, 5), 2, c);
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
                ui.cv.icon_px(icon, x - 1, cy - 8, 16, c);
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
                let col = if f.critical { t.alert } else { t.red };
                if st.set.fan_style == "graph" {
                    let pts = f.h_pct.tail(24);
                    for (i, p) in pts.iter().enumerate() {
                        let hh = ((p.clamp(0.0, 1.0) * 14.0).round() as i32).max(1);
                        ui.cv.fill(
                            R::new(gx + i as i32 * 2, cy + 7 - hh, 2, hh),
                            if i == pts.len() - 1 {
                                t.alert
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
                    if f.critical { t.alert } else { t.text_dim },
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
                    t.alert
                } else if st.popup_is("fan") || hov {
                    t.text_hi
                } else if f.curve {
                    t.red
                } else {
                    t.text
                };
                ui.cv.icon_px("fan", x - 1, cy - 8, 16, c);
                ui.text_in(
                    PX,
                    R::new(x + 19, 0, w - 19, H - 1),
                    &txt,
                    if f.critical { t.alert } else { t.text },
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
                let open = st.modal == Some(crate::app::Modal::Walls)
                    && st.walls_anchored
                    && st.walls.web == (m == "wallhaven");
                let c = if open {
                    t.red
                } else if ui.hover(r) {
                    t.text_hi
                } else {
                    t.text_dim
                };
                ui.cv.icon_px(if m == "walls" { "image" } else { "cloud" }, x - 1, cy - 8, 16,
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
                ui.cv.icon_px(icon, x - 1, cy - 8, 16, crate::privacy::RED);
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
                ui.cv.icon_px("screen", x - 1, cy - 8, 16,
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
                ui.cv.icon_px("lock", x - 1, cy - 8, 16, c);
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
                    .icon_px(if quiet { "bellx" } else { "bell" }, x - 1, cy - 8, 16, c);
                if n > 0 {
                    ui.text_in(PX, R::new(x + 18, 0, 30, H - 1), &n.to_string(), t.text);
                }
                ui.zone(r, Act::Popup("cal"), Cur::Pointer);
            }
            w
        }
        "settings" | "power" => {
            if !measure {
                let (icon, on, act) = if m == "settings" {
                    ("gear", st.settings_shown, Act::Settings)
                } else {
                    ("power", st.modal == Some(crate::app::Modal::Power), Act::Power)
                };
                let r = R::new(x, 0, 26, H - 1);
                let c = if on || ui.hover(r) { t.text_hi } else { t.text };
                ui.cv.icon_px(icon, x + 4, cy - 9, 18, c);
                ui.zone(r, act, Cur::Pointer);
            }
            26
        }
        _ => 0,
    }
}

// ── боковой бар ──────────────────────────────────────────────────────────────
// Столбец толщиной H: левая группа сверху, правая снизу, середина по центру. Ширина модулей одна
// (W), высота своя; числа без единиц, где они не влезают, часы — часами над минутами.

/// ширина содержимого столбца (рамка или линия со стороны стола — вне её)
const W: i32 = H - 1;

/// x содержимого: у плашки и у правой полосы рамка (линия) слева — сдвиг на 1 px, как oy у
/// верхнего бара
fn vx(s: &Settings) -> i32 {
    inset(s) + (strip(s) && s.bar_pos == "right") as i32
}

/// боковой бар: поверхность w×h (w — толщина с тенью), фон и три группы модулей сверху вниз
fn draw_v(ui: &mut Ui, st: &State, out: &str, w: i32, h: i32) {
    let t = ui.t;
    let set = &st.set;
    let split = split(set);
    let right = set.bar_pos == "right";
    let flush = strip(set) || (far(set) && !set.bar_float);
    // длина плашки: тень — снизу и сбоку, поверхность длиннее на неё
    let len = if flush { h } else { h - SHADE };
    let _ = w;
    let deep_all = thick(set);
    let bx = ui.cv.ox;
    if split {
        // фон у каждой части свой — ниже, когда известны их высоты
    } else if strip(set) {
        ui.cv.blur_rect(R::new(0, 0, deep_all, len), 0);
        ui.cv.fill(R::new(0, 0, deep_all, len), t.glass_panel());
    } else {
        plate(ui, set, R::new(0, 0, deep_all, len));
    }
    if !split {
        ui.zone(R::new(0, 0, deep_all, len), Act::BarBg, Cur::Default);
    }
    let x0 = vx(set);
    // наведение — по одной вертикали: курсор у самого края экрана (или на тени) подсвечивает модуль
    // так же, как посередине; зоны растянуты на всю толщину в конце
    if let Some((_, py)) = ui.ptr {
        ui.ptr = Some(((bx + x0 + W / 2) as f64, py));
    }
    let mut mid = set.num("bar_mid");
    let (mut pad_t, mut pad_b) = (set.num("bar_pad_l"), set.num("bar_pad_r"));
    (pad_t, pad_b) = (pad_t.max(EDGE), pad_b.max(EDGE));
    if split {
        mid = mid.max(2 * pad_t.max(pad_b) + APART);
    } else if !strip(set) {
        pad_t = pad_t.max(round_px(set) * 3 / 4);
        pad_b = pad_b.max(round_px(set) * 3 / 4);
    }
    if let Some((px, py)) = ui.ptr {
        ui.ptr = Some((px, ends(py, len, set, pad_t, pad_b)));
    }
    // окна стола сжимаются, как у верхнего бара: сначала все группы без них, остаток — им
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
    // запись экрана: «стоп» — в начале нижней группы, как у верхнего бара в начале правой
    let rec = st.record_bar_label().is_some();
    let rec_h = if rec { VSTOP } else { 0 };
    let rec_gap = |have: bool| if rec && have { set.num("bar_gap") } else { 0 };
    let th = |g: usize, full: i32| if g == at { full } else { 0 };
    let nat = vtasks_h(st, out, i32::MAX);
    let need = |ui: &mut Ui, full: i32| {
        let a = col(ui, st, out, &mut set.bar_left.iter(), 0, 1, false, th(0, full));
        let b = col(ui, st, out, &mut set.bar_center.iter(), 0, 1, false, th(1, full));
        let c = col(ui, st, out, &mut set.bar_right.iter(), 0, 1, false, th(2, full));
        let c = c + rec_h + rec_gap(c > 0);
        a + b + c + mid * ((a > 0 && (b > 0 || c > 0)) as i32 + (b > 0 && c > 0) as i32)
    };
    let over = if at < 3 && nat > 0 {
        need(ui, nat) - (len - pad_t - pad_b)
    } else {
        0
    };
    let th_now = if over > 0 {
        vtasks_h(st, out, nat - over)
    } else {
        nat
    };
    // не влезает — лишние прячутся целиком, как у лежачего
    let own = rec_h + rec_gap(true);
    let (l_mods, r_mods) = share(&set.bar_left, &set.bar_right, len - pad_t - pad_b - own, mid, |l, g| {
        col(ui, st, out, &mut l.iter(), 0, 1, false, th(g, th_now))
    });
    let top_end = col(ui, st, out, &mut l_mods.iter(), pad_t, 1, false, th(0, th_now));
    let rh = col(ui, st, out, &mut r_mods.iter(), 0, 1, false, th(2, th_now));
    let bottom_edge = len - pad_b;
    let bot_start = bottom_edge - rh - rec_h - rec_gap(rh > 0);
    let y0 = if top_end > pad_t { top_end + mid } else { top_end };
    let y1 = if bot_start < len - pad_b {
        bot_start - mid
    } else {
        bot_start
    };
    let cth = th(1, th_now);
    let c_mods = middle_of(&set.bar_center, y1 - y0, |l| col(ui, st, out, &mut l.iter(), 0, 1, false, cth));
    let gh = col(ui, st, out, &mut c_mods.iter(), 0, 1, false, cth);
    let clock_at = c_mods.iter().position(|m| m == "clock");
    let cy = match (set.bar_center_align.as_str(), clock_at) {
        // часы ровно посередине столбца, модули до них — выше, после — ниже
        ("clock", Some(ci)) => {
            let upto = col(ui, st, out, &mut c_mods[..=ci].iter(), 0, 1, false, cth);
            let clock_h = col(ui, st, out, &mut c_mods[ci..=ci].iter(), 0, 1, false, cth);
            let before = upto - clock_h;
            (len / 2 - clock_h / 2 - before).clamp(y0, (y1 - gh).max(y0))
        }
        _ => (len / 2 - gh / 2).clamp(y0, (y1 - gh).max(y0)),
    };
    let ends = if split { 2 * pad_t.max(pad_b) } else { pad_t.max(pad_b) };
    let pc = (pad_t + pad_b) / 2;
    let plate_a = (cy - pc).max(if top_end > pad_t { top_end + pad_t + APART } else { 0 });
    let plate_b = (cy + gh + pc).min(if bot_start < len - pad_b { bot_start - pad_b - APART } else { len });
    let middle = if gh > 0 { (plate_a, plate_b) } else { (len / 2, len / 2) };
    st.shelf.sit(out, middle, len, len / 2 - ends - rec_h - 4, rest_round(set));
    // открыта полка: модули, что заходят на её место, уезжают вместе со средними
    let (top_all, bot_all) = (top_end, bottom_edge - rh);
    let (mut top_end, mut bot_modules, mut bot_start) = (top_end, bot_all, bot_start);
    if let Some(hole) = st.shelf.hole(out) {
        let (l, r) = (l_mods, r_mods);
        let lim = len / 2 - hole - if split { pad_t } else { 0 };
        top_end = fits(l.len(), lim, |n| col(ui, st, out, &mut l[..n].iter(), pad_t, 1, false, th(0, th_now)));
        let lim = len / 2 + hole + if split { pad_b } else { 0 };
        bot_start = -fits(r.len(), -lim, |n| {
            let y = col(ui, st, out, &mut r.iter().rev().take(n), bottom_edge, -1, false, th(2, th_now));
            rec_h + rec_gap(y < bottom_edge) - y
        });
        bot_modules = bot_start + rec_h;
        bot_modules += rec_gap(bot_modules < bottom_edge);
    }
    let (mut top_vis, mut bot_vis, mut start_vis) = (top_all, bot_all, bot_start);
    if st.shelf.hole(out).is_some() {
        if split {
            top_vis = st.shelf.regrow(top_end, top_all, |from, _| len / 2 + from - 2 - pad_t);
        }
        if split || rec {
            let own = rec_h + rec_gap(true);
            let stop = |_, to: i32| if split { len / 2 + to + 2 + pad_b + own } else { 0 };
            bot_vis = st.shelf.regrow(bot_modules, bot_all, stop);
            start_vis = bot_vis - rec_h - rec_gap(bot_vis < bottom_edge);
        }
    }
    if split {
        // плашки частей; пустая часть — без плашки. Поля внутри — как у краёв бара
        let mut parts = vec![];
        if top_vis > pad_t {
            parts.push(R::new(0, 0, deep_all, top_vis + pad_t));
        }
        if gh > 0 && st.shelf.hole(out).is_none() {
            parts.push(R::new(0, plate_a, deep_all, (plate_b - plate_a).max(0)));
        }
        if start_vis < len - pad_b {
            let a = start_vis - pad_b;
            parts.push(R::new(0, a, deep_all, len - a));
        }
        for p in parts {
            plate(ui, set, p);
            ui.zone(p, Act::BarBg, Cur::Default);
        }
    }
    let mut side = |keep: R, gone: R, cut: bool, bottom: bool| {
        let draw = |ui: &mut Ui| {
            if bottom {
                col(ui, st, out, &mut r_mods.iter().rev(), bottom_edge, -1, true, th(2, th_now));
            } else {
                col(ui, st, out, &mut l_mods.iter(), pad_t, 1, true, th(0, th_now));
            }
        };
        if !cut {
            return draw(ui);
        }
        ui.cv.push_clip(keep);
        draw(ui);
        ui.cv.pop_clip();
        if let Some(dx) = st.shelf.lift(out) {
            let dx = if right { -dx } else { dx };
            ui.cv.push_clip(gone);
            ui.cv.ox += dx;
            draw(ui);
            ui.cv.ox -= dx;
            ui.cv.pop_clip();
        }
    };
    side(R::new(-deep_all, 0, 3 * deep_all, top_end + 1), R::new(0, top_end + 1, deep_all, (top_vis - top_end - 1).max(0)), top_end < top_all, false);
    side(
        R::new(-deep_all, bot_modules - 1, 3 * deep_all, len - bot_modules + 1 + SHADE),
        R::new(0, bot_vis, deep_all, (bot_modules - 1 - bot_vis).max(0)),
        bot_modules > bot_all,
        true,
    );
    if rec {
        vstop(ui, x0, start_vis.max(0));
    }
    let deep = st.shelf.floor(out) + deep_all - H;
    ui.cv.push_clip(R::new(if right { deep_all - deep } else { 0 }, y0, deep, (y1 - y0).max(0)));
    if let Some(dx) = st.shelf.lift(out) {
        let dx = if right { -dx } else { dx };
        ui.cv.ox += dx;
        col(ui, st, out, &mut c_mods.iter(), cy, 1, true, cth);
        ui.cv.ox -= dx;
    }
    ui.anim |= st.shelf.live(out);
    ui.cv.pop_clip();
    // модули ловят мышь на всю толщину бара — и у самого края экрана, и на линии
    for z in ui.zones.iter_mut().filter(|z| z.act != Act::BarBg) {
        z.r = R::new(bx, z.r.y, deep_all + SHADE, z.r.h);
    }
    reach(ui, true, len, top_vis > pad_t, start_vis < len - pad_b);
}

/// длина столбца бокового бара по его модулям (окна — все), с полями: для предпросмотра в настройках
pub fn natural_len(ui: &mut Ui, st: &State, out: &str) -> i32 {
    let set = &st.set;
    let tasks = vtasks_h(st, out, i32::MAX);
    let mut sum = 0;
    for l in [&set.bar_left, &set.bar_center, &set.bar_right] {
        let th = if l.iter().any(|m| m == "tasks") { tasks } else { 0 };
        sum += col(ui, st, out, &mut l.iter(), 0, 1, false, th);
    }
    sum + set.num("bar_pad_l") + set.num("bar_pad_r") + 2 * set.num("bar_mid")
}

/// высота кнопки «стоп» записи экрана в боковом баре
const VSTOP: i32 = 24;

/// «стоп» записи экрана: квадрат по ширине столбца (подпись со временем — в верхнем баре)
fn vstop(ui: &mut Ui, x0: i32, y: i32) {
    let t = ui.t;
    let c = crate::privacy::RED;
    let r = R::new(x0 + 3, y, W - 6, VSTOP);
    let fill = if ui.hover(r) { t.panel.lerp(c, 0.24) } else { t.panel };
    ui.cv.pxbox(r, &BoxStyle::new(fill, c));
    ui.cv.fill(R::new(r.x + (r.w - 7) / 2, r.y + (r.h - 7) / 2, 7, 7), c);
    ui.zone(r, Act::RecordStop, Cur::Pointer);
}

/// столбец модулей от y0 вниз (dir 1) или вверх (-1); как `row`, только по вертикали
#[allow(clippy::too_many_arguments)]
fn col(
    ui: &mut Ui,
    st: &State,
    out: &str,
    list: &mut dyn Iterator<Item = &String>,
    y0: i32,
    dir: i32,
    draw: bool,
    th: i32,
) -> i32 {
    let t = ui.t;
    let (gap, sw) = (st.set.num("bar_gap"), st.set.num("bar_sep_w"));
    let mut y = y0;
    let (mut pending, mut any) = (false, false);
    for m in list {
        if st.set.bar_module_hidden(m) {
            continue;
        }
        if m == "sep" {
            pending = any;
            continue;
        }
        let mh = if m == "tasks" {
            th
        } else {
            vmodule(ui, st, out, m, 0, true)
        };
        if mh == 0 {
            continue;
        }
        if any {
            y += dir * gap;
        }
        if pending {
            if draw {
                vsep(ui, st, if dir > 0 { y } else { y - sw }, sw);
            }
            y += dir * (sw + gap);
            pending = false;
        }
        if draw {
            let my = if dir > 0 { y } else { y - mh };
            if m == "tasks" {
                vtasks(ui, st, out, R::new(vx(&st.set), my, W, mh));
            } else {
                if let Some((_, own)) = hot_of(m) {
                    let r = R::new(vx(&st.set) + 2, my - 5, W - 4, mh + 10);
                    if ui.hover(r) || !own.is_empty() && st.popup_is(own) {
                        crate::ctlpanel::blob(ui, r, 12, t.surface_hi.alpha(1.0));
                    }
                }
                vmodule(ui, st, out, m, my, false);
            }
        }
        y += dir * mh;
        any = true;
    }
    y
}

/// разделитель бокового бара высотой h от y: те же точки, черта и клетки, только поперёк
fn vsep(ui: &mut Ui, st: &State, y: i32, h: i32) {
    let t = ui.t;
    let c = match st.set.bar_sep_color.as_str() {
        "accent" => t.red,
        "dim" => t.text_faint,
        _ => t.border,
    };
    let (x, cy) = (vx(&st.set), y + h / 2 - 1);
    match st.set.bar_sep.as_str() {
        "line" => ui.cv.fill(R::new(x + 7, cy, W - 14, 1), c),
        "blocks" => {
            for i in -1..=1 {
                crate::ctlpanel::blob(ui, R::new(x + W / 2 - 1 + i * 6, cy - 1, 3, 3), 1, c);
            }
        }
        "gap" => {}
        _ => ui.cv.sep(x + W / 2, cy, c),
    }
}

/// значок 16 px по центру столбца на y
fn vicon(ui: &mut Ui, st: &State, name: &str, y: i32, c: C) {
    ui.cv.icon_px(name, vx(&st.set) + W / 2 - 8, y - 1, 16, c);
}

/// строка текста по центру столбца на y (14 px)
fn vtext(ui: &mut Ui, st: &State, y: i32, s: &str, c: C) {
    ui.text_center(PX, R::new(vx(&st.set), y, W, 14), s, c);
}

/// значок и под ним короткая подпись (громкость, уведомления…): высота 30 или 14 без подписи
#[allow(clippy::too_many_arguments)]
fn vstack(
    ui: &mut Ui,
    st: &State,
    y: i32,
    icon: &str,
    ic: C,
    label: &str,
    lc: C,
    act: Act,
    measure: bool,
) -> i32 {
    let h = if label.is_empty() { 14 } else { 30 };
    if !measure {
        vicon(ui, st, icon, y, ic);
        if !label.is_empty() {
            vtext(ui, st, y + 16, label, lc);
        }
        ui.zone(R::new(vx(&st.set), y - 2, W, h + 4), act, Cur::Pointer);
    }
    h
}

/// наведён ли курсор на полосу модуля высотой h с y (с запасом по 2 px)
fn vhov(ui: &Ui, st: &State, y: i32, h: i32, measure: bool) -> bool {
    !measure && ui.hover(R::new(vx(&st.set), y - 2, W, h + 4))
}

/// скорость не длиннее трёх знаков — столбец узкий: 9K, 596K → .6M, 12M, 1.5G → 2G
pub fn rate3(b: f64) -> String {
    let k = b / 1024.0;
    let m = k / 1024.0;
    let g = m / 1024.0;
    if k < 99.5 {
        format!("{}K", k.round() as i64)
    } else if m < 0.95 {
        format!(".{}M", ((m * 10.0).round() as i64).max(1))
    } else if m < 99.5 {
        format!("{}M", m.round() as i64)
    } else if g < 0.95 {
        format!(".{}G", ((g * 10.0).round() as i64).max(1))
    } else {
        format!("{}G", g.round() as i64)
    }
}

/// модуль бокового бара: рисует (или только меряет) с верхнего края y, возвращает высоту
fn vmodule(ui: &mut Ui, st: &State, out: &str, m: &str, y: i32, measure: bool) -> i32 {
    let t = ui.t;
    let x0 = vx(&st.set);
    let cx = x0 + W / 2;
    if m.starts_with("plugin:") {
        return crate::plugins::vbar_module(ui, st, m, x0, W, y, measure);
    }
    match m {
        crate::status::ID => crate::status::vmodule(ui, st, x0, W, y, measure),
        crate::loadmod::ID => crate::loadmod::vmodule(ui, st, x0, W, y, measure),
        "workspaces" => {
            let list = st.wm.bar_ws(out);
            let dots = st.set.ws_style == "dots";
            let h = if dots { dots_len(list.len()) } else { (list.len() as i32 * 26 - 2).max(0) };
            if measure || h == 0 {
                return h;
            }
            if dots {
                ws_dots(ui, st, out, &list, cx, y, true);
            } else {
                let cells: Vec<R> = (0..list.len() as i32).map(|i| R::new(cx - 12, y + i * 26, 24, 24)).collect();
                ws_nums(ui, st, out, &list, &cells, true);
            }
            h
        }
        // трей столбиком: стрелка со всплывашкой (в сторону, где она встанет) и значки под ней
        "tray" => {
            let icons: Vec<&crate::dbus::TrayItem> = crate::popups::tray_items(st)
                .filter(|it| crate::popups::tray_in_bar(st, it))
                .collect();
            let arrow = crate::popups::tray_items(st).any(|it| !crate::popups::tray_in_bar(st, it));
            let n = icons.len() as i32;
            let h = if arrow { 22 } else { 0 }
                + if n > 0 {
                    n * 24 - 2 + if arrow { 2 } else { 0 }
                } else {
                    0
                };
            if measure || h == 0 {
                return h;
            }
            let mut iy = y;
            if arrow {
                let r = R::new(cx - 11, iy, 22, 22);
                let open = st.popup_is("tray");
                let hov = ui.hover(r);
                if hov || open {
                    hot_plate(ui, r);
                }
                let away = if st.set.bar_pos == "right" { "left" } else { "right" };
                let back = if away == "left" { "right" } else { "left" };
                ui.cv.icon(
                    if open { back } else { away },
                    cx - 7,
                    iy + 4,
                    2,
                    if hov || open { t.text_hi } else { t.text_dim },
                );
                let calls = crate::popups::tray_items(st)
                    .filter(|it| !crate::popups::tray_in_bar(st, it))
                    .any(|i| i.status == "NeedsAttention");
                if calls {
                    attention(ui, cx + 5, iy + 1);
                }
                ui.zone(r, Act::Popup("tray"), Cur::Pointer);
                iy += 22 + if n > 0 { 2 } else { 0 };
            }
            for it in icons {
                let r = R::new(cx - 11, iy, 22, 22);
                if ui.hover(r) {
                    hot_plate(ui, r);
                }
                tray_icon(ui, it, r.x + 3, r.y + 3, st.set.tray_pixel);
                ui.zone(r, Act::Tray(it.service.clone()), Cur::Pointer);
                iy += 24;
            }
            h
        }
        "net" => {
            let off = !st.sys.online;
            let hov = vhov(ui, st, y, 14, measure);
            let c = if off {
                t.alert
            } else if hov {
                t.text_hi
            } else {
                t.text
            };
            let icon = if st.sys.wifi { "wifi" } else { "lan" };
            vstack(ui, st, y, icon, c, "", c, Act::Popup("net"), measure)
        }
        // принято и отдано — двумя строками, по три знака
        "netspeed" => {
            if !measure {
                let r = R::new(x0, y, W, 30);
                let hov = ui.hover(r);
                vtext(ui, st, y, &rate3(st.sys.rx), if hov { t.text_hi } else { t.text });
                vtext(ui, st, y + 16, &rate3(st.sys.tx), if hov { t.text } else { t.text_dim });
                ui.zone(r, Act::Popup("net"), Cur::Pointer);
            }
            30
        }
        "bt" => {
            if !st.bt.present {
                return 0;
            }
            let n = st.bt.devices.iter().filter(|d| d.connected).count();
            let label = if n > 0 { n.to_string() } else { String::new() };
            let hov = vhov(ui, st, y, 30, measure);
            let c = if !st.bt.powered {
                t.text_faint
            } else if hov {
                t.text_hi
            } else if n > 0 {
                t.red
            } else {
                t.text_dim
            };
            vstack(ui, st, y, "bt", c, &label, t.text, Act::Popup("bt"), measure)
        }
        "bat" => {
            use crate::profiles::BarPower;
            let bat = match crate::profiles::bar_mode(st.sys.bat, st.profiles.is_some(), st.set.bat_hide_full) {
                BarPower::Hidden => return 0,
                BarPower::Mains => {
                    let hov = vhov(ui, st, y, 14, measure);
                    let c = if hov { t.text_hi } else { t.text_dim };
                    return vstack(ui, st, y, "power_plug", c, "", c, Act::Popup("bat"), measure);
                }
                BarPower::Battery(bat) => bat,
            };
            let h = 14 + 2 + 14;
            if measure {
                return h;
            }
            let r = R::new(x0, y - 2, W, h + 4);
            let low = bat.pct <= 15 && !bat.charging && !bat.plugged;
            let ink = if low { t.alert } else { t.text_hi };
            crate::status::battery(ui, cx - crate::status::BAT / 2 + 1, y + 7, &bat, ink, t.bg);
            vtext(ui, st, y + 16, &bat.pct.to_string(), ink);
            ui.zone(r, Act::Popup("bat"), Cur::Pointer);
            h
        }
        "cpu" | "ram" | "temp" | "gpu" | "disk" => {
            if m == "gpu" && (!st.sys.has_gpu || !st.set.gpu_metrics_enabled()) {
                return 0;
            }
            let s = &st.sys;
            let pct = |v: f32| format!("{}", (v * 100.0).round());
            // подпись — значком: слово на любом языке в столбец шириной 31 px не влезает
            let (icon, v, txt, hot) = match m {
                "cpu" => ("cpu", s.cpu, pct(s.cpu), s.cpu > 0.85),
                "ram" => ("ram", s.mem, pct(s.mem), s.mem > 0.85),
                "gpu" if s.gpu_sleep => ("dev_tv", 0.0, "z".to_string(), false),
                "gpu" if !s.gpu_load_valid => ("dev_tv", 0.0, "—".to_string(), false),
                "gpu" => (
                    "dev_tv",
                    s.gpu_load,
                    pct(s.gpu_load),
                    s.gpu_load > 0.95 || (s.gpu_temp_valid && s.gpu_temp > 85.0),
                ),
                "disk" => ("save", s.disk, pct(s.disk), s.disk > 0.9),
                _ => (
                    "temp",
                    (s.temp / 100.0).min(1.0),
                    format!("{}°", s.temp.round()),
                    s.temp > 80.0,
                ),
            };
            // коротко (temp_style) — градусник вместо значка и шкалы
            let compact = m == "temp" && st.set.temp_style == "compact";
            let style = if compact {
                "number"
            } else if m == "gpu" {
                st.set.gpu_bar_style()
            } else if m == "disk" && st.set.cpu_style == "graph" {
                "gauge"
            } else {
                st.set.cpu_style.as_str()
            };
            let can_draw = m != "gpu" || (s.gpu_load_valid && !s.gpu_sleep);
            // шкала и график — маленьким столбиком рядом со значком, без числа: две строки (число и
            // полоса поперёк) в узком столбце читались хуже
            let meter = style != "number" && !compact;
            let h = if meter { 14 } else { 16 + 14 };
            if measure {
                return h;
            }
            let r = R::new(x0, y, W, h);
            let hov = ui.hover(r);
            let col = if hot { t.alert } else { t.red };
            let well = t.surface_hi.lerp(t.border, 0.45);
            if compact {
                let cells = ((s.temp / 100.0).clamp(0.0, 1.0) * 7.0).round() as i32;
                ui.cv.fill(R::new(cx - 2, y, 4, 14), well);
                ui.cv.fill(R::new(cx - 2, y + 14 - cells * 2, 4, cells * 2), col);
            } else if meter {
                let ic = if hov { t.text_dim } else { t.text_faint };
                ui.cv.icon(icon, cx - 10, y, 2, ic);
                // 7 клеток по 2 px снизу вверх; нечем мерить (видеокарта спит) — пустой
                let k = if can_draw { v.clamp(0.0, 1.0) } else { 0.0 };
                let cells = (k * 7.0).round() as i32;
                ui.cv.fill(R::new(cx + 6, y, 4, 14), well);
                ui.cv.fill(R::new(cx + 6, y + 14 - cells * 2, 4, cells * 2), col);
            } else {
                vicon(ui, st, icon, y, if hov { t.text_dim } else { t.text_faint });
            }
            if !meter {
                let fg = if hot {
                    t.alert
                } else if hov {
                    t.text
                } else {
                    t.text_dim
                };
                vtext(ui, st, y + 16, &txt, fg);
            }
            ui.zone(r, Act::Popup("sys"), Cur::Pointer);
            h
        }
        // вентилятор: значок и обороты в тысячах (2.4k) или процент работы
        "fan" => {
            let f = &st.fan;
            if !f.present {
                return 0;
            }
            let txt = if st.set.fan_style == "rpm" {
                f.rpm.map_or("—".to_string(), |r| {
                    if r >= 1000 {
                        format!("{:.1}k", r as f32 / 1000.0)
                    } else {
                        r.to_string()
                    }
                })
            } else {
                format!("{}", (f.pct() * 100.0).round())
            };
            let hov = vhov(ui, st, y, 30, measure);
            let c = if f.critical {
                t.alert
            } else if st.popup_is("fan") || hov {
                t.text_hi
            } else if f.curve {
                t.red
            } else {
                t.text
            };
            let lc = if f.critical { t.alert } else { t.text };
            vstack(ui, st, y, "fan", c, &txt, lc, Act::Popup("fan"), measure)
        }
        "vol" => {
            let a = &st.audio;
            let s = if a.muted {
                "—".to_string()
            } else {
                format!("{}", (a.volume * 100.0).round())
            };
            let hov = vhov(ui, st, y, 30, measure);
            let ic = if a.muted {
                t.text_faint
            } else if hov {
                t.text_hi
            } else {
                t.text
            };
            let lc = if a.muted { t.text_faint } else { t.text };
            let icon = if a.muted { "mute" } else { "speaker" };
            vstack(ui, st, y, icon, ic, &s, lc, Act::Popup("sound"), measure)
        }
        // музыка: только эквалайзер (или нота) — название в столбец не влезает, оно во всплывашке
        "media" => {
            let me = &st.media;
            if me.title.is_empty() {
                return 0;
            }
            if !measure {
                let r = R::new(x0, y - 2, W, 18);
                if st.set.media_viz != "off" {
                    let all = st.viz_now();
                    let bands: Vec<f32> = (0..5)
                        .map(|i| all.get(i * 4 + 2).copied().unwrap_or(0.0))
                        .collect();
                    crate::widgets::viz(
                        ui,
                        R::new(cx - 7, y, 15, 14),
                        &bands,
                        &st.set.media_viz,
                        t.red,
                        !me.playing(),
                    );
                } else {
                    let c = if me.playing() { t.red } else { t.text_faint };
                    vicon(ui, st, "music", y, c);
                }
                ui.zone(r, Act::Popup("media"), Cur::Pointer);
            }
            14
        }
        // часы над минутами (и секундами); у 12-часовых — ещё AM/PM; дата — день недели и число
        "clock" => {
            let tm = local_now();
            let mut parts = vec![
                if hikari_px::time::is_12h() {
                    hikari_px::time::hour(&tm).to_string()
                } else {
                    format!("{:02}", tm.hour)
                },
                format!("{:02}", tm.min),
            ];
            if st.set.clock_seconds {
                parts.push(format!("{:02}", tm.sec));
            }
            if hikari_px::time::is_12h() {
                parts.push(hikari_px::time::ampm(&tm).to_string());
            }
            let lines = parts.len() as i32;
            let date = st.set.clock_date;
            let h = lines * 16 - 2 + if date { 6 + 30 } else { 0 };
            if !measure {
                let r = R::new(x0, y - 2, W, h + 4);
                let hov = ui.hover(r) || st.popup_is("cal");
                if st.notifs.unread() && !st.popup_is("cal") {
                    let c = if st.quiet() { t.text_faint } else { t.alert };
                    crate::ctlpanel::blob(ui, R::new(cx - 2, y - 7, 5, 5), 2, c);
                }
                for (i, p) in parts.iter().enumerate() {
                    // по общей рамке цифр: иначе «11» и «12» встают на разные места
                    let r = R::new(vx(&st.set), y + i as i32 * 16, W, 14);
                    let c = if hov { t.text_hi } else { t.text };
                    match ui.f.ink_steady(PX, p) {
                        Some((lo, w)) if w <= r.w => {
                            let ty = r.y + (r.h - ui.f.line(PX)) / 2;
                            ui.text(PX, r.x + (r.w - w) / 2 - lo, ty, p, c);
                        }
                        _ => {
                            ui.text_center(PX, r, p, c);
                        }
                    }
                }
                if date {
                    let dy = y + lines * 16;
                    ui.cv.fill(R::new(cx - 5, dy + 1, 10, 1), t.border);
                    let wd = crate::i18n::tr(RU_DAY[tm.wday as usize]);
                    vtext(ui, st, dy + 6, wd, t.text_dim);
                    vtext(ui, st, dy + 22, &format!("{:02}", tm.day), t.text_dim);
                }
                ui.zone(r, Act::Popup("cal"), Cur::Pointer);
            }
            h
        }
        "jobs" => crate::jobs::vmodule(ui, st, x0, W, y, measure),
        // цель трансляции: значок экрана, под ним — значок окна, которое видят
        "cast" => {
            use crate::wm::CastTarget;
            let Some(target) = st.wm.dynamic_cast() else {
                return 0;
            };
            let win = match target {
                CastTarget::Window(id) => st.wm.win(*id),
                _ => None,
            };
            let idle = *target == CastTarget::Nothing;
            let h = 14 + if win.is_some() { 4 + 16 } else { 0 };
            if !measure {
                let c = if idle { t.text_faint } else { crate::privacy::RED };
                vicon(ui, st, "screen", y, c);
                if let Some(w) = win {
                    let icon = crate::dock::app_for_win(&st.apps, w)
                        .filter(|a| !a.icon.is_empty())
                        .map(|a| a.icon.clone())
                        .unwrap_or_else(|| icons::icon_for(&st.apps, &w.app_id));
                    ui.app_icon(&icon, cx - 8, y + 18, 16, 1.0);
                }
            }
            h
        }
        "notif" => {
            let n = st.notifs.history.len();
            let label = if n > 0 { n.min(99).to_string() } else { String::new() };
            let hov = vhov(ui, st, y, 30, measure);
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
            let icon = if quiet { "bellx" } else { "bell" };
            vstack(ui, st, y, icon, c, &label, t.text, Act::Popup("cal"), measure)
        }
        // кнопки — квадратами 22×22 по центру: шириной 26, как в верхнем баре, они упирались в рамку
        "settings" | "power" => {
            if !measure {
                let (icon, act) = if m == "settings" { ("gear", Act::Settings) } else { ("power", Act::Power) };
                let r = R::new(x0, y, W, 22);
                let c = if ui.hover(r) { t.text_hi } else { t.text };
                ui.cv.icon_px(icon, cx - 9, y + 2, 18, c);
                ui.zone(r, act, Cur::Pointer);
            }
            22
        }
        // раскладка: кнопка не шире столбца
        "kb" => {
            if !measure {
                let s = st.wm.kb_short();
                let s = if s.is_empty() { "??".to_string() } else { s };
                // текстом по центру, рамка — только под мышью: у кнопки поля съедали «RU» до «…»
                let r = R::new(x0 + 2, y, W - 4, 22);
                let hov = ui.hover(r);
                ui.text_center(PX, r, &s, if hov { t.text_hi } else { t.text });
                ui.zone(r, Act::Kb, Cur::Pointer);
            }
            22
        }
        // остальные и так узкие (значок или кнопка): как в верхнем баре, по центру столбца
        _ => {
            let mw = module(ui, st, out, m, 0, true);
            if mw <= 0 {
                return 0;
            }
            const BAND: i32 = 22;
            if measure {
                return BAND;
            }
            let (ox, oy) = (ui.cv.ox, ui.cv.oy);
            ui.cv.push_clip(R::new(x0, y, W, BAND));
            ui.cv.ox += x0 + (W - mw.min(W)) / 2;
            ui.cv.oy += y - ((H - 1) / 2 - BAND / 2);
            module(ui, st, out, m, 0, false);
            ui.cv.ox = ox;
            ui.cv.oy = oy;
            ui.cv.pop_clip();
            BAND
        }
    }
}

/// окна стола в боковом баре — квадратами со значком; высота не больше max (0 — нет окон или места)
const VTASK: i32 = 26;
fn vtasks_h(st: &State, out: &str, max: i32) -> i32 {
    let n = task_list(st, out).len() as i32;
    let tg = st.set.num("bar_task_gap");
    let fit = (max.saturating_add(tg) / (VTASK + tg)).clamp(0, n);
    if fit == 0 {
        return 0;
    }
    fit * VTASK + (fit - 1) * tg
}

fn vtasks(ui: &mut Ui, st: &State, out: &str, area: R) {
    let t = ui.t;
    let tg = st.set.num("bar_task_gap");
    let list = task_list(st, out);
    let fit = ((area.h + tg) / (VTASK + tg)).max(0) as usize;
    let mut y = area.y;
    for w in list.into_iter().take(fit) {
        let r = R::new(area.x + (area.w - VTASK) / 2, y, VTASK, VTASK);
        let hidden = st.wm.is_min(&w);
        let hov = ui.hover(r);
        // активное — на подложке, свёрнутое — блёклое, без рамок
        if w.focused || hov {
            let c = if w.focused { t.surface_hi.alpha(1.0) } else { t.surface.alpha(1.0) };
            crate::ctlpanel::blob(ui, r, r.w.min(r.h) / 2, c);
        }
        if w.urgent && !w.focused {
            attention(ui, r.right() - 8, r.y + 1);
        }
        let icon = crate::dock::app_for_win(&st.apps, &w)
            .filter(|a| !a.icon.is_empty())
            .map(|a| a.icon.clone())
            .unwrap_or_else(|| icons::icon_for(&st.apps, &w.app_id));
        ui.app_icon(&icon, r.x + 5, r.y + 5, 16, if hidden { 0.45 } else { 1.0 });
        ui.zone(r, Act::Task(w.id), Cur::Pointer);
        y += VTASK + tg;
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
        // активное — на подложке, свёрнутое — блёклое, без рамок
        if w.focused || hov {
            let c = if w.focused { t.surface_hi.alpha(1.0) } else { t.surface.alpha(1.0) };
            crate::ctlpanel::blob(ui, r, r.w.min(r.h) / 2, c);
        }
        if w.urgent && !w.focused {
            attention(ui, r.right() - 8, r.y + 1);
        }
        let mut cx = r.x + 8;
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
            // бар пересоздан (поднят над полноэкранным) при открытой полке
            if p.extra > 0 {
                s.layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                s.layer.commit();
            }
        }
    }

    /// якорь, отступы и левый верхний угол поверхности бара на мониторе
    fn bar_place(&self, out: &str) -> BarPlace {
        use smithay_client_toolkit::shell::wlr_layer::Anchor;
        let (ow, oh) = self.output_size(out);
        let s = &self.st.set;
        let (m, side, th) = geo_on(s, ow, oh);
        let edge = edge(s);
        // открыта полка: бар толще вглубь экрана, место у окон при этом прежнее (bar_excl)
        let extra = self.st.shelf.extra(out);
        let th = th + extra;
        let key = format!(
            "{} {edge} {m} {side} {} {ow} {oh} +{extra}",
            if crate::island::on(s) { "island" } else { "bar" },
            th - extra
        );
        let (anchor, margin, size, origin) = match edge {
            "bottom" => (
                Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
                (0, side, m, side),
                (0, th),
                (side, oh - m - th),
            ),
            "left" => (
                Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
                (side, 0, side, m),
                (th, 0),
                (m, side),
            ),
            "right" => (
                Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
                (side, m, side, 0),
                (th, 0),
                (ow - m - th, side),
            ),
            _ => (
                Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                (m, side, 0, side),
                (0, th),
                (side, m),
            ),
        };
        BarPlace {
            anchor,
            margin,
            size,
            origin,
            key,
            extra,
        }
    }

    /// форма бара сменилась (настройки, размер монитора): поверхность меняется на месте, не
    /// пересоздаётся — у niri бар остаётся первым и не уступает место доку сбоку
    pub fn sync_bar(&mut self) {
        use smithay_client_toolkit::shell::wlr_layer::KeyboardInteractivity;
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
                self.shelf_reset();
                self.close(id);
                moved = true;
                continue;
            }
            // только наросла или убралась полка: сам бар на месте, соседям двигаться незачем
            let base = |k: &str| k.rsplit_once(" +").map(|x| x.0.to_string());
            let only_shelf = base(&s.anchor_side) == base(&p.key);
            s.layer.set_keyboard_interactivity(if p.extra > 0 {
                KeyboardInteractivity::OnDemand
            } else {
                KeyboardInteractivity::None
            });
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
            moved |= !only_shelf;
        }
        self.dock_relayer();
        if moved {
            self.sync_bar_outputs();
            // всё, что встаёт рядом с баром, — на новое место
            self.close_popup();
            self.close_menu();
            self.close_kind(&SKind::Catcher);
            self.peek_sync();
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
                (None, true) => {
                    self.mk_bar(&n);
                    self.dock_after_bar(&n);
                }
                _ => {}
            }
        }
        self.shelf_follow();
    }

    /// niri раздаёт место по порядку создания: пересозданный бар (островок и обратно, автоскрытие)
    /// оказывался после дока у соседнего края, и тот укорачивал его на свою толщину — в углу
    /// оставалась дыра. Док встаёт заново, уже за баром: прежний стоит, пока новый не нарисуется, и
    /// новый не проявляется — замены не видно
    fn dock_after_bar(&mut self, out: &str) {
        let across = vert(&self.st.set) != crate::dock::vertical(&self.st);
        if !across || self.st.set.dock_hide != "never" || self.bar_excl(out) == 0 {
            return;
        }
        if let Some(id) = self.find_on(&SKind::Dock, out) {
            if let Some(s) = self.surfs.get(&id) {
                // место держит уже новый; 0, а не -1: прежнему со своего места не сдвигаться
                s.layer.set_exclusive_zone(0);
            }
            self.retire(id, SKind::Dock);
            self.sync_dock();
            if let Some(s) = self.find_on(&SKind::Dock, out).and_then(|id| self.surfs.get_mut(&id)) {
                s.fresh = false;
                s.born = std::time::Instant::now() - std::time::Duration::from_secs(5);
            }
        }
    }

    /// место, что бар держит у окон: выехавший из автоскрытия — поверх окон, места не занимает,
    /// и поднятый над полноэкранным — тоже: он поверх, а не рядом
    /// Отступ от края niri прибавляет сам; у нижнего и правого бара между плашкой и краем ещё её
    /// тень — окна встают до самой плашки
    fn bar_excl(&self, out: &str) -> i32 {
        if self.bar_tucked(out) || self.st.peek.on {
            0
        } else if far(&self.st.set) {
            let (ow, oh) = self.output_size(out);
            geo_on(&self.st.set, ow, oh).2
        } else {
            thick(&self.st.set)
        }
    }

    /// сколько бар занимает сверху (0 — бара нет или он у другого края): док сверху, виджеты,
    /// заголовки окон и всё, что встаёт под верхний край, — ниже этого
    pub fn bar_bottom(&self, out: &str) -> i32 {
        self.bar_reserve(out).0
    }

    /// сколько бар занимает снизу (0 — бара нет или он у другого края): док, OSD и всплывашки — выше
    pub fn bar_reserve_bottom(&self, out: &str) -> i32 {
        self.bar_reserve(out).2
    }

    /// место бара у каждого края монитора: (сверху, справа, снизу, слева), как у set_margin. От края
    /// экрана до дальней стороны плашки: у нижнего и правого бара между ними ещё её тень
    pub fn bar_reserve(&self, out: &str) -> (i32, i32, i32, i32) {
        let Some(b) = self.bar_rect(out) else {
            return (0, 0, 0, 0);
        };
        let (ow, oh) = self.output_size(out);
        match edge(&self.st.set) {
            "bottom" => (0, 0, oh - b.y, 0),
            "left" => (0, 0, 0, b.right()),
            "right" => (0, ow - b.x, 0, 0),
            _ => (b.bottom(), 0, 0, 0),
        }
    }

    /// прямоугольник самой плашки бара на мониторе (без тени); None — бара на нём нет
    pub fn bar_rect(&self, out: &str) -> Option<R> {
        // спрятан автоскрытием — места нет (выехал — всплывашки всё равно у него)
        if self.st.bar_hidden || !self.bar_on(out) || (self.bar_tucked(out) && !self.st.peek.on) {
            return None;
        }
        let (ow, oh) = self.output_size(out);
        let s = &self.st.set;
        let (m, side, th) = geo_on(s, ow, oh);
        // плашка — в начале поверхности, тень — после неё: справа и снизу
        let own = thick(s);
        let sh = th - own;
        Some(match edge(s) {
            "bottom" => R::new(side, oh - m - th, ow - 2 * side - sh, own),
            "left" => R::new(m, side, own, oh - 2 * side - sh),
            "right" => R::new(ow - m - th, side, own, oh - 2 * side - sh),
            _ => R::new(side, m, ow - 2 * side - sh, own),
        })
    }

    /// где открыть меню модуля бара (трей, окно): у верхнего и нижнего — `flat`, как было; у бокового
    /// — сбоку от бара напротив середины модуля `mid` (правому меню open_menu само отодвинет от бара)
    pub fn bar_menu_at(&self, out: &str, flat: (i32, i32), mid: (i32, i32)) -> (i32, i32) {
        if !vert(&self.st.set) {
            return flat;
        }
        let (_, br, _, bl) = self.bar_reserve(out);
        if br > 0 {
            (self.output_size(out).0, mid.1 - 10)
        } else {
            (bl + 2, mid.1 - 10)
        }
    }

    /// левый верхний угол окошка w×h рядом с баром у точки at (у модуля, что его открыл): под
    /// верхним, над нижним, сбоку от бокового — в gap от плашки и в 6 px от краёв экрана
    pub fn bar_beside(&self, out: &str, at: (i32, i32), w: i32, h: i32, gap: i32) -> (i32, i32) {
        let (ow, oh) = self.output_size(out);
        let (bt, br, bb, bl) = self.bar_reserve(out);
        let fit_x = |x: i32| x.clamp(bl + 6, (ow - br - w - 6).max(bl + 6));
        let fit_y = |y: i32| y.clamp(bt + 6, (oh - bb - h - 6).max(bt + 6));
        if bl > 0 {
            (bl + gap, fit_y(at.1 - h / 2))
        } else if br > 0 {
            (ow - br - gap - w, fit_y(at.1 - h / 2))
        } else if bb > 0 {
            (fit_x(at.0 - w / 2), oh - bb - gap - h)
        } else {
            (fit_x(at.0 - w / 2), bt + gap)
        }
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
    /// на сколько бар толще обычного из-за полки
    extra: i32,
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
