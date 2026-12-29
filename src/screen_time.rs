// Экранное время: нет журнала событий, пишем только почасовые суммы за 31 местный день.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// месяц целиком, даже в 31 день
pub(crate) const DAYS: i32 = 31;
const MAX_APPS: usize = 256;
const MAX_HOUR_MS: u32 = 7_200_000; // повторный местный час при переводе часов
const MAX_FILE: u64 = 6 * 1024 * 1024;
const MAX_STEP: u64 = 3_000;
const SAVE_EVERY: Duration = Duration::from_secs(30);

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct History {
    // Поле из старого формата читаем для совместимости, но согласие из него не берём.
    #[serde(rename = "enabled", skip_serializing)]
    _legacy_enabled: bool,
    days: BTreeMap<i32, BTreeMap<String, [u32; 24]>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Bucket {
    day: i32,
    hour: usize,
}

#[derive(Debug)]
struct Previous {
    id: String,
    instant: Instant,
    wall_ms: i64,
    bucket: Bucket,
}

#[derive(Default)]
pub(crate) struct ScreenTime {
    file: Option<PathBuf>,
    history: History,
    enabled: bool,
    history_unreadable: bool,
    previous: Option<Previous>,
    last_save: Option<Instant>,
    dirty: bool,
    pub(crate) io_error: bool,
    pub(crate) consent_revoke_failed: bool,
    pub(crate) available: bool,
    pub(crate) active_input: bool,
    pub(crate) suspended: bool,
    pub(crate) range_index: usize,
    /// вкладка настроек: открытый день (None — сегодня) и месяц календаря от нынешнего
    pub(crate) day: Option<i32>,
    pub(crate) month: i32,
    pub(crate) clear_pending: bool,
}

impl ScreenTime {
    pub fn load(path: PathBuf) -> Self {
        let mut st = Self::default();
        st.file = Some(path);
        match st.consent_on_disk() {
            Ok(true) => {
                st.enabled = true;
                st.history_unreadable = !st.open_history();
                if !st.history_unreadable {
                    st.prune_now();
                }
            }
            Ok(false) => {}
            Err(_) => st.io_error = true,
        }
        st
    }

    fn consent_path(&self) -> Option<PathBuf> {
        self.file.as_ref().map(|p| p.with_extension("consent"))
    }

    fn consent_on_disk(&self) -> io::Result<bool> {
        let Some(p) = self.consent_path() else {
            return Ok(false);
        };
        match read_regular(&p, CONSENT.len() as u64) {
            Ok(b) if b == CONSENT => Ok(true),
            Ok(_) => Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn open_history(&mut self) -> bool {
        let Some(path) = self.file.as_deref() else {
            return true;
        };
        let read = read_regular(path, MAX_FILE)
            .and_then(|b| serde_json::from_slice::<History>(&b).map_err(io::Error::other));
        match read {
            Ok(history) => self.history = history,
            Err(e) if e.kind() == io::ErrorKind::NotFound => self.history = History::default(),
            Err(_) => {
                self.io_error = true;
                return false;
            }
        }
        self.io_error = false;
        true
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn observe<T>(&self, read: impl FnOnce() -> T) -> Option<T> {
        (self.enabled && !self.history_unreadable).then(read)
    }

    pub(crate) fn wants_input(&self, locked: bool) -> bool {
        self.enabled && !self.history_unreadable && self.available && !self.suspended && !locked
    }

    pub fn has_history(&self) -> bool {
        !self.history.days.is_empty()
            || self
                .file
                .as_deref()
                .is_some_and(|p| std::fs::symlink_metadata(p).is_ok())
    }

    // Не следует продолжать отсчёт через сон, обрыв потока или потерю ввода.
    pub fn stop_segment(&mut self) {
        self.previous = None;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled && (!self.available || self.enabled) {
            return;
        }
        self.stop_segment();
        self.active_input = false;
        self.clear_pending = false;
        let marker = self.consent_path();
        if enabled {
            // До явного действия не загружаем прежние данные и не создаём историю.
            if !self.open_history() {
                return;
            }
            self.io_error = marker
                .as_deref()
                .is_some_and(|p| write_private(p, |f| f.write_all(CONSENT)).is_err());
            if self.io_error {
                self.history = History::default();
                return;
            }
            self.consent_revoke_failed = false;
            self.history_unreadable = false;
            self.enabled = true;
            self.last_save = None;
            self.prune_now();
        } else {
            // Прекратить даже при ошибке диска; в таком случае UI не обещает off после рестарта.
            self.enabled = false;
            self.consent_revoke_failed = marker
                .as_deref()
                .is_some_and(|p| remove_if_present(p).is_err());
            // Один flush записывает только суммы, начисленные до снятия галочки.
            let flushed = !self.dirty || self.save(Instant::now());
            self.io_error = !flushed || self.consent_revoke_failed;
            self.history_unreadable = false;
            self.history = History::default();
            self.dirty = false;
        }
    }

    pub fn clear(&mut self) {
        self.clear_pending = false;
        if self
            .file
            .as_deref()
            .is_some_and(|p| remove_if_present(p).is_err())
        {
            self.io_error = true;
            return;
        }
        self.history = History::default();
        self.history_unreadable = false;
        self.dirty = false;
        self.io_error = self.consent_revoke_failed;
        self.stop_segment();
    }

    fn prune_now(&mut self) {
        if let Some(today) = bucket(wall_now()) {
            self.prune(today.day);
        }
    }

    fn prune(&mut self, today: i32) {
        let n = self.history.days.len();
        // Переезд/перевод часов назад скрывает будущий день, но не удаляет его.
        self.history.days.retain(|&d, _| d >= today - DAYS + 1);
        while self.history.days.len() > DAYS as usize {
            self.history.days.pop_first();
        }
        self.dirty |= self.history.days.len() != n;
        for apps in self.history.days.values_mut() {
            let n = apps.len();
            apps.retain(|id, hours| {
                valid_id(id)
                    && hours.iter().any(|&v| v != 0)
                    && hours.iter().all(|&v| v <= MAX_HOUR_MS)
            });
            while apps.len() > MAX_APPS {
                apps.pop_last();
            }
            self.dirty |= n != apps.len();
        }
    }

    fn save(&mut self, now: Instant) -> bool {
        self.last_save = Some(now);
        let result = if let Some(path) = self.file.as_deref() {
            write_private(path, |f| {
                serde_json::to_writer(f, &self.history).map_err(io::Error::other)
            })
        } else {
            Ok(())
        };
        self.io_error = result.is_err();
        if result.is_ok() {
            self.dirty = false;
        }
        result.is_ok()
    }

    pub fn sample(&mut self, allowed: bool, id: Option<&str>, instant: Instant) -> bool {
        if !self.enabled() || self.history_unreadable {
            return false;
        }
        self.sample_at(allowed, id, instant, wall_now())
    }

    fn sample_at(&mut self, allowed: bool, id: Option<&str>, now: Instant, wall_ms: i64) -> bool {
        self.sample_with(allowed, id, now, wall_ms, bucket)
    }

    fn sample_with(
        &mut self,
        allowed: bool,
        id: Option<&str>,
        now: Instant,
        wall_ms: i64,
        local_bucket: impl Fn(i64) -> Option<Bucket>,
    ) -> bool {
        if !self.enabled() || self.history_unreadable {
            return false;
        }
        let Some(at) = local_bucket(wall_ms) else {
            self.stop_segment();
            return false;
        };
        let old_dirty = self.dirty;
        if self
            .history
            .days
            .keys()
            .next()
            .is_some_and(|&d| d < at.day - DAYS + 1)
            || self.history.days.len() > DAYS as usize
        {
            self.prune(at.day);
        }
        let previous = self.previous.take();
        if let Some(id) = id.filter(|id| valid_id(id)).filter(|_| allowed) {
            let next = Previous {
                id: id.into(),
                instant: now,
                wall_ms,
                bucket: at,
            };
            if let Some(old) = previous.as_ref().filter(|old| old.id == id) {
                let ela = now.saturating_duration_since(old.instant).as_millis() as u64;
                let wall_delta = wall_ms.saturating_sub(old.wall_ms);
                if (1..=MAX_STEP).contains(&ela)
                    && wall_delta > 0
                    && ela.abs_diff(wall_delta as u64) <= 200
                    && local_bucket(old.wall_ms) == Some(old.bucket)
                {
                    // Wall clock выбирает местную ячейку, монотонные часы ограничивают итог.
                    let end = wall_ms.min(old.wall_ms.saturating_add(ela as i64));
                    let mut cursor = old.wall_ms;
                    while cursor < end {
                        let Some(slot) = local_bucket(cursor) else {
                            break;
                        };
                        let stop = end.min((cursor.div_euclid(1000) + 1) * 1000);
                        if slot.day >= at.day - DAYS + 1 && slot.day <= at.day {
                            let apps = self.history.days.entry(slot.day).or_default();
                            if apps.contains_key(id) || apps.len() < MAX_APPS {
                                let v = &mut apps.entry(id.into()).or_default()[slot.hour];
                                let val = v.saturating_add((stop - cursor) as u32).min(MAX_HOUR_MS);
                                self.dirty |= val != *v;
                                *v = val;
                            }
                        }
                        cursor = stop;
                    }
                }
            }
            self.previous = Some(next);
        }
        if self.dirty
            && self
                .last_save
                .is_none_or(|t| now.duration_since(t) >= SAVE_EVERY)
        {
            let _ = self.save(now);
            return true;
        }
        !old_dirty && self.dirty
    }

    pub fn view(&self, days: i32) -> View<'_> {
        self.view_at(
            days,
            if self.enabled() {
                bucket(wall_now()).map_or(0, |b| b.day)
            } else {
                0
            },
        )
    }

    pub(crate) fn today(&self) -> i32 {
        bucket(wall_now()).map_or(0, |b| b.day)
    }

    /// один день по часам
    pub(crate) fn day_view(&self, day: i32) -> View<'_> {
        self.view_at(1, day)
    }

    pub(crate) fn day_total(&self, day: i32) -> u64 {
        if !self.enabled() {
            return 0;
        }
        self.history.days.get(&day).map_or(0, |apps| apps.values().flatten().map(|&v| u64::from(v)).sum())
    }

    fn view_at(&self, days: i32, today: i32) -> View<'_> {
        let days = days.clamp(1, DAYS);
        let mut bars = vec![BTreeMap::new(); if days == 1 { 24 } else { days as usize }];
        let mut apps = BTreeMap::<&str, u64>::new();
        if !self.enabled() {
            return View {
                bars,
                apps: vec![],
                total: 0,
                today,
            };
        }
        for (&day, items) in self.history.days.range(today - days + 1..=today) {
            for (id, hours) in items {
                for (h, &ms) in hours.iter().enumerate().filter(|&(_, &v)| v > 0) {
                    let i = if days == 1 {
                        h
                    } else {
                        (day - (today - days + 1)) as usize
                    };
                    *bars[i].entry(id.as_str()).or_default() += u64::from(ms);
                    *apps.entry(id.as_str()).or_default() += u64::from(ms);
                }
            }
        }
        let total = apps.values().sum();
        let mut apps: Vec<_> = apps.into_iter().collect();
        apps.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        View {
            bars,
            apps,
            total,
            today,
        }
    }

    /// программы за местные часы from..to (номер дня × 24 + час), больше — раньше
    pub(crate) fn between(&self, from: i64, to: i64) -> Vec<(&str, u64)> {
        let mut apps = BTreeMap::<&str, u64>::new();
        if self.enabled() && from < to {
            let days = from.div_euclid(24) as i32..=(to - 1).div_euclid(24) as i32;
            for (&day, items) in self.history.days.range(days) {
                for (id, hours) in items {
                    let own = |h: usize| (from..to).contains(&(i64::from(day) * 24 + h as i64));
                    let ms: u64 = hours.iter().enumerate().filter(|x| own(x.0)).map(|x| u64::from(*x.1)).sum();
                    if ms > 0 {
                        *apps.entry(id.as_str()).or_default() += ms;
                    }
                }
            }
        }
        let mut v: Vec<_> = apps.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        v
    }

    pub(crate) fn today_total(&self) -> u64 {
        if !self.enabled() {
            return 0;
        }
        bucket(wall_now())
            .and_then(|b| self.history.days.get(&b.day))
            .map_or(0, |apps| {
                apps.values().flatten().map(|&v| u64::from(v)).sum()
            })
    }
}

impl Drop for ScreenTime {
    fn drop(&mut self) {
        if self.enabled() && self.dirty {
            let _ = self.save(Instant::now());
        }
    }
}

pub(crate) struct View<'a> {
    pub bars: Vec<BTreeMap<&'a str, u64>>,
    pub apps: Vec<(&'a str, u64)>,
    pub total: u64,
    pub today: i32,
}

const CONSENT: &[u8] = b"enabled-v1\n";

fn read_regular(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    if !f.metadata()?.is_file() {
        return Err(io::Error::other("screen time: not a regular file"));
    }
    let mut raw = Vec::new();
    f.take(max + 1).read_to_end(&mut raw)?;
    if raw.len() as u64 > max {
        return Err(io::Error::other("screen time: file too large"));
    }
    Ok(raw)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn write_private(
    path: &Path,
    write: impl FnOnce(&mut tempfile::NamedTempFile) -> io::Result<()>,
) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("screen time: missing state directory"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    write(&mut tmp)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && !id
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '/' || c == '\\')
}

/// который сейчас местный час (номер дня × 24 + час) с долей
pub(crate) fn hour_now() -> f64 {
    let n = crate::clock::local_now();
    let day = civil_day(n.year, n.mon as i32, n.day as i32);
    f64::from(day) * 24.0 + f64::from(n.hour) + f64::from(n.min) / 60.0 + f64::from(n.sec) / 3600.0
}

fn wall_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|t| i64::try_from(t.as_millis()).ok())
        .unwrap_or_default()
}

fn bucket(wall_ms: i64) -> Option<Bucket> {
    // SAFETY: localtime_r пишет в свой tm; при ошибке не возвращаем корзину.
    #[allow(deprecated)]
    let secs = libc::time_t::try_from(wall_ms.div_euclid(1000)).ok()?;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&secs, &mut tm) }.is_null() {
        return None;
    }
    let hour = usize::try_from(tm.tm_hour).ok().filter(|&h| h < 24)?;
    let year = tm.tm_year.checked_add(1900)?;
    if !(1970..=9999).contains(&year) {
        return None;
    }
    Some(Bucket {
        day: civil_day(year, tm.tm_mon + 1, tm.tm_mday),
        hour,
    })
}

// Номер местного календарного дня, а не округление UTC по 86400.
fn civil_day(y: i32, m: i32, d: i32) -> i32 {
    let y = y - i32::from(m <= 2);
    let era = y.div_euclid(400);
    let year = y.rem_euclid(400);
    let shifted = if m > 2 { m - 3 } else { m + 9 };
    era * 146097 + year * 365 + year / 4 - year / 100 + (153 * shifted + 2) / 5 + d - 1
}

pub(crate) fn month_day(num: i32) -> (i32, i32) {
    let n = num.rem_euclid(146097);
    let y = (n - n / 1460 + n / 36524 - n / 146096) / 365;
    let d = n - (365 * y + y / 4 - y / 100);
    let m = (5 * d + 2) / 153;
    let dom = d - (153 * m + 2) / 5 + 1;
    (if m < 10 { m + 3 } else { m - 9 }, dom)
}

#[cfg(test)]
pub(crate) fn demo() -> ScreenTime {
    let mut t = ScreenTime::default();
    t.available = true;
    t.active_input = true;
    t.enabled = true;
    let now = bucket(wall_now()).unwrap();
    // Отдельный тест должен быть воспроизводим и ночью.
    let today = now.day;
    for offset in 0..DAYS {
        let d = t.history.days.entry(today - offset).or_default();
        for (i, app) in [
            "firefox",
            "org.kde.kate",
            "org.gnome.Nautilus",
            "foot",
            "org.videolan.VLC",
            "discord",
        ]
        .into_iter()
        .enumerate()
        {
            let distribution = d.entry(app.into()).or_default();
            if offset == 13 && i > 0 {
                continue;
            }
            for hour in 8..22 {
                let v = (hour * 7 + i * 19 + offset as usize * 29) % 35;
                if v > i * 4 {
                    let intensity = if offset == 0 {
                        10
                    } else {
                        2 + (offset as usize * 7) % 14
                    };
                    distribution[hour] = (v * 6_000 * intensity / (i + 2)) as u32;
                }
            }
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    const EPOCH: i64 = 1_767_268_800_000;

    fn enabled() -> ScreenTime {
        let mut h = ScreenTime::default();
        h.enabled = true;
        h
    }

    #[test]
    fn only_known_same_app_intervals_are_counted() {
        let mut h = enabled();
        let start = Instant::now();
        for (i, (allowed, app)) in [
            (true, Some("A")),
            (true, Some("A")),
            (true, Some("B")),
            (true, Some("B")),
            (false, Some("B")),
            (true, Some("B")),
            (true, None),
            (true, Some("bad app title")),
            (true, Some("bad app title")),
        ]
        .into_iter()
        .enumerate()
        {
            h.sample_at(
                allowed,
                app,
                start + Duration::from_secs(i as u64),
                EPOCH + 1000 * i as i64,
            );
        }
        let v = h.view_at(1, bucket(EPOCH).unwrap().day);
        assert_eq!(v.apps, [("A", 1000), ("B", 1000)]);
    }

    #[test]
    fn delayed_ticks_suspend_and_wall_jumps_are_not_attributed() {
        let mut h = enabled();
        let start = Instant::now();
        for (ms, wall) in [
            (0, 0),
            (1000, 3_601_000),
            (6500, 3_606_500),
            (7500, 3_607_500),
        ] {
            h.sample_at(
                true,
                Some("App"),
                start + Duration::from_millis(ms),
                EPOCH + wall,
            );
        }
        assert_eq!(
            h.view_at(3, bucket(EPOCH + 3_607_500).unwrap().day).total,
            1000
        );
    }

    #[test]
    fn midnight_bins_roll_and_keep_a_month_of_local_days() {
        let at = bucket(EPOCH).unwrap();
        let mid = (EPOCH..EPOCH + 2 * 86_400_000)
            .step_by(1000)
            .find(|&t| bucket(t).unwrap().day != at.day)
            .unwrap();
        let mut h = enabled();
        let start = Instant::now();
        h.sample_at(true, Some("A"), start, mid - 123);
        h.sample_at(
            true,
            Some("A"),
            start + Duration::from_millis(1000),
            mid + 877,
        );
        assert_eq!(h.view_at(1, at.day).bars[23]["A"], 123);
        assert_eq!(h.view_at(1, at.day + 1).bars[0]["A"], 877);
        h.prune(at.day + DAYS);
        assert_eq!(h.history.days.len(), 1);
        assert_eq!(h.view_at(30, at.day + 30).total, 877);
        assert_eq!(month_day(civil_day(2024, 2, 29)), (2, 29));
    }

    #[test]
    fn daylight_saving_repeated_and_skipped_hours_are_local_buckets() {
        let start = Instant::now();
        for (next_hour, expected) in [(1usize, 2000u64), (3, 1000)] {
            let mut h = enabled();
            let zone = |ms| {
                Some(Bucket {
                    day: 3200,
                    hour: if ms < EPOCH + 1000 { 1 } else { next_hour },
                })
            };
            for i in 0..=2 {
                h.sample_with(
                    true,
                    Some("A"),
                    start + Duration::from_secs(i),
                    EPOCH + 1000 * i as i64,
                    zone,
                );
            }
            let v = h.view_at(1, 3200);
            assert_eq!(v.bars[1]["A"], expected);
            assert!(v.bars[2].is_empty());
            assert_eq!(v.total, 2000);
        }
    }

    #[test]
    fn moving_calendar_back_hides_future_without_losing_saved_totals() {
        let mut h = enabled();
        let start = Instant::now();
        let ordinary = |t: i64| {
            Some(Bucket {
                day: 3500 + (t >= EPOCH) as i32,
                hour: 5,
            })
        };
        h.sample_with(true, Some("A"), start, EPOCH, ordinary);
        h.sample_with(
            true,
            Some("A"),
            start + Duration::from_secs(1),
            EPOCH + 1000,
            ordinary,
        );
        h.sample_with(
            true,
            Some("A"),
            start + Duration::from_secs(2),
            EPOCH - 1000,
            ordinary,
        );
        h.prune(3500);
        assert_eq!(h.view_at(30, 3500).total, 0);
        assert_eq!(h.view_at(30, 3501).total, 1000);
    }

    #[test]
    fn disabled_cold_start_does_not_observe_focus_request_idle_or_create_files() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("history.json");
        let mut h = ScreenTime::load(path);
        h.available = true;
        assert!(!h.enabled() && !h.wants_input(false));
        assert_eq!(
            h.observe::<()>(|| panic!("read focus while disabled")),
            None
        );
        let now = Instant::now();
        assert!(!h.sample(true, Some("Synthetic"), now));
        assert!(
            !h.sample_with(true, Some("Synthetic"), now, EPOCH, |_| panic!(
                "called clock while disabled"
            ))
        );
        drop(h);
        assert!(d.path().read_dir().unwrap().next().is_none());
    }

    #[test]
    fn legacy_consent_is_inert_and_off_preserves_existing_history_bytes() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("history.json");
        let legacy = br#"{"enabled":true,"days":{"100":{"Old":[60000,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]}}}"#;
        std::fs::write(&path, legacy).unwrap();
        let mut h = ScreenTime::load(path.clone());
        h.available = true;
        assert!(!h.enabled() && !h.wants_input(false));
        assert!(h.has_history() && h.history.days.is_empty());
        assert_eq!(h.view(30).total, 0);
        h.sample(true, Some("Synthetic"), Instant::now());
        drop(h);
        assert_eq!(std::fs::read(&path).unwrap(), legacy);
        assert!(!path.with_extension("consent").exists());
    }

    #[test]
    fn explicit_consent_revoke_and_clear_are_separate_and_reenable_does_not_backfill() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("history.json");
        let consent = path.with_extension("consent");
        let mut h = ScreenTime::load(path.clone());
        h.available = true;
        h.set_enabled(true);
        assert!(h.enabled() && h.wants_input(false) && !h.wants_input(true));
        assert!(!path.exists());
        for p in [&consent] {
            assert_eq!(
                std::fs::metadata(p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let now = wall_now() - 5_000;
        let start = Instant::now();
        h.sample_at(true, Some("Synthetic"), start, now);
        h.sample_at(
            true,
            Some("Synthetic"),
            start + Duration::from_secs(1),
            now + 1000,
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(ScreenTime::load(path.clone()).enabled());
        h.set_enabled(false);
        assert!(!h.wants_input(false) && !consent.exists());
        let before = std::fs::read(&path).unwrap();
        h.sample_at(
            true,
            Some("Synthetic"),
            start + Duration::from_secs(2),
            now + 2000,
        );
        let mut h = ScreenTime::load(path.clone());
        assert!(!h.enabled() && h.has_history());
        assert_eq!(h.view(30).total, 0);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        h.available = true;
        h.set_enabled(true);
        h.sample_at(
            true,
            Some("Synthetic"),
            start + Duration::from_secs(3),
            now + 3000,
        );
        assert_eq!(h.view(30).total, 1000);
        h.sample_at(
            true,
            Some("Synthetic"),
            start + Duration::from_secs(4),
            now + 4000,
        );
        assert_eq!(h.view(30).total, 2000);
        h.set_enabled(false);
        h.clear();
        assert!(!path.exists() && !consent.exists());
    }

    #[test]
    fn write_failure_revokes_in_memory_and_surfaces_error() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("history.json");
        let consent = path.with_extension("consent");
        let mut h = ScreenTime::load(path);
        h.available = true;
        h.set_enabled(true);
        assert!(h.enabled());
        std::fs::remove_file(&consent).unwrap();
        std::fs::create_dir(&consent).unwrap(); // unlink-файла теперь не сработает
        h.set_enabled(false);
        assert!(h.consent_revoke_failed && h.io_error);
        assert!(!h.enabled() && !h.wants_input(false));
        assert_eq!(
            h.observe::<()>(|| panic!("read focus after revoking")),
            None
        );
    }
}
