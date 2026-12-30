// hyper-shell, no QML counterpart: the screensaver's headless tests (docs/SHELL-P5.md section 16): the timeline with
// `FakeIdleSource` on real timers of the loop (a second of the timeouts shortened to a millisecond: the screensaver's
// timeout of 50 ms, the dismiss watch of 1 ms), the fake video backend, in-memory settings and an idle policy that is
// not started (its `screensaver_timeout`, `gamepad` and `screensaver_commands` are what the screensaver follows); and a
// `ScreensaverContent` in a headless window. The expectations are mpvbackground's rules (its app.rs, activity.rs and
// DESIGN.md) as docs/SHELL-P5.md section 9 restates them, never the code's own output.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use hypertk::Prop;
use hypertk::core::EventLoop;
use hypertk::core::geom::{Point, Size};
use hypertk::input::{Button, DeviceClass, Keysym, MotionAction, Scroll, ScrollSource};
use hypertk::testing::HeadlessWindow;
use hypertk_svc_hardware::{GamepadInfo, GamepadsChange};

use super::dismissal::SCREENSAVER_OFF;
use super::window::ScreensaverContent;
use super::*;
use crate::context::{HeadlessOptions, ShellContext};
use crate::core::nm_connections::test_support::{event_loop, run_for, run_until, test_dir};
use crate::idle::gamepads::GamepadActivity;
use crate::idle::screensaver_service::ScreenSaverService;
use crate::idle::settings::IdleSettings;
use crate::idle::source::DisplayPower;
use crate::idle::source::fake::{FakeIdleSource, RecordingDisplayPower, headless_with_screens};
use crate::idle::system::IdleSystem;
use crate::idle::{IdleParts, LockLink};
use crate::wallpaper::video::VideoWallpaperParts;
use crate::wallpaper::video::notice::Notice;
use crate::wallpaper::video::playback::fake::{FakeVideoBackend, capture_log_lines};
use crate::wallpaper::video::playback::{PlayerFailure, ProbeResult, VideoPlayer};
use crate::wallpaper::video::settings::WallpaperVideoSettings;

const LIMIT: Duration = Duration::from_secs(5);
/// The screensaver's timeout in the tests' milliseconds.
const TIMEOUT: u32 = 50;

struct Harness {
    event_loop: EventLoop,
    _shell: Shell,
    /// The context's screens.
    screens: Prop<Vec<String>>,
    source: Rc<FakeIdleSource>,
    policy: Rc<IdlePolicy>,
    /// The policy's gamepads (headless: changes are applied by the tests).
    gamepads: Rc<GamepadActivity>,
    idle_settings: Rc<IdleSettings>,
    locked: Prop<bool>,
    fullscreen: Prop<Vec<String>>,
    backend: Rc<FakeVideoBackend>,
    wallpaper: Rc<VideoWallpaper>,
    screensaver: Rc<Screensaver>,
}

impl Harness {
    /// Two screens, the screensaver's timeout 50 ms (in the tests' unit), `configure` sets the settings; started.
    fn new(configure: impl FnOnce(&ScreensaverSettings, &IdleSettings)) -> Harness {
        let event_loop = event_loop();
        let (shell, screens) = headless_with_screens(&["DP-3", "HDMI-A-1"]);
        let idle_settings = IdleSettings::in_memory();
        idle_settings.screensaver_ac.set(TIMEOUT);
        let settings = ScreensaverSettings::in_memory();
        configure(&settings, &idle_settings);
        let source = FakeIdleSource::new(true);
        let locked = Prop::new(false);
        let gamepads = GamepadActivity::headless();
        let policy = IdlePolicy::with_parts(
            &shell,
            IdleParts {
                settings: idle_settings.clone(),
                source: Some(source.clone() as Rc<dyn IdleSource>),
                display_power: Rc::new(RecordingDisplayPower::default()) as Rc<dyn DisplayPower>,
                system: IdleSystem::headless(),
                screensaver_service: ScreenSaverService::headless(),
                gamepads: gamepads.clone(),
                lock: LockLink::new(locked.read_only(), || {}),
                keep_awake: Prop::new(false).read_only(),
            },
        );
        let fullscreen = Prop::new(Vec::new());
        let fullscreen_outputs = FullscreenOutputs::fixed(fullscreen.clone());
        let wallpaper = VideoWallpaper::with_parts(
            &shell,
            VideoWallpaperParts {
                settings: WallpaperVideoSettings::in_memory(),
                backend: None,
                fullscreen: fullscreen_outputs.clone(),
                displays_off: policy.displays_off.clone(),
            },
        );
        let backend = FakeVideoBackend::new();
        let screensaver = Screensaver::with_parts(
            &shell,
            ScreensaverParts {
                settings,
                policy: policy.clone(),
                wallpaper: wallpaper.clone(),
                fullscreen: fullscreen_outputs,
                source: Some(source.clone() as Rc<dyn IdleSource>),
                backend: Some(backend.clone() as Rc<dyn VideoBackend>),
                windows: false,
            },
        );
        screensaver.set_time_unit(Duration::from_millis(1));
        screensaver.start();
        Harness {
            event_loop,
            _shell: shell,
            screens,
            source,
            policy,
            gamepads,
            idle_settings,
            locked,
            fullscreen,
            backend,
            wallpaper,
            screensaver,
        }
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, LIMIT, what, done);
    }

    fn run_for(&self, millis: u64) {
        run_for(&self.event_loop, Duration::from_millis(millis));
    }

    fn shown(&self) -> bool {
        self.screensaver.shown.get()
    }

    fn state(&self) -> &'static str {
        self.screensaver.state.get()
    }

    /// Input on the seat once the dismiss watch had its quiet second (1 ms here): the watch resumes.
    fn input_after_quiet(&self) {
        self.until("the dismiss watch's quiet second", || {
            self.source.watches().iter().any(|(timeout, honor, idle)| {
                *timeout == Duration::from_millis(1) && !*honor && *idle
            })
        });
        self.source.input();
    }

    fn request(&self, request: Request) -> String {
        self.screensaver.handle_request(request)
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn shown_after_the_timeout_and_hidden_by_input() {
    let harness = Harness::new(|_, _| {});
    let screensaver = &harness.screensaver;
    assert_eq!(harness.state(), "waiting");
    // The idle timer honours inhibitors (a video player keeps the screensaver away).
    assert_eq!(
        harness.source.watches(),
        [(Duration::from_millis(u64::from(TIMEOUT)), true, false)]
    );
    let started = Instant::now();
    harness.until("the screensaver", || harness.shown());
    assert!(started.elapsed() >= Duration::from_millis(u64::from(TIMEOUT) - 5));
    assert_eq!(harness.state(), "shown");
    assert_eq!(screensaver.status()["forced"], false);
    // The automatic mode covers every screen; the wallpapers under it pause; the policy knows.
    assert_eq!(screensaver.shown_on.get(), names(&["DP-3", "HDMI-A-1"]));
    assert_eq!(
        harness.wallpaper.under_screensaver.get(),
        names(&["DP-3", "HDMI-A-1"])
    );
    assert!(harness.policy.screensaver_shown.get());
    // While shown: the dismiss watch, input only.
    assert_eq!(harness.source.watches().len(), 1);
    assert_eq!(harness.source.watches()[0].0, Duration::from_millis(1));
    assert!(!harness.source.watches()[0].1);

    harness.input_after_quiet();
    let dismissed = Instant::now();
    assert!(!harness.shown());
    assert_eq!(harness.state(), "waiting");
    assert!(screensaver.shown_on.get().is_empty());
    assert!(harness.wallpaper.under_screensaver.get().is_empty());
    assert!(!harness.policy.screensaver_shown.get());
    assert_eq!(
        harness.source.watches(),
        [(Duration::from_millis(u64::from(TIMEOUT)), true, false)],
        "the whole timeout again"
    );
    // Not back before a whole timeout.
    harness.run_for(u64::from(TIMEOUT) / 2);
    assert!(!harness.shown());
    harness.until("the screensaver again", || harness.shown());
    assert!(dismissed.elapsed() >= Duration::from_millis(u64::from(TIMEOUT) - 5));
}

#[test]
fn gamepad_activity_dismisses_and_rearms() {
    let harness = Harness::new(|_, _| {});
    harness.until("the screensaver", || harness.shown());
    harness.policy.gamepad.emit(());
    assert!(!harness.shown(), "a gamepad dismisses");
    assert_eq!(harness.state(), "waiting");
    // While waiting, gamepad activity counts the timeout again.
    for _ in 0..6 {
        harness.run_for(u64::from(TIMEOUT) / 2);
        assert!(!harness.shown(), "held off by the gamepad");
        harness.policy.gamepad.emit(());
    }
    harness.until("the screensaver after the gamepad went quiet", || {
        harness.shown()
    });
}

#[test]
fn gamepad_activity_does_not_count_when_turned_off_with_manual_control() {
    let harness = Harness::new(|settings, _| {
        settings.manual_control.set(true);
        settings.gamepad_activity.set(false);
    });
    harness
        .gamepads
        .apply(&GamepadsChange::Added(pad("event20")), || 1);
    assert_eq!(harness.request(Request::Activate), "ok");
    harness.policy.gamepad.emit(());
    assert!(harness.shown());
    assert_eq!(harness.screensaver.status()["gamepads"], 0);
}

/// A gamepad as hypertk-svc-hardware reports it.
fn pad(node: &str) -> GamepadInfo {
    GamepadInfo {
        path: PathBuf::from(format!("/dev/input/{node}")),
        name: "Test pad".to_owned(),
    }
}

#[test]
fn status_counts_gamepads_only_while_they_count() {
    // mpvbackground's `gamepads` status member: the open gamepads while `gamepad_watch_wanted` (the screensaver on
    // and `effective_gamepad_activity`), else 0 (its test no_idle_timer_and_no_gamepads_while_the_screensaver_is_off;
    // docs/SHELL-P5.md section 9, Status).
    let harness = Harness::new(|_, _| {});
    let settings = &harness.screensaver.settings;
    harness
        .gamepads
        .apply(&GamepadsChange::Added(pad("event20")), || 1);
    harness
        .gamepads
        .apply(&GamepadsChange::Added(pad("event21")), || 2);
    assert_eq!(
        harness.screensaver.status()["gamepads"],
        2,
        "automatic mode counts gamepads"
    );
    settings.enabled.set(false);
    assert_eq!(
        harness.screensaver.status()["gamepads"],
        0,
        "no gamepads while the screensaver is off"
    );
    settings.enabled.set(true);
    assert_eq!(harness.screensaver.status()["gamepads"], 2);
    settings.manual_control.set(true);
    settings.gamepad_activity.set(false);
    assert_eq!(
        harness.screensaver.status()["gamepads"],
        0,
        "manual control without gamepad activity"
    );
    settings.gamepad_activity.set(true);
    assert_eq!(
        harness.screensaver.status()["gamepads"],
        2,
        "manual control with gamepad activity"
    );
    harness
        .gamepads
        .apply(&GamepadsChange::Removed(pad("event20")), || 1);
    assert_eq!(
        harness.screensaver.status()["gamepads"],
        1,
        "the count follows the service"
    );
}

#[test]
fn a_timeout_of_zero_never_shows_it_automatically() {
    let harness = Harness::new(|_, idle| idle.screensaver_ac.set(0));
    assert!(!harness.screensaver.has_watch());
    harness.run_for(150);
    assert!(!harness.shown());
    assert_eq!(harness.request(Request::Activate), "ok");
    assert!(harness.shown());
    assert_eq!(harness.screensaver.status()["forced"], true);
    assert!(harness.screensaver.has_watch(), "the dismiss watch");
    assert_eq!(harness.request(Request::Deactivate), "ok");
    assert!(!harness.shown());
    assert!(!harness.screensaver.has_watch());
}

#[test]
fn the_policy_gates_the_timeout() {
    // The lock screen makes the policy's timeout 0: the timer goes; unlocked, it counts from then.
    let harness = Harness::new(|_, _| {});
    harness.locked.set(true);
    assert_eq!(harness.policy.screensaver_timeout.get(), 0);
    assert!(!harness.screensaver.has_watch());
    harness.run_for(150);
    assert!(!harness.shown());
    harness.locked.set(false);
    assert!(harness.screensaver.has_watch());
    harness.until("the screensaver", || harness.shown());
    // A change of the timeout while shown waits for the next re-arm (no restart of the video).
    let players = harness.backend.players.borrow().len();
    harness.idle_settings.screensaver_ac.set(TIMEOUT * 2);
    assert!(harness.shown());
    assert_eq!(harness.backend.players.borrow().len(), players);
    harness.input_after_quiet();
    assert_eq!(
        harness.source.watches(),
        [(Duration::from_millis(u64::from(TIMEOUT * 2)), true, false)]
    );
}

#[test]
fn held_back_while_a_fullscreen_window_is_on_a_covered_screen() {
    let harness = Harness::new(|_, _| {});
    harness.fullscreen.set(names(&["HDMI-A-1"]));
    harness.until("the hold-back", || harness.state() == "gated");
    assert!(!harness.shown());
    assert!(harness.screensaver.is_polling());
    harness.run_for(u64::from(TIMEOUT) * 2);
    assert_eq!(harness.state(), "gated", "held while the window stays");
    // Gone: a whole timeout counts again from then.
    harness.fullscreen.set(Vec::new());
    let gone = Instant::now();
    assert_eq!(harness.state(), "waiting");
    assert!(!harness.screensaver.is_polling());
    harness.until("the screensaver", || harness.shown());
    assert!(gone.elapsed() >= Duration::from_millis(u64::from(TIMEOUT) - 5));
}

#[test]
fn a_fullscreen_window_on_an_uncovered_screen_does_not_hold_back() {
    let harness = Harness::new(|settings, _| {
        settings.manual_control.set(true);
        settings.outputs.set(names(&["DP-3"]));
    });
    harness.fullscreen.set(names(&["HDMI-A-1"]));
    harness.until("the screensaver", || harness.shown());
    // Manual control covers the chosen screens only; the other one's wallpaper plays on.
    assert_eq!(harness.screensaver.shown_on.get(), names(&["DP-3"]));
    assert_eq!(harness.wallpaper.under_screensaver.get(), names(&["DP-3"]));
}

/// docs/SHELL-P5.md section 9 ("screens that appear while shown get one, screens that go lose theirs"), after
/// mpvbackground's DESIGN.md "Overlay surfaces": an output that appears while the screensaver is shown gets a surface
/// if the screensaver covers it; one that goes loses its surface; the wallpapers under it follow.
#[test]
fn screens_that_come_and_go_while_shown() {
    let harness = Harness::new(|_, _| {});
    let screensaver = &harness.screensaver;
    // Hidden: a new screen gets nothing.
    harness.screens.set(names(&["DP-3", "HDMI-A-1", "DP-1"]));
    assert!(screensaver.shown_on.get().is_empty());
    assert!(harness.wallpaper.under_screensaver.get().is_empty());
    harness.until("the screensaver", || harness.shown());
    assert_eq!(
        screensaver.shown_on.get(),
        names(&["DP-3", "HDMI-A-1", "DP-1"])
    );
    // One goes while shown: it loses its surface, the others stay.
    harness.screens.set(names(&["DP-3", "DP-1"]));
    assert!(harness.shown());
    assert_eq!(screensaver.shown_on.get(), names(&["DP-3", "DP-1"]));
    assert_eq!(
        harness.wallpaper.under_screensaver.get(),
        names(&["DP-3", "DP-1"])
    );
    // One appears while shown: covered (automatic mode covers every output), it gets one.
    harness.screens.set(names(&["DP-3", "DP-1", "HDMI-A-1"]));
    assert_eq!(
        screensaver.shown_on.get(),
        names(&["DP-3", "DP-1", "HDMI-A-1"])
    );
    assert_eq!(
        harness.wallpaper.under_screensaver.get(),
        names(&["DP-3", "DP-1", "HDMI-A-1"])
    );
    assert_eq!(
        screensaver.status()["shown_on"],
        serde_json::json!(["DP-3", "DP-1", "HDMI-A-1"])
    );
    // Every screen gone: still shown (only input or a request hides it), on nothing.
    harness.screens.set(Vec::new());
    assert!(harness.shown());
    assert!(screensaver.shown_on.get().is_empty());
    harness.screens.set(names(&["DP-3"]));
    assert_eq!(screensaver.shown_on.get(), names(&["DP-3"]));
    // Hidden by input: screens that change afterwards get nothing.
    harness.input_after_quiet();
    assert!(!harness.shown());
    harness.screens.set(names(&["DP-3", "HDMI-A-1"]));
    assert!(screensaver.shown_on.get().is_empty());
    assert!(harness.wallpaper.under_screensaver.get().is_empty());
}

/// The same with manual control and a chosen output: only that output gets a surface when it appears.
#[test]
fn a_chosen_screen_that_appears_while_shown_gets_one() {
    let harness = Harness::new(|settings, _| {
        settings.manual_control.set(true);
        settings.outputs.set(names(&["HDMI-A-1"]));
    });
    let screensaver = &harness.screensaver;
    harness.screens.set(names(&["DP-3"]));
    harness.until("the screensaver", || harness.shown());
    // The chosen output is not connected: nothing is covered.
    assert!(screensaver.shown_on.get().is_empty());
    // Another output appears: not chosen, nothing.
    harness.screens.set(names(&["DP-3", "DP-1"]));
    assert!(screensaver.shown_on.get().is_empty());
    // The chosen one appears: it gets a surface, the others do not.
    harness.screens.set(names(&["DP-3", "HDMI-A-1", "DP-1"]));
    assert_eq!(screensaver.shown_on.get(), names(&["HDMI-A-1"]));
    assert_eq!(
        harness.wallpaper.under_screensaver.get(),
        names(&["HDMI-A-1"])
    );
    harness.screens.set(names(&["DP-3"]));
    assert!(screensaver.shown_on.get().is_empty());
    assert!(harness.wallpaper.under_screensaver.get().is_empty());
}

#[test]
fn manual_control_ignores_input_and_kill_hides() {
    let harness = Harness::new(|settings, _| settings.manual_control.set(true));
    harness.until("the screensaver", || harness.shown());
    harness.input_after_quiet();
    assert!(harness.shown(), "input does not hide it");
    harness.policy.gamepad.emit(());
    assert!(harness.shown(), "nor does a gamepad");
    harness
        .screensaver
        .surface_event(SurfaceEvent::Input("key"));
    assert!(harness.shown(), "nor surface input");
    assert_eq!(harness.request(Request::Deactivate), "ok");
    assert!(!harness.shown());
}

#[test]
fn requests_while_off_are_refused() {
    let harness = Harness::new(|settings, _| settings.enabled.set(false));
    assert!(!harness.screensaver.has_watch(), "no idle timer while off");
    assert_eq!(harness.request(Request::Activate), SCREENSAVER_OFF);
    assert_eq!(harness.request(Request::Toggle), SCREENSAVER_OFF);
    assert!(!harness.shown());
    assert_eq!(harness.request(Request::Deactivate), "ok");
    assert_eq!(harness.request(Request::Reload), "ok");
    let status: serde_json::Value =
        serde_json::from_str(&harness.request(Request::Status)).unwrap();
    assert_eq!(status["screensaver_enabled"], false);
    assert_eq!(status["state"], "waiting");
    // The policy's SetActive(true) is refused too.
    harness
        .policy
        .screensaver_commands
        .emit(ScreensaverCommand::Activate);
    assert!(!harness.shown());
}

#[test]
fn turning_it_off_while_shown_hides_it() {
    let harness = Harness::new(|_, _| {});
    assert_eq!(harness.request(Request::Activate), "ok");
    assert!(harness.shown());
    harness.screensaver.settings.enabled.set(false);
    assert!(!harness.shown());
    assert!(!harness.screensaver.has_watch());
    harness.run_for(u64::from(TIMEOUT) * 2);
    assert!(!harness.shown());
    harness.screensaver.settings.enabled.set(true);
    harness.until("the screensaver once on again", || harness.shown());
}

#[test]
fn the_policy_hides_and_activates_it() {
    let harness = Harness::new(|_, _| {});
    harness
        .policy
        .screensaver_commands
        .emit(ScreensaverCommand::Activate);
    assert!(harness.shown());
    assert_eq!(harness.screensaver.status()["forced"], true);
    harness
        .policy
        .screensaver_commands
        .emit(ScreensaverCommand::Hide("the displays went off"));
    assert!(!harness.shown());
    assert!(!harness.policy.screensaver_shown.get());
}

#[test]
fn a_toggle_right_after_an_input_dismissal_stays_hidden() {
    let harness = Harness::new(|_, _| {});
    assert_eq!(harness.request(Request::Toggle), "ok");
    assert!(harness.shown());
    assert_eq!(harness.request(Request::Toggle), "ok");
    assert!(!harness.shown());
    // SUPER of SUPER+O resumes the seat first: the toggle that follows is absorbed, the next one shows it.
    assert_eq!(harness.request(Request::Activate), "ok");
    harness.input_after_quiet();
    assert!(!harness.shown());
    assert_eq!(harness.request(Request::Toggle), "ok");
    assert!(!harness.shown(), "absorbed");
    assert_eq!(harness.request(Request::Toggle), "ok");
    assert!(harness.shown(), "taken once");
    // A surface input dismissal is no keybind: the toggle after it works.
    std::thread::sleep(dismissal::INPUT_GRACE);
    harness
        .screensaver
        .surface_event(SurfaceEvent::Input("button"));
    assert!(!harness.shown());
    assert_eq!(harness.request(Request::Toggle), "ok");
    assert!(harness.shown());
}

#[test]
fn surface_input_counts_only_after_the_grace_period() {
    let harness = Harness::new(|_, _| {});
    assert_eq!(harness.request(Request::Activate), "ok");
    harness
        .screensaver
        .surface_event(SurfaceEvent::Input("key"));
    assert!(harness.shown(), "within the grace period");
    std::thread::sleep(dismissal::INPUT_GRACE);
    harness
        .screensaver
        .surface_event(SurfaceEvent::Input("key"));
    assert!(!harness.shown());
    // Hidden, surface input does nothing.
    harness
        .screensaver
        .surface_event(SurfaceEvent::Input("key"));
    assert_eq!(harness.state(), "waiting");
}

#[test]
fn reload_probes_again_and_restarts_it_while_shown() {
    let harness = Harness::new(|_, _| {});
    let dir = test_dir("screensaver-reload");
    let video = dir.join("clip.mp4");
    std::fs::write(&video, b"not really a video").unwrap();
    harness
        .screensaver
        .settings
        .video
        .set(video.display().to_string());
    harness.until("the probe", || !harness.screensaver.probe.pending.get());
    assert_eq!(harness.backend.probed.borrow().len(), 1);
    assert_eq!(harness.request(Request::Activate), "ok");
    assert_eq!(harness.request(Request::Reload), "ok");
    assert!(harness.shown(), "a reload keeps it shown (Hide, Show)");
    assert_eq!(
        harness.screensaver.status()["forced"],
        true,
        "and keeps it forced"
    );
    harness.until("the forced probe", || {
        harness.backend.probed.borrow().len() == 2
    });
    assert_eq!(harness.backend.probed.borrow()[1], video);
}

#[test]
fn status_fields() {
    let harness = Harness::new(|settings, _| settings.manual_control.set(true));
    let status = harness.screensaver.status();
    assert_eq!(status["screensaver_enabled"], true);
    assert_eq!(status["state"], "waiting");
    assert_eq!(status["forced"], false);
    assert_eq!(status["outputs"], serde_json::json!(["DP-3", "HDMI-A-1"]));
    assert_eq!(status["shown_on"], serde_json::json!([]));
    assert_eq!(status["video"], serde_json::Value::Null);
    assert_eq!(status["video_hdr"], false);
    assert_eq!(status["notice"], "No video selected");
    assert_eq!(status["gamepads"], 0);
    assert_eq!(status["manual_control"], true);
    assert_eq!(status["idle_timeout_secs"], TIMEOUT);
    assert_eq!(status["color_management"], false);
    assert_eq!(
        status["wallpaper"],
        harness.wallpaper.status(&names(&["DP-3", "HDMI-A-1"]))
    );
    // `idle_timeout_secs` is the power source's value, not gated by the lock.
    harness.locked.set(true);
    assert_eq!(harness.screensaver.status()["idle_timeout_secs"], TIMEOUT);
    // A missing file.
    harness
        .screensaver
        .settings
        .video
        .set("/nonexistent/clip.mp4".to_owned());
    let status = harness.screensaver.status();
    assert_eq!(status["video"], "/nonexistent/clip.mp4");
    assert_eq!(
        status["notice"],
        "Video file not found (/nonexistent/clip.mp4)"
    );
    // The IPC answer is the same JSON.
    let answer: serde_json::Value =
        serde_json::from_str(&harness.request(Request::Status)).unwrap();
    assert_eq!(answer, harness.screensaver.status());
}

#[test]
fn stop_hides_it_and_drops_the_timer() {
    let harness = Harness::new(|_, _| {});
    assert_eq!(harness.request(Request::Activate), "ok");
    harness.screensaver.stop();
    assert!(!harness.shown());
    assert!(!harness.screensaver.has_watch());
    assert!(!harness.policy.screensaver_shown.get());
    assert_eq!(harness.request(Request::Activate), "ok");
    assert!(!harness.shown(), "stopped: inputs are not handled");
}

/// A content in a headless window, the events it reports.
struct ContentHarness {
    _event_loop: EventLoop,
    shell: Shell,
    window: HeadlessWindow,
    content: Rc<ScreensaverContent>,
    events: Rc<RefCell<Vec<&'static str>>>,
}

impl ContentHarness {
    fn new() -> ContentHarness {
        let event_loop = event_loop();
        let shell = ShellContext::headless(HeadlessOptions::default());
        let window = HeadlessWindow::new(Size::new(800.0, 600.0));
        let events = Rc::new(RefCell::new(Vec::new()));
        let on_event: Rc<dyn Fn(SurfaceEvent)> = {
            let events = events.clone();
            Rc::new(move |SurfaceEvent::Input(what)| events.borrow_mut().push(what))
        };
        let content =
            ScreensaverContent::new(&shell, &window.content_item(), "HEADLESS-1", on_event);
        ContentHarness {
            _event_loop: event_loop,
            shell,
            window,
            content,
            events,
        }
    }

    fn past_grace(&self) {
        self.content.mark_shown(
            Instant::now()
                .checked_sub(Duration::from_secs(1))
                .expect("an instant a second ago"),
        );
    }

    fn events(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    fn key(&self, name: &str) {
        let keysym = Keysym::from_name(name).unwrap_or_else(|| panic!("the keysym {name}"));
        self.window
            .press_key(keysym, 0, None, Duration::from_millis(10));
    }

    fn hover(&self, action: MotionAction, x: f32, y: f32) {
        self.window.motion(
            action,
            DeviceClass::Mouse,
            Point::new(x, y),
            Duration::from_millis(20),
        );
    }
}

#[test]
fn surface_input_waits_for_the_grace_period() {
    let harness = ContentHarness::new();
    harness.content.mark_shown(Instant::now());
    harness.key("a");
    harness.window.mouse(
        MotionAction::Down,
        Button::Primary,
        Point::new(5.0, 5.0),
        Duration::from_millis(30),
    );
    assert!(
        harness.events().is_empty(),
        "stray input of the keybind that showed it"
    );
    harness.past_grace();
    harness.key("a");
    assert_eq!(harness.events(), ["key"]);
}

#[test]
fn modifier_keys_do_not_count_other_keys_do() {
    let harness = ContentHarness::new();
    harness.past_grace();
    for name in ["Shift_L", "Super_L", "Control_R"] {
        harness.key(name);
    }
    assert!(harness.events().is_empty());
    harness.key("a");
    harness.key("Escape");
    // A press counts, its release does not.
    assert_eq!(harness.events(), ["key", "key"]);
}

#[test]
fn buttons_and_scrolling_count() {
    let harness = ContentHarness::new();
    harness.past_grace();
    let at = Point::new(100.0, 100.0);
    harness.window.mouse(
        MotionAction::Down,
        Button::Primary,
        at,
        Duration::from_millis(10),
    );
    harness.window.mouse(
        MotionAction::Up,
        Button::Primary,
        at,
        Duration::from_millis(20),
    );
    assert_eq!(harness.events(), ["button"]);
    harness.window.scroll(
        DeviceClass::Mouse,
        at,
        Scroll {
            source: ScrollSource::Wheel,
            delta: Point::new(0.0, 15.0),
            value120: (0, 120),
            stop: false,
            inverted: false,
        },
        Duration::from_millis(30),
    );
    assert_eq!(harness.events(), ["scroll"]);
}

#[test]
fn motion_counts_beyond_the_slop_and_never_first() {
    let harness = ContentHarness::new();
    harness.past_grace();
    harness.hover(MotionAction::HoverEnter, 100.0, 100.0);
    harness.hover(MotionAction::HoverMove, 500.0, 500.0);
    assert!(
        harness.events().is_empty(),
        "the first motion after entering never counts"
    );
    harness.hover(MotionAction::HoverMove, 110.0, 110.0);
    harness.hover(MotionAction::HoverMove, 116.0, 100.0);
    assert!(
        harness.events().is_empty(),
        "within 16 px of where it entered"
    );
    harness.hover(MotionAction::HoverMove, 112.0, 112.0);
    assert_eq!(harness.events(), ["motion"]);
    // Left and entered again: counted from the new place.
    harness.hover(MotionAction::HoverExit, 112.0, 112.0);
    harness.hover(MotionAction::HoverEnter, 300.0, 300.0);
    harness.hover(MotionAction::HoverMove, 301.0, 301.0);
    harness.hover(MotionAction::HoverMove, 310.0, 310.0);
    assert!(harness.events().is_empty());
    harness.hover(MotionAction::HoverMove, 320.0, 300.0);
    assert_eq!(harness.events(), ["motion"]);
}

#[test]
fn the_content_shows_black_a_notice_or_the_video() {
    let harness = ContentHarness::new();
    assert_eq!(harness.content.shows().name(), "black");
    assert!(!harness.content.notice_view().item.visible.get());
    harness
        .content
        .show(Shows::Notice(Notice::NoVideo(Role::Screensaver)));
    assert_eq!(harness.content.shows().name(), "notice");
    assert!(harness.content.notice_view().item.visible.get());
    assert_eq!(
        harness.content.notice_view().notice.get(),
        Some(Notice::NoVideo(Role::Screensaver))
    );
    let backend = FakeVideoBackend::new();
    let request = PlayerRequest {
        path: PathBuf::from("/videos/a.mp4"),
        hdr: Default::default(),
        role: Role::Screensaver,
        screen: "HEADLESS-1".to_owned(),
    };
    assert!(harness.content.black.visible.get(), "black behind a notice");
    let player = backend.player(&request).unwrap();
    let item = player.item();
    harness.content.show(Shows::Video(player));
    assert_eq!(harness.content.shows().name(), "video");
    assert!(!harness.content.notice_view().item.visible.get());
    assert_eq!(item.parent().as_ref(), Some(&harness.content.item));
    assert_eq!(backend.live_players("HEADLESS-1").len(), 1);
    // Under a video the content's black is hidden: the player's item draws its own black, or nothing over its HDR
    // subsurface under the (transparent) window, which would show black otherwise.
    assert!(
        !harness.content.black.visible.get(),
        "no black under a video"
    );
    harness.content.show(Shows::Black);
    assert!(harness.content.black.visible.get(), "black again");
    assert!(item.parent().is_none(), "the player's item leaves the tree");
    assert!(
        backend.live_players("HEADLESS-1").is_empty(),
        "and the player goes"
    );
    let _ = &harness.shell;
}

#[test]
fn a_screen_shows_what_the_probe_says() {
    let harness = Harness::new(|_, _| {});
    let content = ContentHarness::new();
    let screensaver = &harness.screensaver;
    // No video: the notice.
    let (shows, _) = screensaver.shows_for("DP-3", &content.content);
    match shows {
        Shows::Notice(notice) => assert_eq!(notice, Notice::NoVideo(Role::Screensaver)),
        other => panic!("expected the notice, got {}", other.name()),
    }
    // A missing file.
    screensaver
        .settings
        .video
        .set("/nonexistent/clip.mp4".to_owned());
    let (shows, _) = screensaver.shows_for("DP-3", &content.content);
    match shows {
        Shows::Notice(notice) => assert_eq!(notice.title(), "Video file not found"),
        other => panic!("expected the notice, got {}", other.name()),
    }
    // A file: black while the probe runs, then a player with the screensaver's HDR settings.
    let dir = test_dir("screensaver-shows");
    let video = dir.join("clip.mp4");
    std::fs::write(&video, b"not really a video").unwrap();
    harness.backend.hold_probes.set(true);
    screensaver.settings.hdr_peak_nits.set(600);
    screensaver.settings.video.set(video.display().to_string());
    assert!(screensaver.probe.pending.get());
    assert_eq!(
        screensaver.shows_for("DP-3", &content.content).0.name(),
        "black"
    );
    harness.backend.hold_probes.set(false);
    screensaver.handle_request(Request::Reload);
    harness.until("the probe", || !screensaver.probe.pending.get());
    let (shows, failure) = screensaver.shows_for("DP-3", &content.content);
    assert_eq!(shows.name(), "video");
    assert!(failure.is_some());
    let players = harness.backend.live_players("DP-3");
    assert_eq!(players.len(), 1);
    assert_eq!(players[0].request.path, video);
    assert_eq!(players[0].request.role, Role::Screensaver);
    assert_eq!(players[0].request.hdr.peak_nits, 600);
    content.content.show(shows);
    // The player gives up: the notice.
    players[0].fail(PlayerFailure::Error("decode error".to_owned()));
    match content.content.shows() {
        Shows::Notice(notice) => {
            assert_eq!(notice.title(), "Video format not supported");
            assert_eq!(
                notice.details()[1],
                "the video cannot be played: decode error"
            );
        }
        other => panic!("expected the notice, got {}", other.name()),
    }
    drop(failure);
    // Decoded only in software: the notice says so (mpvbackground's "cannot decode AV1").
    harness.backend.set_probe(
        &video,
        ProbeResult::SoftwareOnly {
            codec: "av1".to_owned(),
            hdr: false,
        },
    );
    screensaver.handle_request(Request::Reload);
    harness.until("the probe", || !screensaver.probe.pending.get());
    match screensaver.shows_for("DP-3", &content.content).0 {
        Shows::Notice(notice) => assert_eq!(
            notice.details()[1],
            "the graphics hardware cannot decode AV1"
        ),
        other => panic!("expected the notice, got {}", other.name()),
    }
}

/// docs/SHELL-P5.md section 7 and mpvbackground's `new_screen` line (`{name}: screensaver playing {path} (HDR path)`):
/// the line names the path the screen asks for when it is made (`wants_hdr_path`: an HDR video, passthrough, a
/// compositor that describes PQ surfaces with luminances, an output running PQ), not the player's subsurface, which
/// comes only once its item is in a mapped window (the line said "SDR path" for every HDR screen before).
#[test]
fn the_log_line_names_the_path_the_screen_asks_for() {
    let harness = Harness::new(|_, _| {});
    let screensaver = &harness.screensaver;
    let content = ContentHarness::new();
    let dir = test_dir("screensaver-hdr-path");
    let video = dir.join("hdr10.mkv");
    std::fs::write(&video, b"not really a video").unwrap();
    harness.backend.set_probe(
        &video,
        ProbeResult::Playable {
            codec: "hevc".to_owned(),
            hdr: true,
        },
    );
    harness.backend.color_management.set(true);
    harness
        .backend
        .pq_screens
        .borrow_mut()
        .push("DP-3".to_owned());
    screensaver.settings.video.set(video.display().to_string());
    harness.until("the probe", || !screensaver.probe.pending.get());
    assert!(screensaver.hdr_path_on("DP-3"));
    assert!(!screensaver.hdr_path_on("HDMI-A-1"), "an SDR output");
    let lines = capture_log_lines();
    let (on_pq, _failure_pq) = screensaver.shows_for("DP-3", &content.content);
    let (on_sdr, _failure_sdr) = screensaver.shows_for("HDMI-A-1", &content.content);
    assert_eq!(on_pq.name(), "video");
    assert_eq!(on_sdr.name(), "video");
    match lines {
        Some(lines) => {
            let lines = lines();
            let pq = format!("screensaver: DP-3: playing {} (HDR path)", video.display());
            let sdr = format!(
                "screensaver: HDMI-A-1: playing {} (SDR path)",
                video.display()
            );
            assert!(lines.iter().any(|line| line.contains(&pq)), "{lines:?}");
            assert!(lines.iter().any(|line| line.contains(&sdr)), "{lines:?}");
        }
        None => println!("skipped: another logger is installed, the log lines are not seen"),
    }
    // Every condition counts.
    harness.backend.color_management.set(false);
    assert!(!screensaver.hdr_path_on("DP-3"), "no colour management");
    harness.backend.color_management.set(true);
    screensaver.settings.hdr_mode.set("tonemap".to_owned());
    assert!(!screensaver.hdr_path_on("DP-3"), "tone-map mode");
    screensaver.settings.hdr_mode.set("passthrough".to_owned());
    assert!(screensaver.hdr_path_on("DP-3"));
    harness.backend.set_probe(
        &video,
        ProbeResult::Playable {
            codec: "hevc".to_owned(),
            hdr: false,
        },
    );
    screensaver.handle_request(Request::Reload);
    harness.until("the probe", || !screensaver.probe.pending.get());
    assert!(!screensaver.hdr_path_on("DP-3"), "an SDR video");
    // Decoded only in software: the notice, always SDR.
    harness.backend.set_probe(
        &video,
        ProbeResult::SoftwareOnly {
            codec: "hevc".to_owned(),
            hdr: true,
        },
    );
    screensaver.handle_request(Request::Reload);
    harness.until("the probe", || !screensaver.probe.pending.get());
    assert!(!screensaver.hdr_path_on("DP-3"), "a notice");
}

/// Decision 6 of the fix fleet: inside HyperWM the screensaver's video plays through the embedded backend, its frames
/// handed to the screensaver's own window as external images (the recording window stands in for
/// `set_external_image`), and the window goes back to its scene (black, the notice) when the player goes, as it does
/// when the screensaver hides (`ScreensaverWindow::close` releases the content first).
#[test]
fn the_video_plays_through_the_embedded_backend_and_goes_with_the_window() {
    use crate::wallpaper::video::embedded::test_support::{frame, recording_player};
    let harness = ContentHarness::new();
    let (player, window, released) = recording_player(
        vec![frame(0, false, 1), frame(1, true, 2)],
        "HEADLESS-1",
        "screensaver",
    );
    let weak = Rc::downgrade(&player);
    harness.content.show(Shows::Video(player.clone()));
    assert_eq!(harness.content.shows().name(), "video");
    // The poll timer's ticks: each frame becomes the window's whole content, SDR as sRGB and HDR as PQ/BT.2020.
    player.pump().tick();
    player.pump().tick();
    {
        let shown = window.shown.borrow();
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert!(matches!(shown[0], Some((_, 3840, 2160, false, Some(1)))));
        assert!(matches!(shown[1], Some((_, 3840, 2160, true, Some(2)))));
    }
    // Paused (the last frame stays) and playing on.
    VideoPlayer::set_paused(&*player, true);
    assert!(player.is_paused());
    VideoPlayer::set_paused(&*player, false);
    assert!(!player.is_paused());
    drop(player);
    // Hidden: the content lets the player go, and the window shows its scene again.
    harness.content.show(Shows::Black);
    assert!(weak.upgrade().is_none(), "the player went with the content");
    assert_eq!(
        window.shown.borrow().last(),
        Some(&None),
        "back to the scene"
    );
    assert!(harness.content.black.visible.get());
    // The compositor gives the frames back afterwards: the slots return to the (retired) player's ring.
    let callbacks: Vec<_> = window.callbacks.borrow_mut().drain(..).collect();
    for callback in callbacks {
        callback();
    }
    assert_eq!(*released.borrow(), vec![0, 1]);
}
