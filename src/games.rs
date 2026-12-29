// Игровой режим шелла: пока игра (или любое окно на весь экран) в фокусе — уведомления молча
// уходят в историю, а то, что под игрой, шелл не перерисовывает. Правила окон niri — не здесь:
// они в твоём config.kdl.

use crate::app::App;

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
