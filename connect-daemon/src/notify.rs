// Уведомления по стандарту freedesktop (шелл Hikari, mako, dunst…): одно соединение с шиной на всю
// службу; нажатые кнопки, ответы прямо из уведомления (inline-reply, как у KDE) и закрытия уходят хабу.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

/// что человек сделал с уведомлением
pub enum Did {
    Action(u32, String),
    Reply(u32, String),
    /// закрыто; причина: 1 — истекло, 2 — закрыл человек, 3 — закрыли мы
    Closed(u32, u32),
}

pub struct Notifier {
    conn: Option<Connection>,
    /// умеет ли сервер ответ прямо из уведомления
    pub reply: bool,
    /// сервер читает текст как разметку: текст с телефона экранируем, иначе «<a href>» в нём станет ссылкой
    markup: bool,
}

pub struct Note<'a> {
    pub app: &'a str,
    pub icon: &'a str,
    pub summary: &'a str,
    pub body: &'a str,
    /// (ключ, надпись)
    pub actions: Vec<(String, String)>,
    /// поле ответа с этой подсказкой
    pub reply: Option<String>,
    pub image: Option<String>,
    /// 0 — обычное, 2 — висит, пока не ответят (звонок, сопряжение)
    pub urgency: u8,
    pub replaces: u32,
    pub resident: bool,
}

impl Default for Note<'_> {
    fn default() -> Self {
        Note {
            app: "Hikari Connect",
            icon: "phone",
            summary: "",
            body: "",
            actions: vec![],
            reply: None,
            image: None,
            urgency: 1,
            replaces: 0,
            resident: false,
        }
    }
}

/// текст как текст для сервера с разметкой (спецификация: & < > — сущностями)
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn proxy(c: &Connection) -> Option<Proxy<'_>> {
    Proxy::new(
        c,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .ok()
}

impl Notifier {
    /// соединение и нить, что слушает ответы; нет шины — уведомлений просто не будет
    pub fn start(tx: Sender<crate::hub::Ev>) -> Notifier {
        let Ok(conn) = Connection::session() else {
            return Notifier {
                conn: None,
                reply: false,
                markup: false,
            };
        };
        let caps = proxy(&conn)
            .and_then(|p| p.call_method("GetCapabilities", &()).ok())
            .and_then(|r| r.body().deserialize::<Vec<String>>().ok())
            .unwrap_or_default();
        let (reply, markup) = (
            caps.iter().any(|x| x == "inline-reply"),
            caps.iter().any(|x| x == "body-markup"),
        );
        let c2 = conn.clone();
        let _ = std::thread::Builder::new()
            .name("notify".into())
            .spawn(move || {
                let Some(p) = proxy(&c2) else { return };
                let Ok(sigs) = p.receive_all_signals() else {
                    return;
                };
                for s in sigs {
                    let Some(m) = s.header().member().map(|m| m.to_string()) else {
                        continue;
                    };
                    let ev = match m.as_str() {
                        "ActionInvoked" => s
                            .body()
                            .deserialize::<(u32, String)>()
                            .ok()
                            .map(|(i, k)| Did::Action(i, k)),
                        "NotificationReplied" => s
                            .body()
                            .deserialize::<(u32, String)>()
                            .ok()
                            .map(|(i, t)| Did::Reply(i, t)),
                        "NotificationClosed" => s
                            .body()
                            .deserialize::<(u32, u32)>()
                            .ok()
                            .map(|(i, r)| Did::Closed(i, r)),
                        _ => None,
                    };
                    if let Some(e) = ev {
                        if tx.send(crate::hub::Ev::Did(e)).is_err() {
                            return;
                        }
                    }
                }
            });
        Notifier {
            conn: Some(conn),
            reply,
            markup,
        }
    }

    /// показать (или заменить replaces); id уведомления, 0 — не вышло
    pub fn show(&self, n: &Note) -> u32 {
        let Some(c) = &self.conn else { return 0 };
        let Some(p) = proxy(c) else { return 0 };
        let mut actions: Vec<&str> = n
            .actions
            .iter()
            .flat_map(|(k, v)| [k.as_str(), v.as_str()])
            .collect();
        let mut hints: HashMap<&str, Value> = HashMap::new();
        hints.insert("urgency", Value::from(n.urgency));
        hints.insert("desktop-entry", Value::from("hikari-connect"));
        if n.resident {
            hints.insert("resident", Value::from(true));
        }
        if let Some(i) = &n.image {
            hints.insert("image-path", Value::from(i.as_str()));
        }
        if let Some(r) = &n.reply {
            if self.reply {
                actions.extend(["inline-reply", r.as_str()]);
                hints.insert("x-kde-reply-placeholder-text", Value::from(r.as_str()));
            }
        }
        let expire = if n.urgency >= 2 { 0i32 } else { -1 };
        let body = if self.markup {
            escape(n.body)
        } else {
            n.body.to_string()
        };
        p.call_method(
            "Notify",
            &(
                n.app,
                n.replaces,
                n.icon,
                n.summary,
                body.as_str(),
                actions,
                hints,
                expire,
            ),
        )
        .ok()
        .and_then(|r| r.body().deserialize::<u32>().ok())
        .unwrap_or(0)
    }

    pub fn close(&self, id: u32) {
        if id == 0 {
            return;
        }
        if let Some(p) = self.conn.as_ref().and_then(proxy) {
            let _ = p.call_method("CloseNotification", &(id,));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn body_is_text() {
        assert_eq!(
            super::escape("<a href=\"https://x\">win</a> & more"),
            "&lt;a href=\"https://x\"&gt;win&lt;/a&gt; &amp; more"
        );
    }
}
