// «Что нового»: журнал изменений (CHANGELOG.md вшит в бинарник) на странице «о шелле»
// (about.rs); пока последний релиз не прочитан — у кнопки страницы дышит точка.
//
// Слова-ссылки в строках журнала ([батарея](bar.battery.time)) ведут прямо к настройке: вкладка,
// окошко модуля бара, прокрутка к строке и мигающая рамка вокруг неё (settings::draw). Куда
// ведёт адрес — таблица TARGETS; нужного модуля нет в баре — сперва спросить, добавить ли.
//
// Вид вкладки (кнопки релизов, счётчики, строки по видам) — как «что нового» в yami.

use crate::app::{App, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, C, R};
use crate::ui::{Act, Cur, Tone, Ui};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const LOG: &str = include_str!("../CHANGELOG.md");

/// сколько мигает рамка вокруг настройки после перехода по ссылке
pub const FLASH: Duration = Duration::from_millis(2100);
/// полупериод мигания
const BLINK_MS: u128 = 350;

/// кусок строки журнала
#[derive(Clone, Copy)]
pub struct Span {
    text: &'static str,
    /// адрес слова-ссылки
    link: Option<&'static str>,
    /// `код`: команда или ключ настройки
    code: bool,
    /// жирное начало строки — о чём она
    lead: bool,
}

/// вид строки: «-» — новое, «- ~» — стало иначе, «- !» — исправлено
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    New,
    Changed,
    Fixed,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::New, Kind::Changed, Kind::Fixed];

    pub fn label(self) -> &'static str {
        match self {
            Kind::New => "новое",
            Kind::Changed => "иначе",
            Kind::Fixed => "исправлено",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Kind::New => "plus",
            Kind::Changed => "reboot",
            Kind::Fixed => "check",
        }
    }

    fn color(self, t: crate::theme::Theme) -> C {
        match self {
            Kind::New => t.red,
            Kind::Changed => t.text_dim,
            Kind::Fixed => t.ok,
        }
    }
}

pub struct Item {
    pub kind: Kind,
    pub ru: Vec<Span>,
    pub en: Vec<Span>,
}

pub struct Release {
    /// «0.2.0 — 2026-12-14»: версия до тире, дальше дата
    pub head: &'static str,
    pub items: Vec<Item>,
}

impl Release {
    pub fn version(&self) -> &'static str {
        self.head.split_whitespace().next().unwrap_or("")
    }

    pub fn count(&self, k: Kind) -> usize {
        self.items.iter().filter(|i| i.kind == k).count()
    }
}

/// куда ведёт адрес: вкладка, модуль бара (его окошко настроек), ключ строки настройки (Act с
/// этим ключом подсвечивается) и подсказка «куда» на двух языках
pub struct Target {
    pub addr: &'static str,
    pub tab: &'static str,
    pub module: Option<&'static str>,
    pub key: Option<&'static str>,
    pub ru: &'static str,
    pub en: &'static str,
}

const fn t(
    addr: &'static str,
    tab: &'static str,
    module: Option<&'static str>,
    key: Option<&'static str>,
    ru: &'static str,
    en: &'static str,
) -> Target {
    Target {
        addr,
        tab,
        module,
        key,
        ru,
        en,
    }
}

pub const TARGETS: &[Target] = &[
    t("bar.battery.time", "bar", Some("bat"), Some("bat_time"), "бар › батарея › время вместо процентов", "bar › battery › time instead of percent"),
    t("bar.battery", "bar", Some("bat"), None, "бар › батарея", "bar › battery"),
    t("tab.bar", "bar", None, None, "настройки › бар", "settings › bar"),
    t("bar.shelf", "bar", None, None, "бар › полка", "bar › shelf"),
    t("bar.pos", "bar", None, Some("bar_pos"), "бар › край экрана", "bar › screen edge"),
    t("tab.flow", "flow", None, None, "настройки › автоматизация", "settings › automation"),
    t("tab.notif", "notif", None, None, "настройки › уведомления", "settings › notifications"),
    t("tab.config", "config", None, None, "о шелле › конфигурация", "about shell › configuration"),
    t("tab.color", "color", None, None, "настройки › тема и цвет", "settings › theme and colour"),
    t("bar.island", "bar", None, None, "бар › режим островка", "bar › island mode"),
    t("bar.corners", "bar", None, Some("bar_float"), "бар › форма бара", "bar › bar shape"),
    t("bar.weather", "place", None, None, "место и погода", "place and weather"),
    t("bar.fan", "bar", Some("fan"), Some("fan_style"), "бар › вентилятор", "bar › fan"),
    t("bar.caffeine", "bar", Some("caffeine"), None, "бар › кофеин", "bar › caffeine"),
    t("bar.wallpaper", "bar", Some("walls"), None, "бар › обои", "bar › wallpaper"),
    t("bar.privacy", "bar", Some("privacy_mic"), None, "бар › микрофон занят", "bar › microphone in use"),
    t("bar.control", "bar", None, None, "бар › панель управления", "bar › control panel"),
    t("bar.smartclock", "bar", Some("jobs"), Some("jobs_pct"), "бар › задачи", "bar › tasks"),
    t("dock.magnify", "dock", None, Some("dock_anim"), "док › при наведении", "dock › on hover"),
    t("dock.look", "dock", None, Some("dock_bg"), "док › вид панели", "dock › panel look"),
    t("dock.lock", "dock", None, Some("dock_locked"), "док › запретить изменения", "dock › lock the dock"),
    t("tab.widgets", "desk", None, None, "настройки › рабочий стол", "settings › desktop"),
    t("widget.timer", "desk", None, None, "виджеты › таймер", "widgets › timer"),
    t("widget.notes", "desk", None, None, "виджеты › заметки", "widgets › notes"),
    t("widget.vinyl", "desk", None, None, "виджеты › винил", "widgets › vinyl"),
    t("widget.clock", "desk", None, None, "виджеты › часы", "widgets › clock"),
    t("tab.desktop", "desk", None, None, "настройки › значки на столе", "settings › desktop icons"),
    t("tab.wallfx", "wallfx", None, None, "настройки › эффекты обоев", "settings › wallpaper effects"),
    t("wallfx.snow", "wallfx", None, None, "эффекты обоев › осадки", "wallpaper effects › weather"),
    t("tab.wallpaper", "wall", None, None, "настройки › обои", "settings › wallpaper"),
    t("tab.launcher", "launcher", None, None, "настройки › лаунчер", "settings › launcher"),
    t("launcher.emoji", "launcher", None, None, "лаунчер › эмодзи", "launcher › emoji"),
    t("tab.clipboard", "clipboard", None, None, "настройки › буфер обмена", "settings › clipboard"),
    t("tab.snap", "snap", None, None, "настройки › скриншоты", "settings › screenshots"),
    t("tab.smartpause", "media", None, Some("smart_pause"), "звук и плееры › умная пауза", "sound and players › smart pause"),
    t("tab.pip", "media", None, Some("pip_follow"), "звук и плееры › картинка в картинке", "sound and players › picture-in-picture"),
    t("tab.sound", "sound", None, None, "настройки › звук", "settings › sound"),
    t("tab.plugins", "plugins", None, None, "настройки › плагины", "settings › plugins"),
    t("tab.update", "update", None, None, "о шелле › обновление", "about shell › update"),
    t("tab.backups", "config", None, None, "о шелле › конфигурация", "about shell › configuration"),
    t("tab.osd", "notif", None, Some("osd_pos"), "настройки › уведомления", "settings › notifications"),
    t("tab.lock", "system", None, None, "настройки › блокировка", "settings › lock"),
    t("lock.layout", "system", None, None, "настройки › блокировка", "settings › lock"),
    t("tab.fonts", "look", None, None, "настройки › шрифты и значки", "settings › fonts and icons"),
    t("tab.icons", "look", None, Some("icon_style"), "шрифты и значки › стиль значков", "fonts and icons › icon style"),
];

pub fn target(addr: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|t| t.addr == addr)
}

/// журнал, разобранный один раз
pub fn log() -> &'static [Release] {
    static L: OnceLock<Vec<Release>> = OnceLock::new();
    L.get_or_init(|| parse(LOG))
}

fn parse(src: &'static str) -> Vec<Release> {
    let mut out: Vec<Release> = vec![];
    let mut comment = false;
    for line in src.lines() {
        let l = line.trim();
        if comment {
            comment = !l.contains("-->");
            continue;
        }
        if l.starts_with("<!--") {
            comment = !l.contains("-->");
            continue;
        }
        // разделы (###) — для чтения файла; вкладка собирает строки по видам
        if let Some(h) = l.strip_prefix("## ") {
            out.push(Release {
                head: h.trim(),
                items: vec![],
            });
        } else if let Some(it) = l.strip_prefix("- ") {
            let (kind, it) = if let Some(r) = it.strip_prefix("~ ") {
                (Kind::Changed, r)
            } else if let Some(r) = it.strip_prefix("! ") {
                (Kind::Fixed, r)
            } else {
                (Kind::New, it)
            };
            let it = it.strip_prefix("ru:").unwrap_or(it);
            let (ru, en) = it.split_once("| en:").unwrap_or((it, it));
            if let Some(r) = out.last_mut() {
                r.items.push(Item {
                    kind,
                    ru: lead(spans(ru.trim())),
                    en: lead(spans(en.trim())),
                });
            }
        }
    }
    out
}

/// «текст [слово](адрес) `код` текст» → куски
fn spans(mut s: &'static str) -> Vec<Span> {
    let span = |text, link, code| Span {
        text,
        link,
        code,
        lead: false,
    };
    let mut v = vec![];
    while let Some(a) = s.find(['[', '`']) {
        let rest = &s[a..];
        let parsed = if let Some(r) = rest.strip_prefix('`') {
            r.find('`').map(|e| (span(&r[..e], None, true), e + 2))
        } else {
            rest.find("](").and_then(|m| {
                let close = rest[m..].find(')')? + m;
                Some((span(&rest[1..m], Some(&rest[m + 2..close]), false), close + 1))
            })
        };
        let Some((sp, len)) = parsed else {
            break;
        };
        if a > 0 {
            v.push(span(&s[..a], None, false));
        }
        v.push(sp);
        s = &rest[len..];
    }
    if !s.is_empty() {
        v.push(span(s, None, false));
    }
    v
}

/// начало строки — до первого «: », «. », « — » или «; » — жирное; нет их — вся строка
fn lead(v: Vec<Span>) -> Vec<Span> {
    let mut out = Vec::with_capacity(v.len() + 1);
    let mut on = true;
    for mut s in v {
        let cut = if on && s.link.is_none() && !s.code {
            [": ", ". ", " — ", "; "]
                .iter()
                .filter_map(|p| s.text.find(p))
                .min()
        } else {
            None
        };
        if let Some(c) = cut {
            if c > 0 {
                out.push(Span {
                    text: &s.text[..c],
                    lead: true,
                    ..s
                });
            }
            s.text = &s.text[c..];
            on = false;
        }
        s.lead = on;
        out.push(s);
    }
    out
}

/// последний релиз ещё не открывали
pub fn unread(st: &State) -> bool {
    log()
        .first()
        .is_some_and(|r| r.version() != st.set.news_seen)
}

/// идёт мигание рамки
pub fn flashing(st: &State) -> bool {
    st.flash.is_some_and(|(_, at)| at.elapsed() < FLASH)
}

/// рамка сейчас горит (мигает полупериодами)
pub fn flash_on(st: &State) -> bool {
    st.flash
        .is_some_and(|(_, at)| at.elapsed() < FLASH && (at.elapsed().as_millis() / BLINK_MS) % 2 == 0)
}

/// ключ настройки, к которому относится зона (для подсветки)
pub fn act_key(a: &Act) -> Option<&'static str> {
    match a {
        Act::SBool(k) | Act::Drop(k) | Act::SNum(k, _) | Act::SCycle(k) | Act::SField(k) => Some(k),
        Act::SDockShape(_) => Some("dock_shape"),
        Act::SDockMark(_) => Some("dock_dot_style"),
        _ => None,
    }
}

/// вкладка «что нового»: кнопки релизов, шапка выбранного со счётчиками-фильтрами и строки по видам
pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let en = crate::i18n::en();
    let all = log();
    let pick = st.news_pick.min(all.len().saturating_sub(1));
    let Some(rel) = all.get(pick) else {
        ui.text_in(PX, R::new(b.x, b.y, b.w, 20), "журнал пуст", t.text_faint);
        return;
    };
    let mut y = chips(ui, b, all, pick);
    y = head(ui, st, b, y, rel);
    let mut tip: Option<(&'static Target, R)> = None;
    for k in Kind::ALL {
        if st.news_kind.is_some_and(|f| f != k) {
            continue;
        }
        for it in rel.items.iter().filter(|i| i.kind == k) {
            y = item(ui, b, y, k, if en { &it.en } else { &it.ru }, &mut tip);
        }
    }
    // зона до низа: прокрутка знает, где конец
    ui.zone(R::new(b.x, y, b.w, 1), Act::Block, Cur::Default);
    if let Some((tg, r)) = tip.filter(|_| st.news_ask.is_none()) {
        tooltip(ui, b, r, if en { tg.en } else { tg.ru });
    }
    if let Some(addr) = st.news_ask {
        ask(ui, st, b, addr);
    }
}

/// кнопки релизов рядами с переносом, новые впереди; отдаёт y под ними
fn chips(ui: &mut Ui, b: R, all: &[Release], pick: usize) -> i32 {
    const H: i32 = 26;
    const GAP: i32 = 8;
    let t = ui.t;
    let (mut x, mut y) = (b.x, b.y);
    for (i, r) in all.iter().enumerate() {
        let s = r.version();
        let w = ui.w(PX, s) + 20;
        if x + w > b.right() && x > b.x {
            x = b.x;
            y += H + GAP;
        }
        let c = R::new(x, y, w, H);
        let (sel, hov) = (i == pick, ui.hover(c));
        let fill = if sel {
            t.selection
        } else if hov {
            t.surface_hi
        } else {
            t.surface
        };
        let border = if sel { t.red } else { t.border.alpha(0.5) };
        ui.cv.pxbox(c, &BoxStyle::new(fill, border));
        let fg = if sel {
            t.text_hi
        } else if hov {
            t.text
        } else {
            t.text_dim
        };
        ui.text_center(PX, c, s, fg);
        ui.zone(c, Act::NewsPick(i), Cur::Pointer);
        x += w + GAP;
    }
    y + H + 18
}

/// версия с датой; справа — сколько чего, щелчок оставляет только этот вид (второй — снова всё)
fn head(ui: &mut Ui, st: &State, b: R, mut y: i32, rel: &Release) -> i32 {
    const H: i32 = 26;
    let t = ui.t;
    let face = crate::font::px(24);
    let name = format!("v{}", rel.version());
    let mut left = ui.cv.text_in(ui.f, face, R::new(b.x, y, b.w, H), &name, t.text_hi);
    if let Some((_, date)) = rel.head.split_once('—') {
        let r = R::new(b.x + left + 12, y + 2, 120, H);
        left += 12 + ui.cv.text_in(ui.f, PX, r, date.trim(), t.text_faint);
    }
    let tags: Vec<(Kind, String, i32)> = Kind::ALL
        .into_iter()
        .filter(|k| rel.count(*k) > 0)
        .map(|k| {
            let s = format!("{} {}", (ui.tr)(k.label()), rel.count(k));
            let w = ui.f.width(PX, &s) + 14 + 6 + 12;
            (k, s, w)
        })
        .collect();
    let total: i32 = tags.iter().map(|t| t.2 + 6).sum::<i32>() - 6;
    let mut x = b.right() - total;
    if x < b.x + left + 16 {
        // рядом с версией не встали — своим рядом
        y += H + 6;
        x = b.x;
    }
    for (k, s, w) in tags {
        let r = R::new(x, y, w, H);
        let (sel, hov) = (st.news_kind == Some(k), ui.hover(r));
        if sel {
            ui.cv.pxbox(r, &BoxStyle::new(t.selection, t.red));
        } else if hov {
            ui.cv.fill(r, t.selection.alpha(0.5));
        }
        // выбран один вид — остальные гаснут
        let off = st.news_kind.is_some() && !sel && !hov;
        let fg = if sel {
            t.text_hi
        } else if hov {
            t.text
        } else if off {
            t.text_faint
        } else {
            t.text_dim
        };
        let ic = if off { t.text_faint } else { k.color(t) };
        ui.cv.icon(k.icon(), r.x + 6, r.y + (H - 14) / 2, 2, ic);
        ui.cv
            .text_in(ui.f, PX, R::new(r.x + 26, r.y, w - 26, H), &s, fg);
        ui.zone(r, Act::NewsKind(k), Cur::Pointer);
        x += w + 6;
    }
    ui.cv.fill(R::new(b.x, y + H + 10, b.w, 1), t.border);
    y + H + 24
}

/// строка журнала: значок вида и слова с переносом; начало жирное, ссылки подчёркнуты акцентом
pub fn item(
    ui: &mut Ui,
    b: R,
    y: i32,
    kind: Kind,
    sp: &[Span],
    tip: &mut Option<(&'static Target, R)>,
) -> i32 {
    let t = ui.t;
    let lh = ui.f.line(PX) + 3;
    let x0 = b.x + 32;
    ui.cv
        .icon(kind.icon(), b.x + 6, y + (lh - 3 - 14) / 2, 2, kind.color(t));
    let right = b.right();
    let space = ui.f.width(PX, " ");
    let (mut x, mut y) = (x0, y);
    for s in sp {
        let text = s.text;
        // жирное — тем же шрифтом со сдвигом на точку, каждое слово на точку шире
        let fat = s.lead as i32;
        // слова по одному: перенос на границе слова; пробелы на краях куска сохраняем. Сначала
        // раскладка, потом рисование: ссылка из нескольких слов подсвечивается целиком
        let lead = text.starts_with(' ');
        let mut placed: Vec<(&str, i32, R)> = vec![];
        for (i, w) in text.split_whitespace().enumerate() {
            let mut gap = 0;
            if (i > 0 || lead) && x > x0 {
                x += space;
                gap = space;
            }
            let ww = ui.f.width(PX, w) + fat;
            // знак сразу за куском («[слово](…),») на новую строку не уходит
            let glued = i == 0 && !lead && w.chars().all(|c| c.is_ascii_punctuation());
            if x + ww > right && x > x0 && !glued {
                x = x0;
                y += lh;
                gap = 0;
            }
            // слова одной ссылки: подчёркивание и зона щелчка — и через пробел между ними
            let pad = if i > 0 { gap } else { 0 };
            placed.push((w, x, R::new(x - pad, y, ww + pad, lh - 2)));
            x += ww;
        }
        let link = s.link.and_then(target);
        let hov = link.is_some() && placed.iter().any(|p| ui.hover(p.2));
        let c = if hov {
            t.ember
        } else if link.is_some() || s.code {
            t.red
        } else if s.lead {
            t.text_hi
        } else {
            t.text_dim
        };
        for (w, wx, r) in &placed {
            for d in 0..=fat {
                ui.cv.text(ui.f, PX, *wx + d, r.y, w, c);
            }
            if let Some(tg) = link {
                ui.cv
                    .fill(R::new(r.x, r.y + lh - 4, r.w, 1), c.alpha(0.8));
                ui.zone(*r, Act::NewsLink(tg.addr), Cur::Pointer);
            }
        }
        if let (true, Some(tg), Some(p)) = (hov, link, placed.first()) {
            *tip = Some((tg, p.2));
        }
        // кусок кончился пробелом — следующий начнётся через пробел
        if text.ends_with(' ') && x > x0 {
            x += space;
        }
    }
    y + lh + 12
}

/// подсказка «куда ведёт» под словом
fn tooltip(ui: &mut Ui, b: R, at: R, s: &str) {
    let t = ui.t;
    let w = ui.f.width(PX, s) + 16;
    let x = at.x.min(b.right() - w).max(b.x);
    let r = R::new(x, at.bottom() + 4, w, 22);
    ui.cv
        .pxbox(r, &BoxStyle::new(t.glass_panel(), t.border).shadow(3));
    ui.cv
        .text_in(ui.f, PX, R::new(r.x + 8, r.y + 1, r.w - 12, 20), s, t.text);
}

/// «модуля нет в баре — добавить?»
fn ask(ui: &mut Ui, st: &State, b: R, addr: &'static str) {
    let t = ui.t;
    let Some(tg) = target(addr) else { return };
    let m = tg.module.unwrap_or("");
    ui.zone(
        R::new(b.x - 40, b.y - 40, b.w + 80, b.h + 400),
        Act::NewsAsk(false),
        Cur::Default,
    );
    let w = 380.min(b.w);
    let d = R::new(
        b.x + (b.w - w) / 2,
        b.y + crate::settings::scroll_of(st) + 60,
        w,
        112,
    );
    ui.cv
        .pxbox(d, &BoxStyle::new(t.glass_panel(), t.red).shadow(6));
    ui.zone(d, Act::Block, Cur::Default);
    let name = (ui.tr)(crate::bartab::mod_name(m)).to_string();
    let q = crate::tf!(
        "модуля «{}» нет в баре — добавить?",
        "«{}» is not on the bar — add it?",
        name
    );
    ui.cv.text_wrap(
        ui.f,
        PX,
        R::new(d.x + 14, d.y + 14, d.w - 28, 40),
        &q,
        t.text,
        2,
    );
    let bw = (d.w - 28 - 8) / 2;
    ui.button(
        R::new(d.x + 14, d.bottom() - 40, bw, 26),
        "добавить",
        "plus",
        Tone::Primary,
        false,
        true,
        Act::NewsAsk(true),
    );
    ui.button(
        R::new(d.x + 14 + bw + 8, d.bottom() - 40, bw, 26),
        "отмена",
        "close",
        Tone::Plain,
        false,
        true,
        Act::NewsAsk(false),
    );
}

impl App {
    /// вкладку «что нового» открыли — релиз прочитан, точка гаснет
    pub fn news_seen(&mut self) {
        if let Some(r) = log().first() {
            if self.st.set.news_seen != r.version() {
                self.st.set.news_seen = r.version().to_string();
                self.settings_changed();
            }
        }
    }

    /// переход по ссылке журнала: модуля нет в баре — спросить (add — уже ответили «да»)
    pub fn news_go(&mut self, addr: &'static str, add: bool) {
        let Some(tg) = target(addr) else { return };
        if let Some(m) = tg.module {
            let s = &self.st.set;
            let has = [&s.bar_left, &s.bar_center, &s.bar_right]
                .iter()
                .any(|v| v.iter().any(|x| x == m));
            if !has {
                if !add {
                    self.st.news_ask = Some(addr);
                    return;
                }
                self.st.set.bar_right.push(m.to_string());
                self.settings_changed();
            }
        }
        self.st.news_ask = None;
        self.st.search_focus = None;
        self.st.search_seek.set(false);
        self.st.stab = tg.tab;
        // вкладка уже переделана и искать в ней строку не надо — остаёмся в новом окне
        let own = tg.key.is_none() && tg.module.is_none() && crate::setnew::has(tg.tab);
        self.st.set_new &= own;
        self.st.field_focus = None;
        self.st.bar_ed.add = None;
        // у полки своя страница на месте вкладки «бар»
        self.st.bar_ed.shelf = addr == "bar.shelf";
        self.st.bar_ed.gear = tg.module.map(String::from);
        self.st.bar_ed.gear_at = None;
        self.st.sscroll = (0, tg.tab);
        self.st.flash = tg.key.map(|k| (k, Instant::now()));
        // строка внутри вкладки — долистать до неё (окошко модуля и так сверху)
        self.st.flash_seek.set(tg.key.is_some() && tg.module.is_none());
        self.tab_probe();
        self.dirty_panels();
    }
}
