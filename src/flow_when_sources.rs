//! Локальные наблюдения для «Когда». Без истории, имён файлов уведомлений,
//! опроса телефона и изменения состояний устройств.
use crate::app::{App, State};
use crate::flow::{Kind, Trigger};
use crate::flow_when::{Event, Observation};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::ExtIdleNotificationV1;

const NET_POLL: Duration = Duration::from_secs(8);
const NET_DEADLINE: Duration = Duration::from_secs(3);
const ACTIVE_IDLE_MINUTES: u32 = 1;
type Networks = BTreeSet<(String, String)>;

#[derive(Default)]
pub(crate) struct Facts {
    wake: u64,
    media_play: u64,
    media_pause: u64,
    media_track: u64,
    notifications: BTreeMap<String, u64>,
    monitors: Option<BTreeSet<String>>,
    monitor_add: u64,
    monitor_remove: u64,
    idle: BTreeMap<u32, bool>,
    network: Option<(Networks, Instant)>,
    network_job: Option<(u64, Receiver<Option<Networks>>)>,
    network_generation: u64,
    next_network: Option<Instant>,
    network_wanted: bool,
}

impl Facts {
    pub(crate) fn wake(&mut self) {
        self.wake = self.wake.wrapping_add(1)
    }

    pub(crate) fn notification(&mut self, app: &str) {
        if let Some(serial) = self.notifications.get_mut(app) {
            *serial = serial.wrapping_add(1);
        }
    }

    pub(crate) fn media(
        &mut self,
        old: Option<&crate::media::MediaState>,
        new: &crate::media::MediaState,
    ) {
        let Some(old) = old.filter(|o| !new.inst.is_empty() && o.inst == new.inst) else {
            return;
        };
        match (old.status.as_str(), new.status.as_str()) {
            ("Paused" | "Stopped", "Playing") => self.media_play = self.media_play.wrapping_add(1),
            ("Playing", "Paused") => self.media_pause = self.media_pause.wrapping_add(1),
            _ => {}
        }
        let known = |m: &crate::media::MediaState| !m.title.trim().is_empty();
        if known(old)
            && known(new)
            && (&old.title, &old.artist, &old.album) != (&new.title, &new.artist, &new.album)
        {
            self.media_track = self.media_track.wrapping_add(1);
        }
    }

    fn set_monitors(&mut self, seen: BTreeSet<String>) {
        if let Some(old) = &self.monitors {
            if seen.difference(old).next().is_some() {
                self.monitor_add = self.monitor_add.wrapping_add(1);
            }
            if old.difference(&seen).next().is_some() {
                self.monitor_remove = self.monitor_remove.wrapping_add(1);
            }
        } else if seen.is_empty() {
            return;
        }
        self.monitors = Some(seen);
    }

    fn poll_network(&mut self, wanted: bool, now: Instant) {
        if self.network_wanted != wanted {
            self.network_generation = self.network_generation.wrapping_add(1);
            self.network_wanted = wanted;
            self.next_network = None;
            self.network = None;
        }
        if let Some((generation, job)) = self.network_job.as_ref() {
            let generation = *generation;
            match job.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.network_job = None;
                    self.network = None;
                }
                Ok(state) => {
                    self.network_job = None;
                    if wanted && generation == self.network_generation {
                        self.network = state.map(|s| (s, now));
                    }
                }
            }
        }
        if !wanted || self.next_network.is_some_and(|then| now < then) {
            return;
        }
        self.next_network = Some(now + NET_POLL);
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("flow-network-read".into())
            .spawn(move || {
                let _ = tx.send(network_snapshot());
            })
            .is_ok()
        {
            self.network_job = Some((self.network_generation, rx));
        }
    }
}

fn network_snapshot() -> Option<Networks> {
    let path = ["/usr/bin/nmcli", "/bin/nmcli"]
        .into_iter()
        .find(|p| std::path::Path::new(p).is_file())?;
    let mut cmd = Command::new(path);
    cmd.env("LC_ALL", "C")
        .args([
            "-w",
            "2",
            "-t",
            "-f",
            "UUID,TYPE",
            "connection",
            "show",
            "--active",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = crate::proc::owned(&mut cmd).spawn().ok()?;
    let data = (|| {
        let mut out = child.stdout.take()?;
        let fd = out.as_raw_fd();
        // SAFETY: fd принадлежит out до выхода из замыкания.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return None;
        }
        let end = Instant::now() + NET_DEADLINE;
        let mut data = Vec::new();
        let mut chunk = [0; 1024];
        while Instant::now() < end {
            match out.read(&mut chunk) {
                Ok(0) if child.try_wait().ok()?.is_some_and(|s| s.success()) => {
                    return parse_network(std::str::from_utf8(&data).ok()?);
                }
                Ok(0) => {
                    if child.try_wait().ok()?.is_some() {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(12));
                }
                Ok(n) if data.len() + n <= 32768 => data.extend_from_slice(&chunk[..n]),
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(12))
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                _ => return None,
            }
        }
        None
    })();
    // Отменяем только свой незавершившийся read-only дочерний процесс.
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    data
}

fn valid_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn parse_network(raw: &str) -> Option<Networks> {
    let mut rows = Networks::new();
    for line in raw.lines().filter(|l| !l.is_empty()) {
        let (id, kind) = line.split_once(':')?;
        if !valid_uuid(id) || kind.is_empty() || kind.contains(':') {
            return None;
        }
        let kind = match kind {
            "802-11-wireless" | "wifi" => "wifi",
            "wireguard" | "vpn" => "vpn",
            _ => continue,
        };
        rows.insert((id.to_ascii_lowercase(), kind.into()));
    }
    Some(rows)
}

fn minutes(raw: &str) -> Option<u32> {
    raw.parse::<u32>().ok().filter(|n| (1..=1440).contains(n))
}

fn bt(st: &State, target: &str, phone: bool) -> Option<bool> {
    st.bt.observed.then(|| {
        st.bt.present
            && st.bt.powered
            && st.bt.devices.iter().any(|d| {
                d.paired
                    && d.connected
                    && (if phone {
                        matches!(d.icon.as_str(), "phone" | "modem")
                    } else {
                        matches!(d.icon.as_str(), "audio-headphones" | "audio-headset")
                    })
                    && (target.is_empty() || target == "*" || d.path == target)
            })
    })
}

pub(crate) fn observe(st: &State, event: &Event) -> Option<Observation> {
    use Event::*;
    let f = &st.flow_when_facts;
    let bit = |b| Some(Observation::Bit(b));
    let counter = |n| Some(Observation::Counter(n));
    match event {
        Login => counter(1),
        Locked | Unlocked => bit(st.locked),
        Woke => counter(f.wake),
        Idle(raw) => f.idle.get(&minutes(raw)?).copied().and_then(bit),
        Active => f.idle.get(&ACTIVE_IDLE_MINUTES).copied().and_then(bit),
        AppOpened(id) | AppClosed(id) | AppFocused(id) | AppBlurred(id) => st
            .wm
            .windows_ready
            .then(|| {
                st.wm.wins.iter().any(|w| {
                    !w.app_id.is_empty()
                        && w.app_id == *id
                        && (!matches!(event, AppFocused(_) | AppBlurred(_)) || w.focused)
                })
            })
            .and_then(bit),
        WorkspaceEnter(which) | WorkspaceLeave(which) => {
            if !st.wm.windows_ready || st.wm.ws.is_empty() {
                return None;
            }
            let target = |w: &crate::wm::Ws| {
                w.name.as_deref() == Some(which.as_str())
                    || (w.name.is_none() && w.idx.to_string() == *which)
            };
            bit(st.wm.ws.iter().any(|w| w.focused && target(w)))
        }
        MonitorAdded(name) | MonitorRemoved(name) => {
            let list = f.monitors.as_ref()?;
            if name.is_empty() || name == "*" {
                counter(if matches!(event, MonitorAdded(_)) {
                    f.monitor_add
                } else {
                    f.monitor_remove
                })
            } else {
                bit(list.contains(name))
            }
        }
        Wallpaper => st
            .config_test
            .is_none()
            .then(|| Observation::Text(st.set.wallpaper.clone())),
        AcOn | AcOff => st.sys.bat.and_then(|b| b.ac).and_then(bit),
        ChargeAbove(p) => st.sys.bat.map(|b| b.pct >= *p).and_then(bit),
        Headset(key) => bt(st, key, false).and_then(bit),
        Phone(key) => bt(st, key, true).and_then(bit),
        Wifi(key) | Vpn(key) => {
            let (rows, at) = f.network.as_ref()?;
            if at.elapsed() >= NET_POLL * 2 || !valid_uuid(key) {
                return None;
            }
            let kind = if matches!(event, Wifi(_)) {
                "wifi"
            } else {
                "vpn"
            };
            bit(rows.contains(&(key.to_ascii_lowercase(), kind.into())))
        }
        MediaPlay => counter(f.media_play),
        MediaPause => counter(f.media_pause),
        MediaTrack => counter(f.media_track),
        Notification(key) => f.notifications.get(key).copied().and_then(counter),
        // Геометрия окна и потеря фокуса не доказывают переход fullscreen.
        FullscreenOn | FullscreenOff | Schedule(_) | BeforeSunset(_) | AfterSunrise(_)
        | Timer(_) | Manual => None,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct IdleWatch(pub(crate) u32);

impl App {
    pub(crate) fn flow_when_sources_sync(&mut self) {
        let mut wanted_idle = BTreeSet::new();
        let mut wanted_notifs = BTreeSet::new();
        let mut network = false;
        for node in self
            .st
            .flow
            .rules
            .iter()
            .filter(|r| r.enabled)
            .flat_map(|r| &r.nodes)
        {
            if let Kind::When(Trigger::Event(event)) = &node.kind {
                match event {
                    Event::Idle(value) => {
                        if let Some(value) = minutes(value) {
                            wanted_idle.insert(value);
                        }
                    }
                    Event::Active => {
                        wanted_idle.insert(ACTIVE_IDLE_MINUTES);
                    }
                    Event::Notification(key) if !key.starts_with("internal:") => {
                        wanted_notifs.insert(key.clone());
                    }
                    Event::Wifi(_) | Event::Vpn(_) => network = true,
                    _ => {}
                }
            }
        }
        // Все наблюдатели этого модуля read-only; во сне и preview не запускаем
        // даже новые запросы состояния сети.
        let allowed =
            !self.st.locked && !self.st.screen_time.suspended && self.st.config_test.is_none();
        let seen = self.output_names().into_iter().collect();
        let f = &mut self.st.flow_when_facts;
        f.set_monitors(seen);
        f.notifications.retain(|key, _| wanted_notifs.contains(key));
        for key in wanted_notifs {
            f.notifications.entry(key).or_insert(0);
        }
        f.poll_network(network && allowed, Instant::now());

        let seat = self.seat.seats().next();
        let seat_changed = self.flow_when_idle_seat != seat;
        if seat_changed || !allowed {
            for (_, note) in std::mem::take(&mut self.flow_when_idles) {
                note.destroy();
            }
            f.idle.clear();
        }
        self.flow_when_idle_seat = seat.clone();
        if !allowed {
            return;
        }
        self.flow_when_idles.retain(|m, note| {
            if wanted_idle.contains(m) {
                true
            } else {
                note.destroy();
                false
            }
        });
        f.idle.retain(|m, _| wanted_idle.contains(m));
        let (Some(notifier), Some(seat)) = (&self.idle, seat) else {
            return;
        };
        for m in wanted_idle {
            self.flow_when_idles.entry(m).or_insert_with(|| {
                f.idle.insert(m, false);
                notifier.get_idle_notification(m * 60_000, &seat, &self.qh, IdleWatch(m))
            });
        }
    }

    pub(crate) fn flow_when_idle_signal(
        &mut self,
        obj: &ExtIdleNotificationV1,
        watch: IdleWatch,
        idle: bool,
    ) {
        if self.flow_when_idles.get(&watch.0) == Some(obj) {
            self.st.flow_when_facts.idle.insert(watch.0, idle);
            self.flow_refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_bootstrap_is_not_a_hotplug() {
        let mut f = Facts::default();
        f.set_monitors(BTreeSet::new());
        assert!(f.monitors.is_none());
        f.set_monitors(BTreeSet::from(["eDP-1".into()]));
        assert_eq!((f.monitor_add, f.monitor_remove), (0, 0));
        f.set_monitors(BTreeSet::from(["HDMI-A-1".into()]));
        assert_eq!((f.monitor_add, f.monitor_remove), (1, 1));
    }
    #[test]
    fn network_empty_has_known_meaning_but_broken_output_is_unknown() {
        assert!(parse_network("").unwrap().is_empty());
        assert!(parse_network("bad:wireguard").is_none());
        let id = "550e8400-e29b-41d4-a716-446655440000";
        let result = parse_network(&format!("{id}:wireguard\n")).unwrap();
        assert!(result.contains(&(id.into(), "vpn".into())));
    }
    #[test]
    fn first_track_and_stop_are_not_pause_or_track_events() {
        let mut f = Facts::default();
        let mut old = crate::media::MediaState {
            inst: "player".into(),
            status: "Playing".into(),
            title: "title".into(),
            ..Default::default()
        };
        f.media(None, &old);
        let mut next = old.clone();
        next.status = "Stopped".into();
        f.media(Some(&old), &next);
        assert_eq!((f.media_play, f.media_pause, f.media_track), (0, 0, 0));
        next.status = "Paused".into();
        next.title = "second".into();
        f.media(Some(&old), &next);
        assert_eq!((f.media_play, f.media_pause, f.media_track), (0, 1, 1));
        old.status = "Paused".into();
        next.status = "Playing".into();
        next.title = old.title.clone();
        f.media(Some(&old), &next);
        assert_eq!((f.media_play, f.media_pause, f.media_track), (1, 1, 1));
    }
}
