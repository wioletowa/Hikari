// Лог шелла: ~/.local/state/hikari/hikari.log. Обычно stderr шелла уходит в /dev/null, и причину
// сбоя взять негде. Пишут сюда `logln!` и паники; больше LIMIT — файл становится .old (один).
// Лог выкладывают в чужие руки: содержимому буфера, запросам, уведомлениям, заголовкам окон тут
// не место, домашняя папка заменяется на ~.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const LIMIT: u64 = 512 * 1024;
/// строка длиннее обрезается: плагин или ошибка разбора могут выдать целый файл
const LINE: usize = 600;
const STOPPED: &str = "stopped";

struct Log {
    path: PathBuf,
    file: File,
    size: u64,
    home: String,
    last: String,
    again: u32,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// строка в лог шелла и в stderr; до `init` (команды `hikari …`) — только в stderr
#[macro_export]
macro_rules! logln {
    ($($a:tt)*) => { $crate::log::line(&format!($($a)*)) };
}

pub fn path() -> PathBuf {
    crate::paths::state_dir().join("hikari.log")
}

/// начать писать: шапка запуска и перехват паник. Не открылся файл — шелл работает без лога
pub fn init(head: &str) {
    let home = crate::paths::home().display().to_string();
    let Ok(mut log) = Log::open(path(), home) else { return };
    // без строки «stopped» прошлый запуск упал, был убит или сеанс закрылся вместе с ним
    let cut = log.size > 0 && !tail_of(&log.path, 1).trim_end().ends_with(STOPPED);
    if cut {
        log.put("previous run ended without a clean stop");
    }
    log.put(&format!("── {head}"));
    *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(log);
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        let msg = i
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| i.payload().downcast_ref::<String>().map(|s| s.as_str()))
            .unwrap_or("?");
        let at = i.location().map(|l| l.to_string()).unwrap_or_default();
        let th = std::thread::current();
        write(&format!("PANIC in {} at {at}: {}", th.name().unwrap_or("?"), no_quote(msg)));
        prev(i);
    }));
}

/// шелл выходит сам
pub fn stop() {
    write(STOPPED);
}

pub fn line(s: &str) {
    // stderr может быть закрыт: eprintln! на этом паникует
    let _ = writeln!(std::io::stderr(), "{s}");
    write(s);
}

fn write(s: &str) {
    if let Some(l) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        l.put(s);
    }
}

/// последние n строк, с прошлым файлом, если в новом их мало
pub fn tail(n: usize) -> String {
    let p = path();
    let new = tail_of(&p, n);
    let have = new.lines().count();
    if have >= n {
        return new;
    }
    tail_of(&old(&p), n - have) + &new
}

fn old(p: &Path) -> PathBuf {
    p.with_extension("log.old")
}

fn tail_of(p: &Path, n: usize) -> String {
    let mut b = vec![];
    if File::open(p).and_then(|mut f| f.read_to_end(&mut b)).is_err() {
        return String::new();
    }
    let s = String::from_utf8_lossy(&b);
    let skip = s.lines().count().saturating_sub(n);
    s.lines().skip(skip).fold(String::new(), |a, l| a + l + "\n")
}

/// в прежних версиях Rust паника на срезе строки цитирует саму строку (`…` в конце), а в ней
/// бывает что угодно
fn no_quote(msg: &str) -> &str {
    let text = ["byte index", "char boundary", "out of bounds of `", "begin <= end"];
    if text.iter().any(|k| msg.contains(k)) {
        msg.split('`').next().unwrap_or("").trim_end()
    } else {
        msg
    }
}

impl Log {
    fn open(path: PathBuf, home: String) -> std::io::Result<Log> {
        let mut file = OpenOptions::new().append(true).create(true).mode(0o600).open(&path)?;
        let size = file.seek(SeekFrom::End(0))?;
        Ok(Log { path, file, size, home, last: String::new(), again: 0 })
    }

    fn put(&mut self, s: &str) {
        let mut s = s.trim_end().replace('\n', " ⏎ ");
        if self.home.len() > 1 {
            s = s.replace(&self.home, "~");
        }
        if s.chars().count() > LINE {
            s = s.chars().take(LINE).collect::<String>() + "…";
        }
        // одно и то же подряд (обрыв связи раз в секунду) — счётчиком, на 10, 100, 1000-й раз
        if s == self.last {
            self.again += 1;
            if self.again >= 10 && 10u32.pow(self.again.ilog10()) == self.again {
                self.raw(&format!("(same line ×{})", self.again));
            }
            return;
        }
        if self.again > 0 {
            let n = self.again;
            self.raw(&format!("(same line ×{n} in total)"));
        }
        self.again = 0;
        self.raw(&s);
        self.last = s;
    }

    fn raw(&mut self, s: &str) {
        if self.size > LIMIT && std::fs::rename(&self.path, old(&self.path)).is_ok() {
            if let Ok(n) = Log::open(self.path.clone(), String::new()) {
                (self.file, self.size) = (n.file, n.size);
            }
        }
        let t = crate::time::local_now();
        let l = format!(
            "{}-{:02}-{:02} {:02}:{:02}:{:02} {s}\n",
            t.year, t.mon, t.day, t.hour, t.min, t.sec
        );
        // одним write: строка не рвётся, даже если шелл тут же упадёт
        if self.file.write_all(l.as_bytes()).is_ok() {
            self.size += l.len() as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_repeats_hides_home_and_rotates() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("hikari.log");
        let mut l = Log::open(p.clone(), "/home/me".into()).unwrap();
        for _ in 0..25 {
            l.put("cannot read /home/me/x\nsecond");
        }
        l.put("other");
        let s = std::fs::read_to_string(&p).unwrap();
        let v: Vec<&str> = s.lines().map(|l| &l[20..]).collect();
        assert_eq!(v, ["cannot read ~/x ⏎ second", "(same line ×10)", "(same line ×24 in total)", "other"]);
        l.put(&"я".repeat(5000));
        assert_eq!(tail_of(&p, 1).chars().count(), 20 + LINE + 2);
        for i in 0..2000 {
            l.put(&format!("{i} {}", "x".repeat(500)));
        }
        let len = |p: &Path| std::fs::metadata(p).unwrap().len();
        assert!(len(&p) <= LIMIT + 1024 && len(&old(&p)) <= LIMIT + 1024);
        assert!(tail_of(&p, 1).contains("1999 "));
    }

    #[test]
    fn panic_text_does_not_quote_strings() {
        // так пишут прежние версии Rust; новая строку уже не цитирует
        let m = "byte index 1 is not a char boundary; it is inside 'п' (bytes 0..2) of `пароль`";
        assert!(!no_quote(m).contains("пароль"));
        assert_eq!(no_quote("called `Option::unwrap()` on a `None` value"), "called `Option::unwrap()` on a `None` value");
    }
}
