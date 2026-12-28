// power-profiles-daemon и совместимые реализации (например, tuned-ppd).
use crate::app::{App, Msg, SKind};
use crate::gfx::R;
use crate::ui::{Act, Cur, Tone, Ui};
use futures_lite::{future, stream, StreamExt};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::{
    message::Type, proxy::CacheProperties, zvariant::OwnedValue, Connection, MatchRule,
    MessageStream, Proxy,
};

const PROVIDERS: [(&str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
    ),
    ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
];
const DBUS: &str = "org.freedesktop.DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum BarPower {
    Hidden,
    Battery(crate::sys::Bat),
    Mains,
}

pub(crate) fn bar_mode(
    battery: Option<crate::sys::Bat>,
    profiles: bool,
    hide_full: bool,
) -> BarPower {
    match battery {
        Some(b) if hide_full && b.plugged && !b.charging => BarPower::Hidden,
        Some(b) => BarPower::Battery(b),
        None if profiles => BarPower::Mains,
        None => BarPower::Hidden,
    }
}

pub(crate) fn bar_mains(ui: &mut Ui, x: i32, h: i32, measure: bool) -> i32 {
    const WIDTH: i32 = 18;
    if !measure {
        let r = R::new(x, 0, WIDTH, h - 1);
        let fg = if ui.hover(r) {
            ui.t.text_hi
        } else {
            ui.t.text_dim
        };
        ui.cv.icon_px("power_plug", x + 1, (h - 1) / 2 - 8, 16, fg);
        ui.zone(r, Act::Popup("bat"), Cur::Pointer);
    }
    WIDTH
}

type Mode = (&'static str, &'static str);
const MODES: &[Mode] = &[
    ("power-saver", "низкий"),
    ("balanced", "стандарт"),
    ("performance", "максимум"),
];

#[derive(Debug, PartialEq, Eq)]
pub struct Profiles {
    available: Vec<Mode>,
    active: String,
}

impl Profiles {
    fn read(mut props: HashMap<String, OwnedValue>) -> Option<Self> {
        let rows: Vec<HashMap<String, OwnedValue>> = props.remove("Profiles")?.try_into().ok()?;
        let available: Vec<_> = MODES
            .iter()
            .copied()
            .filter(|(id, _)| {
                rows.iter().any(|row| {
                    row.get("Profile").and_then(|s| <&str>::try_from(s).ok()) == Some(*id)
                })
            })
            .collect();
        if available.is_empty() {
            return None;
        }
        Some(Self {
            available,
            active: <&str>::try_from(props.get("ActiveProfile")?)
                .ok()?
                .to_owned(),
        })
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.available.iter().map(|m| m.0).collect()
    }
    pub fn active(&self) -> &str {
        &self.active
    }

    pub fn draw(&self, ui: &mut Ui, r: R, busy: bool) {
        let n = self.available.len() as i32;
        for (i, &(id, label)) in self.available.iter().enumerate() {
            let col = i as i32;
            let x = r.x + col * (r.w + 6) / n;
            let right = r.x + (col + 1) * (r.w + 6) / n - 6;
            let active = self.active == id;
            ui.button(
                R::new(x, r.y, right - x, 28),
                label,
                "",
                Tone::Plain,
                active,
                !busy,
                Act::PowerProfile(id),
            );
        }
    }
}

async fn proxy<'a>(
    conn: &Connection,
    dest: &'a str,
    path: &'static str,
    interface: &'static str,
) -> zbus::Result<Proxy<'a>> {
    zbus::proxy::Builder::<Proxy>::new(conn)
        .destination(dest)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn snapshot(
    conn: &Connection,
    owner: &str,
    name: &'static str,
    path: &'static str,
) -> Option<Profiles> {
    let p = proxy(conn, owner, path, PROPERTIES).await.ok()?;
    Profiles::read(p.call("GetAll", &(name,)).await.ok()?)
}

// Сначала спрашиваем саму шину, кто владелец, затем обращаемся только к его уникальному
// имени. Даже если демон уже ушёл, D-Bus не запустит его автоматически.
async fn query_on(conn: &Connection, request: Option<&str>) -> Option<Profiles> {
    let dbus = proxy(conn, DBUS, "/org/freedesktop/DBus", DBUS)
        .await
        .ok()?;
    for (name, path) in PROVIDERS {
        let Ok(owner): zbus::Result<String> = dbus.call("GetNameOwner", &(name,)).await else {
            continue;
        };
        let Some(profiles) = snapshot(conn, &owner, name, path).await else {
            continue;
        };
        if let Some(id) = request
            .filter(|id| profiles.active != *id && profiles.available.iter().any(|m| m.0 == *id))
        {
            let p = proxy(conn, &owner, path, name).await.ok()?;
            if p.set_property("ActiveProfile", id).await.is_err() {
                return Some(profiles);
            }
            return snapshot(conn, &owner, name, path).await;
        }
        return Some(profiles);
    }
    None
}

fn query(request: Option<&str>) -> Option<Profiles> {
    let conn = crate::net::system()?;
    future::block_on(future::race(query_on(conn.inner(), request), async {
        async_io::Timer::after(Duration::from_secs(if request.is_some() { 30 } else { 3 })).await;
        None
    }))
}

async fn watch_provider(
    conn: &Connection,
    name: &'static str,
    path: &'static str,
) -> zbus::Result<impl futures_lite::Stream<Item = zbus::Result<zbus::Message>>> {
    let owner = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(DBUS)?
        .interface(DBUS)?
        .member("NameOwnerChanged")?
        .arg(0, name)?
        .build();
    let props = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(name)?
        .path(path)?
        .interface(PROPERTIES)?
        .member("PropertiesChanged")?
        .arg(0, name)?
        .build();
    let owner = MessageStream::for_match_rule(owner, conn, Some(8)).await?;
    let props = MessageStream::for_match_rule(props, conn, Some(8)).await?;
    Ok(stream::or(owner, props))
}

async fn watch_on(conn: &Connection, mut refresh: impl FnMut() -> bool) {
    // Снимок после подписок: не теряем смену владельца между запуском и регистрацией сигнала.
    let first = watch_provider(conn, PROVIDERS[0].0, PROVIDERS[0].1).await;
    let second = watch_provider(conn, PROVIDERS[1].0, PROVIDERS[1].1).await;
    if !refresh() {
        return;
    }
    let (Ok(first), Ok(second)) = (first, second) else {
        return;
    };
    let mut changes = std::pin::pin!(stream::or(first, second));
    // Схлопываем пачку сигналов о смене поставщика, не будим рендер в простое.
    while let Some(Ok(_)) = changes.next().await {
        let end = Instant::now() + Duration::from_millis(100);
        let alive = future::race(
            async {
                async_io::Timer::at(end).await;
                true
            },
            async {
                while let Some(Ok(_)) = changes.next().await {
                    future::yield_now().await;
                }
                false
            },
        )
        .await;
        if !refresh() || !alive {
            return;
        }
    }
    let _ = refresh();
}

pub(crate) fn spawn_watch(tx: calloop::channel::Sender<Msg>) {
    let fallback = tx.clone();
    if std::thread::Builder::new()
        .name("power-profile-watch".into())
        .spawn(move || {
            let Some(conn) = crate::net::system() else {
                return;
            };
            future::block_on(watch_on(conn.inner(), || {
                tx.send(Msg::ProfilesRefresh).is_ok()
            }));
        })
        .is_err()
    {
        let _ = fallback.send(Msg::ProfilesRefresh);
    }
}

impl App {
    pub fn power_profiles(&mut self, request: Option<&'static str>) {
        if let Some(id) = request {
            // Нажатие из уже закрытой панели/исчезнувшего режима ничего не отправляет.
            if !self.st.popup_is("bat")
                || !self
                    .st
                    .profiles
                    .as_ref()
                    .is_some_and(|p| p.available.iter().any(|m| m.0 == id))
            {
                return;
            }
        }
        if self.st.profiles_busy {
            self.st.profiles_refresh_pending |= request.is_none();
            return;
        }
        let tx = self.tx.clone();
        self.st.profiles_busy = std::thread::Builder::new()
            .name("power-profiles".into())
            .spawn(move || {
                let profiles = query(request);
                let failed =
                    request.is_some_and(|id| profiles.as_ref().is_none_or(|p| p.active != id));
                let _ = tx.send(Msg::Profiles(profiles, request.is_some(), failed));
            })
            .is_ok();
        if request.is_some() && self.st.profiles_busy {
            self.dirty(&SKind::Popup);
        }
    }

    pub(crate) fn power_profiles_received(
        &mut self,
        profiles: Option<Profiles>,
        selected: bool,
        failed: bool,
    ) {
        let was_busy = std::mem::take(&mut self.st.profiles_busy);
        let presence_changed = self.st.profiles.is_some() != profiles.is_some();
        let changed = self.st.profiles != profiles;
        self.st.profiles = profiles;
        if failed {
            self.toast_note(
                crate::i18n::tr(if self.st.sys.bat.is_some() {
                    "батарея"
                } else {
                    "питание"
                }),
                crate::i18n::tr("не удалось сменить профиль питания"),
            );
        }
        if self.st.sys.bat.is_none() && presence_changed {
            self.dirty(&SKind::Bar);
            if self.st.settings_shown && self.st.stab == "bar" {
                self.dirty(&SKind::Settings);
            }
        }
        if self.st.popup_is("bat") {
            if self.st.profiles.is_none() && self.st.sys.bat.is_none() {
                self.close_popup();
            } else {
                if presence_changed {
                    self.resize_popup();
                }
                if changed || selected || was_busy {
                    self.dirty(&SKind::Popup);
                }
            }
        }
        if std::mem::take(&mut self.st.profiles_refresh_pending) {
            self.power_profiles(None);
        }
    }
}

#[cfg(test)]
mod mains_tests {
    use super::*;
    use std::{
        io::BufRead,
        process::{Child, Command, Stdio},
        sync::mpsc,
    };
    use zbus::zvariant::Value;

    #[test]
    fn battery_is_preferred_and_hidden_full_never_falls_back_to_plug() {
        let bat = crate::sys::Bat {
            pct: 80,
            plugged: false,
            ..Default::default()
        };
        assert_eq!(bar_mode(Some(bat), false, false), BarPower::Battery(bat));
        assert_eq!(bar_mode(Some(bat), true, true), BarPower::Battery(bat));
        let full = crate::sys::Bat {
            pct: 100,
            plugged: true,
            ..Default::default()
        };
        assert_eq!(bar_mode(Some(full), true, true), BarPower::Hidden);
        assert_eq!(bar_mode(Some(full), false, false), BarPower::Battery(full));
        assert_eq!(bar_mode(None, true, true), BarPower::Mains);
        assert_eq!(bar_mode(None, false, false), BarPower::Hidden);
    }

    struct Bus(Child);
    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    struct Fake {
        active: String,
        publishes_profiles: bool,
    }

    #[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
    impl Fake {
        #[zbus(property)]
        fn profiles(&self) -> Vec<HashMap<String, Value<'static>>> {
            if !self.publishes_profiles {
                return Vec::new();
            }
            MODES
                .iter()
                .map(|(id, _)| HashMap::from([("Profile".into(), Value::from(*id))]))
                .collect()
        }

        #[zbus(property)]
        fn active_profile(&self) -> &str {
            &self.active
        }

        #[zbus(property)]
        fn set_active_profile(&mut self, value: &str) -> zbus::fdo::Result<()> {
            if MODES.iter().any(|(id, _)| *id == value) {
                self.active = value.into();
                Ok(())
            } else {
                Err(zbus::fdo::Error::InvalidArgs("unknown profile".into()))
            }
        }
    }

    struct Compatible;
    #[zbus::interface(name = "net.hadess.PowerProfiles")]
    impl Compatible {
        #[zbus(property)]
        fn profiles(&self) -> Vec<HashMap<String, Value<'static>>> {
            vec![HashMap::from([("Profile".into(), Value::from("balanced"))])]
        }
        #[zbus(property)]
        fn active_profile(&self) -> &str {
            "balanced"
        }
    }

    #[test]
    fn private_bus_start_stop_profiles_and_fallback() {
        let mut bus = match Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => Bus(child),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("dbus-daemon not installed; private bus fixture skipped");
                return;
            }
            Err(e) => panic!("private dbus-daemon: {e}"),
        };
        let mut address = String::new();
        std::io::BufReader::new(bus.0.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        let address = address.trim();
        assert!(address.starts_with("unix:"));
        let c =
            future::block_on(zbus::connection::Builder::address(address).unwrap().build()).unwrap();
        let observer = c.clone();
        let (ready, updates) = mpsc::channel();
        let (stop, canceled) = async_channel::bounded::<()>(1);
        let watch = std::thread::spawn(move || {
            future::block_on(future::race(
                watch_on(&observer, || ready.send(()).is_ok()),
                async {
                    let _ = canceled.recv().await;
                },
            ));
        });
        let next = || updates.recv_timeout(Duration::from_secs(5)).unwrap();
        let read = || future::block_on(query_on(&c, None));
        next();
        assert_eq!(read(), None);

        let (name, path) = PROVIDERS[0];
        let provider = future::block_on(async {
            zbus::connection::Builder::address(address)
                .unwrap()
                .name(name)
                .unwrap()
                .serve_at(
                    path,
                    Fake {
                        active: "balanced".into(),
                        publishes_profiles: true,
                    },
                )
                .unwrap()
                .build()
                .await
        })
        .unwrap();
        next();
        assert_eq!(read().unwrap().active, "balanced");
        assert_eq!(
            future::block_on(query_on(&c, Some("performance")))
                .unwrap()
                .active,
            "performance"
        );
        next(); // изменение свойства должно обновлять и заранее открытую панель
        assert!(future::block_on(provider.release_name(name)).unwrap());
        next();
        assert_eq!(read(), None);
        future::block_on(provider.request_name(name)).unwrap();
        next();
        assert_eq!(read().unwrap().active, "performance");
        assert!(future::block_on(provider.release_name(name)).unwrap());
        next();
        assert_eq!(read(), None);

        let (legacy, legacy_path) = PROVIDERS[1];
        let _fallback = future::block_on(async {
            zbus::connection::Builder::address(address)
                .unwrap()
                .name(legacy)
                .unwrap()
                .serve_at(legacy_path, Compatible)
                .unwrap()
                .build()
                .await
        })
        .unwrap();
        next();
        assert_eq!(read().unwrap().available, [("balanced", "стандарт")]);
        let _empty = future::block_on(async {
            zbus::connection::Builder::address(address)
                .unwrap()
                .name(name)
                .unwrap()
                .serve_at(
                    path,
                    Fake {
                        active: "balanced".into(),
                        publishes_profiles: false,
                    },
                )
                .unwrap()
                .build()
                .await
        })
        .unwrap();
        next();
        assert_eq!(read().unwrap().available, [("balanced", "стандарт")]);
        stop.try_send(()).unwrap();
        watch.join().unwrap();
    }

    #[test]
    fn native_plug_and_panel_show_profiles_without_battery_controls() {
        use crate::gfx::{Canvas, C};
        let (w, h) = (370, 150);
        let mut pixels = vec![0xff171917; (w * h) as usize];
        let mut fonts = crate::font::Fonts::new();
        let mut icons = crate::icons::Icons::new("");
        let theme = crate::theme::Theme::new(0x779ebd, 0.0, 0.0, 0.0, 0.0, false);
        let mut ui = Ui {
            cv: Canvas::new(&mut pixels, w, h),
            f: &mut fonts,
            ic: &mut icons,
            t: theme,
            zones: vec![],
            ptr: None,
            down: false,
            anim: false,
            blink: false,
            tr: crate::i18n::tr,
        };
        ui.cv.fill(R::new(0, 0, w, 32), C(0xff202623));
        ui.cv.fill(R::new(0, 31, w, 1), theme.border);
        assert_eq!(bar_mains(&mut ui, w - 24, 32, true), 18);
        assert!(ui.zones.is_empty());
        assert_eq!(bar_mains(&mut ui, w - 24, 32, false), 18);
        assert_eq!(ui.zones.len(), 1);
        assert_eq!(ui.zones[0].act, Act::Popup("bat"));
        ui.frame(R::new(16, 43, 338, 94), true);
        let p = Profiles {
            available: MODES.to_vec(),
            active: "balanced".into(),
        };
        crate::popups::mains_profiles(&mut ui, R::new(28, 54, 314, 75), &p, false);
        let modes: Vec<&str> = ui
            .zones
            .iter()
            .filter_map(|z| match z.act {
                Act::PowerProfile(id) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(modes, ["power-saver", "balanced", "performance"]);
        assert!(ui.zones.iter().all(|z| !matches!(z.act, Act::BatLimit(_))));
        drop(ui);
        assert!(pixels
            .chunks_exact(w as usize)
            .skip(7)
            .take(16)
            .any(|line| line[348..].iter().any(|&p| p != 0xff202623)));
        if let Some(path) = std::env::var_os("HIKARI_MAINS_QA_PNG") {
            let img = image::RgbImage::from_raw(
                w as u32,
                h as u32,
                pixels
                    .iter()
                    .flat_map(|p| [(*p >> 16) as u8, (*p >> 8) as u8, *p as u8])
                    .collect(),
            )
            .unwrap();
            img.save(std::path::PathBuf::from(path)).unwrap();
        }
    }
}
