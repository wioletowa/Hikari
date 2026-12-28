// Настройки → бар: модули в три колонки (начало, центр, конец) — перетаскивание за ручку, у
// каждого настройки (шестерёнка — окошко поверх вкладки), скрыть и убрать, «добавить» внизу
// колонки; второй раздел — вид бара: форма, отступы, плитки панели управления.

use crate::app::{App, State};
use crate::config::{bar_module_kind, Settings, ALL_MODULES};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::settings::*;
use crate::ui::{Act, Cur, Tone, Ui};

pub(crate) fn side_name(i: usize) -> &'static str {
    ["начало", "центр", "конец"][i]
}

/// имя группы модулей: у бокового бара — верх, середина и низ столбца
fn group_name(s: &crate::config::Settings, i: usize) -> &'static str {
    if crate::bar::vert(s) {
        ["верх", "середина", "низ"][i]
    } else {
        side_name(i)
    }
}

/// перетаскивание модулей бара во вкладке «бар»
#[derive(Default)]
pub struct BarEd {
    pub drag: Option<BDrag>,
    /// места фишек без перетаскиваемой: (сторона, индекс, прямоугольник) — для попадания
    pub rects: std::cell::RefCell<Vec<(usize, usize, R)>>,
    /// ряды сторон (куда можно бросить)
    pub areas: std::cell::Cell<[R; 3]>,
    /// открытое окошко: настройки модуля (имя) или список «добавить» для колонки
    pub gear: Option<String>,
    /// новое окно: под строкой этого модуля раскрыты его настройки
    pub open: Option<String>,
    /// у какой строки открытой зоны окошко (разделителей бывает несколько); None — по имени
    pub gear_at: Option<usize>,
    pub add: Option<usize>,
    /// открытая вкладка зоны: 0 — начало, 1 — центр, 2 — конец
    pub zone: usize,
    /// вместо бара — настройки полки (кнопка в правом углу)
    pub shelf: bool,
}

pub struct BDrag {
    /// откуда: сторона и индекс, или новый модуль из «добавить»
    pub from: Option<(usize, usize)>,
    pub name: String,
    pub x: i32,
    pub y: i32,
    /// где схватили фишку
    pub off: (i32, i32),
    pub target: Option<(usize, usize)>,
    /// когда сменилось место — раскрываем щель
    pub at: std::time::Instant,
}

pub(crate) fn mod_name(m: &str) -> &str {
    let m = bar_module_kind(m);
    ALL_MODULES
        .iter()
        .find(|x| x.0 == m)
        .map(|x| x.1)
        .unwrap_or(m)
}

pub(crate) fn chip_frame(ui: &mut Ui, r: R, lifted: bool) {
    let t = ui.t;
    let hov = ui.hover(r) && !lifted;
    let st = BoxStyle::new(
        if lifted || hov {
            t.surface_hi
        } else {
            t.surface
        },
        if lifted {
            t.ember
        } else if hov {
            t.red
        } else {
            t.border
        },
    )
    .bevel(true);
    ui.cv.pxbox(r, &if lifted { st.shadow(4) } else { st });
    // ручка: 2×3 точки
    let gc = if hov || lifted { t.red } else { t.text_faint };
    for i in 0..3 {
        for j in 0..2 {
            ui.cv
                .fill(R::new(r.x + 5 + j * 4, r.cy() - 5 + i * 4, 2, 2), gc);
        }
    }
}

pub(crate) fn chip(ui: &mut Ui, r: R, m: &str, lifted: bool) {
    chip_frame(ui, r, lifted);
    let t = ui.t;
    if bar_module_kind(m) == "sep" {
        ui.cv.sep(r.x + 20, r.cy(), t.text_dim);
    } else {
        ui.text_in(
            PX,
            R::new(r.x + 16, r.y, r.w - 36, r.h),
            mod_name(m),
            t.text,
        );
    }
}

/// задачи: варианты выпадающих списков (их же берёт dropdown.rs)
pub const JOBS_PCT: &[(&str, &str)] = &[("sector", "сектором"), ("dots", "точками")];
pub const JOBS_LABEL: &[(&str, &str)] = &[
    ("pct", "процент или время"),
    ("count", "число задач"),
    ("off", "без подписи"),
];
pub const JOBS_IDLE: &[(&str, &str)] = &[("hide", "модуля нет"), ("dim", "тусклое колесо")];
pub const JOBS_SPEED: &[(&str, &str)] = &[
    ("normal", "обычно"),
    ("slow", "медленно"),
    ("fast", "быстро"),
];
pub const JOBS_COLOR: &[(&str, &str)] = &[
    ("accent", "акцент"),
    ("accent2", "второй акцент"),
    ("text", "как текст"),
];

pub const GPU_STYLES: &[(&str, &str)] = &[
    ("inherit", "как у процессора"),
    ("gauge", "шкала"),
    ("graph", "график"),
    ("number", "число"),
];

pub const GPU_VRAM: &[(&str, &str)] = &[
    ("off", "выкл"),
    ("used", "занято (MiB)"),
    ("total", "занято / всего (MiB)"),
    ("percent", "процент"),
];

/// есть ли у модуля свои настройки (шестерёнка)
pub(crate) fn has_opts(m: &str) -> bool {
    matches!(
        m,
        "workspaces"
            | "clock"
            | "cpu"
            | "ram"
            | "gpu"
            | "disk"
            | "temp"
            | "tray"
            | "media"
            | "bat"
            | "tasks"
            | "sep"
            | "launcher"
            | "notif"
            | "night"
            | "fan"
            | "jobs"
    )
}

const ROW: i32 = 30;

pub(crate) fn tab_bar(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let ed = &st.bar_ed;
    let drag = ed.drag.as_ref();
    let y = crate::island::mode_row(ui, st, b, b.y);
    if ed.shelf {
        crate::shelf::tab(ui, st, b, y);
        return;
    }
    if crate::island::on(s) {
        crate::island::tab(ui, st, b, y);
        return;
    }
    let y = title(ui, b.x, y, b.w, "предпросмотр бара");
    let y = live_preview(ui, st, b, y);
    let y = title(ui, b.x, y, b.w, "форма бара");
    let y = shape_presets(ui, st, b, y);
    let y0 = title(ui, b.x, y, b.w, "модули бара");
    let sides = [&s.bar_left, &s.bar_center, &s.bar_right];
    let zone = ed.zone.min(2);
    let frame_w = b.w;
    // вкладки зон: название и «включено / всего»; во время перетаскивания на чужую вкладку
    // можно бросить — модуль уедет в конец той зоны
    let tab_h = 34;
    let tw = frame_w / 3;
    let mut areas = [R::new(0, 0, 0, 0); 3];
    let mut tabs = [R::new(0, 0, 0, 0); 3];
    for (si, list) in sides.iter().enumerate() {
        let r = R::new(b.x + si as i32 * tw, y0, if si == 2 { frame_w - 2 * tw } else { tw }, tab_h);
        tabs[si] = r;
        let on = si == zone;
        let drop_here = drag.is_some_and(|d| d.target.is_some_and(|t| t.0 == si)) && !on;
        let hov = ui.hover(r);
        ui.cv.fill(
            r,
            if on || drop_here {
                t.surface_hi
            } else if hov {
                t.surface
            } else {
                t.code_bg
            },
        );
        if on || drop_here {
            ui.cv
                .fill(R::new(r.x, r.bottom() - 2, r.w, 2), if drop_here { t.ember } else { t.red });
        }
        let shown = list.iter().filter(|m| !s.bar_module_hidden(m)).count();
        let count = format!("{}/{}", shown, list.len());
        let name = crate::i18n::tr(group_name(s, si));
        let nw = ui.f.width(PX, name);
        let cwid = ui.f.width(PX, &count) + 10;
        let x0 = r.x + (r.w - nw - 8 - cwid) / 2;
        ui.text_in(PX, R::new(x0, r.y, nw + 2, r.h), name, if on { t.text_hi } else { t.text_dim });
        let cr = R::new(x0 + nw + 8, r.y + (r.h - 18) / 2, cwid, 18);
        ui.cv.pxbox(cr, &BoxStyle::new(if on { t.surface } else { t.code_bg }, t.border));
        ui.text_center(PX, cr, &count, if on { t.text } else { t.text_faint });
        if drag.is_none() {
            ui.zone(r, Act::SBarZone(si), Cur::Pointer);
        }
        if !on {
            areas[si] = r;
        }
    }
    ui.cv
        .fill(R::new(b.x, y0 + tab_h, frame_w, 1), t.border);
    // строки открытой зоны во всю ширину
    let list = sides[zone];
    let items: Vec<(usize, &String)> = list
        .iter()
        .enumerate()
        .filter(|(i, _)| drag.and_then(|d| d.from) != Some((zone, *i)))
        .collect();
    let gap = drag
        .and_then(|d| d.target)
        .filter(|t| t.0 == zone)
        .map(|t| t.1.min(items.len()));
    let n = items.len() + gap.is_some() as usize;
    let mut y = y0 + tab_h + 6;
    let mut hit = vec![];
    let mut k = 0;
    for j in 0..n {
        let r = R::new(b.x + 6, y, frame_w - 12, ROW);
        if Some(j) == gap {
            ui.cv.ants(r, t.ember, 2, 0);
        } else {
            let (i, m) = items[k];
            k += 1;
            module_row(ui, st, r, zone, i, m, drag.is_none());
            hit.push((zone, k - 1, r));
        }
        y += ROW + 4;
    }
    if n == 0 {
        ui.text_in(PX, R::new(b.x + 14, y + 4, frame_w - 28, 20), "в этой зоне нет модулей", t.text_faint);
        y += ROW + 4;
    }
    let list_r = R::new(b.x, y0 + tab_h, frame_w, y - y0 - tab_h);
    areas[zone] = list_r;
    // низ: «добавить» слева, «сбросить» справа
    ui.cv.fill(R::new(b.x, y + 2, frame_w, 1), t.border);
    let ab = R::new(b.x + 6, y + 8, 120, 26);
    ui.button(ab, "добавить", "plus", Tone::Ghost, ed.add == Some(zone), true, Act::SBarAdd(zone));
    ui.button(
        R::new(b.right() - 98, y + 8, 92, 26),
        "сбросить",
        "",
        Tone::Ghost,
        false,
        true,
        Act::SBarReset(zone),
    );
    let frame = R::new(b.x, y0, frame_w, y + 40 - y0);
    ui.cv.outline(frame, t.border, 1);
    *ed.rects.borrow_mut() = hit;
    ed.areas.set(areas);
    let _ = tabs;
    bar_layout(ui, st, b, frame.bottom() + 16);
    // строка в руке — поверх всего
    if let Some(d) = drag {
        let r = R::new(d.x - d.off.0, d.y - d.off.1 - 2, (frame_w / 2).min(260), ROW);
        chip(ui, r, &d.name, true);
    }
    let add_btn = [ab; 3];
    // окошки поверх вкладки: список «добавить» под кнопкой или настройки модуля над его шестерёнкой
    if let Some(si) = ed.add {
        add_list(ui, st, b, add_btn[si]);
    } else if let Some(m) = &ed.gear {
        // строка модуля в открытой зоне: окошко встаёт над её шестерёнкой
        let named = |i: usize| list.get(i).is_some_and(|x| bar_module_kind(x) == bar_module_kind(m));
        let row = ed
            .gear_at
            .filter(|i| named(*i))
            .or_else(|| (0..list.len()).find(|i| named(*i)))
            .and_then(|i| ed.rects.borrow().iter().find(|h| h.1 == i).map(|h| h.2));
        gear_dialog(ui, st, b, m, row);
    }
}

/// строка модуля: ручка (тащить), имя, шестерёнка, глаз (скрыть в баре), ×
fn module_row(ui: &mut Ui, st: &State, r: R, si: usize, i: usize, m: &str, live: bool) {
    let t = ui.t;
    let hidden = st.set.bar_module_hidden(m);
    let m = bar_module_kind(m);
    let hov = ui.hover(r);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(
            if hov { t.surface_hi } else { t.surface },
            if hov { t.red } else { t.border },
        )
        .bevel(true),
    );
    let gc = if hov { t.red } else { t.text_faint };
    for a in 0..3 {
        for c in 0..2 {
            ui.cv
                .fill(R::new(r.x + 6 + c * 4, r.cy() - 5 + a * 4, 2, 2), gc);
        }
    }
    let buttons = 3 * 22;
    let name_w = ((r.w - buttons) * 2 / 5).min(230);
    if m == "sep" {
        ui.text_in(PX, R::new(r.x + 22, r.y, name_w, r.h), "разделитель", t.text);
    } else {
        ui.text_in(
            PX,
            R::new(r.x + 22, r.y, name_w - 8, r.h),
            if m == "bat" && st.sys.bat.is_none() && st.profiles.is_some() { "питание" } else { mod_name(m) },
            if hidden { t.text_faint } else { t.text },
        );
    }
    // образец: модуль как в баре, тем же кодом
    let sr = R::new(r.x + 22 + name_w, r.y + 1, r.w - 22 - name_w - buttons - 8, r.h - 2);
    module_sample(ui, st, sr, m, hidden);
    ui.zone(
        R::new(r.x, r.y, r.w - buttons, r.h),
        Act::SModDrag(si, i),
        Cur::Grab,
    );
    if !live {
        return;
    }
    let mut bx = r.right() - 22;
    ui.ghost(R::new(bx, r.y + 4, 20, 22), "close", Act::SModDel(si, i));
    bx -= 22;
    ui.ghost(
        R::new(bx, r.y + 4, 20, 22),
        if hidden { "eye_off" } else { "eye" },
        if m == "sep" { Act::SBarSepToggle(si, i) } else { Act::SModHide(m.to_string()) },
    );
    bx -= 22;
    if has_opts(m) {
        ui.ghost(
            R::new(bx, r.y + 4, 20, 22),
            "gear",
            Act::SModGear(m.to_string(), i),
        );
    }
}

fn module_sample_dst(slot: R, img_w: i32, img_h: i32) -> R {
    let w = slot.w.max(1).min(img_w);
    let h = (img_h * w / img_w).max(1);
    R::new(slot.x, slot.cy() - h / 2, w, h)
}

pub(crate) fn apply_bar_visibility(s: &mut Settings, a: &Act) -> bool {
    match a {
        Act::SBarSepToggle(side, slot) => s.toggle_bar_separator(*side, *slot),
        Act::SModHide(m) if bar_module_kind(m) != "sep" => {
            if let Some(i) = s.bar_hidden.iter().position(|x| x == m) {
                s.bar_hidden.remove(i);
            } else {
                s.bar_hidden.push(m.clone());
            }
            true
        }
        _ => false,
    }
}

/// образец модуля в строке: тот же bar::row, во временный холст высотой с бар и обрезанный по
/// строке. Модуль без ширины (появляется по событию: камера, микрофон, обои) — подпись
fn module_sample(ui: &mut Ui, st: &State, r: R, m: &str, hidden: bool) {
    let t = ui.t;
    if r.w <= 8 {
        return;
    }
    if hidden {
        ui.text_in(PX, r, "скрыт", t.text_faint);
        return;
    }
    if m == "gpu" && !st.set.gpu_metrics_enabled() {
        ui.text_in(PX, r, "выкл", t.text_faint);
        return;
    }
    if m == "gpu" && !st.sys.has_gpu {
        ui.text_in(PX, r, "нет датчиков GPU", t.text_faint);
        return;
    }
    if m == "sep" {
        ui.cv.sep(r.x + 4, r.cy(), t.text_dim);
        return;
    }
    // монитор с фокусом: столы и окна рисуются для своего монитора
    let out = st.wm.focused_output();
    let one = [m.to_string()];
    let h = crate::app::BAR_H;
    // Широкая строка GPU сначала рисуется целиком, иначе справа пропадут последние цифры.
    // Остальные образцы, как раньше, рисуются в пределах своей колонки.
    let canvas_w = if m == "gpu" {
        r.w.max(crate::bar::module(ui, st, &out, m, 0, true))
    } else {
        r.w
    };
    let mut px = vec![0u32; (canvas_w * h) as usize];
    let w = {
        let mut sub = Ui {
            cv: crate::gfx::Canvas::new(&mut px, canvas_w, h),
            f: &mut *ui.f,
            ic: &mut *ui.ic,
            t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        let w = crate::bar::row(&mut sub, st, &out, &mut one.iter(), 0, 1, false, 160);
        if w > 0 {
            sub.cv.oy = 1;
            crate::bar::row(&mut sub, st, &out, &mut one.iter(), 0, 1, true, 160);
        }
        w
    };
    if w <= 0 {
        ui.text_in(PX, r, "по событию", t.text_faint);
        return;
    }
    let img = crate::gfx::Img { w: canvas_w, h, px };
    ui.cv.push_clip(r);
    ui.cv.image_scaled(&img, module_sample_dst(r, canvas_w, h), 1.0);
    ui.cv.pop_clip();
}

/// «добавить»: всё, чего нет в баре (разделителей — сколько угодно), списком под кнопкой
fn add_list(ui: &mut Ui, st: &State, b: R, at: R) {
    let t = ui.t;
    let s = &st.set;
    let all: Vec<&String> = s
        .bar_left
        .iter()
        .chain(&s.bar_center)
        .chain(&s.bar_right)
        .collect();
    let free: Vec<&str> = ALL_MODULES
        .iter()
        .map(|m| m.0)
        .filter(|id| crate::features::module_on(id))
        .filter(|id| *id == "sep" || !all.iter().any(|m| m == id))
        .collect();
    // видимая часть вкладки: b сдвинут вверх на прокрутку
    let vis = R::new(b.x, b.y + crate::settings::scroll_of(st), b.w, b.h);
    // окошко не удлиняет вкладку: иначе она листалась бы без конца, пока оно открыто
    let reach = ui.cv.reach;
    // клик мимо — закрыть
    ui.zone(
        R::new(vis.x - 40, vis.y - 40, vis.w + 80, vis.h + 80),
        Act::SBarClose,
        Cur::Default,
    );
    // список встаёт туда, где больше места, и делится на колонки, чтобы были видны все модули
    let (below, above) = (vis.bottom() - at.bottom() - 4, at.y - 4 - vis.y);
    let up = above > below;
    let n = free.len() as i32;
    let cw = free
        .iter()
        .map(|id| ui.w(PX, mod_name(id)) + 40)
        .max()
        .unwrap_or(0)
        .max(at.w - 8);
    let fit = ((below.max(above) - 8) / 26).max(1);
    let max_cols = ((vis.right() - at.x - 8) / cw).max(1);
    let cols = ((n + fit - 1) / fit).clamp(1, max_cols);
    let rows = (n + cols - 1) / cols;
    let h = rows * 26 + 8;
    let y = if up { at.y - h - 4 } else { at.bottom() + 4 };
    let box_r = R::new(
        at.x,
        y.min(vis.bottom() - h).max(vis.y),
        cols * cw + 8,
        h,
    );
    ui.cv
        .pxbox(box_r, &BoxStyle::new(t.glass_panel(), t.red).shadow(4));
    ui.zone(box_r, Act::Block, Cur::Default);
    for (i, id) in free.into_iter().enumerate() {
        let (c, k) = (i as i32 / rows, i as i32 % rows);
        let r = R::new(box_r.x + 4 + c * cw, box_r.y + 4 + k * 26, cw, 24);
        if ui.hover(r) {
            ui.cv.fill(r, t.surface_hi);
        }
        ui.cv.icon("plus", r.x + 4, r.cy() - 7, 2, t.text_faint);
        if id == "sep" {
            ui.cv.sep(r.x + 26, r.cy(), t.text_dim);
        } else {
            ui.text_in(
                PX,
                R::new(r.x + 24, r.y, r.w - 28, r.h),
                mod_name(id),
                t.text,
            );
        }
        ui.zone(r, Act::SModNew(id.to_string()), Cur::Pointer);
    }
    ui.cv.reach = reach;
}

/// настройки модуля: окошко над шестерёнкой его строки (нет места — под строкой); строки в открытой
/// зоне нет — по центру вкладки
fn gear_dialog(ui: &mut Ui, st: &State, b: R, m: &str, row: Option<R>) {
    let t = ui.t;
    ui.zone(
        R::new(b.x - 40, b.y - 40, b.w + 80, b.h + 400),
        Act::SBarClose,
        Cur::Default,
    );
    let w = 380.min(b.w);
    // высота — по содержимому: пробный проход без рисования меряет, где кончаются строки
    let top = b.y + crate::settings::scroll_of(st);
    let probe = R::new(b.x + (b.w - w) / 2, top, w, 0);
    let (n0, bl) = (ui.zones.len(), ui.cv.blur.len());
    ui.cv.probe = true;
    ui.cv.push_clip(R::new(0, 0, 0, 0));
    let end = gear_body(ui, st, probe, m);
    ui.cv.pop_clip();
    ui.cv.probe = false;
    ui.zones.truncate(n0);
    ui.cv.blur.truncate(bl);
    let h = (end - top + 8).max(90);
    // окошко — посередине видимой части вкладки, как бы её ни пролистали
    let vis = st.sscroll_h.get().min(b.h).max(h);
    let d = match row {
        Some(r) => {
            let y = if r.y - 4 - h >= top { r.y - 4 - h } else { r.bottom() + 4 };
            R::new(r.right() - w, y.min(top + b.h - h).max(top), w, h)
        }
        None => R::new(
            b.x + (b.w - w) / 2,
            top + ((vis - h) / 3).max(24),
            w,
            h,
        ),
    };
    ui.cv
        .pxbox(d, &BoxStyle::new(t.glass_panel(), t.red).shadow(6));
    ui.zone(d, Act::Block, Cur::Default);
    ui.cv.icon("gear", d.x + 12, d.y + 12, 2, t.red);
    ui.text_in(
        PX,
        R::new(d.x + 34, d.y + 9, d.w - 70, 20),
        mod_name(m),
        t.text,
    );
    ui.ghost(
        R::new(d.right() - 30, d.y + 6, 24, 22),
        "close",
        Act::SBarClose,
    );
    ui.cv.fill(R::new(d.x + 1, d.y + 34, d.w - 2, 1), t.border);
    gear_body(ui, st, d, m);
}

/// строки настроек модуля в окошке d; возвращает низ последней
fn gear_body(ui: &mut Ui, st: &State, d: R, m: &str) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let (x, rw) = (d.x + 14, d.w - 28);
    let mut y = d.y + 46;
    let opt = |ui: &mut Ui, y: &mut i32, label: &str, val: &str, act: Act| {
        opt_btn(ui, R::new(x, *y, rw, 26), label, val, act);
        *y += 32;
    };
    let tog = |ui: &mut Ui, y: &mut i32, label: &str, on: bool, key: &'static str| {
        ui.toggle(R::new(x, *y, rw, 26), label, "", on, Act::SBool(key));
        *y += 32;
    };
    let num = |ui: &mut Ui, y: &mut i32, label: &str, key: &'static str| {
        num_btn(ui, R::new(x, *y, rw, 26), label, s.num(key), key);
        *y += 32;
    };
    let pick = |list: &[(&'static str, &'static str)], cur: &str| -> &'static str {
        list.iter().find(|v| v.0 == cur).map_or(list[0].1, |v| v.1)
    };
    match m {
        "workspaces" => opt(
            ui,
            &mut y,
            "вид",
            pick(
                &[("boxes", "квадраты с номером"), ("dots", "точки")],
                &s.ws_style,
            ),
            Act::Drop("ws_style"),
        ),
        "clock" => {
            tog(ui, &mut y, "секунды", s.clock_seconds, "clock_seconds");
            tog(ui, &mut y, "дата", s.clock_date, "clock_date");
            tog(ui, &mut y, "12 часов (AM/PM)", s.clock_12h, "clock_12h");
        }
        "gpu" => {
            opt(
                ui,
                &mut y,
                "вид",
                pick(GPU_STYLES, &s.gpu_style),
                Act::Drop("gpu_style"),
            );
            tog(ui, &mut y, "загрузка GPU", s.gpu_show_load, "gpu_show_load");
            tog(ui, &mut y, "температура", s.gpu_show_temp, "gpu_show_temp");
            opt(
                ui,
                &mut y,
                "видеопамять",
                pick(GPU_VRAM, &s.gpu_vram),
                Act::Drop("gpu_vram"),
            );
            tog(ui, &mut y, "значок вместо подписи", s.gpu_icon, "gpu_icon");
        }
        "cpu" | "ram" | "disk" => opt(
            ui,
            &mut y,
            "вид",
            pick(
                &[("gauge", "шкала"), ("graph", "график"), ("number", "число")],
                &s.cpu_style,
            ),
            Act::Drop("cpu_style"),
        ),
        "fan" => opt(
            ui,
            &mut y,
            "вид",
            pick(
                &[
                    ("gauge", "шкала"),
                    ("graph", "график"),
                    ("number", "число"),
                    ("rpm", "значок и обороты"),
                ],
                &s.fan_style,
            ),
            Act::Drop("fan_style"),
        ),
        "temp" => opt(
            ui,
            &mut y,
            "вид",
            if s.temp_style == "compact" {
                "коротко"
            } else {
                "как у процессора"
            },
            Act::Drop("temp_style"),
        ),
        "tray" => {
            let mode = match s.tray_mode.as_str() {
                "arrow" => "всё под стрелкой",
                "hybrid" => "закреплённые в баре, остальные под стрелкой",
                _ => "все значки в баре",
            };
            opt(ui, &mut y, "вид", mode, Act::Drop("tray_mode"));
            if s.tray_mode == "hybrid" {
                ui.text_in(
                    PX,
                    R::new(x, y - 4, rw, 18),
                    "закрепить — правый щелчок по значку",
                    t.text_faint,
                );
                y += 18;
            }
        }
        "media" => {
            let eq = if s.media_viz == "off" {
                "выкл"
            } else {
                crate::widgets::name_of(crate::widgets::STYLES, &s.media_viz)
            };
            opt(ui, &mut y, "эквалайзер", eq, Act::Drop("media_viz"));
        }
        "bat" => {
            tog(
                ui,
                &mut y,
                "прятать полную батарею",
                s.bat_hide_full,
                "bat_hide_full",
            );
            tog(ui, &mut y, "время вместо процентов", s.bat_time, "bat_time");
        }
        "tasks" => {
            num(ui, &mut y, "ширина кнопки", "task_width");
            num(ui, &mut y, "зазор между окнами", "bar_task_gap");
        }
        "sep" => {
            let style = pick(
                &[
                    ("dots", "точки"),
                    ("line", "черта"),
                    ("blocks", "матрица"),
                    ("gap", "пусто"),
                ],
                &s.bar_sep,
            );
            opt(ui, &mut y, "вид", style, Act::Drop("bar_sep"));
            opt(
                ui,
                &mut y,
                "цвет",
                pick(
                    &[
                        ("border", "рамка"),
                        ("accent", "акцент"),
                        ("dim", "тусклый"),
                    ],
                    &s.bar_sep_color,
                ),
                Act::Drop("bar_sep_color"),
            );
            num(ui, &mut y, "ширина", "bar_sep_w");
        }
        "launcher" => {
            ui.text_in(
                PX,
                R::new(x, y, rw, 20),
                "команда (её же запускает кнопка в доке)",
                t.text_dim,
            );
            y += 24;
            let focused = st.field_focus == Some("launcher_cmd");
            // пусто — встроенный лаунчер (если собран)
            let hint = if !s.launcher_cmd.is_empty() {
                s.launcher_cmd.as_str()
            } else if crate::features::LAUNCHER {
                "пусто — встроенный лаунчер"
            } else {
                "fuzzel, rofi -show drun, …"
            };
            ui.field(
                R::new(x, y, rw, 28),
                &st.launcher_field,
                hint,
                focused,
                false,
                Act::SField("launcher_cmd"),
            );
            y += 34;
            ui.button(
                R::new(x, y, rw, 26),
                "применить",
                "check",
                Tone::Primary,
                false,
                true,
                Act::SCycle("launcher_apply"),
            );
        }
        "notif" => {
            tog(ui, &mut y, "не беспокоить", s.dnd, "dnd");
            tog(ui, &mut y, "тихо при демонстрации", s.cast_dnd, "cast_dnd");
        }
        "night" => tog(ui, &mut y, "ночной свет", s.night, "night"),
        "jobs" => {
            opt(
                ui,
                &mut y,
                "процент",
                pick(JOBS_PCT, &s.jobs_pct),
                Act::Drop("jobs_pct"),
            );
            opt(
                ui,
                &mut y,
                "подпись",
                pick(JOBS_LABEL, &s.jobs_label),
                Act::Drop("jobs_label"),
            );
            opt(
                ui,
                &mut y,
                "без задач",
                pick(JOBS_IDLE, &s.jobs_idle),
                Act::Drop("jobs_idle"),
            );
            opt(
                ui,
                &mut y,
                "скорость",
                pick(JOBS_SPEED, &s.jobs_speed),
                Act::Drop("jobs_speed"),
            );
            opt(
                ui,
                &mut y,
                "цвет",
                pick(JOBS_COLOR, &s.jobs_color),
                Act::Drop("jobs_color"),
            );
            tog(
                ui,
                &mut y,
                "уведомлять, когда готово",
                s.jobs_notify,
                "jobs_notify",
            );
            tog(
                ui,
                &mut y,
                "пакетники (pacman, paru, flatpak)",
                s.jobs_pkg,
                "jobs_pkg",
            );
            tog(
                ui,
                &mut y,
                "сборки (cargo, make, npm)",
                s.jobs_build,
                "jobs_build",
            );
            tog(ui, &mut y, "загрузки браузера", s.jobs_dl, "jobs_dl");
            tog(ui, &mut y, "curl, wget, git", s.jobs_fetch, "jobs_fetch");
            tog(ui, &mut y, "таймеры", s.jobs_timers, "jobs_timers");
        }
        _ => {}
    }
    y
}

/// живое превью: настоящий бар (тот же bar::draw) на обоях, уменьшенный под ширину вкладки.
/// Ширина «экрана» — по модулям с запасом, а не 1920: иначе текст сжимается в кашу
fn live_preview(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let s = &st.set;
    // монитор с фокусом: столы и окна рисуются для своего монитора
    let out = st.wm.focused_output();
    let frame = R::new(b.x, y, b.w, 118);
    if crate::bar::vert(s) {
        return live_preview_v(ui, st, b, frame, &out);
    }
    let inner = frame.inset(1);
    ui.cv.pxbox(frame, &BoxStyle::new(t.surface_hi.alpha(1.0), crate::theme::CLEAR).radius(0));
    ui.cv.push_clip(inner);
    // обои — как на столе, по заполнению
    if let Some(img) = &crate::wall::shown(st) {
        let k = (inner.w as f32 / img.w.max(1) as f32).max(inner.h as f32 / img.h.max(1) as f32);
        let (dw, dh) = (
            (img.w as f32 * k).ceil() as i32,
            (img.h as f32 * k).ceil() as i32,
        );
        ui.cv.image_scaled(
            img,
            R::new(inner.x + (inner.w - dw) / 2, inner.y + (inner.h - dh) / 2, dw, dh),
            1.0,
        );
    }
    // ширина «экрана»: модули бара с запасом, не меньше самого превью
    let natural = {
        let mut px = vec![0u32; 4];
        let mut sub = Ui {
            cv: crate::gfx::Canvas::new(&mut px, 2, 2),
            f: &mut *ui.f,
            ic: &mut *ui.ic,
            t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        let mut w = 0;
        for l in [&s.bar_left, &s.bar_center, &s.bar_right] {
            w += crate::bar::row(&mut sub, st, &out, &mut l.iter(), 0, 1, false, 160);
        }
        w + s.num("bar_pad_l") + s.num("bar_pad_r") + 2 * s.num("bar_mid") + 40
    };
    // Масштаб — по самому бару, а не по «экрану»: бар почти во всю ширину превью, но не крупнее
    // настоящего. Экран под ним может уходить за края рамки — его ширина в подписи ниже.
    // «Экран» подобран так, чтобы бар в нём вышел шириной natural (или ширина превью)
    let pc = s.num("bar_width_pc").clamp(10, 100);
    let want = natural.max(inner.w - 16);
    let vw = (want * 100 / pc + 2 * s.num("bar_margin")).clamp(inner.w, 4000);
    let (top, side, sh) = crate::bar::geo(s, vw);
    let bw = (vw - 2 * side).max(1);
    let mut px = vec![0u32; (bw * sh) as usize];
    {
        let mut sub = Ui {
            cv: crate::gfx::Canvas::new(&mut px, bw, sh),
            f: &mut *ui.f,
            ic: &mut *ui.ic,
            t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        crate::bar::draw(&mut sub, st, &out, bw, sh);
    }
    // у полосы во всю ширину — край в край, у плашки — с полями, чтобы было видно, что она парит
    let room = if side > 0 { inner.w - 24 } else { inner.w };
    let k = (room as f32 / bw as f32).min(1.0);
    let sc = |v: i32| (v as f32 * k).round() as i32;
    let (dw, dh) = (sc(bw).max(1), sc(sh).max(1));
    let low = crate::bar::low(s);
    let dy = if low {
        inner.bottom() - sc(top) - dh
    } else {
        inner.y + sc(top)
    };
    let img = crate::gfx::Img { w: bw, h: sh, px };
    let dx = inner.x + (inner.w - dw) / 2;
    if k >= 0.999 {
        ui.cv.image_scaled(&img, R::new(dx, dy, dw, dh), 1.0);
    } else {
        ui.cv.image_smooth(&img, R::new(dx, dy, dw, dh), 1.0);
    }
    ui.cv.pop_clip();
    // подпись под превью
    let info = crate::tf!(
        "{} · {}% ширины{}",
        "{} · {}% wide{}",
        crate::i18n::tr(if low { "снизу" } else { "сверху" }),
        pc,
        match s.bar_hide.as_str() {
            "smart" => crate::i18n::tr(" · автоскрытие: умно"),
            "always" => crate::i18n::tr(" · автоскрытие: всегда"),
            _ => "",
        }
    );
    ui.text_in(PX, R::new(b.x, frame.bottom() + 4, b.w, 18), &info, t.text_faint);
    frame.bottom() + 28
}

/// предпросмотр бокового бара: столбец у своего края рамки, рамка — по его длине
fn live_preview_v(ui: &mut Ui, st: &State, b: R, frame: R, out: &str) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let natural = {
        let mut px = vec![0u32; 4];
        let mut sub = Ui {
            cv: crate::gfx::Canvas::new(&mut px, 2, 2),
            f: &mut *ui.f,
            ic: &mut *ui.ic,
            t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        crate::bar::natural_len(&mut sub, st, out) + 40
    };
    let pc = s.num("bar_width_pc").clamp(10, 100);
    let vh = (natural.max(240) * 100 / pc + 2 * s.num("bar_margin")).clamp(240, 4000);
    let (top, side, th) = crate::bar::geo(s, vh);
    let bh = (vh - 2 * side).max(1);
    let mut px = vec![0u32; (th * bh) as usize];
    {
        let mut sub = Ui {
            cv: crate::gfx::Canvas::new(&mut px, th, bh),
            f: &mut *ui.f,
            ic: &mut *ui.ic,
            t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        crate::bar::draw(&mut sub, st, out, th, bh);
    }
    // рамка выше обычной: столбец виден целиком, пока не длиннее 380 px, дальше — уменьшен
    let fh = (bh + 2 * top + 16).clamp(frame.h, 380);
    let frame = R::new(frame.x, frame.y, frame.w, fh);
    let inner = frame.inset(1);
    ui.cv.pxbox(frame, &BoxStyle::new(t.bg, t.border));
    ui.cv.push_clip(inner);
    if let Some(img) = &crate::wall::shown(st) {
        let k = (inner.w as f32 / img.w.max(1) as f32).max(inner.h as f32 / img.h.max(1) as f32);
        let (dw, dh) = (
            (img.w as f32 * k).ceil() as i32,
            (img.h as f32 * k).ceil() as i32,
        );
        ui.cv.image_scaled(
            img,
            R::new(inner.x + (inner.w - dw) / 2, inner.y + (inner.h - dh) / 2, dw, dh),
            1.0,
        );
    }
    let room = inner.h - if side > 0 { 16 } else { 0 };
    let k = (room as f32 / bh as f32).min(1.0);
    let sc = |v: i32| (v as f32 * k).round() as i32;
    let (dw, dh) = (sc(th).max(1), sc(bh).max(1));
    let dx = if s.bar_pos == "right" {
        inner.right() - sc(top) - dw
    } else {
        inner.x + sc(top)
    };
    let dy = inner.y + (inner.h - dh) / 2;
    let img = crate::gfx::Img { w: th, h: bh, px };
    if k >= 0.999 {
        ui.cv.image_scaled(&img, R::new(dx, dy, dw, dh), 1.0);
    } else {
        ui.cv.image_smooth(&img, R::new(dx, dy, dw, dh), 1.0);
    }
    ui.cv.pop_clip();
    let edge = crate::bar::EDGES.iter().find(|e| e.0 == s.bar_pos).map_or("слева", |e| e.1);
    let info = crate::tf!(
        "{} · {}% высоты{}",
        "{} · {}% tall{}",
        crate::i18n::tr(edge),
        pc,
        match s.bar_hide.as_str() {
            "smart" => crate::i18n::tr(" · автоскрытие: умно"),
            "always" => crate::i18n::tr(" · автоскрытие: всегда"),
            _ => "",
        }
    );
    ui.text_in(PX, R::new(b.x, frame.bottom() + 4, b.w, 18), &info, t.text_faint);
    frame.bottom() + 28
}

/// пресеты формы: (подпись, плавает, ширина %, отступ, скругление). Только форма — модули и
/// их порядок не трогаются. За ними — переключатель «раздельный» (три плашки вместо одной)
pub const SHAPES: [(&str, bool, i32, i32, i32); 3] = [
    ("плоский", false, 100, 6, 0),
    ("плавающий", true, 100, 8, 3),
    ("капсула", true, 60, 8, 8),
];

/// какой пресет совпадает с текущими настройками (островок — ни один)
fn shape_now(s: &crate::config::Settings) -> Option<usize> {
    if s.bar_island {
        return None;
    }
    SHAPES.iter().position(|&(_, f, w, m, r)| {
        s.bar_float == f
            && s.num("bar_width_pc") == w
            && (!f || s.num("bar_margin") == m)
            && s.num("bar_radius") == r
    })
}

/// ряд пресетов формы с мини-превью: экран и бар на нём
fn shape_presets(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let n = SHAPES.len() as i32 + 1;
    let gap = 8;
    let tw = (b.w - gap * (n - 1)) / n;
    let th = 64;
    let cur = shape_now(s);
    let split = s.bar_split && !s.bar_island;
    let low = crate::bar::low(s);
    for k in 0..n as usize {
        let r = R::new(b.x + k as i32 * (tw + gap), y, tw, th);
        let on = if k == SHAPES.len() {
            split
        } else {
            cur == Some(k) && !(k == 0 && split)
        };
        let hov = ui.hover(r);
        ui.cv.pxbox(
            r,
            &BoxStyle::new(
                if hov { t.surface_hi } else { t.surface },
                if on { t.red } else { t.border },
            ),
        );
        // «экран» превью
        let scr = R::new(r.x + 8, r.y + 8, r.w - 16, r.h - 30);
        ui.cv.fill(scr, t.bg);
        let bh = 5;
        let ink = if on { t.red } else { t.text_dim };
        // «раздельный» показан плоским; плавающий и капсула — тремя частями, когда он включён
        let (f, w, rad) = match SHAPES.get(k) {
            Some(&(_, f, w, _, rad)) => (f, w, rad),
            None => (false, 100, 0),
        };
        let parts = k == SHAPES.len() || (split && k > 0);
        let inset = if f { 3 } else { 0 };
        let bars = if crate::bar::vert(s) {
            // боковой: столбик у своего края, длина — доля высоты экрана
            let bl = scr.h * w / 100;
            let bl = if inset > 0 { bl.min(scr.h - 2 * inset) } else { bl };
            let by = scr.y + (scr.h - bl) / 2;
            let bx = if s.bar_pos == "right" {
                scr.right() - bh - inset
            } else {
                scr.x + inset
            };
            let ph = (bl / 5).max(4);
            if parts {
                vec![
                    R::new(bx, by, bh, ph),
                    R::new(bx, by + (bl - ph) / 2, bh, ph),
                    R::new(bx, by + bl - ph, bh, ph),
                ]
            } else {
                vec![R::new(bx, by, bh, bl)]
            }
        } else {
            let bw = scr.w * w / 100;
            let bw = if inset > 0 { bw.min(scr.w - 2 * inset) } else { bw };
            let bx = scr.x + (scr.w - bw) / 2;
            let by = if low {
                scr.bottom() - bh - inset
            } else {
                scr.y + inset
            };
            let pw = (bw / 5).max(4);
            if parts {
                vec![
                    R::new(bx, by, pw, bh),
                    R::new(bx + (bw - pw) / 2, by, pw, bh),
                    R::new(bx + bw - pw, by, pw, bh),
                ]
            } else {
                vec![R::new(bx, by, bw, bh)]
            }
        };
        for bar in bars {
            if rad > 0 {
                ui.cv.round_box(
                    bar,
                    &crate::gfx::RoundBox {
                        cell: 1,
                        rad: 2,
                        corners: [true; 4],
                        fill: ink,
                        outline: ink,
                        shadow: 0,
                    },
                );
            } else {
                ui.cv.fill(bar, ink);
            }
        }
        let label = SHAPES.get(k).map_or("раздельный", |p| p.0);
        ui.text_center(
            PX,
            R::new(r.x, r.bottom() - 22, r.w, 18),
            label,
            if on { t.text_hi } else { t.text_dim },
        );
        ui.zone(r, Act::BarShape(k), Cur::Pointer);
    }
    y + th + 14
}

/// вкладка «бар» под модулями: форма бара, отступы, плитки панели управления и схема. Вид самих
/// модулей — в их настройках (шестерёнка), здесь не повторяется
fn bar_layout(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    // ползунок по числу из config::NUMS: пределы и шаг — те же, что у стрелок
    let slider = |ui: &mut Ui, x: i32, y: i32, key: &'static str, label: &str, unit: &str| {
        let (lo, hi, step) = crate::config::NUMS
            .iter()
            .find(|n| n.0 == key)
            .map(|n| (n.1, n.2, n.3))
            .unwrap_or((0, 32, 1));
        let v = s.num(key);
        let steps = ((hi - lo) / step.max(1)).clamp(4, 16);
        ui.slider(
            R::new(x, y, half, 40),
            label,
            (v - lo) as f32 / (hi - lo).max(1) as f32,
            &format!("{v}{unit}"),
            steps,
            Act::SSlider(key, lo as f32, hi as f32, steps),
        );
    };

    // где бар и как прячется — плитками
    let mut y = title(ui, b.x, y, b.w, "расположение");
    let yl = crate::dock_preview::pick_row(
        ui,
        R::new(lx, y, half, 46),
        "край экрана",
        "bar_pos",
        crate::bar::edge(s),
        &[("bottom", "снизу"), ("top", "сверху"), ("left", "слева"), ("right", "справа")],
    );
    let yr = crate::dock_preview::pick_row(
        ui,
        R::new(rx, y, half, 46),
        "автоскрытие",
        "bar_hide",
        &s.bar_hide,
        &[("never", "никогда"), ("smart", "умно"), ("always", "всегда")],
    );
    y = yl.max(yr) + 10;
    let yl = crate::dock_preview::pick_row(
        ui,
        R::new(lx, y, half, 46),
        "середина",
        "bar_center_align",
        &s.bar_center_align,
        &[
            ("center", "по центру"),
            ("clock", "часы ровно"),
        ],
    );
    // справа от «середины» — галочки
    ui.toggle(
        R::new(rx, y + 20, half, 26),
        "плавает",
        "",
        s.bar_float,
        Act::SBool("bar_float"),
    );
    let edge = match crate::bar::edge(s) {
        "bottom" => "нижнего",
        "left" => "левого",
        "right" => "правого",
        _ => "верхнего",
    };
    ui.toggle(
        R::new(rx, y + 52, half, 40),
        "поверх полноэкранного",
        &crate::tf!(
            "курсор у {} края секунду",
            "pointer at the {} edge for a second",
            crate::i18n::tr(edge)
        ),
        s.bar_peek,
        Act::SBool("bar_peek"),
    );
    y = yl.max(y + 96) + 10;

    // размеры: у полосы во всю ширину нет ни отступа, ни углов
    y = title(ui, b.x, y, b.w, "размеры");
    // у бокового бара доля — от высоты экрана
    let along = if crate::bar::vert(s) { "длина" } else { "ширина" };
    if crate::bar::split(s) && crate::bar::vert(s) {
        // раздельный сбоку — по всей высоте экрана (bar::geo): доли длины у него нет
        ui.text_in(PX, R::new(lx, y + 12, half, 18), "раздельный сбоку — по всей высоте", ui.t.text_faint);
    } else {
        slider(ui, lx, y, "bar_width_pc", along, "%");
    }
    let strip = crate::bar::strip(s);
    // отступ действует только у плавающего бара (bar::geo): без «плавает» он прижат к краю.
    // Без отступа скругление встаёт на его место — справа от ширины, без пустой половины
    if s.bar_float {
        slider(ui, rx, y, "bar_margin", "отступ плавающего бара", " px");
        y += 50;
        slider(ui, lx, y, "bar_radius", "скругление", " px");
    } else if !strip {
        slider(ui, rx, y, "bar_radius", "скругление", " px");
    }
    y += 50;

    // отступы внутри бара
    y = title(ui, b.x, y, b.w, "отступы");
    slider(ui, lx, y, "bar_pad_l", "край в начале", " px");
    slider(ui, rx, y, "bar_pad_r", "край в конце", " px");
    y += 50;
    slider(ui, lx, y, "bar_gap", "между модулями", " px");
    slider(ui, rx, y, "bar_mid", "до середины", " px");
    y + 50
}

impl App {
    /// тащим фишку модуля: место считаем по рядам последнего кадра
    pub fn bar_drag(&mut self, a: &Act, zone: R, press: (f64, f64), x: f64, y: f64) {
        let (x, y) = (x as i32, y as i32);
        if self.st.bar_ed.drag.is_none() {
            let (from, name) = match a {
                Act::SModDrag(si, i) => {
                    let l = [
                        &self.st.set.bar_left,
                        &self.st.set.bar_center,
                        &self.st.set.bar_right,
                    ][*si];
                    let Some(m) = l.get(*i) else { return };
                    (Some((*si, *i)), m.clone())
                }
                Act::SModNew(id) => (None, id.to_string()),
                _ => return,
            };
            let off = (press.0 as i32 - zone.x, press.1 as i32 - zone.y);
            self.st.bar_ed.drag = Some(BDrag {
                from,
                name,
                x,
                y,
                off,
                target: None,
                at: std::time::Instant::now(),
            });
        }
        let areas = self.st.bar_ed.areas.get();
        let side = areas.iter().position(|r| {
            R::new(r.x - 8, r.y - 8, r.w + 16, r.h + 16).contains(x as f64, y as f64)
        });
        let target = side.map(|si| {
            let n = self
                .st
                .bar_ed
                .rects
                .borrow()
                .iter()
                .filter(|(s, _, r)| *s == si && r.y + r.h / 2 < y)
                .count();
            (si, n)
        });
        let Some(d) = self.st.bar_ed.drag.as_mut() else {
            return;
        };
        (d.x, d.y) = (x, y);
        if d.target != target {
            d.target = target;
            d.at = std::time::Instant::now();
        }
        self.dirty_panels();
    }

    /// отпустили: переставить (мимо рядов — фишка возвращается на место)
    pub fn bar_drop(&mut self) {
        let Some(d) = self.st.bar_ed.drag.take() else {
            return;
        };
        if let Some(target) = d.target {
            let open = self.st.bar_ed.zone;
            let s = &mut self.st.set;
            if d.from.is_none() {
                s.migrate_hidden_separators();
            }
            if s.place_bar_module(d.from, d.name, target, open) {
                self.settings_changed();
            }
        }
        self.dirty_panels();
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::*;

    #[test]
    fn gpu_preview_scales_instead_of_cropping() {
        let slot = R::new(4, 3, 240, 32);
        assert_eq!(module_sample_dst(slot, 240, 32), slot);
        let small = module_sample_dst(slot, 320, 32);
        assert_eq!((small.x, small.w, small.cy()), (slot.x, slot.w, slot.cy()));
        assert_eq!(small.h, 24);
    }
}

#[cfg(test)]
mod separator_canvas_tests {
    use super::*;
    use crate::{gfx::Canvas, wm::Wm};

    #[test]
    fn separator_canvas_click_hides_only_one_and_bar_order_is_unchanged() {
        let mut settings = Settings::default();
        settings.bar_island = false;
        settings.bar_sep = "line".into();
        settings.bar_sep_color = "accent".into();
        settings.bar_right = ["cpu", "sep", "ram", "sep", "temp", "sep", "clock", "sep", "settings"]
            .map(String::from).to_vec();
        let mut st = State::with_sys(settings, Wm::default(), crate::sys::Sys::default());
        let (w, h) = (600, 351);
        let mut px = vec![0xff171917; (w * h) as usize];
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let row_rect = |i| R::new(12, 66 + i as i32 * 31, w - 24, 28);
        let ui_font = &mut fonts;
        let ui_icons = &mut icons;
        let mut ui = Ui { cv: Canvas::new(&mut px, w, h), f: ui_font, ic: ui_icons, t: st.t,
            zones: vec![], ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr };
        for (i, id) in st.set.bar_right.iter().enumerate() {
            module_row(&mut ui, &st, row_rect(i), 2, i, id, true);
        }
        let sep_zones: Vec<_> = ui.zones.iter().filter_map(|z| match z.act {
            Act::SBarSepToggle(2, i) => Some(i), _ => None,
        }).collect();
        assert_eq!(sep_zones, [1, 3, 5, 7]);
        let click_row = row_rect(3);
        let (x, y) = (click_row.right() - 34, click_row.cy());
        let click = ui.zones.iter().rev().find(|z| z.r.contains(x as f64, y as f64)).unwrap().act.clone();
        let width_before = crate::bar::row(&mut ui, &st, "", &mut st.set.bar_right.iter(), 0, 1, false, 0);
        let width_before_rtl = -crate::bar::row(&mut ui, &st, "", &mut st.set.bar_right.iter().rev(), 0, -1, false, 0);
        assert_eq!(width_before, width_before_rtl);
        assert_eq!(click, Act::SBarSepToggle(2, 3));
        assert!(apply_bar_visibility(&mut st.set, &click));
        assert_eq!(st.set.bar_right.iter().filter(|id| st.set.bar_module_hidden(id)).count(), 1);
        assert_eq!(st.set.bar_right, ["cpu", "sep", "ram", "sep:hidden", "temp", "sep", "clock", "sep", "settings"]);
        assert!(!st.set.bar_hidden.contains(&"sep".to_string()));
        let mut after_modules = st.set.bar_right.iter();
        let width_after = crate::bar::row(&mut ui, &st, "", &mut after_modules, 0, 1, false, 0);
        let width_after_rtl = -crate::bar::row(&mut ui, &st, "", &mut st.set.bar_right.iter().rev(), 0, -1, false, 0);
        let sep_delta = st.set.num("bar_sep_w") + st.set.num("bar_gap");
        assert_eq!(width_before - width_after, sep_delta);
        assert_eq!(width_after, width_after_rtl);
        let mut unrelated = st.set.clone();
        assert!(apply_bar_visibility(&mut unrelated, &Act::SModHide("cpu".into())));
        assert!(unrelated.bar_module_hidden("cpu"));
        assert_eq!(unrelated.bar_right, st.set.bar_right);
        drop(ui);

        px.fill(0xff171917);
        let mut ui = Ui { cv: Canvas::new(&mut px, w, h), f: &mut fonts, ic: &mut icons, t: st.t,
            zones: vec![], ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr };
        ui.cv.fill(R::new(0, 0, w, 32), st.t.panel);
        ui.cv.fill(R::new(0, 31, w, 1), st.t.border);
        crate::bar::row(&mut ui, &st, "", &mut st.set.bar_right.iter().rev(), w - 12, -1, true, 0);
        crate::settings::title(&mut ui, 12, 38, w - 24, "модули бара");
        for (i, id) in st.set.bar_right.iter().enumerate() {
            module_row(&mut ui, &st, row_rect(i), 2, i, id, true);
        }
        drop(ui);
        if let Some(path) = std::env::var_os("HIKARI_SEPARATOR_QA_PNG") {
            let img = image::RgbImage::from_raw(w as u32, h as u32, px.iter()
                .flat_map(|p| [(*p >> 16) as u8, (*p >> 8) as u8, *p as u8]).collect()).unwrap();
            img.save(std::path::PathBuf::from(path)).unwrap();
        }
    }
}
