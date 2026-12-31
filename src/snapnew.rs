// Вкладка «скриншоты» нового окна: тулбар, куда и как сохранять, запись экрана.
// Состав тулбара и перенос кнопок — в snapbar.rs, здесь их рисунок.

use crate::app::State;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::R;
use crate::i18n::select;
use crate::record_opts::{FORMATS, QUALITY, SIZES};
use crate::setnew::{caption, card, flag, note, plate, row, Kind, Row};
use crate::snapbar::{acts, is_tool, pool, slot, tool_tip, tools, Slot, DEF_ACTS, DEF_TOOLS};
use crate::theme::CLEAR;
use crate::ui::{Act, Cur, Ui};
use crate::widgets::name_of;

const CHIP: i32 = 34;
const STEP: i32 = CHIP + 6;
/// под инструментом — цифра его места
const DIGIT: i32 = 20;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let y = toolbar(ui, st, b);
    let y = shot(ui, st, R::new(b.x, y, b.w, b.h));
    record(ui, st, R::new(b.x, y, b.w, b.h));
    // кнопка в руке — поверх всей вкладки
    if let Some(d) = &st.snap_ed.drag {
        if let Some(s) = slot(st, d.act) {
            let t = ui.t;
            let r = R::new(d.x - CHIP / 2, d.y - CHIP / 2, CHIP, CHIP);
            blob(ui, r, CHIP / 2, t.red);
            icon_mid(ui, r, &s.icon, 20, t.on_accent);
        }
    }
}

type Tip = Option<(R, String)>;

fn chip(ui: &mut Ui, r: R, s: &Slot, (live, out): (bool, bool)) {
    let t = ui.t;
    let hot = live && ui.hover(r);
    blob(ui, r, CHIP / 2, if hot { t.dim } else if out { t.surface_hi } else { t.border });
    let ink = if s.act == "record" { t.alert } else if hot || live && !out { t.text_hi } else { t.text_dim };
    icon_mid(ui, r, &s.icon, 20, ink);
}

/// сколько строк займут кнопки ряда. Место под ту, что тащат из запаса, есть заранее: карточка не прыгает
fn lines(st: &State, n: usize, k: usize, w: i32) -> i32 {
    let more = st.snap_ed.drag.as_ref().is_some_and(|d| is_tool(d.act) == (k == 0)) as usize;
    ((n + more).max(1) as i32 + w / STEP - 1) / (w / STEP)
}

/// ряд кнопок (0 — инструменты, 1 — остальные) с просветом там, куда встанет та, что в руке
fn line(ui: &mut Ui, st: &State, k: usize, list: &[Slot], b: R, tip: &mut Tip) {
    let (t, ed) = (ui.t, &st.snap_ed);
    let per = b.w / STEP;
    let high = if k == 0 { CHIP + DIGIT } else { STEP };
    let held = ed.drag.as_ref().filter(|d| is_tool(d.act) == (k == 0));
    // «выделение» стоит первым всегда: место 0 — сразу за ним
    let gap = held.and_then(|d| d.target).map(|g| g + (k == 0) as usize);
    let shown: Vec<&Slot> = list.iter().filter(|s| held.is_none_or(|d| d.act != s.act)).collect();
    let n = shown.len() + gap.is_some() as usize;
    let mut rest = shown.into_iter();
    for i in 0..n {
        let r = R::new(b.x + i as i32 % per * STEP, b.y + i as i32 / per * high, CHIP, CHIP);
        if k == 0 && i < 9 {
            ui.text_center(PX, R::new(r.x, r.bottom(), r.w, 18), &(i + 1).to_string(), t.text_dim);
        }
        if gap == Some(i) {
            ui.cv.smooth_rect(r, CHIP as f32 / 2.0, CLEAR, t.red, 2.0);
            continue;
        }
        let Some(s) = rest.next() else { break };
        let fixed = s.act == "t:select";
        chip(ui, r, s, (!fixed, false));
        if ui.hover(r) && ed.drag.is_none() {
            let name = if k == 0 { tool_tip(s, i) } else { s.name.clone() };
            let text = if fixed { format!("{name} · {}", select("всегда первое", "always first")) } else { name };
            *tip = Some((r, text));
        }
        if !fixed {
            ed.chips.borrow_mut().push((k, r));
            ui.zone(r, Act::SnapSlot(s.act), Cur::Grab);
        }
    }
}

fn toolbar(ui: &mut Ui, st: &State, b: R) -> i32 {
    let (t, ed) = (ui.t, &st.snap_ed);
    ed.chips.borrow_mut().clear();
    let mut tip: Tip = None;
    let mut y = b.y;
    let mut rows = [R::new(0, 0, 0, 0); 2];
    let inner = |r: R| R::new(r.x + 16, r.y + 12, r.w - 32, r.h);
    let w = b.w - 32;
    for (k, (name, list)) in [(select("инструменты", "tools"), tools(st)), (select("кнопки", "buttons"), acts(st))].into_iter().enumerate() {
        y = caption(ui, b.x, y, b.w, name);
        let n = lines(st, list.len(), k, w);
        let h = if k == 0 { n * (CHIP + DIGIT) + 18 } else { n * STEP + 18 };
        let r = R::new(b.x, y, b.w, h);
        plate(ui, r, true, true, t.surface);
        rows[k] = r;
        line(ui, st, k, &list, inner(r), &mut tip);
        y = r.bottom() + 12;
    }
    ed.rows.set(rows);
    y = note(ui, b, y, select("тащи, чтобы переставить; за край или правой кнопкой — убрать", "drag to reorder; drag out or right-click to remove"));

    // убранное и то, что предлагают плагины
    let out = pool(st);
    if !out.is_empty() {
        y = caption(ui, b.x, y, b.w, select("не в тулбаре — щёлкни, чтобы добавить", "not in the toolbar — click to add"));
        let per = w / STEP;
        let r = R::new(b.x, y, b.w, (out.len() as i32 + per - 1) / per * STEP + 18);
        plate(ui, r, true, true, t.surface);
        for (i, s) in out.iter().enumerate().filter(|(_, s)| ed.drag.as_ref().is_none_or(|d| d.act != s.act)) {
            let i = i as i32;
            let c = R::new(r.x + 16 + i % per * STEP, r.y + 12 + i / per * STEP, CHIP, CHIP);
            chip(ui, c, s, (true, true));
            if ui.hover(c) && ed.drag.is_none() {
                tip = Some((c, s.name.clone()));
            }
            ui.zone(c, Act::SnapSlot(s.act), Cur::Grab);
        }
        y = r.bottom() + 12;
    }
    if st.set.shot_tools != DEF_TOOLS || st.set.shot_acts != DEF_ACTS {
        y = card(ui, st, b.x, y, b.w, vec![row(select("сбросить тулбар", "reset the toolbar"), Kind::Press(Act::SnapSlotReset))]);
    }
    if let Some((r, s)) = tip {
        let tw = ui.w(PX, &s) + 28;
        let c = R::new((r.x + r.w / 2 - tw / 2).clamp(b.x, (b.right() - tw).max(b.x)), r.y - 34, tw, 30);
        blob(ui, c, 15, t.text);
        ui.text_center(PX, c, &s, t.bg.alpha(1.0));
    }
    y
}

fn shot(ui: &mut Ui, st: &State, b: R) -> i32 {
    let s = &st.set;
    let cap = |v: &str| crate::i18n::tr_cap(v).to_string();
    let y = caption(ui, b.x, b.y, b.w, select("снимок", "shot"));
    let y = card(ui, st, b.x, y, b.w, vec![
        row(select("куда", "where to"), Kind::Pick(cap(name_of(crate::snap::SAVES, &s.shot_save)), Act::Drop("shot_save"))),
        row(select("когда готов", "when done"), Kind::Pick(cap(name_of(crate::snap::CONFIRMS, &s.shot_confirm)), Act::Drop("shot_confirm"))),
        flag(select("лупа у курсора", "magnifier at the cursor"), s.shot_loupe, "shot_loupe"),
        flag(select("курсор на снимке", "pointer in the shot"), s.shot_pointer, "shot_pointer"),
        flag(select("уведомление", "notification"), s.shot_notify, "shot_notify"),
    ]);

    let y = caption(ui, b.x, y, b.w, select("папка и имя", "folder and name"));
    let r = R::new(b.x, y, b.w, crate::wallnew::FIELD);
    plate(ui, r, true, true, ui.t.surface);
    let ph = if s.shot_path.trim().is_empty() { crate::snap::DEFAULT_PATH } else { &s.shot_path };
    let on = st.field_focus == Some("shot_path");
    crate::wallnew::line(ui, r, (&st.shot_path_field, ph, on, false), Act::SField("shot_path"), "применить", true, "shot_path_apply");
    let (dir, name) = crate::snap::target(s);
    let y = note(ui, b, r.bottom() + 12, &crate::tf!("следующий снимок: {}", "next shot: {}", hikari_px::paths::pretty(&dir.join(name))));
    let mut y = note(ui, b, y, select(
        "шаблон strftime, как screenshot-path у niri (%d %m %y %Y %H %M %S); ~ — домашняя папка",
        "a strftime template like niri's screenshot-path (%d %m %y %Y %H %M %S); ~ is home",
    ));
    y = text_models(ui, st, b, y);
    // каких кнопок не будет без внешних программ
    for (bin, text) in [
        ("zbarimg", select("нет zbarimg: автоматическое чтение QR недоступно", "no zbarimg: automatic QR scanning unavailable")),
    ] {
        if !crate::proc::which(bin) {
            y = note(ui, b, y, text);
        }
    }
    y
}

/// чем читается текст со снимка: модели PaddleOCR (рус, англ) или tesseract
fn text_models(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    use crate::{cutout::mb, ocr::paddle};
    let (have, all) = (paddle::have(), paddle::size());
    let y = caption(ui, b.x, y, b.w, select("текст со снимка", "text from a shot"));
    let y = card(ui, st, b.x, y, b.w, vec![match st.ocr_dl {
        Some(d) => row("скачиваю", Kind::Value(format!("{} / {}", mb(d), mb(all)))),
        None if have => row(select("удалить PaddleOCR", "remove PaddleOCR"), Kind::Press(Act::SCycle("ocr_del"))),
        None => row(select("скачать PaddleOCR", "download PaddleOCR"), Kind::Press(Act::SCycle("ocr_dl"))),
    }]);
    let old = crate::proc::which("tesseract");
    let msg = if !st.ocr_err.is_empty() {
        st.ocr_err.clone()
    } else if have && crate::cutout::runtime().is_none() {
        crate::i18n::tr("нет onnxruntime: поставь пакет onnxruntime-cpu (или -cuda / -rocm для видеокарты)").to_string()
    } else if !have && !old {
        select("без PaddleOCR или tesseract кнопки «текст» не будет", "without PaddleOCR or tesseract there is no text button").to_string()
    } else if !have {
        crate::tf!("точнее и быстрее tesseract на русском и английском · {}", "more accurate and faster than tesseract for Russian and English · {}", mb(all))
    } else {
        return y;
    };
    note(ui, b, y, &msg)
}

fn pick(name: &'static str, list: &[(&'static str, &'static str)], now: &'static str, key: &'static str) -> Row<'static> {
    row(name, Kind::Pick(crate::i18n::tr_cap(name_of(list, now)).to_string(), Act::Drop(key)))
}

fn record(ui: &mut Ui, st: &State, b: R) {
    if !crate::features::RECORD {
        return;
    }
    let p = &st.set.record_settings;
    let y = caption(ui, b.x, b.y, b.w, "Запись экрана");
    let y = card(ui, st, b.x, y, b.w, vec![
        pick("качество", QUALITY, p.quality.key(), "record_quality"),
        pick("формат", FORMATS, p.format.key(), "record_format"),
        pick("размер видео", SIZES, p.size.key(), "record_size"),
        flag("Показывать курсор", p.show_cursor, "record_cursor"),
        flag("Запомнить выбор монитора", p.remember_monitor, "record_remember"),
    ]);
    let y = note(ui, b, y, "Первый раз нужно подтвердить. Дальше решает портал.");

    let dir = if p.directory.is_empty() {
        crate::i18n::tr("Видео/Hikari (XDG)").to_string()
    } else {
        hikari_px::paths::pretty(&p.configured_dir())
    };
    let free = !st.record_dir_picking;
    let press = |key| if free { Kind::Press(Act::SCycle(key)) } else { Kind::Value(String::new()) };
    let mut rows = vec![Row { name: "Папка сохранения", sub: &dir, icon: "folder", kind: press("record_dir_choose") }];
    if !p.directory.is_empty() {
        rows.push(row("по умолчанию", press("record_dir_reset")));
    }
    let y = card(ui, st, b.x, y, b.w, rows);
    note(ui, b, y, "Применяется со следующей записи · без звука");
}
