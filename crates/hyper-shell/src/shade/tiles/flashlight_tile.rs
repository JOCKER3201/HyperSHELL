// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/FlashlightTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's FlashlightTile: the torch LED on or off (Core/Torch), offered only where the machine has one the user can
// switch. Its LED is the machine's, so HYPER_SHELL_DEV_DRYRUN=1 only logs the change.
//
// Owner: p2-tiles-display.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The Flashlight tile: its `QsTileDef`, bound as FlashlightTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let torch = shell.torch();
    def.label.set("Flashlight".to_owned());
    {
        let torch = torch.clone();
        def.icon.bind(move || {
            if torch.on.get() {
                "flashlight_on"
            } else {
                "flashlight_off"
            }
            .to_owned()
        });
    }
    {
        let torch = torch.clone();
        def.active.bind(move || torch.on.get());
    }
    {
        let torch = torch.clone();
        def.shown.bind(move || torch.available.get());
    }
    {
        // `onWatchedChanged: if (watched) Torch.rescan()`.
        let torch = torch.clone();
        def.keep(def.watched.on_change(move |&watched| {
            if watched {
                torch.rescan();
            }
        }));
    }
    def.set_toggle(move || torch.set_on(!torch.on.get_untracked()));
    def
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::core::night_light::testing::{
        event_loop, fixture_led, headless_in, run_for, run_until, tile_state,
    };

    #[test]
    fn states_the_toggle_and_the_dry_run() {
        let event_loop = event_loop();
        let (shell, dir) = headless_in("tile-flashlight", |hooks, dir| {
            hooks.leds_dir = Some(fixture_led(dir, "white:torch", 3, 0, &[]));
        });
        let tile = new(&shell, "flashlight");
        assert_eq!(
            tile_state(&tile),
            (
                "Flashlight".into(),
                String::new(),
                "flashlight_off".into(),
                false,
                true
            )
        );
        tile.activate();
        run_until(&event_loop, "on", || tile.active.get());
        assert_eq!(tile.icon.get(), "flashlight_on");
        let brightness = dir.join("sys/class/leds/white:torch/brightness");
        assert_eq!(std::fs::read_to_string(&brightness).unwrap().trim(), "3");

        // Changed outside the shell: read again when a shade shows the tile.
        std::fs::write(&brightness, "0\n").unwrap();
        assert!(tile.active.get());
        tile.watchers.set(1);
        assert!(!tile.active.get());
        tile.watchers.set(0);

        // The machine's LED: a dry run only logs.
        let dry = headless_in("tile-flashlight-dry", |hooks, dir| {
            hooks.leds_dir = Some(fixture_led(dir, "white:torch", 3, 0, &[]));
            hooks.dev_dryrun = true;
        });
        let dry_tile = new(&dry.0, "flashlight");
        assert!(dry_tile.dry_run.get());
        dry_tile.activate();
        run_for(&event_loop, Duration::from_millis(100));
        assert!(!dry_tile.active.get());
        assert_eq!(
            std::fs::read_to_string(dry.1.join("sys/class/leds/white:torch/brightness"))
                .unwrap()
                .trim(),
            "0"
        );
    }

    #[test]
    fn hidden_without_a_torch() {
        let (shell, _dir) = headless_in("tile-flashlight-none", |hooks, dir| {
            hooks.leds_dir = Some(fixture_led(dir, "input3::capslock", 1, 0, &[]));
        });
        assert!(!new(&shell, "flashlight").shown.get());
    }
}
