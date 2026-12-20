//! External Flow actions are fail-closed in v1. A graph may contain these
//! descriptors but neither a file nor a simulated plan can authorize execution.
//! There is intentionally no process or plugin dispatch endpoint in this module.
//!
//! Prerequisites for a future shell endpoint:
//! - A dedicated local review shows the exact entire literal without clipping,
//!   substitution or invisible controls; an explicit second click confirms it.
//! - An in-memory grant binds rule ID, node ID, committed revision and literal
//!   bytes. It never travels in scenario data and expires on edit, delete,
//!   disable, restart or consumption. Check the current descriptor again before
//!   dispatch, on a live activation only; never use trigger/window parameters.
//! - Dispatch only one job from a separate bounded worker, no queue, no ambient
//!   IPC credentials, no additional privilege. Cancel and kill/reap its process
//!   group on timeout, rule teardown and exit. Arbitrary user code is not an
//!   OS sandbox. The full runtime review and cleanup must exist before unblocking.
//! - A plugin needs a separately declared typed action and an existing trusted
//!   grant for that exact action. A plugin ID or a synthetic click isn't such a
//!   grant; neither should start or talk to a plugin on behalf of a scenario.

use crate::flow::Action;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Blocked {
    ShellNeedsLocalReview,
    PluginMissingGrantedEndpoint,
}

impl Blocked {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::ShellNeedsLocalReview => crate::i18n::select(
                "Команды не выполняются: в этой версии нет локального подтверждения полной команды.",
                "Shell commands are blocked: this version has no local review of the full command.",
            ),
            Self::PluginMissingGrantedEndpoint => crate::i18n::select(
                "Действия плагинов не выполняются: нет отдельного разрешённого действия Flow.",
                "Plugin actions are blocked: no separately authorized Flow action is available.",
            ),
        }
    }
}

/// A missing block here does not grant anything. Native actions must still go
/// through their own policy. Keep the match exhaustive when adding graph actions.
pub(crate) fn blocked_reason(action: &Action) -> Option<Blocked> {
    use Action::*;
    match action {
        Shell(_) => Some(Blocked::ShellNeedsLocalReview),
        Plugin(_) => Some(Blocked::PluginMissingGrantedEndpoint),
        HideBar | HideDock | Quiet | PauseWallpaper | HidePhotos | DisableAnimations
        | PowerSaver | Performance | Brightness(_) | Volume(_) | StartSpotify | ShowVinyl
        | NightLight | KeyboardLight | NightWallpaper(_) | Theme(_) | HidePrivateWindows => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_never_convey_an_external_grant() {
        for literal in ["", "printf fixture", "echo a\t", "echo a\u{202e}b"] {
            let shell = Action::Shell(literal.into());
            assert_eq!(blocked_reason(&shell), Some(Blocked::ShellNeedsLocalReview));
            let popup = blocked_reason(&shell).unwrap().message();
            assert!(!popup.contains("printf fixture"));
        }
        let plugin = Action::Plugin("trusted-looking: action".into());
        assert_eq!(
            blocked_reason(&plugin),
            Some(Blocked::PluginMissingGrantedEndpoint)
        );
        assert!(!blocked_reason(&plugin)
            .unwrap()
            .message()
            .contains("trusted-looking"));
        assert_eq!(blocked_reason(&Action::Quiet), None);
    }

    /// Standalone contract for the proposed next UI/runtime slice, not a way
    /// into a production executor. We deliberately test only with a counter.
    #[derive(Debug, Clone, Copy, Eq, PartialEq)]
    struct Identity<'a> {
        rule: u32,
        node: u32,
        revision: u64,
        literal: &'a str,
    }

    impl Identity<'_> {
        fn safe_for_line_review(self) -> bool {
            self.rule > 0
                && self.node > 0
                && self.revision > 0
                && self.literal.len() <= 320
                && !self.literal.trim().is_empty()
                && self.literal.bytes().all(|b| (0x20..=0x7e).contains(&b))
        }
    }

    #[derive(Default)]
    struct FakeRunner<'a> {
        grant: Option<(Identity<'a>, u64)>,
        launches: usize,
    }

    impl<'a> FakeRunner<'a> {
        fn confirm(
            &mut self,
            reviewed: Identity<'a>,
            displayed: &str,
            current: Identity<'a>,
            now: u64,
        ) {
            if reviewed.safe_for_line_review()
                && reviewed == current
                && displayed == reviewed.literal
            {
                self.grant = now.checked_add(900).map(|expires| (reviewed, expires));
            }
        }

        fn dispatch(&mut self, current: Identity<'a>, live: bool, now: u64) {
            if !live {
                return;
            }
            if self
                .grant
                .take()
                .is_some_and(|(reviewed, expires)| now < expires && reviewed == current)
            {
                self.launches += 1;
            }
        }
    }

    #[test]
    fn future_review_contract_uses_exact_text_and_committed_revision() {
        let entry = Identity {
            rule: 4,
            node: 5,
            revision: 23,
            literal: "printf fixture",
        };
        let re_saved = Identity {
            revision: 24,
            ..entry
        };
        let other_node = Identity { node: 7, ..entry };
        let other_rule = Identity { rule: 6, ..entry };
        let changed_literal = Identity {
            literal: "printf  fixture",
            ..entry
        };
        for wrong in [re_saved, other_node, other_rule, changed_literal] {
            let mut runner = FakeRunner::default();
            runner.confirm(entry, entry.literal, wrong, 0);
            runner.dispatch(wrong, true, 1);
            assert_eq!(runner.launches, 0);
            runner.confirm(entry, entry.literal, entry, 2);
            runner.dispatch(wrong, true, 3);
            runner.dispatch(entry, true, 4);
            assert_eq!(runner.launches, 0);
        }
        let mut runner = FakeRunner::default();
        for incomplete in ["printf...", "printf", "printf fixture "] {
            runner.confirm(entry, incomplete, entry, 10);
            runner.dispatch(entry, true, 11);
        }
        assert_eq!(runner.launches, 0);
        runner.confirm(entry, entry.literal, entry, 15);
        runner.dispatch(entry, false, 16);
        assert_eq!(runner.launches, 0);
        runner.dispatch(entry, true, 17);
        runner.dispatch(entry, true, 18);
        assert_eq!(runner.launches, 1);
        runner.confirm(entry, entry.literal, entry, 20);
        runner.dispatch(entry, true, 920);
        assert_eq!(runner.launches, 1);
        for unsafe_literal in [
            "   ",
            "printf\nfixture",
            "printf\tfixture",
            "A\u{202e}B",
            "A\u{200b}B",
        ] {
            assert!(!Identity {
                literal: unsafe_literal,
                ..entry
            }
            .safe_for_line_review());
        }
    }
}
