// Сеть: как устройства находят друг друга и договариваются. Каждый шлёт по UDP 1716 визитку с портом
// TCP; услышавший подключается по TCP, говорит первой строкой, кто он и кому, и становится сервером
// TLS (так задумано в KDE Connect), принявший — клиентом. После рукопожатия обе стороны обмениваются
// полной визиткой внутри TLS и сверяют её с сертификатом. Смена сети (netlink) — новая визитка в эфир.

use crate::hub::Ev;
use crate::proto::{self, Packet, Peer};
use crate::ssl::{Cert, Ctx, Tls};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// рукопожатий в полёте, входящих и исходящих порознь: кто открывает соединения и молчит (или сыплет
/// визитками с выдуманными id), займёт не больше SLOTS нитей, а связь с настоящим телефоном не встанет
const SLOTS: usize = 16;
static INCOMING: AtomicUsize = AtomicUsize::new(0);
static OUTGOING: AtomicUsize = AtomicUsize::new(0);

struct Slot(&'static AtomicUsize);

impl Slot {
    fn take(n: &'static AtomicUsize) -> Option<Slot> {
        if n.fetch_add(1, Ordering::SeqCst) >= SLOTS {
            n.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot(n))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// готовое соединение с проверенной визиткой
pub struct Conn {
    pub tls: Tls,
    pub peer: Peer,
    pub cert: Cert,
    pub addr: IpAddr,
}

/// кто мы для сети: меняется имя — меняется визитка
#[derive(Clone)]
pub struct Ident {
    pub id: String,
    pub name: String,
    pub kind: String,
}

impl Ident {
    fn me(&self) -> proto::Me<'_> {
        proto::Me {
            id: &self.id,
            name: &self.name,
            kind: &self.kind,
        }
    }
}

pub struct Lan {
    pub ctx: Arc<Ctx>,
    pub ident: Arc<Mutex<Ident>>,
    pub tcp_port: u16,
    udp: UdpSocket,
}

/// адрес из своей сети (дом, работа, Tailscale): с чужих телефон тоже не разговаривает
pub fn private(a: &IpAddr) -> bool {
    match a {
        IpAddr::V4(v) => {
            let o = v.octets();
            v.is_private()
                || v.is_link_local()
                || v.is_loopback()
                || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        IpAddr::V6(v) => {
            v.to_ipv4_mapped().is_some_and(|m| private(&IpAddr::V4(m)))
                || (v.segments()[0] & 0xfe00) == 0xfc00
                || (v.segments()[0] & 0xffc0) == 0xfe80
                || v.is_loopback()
        }
    }
}

fn plain(a: IpAddr) -> IpAddr {
    match a {
        IpAddr::V6(v) => v.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(a),
        _ => a,
    }
}

/// TCP keepalive как у KDE Connect: пропавший телефон замечается за ~minute, а не за часы
fn keepalive(s: &TcpStream) {
    let fd = s.as_raw_fd();
    let set = |level: libc::c_int, opt: libc::c_int, v: libc::c_int| {
        // SAFETY: setsockopt со своим int на стеке
        unsafe {
            libc::setsockopt(
                fd,
                level,
                opt,
                (&v as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
    };
    set(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, 30);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 10);
    set(libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 3);
    set(libc::IPPROTO_TCP, libc::TCP_USER_TIMEOUT, 60_000);
}

/// UDP-сокет на 1716 с SO_REUSEADDR: широковещание получат все, кто его так занял
fn bind_udp(port: u16) -> std::io::Result<UdpSocket> {
    // SAFETY: обычный сокет; при ошибке закрывается
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let one: libc::c_int = 1;
        let sz = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            (&one as *const libc::c_int).cast(),
            sz,
        );
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BROADCAST,
            (&one as *const libc::c_int).cast(),
            sz,
        );
        let mut sa: libc::sockaddr_in = std::mem::zeroed();
        sa.sin_family = libc::AF_INET as libc::sa_family_t;
        sa.sin_port = port.to_be();
        if libc::bind(
            fd,
            (&sa as *const libc::sockaddr_in).cast(),
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        ) != 0
        {
            let e = std::io::Error::last_os_error();
            libc::close(fd);
            return Err(e);
        }
        Ok(<UdpSocket as std::os::fd::FromRawFd>::from_raw_fd(fd))
    }
}

/// широковещательные адреса всех поднятых IPv4-интерфейсов (192.168.1.255 и т. п.)
fn broadcasts() -> Vec<Ipv4Addr> {
    let mut out = vec![];
    // SAFETY: getifaddrs отдаёт список, который освобождается freeifaddrs; читаем только его
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return out;
        }
        let mut p = list;
        while !p.is_null() {
            let i = &*p;
            let up = i.ifa_flags & (libc::IFF_UP as u32) != 0
                && i.ifa_flags & (libc::IFF_LOOPBACK as u32) == 0
                && i.ifa_flags & (libc::IFF_BROADCAST as u32) != 0;
            if up
                && !i.ifa_addr.is_null()
                && (*i.ifa_addr).sa_family as i32 == libc::AF_INET
                && !i.ifa_ifu.is_null()
            {
                let b = &*(i.ifa_ifu as *const libc::sockaddr_in);
                let a = Ipv4Addr::from(u32::from_be(b.sin_addr.s_addr));
                if !a.is_unspecified() && !out.contains(&a) {
                    out.push(a);
                }
            }
            p = i.ifa_next;
        }
        libc::freeifaddrs(list);
    }
    out
}

/// события сети для хаба
pub enum Net {
    /// чья-то визитка по UDP
    Seen {
        addr: IpAddr,
        id: String,
        port: u16,
        version: i64,
    },
    Linked(Box<Conn>),
    /// сменилась сеть: разослать визитку
    Changed,
}

impl Lan {
    /// занять порты и завести нити: UDP, приём TCP, слежение за сетью
    pub fn start(ctx: Arc<Ctx>, ident: Ident, tx: Sender<Ev>) -> Result<Lan, String> {
        let mut port = proto::TCP_MIN;
        let listener = loop {
            match TcpListener::bind(("0.0.0.0", port)) {
                Ok(l) => break l,
                Err(_) if port < proto::TCP_MAX => port += 1,
                Err(e) => {
                    return Err(format!(
                        "no free TCP port in {}..{}: {e}",
                        proto::TCP_MIN,
                        proto::TCP_MAX
                    ))
                }
            }
        };
        let udp = bind_udp(proto::UDP_PORT).map_err(|e| format!("UDP {}: {e}", proto::UDP_PORT))?;
        let ident = Arc::new(Mutex::new(ident));
        let lan = Lan {
            ctx: ctx.clone(),
            ident: ident.clone(),
            tcp_port: port,
            udp: udp.try_clone().map_err(|e| e.to_string())?,
        };
        {
            let (tx, my) = (tx.clone(), ident.clone());
            std::thread::Builder::new()
                .name("udp".into())
                .spawn(move || udp_loop(udp, my, tx))
                .map_err(|e| e.to_string())?;
        }
        {
            let (tx, ctx, my) = (tx.clone(), ctx, ident);
            std::thread::Builder::new()
                .name("tcp".into())
                .spawn(move || tcp_loop(listener, ctx, my, tx))
                .map_err(|e| e.to_string())?;
        }
        let _ = std::thread::Builder::new()
            .name("netlink".into())
            .spawn(move || netlink_loop(tx));
        Ok(lan)
    }

    pub fn set_name(&self, name: &str) {
        if let Ok(mut i) = self.ident.lock() {
            i.name = name.to_string();
        }
    }

    /// разослать визитку: во все свои сети и прямо на известные адреса (сопряжённым, которых не слышно)
    pub fn announce(&self, extra: &[IpAddr]) {
        let Ok(id) = self.ident.lock().map(|i| i.clone()) else {
            return;
        };
        let line = id.me().udp(self.tcp_port).line();
        let mut to: Vec<IpAddr> = broadcasts().into_iter().map(IpAddr::V4).collect();
        to.push(IpAddr::V4(Ipv4Addr::BROADCAST));
        to.extend(extra.iter().filter(|a| a.is_ipv4()).copied());
        // проверка двух служб на одной машине: только loopback, в настоящую сеть — ничего
        if loopback_test() {
            to.retain(|a| a.is_loopback());
        }
        for a in to {
            let _ = self.udp.send_to(&line, SocketAddr::new(a, proto::UDP_PORT));
        }
    }

    /// подключиться к услышанному устройству (в своей нити: TCP, своя визитка, TLS-сервер, обмен)
    pub fn connect(&self, addr: IpAddr, port: u16, target: String, version: i64, tx: Sender<Ev>) {
        let (ctx, ident) = (self.ctx.clone(), self.ident.clone());
        let Some(slot) = Slot::take(&OUTGOING) else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("connect".into())
            .spawn(move || {
                let _slot = slot;
                let Ok(id) = ident.lock().map(|i| i.clone()) else {
                    return;
                };
                match outgoing(&ctx, &id, addr, port, &target, version) {
                    Ok(c) => {
                        let _ = tx.send(Ev::Net(Net::Linked(Box::new(c))));
                    }
                    Err(e) => eprintln!("hikari-connect: {addr}:{port}: {e}"),
                }
            });
    }
}

/// HIKARI_CONNECT_LOOPBACK=1: две службы на одной машине говорят только через 127.0.0.1 (проверка)
fn loopback_test() -> bool {
    std::env::var_os("HIKARI_CONNECT_LOOPBACK").is_some()
}

fn udp_loop(udp: UdpSocket, ident: Arc<Mutex<Ident>>, tx: Sender<Ev>) {
    let mut buf = vec![0u8; 64 * 1024];
    let test = loopback_test();
    loop {
        let Ok((n, from)) = udp.recv_from(&mut buf) else {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        let addr = plain(from.ip());
        if addr.is_loopback() != test || !private(&addr) {
            continue;
        }
        let Some(p) = Packet::parse(&buf[..n]) else {
            continue;
        };
        let Some(peer) = Peer::from(&p) else { continue };
        if ident.lock().map(|i| i.id == peer.id).unwrap_or(true) {
            continue;
        }
        let port = p
            .int("tcpPort")
            .and_then(|v| u16::try_from(v).ok())
            .unwrap_or(0);
        if !(proto::TCP_MIN..=proto::TCP_MAX).contains(&port) || peer.version < proto::VERSION {
            continue;
        }
        if tx
            .send(Ev::Net(Net::Seen {
                addr,
                id: peer.id,
                port,
                version: peer.version,
            }))
            .is_err()
        {
            return;
        }
    }
}

fn tcp_loop(listener: TcpListener, ctx: Arc<Ctx>, ident: Arc<Mutex<Ident>>, tx: Sender<Ev>) {
    let mut last: HashMap<IpAddr, Instant> = HashMap::new();
    for s in listener.incoming() {
        let Ok(s) = s else { continue };
        let Some(addr) = s.peer_addr().ok().map(|a| plain(a.ip())) else {
            continue;
        };
        // не больше одного нового соединения в полсекунды с адреса, и только из своих сетей
        let now = Instant::now();
        last.retain(|_, t| now.duration_since(*t) < Duration::from_secs(5));
        if !private(&addr)
            || last
                .get(&addr)
                .is_some_and(|t| now.duration_since(*t) < Duration::from_millis(500))
            || last.len() > 255
        {
            continue;
        }
        last.insert(addr, now);
        let Some(slot) = Slot::take(&INCOMING) else {
            continue;
        };
        let (ctx, ident, tx) = (ctx.clone(), ident.clone(), tx.clone());
        let _ = std::thread::Builder::new()
            .name("accept".into())
            .spawn(move || {
                let _slot = slot;
                let Ok(id) = ident.lock().map(|i| i.clone()) else {
                    return;
                };
                match incoming(&ctx, &id, s, addr) {
                    Ok(c) => {
                        let _ = tx.send(Ev::Net(Net::Linked(Box::new(c))));
                    }
                    Err(e) => eprintln!("hikari-connect: from {addr}: {e}"),
                }
            });
    }
}

/// мы услышали его по UDP и стучимся: первой строкой — кто мы и кому, затем мы сервер TLS
fn outgoing(
    ctx: &Ctx,
    me: &Ident,
    addr: IpAddr,
    port: u16,
    target: &str,
    version: i64,
) -> Result<Conn, String> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::new(addr, port), Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    keepalive(&s);
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    s.write_all(&me.me().hello(target, version).line())
        .map_err(|e| e.to_string())?;
    let tls = Tls::handshake(ctx, s, true, Duration::from_secs(10))?;
    finish(tls, me, Some(target), version, addr)
}

/// он постучался к нам: читаем его первую строку, затем мы клиент TLS
fn incoming(ctx: &Ctx, me: &Ident, s: TcpStream, addr: IpAddr) -> Result<Conn, String> {
    keepalive(&s);
    let mut line = Vec::new();
    {
        // строка до \n не длиннее 8 КБ и за 5 секунд целиком (по байту в 4 с её не растянуть на часы);
        // BufReader не должен съесть начало TLS — читаем по байту
        let until = Instant::now() + Duration::from_secs(5);
        let mut r = BufReader::with_capacity(1, &s);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("hello timed out".into());
            }
            let _ = s.set_read_timeout(Some(left));
            let buf = r.fill_buf().map_err(|e| {
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) {
                    "hello timed out".into()
                } else {
                    e.to_string()
                }
            })?;
            let Some(&b) = buf.first() else {
                return Err("closed before hello".into());
            };
            r.consume(1);
            if b == b'\n' {
                break;
            }
            line.push(b);
            if line.len() > proto::MAX_IDENTITY {
                return Err("hello too long".into());
            }
        }
    }
    let p = Packet::parse(&line).ok_or("bad hello")?;
    let peer = Peer::from(&p).ok_or("bad identity")?;
    let target = p.str("targetDeviceId");
    if !target.is_empty() && target != me.id {
        return Err("hello for another device".into());
    }
    if p.int("targetProtocolVersion")
        .is_some_and(|v| v != proto::VERSION)
        || peer.version < proto::VERSION
    {
        return Err(format!("protocol {} is not supported", peer.version));
    }
    let _ = s.set_read_timeout(None);
    let tls = Tls::handshake(ctx, s, false, Duration::from_secs(10))?;
    finish(tls, me, Some(&peer.id), peer.version, addr)
}

/// после рукопожатия: своя визитка, его визитка, сверка с ожидаемым и с сертификатом
fn finish(
    mut tls: Tls,
    me: &Ident,
    want: Option<&str>,
    version: i64,
    addr: IpAddr,
) -> Result<Conn, String> {
    tls.write_all(&me.me().identity().line(), Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    let line = tls
        .read_line(proto::MAX_IDENTITY, Duration::from_secs(10))
        .map_err(|e| format!("identity: {e}"))?;
    let p = Packet::parse(&line).ok_or("bad identity")?;
    let peer = Peer::from(&p).ok_or("bad identity")?;
    if want.is_some_and(|w| w != peer.id) || peer.version != version || peer.name.is_empty() {
        return Err("identity does not match".into());
    }
    let cert = tls.peer().ok_or("no certificate")?;
    if cert.cn() != peer.id {
        return Err("certificate is not for this device".into());
    }
    Ok(Conn {
        tls,
        peer,
        cert,
        addr,
    })
}

/// netlink: адреса интерфейсов поменялись (Wi-Fi сменился, ноутбук проснулся) — без опроса
fn netlink_loop(tx: Sender<Ev>) {
    // SAFETY: сокет netlink только читается; буфер свой
    unsafe {
        let fd = libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC,
            libc::NETLINK_ROUTE,
        );
        if fd < 0 {
            return;
        }
        let mut sa: libc::sockaddr_nl = std::mem::zeroed();
        sa.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        sa.nl_groups = (libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_LINK) as u32;
        if libc::bind(
            fd,
            (&sa as *const libc::sockaddr_nl).cast(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        ) != 0
        {
            libc::close(fd);
            return;
        }
        let mut buf = [0u8; 8192];
        loop {
            let n = libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0);
            if n < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if tx.send(Ev::Net(Net::Changed)).is_err() {
                break;
            }
        }
        libc::close(fd);
    }
}
