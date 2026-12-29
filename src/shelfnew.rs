//! Настройки полки: вкладка нового окна и прежняя вкладка старого (её убирать — по слову пользователя).

use crate::app::State;
use crate::font::PX;
use crate::gfx::R;
use crate::motion::{key, CALM};
use crate::setnew::{caption, card, plate, row, toggles, Kind};
use crate::shelf::{FORMATS, SMALL};
use crate::ui::{Act, Field, Tone, Ui};

const CORNERS: [(&str, &str); 4] = [("br", "снизу справа"), ("bl", "снизу слева"), ("tr", "сверху справа"), ("tl", "сверху слева")];

fn dir_field(ui: &mut Ui, st: &State, r: R) {
    // набранное действует сразу; не в фокусе — то, что в настройках
    let focus = st.field_focus == Some("shelf_dir");
    let mut now = Field::default();
    now.set(&st.set.shelf_dir);
    let hint = hikari_px::paths::pretty(&crate::shelf::downloads_path());
    ui.field(r, if focus { &st.shelf_dir_field } else { &now }, &hint, focus, false, Act::SField("shelf_dir"));
}

/// раскрывающийся список форматов: по видам файлов, у каждого — переключатель
fn formats(ui: &mut Ui, st: &State, b: R) -> i32 {
    let s = &st.shelf;
    let k = s.motion.one(ui, st, key(0x5e1f, 9), 0.0, if s.list_open { 1.0 } else { 0.0 }, CALM).clamp(0.0, 1.0);
    if k <= 0.0 {
        return b.y;
    }
    let end = b.y + (s.list_h.get() as f32 * k).round() as i32;
    if k < 1.0 {
        ui.cv.push_clip(R::new(b.x, b.y, b.w, end - b.y));
    }
    let mut y = b.y;
    for (_, name, list) in FORMATS {
        y = caption(ui, b.x, y, b.w, name);
        let on = |k: &str| st.set.shelf_formats.iter().any(|x| x == k);
        y = toggles(ui, b.x, y, b.w, list.iter().map(|(k, f)| (if *f == SMALL { "сжатие" } else { *f }, on(k), Act::ShelfFormat(k))).collect());
    }
    s.list_h.set(y - b.y);
    if k < 1.0 {
        ui.cv.pop_clip();
        ui.anim = true;
        return end;
    }
    y
}

fn bad_dir(dir: &str) -> bool {
    !dir.is_empty() && !hikari_px::paths::expand(dir).is_absolute()
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = card(ui, st, b.x, b.y, b.w, vec![row("полка", Kind::Toggle(s.shelf, Act::SBool("shelf")))]);
    if !s.shelf {
        return;
    }
    let y = caption(ui, b.x, y, b.w, "угол: подержать в нём мышь полсекунды");
    let pics = CORNERS.iter().map(|(v, n)| (*v, *n, s.shelf_corner == *v, Act::SPick("shelf_corner", v))).collect();
    let y = card(ui, st, b.x, y, b.w, vec![row("место", Kind::Pics("shelf_corner", pics))]);
    let y = card(ui, st, b.x, y, b.w, vec![
        row("закрывать автоматически", Kind::Toggle(s.shelf_autoclose, Act::SBool("shelf_autoclose"))),
        row("открывать после записи видео", Kind::Toggle(s.shelf_clip_open, Act::SBool("shelf_clip_open"))),
    ]);
    let y = caption(ui, b.x, y, b.w, "конвертация");
    let levels = [("low", "низкое"), ("mid", "среднее"), ("high", "высокое")];
    let quality = levels.iter().map(|(v, n)| (*n, s.shelf_quality == *v, Act::SPick("shelf_quality", v))).collect();
    let fits = [("10", 10), ("20", 20), ("50", 50), ("100", 100)];
    let names: Vec<String> = fits.iter().map(|f| crate::tf!("{} МБ", "{} MB", f.0)).collect();
    let fits = fits.iter().zip(&names).map(|((v, n), name)| (name.as_str(), s.shelf_fit == *n, Act::SPick("shelf_fit", v))).collect();
    let all: usize = FORMATS.iter().map(|c| c.2.len()).sum();
    let count = crate::tf!("{} из {}", "{} of {}", s.shelf_formats.len(), all);
    let y = card(ui, st, b.x, y, b.w, vec![
        row("качество", Kind::Choice(quality)),
        row("сжимать видео до", Kind::Choice(fits)),
        row("форматы", Kind::Pick(count, Act::SCycle("shelf_list"))),
    ]);
    let y = formats(ui, st, R::new(b.x, y, b.w, 0));
    let y = caption(ui, b.x, y, b.w, "папка для картинок из браузера");
    let r = R::new(b.x, y, b.w, 52);
    plate(ui, r, true, true, ui.t.surface);
    dir_field(ui, st, R::new(r.x + 16, r.y + 12, r.w - 32, 28));
    if bad_dir(&s.shelf_dir) {
        ui.text_in(PX, R::new(b.x + 16, r.bottom() + 8, b.w - 32, 20), "путь начинается с / или ~, пока сохраняю в загрузки", ui.t.text_dim);
    }
}

/// Настройки → полка в прежнем окне
pub fn old_tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let mut y = crate::settings::title(ui, b.x, b.y, b.w, "полка");
    let row = |ui: &mut Ui, y: &mut i32, text, on, key| {
        ui.toggle(R::new(b.x, *y, b.w, 26), text, "", on, Act::SBool(key));
        *y += 32;
    };
    row(ui, &mut y, "полка", s.shelf, "shelf");
    if !s.shelf {
        return;
    }
    row(ui, &mut y, "закрывать автоматически", s.shelf_autoclose, "shelf_autoclose");
    row(ui, &mut y, "открывать после записи видео", s.shelf_clip_open, "shelf_clip_open");
    y = crate::settings::title(ui, b.x, y + 6, b.w, "папка для картинок из браузера");
    dir_field(ui, st, R::new(b.x, y, b.w, 28));
    y += 34;
    if bad_dir(&s.shelf_dir) {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "путь начинается с / или ~, пока сохраняю в загрузки", ui.t.text_dim);
        y += 24;
    }
    y = crate::settings::title(ui, b.x, y + 6, b.w, "качество конвертации");
    let w = (b.w - 12) / 3;
    for (i, (id, name)) in [("low", "низкое"), ("mid", "среднее"), ("high", "высокое")].into_iter().enumerate() {
        let tone = if s.shelf_quality == id { Tone::Primary } else { Tone::Plain };
        let r = R::new(b.x + i as i32 * (w + 6), y, w, 28);
        ui.button(r, name, "", tone, false, true, Act::SPick("shelf_quality", id));
    }
}
