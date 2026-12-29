// Вкладка «буфер обмена» нового окна.

use crate::app::State;
use crate::gfx::R;
use crate::i18n::select;
use crate::setnew::{caption, card, flag, row, Kind, Row};
use crate::ui::{Act, Ui};

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let y = caption(ui, b.x, b.y, b.w, select("панель", "panel"));
    let place = crate::i18n::tr_cap(crate::widgets::name_of(crate::clipboard::POSITIONS, &s.clip_pos)).to_string();
    let y = card(ui, st, b.x, y, b.w, vec![
        row(select("положение", "position"), Kind::Pick(place, Act::Drop("clip_pos"))),
        row(
            select("непрозрачность фона", "background opacity"),
            Kind::Slider((s.clip_opacity - 0.5) / 0.5, format!("{:.0} %", s.clip_opacity * 100.0), Act::SSlider("clip_opacity", 0.5, 1.0, 10)),
        ),
        flag(select("размытие под панелью", "blur behind the panel"), s.clip_blur, "clip_blur"),
    ]);

    let y = caption(ui, b.x, y, b.w, select("история", "history"));
    let clear = if st.clip.armed() { select("ещё раз — очистить", "again to clear") } else { select("очистить историю", "clear history") };
    let y = card(ui, st, b.x, y, b.w, vec![
        row(select("сколько хранить", "items to keep"), Kind::Pick(s.clip_limit.to_string(), Act::Drop("clip_limit"))),
        row(clear, Kind::Press(Act::SCycle("clip_clear"))),
    ]);

    let y = caption(ui, b.x, y, b.w, select("приватность", "privacy"));
    card(ui, st, b.x, y, b.w, vec![
        Row {
            name: select("приват режим", "private mode"),
            sub: select("буфер не записывается", "nothing is recorded"),
            icon: "",
            kind: Kind::Toggle(st.clip.private(), Act::SCycle("clip_private")),
        },
        flag(select("звёздочки в приват режиме", "stars in private mode"), s.clip_blur_private, "clip_blur_private"),
    ]);
}
