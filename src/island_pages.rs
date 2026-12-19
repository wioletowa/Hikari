// Explicit collapsed-island paging. No background work: only pointer-axis events.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Page {
    #[default]
    Modules,
    Lyrics,
    Player,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Available {
    pub lyrics: bool,
    pub player: bool,
}

impl Available {
    fn has(self, page: Page) -> bool {
        match page {
            Page::Modules => true,
            Page::Lyrics => self.lyrics,
            Page::Player => self.player,
        }
    }

    pub(crate) fn any_extra(self) -> bool {
        self.lyrics || self.player
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Step {
    Previous,
    Next,
}

impl Step {
    fn from_delta(delta: f64) -> Self {
        if delta < 0.0 {
            Self::Previous
        } else {
            Self::Next
        }
    }
}

impl Page {
    pub(crate) fn visible(self, available: Available) -> Self {
        if available.has(self) {
            self
        } else {
            Self::Modules
        }
    }

    pub(crate) fn step(self, direction: Step, available: Available) -> Self {
        use Page::{Lyrics, Modules, Player};
        let order = [Modules, Lyrics, Player];
        let at = match self.visible(available) {
            Modules => 0,
            Lyrics => 1,
            Player => 2,
        };
        let stride = match direction {
            Step::Next => 1,
            Step::Previous => order.len() - 1,
        };
        (1..=order.len())
            .map(|offset| order[(at + stride * offset) % order.len()])
            .find(|p| available.has(*p))
            .unwrap_or(Modules)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AxisDevice {
    /// Absolute smooth units from a finger; stop is expected.
    Finger,
    /// A wheel detent or high-resolution value120 steps divided by 120.
    Wheel,
    /// Some older/synthetic sources report neither discrete nor device metadata.
    Smooth,
}

#[derive(Default)]
pub(crate) struct AxisGate {
    device: Option<AxisDevice>,
    last: Option<Instant>,
    amount: f64,
    vertical: f64,
    latched: bool,
}

impl AxisGate {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn handle(
        &mut self,
        now: Instant,
        device: AxisDevice,
        horizontal: f64,
        vertical: f64,
        stop: bool,
    ) -> Option<Step> {
        const DOMINANCE: f64 = 1.6;
        let gap = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) > Duration::from_millis(320));
        // The compositor may omit source on a continuation frame.
        let device =
            if device == AxisDevice::Smooth && self.device == Some(AxisDevice::Finger) && !gap {
                AxisDevice::Finger
            } else {
                device
            };
        if self.device != Some(device) || gap {
            self.clear();
        }
        self.device = Some(device);
        if horizontal.is_finite() && vertical.is_finite() && (horizontal != 0.0 || vertical != 0.0)
        {
            self.last = Some(now);
        } else {
            if stop {
                self.clear();
            }
            return None;
        }

        let (trigger, perpendicular_gate) = match device {
            AxisDevice::Wheel => (1.0, 0.15),
            AxisDevice::Finger | AxisDevice::Smooth => (34.0, 7.0),
        };
        self.vertical += vertical.abs();
        // A deliberate vertical/diagonal gesture must never become a pager just
        // because its late samples have only the horizontal tail left.
        if vertical.abs() > perpendicular_gate && horizontal.abs() < vertical.abs() * DOMINANCE {
            self.amount = 0.0;
            if device != AxisDevice::Wheel {
                self.latched = true;
            }
        } else if horizontal != 0.0 && !self.latched {
            if self.amount != 0.0 && horizontal.signum() != self.amount.signum() {
                self.amount = 0.0;
                self.vertical = vertical.abs();
            }
            self.amount += horizontal;
        }

        if device != AxisDevice::Wheel
            && self.vertical >= perpendicular_gate
            && self.amount.abs() < self.vertical * DOMINANCE
        {
            self.latched = true;
        }

        let result = if !self.latched
            && self.amount.abs() >= trigger
            && self.amount.abs() >= self.vertical * DOMINANCE
        {
            let step = Step::from_delta(self.amount);
            self.latched = device != AxisDevice::Wheel;
            self.amount = 0.0;
            self.vertical = 0.0;
            Some(step)
        } else {
            // A wheel frame is not a continuous diagonal gesture.
            if device == AxisDevice::Wheel {
                self.vertical = 0.0;
            }
            None
        };
        if stop {
            self.clear();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn all() -> Available {
        Available {
            lyrics: true,
            player: true,
        }
    }

    #[test]
    fn cycles_and_skips_missing_pages_in_both_directions() {
        assert_eq!(Page::Modules.step(Step::Next, all()), Page::Lyrics);
        assert_eq!(Page::Lyrics.step(Step::Next, all()), Page::Player);
        assert_eq!(Page::Modules.step(Step::Previous, all()), Page::Player);
        for direction in [Step::Next, Step::Previous] {
            assert_eq!(
                Page::Modules.step(direction, Available::default()),
                Page::Modules
            );
            assert_eq!(
                Page::Modules.step(
                    direction,
                    Available {
                        lyrics: false,
                        player: true
                    }
                ),
                Page::Player
            );
            assert_eq!(
                Page::Modules.step(
                    direction,
                    Available {
                        lyrics: true,
                        player: false
                    }
                ),
                Page::Lyrics
            );
        }
    }

    #[test]
    fn unavailable_render_falls_back_without_replacing_selected_page() {
        let selected = Page::Lyrics;
        let empty = Available {
            lyrics: false,
            player: true,
        };
        assert_eq!(selected.visible(empty), Page::Modules);
        assert_eq!(selected.visible(all()), Page::Lyrics);
        assert_eq!(selected.step(Step::Next, empty), Page::Player);
    }

    #[test]
    fn finger_needs_threshold_and_switches_once_until_stop() {
        let mut a = AxisGate::default();
        let t = Instant::now();
        for delta in [13.0, 12.0] {
            assert_eq!(a.handle(t, AxisDevice::Finger, delta, 1.0, false), None);
        }
        assert_eq!(
            a.handle(t, AxisDevice::Finger, 10.0, 1.0, false),
            Some(Step::Next)
        );
        assert_eq!(a.handle(t, AxisDevice::Finger, 100.0, 0.0, false), None);
        assert_eq!(a.handle(t, AxisDevice::Finger, 0.0, 0.0, true), None);
        assert_eq!(
            a.handle(t, AxisDevice::Finger, -50.0, 0.0, false),
            Some(Step::Previous)
        );
    }

    #[test]
    fn vertical_and_diagonal_are_not_hijacked() {
        let mut a = AxisGate::default();
        let t = Instant::now();
        for _ in 0..8 {
            assert_eq!(a.handle(t, AxisDevice::Finger, 7.0, 10.0, false), None);
        }
        assert_eq!(a.handle(t, AxisDevice::Finger, 70.0, 0.0, true), None);
        assert_eq!(a.handle(t, AxisDevice::Wheel, 1.0, 1.0, false), None);
    }

    #[test]
    fn wheel_accumulates_high_resolution_and_does_not_double_count() {
        let mut a = AxisGate::default();
        let t = Instant::now();
        for _ in 0..3 {
            assert_eq!(a.handle(t, AxisDevice::Wheel, -0.25, 0.0, false), None);
        }
        assert_eq!(
            a.handle(t, AxisDevice::Wheel, -0.25, 0.0, false),
            Some(Step::Previous)
        );
        assert_eq!(
            a.handle(t, AxisDevice::Wheel, 1.0, 0.0, false),
            Some(Step::Next)
        );
    }

    #[test]
    fn optional_source_preserves_finger_threshold_and_latch() {
        let mut a = AxisGate::default();
        let t = Instant::now();
        assert_eq!(a.handle(t, AxisDevice::Finger, 18.0, 0.0, false), None);
        assert_eq!(
            a.handle(t, AxisDevice::Smooth, 18.0, 0.0, false),
            Some(Step::Next)
        );
        assert_eq!(a.handle(t, AxisDevice::Smooth, 52.0, 0.0, false), None);
        assert_eq!(a.handle(t, AxisDevice::Smooth, 0.0, 0.0, true), None);
        assert_eq!(
            a.handle(t, AxisDevice::Smooth, 52.0, 0.0, false),
            Some(Step::Next)
        );
    }

    #[test]
    fn resets_on_source_change_inactivity_and_leaving_scope() {
        let mut a = AxisGate::default();
        let t = Instant::now();
        assert_eq!(a.handle(t, AxisDevice::Finger, 29.0, 0.0, false), None);
        assert_eq!(a.handle(t, AxisDevice::Wheel, 0.2, 0.0, false), None);
        assert_eq!(a.handle(t, AxisDevice::Finger, 30.0, 0.0, false), None);
        let t = t + Duration::from_secs(1);
        assert_eq!(a.handle(t, AxisDevice::Finger, 6.0, 0.0, false), None);
        a.clear();
        assert_eq!(a.handle(t, AxisDevice::Finger, 29.0, 0.0, false), None);
    }
}
