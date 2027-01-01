// Цвета от Matugen: его палитра приходит файлом, шелл следит за ним и красится ею вместо своих тонов.
// Подходит и наш шаблон (TEMPLATE), и вывод `matugen … --json hex`, и плоский список «роль: #rrggbb».

use crate::config::Settings;
use crate::gfx::C;
use crate::theme::{lightness, parse_hex, Theme};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// шаблон для config.toml Matugen: обе темы сразу, чтобы «светлая» в шелле работала без перезапуска
pub const TEMPLATE: &str = include_str!("../examples/matugen/hikari.json");

/// больше палитра не бывает: чужой большой файл не читаем
const MAX: u64 = 1 << 20;

pub fn path() -> PathBuf {
    hikari_px::paths::state_dir().join("matugen.json")
}

/// цвета ролей Material одной темы; чего в файле нет, то шелл выводит из primary сам
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roles {
    pub primary: u32,
    on_primary: Option<u32>,
    surface: Option<u32>,
    low: Option<u32>,
    container: Option<u32>,
    high: Option<u32>,
    highest: Option<u32>,
    outline: Option<u32>,
    outline_variant: Option<u32>,
    on_surface: Option<u32>,
    on_surface_variant: Option<u32>,
    secondary_container: Option<u32>,
    tertiary: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    dark: Roles,
    light: Roles,
}

impl Palette {
    pub fn parse(text: &str) -> Option<Palette> {
        let v: Value = serde_json::from_str(text).ok()?;
        let v = v.get("colors").unwrap_or(&v);
        // одна тема в файле — она и для тёмной, и для светлой
        let (dark, light) = (roles(v, "dark"), roles(v, "light"));
        Some(Palette { dark: dark.or(light)?, light: light.or(dark)? })
    }

    pub fn roles(&self, light: bool) -> &Roles {
        if light { &self.light } else { &self.dark }
    }
}

fn roles(v: &Value, mode: &str) -> Option<Roles> {
    let hex = |v: &Value| v.as_str().or_else(|| v["color"].as_str()).and_then(parse_hex);
    let get = |role: &str| {
        let one = &v[role];
        [&v[mode][role], &one[mode], &one["default"], one].into_iter().find_map(hex)
    };
    Some(Roles {
        primary: get("primary")?,
        on_primary: get("on_primary"),
        surface: get("surface"),
        low: get("surface_container_low"),
        container: get("surface_container"),
        high: get("surface_container_high"),
        highest: get("surface_container_highest"),
        outline: get("outline"),
        outline_variant: get("outline_variant"),
        on_surface: get("on_surface"),
        on_surface_variant: get("on_surface_variant"),
        secondary_container: get("secondary_container"),
        tertiary: get("tertiary"),
    })
}

/// что прочитано и у какого файла: сверка — по времени и размеру
#[derive(Default)]
pub struct Live {
    stamp: Option<(std::time::SystemTime, u64)>,
    pub pal: Option<Palette>,
}

impl Live {
    pub fn open(s: &Settings) -> Live {
        let mut live = Live::default();
        if s.matugen {
            live.refresh(&path());
        }
        live
    }

    /// перечитать, если файл другой; true — палитра сменилась. Недописанный или битый файл прежнюю
    /// палитру не сбивает, удалённый — убирает
    pub fn refresh(&mut self, path: &Path) -> bool {
        let stamp = std::fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        let new = match stamp {
            None => None,
            Some((_, n)) if n > MAX => self.pal,
            Some(_) => std::fs::read_to_string(path).ok().and_then(|t| Palette::parse(&t)).or(self.pal),
        };
        let changed = new != self.pal;
        self.pal = new;
        changed
    }

    fn roles(&self, s: &Settings) -> Option<&Roles> {
        self.pal.as_ref().filter(|_| s.matugen).map(|p| p.roles(s.light))
    }

    /// цвет тона: primary из палитры или свой из настроек
    pub fn seed(&self, s: &Settings) -> u32 {
        self.roles(s).map_or_else(|| s.accent_rgb(), |r| r.primary)
    }

    /// тема по настройкам; палитры нет — свои тона
    pub fn theme(&self, s: &Settings) -> Theme {
        match self.roles(s) {
            Some(r) => paint(r, s),
            None => Theme::new(s.accent_rgb(), s.tint, s.glass_v(), s.lift, s.inner, s.light)
                .with_accent2(s.accent2_rgb()),
        }
    }
}

fn paint(r: &Roles, s: &Settings) -> Theme {
    // в файле может быть одна тема: тени и подложки — по её фону, а не по переключателю
    let light = r.surface.map_or(s.light, |c| lightness(C::hex(c)) > 0.5);
    let mut t = Theme::new(r.primary, 1.0, s.glass_v(), 0.0, s.inner, light);
    let inner = s.inner.clamp(0.2, 1.0);
    let set = |to: &mut C, c: Option<u32>, alpha: f32| {
        if let Some(c) = c {
            *to = C::hex(c).alpha(alpha);
        }
    };
    set(&mut t.bg, r.surface, 1.0);
    set(&mut t.panel, r.surface, 1.0);
    set(&mut t.code_bg, r.low, inner);
    set(&mut t.surface, r.container, inner);
    set(&mut t.surface_hi, r.high, inner.max(0.5));
    set(&mut t.border, r.highest, 1.0);
    set(&mut t.dim, r.outline_variant, 1.0);
    set(&mut t.selection, r.secondary_container, 1.0);
    set(&mut t.blood, r.secondary_container, 1.0);
    set(&mut t.text, r.on_surface, 1.0);
    set(&mut t.text_hi, r.on_surface, 1.0);
    set(&mut t.glow, r.on_surface, 1.0);
    set(&mut t.ember, r.on_surface, 1.0);
    set(&mut t.text_dim, r.on_surface_variant, 1.0);
    set(&mut t.text_faint, r.outline, 1.0);
    set(&mut t.accent2, r.tertiary, 1.0);
    t.seed = C::hex(r.primary);
    t.red = t.seed;
    let ink = if lightness(t.seed) > 0.5 { 0x0c0d0b } else { 0xffffff };
    t.on_accent = C::hex(r.on_primary.unwrap_or(ink));
    t
}

/// образцы для строки настроек: фон, плитка, текст, второй и главный
pub fn samples(t: &Theme) -> [C; 5] {
    [t.bg, t.surface_hi.alpha(1.0), t.text, t.accent2, t.red]
}

/// команда с путём и темой; путь — в кавычках оболочки, чтобы пробел или кавычка в имени ничего не сломали
fn command(cmd: &str, path: &Path, light: bool) -> String {
    let quoted = format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"));
    let cmd = cmd.replace("{mode}", if light { "light" } else { "dark" });
    // свои кавычки вокруг {path} лишние: наши внутри них стали бы частью имени
    cmd.replace("\"{path}\"", "{path}").replace("'{path}'", "{path}").replace("{path}", &quoted)
}

/// пора ли запускать: ran — прошлая команда (None — шелл только поднялся), want — нынешняя, пусто — нечего
fn due(ran: &mut Option<String>, want: String, have: bool) -> bool {
    if ran.as_ref() == Some(&want) {
        return false;
    }
    // палитра с прошлого раза уже лежит: при запуске шелла заново её не собирать
    let run = !want.is_empty() && !(ran.is_none() && have);
    *ran = Some(want);
    run
}

impl crate::app::App {
    /// обои (или тема, если она есть в команде) сменились — запустить команду пользователя; палитру,
    /// которую она запишет, подхватит check_settings_file
    pub(crate) fn matugen_sync(&mut self) {
        let s = &self.st.set;
        let want = match crate::wall::source(&self.st) {
            Some(p) if s.matugen && !s.matugen_cmd.trim().is_empty() => command(s.matugen_cmd.trim(), &p, s.light),
            _ => String::new(),
        };
        if !due(&mut self.matugen_ran, want.clone(), self.st.mat.pal.is_some()) {
            return;
        }
        // по одной, и только последняя: обои могли пролистать
        static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        static RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let gen = GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _one = RUN.lock();
            if GEN.load(std::sync::atomic::Ordering::SeqCst) != gen {
                return;
            }
            if let Err(e) = run(&want) {
                hikari_px::logln!("matugen: {want}: {e}");
                let _ = tx.send(crate::app::Msg::MatugenFailed(e));
            }
        });
    }
}

/// ждём не дольше минуты: зависшая команда не должна держать следующие
fn run(cmd: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut ch = Command::new("sh")
        .args(["-c", cmd])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        match ch.try_wait().map_err(|e| e.to_string())? {
            Some(s) if s.success() => return Ok(()),
            Some(s) => return Err(s.to_string()),
            None if std::time::Instant::now() > until => {
                let _ = ch.kill();
                let _ = ch.wait();
                return Err("timeout".into());
            }
            None => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn command_gets_the_picture_whatever_its_name() {
        let d = tempfile::tempdir().unwrap();
        let (pic, out) = (d.path().join("it's $(a) \"b\".png"), d.path().join("out"));
        for quoted in ["{path}", "'{path}'", "\"{path}\""] {
            let cmd = command(&format!("printf '%s %s' {{mode}} {quoted} > {}", out.display()), &pic, true);
            run(&cmd).unwrap();
            assert_eq!(std::fs::read_to_string(&out).unwrap(), format!("light {}", pic.display()));
        }
        assert!(run("exit 3").is_err());
    }

    #[test]
    fn command_runs_once_per_wallpaper() {
        let s = |v: &str| v.to_string();
        // шелл поднялся: палитра есть — молчим, нет — собираем
        let (mut a, mut b) = (None, None);
        assert!(!due(&mut a, s("x 1"), true) && due(&mut b, s("x 1"), false));
        assert!(!due(&mut a, s("x 1"), true) && due(&mut a, s("x 2"), true) && !due(&mut a, s("x 2"), true));
        // выключили и включили снова: обои за это время могли смениться
        assert!(!due(&mut a, s(""), true) && due(&mut a, s("x 2"), true));
    }

    use super::*;

    fn set(light: bool) -> Settings {
        Settings { matugen: true, light, ..Default::default() }
    }

    #[test]
    fn every_format_gives_the_same_primary() {
        let dump = r##"{"colors":{"primary":{"dark":{"color":"#a1c9fd"},"light":{"color":"#37618e"}},"surface":{"dark":{"color":"#111418"},"light":{"color":"#f8f9ff"}}}}"##;
        let ours = r##"{"dark":{"primary":"#a1c9fd","surface":"#111418"},"light":{"primary":"#37618e","surface":"#f8f9ff"}}"##;
        let old = r##"{"colors":{"dark":{"primary":"#a1c9fd","surface":"#111418"},"light":{"primary":"#37618e","surface":"#f8f9ff"}}}"##;
        for text in [dump, ours, old] {
            let live = Live { pal: Palette::parse(text), stamp: None };
            let (d, l) = (live.theme(&set(false)), live.theme(&set(true)));
            assert_eq!((d.red, d.bg, d.light), (C::hex(0xa1c9fd), C::hex(0x111418), false), "{text}");
            assert_eq!((l.red, l.bg, l.light), (C::hex(0x37618e), C::hex(0xf8f9ff), true), "{text}");
            assert_eq!(live.seed(&set(true)), 0x37618e);
            // выключено — свои тона
            let own = Settings::default();
            assert_eq!((live.theme(&own).red, live.seed(&own)), (C::hex(0xf2f2f2), own.accent_rgb()));
        }
        // тёмная палитра без пары остаётся тёмной и при «светлой»
        let flat = Live { pal: Palette::parse(r##"{"primary":"#a1c9fd","surface":"#111418"}"##), stamp: None };
        assert!(!flat.theme(&set(true)).light);
        for bad in ["", "{", "[]", r#"{"primary":"blue"}"#, r##"{"surface":"#111111"}"##] {
            assert!(Palette::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn broken_file_keeps_the_palette_and_a_missing_one_drops_it() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("matugen.json");
        let mut live = Live::default();
        assert!(!live.refresh(&p));
        std::fs::write(&p, r##"{"primary":"#a1c9fd"}"##).unwrap();
        assert!(live.refresh(&p) && !live.refresh(&p));
        std::fs::write(&p, "{\"pri").unwrap();
        assert!(!live.refresh(&p) && live.pal.is_some());
        std::fs::remove_file(&p).unwrap();
        assert!(live.refresh(&p) && live.pal.is_none());
    }

    /// настоящий matugen разбирает наш шаблон
    #[test]
    fn template_goes_through_matugen() {
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n);
        std::fs::write(at("in.json"), TEMPLATE).unwrap();
        let conf = format!("[config]\n[templates.hikari]\ninput_path = '{}'\noutput_path = '{}'\n", at("in.json").display(), at("out.json").display());
        std::fs::write(at("c.toml"), conf).unwrap();
        let run = std::process::Command::new("matugen").arg("-c").arg(at("c.toml"))
            .args(["-m", "dark", "color", "hex", "#3b6ea5"]).output();
        // matugen не установлен — проверять нечем
        let Ok(out) = run else { return };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let p = Palette::parse(&std::fs::read_to_string(at("out.json")).unwrap()).unwrap();
        for r in [p.dark, p.light] {
            assert!([r.on_primary, r.surface, r.low, r.container, r.high, r.highest, r.outline, r.outline_variant, r.on_surface,
                r.on_surface_variant, r.secondary_container, r.tertiary].iter().all(|c| c.is_some()), "{r:?}");
        }
        assert_ne!(p.dark.primary, p.light.primary);
    }
}
