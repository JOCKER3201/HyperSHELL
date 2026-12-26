// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/AudioOutputTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's AudioDeviceTile (Modules/ControlCenter/Widgets/AudioDeviceTile.qml) for the output: the default
// sink, its icon by the volume, "Muted" or its volume, then its name; the icon mutes it, the rest opens the volume and
// the devices to choose from (AudioDeviceDetails). The label stays "Audio output" (DMS's library name), so that the
// edit mode's library and a small tile name the tile, not a device. Offered where there is a default sink. Muting and
// choosing a device change the real audio: the dry run only logs them.
//
// PORT: Pipewire is the `Audio` adapter (no PwObjectTracker); the details are audio_device_details.rs (output). The
// bindings both audio tiles share are `device_tile` here (AudioInputTile.qml is the same file with the source, its
// label and its icon).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hyper_shell_logic::core::audio_devices::{self, SecondaryKind};
use hypertk::Prop;

use crate::context::Shell;
use crate::services::audio::AudioNode;
use crate::shade::tiles::audio_device_details;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The AudioOutput tile: its `QsTileDef`, bound as AudioOutputTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    device_tile(shell, key, false)
}

/// An audio device tile: the default sink (`is_input` false) or source, as AudioOutputTile.qml and AudioInputTile.qml
/// bind it.
pub(super) fn device_tile(shell: &Shell, key: &str, is_input: bool) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let audio = shell.services.audio.clone();
    // `node`: Pipewire.defaultAudioSink (or Source).
    let node: Prop<Option<AudioNode>> = if is_input {
        audio.default_source.clone()
    } else {
        audio.default_sink.clone()
    };
    def.label.set(
        if is_input {
            "Audio input"
        } else {
            "Audio output"
        }
        .to_owned(),
    );
    {
        let node = node.clone();
        // The state first, so that a long device name is what gets cut.
        def.secondary.bind(move || {
            node.with(|node| {
                let (has_audio, muted, volume) = audio_of(node.as_ref());
                let name =
                    audio_devices::display_name(node.as_ref().map(|n| n.to_logic(false)).as_ref());
                match audio_devices::secondary_kind(has_audio, muted) {
                    SecondaryKind::Select => "Select device".to_owned(),
                    SecondaryKind::Muted => format!("Muted · {name}"),
                    SecondaryKind::Percent => {
                        format!("{} · {name}", audio_devices::percent_label(volume))
                    }
                }
            })
        });
    }
    {
        let node = node.clone();
        def.icon.bind(move || {
            node.with(|node| {
                let (_, muted, volume) = audio_of(node.as_ref());
                if is_input {
                    audio_devices::input_icon(muted)
                } else {
                    audio_devices::volume_icon(volume, muted)
                }
                .to_owned()
            })
        });
    }
    {
        let node = node.clone();
        def.active.bind(move || {
            node.with(|node| {
                let (has_audio, muted, _) = audio_of(node.as_ref());
                has_audio && !muted
            })
        });
    }
    {
        let node = node.clone();
        def.shown.bind(move || node.with(Option::is_some));
    }
    def.set_details(audio_device_details::factory(is_input));
    def.set_toggle(move || {
        if let Some(node) = node.get_untracked()
            && node.has_audio
        {
            audio.set_muted(node.id, !node.muted);
        }
    });
    def
}

/// `audio !== null`, `audio?.muted ?? false` and `audio?.volume ?? 0` of a node.
pub(super) fn audio_of(node: Option<&AudioNode>) -> (bool, bool, f64) {
    match node {
        Some(node) if node.has_audio => (true, node.muted, node.volume),
        _ => (false, false, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    fn speaker(id: u32, volume: f64, muted: bool) -> AudioNode {
        AudioNode {
            id,
            name: "alsa_output.pci-0000_00_1f.3.analog-stereo".into(),
            description: "Speakers".into(),
            is_sink: true,
            has_audio: true,
            ready: true,
            volume,
            muted,
            ..AudioNode::default()
        }
    }

    #[test]
    fn follows_the_default_sink() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let audio = shell.services.audio.clone();
        let tile = new(&shell, "audio-output");
        assert_eq!(tile.label.get(), "Audio output");
        assert!(tile.has_details.get());
        // No default sink: not offered, "Select device", the muted icon.
        assert!(!tile.shown.get());
        assert_eq!(tile.secondary.get(), "Select device");
        assert_eq!(tile.icon.get(), "volume_off");
        assert!(!tile.active.get());

        // 0.42 → "42%", under half → volume_down (audioDevices.js).
        audio.default_sink.set(Some(speaker(51, 0.42, false)));
        assert!(tile.shown.get());
        assert_eq!(tile.secondary.get(), "42% · Speakers");
        assert_eq!(tile.icon.get(), "volume_down");
        assert!(tile.active.get());
        audio.default_sink.set(Some(speaker(51, 0.8, false)));
        assert_eq!(tile.icon.get(), "volume_up");
        audio.default_sink.set(Some(speaker(51, 0.8, true)));
        assert_eq!(tile.secondary.get(), "Muted · Speakers");
        assert_eq!(tile.icon.get(), "volume_off");
        assert!(!tile.active.get());

        // A node without its audio yet: "Select device".
        let mut bare = speaker(52, 0.5, false);
        bare.has_audio = false;
        audio.default_sink.set(Some(bare));
        assert!(tile.shown.get());
        assert_eq!(tile.secondary.get(), "Select device");
        assert!(!tile.active.get());
    }

    #[test]
    fn toggle_mutes_and_dry_run_only_logs() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let audio = shell.services.audio.clone();
        let tile = new(&shell, "audio-output");
        tile.activate();
        assert!(audio.recorded().is_empty(), "no sink, nothing to mute");
        audio.default_sink.set(Some(speaker(51, 0.42, false)));
        tile.activate();
        audio.default_sink.set(Some(speaker(51, 0.42, true)));
        tile.activate();
        assert_eq!(audio.recorded(), ["mute 51 true", "mute 51 false"]);

        let mut options = HeadlessOptions::default();
        options.hooks.dev_dryrun = true;
        let shell = ShellContext::headless(options);
        let audio = shell.services.audio.clone();
        let tile = new(&shell, "audio-output");
        audio.default_sink.set(Some(speaker(51, 0.42, false)));
        assert!(tile.dry_run.get());
        tile.activate();
        assert!(audio.recorded().is_empty());
    }
}
