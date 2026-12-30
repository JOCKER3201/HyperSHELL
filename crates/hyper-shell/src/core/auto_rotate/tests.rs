// hyper-shell, no QML counterpart: the tests of AutoRotate: inside HyperWM the compositor's tablet mode and rotation
// lock (AutoRotate.qml's `available === true`, `on !== false`, `active === true` of the state), headless `{}`.

use super::*;
use crate::core::night_light::testing::headless_in;

#[test]
fn without_a_compositor_it_is_not_available() {
    let (shell, _dir) = headless_in("rotation-none", |_, _| {});
    let rotate = AutoRotate::new(&shell);
    assert!(!rotate.available.get());
    assert!(rotate.is_on.get());
    assert!(!rotate.active.get());
    assert_eq!(rotate.info.get(), serde_json::json!({}));
    // Nothing to lock: the switch does nothing.
    rotate.toggle();
    assert!(rotate.is_on.get());
}

// Embedded (docs/SHELL-P7.md section 7.8): the compositor's tablet mode and rotation lock, no file and no
// accelerometer.
mod embedded {
    use hypertk::embedded::contract::tablet::{Orientation, TabletModeState};
    use hypertk::embedded::contract::{Event, Snapshot};

    use super::*;
    use crate::services::input_method::testing::compositor;

    fn state(
        tablet_mode: bool,
        orientation: Orientation,
        accelerometer: bool,
        locked: bool,
    ) -> TabletModeState {
        let mut state = TabletModeState::default();
        state.tablet_mode = tablet_mode;
        state.tablet_mode_switch = true;
        state.orientation = orientation;
        state.orientation_available = accelerometer;
        state.rotation_lock = locked;
        state
    }

    fn changed(compositor: &Compositor, state: TabletModeState) {
        compositor.handle_event(&Event::TabletModeChanged(state));
    }

    #[test]
    fn the_state_follows_the_compositors_tablet_mode_and_orientation() {
        let mut snapshot = Snapshot::default();
        snapshot.tablet = state(false, Orientation::Normal, true, false);
        let (_host, compositor) = compositor(snapshot);
        let rotate = AutoRotate::embedded(&compositor);
        assert!(
            rotate.available.get(),
            "an accelerometer reports the orientation"
        );
        assert!(rotate.is_on.get(), "rotation is not locked");
        assert!(!rotate.active.get(), "a laptop does not follow the device");

        changed(&compositor, state(true, Orientation::LeftUp, true, false));
        assert!(rotate.active.get());
        assert_eq!(rotate.info.get()["orientation"], "left-up");

        // Locked: still available, off, and the panel no longer follows.
        changed(&compositor, state(true, Orientation::LeftUp, true, true));
        assert!(rotate.available.get());
        assert!(!rotate.is_on.get());
        assert!(!rotate.active.get());

        // No accelerometer: the tile is not offered.
        changed(&compositor, state(true, Orientation::Normal, false, false));
        assert!(!rotate.available.get());
    }

    #[test]
    fn the_switch_sets_the_rotation_lock_and_a_host_without_it_makes_the_tile_unavailable() {
        let mut snapshot = Snapshot::default();
        snapshot.tablet = state(true, Orientation::Normal, true, false);
        let (host, compositor) = compositor(snapshot);
        let rotate = AutoRotate::embedded(&compositor);
        // On now: the switch locks.
        rotate.toggle();
        changed(&compositor, state(true, Orientation::Normal, true, true));
        // Off now: the switch unlocks.
        rotate.toggle();
        assert_eq!(
            host.calls(),
            ["set_rotation_lock true", "set_rotation_lock false"]
        );

        host.unsupported.set(true);
        assert!(rotate.available.get());
        rotate.toggle();
        assert!(!rotate.available.get(), "the host cannot lock the rotation");
        assert_eq!(compositor.not_supported_count("set_rotation_lock"), 1);
    }
}
