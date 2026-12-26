// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/RotationTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's RotationLockTile (qs/tiles/RotationLockTile.java): on while the panel turns with the device; offered only
// where HyperDE follows an accelerometer (Core/AutoRotate; `hyperde rotation on|off`, HYPER_SHELL_HYPERDE names a
// stand-in, which the dry run lets run).
//
// PORT: `standIn` is `HYPER_SHELL_HYPERDE` set.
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
    def.stand_in.set(shell.hooks.hyperde.is_some());
    def.set_toggle(move || rotate.toggle());
    def
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::core::night_light::testing::{
        event_loop, fixture_program, headless_in, program_log, run_for, run_until, tile_state,
    };

    fn setup(name: &str, stand_in: bool) -> (Shell, std::path::PathBuf) {
        headless_in(name, |hooks, dir| {
            std::fs::write(
                dir.join("rotation.json"),
                r#"{"available": true, "on": true, "active": true}"#,
            )
            .unwrap();
            hooks.rotation_file = Some(dir.join("rotation.json"));
            hooks.dev_dryrun = true;
            if stand_in {
                let program = fixture_program(
                    dir,
                    "hyperde",
                    r#"if [ "$2" = on ]; then on=true; else on=false; fi
printf '{"available": true, "on": %s}' "$on" > "$DIR/next.json" && mv "$DIR/next.json" "$DIR/rotation.json""#,
                );
                hooks.hyperde = Some(program.display().to_string());
            }
        })
    }

    #[test]
    fn states_and_the_toggle_through_the_stand_in() {
        let event_loop = event_loop();
        let (shell, dir) = setup("tile-rotation", true);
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
        // HYPER_SHELL_HYPERDE names a stand-in: the dry run lets it run.
        assert!(tile.stand_in.get());
        assert!(!tile.dry_run.get());
        tile.activate();
        run_until(&event_loop, "off", || !tile.active.get());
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
        assert_eq!(program_log(&dir, "hyperde"), ["rotation off"]);
    }

    #[test]
    fn hyperde_itself_is_held_back_in_a_dry_run_and_hidden_without_an_accelerometer() {
        let event_loop = event_loop();
        let (shell, dir) = setup("tile-rotation-dry", false);
        let tile = new(&shell, "rotation");
        assert!(!tile.stand_in.get());
        assert!(tile.dry_run.get());
        tile.activate();
        run_for(&event_loop, Duration::from_millis(200));
        assert!(tile.active.get());
        // Not available: hidden.
        std::fs::write(dir.join("next.json"), r#"{"available": false}"#).unwrap();
        std::fs::rename(dir.join("next.json"), dir.join("rotation.json")).unwrap();
        run_until(&event_loop, "hidden", || !tile.shown.get());
    }
}
