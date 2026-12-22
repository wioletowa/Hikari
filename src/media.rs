// Музыка: `playerctl -a -F metadata` сообщает о смене трека и паузе каждого плеера, список
// живых плееров — сигналы шины (NameOwnerChanged имён org.mpris.MediaPlayer2.*), без опроса.
// Показан и управляется один (`App::media_pick_sync`): выбранный в шапке всплывашки, пока жив, иначе
// заигравший последним (#24: вкладка YouTube на паузе не заслоняет Spotify). Обложка скачивается
// один раз и пикселизуется под стиль. Кнопки — playerctl -p <плеер> play-pause / next / previous.

use crate::app::{App, Msg, SKind};
use crate::ui::Act;
use calloop::channel::Sender;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidgetControls {
    pub control: bool,
    pub play: bool,
    pub pause: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
}
impl WidgetControls {
    const PROPS: [&str; 6] = [
        "CanControl", "CanPlay", "CanPause", "CanGoPrevious", "CanGoNext", "CanSeek"
    ];

    fn from_properties(p: &HashMap<String, zbus::zvariant::OwnedValue>) -> Self {
        let has = |k| p.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or_default();
        Self {
            control: has("CanControl"),
            play: has("CanPlay"),
            pause: has("CanPause"),
            previous: has("CanGoPrevious"),
            next: has("CanGoNext"),
            seek: has("CanSeek"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MediaState {
    /// имя на шине без «org.mpris.MediaPlayer2.» (firefox.instance_1_61): для `playerctl -p`
    pub inst: String,
    pub player: String,
    pub status: String,
    pub artist: String,
    pub title: String,
    pub album: String,
    pub art: String,
    pub length: f64,
    /// прямой эфир: конца нет, length — 0, вместо полосы метка (widgets::live_mark)
    pub live: bool,
    pub pos: f64,
    pub at: Instant,
    /// недавние перемотки: когда и где трек был до каждой (after_seek)
    pub sought: Vec<(Instant, f64)>,
    /// с каких пор играет: из играющих показан заигравший последним
    pub played: Option<Instant>,
    /// повтор: None, Playlist, Track (пусто — плеер не умеет)
    pub repeat: String,
    /// перемешивание; None — плеер не умеет
    pub shuffle: Option<bool>,
    pub widget_controls: WidgetControls,
}

impl Default for MediaState {
    fn default() -> Self {
        MediaState {
            inst: String::new(),
            player: String::new(),
            status: String::new(),
            artist: String::new(),
            title: String::new(),
            album: String::new(),
            art: String::new(),
            length: 0.0,
            live: false,
            pos: 0.0,
            at: Instant::now(),
            sought: vec![],
            played: None,
            repeat: String::new(),
            shuffle: None,
            widget_controls: WidgetControls::default(),
        }
    }
}

impl MediaState {
    pub fn playing(&self) -> bool {
        self.status == "Playing"
    }
    pub fn can_widget(&self, action: &Act) -> bool {
        let caps = self.widget_controls;
        if !caps.control || self.inst.is_empty() {
            return false;
        }
        match action {
            Act::MediaPlay | Act::WidgetMusicToggle(..) => if self.playing() { caps.pause } else { caps.play },
            Act::MediaPrev => caps.previous,
            Act::MediaNext => caps.next,
            Act::MediaSeek => caps.seek && self.length.is_finite() && self.length > 0.0,
            _ => false,
        }
    }

    /// позиция сейчас, с; пока играет — идёт сама
    pub fn now_pos(&self) -> f64 {
        let p = if self.playing() {
            self.pos + self.at.elapsed().as_secs_f64()
        } else {
            self.pos
        };
        if self.length > 0.0 {
            p.min(self.length)
        } else {
            p
        }
    }
}

pub fn viz_wanted(on: bool) {
    crate::audio::viz_wanted(on);
}

/// команда плееру inst (play-pause, next, position 12.5…) в своей нити; пустой — тому, кого выберет playerctl
fn playerctl(inst: &str, args: Vec<String>) {
    let mut c = Command::new("playerctl");
    if !inst.is_empty() {
        c.args(["-p", inst]);
    }
    c.args(args).stdout(Stdio::null()).stderr(Stdio::null());
    std::thread::spawn(move || {
        let _ = c.status();
    });
}

pub fn ctl(inst: &str, cmd: &str) {
    playerctl(inst, vec![cmd.into()]);
}

/// повтор по кругу: нет → весь список → трек → нет
pub fn repeat_next(inst: &str, cur: &str) -> &'static str {
    let next = match cur {
        "Playlist" => "Track",
        "Track" => "None",
        _ => "Playlist",
    };
    playerctl(inst, vec!["loop".into(), next.into()]);
    next
}

pub fn shuffle_toggle(inst: &str) {
    playerctl(inst, vec!["shuffle".into(), "Toggle".into()]);
}

/// перемотать на позицию, с (плеер без CanSeek просто не послушается)
pub fn seek(inst: &str, secs: f64) {
    playerctl(
        inst,
        vec!["position".into(), format!("{:.2}", secs.max(0.0))],
    );
}

const MPRIS: &str = "org.mpris.MediaPlayer2.";

/// живые плееры по шине: сразу и при каждом приходе или уходе (NameOwnerChanged их имён); соединение
/// своё, нить спит на сокете — простоя не стоит. Шины нет — список ведёт сам playerctl (пустая строка)
fn watch_players(tx: Sender<Msg>) {
    use zbus::blocking::{fdo::DBusProxy, Connection, MessageIterator};
    let Ok(c) = Connection::session() else { return };
    let list = |c: &Connection| -> Vec<String> {
        DBusProxy::new(c)
            .ok()
            .and_then(|p| p.list_names().ok())
            .unwrap_or_default()
            .iter()
            .filter_map(|n| n.as_str().strip_prefix(MPRIS).map(String::from))
            .collect()
    };
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")
        .and_then(|b| b.interface("org.freedesktop.DBus"))
        .and_then(|b| b.member("NameOwnerChanged"))
        .and_then(|b| b.arg0ns(MPRIS.trim_end_matches('.')));
    let Ok(rule) = rule.map(|b| b.build()) else {
        return;
    };
    let Ok(it) = MessageIterator::for_match_rule(rule, &c, Some(16)) else {
        return;
    };
    let _ = tx.send(Msg::Players(list(&c)));
    for m in it {
        if m.is_err() {
            continue;
        }
        if tx.send(Msg::Players(list(&c))).is_err() {
            return;
        }
    }
}

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

fn widget_controls(bus: Option<&zbus::blocking::Connection>, inst: &str) -> WidgetControls {
    let Some(c) = bus.filter(|_| !inst.is_empty()) else {
        return WidgetControls::default();
    };
    let dest = format!("{MPRIS}{inst}");
    c.call_method(Some(dest.as_str()), PATH, Some(PROPERTIES), "GetAll", &(PLAYER,))
        .ok()
        .and_then(|reply| reply.body().deserialize().ok())
        .map_or_else(WidgetControls::default, |properties| WidgetControls::from_properties(&properties))
}

/// Кнопки нового виджета обновляются и от чистой смены Can*: трек и статус
/// могут остаться прежними. Запрашиваем свойства только замеченного плеера.
fn watch_widget_controls(tx: Sender<Msg>) {
    use zbus::blocking::{fdo::DBusProxy, MessageIterator};
    let Ok(c) = zbus::blocking::connection::Builder::session()
        .map(|b| b.method_timeout(std::time::Duration::from_secs(2)))
        .and_then(|b| b.build()) else { return };
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal)
        .interface(PROPERTIES).and_then(|b| b.member("PropertiesChanged"))
        .and_then(|b| b.path(PATH)).and_then(|b| b.arg(0, PLAYER)).map(|b| b.build());
    let Ok(rule) = rule else { return };
    let Ok(messages) = MessageIterator::for_match_rule(rule, &c, Some(16)) else { return };
    let Ok(dbus) = DBusProxy::new(&c) else { return };
    for m in messages.flatten() {
        let Ok((_, changed, invalidated)) = m.body().deserialize::<(
            String, HashMap<String, zbus::zvariant::OwnedValue>, Vec<String>,
        )>() else { continue };
        if !WidgetControls::PROPS.iter().any(|&p| changed.contains_key(p) || invalidated.iter().any(|i| i == p)) {
            continue;
        }
        let header = m.header();
        let Some(sender) = header.sender() else { continue };
        for name in dbus.list_names().unwrap_or_default() {
            let Some(inst) = name.as_str().strip_prefix(MPRIS) else { continue };
            if dbus.get_name_owner(name.clone().into()).is_ok_and(|owner| owner.as_str() == sender.as_str()) {
                if tx.send(Msg::MediaWidgetControls(inst.into(), widget_controls(Some(&c), inst))).is_err() {
                    return;
                }
            }
        }
    }
}

pub fn spawn(tx: Sender<Msg>) {
    let caps_tx = tx.clone();
    std::thread::Builder::new()
        .name("mpris-controls".into())
        .spawn(move || watch_widget_controls(caps_tx))
        .ok();
    let t = tx.clone();
    std::thread::Builder::new()
        .name("mpris".into())
        .spawn(move || watch_players(t))
        .ok();
    std::thread::Builder::new()
        .name("media".into())
        .spawn(move || {
            // кто что умеет (повтор, перемешивание) — по одному вопросу шине на плеер
            let bus = zbus::blocking::connection::Builder::session()
                .map(|b| b.method_timeout(std::time::Duration::from_secs(2)))
                .and_then(|b| b.build()).ok();
            let mut caps: HashMap<String, (bool, bool)> = HashMap::new();
            loop {
                let fmt = "{{playerInstance}}\t{{playerName}}\t{{status}}\t{{artist}}\t{{title}}\t{{mpris:artUrl}}\t{{mpris:length}}\t{{position}}\t{{album}}\t{{loop}}\t{{shuffle}}";
                // -a: строки всех плееров, не только «главного» по мнению playerctl; пустая — плееров не осталось
                let Ok(mut c) = crate::proc::owned(Command::new("playerctl").args(["-a", "-F", "metadata", "--format", fmt]).stdout(Stdio::piped()).stderr(Stdio::null())).spawn() else {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    continue;
                };
                let Some(out) = c.stdout.take() else {
                    let _ = c.kill();
                    let _ = c.wait();
                    continue;
                };
                // -F на старте печатает строку только одного плеера: игравший до запуска шелла остался
                // бы невидим до своего следующего события. Поэтому сперва разовый опрос всех; слежение
                // уже запущено, и перемены за это время ждут в его выводе
                let now = Command::new("playerctl").args(["-a", "metadata", "--format", fmt]).stderr(Stdio::null()).output();
                let now = now.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
                let first = now.lines().filter(|l| !l.is_empty()).map(|l| Ok(l.to_string()));
                for l in first.chain(BufReader::new(out).lines()) {
                    let Ok(l) = l else { break };
                    let inst = l.split('\t').next().unwrap_or("");
                    // плееров не осталось — память о том, кто что умеет, тоже не нужна
                    let cap = if inst.is_empty() {
                        caps.clear();
                        (true, true)
                    } else {
                        *caps.entry(inst.to_string()).or_insert_with(|| player_caps(bus.as_ref(), inst))
                    };
                    let mut m = parse_line(&l, cap);
                    m.widget_controls = widget_controls(bus.as_ref(), inst);
                    let _ = tx.send(Msg::Media(m));
                }
                let _ = c.wait();
                let _ = tx.send(Msg::Media(MediaState::default()));
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        })
        .ok();
}

/// умеет ли плеер повтор и перемешивание: playerctl без этих свойств печатает `None` и `false`, как
/// будто они есть (Firefox), поэтому спрашиваем сам плеер. Шины нет — считаем, что умеет
fn player_caps(bus: Option<&zbus::blocking::Connection>, inst: &str) -> (bool, bool) {
    let Some(c) = bus.filter(|_| !inst.is_empty()) else {
        return (true, true);
    };
    let dest = format!("{MPRIS}{inst}");
    let has = |prop: &str| {
        c.call_method(
            Some(dest.as_str()),
            "/org/mpris/MediaPlayer2",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.mpris.MediaPlayer2.Player", prop),
        )
        .is_ok()
    };
    (has("LoopStatus"), has("Shuffle"))
}

/// длина трека в секундах и эфир ли это: у бесконечного потока браузеры шлют предел i64 (около
/// 292 тысяч лет). Месяц — заведомо больше любой записи
fn track_length(us: &str) -> (f64, bool) {
    let s = us.parse::<f64>().unwrap_or(0.0) / 1e6;
    if s > 30.0 * 86400.0 {
        (0.0, true)
    } else {
        (s, false)
    }
}

/// строка `playerctl metadata --format` → состояние; cap — (умеет повтор, умеет перемешивание)
fn parse_line(l: &str, cap: (bool, bool)) -> MediaState {
    let (length, live) = track_length(l.split('\t').nth(6).unwrap_or(""));
    let f: Vec<&str> = l.split('\t').collect();
    let g = |i: usize| f.get(i).copied().unwrap_or("").to_string();
    MediaState {
        inst: g(0),
        player: g(1),
        status: g(2),
        artist: g(3),
        title: g(4),
        album: g(8),
        art: g(5),
        length,
        live,
        pos: g(7).parse::<f64>().unwrap_or(0.0) / 1e6,
        at: Instant::now(),
        played: None,
        sought: vec![],
        repeat: if cap.0 { g(9) } else { String::new() },
        shuffle: match g(10).as_str() {
            "true" if cap.1 => Some(true),
            "false" if cap.1 => Some(false),
            _ => None,
        },
        widget_controls: WidgetControls::default(),
    }
}

/// сторона гладкой обложки для карточки музыки без пикселизации
pub const ART_BIG: u32 = 256;

/// обложка: файл или ссылка → 64×64 клетками по 2 px
/// net: обложки по сети разрешены (агенты → «обложки из сети»)
pub fn fetch_art(url: String, net: bool, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let data = if let Some(p) = url.strip_prefix("file://") {
            // путь даёт плеер: только обычный файл и не больше потолка (не /dev/zero)
            crate::icons::uri_path(&url)
                .or_else(|| Some(p.into()))
                .and_then(|p| hikari_px::paths::read_capped(&p, crate::icons::MAX_FILE))
        } else if net && (url.starts_with("https://") || url.starts_with("http://")) {
            // только http(s) и при переадресации, размер с потолком, без чужих конфигов curl (-q)
            let max = crate::icons::MAX_FILE.to_string();
            Command::new("curl")
                .args([
                    "-q",
                    "-sfL",
                    "--max-time",
                    "8",
                    "--max-redirs",
                    "3",
                    "--proto",
                    "=http,https",
                    "--proto-redir",
                    "=https",
                    "--max-filesize",
                    &max,
                    "--",
                    &url,
                ])
                .output()
                .ok()
                .map(|o| o.stdout)
                .filter(|d| !d.is_empty() && d.len() as u64 <= crate::icons::MAX_FILE)
        } else {
            None
        };
        let img = data
            .and_then(|d| crate::icons::decode(&d, crate::icons::MAX_DECODE))
            .map(|i| {
                // не квадрат (16:9 у видео) — середина по меньшей стороне, без растяжения
                let mut rgba = i.to_rgba8();
                let (w, h) = rgba.dimensions();
                if w != h {
                    let s = w.min(h);
                    rgba = image::imageops::crop_imm(&rgba, (w - s) / 2, (h - s) / 2, s, s)
                        .to_image();
                }
                let small =
                    image::imageops::resize(&rgba, 32, 32, image::imageops::FilterType::Triangle);
                let big =
                    image::imageops::resize(&small, 64, 64, image::imageops::FilterType::Nearest);
                // гладкая — для плашки в обзоре (ovmedia.rs): там обложка не пикселизуется
                let hd = image::imageops::resize(
                    &rgba,
                    crate::ovmedia::ART,
                    crate::ovmedia::ART,
                    image::imageops::FilterType::Lanczos3,
                );
                let large = image::imageops::resize(
                    &rgba,
                    ART_BIG,
                    ART_BIG,
                    image::imageops::FilterType::Lanczos3,
                );
                (
                    crate::icons::from_rgba(&big),
                    crate::icons::from_rgba(&hd),
                    crate::icons::from_rgba(&large),
                )
            });
        let _ = tx.send(Msg::Art(url, img));
    });
}

/// новая строка плеера: «заиграл» — переход в Playing (не каждая смена трека); пауза метку не
/// стирает, иначе бар перепрыгнул бы на другой играющий и следующая play/pause ушла бы ему. true — заиграл
fn mark_played(old: Option<&MediaState>, m: &mut MediaState, now: Instant) -> bool {
    let started = m.playing() && !old.is_some_and(|o| o.playing());
    m.played = if started {
        Some(now)
    } else {
        old.and_then(|o| o.played)
    };
    started
}

/// сколько секунд после перемотки не верить прежней позиции
const SOUGHT: f64 = 1.5;

impl MediaState {
    /// перемотать показанное на pos и запомнить, откуда
    pub fn seek_to(&mut self, pos: f64, now: Instant) {
        let was = self.now_pos();
        self.sought
            .retain(|s| now.saturating_duration_since(s.0).as_secs_f64() <= SOUGHT);
        self.sought.push((now, was));
        self.pos = pos;
        self.at = now;
    }
}

/// после перемотки плеер ещё с секунду может слать прежнюю позицию: такую строку не слушать,
/// иначе бегунок прыгает назад и снова вперёд
fn after_seek(old: &MediaState, m: &mut MediaState, now: Instant) {
    if old.title != m.title {
        return;
    }
    let gone = |at: Instant| now.saturating_duration_since(at).as_secs_f64();
    m.sought = old.sought.iter().copied().filter(|s| gone(s.0) <= SOUGHT).collect();
    let here = old.now_pos();
    // прежний ход трека: от was до was + сколько прошло. Перемоток подряд бывает несколько, и
    // запоздать может строка от любой
    let stale = m
        .sought
        .iter()
        .any(|&(at, was)| m.pos > was - 1.0 && m.pos < was + gone(at) + 1.0);
    if stale && (m.pos - here).abs() > 1.0 {
        m.pos = here;
        m.at = now;
    }
}

/// кого показывать: выбранного руками, пока он жив; иначе того, кто заиграл последним; иначе
/// обновлённого последним
fn pick<'a>(ps: &'a [MediaState], picked: &str) -> Option<&'a MediaState> {
    ps.iter()
        .find(|p| !picked.is_empty() && p.inst == picked)
        .or_else(|| {
            ps.iter()
                .filter(|p| p.played.is_some())
                .max_by_key(|p| p.played)
        })
        .or_else(|| ps.iter().max_by_key(|p| p.at))
}

impl App {
    /// строка плеера из playerctl: пустой inst — плееров не осталось
    pub fn media_got(&mut self, mut m: MediaState) {
        let ps = &mut self.st.players;
        if m.inst.is_empty() {
            ps.clear();
        } else {
            let old = ps.iter().position(|p| p.inst == m.inst);
            // заиграл другой плеер — ручной выбор отпускаем: показан тот, кого только что включили
            if mark_played(old.map(|i| &ps[i]), &mut m, Instant::now())
                && m.inst != self.st.media_pick
            {
                self.st.media_pick.clear();
            }
            match old {
                Some(i) => {
                    after_seek(&ps[i], &mut m, Instant::now());
                    ps[i] = m;
                }
                None => ps.push(m),
            }
        }
        self.media_pick_sync();
    }

    pub fn media_widget_controls(&mut self, inst: &str, controls: WidgetControls) {
        if let Some(p) = self.st.players.iter_mut().find(|p| p.inst == inst) {
            p.widget_controls = controls;
        }
        if self.st.media.inst != inst || self.st.media.widget_controls == controls {
            return;
        }
        self.st.media.widget_controls = controls;
        let ids: Vec<_> = self.st.set.widgets.iter()
            .filter(|w| crate::widgets::styled_media(w))
            .map(|w| w.id).collect();
        self.dirty_where(|k| matches!(k, SKind::Widget(id) if ids.contains(id)));
    }

    /// Клик/отпускание могло прийти между сменой возможностей и новой отрисовкой.
    pub(crate) fn widget_media_rejects(&self, sid: u32, act: &Act) -> bool {
        let Some(SKind::Widget(id)) = self.surf_kind(sid) else { return false };
        self.st.set.widgets.iter().any(|w| w.id == id && crate::widgets::styled_media(w))
            && (self.st.editing || !self.st.media.can_widget(act))
    }

    /// список живых плееров с шины: ушедшие забываются (playerctl об уходе не всегда скажет)
    pub fn media_players(&mut self, live: Vec<String>) {
        self.st.players.retain(|p| live.contains(&p.inst));
        self.media_pick_sync();
    }

    /// следующий (d = 1) или прошлый (-1) плеер — выбран, пока жив (шапка всплывашки, `msg media player`)
    pub fn media_step(&mut self, d: i32) {
        let ps = &self.st.players;
        if ps.len() < 2 {
            return;
        }
        let n = ps.len() as i32;
        let i = ps
            .iter()
            .position(|p| p.inst == self.st.media.inst)
            .unwrap_or(0) as i32;
        self.st.media_pick = ps[(i + d).rem_euclid(n) as usize].inst.clone();
        self.media_pick_sync();
    }

    /// команда показанному плееру: кнопки, бар, медиаклавиши (`msg media …`)
    pub fn media_ctl(&mut self, cmd: &str) {
        // трек вернут в начало или сменят: новая позиция — не запоздавшая, даже если перемотали
        // только что и как раз оттуда
        if !matches!(cmd, "play" | "pause" | "play-pause") {
            self.media_patch(|m| m.sought.clear());
        }
        ctl(&self.st.media.inst, cmd);
    }

    /// показать того, кого выбирает `pick` (ушедший выбранный забывается)
    pub fn media_pick_sync(&mut self) {
        let ps = &self.st.players;
        if !ps.iter().any(|p| p.inst == self.st.media_pick) {
            self.st.media_pick.clear();
        }
        let cur = pick(ps, &self.st.media_pick).cloned().unwrap_or_default();
        if !cur.art.is_empty() && !self.st.art.contains_key(&cur.art) {
            // обложки прошлых треков не копим: за долгий вечер с плеером их были бы тысячи
            if self.st.art.len() >= 8 {
                let keep = self.st.media.art.clone();
                self.st.art.retain(|k, _| *k == keep);
                self.st.art_hd.retain(|k, _| *k == keep);
                self.st.art_big.retain(|k, _| *k == keep);
            }
            self.st.art.insert(cur.art.clone(), None);
            fetch_art(cur.art.clone(), self.st.set.media_art_net, self.tx.clone());
        }
        let old = std::mem::replace(&mut self.st.media, cur);
        self.island_track(&old.title);
        self.viz_sync();
        self.ovmedia_sync();
        self.dirty_where(|k| {
            matches!(
                k,
                SKind::Bar | SKind::Popup | SKind::Widget(_) | SKind::OvMedia
            )
        });
    }

    /// эквалайзер где-то виден: захвату звука (parec) есть для кого работать
    pub fn media_visible(&self) -> bool {
        self.st.set.viz_placed()
            || crate::popups::shows_viz(&self.st)
            || crate::island::shows_viz(&self.st)
    }

    /// захват звука для эквалайзера — пока тот где-то виден и музыка играет
    pub fn viz_sync(&self) {
        let visible = if self.st.config_test.is_some() {
            self.st.runtime_settings().viz_placed()
        } else {
            self.media_visible()
        };
        viz_wanted(visible && self.st.media.playing());
    }

    /// поправить показанный плеер и его запись в списке плееров
    pub fn media_patch(&mut self, f: impl Fn(&mut MediaState)) {
        f(&mut self.st.media);
        let inst = self.st.media.inst.clone();
        if let Some(p) = self.st.players.iter_mut().find(|p| p.inst == inst) {
            f(p);
        }
        self.dirty(&SKind::Popup);
        self.dirty(&SKind::OvMedia);
    }

    /// эквалайзер поменялся: захват звука — если он виден
    pub fn media_sync(&mut self) {
        self.viz_sync();
        self.dirty_where(|k| matches!(k, SKind::Popup | SKind::Bar));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn pl(inst: &str, status: &str) -> MediaState {
        MediaState {
            inst: inst.into(),
            status: status.into(),
            ..Default::default()
        }
    }
    // строка playerctl: как media_got, без App
    fn got(ps: &mut Vec<MediaState>, picked: &mut String, mut m: MediaState, now: Instant) {
        let old = ps.iter().position(|p| p.inst == m.inst);
        if mark_played(old.map(|i| &ps[i]), &mut m, now) && m.inst != *picked {
            picked.clear();
        }
        match old {
            Some(i) => ps[i] = m,
            None => ps.push(m),
        }
    }
    fn shown(ps: &[MediaState], picked: &str) -> String {
        pick(ps, picked).map(|p| p.inst.clone()).unwrap_or_default()
    }

    #[test]
    fn follows_the_last_to_start_and_keeps_it_paused() {
        let t = Instant::now();
        let (mut ps, mut picked) = (vec![], String::new());
        got(&mut ps, &mut picked, pl("spotify", "Playing"), t);
        got(
            &mut ps,
            &mut picked,
            pl("firefox", "Paused"),
            t + Duration::from_secs(1),
        );
        assert_eq!(
            shown(&ps, &picked),
            "spotify",
            "a paused tab does not take over"
        );
        got(
            &mut ps,
            &mut picked,
            pl("firefox", "Playing"),
            t + Duration::from_secs(2),
        );
        assert_eq!(shown(&ps, &picked), "firefox", "the one started last");
        got(
            &mut ps,
            &mut picked,
            pl("firefox", "Paused"),
            t + Duration::from_secs(3),
        );
        assert_eq!(
            shown(&ps, &picked),
            "firefox",
            "paused, it stays: play-pause resumes it"
        );
        got(
            &mut ps,
            &mut picked,
            pl("spotify", "Playing"),
            t + Duration::from_secs(4),
        );
        assert_eq!(
            shown(&ps, &picked),
            "firefox",
            "a new track of a player still playing is no start"
        );
    }

    #[test]
    fn a_pick_lasts_until_another_starts() {
        let t = Instant::now();
        let (mut ps, mut picked) = (vec![], String::new());
        got(&mut ps, &mut picked, pl("spotify", "Playing"), t);
        got(
            &mut ps,
            &mut picked,
            pl("firefox", "Playing"),
            t + Duration::from_secs(1),
        );
        picked = "spotify".into();
        assert_eq!(shown(&ps, &picked), "spotify");
        got(
            &mut ps,
            &mut picked,
            pl("firefox", "Paused"),
            t + Duration::from_secs(2),
        );
        got(
            &mut ps,
            &mut picked,
            pl("firefox", "Playing"),
            t + Duration::from_secs(3),
        );
        assert_eq!(shown(&ps, &picked), "firefox", "started again: shown");
        assert!(picked.is_empty());
        assert_eq!(shown(&[], ""), "");
    }

    #[test]
    fn repeat_and_shuffle_only_when_the_player_has_them() {
        // Firefox: свойств LoopStatus и Shuffle нет, а playerctl всё равно печатает None и false
        let l = "firefox.instance_1_61\tfirefox\tPlaying\ta\tt\t\t1000000\t0\t\tNone\tfalse";
        let m = parse_line(l, (false, false));
        assert_eq!((m.repeat.as_str(), m.shuffle), ("", None));
        let m = parse_line(l, (true, true));
        assert_eq!((m.repeat.as_str(), m.shuffle), ("None", Some(false)));
        assert_eq!((m.inst.as_str(), m.length), ("firefox.instance_1_61", 1.0));
        assert_eq!(parse_line("", (true, true)).inst, "");
    }
}

#[cfg(test)]
mod after_seek_tests {
    use super::*;

    #[test]
    fn endless_stream_is_live_and_has_no_length() {
        assert_eq!(track_length("9223372036854000000"), (0.0, true));
        assert_eq!(track_length("121000000"), (121.0, false));
        // десятичасовая запись — не эфир; длины нет — просто неизвестна
        assert_eq!(track_length("36000000000"), (36000.0, false));
        assert_eq!(track_length(""), (0.0, false));
    }

    fn at(pos: f64) -> MediaState {
        MediaState { title: "t".into(), length: 200.0, pos, ..parse_line("", (false, false)) }
    }

    #[test]
    fn stale_position_is_ignored_only_right_after_a_seek() {
        let now = Instant::now();
        let mut old = at(120.0);
        let got = |old: &MediaState, pos: f64, title: &str| {
            let mut m = at(pos);
            m.title = title.into();
            after_seek(old, &mut m, now);
            m.pos
        };
        // не перематывали — плееру верим
        assert_eq!(got(&old, 40.0, "t"), 40.0);
        old.sought = vec![(now, 40.0)];
        assert_eq!(got(&old, 40.3, "t"), 120.0);
        // новое место, чужая перемотка и другой трек — тоже верим
        assert_eq!(got(&old, 120.4, "t"), 120.4);
        assert_eq!(got(&old, 80.0, "t"), 80.0);
        assert_eq!(got(&old, 40.0, "u"), 40.0);
        old.sought = now
            .checked_sub(std::time::Duration::from_secs(3))
            .map(|t| (t, 40.0))
            .into_iter()
            .collect();
        assert_eq!(got(&old, 40.3, "t"), 40.3);
    }

    /// две перемотки подряд: строка от места до первой — тоже запоздавшая
    #[test]
    fn second_seek_remembers_where_the_first_began() {
        let now = Instant::now();
        let mut old = at(40.0);
        old.seek_to(120.0, now);
        old.seek_to(60.0, now);
        let mut m = at(40.7);
        after_seek(&old, &mut m, now);
        assert_eq!(m.pos, 60.0);
        assert_eq!(m.sought.len(), 2);
    }
}
