// Читаем только законченное выделение мышью/клавиатурой, не весь экран.
// Старая нить отменяется при следующей правке; отделяем её результат по токену.
use crate::app::Msg;
use crate::gfx::{Img, R};
use crate::i18n::select;
use base64::Engine;
use calloop::channel::Sender;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;
const LIMIT: usize = 64;
const XML_LIMIT: u64 = 512 * 1024;
struct Hit {
    rect: R,
    raw: Zeroizing<Vec<u8>>,
    label: &'static str,
    value: String,
    sensitive: bool,
    link: Option<WebLink>,
}

pub(crate) struct Session {
    token: Arc<()>,
    out: String,
    sel: R,
    physical: (i32, i32),
    hits: Vec<Hit>,
    index: usize,
    copied: Option<bool>,
    tx: Sender<Msg>,
}
pub(crate) struct Click {
    token: Weak<()>,
    index: usize,
}

#[derive(Clone)]
pub(crate) struct WebLink(String);

pub(crate) struct Update {
    token: Weak<()>,
    result: Result,
}
enum Result {
    Found(Vec<Hit>),
    Copied(usize, bool),
}
impl Session {
    pub fn start(
        out: &str,
        sel: R,
        size: (i32, i32),
        img: &Arc<Img>,
        tx: Sender<Msg>,
    ) -> Option<Self> {
        let physical = (img.w, img.h);
        let full = R::new(0, 0, img.w, img.h);
        let rect = scaled(sel, size, physical).inter(&full);
        if rect.w < 18 || rect.h < 18 || rect == full || !crate::proc::which("zbarimg") {
            return None;
        }
        let s = Self {
            token: Arc::new(()),
            out: out.into(),
            sel,
            physical,
            hits: vec![],
            index: 0,
            copied: None,
            tx: tx.clone(),
        };
        let token = Arc::downgrade(&s.token);
        let frame = Arc::downgrade(img);
        std::thread::Builder::new()
            .name("hikari-qr".into())
            .spawn(move || {
                // Не поднимаем декодер на каждом повторе клавиши или быстром ресайзе.
                std::thread::sleep(Duration::from_millis(95));
                let live = || token.strong_count() != 0;
                if !live() {
                    return;
                }
                let Some(img) = frame.upgrade() else { return };
                let hits = scan_selection(&img, rect, &live);
                if live() && !hits.is_empty() {
                    let _ = tx.send(Msg::SnapQr(Update {
                        token: token.clone(),
                        result: Result::Found(hits),
                    }));
                }
            })
            .ok()?;
        Some(s)
    }
    pub fn receive(&mut self, u: Update) -> Option<String> {
        if !u.token.ptr_eq(&Arc::downgrade(&self.token)) {
            return None;
        }
        match u.result {
            Result::Found(hits) => {
                self.hits = hits;
                self.index = 0;
            }
            Result::Copied(i, ok) if self.index == i => self.copied = Some(ok),
            _ => return None,
        }
        Some(self.out.clone())
    }
    pub fn click(&self, out: &str) -> Option<Click> {
        (self.out == out && !self.hits.is_empty()).then(|| Click {
            token: Arc::downgrade(&self.token),
            index: self.index,
        })
    }
    pub fn is_current(&self, out: &str, click: &Click) -> bool {
        self.out == out
            && self.index == click.index
            && click.token.ptr_eq(&Arc::downgrade(&self.token))
    }
    pub fn action(&mut self, out: &str, a: &str) -> Option<WebLink> {
        if self.out != out || self.hits.is_empty() {
            return None;
        }
        match a {
            "qr-next" | "qr-prev" => {
                let n = self.hits.len();
                self.index = (self.index + if a == "qr-next" { 1 } else { n - 1 }) % n;
                self.copied = None;
            }
            "qr-main" | "qr-copy" => {
                let i = self.index;
                let h = &self.hits[i];
                if let Some(url) = h.link_for(a) {
                    return Some(url.clone());
                }
                let (data, secret) = (h.raw.clone(), h.sensitive);
                let (token, tx) = (Arc::downgrade(&self.token), self.tx.clone());
                std::thread::spawn(move || {
                    let ok = copy_with("wl-copy".as_ref(), &data, secret);
                    let _ = tx.send(Msg::SnapQr(Update {
                        token,
                        result: Result::Copied(i, ok),
                    }));
                });
            }
            _ => {}
        }
        None
    }
}

impl Hit {
    fn link_for(&self, action: &str) -> Option<&WebLink> {
        (action == "qr-main")
            .then_some(self.link.as_ref())
            .flatten()
    }
}

fn web_url(raw: &[u8]) -> Option<WebLink> {
    let text = std::str::from_utf8(raw).ok()?;
    // Только URI в однозначной ASCII-записи. Международный host — punycode,
    // международный путь — %XX. Ничего молча не подчищаем и не додумываем.
    if !text.is_ascii()
        || text.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '\\' | '"' | '<' | '>' | '`' | '{' | '}' | '|' | '^')
        })
    {
        return None;
    }
    let parsed = text.parse::<http::Uri>().ok()?;
    if !matches!(parsed.scheme_str(), Some("https" | "http")) {
        return None;
    }
    let authority = parsed.authority()?;
    if authority.as_str().contains(['@', '%']) {
        return None;
    }
    let host = authority.host();
    let port = &authority.as_str()[host.len()..];
    if !port.is_empty() && (!port.starts_with(':') || authority.port_u16().is_none()) {
        return None;
    }
    if let Some(ipv6) = host.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        ipv6.parse::<std::net::Ipv6Addr>().ok()?;
    } else {
        let domain = host.strip_suffix('.').unwrap_or(host);
        if domain.len() > 253
            || domain.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
        {
            return None;
        }
        // Не позволяем браузеру тихо преобразовать нестандартную запись IPv4.
        let tail = domain.rsplit('.').next()?;
        let hex_ip = tail.get(..2).is_some_and(|s| s.eq_ignore_ascii_case("0x"))
            && tail[2..].bytes().all(|b| b.is_ascii_hexdigit());
        if (tail.bytes().all(|b| b.is_ascii_digit()) || hex_ip)
            && host.parse::<std::net::Ipv4Addr>().is_err()
        {
            return None;
        }
    }
    for (i, b) in raw.iter().enumerate() {
        if *b == b'%' {
            let pair = raw.get(i + 1..i + 3)?;
            if !pair.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let code = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
            if code.is_ascii_control() {
                return None;
            }
        }
    }
    Some(WebLink(text.to_owned()))
}

pub(crate) fn open_web_with(program: &std::ffi::OsStr, url: &WebLink) -> bool {
    Command::new(program)
        .arg(url.0.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn copy_with(program: &std::ffi::OsStr, data: &[u8], secret: bool) -> bool {
    let mut cmd = Command::new(program);
    if secret {
        cmd.arg("--sensitive");
    }
    let mime = if std::str::from_utf8(data).is_ok() {
        "text/plain;charset=utf-8"
    } else {
        "application/octet-stream"
    };
    let Ok(mut child) = cmd
        .args(["--type", mime])
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut s| s.write_all(data).is_ok());
    child.wait().is_ok_and(|s| s.success()) && sent
}

fn scaled(r: R, (sw, sh): (i32, i32), (dw, dh): (i32, i32)) -> R {
    let x = |n: i32| (f64::from(n) * f64::from(dw) / f64::from(sw.max(1))).round() as i32;
    let y = |n: i32| (f64::from(n) * f64::from(dh) / f64::from(sh.max(1))).round() as i32;
    R::new(
        x(r.x),
        y(r.y),
        x(r.right()) - x(r.x),
        y(r.bottom()) - y(r.y),
    )
}

fn memfile() -> Option<File> {
    Some(
        rustix::fs::memfd_create("hikari-snap-qr", rustix::fs::MemfdFlags::CLOEXEC)
            .ok()?
            .into(),
    )
}

// Для обычных QR прежний путь остаётся без дополнительных вызовов декодера.
// Инверсия — только запасной проход по тому же прямоугольнику, без захвата экрана.
fn scan_selection(img: &Img, r: R, live: &dyn Fn() -> bool) -> Vec<Hit> {
    let zoom = if r.w.max(r.h) <= 640 { 2 } else { 1 };
    let mut hits = scan(img, r, zoom, live);
    if hits.is_empty() && zoom != 1 && live() {
        hits = scan(img, r, 1, live);
    }
    if hits.is_empty() && live() {
        let start = Instant::now();
        let fallback_live = || live() && start.elapsed() < Duration::from_secs(2);
        hits = scan_inner(img, r, zoom, true, &fallback_live).unwrap_or_default();
    }
    hits
}

// PGM: строка серых пикселей вместо повторной упаковки экрана в большой PNG.
// Безымянные fd исчезают при закрытии, в т.ч. при аварийном завершении процесса.
fn scan(img: &Img, r: R, zoom: i32, live: &dyn Fn() -> bool) -> Vec<Hit> {
    scan_inner(img, r, zoom, false, live).unwrap_or_default()
}
fn scan_inner(
    img: &Img,
    r: R,
    z: i32,
    inverted: bool,
    live: &dyn Fn() -> bool,
) -> Option<Vec<Hit>> {
    if !live() || r.w <= 0 || r.h <= 0 {
        return None;
    }
    let mut input = memfile()?;
    let mut result = memfile()?;
    // Тихая зона белая в обеих полярностях; не берём для неё пиксели снаружи.
    let pad = if z > 1 || inverted { 12 } else { 0 };
    let w = r.w.checked_mul(z)?.checked_add(pad * 2)?;
    let h = r.h.checked_mul(z)?.checked_add(pad * 2)?;
    writeln!(input, "P5\n{w} {h}\n255").ok()?;
    let mut row = vec![255u8; w as usize];
    for _ in 0..pad {
        input.write_all(&row).ok()?
    }
    for y in r.y..r.bottom() {
        if y % 32 == 0 && !live() {
            return None;
        }
        let start = (y as usize)
            .checked_mul(img.w as usize)?
            .checked_add(r.x as usize)?;
        for (x, p) in img
            .px
            .get(start..start + r.w as usize)?
            .iter()
            .copied()
            .enumerate()
        {
            let v = (((p >> 16 & 255) * 77 + (p >> 8 & 255) * 150 + (p & 255) * 29) >> 8) as u8;
            let off = pad as usize + x * z as usize;
            row[off..off + z as usize].fill(if inverted { 255 - v } else { v });
        }
        for _ in 0..z {
            input.write_all(&row).ok()?
        }
    }
    row.fill(255);
    for _ in 0..pad {
        input.write_all(&row).ok()?
    }
    input.rewind().ok()?;
    if !live() {
        return None;
    }
    let mut cmd = Command::new("zbarimg");
    cmd.args([
        "--nodbus",
        "-q",
        "--xml",
        "--polygon",
        "-Sdisable",
        "-Sqrcode.enable",
        "pgm:-",
    ])
    // Ограничиваем и ImageMagick, и GraphicsMagick: без дискового кэша и без
    // занятия всех ядер, пока пользователь выбирает область.
    .env("MAGICK_LIMIT_DISK", "0")
    .env("MAGICK_DISK_LIMIT", "0")
    .env("MAGICK_LIMIT_MAP", "0")
    .env("MAGICK_MAP_LIMIT", "0")
    .env("OMP_NUM_THREADS", "1")
    .env("MAGICK_THREAD_LIMIT", "1")
    .stdin(input)
    .stdout(result.try_clone().ok()?)
    .stderr(Stdio::null());
    let mut child = crate::proc::owned(&mut cmd).spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if live() && start.elapsed() < Duration::from_secs(8) => {
                std::thread::sleep(Duration::from_millis(12))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    if !live() || result.metadata().ok()?.len() > XML_LIMIT {
        return None;
    }
    result.rewind().ok()?;
    let mut xml = Zeroizing::new(String::new());
    result.take(XML_LIMIT).read_to_string(&mut xml).ok()?;
    let doc = roxmltree::Document::parse(&xml).ok()?;
    let mut hits = vec![];
    for s in doc
        .descendants()
        .filter(|e| e.has_tag_name("symbol") && e.attribute("type") == Some("QR-Code"))
    {
        let Some(d) = s.children().find(|e| e.has_tag_name("data")) else {
            continue;
        };
        let raw = d.text().unwrap_or("");
        let bytes = if d.attribute("format") == Some("base64") {
            let b: Vec<_> = raw.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
            let Ok(a) = base64::engine::general_purpose::STANDARD.decode(b) else {
                continue;
            };
            a
        } else {
            raw.as_bytes().to_vec()
        };
        if bytes.is_empty() {
            continue;
        }
        let mut points = s
            .children()
            .find(|p| p.has_tag_name("polygon"))
            .and_then(|p| p.attribute("points"))
            .unwrap_or("")
            .split_ascii_whitespace()
            .filter_map(|p| {
                let (x, y) = p.split_once(',')?;
                Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
            });
        let Some((x, y)) = points.next() else {
            continue;
        };
        let (mut x0, mut y0, mut x1, mut y1) = (x, y, x, y);
        for (x, y) in points {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        // Обрезанный код не выдаём за полностью попавший в выделение, даже
        // если декодер восстановил данные по оставшейся части.
        if x0 < pad || y0 < pad || x1 > pad + r.w * z || y1 > pad + r.h * z {
            continue;
        }
        let rect = R::new(
            r.x + (x0 - pad) / z,
            r.y + (y0 - pad) / z,
            (x1 - x0) / z + 1,
            (y1 - y0) / z + 1,
        )
        .inter(&r);
        if rect.w == 0 || rect.h == 0 {
            continue;
        }
        let (label, value, sensitive) = describe(&bytes);
        let link = if sensitive { None } else { web_url(&bytes) };
        hits.push(Hit {
            rect,
            label,
            value,
            sensitive,
            link,
            raw: Zeroizing::new(bytes),
        });
        if hits.len() >= LIMIT {
            break;
        }
    }
    hits.sort_by_key(|h| (h.rect.y, h.rect.x));
    Some(hits)
}

fn invisible(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

fn clean(s: &str) -> String {
    let mut iter = s.chars();
    let mut v: String = iter
        .by_ref()
        .take(240)
        .map(|c| match c {
            '\r' | '\n' | '\t' => ' ',
            _ if c.is_control() || invisible(c) => '�',
            _ => c,
        })
        .collect();
    if iter.next().is_some() {
        v.push('…')
    }
    v
}

fn ssid(data: &str) -> Option<String> {
    // Поля Wi-Fi разделяет только неэкранированная точка с запятой.
    let mut f = String::new();
    let mut esc = false;
    for c in data.chars().chain(std::iter::once(';')) {
        if esc {
            f.push(c);
            esc = false
        } else if c == '\\' {
            esc = true
        } else if c == ';' {
            if let Some(v) = f.strip_prefix("S:").filter(|s| !s.is_empty()) {
                return Some(clean(v));
            }
            f.clear()
        } else {
            f.push(c)
        }
    }
    None
}

fn describe(b: &[u8]) -> (&'static str, String, bool) {
    let Ok(s) = std::str::from_utf8(b) else {
        return (
            select("Данные", "Data"),
            format!("{} {}", b.len(), select("байт", "bytes")),
            false,
        );
    };
    let s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let scheme = s.split_once(':').map_or("", |(a, _)| a);
    if scheme.eq_ignore_ascii_case("WIFI") {
        return (
            "Wi-Fi",
            ssid(&s[5..])
                .unwrap_or_else(|| select("Параметры сети", "Network configuration").into()),
            true,
        );
    }
    if scheme.eq_ignore_ascii_case("otpauth") || scheme.eq_ignore_ascii_case("otpauth-migration") {
        return (
            "OTP",
            select("Данные для входа скрыты", "Sign-in details hidden").into(),
            true,
        );
    }
    if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") {
        if let Some(rest) = s.split_once("://").map(|(_, b)| b) {
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let authority = &rest[..end];
            if !authority.is_empty() && !authority.contains(['\\', ' ']) {
                let (authority, redacted) = authority
                    .rsplit_once('@')
                    .map_or((authority, false), |(_, host)| (host, true));
                if !authority.is_empty() {
                    let v = format!("{scheme}://{authority}{}", &rest[end..]);
                    return (select("Ссылка", "Link"), clean(&v), redacted);
                }
            }
        }
    }
    if scheme.eq_ignore_ascii_case("mailto") {
        return (select("Почта", "Email"), clean(s), false);
    }
    if scheme.eq_ignore_ascii_case("tel") {
        return (select("Телефон", "Phone"), clean(s), false);
    }
    if scheme.eq_ignore_ascii_case("geo") {
        return (select("Координаты", "Location"), clean(s), false);
    }
    if s.get(..11)
        .is_some_and(|v| v.eq_ignore_ascii_case("BEGIN:VCARD"))
        || scheme.eq_ignore_ascii_case("MECARD")
    {
        return (
            select("Контакт", "Contact"),
            select("Контактная карточка", "Contact card").into(),
            true,
        );
    }
    (select("Текст", "Text"), clean(s), false)
}

mod draw;
#[cfg(test)]
mod tests;
