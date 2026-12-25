// Картинка из браузера, брошенная на хранилку (shelf.rs): файла за ней нет, его надо сделать.
// Браузеры отдают её по-разному: Firefox — временным файлом, который исчезнет сразу после броска,
// Chromium — самими байтами («application/octet-stream;name=…»), все — ссылкой и куском страницы с
// <img>. Берём готовое, а если его нет — качаем. У картинок поиска Google в ссылке есть адрес
// исходной: она лучше уменьшенной копии со страницы.
// Что пришло, решают первые байты, а не имя и не заголовки: страницу вместо картинки не сохраним.

use std::io::Read;
use std::path::{Path, PathBuf};

/// больше — не картинка из браузера
const MAX: u64 = 64 << 20;
/// страница или список ссылок
const MAX_TEXT: u64 = 16 << 20;
const URIS: &str = "text/uri-list";
const HTML: &str = "text/html";
/// ссылка и её название, UTF-16
const MOZ: &str = "text/x-moz-url";
const BYTES: &str = "application/octet-stream;name=";

/// чем из предложенного подтвердить бросок; None — ни файла, ни картинки. Одного text/html мало: с ним
/// тащат и выделенный текст
pub fn wanted(mimes: &[String]) -> Option<String> {
    let has = |f: &dyn Fn(&str) -> bool| mimes.iter().find(|m| f(m)).cloned();
    has(&|m| m == URIS)
        .or_else(|| has(&|m| m.starts_with(BYTES)))
        .or_else(|| has(&|m| m == MOZ))
        .or_else(|| has(&|m| m.starts_with("image/")))
}

/// Что бросили: файлы с диска — как есть, картинка из браузера — новым файлом в папке dir. `get` читает
/// вид данных у источника, `done` — больше ничего не понадобится, источник свободен. Долго: своя нить.
pub fn take(
    mimes: &[String],
    get: impl Fn(&str, u64) -> Vec<u8>,
    done: impl FnOnce(),
    dir: impl FnOnce() -> PathBuf,
) -> Result<Vec<PathBuf>, &'static str> {
    let has = |m: &str| mimes.iter().any(|x| x == m);
    let uris = if has(URIS) { String::from_utf8_lossy(&get(URIS, MAX_TEXT)).into_owned() } else { String::new() };
    let files = crate::fileops::parse_uri_list(&uris);
    let web = has(MOZ) || has(HTML);
    // временный файл браузера: сотрёт его он сам, как только узнает, что бросок принят
    let temp = files.first().filter(|p| web && files.len() == 1 && p.starts_with(std::env::temp_dir()));
    if !files.is_empty() && temp.is_none() {
        done();
        return Ok(files);
    }
    // готовые байты и имя к ним
    let mut ready = temp.and_then(|p| Some((hikari_px::paths::read_capped(p, MAX)?, p.to_string_lossy().into_owned())));
    if ready.is_none() {
        if let Some(m) = mimes.iter().find(|m| m.starts_with(BYTES)) {
            ready = Some((get(m, MAX), m[BYTES.len()..].trim_matches('"').to_string()));
        }
    }
    let html = if has(HTML) { text(&get(HTML, MAX_TEXT)) } else { String::new() };
    let mut links: Vec<String> = uris.lines().map(|l| l.trim().to_string()).filter(|l| !l.starts_with('#')).collect();
    if has(MOZ) {
        links.extend(text(&get(MOZ, MAX_TEXT)).lines().next().map(|l| l.trim().to_string()));
    }
    // крайний случай: картинка, пережатая самим браузером
    let ready = ready.filter(|r| kind(&r.0).is_some()).or_else(|| {
        let m = mimes.iter().find(|m| m.starts_with("image/"))?;
        Some((get(m, MAX), String::new())).filter(|r| kind(&r.0).is_some() && images(&html).is_empty())
    });
    done();

    let hrefs = attrs(&html, "a", "href");
    let full = links.iter().chain(&hrefs).find_map(|l| original(l));
    let found = full
        .and_then(|u| Some((fetch(&u)?, u)))
        .or(ready)
        .or_else(|| images(&html).iter().chain(&links).find_map(|u| Some((fetch(u)?, u.clone()))));
    let Some((bytes, name)) = found else {
        return Err("там нет картинки, или сайт её не отдал");
    };
    let ext = kind(&bytes).ok_or("там нет картинки, или сайт её не отдал")?;
    save(&dir(), &stem(&name), ext, &bytes).map(|p| vec![p]).ok_or("в эту папку не записать")
}

/// файл с новым именем: чужой не затереть
fn save(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Option<PathBuf> {
    use std::io::Write;
    let _ = std::fs::create_dir_all(dir);
    for i in 0..1000 {
        let name = if i == 0 { format!("{stem}.{ext}") } else { format!("{stem} ({i}).{ext}") };
        let p = dir.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                if f.write_all(bytes).is_ok() {
                    return Some(p);
                }
                let _ = std::fs::remove_file(&p);
                return None;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

/// картинка по адресу: https или прямо в нём (data:). None — не отдали или это не картинка
fn fetch(url: &str) -> Option<Vec<u8>> {
    let b = if let Some(d) = url.strip_prefix("data:image/") {
        let (head, d) = d.split_once(',')?;
        if !head.ends_with(";base64") {
            return None;
        }
        crate::bundle::unb64(&String::from_utf8_lossy(&unpct(d)))?
    } else {
        // к чужим сайтам — только https (proc::curl); http почти везде есть и по https
        let url = match url.strip_prefix("http://") {
            Some(rest) => format!("https://{rest}"),
            None => url.to_string(),
        };
        if !url.starts_with("https://") {
            return None;
        }
        let mut c = crate::proc::curl(60, MAX);
        c.args(["-fL", "--max-redirs", "5", "--", &url]);
        let c = crate::proc::owned(c.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()));
        let mut child = c.stdout(std::process::Stdio::piped()).spawn().ok()?;
        let mut b = vec![];
        // размер сервер мог и не назвать: потолок держим сами
        let read = child.stdout.take()?.take(MAX + 1).read_to_end(&mut b);
        if read.is_err() || b.len() as u64 > MAX {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        if !child.wait().ok()?.success() {
            return None;
        }
        b
    };
    kind(&b).map(|_| b)
}

/// формат по первым байтам
fn kind(b: &[u8]) -> Option<&'static str> {
    let brand = b.get(8..12).unwrap_or_default();
    if b.starts_with(b"\x89PNG\r\n") {
        return Some("png");
    }
    if b.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("jpg");
    }
    if b.starts_with(b"GIF8") {
        return Some("gif");
    }
    if b.starts_with(b"RIFF") && brand == b"WEBP" {
        return Some("webp");
    }
    if b.get(4..8) == Some(b"ftyp") {
        return match brand {
            b"avif" | b"avis" => Some("avif"),
            b"heic" | b"heix" | b"mif1" => Some("heic"),
            _ => None,
        };
    }
    if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        return Some("tiff");
    }
    // «BM» — слабая примета: сверяем и размер из заголовка
    if b.starts_with(b"BM") && b.get(2..6).is_some_and(|s| s == (b.len() as u32).to_le_bytes()) {
        return Some("bmp");
    }
    let head = String::from_utf8_lossy(&b[..b.len().min(1024)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    if head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg")) {
        return Some("svg");
    }
    None
}

/// картинка поиска Google: адрес исходной — в самой ссылке (imgres?imgurl=…)
fn original(link: &str) -> Option<String> {
    let (page, query) = link.split_once('?')?;
    if !page.ends_with("/imgres") {
        return None;
    }
    let v = query.split('&').find_map(|q| q.strip_prefix("imgurl="))?;
    Some(String::from_utf8_lossy(&unpct(v)).into_owned())
}

/// адреса картинок куска страницы
fn images(html: &str) -> Vec<String> {
    attrs(html, "img", "src")
}

/// значения атрибута у всех тегов с этим именем
fn attrs(html: &str, tag: &str, attr: &str) -> Vec<String> {
    let mut out = vec![];
    for part in html.split('<').skip(1) {
        let Some(rest) = part.get(..tag.len()).filter(|t| t.eq_ignore_ascii_case(tag)).map(|_| &part[tag.len()..]) else {
            continue;
        };
        if !rest.starts_with(|c: char| c.is_ascii_whitespace()) {
            continue;
        }
        let mut rest = rest.trim_start();
        // имя="значение" по одному: src нельзя искать подстрокой — есть и data-src
        while !rest.is_empty() && !rest.starts_with('>') {
            let end = rest.find(|c: char| c == '=' || c == '>' || c.is_ascii_whitespace()).unwrap_or(rest.len());
            let name = &rest[..end];
            rest = rest[end..].trim_start();
            let Some(v) = rest.strip_prefix('=').map(str::trim_start) else {
                if name.is_empty() {
                    break;
                }
                continue;
            };
            let (value, tail) = match v.chars().next() {
                Some(q @ ('"' | '\'')) => v[1..].split_once(q).unwrap_or((&v[1..], "")),
                _ => v.split_at(v.find(|c: char| c == '>' || c.is_ascii_whitespace()).unwrap_or(v.len())),
            };
            if name.eq_ignore_ascii_case(attr) {
                let u = value.trim().replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&");
                out.push(if u.starts_with("//") { format!("https:{u}") } else { u });
                break;
            }
            rest = tail.trim_start();
        }
    }
    out
}

/// текст от браузера: Firefox отдаёт часть видов в UTF-16
fn text(b: &[u8]) -> String {
    let wide = b.starts_with(&[0xff, 0xfe]) || (b.len() >= 4 && b[1] == 0 && b[3] == 0);
    if !wide {
        return String::from_utf8_lossy(b).into_owned();
    }
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&w).trim_start_matches('\u{feff}').into()
}

fn unpct(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// имя без расширения из адреса или пути: без косых черт, точек в начале и управляющих знаков
fn stem(from: &str) -> String {
    let path = if from.starts_with("data:") { "" } else { from.split(['?', '#']).next().unwrap_or("") };
    // у адреса без пути последнее слово — сам сайт
    let path = path.split_once("://").map_or(path, |(_, p)| p.split_once('/').map_or("", |x| x.1));
    let name = String::from_utf8_lossy(&unpct(path.rsplit('/').next().unwrap_or(""))).into_owned();
    let name = match name.rsplit_once('.') {
        // «фото.jpg» — но не «версия 2.0 финал»
        Some((a, e)) if !a.is_empty() && e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()) => a.to_string(),
        _ => name,
    };
    let name: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\')).take(80).collect();
    let name = name.trim().trim_start_matches('.').trim();
    if name.is_empty() { crate::i18n::tr("картинка").into() } else { name.into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    fn m(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    fn room(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hikari-web-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn selected_text_is_not_a_picture() {
        assert_eq!(wanted(&m(&["text/html", "text/plain"])), None);
        assert!(wanted(&m(&["text/html", "text/x-moz-url"])).is_some());
        assert!(wanted(&m(&["application/octet-stream;name=\"a.png\""])).is_some());
        assert_eq!(wanted(&m(&["image/png", "text/uri-list"])).unwrap(), URIS);
    }

    #[test]
    fn page_piece_gives_picture_addresses() {
        let h = "<a href='https://s.ru/p'><IMG alt=\"x > y\" data-src=\"no\" src=\"//s.ru/a.png?x=1&amp;y=2\"></a><image src=no><img src=b.gif>";
        assert_eq!(images(h), ["https://s.ru/a.png?x=1&y=2", "b.gif"]);
        assert_eq!(attrs(h, "a", "href"), ["https://s.ru/p"]);
        assert!(images("<img src=\"незакрыт").len() <= 1 && images("<img").is_empty() && images("<img =\">").is_empty());
        assert_eq!(
            original("https://www.google.com/imgres?q=%D0%BA&imgurl=https%3A%2F%2Fs.ru%2Fcat.jpg&w=1").unwrap(),
            "https://s.ru/cat.jpg"
        );
        assert!(original("https://s.ru/page?imgurl=x").is_none());
    }

    #[test]
    fn names_are_safe() {
        for (from, want) in [
            ("https://s.ru/i/%D0%BA%D0%BE%D1%82.jpg?w=1", "кот"),
            ("https://s.ru/i/%2e%2e%2f%2e%2e%2fetc%2fpasswd", "etcpasswd"),
            ("https://s.ru", "картинка"),
            ("https://s.ru/", "картинка"),
            ("data:image/png;base64,AA/BB", "картинка"),
            ("/tmp/dnd_file/версия 2.0 финал.png", "версия 2.0 финал"),
            (".png", "png"),
        ] {
            let s = stem(from);
            assert!(!s.contains('/') && !s.starts_with('.') && !s.is_empty(), "{from}: {s}");
            if want != "etcpasswd" {
                assert_eq!(s, crate::i18n::tr(want), "{from}");
            }
        }
        assert!(stem(&format!("https://s.ru/{}", "а".repeat(300))).len() < 200);
    }

    #[test]
    fn page_instead_of_picture_is_refused() {
        assert_eq!(kind(b"<!doctype html><html><svg></svg>"), None);
        assert_eq!(kind(b"BM - not a bitmap"), None);
        assert_eq!(kind(b""), None);
        assert_eq!(kind(b"<?xml version='1.0'?><svg xmlns='x'/>"), Some("svg"));
    }

    /// бросок целиком, без сети: байты, картинка внутри страницы, временный файл Firefox, просто файл
    #[test]
    fn every_browser_ends_with_a_file() {
        let d = room("take");
        let png = crate::bundle::unb64(PNG).unwrap();
        let temp = d.join("dnd_file");
        std::fs::create_dir_all(&temp).unwrap();
        let temp = temp.join("кот.png");
        std::fs::write(&temp, &png).unwrap();
        let uri = hikari_px::icons::file_uri(&temp);
        let moz: Vec<u8> = "https://s.ru/\nимя".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        let page = format!("<img src=\"data:image/png;base64,{PNG}\">");
        let out = d.join("out");
        let bytes = "application/octet-stream;name=\"кот.png\"";
        let run = |mimes: &[&str]| {
            let freed = Cell::new(false);
            let r = take(
                &m(mimes),
                |t, _| {
                    assert!(!freed.get(), "источник уже отпущен");
                    match t {
                        URIS => uri.clone().into_bytes(),
                        HTML => page.clone().into_bytes(),
                        MOZ => moz.clone(),
                        _ => png.clone(),
                    }
                },
                || freed.set(true),
                || out.clone(),
            );
            assert!(freed.get());
            r.unwrap()
        };
        assert_eq!(run(&[bytes, HTML]), [out.join("кот.png")]);
        // Firefox: временный файл — копией, и прежнюю не затирая
        assert_eq!(run(&[URIS, MOZ, HTML]), [out.join("кот (1).png")]);
        assert_eq!(std::fs::read(out.join("кот (1).png")).unwrap(), png);
        assert_eq!(run(&[HTML, "image/png"]), [out.join(format!("{}.png", crate::i18n::tr("картинка")))]);
        // из файлового менеджера тот же файл — ссылкой, как и раньше
        assert_eq!(run(&[URIS]), [temp.clone()]);
        let none = take(&m(&[HTML]), |_, _| b"<p>".to_vec(), || (), || out.clone());
        assert!(none.is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// живая сеть: HIKARI_WEB_IMG=адрес картинки, --ignored
    #[test]
    #[ignore]
    fn fetches_from_the_net() {
        let u = std::env::var("HIKARI_WEB_IMG").unwrap();
        let b = fetch(&u).expect("не скачалось");
        println!("{} байт, {:?}, {}", b.len(), kind(&b), stem(&u));
        assert!(fetch("https://example.com/").is_none(), "страница — не картинка");
    }
}
