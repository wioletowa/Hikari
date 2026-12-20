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
        if !self.st.popup_is("bat") || self.st.sys.bat.is_none() {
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
