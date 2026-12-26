// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ScreenRecordDetails.qml
// See LICENSES/Apache-2.0.txt.
//
// Screen record's details, as Android's ScreenRecordPermissionDialog: whether to record audio and which ("Device
// audio", "Microphone"; screenrecord_audio_label, screenrecord_device_audio_label, screenrecord_mic_label), then Start
// (screenrecord_continue), which counts down 3, 2, 1 in the tile and closes the shade; while recording, Stop
// (Core/ScreenRecorder). The last recording's file is named under it.
//
// PORT: the Repeater over `busy ? [] : sources` is the three rows, shown while not busy (a Column leaves hidden rows
// out, as it leaves out a Repeater's missing delegates). The inline components are rows.rs'.
//
// Owner: p2-tiles-tools.

pub(super) mod rows;

use std::rc::Rc;

use hyper_shell_logic::core::recording::Audio;
use hypertk::text::{Elide, Wrap};
use hypertk::{Column, Item, Memo, Text};

use crate::core::screen_recorder::ScreenRecorder;
use crate::shade::tiles::qs_tile_def::{DetailsArgs, DetailsFactory, TileDetailsView};
use crate::widgets::icon;
use rows::{OptionRow, PillButton, dp_of, section_label};

/// The audio sources: id, icon, title, subtitle.
const SOURCES: [(Audio, &str, &str, &str); 3] = [
    (Audio::None, "volume_off", "No audio", ""),
    (
        Audio::Device,
        "volume_up",
        "Device audio",
        "Sound from your device, like music, calls, and ringtones",
    ),
    (Audio::Microphone, "mic", "Microphone", ""),
];

/// ScreenRecordDetails.qml: the tile's details under QsDetailsHost's title row.
#[allow(
    dead_code,
    reason = "the struct keeps the view's elements alive while it shows; `item` is read through `TileDetailsView`, the other members by the tests"
)]
pub struct ScreenRecordDetails {
    pub item: Item,
    /// `tile`, `profile`, `maxListHeight`.
    pub args: DetailsArgs,
    /// `busy`: recording or counting down.
    pub busy: Memo<bool>,
    label: Text,
    rows: Vec<Rc<OptionRow>>,
    button: Rc<PillButton>,
    saved: Text,
    _column: Column,
    _recorder: Rc<ScreenRecorder>,
}

impl ScreenRecordDetails {
    pub fn new(args: &DetailsArgs) -> Rc<ScreenRecordDetails> {
        let shell = &args.shell;
        let profile = &args.profile;
        let dp = dp_of(profile);
        let recorder = shell.screen_recorder();
        let busy = {
            let recorder = recorder.clone();
            Memo::new(move || recorder.recording.get() || recorder.starting.get())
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
            column.spacing.bind(move || dp(2.0) as f32);
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }

        let label = section_label(shell, profile);
        column.add_child(&label);
        {
            let width = column.width.clone();
            label.width.bind(move || width.get());
        }
        {
            let (busy, recorder) = (busy.clone(), recorder.clone());
            label.text.bind(move || {
                if !busy.get() {
                    "Record audio"
                } else if recorder.recording.get() {
                    "Recording screen"
                } else {
                    "Starting…"
                }
                .to_owned()
            });
        }

        let rows: Vec<Rc<OptionRow>> = SOURCES
            .iter()
            .enumerate()
            .map(|(index, &(audio, icon_name, title, subtitle))| {
                let row = OptionRow::new(shell, profile);
                column.add_child(&row.item);
                {
                    let width = column.width.clone();
                    row.item.width.bind(move || width.get());
                }
                {
                    let busy = busy.clone();
                    row.item.visible.bind(move || !busy.get());
                }
                row.icon.set(icon_name.to_owned());
                row.title.set(title.to_owned());
                row.subtitle.set(subtitle.to_owned());
                {
                    let options = recorder.options.clone();
                    row.selected.bind(move || options.get().audio == audio);
                }
                row.first.set(index == 0);
                row.last.set(index == SOURCES.len() - 1);
                {
                    let recorder = recorder.clone();
                    row.clicked
                        .connect(move |_| recorder.set_audio(audio))
                        .detach();
                }
                row
            })
            .collect();

        let holder = Item::new();
        column.add_child(&holder);
        {
            let width = column.width.clone();
            holder.width.bind(move || width.get());
        }
        {
            let dp = dp.clone();
            holder.height.bind(move || dp(64.0) as f32);
        }
        let button = PillButton::new(shell, profile);
        holder.add_child(&button.item);
        {
            let width = holder.width.clone();
            button.room.bind(move || width.get());
        }
        button.item.anchors().right(Some(holder.right()));
        button
            .item
            .anchors()
            .vertical_center(Some(holder.vertical_center()));
        {
            let recorder = recorder.clone();
            button.text.bind(move || {
                if recorder.recording.get() {
                    "Stop"
                } else if recorder.starting.get() {
                    "Cancel"
                } else {
                    "Start"
                }
                .to_owned()
            });
        }
        {
            let busy = busy.clone();
            button.icon.bind(move || {
                if busy.get() {
                    "stop_circle"
                } else {
                    "radio_button_checked"
                }
                .to_owned()
            });
        }
        {
            let recording = recorder.recording.clone();
            button.item.accessible().description.bind(move || {
                if recording.get() {
                    "Stop recording"
                } else {
                    "Start recording"
                }
                .to_owned()
            });
        }
        {
            let (busy, recorder) = (busy.clone(), recorder.clone());
            button
                .clicked
                .connect(move |_| {
                    if busy.get_untracked() {
                        recorder.stop();
                    } else {
                        recorder.start();
                    }
                })
                .detach();
        }

        // The last recording's file, or why it failed (the recorder's last words) in its place.
        let saved = icon::text(shell);
        column.add_child(&saved);
        {
            let width = column.width.clone();
            saved.width.bind(move || width.get());
        }
        {
            let (busy, recorder) = (busy.clone(), recorder.clone());
            saved.visible.bind(move || {
                !busy.get()
                    && (!recorder.last_file.get().is_empty()
                        || !recorder.last_error.get().is_empty())
            });
        }
        {
            let dp = dp.clone();
            saved.padding.bind(move || hypertk::core::geom::Insets {
                left: dp(4.0) as f32,
                ..Default::default()
            });
        }
        {
            let recorder = recorder.clone();
            saved.text.bind(move || {
                let error = recorder.last_error.get();
                if !error.is_empty() {
                    format!("Not saved: {error}")
                } else {
                    let file = recorder.last_file.get();
                    format!("Saved: {}", file.rsplit('/').next().unwrap_or(""))
                }
            });
        }
        {
            let (theme, error) = (shell.theme.clone(), recorder.last_error.clone());
            saved.color.bind(move || {
                if error.get().is_empty() {
                    theme.surface_variant_text.get()
                } else {
                    theme.error.get()
                }
            });
        }
        saved.elide.set(Elide::Middle);
        {
            let error = recorder.last_error.clone();
            saved.wrap_mode.bind(move || {
                if error.get().is_empty() {
                    Wrap::NoWrap
                } else {
                    Wrap::WordOrAnywhere
                }
            });
        }
        saved.maximum_line_count.set(Some(3));
        {
            let dp = dp.clone();
            saved.font_size.bind(move || icon::pixel_size(dp(13.0)));
        }

        Rc::new(ScreenRecordDetails {
            item,
            args: args.clone(),
            busy,
            label,
            rows,
            button,
            saved,
            _column: column,
            _recorder: recorder,
        })
    }
}

impl TileDetailsView for ScreenRecordDetails {
    fn item(&self) -> &Item {
        &self.item
    }
}

/// The tile's `details` factory.
pub fn factory() -> DetailsFactory {
    Rc::new(|args: &DetailsArgs| ScreenRecordDetails::new(args) as Rc<dyn TileDetailsView>)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{
        details_args, fixture_program, shell_with, test_dir,
    };
    use crate::core::screen_recorder::RecordPhase;
    use crate::shade::tiles::screen_record_tile;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn audio_choice_start_and_the_last_file() {
        let dir = test_dir("record-details");
        let program = fixture_program(&dir, "recorder", "exit 0");
        let shell = shell_with(DevHooks {
            recorder: Some(program),
            runtime_dir: Some(dir.clone()),
            ..DevHooks::default()
        });
        let tile = screen_record_tile::new(&shell, "screen-record");
        let details = ScreenRecordDetails::new(&details_args(&shell, &tile));
        let recorder = shell.screen_recorder();
        let window = HeadlessWindow::new(Size::new(400.0, 600.0));
        window.content_item().add_child(&details.item);
        details.item.width.set(400.0);
        window.frame(ms(1000));
        let profile = details.args.profile.clone();
        assert_eq!(details.label.text.get(), "Record audio");
        assert_eq!(details.label.height.get() as f64, profile.dp(40.0));
        let titles: Vec<(String, String)> = details
            .rows
            .iter()
            .map(|row| (row.title.get(), row.subtitle.get()))
            .collect();
        assert_eq!(
            titles,
            [
                ("No audio".into(), String::new()),
                (
                    "Device audio".into(),
                    "Sound from your device, like music, calls, and ringtones".into()
                ),
                ("Microphone".into(), String::new())
            ]
        );
        // A row with a subtitle is 64 dp.
        assert_eq!(details.rows[1].item.height.get() as f64, profile.dp(64.0));
        assert_eq!(details.rows[0].item.height.get() as f64, profile.dp(48.0));
        // `screen-record-audio` is "none": the first row is chosen, with its check.
        assert!(details.rows[0].selected.get());
        assert!(details.rows[0].check.item.visible.get());
        assert_eq!(
            details.rows[0].background.color.get(),
            shell.theme.primary_container.get()
        );
        assert_eq!(
            details.rows[1].background.color.get(),
            shell.theme.surface_container_highest.get()
        );
        // A tap on "Microphone".
        let at = details.rows[2]
            .item
            .map_to_item(Point::new(20.0, 10.0), None);
        window.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1100));
        window.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1150));
        assert_eq!(shell.settings.screen_record_audio.get(), "microphone");
        assert!(details.rows[2].selected.get());
        assert!(!details.rows[0].selected.get());
        assert_eq!(
            (details.button.text.get(), details.button.icon.get()),
            ("Start".into(), "radio_button_checked".into())
        );
        assert!(!details.saved.visible.get());

        // Counting down: "Starting…", no rows, Cancel.
        details.button.clicked.emit(());
        assert_eq!(recorder.phase.get(), RecordPhase::Countdown);
        assert_eq!(details.label.text.get(), "Starting…");
        assert!(details.rows.iter().all(|row| !row.item.visible.get()));
        assert_eq!(
            (details.button.text.get(), details.button.icon.get()),
            ("Cancel".into(), "stop_circle".into())
        );
        details.button.clicked.emit(());
        assert_eq!(recorder.phase.get(), RecordPhase::Idle);
        recorder.phase.set(RecordPhase::Recording);
        assert_eq!(details.label.text.get(), "Recording screen");
        assert_eq!(details.button.text.get(), "Stop");
        assert_eq!(
            details.button.item.accessible().description.get(),
            "Stop recording"
        );
        recorder.phase.set(RecordPhase::Idle);

        // The last file's name, or the error in its place.
        recorder
            .last_file
            .set("/videos/Screen recording 2026-12-25 10-00-00.mp4".into());
        assert!(details.saved.visible.get());
        assert_eq!(
            details.saved.text.get(),
            "Saved: Screen recording 2026-12-25 10-00-00.mp4"
        );
        assert_eq!(
            details.saved.color.get(),
            shell.theme.surface_variant_text.get()
        );
        recorder.last_file.set(String::new());
        recorder.last_error.set("Nothing was recorded".into());
        assert_eq!(details.saved.text.get(), "Not saved: Nothing was recorded");
        assert_eq!(details.saved.color.get(), shell.theme.error.get());
    }
}
