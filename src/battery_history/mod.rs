//! Снимок суточной истории UPower при открытии существующей панели батареи.
mod series;

use crate::app::{App, Msg, SKind};
use crate::font::PX;
use crate::gfx::{C, R};
use crate::ui::Ui;
use futures_lite::future;
use series::{Battery, History, Mode, DAY};
use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zbus::{
    proxy::CacheProperties,
    zvariant::{OwnedObjectPath, OwnedValue},
};

pub const HEIGHT: i32 = 151;
const BUS: &str = "org.freedesktop.UPower";
const PATH: &str = "/org/freedesktop/UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub enum View {
    #[default]
    Empty,
    Loading,
    Available(History),
    Unavailable,
}

#[derive(Default)]
pub struct State {
    next: u64,
    busy: Option<u64>,
    view: View,
}

async fn proxy<'a>(
    conn: &zbus::Connection,
    path: &'a str,
    interface: &'static str,
) -> zbus::Result<zbus::Proxy<'a>> {
    zbus::proxy::Builder::<zbus::Proxy>::new(conn)
        .destination(BUS)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn query(now: u32) -> zbus::Result<Option<History>> {
    let conn = zbus::Connection::system().await?;
    let paths: Vec<OwnedObjectPath> = proxy(&conn, PATH, BUS)
        .await?
        .call("EnumerateDevices", &())
        .await?;
    let mut batteries = Vec::new();
    for path in &paths {
        let properties: HashMap<String, OwnedValue> =
            proxy(&conn, path.as_str(), "org.freedesktop.DBus.Properties")
                .await?
                .call("GetAll", &(DEVICE,))
                .await?;
        let get_bool = |key| properties.get(key).and_then(|v| bool::try_from(v).ok());
        if properties.get("Type").and_then(|v| u32::try_from(v).ok()) != Some(2)
            || get_bool("PowerSupply") != Some(true)
            || get_bool("IsPresent") != Some(true)
        {
            continue;
        }
        if get_bool("HasHistory") != Some(true) {
            return Ok(None);
        }
        let wh = properties
            .get("EnergyFull")
            .and_then(|v| f64::try_from(v).ok());
        let rows: Vec<series::Row> = proxy(&conn, path.as_str(), DEVICE)
            .await?
            .call("GetHistory", &("charge", DAY, 4096u32))
            .await?;
        batteries.push(Battery {
            wh,
            points: series::clean(rows, now),
        });
    }
    Ok(series::combine(now, batteries))
}

fn now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .min(u32::MAX as u64) as u32
}

fn read() -> View {
    future::block_on(future::race(
        async {
            match query(now()).await {
                Ok(Some(h)) => View::Available(h),
                Ok(None) => View::Empty,
                Err(_) => View::Unavailable,
            }
        },
        async {
            async_io::Timer::after(TIMEOUT).await;
            View::Unavailable
        },
    ))
}

impl App {
    pub fn battery_history_opened(&mut self) {
        let h = &mut self.st.battery_history;
        h.next = h.next.wrapping_add(1);
        h.view = View::Empty;
        if self.st.sys.bat.is_some() {
            h.view = View::Loading;
            self.start_battery_history();
        }
    }

    fn start_battery_history(&mut self) {
        let h = &mut self.st.battery_history;
        if h.busy.is_some() {
            return;
        }
        let id = h.next;
        let tx = self.tx.clone();
        if std::thread::Builder::new()
            .name("battery-history".into())
            .spawn(move || {
                let _ = tx.send(Msg::BatteryHistory(id, read()));
            })
            .is_ok()
        {
            h.busy = Some(id);
        } else {
            h.view = View::Unavailable;
        }
    }

    pub fn battery_history_done(&mut self, id: u64, view: View) {
        let h = &mut self.st.battery_history;
        if h.busy != Some(id) {
            return;
        }
        h.busy = None;
        if !crate::quick::battery_open(&self.st) || self.st.sys.bat.is_none() {
            self.st.battery_history.view = View::Empty;
            return;
        }
        if self.st.battery_history.next == id {
            self.st.battery_history.view = view;
        } else {
            // Быстрое переоткрытие не показывает устаревший ответ и не копит потоки.
            self.start_battery_history();
        }
        self.dirty(&SKind::Popup);
    }
}

fn color(ui: &Ui, mode: Mode) -> C {
    match mode {
        Mode::Charge => ui.t.ok,
        Mode::Discharge => ui.t.red,
        Mode::Idle => ui.t.text_dim,
        Mode::Mixed => ui.t.warn,
    }
}

fn stroke(ui: &mut Ui, mut a: (i32, i32), b: (i32, i32), col: C) {
    let dx = (b.0 - a.0).abs();
    let dy = -(b.1 - a.1).abs();
    let sx = (b.0 - a.0).signum();
    let sy = (b.1 - a.1).signum();
    let mut err = dx + dy;
    loop {
        ui.cv.fill(R::new(a.0, a.1, 2, 2), col);
        if a == b {
            break;
        }
        let e = 2 * err;
        if e >= dy {
            err += dy;
            a.0 += sx;
        }
        if e <= dx {
            err += dx;
            a.1 += sy;
        }
    }
}

pub fn draw(ui: &mut Ui, r: R, s: &State) {
    let t = ui.t;
    let faded = t.text_dim;
    ui.text_in(PX, R::new(r.x, r.y, r.w, 20), "заряд за 24 часа", t.text);
    let plot = R::new(r.x + 45, r.y + 24, (r.w - 47).max(4), 81);
    ui.cv.fill(plot, t.surface_hi);
    for (i, label) in ["100%", "50%", "0%"].iter().enumerate() {
        let y = plot.y + i as i32 * (plot.h - 1) / 2;
        ui.cv.fill(R::new(plot.x, y, plot.w, 1), t.border);
        ui.text_right(PX, R::new(r.x, y - 8, 39, 16), label, faded);
    }
    let scale = R::new(plot.x, plot.bottom() + 3, plot.w, 16);
    ui.text_in(PX, scale, "−24 ч", faded);
    ui.text_center(PX, scale, "−12 ч", faded);
    ui.text_right(PX, scale, "сейчас", faded);

    let history = match &s.view {
        View::Available(history) => history,
        other => {
            let note = match other {
                View::Loading => "читаю историю…",
                View::Unavailable => "UPower недоступен",
                _ => "нет истории за сутки",
            };
            ui.text_center(PX, plot, note, faded);
            return;
        }
    };
    if history.batteries > 1 {
        ui.text_right(PX, R::new(r.x, r.y, r.w, 20), "оценка общего заряда", faded);
    }
    let xy = |p: &series::Point| {
        let dt = DAY - history.now.saturating_sub(p.at).min(DAY);
        let x = plot.x + (dt as f64 / DAY as f64 * (plot.w - 2) as f64).round() as i32;
        let y = plot.y + ((1.0 - p.pct / 100.0) * (plot.h - 2) as f64).round() as i32;
        (x, y)
    };
    for pair in history.points.windows(2) {
        if !pair[1].break_before {
            stroke(ui, xy(&pair[0]), xy(&pair[1]), color(ui, pair[0].mode));
        }
    }
    for p in &history.points {
        let (x, y) = xy(p);
        ui.cv.fill(R::new(x, y, 2, 2), color(ui, p.mode));
    }
    let mut x = plot.x;
    for (mode, label) in [
        (Mode::Charge, "заряд"),
        (Mode::Discharge, "разряд"),
        (Mode::Idle, "пауза"),
        (Mode::Mixed, "смеш."),
    ] {
        if mode == Mode::Mixed && history.batteries == 1 {
            continue;
        }
        let col = color(ui, mode);
        let y = plot.bottom() + 24;
        ui.cv.fill(R::new(x, y + 6, 6, 3), col);
        x +=
            10 + ui.text_in(
                PX,
                R::new(x + 10, y, (plot.right() - x - 10).max(0), 16),
                label,
                faded,
            ) + 10;
    }
}

/// часов в одном блоке графика
pub const STEP: i64 = 3;
pub const BLOCKS: i64 = 24 / STEP;

/// начало первого блока: последний блок — тот, что идёт сейчас
pub fn first_block() -> i64 {
    let h = crate::screen_time::hour_now().floor() as i64;
    h.div_euclid(STEP) * STEP + STEP - 24
}

/// Заряд за сутки блоками по три часа: блок выбирают щелчком. Где замеров не было, уровень между
/// соседними — бледный. now — заряд сейчас, им кончается последний блок
pub fn chart(ui: &mut Ui, r: R, s: &State, now: u8, picked: Option<i64>, act: &dyn Fn(i64) -> crate::ui::Act) {
    let t = ui.t;
    let small = crate::font::px(14);
    let plot = R::new(r.x + 14, r.y + 16, r.w - 28 - 40, r.h - 16 - 36);
    for (i, name) in ["100", "50", "0"].iter().enumerate() {
        let y = plot.y + i as i32 * plot.h / 2;
        ui.cv.fill(R::new(plot.x, y, plot.w, 1), t.dim);
        ui.text_right(small, R::new(plot.right() + 2, y - 9, r.right() - 14 - plot.right() - 2, 18), name, t.text_dim);
    }
    let first = first_block();
    let here = crate::screen_time::hour_now();
    let wall = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    // замеры в местных часах; последний — нынешний заряд
    let mut pts: Vec<(f64, f64, bool, bool)> = match &s.view {
        View::Available(h) => h
            .points
            .iter()
            .map(|p| (here - (wall - f64::from(p.at)) / 3600.0, p.pct, p.break_before, p.mode == Mode::Charge))
            .collect(),
        _ => vec![],
    };
    // от последнего замера до сейчас — тоже догадка, если прошло больше получаса
    let stale = pts.last().is_none_or(|p| here - p.0 > 0.5);
    pts.push((here, f64::from(now), stale, false));
    // (доля заряда, замерено ли, шла ли зарядка)
    let at = |h: f64| -> Option<(f32, bool, bool)> {
        let i = pts.partition_point(|p| p.0 <= h);
        let (a, b) = (pts.get(i.checked_sub(1)?)?, pts.get(i)?);
        let k = (h - a.0) / (b.0 - a.0).max(1e-6);
        Some((((a.1 + (b.1 - a.1) * k) / 100.0) as f32, !b.2, a.3))
    };
    let bw = plot.w as f32 / BLOCKS as f32;
    for i in 0..BLOCKS {
        let from = first + i * STEP;
        let (x0, x1) = ((i as f32 * bw).round() as i32 + 1, ((i + 1) as f32 * bw).round() as i32 - 2);
        let c = R::new(plot.x + x0, plot.y, x1 - x0, plot.h);
        let hit = R::new(c.x - 1, r.y, c.w + 3, r.h);
        let on = picked == Some(from);
        let near = ui.hover(hit) && !on;
        let ink = match (picked.is_some() && !on, near) {
            (true, false) => t.dim,
            (true, true) => t.text_faint,
            (_, true) => t.text,
            _ => t.red,
        };
        let mut seen: Option<(i32, i32, f32)> = None;
        let mut charged = 0;
        let under = ui.cv.snap(R::new(c.x, c.y - 1, c.w, c.h + 1));
        for x in 0..c.w {
            let h = from as f64 + STEP as f64 * (f64::from(x) + 0.5) / f64::from(c.w);
            let Some((v, real, plugged)) = at(h) else { continue };
            charged += i32::from(plugged);
            let top = c.y as f32 + (1.0 - v) * c.h as f32;
            let ink = if real { ink } else { ink.fade(0.35) };
            let y = top.ceil() as i32;
            ui.cv.fill(R::new(c.x + x, y, 1, c.bottom() - y), ink);
            // верхний край сглажен
            ui.cv.fill(R::new(c.x + x, y - 1, 1, 1), ink.fade(y as f32 - top));
            seen = Some((seen.map_or(x, |s| s.0), x, seen.map_or(top, |s| s.2.min(top))));
        }
        if let Some((a, b, top)) = seen {
            let body = R::new(c.x + a, top as i32, b - a + 1, c.bottom() - top as i32);
            ui.cv.unsnap_corners(&under, body, 5.min(body.w / 2).min(body.h / 2));
            if charged * 2 > b - a && body.h > 26 && body.w > 16 {
                let ink = if picked.is_some() && !on { t.text_dim } else { t.on_accent };
                ui.cv.icon_px("bolt", body.x + (body.w - 16) / 2, body.bottom() - 22, 16, ink);
            }
        }
        // подпись — час начала блока
        let name = format!("{:02}", from.rem_euclid(24));
        let label = R::new(c.x - 4, plot.bottom() + 8, c.w + 8, 20);
        ui.cv.text_center(ui.f, small, label, &name, if on { t.text_hi } else { t.text_dim });
        ui.zone(hit, act(from), crate::ui::Cur::Pointer);
    }
}

#[cfg(test)]
pub(crate) fn demo() -> State {
    let now = now();
    let rows = (0..230u32)
        .map(|i| {
            let (at, x) = (now - DAY + i * 360, f64::from(i));
            if i < 90 { (at, 96.0 - x * 0.6, 2) } else if i < 130 { (at, 42.0 + (x - 90.0) * 1.3, 1) } else { (at, 94.0 - (x - 130.0) * 0.3, 2) }
        })
        // ноутбук спал: замеров нет
        .filter(|r| !(now - 9 * 3600..now - 6 * 3600).contains(&r.0))
        .collect();
    let points = series::clean(rows, now);
    State { view: View::Available(History { now, batteries: 1, points }), ..Default::default() }
}
