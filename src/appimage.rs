//! Ярлык для запущенного AppImage: закрепили его окно в доке, а .desktop у программы нет — берём
//! имя, параметры запуска и значок из самого образа (он смонтирован, пока программа работает) и
//! пишем обычный ярлык. Он виден доку, лаунчеру и другим программам и переживает перезагрузку.

use crate::app::{App, Msg};
use hikari_px::{icons, paths};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// ярлык сделан здесь: такой можно переписать, чужие не трогаем
const MARK: &str = "X-Hikari-AppImage";
/// значок проверяется отрисовкой в этом размере
const SIDE: i32 = 256;

/// чем кончилось: какой id был у окна и id ярлыка или причина
#[derive(Debug)]
pub struct Made {
    pub app_id: String,
    /// закрепили руками: о неудаче сказать. Сам шелл пробует молча
    pub loud: bool,
    pub res: Result<String, Fail>,
}

#[derive(Debug, PartialEq)]
pub enum Fail {
    /// окно не из AppImage: делать нечего, говорить тоже
    NotAppImage,
    NoIcon,
    /// путь к образу нельзя записать в Exec
    BadPath,
    Write(String),
}

/// образ, из которого запущен процесс: (файл, папка, куда он смонтирован)
fn image_of(pid: i32) -> Option<(PathBuf, PathBuf)> {
    use std::os::unix::ffi::OsStrExt;
    let env = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let get = |key: &str| {
        env.split(|b| *b == 0)
            .find_map(|l| l.strip_prefix(key.as_bytes())?.strip_prefix(b"="))
            .filter(|v| !v.is_empty())
            .map(|v| PathBuf::from(std::ffi::OsStr::from_bytes(v)))
    };
    let (file, dir) = (get("APPIMAGE")?, get("APPDIR")?);
    // переменные достаются и тем, кого AppImage запустил сам (терминал, браузер): свой — только
    // тот, чей исполняемый файл лежит внутри образа
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let dir = std::fs::canonicalize(dir).ok()?;
    (exe.starts_with(&dir) && dir != Path::new("/") && file.is_absolute() && file.is_file()).then_some((file, dir))
}

/// id окна годится в имя файла
fn good_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && !id.starts_with('.') && !id.contains('/') && !id.chars().any(char::is_control)
}

fn entry(text: &str) -> HashMap<String, String> {
    icons::parse_ini(text).into_iter().find(|(n, _)| n == "Desktop Entry").map(|x| x.1).unwrap_or_default()
}

fn read_text(p: &Path) -> Option<String> {
    String::from_utf8(paths::read_capped(p, 1 << 20)?).ok()
}

/// .desktop в корне образа
fn inner(dir: &Path) -> HashMap<String, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "desktop")).collect())
        .unwrap_or_default();
    files.sort();
    files.iter().find_map(|p| read_text(p)).map(|t| entry(&t)).unwrap_or_default()
}

/// значок образа: данные и расширение. По имени из .desktop — самый крупный, иначе .DirIcon
fn icon(dir: &Path, name: &str) -> Option<(Vec<u8>, &'static str)> {
    let mut all: Vec<(i32, PathBuf)> = vec![];
    let name = name.trim_end_matches(".png").trim_end_matches(".svg");
    if !name.is_empty() && !name.contains('/') {
        let theme = dir.join("usr/share/icons/hicolor");
        for size in std::fs::read_dir(&theme).into_iter().flatten().flatten() {
            let label = size.file_name().to_string_lossy().into_owned();
            // scalable — вектор, он лучше любого размера
            let n = label.split('x').next().and_then(|n| n.parse().ok()).unwrap_or(100_000);
            for ext in ["svg", "png"] {
                all.push((n, size.path().join("apps").join(format!("{name}.{ext}"))));
            }
        }
        // в корне образа размер неизвестен: обычно это 256 и больше
        all.push((255, dir.join(format!("{name}.svg"))));
        all.push((254, dir.join(format!("{name}.png"))));
    }
    all.push((0, dir.join(".DirIcon")));
    all.sort_by_key(|x| std::cmp::Reverse(x.0));
    all.into_iter().find_map(|(_, p)| {
        let data = paths::read_capped(&p, icons::MAX_FILE)?;
        // расширение — по содержимому: у .DirIcon его нет вовсе
        if icons::decode(&data, icons::MAX_DECODE).is_some() {
            let png = data.starts_with(b"\x89PNG");
            return Some((data, if png { "png" } else { "jpg" }));
        }
        icons::svg(&data, SIDE).map(|_| (data, "svg"))
    })
}

/// параметры из Exec образа без самой программы: («env A=b », « --no-sandbox %U»)
fn args_of(exec: &str) -> (String, String) {
    let mut rest = exec.trim();
    let mut env = String::new();
    let word = |s: &str| {
        let end = match s.strip_prefix('"') {
            Some(q) => q.find('"').map_or(s.len(), |i| i + 2),
            None => s.find(char::is_whitespace).unwrap_or(s.len()),
        };
        (s[..end].to_string(), s[end..].trim_start().to_string())
    };
    let mut owned;
    if word(rest).0 == "env" {
        owned = word(rest).1;
        while word(&owned).0.contains('=') {
            let (w, r) = word(&owned);
            env.push_str(&w);
            env.push(' ');
            owned = r;
        }
        rest = &owned;
        if !env.is_empty() {
            env.insert_str(0, "env ");
        }
    }
    let tail = word(rest).1;
    (env, if tail.is_empty() { String::new() } else { format!(" {tail}") })
}

/// путь в кавычках для Exec; знаки, которые там значат другое, разные программы читают по-разному
fn quoted(p: &Path) -> Option<String> {
    let s = p.to_str()?;
    let bad = |c: char| matches!(c, '"' | '`' | '$' | '\\') || c.is_control();
    (!s.contains(bad)).then(|| format!("\"{}\"", s.replace('%', "%%")))
}

/// Записать ярлык и значок в папку данных data; возвращает id ярлыка
fn make(file: &Path, dir: &Path, app_id: &str, data: &Path) -> Result<String, Fail> {
    if !good_id(app_id) {
        return Err(Fail::NotAppImage);
    }
    let path = quoted(file).ok_or(Fail::BadPath)?;
    let own = inner(dir);
    let get = |k: &str| own.get(k).map(String::as_str).unwrap_or("");
    let (pic, ext) = icon(dir, get("Icon")).ok_or(Fail::NoIcon)?;

    let apps = data.join("applications");
    // чужой ярлык с этим именем (его программа пропала или он скрыт) остаётся как есть
    let id = [app_id.to_string(), format!("{app_id}-appimage")]
        .into_iter()
        .find(|id| {
            let p = apps.join(format!("{id}.desktop"));
            p.symlink_metadata().is_err() || read_text(&p).is_some_and(|t| entry(&t).contains_key(MARK))
        })
        .ok_or_else(|| Fail::Write(format!("{app_id}.desktop")))?;

    let wr = |e: std::io::Error| Fail::Write(e.to_string());
    let pic_at = data.join("icons/hikari-appimage").join(format!("{id}.{ext}"));
    paths::write_bytes(&pic_at, &pic).map_err(wr)?;

    let (env, args) = args_of(get("Exec"));
    let mut keys: Vec<(&String, &String)> = own
        .iter()
        .filter(|(k, _)| {
            let base = k.split('[').next().unwrap_or(k);
            matches!(base, "Name" | "GenericName" | "Comment" | "Keywords" | "Categories" | "StartupNotify")
        })
        .collect();
    keys.sort();
    let mut out = String::from("[Desktop Entry]\nType=Application\n");
    if get("Name").is_empty() {
        let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        out += &format!("Name={stem}\n");
    }
    for (k, v) in keys {
        out += &format!("{k}={v}\n");
    }
    out += &format!("Exec={env}{path}{args}\nIcon={}\nTerminal=false\n", pic_at.display());
    out += &format!("StartupWMClass={app_id}\n{MARK}=true\n");
    paths::write_atomic(&apps.join(format!("{id}.desktop")), &out).map_err(wr)?;
    Ok(id)
}

impl App {
    /// Программу с этим id закрепили. Ярлыка у неё нет, а окно — из AppImage: сделать ярлык.
    /// Образ читается в стороне: зависшая файловая система не должна подвесить шелл.
    pub(crate) fn appimage_pinned(&mut self, id: &str) {
        if self.st.config_test.is_some() || self.st.apps.iter().any(|a| a.id == id) {
            return;
        }
        let Some(pid) = self.st.wm.wins.iter().find(|w| w.app_id == id && w.pid != 0).map(|w| w.pid) else {
            return;
        };
        self.appimage_tried.insert(pid);
        self.appimage_make(id, pid, true);
    }

    /// Закреплённый AppImage обновили: старый файл удалён, ярлык на него пропал, а запущена новая
    /// версия — ярлык переписывается на неё. По разу на процесс.
    pub(crate) fn appimage_renew(&mut self) {
        if self.st.config_test.is_some() {
            return;
        }
        let st = &self.st;
        let lost: Vec<(String, u32)> = st
            .wm
            .wins
            .iter()
            .filter(|w| w.pid != 0 && !self.appimage_tried.contains(&w.pid) && (st.set.dock_pins.contains(&w.app_id) || crate::taskbar::pins(&st.set).contains(&w.app_id)))
            .filter(|w| crate::dock::app_for_win(&st.apps, w).is_none())
            .map(|w| (w.app_id.clone(), w.pid))
            .collect();
        for (id, pid) in lost {
            if self.appimage_tried.insert(pid) {
                self.appimage_make(&id, pid, false);
            }
        }
        let wins = &self.st.wm.wins;
        self.appimage_tried.retain(|p| wins.iter().any(|w| w.pid == *p));
    }

    fn appimage_make(&self, id: &str, pid: u32, loud: bool) {
        let (app_id, tx) = (id.to_string(), self.tx.clone());
        std::thread::spawn(move || {
            let res = image_of(pid as i32)
                .ok_or(Fail::NotAppImage)
                .and_then(|(file, dir)| make(&file, &dir, &app_id, &paths::data_dir()));
            let _ = tx.send(Msg::AppImage(Made { app_id, loud, res }));
        });
    }

    pub(crate) fn appimage_made(&mut self, m: Made) {
        let id = match m.res {
            Ok(id) => id,
            Err(Fail::NotAppImage) => return,
            Err(_) if !m.loud => return,
            Err(e) => {
                let why = match e {
                    Fail::NoIcon => crate::tf!("в AppImage нет значка", "the AppImage has no icon"),
                    Fail::BadPath => crate::tf!("в пути к AppImage есть кавычки или знаки $ ` \\", "the AppImage path has quotes or $ ` \\ in it"),
                    Fail::Write(e) => e,
                    Fail::NotAppImage => return,
                };
                self.toast_note(&crate::tf!("Ярлык не создан", "Shortcut not created"), &why);
                return;
            }
        };
        self.st.apps = icons::load_apps();
        // значок мог смениться под тем же именем
        self.res.icons.drop_cache();
        // имя было занято чужим ярлыком — закреплён тот, что сделали
        if id != m.app_id {
            let pins = &mut self.st.set.dock_pins;
            if let Some(i) = pins.iter().position(|p| *p == m.app_id) {
                pins[i] = id;
                self.settings_changed();
            }
        }
        self.sync_dock();
        self.dirty_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#f00"/></svg>"##;

    struct Box_ {
        _d: tempfile::TempDir,
        file: PathBuf,
        dir: PathBuf,
        data: PathBuf,
    }

    /// образ с .desktop и значком .DirIcon
    fn sample(name: &str, exec: &str) -> Box_ {
        let d = tempfile::tempdir().unwrap();
        let (dir, data) = (d.path().join("mnt"), d.path().join("data"));
        std::fs::create_dir_all(&dir).unwrap();
        let file = d.path().join(name);
        std::fs::write(&file, "x").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let text = format!("[Desktop Entry]\nName=Кот\nName[ru]=Котик\nExec={exec}\nIcon=cat\nMimeType=text/plain;\n[Desktop Action x]\nName=y\n");
        std::fs::write(dir.join("cat.desktop"), text).unwrap();
        std::fs::write(dir.join(".DirIcon"), SVG).unwrap();
        Box_ { _d: d, file, dir, data }
    }

    fn made(b: &Box_, id: &str) -> HashMap<String, String> {
        entry(&std::fs::read_to_string(b.data.join(format!("applications/{id}.desktop"))).unwrap())
    }

    #[test]
    fn shortcut_starts_the_image_with_its_own_flags() {
        let b = sample("My Cat 100%.AppImage", "AppRun --no-sandbox %U");
        assert_eq!(make(&b.file, &b.dir, "org.cat", &b.data), Ok("org.cat".into()));
        let e = made(&b, "org.cat");
        let argv = icons::exec_argv(&e["Exec"]);
        assert_eq!(argv, [b.file.to_str().unwrap(), "--no-sandbox"]);
        assert!(e["Exec"].ends_with(" %U"));
        assert_eq!((e["Name"].as_str(), e["Name[ru]"].as_str()), ("Кот", "Котик"));
        assert_eq!(e["StartupWMClass"], "org.cat");
        assert!(!e.contains_key("MimeType"));
        // значок без расширения распознан и рисуется
        assert!(e["Icon"].ends_with("org.cat.svg"));
        assert!(icons::load_file(Path::new(&e["Icon"]), 32).is_some());
    }

    #[test]
    fn env_stays_in_front_of_the_program() {
        assert_eq!(args_of("env A=1 B=2 \"my app\" -x %F"), ("env A=1 B=2 ".into(), " -x %F".into()));
        assert_eq!(args_of("app"), (String::new(), String::new()));
        assert_eq!(args_of(""), (String::new(), String::new()));
    }

    #[test]
    fn no_icon_or_a_bad_path_writes_nothing() {
        let b = sample("a.AppImage", "a");
        std::fs::write(b.dir.join(".DirIcon"), "не картинка").unwrap();
        assert_eq!(make(&b.file, &b.dir, "a", &b.data), Err(Fail::NoIcon));
        assert_eq!(make(Path::new("/x/$a.AppImage"), &b.dir, "a", &b.data), Err(Fail::BadPath));
        assert_eq!(make(&b.file, &b.dir, "../a", &b.data), Err(Fail::NotAppImage));
        assert!(!b.data.exists());
    }

    #[test]
    fn someone_elses_shortcut_is_kept_and_ours_is_renewed() {
        let b = sample("a.AppImage", "a");
        let theirs = b.data.join("applications/a.desktop");
        std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        std::fs::write(&theirs, "[Desktop Entry]\nName=чужой\nExec=/gone\n").unwrap();
        assert_eq!(make(&b.file, &b.dir, "a", &b.data), Ok("a-appimage".into()));
        assert!(std::fs::read_to_string(&theirs).unwrap().contains("чужой"));
        // новая версия программы: наш ярлык переписан на неё
        let new = b.file.with_file_name("b.AppImage");
        std::fs::write(&new, "x").unwrap();
        assert_eq!(make(&new, &b.dir, "a", &b.data), Ok("a-appimage".into()));
        assert!(made(&b, "a-appimage")["Exec"].contains("b.AppImage"));
    }

    #[test]
    fn biggest_icon_wins_over_the_small_one() {
        let b = sample("a.AppImage", "a");
        for (size, side) in [("16x16", 16), ("128x128", 128)] {
            let d = b.dir.join(format!("usr/share/icons/hicolor/{size}/apps"));
            std::fs::create_dir_all(&d).unwrap();
            image::RgbaImage::new(side, side).save(d.join("cat.png")).unwrap();
        }
        let (data, ext) = icon(&b.dir, "cat").unwrap();
        assert_eq!((image::load_from_memory(&data).unwrap().width(), ext), (128, "png"));
    }

    /// Живой AppImage: PID его окна в HIKARI_APPIMAGE_PID, ярлык пишется во временную папку
    #[test]
    #[ignore]
    fn running_image() {
        let pid = std::env::var("HIKARI_APPIMAGE_PID").unwrap().parse().unwrap();
        let (file, dir) = image_of(pid).expect("не AppImage");
        let d = tempfile::tempdir().unwrap();
        let id = make(&file, &dir, "live.test", d.path()).unwrap();
        println!("{}", std::fs::read_to_string(d.path().join(format!("applications/{id}.desktop"))).unwrap());
        // свой процесс — не из образа
        assert!(image_of(std::process::id() as i32).is_none());
    }
}
