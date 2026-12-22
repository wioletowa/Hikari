//! Что проверяет правило автоматизации: состояния («на это время») и события («в момент»).
//! Здесь — описание, подписи и проверка значений; наблюдения за системой — flow_when_sources.
use serde::{Deserialize, Serialize};

/// Дни недели: младший бит — понедельник.
pub(crate) const EVERY_DAY: u8 = 0x7f;
pub(crate) const WORKDAYS: u8 = 0x1f;
pub(crate) const DAY_NAMES: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];

/// Состояние: в каждый момент верно или нет (или неизвестно — нет данных от датчика).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Cond {
    /// Промежуток «с … по …» в минутах от полуночи; `from > to` — через полночь,
    /// `from == to` — сутки целиком. Дни — день, в который промежуток начинается.
    Time { from: u16, to: u16, days: u8 },
    /// От заката до рассвета.
    Dark,
    /// Открыто окно игры из вкладки «игры».
    Game,
    /// Окно в фокусе закрывает весь экран.
    Fullscreen,
    /// Открыто хоть одно окно программы (id файла .desktop).
    App { app: String },
    Headphones,
    /// Подключён сохранённый профиль Wi-Fi (uuid NetworkManager), name — для подписи.
    Wifi { uuid: String, name: String },
    OnBattery,
    OnPower,
    BatteryBelow { pct: u8 },
    Sharing,
    Idle { min: u16 },
    Music,
}

/// Событие: короткий момент, после которого выполняются действия «один раз».
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Event {
    /// Настоящий вход в сессию (не перезапуск шелла).
    Login,
    Unlocked,
    Woke,
    At { at: u16, days: u8 },
    Sunset { before: u16 },
    Sunrise { after: u16 },
    PowerIn,
    Monitor,
    /// Модуль бара «автоматизация» и `hikari msg flow-run N`.
    Manual,
}

pub(crate) const MAX_SUN_OFFSET: u16 = 180;

pub(crate) fn hm(m: u16) -> String {
    format!("{:02}:{:02}", m / 60 % 24, m % 60)
}

/// «23:00», «23.00», «2300», «9», «9:5» → минуты от полуночи.
pub(crate) fn parse_hm(s: &str) -> Option<u16> {
    let s = s.trim();
    let (h, m) = match s.find([':', '.', ' ']) {
        Some(i) => (&s[..i], &s[i + 1..]),
        None if s.len() > 2 => s.split_at(s.len() - 2),
        None => (s, "0"),
    };
    let num = |t: &str| {
        (!t.is_empty() && t.len() <= 2 && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse::<u16>().ok())
            .flatten()
    };
    let (h, m) = (num(h)?, num(m)?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Верен ли промежуток в минуту `minute` дня недели `dow` (0 — понедельник).
pub(crate) fn in_range(from: u16, to: u16, days: u8, dow: u8, minute: u16) -> bool {
    let today = days & (1 << (dow % 7)) != 0;
    let yesterday = days & (1 << ((dow + 6) % 7)) != 0;
    match from.cmp(&to) {
        std::cmp::Ordering::Equal => today,
        std::cmp::Ordering::Less => today && (from..to).contains(&minute),
        // 23:00–07:00: вечер — сегодняшнего дня, утро — вчерашнего
        std::cmp::Ordering::Greater => (today && minute >= from) || (yesterday && minute < to),
    }
}

impl Cond {
    /// Все варианты для списка «когда / если» (значения по умолчанию).
    pub(crate) fn catalog() -> Vec<Cond> {
        use Cond::*;
        let mut all = vec![Time { from: 23 * 60, to: 7 * 60, days: EVERY_DAY }, Dark];
        if crate::features::NIRI {
            all.extend([Game, Fullscreen]);
        }
        all.extend([
            App { app: String::new() },
            Headphones,
            Wifi { uuid: String::new(), name: String::new() },
            OnBattery,
            OnPower,
            BatteryBelow { pct: 20 },
        ]);
        if crate::features::NIRI || crate::features::UMBRIEL {
            all.push(Sharing);
        }
        all.extend([Idle { min: 10 }, Music]);
        all
    }

    pub(crate) fn key(&self) -> &'static str {
        use Cond::*;
        match self {
            Time { .. } => "time",
            Dark => "dark",
            Game => "game",
            Fullscreen => "fullscreen",
            App { .. } => "app",
            Headphones => "headphones",
            Wifi { .. } => "wifi",
            OnBattery => "battery",
            OnPower => "power",
            BatteryBelow { .. } => "battery_below",
            Sharing => "sharing",
            Idle { .. } => "idle",
            Music => "music",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Cond> {
        Self::catalog().into_iter().find(|c| c.key() == key)
    }

    /// Название в списке выбора.
    pub(crate) fn title(&self) -> &'static str {
        use Cond::*;
        match self {
            Time { .. } => "промежуток времени",
            Dark => "темно (от заката до рассвета)",
            Game => "идёт игра",
            Fullscreen => "окно на весь экран",
            App { .. } => "открыта программа",
            Headphones => "подключены наушники",
            Wifi { .. } => "подключена сеть Wi-Fi",
            OnBattery => "работа от батареи",
            OnPower => "подключено питание",
            BatteryBelow { .. } => "заряд ниже порога",
            Sharing => "идёт показ экрана",
            Idle { .. } => "нет активности",
            Music => "играет музыка",
        }
    }

    /// Чего не хватает, чтобы правило можно было включить.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        use Cond::*;
        match self {
            Time { days, .. } if days & EVERY_DAY == 0 => Some("выбери дни недели"),
            App { app } if app.is_empty() => Some("выбери программу"),
            Wifi { uuid, .. } if uuid.is_empty() => Some("выбери сеть Wi-Fi"),
            _ => None,
        }
    }

    pub(crate) fn sanitize(&mut self) {
        use Cond::*;
        match self {
            Time { from, to, days } => {
                *from %= 1440;
                *to %= 1440;
                *days &= EVERY_DAY;
            }
            BatteryBelow { pct } => *pct = (*pct).clamp(1, 100),
            Idle { min } => *min = (*min).clamp(1, 240),
            App { app } => app.truncate(256),
            Wifi { uuid, name } => {
                uuid.truncate(64);
                name.truncate(128);
            }
            _ => {}
        }
    }
}

impl Event {
    pub(crate) fn catalog() -> Vec<Event> {
        use Event::*;
        vec![
            Login,
            Unlocked,
            Woke,
            At { at: 9 * 60, days: WORKDAYS },
            Sunset { before: 0 },
            Sunrise { after: 0 },
            PowerIn,
            Monitor,
            Manual,
        ]
    }

    pub(crate) fn key(&self) -> &'static str {
        use Event::*;
        match self {
            Login => "login",
            Unlocked => "unlocked",
            Woke => "woke",
            At { .. } => "at",
            Sunset { .. } => "sunset",
            Sunrise { .. } => "sunrise",
            PowerIn => "power_in",
            Monitor => "monitor",
            Manual => "manual",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Event> {
        Self::catalog().into_iter().find(|e| e.key() == key)
    }

    pub(crate) fn title(&self) -> &'static str {
        use Event::*;
        match self {
            Login => "вход в сессию",
            Unlocked => "экран разблокирован",
            Woke => "пробуждение ото сна",
            At { .. } => "в заданное время",
            Sunset { .. } => "закат",
            Sunrise { .. } => "рассвет",
            PowerIn => "питание подключили",
            Monitor => "подключили монитор",
            Manual => "вручную",
        }
    }

    pub(crate) fn problem(&self) -> Option<&'static str> {
        match self {
            Event::At { days, .. } if days & EVERY_DAY == 0 => Some("выбери дни недели"),
            _ => None,
        }
    }

    pub(crate) fn sanitize(&mut self) {
        match self {
            Event::At { at, days } => {
                *at %= 1440;
                *days &= EVERY_DAY;
            }
            Event::Sunset { before: m } | Event::Sunrise { after: m } => {
                *m = (*m).min(MAX_SUN_OFFSET)
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_parsing_accepts_common_forms() {
        assert_eq!(parse_hm("23:00"), Some(1380));
        assert_eq!(parse_hm("7.30"), Some(450));
        assert_eq!(parse_hm("0930"), Some(570));
        assert_eq!(parse_hm("9"), Some(540));
        assert_eq!(parse_hm(" 18:5 "), Some(18 * 60 + 5));
        for bad in ["", "24:00", "12:60", "ab", "1:2:3", "12345", "-1"] {
            assert_eq!(parse_hm(bad), None, "{bad:?}");
        }
        assert_eq!(hm(1380), "23:00");
    }

    #[test]
    fn ranges_cross_midnight_and_follow_start_day() {
        let mon = 0;
        let sat = 5;
        // 23:00–07:00 только в пятницу: суббота 02:00 — ещё внутри, суббота 23:30 — нет
        let fri = 1 << 4;
        assert!(in_range(1380, 420, fri, 4, 1390));
        assert!(in_range(1380, 420, fri, sat, 120));
        assert!(!in_range(1380, 420, fri, sat, 1410));
        assert!(!in_range(1380, 420, fri, 4, 120));
        // обычный промежуток: [с, по)
        assert!(in_range(540, 1080, WORKDAYS, mon, 540));
        assert!(!in_range(540, 1080, WORKDAYS, mon, 1080));
        assert!(!in_range(540, 1080, WORKDAYS, 6, 600));
        // с == по — сутки этого дня
        assert!(in_range(600, 600, 1, mon, 0));
        assert!(!in_range(600, 600, 1, 1, 0));
    }

    #[test]
    fn catalog_keys_roundtrip() {
        for c in Cond::catalog() {
            assert_eq!(Cond::from_key(c.key()), Some(c));
        }
        for e in Event::catalog() {
            assert_eq!(Event::from_key(e.key()), Some(e));
        }
    }
}
