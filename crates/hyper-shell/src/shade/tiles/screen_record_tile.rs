// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ScreenRecordTile.qml
// See LICENSES/Apache-2.0.txt.
//
// SystemUI's ScreenRecordTile: active while starting or recording; "Start", the countdown ("3..."), "Stop". While idle
// a tap opens its details (forceExpandIcon: the dialog where the audio is chosen and the recording started); while
// recording or counting down it toggles, and a tap stops. Backed by Core/ScreenRecorder (wf-recorder); not offered
// without it. The recording is of the compositor the shell runs in, into $HOME (localEffect).
//
// Owner: p2-tiles-tools.

use std::rc::Rc;

use hyper_shell_logic::core::recording;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::shade::tiles::screen_record_details;

/// The ScreenRecord tile: its `QsTileDef`, bound as ScreenRecordTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let recorder = shell.screen_recorder();
    def.label.set("Screen record".to_owned());
    {
        let recorder = recorder.clone();
        def.secondary.bind(move || {
            if recorder.recording.get() {
                "Stop".to_owned()
            } else if recorder.starting.get() {
                recording::countdown_label(f64::from(recorder.seconds_left.get()))
            } else {
                "Start".to_owned()
            }
        });
    }
    def.icon.set("screen_record".to_owned());
    {
        let recorder = recorder.clone();
        def.active
            .bind(move || recorder.recording.get() || recorder.starting.get());
    }
    {
        let recorder = recorder.clone();
        def.toggles
            .bind(move || recorder.recording.get() || recorder.starting.get());
    }
    {
        let available = recorder.available.clone();
        def.shown.bind(move || available.get());
    }
    def.local_effect.set(true);
    def.set_details(screen_record_details::factory());
    def.set_toggle(move || {
        if recorder.recording.get_untracked() || recorder.starting.get_untracked() {
            recorder.stop();
        } else {
            recorder.start();
        }
    });
    def
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{fixture_program, shell_with, test_dir};
    use crate::core::screen_recorder::RecordPhase;

    #[test]
    fn states_follow_the_recorder() {
        let dir = test_dir("record-tile");
        let program = fixture_program(&dir, "recorder", "exit 0");
        let shell = shell_with(DevHooks {
            recorder: Some(program),
            runtime_dir: Some(dir.clone()),
            dev_dryrun: true,
            ..DevHooks::default()
        });
        let tile = new(&shell, "screen-record");
        let recorder = shell.screen_recorder();
        assert_eq!(tile.label.get(), "Screen record");
        assert_eq!(tile.icon.get(), "screen_record");
        assert!(tile.shown.get());
        assert!(tile.local_effect.get());
        // The recording is local: the dry run does not hold it back.
        assert!(!tile.dry_run.get());
        assert!(tile.has_details.get());
        // Idle: "Start", not a toggle, so a tap opens the details.
        assert_eq!(
            (tile.secondary.get(), tile.active.get(), tile.toggles.get()),
            ("Start".into(), false, false)
        );
        assert!(tile.tap_opens_details.get());
        recorder.seconds_left.set(3);
        recorder.phase.set(RecordPhase::Countdown);
        assert_eq!(
            (tile.secondary.get(), tile.active.get(), tile.toggles.get()),
            ("3...".into(), true, true)
        );
        assert!(!tile.tap_opens_details.get());
        recorder.seconds_left.set(1);
        assert_eq!(tile.secondary.get(), "1...");
        recorder.phase.set(RecordPhase::Recording);
        assert_eq!(
            (tile.secondary.get(), tile.active.get()),
            ("Stop".into(), true)
        );
        recorder.phase.set(RecordPhase::Idle);

        // A tap starts the countdown, a second one stops it.
        tile.activate();
        assert_eq!(recorder.phase.get(), RecordPhase::Countdown);
        tile.activate();
        assert_eq!(recorder.phase.get(), RecordPhase::Idle);

        // Without the recorder: not offered.
        let shell = shell_with(DevHooks {
            recorder: Some(dir.join("none").display().to_string()),
            runtime_dir: Some(dir.clone()),
            ..DevHooks::default()
        });
        assert!(!new(&shell, "screen-record").shown.get());
    }
}
