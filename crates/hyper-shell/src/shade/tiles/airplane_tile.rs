// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/AirplaneTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's AirplaneModeTile (qs/tiles/AirplaneModeTile.java; DankMaterialShell's AirplaneModeTile): every wireless
// radio blocked at once, through Core/Radios (rfkill). Offered where there is a radio to block. Blocking radios changes
// the machine's state: the dry run only logs it, unless HYPER_SHELL_RFKILL names a stand-in.
//
// PORT: `Radios` is the context's (`shell.radios()`); `standIn` is `HYPER_SHELL_RFKILL` set.
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The Airplane tile: its `QsTileDef`, bound as AirplaneTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let radios = shell.radios();
    def.label.set("Airplane mode".to_owned());
    {
        let radios = radios.clone();
        def.secondary.bind(move || {
            if radios.airplane_mode.get() {
                "On"
            } else {
                "Off"
            }
            .to_owned()
        });
    }
    {
        let radios = radios.clone();
        def.icon.bind(move || {
            if radios.airplane_mode.get() {
                "airplanemode_active"
            } else {
                "airplanemode_inactive"
            }
            .to_owned()
        });
    }
    {
        let radios = radios.clone();
        def.active.bind(move || radios.airplane_mode.get());
    }
    {
        let radios = radios.clone();
        def.shown.bind(move || radios.available.get());
    }
    def.stand_in.set(shell.hooks.rfkill.is_some());
    {
        // `onWatchedChanged: Radios.watched = watched`
        let radios = radios.clone();
        def.keep(
            def.watched
                .on_change(move |&watched| radios.watched.set(watched)),
        );
    }
    def.set_toggle(move || radios.set_airplane_mode(!radios.airplane_mode.get_untracked()));
    def
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::shade::tiles::internet_tile::test_support::{
        event_loop, fixture_program, headless_with, program_log, run_for, run_until, test_dir,
        tile_state,
    };

    /// rfkill's JSON listing (`rfkill -J`, the P0 tests' form): Bluetooth and Wi-Fi, each blocked or not.
    fn listing(bluetooth_blocked: bool, wlan_blocked: bool) -> String {
        let word = |blocked: bool| if blocked { "blocked" } else { "unblocked" };
        serde_json::json!({
            "rfkilldevices": [
                { "id": 0, "type": "bluetooth", "device": "hci0", "soft": word(bluetooth_blocked), "hard": "unblocked" },
                { "id": 1, "type": "wlan", "device": "phy0", "soft": word(wlan_blocked), "hard": "unblocked" }
            ]
        })
        .to_string()
    }

    /// A stand-in rfkill: `-J` prints `listing.json`; `block all` and `unblock all` change it as rfkill would.
    fn fixture_rfkill(dir: &Path) -> String {
        std::fs::write(dir.join("blocked.json"), listing(true, true)).unwrap();
        std::fs::write(dir.join("unblocked.json"), listing(false, false)).unwrap();
        fixture_program(
            dir,
            "rfkill",
            r#"case "$1" in
  -J) cat "$DIR/listing.json" ;;
  block) cp "$DIR/blocked.json" "$DIR/listing.json" ;;
  unblock) cp "$DIR/unblocked.json" "$DIR/listing.json" ;;
esac"#,
        )
        .display()
        .to_string()
    }

    #[test]
    fn states_and_the_toggle_through_the_stand_in() {
        let event_loop = event_loop();
        let dir = test_dir("airplane");
        std::fs::write(dir.join("listing.json"), listing(false, true)).unwrap();
        let rfkill = fixture_rfkill(&dir);
        let shell = headless_with(|hooks| hooks.rfkill = Some(rfkill.clone()));
        let tile = new(&shell, "airplane");
        assert_eq!(tile.label.get(), "Airplane mode");
        assert!(tile.stand_in.get());
        assert!(!tile.has_details.get());
        let radios = shell.radios();
        // Read at once: one radio of two blocked is not airplane mode (DMS's computeState).
        run_until(&event_loop, "the first listing", || {
            !radios.devices.get().is_empty()
        });
        assert!(tile.shown.get());
        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "airplanemode_inactive".into(), false, true)
        );

        // A tap blocks every radio: `rfkill block all` (rfkillOutput.command), then the state read back.
        tile.activate();
        run_until(&event_loop, "airplane mode on", || tile.active.get());
        assert_eq!(
            tile_state(&tile),
            ("On".into(), "airplanemode_active".into(), true, true)
        );
        assert!(program_log(&dir, "rfkill").contains(&"block all".to_owned()));

        tile.activate();
        run_until(&event_loop, "airplane mode off", || !tile.active.get());
        assert!(program_log(&dir, "rfkill").contains(&"unblock all".to_owned()));
    }

    #[test]
    fn offered_only_with_a_radio() {
        let event_loop = event_loop();
        let dir = test_dir("airplane-none");
        // GPS is not a radio to airplane mode.
        std::fs::write(
            dir.join("listing.json"),
            r#"{"rfkilldevices": [{"id": 0, "type": "gps", "device": "gps0", "soft": "blocked", "hard": "unblocked"}]}"#,
        )
        .unwrap();
        let rfkill = fixture_rfkill(&dir);
        let shell = headless_with(|hooks| hooks.rfkill = Some(rfkill.clone()));
        let tile = new(&shell, "airplane");
        let radios = shell.radios();
        run_until(&event_loop, "the listing", || {
            !radios.devices.get().is_empty()
        });
        assert!(!tile.shown.get());
        assert!(!tile.active.get());
    }

    #[test]
    fn watched_reaches_radios() {
        let _event_loop = event_loop();
        let dir = test_dir("airplane-watched");
        std::fs::write(dir.join("listing.json"), listing(false, false)).unwrap();
        let rfkill = fixture_rfkill(&dir);
        let shell = headless_with(|hooks| hooks.rfkill = Some(rfkill.clone()));
        let tile = new(&shell, "airplane");
        let radios = shell.radios();
        assert!(!radios.watched.get());
        tile.watchers.set(1);
        assert!(radios.watched.get());
        tile.watchers.set(0);
        assert!(!radios.watched.get());
    }

    #[test]
    fn the_dry_run_lets_the_stand_in_run_and_holds_the_real_program() {
        let event_loop = event_loop();
        let dir = test_dir("airplane-dry");
        std::fs::write(dir.join("listing.json"), listing(false, false)).unwrap();
        let rfkill = fixture_rfkill(&dir);
        let shell = headless_with(|hooks| {
            hooks.rfkill = Some(rfkill.clone());
            hooks.dev_dryrun = true;
        });
        let tile = new(&shell, "airplane");
        let radios = shell.radios();
        run_until(&event_loop, "the listing", || {
            !radios.devices.get().is_empty()
        });
        // HYPER_SHELL_RFKILL names a stand-in: the dry run lets it act.
        assert!(!tile.dry_run.get());
        tile.activate();
        run_until(&event_loop, "airplane mode on", || tile.active.get());

        // Without a stand-in (rfkill itself) the dry run only logs.
        tile.stand_in.set(false);
        assert!(tile.dry_run.get());
        let before = program_log(&dir, "rfkill")
            .iter()
            .filter(|line| line.contains("block"))
            .count();
        tile.activate();
        run_for(&event_loop, Duration::from_millis(300));
        let after = program_log(&dir, "rfkill")
            .iter()
            .filter(|line| line.contains("block"))
            .count();
        assert_eq!(before, after);
        assert!(tile.active.get());
    }
}
