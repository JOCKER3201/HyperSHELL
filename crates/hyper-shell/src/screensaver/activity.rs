// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/activity.rs (and DESIGN.md, "Activity state machine")
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the same table, inputs, actions and tests. `StartFullscreenPolling` and `StopFullscreenPolling` keep their
// names; the caller follows `FullscreenOutputs` while polling instead of asking Hyprland every 5 s.
//
// Owner: p5-screensaver.

/// Something that happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::enum_variant_names,
    reason = "mpvbackground's names (`SurfaceInput`)"
)]
pub enum Input {
    /// The idle timer fired; `fullscreen`: a fullscreen window is on a covered output now (false when the check is off).
    Idled { fullscreen: bool },
    /// Keyboard or pointer input after `Idled`, or the dismiss watch's `resumed`.
    Resumed,
    /// Gamepad activity.
    Gamepad,
    /// The fullscreen state while gated changed.
    Fullscreen(bool),
    /// Key, button, scroll or real pointer motion on a screensaver window.
    SurfaceInput,
    /// `run` / `preview` / org.freedesktop.ScreenSaver `SetActive(true)`.
    Activate,
    /// `kill`, the idle policy's hide, `SetActive(false)`.
    Deactivate,
    /// `toggle`; `just_dismissed`: an input dismissal less than 1.5 s ago absorbs this toggle.
    Toggle { just_dismissed: bool },
    /// The settings changed (the timeout, the outputs, the video, HDR).
    Reload,
}

/// What the caller does, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Show,
    Hide,
    /// Drop the idle timer and make it again, so that the whole timeout counts from now.
    RearmIdle,
    StartFullscreenPolling,
    StopFullscreenPolling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Waiting,
    Gated,
    Shown { forced: bool },
}

/// mpvbackground's activity state machine.
#[derive(Clone, Debug)]
pub struct Activity {
    state: State,
    wait_for_fullscreen: bool,
    manual_control: bool,
}

impl Activity {
    pub fn new(wait_for_fullscreen: bool) -> Activity {
        Activity {
            state: State::Waiting,
            wait_for_fullscreen,
            manual_control: false,
        }
    }

    pub fn set_wait_for_fullscreen(&mut self, on: bool) {
        self.wait_for_fullscreen = on;
    }

    pub fn set_manual_control(&mut self, on: bool) {
        self.manual_control = on;
    }

    /// mpvbackground's table (docs/SHELL-P5.md, "The screensaver", restates it).
    pub fn handle(&mut self, input: Input) -> Vec<Action> {
        use Action::{Hide, RearmIdle, Show, StartFullscreenPolling, StopFullscreenPolling};
        match (self.state, input) {
            // Waiting.
            (State::Waiting, Input::Idled { fullscreen }) => {
                if fullscreen && self.wait_for_fullscreen {
                    self.state = State::Gated;
                    vec![StartFullscreenPolling]
                } else {
                    self.state = State::Shown { forced: false };
                    vec![Show]
                }
            }
            (State::Waiting, Input::Gamepad | Input::Reload) => vec![RearmIdle],
            (
                State::Waiting,
                Input::Activate
                | Input::Toggle {
                    just_dismissed: false,
                },
            ) => {
                self.state = State::Shown { forced: true };
                vec![Show]
            }
            (State::Waiting, _) => vec![],

            // Gated.
            (State::Gated, Input::Fullscreen(false) | Input::Reload) => {
                self.state = State::Waiting;
                vec![StopFullscreenPolling, RearmIdle]
            }
            (State::Gated, Input::Resumed) => {
                self.state = State::Waiting;
                vec![StopFullscreenPolling]
            }
            (
                State::Gated,
                Input::Activate
                | Input::Toggle {
                    just_dismissed: false,
                },
            ) => {
                self.state = State::Shown { forced: true };
                vec![StopFullscreenPolling, Show]
            }
            (State::Gated, _) => vec![],

            // Shown.
            (State::Shown { .. }, Input::Resumed | Input::Gamepad | Input::SurfaceInput)
                if self.manual_control =>
            {
                vec![]
            }
            (
                State::Shown { .. },
                Input::Resumed
                | Input::Gamepad
                | Input::SurfaceInput
                | Input::Deactivate
                | Input::Toggle { .. },
            ) => {
                self.state = State::Waiting;
                vec![Hide, RearmIdle]
            }
            (State::Shown { .. }, Input::Reload) => vec![Hide, Show, RearmIdle],
            (State::Shown { .. }, _) => vec![],
        }
    }

    /// `waiting`, `gated`, `shown`.
    pub fn state_name(&self) -> &'static str {
        match self.state {
            State::Waiting => "waiting",
            State::Gated => "gated",
            State::Shown { .. } => "shown",
        }
    }

    pub fn is_shown(&self) -> bool {
        matches!(self.state, State::Shown { .. })
    }

    /// Shown through `Activate` or `Toggle`.
    pub fn is_forced(&self) -> bool {
        matches!(self.state, State::Shown { forced: true })
    }
}

#[cfg(test)]
mod tests {
    // mpvbackground's activity tests (crates/daemon/src/activity.rs), one per row of the table.
    use super::Action::{Hide, RearmIdle, Show, StartFullscreenPolling, StopFullscreenPolling};
    use super::*;

    const ALL_INPUTS: [Input; 11] = [
        Input::Idled { fullscreen: false },
        Input::Idled { fullscreen: true },
        Input::Resumed,
        Input::Gamepad,
        Input::Fullscreen(true),
        Input::Fullscreen(false),
        Input::SurfaceInput,
        Input::Activate,
        Input::Deactivate,
        Input::Toggle {
            just_dismissed: false,
        },
        Input::Toggle {
            just_dismissed: true,
        },
    ];

    fn waiting(wait: bool) -> Activity {
        Activity::new(wait)
    }

    fn gated() -> Activity {
        let mut activity = Activity::new(true);
        assert_eq!(
            activity.handle(Input::Idled { fullscreen: true }),
            vec![StartFullscreenPolling]
        );
        assert_eq!(activity.state_name(), "gated");
        activity
    }

    fn shown() -> Activity {
        let mut activity = Activity::new(true);
        assert_eq!(
            activity.handle(Input::Idled { fullscreen: false }),
            vec![Show]
        );
        assert_eq!(activity.state_name(), "shown");
        assert!(!activity.is_forced());
        activity
    }

    fn shown_forced() -> Activity {
        let mut activity = Activity::new(true);
        assert_eq!(activity.handle(Input::Activate), vec![Show]);
        assert!(activity.is_forced());
        activity
    }

    #[track_caller]
    fn expect(activity: &mut Activity, input: Input, actions: &[Action], state: &str) {
        assert_eq!(activity.handle(input), actions, "actions for {input:?}");
        assert_eq!(activity.state_name(), state, "state after {input:?}");
    }

    #[test]
    fn waiting_idled_without_fullscreen_shows() {
        let mut activity = waiting(true);
        expect(
            &mut activity,
            Input::Idled { fullscreen: false },
            &[Show],
            "shown",
        );
        assert!(activity.is_shown());
        assert!(!activity.is_forced());
    }

    #[test]
    fn waiting_idled_fullscreen_with_wait_gates() {
        let mut activity = waiting(true);
        expect(
            &mut activity,
            Input::Idled { fullscreen: true },
            &[StartFullscreenPolling],
            "gated",
        );
        assert!(!activity.is_shown());
    }

    #[test]
    fn waiting_idled_fullscreen_without_wait_shows() {
        let mut activity = waiting(false);
        expect(
            &mut activity,
            Input::Idled { fullscreen: true },
            &[Show],
            "shown",
        );
        assert!(!activity.is_forced());
    }

    #[test]
    fn waiting_gamepad_rearms_idle() {
        let mut activity = waiting(true);
        expect(&mut activity, Input::Gamepad, &[RearmIdle], "waiting");
    }

    #[test]
    fn waiting_ignores_the_rest() {
        for input in [
            Input::Resumed,
            Input::Fullscreen(true),
            Input::Fullscreen(false),
            Input::SurfaceInput,
            Input::Deactivate,
            Input::Toggle {
                just_dismissed: true,
            },
        ] {
            let mut activity = waiting(true);
            expect(&mut activity, input, &[], "waiting");
        }
    }

    #[test]
    fn waiting_activate_shows_forced() {
        let mut activity = waiting(true);
        expect(&mut activity, Input::Activate, &[Show], "shown");
        assert!(activity.is_forced());
    }

    #[test]
    fn waiting_reload_rearms_idle() {
        let mut activity = waiting(true);
        expect(&mut activity, Input::Reload, &[RearmIdle], "waiting");
    }

    #[test]
    fn gated_fullscreen_true_stays() {
        let mut activity = gated();
        expect(&mut activity, Input::Fullscreen(true), &[], "gated");
    }

    #[test]
    fn gated_fullscreen_false_rearms_and_waits() {
        let mut activity = gated();
        expect(
            &mut activity,
            Input::Fullscreen(false),
            &[StopFullscreenPolling, RearmIdle],
            "waiting",
        );
    }

    #[test]
    fn gated_resumed_stops_polling() {
        let mut activity = gated();
        expect(
            &mut activity,
            Input::Resumed,
            &[StopFullscreenPolling],
            "waiting",
        );
    }

    #[test]
    fn gated_ignores_gamepad_surface_input_deactivate_and_idled() {
        for input in [
            Input::Gamepad,
            Input::SurfaceInput,
            Input::Deactivate,
            Input::Idled { fullscreen: true },
            Input::Idled { fullscreen: false },
            Input::Toggle {
                just_dismissed: true,
            },
        ] {
            let mut activity = gated();
            expect(&mut activity, input, &[], "gated");
        }
    }

    #[test]
    fn gated_activate_stops_polling_and_shows_forced() {
        let mut activity = gated();
        expect(
            &mut activity,
            Input::Activate,
            &[StopFullscreenPolling, Show],
            "shown",
        );
        assert!(activity.is_forced());
    }

    #[test]
    fn gated_reload_stops_polling_and_rearms() {
        let mut activity = gated();
        expect(
            &mut activity,
            Input::Reload,
            &[StopFullscreenPolling, RearmIdle],
            "waiting",
        );
    }

    #[test]
    fn shown_dismissals_hide_and_rearm_idle() {
        for input in [
            Input::Resumed,
            Input::Gamepad,
            Input::SurfaceInput,
            Input::Deactivate,
        ] {
            let mut activity = shown();
            expect(&mut activity, input, &[Hide, RearmIdle], "waiting");
            assert!(!activity.is_shown());
            assert!(!activity.is_forced());

            let mut activity = shown_forced();
            expect(&mut activity, input, &[Hide, RearmIdle], "waiting");
            assert!(
                !activity.is_forced(),
                "forced is cleared on Hide ({input:?})"
            );
        }
    }

    #[test]
    fn shown_ignores_idled_and_fullscreen() {
        for input in [
            Input::Idled { fullscreen: false },
            Input::Idled { fullscreen: true },
            Input::Fullscreen(true),
            Input::Fullscreen(false),
        ] {
            let mut activity = shown();
            expect(&mut activity, input, &[], "shown");
            let mut activity = shown_forced();
            expect(&mut activity, input, &[], "shown");
            assert!(activity.is_forced());
        }
    }

    #[test]
    fn shown_activate_is_a_noop_and_keeps_forced_flag() {
        let mut activity = shown();
        expect(&mut activity, Input::Activate, &[], "shown");
        assert!(
            !activity.is_forced(),
            "activate while shown does not force an idle-shown screensaver"
        );
        let mut activity = shown_forced();
        expect(&mut activity, Input::Activate, &[], "shown");
        assert!(activity.is_forced());
    }

    #[test]
    fn shown_reload_restarts_playback_and_keeps_forced() {
        let mut activity = shown();
        expect(
            &mut activity,
            Input::Reload,
            &[Hide, Show, RearmIdle],
            "shown",
        );
        assert!(!activity.is_forced());
        let mut activity = shown_forced();
        expect(
            &mut activity,
            Input::Reload,
            &[Hide, Show, RearmIdle],
            "shown",
        );
        assert!(activity.is_forced());
    }

    #[test]
    fn every_dismissal_rearms_idle() {
        // A dismissal by gamepad or `deactivate` produces no `resumed`, so the old watch would still be idle.
        for input in [
            Input::Gamepad,
            Input::Deactivate,
            Input::SurfaceInput,
            Input::Resumed,
        ] {
            let mut activity = shown();
            assert!(activity.handle(input).contains(&RearmIdle), "{input:?}");
        }
    }

    #[test]
    fn forced_flag_is_cleared_and_not_leaked_into_the_next_show() {
        let mut activity = shown_forced();
        activity.handle(Input::Deactivate);
        assert_eq!(
            activity.handle(Input::Idled { fullscreen: false }),
            vec![Show]
        );
        assert!(!activity.is_forced());
    }

    #[test]
    fn set_wait_for_fullscreen_applies_from_the_next_input() {
        let mut activity = waiting(true);
        activity.set_wait_for_fullscreen(false);
        expect(
            &mut activity,
            Input::Idled { fullscreen: true },
            &[Show],
            "shown",
        );

        let mut activity = waiting(false);
        activity.set_wait_for_fullscreen(true);
        expect(
            &mut activity,
            Input::Idled { fullscreen: true },
            &[StartFullscreenPolling],
            "gated",
        );
    }

    #[test]
    fn no_input_sequence_leaves_inconsistent_flags() {
        // Every input sequence of four: `forced` implies shown, and the polling actions are balanced.
        fn walk(activity: &Activity, depth: usize, polling: bool, history: &mut Vec<Input>) {
            if depth == 0 {
                return;
            }
            for input in ALL_INPUTS.into_iter().chain([Input::Reload]) {
                let mut next = activity.clone();
                let actions = next.handle(input);
                history.push(input);
                let mut now_polling = polling;
                for action in &actions {
                    match action {
                        StartFullscreenPolling => {
                            assert!(!now_polling, "double start: {history:?}");
                            now_polling = true;
                        }
                        StopFullscreenPolling => {
                            assert!(now_polling, "stop without start: {history:?}");
                            now_polling = false;
                        }
                        _ => {}
                    }
                }
                assert_eq!(
                    now_polling,
                    next.state_name() == "gated",
                    "polling matches state: {history:?}"
                );
                assert!(!next.is_forced() || next.is_shown(), "{history:?}");
                walk(&next, depth - 1, now_polling, history);
                history.pop();
            }
        }
        walk(&Activity::new(true), 4, false, &mut Vec::new());
        let mut manual = Activity::new(true);
        manual.set_manual_control(true);
        walk(&manual, 4, false, &mut Vec::new());
    }

    #[test]
    fn waiting_toggle_shows_forced_unless_just_dismissed() {
        let mut activity = waiting(true);
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: false,
            },
            &[Show],
            "shown",
        );
        assert!(activity.is_forced());
        let mut activity = waiting(true);
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: true,
            },
            &[],
            "waiting",
        );
    }

    #[test]
    fn gated_toggle_stops_polling_and_shows_unless_just_dismissed() {
        let mut activity = gated();
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: false,
            },
            &[StopFullscreenPolling, Show],
            "shown",
        );
        assert!(activity.is_forced());
        let mut activity = gated();
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: true,
            },
            &[],
            "gated",
        );
    }

    #[test]
    fn shown_toggle_hides_in_both_modes() {
        for manual in [false, true] {
            for just_dismissed in [false, true] {
                for mut activity in [shown(), shown_forced()] {
                    activity.set_manual_control(manual);
                    expect(
                        &mut activity,
                        Input::Toggle { just_dismissed },
                        &[Hide, RearmIdle],
                        "waiting",
                    );
                    assert!(!activity.is_forced());
                }
            }
        }
    }

    #[test]
    fn manual_control_ignores_input_while_shown() {
        for input in [Input::Resumed, Input::Gamepad, Input::SurfaceInput] {
            for mut activity in [shown(), shown_forced()] {
                activity.set_manual_control(true);
                expect(&mut activity, input, &[], "shown");
            }
        }
    }

    #[test]
    fn manual_control_still_hides_on_deactivate() {
        let mut activity = shown();
        activity.set_manual_control(true);
        expect(
            &mut activity,
            Input::Deactivate,
            &[Hide, RearmIdle],
            "waiting",
        );
    }

    #[test]
    fn manual_control_does_not_change_how_it_starts() {
        let mut activity = waiting(true);
        activity.set_manual_control(true);
        expect(
            &mut activity,
            Input::Idled { fullscreen: false },
            &[Show],
            "shown",
        );
        let mut activity = waiting(true);
        activity.set_manual_control(true);
        expect(&mut activity, Input::Gamepad, &[RearmIdle], "waiting");
        let mut activity = waiting(true);
        activity.set_manual_control(true);
        expect(
            &mut activity,
            Input::Idled { fullscreen: true },
            &[StartFullscreenPolling],
            "gated",
        );
    }

    #[test]
    fn manual_control_toggle_shows_from_waiting_and_gated() {
        let mut activity = waiting(true);
        activity.set_manual_control(true);
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: false,
            },
            &[Show],
            "shown",
        );
        assert!(activity.is_forced());
        // Input does not hide it any more; the second toggle does.
        for input in [Input::Resumed, Input::Gamepad, Input::SurfaceInput] {
            expect(&mut activity, input, &[], "shown");
        }
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: false,
            },
            &[Hide, RearmIdle],
            "waiting",
        );

        let mut activity = gated();
        activity.set_manual_control(true);
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: false,
            },
            &[StopFullscreenPolling, Show],
            "shown",
        );
        assert!(activity.is_forced());
    }

    #[test]
    fn automatic_super_o_while_shown_stays_hidden() {
        // SUPER (resumed) hides first, then the toggle request arrives flagged.
        let mut activity = shown();
        expect(&mut activity, Input::Resumed, &[Hide, RearmIdle], "waiting");
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: true,
            },
            &[],
            "waiting",
        );
        // Without a dismissal before it (SUPER inside the grace period) the toggle hides.
        let mut activity = shown();
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: false,
            },
            &[Hide, RearmIdle],
            "waiting",
        );
        expect(
            &mut activity,
            Input::Toggle {
                just_dismissed: false,
            },
            &[Show],
            "shown",
        );
    }

    #[test]
    fn manual_control_can_be_switched_off_while_shown() {
        let mut activity = shown();
        activity.set_manual_control(true);
        expect(&mut activity, Input::SurfaceInput, &[], "shown");
        activity.set_manual_control(false);
        expect(
            &mut activity,
            Input::SurfaceInput,
            &[Hide, RearmIdle],
            "waiting",
        );
    }
}
