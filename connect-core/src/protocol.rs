//! Форматы по публичному KDE Connect Protocol Reference, v8.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_PACKET: usize = 16 * 1024;
pub const VERSION: u32 = 8;
pub const LAN_PORTS: std::ops::RangeInclusive<u16> = 1714..=1764;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DeviceId(String);

impl DeviceId {
    pub fn parse(raw: &str) -> Option<Self> {
        (32..=38)
            .contains(&raw.len())
            .then_some(raw)
            .filter(|s| {
                s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
            .map(|s| Self(s.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for DeviceId {
    type Error = &'static str;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s).ok_or("invalid device ID")
    }
}

impl From<DeviceId> for String {
    fn from(id: DeviceId) -> Self {
        id.0
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    device_id: DeviceId,
    device_name: String,
    device_type: DeviceType,
    protocol_version: u32,
    incoming_capabilities: Vec<String>,
    outgoing_capabilities: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tcp_port: Option<u16>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceType {
    Desktop,
    Laptop,
    Phone,
    Tablet,
    Tv,
}

impl Identity {
    pub fn new(
        id: DeviceId,
        name: &str,
        device_type: DeviceType,
        port: Option<u16>,
    ) -> Result<Self, WireError> {
        if port.is_some_and(|p| !LAN_PORTS.contains(&p)) {
            return Err(WireError::InvalidPayload);
        }
        let name = clean_name(name).ok_or(WireError::InvalidPayload)?;
        Ok(Self {
            device_id: id,
            device_name: name,
            device_type,
            tcp_port: port,
            protocol_version: VERSION,
            incoming_capabilities: vec![],
            outgoing_capabilities: vec![],
        })
    }

    pub fn device_id(&self) -> &DeviceId {
        &self.device_id
    }
    pub fn device_name(&self) -> &str {
        &self.device_name
    }
    pub fn device_type(&self) -> DeviceType {
        self.device_type
    }
    pub fn tcp_port(&self) -> Option<u16> {
        self.tcp_port
    }
    pub fn supports_incoming(&self, kind: &str) -> bool {
        self.incoming_capabilities.iter().any(|s| s == kind)
    }
    pub fn supplies_outgoing(&self, kind: &str) -> bool {
        self.outgoing_capabilities.iter().any(|s| s == kind)
    }

    fn validate(mut self) -> Result<Self, WireError> {
        if self.protocol_version != VERSION {
            return Err(WireError::UnsupportedVersion);
        }
        if self.tcp_port.is_some_and(|p| !LAN_PORTS.contains(&p)) {
            return Err(WireError::InvalidPayload);
        }
        self.device_name = clean_name(&self.device_name).ok_or(WireError::InvalidPayload)?;
        for items in [&self.incoming_capabilities, &self.outgoing_capabilities] {
            if items.len() > 128 || items.iter().any(|p| !packet_kind(p)) {
                return Err(WireError::InvalidPayload);
            }
        }
        Ok(self)
    }
}

fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|&c| {
        !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
            && !"\"',;:.!?()[]<>".contains(c)
    }).take(32).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.into())
}

fn packet_kind(kind: &str) -> bool {
    kind.len() <= 96
        && kind.strip_prefix("kdeconnect.").is_some_and(|s| {
            s.split('.').all(|segment| {
                !segment.is_empty() && segment.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            })
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireError {
    TooLong,
    Malformed,
    InvalidPayload,
    UnsupportedVersion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Packet {
    Identity(Identity),
    Pair(Pair),
    Battery(Battery),
    Ignored,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Pair {
    pub pair: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Battery {
    pub charge: Option<u8>,
    pub charging: bool,
}

#[derive(Deserialize)]
struct Report {
    #[serde(rename = "type")]
    kind: String,
    body: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireBattery {
    current_charge: i16,
    is_charging: bool,
}

pub fn decode(frame: &[u8]) -> Result<Packet, WireError> {
    if frame.len() > MAX_PACKET {
        return Err(WireError::TooLong);
    }
    let frame = frame.strip_suffix(b"\n").unwrap_or(frame);
    if frame.contains(&b'\n') {
        return Err(WireError::Malformed);
    }
    let p: Report = serde_json::from_slice(frame).map_err(|_| WireError::Malformed)?;
    if !packet_kind(&p.kind) || !p.body.is_object() {
        return Err(WireError::InvalidPayload);
    }
    let invalid = |_| WireError::InvalidPayload;
    match p.kind.as_str() {
        "kdeconnect.identity" => Ok(Packet::Identity(
            serde_json::from_value::<Identity>(p.body)
                .map_err(invalid)?
                .validate()?,
        )),
        "kdeconnect.pair" => {
            let pair: Pair = serde_json::from_value(p.body).map_err(invalid)?;
            if pair.timestamp == Some(0) {
                return Err(WireError::InvalidPayload);
            }
            Ok(Packet::Pair(pair))
        }
        "kdeconnect.battery" => {
            let b: WireBattery = serde_json::from_value(p.body).map_err(invalid)?;
            let charge = match b.current_charge {
                -1 => None,
                0..=100 => Some(b.current_charge as u8),
                _ => return Err(WireError::InvalidPayload),
            };
            Ok(Packet::Battery(Battery {
                charge,
                charging: b.is_charging,
            }))
        }
        _ => Ok(Packet::Ignored),
    }
}

fn encode(kind: &'static str, id: u64, body: &impl Serialize) -> Result<Vec<u8>, WireError> {
    #[derive(Serialize)]
    struct Frame<'a, T> {
        id: u64,
        #[serde(rename = "type")]
        kind: &'static str,
        body: &'a T,
    }
    let mut bytes =
        serde_json::to_vec(&Frame { id, kind, body }).map_err(|_| WireError::Malformed)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_PACKET {
        return Err(WireError::TooLong);
    }
    Ok(bytes)
}

pub fn encode_identity(id: u64, body: &Identity) -> Result<Vec<u8>, WireError> {
    encode("kdeconnect.identity", id, body)
}
pub fn encode_pair(id: u64, body: &Pair) -> Result<Vec<u8>, WireError> {
    if body.timestamp == Some(0) {
        return Err(WireError::InvalidPayload);
    }
    encode("kdeconnect.pair", id, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_round_trip() {
        let id = DeviceId::parse("00000000000000000000000000000042").unwrap();
        let identity = Identity::new(id, "Тест", DeviceType::Desktop, Some(1716)).unwrap();
        let frame = encode_identity(42, &identity).unwrap();
        assert_eq!(frame.last(), Some(&b'\n'));
        assert_eq!(decode(&frame), Ok(Packet::Identity(identity)));
    }
    #[test]
    fn rejects_bad_lengths_and_shapes() {
        assert_eq!(decode(&vec![b'a'; MAX_PACKET + 1]), Err(WireError::TooLong));
        assert_eq!(decode(b"{}\n{}"), Err(WireError::Malformed));
        assert_eq!(
            decode(br#"{"type":"kdeconnect.pair","body":{"pair":1}}"#),
            Err(WireError::InvalidPayload)
        );
        assert!(DeviceId::parse("../../../keys").is_none());
    }
    #[test]
    fn battery_is_unknown_or_real_zero() {
        for (wire, expected) in [(-1, None), (0, Some(0)), (100, Some(100))] {
            let frame = format!(
                r#"{{"type":"kdeconnect.battery","body":{{"currentCharge":{wire},"isCharging":true}}}}"#
            );
            assert_eq!(
                decode(frame.as_bytes()),
                Ok(Packet::Battery(Battery {
                    charge: expected,
                    charging: true
                }))
            );
        }
        assert_eq!(
            decode(br#"{"type":"kdeconnect.runcommand","body":{}}"#),
            Ok(Packet::Ignored)
        );
    }
}
