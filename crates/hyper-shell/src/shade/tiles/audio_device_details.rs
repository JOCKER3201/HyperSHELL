// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/AudioDeviceDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// The audio output and input tiles' details (DankMaterialShell's AudioOutputDetail and AudioInputDetail): the default
// device's volume on the shade's slider, then the devices of that direction (PipeWire's sinks or sources that are not
// application streams), the default one first and lit ("Active", the others "Available"); a tap makes a device the
// default (Pipewire.preferredDefaultAudioSink / Source). Both go through the tile's run(): they change the real audio,
// so the dry run only logs them. The tile tells the direction (`isInput`).
//
// PORT: the tile's `isInput` is the factory's parameter; Pipewire is the `Audio` adapter (its nodes keep their audio
// current, so no PwObjectTracker). QsDetailsHost always gives the tile and the profile, so the QML's Loaders that wait
// for them are the content itself; the slider's Loader (`active: currentAudio !== null`) is the slider, shown while the
// default device has its audio. A node is matched to the sorted list by its id (kept in the logic node's properties
// under a key PipeWire never sets). The `DetailsRow` component and the list are rows.rs' (screen_record_details.rs).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hyper_shell_logic::core::audio_devices;
use hyper_shell_logic::js;
use hyper_shell_logic::shade::shade_layout;
use hypertk::model::model_from_prop;
use hypertk::{Column, Delegate, HAlign, Item, ListView, Memo, Prop, Text, VAlign};

use crate::services::audio::{Audio, AudioNode};
use crate::shade::qs_slider::QsSlider;
use crate::shade::tiles::audio_output_tile::audio_of;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::shade::tiles::screen_record_details::rows::{
    DetailsRow, details_list, dp_of, row_height,
};
use crate::widgets::icon;

/// The property under which a logic node carries its node's id (a key outside PipeWire's dotted namespaces).
const ID_KEY: &str = "hyper-shell:id";

/// A row of the list: `{node, name, description, isDefault}` and the row's icon.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceEntry {
    pub node: AudioNode,
    /// `description`: `Audio.displayName(node)`.
    pub description: String,
    /// `isDefault`: the node is `current`.
    pub is_default: bool,
    /// `Audio.deviceIcon(node, isInput)`.
    pub icon: String,
}

/// `Audio.sortNodes(Audio.devices(nodes, isInput))` with the rows' texts.
pub fn device_entries(
    nodes: &[AudioNode],
    current: Option<&AudioNode>,
    is_input: bool,
) -> Vec<DeviceEntry> {
    let logic: Vec<audio_devices::Node> = nodes
        .iter()
        .map(|node| {
            let is_default = current.is_some_and(|current| current.id == node.id);
            let mut logic = node.to_logic(is_default);
            logic
                .properties
                .insert(ID_KEY.to_owned(), node.id.to_string());
            logic
        })
        .collect();
    let devices: Vec<audio_devices::Node> = audio_devices::devices(&logic, is_input)
        .into_iter()
        .cloned()
        .collect();
    audio_devices::sort_nodes(&devices)
        .into_iter()
        .filter_map(|sorted| {
            let id: u32 = sorted.properties.get(ID_KEY)?.parse().ok()?;
            let node = nodes.iter().find(|node| node.id == id)?.clone();
            let mut plain = sorted.clone();
            plain.properties.remove(ID_KEY);
            Some(DeviceEntry {
                description: audio_devices::display_name(Some(&plain)),
                is_default: sorted.is_default,
                icon: audio_devices::device_icon(Some(&plain), is_input).to_owned(),
                node,
            })
        })
        .collect()
}

/// The volume of the default output or input and the devices to choose from (DankMaterialShell's AudioOutputDetail
/// and AudioInputDetail).
#[allow(
    dead_code,
    reason = "the struct keeps the view's elements alive while it shows; `item` is read through `TileDetailsView`, the other members by the tests"
)]
pub struct AudioDeviceDetails {
    pub item: Item,
    pub args: DetailsArgs,
    /// `isInput`.
    pub is_input: bool,
    /// `current`: the default sink or source.
    pub current: Memo<Option<AudioNode>>,
    /// `nodes`: `audioDevices.sortNodes(audioDevices.devices(nodes, isInput))`.
    pub nodes: Memo<Vec<AudioNode>>,
    /// The rows (`nodes` with their texts).
    entries: Prop<Vec<DeviceEntry>>,
    audio: Rc<Audio>,
    slider: Rc<QsSlider>,
    empty: Text,
    list: ListView<DeviceEntry>,
    _column: Column,
}

impl AudioDeviceDetails {
    pub fn new(args: &DetailsArgs, is_input: bool) -> Rc<AudioDeviceDetails> {
        let shell = &args.shell;
        let profile = &args.profile;
        let dp = dp_of(profile);
        let audio = shell.services.audio.clone();
        let current = if is_input {
            audio.default_source.read_only()
        } else {
            audio.default_sink.read_only()
        };
        let entries = {
            let (all, current) = (audio.nodes.clone(), current.clone());
            Prop::bound(move || {
                let current = current.get();
                all.with(|all| device_entries(all, current.as_ref(), is_input))
            })
        };
        let nodes = {
            let entries = entries.clone();
            Memo::new(move || {
                entries.with(|entries| entries.iter().map(|entry| entry.node.clone()).collect())
            })
        };
        let row_height = row_height(profile);
        let dims = {
            let profile = profile.clone();
            Memo::new(move || {
                shade_layout::dimensions(shade_layout::desktop_sizing(
                    profile.large_screen.get(),
                    profile.touch_first.get(),
                ))
            })
        };
        let has_audio = {
            let current = current.clone();
            Memo::new(move || current.with(|current| audio_of(current.as_ref()).0))
        };

        let item = Item::new();
        let column = Column::new();
        item.add_child(&column);
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            column.spacing.bind(move || dp(8.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }

        // The shade's slider while the default device has its audio.
        let slider = QsSlider::new(shell, profile.clone(), dims);
        column.add_child(&slider.item);
        {
            let width = column.width.clone();
            slider.item.width.bind(move || width.get());
        }
        {
            let has_audio = has_audio.clone();
            slider.item.visible.bind(move || has_audio.get());
        }
        {
            let current = current.clone();
            slider.value.bind(move || {
                current.with(|current| {
                    let (_, muted, volume) = audio_of(current.as_ref());
                    if muted { 0.0 } else { volume }
                })
            });
        }
        {
            let current = current.clone();
            slider.icon.bind(move || {
                current.with(|current| {
                    let (_, muted, volume) = audio_of(current.as_ref());
                    if is_input {
                        audio_devices::input_icon(muted)
                    } else {
                        audio_devices::volume_icon(volume, muted)
                    }
                    .to_owned()
                })
            });
        }
        slider.icon_clickable.set(true);
        slider
            .accessible_name
            .set(if is_input { "Input volume" } else { "Volume" }.to_owned());

        let empty = icon::text(shell);
        column.add_child(&empty);
        {
            let nodes = nodes.clone();
            empty.visible.bind(move || nodes.with(Vec::is_empty));
        }
        {
            let width = column.width.clone();
            empty.width.bind(move || width.get());
        }
        {
            let row_height = row_height.clone();
            empty.height.bind(move || row_height.get() as f32);
        }
        empty.vertical_alignment.set(VAlign::Center);
        empty.horizontal_alignment.set(HAlign::Center);
        empty.text.set(
            if is_input {
                "No input device"
            } else {
                "No output device"
            }
            .to_owned(),
        );
        {
            let theme = shell.theme.clone();
            empty.color.bind(move || theme.surface_variant_text.get());
        }
        {
            let dp = dp.clone();
            empty.font_size.bind(move || icon::pixel_size(dp(14.0)));
        }

        let view: Rc<std::cell::OnceCell<std::rc::Weak<AudioDeviceDetails>>> = Rc::default();
        let list = {
            let (max, has_audio, current_row) = (
                args.max_list_height.clone(),
                has_audio.clone(),
                row_height.clone(),
            );
            let max_height = move || {
                max.get()
                    - if has_audio.get() {
                        current_row.get()
                    } else {
                        0.0
                    }
            };
            let list_profile = profile.clone();
            let (shell, profile, row_height, entries) = (
                shell.clone(),
                profile.clone(),
                row_height.clone(),
                entries.clone(),
            );
            // A row's tap: the view's `choose(entry)` (the view is made after its list).
            let choose: Rc<dyn Fn(&DeviceEntry)> = {
                let view = view.clone();
                Rc::new(move |entry: &DeviceEntry| {
                    if let Some(view) = view.get().and_then(std::rc::Weak::upgrade) {
                        view.choose(entry.node.id);
                    }
                })
            };
            details_list(
                &list_profile,
                max_height,
                move |delegate: &Delegate<DeviceEntry>| {
                    let row = DetailsRow::new(&shell, &profile, &row_height);
                    {
                        let index = delegate.index.clone();
                        row.first.bind(move || index.get() == 0);
                    }
                    {
                        let (index, entries) = (delegate.index.clone(), entries.clone());
                        row.last
                            .bind(move || index.get() + 1 == entries.with(Vec::len));
                    }
                    {
                        let data = delegate.data.clone();
                        row.highlighted.bind(move || data.get().is_default);
                    }
                    {
                        let data = delegate.data.clone();
                        row.icon.bind(move || data.get().icon);
                    }
                    {
                        let data = delegate.data.clone();
                        row.title.bind(move || data.get().description);
                    }
                    {
                        let data = delegate.data.clone();
                        row.subtitle.bind(move || {
                            if data.get().is_default {
                                "Active"
                            } else {
                                "Available"
                            }
                            .to_owned()
                        });
                    }
                    {
                        let (data, choose) = (delegate.data.clone(), choose.clone());
                        row.clicked
                            .connect(move |_| choose(&data.get_untracked()))
                            .detach();
                    }
                    let item = row.item.clone();
                    item.scope().on_drop(move || drop(row));
                    item
                },
            )
        };
        column.add_child(&list.item);
        {
            let width = column.width.clone();
            list.item.width.bind(move || width.get());
        }
        {
            let nodes = nodes.clone();
            list.item
                .visible
                .bind(move || nodes.with(|nodes| !nodes.is_empty()));
        }
        list.model
            .set(Some(model_from_prop(&entries, |entry: &DeviceEntry| {
                entry.node.id
            })));

        let this = Rc::new(AudioDeviceDetails {
            item,
            args: args.clone(),
            is_input,
            current,
            nodes,
            entries,
            audio,
            slider,
            empty,
            list,
            _column: column,
        });
        let _ = view.set(Rc::downgrade(&this));
        {
            let weak = Rc::downgrade(&this);
            this.slider
                .moved
                .connect(move |&value| {
                    if let Some(this) = weak.upgrade() {
                        this.set_volume(value);
                    }
                })
                .detach();
        }
        {
            let tile = Rc::downgrade(&args.tile);
            this.slider
                .icon_clicked
                .connect(move |_| {
                    if let Some(tile) = tile.upgrade() {
                        tile.activate();
                    }
                })
                .detach();
        }
        this
    }

    /// `choose(entry)`: through the tile's `run`, the node becomes the preferred default.
    pub fn choose(&self, node: u32) {
        let entry = self
            .entries
            .with(|entries| entries.iter().find(|entry| entry.node.id == node).cloned());
        if let Some(entry) = entry {
            choose_entry(&self.args.tile, &self.audio, &entry, self.is_input);
        }
    }

    /// `setVolume(value)`: through the tile's `run`.
    pub fn set_volume(&self, value: f64) {
        let Some(current) = self.current.get_untracked() else {
            return;
        };
        if !current.has_audio {
            return;
        }
        let volume = value.clamp(0.0, 1.0);
        let what = format!(
            "set the {} volume to {}%",
            if self.is_input { "input" } else { "output" },
            js::number_to_string(js::round(volume * 100.0))
        );
        self.args.tile.run(&what, || {
            self.audio.set_muted(current.id, false);
            self.audio.set_volume(current.id, volume);
        });
    }
}

/// `choose(entry)` of a row.
fn choose_entry(
    tile: &crate::shade::tiles::qs_tile_def::QsTileDef,
    audio: &Audio,
    entry: &DeviceEntry,
    is_input: bool,
) {
    if entry.is_default {
        return;
    }
    let what = format!(
        "make {} the default {}",
        entry.node.name,
        if is_input { "input" } else { "output" }
    );
    tile.run(&what, || {
        if is_input {
            audio.set_default_source(entry.node.id);
        } else {
            audio.set_default_sink(entry.node.id);
        }
    });
}

impl TileDetailsView for AudioDeviceDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The audio tiles' `details` factory.
pub fn factory(is_input: bool) -> DetailsFactory {
    Rc::new(move |args: &DetailsArgs| {
        AudioDeviceDetails::new(args, is_input) as Rc<dyn TileDetailsView>
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{details_args, shell_with};
    use crate::shade::tiles::{audio_input_tile, audio_output_tile};

    fn node(id: u32, name: &str, description: &str, is_sink: bool) -> AudioNode {
        AudioNode {
            id,
            name: name.into(),
            description: description.into(),
            is_sink,
            has_audio: true,
            ready: true,
            volume: 0.5,
            ..AudioNode::default()
        }
    }

    /// PipeWire's nodes: two sinks, a source, a sink's monitor, a playback stream and a node without audio.
    fn nodes() -> Vec<AudioNode> {
        let mut stream = node(30, "Firefox", "Firefox", true);
        stream.is_stream = true;
        let mut silent = node(31, "alsa_output.dummy", "Dummy Output", true);
        silent.has_audio = false;
        let mut hdmi = node(21, "alsa_output.pci-0000_01_00.1.hdmi-stereo", "", true);
        hdmi.properties
            .insert("device.form-factor".into(), "tv".into());
        vec![
            node(
                20,
                "alsa_output.pci-0000_00_1f.3.analog-stereo",
                "Speakers",
                true,
            ),
            hdmi,
            node(
                22,
                "alsa_input.pci-0000_00_1f.3.analog-stereo",
                "Built-in Microphone",
                false,
            ),
            node(
                23,
                "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor",
                "Monitor of Speakers",
                false,
            ),
            stream,
            silent,
        ]
    }

    #[test]
    fn the_devices_of_a_direction_default_first() {
        let all = nodes();
        // Outputs: the HDMI sink is the default, then the rest by name; no stream, no node without audio.
        let outputs = device_entries(&all, Some(&all[1]), false);
        let rows: Vec<(u32, &str, bool, &str)> = outputs
            .iter()
            .map(|e| {
                (
                    e.node.id,
                    e.description.as_str(),
                    e.is_default,
                    e.icon.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (21, "HDMI Audio", true, "monitor"),
                (20, "Speakers", false, "speaker")
            ]
        );
        // Inputs: the source, not the monitor.
        let inputs = device_entries(&all, None, true);
        let rows: Vec<(u32, &str, bool, &str)> = inputs
            .iter()
            .map(|e| {
                (
                    e.node.id,
                    e.description.as_str(),
                    e.is_default,
                    e.icon.as_str(),
                )
            })
            .collect();
        assert_eq!(rows, [(22, "Built-in Microphone", false, "mic")]);
    }

    #[test]
    fn choose_and_volume_go_through_run() {
        let shell = shell_with(DevHooks::default());
        let audio = shell.services.audio.clone();
        audio.nodes.set(nodes());
        audio.default_sink.set(Some(nodes()[0].clone()));
        let tile = audio_output_tile::new(&shell, "audio-output");
        let details = AudioDeviceDetails::new(&details_args(&shell, &tile), false);
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(Duration::from_millis(1000));
        assert!(!details.is_input);
        assert_eq!(details.current.get().map(|n| n.id), Some(20));
        let ids: Vec<u32> = details.nodes.get().iter().map(|n| n.id).collect();
        assert_eq!(ids, [20, 21]);
        assert_eq!(details.list.count.get(), 2);
        assert!(details.list.item.visible.get());
        assert!(!details.empty.visible.get());
        // The slider: the default sink's volume, its icon, named "Volume".
        assert!(details.slider.item.visible.get());
        assert_eq!(details.slider.value.get(), 0.5);
        assert_eq!(details.slider.icon.get(), "volume_up");
        assert_eq!(details.slider.accessible_name.get(), "Volume");

        // The default is chosen already: nothing; another becomes the preferred default.
        details.choose(20);
        details.choose(21);
        details.set_volume(1.4);
        assert_eq!(
            audio.recorded(),
            ["default-sink 21", "mute 20 false", "volume 20 1"]
        );
        // Muted: the slider shows 0.
        let mut muted = nodes()[0].clone();
        muted.muted = true;
        audio.default_sink.set(Some(muted));
        assert_eq!(details.slider.value.get(), 0.0);
        assert_eq!(details.slider.icon.get(), "volume_off");
        // The slider's icon mutes through the tile.
        details.slider.icon_clicked.emit(());
        assert_eq!(audio.recorded(), ["mute 20 false"]);
        // No default sink: no slider.
        audio.default_sink.set(None);
        assert!(!details.slider.item.visible.get());
        details.set_volume(0.3);
        assert!(audio.recorded().is_empty());
        // No devices: "No output device".
        audio.nodes.set(Vec::new());
        assert!(details.empty.visible.get());
        assert_eq!(details.empty.text.get(), "No output device");
        assert!(!details.list.item.visible.get());
    }

    #[test]
    fn the_dry_run_only_logs() {
        let shell = shell_with(DevHooks {
            dev_dryrun: true,
            ..DevHooks::default()
        });
        let audio = shell.services.audio.clone();
        audio.nodes.set(nodes());
        audio.default_source.set(Some(nodes()[2].clone()));
        let tile = audio_input_tile::new(&shell, "audio-input");
        let details = AudioDeviceDetails::new(&details_args(&shell, &tile), true);
        assert_eq!(details.slider.accessible_name.get(), "Input volume");
        assert_eq!(details.slider.icon.get(), "headset_mic");
        details.set_volume(0.25);
        assert!(audio.recorded().is_empty());
        let ids: Vec<u32> = details.nodes.get().iter().map(|n| n.id).collect();
        assert_eq!(ids, [22]);
    }
}
