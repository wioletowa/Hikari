//! Optional power-profiles-daemon leases; never writes the user's ActiveProfile.
//!
//! The compositor thread supplies the single winning demand (power-saver before performance)
//! and reads status. A single worker owns a dedicated D-Bus sender, and closes it even when a
//! reply is lost. No activation, external commands, authentication UI or persistent writes.
//! See https://upower.pages.freedesktop.org/power-profiles-daemon/gdbus-org.freedesktop.UPower.PowerProfiles.html

use async_channel::{Receiver, Sender};
use async_io::Timer;
use futures_lite::{future, StreamExt};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::{
    connection::Builder,
    fdo::{DBusProxy, NameOwnerChangedStream},
    names::{BusName, OwnedUniqueName},
    proxy::{CacheProperties, MethodFlags, SignalStream},
    zvariant::OwnedValue,
    Connection, Proxy,
};

const MODERN: Endpoint = Endpoint {
    name: "org.freedesktop.UPower.PowerProfiles",
    path: "/org/freedesktop/UPower/PowerProfiles",
};
const LEGACY: Endpoint = Endpoint {
    name: "net.hadess.PowerProfiles",
    path: "/net/hadess/PowerProfiles",
};
const REASON: &str = "Hikari Flow temporary power profile";
const APP_ID: &str = "hikari";
const TIMEOUT: Duration = Duration::from_secs(2);
const STABILIZE: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Profile {
    PowerSaver,
    Performance,
}

impl Profile {
    fn wire(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Performance => "performance",
        }
    }

    /// The caller aggregates across all matching rules; duplicates share one lease.
    pub(crate) fn winner(power_saver: bool, performance: bool) -> Option<Self> {
        if power_saver {
            Some(Self::PowerSaver)
        } else if performance {
            Some(Self::Performance)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Error {
    DaemonUnavailable,
    UnexpectedOwner,
    UnsupportedApi,
    UnsupportedProfile,
    PermissionDenied,
    ServiceLost,
    Timeout,
    HoldFailed,
    ReleaseFailed,
    WorkerUnavailable,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Status {
    #[default]
    Idle,
    Pending,
    /// The daemon confirmed this request, not necessarily the effective profile (other apps
    /// can hold power-saver, and the daemon can degrade performance).
    Held(Profile),
    UserOverride,
    Failed(Error),
}

impl Status {
    pub(crate) fn message(self) -> Option<&'static str> {
        let (ru, en) = match self {
            Self::Idle => return None,
            Self::Pending => (
                "Ожидаем службу профилей питания",
                "Waiting for the power profile service",
            ),
            Self::Held(_) => ("Временный профиль запрошен", "Temporary profile requested"),
            Self::UserOverride => (
                "Профиль изменён вручную. Flow не перезапишет его",
                "Profile changed manually. Flow will not override it",
            ),
            Self::Failed(error) => match error {
                Error::DaemonUnavailable => (
                    "Служба профилей питания не запущена",
                    "The power profile service is not running",
                ),
                Error::UnexpectedOwner => (
                    "Не удалось подтвердить системную службу питания",
                    "Could not verify the system power profile service",
                ),
                Error::UnsupportedApi => (
                    "Служба не поддерживает временные профили",
                    "The service does not support temporary profiles",
                ),
                Error::UnsupportedProfile => (
                    "Выбранный профиль питания недоступен",
                    "The requested power profile is unavailable",
                ),
                Error::PermissionDenied => (
                    "Служба не разрешила временный профиль",
                    "The service denied the temporary profile",
                ),
                Error::ServiceLost => (
                    "Служба профилей питания отключилась",
                    "The power profile service disconnected",
                ),
                Error::Timeout => (
                    "Служба профилей питания не ответила вовремя",
                    "The power profile service timed out",
                ),
                Error::HoldFailed => (
                    "Не удалось запросить временный профиль",
                    "Could not request the temporary profile",
                ),
                Error::ReleaseFailed => (
                    "Служба не подтвердила снятие временного профиля",
                    "The service did not acknowledge release of the temporary profile",
                ),
                Error::WorkerUnavailable => (
                    "Не удалось запустить управление профилями",
                    "Could not start power profile management",
                ),
            },
        };
        Some(crate::i18n::select(ru, en))
    }
}

#[derive(Clone, Copy, Default)]
struct Request {
    revision: u64,
    episode: u64,
    profile: Option<Profile>,
    suspended: bool,
}
#[derive(Default)]
struct Mailbox {
    request: Request,
    status: Status,
}
type Shared = Arc<Mutex<Mailbox>>;

enum Bus {
    System,
    #[cfg(test)]
    Private(zbus::Address),
}
impl Bus {
    async fn connect(&self) -> Result<Connection, Error> {
        let builder = match self {
            Self::System => Builder::system(),
            #[cfg(test)]
            Self::Private(address) => Builder::address(address.clone()),
        }
        .map_err(|_| Error::DaemonUnavailable)?;
        builder.build().await.map_err(|_| Error::DaemonUnavailable)
    }
}

/// No socket is opened and no worker allocated until the first live demand.
pub(crate) struct PowerHolds {
    mail: Shared,
    wake: Sender<()>,
    start: Option<(Bus, Receiver<()>)>,
}

impl PowerHolds {
    pub(crate) fn system() -> Self {
        Self::new(Bus::System)
    }

    fn new(bus: Bus) -> Self {
        let (wake, rx) = async_channel::bounded(1);
        Self {
            mail: Arc::default(),
            wake,
            start: Some((bus, rx)),
        }
    }

    pub(crate) fn status(&self) -> Status {
        self.mail.lock().unwrap().status
    }

    pub(crate) fn set_desired(&mut self, profile: Option<Profile>) {
        {
            let mut mail = self.mail.lock().unwrap();
            if mail.request.profile == profile {
                return;
            }
            if mail.request.profile.is_none() && profile.is_some() {
                mail.request.episode = mail.request.episode.wrapping_add(1);
            }
            mail.request.revision = mail.request.revision.wrapping_add(1);
            mail.request.profile = profile;
            if self.start.is_some() && (mail.request.suspended || profile.is_none()) {
                return;
            }
            mail.status = Status::Pending;
        }
        self.wake_worker();
    }

    /// Drop any lease while locked, without treating locking as the end of a rule.
    /// A manual override stays effective after unlock until the real demand ends.
    pub(crate) fn set_suspended(&mut self, suspended: bool) {
        {
            let mut mail = self.mail.lock().unwrap();
            if mail.request.suspended == suspended {
                return;
            }
            mail.request.suspended = suspended;
            if mail.request.profile.is_none() {
                return;
            }
            mail.request.revision = mail.request.revision.wrapping_add(1);
            if suspended && self.start.is_some() {
                return;
            }
            mail.status = Status::Pending;
        }
        self.wake_worker();
    }

    fn wake_worker(&mut self) {
        if let Some((bus, rx)) = self.start.take() {
            let mail = Arc::clone(&self.mail);
            if std::thread::Builder::new()
                .name("hikari-flow-power".into())
                .spawn(move || {
                    async_io::block_on(work(bus, &mail, rx));
                })
                .is_err()
            {
                self.mail.lock().unwrap().status = Status::Failed(Error::WorkerUnavailable);
                return;
            }
        }
        if let Err(async_channel::TrySendError::Closed(_)) = self.wake.try_send(()) {
            self.mail.lock().unwrap().status = Status::Failed(Error::WorkerUnavailable);
        }
    }
}

fn current(mail: &Shared) -> Request {
    mail.lock().unwrap().request
}

fn publish(mail: &Shared, request: Request, status: Status) {
    let mut mail = mail.lock().unwrap();
    if mail.request.revision == request.revision {
        mail.status = status;
    }
}

async fn changed(mail: &Shared, wake: &Receiver<()>, request: Request) {
    while current(mail).revision == request.revision && wake.recv().await.is_ok() {}
}

async fn deadline<T>(task: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
    future::race(task, async {
        Timer::after(TIMEOUT).await;
        Err(Error::Timeout)
    })
    .await
}

async fn close(conn: Connection) -> Result<(), Error> {
    deadline(async { conn.close().await.map_err(|_| Error::ReleaseFailed) }).await
}

#[derive(Clone, Copy)]
struct Endpoint {
    name: &'static str,
    path: &'static str,
}

fn supports_leases(xml: &str, name: &str) -> bool {
    if xml.len() > 64 * 1024 {
        return false;
    }
    // D-Bus introspection often includes the external DOCTYPE. Remove only the
    // declaration, not an internal subset; roxmltree then keeps DTDs disabled.
    let mut xml = xml.trim_start();
    if xml.starts_with("<?xml ") {
        let Some((_, rest)) = xml.split_once("?>") else {
            return false;
        };
        xml = rest.trim_start();
    }
    if xml.starts_with("<!DOCTYPE node ") {
        let Some((declaration, rest)) = xml.split_once('>') else {
            return false;
        };
        if declaration[1..].contains(['[', '<']) {
            return false;
        }
        xml = rest.trim_start();
    }
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return false;
    };
    let Some(iface) = doc
        .root_element()
        .children()
        .find(|node| node.has_tag_name("interface") && node.attribute("name") == Some(name))
    else {
        return false;
    };
    let args = |kind, member, expect: &[(&str, &str)]| {
        let mut members = iface
            .children()
            .filter(|node| node.has_tag_name(kind) && node.attribute("name") == Some(member));
        members.next().is_some_and(|node| {
            node.children()
                .filter(|arg| arg.has_tag_name("arg"))
                .map(|arg| {
                    (
                        arg.attribute("type").unwrap_or(""),
                        arg.attribute("direction").unwrap_or("in"),
                    )
                })
                .eq(expect.iter().copied())
        }) && members.next().is_none()
    };
    args(
        "method",
        "HoldProfile",
        &[("s", "in"), ("s", "in"), ("s", "in"), ("u", "out")],
    ) && args("method", "ReleaseProfile", &[("u", "in")])
        && args("signal", "ProfileReleased", &[("u", "in")])
}

struct Lease {
    conn: Connection,
    proxy: Proxy<'static>,
    released: SignalStream<'static>,
    owner_changed: NameOwnerChangedStream,
    cookie: u32,
}

fn wire_error(error: zbus::Error) -> Error {
    match error {
        zbus::Error::MethodError(name, ..) => match name.as_str() {
            "org.freedesktop.DBus.Error.AccessDenied"
            | "org.freedesktop.DBus.Error.AuthFailed"
            | "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired" => {
                Error::PermissionDenied
            }
            "org.freedesktop.DBus.Error.UnknownInterface"
            | "org.freedesktop.DBus.Error.UnknownMethod"
            | "org.freedesktop.DBus.Error.UnknownObject"
            | "org.freedesktop.DBus.Error.UnknownProperty"
            | "org.freedesktop.DBus.Error.NotSupported" => Error::UnsupportedApi,
            "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner"
            | "org.freedesktop.DBus.Error.Disconnected" => Error::ServiceLost,
            _ => Error::HoldFailed,
        },
        _ => Error::HoldFailed,
    }
}

async fn proxy(
    conn: &Connection,
    owner: &OwnedUniqueName,
    endpoint: Endpoint,
    interface: &'static str,
) -> Result<Proxy<'static>, Error> {
    zbus::proxy::Builder::new(conn)
        .destination(BusName::from(owner.clone()))
        .map_err(wire_error)?
        .path(endpoint.path)
        .map_err(wire_error)?
        .interface(interface)
        .map_err(wire_error)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(wire_error)
}

impl Lease {
    async fn acquire(conn: &Connection, bus: &Bus, profile: Profile) -> Result<Self, Error> {
        let dbus = DBusProxy::new(conn).await.map_err(wire_error)?;
        let mut found = None;
        for endpoint in [MODERN, LEGACY] {
            let name = BusName::try_from(endpoint.name).expect("constant D-Bus name");
            match dbus.get_name_owner(name.clone()).await {
                Ok(owner) => {
                    found = Some((endpoint, name, owner));
                    break;
                }
                Err(zbus::fdo::Error::NameHasNoOwner(_)) => {}
                Err(_) => return Err(Error::DaemonUnavailable),
            }
        }
        let (endpoint, name, owner) = found.ok_or(Error::DaemonUnavailable)?;
        if matches!(bus, Bus::System)
            && !matches!(
                dbus.get_connection_unix_user(BusName::from(owner.clone()))
                    .await,
                Ok(0)
            )
        {
            return Err(Error::UnexpectedOwner);
        }
        // Pin every subsequent method and exact release signal to this unique sender.
        let owner_changed = dbus
            .receive_name_owner_changed_with_args(&[(0, endpoint.name)])
            .await
            .map_err(wire_error)?;
        let introspect = proxy(
            conn,
            &owner,
            endpoint,
            "org.freedesktop.DBus.Introspectable",
        )
        .await?;
        let xml: String = introspect
            .call_with_flags("Introspect", MethodFlags::NoAutoStart.into(), &())
            .await
            .map_err(wire_error)?
            .ok_or(Error::UnsupportedApi)?;
        if !supports_leases(&xml, endpoint.name) {
            return Err(Error::UnsupportedApi);
        }
        let props = proxy(conn, &owner, endpoint, "org.freedesktop.DBus.Properties").await?;
        let value: OwnedValue = props
            .call_with_flags(
                "Get",
                MethodFlags::NoAutoStart.into(),
                &(endpoint.name, "Profiles"),
            )
            .await
            .map_err(wire_error)?
            .ok_or(Error::UnsupportedApi)?;
        let profiles: Vec<HashMap<String, OwnedValue>> =
            value.try_into().map_err(|_| Error::UnsupportedApi)?;
        if !profiles.iter().any(|entry| {
            entry.get("Profile").and_then(|v| <&str>::try_from(v).ok()) == Some(profile.wire())
        }) {
            return Err(Error::UnsupportedProfile);
        }
        let proxy = proxy(conn, &owner, endpoint, endpoint.name).await?;
        let released = proxy
            .receive_signal("ProfileReleased")
            .await
            .map_err(wire_error)?;
        if !matches!(dbus.get_name_owner(name).await, Ok(current) if current == owner) {
            return Err(Error::ServiceLost);
        }
        let cookie = proxy
            .call_with_flags(
                "HoldProfile",
                MethodFlags::NoAutoStart.into(),
                &(profile.wire(), REASON, APP_ID),
            )
            .await
            .map_err(wire_error)?
            .ok_or(Error::UnsupportedApi)?;
        Ok(Self {
            conn: conn.clone(),
            proxy,
            released,
            owner_changed,
            cookie,
        })
    }

    async fn event(&mut self) -> Status {
        future::or(
            async {
                while let Some(signal) = self.released.next().await {
                    if signal.body().deserialize::<u32>().ok() == Some(self.cookie) {
                        return Status::UserOverride;
                    }
                }
                Status::Failed(Error::ServiceLost)
            },
            async {
                let _ = self.owner_changed.next().await;
                Status::Failed(Error::ServiceLost)
            },
        )
        .await
    }

    async fn release(mut self) -> Result<Release, Error> {
        let released = deadline(async {
            let reply: Option<()> = self
                .proxy
                .call_with_flags(
                    "ReleaseProfile",
                    MethodFlags::NoAutoStart.into(),
                    &(self.cookie,),
                )
                .await
                .map_err(wire_error)?;
            reply.ok_or(Error::ReleaseFailed)
        })
        .await;
        // Modern daemons may emit ProfileReleased on a successful ReleaseProfile too.
        // On an error only, an authenticated signal means a manual switch won the race.
        let manual = released.is_err()
            && future::poll_once(self.event()).await == Some(Status::UserOverride);
        close(self.conn).await?;
        if manual {
            Ok(Release::Manual)
        } else {
            released
                .map(|()| Release::Done)
                .map_err(|_| Error::ReleaseFailed)
        }
    }
}

enum Release {
    Done,
    Manual,
}

enum Acquisition {
    Finished(Result<Lease, Error>),
    Superseded,
}

async fn work(bus: Bus, mail: &Shared, wake: Receiver<()>) {
    let mut request = Request::default();
    let mut lease: Option<Lease> = None;
    let mut manual_episode = None;
    loop {
        if wake.is_closed() {
            if let Some(lease) = lease.take() {
                let _ = lease.release().await;
            }
            break;
        }
        let next = current(mail);
        if next.revision != request.revision {
            let previous = request;
            request = next;
            if let Some(mut old) = lease.take() {
                // A manual release already queued wins over a simultaneous change of demand.
                if let Some(event) = future::poll_once(old.event()).await {
                    let _ = close(old.conn).await;
                    if event == Status::UserOverride {
                        manual_episode = Some(previous.episode);
                    }
                } else {
                    match old.release().await {
                        Ok(Release::Done) => {}
                        Ok(Release::Manual) => manual_episode = Some(previous.episode),
                        Err(err) => {
                            publish(mail, request, Status::Failed(err));
                            continue;
                        }
                    }
                }
            }
            if request.suspended {
                publish(mail, request, Status::Idle);
                continue;
            }
            let Some(profile) = request.profile else {
                publish(mail, request, Status::Idle);
                continue;
            };
            if manual_episode == Some(request.episode) {
                publish(mail, request, Status::UserOverride);
                continue;
            }
            // Drop old holds immediately, but do not negotiate a new one for very brief
            // trigger changes. A failed operation is not retried until demand changes again.
            let stable = future::or(
                async {
                    changed(mail, &wake, request).await;
                    false
                },
                async {
                    Timer::after(STABILIZE).await;
                    true
                },
            )
            .await;
            if !stable || current(mail).revision != request.revision || wake.is_closed() {
                continue;
            }
            let conn = match deadline(bus.connect()).await {
                Ok(conn) => conn,
                Err(err) => {
                    publish(mail, request, Status::Failed(err));
                    continue;
                }
            };
            let acquired = future::or(
                async {
                    changed(mail, &wake, request).await;
                    Acquisition::Superseded
                },
                async {
                    Acquisition::Finished(deadline(Lease::acquire(&conn, &bus, profile)).await)
                },
            )
            .await;
            match acquired {
                Acquisition::Finished(Ok(held)) => {
                    lease = Some(held);
                    publish(mail, request, Status::Held(profile));
                }
                Acquisition::Finished(Err(err)) => {
                    // In particular a timeout may happen after HoldProfile took effect.
                    let _ = close(conn).await;
                    publish(mail, request, Status::Failed(err));
                }
                Acquisition::Superseded => {
                    let _ = close(conn).await;
                }
            }
            continue;
        }
        if let Some(active) = &mut lease {
            let event = future::or(async { Some(active.event().await) }, async {
                changed(mail, &wake, request).await;
                None
            })
            .await;
            if let Some(status) = event {
                let active = lease.take().expect("active lease");
                let _ = close(active.conn).await;
                if status == Status::UserOverride {
                    manual_episode = Some(request.episode);
                }
                publish(mail, request, status);
            }
        } else {
            changed(mail, &wake, request).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;
    use zbus::{message, object_server::SignalEmitter, zvariant::Value};

    #[derive(Debug, Clone)]
    enum Call {
        Hold(Profile, String, u32),
        Release(u32),
    }

    #[derive(Default)]
    struct Observed {
        calls: Mutex<Vec<Call>>,
        denied: AtomicBool,
        failed_release: AtomicBool,
        slow_hold: AtomicBool,
    }

    struct Mock {
        both_profiles: bool,
        observed: Arc<Observed>,
    }

    #[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
    impl Mock {
        #[zbus(property)]
        fn profiles(&self) -> Vec<HashMap<String, Value<'static>>> {
            let mut profiles = vec![
                HashMap::from([("Profile".into(), Value::from("power-saver"))]),
                HashMap::from([("Profile".into(), Value::from("balanced"))]),
            ];
            if self.both_profiles {
                profiles.push(HashMap::from([(
                    "Profile".into(),
                    Value::from("performance"),
                )]));
            }
            profiles
        }

        async fn hold_profile(
            &self,
            profile: &str,
            reason: &str,
            application_id: &str,
            #[zbus(header)] header: message::Header<'_>,
        ) -> zbus::fdo::Result<u32> {
            assert_eq!(reason, REASON);
            assert_eq!(application_id, APP_ID);
            assert!(!header
                .primary()
                .flags()
                .contains(message::Flags::AllowInteractiveAuth));
            assert!(header
                .primary()
                .flags()
                .contains(message::Flags::NoAutoStart));
            let profile = match profile {
                "power-saver" => Profile::PowerSaver,
                "performance" => Profile::Performance,
                _ => panic!("unexpected profile"),
            };
            let cookie;
            {
                let mut calls = self.observed.calls.lock().unwrap();
                cookie = (calls.len() + 1) as u32;
                calls.push(Call::Hold(
                    profile,
                    header
                        .sender()
                        .expect("private client sender")
                        .as_str()
                        .into(),
                    cookie,
                ));
            }
            if self.observed.denied.load(Ordering::Relaxed) {
                return Err(zbus::fdo::Error::AccessDenied("private mock".into()));
            }
            if self.observed.slow_hold.load(Ordering::Relaxed) {
                // Model a daemon that installed a hold but fails to return its cookie on time.
                Timer::after(TIMEOUT * 2).await;
            }
            Ok(cookie)
        }

        fn release_profile(&self, cookie: u32) -> zbus::fdo::Result<()> {
            self.observed
                .calls
                .lock()
                .unwrap()
                .push(Call::Release(cookie));
            if self.observed.failed_release.load(Ordering::Relaxed) {
                Err(zbus::fdo::Error::Failed(
                    "private mock release error".into(),
                ))
            } else {
                Ok(())
            }
        }

        #[zbus(signal)]
        async fn profile_released(ctxt: &SignalEmitter<'_>, cookie: u32) -> zbus::Result<()>;
    }

    struct TestBus {
        address: zbus::Address,
        daemon: Child,
        _tmp: tempfile::TempDir,
    }

    impl TestBus {
        fn start() -> TestBus {
            let tmp = tempfile::Builder::new().prefix("ppd-").tempdir().unwrap();
            let socket = format!("unix:path={}/bus", tmp.path().display());
            let mut daemon = Command::new("dbus-daemon")
                .env_clear()
                .arg("--session")
                .arg("--nofork")
                .arg("--nopidfile")
                .arg("--print-address=1")
                .arg(format!("--address={socket}"))
                .stdout(Stdio::piped())
                .spawn()
                .expect("install dbus-daemon to run the private power profile tests");
            let mut output = String::new();
            let read = BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut output);
            if read.is_err() || !output.starts_with(&socket) {
                let _ = daemon.kill();
                let _ = daemon.wait();
                panic!("could not start isolated dbus-daemon");
            }
            Self {
                address: output.trim().parse().expect("private address"),
                daemon,
                _tmp: tmp,
            }
        }

        fn mock(&self, both_profiles: bool) -> (Connection, Arc<Observed>) {
            let observed = Arc::new(Observed::default());
            let conn = async_io::block_on(
                Builder::address(self.address.clone())
                    .unwrap()
                    .name(MODERN.name)
                    .unwrap()
                    .serve_at(
                        MODERN.path,
                        Mock {
                            both_profiles,
                            observed: Arc::clone(&observed),
                        },
                    )
                    .unwrap()
                    .build(),
            )
            .unwrap();
            (conn, observed)
        }

        fn client(&self) -> PowerHolds {
            PowerHolds::new(Bus::Private(self.address.clone()))
        }

        fn has_owner(&self, conn: &Connection, sender: &str) -> bool {
            async_io::block_on(async {
                DBusProxy::new(conn)
                    .await
                    .unwrap()
                    .name_has_owner(BusName::try_from(sender).unwrap())
                    .await
                    .unwrap()
            })
        }
    }

    impl Drop for TestBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    fn wait(predicate: impl Fn() -> bool) {
        let start = Instant::now();
        while !predicate() {
            assert!(start.elapsed() < TIMEOUT * 2, "private fixture timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn expect(client: &PowerHolds, status: Status) {
        wait(|| client.status() == status);
    }

    fn first_hold(observed: &Observed) -> (Profile, String, u32) {
        match &observed.calls.lock().unwrap()[0] {
            Call::Hold(profile, owner, cookie) => (*profile, owner.clone(), *cookie),
            Call::Release(_) => panic!("release before hold"),
        }
    }

    fn send_release(conn: &Connection, owner: &str, cookie: u32) {
        async_io::block_on(async {
            let emitter = SignalEmitter::new(conn, MODERN.path)
                .unwrap()
                .set_destination(BusName::try_from(owner).unwrap());
            Mock::profile_released(&emitter, cookie).await.unwrap();
        });
    }

    #[test]
    fn typed_api_requires_release_signal_and_release_method() {
        let valid = format!(
            r#"<?xml version="1.0"?>
                <!DOCTYPE node PUBLIC "ignored" "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
                <node><interface name="{}">
                  <method name="HoldProfile">
                    <arg type="s"/><arg type="s"/><arg type="s"/><arg type="u" direction="out"/>
                  </method>
                  <method name="ReleaseProfile"><arg type="u"/></method>
                  <signal name="ProfileReleased"><arg type="u"/></signal>
                </interface></node>"#,
            MODERN.name,
        );
        assert!(supports_leases(&valid, MODERN.name));
        assert!(!supports_leases(&valid, LEGACY.name));
        assert!(!supports_leases(
            &valid.replace("ReleaseProfile", "ReleaseWrong"),
            MODERN.name
        ));
        assert!(!supports_leases(
            &valid.replace("ProfileReleased", "ReleasedWrong"),
            MODERN.name
        ));
        assert!(!supports_leases(
            &valid.replace("direction=\"out\"", "direction=\"in\""),
            MODERN.name
        ));
        assert!(!supports_leases(
            &valid.replace("PUBLIC", "[<!ENTITY x 'unsafe'>] PUBLIC"),
            MODERN.name
        ));
    }

    #[test]
    #[ignore = "runs on a private dbus-daemon"]
    fn overlap_one_cookie_and_drop_releases_only_this_sender() {
        let bus = TestBus::start();
        let (mock, observed) = bus.mock(true);
        let mut client = bus.client();
        assert_eq!(client.status(), Status::Idle);
        assert!(observed.calls.lock().unwrap().is_empty());
        client.set_desired(Profile::winner(false, true));
        expect(&client, Status::Held(Profile::Performance));
        let (_, owner, cookie) = first_hold(&observed);
        for _ in 0..100 {
            client.set_desired(Profile::winner(false, true));
        }
        assert_eq!(observed.calls.lock().unwrap().len(), 1);
        assert!(bus.has_owner(&mock, &owner));

        // Two opposing requests use one lease, not two. Power-saver takes priority.
        client.set_desired(Profile::winner(true, true));
        expect(&client, Status::Held(Profile::PowerSaver));
        let (next_owner, next_cookie) = {
            let calls = observed.calls.lock().unwrap();
            assert!(matches!(calls[1], Call::Release(released) if released == cookie));
            match &calls[2] {
                Call::Hold(Profile::PowerSaver, owner, cookie) => (owner.clone(), *cookie),
                _ => panic!("expected new lease after release"),
            }
        };
        assert_ne!(owner, next_owner);
        wait(|| !bus.has_owner(&mock, &owner));
        drop(client);
        wait(|| !bus.has_owner(&mock, &next_owner));
        assert!(matches!(observed.calls.lock().unwrap().as_slice(),
            [Call::Hold(_, _, _), Call::Release(_), Call::Hold(_, _, _), Call::Release(released)]
            if *released == next_cookie));
    }

    #[test]
    #[ignore = "runs on a private dbus-daemon"]
    fn manual_release_ignores_spoof_and_waits_for_all_rules_to_end() {
        let bus = TestBus::start();
        let (mock, observed) = bus.mock(true);
        let mut client = bus.client();
        client.set_desired(Some(Profile::Performance));
        expect(&client, Status::Held(Profile::Performance));
        let (_, owner, cookie) = first_hold(&observed);
        let other =
            async_io::block_on(Builder::address(bus.address.clone()).unwrap().build()).unwrap();
        send_release(&other, &owner, cookie);
        send_release(&mock, &owner, cookie.wrapping_add(1));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(client.status(), Status::Held(Profile::Performance));
        send_release(&mock, &owner, cookie);
        expect(&client, Status::UserOverride);
        wait(|| !bus.has_owner(&mock, &owner));
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::UserOverride);
        assert_eq!(observed.calls.lock().unwrap().len(), 1);
        client.set_desired(None);
        expect(&client, Status::Idle);
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::Held(Profile::PowerSaver));
    }

    #[test]
    #[ignore = "runs on a private dbus-daemon"]
    fn absent_backend_and_profile_report_failure_without_hold() {
        let bus = TestBus::start();
        let mut client = bus.client();
        client.set_desired(Some(Profile::Performance));
        expect(&client, Status::Failed(Error::DaemonUnavailable));
        client.set_desired(None);
        expect(&client, Status::Idle);
        let (_mock, observed) = bus.mock(false);
        client.set_desired(Some(Profile::Performance));
        expect(&client, Status::Failed(Error::UnsupportedProfile));
        assert!(observed.calls.lock().unwrap().is_empty());
    }

    #[test]
    #[ignore = "runs on a private dbus-daemon"]
    fn close_on_policy_error_release_error_timeout_and_inflight_cancel() {
        let bus = TestBus::start();
        let (mock, observed) = bus.mock(true);
        let mut client = bus.client();
        observed.denied.store(true, Ordering::Relaxed);
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::Failed(Error::PermissionDenied));
        let (_, denied_owner, _) = first_hold(&observed);
        wait(|| !bus.has_owner(&mock, &denied_owner));
        client.set_desired(None);
        expect(&client, Status::Idle);

        observed.denied.store(false, Ordering::Relaxed);
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::Held(Profile::PowerSaver));
        let release_owner = match &observed.calls.lock().unwrap()[1] {
            Call::Hold(_, owner, _) => owner.clone(),
            _ => panic!("expected a hold"),
        };
        observed.failed_release.store(true, Ordering::Relaxed);
        client.set_desired(None);
        expect(&client, Status::Failed(Error::ReleaseFailed));
        wait(|| !bus.has_owner(&mock, &release_owner));

        observed.slow_hold.store(true, Ordering::Relaxed);
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::Failed(Error::Timeout));
        let timed_out_owner = match &observed.calls.lock().unwrap()[3] {
            Call::Hold(_, owner, _) => owner.clone(),
            _ => panic!("expected a hold"),
        };
        wait(|| !bus.has_owner(&mock, &timed_out_owner));
        client.set_desired(None);
        expect(&client, Status::Idle);

        client.set_desired(Some(Profile::PowerSaver));
        wait(|| observed.calls.lock().unwrap().len() == 5);
        let superseded_owner = match &observed.calls.lock().unwrap()[4] {
            Call::Hold(_, owner, _) => owner.clone(),
            _ => panic!("expected a hold"),
        };
        client.set_desired(None);
        expect(&client, Status::Idle);
        wait(|| !bus.has_owner(&mock, &superseded_owner));
    }

    #[test]
    #[ignore = "runs on a private dbus-daemon"]
    fn fleeting_demands_are_coalesced_before_contacting_the_provider() {
        let bus = TestBus::start();
        let (_mock, observed) = bus.mock(true);
        let mut client = bus.client();
        for _ in 0..10 {
            client.set_desired(Some(Profile::PowerSaver));
            client.set_desired(Some(Profile::Performance));
            std::thread::sleep(STABILIZE / 10);
            client.set_desired(None);
        }
        expect(&client, Status::Idle);
        assert!(observed.calls.lock().unwrap().is_empty());
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::Held(Profile::PowerSaver));
        assert_eq!(observed.calls.lock().unwrap().len(), 1);
    }

    #[test]
    #[ignore = "runs on a private dbus-daemon"]
    fn lock_releases_without_restoring_over_a_manual_override() {
        let bus = TestBus::start();
        let (mock, observed) = bus.mock(true);
        let mut client = bus.client();
        client.set_suspended(true);
        client.set_desired(Some(Profile::PowerSaver));
        assert_eq!(client.status(), Status::Idle);
        assert!(client.start.is_some());
        assert!(observed.calls.lock().unwrap().is_empty());
        client.set_suspended(false);
        expect(&client, Status::Held(Profile::PowerSaver));
        let (_, owner, cookie) = first_hold(&observed);

        client.set_suspended(true);
        expect(&client, Status::Idle);
        wait(|| !bus.has_owner(&mock, &owner));
        assert!(matches!(observed.calls.lock().unwrap()[1], Call::Release(c) if c == cookie));
        client.set_suspended(false);
        expect(&client, Status::Held(Profile::PowerSaver));
        let (owner, cookie) = match &observed.calls.lock().unwrap()[2] {
            Call::Hold(Profile::PowerSaver, owner, cookie) => (owner.clone(), *cookie),
            _ => panic!("missing lease after unlock"),
        };
        send_release(&mock, &owner, cookie);
        expect(&client, Status::UserOverride);
        client.set_suspended(true);
        expect(&client, Status::Idle);
        client.set_suspended(false);
        expect(&client, Status::UserOverride);
        assert_eq!(observed.calls.lock().unwrap().len(), 3);
    }

    #[test]
    #[ignore = "runs on a private dbus-daemon"]
    fn owner_loss_does_not_transfer_a_cookie_or_retry_on_replacement() {
        let bus = TestBus::start();
        let (original, observed) = bus.mock(true);
        let mut client = bus.client();
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::Held(Profile::PowerSaver));
        let (_, owner, _) = first_hold(&observed);
        async_io::block_on(original.close()).unwrap();
        expect(&client, Status::Failed(Error::ServiceLost));
        let (new, observed) = bus.mock(true);
        wait(|| !bus.has_owner(&new, &owner));
        client.set_desired(Some(Profile::PowerSaver));
        assert!(observed.calls.lock().unwrap().is_empty());
        client.set_desired(None);
        expect(&client, Status::Idle);
        client.set_desired(Some(Profile::PowerSaver));
        expect(&client, Status::Held(Profile::PowerSaver));
        assert_eq!(observed.calls.lock().unwrap().len(), 1);
    }
}
