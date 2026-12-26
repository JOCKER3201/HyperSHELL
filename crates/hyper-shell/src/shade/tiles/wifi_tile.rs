// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/WifiTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's WifiTile (qs/tiles/impl/wifi WifiTileDataInteractor and WifiTileMapper), beside Internet as AOSP has it:
// Wi-Fi's radio alone, never the wired connection. Off: the wifi_off icon and "Off"; connected: the network's name; on
// without a network: "On". Its details are Internet's network list (TileDetails, which QuickSettingsModel shows for
// this key too). Offered where there is a Wi-Fi device. Switching the radio changes the machine's state: the dry run
// only logs it.
//
// PORT: Quickshell.Networking is the `Network` adapter; the details are the marker (TileDetails shows the list).
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::{QsTileDef, marker_details};

/// The Wifi tile: its `QsTileDef`, bound as WifiTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let network = shell.services.network.clone();
    def.label.set("Wi-Fi".to_owned());
    {
        let network = network.clone();
        def.secondary.bind(move || {
            if !network.wifi_enabled.get() {
                return "Off".to_owned();
            }
            // `wifiNetwork?.name || "On"`
            network
                .wifi_network()
                .map(|wifi| wifi.name)
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "On".to_owned())
        });
    }
    {
        let network = network.clone();
        def.icon.bind(move || {
            if network.wifi_enabled.get() {
                "wifi"
            } else {
                "wifi_off"
            }
            .to_owned()
        });
    }
    {
        let network = network.clone();
        def.active.bind(move || network.wifi_enabled.get());
    }
    {
        let network = network.clone();
        def.shown.bind(move || network.wifi_device().is_some());
    }
    // A marker: the network list is TileDetails', which QuickSettingsContent shows for this key.
    def.set_details(marker_details());
    def.set_toggle(move || network.set_wifi_enabled(!network.wifi_enabled.get_untracked()));
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shade::tiles::internet_tile::test_support::{
        connected_wifi, headless, headless_with, tile_state, wifi, wifi_device, wired_device,
    };

    #[test]
    fn states_follow_the_radio() {
        // WifiTile.qml's bindings.
        let shell = headless();
        let network = shell.services.network.clone();
        let tile = new(&shell, "wifi");
        assert_eq!(tile.label.get(), "Wi-Fi");
        assert!(tile.has_details.get());
        // Offered only with a Wi-Fi device; a wired one does not count.
        assert!(!tile.shown.get());
        network.devices.set(vec![wired_device(true)]);
        assert!(!tile.shown.get());
        network.devices.set(vec![
            wired_device(true),
            wifi_device(vec![wifi("Cafe", false)]),
        ]);
        assert!(tile.shown.get());

        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "wifi_off".into(), false, true)
        );
        network.wifi_enabled.set(true);
        // On, not connected (the wired connection is never this tile's).
        assert_eq!(tile_state(&tile), ("On".into(), "wifi".into(), true, true));
        network.devices.set(vec![wifi_device(vec![
            wifi("Cafe", false),
            connected_wifi("Home"),
        ])]);
        assert_eq!(
            tile_state(&tile),
            ("Home".into(), "wifi".into(), true, true)
        );
        network
            .devices
            .set(vec![wifi_device(vec![connected_wifi("")])]);
        assert_eq!(tile_state(&tile), ("On".into(), "wifi".into(), true, true));
        // Off hides the network's name.
        network.wifi_enabled.set(false);
        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "wifi_off".into(), false, true)
        );
    }

    #[test]
    fn the_toggle_flips_the_radio_and_the_dry_run_holds_it() {
        let shell = headless();
        let network = shell.services.network.clone();
        network.devices.set(vec![wifi_device(vec![])]);
        let tile = new(&shell, "wifi");
        assert!(!tile.stand_in.get());
        tile.activate();
        assert_eq!(network.recorded(), vec!["wifi-enabled true"]);
        network.wifi_enabled.set(true);
        tile.activate();
        assert_eq!(network.recorded(), vec!["wifi-enabled false"]);

        let shell = headless_with(|hooks| hooks.dev_dryrun = true);
        let network = shell.services.network.clone();
        network.devices.set(vec![wifi_device(vec![])]);
        let tile = new(&shell, "wifi");
        assert!(tile.dry_run.get());
        tile.activate();
        assert!(network.recorded().is_empty());
    }
}
