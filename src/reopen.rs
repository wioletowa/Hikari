//! Запуск программы, которая уже работает: вместо второй копии — её окно или значок в трее.
//! Программы со многими окнами (терминалы, браузеры, файловые менеджеры) открывают новое, как раньше.
use crate::app::{App, State};
use crate::dbus::TrayItem;
use crate::icons::{self, App as DApp};

/// что показать вместо запуска
#[derive(Debug, PartialEq)]
enum Found {
    Window(u64),
    /// шина и путь значка
    Tray(String, String),
}

/// чей это значок: по его id, процессу и подписи, потом — по исполняемому файлу ярлыка
fn tray_app<'a>(apps: &'a [DApp], t: &TrayItem) -> Option<&'a DApp> {
    // Electron: «Claude_status_icon_1»
    let id = t.id.split("_status_icon_").next().unwrap_or_default();
    [id, &t.app, &t.title].into_iter().filter(|s| !s.is_empty()).find_map(|s| icons::app_for(apps, s)).or_else(|| {
        apps.iter().find(|a| {
            let first = icons::exec_argv(&a.exec).into_iter().next().unwrap_or_default();
            !t.app.is_empty() && first.rsplit('/').next().is_some_and(|f| f.eq_ignore_ascii_case(&t.app))
        })
    })
}

fn find(st: &State, id: &str) -> Option<Found> {
    let app = st.apps.iter().find(|a| a.id == id)?;
    if app.many {
        return None;
    }
    let mine = |w: &&crate::wm::Win| crate::dock::app_for_win(&st.apps, w).is_some_and(|a| a.id == id);
    if let Some(w) = st.wm.wins.iter().filter(mine).max_by(|a, b| a.ts.total_cmp(&b.ts)) {
        return Some(Found::Window(w.id));
    }
    // значок, у которого есть только меню, окна не откроет
    let t = st.tray.iter().filter(|t| !t.is_menu).find(|t| tray_app(&st.apps, t).is_some_and(|a| a.id == id))?;
    Some(Found::Tray(t.bus.clone(), t.path.clone()))
}

impl App {
    /// Показать работающую программу. false — её нет или ей положено новое окно: запускать.
    /// run — запуск на случай, если значок в трее открываться не умеет
    pub(crate) fn reopen(&mut self, id: &str, run: impl FnOnce() + Send + 'static) -> bool {
        match find(&self.st, id) {
            Some(Found::Window(w)) => {
                if self.st.wm.win(w).is_some_and(|x| self.st.wm.is_min(x)) {
                    self.st.wm.restore(w);
                } else {
                    self.st.wm.focus(w);
                }
                true
            }
            Some(Found::Tray(bus, path)) => {
                crate::dbus::tray_open(bus, path, run);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wm::{Win, Wm};

    fn state() -> State {
        let app = |id: &str, exec: &str, many| DApp { id: id.into(), name: id.into(), exec: exec.into(), many, ..Default::default() };
        let mut st = State::new(Default::default(), Wm::default());
        st.apps = vec![
            app("org.telegram.desktop", "Telegram -- %U", false),
            app("discord", "/usr/bin/discord %u", false),
            app("steam", "/usr/bin/steam %U", false),
            app("Dota 2", "steam steam://rungameid/570", false),
            app("kitty", "kitty", true),
        ];
        st
    }

    fn win(id: u64, app: &str, ts: f64) -> Win {
        Win { id, app_id: app.into(), ts, ..Default::default() }
    }

    fn icon(id: &str, app: &str) -> TrayItem {
        TrayItem { id: id.into(), app: app.into(), bus: id.into(), path: "/i".into(), ..Default::default() }
    }

    #[test]
    fn a_running_program_is_shown_and_a_terminal_opens_anew() {
        let mut st = state();
        assert_eq!(find(&st, "discord"), None);
        st.wm.wins = vec![win(1, "discord", 1.0), win(2, "kitty", 9.0), win(3, "discord", 5.0)];
        assert_eq!(find(&st, "discord"), Some(Found::Window(3)), "последнее из окон");
        assert_eq!(find(&st, "kitty"), None);
        assert_eq!(find(&st, "нет такой"), None);
    }

    #[test]
    fn a_program_without_windows_opens_from_the_tray() {
        let mut st = state();
        st.tray = vec![icon("TelegramDesktop", "Telegram"), icon("discord_status_icon_1", ""), icon("steam", "steam")];
        let tray = |id: &str| Some(Found::Tray(id.into(), "/i".into()));
        assert_eq!(find(&st, "org.telegram.desktop"), tray("TelegramDesktop"));
        assert_eq!(find(&st, "discord"), tray("discord_status_icon_1"));
        assert_eq!(find(&st, "steam"), tray("steam"));
        assert_eq!(find(&st, "Dota 2"), None, "игру запускает Steam, но значок не её");
        st.wm.wins = vec![win(7, "discord", 1.0)];
        assert_eq!(find(&st, "discord"), Some(Found::Window(7)), "окно важнее значка");
        st.tray[2].is_menu = true;
        assert_eq!(find(&st, "steam"), None);
    }
}
