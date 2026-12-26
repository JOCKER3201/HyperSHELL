// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/app.rs (INPUT_GRACE, POINTER_SLOP, TOGGLE_AFTER_DISMISSAL, SCREENSAVER_OFF, motion_dismisses,
//   may_be_the_toggle_keybind, toggle_just_dismissed, refusal_while_off, key_press_dismisses)
//   crates/daemon/src/idle.rs (DISMISS_WATCH_MS, watch)
//   crates/common/src/ipc.rs (Request)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the requests are the IPC functions of the target `screensaver` (`run`, `kill`, `toggle`, `reload`, `status`,
// and `preview` for the settings app) instead of lines on mpvbackground's socket.
//
// Owner: p5-screensaver.

use std::time::{Duration, Instant};

use hypertk::input::Keysym;

use super::activity::Input;

/// Surface input in the first 500 ms after showing is ignored (stray key releases of the keybind that triggered it).
pub const INPUT_GRACE: Duration = Duration::from_millis(500);
/// Pointer motion dismisses beyond this distance from where the pointer entered, logical px.
pub const POINTER_SLOP: f64 = 16.0;
/// A toggle this soon after an input dismissal stays hidden.
pub const TOGGLE_AFTER_DISMISSAL: Duration = Duration::from_millis(1500);
/// While shown, input anywhere dismisses once the seat was quiet this long (the dismiss watch).
pub const DISMISS_WATCH: Duration = Duration::from_millis(1000);
/// The answer to `run`, `toggle` and `preview` while the screensaver is off.
pub const SCREENSAVER_OFF: &str = "error: the screensaver is turned off in the settings";

/// A request of the IPC target `screensaver`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// `run()`, `preview()`: show it now, ignoring every gate.
    Activate,
    /// `kill()`: hide it if shown.
    Deactivate,
    /// `toggle()`: hide it if shown, show it otherwise.
    Toggle,
    /// `reload()`: read the settings again and probe the videos again.
    Reload,
    /// `status()`: the state as JSON.
    Status,
}

impl Request {
    /// Every request (mpvbackground's `Request::ALL`).
    #[cfg(test)]
    pub const ALL: [Request; 5] = [
        Request::Activate,
        Request::Deactivate,
        Request::Toggle,
        Request::Reload,
        Request::Status,
    ];

    /// mpvbackground's name of the request, for the log (`activate`, `deactivate`, `toggle`, `reload`, `status`).
    pub fn as_str(self) -> &'static str {
        match self {
            Request::Activate => "activate",
            Request::Deactivate => "deactivate",
            Request::Toggle => "toggle",
            Request::Reload => "reload",
            Request::Status => "status",
        }
    }

    /// The request of an IPC function name (`run`, `preview`, `kill`, `toggle`, `reload`, `status`).
    pub fn from_function(name: &str) -> Option<Request> {
        match name {
            "run" | "preview" => Some(Request::Activate),
            "kill" => Some(Request::Deactivate),
            "toggle" => Some(Request::Toggle),
            "reload" => Some(Request::Reload),
            "status" => Some(Request::Status),
            _ => None,
        }
    }
}

/// The idle watch the screensaver needs now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchSpec {
    pub timeout: Duration,
    pub honor_inhibitors: bool,
}

/// mpvbackground's `idle::watch`: the dismiss watch while shown (1 s; input only when the source has it), the timeout
/// otherwise (honouring inhibitors), none when the timeout is 0 and nothing is shown.
pub fn watch(shown: bool, timeout_secs: u32, input_only_supported: bool) -> Option<WatchSpec> {
    if shown {
        return Some(WatchSpec {
            timeout: DISMISS_WATCH,
            honor_inhibitors: !input_only_supported,
        });
    }
    if timeout_secs == 0 {
        return None;
    }
    // Inhibitors are obeyed here on purpose (a video player keeps the screensaver away). ext-idle-notify counts in
    // u32 milliseconds: mpvbackground saturates there.
    Some(WatchSpec {
        timeout: Duration::from_millis(u64::from(timeout_secs.saturating_mul(1000))),
        honor_inhibitors: true,
    })
}

/// Pointer motion on a screensaver window since it entered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerOrigin {
    pub origin: (f64, f64),
    pub moved_once: bool,
}

impl PointerOrigin {
    /// The pointer entered at `position` (window-local, logical px).
    pub fn enter(position: (f64, f64)) -> PointerOrigin {
        PointerOrigin {
            origin: position,
            moved_once: false,
        }
    }

    /// A motion to `position`: true when it counts (`motion_dismisses`).
    pub fn moved_far(&mut self, position: (f64, f64)) -> bool {
        motion_dismisses(self.origin, &mut self.moved_once, position)
    }
}

/// mpvbackground's rule: the first motion after entering never dismisses; later ones when farther than
/// [`POINTER_SLOP`] from where it entered.
pub fn motion_dismisses(origin: (f64, f64), moved_once: &mut bool, position: (f64, f64)) -> bool {
    if !*moved_once {
        *moved_once = true;
        return false;
    }
    (position.0 - origin.0).hypot(position.1 - origin.1) > POINTER_SLOP
}

/// Only a `Resumed` dismissal may have been the toggle's own keybind.
pub fn may_be_the_toggle_keybind(input: Input) -> bool {
    matches!(input, Input::Resumed)
}

/// `just_dismissed` for a toggle: an input dismissal at `last` less than [`TOGGLE_AFTER_DISMISSAL`] before `now`
/// (the caller takes it: each dismissal absorbs one toggle); never with manual control.
pub fn toggle_just_dismissed(last: Option<Instant>, now: Instant, manual_control: bool) -> bool {
    !manual_control
        && last.is_some_and(|at| now.saturating_duration_since(at) < TOGGLE_AFTER_DISMISSAL)
}

/// [`SCREENSAVER_OFF`] for `Activate` and `Toggle` while the screensaver is off; `None` = handle it.
pub fn refusal_while_off(request: Request, enabled: bool) -> Option<&'static str> {
    match request {
        Request::Activate | Request::Toggle if !enabled => Some(SCREENSAVER_OFF),
        _ => None,
    }
}

/// A key press on a screensaver window dismisses unless it is a modifier alone.
pub fn key_press_dismisses(keysym: Keysym) -> bool {
    !keysym.is_modifier()
}

#[cfg(test)]
mod tests {
    // mpvbackground's tests: crates/daemon/src/idle.rs (`watch`) and crates/daemon/src/app.rs (the dismissal rules).
    use super::*;

    fn spec(millis: u64, honor_inhibitors: bool) -> Option<WatchSpec> {
        Some(WatchSpec {
            timeout: Duration::from_millis(millis),
            honor_inhibitors,
        })
    }

    #[test]
    fn waiting_uses_the_configured_timeout_and_obeys_inhibitors() {
        assert_eq!(watch(false, 300, true), spec(300_000, true));
        assert_eq!(watch(false, 1, false), spec(1000, true));
        assert_eq!(
            watch(false, u32::MAX, true).map(|spec| spec.timeout),
            Some(Duration::from_millis(u64::from(u32::MAX))),
            "saturates"
        );
    }

    #[test]
    fn timer_off_means_no_notification_while_waiting() {
        assert_eq!(watch(false, 0, true), None);
        assert_eq!(watch(false, 0, false), None);
    }

    #[test]
    fn shown_always_gets_the_dismiss_watch() {
        for timeout in [0, 1, 300] {
            assert_eq!(
                watch(true, timeout, true),
                spec(1000, false),
                "input only where supported"
            );
            assert_eq!(watch(true, timeout, false), spec(1000, true));
        }
        assert_eq!(DISMISS_WATCH, Duration::from_millis(1000));
    }

    #[test]
    fn first_motion_after_enter_never_dismisses() {
        let mut moved_once = false;
        assert!(!motion_dismisses(
            (100.0, 100.0),
            &mut moved_once,
            (500.0, 500.0)
        ));
        assert!(moved_once);
        let mut origin = PointerOrigin::enter((100.0, 100.0));
        assert!(
            !origin.moved_far((500.0, 500.0)),
            "the first motion after entering"
        );
        assert!(origin.moved_far((500.0, 500.0)), "the second one, far away");
    }

    #[test]
    fn small_motion_stays_within_the_slop() {
        let mut moved_once = true;
        assert!(
            !motion_dismisses((100.0, 100.0), &mut moved_once, (110.0, 110.0)),
            "14.1 px"
        );
        assert!(
            !motion_dismisses((100.0, 100.0), &mut moved_once, (116.0, 100.0)),
            "exactly 16 px"
        );
        assert!(
            motion_dismisses((100.0, 100.0), &mut moved_once, (112.0, 112.0)),
            "17 px"
        );
        assert!(
            motion_dismisses((100.0, 100.0), &mut moved_once, (100.0, 83.0)),
            "17 px up"
        );
        assert_eq!(POINTER_SLOP, 16.0);
    }

    #[test]
    fn toggle_is_swallowed_only_right_after_an_automatic_dismissal() {
        let t = Instant::now();
        assert!(!toggle_just_dismissed(None, t, false), "no dismissal");
        assert!(toggle_just_dismissed(
            Some(t),
            t + Duration::from_millis(100),
            false
        ));
        assert!(toggle_just_dismissed(
            Some(t),
            t + Duration::from_millis(1499),
            false
        ));
        assert!(
            !toggle_just_dismissed(Some(t), t + TOGGLE_AFTER_DISMISSAL, false),
            "the window is over"
        );
        assert!(
            toggle_just_dismissed(Some(t + Duration::from_secs(1)), t, false),
            "a later timestamp counts as just now, no panic"
        );
        assert!(
            !toggle_just_dismissed(Some(t), t + Duration::from_millis(100), true),
            "manual control never swallows"
        );
        assert_eq!(TOGGLE_AFTER_DISMISSAL, Duration::from_millis(1500));
        // Taken once: the caller's `take` leaves nothing for the next toggle.
        let mut last = Some(t);
        assert!(toggle_just_dismissed(last.take(), t, false));
        assert!(!toggle_just_dismissed(last.take(), t, false));
    }

    #[test]
    fn only_resumed_dismissals_can_be_the_toggle_keybind() {
        assert!(may_be_the_toggle_keybind(Input::Resumed));
        for input in [
            Input::Gamepad,
            Input::SurfaceInput,
            Input::Deactivate,
            Input::Toggle {
                just_dismissed: false,
            },
            Input::Reload,
        ] {
            assert!(!may_be_the_toggle_keybind(input), "{input:?}");
        }
    }

    #[test]
    fn modifier_presses_on_the_overlay_do_not_dismiss() {
        let sym =
            |name: &str| Keysym::from_name(name).unwrap_or_else(|| panic!("the keysym {name}"));
        for name in [
            "Super_L",
            "Super_R",
            "Shift_L",
            "Control_R",
            "Alt_L",
            "Meta_L",
            "Hyper_L",
            "ISO_Level3_Shift",
            "Caps_Lock",
            "Num_Lock",
        ] {
            assert!(!key_press_dismisses(sym(name)), "{name}");
        }
        for name in ["o", "a", "Escape", "space", "Return", "F12"] {
            assert!(key_press_dismisses(sym(name)), "{name}");
        }
    }

    #[test]
    fn requests_that_would_show_the_screensaver_are_refused_while_it_is_off() {
        assert_eq!(
            refusal_while_off(Request::Activate, false),
            Some("error: the screensaver is turned off in the settings")
        );
        assert_eq!(
            refusal_while_off(Request::Toggle, false),
            Some(SCREENSAVER_OFF)
        );
        for request in [Request::Deactivate, Request::Reload, Request::Status] {
            assert_eq!(
                refusal_while_off(request, false),
                None,
                "{request:?} works while off"
            );
        }
        for request in Request::ALL {
            assert_eq!(
                refusal_while_off(request, true),
                None,
                "{request:?} while on"
            );
        }
    }

    #[test]
    fn request_from_function() {
        assert_eq!(Request::from_function("run"), Some(Request::Activate));
        assert_eq!(Request::from_function("preview"), Some(Request::Activate));
        assert_eq!(Request::from_function("kill"), Some(Request::Deactivate));
        assert_eq!(Request::from_function("toggle"), Some(Request::Toggle));
        assert_eq!(Request::from_function("reload"), Some(Request::Reload));
        assert_eq!(Request::from_function("status"), Some(Request::Status));
        assert_eq!(
            Request::from_function("activate"),
            None,
            "mpvbackground's socket word is not a function"
        );
        assert_eq!(Request::from_function(""), None);
        let names: Vec<&str> = Request::ALL
            .iter()
            .map(|request| request.as_str())
            .collect();
        assert_eq!(
            names,
            ["activate", "deactivate", "toggle", "reload", "status"]
        );
    }

    #[test]
    fn timing_constants_are_mpvbackgrounds() {
        assert_eq!(INPUT_GRACE, Duration::from_millis(500));
    }
}
