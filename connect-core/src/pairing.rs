//! Автомат сопряжения для будущего защищённого транспорта, не LAN-слушатель.
#[cfg(any(feature = "provisioned-tls", test))]
use crate::protocol::Identity;
use crate::{
    protocol::{DeviceId, Pair},
    trust::{Certificate, Trust, TrustError},
};
use std::{
    num::NonZeroU64,
    time::{Duration, Instant},
};

pub const PAIR_WINDOW: Duration = Duration::from_secs(30);

/// Создаётся после подтверждения ключа безопасным транспортом и проверки
/// локальной связи ID с сертификатом. Открытое объявление не даёт доверия.
pub struct BoundPeer {
    id: DeviceId,
    certificate: Certificate,
    connection: NonZeroU64,
}

impl BoundPeer {
    #[cfg(any(feature = "provisioned-tls", test))]
    pub(crate) fn from_authenticated_transport(
        identity: &Identity,
        verified_id: &DeviceId,
        connection: NonZeroU64,
        cert: Certificate,
    ) -> Result<Self, PairError> {
        if identity.device_id() != verified_id {
            return Err(PairError::WrongIdentity);
        }
        Ok(Self {
            id: verified_id.clone(),
            certificate: cert,
            connection,
        })
    }

    pub fn device_id(&self) -> &DeviceId {
        &self.id
    }
    pub fn is_trusted(&self, trust: &Trust) -> bool {
        trust.matches(&self.id, &self.certificate)
    }
}

/// Не передавать на сеть, не переиспользовать после закрытия соединения.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RequestId {
    connection: NonZeroU64,
    turn: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    Incoming(RequestId),
    AwaitingRemote,
    Paired { send: Option<Pair> },
    Rejected,
    Unpaired,
    NoChange,
}

#[derive(Debug, Eq, PartialEq)]
pub enum PairError {
    WrongIdentity,
    NoRequest,
    Busy,
    Expired,
    VerificationRequired,
    ChangedKey,
    InvalidRequest,
    Trust(TrustError),
}

struct Pending {
    id: RequestId,
    until: Instant,
    remote_confirmed: bool,
    local_confirmed: bool,
    incoming: bool,
}

pub struct Pairing {
    peer: BoundPeer,
    pending: Option<Pending>,
    turn: u64,
}

impl Pairing {
    pub fn new(peer: BoundPeer, trust: &Trust) -> Result<Self, PairError> {
        if trust.contains(&peer.id) && !peer.is_trusted(trust) {
            return Err(PairError::ChangedKey);
        }
        Ok(Self {
            peer,
            pending: None,
            turn: 0,
        })
    }

    pub fn is_trusted(&self, trust: &Trust) -> bool {
        self.peer.is_trusted(trust)
    }

    pub fn expire(&mut self, now: Instant) {
        if self.pending.as_ref().is_some_and(|p| now >= p.until) {
            self.pending = None;
        }
    }

    fn start(&mut self, now: Instant, incoming: bool) -> Result<RequestId, PairError> {
        if self.pending.is_some() {
            return Err(PairError::Busy);
        }
        self.turn = self.turn.checked_add(1).ok_or(PairError::Busy)?;
        let id = RequestId {
            connection: self.peer.connection,
            turn: self.turn,
        };
        self.pending = Some(Pending {
            id,
            until: now + PAIR_WINDOW,
            remote_confirmed: incoming,
            local_confirmed: false,
            incoming,
        });
        Ok(id)
    }

    pub fn request(
        &mut self,
        now: Instant,
        timestamp: u64,
        trust: &Trust,
    ) -> Result<(RequestId, Pair), PairError> {
        self.expire(now);
        if timestamp == 0 || trust.contains(&self.peer.id) {
            return Err(PairError::InvalidRequest);
        }
        Ok((
            self.start(now, false)?,
            Pair {
                pair: true,
                timestamp: Some(timestamp),
            },
        ))
    }

    /// Обрабатывает ответ только на том TLS-соединении, что открыло запрос.
    pub fn receive(
        &mut self,
        now: Instant,
        data: Pair,
        trust: &mut Trust,
    ) -> Result<Change, PairError> {
        self.expire(now);
        if !data.pair {
            if self.peer.is_trusted(trust) {
                trust.forget(&self.peer.id);
                self.pending = None;
                return Ok(Change::Unpaired);
            }
            return Ok(if self.pending.take().is_some() {
                Change::Rejected
            } else {
                Change::NoChange
            });
        }
        if trust.contains(&self.peer.id) {
            return Ok(Change::NoChange);
        }
        if let Some(p) = self.pending.as_mut() {
            // Запрос с меткой времени не считается подтверждением нашей пары.
            if p.incoming || data.timestamp.is_some() {
                return Ok(Change::NoChange);
            }
            p.remote_confirmed = true;
            return self.finish(trust);
        }
        match data.timestamp {
            Some(1..) => Ok(Change::Incoming(self.start(now, true)?)),
            _ => Ok(Change::NoChange), // запоздалый либо незапрошенный ответ
        }
    }

    pub fn confirm(
        &mut self,
        now: Instant,
        id: RequestId,
        code_matched: bool,
        trust: &mut Trust,
    ) -> Result<Change, PairError> {
        self.check_id(now, id)?;
        if !code_matched {
            return Err(PairError::VerificationRequired);
        }
        self.pending.as_mut().unwrap().local_confirmed = true;
        self.finish(trust)
    }

    pub fn reject(&mut self, now: Instant, id: RequestId) -> Result<Pair, PairError> {
        self.check_id(now, id)?;
        self.pending = None;
        Ok(Pair {
            pair: false,
            timestamp: None,
        })
    }

    fn check_id(&mut self, now: Instant, id: RequestId) -> Result<(), PairError> {
        if !self.pending.as_ref().is_some_and(|p| p.id == id) {
            return Err(PairError::NoRequest);
        }
        if self.pending.as_ref().is_some_and(|p| now >= p.until) {
            self.pending = None;
            return Err(PairError::Expired);
        }
        Ok(())
    }

    fn finish(&mut self, trust: &mut Trust) -> Result<Change, PairError> {
        let Some(p) = self.pending.as_ref() else {
            return Err(PairError::NoRequest);
        };
        if !p.local_confirmed || !p.remote_confirmed {
            return Ok(Change::AwaitingRemote);
        }
        trust
            .confirm(&self.peer.id, &self.peer.certificate)
            .map_err(PairError::Trust)?;
        let send = p.incoming.then_some(Pair {
            pair: true,
            timestamp: None,
        });
        self.pending = None;
        Ok(Change::Paired { send })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::DeviceType;

    fn peer(seed: u8, connection: u64) -> BoundPeer {
        let id = DeviceId::parse("00000000000000000000000000000042").unwrap();
        let device = Identity::new(id.clone(), "Test", DeviceType::Phone, Some(1716)).unwrap();
        BoundPeer::from_authenticated_transport(
            &device,
            &id,
            NonZeroU64::new(connection).unwrap(),
            Certificate::try_from(vec![seed]).unwrap(),
        )
        .unwrap()
    }
    fn incoming() -> Pair {
        Pair {
            pair: true,
            timestamp: Some(111),
        }
    }

    #[test]
    fn incoming_requires_explicit_confirmation_and_exact_live_request() {
        let mut trust = Trust::default();
        let now = Instant::now();
        let mut p = Pairing::new(peer(1, 10), &trust).unwrap();
        let Change::Incoming(id) = p.receive(now, incoming(), &mut trust).unwrap() else {
            panic!()
        };
        assert!(!p.is_trusted(&trust));
        assert_eq!(
            p.confirm(now, id, false, &mut trust),
            Err(PairError::VerificationRequired)
        );
        assert_eq!(
            p.confirm(now + PAIR_WINDOW, id, true, &mut trust),
            Err(PairError::Expired)
        );
        let Change::Incoming(new) = p
            .receive(now + PAIR_WINDOW, incoming(), &mut trust)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            p.confirm(now + PAIR_WINDOW, id, true, &mut trust),
            Err(PairError::NoRequest)
        );
        assert!(matches!(
            p.confirm(now + PAIR_WINDOW, new, true, &mut trust),
            Ok(Change::Paired { send: Some(_) })
        ));
        assert!(p.is_trusted(&trust));
        assert_eq!(
            Pairing::new(peer(2, 11), &trust).err(),
            Some(PairError::ChangedKey)
        );
    }

    #[test]
    fn outgoing_waits_for_both_sides_and_honors_unpair() {
        let mut trust = Trust::default();
        let now = Instant::now();
        let mut p = Pairing::new(peer(1, 10), &trust).unwrap();
        let (id, req) = p.request(now, 1, &trust).unwrap();
        assert!(req.timestamp.is_some());
        assert_eq!(p.receive(now, incoming(), &mut trust), Ok(Change::NoChange));
        assert_eq!(
            p.receive(
                now,
                Pair {
                    pair: true,
                    timestamp: None
                },
                &mut trust
            ),
            Ok(Change::AwaitingRemote)
        );
        assert!(!p.is_trusted(&trust));
        assert_eq!(
            p.confirm(now, id, true, &mut trust),
            Ok(Change::Paired { send: None })
        );
        assert!(
            Pairing::new(peer(1, 11), &trust)
                .unwrap()
                .is_trusted(&trust)
        );
        assert_eq!(
            p.receive(
                now,
                Pair {
                    pair: false,
                    timestamp: None
                },
                &mut trust
            ),
            Ok(Change::Unpaired)
        );
        assert!(!p.is_trusted(&trust));
    }
}
