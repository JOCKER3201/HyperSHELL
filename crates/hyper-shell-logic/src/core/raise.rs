// Ported from hyper-shell (Apache-2.0):
//   Core/js/raise.js
//   tests/qml/tst_raise.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the frame's layer is a `FrameLayer` (raise.js's strings are its `name`); the windows and monitors passed to
// `covered` and `screens_showing` are structs (`CoverWindow`, `MonitorWorkspace`; a JS entry that is null has no Rust
// counterpart, a missing `fullscreen` is 0); `motion` returns `drawer::Motion`. raise.js's `frameLayer(undefined,
// undefined)` is `frame_layer(false, false)`.

use super::drawer::Motion;
use crate::js;

// The shell over the windows (Core/ShellState.qml, raised()): its windows on a screen, the desktop and the frame with
// the panel and the dock, come in together, growing from the screen's middle as they become opaque, and go back the
// same way. One progress per screen, from 0 (in its place) to 1 (over the windows), gives every window its scale and
// opacity, so that they move as one.

// How long the whole way up or down takes, in ms; a way cut short takes its part of it.
pub const DURATION_MS: f64 = 300.0;
// Material 3's emphasized decelerate coming in and emphasized accelerate going back (Core/js/drawer.js eases by them).
pub const CURVE_UP: &str = "emphasizedDecelerate";
pub const CURVE_DOWN: &str = "emphasizedAccelerate";
// The scale the shell grows from, about the screen's middle.
pub const START_SCALE: f64 = 0.9;
// Over windows that are not fullscreen the frame belongs over them: once the shell has gone back, it fades in again in
// this many ms instead of popping up.
pub const RETURN_MS: f64 = 150.0;

pub fn clamp01(value: f64) -> f64 {
    0.0_f64.max(1.0_f64.min(value))
}

pub fn scale_at(progress: f64) -> f64 {
    START_SCALE + (1.0 - START_SCALE) * clamp01(progress)
}

pub fn opacity_at(progress: f64) -> f64 {
    clamp01(progress)
}

// The motion from the progress the shell is at to target (0 or 1): { duration, curve }.
pub fn motion(from: f64, target: f64) -> Motion {
    Motion {
        duration: js::round(DURATION_MS * (target - clamp01(from)).abs()),
        curve: if target >= 1.0 { CURVE_UP } else { CURVE_DOWN },
    }
}

/// The frame's layer (raise.js's "overlay", "bottom" and "top").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameLayer {
    Overlay,
    Bottom,
    Top,
}

impl FrameLayer {
    /// The name raise.js gives the layer.
    pub fn name(self) -> &'static str {
        match self {
            FrameLayer::Overlay => "overlay",
            FrameLayer::Bottom => "bottom",
            FrameLayer::Top => "top",
        }
    }
}

// The frame's layer: "overlay" while the shell is up, "bottom" while a fullscreen window covers the screen, else "top"
// (over the windows). Hyprland hides the Top layer under a window in its fullscreen mode and sends what it hides no
// frame events, and a Qt window waiting for them commits no change of layer: under a fullscreen window the frame waits
// in the Bottom layer, which keeps getting them (as the Background layer does), so that it comes up into the overlay
// layer at once when all apps or the shade open over the window, with its surface for them.
pub fn frame_layer(up: bool, covered: bool) -> FrameLayer {
    if up {
        return FrameLayer::Overlay;
    }
    if covered {
        FrameLayer::Bottom
    } else {
        FrameLayer::Top
    }
}

/// A window as `covered` reads it: `{ workspace (its id), fullscreen (Hyprland's internal mode: 0 none, 1 maximized,
/// 2 fullscreen) }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CoverWindow {
    pub workspace: i64,
    pub fullscreen: u8,
}

// Whether a fullscreen window covers a workspace: windows: [{ workspace (its id), fullscreen (Hyprland's internal mode:
// 0 none, 1 maximized, 2 fullscreen) }]. A maximized window leaves the Top layer shown.
pub fn covered(windows: &[CoverWindow], workspace_id: i64) -> bool {
    windows
        .iter()
        .any(|window| window.workspace == workspace_id && window.fullscreen == 2)
}

/// A monitor as `screens_showing` reads it: `{ name, workspace (the active workspace's name) }`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MonitorWorkspace {
    pub name: String,
    pub workspace: String,
}

// The screens a window that opened on a workspace shows on: those whose active workspace it is (monitors: [{ name,
// workspace (the active workspace's name) }]); none of them, the focused screen.
pub fn screens_showing(
    monitors: &[MonitorWorkspace],
    workspace_name: &str,
    focused: &str,
) -> Vec<String> {
    let mut names: Vec<String> = monitors
        .iter()
        .filter(|monitor| monitor.workspace == workspace_name)
        .map(|monitor| monitor.name.clone())
        .collect();
    if names.is_empty() && !focused.is_empty() {
        names.push(focused.to_owned());
    }
    names
}

#[cfg(test)]
mod tests {
    use super as raise;
    use super::{CoverWindow, FrameLayer, MonitorWorkspace};
    use crate::js;
    use crate::test_util::{assert_close, assert_fuzzy};

    // The shell over the windows: how it grows in and fades, how long its way takes, which layer the frame is in, which
    // windows count as covering a workspace, and where a window that opened shows.

    // It grows from the start scale to its size about the middle, and fades in by the same progress.
    #[test]
    fn scale_and_opacity_follow_the_progress() {
        assert_close(raise::scale_at(0.0), raise::START_SCALE);
        assert_close(raise::scale_at(1.0), 1.0);
        assert_fuzzy(raise::scale_at(0.5), (raise::START_SCALE + 1.0) / 2.0, 1e-9);
        assert_close(raise::opacity_at(0.0), 0.0);
        assert_close(raise::opacity_at(0.25), 0.25);
        assert_close(raise::opacity_at(1.0), 1.0);
        assert_close(raise::scale_at(-1.0), raise::START_SCALE);
        assert_close(raise::scale_at(2.0), 1.0);
        assert_close(raise::opacity_at(1.5), 1.0);
    }

    // The frame's fade back over the windows is a short one, shorter than the shell's way.
    #[test]
    fn return_fade_is_short() {
        const { assert!(raise::RETURN_MS > 0.0) };
        const { assert!(raise::RETURN_MS < raise::DURATION_MS) };
    }

    // The whole way takes the full time, a part of it its part; up decelerates, down accelerates.
    #[test]
    fn motion_takes_its_part_of_the_time() {
        assert_close(raise::motion(0.0, 1.0).duration, raise::DURATION_MS);
        assert_close(raise::motion(1.0, 0.0).duration, raise::DURATION_MS);
        assert_close(
            raise::motion(0.5, 1.0).duration,
            js::round(raise::DURATION_MS / 2.0),
        );
        assert_close(raise::motion(1.0, 1.0).duration, 0.0);
        assert_eq!(raise::motion(0.0, 1.0).curve, raise::CURVE_UP);
        assert_eq!(raise::motion(1.0, 0.0).curve, raise::CURVE_DOWN);
    }

    // Up, the frame is in the overlay layer; under a fullscreen window it waits in the Bottom layer, else it is in the
    // Top layer, over the windows.
    #[test]
    fn frame_layer() {
        assert_eq!(raise::frame_layer(true, false).name(), "overlay");
        assert_eq!(raise::frame_layer(true, true).name(), "overlay");
        assert_eq!(raise::frame_layer(false, true).name(), "bottom");
        assert_eq!(raise::frame_layer(false, false).name(), "top");
        // raise.js's frameLayer(undefined, undefined)
        assert_eq!(raise::frame_layer(false, false), FrameLayer::Top);
    }

    // Only Hyprland's fullscreen mode on that workspace covers it; a maximized window or one elsewhere does not.
    #[test]
    fn only_fullscreen_mode_covers() {
        let window = |workspace, fullscreen| CoverWindow {
            workspace,
            fullscreen,
        };
        assert!(!raise::covered(&[], 1));
        assert!(!raise::covered(&[window(1, 1)], 1));
        assert!(!raise::covered(&[window(2, 2)], 1));
        assert!(raise::covered(&[window(1, 0), window(1, 2)], 1));
        // `[null, { workspace: 1 }]`: a null entry has no counterpart, a missing mode is 0.
        assert!(!raise::covered(&[window(1, 0)], 1));
    }

    // A window shows on the screens whose active workspace it opened on, else on the focused one.
    #[test]
    fn opened_window_shows_where_its_workspace_is() {
        let monitor = |name: &str, workspace: &str| MonitorWorkspace {
            name: name.to_owned(),
            workspace: workspace.to_owned(),
        };
        let monitors = [monitor("DP-1", "1"), monitor("HDMI-A-1", "2")];
        assert_eq!(raise::screens_showing(&monitors, "2", "DP-1"), ["HDMI-A-1"]);
        assert_eq!(raise::screens_showing(&monitors, "1", "HDMI-A-1"), ["DP-1"]);
        assert_eq!(raise::screens_showing(&monitors, "7", "DP-1"), ["DP-1"]);
        assert!(raise::screens_showing(&monitors, "7", "").is_empty());
    }
}
