// hyper-shell, no QML counterpart: Modules/Shade/Tiles, the quick settings tiles (phase P2). TileRegistry.qml loads
// each tile by its file name from TileCatalog.js; here `constructor` maps the catalogue's file names to the tiles'
// constructors, so the registry makes them the same way.
//
// This file is final (docs/SHELL.md, "Ownership"); every tile file is one owner's (docs/SHELL.md, "Ownership").

use std::rc::Rc;

use crate::context::Shell;

pub mod airplane_tile;
pub mod audio_device_details;
pub mod audio_input_tile;
pub mod audio_output_tile;
pub mod battery_saver_tile;
pub mod bluetooth_tile;
pub mod color_correction_details;
pub mod color_correction_tile;
pub mod color_inversion_tile;
pub mod color_picker_details;
pub mod color_picker_tile;
pub mod dark_theme_tile;
pub mod disk_usage_details;
pub mod disk_usage_tile;
pub mod dnd_tile;
pub mod extra_dim_tile;
pub mod flashlight_tile;
pub mod hotspot_details;
pub mod hotspot_tile;
pub mod internet_tile;
pub mod keep_awake_details;
pub mod keep_awake_tile;
pub mod mic_access_tile;
pub mod night_light_details;
pub mod night_light_tile;
pub mod printers_details;
pub mod printers_tile;
pub mod qs_details_host;
pub mod qs_tile_def;
pub mod rotation_tile;
pub mod screen_record_details;
pub mod screen_record_tile;
pub mod screenshot_details;
pub mod screenshot_tile;
pub mod tailscale_details;
pub mod tailscale_tile;
pub mod tile_registry;
pub mod vpn_details;
pub mod vpn_tile;
pub mod wifi_tile;

/// A tile's constructor: the tile's `QsTileDef` for the catalogue key.
#[allow(dead_code, reason = "used by tile_registry.rs")]
pub type TileConstructor = fn(&Shell, &str) -> Rc<qs_tile_def::QsTileDef>;

/// The constructor of a catalogue file (`TileCatalog.js`' `file`), `None` for a file this build has no tile for (the
/// registry logs `quick settings: the tile {key} failed to load: ...`, as for a QML file that fails).
#[allow(dead_code, reason = "used by tile_registry.rs")]
pub fn constructor(file: &str) -> Option<TileConstructor> {
    Some(match file {
        "InternetTile.qml" => internet_tile::new,
        "WifiTile.qml" => wifi_tile::new,
        "BluetoothTile.qml" => bluetooth_tile::new,
        "AirplaneTile.qml" => airplane_tile::new,
        "HotspotTile.qml" => hotspot_tile::new,
        "VpnTile.qml" => vpn_tile::new,
        "TailscaleTile.qml" => tailscale_tile::new,
        "DndTile.qml" => dnd_tile::new,
        "BatterySaverTile.qml" => battery_saver_tile::new,
        "FlashlightTile.qml" => flashlight_tile::new,
        "ScreenRecordTile.qml" => screen_record_tile::new,
        "ScreenshotTile.qml" => screenshot_tile::new,
        "ColorPickerTile.qml" => color_picker_tile::new,
        "PrintersTile.qml" => printers_tile::new,
        "DiskUsageTile.qml" => disk_usage_tile::new,
        "AudioOutputTile.qml" => audio_output_tile::new,
        "AudioInputTile.qml" => audio_input_tile::new,
        "DarkThemeTile.qml" => dark_theme_tile::new,
        "NightLightTile.qml" => night_light_tile::new,
        "RotationTile.qml" => rotation_tile::new,
        "ColorInversionTile.qml" => color_inversion_tile::new,
        "ColorCorrectionTile.qml" => color_correction_tile::new,
        "ExtraDimTile.qml" => extra_dim_tile::new,
        "KeepAwakeTile.qml" => keep_awake_tile::new,
        "MicAccessTile.qml" => mic_access_tile::new,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::shade::tiles::tile_catalog::TILES;

    #[test]
    fn every_catalogue_file_has_a_tile() {
        // tst_tile_catalog checks that every catalogue file is there; here every file has a constructor.
        for entry in TILES {
            assert!(
                super::constructor(entry.file).is_some(),
                "no tile for {}",
                entry.file
            );
        }
        assert!(super::constructor("NoSuchTile.qml").is_none());
    }
}
