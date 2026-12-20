// Хаб — единственная нить, что владеет состоянием: устройства, сопряжение, связи, передачи, уведомления.
// Остальные нити (сеть, связи, сокет команд, уведомления, передачи) шлют ему Ev и ничего не трогают сами.
// После каждого изменения подписчики (шелл) получают состояние целиком.

use crate::cfg::Cfg;
use crate::ipc::{self, In};
use crate::lan::{Conn, Ident, Lan, Net};
use crate::link::{self, Link, Progress, Up};
use crate::notify::{Did, Note, Notifier};
use crate::proto::{self, Packet, Peer};
use crate::ssl::{Cert, Ctx};
use crate::trust;
use crate::{tf, tr};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub enum Ev {
    Net(Net),
    Link(String, u64, Up),
    In(In),
    Did(Did),
    Xfer(u64, Progress),
    /// готовые пакеты устройству (их собрала другая нить: плееры, громкость, буфер)
    Send(String, Vec<Packet>),
    /// значок уведомления телефона докачан
    Icon(String, String, Option<PathBuf>),
    /// телефон смонтирован (или нет)
    Mount(String, u64, Result<PathBuf, String>),
    /// здешний плеер поменялся: телефон, что им управляет, узнает
    PcMedia(crate::media::PcPlayer),
    /// здесь скопировали текст (слежение за буфером при clipOut)
    LocalClip(String),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pair {
    No,
    /// мы попросили; ts — наша метка времени (из неё код сверки)
    Asked(i64, Instant),
    /// просит он
    Incoming(i64, Instant),
}

#[derive(Clone, Default)]
pub struct PhoneNote {
    pub key: String,
    pub app: String,
    pub title: String,
    pub text: String,
    pub time: i64,
    pub reply: String,
    pub actions: Vec<String>,
    pub clearable: bool,
    pub icon: Option<PathBuf>,
    /// id уведомления здесь, 0 — не показано
    pub shown: u32,
}

#[derive(Clone, Default)]
pub struct PhonePlayer {
    pub name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub pos: i64,
    pub length: i64,
    pub volume: i64,
    pub can_seek: bool,
    pub at: Option<Instant>,
}

pub struct Dev {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub link: Option<Link>,
    pub gen: u64,
    pub peer: Peer,
    pub cert: Option<Cert>,
    pub addr: Option<IpAddr>,
    pub pair: Pair,
    pub pair_note: u32,
    pub battery: Option<(i64, bool)>,
    pub low_warned: bool,
    pub signal: Option<(String, i64)>,
    pub call: Option<(String, String)>,
    pub call_note: u32,
    pub notes: Vec<PhoneNote>,
    pub players: Vec<PhonePlayer>,
    pub player: String,
    pub mount: Option<PathBuf>,
    pub browse_at: Option<Instant>,
    pub mounting: Option<u64>,
    pub clip: String,
}

impl Dev {
    fn new(id: &str) -> Dev {
        Dev {
            id: id.into(),
            name: String::new(),
            kind: String::new(),
            link: None,
            gen: 0,
            peer: Peer::default(),
            cert: None,
            addr: None,
            pair: Pair::No,
            pair_note: 0,
            battery: None,
            low_warned: false,
            signal: None,
            call: None,
            call_note: 0,
            notes: vec![],
            players: vec![],
            player: String::new(),
            mount: None,
            browse_at: None,
            mounting: None,
            clip: String::new(),
        }
    }

    pub fn online(&self) -> bool {
        self.link.is_some()
    }

    pub fn send(&self, p: &Packet) -> bool {
        self.link
            .as_ref()
            .is_some_and(|l| (self.peer.takes(&p.kind) || p.kind == proto::PAIR) && l.send(p))
    }
}

/// передача файла для показа
pub struct Xfer {
    pub id: u64,
    pub dev: String,
    pub name: String,
    pub incoming: bool,
    pub done: u64,
    pub total: u64,
    /// "run", "done", "failed"
    pub state: &'static str,
    pub error: String,
    pub path: Option<PathBuf>,
    pub cancel: link::Cancel,
    pub ended: Option<Instant>,
    /// открыть по завершении (телефон попросил, и в настройках можно)
    pub open: bool,
    pub mtime: Option<i64>,
}

/// на что указывает показанное уведомление
#[derive(Clone)]
pub enum Shown {
    Pair(String),
    Phone(String, String),
    Call(String),
    File(PathBuf),
    Text(String),
    Find,
}

pub struct Hub {
    pub tx: Sender<Ev>,
    pub cfg: Cfg,
    pub me: Arc<trust::Me>,
    pub ctx: Arc<Ctx>,
    pub lan: Lan,
    pub trusted: trust::Devices,
    pub devs: BTreeMap<String, Dev>,
    pub watchers: Vec<ipc::Watch>,
    pub nt: Notifier,
    pub shown: HashMap<u32, Shown>,
    pub xfers: Vec<Xfer>,
    pub next_id: u64,
    pub dirty: bool,
    tried: HashMap<String, Instant>,
    /// адреса, чей запрос сопряжения отклонён или истёк: минуту новых не показываем
    pair_quiet: HashMap<IpAddr, Instant>,
    /// когда вернуть ядру холодный код (plug::shed)
    shed_at: Option<Instant>,
    net_changed: Option<Instant>,
    next_announce: Instant,
    announces: u32,
    /// плееры, что встали на паузу из-за звонка (вернуть после)
    pub paused: Vec<String>,
    /// звук «найти компьютер» играет
    pub ringing: Option<std::process::Child>,
    /// здешние плееры для пульта на телефоне (следит медиа-нить)
    pub pc_players: Vec<crate::media::PcPlayer>,
    pub media_watch: Option<crate::media::Watch>,
    pub clip_watch: Option<crate::media::Watch>,
    pub last_battery: Option<(i64, bool)>,
    battery_at: Instant,
    /// файрвол закрыл порты: команда, что откроет (показывает шелл); пока она есть — перепроверка
    /// раз в FW_CHECK (порты открыли — подсказка уходит сама)
    pub firewall: Option<String>,
    fw_at: Instant,
    pub quit: bool,
}

const PAIR_TIMEOUT: Duration = Duration::from_secs(30);
const PAIR_QUIET: Duration = Duration::from_secs(60);
const FW_CHECK: Duration = Duration::from_secs(30);

pub fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// запустить службу: сокет, ключи, сеть; вернётся, когда попросят выйти
pub fn run() -> i32 {
    let cfg = Cfg::load();
    if !cfg.enabled {
        return 0;
    }
    if !crate::ssl::available() {
        eprintln!(
            "hikari-connect: {}",
            tr("нужна OpenSSL 3 (libssl.so.3): без неё телефон не подключить")
        );
        return 1;
    }
    let (tx, rx) = mpsc::channel::<Ev>();
    if let Err(e) = ipc::serve(tx.clone()) {
        eprintln!("hikari-connect: {e}");
        return if e == "already running" { 0 } else { 1 };
    }
    let me = match trust::me() {
        Ok(m) => Arc::new(m),
        Err(e) => {
            eprintln!("hikari-connect: {e}");
            return 1;
        }
    };
    let ctx = match Ctx::new(&me.cert, &me.key) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("hikari-connect: TLS: {e}");
            return 1;
        }
    };
    let ident = Ident {
        id: me.id.clone(),
        name: cfg.device_name(),
        kind: crate::cfg::device_type().into(),
    };
    let lan = match Lan::start(ctx.clone(), ident, tx.clone()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("hikari-connect: {e}");
            return 1;
        }
    };
    let nt = Notifier::start(tx.clone());
    let trusted = trust::load();
    let mut devs = BTreeMap::new();
    for (id, t) in &trusted {
        let mut d = Dev::new(id);
        d.name = t.name.clone();
        d.kind = t.kind.clone();
        d.addr = t.addr.parse().ok();
        devs.insert(id.clone(), d);
    }
    let mut h = Hub {
        tx,
        cfg,
        me,
        ctx,
        lan,
        trusted,
        devs,
        watchers: vec![],
        nt,
        shown: HashMap::new(),
        xfers: vec![],
        next_id: 1,
        dirty: true,
        tried: HashMap::new(),
        pair_quiet: HashMap::new(),
        shed_at: Some(Instant::now() + Duration::from_secs(30)),
        net_changed: None,
        next_announce: Instant::now(),
        announces: 0,
        paused: vec![],
        ringing: None,
        pc_players: vec![],
        media_watch: None,
        clip_watch: None,
        last_battery: None,
        battery_at: Instant::now(),
        firewall: crate::plug::firewall_hint(),
        fw_at: Instant::now(),
        quit: false,
    };
    crate::notes::tidy_icons();
    h.main(rx);
    h.shutdown();
    0
}

impl Hub {
    fn main(&mut self, rx: Receiver<Ev>) {
        while !self.quit {
            // старт позади (ключи, сеть, первые визитки) или передачи кончились — холодный код из памяти
            if self.shed_at.is_some_and(|t| Instant::now() >= t) {
                self.shed_at = None;
                crate::plug::shed();
            }
            if self.shed_at.is_none()
                && !self.xfers.is_empty()
                && self.xfers.iter().all(|x| x.ended.is_some())
            {
                self.shed_at = Some(Instant::now() + Duration::from_secs(20));
            }
            let wait = self.next_wake();
            match rx.recv_timeout(wait) {
                Ok(ev) => self.on(ev),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            self.tick();
            if self.dirty {
                self.dirty = false;
                self.push();
            }
        }
    }

    /// когда проснуться без событий: тайм-ауты сопряжения, рассылка визитки, уборка передач
    fn next_wake(&self) -> Duration {
        let now = Instant::now();
        let mut at = self.next_announce;
        if let Some(t) = self.shed_at {
            at = at.min(t);
        }
        if let Some(t) = self.net_changed {
            at = at.min(t + Duration::from_millis(1500));
        }
        for d in self.devs.values() {
            if let Pair::Asked(_, t) | Pair::Incoming(_, t) = d.pair {
                at = at.min(t + PAIR_TIMEOUT);
            }
        }
        for x in &self.xfers {
            if let Some(e) = x.ended {
                at = at.min(e + Duration::from_secs(12));
            }
        }
        if self.firewall.is_some() {
            at = at.min(self.fw_at + FW_CHECK);
        }
        if self.devs.values().any(|d| d.online() && self.paired(&d.id)) && self.cfg.send_battery {
            at = at.min(self.battery_at + Duration::from_secs(120));
        }
        at.saturating_duration_since(now)
            .max(Duration::from_millis(50))
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self
            .net_changed
            .is_some_and(|t| now >= t + Duration::from_millis(1500))
        {
            self.net_changed = None;
            self.announces = 0;
            self.next_announce = now;
        }
        if now >= self.next_announce {
            let extra: Vec<IpAddr> = self
                .devs
                .values()
                .filter(|d| !d.online() && self.paired(&d.id))
                .filter_map(|d| d.addr)
                .collect();
            self.lan.announce(&extra);
            self.announces += 1;
            // первые минуты после старта или смены сети — чаще: телефон мог проспать визитку
            let lonely = self
                .devs
                .values()
                .any(|d| !d.online() && self.paired(&d.id));
            let gap = if !lonely {
                600
            } else if self.announces < 10 {
                30
            } else {
                300
            };
            self.next_announce = now + Duration::from_secs(gap);
        }
        let ids: Vec<String> = self.devs.keys().cloned().collect();
        for id in ids {
            let expired = matches!(self.devs[&id].pair, Pair::Asked(_, t) | Pair::Incoming(_, t) if now >= t + PAIR_TIMEOUT);
            if expired {
                if let Some(d) = self.devs.get(&id) {
                    d.send(&Packet::new(proto::PAIR, json!({"pair": false})));
                }
                self.pair_failed(&id, &tr("время на сопряжение вышло"));
            }
        }
        let before = self.xfers.len();
        self.xfers
            .retain(|x| x.ended.is_none_or(|e| now < e + Duration::from_secs(12)));
        if self.xfers.len() != before {
            self.dirty = true;
        }
        if self.firewall.is_some() && now >= self.fw_at + FW_CHECK {
            self.fw_at = now;
            let f = crate::plug::firewall_hint();
            if f.is_none() {
                // порты открыли: подсказку прочь и визитку в сеть сразу — телефон услышит
                self.firewall = None;
                self.next_announce = now;
                self.dirty = true;
            }
        }
        if self.cfg.send_battery && now >= self.battery_at + Duration::from_secs(120) {
            self.battery_at = now;
            self.send_battery(false);
        }
        crate::plug::reap_children();
    }

    /// запомнить показанное уведомление (0 не пишем, таблицу держим в разумных пределах)
    pub fn track_shown(&mut self, id: u32, what: Shown) {
        if id == 0 {
            return;
        }
        if self.shown.len() >= 256 {
            let drop_key = self.shown.keys().copied().min();
            if let Some(k) = drop_key {
                self.shown.remove(&k);
            }
        }
        self.shown.insert(id, what);
    }

    pub fn paired(&self, id: &str) -> bool {
        self.trusted.contains_key(id)
    }

    fn on(&mut self, ev: Ev) {
        match ev {
            Ev::Net(Net::Seen {
                addr,
                id,
                port,
                version,
            }) => self.seen(addr, id, port, version),
            Ev::Net(Net::Linked(c)) => self.linked(*c),
            Ev::Net(Net::Changed) => self.net_changed = Some(Instant::now()),
            Ev::Link(id, gen, Up::Packet(p)) => {
                if self
                    .devs
                    .get(&id)
                    .is_some_and(|d| d.gen == gen && d.online())
                {
                    self.packet(&id, p);
                }
            }
            Ev::Link(id, gen, Up::Closed) => self.closed(&id, gen),
            Ev::In(In::Watch(w)) => {
                let s = self.state().to_string();
                if w.send(s).is_ok() {
                    self.watchers.push(w);
                }
            }
            Ev::In(In::Req(r)) => {
                let a = self.command(&r.cmd);
                let _ = r.reply.send(a);
            }
            Ev::Did(d) => self.did(d),
            Ev::Xfer(id, p) => self.xfer(id, p),
            Ev::Send(id, ps) => {
                if let Some(d) = self.devs.get(&id).filter(|_| self.paired(&id)) {
                    for p in &ps {
                        d.send(p);
                    }
                }
            }
            Ev::Icon(dev, key, path) => self.note_icon(&dev, &key, path),
            Ev::Mount(dev, token, r) => self.mounted(&dev, token, r),
            Ev::PcMedia(p) => self.pc_media_changed(p),
            Ev::LocalClip(t) => self.local_clip(t),
        }
    }

    /// услышали визитку по UDP: подключиться, если ещё не связаны (не чаще раза в секунду)
    fn seen(&mut self, addr: IpAddr, id: String, port: u16, version: i64) {
        if self.devs.get(&id).is_some_and(|d| d.online()) {
            return;
        }
        let now = Instant::now();
        self.tried
            .retain(|_, t| now.duration_since(*t) < Duration::from_secs(10));
        if self
            .tried
            .get(&id)
            .is_some_and(|t| now.duration_since(*t) < Duration::from_secs(1))
            || self.tried.len() > 255
        {
            return;
        }
        if self.trusted.get(&id).is_some_and(|t| t.version > version) {
            return;
        }
        self.tried.insert(id.clone(), now);
        self.lan.connect(addr, port, id, version, self.tx.clone());
    }

    fn linked(&mut self, c: Conn) {
        let Conn {
            tls,
            peer,
            cert,
            addr,
        } = c;
        let id = peer.id.clone();
        if let Some(t) = self.trusted.get(&id) {
            // сопряжённое устройство с чужим сертификатом — это не оно
            if !trust::same_cert(t, &cert) {
                eprintln!(
                    "hikari-connect: {} came with another certificate, refused",
                    t.name
                );
                return;
            }
            if t.version > peer.version {
                return;
            }
        } else if self
            .devs
            .values()
            .filter(|d| d.online() && !self.trusted.contains_key(&d.id))
            .count()
            >= 42
        {
            return;
        }
        if let Some(d) = self.devs.get(&id) {
            if d.online() && d.cert.as_ref().is_some_and(|old| old.der() != cert.der()) {
                return;
            }
            if let Some(l) = &d.link {
                l.close();
            }
        }
        let gen = {
            self.next_id += 1;
            self.next_id
        };
        let tx = self.tx.clone();
        let lid = id.clone();
        let Some(link) = link::spawn(tls, self.trusted.contains_key(&id), move |u| {
            let _ = tx.send(Ev::Link(lid.clone(), gen, u));
        }) else {
            return;
        };
        let was_online = self.devs.get(&id).is_some_and(|d| d.online());
        let d = self.devs.entry(id.clone()).or_insert_with(|| Dev::new(&id));
        d.link = Some(link);
        d.gen = gen;
        d.name = peer.name.clone();
        d.kind = peer.kind.clone();
        d.peer = peer;
        d.cert = Some(cert);
        d.addr = Some(addr);
        d.browse_at = None;
        d.mounting = None;
        self.dirty = true;
        if let Some(t) = self.trusted.get_mut(&id) {
            let (n, k, a) = (
                self.devs[&id].name.clone(),
                self.devs[&id].kind.clone(),
                addr.to_string(),
            );
            if t.name != n || t.kind != k || t.addr != a || t.version != self.devs[&id].peer.version
            {
                t.name = n;
                t.kind = k;
                t.addr = a;
                t.version = self.devs[&id].peer.version;
                trust::save(&self.trusted);
            }
            if !was_online {
                self.connected(&id);
            }
        }
    }

    /// сопряжённое устройство на связи: попросить его уведомления, плееры; отдать заряд, команды
    fn connected(&mut self, id: &str) {
        let Some(d) = self.devs.get(id) else { return };
        if self.cfg.notifications {
            d.send(&Packet::new(
                "kdeconnect.notification.request",
                json!({"request": true}),
            ));
        }
        d.send(&Packet::new(
            "kdeconnect.mpris.request",
            json!({"requestPlayerList": true}),
        ));
        self.send_battery(true);
        self.media_sync();
    }

    fn closed(&mut self, id: &str, gen: u64) {
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        if d.gen != gen {
            return;
        }
        d.link = None;
        d.browse_at = None;
        d.mounting = None;
        d.players.clear();
        d.call = None;
        if d.pair != Pair::No {
            d.pair = Pair::No;
        }
        let (pn, cn) = (
            std::mem::take(&mut d.pair_note),
            std::mem::take(&mut d.call_note),
        );
        self.nt.close(pn);
        self.nt.close(cn);
        let unmount = d.mount.take();
        let gone = !self.trusted.contains_key(id);
        if gone {
            self.devs.remove(id);
        }
        if let Some(m) = unmount {
            crate::plug::unmount(&m);
        }
        self.media_sync();
        self.dirty = true;
    }

    /// пакет от устройства
    fn packet(&mut self, id: &str, p: Packet) {
        if p.kind == proto::PAIR {
            return self.pair_packet(id, &p);
        }
        if !self.paired(id) {
            // не сопряжены, а он шлёт дела: скажем, что сопряжения нет (так и у KDE Connect)
            if let Some(d) = self.devs.get(id) {
                d.send(&Packet::new(proto::PAIR, json!({"pair": false})));
            }
            return;
        }
        match p.kind.as_str() {
            "kdeconnect.battery" => self.on_battery(id, &p),
            "kdeconnect.ping" => self.on_ping(id, &p),
            "kdeconnect.findmyphone.request" => self.on_find_me(id),
            "kdeconnect.connectivity_report" => self.on_signal(id, &p),
            "kdeconnect.telephony" => self.on_call(id, &p),
            "kdeconnect.clipboard" | "kdeconnect.clipboard.connect" => self.on_clip(id, &p),
            "kdeconnect.share.request" => self.on_share(id, p),
            "kdeconnect.share.request.update" => {}
            "kdeconnect.notification" => self.on_note(id, p),
            "kdeconnect.mpris" => self.on_phone_media(id, &p),
            "kdeconnect.mpris.request" => self.on_media_request(id, &p),
            "kdeconnect.systemvolume.request" => self.on_volume_request(id, &p),
            "kdeconnect.sftp" => self.on_sftp(id, &p),
            _ => {}
        }
    }

    // ── сопряжение ───────────────────────────────────────────────────────────

    /// код сверки: одинаковый на обоих экранах
    pub fn code(&self, id: &str) -> String {
        let Some(d) = self.devs.get(id) else {
            return String::new();
        };
        let ts = match d.pair {
            Pair::Asked(t, _) | Pair::Incoming(t, _) => t,
            Pair::No => return String::new(),
        };
        let Some(c) = &d.cert else {
            return String::new();
        };
        proto::verification(&self.me.cert.spki(), &c.spki(), ts)
    }

    fn pair_packet(&mut self, id: &str, p: &Packet) {
        let want = p.bool("pair");
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        let paired = self.trusted.contains_key(id);
        if want {
            match d.pair {
                Pair::Asked(..) => self.pair_done(id),
                Pair::Incoming(..) => {}
                Pair::No => {
                    // чужой просит сопряжения: не больше двух вопросов на экране сразу, и тот, кому
                    // отказали (или кто не дождался), минуту молчит — сменой id окно не завалить
                    if !paired {
                        let busy = self
                            .devs
                            .values()
                            .filter(|x| matches!(x.pair, Pair::Incoming(..)))
                            .count();
                        let quiet = self
                            .devs
                            .get(id)
                            .and_then(|x| x.addr)
                            .and_then(|a| self.pair_quiet.get(&a))
                            .is_some_and(|t| t.elapsed() < PAIR_QUIET);
                        if busy >= 2 || quiet {
                            if let Some(d) = self.devs.get(id) {
                                d.send(&Packet::new(proto::PAIR, json!({"pair": false})));
                            }
                            return;
                        }
                    }
                    // сопряжённое устройство просит снова (на телефоне сопряжение сбросили) — начинаем заново
                    let Some(ts) = p.int("timestamp") else { return };
                    if paired {
                        self.forget(id, false);
                    }
                    if ts.saturating_sub(now_s()).unsigned_abs() > 1800 {
                        self.pair_failed(
                            id,
                            &tr("часы на устройствах расходятся больше чем на полчаса"),
                        );
                        return;
                    }
                    let Some(d) = self.devs.get_mut(id) else {
                        return;
                    };
                    d.pair = Pair::Incoming(ts, Instant::now());
                    let (name, code) = (d.name.clone(), self.code(id));
                    let n = self.nt.show(&Note {
                        summary: &tf!(
                            "{} просит сопряжения",
                            "{} wants to pair",
                            "{} quer parear",
                            name
                        ),
                        body: &tf!(
                            "Код на обоих экранах должен совпасть: {}",
                            "The code must be the same on both screens: {}",
                            "O código deve ser o mesmo nas duas telas: {}",
                            code
                        ),
                        actions: vec![
                            ("accept".into(), tr("принять").into()),
                            ("reject".into(), tr("отклонить").into()),
                        ],
                        urgency: 2,
                        ..Note::default()
                    });
                    self.track_shown(n, Shown::Pair(id.to_string()));
                    if let Some(d) = self.devs.get_mut(id) {
                        d.pair_note = n;
                    }
                    self.dirty = true;
                }
            }
        } else {
            match d.pair {
                Pair::Asked(..) | Pair::Incoming(..) => {
                    self.pair_failed(id, &tr("отменено на устройстве"))
                }
                Pair::No if paired => {
                    let name = d.name.clone();
                    self.forget(id, false);
                    self.nt.show(&Note {
                        summary: &tf!(
                            "{}: сопряжение снято",
                            "{}: unpaired",
                            "{}: pareamento desfeito",
                            name
                        ),
                        ..Note::default()
                    });
                }
                Pair::No => {}
            }
        }
    }

    /// попросить сопряжения (наша кнопка)
    pub fn pair_request(&mut self, id: &str) -> Result<(), String> {
        if self.paired(id) {
            return Ok(());
        }
        let Some(d) = self.devs.get_mut(id) else {
            return Err(tr("нет такого устройства").into());
        };
        if !d.online() {
            return Err(tr("устройство не на связи").into());
        }
        if let Pair::Incoming(..) = d.pair {
            return self.pair_accept(id);
        }
        let ts = now_s();
        d.pair = Pair::Asked(ts, Instant::now());
        d.send(&Packet::new(
            proto::PAIR,
            json!({"pair": true, "timestamp": ts}),
        ));
        self.dirty = true;
        Ok(())
    }

    pub fn pair_accept(&mut self, id: &str) -> Result<(), String> {
        let Some(d) = self.devs.get(id) else {
            return Err(tr("нет такого устройства").into());
        };
        if !matches!(d.pair, Pair::Incoming(..)) {
            return Err(tr("сопряжения никто не просил").into());
        }
        if !d.send(&Packet::new(proto::PAIR, json!({"pair": true}))) {
            return Err(tr("устройство не на связи").into());
        }
        self.pair_done(id);
        Ok(())
    }

    pub fn pair_reject(&mut self, id: &str) {
        if let Some(d) = self.devs.get(id) {
            if d.pair != Pair::No {
                d.send(&Packet::new(proto::PAIR, json!({"pair": false})));
            }
        }
        self.pair_failed(id, "");
    }

    fn pair_done(&mut self, id: &str) {
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        d.pair = Pair::No;
        let n = std::mem::take(&mut d.pair_note);
        let Some(cert) = d.cert.as_ref().map(|c| c.pem()) else {
            return;
        };
        let t = trust::Trusted {
            name: d.name.clone(),
            kind: d.kind.clone(),
            cert,
            version: d.peer.version,
            since: now_s(),
            addr: d.addr.map(|a| a.to_string()).unwrap_or_default(),
        };
        let name = d.name.clone();
        if let Some(l) = &d.link {
            l.trust(true);
        }
        self.nt.close(n);
        self.trusted.insert(id.to_string(), t);
        trust::save(&self.trusted);
        self.nt.show(&Note {
            summary: &tf!("{} сопряжён", "{} is paired", "{} pareado", name),
            body: &tr("файлы, уведомления, буфер обмена и музыка теперь ходят между устройствами"),
            ..Note::default()
        });
        self.dirty = true;
        self.connected(id);
    }

    fn pair_failed(&mut self, id: &str, why: &str) {
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        if let (Pair::Incoming(..), Some(a)) = (d.pair, d.addr) {
            let now = Instant::now();
            self.pair_quiet
                .retain(|_, t| now.duration_since(*t) < PAIR_QUIET);
            self.pair_quiet.insert(a, now);
        }
        d.pair = Pair::No;
        let n = std::mem::take(&mut d.pair_note);
        let name = d.name.clone();
        self.nt.close(n);
        if !why.is_empty() {
            self.nt.show(&Note {
                summary: &tf!(
                    "{}: сопряжения нет",
                    "{}: not paired",
                    "{}: não pareado",
                    name
                ),
                body: why,
                ..Note::default()
            });
        }
        self.dirty = true;
    }

    /// забыть устройство; tell — сказать ему об этом
    pub fn forget(&mut self, id: &str, tell: bool) {
        if tell {
            if let Some(d) = self.devs.get(id) {
                d.send(&Packet::new(proto::PAIR, json!({"pair": false})));
            }
        }
        self.trusted.remove(id);
        trust::save(&self.trusted);
        if let Some(d) = self.devs.get_mut(id) {
            for n in d.notes.drain(..) {
                self.nt.close(n.shown);
            }
            d.pair = Pair::No;
            d.battery = None;
            d.signal = None;
            d.browse_at = None;
            d.mounting = None;
            if let Some(l) = &d.link {
                l.trust(false);
            }
            if let Some(m) = d.mount.take() {
                crate::plug::unmount(&m);
            }
            if !d.online() {
                self.devs.remove(id);
            }
        }
        self.dirty = true;
    }

    // ── уведомления: что нажали ──────────────────────────────────────────────

    fn did(&mut self, d: Did) {
        let (nid, act, reply) = match d {
            Did::Action(i, k) => (i, Some(k), None),
            Did::Reply(i, t) => (i, None, Some(t)),
            Did::Closed(i, why) => {
                if let Some(Shown::Find) = self.shown.get(&i) {
                    self.stop_ringing();
                }
                if let Some(Shown::Phone(dev, key)) = self.shown.get(&i).cloned() {
                    // смахнул здесь сам — смахнуть и на телефоне; истекло — только забыть показ
                    if why == 2 {
                        self.note_dismiss(&dev, &key);
                    } else if let Some(n) = self
                        .devs
                        .get_mut(&dev)
                        .and_then(|d| d.notes.iter_mut().find(|n| n.key == key))
                    {
                        n.shown = 0;
                    }
                }
                self.shown.remove(&i);
                return;
            }
        };
        let Some(what) = self.shown.get(&nid).cloned() else {
            return;
        };
        match (what, act.as_deref(), reply) {
            (Shown::Pair(id), Some("accept"), _) => {
                let _ = self.pair_accept(&id);
            }
            (Shown::Pair(id), Some("reject"), _) => self.pair_reject(&id),
            (Shown::Phone(id, key), _, Some(text)) => self.note_reply(&id, &key, &text),
            (Shown::Phone(id, key), Some(a), _) if a.starts_with("a:") => {
                self.note_action(&id, &key, &a[2..])
            }
            (Shown::Call(id), Some("mute"), _) => {
                if let Some(d) = self.devs.get(&id) {
                    d.send(&Packet::new("kdeconnect.telephony.request_mute", json!({})));
                }
            }
            (Shown::File(p), Some("open"), _) => crate::plug::open(&p),
            (Shown::File(p), Some("folder"), _) => crate::plug::show_in_folder(&p),
            (Shown::Text(t), Some("open"), _) => crate::plug::open_url(&t),
            (Shown::Text(t), Some("copy"), _) => crate::plug::copy(&t),
            (Shown::Find, _, _) => self.stop_ringing(),
            _ => {}
        }
    }

    // ── состояние для шелла ──────────────────────────────────────────────────

    pub fn state(&self) -> Value {
        let now = Instant::now();
        let devs: Vec<Value> = self
            .devs
            .values()
            .map(|d| {
                let pairing = match d.pair {
                    Pair::No => "",
                    Pair::Asked(..) => "asked",
                    Pair::Incoming(..) => "incoming",
                };
                let player = d.players.iter().find(|p| p.name == d.player).or(d.players.first());
                json!({
                    "id": d.id,
                    "name": d.name,
                    "type": d.kind,
                    "paired": self.paired(&d.id),
                    "online": d.online(),
                    "addr": d.addr.map(|a| a.to_string()),
                    "pairing": pairing,
                    "code": self.code(&d.id),
                    "battery": d.battery.map(|(c, ch)| json!({"charge": c, "charging": ch})),
                    "signal": d.signal.as_ref().map(|(t, s)| json!({"type": t, "strength": s})),
                    "call": d.call.as_ref().map(|(e, who)| json!({"event": e, "who": who})),
                    "notes": d.notes.iter().rev().take(30).map(|n| json!({
                        "key": n.key, "app": n.app, "title": n.title, "text": n.text, "time": n.time,
                        "reply": !n.reply.is_empty(), "actions": n.actions, "clearable": n.clearable,
                        "icon": n.icon.as_ref().map(|p| p.display().to_string()),
                    })).collect::<Vec<_>>(),
                    "media": player.map(|p| json!({
                        "player": p.name, "title": p.title, "artist": p.artist, "album": p.album, "playing": p.playing,
                        "pos": p.pos + if p.playing { p.at.map(|t| now.duration_since(t).as_millis() as i64).unwrap_or(0) } else { 0 },
                        "length": p.length, "volume": p.volume, "players": d.players.len(),
                    })),
                    "mount": d.mount.as_ref().map(|p| p.display().to_string()),
                    "can": {
                        "ring": d.peer.takes("kdeconnect.findmyphone.request"),
                        "browse": d.peer.takes("kdeconnect.sftp.request") && crate::plug::have("sshfs"),
                        "share": d.peer.takes("kdeconnect.share.request"),
                        "clip": d.peer.takes("kdeconnect.clipboard"),
                        "media": d.peer.takes("kdeconnect.mpris.request"),
                    },
                })
            })
            .collect();
        let xfers: Vec<Value> = self
            .xfers
            .iter()
            .map(|x| json!({"id": x.id, "dev": x.dev, "name": x.name, "incoming": x.incoming, "done": x.done, "total": x.total, "state": x.state, "error": x.error, "path": x.path.as_ref().map(|p| p.display().to_string())}))
            .collect();
        json!({"v": 1, "id": self.me.id, "name": self.cfg.device_name(), "port": self.lan.tcp_port, "devices": devs, "transfers": xfers, "firewall": self.firewall})
    }

    fn push(&mut self) {
        let s = self.state().to_string();
        self.watchers.retain(|w| w.send(s.clone()).is_ok());
    }

    /// устройство из команды: id, имя или (нет) первое сопряжённое на связи
    fn pick(&self, cmd: &Value) -> Option<String> {
        let want = cmd["dev"].as_str().unwrap_or("").trim();
        if want.is_empty() {
            // сопряжённое на связи, затем то, что просит сопряжения, затем любое сопряжённое, затем любое на связи
            let v = &self.devs;
            return v
                .values()
                .find(|d| d.online() && self.paired(&d.id))
                .or_else(|| v.values().find(|d| matches!(d.pair, Pair::Incoming(..))))
                .or_else(|| v.values().find(|d| self.paired(&d.id)))
                .or_else(|| v.values().find(|d| d.online()))
                .map(|d| d.id.clone());
        }
        if self.devs.contains_key(want) {
            return Some(want.to_string());
        }
        let w = want.to_lowercase();
        self.devs
            .values()
            .find(|d| d.name.to_lowercase() == w)
            .or_else(|| {
                self.devs
                    .values()
                    .find(|d| d.name.to_lowercase().contains(&w))
            })
            .map(|d| d.id.clone())
    }

    fn command(&mut self, cmd: &Value) -> Value {
        let ok = |r: Result<(), String>| match r {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        let name = cmd["cmd"].as_str().unwrap_or("");
        match name {
            "ping" => return json!({"ok": true, "version": env!("CARGO_PKG_VERSION")}),
            "state" => return json!({"ok": true, "state": self.state()}),
            "reload" => {
                self.reload();
                return json!({"ok": true});
            }
            "announce" => {
                self.next_announce = Instant::now();
                return json!({"ok": true});
            }
            "connect" => {
                let Some(a) = cmd["addr"]
                    .as_str()
                    .and_then(|a| a.trim().parse::<IpAddr>().ok())
                else {
                    return ok(Err(tr("это не адрес").into()));
                };
                self.lan.announce(&[a]);
                return json!({"ok": true});
            }
            "cancel" => {
                let id = cmd["transfer"].as_u64().unwrap_or(0);
                for x in self.xfers.iter().filter(|x| id == 0 || x.id == id) {
                    x.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                return json!({"ok": true});
            }
            "quit" => {
                self.quit = true;
                return json!({"ok": true});
            }
            _ => {}
        }
        let Some(id) = self.pick(cmd) else {
            return ok(Err(tr(
                "ни одного устройства: открой KDE Connect на телефоне в той же сети",
            )
            .into()));
        };
        if !self.paired(&id) && matches!(name, "send" | "text" | "clip") {
            return ok(Err(tf!(
                "устройство не сопряжено",
                "device is not paired",
                "o dispositivo não está pareado"
            )));
        }
        let online = self.devs.get(&id).is_some_and(|d| d.online());
        let need = |r: Result<(), String>| {
            if online {
                r
            } else {
                Err(tr("устройство не на связи").into())
            }
        };
        let r = match name {
            "pair" => self.pair_request(&id),
            "accept" => self.pair_accept(&id),
            "reject" => {
                self.pair_reject(&id);
                Ok(())
            }
            "unpair" => {
                self.forget(&id, true);
                Ok(())
            }
            "ring" => need(self.ring(&id)),
            "mute" => {
                if let Some(d) = self.devs.get(&id) {
                    d.send(&Packet::new("kdeconnect.telephony.request_mute", json!({})));
                }
                Ok(())
            }
            "poke" => need(self.poke(&id, cmd["text"].as_str().unwrap_or(""))),
            "send" => {
                let files: Vec<PathBuf> = cmd["files"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|f| f.as_str())
                            .map(PathBuf::from)
                            .collect()
                    })
                    .unwrap_or_default();
                need(self.send_files(&id, files))
            }
            "text" => need(self.send_text(&id, cmd["text"].as_str().unwrap_or(""))),
            "clip" => need(self.send_clip(&id)),
            "browse" => need(self.browse(&id)),
            "unmount" => {
                if let Some(m) = self.devs.get_mut(&id).and_then(|d| {
                    d.browse_at = None;
                    d.mounting = None;
                    d.mount.take()
                }) {
                    crate::plug::unmount(&m);
                    self.dirty = true;
                }
                Ok(())
            }
            "media" => need(self.phone_media(
                &id,
                cmd["action"].as_str().unwrap_or(""),
                cmd["player"].as_str(),
            )),
            "note-reply" => {
                self.note_reply(
                    &id,
                    cmd["key"].as_str().unwrap_or(""),
                    cmd["text"].as_str().unwrap_or(""),
                );
                Ok(())
            }
            "note-action" => {
                self.note_action(
                    &id,
                    cmd["key"].as_str().unwrap_or(""),
                    cmd["action"].as_str().unwrap_or(""),
                );
                Ok(())
            }
            "note-dismiss" => {
                self.note_dismiss(&id, cmd["key"].as_str().unwrap_or(""));
                Ok(())
            }
            "notes-clear" => {
                let keys: Vec<String> = self
                    .devs
                    .get(&id)
                    .map(|d| {
                        d.notes
                            .iter()
                            .filter(|n| n.clearable)
                            .map(|n| n.key.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                for k in keys {
                    self.note_dismiss(&id, &k);
                }
                Ok(())
            }
            _ => Err(tf!(
                "неизвестная команда: {}",
                "unknown command: {}",
                "comando desconhecido: {}",
                name
            )),
        };
        ok(r)
    }

    /// перечитать настройки: новое имя — новая визитка и переподключение
    fn reload(&mut self) {
        let old = self.cfg.clone();
        self.cfg = Cfg::load();
        if !self.cfg.enabled {
            self.quit = true;
            return;
        }
        self.firewall = crate::plug::firewall_hint();
        if self.cfg.device_name() != old.device_name() {
            self.lan.set_name(&self.cfg.device_name());
            for d in self.devs.values() {
                if let Some(l) = &d.link {
                    l.close();
                }
            }
            self.next_announce = Instant::now();
        }
        self.media_sync();
        self.dirty = true;
    }

    // ── передачи ─────────────────────────────────────────────────────────────

    pub fn new_xfer(
        &mut self,
        dev: &str,
        name: &str,
        incoming: bool,
        total: u64,
    ) -> (u64, link::Cancel) {
        self.next_id += 1;
        let cancel: link::Cancel = Default::default();
        self.xfers.push(Xfer {
            id: self.next_id,
            dev: dev.into(),
            name: name.into(),
            incoming,
            done: 0,
            total,
            state: "run",
            error: String::new(),
            path: None,
            cancel: cancel.clone(),
            ended: None,
            open: false,
            mtime: None,
        });
        self.dirty = true;
        (self.next_id, cancel)
    }

    fn xfer(&mut self, id: u64, p: Progress) {
        let Some(i) = self.xfers.iter().position(|x| x.id == id) else {
            return;
        };
        match p {
            Progress::Bytes(n) => self.xfers[i].done = n,
            Progress::Done(path) => {
                let x = &mut self.xfers[i];
                x.state = "done";
                x.done = x.total.max(x.done);
                x.ended = Some(Instant::now());
                x.path = Some(path.clone());
                if x.incoming {
                    let (name, open, dev) = (x.name.clone(), x.open, x.dev.clone());
                    let from = self
                        .devs
                        .get(&dev)
                        .map(|d| d.name.clone())
                        .unwrap_or_default();
                    if open && self.cfg.open_received {
                        crate::plug::open_received(&path);
                    }
                    let n = self.nt.show(&Note {
                        summary: &tf!(
                            "{}: файл получен",
                            "{}: file received",
                            "{}: arquivo recebido",
                            from
                        ),
                        body: &name,
                        actions: vec![
                            ("open".into(), tr("открыть").into()),
                            ("folder".into(), tr("показать в папке").into()),
                        ],
                        image: crate::plug::is_image(&path).then(|| path.display().to_string()),
                        ..Note::default()
                    });
                    self.track_shown(n, Shown::File(path));
                }
            }
            Progress::Failed(e) => {
                let x = &mut self.xfers[i];
                x.state = "failed";
                x.error = e.clone();
                x.ended = Some(Instant::now());
                if e != "cancelled" {
                    let name = x.name.clone();
                    self.nt.show(&Note {
                        summary: &tf!(
                            "{}: не передан",
                            "{}: not transferred",
                            "{}: não transferido",
                            name
                        ),
                        body: &e,
                        ..Note::default()
                    });
                }
            }
        }
        self.dirty = true;
    }

    fn shutdown(&mut self) {
        self.stop_ringing();
        let mounts: Vec<PathBuf> = self
            .devs
            .values_mut()
            .filter_map(|d| d.mount.take())
            .collect();
        for m in mounts {
            crate::plug::unmount(&m);
        }
        for d in self.devs.values() {
            if let Some(l) = &d.link {
                l.close();
            }
        }
        let ids: Vec<u32> = self.shown.keys().copied().collect();
        for n in ids {
            if matches!(
                self.shown.get(&n),
                Some(Shown::Pair(_)) | Some(Shown::Call(_)) | Some(Shown::Find)
            ) {
                self.nt.close(n);
            }
        }
        let _ = std::fs::remove_file(ipc::path());
        crate::plug::reap_children();
    }
}
