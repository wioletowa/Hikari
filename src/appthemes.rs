// Перекраска программ, у которых нет файла цветов «рядом с конфигом» (recolor.rs): редакторы,
// терминальные утилиты, Discord, Telegram, браузер, Spotify. Пишем свою тему отдельным файлом,
// а в чужой конфиг — самое большее одну строку подключения, которая уходит при выключении.
// Где подключить строкой нельзя, тему выбирают в самой программе (подсказка в настройках).
// Плюс свои шаблоны пользователя: ~/.config/hikari/templates.

use crate::config::{config_dir, data_dir, home};
use crate::gfx::C;
use crate::recolor::{attach, detach, h, hs, put, write, Pal, MARK};
use serde_json::json;
use std::path::{Path, PathBuf};

/// программы этого модуля: ключ (themeApps), имя, что пишется
pub const APPS: &[(&str, &str, &str)] = &[
    (
        "vscode",
        "VS Code, VSCodium",
        "расширение-тема Hikari: выбрать в Color Theme",
    ),
    ("zed", "Zed", "тема Hikari в themes: выбрать в теме"),
    ("nvim", "Neovim", "colors/hikari.lua: :colorscheme hikari"),
    ("tmux", "tmux", "source-file в tmux.conf"),
    ("yazi", "Yazi", "флейвор hikari, [flavor] в theme.toml"),
    ("bat", "bat", "тема hikari, --theme в config"),
    ("btop", "btop", "тема hikari: выбрать в настройках btop"),
    (
        "discord",
        "Discord (Vencord, Vesktop, Equibop, BetterDiscord)",
        "тема hikari.css: включить в темах клиента",
    ),
    (
        "telegram",
        "Telegram",
        "палитра hikari.tdesktop-palette: открыть в Telegram",
    ),
    (
        "firefox",
        "Zen, Firefox",
        "@import в userChrome.css всех профилей",
    ),
    (
        "spicetify",
        "Spotify (Spicetify)",
        "тема hikari: spicetify config current_theme hikari",
    ),
    (
        "matugen",
        "шаблоны matugen",
        "из твоего конфига, в цветах шелла",
    ),
    (
        "templates",
        "свои шаблоны",
        "~/.config/hikari/templates: {{accent}}, {{bg}}… → файл",
    ),
];

pub fn apply(p: &Pal, on: &dyn Fn(&str) -> bool) {
    vscode(p, on("vscode"));
    zed(p, on("zed"));
    nvim(p, on("nvim"));
    tmux(p, on("tmux"));
    yazi(p, on("yazi"));
    bat(p, on("bat"));
    btop(p, on("btop"));
    discord(p, on("discord"));
    telegram(p, on("telegram"));
    firefox(p, on("firefox"));
    spicetify(p, on("spicetify"));
    templates(p, on("templates"));
    // последним: где шаблоны пользователя пишут те же файлы, что и мы, выигрывают они
    if on("matugen") {
        matugen(p, None);
    }
}

fn have(bin: &str) -> bool {
    crate::proc::which(bin)
}

fn rm_file(p: &Path) {
    let _ = std::fs::remove_file(p);
}

fn rm_dir(p: &Path) {
    if p.is_dir() {
        let _ = std::fs::remove_dir_all(p);
    }
}

/// записать файл, создав папки
fn put_new(p: &Path, text: &str) {
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    write(p, text);
}

/// rgba с прозрачностью для css и json-тем: #rrggbbaa
fn ha(c: C, a: f32) -> String {
    format!("{}{:02x}", h(c), (a.clamp(0.0, 1.0) * 255.0).round() as u32)
}

/// «r, g, b» для css-переменных Discord и шаблонов
fn rgb(c: C) -> String {
    format!("{}, {}, {}", (c.0 >> 16) & 255, (c.0 >> 8) & 255, c.0 & 255)
}

/// синтаксис: из ANSI палитры, чтобы код был в тон терминалу
struct Syn {
    keyword: C,
    string: C,
    func: C,
    ty: C,
    number: C,
    comment: C,
    variable: C,
    constant: C,
    operator: C,
}

fn syn(p: &Pal) -> Syn {
    let a = p.ansi();
    Syn {
        keyword: p.accent,
        string: a[2],
        func: a[4].lerp(p.text_hi, 0.25),
        ty: a[3],
        number: p.bright,
        comment: p.text_faint,
        variable: p.text,
        constant: a[5],
        operator: p.text_dim,
    }
}

// ---------- VS Code, VSCodium ----------

fn vscode(p: &Pal, on: bool) {
    for root in [home().join(".vscode"), home().join(".vscode-oss")] {
        let ext = root.join("extensions");
        let dir = ext.join("hikari.hikari-theme-1.0.0");
        if !on {
            if dir.is_dir() {
                rm_dir(&dir);
                vscode_register(&ext, &dir, false);
            }
            continue;
        }
        if !root.is_dir() {
            continue;
        }
        let ui = if p.light { "vs" } else { "vs-dark" };
        let pkg = json!({
            "name": "hikari-theme",
            "displayName": "Hikari",
            "publisher": "hikari",
            "version": "1.0.0",
            "description": "written by the hikari shell from its palette",
            "engines": { "vscode": "^1.60.0" },
            "categories": ["Themes"],
            "contributes": { "themes": [
                { "label": "Hikari", "uiTheme": ui, "path": "./theme.json" }
            ]}
        });
        put_new(&dir.join("package.json"), &pkg.to_string());
        put_new(&dir.join("theme.json"), &vscode_theme(p).to_string());
        vscode_register(&ext, &dir, true);
    }
}

/// новые VS Code видят только расширения из extensions.json: добавить или убрать свою запись
fn vscode_register(ext: &Path, dir: &Path, on: bool) {
    let list = ext.join("extensions.json");
    let Ok(t) = std::fs::read_to_string(&list) else {
        return;
    };
    let Ok(serde_json::Value::Array(mut v)) = serde_json::from_str(&t) else {
        return;
    };
    let id = "hikari.hikari-theme";
    let had = v.len();
    v.retain(|e| e["identifier"]["id"].as_str() != Some(id));
    if on {
        let rel = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        v.push(json!({
            "identifier": { "id": id },
            "version": "1.0.0",
            "location": { "$mid": 1, "path": dir.to_string_lossy(), "scheme": "file" },
            "relativeLocation": rel,
            "metadata": { "source": "vsix" }
        }));
    } else if v.len() == had {
        return;
    }
    put(&list, &serde_json::Value::Array(v).to_string());
}

fn vscode_theme(p: &Pal) -> serde_json::Value {
    let s = syn(p);
    let a = p.ansi();
    let mut colors = serde_json::Map::new();
    let mut c = |k: &str, v: String| {
        colors.insert(k.into(), v.into());
    };
    c("foreground", h(p.text));
    c("descriptionForeground", h(p.text_dim));
    c("focusBorder", h(p.accent));
    c("selection.background", ha(p.selection, 0.6));
    c("widget.border", h(p.border));
    c("editor.background", h(p.bg));
    c("editor.foreground", h(p.text));
    c("editor.lineHighlightBackground", h(p.panel));
    c("editor.selectionBackground", ha(p.selection, 0.7));
    c("editor.findMatchBackground", ha(p.accent, 0.45));
    c("editor.findMatchHighlightBackground", ha(p.accent, 0.2));
    c("editorCursor.foreground", h(p.bright));
    c("editorLineNumber.foreground", h(p.text_faint));
    c("editorLineNumber.activeForeground", h(p.text));
    c("editorIndentGuide.background1", h(p.border));
    c("editorWhitespace.foreground", h(p.border));
    c("editorGroupHeader.tabsBackground", h(p.panel));
    c("editorWidget.background", h(p.surface));
    c("editorSuggestWidget.background", h(p.surface));
    c("editorSuggestWidget.selectedBackground", h(p.surface_hi));
    c("editorHoverWidget.background", h(p.surface));
    c("tab.activeBackground", h(p.bg));
    c("tab.activeForeground", h(p.text_hi));
    c("tab.activeBorderTop", h(p.accent));
    c("tab.inactiveBackground", h(p.panel));
    c("tab.inactiveForeground", h(p.text_dim));
    c("tab.border", h(p.panel));
    c("sideBar.background", h(p.panel));
    c("sideBar.foreground", h(p.text_dim));
    c("sideBarSectionHeader.background", h(p.panel));
    c("sideBarTitle.foreground", h(p.text));
    c("activityBar.background", h(p.panel));
    c("activityBar.foreground", h(p.text));
    c("activityBar.inactiveForeground", h(p.text_faint));
    c("activityBarBadge.background", h(p.accent));
    c("activityBarBadge.foreground", h(p.on_accent));
    c("titleBar.activeBackground", h(p.panel));
    c("titleBar.activeForeground", h(p.text));
    c("titleBar.inactiveBackground", h(p.panel));
    c("statusBar.background", h(p.panel));
    c("statusBar.foreground", h(p.text_dim));
    c("statusBar.border", h(p.border));
    c("panel.background", h(p.panel));
    c("panel.border", h(p.border));
    c("list.activeSelectionBackground", h(p.surface_hi));
    c("list.activeSelectionForeground", h(p.text_hi));
    c("list.inactiveSelectionBackground", h(p.surface));
    c("list.hoverBackground", h(p.surface));
    c("list.highlightForeground", h(p.accent));
    c("input.background", h(p.code_bg));
    c("input.border", h(p.border));
    c("dropdown.background", h(p.surface));
    c("button.background", h(p.accent));
    c("button.foreground", h(p.on_accent));
    c("badge.background", h(p.accent));
    c("badge.foreground", h(p.on_accent));
    c("progressBar.background", h(p.accent));
    c("scrollbarSlider.background", ha(p.dim, 0.4));
    c("scrollbarSlider.hoverBackground", ha(p.dim, 0.6));
    c("terminal.background", h(p.bg));
    c("terminal.foreground", h(p.text));
    let names = [
        "Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White",
    ];
    for (i, n) in names.iter().enumerate() {
        c(&format!("terminal.ansi{n}"), h(a[i]));
        c(&format!("terminal.ansiBright{n}"), h(a[i + 8]));
    }
    let tok = |scope: &[&str], col: C| json!({ "scope": scope, "settings": { "foreground": h(col) } });
    json!({
        "name": "Hikari",
        "type": if p.light { "light" } else { "dark" },
        "colors": colors,
        "tokenColors": [
            tok(&["comment", "punctuation.definition.comment"], s.comment),
            tok(&["keyword", "storage", "storage.type", "keyword.control"], s.keyword),
            tok(&["string", "string.quoted"], s.string),
            tok(&["entity.name.function", "support.function", "meta.function-call"], s.func),
            tok(&["entity.name.type", "support.type", "entity.name.class"], s.ty),
            tok(&["constant.numeric"], s.number),
            tok(&["constant.language", "constant.character", "support.constant"], s.constant),
            tok(&["variable", "variable.parameter"], s.variable),
            tok(&["keyword.operator", "punctuation"], s.operator),
            tok(&["entity.name.tag"], s.keyword),
            tok(&["entity.other.attribute-name"], s.ty),
        ]
    })
}

// ---------- Zed ----------

fn zed(p: &Pal, on: bool) {
    let dir = config_dir().join("zed");
    let f = dir.join("themes/hikari.json");
    if !on {
        rm_file(&f);
        return;
    }
    if !dir.is_dir() {
        return;
    }
    let s = syn(p);
    let a = p.ansi();
    let mut st = serde_json::Map::new();
    let mut c = |k: &str, v: String| {
        st.insert(k.into(), v.into());
    };
    c("border", h(p.border));
    c("border.variant", h(p.border));
    c("border.focused", h(p.accent));
    c("border.selected", h(p.accent));
    c("background", h(p.panel));
    c("surface.background", h(p.panel));
    c("elevated_surface.background", h(p.surface));
    c("element.background", h(p.surface));
    c("element.hover", h(p.surface_hi));
    c("element.selected", h(p.surface_hi));
    c("element.active", h(p.surface_hi));
    c("ghost_element.hover", ha(p.surface_hi, 0.6));
    c("ghost_element.selected", h(p.surface_hi));
    c("text", h(p.text));
    c("text.muted", h(p.text_dim));
    c("text.placeholder", h(p.text_faint));
    c("text.accent", h(p.accent));
    c("icon", h(p.text_dim));
    c("icon.accent", h(p.accent));
    c("status_bar.background", h(p.panel));
    c("title_bar.background", h(p.panel));
    c("toolbar.background", h(p.bg));
    c("tab_bar.background", h(p.panel));
    c("tab.active_background", h(p.bg));
    c("tab.inactive_background", h(p.panel));
    c("panel.background", h(p.panel));
    c("panel.focused_border", h(p.accent));
    c("scrollbar.thumb.background", ha(p.dim, 0.4));
    c("scrollbar.track.background", h(p.bg));
    c("editor.background", h(p.bg));
    c("editor.foreground", h(p.text));
    c("editor.gutter.background", h(p.bg));
    c("editor.active_line.background", h(p.panel));
    c("editor.line_number", h(p.text_faint));
    c("editor.active_line_number", h(p.text));
    c("editor.indent_guide", h(p.border));
    c("editor.indent_guide_active", h(p.dim));
    c("search.match_background", ha(p.accent, 0.35));
    c("terminal.background", h(p.bg));
    c("terminal.foreground", h(p.text));
    let names = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    for (i, n) in names.iter().enumerate() {
        c(&format!("terminal.ansi.{n}"), h(a[i]));
        c(&format!("terminal.ansi.bright_{n}"), h(a[i + 8]));
    }
    let col = |x: C| json!({ "color": h(x) });
    st.insert(
        "players".into(),
        json!([{ "cursor": h(p.bright), "background": h(p.accent), "selection": ha(p.selection, 0.6) }]),
    );
    st.insert(
        "syntax".into(),
        json!({
            "comment": col(s.comment),
            "keyword": col(s.keyword),
            "string": col(s.string),
            "function": col(s.func),
            "type": col(s.ty),
            "number": col(s.number),
            "constant": col(s.constant),
            "boolean": col(s.constant),
            "variable": col(s.variable),
            "property": col(s.variable),
            "operator": col(s.operator),
            "punctuation": col(s.operator),
            "tag": col(s.keyword),
            "attribute": col(s.ty),
            "title": col(p.text_hi),
        }),
    );
    let t = json!({
        "$schema": "https://zed.dev/schema/themes/v0.2.0.json",
        "name": "Hikari",
        "author": "hikari shell",
        "themes": [{
            "name": "Hikari",
            "appearance": if p.light { "light" } else { "dark" },
            "style": st
        }]
    });
    put_new(&f, &t.to_string());
}

// ---------- Neovim ----------

fn nvim(p: &Pal, on: bool) {
    let dir = config_dir().join("nvim");
    let f = dir.join("colors/hikari.lua");
    if !on {
        rm_file(&f);
        return;
    }
    if !dir.is_dir() && !have("nvim") {
        return;
    }
    let s = syn(p);
    let a = p.ansi();
    let hl = |g: &str, fg: Option<C>, bg: Option<C>, extra: &str| {
        let mut v = vec![];
        if let Some(c) = fg {
            v.push(format!("fg = \"{}\"", h(c)));
        }
        if let Some(c) = bg {
            v.push(format!("bg = \"{}\"", h(c)));
        }
        if !extra.is_empty() {
            v.push(extra.into());
        }
        format!("hl(\"{g}\", {{ {} }})\n", v.join(", "))
    };
    let n = None;
    let mut b = String::new();
    b += &hl("Normal", Some(p.text), Some(p.bg), "");
    b += &hl("NormalFloat", Some(p.text), Some(p.surface), "");
    b += &hl("FloatBorder", Some(p.border), Some(p.surface), "");
    b += &hl("CursorLine", n, Some(p.panel), "");
    b += &hl("ColorColumn", n, Some(p.panel), "");
    b += &hl("LineNr", Some(p.text_faint), n, "");
    b += &hl("CursorLineNr", Some(p.text_hi), n, "bold = true");
    b += &hl("SignColumn", n, Some(p.bg), "");
    b += &hl("Visual", n, Some(p.selection), "");
    b += &hl("Search", Some(p.on_accent), Some(p.accent), "");
    b += &hl("IncSearch", Some(p.on_accent), Some(p.bright), "");
    b += &hl("MatchParen", Some(p.bright), n, "bold = true");
    b += &hl("Pmenu", Some(p.text), Some(p.surface), "");
    b += &hl("PmenuSel", Some(p.text_hi), Some(p.surface_hi), "");
    b += &hl("PmenuThumb", n, Some(p.dim), "");
    b += &hl("StatusLine", Some(p.text), Some(p.panel), "");
    b += &hl("StatusLineNC", Some(p.text_faint), Some(p.panel), "");
    b += &hl("TabLine", Some(p.text_dim), Some(p.panel), "");
    b += &hl("TabLineSel", Some(p.on_accent), Some(p.accent), "");
    b += &hl("TabLineFill", n, Some(p.panel), "");
    b += &hl("WinSeparator", Some(p.border), n, "");
    b += &hl("VertSplit", Some(p.border), n, "");
    b += &hl("Title", Some(p.text_hi), n, "bold = true");
    b += &hl("NonText", Some(p.border), n, "");
    b += &hl("Directory", Some(p.accent), n, "");
    b += &hl("Comment", Some(s.comment), n, "italic = true");
    b += &hl("String", Some(s.string), n, "");
    b += &hl("Character", Some(s.string), n, "");
    b += &hl("Number", Some(s.number), n, "");
    b += &hl("Boolean", Some(s.constant), n, "");
    b += &hl("Constant", Some(s.constant), n, "");
    b += &hl("Identifier", Some(s.variable), n, "");
    b += &hl("Function", Some(s.func), n, "");
    b += &hl("Statement", Some(s.keyword), n, "");
    b += &hl("Keyword", Some(s.keyword), n, "");
    b += &hl("Operator", Some(s.operator), n, "");
    b += &hl("PreProc", Some(s.keyword), n, "");
    b += &hl("Type", Some(s.ty), n, "");
    b += &hl("Special", Some(p.bright), n, "");
    b += &hl("Delimiter", Some(s.operator), n, "");
    b += &hl("Todo", Some(p.on_accent), Some(p.accent), "");
    b += &hl("Error", Some(a[9]), n, "");
    b += &hl("ErrorMsg", Some(a[9]), n, "");
    b += &hl("WarningMsg", Some(p.warn), n, "");
    b += &hl("DiagnosticError", Some(a[9]), n, "");
    b += &hl("DiagnosticWarn", Some(p.warn), n, "");
    b += &hl("DiagnosticInfo", Some(a[12]), n, "");
    b += &hl("DiagnosticHint", Some(a[14]), n, "");
    b += &hl("DiffAdd", Some(p.ok), n, "");
    b += &hl("DiffChange", Some(p.warn), n, "");
    b += &hl("DiffDelete", Some(a[9]), n, "");
    b += "hl(\"@variable\", { link = \"Identifier\" })\n";
    b += "hl(\"@function\", { link = \"Function\" })\n";
    b += "hl(\"@keyword\", { link = \"Keyword\" })\n";
    b += "hl(\"@type\", { link = \"Type\" })\n";
    b += "hl(\"@string\", { link = \"String\" })\n";
    for (i, c) in a.iter().enumerate() {
        b += &format!("vim.g.terminal_color_{i} = \"{}\"\n", h(*c));
    }
    let bgm = if p.light { "light" } else { "dark" };
    let text = format!(
        "-- {MARK}: written by the shell from its palette — :colorscheme hikari\n\
         vim.cmd(\"highlight clear\")\n\
         if vim.fn.exists(\"syntax_on\") == 1 then vim.cmd(\"syntax reset\") end\n\
         vim.o.background = \"{bgm}\"\n\
         vim.g.colors_name = \"hikari\"\n\
         local hl = function(g, o) vim.api.nvim_set_hl(0, g, o) end\n{b}"
    );
    put_new(&f, &text);
}

// ---------- tmux ----------

fn tmux(p: &Pal, on: bool) {
    let xdg = config_dir().join("tmux/tmux.conf");
    let conf = if xdg.is_file() {
        xdg
    } else {
        home().join(".tmux.conf")
    };
    let colors = config_dir().join("tmux").join(format!("{MARK}-colors.conf"));
    let line = format!("source-file -q {}", colors.display());
    if !on {
        detach(&conf, &line);
        rm_file(&colors);
        return;
    }
    if !conf.is_file() && !have("tmux") {
        return;
    }
    let text = format!(
        "# {MARK}: written by the shell from its palette\n\
         set -g status-style \"bg={panel},fg={text}\"\n\
         set -g status-left-style \"bg={accent},fg={on}\"\n\
         set -g window-status-style \"fg={dim}\"\n\
         set -g window-status-current-style \"bg={accent},fg={on},bold\"\n\
         set -g pane-border-style \"fg={border}\"\n\
         set -g pane-active-border-style \"fg={accent}\"\n\
         set -g message-style \"bg={surface},fg={text}\"\n\
         set -g mode-style \"bg={sel},fg={hi}\"\n\
         set -g display-panes-active-colour \"{accent}\"\n\
         set -g display-panes-colour \"{dim}\"\n\
         set -g clock-mode-colour \"{accent}\"\n",
        panel = h(p.panel),
        text = h(p.text),
        accent = h(p.accent),
        on = h(p.on_accent),
        dim = h(p.text_dim),
        border = h(p.border),
        surface = h(p.surface),
        sel = h(p.selection),
        hi = h(p.text_hi),
    );
    put_new(&colors, &text);
    attach(&conf, &line, "");
    let _ = std::process::Command::new("tmux")
        .arg("source-file")
        .arg(&colors)
        .stderr(std::process::Stdio::null())
        .output();
}

// ---------- Yazi ----------

fn yazi(p: &Pal, on: bool) {
    let dir = config_dir().join("yazi");
    let flavor = dir.join("flavors/hikari.yazi");
    let conf = dir.join("theme.toml");
    let (dark, light) = ("dark = \"hikari\"", "light = \"hikari\"");
    if !on {
        // метка, [flavor] и dark — первым проходом, light — вторым
        detach(&conf, dark);
        detach(&conf, light);
        rm_dir(&flavor);
        return;
    }
    if !dir.is_dir() && !have("yazi") {
        return;
    }
    let st = |fg: C| format!("{{ fg = \"{}\" }}", h(fg));
    let bgfg = |bg: C, fg: C| format!("{{ bg = \"{}\", fg = \"{}\", bold = true }}", h(bg), h(fg));
    let text = format!(
        "# {MARK}: written by the shell from its palette\n\
         [mgr]\n\
         cwd = {cwd}\n\
         hovered = {{ bg = \"{sel}\" }}\n\
         preview_hovered = {{ underline = true }}\n\
         find_keyword = {{ fg = \"{acc}\", bold = true }}\n\
         find_position = {{ fg = \"{bright}\" }}\n\
         marker_selected = {{ fg = \"{acc}\", bg = \"{acc}\" }}\n\
         marker_copied = {{ fg = \"{ok}\", bg = \"{ok}\" }}\n\
         marker_cut = {{ fg = \"{warn}\", bg = \"{warn}\" }}\n\
         border_style = {border}\n\n\
         [mode]\n\
         normal_main = {nm}\n\
         normal_alt = {na}\n\
         select_main = {sm}\n\
         select_alt = {na}\n\
         unset_main = {um}\n\
         unset_alt = {na}\n\n\
         [filetype]\n\
         rules = [\n\
         \t{{ name = \"*/\", fg = \"{acc}\" }},\n\
         \t{{ mime = \"image/*\", fg = \"{img}\" }},\n\
         \t{{ mime = \"{{audio,video}}/*\", fg = \"{media}\" }},\n\
         ]\n",
        cwd = st(p.text_dim),
        sel = h(p.selection),
        acc = h(p.accent),
        bright = h(p.bright),
        ok = h(p.ok),
        warn = h(p.warn),
        border = st(p.border),
        nm = bgfg(p.accent, p.on_accent),
        na = format!("{{ bg = \"{}\", fg = \"{}\" }}", h(p.surface), h(p.text)),
        sm = bgfg(p.bright, p.bg),
        um = bgfg(p.warn, p.bg),
        img = h(p.ansi()[3]),
        media = h(p.ansi()[5]),
    );
    put_new(&flavor.join("flavor.toml"), &text);
    // [flavor] свой у пользователя — не дублируем таблицу, флейвор выбирает он
    let t = std::fs::read_to_string(&conf).unwrap_or_default();
    if t.contains(light) || !t.lines().any(|l| l.trim() == "[flavor]") {
        attach(&conf, light, &format!("[flavor]\n{dark}\n"));
    }
}

// ---------- bat ----------

fn bat(p: &Pal, on: bool) {
    let dir = config_dir().join("bat");
    let theme = dir.join("themes/hikari.tmTheme");
    let conf = dir.join("config");
    let line = "--theme=\"hikari\"";
    if !on {
        detach(&conf, line);
        if theme.is_file() {
            rm_file(&theme);
            bat_cache();
        }
        return;
    }
    if !have("bat") {
        return;
    }
    let s = syn(p);
    let rule = |name: &str, scope: &str, c: C| {
        format!(
            "<dict><key>name</key><string>{name}</string><key>scope</key><string>{scope}</string>\
             <key>settings</key><dict><key>foreground</key><string>{}</string></dict></dict>\n",
            h(c)
        )
    };
    let mut rules = String::new();
    rules += &rule("Comment", "comment", s.comment);
    rules += &rule("Keyword", "keyword, storage", s.keyword);
    rules += &rule("String", "string", s.string);
    rules += &rule("Function", "entity.name.function, support.function", s.func);
    rules += &rule("Type", "entity.name.type, support.type, entity.name.class", s.ty);
    rules += &rule("Number", "constant.numeric", s.number);
    rules += &rule("Constant", "constant.language, support.constant", s.constant);
    rules += &rule("Variable", "variable", s.variable);
    rules += &rule("Operator", "keyword.operator, punctuation", s.operator);
    rules += &rule("Tag", "entity.name.tag", s.keyword);
    rules += &rule("Heading", "markup.heading", p.text_hi);
    let text = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!-- {MARK}: written by the shell from its palette -->\n\
         <plist version=\"1.0\"><dict>\n\
         <key>name</key><string>hikari</string>\n\
         <key>settings</key><array>\n\
         <dict><key>settings</key><dict>\n\
         <key>background</key><string>{bg}</string>\n\
         <key>foreground</key><string>{fg}</string>\n\
         <key>caret</key><string>{caret}</string>\n\
         <key>lineHighlight</key><string>{line}</string>\n\
         <key>selection</key><string>{sel}</string>\n\
         <key>gutterForeground</key><string>{gut}</string>\n\
         </dict></dict>\n{rules}</array></dict></plist>\n",
        bg = h(p.bg),
        fg = h(p.text),
        caret = h(p.bright),
        line = h(p.panel),
        sel = h(p.selection),
        gut = h(p.text_faint),
    );
    put_new(&theme, &text);
    attach(&conf, line, "");
    bat_cache();
}

fn bat_cache() {
    let _ = std::process::Command::new("bat")
        .args(["cache", "--build"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

// ---------- btop ----------

fn btop(p: &Pal, on: bool) {
    let dir = config_dir().join("btop");
    let f = dir.join("themes/hikari.theme");
    if !on {
        rm_file(&f);
        return;
    }
    if !dir.is_dir() && !have("btop") {
        return;
    }
    let a = p.ansi();
    let grad = |k: &str, s: C, e: C| {
        format!(
            "theme[{k}_start]=\"{}\"\ntheme[{k}_mid]=\"{}\"\ntheme[{k}_end]=\"{}\"\n",
            h(s),
            h(s.lerp(e, 0.5)),
            h(e)
        )
    };
    let kv = |k: &str, c: C| format!("theme[{k}]=\"{}\"\n", h(c));
    let mut t = format!("# {MARK}: written by the shell from its palette\n");
    t += &kv("main_bg", p.bg);
    t += &kv("main_fg", p.text);
    t += &kv("title", p.text_hi);
    t += &kv("hi_fg", p.accent);
    t += &kv("selected_bg", p.selection);
    t += &kv("selected_fg", p.text_hi);
    t += &kv("inactive_fg", p.text_faint);
    t += &kv("graph_text", p.text_dim);
    t += &kv("meter_bg", p.surface);
    t += &kv("proc_misc", p.bright);
    for k in ["cpu_box", "mem_box", "net_box", "proc_box"] {
        t += &kv(k, p.border);
    }
    t += &kv("div_line", p.border);
    t += &grad("temp", a[2], p.accent);
    t += &grad("cpu", a[2], p.accent);
    t += &grad("free", p.surface_hi, a[2]);
    t += &grad("cached", p.surface_hi, a[4]);
    t += &grad("available", p.surface_hi, a[6]);
    t += &grad("used", p.surface_hi, p.accent);
    t += &grad("download", p.surface_hi, a[4]);
    t += &grad("upload", p.surface_hi, p.bright);
    t += &grad("process", a[2], p.accent);
    put_new(&f, &t);
}

// ---------- Discord ----------

/// клиенты и папки их тем; BetterDiscord хочет шапку META и .theme.css
fn discord_dirs() -> Vec<(PathBuf, bool)> {
    let c = config_dir();
    vec![
        (c.join("Vencord/themes"), false),
        (c.join("vesktop/themes"), false),
        (c.join("equibop/themes"), false),
        (c.join("Equicord/themes"), false),
        (c.join("BetterDiscord/themes"), true),
    ]
}

fn discord(p: &Pal, on: bool) {
    for (dir, bd) in discord_dirs() {
        let f = dir.join(if bd {
            "hikari.theme.css"
        } else {
            "hikari.css"
        });
        if !on {
            rm_file(&f);
            continue;
        }
        // сама папка клиента есть, а themes ещё нет — создать
        if !dir.parent().is_some_and(|d| d.is_dir()) {
            continue;
        }
        put_new(&f, &discord_css(p));
    }
}

fn discord_css(p: &Pal) -> String {
    let v = |k: &str, c: C| format!("  --{k}: {};\n", h(c));
    let mut r = String::new();
    // старые и новые имена переменных Discord: что не знает клиент — не мешает
    r += &v("background-primary", p.bg);
    r += &v("background-secondary", p.panel);
    r += &v("background-secondary-alt", p.panel);
    r += &v("background-tertiary", p.panel.lerp(p.bg, 0.5));
    r += &v("background-accent", p.surface_hi);
    r += &v("background-floating", p.surface);
    r += &v("background-nested-floating", p.surface);
    r += &v("background-modifier-hover", p.surface);
    r += &v("background-modifier-active", p.surface_hi);
    r += &v("background-modifier-selected", p.surface_hi);
    r += &v("background-base-lowest", p.panel.lerp(p.bg, 0.5));
    r += &v("background-base-lower", p.panel);
    r += &v("background-base-low", p.panel);
    r += &v("background-surface-high", p.surface);
    r += &v("background-surface-higher", p.surface_hi);
    r += &v("background-surface-highest", p.surface_hi);
    r += &v("chat-background", p.bg);
    r += &v("channeltextarea-background", p.surface);
    r += &v("modal-background", p.surface);
    r += &v("modal-footer-background", p.panel);
    r += &v("input-background", p.code_bg);
    r += &v("deprecated-card-bg", p.surface);
    r += &v("text-normal", p.text);
    r += &v("text-default", p.text);
    r += &v("text-strong", p.text_hi);
    r += &v("text-muted", p.text_faint);
    r += &v("text-secondary", p.text_dim);
    r += &v("text-link", p.bright);
    r += &v("header-primary", p.text_hi);
    r += &v("header-secondary", p.text_dim);
    r += &v("interactive-normal", p.text_dim);
    r += &v("interactive-hover", p.text);
    r += &v("interactive-active", p.text_hi);
    r += &v("interactive-muted", p.text_faint);
    r += &v("channels-default", p.text_dim);
    r += &v("channel-icon", p.text_faint);
    r += &v("border-subtle", p.border);
    r += &v("border-faint", p.border);
    r += &v("scrollbar-auto-thumb", p.dim);
    r += &v("scrollbar-thin-thumb", p.dim);
    r += &v("brand-experiment", p.accent);
    r += &v("brand-500", p.accent);
    r += &v("button-filled-brand-background", p.accent);
    r += &v("button-filled-brand-background-hover", p.bright);
    r += &v("button-filled-brand-text", p.on_accent);
    r += &v("control-brand-foreground", p.accent);
    r += &v("mention-foreground", p.bright);
    r += &format!("  --mention-background: {};\n", ha(p.accent, 0.18));
    r += &format!("  --brand-experiment-rgb: {};\n", rgb(p.accent));
    let meta = format!(
        "/**\n * @name Hikari\n * @author hikari shell\n * @description {MARK}: written by the shell from its palette\n * @version 1.0.0\n */\n"
    );
    format!(
        "{meta}.theme-dark, .theme-light, :root, .visual-refresh {{\n{r}}}\n\
         ::selection {{ background: {}; }}\n",
        h(p.selection)
    )
}

// ---------- Telegram ----------

/// палитру Telegram не подключить строкой: пишем файл, его открывают в Telegram один раз
pub fn telegram_file() -> PathBuf {
    data_dir().join("hikari/hikari.tdesktop-palette")
}

fn telegram(p: &Pal, on: bool) {
    let f = telegram_file();
    if !on {
        rm_file(&f);
        return;
    }
    let tg = data_dir().join("TelegramDesktop");
    let flat = home().join(".var/app/org.telegram.desktop");
    if !tg.is_dir() && !flat.is_dir() && !have("telegram-desktop") && !have("Telegram") {
        return;
    }
    let kv = |k: &str, c: C| format!("{k}: {};\n", h(c));
    let mut t = format!("// {MARK}: written by the shell from its palette\n");
    let rows: &[(&str, C)] = &[
        ("windowBg", p.bg),
        ("windowFg", p.text),
        ("windowBgOver", p.surface),
        ("windowBgRipple", p.surface_hi),
        ("windowFgOver", p.text_hi),
        ("windowSubTextFg", p.text_dim),
        ("windowSubTextFgOver", p.text_dim),
        ("windowBoldFg", p.text_hi),
        ("windowBgActive", p.accent),
        ("windowFgActive", p.on_accent),
        ("windowActiveTextFg", p.accent),
        ("windowShadowFg", p.panel),
        ("windowShadowFgFallback", p.panel),
        ("activeButtonBg", p.accent),
        ("activeButtonBgOver", p.bright),
        ("activeButtonFg", p.on_accent),
        ("activeButtonFgOver", p.on_accent),
        ("lightButtonBg", p.bg),
        ("lightButtonBgOver", p.surface),
        ("lightButtonFg", p.accent),
        ("menuBg", p.surface),
        ("menuBgOver", p.surface_hi),
        ("menuIconFg", p.text_dim),
        ("menuIconFgOver", p.text),
        ("titleBg", p.panel),
        ("titleBgActive", p.panel),
        ("titleFg", p.text_dim),
        ("titleFgActive", p.text),
        ("topBarBg", p.panel),
        ("sideBarBg", p.panel),
        ("sideBarBgActive", p.surface_hi),
        ("sideBarTextFg", p.text_dim),
        ("sideBarTextFgActive", p.text_hi),
        ("sideBarIconFg", p.text_dim),
        ("sideBarIconFgActive", p.accent),
        ("dialogsBg", p.panel),
        ("dialogsBgOver", p.surface),
        ("dialogsBgActive", p.accent),
        ("dialogsNameFg", p.text_hi),
        ("dialogsNameFgActive", p.on_accent),
        ("dialogsTextFg", p.text_dim),
        ("dialogsTextFgActive", p.on_accent),
        ("dialogsDateFg", p.text_faint),
        ("dialogsDateFgActive", p.on_accent),
        ("dialogsUnreadBg", p.accent),
        ("dialogsUnreadBgMuted", p.dim),
        ("dialogsUnreadFg", p.on_accent),
        ("filterInputInactiveBg", p.surface),
        ("filterInputActiveBg", p.code_bg),
        ("filterInputBorderFg", p.accent),
        ("historyComposeAreaBg", p.panel),
        ("historyComposeAreaFg", p.text),
        ("historyComposeIconFg", p.text_dim),
        ("historyComposeIconFgOver", p.accent),
        ("historySendIconFg", p.accent),
        ("msgInBg", p.surface),
        ("msgInBgSelected", p.surface_hi),
        ("msgOutBg", p.accent.lerp(p.bg, 0.55)),
        ("msgOutBgSelected", p.accent.lerp(p.bg, 0.4)),
        ("historyTextInFg", p.text),
        ("historyTextOutFg", p.text_hi),
        ("msgInDateFg", p.text_faint),
        ("msgOutDateFg", p.text_dim),
        ("historyLinkInFg", p.bright),
        ("historyLinkOutFg", p.text_hi),
        ("msgServiceBg", p.surface),
        ("msgServiceFg", p.text_dim),
        ("scrollBarBg", p.dim),
        ("scrollBarBgOver", p.text_faint),
        ("scrollBg", p.panel),
        ("boxBg", p.surface),
        ("boxTextFg", p.text),
        ("boxTitleFg", p.text_hi),
        ("checkboxFg", p.text_faint),
        ("sliderBgActive", p.accent),
        ("sliderBgInactive", p.surface_hi),
        ("introBg", p.bg),
    ];
    for (k, c) in rows {
        t += &kv(k, *c);
    }
    put_new(&f, &t);
}

// ---------- Zen, Firefox ----------

/// папки профилей из profiles.ini
fn mozilla_profiles() -> Vec<PathBuf> {
    let mut v = vec![];
    for root in [
        home().join(".zen"),
        home().join(".mozilla/firefox"),
        home().join(".var/app/app.zen_browser.zen/.zen"),
    ] {
        let Ok(t) = std::fs::read_to_string(root.join("profiles.ini")) else {
            continue;
        };
        let mut rel = true;
        for l in t.lines() {
            let l = l.trim();
            if l.starts_with('[') {
                rel = true;
            } else if let Some(r) = l.strip_prefix("IsRelative=") {
                rel = r == "1";
            } else if let Some(path) = l.strip_prefix("Path=") {
                let d = if rel {
                    root.join(path)
                } else {
                    PathBuf::from(path)
                };
                if d.is_dir() && !v.contains(&d) {
                    v.push(d);
                }
            }
        }
    }
    v
}

/// строку в начало: @import в css должен идти первым
fn attach_top(conf: &Path, line: &str) {
    let t = std::fs::read_to_string(conf).unwrap_or_default();
    if t.lines().any(|l| l.trim() == line) {
        return;
    }
    put_new_or_link(
        conf,
        &format!("/* {MARK}: palette (settings → color → apps) */\n{line}\n{t}"),
    );
}

fn put_new_or_link(conf: &Path, text: &str) {
    if let Some(d) = conf.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    put(conf, text);
}

fn firefox(p: &Pal, on: bool) {
    let line = format!("@import url(\"{MARK}-colors.css\");");
    let pref = "user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);";
    for prof in mozilla_profiles() {
        let chrome = prof.join("chrome");
        let colors = chrome.join(format!("{MARK}-colors.css"));
        let uc = chrome.join("userChrome.css");
        let uj = prof.join("user.js");
        if !on {
            if colors.is_file() {
                detach(&uc, &line);
                detach(&uj, pref);
                rm_file(&colors);
            }
            continue;
        }
        put_new(&colors, &firefox_css(p));
        attach_top(&uc, &line);
        // userChrome.css читается только с этим флагом
        attach(&uj, pref, "");
    }
}

fn firefox_css(p: &Pal) -> String {
    let v = |k: &str, c: C| format!("  --{k}: {} !important;\n", h(c));
    let mut r = String::new();
    // Zen
    r += &v("zen-primary-color", p.accent);
    r += &v("zen-colors-primary", p.surface_hi);
    r += &v("zen-colors-secondary", p.surface);
    r += &v("zen-colors-tertiary", p.panel);
    r += &v("zen-colors-border", p.border);
    r += &v("zen-main-browser-background", p.panel);
    r += &v("zen-themed-toolbar-bg", p.panel);
    r += &v("zen-dialog-background", p.surface);
    r += &v("zen-urlbar-background", p.surface);
    // Firefox
    r += &v("toolbar-bgcolor", p.panel);
    r += &v("toolbar-color", p.text);
    r += &v("toolbar-field-background-color", p.surface);
    r += &v("toolbar-field-color", p.text);
    r += &v("toolbar-field-focus-background-color", p.code_bg);
    r += &v("toolbar-field-focus-border-color", p.accent);
    r += &v("lwt-accent-color", p.panel);
    r += &v("lwt-text-color", p.text);
    r += &v("tab-selected-bgcolor", p.surface_hi);
    r += &v("tab-selected-textcolor", p.text_hi);
    r += &v("arrowpanel-background", p.surface);
    r += &v("arrowpanel-color", p.text);
    r += &v("arrowpanel-border-color", p.border);
    r += &v("sidebar-background-color", p.panel);
    r += &v("sidebar-text-color", p.text);
    r += &v("urlbarView-highlight-background", p.surface_hi);
    r += &v("focus-outline-color", p.accent);
    r += &v("color-accent-primary", p.accent);
    format!("/* {MARK}: written by the shell from its palette */\n:root {{\n{r}}}\n")
}

// ---------- Spicetify ----------

fn spicetify(p: &Pal, on: bool) {
    let dir = config_dir().join("spicetify");
    let theme = dir.join("Themes/hikari");
    if !on {
        rm_dir(&theme);
        return;
    }
    if !dir.is_dir() {
        return;
    }
    let kv = |k: &str, c: C| format!("{k:<22}= {}\n", hs(c));
    let mut t = format!("; {MARK}: written by the shell from its palette\n[hikari]\n");
    t += &kv("text", p.text);
    t += &kv("subtext", p.text_dim);
    t += &kv("main", p.bg);
    t += &kv("main-elevated", p.surface);
    t += &kv("highlight", p.surface);
    t += &kv("highlight-elevated", p.surface_hi);
    t += &kv("sidebar", p.panel);
    t += &kv("player", p.panel);
    t += &kv("card", p.surface);
    t += &kv("shadow", p.bg);
    t += &kv("selected-row", p.text_dim);
    t += &kv("button", p.accent);
    t += &kv("button-active", p.bright);
    t += &kv("button-disabled", p.dim);
    t += &kv("tab-active", p.surface_hi);
    t += &kv("notification", p.accent);
    t += &kv("notification-error", p.ansi()[9]);
    t += &kv("misc", p.border);
    put_new(&theme.join("color.ini"), &t);
    let css = theme.join("user.css");
    if !css.is_file() {
        put_new(&css, &format!("/* {MARK}: only colors — see color.ini */\n"));
    }
    // тему выбрали — обновить Spotify; нет — пользователь выберет сам
    let conf = std::fs::read_to_string(dir.join("config-xpui.ini")).unwrap_or_default();
    let current = conf.lines().any(|l| {
        let mut kv = l.splitn(2, '=');
        kv.next().map(str::trim) == Some("current_theme")
            && kv.next().map(str::trim) == Some("hikari")
    });
    if current && have("spicetify") {
        let _ = std::process::Command::new("spicetify")
            .args(["-q", "refresh"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

// ---------- шаблоны matugen ----------

// Шаблоны разбирает сам matugen — по конфигу пользователя, со всеми фильтрами и post_hook. Мы
// подменяем ему цвета своей палитрой (--import-json-string). Его выходы при выключении не убираем:
// что он записал, знает только его конфиг.

/// палитра шелла под именами ролей Material и base16; тема одна, так что все режимы одинаковые
fn matugen_colors(p: &Pal) -> serde_json::Value {
    let a = p.ansi();
    let black = C(0xff000000);
    let mut roles = vec![
        ("background", p.bg),
        ("on_background", p.text),
        ("surface", p.bg),
        ("surface_dim", p.bg),
        ("surface_bright", p.surface_hi),
        ("surface_container_lowest", p.bg),
        ("surface_container_low", p.panel),
        ("surface_container", p.surface),
        ("surface_container_high", p.surface_hi),
        ("surface_container_highest", p.surface_hi),
        ("surface_variant", p.surface_hi),
        ("surface_tint", p.accent),
        ("on_surface", p.text),
        ("on_surface_variant", p.text_dim),
        ("outline", p.text_faint),
        ("outline_variant", p.border),
        ("shadow", black),
        ("scrim", black),
        ("inverse_surface", p.text),
        ("inverse_on_surface", p.bg),
        ("inverse_primary", p.deep),
        ("source_color", p.accent),
        ("error", p.warn),
        ("on_error", p.bg),
        ("error_container", p.surface_hi),
        ("on_error_container", p.warn),
    ]
    .into_iter()
    .map(|(n, c)| (n.to_string(), c))
    .collect::<Vec<_>>();
    // три цветные семьи: основной цвет, светлый и бирюзовый из терминальной палитры
    for (family, main, container, on_container) in [
        ("primary", p.accent, p.selection, p.text_hi),
        ("secondary", p.bright, p.surface_hi, p.text),
        ("tertiary", a[6], p.surface_hi, p.text),
    ] {
        roles.extend([
            (family.to_string(), main),
            (format!("on_{family}"), p.on_accent),
            (format!("{family}_container"), container),
            (format!("on_{family}_container"), on_container),
            (format!("{family}_fixed"), main),
            (format!("{family}_fixed_dim"), main),
            (format!("on_{family}_fixed"), p.on_accent),
            (format!("on_{family}_fixed_variant"), p.on_accent),
        ]);
    }
    let base16 = [
        p.bg, p.panel, p.selection, p.text_faint, p.text_dim, p.text, p.text_hi, p.bright,
        a[1], a[11], a[3], a[2], a[6], a[4], a[5], a[9],
    ]
    .into_iter()
    .enumerate()
    .map(|(i, c)| (format!("base{i:02x}"), c));
    let modes = |(name, c): (String, C)| {
        let v = json!({ "color": h(c) });
        (name, json!({ "default": v, "dark": v, "light": v }))
    };
    json!({
        "colors": roles.into_iter().map(modes).collect::<serde_json::Map<_, _>>(),
        "base16": base16.map(modes).collect::<serde_json::Map<_, _>>(),
    })
}

/// запустить matugen; config — None: его обычный ~/.config/matugen/config.toml
fn matugen(p: &Pal, config: Option<&Path>) {
    let mut cmd = std::process::Command::new("matugen");
    if let Some(c) = config {
        cmd.arg("-c").arg(c);
    }
    cmd.arg("--import-json-string")
        .arg(matugen_colors(p).to_string())
        .args(["-m", if p.light { "light" } else { "dark" }, "color", "hex"])
        .arg(h(p.accent))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match cmd.status() {
        Ok(s) if s.success() => {}
        Ok(s) => hikari_px::logln!("matugen: {s}"),
        Err(e) => hikari_px::logln!("matugen: {e}"),
    }
}

// ---------- свои шаблоны ----------

pub fn templates_dir() -> PathBuf {
    config_dir().join("hikari/templates")
}

/// куда записаны прошлые выходы шаблонов: чтобы убрать их при выключении
fn templates_log() -> PathBuf {
    crate::config::state_dir().join("templates-written")
}

const EXAMPLE: &str = "#! output: $XDG_CONFIG_HOME/hikari/template-example.conf\n\
#! reload:\n\
#! Шаблон hikari. Строки «#!» — шапка: output — куда записать, reload — команда после записи.\n\
#! Переменные: {{bg}} {{panel}} {{surface}} {{surface_hi}} {{border}} {{dim}} {{accent}} {{deep}}\n\
#! {{bright}} {{selection}} {{text}} {{text_dim}} {{text_faint}} {{text_hi}} {{on_accent}} {{ok}}\n\
#! {{warn}} {{color0}}…{{color15}}, {{mode}} (dark/light). Формат: {{accent}} → #rrggbb,\n\
#! {{accent.hex}} → rrggbb, {{accent.rgb}} → r, g, b.\n\
accent = {{accent}}\n\
background = {{bg}}\n";

fn vars(p: &Pal) -> Vec<(String, C)> {
    let mut v: Vec<(String, C)> = [
        ("bg", p.bg),
        ("panel", p.panel),
        ("surface", p.surface),
        ("surface_hi", p.surface_hi),
        ("code_bg", p.code_bg),
        ("border", p.border),
        ("dim", p.dim),
        ("accent", p.accent),
        ("deep", p.deep),
        ("bright", p.bright),
        ("selection", p.selection),
        ("text", p.text),
        ("text_dim", p.text_dim),
        ("text_faint", p.text_faint),
        ("text_hi", p.text_hi),
        ("on_accent", p.on_accent),
        ("ok", p.ok),
        ("warn", p.warn),
    ]
    .iter()
    .map(|(k, c)| (k.to_string(), *c))
    .collect();
    v.extend(p.ansi().iter().enumerate().map(|(i, c)| (format!("color{i}"), *c)));
    v
}

/// подставить {{имя}}, {{имя.hex}}, {{имя.rgb}}, {{mode}}; незнакомое остаётся как было
pub fn render(src: &str, p: &Pal) -> String {
    let vars = vars(p);
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find("{{") {
        out += &rest[..i];
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            out += &rest[i..];
            rest = "";
            break;
        };
        let key = after[..j].trim();
        let (name, fmt) = key.split_once('.').unwrap_or((key, ""));
        let val = if name == "mode" {
            Some(if p.light { "light" } else { "dark" }.to_string())
        } else {
            vars.iter().find(|(k, _)| k == name).and_then(|(_, c)| match fmt {
                "" => Some(h(*c)),
                "hex" => Some(hs(*c)),
                "rgb" => Some(rgb(*c)),
                _ => None,
            })
        };
        match val {
            Some(v) => out += &v,
            None => out += &rest[i..i + 2 + j + 2],
        }
        rest = &after[j + 2..];
    }
    out + rest
}

fn expand(path: &str) -> PathBuf {
    let path = path.trim();
    if let Some(r) = path.strip_prefix("~/") {
        home().join(r)
    } else {
        PathBuf::from(
            path.replace("$XDG_CONFIG_HOME", &config_dir().to_string_lossy())
                .replace("$HOME", &home().to_string_lossy()),
        )
    }
}

/// шапка шаблона: output и reload из строк «#!», остальное — тело
fn header(src: &str) -> (Option<String>, Option<String>, String) {
    let (mut output, mut reload) = (None, None);
    let mut body = String::new();
    for l in src.lines() {
        if let Some(hd) = l.strip_prefix("#!") {
            if let Some((k, v)) = hd.split_once(':') {
                match k.trim() {
                    "output" if !v.trim().is_empty() => output = Some(v.trim().to_string()),
                    "reload" if !v.trim().is_empty() => reload = Some(v.trim().to_string()),
                    _ => {}
                }
            }
            continue;
        }
        body += l;
        body += "\n";
    }
    (output, reload, body)
}

/// Добавленный из настроек файл лежит скрытым с этой приставкой, пока его не включат:
/// чужой шаблон не пишет и не запускает ничего до подтверждения.
const PENDING: &str = ".new-";

/// все файлы папки шаблонов по имени, скрытые тоже
fn dir_files() -> Vec<(String, PathBuf)> {
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(templates_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|f| f.is_file())
        .filter_map(|f| Some((f.file_name()?.to_str()?.to_string(), f)))
        .collect();
    files.sort();
    files
}

/// действующие шаблоны (их пишет templates): без скрытых — ни ожидающих, ни временных файлов редактора
fn template_files() -> Vec<PathBuf> {
    dir_files().into_iter().filter(|(n, _)| !n.starts_with('.')).map(|(_, f)| f).collect()
}

/// шаблон для списка в настройках: имя файла, куда пишет (None — нет «#! output»,
/// Some("") — файл не текст или больше 64 КБ), команда после записи, ждёт ли включения
#[derive(Clone, Debug, PartialEq)]
pub struct Tmpl {
    pub name: String,
    pub output: Option<String>,
    pub reload: Option<String>,
    pub pending: bool,
}

const MAX_TEMPLATE: u64 = 64 << 10;

/// шапка файла шаблона; None — не текст или больше 64 КБ
fn read_header(f: &Path) -> Option<(Option<String>, Option<String>)> {
    if !std::fs::metadata(f).is_ok_and(|m| m.len() <= MAX_TEMPLATE) {
        return None;
    }
    let src = std::fs::read_to_string(f).ok()?;
    let (output, reload, _) = header(&src);
    Some((output, reload))
}

/// шаблоны из папки для настроек: сначала ждущие включения, потом действующие (не больше 64)
pub fn template_list() -> Vec<Tmpl> {
    let mut list: Vec<Tmpl> = dir_files()
        .into_iter()
        .filter_map(|(n, f)| {
            let (name, pending) = match n.strip_prefix(PENDING) {
                Some(rest) if !rest.is_empty() => (rest.to_string(), true),
                _ if n.starts_with('.') => return None,
                _ => (n, false),
            };
            let (output, reload) = read_header(&f).unwrap_or((Some(String::new()), None));
            Some(Tmpl { name, output, reload, pending })
        })
        .collect();
    list.sort_by_key(|t| !t.pending);
    list.truncate(64);
    list
}

/// отпечаток папки шаблонов: имена, размеры, время правки — список перечитывается, когда он сменился
pub fn templates_stamp() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (n, f) in dir_files().iter().take(128) {
        n.hash(&mut h);
        if let Ok(m) = std::fs::metadata(f) {
            m.len().hash(&mut h);
            m.modified().ok().hash(&mut h);
        }
    }
    h.finish()
}

fn plain_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return Err(crate::tf!("не то имя шаблона", "bad template name"));
    }
    Ok(())
}

/// шаблон — в корзину вместе с файлом, который он записал: всё можно вернуть из корзины
pub fn template_trash(name: &str) -> Result<(), String> {
    plain_name(name)?;
    let f = templates_dir().join(name);
    if !f.is_file() {
        return Err(crate::tf!("шаблона уже нет", "the template is gone"));
    }
    let mut paths = vec![f.clone()];
    if let Some((Some(out), _)) = read_header(&f) {
        let out = expand(&out);
        if out.is_file() && out != f {
            paths.push(out);
        }
    }
    crate::fileops::trash(&paths)
}

/// ждущий включения шаблон убрать (это наша копия выбранного файла)
pub fn template_drop(name: &str) -> Result<(), String> {
    plain_name(name)?;
    std::fs::remove_file(templates_dir().join(format!("{PENDING}{name}"))).map_err(|e| e.to_string())
}

/// свободное имя в папке шаблонов: name, name-2.ext, name-3.ext… (занято и ждущим копией)
fn free_name(dir: &Path, file: &str) -> Result<String, String> {
    let (stem, ext) = match file.rsplit_once('.') {
        Some((a, b)) if !a.is_empty() => (a, format!(".{b}")),
        _ => (file, String::new()),
    };
    (1..100)
        .map(|i| if i == 1 { file.to_string() } else { format!("{stem}-{i}{ext}") })
        .find(|n| !dir.join(n).exists() && !dir.join(format!("{PENDING}{n}")).exists())
        .ok_or_else(|| crate::tf!("нет свободного имени", "no free name"))
}

/// включить ждущий шаблон: с этого момента он пишет свой файл и запускает reload
pub fn template_enable(name: &str) -> Result<String, String> {
    plain_name(name)?;
    let dir = templates_dir();
    let from = dir.join(format!("{PENDING}{name}"));
    if !from.is_file() {
        return Err(crate::tf!("шаблона уже нет", "the template is gone"));
    }
    let to = if dir.join(name).exists() { free_name(&dir, name)? } else { name.to_string() };
    std::fs::rename(&from, dir.join(&to)).map_err(|e| e.to_string())?;
    Ok(to)
}

/// копия файла в папку шаблонов, пока выключенная (скрытая): ответ — имя для списка
pub fn template_add(src: &Path) -> Result<String, String> {
    let small = std::fs::metadata(src).is_ok_and(|m| m.is_file() && m.len() <= MAX_TEMPLATE);
    let text = std::fs::read_to_string(src).ok().filter(|_| small).ok_or_else(|| {
        crate::tf!("нужен текстовый файл до 64 КБ", "a text file up to 64 KB is required")
    })?;
    let file = src
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.trim_start_matches('.'))
        .filter(|n| !n.is_empty())
        .unwrap_or("template.tmpl");
    let dir = templates_dir();
    let _ = std::fs::create_dir_all(&dir);
    let name = free_name(&dir, file)?;
    std::fs::write(dir.join(format!("{PENDING}{name}")), text).map_err(|e| e.to_string())?;
    Ok(name)
}

fn templates(p: &Pal, on: bool) {
    let log = templates_log();
    let old: Vec<PathBuf> = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        .collect();
    let dir = templates_dir();
    let mut wrote: Vec<PathBuf> = vec![];
    if on {
        if !dir.is_dir() {
            put_new(&dir.join("example.tmpl"), EXAMPLE);
        }
        for f in template_files() {
            let Ok(src) = std::fs::read_to_string(&f) else {
                continue;
            };
            let (output, reload, body) = header(&src);
            let Some(out) = output.map(|o| expand(&o)) else {
                continue;
            };
            put_new(&out, &render(&body, p));
            wrote.push(out);
            if let Some(cmd) = reload {
                // шаблон пользователя — его команда, из папки шаблонов
                let _ = std::process::Command::new("sh")
                    .args(["-c", &cmd])
                    .current_dir(&dir)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
        }
    }
    // выходы, которые больше не пишутся (шаблон убрали или всё выключили), — удалить
    for f in old.iter().filter(|f| !wrote.contains(f)) {
        rm_file(f);
    }
    if wrote.is_empty() {
        rm_file(&log);
    } else {
        let t: String = wrote
            .iter()
            .map(|f| format!("{}\n", f.display()))
            .collect();
        put_new(&log, &t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matugen_gets_the_shell_palette() {
        if !have("matugen") {
            return;
        }
        let p = Pal::of(&crate::theme::Theme::new(0xd0352d, 0.5, 0.5, 0.5, 0.5, false));
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n).display().to_string();
        std::fs::write(
            at("c.toml"),
            format!("[config]\n[templates.t]\ninput_path = '{}'\noutput_path = '{}'\n", at("in"), at("out")),
        )
        .unwrap();
        std::fs::write(at("in"), "{{colors.primary.default.hex}} {{colors.surface.dark.hex}} {{base16.base05.default.hex}}").unwrap();
        matugen(&p, Some(Path::new(&at("c.toml"))));
        let want = format!("{} {} {}", h(p.accent), h(p.bg), h(p.text));
        assert_eq!(std::fs::read_to_string(at("out")).unwrap(), want);
    }

    #[test]
    fn render_vars() {
        let p = Pal::of(&crate::theme::Theme::new(0xd0352d, 0.5, 0.5, 0.5, 0.5, false));
        let a = h(p.accent);
        let out = render("x={{accent}} y={{ accent.hex }} m={{mode}} z={{nope}} {{bg.rgb}}", &p);
        assert!(out.starts_with(&format!("x={a} y={} m=", a.trim_start_matches('#'))));
        assert!(out.contains("z={{nope}}"));
        assert!(!out.contains("{{bg.rgb}}"));
    }
}
