// Системная тема значков из шелла: когда собирать, когда вернуть прежнюю, что делать по
// готовности (сама сборка — icontheme.rs)

use crate::app::App;
use crate::icontheme::{self, Want, THEME};

impl App {
    /// стиль значков из настроек → системная тема: собрать (стиль, акцент или светлость
    /// сменились) или вернуть ту, что была до неё («как в теме»)
    pub fn icons_sync(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        let s = &self.st.set;
        let cur = crate::icons::system_theme();
        if s.icon_style == "orig" {
            self.st.icons_built = None;
            if icontheme::ours(&cur)
                && !s.icon_theme_prev.is_empty()
                && !icontheme::ours(&s.icon_theme_prev)
            {
                icontheme::set_system_theme(&s.icon_theme_prev.clone());
            }
            return;
        }
        let want = Want {
            style: s.icon_style.clone(),
            accent: self.st.mat.seed(s),
            light: s.light,
        };
        if self.st.icons_built.as_ref() == Some(&want) && cur == THEME {
            return;
        }
        if self.st.icons_job.is_some() {
            // идёт сборка: по её готовности icons_poll сверит ещё раз
            return;
        }
        if !icontheme::ours(&cur) {
            self.st.set.icon_theme_prev = cur;
        }
        let src = icontheme::source_theme(&self.st.set.icon_theme_prev);
        let mut names: Vec<String> = self.st.apps.iter().map(|a| a.icon.clone()).collect();
        names.sort();
        names.dedup();
        self.st.icons_job = Some(icontheme::build(want.clone(), src, names));
        self.st.icons_built = Some(want);
    }

    /// тик: сборка закончилась; пока шла, настройки могли смениться — сверить ещё раз
    pub fn icons_poll(&mut self) {
        let Some(rx) = &self.st.icons_job else { return };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("сборка оборвалась".into()),
        };
        self.st.icons_job = None;
        if let Err(e) = r {
            hikari_px::logln!("тема значков: {e}");
            self.st.icons_built = None;
            return;
        }
        self.icons_sync();
    }
}
