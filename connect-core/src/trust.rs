//! Версионируемый снимок новых записей доверия. Путь и атомарную запись определяет
//! будущая служба; ядро никогда не читает данные старого Connect.
use crate::protocol::DeviceId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_PEERS: usize = 64;
const MAX_STORE: usize = 5 * 1024 * 1024;
const SCHEMA: u32 = 1;

#[derive(Clone, Eq, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "Vec<u8>", into = "Vec<u8>")]
pub struct Certificate(Vec<u8>);

impl TryFrom<Vec<u8>> for Certificate {
    type Error = &'static str;
    fn try_from(raw: Vec<u8>) -> Result<Self, Self::Error> {
        (1..=16_384)
            .contains(&raw.len())
            .then_some(Self(raw))
            .ok_or("invalid certificate length")
    }
}

impl From<Certificate> for Vec<u8> {
    fn from(value: Certificate) -> Self {
        value.0
    }
}

#[derive(Default)]
pub struct Trust(BTreeMap<DeviceId, Certificate>);

#[derive(Debug, Eq, PartialEq)]
pub enum TrustError {
    Invalid,
    Limit,
    ChangedKey,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: DeviceId,
    certificate: Certificate,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    peers: Vec<Entry>,
}

impl Trust {
    pub fn from_snapshot(bytes: &[u8]) -> Result<Self, TrustError> {
        if bytes.len() > MAX_STORE {
            return Err(TrustError::Limit);
        }
        let raw: Snapshot = serde_json::from_slice(bytes).map_err(|_| TrustError::Invalid)?;
        if raw.version != SCHEMA {
            return Err(TrustError::Invalid);
        }
        if raw.peers.len() > MAX_PEERS {
            return Err(TrustError::Limit);
        }
        let mut map = BTreeMap::new();
        for entry in raw.peers {
            if map.insert(entry.id, entry.certificate).is_some() {
                return Err(TrustError::Invalid);
            }
        }
        Ok(Self(map))
    }
    pub fn snapshot(&self) -> Result<Vec<u8>, TrustError> {
        let peers = self
            .0
            .iter()
            .map(|(id, c)| Entry {
                id: id.clone(),
                certificate: c.clone(),
            })
            .collect();
        let data = serde_json::to_vec(&Snapshot {
            version: SCHEMA,
            peers,
        })
        .map_err(|_| TrustError::Invalid)?;
        if data.len() > MAX_STORE {
            return Err(TrustError::Limit);
        }
        Ok(data)
    }
    pub fn contains(&self, id: &DeviceId) -> bool {
        self.0.contains_key(id)
    }
    pub fn matches(&self, id: &DeviceId, cert: &Certificate) -> bool {
        self.0.get(id) == Some(cert)
    }
    pub fn forget(&mut self, id: &DeviceId) -> bool {
        self.0.remove(id).is_some()
    }

    pub(crate) fn confirm(&mut self, id: &DeviceId, cert: &Certificate) -> Result<(), TrustError> {
        if let Some(old) = self.0.get(id) {
            return if old == cert {
                Ok(())
            } else {
                Err(TrustError::ChangedKey)
            };
        }
        if self.0.len() >= MAX_PEERS {
            return Err(TrustError::Limit);
        }
        self.0.insert(id.clone(), cert.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versioned_snapshot_refuses_duplicate_or_future_entry() {
        let id = DeviceId::parse("00000000000000000000000000000042").unwrap();
        let cert = Certificate::try_from(vec![1, 2, 3]).unwrap();
        let mut trust = Trust::default();
        trust.confirm(&id, &cert).unwrap();
        let data = trust.snapshot().unwrap();
        let raw: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(raw["version"], 1);
        assert!(Trust::from_snapshot(&data).unwrap().matches(&id, &cert));
        let bad = |version| {
            serde_json::to_vec(
                &serde_json::json!({"version":version,"peers":[raw["peers"][0],raw["peers"][0]]}),
            )
            .unwrap()
        };
        assert_eq!(
            Trust::from_snapshot(&bad(1)).err(),
            Some(TrustError::Invalid)
        );
        assert_eq!(
            Trust::from_snapshot(&bad(99)).err(),
            Some(TrustError::Invalid)
        );
    }
}
