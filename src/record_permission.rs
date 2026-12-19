// Последнее выданное порталом разрешение. Не входит в настройки/темы/экспорт/бэкапы.
use serde::{Deserialize, Serialize};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const NAME: &str = "monitor";
const MAX: u64 = 8192;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Monitor {
    pub name: String,
    pub make_model: (String, String),
    pub pos: (i32, i32),
    pub logical: (i32, i32),
    pub physical: (i32, i32),
    pub transform: u32,
}

#[derive(Serialize, Deserialize)]
struct Grant {
    monitor: Monitor,
    token: String,
}

fn path() -> PathBuf {
    hikari_px::paths::state_dir().join("record-consent")
}

fn safe_dir(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| {
        m.is_dir()
            && m.uid() == unsafe { libc::geteuid() }
            && m.permissions().mode() & 0o777 == 0o700
    })
}

fn valid_token(s: &str) -> bool {
    !s.is_empty() && s.len() <= 1024 && !s.chars().any(|c| c.is_control())
}

fn take_in(dir: &Path, monitor: &Monitor) -> Option<String> {
    if !safe_dir(dir) {
        return None;
    }
    let path = dir.join(NAME);
    let mut f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
        .ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file()
        || m.uid() != unsafe { libc::geteuid() }
        || m.nlink() != 1
        || m.permissions().mode() & 0o777 != 0o600
        || m.len() > MAX
    {
        return None;
    }
    // Одноразовый токен: читаем только если именно мы убрали его с диска.
    fs::remove_file(&path).ok()?;
    let mut buf = Vec::new();
    (&mut f).take(MAX + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > MAX {
        return None;
    }
    let grant: Grant = serde_json::from_slice(&buf).ok()?;
    (grant.monitor == *monitor && valid_token(&grant.token)).then_some(grant.token)
}

fn save_in(dir: &Path, monitor: &Monitor, token: String) {
    if !valid_token(&token) {
        return;
    }
    let _ = DirBuilder::new().mode(0o700).create(dir);
    if !safe_dir(dir) {
        return;
    }
    let Ok(data) = serde_json::to_vec(&Grant {
        monitor: monitor.clone(),
        token,
    }) else {
        return;
    };
    if data.len() as u64 > MAX {
        return;
    }
    if let Ok(mut temp) = tempfile::NamedTempFile::new_in(dir) {
        if temp.write_all(&data).is_ok() {
            let _ = temp.persist(dir.join(NAME));
        }
    }
}

pub(super) fn take(monitor: &Monitor) -> Option<String> {
    take_in(&path(), monitor)
}

pub(super) fn save(monitor: &Monitor, token: String) {
    save_in(&path(), monitor, token);
}

pub(super) fn forget() {
    let dir = path();
    if safe_dir(&dir) {
        let _ = fs::remove_file(dir.join(NAME));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grant_is_private_single_use_and_monitor_bound() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("consent");
        let monitor = Monitor {
            name: "DP-1".into(),
            make_model: ("Demo".into(), "Monitor".into()),
            pos: (0, 0),
            logical: (1920, 1080),
            physical: (1920, 1080),
            transform: 0,
        };
        let mut other = monitor.clone();
        other.physical = (2560, 1440);
        save_in(&dir, &monitor, "test-one".into());
        assert_eq!(
            fs::metadata(dir.join(NAME)).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(take_in(&dir, &other).is_none());
        assert!(take_in(&dir, &monitor).is_none());
        save_in(&dir, &monitor, "test-two".into());
        assert_eq!(take_in(&dir, &monitor).as_deref(), Some("test-two"));
        assert!(take_in(&dir, &monitor).is_none());
    }
}
