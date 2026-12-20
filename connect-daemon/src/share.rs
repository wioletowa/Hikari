// «Поделиться»: файлы в обе стороны (папка «Загрузки» или своя, недокачанное — .part, имена не
// перезаписывают чужое), текст (в буфер обмена) и ссылки (откроются, если это http/https).

use crate::hub::{Ev, Hub, Shown};
use crate::link::{self, Progress};
use crate::notify::Note;
use crate::proto::Packet;
use crate::{tf, tr};
use serde_json::json;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// не больше восьми одновременных входящих передач
const MAX_INCOMING: usize = 8;
const MIN_FREE: u64 = 256 << 20;

/// проверяет свободное место каждые 8 МБ, в том числе при одновременных передачах известного размера
struct SpaceGuard<'a, W> {
    inner: W,
    dir: &'a Path,
    since: u64,
}

impl<W: Write> Write for SpaceGuard<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.since += buf.len() as u64;
        if self.since >= 8 << 20 {
            self.since = 0;
            if free_space(self.dir).is_some_and(|f| f < MIN_FREE) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::StorageFull,
                    tr("на диске не хватает места"),
                ));
            }
        }
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// создать пустой файл без перезаписи существующего
fn create_empty(dir: &Path, name: &str) -> Result<PathBuf, String> {
    for _ in 0..32 {
        let p = link::free_name(dir, name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
        {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("could not pick a free file name".into())
}

fn reserve_part(dir: &Path, name: &str) -> std::io::Result<(PathBuf, PathBuf, std::fs::File)> {
    for _ in 0..32 {
        let fin = link::free_name(dir, name);
        let part = link::part(&fin);
        match std::fs::File::create_new(&part) {
            Ok(f) => return Ok((part, fin, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
}

fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
    let from = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: оба пути — корректные строки C, AT_FDCWD разрешает абсолютные и относительные пути.
    if unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    } == 0
    {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// перенести готовый .part в итоговое имя, не затирая файл, появившийся во время закачки
fn publish_part(
    part: &Path,
    preferred: PathBuf,
    dir: &Path,
    base: &str,
) -> Result<PathBuf, String> {
    let candidates =
        std::iter::once(preferred).chain(std::iter::repeat_with(|| link::free_name(dir, base)));
    for fin in candidates.take(32) {
        match std::fs::hard_link(part, &fin) {
            Ok(()) => {
                let _ = std::fs::remove_file(part);
                return Ok(fin);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // ФС без hard_link (например, exFAT/FAT32): переименование с запретом замены.
                match rename_noreplace(part, &fin) {
                    Ok(()) => return Ok(fin),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e.to_string()),
                }
            }
        }
    }
    Err("could not pick a free file name".into())
}

impl Hub {
    pub fn on_share(&mut self, id: &str, p: Packet) {
        let from = self
            .devs
            .get(id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        if p.size.is_some() || p.has("filename") {
            return self.receive_file(id, p);
        }
        if p.has("text") {
            if !self.cfg.clip_in {
                return;
            }
            let text = p.str("text").to_string();
            crate::plug::copy(&text);
            let link = crate::plug::link_of(&text);
            let mut actions = vec![];
            if link.is_some() {
                actions.push(("open".to_string(), tr("открыть ссылку").to_string()));
            }
            let short: String = text.chars().take(240).collect();
            let n = self.nt.show(&Note {
                summary: &tf!(
                    "{}: текст в буфере обмена",
                    "{}: text copied to the clipboard",
                    "{}: texto copiado",
                    from
                ),
                body: &short,
                actions,
                ..Note::default()
            });
            self.track_shown(n, Shown::Text(link.unwrap_or(text)));
            return;
        }
        if p.has("url") {
            let url = p.str("url").to_string();
            if self.cfg.open_received {
                crate::plug::open_url(&url);
            }
            let n = self.nt.show(&Note {
                summary: &tf!("{}: ссылка", "{}: a link", "{}: um link", from),
                body: &url,
                actions: vec![
                    ("open".into(), tr("открыть ссылку").into()),
                    ("copy".into(), tr("скопировать").into()),
                ],
                ..Note::default()
            });
            self.track_shown(n, Shown::Text(url));
        }
    }

    fn receive_file(&mut self, id: &str, p: Packet) {
        if self
            .xfers
            .iter()
            .filter(|x| x.incoming && x.state == "run")
            .count()
            >= MAX_INCOMING
        {
            return;
        }
        let Some(d) = self.devs.get(id) else { return };
        let (Some(addr), Some(cert)) = (d.addr, d.cert.clone()) else {
            return;
        };
        let dir = self.cfg.downloads();
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let name = p.str("filename").to_string();
        let path = link::free_name(&dir, &name);
        let shown = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let size = p.size.unwrap_or(0);
        let (xid, cancel) = self.new_xfer(id, &shown, true, size.max(0) as u64);
        if let Some(x) = self.xfers.iter_mut().find(|x| x.id == xid) {
            x.open = p.bool("open");
            x.mtime = p.int("lastModified");
        }
        let mtime = p.int("lastModified");
        // места не хватит — не начинать (и оставить диску запас): иначе полный диск и обрывок .part
        if free_space(&dir).is_some_and(|f| f < (size.max(0) as u64).saturating_add(MIN_FREE)) {
            let _ = self.tx.send(Ev::Xfer(
                xid,
                Progress::Failed(tr("на диске не хватает места").into()),
            ));
            return;
        }
        // пустой файл без данных — сразу готов
        if size == 0 {
            let r = create_empty(&dir, &name);
            let _ = self.tx.send(Ev::Xfer(
                xid,
                r.map(Progress::Done).unwrap_or_else(Progress::Failed),
            ));
            return;
        }
        let Some(port) = p.port else {
            let _ = self.tx.send(Ev::Xfer(
                xid,
                Progress::Failed("missing payload port".into()),
            ));
            return;
        };
        let (ctx, tx) = (self.ctx.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let (part, fin, mut f) = match reserve_part(&dir, &name) {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(Ev::Xfer(xid, Progress::Failed(e.to_string())));
                    return;
                }
            };
            let r = (|| {
                let step = |pr: Progress| {
                    let _ = tx.send(Ev::Xfer(xid, pr));
                };
                {
                    let mut guard = SpaceGuard {
                        inner: &mut f,
                        dir: &dir,
                        since: 0,
                    };
                    link::recv_into(&ctx, addr, port, &cert, size, &mut guard, &cancel, &step)?;
                }
                f.sync_all().map_err(|e| e.to_string())?;
                if let Some(ms) = mtime.filter(|m| *m > 0) {
                    let _ =
                        f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(ms as u64));
                }
                drop(f);
                publish_part(&part, fin, &dir, &name)
            })();
            if r.is_err() {
                let _ = std::fs::remove_file(&part);
            }
            let _ = tx.send(Ev::Xfer(
                xid,
                r.map(Progress::Done).unwrap_or_else(Progress::Failed),
            ));
        });
    }

    /// отправить файлы по очереди одной нитью
    pub fn send_files(&mut self, id: &str, files: Vec<PathBuf>) -> Result<(), String> {
        let files: Vec<PathBuf> = files.into_iter().filter(|f| f.is_file()).collect();
        if files.is_empty() {
            return Err(tr("нечего отправлять: это не файлы").into());
        }
        let Some(d) = self.devs.get(id) else {
            return Err(tr("нет такого устройства").into());
        };
        if !d.peer.takes("kdeconnect.share.request") {
            return Err(tr("устройство не принимает файлы").into());
        }
        let Some(cert) = d.cert.clone() else {
            return Err(tr("устройство не на связи").into());
        };
        let total: u64 = files
            .iter()
            .filter_map(|f| f.metadata().ok())
            .map(|m| m.len())
            .sum();
        let count = files.len();
        let mut jobs = vec![];
        for f in &files {
            let name = f
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let size = f.metadata().map(|m| m.len()).unwrap_or(0);
            let (xid, cancel) = self.new_xfer(id, &name, false, size);
            jobs.push((xid, cancel, f.clone(), name, size));
        }
        let (ctx, tx, dev) = (self.ctx.clone(), self.tx.clone(), id.to_string());
        std::thread::spawn(move || {
            for (xid, cancel, path, name, size) in jobs {
                let step = |pr: Progress| {
                    let _ = tx.send(Ev::Xfer(xid, pr));
                };
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    step(Progress::Failed("cancelled".into()));
                    continue;
                }
                let Some(l) = link::payload_listener() else {
                    step(Progress::Failed(
                        tr("нет свободного порта 1739–1764").into(),
                    ));
                    continue;
                };
                let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
                let meta = path.metadata().ok();
                let ms = |t: Option<SystemTime>| {
                    t.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0)
                };
                let pk = Packet {
                    size: Some(size as i64),
                    port: Some(port),
                    ..Packet::new(
                        "kdeconnect.share.request",
                        json!({"filename": name, "lastModified": ms(meta.as_ref().and_then(|m| m.modified().ok())), "creationTime": ms(meta.as_ref().and_then(|m| m.created().ok())), "open": false, "numberOfFiles": count, "totalPayloadSize": total}),
                    )
                };
                let _ = tx.send(Ev::Send(dev.clone(), vec![pk]));
                match link::send_file(&ctx, l, &cert, &path, &cancel, &step) {
                    Ok(()) => step(Progress::Done(path.clone())),
                    Err(e) => step(Progress::Failed(e)),
                }
            }
        });
        Ok(())
    }

    pub fn send_text(&mut self, id: &str, text: &str) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err(tr("пустой текст").into());
        }
        let Some(d) = self.devs.get(id) else {
            return Err(tr("нет такого устройства").into());
        };
        let body = match crate::plug::link_of(text) {
            Some(u) => json!({"url": u}),
            None => json!({"text": text}),
        };
        d.send(&Packet::new("kdeconnect.share.request", body))
            .then_some(())
            .ok_or_else(|| tr("устройство этого не умеет").into())
    }
}

/// свободно на диске папки, байт (None — не узнать)
fn free_space(dir: &std::path::Path) -> Option<u64> {
    let c = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: statvfs в свою структуру на стеке
    unsafe {
        let mut v: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(c.as_ptr(), &mut v) == 0).then(|| v.f_bavail as u64 * v.f_frsize as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfers_with_the_same_name_keep_both_files() {
        let dir = hikari_px::paths::private_tmp("hikari-connect-share").unwrap();
        let name = "report.txt";
        let (first, first_name, mut a) = reserve_part(&dir, name).unwrap();
        let (second, second_name, mut b) = reserve_part(&dir, name).unwrap();
        a.write_all(b"first").unwrap();
        b.write_all(b"second").unwrap();
        drop((a, b));
        let a = publish_part(&first, first_name, &dir, name).unwrap();
        let b = publish_part(&second, second_name, &dir, name).unwrap();
        assert_eq!(a, dir.join("report.txt"));
        assert_eq!(b, dir.join("report (2).txt"));
        assert_eq!(std::fs::read(a).unwrap(), b"first");
        assert_eq!(std::fs::read(b).unwrap(), b"second");
        let _ = std::fs::remove_dir_all(dir);
    }
}
