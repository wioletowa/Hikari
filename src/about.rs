// Точка у вкладок «о шелле»: не прочитан релиз, есть обновление или идёт сборка.

use crate::app::State;
use crate::gfx::{BoxStyle, R};
use crate::ui::Ui;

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
