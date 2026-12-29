// Прежнее окно настроек: от простых вкладок остались анимации. Клики — setclick.rs.

use crate::app::State;
use crate::gfx::R;
use crate::settings::title;
use crate::ui::{Act, Ui};

/// образцы курсора: стрелка, рука, текст, ожидание, перенос, размер
pub(crate) const SHAPES: [&[&str]; 6] = [
    &["default", "left_ptr", "arrow"],
    &["pointer", "hand2", "hand1", "pointing_hand"],
    &["text", "xterm", "ibeam"],
    &["wait", "watch", "progress", "left_ptr_watch"],
    &["move", "fleur", "all-scroll", "grabbing"],
    &[
        "nwse-resize",
        "size_fdiag",
        "bottom_right_corner",
        "se-resize",
    ],
];

/// от анимаций осталось размытие: рисует его компоновщик (ext-background-effect), если оно включено
/// в его конфиге
pub(crate) fn tab_anim(ui: &mut Ui, st: &State, b: R) {
    let y = title(ui, b.x, b.y, b.w, "панели");
    ui.toggle(R::new(b.x, y, b.w, 26), "размытие под панелями", "", st.set.blur_shell, Act::SBool("blur_shell"));
}

