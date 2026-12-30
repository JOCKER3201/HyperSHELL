// Ported from hyper-shell (Apache-2.0):
//   Core/ScreenRecorder.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: wf-recorder stays a program (PORT-MAP section 3), run through hypertk-svc-desktop's processes with the QML's
// `sh -c 'mkdir -p "$1" && shift && exec "$@"'` and `recording::command`, on the thread's event loop; SIGINT through
// the process handle; the saved check `test -s` becomes a metadata read (a file that is there and not empty). The
// audio device's name is the `Audio` adapter's default sink or source; the output is `HyperwmState::focused_monitor`.
// `user-dirs.dirs` is read from `$XDG_CONFIG_HOME` (else `$HOME/.config`) when the singleton is made (the QML's
// FileView with `blockLoading`). `recorderFound` is a lookup on `PATH` (`files::find_program`) instead of
// `sh -c 'command -v'`. A recorder ended by a signal reports 128 + the signal as its exit status (130 for SIGINT, which
// the QML accepts as a normal end). Inside HyperWM the compositor reaps every child process itself (`SA_NOCLDWAIT` on
// SIGCHLD in its `main`, which the embedded shell shares), so `waitid` finds no child and the recorder's exit status
// is unknown: after the shell's own stop that end is judged by the file, as the QML's `checkSaved` does after exit 0 or
// 130; an unknown end the shell did not ask for is reported as a failure with the unknown status.
//
// Owner: p2-tiles-tools.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::recording::{self, Audio, Options};
use hypertk::core::{EventLoop, Signal};
use hypertk::{Memo, Prop, Timer};
use hypertk_svc_desktop::files::find_program;
use hypertk_svc_desktop::process::{Output, Process, ProcessBuilder, ProcessExit, StdioMode};

use crate::context::Shell;
use crate::core::pid_file::PidFile;
use crate::core::settings::Settings;
use crate::core::shell_state::ShellState;
use crate::services::audio;
use crate::services::hyperwm::HyperwmState;

/// The countdown's tick (ms).
const TICK_MS: u64 = 1000;

/// From the end of the countdown to the recording: the shade's close is over (Modules/Shade/shadeLayout.js
/// TRANSITION_MS, 500 ms from open).
const SETTLE_MS: u64 = 550;

/// The recorder's phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecordPhase {
    #[default]
    Idle,
    /// RecordingController.isStarting: 3, 2, 1.
    Countdown,
    Recording,
}

/// Screen record (SystemUI's ScreenRecordTile and RecordingController).
pub struct ScreenRecorder {
    /// `dryRun`: `HYPER_SHELL_DEV_DRYRUN=1` (records without audio and logs it).
    pub dry_run: bool,
    /// `recorder`: `HYPER_SHELL_RECORDER`, else `wf-recorder`.
    pub recorder: String,
    /// `home`: `HOME`, else `/tmp`.
    pub home: String,
    /// `recorderFound`.
    pub recorder_found: Prop<bool>,
    /// `available`.
    pub available: Memo<bool>,
    /// `phase`.
    pub phase: Prop<RecordPhase>,
    /// `secondsLeft`.
    pub seconds_left: Prop<i32>,
    /// `file`.
    pub file: Prop<String>,
    /// `lastFile`: the last recording saved.
    pub last_file: Prop<String>,
    /// `lastError`.
    pub last_error: Prop<String>,
    /// `starting`.
    pub starting: Memo<bool>,
    /// `recording`.
    pub recording: Memo<bool>,
    /// `options`: `recording.normalizeOptions` of `screen-record-audio`.
    pub options: Memo<Options>,
    settings: Rc<Settings>,
    shell_state: Rc<ShellState>,
    audio: Rc<audio::Audio>,
    hyperwm: Rc<HyperwmState>,
    /// `userDirs.text()`.
    user_dirs: Option<String>,
    /// `countdown`.
    countdown: Timer,
    /// `settle`.
    settle: Timer,
    /// `pidFile`.
    pid_file: Rc<PidFile>,
    /// `process`.
    process: RefCell<Option<Process>>,
    /// The shell sent the running recorder its SIGINT (`stop()`).
    stop_sent: Cell<bool>,
    this: Weak<ScreenRecorder>,
}

/// How the recorder's end reads.
#[derive(Clone, Debug, PartialEq, Eq)]
enum EndReading {
    /// Exit 0, or SIGINT's 130: the recording is judged by its file.
    Normal,
    /// The exit status is unknown (the compositor reaped the child) after the shell's stop: judged by the file too.
    UnknownAfterStop,
    /// Any other end: the status as the log and the error show it.
    Failed(String),
}

/// Reads the recorder's end: `stop_sent` is whether the shell had sent it SIGINT.
fn end_reading(exit: &ProcessExit, stop_sent: bool) -> EndReading {
    let unknown = exit.code.is_none() && exit.signal.is_none() && !exit.timed_out;
    if unknown {
        return if stop_sent {
            EndReading::UnknownAfterStop
        } else {
            EndReading::Failed("exit status unknown".to_owned())
        };
    }
    match exit.code.or(exit.signal.map(|signal| 128 + signal)) {
        Some(0 | 130) => EndReading::Normal,
        Some(code) => EndReading::Failed(format!("exit status {code}")),
        None => EndReading::Failed("timed out".to_owned()),
    }
}

impl ScreenRecorder {
    /// The singleton (`ShellContext::screen_recorder`).
    pub fn new(shell: &Shell) -> Rc<ScreenRecorder> {
        let hooks = &shell.hooks;
        let recorder = hooks
            .recorder
            .clone()
            .unwrap_or_else(|| "wf-recorder".to_owned());
        let home = hooks
            .home
            .as_ref()
            .map_or_else(|| "/tmp".to_owned(), |home| home.display().to_string());
        let config_home = hooks.config_home.as_ref().map_or_else(
            || format!("{home}/.config"),
            |dir| dir.display().to_string(),
        );
        let user_dirs = std::fs::read_to_string(format!("{config_home}/user-dirs.dirs")).ok();
        let recorder_found = Prop::new(find_program(&recorder).is_some());
        let available = recorder_found.read_only();
        let phase = Prop::new(RecordPhase::Idle);
        let starting = {
            let phase = phase.clone();
            Memo::new(move || phase.get() == RecordPhase::Countdown)
        };
        let recording = {
            let phase = phase.clone();
            Memo::new(move || phase.get() == RecordPhase::Recording)
        };
        let settings = shell.settings.clone();
        let options = {
            let audio = settings.screen_record_audio.clone();
            Memo::new(move || options_of(&audio.get()))
        };
        let countdown = Timer::with_interval(Duration::from_millis(TICK_MS));
        countdown.repeat.set(true);
        let settle = Timer::with_interval(Duration::from_millis(SETTLE_MS));
        let pid_file = PidFile::new(shell, "recorder", &recorder, "INT");
        let this = Rc::new_cyclic(|this: &Weak<ScreenRecorder>| ScreenRecorder {
            dry_run: hooks.dev_dryrun,
            recorder,
            home,
            recorder_found,
            available,
            phase,
            seconds_left: Prop::new(0),
            file: Prop::new(String::new()),
            last_file: Prop::new(String::new()),
            last_error: Prop::new(String::new()),
            starting,
            recording,
            options,
            settings,
            shell_state: shell.shell_state.clone(),
            audio: shell.services.audio.clone(),
            hyperwm: shell.services.hyperwm.clone(),
            user_dirs,
            countdown,
            settle,
            pid_file,
            process: RefCell::new(None),
            stop_sent: Cell::new(false),
            this: this.clone(),
        });
        {
            let weak = Rc::downgrade(&this);
            this.countdown
                .triggered
                .connect(move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.tick();
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&this);
            this.settle
                .triggered
                .connect(move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.begin();
                    }
                })
                .detach();
        }
        // A recording an earlier shell left running was stopped: its file is shown as saved when it was written.
        {
            let weak = Rc::downgrade(&this);
            this.pid_file
                .ended
                .connect(move |extra| {
                    if let Some(this) = weak.upgrade()
                        && !extra.is_empty()
                    {
                        this.check_saved(extra);
                    }
                })
                .detach();
        }
        this
    }

    /// `setAudio(audio)`.
    pub fn set_audio(&self, audio: Audio) {
        self.settings
            .screen_record_audio
            .set(audio.name().to_owned());
    }

    /// `start()`: the countdown, then the recording.
    pub fn start(&self) {
        // `available` is `recorderFound`.
        if self.phase.get_untracked() != RecordPhase::Idle || !self.recorder_found.get_untracked() {
            return;
        }
        self.seconds_left.set(recording::COUNTDOWN_SECONDS as i32);
        self.phase.set(RecordPhase::Countdown);
        self.countdown.restart();
    }

    /// `cancel()`: the countdown stops.
    pub fn cancel(&self) {
        if self.phase.get_untracked() == RecordPhase::Countdown {
            self.countdown.stop();
            self.settle.stop();
            self.phase.set(RecordPhase::Idle);
        }
    }

    /// `stop()`: the countdown stops, or the recording ends (SIGINT).
    pub fn stop(&self) {
        match self.phase.get_untracked() {
            RecordPhase::Countdown => self.cancel(),
            RecordPhase::Recording => {
                if let Some(process) = self.process.borrow().as_ref()
                    && process.is_running()
                {
                    match process.kill(Signal::Int) {
                        Ok(()) => self.stop_sent.set(true),
                        Err(error) => log::warn!("screen record: {error}"),
                    }
                }
            }
            RecordPhase::Idle => {}
        }
    }

    /// The countdown's `onTriggered`.
    fn tick(&self) {
        self.seconds_left.set(self.seconds_left.get_untracked() - 1);
        if self.seconds_left.get_untracked() > 0 {
            return;
        }
        // The countdown is over: the shade gets out of the way, and the recording starts once it has closed.
        self.countdown.stop();
        self.shell_state.close_all();
        self.settle.restart();
    }

    /// `begin()`: the recorder starts.
    fn begin(&self) {
        if self.phase.get_untracked() != RecordPhase::Countdown {
            return;
        }
        let mut audio = self.options.get_untracked().audio;
        if audio != Audio::None && self.dry_run {
            log::info!(
                "quick settings: dry run, would record {} audio",
                audio.name()
            );
            audio = Audio::None;
        }
        let device = match audio {
            Audio::Device => self.audio.default_sink.get_untracked(),
            Audio::Microphone => self.audio.default_source.get_untracked(),
            Audio::None => None,
        }
        .map(|node| node.name)
        .unwrap_or_default();
        let folder = recording::videos_dir(self.user_dirs.as_deref(), &self.home);
        let file = format!("{folder}/{}", recording::file_name(crate::core::now_ms()));
        self.file.set(file.clone());
        self.last_error.set(String::new());
        let output = self
            .hyperwm
            .focused_monitor
            .get_untracked()
            .unwrap_or_default();
        let command = command_line(&folder, &self.recorder, &output, audio, &file, &device);
        self.phase.set(RecordPhase::Recording);
        self.stop_sent.set(false);
        let Some(event_loop) = EventLoop::current() else {
            self.ended(None, "no event loop");
            return;
        };
        let mut builder = ProcessBuilder::new(command);
        builder.stderr = StdioMode::Pipe;
        builder.collect = true;
        match Process::spawn(&event_loop, builder) {
            Ok(process) => {
                // `onProcessIdChanged`.
                self.pid_file.extra.set(file);
                self.pid_file.pid.set(process.pid());
                let weak = self.this.clone();
                process.on_exit(move |output| {
                    if let Some(this) = weak.upgrade() {
                        this.ended(Some(output), "");
                    }
                });
                *self.process.borrow_mut() = Some(process);
            }
            Err(error) => self.ended(None, &error.to_string()),
        }
    }

    /// The recorder's `onExited` (`output` `None`: it could not be started, `error` says why).
    fn ended(&self, output: Option<&Output>, error: &str) {
        // `onProcessIdChanged` (the process is gone).
        self.pid_file.extra.set(self.file.get_untracked());
        self.pid_file.pid.set(0);
        let (reading, said) = match output {
            Some(output) => {
                let text = String::from_utf8_lossy(&output.stderr);
                let lines: Vec<&str> = text.trim().split('\n').collect();
                let from = lines.len().saturating_sub(3);
                (
                    end_reading(&output.exit, self.stop_sent.get()),
                    lines[from..].join(" / "),
                )
            }
            None => (
                EndReading::Failed("exit status 127".to_owned()),
                error.to_owned(),
            ),
        };
        self.stop_sent.set(false);
        self.phase.set(RecordPhase::Idle);
        match reading {
            EndReading::Normal => {}
            EndReading::UnknownAfterStop => log::info!(
                "screen record: {}'s exit status is unknown (the compositor reaps child processes itself); \
                 after the stop the recording is judged by its file",
                self.recorder
            ),
            EndReading::Failed(status) => {
                log::warn!("screen record: {} quit ({status}): {said}", self.recorder);
                self.last_file.set(String::new());
                self.last_error.set(if said.is_empty() {
                    format!("The recorder quit ({status})")
                } else {
                    said
                });
                return;
            }
        }
        self.check_saved(&self.file.get_untracked());
    }

    /// `checkSaved(path)`: shows a recording as saved once its file is there and not empty.
    fn check_saved(&self, path: &str) {
        let written = std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0);
        if written {
            log::info!("screen record: saved {path}");
            self.last_file.set(path.to_owned());
            self.last_error.set(String::new());
        } else {
            log::warn!("screen record: {path} was not written");
            self.last_file.set(String::new());
            self.last_error.set("Nothing was recorded".to_owned());
        }
    }
}

/// `recording.normalizeOptions(Settings.screenRecord)` of the key `screen-record-audio`.
fn options_of(audio: &str) -> Options {
    recording::normalize_options(Some(&serde_json::json!({ "audio": audio })))
}

/// The recorder's command line: the videos folder made first, then `recording.command`.
fn command_line(
    folder: &str,
    recorder: &str,
    output: &str,
    audio: Audio,
    file: &str,
    device: &str,
) -> Vec<String> {
    let mut command: Vec<String> = [
        "sh",
        "-c",
        r#"mkdir -p "$1" && shift && exec "$@""#,
        "sh",
        folder,
    ]
    .iter()
    .map(|part| (*part).to_owned())
    .collect();
    command.extend(recording::command(recorder, output, audio, file, device));
    command
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{
        event_loop, fixture_program, program_log, run_for, run_until, shell_with, test_dir,
    };
    use crate::services::audio::AudioNode;

    /// SIGINT back to its default action in the test process, once. A test run started as a background job of a
    /// non-interactive shell (`cargo test &`) inherits SIGINT ignored, its children inherit that through `exec`, and a
    /// POSIX shell cannot trap a signal that was ignored on entry: the fixture recorder's `trap` would not take the
    /// tile's SIGINT and the recording would never end.
    fn deliver_sigint() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // SAFETY: `signal` with `SIG_DFL` installs no handler; it only resets the disposition, which the
            // process's threads (their masks block SIGINT around the event loops) share.
            let previous = unsafe { libc::signal(libc::SIGINT, libc::SIG_DFL) };
            assert_ne!(previous, libc::SIG_ERR, "SIGINT's default action");
        });
    }

    /// A stand-in recorder in `dir`: it logs its arguments, writes `content` into the file after `-f` (nothing when
    /// empty), and ends with 0 on SIGINT, as wf-recorder finishes its file.
    fn fixture_recorder(dir: &Path, content: &str) -> String {
        deliver_sigint();
        fixture_program(
            dir,
            "recorder",
            &format!(
                "file=''\nwhile [ $# -gt 0 ]; do [ \"$1\" = -f ] && file=\"$2\"; shift; done\n\
                 [ -n '{content}' ] && printf '%s' '{content}' > \"$file\"\n\
                 trap 'exit 0' INT\nwhile :; do sleep 0.05; done"
            ),
        )
    }

    /// A shell whose home, configuration and runtime directories are `dir`'s, with `recorder` and the videos folder
    /// `$HOME/Clips` (user-dirs.dirs).
    fn shell_in(dir: &Path, recorder: &str, dry_run: bool) -> crate::context::Shell {
        let config = dir.join("config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("user-dirs.dirs"),
            "XDG_VIDEOS_DIR=\"$HOME/Clips\"\n",
        )
        .unwrap();
        shell_with(DevHooks {
            recorder: Some(recorder.to_owned()),
            home: Some(dir.to_path_buf()),
            config_home: Some(config),
            runtime_dir: Some(dir.join("runtime")),
            dev_dryrun: dry_run,
            ..DevHooks::default()
        })
    }

    #[test]
    fn options_and_availability() {
        let dir = test_dir("recorder-options");
        let shell = shell_in(&dir, &dir.join("no-recorder").display().to_string(), false);
        let recorder = shell.screen_recorder();
        assert!(!recorder.available.get());
        recorder.start();
        assert_eq!(recorder.phase.get(), RecordPhase::Idle);
        assert_eq!(recorder.options.get().audio, Audio::None);
        recorder.set_audio(Audio::Microphone);
        assert_eq!(shell.settings.screen_record_audio.get(), "microphone");
        assert_eq!(recorder.options.get().audio, Audio::Microphone);
        // An unknown value is "none" (recording.normalizeOptions).
        shell.settings.screen_record_audio.set("loud".to_owned());
        assert_eq!(recorder.options.get().audio, Audio::None);
        assert_eq!(recorder.home, dir.display().to_string());

        let shell = shell_with(DevHooks {
            runtime_dir: Some(dir.join("runtime")),
            ..DevHooks::default()
        });
        assert_eq!(shell.screen_recorder().recorder, "wf-recorder");
        assert_eq!(shell.screen_recorder().home, "/tmp");
    }

    #[test]
    fn the_end_is_read_from_the_exit_and_the_stop() {
        let exit = |code: Option<i32>, signal: Option<i32>, timed_out: bool| ProcessExit {
            code,
            signal,
            timed_out,
        };
        assert_eq!(
            end_reading(&exit(Some(0), None, false), false),
            EndReading::Normal
        );
        assert_eq!(
            end_reading(&exit(None, Some(2), false), true),
            EndReading::Normal
        );
        assert_eq!(
            end_reading(&exit(Some(130), None, false), true),
            EndReading::Normal
        );
        assert_eq!(
            end_reading(&exit(Some(3), None, false), true),
            EndReading::Failed("exit status 3".to_owned())
        );
        assert_eq!(
            end_reading(&exit(None, Some(9), false), true),
            EndReading::Failed("exit status 137".to_owned())
        );
        // The compositor reaped the child (no code, no signal): after the shell's stop the file decides; without
        // one it is a failure whose status is unknown.
        assert_eq!(
            end_reading(&exit(None, None, false), true),
            EndReading::UnknownAfterStop
        );
        assert_eq!(
            end_reading(&exit(None, None, false), false),
            EndReading::Failed("exit status unknown".to_owned())
        );
        assert_eq!(
            end_reading(&exit(None, None, true), true),
            EndReading::Failed("timed out".to_owned())
        );
    }

    #[test]
    fn countdown_then_recording_then_saved() {
        let event_loop = event_loop();
        let dir = test_dir("recorder-record");
        let program = fixture_recorder(&dir, "frames");
        let shell = shell_in(&dir, &program, false);
        shell
            .services
            .hyperwm
            .focused_monitor
            .set(Some("OUT-1".to_owned()));
        shell.services.audio.default_sink.set(Some(AudioNode {
            id: 40,
            name: "test-sink".into(),
            is_sink: true,
            has_audio: true,
            ..AudioNode::default()
        }));
        shell.shell_state.shade_screen.set("HEADLESS-1".to_owned());
        let recorder = shell.screen_recorder();
        assert!(recorder.available.get());
        recorder.set_audio(Audio::Device);
        recorder.start();
        // RecordingController: 3, 2, 1.
        assert_eq!(recorder.phase.get(), RecordPhase::Countdown);
        assert!(recorder.starting.get());
        assert_eq!(recorder.seconds_left.get(), 3);
        run_until(&event_loop, Duration::from_secs(5), "2", || {
            recorder.seconds_left.get() == 2
        });
        run_until(&event_loop, Duration::from_secs(5), "1", || {
            recorder.seconds_left.get() == 1
        });
        assert_eq!(shell.shell_state.shade_screen.get(), "HEADLESS-1");
        run_until(&event_loop, Duration::from_secs(5), "0", || {
            recorder.seconds_left.get() == 0
        });
        // The countdown is over: the shade closes, the recording starts 550 ms later.
        assert_eq!(shell.shell_state.shade_screen.get(), "");
        assert_eq!(recorder.phase.get(), RecordPhase::Countdown);
        run_until(&event_loop, Duration::from_secs(5), "the recording", || {
            recorder.recording.get()
        });
        let file = recorder.file.get();
        let folder = format!("{}/Clips", dir.display());
        assert!(
            file.starts_with(&format!("{folder}/Screen recording ")),
            "{file}"
        );
        assert!(file.ends_with(".mp4"));
        run_until(
            &event_loop,
            Duration::from_secs(5),
            "the recorder's start",
            || !program_log(&dir, "recorder").is_empty(),
        );
        // recording.command: the focused output, the default sink's monitor, the file.
        assert_eq!(
            program_log(&dir, "recorder"),
            [format!("-o OUT-1 --audio=test-sink.monitor -f {file}")]
        );
        assert!(Path::new(&folder).is_dir(), "mkdir -p made the folder");
        run_until(&event_loop, Duration::from_secs(5), "the file", || {
            std::fs::metadata(&file).is_ok_and(|meta| meta.len() > 0)
        });
        // The tile stops it: SIGINT, the recorder finishes, the file is saved.
        recorder.stop();
        run_until(&event_loop, Duration::from_secs(10), "the end", || {
            recorder.phase.get() == RecordPhase::Idle
        });
        assert_eq!(recorder.last_file.get(), file);
        assert_eq!(recorder.last_error.get(), "");
    }

    #[test]
    fn nothing_written_and_a_failing_recorder() {
        let event_loop = event_loop();
        let dir = test_dir("recorder-empty");
        let program = fixture_recorder(&dir, "");
        let shell = shell_in(&dir, &program, false);
        let recorder = shell.screen_recorder();
        recorder.start();
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the recording",
            || recorder.recording.get(),
        );
        run_until(
            &event_loop,
            Duration::from_secs(5),
            "the recorder's start",
            || !program_log(&dir, "recorder").is_empty(),
        );
        // Without an output (no focused monitor) and without audio: `-f FILE` only.
        assert_eq!(
            program_log(&dir, "recorder"),
            [format!("-f {}", recorder.file.get())]
        );
        recorder.stop();
        run_until(&event_loop, Duration::from_secs(10), "the end", || {
            !recorder.recording.get()
        });
        assert_eq!(recorder.last_file.get(), "");
        assert_eq!(recorder.last_error.get(), "Nothing was recorded");

        let dir = test_dir("recorder-fails");
        let program = fixture_program(
            &dir,
            "recorder",
            "echo 'one' >&2; echo 'two' >&2; echo 'three' >&2; echo 'failed to open the output' >&2; exit 1",
        );
        let shell = shell_in(&dir, &program, false);
        let recorder = shell.screen_recorder();
        recorder.start();
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the recording",
            || recorder.recording.get(),
        );
        run_until(&event_loop, Duration::from_secs(10), "the failure", || {
            !recorder.recording.get()
        });
        // The recorder's last three lines.
        assert_eq!(
            recorder.last_error.get(),
            "two / three / failed to open the output"
        );
        assert_eq!(recorder.last_file.get(), "");

        let dir = test_dir("recorder-silent");
        let program = fixture_program(&dir, "recorder", "exit 3");
        let shell = shell_in(&dir, &program, false);
        let recorder = shell.screen_recorder();
        recorder.start();
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the recording",
            || recorder.recording.get(),
        );
        run_until(&event_loop, Duration::from_secs(10), "the failure", || {
            !recorder.recording.get()
        });
        assert_eq!(
            recorder.last_error.get(),
            "The recorder quit (exit status 3)"
        );
    }

    #[test]
    fn dry_run_records_without_audio_and_cancel() {
        let event_loop = event_loop();
        let dir = test_dir("recorder-dry");
        let program = fixture_recorder(&dir, "frames");
        let shell = shell_in(&dir, &program, true);
        shell.services.audio.default_source.set(Some(AudioNode {
            id: 41,
            name: "test-source".into(),
            has_audio: true,
            ..AudioNode::default()
        }));
        let recorder = shell.screen_recorder();
        recorder.set_audio(Audio::Microphone);
        // Cancelled during the countdown: nothing starts.
        recorder.start();
        run_for(&event_loop, Duration::from_millis(1100));
        assert_eq!(recorder.seconds_left.get(), 2);
        recorder.stop();
        assert_eq!(recorder.phase.get(), RecordPhase::Idle);
        run_for(&event_loop, Duration::from_millis(3000));
        assert_eq!(recorder.phase.get(), RecordPhase::Idle);
        assert!(program_log(&dir, "recorder").is_empty());

        recorder.start();
        run_until(
            &event_loop,
            Duration::from_secs(10),
            "the recording",
            || recorder.recording.get(),
        );
        run_until(
            &event_loop,
            Duration::from_secs(5),
            "the recorder's start",
            || !program_log(&dir, "recorder").is_empty(),
        );
        // The dry run leaves the microphone out.
        assert_eq!(
            program_log(&dir, "recorder"),
            [format!("-f {}", recorder.file.get())]
        );
        recorder.stop();
        run_until(&event_loop, Duration::from_secs(10), "the end", || {
            !recorder.recording.get()
        });
    }

    /// The tests that stop a fixture recorder with SIGINT, run again by the test binary in a child process that
    /// starts with SIGINT ignored (as a background job of a non-interactive shell does): they still pass.
    #[test]
    fn the_sigint_tests_pass_when_sigint_was_ignored_at_start() {
        use std::os::unix::process::CommandExt;
        let tests = [
            "core::screen_recorder::tests::countdown_then_recording_then_saved",
            "core::screen_recorder::tests::nothing_written_and_a_failing_recorder",
            "core::screen_recorder::tests::dry_run_records_without_audio_and_cancel",
        ];
        let mut command =
            std::process::Command::new(std::env::current_exe().expect("the test binary"));
        command
            .args(["--exact", "--test-threads=3"])
            .args(tests)
            .env_clear()
            .stdin(std::process::Stdio::null());
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        hypertk::core::reset_mask_in_child(&mut command);
        // SAFETY: the hook runs in the forked child before `exec` and only calls `signal(2)` with `SIG_IGN`, which is
        // async-signal-safe and allocates nothing.
        unsafe {
            command.pre_exec(|| {
                if libc::signal(libc::SIGINT, libc::SIG_IGN) == libc::SIG_ERR {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        // The child's tests bound their own waits (run_until).
        let output = command.output().expect("the test binary runs");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("test result: ok. 3 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn command_line_of_the_qml() {
        assert_eq!(
            command_line(
                "/data/Videos",
                "wf-recorder",
                "DP-1",
                Audio::Microphone,
                "/data/Videos/a.mp4",
                "mic"
            ),
            [
                "sh",
                "-c",
                r#"mkdir -p "$1" && shift && exec "$@""#,
                "sh",
                "/data/Videos",
                "wf-recorder",
                "-o",
                "DP-1",
                "--audio=mic",
                "-f",
                "/data/Videos/a.mp4"
            ]
        );
    }
}
