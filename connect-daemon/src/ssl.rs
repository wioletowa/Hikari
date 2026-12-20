// TLS и сертификаты через системную OpenSSL (libssl.so.3 или .so.4, dlopen): своих криптокрейтов нет,
// библиотека общая со всей системой, её страницы памяти делятся. Как в KDE Connect: свой самоподписанный
// сертификат с CN = id устройства; чужой проверяется не цепочкой, а сравнением с запомненным при сопряжении.

use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void};
use std::io;
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

type P = *mut c_void;
type VerifyCb = Option<unsafe extern "C" fn(c_int, P) -> c_int>;

macro_rules! lib {
    ($($field:ident = $name:literal : fn($($a:ty),*) $(-> $r:ty)?;)*) => {
        struct Lib { $($field: unsafe extern "C" fn($($a),*) $(-> $r)?,)* }
        impl Lib {
            fn load(h: P) -> Option<Lib> {
                Some(Lib { $($field: {
                    // SAFETY: имя — строка с нулём на конце, h — открытая библиотека
                    let p = unsafe { libc::dlsym(h, concat!($name, "\0").as_ptr().cast()) };
                    if p.is_null() {
                        eprintln!("hikari-connect: OpenSSL has no {}", $name);
                        return None;
                    }
                    // SAFETY: тип взят из заголовков OpenSSL 3/4 для этого символа
                    unsafe { std::mem::transmute::<P, unsafe extern "C" fn($($a),*) $(-> $r)?>(p) }
                },)* })
            }
        }
    };
}

lib! {
    pkey_ctx_new = "EVP_PKEY_CTX_new_from_name": fn(P, *const c_char, *const c_char) -> P;
    keygen_init = "EVP_PKEY_keygen_init": fn(P) -> c_int;
    set_group = "EVP_PKEY_CTX_set_group_name": fn(P, *const c_char) -> c_int;
    generate = "EVP_PKEY_generate": fn(P, *mut P) -> c_int;
    pkey_ctx_free = "EVP_PKEY_CTX_free": fn(P);
    pkey_free = "EVP_PKEY_free": fn(P);
    x509_new = "X509_new": fn() -> P;
    x509_free = "X509_free": fn(P);
    set_version = "X509_set_version": fn(P, c_long) -> c_int;
    serial = "X509_get_serialNumber": fn(P) -> P;
    int_set = "ASN1_INTEGER_set": fn(P, c_long) -> c_int;
    name_new = "X509_NAME_new": fn() -> P;
    name_free = "X509_NAME_free": fn(P);
    name_add = "X509_NAME_add_entry_by_txt": fn(P, *const c_char, c_int, *const c_uchar, c_int, c_int, c_int) -> c_int;
    set_subject = "X509_set_subject_name": fn(P, P) -> c_int;
    set_issuer = "X509_set_issuer_name": fn(P, P) -> c_int;
    not_before = "X509_getm_notBefore": fn(P) -> P;
    not_after = "X509_getm_notAfter": fn(P) -> P;
    gmtime_adj = "X509_gmtime_adj": fn(P, c_long) -> P;
    set_pubkey = "X509_set_pubkey": fn(P, P) -> c_int;
    sign = "X509_sign": fn(P, P, P) -> c_int;
    sha256 = "EVP_sha256": fn() -> P;
    digest = "EVP_Digest": fn(*const c_void, usize, *mut c_uchar, *mut u32, P, P) -> c_int;
    bio_new = "BIO_new": fn(P) -> P;
    bio_s_mem = "BIO_s_mem": fn() -> P;
    bio_ctrl = "BIO_ctrl": fn(P, c_int, c_long, *mut c_void) -> c_long;
    bio_free = "BIO_free": fn(P) -> c_int;
    bio_mem_buf = "BIO_new_mem_buf": fn(*const c_void, c_int) -> P;
    pem_w_x509 = "PEM_write_bio_X509": fn(P, P) -> c_int;
    pem_w_key = "PEM_write_bio_PrivateKey": fn(P, P, P, *const c_uchar, c_int, P, P) -> c_int;
    pem_r_x509 = "PEM_read_bio_X509": fn(P, *mut P, P, P) -> P;
    pem_r_key = "PEM_read_bio_PrivateKey": fn(P, *mut P, P, P) -> P;
    i2d_x509 = "i2d_X509": fn(P, *mut *mut c_uchar) -> c_int;
    d2i_x509 = "d2i_X509": fn(*mut P, *mut *const c_uchar, c_long) -> P;
    i2d_pubkey = "i2d_PUBKEY": fn(P, *mut *mut c_uchar) -> c_int;
    get0_pubkey = "X509_get0_pubkey": fn(P) -> P;
    subject = "X509_get_subject_name": fn(P) -> P;
    name_index = "X509_NAME_get_index_by_NID": fn(P, c_int, c_int) -> c_int;
    name_entry = "X509_NAME_get_entry": fn(P, c_int) -> P;
    entry_data = "X509_NAME_ENTRY_get_data": fn(P) -> P;
    str_data = "ASN1_STRING_get0_data": fn(P) -> *const c_uchar;
    str_len = "ASN1_STRING_length": fn(P) -> c_int;
    err_get = "ERR_get_error": fn() -> c_ulong;
    err_string = "ERR_error_string_n": fn(c_ulong, *mut c_char, usize);
    rand = "RAND_bytes": fn(*mut c_uchar, c_int) -> c_int;
    tls_method = "TLS_method": fn() -> P;
    ctx_new = "SSL_CTX_new": fn(P) -> P;
    ctx_free = "SSL_CTX_free": fn(P);
    ctx_cert = "SSL_CTX_use_certificate": fn(P, P) -> c_int;
    ctx_key = "SSL_CTX_use_PrivateKey": fn(P, P) -> c_int;
    ctx_verify = "SSL_CTX_set_verify": fn(P, c_int, VerifyCb);
    ctx_ctrl = "SSL_CTX_ctrl": fn(P, c_int, c_long, P) -> c_long;
    ctx_options = "SSL_CTX_set_options": fn(P, u64) -> u64;
    ssl_new = "SSL_new": fn(P) -> P;
    ssl_free = "SSL_free": fn(P);
    set_fd = "SSL_set_fd": fn(P, c_int) -> c_int;
    accept_state = "SSL_set_accept_state": fn(P);
    connect_state = "SSL_set_connect_state": fn(P);
    handshake = "SSL_do_handshake": fn(P) -> c_int;
    read = "SSL_read": fn(P, *mut c_void, c_int) -> c_int;
    write = "SSL_write": fn(P, *const c_void, c_int) -> c_int;
    get_error = "SSL_get_error": fn(P, c_int) -> c_int;
    shutdown = "SSL_shutdown": fn(P) -> c_int;
    peer_cert = "SSL_get1_peer_certificate": fn(P) -> P;
    pending = "SSL_pending": fn(P) -> c_int;
}

const MBSTRING_ASC: c_int = 0x1001;
const NID_COMMON_NAME: c_int = 13;
const BIO_CTRL_INFO: c_int = 3;
const SSL_VERIFY_PEER: c_int = 1;
const SSL_VERIFY_FAIL_IF_NO_PEER_CERT: c_int = 2;
const SSL_CTRL_SET_MIN_PROTO_VERSION: c_int = 123;
const TLS1_2_VERSION: c_long = 0x0303;
/// без пересогласования внутри соединения (каждое — дорогое рукопожатие: чужой с этой сети гонял бы
/// процессор, не отключаясь) и без сжатия (CRIME)
const SSL_OP_NO_COMPRESSION: u64 = 1 << 17;
const SSL_OP_NO_RENEGOTIATION: u64 = 1 << 30;
const SSL_ERROR_WANT_READ: c_int = 2;
const SSL_ERROR_WANT_WRITE: c_int = 3;
const SSL_ERROR_ZERO_RETURN: c_int = 6;

fn lib() -> Option<&'static Lib> {
    static L: OnceLock<Option<Lib>> = OnceLock::new();
    L.get_or_init(|| {
        for name in ["libssl.so.3", "libssl.so.4", "libssl.so"] {
            let c = std::ffi::CString::new(name).ok()?;
            // SAFETY: обычный dlopen системной библиотеки; libcrypto той же версии подтягивается сама,
            // и dlsym по этому дескриптору ищет и в ней
            let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if !h.is_null() {
                return Lib::load(h);
            }
        }
        eprintln!("hikari-connect: no OpenSSL 3 or newer (libssl.so.3) found");
        None
    })
    .as_ref()
}

/// есть ли рабочая OpenSSL (без неё связи нет: протокол — только TLS)
pub fn available() -> bool {
    lib().is_some()
}

/// последняя ошибка OpenSSL словами (очередь ошибок вычищается)
fn last_error(l: &Lib) -> String {
    let mut out = String::new();
    loop {
        // SAFETY: чтение очереди ошибок этой нити
        let e = unsafe { (l.err_get)() };
        if e == 0 {
            break;
        }
        let mut buf = [0 as c_char; 256];
        // SAFETY: буфер своей длины
        unsafe { (l.err_string)(e, buf.as_mut_ptr(), buf.len()) };
        // SAFETY: OpenSSL пишет строку с нулём
        let s = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .to_string();
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(&s);
    }
    out
}

pub fn random(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    if n == 0 {
        return v;
    }
    if let Some(l) = lib() {
        // SAFETY: буфер длины n; только успех (1) считается заполненным
        if unsafe { (l.rand)(v.as_mut_ptr(), n as c_int) } == 1 {
            return v;
        }
    }
    // запасной путь — ядро напрямую (никогда не отдаём нули вместо случайных байт)
    let mut off = 0;
    while off < n {
        // SAFETY: getrandom пишет в остаток своего буфера
        let r = unsafe { libc::getrandom(v[off..].as_mut_ptr().cast(), n - off, 0) };
        if r > 0 {
            off += r as usize;
        } else if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
    v
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    if let Some(l) = lib() {
        let mut len = 32u32;
        // SAFETY: data и out своих длин, EVP_sha256 — статический описатель
        unsafe {
            (l.digest)(
                data.as_ptr().cast(),
                data.len(),
                out.as_mut_ptr(),
                &mut len,
                (l.sha256)(),
                std::ptr::null_mut(),
            )
        };
    }
    out
}

/// содержимое BIO в памяти
fn bio_text(l: &Lib, b: P) -> String {
    let mut p: *mut c_char = std::ptr::null_mut();
    // SAFETY: BIO_get_mem_data = BIO_ctrl(BIO_CTRL_INFO): указатель на данные внутри BIO
    let n = unsafe { (l.bio_ctrl)(b, BIO_CTRL_INFO, 0, (&mut p as *mut *mut c_char).cast()) };
    if p.is_null() || n <= 0 {
        return String::new();
    }
    // SAFETY: n байт по p принадлежат BIO, копируем до его освобождения
    let s = unsafe { std::slice::from_raw_parts(p as *const u8, n as usize) };
    String::from_utf8_lossy(s).to_string()
}

pub struct Key(P);
// SAFETY: EVP_PKEY в OpenSSL 3 со счётчиком ссылок и только читается после создания
unsafe impl Send for Key {}
unsafe impl Sync for Key {}

impl Drop for Key {
    fn drop(&mut self) {
        if !self.0.is_null() {
            if let Some(l) = lib() {
                // SAFETY: свой указатель, освобождается один раз
                unsafe { (l.pkey_free)(self.0) };
            }
        }
    }
}

impl Key {
    pub fn pem(&self) -> String {
        let Some(l) = lib() else { return String::new() };
        if self.0.is_null() {
            return String::new();
        }
        // SAFETY: BIO в памяти, ключ свой, без шифрования
        unsafe {
            let b = (l.bio_new)((l.bio_s_mem)());
            if b.is_null() {
                return String::new();
            }
            let n = std::ptr::null_mut();
            let ok = (l.pem_w_key)(b, self.0, n, std::ptr::null(), 0, n, n) == 1;
            let s = if ok { bio_text(l, b) } else { String::new() };
            (l.bio_free)(b);
            s
        }
    }

    pub fn from_pem(pem: &str) -> Option<Key> {
        let l = lib()?;
        // SAFETY: BIO только читает буфер pem, живущий до конца вызова
        unsafe {
            let b = (l.bio_mem_buf)(pem.as_ptr().cast(), pem.len() as c_int);
            if b.is_null() {
                return None;
            }
            let k = (l.pem_r_key)(
                b,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            (l.bio_free)(b);
            (!k.is_null()).then_some(Key(k))
        }
    }
}

pub struct Cert(P);
// SAFETY: X509 после создания только читается
unsafe impl Send for Cert {}
unsafe impl Sync for Cert {}

impl Drop for Cert {
    fn drop(&mut self) {
        if !self.0.is_null() {
            if let Some(l) = lib() {
                // SAFETY: свой указатель
                unsafe { (l.x509_free)(self.0) };
            }
        }
    }
}

impl Clone for Cert {
    fn clone(&self) -> Cert {
        Cert::from_der(&self.der()).unwrap_or(Cert(std::ptr::null_mut()))
    }
}

impl Cert {
    pub fn der(&self) -> Vec<u8> {
        let Some(l) = lib() else { return vec![] };
        if self.0.is_null() {
            return vec![];
        }
        // SAFETY: первый вызов с NULL — длина, второй пишет в свой буфер и сдвигает указатель
        unsafe {
            let n = (l.i2d_x509)(self.0, std::ptr::null_mut());
            if n <= 0 {
                return vec![];
            }
            let mut v = vec![0u8; n as usize];
            let mut p = v.as_mut_ptr();
            (l.i2d_x509)(self.0, &mut p);
            v
        }
    }

    pub fn from_der(der: &[u8]) -> Option<Cert> {
        let l = lib()?;
        let mut p = der.as_ptr();
        // SAFETY: d2i читает не больше der.len() байт
        let x = unsafe { (l.d2i_x509)(std::ptr::null_mut(), &mut p, der.len() as c_long) };
        (!x.is_null()).then_some(Cert(x))
    }

    pub fn pem(&self) -> String {
        let Some(l) = lib() else { return String::new() };
        if self.0.is_null() {
            return String::new();
        }
        // SAFETY: BIO в памяти
        unsafe {
            let b = (l.bio_new)((l.bio_s_mem)());
            if b.is_null() {
                return String::new();
            }
            let s = if (l.pem_w_x509)(b, self.0) == 1 {
                bio_text(l, b)
            } else {
                String::new()
            };
            (l.bio_free)(b);
            s
        }
    }

    pub fn from_pem(pem: &str) -> Option<Cert> {
        let l = lib()?;
        // SAFETY: BIO читает буфер pem
        unsafe {
            let b = (l.bio_mem_buf)(pem.as_ptr().cast(), pem.len() as c_int);
            if b.is_null() {
                return None;
            }
            let x = (l.pem_r_x509)(
                b,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            (l.bio_free)(b);
            (!x.is_null()).then_some(Cert(x))
        }
    }

    /// открытый ключ как SubjectPublicKeyInfo в DER: из него код сверки при сопряжении
    pub fn spki(&self) -> Vec<u8> {
        let Some(l) = lib() else { return vec![] };
        if self.0.is_null() {
            return vec![];
        }
        // SAFETY: ключ сертификата заимствуется (get0), i2d как у der()
        unsafe {
            let k = (l.get0_pubkey)(self.0);
            if k.is_null() {
                return vec![];
            }
            let n = (l.i2d_pubkey)(k, std::ptr::null_mut());
            if n <= 0 {
                return vec![];
            }
            let mut v = vec![0u8; n as usize];
            let mut p = v.as_mut_ptr();
            (l.i2d_pubkey)(k, &mut p);
            v
        }
    }

    /// Common Name: у KDE Connect это id устройства
    pub fn cn(&self) -> String {
        let Some(l) = lib() else { return String::new() };
        if self.0.is_null() {
            return String::new();
        }
        // SAFETY: всё заимствуется у сертификата и копируется в String
        unsafe {
            let name = (l.subject)(self.0);
            if name.is_null() {
                return String::new();
            }
            let i = (l.name_index)(name, NID_COMMON_NAME, -1);
            if i < 0 {
                return String::new();
            }
            let e = (l.name_entry)(name, i);
            let d = if e.is_null() {
                std::ptr::null_mut()
            } else {
                (l.entry_data)(e)
            };
            if d.is_null() {
                return String::new();
            }
            let (p, n) = ((l.str_data)(d), (l.str_len)(d));
            if p.is_null() || n <= 0 {
                return String::new();
            }
            String::from_utf8_lossy(std::slice::from_raw_parts(p, n as usize)).to_string()
        }
    }
}

/// новый ключ EC P-256 и самоподписанный сертификат на него: CN = id, O = KDE, OU = KDE Connect,
/// действует с года назад на десять лет вперёд (так делают оба официальных приложения)
pub fn generate(id: &str) -> Result<(Key, Cert), String> {
    let l = lib().ok_or("no OpenSSL")?;
    // SAFETY: последовательность вызовов OpenSSL; всё созданное освобождается на каждом пути
    unsafe {
        let ctx = (l.pkey_ctx_new)(std::ptr::null_mut(), c"EC".as_ptr(), std::ptr::null());
        if ctx.is_null() {
            return Err(last_error(l));
        }
        let mut k: P = std::ptr::null_mut();
        let ok = (l.keygen_init)(ctx) == 1
            && (l.set_group)(ctx, c"P-256".as_ptr()) == 1
            && (l.generate)(ctx, &mut k) == 1;
        (l.pkey_ctx_free)(ctx);
        if !ok || k.is_null() {
            return Err(last_error(l));
        }
        let key = Key(k);
        let x = (l.x509_new)();
        if x.is_null() {
            return Err(last_error(l));
        }
        let cert = Cert(x);
        let serial = random(7)
            .iter()
            .fold(0i64, |a, b| (a << 8) | *b as i64)
            .max(1);
        let name = (l.name_new)();
        if name.is_null() {
            return Err(last_error(l));
        }
        let add = |field: &std::ffi::CStr, v: &str| {
            (l.name_add)(
                name,
                field.as_ptr(),
                MBSTRING_ASC,
                v.as_ptr(),
                v.len() as c_int,
                -1,
                0,
            ) == 1
        };
        let year: c_long = 365 * 24 * 3600;
        let ok = (l.set_version)(x, 2) == 1
            && (l.int_set)((l.serial)(x), serial as c_long) == 1
            && add(c"CN", id)
            && add(c"O", "KDE")
            && add(c"OU", "KDE Connect")
            && (l.set_subject)(x, name) == 1
            && (l.set_issuer)(x, name) == 1
            && !(l.gmtime_adj)((l.not_before)(x), -year).is_null()
            && !(l.gmtime_adj)((l.not_after)(x), 10 * year).is_null()
            && (l.set_pubkey)(x, key.0) == 1
            && (l.sign)(x, key.0, (l.sha256)()) > 0;
        (l.name_free)(name);
        if !ok {
            return Err(last_error(l));
        }
        Ok((key, cert))
    }
}

/// подтверждение сертификата при рукопожатии — всегда «да»: проверка после него, сравнением с
/// сертификатом сопряжённого устройства (или он запоминается при сопряжении)
unsafe extern "C" fn accept_any(_ok: c_int, _store: P) -> c_int {
    1
}

/// настройки TLS со своим сертификатом: общие для всех соединений
pub struct Ctx(P);
// SAFETY: SSL_CTX потокобезопасен для SSL_new после настройки
unsafe impl Send for Ctx {}
unsafe impl Sync for Ctx {}

impl Drop for Ctx {
    fn drop(&mut self) {
        if !self.0.is_null() {
            if let Some(l) = lib() {
                // SAFETY: свой указатель
                unsafe { (l.ctx_free)(self.0) };
            }
        }
    }
}

impl Ctx {
    pub fn new(cert: &Cert, key: &Key) -> Result<Ctx, String> {
        let l = lib().ok_or("no OpenSSL")?;
        // SAFETY: настройка своего SSL_CTX; сертификат и ключ OpenSSL копирует по ссылке (счётчик)
        unsafe {
            let c = (l.ctx_new)((l.tls_method)());
            if c.is_null() {
                return Err(last_error(l));
            }
            let ctx = Ctx(c);
            if (l.ctx_cert)(c, cert.0) != 1 || (l.ctx_key)(c, key.0) != 1 {
                return Err(last_error(l));
            }
            // сертификат просим и у клиента: без него не узнать, кто это
            (l.ctx_verify)(
                c,
                SSL_VERIFY_PEER | SSL_VERIFY_FAIL_IF_NO_PEER_CERT,
                Some(accept_any),
            );
            (l.ctx_ctrl)(
                c,
                SSL_CTRL_SET_MIN_PROTO_VERSION,
                TLS1_2_VERSION,
                std::ptr::null_mut(),
            );
            (l.ctx_options)(c, SSL_OP_NO_COMPRESSION | SSL_OP_NO_RENEGOTIATION);
            Ok(ctx)
        }
    }
}

/// ждать готовности сокета: in — к чтению, иначе к записи. false — время вышло
fn wait(fd: c_int, read: bool, until: Option<Instant>) -> bool {
    loop {
        let ms = match until {
            Some(t) => {
                let left = t.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                left.as_millis().min(i32::MAX as u128) as c_int
            }
            None => -1,
        };
        let mut p = libc::pollfd {
            fd,
            events: if read { libc::POLLIN } else { libc::POLLOUT },
            revents: 0,
        };
        // SAFETY: один pollfd на стеке
        let r = unsafe { libc::poll(&mut p, 1, ms) };
        if r < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return r > 0;
    }
}

/// TLS поверх TCP. Сокет неблокирующий: чтение отдаёт WouldBlock, запись ждёт сама
pub struct Tls {
    ssl: P,
    sock: TcpStream,
}
// SAFETY: SSL принадлежит одной нити за раз (Tls не делится, только передаётся)
unsafe impl Send for Tls {}

impl Drop for Tls {
    fn drop(&mut self) {
        if let Some(l) = lib() {
            // SAFETY: свой SSL; shutdown без ожидания ответа
            unsafe {
                (l.shutdown)(self.ssl);
                (l.ssl_free)(self.ssl);
            }
        }
    }
}

impl Tls {
    /// рукопожатие. server — эта сторона сервер TLS (у KDE Connect им становится тот, кто подключился по TCP)
    pub fn handshake(
        ctx: &Ctx,
        sock: TcpStream,
        server: bool,
        timeout: Duration,
    ) -> Result<Tls, String> {
        let l = lib().ok_or("no OpenSSL")?;
        sock.set_nonblocking(true).map_err(|e| e.to_string())?;
        let _ = sock.set_nodelay(true);
        // SAFETY: новый SSL на своём контексте, fd принадлежит sock и живёт вместе с Tls
        let ssl = unsafe { (l.ssl_new)(ctx.0) };
        if ssl.is_null() {
            return Err(last_error(l));
        }
        let t = Tls { ssl, sock };
        let fd = t.sock.as_raw_fd();
        // SAFETY: см. выше
        unsafe {
            (l.set_fd)(ssl, fd);
            if server {
                (l.accept_state)(ssl);
            } else {
                (l.connect_state)(ssl);
            }
        }
        let until = Instant::now() + timeout;
        loop {
            // SAFETY: свой SSL
            let r = unsafe { (l.handshake)(ssl) };
            if r == 1 {
                return Ok(t);
            }
            // SAFETY: код ошибки последнего вызова на этом SSL
            match unsafe { (l.get_error)(ssl, r) } {
                SSL_ERROR_WANT_READ => {
                    if !wait(fd, true, Some(until)) {
                        return Err("TLS handshake timed out".into());
                    }
                }
                SSL_ERROR_WANT_WRITE => {
                    if !wait(fd, false, Some(until)) {
                        return Err("TLS handshake timed out".into());
                    }
                }
                _ => {
                    let e = last_error(l);
                    return Err(if e.is_empty() {
                        "TLS handshake failed".into()
                    } else {
                        e
                    });
                }
            }
        }
    }

    pub fn fd(&self) -> c_int {
        self.sock.as_raw_fd()
    }

    pub fn peer(&self) -> Option<Cert> {
        let l = lib()?;
        // SAFETY: get1 отдаёт свою ссылку, её освободит Cert
        let x = unsafe { (l.peer_cert)(self.ssl) };
        (!x.is_null()).then_some(Cert(x))
    }

    /// прочитать, что есть: Ok(0) — соединение закрыто, WouldBlock — пока нечего
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let l = lib().ok_or(io::ErrorKind::Unsupported)?;
        // SAFETY: буфер своей длины
        let r = unsafe {
            (l.read)(
                self.ssl,
                buf.as_mut_ptr().cast(),
                buf.len().min(i32::MAX as usize) as c_int,
            )
        };
        if r > 0 {
            return Ok(r as usize);
        }
        // SAFETY: код последнего вызова
        match unsafe { (l.get_error)(self.ssl, r) } {
            SSL_ERROR_WANT_READ | SSL_ERROR_WANT_WRITE => Err(io::ErrorKind::WouldBlock.into()),
            SSL_ERROR_ZERO_RETURN => Ok(0),
            _ => {
                last_error(l);
                Ok(0)
            }
        }
    }

    /// есть ли уже расшифрованное, но не прочитанное (poll о нём не знает)
    pub fn pending(&self) -> bool {
        // SAFETY: свой SSL
        lib().is_some_and(|l| unsafe { (l.pending)(self.ssl) } > 0)
    }

    /// записать всё, ожидая сокет; timeout — на каждую паузу
    pub fn write_all(&mut self, mut data: &[u8], timeout: Duration) -> io::Result<()> {
        let l = lib().ok_or(io::ErrorKind::Unsupported)?;
        let fd = self.fd();
        while !data.is_empty() {
            let n = data.len().min(1 << 20);
            // SAFETY: n байт данных
            let r = unsafe { (l.write)(self.ssl, data.as_ptr().cast(), n as c_int) };
            if r > 0 {
                data = &data[r as usize..];
                continue;
            }
            // SAFETY: код последнего вызова
            let ok = match unsafe { (l.get_error)(self.ssl, r) } {
                SSL_ERROR_WANT_WRITE => wait(fd, false, Some(Instant::now() + timeout)),
                SSL_ERROR_WANT_READ => wait(fd, true, Some(Instant::now() + timeout)),
                _ => {
                    last_error(l);
                    false
                }
            };
            if !ok {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
        }
        Ok(())
    }

    /// прочитать строку до \n не длиннее max за timeout (обмен identity сразу после рукопожатия)
    pub fn read_line(&mut self, max: usize, timeout: Duration) -> io::Result<Vec<u8>> {
        let until = Instant::now() + timeout;
        let mut out = Vec::new();
        let mut b = [0u8; 1];
        loop {
            match self.read(&mut b) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(_) => {
                    if b[0] == b'\n' {
                        return Ok(out);
                    }
                    out.push(b[0]);
                    if out.len() > max {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if !wait(self.fd(), true, Some(until)) {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cert_roundtrip_and_tls() {
        if !available() {
            return;
        }
        let (k1, c1) = generate("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let (k2, c2) = generate("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        assert_eq!(c1.cn(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        let again = Cert::from_pem(&c1.pem()).unwrap();
        assert_eq!(again.der(), c1.der());
        assert_eq!(Key::from_pem(&k1.pem()).map(|k| k.pem()), Some(k1.pem()));
        assert!(!c1.spki().is_empty() && c1.spki() != c2.spki());
        let (x1, x2) = (Ctx::new(&c1, &k1).unwrap(), Ctx::new(&c2, &k2).unwrap());
        let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = srv.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (s, _) = srv.accept().unwrap();
            let mut tls = Tls::handshake(&x2, s, false, Duration::from_secs(5)).unwrap();
            let line = tls.read_line(100, Duration::from_secs(5)).unwrap();
            tls.write_all(b"pong\n", Duration::from_secs(5)).unwrap();
            (line, tls.peer().unwrap().cn())
        });
        let s = TcpStream::connect(at).unwrap();
        let mut tls = Tls::handshake(&x1, s, true, Duration::from_secs(5)).unwrap();
        tls.write_all(b"ping\n", Duration::from_secs(5)).unwrap();
        assert_eq!(tls.read_line(100, Duration::from_secs(5)).unwrap(), b"pong");
        assert_eq!(tls.peer().unwrap().cn(), "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        let (line, cn) = t.join().unwrap();
        assert_eq!(line, b"ping");
        assert_eq!(cn, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(hex(&sha256(b"abc"))[..8], *"ba7816bf");
    }
}
