// Настройки лаунчера: значения, списки, поля и действия. Рисует вкладку launchnew.rs.
// Всё пишется в объект `launcher` настроек (секции как в config.toml dart: view, power, launch,
// convert, translate, calc); лаунчер пересобирает поиск при следующем открытии, если объект сменился.
// i18n: inline pairs

use crate::app::{App, SKind, State};
use crate::gfx::R;
use crate::ui::{Act, Field, Ui};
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
        get_bool(s, &path, (sec, key) != ("translate", "auto"))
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
