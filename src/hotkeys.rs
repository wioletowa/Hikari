//! Вкладка «глобальные бинды»: глобальные сочетания, о которых программы попросили портал GlobalShortcuts.
//!
//! Хранит их GNOME: в dconf лежит список программ и у каждой — действия с клавишами. Клавиши ловит
//! компоновщик, а раздаёт xdg-desktop-portal-gnome. Здесь то же, что делает GNOME Settings: записать
//! новое сочетание и сказать порталу о замене — работающие программы получают его сразу.

use crate::app::{App, Msg, SKind, State};
use crate::gfx::R;
use crate::setnew::{caption, card, hint, note, Kind, Row};
use crate::ui::{Act, Ui};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use std::process::Command;

const ROOT: &str = "/org/gnome/settings-daemon/global-shortcuts/";

#[derive(Clone, Debug, PartialEq)]
pub enum HotAct {
    /// ждать клавиши для действия: программа, действие
    Hear(String, String),
    /// снять сочетание с того действия, что ждёт
    Clear,
}

/// действие программы
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shortcut {
    pub id: String,
    pub text: String,
    /// сочетания записью GTK: `<Control><Alt>space`
    pub keys: Vec<String>,
    /// прочие поля записи как есть: имя и значение в тексте GVariant
    rest: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub id: String,
    pub list: Vec<Shortcut>,
}

#[derive(Default)]
pub struct Hotkeys {
    /// None — ещё не прочитано
    pub list: Option<Vec<Program>>,
    /// хранилища нет: не установлен dconf
    pub missing: bool,
    /// что сейчас ждёт клавиш
    pub hear: Option<(String, String)>,
    /// какие модификаторы при этом держат
    pub held: Modifiers,
    /// почему последнее нажатие не подошло
    pub oops: Option<String>,
}

// ── хранилище ───────────────────────────────────────────────────────────────
/// разбор текста GVariant, каким его печатает dconf: ровно то, что бывает в этих записях
struct Text<'a> {
    s: &'a str,
    at: usize,
}

impl<'a> Text<'a> {
    fn skip(&mut self) {
        let rest = &self.s[self.at..];
        self.at += rest.len() - rest.trim_start().len();
        // приписка типа у пустых: `@as []`
        if self.s[self.at..].starts_with('@') {
            self.at += self.s[self.at..].find(' ').unwrap_or(0);
            self.skip();
        }
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip();
        let hit = self.s[self.at..].starts_with(c);
        if hit {
            self.at += c.len_utf8();
        }
        hit
    }

    fn string(&mut self) -> Option<String> {
        self.skip();
        let mut it = self.s[self.at..].char_indices();
        let quote = it.next().map(|c| c.1).filter(|c| matches!(c, '\'' | '"'))?;
        let mut out = String::new();
        while let Some((i, c)) = it.next() {
            match c {
                c if c == quote => {
                    self.at += i + 1;
                    return Some(out);
                }
                '\\' => match it.next()?.1 {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    u @ ('u' | 'U') => {
                        let n = if u == 'u' { 4 } else { 8 };
                        let code: String = (0..n).filter_map(|_| it.next()).map(|c| c.1).collect();
                        out.push(char::from_u32(u32::from_str_radix(&code, 16).ok()?)?);
                    }
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        None
    }

    /// `[a, b]`, `(a, b)`, `{a, b}`: каждое — через item
    fn many(&mut self, open: char, close: char, mut item: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        if !self.eat(open) {
            return None;
        }
        while !self.eat(close) {
            item(self)?;
            self.eat(',');
        }
        Some(())
    }

    /// перешагнуть любое значение и отдать его текст
    fn raw(&mut self) -> Option<&'a str> {
        self.skip();
        let from = self.at;
        let mut deep = 0;
        while let Some(c) = self.s[self.at..].chars().next() {
            match c {
                '\'' | '"' => {
                    self.string()?;
                    continue;
                }
                '[' | '(' | '{' | '<' => deep += 1,
                ']' | ')' | '}' | '>' if deep > 0 => deep -= 1,
                ']' | ')' | '}' | '>' | ',' if deep == 0 => break,
                _ => {}
            }
            self.at += c.len_utf8();
        }
        Some(self.s[from..self.at].trim_end())
    }
}

fn strings(s: &str) -> Option<Vec<String>> {
    let mut out = vec![];
    let mut t = Text { s, at: 0 };
    t.many('[', ']', |t| t.string().map(|s| out.push(s)))?;
    Some(out)
}

fn parse(s: &str) -> Option<Vec<Shortcut>> {
    let mut all = vec![];
    Text { s, at: 0 }.many('[', ']', |t| {
        let mut one = Shortcut::default();
        if !t.eat('(') {
            return None;
        }
        one.id = t.string()?;
        t.eat(',');
        t.many('{', '}', |t| {
            let name = t.string()?;
            if !t.eat(':') {
                return None;
            }
            let raw = t.raw()?;
            let inner = raw.strip_prefix('<').and_then(|r| r.strip_suffix('>')).unwrap_or(raw);
            match name.as_str() {
                "description" => one.text = Text { s: inner, at: 0 }.string()?,
                "shortcuts" => one.keys = strings(inner)?,
                _ => one.rest.push((name, raw.to_string())),
            }
            Some(())
        })?;
        t.eat(')').then(|| all.push(one))
    })?;
    Some(all)
}

fn quote(s: &str) -> String {
    let s = s.replace('\\', "\\\\").replace('\'', "\\'").replace('\n', "\\n").replace('\t', "\\t");
    format!("'{s}'")
}

fn print(list: &[Shortcut]) -> String {
    let one = |s: &Shortcut| {
        let mut f = vec![];
        // без сочетания поля нет вовсе — так же пишет GNOME
        if !s.keys.is_empty() {
            f.push(format!("'shortcuts': <[{}]>", s.keys.iter().map(|k| quote(k)).collect::<Vec<_>>().join(", ")));
        }
        f.push(format!("'description': <{}>", quote(&s.text)));
        f.extend(s.rest.iter().map(|(n, v)| format!("{}: {v}", quote(n))));
        format!("({}, {{{}}})", quote(&s.id), f.join(", "))
    };
    if list.is_empty() {
        return "@a(sa{sv}) []".into();
    }
    format!("[{}]", list.iter().map(one).collect::<Vec<_>>().join(", "))
}

fn dconf(args: &[&str]) -> Option<String> {
    let o = Command::new("dconf").args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// имя программы — часть пути в хранилище
fn path(app: &str) -> Option<String> {
    (!app.is_empty() && !app.contains('/')).then(|| format!("{ROOT}{app}/shortcuts"))
}

fn load_one(app: &str) -> Option<Program> {
    let list = parse(&dconf(&["read", &path(app)?])?)?;
    (!list.is_empty()).then(|| Program { id: app.into(), list })
}

fn load() -> Vec<Program> {
    let names = dconf(&["read", &format!("{ROOT}applications")]).and_then(|s| strings(&s)).unwrap_or_default();
    names.iter().filter_map(|a| load_one(a)).collect()
}

/// Поменять одно действие в свежей записи: программа могла дополнить её, пока вкладка открыта
fn store(app: &str, id: &str, keys: Vec<String>) -> Option<()> {
    let mut p = load_one(app)?;
    p.list.iter_mut().find(|s| s.id == id)?.keys = keys;
    dconf(&["write", &path(app)?, &print(&p.list)])?;
    rebind(&p);
    Some(())
}

/// Сказать порталу о замене. Портал не запущен — сказать некому: он прочитает сам
fn rebind(p: &Program) {
    use std::collections::HashMap;
    use zbus::zvariant::Value;
    let list: Vec<(&str, HashMap<&str, Value>)> = p
        .list
        .iter()
        .map(|s| {
            let f = [("description", Value::from(s.text.as_str())), ("shortcuts", Value::from(s.keys.clone()))];
            (s.id.as_str(), f.into())
        })
        .collect();
    // своего имени на шине у этого объекта нет: он на шине самого портала
    let (bus, name) = ("org.freedesktop.impl.portal.desktop.gnome", "org.gnome.GlobalShortcutsRebind");
    let r = zbus::blocking::Connection::session().and_then(|c| {
        c.call_method(Some(bus), "/org/gnome/globalshortcuts", Some(name), "RebindShortcuts", &(p.id.as_str(), list))
    });
    if let Err(e) = r {
        hikari_px::logln!("hikari: сочетания {}: {e}", p.id);
    }
}

// ── клавиши ─────────────────────────────────────────────────────────────────
/// имя клавиши для GTK; None — нажат сам модификатор
fn gtk_key(e: &KeyEvent) -> Option<String> {
    if let Some(c) = crate::keys::latin_letter(e) {
        return Some(c.to_ascii_lowercase().to_string());
    }
    let n = crate::keys::key_name(e)?;
    if ["Shift_", "Control_", "Alt_", "Super_", "Meta_", "Hyper_", "ISO_", "Caps_", "Num_"].iter().any(|p| n.starts_with(p)) || n == "Multi_key" {
        return None;
    }
    // знаки шелл зовёт по-своему (BracketLeft), а в xkb их имена с маленькой
    let sign = ["Minus", "Equal", "BracketLeft", "BracketRight", "Semicolon", "Apostrophe", "Grave", "Backslash", "Comma", "Period", "Slash"];
    Some(if sign.contains(&n.as_str()) { n.to_lowercase() } else { n })
}

fn prefix(m: &Modifiers) -> String {
    [(m.logo, "<Super>"), (m.ctrl, "<Control>"), (m.alt, "<Alt>"), (m.shift, "<Shift>")]
        .iter()
        .filter(|x| x.0)
        .map(|x| x.1)
        .collect()
}

/// Одна буква без модификатора отняла бы её у всех программ. Функциональные и мультимедийные — можно
fn fits(m: &Modifiers, key: &str) -> bool {
    let own = key.starts_with("XF86") || (key.len() > 1 && key.starts_with('F') && key[1..].parse::<u8>().is_ok());
    m.logo || m.ctrl || m.alt || own || matches!(key, "Pause" | "Print" | "Scroll_Lock")
}

/// `<Control><Alt>space` → `Ctrl + Alt + Space`
pub fn pretty(accel: &str) -> String {
    let mut parts = vec![];
    let mut s = accel;
    while let Some((m, rest)) = s.strip_prefix('<').and_then(|r| r.split_once('>')) {
        parts.push(match m.to_lowercase().as_str() {
            "control" | "ctrl" | "primary" => "Ctrl".to_string(),
            "alt" | "mod1" => "Alt".to_string(),
            "super" | "mod4" => "Super".to_string(),
            "shift" => "Shift".to_string(),
            _ => m.to_string(),
        });
        s = rest;
    }
    let key = match s {
        "" => return parts.join(" + "),
        "comma" => ",".into(),
        "period" => ".".into(),
        "slash" => "/".into(),
        "backslash" => "\\".into(),
        "minus" => "−".into(),
        "equal" => "=".into(),
        "semicolon" => ";".into(),
        "apostrophe" => "'".into(),
        "grave" => "`".into(),
        "bracketleft" => "[".into(),
        "bracketright" => "]".into(),
        "Return" => "Enter".into(),
        "Left" => "←".into(),
        "Right" => "→".into(),
        "Up" => "↑".into(),
        "Down" => "↓".into(),
        s => {
            let s = s.trim_start_matches("XF86").replace('_', " ");
            let mut c = s.chars();
            c.next().map(|a| a.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        }
    };
    parts.push(key);
    parts.join(" + ")
}

/// части сочетания в одном порядке: `<Alt><Control>x` и `<Control><Alt>x` — одно и то же
fn same(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let s = pretty(s).to_lowercase();
        let mut v: Vec<String> = s.split(" + ").map(str::to_string).collect();
        v.sort();
        v
    };
    norm(a) == norm(b)
}

fn app_of<'a>(st: &'a State, id: &str) -> Option<&'a crate::icons::App> {
    st.apps.iter().find(|a| a.id.eq_ignore_ascii_case(id))
}

fn name_of(st: &State, id: &str) -> String {
    app_of(st, id).map_or(id, |a| &a.name).to_string()
}

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let k = &st.hotkeys;
    if k.missing {
        hint(ui, b, "сочетания хранит dconf, а он не установлен");
        return;
    }
    let Some(list) = &k.list else { return };
    if list.is_empty() {
        hint(ui, b, "ни одна программа ещё не просила глобальных сочетаний");
        return;
    }
    let mut y = b.y;
    for p in list {
        // имена программ и их действий — как есть, без перевода
        let tr = std::mem::replace(&mut ui.tr, |s| s);
        y = caption(ui, b.x, y, b.w, &name_of(st, &p.id));
        let icon = app_of(st, &p.id).map_or("", |a| a.icon.as_str());
        let mut waits = false;
        let rows = p
            .list
            .iter()
            .map(|s| {
                let on = k.hear.as_ref().is_some_and(|h| h.0 == p.id && h.1 == s.id);
                waits |= on;
                let mut pills = vec![];
                if on {
                    let held = prefix(&k.held);
                    let text = if held.is_empty() { tr("клавиши…").to_string() } else { format!("{} + …", pretty(&held)) };
                    if !s.keys.is_empty() {
                        pills.push((tr("убрать").to_string(), false, true, Act::Hot(HotAct::Clear)));
                    }
                    pills.push((text, true, true, Act::Hot(HotAct::Hear(p.id.clone(), s.id.clone()))));
                } else {
                    let now = s.keys.iter().map(|k| pretty(k)).collect::<Vec<_>>().join(", ");
                    let text = if now.is_empty() { tr("назначить").to_string() } else { now };
                    pills.push((text, false, true, Act::Hot(HotAct::Hear(p.id.clone(), s.id.clone()))));
                }
                Row { name: if s.text.is_empty() { &s.id } else { &s.text }, sub: "", kind: Kind::Pills(pills), icon }
            })
            .collect();
        y = card(ui, st, b.x, y, b.w, rows);
        ui.tr = tr;
        if let Some(why) = k.oops.as_ref().filter(|_| waits) {
            y = note(ui, b, y, why);
        }
    }
}

impl App {
    /// перечитать в нити: dconf — отдельная программа
    pub(crate) fn hot_refresh(&mut self) {
        if !(self.st.settings_shown && self.st.stab == "keys") {
            return;
        }
        if !crate::proc::which("dconf") {
            self.st.hotkeys.missing = true;
            return;
        }
        self.st.hotkeys.missing = false;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Hotkeys(load()));
        });
    }

    pub(crate) fn hot_ready(&mut self, mut list: Vec<Program>) {
        list.sort_by_key(|p| name_of(&self.st, &p.id).to_lowercase());
        if self.st.hotkeys.list.as_ref() != Some(&list) {
            self.st.hotkeys.list = Some(list);
            self.dirty(&SKind::Settings);
        }
    }

    pub(crate) fn hot_click(&mut self, a: HotAct) {
        match a {
            HotAct::Hear(app, id) => {
                let same = self.st.hotkeys.hear.as_ref().is_some_and(|h| (&h.0, &h.1) == (&app, &id));
                self.hot_stop();
                if !same {
                    self.st.hotkeys.hear = Some((app, id));
                    self.hot_hush();
                }
            }
            HotAct::Clear => self.hot_set(vec![]),
        }
        self.dirty(&SKind::Settings);
    }

    /// пока ждём клавиш, компоновщик отдаёт окну и свои сочетания
    fn hot_hush(&mut self) {
        let Some(m) = &self.hush_mgr else { return };
        let seat = self.seat.seats().next();
        let surf = self.find(&SKind::Settings).first().and_then(|id| self.surfs.get(id)).map(|s| s.layer.wl_surface().clone());
        if let (Some(seat), Some(surf)) = (seat, surf) {
            self.hush = Some(m.inhibit_shortcuts(&surf, &seat, &self.qh, ()));
        }
    }

    pub(crate) fn hot_stop(&mut self) {
        if let Some(h) = self.hush.take() {
            h.destroy();
        }
        let k = &mut self.st.hotkeys;
        k.oops = None;
        k.held = Modifiers::default();
        if k.hear.take().is_some() {
            self.dirty(&SKind::Settings);
        }
    }

    /// модификаторы, что держат, видны сразу
    pub(crate) fn hot_mods(&mut self) {
        if self.st.hotkeys.hear.is_some() {
            self.st.hotkeys.held = self.mods;
            self.dirty(&SKind::Settings);
        }
    }

    /// true — клавиша ушла сюда
    pub(crate) fn hot_key(&mut self, e: &KeyEvent) -> bool {
        let Some((app, id)) = self.st.hotkeys.hear.clone() else { return false };
        let m = self.mods;
        let bare = !(m.logo || m.ctrl || m.alt || m.shift);
        if e.keysym == Keysym::Escape && bare {
            self.hot_stop();
            return true;
        }
        if e.keysym == Keysym::BackSpace && bare {
            self.hot_set(vec![]);
            return true;
        }
        let Some(key) = gtk_key(e) else { return true };
        let accel = format!("{}{key}", prefix(&m));
        let taken = self.st.hotkeys.list.iter().flatten().find_map(|p| {
            p.list.iter().filter(|s| (&p.id, &s.id) != (&app, &id)).find(|s| s.keys.iter().any(|k| same(k, &accel))).map(|s| (p.id.clone(), s.text.clone()))
        });
        self.st.hotkeys.oops = if !fits(&m, &key) {
            Some(crate::i18n::select("нужен Ctrl, Alt или Super", "needs Ctrl, Alt or Super").into())
        } else {
            taken.map(|(p, s)| crate::tf!("{} уже занято: {}, {}", "{} is taken: {}, {}", pretty(&accel), name_of(&self.st, &p), s))
        };
        if self.st.hotkeys.oops.is_none() {
            self.hot_set(vec![accel]);
        }
        self.dirty(&SKind::Settings);
        true
    }

    fn hot_set(&mut self, keys: Vec<String>) {
        let Some((app, id)) = self.st.hotkeys.hear.clone() else { return };
        self.hot_stop();
        if let Some(s) = self.st.hotkeys.list.iter_mut().flatten().filter(|p| p.id == app).flat_map(|p| &mut p.list).find(|s| s.id == id) {
            s.keys = keys.clone();
        }
        self.dirty(&SKind::Settings);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if store(&app, &id, keys).is_none() {
                hikari_px::logln!("hikari: сочетание не записалось: {app}");
            }
            // показать то, что и правда записано
            let _ = tx.send(Msg::Hotkeys(load()));
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> Vec<Program> {
        let s = |id: &str, text: &str, keys: &[&str]| Shortcut { id: id.into(), text: text.into(), keys: keys.iter().map(|k| k.to_string()).collect(), rest: vec![] };
        vec![
            Program { id: "discord".into(), list: vec![s("deafen", "Вкл./выкл. звук в динамиках", &["<Control><Alt>space"]), s("mute", "Вкл./выкл. микрофон", &[])] },
            Program { id: "com.obsproject.Studio".into(), list: vec![s("rec", "Начать запись", &["<Super>F9"]), s("save", "Сохранить повтор с очень длинным названием действия", &["<Shift><Super>comma"])] },
        ]
    }

    #[test]
    fn storage_text_round_trips() {
        let s = r#"[('F1-Ctrl+Alt+Space', {'description': <'Claude shortcut: Ctrl+Alt+Space'>}), ("it's", {'shortcuts': <['<Control><Alt>space', 'F9']>, 'description': <'a\\b \u0417\n'>, 'own': <(uint32 5, ['x, y'])>})]"#;
        let list = parse(s).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].keys.is_empty());
        assert_eq!((list[1].id.as_str(), list[1].text.as_str()), ("it's", "a\\b З\n"));
        assert_eq!(list[1].keys, ["<Control><Alt>space", "F9"]);
        // незнакомое поле не теряется
        assert_eq!(list[1].rest, [("own".to_string(), "<(uint32 5, ['x, y'])>".to_string())]);
        assert_eq!(parse(&print(&list)).unwrap(), list);
        assert_eq!(parse("@a(sa{sv}) []").unwrap(), []);
        assert_eq!(strings("@as []").unwrap(), Vec::<String>::new());
        assert_eq!(strings("['a', 'b']").unwrap(), ["a", "b"]);
        assert!(parse("[('a', {'shortcuts': <['x'").is_none() && parse("").is_none());
    }

    #[test]
    fn keys_read_well_and_compare_in_any_order() {
        assert_eq!(pretty("<Control><Alt>space"), "Ctrl + Alt + Space");
        assert_eq!(pretty("<Super>F9"), "Super + F9");
        assert_eq!(pretty("XF86AudioPlay"), "AudioPlay");
        assert_eq!(pretty("<Shift><Super>comma"), "Shift + Super + ,");
        assert!(same("<Alt><Control>x", "<Primary><Mod1>X") && !same("<Alt>x", "<Alt><Shift>x"));
        assert!(path("a/b").is_none() && path("").is_none());
    }

    #[test]
    fn bare_letters_are_refused() {
        let key = |raw_code, keysym| KeyEvent { time: 0, raw_code, keysym, utf8: None };
        // русская раскладка: буква — по месту на клавиатуре
        assert_eq!(gtk_key(&key(16, Keysym::Cyrillic_shorti)).as_deref(), Some("q"));
        assert_eq!(gtk_key(&key(51, Keysym::comma)).as_deref(), Some("comma"));
        assert_eq!(gtk_key(&key(2, Keysym::exclam)).as_deref(), Some("1"));
        assert_eq!(gtk_key(&key(57, Keysym::space)).as_deref(), Some("space"));
        assert_eq!(gtk_key(&key(29, Keysym::Control_L)), None);
        let none = Modifiers::default();
        assert!(!fits(&none, "q") && !fits(&Modifiers { shift: true, ..none }, "q"));
        assert!(fits(&none, "F9") && fits(&none, "XF86AudioPlay") && fits(&Modifiers { logo: true, ..none }, "q"));
        assert!(!fits(&none, "F"));
    }
}
