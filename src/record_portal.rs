// Захват только через ScreenCast-портал: обычный Wayland screenshot target niri
// не применяет правила block-out-from "screencast". Под umbriel поток даёт его портал: какой это
// монитор, сказано в самом ответе (mapping_id).
use super::record::{Capture, Error, Stop};
use futures_lite::{StreamExt, future};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedFd, OwnedObjectPath, OwnedValue, Value};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAST: &str = "org.freedesktop.portal.ScreenCast";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
/// кто даёт поток: niri сам, у umbriel — его портал
const BACKEND: &str = if crate::features::UMBRIEL {
    "org.freedesktop.impl.portal.desktop.umbriel"
} else {
    "org.gnome.Mutter.ScreenCast"
};
type Dict = HashMap<String, OwnedValue>;
type Options<'a> = HashMap<&'a str, Value<'a>>;

pub(super) struct Portal {
    conn: zbus::Connection,
    session: OwnedObjectPath,
    pub node: u32,
    pub fd: OwnedFd,
    pub restore_token: Option<String>,
}

static COUNTER: AtomicU64 = AtomicU64::new(1);

fn token() -> String {
    format!(
        "hikari_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

async fn proxy<'a>(
    c: &zbus::Connection,
    owner: &'a str,
    path: &'a str,
    iface: &'static str,
) -> zbus::Result<zbus::Proxy<'a>> {
    zbus::proxy::Builder::<zbus::Proxy>::new(c)
        .destination(owner)?
        .path(path)?
        .interface(iface)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
}

async fn close(proxy: &zbus::Proxy<'_>) {
    future::race(
        async {
            let _ = proxy.call::<_, _, ()>("Close", &()).await;
        },
        async {
            async_io::Timer::after(Duration::from_secs(1)).await;
        },
    )
    .await;
}

async fn request<'a, B: serde::Serialize + zbus::zvariant::DynamicType>(
    c: &zbus::Connection,
    p: &zbus::Proxy<'_>,
    method: &str,
    body: &B,
    handle: &str,
    stop: &Stop,
    time: Duration,
) -> Result<Dict, Error> {
    let own = c.unique_name().ok_or(Error::Portal)?.as_str();
    let path = format!(
        "{}/request/{}/{handle}",
        PATH,
        own.trim_start_matches(':').replace('.', "_")
    );
    let req = proxy(c, PORTAL, &path, REQUEST)
        .await
        .map_err(|_| Error::Portal)?;
    // Подписка до вызова: портал может успеть ответить сразу.
    let mut replies = req
        .receive_signal("Response")
        .await
        .map_err(|_| Error::Portal)?;
    let result = future::race(
        async {
            let actual: OwnedObjectPath = p.call(method, body).await.map_err(|_| Error::Portal)?;
            if actual.as_str() != path {
                return Err(Error::Portal);
            }
            let msg = replies.next().await.ok_or(Error::Portal)?;
            let (code, dict) = msg
                .body()
                .deserialize::<(u32, Dict)>()
                .map_err(|_| Error::Portal)?;
            if code == 0 {
                Ok(dict)
            } else if code == 1 {
                Err(Error::Cancelled)
            } else {
                Err(Error::Portal)
            }
        },
        async {
            let until = Instant::now() + time;
            while !stop.requested() && Instant::now() < until {
                async_io::Timer::after(Duration::from_millis(80)).await;
            }
            if stop.requested() {
                Err(Error::Cancelled)
            } else {
                Err(Error::Portal)
            }
        },
    )
    .await;
    if result.is_err() {
        close(&req).await;
    }
    result
}

fn niri_peer() -> Option<(u32, std::os::unix::net::UnixStream)> {
    let socket = std::os::unix::net::UnixStream::connect(std::env::var_os("NIRI_SOCKET")?).ok()?;
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let ok = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (ok == 0 && cred.pid > 0).then_some((cred.pid as u32, socket))
}

fn niri_node(node: u32, name: &str, pid: u32) -> bool {
    let reply = (|| {
        let (actual, mut s) = niri_peer()?;
        if actual != pid {
            return None;
        }
        let limit = Some(Duration::from_millis(450));
        s.set_read_timeout(limit).ok()?;
        s.set_write_timeout(limit).ok()?;
        s.write_all(b"\"Casts\"\n").ok()?;
        let mut line = Vec::new();
        BufReader::new(std::io::Read::take(s, 1_048_576))
            .read_until(b'\n', &mut line)
            .ok()?;
        serde_json::from_slice::<serde_json::Value>(&line).ok()
    })();
    reply
        .as_ref()
        .and_then(|v| v["Ok"]["Casts"].as_array())
        .is_some_and(|casts| {
            casts.iter().any(|c| {
                c["kind"] == "PipeWire"
                    && c["pw_node_id"] == node
                    && c["is_dynamic_target"] == false
                    && c["target"]["Output"]["name"] == name
            })
        })
}

fn pair(d: &Dict, key: &str) -> Option<(i32, i32)> {
    d.get(key)?.try_clone().ok()?.try_into().ok()
}

impl Portal {
    pub async fn open(cap: &Capture, stop: &Stop) -> Result<Self, Error> {
        let conn = zbus::connection::Builder::session()
            .map_err(|_| Error::Portal)?
            .method_timeout(Duration::from_secs(3))
            .build()
            .await
            .map_err(|_| Error::Portal)?;
        let p = proxy(&conn, PORTAL, PATH, CAST)
            .await
            .map_err(|_| Error::Portal)?;
        let d = zbus::fdo::DBusProxy::new(&conn)
            .await
            .map_err(|_| Error::Portal)?;
        let cursor = cap.prefs.cursor_mode();
        // первый вопрос порталу ещё и поднимает его: до ответа имени umbriel на шине может не быть
        let available: u32 = p
            .get_property("AvailableCursorModes")
            .await
            .map_err(|_| if crate::features::UMBRIEL { Error::Backend } else { Error::Cursor })?;
        let name = zbus::names::BusName::try_from(BACKEND).map_err(|_| Error::Backend)?;
        let owner = d.get_name_owner(name).await.map_err(|_| Error::Backend)?;
        let pid = d
            .get_connection_unix_process_id(owner.clone().into())
            .await
            .map_err(|_| Error::Backend)?;
        if !crate::features::UMBRIEL && niri_peer().map(|(p, _)| p) != Some(pid) {
            return Err(Error::Backend);
        }

        if available & cursor == 0 {
            return Err(Error::Cursor);
        }

        // По умолчанию портал каждый раз спрашивает, что показывать.
        let persist = cap.prefs.remember_monitor
            && p.get_property::<u32>("version").await.is_ok_and(|v| v >= 4);
        let create = token();
        let st = token();
        let args: Options<'_> = HashMap::from([
            ("handle_token", Value::from(create.as_str())),
            ("session_handle_token", Value::from(st.as_str())),
        ]);
        let data = request(
            &conn,
            &p,
            "CreateSession",
            &(args,),
            &create,
            stop,
            Duration::from_secs(5),
        )
        .await?;
        // session_handle по историческим причинам приходит строкой, а не object path.
        let s = data.get("session_handle").ok_or(Error::Portal)?;
        let path = <&str>::try_from(s)
            .ok()
            .or_else(|| {
                <&zbus::zvariant::ObjectPath<'_>>::try_from(s)
                    .ok()
                    .map(|o| o.as_str())
            })
            .ok_or(Error::Portal)?;
        let session = OwnedObjectPath::try_from(path.to_owned()).map_err(|_| Error::Portal)?;
        let inner = async {
            let choose = token();
            let mut opts: Options<'_> = HashMap::from([
                ("handle_token", Value::from(choose.as_str())),
                ("types", Value::from(1u32)),
                ("multiple", Value::from(false)),
                ("cursor_mode", Value::from(cursor)),
            ]);
            if persist {
                opts.insert("persist_mode", Value::from(2u32));
                if let Some(token) = crate::record_permission::take(&cap.output.permission_key()) {
                    opts.insert("restore_token", Value::from(token));
                }
            }
            request(
                &conn,
                &p,
                "SelectSources",
                &(&session, opts),
                &choose,
                stop,
                Duration::from_secs(5),
            )
            .await?;

            let start = token();
            let opts: Options<'_> = HashMap::from([("handle_token", Value::from(start.as_str()))]);
            let data = request(
                &conn,
                &p,
                "Start",
                &(&session, "", opts),
                &start,
                stop,
                Duration::from_secs(120),
            )
            .await?;
            let streams: Vec<(u32, Dict)> = data.value("streams").ok_or(Error::WrongMonitor)?;
            let [(node, details)] = streams.as_slice() else {
                return Err(Error::WrongMonitor);
            };
            let node = *node;
            if node == 0
                || details.value::<u32>("source_type") != Some(1)
                || pair(details, "position") != Some(cap.output.pos)
                || pair(details, "size") != Some(cap.output.logical)
                || crate::features::UMBRIEL
                    && details.value::<String>("mapping_id").as_deref() != Some(cap.output.name.as_str())
            {
                return Err(Error::WrongMonitor);
            }

            // Номер узла и целевой монитор должны совпасть с собственным списком
            // PipeWire-трансляций niri. Fallback на wlr не применяет screencast-приватность.
            let until = Instant::now() + Duration::from_secs(2);
            while !crate::features::UMBRIEL && !niri_node(node, &cap.output.name, pid) {
                if stop.requested() {
                    return Err(Error::Cancelled);
                }
                if Instant::now() >= until {
                    return Err(Error::Backend);
                }
                async_io::Timer::after(Duration::from_millis(75)).await;
            }
            let opts = Options::new();
            let fd: OwnedFd = p
                .call("OpenPipeWireRemote", &(&session, opts))
                .await
                .map_err(|_| Error::Portal)?;
            let restore_token = persist.then(|| data.value::<String>("restore_token")).flatten();
            Ok((node, fd, restore_token))
        }
        .await;
        match inner {
            Ok((node, fd, restore_token)) => Ok(Self {
                conn,
                session,
                node,
                fd,
                restore_token,
            }),
            Err(e) => {
                if let Ok(s) = proxy(&conn, PORTAL, session.as_str(), SESSION).await {
                    close(&s).await;
                }
                Err(e)
            }
        }
    }

    pub async fn close(&self) {
        if let Ok(s) = proxy(&self.conn, PORTAL, self.session.as_str(), SESSION).await {
            close(&s).await;
        }
    }
}

trait DictValue {
    fn value<T>(&self, k: &str) -> Option<T>
    where
        T: TryFrom<OwnedValue>;
}
impl DictValue for Dict {
    fn value<T>(&self, k: &str) -> Option<T>
    where
        T: TryFrom<OwnedValue>,
    {
        self.get(k)?.try_clone().ok()?.try_into().ok()
    }
}
