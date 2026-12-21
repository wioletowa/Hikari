//! Пассивное обнаружение IPv4: только выбранный интерфейс, без анонсов и TCP.
use super::{
    Candidate, SelectedLan,
    adapter::{Binding, Datagram, DiscoverySession, ScopedDatagrams},
};
use nix::sys::socket::{
    self, AddressFamily, ControlMessageOwned, MsgFlags, SockFlag, SockType, SockaddrIn,
};
use nix::{
    cmsg_space,
    ifaddrs::getifaddrs,
    net::if_::{InterfaceFlags, if_nametoindex},
};
use std::ffi::OsString;
use std::io::{self, IoSliceMut};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::NonZeroU32;
use std::os::fd::{AsRawFd, OwnedFd};
use std::time::{Duration, Instant};

const PORT: u16 = 1716;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Ipv4Choice {
    pub name: String,
    pub local: Ipv4Addr,
    pub prefix: u8,
    pub interface: NonZeroU32,
}

pub fn ipv4_choices() -> io::Result<Vec<Ipv4Choice>> {
    let mut choices = Vec::new();
    for row in getifaddrs()? {
        if !row
            .flags
            .contains(InterfaceFlags::IFF_UP | InterfaceFlags::IFF_BROADCAST)
            || row
                .flags
                .intersects(InterfaceFlags::IFF_LOOPBACK | InterfaceFlags::IFF_POINTOPOINT)
        {
            continue;
        }
        let Some(local) = row
            .address
            .and_then(|a| a.as_sockaddr_in().map(SockaddrIn::ip))
        else {
            continue;
        };
        let Some(mask) = row
            .netmask
            .and_then(|a| a.as_sockaddr_in().map(SockaddrIn::ip))
            .map(u32::from)
        else {
            continue;
        };
        let prefix = mask.leading_ones() as u8;
        if !(1..=30).contains(&prefix) || mask != u32::MAX << (32 - prefix) {
            continue;
        }
        let Some(interface) = if_nametoindex(row.interface_name.as_str())
            .ok()
            .and_then(NonZeroU32::new)
        else {
            continue;
        };
        if SelectedLan::new(interface, local, prefix).is_none() {
            continue;
        }
        let choice = Ipv4Choice {
            name: row.interface_name,
            local,
            prefix,
            interface,
        };
        if !choices.contains(&choice) {
            choices.push(choice);
        }
    }
    choices.sort_by(|a, b| a.name.cmp(&b.name).then(a.local.cmp(&b.local)));
    Ok(choices)
}

struct Receiver {
    scope: Binding,
    sockets: [OwnedFd; 3],
    next: usize,
}

impl Receiver {
    fn open(choice: &Ipv4Choice, scope: Binding) -> io::Result<Self> {
        let open = |address: Ipv4Addr| -> io::Result<OwnedFd> {
            let fd = socket::socket(
                AddressFamily::Inet,
                SockType::Datagram,
                SockFlag::SOCK_NONBLOCK | SockFlag::SOCK_CLOEXEC,
                None,
            )?;
            let name = OsString::from(&choice.name);
            socket::setsockopt(&fd, socket::sockopt::BindToDevice, &name)?;
            if socket::getsockopt(&fd, socket::sockopt::BindToDevice)? != name {
                return Err(io::Error::other("selected LAN interface not bound"));
            }
            socket::setsockopt(&fd, socket::sockopt::Ipv4PacketInfo, &true)?;
            let addr = SockaddrIn::from(SocketAddrV4::new(address, PORT));
            socket::bind(fd.as_raw_fd(), &addr)?;
            Ok(fd)
        };
        Ok(Self {
            scope,
            sockets: [
                open(scope.local)?,
                open(*scope.broadcast.ip())?,
                open(Ipv4Addr::BROADCAST)?,
            ],
            next: 0,
        })
    }
}

impl ScopedDatagrams for Receiver {
    fn binding(&self) -> Binding {
        self.scope
    }

    fn announce(&mut self, _: SocketAddrV4, _: &[u8]) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "receive only"))
    }

    fn receive(&mut self, buf: &mut [u8]) -> io::Result<Datagram> {
        for _ in 0..self.sockets.len() {
            let fd = self.sockets[self.next].as_raw_fd();
            self.next = (self.next + 1) % self.sockets.len();
            let mut iov = [IoSliceMut::new(buf)];
            let mut cmsg = cmsg_space!(nix::libc::in_pktinfo);
            let m = match socket::recvmsg::<SockaddrIn>(
                fd,
                &mut iov,
                Some(&mut cmsg),
                MsgFlags::empty(),
            ) {
                Ok(m) => m,
                Err(nix::errno::Errno::EAGAIN) => continue,
                Err(e) => return Err(e.into()),
            };
            let mut info = None;
            if !m
                .flags
                .intersects(MsgFlags::MSG_TRUNC | MsgFlags::MSG_CTRUNC)
            {
                for msg in m.cmsgs()? {
                    if let ControlMessageOwned::Ipv4PacketInfo(p) = msg {
                        info = Some(p);
                    }
                }
            }
            if let (Some(info), Some(from)) = (info, m.address) {
                let interface = u32::try_from(info.ipi_ifindex)
                    .ok()
                    .and_then(NonZeroU32::new);
                let local = Ipv4Addr::from(info.ipi_spec_dst.s_addr.to_ne_bytes());
                let destination = Ipv4Addr::from(info.ipi_addr.s_addr.to_ne_bytes());
                if interface == Some(self.scope.interface) && local == self.scope.local {
                    return Ok(Datagram {
                        interface: self.scope.interface,
                        from: from.ip(),
                        destination,
                        len: m.bytes,
                        truncated: false,
                    });
                }
            }
            // Пакет с неподтверждёнными метаданными тоже занимает один шаг бюджета.
            return Ok(Datagram {
                interface: self.scope.interface,
                from: Ipv4Addr::UNSPECIFIED,
                destination: Ipv4Addr::UNSPECIFIED,
                len: 0,
                truncated: true,
            });
        }
        Err(io::ErrorKind::WouldBlock.into())
    }
}

/// Сокеты живут только в рамках явного сеанса, не более 60 секунд по tick.
pub struct PassiveDiscovery {
    choice: Ipv4Choice,
    next_check: Instant,
    session: DiscoverySession<Receiver>,
}

impl PassiveDiscovery {
    pub fn start(choice: Ipv4Choice, now: Instant) -> io::Result<Self> {
        if !ipv4_choices()?.contains(&choice) {
            return Err(io::Error::new(
                io::ErrorKind::AddrNotAvailable,
                "selected LAN is unavailable",
            ));
        }
        let scope = SelectedLan::new(choice.interface, choice.local, choice.prefix)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid selected LAN"))?;
        let expected = DiscoverySession::<Receiver>::expected_binding(&scope, PORT);
        let socket = Receiver::open(&choice, expected)?;
        let session = DiscoverySession::listen(scope, PORT, socket, now)
            .map_err(|_| io::Error::other("selected LAN changed"))?;
        Ok(Self {
            choice,
            session,
            next_check: now + Duration::from_secs(1),
        })
    }

    pub fn tick(&mut self, now: Instant) -> io::Result<()> {
        if self.session.is_active(now) && now >= self.next_check {
            self.next_check = now + Duration::from_secs(1);
            let check = ipv4_choices().and_then(|choices| {
                if choices.contains(&self.choice) {
                    Ok(())
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::AddrNotAvailable,
                        "selected LAN changed",
                    ))
                }
            });
            if check.is_err() {
                self.stop();
                return check;
            }
        }
        self.session.tick(now, 0).map(|_| ())
    }

    pub fn candidates(&self, now: Instant) -> impl Iterator<Item = &Candidate> {
        self.session.candidates(now)
    }
    pub fn is_active(&self, now: Instant) -> bool {
        self.session.is_active(now)
    }
    pub fn stop(&mut self) {
        self.session.stop();
    }
}
