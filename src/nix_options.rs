// Список настроек для модулей nix: nix/options.json — ключ, тип, значение по умолчанию и пояснение; из
// него же справочник docs/nix-settings.md (вступление — nix/guide.md).
// Собирается из полей Settings (config.rs), чтобы не вести его руками. Поле добавили или поменяли —
// тест падает; обновить: HIKARI_NIX_OPTIONS=write ./check.sh nix_options

use crate::config::Settings;
use serde_json::{json, Map, Value};

/// служебное: шелл ведёт это сам, объявлять нечего
const OWN: &[&str] = &["fxV", "widgetsV", "updLast", "newsSeen", "dndUntil", "wallLastDir", "iconThemePrev", "cutOver",
    "barV", "shotColor", "shotSize", "shotBlur", "shotZoom", "shotRecent", "shotImported",
];

/// Пояснения для людей: там, где в config.rs их нет или они про код. У остальных — оттуда
const NOTES: &[(&str, &str)] = &[
    ("accent", "свой цвет #rrggbb; пусто — из palette"),
    ("palette", "готовый тон оформления"),
    ("tint", "насколько тон окрашивает фон и плитки: 0 — чисто серые, 1 — полностью"),
    ("glass", "непрозрачность панелей: 0.15–1, меньше — прозрачнее"),
    ("animations", "анимации"),
    ("blurShell", "размытие под панелями"),
    ("clockDate", "дата у часов бара"),
    ("clockSeconds", "секунды у часов бара"),
    ("barLeft", "модули бара слева (сверху у бокового), по порядку; имена — ниже"),
    ("barCenter", "модули бара в середине, по порядку"),
    ("barRight", "модули бара справа (снизу у бокового), по порядку"),
    ("barPadL", "от края бара до первого модуля, px"),
    ("barPadR", "от последнего модуля до края бара, px"),
    ("barPos", "край экрана с баром"),
    ("barOutputs", "экраны с баром (DP-2, eDP-1); пусто — все"),
    ("barWidthPc", "длина бара в процентах стороны экрана"),
    ("taskWidth", "ширина кнопки окна в баре, px"),
    ("trayMode", "трей: значками, под стрелкой или закреплённые отдельно"),
    ("cpuStyle", "вид модулей cpu, ram, temp"),
    ("loadShow", "что показывает модуль load: cpu, ram, temp, gpu, disk, fan…"),
    ("loadStyle", "вид модуля load"),
    ("shadeShow", "что показывает кнопка панели shade: net, vol, bat, bt…"),
    ("shadeBatPct", "проценты батареи на кнопке панели"),
    ("shadeVolPct", "проценты громкости на кнопке панели"),
    ("shadeActive", "на кнопке панели показывать режимы, только пока они включены"),
    ("ctlTiles", "плитки шторки: «ключ:ШxВ» или «ключ:ШxВ@столбец,ряд», например wifi:2x1@0,0"),
    ("jobsPct", "вид процента у задач"),
    ("jobsLabel", "подпись модуля задач: проценты, число задач или ничего"),
    ("jobsColor", "цвет модуля задач"),
    ("jobsIdle", "модуль без задач: спрятан или бледный"),
    ("jobsSpeed", "скорость вращения значка задач"),
    ("jobsNotify", "уведомлять, когда задача закончилась"),
    ("jobsPkg", "считать задачами пакетники (pacman, paru, flatpak)"),
    ("jobsBuild", "считать задачами сборки (cargo, make, npm)"),
    ("jobsDl", "считать задачами загрузки браузера"),
    ("jobsFetch", "считать задачами curl, wget, git"),
    ("jobsTimers", "считать задачами таймеры"),
    ("islandLeft", "значки слева от часов в раскрытом островке"),
    ("islandRight", "значки справа от часов в раскрытом островке"),
    ("clipPos", "где открывается буфер обмена"),
    ("clipLimit", "сколько незакреплённых записей хранить"),
    ("clipOpacity", "непрозрачность фона буфера, 0–1"),
    ("clipBlur", "размытие под буфером"),
    ("clipBlurPrivate", "звёздочки вместо текста в приватном режиме"),
    ("cursorSize", "размер курсора, px"),
    ("cutOn", "искать объекты на обоях: часы и погода встают за ними"),
    ("cutTier", "модель поиска объектов: быстрее или точнее"),
    ("cutEdge", "край объекта: больше нуля — шире, меньше — уже"),
    ("cutSoft", "мягкость края объекта, px"),
    ("desk", "значки файлов на рабочем столе"),
    ("deskSize", "размер значков стола: 48, 56, 64 или 96"),
    ("deskLines", "строк в подписи значка, 1–3"),
    ("deskHidden", "показывать скрытые файлы на столе"),
    ("deskThumbs", "миниатюры картинок и видео на столе"),
    ("dnd", "не беспокоить"),
    ("dndMins", "на сколько минут включается «не беспокоить»; 0 — пока не выключат"),
    ("gameDnd", "не беспокоить во время игры"),
    ("gameApps", "свои игры: app-id через запятую, name* — по началу"),
    ("dock", "док"),
    ("dockBorder", "рамка дока"),
    ("dockShadow", "тень дока"),
    ("dockLabels", "названия над значками дока"),
    ("dockLauncher", "кнопка лаунчера в доке"),
    ("dockPins", "закреплённые в доке программы: имена .desktop без расширения"),
    ("dockRunning", "показывать в доке открытые программы"),
    ("dockSize", "размер значков дока, px"),
    ("dockTrash", "корзина в доке"),
    ("dockHide", "прятать док"),
    ("dockSide", "край экрана с доком"),
    ("fxSnow", "настройки снега"),
    ("fxRain", "настройки дождя"),
    ("fxStorm", "настройки грозы"),
    ("fxLeaves", "настройки листопада"),
    ("fxSakura", "настройки сакуры"),
    ("fxFog", "настройки тумана"),
    ("fxLight", "настройки света"),
    ("snowMode", "что идёт на столе"),
    ("snowFps", "кадров в секунду у погоды"),
    ("gpuShowLoad", "загрузка у модуля gpu"),
    ("gpuShowTemp", "температура у модуля gpu"),
    ("night", "ночной свет"),
    ("nightTemp", "теплота ночного света, K"),
    ("nightOnH", "час включения ночного света, 0–23"),
    ("nightOffH", "час выключения ночного света, 0–23"),
    ("nightGeo", "место для заката и рассвета: «широта, долгота»; пусто — по часам"),
    ("notifMode", "вид карточек уведомлений"),
    ("notifTimeout", "сколько секунд висит карточка"),
    ("notifAppTimeout", "уважать время показа, которое просит программа"),
    ("notifCriticalStay", "срочные висят, пока не закроют"),
    ("notifHoverPause", "под курсором карточка не исчезает"),
    ("notifHistory", "сколько уведомлений хранить"),
    ("notifMax", "сколько карточек на экране сразу"),
    ("notifHistoryOnly", "программы без карточек, только в истории: ключ → имя"),
    ("osdKinds", "на что показывать OSD: volume, mic, bright, kbd, layout, caps, num, touchpad"),
    ("osdPos", "где OSD"),
    ("lockAfter", "заблокировать через столько минут; 0 — никогда"),
    ("screenOffAfter", "погасить экран через столько минут; 0 — никогда"),
    ("backupDaily", "копия настроек раз в сутки"),
    ("backupKeep", "сколько суточных копий хранить"),
    ("recordSettings", "запись экрана: формат, качество, кадры, звук, папка"),
    ("shelf", "карман: веер файлов из угла экрана"),
    ("shelfCorner", "угол кармана: br, bl, tr, tl"),
    ("shelfAutoclose", "карман закрывается сам, когда курсор ушёл"),
    ("shelfClipOpen", "открывать карман после записи видео"),
    ("shelfQuality", "качество сжатия видео: low, mid, high"),
    ("shelfFit", "до скольких мегабайт сжимать ролики: 10, 20, 50 или 100"),
    ("shotSave", "куда идёт снимок"),
    ("shotConfirm", "когда снимок готов"),
    ("shotPath", "путь и имя снимка, шаблон strftime"),
    ("shotLoupe", "лупа у курсора"),
    ("shotNotify", "уведомление о снимке"),
    ("shotPointer", "курсор на снимке"),
    ("shotTools", "инструменты на панели скриншота, по порядку"),
    ("shotActs", "кнопки на панели скриншота, по порядку"),
    ("updChannel", "канал обновлений: release, main или local; в сборке из nix не работает"),
    ("updCheck", "проверять обновления: day или off; в сборке из nix не работает"),
    ("updDir", "папка исходников для канала local; в сборке из nix не работает"),
    ("updFast", "быстрая сборка для канала local; в сборке из nix не работает"),
    ("updRestart", "перезапуск после обновления; в сборке из nix не работает"),
    ("updThreads", "потоки сборки при обновлении; в сборке из nix не работает"),
    ("audioNames", "свои имена звуковых устройств: имя PipeWire → подпись"),
    ("audioRoutes", "программа → устройство вывода (имена PipeWire)"),
    ("audioMics", "программа → микрофон (имена PipeWire)"),
    ("audioEq", "эквалайзеры устройств"),
    ("audioEqPresets", "свои пресеты эквалайзера: полосы от 32 Гц до 16 кГц, дБ"),
    ("wallpaper", "путь к обоям; пусто — обои из палитры"),
    ("wallOutputs", "свои обои по экранам: DP-1 → путь"),
    ("wallFade", "как сменяются обои"),
    ("wallFadeTime", "сколько секунд сменяются обои, 0.3–4"),
    ("wallhavenKey", "ключ API Wallhaven; в nix не пиши: /nix/store читают все"),
    ("wallhavenDir", "куда качать обои с Wallhaven; пусто — папка обоев"),
    ("weatherCity", "город для погоды или «широта, долгота»"),
    ("weatherUnits", "градусы: c или f"),
    ("widgets", "виджеты рабочего стола; проще собрать мышью и перенести"),
    ("widgetGrid", "сетка виджетов; проще собрать мышью и перенести"),
    ("launcher", "встроенный лаунчер: наборы настроек по источникам (apps, calc, convert…)"),
    ("fontShell", "шрифт шелла; пусто — Geist"),
    ("fontWidgets", "шрифт виджетов; пусто — как у шелла"),
    ("fontSize", "размер текста, 12–20"),
    ("light", "светлая тема"),
    ("lang", "язык; пусто — как в системе"),
    ("pluginGrants", "разрешения плагинов: папка → список"),
    ("barSep", "вид разделителя sep"),
    ("barSepColor", "цвет разделителя"),
    ("barRadius", "скругление углов плашки, ступеньками по 2 px"),
    ("barHidden", "модули, которые стоят в списках бара, но скрыты"),
    ("barHide", "прятать бар: никогда; виден на пустом столе; всегда спрятан и выезжает у края"),
    ("fanStyle", "вид модуля fan; rpm — значок и обороты"),
    ("gpuStyle", "вид модуля gpu; inherit — как cpuStyle"),
    ("gpuVram", "видеопамять у модуля gpu"),
    ("mediaViz", "эквалайзер у музыки в баре"),
    ("ctlViz", "эквалайзер в окошке музыки"),
    ("dockAnim", "увеличение значков под курсором"),
    ("dockMagnifySize", "до скольких px растёт значок под курсором; не больше dockSize — без увеличения"),
    ("dockRadius", "скругление дока, px, 0–32"),
    ("islandEdge", "у какого края островок"),
    ("islandEvents", "на что раздвигается островок: ws, volume, bright, kbd, mic, track, layout, caps, num, touchpad, power, bt"),
    ("islandTiles", "плитки раскрытого островка; проще собрать мышью и перенести"),
    ("iconStyle", "вид значков программ; orig — как в теме значков"),
    ("notifPos", "где карточки уведомлений"),
    ("notifOffsetX", "отступ карточек от боковой кромки экрана, px"),
    ("themeApps", "какие программы красить в цвета шелла: qt, kitty, ghostty, foot, alacritty, fuzzel, hyprland, niri"),
    ("btConnectOn", "подключать доверенные Bluetooth-устройства при включении адаптера"),
    ("wallPrimary", "с какого экрана брать палитру и вырезку; пусто — сам"),
    ("fxOutputs", "свои погода и эффекты по экранам: DP-1 → набор"),
    ("gameDesktops", "игры, выбранные из списка программ: имена .desktop без расширения"),
    ("accent2", "второй цвет #rrggbb; пусто — напротив основного"),
    ("widgetsShown", "показывать виджеты на столе"),
    ("widgetContrast", "виджеты без подложки подбирают цвет под обои"),
];

/// варианты: зависят не от машины, поэтому перечисляются
fn values(st: &crate::app::State, key: &str, field: &str) -> Vec<String> {
    let own = |l: &[(&str, &str)]| l.iter().map(|x| x.0.to_string()).collect();
    match key {
        // темы курсора и экраны у каждого свои
        "cursorTheme" | "wallPrimary" => vec![],
        "palette" => crate::theme::PRESETS.iter().map(|p| p.id.to_string()).collect(),
        "loadStyle" => own(crate::loadmod::STYLES),
        "notifPos" => crate::notif::POSITIONS.map(String::from).to_vec(),
        "notifMode" => crate::notif::Mode::ALL.iter().map(|m| m.id().to_string()).collect(),
        "ctlViz" => own(crate::widgets::STYLES).into_iter().chain(["off".to_string()]).collect(),
        _ => crate::dropdown::spec(st, field).map_or(vec![], |s| s.0.into_iter().map(|o| o.0).collect()),
    }
}

/// без ссылок на файлы и номера задач: «(peek.rs)», «(#8)»
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((a, b)) = rest.split_once('(') {
        let Some((inner, tail)) = b.split_once(')') else { break };
        out.push_str(a);
        if inner.contains(".rs") || inner.contains("::") || inner.starts_with('#') {
            out.truncate(out.trim_end().len());
        } else {
            out.push_str(&format!("({inner})"));
        }
        rest = tail;
    }
    out + rest
}

fn camel(s: &str) -> String {
    let mut up = false;
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '_' => up = true,
            c if up => {
                out.extend(c.to_uppercase());
                up = false;
            }
            c => out.push(c),
        }
    }
    out
}

/// тип поля → имя типа в nix/settings.nix
fn kind(ty: &str) -> &'static str {
    match ty {
        "bool" | "Option<bool>" => "bool",
        "String" => "str",
        "f32" => "number",
        "i32" => "int",
        "u8" | "u16" | "u32" | "u64" => "unsigned",
        "Vec<String>" => "strings",
        "std::collections::BTreeMap<String, String>" => "stringMap",
        "std::collections::BTreeMap<String, bool>" => "boolMap",
        t if t.starts_with("std::collections::BTreeMap<") => "attrs",
        t if t.starts_with("Vec<") => "list",
        _ => "any",
    }
}

/// f32 в JSON длиннее, чем задумано: 0.35, а не 0.3499999940395355
fn short(v: &Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() => json!(format!("{}", n.as_f64().unwrap() as f32).parse::<f64>().unwrap()),
        Value::Array(a) => a.iter().map(short).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), short(v))).collect::<Map<_, _>>().into(),
        v => v.clone(),
    }
}

fn options() -> Map<String, Value> {
    let src = include_str!("config.rs");
    let body = src.split_once("pub struct Settings {\n").unwrap().1.split_once("\n}\n").unwrap().0;
    let Value::Object(def) = serde_json::to_value(Settings::default()).unwrap() else { unreachable!() };
    let st = crate::app::State::new(Settings::default(), Default::default());
    let mut out = Map::new();
    let (mut doc, mut skip) = (String::new(), false);
    for line in body.lines().map(str::trim) {
        if let Some(d) = line.strip_prefix("///") {
            doc = format!("{doc} {}", d.trim()).trim().to_string();
        } else if line.starts_with("#[serde(skip_serializing)]") || line.starts_with("#[serde(flatten)]") {
            skip = true;
        } else if let Some((name, ty)) = line.strip_prefix("pub ").and_then(|l| l.split_once(": ")) {
            let key = camel(name);
            if !std::mem::take(&mut skip) && !OWN.contains(&key.as_str()) {
                let ty = ty.split(" //").next().unwrap().trim_end_matches(',');
                let default = short(def.get(&key).unwrap_or(&Value::Null));
                let mut o = json!({"type": kind(ty), "default": default, "description": plain(&doc)});
                let list = if kind(ty) == "str" { values(&st, &key, name) } else { vec![] };
                if !list.is_empty() {
                    o["values"] = json!(list);
                }
                out.insert(key, o);
            }
            doc.clear();
        } else if line.is_empty() || line.starts_with("//") {
            doc.clear();
        }
    }
    // погоды и прочее, что лежит в Settings вложенной структурой: по значению
    for (key, v) in def.iter().filter(|(k, _)| !OWN.contains(&k.as_str())) {
        if !out.contains_key(key) {
            let ty = match v {
                Value::Bool(_) => "bool",
                Value::Number(_) => "number",
                Value::String(_) => "str",
                Value::Object(_) => "attrs",
                _ => "any",
            };
            let mut o = json!({"type": ty, "default": short(v), "description": ""});
            let field: String = key.chars().flat_map(|c| if c.is_uppercase() { vec!['_', c.to_ascii_lowercase()] } else { vec![c] }).collect();
            let list = if ty == "str" { values(&st, key, &field) } else { vec![] };
            if !list.is_empty() {
                o["values"] = json!(list);
            }
            out.insert(key.clone(), o);
        }
    }
    for (key, note) in NOTES {
        out.get_mut(*key).unwrap_or_else(|| panic!("{key}: такой настройки нет"))["description"] = json!(note);
    }
    out
}

/// разделы справочника: начало ключа → заголовок; первый подошедший
const GROUPS: &[(&str, &[&str])] = &[
    ("Бар", &["bar", "ws", "task", "tray", "clock", "cpu", "gpu", "temp", "fan", "load", "bat", "media"]),
    ("Шторка и кнопка панели", &["ctl", "shade", "caffeine"]),
    ("Задачи", &["jobs"]),
    ("Островок", &["island"]),
    ("Док", &["dock"]),
    ("Обои", &["wall", "cut"]),
    ("Погода и эффекты", &["fx", "snow", "weather"]),
    ("Рабочий стол и виджеты", &["desk", "widget"]),
    ("Уведомления и OSD", &["notif", "dnd", "castDnd", "osd", "game"]),
    ("Звук", &["audio", "smart"]),
    ("Буфер, скриншоты, запись, карман", &["clip", "shot", "record", "shelf"]),
    ("Лаунчер и плагины", &["launcher", "plugin"]),
    ("Ночной свет, экран, система", &["night", "lock", "screen", "backup", "upd", "agent", "bt", "pip", "cursor", "lang"]),
    ("Вид", &[""]),
];

fn guide(all: &Map<String, Value>) -> String {
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    let mut left: Vec<&String> = all.keys().collect();
    let mut text = include_str!("../nix/guide.md").to_string();
    for (title, starts) in GROUPS {
        let (mine, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|k| starts.iter().any(|s| k.starts_with(s)));
        left = rest;
        text += &format!("\n### {title}\n\n| ключ | что делает | по умолчанию |\n| --- | --- | --- |\n");
        for k in mine {
            let o = &all[k];
            let mut what = cell(o["description"].as_str().unwrap());
            if let Some(v) = o["values"].as_array() {
                let v: Vec<String> = v.iter().map(|v| format!("`{v}`")).collect();
                what += &format!("<br>{}", v.join(" "));
            }
            let d = o["default"].to_string();
            let d = match o["type"].as_str().unwrap() {
                _ if d == "null" => "—".into(),
                _ if d.chars().count() > 60 => match &o["default"] {
                    Value::Array(_) => "список".to_string(),
                    _ => "набор".to_string(),
                },
                _ => format!("`{d}`"),
            };
            text += &format!("| `{k}` | {what} | {d} |\n");
        }
    }
    text + "\n### Модули бара\n\nДля `barLeft`, `barCenter`, `barRight`.\n\n| имя | что это |\n| --- | --- |\n"
        + &crate::config::ALL_MODULES.iter().map(|(k, n)| format!("| `{k}` | {n} |\n")).collect::<String>()
        + "\n### Плитки шторки\n\nДля `ctlTiles`.\n\n"
        + &crate::ctlpanel::KINDS.iter().map(|k| format!("`{}`", k.key)).collect::<Vec<_>>().join(" ")
        + "\n"
}

/// записанное совпадает с собранным; HIKARI_NIX_OPTIONS=write — записать заново
fn fresh(path: &str, now: &str) {
    let path = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var("HIKARI_NIX_OPTIONS").is_ok_and(|v| v == "write") {
        std::fs::write(&path, now).unwrap();
    }
    assert!(std::fs::read_to_string(&path).unwrap_or_default() == now, "{path} устарел: HIKARI_NIX_OPTIONS=write ./check.sh nix_options");
}

#[test]
fn nix_options_match_settings() {
    let mut now = options();
    now.sort_keys();
    for (k, o) in &now {
        assert!(!o["description"].as_str().unwrap().is_empty(), "{k}: нет пояснения — добавь в config.rs или NOTES");
    }
    fresh("nix/options.json", &(serde_json::to_string_pretty(&now).unwrap() + "\n"));
    fresh("docs/nix-settings.md", &guide(&now));
}

/// каждое значение по умолчанию подходит под свой тип, а шелл его понимает
#[test]
fn nix_defaults_have_their_types() {
    let all = options();
    assert!(all.len() > 200 && all.contains_key("barLeft") && all.contains_key("glass"), "{}", all.len());
    for (k, o) in &all {
        let d = &o["default"];
        let ok = match o["type"].as_str().unwrap() {
            "bool" => d.is_boolean() || d.is_null(),
            "str" => d.is_string(),
            "number" => d.is_number(),
            "int" => d.is_i64(),
            "unsigned" => d.is_u64(),
            "strings" | "list" => d.is_array(),
            "stringMap" | "boolMap" | "attrs" => d.is_object(),
            _ => true,
        };
        assert!(ok, "{k}: {o}");
    }
}
