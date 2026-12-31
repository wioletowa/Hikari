// Сеть и bluetooth для всплывашек: Wi-Fi через nmcli, bluetooth через BlueZ по системной
// шине (один запрос GetManagedObjects, дальше — по сигналам).

use crate::app::Msg;
use calloop::channel::Sender;
use std::collections::HashMap;
use std::process::Command;
use std::sync::OnceLock;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

#[derive(Clone, Default, Debug)]
pub struct WifiNet {
    pub ssid: String,
    pub signal: u8,
    pub secure: bool,
    pub active: bool,
    pub known: bool,
    /// SECURITY из nmcli: «WPA2», «WPA2 WPA3», «WPA2 802.1X», «WEP», «OWE»…
    pub sec: String,
    /// сохранённый профиль этой сети: uuid и key-mgmt (wpa-psk, sae, wpa-eap, none)
    pub uuid: String,
    pub mgmt: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveNet {
    pub name: String,
    pub kind: String,
    pub device: String,
    pub uuid: String,
    pub path: String,
}

#[derive(Clone, Default, Debug)]
pub struct NetState {
    pub loaded: bool,
    pub wifi_present: bool,
    pub wifi_on: bool,
    pub nets: Vec<WifiNet>,
    pub active: Vec<ActiveNet>,
    /// поколение мобильной связи по словам модема: «LTE», «5G»…; пусто — не узнали
    pub tech: String,
    pub busy: bool,
    pub msg: String,
    /// сети не хватило пароля: всплывашка открывает под ней поле
    pub ask: String,
}

/// виды подключений в ActiveNet::kind
pub const CABLE: &str = "кабель";
pub const MOBILE: &str = "мобильная сеть";
pub const BT_NET: &str = "Bluetooth";
pub const VPN: &str = "vpn";

impl NetState {
    /// Подключение не по Wi-Fi, через которое идёт интернет: кабель, модем, телефон по Bluetooth. У
    /// модема NetworkManager называет не сетевой интерфейс, а порт (cdc-wdm0), поэтому mobile —
    /// из маршрута (sys.rs)
    pub fn wire(&self, iface: &str, mobile: bool) -> Option<&ActiveNet> {
        let own = || self.active.iter().filter(|n| matches!(n.kind.as_str(), CABLE | MOBILE | BT_NET));
        if mobile {
            if let Some(n) = own().find(|n| n.kind == MOBILE) {
                return Some(n);
            }
        }
        own().find(|n| n.device == iface).or_else(|| {
            let wifi = self.active.iter().any(|n| n.kind == "wi-fi");
            own().next().filter(|_| !wifi)
        })
    }

    /// всё подключённое, кроме Wi-Fi: главное первым. Мосты и виртуальные сети контейнеров не в счёт
    pub fn wires(&self) -> Vec<&ActiveNet> {
        self.active.iter().filter(|n| matches!(n.kind.as_str(), CABLE | MOBILE | BT_NET | VPN)).collect()
    }

    /// чем подключено, словами: «LTE», «кабель»…
    pub fn kind_name(&self, n: &ActiveNet) -> String {
        if n.kind == MOBILE && !self.tech.is_empty() {
            return self.tech.clone();
        }
        crate::i18n::tr(if n.kind == VPN { "VPN" } else { &n.kind }).to_string()
    }

    pub fn current_wifi(&self, iface: &str) -> Option<&ActiveNet> {
        if !self.wifi_on || self.busy { return None; }
        let wifi = || {
            self.active.iter().filter(|n| {
                n.kind == "wi-fi"
                    && !n.uuid.is_empty()
                    && n.path.starts_with("/org/freedesktop/NetworkManager/ActiveConnection/")
            })
        };
        wifi().find(|n| n.device == iface).or_else(|| wifi().next())
    }
}

/// nmcli всегда по-английски: разбираем его слова («enabled», «Secrets were required»),
/// а на русской системе он бы ответил по-русски
fn nm() -> Command {
    let mut c = Command::new("nmcli");
    c.env("LC_ALL", "C").env("LANG", "C");
    c
}

fn nmcli(args: &[&str]) -> String {
    nm().args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

/// разбор `nmcli -t`: двоеточия внутри полей экранированы обратной чертой
fn fields(l: &str) -> Vec<String> {
    let mut v = vec![String::new()];
    let mut esc = false;
    for c in l.chars() {
        if esc {
            v.last_mut().unwrap().push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == ':' {
            v.push(String::new());
        } else {
            v.last_mut().unwrap().push(c);
        }
    }
    v
}

/// сохранённые Wi-Fi профили: ssid → (uuid, key-mgmt). Имя профиля не обязано совпадать с SSID
/// («Дом 1», переименованный), поэтому SSID спрашиваем у самих профилей — одним вызовом
pub(crate) fn known_wifi() -> HashMap<String, (String, String)> {
    let uuids: Vec<String> = nmcli(&["-t", "-f", "UUID,TYPE", "connection", "show"])
        .lines()
        .map(fields)
        .filter(|f| f.get(1).is_some_and(|t| t == "802-11-wireless"))
        .map(|f| f[0].clone())
        .collect();
    let mut out = HashMap::new();
    if uuids.is_empty() {
        return out;
    }
    let mut args: Vec<&str> = vec![
        "-t",
        "-f",
        "connection.uuid,802-11-wireless.ssid,802-11-wireless-security.key-mgmt",
        "connection",
        "show",
    ];
    args.extend(uuids.iter().map(|u| u.as_str()));
    let (mut uuid, mut ssid, mut mgmt) = (String::new(), String::new(), String::new());
    let mut flush = |u: &mut String, s: &mut String, m: &mut String| {
        if !u.is_empty() && !s.is_empty() {
            out.entry(std::mem::take(s))
                .or_insert((std::mem::take(u), std::mem::take(m)));
        }
        u.clear();
        s.clear();
        m.clear();
    };
    for l in nmcli(&args).lines() {
        let Some((k, v)) = l.split_once(':') else {
            continue;
        };
        let v = v.replace("\\:", ":").replace("\\\\", "\\");
        match k {
            "connection.uuid" => {
                flush(&mut uuid, &mut ssid, &mut mgmt);
                uuid = v;
            }
            "802-11-wireless.ssid" => ssid = v,
            "802-11-wireless-security.key-mgmt" => mgmt = v,
            _ => {}
        }
    }
    flush(&mut uuid, &mut ssid, &mut mgmt);
    out
}

pub fn query_wifi(rescan: bool) -> NetState {
    let mut s = NetState {
        loaded: true,
        ..Default::default()
    };
    s.wifi_on = nmcli(&["-t", "-f", "WIFI", "general"]).trim() == "enabled";
    s.wifi_present = nmcli(&["-t", "-f", "TYPE", "device"])
        .lines()
        .any(|l| l == "wifi");
    let mut active = nmcli(&[
        "-t",
        "-f",
        "NAME,TYPE,DEVICE,UUID,ACTIVE-PATH",
        "connection",
        "show",
        "--active",
    ]);
    if active.is_empty() {
        // На старом nmcli список работает и без доступного идентификатора для QR.
        active = nmcli(&["-t", "-f", "NAME,TYPE,DEVICE", "connection", "show", "--active"]);
    }
    for l in active.lines() {
        let f = fields(l);
        if f.len() >= 3 && f[1] != "loopback" {
            let kind = match f[1].as_str() {
                "802-3-ethernet" => CABLE,
                "gsm" | "cdma" => MOBILE,
                "bluetooth" => BT_NET,
                "802-11-wireless" => "wi-fi",
                "wireguard" | "vpn" => VPN,
                "bridge" => "мост",
                x => x,
            };
            s.active.push(ActiveNet {
                name: f[0].clone(),
                kind: kind.into(),
                device: f[2].clone(),
                uuid: f.get(3).cloned().unwrap_or_default(),
                path: f.get(4).cloned().unwrap_or_default(),
            });
        }
    }
    if s.active.iter().any(|n| n.kind == MOBILE) {
        s.tech = mobile_tech().unwrap_or_default().into();
    }
    if s.wifi_present && s.wifi_on {
        let known = known_wifi();
        let list = nmcli(&[
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "device",
            "wifi",
            "list",
            "--rescan",
            if rescan { "yes" } else { "auto" },
        ]);
        let mut seen: HashMap<String, usize> = HashMap::new();
        for l in list.lines() {
            let f = fields(l);
            if f.len() < 4 || f[1].is_empty() {
                continue;
            }
            let sec = if f[3] == "--" {
                String::new()
            } else {
                f[3].trim().to_string()
            };
            let (uuid, mgmt) = known.get(&f[1]).cloned().unwrap_or_default();
            let n = WifiNet {
                active: f[0] == "*",
                ssid: f[1].clone(),
                signal: f[2].parse().unwrap_or(0),
                secure: !sec.is_empty() && sec != "OWE",
                known: !uuid.is_empty(),
                sec,
                uuid,
                mgmt,
            };
            if let Some(&i) = seen.get(&n.ssid) {
                if n.signal > s.nets[i].signal || n.active {
                    s.nets[i] = n;
                }
            } else {
                seen.insert(n.ssid.clone(), s.nets.len());
                s.nets.push(n);
            }
        }
        s.nets.sort_by(|a, b| {
            b.active
                .cmp(&a.active)
                .then(b.known.cmp(&a.known))
                .then(b.signal.cmp(&a.signal))
        });
        s.nets.truncate(12);
    }
    s
}

/// поколение связи по маске ModemManager (MMModemAccessTechnology): берётся самое новое
fn tech_name(mask: u32) -> &'static str {
    match mask {
        m if m & (1 << 15) != 0 => "5G",
        m if m & (1 << 14 | 1 << 16 | 1 << 17) != 0 => "LTE",
        // UMTS, HSDPA, HSUPA, HSPA, HSPA+, EV-DO
        m if m & 0x3fe0 & !(1 << 10) != 0 => "3G",
        m if m & 0x41e != 0 => "2G",
        _ => "",
    }
}

/// спросить у ModemManager, какая сейчас связь; его нет — None
fn mobile_tech() -> Option<&'static str> {
    type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
    let c = system()?;
    let p = Proxy::new(
        &c,
        "org.freedesktop.ModemManager1",
        "/org/freedesktop/ModemManager1",
        "org.freedesktop.DBus.ObjectManager",
    )
    .ok()?;
    let all: Objects = p.call("GetManagedObjects", &()).ok()?;
    all.values()
        .filter_map(|i| match i.get("org.freedesktop.ModemManager1.Modem")?.get("AccessTechnologies").map(|v| &**v) {
            Some(Value::U32(m)) => Some(tech_name(*m)),
            _ => None,
        })
        .find(|t| !t.is_empty())
}

pub fn refresh_wifi(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Net(query_wifi(false)));
    });
}

/// короткая причина из stderr nmcli (последняя строка без «Error:»)
fn nm_err(e: &str) -> String {
    let l = e
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("не вышло");
    let l = l.trim().trim_start_matches("Error:").trim();
    let l = l.rsplit_once("failed: ").map(|(_, r)| r).unwrap_or(l);
    l.chars().take(60).collect()
}

/// нехватка секрета: пароль не сохранён, сохранён у агента (KWallet живой сессии) или неверный
fn needs_secret(e: &str) -> bool {
    [
        "Secrets were required",
        "no-secrets",
        "No secrets",
        "802-11-wireless-security",
        "password",
    ]
    .iter()
    .any(|k| e.contains(k))
}

/// радио Wi-Fi и «отключиться»: команды без секретов
pub fn wifi_cmd(args: Vec<String>, tx: Sender<Msg>, mut cur: NetState) {
    cur.busy = true;
    cur.msg = String::new();
    cur.ask.clear();
    let _ = tx.send(Msg::Net(cur));
    std::thread::spawn(move || {
        let o = nm().args(&args).output();
        let mut s = query_wifi(false);
        if let Ok(o) = o {
            if !o.status.success() {
                s.msg = nm_err(&String::from_utf8_lossy(&o.stderr));
            }
        }
        let _ = tx.send(Msg::Net(s));
    });
}

/// key-mgmt новой сети по её SECURITY: WPA1/2 (и переходный WPA2+WPA3) — wpa-psk, только WPA3 — sae
fn mgmt_of(sec: &str) -> &'static str {
    if sec.contains("802.1X") {
        "wpa-eap"
    } else if sec.contains("WPA1") || sec.contains("WPA2") {
        "wpa-psk"
    } else if sec.contains("WPA3") {
        "sae"
    } else if sec.contains("WEP") {
        "none"
    } else {
        ""
    }
}

/// пароль в профиль — по D-Bus (Settings.Connection.Update2), а не аргументом nmcli: командную
/// строку видят все процессы системы. Флаги 0 — пароль хранит NetworkManager, а не агент
/// (KWallet и подобные, которых в сеансе hikari нет)
fn nm_set_secret(uuid: &str, wep: bool, pass: &str) -> Result<(), String> {
    let e = |x: zbus::Error| x.to_string();
    let c = system().ok_or("нет системной шины")?;
    let st = Proxy::new(
        &c,
        "org.freedesktop.NetworkManager",
        "/org/freedesktop/NetworkManager/Settings",
        "org.freedesktop.NetworkManager.Settings",
    )
    .map_err(e)?;
    let path: OwnedObjectPath = st.call("GetConnectionByUuid", &(uuid,)).map_err(e)?;
    let con = Proxy::new(
        &c,
        "org.freedesktop.NetworkManager",
        path,
        "org.freedesktop.NetworkManager.Settings.Connection",
    )
    .map_err(e)?;
    let mut set: HashMap<String, HashMap<String, OwnedValue>> =
        con.call("GetSettings", &()).map_err(e)?;
    let sec = set.entry("802-11-wireless-security".into()).or_default();
    let (key, flags) = if wep {
        ("wep-key0", "wep-key-flags")
    } else {
        ("psk", "psk-flags")
    };
    sec.insert(
        key.into(),
        OwnedValue::try_from(Value::from(pass)).map_err(|x| x.to_string())?,
    );
    sec.insert(flags.into(), OwnedValue::from(0u32));
    if wep {
        // 1 — ключ (10/26 hex или 5/13 символов), не парольная фраза
        sec.insert("wep-key-type".into(), OwnedValue::from(1u32));
    }
    // 0x1 — сохранить на диск
    let _: HashMap<String, OwnedValue> = con
        .call("Update2", &(set, 1u32, HashMap::<String, Value>::new()))
        .map_err(e)?;
    Ok(())
}

/// подключиться к сети. Известная — поднять её профиль (с новым паролем, если дали); новая открытая —
/// `device wifi connect`; новая с паролем — профиль без секрета, секрет по D-Bus, затем подъём.
/// Не хватило пароля — `ask` открывает поле под сетью; профиль, созданный этой попыткой, удаляется
pub fn wifi_connect(n: WifiNet, pass: Option<String>, tx: Sender<Msg>, mut cur: NetState) {
    cur.busy = true;
    cur.msg = "подключаюсь…".into();
    cur.ask.clear();
    let _ = tx.send(Msg::Net(cur));
    std::thread::spawn(move || {
        let done = |msg: String, ask: bool| {
            let mut s = query_wifi(false);
            s.msg = msg;
            if ask {
                s.ask = n.ssid.clone();
            }
            let _ = tx.send(Msg::Net(s));
        };
        let mgmt = if n.known {
            n.mgmt.clone()
        } else {
            mgmt_of(&n.sec).to_string()
        };
        if mgmt == "wpa-eap" {
            // логин и пароль, сертификаты — это редактору подключений
            return done("сеть с учётной записью: «все подключения»".into(), false);
        }
        if !n.known && (mgmt.is_empty() || !n.secure) {
            let o = nm()
                .args(["-w", "40", "device", "wifi", "connect", &n.ssid])
                .output();
            return match o {
                Ok(o) if o.status.success() => done(String::new(), false),
                Ok(o) => done(nm_err(&String::from_utf8_lossy(&o.stderr)), false),
                Err(_) => done("nmcli не найден".into(), false),
            };
        }
        // WPA: 8–63 символа (или 64 hex); короче NetworkManager не примет — скажем сразу
        if let Some(p) = pass.as_ref().filter(|p| !p.is_empty()) {
            if mgmt != "none" && !(8..=64).contains(&p.chars().count()) {
                return done("пароль — от 8 до 63 символов".into(), true);
            }
        }
        let mut created = false;
        let uuid = if n.known {
            n.uuid.clone()
        } else {
            if pass.as_ref().is_none_or(|p| p.is_empty()) {
                return done("нужен пароль".into(), true);
            }
            let mut a = vec![
                "-t",
                "connection",
                "add",
                "type",
                "wifi",
                "con-name",
                &n.ssid,
                "ssid",
                &n.ssid,
                "wifi-sec.key-mgmt",
                &mgmt,
            ];
            a.extend(if mgmt == "none" {
                ["wifi-sec.wep-key-flags", "0"]
            } else {
                ["wifi-sec.psk-flags", "0"]
            });
            let out = nm().args(&a).output();
            let txt = out
                .as_ref()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();
            // «Connection 'X' (uuid) successfully added.»
            let Some(u) = txt
                .rsplit_once('(')
                .and_then(|(_, r)| r.split_once(')'))
                .map(|(u, _)| u.to_string())
            else {
                return done(
                    out.map(|o| nm_err(&String::from_utf8_lossy(&o.stderr)))
                        .unwrap_or_else(|_| "nmcli не найден".into()),
                    false,
                );
            };
            created = true;
            u
        };
        if let Some(p) = pass.as_ref().filter(|p| !p.is_empty()) {
            if let Err(e) = nm_set_secret(&uuid, mgmt == "none", p) {
                if created {
                    let _ = nm().args(["connection", "delete", "uuid", &uuid]).output();
                }
                return done(e.chars().take(60).collect(), false);
            }
        }
        let o = nm()
            .args(["-w", "40", "connection", "up", "uuid", &uuid])
            .output();
        match o {
            Ok(o) if o.status.success() => done(String::new(), false),
            Ok(o) => {
                let e = String::from_utf8_lossy(&o.stderr).to_string();
                if created {
                    let _ = nm().args(["connection", "delete", "uuid", &uuid]).output();
                }
                if needs_secret(&e) {
                    done(
                        if pass.is_some() {
                            "неверный пароль"
                        } else {
                            "нужен пароль"
                        }
                        .into(),
                        true,
                    )
                } else {
                    done(nm_err(&e), false)
                }
            }
            Err(_) => done("nmcli не найден".into(), false),
        }
    });
}

// ── bluetooth ───────────────────────────────────────────────────────────────
#[derive(Clone, Default, Debug)]
pub struct BtDev {
    pub path: String,
    pub name: String,
    pub icon: String,
    pub connected: bool,
    pub paired: bool,
    /// доверенное: подключается само, без вопросов
    pub trusted: bool,
    pub battery: Option<u8>,
}

#[derive(Clone, Default, Debug)]
pub struct BtState {
    pub(crate) observed: bool,
    pub present: bool,
    pub powered: bool,
    pub discovering: bool,
    pub adapter: String,
    pub devices: Vec<BtDev>,
    /// что не вышло в последний раз (сопряжение, подключение)
    pub msg: String,
    /// устройство, с которым сейчас идёт сопряжение или подключение
    pub busy: String,
    /// состояние пришло от действия пользователя (а не от сигнала BlueZ): msg и busy — его
    pub op: bool,
}

static SYS: OnceLock<Connection> = OnceLock::new();

/// одно подключение к системной шине на весь шелл (bluez, polkit, профили питания)
pub fn system() -> Option<Connection> {
    static INIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = INIT.lock().ok()?;
    if let Some(c) = SYS.get() {
        return Some(c.clone());
    }
    let c = Connection::system().ok()?;
    let _ = SYS.set(c.clone());
    Some(c)
}

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

fn query_bt() -> BtState {
    SYS.get().map(query_bt_on).unwrap_or_default()
}

fn query_bt_on(c: &Connection) -> BtState {
    let mut s = BtState::default();
    let Ok(p) = Proxy::new(c, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager") else {
        return s;
    };
    let Ok(m) = p.call_method("GetManagedObjects", &()) else {
        return s;
    };
    let Ok(objs) = m.body().deserialize::<Objects>() else {
        return s;
    };
    s.observed = true;
    let b = |m: &HashMap<String, OwnedValue>, k: &str| {
        matches!(m.get(k).map(|v| &**v), Some(Value::Bool(true)))
    };
    let st = |m: &HashMap<String, OwnedValue>, k: &str| match m.get(k).map(|v| &**v) {
        Some(Value::Str(x)) => x.to_string(),
        _ => String::new(),
    };
    for (path, ifs) in &objs {
        if let Some(a) = ifs.get("org.bluez.Adapter1") {
            if s.adapter.is_empty() {
                s.present = true;
                s.adapter = path.to_string();
                s.powered = b(a, "Powered");
                s.discovering = b(a, "Discovering");
            }
        }
        if let Some(d) = ifs.get("org.bluez.Device1") {
            let name = {
                let n = st(d, "Alias");
                if n.is_empty() {
                    st(d, "Name")
                } else {
                    n
                }
            };
            if name.is_empty() {
                continue;
            }
            let battery = ifs.get("org.bluez.Battery1").and_then(|bt| {
                match bt.get("Percentage").map(|v| &**v) {
                    Some(Value::U8(x)) => Some(*x),
                    _ => None,
                }
            });
            s.devices.push(BtDev {
                path: path.to_string(),
                name,
                icon: st(d, "Icon"),
                connected: b(d, "Connected"),
                paired: b(d, "Paired"),
                trusted: b(d, "Trusted"),
                battery,
            });
        }
    }
    s.devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then(b.paired.cmp(&a.paired))
            .then(a.name.cmp(&b.name))
    });
    s
}

pub fn refresh_bt(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Bt(query_bt()));
    });
}

pub fn spawn_bt(tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("bluez".into())
        .spawn(move || {
            let Some(c) = system() else { return };
            bt_monitor(&c, |s| tx.send(Msg::Bt(s)).is_ok());
        })
        .ok();
}

fn bt_monitor(c: &Connection, mut publish: impl FnMut(BtState) -> bool) {
    use futures_lite::{future, stream, StreamExt};
    use std::time::{Duration, Instant};
    use zbus::{message::Type, MatchRule, MessageStream};

    let subscribe = || {
        let changes = MatchRule::builder().msg_type(Type::Signal)
            .sender("org.bluez").ok()?.build();
        let ownership = MatchRule::builder().msg_type(Type::Signal)
            .sender("org.freedesktop.DBus").ok()?
            .interface("org.freedesktop.DBus").ok()?
            .member("NameOwnerChanged").ok()?
            .arg(0, "org.bluez").ok()?.build();
        let changes = future::block_on(MessageStream::for_match_rule(changes, c.inner(), Some(64))).ok()?;
        let ownership = future::block_on(MessageStream::for_match_rule(ownership, c.inner(), Some(8))).ok()?;
        Some(stream::or(changes, ownership))
    };
    let stream = subscribe();
    // Снимок после подписки не пропускает появление Battery1 или отключение
    // между GetManagedObjects и AddMatch. Панель Bluetooth не надо открывать.
    if !publish(query_bt_on(c)) {
        return;
    }
    let Some(mut stream) = stream else { return };
    const CHANGES: Duration = Duration::from_millis(300);
    let mut after = Instant::now() + CHANGES;
    while let Some(Ok(_)) = future::block_on(stream.next()) {
        if Instant::now() < after {
            // Гасим пачку событий, но всегда читаем финальный снимок по окончании
            // окна. Раньше единственный последний сигнал просто терялся.
            let elapsed = future::block_on(future::or(async {
                async_io::Timer::at(after).await;
                true
            }, async {
                while let Some(Ok(_)) = stream.next().await {
                    future::yield_now().await;
                }
                false
            }));
            if !elapsed {
                break;
            }
        }
        if !publish(query_bt_on(c)) {
            return;
        }
        after = Instant::now() + CHANGES;
    }
    let _ = publish(BtState::default());
}

pub fn bt_power(adapter: &str, on: bool, tx: Sender<Msg>) {
    let a = adapter.to_string();
    std::thread::spawn(move || {
        if let Some(c) = SYS.get() {
            if let Ok(p) = Proxy::new(c, "org.bluez", a, "org.freedesktop.DBus.Properties") {
                let _ = p.call_method("Set", &("org.bluez.Adapter1", "Powered", Value::from(on)));
            }
        }
        let _ = tx.send(Msg::Bt(BtState {
            op: true,
            ..query_bt()
        }));
    });
}

/// короткая причина ошибки BlueZ: org.bluez.Error.AuthenticationFailed → «AuthenticationFailed»
fn bt_err(e: &zbus::Error) -> String {
    let t = match e {
        zbus::Error::MethodError(name, desc, _) => desc
            .clone()
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| name.rsplit('.').next().unwrap_or("").to_string()),
        x => x.to_string(),
    };
    t.chars().take(60).collect()
}

/// подключить или отключить. Новое устройство сначала сопрягается (Pair) и становится доверенным
/// (Trusted: потом подключается само, без вопросов), иначе Connect у новых наушников не выходит
pub fn bt_toggle_dev(d: BtDev, tx: Sender<Msg>, mut cur: BtState) {
    cur.busy = d.path.clone();
    cur.msg.clear();
    cur.op = true;
    let _ = tx.send(Msg::Bt(cur));
    std::thread::spawn(move || {
        let mut msg = String::new();
        if let Some(c) = SYS.get() {
            let run = || -> Result<(), zbus::Error> {
                let dev = Proxy::new(c, "org.bluez", d.path.as_str(), "org.bluez.Device1")?;
                if d.connected {
                    return dev.call_method("Disconnect", &()).map(|_| ());
                }
                if !d.paired {
                    dev.call_method("Pair", &())?;
                    let props = Proxy::new(
                        c,
                        "org.bluez",
                        d.path.as_str(),
                        "org.freedesktop.DBus.Properties",
                    )?;
                    let _ = props
                        .call_method("Set", &("org.bluez.Device1", "Trusted", Value::from(true)));
                }
                dev.call_method("Connect", &()).map(|_| ())
            };
            if let Err(e) = run() {
                msg = bt_err(&e);
            }
        }
        let mut s = query_bt();
        s.msg = msg;
        s.op = true;
        let _ = tx.send(Msg::Bt(s));
    });
}

/// доверие: доверенное подключается само, без вопросов
pub fn bt_trust(d: BtDev, on: bool, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut msg = String::new();
        if let Some(c) = SYS.get() {
            let r = Proxy::new(
                c,
                "org.bluez",
                d.path.as_str(),
                "org.freedesktop.DBus.Properties",
            )
            .and_then(|p| {
                p.call_method("Set", &("org.bluez.Device1", "Trusted", Value::from(on)))
                    .map(|_| ())
            });
            if let Err(e) = r {
                msg = bt_err(&e);
            }
        }
        let _ = tx.send(Msg::Bt(BtState {
            msg,
            op: true,
            ..query_bt()
        }));
    });
}

/// значок устройства по Icon из BlueZ (тип по классу устройства), без него — по имени
pub fn bt_icon(icon: &str, name: &str) -> &'static str {
    let n = name.to_lowercase();
    match icon {
        "audio-headset" => "dev_headset",
        "audio-headphones" => "dev_headphones",
        "audio-card" | "audio-speakers" | "multimedia-player" => "dev_speaker",
        "input-mouse" => "dev_mouse",
        "input-keyboard" => "dev_kbd",
        "input-gaming" => "dev_pad",
        "input-tablet" => "dev_tablet",
        "phone" => "dev_phone",
        "computer" => "dev_pc",
        "video-display" => "dev_tv",
        "printer" => "dev_printer",
        "camera-photo" | "camera-video" => "dev_camera",
        _ if n.contains("trackpad") || n.contains("touchpad") => "dev_tablet",
        _ if n.contains("mouse") => "dev_mouse",
        _ if n.contains("keyboard") => "dev_kbd",
        _ if n.contains("controller")
            || n.contains("gamepad")
            || n.contains("8bitdo")
            || n.contains("dualsense") =>
        {
            "dev_pad"
        }
        _ if n.contains("buds") || n.contains("airpods") => "dev_headset",
        _ => "bt",
    }
}

/// кого подключать в проход: сопряжённые, доверенные, не подключённые
pub fn bt_pass_due(devs: &[BtDev]) -> Vec<String> {
    devs.iter()
        .filter(|d| d.paired && d.trusted && !d.connected)
        .map(|d| d.path.clone())
        .collect()
}

/// один проход при включении адаптера (как у Noctalia): через 2 с — доверенные по одному, каждое
/// после ответа на Connect() прошлого (адаптер всё равно ищет по очереди, а параллельные попытки
/// мешают тем, кто подключается сам); перед каждым — заново: не подключилось ли само, не выключили
/// ли Bluetooth. Ошибки — тихо: устройства может не быть рядом
pub fn bt_connect_pass(tx: Sender<Msg>) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        if let Some(c) = SYS.get() {
            for path in bt_pass_due(&query_bt().devices) {
                let s = query_bt();
                if !s.powered {
                    break;
                }
                if !bt_pass_due(&s.devices).contains(&path) {
                    continue;
                }
                if let Ok(dev) = Proxy::new(c, "org.bluez", path.as_str(), "org.bluez.Device1") {
                    let _ = dev.call_method("Connect", &());
                }
                let _ = tx.send(Msg::Bt(query_bt()));
            }
        }
        RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

/// забыть устройство: сопряжение снимается, из списка уходит (Adapter1.RemoveDevice)
pub fn bt_remove(adapter: &str, d: BtDev, tx: Sender<Msg>) {
    let a = adapter.to_string();
    std::thread::spawn(move || {
        let mut msg = String::new();
        if let (Some(c), Ok(path)) = (
            SYS.get(),
            zbus::zvariant::ObjectPath::try_from(d.path.as_str()),
        ) {
            let r = Proxy::new(c, "org.bluez", a, "org.bluez.Adapter1")
                .and_then(|p| p.call_method("RemoveDevice", &(path,)).map(|_| ()));
            if let Err(e) = r {
                msg = bt_err(&e);
            }
        }
        let _ = tx.send(Msg::Bt(BtState {
            msg,
            op: true,
            ..query_bt()
        }));
    });
}

pub fn bt_scan(adapter: &str, tx: Sender<Msg>) {
    let a = adapter.to_string();
    std::thread::spawn(move || {
        let Some(c) = SYS.get() else { return };
        let Ok(p) = Proxy::new(c, "org.bluez", a, "org.bluez.Adapter1") else {
            return;
        };
        let _ = p.call_method("StartDiscovery", &());
        let _ = tx.send(Msg::Bt(BtState {
            op: true,
            ..query_bt()
        }));
        std::thread::sleep(std::time::Duration::from_secs(12));
        let _ = p.call_method("StopDiscovery", &());
        let _ = tx.send(Msg::Bt(query_bt()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bt_icon_by_class_then_name() {
        assert_eq!(bt_icon("input-mouse", "VXE R1SE+"), "dev_mouse");
        assert_eq!(bt_icon("audio-headset", "Buds3 FE"), "dev_headset");
        assert_eq!(bt_icon("", "Magic Trackpad 2"), "dev_tablet");
        assert_eq!(bt_icon("", "Pro Controller"), "dev_pad");
        assert_eq!(bt_icon("", "что-то"), "bt");
    }

    #[test]
    fn connect_pass_takes_paired_trusted_disconnected() {
        let d = |p: &str, paired, trusted, connected| BtDev {
            path: p.into(),
            paired,
            trusted,
            connected,
            ..Default::default()
        };
        let devs = [
            d("a", true, true, false),
            d("b", true, false, false),
            d("c", true, true, true),
            d("e", false, true, false),
        ];
        assert_eq!(bt_pass_due(&devs), vec!["a".to_string()]);
    }
}
