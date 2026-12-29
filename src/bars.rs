// Полоса прокрутки — одна на весь шелл: под курсором становится шире, бегунок можно тащить, нажатие
// мимо него — прыжок туда. Рисует её `bar` там, где список; куда листать, знает `App::roll_set`.
// Плавный ход — тоже здесь: `glide` ведёт показанное место к тому, куда пролистали.

use crate::app::{App, SKind, State};
use crate::ctlpanel::blob;
use crate::gfx::{C, R};
use crate::motion::{key, Motion, QUICK};
use crate::ui::{Act, Cur, Ui};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;

/// чей это список
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Bar {
    /// страница настроек
    Page,
    /// вкладки прежнего окна настроек
    Side,
    /// журнал сборки
    Log,
    Fonts,
    Drop,
    Walls,
    Emoji,
    Clip,
    Launch,
    Notifs,
    Notes(u32),
}

impl Bar {
    /// зона списка под полосой: колесо над полосой листает его же
    pub fn list(self) -> Act {
        match self {
            Bar::Page => Act::SScroll,
            Bar::Side => Act::SSideScroll,
            Bar::Log => Act::UpdLog,
            Bar::Fonts => Act::SFontScroll,
            Bar::Drop => Act::DropScroll,
            Bar::Walls => Act::WallsScroll,
            Bar::Emoji => Act::EmojiGrid,
            Bar::Clip => Act::ClipList,
            Bar::Launch => Act::LaunchList,
            Bar::Notifs => Act::NotifList,
            Bar::Notes(id) => Act::NotesBody(id),
        }
    }

    fn num(self) -> u32 {
        match self {
            Bar::Page => 0,
            Bar::Side => 1,
            Bar::Log => 2,
            Bar::Fonts => 3,
            Bar::Drop => 4,
            Bar::Walls => 5,
            Bar::Emoji => 6,
            Bar::Clip => 7,
            Bar::Launch => 8,
            Bar::Notifs => 9,
            Bar::Notes(id) => 100 + id,
        }
    }
}

/// полоса в последнем кадре: бегунок вдоль дорожки (пиксели) и сколько всего листать
#[derive(Clone, Copy)]
struct Seen {
    lying: bool,
    len: f32,
    thumb: f32,
    at: f32,
    max: f32,
}

#[derive(Default)]
pub struct Bars {
    seen: RefCell<HashMap<Bar, Seen>>,
    /// бегунок в руке: чей и за какое место взялись
    held: Cell<Option<(Bar, f32)>>,
    wide: Motion,
    /// показанное место списка: чьё содержимое, где оно и когда был кадр
    run: RefCell<HashMap<Bar, (u64, f32, Instant)>>,
}

impl Bars {
    /// список открыли заново: ехать со старого места не надо
    pub fn fresh(&self, who: Bar) {
        self.run.borrow_mut().remove(&who);
    }

    /// показанное место в последнем кадре
    pub fn now(&self, who: Bar) -> Option<f32> {
        self.run.borrow().get(&who).map(|r| r.1)
    }
}

/// сколько страницы настроек сейчас уехало вверх
pub fn page_at(st: &State) -> i32 {
    st.bars.now(Bar::Page).map_or(0, |v| v.round() as i32)
}

/// метка содержимого для `glide`
pub fn tag(s: &str) -> u64 {
    hikari_px::fnv(hikari_px::FNV0, s.as_bytes())
}

/// за сколько секунд список проходит две трети пути; за бегунком — почти сразу
const RUN: f32 = 0.065;
const HELD: f32 = 0.02;

/// Где показать список, который пролистали до to: он едет туда с торможением. what — чьё это
/// содержимое (`tag`): сменилось — новое стоит на месте сразу
pub fn glide(ui: &mut Ui, st: &State, who: Bar, what: u64, to: f32) -> f32 {
    let mut run = st.bars.run.borrow_mut();
    let at = match run.get(&who).filter(|r| r.0 == what && st.animations()) {
        Some(&(_, v, seen)) => {
            let held = st.bars.held.get().is_some_and(|h| h.0 == who);
            let slow = st.set.anim_speed.max(0.1) * crate::debug::slow();
            crate::ctlpanel::follow(v, to, seen, if held { HELD } else { RUN * slow })
        }
        None => to,
    };
    run.insert(who, (what, at, Instant::now()));
    ui.anim |= at != to;
    at
}

/// То же для списка из одинаковых строк высотой h, где сверху строка top: с какой строки рисовать и
/// на сколько пикселей она уехала вверх
pub fn glide_rows(ui: &mut Ui, st: &State, who: Bar, what: u64, top: usize, h: i32) -> (usize, i32, f32) {
    let at = glide(ui, st, who, what, top as f32).max(0.0);
    let first = at.floor();
    (first as usize, ((at - first) * h as f32).round() as i32, at)
}

/// наименьший бегунок: в него надо попасть
const THUMB: f32 = 28.0;
/// насколько полоса шире под курсором и сколько места вокруг ловит мышь
const GROW: f32 = 4.0;
const REACH: i32 = 5;

/// Полоса на дорожке track (лежачая — если она шире, чем выше): видно view из full, сверху
/// пролистано at — в единицах самого списка (пиксели, строки)
pub fn bar(ui: &mut Ui, st: &State, who: Bar, track: R, (view, full): (i32, i32), at: f32, ink: C) {
    if full <= view || track.empty() {
        st.bars.seen.borrow_mut().remove(&who);
        return;
    }
    let lying = track.w > track.h;
    let len = if lying { track.w } else { track.h } as f32;
    let thumb = (len * view as f32 / full as f32).max(THUMB).min(len);
    let max = (full - view) as f32;
    let pos = (len - thumb) * (at / max).clamp(0.0, 1.0);
    st.bars.seen.borrow_mut().insert(who, Seen { lying, len, thumb, at: pos, max });
    let hit = if lying {
        R::new(track.x, track.y - REACH, track.w, track.h + 2 * REACH)
    } else {
        R::new(track.x - REACH, track.y, track.w + 2 * REACH, track.h)
    };
    let held = st.bars.held.get().is_some_and(|h| h.0 == who);
    let hot = held || ui.hover(hit);
    let k = st.bars.wide.one(ui, st, key(1, who.num()), 0.0, if hot { 1.0 } else { 0.0 }, QUICK);
    // шире — в обе стороны, и у дорожки, и у бегунка
    let grow = (GROW * k / 2.0).round() as i32;
    let around = |r: R| if lying { R::new(r.x, r.y - grow, r.w, r.h + 2 * grow) } else { R::new(r.x - grow, r.y, r.w + 2 * grow, r.h) };
    let whole = around(track);
    let rad = whole.w.min(whole.h) / 2;
    blob(ui, whole, rad, ui.t.border.fade(0.35 + 0.65 * k));
    let (p, l) = (pos.round() as i32, thumb.round() as i32);
    let t = if lying { R::new(track.x + p, track.y, l, track.h) } else { R::new(track.x, track.y + p, track.w, l) };
    blob(ui, around(t), rad, if held { ui.t.text_hi } else { ink });
    ui.zone(hit, Act::Roll(who), Cur::Default);
}

impl App {
    /// ведут бегунок: press — где взялись, to — где сейчас, вдоль зоны полосы
    pub(crate) fn roll_drag(&mut self, who: Bar, zone: R, press: (f64, f64), (x, y): (f64, f64)) {
        let Some(s) = self.st.bars.seen.borrow().get(&who).copied() else { return };
        let along = |x: f64, y: f64| if s.lying { x - f64::from(zone.x) } else { y - f64::from(zone.y) } as f32;
        let grab = match self.st.bars.held.get().filter(|h| h.0 == who) {
            Some(h) => h.1,
            None => {
                // за бегунок — с того места, где взяли; мимо — он встаёт серединой под курсор
                let g = along(press.0, press.1) - s.at;
                let g = if (0.0..=s.thumb).contains(&g) { g } else { s.thumb / 2.0 };
                self.st.bars.held.set(Some((who, g)));
                g
            }
        };
        let k = (along(x, y) - grab) / (s.len - s.thumb).max(1.0);
        self.roll_set(who, k.clamp(0.0, 1.0) * s.max);
    }

    pub(crate) fn roll_drop(&mut self) {
        self.st.bars.held.set(None);
        self.dirty_panels();
        self.dirty_where(|k| matches!(k, SKind::Widget(_)));
    }

    /// список who пролистан до at, в его единицах
    fn roll_set(&mut self, who: Bar, at: f32) {
        let n = at.round().max(0.0) as i32;
        match who {
            Bar::Page => {
                self.drop_close();
                self.st.flash_off.set(None);
                self.st.sscroll = (n, self.st.stab);
            }
            Bar::Side => self.st.stab_scroll.set(n),
            // журнал считает от хвоста: внизу — ноль
            Bar::Log => {
                let max = self.log_max();
                self.st.upd.scroll.set((max - n).clamp(0, max));
            }
            Bar::Fonts => self.st.font_scroll = n as usize,
            Bar::Drop => {
                if let Some(d) = self.st.drop.as_mut() {
                    d.top = n as usize;
                }
            }
            Bar::Walls => {
                self.walls_to(n);
            }
            Bar::Emoji => self.st.emoji.scroll = n as usize,
            Bar::Clip => self.clip_to(n),
            Bar::Launch => self.launcher_to(n as usize),
            Bar::Notifs => self.st.notif_scroll = n,
            Bar::Notes(id) => {
                if let Some(n1) = self.st.notes.get_mut(&id) {
                    n1.scroll = n;
                }
                self.dirty(&SKind::Widget(id));
                return;
            }
        }
        self.dirty_where(|k| matches!(k, SKind::Settings | SKind::Popup | SKind::Modal));
    }

    /// сколько строк журнала сборки не видно
    pub(crate) fn log_max(&self) -> i32 {
        self.st.bars.seen.borrow().get(&Bar::Log).map_or(0, |s| s.max as i32)
    }
}

#[cfg(test)]
impl Bars {
    /// бегунок в последнем кадре: где он и какой длины
    pub(crate) fn thumb(&self, who: Bar) -> Option<(f32, f32)> {
        self.seen.borrow().get(&who).map(|s| (s.at, s.thumb))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Settings, font::Fonts, gfx::Canvas, wm::Wm};

    fn with<T>(st: &State, f: impl FnOnce(&mut Ui) -> T) -> T {
        let mut px = vec![0; 100 * 400];
        let (mut fonts, mut icons) = (Fonts::new(), crate::icons::Icons::new("hicolor"));
        let mut ui = Ui {
            cv: Canvas::new(&mut px, 100, 400), f: &mut fonts, ic: &mut icons, t: st.t, zones: vec![],
            ptr: None, down: false, anim: false, blink: false, tr: crate::i18n::tr,
        };
        f(&mut ui)
    }

    #[test]
    fn a_list_rides_to_its_place_and_new_content_does_not() {
        let mut st = State::new(Settings::default(), Wm::default());
        st.set.animations = true;
        let go = |st: &State, what: &str, to: f32| with(st, |ui| (glide(ui, st, Bar::Page, tag(what), to), ui.anim));
        assert_eq!(go(&st, "color", 0.0), (0.0, false));
        let mut last = 0.0;
        for i in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(8));
            let (at, moving) = go(&st, "color", 480.0);
            assert!(at >= last && at <= 480.0, "без рывков и перелёта");
            assert!(i > 0 || at < 300.0, "не прыжком");
            assert_eq!(moving, at != 480.0);
            last = at;
        }
        assert_eq!(last, 480.0);
        // другая вкладка открывается сразу на своём месте; без анимаций — сразу у цели
        assert_eq!(go(&st, "wall", 0.0), (0.0, false));
        st.set.animations = false;
        assert_eq!(go(&st, "wall", 200.0), (200.0, false));
    }

    #[test]
    fn the_thumb_shows_the_place_and_catches_the_mouse_around_it() {
        let st = State::new(Settings::default(), Wm::default());
        let track = R::new(50, 10, 4, 300);
        let zones = with(&st, |ui| {
            bar(ui, &st, Bar::Log, track, (10, 40), 30.0, ui.t.text);
            ui.zones.iter().map(|z| (z.act.clone(), z.r)).collect::<Vec<_>>()
        });
        let (at, len) = st.bars.thumb(Bar::Log).unwrap();
        assert_eq!((at + len, len), (300.0, 75.0), "внизу списка бегунок у нижнего края");
        assert!(matches!(&zones[..], [(Act::Roll(Bar::Log), r)] if r.w >= 14 && r.h == 300));
        // всё поместилось — полосы нет
        with(&st, |ui| bar(ui, &st, Bar::Log, track, (40, 40), 0.0, ui.t.text));
        assert!(st.bars.thumb(Bar::Log).is_none());
    }
}
