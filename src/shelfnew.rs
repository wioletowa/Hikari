//! Настройки полки: вкладка нового окна и прежняя вкладка старого (её убирать — по слову пользователя).

use crate::app::State;
use crate::font::PX;
use crate::gfx::R;
use crate::setnew::{caption, card, plate, row, Kind};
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
