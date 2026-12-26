// hyper-shell, no QML counterpart: the tests of KeepAwake: on until turned off or for a time (KeepAwake.qml's
// `enable`, `disable`, `toggle`), a timed one ending at its time and saved as off, the surface wanted only while on and
// on the first screen. The surface itself and its inhibitor are shown in the rig (tests/rig_tiles_display.rs).

use std::time::Duration;

use super::*;
use crate::core::night_light::testing::{event_loop, headless, run_for, run_until};

#[test]
fn on_until_turned_off_or_for_a_time() {
    let shell = headless("keep-awake");
    let keep = KeepAwake::new(&shell);
    assert!(!keep.on.get());
    assert!(!keep.timed.get());
    assert_eq!(keep.surface_wanted(), None);

    // Until turned off (0, as the tile's tap).
    keep.toggle(0.0);
    assert!(keep.on.get());
    assert!(shell.settings.keep_awake.get());
    assert_eq!(shell.settings.keep_awake_until.get(), 0);
    assert!(!keep.timed.get());
    assert_eq!(keep.surface_wanted(), Some("HEADLESS-1".to_owned()));
    keep.toggle(0.0);
    assert!(!keep.on.get());
    assert!(!shell.settings.keep_awake.get());
    assert_eq!(keep.surface_wanted(), None);

    // For 30 minutes: until = now + 30 · 60000 (Date.now(), within the test's run).
    let before = crate::core::now_ms();
    keep.enable(30.0);
    let after = crate::core::now_ms();
    let until = shell.settings.keep_awake_until.get() as f64;
    assert!(until >= (before + 1_800_000.0).floor() && until <= after + 1_800_000.0);
    assert!(keep.timed.get());
    assert_eq!(keep.until_ms.get(), until);
    assert!(keep.on.get());
    // `Number(minutes) || 0`.
    keep.enable(f64::NAN);
    assert_eq!(shell.settings.keep_awake_until.get(), 0);
    keep.disable();
    assert!(!keep.on.get());
}

#[test]
fn a_time_that_passed_turns_it_off_and_saves_it_so() {
    let event_loop = event_loop();
    let shell = headless("keep-awake-ends");
    // Saved on, until a time 2.5 s from now.
    let until = crate::core::now_ms() + 2500.0;
    shell.settings.keep_awake_until.set(until as i64);
    shell.settings.keep_awake.set(true);
    let keep = KeepAwake::new(&shell);
    assert!(keep.on.get());
    assert!(keep.timed.get());
    // The timer wakes at the time (interval max(1000, until - now)) and the change is saved as off.
    run_for(&event_loop, Duration::from_millis(500));
    assert!(keep.on.get());
    run_until(&event_loop, "the end", || !shell.settings.keep_awake.get());
    assert!(!keep.on.get());
    assert_eq!(shell.settings.keep_awake_until.get(), 0);
    assert_eq!(keep.surface_wanted(), None);

    // A time that passed while the shell was not running: off at once, saved off once the change is through.
    let shell = headless("keep-awake-passed");
    shell
        .settings
        .keep_awake_until
        .set((crate::core::now_ms() - 60_000.0) as i64);
    shell.settings.keep_awake.set(true);
    let keep = KeepAwake::new(&shell);
    assert!(!keep.on.get());
    // `onOnChanged` saw no change (it was never on here): the saved switch stays until it is turned on and off.
    keep.now.set(crate::core::now_ms() - 120_000.0);
    assert!(keep.on.get());
    keep.now.set(crate::core::now_ms());
    run_until(&event_loop, "saved off", || {
        !shell.settings.keep_awake.get()
    });
}
