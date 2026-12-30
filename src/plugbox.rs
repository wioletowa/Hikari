// Песочница плагинов (bubblewrap). Плагин — чужая программа: по умолчанию у него нет ни сети, ни
// домашней папки, ни шины D-Bus, ни чужих процессов. Видит он систему и свою папку (только чтение), а
// писать может в папку данных и в папку обмена с шеллом. Остальное просит в plugin.toml
// ([permissions]) и получает, когда пользователь включит. Нет bwrap — плагин не запускается вовсе.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// разрешения: ключ в plugin.toml, имя, что оно даёт
pub const PERMS: [(&str, &str, &str); 3] = [
    ("network", "интернет", "сможет отправлять и получать данные"),
    ("home", "твои файлы", "сможет читать домашнюю папку, кроме ключей и паролей"),
    ("apps", "запуск программ", "сможет предлагать в лаунчере команды, они идут уже без песочницы"),
];

/// что в домашней папке закрыто и при разрешении «твои файлы»
const SECRET: &[&str] = &[
    ".ssh", ".gnupg", ".aws", ".kube", ".docker", ".password-store", ".pki", ".mozilla", ".thunderbird", ".local/share/keyrings",
    ".local/share/kwalletd", ".config/hikari", ".config/gh", ".config/chromium", ".config/google-chrome", ".config/BraveSoftware",
    ".config/discord", ".local/share/TelegramDesktop",
];

/// из /etc — только то, без чего программы не работают
const ETC: &[&str] = &[
    "alternatives", "ca-certificates", "crypto-policies", "fonts", "group", "host.conf", "hosts", "ld.so.cache", "ld.so.conf", "ld.so.conf.d",
    "locale.conf", "localtime", "mime.types", "nsswitch.conf", "passwd", "pki", "resolv.conf", "ssl", "static",
];

pub struct Cage<'a> {
    /// папка плагина: читать
    pub dir: &'a Path,
    /// его данные и обмен с шеллом: писать
    pub data: &'a Path,
    pub share: &'a Path,
    /// файлы из кармана, отданные плагину: читать
    pub inbox: &'a Path,
    pub home: PathBuf,
    /// разрешённое пользователем
    pub grants: &'a [String],
}

pub fn available() -> bool {
    crate::proc::which("bwrap")
}

/// папка данных плагина: переживает обновление и перезапуск
pub fn data_of(id: &str) -> PathBuf {
    hikari_px::paths::data_dir().join("hikari/plugins").join(id)
}

/// Файлы, отданные плагину. На том же диске, что и домашняя папка: туда кладутся ссылки, а не копии.
/// Плагину папка видна только для чтения — испортить исходный через ссылку он не может
pub fn inbox_of(id: &str) -> PathBuf {
    hikari_px::paths::cache_dir().join("hikari/plugin-files").join(id)
}

impl Cage<'_> {
    fn may(&self, perm: &str) -> bool {
        self.grants.iter().any(|g| g == perm)
    }

    /// программа плагина в песочнице; окружение — с нуля: в нём бывают ключи и токены
    pub fn command(&self, argv: &[OsString]) -> Command {
        let mut c = Command::new("bwrap");
        // умер шелл — умер и плагин; своя сессия — чтобы не писать в терминал шелла
        c.args(["--die-with-parent", "--new-session", "--unshare-all"]);
        if self.may("network") {
            c.arg("--share-net");
        }
        c.args(["--ro-bind", "/usr", "/usr", "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run"]);
        for link in ["bin", "sbin", "lib", "lib32", "lib64"] {
            let p = Path::new("/").join(link);
            match std::fs::read_link(&p) {
                Ok(to) => c.arg("--symlink").arg(to).arg(&p),
                Err(_) => c.arg("--ro-bind-try").arg(&p).arg(&p),
            };
        }
        // датчики — в /sys; /nix и /run/current-system — вся система NixOS
        for p in ["/opt", "/sys", "/nix", "/run/current-system"] {
            c.args(["--ro-bind-try", p, p]);
        }
        for name in ETC {
            let p = Path::new("/etc").join(name);
            c.arg("--ro-bind-try").arg(&p).arg(&p);
        }
        if self.may("home") {
            c.arg("--ro-bind").arg(&self.home).arg(&self.home);
            for s in SECRET.iter().map(|s| self.home.join(s)).filter(|p| p.is_dir()) {
                c.arg("--tmpfs").arg(s);
            }
        } else {
            c.arg("--tmpfs").arg(&self.home);
        }
        c.arg("--ro-bind").arg(self.dir).arg(self.dir);
        c.arg("--bind").arg(self.data).arg(self.data);
        c.arg("--bind").arg(self.share).arg(self.share);
        c.arg("--ro-bind").arg(self.inbox).arg(self.inbox);
        c.arg("--chdir").arg(self.dir).arg("--clearenv");
        let mut set = |k: &str, v: OsString| {
            c.arg("--setenv").arg(k).arg(v);
        };
        for (k, v) in std::env::vars_os() {
            let k = k.to_string_lossy().into_owned();
            if matches!(k.as_str(), "PATH" | "LANG" | "LANGUAGE" | "TZ" | "TZDIR" | "LOCALE_ARCHIVE" | "SSL_CERT_FILE" | "NIX_SSL_CERT_FILE") || k.starts_with("LC_") {
                set(&k, v);
            }
        }
        set("HOME", self.home.clone().into());
        set("HIKARI_DATA", self.data.into());
        set("HIKARI_LANG", if crate::i18n::en() { "en" } else { "ru" }.into());
        set("HIKARI_PLUGIN", self.dir.file_name().unwrap_or_default().into());
        c.arg("--").args(argv);
        c
    }
}

/// Файл, который назвал плагин: только из его папок. Ссылка наружу не считается: иначе шелл прочёл бы
/// для него то, что ему самому закрыто
pub fn own_file(roots: &[&Path], name: &str) -> Option<PathBuf> {
    let roots: Vec<PathBuf> = roots.iter().filter_map(|r| r.canonicalize().ok()).collect();
    roots.iter().filter_map(|r| r.join(name).canonicalize().ok()).find(|p| p.is_file() && roots.iter().any(|r| p.starts_with(r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(cage: &Cage, sh: &str) -> String {
        let o = cage.command(&["sh".into(), "-c".into(), sh.into()]).output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().to_string()
    }

    #[test]
    fn a_caged_plugin_sees_no_home_no_net_and_writes_only_its_data() {
        if !available() {
            return;
        }
        let t = tempfile::tempdir_in(std::env::var("HOME").unwrap()).unwrap();
        let sub = |n: &str| {
            let p = t.path().join(n);
            std::fs::create_dir_all(&p).unwrap();
            p
        };
        let (dir, data, share, inbox, home) = (sub("plug"), sub("data"), sub("share"), sub("inbox"), sub("home"));
        // файл из кармана отдан ссылкой
        std::fs::write(t.path().join("photo"), "PHOTO").unwrap();
        std::fs::hard_link(t.path().join("photo"), inbox.join("photo")).unwrap();
        sub("home/.ssh");
        std::fs::write(home.join(".ssh/id"), "KEY").unwrap();
        std::fs::write(home.join("note"), "NOTE").unwrap();
        std::env::set_var("HIKARI_TEST_TOKEN", "TOKEN");
        let none: Vec<String> = vec![];
        let cage = |g| Cage { dir: &dir, data: &data, share: &share, inbox: &inbox, home: home.clone(), grants: g };
        let c = cage(&none);
        assert_eq!(out(&c, "cat ~/note ~/.ssh/id 2>/dev/null; echo end"), "end");
        // из сетей — только своя петля
        let nets = "tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' ' | sort | tr '\\n' ,";
        assert_eq!(out(&c, nets), "lo,");
        assert_eq!(out(&c, "touch x 2>/dev/null || echo ro; touch $HIKARI_DATA/ok && echo rw"), "ro\nrw");
        assert!(data.join("ok").is_file());
        assert_eq!(out(&c, "echo \"[$HIKARI_TEST_TOKEN$DBUS_SESSION_BUS_ADDRESS$XDG_RUNTIME_DIR]\"; ls /run/user 2>/dev/null"), "[]");
        let spoil = format!("cat {0}/photo; echo x 2>/dev/null >{0}/photo || echo ' ro'", inbox.display());
        assert!(out(&c, &spoil).ends_with("ro"), "испортить нельзя");
        assert_eq!(std::fs::read_to_string(t.path().join("photo")).unwrap(), "PHOTO");
        // чужих процессов не видно
        assert!(out(&c, "ls /proc | grep -c '^[0-9]'").parse::<i32>().unwrap() < 8);
        // разрешили файлы: заметка видна, ключи — нет, писать нельзя
        let home_ok = vec!["home".to_string()];
        assert_eq!(out(&cage(&home_ok), "cat ~/note; cat ~/.ssh/id 2>/dev/null; touch ~/x 2>/dev/null || echo ' ro'"), "NOTE ro");
    }

    #[test]
    fn a_plugin_cannot_make_the_shell_read_other_files() {
        let t = tempfile::tempdir().unwrap();
        let (own, other) = (t.path().join("own"), t.path().join("other"));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(own.join("a.png"), "a").unwrap();
        std::fs::write(other.join("b.png"), "b").unwrap();
        std::os::unix::fs::symlink(other.join("b.png"), own.join("link.png")).unwrap();
        assert!(own_file(&[&own], "a.png").is_some());
        assert!(own_file(&[&own], own.join("a.png").to_str().unwrap()).is_some());
        for bad in ["../other/b.png", "link.png", other.join("b.png").to_str().unwrap(), "нет.png", ""] {
            assert!(own_file(&[&own], bad).is_none(), "{bad}");
        }
    }
}
