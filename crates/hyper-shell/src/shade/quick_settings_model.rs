// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QuickSettingsModel.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the services are the adapters (`Network`, `Bluetooth`, `Audio`, `Mpris`); `legacy(entry)` returns a `TileView`
// (the JS object QsTileGrid and QsTile draw); the model makes the edit state (`edit_state`, the QML singleton
// QsEditState, which registers the model) and the brightness (`Brightness`, p2-shade's file). The saved layout is the
// key `quick-settings` (JSON text): text that is empty or not JSON reads as `{}` (`Settings.quickSettings ?? {}`).
// `PwObjectTracker` has no counterpart: the Audio adapter keeps every node's volume and mute up to date.
//
// Owner: p2-quick-settings.

#[cfg(test)]
pub(crate) mod test_support;

use std::rc::Rc;

use hyper_shell_logic::shade::tiles::tile_catalog::{self as catalog, Layout, TileSize, TileSpec};
use hypertk::Memo;
use serde_json::Value;

use crate::context::Shell;
use crate::core::settings::Settings;
use crate::services::audio::AudioNode;
use crate::services::bluetooth::BluetoothAdapter;
use crate::services::mpris::MediaPlayer;
use crate::services::network::{NetworkDevice, WifiNetwork};
use crate::shade::brightness::Brightness;
use crate::shade::qs_edit_state::QsEditState;
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::shade::tiles::tile_registry::TileRegistry;

/// `cloned!(a, b => expr)`: `expr` with clones of the named handles moved into it (the quick settings files bind many
/// props to closures over shared handles).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}
pub(crate) use cloned;

/// A tile as QsTileGrid and QsTile draw it (`legacy(entry)`): the def's state at the time, the span and the details
/// name; `def` is the tile itself (`toggle` is `def.activate()`).
#[derive(Clone)]
pub struct TileView {
    pub key: String,
    pub label: String,
    pub secondary: String,
    pub icon: String,
    pub outline: bool,
    pub active: bool,
    pub available: bool,
    pub toggles: bool,
    pub tap_opens_details: bool,
    /// Columns taken: 2 for a large tile, 1 for a small one.
    pub span: usize,
    /// The details a click opens (`detailsName(key)`), "" for none.
    pub details: String,
    pub def: Rc<QsTileDef>,
}

impl PartialEq for TileView {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.label == other.label
            && self.secondary == other.secondary
            && self.icon == other.icon
            && self.outline == other.outline
            && self.active == other.active
            && self.available == other.available
            && self.toggles == other.toggles
            && self.tap_opens_details == other.tap_opens_details
            && self.span == other.span
            && self.details == other.details
            && Rc::ptr_eq(&self.def, &other.def)
    }
}

impl std::fmt::Debug for TileView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TileView")
            .field("key", &self.key)
            .field("span", &self.span)
            .field("active", &self.active)
            .field("available", &self.available)
            .field("details", &self.details)
            .finish_non_exhaustive()
    }
}

impl TileView {
    /// `toggle`: `def.activate()`.
    pub fn toggle(&self) {
        self.def.activate();
    }
}

/// What quick settings show and change, shared by the shade on every screen.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QuickSettingsModel {
    /// `brightness`.
    pub brightness: Rc<Brightness>,
    /// `registry`.
    pub registry: Rc<TileRegistry>,
    /// QsEditState (the singleton; `model` is this).
    pub edit_state: Rc<QsEditState>,
    /// `wifiDevice`.
    pub wifi_device: Memo<Option<NetworkDevice>>,
    /// `wifiNetwork`.
    pub wifi_network: Memo<Option<WifiNetwork>>,
    /// `wifiEnabled`.
    pub wifi_enabled: Memo<bool>,
    /// `adapter`.
    pub adapter: Memo<Option<BluetoothAdapter>>,
    /// `bluetoothEnabled`.
    pub bluetooth_enabled: Memo<bool>,
    /// `sink`.
    pub sink: Memo<Option<AudioNode>>,
    /// `sinkReady`.
    pub sink_ready: Memo<bool>,
    /// `volume`.
    pub volume: Memo<f64>,
    /// `muted`.
    pub muted: Memo<bool>,
    /// `players`.
    pub players: Memo<Vec<MediaPlayer>>,
    /// `player`: one that is playing, else the first with a track.
    pub player: Memo<Option<MediaPlayer>>,
    /// `layout`: saved or the default.
    pub layout: Memo<Layout>,
    /// `shownKeys`.
    pub shown_keys: Memo<Vec<String>>,
    /// `shownEntries`.
    pub shown_entries: Memo<Vec<TileSpec>>,
    /// `tiles`.
    pub tiles: Memo<Vec<TileView>>,
    /// `watched`: a shade is open.
    pub watched: Memo<bool>,
    /// `watchedKeys`: comma-joined, "" while none (drives `registry.set_watched`).
    pub watched_keys: Memo<String>,
    shell: Shell,
    _watch: hypertk::Subscription,
}

/// `JSON.parse(JSON.stringify(Settings.quickSettings ?? {}))`: the saved text as a value, `{}` when it is empty or not
/// JSON.
fn saved_value(settings: &Settings) -> Value {
    settings
        .quick_settings
        .with(|text| serde_json::from_str::<Value>(text).ok())
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()))
}

fn str_keys(keys: &[String]) -> Vec<&str> {
    keys.iter().map(String::as_str).collect()
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QuickSettingsModel>>>` changes when the object does).
impl PartialEq for QuickSettingsModel {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QuickSettingsModel {
    /// Made once by the Shade module.
    pub fn new(shell: &Shell) -> Rc<QuickSettingsModel> {
        let registry = TileRegistry::new(shell);
        let brightness = Brightness::new(shell);
        Self::with_parts(shell, registry, brightness)
    }

    /// The model over a registry and a brightness made elsewhere (`new` makes them; tests give a registry of their
    /// own tiles).
    pub(crate) fn with_parts(
        shell: &Shell,
        registry: Rc<TileRegistry>,
        brightness: Rc<Brightness>,
    ) -> Rc<QuickSettingsModel> {
        let services = &shell.services;
        let edit_state = QsEditState::new(shell);

        let wifi_device = {
            let network = services.network.clone();
            Memo::new(move || network.wifi_device())
        };
        let wifi_network = {
            let wifi_device = wifi_device.clone();
            Memo::new(move || {
                wifi_device.with(|device| {
                    device.as_ref().and_then(|device| {
                        device
                            .networks
                            .iter()
                            .find(|network| network.connected)
                            .cloned()
                    })
                })
            })
        };
        let wifi_enabled = {
            let network = services.network.clone();
            Memo::new(move || network.wifi_enabled.get())
        };
        let adapter = {
            let bluetooth = services.bluetooth.clone();
            Memo::new(move || bluetooth.adapter.get())
        };
        let bluetooth_enabled = {
            let adapter = adapter.clone();
            Memo::new(move || adapter.with(|adapter| adapter.as_ref().is_some_and(|a| a.enabled)))
        };
        let sink = {
            let audio = services.audio.clone();
            Memo::new(move || audio.default_sink.get())
        };
        let sink_ready = {
            let sink = sink.clone();
            Memo::new(move || sink.with(|sink| sink.as_ref().is_some_and(|sink| sink.ready)))
        };
        let volume = {
            let sink = sink.clone();
            Memo::new(move || {
                sink.with(|sink| {
                    sink.as_ref()
                        .filter(|sink| sink.has_audio)
                        .map_or(0.0, |sink| sink.volume)
                })
            })
        };
        let muted = {
            let sink = sink.clone();
            Memo::new(move || {
                sink.with(|sink| {
                    sink.as_ref()
                        .filter(|sink| sink.has_audio)
                        .is_some_and(|sink| sink.muted)
                })
            })
        };
        let players = {
            let mpris = services.mpris.clone();
            Memo::new(move || mpris.players.get())
        };
        let player = {
            let players = players.clone();
            Memo::new(move || {
                players.with(|players| {
                    players
                        .iter()
                        .find(|player| player.is_playing())
                        .or_else(|| players.iter().find(|player| !player.track_title.is_empty()))
                        .cloned()
                })
            })
        };

        let layout = {
            let (settings, keys) = (shell.settings.clone(), registry.keys.clone());
            Memo::new(move || {
                let saved = saved_value(&settings);
                keys.with(|keys| catalog::resolve_layout(Some(&saved), &str_keys(keys)))
            })
        };
        let shown_keys = {
            let registry = registry.clone();
            Memo::new(move || {
                registry.keys.with(|keys| {
                    keys.iter()
                        .filter(|key| registry.def(key).is_some_and(|def| def.shown.get()))
                        .cloned()
                        .collect()
                })
            })
        };
        let shown_entries = {
            let (layout, shown_keys) = (layout.clone(), shown_keys.clone());
            Memo::new(move || {
                let shown: Vec<String> = shown_keys.get();
                layout.with(|layout| {
                    layout
                        .tiles
                        .iter()
                        .filter(|entry| shown.contains(&entry.key))
                        .cloned()
                        .collect::<Vec<TileSpec>>()
                })
            })
        };
        let watched = {
            let shell_state = shell.shell_state.clone();
            Memo::new(move || !shell_state.shade_screen.get().is_empty())
        };
        let watched_keys = {
            let (watched, edit_state, registry, layout, shade_control) = (
                watched.clone(),
                edit_state.clone(),
                registry.clone(),
                layout.clone(),
                shell.shade_control.clone(),
            );
            Memo::new(move || {
                if !watched.get() {
                    return String::new();
                }
                if edit_state.editing.get() {
                    return registry.keys.get().join(",");
                }
                let details = shade_control.details.get();
                let details_key = match details.as_str() {
                    "wifi" => "internet".to_owned(),
                    "bluetooth" => "bt".to_owned(),
                    _ => details,
                };
                layout.with(|layout| {
                    layout
                        .tiles
                        .iter()
                        .map(|entry| entry.key.clone())
                        .chain(std::iter::once(details_key))
                        .filter(|key| !key.is_empty())
                        .collect::<Vec<_>>()
                        .join(",")
                })
            })
        };
        let watch = {
            let registry = registry.clone();
            watched_keys.on_change(move |keys: &String| {
                let keys: Vec<String> = if keys.is_empty() {
                    Vec::new()
                } else {
                    keys.split(',').map(str::to_owned).collect()
                };
                registry.set_watched(&keys);
            })
        };

        let model = Rc::new_cyclic(|this: &std::rc::Weak<QuickSettingsModel>| {
            let tiles = {
                let (this, shown_entries) = (this.clone(), shown_entries.clone());
                Memo::new(move || {
                    let Some(model) = this.upgrade() else {
                        return Vec::new();
                    };
                    shown_entries.with(|entries| {
                        entries
                            .iter()
                            .filter_map(|entry| model.legacy(entry))
                            .collect()
                    })
                })
            };
            QuickSettingsModel {
                brightness,
                registry,
                edit_state: edit_state.clone(),
                wifi_device,
                wifi_network,
                wifi_enabled,
                adapter,
                bluetooth_enabled,
                sink,
                sink_ready,
                volume,
                muted,
                players,
                player,
                layout,
                shown_keys,
                shown_entries,
                tiles,
                watched,
                watched_keys,
                shell: shell.clone(),
                _watch: watch,
            }
        });
        // Component.onCompleted: QsEditState.model = root.
        edit_state.set_model(&model);
        model
    }

    /// `legacy(entry)`; tracked (reads the def's props).
    pub fn legacy(&self, entry: &TileSpec) -> Option<TileView> {
        let def = self.registry.def(&entry.key)?;
        Some(TileView {
            key: def.key.clone(),
            label: def.label.get(),
            secondary: def.secondary.get(),
            icon: def.icon.get(),
            outline: def.outline.get(),
            active: def.active.get(),
            available: def.available.get(),
            toggles: def.toggles.get(),
            tap_opens_details: def.tap_opens_details.get(),
            span: if entry.size == TileSize::Large { 2 } else { 1 },
            details: self.details_name(&def.key),
            def,
        })
    }

    /// `detailsName(key)`: "wifi" for Internet and Wi-Fi, "bluetooth" for Bluetooth, the key for another tile with
    /// details, "" for none.
    pub fn details_name(&self, key: &str) -> String {
        let Some(def) = self.registry.def(key) else {
            return String::new();
        };
        if !def.has_details.get() {
            return String::new();
        }
        match key {
            "internet" | "wifi" => "wifi".to_owned(),
            "bt" => "bluetooth".to_owned(),
            _ => key.to_owned(),
        }
    }

    /// `defForDetails(name)`.
    pub fn def_for_details(&self, name: &str) -> Option<Rc<QsTileDef>> {
        match name {
            "wifi" => self
                .registry
                .def("internet")
                .or_else(|| self.registry.def("wifi")),
            "bluetooth" => self.registry.def("bt"),
            _ => self.registry.def(name),
        }
    }

    /// `saveTiles(shown)`.
    pub fn save_tiles(&self, shown: &[TileSpec]) {
        let settings = &self.shell.settings;
        let saved = hypertk::untracked(|| saved_value(settings));
        let keys = self.registry.keys.get_untracked();
        let previous = if catalog::is_customized(Some(&saved)) {
            saved.get("tiles").cloned().unwrap_or(Value::Null)
        } else {
            serde_json::to_value(catalog::default_layout(&str_keys(&keys)).tiles)
                .unwrap_or(Value::Null)
        };
        let shown_keys = self.shown_keys.get_untracked();
        let merged = catalog::merge_hidden(Some(&previous), shown, &str_keys(&shown_keys));
        let tiles = serde_json::to_value(merged).unwrap_or(Value::Null);
        let mut object = serde_json::Map::new();
        object.insert("tiles".to_owned(), tiles);
        let layout = catalog::normalize(Some(&Value::Object(object)), None);
        let text = serde_json::to_string(&layout).unwrap_or_else(|_| "{}".to_owned());
        settings.quick_settings.set(text);
    }

    /// `resetLayout()`: the default tiles again (`quick-settings` = `{}`).
    pub fn reset_layout(&self) {
        self.shell.settings.quick_settings.set("{}".to_owned());
    }

    /// `setVolume(value)`.
    pub fn set_volume(&self, value: f64) {
        let Some(sink) = self.sink.get_untracked().filter(|sink| sink.has_audio) else {
            return;
        };
        let audio = &self.shell.services.audio;
        audio.set_muted(sink.id, false);
        audio.set_volume(sink.id, value.clamp(0.0, 1.0));
    }

    /// `toggleMute()`.
    pub fn toggle_mute(&self) {
        if let Some(sink) = self.sink.get_untracked().filter(|sink| sink.has_audio) {
            self.shell.services.audio.set_muted(sink.id, !sink.muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use hyper_shell_logic::shade::tiles::tile_catalog::{TileSize, TileSpec};
    use serde_json::{Value, json};

    use super::test_support::{keys, model, shell};
    use crate::services::audio::AudioNode;
    use crate::services::mpris::{MediaPlayer, PlaybackState};
    use crate::services::network::{DeviceType, NetworkDevice, WifiNetwork};

    fn spec(key: &str, size: TileSize) -> TileSpec {
        TileSpec {
            key: key.to_owned(),
            size,
        }
    }

    fn saved(shell: &crate::context::Shell) -> Value {
        serde_json::from_str(&shell.settings.quick_settings.get()).unwrap()
    }

    #[test]
    fn default_layout_and_saved_layout() {
        let shell = shell();
        let model = model(&shell);
        // No saved layout: AOSP's default order (TileCatalog.DEFAULT_ORDER), internet, bt and dnd large.
        assert_eq!(
            keys(&model.layout.get().tiles),
            "internet:L bt:L dnd:L flashlight airplane rotation screenrecord battery dark"
        );
        assert_eq!(model.shown_entries.get().len(), 9);
        // A saved layout: unknown and repeated keys dropped, a missing size the default.
        shell.settings.quick_settings.set(
            json!({"version": 1, "tiles": [{"key": "vpn", "size": "large"}, {"key": "gone"}, "bt", "vpn"]})
                .to_string(),
        );
        assert_eq!(keys(&model.layout.get().tiles), "vpn:L bt:L");
        // Text that is not JSON reads as `{}`: the default.
        shell.settings.quick_settings.set("not json".to_owned());
        assert_eq!(model.layout.get().tiles.len(), 9);
    }

    #[test]
    fn tiles_not_shown_are_left_out_but_kept() {
        let shell = shell();
        let model = model(&shell);
        let flashlight = model.registry.def("flashlight").unwrap();
        let rotation = model.registry.def("rotation").unwrap();
        flashlight.shown.set(false);
        rotation.shown.set(false);
        assert!(!model.shown_keys.get().contains(&"flashlight".to_owned()));
        assert_eq!(
            keys(&model.shown_entries.get()),
            "internet:L bt:L dnd:L airplane screenrecord battery dark"
        );
        assert_eq!(
            model
                .tiles
                .get()
                .iter()
                .map(|t| t.key.as_str())
                .collect::<Vec<_>>(),
            [
                "internet",
                "bt",
                "dnd",
                "airplane",
                "screenrecord",
                "battery",
                "dark"
            ]
        );
        // tst_tile_catalog's merge: dnd moved to the end, airplane removed; flashlight follows dnd, rotation the
        // flashlight.
        model.save_tiles(&[
            spec("internet", TileSize::Large),
            spec("bt", TileSize::Large),
            spec("screenrecord", TileSize::Small),
            spec("battery", TileSize::Small),
            spec("dark", TileSize::Small),
            spec("dnd", TileSize::Large),
        ]);
        let value = saved(&shell);
        assert_eq!(value["version"], json!(1));
        let saved_keys: Vec<&str> = value["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tile| tile["key"].as_str().unwrap())
            .collect();
        assert_eq!(
            saved_keys,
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
        assert_eq!(value["tiles"][5], json!({"key": "dnd", "size": "large"}));
        assert_eq!(
            value["tiles"][6],
            json!({"key": "flashlight", "size": "small"})
        );
        // The flashlight comes back where it was when its tile is shown again.
        flashlight.shown.set(true);
        assert_eq!(
            keys(&model.shown_entries.get()),
            "internet:L bt:L screenrecord battery dark dnd:L flashlight"
        );
        model.reset_layout();
        assert_eq!(shell.settings.quick_settings.get(), "{}");
        assert_eq!(model.layout.get().tiles.len(), 9);
    }

    #[test]
    fn legacy_views_and_details_names() {
        let shell = shell();
        let model = model(&shell);
        let view = model.legacy(&spec("bt", TileSize::Large)).unwrap();
        assert_eq!(view.label, "Bluetooth");
        assert_eq!(view.span, 2);
        assert_eq!(view.details, "bluetooth");
        assert_eq!(model.legacy(&spec("dnd", TileSize::Small)).unwrap().span, 1);
        assert!(model.legacy(&spec("nothing", TileSize::Small)).is_none());
        assert_eq!(model.details_name("internet"), "wifi");
        assert_eq!(model.details_name("wifi"), "wifi");
        assert_eq!(model.details_name("bt"), "bluetooth");
        assert_eq!(model.details_name("printers"), "printers");
        assert_eq!(model.details_name("dnd"), "");
        assert_eq!(model.details_name("nothing"), "");
        assert!(Rc::ptr_eq(
            &model.def_for_details("wifi").unwrap(),
            &model.registry.def("internet").unwrap()
        ));
        assert!(Rc::ptr_eq(
            &model.def_for_details("bluetooth").unwrap(),
            &model.registry.def("bt").unwrap()
        ));
        assert!(model.def_for_details("nothing").is_none());
        // A view follows its tile's state; its toggle is the tile's activate().
        let dnd = model.registry.def("dnd").unwrap();
        let before = model.tiles.get();
        view_toggle(&before, "dnd");
        assert!(dnd.active.get());
        assert!(model.tiles.get().iter().any(|t| t.key == "dnd" && t.active));
        dnd.available.set(false);
        view_toggle(&model.tiles.get(), "dnd");
        assert!(dnd.active.get(), "an unavailable tile does not toggle");
    }

    fn view_toggle(tiles: &[super::TileView], key: &str) {
        tiles.iter().find(|t| t.key == key).unwrap().toggle();
    }

    #[test]
    fn watched_keys_follow_the_shade() {
        let shell = shell();
        let model = model(&shell);
        let dnd = model.registry.def("dnd").unwrap();
        let vpn = model.registry.def("vpn").unwrap();
        let printers = model.registry.def("printers").unwrap();
        assert_eq!(model.watched_keys.get(), "");
        assert!(!dnd.watched.get());
        shell.shell_state.open_shade("HEADLESS-1", "quickSettings");
        assert!(model.watched.get());
        assert_eq!(
            model.watched_keys.get(),
            "internet,bt,dnd,flashlight,airplane,rotation,screenrecord,battery,dark"
        );
        assert!(dnd.watched.get());
        assert!(!vpn.watched.get());
        // The open details' tile is watched too; "wifi" names Internet's.
        shell.shade_control.details.set("printers".to_owned());
        assert!(printers.watched.get());
        shell.shade_control.details.set("wifi".to_owned());
        assert!(model.watched_keys.get().ends_with(",internet"));
        assert!(!printers.watched.get());
        // The edit mode's library watches every tile.
        model.edit_state.begin("HEADLESS-1");
        assert!(vpn.watched.get());
        model.edit_state.done();
        assert!(!vpn.watched.get());
        shell.shell_state.close_all();
        assert_eq!(model.watched_keys.get(), "");
        assert!(!dnd.watched.get());
    }

    #[test]
    fn services_as_the_qml_reads_them() {
        let shell = shell();
        let model = model(&shell);
        let services = &shell.services;
        assert!(model.wifi_device.get().is_none());
        services.network.devices.set(vec![
            NetworkDevice {
                id: "eth".into(),
                kind: DeviceType::Wired,
                ..NetworkDevice::default()
            },
            NetworkDevice {
                id: "wlan".into(),
                kind: DeviceType::Wifi,
                networks: vec![
                    WifiNetwork {
                        id: "61".into(),
                        name: "a".into(),
                        ..WifiNetwork::default()
                    },
                    WifiNetwork {
                        id: "62".into(),
                        name: "b".into(),
                        connected: true,
                        ..WifiNetwork::default()
                    },
                ],
                ..NetworkDevice::default()
            },
        ]);
        assert_eq!(model.wifi_device.get().unwrap().id, "wlan");
        assert_eq!(model.wifi_network.get().unwrap().name, "b");
        // The volume of the default sink; setVolume unmutes and clamps.
        services.audio.default_sink.set(Some(AudioNode {
            id: 42,
            has_audio: true,
            ready: true,
            volume: 0.4,
            muted: true,
            ..AudioNode::default()
        }));
        assert!(model.sink_ready.get());
        assert_eq!(model.volume.get(), 0.4);
        assert!(model.muted.get());
        model.set_volume(1.5);
        model.toggle_mute();
        assert_eq!(
            services.audio.recorded(),
            ["mute 42 false", "volume 42 1", "mute 42 false"]
        );
        // The player: one that plays, else the first with a track.
        let player = |id: &str, title: &str, state: PlaybackState| MediaPlayer {
            id: id.into(),
            track_title: title.into(),
            playback_state: state,
            ..MediaPlayer::default()
        };
        services.mpris.players.set(vec![
            player("a", "", PlaybackState::Stopped),
            player("b", "song", PlaybackState::Paused),
        ]);
        assert_eq!(model.player.get().unwrap().id, "b");
        services.mpris.players.set(vec![
            player("b", "song", PlaybackState::Paused),
            player("c", "", PlaybackState::Playing),
        ]);
        assert_eq!(model.player.get().unwrap().id, "c");
    }
}
