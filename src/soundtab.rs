// Настройки → звук: замена pavucontrol. Подвкладки: программы (громкость и выход каждой), устройства
// (громкости, разъёмы, режимы карт), микрофон (уровень, «слышать себя»), эквалайзер. Рисует soundnew.rs.
// Сами процессы обработки — soundfx.rs, разговор с сервером — audio.rs.

use crate::app::{App, SKind, State};
use crate::audio::{self, Dev};
use crate::gfx::R;
use crate::soundfx::{self, eq_key, MAX_DB, PRESETS};
use crate::ui::Act;

pub const DROP: &str = "sound_pick";
pub(crate) const PAGES: &[(&str, &str)] =
    &[("apps", "программы"), ("devs", "устройства"), ("mic", "микрофон"), ("eq", "эквалайзер"), ("players", "плееры")];

/// какой список открыт: программа, устройство или карта — по имени
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Out(String),
    Mic(String),
    Port(String),
    Card(String),
    EqDev,
    EqPreset,
}

/// true в Vol, Mute, Default, Forget — микрофон, false — выход
#[derive(Clone, Debug, PartialEq)]
pub enum SndAct {
    Page(&'static str),
    Pick(Pick),
    Vol(bool, String),
    Mute(bool, String),
    /// громкость и тишина программы: воспроизведение или запись, номер потока
    AppVol(bool, u32),
    AppMute(bool, u32),
    Default(bool, String),
    Forget(bool, String),
    Hear,
    /// запрет программам менять громкость микрофона
    LockMic,
    /// перезапустить службы: false — звук, true — bluetooth
    Restart(bool),
    EqOn,
    EqBand(u8),
    EqSave,
    EqDel,
}

#[derive(Default)]
pub struct Tab {
    pub page: &'static str,
    pick: Option<Pick>,
    /// чей эквалайзер на экране; пусто — выхода по умолчанию
    eq_dev: String,
    /// уровень микрофона, клеток
    pub level: i32,
    pub hear: bool,
    /// запрет менять громкость микрофона: включён ли и переспросили ли (рвёт звук на секунду)
    pub lock: bool,
    pub lock_armed: bool,
    pub fail: Option<&'static str>,
    /// перезапуск: о каком переспросили и какой идёт
    pub armed: Option<bool>,
    pub busy: Option<bool>,
}

pub(crate) fn act(a: SndAct) -> Act {
    Act::Sound(a)
}

pub(crate) fn page(st: &State) -> &'static str {
    if st.sound.page.is_empty() { "apps" } else { st.sound.page }
}

fn shown(st: &State, p: &str) -> bool {
    st.settings_shown && st.stab == "sound" && page(st) == p
}

pub(crate) fn dev_label(st: &State, l: &[Dev], name: &str) -> Option<String> {
    l.iter().find(|d| d.name == name).map(|d| audio::label(&st.set, d))
}

pub(crate) fn eq_dev(st: &State) -> Option<&Dev> {
    let l = &st.audio.sinks;
    l.iter()
        .find(|d| d.name == st.sound.eq_dev)
        .or_else(|| l.iter().find(|d| d.name == st.audio.sink))
        .or(l.first())
}

pub(crate) fn eq_of(st: &State) -> soundfx::Eq {
    eq_dev(st).and_then(|d| st.set.audio_eq.get(&eq_key(d))).cloned().unwrap_or_default()
}

/// готовый или свой пресет с такими же полосами: (ключ для списка, имя)
pub(crate) fn preset_of(st: &State, g: &soundfx::Gains) -> Option<(String, String)> {
    if let Some(i) = PRESETS.iter().position(|p| p.1 == *g) {
        return Some((format!("p:{i}"), PRESETS[i].0.into()));
    }
    let own = st.set.audio_eq_presets.iter().find(|p| p.1 == g)?;
    Some((format!("o:{}", own.0), own.0.clone()))
}

/// варианты и текущее значение открытого списка (dropdown.rs по ключу DROP)
pub fn drop_spec(st: &State) -> Option<(Vec<(String, String)>, String)> {
    let a = &st.audio;
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    let devs = |l: &[Dev]| -> Vec<(String, String)> {
        l.iter().map(|d| (d.name.clone(), audio::label(&st.set, d))).collect()
    };
    // запомненное устройство отключено — всё равно в списке, чтобы было видно, что выбрано
    let route = |l: &[Dev], cur: Option<&String>| {
        let mut v = vec![(String::new(), tr("по умолчанию"))];
        v.extend(devs(l));
        let cur = cur.cloned().unwrap_or_default();
        if !v.iter().any(|x| x.0 == cur) {
            v.push((cur.clone(), format!("{} · {}", short(&cur), tr("не подключено"))));
        }
        (v, cur)
    };
    let ports = |l: &[audio::Port]| l.iter().map(|p| (p.name.clone(), p.desc.clone())).collect();
    Some(match st.sound.pick.as_ref()? {
        Pick::Out(k) => route(&a.sinks, st.set.audio_routes.get(k)),
        Pick::Mic(k) => route(&a.sources, st.set.audio_mics.get(k)),
        Pick::Port(s) => {
            let d = a.sinks.iter().find(|d| d.name == *s)?;
            (ports(&d.ports), d.port.clone())
        }
        Pick::Card(c) => {
            let c = a.cards.iter().find(|x| x.name == *c)?;
            (ports(&c.profiles), c.profile.clone())
        }
        Pick::EqDev => (devs(&a.sinks), eq_dev(st)?.name.clone()),
        Pick::EqPreset => {
            let mut v: Vec<_> =
                PRESETS.iter().enumerate().map(|(i, p)| (format!("p:{i}"), tr(p.0))).collect();
            v.extend(st.set.audio_eq_presets.keys().map(|n| (format!("o:{n}"), n.clone())));
            (v, preset_of(st, &eq_of(st).gains).map(|p| p.0).unwrap_or_default())
        }
    })
}

/// имя узла без служебной приставки: описания у отключённого устройства не спросить
pub(crate) fn short(name: &str) -> &str {
    let s = name.split_once('.').map_or(name, |x| x.1);
    match s.char_indices().nth(24) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

// ── рисование ───────────────────────────────────────────────────────────────

pub(crate) fn percent(v: f64, muted: bool) -> String {
    if muted {
        crate::i18n::tr("тихо").into()
    } else {
        format!("{:.0}%", v * 100.0)
    }
}

/// место на ползунке → громкость; у самой отметки прилипает к 100%
fn at_slider(frac: f64) -> f64 {
    let v = frac.clamp(0.0, 1.0) * audio::MAX_VOL;
    // вокруг отметки ползунок стоит, дальше трогается с неё же: без прыжка вдогонку за мышью
    const STICK: f64 = 0.03;
    let far = |d: f64, room: f64| (d - STICK).max(0.0) * room / (room - STICK);
    if v < 1.0 { 1.0 - far(1.0 - v, 1.0) } else { 1.0 + far(v - 1.0, audio::MAX_VOL - 1.0) }
}

/// почему программа там, где она есть; true — не там, где просили
pub(crate) fn whence(st: &State, l: &[Dev], saved: Option<&String>, at: &str, main: &str) -> (String, bool) {
    let tr = |s: &str| crate::i18n::tr(s).to_string();
    match saved {
        Some(s) if s == at => (tr("запомнено"), false),
        Some(s) => match dev_label(st, l, s) {
            Some(n) => (crate::tf!("запомнено другое: {}", "remembered another: {}", n), true),
            None => (tr("запомненное не подключено"), true),
        },
        None if at.is_empty() => (tr("ещё не подключено"), false),
        None if at == main => (tr("по умолчанию"), false),
        None => (tr("выбрано не здесь"), false),
    }
}

/// микрофон, чей уровень можно показать. Запись с bluetooth включила бы наушникам режим
/// гарнитуры с плохим звуком — ради полоски не стоит
pub(crate) fn level_source(st: &State) -> Option<&Dev> {
    let a = &st.audio;
    a.sources.iter().find(|d| d.name == a.source).filter(|d| !d.bluetooth())
}

/// 250 → «250», 4000 → «4k»
pub(crate) fn freq(f: f32) -> String {
    if f < 1000.0 { format!("{f:.0}") } else { format!("{:.0}k", f / 1000.0) }
}

// ── действия ────────────────────────────────────────────────────────────────

impl App {
    /// привести процессы звука к настройкам и открытой вкладке
    pub fn sound_sync(&mut self) {
        let open = self.st.settings_shown && self.st.stab == "sound";
        audio::detail(open);
        let on_mic = shown(&self.st, "mic");
        if on_mic {
            self.st.sound.lock = soundfx::mic_locked();
        } else {
            self.st.sound.hear = false;
            self.st.sound.lock_armed = false;
        }
        if !open {
            self.st.sound.armed = None;
        }
        let level = level_source(&self.st).filter(|_| on_mic).map_or("", |d| &d.name);
        soundfx::level_of(level);
        let (s, a) = (&self.st.set, &self.st.audio);
        if !a.ready {
            return;
        }
        soundfx::sync(soundfx::Want {
            eq: if a.pipewire { soundfx::eq_wants(&s.audio_eq, a) } else { vec![] },
            hear: self.st.sound.hear.then(|| a.source.clone()),
        });
    }

    /// свежее состояние звука: вернуть программам их места
    pub fn sound_audio(&mut self, old: &audio::AudioState) {
        audio::apply_routes(&self.st.set, old, &self.st.audio);
        audio::limit(&self.st.audio);
        self.sound_sync();
        if self.st.settings_shown && self.st.stab == "sound" {
            self.dirty(&SKind::Settings);
        }
    }

    fn sound_saved(&mut self) {
        self.sound_sync();
        self.dirty(&SKind::Settings);
    }

    /// службы перезапущены (или нет); None — передумали в окне пароля
    pub fn sound_restarted(&mut self, bluetooth: bool, ok: Option<bool>) {
        self.st.sound.busy = None;
        let what = crate::i18n::tr(if bluetooth { "bluetooth" } else { "звук" });
        match ok {
            Some(true) => self.toast_note(what, crate::i18n::tr("перезапущен")),
            Some(false) => self.toast_note(what, crate::i18n::tr("перезапустить не вышло")),
            None => {}
        }
        if !bluetooth {
            soundfx::forgive();
        }
        self.sound_saved();
    }

    pub fn sound_click(&mut self, a: SndAct, sid: u32, zone: R) {
        let armed = self.st.sound.armed.take();
        let lock_armed = std::mem::take(&mut self.st.sound.lock_armed);
        match a {
            SndAct::Page(p) => {
                self.st.sound.page = p;
                self.st.sscroll = (0, self.st.stab);
            }
            SndAct::Pick(p) => {
                self.st.sound.pick = Some(p);
                return self.drop_open(DROP, sid, zone);
            }
            // ползунки — в sound_drag
            SndAct::Vol(..) | SndAct::AppVol(..) | SndAct::EqBand(_) => return,
            SndAct::AppMute(true, i) => audio::mute_record(i),
            SndAct::AppMute(false, i) => audio::mute_stream(i),
            SndAct::Mute(mic, n) => audio::mute_dev(mic, &n),
            SndAct::Default(true, n) => audio::set_source(&n),
            SndAct::Default(false, n) => audio::set_sink(&n),
            SndAct::Forget(true, k) => drop(self.st.set.audio_mics.remove(&k)),
            SndAct::Forget(false, k) => drop(self.st.set.audio_routes.remove(&k)),
            SndAct::Hear => self.st.sound.hear ^= true,
            SndAct::LockMic if self.st.sound.busy.is_some() => return,
            SndAct::LockMic if lock_armed => match soundfx::lock_mic(!soundfx::mic_locked(), self.tx.clone()) {
                Ok(()) => self.st.sound.busy = Some(false),
                Err(e) => {
                    eprintln!("запрет громкости микрофона: {e}");
                    self.toast_note(crate::i18n::tr("микрофон"), crate::i18n::tr("не удалось записать настройку PipeWire"));
                }
            },
            SndAct::LockMic => self.st.sound.lock_armed = true,
            SndAct::Restart(bt) if armed == Some(bt) => {
                self.st.sound.busy = Some(bt);
                soundfx::restart(bt, self.tx.clone());
            }
            SndAct::Restart(bt) => self.st.sound.armed = Some(bt),
            SndAct::EqOn => self.eq_edit(|e| e.on ^= true),
            SndAct::EqSave => {
                let g = eq_of(&self.st).gains;
                let l = &mut self.st.set.audio_eq_presets;
                let name = (1..)
                    .map(|i| crate::tf!("свой {}", "custom {}", i))
                    .find(|n| !l.contains_key(n))
                    .unwrap_or_default();
                l.insert(name, g);
            }
            SndAct::EqDel => {
                let g = eq_of(&self.st).gains;
                self.st.set.audio_eq_presets.retain(|_, v| *v != g);
            }
        }
        self.sound_saved();
    }

    fn eq_edit(&mut self, f: impl FnOnce(&mut soundfx::Eq)) {
        if let Some(k) = eq_dev(&self.st).map(eq_key) {
            f(self.st.set.audio_eq.entry(k).or_default());
        }
    }

    /// тянут ползунок вкладки: доля по ширине и по высоте (снизу вверх)
    pub fn sound_drag(&mut self, a: &SndAct, frac: f64, vfrac: f64) {
        match a {
            SndAct::Vol(mic, n) => {
                let v = at_slider(frac);
                // сразу на экран: ответ сервера придёт позже
                let au = &mut self.st.audio;
                let l = if *mic { &mut au.sources } else { &mut au.sinks };
                if let Some(d) = l.iter_mut().find(|d| d.name == *n) {
                    d.vol = v;
                }
                // сперва утихают громкие программы, потом поднимается само устройство
                audio::limit(&self.st.audio);
                audio::set_dev_volume(*mic, n, v);
                self.dirty(&SKind::Settings);
            }
            SndAct::AppVol(mic, i) => {
                let au = &mut self.st.audio;
                let l = if *mic { &au.records } else { &au.streams };
                let Some(at) = l.iter().position(|s| s.idx == *i) else { return };
                let v = at_slider(frac).min(audio::stream_cap(au.dev_vol(&l[at], *mic)));
                if *mic {
                    au.records[at].vol = v;
                    audio::set_record(*i, v);
                } else {
                    au.streams[at].vol = v;
                    audio::set_stream(*i, v);
                }
                self.dirty(&SKind::Settings);
            }
            SndAct::EqBand(i) => {
                let v = (vfrac as f32 * 2.0 * MAX_DB - MAX_DB).round();
                if eq_of(&self.st).gains[*i as usize] == v {
                    return;
                }
                self.eq_edit(|e| {
                    e.gains[*i as usize] = v;
                    e.on = true;
                });
                self.sound_saved();
            }
            _ => {}
        }
    }

    /// выбор в выпадающем списке вкладки
    pub fn sound_pick(&mut self, v: String) {
        let Some(pick) = self.st.sound.pick.take() else { return };
        match pick {
            Pick::Out(k) => {
                let to = if v.is_empty() { audio::DEFAULT_SINK } else { &v };
                for s in self.st.audio.streams.iter().filter(|s| s.key == k) {
                    audio::move_stream(s.idx, to);
                }
                remember(&mut self.st.set.audio_routes, k, v);
            }
            Pick::Mic(k) => {
                let to = if v.is_empty() { audio::DEFAULT_SOURCE } else { &v };
                for s in self.st.audio.records.iter().filter(|s| s.key == k) {
                    audio::move_record(s.idx, to);
                }
                remember(&mut self.st.set.audio_mics, k, v);
            }
            Pick::Port(s) => audio::set_port(&s, &v),
            Pick::Card(c) => audio::set_card(&c, &v),
            Pick::EqDev => self.st.sound.eq_dev = v,
            Pick::EqPreset => {
                let g = match v.split_once(':') {
                    Some(("p", i)) => i.parse().ok().and_then(|i: usize| PRESETS.get(i)).map(|p| p.1),
                    Some(("o", n)) => self.st.set.audio_eq_presets.get(n).copied(),
                    _ => None,
                };
                if let Some(g) = g {
                    self.eq_edit(|e| {
                        e.gains = g;
                        e.on = true;
                    });
                }
            }
        }
        self.sound_saved();
    }
}

fn remember(l: &mut std::collections::BTreeMap<String, String>, key: String, dev: String) {
    if dev.is_empty() {
        l.remove(&key);
    } else {
        l.insert(key, dev);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::audio::Stream;

    #[test]
    fn short_names_and_frequencies() {
        assert_eq!(short("bluez_output.2C_BE.1"), "2C_BE.1");
        assert_eq!(short("просто"), "просто");
        assert_eq!((freq(250.0), freq(16000.0)), ("250".into(), "16k".into()));
    }

    #[test]
    fn slider_ends_at_the_limit_and_sticks_to_hundred() {
        assert_eq!((at_slider(0.0), at_slider(5.0)), (0.0, audio::MAX_VOL));
        assert_eq!((at_slider(0.66), at_slider(0.68)), (1.0, 1.0));
        assert!(at_slider(0.75) > 1.1);
        // нигде не прыгает: шаг мыши — такой же шаг громкости
        for i in 0..1000 {
            let step = at_slider((i + 1) as f64 / 1000.0) - at_slider(i as f64 / 1000.0);
            assert!((0.0..0.0017).contains(&step), "{i}: {step}");
        }
    }

    #[test]
    fn row_tells_where_the_app_really_is() {
        let mut st = State::new(Default::default(), crate::wm::Wm::default());
        st.set.lang = "ru".into();
        let l = [Dev { name: "a".into(), desc: "А".into(), ..Default::default() }];
        let astray = |saved: Option<&str>, at: &str| whence(&st, &l, saved.map(String::from).as_ref(), at, "a").1;
        assert!(!astray(None, "a") && !astray(None, "b") && !astray(Some("a"), "a"));
        assert!(astray(Some("a"), "b") && astray(Some("gone"), "a"));
        assert_ne!(whence(&st, &l, None, "a", "a").0, whence(&st, &l, None, "b", "a").0);
    }

    #[test]
    fn empty_choice_forgets_the_route() {
        let mut l = Default::default();
        remember(&mut l, "Discord".into(), "phones".into());
        assert_eq!(l["Discord"], "phones");
        remember(&mut l, "Discord".into(), String::new());
        assert!(l.is_empty());
    }

    /// компьютер с колонками, наушниками, микрофоном и тремя играющими программами
    pub(crate) fn sample() -> State {
        let dev = |idx, name: &str, desc: &str, vol| Dev {
            idx,
            name: name.into(),
            desc: desc.into(),
            vol,
            ..Default::default()
        };
        let port = |n: &str, d: &str| audio::Port { name: n.into(), desc: d.into() };
        let app = |idx, dev, key: &str, title: &str| Stream {
            idx,
            dev,
            key: key.into(),
            app: key.into(),
            title: title.into(),
            vol: 0.7,
            ..Default::default()
        };
        let mut st = State::new(Default::default(), crate::wm::Wm::default());
        let a = &mut st.audio;
        (a.ready, a.pipewire) = (true, true);
        a.sinks = vec![dev(1, "card", "Встроенное аудио", 0.6), dev(2, "bluez_output.1", "AirPods Pro", 0.35)];
        a.sinks[0].ports = vec![port("spk", "Динамики"), port("hp", "Наушники")];
        a.sinks[0].port = "spk".into();
        a.sink = "card".into();
        a.sources = vec![dev(3, "mic", "fifine Microphone", 0.8)];
        a.source = "mic".into();
        a.streams = vec![app(11, 1, "Spotify", "Resonance"), app(12, 2, "Discord", ""), app(13, 1, "Minecraft", "")];
        a.streams[2].muted = true;
        a.streams[0].vol = 1.3;
        a.sources[0].vol = 1.2;
        a.records = vec![app(21, 3, "Discord", "")];
        a.cards = vec![audio::Card {
            name: "c".into(),
            desc: "AirPods Pro".into(),
            profiles: vec![port("a2dp", "Высокое качество (A2DP, AAC)"), port("hfp", "Гарнитура (HFP)")],
            profile: "a2dp".into(),
        }];
        st.set.lang = "ru".into();
        st.set.audio_routes = [("Discord", "bluez_output.1"), ("mpv", "bluez_output.gone")]
            .map(|(k, v)| (k.into(), v.into()))
            .into();
        st.set.audio_eq = [("card#spk".into(), soundfx::Eq { on: true, gains: PRESETS[2].1 })].into();
        st.stab = "sound";
        (st.settings_shown, st.sound.level) = (true, 19);
        st
    }

    #[test]
    fn a_missing_device_stays_in_the_list() {
        let mut st = sample();
        // чьё устройство отключено — по-прежнему видно в списке
        st.sound.pick = Some(Pick::Out("mpv".into()));
        let (l, cur) = drop_spec(&st).unwrap();
        assert_eq!((l.len(), cur.as_str()), (4, "bluez_output.gone"));
    }
}
