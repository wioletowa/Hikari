// Вкладка «цвет» → «программы», галочка «свои шаблоны»: подсказка, как сделать шаблон, и список
// файлов из ~/.config/hikari/templates. Шаблон висит в списке, пока файл не удалён: ✕ (с вопросом)
// уносит его в корзину, его выход убирает следующая перекраска (appthemes::templates).

use crate::app::{App, Msg};

impl App {
    fn templates_on(&self) -> bool {
        self.st.set.theme_apps.iter().any(|a| a == "templates")
    }

    /// перечитать список (force — даже если папка с виду не менялась)
    pub fn templates_refresh(&mut self, force: bool) {
        let stamp = crate::appthemes::templates_stamp();
        if !force && stamp == self.st.tmpl_stamp {
            return;
        }
        self.st.tmpl_stamp = stamp;
        self.st.templates = crate::appthemes::template_list();
        if let Some(ask) = &self.st.tmpl_ask {
            if !self.st.templates.iter().any(|t| &t.name == ask) {
                self.st.tmpl_ask = None;
            }
        }
        self.dirty_panels();
    }

    /// из тика: файл положили или удалили руками — список следом, пока раздел на экране
    pub fn templates_tick(&mut self) {
        let open = self
            .surfs
            .values()
            .any(|s| s.kind == crate::app::SKind::Settings && !s.closing);
        if open && self.st.stab == "color" && self.st.color_page == 1 && self.templates_on() {
            self.templates_refresh(false);
        }
    }

    /// ✕ — спросить; да — в корзину; нет — оставить
    pub fn template_ask(&mut self, i: Option<usize>) {
        self.st.tmpl_ask = i.and_then(|i| self.st.templates.get(i)).map(|t| t.name.clone());
        self.dirty_panels();
    }

    pub fn template_trash(&mut self, i: usize) {
        let Some(name) = self.st.templates.get(i).map(|t| t.name.clone()) else { return };
        if self.st.tmpl_ask.as_ref() != Some(&name) || self.st.config_test.is_some() {
            return;
        }
        self.st.tmpl_ask = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = crate::appthemes::template_trash(&name)
                .map(|_| crate::tf!("в корзине: {}", "moved to trash: {}", name));
            let _ = tx.send(Msg::Templates(r, true));
        });
    }

    /// добавленный шаблон: включить (с этого момента пишет и запускает reload) или убрать копию
    pub fn template_pending(&mut self, i: usize, enable: bool) {
        let Some(name) = self.st.templates.get(i).filter(|t| t.pending).map(|t| t.name.clone()) else {
            return;
        };
        if self.st.config_test.is_some() {
            return;
        }
        let r = if enable {
            crate::appthemes::template_enable(&name)
                .map(|n| crate::tf!("включён: {}", "enabled: {}", n))
        } else {
            crate::appthemes::template_drop(&name)
                .map(|_| crate::tf!("убран: {}", "removed: {}", name))
        };
        self.templates_done(r, enable);
    }

    pub fn template_open_dir(&mut self) {
        let dir = crate::appthemes::templates_dir();
        let _ = std::fs::create_dir_all(&dir);
        App::open_dir(dir.display().to_string());
    }

    /// диалог выбора файла (zenity или kdialog) в нити; копия — в папку шаблонов
    pub fn template_add(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let r = pick_file().and_then(|f| match f {
                Some(f) => crate::appthemes::template_add(&f).map(|n| {
                    crate::tf!(
                        "добавлен {} — проверь, куда он пишет, и включи",
                        "added {} — check where it writes, then enable it",
                        n
                    )
                }),
                None => Ok(String::new()),
            });
            let _ = tx.send(Msg::Templates(r, false));
        });
    }

    /// ответ: заметка, свежий список и, если нужно, перекраска — включённый шаблон пишется,
    /// у убранного уходит выход. Добавленный, но не включённый, ничего не трогает
    pub fn templates_done(&mut self, r: Result<String, String>, recolor: bool) {
        let changed = recolor && matches!(&r, Ok(n) if !n.is_empty());
        self.st.tmpl_note = r.unwrap_or_else(|e| e);
        self.templates_refresh(true);
        if changed {
            self.palette_written.clear();
            self.write_palette();
        }
    }
}

/// путь из файлового диалога; None — ничего не выбрали
fn pick_file() -> Result<Option<std::path::PathBuf>, String> {
    use std::process::{Command, Stdio};
    let title = crate::i18n::tr("шаблон для Hikari");
    let mut cmd = if crate::proc::which("zenity") {
        let mut c = Command::new("zenity");
        c.args(["--file-selection", "--title", title]);
        c
    } else if crate::proc::which("kdialog") {
        let mut c = Command::new("kdialog");
        c.args(["--title", title, "--getopenfilename"]);
        c
    } else {
        return Err(crate::tf!("нужен zenity или kdialog", "Zenity or KDialog is required"));
    };
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Ok(None);
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let s = s.strip_suffix('\n').unwrap_or(&s);
    Ok((!s.is_empty()).then(|| std::path::PathBuf::from(s)))
}
