//! Настройки полки: вкладка нового окна и прежняя вкладка старого (её убирать — по слову пользователя).

use crate::app::State;
use crate::cardfan::{self, Corner, Phase};
use crate::font::PX;
use crate::gfx::{Tilt, TiltFill, R};
use crate::motion::{key, CALM, LIVELY};
use crate::setnew::{caption, card, plate, row, toggles, wallpaper, Kind};
use crate::shelf::{FORMATS, SMALL};
use crate::ui::{Act, Cur, Field, Ui};

/// места веера, как они лежат на экране: ряды сверху вниз
pub(crate) const PLACES: [(&str, &str); 6] = [
    ("tl", "сверху слева"), ("tr", "сверху справа"),
    ("l", "слева"), ("r", "справа"),
    ("bl", "снизу слева"), ("br", "снизу справа"),
];

/// Мини-экран с обоями: щелчок ставит веер в угол или к середине края; возвращает низ
fn place(ui: &mut Ui, st: &State, b: R) -> i32 {
    let (t, s) = (ui.t, &st.set);
    let w = (b.w - 32).min(420);
    let h = w * 9 / 16;
    let c = R::new(b.x, b.y, b.w, h + 60);
    plate(ui, c, true, true, t.surface);
    let p = R::new(c.x + (c.w - w) / 2, c.y + 16, w, h);
    crate::barpop::picture(ui, p, 16, |ui| {
        wallpaper(ui, st, p);
        ui.cv.fill(p, t.bg.alpha(0.35));
    });
    let zoom = w as f32 / 420.0;
    let (qw, qh) = (78 * w / 420, 20 * w / 420);
    ui.cv.push_clip(p);
    for (i, (id, _)) in PLACES.into_iter().enumerate() {
        let (col, line) = (i as i32 % 2, i as i32 / 2);
        let cell = R::new(p.x + col * p.w / 2, p.y + line * p.h / 3, p.w / 2, p.h / 3);
        let on = s.shelf_corner == id;
        // прежний веер складывается в свой край, новый раскрывается из своего
        let goal = if on { 1.0 } else { 0.0 };
        let k = st.shelf.motion.one(ui, st, key(0x5e24, i as u32), goal, goal, LIVELY);
        if !on {
            let a = (if ui.hover(cell) { 0.55 } else { 0.25 }) * (1.0 - k.clamp(0.0, 1.0));
            let x = if col == 0 { p.x + 10 } else { p.right() - 10 - qw };
            let q = R::new(x, [p.y + 10, p.y + (p.h - qh) / 2, p.bottom() - 10 - qh][line as usize], qw, qh);
            ui.cv.smooth_rect(q, q.h as f32 / 2.0, t.surface.alpha(a), t.text.alpha(a), 1.0);
        }
        if k > 0.01 {
            let side = Corner::of(id);
            let (ox, oy) = side.edge();
            let at = (if side.right { p.right() } else { p.x } as f32, if side.mid { p.y + p.h / 2 } else if side.bottom { p.bottom() } else { p.y } as f32);
            // средняя — впереди и чуть выехала, как под курсором
            let a = k.clamp(0.0, 1.0);
            for d in [-2, -1, 2, 1, 0] {
                let th = 45.0 + d as f32 * cardfan::STEP;
                // настоящий веер, втрое меньше
                let p = cardfan::place(side, Phase::Fan, (d + 2) as usize, 2.0, 2, Some(2));
                let (x, y) = side.pos(th, p.r * k);
                let m = zoom / 3.0;
                let size = m * p.scale;
                let card = Tilt::new(at.0 + (x - ox) * m, at.1 + (y - oy) * m, cardfan::CW * size, cardfan::CH * size, cardfan::RAD * size, side.rot(th));
                let (fill, ring) = if d == 0 { (t.text_hi, t.bg) } else { (t.surface_hi.alpha(1.0), t.text_faint) };
                ui.cv.tilt(&card, TiltFill::Color(fill), a, None);
                ui.cv.tilt_ring(&card, 1.2, ring.alpha(a), 0.0);
            }
        }
        ui.zone(cell, Act::SPick("shelf_corner", id), Cur::Pointer);
    }
    ui.cv.pop_clip();
    let name = crate::widgets::name_of(&PLACES, &s.shelf_corner);
    ui.text_center(PX, R::new(c.x, p.bottom() + 10, c.w, 24), name, t.text_dim);
    c.bottom() + 12
}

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
    let y = card(ui, st, b.x, b.y, b.w, vec![row("карман", Kind::Toggle(s.shelf, Act::SBool("shelf")))]);
    if !s.shelf {
        return;
    }
    let y = caption(ui, b.x, y, b.w, "место: подержать там мышь полсекунды");
    let y = place(ui, st, R::new(b.x, y, b.w, 0));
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
