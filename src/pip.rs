// PiP на всех столах: окно «картинка в картинке» переезжает на стол, который стал в фокусе.
//
// Свойства «на всех столах» у niri нет, поэтому окно переносится само: при смене стола —
// MoveToWs без смены фокуса. PiP узнаётся по заголовку браузеров (Firefox, zen, Chromium)
// или по своим окнам из настроек, пойманным прицелом (app-id и заголовок вместе).

use crate::app::*;
use crate::config::PipWin;
use crate::wm::{Do, Win};

/// заголовки окон PiP у браузеров, без учёта регистра
const TITLES: &[&str] = &["picture-in-picture", "picture in picture", "картинка в картинке"];

fn is_pip(w: &Win, own: &[PipWin]) -> bool {
    let t = w.title.trim().to_lowercase();
    TITLES.contains(&t.as_str())
        || own.iter().any(|p| p.app_id == w.app_id && p.title == w.title)
}

impl App {
    /// после события компоновщика: стол в фокусе сменился — окна PiP за ним
    pub(crate) fn pip_follow(&mut self, ws_before: Option<u64>) {
        if !self.st.set.pip_follow {
            return;
        }
        let wm = &self.st.wm;
        let Some(ws) = wm.ws.iter().find(|w| w.focused) else {
            return;
        };
        if Some(ws.id) == ws_before {
            return;
        }
        for w in &wm.wins {
            // свёрнутое окно лежит на своём столе нарочно
            if w.ws != Some(ws.id) && !wm.is_min(w) && is_pip(w, &self.st.set.pip_windows) {
                wm.act(Do::MoveToWs(w.id, ws.clone()));
            }
        }
    }

    /// «поймать окно»: прицел niri (щелчок по окну, Esc — ничего); у других — окно в фокусе
    pub(crate) fn pip_pick(&mut self) {
        if crate::wm::NAME != "niri" {
            if let Some(w) = self.st.wm.focused_win() {
                let (a, t) = (w.app_id.clone(), w.title.clone());
                self.pip_picked(a, t);
            }
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let o = std::process::Command::new("niri")
                .args(["msg", "--json", "pick-window"])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            let Some(v) = o
                .ok()
                .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
            else {
                return;
            };
            let app = v["app_id"].as_str().unwrap_or("").to_string();
            let title = v["title"].as_str().unwrap_or("").to_string();
            if !app.is_empty() || !title.is_empty() {
                let _ = tx.send(Msg::PipPicked(app, title));
            }
        });
    }

    /// окно поймано: запомнить (если ещё нет) и сразу забрать на стол в фокусе
    pub(crate) fn pip_picked(&mut self, app_id: String, title: String) {
        let p = PipWin { app_id, title };
        let name = if p.title.is_empty() { p.app_id.clone() } else { p.title.clone() };
        if !self.st.set.pip_windows.contains(&p) {
            self.st.set.pip_windows.push(p);
        }
        self.toast_note(
            crate::i18n::tr("картинка в картинке"),
            &crate::tf!("{} — теперь на всех столах", "{} — now on all workspaces", name),
        );
        self.settings_changed();
        self.dirty_where(|k| matches!(k, SKind::Settings));
    }

    pub(crate) fn pip_forget(&mut self, i: usize) {
        if i < self.st.set.pip_windows.len() {
            self.st.set.pip_windows.remove(i);
            self.settings_changed();
            self.dirty_where(|k| matches!(k, SKind::Settings));
        }
    }
}
