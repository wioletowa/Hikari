// Музыка: `playerctl -a -F metadata` сообщает о смене трека и паузе каждого плеера, список
// живых плееров — сигналы шины (NameOwnerChanged имён org.mpris.MediaPlayer2.*), без опроса.
// Показан и управляется один (`App::media_pick_sync`): выбранный в шапке всплывашки, пока жив, иначе
// заигравший последним (#24: вкладка YouTube на паузе не заслоняет Spotify). Обложка скачивается
// один раз и пикселизуется под стиль. Кнопки — playerctl -p <плеер> play-pause / next / previous.

use crate::app::{App, Msg, SKind};
use calloop::channel::Sender;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct MediaState {
    /// имя на шине без «org.mpris.MediaPlayer2.» (firefox.instance_1_61): для `playerctl -p`
    pub inst: String,
    pub player: String,
    pub status: String,
    pub artist: String,
    pub title: String,
    pub track_id: String,
    pub(crate) music_source: MusicSource,
    pub position_known: bool,
    pub album: String,
    pub art: String,
    pub length: f64,
    pub pos: f64,
    pub at: Instant,
    /// с каких пор играет: из играющих показан заигравший последним
    pub played: Option<Instant>,
    /// повтор: None, Playlist, Track (пусто — плеер не умеет)
    pub repeat: String,
    /// перемешивание; None — плеер не умеет
    pub shuffle: Option<bool>,
}

impl Default for MediaState {
    fn default() -> Self {
        MediaState {
            inst: String::new(),
            player: String::new(),
            status: String::new(),
            artist: String::new(),
            title: String::new(),
            track_id: String::new(),
            music_source: MusicSource::Unknown,
            position_known: false,
            album: String::new(),
            art: String::new(),
            length: 0.0,
            pos: 0.0,
            at: Instant::now(),
            played: None,
            repeat: String::new(),
            shuffle: None,
        }
    }
}

impl MediaState {
    pub fn playing(&self) -> bool {
        self.status == "Playing"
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum MusicSource {
    #[default]
    Unknown,
    YouTubeVideo,
    Spotify,
    SoundCloud,
    YouTubeMusic,
}

impl MusicSource {
    pub(crate) fn may_lookup(self) -> bool {
        matches!(self, Self::Spotify | Self::SoundCloud | Self::YouTubeMusic)
    }
}

impl MediaState {
    pub(crate) fn music_source(&self) -> MusicSource {
        self.music_source
    }
}

fn music_source(inst: &str, url: &str) -> MusicSource {
    use MusicSource::*;
    let url = url.trim();
    // Some playerctl versions quote strings printed from GVariant metadata.
    let url = url
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| url.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
        .unwrap_or(url);
    if let Some(id) = url.strip_prefix("spotify:track:") {
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Spotify;
        }
    }
    if let Some(web) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    {
        let end = web.find(['/', '?', '#']).unwrap_or(web.len());
        let (host, tail) = web.split_at(end);
        let host = host
            .strip_suffix(":443")
            .or_else(|| host.strip_suffix(":80"))
            .unwrap_or(host);
        let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
        let path = tail.split(['?', '#']).next().unwrap_or("");
        // Exact authority matches are intentional. No credentials, subdomain
        // guesses, redirects or MPRIS browser display names can grant access.
        return match host.as_str() {
            "music.youtube.com" if path == "/watch" => YouTubeMusic,
            "youtube.com"
            | "www.youtube.com"
            | "m.youtube.com"
            | "youtu.be"
            | "youtube-nocookie.com"
            | "www.youtube-nocookie.com" => YouTubeVideo,
            "open.spotify.com" if path.starts_with("/track/") && path.len() > 7 => Spotify,
            "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com" => {
                let mut parts = path.trim_matches('/').split('/');
                match (parts.next(), parts.next(), parts.next()) {
                    (Some(author), Some(track), None)
                        if !author.is_empty() && !track.is_empty() && track != "sets" =>
                    {
                        SoundCloud
                    }
                    _ => Unknown,
                }
            }
            _ => Unknown,
        };
    }
    // Native identifiers are valid only when not contradicted by concrete URI
    // evidence. Browser MPRIS identities/formatted metadata are not proof.
    if !url.is_empty() {
        return Unknown;
    }
    let inst = inst.split(".instance").next().unwrap_or("");
    match inst.to_ascii_lowercase().as_str() {
        "spotify" | "spotifyd" => Spotify,
        "soundcloud" => SoundCloud,
        "youtubemusic" | "youtube-music" => YouTubeMusic,
        "youtube" => YouTubeVideo,
        _ => Unknown,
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

pub fn spawn(tx: Sender<Msg>) {
    let t = tx.clone();
    std::thread::Builder::new()
        .name("mpris".into())
        .spawn(move || watch_players(t))
        .ok();
    std::thread::Builder::new()
        .name("media".into())
        .spawn(move || {
            // кто что умеет (повтор, перемешивание) — по одному вопросу шине на плеер
            let bus = zbus::blocking::Connection::session().ok();
            let mut caps: HashMap<String, (bool, bool)> = HashMap::new();
            loop {
                let fmt = "{{playerInstance}}\t{{playerName}}\t{{status}}\t{{artist}}\t{{title}}\t{{mpris:artUrl}}\t{{mpris:length}}\t{{position}}\t{{album}}\t{{loop}}\t{{shuffle}}\t{{mpris:trackid}}\t{{xesam:url}}";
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
                for l in BufReader::new(out).lines() {
                    let Ok(l) = l else { break };
                    let inst = l.split('\t').next().unwrap_or("");
                    // плееров не осталось — память о том, кто что умеет, тоже не нужна
                    let cap = if inst.is_empty() {
                        caps.clear();
                        (true, true)
                    } else {
                        *caps.entry(inst.to_string()).or_insert_with(|| player_caps(bus.as_ref(), inst))
                    };
                    let _ = tx.send(Msg::Media(parse_line(&l, cap)));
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

/// строка `playerctl metadata --format` → состояние; cap — (умеет повтор, умеет перемешивание)
fn parse_line(l: &str, cap: (bool, bool)) -> MediaState {
    let f: Vec<&str> = l.split('\t').collect();
    let g = |i: usize| f.get(i).copied().unwrap_or("").to_string();
    let position = f
        .get(7)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|n| n.is_finite() && *n >= 0.0);
    MediaState {
        inst: g(0),
        player: g(1),
        status: g(2),
        artist: g(3),
        title: g(4),
        album: g(8),
        art: g(5),
        length: g(6).parse::<f64>().unwrap_or(0.0) / 1e6,
        pos: position.unwrap_or(0.0) / 1e6,
        position_known: position.is_some(),
        track_id: g(11),
        music_source: music_source(
            f.first().copied().unwrap_or(""),
            f.get(12).copied().unwrap_or(""),
        ),
        at: Instant::now(),
        played: None,
        repeat: if cap.0 { g(9) } else { String::new() },
        shuffle: match g(10).as_str() {
            "true" if cap.1 => Some(true),
            "false" if cap.1 => Some(false),
            _ => None,
        },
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

fn keep_missing_position(old: &MediaState, new: &mut MediaState) {
    // A partial metadata update is not a seek. Retain the same clock only
    // while continuity is unambiguous; never borrow it from another track
    // or across a playback state transition.
    if !new.position_known && old.position_known && new.playing() && old.playing()
        && new.inst == old.inst && !new.track_id.is_empty() && new.track_id == old.track_id
        && new.title == old.title && new.artist == old.artist
    {
        new.position_known = true;
        new.pos = old.pos;
        new.at = old.at;
    }
}

impl App {
    /// строка плеера из playerctl: пустой inst — плееров не осталось
    pub fn media_got(&mut self, mut m: MediaState) {
        let ps = &mut self.st.players;
        if m.inst.is_empty() {
            ps.clear();
        } else {
            let old = ps.iter().position(|p| p.inst == m.inst);
            if let Some(i) = old {
                keep_missing_position(&ps[i], &mut m);
            }
            // заиграл другой плеер — ручной выбор отпускаем: показан тот, кого только что включили
            if mark_played(old.map(|i| &ps[i]), &mut m, Instant::now())
                && m.inst != self.st.media_pick
            {
                self.st.media_pick.clear();
            }
            match old {
                Some(i) => ps[i] = m,
                None => ps.push(m),
            }
        }
        self.media_pick_sync();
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
    pub fn media_ctl(&self, cmd: &str) {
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
        self.island_lyrics_tick();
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
        viz_wanted(self.media_visible() && self.st.media.playing());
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
    fn source_classification_is_local_and_fail_closed() {
        use MusicSource::*;
        for (inst, url, wanted) in [
            ("spotify", "", Spotify),
            ("spotifyd.instance123", "", Spotify),
            ("firefox.instance_1", "spotify:track:AbCd12", Spotify),
            (
                "chromium.instance123",
                "https://open.spotify.com/track/abcd?si=x",
                Spotify,
            ),
            ("SpotifyLike", "", Unknown),
            (
                "chromium",
                "https://soundcloud.com/creator/song",
                SoundCloud,
            ),
            (
                "soundcloud",
                "https://soundcloud.com/creator/sets/list",
                Unknown,
            ),
            (
                "firefox",
                "'https://music.youtube.com/watch?v=example'",
                YouTubeMusic,
            ),
            ("YoutubeMusic", "", YouTubeMusic),
            (
                "YoutubeMusic",
                "https://www.youtube.com/watch?v=example",
                YouTubeVideo,
            ),
            ("chromium", "https://youtu.be/example", YouTubeVideo),
            (
                "chromium",
                "https://www.youtube.com:443/watch?v=example",
                YouTubeVideo,
            ),
            (
                "chromium",
                "https://music.youtube.com.evil.invalid/watch?v=example",
                Unknown,
            ),
            (
                "chromium",
                "https://music.youtube.com@evil.invalid/watch?v=example",
                Unknown,
            ),
            ("soundcloud", "https://unrelated.invalid/a/track", Unknown),
            ("firefox", "", Unknown),
        ] {
            assert_eq!(music_source(inst, url), wanted, "{inst} {url}");
        }
        assert!(!YouTubeVideo.may_lookup());
        assert!(!Unknown.may_lookup());
    }

    #[test]
    fn parse_line_classifies_url_without_retaining_it() {
        let line = "firefox.instance1\tFirefox\tPlaying\tArtist\tTitle\t\t120000000\t4000000\tAlbum\t\t\t/track/id\thttps://music.youtube.com/watch?v=example";
        let parsed = parse_line(line, (false, false));
        assert_eq!(parsed.music_source(), MusicSource::YouTubeMusic);
        assert_eq!(parsed.track_id, "/track/id");
        assert_eq!(parsed.pos, 4.0);
    }

    #[test]
    fn absent_position_only_keeps_clock_for_the_same_playing_track() {
        let mut old=pl("spotify","Playing");
        old.track_id="/old".into();
        old.title="first".into();
        old.position_known=true;
        old.pos=42.;
        let mut partial=old.clone();
        partial.pos=0.;
        partial.position_known=false;
        keep_missing_position(&old,&mut partial);
        assert!(partial.position_known);
        assert_eq!(partial.pos,42.);
        assert_eq!(partial.at,old.at);
        partial.pos=2.;
        keep_missing_position(&old,&mut partial);
        assert_eq!(partial.pos,2.,"explicit seek is authoritative");
        partial.track_id="/new".into();
        partial.position_known=false;
        keep_missing_position(&old,&mut partial);
        assert!(!partial.position_known);
        partial.track_id=old.track_id.clone();
        partial.status="Paused".into();
        keep_missing_position(&old,&mut partial);
        assert!(!partial.position_known);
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
