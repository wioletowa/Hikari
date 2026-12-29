// Командная строка: `hikari` без команды запускает шелл (так его зовёт niri),
// `hikari <команда>` — всё остальное. Справка — в цветах палитры, на языке шелла; NO_COLOR —
// без цвета. Команды для настроек — cli.rs.
// i18n: inline pairs

use crate::config::Settings;
use std::io::IsTerminal;

/// раскраска терминала: акцент палитры (truecolor), тусклый, жирный, итоги проверок
pub struct Sty {
    on: bool,
    acc: (u8, u8, u8),
}

impl Sty {
    pub fn new(s: &Settings) -> Sty {
        let on = std::io::stdout().is_terminal()
            && std::env::var_os("NO_COLOR").is_none()
            && std::env::var("TERM").map(|t| t != "dumb").unwrap_or(true);
        let a = s.accent_rgb();
        Sty {
            on,
            acc: ((a >> 16) as u8, (a >> 8) as u8, a as u8),
        }
    }
    fn wrap(&self, code: &str, s: &str) -> String {
        if self.on {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    pub fn acc(&self, s: &str) -> String {
        self.wrap(
            &format!("38;2;{};{};{}", self.acc.0, self.acc.1, self.acc.2),
            s,
        )
    }
    pub fn head(&self, s: &str) -> String {
        self.wrap(
            &format!("1;38;2;{};{};{}", self.acc.0, self.acc.1, self.acc.2),
            s,
        )
    }
    pub fn bold(&self, s: &str) -> String {
        self.wrap("1", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.wrap("2", s)
    }
    pub fn ok(&self, s: &str) -> String {
        self.wrap("32", s)
    }
    pub fn warn(&self, s: &str) -> String {
        self.wrap("33", s)
    }
    pub fn bad(&self, s: &str) -> String {
        self.wrap("31", s)
    }
    /// цветной квадратик (образец палитры)
    pub fn swatch(&self, rgb: u32) -> String {
        if self.on {
            format!(
                "\x1b[38;2;{};{};{}m██\x1b[0m",
                (rgb >> 16) as u8,
                (rgb >> 8) as u8,
                rgb as u8
            )
        } else {
            String::new()
        }
    }
    /// «▪ заголовок» и строки «  имя   что делает»
    pub fn section(&self, name: &str) {
        println!("\n {} {}", self.acc("▪"), self.head(&name.to_uppercase()));
    }
    pub fn row(&self, cmd: &str, what: &str) {
        let n = cmd.chars().count();
        // команда не влезла в колонку — описание строкой ниже, а не впритык к ней
        if n >= 24 {
            println!("   {}", self.bold(cmd));
            println!("   {}{}", " ".repeat(24), self.dim(what));
            return;
        }
        println!(
            "   {}{}{}",
            self.bold(cmd),
            " ".repeat(24 - n),
            self.dim(what)
        );
    }
}

fn banner(y: &Sty) {
    println!();
    println!(
        " {} {}  {}",
        y.acc("▚▞"),
        y.head(&format!("HIKARI {}", env!("CARGO_PKG_VERSION"))),
        y.dim(&crate::tf!(
            "шелл для {}",
            "pixel shell for {}",
            crate::wm::NAME
        ))
    );
}

fn help(y: &Sty) {
    banner(y);
    println!(
        "\n {}  hikari {} {}",
        y.dim(&crate::tf!("как", "usage")),
        y.acc(&crate::tf!("<команда>", "<command>")),
        y.dim(&crate::tf!("[аргументы]", "[args]"))
    );
    y.section(&crate::tf!("сеанс", "session"));
    y.row(
        "",
        &crate::tf!(
            "без команды — запустить шелл (spawn-at-startup \"hikari\")",
            "no command: run the shell (spawn-at-startup \"hikari\")"
        ),
    );
    y.row(
        "msg <cmd>",
        &crate::tf!(
            "команда запущенному шеллу (hikari help msg)",
            "a command to the running shell (hikari help msg)"
        ),
    );
    y.row(
        "restart",
        &crate::tf!(
            "перезапустить шелл (подождёт, если играешь)",
            "restart the shell (waits while you play)"
        ),
    );
    y.row(
        "log [N|path]",
        &crate::tf!(
            "последние N строк лога (200) или путь к нему",
            "last N lines of the log (200) or its path"
        ),
    );
    y.section(&crate::tf!("вид", "look"));
    y.row(
        "palette [name|#hex]",
        &crate::tf!(
            "палитры или сменить: blood ash sakura …",
            "list palettes or switch: blood ash sakura …"
        ),
    );
    y.row(
        "wallpaper [path]",
        &crate::tf!(
            "свои обои; без пути — из палитры",
            "own picture; no path: the palette's pixel art"
        ),
    );
    y.row(
        "theme save|list|apply",
        &crate::tf!(
            "свои темы: сохранить вид, список, применить (remove — удалить)",
            "your themes: keep the look, list, apply (remove deletes)"
        ),
    );
    y.section(&crate::tf!("настройки", "config"));
    y.row(
        "config …",
        &crate::tf!(
            "все настройки: list get set reset check path",
            "every setting: list get set reset check path"
        ),
    );
    y.row("version", &crate::tf!("версия", "version"));
    println!(
        "\n {}",
        y.dim(&crate::tf!(
            "NO_COLOR=1 — без цвета",
            "NO_COLOR=1 for plain output"
        ))
    );
    println!();
}

fn help_msg(y: &Sty) {
    y.section(&crate::tf!("команды шеллу", "shell commands"));
    for (c, ru, en) in [
        (
            "settings [tab]",
            "настройки (на вкладке)",
            "settings (on a tab)",
        ),
        (
            "power | lock",
            "питание / заблокировать",
            "power menu / lock",
        ),
        (
            "flow-run ID",
            "запустить включённый ручной сценарий Flow",
            "run an enabled manual Flow rule",
        ),
        (
            "hide",
            if crate::features::UMBRIEL {
                "скрыть окно в фокусе из трансляции"
            } else {
                "скрыть окно из трансляции (прицел niri)"
            },
            if crate::features::UMBRIEL {
                "hide the focused window from screencasts"
            } else {
                "hide a window from screencasts (niri picker)"
            },
        ),
        (
            &format!("popup {}", crate::popups::KINDS.join("|")),
            "всплывашка бара",
            "a bar popup",
        ),
        (
            "calculator",
            "калькулятор поверх всего, цифры сразу с клавиатуры",
            "calculator on top of everything, type numbers right away",
        ),
        (
            "launcher [center|--emoji]",
            "лаунчер: приложения, 2+2, курсы, перевод; center — окно в центр",
            "launcher: apps, 2+2, currency, translation; center moves it back",
        ),
        (
            "clipboard [show|hide]",
            "история буфера обмена: открыть или закрыть",
            "clipboard history: open or close",
        ),
        (
            "clipboard private [on|off]",
            "приват режим: запись буфера на паузе",
            "private mode: clipboard recording paused",
        ),
        (
            "clipboard clear [all]",
            "очистить историю (all — и закреплённые)",
            "clear history (all: pinned too)",
        ),
        (
            "snap [area|window|screen] [--delay N]",
            "скриншот: область с разметкой, окно с рамкой и тенью, монитор",
            "screenshot: area with markup, window with frame and shadow, monitor",
        ),
        ("annotate [press|release|clear]", "рисовать поверх живого экрана", "draw on the live screen"),
        ("bar | edit", "бар / правка виджетов", "bar / edit widgets"),
        (
            "island [calendar|music|load|notifs]",
            "раскрыть или свернуть островок; с плиткой — сразу её большой вид",
            "open or close the island; with a tile, open it full size",
        ),
        (
            "wallpaper-output OUTPUT [PATH|--palette]",
            "обои монитора; без пути — общие",
            "wallpaper for an output; omit path to inherit",
        ),
        (
            "wallpapers JSON",
            "сменить обои нескольких мониторов сразу",
            "change several outputs atomically",
        ),
        (
            "wallpaper [path] | walls",
            "обои / выбор обоев из папки",
            "wallpaper / pick from the wallpaper folder",
        ),
        (
            "media play-pause|next|previous|player",
            "плееру, что в баре; player — другой плеер",
            "to the player shown in the bar; player switches to another one",
        ),
        ("night", "ночной свет вкл-выкл", "night light on-off"),
        (
            "caffeine",
            "не засыпать при простое вкл-выкл",
            "toggle idle inhibition",
        ),
        (
            "touchpad on|off",
            "показать состояние тачпада в OSD",
            "show the touchpad state in the OSD",
        ),
        (
            "config-test-end",
            "завершить тест конфигурации",
            "end configuration test (queued)",
        ),
        (
            "reload | restart | quit",
            "перечитать настройки / перезапуск / выход",
            "reload settings / restart / quit",
        ),
        (
            "ping",
            "жив ли шелл: ответит pong",
            "is the shell alive: answers pong",
        ),
    ] {
        y.row(c, crate::i18n::select(ru, en));
    }
    println!();
}

/// команда шеллу понятна ему (App::ipc): опечатка — ошибка здесь, а не молчаливое «ok»
pub fn msg_ok(cmd: &str) -> bool {
    let mut w = cmd.split_whitespace();
    let head = w.next().unwrap_or("");
    let one = |w: &mut std::str::SplitWhitespace| w.next().is_none();
    match head {
        "touchpad" => matches!(cmd.trim(), "touchpad on" | "touchpad off"),
        "flow-run" => crate::ipc::flow_manual_id(cmd.trim()).is_some(),
        "hide" => crate::features::PRIVACY && one(&mut w),
        "power" | "lock" | "bar" | "edit" | "reload" | "quit" | "ping" | "restart" | "night"
        | "walls" | "calculator" | "caffeine" | "config-test-end" => one(&mut w),
        // полка (прототип); проверка без мыши: shelf add ПУТЬ, shelf next, shelf tap
        "shelf" => w.next().is_none_or(|a| matches!(a, "add" | "next" | "tap" | "leaf" | "page")),
        // лаунчер; проверка без клавиатуры: launcher query ТЕКСТ, launcher key down|up|enter|shift-enter|esc
        "launcher" => match w.next() {
            None => true,
            Some("query") => true,
            Some("center") | Some("--emoji") => w.next().is_none(),
            Some("key") => w
                .next()
                .is_some_and(|k| matches!(k, "down" | "up" | "enter" | "shift-enter" | "esc")),
            _ => false,
        },
        // буфер обмена; проверка без клавиатуры: clipboard query ТЕКСТ, clipboard key …
        "clipboard" => crate::features::CLIPBOARD && crate::clipboard::cmd_ok(w),
        // скриншот; проверка без мыши и клавиатуры: snap drag X0 Y0 X1 Y1, snap btn ДЕЙСТВИЕ, snap key …
        "annotate" => crate::features::SNAP && w.next().is_none_or(|a| matches!(a, "press" | "release" | "clear")) && one(&mut w),
        "snap" => crate::features::SNAP && crate::snap::cmd_ok(w),
        // проверка без мыши: click X Y [3 — правой]
        "click" => w.clone().count() >= 2,
        "peek" => one(&mut w),
        "island" => {
            w.next()
                .is_none_or(|k| crate::island::big_kind(k).is_some())
                && one(&mut w)
        }
        "settings" => w.next().is_none_or(|t| t == "shelf" || crate::settings::find(t).is_some() || crate::setnew::has(t)) && one(&mut w),
        "popup" => {
            w.next()
                .is_some_and(|k| crate::popups::KINDS.contains(&k) && crate::features::popup_on(k))
                && one(&mut w)
        }
        "media" => {
            w.next().is_some_and(|a| {
                matches!(
                    a,
                    "play-pause" | "play" | "pause" | "stop" | "next" | "previous" | "player"
                )
            }) && one(&mut w)
        }
        // путь к картинке (с пробелами) или пусто — пиксельные из палитры
        "wallpaper" => true,
        "wallpapers" => cmd.strip_prefix("wallpapers ").and_then(crate::wall::parse_wall_set).is_some(),
        "wallpaper-output" => cmd.strip_prefix("wallpaper-output ").and_then(crate::wall::parse_wall_output).is_some(),
        _ => false,
    }
}

fn send(y: &Sty, cmd: &str) -> i32 {
    if crate::ipc::send(cmd) {
        0
    } else {
        eprintln!(
            " {} {}",
            y.bad("✕"),
            crate::tf!(
                "шелл не запущен (hikari или войди в сеанс {})",
                "the shell is not running (run hikari, or log into a {} session)",
                crate::wm::NAME
            )
        );
        1
    }
}

fn palette(y: &Sty, args: &[&str]) -> i32 {
    let _guard = match crate::config::settings_lock() {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let mut s = match Settings::read() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    match args.first() {
        None => {
            y.section(&crate::tf!("палитры", "palettes"));
            let cur = s.accent_rgb();
            for p in crate::theme::PRESETS {
                let mark = if p.accent == cur {
                    y.acc("●")
                } else {
                    " ".into()
                };
                let name = if crate::i18n::translated() {
                    p.id.to_string()
                } else {
                    format!("{} · {}", p.id, p.name)
                }; // i18n-ok: preset names are Russian data
                println!(
                    "   {mark} {} {}  {}",
                    y.swatch(p.accent),
                    y.bold(&format!("{:<8}", p.id)),
                    y.dim(&format!("#{:06x}  {name}", p.accent))
                );
            }
            if s.wall_accent {
                println!(
                    "   {} {} {}  {}",
                    y.acc("●"),
                    y.swatch(cur),
                    y.bold(&format!("{:<8}", "wallpaper")),
                    y.dim(&crate::tf!(
                        "#{:06x}  из обоев",
                        "#{:06x}  from the wallpaper",
                        cur
                    ))
                );
            } else if crate::theme::PRESETS.iter().all(|p| p.accent != cur) {
                println!(
                    "   {} {} {}",
                    y.acc("●"),
                    y.swatch(cur),
                    y.bold(&format!("#{cur:06x}"))
                );
            }
            println!("\n   {}\n", y.dim(&crate::tf!("сменить: hikari palette ash  ·  свой цвет: hikari palette '#3a9fd0'  ·  из обоев: hikari palette wallpaper", "switch: hikari palette ash  ·  own colour: hikari palette '#3a9fd0'  ·  from the wallpaper: hikari palette wallpaper")));
            0
        }
        Some(&"wallpaper") => {
            // акцент из обоев (#26): его достаёт шелл, когда перечитает настройки, и пересчитывает с каждой новой картинкой
            s.wall_accent = true;
            if crate::config::write_atomic(&crate::config::settings_path(), &s.to_json()).is_err() {
                return 1;
            }
            println!(
                " {} {}",
                y.bold("wallpaper"),
                y.dim(&crate::tf!(
                    "— палитра пойдёт за обоями",
                    "— the palette follows the wallpaper"
                ))
            );
            0
        }
        Some(v) => {
            if crate::theme::parse_hex(v).is_some() {
                s.accent = v.to_string();
            } else if let Some(p) = crate::theme::PRESETS.iter().find(|p| p.id == *v) {
                s.palette = p.id.into();
                s.accent.clear();
            } else {
                eprintln!(
                    " {} {}",
                    y.bad("✕"),
                    crate::tf!(
                        "нет такой палитры: {} (hikari palette — список)",
                        "no such palette: {} (hikari palette lists them)",
                        v
                    )
                );
                return 2;
            }
            // выбрана руками: обои больше не перекрашивают
            s.wall_accent = false;
            s.accent2.clear();
            if crate::config::write_atomic(&crate::config::settings_path(), &s.to_json()).is_err() {
                return 1;
            }
            println!(
                " {} {} {}",
                y.swatch(s.accent_rgb()),
                y.bold(v),
                y.dim(&crate::tf!(
                    "— шелл перекрасит всё сам",
                    "— the shell recolours everything itself"
                ))
            );
            0
        }
    }
}

fn restart(y: &Sty, force: bool) -> i32 {
    if !force && crate::wm::game_focused() {
        eprintln!(
            " {} {}",
            y.warn("!"),
            crate::tf!(
                "в фокусе игра — не перезапускаю (hikari restart --force)",
                "a game has focus: not restarting (hikari restart --force)"
            )
        );
        return 3;
    }
    send(y, "restart")
}

/// шапка запуска в логе: версия, компоновщик, модули, libc
pub fn log_head() -> String {
    let m = crate::features::list();
    format!(
        "hikari {} · {} · {} · {}",
        env!("CARGO_PKG_VERSION"),
        crate::wm::NAME,
        if m.is_empty() { "core".to_string() } else { m.join(", ") },
        if cfg!(target_env = "musl") { "musl" } else { "glibc" },
    )
}

pub fn run(args: &[String]) -> i32 {
    let set = Settings::load();
    crate::i18n::set(&set.lang);
    let y = Sty::new(&set);
    let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    // `… | head` не должен падать с паникой
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    match a.first().copied() {
        None | Some("help") | Some("-h") | Some("--help") => {
            match a.get(1).copied() {
                Some("msg") => help_msg(&y),
                Some("config") => {
                    let _ = crate::cli::config(&["help".to_string()]);
                }
                _ => help(&y),
            }
            0
        }
        Some("--version") | Some("-V") | Some("version") => {
            let m = crate::features::list();
            println!(
                "hikari {} ({})",
                env!("CARGO_PKG_VERSION"),
                if m.is_empty() {
                    "core".to_string()
                } else {
                    m.join(", ")
                }
            );
            0
        }
        Some("log") => {
            let p = hikari_px::log::path();
            match a.get(1).copied() {
                Some("path") => println!("{}", p.display()),
                n => print!("{}", hikari_px::log::tail(n.and_then(|n| n.parse().ok()).unwrap_or(200))),
            }
            0
        }
        Some("cutout") => crate::cutout::cli(&a[1..]),
        Some("msg") => {
            let cmd = a[1..].join(" ");
            if cmd.is_empty() {
                help_msg(&y);
                return 2;
            }
            if !msg_ok(&cmd) {
                eprintln!(
                    " {} {}",
                    y.bad("✕"),
                    crate::tf!(
                        "шелл не знает такой команды: {} (hikari help msg)",
                        "the shell has no such command: {} (hikari help msg)",
                        cmd
                    )
                );
                return 2;
            }
            let rc = send(&y, &cmd);
            if rc == 0 && cmd == "ping" {
                println!("pong");
            }
            rc
        }
        Some("restart") => restart(&y, a.contains(&"--force")),
        // для хоткея: то же, что `msg launcher [center]`
        Some("launcher") => {
            let cmd = a.join(" ");
            if !msg_ok(&cmd) {
                eprintln!(
                    " {} {}",
                    y.bad("✕"),
                    crate::tf!(
                        "шелл не знает такой команды: {} (hikari help msg)",
                        "the shell has no such command: {} (hikari help msg)",
                        cmd
                    )
                );
                return 2;
            }
            send(&y, &cmd)
        }
        // для хоткея: то же, что `msg snap …`
        Some("snap" | "annotate") if crate::features::SNAP => {
            let cmd = a.join(" ");
            if !msg_ok(&cmd) {
                eprintln!(
                    " {} {}",
                    y.bad("✕"),
                    crate::tf!(
                        "шелл не знает такой команды: {} (hikari help msg)",
                        "the shell has no such command: {} (hikari help msg)",
                        cmd
                    )
                );
                return 2;
            }
            send(&y, &cmd)
        }
        // текст с картинки в stdout (tesseract, тот же разбор, что у кнопки «текст» скриншота)
        Some("ocr") if crate::features::SNAP => crate::ocr::cli(&args[1..]),
        // для хоткея: то же, что `msg clipboard …`; list и clear — с диска, без шелла
        Some("clipboard") if crate::features::CLIPBOARD => match a.get(1).copied() {
            Some("list") => crate::clipboard::print_list(),
            Some("clear")
                if !crate::ipc::send(if a.contains(&"--all") || a.contains(&"all") {
                    "clipboard clear all"
                } else {
                    "clipboard clear"
                }) =>
            {
                crate::clipboard::clear_offline(a.contains(&"--all") || a.contains(&"all"))
            }
            Some("clear") => 0,
            _ => {
                let cmd = a.join(" ");
                if !msg_ok(&cmd) {
                    eprintln!(
                        " {} {}",
                        y.bad("✕"),
                        crate::tf!(
                            "шелл не знает такой команды: {} (hikari help msg)",
                            "the shell has no such command: {} (hikari help msg)",
                            cmd
                        )
                    );
                    return 2;
                }
                send(&y, &cmd)
            }
        },
        Some("theme") => match a.get(1) {
            Some(&w @ ("save" | "list" | "apply" | "remove")) => crate::bundle::run(&y, w, &a[2..]),
            _ => crate::bundle::run(&y, "", &[]),
        },
        Some("palette") => palette(&y, &a[1..]),
        Some("wallpaper") => {
            // шелл живёт в другой папке: путь — абсолютный
            let p = a[1..].join(" ");
            let p = if p.is_empty() {
                p
            } else {
                std::fs::canonicalize(&p)
                    .map(|x| x.display().to_string())
                    .unwrap_or(p)
            };
            send(&y, format!("wallpaper {p}").trim())
        }
        Some("config") => crate::cli::config(&args[1..]),
        Some(c) => {
            eprintln!(
                " {} {}",
                y.bad("✕"),
                crate::tf!(
                    "нет такой команды: {} (hikari help)",
                    "no such command: {} (hikari help)",
                    c
                )
            );
            2
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn msg_commands() {
        for ok in [
            "power",
            "popup cal",
            "popup media",
            "settings color",
            "settings keys",
            "wallpaper /a b.png",
            "wallpaper",
            "wallpaper-output DP-1",
            "wallpaper-output DP-1 --palette",
            r#"wallpapers {"primary":"DP-1","paths":{"DP-1":"","HDMI-A-1":""}}"#,
            "night",
            "touchpad on",
            "touchpad off",
            "caffeine",
            "launcher",
            "launcher query 2+2",
            "launcher --emoji",
            "launcher key down",
        ] {
            assert!(super::msg_ok(ok), "{ok}");
        }
        for bad in [
            "cal",
            "popup foo",
            "settings nope",
            "power now",
            "caffeine bogus",
            "touchpad",
            "touchpad toggle",
            "touchpad on off",
            "launcher nope",
            "launcher key left",
            "wallpaper-output",
            "wallpaper-output DP-1 relative.png",
            r#"wallpapers {"primary":"DP-1","paths":{}}"#,
            "",
        ] {
            assert!(!super::msg_ok(bad), "{bad}");
        }
    }
}
