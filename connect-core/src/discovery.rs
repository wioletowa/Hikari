//! Ограниченный кэш открытых объявлений KDE Connect. Не слушает сеть,
//! не запускает TCP и никогда не делает объявившееся устройство доверенным.
pub mod adapter;
#[cfg(all(target_os = "linux", feature = "linux-lan"))]
pub mod linux;

use crate::protocol::{DeviceId, Identity, Packet, WireError, decode};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};

const CAPACITY: usize = 64;
const TTL: Duration = Duration::from_secs(30);

/// Данные только явно выбранного пользователем интерфейса. Будущий
/// адаптер обязан брать ifindex приёма из ОС, а не из недоверенного пакета.
pub struct SelectedLan {
    interface: NonZeroU32,
    local: Ipv4Addr,
    network: u32,
    broadcast: u32,
}

impl SelectedLan {
    pub fn new(interface: NonZeroU32, local: Ipv4Addr, prefix: u8) -> Option<Self> {
        // Пока только обычная локальная IPv4-подсеть. Для /31 и /32
        // нет широковещательного адреса в смысле этого адаптера.
        if !(1..=30).contains(&prefix) || !local_only(local) {
            return None;
        }
        let mask: u32 = u32::MAX << (32 - prefix);
        let host = u32::from(local);
        let network = host & mask;
        let broadcast = network | !mask;
        (network < host && host < broadcast).then_some(Self {
            interface,
            local,
            network,
            broadcast,
        })
    }

    fn accepts(&self, receiving_interface: NonZeroU32, source: Ipv4Addr) -> bool {
        let n = u32::from(source);
        self.interface == receiving_interface
            && source != self.local
            && local_only(source)
            && self.network < n
            && n < self.broadcast
    }
}

fn local_only(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

#[derive(Clone, Debug)]
pub struct Candidate {
    identity: Identity,
    advertised: SocketAddrV4,
    last_seen: Instant,
}

impl Candidate {
    pub fn identity(&self) -> &Identity {
        &self.identity
    }
    /// Не подтверждён TLS. Нельзя показывать это состояние как «Сопряжено».
    pub fn advertised_addr(&self) -> SocketAddrV4 {
        self.advertised
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum DiscoveryError {
    OutsideSelectedLan,
    BadPacket(WireError),
    NoPort,
    DifferentAddress,
    QueueFull,
}

pub struct Discovery {
    scope: SelectedLan,
    local_id: Option<DeviceId>,
    rows: BTreeMap<DeviceId, Candidate>,
}

impl Discovery {
    pub fn new(scope: SelectedLan, local_id: DeviceId) -> Self {
        Self::with_local(scope, Some(local_id))
    }

    fn with_local(scope: SelectedLan, local_id: Option<DeviceId>) -> Self {
        Self {
            scope,
            local_id,
            rows: BTreeMap::new(),
        }
    }

    pub fn observe(
        &mut self,
        now: Instant,
        receiving_interface: NonZeroU32,
        source: Ipv4Addr,
        frame: &[u8],
    ) -> Result<bool, DiscoveryError> {
        if !self.scope.accepts(receiving_interface, source) {
            return Err(DiscoveryError::OutsideSelectedLan);
        }
        let Packet::Identity(identity) = decode(frame).map_err(DiscoveryError::BadPacket)? else {
            return Ok(false);
        };
        if Some(identity.device_id()) == self.local_id.as_ref() {
            return Ok(false);
        }
        let port = identity.tcp_port().ok_or(DiscoveryError::NoPort)?;
        let advertised = SocketAddrV4::new(source, port);
        self.expire(now);
        let id = identity.device_id().clone();
        if let Some(old) = self.rows.get_mut(&id) {
            if old.advertised != advertised {
                return Err(DiscoveryError::DifferentAddress);
            }
            let changed = old.identity != identity;
            old.identity = identity;
            old.last_seen = now;
            return Ok(changed);
        }
        if self.rows.len() >= CAPACITY {
            return Err(DiscoveryError::QueueFull);
        }
        self.rows.insert(
            id,
            Candidate {
                identity,
                advertised,
                last_seen: now,
            },
        );
        Ok(true)
    }

    pub fn expire(&mut self, now: Instant) {
        self.rows
            .retain(|_, row| now.saturating_duration_since(row.last_seen) < TTL);
    }
    pub fn candidates(&self, now: Instant) -> impl Iterator<Item = &Candidate> {
        self.rows
            .values()
            .filter(move |r| now.saturating_duration_since(r.last_seen) < TTL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{DeviceType, encode_identity};

    fn interface(i: u32) -> NonZeroU32 {
        NonZeroU32::new(i).unwrap()
    }
    fn ip(i: u8) -> Ipv4Addr {
        Ipv4Addr::new(192, 168, 11, i)
    }
    fn id(n: usize) -> DeviceId {
        DeviceId::parse(&format!("{n:032x}")).unwrap()
    }
    fn identity(n: usize, port: Option<u16>) -> Vec<u8> {
        encode_identity(
            0,
            &Identity::new(id(n), "Synthetic", DeviceType::Phone, port).unwrap(),
        )
        .unwrap()
    }
    fn discovery() -> Discovery {
        Discovery::new(SelectedLan::new(interface(2), ip(1), 24).unwrap(), id(0))
    }

    #[test]
    fn only_selected_interface_subnet_and_host() {
        let mut d = discovery();
        let now = Instant::now();
        let f = identity(1, Some(1716));
        for (i, address) in [
            (3, ip(2)),
            (2, ip(1)),
            (2, ip(255)),
            (2, ip(0)),
            (2, Ipv4Addr::new(192, 168, 12, 2)),
        ] {
            assert_eq!(
                d.observe(now, interface(i), address, &f),
                Err(DiscoveryError::OutsideSelectedLan)
            );
        }
        assert_eq!(
            d.observe(now, interface(2), ip(2), &identity(0, Some(1716))),
            Ok(false)
        );
        assert_eq!(
            d.observe(now, interface(2), ip(2), &identity(1, None)),
            Err(DiscoveryError::NoPort)
        );
        assert_eq!(d.observe(now, interface(2), ip(2), &f), Ok(true));
        assert_eq!(
            d.candidates(now).next().unwrap().advertised_addr(),
            SocketAddrV4::new(ip(2), 1716)
        );
    }

    #[test]
    fn ttl_bound_and_collision_do_not_retarget_live_candidate() {
        let mut d = discovery();
        let now = Instant::now();
        for n in 1..=CAPACITY {
            assert_eq!(
                d.observe(now, interface(2), ip(2), &identity(n, Some(1716))),
                Ok(true)
            );
        }
        let f = identity(1, Some(1716));
        assert_eq!(
            d.observe(now, interface(2), ip(3), &f),
            Err(DiscoveryError::DifferentAddress)
        );
        assert_eq!(
            d.observe(now, interface(2), ip(9), &identity(100, Some(1716))),
            Err(DiscoveryError::QueueFull)
        );
        assert_eq!(d.candidates(now + TTL).count(), 0);
        assert_eq!(d.observe(now + TTL, interface(2), ip(3), &f), Ok(true));
        assert_eq!(
            d.candidates(now + TTL)
                .next()
                .unwrap()
                .advertised_addr()
                .ip(),
            &ip(3)
        );
    }

    #[test]
    fn non_identity_never_becomes_a_candidate() {
        let mut d = discovery();
        assert_eq!(
            d.observe(
                Instant::now(),
                interface(2),
                ip(2),
                br#"{"type":"kdeconnect.pair","body":{"pair":true,"timestamp":1}}"#
            ),
            Ok(false)
        );
        assert_eq!(d.candidates(Instant::now()).count(), 0);
    }
}
