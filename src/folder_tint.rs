// Цвет папок в пользовательской копии темы. Не ставим тему заново: приложения GTK
// следят за временем изменения каталога, а шелл сбрасывает свой кеш через IconsRecolored.
use super::{h, set_fill, Pal};
use std::fs;
use std::path::{Path, PathBuf};

fn name(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\0'])
}

fn root(roots: &[PathBuf], theme: &str) -> Option<PathBuf> {
    let r = roots
        .iter()
        .find(|r| r.join(theme).join("index.theme").is_file())?;
    let d = r.join(theme);
    // Не перекрашивать скрытую тему из второго корня и не проходить через ссылку в /usr.
    (d.canonicalize().ok()? == d).then_some(d)
}

pub(super) fn apply(roots: &[PathBuf], active: &str, source: &str, on: bool, p: &Pal) -> bool {
    let wrapper = crate::icontheme::ours(active);
    let inherited = wrapper
        .then(|| {
            roots.iter().find_map(|r| {
                let idx = fs::read_to_string(r.join(active).join("index.theme")).ok()?;
                crate::icons::parse_ini(&idx)
                    .into_iter()
                    .find(|(k, _)| k == "Icon Theme")?
                    .1
                    .get("Inherits")?
                    .split(',')
                    .next()
                    .map(|s| s.trim().to_owned())
            })
        })
        .flatten();
    let theme = if wrapper {
        inherited.as_deref().unwrap_or(source)
    } else {
        active
    };
    if !name(theme) || !theme.starts_with("Neuwaita") {
        return false;
    }
    let Some(dir) = root(roots, theme) else {
        return false;
    };
    let changed = neuwaita(&dir, p, on);
    if changed {
        for d in [Some(dir), wrapper.then(|| root(roots, active)).flatten()]
            .into_iter()
            .flatten()
        {
            if let Ok(f) = fs::File::open(d) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
        }
    }
    changed
}

// Перед заменой SVG сохраняем и последние байты, и ожидаемый результат. Если после
// сохранения записи шелл остановился или запись SVG не удалась, старый файл всё ещё
// опознаётся как наш; если изменился посторонним способом — не трогаем его.
#[derive(serde::Serialize, serde::Deserialize)]
struct Change {
    original: String,
    last: String,
    pending: Option<String>,
}

fn neuwaita(dir: &Path, p: &Pal, on: bool) -> bool {
    let places = dir.join("scalable/places");
    if places.canonicalize().as_deref().ok() != Some(places.as_path()) {
        return false;
    }
    let f = places.join("folder.svg");
    if f.is_symlink() {
        return false;
    }
    let Ok(cur) = fs::read_to_string(&f) else {
        return false;
    };
    let mark = f.with_extension("svg.hikari-tint.json");
    if mark.is_symlink() {
        return false;
    }
    let record: Option<Change> = match fs::read_to_string(&mark) {
        Ok(s) => match serde_json::from_str(&s) {
            Ok(m) => Some(m),
            Err(_) => return false,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return false,
    };
    // После чужого редактирования не затираем изменения, даже при выключении.
    if record
        .as_ref()
        .is_some_and(|s| s.last != cur && s.pending.as_ref() != Some(&cur))
    {
        if !on {
            let _ = fs::remove_file(mark);
        }
        return false;
    }
    if !on {
        let Some(change) = record else {
            return false;
        };
        if crate::config::write_atomic(&f, &change.original).is_err() {
            return false;
        }
        let _ = fs::remove_file(mark);
        return change.original != cur;
    }
    let Some(new) = set_fill(&cur, "path6", &h(p.accent))
        .and_then(|s| set_fill(&s, "path8", &h(p.accent.lerp(crate::theme::WHITE, 0.68))))
    else {
        return false;
    };
    if new == cur {
        return false;
    }
    // Старую резервную копию .hikari не переписываем: без точной записи последнего
    // применённого SVG нельзя отличить результат старой версии от чужой правки.
    let mut change = Change {
        original: record.map_or_else(|| cur.clone(), |r| r.original),
        last: cur,
        pending: Some(new.clone()),
    };
    let save = |r: &Change| crate::config::write_atomic(&mark, &serde_json::to_string(r).unwrap());
    if save(&change).is_err() || crate::config::write_atomic(&f, &new).is_err() {
        return false;
    }
    change.last = new;
    change.pending = None;
    let _ = save(&change); // при ошибке остаётся восстанавливаемая запись pending
    true
}

#[cfg(all(test, feature = "recolor"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const NEU: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><path d="M3 9h15l4 4h23v26H3z" id="path6" style="fill:#101010"/><path d="M3 18h42v22H3z" id="path8" style="fill:#eeeeee"/></svg>"##;
    const BASE: &str = "[Icon Theme]\nDirectories=scalable/places\n[scalable/places]\nSize=48\nType=Scalable\nContext=Places\n";

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn palette() -> Pal {
        Pal::of(&crate::theme::Theme::new(
            0xe0302a, 0.2, 0.9, 0.0, 0.0, false,
        ))
    }

    #[test]
    fn checkbox_pipeline_isolated() {
        // Отдельный процесс для environment: параллельные тесты и рабочая шина не затрагиваются.
        if std::env::var_os("HIKARI_FOLDER_TINT_FIXTURE").is_none() {
            let d = hikari_px::paths::private_tmp("hikari-folder-tint-test").unwrap();
            let exe = std::env::current_exe().unwrap();
            let status = std::process::Command::new(exe)
                .args([
                    "--exact",
                    "recolor::folder_tint::tests::checkbox_pipeline_isolated",
                    "--nocapture",
                ])
                .env_clear()
                .env("HIKARI_FOLDER_TINT_FIXTURE", "1")
                .env("HOME", &d)
                .env("XDG_CONFIG_HOME", d.join("cfg"))
                .env("XDG_DATA_HOME", d.join("data"))
                .env("XDG_DATA_DIRS", d.join("sys"))
                .env("XDG_STATE_HOME", d.join("state"))
                .env("XDG_RUNTIME_DIR", &d)
                .env("PATH", d.join("bin"))
                .env(
                    "DBUS_SESSION_BUS_ADDRESS",
                    format!("unix:path={}/no-bus", d.display()),
                )
                .status()
                .unwrap();
            fs::remove_dir_all(d).unwrap();
            assert!(status.success());
            return;
        }
        let home = hikari_px::paths::home();
        let data = hikari_px::paths::data_dir().join("icons");
        let gtk = hikari_px::paths::config_dir().join("gtk-4.0/settings.ini");
        let dbus = home.join("bin/gsettings");
        put(&dbus, "#!/bin/sh\nif [ \"$1\" = get ]; then printf \"'%s'\\n\" hikari-icons; else echo set >> \"$HOME/bad-set\"; fi\n");
        fs::set_permissions(&dbus, fs::Permissions::from_mode(0o700)).unwrap();
        put(&gtk, "[Settings]\ngtk-icon-theme-name=hikari-icons\n");
        let wrapper = data.join("hikari-icons/index.theme");
        put(
            &wrapper,
            "[Icon Theme]\nInherits=Neuwaita,hicolor\nDirectories=\n",
        );
        let n = data.join("Neuwaita");
        put(&n.join("index.theme"), BASE);
        let f = n.join("scalable/places/folder.svg");
        let doc = f.with_file_name("folder-documents.svg");
        put(&f, NEU);
        put(&doc, "special independent icon");
        let shadow = home.join(".icons/Neuwaita");
        put(&shadow.join("index.theme"), BASE);
        put(&shadow.join("scalable/places/folder.svg"), "shadow");
        let legacy = f.with_extension("svg.hikari");
        put(&legacy, "прежняя резервная копия");
        let ui_apply = |on: bool| {
            super::super::apply(
                &palette(),
                if on { vec!["icons".into()] } else { vec![] }.as_slice(),
                "Papirus",
            )
        };
        let screenshot_dir_icon = || {
            crate::icons::Icons::new("hikari-icons")
                .find("folder", 48)
                .unwrap()
        };
        assert_eq!(screenshot_dir_icon(), f);
        let pixels = |theme| {
            crate::icons::Icons::new(theme)
                .get("folder", 48)
                .unwrap()
                .px
                .clone()
        };
        let initial_pixels = pixels("hikari-icons");
        assert!(ui_apply(true)); // реальный Inherits важнее устаревшего сохранённого имени
        let changed = fs::read_to_string(screenshot_dir_icon()).unwrap();
        assert!(changed.contains(&h(palette().accent)) && changed != NEU);
        assert_eq!(
            fs::read_to_string(&doc).unwrap(),
            "special independent icon"
        );
        assert_eq!(
            fs::read_to_string(shadow.join("scalable/places/folder.svg")).unwrap(),
            "shadow"
        );
        assert_eq!(pixels("Neuwaita"), pixels("hikari-icons"));
        assert_ne!(pixels("hikari-icons"), initial_pixels);
        assert!(pixels("Neuwaita").contains(&palette().accent.0));
        assert!(!ui_apply(true)); // повторное применение не трогает диск
        assert!(ui_apply(false));
        assert_eq!(fs::read_to_string(&f).unwrap(), NEU);
        assert!(ui_apply(true));
        put(&f, "changed by another app");
        assert!(!ui_apply(false));
        assert_eq!(fs::read_to_string(&f).unwrap(), "changed by another app");
        assert_eq!(
            fs::read_to_string(&gtk).unwrap(),
            "[Settings]\ngtk-icon-theme-name=hikari-icons\n"
        );
        // Обрыв между записью журнала и заменой SVG: on должен повториться,
        // off должен восстановить даже в случае обрыва прямо после замены SVG.
        put(&f, NEU);
        let mark = f.with_extension("svg.hikari-tint.json");
        let inflight = Change {
            original: NEU.to_owned(),
            last: NEU.to_owned(),
            pending: Some(changed.clone()),
        };
        put(&mark, &serde_json::to_string(&inflight).unwrap());
        assert!(ui_apply(true));
        put(&mark, &serde_json::to_string(&inflight).unwrap());
        assert!(ui_apply(false));
        assert_eq!(fs::read_to_string(&f).unwrap(), NEU);
        assert_eq!(
            fs::read_to_string(&legacy).unwrap(),
            "прежняя резервная копия"
        );
        put(&wrapper, "[Icon Theme]\nInherits=Papirus,hicolor\n");
        assert!(!ui_apply(true)); // обёртку Papirus не меняем
        put(&wrapper, "[Icon Theme]\nInherits=Neuwaita,hicolor\n");
        put(&dbus, "#!/bin/sh\nprintf \"'Adwaita'\\n\"\n");
        put(&f, NEU);
        assert!(!ui_apply(true)); // пользователь выбрал другую тему через gsettings
        assert_eq!(fs::read_to_string(&f).unwrap(), NEU);
        assert!(!home.join("bad-set").exists());
    }
}
