// Разговор со службой: сокет $XDG_RUNTIME_DIR/hikari-connect.sock (0600, только свой пользователь по
// SO_PEERCRED). Строка JSON — команда, строка JSON — ответ. Команда watch не кончается: служба шлёт
// всё состояние строкой при каждом изменении (так шелл рисует бар, всплывашку и виджет).

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

pub fn path() -> PathBuf {
    run_dir().join("hikari-connect.sock")
}

/// своя папка времени работы (сокет, точки монтирования телефона). Без XDG_RUNTIME_DIR —
/// /run/user/UID (она только своя), не /tmp: там сокет или папку с этим именем мог заранее занять
/// другой пользователь, и шелл говорил бы с ним
pub fn run_dir() -> PathBuf {
    // SAFETY: getuid без аргументов
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })))
}

/// запрос к хабу: команда и куда ответить
pub struct Req {
    pub cmd: Value,
    pub reply: Sender<Value>,
}

/// подписчик: сюда хаб кладёт строки состояния
pub type Watch = Sender<String>;

pub enum In {
    Req(Req),
    Watch(Watch),
}

fn same_user(s: &UnixStream) -> bool {
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt пишет не больше len байт в cred
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    // SAFETY: getuid без аргументов
    r == 0 && cred.uid == unsafe { libc::getuid() }
}

fn private_dir() -> bool {
    let dir = run_dir();
    dir.is_absolute()
        && dir.symlink_metadata().is_ok_and(|m| {
            m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0
        })
}

fn private_socket(p: &std::path::Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| {
        m.file_type().is_socket() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0
    })
}

/// Занять новый сокет; не трогать чужие файлы, ссылки или живые службы.
pub fn serve(tx: Sender<crate::hub::Ev>) -> Result<(), String> {
    let p = path();
    if !private_dir() {
        return Err("XDG_RUNTIME_DIR must be a private owned directory".into());
    }
    if p.symlink_metadata().is_ok() {
        if !private_socket(&p) {
            return Err("socket path is already occupied".into());
        }
        match UnixStream::connect(&p) {
            Ok(_) => return Err("already running".into()),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                std::fs::remove_file(&p).map_err(|e| e.to_string())?;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    let l = UnixListener::bind(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| e.to_string())?;
    std::thread::Builder::new()
        .name("ipc".into())
        .spawn(move || {
            for s in l.incoming().flatten() {
                if !same_user(&s) {
                    continue;
                }
                let tx = tx.clone();
                let _ = std::thread::Builder::new()
                    .name("ipc-client".into())
                    .spawn(move || client(s, tx));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// максимальная длина одной команды IPC (1 МБ)
const MAX_LINE: usize = 1 << 20;

fn read_line_capped(
    r: &mut BufReader<UnixStream>,
    buf: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    buf.clear();
    let n = r.take(MAX_LINE as u64 + 1).read_until(b'\n', buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_LINE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "line too long",
        ));
    }
    Ok(Some(String::from_utf8_lossy(buf).into_owned()))
}

fn client(s: UnixStream, tx: Sender<crate::hub::Ev>) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(mut w) = s.try_clone() else { return };
    let mut rd = BufReader::new(s);
    let mut raw = Vec::new();
    while let Ok(Some(line)) = read_line_capped(&mut rd, &mut raw) {
        let Ok(cmd) = serde_json::from_str::<Value>(&line) else {
            let _ = writeln!(w, "{}", json!({"ok": false, "error": "not JSON"}));
            continue;
        };
        if cmd["cmd"] == "watch" {
            let (wtx, wrx) = mpsc::channel::<String>();
            if tx.send(crate::hub::Ev::In(In::Watch(wtx))).is_err() {
                return;
            }
            for state in wrx {
                if writeln!(w, "{state}").is_err() {
                    return;
                }
            }
            return;
        }
        let (rtx, rrx) = mpsc::channel();
        if tx
            .send(crate::hub::Ev::In(In::Req(Req { cmd, reply: rtx })))
            .is_err()
        {
            return;
        }
        let answer = rrx
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|_| json!({"ok": false, "error": "no answer"}));
        if writeln!(w, "{answer}").is_err() {
            return;
        }
    }
}

/// одна команда службе и её ответ; служба не запущена — None
pub fn call(cmd: &Value) -> Option<Value> {
    let p = path();
    if !private_dir() || !private_socket(&p) {
        return None;
    }
    let mut s = UnixStream::connect(p).ok()?;
    if !same_user(&s) {
        return None;
    }
    let _ = s.set_read_timeout(Some(Duration::from_secs(35)));
    writeln!(s, "{cmd}").ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}
