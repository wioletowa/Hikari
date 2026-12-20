// Небольшие возможности протокола: заряд, «пинг», «найти телефон» и «найти этот компьютер», звонки,
// сигнал сети, буфер обмена, команды с телефона, громкость с телефона, файлы телефона (sftp через
// sshfs). И помощники для внешних программ: открыть, скопировать, есть ли программа.

use crate::hub::{Ev, Hub, Shown};
use crate::notify::Note;
use crate::proto::Packet;
use crate::{tf, tr};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

static BG: Mutex<Vec<Child>> = Mutex::new(Vec::new());

pub fn have(bin: &str) -> bool {
    hikari_px::paths::find_exe(bin).is_some()
}

/// подобрать завершившихся фоновых потомков, чтобы не копились зомби
pub fn reap_children() {
    if let Ok(mut v) = BG.lock() {
        v.retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_)) | Err(_)));
    }
}

/// запустить и сохранить дескриптор для управления (звонок «найти меня»)
pub fn spawn_keep(cmd: &mut Command) -> Option<Child> {
    use std::os::unix::process::CommandExt;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()
}

/// запустить и забыть: своя группа процессов, без терминала и stdin; зомби подбираются в reap_children
pub fn spawn(cmd: &mut Command) {
    if let Some(c) = spawn_keep(cmd) {
        if let Ok(mut v) = BG.lock() {
            v.retain_mut(|x| !matches!(x.try_wait(), Ok(Some(_)) | Err(_)));
            v.push(c);
        }
    }
}

/// вывод короткой команды (плееры, громкость): нет программы или ошибка — пусто
pub fn output(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .env("LC_ALL", "C")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

/// открыть присланный файл по кнопке «открыть»: то, что может само что-то запустить (ярлык .desktop,
/// скрипт, программа, страница, файл без расширения), не открывается, а показывается в папке —
/// имя вроде «счёт.pdf.desktop» не должно стать запуском по одному нажатию
pub fn open(p: &Path) {
    if runs_code(p) {
        return show_in_folder(p);
    }
    spawn(Command::new("xdg-open").arg(p));
}

/// открыть само, без нажатия (телефон попросил «открыть на компьютере», openReceived): только
/// картинки, видео, музыка и PDF, остальное ждёт кнопки в уведомлении
pub fn open_received(p: &Path) {
    if passive(p) {
        spawn(Command::new("xdg-open").arg(p));
    }
}

fn ext(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// файлы, что только показываются (их программы ничего не исполняют)
fn passive(p: &Path) -> bool {
    matches!(
        ext(p).as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "bmp"
            | "avif"
            | "heic"
            | "heif"
            | "tif"
            | "tiff"
            | "mp4"
            | "mkv"
            | "webm"
            | "mov"
            | "m4v"
            | "3gp"
            | "avi"
            | "mp3"
            | "ogg"
            | "oga"
            | "opus"
            | "flac"
            | "m4a"
            | "aac"
            | "wav"
            | "pdf"
    )
}

/// может ли файл при открытии что-то запустить: ярлыки, скрипты, программы, пакеты, страницы
/// (у них свой код и доступ к соседним файлам) и файлы без расширения (бинарник ELF)
fn runs_code(p: &Path) -> bool {
    let e = ext(p);
    e.is_empty()
        || matches!(
            e.as_str(),
            "desktop"
                | "sh"
                | "bash"
                | "zsh"
                | "fish"
                | "csh"
                | "ksh"
                | "command"
                | "py"
                | "pyc"
                | "pl"
                | "rb"
                | "php"
                | "lua"
                | "js"
                | "mjs"
                | "jar"
                | "appimage"
                | "run"
                | "bin"
                | "elf"
                | "so"
                | "exe"
                | "msi"
                | "bat"
                | "cmd"
                | "com"
                | "ps1"
                | "vbs"
                | "deb"
                | "rpm"
                | "flatpak"
                | "flatpakref"
                | "flatpakrepo"
                | "snap"
                | "html"
                | "htm"
                | "xhtml"
                | "shtml"
                | "svg"
                | "svgz"
                | "mht"
                | "mhtml"
                | "url"
                | "lnk"
                | "kdl"
                | "service"
                | "timer"
        )
}

/// ссылка, что можно открыть: только http(s), одной строкой без пробелов и управляющих знаков.
/// mailto: не берётся: у почтовых программ бывает `?attach=` — письмо с файлом этого компьютера
pub fn web_link(u: &str) -> Option<&str> {
    let u = u.trim();
    let head = |n: usize| u.as_bytes().get(..n).map(|b| b.to_ascii_lowercase());
    let web = head(8).as_deref() == Some(b"https://") || head(7).as_deref() == Some(b"http://");
    let ok = web && u.len() <= 8192 && !u.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then_some(u)
}

/// только ссылки из сети: присланное с телефона не запускает программы
pub fn open_url(u: &str) {
    if let Some(u) = web_link(u) {
        spawn(Command::new("xdg-open").arg(u));
    }
}

pub fn show_in_folder(p: &Path) {
    if let Some(d) = p.parent() {
        spawn(Command::new("xdg-open").arg(d));
    }
}

pub fn copy(text: &str) {
    use std::io::Write;
    let Ok(mut c) = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    if let Some(mut i) = c.stdin.take() {
        let _ = i.write_all(text.as_bytes());
    }
    let _ = std::thread::spawn(move || c.wait());
}

pub fn is_image(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif")
    )
}

/// ссылка ли это целиком (одна строка, http/https)
pub fn link_of(text: &str) -> Option<String> {
    web_link(text).map(String::from)
}

pub fn unmount(p: &Path) {
    for f in ["fusermount3", "fusermount"] {
        if have(f) {
            let _ = Command::new(f)
                .arg("-u")
                .arg("-z")
                .arg(p)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            break;
        }
    }
    let _ = std::fs::remove_dir(p);
}

/// звук «найди меня»: системный звонок, иначе колокольчик
fn ring_sound() -> Option<PathBuf> {
    let names = [
        "phone-incoming-call.oga",
        "alarm-clock-elapsed.oga",
        "bell.oga",
        "complete.oga",
    ];
    for d in hikari_px::paths::data_dirs() {
        for n in names {
            let p = d.join("sounds/freedesktop/stereo").join(n);
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

impl Hub {
    // ── заряд ────────────────────────────────────────────────────────────────

    pub fn on_battery(&mut self, id: &str, p: &Packet) {
        let charge = p.int("currentCharge").unwrap_or(-1);
        let charging = p.bool("isCharging");
        let low = self.cfg.low_battery as i64;
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        d.battery = (charge >= 0).then_some((charge.min(100), charging));
        let warn = low > 0 && charge >= 0 && charge <= low && !charging && !d.low_warned;
        if charging || charge > low + 5 {
            d.low_warned = false;
        }
        if warn {
            d.low_warned = true;
            let name = d.name.clone();
            self.nt.show(&Note {
                summary: &tf!(
                    "{}: заряд {}%",
                    "{}: battery at {}%",
                    "{}: bateria em {}%",
                    name,
                    charge
                ),
                body: &tr("пора поставить на зарядку"),
                icon: "battery-caution",
                ..Note::default()
            });
        }
        self.dirty = true;
    }

    /// заряд этого ноутбука — телефонам (у компьютера без батареи — ничего)
    pub fn send_battery(&mut self, force: bool) {
        if !self.cfg.send_battery {
            return;
        }
        let Some(b) = laptop_battery() else { return };
        if !force && self.last_battery == Some(b) {
            return;
        }
        self.last_battery = Some(b);
        let p = Packet::new(
            "kdeconnect.battery",
            json!({"currentCharge": b.0, "isCharging": b.1, "thresholdEvent": 0}),
        );
        for d in self
            .devs
            .values()
            .filter(|d| d.online() && self.paired(&d.id))
        {
            d.send(&p);
        }
    }

    // ── пинг и поиск ─────────────────────────────────────────────────────────

    pub fn on_ping(&mut self, id: &str, p: &Packet) {
        let name = self
            .devs
            .get(id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        let msg = p.str("message");
        self.nt.show(&Note {
            summary: &name,
            body: if msg.is_empty() { tr("пинг!") } else { msg },
            ..Note::default()
        });
    }

    pub fn poke(&mut self, id: &str, text: &str) -> Result<(), String> {
        let body = if text.is_empty() {
            json!({})
        } else {
            json!({"message": text})
        };
        self.devs
            .get(id)
            .filter(|d| d.send(&Packet::new("kdeconnect.ping", body)))
            .map(|_| ())
            .ok_or_else(|| tr("устройство этого не умеет").into())
    }

    /// телефон зазвонит, даже если он на беззвучном
    pub fn ring(&mut self, id: &str) -> Result<(), String> {
        self.devs
            .get(id)
            .filter(|d| d.send(&Packet::new("kdeconnect.findmyphone.request", json!({}))))
            .map(|_| ())
            .ok_or_else(|| tr("устройство этого не умеет").into())
    }

    /// телефон ищет этот компьютер: громкий звук, пока не нажмут «нашёл»
    pub fn on_find_me(&mut self, id: &str) {
        if !self.cfg.find_me || self.ringing.is_some() {
            return;
        }
        let name = self
            .devs
            .get(id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        if let Some(s) = ring_sound() {
            let player = if have("pw-play") { "pw-play" } else { "paplay" };
            let script =
                format!("for i in 1 2 3 4 5 6 7 8 9 10; do {player} \"$0\" || sleep 1; done");
            self.ringing = spawn_keep(Command::new("sh").arg("-c").arg(script).arg(s));
        }
        let n = self.nt.show(&Note {
            summary: &tf!(
                "{} ищет этот компьютер",
                "{} is looking for this computer",
                "{} está procurando este computador",
                name
            ),
            actions: vec![("found".into(), tr("нашёл").into())],
            urgency: 2,
            ..Note::default()
        });
        self.track_shown(n, Shown::Find);
    }

    pub fn stop_ringing(&mut self) {
        if let Some(mut c) = self.ringing.take() {
            // SAFETY: сигнал своей группе процессов (sh и плеер внутри)
            unsafe { libc::kill(-(c.id() as i32), libc::SIGTERM) };
            let _ = c.wait();
        }
    }

    // ── сеть телефона и звонки ───────────────────────────────────────────────

    pub fn on_signal(&mut self, id: &str, p: &Packet) {
        let best = p
            .body
            .get("signalStrengths")
            .and_then(|v| v.as_object())
            .and_then(|m| {
                m.values()
                    .filter_map(|s| {
                        Some((
                            s.get("networkType")?.as_str().unwrap_or("").to_string(),
                            crate::proto::int(s.get("signalStrength")?)?,
                        ))
                    })
                    .max_by_key(|s| s.1)
            });
        if let Some(d) = self.devs.get_mut(id) {
            d.signal = best;
            self.dirty = true;
        }
    }

    pub fn on_call(&mut self, id: &str, p: &Packet) {
        if !self.cfg.calls {
            return;
        }
        let ev = p.str("event").to_string();
        let who = [p.str("contactName"), p.str("phoneNumber")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
        let who = if who.is_empty() {
            tr("неизвестный номер").to_string()
        } else {
            who
        };
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        let name = d.name.clone();
        if p.bool("isCancel") {
            d.call = None;
            let n = std::mem::take(&mut d.call_note);
            self.nt.close(n);
            self.resume_after_call();
            self.dirty = true;
            return;
        }
        match ev.as_str() {
            "ringing" | "talking" => {
                d.call = Some((ev.clone(), who.clone()));
                if ev == "ringing" {
                    let old = d.call_note;
                    let n = self.nt.show(&Note {
                        summary: &tf!(
                            "{}: звонит {}",
                            "{}: {} is calling",
                            "{}: {} está ligando",
                            name,
                            who
                        ),
                        actions: vec![("mute".into(), tr("без звука").into())],
                        urgency: 2,
                        replaces: old,
                        icon: "call-start",
                        ..Note::default()
                    });
                    self.track_shown(n, Shown::Call(id.to_string()));
                    if let Some(d) = self.devs.get_mut(id) {
                        d.call_note = n;
                    }
                } else {
                    let n = d.call_note;
                    d.call_note = 0;
                    self.nt.close(n);
                }
                if self.cfg.pause_on_call {
                    self.pause_for_call();
                }
            }
            "missedCall" => {
                d.call = None;
                let n = std::mem::take(&mut d.call_note);
                self.nt.close(n);
                self.nt.show(&Note {
                    summary: &tf!(
                        "{}: пропущенный звонок",
                        "{}: missed call",
                        "{}: chamada perdida",
                        name
                    ),
                    body: &who,
                    icon: "call-missed",
                    ..Note::default()
                });
                self.resume_after_call();
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn pause_for_call(&mut self) {
        if !self.paused.is_empty() {
            return;
        }
        let playing: Vec<String> = output(
            "playerctl",
            &["-a", "-f", "{{playerInstance}} {{status}}", "metadata"],
        )
        .lines()
        .filter_map(|l| l.strip_suffix(" Playing").map(String::from))
        .collect();
        for p in &playing {
            spawn(Command::new("playerctl").args(["-p", p, "pause"]));
        }
        self.paused = playing;
    }

    fn resume_after_call(&mut self) {
        for p in std::mem::take(&mut self.paused) {
            spawn(Command::new("playerctl").args(["-p", &p, "play"]));
        }
    }

    // ── буфер обмена ─────────────────────────────────────────────────────────

    pub fn on_clip(&mut self, id: &str, p: &Packet) {
        if !self.cfg.clip_in {
            return;
        }
        let text = p.str("content").to_string();
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        if text.is_empty() || text == d.clip {
            return;
        }
        d.clip = text.clone();
        copy(&text);
    }

    /// clipOut: следить за буфером, пока на связи сопряжённое устройство, что его принимает
    pub fn clip_sync(&mut self) {
        let want = self.cfg.clip_out
            && have("wl-paste")
            && self
                .devs
                .values()
                .any(|d| d.online() && self.paired(&d.id) && d.peer.takes("kdeconnect.clipboard"));
        if want && self.clip_watch.is_none() {
            self.clip_watch = clip_watch(self.tx.clone());
        } else if !want {
            self.clip_watch = None;
        }
    }

    /// здесь скопировали: на все устройства, где буфер другой (своё же эхо с телефона не отправляется)
    pub fn local_clip(&mut self, text: String) {
        if !self.cfg.clip_out || text.is_empty() || text.len() > 1 << 20 {
            return;
        }
        let p = Packet::new("kdeconnect.clipboard", json!({"content": text}));
        let ids: Vec<String> = self
            .devs
            .values()
            .filter(|d| d.online() && self.paired(&d.id) && d.clip != text)
            .map(|d| d.id.clone())
            .collect();
        for id in ids {
            if let Some(d) = self.devs.get_mut(&id) {
                d.clip = text.clone();
                d.send(&p);
            }
        }
    }

    /// здешний буфер — на телефон (кнопка или клавиша)
    pub fn send_clip(&mut self, id: &str) -> Result<(), String> {
        let text = output("wl-paste", &["--no-newline", "--type", "text"]);
        if text.is_empty() {
            return Err(tr("в буфере обмена нет текста").into());
        }
        let Some(d) = self.devs.get_mut(id) else {
            return Err(tr("нет такого устройства").into());
        };
        d.clip = text.clone();
        d.send(&Packet::new(
            "kdeconnect.clipboard",
            json!({"content": text}),
        ))
        .then_some(())
        .ok_or_else(|| tr("устройство этого не умеет").into())
    }

    // ── громкость с телефона ─────────────────────────────────────────────────

    pub fn on_volume_request(&mut self, id: &str, p: &Packet) {
        if !self.cfg.volume_remote {
            return;
        }
        // имя выхода — то, что телефон получил от нас (pactl list sinks): «-…» стал бы ключом pactl
        // (`--server=` увёл бы его к чужому звуковому серверу), управляющие знаки в нём не бывают
        let name = p.str("name").to_string();
        if !name.is_empty()
            && !name.starts_with('-')
            && !name.chars().any(char::is_control)
            && name.len() <= 512
        {
            if let Some(v) = p.int("volume") {
                spawn(Command::new("pactl").args([
                    "set-sink-volume",
                    &name,
                    &v.clamp(0, 98304).to_string(),
                ]));
            }
            if p.has("muted") {
                spawn(Command::new("pactl").args([
                    "set-sink-mute",
                    &name,
                    if p.bool("muted") { "1" } else { "0" },
                ]));
            }
            if p.bool("enabled") {
                spawn(Command::new("pactl").args(["set-default-sink", &name]));
            }
        }
        // список (по просьбе или после изменения) собирается в своей нити: pactl не держит хаб
        let (tx, id) = (self.tx.clone(), id.to_string());
        let delay = if name.is_empty() { 0 } else { 150 };
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(delay));
            let _ = tx.send(Ev::Send(
                id,
                vec![Packet::new(
                    "kdeconnect.systemvolume",
                    json!({"sinkList": sinks()}),
                )],
            ));
        });
    }

    // ── файлы телефона ───────────────────────────────────────────────────────

    pub fn browse(&mut self, id: &str) -> Result<(), String> {
        if !have("sshfs") {
            return Err(tr("для файлов телефона нужен sshfs").into());
        }
        if !self.paired(id) {
            return Err(tr("нет такого устройства").into());
        }
        let Some(d) = self.devs.get_mut(id) else {
            return Err(tr("нет такого устройства").into());
        };
        if let Some(m) = &d.mount {
            show_folder(m);
            return Ok(());
        }
        if d.mounting.is_none() {
            if !d.send(&Packet::new(
                "kdeconnect.sftp.request",
                json!({"startBrowsing": true}),
            )) {
                return Err(tr("устройство этого не умеет").into());
            }
            d.browse_at = Some(std::time::Instant::now());
        }
        Ok(())
    }

    pub fn on_sftp(&mut self, id: &str, p: &Packet) {
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        // Ответ действителен только после недавнего запроса с этого компьютера.
        if !d
            .browse_at
            .take()
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(30))
        {
            return;
        }
        if p.has("errorMessage") {
            let (name, e) = (d.name.clone(), p.str("errorMessage").to_string());
            self.nt.show(&Note {
                summary: &tf!(
                    "{}: файлы не открыть",
                    "{}: files cannot be opened",
                    "{}: não é possível abrir os arquivos",
                    name
                ),
                body: &e,
                ..Note::default()
            });
            return;
        }
        if d.mounting.is_some() || d.mount.is_some() {
            return;
        }
        let Some(addr) = d.addr else { return };
        let (user, port, path) = (
            p.str("user").to_string(),
            p.int("port").unwrap_or(0),
            p.str("path").to_string(),
        );
        // имя входа и путь идут в одну строку sshfs «user@host:path»: без разделителей, ключей и
        // управляющих знаков; порт — настоящий
        let plain = |s: &str| !s.chars().any(char::is_control) && s.len() <= 1024;
        if user.is_empty()
            || !(1..=65535).contains(&port)
            || user.starts_with('-')
            || user.contains(['@', ':', '/', ' '])
            || !plain(&user)
            || !plain(&path)
        {
            return;
        }
        self.next_id += 1;
        let token = self.next_id;
        d.mounting = Some(token);
        let password = p.str("password").to_string();
        let first = p
            .strings("multiPaths")
            .into_iter()
            .next()
            .unwrap_or_else(|| path.clone());
        let at = mount_path(id, token);
        let (tx, id) = (self.tx.clone(), id.to_string());
        std::thread::spawn(move || {
            let r = mount(addr, port, &user, &path, password, &at).map(|_| {
                // папка, что показать, — внутри смонтированного телефона, не выше
                let sub = Path::new(&first)
                    .strip_prefix(&path)
                    .unwrap_or(Path::new(""));
                let root = at.canonicalize().unwrap_or_else(|_| at.clone());
                root.join(sub)
                    .canonicalize()
                    .ok()
                    .filter(|p| p.starts_with(&root))
                    .unwrap_or(root)
            });
            if let Err(e) = tx.send(Ev::Mount(id, token, r)) {
                if matches!(e.0, Ev::Mount(.., Ok(_))) {
                    unmount(&at);
                }
            }
        });
    }

    pub fn mounted(&mut self, id: &str, token: u64, r: Result<PathBuf, String>) {
        let root = mount_path(id, token);
        let Some(d) = self.devs.get_mut(id).filter(|d| d.mounting == Some(token)) else {
            if r.is_ok() {
                unmount(&root);
            }
            return;
        };
        d.mounting = None;
        match r {
            Ok(p) => {
                d.mount = Some(root);
                show_folder(&p);
            }
            Err(e) => {
                let name = self
                    .devs
                    .get(id)
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                self.nt.show(&Note {
                    summary: &tf!(
                        "{}: файлы не открыть",
                        "{}: files cannot be opened",
                        "{}: não é possível abrir os arquivos",
                        name
                    ),
                    body: &e,
                    ..Note::default()
                });
            }
        }
        self.dirty = true;
    }
}

fn mount_path(id: &str, token: u64) -> PathBuf {
    crate::ipc::run_dir()
        .join("hikari-connect")
        .join(format!("{id}-{}-{token}", std::process::id()))
}

fn show_folder(p: &Path) {
    spawn(Command::new("xdg-open").arg(p));
}

/// sshfs телефона: вход своим ключом (его знает телефон по сертификату) и паролем из пакета
fn mount(
    addr: std::net::IpAddr,
    port: i64,
    user: &str,
    path: &str,
    mut password: String,
    at: &Path,
) -> Result<(), String> {
    use std::io::Write;
    let _ = std::fs::create_dir_all(at);
    let _ = std::fs::set_permissions(
        at.parent().unwrap_or(at),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    );
    let host = if addr.is_ipv6() {
        format!("[{addr}]")
    } else {
        addr.to_string()
    };
    // SAFETY: getuid/getgid без аргументов
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let key = crate::trust::key_path();
    let spawn = Command::new("sshfs")
        .arg(format!("{user}@{host}:{path}"))
        .arg(at)
        .args(["-p", &port.to_string(), "-s", "-F", "/dev/null"])
        .arg("-o")
        .arg(format!("IdentityFile={}", key.display()))
        .args([
            "-o",
            "StrictHostKeyChecking=no",
            "-o",
            "UserKnownHostsFile=/dev/null",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ForwardX11=no",
            "-o",
            "PermitLocalCommand=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "reconnect",
            "-o",
            "ServerAliveInterval=30",
            "-o",
            "password_stdin",
        ])
        .arg("-o")
        .arg(format!("uid={uid},gid={gid}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut c = match spawn {
        Ok(c) => c,
        Err(e) => {
            hikari_px::ui::wipe(&mut password);
            return Err(e.to_string());
        }
    };
    if let Some(mut i) = c.stdin.take() {
        let _ = writeln!(i, "{password}");
    }
    hikari_px::ui::wipe(&mut password);
    let out = c.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let _ = std::fs::remove_dir(at);
        Err(String::from_utf8_lossy(&out.stderr)
            .lines()
            .last()
            .unwrap_or("sshfs failed")
            .to_string())
    }
}

/// выходы звука для телефона: имя, описание, громкость в единицах PulseAudio (65536 = 100 %)
fn sinks() -> Vec<Value> {
    let def = output("pactl", &["get-default-sink"]).trim().to_string();
    let v: Value = serde_json::from_str(&output("pactl", &["-f", "json", "list", "sinks"]))
        .unwrap_or(Value::Null);
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|s| {
                    let vol = s["volume"].as_object().map(|m| m.values().filter_map(|c| c["value"].as_i64()).max().unwrap_or(0)).unwrap_or(0);
                    let name = s["name"].as_str().unwrap_or("");
                    json!({"name": name, "description": s["description"].as_str().unwrap_or(name), "muted": s["mute"].as_bool().unwrap_or(false), "volume": vol, "maxVolume": 65536, "enabled": name == def})
                })
                .collect()
        })
        .unwrap_or_default()
}

/// заряд ноутбука: средний по батареям, заряжается ли
fn laptop_battery() -> Option<(i64, bool)> {
    let mut caps = vec![];
    let mut charging = false;
    for e in std::fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.starts_with("BAT") {
            continue;
        }
        let rd = |f: &str| {
            std::fs::read_to_string(e.path().join(f))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        if let Ok(c) = rd("capacity").parse::<i64>() {
            caps.push(c);
        }
        charging |= matches!(rd("status").as_str(), "Charging" | "Full");
    }
    (!caps.is_empty()).then(|| (caps.iter().sum::<i64>() / caps.len() as i64, charging))
}

/// файрвол закрыл порты KDE Connect: команда, что откроет (ufw — по его правилам, firewalld — всегда)
pub fn firewall_hint() -> Option<String> {
    let ufw_on = std::fs::read_to_string("/etc/ufw/ufw.conf").is_ok_and(|t| {
        t.lines()
            .any(|l| l.trim().eq_ignore_ascii_case("ENABLED=yes"))
    });
    if ufw_on {
        let rules = std::fs::read_to_string("/etc/ufw/user.rules").unwrap_or_default();
        if !ufw_opens(&rules, "udp", 1716) || !ufw_opens(&rules, "tcp", 1716) {
            return Some("sudo ufw allow 1714:1764/udp && sudo ufw allow 1714:1764/tcp".into());
        }
        return None;
    }
    if !hikari_px::paths::pids("firewalld", "").is_empty() {
        return Some(
            "sudo firewall-cmd --permanent --add-service=kdeconnect && sudo firewall-cmd --reload"
                .into(),
        );
    }
    None
}

/// есть ли в правилах ufw разрешение на этот порт (одиночный, диапазон a:b или список через запятую)
fn ufw_opens(rules: &str, proto: &str, port: u16) -> bool {
    rules
        .lines()
        .filter(|l| {
            l.starts_with("-A ufw-user-input")
                && l.contains("ACCEPT")
                && (!l.contains(" -p ") || l.contains(&format!("-p {proto}")))
        })
        .any(|l| {
            let mut w = l.split_whitespace();
            while let Some(t) = w.next() {
                if t == "--dport" || t == "--dports" {
                    let spec = w.next().unwrap_or("");
                    return spec.split(',').any(|s| match s.split_once(':') {
                        Some((a, b)) => {
                            a.parse::<u16>().is_ok_and(|a| a <= port)
                                && b.parse::<u16>().is_ok_and(|b| port <= b)
                        }
                        None => s.parse::<u16>() == Ok(port),
                    });
                }
            }
            false
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn ufw_rules() {
        let r = "-A ufw-user-input -p tcp --dport 22 -j ACCEPT\n-A ufw-user-input -p udp -m multiport --dports 1714:1764 -j ACCEPT\n";
        assert!(super::ufw_opens(r, "udp", 1716));
        assert!(!super::ufw_opens(r, "tcp", 1716));
        assert!(super::ufw_opens(
            "-A ufw-user-input -p tcp --dport 1716 -j ACCEPT",
            "tcp",
            1716
        ));
    }

    #[test]
    fn links_and_files() {
        use std::path::Path;
        assert_eq!(
            super::web_link(" https://example.org/a?b=1 "),
            Some("https://example.org/a?b=1")
        );
        assert_eq!(
            super::web_link("HTTP://Example.org"),
            Some("HTTP://Example.org")
        );
        assert_eq!(
            super::web_link("http://пример.рф"),
            Some("http://пример.рф")
        ); // i18n-ok
        for bad in [
            "mailto:a@b?attach=/home/u/.ssh/id_ed25519",
            "file:///etc/passwd",
            "steam://run/1",
            "https://a b",
            "https://a\nb",
            "javascript:alert(1)",
            "http:/",
        ] {
            assert_eq!(super::web_link(bad), None, "{bad}");
        }
        assert!(
            super::runs_code(Path::new("/d/счёт.pdf.desktop"))
                && super::runs_code(Path::new("/d/a.SH"))
                && super::runs_code(Path::new("/d/noext"))
        ); // i18n-ok
        assert!(
            !super::runs_code(Path::new("/d/a.pdf")) && !super::runs_code(Path::new("/d/a.docx"))
        );
        assert!(
            super::passive(Path::new("/d/IMG_1.JPG"))
                && !super::passive(Path::new("/d/a.docx"))
                && !super::passive(Path::new("/d/a.desktop"))
        );
    }
}

/// `wl-paste --watch`: при каждом новом тексте в буфере — он сам и ноль после (граница записей)
fn clip_watch(tx: std::sync::mpsc::Sender<Ev>) -> Option<crate::media::Watch> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    let mut c = Command::new("wl-paste")
        .args([
            "--type",
            "text",
            "--watch",
            "sh",
            "-c",
            "head -c 1048577; printf '\\0'",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let mut out = c.stdout.take()?;
    std::thread::Builder::new()
        .name("clipboard".into())
        .spawn(move || {
            let mut acc = Vec::new();
            let mut buf = [0u8; 8192];
            // первая запись — то, что в буфере уже было: её не шлём
            let mut first = true;
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 {
                    return;
                }
                for &b in &buf[..n] {
                    if b == 0 {
                        let text = String::from_utf8_lossy(&acc).to_string();
                        acc.clear();
                        if !std::mem::take(&mut first) && tx.send(Ev::LocalClip(text)).is_err() {
                            return;
                        }
                    } else if acc.len() <= 1 << 20 {
                        acc.push(b);
                    }
                }
            }
        })
        .ok()?;
    Some(crate::media::Watch::new(c))
}

/// Код, что служба не исполняет, — назад ядру: свой бинарь (hikari_px::shed_code) и OpenSSL (её открывает
/// dlopen, это 4–5 МБ, а нужна малая часть: рукопожатие и шифр). Только чтение и исполнение, не данные;
/// страницы, которые держит и другой процесс, ядро не трогает (MADV_PAGEOUT). Нужное вернётся при вызове
pub fn shed() {
    hikari_px::shed_code();
    let Ok(maps) = std::fs::read_to_string("/proc/self/maps") else {
        return;
    };
    for l in maps.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        let lib = f.get(5).and_then(|p| p.rsplit('/').next()).unwrap_or("");
        if f.len() < 6
            || !(lib.starts_with("libcrypto.so") || lib.starts_with("libssl.so"))
            || f[1].as_bytes().get(1) != Some(&b'-')
        {
            continue;
        }
        let Some((a, b)) = f[0].split_once('-') else {
            continue;
        };
        let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) else {
            continue;
        };
        if b > a {
            // SAFETY: madvise на страницы только для чтения своего же адресного пространства
            unsafe {
                libc::madvise(a as *mut libc::c_void, b - a, libc::MADV_PAGEOUT);
            }
        }
    }
    hikari_px::trim_heap();
}
