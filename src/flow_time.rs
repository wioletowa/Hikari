//! Местное время и солнце для автоматизации. Пропущенные минуты (сон, выключенный шелл)
//! не догоняются: событие «в 9:00» срабатывает, только если шелл видел саму эту минуту.
use crate::app::State;
use std::time::{SystemTime, UNIX_EPOCH};

const SUN_HORIZON: f64 = -0.83;

/// Местная минута: день недели (0 — понедельник), минута от полуночи и номер дня.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Clock {
    pub dow: u8,
    pub minute: u16,
    pub day: u64,
    pub unix: i64,
}

pub(crate) fn now() -> Option<Clock> {
    let unix = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    at(unix)
}

pub(crate) fn at(unix: i64) -> Option<Clock> {
    let secs = libc::time_t::try_from(unix).ok()?;
    // SAFETY: localtime_r пишет только в свой tm; при ошибке время неизвестно.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return None;
    }
    if !(0..24).contains(&tm.tm_hour) || !(0..60).contains(&tm.tm_min) || !(0..7).contains(&tm.tm_wday) {
        return None;
    }
    let year = u64::try_from(tm.tm_year.checked_add(1900)?).ok()?;
    Some(Clock {
        // libc: воскресенье — 0
        dow: ((tm.tm_wday + 6) % 7) as u8,
        minute: (tm.tm_hour * 60 + tm.tm_min) as u16,
        day: year * 366 + u64::try_from(tm.tm_yday).ok()?,
        unix,
    })
}

impl Clock {
    /// Номер минуты события «в ЧЧ:ММ по дням»: не 0 только в саму эту минуту.
    pub(crate) fn token(&self, at: u16, days: u8) -> u64 {
        if self.minute == at && days & (1 << self.dow) != 0 {
            self.day * 1440 + u64::from(at) + 1
        } else {
            0
        }
    }
}

pub(crate) fn location(st: &State) -> Option<(f64, f64)> {
    if st.config_test.is_some() {
        return None;
    }
    crate::atmo::place(st).filter(|(lat, lon)| (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon))
}

/// Солнце пересекает горизонт в минуту `unix + shift` (rise — восход, иначе закат):
/// номер этой минуты, иначе 0.
fn crossing(unix: i64, rise: bool, shift: i64, elevation: impl Fn(i64) -> f64) -> u64 {
    let minute = unix.div_euclid(60);
    let Some(at) = minute.checked_add(shift).and_then(|m| m.checked_mul(60)) else {
        return 0;
    };
    let (a, b) = (elevation(at - 1), elevation(at + 59));
    if !a.is_finite() || !b.is_finite() {
        return 0;
    }
    let hit = if rise {
        a <= SUN_HORIZON && b > SUN_HORIZON
    } else {
        a > SUN_HORIZON && b <= SUN_HORIZON
    };
    if hit {
        u64::try_from(minute).map_or(0, |m| m + 1)
    } else {
        0
    }
}

/// Событие «закат за N минут» (rise = false) или «рассвет через N минут»; None — место неизвестно.
pub(crate) fn sun_token(st: &State, clock: &Clock, rise: bool, minutes: u16) -> Option<u64> {
    let (lat, lon) = location(st)?;
    // за N минут до заката — смотрим, садится ли солнце через N минут; после рассвета — N минут назад
    let shift = if rise { -i64::from(minutes) } else { i64::from(minutes) };
    Some(crossing(clock.unix, rise, shift, |sec| crate::atmo::sun_elev(lat, lon, sec as f64)))
}

/// Темно ли сейчас (солнце ниже горизонта); None — место неизвестно.
pub(crate) fn dark(st: &State) -> Option<bool> {
    let (lat, lon) = location(st)?;
    let unix = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
    let e = crate::atmo::sun_elev(lat, lon, unix);
    e.is_finite().then_some(e <= SUN_HORIZON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_only_in_target_minute_and_day() {
        let c = Clock { dow: 2, minute: 540, day: 10, unix: 0 };
        assert_ne!(c.token(540, 1 << 2), 0);
        assert_eq!(c.token(540, 1 << 3), 0);
        assert_eq!(c.token(541, 1 << 2), 0);
        let next = Clock { day: 11, ..c };
        assert_ne!(c.token(540, 0x7f), next.token(540, 0x7f));
    }

    #[test]
    fn sun_crossing_direction_and_shift() {
        // солнце поднимается на 1° в минуту, горизонт пересекает в минуту 100
        let elev = |sec: i64| (sec as f64 / 60.0) - 100.0 + SUN_HORIZON - 0.5;
        assert_ne!(crossing(100 * 60, true, 0, elev), 0);
        assert_eq!(crossing(100 * 60, false, 0, elev), 0);
        assert_eq!(crossing(99 * 60, true, 0, elev), 0);
        // «через 30 минут после рассвета»: минута 130 смотрит на минуту 100
        assert_ne!(crossing(130 * 60, true, -30, elev), 0);
        // «за 30 минут до заката» при опускающемся солнце
        let set = |sec: i64| -elev(sec) + 2.0 * SUN_HORIZON;
        assert_ne!(crossing(70 * 60, false, 30, set), 0);
        assert_eq!(crossing(70 * 60, true, 30, set), 0);
    }
}
