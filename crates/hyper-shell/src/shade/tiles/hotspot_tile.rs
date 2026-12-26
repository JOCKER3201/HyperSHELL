// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/HotspotTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's HotspotTile (qs/tiles/HotspotTile.java): NetworkManager sharing the connection through a Wi-Fi access
// point (Core/Hotspot). "Turning on…" while it comes up (quick_settings_hotspot_secondary_label_transient), else "On" /
// "Off" (NetworkManager does not count the devices, which AOSP shows); unavailable while Wi-Fi is off (an access point
// needs the radio); offered where a Wi-Fi device can be an access point. The first time it makes a hotspot with a
// default name and passphrase, which the details show and change. Starting a hotspot changes the machine's state: the
// dry run only logs it, unless HYPER_SHELL_NMCLI names a stand-in.
//
// PORT: `standIn` is `HYPER_SHELL_NMCLI` set; the details are hotspot_details.rs.
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use hypertk::Memo;

use crate::context::Shell;
use crate::shade::tiles::hotspot_details;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The Hotspot tile: its `QsTileDef`, bound as HotspotTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let hotspot = shell.hotspot();
    // `turningOn`: `Hotspot.activating || (Hotspot.busy && !Hotspot.enabled)`.
    let turning_on = {
        let hotspot = hotspot.clone();
        Memo::new(move || {
            hotspot.activating.get() || (hotspot.busy.get() && !hotspot.enabled.get())
        })
    };
    def.label.set("Hotspot".to_owned());
    {
        let (hotspot, turning_on) = (hotspot.clone(), turning_on.clone());
        def.secondary.bind(move || {
            if turning_on.get() {
                "Turning on…"
            } else if hotspot.enabled.get() {
                "On"
            } else {
                "Off"
            }
            .to_owned()
        });
    }
    {
        let (hotspot, turning_on) = (hotspot.clone(), turning_on.clone());
        def.icon.bind(move || {
            if hotspot.enabled.get() || turning_on.get() {
                "wifi_tethering"
            } else {
                "wifi_tethering_off"
            }
            .to_owned()
        });
    }
    {
        let (hotspot, turning_on) = (hotspot.clone(), turning_on.clone());
        def.active
            .bind(move || hotspot.enabled.get() || turning_on.get());
    }
    {
        let hotspot = hotspot.clone();
        def.available.bind(move || hotspot.wifi_on.get());
    }
    {
        let hotspot = hotspot.clone();
        def.shown.bind(move || hotspot.supported.get());
    }
    def.stand_in.set(shell.hooks.nmcli.is_some());
    def.set_details(hotspot_details::factory());
    {
        // `onWatchedChanged: Hotspot.watched = watched`
        let hotspot = hotspot.clone();
        def.keep(
            def.watched
                .on_change(move |&watched| hotspot.watched.set(watched)),
        );
    }
    def.set_toggle(move || {
        hotspot.set_enabled(!(hotspot.enabled.get_untracked() || turning_on.get_untracked()))
    });
    def
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::shade::tiles::internet_tile::test_support::{
        HOTSPOT, event_loop, fixture_nmcli, headless_with, program_log, run_for, run_until,
        test_dir, tile_state, wifi_device,
    };

    /// A context with the fixture nmcli as `HYPER_SHELL_NMCLI` and a Wi-Fi device (on or off).
    fn setup(name: &str, wifi_on: bool, dry_run: bool) -> (Shell, std::path::PathBuf) {
        let dir = test_dir(name);
        let nmcli = fixture_nmcli(&dir);
        let shell = headless_with(|hooks| {
            hooks.nmcli = Some(nmcli.clone());
            hooks.dev_dryrun = dry_run;
        });
        let network = &shell.services.network;
        network.devices.set(vec![wifi_device(vec![])]);
        network.wifi_enabled.set(wifi_on);
        (shell, dir)
    }

    #[test]
    fn states_and_the_toggle_through_the_stand_in() {
        let event_loop = event_loop();
        let (shell, dir) = setup("hotspot", true, false);
        let tile = new(&shell, "hotspot");
        assert_eq!(tile.label.get(), "Hotspot");
        assert!(tile.stand_in.get());
        assert!(tile.has_details.get());
        let hotspot = shell.hotspot();
        // The access point device (WIFI-PROPERTIES.AP yes: wlan0) and the access point profile come from nmcli.
        run_until(&event_loop, "the hotspot's profile", || {
            tile.shown.get() && hotspot.configured.get()
        });
        assert_eq!(hotspot.ssid.get(), "Hotspot_1234");
        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "wifi_tethering_off".into(), false, true)
        );

        // A tap brings the profile up (`nmcli connection up uuid <uuid>`); the listing then shows it activated.
        tile.activate();
        run_until(&event_loop, "the hotspot on", || hotspot.enabled.get());
        assert!(program_log(&dir, "nmcli").contains(&format!("connection up uuid {HOTSPOT}")));
        run_until(&event_loop, "the action's end", || !hotspot.busy.get());
        assert_eq!(
            tile_state(&tile),
            ("On".into(), "wifi_tethering".into(), true, true)
        );

        // And down again.
        tile.activate();
        run_until(&event_loop, "the hotspot off", || {
            !hotspot.enabled.get() && !hotspot.busy.get()
        });
        assert!(program_log(&dir, "nmcli").contains(&format!("connection down uuid {HOTSPOT}")));
        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "wifi_tethering_off".into(), false, true)
        );
    }

    #[test]
    fn turning_on_and_wifi_off() {
        let event_loop = event_loop();
        let (shell, dir) = setup("hotspot-turning-on", true, false);
        let tile = new(&shell, "hotspot");
        let hotspot = shell.hotspot();
        run_until(&event_loop, "the hotspot's profile", || {
            hotspot.configured.get()
        });
        // An action under way before the hotspot is on: "Turning on…" (busy && !enabled).
        hotspot.busy.set(true);
        assert_eq!(
            tile_state(&tile),
            ("Turning on…".into(), "wifi_tethering".into(), true, true)
        );
        hotspot.busy.set(false);

        // NetworkManager activating the profile: "Turning on…" too, and a tap turns it off.
        let listing = std::fs::read_to_string(dir.join("connections.txt"))
            .unwrap()
            .replace(
                &format!("{HOTSPOT}:802-11-wireless:no:"),
                &format!("{HOTSPOT}:802-11-wireless:yes:activating"),
            );
        std::fs::write(dir.join("connections.txt"), listing).unwrap();
        hotspot.refresh();
        run_until(&event_loop, "the hotspot activating", || {
            hotspot.activating.get()
        });
        assert_eq!(
            tile_state(&tile),
            ("Turning on…".into(), "wifi_tethering".into(), true, true)
        );
        tile.activate();
        run_until(&event_loop, "the stop", || {
            program_log(&dir, "nmcli").contains(&format!("connection down uuid {HOTSPOT}"))
        });

        // Wi-Fi off: unavailable, taps do nothing.
        shell.services.network.wifi_enabled.set(false);
        assert!(!tile.available.get());
        let before = program_log(&dir, "nmcli").len();
        tile.activate();
        run_for(&event_loop, Duration::from_millis(300));
        assert!(
            program_log(&dir, "nmcli")[before..]
                .iter()
                .all(|line| !line.starts_with("connection up")
                    && !line.starts_with("connection down"))
        );
    }

    #[test]
    fn watched_reaches_the_hotspot_and_the_dry_run_holds_the_real_program() {
        let event_loop = event_loop();
        let (shell, dir) = setup("hotspot-dry", true, true);
        let tile = new(&shell, "hotspot");
        let hotspot = shell.hotspot();
        tile.watchers.set(1);
        assert!(hotspot.watched.get());
        tile.watchers.set(0);
        assert!(!hotspot.watched.get());
        run_until(&event_loop, "the hotspot's profile", || {
            hotspot.configured.get()
        });
        // The stand-in runs in a dry run; nmcli itself would not.
        assert!(!tile.dry_run.get());
        tile.stand_in.set(false);
        assert!(tile.dry_run.get());
        tile.activate();
        run_for(&event_loop, Duration::from_millis(300));
        assert!(
            !program_log(&dir, "nmcli")
                .iter()
                .any(|line| line.starts_with("connection up"))
        );
        assert!(!hotspot.enabled.get());
    }

    #[test]
    fn offered_once_a_wifi_device_appears() {
        // NetworkManager's devices come after the shell starts: Hotspot.qml reads the access point device when the
        // Wi-Fi device appears (`onWifiDeviceChanged`).
        let event_loop = event_loop();
        let dir = test_dir("hotspot-later");
        let nmcli = fixture_nmcli(&dir);
        let shell = headless_with(|hooks| hooks.nmcli = Some(nmcli.clone()));
        shell.services.network.wifi_enabled.set(true);
        let tile = new(&shell, "hotspot");
        run_for(&event_loop, Duration::from_millis(200));
        assert!(!tile.shown.get());
        shell
            .services
            .network
            .devices
            .set(vec![wifi_device(vec![])]);
        run_until(&event_loop, "the access point device", || tile.shown.get());
        assert!(
            program_log(&dir, "nmcli")
                .iter()
                .any(|line| line.ends_with("device show"))
        );
    }
}
