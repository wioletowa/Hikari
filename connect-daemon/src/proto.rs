// Пакеты протокола KDE Connect (версия 8): одна строка JSON на пакет, {id, type, body} и у пакетов с
// данными payloadSize + payloadTransferInfo {port}. Здесь же — что умеет эта сторона (capabilities).

use serde_json::{json, Map, Value};

pub const VERSION: i64 = 8;
pub const UDP_PORT: u16 = 1716;
pub const TCP_MIN: u16 = 1716;
pub const TCP_MAX: u16 = 1764;
pub const PAYLOAD_MIN: u16 = 1739;
pub const PAYLOAD_MAX: u16 = 1764;
/// пакет identity до TLS не длиннее этого
pub const MAX_IDENTITY: usize = 8192;
/// обычный пакет (уведомление с длинным текстом, список плееров)
pub const MAX_PACKET: usize = 4 << 20;

pub const IDENTITY: &str = "kdeconnect.identity";
pub const PAIR: &str = "kdeconnect.pair";

/// пакеты, которые эта сторона принимает
pub const INCOMING: &[&str] = &[
    "kdeconnect.battery",
    "kdeconnect.clipboard",
    "kdeconnect.clipboard.connect",
    "kdeconnect.connectivity_report",
    "kdeconnect.findmyphone.request",
    "kdeconnect.mpris",
    "kdeconnect.mpris.request",
    "kdeconnect.notification",
    "kdeconnect.ping",
    "kdeconnect.sftp",
    "kdeconnect.share.request",
    "kdeconnect.share.request.update",
    "kdeconnect.systemvolume.request",
    "kdeconnect.telephony",
];

/// пакеты, которые она шлёт
pub const OUTGOING: &[&str] = &[
    "kdeconnect.battery",
    "kdeconnect.clipboard",
    "kdeconnect.clipboard.connect",
    "kdeconnect.findmyphone.request",
    "kdeconnect.mpris",
    "kdeconnect.mpris.request",
    "kdeconnect.notification.action",
    "kdeconnect.notification.reply",
    "kdeconnect.notification.request",
    "kdeconnect.ping",
    "kdeconnect.sftp.request",
    "kdeconnect.share.request",
    "kdeconnect.systemvolume",
    "kdeconnect.telephony.request_mute",
];

#[derive(Clone, Debug, Default)]
pub struct Packet {
    pub kind: String,
    pub body: Map<String, Value>,
    /// размер данных, что идут следом отдельным соединением (-1 — неизвестен)
    pub size: Option<i64>,
    /// порт, на котором отправитель ждёт соединения за данными
    pub port: Option<u16>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Packet {
    pub fn new(kind: &str, body: Value) -> Packet {
        Packet {
            kind: kind.into(),
            body: body.as_object().cloned().unwrap_or_default(),
            size: None,
            port: None,
        }
    }

    /// строка для провода, с \n на конце
    pub fn line(&self) -> Vec<u8> {
        let mut o = json!({"id": now_ms(), "type": self.kind, "body": self.body});
        if let Some(s) = self.size {
            o["payloadSize"] = json!(s);
            o["payloadTransferInfo"] = json!({"port": self.port.unwrap_or(0)});
        }
        let mut v = serde_json::to_vec(&o).unwrap_or_default();
        v.push(b'\n');
        v
    }

    /// разбор строки; чужие реализации пишут числа и строками — терпимо к обоим
    pub fn parse(b: &[u8]) -> Option<Packet> {
        let v: Value = serde_json::from_slice(b).ok()?;
        let kind = v.get("type")?.as_str()?.to_string();
        if kind.is_empty() {
            return None;
        }
        let body = v
            .get("body")
            .and_then(|b| b.as_object())
            .cloned()
            .unwrap_or_default();
        let size = v.get("payloadSize").and_then(int);
        let port = v
            .get("payloadTransferInfo")
            .and_then(|t| t.get("port"))
            .and_then(int)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0);
        Some(Packet {
            kind,
            body,
            size,
            port,
        })
    }

    pub fn str(&self, k: &str) -> &str {
        self.body.get(k).and_then(|v| v.as_str()).unwrap_or("")
    }

    pub fn int(&self, k: &str) -> Option<i64> {
        self.body.get(k).and_then(int)
    }

    pub fn bool(&self, k: &str) -> bool {
        match self.body.get(k) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s == "true",
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
            _ => false,
        }
    }

    pub fn has(&self, k: &str) -> bool {
        self.body.contains_key(k)
    }

    pub fn strings(&self, k: &str) -> Vec<String> {
        self.body
            .get(k)
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// число или строка с числом
pub fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// id устройства по правилам протокола: 32–38 знаков из латиницы, цифр, _ и -
pub fn valid_id(id: &str) -> bool {
    (32..=38).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// имя устройства, как его чистят оба приложения: без кавычек и знаков препинания, до 32 знаков; и без
/// управляющих знаков и смены направления текста — имя печатает `hikari-connect status` в терминал
pub fn clean_name(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !"\"',;:.!?()[]<>".contains(*c)
                && !c.is_control()
                && !('\u{200b}'..='\u{200f}').contains(c)
                && !('\u{202a}'..='\u{202e}').contains(c)
                && !('\u{2066}'..='\u{2069}').contains(c)
        })
        .take(32)
        .collect::<String>()
        .trim()
        .to_string()
}

/// тип устройства из визитки: только известные (он идёт в значок и в devices.json)
pub fn clean_kind(s: &str) -> String {
    match s {
        "desktop" | "laptop" | "phone" | "tablet" | "tv" => s.into(),
        _ => "phone".into(),
    }
}

pub struct Me<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub kind: &'a str,
}

impl Me<'_> {
    /// UDP: кто мы и на каком порту ждём TCP
    pub fn udp(&self, tcp_port: u16) -> Packet {
        Packet::new(
            IDENTITY,
            json!({"deviceId": self.id, "deviceName": self.name, "deviceType": self.kind, "protocolVersion": VERSION, "tcpPort": tcp_port}),
        )
    }

    /// первая строка по TCP (до TLS) — кому она
    pub fn hello(&self, target: &str, target_version: i64) -> Packet {
        Packet::new(
            IDENTITY,
            json!({"deviceId": self.id, "deviceName": self.name, "deviceType": self.kind, "protocolVersion": VERSION, "targetDeviceId": target, "targetProtocolVersion": target_version}),
        )
    }

    /// полная визитка внутри TLS
    pub fn identity(&self) -> Packet {
        Packet::new(
            IDENTITY,
            json!({"deviceId": self.id, "deviceName": self.name, "deviceType": self.kind, "protocolVersion": VERSION, "incomingCapabilities": INCOMING, "outgoingCapabilities": OUTGOING}),
        )
    }
}

/// identity от другой стороны
#[derive(Clone, Debug, Default)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub version: i64,
    pub incoming: Vec<String>,
}

impl Peer {
    /// из пакета identity; не он или id негодный — None
    pub fn from(p: &Packet) -> Option<Peer> {
        if p.kind != IDENTITY || !valid_id(p.str("deviceId")) {
            return None;
        }
        Some(Peer {
            id: p.str("deviceId").into(),
            name: clean_name(p.str("deviceName")),
            kind: clean_kind(p.str("deviceType")),
            version: p.int("protocolVersion").unwrap_or(0),
            incoming: p.strings("incomingCapabilities"),
        })
    }

    /// принимает ли он такой пакет (пустой список — старая визитка, считаем, что да)
    pub fn takes(&self, kind: &str) -> bool {
        self.incoming.is_empty() || self.incoming.iter().any(|c| c == kind)
    }
}

/// код сверки при сопряжении: одинаков на обоих экранах, если посередине никого
pub fn verification(mine: &[u8], theirs: &[u8], timestamp: i64) -> String {
    let (a, b) = if mine >= theirs {
        (mine, theirs)
    } else {
        (theirs, mine)
    };
    let mut data = Vec::with_capacity(a.len() + b.len() + 20);
    data.extend_from_slice(a);
    data.extend_from_slice(b);
    data.extend_from_slice(timestamp.to_string().as_bytes());
    crate::ssl::hex(&crate::ssl::sha256(&data))[..8].to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets() {
        let p = Packet::parse(br#"{"id":"17","type":"kdeconnect.battery","body":{"currentCharge":"57","isCharging":true},"payloadSize":10,"payloadTransferInfo":{"port":"1740"}}"#).unwrap();
        assert_eq!(
            (
                p.kind.as_str(),
                p.int("currentCharge"),
                p.bool("isCharging"),
                p.size,
                p.port
            ),
            ("kdeconnect.battery", Some(57), true, Some(10), Some(1740))
        );
        let line = Packet {
            size: Some(5),
            port: Some(1739),
            ..Packet::new("kdeconnect.share.request", json!({"filename": "a b.txt"}))
        }
        .line();
        assert!(line.ends_with(b"\n"));
        let back = Packet::parse(&line[..line.len() - 1]).unwrap();
        assert_eq!(
            (back.str("filename"), back.size, back.port),
            ("a b.txt", Some(5), Some(1739))
        );
        assert!(Packet::parse(br#"{"body":{}}"#).is_none());
    }

    #[test]
    fn ids_and_names() {
        assert!(valid_id("0123456789abcdef0123456789abcdef"));
        assert!(valid_id("_9a8b7c6d_5e4f_3a2b_1c0d_ef1234567890_"));
        assert!(!valid_id("short"));
        assert!(!valid_id("0123456789abcdef0123456789abcde/"));
        assert_eq!(clean_name("Pixel (7) \"Pro\"!"), "Pixel 7 Pro");
    }
}
