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
use crate::ui::{Act, Cur, Ui};
use std::cell::{Cell, RefCell};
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
    /// листание лога вверх от хвоста, строк на экране
    pub scroll: Cell<i32>,
    /// сколько раз лог менялся: по нему видно, что строки пора разложить заново
    said: u64,
    laid: RefCell<Laid>,
}

/// лог, разложенный по ширине окошка
#[derive(Default)]
struct Laid {
    said: u64,
    w: i32,
    /// текст, отступ и чья это запись
    lines: Vec<(String, i32, usize)>,
}

impl Upd {
    fn say(&mut self, line: String) {
        self.said += 1;
        self.log.push(line);
        if self.log.len() > LOG_MAX {
            self.log.drain(..self.log.len() - LOG_MAX);
        }
    }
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
            scroll: Cell::new(0),
            said: 0,
            laid: Default::default(),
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

/// сколько потоков даёт ползунок «потоки сборки»: половина ядер (и у fat LTO), на последнем — все
pub fn threads(level: u8) -> usize {
    let n = std::thread::available_parallelism().map_or(1, |n| n.get());
    if level <= 2 { (n / 2).max(1) } else { n }
}

/// релизная сборка для cargo: 1 — fat LTO одним куском (дольше, бинарник меньше), дальше thin LTO.
/// codegen-units постоянный — чтобы бинарник не зависел от числа ядер
fn release_env(level: u8) -> [(&'static str, String); 3] {
    let (lto, units) = if level <= 1 { ("fat", "1") } else { ("thin", "16") };
    [
        ("CARGO_PROFILE_RELEASE_LTO", lto.into()),
        ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", units.into()),
        ("CARGO_BUILD_JOBS", threads(level).to_string()),
    ]
}

/// шелл из nix: обновляет его пакетный менеджер, в /nix/store писать нельзя
pub fn from_nix() -> bool {
    in_store(&hikari_px::paths::self_exe())
}

fn in_store(exe: &std::path::Path) -> bool {
    exe.starts_with("/nix/store")
}

/// чем перезапускаться: в сборке из nix свой путь — прошлое поколение, новое лежит в PATH
pub fn restart_target() -> PathBuf {
    from_nix()
        .then(|| hikari_px::paths::find_exe("hikari"))
        .flatten()
        .unwrap_or_else(hikari_px::paths::self_exe)
}

fn src_dir() -> PathBuf {
    hikari_px::paths::cache_dir().join("hikari/src")
}

/// папка, из которой собран этот шелл, если это не копия, скачанная обновлением
fn home_dir() -> Option<PathBuf> {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    (d != src_dir() && d.join("install.sh").is_file() && d.join("Cargo.toml").is_file()).then_some(d)
}

/// Собралось ли то, что просили: версия файла — та же, что в исходниках. У старых версий программа
/// звалась иначе, и на её месте мог остаться файл от прошлой сборки
fn same_version(manifest: &str, said: &str) -> bool {
    let want = manifest.lines().find_map(|l| l.strip_prefix("version = ")).map(|v| v.trim().trim_matches('"'));
    want.is_some() && said.split_whitespace().nth(1) == want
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

/// Теги hikari до редизайна (1.0.0 … 2.2.0). Счёт версий начат заново, и по номеру они казались бы
/// новее; узнаём их по коммиту, чтобы сами номера можно было занять снова
const OLD_TAGS: &str = "\
     0df605ab5 36df32f7c 3a39f8f18 401dad7ae 47ba861e4 4ac398df6 571a0c5f2 5db14c18f \
     5f163aba3 5fb96f821 68d302e6c 6eb2d752d 7754bd3e5 909b5becf 93f98c93a 94926a4af \
     94a4bf8a4 a31fe5777 a8ed717cc b304aef0e be019f418 bf0c8d9ef cd74f22fa d248aedeb \
     d31889feb d89e0a48d e1ef946ef e322022b1 e8b371664 e9e0fbd61 ee8383625 \
";

/// самый новый тег из ответа `git ls-remote`, прежние не в счёт
fn newest(out: &str) -> Option<((u32, u32, u32), String)> {
    out.lines()
        .filter_map(|l| l.split_once("refs/tags/"))
        .filter(|(id, _)| !id.get(..9).is_some_and(|id| OLD_TAGS.contains(id)))
        .filter_map(|(_, t)| ver(t).map(|v| (v, t.trim().to_string())))
        .max_by_key(|x| x.0)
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
        Ok(newest(&out).filter(|b| b.0 > me).map(|b| b.1))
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
        if from_nix() || self.st.upd.checking() {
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
        if from_nix() || self.st.upd.building() {
            return;
        }
        // «пересобрать текущую» у шелла, собранного из своей папки, — из неё же: его коммита на
        // GitHub может не быть
        let own = rebuild.then(home_dir).flatten();
        let local = own.is_some() || self.st.set.upd_channel == "local" && !rebuild;
        let folder = own.or_else(|| if local { local_dir(&self.st.set) } else { None });
        if local && folder.is_none() {
            self.st.upd.status =
                crate::i18n::select("нет папки с исходниками", "no source folder").into();
            return;
        }
        let u = &self.st.upd;
        let refs = if local {
            "local".to_string()
        } else if rebuild {
            // только этот самый коммит: по номеру версии или в main лежит уже другой шелл
            COMMIT.to_string()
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
        if fast {
            cmd.env("CARGO_BUILD_JOBS", threads(level).to_string());
        } else {
            cmd.envs(release_env(level));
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
        u.scroll.set(0);
        u.result = None;
        u.restart_at = None;
        u.took = None;
        u.compiled = 0;
        // сколько единиц соберёт cargo: примерно все пакеты из Cargo.lock
        u.total = std::fs::read_to_string(src.join("Cargo.lock"))
            .map(|t| t.matches("[[package]]").count() as u32)
            .unwrap_or(0);
        u.built = src.join(if fast { "target/debug/hikari" } else { "target/release/hikari" });
        u.say(if fast {
            format!("$ cargo build --features {features}   ({})", src.display())
        } else { format!(
            "$ install.sh --no-install {}   ({}, {})",
            flags.join(" "),
            refs.split(' ').next().unwrap_or(""),
            format!("{} LTO, -j {}", if level <= 1 { "fat" } else { "thin" }, threads(level))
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
        // …/target/release/hikari → папка исходников
        let manifest = built.ancestors().nth(3).and_then(|d| std::fs::read_to_string(d.join("Cargo.toml")).ok()).unwrap_or_default();
        let said = std::process::Command::new(&built).arg("version").output().map_err(|e| e.to_string())?;
        if !same_version(&manifest, &String::from_utf8_lossy(&said.stdout)) {
            return Err(crate::i18n::select("собралась другая версия, ничего не заменено", "a different version was built, nothing was replaced").into());
        }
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
                        u.say(l.trim_start().to_string());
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
            && !from_nix()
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
                self.st.upd.say(crate::tf!("установлено: {}", "installed: {}", p.display()));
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
                self.st.upd.say(e.clone());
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

    /// колесо над логом; листать нечего — листается страница
    pub fn upd_log_scroll(&mut self, d: i32) {
        let max = self.log_max();
        if max == 0 {
            self.settings_scroll(d);
            return;
        }
        let u = &self.st.upd;
        u.scroll.set((u.scroll.get() - d * 3).clamp(0, max));
        self.dirty_panels();
    }
}

// ── вкладка ─────────────────────────────────────────────────────────────────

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
    let (pad, hang) = (12, 14);
    // длинная строка переносится; раскладывается только новый лог или новая ширина
    let mut laid = u.laid.borrow_mut();
    if (laid.said, laid.w) != (u.said, box_r.w) {
        let was = laid.lines.len() as i32;
        let fresh = laid.w != box_r.w;
        let max = box_r.w - 2 * pad - 8;
        laid.lines = u
            .log
            .iter()
            .enumerate()
            .flat_map(|(k, l)| {
                let parts = log_wrap(l, max, hang, |s| ui.f.width(PX, s));
                parts.into_iter().enumerate().map(move |(i, s)| (s, if i > 0 { hang } else { 0 }, k))
            })
            .collect();
        (laid.said, laid.w) = (u.said, box_r.w);
        // читают то, что выше, — новые строки снизу его не сдвигают
        let more = laid.lines.len() as i32 - was;
        if !fresh && more > 0 && u.scroll.get() > 0 {
            u.scroll.set(u.scroll.get() + more);
        }
    }
    let n = laid.lines.len() as i32;
    let up = u.scroll.get().clamp(0, (n - rows).max(0));
    u.scroll.set(up);
    let to = (n - rows - up).max(0) as usize;
    let (first, dy, at) = crate::bars::glide_rows(ui, st, crate::bars::Bar::Log, 0, to, lh);
    ui.cv.push_clip(R::new(box_r.x + 6, box_r.y + 4, box_r.w - 12, box_r.h - 8));
    for (i, (s, dx, k)) in laid.lines.iter().skip(first).take(rows as usize + 1).enumerate() {
        let lo = u.log.get(*k).map_or(String::new(), |l| l.to_lowercase());
        let c = if lo.starts_with("error") || lo.contains("не найден") || lo.contains("упала") {
            t.alert
        } else if lo.trim_start().starts_with("compiling") {
            t.text_faint
        } else {
            t.text_dim
        };
        ui.cv
            .text(ui.f, PX, box_r.x + pad + dx, box_r.y + 6 + i as i32 * lh - dy, s, c);
    }
    let track = R::new(box_r.right() - 12, box_r.y + 14, 4, box_r.h - 28);
    crate::bars::bar(ui, st, crate::bars::Bar::Log, track, (rows, n), at, t.text_dim);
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

    /// файл от прошлой сборки на место шелла не встаёт
    /// минимум ползунка — fat LTO, но не на всех ядрах
    #[test]
    fn lowest_level_is_fat_lto() {
        let get = |level| release_env(level).map(|e| e.1);
        let half = threads(2).to_string();
        assert_eq!(get(1), ["fat".to_string(), "1".into(), half.clone()]);
        assert_eq!(get(2), ["thin".to_string(), "16".into(), half]);
        assert_eq!(get(3)[0], "thin");
    }

    #[test]
    fn nix_store_build_is_recognised() {
        assert!(super::in_store(std::path::Path::new("/nix/store/abc-hikari/libexec/hikari/hikari")));
        assert!(!super::in_store(std::path::Path::new("/home/u/.local/bin/hikari")));
    }

    #[test]
    fn stale_binary_is_refused() {
        let toml = "[package]\nname = \"hikari\"\nversion = \"1.0.0\"\n[dependencies]\nx = { version = \"2.2.0\" }\n";
        assert!(same_version(toml, "hikari 1.0.0 (umbriel, snap)\n"));
        assert!(!same_version(toml, "hikari 2.2.0 (fan)\n"));
        assert!(!same_version(toml, "") && !same_version("", ""));
    }

    /// теги до редизайна — не обновление, даже с номером больше
    #[test]
    fn old_tags_are_not_updates() {
        let old = "b304aef0e1111111111111111111111111111111\trefs/tags/v2.2.0\n";
        assert_eq!(newest(old), None);
        let new = format!("{old}1234567890111111111111111111111111111111\trefs/tags/v1.0.1\n");
        assert_eq!(newest(&new), Some(((1, 0, 1), "v1.0.1".into())));
        assert_eq!(OLD_TAGS.split_whitespace().count(), 31);
    }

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
    fn log_never_scrolls_past_its_first_line() {
        use crate::{config::Settings, font::Fonts, gfx::Canvas, wm::Wm};
        let mut st = State::new(Settings::default(), Wm::default());
        st.set.animations = false;
        let draw = |st: &State| {
            let (w, h) = (600, 400);
            let mut px = vec![0; (w * h) as usize];
            let (mut f, mut icons) = (Fonts::new(), crate::icons::Icons::new("hicolor"));
            let mut ui = Ui {
                cv: Canvas::new(&mut px, w, h), f: &mut f, ic: &mut icons, t: st.t, zones: vec![],
                ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
            };
            log_box(&mut ui, st, R::new(10, 0, 560, 400), 10);
            let bar = ui.zones.iter().any(|z| z.act == Act::Roll(crate::bars::Bar::Log));
            drop(ui);
            (px, bar)
        };
        // пара строк: сколько ни крути вверх, они на месте, полосы нет
        st.upd.say("$ cargo build".into());
        st.upd.say("Compiling hikari".into());
        let (still, bar) = draw(&st);
        st.upd.scroll.set(500);
        assert!(!bar && draw(&st).0 == still && st.upd.scroll.get() == 0);
        for i in 0..40 {
            st.upd.say(format!("Compiling crate-{i}"));
        }
        assert!(draw(&st).1, "длинному логу нужна полоса");
        st.upd.scroll.set(500);
        let (top, _) = draw(&st);
        assert_eq!(st.upd.scroll.get(), 42 - 12);
        assert_eq!(st.bars.thumb(crate::bars::Bar::Log).unwrap().0, 0.0, "бегунок наверху");
        // пока читают начало, новые строки снизу его не сдвигают
        st.upd.say("Finished".into());
        assert_eq!(st.upd.scroll.get(), 30);
        draw(&st);
        assert_eq!(st.upd.scroll.get(), 31);
        assert_ne!(top, still);
    }

    #[test]
    fn after_rollback_the_main_binary_is_the_target() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(main_name(p("/b/hikari.old")), p("/b/hikari"));
        assert_eq!(main_name(p("/b/hikari")), p("/b/hikari"));
        assert_eq!(main_name(p("/b/yami-lite")), p("/b/yami-lite"));
    }
}
