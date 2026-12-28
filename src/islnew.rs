// Настройки островка во вкладке «бар» нового окна: край и вид, модули свёрнутого строками, полоса и
// плитки раскрытого, на что он раздвигается. Перетаскивание и щелчки — те же, что в прежнем окне
// (island.rs: island_drag, island_drop, island_click).

use crate::aboutpages::{btn, pills};
use crate::app::State;
use crate::bartab::mod_name;
use crate::config::{bar_module_kind, ITile};
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::island::{self, cell_rect, DragWhat, IDrag, CELL, COLS, COUNTERS, EVENTS, GAP, MAX_ROWS, SLOTS, SLOT_MAX, TILES};
use crate::setnew::{caption, card, pixels, plate, row, toggles, Kind, Row, LINE};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};

pub fn tab(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let s = &st.set;
    let pics = |key: &'static str, set: &'static str, cur: &str, list: &[(&'static str, &'static str)]| {
        Kind::Pics(key, list.iter().map(|(v, n)| (*v, *n, cur == *v, Act::SPick(set, v))).collect())
    };
    let hides = [("never", "никогда"), ("smart", "умно"), ("always", "всегда")];
    let mut y = caption(ui, b.x, y, b.w, "расположение");
    let mut rows = vec![
        row("край экрана", pics("dock_side", "island_edge", &s.island_edge, island::EDGES)),
        row(
            "крепление",
            Kind::Choice(vec![
                ("вырастает из края", s.island_hang, Act::IslHang(true)),
                ("висит отдельно", !s.island_hang, Act::IslHang(false)),
            ]),
        ),
    ];
    if !s.island_hang {
        rows.push(row("отступ от края", pixels(s.num("bar_margin"), 0, 32, 2, "bar_margin")));
    }
    // меньше трёх шагов островок не слушается: углы у него всегда круглые
    let round = s.num("bar_radius").max(3);
    rows.push(row(
        "скругление",
        Kind::Slider((round - 3) as f32 / 5.0, format!("{} px", round * 2), Act::SSlider("bar_radius", 3.0, 8.0, 5)),
    ));
    rows.push(row("прятать", pics("dock_hide", "bar_hide", &s.bar_hide, &hides)));
    rows.push(Row {
        name: "поверх полноэкранного",
        sub: "секунду подержать мышь у края",
        kind: Kind::Toggle(s.bar_peek, Act::SBool("bar_peek")),
        icon: "",
    });
    y = card(ui, st, b.x, y, b.w, rows);

    y = caption(ui, b.x, y, b.w, "свёрнутый: строку можно тащить");
    y = modules(ui, st, R::new(b.x, y, b.w, 0));

    y = caption(ui, b.x, y, b.w, "раскрытый: полоса сверху");
    y = strip(ui, st, R::new(b.x, y, b.w, 0));

    y = caption(ui, b.x, y, b.w, "раскрытый: тащи плитку или её угол");
    y = tiles(ui, st, R::new(b.x, y, b.w, 0));

    y = caption(ui, b.x, y, b.w, "на что раздвигается");
    let list = EVENTS
        .iter()
        .map(|(k, name)| (*name, s.island_events.iter().any(|e| e == k), Act::IslEvent(k)))
        .collect();
    y = toggles(ui, b.x, y, b.w, list);
    in_hand(ui, st, b);
    y
}

/// модули свёрнутого строками, под ними — чего ещё можно добавить; возвращает низ
fn modules(ui: &mut Ui, st: &State, b: R) -> i32 {
    let s = &st.set;
    let ed = &st.isl_ed;
    let drag = ed.drag.as_ref().filter(|d| matches!(d.what, DragWhat::Mod(..)));
    let from = drag.and_then(|d| match &d.what {
        DragWhat::Mod(f, _) => *f,
        _ => None,
    });
    let items: Vec<(usize, &String)> = s.island_mods.iter().enumerate().filter(|(i, _)| Some(*i) != from).collect();
    let gap = drag.and_then(|d| d.slot).map(|g| g.min(items.len()));
    let n = items.len() + usize::from(gap.is_some());
    let mut y = b.y;
    let mut hit = vec![];
    let mut left = items.into_iter();
    for j in 0..n {
        let r = R::new(b.x, y, b.w, LINE);
        if Some(j) == gap {
            blob(ui, r.inset(3), 14, ui.t.dim.fade(0.6));
        } else if let Some((i, m)) = left.next() {
            let id = bar_module_kind(m);
            let mut btns = vec![("close", Act::IslModDel(i))];
            let open = st.bar_ed.open.as_deref() == Some(id);
            if crate::barnew::tunable(id) {
                btns.push(("gear", Act::SModGear(id.to_string(), i)));
            }
            crate::barnew::module_line(ui, st, r, (j == 0, j + 1 == n), m, Act::IslMod(i), btns, open);
            hit.push(r);
            if drag.is_none() && open && crate::barnew::tunable(id) {
                y = crate::barnew::options(ui, st, R::new(r.x + 20, r.bottom() + 8, r.w - 20, 0), id);
                continue;
            }
        }
        y += LINE + 2;
    }
    if n == 0 {
        let r = R::new(b.x, y, b.w, LINE);
        plate(ui, r, true, true, ui.t.surface);
        ui.text_center(PX, r, "пусто: добавь модуль", ui.t.text_dim);
        y += LINE + 2;
    }
    *ed.chips.borrow_mut() = hit;
    ed.chip_row.set(R::new(b.x, b.y, b.w, y - b.y));
    ed.lines.set(true);
    y += 8;
    let at = R::new(b.x, y, b.w, 0);
    y = pills(ui, at, y, vec![btn(if ed.add { "готово" } else { "добавить модуль" }, !ed.add, true, Act::IslModAdd)]) + 12;
    if ed.add {
        let free: Vec<_> = island::MODS
            .iter()
            .filter(|m| crate::features::module_on(m) && !s.island_mods.iter().any(|x| x == *m))
            .map(|m| btn(mod_name(m), false, true, Act::IslModNew(m)))
            .collect();
        if !free.is_empty() {
            y = pills(ui, at, y, free) + 14;
        }
    }
    y
}

/// Полоса раскрытого: часы посередине, по бокам до четырёх своих значков. Щелчок по значку убирает
/// его, «+» раскрывает список под полосой
fn strip(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let c = R::new(b.x, b.y, b.w, 68);
    plate(ui, c, true, true, t.surface);
    let w = (b.w - 32).min(COLS * CELL + (COLS - 1) * GAP);
    let r = R::new(c.x + (c.w - w) / 2, c.y + 12, w, 44);
    blob(ui, r, 22, t.border);
    ui.text_center(PX, r, "часы", t.text_dim);
    const D: i32 = 32;
    let sides = [&s.island_left, &s.island_right];
    for (side, list) in sides.into_iter().enumerate() {
        // слева — от края к часам, справа — тоже от края
        let at = |i: i32| {
            let off = 6 + i * (D + 2);
            R::new(if side == 0 { r.x + off } else { r.right() - off - D }, r.y + 6, D, D)
        };
        if list.iter().any(|m| m == "tray") {
            let far = at(SLOT_MAX as i32 - 1);
            let near = at(0);
            let x = near.x.min(far.x);
            let q = R::new(x, near.y, near.x.max(far.x) + D - x, D);
            let hov = ui.hover(q);
            blob(ui, q, D / 2, if hov { t.dim } else { t.surface_hi });
            ui.text_center(PX, q, if hov { "убрать трей" } else { "трей" }, t.text);
            ui.zone(q, Act::IslSlotDel(side, 0), Cur::Pointer);
            continue;
        }
        for i in 0..SLOT_MAX.min(list.len() + 1) {
            let q = at(i as i32);
            let hov = ui.hover(q);
            if let Some(m) = list.get(i) {
                blob(ui, q, D / 2, if hov { t.dim } else { t.surface_hi });
                let icon = SLOTS.iter().find(|x| x.0 == m).map_or("dots", |x| x.1);
                icon_mid(ui, q, if hov { "close" } else { icon }, 18, t.text_hi);
                ui.zone(q, Act::IslSlotDel(side, i), Cur::Pointer);
            } else {
                let open = st.isl_ed.slot_add == Some(side);
                if open || hov {
                    blob(ui, q, D / 2, if open { t.red } else { t.dim });
                }
                icon_mid(ui, q, "plus", 18, if open { t.on_accent } else { t.text_dim });
                ui.zone(q, Act::IslSlotAdd(side), Cur::Pointer);
            }
        }
    }
    let mut y = c.bottom() + 12;
    if let Some(side) = st.isl_ed.slot_add.filter(|x| *x < 2) {
        let free: Vec<_> = SLOTS
            .iter()
            .filter(|(m, _)| {
                crate::features::module_on(m)
                    && !s.island_left.iter().chain(&s.island_right).any(|x| x == m)
                    && (*m != "tray" || sides[side].is_empty())
            })
            .map(|(m, _)| btn(if *m == "tray" { "трей на всю сторону" } else { mod_name(m) }, false, true, Act::IslSlotNew(side, m)))
            .collect();
        if !free.is_empty() {
            y = pills(ui, R::new(b.x, y, b.w, 0), y, free) + 14;
        }
    }
    y
}

/// плитка как в настоящем островке: своими надписями, а не с больших букв окна настроек
fn sample(ui: &mut Ui, st: &State, tile: &ITile, r: R) {
    let own = std::mem::replace(&mut ui.tr, crate::i18n::tr);
    ui.cv.push_clip(r);
    island::draw_tile(ui, st, tile, r, false);
    ui.cv.pop_clip();
    ui.tr = own;
}

/// сетка плиток, под ней — чего ещё можно добавить и счётчики «нагрузки»; возвращает низ
fn tiles(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let s = &st.set;
    let ed = &st.isl_ed;
    let drag = ed.drag.as_ref();
    // клетки как в настоящем: сколько влезло там, столько и здесь
    let cell = ((b.w - 32 - (COLS - 1) * GAP) / COLS).clamp(48, CELL);
    let step = cell + GAP;
    let n = (island::rows(&s.island_tiles) + 1).min(MAX_ROWS);
    let c = R::new(b.x, b.y, b.w, n * step - GAP + 32);
    plate(ui, c, true, true, t.surface);
    let (gx, gy) = (c.x + (c.w - COLS * step + GAP) / 2, c.y + 16);
    ed.grid.set((gx, gy, cell, GAP));
    for i in 0..n * COLS {
        let (cx, cy) = (i % COLS, i / COLS);
        if island::fits(&s.island_tiles, None, cx, cy, 1, 1) {
            blob(ui, R::new(gx + cx * step, gy + cy * step, cell, cell), 16, t.border.fade(0.5));
        }
    }
    let place = |(x, y, w, h): (i32, i32, i32, i32)| cell_rect(gx, gy, cell, GAP, &ITile { x, y, w, h, ..Default::default() });
    for (i, tile) in s.island_tiles.iter().enumerate() {
        let mut r = place((tile.x, tile.y, tile.w, tile.h));
        match drag {
            Some(IDrag { what: DragWhat::Move(j), .. }) if *j == i => continue,
            // пока тянут за угол — уже новый размер
            Some(IDrag { what: DragWhat::Size(j), cell: Some(to), .. }) if *j == i => r = place(*to),
            _ => {}
        }
        sample(ui, st, tile, r);
        ui.zone(r, Act::IslTile(i), Cur::Grab);
        // угол — дужка: за неё меняют размер
        let hov = ui.hover(r) && drag.is_none();
        let q = R::new(r.right() - 20, r.bottom() - 20, 20, 20);
        ui.cv.push_clip(R::new(r.right() - 13, r.bottom() - 13, 13, 13));
        ui.cv.smooth_rect(
            R::new(r.right() - 32, r.bottom() - 32, 28, 28),
            12.0,
            CLEAR,
            if hov { t.text_hi } else { t.text_faint },
            2.0,
        );
        ui.cv.pop_clip();
        ui.zone(q, Act::IslSize(i), Cur::Pointer);
        let mut btns = vec![];
        if hov {
            btns.push(("close", Act::IslDel(i), false));
        }
        if tile.kind == "load" && (hov || ed.gear == Some(i)) {
            let open = ed.gear == Some(i);
            btns.push(("gear", if open { Act::IslClose } else { Act::IslGear(i) }, open));
        }
        for (k, (icon, act, on)) in btns.into_iter().enumerate() {
            let q = R::new(r.right() - 30 - 28 * k as i32, r.y + 4, 26, 26);
            blob(ui, q, 13, if on { t.red } else { t.dim.alpha(1.0) });
            icon_mid(ui, q, icon, 16, if on { t.on_accent } else { t.text_hi });
            ui.zone(q, act, Cur::Pointer);
        }
    }
    // куда ляжет: светлое — можно, красное — занято
    if let Some(d) = drag.filter(|d| matches!(d.what, DragWhat::Move(_) | DragWhat::New(_))) {
        if let Some(to) = d.cell {
            let skip = match d.what {
                DragWhat::Move(i) => Some(i),
                _ => None,
            };
            let ok = island::fits(&s.island_tiles, skip, to.0, to.1, to.2, to.3);
            blob(ui, place(to), 16, if ok { t.red } else { t.alert }.alpha(0.3));
        }
    }
    let mut y = c.bottom() + 12;
    let free: Vec<_> = TILES
        .iter()
        .filter(|k| !s.island_tiles.iter().any(|x| x.kind == k.0))
        .map(|k| btn(k.1, false, true, Act::IslNew(k.0)))
        .collect();
    if !free.is_empty() {
        y = pills(ui, R::new(b.x, y, b.w, 0), y, free) + 14;
    }
    if let Some((i, tile)) = ed.gear.and_then(|i| Some((i, s.island_tiles.get(i)?))).filter(|x| x.1.kind == "load") {
        y = caption(ui, b.x, y, b.w, "что в нагрузке");
        let has = |k: &str| tile.opts.iter().any(|o| o == k);
        y = toggles(ui, b.x, y, b.w, COUNTERS.iter().map(|(k, n)| (*n, has(k), Act::IslOpt(i, k))).collect());
        let number = has("number");
        y = card(ui, st, b.x, y, b.w, vec![row(
            "показывать",
            Kind::Choice(vec![
                ("со шкалой", !number, Act::IslOpt(i, "gauge")),
                ("только число", number, Act::IslOpt(i, "number")),
            ]),
        )]);
    }
    y
}

/// то, что тащат, — поверх всего
fn in_hand(ui: &mut Ui, st: &State, b: R) {
    let Some(d) = st.isl_ed.drag.as_ref() else { return };
    let (x, y) = (d.x - d.off.0, d.y - d.off.1);
    match &d.what {
        DragWhat::Move(i) => {
            let Some(tile) = st.set.island_tiles.get(*i) else { return };
            let (_, _, cell, gap) = st.isl_ed.grid.get();
            let r = cell_rect(x, y, cell, gap, &ITile { x: 0, y: 0, ..tile.clone() });
            ui.cv.pxbox(r, &BoxStyle::new(ui.t.surface_hi.alpha(1.0), CLEAR).shadow(4).radius(16));
            sample(ui, st, tile, r);
        }
        DragWhat::New(k) => {
            let name = island::tile_info(k).map_or("", |i| i.1);
            let r = R::new(x, y, ui.w(PX, name) + 32, 32);
            ui.cv.pxbox(r, &BoxStyle::new(ui.t.surface_hi.alpha(1.0), CLEAR).shadow(4).radius(16));
            ui.text_center(PX, r, name, ui.t.text_hi);
        }
        DragWhat::Mod(_, m) => crate::barnew::held(ui, x, y, b.w, m),
        DragWhat::Size(_) => {}
    }
}
