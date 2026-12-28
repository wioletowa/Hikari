// Вкладка «рабочий стол» нового окна: карта стола, общее для виджетов и значки файлов. Сами виджеты
// добавляют, двигают и настраивают в редакторе на столе (widget_editor), здесь его не повторять.

use crate::app::State;
use crate::config::Widget;
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::R;
use crate::setnew::{caption, card, flag, plate, row, Kind, Row};
use crate::ui::{Act, Cur, Ui};
use crate::widget_layout::Preset;
use crate::widgets::kind_icon;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = map(ui, st, b);
    let now = s.widget_grid.as_ref().map(|l| l.preset).unwrap_or_default();
    let grids = [Preset::Large, Preset::Medium, Preset::Dense].map(|p| (p, format!("{}×{}", p.dims().0, p.dims().1)));
    let key = "font_widgets";
    let mut y = card(ui, st, b.x, y, b.w, vec![
        Row {
            name: "редактор виджетов",
            sub: "добавлять, двигать, растягивать и настраивать",
            kind: Kind::Press(Act::SEdit),
            icon: "",
        },
        flag("показывать виджеты", s.widgets_shown, "widgets_shown"),
        row(
            "плотность сетки",
            Kind::Choice(grids.iter().map(|(p, n)| (n.as_str(), now == *p, Act::WidgetGridPreset(*p))).collect()),
        ),
        row(
            "шрифт виджетов",
            Kind::Pick(crate::fonttab::shown(key, crate::fonttab::value(st, key)), Act::SFontOpen(key)),
        ),
    ]);
    if st.font_open == Some(key) {
        y = crate::setnew::fonts(ui, st, R::new(b.x, y, b.w, 0), key);
    }

    if crate::features::DESKTOP {
        files(ui, st, R::new(b.x, y, b.w, 0));
    }
}

fn files(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = caption(ui, b.x, b.y, b.w, "значки файлов");
    let mut rows = vec![flag("показывать на столе", s.desk, "desk")];
    if s.desk {
        let size = crate::desk::icon_size(st).to_string();
        let lines = s.desk_lines.clamp(1, 3).to_string();
        let pick = |key: &'static str, now: &str, list: &[&'static str]| {
            Kind::Choice(list.iter().map(|v| (*v, now == *v, Act::SPick(key, v))).collect())
        };
        rows.push(row("размер значков", pick("desk_size", &size, &["48", "56", "64", "96"])));
        rows.push(row("строк в подписи", pick("desk_lines", &lines, &["1", "2", "3"])));
        rows.push(flag("миниатюры", s.desk_thumbs, "desk_thumbs"));
        rows.push(flag("скрытые файлы", s.desk_hidden, "desk_hidden"));
    }
    let dir = hikari_px::paths::pretty(&crate::desk::desktop_dir());
    rows.push(Row { name: "открыть папку", sub: &dir, kind: Kind::Press(Act::SCycle("desk_folder")), icon: "" });
    card(ui, st, b.x, y, b.w, rows);
}

/// Уменьшенный стол: обои, сетка и виджеты на своих местах; щелчок открывает редактор. Возвращает низ
fn map(ui: &mut Ui, st: &State, b: R) -> i32 {
    let t = ui.t;
    let grid = st
        .widget_grids
        .get_key_value(&st.widget_edit_out)
        .or_else(|| st.widget_grids.iter().min_by_key(|(out, _)| *out));
    let area = grid.map_or(R::new(0, 0, 16, 9), |g| g.1.bounds);
    let w = (b.w - 32).min(420);
    let k = w as f32 / area.w.max(1) as f32;
    let h = ((area.h as f32 * k) as i32).clamp(w / 4, w);
    let c = R::new(b.x, b.y, b.w, h + 32);
    plate(ui, c, true, true, t.surface);
    let p = R::new(c.x + (c.w - w) / 2, c.y + 16, w, h);
    let at = |r: R| {
        let f = |v: i32| (v as f32 * k).round() as i32;
        R::new(p.x + f(r.x - area.x), p.y + f(r.y - area.y), f(r.w).max(4), f(r.h).max(4))
    };
    crate::barpop::picture(ui, p, 16, |ui| {
        crate::setnew::wallpaper(ui, st, p);
        let Some((out, g)) = grid else { return };
        for i in 0..i32::from(g.cols) * i32::from(g.rows) {
            let one = crate::widget_layout::Span::new(1, 1);
            let cols = i32::from(g.cols);
            if let Some(r) = g.rect((i % cols) as u8, (i / cols) as u8, one) {
                blob(ui, at(r), 5, t.text.alpha(0.08));
            }
        }
        for (id, (o, r)) in &st.widget_frames {
            let Some(w) = shown_widget(st, *id).filter(|_| o == out) else { continue };
            let r = at(*r);
            blob(ui, r, (r.w.min(r.h) / 5).min(10), t.red.alpha(0.92));
            let size = (r.w.min(r.h) * 3 / 5).min(20);
            if size >= 8 {
                icon_mid(ui, r, kind_icon(&w.kind), size, t.on_accent);
            }
        }
        if ui.hover(p) {
            ui.cv.fill(p, t.bg.alpha(0.5));
            ui.text_center(PX, p, "открыть редактор", t.text_hi);
        }
    });
    ui.zone(p, Act::SEdit, Cur::Pointer);
    c.bottom() + 12
}

fn shown_widget(st: &State, id: u32) -> Option<&Widget> {
    st.set.widgets.iter().find(|w| w.id == id && w.on)
}
