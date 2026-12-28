// Бар поверх полноэкранного окна (настройки → бар, «бар поверх полноэкранного»): пока в фокусе
// окно на весь экран, у верхнего края над местом бара — невидимая полоса в 2 px на слое Overlay.
// Курсор держат на ней 1.2 с — бар (островок) встаёт заново на Overlay, поверх окна; курсор ушёл с
// него и всплывашек нет — обратно на свой слой.

use crate::app::{App, SKind};
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::time::{Duration, Instant};

/// сколько держать курсор у края: над полноэкранным — подольше (чтобы не дёргался в игре),
/// при автоскрытии — почти сразу
const HOLD: Duration = Duration::from_millis(1200);
const HOLD_TUCKED: Duration = Duration::from_millis(250);
/// курсор ушёл с бара — через сколько он прячется обратно
const LEAVE: Duration = Duration::from_millis(800);

#[derive(Default)]
pub struct Peek {
    /// бар сейчас поверх полноэкранного
    pub on: bool,
    /// курсор на полосе с этого момента
    pub at: Option<Instant>,
    /// курсор ушёл с бара тогда
    pub leave: Option<Instant>,
    /// одноразовый таймер «продержали у края»: на какой полосе он заведён
    timer: Option<(calloop::RegistrationToken, u32)>,
}

impl App {
    /// полоса у края: нужна, пока включено, в фокусе окно на весь экран и бар не поднят
    pub fn peek_sync(&mut self) {
        self.shelf_edge_sync();
        let out = self.focus_out();
        // и нижний бар: полоса — у того края, где он
        let base = !self.st.peek.on && !self.st.bar_hidden && self.bar_on(&out);
        let full = self.st.set.bar_peek && self.st.game.fullscreen;
        let want = base && (full || self.bar_tucked(&out));
        // слой полосы: над полноэкранным — Overlay; при автоскрытии — Top, над окнами
        let key = format!(
            "{} {}",
            if self.st.game.fullscreen { "over" } else { "top" },
            crate::bar::edge(&self.st.set)
        );
        let mut have: Vec<u32> = self.find(&SKind::PeekEdge);
        // слой сменился или фокус ушёл на другой монитор — полосу заново
        if have.iter().any(|id| {
            self.surfs
                .get(id)
                .is_some_and(|s| s.anchor_side != key || s.output != out)
        }) {
            for id in have.drain(..) {
                self.destroy(id);
            }
        }
        if !want {
            for id in have {
                self.destroy(id);
            }
            self.st.peek.at = None;
            return;
        }
        if have.is_empty() {
            let (ow, oh) = self.output_size(&out);
            let (_, side, _) = crate::bar::geo_on(&self.st.set, ow, oh);
            let layer = if self.st.game.fullscreen {
                Layer::Overlay
            } else {
                Layer::Top
            };
            // у того края, где бар: полоса в 2 px над его местом
            let (anchor, size, margin) = match crate::bar::edge(&self.st.set) {
                "bottom" => (Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT, (0, 2), (0, side, 0, side)),
                "left" => (Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM, (2, 0), (side, 0, side, 0)),
                "right" => (Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM, (2, 0), (side, 0, side, 0)),
                _ => (Anchor::TOP | Anchor::LEFT | Anchor::RIGHT, (0, 2), (0, side, 0, side)),
            };
            let id = self.mk(
                SKind::PeekEdge,
                &out,
                layer,
                "hikari-peek",
                anchor,
                size,
                margin,
                -1,
                KeyboardInteractivity::None,
            );
            if let Some(s) = self.surfs.get_mut(&id) {
                s.anchor_side = key;
            }
        }
    }

    /// курсор на полосе / ушёл с неё; на баре или его всплывашке / ушёл
    /// Ждать продержки — своим одноразовым таймером: общий тик в простое заведён на секунду, и
    /// первое наведение ждало бы его почти секунду вместо 250 мс
    pub fn peek_edge(&mut self, on: bool) {
        self.st.peek.at = on.then(Instant::now);
        if let Some((t, _)) = self.st.peek.timer.take() {
            self.handle.remove(t);
        }
        if !on {
            return;
        }
        // полоса (под курсором, иначе та, что есть): таймер верен только ей — её пересоздали,
        // фокус ушёл на другой монитор — мимо
        let Some(sid) = self
            .ptr
            .map(|p| p.0)
            .filter(|id| self.surf_kind(*id) == Some(SKind::PeekEdge))
            .or_else(|| self.find(&SKind::PeekEdge).into_iter().next())
        else {
            return;
        };
        let hold = self.peek_hold();
        let t = self
            .handle
            .insert_source(
                calloop::timer::Timer::from_duration(hold),
                move |_, _, app: &mut App| {
                    let mine = app.st.peek.timer.as_ref().is_some_and(|t| t.1 == sid);
                    if mine {
                        app.st.peek.timer = None;
                        // курсор ушёл — peek_edge(false) уже снял at и таймер
                        let still = app
                            .surfs
                            .get(&sid)
                            .is_some_and(|s| !s.closing && s.output == app.focus_out());
                        if still && app.st.peek.at.is_some() {
                            app.st.peek.at = None;
                            app.peek_set(true);
                            let _ = app.conn.flush();
                        }
                    }
                    calloop::timer::TimeoutAction::Drop
                },
            )
            .ok();
        self.st.peek.timer = t.map(|t| (t, sid));
    }

    /// бар и док прячутся у одного края: наведение на него поднимает оба
    pub fn peek_shares_dock(&self) -> bool {
        crate::bar::edge(&self.st.set) != "top"
            && crate::bar::edge(&self.st.set) == self.st.set.dock_side
            && (self.st.peek.on || !self.find(&SKind::PeekEdge).is_empty())
    }

    /// сколько держать курсор у края сейчас
    pub(crate) fn peek_hold(&self) -> Duration {
        if self.st.game.fullscreen {
            HOLD
        } else {
            HOLD_TUCKED
        }
    }
    pub fn peek_bar(&mut self, on: bool) {
        if self.st.peek.on {
            self.st.peek.leave = (!on).then(Instant::now);
        }
    }

    /// тик: продержали — поднять; ушли и ничего не открыто — опустить; окно больше не на весь экран
    pub fn peek_tick(&mut self) {
        let hold = self.peek_hold();
        if self.st.peek.at.is_some_and(|t| t.elapsed() >= hold) {
            self.st.peek.at = None;
            self.peek_set(true);
            return;
        }
        if !self.st.peek.on {
            return;
        }
        // открыта всплывашка, меню или раскрытый островок — держать: им отдан фокус клавиатуры, и
        // niri на это время не видит окна в фокусе (game.fullscreen падает), хотя оно на месте
        let busy = self.st.popup.is_some() || self.st.menu.is_some() || self.st.modal.is_some() || self.shelf_busy();
        let gone = self.st.peek.leave.is_some_and(|t| t.elapsed() >= LEAVE);
        if !busy && gone {
            self.peek_set(false);
        }
    }

    /// бар на Overlay (поверх полноэкранного) или обратно на Top
    pub(crate) fn peek_set(&mut self, on: bool) {
        self.st.peek.on = on;
        // поднят: если курсор так и не придёт на бар — спрятать, как если бы он ушёл
        self.st.peek.leave = on.then(Instant::now);
        if !on {
            self.close_popup_now();
            self.close_menu();
        }
        // прежний рассыпается, новый на своём слое проявляется
        self.close_kind(&SKind::Bar);
        self.sync_bar_outputs();
        self.peek_sync();
        self.dirty(&SKind::Bar);
    }

    /// бар спрятан автоскрытием на мониторе out: «всегда» — да; «умно» — если на его столе есть окна
    pub fn bar_tucked(&self, out: &str) -> bool {
        match self.st.set.bar_hide.as_str() {
            "always" => true,
            "smart" => self
                .st
                .wm
                .active_ws(out)
                .is_some_and(|w| self.st.wm.has_windows(w.id)),
            _ => false,
        }
    }

    /// столы или окна сменились: умное автоскрытие — показать или спрятать бар
    pub fn tuck_sync(&mut self) {
        if self.st.set.bar_hide != "smart" || self.st.peek.on {
            return;
        }
        let names = self.output_names();
        // бар есть там, где его быть не должно, или наоборот (как решает sync_bar_outputs)
        let stale = names.iter().any(|n| {
            self.find_on(&SKind::Bar, n).is_some()
                != (!self.st.bar_hidden && self.bar_on(n) && !self.bar_tucked(n))
        });
        if stale {
            self.close_kind(&SKind::Bar);
            self.sync_bar_outputs();
            self.peek_sync();
            self.sync_dock();
            self.sync_widgets();
        }
    }

    /// слой бара и его всплывашек: поднят (над полноэкранным или из автоскрытия) — Overlay.
    /// Не по game.fullscreen: открытый раскрытый берёт фокус клавиатуры, niri на это время не
    /// видит окна в фокусе — и раскрытый встал бы на Top, под поднятый бар
    pub fn bar_layer(&self) -> Layer {
        if self.st.peek.on {
            Layer::Overlay
        } else {
            Layer::Top
        }
    }
}
