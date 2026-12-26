// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/AudioInputTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's AudioDeviceTile (Modules/ControlCenter/Widgets/AudioDeviceTile.qml, isInput) for the input: the
// default source, "Muted" or its volume, then its name; the icon mutes it, the rest opens the input volume and the
// devices to choose from (AudioDeviceDetails). The label stays "Audio input" (DMS's library name). Offered where there
// is a default source. Muting and choosing a device change the real audio: the dry run only logs them.
//
// PORT: Pipewire is the `Audio` adapter (no PwObjectTracker); the details are audio_device_details.rs (input). The
// bindings are audio_output_tile.rs' `device_tile` with `isInput` (the QML files differ only in the node, the label and
// the icon).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::audio_output_tile::device_tile;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The AudioInput tile: its `QsTileDef`, bound as AudioInputTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    device_tile(shell, key, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::audio::AudioNode;

    fn microphone(id: u32, volume: f64, muted: bool) -> AudioNode {
        AudioNode {
            id,
            name: "alsa_input.usb-Headset-00.mono-fallback".into(),
            properties: [("device.description".to_owned(), "USB Headset".to_owned())].into(),
            has_audio: true,
            ready: true,
            volume,
            muted,
            ..AudioNode::default()
        }
    }

    #[test]
    fn follows_the_default_source() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let audio = shell.services.audio.clone();
        let tile = new(&shell, "audio-input");
        assert_eq!(tile.label.get(), "Audio input");
        assert!(!tile.shown.get());
        // `Audio.inputIcon(false)` without a source.
        assert_eq!(tile.icon.get(), "headset_mic");
        audio.default_source.set(Some(microphone(60, 0.655, false)));
        assert!(tile.shown.get());
        // Math.round(65.5) = 66; the name from device.description.
        assert_eq!(tile.secondary.get(), "66% · USB Headset");
        assert_eq!(tile.icon.get(), "headset_mic");
        assert!(tile.active.get());
        audio.default_source.set(Some(microphone(60, 0.655, true)));
        assert_eq!(tile.secondary.get(), "Muted · USB Headset");
        assert_eq!(tile.icon.get(), "mic_off");
        assert!(!tile.active.get());
        tile.activate();
        assert_eq!(audio.recorded(), ["mute 60 false"]);
        // The output's sink does not matter.
        assert!(audio.default_sink.get().is_none());
    }
}
