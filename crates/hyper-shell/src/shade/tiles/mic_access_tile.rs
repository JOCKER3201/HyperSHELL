// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/MicAccessTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's MicrophoneToggleTile (qs/tiles/SensorPrivacyToggleTile.java): Android blocks every app's microphone with
// sensor privacy; here the default PipeWire source is muted. "Available" while it is not, "Blocked" while it is
// (quick_settings_camera_mic_available / _blocked); active while not blocked. Offered where there is a default source.
// Muting changes the real microphone: the dry run only logs it.
//
// PORT: Pipewire is the `Audio` adapter (no PwObjectTracker).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hypertk::Memo;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;

/// The MicAccess tile: its `QsTileDef`, bound as MicAccessTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let audio = shell.services.audio.clone();
    let source = audio.default_source.clone();
    // `blocked`: `source?.audio?.muted ?? false`.
    let blocked = {
        let source = source.clone();
        Memo::new(move || {
            source.with(|source| source.as_ref().is_some_and(|s| s.has_audio && s.muted))
        })
    };
    def.label.set("Mic access".to_owned());
    {
        let blocked = blocked.clone();
        def.secondary.bind(move || {
            if blocked.get() {
                "Blocked"
            } else {
                "Available"
            }
            .to_owned()
        });
    }
    {
        let blocked = blocked.clone();
        def.icon
            .bind(move || if blocked.get() { "mic_off" } else { "mic" }.to_owned());
    }
    def.active.bind(move || !blocked.get());
    {
        let source = source.clone();
        def.shown.bind(move || source.with(Option::is_some));
    }
    def.set_toggle(move || {
        if let Some(source) = source.get_untracked()
            && source.has_audio
        {
            audio.set_muted(source.id, !source.muted);
        }
    });
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::audio::AudioNode;

    #[test]
    fn blocked_is_the_muted_source() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let audio = shell.services.audio.clone();
        let tile = new(&shell, "mic-access");
        assert_eq!(tile.label.get(), "Mic access");
        assert!(!tile.shown.get());
        assert!(!tile.has_details.get());
        assert_eq!(
            (tile.secondary.get(), tile.icon.get(), tile.active.get()),
            ("Available".into(), "mic".into(), true)
        );
        let source = AudioNode {
            id: 7,
            name: "test-source".into(),
            has_audio: true,
            volume: 1.0,
            ..AudioNode::default()
        };
        audio.default_source.set(Some(source.clone()));
        assert!(tile.shown.get());
        tile.activate();
        audio.default_source.set(Some(AudioNode {
            muted: true,
            ..source.clone()
        }));
        assert_eq!(
            (tile.secondary.get(), tile.icon.get(), tile.active.get()),
            ("Blocked".into(), "mic_off".into(), false)
        );
        tile.activate();
        assert_eq!(audio.recorded(), ["mute 7 true", "mute 7 false"]);
        // A source whose audio has not come: not blocked, and nothing to mute.
        audio.default_source.set(Some(AudioNode {
            has_audio: false,
            muted: true,
            ..source
        }));
        assert_eq!(tile.secondary.get(), "Available");
        tile.activate();
        assert!(audio.recorded().is_empty());
    }
}
