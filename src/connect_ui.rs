//! Нативная страница нового Hikari Connect. Только пассивное обнаружение Linux.

use crate::app::State;
#[cfg(not(target_os = "linux"))]
use crate::font::PX;
#[cfg(not(target_os = "linux"))]
use crate::gfx::BoxStyle;
use crate::gfx::R;
use crate::ui::Ui;

pub(crate) fn tab(ui: &mut Ui, st: &State, b: R) {
    if b.w <= 24 {
        return;
    }
    let y = crate::setnew::caption(ui, b.x, b.y, b.w, "Hikari Connect");
    #[cfg(target_os = "linux")]
    passive::draw(ui, R::new(b.x, y, b.w, b.h), &st.connect_discovery);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = st;
        unavailable(ui, R::new(b.x, y, b.w, 108));
    }
}

#[cfg(not(target_os = "linux"))]
fn unavailable(ui: &mut Ui, r: R) {
    let t = ui.t;
    ui.cv.pxbox(r, &BoxStyle::new(t.surface, t.border));
    ui.cv.icon("phone", r.x + 12, r.y + 13, 2, t.text_dim);
    ui.wrap(
        PX,
        R::new(r.x + 34, r.y + 8, (r.w - 44).max(0), 42),
        "Подключение недоступно в этой сборке",
        t.text_hi,
        2,
    );
    ui.wrap(
        PX,
        R::new(r.x + 12, r.y + 49, (r.w - 24).max(0), 52),
        "Поиск устройств и сопряжение ещё не подключены.",
        t.text_dim,
        3,
    );
    ui.wrap(
        PX,
        R::new(r.x, r.bottom() + 8, r.w, 55),
        "Эта вкладка не обращается к сети и не показывает неподтверждённые устройства.",
        t.text_faint,
        3,
    );
}

#[cfg(target_os = "linux")]
mod passive;
#[cfg(target_os = "linux")]
pub(crate) use passive::{Action, Session};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Settings, gfx::Canvas, icons::Icons};

    #[test]
    fn connects_native_settings_route_with_explicit_auto_and_manual_controls() {
        let mut st = State::with_sys(Settings::default(), Default::default(), Default::default());
        let Some(entry) = crate::setnew::all().find(|t| t.id == "connect") else {
            panic!("missing Connect settings tab");
        };
        assert_eq!(
            crate::settings::search_hit(entry, "kde"),
            Some("KDE Connect")
        );
        st.stab = "connect";
        let (w, h) = (800, 600);
        let mut buf = vec![0; (w * h) as usize];
        let mut fonts = crate::font::Fonts::new();
        let mut icons = Icons::new("hicolor");
        let mut ui = Ui {
            cv: Canvas::new(&mut buf, w, h),
            f: &mut fonts,
            ic: &mut icons,
            t: st.t,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        tab(&mut ui, &st, R::new(220, 32, 550, 500));
        #[cfg(target_os = "linux")]
        {
            use crate::ui::Act;
            assert_eq!(
                ui.zones
                    .iter()
                    .filter(|z| z.act == Act::Connect(Action::AutoStart))
                    .count(),
                1
            );
            assert_eq!(
                ui.zones
                    .iter()
                    .filter(|z| z.act == Act::Connect(Action::Adapters))
                    .count(),
                1
            );
            assert!(!ui
                .zones
                .iter()
                .any(|z| matches!(z.act, Act::Connect(Action::Start(_)))));
            assert!(st.connect_discovery.idle());
        }
        #[cfg(not(target_os = "linux"))]
        assert!(ui.zones.is_empty());
        drop(ui);
        assert!(buf.iter().any(|&p| p != 0));
    }
}
