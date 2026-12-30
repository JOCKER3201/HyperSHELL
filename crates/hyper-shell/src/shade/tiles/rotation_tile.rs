// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/RotationTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's RotationLockTile (qs/tiles/RotationLockTile.java): on while the panel turns with the device; offered only
// where the compositor follows an accelerometer (Core/AutoRotate: HyperWM's tablet mode and rotation lock).
//
// PORT: the QML's `standIn` (HYPER_SHELL_HYPERDE naming a stand-in for `hyperde rotation`) is gone with HyperDE's
// rotation command. The switch sets the rotation lock of the compositor the shell runs in, so it is a local effect
// that the dry run does not hold back (as Night Light's gamma).
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The Rotation tile: its `QsTileDef`, bound as RotationTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let rotate = shell.auto_rotate();
    def.label.set("Auto-rotate".to_owned());
    {
        let rotate = rotate.clone();
        def.secondary
            .bind(move || if rotate.is_on.get() { "On" } else { "Off" }.to_owned());
    }
    {
        let rotate = rotate.clone();
        def.icon.bind(move || {
            if rotate.is_on.get() {
                "screen_rotation"
            } else {
                "screen_lock_rotation"
            }
            .to_owned()
        });
    }
    {
        let rotate = rotate.clone();
        def.active.bind(move || rotate.is_on.get());
    }
    {
        let rotate = rotate.clone();
        def.shown.bind(move || rotate.available.get());
    }
    // The rotation lock acts only on the compositor the shell runs in.
    def.local_effect.set(true);
    def.set_toggle(move || rotate.toggle());
    def
}

#[cfg(test)]
mod tests {
    use hypertk::embedded::contract::Event;
    use hypertk::embedded::contract::Snapshot;
    use hypertk::embedded::contract::tablet::{Orientation, TabletModeState};

    use super::*;
    use crate::core::auto_rotate::AutoRotate;
    use crate::core::night_light::testing::{headless_in, tile_state};
    use crate::services::input_method::testing::{RecordingHost, compositor};
    use hypertk::embedded::services::Compositor;

    /// The compositor's tablet mode: in tablet mode, an accelerometer, unlocked unless `locked`.
    fn state(accelerometer: bool, locked: bool) -> TabletModeState {
        let mut state = TabletModeState::default();
        state.tablet_mode = true;
        state.tablet_mode_switch = true;
        state.orientation = Orientation::Normal;
        state.orientation_available = accelerometer;
        state.rotation_lock = locked;
        state
    }

    /// A headless context (in the dry run) whose AutoRotate follows a recording host's tablet mode.
    fn setup(name: &str) -> (Shell, std::rc::Rc<RecordingHost>, Compositor) {
        let (shell, _dir) = headless_in(name, |hooks, _| hooks.dev_dryrun = true);
        let mut snapshot = Snapshot::default();
        snapshot.tablet = state(true, false);
        let (host, compositor) = compositor(snapshot);
        shell.install_auto_rotate(AutoRotate::embedded(&compositor));
        (shell, host, compositor)
    }

    #[test]
    fn states_and_the_toggle_through_the_compositors_rotation_lock() {
        let (shell, host, compositor) = setup("tile-rotation");
        let tile = new(&shell, "rotation");
        assert_eq!(
            tile_state(&tile),
            (
                "Auto-rotate".into(),
                "On".into(),
                "screen_rotation".into(),
                true,
                true
            )
        );
        // The lock acts on the compositor the shell runs in: the dry run lets it act.
        assert!(tile.local_effect.get());
        assert!(!tile.dry_run.get());
        tile.activate();
        assert_eq!(host.calls(), ["set_rotation_lock true"]);
        compositor.handle_event(&Event::TabletModeChanged(state(true, true)));
        assert_eq!(
            tile_state(&tile),
            (
                "Auto-rotate".into(),
                "Off".into(),
                "screen_lock_rotation".into(),
                false,
                true
            )
        );
    }

    #[test]
    fn hidden_without_an_accelerometer_or_a_compositor() {
        let (shell, _host, compositor) = setup("tile-rotation-hidden");
        let tile = new(&shell, "rotation");
        assert!(tile.shown.get());
        compositor.handle_event(&Event::TabletModeChanged(state(false, false)));
        assert!(!tile.shown.get());

        // Headless: nothing to follow, not offered.
        let (shell, _dir) = headless_in("tile-rotation-headless", |_, _| {});
        let tile = new(&shell, "rotation");
        assert!(!tile.shown.get());
    }
}
