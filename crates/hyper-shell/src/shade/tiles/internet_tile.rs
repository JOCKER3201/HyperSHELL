// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/InternetTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's InternetTile (qs/tiles/InternetTileNewImpl.kt): the wired connection, else the Wi-Fi network, with Wi-Fi's
// switch on its icon and the networks in its details (TileDetails, kind "wifi"; QuickSettingsModel maps this key to
// it). Always offered; unavailable without a Wi-Fi or a connected wired device.
//
// PORT: Quickshell.Networking is the `Network` adapter; the details are the marker (TileDetails shows the list).
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::{QsTileDef, marker_details};

/// What the network tiles' unit tests share (the network files' fixtures).
#[cfg(test)]
pub(crate) mod test_support;

/// The Internet tile: its `QsTileDef`, bound as InternetTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let network = shell.services.network.clone();
    def.label.set("Internet".to_owned());
    {
        let network = network.clone();
        def.secondary.bind(move || {
            if network.wired_device().is_some() {
                return "Ethernet".to_owned();
            }
            if !network.wifi_enabled.get() {
                return "Off".to_owned();
            }
            // `wifiNetwork?.name || (wifiDevice ? "Not connected" : "Unavailable")`
            match network.wifi_network() {
                Some(wifi) if !wifi.name.is_empty() => wifi.name,
                _ if network.wifi_device().is_some() => "Not connected".to_owned(),
                _ => "Unavailable".to_owned(),
            }
        });
    }
    {
        let network = network.clone();
        def.icon.bind(move || {
            if network.wired_device().is_some() {
                "lan"
            } else if !network.wifi_enabled.get() {
                "signal_wifi_off"
            } else if network.wifi_network().is_some() {
                "signal_wifi_4_bar"
            } else {
                "signal_wifi_0_bar"
            }
            .to_owned()
        });
    }
    {
        let network = network.clone();
        def.active.bind(move || {
            network.wired_device().is_some()
                || (network.wifi_enabled.get() && network.wifi_network().is_some())
        });
    }
    {
        let network = network.clone();
        def.available
            .bind(move || network.wifi_device().is_some() || network.wired_device().is_some());
    }
    // A marker: the Wi-Fi list is TileDetails', which QuickSettingsContent shows for this key.
    def.set_details(marker_details());
    def.set_toggle(move || network.set_wifi_enabled(!network.wifi_enabled.get_untracked()));
    def
}

#[cfg(test)]
mod tests {
    use super::test_support::{
        connected_wifi, headless, headless_with, tile_state, wifi_device, wired_device,
    };
    use super::*;

    #[test]
    fn states_follow_the_network() {
        // InternetTile.qml's bindings, case by case.
        let shell = headless();
        let network = shell.services.network.clone();
        let tile = new(&shell, "internet");
        assert_eq!(tile.key, "internet");
        assert_eq!(tile.label.get(), "Internet");
        assert!(tile.has_details.get());
        assert!(tile.shown.get());

        // No device at all, Wi-Fi off.
        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "signal_wifi_off".into(), false, false)
        );

        // Wi-Fi off with a Wi-Fi device: still "Off", but available.
        network.devices.set(vec![wifi_device(vec![])]);
        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "signal_wifi_off".into(), false, true)
        );

        // Wi-Fi on, not connected.
        network.wifi_enabled.set(true);
        assert_eq!(
            tile_state(&tile),
            (
                "Not connected".into(),
                "signal_wifi_0_bar".into(),
                false,
                true
            )
        );

        // Connected to "Home".
        network
            .devices
            .set(vec![wifi_device(vec![connected_wifi("Home")])]);
        assert_eq!(
            tile_state(&tile),
            ("Home".into(), "signal_wifi_4_bar".into(), true, true)
        );

        // A network without a name: `name || ...` falls back to "Not connected", the icon still says connected.
        network
            .devices
            .set(vec![wifi_device(vec![connected_wifi("")])]);
        assert_eq!(
            tile_state(&tile),
            (
                "Not connected".into(),
                "signal_wifi_4_bar".into(),
                true,
                true
            )
        );

        // A connected wired device wins, whatever Wi-Fi does.
        network.devices.set(vec![
            wired_device(true),
            wifi_device(vec![connected_wifi("Home")]),
        ]);
        assert_eq!(
            tile_state(&tile),
            ("Ethernet".into(), "lan".into(), true, true)
        );
        network.wifi_enabled.set(false);
        assert_eq!(
            tile_state(&tile),
            ("Ethernet".into(), "lan".into(), true, true)
        );

        // A wired device that is not connected counts as none; Wi-Fi on without a Wi-Fi device: "Unavailable".
        network.wifi_enabled.set(true);
        network.devices.set(vec![wired_device(false)]);
        assert_eq!(
            tile_state(&tile),
            (
                "Unavailable".into(),
                "signal_wifi_0_bar".into(),
                false,
                false
            )
        );
    }

    #[test]
    fn the_toggle_flips_wifi() {
        let shell = headless();
        let network = shell.services.network.clone();
        network.devices.set(vec![wifi_device(vec![])]);
        let tile = new(&shell, "internet");
        tile.activate();
        assert_eq!(network.recorded(), vec!["wifi-enabled true"]);
        network.wifi_enabled.set(true);
        tile.activate();
        assert_eq!(network.recorded(), vec!["wifi-enabled false"]);
        // Unavailable: a tap does nothing.
        network.devices.set(Vec::new());
        tile.activate();
        assert!(network.recorded().is_empty());
    }

    #[test]
    fn the_dry_run_only_logs() {
        let shell = headless_with(|hooks| hooks.dev_dryrun = true);
        let network = shell.services.network.clone();
        network.devices.set(vec![wifi_device(vec![])]);
        let tile = new(&shell, "internet");
        assert!(tile.dry_run.get());
        tile.activate();
        assert!(network.recorded().is_empty());
    }
}
