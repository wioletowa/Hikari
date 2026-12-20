// Музыка в обе стороны. Плееры телефона видны здесь (что играет, назад/пауза/вперёд). А телефон —
// пульт здешних плееров: список, что играет, громкость, перемотка (через playerctl; за изменениями
// следит один `playerctl -F`, и только пока на связи телефон, которому это нужно).

use crate::hub::{Ev, Hub, PhonePlayer};
use crate::plug::output;
use crate::proto::Packet;
use crate::tr;
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::Instant;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PcPlayer {
    /// имя для телефона (Spotify, Firefox)
    pub name: String,
    /// экземпляр для playerctl -p
    pub inst: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub pos_ms: i64,
    pub len_ms: i64,
    pub volume: i64,
}

/// долгоживущий помощник (`playerctl -F`, `wl-paste --watch`), пока нужен; гасится вместе с группой процессов
pub struct Watch(Child);

impl Watch {
    pub fn new(c: Child) -> Watch {
        Watch(c)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: сигнал своей группе процессов
        unsafe { libc::kill(-(self.0.id() as i32), libc::SIGTERM) };
        let _ = self.0.wait();
    }
}

const FMT: &str = "{{playerInstance}}\t{{status}}\t{{title}}\t{{artist}}\t{{album}}\t{{position}}\t{{mpris:length}}\t{{volume}}";

/// имя экземпляра плеера по-человечески: firefox.instance_1_42 → Firefox
fn pretty(inst: &str) -> String {
    let base = inst.split('.').next().unwrap_or(inst);
    let mut c = base.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => inst.to_string(),
    }
}

fn parse(line: &str) -> Option<PcPlayer> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < 8 || f[0].is_empty() {
        return None;
    }
    let num = |s: &str| s.trim().parse::<f64>().unwrap_or(0.0);
    Some(PcPlayer {
        name: pretty(f[0]),
        inst: f[0].into(),
        status: f[1].into(),
        title: f[2].into(),
        artist: f[3].into(),
        album: f[4].into(),
        pos_ms: (num(f[5]) / 1000.0) as i64,
        len_ms: (num(f[6]) / 1000.0) as i64,
        volume: (num(f[7]) * 100.0).round() as i64,
    })
}

/// все здешние плееры сейчас
fn players() -> Vec<PcPlayer> {
    output("playerctl", &["-a", "-f", FMT, "metadata"])
        .lines()
        .filter_map(parse)
        .collect()
}

fn watch(tx: Sender<Ev>) -> Option<Watch> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new("playerctl")
        .args(["-a", "-F", "-f", FMT, "metadata"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let out = c.stdout.take()?;
    std::thread::Builder::new()
        .name("playerctl".into())
        .spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(p) = parse(&line) {
                    if tx.send(Ev::PcMedia(p)).is_err() {
                        return;
                    }
                }
            }
        })
        .ok()?;
    Some(Watch(c))
}

fn now_playing(p: &PcPlayer) -> Packet {
    Packet::new(
        "kdeconnect.mpris",
        json!({
            "player": p.name, "title": p.title, "artist": p.artist, "album": p.album,
            "isPlaying": p.status == "Playing", "pos": p.pos_ms, "length": p.len_ms, "volume": p.volume,
            "canPause": true, "canPlay": true, "canGoNext": true, "canGoPrevious": true, "canSeek": p.len_ms > 0,
        }),
    )
}

impl Hub {
    /// кому из устройств на связи нужен пульт здешней музыки
    fn remotes(&self) -> Vec<String> {
        if !self.cfg.media_remote {
            return vec![];
        }
        self.devs
            .values()
            .filter(|d| d.online() && self.paired(&d.id) && d.peer.takes("kdeconnect.mpris"))
            .map(|d| d.id.clone())
            .collect()
    }

    /// завести или погасить слежение за плеерами
    pub fn media_sync(&mut self) {
        let want = !self.remotes().is_empty() && crate::plug::have("playerctl");
        if want && self.media_watch.is_none() {
            self.pc_players = players();
            self.media_watch = watch(self.tx.clone());
        } else if !want {
            self.media_watch = None;
        }
        self.clip_sync();
    }

    pub fn pc_media_changed(&mut self, p: PcPlayer) {
        let new = !self.pc_players.iter().any(|x| x.inst == p.inst);
        match self.pc_players.iter_mut().find(|x| x.inst == p.inst) {
            Some(x) if *x == p => return,
            Some(x) => *x = p.clone(),
            None => self.pc_players.push(p.clone()),
        }
        if new {
            self.pc_players = players();
        }
        let list: Vec<String> = self.pc_players.iter().map(|x| x.name.clone()).collect();
        for id in self.remotes() {
            if let Some(d) = self.devs.get(&id) {
                if new {
                    d.send(&Packet::new(
                        "kdeconnect.mpris",
                        json!({"playerList": list, "supportAlbumArtPayload": false}),
                    ));
                }
                d.send(&now_playing(&p));
            }
        }
    }

    /// телефон управляет здешним плеером
    pub fn on_media_request(&mut self, id: &str, p: &Packet) {
        if !self.cfg.media_remote {
            return;
        }
        let name = p.str("player").to_string();
        if self.media_watch.is_none() || p.bool("requestPlayerList") {
            self.pc_players = players();
        }
        let player = self.pc_players.iter().find(|x| x.name == name).cloned();
        let Some(d) = self.devs.get(id) else { return };
        if p.bool("requestPlayerList") || player.is_none() {
            let list: Vec<String> = self.pc_players.iter().map(|x| x.name.clone()).collect();
            d.send(&Packet::new(
                "kdeconnect.mpris",
                json!({"playerList": list, "supportAlbumArtPayload": false}),
            ));
            if player.is_none() {
                return;
            }
        }
        let Some(pl) = player else { return };
        let inst = pl.inst.clone();
        let ctl = |args: &[&str]| {
            let mut a = vec!["-p", &inst];
            a.extend_from_slice(args);
            crate::plug::spawn(Command::new("playerctl").args(&a));
        };
        match p.str("action") {
            "PlayPause" => ctl(&["play-pause"]),
            "Play" => ctl(&["play"]),
            "Pause" => ctl(&["pause"]),
            "Stop" => ctl(&["stop"]),
            "Next" => ctl(&["next"]),
            "Previous" => ctl(&["previous"]),
            _ => {}
        }
        if let Some(v) = p.int("setVolume") {
            ctl(&["volume", &format!("{:.2}", v.clamp(0, 100) as f64 / 100.0)]);
        }
        if let Some(us) = p.int("Seek") {
            let s = us as f64 / 1_000_000.0;
            ctl(&[
                "position",
                &format!("{:.1}{}", s.abs(), if s < 0.0 { "-" } else { "+" }),
            ]);
        }
        if let Some(ms) = p.int("SetPosition") {
            ctl(&["position", &format!("{:.1}", ms.max(0) as f64 / 1000.0)]);
        }
        if p.bool("requestNowPlaying") || p.bool("requestVolume") {
            d.send(&now_playing(&pl));
        }
    }

    /// плееры телефона: список или что играет в одном из них
    pub fn on_phone_media(&mut self, id: &str, p: &Packet) {
        let Some(d) = self.devs.get_mut(id) else {
            return;
        };
        if p.has("playerList") {
            let list = p.strings("playerList");
            d.players.retain(|x| list.contains(&x.name));
            for n in &list {
                if !d.players.iter().any(|x| &x.name == n) {
                    d.players.push(PhonePlayer {
                        name: n.clone(),
                        ..Default::default()
                    });
                }
            }
            if !list.contains(&d.player) {
                d.player = list.first().cloned().unwrap_or_default();
            }
            for n in &list {
                d.send(&Packet::new(
                    "kdeconnect.mpris.request",
                    json!({"player": n, "requestNowPlaying": true, "requestVolume": true}),
                ));
            }
        }
        let name = p.str("player").to_string();
        if name.is_empty() {
            self.dirty = true;
            return;
        }
        let x = match d.players.iter_mut().find(|x| x.name == name) {
            Some(x) => x,
            None => {
                d.players.push(PhonePlayer {
                    name: name.clone(),
                    ..Default::default()
                });
                d.players.last_mut().unwrap_or_else(|| unreachable!())
            }
        };
        if p.has("title") {
            x.title = p.str("title").into();
            x.artist = p.str("artist").into();
            x.album = p.str("album").into();
        }
        if p.has("isPlaying") {
            x.playing = p.bool("isPlaying");
        }
        if let Some(v) = p.int("pos") {
            x.pos = v;
            x.at = Some(Instant::now());
        }
        if let Some(v) = p.int("length") {
            x.length = v;
        }
        if let Some(v) = p.int("volume") {
            x.volume = v;
        }
        if p.has("canSeek") {
            x.can_seek = p.bool("canSeek");
        }
        // показывать тот, что играет
        if x.playing {
            d.player = name;
        }
        self.dirty = true;
    }

    /// кнопки плеера телефона: play-pause, next, previous, или player — следующий плеер
    pub fn phone_media(
        &mut self,
        id: &str,
        action: &str,
        player: Option<&str>,
    ) -> Result<(), String> {
        let Some(d) = self.devs.get_mut(id) else {
            return Err(tr("нет такого устройства").into());
        };
        if action == "player" {
            if let Some(i) = d.players.iter().position(|x| x.name == d.player) {
                d.player = d.players[(i + 1) % d.players.len()].name.clone();
                self.dirty = true;
            }
            return Ok(());
        }
        let name = player.map(String::from).unwrap_or_else(|| d.player.clone());
        if name.is_empty() {
            return Err(tr("на телефоне ничего не играет").into());
        }
        let a = match action {
            "play-pause" => "PlayPause",
            "play" => "Play",
            "pause" => "Pause",
            "next" => "Next",
            "previous" => "Previous",
            "stop" => "Stop",
            _ => return Err(tr("неизвестная кнопка плеера").into()),
        };
        d.send(&Packet::new(
            "kdeconnect.mpris.request",
            json!({"player": name, "action": a}),
        ))
        .then_some(())
        .ok_or_else(|| tr("устройство этого не умеет").into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lines() {
        let p = super::parse("spotify\tPlaying\tSong\tArtist\tAlbum\t61000000\t180000000\t0.5")
            .unwrap();
        assert_eq!(
            (p.name.as_str(), p.pos_ms, p.len_ms, p.volume),
            ("Spotify", 61000, 180000, 50)
        );
        assert_eq!(super::pretty("firefox.instance_1_42"), "Firefox");
        assert!(super::parse("").is_none());
    }
}
