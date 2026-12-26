// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/BluetoothTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's BluetoothTile (qs/tiles/BluetoothTile.java): the adapter's switch on its icon, the connected device (or how
// many) as its state and the devices in its details (TileDetails, kind "bluetooth"; QuickSettingsModel maps this key to
// it). Unavailable without an adapter.
//
// PORT: Quickshell.Bluetooth is the `Bluetooth` adapter; the details are the marker (TileDetails shows the list).
// `qsTr("%n devices", "", n)` without a translation is "n devices".
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use hypertk::Memo;

use crate::context::Shell;
use crate::services::bluetooth::BluetoothDevice;
use crate::shade::tiles::qs_tile_def::{QsTileDef, marker_details};

/// The Bluetooth tile: its `QsTileDef`, bound as BluetoothTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let bluetooth = shell.services.bluetooth.clone();
    // `adapterOn`: `adapter?.enabled ?? false`.
    let adapter_on = {
        let bluetooth = bluetooth.clone();
        Memo::new(move || {
            bluetooth
                .adapter
                .with(|adapter| adapter.as_ref().is_some_and(|adapter| adapter.enabled))
        })
    };
    // `connectedDevices`: the default adapter's connected devices (none without an adapter).
    let connected_devices = {
        let bluetooth = bluetooth.clone();
        Memo::new(move || -> Vec<BluetoothDevice> {
            if bluetooth.adapter.with(Option::is_none) {
                return Vec::new();
            }
            bluetooth.devices.with(|devices| {
                devices
                    .iter()
                    .filter(|device| device.connected)
                    .cloned()
                    .collect()
            })
        })
    };
    def.label.set("Bluetooth".to_owned());
    {
        let (bluetooth, adapter_on, connected_devices) = (
            bluetooth.clone(),
            adapter_on.clone(),
            connected_devices.clone(),
        );
        def.secondary.bind(move || {
            if bluetooth.adapter.with(Option::is_none) {
                return "Unavailable".to_owned();
            }
            if !adapter_on.get() {
                return "Off".to_owned();
            }
            connected_devices.with(|devices| match devices.len() {
                0 => "On".to_owned(),
                1 if devices[0].name.is_empty() => "Connected".to_owned(),
                1 => devices[0].name.clone(),
                count => format!("{count} devices"),
            })
        });
    }
    {
        let (adapter_on, connected_devices) = (adapter_on.clone(), connected_devices.clone());
        def.icon.bind(move || {
            if !adapter_on.get() {
                "bluetooth_disabled"
            } else if connected_devices.with(|devices| !devices.is_empty()) {
                "bluetooth_connected"
            } else {
                "bluetooth"
            }
            .to_owned()
        });
    }
    {
        let adapter_on = adapter_on.clone();
        def.active.bind(move || adapter_on.get());
    }
    {
        let bluetooth = bluetooth.clone();
        def.available
            .bind(move || bluetooth.adapter.with(Option::is_some));
    }
    // A marker: the device list is TileDetails', which QuickSettingsContent shows for this key.
    def.set_details(marker_details());
    def.set_toggle(move || {
        if let Some(adapter) = bluetooth.adapter.get_untracked() {
            bluetooth.set_enabled(!adapter.enabled);
        }
    });
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shade::tiles::internet_tile::test_support::{
        adapter, bluetooth_device, headless, headless_with, tile_state,
    };

    #[test]
    fn states_follow_the_adapter() {
        // BluetoothTile.qml's bindings.
        let shell = headless();
        let bluetooth = shell.services.bluetooth.clone();
        let tile = new(&shell, "bluetooth");
        assert_eq!(tile.label.get(), "Bluetooth");
        assert!(tile.shown.get());
        assert!(tile.has_details.get());

        assert_eq!(
            tile_state(&tile),
            (
                "Unavailable".into(),
                "bluetooth_disabled".into(),
                false,
                false
            )
        );
        bluetooth.adapter.set(Some(adapter(false)));
        bluetooth
            .devices
            .set(vec![bluetooth_device("Headphones", true)]);
        // Off: the connected devices do not show.
        assert_eq!(
            tile_state(&tile),
            ("Off".into(), "bluetooth_disabled".into(), false, true)
        );
        bluetooth.adapter.set(Some(adapter(true)));
        assert_eq!(
            tile_state(&tile),
            (
                "Headphones".into(),
                "bluetooth_connected".into(),
                true,
                true
            )
        );
        bluetooth.devices.set(vec![bluetooth_device("", true)]);
        assert_eq!(
            tile_state(&tile),
            ("Connected".into(), "bluetooth_connected".into(), true, true)
        );
        bluetooth.devices.set(vec![
            bluetooth_device("Headphones", true),
            bluetooth_device("Mouse", false),
            bluetooth_device("Keyboard", true),
        ]);
        assert_eq!(
            tile_state(&tile),
            ("2 devices".into(), "bluetooth_connected".into(), true, true)
        );
        bluetooth
            .devices
            .set(vec![bluetooth_device("Mouse", false)]);
        assert_eq!(
            tile_state(&tile),
            ("On".into(), "bluetooth".into(), true, true)
        );
        // The adapter goes away.
        bluetooth.adapter.set(None);
        assert_eq!(
            tile_state(&tile),
            (
                "Unavailable".into(),
                "bluetooth_disabled".into(),
                false,
                false
            )
        );
    }

    #[test]
    fn the_toggle_switches_the_adapter() {
        let shell = headless();
        let bluetooth = shell.services.bluetooth.clone();
        let tile = new(&shell, "bluetooth");
        // Without an adapter the tile is unavailable: nothing happens.
        tile.activate();
        tile.toggle();
        assert!(bluetooth.recorded().is_empty());
        bluetooth.adapter.set(Some(adapter(true)));
        tile.activate();
        assert_eq!(bluetooth.recorded(), vec!["enabled false"]);
        bluetooth.adapter.set(Some(adapter(false)));
        tile.activate();
        assert_eq!(bluetooth.recorded(), vec!["enabled true"]);

        let shell = headless_with(|hooks| hooks.dev_dryrun = true);
        let bluetooth = shell.services.bluetooth.clone();
        bluetooth.adapter.set(Some(adapter(true)));
        let tile = new(&shell, "bluetooth");
        assert!(tile.dry_run.get());
        tile.activate();
        assert!(bluetooth.recorded().is_empty());
    }
}
