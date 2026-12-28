// Внешние программы: запуск отвязанными (setsid), долгие дети нитей (PDEATHSIG), curl к чужим
// сайтам, подбор детей, доставшихся от образа до перезапуска.

use crate::app::App;

/// curl к чужому сайту (погода, тексты песен, тема по ссылке): только https, и после
/// переадресаций; потолок времени и размера; имя hikari в User-Agent. Флаги -f, -G, -L, -o — у вызова
pub fn curl(secs: u32, max: u64) -> std::process::Command {
    let mut c = std::process::Command::new("curl");
    let ua = concat!("hikari/", env!("CARGO_PKG_VERSION"));
    c.args([
        "-q",
        "-s",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "-A",
        ua,
        "--max-time",
        &secs.to_string(),
        "--max-filesize",
        &max.to_string(),
    ]);
    c
}

/// GET url?k=v&… тем же curl: значения — через --data-urlencode (пробелы, кириллица, «&»)
pub fn curl_get(secs: u32, max: u64, url: &str, q: &[(&str, String)]) -> std::process::Command {
    let mut c = curl(secs, max);
    c.args(["-G", url]);
    for (k, v) in q {
        c.arg("--data-urlencode").arg(format!("{k}={v}"));
    }
    c
}

/// долгий процесс нити шелла (playerctl -F, pactl subscribe, parec) уходит вместе с ней: при
/// падении шелла и при перезапуске (exec в том же pid уничтожает нити, их дети получают сигнал).
/// Без этого каждый `hikari restart` и каждое обновление оставляли по живой копии каждого из них
pub fn owned(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::unix::process::CommandExt;
    // SAFETY: между fork и exec только prctl
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        })
    }
}

/// дети, доставшиеся от образа до перезапуска: их Child остались в старых нитях, ждать их некому.
/// Список берётся до первого запуска чего-либо (все дети на этот момент — чужие) и
/// подбирается в tick, иначе каждый перезапуск оставлял зомби
static INHERITED: std::sync::Mutex<Vec<i32>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn note_inherited() {
    // `msg restart` — exec в том же pid с меткой в окружении: детям шелла она ни к чему
    std::env::remove_var("HIKARI_RESTARTED");
    // дети всех нитей: /proc/self/task/*/children (на старте нить одна); нет файла (ядро без
    // CONFIG_PROC_CHILDREN) — обход всего /proc
    let mut kids: Vec<i32> = vec![];
    let mut known = false;
    for t in std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
    {
        if let Ok(s) = std::fs::read_to_string(t.path().join("children")) {
            known = true;
            kids.extend(s.split_whitespace().filter_map(|p| p.parse::<i32>().ok()));
        }
    }
    if !known {
        let me = std::process::id().to_string();
        let Ok(rd) = std::fs::read_dir("/proc") else {
            return;
        };
        kids = rd
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
            .filter(|p| {
                // «pid (comm) S ppid …»: comm может содержать пробелы и скобки — режем по последней «)»
                let Ok(s) = std::fs::read_to_string(format!("/proc/{p}/stat")) else {
                    return false;
                };
                s.rsplit_once(')')
                    .and_then(|(_, r)| r.split_whitespace().nth(1))
                    == Some(me.as_str())
            })
            .collect();
    }
    if let Ok(mut v) = INHERITED.lock() {
        *v = kids;
    }
}

pub(crate) fn reap_inherited() {
    let Ok(mut v) = INHERITED.lock() else { return };
    // 0 — ещё жив; pid — подобран; -1 — уже не наш
    v.retain(|&p| unsafe { libc::waitpid(p, std::ptr::null_mut(), libc::WNOHANG) } == 0);
}

impl App {
    /// папка — программой для inode/directory из mimeapps.list (как рабочий стол): терминальная
    /// (ranger, yazi) — в терминале, иначе xdg-open запустил бы её без окна.
    /// Файл — его папка, и он в ней выделен. Прочее — xdg-open. Список программ читается с диска — в нити
    pub fn open_dir(what: String) {
        std::thread::spawn(move || {
            let p = std::path::Path::new(&what);
            // файл уже удалили — хотя бы папка, где он был
            let dir = if p.is_dir() { Some(p) } else { p.parent().filter(|d| p.is_absolute() && d.is_dir()) };
            let argv = dir
                .and_then(|d| folder_argv(&d.to_string_lossy()))
                .map(|argv| if p.is_file() { select_argv(&argv, p).unwrap_or(argv) } else { argv })
                .unwrap_or_else(|| vec!["xdg-open".into(), what]);
            App::spawn(&argv);
        });
    }

    /// картинку — просмотрщиком по умолчанию, как GIO: xdg-open не читает «добавленные» программы
    pub fn open_image(p: std::path::PathBuf) {
        std::thread::spawn(move || {
            let mime = match p.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
                Some("jpg" | "jpeg") => "image/jpeg",
                Some("webp") => "image/webp",
                _ => "image/png",
            };
            let what = p.display().to_string();
            App::spawn(&argv_for(&what, mime).unwrap_or_else(|| vec!["xdg-open".into(), what]));
        });
    }

    /// корзина — файловым менеджером: xdg-open без обработчика trash: отдал бы адрес браузеру
    pub fn open_trash() {
        std::thread::spawn(|| {
            let apps = hikari_px::icons::load_apps();
            let ids = |mime| crate::fileops::default_apps(mime);
            let argv = trash_argv(&apps, &ids("x-scheme-handler/trash"), &ids(DIR_MIME)).or_else(|| {
                // менеджера, знающего корзину, нет — открыть её папку с файлами
                let dir = crate::config::data_dir().join("Trash/files");
                dir.is_dir().then(|| folder_argv(&dir.to_string_lossy())).flatten()
            });
            App::spawn(&argv.unwrap_or_default());
        });
    }

    // ── запуск программ ─────────────────────────────────────────────────────
    pub fn spawn(argv: &[String]) {
        if argv.is_empty() {
            return;
        }
        // setsid -f: процесс отвязывается от шелла и не становится зомби
        let _ = std::process::Command::new("setsid")
            .arg("-f")
            .args(argv)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    pub fn sh(cmd: &str) {
        Self::spawn(&["sh".to_string(), "-c".to_string(), cmd.to_string()]);
    }
}

const DIR_MIME: &str = "inode/directory";

/// команда, которой открыть корзину: обработчик trash:, иначе менеджер папок, который её понимает, —
/// сперва выбранный пользователем
fn trash_argv(apps: &[hikari_px::icons::App], trash: &[String], dirs: &[String]) -> Option<Vec<String>> {
    const KNOW: &[&str] = &["nautilus", "nemo", "caja", "thunar", "dolphin", "pcmanfm", "pcmanfm-qt"];
    let by_id = |id: &String| apps.iter().find(|a| a.id == *id.trim_end_matches(".desktop"));
    let words = |a: &hikari_px::icons::App| hikari_px::icons::exec_with(&a.exec, &[]).into_iter().next().unwrap_or_default();
    let knows = |a: &&hikari_px::icons::App| {
        !a.terminal
            && words(a).iter().any(|w| KNOW.contains(&w.rsplit('/').next().unwrap_or(w).to_lowercase().as_str()))
    };
    let app = trash
        .iter()
        .find_map(by_id)
        .or_else(|| dirs.iter().filter_map(by_id).find(knows))
        .or_else(|| apps.iter().filter(|a| a.mime.iter().any(|m| m == DIR_MIME)).find(knows))?;
    let mut argv = words(app);
    argv.push("trash:///".into());
    Some(argv)
}

/// команда, которой открыть папку: первая программа для inode/directory (по умолчанию, потом
/// добавленные, потом все, что её берут); терминальная — через term() -e
fn folder_argv(dir: &str) -> Option<Vec<String>> {
    argv_for(dir, DIR_MIME)
}

/// то же для файла типа mime
fn argv_for(what: &str, mime: &str) -> Option<Vec<String>> {
    let apps = hikari_px::icons::load_apps();
    let app = crate::fileops::default_apps(mime)
        .iter()
        .find_map(|id| apps.iter().find(|a| format!("{}.desktop", a.id) == *id || a.id == *id))
        .or_else(|| apps.iter().find(|a| a.mime.iter().any(|m| m == mime)))?;
    let mut argv = hikari_px::icons::exec_with(&app.exec, &[std::path::PathBuf::from(what)])
        .into_iter()
        .next()?;
    if app.terminal {
        argv.splice(0..0, [term(), "-e".into()]);
    }
    Some(argv)
}

/// показать файл выделенным — если менеджер из argv так умеет
fn select_argv(argv: &[String], file: &std::path::Path) -> Option<Vec<String>> {
    let name = argv.first()?.rsplit('/').next()?;
    ["nautilus", "dolphin"]
        .contains(&name)
        .then(|| vec![argv[0].clone(), "--select".into(), hikari_px::icons::file_uri(file)])
}

/// программа есть в PATH
pub fn which(c: &str) -> bool {
    hikari_px::paths::find_exe(c).is_some()
}

/// терминал для текстовых программ (nmtui, btop): первый найденный
pub fn term() -> String {
    [
        "kitty",
        "foot",
        "alacritty",
        "wezterm",
        "ghostty",
        "konsole",
    ]
    .into_iter()
    .find(|t| which(t))
    .unwrap_or("xterm")
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_shown_in_its_folder() {
        let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let f = std::path::Path::new("/home/u/мои/a b.png");
        let got = select_argv(&v(&["nautilus", "--new-window", "file:///home/u"]), f).unwrap();
        assert_eq!(got, v(&["nautilus", "--select", "file:///home/u/%D0%BC%D0%BE%D0%B8/a%20b.png"]));
        assert!(select_argv(&v(&["kitty", "-e", "ranger", "/home/u"]), f).is_none());
    }

    #[test]
    fn trash_opens_in_a_file_manager_never_in_a_browser() {
        let app = |id: &str, exec: &str, terminal, mime: &str| hikari_px::icons::App {
            id: id.into(),
            exec: exec.into(),
            terminal,
            mime: vec![mime.into()],
            ..Default::default()
        };
        let apps = [
            app("ranger", "ranger %F", true, DIR_MIME),
            app("dev.zed.Zed", "zeditor %U", false, DIR_MIME),
            app("org.gnome.Nautilus", "nautilus --new-window %U", false, DIR_MIME),
            app("thunar", "/usr/bin/Thunar %U", false, DIR_MIME),
            app("bin", "bin-viewer %u", false, "x-scheme-handler/trash"),
        ];
        let ids = |l: &[&str]| l.iter().map(|s| format!("{s}.desktop")).collect::<Vec<_>>();
        let run = |t: &[&str], d: &[&str]| trash_argv(&apps, &ids(t), &ids(d)).unwrap().join(" ");
        assert_eq!(run(&[], &["thunar", "org.gnome.Nautilus"]), "/usr/bin/Thunar trash:///");
        // терминальный менеджер и редактор корзину не откроют — берётся тот, кто умеет
        assert_eq!(run(&[], &["ranger", "dev.zed.Zed"]), "nautilus --new-window trash:///");
        assert_eq!(run(&["bin"], &["thunar"]), "bin-viewer trash:///");
        assert!(trash_argv(&apps[..2], &[], &ids(&["ranger"])).is_none());
    }
}
