// Автоповтор зажатой клавиши. Свой, а не из smithay-client-toolkit: тот убирает таймер, когда
// удаляются данные клавиатуры, а удаляются они посреди чтения событий Wayland — список источников
// calloop в это время занят. Клавиатура пропадает при каждом уходе в сон, и шелл, в котором до этого
// что-нибудь набирали, падал под замком: чёрный экран и один курсор.

use crate::app::{App, SKind};
use calloop::timer::{TimeoutAction, Timer};
use calloop::RegistrationToken;
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, RepeatInfo};
use std::time::Duration;

#[derive(Default)]
pub struct Repeat {
    /// пауза до первого повтора и между ними; None — повтор выключен в композиторе
    pace: Option<(Duration, Duration)>,
    /// таймер и код клавиши, которую держат
    held: Option<(RegistrationToken, u32)>,
}

fn pace(info: RepeatInfo) -> Option<(Duration, Duration)> {
    match info {
        RepeatInfo::Repeat { delay, rate } => Some((Duration::from_millis(u64::from(delay)), Duration::from_micros(1_000_000 / u64::from(rate.get())))),
        RepeatInfo::Disable => None,
    }
}

/// Shift, Caps Lock и прочие сами по себе не повторяются
fn repeats(k: Keysym) -> bool {
    !k.is_modifier_key()
}

impl App {
    pub(crate) fn key_repeat_info(&mut self, info: RepeatInfo) {
        self.key_repeat.pace = pace(info);
        if self.key_repeat.pace.is_none() {
            self.key_repeat_stop();
        }
    }

    /// клавишу нажали: держат — будет повторяться
    pub(crate) fn key_repeat_start(&mut self, e: &KeyEvent) {
        let Some((delay, gap)) = self.key_repeat.pace.filter(|_| repeats(e.keysym)) else { return };
        self.key_repeat_stop();
        // нажатие само закрыло окно — повторять некуда
        if !self.keys_go_somewhere() {
            return;
        }
        let e = e.clone();
        let code = e.raw_code;
        let t = self.handle.insert_source(Timer::from_duration(delay), move |_, _, app: &mut App| {
            let mine = |app: &App| app.key_repeat.held.as_ref().is_some_and(|h| h.1 == code);
            if !mine(app) || !app.keys_go_somewhere() {
                if mine(app) {
                    app.key_repeat.held = None;
                }
                return TimeoutAction::Drop;
            }
            app.key_again(&e);
            // повтор мог закрыть окно, и таймер уже убран
            if mine(app) { TimeoutAction::ToDuration(gap) } else { TimeoutAction::Drop }
        });
        self.key_repeat.held = t.ok().map(|t| (t, code));
    }

    /// повтор: свой или присланный композитором
    pub(crate) fn key_again(&mut self, e: &KeyEvent) {
        // пробел на оверлее скриншота — переключатель лупы: зажатый не должен щёлкать им туда-сюда
        if e.keysym == Keysym::space && self.kb_surf.and_then(|s| self.surf_kind(s)) == Some(SKind::Snap) {
            return;
        }
        self.on_key(e);
    }

    /// отпустили эту клавишу
    pub(crate) fn key_repeat_release(&mut self, code: u32) {
        if self.key_repeat.held.as_ref().is_some_and(|h| h.1 == code) {
            self.key_repeat_stop();
        }
    }

    pub(crate) fn key_repeat_stop(&mut self) {
        if let Some((t, _)) = self.key_repeat.held.take() {
            self.handle.remove(t);
        }
    }

    /// Поверхность с клавиатурой ещё есть. Закрытая в фокусе leave не присылает
    fn keys_go_somewhere(&self) -> bool {
        self.kb_surf.is_some_and(|id| id >= crate::app::LOCK_BASE || self.surfs.contains_key(&id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU32;

    #[test]
    fn pace_follows_the_compositor() {
        let info = RepeatInfo::Repeat { rate: NonZeroU32::new(25).unwrap(), delay: 600 };
        assert_eq!(pace(info), Some((Duration::from_millis(600), Duration::from_millis(40))));
        assert_eq!(pace(RepeatInfo::Disable), None);
    }

    #[test]
    fn letters_and_arrows_repeat_but_modifiers_do_not() {
        for k in [Keysym::a, Keysym::BackSpace, Keysym::Left, Keysym::Return, Keysym::XF86_AudioRaiseVolume] {
            assert!(repeats(k), "{k:?}");
        }
        for k in [Keysym::Shift_L, Keysym::Control_R, Keysym::Alt_L, Keysym::Super_L, Keysym::Caps_Lock] {
            assert!(!repeats(k), "{k:?}");
        }
    }
}
