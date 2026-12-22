// История буфера обмена (бывший Vortex): ~/.local/share/hikari/clipboard/.
//   index.json — записи: тип, mime, превью текста (до PREVIEW знаков), закрепление, время;
//   blobs/     — картинки (имя — хэш) и длинные тексты (<хэш>.txt) целиком.
// Без SQLite: записей сотня, индекс — сотни КБ, пишется целиком через временный файл.
// Полный текст длинной записи читается с диска только при копировании. Одинаковое содержимое —
// одна запись, она поднимается наверх. Тип текста (цвет, символ, код, текст) — при записи.
// Первый запуск: история Vortex (~/.local/share/vortex/history.db) переносится через sqlite3,
// если он есть, вместе с картинками.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

/// сколько текста держит индекс и видит поиск (как в Vortex)
pub const PREVIEW: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Code,
    Color,
    Char,
    Image,
    Files,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Code => "code",
            Kind::Color => "color",
            Kind::Char => "char",
            Kind::Image => "image",
            Kind::Files => "files",
        }
    }
    fn parse(s: &str) -> Kind {
        match s {
            "code" => Kind::Code,
            "color" => Kind::Color,
            "char" => Kind::Char,
            "image" => Kind::Image,
            "files" => Kind::Files,
            _ => Kind::Text,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub kind: Kind,
    pub mime: String,
    /// текст целиком или его начало (PREVIEW знаков, тогда остальное — в blob)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// файл в blobs/: картинка или полный длинный текст
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    pub hash: String,
    pub size: u64,
    #[serde(default)]
    pub pinned: bool,
    pub created: i64,
    pub used: i64,
    /// отдан менеджером паролей (x-kde-passwordManagerHint): в буфер обратно не возвращается
    #[serde(default)]
    pub secret: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    next: u64,
    items: Vec<Entry>,
}

/// что отдавать по каждому mime, когда буфер наш
pub type Payload = Vec<(String, Arc<Vec<u8>>)>;

/// скопированное, уже прочитанное, разобранное и с хэшем (картинка и длинный текст — уже на
/// диске). Готовится в нити чтения: главная нить только вставляет запись
#[derive(Debug)]
pub struct Prepared {
    kind: Kind,
    mime: String,
    text: Option<String>,
    blob: Option<String>,
    hash: String,
    size: u64,
    secret: bool,
    /// момент копирования: медленное чтение не обгонит более позднее копирование
    at: i64,
}

pub fn dir() -> PathBuf {
    hikari_px::paths::data_dir().join("hikari/clipboard")
}

pub fn blobs_dir(dir: &Path) -> PathBuf {
    dir.join("blobs")
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 128 бит из двух FNV с разной затравкой: для дедупликации хватает, криптостойкость не нужна
fn hash(kind: &str, content: &[u8]) -> String {
    let a = hikari_px::fnv(hikari_px::fnv(hikari_px::FNV0, kind.as_bytes()), content);
    let b = hikari_px::fnv(
        hikari_px::fnv(0x6c62_272e_07bb_0142, kind.as_bytes()),
        content,
    );
    format!("{a:016x}{b:016x}")
}

/// одинаковый текст — одна запись, каким бы типом он ни считался
fn hash_kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Image | Kind::Files => kind.as_str(),
        _ => "text",
    }
}

fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    hikari_px::paths::write_bytes(path, data)
}

/// начало текста в PREVIEW знаков; None — текст короче и хранится целиком
fn cut(text: &str) -> Option<String> {
    let (i, _) = text.char_indices().nth(PREVIEW)?;
    Some(text[..i].to_string())
}

/// разобрать скопированное (из любой нити). Пустой текст — None
pub fn prepare(
    blobs: &Path,
    mime: &str,
    data: &[u8],
    secret: bool,
    at: i64,
) -> std::io::Result<Option<Prepared>> {
    let (kind, mime, text) = if mime.starts_with("image/") {
        (Kind::Image, mime.to_string(), None)
    } else {
        let t = String::from_utf8_lossy(data).into_owned();
        if t.trim().is_empty() {
            return Ok(None);
        }
        if mime == "text/uri-list" {
            let uris: Vec<&str> = t
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            if !uris.is_empty() && uris.iter().all(|u| u.starts_with("file://")) {
                (Kind::Files, mime.to_string(), Some(t))
            } else {
                // браузеры кладут ссылки тоже как uri-list: это текст, а не файлы
                let links = uris.join("\n");
                (
                    text_kind(&links),
                    "text/plain;charset=utf-8".to_string(),
                    Some(links),
                )
            }
        } else {
            (text_kind(&t), mime.to_string(), Some(t))
        }
    };
    let content = text.as_deref().map(str::as_bytes).unwrap_or(data);
    let h = hash(hash_kind(kind), content);
    let size = content.len() as u64;
    let (text, blob) = match (kind, text) {
        (Kind::Image, _) => {
            write_file(&blobs.join(&h), data)?;
            (None, Some(h.clone()))
        }
        (_, Some(t)) => match cut(&t) {
            Some(head) => {
                let name = format!("{h}.txt");
                write_file(&blobs.join(&name), t.as_bytes())?;
                (Some(head), Some(name))
            }
            None => (Some(t), None),
        },
        (_, None) => (None, None),
    };
    Ok(Some(Prepared {
        kind,
        mime,
        text,
        blob,
        hash: h,
        size,
        secret,
        at,
    }))
}

pub struct Store {
    cleanup: bool,
    dir: PathBuf,
    blobs: PathBuf,
    next: u64,
    /// по последнему использованию, свежие первыми
    items: Vec<Entry>,
}

impl Store {
    /// открыть историю; нет её, а есть Vortex — перенести оттуда
    pub fn open(dir: &Path) -> std::io::Result<Store> {
        let (mut s, fresh) = Self::load(dir)?;
        std::fs::create_dir_all(&s.blobs)?;
        if fresh {
            if let Some(n) = s.import_vortex() {
                hikari_px::logln!("clipboard: {n} items imported from Vortex");
            }
            s.save()?;
        }
        Ok(s)
    }

    pub fn read(dir: &Path) -> std::io::Result<Store> {
        Self::load(dir).map(|(s, _)| s)
    }

    fn load(dir: &Path) -> std::io::Result<(Store, bool)> {
        let (ix, fresh) = match std::fs::read(dir.join("index.json")) {
            Ok(raw) => (serde_json::from_slice::<Index>(&raw)?, false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Index::default(), true),
            Err(e) => return Err(e),
        };
        let mut s = Store {
            dir: dir.to_path_buf(),
            blobs: blobs_dir(dir),
            next: ix.next.max(1),
            items: ix.items,
            cleanup: false,
        };
        s.sort();
        Ok((s, fresh))
    }

    pub fn blobs(&self) -> &Path {
        &self.blobs
    }

    fn sort(&mut self) {
        self.items
            .sort_by(|a, b| b.used.cmp(&a.used).then(b.id.cmp(&a.id)));
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        let ix = serde_json::json!({ "next": self.next, "items": self.items });
        hikari_px::paths::write_atomic(&self.dir.join("index.json"), &ix.to_string())?;
        if self.cleanup {
            self.remove_orphans();
            self.cleanup = false;
        }
        Ok(())
    }

    pub fn items(&self) -> &[Entry] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.items.iter().find(|e| e.id == id)
    }

    pub fn latest(&self) -> Option<&Entry> {
        self.items.first()
    }

    pub fn blob_path(&self, e: &Entry) -> Option<PathBuf> {
        e.blob.as_ref().map(|b| self.blobs.join(b))
    }

    /// записать скопированное или поднять такую же запись наверх; id записи
    pub fn add(&mut self, p: Prepared) -> u64 {
        if let Some(e) = self.items.iter_mut().find(|e| e.hash == p.hash) {
            e.used = e.used.max(p.at);
            e.secret |= p.secret;
            let id = e.id;
            self.sort();
            return id;
        }
        let id = self.next;
        self.next += 1;
        self.items.push(Entry {
            id,
            kind: p.kind,
            mime: p.mime,
            text: p.text,
            blob: p.blob,
            hash: p.hash,
            size: p.size,
            pinned: false,
            created: p.at,
            used: p.at,
            secret: p.secret,
        });
        self.sort();
        id
    }

    /// поднять наверх (скопировали из истории)
    pub fn touch(&mut self, id: u64) {
        if let Some(e) = self.items.iter_mut().find(|e| e.id == id) {
            e.used = now();
        }
        self.sort();
    }

    pub fn set_pinned(&mut self, id: u64, on: bool) {
        if let Some(e) = self.items.iter_mut().find(|e| e.id == id) {
            e.pinned = on;
        }
    }

    pub fn delete(&mut self, id: u64) {
        self.items.retain(|e| e.id != id);
        self.cleanup = true;
    }

    /// оставить limit последних незакреплённых
    pub fn trim(&mut self, limit: usize) {
        let mut n = 0;
        let before = self.items.len();
        self.items.retain(|e| {
            if e.pinned {
                return true;
            }
            n += 1;
            n <= limit
        });
        // смотреть папку стоит, только когда что-то ушло
        if self.items.len() != before {
            self.cleanup = true;
        }
    }

    /// убрать незакреплённые; all — всё
    pub fn clear(&mut self, all: bool) {
        self.items.retain(|e| !all && e.pinned);
        self.cleanup = true;
    }

    fn remove_orphans(&self) {
        let Ok(rd) = std::fs::read_dir(&self.blobs) else {
            return;
        };
        for entry in rd.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // prepare пишет файл раньше записи: свежие не трогать
            let fresh = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().map_or(true, |a| a.as_secs() < 60));
            if !fresh
                && !name.ends_with(".tmp")
                && !self.items.iter().any(|e| e.blob.as_deref() == Some(&*name))
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// полный текст записи (длинный — с диска)
    pub fn full_text(&self, e: &Entry) -> Option<String> {
        match (&e.blob, e.kind) {
            (Some(b), k) if k != Kind::Image => std::fs::read_to_string(self.blobs.join(b))
                .ok()
                .or_else(|| e.text.clone()),
            _ => e.text.clone(),
        }
    }

    /// что отдавать по каждому mime, когда запись копируют обратно
    pub fn payload(&self, e: &Entry) -> Option<Payload> {
        let text = |mimes: &[&str]| -> Option<Payload> {
            let data = Arc::new(self.full_text(e)?.into_bytes());
            Some(
                mimes
                    .iter()
                    .map(|m| (m.to_string(), data.clone()))
                    .collect(),
            )
        };
        match e.kind {
            Kind::Image => {
                let data = std::fs::read(self.blob_path(e)?).ok()?;
                let mut out = vec![(e.mime.clone(), Arc::new(data))];
                // многие программы берут только PNG: его — рядом с исходным форматом
                if e.mime != "image/png" {
                    if let Some(png) = to_png(&out[0].1) {
                        out.push(("image/png".into(), Arc::new(png)));
                    }
                }
                Some(out)
            }
            Kind::Files => text(&["text/uri-list", "text/plain;charset=utf-8", "text/plain"]),
            _ => text(&[
                "text/plain;charset=utf-8",
                "text/plain",
                "UTF8_STRING",
                "TEXT",
                "STRING",
            ]),
        }
    }

    // ── перенос из Vortex ───────────────────────────────────────────────────

    /// история Vortex через sqlite3 -json (своего SQLite в шелле нет); сколько перенесено
    fn import_vortex(&mut self) -> Option<usize> {
        let src = hikari_px::paths::data_dir().join("vortex");
        let db = src.join("history.db");
        if !db.exists() {
            return None;
        }
        let query = |cols: &str| -> Option<Vec<serde_json::Value>> {
            let out = std::process::Command::new("sqlite3")
                .arg("-readonly")
                .arg("-json")
                .arg(&db)
                .arg(format!("SELECT {cols} FROM items ORDER BY used DESC"))
                .stderr(std::process::Stdio::null())
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let t = String::from_utf8_lossy(&out.stdout);
            if t.trim().is_empty() {
                return Some(vec![]);
            }
            serde_json::from_str(&t).ok()
        };
        let base = "kind, mime, text, blob, pinned, created, used";
        let rows = query(&format!("{base}, secret")).or_else(|| query(base))?;
        let old_blobs = src.join("blobs");
        let mut n = 0;
        for r in rows.iter().rev() {
            let kind = Kind::parse(r["kind"].as_str().unwrap_or("text"));
            let mime = r["mime"].as_str().unwrap_or("text/plain").to_string();
            let created = r["created"].as_i64().unwrap_or(0);
            let used = r["used"].as_i64().unwrap_or(created);
            let pinned = r["pinned"].as_i64().unwrap_or(0) != 0;
            let secret = r["secret"].as_i64().unwrap_or(0) != 0;
            let (text, blob, h, size) = if kind == Kind::Image {
                let Some(name) = r["blob"].as_str() else {
                    continue;
                };
                let from = old_blobs.join(name);
                let Ok(data) = std::fs::read(&from) else {
                    continue;
                };
                let h = hash("image", &data);
                let to = self.blobs.join(&h);
                if !to.exists()
                    && std::fs::hard_link(&from, &to).is_err()
                    && std::fs::copy(&from, &to).is_err()
                {
                    continue;
                }
                (None, Some(h.clone()), h, data.len() as u64)
            } else {
                let Some(t) = r["text"].as_str() else {
                    continue;
                };
                if t.trim().is_empty() {
                    continue;
                }
                let h = hash(hash_kind(kind), t.as_bytes());
                match cut(t) {
                    Some(head) => {
                        let name = format!("{h}.txt");
                        if write_file(&self.blobs.join(&name), t.as_bytes()).is_err() {
                            continue;
                        }
                        (Some(head), Some(name), h, t.len() as u64)
                    }
                    None => (Some(t.to_string()), None, h, t.len() as u64),
                }
            };
            if self.items.iter().any(|e| e.hash == h) {
                continue;
            }
            let id = self.next;
            self.next += 1;
            self.items.push(Entry {
                id,
                kind,
                mime,
                text,
                blob,
                hash: h,
                size,
                pinned,
                created,
                used,
                secret,
            });
            n += 1;
        }
        self.sort();
        Some(n)
    }
}

/// картинку не в PNG — в PNG (для программ, что берут только его)
fn to_png(data: &[u8]) -> Option<Vec<u8>> {
    let img = hikari_px::icons::decode(data, 512 << 20)?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// пути файловой записи (text/uri-list)
pub fn file_paths(e: &Entry) -> Vec<String> {
    e.text
        .as_deref()
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|u| {
            hikari_px::icons::uri_path(u)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| u.to_string())
        })
        .collect()
}

// ── что за текст: цвет, символ, код или просто текст ────────────────────────

pub fn text_kind(text: &str) -> Kind {
    let t = text.trim();
    if is_color(t) {
        Kind::Color
    } else if t.graphemes(true).count() == 1 {
        Kind::Char
    } else if language(text).is_some() {
        Kind::Code
    } else {
        Kind::Text
    }
}

/// `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()/rgba()`, `hsl()/hsla()`
pub fn is_color(t: &str) -> bool {
    parse_color(t).is_some()
}

/// цвет из записи: r, g, b, a в 0..1
pub fn parse_color(t: &str) -> Option<[f32; 4]> {
    let t = t.trim();
    if let Some(hex) = t.strip_prefix('#') {
        if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let d: Vec<u32> = hex.chars().map(|c| c.to_digit(16).unwrap_or(0)).collect();
        let v: Vec<f32> = if hex.len() <= 4 {
            d.iter().map(|x| (x * 17) as f32 / 255.0).collect()
        } else {
            d.chunks(2)
                .map(|p| (p[0] * 16 + p[1]) as f32 / 255.0)
                .collect()
        };
        return Some([v[0], v[1], v[2], v.get(3).copied().unwrap_or(1.0)]);
    }
    let lower = t.to_ascii_lowercase();
    let (name, rest) = lower.split_once('(')?;
    let body = rest.strip_suffix(')')?;
    if !matches!(name, "rgb" | "rgba" | "hsl" | "hsla") {
        return None;
    }
    // и «10, 20, 30, 0.5», и «10 20 30 / 50%»
    let parts: Vec<&str> = body
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let num = |s: &str| -> Option<(f32, bool)> {
        match s.strip_suffix('%') {
            Some(p) => p
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| (v, true)),
            None => s
                .trim_end_matches("deg")
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| (v, false)),
        }
    };
    let alpha = match parts.get(3) {
        Some(s) => {
            let (v, pct) = num(s)?;
            (if pct { v / 100.0 } else { v }).clamp(0.0, 1.0)
        }
        None => 1.0,
    };
    if name.starts_with("rgb") {
        let ch = |s: &str| -> Option<f32> {
            let (v, pct) = num(s)?;
            Some((if pct { v / 100.0 } else { v / 255.0 }).clamp(0.0, 1.0))
        };
        return Some([ch(parts[0])?, ch(parts[1])?, ch(parts[2])?, alpha]);
    }
    let (h, _) = num(parts[0])?;
    let (s, sp) = num(parts[1])?;
    let (l, lp) = num(parts[2])?;
    if !sp || !lp {
        return None;
    }
    let (s, l) = ((s / 100.0).clamp(0.0, 1.0), (l / 100.0).clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hh = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hh % 2.0 - 1.0).abs());
    let (r, g, b) = match hh as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    Some([r + m, g + m, b + m, alpha])
}

/// язык фрагмента кода (для подписи «Код · rust»); проза и однострочники — None
pub fn language(text: &str) -> Option<&'static str> {
    let t = text.trim();
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return None;
    }
    // сначала то, что не спутать
    let first = lines[0].trim_start();
    if first.starts_with("#!") {
        return Some(match first {
            f if f.contains("python") => "python",
            f if f.contains("node") => "js",
            f if f.contains("fish") => "fish",
            _ => "sh",
        });
    }
    if (t.starts_with('{') && t.ends_with('}') || t.starts_with('[') && t.ends_with(']'))
        && lines.len() > 1
        && t.contains('"')
        && t.contains(':')
    {
        return Some("json");
    }
    if first.starts_with("<?xml") {
        return Some("xml");
    }
    if first.to_ascii_lowercase().starts_with("<!doctype html") || first.starts_with("<html") {
        return Some("html");
    }
    if lines.len() < 2 || !looks_like_code(&lines) {
        return None;
    }
    let has = |needles: &[&str]| needles.iter().filter(|n| t.contains(**n)).count();
    let scores = [
        (
            "rust",
            has(&[
                "fn ", "let mut ", "impl ", "pub fn", "::", "-> ", "&self", "use std", "println!",
                "match ",
            ]),
        ),
        (
            "python",
            has(&[
                "def ",
                "import ",
                "self.",
                "elif ",
                "print(",
                "__init__",
                " in range(",
                "None",
                "):\n",
            ]),
        ),
        (
            "js",
            has(&[
                "function ",
                "const ",
                "=> ",
                "console.log",
                "let ",
                "export ",
                "require(",
                "===",
                "document.",
            ]),
        ),
        (
            "typescript",
            has(&[
                "interface ",
                ": string",
                ": number",
                "export type",
                "readonly ",
            ]) * 2,
        ),
        (
            "c",
            has(&[
                "#include", "int main", "printf(", "->", "malloc(", "NULL", "void ",
            ]),
        ),
        (
            "cpp",
            has(&[
                "std::",
                "#include <iostream>",
                "template<",
                "nullptr",
                "cout <<",
                "namespace ",
            ]),
        ),
        (
            "go",
            has(&["package ", "func ", ":= ", "fmt.", "go func", "chan "]),
        ),
        (
            "java",
            has(&[
                "public class",
                "public static void",
                "System.out",
                "private ",
                "new ",
                "@Override",
            ]),
        ),
        (
            "sh",
            has(&[
                "echo ", "fi\n", "then\n", "$(", "${", "| grep", "sudo ", "export ",
            ]),
        ),
        (
            "css",
            has(&["{\n", "px;", "color:", "margin:", "padding:", "display:"]),
        ),
        (
            "sql",
            has(&[
                "SELECT ",
                "FROM ",
                "WHERE ",
                "INSERT INTO",
                "CREATE TABLE",
                "JOIN ",
            ]),
        ),
        (
            "lua",
            has(&["local ", "function ", "end\n", "then\n", "nil", "~="]),
        ),
        (
            "toml",
            has(&["[package]", "[dependencies]", " = \"", "\n["]),
        ),
        ("yaml", has(&[":\n  ", "- name:", "---\n"])),
        ("html", has(&["</div>", "<div", "</a>", "class=\"", "</p>"])),
    ];
    scores
        .iter()
        .filter(|(_, s)| *s >= 2)
        .max_by_key(|(_, s)| *s)
        .map(|(id, _)| *id)
        .or(Some("code"))
}

const BLOCK_WORDS: &[&str] = &[
    "def ", "class ", "if ", "elif ", "else", "for ", "while ", "try", "except", "with ",
];

fn is_list_item(s: &str) -> bool {
    s.starts_with("- ") || s.starts_with("* ") || s.starts_with("• ") || {
        let digits = s.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && s[digits..].starts_with(". ")
    }
}

/// общие для большинства языков приметы: скобки, точки с запятой, отступы, операторы
fn looks_like_code(lines: &[&str]) -> bool {
    let hits = lines
        .iter()
        .filter(|l| {
            let s = l.trim_end();
            let lead = l.len() - l.trim_start().len();
            s.ends_with(';')
                || s.ends_with('{')
                || s.ends_with('}')
                || s.ends_with(':') && (lead > 0 || s.contains('(') || BLOCK_WORDS.iter().any(|w| s.starts_with(w)))
                || s.ends_with(')') && s.contains('(')
                || s.trim_start().starts_with("//")
                || s.trim_start().starts_with("# ") && lead > 0
                // проза редко с отступом, кроме вложенных списков
                || lead >= 2 && !is_list_item(s.trim_start())
                || s.contains(" = ") && !s.contains(". ")
        })
        .count();
    hits * 2 >= lines.len()
}

// ── нечёткий поиск ──────────────────────────────────────────────────────────

/// записи под запрос, лучшие первыми; при равенстве — порядок истории
pub fn filter<'a>(items: impl Iterator<Item = &'a Entry>, query: &str) -> Vec<u64> {
    use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
    use nucleo_matcher::{Config, Matcher, Utf32Str};
    let query = query.trim();
    if query.is_empty() {
        return items.map(|e| e.id).collect();
    }
    let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buf = Vec::new();
    let mut scored: Vec<(u32, usize, u64)> = items
        .enumerate()
        .filter_map(|(i, e)| {
            let hay = match (&e.text, e.kind) {
                (Some(t), _) => t.clone(),
                // «картинка» находит картинки
                (None, Kind::Image) => format!("картинка image {}", e.mime),
                _ => String::new(),
            };
            let score = pattern.score(Utf32Str::new(&hay, &mut buf), &mut matcher)?;
            Some((score, i, e.id))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|s| s.2).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        for c in [
            "#fff",
            "#ff8800",
            "#ff880080",
            "rgb(10, 20, 30)",
            "rgba(10,20,30,0.5)",
            "hsl(120, 50%, 50%)",
            "rgb(10 20 30 / 50%)",
        ] {
            assert!(is_color(c), "{c}");
        }
        for c in [
            "#ggg",
            "rgb(",
            "red",
            "#12345",
            "rgb(a, b, c)",
            "hsl(1, 2, 3)",
        ] {
            assert!(!is_color(c), "{c}");
        }
        assert!(is_color("#f80c"), "4 digits is #rgba");
        let c = parse_color("hsl(120, 100%, 50%)").unwrap();
        assert!(c[0] < 0.01 && c[1] > 0.99 && c[2] < 0.01);
    }

    #[test]
    fn chars() {
        assert_eq!(text_kind("🤰"), Kind::Char);
        assert_eq!(text_kind(" A\n"), Kind::Char);
        assert_eq!(text_kind("👨‍👩‍👧"), Kind::Char);
        assert_eq!(text_kind("ab"), Kind::Text);
    }

    #[test]
    fn code() {
        assert_eq!(
            language("fn main() {\n    println!(\"hi\");\n}\n"),
            Some("rust")
        );
        assert_eq!(
            language("def f(x):\n    return x + 1\n\nprint(f(2))"),
            Some("python")
        );
        assert_eq!(language("#!/bin/bash\necho hi"), Some("sh"));
        assert_eq!(language("{\n  \"a\": 1\n}"), Some("json"));
        assert_eq!(
            language("#include <stdio.h>\nint main(void) {\n    printf(\"x\");\n    return 0;\n}"),
            Some("c")
        );
    }

    #[test]
    fn prose_is_not_code() {
        assert_eq!(
            language("Hello there.\nThis is a normal message, nothing more."),
            None
        );
        assert_eq!(language("cargo build --release"), None);
        assert_eq!(
            language("Список дел:\n- купить хлеб\n  - белый\n  - чёрный\n- позвонить"),
            None
        );
        assert_eq!(
            language("Первый абзац текста.\n\nВторой абзац (с пояснением).\nИ ещё строка."),
            None
        );
    }

    fn tmp() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("hikari-clip-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn broken_index_keeps_blobs() {
        let d = tempfile::tempdir().unwrap();
        let index = d.path().join("index.json");
        std::fs::write(&index, "{").unwrap();
        assert!(Store::open(d.path()).is_err());
        assert_eq!(std::fs::read_to_string(&index).unwrap(), "{");
        std::fs::remove_file(&index).unwrap();
        let mut s = Store::open(d.path()).unwrap();
        let blob = s.blobs().join("test");
        std::fs::File::create(&blob)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        std::fs::remove_file(&index).unwrap();
        std::fs::create_dir(&index).unwrap();
        s.clear(true);
        assert!(s.save().is_err());
        assert!(blob.exists());
        std::fs::remove_dir(&index).unwrap();
        s.save().unwrap();
        assert!(!blob.exists());
    }

    #[test]
    fn store_dedup_limit_pins() {
        let d = tmp();
        let mut s = Store::read(&d).unwrap();
        let _ = std::fs::create_dir_all(s.blobs());
        let b = s.blobs().to_path_buf();
        let p = |t: &str, at| {
            prepare(&b, "text/plain", t.as_bytes(), false, at)
                .unwrap()
                .unwrap()
        };
        let a = s.add(p("one", 1));
        s.add(p("two", 2));
        s.add(p("three", 3));
        assert_eq!(s.add(p("one", 4)), a, "same text is one item");
        assert_eq!(s.latest().unwrap().id, a);
        s.set_pinned(a, true);
        s.trim(1);
        assert_eq!(s.items().len(), 2, "pinned + 1 newest");
        s.clear(false);
        assert_eq!(s.items().len(), 1);
        assert!(s.items()[0].pinned);
        s.clear(true);
        assert!(s.items().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn long_text_goes_to_blob() {
        let d = tmp();
        let mut s = Store::read(&d).unwrap();
        let _ = std::fs::create_dir_all(s.blobs());
        let long = "ж".repeat(PREVIEW + 10);
        let id = s.add(
            prepare(s.blobs(), "text/plain", long.as_bytes(), false, 1)
                .unwrap()
                .unwrap(),
        );
        let e = s.get(id).unwrap().clone();
        assert_eq!(e.text.as_ref().unwrap().chars().count(), PREVIEW);
        assert_eq!(s.full_text(&e).unwrap(), long);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn links_are_text_files_are_files() {
        let b = std::env::temp_dir();
        let f = prepare(
            &b,
            "text/uri-list",
            b"file:///tmp/a\nfile:///tmp/b\n",
            false,
            1,
        )
        .unwrap()
        .unwrap();
        assert_eq!(f.kind, Kind::Files);
        let l = prepare(&b, "text/uri-list", b"https://example.org\n", false, 1)
            .unwrap()
            .unwrap();
        assert_ne!(l.kind, Kind::Files);
        assert!(prepare(&b, "text/plain", b"  \n", false, 1)
            .unwrap()
            .is_none());
    }

    #[test]
    fn fuzzy() {
        let e = |id, t: &str| Entry {
            id,
            kind: Kind::Text,
            mime: "text/plain".into(),
            text: Some(t.into()),
            blob: None,
            hash: id.to_string(),
            size: 0,
            pinned: false,
            created: 0,
            used: 0,
            secret: false,
        };
        let items = [
            e(1, "hello world"),
            e(2, "git commit -m fix"),
            e(3, "Привет, Мир"),
        ];
        assert_eq!(filter(items.iter(), "gtcmt").first(), Some(&2));
        assert_eq!(filter(items.iter(), "мир"), vec![3]);
        assert!(filter(items.iter(), "zzz").is_empty());
        assert_eq!(filter(items.iter(), "").len(), 3);
    }
}
