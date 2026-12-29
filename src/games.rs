// Игровой режим шелла: пока игра (или любое окно на весь экран) в фокусе — уведомления молча
// уходят в историю, а то, что под игрой, шелл не перерисовывает. Правила окон niri — не здесь:
// они в твоём config.kdl.

use crate::app::{App, State};
use crate::gfx::R;
use crate::settings::title;
use crate::ui::{Act, Ui};

/// свои app-id из настроек: через запятую или пробел; `osu!` — точно, `minecraft*` — начало
fn is_game(set: &crate::config::Settings, apps: &[crate::icons::App], app_id: &str) -> bool {
    if app_id.is_empty() {
        return false;
    }
    app_id.starts_with("steam_app_")
        || app_id == "gamescope"
        || set
            .game_apps
            .split([',', ' '])
            .map(str::trim)
            .any(|id| match id.strip_suffix('*') {
                Some(prefix) => app_id.starts_with(prefix),
                None => app_id == id,
            })
        || set
            .game_desktops
            .iter()
            .any(|id| id.eq_ignore_ascii_case(app_id))
        || (!set.game_desktops.is_empty()
            && apps.iter().any(|a| {
                a.wm_class.eq_ignore_ascii_case(app_id) && set.game_desktops.contains(&a.id)
            }))
}

/// игровой режим шелла
#[derive(Default)]
pub struct GameMode {
    /// сейчас в фокусе игра / окно на весь экран
    pub game: bool,
    pub fullscreen: bool,
    pub search: crate::ui::Field,
}

impl App {
    /// после событий niri: что в фокусе — игра, на весь экран?
    pub fn game_sync(&mut self) {
        let (game, full) = match self.st.wm.focused_win() {
            Some(w) => {
                let out =
                    w.ws.and_then(|i| self.st.wm.ws.iter().find(|x| x.id == i))
                        .map(|x| x.output.clone())
                        .unwrap_or_default();
                let (ow, oh) = self.output_size(&out);
                let full = w.layout.size.0 >= ow as f64 && w.layout.size.1 >= oh as f64;
                (is_game(&self.st.set, &self.st.apps, &w.app_id), full)
            }
            None => (false, false),
        };
        let was = std::mem::replace(&mut self.st.game.fullscreen, full);
        if was && !full {
            // стол снова виден: пятна атмосферы разлетаются заново
            self.air_hop(false);
            // вышли из полноэкранного: накопившееся под ним — нарисовать
            self.flush();
        }
        self.st.game.game = game;
        if was != full {
            self.viz_sync();
            self.peek_sync();
        }
    }

    /// уведомления сейчас только в историю: «не беспокоить», игра на весь экран или показ экрана
    pub fn quiet(&self) -> bool {
        self.st.quiet()
    }
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let t = ui.t;
    let mut y = title(ui, b.x, b.y, b.w, "пока играешь");
    ui.toggle(
        R::new(b.x, y, b.w, 40),
        "не беспокоить",
        "уведомления — молча в историю, пока игра или окно на весь экран в фокусе",
        s.game_dnd,
        Act::SBool("game_dnd"),
    );
    y += 52;
    y = title(ui, b.x, y, b.w, "что считать игрой");
    let focused = st.field_focus == Some("game_apps");
    ui.field(
        R::new(b.x, y, b.w - 130, 26),
        &st.game_field,
        "свои игры: app-id через запятую, osu!, minecraft*",
        focused,
        false,
        Act::SField("game_apps"),
    );
    ui.button(
        R::new(b.right() - 120, y, 120, 26),
        "применить",
        "check",
        crate::ui::Tone::Plain,
        false,
        true,
        Act::SCycle("game_apply"),
    );
    y += 30;
    ui.text_in(
        crate::font::PX,
        R::new(b.x, y, b.w, 18),
        &crate::tf!(
            "Steam и gamescope — всегда. app-id окна видно в «{}»",
            "Steam and gamescope always. A window's app-id is in «{}»",
            crate::wm::APPID_HINT
        ),
        t.text_faint,
    );

    y = title(ui, b.x, y + 30, b.w, "выбрать из приложений");
    ui.field(
        R::new(b.x, y, b.w, 26),
        &st.game.search,
        "название, .desktop или класс окна",
        st.field_focus == Some("game_search"),
        false,
        Act::SField("game_search"),
    );
    y += 34;
    let q = st.game.search.text.trim().to_lowercase();
    let matches = |v: &str| q.is_empty() || v.to_lowercase().contains(&q);
    let top = y;
    let clip = ui.cv.clip_rect();
    for app in &st.apps {
        if !matches(&app.name)
            && !matches(&app.wm_class)
            && !matches(&app.id)
            && !(q.contains('.') && matches(&format!("{}.desktop", app.id)))
        {
            continue;
        }
        let row = R::new(b.x, y, b.w, 42);
        y += 44;
        // Не загружаем значки и не создаём зоны для строк за краем окна.
        if row.bottom() <= clip.y || row.y >= clip.bottom() {
            continue;
        }
        let hint = if app.wm_class.is_empty() || app.wm_class == app.id {
            format!("{}.desktop", app.id)
        } else {
            format!("{}.desktop · {}", app.id, app.wm_class)
        };
        ui.toggle(
            R::new(row.x, row.y, row.w - 36, row.h),
            &app.name,
            &hint,
            s.game_desktops.contains(&app.id),
            Act::SGame(app.id.clone()),
        );
        if let Some(img) = ui.ic.app(&app.icon, 28) {
            ui.cv.image(&img, row.right() - 30, row.y + 7, 1.0);
        }
        ui.zone(
            R::new(row.right() - 36, row.y, 36, row.h),
            Act::SGame(app.id.clone()),
            crate::ui::Cur::Pointer,
        );
    }
    ui.cv.reach = ui.cv.reach.max(y);
    if y == top {
        ui.text_in(
            crate::font::PX,
            R::new(b.x, y, b.w, 24),
            "нет подходящих приложений",
            t.text_faint,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_selection_keeps_manual_rules_and_matches_window_class() {
        let mut s = crate::config::Settings {
            game_apps: "osu!, minecraft*".into(),
            game_desktops: vec!["org.example.Game".into()],
            ..Default::default()
        };
        let apps = [crate::icons::App {
            id: "org.example.Game".into(),
            wm_class: "Game Window".into(),
            ..Default::default()
        }];
        for id in [
            "org.example.Game",
            "game window",
            "osu!",
            "minecraft-launcher",
            "steam_app_42",
            "gamescope",
        ] {
            assert!(is_game(&s, &apps, id));
        }
        assert!(!is_game(&s, &apps, ""));
        assert!(!is_game(&s, &apps, "Game"));
        s.game_desktops.clear();
        assert!(!is_game(&s, &apps, "game window"));
        assert!(is_game(&s, &apps, "minecraft"));
    }
}
