// Погода: данные для виджетов, бара, панели управления, замка и эффектов обоев; вид — weather_ui.rs. Open-Meteo, без ключа: город из настроек → координаты
// (geocoding-api.open-meteo.com; «широта, долгота» — сразу), потом прогноз (api.open-meteo.com)
// через curl. Уходят только город (или координаты) и единицы. Спрашивается раз в 20 минут (после
// ошибки — через 5), пока город задан; ответ — в ~/.cache/hikari/weather.json: после перезапуска
// шелла сначала он. Нить — на один запрос. Город — в настройках.

use crate::app::{App, Msg, SKind};
use crate::config::Settings;
use serde::{Deserialize, Serialize};

/// как часто спрашивать, с
pub const EVERY: u64 = 20 * 60;
/// после ошибки — раньше
const RETRY: u64 = 5 * 60;

/// час прогноза: t — unix с
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hour {
    pub t: i64,
    pub temp: f32,
    pub code: i32,
    pub day: bool,
}

/// сутки прогноза: day — номер дня от 1.01.1970 по времени места
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub day: i64,
    pub code: i32,
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weather {
    /// город и единицы, для которых ответ (key)
    pub key: String,
    pub place: String,
    pub lat: f64,
    pub lon: f64,
    pub temp: f32,
    pub code: i32,
    pub day: bool,
    /// ощущается как, ветер (м/с или mph), влажность в процентах
    pub feels: f32,
    pub wind: f32,
    pub wet: f32,
    /// сдвиг времени места от UTC, с
    pub shift: i64,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
    /// когда получен ответ, unix с; 0 — ответа ещё не было
    pub at: u64,
    /// последняя ошибка (данные тогда — прежние)
    pub err: String,
}

impl Weather {
    pub fn has(&self) -> bool {
        self.at > 0
    }

    /// ближайшие часы через каждые step, начиная со следующего
    pub fn ahead(&self, now: i64, step: usize) -> impl Iterator<Item = &Hour> {
        self.hours.iter().filter(move |h| h.t > now).step_by(step)
    }

    /// дни, начиная с сегодняшнего у этого места
    pub fn week(&self, now: i64) -> &[Day] {
        let today = (now + self.shift).div_euclid(86_400);
        let skip = self.days.iter().take_while(|d| d.day < today).count();
        &self.days[skip..]
    }
}

/// для чего спрашивать: город и единицы; пустой город — погоды нет
pub fn key(s: &Settings) -> String {
    let c = s.weather_city.trim();
    if c.is_empty() {
        String::new()
    } else {
        format!("{c}\t{}", s.weather_units)
    }
}

fn cache() -> std::path::PathBuf {
    hikari_px::paths::cache_dir().join("hikari/weather.json")
}

/// прошлый ответ с диска (маленький файл: читается при старте)
pub fn cached() -> Weather {
    std::fs::read_to_string(cache())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// градусы без «-0°»
pub fn deg(v: f32) -> String {
    format!("{}°", v.round() as i32)
}

/// есть ответ для нынешних настроек
pub fn ready<'a>(st: &'a crate::app::State) -> Option<&'a Weather> {
    let w = &st.weather;
    (w.has() && w.key == key(&st.set) && !w.key.is_empty()).then_some(w)
}

/// погода словом по коду WMO
pub fn word(code: i32) -> &'static str {
    crate::i18n::tr(match code {
        0 | 1 => "ясно",
        2 => "облачно",
        45 | 48 => "туман",
        51..=57 => "морось",
        61..=67 => "дождь",
        71..=77 | 85 | 86 => "снег",
        80..=82 => "ливень",
        95..=99 => "гроза",
        _ => "пасмурно",
    })
}

/// значок по коду WMO
pub fn icon(code: i32, day: bool) -> &'static str {
    match code {
        0 | 1 => {
            if day {
                "sun"
            } else {
                "moon"
            }
        }
        2 if day => "cloudsun",
        45 | 48 => "fog",
        51..=67 | 80..=82 => "rain",
        71..=77 | 85 | 86 => "snow",
        95..=99 => "storm",
        _ => "cloud",
    }
}

/// запрос к Open-Meteo: https и после переадресаций, 10 с, ответ ≤ 1 МБ
fn get(url: &str, q: &[(&str, String)]) -> Result<serde_json::Value, String> {
    let mut c = crate::proc::curl_get(10, 1 << 20, url, q);
    let o = crate::proc::owned(c.arg("-f"))
        .output()
        .map_err(|_| crate::tf!("нет curl", "no curl"))?;
    if !o.status.success() {
        return Err(crate::tf!(
            "open-meteo.com не ответил",
            "open-meteo.com did not answer"
        ));
    }
    serde_json::from_slice(&o.stdout).map_err(|_| {
        crate::tf!(
            "непонятный ответ open-meteo.com",
            "odd answer from open-meteo.com"
        )
    })
}

/// город → координаты и имя места; «широта, долгота» — как есть
fn locate(city: &str) -> Result<(f64, f64, String), String> {
    if let Some((la, lo)) = crate::night::geo(city) {
        return Ok((la, lo, format!("{la:.2}, {lo:.2}")));
    }
    let find = |lang: &str| {
        get(
            "https://geocoding-api.open-meteo.com/v1/search",
            &[
                ("name", city.to_string()),
                ("count", "1".into()),
                ("language", lang.into()),
                ("format", "json".into()),
            ],
        )
    };
    let mut v = find(if crate::i18n::en() { "en" } else { "ru" })?;
    // имя ищут только на языке запроса: «Берлин» при английском шелле — ещё раз по-русски
    if crate::i18n::en() && v["results"][0].is_null() {
        v = find("ru")?;
    }
    let r = &v["results"][0];
    let (Some(la), Some(lo)) = (r["latitude"].as_f64(), r["longitude"].as_f64()) else {
        return Err(crate::tf!(
            "город не найден: {}",
            "city not found: {}",
            city
        ));
    };
    Ok((
        la,
        lo,
        r["name"]
            .as_str()
            .unwrap_or(city)
            .chars()
            .take(40)
            .collect(),
    ))
}

/// прогноз на месте: сейчас и неделя
fn forecast(old: &Weather, key: &str, city: &str, fahrenheit: bool) -> Result<Weather, String> {
    // координаты того же города — из прошлого ответа, без второго запроса
    let (lat, lon, place) = if old.key == key && old.has() {
        (old.lat, old.lon, old.place.clone())
    } else {
        locate(city)?
    };
    let mut q = vec![
        ("latitude", format!("{lat:.4}")),
        ("longitude", format!("{lon:.4}")),
        ("current", "temperature_2m,weather_code,is_day,apparent_temperature,relative_humidity_2m,wind_speed_10m".into()),
        ("hourly", "temperature_2m,weather_code,is_day".into()),
        ("daily", "weather_code,temperature_2m_max,temperature_2m_min".into()),
        ("forecast_hours", "48".into()),
        ("forecast_days", "7".into()),
        ("timeformat", "unixtime".into()),
        ("wind_speed_unit", if fahrenheit { "mph" } else { "ms" }.into()),
        ("timezone", "auto".into()),
    ];
    if fahrenheit {
        q.push(("temperature_unit", "fahrenheit".into()));
    }
    let v = get("https://api.open-meteo.com/v1/forecast", &q)?;
    let c = &v["current"];
    let Some(temp) = c["temperature_2m"].as_f64() else {
        return Err(crate::tf!(
            "непонятный ответ open-meteo.com",
            "odd answer from open-meteo.com"
        ));
    };
    let num = |v: &serde_json::Value| v.as_f64().unwrap_or(0.0) as f32;
    let shift = v["utc_offset_seconds"].as_i64().unwrap_or(0);
    let times = |v: &serde_json::Value| -> Vec<i64> {
        v["time"].as_array().into_iter().flatten().take(64).filter_map(|t| t.as_i64()).collect()
    };
    let (h, d) = (&v["hourly"], &v["daily"]);
    let hours = times(h).into_iter().enumerate().filter_map(|(i, t)| {
        Some(Hour {
            t,
            temp: h["temperature_2m"][i].as_f64()? as f32,
            code: h["weather_code"][i].as_i64()? as i32,
            day: h["is_day"][i].as_i64()? == 1,
        })
    });
    let days = times(d).into_iter().enumerate().filter_map(|(i, t)| {
        Some(Day {
            day: (t + shift).div_euclid(86_400),
            code: d["weather_code"][i].as_i64()? as i32,
            min: d["temperature_2m_min"][i].as_f64()? as f32,
            max: d["temperature_2m_max"][i].as_f64()? as f32,
        })
    });
    Ok(Weather {
        hours: hours.collect(),
        days: days.collect(),
        feels: num(&c["apparent_temperature"]),
        wind: num(&c["wind_speed_10m"]),
        wet: num(&c["relative_humidity_2m"]),
        shift,
        key: key.to_string(),
        place,
        lat,
        lon,
        temp: temp as f32,
        code: c["weather_code"].as_i64().unwrap_or(3) as i32,
        day: c["is_day"].as_i64().unwrap_or(1) == 1,
        at: hikari_px::time::unix_now(),
        err: String::new(),
    })
}

impl App {
    /// из tick: пора спросить — одна нить на запрос
    pub fn weather_tick(&mut self) {
        if self.st.weather_busy {
            return;
        }
        let key = key(&self.st.set);
        if key.is_empty() {
            return;
        }
        let w = &self.st.weather;
        let same = w.key == key;
        let age = hikari_px::time::unix_now().saturating_sub(w.at);
        // свежий ответ для этого города или недавняя попытка — ждём
        // ответ из кеша без прогноза — от прошлой версии: спросить заново
        if same && w.has() && !w.days.is_empty() && age < EVERY && w.err.is_empty() {
            return;
        }
        let wait = if w.err.is_empty() { EVERY } else { RETRY };
        if same
            && self
                .st
                .weather_try
                .is_some_and(|t| t.elapsed().as_secs() < wait)
        {
            return;
        }
        self.st.weather_busy = true;
        self.st.weather_try = Some(std::time::Instant::now());
        let (old, city, fahr, tx) = (
            self.st.weather.clone(),
            self.st.set.weather_city.trim().to_string(),
            self.st.set.weather_units == "f",
            self.tx.clone(),
        );
        std::thread::spawn(move || {
            let w = match forecast(&old, &key, &city, fahr) {
                Ok(w) => {
                    if let Ok(t) = serde_json::to_string(&w) {
                        let p = cache();
                        let _ = hikari_px::paths::write_atomic(&p, &t);
                    }
                    w
                }
                // ошибка: прежние данные того же города остаются, другой город — без данных
                Err(e) => Weather {
                    err: e,
                    key: key.clone(),
                    ..if old.key == key {
                        old
                    } else {
                        Weather::default()
                    }
                },
            };
            let _ = tx.send(Msg::Weather(w));
        });
    }

    pub fn weather_got(&mut self, w: Weather) {
        self.st.weather_busy = false;
        if w.key == key(&self.st.set) {
            self.st.weather = w;
        }
        self.weather_dirty();
    }

    fn weather_dirty(&mut self) {
        self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup | SKind::Widget(_)));
        self.lock_surfs.iter_mut().for_each(|l| l.dirty = true);
    }

    /// город или единицы сменились: старое не показывать, спросить сразу
    pub fn weather_reset(&mut self) {
        if self.st.weather.key != key(&self.st.set) {
            self.st.weather = Weather::default();
            self.st.weather_try = None;
        }
        self.weather_tick();
        self.weather_dirty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_have_icons() {
        assert_eq!(icon(0, false), "moon");
        assert_eq!(icon(63, true), "rain");
        assert_eq!(icon(95, true), "storm");
    }

    /// живой запрос: `cargo test weather -- --ignored`
    #[test]
    #[ignore]
    fn open_meteo_live() {
        let w = forecast(&Weather::default(), "Berlin\tc", "Berlin", false).expect("open-meteo");
        // имя места — на языке шелла
        assert!(
            w.has()
                && (w.place.contains("Berlin") || w.place.contains("Берлин"))
        );
        let now = hikari_px::time::unix_now() as i64;
        assert_eq!((w.hours.len(), w.week(now).len()), (48, 7));
        assert!(w.ahead(now, 1).next().is_some_and(|h| h.t - now <= 3600));
        let w = forecast(&Weather::default(), "52.52, 13.41\tf", "52.52, 13.41", true)
            .expect("open-meteo coords");
        assert!(w.temp > -60.0 && w.temp < 140.0);
    }
}
