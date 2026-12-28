// «Обновление»: шелл обновляет себя с GitHub без терминала. Своя копия репозитория в
// ~/.cache/hikari/src (рабочую папку разработчика не трогает), сборка — его же install.sh
// --no-install с выбранными модулями и компоновщиком, установка — сюда, на место работающего
// бинарника, старый остаётся рядом (hikari.old: «вернуть прошлую версию»).
//
// Проверка: канал «релизы» — теги vX.Y.Z новее этой версии; канал «main» — последний коммит main
// не тот, из которого собран шелл (build.rs → HIKARI_COMMIT). Сама — раз в день или только по кнопке.
// Сборка идёт в фоне: строки лога — во вкладке, задача — в модуле «задачи» бара, конец — уведомление
// и через 10 с перезапуск (если не выключен).

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

pub const REPO: &str = "https://github.com/wioletowa/Hikari.git";
/// коммит сборки (build.rs); пусто — собран не из git
pub const COMMIT: &str = env!("HIKARI_COMMIT");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// после удачной установки — столько ждём и перезапускаемся
const RESTART_IN: Duration = Duration::from_secs(10);
/// строк лога в памяти
const LOG_MAX: usize = 600;

/// модули, которые включает кнопка «all» и install.sh --all: все, кроме вентилятора
pub fn in_all() -> impl Iterator<Item = &'static str> {
    MODS.iter().map(|m| m.0).filter(|m| *m != "fan")
}

/// модули сборки (фичи Cargo, флаги install.sh): ключ и подпись
pub const MODS: &[(&str, &str)] = &[
    ("launcher", "лаунчер"),
    ("clipboard", "буфер обмена"),
    ("snap", "скриншоты"),
    ("desktop", "значки на столе"),
    ("weather", "эффекты обоев"),
    ("wallhaven", "Wallhaven"),
    ("privacy", "приватность окон"),
    ("recolor", "цвет папок"),
    ("fan", "вентилятор"),
];

pub const WMS: &[(&str, &str)] = &[
    ("niri", "niri"),
    ("sway", "sway"),
    ("hyprland", "Hyprland"),
    ("umbriel", "umbriel"),
    ("labwc", "labwc"),
];

/// с какими модулями собран этот шелл
fn built_mods() -> Vec<&'static str> {
    [
        ("launcher", cfg!(feature = "launcher")),
        ("clipboard", cfg!(feature = "clipboard")),
        ("snap", cfg!(feature = "snap")),
        ("desktop", cfg!(feature = "desktop")),
        ("weather", cfg!(feature = "weather")),
        ("wallhaven", cfg!(feature = "wallhaven")),
        ("privacy", cfg!(feature = "privacy")),
        ("recolor", cfg!(feature = "recolor")),
        ("fan", cfg!(feature = "fan")),
    ]
    .into_iter()
    .filter(|m| m.1)
    .map(|m| m.0)
    .collect()
}

pub(crate) fn built_wm() -> &'static str {
    use crate::features::*;
    if SWAY {
        "sway"
    } else if HYPRLAND {
        "hyprland"
    } else if UMBRIEL {
        "umbriel"
    } else if LABWC {
        "labwc"
    } else {
        "niri"
    }
}

enum Line {
    Out(String),
    /// сборка кончилась: код выхода (None — убита)
    Exit(Option<i32>),
}

pub struct Upd {
    /// выбор во вкладке; по умолчанию — как собран этот шелл
    pub mods: Vec<&'static str>,
    pub wm: &'static str,
    /// идёт проверка
    check: Option<Receiver<Result<Option<String>, String>>>,
    /// нашлось: «v0.3.0» или «main 1a2b3c4»
    pub avail: Option<String>,
    /// итог последней проверки
    pub status: String,
    rx: Option<Receiver<Line>>,
    pub pid: u32,
    /// готовый бинарник идущей сборки
    built: PathBuf,
    pub log: Vec<String>,
    pub started: Option<Instant>,
    pub took: Option<Duration>,
    /// чем кончилась сборка и установка: Ok — куда поставили, Err — что не так
    pub result: Option<Result<PathBuf, String>>,
    pub restart_at: Option<Instant>,
    /// задача для модуля «задачи» бара
    pub job: Option<crate::jobs::Job>,
    compiled: u32,
    total: u32,
    /// листание лога вверх от хвоста, строк
    pub scroll: i32,
}

impl Default for Upd {
    fn default() -> Self {
        Upd {
            mods: built_mods(),
            wm: built_wm(),
            check: None,
            avail: None,
            status: String::new(),
            rx: None,
            pid: 0,
            built: PathBuf::new(),
            log: vec![],
            started: None,
            took: None,
            result: None,
            restart_at: None,
            job: None,
            compiled: 0,
            total: 0,
            scroll: 0,
        }
    }
}

impl Upd {
    pub fn building(&self) -> bool {
        self.rx.is_some()
    }
    pub fn checking(&self) -> bool {
        self.check.is_some()
    }
    /// нужны частые кадры: сборка, проверка или отсчёт до перезапуска
    pub fn busy(&self) -> bool {
        self.building() || self.checking() || self.restart_at.is_some()
    }
}

/// сколько потоков даёт ползунок «потоки сборки»: 1, половина ядер, все
pub fn threads(level: u8) -> usize {
    let n = std::thread::available_parallelism().map_or(1, |n| n.get());
    match level {
        1 => 1,
        2 => (n / 2).max(1),
        _ => n,
    }
}

fn src_dir() -> PathBuf {
    hikari_px::paths::cache_dir().join("hikari/src")
}

/// папка локальной сборки: из настроек или та, из которой собран этот шелл
pub fn local_dir(set: &crate::config::Settings) -> Option<PathBuf> {
    let own = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let d = match set.upd_dir.trim() {
        "" => own,
        s => match s.strip_prefix("~/") {
            Some(rest) => PathBuf::from(std::env::var_os("HOME")?).join(rest),
            None => PathBuf::from(s),
        },
    };
    (d.join("install.sh").is_file() && d.join("Cargo.toml").is_file()).then_some(d)
}

/// что лежит в папке: «main 1a2b3c4, изменено файлов: 5»
fn probe_local(dir: &std::path::Path) -> Result<Option<String>, String> {
    let d = dir.to_string_lossy();
    let head = git(&["-C", &d, "log", "-1", "--format=%h"])?;
    let branch = git(&["-C", &d, "rev-parse", "--abbrev-ref", "HEAD"])?;
    let n = git(&["-C", &d, "status", "--porcelain"])?.lines().count();
    let v = format!("{} {}", branch.trim(), head.trim());
    Ok(Some(if n > 0 {
        crate::tf!("{}, изменено файлов: {}", "{}, files changed: {}", v, n)
    } else {
        v
    }))
}

/// куда ставить: на место работающего бинарника; запущен из target/ (разработка) — ~/.local/bin
pub fn install_path() -> PathBuf {
    // песочница (nest.sh) ставит в свою папку — не на место настоящего шелла
    if let Some(p) = std::env::var_os("HIKARI_PREFIX").filter(|p| !p.is_empty()) {
        return PathBuf::from(p).join("hikari");
    }
    let me = hikari_px::paths::self_exe();
    if me.components().any(|c| c.as_os_str() == "target") || !me.is_absolute() {
        hikari_px::paths::home().join(".local/bin/hikari")
    } else {
        main_name(me)
    }
}

/// после отката процесс ещё числится за hikari.old: ставить и перезапускать всё равно `hikari` рядом,
/// иначе новая сборка затёрла бы запасную копию, а сам бинарник остался бы прежним
fn main_name(me: PathBuf) -> PathBuf {
    if me.file_name().is_some_and(|n| n == "hikari.old") {
        me.with_file_name("hikari")
    } else {
        me
    }
}

fn old_path() -> PathBuf {
    install_path().with_file_name("hikari.old")
}

pub fn can_rollback() -> bool {
    old_path().is_file()
}

fn ver(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

fn git(args: &[&str]) -> Result<String, String> {
    let o = std::process::Command::new("git")
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| crate::tf!("нет git: {}", "git is missing: {}", e))?;
    if !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr);
        return Err(e.lines().last().unwrap_or("git").trim().to_string());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// что новее на GitHub (в нити): None — ничего
fn probe(main: bool) -> Result<Option<String>, String> {
    if main {
        let out = git(&["ls-remote", REPO, "refs/heads/main"])?;
        let head = out.split_whitespace().next().unwrap_or("").to_string();
        if head.is_empty() {
            return Err("main не найден".into());
        }
        Ok((head != COMMIT).then(|| format!("main {}", &head[..7.min(head.len())])))
    } else {
        let out = git(&["ls-remote", "--tags", "--refs", REPO])?;
        let me = ver(VERSION).unwrap_or_default();
        let best = out
            .lines()
            .filter_map(|l| l.split("refs/tags/").nth(1))
            .filter_map(|t| ver(t).map(|v| (v, t.trim().to_string())))
            .max_by_key(|x| x.0);
        Ok(best.filter(|b| b.0 > me).map(|b| b.1))
    }
}

/// сборка: копия репозитория, нужная версия, install.sh --no-install с флагами
const SCRIPT: &str = r#"exec 2>&1
src="$1"; url="$2"; refs="$3"; shift 3
command -v cargo >/dev/null || { echo "cargo не найден: нужен Rust (https://rustup.rs)"; exit 3; }
command -v git >/dev/null || { echo "git не найден"; exit 4; }
if [ -d "$src/.git" ]; then
    echo "git fetch $url"
    git -C "$src" fetch -q --tags --force origin || exit 1
else
    echo "git clone $url"
    mkdir -p "$(dirname "$src")"
    git clone -q "$url" "$src" || exit 1
fi
ok=""
for r in $refs; do
    if git -C "$src" checkout -q -f --detach "$r" 2>/dev/null; then ok="$r"; break; fi
done
[ -n "$ok" ] || { echo "нет такой версии: $refs"; exit 1; }
echo "версия: $(git -C "$src" log -1 --format='%h %s')"
cd "$src" || exit 1
export CARGO_TERM_COLOR=never CARGO_TERM_PROGRESS_WHEN=never
exec ./install.sh --no-install "$@"
"#;

/// сборка прямо в папке, со всем незакоммиченным: git не трогает, ничего не скачивает
const LOCAL: &str = r#"exec 2>&1
src="$1"; fast="$2"; features="$3"; shift 3
command -v cargo >/dev/null || { echo "cargo не найден: нужен Rust (https://rustup.rs)"; exit 3; }
cd "$src" || exit 1
export CARGO_TERM_COLOR=never CARGO_TERM_PROGRESS_WHEN=never
if [ "$fast" = 1 ]; then
    exec cargo build --features "$features"
fi
exec ./install.sh --no-install "$@"
"#;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// mm:ss
fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

impl App {
    pub fn upd_check(&mut self) {
        if self.st.upd.checking() {
            return;
        }
        let main = self.st.set.upd_channel == "main";
        let local = (self.st.set.upd_channel == "local").then(|| local_dir(&self.st.set));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(match local {
                Some(Some(d)) => probe_local(&d),
                Some(None) => Err(crate::i18n::select("нет папки с исходниками", "no source folder").into()),
                None => probe(main),
            });
        });
        self.st.upd.check = Some(rx);
        self.st.set.upd_last = unix_now();
        self.settings_changed();
    }

    /// собрать и поставить: найденное обновление или (rebuild) ту же версию с другим выбором
    pub fn upd_build(&mut self, rebuild: bool) {
        if self.st.upd.building() {
            return;
        }
        let local = self.st.set.upd_channel == "local" && !rebuild;
        let folder = if local { local_dir(&self.st.set) } else { None };
        if local && folder.is_none() {
            self.st.upd.status =
                crate::i18n::select("нет папки с исходниками", "no source folder").into();
            return;
        }
        let u = &self.st.upd;
        let refs = if local {
            "local".to_string()
        } else if rebuild {
            [COMMIT.to_string(), format!("v{VERSION}"), "origin/main".into()]
                .into_iter()
                .filter(|r| !r.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            match &u.avail {
                Some(a) if a.starts_with("main") => "origin/main".into(),
                Some(tag) => tag.clone(),
                None => return,
            }
        };
        let mut flags: Vec<String> = vec![];
        if u.wm != "niri" {
            flags.push(format!("--{}", u.wm));
        }
        // всегда по одному флагу: --all не включает fan
        flags.extend(u.mods.iter().map(|m| format!("--{m}")));
        let src = folder.clone().unwrap_or_else(src_dir);
        let fast = local && self.st.set.upd_fast;
        let features = u
            .mods
            .iter()
            .copied()
            .chain((u.wm != "niri").then_some(u.wm))
            .collect::<Vec<_>>()
            .join(",");
        let level = self.st.set.upd_threads;
        let mut cmd = std::process::Command::new("sh");
        // через окружение, не флагом: старый install.sh (откат, прошлый тег) флага не знает.
        // 1 — профиль как в Cargo.toml (fat LTO); иначе thin LTO и потоки по ползунку,
        // codegen-units постоянный — чтобы бинарник не зависел от числа ядер
        if fast {
            cmd.env("CARGO_BUILD_JOBS", threads(level).to_string());
        } else if level >= 2 {
            cmd.env("CARGO_PROFILE_RELEASE_LTO", "thin")
                .env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "16")
                .env("CARGO_BUILD_JOBS", threads(level).to_string());
        }
        if local {
            cmd.arg("-c")
                .arg(LOCAL)
                .arg("sh")
                .arg(&src)
                .arg(if fast { "1" } else { "0" })
                .arg(&features);
        } else {
            cmd.arg("-c").arg(SCRIPT).arg("sh").arg(&src).arg(REPO).arg(&refs);
        }
        cmd.args(&flags)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        // своя группа: «остановить» гасит и cargo со всеми rustc
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
        let u = &mut self.st.upd;
        u.log.clear();
        u.scroll = 0;
        u.result = None;
        u.restart_at = None;
        u.took = None;
        u.compiled = 0;
        // сколько единиц соберёт cargo: примерно все пакеты из Cargo.lock
        u.total = std::fs::read_to_string(src.join("Cargo.lock"))
            .map(|t| t.matches("[[package]]").count() as u32)
            .unwrap_or(0);
        u.built = src.join(if fast { "target/debug/hikari" } else { "target/release/hikari" });
        u.log.push(if fast {
            format!("$ cargo build --features {features}   ({})", src.display())
        } else { format!(
            "$ install.sh --no-install {}   ({}, {})",
            flags.join(" "),
            refs.split(' ').next().unwrap_or(""),
            if level >= 2 {
                format!("thin LTO, -j {}", threads(level))
            } else {
                "fat LTO".into()
            }
        )});
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                u.result = Some(Err(e.to_string()));
                return;
            }
        };
        let pid = child.id();
        let out = child.stdout.take();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if let Some(out) = out {
                for l in std::io::BufReader::new(out).lines() {
                    let Ok(l) = l else { break };
                    // git и cargo рисуют прогресс через \r — берём последнее состояние
                    let l = l.rsplit('\r').next().unwrap_or("").to_string();
                    if tx.send(Line::Out(l)).is_err() {
                        break;
                    }
                }
            }
            let code = child.wait().ok().and_then(|s| s.code());
            let _ = tx.send(Line::Exit(code));
        });
        u.rx = Some(rx);
        u.pid = pid;
        u.started = Some(Instant::now());
        u.job = Some(crate::jobs::Job {
            key: "upd".into(),
            kind: crate::jobs::Kind::Build,
            name: crate::i18n::select("сборка hikari", "building hikari").into(),
            detail: String::new(),
            pid,
            chain: vec![pid],
            start: unix_now(),
            progress: None,
            file: None,
        });
        self.dirty(&SKind::Bar);
    }

    pub fn upd_stop(&mut self) {
        if self.st.upd.building() && self.st.upd.pid > 0 {
            unsafe { libc::kill(-(self.st.upd.pid as i32), libc::SIGTERM) };
        }
    }

    pub fn upd_restart(&mut self) {
        self.restart_exe = Some(install_path());
        self.restart = true;
    }

    /// вернуть прошлую версию: поменять местами с hikari.old и перезапуститься
    pub fn upd_rollback(&mut self) {
        let (cur, old) = (install_path(), old_path());
        let tmp = cur.with_file_name("hikari.swap");
        let r = std::fs::rename(&cur, &tmp)
            .and_then(|_| std::fs::rename(&old, &cur))
            .and_then(|_| std::fs::rename(&tmp, &old));
        match r {
            Ok(()) => self.upd_restart(),
            Err(e) => {
                self.toast_note(crate::i18n::select("не вернулось", "rollback failed"), &e.to_string())
            }
        }
    }

    /// собранное — на место работающего, прошлое — в .old
    fn upd_install(&mut self) -> Result<PathBuf, String> {
        let built = self.st.upd.built.clone();
        let dst = install_path();
        if let Some(d) = dst.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        // заменять файлы, а не писать в них: работающий шелл может держать любой из них (после
        // отката он запущен из hikari.old) — запись в него падает с «Text file busy»
        let put = |from: &std::path::Path, to: &std::path::Path| -> Result<(), String> {
            let tmp = to.with_extension("tmp");
            let _ = std::fs::remove_file(&tmp);
            std::fs::copy(from, &tmp).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, to).map_err(|e| e.to_string())
        };
        if dst.is_file() {
            put(&dst, &old_path())?;
        }
        let new = dst.with_file_name("hikari.new");
        let _ = std::fs::remove_file(&new);
        std::fs::copy(&built, &new).map_err(|e| e.to_string())?;
        std::fs::rename(&new, &dst).map_err(|e| e.to_string())?;
        Ok(dst)
    }

    pub(crate) fn upd_tick(&mut self) {
        self.st.dbg_surfaces = self.surfs.len();
        let mut dirty = false;
        // проверка
        if let Some(rx) = &self.st.upd.check {
            let r = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(_) => Some(Err("проверка оборвалась".into())),
            };
            if let Some(r) = r {
                self.st.upd.check = None;
                dirty = true;
                match r {
                    Ok(Some(v)) => {
                        let fresh = self.st.upd.avail.as_deref() != Some(&v);
                        self.st.upd.status = if self.st.set.upd_channel == "local" {
                            v.clone()
                        } else {
                            crate::tf!("есть {}", "{} is out", v)
                        };
                        self.st.upd.avail = Some(v.clone());
                        if fresh && !self.st.settings_shown && self.st.set.upd_channel != "local" {
                            self.toast_note(
                                crate::i18n::select("есть обновление шелла", "shell update available"),
                                &crate::tf!(
                                    "{} — о шелле › обновление",
                                    "{} — about shell › update",
                                    v
                                ),
                            );
                        }
                    }
                    Ok(None) => {
                        self.st.upd.avail = None;
                        self.st.upd.status =
                            crate::i18n::select("обновлений нет", "up to date").into();
                    }
                    Err(e) => self.st.upd.status = crate::tf!("не вышло: {}", "failed: {}", e),
                }
            }
        }
        // сборка: строки лога и конец
        let mut exit = None;
        if let Some(rx) = self.st.upd.rx.take() {
            loop {
                match rx.try_recv() {
                    Ok(Line::Out(l)) => {
                        let u = &mut self.st.upd;
                        if l.trim_start().starts_with("Compiling") {
                            u.compiled += 1;
                        }
                        u.log.push(l.trim_start().to_string());
                        if u.log.len() > LOG_MAX {
                            u.log.drain(..u.log.len() - LOG_MAX);
                        }
                        dirty = true;
                    }
                    Ok(Line::Exit(c)) => {
                        exit = Some(c);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(_) => {
                        exit = Some(None);
                        break;
                    }
                }
            }
            let u = &mut self.st.upd;
            if exit.is_none() {
                u.rx = Some(rx);
            }
            if let Some(j) = &mut u.job {
                let p = if u.total > 0 {
                    (u.compiled as f32 / u.total as f32).min(0.97)
                } else {
                    0.0
                };
                j.progress = (u.total > 0).then_some(p);
                j.detail = if u.total > 0 {
                    format!("{}/{}", u.compiled.min(u.total), u.total)
                } else {
                    format!("{}", u.compiled)
                };
            }
            self.dirty(&SKind::Bar);
        }
        if let Some(code) = exit {
            self.upd_finish(code);
            dirty = true;
        }
        // отсчёт до перезапуска
        if let Some(at) = self.st.upd.restart_at {
            dirty = true;
            if Instant::now() >= at {
                self.st.upd.restart_at = None;
                self.upd_restart();
            }
        }
        // сама раз в день
        if self.st.set.upd_check == "day"
            && self.st.set.upd_channel != "local"
            && !self.st.upd.busy()
            && unix_now().saturating_sub(self.st.set.upd_last) > 86_400
            && self.st.started.elapsed() > Duration::from_secs(60)
        {
            self.upd_check();
        }
        if dirty || (self.st.settings_shown && self.st.upd.busy()) {
            self.dirty_where(|k| matches!(k, SKind::Settings));
        }
    }

    fn upd_finish(&mut self, code: Option<i32>) {
        let u = &mut self.st.upd;
        u.rx = None;
        u.job = None;
        u.took = u.started.map(|s| s.elapsed());
        let took = u.took.map(mmss).unwrap_or_default();
        let r = match code {
            Some(0) => self.upd_install(),
            Some(3) => Err(crate::i18n::select("нужен Rust: https://rustup.rs", "Rust is needed: https://rustup.rs").into()),
            None => Err(crate::i18n::select("остановлено", "stopped").into()),
            Some(c) => Err(crate::tf!("сборка упала (код {})", "build failed (code {})", c)),
        };
        let ok = r.is_ok();
        match &r {
            Ok(p) => {
                self.st.upd.log.push(crate::tf!("установлено: {}", "installed: {}", p.display()));
                // из папки можно собирать снова и снова
                if self.st.set.upd_channel != "local" {
                    self.st.upd.avail = None;
                }
                if self.st.set.upd_restart {
                    self.st.upd.restart_at = Some(Instant::now() + RESTART_IN);
                }
                self.toast_note(
                    crate::i18n::select("шелл собран", "shell built"),
                    &if self.st.set.upd_restart {
                        crate::tf!("за {}, перезапуск через 10 с", "in {}, restarting in 10 s", took)
                    } else {
                        crate::tf!("за {} — перезапусти, когда удобно", "in {}: restart when ready", took)
                    },
                );
            }
            Err(e) => {
                self.st.upd.log.push(e.clone());
                self.toast_note(crate::i18n::select("сборка не удалась", "build failed"), e);
            }
        }
        self.st.jobs.flash = Some((ok, Instant::now()));
        self.st.upd.result = Some(r);
        self.dirty(&SKind::Bar);
    }

    pub fn upd_click(&mut self, a: &Act) -> bool {
        match a {
            Act::Upd(c) => match *c {
                "check" => self.upd_check(),
                "install" => self.upd_build(false),
                "rebuild" => self.upd_build(true),
                "stop" => self.upd_stop(),
                "restart" => self.upd_restart(),
                "cancel_restart" => self.st.upd.restart_at = None,
                "rollback" => self.upd_rollback(),
                "all" => {
                    let u = &mut self.st.upd;
                    // «all» — как install.sh --all: всё, кроме вентилятора
                    if in_all().all(|m| u.mods.contains(&m)) {
                        u.mods.retain(|m| *m == "fan");
                    } else {
                        u.mods.retain(|m| *m == "fan");
                        u.mods.extend(in_all());
                    }
                }
                "as_built" => {
                    self.st.upd.mods = built_mods();
                    self.st.upd.wm = built_wm();
                }
                "restart_toggle" => {
                    self.st.set.upd_restart = !self.st.set.upd_restart;
                    if !self.st.set.upd_restart {
                        self.st.upd.restart_at = None;
                    }
                    self.settings_changed();
                }
                "ch_release" | "ch_main" | "ch_local" => {
                    self.st.set.upd_channel = c.trim_start_matches("ch_").into();
                    self.st.upd.avail = None;
                    self.st.upd.status.clear();
                    self.settings_changed();
                    if *c == "ch_local" {
                        self.upd_check();
                    }
                }
                "fast" => {
                    self.st.set.upd_fast = !self.st.set.upd_fast;
                    self.settings_changed();
                }
                "auto_day" | "auto_off" => {
                    self.st.set.upd_check = if *c == "auto_day" { "day" } else { "off" }.into();
                    self.settings_changed();
                }
                d if d.starts_with("dbg_") => return self.debug_click(d),
                _ => return false,
            },
            Act::UpdMod(m) => {
                let u = &mut self.st.upd;
                if let Some(i) = u.mods.iter().position(|x| x == m) {
                    u.mods.remove(i);
                } else {
                    u.mods.push(m);
                }
            }
            Act::UpdWm(w) => self.st.upd.wm = w,
            Act::UpdLog => {}
            _ => return false,
        }
        self.dirty_panels();
        true
    }

    /// колесо над логом
    pub fn upd_log_scroll(&mut self, d: i32) {
        let u = &mut self.st.upd;
        u.scroll = (u.scroll - d * 3).clamp(0, u.log.len() as i32);
        self.dirty_panels();
    }
}

// ── вкладка ─────────────────────────────────────────────────────────────────

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let u = &st.upd;
    // шапка: версия и как собран
    let face = crate::font::px(24);
    ui.cv.text(ui.f, face, b.x, b.y, &format!("v{VERSION}"), t.red);
    let vw = ui.f.width(face, &format!("v{VERSION}"));
    let short = if COMMIT.len() >= 7 { &COMMIT[..7] } else { "" };
    let sub = crate::tf!(
        "под {} · {}",
        "for {} · {}",
        WMS.iter().find(|w| w.0 == built_wm()).map_or("niri", |w| w.1),
        short
    );
    ui.cv
        .text_in(ui.f, PX, R::new(b.x + vw + 12, b.y + 4, b.w - vw - 12, 20), &sub, t.text_faint);
    let mut y = b.y + 40;
    // канал и как часто проверять — кнопки рядом
    let half = (b.w - 12) / 2;
    let seg = |ui: &mut Ui, x: i32, y: i32, w: i32, label: &str, opts: Vec<(&str, bool, Act)>| {
        ui.text_in(PX, R::new(x, y, w, 20), label, t.text_dim);
        let n = opts.len() as i32;
        let bw = (w - 6 * (n - 1)) / n;
        for (i, (name, on, act)) in opts.into_iter().enumerate() {
            ui.button(
                R::new(x + i as i32 * (bw + 6), y + 22, bw, 26),
                name,
                "",
                Tone::Plain,
                on,
                true,
                act,
            );
        }
    };
    let main = s.upd_channel == "main";
    let local = s.upd_channel == "local";
    seg(
        ui,
        b.x,
        y,
        half,
        "откуда обновлять",
        vec![
            ("релизы", !main && !local, Act::Upd("ch_release")),
            ("main", main, Act::Upd("ch_main")),
            ("папка", local, Act::Upd("ch_local")),
        ],
    );
    let day = s.upd_check == "day";
    seg(
        ui,
        b.x + half + 12,
        y,
        half,
        "проверять",
        vec![
            ("раз в день", day, Act::Upd("auto_day")),
            ("только по кнопке", !day, Act::Upd("auto_off")),
        ],
    );
    y += 60;
    // проверка и установка
    let checking = u.checking();
    if !local {
    ui.button(
        R::new(b.x, y, half, 30),
        if checking {
            "проверяю…"
        } else {
            "проверить обновление"
        },
        "search",
        Tone::Plain,
        false,
        !checking && !u.building(),
        Act::Upd("check"),
    );
    let status = if u.status.is_empty() {
        crate::i18n::select("ещё не проверяли", "not checked yet").to_string()
    } else {
        u.status.clone()
    };
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(b.x + half + 12, y + 5, half, 20),
        &status,
        if u.avail.is_some() { t.red } else { t.text_dim },
    );
    y += 38;
    }
    let ready = if local { local_dir(s).map(|_| String::new()) } else { u.avail.clone() };
    if let Some(a) = &ready {
        ui.button(
            R::new(b.x, y, half, 30),
            &if local {
                crate::i18n::select("собрать и поставить", "build and install").to_string()
            } else {
                crate::tf!("установить {}", "install {}", a)
            },
            "down",
            Tone::Primary,
            false,
            !u.building(),
            Act::Upd("install"),
        );
        if local && !u.status.is_empty() {
            ui.cv.text_in(
                ui.f,
                PX,
                R::new(b.x + half + 12, y + 5, half, 20),
                &u.status,
                t.text_dim,
            );
        }
        y += 38;
    }
    if local {
        let dir = local_dir(s).map_or_else(
            || crate::i18n::select("папка не найдена: задай updDir в settings.json", "folder not found: set updDir in settings.json").to_string(),
            |d| d.display().to_string(),
        );
        ui.cv
            .text_in(ui.f, PX, R::new(b.x, y, b.w, 20), &dir, t.text_dim);
        y += 26;
        ui.toggle(
            R::new(b.x, y, b.w, 26),
            "быстрая сборка",
            "отладочная: собирается намного быстрее, работает чуть медленнее",
            s.upd_fast,
            Act::Upd("fast"),
        );
        y += 48;
    }
    ui.toggle(
        R::new(b.x, y, b.w, 26),
        "перезапустить после установки",
        "через 10 секунд, если не отменить",
        s.upd_restart,
        Act::Upd("restart_toggle"),
    );
    y += 44;
    // сборка: компоновщик, модули
    y = crate::settings::title(ui, b.x, y, b.w, "сборка");
    ui.text_in(PX, R::new(b.x, y, b.w, 20), "компоновщик", t.text_dim);
    y += 22;
    let n = WMS.len() as i32;
    let bw = (b.w - 6 * (n - 1)) / n;
    for (i, (id, name)) in WMS.iter().enumerate() {
        ui.button(
            R::new(b.x + i as i32 * (bw + 6), y, bw, 26),
            name,
            "",
            Tone::Plain,
            u.wm == *id,
            !u.building(),
            Act::UpdWm(id),
        );
    }
    y += 36;
    let all = in_all().all(|m| u.mods.contains(&m));
    ui.text_in(PX, R::new(b.x, y, b.w / 2, 20), "модули", t.text_dim);
    let small = 110;
    ui.button(
        R::new(b.right() - small, y - 3, small, 24),
        "all",
        "",
        Tone::Plain,
        all,
        !u.building(),
        Act::Upd("all"),
    );
    ui.button(
        R::new(b.right() - small * 2 - 6, y - 3, small, 24),
        "как сейчас",
        "",
        Tone::Plain,
        false,
        !u.building(),
        Act::Upd("as_built"),
    );
    y += 26;
    let cols = 4;
    let mw = (b.w - 6 * (cols - 1)) / cols;
    for (i, (id, name)) in MODS.iter().enumerate() {
        let (c, r) = (i as i32 % cols, i as i32 / cols);
        ui.button(
            R::new(b.x + c * (mw + 6), y + r * 32, mw, 26),
            name,
            "",
            Tone::Plain,
            u.mods.contains(id),
            !u.building(),
            Act::UpdMod(id),
        );
    }
    y += ((MODS.len() as i32 + cols - 1) / cols) * 32 + 6;
    // потоки сборки: 1 · половина · все — значение числом потоков
    ui.slider(
        R::new(b.x, y, (b.w - 12) / 2, 40),
        "потоки сборки",
        (s.upd_threads.clamp(1, 3) - 1) as f32 / 2.0,
        &threads(s.upd_threads).to_string(),
        2,
        // ввод квантуется вверх (ceil): 0..3 на 3 шага — каждой трети ползунка своё значение
        Act::SSlider("upd_threads", 0.0, 3.0, 3),
    );
    y += 48;
    let third = (b.w - 12) / 3;
    if u.building() {
        ui.button(
            R::new(b.x, y, third, 30),
            "остановить",
            "stop",
            Tone::Danger,
            false,
            true,
            Act::Upd("stop"),
        );
    } else if !local {
        ui.button(
            R::new(b.x, y, third, 30),
            "пересобрать текущую",
            "reboot",
            Tone::Plain,
            false,
            true,
            Act::Upd("rebuild"),
        );
    }
    if can_rollback() {
        ui.button(
            R::new(b.x + third + 6, y, third, 30),
            "вернуть прошлую версию",
            "left",
            Tone::Plain,
            false,
            !u.building(),
            Act::Upd("rollback"),
        );
    }
    y += 42;
    // лог сборки
    if u.started.is_some() {
        y = log_pane(ui, st, b, y);
    }
    ui.zone(R::new(b.x, y, b.w, 1), Act::Block, Cur::Default);
}

/// чем занята или кончилась сборка
pub fn progress(u: &Upd) -> String {
    let el = u.took.or(u.started.map(|s| s.elapsed())).unwrap_or_default();
    match (&u.result, u.building()) {
        (_, true) => crate::tf!("сборка · {}", "building · {}", mmss(el)),
        (Some(Ok(_)), _) => crate::tf!("готово за {}", "done in {}", mmss(el)),
        (Some(Err(e)), _) => crate::tf!("не вышло · {} · {}", "failed · {} · {}", mmss(el), e),
        _ => String::new(),
    }
}

fn log_pane(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let u = &st.upd;
    ui.cv.text_in(ui.f, PX, R::new(b.x, y, b.w - 260, 20), &progress(u), t.text);
    // отсчёт и перезапуск
    if let Some(at) = u.restart_at {
        let left = at.saturating_duration_since(Instant::now()).as_secs() + 1;
        let bw = 120;
        ui.button(
            R::new(b.right() - bw, y - 4, bw, 26),
            "отмена",
            "close",
            Tone::Plain,
            false,
            true,
            Act::Upd("cancel_restart"),
        );
        ui.button(
            R::new(b.right() - bw * 2 - 6, y - 4, bw, 26),
            &crate::tf!("сейчас ({})", "now ({})", left),
            "reboot",
            Tone::Primary,
            false,
            true,
            Act::Upd("restart"),
        );
    } else if matches!(u.result, Some(Ok(_))) {
        let bw = 170;
        ui.button(
            R::new(b.right() - bw, y - 4, bw, 26),
            "перезапустить",
            "reboot",
            Tone::Primary,
            false,
            true,
            Act::Upd("restart"),
        );
    }
    log_box(ui, st, b, y + 28)
}

/// окошко журнала сборки; возвращает низ
pub fn log_box(ui: &mut Ui, st: &State, b: R, y: i32) -> i32 {
    let t = ui.t;
    let u = &st.upd;
    let lh = ui.f.line(PX) + 1;
    let rows = 12;
    let box_r = R::new(b.x, y, b.w, rows * lh + 12);
    ui.cv
        .pxbox(box_r, &BoxStyle::new(t.bg.alpha(0.85), t.border).radius(18));
    ui.zone(box_r, Act::UpdLog, Cur::Default);
    let n = u.log.len() as i32;
    let end = (n - u.scroll).max(0);
    // длинная строка переносится; от последней видимой вверх, пока не заполнится окошко
    let (pad, hang) = (12, 14);
    let mut lines: Vec<(String, i32, crate::gfx::C)> = vec![];
    for l in u.log[..end as usize].iter().rev() {
        let lo = l.to_lowercase();
        let c = if lo.starts_with("error") || lo.contains("не найден") || lo.contains("упала") {
            t.alert
        } else if lo.trim_start().starts_with("compiling") {
            t.text_faint
        } else {
            t.text_dim
        };
        let parts = log_wrap(l, box_r.w - 2 * pad, hang, |s| ui.f.width(PX, s));
        for (i, s) in parts.into_iter().enumerate().rev() {
            lines.push((s, if i > 0 { hang } else { 0 }, c));
        }
        if lines.len() as i32 >= rows {
            break;
        }
    }
    lines.truncate(rows as usize);
    ui.cv.push_clip(R::new(box_r.x + 6, box_r.y + 4, box_r.w - 12, box_r.h - 8));
    for (i, (s, dx, c)) in lines.iter().rev().enumerate() {
        ui.cv
            .text(ui.f, PX, box_r.x + pad + dx, box_r.y + 6 + i as i32 * lh, s, *c);
    }
    ui.cv.pop_clip();
    box_r.bottom() + 8
}

/// строка журнала по ширине max: рвётся после пробела, запятой или «/», иначе — где придётся;
/// продолжения уже на hang
fn log_wrap(s: &str, max: i32, hang: i32, mut width: impl FnMut(&str) -> i32) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    for word in s.split_inclusive([' ', ',', '/']) {
        let room = |out: &Vec<String>| (if out.is_empty() { max } else { max - hang }).max(1);
        if !cur.is_empty() && width(&format!("{cur}{}", word.trim_end())) > room(&out) {
            out.push(std::mem::take(&mut cur));
        }
        for ch in word.chars() {
            // слово само шире окошка
            cur.push(ch);
            if ch != ' ' && cur.chars().count() > 1 && width(&cur) > room(&out) {
                cur.pop();
                out.push(std::mem::take(&mut cur));
                cur.push(ch);
            }
        }
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_log_lines_wrap_and_lose_nothing() {
        let w = |s: &str| s.trim_end().chars().count() as i32 * 10;
        let s = "$ cargo build --features launcher,clipboard,snap,desktop,weather";
        let v = log_wrap(s, 300, 20, w);
        assert_eq!(v, ["$ cargo build --features ", "launcher,clipboard,snap,", "desktop,weather"]);
        assert_eq!(v.concat(), s);
        let long = "я".repeat(95);
        let v = log_wrap(&long, 300, 20, w);
        assert!(v.iter().all(|l| w(l) <= 300) && v.concat() == long);
        assert_eq!(log_wrap("", 300, 20, w), [""]);
    }

    #[test]
    fn after_rollback_the_main_binary_is_the_target() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(main_name(p("/b/hikari.old")), p("/b/hikari"));
        assert_eq!(main_name(p("/b/hikari")), p("/b/hikari"));
        assert_eq!(main_name(p("/b/yami-lite")), p("/b/yami-lite"));
    }
}
