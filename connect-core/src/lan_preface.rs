//! KDE Connect v8 clear TCP identity preface. These are routing hints only.
//! https://github.com/KDE/kdeconnect-kde/blob/master/core/backends/lan/lanlinkprovider.cpp
use crate::protocol::{DeviceId, Identity, VERSION};
use serde::{Deserialize, Serialize};

const MAX_CLEAR_FRAME: usize = 1024;
const IDENTITY_KIND: &str = "kdeconnect.identity";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TlsRole {
    Client,
    Server,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrefaceError {
    Malformed,
    TooLong,
    Version,
    NotForUs,
    SelfConnection,
}

/// Created after the clear preface is composed (dialer) or read (listener).
/// Not a verified peer, and cannot construct a pairing state or grant access.
#[derive(Debug)]
pub struct RouteHint {
    peer: DeviceId,
    tls: TlsRole,
}

impl RouteHint {
    pub fn claimed_peer(&self) -> &DeviceId {
        &self.peer
    }

    pub fn tls_role(&self) -> TlsRole {
        self.tls
    }

    /// Consistency check only. Also separately verify the certificate and
    /// its binding to this ID before presenting an authenticated peer.
    pub fn matches_protected_identity(&self, identity: &Identity) -> bool {
        identity.device_id() == &self.peer
    }
}

#[derive(Deserialize, Serialize)]
struct WireFrame {
    id: u64,
    #[serde(rename = "type")]
    kind: String,
    body: WireHint,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct WireHint {
    device_id: DeviceId,
    protocol_version: u32,
    target_device_id: Option<DeviceId>,
    target_protocol_version: Option<u32>,
}

/// TCP dialer sends one minimal clear identity and then assumes TLS server role.
pub fn outgoing(
    local: &DeviceId,
    target: &DeviceId,
    id: u64,
) -> Result<(Vec<u8>, RouteHint), PrefaceError> {
    if local == target {
        return Err(PrefaceError::SelfConnection);
    }
    let mut line = serde_json::to_vec(&WireFrame {
        id,
        kind: IDENTITY_KIND.into(),
        body: WireHint {
            device_id: local.clone(),
            protocol_version: VERSION,
            target_device_id: Some(target.clone()),
            target_protocol_version: Some(VERSION),
        },
    })
    .map_err(|_| PrefaceError::Malformed)?;
    line.push(b'\n');
    Ok((
        line,
        RouteHint {
            peer: target.clone(),
            tls: TlsRole::Server,
        },
    ))
}

/// TCP listener reads exactly one line then assumes TLS client role. The
/// returned byte count leaves subsequent bytes for the transport to consume.
/// Pending only if no newline and the input is still below the hard limit.
pub fn incoming(
    local: &DeviceId,
    bytes: &[u8],
) -> Result<Option<(usize, RouteHint)>, PrefaceError> {
    let edge = bytes.len().min(MAX_CLEAR_FRAME);
    let Some(end) = bytes[..edge].iter().position(|&b| b == b'\n') else {
        return if bytes.len() < MAX_CLEAR_FRAME {
            Ok(None)
        } else {
            Err(PrefaceError::TooLong)
        };
    };
    let frame: WireFrame =
        serde_json::from_slice(&bytes[..end]).map_err(|_| PrefaceError::Malformed)?;
    if frame.kind != IDENTITY_KIND {
        return Err(PrefaceError::Malformed);
    }
    let hint = frame.body;
    if hint.protocol_version != VERSION
        || hint.target_protocol_version.is_some_and(|v| v != VERSION)
    {
        return Err(PrefaceError::Version);
    }
    if hint.target_device_id.is_some_and(|id| &id != local) {
        return Err(PrefaceError::NotForUs);
    }
    if &hint.device_id == local {
        return Err(PrefaceError::SelfConnection);
    }
    Ok(Some((
        end + 1,
        RouteHint {
            peer: hint.device_id,
            tls: TlsRole::Client,
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::DeviceType;

    fn id(c: &str) -> DeviceId {
        DeviceId::parse(&c.repeat(32)).unwrap()
    }

    #[test]
    fn clear_frame_is_minimal_roles_are_reversed_and_boundaries_preserved() {
        let local = id("A");
        let remote = id("B");
        let (mut output, send) = outgoing(&local, &remote, 1).unwrap();
        let size = output.len();
        let wire: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(wire["body"].as_object().unwrap().len(), 4);
        assert!(incoming(&remote, &output[..size - 1]).unwrap().is_none());
        output.extend_from_slice(b"REMAINING");
        let (offset, recv) = incoming(&remote, &output).unwrap().unwrap();
        assert_eq!(offset, size);
        assert_eq!(&output[offset..], b"REMAINING");
        assert_eq!(send.tls_role(), TlsRole::Server);
        assert_eq!(recv.tls_role(), TlsRole::Client);
        assert_eq!(send.claimed_peer(), &remote);
        assert_eq!(recv.claimed_peer(), &local);
    }

    #[test]
    fn wrong_target_version_self_and_oversize_never_advance() {
        let a = id("A");
        let b = id("B");
        let c = id("C");
        let (frame, _) = outgoing(&a, &b, 1).unwrap();
        assert_eq!(incoming(&c, &frame).unwrap_err(), PrefaceError::NotForUs);
        let mut data: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        data["body"]["targetProtocolVersion"] = 7.into();
        let mut old = serde_json::to_vec(&data).unwrap();
        old.push(b'\n');
        assert_eq!(incoming(&b, &old).unwrap_err(), PrefaceError::Version);
        assert_eq!(
            outgoing(&a, &a, 1).unwrap_err(),
            PrefaceError::SelfConnection
        );
        assert_eq!(
            incoming(&b, &vec![b' '; MAX_CLEAR_FRAME]).unwrap_err(),
            PrefaceError::TooLong
        );
    }

    #[test]
    fn protected_identity_must_agree_with_the_routing_hint() {
        let a = id("A");
        let b = id("B");
        let frame = format!(
            "{{\"id\":1,\"type\":\"kdeconnect.identity\",\"body\":{{\"deviceId\":\"{}\",\"protocolVersion\":8}}}}\n",
            a.as_str()
        );
        let (_, route) = incoming(&b, frame.as_bytes()).unwrap().unwrap();
        assert!(route.matches_protected_identity(
            &Identity::new(a, "Synthetic", DeviceType::Phone, None).unwrap()
        ));
        assert!(!route.matches_protected_identity(
            &Identity::new(b, "Synthetic", DeviceType::Phone, None).unwrap()
        ));
    }
}
