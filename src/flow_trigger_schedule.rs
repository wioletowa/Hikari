//! Календарные события Flow. Пропущенные минуты не догоняются после сна или старта.
use crate::app::State;
use crate::flow_when::{Event, Observation};
use std::time::{SystemTime, UNIX_EPOCH};

const SUN_HORIZON: f64 = -0.83;
const MAX_OFFSET: i64 = 180;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sun {
    Rise,
    Set,
}

fn digit(b: u8) -> Option<u16> {
    b.is_ascii_digit().then(|| u16::from(b - b'0'))
}

fn parse_schedule(s: &str) -> Option<(u8, u16)> {
    let (time, weekdays) = s.split_once(' ')?;
    let [h1, h2, b':', m1, m2] = *time.as_bytes() else {
        return None;
    };
    let hour = digit(h1)? * 10 + digit(h2)?;
    let min = digit(m1)? * 10 + digit(m2)?;
    if hour >= 24 || min >= 60 || weekdays.is_empty() || weekdays.len() > 7 {
        return None;
    }
    let mut mask = 0u8;
    for day in weekdays.bytes() {
        if !(b'1'..=b'7').contains(&day) {
            return None;
        }
        let bit = 1u8 << (day - b'1');
        if mask & bit != 0 {
            return None;
        }
        mask |= bit;
    }
    Some((mask, hour * 60 + min))
}

pub(crate) fn valid_schedule(s: &str) -> bool {
    parse_schedule(s).is_some()
}

fn civil_token(mask: u8, target: u16, year: i32, day: i32, dow: i32, hm: i32) -> Option<u64> {
    if mask == 0
        || mask & !0x7f != 0
        || target >= 1440
        || !(1970..=9999).contains(&year)
        || !(0..366).contains(&day)
        || !(0..7).contains(&dow)
        || !(0..1440).contains(&hm)
    {
        return None;
    }
    // libc: воскресенье — 0. Пользовательская маска: понедельник — младший бит.
    let bit = 1u8 << ((dow + 6) % 7);
    if mask & bit == 0 || hm != i32::from(target) {
        return Some(0);
    }
    // Обе копии локальной минуты в осенний перевод часов имеют один номер.
    Some(((year as u64 * 366 + day as u64) * 1440) + u64::from(target))
}

fn weekday_token(unix: i64, mask: u8, target: u16) -> Option<u64> {
    #[allow(deprecated)]
    let secs = libc::time_t::try_from(unix).ok()?;
    // SAFETY: localtime_r пишет в свой tm; при ошибке событие неизвестно.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return None;
    }
    if !(0..24).contains(&tm.tm_hour) || !(0..60).contains(&tm.tm_min) {
        return None;
    }
    civil_token(
        mask,
        target,
        tm.tm_year.checked_add(1900)?,
        tm.tm_yday,
        tm.tm_wday,
        tm.tm_hour * 60 + tm.tm_min,
    )
}

fn crossing_token(unix: i64, sun: Sun, offset: i64, elevation: impl Fn(i64) -> f64) -> Option<u64> {
    if !(-MAX_OFFSET..=MAX_OFFSET).contains(&offset) {
        return None;
    }
    let minute = unix.div_euclid(60);
    let at = minute.checked_sub(offset)?.checked_mul(60)?;
    // [начало, конец) текущей минуты со сдвигом к реальному восходу/закату.
    let a = elevation(at.checked_sub(1)?);
    let b = elevation(at.checked_add(59)?);
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let rising = a <= SUN_HORIZON && b > SUN_HORIZON;
    let setting = a > SUN_HORIZON && b <= SUN_HORIZON;
    if (sun == Sun::Rise && rising) || (sun == Sun::Set && setting) {
        u64::try_from(minute).ok()?.checked_add(1)
    } else {
        Some(0)
    }
}

fn solar_token(unix: i64, (lat, lon): (f64, f64), sun: Sun, offset: i64) -> Option<u64> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    crossing_token(unix, sun, offset, |sec| {
        crate::atmo::sun_elev(lat, lon, sec as f64)
    })
}

pub(crate) fn solar_location_key(st: &State) -> Option<(u64, u64)> {
    if st.config_test.is_some() {
        return None;
    }
    let (lat, lon) = crate::atmo::place(st)?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    // Нормализуем ±0, чтобы одна и та же точка не меняла baseline.
    let bits = |v: f64| if v == 0.0 { 0 } else { v.to_bits() };
    Some((bits(lat), bits(lon)))
}

fn offset(s: &str) -> Option<i64> {
    if s.is_empty() || s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i64 = s.parse().ok()?;
    (n <= MAX_OFFSET).then_some(n)
}

pub(crate) fn observe(st: &State, e: &Event) -> Option<Observation> {
    let unix = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let token = match e {
        Event::Schedule(s) => {
            let (mask, target) = parse_schedule(s)?;
            weekday_token(unix, mask, target)?
        }
        Event::BeforeSunset(s) | Event::AfterSunrise(s) => {
            let (lat, lon) = solar_location_key(st)?;
            let geo = (f64::from_bits(lat), f64::from_bits(lon));
            let minutes = offset(s)?;
            match e {
                Event::BeforeSunset(_) => solar_token(unix, geo, Sun::Set, -minutes)?,
                _ => solar_token(unix, geo, Sun::Rise, minutes)?,
            }
        }
        _ => return None,
    };
    Some(Observation::Counter(token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays_are_strict_unique_and_monday_first() {
        assert_eq!(parse_schedule("07:05 17"), Some((0b1000001, 425)));
        assert!(valid_schedule("00:00 1234567"));
        assert!(valid_schedule("23:59 753"));
        for bad in [
            "0:00 1",
            "12:7 1",
            "24:00 1",
            "00:60 1",
            "00:00 11",
            "00:00 8",
            "00:00 0",
            "00:00",
            "00:00  1",
            "00:00 1 ",
            "00:00 ３",
            "--:00 1",
        ] {
            assert!(!valid_schedule(bad), "{bad}");
        }
    }

    #[test]
    fn repeated_civil_minute_has_one_token_and_no_catchup() {
        let w = 0b1000000; // воскресенье
        let first = civil_token(w, 150, 2026, 297, 0, 150).unwrap();
        assert_ne!(first, 0);
        // Локальные поля не содержат UTC offset/DST: повтор часа не создаёт второе событие.
        assert_eq!(civil_token(w, 150, 2026, 297, 0, 150), Some(first));
        assert_eq!(civil_token(w, 150, 2026, 297, 0, 149), Some(0));
        assert_eq!(civil_token(w, 150, 2026, 297, 0, 151), Some(0));
        assert_eq!(civil_token(w, 150, 2026, 298, 1, 150), Some(0));
        assert!(civil_token(w, 150, 2026, 304, 0, 150).unwrap() > first);
    }

    #[test]
    fn solar_offset_fires_only_in_shifted_minute_and_correct_direction() {
        let before = |sec| if sec >= 3_600 { -3.0 } else { 3.0 };
        let after = |sec| -before(sec);
        assert_eq!(crossing_token(1_799, Sun::Set, -30, before), Some(0));
        assert_eq!(crossing_token(1_800, Sun::Set, -30, before), Some(31));
        assert_eq!(crossing_token(1_859, Sun::Set, -30, before), Some(31));
        assert_eq!(crossing_token(1_860, Sun::Set, -30, before), Some(0));
        assert_eq!(crossing_token(1_800, Sun::Rise, -30, before), Some(0));
        assert_eq!(crossing_token(5_400, Sun::Rise, 30, after), Some(91));
        assert_eq!(crossing_token(3_600, Sun::Rise, 0, |_| 5.0), Some(0));
        assert_eq!(crossing_token(3_600, Sun::Rise, 181, after), None);
        assert_eq!(crossing_token(3_600, Sun::Rise, 0, |_| f64::NAN), None);
        assert_eq!(solar_token(3_600, (f64::NAN, 1.0), Sun::Set, 0), None);
        assert_eq!(offset("180"), Some(180));
        assert_eq!(offset("181"), None);
        assert_eq!(offset("+1"), None);
    }
}
