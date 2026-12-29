// Вкладка «звук» нового окна: программы, устройства, микрофон, эквалайзер, плееры.
// Здесь только рисунок; действия, состояние и списки — в soundtab.rs.

use crate::app::State;
use crate::audio::{self, Dev, Stream};
use crate::ctlpanel::{blob, icon_mid};
use crate::font::PX;
use crate::gfx::{C, R};
use crate::setnew::{caption, card, flag, hint, note, pick, plate, row, top_tabs, Kind, Row, LINE};
use crate::soundfx::{Eq, BANDS, FREQS, LEVEL_CELLS, MAX_DB};
use crate::soundtab::{act, dev_label, eq_dev, eq_of, freq, level_source, page, percent, preset_of, short, whence, Pick, SndAct, PAGES};
use crate::ui::{Act, Cur, Ui};

/// подпись, под ней ползунок
const DEV: i32 = LINE + 40;
/// то же, но под именем программы ещё строка — почему она на этом устройстве
const APP: i32 = DEV + 18;

pub fn tab(ui: &mut Ui, st: &State, b: R) {
    let now = page(st);
    let tabs: Vec<_> = PAGES.iter().map(|(id, name)| (*name, now == *id, act(SndAct::Page(id)))).collect();
    let mut b = top_tabs(ui, st, "sound", b, &tabs);
    if now == "players" {
        // звуковой сервер тут не нужен
        return players(ui, st, b);
    }
    if !st.audio.ready || (st.audio.sinks.is_empty() && st.audio.sources.is_empty()) {
        let y = hint(ui, b, "звуковой сервер не отвечает");
        rescue(ui, st, R::new(b.x, y, b.w, b.h));
        return;
    }
    if let Some(f) = st.sound.fail {
        ui.text_in(PX, R::new(b.x + 16, b.y, b.w - 32, 20), f, ui.t.alert);
        b.y += 32;
    }
    match now {
        "devs" => devices(ui, st, b),
        "mic" => mic(ui, st, b),
        "eq" => eq(ui, st, b),
        _ => apps(ui, st, b),
    }
}

/// Ползунок громкости до 150 %: на 100 % отметка, всё, что громче, — красным
fn volume(ui: &mut Ui, b: R, v: f64, muted: bool, a: SndAct) {
    let t = ui.t;
    let rad = b.h / 2;
    let max = audio::MAX_VOL;
    blob(ui, b, rad, t.border);
    let at = |v: f64| ((v / max).clamp(0.0, 1.0) * b.w as f64).round() as i32;
    let fw = at(v).max(b.h.min(b.w));
    let fill = R::new(b.x, b.y, fw, b.h);
    let hundred = b.x + at(1.0);
    blob(ui, fill, rad, if muted { t.dim } else { t.red });
    // перегруз — от отметки до конца заливки
    let over = R::new(hundred, b.y, if v > 1.0 && !muted { (fill.right() - hundred).max(0) } else { 0 }, b.h);
    if over.w > 0 {
        ui.cv.push_clip(over);
        blob(ui, fill, rad, t.alert);
        ui.cv.pop_clip();
    }
    // отметка видна и на заливке, и на дорожке
    let mark = if fill.right() > hundred { t.on_accent.alpha(0.5) } else { t.text_faint };
    blob(ui, R::new(hundred - 1, b.y + 8, 2, b.h - 16), 1, mark);
    let num = R::new(b.x + 13, b.y, b.w - 26, b.h);
    let text = percent(v, muted);
    for (half, ink) in [
        (R::new(fill.x, fill.y, fill.w - over.w, fill.h), if muted { t.text } else { t.on_accent }),
        (over, C(0xffffffff)),
        (R::new(fill.right(), b.y, b.right() - fill.right(), b.h), t.text),
    ] {
        if half.w > 0 {
            ui.cv.push_clip(half);
            ui.text_right(PX, num, &text, ink);
            ui.cv.pop_clip();
        }
    }
    ui.zone(b, act(a), Cur::Pointer);
}

/// ползунок внизу строки r и кнопка тишины справа от него
fn level(ui: &mut Ui, r: R, v: f64, (muted, mic): (bool, bool), slide: SndAct, mute: SndAct) {
    let t = ui.t;
    let x = r.x + 16;
    let b = R::new(x, r.bottom() - 40, r.right() - 16 - 38 - x, 28);
    volume(ui, b, v, muted, slide);
    let c = R::new(r.right() - 16 - 30, b.y - 1, 30, 30);
    let hot = ui.hover(c);
    blob(ui, c, 15, if muted { t.red } else if hot { t.dim } else { t.border });
    let icon = match (muted, mic) {
        (true, _) => "mute",
        (_, true) => "mic",
        _ => "speaker",
    };
    icon_mid(ui, c, icon, 18, if muted { t.on_accent } else { t.text_hi });
    ui.zone(c, act(mute), Cur::Pointer);
}

fn app_icon(ui: &mut Ui, st: &State, s: &Stream, c: R) {
    let names: Vec<String> = s.icon.iter().map(|n| crate::icons::icon_for(&st.apps, n)).collect();
    if let Some(n) = names.iter().find(|n| ui.ic.has_app(n)) {
        ui.app_icon(n, c.x + 2, c.y + 2, 28, if s.muted { 0.4 } else { 1.0 });
        return;
    }
    let t = ui.t;
    blob(ui, c, 16, t.surface_hi);
    icon_mid(ui, c, "music", 18, t.text_hi);
}

/// программы одного рода: громкость, тишина и устройство, где они сейчас на самом деле
fn app_rows(ui: &mut Ui, st: &State, b: R, y: i32, mic: bool) -> i32 {
    let (a, t) = (&st.audio, ui.t);
    let (list, devs, main, routes) = if mic {
        (&a.records, &a.sources, &a.source, &st.set.audio_mics)
    } else {
        (&a.streams, &a.sinks, &a.sink, &st.set.audio_routes)
    };
    let mut y = y;
    for (i, s) in list.iter().enumerate() {
        let r = R::new(b.x, y, b.w, APP);
        plate(ui, r, i == 0, i + 1 == list.len(), t.surface);
        app_icon(ui, st, s, R::new(r.x + 12, r.y + 12, 32, 32));
        let at = if mic { a.source_of(s) } else { a.sink_of(s) };
        let val = dev_label(st, devs, at).unwrap_or_else(|| "—".into());
        let to = if mic { Pick::Mic(s.key.clone()) } else { Pick::Out(s.key.clone()) };
        // справа устройство: щелчок открывает их список
        let x = r.x + 56;
        let half = R::new(x, r.y, r.right() - 16 - x, LINE + 14);
        let vw = pick(ui, half, half.w * 11 / 20, &val, act(SndAct::Pick(to)));
        let name = if s.title.is_empty() || s.title == s.app { s.app.clone() } else { format!("{} — {}", s.app, s.title) };
        let tw = half.w - vw - 10;
        ui.text_in(PX, R::new(x, r.y + 8, tw, 20), &name, t.text);
        let (why, astray) = whence(st, devs, routes.get(&s.key), at, main);
        ui.text_in(PX, R::new(x, r.y + 28, tw, 20), &why, if astray { t.alert } else { t.text_dim });
        level(ui, r, s.vol, (s.muted, mic), SndAct::AppVol(mic, s.idx), SndAct::AppMute(mic, s.idx));
        y += APP + 2;
    }
    y + 10
}

fn apps(ui: &mut Ui, st: &State, b: R) {
    let a = &st.audio;
    let at = |y: i32| R::new(b.x, y, b.w, b.h);
    let y = caption(ui, b.x, b.y, b.w, "играют сейчас");
    let y = if a.streams.is_empty() {
        hint(ui, at(y), "тишина: включи музыку или игру, и программа появится здесь")
    } else {
        app_rows(ui, st, b, y, false)
    };
    let y = caption(ui, b.x, y, b.w, "слушают микрофон");
    let y = if a.records.is_empty() {
        hint(ui, at(y), "никто не записывает")
    } else {
        app_rows(ui, st, b, y, true)
    };
    // кого сейчас не слышно, но чьё место запомнено
    let mut rows = vec![];
    let (outs, mics) = (&st.set.audio_routes, &st.set.audio_mics);
    let forget = crate::i18n::tr_cap("забыть").to_string();
    for (routes, live, devs, mic) in [(outs, &a.streams, &a.sinks, false), (mics, &a.records, &a.sources, true)] {
        for (key, dev) in routes.iter().filter(|(k, _)| !live.iter().any(|s| s.key == **k)) {
            let to = dev_label(st, devs, dev).unwrap_or_else(|| short(dev).into());
            rows.push((key, to, mic, vec![(forget.clone(), false, true, act(SndAct::Forget(mic, key.clone())))]));
        }
    }
    if !rows.is_empty() {
        let y = caption(ui, b.x, y, b.w, "запомнено");
        let rows = rows
            .iter()
            .map(|(key, to, mic, pills)| Row { name: key, sub: to, icon: if *mic { "mic" } else { "speaker" }, kind: Kind::Pills(pills.clone()) })
            .collect();
        card(ui, st, b.x, y, b.w, rows);
    }
}

/// Устройства одного рода, каждое своей карточкой: галочка у основного, громкость, тишина, разъём
fn dev_rows(ui: &mut Ui, st: &State, b: R, y: i32, mic: bool) -> i32 {
    let (a, t) = (&st.audio, ui.t);
    let (list, main) = if mic { (&a.sources, &a.source) } else { (&a.sinks, &a.sink) };
    let mut y = y;
    for d in list {
        let on = d.name == *main;
        let ports = !mic && d.ports.len() > 1;
        let r = R::new(b.x, y, b.w, DEV);
        plate(ui, r, true, !ports, t.surface);
        let head = R::new(r.x, r.y, r.w, LINE);
        if !on {
            // щелчок по имени делает основным
            ui.zone(head, act(SndAct::Default(mic, d.name.clone())), Cur::Pointer);
        }
        icon_mid(ui, R::new(r.x + 14, r.y + 6, 28, 28), kind_icon(d, mic), 20, if on { t.text_hi } else { t.text_dim });
        let ink = if on || ui.hover(head) { t.text_hi } else { t.text };
        ui.text_in(PX, R::new(r.x + 50, r.y, r.w - 50 - 48, LINE), &audio::label(&st.set, d), ink);
        if on {
            ui.cv.icon_px("check", r.right() - 16 - 20, r.y + 10, 20, t.text_hi);
        }
        level(ui, r, d.vol, (d.muted, mic), SndAct::Vol(mic, d.name.clone()), SndAct::Mute(mic, d.name.clone()));
        y += DEV + 2;
        if ports {
            let val = d.ports.iter().find(|p| p.name == d.port).map_or("", |p| &p.desc);
            let r = R::new(b.x, y, b.w, LINE);
            plate(ui, r, false, true, if ui.hover(r) { t.surface_hi } else { t.surface });
            let vw = pick(ui, R::new(r.x + 16, r.y, r.w - 32, r.h), r.w * 7 / 10, val, act(SndAct::Pick(Pick::Port(d.name.clone()))));
            ui.text_in(PX, R::new(r.x + 16, r.y, r.w - 42 - vw, r.h), "разъём", t.text);
            y += LINE + 2;
        }
        y += 10;
    }
    y
}

/// обложки, умная пауза и картинка в картинке
fn players(ui: &mut Ui, st: &State, b: R) {
    use crate::smartpause::Run;
    let s = &st.set;
    let busy = match (s.smart_pause, st.spause) {
        (true, Run::Busy) => "занята: работает другой шелл или демон",
        (true, Run::NoBus) => "нет сессионной шины",
        _ => "",
    };
    let mut rows = vec![
        flag("обложки из сети", s.media_art_net, "media_art_net"),
        Row { name: "умная пауза", sub: busy, icon: "", kind: Kind::Toggle(s.smart_pause, Act::SBool("smart_pause")) },
    ];
    if s.smart_pause {
        let d = s.smart_pause_delay;
        let text = if d <= 0.0 { crate::tf!("сразу", "at once") } else { crate::tf!("{d:.1} с", "{d:.1} s") };
        rows.push(row("продолжить прошлый через", Kind::Slider(d / 5.0, text, Act::SSlider("smart_pause_delay", 0.0, 5.0, 50))));
    }
    let y = card(ui, st, b.x, b.y, b.w, rows);

    let y = caption(ui, b.x, y, b.w, "картинка в картинке");
    let mut rows = vec![Row {
        name: "на всех рабочих столах",
        sub: "едет за тобой по столам",
        icon: "",
        kind: Kind::Toggle(s.pip_follow, Act::SBool("pip_follow")),
    }];
    // браузеры ловятся по заголовку сами; прицел и пойманные — для остальных окон
    let names: Vec<String> = s.pip_windows.iter().map(|p| match (p.app_id.is_empty(), p.title.is_empty()) {
        (false, false) => format!("{} — {}", p.app_id, p.title),
        (true, _) => p.title.clone(),
        (_, true) => p.app_id.clone(),
    }).collect();
    if s.pip_follow {
        rows.push(row("поймать окно", Kind::Press(Act::SCycle("pip_pick"))));
        for (i, name) in names.iter().enumerate() {
            let forget = crate::i18n::tr_cap("забыть").to_string();
            rows.push(row(name, Kind::Pills(vec![(forget, false, true, Act::SPipForget(i))])));
        }
    }
    card(ui, st, b.x, y, b.w, rows);
}

fn kind_icon(d: &Dev, mic: bool) -> &'static str {
    match (mic, d.bluetooth()) {
        (true, _) => "mic",
        (_, true) => "dev_headphones",
        _ => "speaker",
    }
}

fn devices(ui: &mut Ui, st: &State, b: R) {
    let y = caption(ui, b.x, b.y, b.w, "выходы");
    let mut y = dev_rows(ui, st, b, y, false);
    if !st.audio.cards.is_empty() {
        y = caption(ui, b.x, y, b.w, "режимы карт");
        let rows = st.audio.cards.iter().map(|c| {
            let val = c.profiles.iter().find(|p| p.name == c.profile).map_or(&c.profile, |p| &p.desc);
            row(&c.desc, Kind::Pick(val.clone(), act(SndAct::Pick(Pick::Card(c.name.clone())))))
        });
        y = card(ui, st, b.x, y, b.w, rows.collect());
    }
    rescue(ui, st, R::new(b.x, y, b.w, b.h));
}

/// «звук сломался»: перезапуск служб, вторым щелчком — чтобы не оборвать разговор случайно
fn rescue(ui: &mut Ui, st: &State, b: R) {
    let y = caption(ui, b.x, b.y, b.w, "если что-то сломалось");
    let rows = [(false, "перезапустить звук", "PipeWire и WirePlumber, без пароля"), (true, "перезапустить bluetooth", "спросит пароль")].map(|(bt, name, sub)| {
        let name = match st.sound.busy {
            Some(k) if k == bt => "перезапускаю…",
            _ if st.sound.armed == Some(bt) => "точно? связь прервётся",
            _ => name,
        };
        let kind = if st.sound.busy.is_none() { Kind::Press(act(SndAct::Restart(bt))) } else { Kind::Value(String::new()) };
        Row { name, sub, kind, icon: "reboot" }
    });
    card(ui, st, b.x, y, b.w, rows.into());
}

fn mic(ui: &mut Ui, st: &State, b: R) {
    let t = ui.t;
    let y = caption(ui, b.x, b.y, b.w, "микрофоны");
    if st.audio.sources.is_empty() {
        hint(ui, R::new(b.x, y, b.w, b.h), "микрофонов нет");
        return;
    }
    let y = dev_rows(ui, st, b, y, true);

    let y = caption(ui, b.x, y, b.w, "уровень основного");
    let y = if level_source(st).is_some() {
        let r = R::new(b.x, y, b.w, LINE);
        plate(ui, r, true, true, t.surface);
        let bar = R::new(r.x + 16, r.cy() - 5, r.w - 32, 10);
        blob(ui, bar, 5, t.border);
        let w = bar.w * st.sound.level.clamp(0, LEVEL_CELLS) / LEVEL_CELLS;
        if w > 0 {
            blob(ui, R::new(bar.x, bar.y, w.max(bar.h), bar.h), 5, t.red);
        }
        r.bottom() + 12
    } else {
        hint(ui, R::new(b.x, y, b.w, b.h), "у bluetooth не показываем: включился бы режим гарнитуры")
    };

    let y = card(ui, st, b.x, y, b.w, vec![row("слышать себя", Kind::Toggle(st.sound.hear, act(SndAct::Hear)))]);
    let y = note(ui, b, y, "только в наушниках: колонки засвистят. С вкладки уйдёшь — выключится");
    if !st.audio.pipewire {
        return;
    }
    let y = card(ui, st, b.x, y, b.w, vec![row("запрет авто снижения громкости", Kind::Toggle(st.sound.lock, act(SndAct::LockMic)))]);
    if st.sound.busy.is_some() {
        note(ui, b, y, "перезапускаю…");
    } else if st.sound.lock_armed {
        note(ui, b, y, "точно? звук и звонки прервутся на секунду — щёлкни ещё раз");
    }
}

fn eq(ui: &mut Ui, st: &State, b: R) {
    if !st.audio.pipewire {
        hint(ui, b, "нужен PipeWire");
        return;
    }
    let Some(d) = eq_dev(st) else { return };
    let e = eq_of(st);
    // у колонок и наушников одной карты эквалайзеры разные — видно, чей на экране
    let port = d.ports.iter().find(|p| p.name == d.port).filter(|_| d.ports.len() > 1);
    let y = card(ui, st, b.x, b.y, b.w, vec![
        row("устройство", Kind::Pick(audio::label(&st.set, d), act(SndAct::Pick(Pick::EqDev)))),
        Row { name: "включён", sub: port.map_or("", |p| &p.desc), icon: "", kind: Kind::Toggle(e.on, act(SndAct::EqOn)) },
    ]);
    let r = R::new(b.x, y, b.w, bands_h());
    bands(ui, r, &e);
    let y = r.bottom() + 12;

    let preset = preset_of(st, &e.gains);
    let name = crate::i18n::tr_cap(preset.as_ref().map_or("свой", |p| &p.1)).to_string();
    let own = preset.as_ref().is_some_and(|p| p.0.starts_with("o:"));
    let (text, live, a) = if own { ("удалить пресет", true, SndAct::EqDel) } else { ("сохранить пресет", preset.is_none(), SndAct::EqSave) };
    let mut rows = vec![row("пресет", Kind::Pick(name, act(SndAct::Pick(Pick::EqPreset))))];
    // сохранять нечего, пока полосы как в готовом
    if live {
        rows.push(row(text, Kind::Press(act(a))));
    }
    let y = card(ui, st, b.x, y, b.w, rows);
    note(ui, b, y, "у каждого устройства свой");
}

/// пикселей на 1 дБ
const DB: i32 = 7;
/// сколько дорожка длиннее своей зоны: ручка не выходит за её скругление
const OUT: i32 = 14;

fn bands_h() -> i32 {
    16 + 24 + OUT + 2 * MAX_DB as i32 * DB + OUT + 30 + 8
}

/// десять вертикальных ползунков: от середины вверх громче, вниз тише
fn bands(ui: &mut Ui, r: R, e: &Eq) {
    let t = ui.t;
    plate(ui, r, true, true, t.surface);
    let len = 2 * MAX_DB as i32 * DB;
    let col = (r.w - 16) / BANDS as i32;
    let left = r.x + (r.w - col * BANDS as i32) / 2;
    let top = r.y + 16 + 24 + OUT;
    let zero = top + len / 2;
    let w = (col - 10).clamp(16, 28);
    for (i, g) in e.gains.iter().enumerate() {
        let c = R::new(left + i as i32 * col, top, col, len);
        let hot = ui.hover(c);
        let v = g.round() as i32;
        let x = c.x + (col - w) / 2;
        blob(ui, R::new(x, top - OUT, w, len + 2 * OUT), w / 2, t.border);
        blob(ui, R::new(x + 4, zero - 1, w - 8, 2), 1, t.text_faint);
        let knob = R::new(x, zero - v * DB - w / 2, w, w);
        let live = if e.on { t.red } else { t.text_faint };
        // от нуля до ручки, вместе с ней — одна капсула
        let (a, z) = (knob.y.min(zero), knob.bottom().max(zero));
        if v != 0 {
            blob(ui, R::new(x, a, w, z - a), w / 2, live.fade(0.45));
        }
        blob(ui, if hot { knob } else { knob.inset(2) }, w / 2, live);
        let text = if v > 0 { format!("+{v}") } else { v.to_string() };
        ui.text_center(PX, R::new(c.x, r.y + 12, col, 20), &text, if v == 0 { t.text_dim } else { t.text });
        ui.text_center(PX, R::new(c.x, c.bottom() + OUT + 8, col, 20), &freq(FREQS[i]), t.text_dim);
        ui.zone(c, act(SndAct::EqBand(i as u8)), Cur::Pointer);
    }
}
