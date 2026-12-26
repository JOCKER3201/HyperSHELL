// Ported from hyper-shell (Apache-2.0):
//   Core/js/audioDevices.js
//   tests/qml/tst_audio_devices.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: a node is a `Node` with the runtime's PwNode fields (`audio` says whether the node has audio, the JS object
// or null); `percent_label` takes `f64::NAN` where JS passes `undefined`; the tile's secondary label is a
// `SecondaryKind`; sorting uses `js::locale_compare`, which approximates `localeCompare`.

use std::collections::BTreeMap;

use crate::js::{locale_compare, number_to_string, round};

// Audio devices for the audio output and input tiles and their details, after DankMaterialShell's AudioDeviceTile and
// AudioOutputDetail / AudioInputDetail (Services/AudioService.qml displayName and sinkIcon): which PipeWire nodes are
// devices, their names and icons, the order of the list, the tile's icon and label. Nodes are plain objects with the
// runtime's PwNode fields (name, description, nickname, properties, isSink, isStream, audio). Pure functions, tested in
// tests/qml/tst_audio_devices.qml.

/// A PipeWire node as the runtime gives it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    pub name: String,
    pub description: Option<String>,
    pub nickname: Option<String>,
    pub properties: BTreeMap<String, String>,
    pub is_sink: bool,
    pub is_stream: bool,
    /// Whether the node has audio (`node.audio` is an object, not null).
    pub audio: bool,
    pub is_default: bool,
}

impl Node {
    fn property(&self, key: &str) -> Option<&str> {
        self.properties.get(key).map(String::as_str)
    }
}

// A node's name for people: node.description, else device.description, else the nickname, else a name made from the
// node name's kind (AudioService.displayName), else the node name.
pub fn display_name(node: Option<&Node>) -> String {
    let Some(node) = node else {
        return String::new();
    };
    let name = node.name.as_str();
    for candidate in [
        node.property("node.description"),
        node.description.as_deref(),
        node.property("device.description"),
        node.nickname.as_deref(),
    ] {
        if let Some(candidate) = candidate
            && !candidate.is_empty()
            && candidate != name
        {
            return candidate.to_string();
        }
    }
    if name.contains("analog-stereo") {
        return "Built-in Audio Analog Stereo".to_string();
    }
    if name.contains("bluez") {
        return "Bluetooth Audio".to_string();
    }
    if name.contains("usb") {
        return "USB Audio".to_string();
    }
    if name.contains("hdmi") {
        return "HDMI Audio".to_string();
    }
    name.to_string()
}

// The device nodes of one direction: audio nodes that are sinks (outputs) or sources (inputs) and not streams of an
// application (AudioOutputDetail: node.audio && node.isSink && !node.isStream).
pub fn devices(nodes: &[Node], is_input: bool) -> Vec<&Node> {
    nodes
        .iter()
        .filter(|node| {
            node.audio
                && !node.is_stream
                && (if is_input {
                    !node.is_sink
                } else {
                    node.is_sink
                })
                && !node.name.ends_with(".monitor")
        })
        .collect()
}

// The devices in the list's order: the default one first, then by name (AudioOutputDetail puts the default first and
// keeps PipeWire's order otherwise; by name here, so the list does not jump). Takes and returns [{..., isDefault}].
pub fn sort_nodes(nodes: &[Node]) -> Vec<Node> {
    let mut sorted = nodes.to_vec();
    sorted.sort_by(|a, b| {
        if a.is_default != b.is_default {
            return if a.is_default {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
        locale_compare(&display_name(Some(a)), &display_name(Some(b)))
    });
    sorted
}

// A device's icon by its form factor and bus (AudioService.sinkIcon; Material Symbols' headphones and monitor for its
// headset and tv); inputs are microphones, headset microphones by the same rules.
pub fn device_icon(node: Option<&Node>, is_input: bool) -> &'static str {
    let lower = |key: &str| {
        node.and_then(|node| node.property(key))
            .unwrap_or("")
            .to_lowercase()
    };
    let form_factor = lower("device.form-factor");
    let bus = lower("device.bus");
    let name = node.map_or(String::new(), |node| node.name.to_lowercase());
    #[derive(PartialEq)]
    enum Kind {
        Speaker,
        Headset,
        Tv,
    }
    let kind = if ["headphone", "headset", "hands-free", "handset"].contains(&form_factor.as_str())
    {
        Kind::Headset
    } else if ["tv", "monitor"].contains(&form_factor.as_str()) {
        Kind::Tv
    } else if ["speaker", "computer", "hifi", "portable", "car"].contains(&form_factor.as_str()) {
        Kind::Speaker
    } else if bus == "bluetooth" {
        Kind::Headset
    } else if name.contains("hdmi") {
        Kind::Tv
    } else if name.contains("iec958") || name.contains("spdif") {
        Kind::Speaker
    } else if bus == "usb" {
        Kind::Headset
    } else {
        Kind::Speaker
    };
    if is_input {
        return if kind == Kind::Headset {
            "headset_mic"
        } else {
            "mic"
        };
    }
    match kind {
        Kind::Headset => "headphones",
        Kind::Tv => "monitor",
        Kind::Speaker => "speaker",
    }
}

// The output tile's icon by the volume (the volume slider's icons).
pub fn volume_icon(volume: f64, muted: bool) -> &'static str {
    if muted || volume.is_nan() || volume <= 0.0 {
        return "volume_off";
    }
    if volume < 0.5 {
        "volume_down"
    } else {
        "volume_up"
    }
}

// The input tile's icon.
pub fn input_icon(muted: bool) -> &'static str {
    if muted { "mic_off" } else { "headset_mic" }
}

// "NN%" (AudioDeviceTile's subtitle); "0%" for a volume that is not a number.
pub fn percent_label(volume: f64) -> String {
    let percent = if volume.is_finite() {
        round(volume * 100.0)
    } else {
        0.0
    };
    format!("{}%", number_to_string(percent))
}

/// The tile's secondary label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryKind {
    Select,
    Muted,
    Percent,
}

// The tile's secondary label: "select" without a device's audio, "muted", or "percent" (AudioDeviceTile.subtitle).
pub fn secondary_kind(has_audio: bool, muted: bool) -> SecondaryKind {
    if !has_audio {
        return SecondaryKind::Select;
    }
    if muted {
        SecondaryKind::Muted
    } else {
        SecondaryKind::Percent
    }
}

#[cfg(test)]
mod tests {
    use super as audio;
    use super::{Node, SecondaryKind};
    use std::collections::BTreeMap;

    // The audio output and input tiles' devices (DankMaterialShell's AudioDeviceTile and audio details): which nodes
    // are devices, their names, icons and order, and the tile's icon and label.

    fn properties(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    fn node(name: &str, description: &str, is_sink: bool, is_stream: bool, audio: bool) -> Node {
        Node {
            name: name.to_string(),
            description: Some(description.to_string()),
            is_sink,
            is_stream,
            audio,
            ..Node::default()
        }
    }

    fn speakers() -> Node {
        Node {
            properties: properties(&[("device.form-factor", "internal")]),
            ..node(
                "alsa_output.pci-0000_00_1f.3.analog-stereo",
                "Built-in Audio",
                true,
                false,
                true,
            )
        }
    }

    fn headset() -> Node {
        Node {
            properties: properties(&[("device.bus", "bluetooth")]),
            ..node(
                "bluez_output.00_11_22_33_44_55.1",
                "Headset",
                true,
                false,
                true,
            )
        }
    }

    fn hdmi() -> Node {
        node(
            "alsa_output.pci-0000_01_00.1.hdmi-stereo",
            "",
            true,
            false,
            true,
        )
    }

    fn mic() -> Node {
        node(
            "alsa_input.pci-0000_00_1f.3.analog-stereo",
            "Built-in Microphone",
            false,
            false,
            true,
        )
    }

    fn monitor_source() -> Node {
        node(
            "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor",
            "Monitor of Built-in Audio",
            false,
            false,
            true,
        )
    }

    fn stream() -> Node {
        node("firefox", "Firefox", true, true, true)
    }

    fn video() -> Node {
        node("v4l2_input.camera", "Camera", false, false, false)
    }

    #[test]
    fn display_name() {
        assert_eq!(audio::display_name(Some(&speakers())), "Built-in Audio");
        // node.description first
        assert_eq!(
            audio::display_name(Some(&Node {
                name: "x".to_string(),
                description: Some("x".to_string()),
                properties: properties(&[("node.description", "Desk Speakers")]),
                ..Node::default()
            })),
            "Desk Speakers"
        );
        // made from the node name
        assert_eq!(audio::display_name(Some(&hdmi())), "HDMI Audio");
        assert_eq!(
            audio::display_name(Some(&Node {
                name: "n".to_string(),
                nickname: Some("Nick".to_string()),
                ..Node::default()
            })),
            "Nick"
        );
        assert_eq!(
            audio::display_name(Some(&Node {
                name: "plain".to_string(),
                ..Node::default()
            })),
            "plain"
        );
        assert_eq!(audio::display_name(None), "");
    }

    #[test]
    fn devices() {
        let all = [
            speakers(),
            headset(),
            hdmi(),
            mic(),
            monitor_source(),
            stream(),
            video(),
        ];
        // sinks that are not streams
        assert_eq!(audio::devices(&all, false), [&all[0], &all[1], &all[2]]);
        // sources without monitors and video
        assert_eq!(audio::devices(&all, true), [&all[3]]);
    }

    #[test]
    fn sort_nodes() {
        let named = |name: &str, description: &str, is_default: bool| Node {
            is_default,
            ..node(name, description, false, false, false)
        };
        let nodes = [
            named("b", "Bravo", false),
            named("c", "Charlie", true),
            named("a", "Alpha", false),
        ];
        let sorted: Vec<String> = audio::sort_nodes(&nodes)
            .into_iter()
            .map(|n| n.name)
            .collect();
        assert_eq!(sorted, ["c", "a", "b"]);
        // the argument is left as it was
        assert_eq!(nodes[0].name, "b");
    }

    #[test]
    fn icons() {
        assert_eq!(audio::device_icon(Some(&speakers()), false), "speaker");
        assert_eq!(audio::device_icon(Some(&headset()), false), "headphones");
        assert_eq!(audio::device_icon(Some(&hdmi()), false), "monitor");
        assert_eq!(
            audio::device_icon(
                Some(&Node {
                    name: "x".to_string(),
                    properties: properties(&[("device.form-factor", "headset")]),
                    ..Node::default()
                }),
                true
            ),
            "headset_mic"
        );
        assert_eq!(audio::device_icon(Some(&mic()), true), "mic");
        assert_eq!(audio::volume_icon(0.8, false), "volume_up");
        assert_eq!(audio::volume_icon(0.3, false), "volume_down");
        assert_eq!(audio::volume_icon(0.0, false), "volume_off");
        assert_eq!(audio::volume_icon(0.8, true), "volume_off");
        assert_eq!(audio::volume_icon(f64::NAN, false), "volume_off");
        assert_eq!(audio::input_icon(false), "headset_mic");
        assert_eq!(audio::input_icon(true), "mic_off");
    }

    #[test]
    fn labels() {
        assert_eq!(audio::percent_label(0.456), "46%");
        assert_eq!(audio::percent_label(1.2), "120%");
        // undefined
        assert_eq!(audio::percent_label(f64::NAN), "0%");
        assert_eq!(audio::secondary_kind(false, false), SecondaryKind::Select);
        assert_eq!(audio::secondary_kind(true, true), SecondaryKind::Muted);
        assert_eq!(audio::secondary_kind(true, false), SecondaryKind::Percent);
    }
}
