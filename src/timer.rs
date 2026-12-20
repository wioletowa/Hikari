// Виджет «таймер»: квадрат с кольцом-циферблатом из 60 делений (оборот — час) и временем в центре.
// Колесо над кольцом выбирает время: медленно — по 15 с, быстрее — по минуте, совсем быстро — по
// 5 мин (до 23:59:45). Под кольцом — «запустить» / «пауза» / «продолжить» и «сбросить». Вышло время
// — чиптюн один раз (sound.rs) и уведомление. Идущий таймер переживает перезапуск шелла: конец
// хранится временем на часах (~/.local/state/hikari/timers.json).
//
// В том же файле — таймеры из лаунчера («5m чай», «в 18:30 созвон», «секундомер»; id от LAUNCH):
// у них есть подпись и вид, они видны в списке задач (jobs.rs) и уходят, когда прозвенели.

use crate::app::{App, SKind, State};
use crate::font::{self, PX};
use crate::gfx::{C, R};
use crate::ui::{Act, Cur, Tone, Ui};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

/// больше — некуда: 23:59:45
pub const MAX: u32 = 24 * 3600 - 15;
/// таймер вкладки «часы» (watch.rs) — не виджет, свой id
pub const TAB: u32 = u32::MAX;
/// таймеры из лаунчера: id от этого (у виджетов — маленькие номера, у вкладки — TAB)
pub const LAUNCH: u32 = 0x4000_0000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timer {
    /// выбранное время, с
    pub set: u32,
    /// идёт: когда кончится (unix, с); 0 — стоит
    pub end: u64,
    /// на паузе: сколько осталось, с (0 — не запускали)
    pub left: u32,
    /// время вышло (мигает, пока не сбросят)
    pub done: bool,
    /// таймер из лаунчера: подпись («чай») и вид: "" — обратный отсчёт, "alarm" — будильник на
    /// время, "stopwatch" — секундомер
    pub label: String,
    pub kind: String,
    /// секундомер: идёт с (unix, с); 0 — стоит. Набежавшее до паузы — в left
    pub start: u64,
}

impl Timer {
    /// сколько показывать сейчас, с
    pub fn shown(&self, now: u64) -> u32 {
        if self.stopwatch() {
            self.elapsed(now)
        } else if self.end > 0 {
            self.end.saturating_sub(now) as u32
        } else if self.left > 0 {
            self.left
        } else if self.done {
            0
        } else {
            self.set
        }
    }
    pub fn running(&self) -> bool {
        self.end > 0 || self.start > 0
    }
    pub fn stopwatch(&self) -> bool {
        self.kind == "stopwatch"
    }
    /// секундомер: сколько набежало, с
    pub fn elapsed(&self, now: u64) -> u32 {
        self.left
            + if self.start > 0 {
                now.saturating_sub(self.start) as u32
            } else {
                0
            }
    }
}

/// что задали фразой в лаунчере
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// обратный отсчёт, с
    Count(u32),
    /// будильник: часы и минуты
    Alarm(u32, u32),
    Stopwatch,
}

/// фраза лаунчера → таймер и подпись: «5m чай», «таймер 10», «1ч30м», «90 сек», «в 18:30 созвон»,
/// «будильник 7:00», «секундомер». Голое число без «таймер» — не таймер (это калькулятор)
pub fn parse_phrase(q: &str) -> Option<(Plan, String)> {
    let low = q.trim().to_lowercase();
    if low.is_empty() {
        return None;
    }
    let words: Vec<&str> = low.split_whitespace().collect();
    // подпись — как написали (с заглавными), из тех же слов
    let orig: Vec<&str> = q.split_whitespace().collect();
    let keyword = |w: &str| {
        matches!(
            w,
            "таймер"
                | "timer"
                | "на"
                | "for"
                | "в"
                | "at"
                | "будильник"
                | "alarm"
                | "секундомер"
                | "stopwatch"
        )
    };
    let label = |used: &[bool]| {
        words
            .iter()
            .zip(&orig)
            .zip(used)
            .filter(|((w, _), u)| !**u && !keyword(w))
            .map(|((_, o), _)| *o)
            .collect::<Vec<_>>()
            .join(" ")
    };
    if words
        .iter()
        .any(|w| *w == "секундомер" || *w == "stopwatch")
    {
        let used: Vec<bool> = words
            .iter()
            .map(|w| *w == "секундомер" || *w == "stopwatch")
            .collect();
        return Some((Plan::Stopwatch, label(&used)));
    }
    let timer_word = words.iter().any(|w| *w == "таймер" || *w == "timer");
    // будильник: ЧЧ:ММ (не после «таймер» — там это минуты и секунды)
    for (i, w) in words.iter().enumerate() {
        let Some((h, m)) = w.split_once(':') else {
            continue;
        };
        let (Ok(a), Ok(b)) = (h.parse::<u32>(), m.parse::<u32>()) else {
            continue;
        };
        if m.len() != 2 || b >= 60 {
            continue;
        }
        let mut used = vec![false; words.len()];
        used[i] = true;
        if timer_word {
            return Some((Plan::Count(a * 60 + b), label(&used)));
        }
        if a < 24 {
            return Some((Plan::Alarm(a, b), label(&used)));
        }
    }
    // обратный отсчёт: слова-длительности («5m», «1ч30», «90сек»), число + единица отдельным словом
    // («5 мин»), голое число после «таймер» — минуты
    let mut secs = 0u32;
    let mut used = vec![false; words.len()];
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        if let Some(s) = dur_word(w) {
            secs += s;
            used[i] = true;
        } else if let Ok(n) = w.replace(',', ".").parse::<f32>() {
            if let Some(k) = words.get(i + 1).and_then(|u| unit_secs(u)) {
                secs += (n * k as f32).round() as u32;
                used[i] = true;
                used[i + 1] = true;
                i += 1;
            } else if timer_word {
                secs += (n * 60.0).round() as u32;
                used[i] = true;
            }
        }
        i += 1;
    }
    (secs > 0).then(|| (Plan::Count(secs.min(MAX)), label(&used)))
}

/// слово-длительность: «5m», «90сек», «1ч30» (минуты после часов), «5м30» (секунды после минут);
/// что-то лишнее в слове — не длительность
fn dur_word(w: &str) -> Option<u32> {
    let mut rest = w;
    let (mut secs, mut last) = (0f32, 0u32);
    while !rest.is_empty() {
        let n_end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .unwrap_or(rest.len());
        if n_end == 0 {
            return None;
        }
        let n: f32 = rest[..n_end].replace(',', ".").parse().ok()?;
        rest = &rest[n_end..];
        let u_end = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        let unit = &rest[..u_end];
        rest = &rest[u_end..];
        let k = if unit.is_empty() {
            // хвост без единицы — на ступень мельче прошлой; без прошлой — не длительность
            match last {
                3600 => 60,
                60 => 1,
                _ => return None,
            }
        } else {
            unit_secs(unit)?
        };
        secs += n * k as f32;
        last = k;
    }
    (last > 0 && secs >= 1.0).then(|| secs.round() as u32)
}

/// единица времени → секунд в ней
fn unit_secs(u: &str) -> Option<u32> {
    let u = u.trim_end_matches('.');
    Some(match u {
        "s" | "sec" | "secs" | "second" | "seconds" | "с" | "сек" | "секунд" | "секунда"
        | "секунды" | "секунду" => 1,
        "m" | "min" | "mins" | "minute" | "minutes" | "м" | "мин" | "минут" | "минута"
        | "минуты" | "минуту" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" | "ч" | "час" | "часа" | "часов" => 3600,
        _ => return None,
    })
}

/// шаг колеса по тому, как быстро крутят: пауза между щелчками
pub fn wheel_step(gap_ms: u128) -> u32 {
    match gap_ms {
        0..=70 => 300,
        71..=180 => 60,
        _ => 15,
    }
}

/// «05:30», «1:05:30»
pub fn fmt(s: u32) -> String {
    let (h, m, sec) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m:02}:{sec:02}")
    }
}

fn path() -> std::path::PathBuf {
    hikari_px::paths::state_dir().join("timers.json")
}

pub fn load() -> HashMap<u32, Timer> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(t: &HashMap<u32, Timer>) {
    if let Ok(s) = serde_json::to_string(t) {
        let _ = hikari_px::paths::write_atomic(&path(), &s);
    }
}

fn now() -> u64 {
    hikari_px::time::unix_now()
}

/// размер: квадрат
pub fn size(size: &str) -> (i32, i32) {
    let s = match size {
        "s" => 180,
        "l" => 280,
        _ => 220,
    };
    (s, s)
}

/// кольцо и время, кнопки под ним
pub fn draw(ui: &mut Ui, st: &State, id: u32, size: &str, r: R, c: C) {
    let t = ui.t;
    let tm = st.timers.get(&id).cloned().unwrap_or_default();
    let n = now();
    let shown = tm.shown(n);
    if id!=TAB && (r.w<144 || r.h<144) {
        let bh=(r.h/3).clamp(18,26).min(r.h.max(1));
        let ring=R::new(r.x,r.y,r.w,(r.h-bh-4).max(1));
        let s=fmt(shown);
        let mut face=font::px(24);
        if ui.w(face,&s)>ring.w-4 || ring.h<34 {face=PX;}
        let frac=if tm.running()||tm.left>0 {shown as f32/tm.set.max(1) as f32}
            else {shown.min(3600) as f32/3600.0};
        let rad=((ring.w.min(ring.h)-4).max(2) as f32)/2.0;
        for i in 0..36 {
            let a=(i as f32*10.0-90.0).to_radians();
            let x=(ring.x+ring.w/2) as f32+rad*a.cos();
            let y=ring.cy() as f32+rad*a.sin();
            ui.cv.fill(R::new(x as i32-1,y as i32-1,2,2),if tm.done && st.blink{t.ember}
                else if (i as f32)<frac*36.0{c}else{t.border});
        }
        ui.text_center(face,ring,&s,t.text_hi);
        ui.zone(ring,Act::TimerWheel(id),Cur::Default);
        let bw=((r.w-4)/2).max(1);
        ui.button(R::new(r.x,r.bottom()-bh,bw,bh),"",if tm.running() {"pause"}else{"play"},
            Tone::Primary,false,tm.running()||tm.left>0||(tm.set>0&&!tm.done),Act::TimerGo(id));
        ui.button(R::new(r.x+bw+4,r.bottom()-bh,bw,bh),"","stop",Tone::Plain,false,
            tm.set>0||tm.done||tm.left>0,Act::TimerReset(id));
        return;
    }
    let ring = R::new(r.x, r.y, r.w, r.h - 38);
    let (cx, cy) = (ring.x + ring.w / 2, ring.y + ring.h / 2);
    let rad = (ring.w.min(ring.h) / 2 - 6) as f32;
    let dot = if size == "l" {
        6
    } else if size == "s" {
        4
    } else {
        5
    };
    // заполнено: идёт — доля оставшегося от выбранного, стоит — выбранное от часа
    let frac = if tm.running() || tm.left > 0 {
        shown as f32 / tm.set.max(1) as f32
    } else {
        (shown.min(3600)) as f32 / 3600.0
    };
    let lit = (frac * 60.0).ceil() as i32;
    // вышло время: кольцо мигает раз в полсекунды
    let blink = tm.done && st.blink;
    for i in 0..60 {
        let a = (i as f32 * 6.0 - 90.0).to_radians();
        let (x, y) = (cx as f32 + a.cos() * rad, cy as f32 + a.sin() * rad);
        let big = i % 5 == 0;
        let d = if big { dot + 1 } else { dot - 1 };
        let col = if tm.done {
            if blink {
                t.ember
            } else {
                t.border
            }
        } else if i < lit {
            c
        } else {
            t.border.fade(0.8)
        };
        ui.cv.fill(
            R::new(x.round() as i32 - d / 2, y.round() as i32 - d / 2, d, d),
            col,
        );
    }
    let face = font::px(match size {
        "s" => 24,
        "l" => 48,
        _ => 32,
    });
    let edit = if id == TAB {
        st.watch.edit.as_deref()
    } else {
        None
    };
    let s = edit.map_or_else(|| fmt(shown), crate::watch::edit_text);
    let lh = ui.f.line(face);
    let col = if edit.is_some() {
        t.red
    } else if tm.done && blink {
        t.ember
    } else {
        t.text_hi
    };
    ui.text_center(face, R::new(ring.x, cy - lh / 2 - 6, ring.w, lh), &s, col);
    let hint = if edit.is_some() {
        crate::i18n::tr("цифры и Enter")
    } else if tm.done {
        crate::i18n::tr("время!")
    } else if tm.running() {
        crate::i18n::tr("идёт")
    } else if tm.left > 0 {
        crate::i18n::tr("пауза")
    } else if id == TAB {
        crate::i18n::tr("крути, тяни, два щелчка")
    } else {
        crate::i18n::tr("крути колесо")
    };
    ui.text_center(
        PX,
        R::new(ring.x, cy + lh / 2 - 2, ring.w, 18),
        hint,
        t.text_faint,
    );
    // колесо — над кольцом (пока не идёт); у вкладки его ещё тянут и вписывают время (watch.rs)
    ui.zone(
        ring,
        if id == TAB {
            Act::WatchTime
        } else {
            Act::TimerWheel(id)
        },
        Cur::Default,
    );
    let by = r.bottom() - 28;
    let bw = (r.w - 8) / 2;
    // подписи без значков: «запустить» и «сбросить» влезают и в маленький таймер
    let label = if tm.running() {
        "пауза"
    } else if tm.left > 0 {
        "дальше"
    } else {
        "запустить"
    };
    let can = tm.running() || tm.left > 0 || (tm.set > 0 && !tm.done);
    ui.button(
        R::new(r.x, by, bw, 28),
        label,
        "",
        Tone::Primary,
        false,
        can,
        Act::TimerGo(id),
    );
    ui.button(
        R::new(r.x + bw + 8, by, r.w - bw - 8, 28),
        "сбросить",
        "",
        Tone::Plain,
        false,
        tm.set > 0 || tm.done || tm.left > 0,
        Act::TimerReset(id),
    );
}

impl App {
    fn timer_mut(&mut self, id: u32) -> &mut Timer {
        self.st.timers.entry(id).or_default()
    }

    fn timer_changed(&mut self, id: u32) {
        self.st.timers.retain(|k, _| {
            *k == TAB || (LAUNCH..TAB).contains(k) || self.st.set.widgets.iter().any(|w| w.id == *k)
        });
        save(&self.st.timers);
        self.timer_dirty(id);
    }

    /// таймер на экране: виджет или вкладка «часы»; любой — ещё и в умных часах (бар, их список)
    fn timer_dirty(&mut self, id: u32) {
        if id == TAB || (LAUNCH..TAB).contains(&id) {
            self.dirty(&SKind::Popup);
        } else {
            self.dirty(&SKind::Widget(id));
        }
        if crate::jobs::placed(&self.st.set) {
            self.dirty(&SKind::Bar);
            if self.st.popup_is("jobs") {
                self.dirty(&SKind::Popup);
            }
        }
    }

    /// таймер из лаунчера: запустить сразу
    pub fn timer_launch(&mut self, plan: &Plan, label: &str) -> u32 {
        let id = self
            .st
            .timers
            .keys()
            .copied()
            .filter(|k| (LAUNCH..TAB).contains(k))
            .max()
            .map_or(LAUNCH, |k| k + 1);
        let n = now();
        let t = match plan {
            Plan::Count(s) => Timer {
                set: *s,
                end: n + *s as u64,
                label: label.into(),
                ..Default::default()
            },
            Plan::Alarm(h, m) => {
                let tm = crate::clock::local_now();
                let cur = tm.hour as i64 * 3600 + tm.min as i64 * 60 + tm.sec as i64;
                let mut left = (*h as i64 * 3600 + *m as i64 * 60) - cur;
                if left <= 0 {
                    left += 86400;
                }
                Timer {
                    set: left as u32,
                    end: n + left as u64,
                    label: label.into(),
                    kind: "alarm".into(),
                    ..Default::default()
                }
            }
            Plan::Stopwatch => Timer {
                start: n,
                label: label.into(),
                kind: "stopwatch".into(),
                ..Default::default()
            },
        };
        self.st.timers.insert(id, t);
        self.timer_changed(id);
        id
    }

    /// убрать таймер из лаунчера (крестик в списке задач); у виджета — сбросить
    pub fn timer_remove(&mut self, id: u32) {
        if (LAUNCH..TAB).contains(&id) {
            self.st.timers.remove(&id);
            self.timer_changed(id);
        } else {
            let t = self.timer_mut(id);
            *t = Timer {
                set: t.set,
                ..Default::default()
            };
            self.timer_changed(id);
        }
    }

    /// громкость сигнала: у виджета — своя; у вкладки — первого виджета-таймера
    pub fn timer_volume(&self, id: u32) -> f32 {
        let ws = &self.st.set.widgets;
        let w = if id == TAB || id >= LAUNCH {
            ws.iter().find(|w| w.kind == "timer")
        } else {
            ws.iter().find(|w| w.id == id)
        };
        w.map_or(0.7, |w| w.volume)
    }

    /// выбрать время (стоящему таймеру): колесо, мышь, ввод
    pub fn timer_set(&mut self, id: u32, secs: u32) {
        let t = self.timer_mut(id);
        if t.running() || t.left > 0 {
            return;
        }
        t.done = false;
        t.set = secs.min(MAX);
        self.timer_changed(id);
    }

    /// колесо над кольцом: шаг по скорости, вверх — больше
    pub fn timer_wheel(&mut self, id: u32, up: bool) {
        let now = Instant::now();
        let gap = self
            .st
            .timer_wheel_at
            .insert(id, now)
            .map_or(u128::MAX, |t| now.duration_since(t).as_millis());
        let step = wheel_step(gap);
        let t = self.timer_mut(id);
        if t.running() || t.left > 0 {
            return;
        }
        t.done = false;
        t.set = if up {
            (t.set + step).min(MAX)
        } else {
            t.set.saturating_sub(step)
        };
        // ровно по шагу: 1:07 после быстрой прокрутки → 1:00/1:15, а не «грязные» секунды
        t.set -= t.set % 15;
        self.timer_changed(id);
    }

    /// запустить, на паузу, продолжить
    pub fn timer_go(&mut self, id: u32) {
        let n = now();
        let t = self.timer_mut(id);
        if t.stopwatch() {
            if t.start > 0 {
                t.left = t.elapsed(n);
                t.start = 0;
            } else {
                t.start = n;
            }
        } else if t.running() {
            t.left = t.end.saturating_sub(n) as u32;
            t.end = 0;
        } else if t.left > 0 {
            t.end = n + t.left as u64;
            t.left = 0;
        } else if t.set > 0 {
            t.done = false;
            t.end = n + t.set as u64;
        }
        self.timer_changed(id);
    }

    pub fn timer_reset(&mut self, id: u32) {
        let t = self.timer_mut(id);
        if t.stopwatch() {
            t.left = 0;
            t.start = 0;
            return self.timer_changed(id);
        }
        let (keep, was_idle) = (t.set, !t.running() && t.left == 0 && !t.done);
        // второй «сбросить» у стоящего — ноль
        *t = Timer {
            set: if was_idle { 0 } else { keep },
            ..Default::default()
        };
        self.timer_changed(id);
    }

    /// из тика: идущие — перерисовать, вышедшие — сигнал и уведомление
    pub fn timer_tick(&mut self) {
        let n = now();
        let mut rang = vec![];
        for (id, t) in self.st.timers.iter_mut() {
            if t.end > 0 && n >= t.end {
                t.end = 0;
                t.left = 0;
                t.done = true;
                rang.push((*id, t.clone()));
            }
        }
        let live: Vec<u32> = self
            .st
            .timers
            .iter()
            .filter(|(_, t)| t.running() || t.done)
            .map(|(id, _)| *id)
            .collect();
        for id in live {
            self.timer_dirty(id);
        }
        if !rang.is_empty() {
            for &(id, _) in &rang {
                crate::sound::chime(self.timer_volume(id));
            }
            for (id, t) in rang {
                let what = if t.kind == "alarm" {
                    crate::i18n::tr("будильник")
                } else {
                    crate::i18n::tr("таймер")
                };
                let body = if t.label.is_empty() {
                    crate::tf!("прошло {}", "{} is up", fmt(t.set))
                } else {
                    crate::tf!("{} · прошло {}", "{} · {} is up", t.label, fmt(t.set))
                };
                self.toast_note(what, &body);
                // из лаунчера — своё дело сделал: вспышка в умных часах и из списка
                if (LAUNCH..TAB).contains(&id) {
                    self.st.timers.remove(&id);
                    self.jobs_timer_rang(&t);
                }
            }
            save(&self.st.timers);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_speeds_up_and_time_formats() {
        assert_eq!(wheel_step(500), 15);
        assert_eq!(wheel_step(120), 60);
        assert_eq!(wheel_step(30), 300);
        assert_eq!(fmt(330), "05:30");
        assert_eq!(fmt(3930), "1:05:30");
    }

    #[test]
    fn launcher_phrases() {
        let p = |q: &str| parse_phrase(q);
        assert_eq!(p("5m чай"), Some((Plan::Count(300), "чай".into())));
        assert_eq!(p("таймер 10"), Some((Plan::Count(600), String::new())));
        assert_eq!(p("1ч30 Стирка"), Some((Plan::Count(5400), "Стирка".into())));
        assert_eq!(p("5 мин яйца"), Some((Plan::Count(300), "яйца".into())));
        assert_eq!(p("90сек"), Some((Plan::Count(90), String::new())));
        assert_eq!(p("timer 2m30"), Some((Plan::Count(150), String::new())));
        assert_eq!(
            p("в 18:30 созвон"),
            Some((Plan::Alarm(18, 30), "созвон".into()))
        );
        assert_eq!(
            p("будильник 7:05"),
            Some((Plan::Alarm(7, 5), String::new()))
        );
        assert_eq!(p("таймер 5:00"), Some((Plan::Count(300), String::new())));
        assert_eq!(p("секундомер бег"), Some((Plan::Stopwatch, "бег".into())));
        // не таймеры: калькулятор, слова, приложения
        assert_eq!(p("5"), None);
        assert_eq!(p("2+2"), None);
        assert_eq!(p("firefox"), None);
        assert_eq!(p("mpv"), None);
        assert_eq!(p("25:99"), None);
    }

    #[test]
    fn shown_time_by_state() {
        let t = Timer {
            set: 300,
            ..Default::default()
        };
        assert_eq!(t.shown(1000), 300);
        let t = Timer {
            set: 300,
            end: 1100,
            ..Default::default()
        };
        assert_eq!(t.shown(1000), 100);
        let t = Timer {
            set: 300,
            left: 42,
            ..Default::default()
        };
        assert_eq!(t.shown(1000), 42);
        let t = Timer {
            set: 300,
            done: true,
            ..Default::default()
        };
        assert_eq!(t.shown(1000), 0);
    }
}
