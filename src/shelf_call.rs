// Полку зовут мышью, без бинда (настройки → бар → полка): средней кнопкой по бару или задержав
// курсор у середины его края. Прижатый бар ловит курсор сам; у плавающего между ним и краем экрана
// щель — в ней лежит невидимая полоска (SKind::ShelfEdge), и только посередине.

use crate::app::{App, SKind, Surf};
use crate::shelf::View;
use crate::ui::Act;
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};

/// сколько держать курсор у края: дольше, чем он там задерживается мимоходом
const HOLD: Duration = Duration::from_millis(450);
/// место у края: столько в обе стороны от середины и вглубь прижатого бара
const REACH: i32 = 80;
const DEPTH: f64 = 4.0;
/// бар с полкой меняет размер, и курсор для него «уходит и приходит» — такое не считается
const BLINK: Duration = Duration::from_millis(300);

#[derive(Default)]
pub struct Call {
    /// курсор держат у края: на каком мониторе и таймер
    held: Option<(String, calloop::RegistrationToken)>,
    /// уже открывали: снова — только когда курсор отойдёт от края
    spent: bool,
    left: Option<Instant>,
}

/// средняя кнопка у этих модулей занята своим делом
fn own_middle(a: &Act) -> bool {
    matches!(a, Act::Task(_) | Act::Tray(_) | Act::PlugBar(_) | Act::Popup("sound" | "media"))
}

/// точка у середины края: along — от середины бара, deep — вглубь от его внешнего края
fn at_edge(along: f64, deep: f64) -> bool {
    along.abs() <= REACH as f64 && deep < DEPTH
}

impl App {
    /// щель между баром и краем экрана
    fn bar_gap(&self, out: &str) -> i32 {
        let (ow, oh) = self.output_size(out);
        crate::bar::geo_on(&self.st.set, ow, oh).0
    }

    /// мышь на баре или полоске: true — событие съедено
    pub(crate) fn shelf_call(&mut self, sid: u32, e: &PointerEvent) -> bool {
        let s = &self.st.set;
        if !s.shelf || !(s.shelf_hover || s.shelf_middle) {
            return false;
        }
        let Some(surf) = self.surfs.get(&sid).filter(|s| !s.closing) else { return false };
        // спрятанный бар: край сторожит его полоска (peek.rs), длиной во весь бар. Она исчезнет, как
        // только бар поднимется, а неподвижный курсор в новую полоску может и не войти — поэтому
        // счёт идёт отсюда и не сбивается
        let tucked = surf.kind == SKind::PeekEdge;
        let here = match surf.kind {
            SKind::Bar => self.edge_of_bar(surf, e.position),
            SKind::ShelfEdge => true,
            SKind::PeekEdge => {
                let along = if surf.h > surf.w { e.position.1 - surf.h as f64 / 2.0 } else { e.position.0 - surf.w as f64 / 2.0 };
                at_edge(along, 0.0)
            }
            _ => return false,
        };
        let hold = if tucked { HOLD.max(self.peek_hold() + HOLD / 2) } else { HOLD };
        let out = surf.output.clone();
        match e.kind {
            PointerEventKind::Press { button: 0x112, .. } if s.shelf_middle && surf.kind == SKind::Bar => return self.shelf_middle(sid, out, e.position),
            // щелчок у края — это по модулю под курсором, а не зов
            PointerEventKind::Press { .. } => self.shelf_unhold(),
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } if s.shelf_hover => {
                if self.st.shelf.call.left.take().is_some_and(|t| t.elapsed() > BLINK) {
                    self.st.shelf.call.spent = false;
                }
                if here {
                    self.shelf_hold(out, hold);
                } else {
                    self.shelf_unhold();
                    self.st.shelf.call.spent = false;
                }
            }
            PointerEventKind::Leave { .. } => {
                self.shelf_unhold();
                self.st.shelf.call.left = Some(Instant::now());
            }
            _ => {}
        }
        false
    }

    /// курсор у середины внешнего края прижатого бара
    fn edge_of_bar(&self, s: &Surf, (x, y): (f64, f64)) -> bool {
        let (along, deep) = View::new(&self.st.set, s.w, s.h).back(x, y);
        self.bar_gap(&s.output) == 0 && at_edge(along, deep)
    }

    /// средняя кнопка по бару: открыть или закрыть
    fn shelf_middle(&mut self, sid: u32, out: String, (x, y): (f64, f64)) -> bool {
        if self.st.config_test.is_some() {
            return false;
        }
        if self.st.shelf.open_on(&out) {
            self.shelf_close();
            return true;
        }
        if self.zone_at(sid, x, y).is_some_and(|z| own_middle(&z.act)) {
            return false;
        }
        self.shelf_unhold();
        // открыта в баре другого монитора — переезжает сюда
        self.shelf_close();
        self.shelf_open_on(out, false);
        true
    }

    fn shelf_hold(&mut self, out: String, hold: Duration) {
        let c = &self.st.shelf.call;
        if c.spent || self.press.is_some() || c.held.as_ref().is_some_and(|h| h.0 == out) {
            return;
        }
        self.shelf_unhold();
        let timer = calloop::timer::Timer::from_duration(hold);
        let t = self.handle.insert_source(timer, |_, _, app: &mut App| {
            if let Some((out, _)) = app.st.shelf.call.held.take() {
                app.st.shelf.call.spent = true;
                // поверх открытого меню или всплывашки сама не лезет
                let busy = app.st.popup.is_some() || app.st.menu.is_some() || app.st.modal.is_some();
                if !busy && app.st.config_test.is_none() {
                    app.shelf_open_on(out.clone(), false);
                    // курсор держат у края, значит, и на поднятом баре: «вход» в него композитор мог
                    // не прислать, и бар спрятался бы вместе с полкой. Опустит его закрытие полки
                    if app.st.shelf.open_on(&out) {
                        app.st.peek.leave = None;
                    }
                }
            }
            calloop::timer::TimeoutAction::Drop
        });
        self.st.shelf.call.held = t.ok().map(|t| (out, t));
    }

    fn shelf_unhold(&mut self) {
        if let Some((_, t)) = self.st.shelf.call.held.take() {
            self.handle.remove(t);
        }
    }

    /// полоски в щели: у каждого плавающего бара, что на экране. У спрятанного край сторожит peek.rs
    pub(crate) fn shelf_edge_sync(&mut self) {
        let on = self.st.set.shelf && self.st.set.shelf_hover && !self.st.bar_hidden;
        let edge = crate::bar::edge(&self.st.set);
        for out in self.output_names() {
            let gap = self.bar_gap(&out);
            let shown = self.st.peek.on || !self.bar_tucked(&out);
            let want = on && gap > 0 && shown && self.bar_on(&out);
            // над полноэкранным окном бар поднят на Overlay — и полоска там же
            let layer = if self.st.peek.on { Layer::Overlay } else { Layer::Top };
            let key = format!("{edge} {gap} {layer:?}");
            let have = self.find_on(&SKind::ShelfEdge, &out);
            if let Some(id) = have {
                if want && self.surfs.get(&id).is_some_and(|s| s.anchor_side == key) {
                    continue;
                }
                self.destroy(id);
            }
            if !want {
                continue;
            }
            // якорь к одному краю — слой сам ставит полоску посередине
            let (anchor, size) = match edge {
                "bottom" => (Anchor::BOTTOM, (2 * REACH, gap)),
                "left" => (Anchor::LEFT, (gap, 2 * REACH)),
                "right" => (Anchor::RIGHT, (gap, 2 * REACH)),
                _ => (Anchor::TOP, (2 * REACH, gap)),
            };
            let id = self.mk(SKind::ShelfEdge, &out, layer, "hikari-shelf-edge", anchor, size, (0, 0, 0, 0), -1, KeyboardInteractivity::None);
            if let Some(s) = self.surfs.get_mut(&id) {
                s.anchor_side = key;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_middle_of_the_edge_calls() {
        assert!(at_edge(0.0, 0.0) && at_edge(-80.0, 3.9));
        assert!(!at_edge(0.0, 4.0) && !at_edge(81.0, 0.0));
    }

    #[test]
    fn busy_middle_buttons_stay_theirs() {
        assert!(own_middle(&Act::Popup("media")) && own_middle(&Act::PlugBar("a:b".into())));
        assert!(!own_middle(&Act::Popup("cal")) && !own_middle(&Act::Block));
    }
}
