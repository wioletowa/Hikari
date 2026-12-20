// Уведомления телефона здесь: показываются уведомлением рабочего стола (значок приложения приходит
// отдельной передачей и кладётся в кеш по своему хешу), отвечать можно прямо из уведомления, кнопки
// приложения работают, закрыть — значит смахнуть и на телефоне. Список — во всплывашке шелла.

use crate::hub::{Ev, Hub, PhoneNote, Shown};
use crate::link;
use crate::notify::Note;
use crate::proto::Packet;
use crate::tr;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// сколько уведомлений телефона держать
const KEEP: usize = 50;
/// не больше четырёх одновременных закачек значков уведомлений
const MAX_ICON_JOBS: usize = 4;
static ICON_JOBS: AtomicUsize = AtomicUsize::new(0);

struct IconSlot;
impl IconSlot {
    fn try_take() -> Option<Self> {
        let mut cur = ICON_JOBS.load(Ordering::Relaxed);
        while cur < MAX_ICON_JOBS {
            match ICON_JOBS.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return Some(Self),
                Err(v) => cur = v,
            }
        }
        None
    }
}
impl Drop for IconSlot {
    fn drop(&mut self) {
        ICON_JOBS.fetch_sub(1, Ordering::AcqRel);
    }
}

fn icons_dir() -> PathBuf {
    hikari_px::paths::cache_dir().join("hikari/connect/icons")
}

/// почистить кеш значков при старте: старше 30 дней или больше 32 МБ
pub fn tidy_icons() {
    hikari_px::paths::tidy(&icons_dir(), 30, 32 << 20);
}

fn is_image_bytes(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n")
        || b.starts_with(&[0xff, 0xd8, 0xff])
        || (b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP")
}

fn write_bytes_atomic(to: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let name = to.file_name().and_then(|n| n.to_str()).unwrap_or("icon");
    let tmp = to.with_file_name(format!(".{name}.tmp~{}", std::process::id()));
    let r = std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, to));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

impl Hub {
    pub fn on_note(&mut self, id: &str, p: Packet) {
        let key = p.str("id").to_string();
        if key.is_empty() {
            return;
        }
        if p.bool("isCancel") {
            if let Some(d) = self.devs.get_mut(id) {
                if let Some(i) = d.notes.iter().position(|n| n.key == key) {
                    let n = d.notes.remove(i);
                    self.nt.close(n.shown);
                    self.shown.remove(&n.shown);
                }
            }
            self.dirty = true;
            return;
        }
        if !self.cfg.notifications {
            return;
        }
        let app = p.str("appName").to_string();
        if self
            .cfg
            .mute_apps
            .iter()
            .any(|m| m.eq_ignore_ascii_case(&app))
        {
            return;
        }
        let title = p.str("title").to_string();
        let text = if p.str("text").is_empty() {
            p.str("ticker").to_string()
        } else {
            p.str("text").to_string()
        };
        if title.is_empty() && text.is_empty() {
            return;
        }
        let actions = p.strings("actions");
        let note = PhoneNote {
            key: key.clone(),
            app,
            title,
            text,
            time: p
                .int("time")
                .map(|t| t / 1000)
                .unwrap_or_else(crate::hub::now_s),
            reply: p.str("requestReplyId").to_string(),
            actions,
            clearable: p.bool("isClearable"),
            icon: None,
            shown: 0,
        };
        let silent = p.bool("silent");
        let hash: String = p
            .str("payloadHash")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(64)
            .collect();
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        let old_shown = d
            .notes
            .iter()
            .position(|n| n.key == key)
            .map(|i| d.notes.remove(i))
            .map(|n| (n.shown, n.icon))
            .unwrap_or((0, None));
        let mut note = note;
        note.shown = old_shown.0;
        note.icon = old_shown.1;
        // значок: уже в кеше — сразу, иначе забрать передачу и показать, когда придёт
        let cached = (!hash.is_empty())
            .then(|| icons_dir().join(format!("{hash}.png")))
            .filter(|p| p.exists());
        if cached.is_some() {
            note.icon = cached;
        }
        let fetch = note.icon.is_none()
            && !hash.is_empty()
            && p.port.is_some()
            && p.size.is_some_and(|s| s > 0 && s < 2 << 20);
        d.notes.push(note);
        if d.notes.len() > KEEP {
            let old = d.notes.remove(0);
            self.nt.close(old.shown);
        }
        self.dirty = true;
        if fetch {
            if let (Some(addr), Some(cert), Some(slot)) =
                (d.addr, d.cert.clone(), IconSlot::try_take())
            {
                let (ctx, tx, dev, port, size) = (
                    self.ctx.clone(),
                    self.tx.clone(),
                    id.to_string(),
                    p.port.unwrap_or(0),
                    p.size.unwrap_or(0),
                );
                let to = icons_dir().join(format!("{hash}.png"));
                let k = key.clone();
                std::thread::spawn(move || {
                    let _slot = slot;
                    let _ = std::fs::create_dir_all(icons_dir());
                    let mut buf = Vec::new();
                    let ok = link::recv_into(
                        &ctx,
                        addr,
                        port,
                        &cert,
                        size,
                        &mut buf,
                        &Default::default(),
                        &|_| {},
                    )
                    .is_ok()
                        && is_image_bytes(&buf)
                        && write_bytes_atomic(&to, &buf).is_ok();
                    let _ = tx.send(Ev::Icon(dev, k, ok.then_some(to)));
                });
                if !silent {
                    return;
                }
            }
        }
        if !silent {
            self.show_note(id, &key);
        }
    }

    pub fn note_icon(&mut self, id: &str, key: &str, path: Option<PathBuf>) {
        let Some(n) = self
            .devs
            .get_mut(id)
            .and_then(|d| d.notes.iter_mut().find(|n| n.key == key))
        else {
            return;
        };
        n.icon = path;
        self.dirty = true;
        self.show_note(id, key);
    }

    /// показать уведомление телефона здесь (или обновить показанное)
    fn show_note(&mut self, id: &str, key: &str) {
        let Some(d) = self.devs.get(id) else { return };
        let Some(n) = d.notes.iter().find(|n| n.key == key) else {
            return;
        };
        let app = if n.app.is_empty() {
            d.name.clone()
        } else {
            format!("{} · {}", n.app, d.name)
        };
        let actions: Vec<(String, String)> = n
            .actions
            .iter()
            .map(|a| (format!("a:{a}"), a.clone()))
            .collect();
        let summary = if n.title.is_empty() {
            n.app.clone()
        } else {
            n.title.clone()
        };
        let shown = self.nt.show(&Note {
            app: &app,
            summary: &summary,
            body: &n.text,
            actions,
            reply: (!n.reply.is_empty()).then(|| tr("ответить…").to_string()),
            image: n.icon.as_ref().map(|p| p.display().to_string()),
            replaces: n.shown,
            ..Note::default()
        });
        self.track_shown(shown, Shown::Phone(id.to_string(), key.to_string()));
        if let Some(n) = self
            .devs
            .get_mut(id)
            .and_then(|d| d.notes.iter_mut().find(|n| n.key == key))
        {
            n.shown = shown;
        }
    }

    pub fn note_reply(&mut self, id: &str, key: &str, text: &str) {
        let Some(d) = self.devs.get(id) else { return };
        let Some(n) = d.notes.iter().find(|n| n.key == key) else {
            return;
        };
        if n.reply.is_empty() || text.trim().is_empty() {
            return;
        }
        d.send(&Packet::new(
            "kdeconnect.notification.reply",
            json!({"requestReplyId": n.reply, "message": text}),
        ));
    }

    pub fn note_action(&mut self, id: &str, key: &str, action: &str) {
        if let Some(d) = self.devs.get(id) {
            d.send(&Packet::new(
                "kdeconnect.notification.action",
                json!({"key": key, "action": action}),
            ));
        }
    }

    /// смахнуть: здесь и на телефоне
    pub fn note_dismiss(&mut self, id: &str, key: &str) {
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        let Some(i) = d.notes.iter().position(|n| n.key == key) else {
            return;
        };
        let n = d.notes.remove(i);
        if n.clearable {
            d.send(&Packet::new(
                "kdeconnect.notification.request",
                json!({"cancel": key}),
            ));
        }
        self.nt.close(n.shown);
        self.shown.remove(&n.shown);
        self.dirty = true;
    }
}
