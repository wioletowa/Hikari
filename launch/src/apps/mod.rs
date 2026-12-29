//! Applications from `.desktop` files in the XDG data dirs (flatpak exports included when
//! they are in `$XDG_DATA_DIRS`).

mod desktop;

use std::{
    collections::HashSet,
    fs::Metadata,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use crate::base::{Action, Config, Icon, Item, Provider, Spawn};
use desktop::Entry;
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    enabled: Option<bool>,
}

/// `[apps]`: `enabled = false` turns the provider off.
pub fn from_config(config: &Config) -> Result<Option<Box<dyn Provider>>, String> {
    let s: Settings = config.provider("apps")?;
    Ok((s.enabled != Some(false)).then(|| Box::new(Apps::new()) as Box<dyn Provider>))
}

/// Launchers whose name says nothing about the app they start.
const WRAPPERS: &[&str] = &[
    "flatpak",
    "env",
    "sh",
    "bash",
    "dbus-launch",
    "gtk-launch",
    "gio",
    "snap",
    "steam",
    "wine",
    "java",
    "python3",
    "python",
];

pub struct Apps {
    dirs: Vec<PathBuf>,
    locales: Vec<String>,
    desktops: Vec<String>,
    /// Метки каталогов, ярлыков и целей ссылок (в том числе пока отсутствующих).
    stamps: Vec<(PathBuf, Option<Stamp>)>,
}

type Stamp = (u64, u64, i64, i64, u64);

fn stamp(m: &Metadata) -> Stamp {
    (m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len())
}

impl Apps {
    pub fn new() -> Self {
        Self {
            dirs: application_dirs(),
            locales: desktop::locales(),
            desktops: std::env::var("XDG_CURRENT_DESKTOP")
                .unwrap_or_default()
                .split(':')
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase)
                .collect(),
            stamps: Vec::new(),
        }
    }

    fn item(&self, id: &str, path: &Path) -> Option<Item> {
        let text = std::fs::read_to_string(path).ok()?;
        let e = Entry::parse(&text);
        if e.get("Type") != Some("Application") || e.bool("NoDisplay") || e.bool("Hidden") {
            return None;
        }
        let shown_in = |key| {
            e.list(e.get(key))
                .iter()
                .any(|d| self.desktops.contains(&d.to_lowercase()))
        };
        if e.get("OnlyShowIn").is_some() && !shown_in("OnlyShowIn") || shown_in("NotShowIn") {
            return None;
        }
        if let Some(t) = e.get("TryExec")
            && !executable_exists(t)
        {
            return None;
        }
        let name = e.localized("Name", &self.locales)?.to_owned();
        let icon = e.get("Icon").filter(|i| !i.is_empty());
        let argv = desktop::exec_argv(e.get("Exec")?, icon, &name, &path.to_string_lossy())?;
        let generic = e.localized("GenericName", &self.locales).unwrap_or("");
        let comment = e.localized("Comment", &self.locales).unwrap_or("");
        let keywords = e.list(e.localized("Keywords", &self.locales)).join(" ");
        let exe = Path::new(&argv[0])
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dedup = (!exe.is_empty() && !WRAPPERS.contains(&exe.as_str())).then(|| exe.clone());
        Some(Item {
            id: format!("app:{id}"),
            subtitle: [generic, comment]
                .into_iter()
                .find(|s| !s.is_empty())
                .unwrap_or("Приложение")
                .to_owned(),
            // полный путь тоже «имя»: значок программы рисуется в выбранном стиле
            icon: match icon {
                Some(i) => Icon::Name(i.to_owned()),
                None => Icon::None,
            },
            keywords: [
                generic,
                keywords.as_str(),
                exe.as_str(),
                id.trim_end_matches(".desktop"),
            ]
            .join(" "),
            action: Action::Spawn(Spawn {
                argv,
                cwd: e.get("Path").filter(|p| !p.is_empty()).map(PathBuf::from),
                terminal: e.bool("Terminal"),
                confirm: false,
            }),
            dedup,
            secondary: None,
            emphasis: None,
            busy: false,
            wrap: false,
            title: name,
        })
    }
}

impl Default for Apps {
    fn default() -> Self {
        Self::new()
    }
}

impl Provider for Apps {
    fn id(&self) -> &'static str {
        "apps"
    }

    fn items(&mut self) -> Vec<Item> {
        let t = std::time::Instant::now();
        self.stamps.clear();
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for dir in &self.dirs {
            let stamps = &mut self.stamps;
            for (id, path) in desktop_files(dir, |p, m| stamps.push((p.to_owned(), m.map(stamp)))) {
                // The same desktop file id in a later dir is shadowed, even if hidden here.
                if seen.insert(id.clone())
                    && let Some(item) = self.item(&id, &path)
                {
                    items.push(item);
                }
            }
        }
        log::debug!(
            "{} apps from {} dirs in {:?}",
            items.len(),
            self.dirs.len(),
            t.elapsed()
        );
        items
    }

    fn changed(&mut self) -> bool {
        self.stamps
            .iter()
            .any(|(p, old)| std::fs::metadata(p).ok().as_ref().map(stamp) != *old)
    }
}

/// Асинхронный адаптер только для списка .desktop в графическом лаунчере.
pub fn background(inner: Box<dyn Provider>) -> Box<dyn Provider> {
    use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
    struct Async {
        poll: SyncSender<Option<crate::Waker>>,
        ready: Receiver<Vec<Item>>,
        pending: Vec<Item>,
        wake: Option<crate::Waker>,
    }
    impl Provider for Async {
        fn id(&self) -> &'static str { "apps" }
        fn items(&mut self) -> Vec<Item> { std::mem::take(&mut self.pending) }
        fn set_waker(&mut self, wake: crate::Waker) {
            self.wake = Some(wake);
            let _ = self.poll.try_send(self.wake.clone());
        }
        fn changed(&mut self) -> bool {
            let _ = self.poll.try_send(self.wake.clone());
            if let Some(items) = self.ready.try_iter().last() {
                self.pending = items;
                true
            } else { false }
        }
    }
    let (poll, jobs) = sync_channel::<Option<crate::Waker>>(1);
    let (results, ready) = sync_channel(1);
    std::thread::spawn(move || {
        let mut inner = inner;
        let mut first = true;
        while let Ok(wake) = jobs.recv() {
            if first || inner.changed() {
                first = false;
                if results.send(inner.items()).is_err() { break; }
                if let Some(wake) = wake { wake(); }
            }
        }
    });
    Box::new(Async { poll, ready, wake: None, pending: vec![] })
}

/// The .desktop file behind a launcher id ("app:foo.desktop" or "foo.desktop"), as the menu sees it.
pub fn desktop_file(id: &str) -> Option<PathBuf> {
    let id = id.strip_prefix("app:").unwrap_or(id);
    for dir in application_dirs() {
        if let Some((_, p)) = desktop_files(&dir, |_, _| {})
            .into_iter()
            .find(|(f, _)| f == id)
        {
            return Some(p);
        }
    }
    None
}

/// `$XDG_DATA_HOME/applications`, then `<dir>/applications` for each of `$XDG_DATA_DIRS`.
fn application_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(|| home.join(".local/share"), PathBuf::from);
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut dirs = vec![data_home.join("applications")];
    for d in data_dirs.split(':').filter(|d| !d.is_empty()) {
        let p = Path::new(d).join("applications");
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

/// Один обход и для индекса, и для его меток: экспорт часто ведёт в другой каталог.
fn desktop_files(
    root: &Path,
    mut mark: impl FnMut(&Path, Option<&Metadata>),
) -> Vec<(String, PathBuf)> {
    fn walk(
        root: &Path,
        path: &Path,
        parents: &mut Vec<(u64, u64)>,
        out: &mut Vec<(String, PathBuf)>,
        mark: &mut impl FnMut(&Path, Option<&Metadata>),
    ) {
        let meta = std::fs::metadata(path).ok();
        mark(path, meta.as_ref());
        let Some(m) = meta else { return };
        if m.is_dir() {
            let key = (m.dev(), m.ino());
            if parents.contains(&key) {
                return;
            }
            if let Ok(rd) = std::fs::read_dir(path) {
                parents.push(key);
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x == "desktop")
                        || e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink())
                    {
                        walk(root, &p, parents, out, mark);
                    }
                }
                parents.pop();
            }
        } else if m.is_file()
            && path.extension().is_some_and(|x| x == "desktop")
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push((rel.to_string_lossy().replace('/', "-"), path.to_owned()));
        }
    }
    let mut files = Vec::new();
    walk(root, root, &mut Vec::new(), &mut files, &mut mark);
    files.sort();
    files
}

fn executable_exists(prog: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let ok = |p: &Path| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if prog.contains('/') {
        return ok(Path::new(prog));
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| ok(&d.join(prog))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::Engine;
    use std::{fs, os::unix::fs::symlink};

    fn write_app(path: &Path, name: &str, extra: &str) {
        fs::write(
            path,
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\n{extra}"),
        )
        .unwrap();
    }

    fn engine(dirs: Vec<PathBuf>) -> Engine {
        Engine::new(
            vec![Box::new(Apps {
                dirs,
                ..Default::default()
            })],
            10,
        )
    }

    #[test]
    fn hidden_or_deleted_entry_disappears_from_search_and_grid() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("photo.desktop");
        write_app(&file, "Photo", "");
        let mut e = engine(vec![tmp.path().into()]);
        assert_eq!(e.query("Photo").len(), 1);
        write_app(&file, "Photo", "Hidden=true\n");
        assert!(e.refresh());
        assert!(e.query("Photo").is_empty());
        assert!(e.all().is_empty());
        write_app(&file, "Photo", "");
        assert!(e.refresh());
        assert_eq!(e.all().len(), 1);
        let dir = fs::File::open(tmp.path()).unwrap();
        let stamp = dir.metadata().unwrap().modified().unwrap();
        fs::remove_file(file).unwrap();
        dir.set_modified(stamp).unwrap();
        assert!(e.refresh());
        assert!(e.query("Photo").is_empty());
        assert!(e.all().is_empty());
        assert!(!e.refresh());
    }

    #[test]
    fn broken_export_restores_lower_priority_desktop_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("user");
        let system = tmp.path().join("system");
        fs::create_dir(&user).unwrap();
        fs::create_dir(&system).unwrap();
        let target = tmp.path().join("export.desktop");
        write_app(&target, "Local", "");
        write_app(&system.join("app.desktop"), "System", "");
        symlink(&target, user.join("app.desktop")).unwrap();
        let mut e = engine(vec![user, system]);
        assert_eq!(e.item("app.desktop").unwrap().title, "Local");
        fs::remove_file(&target).unwrap();
        assert!(e.refresh());
        assert!(e.query("Local").is_empty());
        assert_eq!(e.item("app.desktop").unwrap().title, "System");
        write_app(&target, "Local", "");
        assert!(e.refresh());
        assert_eq!(e.item("app.desktop").unwrap().title, "Local");
    }
}
