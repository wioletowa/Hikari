// Вкладка «обои» нового окна: что на столе сейчас, откуда брать картинки, как показывать и сменять.
// Сами картинки выбирают в окне обоев (walls.rs): свои и Wallhaven.

use crate::app::State;
use crate::font::{px, PX};
use crate::gfx::R;
use crate::setnew::{caption, card, pill, plate, row, Kind, Row};
use crate::ui::{Act, Cur, Field, Ui};
use crate::wall::{edit_source, preview, FADES, FITS, TONES};

pub const FIELD: i32 = 54;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let mut y = now(ui, st, b);
    let one = &st.wall_edit_out;
    if !st.wall_output_names.is_empty() {
        let tr = |v: &str, none: &str| if v.is_empty() { crate::i18n::tr(none).to_string() } else { v.to_string() };
        let mut rows = vec![Row {
            name: "монитор",
            sub: "чьи обои меняются здесь",
            kind: Kind::Pick(tr(one, "общие обои"), Act::Drop("wall_target")),
            icon: "",
        }];
        if st.wall_output_names.len() > 1 || !s.wall_primary.is_empty() {
            rows.push(Row {
                name: "главный монитор",
                sub: "по нему берутся цвета и ставятся часы",
                kind: Kind::Pick(tr(&s.wall_primary, "авто"), Act::Drop("wall_primary")),
                icon: "",
            });
        }
        if !one.is_empty() && s.wall_outputs.contains_key(one) {
            rows.push(row("вернуть общие обои", Kind::Press(Act::SWall("inherit"))));
        }
        y = card(ui, st, b.x, y, b.w, rows);
    }

    y = caption(ui, b.x, y, b.w, "как показывать");
    let list = |key: &'static str, cur: &str, l: &[(&'static str, &'static str)]| {
        Kind::Choice(l.iter().map(|(v, n)| (*n, cur == *v, Act::SPick(key, v))).collect())
    };
    y = card(ui, st, b.x, y, b.w, vec![
        row("подгонка", list("wall_fit", &s.wall_fit, FITS)),
        row("окраска", list("wall_tone", &s.wall_tone, TONES)),
        row(
            "затемнение",
            Kind::Slider(s.wall_dim / 0.8, format!("{:.0}%", s.wall_dim * 100.0), Act::SSlider("wall_dim", 0.0, 0.8, 16)),
        ),
        row("атмосфера на столе", Kind::Toggle(s.wall_air, Act::SBool("wall_air"))),
    ]);

    y = caption(ui, b.x, y, b.w, "смена обоев");
    let fade = FADES.iter().find(|x| x.0 == s.wall_fade).map_or("", |x| x.1);
    let mut rows = vec![row("как сменяются", Kind::Pick(crate::i18n::tr(fade).to_string(), Act::Drop("wall_fade")))];
    if s.wall_fade != "none" {
        rows.push(row(
            "длительность",
            Kind::Slider(
                (s.wall_fade_time - 0.3) / 3.7,
                crate::tf!("{:.1} с", "{:.1} s", s.wall_fade_time),
                Act::SSlider("wall_fade_time", 0.3, 4.0, 37),
            ),
        ));
    }
    y = card(ui, st, b.x, y, b.w, rows);

    y = caption(ui, b.x, y, b.w, "файлы");
    let dir = if s.wall_dir.trim().is_empty() { "~/Pictures/Wallpapers" } else { &s.wall_dir };
    // путь — как есть, без перевода
    let r = R::new(b.x, y, b.w, FIELD);
    plate(ui, r, true, false, if ui.hover(r) { ui.t.surface_hi } else { ui.t.surface });
    let t = ui.t;
    ui.text_in(PX, R::new(r.x + 16, r.y + 7, r.w - 60, 20), "папка с обоями", t.text);
    ui.cv.text_in(ui.f, px(14), R::new(r.x + 16, r.y + 28, r.w - 60, 18), dir, t.text_dim);
    ui.cv.icon_px("right", r.right() - 34, r.cy() - 9, 18, t.text_dim);
    ui.zone(r, Act::SWall("dir"), Cur::Pointer);
    y += FIELD + 2;
    field(ui, st, R::new(b.x, y, b.w, FIELD), "wall", &st.wall_field, "путь к картинке", "wall_apply", true);
    y += FIELD + 12;

    if !crate::features::WALLHAVEN {
        return;
    }
    y = caption(ui, b.x, y, b.w, "wallhaven");
    let hint = if s.wallhaven_key.is_empty() { "ключ API с сайта, нужен только для 18+" } else { "ключ сохранён" };
    let r = R::new(b.x, y, b.w, FIELD);
    masked(ui, st, r, "wh_key", &st.wh_key_field, hint, "wh_key_apply");
    y += FIELD + 2;
    let hint = if s.wallhaven_dir.is_empty() { "куда качать: папка с обоями" } else { s.wallhaven_dir.as_str() };
    field(ui, st, R::new(b.x, y, b.w, FIELD), "wh_dir", &st.wh_dir_field, hint, "wh_dir_apply", true);
}

/// что на столе: картинка в пропорциях экрана, её имя и откуда взять другую
fn now(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let pw = (b.w * 2 / 5).clamp(200, 300);
    let ph = pw * 9 / 16;
    let c = R::new(b.x, b.y, b.w, ph + 24);
    plate(ui, c, true, true, t.surface);
    let p = R::new(c.x + 12, c.y + 12, pw, ph);
    crate::barpop::picture(ui, p, 16, |ui| {
        ui.cv.fill(p, t.bg.alpha(1.0));
        if let Some(img) = preview(st) {
            let k = (p.w as f32 / img.w as f32).max(p.h as f32 / img.h as f32);
            let (w, h) = ((img.w as f32 * k).ceil() as i32, (img.h as f32 * k).ceil() as i32);
            ui.cv.image_scaled(img, R::new(p.x + (p.w - w) / 2, p.y + (p.h - h) / 2, w, h), 1.0);
        }
    });
    ui.zone(p, Act::SWall("pick"), Cur::Pointer);
    let r = R::new(p.right() + 16, p.y, c.right() - p.right() - 28, p.h);
    let src = edit_source(st);
    let (name, sub, bad) = match &src {
        Some(f) => (
            f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            if f.is_file() { "сейчас на столе" } else { "файл не найден" },
            !f.is_file(),
        ),
        None => (crate::i18n::tr("из палитры").to_string(), "рисуются сами под цвет темы", false),
    };
    // имя файла — как есть, без перевода
    ui.cv.text_in(ui.f, PX, R::new(r.x, r.y, r.w, 22), &name, t.text_hi);
    ui.text_in(px(14), R::new(r.x, r.y + 22, r.w, 18), sub, if bad { t.alert } else { t.text_dim });
    let mut y = r.bottom() - 34;
    if src.is_some() {
        pill(ui, R::new(r.x, y, r.w, 34), "из палитры", false, true, Act::SWall("reset"));
        y -= 40;
    }
    pill(ui, R::new(r.x, y, r.w, 34), "выбрать обои", true, true, Act::SWall("pick"));
    c.bottom() + 12
}

#[allow(clippy::too_many_arguments)]
fn field(ui: &mut Ui, st: &State, r: R, key: &'static str, f: &Field, hint: &str, go: &'static str, last: bool) {
    plate(ui, r, false, last, ui.t.surface);
    line(ui, r, (f, hint, st.field_focus == Some(key), false), Act::SField(key), "применить", !f.text.is_empty(), go);
}

fn masked(ui: &mut Ui, st: &State, r: R, key: &'static str, f: &Field, hint: &str, go: &'static str) {
    plate(ui, r, true, false, ui.t.surface);
    let on = st.field_focus == Some(key);
    line(ui, r, (f, hint, on, !on), Act::SField(key), "сохранить", !f.text.is_empty(), go);
}

/// поле и кнопка в строке карточки; о поле: введённое, подсказка, в фокусе ли, скрыто ли
pub fn line(ui: &mut Ui, r: R, (f, hint, on, hide): (&Field, &str, bool, bool), act: Act, name: &str, live: bool, go: &'static str) {
    let w = ui.w(PX, name) + 28;
    let b = R::new(r.right() - 10 - w, r.cy() - 17, w, 34);
    ui.field(R::new(r.x + 10, b.y, b.x - r.x - 18, 34), f, hint, on, hide, act);
    pill(ui, b, name, live, live, Act::SCycle(go));
}
