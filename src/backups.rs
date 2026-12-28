// Резервные копии настроек (вкладка «копии», по мотивам hikari 3.1): снимок всей папки
// ~/.config/hikari одной кнопкой и сам раз в сутки (backupDaily), список копий с датой и размером,
// вернуть любую — текущее перед этим тоже сохраняется («до возврата»), так что возврат отменяем.
// Копии — папки ~/.local/share/hikari/backups/<дата_время>-<вид> (0700); вид: manual, daily, before.
// Свои (manual) живут, пока их не удалишь; daily и before — последние backupKeep штук каждого вида.

use crate::app::{App, State};
use crate::font::PX;
use crate::gfx::R;
use crate::settings::title;
use crate::ui::{Act, Tone, Ui};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const KEEP: &[u32] = &[3, 7, 14, 30];

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: String,
    /// «2026-12-14 15:30»
    pub when: String,
    pub size: u64,
}

pub fn dir() -> PathBuf {
    crate::config::data_dir().join("hikari/backups")
}

fn src() -> PathBuf {
    crate::config::config_dir().join("hikari")
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Ссылки переносим как есть, не обходим их цели.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let ft = e.file_type()?;
        let dst = to.join(e.file_name());
        if ft.is_dir() {
            copy_tree(&e.path(), &dst)?;
        } else if ft.is_file() {
            std::fs::copy(e.path(), dst)?;
        } else if ft.is_symlink() {
            std::os::unix::fs::symlink(std::fs::read_link(e.path())?, dst)?;
        } else {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
    }
    Ok(())
}

fn size_of(p: &Path) -> u64 {
    std::fs::read_dir(p).map_or(0, |rd| {
        rd.flatten()
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => size_of(&e.path()),
                Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
                _ => 0,
            })
            .sum()
    })
}

/// копии, новые первыми
fn entries(root: &Path) -> Vec<Entry> {
    let mut v: Vec<Entry> = std::fs::read_dir(root)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter_map(|e| {
                    let name = e.file_name().to_str()?.to_string();
                    if name.starts_with('.') {
                        return None;
                    }
                    let (stamp, kind) = name.rsplit_once('-')?;
                    let (d, t) = stamp.split_once('_')?;
                    let when = format!("{d} {}", t.get(..5)?.replace('-', ":"));
                    Some(Entry {
                        size: 0,
                        kind: kind.to_string(),
                        when,
                        name,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.name.cmp(&a.name));
    v
}

fn list(root: &Path) -> Vec<Entry> {
    let mut items = entries(root);
    items.truncate(40);
    for e in &mut items {
        e.size = size_of(&root.join(&e.name));
    }
    items
}

fn snapshot(from: &Path, root: &Path, kind: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700))?;
    if root.canonicalize()?.starts_with(from.canonicalize()?) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let stage = tempfile::tempdir_in(root)?;
    copy_tree(from, stage.path())?;
    let stamp = crate::snap::strftime("%Y-%m-%d_%H-%M-%S");
    for i in 1u64.. {
        let suffix = if i == 1 {
            String::new()
        } else {
            format!(".{i:08}")
        };
        let dst = root.join(format!("{stamp}{suffix}-{kind}"));
        match crate::fileops::rename_new(stage.path(), &dst) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            result => return result,
        }
    }
    unreachable!()
}

fn rotate(root: &Path, kind: &str, keep: u32) {
    for old in entries(root)
        .into_iter()
        .filter(|e| e.kind == kind)
        .skip(keep.max(1) as usize)
    {
        if let Err(e) = std::fs::remove_dir_all(root.join(old.name)) {
            hikari_px::logln!("hikari: {e}");
        }
    }
}

fn selected(root: &Path, name: &str) -> std::io::Result<PathBuf> {
    if !entries(root).iter().any(|e| e.name == name) {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(root.join(name))
}

fn restore(active: &Path, root: &Path, name: &str, keep: u32) -> std::io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    let active = active.canonicalize()?;
    let active = active.as_path();
    let from = selected(root, name)?;
    let stage = tempfile::tempdir_in(active.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    copy_tree(&from, stage.path())?;
    let settings = stage.path().join("settings.json");
    if !settings.try_exists()? && active.join("settings.json").try_exists()? {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    if settings.try_exists()? {
        crate::config::read_object(&settings)?;
    }
    snapshot(active, root, "before")?;
    // До обмена рабочее дерево не меняется. После обмена старое дерево принадлежит stage.
    renameat_with(CWD, stage.path(), CWD, active, RenameFlags::EXCHANGE)?;
    rotate(root, "before", keep);
    Ok(())
}

/// пора ли суточной: последней daily нет или ей сутки
fn daily_due() -> bool {
    let newest = entries(&dir()).into_iter().find(|e| e.kind == "daily");
    newest.is_none_or(|e| {
        std::fs::metadata(dir().join(e.name))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_none_or(|age| age.as_secs() >= 86_400)
    })
}

static CHECKED: AtomicI64 = AtomicI64::new(0);

pub fn human(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.0} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1048576.0)
    }
}

pub fn kind_label(k: &str) -> &'static str {
    match k {
        "daily" => "сама, раз в сутки",
        "before" => "до возврата",
        _ => "своя",
    }
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let x2 = b.x + half + 20;
    let mut y = title(ui, b.x, b.y, b.w, "копии настроек");
    ui.toggle(
        R::new(b.x, y, half, 40),
        "копия раз в сутки",
        "",
        s.backup_daily,
        Act::SBool("backup_daily"),
    );
    ui.button(
        R::new(x2, y + 6, 160, 28),
        &crate::tf!("хранить {}", "keep {}", s.backup_keep),
        "",
        Tone::Plain,
        false,
        true,
        Act::SCycle("bak_keep"),
    );
    y += 48;
    ui.button(
        R::new(b.x, y, 220, 28),
        "сохранить сейчас",
        "save",
        Tone::Plain,
        false,
        !st.bak_busy,
        Act::SCycle("bak_make"),
    );
    if !st.bak_msg.is_empty() {
        ui.text_in(PX, R::new(b.x + 232, y, b.w - 232, 28), &st.bak_msg, t.text_dim);
    }
    y += 40;
    ui.wrap(
        PX,
        R::new(b.x, y, b.w, 40),
        "копия — вся папка ~/.config/hikari. «вернуть» сперва сохраняет то, что сейчас, так что возврат можно отменить",
        t.text_faint,
        2,
    );
    y += 44;
    y = title(ui, b.x, y, b.w, "сохранённые");
    let list = &st.backups;
    if list.is_empty() {
        ui.text_in(PX, R::new(b.x, y, b.w, 20), "пока ни одной", t.text_faint);
        return;
    }
    for e in list.iter().take(40) {
        let r = R::new(b.x, y, b.w, 36);
        ui.cv.fill(r, t.surface);
        ui.text_in(PX, R::new(r.x + 10, r.y, 150, r.h), &e.when, t.text);
        ui.text_in(PX, R::new(r.x + 160, r.y, 200, r.h), kind_label(&e.kind), t.text_dim);
        ui.text_in(PX, R::new(r.x + 360, r.y, 80, r.h), &human(e.size), t.text_faint);
        ui.button(
            R::new(r.right() - 160, r.y + 4, 116, r.h - 8),
            "вернуть",
            "",
            Tone::Plain,
            false,
            !st.bak_busy,
            Act::BakRestore(e.name.clone()),
        );
        ui.button(
            R::new(r.right() - 38, r.y + 4, 34, r.h - 8),
            "",
            "trash",
            Tone::Ghost,
            false,
            !st.bak_busy,
            Act::BakDel(e.name.clone()),
        );
        y += 40;
    }
}

enum Job {
    Refresh,
    Daily,
    Manual,
    Restore(String),
    Delete(String),
}

impl Job {
    fn run(&self, keep: u32) -> std::io::Result<String> {
        if matches!(self, Self::Refresh) {
            return Ok(String::new());
        }
        let _guard = crate::config::settings_lock()?;
        let root = dir();
        let active = src();
        match self {
            Self::Manual => {
                snapshot(&active, &root, "manual")?;
                return Ok(crate::i18n::tr("сохранено").into());
            }
            Self::Daily if daily_due() => {
                snapshot(&active, &root, "daily")?;
                rotate(&root, "daily", keep);
            }
            Self::Restore(name) => {
                restore(&active, &root, name, keep)?;
                return Ok(crate::i18n::tr("возвращено").into());
            }
            Self::Delete(name) => std::fs::remove_dir_all(selected(&root, name)?)?,
            _ => {}
        }
        Ok(String::new())
    }
}

impl App {
    fn bak_start(&mut self, job: Job) {
        if self.st.bak_busy {
            return;
        }
        if matches!(job, Job::Manual | Job::Restore(_)) && self.save_now().is_err() {
            return;
        }
        let keep = self.st.set.backup_keep;
        let tx = self.tx.clone();
        self.st.bak_busy = true;
        self.st.bak_msg = "…".into();
        self.dirty_panels();
        std::thread::spawn(move || {
            let result = job.run(keep).map_err(|e| e.to_string());
            let reload = matches!(job, Job::Restore(_)) && result.is_ok();
            if let Err(e) = &result {
                hikari_px::logln!("hikari: {e}");
            }
            let _ = tx.send(crate::app::Msg::Backups(list(&dir()), result, reload));
        });
    }

    pub fn bak_refresh(&mut self) {
        self.bak_start(Job::Refresh);
    }
    pub fn bak_make(&mut self) {
        self.bak_start(Job::Manual);
    }
    pub fn bak_restore(&mut self, name: &str) {
        self.bak_start(Job::Restore(name.into()));
    }
    pub fn bak_del(&mut self, name: &str) {
        self.bak_start(Job::Delete(name.into()));
    }

    pub fn bak_tick(&mut self) {
        let n = now();
        if self.st.bak_busy
            || !self.st.set.backup_daily
            || n - CHECKED.load(Ordering::Relaxed) < 600
        {
            return;
        }
        CHECKED.store(n, Ordering::Relaxed);
        self.bak_start(Job::Daily);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oldest_before() {
        let d = tempfile::tempdir().unwrap();
        let active = d.path().join("config");
        let root = d.path().join("backups");
        std::fs::create_dir(&active).unwrap();
        std::fs::write(active.join("current"), "keep").unwrap();
        for i in 1..=3 {
            let path = root.join(format!("2000-01-0{i}_12-00-00-before"));
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("note"), i.to_string()).unwrap();
            std::os::unix::fs::symlink("note", path.join("link")).unwrap();
        }
        restore(&active, &root, &list(&root)[2].name, 3).unwrap();
        assert_eq!(std::fs::read_to_string(active.join("link")).unwrap(), "1");
        assert!(active.join("link").is_symlink());
        assert_eq!(list(&root).len(), 3);
        assert!(root.join(&list(&root)[0].name).join("current").exists());
    }

    #[test]
    fn incomplete_snapshot_preserves_active_tree() {
        let d = tempfile::tempdir().unwrap();
        let active = d.path().join("config");
        let root = d.path().join("backups");
        let name = "2001-01-01_00-00-00-manual";
        std::fs::create_dir(&active).unwrap();
        std::fs::create_dir_all(root.join(name)).unwrap();
        let path = active.join("settings.json");
        std::fs::write(&path, "{}").unwrap();
        assert!(restore(&active, &root, name, 3).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{}");
    }

    #[test]
    fn failed_snapshot_is_invisible() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("backups");
        let active = d.path().join("config");
        std::fs::write(&active, "not a directory").unwrap();
        assert!(snapshot(&active, &root, "manual").is_err());
        assert!(list(&root).is_empty());
    }
}
