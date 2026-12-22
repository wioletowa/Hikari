//! Наблюдения для автоматизации: всё только читается, ничего в системе не меняется.
//! Простой — по ext-idle-notify, сеть — опросом nmcli в своей нити, остальное — из
//! состояния шелла.
use crate::app::{App, State};
use crate::flow::Trigger;
use crate::flow_when::{Cond, Event};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read};
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::ExtIdleNotificationV1;

const NET_POLL: Duration = Duration::from_secs(8);
const NET_DEADLINE: Duration = Duration::from_secs(3);
type Networks = BTreeSet<(String, String)>;

#[derive(Default)]
pub(crate) struct Facts {
    wake: u64,
    unlocks: u64,
    was_locked: bool,
    ac: Option<bool>,
    ac_in: u64,
    monitors: Option<BTreeSet<String>>,
    monitor_add: u64,
    idle: BTreeMap<u16, bool>,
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

    fn set_locked(&mut self, locked: bool) {
        if self.was_locked && !locked {
            self.unlocks = self.unlocks.wrapping_add(1);
        }
        self.was_locked = locked;
    }

    fn set_ac(&mut self, ac: Option<bool>) {
        if self.ac == Some(false) && ac == Some(true) {
            self.ac_in = self.ac_in.wrapping_add(1);
        }
        if ac.is_some() {
            self.ac = ac;
        }
    }

    fn set_monitors(&mut self, seen: BTreeSet<String>) {
        if let Some(old) = &self.monitors {
            if seen.difference(old).next().is_some() {
                self.monitor_add = self.monitor_add.wrapping_add(1);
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

fn headphones(st: &crate::net::BtState) -> Option<bool> {
    st.observed.then(|| {
        st.present
            && st.powered
            && st.devices.iter().any(|d| {
                d.connected && matches!(d.icon.as_str(), "audio-headphones" | "audio-headset")
            })
    })
}

fn game_terms(set: &crate::config::Settings) -> impl Iterator<Item = &str> {
    set.game_apps
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty() && *s != "*")
}

pub(crate) fn has_games(set: &crate::config::Settings) -> bool {
    game_terms(set).next().is_some() || set.game_desktops.iter().any(|id| !id.is_empty())
}

fn game_open(set: &crate::config::Settings, apps: &[crate::icons::App], windows: &[crate::wm::Win]) -> bool {
    windows.iter().map(|w| w.app_id.as_str()).filter(|id| !id.is_empty()).any(|app_id| {
        game_terms(set).any(|rule| match rule.strip_suffix('*') {
            Some(prefix) => app_id.starts_with(prefix),
            None => rule == app_id,
        }) || set.game_desktops.iter().any(|id| id.eq_ignore_ascii_case(app_id))
            || (!set.game_desktops.is_empty()
                && apps.iter().any(|app| {
                    app.wm_class.eq_ignore_ascii_case(app_id) && set.game_desktops.contains(&app.id)
                }))
    })
}

/// Окно принадлежит программе с файлом .desktop `id`: по app_id, StartupWMClass или
/// последней части обратного имени (org.telegram.desktop ↔ telegram-desktop не угадываем).
pub(crate) fn window_of(apps: &[crate::icons::App], id: &str, app_id: &str) -> bool {
    !app_id.is_empty()
        && (app_id.eq_ignore_ascii_case(id)
            || apps.iter().any(|a| a.id == id && !a.wm_class.is_empty() && a.wm_class.eq_ignore_ascii_case(app_id))
            || id.rsplit('.').next().is_some_and(|tail| tail.eq_ignore_ascii_case(app_id)))
}

/// Верно ли состояние сейчас; None — нет данных (датчик молчит, компоновщик не сообщает).
pub(crate) fn cond(st: &State, c: &Cond, clock: Option<&crate::flow_time::Clock>) -> Option<bool> {
    let f = &st.flow_when_facts;
    let bat = st.sys.bat;
    let windows = (crate::features::NIRI || crate::features::UMBRIEL) && st.wm.windows_ready;
    match c {
        Cond::Time { from, to, days } => {
            let c = clock?;
            Some(crate::flow_when::in_range(*from, *to, *days, c.dow, c.minute))
        }
        Cond::Dark => crate::flow_time::dark(st),
        Cond::Game => (crate::features::NIRI && st.wm.windows_ready)
            .then(|| game_open(st.runtime_settings(), &st.apps, &st.wm.wins)),
        Cond::Fullscreen => (crate::features::NIRI && st.wm.windows_ready).then_some(st.game.fullscreen),
        Cond::App { app } => windows.then(|| st.wm.wins.iter().any(|w| window_of(&st.apps, app, &w.app_id))),
        Cond::Headphones => headphones(&st.bt),
        Cond::Wifi { uuid, .. } => {
            let (rows, at) = f.network.as_ref()?;
            (at.elapsed() < NET_POLL * 3).then(|| rows.contains(&(uuid.to_ascii_lowercase(), "wifi".into())))
        }
        Cond::OnBattery => bat.and_then(|b| b.ac).map(|ac| !ac),
        Cond::OnPower => bat.and_then(|b| b.ac),
        Cond::BatteryBelow { pct } => bat.map(|b| b.pct < *pct),
        Cond::Sharing => {
            if st.flow_recording() {
                Some(true)
            } else {
                st.wm.cast_known.then_some(st.wm.casting)
            }
        }
        Cond::Idle { min } => f.idle.get(min).copied(),
        Cond::Music => Some(!st.media.inst.is_empty() && st.media.status == "Playing"),
    }
}

/// Событие как счётчик или номер минуты: изменилось и не 0 — произошло.
pub(crate) fn event(st: &State, e: &Event, clock: Option<&crate::flow_time::Clock>) -> Option<u64> {
    let f = &st.flow_when_facts;
    match e {
        Event::Unlocked => Some(f.unlocks),
        Event::Woke => Some(f.wake),
        Event::At { at, days } => Some(clock?.token(*at, *days)),
        Event::Sunset { before } => crate::flow_time::sun_token(st, clock?, false, *before),
        Event::Sunrise { after } => crate::flow_time::sun_token(st, clock?, true, *after),
        Event::PowerIn => f.ac.map(|_| f.ac_in),
        Event::Monitor => f.monitors.as_ref().map(|_| f.monitor_add),
        Event::Login | Event::Manual => None,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct IdleWatch(pub(crate) u16);

impl App {
    pub(crate) fn flow_when_sources_sync(&mut self) {
        let mut wanted_idle = BTreeSet::new();
        let mut network = false;
        for r in self.st.flow.rules.iter().filter(|r| r.enabled) {
            let when = match &r.when {
                Trigger::State(c) => Some(c),
                Trigger::Event(_) => None,
            };
            for c in when.into_iter().chain(&r.only) {
                match c {
                    Cond::Idle { min } => {
                        wanted_idle.insert(*min);
                    }
                    Cond::Wifi { .. } => network = true,
                    _ => {}
                }
            }
        }
        let allowed = !self.st.locked && !self.st.screen_time.suspended && self.st.config_test.is_none();
        let seen = self.output_names().into_iter().collect();
        let (locked, ac) = (self.st.locked, self.st.sys.bat.and_then(|b| b.ac));
        let f = &mut self.st.flow_when_facts;
        f.set_monitors(seen);
        f.set_locked(locked);
        f.set_ac(ac);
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
                notifier.get_idle_notification(u32::from(m) * 60_000, &seat, &self.qh, IdleWatch(m))
            });
        }
    }

    pub(crate) fn flow_when_idle_signal(&mut self, obj: &ExtIdleNotificationV1, watch: IdleWatch, idle: bool) {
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
        assert_eq!(f.monitor_add, 0);
        f.set_monitors(BTreeSet::from(["HDMI-A-1".into()]));
        assert_eq!(f.monitor_add, 1);
    }

    #[test]
    fn unlock_and_plug_count_transitions_only() {
        let mut f = Facts::default();
        f.set_locked(false);
        f.set_ac(Some(true));
        assert_eq!((f.unlocks, f.ac_in), (0, 0));
        f.set_locked(true);
        f.set_locked(false);
        f.set_ac(Some(false));
        f.set_ac(None);
        f.set_ac(Some(true));
        assert_eq!((f.unlocks, f.ac_in), (1, 1));
    }

    #[test]
    fn network_empty_has_known_meaning_but_broken_output_is_unknown() {
        assert!(parse_network("").unwrap().is_empty());
        assert!(parse_network("bad:wireguard").is_none());
        let id = "550e8400-e29b-41d4-a716-446655440000";
        let result = parse_network(&format!("{id}:802-11-wireless\n")).unwrap();
        assert!(result.contains(&(id.into(), "wifi".into())));
    }

    #[test]
    fn windows_match_desktop_ids() {
        let apps = vec![crate::icons::App { id: "org.kde.kate".into(), wm_class: "kate".into(), ..Default::default() }];
        assert!(window_of(&apps, "org.kde.kate", "org.kde.kate"));
        assert!(window_of(&apps, "org.kde.kate", "kate"));
        assert!(window_of(&[], "firefox", "firefox"));
        assert!(!window_of(&apps, "org.kde.kate", ""));
        assert!(!window_of(&apps, "org.kde.kate", "konsole"));
    }
}
