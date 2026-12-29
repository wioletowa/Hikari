//! Translation from natural phrases ("рычаг на латышском", "привет in english"). The
//! request goes out after a pause in typing, through a chain of services; the answer is
//! cached and the window is woken to show it.

mod backends;
pub mod languages;
mod parse;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use crate::base::{Action, Config, Icon, Item, Provider, Waker};
pub use backends::Translation;
use backends::Translator;
use languages::Lang;
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct KeyConf {
    api_key: Option<String>,
    /// Command printing the key (`pass show deepl`), run on first use.
    api_key_cmd: Option<String>,
    url: Option<String>,
    folder_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    enabled: bool,
    /// Tried in order; the next one answers when one fails.
    backends: Vec<String>,
    default_target: String,
    /// For text that is not Cyrillic, or already in the default target.
    fallback_target: String,
    debounce_ms: u64,
    timeout_ms: u64,
    /// Long text that matched nothing is translated without being asked to. It leaves the
    /// computer, so this is off until turned on.
    auto: bool,
    deepl: KeyConf,
    libretranslate: KeyConf,
    lingva: KeyConf,
    yandex: KeyConf,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            backends: vec!["google".into()],
            default_target: "en".into(),
            fallback_target: "ru".into(),
            debounce_ms: 300,
            timeout_ms: 2000,
            auto: false,
            deepl: KeyConf::default(),
            libretranslate: KeyConf::default(),
            lingva: KeyConf::default(),
            yandex: KeyConf::default(),
        }
    }
}

/// A key given in the config, or the output of a command run on first use.
struct Key {
    plain: Option<String>,
    cmd: Option<String>,
    resolved: OnceLock<String>,
    pending: Mutex<()>,
}

impl Key {
    fn new(c: &KeyConf, table: &str) -> Result<Self, String> {
        if c.api_key.is_none() && c.api_key_cmd.is_none() {
            return Err(format!(
                "[translate.{table}]: api_key or api_key_cmd is needed"
            ));
        }
        Ok(Self {
            plain: c.api_key.clone(),
            cmd: c.api_key_cmd.clone(),
            resolved: OnceLock::new(),
            pending: Mutex::new(()),
        })
    }

    fn get(&self) -> Result<String, String> {
        self.get_while(&|| true)
    }

    fn get_while(&self, active: &dyn Fn() -> bool) -> Result<String, String> {
        use std::{io::Read, os::{fd::AsRawFd, unix::process::CommandExt}, process::{Command, Stdio}};
        let until = Instant::now() + Duration::from_secs(8);
        let live = || active() && Instant::now() < until;
        let _guard = loop {
            if !live() { return Err("cancelled".into()); }
            if let Some(k) = self.plain.as_ref().or_else(|| self.resolved.get()) { return Ok(k.clone()); }
            if let Ok(guard) = self.pending.try_lock() { break guard; }
            std::thread::sleep(Duration::from_millis(20));
        };
        if let Some(k) = self.resolved.get() { return Ok(k.clone()); }
        let mut child = Command::new("sh").args(["-c", self.cmd.as_deref().unwrap_or("")])
            .process_group(0).stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped())
            .spawn().map_err(|_| "api_key_cmd failed")?;
        let mut pipe = child.stdout.take().unwrap();
        let fd = pipe.as_raw_fd();
        let result = (|| {
            if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } < 0 { return Err("api_key_cmd failed"); }
            let mut out = Vec::new();
            let mut buf = [0; 1024];
            let mut status = None;
            while live() {
                let read = pipe.read(&mut buf);
                match read {
                    Ok(n) if n > 0 => {
                        if out.len() + n > 8192 { return Err("api_key_cmd output too long"); }
                        out.extend_from_slice(&buf[..n]); continue;
                    }
                    Ok(_) if status.is_some() => {
                        let key = std::str::from_utf8(&out).ok().and_then(|s| s.lines().next())
                            .map(str::trim).filter(|s| !s.is_empty()).ok_or("api_key_cmd printed no key")?;
                        return Ok(key.to_owned());
                    }
                    Err(e) if e.kind() != std::io::ErrorKind::WouldBlock => return Err("api_key_cmd failed"),
                    _ => (),
                }
                if status.is_none() {
                    status = child.try_wait().map_err(|_| "api_key_cmd failed")?;
                    if status.is_some_and(|s| !s.success()) { return Err("api_key_cmd failed"); }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err("cancelled")
        })();
        if result.is_err() { unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL); }; let _ = child.wait(); }
        let key = result?;
        if !live() { return Err("cancelled".into()); }
        let _ = self.resolved.set(key.clone());
        Ok(key)
    }
}

/// Services whose key is read lazily.
struct Keyed<F: Fn(String) -> Box<dyn Translator>> {
    name: &'static str,
    key: Key,
    make: F,
}

impl<F: Fn(String) -> Box<dyn Translator> + Send + Sync> Translator for Keyed<F> {
    fn name(&self) -> &'static str {
        self.name
    }
    fn translate(
        &self,
        agent: &crate::http::Agent,
        text: &str,
        source: Option<&str>,
        to: &str,
    ) -> Result<Translation, String> {
        (self.make)(self.key.get()?).translate(agent, text, source, to)
    }
    fn checked(&self, agent: &crate::http::Agent, text: &str, source: Option<&str>, to: &str,
        active: &dyn Fn() -> bool) -> Result<Translation, String> {
        let backend = (self.make)(self.key.get_while(active)?);
        backend.checked(agent, text, source, to, active)
    }
    fn web_url(&self, text: &str, to: &str) -> Option<String> {
        self.key
            .get()
            .ok()
            .and_then(|k| (self.make)(k).web_url(text, to))
    }
}

/// `[translate]`: `enabled`, `backends`, `default_target`, `fallback_target`,
/// `debounce_ms`, `timeout_ms`, `auto`, and `[translate.deepl|libretranslate|lingva|yandex]`.
pub fn from_config(config: &Config) -> Result<Option<Box<dyn Provider>>, String> {
    Ok(configured(config)?.map(|t| Box::new(t) as Box<dyn Provider>))
}

/// Same backend chain for both the launcher and explicit selection translation.
pub fn configured(config: &Config) -> Result<Option<Translate>, String> {
    let s: Settings = config.provider("translate")?;
    if !s.enabled {
        return Ok(None);
    }
    let lang = |code: &str, key: &str| {
        languages::by_code(code)
            .ok_or_else(|| format!("[translate]: unknown language code {code:?} in {key}"))
    };
    let default_target = lang(&s.default_target, "default_target")?;
    let fallback_target = lang(&s.fallback_target, "fallback_target")?;
    let mut chain: Vec<Box<dyn Translator>> = Vec::new();
    for name in &s.backends {
        chain.push(match name.as_str() {
            "google" => Box::new(backends::Google),
            "deepl" => Box::new(Keyed { name: "DeepL", key: Key::new(&s.deepl, "deepl")?, make: |key| Box::new(backends::DeepL { key }) as Box<dyn Translator> }),
            "yandex" => {
                let folder_id = s.yandex.folder_id.clone().ok_or("[translate.yandex]: folder_id is needed")?;
                Box::new(Keyed { name: "Яндекс", key: Key::new(&s.yandex, "yandex")?, make: move |key| Box::new(backends::Yandex { key, folder_id: folder_id.clone() }) as Box<dyn Translator> })
            }
            "libretranslate" => Box::new(backends::LibreTranslate {
                url: s.libretranslate.url.clone().ok_or("[translate.libretranslate]: url is needed")?,
                key: s.libretranslate.api_key.clone(),
            }),
            "lingva" => Box::new(backends::Lingva { url: s.lingva.url.clone().unwrap_or_else(|| "https://lingva.ml".into()) }),
            other => return Err(format!("[translate]: unknown backend {other:?} (google, deepl, libretranslate, lingva, yandex)")),
        });
    }
    if chain.is_empty() {
        return Err("[translate]: backends is empty".into());
    }
    Ok(Some(Translate {
        shared: Arc::new(Shared {
            chain,
            cache: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(0),
        }),
        default_target,
        fallback_target,
        debounce: Duration::from_millis(s.debounce_ms.min(5000)),
        timeout: Duration::from_millis(s.timeout_ms.clamp(200, 30_000)),
        auto: s.auto,
        waker: None,
    }))
}

enum Entry {
    Done {
        t: Translation,
        to: &'static Lang,
        by: &'static str,
        url: Option<String>,
    },
    Failed {
        error: String,
        at: Instant,
    },
}

struct Shared {
    chain: Vec<Box<dyn Translator>>,
    /// (text, requested target or "" for automatic) → result.
    cache: Mutex<HashMap<(String, String), Entry>>,
    /// Bumped by every query; a worker whose number is stale gives up.
    generation: AtomicU64,
}

pub struct Translate {
    shared: Arc<Shared>,
    default_target: &'static Lang,
    fallback_target: &'static Lang,
    debounce: Duration,
    timeout: Duration,
    auto: bool,
    waker: Option<Waker>,
}

/// Text translated without being asked waits longer: it is not sent word by word.
const AUTO_DEBOUNCE: Duration = Duration::from_millis(700);
const CACHE_MAX: usize = 300;
const RETRY_AFTER: Duration = Duration::from_secs(30);

impl Translate {
    /// Cyrillic text goes to the default target, anything else to the fallback one.
    fn auto_target(&self, text: &str) -> &'static Lang {
        if text
            .chars()
            .any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'))
        {
            self.default_target
        } else {
            self.fallback_target
        }
    }

    /// Configured default when detection cannot complete for the representative sample.
    pub fn selection_target(&self, text: &str, from: Option<&Lang>) -> &'static Lang {
        // Направление экранного перевода определяет основной текст, не одно имя другим алфавитом.
        // Это эвристика направления; точный язык по алфавиту не объявляем.
        let (cyr, other) = text.chars().filter(|c| c.is_alphabetic()).fold((0usize, 0usize), |(cyr, other), c| {
            if matches!(c, '\u{0400}'..='\u{052f}' | '\u{a640}'..='\u{a69f}') {
                (cyr+1, other)
            } else { (cyr, other+1) }
        });
        let first = if cyr > other { self.default_target } else { self.fallback_target };
        if from.is_some_and(|s| s.code == first.code) {
            if first.code == self.default_target.code {
                self.fallback_target
            } else {
                self.default_target
            }
        } else {
            first
        }
    }

    /// One explicit action. Does not log or cache screen text, queue a launcher query, or use history.
    /// The caller can cancel before a fallback (an HTTP request already sent cannot be recalled).
    pub fn selection(
        &self,
        text: &str,
        from: Option<&Lang>,
        target: Option<&'static Lang>,
        active: impl Fn() -> bool,
        deadline: Instant,
    ) -> Result<(Translation, &'static Lang), ()> {
        let first = target.unwrap_or_else(|| self.selection_target(text, from));
        let request = || {
            let time = deadline.checked_duration_since(Instant::now())?;
            (active() && time >= Duration::from_secs(1))
                .then(|| backends::agent(time.min(self.timeout)))
        };
        for b in &self.shared.chain {
            let agent = request().ok_or(())?;
            if let Ok(t) = b.checked(&agent, text, from.map(|l| l.code), first.code, &|| active() && Instant::now() < deadline) {
                if t.text.trim().is_empty() {
                    continue;
                }
                let already = from.map(|l| l.code).or_else(|| {
                    t.source
                        .as_deref()
                        .and_then(languages::by_code)
                        .map(|l| l.code)
                }) == Some(first.code);
                if target.is_none() && already {
                    let other = if first.code == self.default_target.code {
                        self.fallback_target
                    } else {
                        self.default_target
                    };
                    if other.code != first.code {
                        let agent = request().ok_or(())?;
                        if let Ok(t) = b.checked(&agent, text, from.map(|l| l.code), other.code, &|| active() && Instant::now() < deadline) {
                            if !t.text.trim().is_empty() {
                                return Ok((t, other));
                            }
                        }
                        continue;
                    }
                }
                return Ok((t, first));
            }
        }
        Err(())
    }

    fn schedule(&self, text: String, explicit: Option<&'static Lang>, debounce: Duration) {
        let generation = self.shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let shared = self.shared.clone();
        let waker = self.waker.clone();
        let timeout = self.timeout;
        let first = explicit.unwrap_or_else(|| self.auto_target(&text));
        let other = if first.code == self.default_target.code {
            self.fallback_target
        } else {
            self.default_target
        };
        std::thread::spawn(move || {
            std::thread::sleep(debounce);
            if shared.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            let agent = backends::agent(timeout);
            let key = (
                text.clone(),
                explicit.map_or(String::new(), |l| l.code.to_owned()),
            );
            let mut errors = Vec::new();
            let mut entry = None;
            for b in &shared.chain {
                let t0 = Instant::now();
                match b.translate(&agent, &text, None, first.code) {
                    Ok(mut t) => {
                        let mut to = first;
                        // No language asked for and the text already was in it: the other one.
                        if explicit.is_none()
                            && t.source
                                .as_deref()
                                .and_then(languages::by_code)
                                .is_some_and(|s| s.code == first.code)
                        {
                            if let Ok(t2) = b.translate(&agent, &text, None, other.code) {
                                t = t2;
                                to = other;
                            }
                        }
                        log::info!(
                            "{} translated {} characters to {} in {:?}",
                            b.name(),
                            text.chars().count(),
                            to.code,
                            t0.elapsed()
                        );
                        entry = Some(Entry::Done {
                            url: b.web_url(&text, to.code),
                            t,
                            to,
                            by: b.name(),
                        });
                        break;
                    }
                    Err(e) => {
                        log::warn!("{}: {e}", b.name());
                        errors.push(format!("{}: {e}", b.name()));
                    }
                }
            }
            let entry = entry.unwrap_or(Entry::Failed {
                error: errors.join("; "),
                at: Instant::now(),
            });
            {
                let mut cache = shared.cache.lock().unwrap();
                if cache.len() >= CACHE_MAX {
                    cache.clear();
                }
                cache.insert(key, entry);
            }
            if shared.generation.load(Ordering::SeqCst) == generation
                && let Some(w) = waker
            {
                w();
            }
        });
    }
}

impl Provider for Translate {
    fn id(&self) -> &'static str {
        "translate"
    }

    fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    fn answer(&mut self, query: &str) -> Vec<Item> {
        let Some(req) = parse::parse(query) else {
            // Typing on past a translation cancels the pending one.
            self.shared.generation.fetch_add(1, Ordering::SeqCst);
            return Vec::new();
        };
        self.rows(req, self.debounce)
    }

    fn prose(&mut self, query: &str) -> Vec<Item> {
        if !self.auto || !parse::is_prose(query, &crate::base::exec::which) {
            return Vec::new();
        }
        let text = query.trim().to_owned();
        self.rows(parse::Request { text, to: None }, self.debounce.max(AUTO_DEBOUNCE))
    }
}

impl Translate {
    fn rows(&self, req: parse::Request, debounce: Duration) -> Vec<Item> {
        let key = (
            req.text.clone(),
            req.to.map_or(String::new(), |l| l.code.to_owned()),
        );
        let icon = || Icon::Glyph("Aa".into());
        {
            let cache = self.shared.cache.lock().unwrap();
            match cache.get(&key) {
                Some(Entry::Done { t, to, by, url }) => {
                    let from = t
                        .source
                        .as_deref()
                        .and_then(languages::by_code)
                        .map_or("Автоопределение", |l| l.ru);
                    let hint = if url.is_some() {
                        "Enter — скопировать, Alt+Enter — на сайте"
                    } else {
                        "Enter — скопировать"
                    };
                    let mut main = Item::new(
                        format!("translate:{}", to.code),
                        t.text.clone(),
                        format!("{from} → {} · {by} · {hint}", to.ru),
                        icon(),
                        Action::Copy(t.text.clone()),
                    );
                    main.secondary = url.clone().map(Action::Open);
                    main.wrap = true;
                    let mut rows = vec![main];
                    for (i, alt) in t
                        .alternatives
                        .iter()
                        .filter(|a| **a != t.text)
                        .take(3)
                        .enumerate()
                    {
                        let mut alt = Item::new(
                            format!("translate:{}:{i}", to.code),
                            alt.clone(),
                            format!("Ещё вариант · {by}"),
                            icon(),
                            Action::Copy(alt.clone()),
                        );
                        alt.wrap = true;
                        rows.push(alt);
                    }
                    return rows;
                }
                Some(Entry::Failed { error, at }) if at.elapsed() < RETRY_AFTER => {
                    return vec![Item::new(
                        "translate:error",
                        format!("Не удалось перевести «{}»", req.text),
                        error.clone(),
                        icon(),
                        Action::None,
                    )];
                }
                _ => {}
            }
        }
        let target = req.to.unwrap_or_else(|| self.auto_target(&req.text));
        let title = format!("Перевожу «{}»…", req.text);
        self.schedule(req.text, req.to, debounce);
        let mut pending = Item::new(
            format!("translate:{}", target.code),
            title,
            format!("→ {}", target.ru),
            icon(),
            Action::None,
        );
        pending.busy = true;
        pending.wrap = true;
        vec![pending]
    }
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
    };
    #[test]
    fn closing_selection_while_waiting_for_a_key_never_builds_backend() {
        let start = Instant::now();
        let k = Keyed { name:"test",
            key:Key::new(&KeyConf { api_key_cmd:Some("sleep 2; printf local-fixture".into()), ..Default::default() }, "fake").unwrap(),
            make: |_:String| -> Box<dyn Translator> { panic!("closed request must not reach backend") }
        };
        let res = k.checked(&backends::agent(Duration::from_secs(2)), "invented", None, "en", &|| start.elapsed() < Duration::from_millis(100));
        assert!(res.is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(k.key.resolved.get().is_none());
    }
    /// Only loopback and invented text. Assert the exact server input as well as result.
    fn request(stream: &mut TcpStream) -> serde_json::Value {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut r = BufReader::new(stream);
        let mut path = String::new();
        r.read_line(&mut path).unwrap();
        assert!(path.starts_with("POST /translate "));
        let mut size = None;
        loop {
            let mut line = String::new();
            assert_ne!(0, r.read_line(&mut line).unwrap());
            if line == "\r\n" {
                break;
            }
            if let Some((name, v)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    size = v.trim().parse::<usize>().ok();
                }
            }
        }
        let mut body = vec![0; size.unwrap()];
        r.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }
    #[test]
    fn selection_direction_follows_prose_not_a_foreign_nickname() {
        let cfg = Config::from_json(&serde_json::json!({})).unwrap();
        let service = configured(&cfg).unwrap().unwrap();
        assert_eq!(service.selection_target("Маша: the new drawing is ready for review.", None).code, "ru");
        assert_eq!(service.selection_target("Nick: новий звіт уже готовий", None).code, "en");
        assert_eq!(service.selection_target("42", None).code, "ru");
        assert_eq!(service.selection_target("42", languages::by_code("ru")).code, "en");
    }
    #[test]
    fn selection_uses_config_explicit_languages_and_sends_only_text() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let provider = std::thread::spawn(move || {
            for (source, to) in [("auto", "ru"), ("en", "lv")] {
                let (mut client, _) = server.accept().unwrap();
                assert_eq!(
                    request(&mut client),
                    serde_json::json!({"source":source,"target":to,"q":"Synthetic reading sample","alternatives":3,"format":"text"})
                );
                let reply = r#"{"translatedText":"Fixture translation","detectedLanguage":{"language":"en"}}"#;
                write!(client,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
            }
        });
        let config=Config::from_json(&serde_json::json!({"translate":{"backends":["libretranslate"],"libretranslate":{"url":url}}})).unwrap();
        let service = configured(&config).unwrap().unwrap();
        for (src, to, expected) in [
            (None, None, "ru"),
            (languages::by_code("en"), languages::by_code("lv"), "lv"),
        ] {
            let (t, used) = service
                .selection(
                    "Synthetic reading sample",
                    src,
                    to,
                    || true,
                    Instant::now() + Duration::from_secs(5),
                )
                .unwrap();
            assert_eq!(t.text, "Fixture translation");
            assert_eq!(t.source.as_deref(), Some("en"));
            assert_eq!(used.code, expected);
        }
        provider.join().unwrap();
        assert!(
            service
                .selection(
                    "not sent",
                    None,
                    None,
                    || false,
                    Instant::now() + Duration::from_secs(5)
                )
                .is_err()
        );
    }
}
