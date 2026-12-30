// hyper-shell, no QML counterpart: the page "Screen saver" (docs/SETTINGS.md section 5.2): the screen saver's video, when it
// starts on AC power and on battery, which screens it covers and what holds it back. How it shows HDR is on the Displays
// page with every other HDR setting.
//
// Owner: settings-desktop.

use super::CATEGORY;
use super::duration;
use crate::controls::{ControlKind, FileKind};
use crate::data::KeyRef;
use crate::page::{Condition, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub(super) const ID: &str = "desktop/screensaver";

/// The key that makes the screen saver's own screen and activity choices apply.
pub(super) const MANUAL_CONTROL: &str = shell_key!("screensaver/manual-control");

/// The page.
pub(super) fn page() -> PageSpec {
    let manual = Condition::True(KeyRef::new(MANUAL_CONTROL));
    PageSpec::new(ID, CATEGORY, "Screen saver", "slideshow")
        .hint("Video, timing, screens")
        .keywords(&["screensaver", "idle", "video", "slideshow", "blank"])
        .section(SectionSpec::new(
            "Screen saver",
            vec![
                RowSpec::key(shell_key!("screensaver/enabled"), "Screen saver")
                    .summary("Turned off, neither idle time nor a request brings it up."),
                RowSpec::key(shell_key!("screensaver/video"), "Video")
                    .summary("The video it plays; the screen saver shows a notice while there is none.")
                    .control(ControlKind::File {
                        kind: FileKind::Video,
                    }),
            ],
        ))
        .section(SectionSpec::new(
            "Start after",
            vec![
                duration::row(
                    shell_key!("idle/screensaver-ac"),
                    "On AC power",
                    duration::build_screensaver,
                )
                .summary("Starts after this much time without input; Never keeps it from starting.")
                .keywords(&["idle", "timeout"]),
                duration::row(
                    shell_key!("idle/screensaver-battery"),
                    "On battery",
                    duration::build_screensaver,
                )
                .summary("Starts after this much time without input; Never keeps it from starting.")
                .keywords(&["idle", "timeout"]),
            ],
        ))
        .section(SectionSpec::new(
            "Screens and activity",
            vec![
                RowSpec::key(MANUAL_CONTROL, "Manual control")
                    .summary("Off, the screen saver covers every screen, gamepads count as activity and fullscreen windows hold it back. On, the choices below apply."),
                RowSpec::key(shell_key!("screensaver/outputs"), "Screens")
                    .summary("The screens it covers; none chosen means all of them.")
                    .control(ControlKind::OutputPicker)
                    .enabled_when(manual.clone()),
                RowSpec::key(
                    shell_key!("screensaver/wait-for-fullscreen"),
                    "Wait for fullscreen apps",
                )
                .summary("While a covered screen shows a fullscreen window, the screen saver waits until it is gone.")
                .enabled_when(manual.clone()),
                RowSpec::key(
                    shell_key!("screensaver/gamepad-activity"),
                    "Gamepads count as activity",
                )
                .summary("Input from a gamepad resets the idle time and dismisses the screen saver.")
                .enabled_when(manual),
            ],
        ))
}
