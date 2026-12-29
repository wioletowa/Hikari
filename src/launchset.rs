// Вкладка настроек «лаунчер»: подвкладки «общее · курсы · перевод · калькулятор · история».
// Всё пишется в объект `launcher` настроек (секции как в config.toml dart: view, power, launch,
// convert, translate, calc); лаунчер пересобирает поиск при следующем открытии, если объект сменился.
// i18n: inline pairs

use crate::app::{App, SKind, State};
use crate::font::PX;
use crate::gfx::{BoxStyle, R};
use crate::settings::{opt_btn, title};
use crate::ui::{Act, Cur, Field, Tone, Ui};
use serde_json::{json, Value};
use hikari_launch::convert::currency;
use hikari_launch::translate::languages::LANGS;

/// подвкладки: ключ и подпись
pub(crate) const TABS: &[(&str, &str)] = &[
    ("general", "общее"),
    ("rates", "курсы"),
    ("translate", "перевод"),
    ("calc", "калькулятор"),
    ("history", "история"),
];

/// что ищет лаунчер: секция настроек
pub(crate) const PROVIDERS: &[(&str, &str)] = &[
    ("apps", "приложения"),
    ("calc", "калькулятор"),
    ("convert", "курсы и единицы"),
    ("translate", "перевод"),
    ("power", "питание"),
    ("shell", "выполнить команду"),
];

/// сервисы перевода: ключ, имя, что нужно
pub const SVCS: &[(&str, &str, &str)] = &[
    ("google", "Google", "без ключа"),
    ("deepl", "DeepL", "нужен ключ API"),
    (
        "libretranslate",
        "LibreTranslate",
        "адрес сервера, ключ — если просит",
    ),
    ("lingva", "Lingva", "прокси Google, адрес сервера"),
    ("yandex", "Яндекс", "ключ API и каталог облака"),
];

/// состояние вкладки (не сохраняется)
#[derive(Default)]
pub struct SetState {
    pub tab: &'static str,
    /// поле, что сейчас правится (ключ — в field_focus: launcher.…)
    pub edit: Field,
    /// «сбросить счётчики» нажато раз — второй сбросит
    pub clear_armed: bool,
    /// курсы грузятся по кнопке
    pub rates_busy: bool,
    pub rates_err: Option<String>,
    /// когда курсы загружены (из кэша), для подписи
    pub rates_at: Option<u64>,
}

// ── значения в объекте launcher ─────────────────────────────────────────────

pub fn get<'a>(s: &'a crate::config::Settings, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(&s.launcher, |v, k| v.get(k))
}

pub(crate) fn get_bool(s: &crate::config::Settings, path: &str, d: bool) -> bool {
    get(s, path).and_then(Value::as_bool).unwrap_or(d)
}

pub(crate) fn get_i64(s: &crate::config::Settings, path: &str, d: i64) -> i64 {
    get(s, path).and_then(Value::as_i64).unwrap_or(d)
}

pub(crate) fn get_str(s: &crate::config::Settings, path: &str, d: &str) -> String {
    get(s, path)
        .and_then(Value::as_str)
        .unwrap_or(d)
        .to_string()
}

/// записать по пути a.b.c; None — убрать ключ (значение по умолчанию)
pub fn set(s: &mut crate::config::Settings, path: &str, v: Option<Value>) {
    if !s.launcher.is_object() {
        s.launcher = json!({});
    }
    let keys: Vec<&str> = path.split('.').collect();
    let mut cur = &mut s.launcher;
    for k in &keys[..keys.len() - 1] {
        let Some(o) = cur.as_object_mut() else { return };
        let next = o.entry(k.to_string()).or_insert_with(|| json!({}));
        if !next.is_object() {
            *next = json!({});
        }
        cur = next;
    }
    let Some(o) = cur.as_object_mut() else { return };
    let last = keys[keys.len() - 1];
    match v {
        Some(v) => {
            o.insert(last.into(), v);
        }
        None => {
            o.remove(last);
        }
    }
}

pub fn always_expanded(s: &crate::config::Settings) -> bool {
    get_bool(s, "view.always_expanded", false)
}

pub fn toggle_opt(s: &mut crate::config::Settings, sec: &str, key: &str) {
    let path = format!("{sec}.{key}");
    let on = if (sec, key) == ("view", "always_expanded") {
        always_expanded(s)
    } else {
        get_bool(s, &path, true)
    };
    set(s, &path, Some(Value::Bool(!on)));
}

#[cfg(test)]
mod tests {
    use super::{always_expanded, toggle_opt};
    use crate::config::Settings;

    #[test]
    fn always_expanded_survives_reload_and_can_be_switched_off() {
        let mut s = Settings::default();
        assert!(!always_expanded(&s));
        toggle_opt(&mut s, "view", "always_expanded");
        let mut loaded: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(always_expanded(&loaded));
        toggle_opt(&mut loaded, "view", "always_expanded");
        assert!(!always_expanded(&loaded));
    }
}

// ── числа: шаг, пределы, умолчание ──────────────────────────────────────────

fn num_spec(path: &str) -> (i64, i64, i64, i64) {
    // (умолчание, шаг, мин, макс)
    match path {
        "view.width" => (640, 40, 480, 1000),
        "view.rows" => (7, 1, 3, 12),
        "calc.precision" => (10, 1, 3, 15),
        _ => (0, 1, 0, 100),
    }
}

pub fn step_num(s: &mut crate::config::Settings, path: &str, d: i32) {
    let (def, step, lo, hi) = num_spec(path);
    let v = (get_i64(s, path, def) + step * d as i64).clamp(lo, hi);
    set(s, path, Some(json!(v)));
}

fn num_row(ui: &mut Ui, r: R, label: &str, v: String, path: &'static str) {
    let t = ui.t;
    let hov = ui.hover(r);
    ui.cv.pxbox(
        r,
        &BoxStyle::new(
            if hov { t.surface_hi } else { t.surface },
            if hov { t.red } else { t.border },
        )
        .bevel(true),
    );
    ui.text_in(PX, R::new(r.x + 8, r.y, r.w - 90, r.h), label, t.text_dim);
    ui.zone(r, Act::LaunchNum(path, 1), Cur::Pointer);
    let (l, rr) = (
        R::new(r.right() - 82, r.y + 2, 16, r.h - 4),
        R::new(r.right() - 18, r.y + 2, 16, r.h - 4),
    );
    for (b, icon) in [(l, "left"), (rr, "right")] {
        ui.cv.icon(
            icon,
            b.x + 1,
            b.cy() - 7,
            2,
            if ui.hover(b) { t.ember } else { t.red },
        );
    }
    ui.zone(l, Act::LaunchNum(path, -1), Cur::Pointer);
    ui.zone(rr, Act::LaunchNum(path, 1), Cur::Pointer);
    ui.cv.text_center(
        ui.f,
        PX,
        R::new(l.right(), r.y, rr.x - l.right(), r.h),
        &v,
        t.text,
    );
}

// ── выпадающие списки (dropdown.rs зовёт по ключам launcher.…) ───────────────

type Opts = Vec<(String, String)>;

fn tr_list(l: &[(&str, &str)]) -> Opts {
    l.iter()
        .map(|(v, n)| (v.to_string(), crate::i18n::tr(n).to_string()))
        .collect()
}

pub(crate) fn lang_name(code: &str) -> String {
    LANGS
        .iter()
        .find(|l| l.code == code)
        .map(|l| {
            if crate::i18n::translated() {
                capital(l.en)
            } else {
                l.ru.to_string()
            }
        })
        .unwrap_or_else(|| code.to_string())
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// варианты и текущее значение
pub fn drop_spec(st: &State, key: &str) -> Option<(Opts, String)> {
    let s = &st.set;
    let langs = || {
        let mut v: Opts = LANGS
            .iter()
            .map(|l| (l.code.to_string(), lang_name(l.code)))
            .collect();
        v.sort_by(|a, b| a.1.cmp(&b.1));
        v
    };
    Some(match key {
        "launcher.view.style" => (
            tr_list(&[("list", "список"), ("grid", "сетка")]),
            get_str(s, "view.style", "list"),
        ),
        "launcher.view.place" => (
            tr_list(&[
                ("free", "где оставил"),
                ("fifth", "на пятой части сверху"),
                ("center", "по центру экрана"),
            ]),
            get_str(s, "view.place", "free"),
        ),
        "launcher.convert.yen_symbol" => (
            tr_list(&[("JPY", "иена (JPY)"), ("CNY", "юань (CNY)")]),
            get_str(s, "convert.yen_symbol", "JPY"),
        ),
        "launcher.convert.refresh_minutes" => (
            tr_list(&[
                ("15", "раз в 15 минут"),
                ("30", "раз в полчаса"),
                ("60", "раз в час"),
                ("180", "раз в 3 часа"),
                ("720", "раз в 12 часов"),
                ("1440", "раз в сутки"),
                ("0", "никогда (только кэш)"),
            ]),
            get_i64(s, "convert.refresh_minutes", 60).to_string(),
        ),
        "launcher.cur_add" => {
            let have = home_currencies(s);
            let mut v: Opts = currency::CURRENCIES
                .iter()
                .map(|c| c.code)
                .chain(currency::CRYPTO.iter().map(|c| c.0))
                .filter(|c| !have.iter().any(|h| h == c))
                .map(|c| (c.to_string(), format!("{c}  {}", currency::sign(c))))
                .collect();
            v.dedup();
            (v, String::new())
        }
        "launcher.translate.default_target" => {
            (langs(), get_str(s, "translate.default_target", "en"))
        }
        "launcher.translate.fallback_target" => {
            (langs(), get_str(s, "translate.fallback_target", "ru"))
        }
        "launcher.translate.timeout_ms" => (
            tr_list(&[
                ("1000", "1 с"),
                ("2000", "2 с"),
                ("3000", "3 с"),
                ("5000", "5 с"),
                ("8000", "8 с"),
            ]),
            get_i64(s, "translate.timeout_ms", 2000).to_string(),
        ),
        "launcher.calc.decimal" => (
            tr_list(&[
                ("", "по языку системы"),
                (",", "запятая — 2,5"),
                (".", "точка — 2.5"),
            ]),
            get_str(s, "calc.decimal", ""),
        ),
        _ => return None,
    })
}

pub fn drop_pick(s: &mut crate::config::Settings, key: &str, v: &str) {
    let num = || v.parse::<i64>().ok().map(|n| json!(n));
    match key {
        "launcher.view.style" => set(s, "view.style", Some(json!(v))),
        "launcher.view.place" => set(s, "view.place", Some(json!(v))),
        "launcher.convert.yen_symbol" => set(s, "convert.yen_symbol", Some(json!(v))),
        "launcher.convert.refresh_minutes" => set(s, "convert.refresh_minutes", num()),
        "launcher.cur_add" => {
            let mut l = home_currencies(s);
            if !l.iter().any(|c| c == v) {
                l.push(v.to_string());
            }
            set(s, "convert.home_currencies", Some(json!(l)));
        }
        "launcher.translate.default_target" => set(s, "translate.default_target", Some(json!(v))),
        "launcher.translate.fallback_target" => set(s, "translate.fallback_target", Some(json!(v))),
        "launcher.translate.timeout_ms" => set(s, "translate.timeout_ms", num()),
        "launcher.calc.decimal" => set(
            s,
            "calc.decimal",
            if v.is_empty() { None } else { Some(json!(v)) },
        ),
        _ => {}
    }
}

pub(crate) fn home_currencies(s: &crate::config::Settings) -> Vec<String> {
    get(s, "convert.home_currencies")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_else(|| ["RUB", "USD", "EUR"].map(String::from).to_vec())
}

pub(crate) fn backends(s: &crate::config::Settings) -> Vec<String> {
    get(s, "translate.backends")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_else(|| vec!["google".into()])
}

// ── текстовые поля (settings.rs зовёт по ключам launcher.…) ─────────────────

/// поля: ключ фокуса → путь в объекте, скрывать ли (ключи API)
fn field_spec(key: &str) -> Option<(&'static str, bool)> {
    Some(match key {
        "launcher.terminal" => ("launch.terminal", false),
        "launcher.deepl.key" => ("translate.deepl.api_key", true),
        "launcher.libre.url" => ("translate.libretranslate.url", false),
        "launcher.libre.key" => ("translate.libretranslate.api_key", true),
        "launcher.lingva.url" => ("translate.lingva.url", false),
        "launcher.yandex.key" => ("translate.yandex.api_key", true),
        "launcher.yandex.folder" => ("translate.yandex.folder_id", false),
        _ => return None,
    })
}

/// текущее значение поля строкой (терминал — словами через пробел)
fn field_value(s: &crate::config::Settings, key: &str) -> String {
    let Some((path, _)) = field_spec(key) else {
        return String::new();
    };
    match get(s, path) {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        Some(Value::String(v)) => v.clone(),
        _ => String::new(),
    }
}

pub(crate) fn field(ui: &mut Ui, st: &State, r: R, key: &'static str, hint: &str) {
    let Some((_, masked)) = field_spec(key) else {
        return;
    };
    let focused = st.field_focus == Some(key);
    let cur = field_value(&st.set, key);
    let shown = if focused {
        st.lset.edit.clone()
    } else {
        Field::default()
    };
    // не в фокусе: в подсказке — что сейчас (ключ — точками), а нет — что вписать
    let ph = if focused {
        crate::tf!(
            "Enter — сохранить, пусто — убрать",
            "Enter saves, empty removes"
        )
    } else if cur.is_empty() {
        hint.to_string()
    } else if masked {
        "••••••••".to_string()
    } else {
        cur
    };
    ui.field(r, &shown, &ph, focused, masked, Act::SField(key));
}

impl App {
    /// щелчок по полю: правка начинается с нынешнего значения
    pub fn launch_field_focus(&mut self, key: &str) {
        let v = field_value(&self.st.set, key);
        self.st.lset.edit.set(&v);
    }

    /// Enter в поле
    pub fn launch_field_apply(&mut self, key: &str) {
        let Some((path, _)) = field_spec(key) else {
            return;
        };
        let text = self.st.lset.edit.text.trim().to_string();
        let v = if text.is_empty() {
            None
        } else if path == "launch.terminal" {
            Some(json!(text.split_whitespace().collect::<Vec<_>>()))
        } else {
            Some(json!(text))
        };
        set(&mut self.st.set, path, v);
        self.st.lset.edit.wipe();
        self.st.field_focus = None;
        self.settings_changed();
    }

    pub fn launch_set_click(&mut self, a: &Act) {
        match a {
            Act::LaunchTab(t) => {
                self.st.lset.tab = t;
                self.st.lset.clear_armed = false;
                self.st.field_focus = None;
                match *t {
                    "history" => self.launcher_engine(),
                    "rates" => {
                        self.st.lset.rates_at =
                            currency::load_cache().map(|r| r.fetched).filter(|t| *t > 0)
                    }
                    _ => {}
                }
            }
            Act::LaunchOpt(sec, key) => {
                toggle_opt(&mut self.st.set, sec, key);
                self.settings_changed();
            }
            Act::LaunchNum(path, d) => {
                step_num(&mut self.st.set, path, *d);
                self.settings_changed();
            }
            Act::LaunchCurDel(i) => {
                let mut l = home_currencies(&self.st.set);
                if *i < l.len() && l.len() > 1 {
                    l.remove(*i);
                    set(&mut self.st.set, "convert.home_currencies", Some(json!(l)));
                    self.settings_changed();
                }
            }
            Act::LaunchSvcOn(i) => {
                let Some(id) = SVCS.get(*i).map(|s| s.0) else {
                    return;
                };
                let mut l = backends(&self.st.set);
                match l.iter().position(|x| x == id) {
                    // хоть один сервис остаётся
                    Some(p) if l.len() > 1 => {
                        l.remove(p);
                    }
                    Some(_) => {}
                    None => l.push(id.to_string()),
                }
                set(&mut self.st.set, "translate.backends", Some(json!(l)));
                self.settings_changed();
            }
            Act::LaunchSvcMove(i, d) => {
                let Some(id) = SVCS.get(*i).map(|s| s.0) else {
                    return;
                };
                let mut l = backends(&self.st.set);
                if let Some(p) = l.iter().position(|x| x == id) {
                    let q = p as i32 + d;
                    if q >= 0 && (q as usize) < l.len() {
                        l.swap(p, q as usize);
                        set(&mut self.st.set, "translate.backends", Some(json!(l)));
                        self.settings_changed();
                    }
                }
            }
            Act::LaunchDo(what) => match *what {
                "rates" => self.launch_rates_refresh(),
                "clear" => {
                    if self.st.lset.clear_armed {
                        self.st.lset.clear_armed = false;
                        self.launcher_engine();
                        if let Some(e) = self.st.launch.engine_mut() {
                            e.history_mut().clear();
                        }
                    } else {
                        self.st.lset.clear_armed = true;
                    }
                }
                _ => {}
            },
            _ => {}
        }
        self.dirty(&SKind::Settings);
    }

    /// «обновить сейчас»: курсы в фоне, по готовности — в кэш и в лаунчер
    fn launch_rates_refresh(&mut self) {
        if self.st.lset.rates_busy {
            return;
        }
        self.st.lset.rates_busy = true;
        self.st.lset.rates_err = None;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let old = currency::load_cache().unwrap_or_default();
            let r = currency::fetch(&old).map(|r| {
                currency::save_cache(&r);
                r.fetched
            });
            let _ = tx.send(crate::app::Msg::LaunchRates(r));
        });
    }

    pub fn launch_rates_done(&mut self, r: Result<u64, String>) {
        self.st.lset.rates_busy = false;
        match r {
            Ok(t) => {
                self.st.lset.rates_at = Some(t);
                // конвертер прочтёт свежий кэш: поиск — заново при следующем открытии
                self.st.launch.forget_engine();
            }
            Err(e) => self.st.lset.rates_err = Some(e),
        }
        self.dirty(&SKind::Settings);
    }
}

// ── рисование ───────────────────────────────────────────────────────────────

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let n = TABS.len() as i32;
    let gap = 6;
    let bw = (b.w - gap * (n - 1)) / n;
    let cur = if st.lset.tab.is_empty() {
        "general"
    } else {
        st.lset.tab
    };
    for (i, (id, name)) in TABS.iter().enumerate() {
        let r = R::new(b.x + i as i32 * (bw + gap), b.y, bw, 26);
        ui.button(
            r,
            name,
            "",
            if cur == *id {
                Tone::Primary
            } else {
                Tone::Plain
            },
            false,
            true,
            Act::LaunchTab(id),
        );
    }
    let b = R::new(b.x, b.y + 46, b.w, b.h);
    match cur {
        "rates" => rates(ui, st, b),
        "translate" => translate(ui, st, b),
        "calc" => calc(ui, st, b),
        "history" => history(ui, st, b),
        _ => general(ui, st, b),
    }
}

fn general(ui: &mut Ui, st: &State, b: R) {
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "что искать");
    for (i, (id, name)) in PROVIDERS.iter().enumerate() {
        let x = if i % 2 == 0 { lx } else { rx };
        ui.toggle(
            R::new(x, y, half, 26),
            name,
            "",
            get_bool(s, &format!("{id}.enabled"), true),
            Act::LaunchOpt(id, "enabled"),
        );
        if i % 2 == 1 {
            y += 34;
        }
    }
    y += 6;
    y = title(ui, b.x, y, b.w, "окно");
    let v = crate::launcher::view(st);
    num_row(
        ui,
        R::new(lx, y, half, 26),
        "ширина",
        format!("{} px", v.width),
        "view.width",
    );
    num_row(
        ui,
        R::new(rx, y, half, 26),
        "строк без прокрутки",
        v.rows.to_string(),
        "view.rows",
    );
    y += 34;
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "приложения",
        if v.grid { "сетка" } else { "список" },
        Act::Drop("launcher.view.style"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "описания приложений",
        "",
        v.descriptions,
        Act::LaunchOpt("view", "descriptions"),
    );
    y += 34;
    let place = drop_spec(st, "launcher.view.place")
        .and_then(|(o, c)| o.into_iter().find(|x| x.0 == c).map(|x| x.1))
        .unwrap_or_default();
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "где открывать",
        &place,
        Act::Drop("launcher.view.place"),
    );
    ui.toggle(
        R::new(rx, y, half, 26),
        "всегда раскрыт",
        "",
        v.always_expanded,
        Act::LaunchOpt("view", "always_expanded"),
    );
    y += 34;
    ui.toggle(
        R::new(lx, y, half, 26),
        "анимации",
        "",
        v.anim,
        Act::LaunchOpt("view", "animations"),
    );
    y += 36;
    y = title(ui, b.x, y, b.w, "команды");
    ui.toggle(
        R::new(lx, y, half, 26),
        "подтверждать вторым Enter",
        "",
        get_bool(s, "power.confirm", true),
        Act::LaunchOpt("power", "confirm"),
    );
    let term = hikari_launch::base::exec::default_terminal().join(" ");
    ui.text_in(
        PX,
        R::new(rx, y - 2, half, 18),
        "терминал для Ctrl+Enter",
        ui.t.text_dim,
    );
    field(
        ui,
        st,
        R::new(rx, y + 16, half, 26),
        "launcher.terminal",
        &term,
    );
}

fn rates(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(
        ui,
        b.x,
        b.y,
        b.w,
        "мои валюты — «100 долларов» покажет в них",
    );
    let mut x = lx;
    for (i, c) in home_currencies(s).iter().enumerate() {
        let label = format!("{c} {}", currency::sign(c));
        let w = ui.f.width(PX, &label) + 40;
        if x + w > b.right() - 130 {
            x = lx;
            y += 32;
        }
        let r = R::new(x, y, w, 26);
        let hov = ui.hover(r);
        ui.cv.pxbox(
            r,
            &BoxStyle::new(
                if hov { t.surface_hi } else { t.surface },
                if hov { t.red } else { t.border },
            )
            .bevel(true),
        );
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(r.x + 8, r.y, r.w - 26, r.h),
            &label,
            t.text,
        );
        ui.cv.icon(
            "close",
            r.right() - 18,
            r.cy() - 4,
            1,
            if hov { t.ember } else { t.text_faint },
        );
        ui.zone(r, Act::LaunchCurDel(i), Cur::Pointer);
        x += w + 8;
    }
    opt_btn(
        ui,
        R::new(b.right() - 120, y, 120, 26),
        "",
        "добавить",
        Act::Drop("launcher.cur_add"),
    );
    y += 44;
    let yen = drop_spec(st, "launcher.convert.yen_symbol")
        .and_then(|(o, c)| o.into_iter().find(|x| x.0 == c).map(|x| x.1))
        .unwrap_or_default();
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "¥ — это",
        &yen,
        Act::Drop("launcher.convert.yen_symbol"),
    );
    let every = drop_spec(st, "launcher.convert.refresh_minutes")
        .and_then(|(o, c)| o.into_iter().find(|x| x.0 == c).map(|x| x.1))
        .unwrap_or_default();
    opt_btn(
        ui,
        R::new(rx, y, half, 26),
        "обновлять",
        &every,
        Act::Drop("launcher.convert.refresh_minutes"),
    );
    y += 44;
    y = title(ui, b.x, y, b.w, "курсы");
    let l = &st.lset;
    let line = if l.rates_busy {
        crate::tf!("загружаю курсы…", "fetching rates…")
    } else if let Some(e) = &l.rates_err {
        crate::tf!("не загрузились: {}", "failed: {}", e)
    } else if let Some(at) = l.rates_at {
        crate::tf!(
            "последняя загрузка: {}",
            "last fetched: {}",
            currency::local_time(at)
        )
    } else {
        crate::tf!("ещё не загружались", "not fetched yet")
    };
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx, y, b.w - 190, 26),
        &line,
        if l.rates_err.is_some() {
            t.warn
        } else {
            t.text_dim
        },
    );
    ui.button(
        R::new(b.right() - 180, y, 180, 26),
        "обновить сейчас",
        "repeat",
        Tone::Plain,
        false,
        !l.rates_busy,
        Act::LaunchDo("rates"),
    );
}

fn translate(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "языки");
    let dt = lang_name(&get_str(s, "translate.default_target", "en"));
    let ft = lang_name(&get_str(s, "translate.fallback_target", "ru"));
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "кириллицу — на",
        &dt,
        Act::Drop("launcher.translate.default_target"),
    );
    opt_btn(
        ui,
        R::new(rx, y, half, 26),
        "остальное — на",
        &ft,
        Act::Drop("launcher.translate.fallback_target"),
    );
    y += 34;
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx, y, b.w, 18),
        &crate::tf!(
            "если язык не назван: «привет» → {dt}, «hello» → {ft}",
            "when no language is named: «привет» → {dt}, «hello» → {ft}"
        ),
        t.text_faint,
    );
    y += 30;
    let to = drop_spec(st, "launcher.translate.timeout_ms")
        .and_then(|(o, c)| o.into_iter().find(|x| x.0 == c).map(|x| x.1))
        .unwrap_or_default();
    opt_btn(
        ui,
        R::new(lx, y, half, 26),
        "ждать ответа",
        &to,
        Act::Drop("launcher.translate.timeout_ms"),
    );
    y += 44;
    y = title(
        ui,
        b.x,
        y,
        b.w,
        "сервисы — по порядку, следующий отвечает, если прежний не смог",
    );
    let order = backends(s);
    // включённые — в своём порядке, за ними выключенные
    let mut list: Vec<usize> = order
        .iter()
        .filter_map(|id| SVCS.iter().position(|x| x.0 == id))
        .collect();
    let off: Vec<usize> = (0..SVCS.len()).filter(|i| !list.contains(i)).collect();
    list.extend(off);
    for i in list {
        let (id, name, hint) = SVCS[i];
        let on = order.iter().any(|x| x == id);
        let pos = order.iter().position(|x| x == id);
        let label = match pos {
            Some(p) => format!("{}. {name}", p + 1),
            None => name.to_string(),
        };
        ui.toggle(
            R::new(lx, y, half - 60, 40),
            &label,
            hint,
            on,
            Act::LaunchSvcOn(i),
        );
        if let Some(p) = pos {
            if p > 0 {
                ui.ghost(
                    R::new(lx + half - 56, y + 2, 24, 22),
                    "up",
                    Act::LaunchSvcMove(i, -1),
                );
            }
            if p + 1 < order.len() {
                ui.ghost(
                    R::new(lx + half - 28, y + 2, 24, 22),
                    "down",
                    Act::LaunchSvcMove(i, 1),
                );
            }
        }
        // что сервису нужно — справа, у включённого
        let fy = y + 4;
        match id {
            "deepl" if on => field(
                ui,
                st,
                R::new(rx, fy, half, 26),
                "launcher.deepl.key",
                "ключ API (…:fx — бесплатный)",
            ),
            "libretranslate" if on => {
                let w2 = (half - 8) / 2;
                field(
                    ui,
                    st,
                    R::new(rx, fy, w2, 26),
                    "launcher.libre.url",
                    "https://…",
                );
                field(
                    ui,
                    st,
                    R::new(rx + w2 + 8, fy, w2, 26),
                    "launcher.libre.key",
                    "ключ, если нужен",
                );
            }
            "lingva" if on => field(
                ui,
                st,
                R::new(rx, fy, half, 26),
                "launcher.lingva.url",
                "https://lingva.ml",
            ),
            "yandex" if on => {
                let w2 = (half - 8) / 2;
                field(
                    ui,
                    st,
                    R::new(rx, fy, w2, 26),
                    "launcher.yandex.key",
                    "ключ API",
                );
                field(
                    ui,
                    st,
                    R::new(rx + w2 + 8, fy, w2, 26),
                    "launcher.yandex.folder",
                    "каталог (b1g…)",
                );
            }
            _ => {}
        }
        y += 44;
    }
}

fn calc(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let s = &st.set;
    let half = (b.w - 20) / 2;
    let (lx, rx) = (b.x, b.x + half + 20);
    let mut y = title(ui, b.x, b.y, b.w, "калькулятор");
    let prec = get_i64(s, "calc.precision", 10);
    num_row(
        ui,
        R::new(lx, y, half, 26),
        "значащих цифр",
        prec.to_string(),
        "calc.precision",
    );
    let dec = drop_spec(st, "launcher.calc.decimal")
        .and_then(|(o, c)| o.into_iter().find(|x| x.0 == c).map(|x| x.1))
        .unwrap_or_default();
    opt_btn(
        ui,
        R::new(rx, y, half, 26),
        "разделитель",
        &dec,
        Act::Drop("launcher.calc.decimal"),
    );
    y += 40;
    // пример — тем же форматом, что в лаунчере
    let comma = match get_str(s, "calc.decimal", "").as_str() {
        "." => false,
        "," => true,
        _ => hikari_launch::base::number::locale_uses_comma(),
    };
    let pi = hikari_launch::base::number::format_number(
        std::f64::consts::PI * 1000.0,
        prec as usize,
        comma,
        true,
    );
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx, y, b.w, 20),
        &crate::tf!("пример: 1000π = {pi}", "example: 1000π = {pi}"),
        t.text_dim,
    );
    y += 24;
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(lx, y, b.w, 20),
        &crate::tf!(
            "Enter копирует число с точкой — его поймёт любая программа",
            "Enter copies the number with a dot, which any program understands"
        ),
        t.text_faint,
    );
}

fn history(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let mut y = title(ui, b.x, b.y, b.w, "чаще всего запускаешь");
    let Some(e) = st.launch.engine() else {
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(b.x, y, b.w, 20),
            &crate::tf!("загружаю…", "loading…"),
            t.text_faint,
        );
        return;
    };
    let (total, distinct) = e.history().totals();
    let top = e.history().top(10);
    if top.is_empty() {
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(b.x, y, b.w, 20),
            &crate::tf!(
                "пока пусто — история копится с запусками из лаунчера",
                "empty for now: it grows as you launch things"
            ),
            t.text_faint,
        );
        return;
    }
    let max = top[0].1.max(1);
    let name_w = (b.w * 2 / 5).min(280);
    for (i, (key, n)) in top.iter().enumerate() {
        let r = R::new(b.x, y, b.w, 30);
        let item = e.item(key);
        let title = item
            .map(|it| it.title.clone())
            .unwrap_or_else(|| key.trim_end_matches(".desktop").to_string());
        ui.cv.text_in(
            ui.f,
            PX,
            R::new(r.x, r.y, 24, r.h),
            &format!("{}", i + 1),
            t.text_faint,
        );
        let ic = R::new(r.x + 26, r.y + 3, 24, 24);
        match item.map(|it| &it.icon) {
            Some(hikari_launch::Icon::Name(nm)) => {
                if let Some(img) = ui.ic.app(nm, 24) {
                    ui.cv.image(&img, ic.x, ic.y, 1.0);
                }
            }
            Some(hikari_launch::Icon::Path(p)) => {
                if let Some(img) = ui.ic.file(p, 24) {
                    ui.cv.image(&img, ic.x, ic.y, 1.0);
                }
            }
            _ => ui.cv.icon_in("dots", ic, 2, t.text_faint),
        }
        let nx = r.x + 58;
        let title = ui.f.elide(PX, &title, name_w - 8);
        ui.cv
            .text_in(ui.f, PX, R::new(nx, r.y, name_w, r.h), &title, t.text);
        // полоса: доля от самого частого
        let bx = nx + name_w;
        let bw_full = b.right() - bx - 60;
        let bw = (bw_full as i64 * *n as i64 / max as i64) as i32;
        ui.cv.fill(R::new(bx, r.y + 11, bw_full, 8), t.code_bg);
        ui.cv.fill(
            R::new(bx, r.y + 11, bw.max(2), 8),
            if i == 0 { t.red } else { t.text_dim },
        );
        ui.cv.text_right(
            ui.f,
            PX,
            R::new(bx, r.y, b.right() - bx, r.h),
            &n.to_string(),
            t.text,
        );
        y += 32;
    }
    y += 10;
    ui.cv.text_in(
        ui.f,
        PX,
        R::new(b.x, y, b.w - 250, 26),
        &crate::tf!(
            "всего {total} запусков, {distinct} разных",
            "{total} launches of {distinct} things"
        ),
        t.text_dim,
    );
    let armed = st.lset.clear_armed;
    ui.button(
        R::new(b.right() - 240, y, 240, 26),
        if armed {
            "точно? нажми ещё раз"
        } else {
            "сбросить счётчики"
        },
        "trash",
        if armed { Tone::Danger } else { Tone::Plain },
        false,
        true,
        Act::LaunchDo("clear"),
    );
}
