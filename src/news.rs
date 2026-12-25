// «Новое»: журнал изменений (CHANGELOG.md вшит в бинарник) во вкладке настроек. Кнопка внизу
// списка вкладок; пока последний релиз не прочитан — рядом дышит точка акцентного цвета.
//
// Слова-ссылки в строках журнала ([батарея](bar.battery.time)) ведут прямо к настройке: вкладка,
// окошко модуля бара, прокрутка к строке и мигающая рамка вокруг неё (settings::draw). Куда
// ведёт адрес — таблица TARGETS; нужного модуля нет в баре — сперва спросить, добавить ли.

use crate::app::{App, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::ui::{Act, Cur, Tone, Ui};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const LOG: &str = include_str!("../CHANGELOG.md");

/// сколько мигает рамка вокруг настройки после перехода по ссылке
pub const FLASH: Duration = Duration::from_millis(2100);
/// полупериод мигания
const BLINK_MS: u128 = 350;

pub enum Span {
    Text(&'static str),
    /// слово-ссылка и её адрес
    Link(&'static str, &'static str),
}

pub struct Section {
    pub ru: &'static str,
    pub en: &'static str,
    /// строки: русская и английская
    pub items: Vec<(Vec<Span>, Vec<Span>)>,
}

pub struct Release {
    /// «0.2.0 — 2026-12-14»: версия до тире, дальше дата
    pub head: &'static str,
    pub sections: Vec<Section>,
}

impl Release {
    pub fn version(&self) -> &'static str {
        self.head.split_whitespace().next().unwrap_or("")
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
    t("tab.config", "config", None, None, "настройки › конфигурация", "settings › configuration"),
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
    t("tab.update", "update", None, None, "настройки › обновление", "settings › update"),
    t("tab.backups", "config", None, None, "настройки › конфигурация", "settings › configuration"),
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
        if let Some(h) = l.strip_prefix("### ") {
            let (ru, en) = h.split_once(" · ").unwrap_or((h, h));
            if let Some(r) = out.last_mut() {
                r.sections.push(Section {
                    ru: ru.trim(),
                    en: en.trim(),
                    items: vec![],
                });
            }
        } else if let Some(h) = l.strip_prefix("## ") {
            out.push(Release {
                head: h.trim(),
                sections: vec![],
            });
        } else if let Some(it) = l.strip_prefix("- ") {
            let it = it.strip_prefix("ru:").unwrap_or(it);
            let (ru, en) = it.split_once("| en:").unwrap_or((it, it));
            let Some(r) = out.last_mut() else { continue };
            if r.sections.is_empty() {
                r.sections.push(Section {
                    ru: "",
                    en: "",
                    items: vec![],
                });
            }
            if let Some(s) = r.sections.last_mut() {
                s.items.push((spans(ru.trim()), spans(en.trim())));
            }
        }
    }
    out
}

/// «текст [слово](адрес) текст» → куски
fn spans(mut s: &'static str) -> Vec<Span> {
    let mut v = vec![];
    while let Some(a) = s.find('[') {
        let rest = &s[a..];
        let parsed = rest.find("](").and_then(|m| {
            let close = rest[m..].find(')')? + m;
            Some((&rest[1..m], &rest[m + 2..close], close))
        });
        let Some((word, addr, close)) = parsed else {
            break;
        };
        if a > 0 {
            v.push(Span::Text(&s[..a]));
        }
        v.push(Span::Link(word, addr));
        s = &rest[close + 1..];
    }
    if !s.is_empty() {
        v.push(Span::Text(s));
    }
    v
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

/// кнопка «новое» внизу списка вкладок; точка дышит, пока релиз не прочитан
pub fn side_button(ui: &mut Ui, st: &State, r: R) {
    let t = ui.t;
    let sel = st.stab == "news";
    let hov = ui.hover(r);
    if sel {
        ui.cv.fill(r, t.selection);
        ui.cv.fill(R::new(r.x - 8, r.y, 3, r.h), t.red);
    } else if hov {
        ui.cv.fill(r, t.selection.alpha(0.5));
    }
    let fg = if sel {
        t.text_hi
    } else if hov {
        t.text
    } else {
        t.text_dim
    };
    ui.cv.icon("spark", r.x + 8, r.y + (r.h - 14) / 2, 2, t.red);
    let w = ui.text_in(PX, R::new(r.x + 30, r.y, r.w - 34, r.h), "новое", fg);
    if unread(st) {
        // дыхание: яркость по синусу, период ~2 с
        let ph = st.started.elapsed().as_secs_f32() * std::f32::consts::TAU / 2.0;
        let k = 0.25 + 0.75 * (0.5 + 0.5 * ph.sin());
        let x = (r.x + 30 + w + 8).min(r.right() - 12);
        ui.cv
            .fill(R::new(x - 1, r.cy() - 4, 8, 8), t.red.alpha(k * 0.3));
        ui.cv.fill(R::new(x + 1, r.cy() - 2, 4, 4), t.red.alpha(k));
    }
    ui.zone(r, Act::STab("news"), Cur::Pointer);
}

/// вкладка «новое»
pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let en = crate::i18n::en();
    let all = log();
    let Some(last) = all.first() else {
        ui.text_in(PX, R::new(b.x, b.y, b.w, 20), "журнал пуст", t.text_faint);
        return;
    };
    // шапка: версия и дата; справа — прошлые релизы (если они есть)
    let face = crate::font::px(24);
    ui.cv.text(ui.f, face, b.x, b.y, &format!("v{}", last.version()), t.red);
    let date = last.head.split_once('—').map_or("", |d| d.1.trim());
    let lw = ui.f.width(face, &format!("v{}", last.version()));
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(b.x + lw + 12, b.y + 4, 200, 20),
        date,
        t.text_faint,
    );
    if all.len() > 1 {
        let label = if st.news_old {
            "только последний"
        } else {
            "прошлые релизы"
        };
        let bw = ui.f.width(PX, (ui.tr)(label)) + 44;
        ui.button(
            R::new(b.right() - bw, b.y, bw, 26),
            label,
            "clock",
            Tone::Plain,
            st.news_old,
            true,
            Act::NewsOld,
        );
    }
    let mut y = b.y + 40;
    let mut tip: Option<(&'static Target, R)> = None;
    let shown = if st.news_old { all.len() } else { 1 };
    for (ri, rel) in all.iter().take(shown).enumerate() {
        if ri > 0 {
            y += 10;
            y = crate::settings::title(ui, b.x, y, b.w, &format!("v{}", rel.head));
        }
        for sec in &rel.sections {
            let name = if en { sec.en } else { sec.ru };
            if !name.is_empty() {
                y = section_head(ui, b, y, name);
            }
            for (ru, enl) in &sec.items {
                let sp = if en { enl } else { ru };
                y = item(ui, b, y, sp, &mut tip);
            }
            y += 6;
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

fn section_head(ui: &mut Ui, b: R, y: i32, name: &str) -> i32 {
    let t = ui.t;
    ui.cv.fill(R::new(b.x, y + 7, 6, 6), t.red);
    ui.cv
        .text_in(ui.f, PX, R::new(b.x + 14, y, b.w - 14, 20), name, t.text);
    y + 24
}

/// строка журнала: маркер и слова с переносом; ссылки — подчёркнутые акцентом
fn item(
    ui: &mut Ui,
    b: R,
    y: i32,
    sp: &[Span],
    tip: &mut Option<(&'static Target, R)>,
) -> i32 {
    let t = ui.t;
    let lh = ui.f.line(PX) + 3;
    let x0 = b.x + 14;
    ui.cv.fill(R::new(b.x + 2, y + lh / 2 - 2, 3, 3), t.text_faint);
    let right = b.right();
    let space = ui.f.width(PX, " ");
    let (mut x, mut y) = (x0, y);
    for s in sp {
        let (text, link) = match s {
            Span::Text(s) => (*s, None),
            Span::Link(w, a) => (*w, target(a)),
        };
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
            let ww = ui.f.width(PX, w);
            if x + ww > right && x > x0 {
                x = x0;
                y += lh;
                gap = 0;
            }
            // слова одной ссылки: подчёркивание и зона щелчка — и через пробел между ними
            let pad = if i > 0 { gap } else { 0 };
            placed.push((w, x, R::new(x - pad, y, ww + pad, lh - 2)));
            x += ww;
        }
        match link {
            Some(tg) => {
                let hov = placed.iter().any(|p| ui.hover(p.2));
                let c = if hov { t.ember } else { t.red };
                for (w, wx, r) in &placed {
                    ui.cv.text(ui.f, PX, *wx, r.y, w, c);
                    ui.cv
                        .fill(R::new(r.x, r.y + lh - 4, r.w, 1), c.alpha(0.8));
                    ui.zone(*r, Act::NewsLink(tg.addr), Cur::Pointer);
                }
                if hov {
                    if let Some(p) = placed.first() {
                        *tip = Some((tg, p.2));
                    }
                }
            }
            None => {
                for (w, wx, r) in &placed {
                    ui.cv.text(ui.f, PX, *wx, r.y, w, t.text_dim);
                }
            }
        }
        // кусок кончился пробелом — следующий начнётся через пробел
        if text.ends_with(' ') && x > x0 {
            x += space;
        }
    }
    y + lh + 2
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
    /// вкладку «новое» открыли — релиз прочитан, точка гаснет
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
