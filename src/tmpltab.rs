// Вкладка «цвет» → «программы», галочка «свои шаблоны»: подсказка, как сделать шаблон, и список
// файлов из ~/.config/hikari/templates. Шаблон висит в списке, пока файл не удалён: ✕ (с вопросом)
// уносит его в корзину, его выход убирает следующая перекраска (appthemes::templates).

use crate::app::{App, Msg, State};
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
use hikari_px::font::PX;

const ROW: i32 = 30;

/// раздел под списком программ; y — верх. Рисуется, только когда «свои шаблоны» включены
pub fn section(ui: &mut Ui, st: &State, b: R, mut y: i32) {
    let t = ui.t;
    y = crate::settings::title(ui, b.x, y, b.w, "свои шаблоны");
    ui.wrap(
        PX,
        R::new(b.x, y, b.w, 100),
        "Шаблон — текстовый файл в ~/.config/hikari/templates. Первая строка — куда записать: «#! output: ~/.config/программа/colors.conf». Дальше текст конфига, где вместо цветов {{accent}}, {{bg}}, {{text}}, {{color0}}…{{color15}} ({{accent.hex}} — без #, {{accent.rgb}} — r, g, b). Hikari перепишет файл при смене палитры — подключи его в программе.",
        t.text_dim,
        5,
    );
    y += 104;
    let half = (b.w - 8) / 2;
    ui.button(
        R::new(b.x, y, half, 28),
        "открыть папку",
        "folder",
        Tone::Plain,
        false,
        true,
        Act::SCycle("tmpl_open"),
    );
    ui.button(
        R::new(b.x + half + 8, y, half, 28),
        "добавить файл…",
        "plus",
        Tone::Plain,
        false,
        st.config_test.is_none(),
        Act::SCycle("tmpl_add"),
    );
    y += 36;
    if st.templates.is_empty() {
        ui.text_in(
            PX,
            R::new(b.x, y, b.w, 22),
            "пока пусто — добавь файл или положи его в папку",
            t.text_faint,
        );
        y += 26;
    }
    for (i, tp) in st.templates.iter().enumerate() {
        // у нового шаблона под именем — целиком, куда он пишет и что запустит
        let h = if tp.pending { ROW + 44 } else { ROW };
        let r = R::new(b.x, y, b.w, h);
        ui.cv.pxbox(r, &BoxStyle::new(t.surface, if tp.pending { t.warn } else { t.border }));
        let name_w = (b.w / 3).max(120);
        // имя файла — как назвал владелец, не переводится
        ui.cv
            .text_in(ui.f, PX, R::new(r.x + 10, y, name_w - 14, ROW), &tp.name, t.text_hi);
        let info = R::new(r.x + name_w, y, r.w - name_w - 34, ROW);
        if tp.pending {
            // чужой файл ещё ничего не пишет и не запускает: сначала видно, что он сделает
            let bw = 84;
            let out = match tp.output.as_deref() {
                Some("") => crate::i18n::tr("не текст — не пишется").to_string(),
                None => crate::i18n::tr("нет «#! output» — не пишется").to_string(),
                Some(o) => format!("→ {o}"),
            };
            let what = match &tp.reload {
                Some(cmd) => crate::tf!("новый {} · запустит: {}", "new {} · runs: {}", out, cmd),
                None => crate::tf!("новый {}", "new {}", out),
            };
            ui.wrap(PX, R::new(r.x + 10, y + ROW - 4, r.w - 20, 44), &what, t.warn, 2);
            ui.button(
                R::new(r.right() - 2 * bw - 10, y + 3, bw, ROW - 6),
                "включить",
                "",
                Tone::Primary,
                false,
                st.config_test.is_none(),
                Act::STmplEnable(i),
            );
            ui.button(
                R::new(r.right() - bw - 4, y + 3, bw, ROW - 6),
                "убрать",
                "",
                Tone::Plain,
                false,
                st.config_test.is_none(),
                Act::STmplDrop(i),
            );
        } else if st.tmpl_ask.as_deref() == Some(tp.name.as_str()) {
            let bw = 64;
            ui.text_in(PX, R::new(info.x, y, info.w - 2 * bw - 12, ROW), "в корзину?", t.warn);
            ui.button(
                R::new(r.right() - 2 * bw - 10, y + 3, bw, ROW - 6),
                "да",
                "",
                Tone::Danger,
                false,
                st.config_test.is_none(),
                Act::STmplTrash(i),
            );
            ui.button(
                R::new(r.right() - bw - 4, y + 3, bw, ROW - 6),
                "нет",
                "",
                Tone::Plain,
                false,
                true,
                Act::SCycle("tmpl_keep"),
            );
        } else {
            let _ = match tp.output.as_deref() {
                Some("") => ui.text_in(PX, info, "не текст или больше 64 КБ — не пишется", t.warn),
                None => ui.text_in(PX, info, "нет строки «#! output: путь» — не пишется", t.warn),
                // путь — как в файле, не переводится
                Some(out) => ui.cv.text_in(ui.f, PX, info, &format!("→ {out}"), t.text_dim),
            };
            let x = R::new(r.right() - 26, y + 6, 18, 18);
            let xh = ui.hover(x);
            ui.cv
                .icon("close", x.x + 2, x.y + 2, 2, if xh { t.ember } else { t.text_faint });
            ui.zone(x, Act::STmplDel(i), Cur::Pointer);
        }
        y += h + 6;
    }
    if !st.tmpl_note.is_empty() {
        ui.cv
            .text_in(ui.f, PX, R::new(b.x, y, b.w, 22), &st.tmpl_note, t.text_dim);
    }
}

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
