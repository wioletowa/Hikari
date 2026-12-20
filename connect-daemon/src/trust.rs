// Кто мы и кому верим. ~/.local/share/hikari/connect (0700): свой ключ и сертификат (key.pem — 0600) и
// devices.json — сопряжённые устройства с их сертификатами. Это данные, не настройки: в резервную копию
// настроек и в темы они не попадают.

use crate::ssl::{Cert, Key};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub fn dir() -> PathBuf {
    hikari_px::paths::data_dir().join("hikari/connect")
}

/// своя папка 0700 (создаётся и чинится)
fn ensure_dir() -> std::io::Result<PathBuf> {
    let d = dir();
    std::fs::create_dir_all(&d)?;
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
    Ok(d)
}

/// записать файл только для себя: временный рядом (0600), затем переименование
fn write_private(p: &Path, text: &str) -> std::io::Result<()> {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = p.with_file_name(format!(".{name}.tmp~{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let r = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, p)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

pub struct Me {
    pub id: String,
    pub key: Key,
    pub cert: Cert,
}

/// свой ключ и сертификат; нет или испорчены — создаются заново (тогда сопряжения теряют смысл и
/// забываются: телефон знал старый сертификат)
pub fn me() -> Result<Me, String> {
    let d = ensure_dir().map_err(|e| e.to_string())?;
    let (kp, cp) = (d.join("key.pem"), d.join("cert.pem"));
    if let (Ok(mut k), Ok(c)) = (std::fs::read_to_string(&kp), std::fs::read_to_string(&cp)) {
        let parsed = (Key::from_pem(&k), Cert::from_pem(&c));
        hikari_px::ui::wipe(&mut k);
        if let (Some(key), Some(cert)) = parsed {
            let id = cert.cn();
            if crate::proto::valid_id(&id) {
                return Ok(Me { id, key, cert });
            }
        }
    }
    let id = crate::ssl::hex(&crate::ssl::random(16));
    let (key, cert) = crate::ssl::generate(&id)?;
    let mut kpem = key.pem();
    let kr = write_private(&kp, &kpem);
    hikari_px::ui::wipe(&mut kpem);
    kr.map_err(|e| e.to_string())?;
    write_private(&cp, &cert.pem()).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(d.join("devices.json"));
    Ok(Me { id, key, cert })
}

/// путь к своему ключу: sshfs входит им на телефон (sftp)
pub fn key_path() -> PathBuf {
    dir().join("key.pem")
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Trusted {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// сертификат в PEM: только он подтверждает, что это то самое устройство
    pub cert: String,
    pub version: i64,
    /// когда сопрягли (секунды)
    pub since: i64,
    /// последний известный адрес: сюда стучимся сами, если широковещание не доходит
    pub addr: String,
}

pub type Devices = BTreeMap<String, Trusted>;

pub fn load() -> Devices {
    std::fs::read_to_string(dir().join("devices.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(d: &Devices) {
    if ensure_dir().is_ok() {
        let _ = write_private(
            &dir().join("devices.json"),
            &(serde_json::to_string_pretty(d).unwrap_or_default() + "\n"),
        );
    }
}

/// тот же ли это сертификат, что запомнен при сопряжении
pub fn same_cert(t: &Trusted, c: &Cert) -> bool {
    let der = c.der();
    !der.is_empty() && Cert::from_pem(&t.cert).is_some_and(|x| x.der() == der)
}
