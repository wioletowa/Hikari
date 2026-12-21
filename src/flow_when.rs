//! Одноразовые события Flow. Наблюдения и история живут только в памяти.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Event {
    Login,
    Locked,
    Unlocked,
    Woke,
    Idle(String),
    Active,
    AppOpened(String),
    AppClosed(String),
    AppFocused(String),
    AppBlurred(String),
    FullscreenOn,
    FullscreenOff,
    WorkspaceEnter(String),
    WorkspaceLeave(String),
    MonitorAdded(String),
    MonitorRemoved(String),
    Wallpaper,
    AcOn,
    AcOff,
    ChargeAbove(u8),
    Headset(String),
    Phone(String),
    Wifi(String),
    Vpn(String),
    MediaPlay,
    MediaPause,
    MediaTrack,
    Notification(String),
    Schedule(String),
    BeforeSunset(String),
    AfterSunrise(String),
    Timer(String),
    Manual,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Observation { Bit(bool), Counter(u64), Text(String) }

pub(crate) fn catalog() -> Vec<Event> {
    use Event::*;
    vec![
        Login,
        Locked,
        Unlocked,
        Woke,
        Idle("5".into()),
        Active,
        AppOpened("".into()),
        AppClosed("".into()),
        AppFocused("".into()),
        AppBlurred("".into()),
        FullscreenOn,
        FullscreenOff,
        WorkspaceEnter("".into()),
        WorkspaceLeave("".into()),
        MonitorAdded("*".into()),
        MonitorRemoved("*".into()),
        Wallpaper,
        AcOn,
        AcOff,
        ChargeAbove(80),
        Headset("*".into()),
        Phone("*".into()),
        Wifi("".into()),
        Vpn("".into()),
        MediaPlay,
        MediaPause,
        MediaTrack,
        Notification("".into()),
        Schedule("18:30 12345".into()),
        BeforeSunset("30".into()),
        AfterSunrise("30".into()),
        Timer("5".into()),
        Manual,
    ]
}

impl Event {
    pub(crate) fn title(&self) -> &'static str {
        use Event::*;
        let (ru, en) = match self {
            Login => ("Вход в сессию Hikari", "Hikari session started"),
            Locked => ("Экран заблокирован", "Screen locked"),
            Unlocked => ("Экран разблокирован", "Screen unlocked"),
            Woke => ("Пробуждение ото сна", "Resumed from sleep"),
            Idle(_) => ("Нет активности", "Idle for a while"),
            Active => ("Активность после минуты простоя", "Activity after 1 minute idle"),
            AppOpened(_) => ("Открылось первое окно", "First app window opened"),
            AppClosed(_) => ("Закрылось последнее окно", "Last app window closed"),
            AppFocused(_) => ("Приложение получило фокус", "App gained focus"),
            AppBlurred(_) => ("Приложение потеряло фокус", "App lost focus"),
            FullscreenOn => ("Вход в полноэкранный режим", "Entered fullscreen"),
            FullscreenOff => ("Выход из полноэкранного режима", "Exited fullscreen"),
            WorkspaceEnter(_) => ("Переход на рабочий стол", "Entered workspace"),
            WorkspaceLeave(_) => ("Уход с рабочего стола", "Left workspace"),
            MonitorAdded(_) => ("Подключился монитор", "Monitor connected"),
            MonitorRemoved(_) => ("Отключился монитор", "Monitor disconnected"),
            Wallpaper => ("Сменились обои", "Wallpaper changed"),
            AcOn => ("Питание подключено", "AC plugged in"),
            AcOff => ("Питание отключено", "AC unplugged"),
            ChargeAbove(_) => ("Заряд достиг порога", "Battery reached threshold"),
            Headset(_) => ("Подключились наушники", "Headset connected"),
            Phone(_) => ("Телефон подключился по Bluetooth", "Phone connected over Bluetooth"),
            Wifi(_) => ("Подключился Wi-Fi", "Wi-Fi connected"),
            Vpn(_) => ("Подключился VPN", "VPN connected"),
            MediaPlay => ("Плеер начал играть", "Playback started"),
            MediaPause => ("Плеер приостановлен", "Playback paused"),
            MediaTrack => ("Сменился трек", "Track changed"),
            Notification(_) => ("Пришло уведомление", "Notification received"),
            Schedule(_) => ("Время по дням недели", "Time on weekdays"),
            BeforeSunset(_) => ("До заката", "Before sunset"),
            AfterSunrise(_) => ("После рассвета", "After sunrise"),
            Timer(_) => ("Таймер после включения правила", "Timer after enabling the rule"),
            Manual => ("Запуск вручную", "Run manually"),
        };
        crate::i18n::select(ru, en)
    }

    pub(crate) fn field(&self) -> Option<(&str, &'static str)> {
        use Event::*;
        let (value, ru, en) = match self {
            Idle(s) => (s.as_str(), "Минуты: 1–120", "Minutes: 1–120"),
            AppOpened(s) => (s.as_str(), "ID приложения, например org.mozilla.firefox", "App ID, e.g. org.mozilla.firefox"),
            AppClosed(s) => (s.as_str(), "ID приложения", "App ID"),
            AppFocused(s) => (s.as_str(), "ID приложения", "App ID"),
            AppBlurred(s) => (s.as_str(), "ID приложения", "App ID"),
            WorkspaceEnter(s) => (s.as_str(), "Имя или номер рабочего стола", "Workspace name or number"),
            WorkspaceLeave(s) => (s.as_str(), "Имя или номер рабочего стола", "Workspace name or number"),
            MonitorAdded(s) => (s.as_str(), "Имя выхода, например HDMI-A-1; * — любой", "Output name, e.g. HDMI-A-1; * — any"),
            MonitorRemoved(s) => (s.as_str(), "Имя выхода, например HDMI-A-1; * — любой", "Output name, e.g. HDMI-A-1; * — any"),
            Headset(s) => (s.as_str(), "Путь BlueZ; * — любые", "BlueZ path; * — any"),
            Phone(s) => (s.as_str(), "Путь BlueZ; * — любой", "BlueZ path; * — any"),
            Wifi(s) => (s.as_str(), "UUID профиля Wi-Fi (nmcli con show)", "Wi-Fi profile UUID (nmcli con show)"),
            Vpn(s) => (s.as_str(), "UUID профиля VPN (nmcli con show)", "VPN profile UUID (nmcli con show)"),
            Notification(s) => (s.as_str(), "Имя отправителя, указанное в уведомлении", "Sender name shown in notifications"),
            Schedule(s) => (s.as_str(), "Например 18:30 12345 (1 — пн, 7 — вс)", "E.g. 18:30 12345 (1 Mon, 7 Sun)"),
            BeforeSunset(s) => (s.as_str(), "Минуты до заката: 0–180", "Minutes before sunset: 0–180"),
            AfterSunrise(s) => (s.as_str(), "Минуты после рассвета: 0–180", "Minutes after sunrise: 0–180"),
            Timer(s) => (s.as_str(), "Минуты: 1–1440", "Minutes: 1–1440"),
            _ => return None,
        };
        Some((value, crate::i18n::select(ru, en)))
    }

    pub(crate) fn group(&self) -> u8 {
        use Event::*;
        match self {
            Login | Locked | Unlocked | Woke | Idle(_) | Active => 0,
            AppOpened(_) | AppClosed(_) | AppFocused(_) | AppBlurred(_) | FullscreenOn | FullscreenOff => 1,
            WorkspaceEnter(_) | WorkspaceLeave(_) | MonitorAdded(_) | MonitorRemoved(_) | Wallpaper => 2,
            AcOn | AcOff | ChargeAbove(_) | Headset(_) | Phone(_) | Wifi(_) | Vpn(_) => 3,
            MediaPlay | MediaPause | MediaTrack | Notification(_) => 4,
            Schedule(_) | BeforeSunset(_) | AfterSunrise(_) | Timer(_) | Manual => 5,
        }
    }

    pub(crate) fn set_field(&mut self, value: String) -> bool {
        use Event::*;
        let slot = match self {
            Idle(s) => s,
            AppOpened(s) => s,
            AppClosed(s) => s,
            AppFocused(s) => s,
            AppBlurred(s) => s,
            WorkspaceEnter(s) => s,
            WorkspaceLeave(s) => s,
            MonitorAdded(s) => s,
            MonitorRemoved(s) => s,
            Headset(s) => s,
            Phone(s) => s,
            Wifi(s) => s,
            Vpn(s) => s,
            Notification(s) => s,
            Schedule(s) => s,
            BeforeSunset(s) => s,
            AfterSunrise(s) => s,
            Timer(s) => s,
            _ => return false,
        };
        if *slot == value { return false; }
        *slot = value;
        true
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        use Event::*;
        let ok = match self {
            ChargeAbove(p) => (1..=100).contains(p),
            Idle(s) => bounded_number(s, 1, 120).is_some(),
            Timer(s) => bounded_number(s, 1, 1440).is_some(),
            BeforeSunset(s) | AfterSunrise(s) => bounded_number(s, 0, 180).is_some(),
            Schedule(s) => crate::flow_trigger_schedule::valid_schedule(s),
            Wifi(s) | Vpn(s) => valid_uuid(s),
            Headset(s) | Phone(s) => s == "*" || (s.starts_with("/org/bluez/") &&
                s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_'))),
            _ => self.field().is_none_or(|(v, _)| crate::flow::text_ok(v, 128) && v.trim() == v),
        };
        if ok { Ok(()) } else {
            Err(crate::i18n::select(
                "Заполни корректный параметр события «Когда»",
                "Set a valid parameter for this While/When event",
            ).into())
        }
    }

    fn falling(&self) -> bool {
        matches!(self, Self::Active | Self::AppClosed(_) | Self::AppBlurred(_) | Self::FullscreenOff |
            Self::WorkspaceLeave(_) | Self::MonitorRemoved(_) | Self::AcOff | Self::MediaPause)
    }
}

fn valid_uuid(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, b)| match i {
        8 | 13 | 18 | 23 => b == b'-',
        _ => b.is_ascii_hexdigit(),
    })
}

pub(crate) fn bounded_number(s: &str, low: u64, high: u64) -> Option<u64> {
    if s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()) { return None; }
    s.parse().ok().filter(|n| (low..=high).contains(n))
}

pub(crate) const PULSE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct Edges {
    observations: BTreeMap<u32, Episode>,
    started: bool,
    solar_key: Option<(u64, u64)>,
}

struct Episode {
    rev: u64,
    since: Instant,
    last: Option<Observation>,
    highest_token: u64,
    until: Option<Instant>,
    timed: bool,
    deferred: bool,
}

impl Episode {
    fn new(rev: u64, now: Instant) -> Self {
        Self { rev, since: now, last: None, highest_token: 0, until: None, timed: false, deferred: false }
    }
}

impl Edges {
    pub(crate) fn suppress_start(&mut self) { self.started = true; }

    pub(crate) fn solar_location(&mut self, facts: &[(u32, u64, Event, Option<Observation>)], key: Option<(u64, u64)>) {
        if self.solar_key != key {
            self.solar_key = key;
            for (id, _, event, _) in facts {
                if matches!(event, Event::BeforeSunset(_) | Event::AfterSunrise(_)) {
                    self.observations.remove(id);
                }
            }
        }
    }

    pub(crate) fn remove(&mut self, id: u32) { self.observations.remove(&id); }
    pub(crate) fn advance(
        &mut self,
        facts: &[(u32, u64, Event, Option<Observation>)],
        now: Instant,
        blocked: bool,
        can_defer: bool,
    ) {
        self.observations.retain(|id, _| facts.iter().any(|(i, _, _, _)| id == i));
        let first = !std::mem::replace(&mut self.started, true);
        for (id, rev, event, input) in facts {
            let slot = self.observations.entry(*id).or_insert_with(|| Episode::new(*rev, now));
            if slot.rev != *rev { *slot = Episode::new(*rev, now); }
            if matches!(event, Event::Login) {
                if first && !blocked { slot.until = Some(now + PULSE); }
                if blocked { slot.until = None; }
                continue;
            }
            if let Event::Timer(minutes) = event {
                if blocked { slot.until = None; slot.since = now; continue; }
                if !slot.timed && bounded_number(minutes, 1, 1440)
                    .is_some_and(|m| now.saturating_duration_since(slot.since) >= Duration::from_secs(m * 60))
                {
                    slot.timed = true;
                    slot.until = Some(now + PULSE);
                }
                continue;
            }
            let changed = match (&slot.last, input) {
                (Some(Observation::Bit(a)), Some(Observation::Bit(b))) =>
                    a != b && *b != event.falling(),
                (Some(Observation::Counter(_)), Some(Observation::Counter(b))) =>
                    *b > slot.highest_token,
                (Some(Observation::Text(a)), Some(Observation::Text(b))) =>
                    a != b && !b.is_empty(),
                _ => false,
            };
            if let Some(Observation::Counter(token)) = input {
                slot.highest_token = slot.highest_token.max(*token);
            }
            slot.last = input.clone(); // stale/unavailable samples need a new baseline
            if blocked {
                slot.until = None;
                slot.deferred = can_defer && (slot.deferred
                    || changed && matches!(event, Event::Locked | Event::Woke));
            } else if changed || std::mem::take(&mut slot.deferred) {
                slot.deferred = false;
                slot.until = Some(now + PULSE);
            }
        }
    }

    pub(crate) fn level(&self, id: u32, rev: u64, now: Instant) -> bool {
        self.observations.get(&id).is_some_and(|s|
            s.rev == rev && s.until.is_some_and(|end| now < end))
    }

    pub(crate) fn manual(&mut self, id: u32, rev: u64, now: Instant) {
        let slot = self.observations.entry(id).or_insert_with(|| Episode::new(rev, now));
        if slot.rev != rev { *slot = Episode::new(rev, now); }
        slot.until = Some(now + PULSE);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Action, Flow, Kind, Snapshot, Trigger};

    #[test]
    fn edges_require_a_known_baseline_and_expire_even_after_unknown() {
        let start = Instant::now();
        let event = Event::AppOpened("example.App".into());
        let tick = |run: &mut Edges, offset: u64, rev, value| {
            run.advance(&[(1, rev, event.clone(), value)], start + Duration::from_secs(offset), false, false);
        };
        let mut run = Edges::default();
        tick(&mut run, 0, 1, Some(Observation::Bit(true)));
        assert!(!run.level(1, 1, start));
        tick(&mut run, 1, 1, None);
        tick(&mut run, 2, 1, Some(Observation::Bit(true)));
        assert!(!run.level(1, 1, start + Duration::from_secs(2)));
        tick(&mut run, 3, 1, Some(Observation::Bit(false)));
        tick(&mut run, 4, 1, Some(Observation::Bit(true)));
        assert!(run.level(1, 1, start + Duration::from_secs(4)));
        tick(&mut run, 5, 1, None);
        assert!(run.level(1, 1, start + Duration::from_secs(13)));
        assert!(!run.level(1, 1, start + Duration::from_secs(14)));
        tick(&mut run, 15, 2, Some(Observation::Bit(true)));
        assert!(!run.level(1, 2, start + Duration::from_secs(15)));
    }

    #[test]
    fn real_start_and_deferred_wake_do_not_repeat_or_replay_test() {
        let start = Instant::now();
        let facts = |n| vec![(1, 1, Event::Login, Some(Observation::Counter(1))),
                             (2, 1, Event::Woke, Some(Observation::Counter(n)))];
        let mut run = Edges::default();
        run.advance(&facts(0), start, false, false);
        assert!(run.level(1, 1, start));
        run.advance(&facts(1), start + PULSE, true, true);
        assert!(!run.level(2, 1, start + PULSE));
        run.advance(&facts(1), start + PULSE, false, false);
        assert!(run.level(2, 1, start + PULSE));
        assert!(!run.level(1, 1, start + PULSE));
        run.advance(&facts(2), start + PULSE, true, false);
        run.advance(&facts(2), start + PULSE, false, false);
        assert!(!run.level(2, 1, start + PULSE));
        let mut restart = Edges::default();
        restart.suppress_start();
        restart.advance(&facts(0), start, false, false);
        assert!(!restart.level(1, 1, start));
        restart.advance(&facts(0), start + PULSE, false, false);
        assert!(!restart.level(1, 1, start + PULSE));
    }

    #[test]
    fn manual_and_simulation_have_distinct_state() {
        let mut r = Flow::template(2);
        r.nodes[0].kind = Kind::When(Trigger::Event(Event::Manual));
        let mut raw = Snapshot::default();
        assert!(Flow::simulate(&r, &raw).is_err());
        raw.event = Some(true);
        assert_eq!(Flow::simulate(&r, &raw).unwrap(), vec![Action::NightLight]);
        raw.event = Some(false);
        assert_eq!(Flow::simulate(&r, &raw).unwrap(), vec![]);
        r.nodes[1].kind = Kind::Do(Action::StartSpotify);
        assert!(r.validate().is_err());
        let mut run = Edges::default();
        let now = Instant::now();
        assert!(!run.level(7, 1, now));
        run.manual(7, 1, now);
        assert!(run.level(7, 1, now));
        assert!(!run.level(7, 2, now));
    }

    #[test]
    fn timer_is_one_shot_and_lock_resets_countdown() {
        let mut run = Edges::default();
        let start = Instant::now();
        let f = [(1, 1, Event::Timer("1".into()), None)];
        run.advance(&f, start, false, false);
        let at = |s| start + Duration::from_secs(s);
        run.advance(&f, at(55), true, true);
        run.advance(&f, at(60), false, false);
        assert!(!run.level(1, 1, at(60)));
        run.advance(&f, at(115), false, false);
        assert!(run.level(1, 1, at(115)));
        run.advance(&f, at(175), false, false);
        assert!(!run.level(1, 1, at(175)));
    }

    #[test]
    fn counter_deduplicates_clock_and_rebaselines_location() {
        let mut run = Edges::default();
        let now = Instant::now();
        let f = |n| [(2, 7, Event::BeforeSunset("30".into()), Some(Observation::Counter(n)))];
        run.solar_location(&f(0), Some((1, 2)));
        run.advance(&f(0), now, false, false);
        run.advance(&f(7), now, false, false);
        assert!(run.level(2, 7, now));
        run.advance(&f(0), now + PULSE, false, false);
        run.advance(&f(7), now + PULSE, false, false);
        assert!(!run.level(2, 7, now + PULSE));
        run.solar_location(&f(8), Some((2, 2)));
        run.advance(&f(8), now + PULSE, false, false);
        assert!(!run.level(2, 7, now + PULSE));
    }
}
