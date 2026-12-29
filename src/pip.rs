// PiP на всех столах: окно «картинка в картинке» переезжает на стол, который стал в фокусе.
//
// Свойства «на всех столах» у niri нет (у umbriel есть — закрепление), поэтому окно переносится само: при смене стола —
// MoveToWs без смены фокуса. PiP узнаётся по заголовку браузеров (Firefox, zen, Chromium).

use crate::app::*;
use crate::wm::{Do, Win};

/// заголовки окон PiP у браузеров, без учёта регистра
const TITLES: &[&str] = &["picture-in-picture", "picture in picture", "картинка в картинке"];

fn is_pip(w: &Win) -> bool {
    TITLES.contains(&w.title.trim().to_lowercase().as_str())
}

impl App {
    /// после события компоновщика: стол в фокусе сменился — окна PiP за ним
    pub(crate) fn pip_follow(&mut self, ws_before: Option<u64>) {
        if !self.st.set.pip_follow {
            return;
        }
        #[cfg(feature = "umbriel")]
        {
            let _ = ws_before;
            self.pip_pin();
        }
        #[cfg(not(feature = "umbriel"))]
        self.pip_move(ws_before);
    }

    /// umbriel держит закреплённое окно на всех столах сам: закрепить каждое один раз — снятое
    /// пользователем не возвращается
    #[cfg(feature = "umbriel")]
    fn pip_pin(&mut self) {
        let wm = &self.st.wm;
        self.st.pip_pinned.retain(|id| wm.win(*id).is_some());
        for w in &wm.wins {
            if is_pip(w) && !wm.is_min(w) && !self.st.pip_pinned.contains(&w.id) {
                self.st.pip_pinned.push(w.id);
                wm.act(Do::Pin(w.id));
            }
        }
    }

    #[cfg(not(feature = "umbriel"))]
    fn pip_move(&mut self, ws_before: Option<u64>) {
        let wm = &self.st.wm;
        let Some(ws) = wm.ws.iter().find(|w| w.focused) else {
            return;
        };
        if Some(ws.id) == ws_before {
            return;
        }
        for w in &wm.wins {
            // свёрнутое окно лежит на своём столе нарочно
            if w.ws != Some(ws.id) && !wm.is_min(w) && is_pip(w) {
                wm.act(Do::MoveToWs(w.id, ws.clone()));
            }
        }
    }
}
