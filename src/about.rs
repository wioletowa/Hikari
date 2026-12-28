// Страница «о шелле»: всё о самом шелле под одной кнопкой внизу списка настроек. Сверху полоса
// вкладок-папок (вид — как в yami): о шелле, обновление, что нового, конфигурация с копиями. Сами
// вкладки — обычные (settings::Tab, у каждой свой ключ), поэтому `hikari msg settings news` и
// ссылки ведут прямо к нужной; эта страница только собирает их вместе.

use crate::app::State;
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::settings::{experimental, tab, Tab, EXPERIMENTAL};
use crate::ui::{Act, Cur, Ui};

pub const TABS: &[Tab] = &[
    tab("about", "о шелле", "about", crate::settabs::tab_about, "о шелле, версия, память, модули"),
    tab("update", "обновление", "down", crate::update::tab, "обновление, обновить, версия, github, пересобрать, модули сборки, компоновщик, откат"),
    tab("news", "что нового", "text", crate::news::tab, "новое, что нового, изменения, релиз, версия"),
    tab("config", "конфигурация", "save", crate::config_ui::tab, "конфигурация, импорт, экспорт, JSON, тест конфигурации, копии, резервные, бэкап, сохранить, вернуть, восстановить, файл настроек, открыть в редакторе"),
    tab("debug", "отладка", "bug", crate::debug::tab, "отладка, проверка, дебаг, debug, OSD, уведомление, зоны, анимации, перезапустить"),
];

/// сколько места полоса занимает над содержимым вкладки
pub const STRIP_H: i32 = 48;
/// высота корешка; открытый выше на LIFT
const TAB_H: i32 = 26;
const LIFT: i32 = 6;

pub fn has(id: &str) -> bool {
    TABS.iter().any(|t| t.id == id)
}

/// о чём сказать точкой: не прочитан релиз, найдено обновление или идёт сборка
pub(crate) fn news(st: &State, id: &str) -> bool {
    match id {
        "update" => st.upd.avail.is_some() || st.upd.building(),
        "news" => crate::news::unread(st),
        _ => false,
    }
}

/// точка у подписи: сборка — мигает, не прочитан релиз — дышит, найдено обновление — горит
pub(crate) fn dot(ui: &mut Ui, st: &State, id: &str, x: i32, cy: i32) {
    let t = ui.t;
    let ms = st.started.elapsed().as_millis();
    let k = if id == "news" {
        // яркость по синусу, период ~2 с
        let ph = st.started.elapsed().as_secs_f32() * std::f32::consts::PI;
        0.25 + 0.75 * (0.5 + 0.5 * ph.sin())
    } else if st.upd.building() && (ms / 400) % 2 == 1 {
        return;
    } else {
        1.0
    };
    ui.cv.pxbox(R::new(x, cy - 3, 6, 6), &BoxStyle::new(t.alert.alpha(k), crate::theme::CLEAR));
}

/// кнопка «о шелле» под списком настроек; есть что-то новое — ведёт сразу туда
pub fn side_button(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let sel = has(st.stab);
    let hov = ui.hover(r);
    if sel {
        ui.cv.pxbox(r, &BoxStyle::new(t.red, crate::theme::CLEAR));
    } else if hov {
        ui.cv.pxbox(r, &BoxStyle::new(t.surface, crate::theme::CLEAR));
    }
    let fg = if sel {
        t.on_accent
    } else if hov {
        t.text
    } else {
        t.text_dim
    };
    ui.cv.icon("about", r.x + 8, r.y + (r.h - 14) / 2, 2, fg);
    let w = ui.text_in(PX, R::new(r.x + 30, r.y, r.w - 34, r.h), "о шелле", fg);
    let hot = TABS.iter().map(|t| t.id).find(|id| news(st, id));
    if let Some(id) = hot {
        dot(ui, st, id, (r.x + 30 + w + 8).min(r.right() - 12), r.cy());
    }
    ui.zone(r, Act::STab(hot.unwrap_or("about")), Cur::Pointer);
}

/// корешки вкладок на черте; открытый выше остальных, в рамке акцента, и черта под ним разомкнута
/// Отдаёт значок «эксперимент» под курсором — подсказку к нему рисует окно
pub fn strip(ui: &mut Ui, st: &State, b: R) -> Option<R> {
    let t = ui.t;
    let line = b.y + LIFT + TAB_H;
    // в узком окне корешки со значками не помещаются — остаются подписи
    let texts: Vec<i32> = TABS.iter().map(|tb| ui.w(PX, tb.name)).collect();
    let gap = 4;
    let mark = |id: &str| if EXPERIMENTAL.contains(&id) { 20 } else { 0 };
    let full: i32 = texts.iter().map(|w| w + 46 + gap).sum::<i32>() + 20 - gap;
    let (pad, icon) = if full <= b.w { (12, 22) } else { (8, 0) };
    let mut x = b.x;
    let mut open = (b.x, b.x);
    let mut alert = None;
    for (tb, tw) in TABS.iter().zip(texts) {
        let sel = st.stab == tb.id;
        let hot = news(st, tb.id) && !sel;
        let w = pad * 2 + icon + tw + if hot { 12 } else { 0 } + mark(tb.id);
        let h = if sel { TAB_H + LIFT } else { TAB_H };
        let r = R::new(x, line - h, w, h);
        let hov = ui.hover(r);
        let (fill, edge, fg) = if sel {
            (t.selection.alpha(0.55), t.red, t.text_hi)
        } else if hov {
            (t.surface_hi, t.border, t.text)
        } else {
            (t.surface, t.border.alpha(0.5), t.text_dim)
        };
        // низ рамки уходит за черту: корешок открыт снизу
        ui.cv.push_clip(r);
        ui.cv
            .pxbox(R::new(r.x, r.y, r.w, r.h + 8), &BoxStyle::new(fill, edge));
        if sel {
            open = (r.x, r.right());
        }
        ui.cv.pop_clip();
        let mid = R::new(r.x + pad, r.y, w - pad, h);
        if icon > 0 {
            let c = if sel { t.red } else { fg };
            ui.cv.icon(tb.icon, mid.x, mid.y + (mid.h - 14) / 2, 2, c);
        }
        ui.text_in(PX, R::new(mid.x + icon, mid.y, mid.w - icon, mid.h), tb.name, fg);
        if hot {
            dot(ui, st, tb.id, r.right() - pad - 4, mid.cy());
        }
        ui.zone(r, Act::STab(tb.id), Cur::Pointer);
        if mark(tb.id) > 0 {
            let m = R::new(r.right() - pad - 14, mid.cy() - 7, 14, 14);
            experimental(ui, m);
            // своя зона: наведение перерисовывает окно, щелчок открывает ту же вкладку
            ui.zone(m, Act::STab(tb.id), Cur::Pointer);
            if ui.hover(m) {
                alert = Some(m);
            }
        }
        x += w + gap;
    }
    let c = t.red.alpha(0.7);
    ui.cv.fill(R::new(b.x, line - 1, open.0 + 1 - b.x, 1), c);
    ui.cv
        .fill(R::new(open.1 - 1, line - 1, b.right() - open.1 + 1, 1), c);
    alert
}
