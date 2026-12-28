// Перекраска чужих программ по палитре шелла, как у Noctalia: только выбранные (настройки → цвет →
// программы), только цвета — никаких своих тем, иконок и курсоров. Каждая программа получает
// свой файл цветов рядом с конфигом и одну строку подключения в нём; выключил — строка уходит,
// остальной конфиг не трогается.

use crate::config::config_dir;
use crate::gfx::C;
use crate::theme::Theme;
use std::path::{Path, PathBuf};

/// программы: ключ (themeApps), имя, что пишется
pub const APPS: &[(&str, &str, &str)] = &[
    (
        "gtk",
        "GTK 3 и 4",
        "@define-color в gtk.css, тёмная или светлая схема",
    ),
    ("qt", "Qt (qt6ct, qt5ct)", "цветовая схема qt6ct и qt5ct"),
    ("kitty", "kitty", "include в kitty.conf"),
    ("ghostty", "Ghostty", "hikari-colors.ghostty"),
    ("foot", "foot", "include в foot.ini"),
    ("alacritty", "alacritty", "import в alacritty.toml"),
    ("fuzzel", "fuzzel", "include в fuzzel.ini"),
    ("hyprland", "Hyprland", "рамки окон через IPC, без правки конфига"),
    ("niri", "niri", "рамки окон: include в конце config.kdl"),
    (
        "umbriel",
        "umbriel",
        "рамки, вкладки, обзор: hikari-colors.toml в include",
    ),
    (
        "icons",
        "значки папок",
        "Neuwaita — папка цвета акцента, Papirus — ближайший цвет папок",
    ),
];

/// программы, что можно перекрасить в этой сборке: значки папок — только с фичей recolor, рамки
/// компоновщика — только в сборке под него
pub fn apps() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> + Clone {
    APPS.iter().chain(crate::appthemes::APPS.iter()).filter(|a| {
        (a.0 != "icons" || crate::features::RECOLOR)
            && (a.0 != "niri" || crate::features::NIRI)
            && (a.0 != "hyprland" || crate::features::HYPRLAND)
            && (a.0 != "umbriel" || crate::features::UMBRIEL)
    })
}

/// метка наших строк и файлов
pub(crate) const MARK: &str = "hikari";

/// всё, что нужно для перекраски, — снимок темы (в нить уходит копия)
#[derive(Clone)]
pub struct Pal {
    pub(crate) bg: C,
    pub(crate) panel: C,
    pub(crate) surface: C,
    pub(crate) surface_hi: C,
    pub(crate) code_bg: C,
    pub(crate) border: C,
    pub(crate) dim: C,
    pub(crate) accent: C,
    pub(crate) deep: C,
    pub(crate) bright: C,
    pub(crate) selection: C,
    pub(crate) text: C,
    pub(crate) text_dim: C,
    pub(crate) text_faint: C,
    pub(crate) text_hi: C,
    pub(crate) on_accent: C,
    pub(crate) ok: C,
    pub(crate) warn: C,
    pub(crate) light: bool,
}

impl Pal {
    pub fn of(t: &Theme) -> Pal {
        Pal {
            bg: t.bg,
            panel: t.panel,
            surface: t.surface,
            surface_hi: t.surface_hi,
            code_bg: t.code_bg,
            border: t.border,
            dim: t.dim,
            // программы красим тоном: включённое у шелла белое, для чужих окон это не акцент
            accent: t.seed,
            deep: crate::theme::scale_v(t.seed, 1.0 / 1.6),
            bright: crate::theme::scale_v(t.seed, 1.15),
            selection: t.selection,
            text: t.text,
            text_dim: t.text_dim,
            text_faint: t.text_faint,
            text_hi: t.text_hi,
            on_accent: if crate::theme::lightness(t.seed) > 0.6 { C::hex(0x0c0d0b) } else { crate::theme::WHITE },
            ok: t.ok,
            warn: t.warn,
            light: t.light,
        }
    }

    /// 16 цветов терминала: ANSI чуть в сторону акцента; на светлом фоне — темнее
    pub(crate) fn ansi(&self) -> [C; 16] {
        let t = |h: u32| {
            let c = C(0xff000000 | h).lerp(self.accent, 0.18);
            if self.light {
                C(0xff000000 | scale(c.0, 0.7))
            } else {
                c
            }
        };
        let red = |d: u32, l: u32| C(0xff000000 | if self.light { l } else { d });
        [
            if self.light {
                self.text_dim
            } else {
                self.panel
            },
            red(0xd0352d, 0xb02a22),
            t(0x78b86a),
            t(0xd9a03a),
            t(0x5a7fa8),
            t(0x9a5aa0),
            t(0x4f9a96),
            self.text_dim,
            self.text_faint,
            red(0xff5a4c, 0xd0352d),
            t(0xa2d692),
            t(0xf0c46a),
            t(0x86a6c8),
            t(0xc486c8),
            t(0x7cc2bc),
            self.text,
        ]
    }
}

fn scale(rgb: u32, k: f32) -> u32 {
    let ch = |s: u32| (((rgb >> s) & 255) as f32 * k).round().clamp(0.0, 255.0) as u32;
    ch(16) << 16 | ch(8) << 8 | ch(0)
}

pub(crate) fn h(c: C) -> String {
    c.hex_str()
}

/// без «#»
pub(crate) fn hs(c: C) -> String {
    c.hex_str().trim_start_matches('#').to_string()
}

pub(crate) fn write(p: &Path, text: &str) {
    let _ = crate::config::write_atomic(p, text);
}

/// дописать строку подключения в конец конфига (если её там нет); ссылку (stow, Home Manager)
/// пишем насквозь, а не подменяем файлом
pub(crate) fn attach(conf: &Path, line: &str, before: &str) {
    let t = std::fs::read_to_string(conf).unwrap_or_default();
    if t.lines().any(|l| l.trim() == line) {
        return;
    }
    let sep = if t.is_empty() || t.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let text = format!("{t}{sep}\n// {MARK}: palette (settings → color → apps)\n{before}{line}\n")
        .replace("// ", comment(conf));
    put(conf, &text);
}

/// префикс комментария по формату файла
pub(crate) fn comment(conf: &Path) -> &'static str {
    match conf.extension().and_then(|e| e.to_str()) {
        Some("kdl" | "js") => "// ",
        Some("css") => "/* ",
        _ => "# ",
    }
}

/// убрать наши строки: метку, строку подключения и (для ini) наш заголовок секции после метки
pub(crate) fn detach(conf: &Path, line: &str) {
    let Ok(t) = std::fs::read_to_string(conf) else {
        return;
    };
    let mut out: Vec<&str> = vec![];
    let mut after_mark = false;
    for l in t.lines() {
        let tl = l.trim();
        if tl.contains(&format!("{MARK}: palette")) {
            after_mark = true;
            continue;
        }
        if tl == line || (after_mark && tl.starts_with('[')) {
            continue;
        }
        after_mark = false;
        out.push(l);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let text = out.join("\n") + "\n";
    if text != t {
        put(conf, &text);
    }
}

pub(crate) fn put(conf: &Path, text: &str) {
    if let Err(e) = try_put(conf, text) {
        hikari_px::logln!("hikari: {}: {e}", conf.display());
    }
}

fn try_put(conf: &Path, text: &str) -> std::io::Result<()> {
    if conf.is_symlink() {
        std::fs::write(conf, text)
    } else {
        crate::config::write_atomic(conf, text)
    }
}

pub(crate) fn cfg(rel: &str) -> PathBuf {
    config_dir().join(rel)
}

/// перекрасить выбранные программы и отцепить остальные. Медленные вызовы (gsettings, pkill) —
/// здесь же: зовётся из нити
pub fn apply(p: &Pal, apps: &[String], source: &str) -> bool {
    let on = |id: &str| apps.iter().any(|a| a == id);
    gtk(p, on("gtk"));
    qt(p, on("qt"));
    kitty(p, on("kitty"));
    ghostty(p, on("ghostty"));
    foot(p, on("foot"));
    alacritty(p, on("alacritty"));
    fuzzel(p, on("fuzzel"));
    if crate::features::NIRI {
        niri(p, on("niri"));
    }
    #[cfg(feature = "umbriel")]
    umbriel(p, on("umbriel"));
    #[cfg(feature = "hyprland")]
    crate::wm::set_borders(on("hyprland").then_some([p.accent.0, p.border.0]));
    let changed = icons(p, on("icons") && crate::features::RECOLOR, source);
    crate::appthemes::apply(p, &on);
    changed
}

fn gtk(p: &Pal, on: bool) {
    let line = format!("@import url(\"{MARK}-colors.css\");");
    for v in ["gtk-3.0", "gtk-4.0"] {
        let dir = cfg(v);
        let main = dir.join("gtk.css");
        if !on {
            detach(&main, &line);
            continue;
        }
        let side = |a: C, b: C| a.lerp(b, 0.5);
        let d: [(&str, String); 27] = [
            ("accent_color", h(p.bright)),
            ("accent_bg_color", h(p.accent)),
            ("accent_fg_color", h(p.on_accent)),
            ("destructive_bg_color", h(p.deep)),
            ("success_color", h(p.ok)),
            ("warning_color", h(p.warn)),
            ("window_bg_color", h(p.panel)),
            ("window_fg_color", h(p.text)),
            ("view_bg_color", h(p.bg)),
            ("view_fg_color", h(p.text)),
            ("headerbar_bg_color", h(p.panel)),
            ("headerbar_fg_color", h(p.text)),
            ("headerbar_border_color", h(p.border)),
            ("headerbar_backdrop_color", h(p.bg)),
            ("sidebar_bg_color", h(side(p.bg, p.panel))),
            ("sidebar_fg_color", h(p.text)),
            ("sidebar_backdrop_color", h(p.bg)),
            ("card_bg_color", h(p.surface)),
            ("card_fg_color", h(p.text)),
            ("dialog_bg_color", h(p.panel)),
            ("dialog_fg_color", h(p.text)),
            ("popover_bg_color", h(p.panel)),
            ("popover_fg_color", h(p.text)),
            ("thumbnail_bg_color", h(p.surface)),
            ("thumbnail_fg_color", h(p.text)),
            ("borders", h(p.border)),
            ("theme_selected_bg_color", h(p.selection)),
        ];
        let mut css = format!(
            "/* {MARK}: written by the shell from its palette; rewritten on every change */\n"
        );
        for (k, v) in d {
            css += &format!("@define-color {k} {v};\n");
        }
        // старые темы GTK3 читают свои имена
        for (k, v) in [
            ("theme_bg_color", p.panel),
            ("theme_fg_color", p.text),
            ("theme_base_color", p.bg),
            ("theme_text_color", p.text),
            ("theme_selected_fg_color", p.text_hi),
        ] {
            css += &format!("@define-color {k} {};\n", h(v));
        }
        write(&dir.join(format!("{MARK}-colors.css")), &css);
        // @import — первой строкой: в CSS он после правил не действует
        let t = std::fs::read_to_string(&main).unwrap_or_default();
        if !t.lines().any(|l| l.trim() == line) {
            put(
                &main,
                &format!("/* {MARK}: palette (settings → color → apps) */\n{line}\n{t}"),
            );
        }
    }
    if on && crate::proc::which("gsettings") {
        let scheme = if p.light {
            "prefer-light"
        } else {
            "prefer-dark"
        };
        let _ = std::process::Command::new("gsettings")
            .args(["set", "org.gnome.desktop.interface", "color-scheme", scheme])
            .output();
    }
    if on {
        gtk_variant(p.light);
    }
}

/// тема GTK в пару к схеме: Electron (Discord, Claude) и старые программы смотрят не только на
/// color-scheme, но и на имя темы (adw-gtk3-dark). Меняется только суффикс -dark у своей темы, и
/// только если вторая из пары установлена. gtk-application-prefer-dark-theme — всегда 0: GTK
/// читает его один раз при запуске программы, и Chromium на смене темы спрашивал бы старое «тёмная»
/// поверх светлой схемы из портала — программа светлела и тут же темнела обратно
fn gtk_variant(light: bool) {
    let get = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
        .output();
    let cur = get
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .trim_matches('\'')
                .to_string()
        })
        .unwrap_or_default();
    if let Some(want) = variant_name(&cur, light).filter(|w| theme_installed(w)) {
        let _ = std::process::Command::new("gsettings")
            .args(["set", "org.gnome.desktop.interface", "gtk-theme", &want])
            .output();
    }
    for v in ["gtk-3.0", "gtk-4.0"] {
        let conf = cfg(v).join("settings.ini");
        let Ok(t) = std::fs::read_to_string(&conf) else {
            continue;
        };
        let mut kv = vec![("gtk-application-prefer-dark-theme", "0".to_string())];
        if let Some(want) = t
            .lines()
            .find_map(|l| l.trim().strip_prefix("gtk-theme-name="))
            .and_then(|n| variant_name(n.trim(), light))
            .filter(|w| theme_installed(w))
        {
            kv.push(("gtk-theme-name", want));
        }
        set_ini(&conf, "Settings", &kv);
    }
}

/// имя пары к теме: светлая — без -dark, тёмная — с ним; None — менять нечего
fn variant_name(cur: &str, light: bool) -> Option<String> {
    let base = cur.strip_suffix("-dark").unwrap_or(cur);
    let want = if light {
        base.to_string()
    } else {
        format!("{base}-dark")
    };
    (!base.is_empty() && want != cur).then_some(want)
}

fn theme_installed(name: &str) -> bool {
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
    [
        home.join(".themes"),
        home.join(".local/share/themes"),
        std::path::PathBuf::from("/usr/share/themes"),
    ]
    .iter()
    .any(|d| d.join(name).is_dir())
}

fn qt(p: &Pal, on: bool) {
    // роли QPalette по порядку: WindowText, Button, Light, Midlight, Dark, Mid, Text, BrightText,
    // ButtonText, Base, Window, Shadow, Highlight, HighlightedText, Link, LinkVisited,
    // AlternateBase, NoRole, ToolTipBase, ToolTipText, PlaceholderText
    let black = C(0xff000000);
    let act = [
        p.text,
        p.surface,
        p.border,
        p.surface_hi,
        p.code_bg,
        p.panel,
        p.text,
        p.text_hi,
        p.text,
        p.bg,
        p.panel,
        black,
        p.selection,
        p.text_hi,
        p.bright,
        p.accent,
        p.bg.lerp(p.panel, 0.6),
        black,
        p.panel,
        p.text,
        p.text_faint,
    ];
    let mut dis = act;
    for i in [0, 6, 8, 13, 19] {
        dis[i] = p.text_faint;
    }
    dis[12] = p.surface_hi;
    let mut ina = act;
    ina[12] = p.dim;
    let j = |xs: &[C; 21]| {
        xs.iter()
            .map(|c| format!("#ff{}", hs(*c)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let scheme = format!(
        "[ColorScheme]\nactive_colors={}\ndisabled_colors={}\ninactive_colors={}\n",
        j(&act),
        j(&dis),
        j(&ina)
    );
    for v in ["qt6ct", "qt5ct"] {
        let dir = cfg(v);
        let file = dir.join(format!("colors/{MARK}.conf"));
        let conf = dir.join(format!("{v}.conf"));
        if on {
            // qt5ct без qt5ct не нужен
            if v == "qt5ct" && !dir.is_dir() && !crate::proc::which("qt5ct") {
                continue;
            }
            write(&file, &scheme);
            set_ini(
                &conf,
                "Appearance",
                &[
                    ("color_scheme_path", file.display().to_string()),
                    ("custom_palette", "true".into()),
                ],
            );
        } else if std::fs::read_to_string(&conf)
            .is_ok_and(|t| t.contains(&format!("colors/{MARK}.conf")))
        {
            set_ini(&conf, "Appearance", &[("custom_palette", "false".into())]);
        }
    }
}

/// ключи в секции ini: заменить или дописать; секции нет — добавить
pub(crate) fn set_ini(conf: &Path, sec: &str, kv: &[(&str, String)]) {
    let t = std::fs::read_to_string(conf).unwrap_or_default();
    let mut lines: Vec<String> = t.lines().map(String::from).collect();
    let head = format!("[{sec}]");
    let start = match lines.iter().position(|l| l.trim() == head) {
        Some(i) => i,
        None => {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.push(head);
            lines.len() - 1
        }
    };
    for (k, v) in kv {
        let end = lines
            .iter()
            .skip(start + 1)
            .position(|l| l.trim_start().starts_with('['))
            .map(|i| start + 1 + i)
            .unwrap_or(lines.len());
        let item = format!("{k}={v}");
        match (start + 1..end).find(|&i| lines[i].split('=').next().map(str::trim) == Some(k)) {
            Some(i) => lines[i] = item,
            None => lines.insert(end, item),
        }
    }
    let text = lines.join("\n") + "\n";
    if text != t {
        put(conf, &text);
    }
}

fn kitty(p: &Pal, on: bool) {
    let dir = cfg("kitty");
    let line = format!("include {MARK}-colors.conf");
    if !on {
        detach(&dir.join("kitty.conf"), &line);
        return;
    }
    if !dir.is_dir() && !crate::proc::which("kitty") {
        return;
    }
    let a = p.ansi();
    let mut cols: Vec<(String, C)> = vec![
        ("foreground".into(), p.text),
        ("background".into(), p.bg),
        ("selection_foreground".into(), p.text_hi),
        ("selection_background".into(), p.selection),
        ("cursor".into(), p.bright),
        ("cursor_text_color".into(), p.bg),
        ("url_color".into(), p.bright),
        ("active_border_color".into(), p.accent),
        ("inactive_border_color".into(), p.border),
        ("bell_border_color".into(), p.bright),
        ("active_tab_foreground".into(), p.on_accent),
        ("active_tab_background".into(), p.accent),
        ("inactive_tab_foreground".into(), p.text_dim),
        ("inactive_tab_background".into(), p.panel),
        ("tab_bar_background".into(), p.bg),
    ];
    cols.extend(a.iter().enumerate().map(|(i, c)| (format!("color{i}"), *c)));
    let body: String = cols
        .iter()
        .map(|(k, c)| format!("{k:<24}{}\n", h(*c)))
        .collect();
    write(
        &dir.join(format!("{MARK}-colors.conf")),
        &format!("# {MARK}: written by the shell from its palette\n{body}"),
    );
    attach(&dir.join("kitty.conf"), &line, "");
    let _ = std::process::Command::new("pkill")
        .args(["-USR1", "-x", "kitty"])
        .output();
}

fn ghostty(p: &Pal, on: bool) {
    let dir = cfg("ghostty");
    if !dir.is_dir() && (!on || !crate::proc::which("ghostty")) {
        return;
    }
    let changed = match ghostty_files(&dir, p, on) {
        Ok(changed) => changed,
        Err(e) => {
            hikari_px::logln!("hikari: {}: {e}", dir.display());
            return;
        }
    };
    if changed {
        // Ghostty на Linux перечитывает конфиг по SIGUSR2. Не трогаем процессы
        // без обработчика (у них действие сигнала по умолчанию — завершение).
        let _ = std::process::Command::new("pkill")
            .args(["--require-handler", "-USR2", "-u"])
            .arg(unsafe { libc::geteuid() }.to_string())
            .args(["-x", "ghostty"])
            .output();
    }
}

/// Убираем только пару служебных строк. Учитываем CRLF и отсутствие последнего перевода строки.
fn ghostty_config(text: &str, block: &str, on: bool) -> String {
    let (comment, include) = block.trim().split_once('\n').unwrap();
    let mut lines = text.split_inclusive('\n').peekable();
    let mut out = String::new();
    let mut kept = false;
    while let Some(line) = lines.next() {
        if line.trim_end() != comment || !lines.peek().is_some_and(|s| s.trim_end() == include) {
            out.push_str(line);
            continue;
        }
        let directive = lines.next().unwrap();
        if on && !kept {
            out.push_str(line);
            out.push_str(directive);
            kept = true;
        } else if lines.peek().is_none_or(|s| s.trim().is_empty())
            || out.ends_with("\n\n")
            || out.ends_with("\n\r\n")
        {
            if out.ends_with('\n') {
                out.pop();
            }
            if out.ends_with('\r') {
                out.pop();
            }
        }
    }
    if on && !kept {
        out.push_str(block);
    }
    out
}

// https://ghostty.org/docs/config — с 1.2.3 конфиг называется config.ghostty.
// config-file читается после него, относительный путь отсчитывается от самого конфига.
fn ghostty_files(dir: &Path, p: &Pal, on: bool) -> std::io::Result<bool> {
    const BLOCK: &str =
        "\n# hikari: palette (settings → color → apps)\nconfig-file = ?hikari-colors.ghostty\n";
    const HEADER: &str = "# hikari: written by the shell from its palette\n";
    let colors = dir.join("hikari-colors.ghostty");
    let mut changed = false;
    let prev = std::fs::read_to_string(&colors);
    if on {
        if colors.is_symlink()
            || (colors.exists() && !prev.as_ref().is_ok_and(|s| s.starts_with(HEADER)))
        {
            return Ok(false);
        }
        let mut body = HEADER.to_string();
        for (key, c) in [
            ("foreground", p.text),
            ("background", p.bg),
            ("selection-foreground", p.text_hi),
            ("selection-background", p.selection),
            ("cursor-color", p.bright),
            ("cursor-text", p.bg),
        ] {
            body.push_str(&format!("{key} = {}\n", h(c)));
        }
        for (i, c) in p.ansi().into_iter().enumerate() {
            body.push_str(&format!("palette = {i}={}\n", h(c)));
        }
        if prev.as_ref().ok() != Some(&body) {
            crate::config::write_atomic(&colors, &body)?;
            changed = true;
        }
    }

    let modern = dir.join("config.ghostty");
    let legacy = dir.join("config");
    let use_modern = modern.exists() || !legacy.exists();
    for (conf, active) in [(legacy, !use_modern), (modern, use_modern)] {
        let text = match std::fs::read_to_string(&conf) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && on && active => String::new(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let next = ghostty_config(&text, BLOCK, on && active);
        if next != text {
            try_put(&conf, &next)?;
            changed = true;
        }
    }
    if !on && prev.is_ok_and(|s| s.starts_with(HEADER)) && !colors.is_symlink() {
        std::fs::remove_file(colors)?;
        changed = true;
    }
    Ok(changed)
}

fn foot(p: &Pal, on: bool) {
    let dir = cfg("foot");
    let file = dir.join(format!("{MARK}-colors.ini"));
    let line = format!("include={}", file.display());
    if !on {
        detach(&dir.join("foot.ini"), &line);
        return;
    }
    if !dir.is_dir() && !crate::proc::which("foot") {
        return;
    }
    let a = p.ansi();
    // foot 1.22: [colors] стала [colors-dark] (старое имя читается с предупреждением)
    let sec = std::process::Command::new("foot")
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout).to_string();
            let v: Vec<u32> = s
                .split(|c: char| !c.is_ascii_digit())
                .filter(|x| !x.is_empty())
                .take(2)
                .filter_map(|x| x.parse().ok())
                .collect();
            (v.len() == 2).then(|| (v[0], v[1]) >= (1, 22))
        })
        .map_or("colors", |new| if new { "colors-dark" } else { "colors" });
    let mut l = vec![
        format!("# {MARK}: written by the shell from its palette"),
        format!("[{sec}]"),
    ];
    l.push(format!("foreground={}", hs(p.text)));
    l.push(format!("background={}", hs(p.bg)));
    l.push(format!("selection-foreground={}", hs(p.text_hi)));
    l.push(format!("selection-background={}", hs(p.selection)));
    l.push(format!("cursor={} {}", hs(p.bg), hs(p.bright)));
    l.push(format!("urls={}", hs(p.bright)));
    for i in 0..8 {
        l.push(format!("regular{i}={}", hs(a[i])));
    }
    for i in 0..8 {
        l.push(format!("bright{i}={}", hs(a[i + 8])));
    }
    write(&file, &(l.join("\n") + "\n"));
    attach(&dir.join("foot.ini"), &line, "[main]\n");
}

fn alacritty(p: &Pal, on: bool) {
    let dir = cfg("alacritty");
    let file = dir.join(format!("{MARK}-colors.toml"));
    let conf = dir.join("alacritty.toml");
    let line = format!("import = [\"{}\"]", file.display());
    if !on {
        detach(&conf, &line);
        return;
    }
    if !dir.is_dir() && !crate::proc::which("alacritty") {
        return;
    }
    let a = p.ansi();
    let names = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    let mut t = format!("# {MARK}: written by the shell from its palette\n[colors.primary]\nforeground = \"{}\"\nbackground = \"{}\"\n", h(p.text), h(p.bg));
    t += &format!(
        "[colors.cursor]\ntext = \"{}\"\ncursor = \"{}\"\n",
        h(p.bg),
        h(p.bright)
    );
    t += &format!(
        "[colors.selection]\ntext = \"{}\"\nbackground = \"{}\"\n",
        h(p.text_hi),
        h(p.selection)
    );
    for (sec, off) in [("normal", 0), ("bright", 8)] {
        t += &format!("[colors.{sec}]\n");
        for (i, n) in names.iter().enumerate() {
            t += &format!("{n} = \"{}\"\n", h(a[i + off]));
        }
    }
    write(&file, &t);
    // своя секция [general] в конфиге — вторую дописать нельзя (TOML): тогда import — руками
    let cur = std::fs::read_to_string(&conf).unwrap_or_default();
    if !cur.lines().any(|l| l.trim() == "[general]") {
        attach(&conf, &line, "[general]\n");
    }
}

fn fuzzel(p: &Pal, on: bool) {
    let dir = cfg("fuzzel");
    let file = dir.join(format!("{MARK}-colors.ini"));
    let line = format!("include={}", file.display());
    if !on {
        detach(&dir.join("fuzzel.ini"), &line);
        return;
    }
    if !dir.is_dir() && !crate::proc::which("fuzzel") {
        return;
    }
    let ff = |c: C| format!("{}ff", hs(c));
    let t = format!(
        "# {MARK}: written by the shell from its palette\n[colors]\nbackground={}\ntext={}\nprompt={}\nplaceholder={}\ninput={}\nmatch={}\nselection={}\nselection-text={}\nselection-match={}\ncounter={}\nborder={}\n",
        format!("{}f2", hs(p.panel)),
        ff(p.text),
        ff(p.accent),
        ff(p.text_faint),
        ff(p.text),
        ff(p.bright),
        ff(p.selection),
        ff(p.text_hi),
        ff(p.bright),
        ff(p.text_dim),
        ff(p.accent)
    );
    write(&file, &t);
    attach(&dir.join("fuzzel.ini"), &line, "[main]\n");
}

fn niri(p: &Pal, on: bool) {
    let dir = cfg("niri");
    let line = format!("include \"{MARK}-colors.kdl\"");
    if !on {
        detach(&dir.join("config.kdl"), &line);
        return;
    }
    if !dir.join("config.kdl").exists() {
        return;
    }
    let (a, b, br) = (h(p.accent), h(p.border), h(p.bright));
    let t = format!(
        "// {MARK}: written by the shell from its palette; rewritten on every change\nlayout {{\n    border {{\n        active-color \"{a}\"\n        inactive-color \"{b}\"\n        urgent-color \"{br}\"\n    }}\n    focus-ring {{\n        active-color \"{a}\"\n        inactive-color \"{b}\"\n        urgent-color \"{br}\"\n    }}\n    tab-indicator {{\n        active-color \"{a}\"\n        inactive-color \"{b}\"\n        urgent-color \"{br}\"\n    }}\n    insert-hint {{\n        color \"{a}60\"\n    }}\n}}\noverview {{\n    backdrop-color \"{}\"\n}}\n",
        h(p.bg)
    );
    write(&dir.join(format!("{MARK}-colors.kdl")), &t);
    // в конце: так наши цвета перекрывают заданные выше
    attach(&dir.join("config.kdl"), &line, "");
}

/// umbriel: цвета — в hikari-colors.toml, подключённый в [include.optional] (он поверх
/// config.toml). Выключено — наш файл убрать: необязательное подключение без файла — не ошибка
#[cfg(feature = "umbriel")]
fn umbriel(p: &Pal, on: bool) {
    use crate::wm::backend;
    let file = backend::config_dir().join(format!("{MARK}-colors.toml"));
    if !on {
        if std::fs::read_to_string(&file).is_ok_and(|t| t.contains(MARK)) {
            let _ = std::fs::remove_file(&file);
        }
        return;
    }
    let q = |c: C| backend::toml_str(&h(c));
    let t = format!(
        "# {MARK}: written by the shell from its palette; rewritten on every change\n[colors]\naccent_primary = {a}\naccent_secondary = {br}\ninsert_hint = {hint}\nbackdrop = {bg}\n\n[colors.border]\nfocused = {a}\nunfocused = {b}\n\n[colors.tab_bar]\nbackground = {panel}\ntext = {dim}\nactive = {a}\nactive_text = {on}\nactive_unfocused = {b}\nactive_unfocused_text = {text}\nurgent = {br}\nurgent_text = {on}\n\n[colors.overview]\nbackground_tint = {bg}\nworkspace_background = {panel}\n",
        a = q(p.accent),
        br = q(p.bright),
        b = q(p.border),
        bg = q(p.bg),
        panel = q(p.panel),
        dim = q(p.text_dim),
        text = q(p.text),
        on = q(p.on_accent),
        hint = backend::toml_str(&format!("{}60", h(p.accent))),
    );
    backend::write_include(&format!("{MARK}-colors.toml"), &t);
}

// ── значки папок ────────────────────────────────────────────────────────────

#[path = "folder_tint.rs"]
mod folder_tint;

fn icons(p: &Pal, on: bool, source: &str) -> bool {
    // Во время установки hikari-icons gsettings на мгновение показывает hicolor.
    // GTK-комплект и его исходник уже определены шеллом до запуска рабочего потока.
    let gtk = crate::icons::system_theme();
    let reported = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .trim_matches('\'')
                .to_string()
        });
    if let Some(cur) = reported.as_deref().filter(|s| s.starts_with("Papirus")) {
        // Прямая тема Papirus: прежний обработчик. Не применяем его к обёрткам.
        papirus(cur, p, on);
        return true;
    }
    let active = match reported {
        Some(cur) if !cur.is_empty() && !(cur == "hicolor" && crate::icontheme::ours(&gtk)) => cur,
        _ => gtk,
    };
    let roots = [
        hikari_px::paths::data_dir().join("icons"),
        hikari_px::paths::home().join(".icons"),
    ];
    folder_tint::apply(&roots, &active, source, on, p)
}

fn user_icons(theme: &str) -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join(".local/share/icons")
        .join(theme)
}

/// цвет fill в style элемента с этим id (style идёт после id); элемента нет — None
fn set_fill(svg: &str, id: &str, color: &str) -> Option<String> {
    let at = svg.find(&format!("id=\"{id}\""))?;
    let tag = svg[at..].split_once('>')?.0;
    let rel = tag.find("style=\"fill:#")?;
    let start = at + rel + "style=\"fill:#".len() - 1;
    let end = start + 7;
    (end <= at + tag.len()
        && svg.as_bytes()[start + 1..end]
            .iter()
            .all(u8::is_ascii_hexdigit))
    .then(|| format!("{}{}{}", &svg[..start], color, &svg[end..]))
}

/// цвета папок papirus-folders (как в шаблоне Noctalia)
const PAPIRUS: &[(&str, u32)] = &[
    ("adwaita", 0x93c0ea),
    ("black", 0x4f4f4f),
    ("blue", 0x5294e2),
    ("bluegrey", 0x607d8b),
    ("breeze", 0x57b8ec),
    ("brown", 0xae8e6c),
    ("carmine", 0xa30002),
    ("cyan", 0x00bcd4),
    ("darkcyan", 0x45abb7),
    ("deeporange", 0xeb6637),
    ("green", 0x87b158),
    ("grey", 0x8e8e8f),
    ("indigo", 0x5c6bc0),
    ("magenta", 0xca71df),
    ("nordic", 0x81a1c1),
    ("orange", 0xee923a),
    ("palebrown", 0xd1bfae),
    ("paleorange", 0xeeca8f),
    ("pink", 0xf06292),
    ("red", 0xe25252),
    ("teal", 0x16a085),
    ("violet", 0x7e57c2),
    ("white", 0xe4e4e4),
    ("yaru", 0x676767),
    ("yellow", 0xf9bd30),
];

fn hsv(c: u32) -> (f32, f32, f32) {
    let (r, g, b) = (
        ((c >> 16) & 255) as f32 / 255.0,
        ((c >> 8) & 255) as f32 / 255.0,
        (c & 255) as f32 / 255.0,
    );
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let h = if d == 0.0 {
        0.0
    } else if mx == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if mx == 0.0 { 0.0 } else { d / mx }, mx)
}

/// ближайший цвет папок: оттенок важнее всего, но только между насыщенными (у серых оттенка нет),
/// потом насыщенность, меньше всего — яркость. Веса — как у Noctalia
fn papirus_nearest(c: u32) -> &'static str {
    let (th, ts, tv) = hsv(c);
    let dist = |p: u32| {
        let (h, s, v) = hsv(p);
        let mut dh = (th - h).abs();
        if dh > 180.0 {
            dh = 360.0 - dh;
        }
        dh /= 180.0;
        10.0 * ts * s * dh * dh + (ts - s).powi(2) + 0.3 * (tv - v).powi(2)
    };
    PAPIRUS
        .iter()
        .min_by(|a, b| dist(a.1).total_cmp(&dist(b.1)))
        .map_or("blue", |p| p.0)
}

/// Papirus: papirus-folders красит папки одним из своих цветов. Только копия темы в
/// ~/.local/share/icons (системную без root не тронуть); выключили — цвет по умолчанию
fn papirus(theme: &str, p: &Pal, on: bool) {
    if !crate::proc::which("papirus-folders") || !user_icons(theme).is_dir() {
        return;
    }
    let mark = PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join(format!(".local/state/{MARK}/papirus-folders"));
    let run = |args: &[&str]| {
        let _ = std::process::Command::new("papirus-folders")
            .args(args)
            .args(["--theme", theme])
            .stdin(std::process::Stdio::null())
            .output();
    };
    if !on {
        if mark.exists() {
            run(&["-D"]);
            let _ = std::fs::remove_file(&mark);
        }
        return;
    }
    let name = papirus_nearest(p.accent.0 & 0xffffff);
    // тот же цвет — не дёргать: papirus-folders переписывает сотни ссылок
    if std::fs::read_to_string(&mark).is_ok_and(|m| m.trim() == name) {
        return;
    }
    run(&["-C", name]);
    if let Some(d) = mark.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&mark, name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_fills_and_papirus_colours() {
        let svg = "<path\n id=\"path6\"\n style=\"fill:#fa8a3f;fill-opacity:1\" /><path fill=\"#a4caee\" id=\"path8\" style=\"fill:#ffdac1;fill-opacity:1\" />";
        let t = set_fill(svg, "path6", "#112233")
            .and_then(|t| set_fill(&t, "path8", "#445566"))
            .unwrap();
        assert!(
            t.contains("fill:#112233")
                && t.contains("fill:#445566")
                && t.contains("fill=\"#a4caee\""),
            "{t}"
        );
        assert!(set_fill(svg, "path9", "#000000").is_none());
        assert_eq!(papirus_nearest(0xe0302a), "red");
        assert_eq!(papirus_nearest(0x3a9fd0), "breeze");
        assert_eq!(papirus_nearest(0x5fae34), "green");
        assert_eq!(papirus_nearest(0x808080), "grey");
    }

    #[test]
    fn gtk_theme_pairs_by_dark_suffix() {
        assert_eq!(
            variant_name("adw-gtk3-dark", true).as_deref(),
            Some("adw-gtk3")
        );
        assert_eq!(
            variant_name("adw-gtk3", false).as_deref(),
            Some("adw-gtk3-dark")
        );
        assert_eq!(variant_name("adw-gtk3", true), None);
        assert_eq!(variant_name("", false), None);
    }

    fn tmp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("hikari-recolor-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    #[test]
    fn attach_then_detach_leaves_the_file_as_it_was() {
        let f = tmp("a").join("foot.ini");
        let orig = "[main]\nfont=Terminus:size=12\n";
        std::fs::write(&f, orig).unwrap();
        attach(&f, "include=/x/colors.ini", "[main]\n");
        attach(&f, "include=/x/colors.ini", "[main]\n");
        let t = std::fs::read_to_string(&f).unwrap();
        assert_eq!(t.matches("include=/x/colors.ini").count(), 1);
        detach(&f, "include=/x/colors.ini");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), orig);
    }

    #[test]
    fn ghostty_duplicate_includes() {
        let block = "\n# marker\nconfig-file = ?test\n";
        let text = format!("font-size = 13{block}{}", block.trim_end());
        let next = ghostty_config(&text, block, true);
        assert_eq!(next.matches("config-file").count(), 1);
        assert_eq!(ghostty_config(&next, block, false), "font-size = 13");
        let text = text.replace('\n', "\r\n");
        assert_eq!(ghostty_config(&text, block, false), "font-size = 13");
    }

    #[test]
    fn ghostty_follows_palette_and_restores_both_configs() {
        let d = tmp("ghostty");
        let modern = d.join("config.ghostty");
        let legacy = d.join("config");
        let colors = d.join("hikari-colors.ghostty");
        let orig = "# https://example.org// notes\nconfig-file = ?user\nfont-size = 17";
        std::fs::write(&legacy, orig).unwrap();
        let pal = |light| Pal::of(&Theme::new(0xab3040, 0.2, 0.9, 0.0, 0.0, light));
        let dark = pal(false);
        assert!(ghostty_files(&d, &dark, true).unwrap());
        assert!(!modern.exists());
        assert!(!ghostty_files(&d, &dark, true).unwrap());
        let body = std::fs::read_to_string(&colors).unwrap();
        assert_eq!(body.matches("palette = ").count(), 16);
        assert!(body.contains(&format!("background = {}", h(dark.bg))));
        assert!(body.contains(&format!("palette = 15={}", h(dark.ansi()[15]))));
        std::fs::write(&modern, orig).unwrap();
        assert!(ghostty_files(&d, &pal(true), true).unwrap());
        assert_ne!(std::fs::read_to_string(&colors).unwrap(), body);
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), orig);
        let text = std::fs::read_to_string(&modern).unwrap();
        assert_eq!(
            text.matches("config-file = ?hikari-colors.ghostty").count(),
            1
        );
        assert!(ghostty_files(&d, &dark, false).unwrap());
        assert_eq!(std::fs::read_to_string(&modern).unwrap(), orig);
        assert!(!colors.exists());
        assert!(!ghostty_files(&d, &dark, false).unwrap());
        std::fs::write(&modern, format!("{text}font-family = monospace\n")).unwrap();
        assert!(ghostty_files(&d, &dark, false).unwrap());
        assert_eq!(
            std::fs::read_to_string(&modern).unwrap(),
            format!("{orig}\nfont-family = monospace\n")
        );
        std::fs::write(&modern, text.trim_end()).unwrap();
        ghostty_files(&d, &dark, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&modern)
                .unwrap()
                .matches("hikari-colors.ghostty")
                .count(),
            1
        );
        ghostty_files(&d, &dark, false).unwrap();
        assert_eq!(std::fs::read_to_string(&modern).unwrap(), orig);
        std::fs::write(&colors, "foreground = #ff00ee").unwrap();
        assert!(!ghostty_files(&d, &dark, true).unwrap());
        assert!(!ghostty_files(&d, &dark, false).unwrap());
        assert_eq!(
            std::fs::read_to_string(&colors).unwrap(),
            "foreground = #ff00ee"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn ini_keys_replaced_in_their_section() {
        let f = tmp("b").join("qt6ct.conf");
        std::fs::write(
            &f,
            "[Appearance]\ncustom_palette=false\nstyle=Fusion\n\n[Fonts]\nfixed=x\n",
        )
        .unwrap();
        set_ini(
            &f,
            "Appearance",
            &[
                ("custom_palette", "true".into()),
                ("color_scheme_path", "/p".into()),
            ],
        );
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("custom_palette=true") && !t.contains("custom_palette=false"));
        assert!(t.find("color_scheme_path=/p").unwrap() < t.find("[Fonts]").unwrap());
    }
}

/// против вложенного umbriel из nest.sh: цвета и курсор пишутся в его конфиг и доходят до него.
/// UMBRIEL_SOCKET=…/target/nest/run/umbriel-wayland-0.sock XDG_CONFIG_HOME=…/target/nest/config \
///   cargo test --features umbriel live_umbriel -- --ignored
#[cfg(all(test, feature = "umbriel"))]
mod live_umbriel {
    use super::*;
    use crate::wm::backend;

    #[test]
    #[ignore]
    fn live_umbriel_colors_cursor() {
        // только песочница nest.sh: настоящий конфиг и сеанс не трогать
        let sock = std::env::var("UMBRIEL_SOCKET").unwrap_or_default();
        let conf = std::env::var("XDG_CONFIG_HOME").unwrap_or_default();
        assert!(
            sock.contains("/target/nest/run/") && std::path::Path::new(&sock).exists(),
            "UMBRIEL_SOCKET — только вложенный umbriel"
        );
        assert!(
            conf.ends_with("/target/nest/config"),
            "XDG_CONFIG_HOME — только песочница nest.sh"
        );
        assert!(backend::config_dir().starts_with(&conf));

        let s = crate::config::Settings::default();
        let t = Theme::new(
            s.accent_rgb(),
            s.tint,
            s.glass_v(),
            s.lift,
            s.inner,
            s.light,
        )
        .apply();
        let p = Pal::of(&t);
        umbriel(&p, true);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let file =
            std::fs::read_to_string(backend::config_dir().join("hikari-colors.toml")).unwrap();
        println!("{file}");
        let got = backend::config_get("colors.border.focused").unwrap();
        // umbriel отвечает с альфой: #rrggbbff
        assert!(
            got.as_str()
                .is_some_and(|g| g.to_lowercase().starts_with(&h(p.accent).to_lowercase())),
            "рамка — акцент: {got}"
        );

        backend::set_cursor("Adwaita", 32);
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(
            backend::config_get("input.cursor.theme")
                .and_then(|v| v.as_str().map(String::from))
                .as_deref(),
            Some("Adwaita")
        );
        assert_eq!(
            backend::config_get("input.cursor.size").and_then(|v| v.as_i64()),
            Some(32)
        );

        // выключили перекраску — наш файл ушёл, include остался (необязательный)
        umbriel(&p, false);
        assert!(!backend::config_dir().join("hikari-colors.toml").exists());
    }
}
