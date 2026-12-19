// QR текущей сети: только по явному запросу и через разрешения NetworkManager.
// Секрет не покидает обработчик запроса; в интерфейс приходит только матрица.
use crate::app::{App, Msg, SKind, State};
use crate::font::PX;
use crate::gfx::{C, R};
use crate::net::ActiveNet;
use crate::ui::Ui;
use qrcode::{Color, EcLevel, QrCode};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;
use zbus::blocking::{connection, proxy, Connection, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zeroize::Zeroizing;

const SERVICE: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const ACCESS: &str = "org.freedesktop.NetworkManager.AccessPoint";
const PROFILE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const SECURITY: &str = "802-11-wireless-security";
const QUIET: i32 = 4;
const POLL: Duration = Duration::from_millis(650);
type Properties = HashMap<String, OwnedValue>;
type Settings = HashMap<String, Properties>;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Failure {
    Unsupported,
    Unavailable,
    NoSecret,
    Changed,
}

pub struct Code {
    width: i32,
    cells: Zeroizing<Vec<u8>>,
}

enum View {
    Loading,
    Ready(Code),
    Failed(Failure),
}

pub struct Share {
    network: ActiveNet,
    token: Arc<()>,
    view: View,
}

pub enum Update {
    Loaded(Result<Code, Failure>),
    Disconnected,
}

#[derive(Clone, Copy)]
pub(crate) struct Fence(u32, u64);
#[derive(Default)]
pub(crate) struct Frames { pending: HashMap<u32,u64>, serial:u64 }
impl Frames {
    pub fn private(&mut self, id:u32) {
        self.serial = self.serial.wrapping_add(1);
        self.pending.insert(id,self.serial);
    }
    pub fn clean(&self,id:u32) -> Option<Fence> { self.pending.get(&id).map(|s| Fence(id,*s)) }
    pub fn ack(&mut self,f:Fence) {
        if self.pending.get(&f.0) == Some(&f.1) { self.pending.remove(&f.0); }
    }
    pub fn active(&self) -> bool { !self.pending.is_empty() }
}

impl State {
    fn can_share_wifi(&self) -> bool {
        self.popup_is("net")
            && !self.locked
            && self.record.is_none()
            && self.wm.cast_known
            && !self.wm.casting
            && std::sync::Arc::strong_count(&self.window_capture) == 1
            && !self.snap_wait
            && self.snap.is_none()
    }

    pub fn wifi_qr_target(&self) -> Option<&ActiveNet> {
        self.can_share_wifi()
            .then(|| self.net.current_wifi(&self.sys.iface))
            .flatten()
    }

    pub fn wifi_qr_open(&self) -> bool {
        self.wifi_qr
            .as_ref()
            .is_some_and(|s| self.wifi_qr_target() == Some(&s.network))
    }

    pub fn wifi_qr_sensitive(&self) -> bool {
        self.wifi_qr_open()
            && self
                .wifi_qr
                .as_ref()
                .is_some_and(|s| matches!(s.view, View::Ready(_)))
    }
}

impl App {
    pub fn wifi_qr_clear(&mut self) {
        if self.st.wifi_qr.take().is_some() {
            self.dirty(&SKind::Popup);
        }
    }

    pub fn wifi_qr_sync(&mut self) {
        if self.st.wifi_qr.is_some() && !self.st.wifi_qr_open() {
            self.wifi_qr_clear();
        }
    }

    pub fn wifi_qr_toggle(&mut self) {
        if self.st.wifi_qr.is_some() {
            self.wifi_qr_clear();
            return;
        }
        let Some(network) = self.st.wifi_qr_target().cloned() else {
            if !self.st.wm.cast_known { self.toast_note("Wi-Fi QR", crate::i18n::select("композитор не подтвердил состояние трансляции", "compositor has not confirmed screen-sharing state")); }
            return;
        };
        let token = Arc::new(());
        let weak = Arc::downgrade(&token);
        self.st.wifi_qr = Some(Share {
            network: network.clone(),
            token,
            view: View::Loading,
        });
        self.dirty(&SKind::Popup);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            run(network, &weak, |event| {
                let _ = tx.send(Msg::WifiQr(weak.clone(), event));
            });
        });
    }

    pub fn wifi_qr_update(&mut self, token: Weak<()>, event: Update) {
        self.wifi_qr_sync();
        let Some(share) = self.st.wifi_qr.as_mut() else {
            return;
        };
        if !token.ptr_eq(&Arc::downgrade(&share.token)) {
            return;
        }
        match event {
            Update::Disconnected | Update::Loaded(Err(Failure::Changed)) => {
                self.wifi_qr_clear();
                crate::net::refresh_wifi(self.tx.clone());
            }
            Update::Loaded(Ok(code)) => share.view = View::Ready(code),
            Update::Loaded(Err(e)) => share.view = View::Failed(e),
        }
        self.dirty(&SKind::Popup);
    }
}

fn proxy<'a>(c: &Connection, path: &'a str, interface: &'static str) -> zbus::Result<Proxy<'a>> {
    proxy::Builder::<Proxy>::new(c)
        .destination(SERVICE)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
}

fn run(network: ActiveNet, token: &Weak<()>, send: impl Fn(Update)) {
    if token.strong_count() == 0 {
        return;
    }
    let Ok(c) = connection::Builder::system()
        .and_then(|b| b.method_timeout(Duration::from_secs(3)).build())
    else {
        send(Update::Loaded(Err(Failure::Unavailable)));
        return;
    };
    let link = match connected(&c, &network) {
        Ok(link) => link,
        Err(e) => {
            send(Update::Loaded(Err(e)));
            return;
        }
    };
    let result = read_code(&c, &link, &network, token);
    if token.strong_count() == 0 {
        return;
    }
    if !still_connected(&c, &link, &network) {
        send(Update::Disconnected);
        return;
    }
    send(Update::Loaded(result));
    // Не опрашиваем список Wi-Fi и не запрашиваем секрет повторно. Активный путь
    // меняется и при переподключении к тому же профилю; старая матрица уходит вместе с ним.
    while token.strong_count() != 0 {
        std::thread::sleep(POLL);
        if token.strong_count() != 0 && !still_connected(&c, &link, &network) {
            send(Update::Disconnected);
            break;
        }
    }
}

struct Link {
    device: OwnedObjectPath,
    access: OwnedObjectPath,
    profile: OwnedObjectPath,
}

fn connected(c: &Connection, network: &ActiveNet) -> Result<Link, Failure> {
    let nm = proxy(c, ROOT, SERVICE).map_err(|_| Failure::Unavailable)?;
    let device: OwnedObjectPath = nm
        .call("GetDeviceByIpIface", &(&network.device,))
        .map_err(|_| Failure::Changed)?;
    let a = proxy(c, &network.path, ACTIVE).map_err(|_| Failure::Changed)?;
    let uuid: String = a.get_property("Uuid").map_err(|_| Failure::Changed)?;
    let wifi: String = a.get_property("Type").map_err(|_| Failure::Changed)?;
    if uuid != network.uuid || wifi != "802-11-wireless" {
        return Err(Failure::Changed);
    }
    let profile = a.get_property("Connection").map_err(|_| Failure::Changed)?;
    let access: OwnedObjectPath = proxy(c, device.as_str(), WIRELESS)
        .and_then(|w| w.get_property("ActiveAccessPoint"))
        .map_err(|_| Failure::Changed)?;
    let link = Link {
        device,
        access,
        profile,
    };
    if link.access.as_str() == "/" || !still_connected(c, &link, network) {
        return Err(Failure::Changed);
    }
    Ok(link)
}

fn still_connected(c: &Connection, link: &Link, network: &ActiveNet) -> bool {
    let Ok(d) = proxy(c, link.device.as_str(), DEVICE) else {
        return false;
    };
    let Ok(a) = proxy(c, &network.path, ACTIVE) else {
        return false;
    };
    let Ok(w) = proxy(c, link.device.as_str(), WIRELESS) else {
        return false;
    };
    let active = d.get_property::<OwnedObjectPath>("ActiveConnection");
    active.is_ok_and(|p| p.as_str() == network.path)
        && d.get_property::<u32>("State").is_ok_and(|s| s == 100)
        && a.get_property::<u32>("State").is_ok_and(|s| s == 2)
        && w.get_property::<OwnedObjectPath>("ActiveAccessPoint")
            .is_ok_and(|p| p == link.access)
}

fn string<'a>(props: &'a Properties, key: &str) -> Option<&'a str> {
    props.get(key)?.try_into().ok()
}

fn read_code(
    c: &Connection,
    link: &Link,
    network: &ActiveNet,
    token: &Weak<()>,
) -> Result<Code, Failure> {
    let p = proxy(c, link.profile.as_str(), PROFILE).map_err(|_| Failure::Unavailable)?;
    // GetSettings не содержит секретов. Сначала проверяем, что это не точка доступа,
    // не enterprise и профиль совпадает с реальным SSID подключённой сети.
    let settings: Settings = p
        .call("GetSettings", &())
        .map_err(|_| Failure::Unavailable)?;
    let wifi = settings
        .get("802-11-wireless")
        .ok_or(Failure::Unsupported)?;
    if string(wifi, "mode").is_some_and(|mode| mode != "infrastructure") {
        return Err(Failure::Unsupported);
    }
    let ssid: Vec<u8> = wifi
        .get("ssid")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| v.try_into().ok())
        .ok_or(Failure::Unsupported)?;
    let ap = proxy(c, link.access.as_str(), ACCESS).map_err(|_| Failure::Changed)?;
    let connected_ssid = ap
        .get_property::<Vec<u8>>("Ssid")
        .map_err(|_| Failure::Changed)?;
    if connected_ssid != ssid {
        return Err(Failure::Changed);
    }
    let ssid = std::str::from_utf8(&ssid).map_err(|_| Failure::Unsupported)?;
    let hidden = wifi
        .get("hidden")
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false);
    let security = settings.get(SECURITY);
    let auth = match security.and_then(|m| string(m, "key-mgmt")) {
        Some("wpa-psk") => Auth::Wpa,
        Some("sae") => Auth::Sae,
        None if security.is_none()
            && ap.get_property::<u32>("Flags").is_ok_and(|f| f & 1 == 0)
            && ap.get_property::<u32>("WpaFlags").is_ok_and(|f| f == 0)
            && ap.get_property::<u32>("RsnFlags").is_ok_and(|f| f == 0) =>
        {
            Auth::Open
        }
        _ => return Err(Failure::Unsupported),
    };
    if !valid_ssid(ssid) {
        return Err(Failure::Unsupported);
    }
    if token.strong_count() == 0 || !still_connected(c, link, network) {
        return Err(Failure::Changed);
    }
    if auth == Auth::Open {
        return encode(ssid, auth, None, hidden);
    }
    // NM сам проверяет права пользователя. Нет секрета — не читаем файлы, не
    // регистрируем свой SecretAgent и не показываем текст ошибки со значениями.
    let secrets: Settings = p
        .call("GetSecrets", &(SECURITY,))
        .map_err(|_| Failure::NoSecret)?;
    let pass = secrets
        .get(SECURITY)
        .and_then(|m| string(m, "psk"))
        .ok_or(Failure::NoSecret)?;
    encode(ssid, auth, Some(pass), hidden)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Auth {
    Open,
    Wpa,
    Sae,
}

fn valid_ssid(s: &str) -> bool {
    (1..=32).contains(&s.len()) && !s.chars().any(char::is_control)
}

fn wifi_payload(
    ssid: &str,
    auth: Auth,
    pass: Option<&str>,
    hidden: bool,
) -> Result<Zeroizing<String>, Failure> {
    if !valid_ssid(ssid) {
        return Err(Failure::Unsupported);
    }
    let escape = |out: &mut String, s: &str| {
        for c in s.chars() {
            if matches!(c, '\\' | ';' | ',' | ':' | '"') {
                out.push('\\');
            }
            out.push(c);
        }
    };
    // Выделяем заранее, чтобы при добавлении пароля строка не пересоздавала буфер.
    let mut out = Zeroizing::new(String::with_capacity(256));
    out.push_str(match auth {
        Auth::Open => "WIFI:T:nopass;S:",
        Auth::Wpa => "WIFI:T:WPA;S:",
        Auth::Sae => "WIFI:T:SAE;S:",
    });
    escape(&mut out, ssid);
    out.push(';');
    if auth != Auth::Open {
        let p = pass.ok_or(Failure::NoSecret)?;
        let valid = match auth {
            Auth::Wpa => {
                (8..=63).contains(&p.len())
                    || (p.len() == 64 && p.bytes().all(|b| b.is_ascii_hexdigit()))
            }
            Auth::Sae => (1..=63).contains(&p.len()),
            Auth::Open => false,
        };
        if !valid || p.chars().any(char::is_control) {
            return Err(Failure::NoSecret);
        }
        out.push_str("P:");
        escape(&mut out, p);
        out.push(';');
    }
    if hidden {
        out.push_str("H:true;");
    }
    out.push(';');
    Ok(out)
}

fn encode(ssid: &str, auth: Auth, pass: Option<&str>, hidden: bool) -> Result<Code, Failure> {
    let payload = wifi_payload(ssid, auth, pass, hidden)?;
    // Помещаем длинный, экранированный профиль даже в график с тремя подключениями.
    let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M)
        .ok()
        .filter(|m| m.width() <= 53)
        .or_else(|| QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::L).ok())
        .ok_or(Failure::Unsupported)?;
    let width = code.width() as i32;
    let cells = Zeroizing::new(
        code.into_colors()
            .into_iter()
            .map(|b| u8::from(b == Color::Dark))
            .collect(),
    );
    Ok(Code { width, cells })
}

/// QR рисуется строго в прежнем прямоугольнике графика, на белом с полем 4 модуля.
pub fn draw(ui: &mut Ui, st: &State, r: R) -> bool {
    let Some(s) = st.wifi_qr.as_ref().filter(|_| st.wifi_qr_open()) else {
        return false;
    };
    let text = match &s.view {
        View::Loading => "готовлю QR…",
        View::Failed(Failure::NoSecret) => "пароль недоступен",
        View::Failed(Failure::Unsupported) => "QR для этой сети не поддерживается",
        View::Failed(_) => "QR недоступен",
        View::Ready(code) => {
            if code.draw(&mut ui.cv, r.inset(3)) {
                return true;
            }
            "мало места для QR"
        }
    };
    ui.text_center(PX, r.inset(8), text, ui.t.text_dim);
    true
}

impl Code {
    fn draw(&self, cv: &mut crate::gfx::Canvas, r: R) -> bool {
        let side = self.width + 2 * QUIET;
        let step = r.w.min(r.h) / side;
        if step < 2 {
            return false;
        }
        let size = side * step;
        let (x, y) = (r.x + (r.w - size) / 2, r.y + (r.h - size) / 2);
        cv.fill(R::new(x, y, size, size), C::hex(0xffffff));
        for row in 0..self.width {
            for col in 0..self.width {
                if self.cells[(row * self.width + col) as usize] != 0 {
                    cv.fill(
                        R::new(
                            x + (col + QUIET) * step,
                            y + (row + QUIET) * step,
                            step,
                            step,
                        ),
                        C::hex(0x000000),
                    );
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_open_personal_and_hidden_profiles_without_leaking_delimiters() {
        assert_eq!(
            &**wifi_payload("Open Guest", Auth::Open, Some("ignored-pass"), false).unwrap(),
            "WIFI:T:nopass;S:Open Guest;;"
        );
        assert_eq!(
            &**wifi_payload("Test;Wi:Fi", Auth::Wpa, Some("fak,e:p;ass\\\""), true).unwrap(),
            r#"WIFI:T:WPA;S:Test\;Wi\:Fi;P:fak\,e\:p\;ass\\\";H:true;;"#
        );
        assert_eq!(
            &**wifi_payload("Test", Auth::Sae, Some("testpass"), false).unwrap(),
            "WIFI:T:SAE;S:Test;P:testpass;;"
        );
    }

    #[test]
    fn stale_frame_callbacks_cannot_clear_a_new_qr_or_another_monitor() {
        let mut frames = Frames::default();
        frames.private(7); let old = frames.clean(7).unwrap();
        frames.private(7); frames.private(8);
        frames.ack(old);
        assert!(frames.clean(7).is_some());
        frames.ack(frames.clean(8).unwrap());
        assert!(frames.active());
        frames.ack(frames.clean(7).unwrap());
        assert!(!frames.active());
    }
    #[test]
    fn fails_closed_on_missing_secret_and_invalid_ssid() {
        assert!(matches!(
            wifi_payload("Test", Auth::Wpa, None, false),
            Err(Failure::NoSecret)
        ));
        assert!(matches!(
            wifi_payload("Test", Auth::Wpa, Some("short"), false),
            Err(Failure::NoSecret)
        ));
        assert!(matches!(
            wifi_payload("Test\nGuest", Auth::Open, None, false),
            Err(Failure::Unsupported)
        ));
    }

    #[test]
    #[cfg(not(any(feature="sway",feature="hyprland",feature="labwc",feature="umbriel")))]
    fn casting_requires_a_current_complete_snapshot() {
        use serde_json::json;
        let mut wm = crate::wm::Wm::default();
        assert!(!wm.cast_known);
        wm.handle(json!({"CastsChanged":{"casts":[]}}));
        assert!(wm.cast_known && !wm.casting);
        wm.handle(json!({"CastStartedOrChanged":{"cast":{"stream_id":1}}}));
        assert!(wm.cast_known && wm.casting);
        wm.handle(json!({"HikariCastDisconnected":{}})); assert!(!wm.cast_known);
        wm.handle(json!({"CastStopped":{"stream_id":1}})); assert!(!wm.cast_known);
    }
    #[test]
    fn worst_case_personal_profile_fits_the_graph_with_its_quiet_zone() {
        let code = encode(&";".repeat(32), Auth::Wpa, Some(&":".repeat(63)), true).unwrap();
        assert!((code.width + 2 * QUIET) * 2 <= 124);
        assert_eq!(code.cells.len() as i32, code.width * code.width);
        let mut pixels = vec![0; 124 * 124];
        let mut cv = crate::gfx::Canvas::new(&mut pixels, 124, 124);
        assert!(code.draw(&mut cv, R::new(0, 0, 124, 124)));
        let step = 124 / (code.width + 2 * QUIET);
        let pad = (124 - (code.width + 2 * QUIET) * step) / 2;
        assert_eq!(cv.buf[(pad * 124 + pad) as usize], 0xffffffff);
        assert_eq!(
            cv.buf[((pad + 4 * step) * 124 + pad + 4 * step) as usize],
            0xff000000
        );
    }
}
