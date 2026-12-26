// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/TileCatalog.js
//   tests/qml/tst_tile_catalog.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: a category is a `Category`, a tile's size a `TileSize`, a layout's entry a `TileSpec`; the saved values read
// from the settings (a JS object, an array, a sequence object with a length) are `serde_json::Value`s, read as
// `Array.from` reads them; `known` is a list of keys, `None` where JS passes `null`; the catalogue's `file` is the
// QML file in `Modules/Shade/Tiles/`, which docs/PORT-MAP.md maps to the module of the Rust shell: the test of the
// files' existence (`every_tile_file_exists`) checks the map instead of loading QML.

use serde::Serialize;
use serde_json::Value;

// The catalogue of quick settings tiles: every tile the shell knows, by its AOSP tile spec where AOSP has the tile
// (res/values/config.xml quick_settings_tiles_stock, the TILE_SPEC constants of the tiles' Dagger modules) and its
// edit-mode category (qs/shared/model/TileCategory.kt, as the modules assign them; Screen record is in Utilities here,
// with the other capture tiles, Screenshot and Color picker, where AOSP has it in DISPLAY), with the file that
// implements it. Pure data and functions; the labels are in the tile files (qsTr) and the category labels in
// QsEditPanel.qml.

/// An edit-mode category, in TileCategory's enum order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Connectivity,
    Utilities,
    Display,
    Privacy,
}

impl Category {
    /// "connectivity", "utilities", "display" or "privacy".
    pub fn id(self) -> &'static str {
        match self {
            Self::Connectivity => "connectivity",
            Self::Utilities => "utilities",
            Self::Display => "display",
            Self::Privacy => "privacy",
        }
    }

    /// A Material Symbols ligature (QsEditPanel draws it).
    pub fn icon(self) -> &'static str {
        match self {
            Self::Connectivity => "hub",
            Self::Utilities => "build",
            Self::Display => "display_settings",
            Self::Privacy => "lock",
        }
    }
}

// TileCategory, in its enum order; icons are Material Symbols ligatures (QsEditPanel draws them).
pub const CATEGORIES: [Category; 4] = [
    Category::Connectivity,
    Category::Utilities,
    Category::Display,
    Category::Privacy,
];

/// A tile of the catalogue: its key, its category and the QML file in this directory that implements it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileEntry {
    pub key: &'static str,
    pub category: Category,
    pub file: &'static str,
}

const fn tile(key: &'static str, category: Category, file: &'static str) -> TileEntry {
    TileEntry {
        key,
        category,
        file,
    }
}

// Every tile: key, category, the file in this directory. The order within a category is the library's order.
pub const TILES: [TileEntry; 25] = [
    tile("internet", Category::Connectivity, "InternetTile.qml"),
    tile("wifi", Category::Connectivity, "WifiTile.qml"),
    tile("bt", Category::Connectivity, "BluetoothTile.qml"),
    tile("airplane", Category::Connectivity, "AirplaneTile.qml"),
    tile("hotspot", Category::Connectivity, "HotspotTile.qml"),
    tile("vpn", Category::Connectivity, "VpnTile.qml"),
    tile("tailscale", Category::Connectivity, "TailscaleTile.qml"),
    tile("dnd", Category::Utilities, "DndTile.qml"),
    tile("battery", Category::Utilities, "BatterySaverTile.qml"),
    tile("flashlight", Category::Utilities, "FlashlightTile.qml"),
    tile("screenrecord", Category::Utilities, "ScreenRecordTile.qml"),
    tile("screenshot", Category::Utilities, "ScreenshotTile.qml"),
    tile("colorpicker", Category::Utilities, "ColorPickerTile.qml"),
    tile("printers", Category::Utilities, "PrintersTile.qml"),
    tile("diskusage", Category::Utilities, "DiskUsageTile.qml"),
    tile("audio_output", Category::Utilities, "AudioOutputTile.qml"),
    tile("audio_input", Category::Utilities, "AudioInputTile.qml"),
    tile("dark", Category::Display, "DarkThemeTile.qml"),
    tile("night", Category::Display, "NightLightTile.qml"),
    tile("rotation", Category::Display, "RotationTile.qml"),
    tile("inversion", Category::Display, "ColorInversionTile.qml"),
    tile(
        "color_correction",
        Category::Display,
        "ColorCorrectionTile.qml",
    ),
    tile("reduce_brightness", Category::Display, "ExtraDimTile.qml"),
    tile("keep_awake", Category::Display, "KeepAwakeTile.qml"),
    tile("mictoggle", Category::Privacy, "MicAccessTile.qml"),
];

// quick_settings_tiles_default without the tiles that have no Linux counterpart (cast, wallet, alarm, controls),
// then the tiles hyper-shell had before the catalogue that are not in it (dark).
pub const DEFAULT_ORDER: [&str; 9] = [
    "internet",
    "bt",
    "dnd",
    "flashlight",
    "airplane",
    "rotation",
    "screenrecord",
    "battery",
    "dark",
];
// DefaultLargeTilesRepository.kt (internet, bt, dnd, cast): large by default.
pub const LARGE_DEFAULTS: [&str; 3] = ["internet", "bt", "dnd"];
pub const VERSION: u32 = 1;

/// A tile's size: a large one (the label beside the icon) or a small one (the icon alone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TileSize {
    Small,
    Large,
}

/// One tile of a layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TileSpec {
    pub key: String,
    pub size: TileSize,
}

/// A layout of the tiles: the saved value made whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Layout {
    pub version: u32,
    pub tiles: Vec<TileSpec>,
}

pub fn entry(key: &str) -> Option<&'static TileEntry> {
    TILES.iter().find(|tile| tile.key == key)
}

pub fn keys() -> Vec<&'static str> {
    TILES.iter().map(|tile| tile.key).collect()
}

pub fn category_of(key: &str) -> Category {
    entry(key).map_or(Category::Utilities, |tile| tile.category)
}

pub fn default_size(key: &str) -> TileSize {
    if LARGE_DEFAULTS.contains(&key) {
        TileSize::Large
    } else {
        TileSize::Small
    }
}

// The default layout for the tiles known here (`known`: the keys the registry could make; the grid leaves out the ones
// not shown): the default tiles in AOSP's order, then nothing else (the rest waits in the library).
pub fn default_layout(known: &[&str]) -> Layout {
    Layout {
        version: VERSION,
        tiles: DEFAULT_ORDER
            .iter()
            .filter(|key| known.contains(key))
            .map(|key| TileSpec {
                key: key.to_string(),
                size: default_size(key),
            })
            .collect(),
    }
}

// Whether a saved value is a layout the user has (an edit writes one); anything else means the default. A list read
// back from settings.json is the JsonAdapter's sequence, not an Array: anything with a length counts.
pub fn is_customized(saved: Option<&Value>) -> bool {
    match saved.and_then(|saved| saved.get("tiles")) {
        Some(Value::Array(_)) => true,
        Some(Value::Object(map)) => map.get("length").is_some_and(Value::is_number),
        _ => false,
    }
}

// `Array.from(value)`: an array's items, a string's characters, an array-like's items by index; undefined entries are
// null.
fn array_from(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items.clone(),
        Some(Value::String(text)) => text
            .chars()
            .map(|character| Value::String(character.to_string()))
            .collect(),
        Some(Value::Object(map)) => {
            // `ToLength` of the `length` property: `Number(length)`, truncated, at least 0.
            let length = map
                .get("length")
                .map(crate::js::to_number)
                .filter(|length| length.is_finite() && *length > 0.0)
                .map_or(0, |length| length.floor() as usize);
            (0..length)
                .map(|index| map.get(&index.to_string()).cloned().unwrap_or(Value::Null))
                .collect()
        }
        _ => Vec::new(),
    }
}

// `typeof item === "string" ? item : item?.key`, when it is a string.
fn key_of(item: &Value) -> Option<&str> {
    match item {
        Value::String(key) => Some(key),
        other => other.get("key").and_then(Value::as_str),
    }
}

// `item?.size`, when it is "large" or "small".
fn saved_size(item: &Value) -> Option<TileSize> {
    match item.get("size").and_then(Value::as_str) {
        Some("large") => Some(TileSize::Large),
        Some("small") => Some(TileSize::Small),
        _ => None,
    }
}

// A saved layout made whole: unknown keys (not in `known`; with `known` null, any key is kept, as a layout is saved)
// and repeats dropped, sizes "small" or "large" (the default size for a missing or unknown one), the version set.
// Returns a new object; the argument is left as it was.
pub fn normalize(saved: Option<&Value>, known: Option<&[&str]>) -> Layout {
    let mut seen: Vec<String> = Vec::new();
    let mut tiles = Vec::new();
    for item in array_from(saved.and_then(|saved| saved.get("tiles"))) {
        let Some(key) = key_of(&item) else {
            continue;
        };
        if key.is_empty()
            || known.is_some_and(|known| !known.contains(&key))
            || seen.iter().any(|seen| seen == key)
        {
            continue;
        }
        seen.push(key.to_string());
        tiles.push(TileSpec {
            key: key.to_string(),
            size: saved_size(&item).unwrap_or_else(|| default_size(key)),
        });
    }
    Layout {
        version: VERSION,
        tiles,
    }
}

// The layout the grid shows: the saved one when there is one, else the default.
pub fn resolve_layout(saved: Option<&Value>, known: &[&str]) -> Layout {
    if is_customized(saved) {
        normalize(saved, Some(known))
    } else {
        default_layout(known)
    }
}

/// The tiles of one category that are not in a layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryGroup {
    pub category: Category,
    pub keys: Vec<&'static str>,
}

// The tiles not in a layout, grouped by category in CATEGORIES order: [{category, keys}], categories without a tile
// left out. `keys` keeps the catalogue's order; QsEditPanel sorts by label as AOSP's groupAndSort does.
pub fn library(layout: &Layout, known: &[&str]) -> Vec<LibraryGroup> {
    CATEGORIES
        .iter()
        .map(|category| LibraryGroup {
            category: *category,
            keys: TILES
                .iter()
                .filter(|tile| {
                    tile.category == *category
                        && known.contains(&tile.key)
                        && !layout.tiles.iter().any(|placed| placed.key == tile.key)
                })
                .map(|tile| tile.key)
                .collect(),
        })
        .filter(|group| !group.keys.is_empty())
        .collect()
}

// The layout to save after an edit: `shown`, the edited list of the tiles shown ([{key, size}] in order), with the
// entries of `previous` (the layout saved before, in order) whose tile is not shown (not in `shownKeys`: not available
// now, or a key this shell does not know or could not load) put back where they were: each right after the entry
// that came before it in `previous` (wherever the edit moved that one), at the start when none did. Tiles the edit
// removed (shown before, not in `shown`) stay removed. Returns a new list.
pub fn merge_hidden(
    previous: Option<&Value>,
    shown: &[TileSpec],
    shown_keys: &[&str],
) -> Vec<TileSpec> {
    let mut result: Vec<TileSpec> = shown.to_vec();
    let mut anchor: Option<String> = None;
    for item in array_from(previous) {
        let Some(key) = key_of(&item).filter(|key| !key.is_empty()) else {
            continue;
        };
        let has = result.iter().any(|entry| entry.key == key);
        if !shown_keys.contains(&key) && !has {
            let at = anchor.as_ref().map_or(0, |anchor| {
                result
                    .iter()
                    .position(|entry| &entry.key == anchor)
                    .map_or(0, |index| index + 1)
            });
            result.insert(
                at,
                TileSpec {
                    key: key.to_string(),
                    size: saved_size(&item).unwrap_or_else(|| default_size(key)),
                },
            );
            anchor = Some(key.to_string());
        } else if has {
            anchor = Some(key.to_string());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super as catalog;
    use super::{Category, Layout, TileSize, TileSpec};
    use serde_json::{Value, json};

    // The catalogue of quick settings tiles: AOSP's default layout, a saved layout made whole, the library by
    // category.

    fn spec(key: &str, size: TileSize) -> TileSpec {
        TileSpec {
            key: key.to_string(),
            size,
        }
    }

    fn keys_of(tiles: &[TileSpec]) -> Vec<&str> {
        tiles.iter().map(|tile| tile.key.as_str()).collect()
    }

    #[test]
    fn keys_are_unique_and_categorized() {
        let mut seen: Vec<&str> = Vec::new();
        for tile in &catalog::TILES {
            assert!(!seen.contains(&tile.key), "{} twice", tile.key);
            seen.push(tile.key);
            assert!(catalog::CATEGORIES.contains(&tile.category), "{}", tile.key);
            // `/^[A-Z][A-Za-z]*Tile\.qml$/`
            let stem = tile.file.strip_suffix("Tile.qml");
            assert!(
                stem.is_some_and(|stem| {
                    stem.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && stem.chars().all(|c| c.is_ascii_alphabetic())
                }),
                "{}",
                tile.file
            );
        }
        let ids: Vec<&str> = catalog::CATEGORIES.iter().map(|c| c.id()).collect();
        assert_eq!(ids, ["connectivity", "utilities", "display", "privacy"]);
        assert_eq!(Category::Connectivity.icon(), "hub");
    }

    // quick_settings_tiles_default without cast, wallet, alarm and controls, then dark; large: internet, bt, dnd.
    #[test]
    fn default_layout_follows_aosp() {
        let layout = catalog::default_layout(&catalog::keys());
        assert_eq!(layout.version, 1);
        assert_eq!(
            keys_of(&layout.tiles),
            [
                "internet",
                "bt",
                "dnd",
                "flashlight",
                "airplane",
                "rotation",
                "screenrecord",
                "battery",
                "dark"
            ]
        );
        let large: Vec<&str> = layout
            .tiles
            .iter()
            .filter(|tile| tile.size == TileSize::Large)
            .map(|tile| tile.key.as_str())
            .collect();
        assert_eq!(large, ["internet", "bt", "dnd"]);
    }

    // Only the tiles the registry could make.
    #[test]
    fn default_layout_skips_unknown_tiles() {
        let layout =
            catalog::default_layout(&["internet", "bt", "dnd", "rotation", "battery", "dark"]);
        assert_eq!(
            keys_of(&layout.tiles),
            ["internet", "bt", "dnd", "rotation", "battery", "dark"]
        );
    }

    #[test]
    fn is_customized() {
        assert!(!catalog::is_customized(Some(&json!({}))));
        assert!(!catalog::is_customized(None));
        assert!(!catalog::is_customized(Some(
            &json!({ "tiles": "internet" })
        )));
        assert!(catalog::is_customized(Some(&json!({ "tiles": [] }))));
        // A list read back from settings.json is a sequence object with a length, not an Array.
        let sequence = json!({ "length": 1, "0": { "key": "dnd", "size": "large" } });
        assert!(catalog::is_customized(Some(&json!({ "tiles": sequence }))));
        assert_eq!(
            catalog::normalize(Some(&json!({ "tiles": sequence })), Some(&catalog::keys())).tiles,
            [spec("dnd", TileSize::Large)]
        );
    }

    #[test]
    fn normalize_drops_unknown_and_repeats() {
        let saved = json!({ "tiles": [
            { "key": "dnd", "size": "small" }, { "key": "nope" }, "wifi", { "key": "dnd" },
            { "key": "internet", "size": "huge" }, { "size": "large" }, null
        ] });
        let layout = catalog::normalize(Some(&saved), Some(&catalog::keys()));
        assert_eq!(
            layout,
            Layout {
                version: 1,
                tiles: vec![
                    spec("dnd", TileSize::Small),
                    spec("wifi", TileSize::Small),
                    spec("internet", TileSize::Large)
                ]
            }
        );
        // The argument is left as it was.
        assert_eq!(saved["tiles"].as_array().unwrap().len(), 7);
    }

    #[test]
    fn resolve_layout() {
        let all = catalog::keys();
        assert_eq!(
            catalog::resolve_layout(Some(&json!({})), &all).tiles.len(),
            9
        );
        assert_eq!(
            catalog::resolve_layout(Some(&json!({ "tiles": [] })), &all)
                .tiles
                .len(),
            0
        );
        assert_eq!(
            catalog::resolve_layout(
                Some(&json!({ "tiles": [{ "key": "vpn", "size": "large" }] })),
                &all
            )
            .tiles,
            [spec("vpn", TileSize::Large)]
        );
    }

    #[test]
    fn library_groups_the_rest_by_category() {
        let all = catalog::keys();
        let layout = catalog::default_layout(&all);
        let library = catalog::library(&layout, &all);
        let categories: Vec<&str> = library.iter().map(|group| group.category.id()).collect();
        assert_eq!(
            categories,
            ["connectivity", "utilities", "display", "privacy"]
        );
        assert_eq!(library[0].keys, ["wifi", "hotspot", "vpn", "tailscale"]);
        assert_eq!(library[3].keys, ["mictoggle"]);
        // A category with nothing left is left out.
        let empty = Layout {
            version: 1,
            tiles: Vec::new(),
        };
        let few = catalog::library(&empty, &["internet", "dark"]);
        let categories: Vec<&str> = few.iter().map(|group| group.category.id()).collect();
        assert_eq!(categories, ["connectivity", "display"]);
    }

    #[test]
    fn defaults() {
        assert_eq!(catalog::default_size("internet"), TileSize::Large);
        assert_eq!(catalog::default_size("dark"), TileSize::Small);
        assert_eq!(catalog::category_of("night"), Category::Display);
        assert_eq!(catalog::category_of("unknown"), Category::Utilities);
        assert_eq!(catalog::entry("nope"), None);
    }

    // Every catalogue entry names a file that is there (the registry warns about any tile that fails to load; this
    // catches a mistyped or renamed file before the shell runs). The QML shell loads the file; here the port map
    // names every QML file of the shell it is ported from, so that is where the file has to be.
    #[test]
    fn every_tile_file_exists() {
        let map = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/PORT-MAP.md"
        ))
        .unwrap();
        for tile in &catalog::TILES {
            let listed = format!("`Modules/Shade/Tiles/{}`", tile.file);
            assert!(
                map.contains(&listed),
                "{}: {} is not in the port map",
                tile.key,
                tile.file
            );
        }
    }

    #[test]
    fn normalize_without_known_keeps_every_key() {
        let saved = json!({ "tiles": [
            { "key": "future_tile", "size": "large" }, "dnd", { "key": "dnd" }, { "key": "" }
        ] });
        assert_eq!(
            catalog::normalize(Some(&saved), None).tiles,
            [
                spec("future_tile", TileSize::Large),
                spec("dnd", TileSize::Large)
            ]
        );
    }

    fn as_value(tiles: &[TileSpec]) -> Value {
        serde_json::to_value(tiles).unwrap()
    }

    // The tiles not shown keep their place after the entry before them; removed tiles stay removed.
    #[test]
    fn merge_hidden() {
        let all = catalog::keys();
        let previous = catalog::default_layout(&all).tiles;
        let shown_keys: Vec<&str> = all
            .iter()
            .copied()
            .filter(|key| *key != "flashlight" && *key != "rotation")
            .collect();
        let mut shown: Vec<TileSpec> = previous
            .iter()
            .filter(|entry| shown_keys.contains(&entry.key.as_str()))
            .cloned()
            .collect();
        shown.push(spec("wifi", TileSize::Small));
        assert_eq!(
            keys_of(&catalog::merge_hidden(
                Some(&as_value(&previous)),
                &shown,
                &shown_keys
            )),
            [
                "internet",
                "bt",
                "dnd",
                "flashlight",
                "airplane",
                "rotation",
                "screenrecord",
                "battery",
                "dark",
                "wifi"
            ]
        );
        // dnd moved to the end: flashlight follows it; airplane removed: rotation follows the flashlight.
        let edited = [
            spec("internet", TileSize::Large),
            spec("bt", TileSize::Large),
            spec("screenrecord", TileSize::Small),
            spec("battery", TileSize::Small),
            spec("dark", TileSize::Small),
            spec("dnd", TileSize::Large),
        ];
        assert_eq!(
            keys_of(&catalog::merge_hidden(
                Some(&as_value(&previous)),
                &edited,
                &shown_keys
            )),
            [
                "internet",
                "bt",
                "screenrecord",
                "battery",
                "dark",
                "dnd",
                "flashlight",
                "rotation"
            ]
        );
        // Hidden entries at the start stay at the start, in their order, with their sizes; unknown keys are kept.
        let head = [
            spec("audio_output", TileSize::Large),
            spec("gone", TileSize::Small),
            spec("dnd", TileSize::Small),
        ];
        assert_eq!(
            catalog::merge_hidden(
                Some(&as_value(&head)),
                &[spec("dnd", TileSize::Small)],
                &["dnd"]
            ),
            head
        );
        // A sequence read back from settings.json works as a list.
        let sequence = json!({ "length": 2, "0": { "key": "vpn", "size": "small" }, "1": { "key": "dnd", "size": "large" } });
        assert_eq!(
            keys_of(&catalog::merge_hidden(
                Some(&sequence),
                &[spec("dnd", TileSize::Large)],
                &["dnd"]
            )),
            ["vpn", "dnd"]
        );
        assert_eq!(catalog::merge_hidden(Some(&json!([])), &[], &[]), []);
    }
}
