// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/BatterySaverTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's BatterySaverTile (qs/tiles/BatterySaverTile.java): power-profiles-daemon's power saver profile; off goes
// back to the balanced profile. Offered only while power-profiles-daemon answers on the system bus
// (QSTile.isAvailable).
//
// PORT: `PowerProfiles.profile` and the dbus-send/busctl probe are the `Power` adapter's `profile` and
// `profiles_available`, which the adapter follows as the daemon comes and goes: the probes the QML runs when the shell
// starts and whenever a shade shows the tile have no counterpart.
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::services::power::PowerProfile;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The BatterySaver tile: its `QsTileDef`, bound as BatterySaverTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let power = shell.services.power.clone();
    // `powerSaver`.
    let power_saver = {
        let power = power.clone();
        hypertk::Memo::new(move || power.profile.get() == PowerProfile::PowerSaver)
    };
    def.label.set("Battery Saver".to_owned());
    {
        let power_saver = power_saver.clone();
        def.secondary
            .bind(move || if power_saver.get() { "On" } else { "Off" }.to_owned());
    }
    def.icon.set("battery_saver".to_owned());
    {
        let power_saver = power_saver.clone();
        def.active.bind(move || power_saver.get());
    }
    {
        let power = power.clone();
        def.shown.bind(move || power.profiles_available.get());
    }
    def.set_toggle(move || {
        power.set_profile(if power_saver.get_untracked() {
            PowerProfile::Balanced
        } else {
            PowerProfile::PowerSaver
        });
    });
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::night_light::testing::{headless_in, tile_state};

    #[test]
    fn states_the_toggle_and_the_dry_run() {
        let (shell, _dir) = headless_in("tile-battery", |_, _| {});
        let power = shell.services.power.clone();
        let tile = new(&shell, "battery");
        // No daemon: not offered.
        assert_eq!(
            tile_state(&tile),
            (
                "Battery Saver".into(),
                "Off".into(),
                "battery_saver".into(),
                false,
                false
            )
        );
        power.profiles_available.set(true);
        assert!(tile.shown.get());
        tile.activate();
        assert_eq!(power.recorded(), ["profile power-saver"]);
        power.profile.set(PowerProfile::PowerSaver);
        assert_eq!(
            tile_state(&tile),
            (
                "Battery Saver".into(),
                "On".into(),
                "battery_saver".into(),
                true,
                true
            )
        );
        // Off goes back to balanced.
        tile.activate();
        assert_eq!(power.recorded(), ["profile balanced"]);
        // Performance counts as off; a tap saves power.
        power.profile.set(PowerProfile::Performance);
        assert!(!tile.active.get());
        tile.activate();
        assert_eq!(power.recorded(), ["profile power-saver"]);

        // The machine's profile: a dry run only logs.
        let (dry, _dir) = headless_in("tile-battery-dry", |hooks, _| hooks.dev_dryrun = true);
        dry.services.power.profiles_available.set(true);
        let dry_tile = new(&dry, "battery");
        assert!(dry_tile.dry_run.get());
        dry_tile.activate();
        assert!(dry.services.power.recorded().is_empty());
    }
}
