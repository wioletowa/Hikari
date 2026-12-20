// Язык hikari-connect — тот же механизм, что в шелле: тексты по-русски, английский по таблице PAIRS,
// португальский и остальные — по английскому (i18n_<код>.rs). Какой язык — решает hikari_px::i18n
// (язык системы).

use std::collections::HashMap;
use std::sync::OnceLock;

pub use crate::locale::{code, pt_br, set, translated};

/// перевод целой надписи (английский по PAIRS, португальский по PT_BR от английского); нет — как есть
pub fn tr(s: &str) -> &str {
    if !translated() {
        return s;
    }
    let english = table().get(s).copied().unwrap_or(s);
    select(s, english)
}

/// пара прямо в коде (клавиши, doctor): русская и английская, остальные языки — по английской
pub fn select<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if !translated() {
        return ru;
    }
    lang_table().and_then(|t| t.get(en).copied()).unwrap_or(en)
}

/// строка с подстановками: русский, английский и португальский шаблоны рядом (литералы: Rust
/// проверяет аргументы при сборке); остальные языки — по английскому шаблону и таблице языка (localize)
#[macro_export]
macro_rules! tf {
    ($ru:literal, $en:literal, $pt:literal $(, $a:expr)* $(,)?) => {
        if $crate::i18n::pt_br() {
            format!($pt $(, $a)*)
        } else if $crate::i18n::translated() {
            $crate::i18n::localize($en, format!($en $(, $a)*))
        } else {
            format!($ru $(, $a)*)
        }
    };
}

fn table() -> &'static HashMap<&'static str, &'static str> {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    T.get_or_init(|| PAIRS.iter().copied().collect())
}

/// таблица текущего языка от английского (португальский и остальные); у русского и английского её нет
fn lang_table() -> Option<&'static HashMap<&'static str, &'static str>> {
    static T: [OnceLock<HashMap<&'static str, &'static str>>; 6] = [const { OnceLock::new() }; 6];
    let (i, rows): (usize, &'static [(&'static str, &'static str)]) = match code() {
        "pt-BR" => (0, PT_BR),
        "es" => (1, ES),
        "de" => (2, DE),
        "fr" => (3, FR),
        "uk" => (4, UK),
        "pl" => (5, PL),
        _ => return None,
    };
    Some(T[i].get_or_init(|| rows.iter().copied().collect()))
}

/// строка tf! на языке без своего шаблона в коде: out собрана по английскому шаблону en, значения
/// переезжают в шаблон языка (crate::locale::refill); нет строки в таблице — остаётся английская
pub fn localize(en: &str, out: String) -> String {
    match lang_table().and_then(|t| t.get(en)) {
        Some(to) => crate::locale::refill(en, &out, to).unwrap_or(out),
        None => out,
    }
}

include!("i18n_pt_br.rs");
include!("i18n_es.rs");
include!("i18n_de.rs");
include!("i18n_fr.rs");
include!("i18n_uk.rs");
include!("i18n_pl.rs");

const PAIRS: &[(&str, &str)] = &[
    (
        "нужна OpenSSL 3 (libssl.so.3): без неё телефон не подключить",
        "OpenSSL 3 (libssl.so.3) is needed: without it the phone cannot connect",
    ),
    ("время на сопряжение вышло", "the time to pair ran out"),
    (
        "часы на устройствах расходятся больше чем на полчаса",
        "the clocks of the devices differ by more than half an hour",
    ),
    ("принять", "accept"),
    ("отклонить", "decline"),
    ("отменено на устройстве", "cancelled on the device"),
    ("нет такого устройства", "no such device"),
    ("устройство не на связи", "the device is offline"),
    ("сопряжения никто не просил", "nobody asked to pair"),
    (
        "файлы, уведомления, буфер обмена и музыка теперь ходят между устройствами",
        "files, notifications, the clipboard and music now go between the devices",
    ),
    ("это не адрес", "not an address"),
    (
        "ни одного устройства: открой KDE Connect на телефоне в той же сети",
        "no devices: open KDE Connect on the phone on the same network",
    ),
    ("открыть", "open"),
    ("показать в папке", "show in folder"),
    (
        "служба не запустилась (hikari-connect run покажет почему)",
        "the service did not start (hikari-connect run shows why)",
    ),
    ("служба не ответила", "the service did not answer"),
    ("неизвестная команда", "unknown command"),
    (
        "служба не запущена: hikari-connect run",
        "the service is not running: hikari-connect run",
    ),
    (
        "никого: открой KDE Connect на телефоне в этой же сети",
        "nobody: open KDE Connect on the phone on this network",
    ),
    ("на связи", "online"),
    ("сопряжён, не на связи", "paired, offline"),
    ("рядом, не сопряжён", "nearby, not paired"),
    (
        "файрвол закрывает порты 1714–1764: телефон не достучится. Открой их:",
        "a firewall closes ports 1714–1764: the phone cannot get through. Open them:",
    ),
    ("на телефоне ничего не играет", "nothing plays on the phone"),
    ("неизвестная кнопка плеера", "unknown player button"),
    ("устройство этого не умеет", "the device cannot do that"),
    ("ответить…", "reply…"),
    ("пора поставить на зарядку", "time to charge it"),
    ("пинг!", "ping!"),
    ("нашёл", "found it"),
    ("неизвестный номер", "unknown number"),
    ("без звука", "mute"),
    (
        "в буфере обмена нет текста",
        "there is no text in the clipboard",
    ),
    (
        "для файлов телефона нужен sshfs",
        "the phone's files need sshfs",
    ),
    ("открыть ссылку", "open the link"),
    ("скопировать", "copy"),
    (
        "нечего отправлять: это не файлы",
        "nothing to send: these are not files",
    ),
    (
        "устройство не принимает файлы",
        "the device does not take files",
    ),
    (
        "нет свободного порта 1739–1764",
        "no free port in 1739–1764",
    ),
    ("на диске не хватает места", "not enough space on the disk"),
    ("пустой текст", "empty text"),
];
