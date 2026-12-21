//! Экспериментальная граница UDP-обнаружения. Здесь нет системного
//! открывателя сокетов: пока проверяется только поведение на имитации.

use super::{Candidate, Discovery, SelectedLan};
use crate::protocol::{Identity, LAN_PORTS, MAX_PACKET, WireError, encode_identity};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

const RECEIVE_BUDGET: usize = 8;
const ANNOUNCE_EVERY: Duration = Duration::from_secs(5);
const SESSION_FOR: Duration = Duration::from_secs(60);

/// Область будущего сокета: выбранный интерфейс, его явный локальный
/// адрес и направленный широковещательный адрес IPv4-подсети.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Binding {
    pub interface: NonZeroU32,
    pub local: Ipv4Addr,
    pub broadcast: SocketAddrV4,
}

/// Эти метаданные берутся из ОС при приёме, а не из JSON.
pub struct Datagram {
    pub interface: NonZeroU32,
    pub from: Ipv4Addr,
    pub destination: Ipv4Addr,
    pub len: usize,
    pub truncated: bool,
}

/// Только неблокирующие операции. Владелец реализации освобождает
/// ресурсы при Drop. Производственная реализация должна ограничить
/// интерфейс до привязки и независимо подтвердить входные метаданные.
pub trait ScopedDatagrams {
    fn binding(&self) -> Binding;
    fn receive(&mut self, buf: &mut [u8]) -> io::Result<Datagram>;
    fn announce(&mut self, destination: SocketAddrV4, frame: &[u8]) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartError {
    WrongScope,
    InvalidBroadcastPort,
    NoLocalListenerPort,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub new_or_changed: usize,
    pub announcement_sent: bool,
}

/// Активная сессия только после явного создания, не запускает TCP.
/// Не обращается к хранилищу доверия и не хранит данные сопряжения.
pub struct DiscoverySession<Socket> {
    socket: Option<Socket>,
    expected: Binding,
    discovery: Discovery,
    outgoing: Option<Identity>,
    next_announce: Instant,
    end: Instant,
    buffer: Box<[u8]>,
}

impl<Socket: ScopedDatagrams> DiscoverySession<Socket> {
    /// Широковещательный порт выбирается один раз для совместимого
    /// протокола; по портам и адресам перебора нет. В режиме слушателя
    /// наружу не отправляется ничего. Анонс допустим только с реальным
    /// портом локального TLS-входа, предоставленным будущим владельцем
    /// жизненного цикла. Прототип проверяет режим анонса на имитации.
    pub fn start(
        scope: SelectedLan,
        broadcast_port: u16,
        local: Identity,
        announce: bool,
        socket: Socket,
        now: Instant,
    ) -> Result<Self, StartError> {
        if !LAN_PORTS.contains(&broadcast_port) {
            return Err(StartError::InvalidBroadcastPort);
        }
        let expected = Self::expected_binding(&scope, broadcast_port);
        if socket.binding() != expected {
            return Err(StartError::WrongScope);
        }
        if announce && local.tcp_port().is_none() {
            return Err(StartError::NoLocalListenerPort);
        }
        Ok(Self {
            socket: Some(socket),
            expected,
            discovery: Discovery::new(scope, local.device_id().clone()),
            outgoing: announce.then_some(local),
            next_announce: now,
            end: now + SESSION_FOR,
            buffer: vec![0; MAX_PACKET + 1].into_boxed_slice(),
        })
    }

    #[cfg(all(target_os = "linux", feature = "linux-lan"))]
    pub(super) fn listen(
        scope: SelectedLan,
        port: u16,
        socket: Socket,
        now: Instant,
    ) -> Result<Self, StartError> {
        if !LAN_PORTS.contains(&port) {
            return Err(StartError::InvalidBroadcastPort);
        }
        let expected = Self::expected_binding(&scope, port);
        if socket.binding() != expected {
            return Err(StartError::WrongScope);
        }
        Ok(Self {
            socket: Some(socket),
            expected,
            discovery: Discovery::with_local(scope, None),
            outgoing: None,
            next_announce: now,
            end: now + SESSION_FOR,
            buffer: vec![0; MAX_PACKET + 1].into_boxed_slice(),
        })
    }

    pub fn expected_binding(scope: &SelectedLan, port: u16) -> Binding {
        Binding {
            interface: scope.interface,
            local: scope.local,
            broadcast: SocketAddrV4::new(Ipv4Addr::from(scope.broadcast), port),
        }
    }

    pub fn is_active(&self, now: Instant) -> bool {
        self.socket.is_some() && now < self.end
    }

    pub fn stop(&mut self) {
        self.socket.take();
        self.discovery.rows.clear();
        self.outgoing = None;
    }

    /// На шаг — ограниченное число датаграмм и не более одного анонса.
    /// При пропуске срока анонсы не догоняются серией.
    pub fn tick(&mut self, now: Instant, packet_id: u64) -> io::Result<Progress> {
        if !self.is_active(now) {
            self.stop();
            return Ok(Progress::default());
        }
        let result = self.tick_active(now, packet_id);
        if result.is_err() {
            self.stop();
        }
        result
    }

    fn tick_active(&mut self, now: Instant, packet_id: u64) -> io::Result<Progress> {
        let socket = self.socket.as_mut().expect("active session");
        if socket.binding() != self.expected {
            return Err(io::Error::other("selected LAN changed"));
        }
        self.discovery.expire(now);
        let mut progress = Progress::default();
        for _ in 0..RECEIVE_BUDGET {
            let item = match socket.receive(&mut self.buffer) {
                Ok(item) => item,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            };
            if item.interface != self.expected.interface
                || (item.destination != self.expected.local
                    && item.destination != *self.expected.broadcast.ip()
                    && item.destination != Ipv4Addr::BROADCAST)
                || item.truncated
                || item.len > MAX_PACKET
            {
                continue;
            }
            if self
                .discovery
                .observe(now, item.interface, item.from, &self.buffer[..item.len])
                == Ok(true)
            {
                progress.new_or_changed += 1;
            }
        }
        if let Some(identity) = &self.outgoing
            && now >= self.next_announce
        {
            self.next_announce = now + ANNOUNCE_EVERY;
            let frame = encode_identity(packet_id, identity).map_err(wire_error)?;
            match socket.announce(self.expected.broadcast, &frame) {
                Ok(()) => progress.announcement_sent = true,
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(err) => return Err(err),
            }
        }
        Ok(progress)
    }

    pub fn candidates(&self, now: Instant) -> impl Iterator<Item = &Candidate> {
        self.discovery
            .candidates(now)
            .filter(move |_| self.is_active(now))
    }
}

fn wire_error(error: WireError) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("invalid local identity: {error:?}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{DeviceId, DeviceType, Packet, decode};
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    fn ip(n: u8) -> Ipv4Addr {
        Ipv4Addr::new(192, 168, 11, n)
    }

    fn local_scope() -> SelectedLan {
        SelectedLan::new(NonZeroU32::new(4).unwrap(), ip(1), 24).unwrap()
    }

    fn identity(id: u32, port: Option<u16>) -> Identity {
        Identity::new(
            DeviceId::parse(&format!("{id:032x}")).unwrap(),
            "Synthetic",
            DeviceType::Desktop,
            port,
        )
        .unwrap()
    }

    type Sent = Rc<RefCell<Vec<(SocketAddrV4, Vec<u8>)>>>;

    struct Fake {
        binding: Rc<Cell<Binding>>,
        incoming: VecDeque<(Datagram, Vec<u8>)>,
        sent: Sent,
        dropped: Rc<Cell<bool>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                binding: Rc::new(Cell::new(DiscoverySession::<Self>::expected_binding(
                    &local_scope(),
                    1716,
                ))),
                incoming: VecDeque::new(),
                sent: Rc::default(),
                dropped: Rc::default(),
            }
        }

        fn push(
            &mut self,
            id: u32,
            interface: u32,
            from: Ipv4Addr,
            dest: Ipv4Addr,
            truncated: bool,
        ) {
            let frame = encode_identity(0, &identity(id, Some(1716))).unwrap();
            self.incoming.push_back((
                Datagram {
                    interface: NonZeroU32::new(interface).unwrap(),
                    from,
                    destination: dest,
                    len: frame.len(),
                    truncated,
                },
                frame,
            ));
        }
    }

    impl ScopedDatagrams for Fake {
        fn binding(&self) -> Binding {
            self.binding.get()
        }

        fn receive(&mut self, buf: &mut [u8]) -> io::Result<Datagram> {
            let (item, bytes) = self.incoming.pop_front().ok_or(io::ErrorKind::WouldBlock)?;
            buf[..bytes.len()].copy_from_slice(&bytes);
            Ok(item)
        }

        fn announce(&mut self, destination: SocketAddrV4, frame: &[u8]) -> io::Result<()> {
            self.sent.borrow_mut().push((destination, frame.to_vec()));
            Ok(())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.dropped.set(true);
        }
    }

    #[test]
    fn exact_scope_and_listener_are_required_before_announcing() {
        let now = Instant::now();
        let f = Fake::new();
        let mut wrong = f.binding.get();
        wrong.local = ip(2);
        f.binding.set(wrong);
        assert!(matches!(
            DiscoverySession::start(local_scope(), 1716, identity(1, Some(1716)), true, f, now),
            Err(StartError::WrongScope)
        ));
        assert!(matches!(
            DiscoverySession::start(
                local_scope(),
                1716,
                identity(1, None),
                true,
                Fake::new(),
                now
            ),
            Err(StartError::NoLocalListenerPort)
        ));
        assert!(matches!(
            DiscoverySession::start(
                local_scope(),
                8080,
                identity(1, None),
                false,
                Fake::new(),
                now
            ),
            Err(StartError::InvalidBroadcastPort)
        ));
    }

    #[test]
    fn receive_budget_and_metadata_restrict_read_only_candidates() {
        let now = Instant::now();
        let mut f = Fake::new();
        let sent = f.sent.clone();
        f.push(10, 4, ip(2), ip(1), true);
        f.push(11, 4, ip(2), ip(9), false);
        f.push(12, 3, ip(2), ip(255), false);
        f.push(13, 4, Ipv4Addr::new(192, 168, 12, 2), ip(255), false);
        f.push(1, 4, ip(2), ip(255), false);
        for id in 2..10 {
            f.push(id, 4, ip(2), ip(255), false);
        }
        let mut session =
            DiscoverySession::start(local_scope(), 1716, identity(1, None), false, f, now).unwrap();
        assert_eq!(session.tick(now, 0).unwrap().new_or_changed, 3);
        assert_eq!(session.tick(now, 0).unwrap().new_or_changed, 5);
        assert_eq!(session.candidates(now).count(), 8);
        assert!(sent.borrow().is_empty());
    }

    #[test]
    fn announcement_limited_to_explicit_port_and_subnet_never_catches_up() {
        let now = Instant::now();
        let f = Fake::new();
        let sent = f.sent.clone();
        let dropped = f.dropped.clone();
        let own = identity(1, Some(1716));
        let mut session =
            DiscoverySession::start(local_scope(), 1716, own.clone(), true, f, now).unwrap();
        assert!(session.tick(now, 7).unwrap().announcement_sent);
        assert!(
            !session
                .tick(now + Duration::from_secs(4), 8)
                .unwrap()
                .announcement_sent
        );
        assert!(
            session
                .tick(now + Duration::from_secs(20), 9)
                .unwrap()
                .announcement_sent
        );
        assert!(
            !session
                .tick(now + Duration::from_secs(20), 10)
                .unwrap()
                .announcement_sent
        );
        let sent = sent.borrow();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0, SocketAddrV4::new(ip(255), 1716));
        assert_eq!(decode(&sent[0].1), Ok(Packet::Identity(own)));
        assert_eq!(
            session.tick(now + SESSION_FOR, 11).unwrap(),
            Progress::default()
        );
        assert!(!session.is_active(now + SESSION_FOR));
        assert!(dropped.get());
    }

    #[test]
    fn interface_change_closes_and_erases_candidates() {
        let now = Instant::now();
        let mut f = Fake::new();
        f.push(2, 4, ip(3), ip(255), false);
        let binding = f.binding.clone();
        let dropped = f.dropped.clone();
        let mut session =
            DiscoverySession::start(local_scope(), 1716, identity(1, None), false, f, now).unwrap();
        session.tick(now, 0).unwrap();
        assert_eq!(session.candidates(now).count(), 1);
        let mut changed = binding.get();
        changed.interface = NonZeroU32::new(5).unwrap();
        binding.set(changed);
        assert!(session.tick(now, 0).is_err());
        assert!(dropped.get());
        assert_eq!(session.candidates(now).count(), 0);
    }
}
