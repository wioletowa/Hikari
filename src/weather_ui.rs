// Вид погоды: виджет стола, окошко бара и панели управления. Данные — weather.rs.

use crate::app::State;
use crate::ctlpanel::{blob, icon_mid, pal, CtlAct};
use crate::font::{px, PX};
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Ui};
use crate::weather::{deg, icon, ready, word, Day, Hour, Weather};

pub const KIND: &str = "weather";

/// карточки окошка: сейчас, часы, строка дня
const NOW: i32 = 92;
const HOURS: i32 = 96;
const ROW: i32 = 34;
const GAP: i32 = 8;
/// пояснение вместо прогноза
const EMPTY: i32 = 60;

fn unix() -> i64 {
    hikari_px::time::unix_now() as i64
}

/// значок и градусы для бара; погоды ещё нет — только значок
pub fn short(st: &State) -> (&'static str, String) {
    ready(st).map_or(("cloudsun", String::new()), |w| (icon(w.code, w.day), deg(w.temp)))
}

/// почему погоды нет
pub fn why(st: &State) -> &str {
    if crate::weather::key(&st.set).is_empty() {
        "укажи город"
    } else if st.weather.err.is_empty() {
        "ждём данные"
    } else {
        &st.weather.err
    }
}

/// час места: «14:00» или «2 pm»
fn clock(h: &Hour, shift: i64) -> String {
    let n = (h.t + shift).div_euclid(3600).rem_euclid(24);
    if hikari_px::time::is_12h() {
        format!("{} {}", (n + 11) % 12 + 1, if n < 12 { "am" } else { "pm" })
    } else {
        format!("{n:02}:00")
    }
}

/// часы столбцами через каждые три: время, значок, градусы
fn hours(ui: &mut Ui, w: &Weather, r: R, c: C) {
    let t = ui.t;
    let list: Vec<&Hour> = w.ahead(unix(), 3).take((r.w / 50).max(1) as usize).collect();
    let n = list.len() as i32;
    // три строки посередине: 18 + 28 + 20
    let y = r.cy() - 33;
    for (i, h) in (0..).zip(list) {
        let x = r.x + r.w * i / n;
        let cw = r.x + r.w * (i + 1) / n - x;
        ui.text_center(px(13), R::new(x, y, cw, 18), &clock(h, w.shift), t.text_dim);
        icon_mid(ui, R::new(x, y + 18, cw, 28), icon(h.code, h.day), 22, c);
        ui.text_center(PX, R::new(x, y + 46, cw, 20), &deg(h.temp), t.text_hi);
    }
}

/// дни строками: день, значок, от и до; полоска — где эти сутки среди всей недели
fn days(ui: &mut Ui, list: &[Day], today: i64, r: R, row: i32, (c, track): (C, C)) {
    let t = ui.t;
    let lo = list.iter().map(|d| d.min).fold(f32::MAX, f32::min);
    let hi = list.iter().map(|d| d.max).fold(f32::MIN, f32::max);
    let name = ui.w(PX, "сегодня").max(40) + 8;
    for (i, d) in (0..).zip(list) {
        let b = R::new(r.x, r.y + i * row, r.w, row);
        let wd = crate::clock::RU_DAY[(d.day + 4).rem_euclid(7) as usize];
        let wd = if d.day == today { "сегодня".to_string() } else { crate::i18n::tr(wd).to_lowercase() };
        ui.text_in(PX, R::new(b.x, b.y, name, row), &wd, if d.day == today { t.text_hi } else { t.text });
        icon_mid(ui, R::new(b.x + name, b.y, 28, row), icon(d.code, true), 20, c);
        let num = 42;
        ui.text_right(PX, R::new(b.x + name + 28, b.y, num, row), &deg(d.min), t.text_dim);
        ui.text_right(PX, R::new(b.right() - num, b.y, num, row), &deg(d.max), t.text_hi);
        let bar = R::new(b.x + name + 28 + num + 10, b.cy() - 3, b.w - name - 28 - 2 * num - 14, 6);
        if bar.w < 24 {
            continue;
        }
        blob(ui, bar, 3, track);
        let at = |v: f32| ((v - lo) / (hi - lo).max(0.1) * (bar.w - 6) as f32) as i32;
        blob(ui, R::new(bar.x + at(d.min), bar.y, at(d.max) - at(d.min) + 6, 6), 3, c);
    }
}

// ── окошко ──────────────────────────────────────────────────────────────────

pub fn body_h(st: &State) -> i32 {
    ready(st).map_or(EMPTY, |w| {
        let n = w.week(unix()).len() as i32;
        NOW + GAP + HOURS + if n > 0 { GAP + n * ROW + 16 } else { 0 }
    })
}

/// сейчас, ближайшие часы и неделя; заголовок рисует каркас
pub fn body(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let Some(w) = ready(st) else {
        ui.text_center(PX, R::new(b.x, b.y, b.w, EMPTY), why(st), t.text_dim);
        return;
    };
    let tile = pal(ui).tile;
    let r = R::new(b.x, b.y, b.w, NOW);
    blob(ui, r, 26, tile);
    icon_mid(ui, R::new(r.x + 14, r.y, 60, r.h), icon(w.code, w.day), 52, t.text_hi);
    ui.text_in(px(46), R::new(r.x + 84, r.y, 120, r.h), &deg(w.temp), t.text_hi);
    let f = st.set.weather_units == "f";
    let wind = w.wind.round() as i32;
    let side = [
        crate::tf!("как {}", "feels {}", deg(w.feels)),
        if f { format!("{wind} mph") } else { crate::tf!("{} м/с", "{} m/s", wind) },
        format!("{} %", w.wet.round() as i32),
    ];
    for (i, (s, ic)) in (0..).zip(side.iter().zip(["temp", "fan", "drop"])) {
        let y = r.y + 13 + i * 22;
        icon_mid(ui, R::new(r.right() - 118, y, 20, 22), ic, 16, t.text_dim);
        ui.text_in(PX, R::new(r.right() - 92, y, 84, 22), s, t.text);
    }
    let r = R::new(b.x, r.bottom() + GAP, b.w, HOURS);
    blob(ui, r, 26, tile);
    hours(ui, w, R::new(r.x + 6, r.y, r.w - 12, r.h), t.text_hi);
    let now = unix();
    let week = w.week(now);
    if week.is_empty() {
        return;
    }
    let r = R::new(b.x, r.bottom() + GAP, b.w, week.len() as i32 * ROW + 16);
    blob(ui, r, 26, tile);
    let today = (now + w.shift).div_euclid(86_400);
    days(ui, week, today, R::new(r.x + 16, r.y + 8, r.w - 32, r.h), ROW, (t.text_hi, t.dim));
}

// ── виджет стола ────────────────────────────────────────────────────────────

/// Вид по рамке: в клетке — значок и градусы, шире — ещё слово и часы, выше — и дни.
/// sample — картинка для списка редактора: без города в ней погода для примера
pub fn widget(ui: &mut Ui, st: &State, r: R, c: C, sample: bool) {
    let t = ui.t;
    let demo;
    let w = match ready(st) {
        Some(w) => w,
        None if sample => {
            demo = example();
            &demo
        }
        None => {
            let face = if r.w < 150 { px(14) } else { PX };
            let s = why(st);
            let big = (r.h * 2 / 5).min(r.w * 2 / 5).min(72);
            let line = if r.h >= 60 { 24 } else { 0 };
            let y = r.cy() - (big + line) / 2;
            icon_mid(ui, R::new(r.x, y, r.w, big), "cloudsun", big, c);
            if line > 0 {
                ui.text_center(face, R::new(r.x + 6, y + big, r.w - 12, line), s, t.text_dim);
            }
            // в редакторе виджет тащат, а не нажимают
            if !st.editing && crate::weather::key(&st.set).is_empty() {
                ui.zone(r, Act::Ctl(CtlAct::Tab("place")), Cur::Pointer);
            }
            return;
        }
    };
    let pad = (r.w.min(r.h) / 11).clamp(8, 20);
    let b = r.inset(pad);
    let sky = icon(w.code, w.day);
    // клетка или узкий столбик
    if b.w < 190 && b.w < b.h * 8 / 5 {
        let side = b.w.min(b.h);
        let ic = side * 2 / 5;
        ui.cv.icon_px(sky, b.x, b.y, ic, c);
        let low = if side >= 120 { 20 } else { 0 };
        let face = px((side * 2 / 5).clamp(16, 64) as u16);
        let h = ui.f.line(face);
        ui.text_in(face, R::new(b.x, b.bottom() - low - h, b.w, h), &deg(w.temp), t.text_hi);
        if low > 0 {
            ui.text_in(px(14), R::new(b.x, b.bottom() - low, b.w, low), word(w.code), t.text_dim);
        }
        return;
    }
    let now = unix();
    let week = w.week(now);
    let strip = b.h >= 136 && w.ahead(now, 3).next().is_some();
    let head = R::new(b.x, b.y, b.w, if strip { 62 } else { b.h });
    let ic = head.h.min(52);
    icon_mid(ui, R::new(head.x, head.y, ic, head.h), sky, ic, c);
    let face = px(if head.h >= 54 { 46 } else { 28 });
    let s = deg(w.temp);
    let tw = ui.w(face, &s);
    ui.text_in(face, R::new(head.x + ic + 10, head.y, tw + 2, head.h), &s, t.text_hi);
    let x = head.x + ic + 10 + tw + 14;
    let side = R::new(x, head.cy() - 20, head.right() - x, 20);
    let low = week.first().map_or_else(|| w.place.clone(), |d| format!("{} … {}", deg(d.min), deg(d.max)));
    // слову тесно — остаются только градусы от и до
    let tight = ui.w(PX, word(w.code)) > side.w;
    if !tight {
        ui.text_right(PX, side, word(w.code), t.text);
    }
    if !tight || ui.w(px(14), &low) <= side.w {
        let y = if tight { head.cy() - 10 } else { side.bottom() };
        ui.text_right(px(14), R::new(side.x, y, side.w, 20), &low, t.text_dim);
    }
    if !strip {
        return;
    }
    let rest = b.bottom() - head.bottom();
    let n = ((rest - 84) / 30).clamp(0, week.len() as i32);
    // дней меньше двух — места им нет, всё отдаём часам
    if n < 2 {
        return hours(ui, w, R::new(b.x, head.bottom(), b.w, rest), c);
    }
    hours(ui, w, R::new(b.x, head.bottom(), b.w, 84), c);
    let row = ((rest - 84) / n).min(56);
    let today = (now + w.shift).div_euclid(86_400);
    let y = head.bottom() + 84;
    days(ui, &week[..n as usize], today, R::new(b.x, y, b.w, n * row), row, (c, t.dim));
}

/// погода для примера
pub(crate) fn example() -> Weather {
    let now = unix();
    let today = now.div_euclid(86_400);
    let codes = [2, 0, 61, 3, 71, 95, 45];
    Weather {
        place: "Берлин".into(),
        temp: 4.3,
        code: 2,
        day: true,
        feels: -0.5,
        wind: 4.9,
        wet: 69.0,
        at: now as u64,
        hours: (1..48)
            .map(|i| Hour {
                t: now.div_euclid(3600) * 3600 + i * 3600,
                temp: 3.0 + 5.0 * (i as f32 * 0.26).sin(),
                code: codes[i as usize / 3 % 7],
                day: i % 24 < 9,
            })
            .collect(),
        days: (0..7)
            .map(|i| Day { day: today + i, code: codes[i as usize], min: -12.0 + i as f32 * 1.7, max: 6.0 + i as f32 * 1.3 })
            .collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Settings, Widget};
    use crate::widget_layout::{catalog, Grid, Preset};

    fn state(light: bool, city: bool) -> State {
        let mut st = State::new(Settings::default(), crate::wm::Wm::default());
        st.set.animations = false;
        st.t = crate::theme::Theme::new(0xffffff, 1.0, 1.0, 0.0, 1.0, light);
        st.set.light = light;
        st.ctl_room = 1000;
        st.weather = Weather::default();
        if city {
            st.set.weather_city = "Берлин".into();
            st.weather = Weather { key: crate::weather::key(&st.set), ..example() };
        }
        st
    }

    /// виджет во всех размерах, на редкой сетке и на самой частой при 720p
    #[test]
    fn widget_in_every_size() {
        for light in [false, true] {
            for (name, preset, (w, h)) in [("mid", Preset::Medium, (1920, 1080)), ("dense", Preset::Dense, (1280, 720))] {
                let grid = Grid::new(preset, (w, h), R::new(0, 32, w, h - 32)).unwrap();
                let mut st = state(light, true);
                st.set.widgets = vec![Widget::new(1, KIND)];
                let spec = catalog(&st.set.widgets[0]);
                for &span in &spec.allowed {
                    assert!(spec.fits(&grid, span), "{name} {span:?}");
                    let r = grid.rect(0, 0, span).unwrap();
                    let shot = format!("weather-{name}-{}x{}-{light}", span.w, span.h);
                    let z = crate::barpop::tests::paint_with(&st, (r.w + 4, r.h + 4), &shot, |ui, _| {
                        crate::widgets::draw(ui, &st, 1, r.w + 4, r.h + 4);
                    });
                    assert!(z.is_empty(), "погода есть — нажимать нечего");
                }
            }
        }
    }

    /// без города виджет ведёт в настройки, а в редакторе не нажимается
    #[test]
    fn no_city_leads_to_settings() {
        let mut st = state(false, false);
        st.set.widgets = vec![Widget::new(1, KIND)];
        let to = Act::Ctl(CtlAct::Tab("place"));
        for editing in [false, true] {
            st.editing = editing;
            let z = crate::barpop::tests::paint_with(&st, (180, 180), "weather-none", |ui, st| crate::widgets::draw(ui, st, 1, 180, 180));
            assert_eq!(z.iter().any(|z| z.0 == to), !editing);
        }
        assert!(short(&st).1.is_empty());
        let z = crate::barpop::tests::paint(&st, "weather", "weather-none");
        assert!(z.iter().any(|z| z.0 == to));
    }

    #[test]
    fn popup_sheet_and_tile() {
        use crate::quick::What;
        for light in [false, true] {
            let mut st = state(light, true);
            crate::barpop::tests::paint(&st, "weather", &format!("weather-{light}"));
            st.set.ctl_tiles = ["weather:2x1", "calc:1x1", "wall:1x1", "theme:2x1"].map(String::from).into();
            st.popup = Some(crate::app::Popup { kind: "control", out: "t".into() });
            let (w, h) = crate::ctlpanel::size(&st);
            let z = crate::barpop::tests::paint_with(&st, (w, h), &format!("weather-tile-{light}"), |ui, st| crate::ctlpanel::draw(ui, st, w, h));
            let open = Act::Ctl(CtlAct::Quick(What::Weather, true));
            assert!(z.iter().any(|z| z.0 == open));
            crate::quick::tests::opened(&mut st, What::Weather);
            let (w, h) = crate::ctlpanel::size(&st);
            let z = crate::barpop::tests::paint_with(&st, (w, h), &format!("weather-sheet-{light}"), |ui, st| crate::ctlpanel::draw(ui, st, w, h));
            assert!(z.iter().any(|z| z.0 == Act::Ctl(CtlAct::Tab("place"))));
        }
    }

    /// модуль в баре: сверху и сбоку
    #[test]
    fn bar_module() {
        for light in [false, true] {
            for (pos, (w, h)) in [("top", (700, 36)), ("left", (44, 700))] {
                let mut st = state(light, true);
                st.set.bar_pos = pos.into();
                st.set.bar_right = ["weather", "calc", "notif"].map(String::from).into();
                let z = crate::barpop::tests::paint_with(&st, (w, h), &format!("weather-bar-{pos}-{light}"), |ui, st| {
                    crate::bar::draw(ui, st, "t", w, h);
                });
                assert!(z.iter().any(|z| z.0 == Act::Popup("weather")), "{pos}");
            }
        }
    }

    #[test]
    fn past_hours_and_days_are_dropped() {
        let w = example();
        let now = unix();
        assert_eq!(w.week(now).len(), 7);
        assert_eq!(w.week(now + 2 * 86_400).len(), 5);
        assert!(w.week(now + 30 * 86_400).is_empty());
        assert!(w.ahead(now + 7200, 1).all(|h| h.t > now + 7200));
        assert!(w.ahead(now + 30 * 86_400, 3).next().is_none());
    }
}
