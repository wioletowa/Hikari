// «Кофеин» действует до повторного щелчка, выхода из шелла или конца выбранного времени.
// Wayland отвечает за простой на экранах, logind — за IdleAction системы.
// Явный сон, закрытие крышки и блокировка вручную остаются доступны.
use crate::app::{App, Msg, SKind};
use crate::shellsurf::Shell;
use std::time::{Duration, Instant};
use wayland_client::QueueHandle;
use wayland_protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};
use zbus::zvariant::OwnedFd;

pub(crate) type Manager = ZwpIdleInhibitManagerV1;
pub(crate) type Inhibitor = ZwpIdleInhibitorV1;
wayland_client::delegate_noop!(App: Manager);
wayland_client::delegate_noop!(App: Inhibitor);

/// на сколько минут можно включить; 0 — вечно
pub const MINS: [u32; 5] = [0, 15, 30, 60, 90];

#[derive(Default)]
pub struct Caffeine {
    pub on: bool,
    /// когда выключится сам; None — не выключится
    until: Option<Instant>,
    /// остаток в минутах, показанный в последний раз
    shown: Option<u64>,
    generation: u64,
    fd: Option<OwnedFd>,
}

fn ends(mins: u32) -> Option<Instant> {
    (mins > 0).then(|| Instant::now() + Duration::from_secs(u64::from(mins) * 60))
}

fn unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn dnd_end(mins: u32) -> u64 {
    if mins > 0 { unix() + u64::from(mins) * 60 } else { 0 }
}

/// сколько минут «не беспокоить» ещё продержится; без таймера — None
pub fn dnd_left(on: bool, until: u64) -> Option<u64> {
    (on && until > 0).then(|| until.saturating_sub(unix()).div_ceil(60).max(1))
}

/// «14 мин», «1 ч 29 м» — коротко: под названием плитки места мало
pub fn left_text(mins: u64) -> String {
    if mins < 60 {
        crate::tf!("{} мин", "{} min", mins)
    } else if mins % 60 == 0 {
        crate::tf!("{} ч", "{} h", mins / 60)
    } else {
        crate::tf!("{} ч {} м", "{} h {} m", mins / 60, mins % 60)
    }
}

impl Caffeine {
    /// сколько осталось, минут (неполная — за целую); без таймера — None
    fn left(&self) -> Option<u64> {
        let s = self.until.filter(|_| self.on)?.saturating_duration_since(Instant::now()).as_secs_f32();
        Some((s / 60.0).ceil() as u64)
    }

    /// остаток словами, если включён с таймером
    pub fn left_note(&self) -> Option<String> {
        self.left().map(|m| left_text(m.max(1)))
    }

    pub(crate) fn bind(
        &self,
        mgr: Option<&Manager>,
        qh: &QueueHandle<App>,
        kind: &SKind,
        layer: &Shell,
    ) -> Option<Inhibitor> {
        // Видимая поверхность каждого монитора, в том числе после горячего подключения.
        if self.on && matches!(kind, SKind::Bar | SKind::Wall) {
            return Some(mgr?.create_inhibitor(layer.wl_surface(), qh, ()));
        }
        None
    }
}

impl App {
    pub fn toggle_caffeine(&mut self) {
        let c = &mut self.st.caffeine;
        c.on = !c.on;
        c.generation = c.generation.wrapping_add(1);
        c.until = if c.on { ends(self.st.set.caffeine_mins) } else { None };
        if c.on {
            let gen = c.generation;
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let fd = crate::net::system().and_then(|conn| {
                    crate::sleep::logind_inhibit(&conn, "idle", "кофеин", "block")
                });
                let _ = tx.send(Msg::Caffeine(gen, fd));
            });
        } else {
            c.fd = None;
        }
        for s in self.surfs.values_mut() {
            if let Some(i) = s.inhibitor.take() {
                i.destroy();
            }
            s.inhibitor = c.bind(self.inhibit_mgr.as_ref(), &self.qh, &s.kind, &s.layer);
        }
        self.setup_idle();
        self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup));
    }

    /// выбрали время: запомнить и включить на него; уже включён — отсчёт заново
    pub(crate) fn caffeine_for(&mut self, mins: u32) {
        self.st.set.caffeine_mins = mins;
        self.settings_changed();
        if self.st.caffeine.on {
            self.st.caffeine.until = ends(mins);
            self.dirty(&SKind::Popup);
        } else {
            self.toggle_caffeine();
        }
    }

    /// из тика: время вышло — выключить, сменилась минута — перерисовать остаток
    pub(crate) fn caffeine_tick(&mut self) {
        let left = self.st.caffeine.left();
        if left == Some(0) {
            self.toggle_caffeine();
        } else if left != self.st.caffeine.shown {
            self.dirty(&SKind::Popup);
        }
        self.st.caffeine.shown = left;
    }

    /// «не беспокоить» на столько минут; уже включено — отсчёт заново
    pub(crate) fn dnd_for(&mut self, mins: u32) {
        let s = &mut self.st.set;
        (s.dnd_mins, s.dnd, s.dnd_until) = (mins, true, dnd_end(mins));
        self.st.dnd_seen = Some((true, None));
        self.settings_changed();
        self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup));
    }

    /// из тика и сразу после нажатия: включили откуда угодно — завести отсчёт, вышло — выключить
    pub(crate) fn dnd_tick(&mut self) {
        let on = self.st.set.dnd;
        let was = self.st.dnd_seen;
        let until = self.st.set.dnd_until;
        // после запуска шелла прежний отсчёт продолжается
        if was.is_some_and(|w| w.0 != on) {
            self.st.set.dnd_until = if on { dnd_end(self.st.set.dnd_mins) } else { 0 };
        } else if on && until > 0 && unix() >= until {
            (self.st.set.dnd, self.st.set.dnd_until) = (false, 0);
        }
        let s = &self.st.set;
        let now = (s.dnd, dnd_left(s.dnd, s.dnd_until));
        let changed = s.dnd != on || s.dnd_until != until;
        if was != Some(now) {
            self.st.dnd_seen = Some(now);
            self.dirty_where(|k| matches!(k, SKind::Bar | SKind::Popup));
        }
        if changed {
            self.settings_changed();
        }
    }

    pub(crate) fn caffeine_ready(&mut self, gen: u64, fd: Option<OwnedFd>) {
        // Поздний ответ после выключения: fd закроется сразу.
        if self.st.caffeine.generation != gen || !self.st.caffeine.on {
            return;
        }
        if fd.is_none() && self.inhibit_mgr.is_none() {
            self.toggle_caffeine();
            self.toast_note("кофеин", "не удалось отключить сон при простое");
        } else {
            self.st.caffeine.fd = fd;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn running(mins: u32) -> Caffeine {
        Caffeine { on: true, until: ends(mins), ..Default::default() }
    }

    #[test]
    fn time_left_is_short_and_never_zero_while_on() {
        assert_eq!(running(0).left_note(), None);
        assert_eq!(running(15).left(), Some(15));
        let mut c = running(15);
        c.until = Some(Instant::now() + Duration::from_secs(20));
        assert_eq!(c.left(), Some(1));
        c.until = Some(Instant::now());
        assert_eq!(c.left(), Some(0));
        assert_eq!(dnd_left(true, unix() + 61), Some(2));
        assert_eq!((dnd_left(true, 0), dnd_left(false, unix() + 61)), (None, None));
        // выключенный остатка не показывает
        c = running(30);
        c.on = false;
        assert_eq!(c.left_note(), None);
        assert_eq!([left_text(14), left_text(60), left_text(89)], ["14 мин", "1 ч", "1 ч 29 м"]);
    }
}
