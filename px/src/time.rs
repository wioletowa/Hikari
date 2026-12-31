// Местное время без chrono (libc localtime_r) и русские названия дней и месяцев: шелл, экран входа.

#[derive(Clone, Copy, Debug)]
pub struct Tm {
    pub year: i32,
    pub mon: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    pub wday: u32,
}

/// секунды с 1970-го (метки кеша, возраст данных)
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

static H12: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// общий формат часов для всего шелла (настройки → бар → часы): 12 часов с AM/PM или 24
pub fn set_12h(on: bool) {
    H12.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_12h() -> bool {
    H12.load(std::sync::atomic::Ordering::Relaxed)
}

/// час для показа: 1..12 в 12-часовом формате
pub fn hour(tm: &Tm) -> u32 {
    if is_12h() {
        match tm.hour % 12 {
            0 => 12,
            h => h,
        }
    } else {
        tm.hour
    }
}

/// крупные цифры часов, без AM и PM: 03:02, а в 12-часовом формате 3:02
pub fn digits(tm: &Tm) -> String {
    if is_12h() {
        format!("{}:{:02}", hour(tm), tm.min)
    } else {
        format!("{:02}:{:02}", tm.hour, tm.min)
    }
}

/// «AM» / «PM» в 12-часовом формате, иначе пусто
pub fn ampm(tm: &Tm) -> &'static str {
    match (is_12h(), tm.hour < 12) {
        (false, _) => "",
        (true, true) => "AM",
        (true, false) => "PM",
    }
}

/// время строкой: «15:07» или «3:07 PM»; с секундами — «15:07:09» / «3:07:09 PM»
pub fn hm(tm: &Tm, sec: bool) -> String {
    let s = if sec {
        format!(":{:02}", tm.sec)
    } else {
        String::new()
    };
    if is_12h() {
        format!("{}:{:02}{s} {}", hour(tm), tm.min, ampm(tm))
    } else {
        format!("{:02}:{:02}{s}", tm.hour, tm.min)
    }
}

pub fn local_now() -> Tm {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    local_tm(now)
}
pub fn local_tm(t: i64) -> Tm {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    Tm {
        year: tm.tm_year + 1900,
        mon: tm.tm_mon as u32 + 1,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        min: tm.tm_min as u32,
        sec: tm.tm_sec as u32,
        wday: tm.tm_wday as u32,
    }
}

pub const RU_DAY: [&str; 7] = ["вс", "пн", "вт", "ср", "чт", "пт", "сб"];
pub const RU_DAY_FULL: [&str; 7] = [
    "воскресенье",
    "понедельник",
    "вторник",
    "среда",
    "четверг",
    "пятница",
    "суббота",
];
pub const RU_MON: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];
pub const RU_MON_NOM: [&str; 12] = [
    "январь",
    "февраль",
    "март",
    "апрель",
    "май",
    "июнь",
    "июль",
    "август",
    "сентябрь",
    "октябрь",
    "ноябрь",
    "декабрь",
];
