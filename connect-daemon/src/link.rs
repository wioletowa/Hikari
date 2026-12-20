// Связь с одним устройством: своя нить владеет TLS-соединением, читает пакеты (строка = пакет) и пишет
// то, что хаб кладёт в очередь; разбудить её — байт в pipe. Файлы идут отдельными соединениями
// (send_file / recv_file): отправитель ждёт на порту 1739–1764, получатель подключается клиентом TLS.

use crate::proto::{self, Packet};
use crate::ssl::{Cert, Ctx, Tls};
use std::fs::File;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// что связь сообщает хабу
pub enum Up {
    Packet(Packet),
    Closed,
}

enum Out {
    Line(Vec<u8>),
    Close,
}

/// строка от несопряжённого устройства: ему положены только визитка и сопряжение (пара сотен байт), а
/// не 4 МБ на каждого из десятков соседей по сети
pub const MAX_STRANGER: usize = 64 << 10;

pub struct Link {
    tx: Sender<Out>,
    wake: OwnedFd,
    /// самая длинная строка, что нить связи примет; хаб поднимает её, когда устройство сопряжено
    max: Arc<AtomicUsize>,
}

impl Link {
    /// сопряжено (или нет): длинные пакеты — уведомления, списки плееров — только своим
    pub fn trust(&self, paired: bool) {
        self.max.store(
            if paired {
                proto::MAX_PACKET
            } else {
                MAX_STRANGER
            },
            Ordering::Relaxed,
        );
    }

    pub fn send(&self, p: &Packet) -> bool {
        let ok = self.tx.send(Out::Line(p.line())).is_ok();
        self.poke();
        ok
    }

    pub fn close(&self) {
        let _ = self.tx.send(Out::Close);
        self.poke();
    }

    fn poke(&self) {
        // SAFETY: один байт в свой pipe; полный pipe не страшен — нить и так проснётся
        unsafe { libc::write(self.wake.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
    }
}

/// завести нить связи; up — куда она шлёт пакеты и весть о закрытии
pub fn spawn(tls: Tls, paired: bool, up: impl Fn(Up) + Send + 'static) -> Option<Link> {
    let mut fds = [0; 2];
    // SAFETY: pipe2 в свой массив
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
        return None;
    }
    // SAFETY: оба конца только что созданы и принадлежат нам
    let (rd, wr) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let (tx, rx) = mpsc::channel();
    let max = Arc::new(AtomicUsize::new(if paired {
        proto::MAX_PACKET
    } else {
        MAX_STRANGER
    }));
    let lim = max.clone();
    std::thread::Builder::new()
        .name("link".into())
        .spawn(move || run(tls, rd, rx, lim, up))
        .ok()?;
    Some(Link { tx, wake: wr, max })
}

fn run(mut tls: Tls, wake: OwnedFd, rx: Receiver<Out>, max: Arc<AtomicUsize>, up: impl Fn(Up)) {
    let mut acc: Vec<u8> = Vec::new();
    let mut skip = false;
    let mut buf = vec![0u8; 64 * 1024];
    'outer: loop {
        let mut p = [
            libc::pollfd {
                fd: tls.fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        if !tls.pending() {
            // SAFETY: два pollfd на стеке, ждём без срока: работы нет — нить спит
            let r = unsafe { libc::poll(p.as_mut_ptr(), 2, -1) };
            if r < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
        } else {
            p[0].revents = libc::POLLIN;
        }
        if p[1].revents != 0 {
            let mut b = [0u8; 64];
            // SAFETY: вычерпать байты побудки
            while unsafe { libc::read(wake.as_raw_fd(), b.as_mut_ptr().cast(), b.len()) } > 0 {}
            while let Ok(o) = rx.try_recv() {
                match o {
                    Out::Line(l) => {
                        if tls.write_all(&l, Duration::from_secs(30)).is_err() {
                            break 'outer;
                        }
                    }
                    Out::Close => break 'outer,
                }
            }
        }
        if p[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
            loop {
                match tls.read(&mut buf) {
                    Ok(0) => break 'outer,
                    Ok(n) => {
                        for &c in &buf[..n] {
                            if c == b'\n' {
                                if !skip && !acc.is_empty() {
                                    if let Some(pk) = Packet::parse(&acc) {
                                        up(Up::Packet(pk));
                                    }
                                }
                                acc.clear();
                                skip = false;
                            } else if !skip {
                                acc.push(c);
                                // слишком длинный пакет пропускается до конца строки, связь живёт
                                if acc.len() > max.load(Ordering::Relaxed) {
                                    acc = Vec::new();
                                    skip = true;
                                }
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break 'outer,
                }
            }
        }
    }
    up(Up::Closed);
}

/// ход передачи для хаба
pub enum Progress {
    Bytes(u64),
    Done(PathBuf),
    Failed(String),
}

/// сколько ждать, пока другая сторона придёт за файлом
const ACCEPT_WAIT: Duration = Duration::from_secs(20);

/// занять порт для передачи и сказать, какой
pub fn payload_listener() -> Option<TcpListener> {
    (proto::PAYLOAD_MIN..=proto::PAYLOAD_MAX).find_map(|p| TcpListener::bind(("0.0.0.0", p)).ok())
}

/// отдать файл: дождаться подключения на listener, TLS-сервер, проверка сертификата, данные
pub fn send_file(
    ctx: &Ctx,
    listener: TcpListener,
    want: &Cert,
    path: &Path,
    cancel: &AtomicBool,
    step: &dyn Fn(Progress),
) -> Result<(), String> {
    let want_der = want.der();
    if want_der.is_empty() {
        return Err("missing peer certificate".into());
    }
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let until = Instant::now() + ACCEPT_WAIT;
    // ждём в poll (отмену проверяем раз в 250 мс); пришёл не тот (чужой с этой сети занял порт
    // первым) — ждём дальше своего до срока
    let mut tls = loop {
        if Instant::now() > until || cancel.load(Ordering::Relaxed) {
            return Err(if cancel.load(Ordering::Relaxed) {
                "cancelled".into()
            } else {
                "the device did not take the file".into()
            });
        }
        let mut p = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: один pollfd на стеке
        if unsafe { libc::poll(&mut p, 1, 250) } <= 0 {
            continue;
        }
        let s = match listener.accept() {
            Ok((s, a)) if crate::lan::private(&a.ip()) => s,
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(e.to_string()),
        };
        let left = until
            .saturating_duration_since(Instant::now())
            .max(Duration::from_secs(2))
            .min(Duration::from_secs(10));
        let Ok(t) = Tls::handshake(ctx, s, true, left) else {
            continue;
        };
        if t.peer().map(|c| c.der()) == Some(want_der.clone()) {
            break t;
        }
    };
    drop(listener);
    let mut buf = vec![0u8; 256 * 1024];
    let mut sent = 0u64;
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        tls.write_all(&buf[..n], Duration::from_secs(30))
            .map_err(|e| e.to_string())?;
        sent += n as u64;
        if last.elapsed() > Duration::from_millis(250) {
            step(Progress::Bytes(sent));
            last = Instant::now();
        }
    }
    step(Progress::Bytes(sent));
    Ok(())
}

/// забрать данные пакета: подключиться к addr:port клиентом TLS, проверить сертификат, писать в to
pub fn recv_into(
    ctx: &Ctx,
    addr: IpAddr,
    port: u16,
    want: &Cert,
    size: i64,
    to: &mut dyn Write,
    cancel: &AtomicBool,
    step: &dyn Fn(Progress),
) -> Result<u64, String> {
    // данные берутся только с портов передачи протокола: пакет не уведёт нас стучаться куда угодно
    if !(proto::PAYLOAD_MIN..=proto::PAYLOAD_MAX).contains(&port) {
        return Err(format!("port {port} is not a transfer port"));
    }
    let want_der = want.der();
    if want_der.is_empty() {
        return Err("missing peer certificate".into());
    }
    let s = TcpStream::connect_timeout(&SocketAddr::new(addr, port), Duration::from_secs(10))
        .map_err(|e| e.to_string())?;
    let mut tls = Tls::handshake(ctx, s, false, Duration::from_secs(10))?;
    if tls.peer().map(|c| c.der()) != Some(want_der) {
        return Err("another certificate sent the file".into());
    }
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    let mut last = Instant::now();
    let fd = tls.fd();
    while size < 0 || got < size as u64 {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let want_n = if size < 0 {
            buf.len()
        } else {
            buf.len().min((size as u64 - got) as usize)
        };
        match tls.read(&mut buf[..want_n]) {
            Ok(0) => break,
            Ok(n) => {
                to.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                got += n as u64;
                if last.elapsed() > Duration::from_millis(250) {
                    step(Progress::Bytes(got));
                    last = Instant::now();
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                let until = Instant::now() + Duration::from_secs(30);
                loop {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err("the transfer stalled".into());
                    }
                    let mut p = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    // SAFETY: один pollfd; 30 с без данных — передача умерла
                    let r = unsafe {
                        libc::poll(&mut p, 1, left.as_millis().min(30_000) as libc::c_int)
                    };
                    if r > 0 {
                        break;
                    }
                    if r < 0
                        && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                    {
                        continue;
                    }
                    return Err("the transfer stalled".into());
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    if size >= 0 && got < size as u64 {
        return Err(format!("cut short at {got} of {size} bytes"));
    }
    step(Progress::Bytes(got));
    Ok(got)
}

/// знак, что прячет настоящее имя: управляющий или смена направления текста («фото\u{202e}gpj.desktop»
/// на экране выглядит как «фотоpotksed.jpg»)
fn hidden(c: char) -> bool {
    c.is_control()
        || ('\u{200b}'..='\u{200f}').contains(&c)
        || ('\u{202a}'..='\u{202e}').contains(&c)
        || ('\u{2066}'..='\u{2069}').contains(&c)
        || c == '\u{feff}'
}

/// имя для присланного файла: без пути и опасного, свободное в папке (имя (2).ext)
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let base: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !hidden(*c))
        .collect();
    let base = base.trim().trim_start_matches('.').to_string();
    let base = if base.is_empty() {
        format!(
            "file-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        )
    } else {
        base
    };
    // NAME_MAX — 255 байт, а не знаков; запас на « (NNNN)» и «.part»
    let mut base = base;
    while base.len() > 200 {
        base.pop();
    }
    let p = dir.join(&base);
    let missing = |p: &Path| {
        std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    let vacant = |p: &Path| missing(p) && missing(&part(p));
    if vacant(&p) {
        return p;
    }
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (base.clone(), String::new()),
    };
    for n in 2..10_000 {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if vacant(&p) {
            return p;
        }
    }
    dir.join(format!("{stem} ({}){ext}", std::process::id()))
}

/// недокачанный файл лежит рядом под этим именем, пока не дойдёт целиком
pub fn part(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

pub type Cancel = Arc<AtomicBool>;

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        let d = hikari_px::paths::private_tmp("hikari-connect-names").unwrap();
        assert_eq!(super::free_name(&d, "../../etc/passwd"), d.join("passwd"));
        assert_eq!(super::free_name(&d, ".bashrc"), d.join("bashrc"));
        std::fs::write(d.join("a.txt"), "").unwrap();
        assert_eq!(super::free_name(&d, "a.txt"), d.join("a (2).txt"));
        assert!(super::free_name(&d, "").to_string_lossy().contains("file-"));
        assert_eq!(
            super::free_name(&d, "photo\u{202e}gpj.desktop"),
            d.join("photogpj.desktop")
        );
        assert_eq!(super::free_name(&d, "a\nb\r.txt"), d.join("ab.txt"));
        assert!(
            super::free_name(&d, &"я".repeat(300))
                .file_name()
                .unwrap()
                .len()
                <= 200
        ); // i18n-ok
        let _ = std::fs::remove_dir_all(&d);
    }
}
