// hyper-shell, no QML counterpart: the idle policy end to end, headless: `FakeIdleSource` on real timers of the loop,
// `RecordingDisplayPower`, `IdleSystem::headless`, `ScreenSaverService::headless`, `GamepadActivity::headless` and a
// `LockLink` of a test prop, with a second of the settings shortened to a millisecond (timeouts of 50 to 200 ms). The
// expectations are docs/SHELL-P5.md's table and rules (after DMS's IdleService.qml), never the code's own output.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use hypertk::Prop;
use hypertk::core::EventLoop;

use super::dim::Overlay;
use super::source::fake::{FakeIdleSource, RecordingDisplayPower, headless_with_screens};
use super::*;
use crate::context::{HeadlessOptions, ShellContext};
use crate::core::nm_connections::test_support::{event_loop, run_for, run_until};

const LIMIT: Duration = Duration::from_secs(5);

struct Harness {
    event_loop: EventLoop,
    _shell: Shell,
    /// The context's screens.
    screens: Prop<Vec<String>>,
    source: Rc<FakeIdleSource>,
    power: Rc<RecordingDisplayPower>,
    system: Rc<IdleSystem>,
    service: Rc<ScreenSaverService>,
    gamepads: Rc<GamepadActivity>,
    locked: Prop<bool>,
    lock_requests: Rc<Cell<u32>>,
    keep_awake: Prop<bool>,
    commands: Rc<RefCell<Vec<ScreensaverCommand>>>,
    _commands: Subscription,
    policy: Rc<IdlePolicy>,
}

impl Harness {
    /// A policy whose settings `configure` sets (everything 0 first, fade 0, lock before suspend off), not started.
    fn new(configure: impl FnOnce(&IdleSettings)) -> Harness {
        let event_loop = event_loop();
        let (shell, screens) = headless_with_screens(&["HEADLESS-1"]);
        let settings = IdleSettings::in_memory();
        for prop in [
            &settings.dim_ac,
            &settings.dim_battery,
            &settings.screensaver_ac,
            &settings.screensaver_battery,
            &settings.lock_ac,
            &settings.lock_battery,
            &settings.displays_off_ac,
            &settings.displays_off_battery,
            &settings.suspend_ac,
            &settings.suspend_battery,
            &settings.locked_displays_off,
            &settings.fade_seconds,
        ] {
            prop.set(0);
        }
        settings.lock_before_suspend.set(false);
        configure(&settings);
        let source = FakeIdleSource::new(true);
        let power = Rc::new(RecordingDisplayPower::default());
        let system = IdleSystem::headless();
        let service = ScreenSaverService::headless();
        let gamepads = GamepadActivity::headless();
        let locked = Prop::new(false);
        let lock_requests = Rc::new(Cell::new(0));
        let keep_awake = Prop::new(false);
        let policy = IdlePolicy::with_parts(
            &shell,
            IdleParts {
                settings,
                source: Some(source.clone() as Rc<dyn IdleSource>),
                display_power: power.clone() as Rc<dyn DisplayPower>,
                system: system.clone(),
                screensaver_service: service.clone(),
                gamepads: gamepads.clone(),
                lock: {
                    let requests = lock_requests.clone();
                    LockLink::new(locked.read_only(), move || requests.set(requests.get() + 1))
                },
                keep_awake: keep_awake.read_only(),
            },
        );
        policy.set_time_unit(Duration::from_millis(1));
        let commands = Rc::new(RefCell::new(Vec::new()));
        let subscription = {
            let commands = commands.clone();
            policy
                .screensaver_commands
                .connect(move |command| commands.borrow_mut().push(*command))
        };
        Harness {
            event_loop,
            _shell: shell,
            screens,
            source,
            power,
            system,
            service,
            gamepads,
            locked,
            lock_requests,
            keep_awake,
            commands,
            _commands: subscription,
            policy,
        }
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, LIMIT, what, done);
    }

    fn run_for(&self, millis: u64) {
        run_for(&self.event_loop, Duration::from_millis(millis));
    }

    fn calls(&self) -> Vec<&'static str> {
        self.power.calls.borrow().clone()
    }

    fn overlay(&self) -> Overlay {
        self.policy.overlays().overlay.get()
    }
}

#[test]
fn dim_then_displays_off_then_input_wakes() {
    let harness = Harness::new(|settings| {
        settings.dim_ac.set(50);
        settings.displays_off_ac.set(150);
    });
    let policy = &harness.policy;
    policy.start();
    assert!(policy.is_started());
    assert_eq!(policy.watch_names(), ["dim:50", "displays-off:150"]);
    harness.until("the dim", || policy.dimmed.get());
    assert_eq!(harness.overlay(), Overlay::Dim(0.6));
    assert_eq!(policy.status()["state"], "dimmed");
    harness.until("the displays off", || policy.displays_off.get());
    assert_eq!(harness.calls(), ["off"]);
    assert!(!policy.dimmed.get());
    assert_eq!(
        harness.overlay(),
        Overlay::None,
        "the dim goes with the displays"
    );
    assert_eq!(
        *harness.commands.borrow(),
        [ScreensaverCommand::Hide("the displays went off")]
    );
    assert_eq!(harness.system.take_recorded(), ["idle-hint true"]);
    // Input within the wake watch's first second (here a millisecond) does not count; after it, input wakes.
    harness.run_for(20);
    harness.source.input();
    harness.until("the displays on", || !policy.displays_off.get());
    assert_eq!(harness.calls(), ["off", "on"]);
    assert_eq!(harness.system.take_recorded(), ["idle-hint false"]);
    // Re-armed: the stage watches count from now, and the wake watch is gone.
    let watches = harness.source.watches();
    assert_eq!(watches.len(), 2, "{watches:?}");
    assert!(watches.iter().all(|(_, _, idle)| !idle));
    assert_eq!(policy.status()["state"], "active");
}

/// docs/SHELL-P5.md section 10, after DMS's `reapplyDpmsIfNeeded` (IdleService.qml: `if (monitorsOff)
/// CompositorService.powerOffMonitors()`, run when the screens change): a monitor that appears while the displays are
/// off is turned off too; while they are on, a change of the screens turns nothing off or on.
#[test]
fn a_screen_that_appears_while_the_displays_are_off_is_turned_off_too() {
    let harness = Harness::new(|settings| settings.displays_off_ac.set(50));
    let policy = &harness.policy;
    // Before the start the policy follows nothing.
    harness
        .screens
        .set(vec!["HEADLESS-1".to_owned(), "HEADLESS-2".to_owned()]);
    assert!(harness.calls().is_empty());
    policy.start();
    // While on: a screen that comes or goes changes nothing.
    harness.screens.set(vec!["HEADLESS-1".to_owned()]);
    assert!(harness.calls().is_empty());
    harness.until("the displays off", || policy.displays_off.get());
    assert_eq!(harness.calls(), ["off"]);
    // A monitor appears while they are off: the displays are turned off again (HyperWM's dpms acts on every output).
    harness
        .screens
        .set(vec!["HEADLESS-1".to_owned(), "HEADLESS-2".to_owned()]);
    assert_eq!(harness.calls(), ["off", "off"]);
    assert!(policy.displays_off.get(), "still off");
    // DMS reapplies on any change of the screens, a monitor that goes too.
    harness.screens.set(vec!["HEADLESS-2".to_owned()]);
    assert_eq!(harness.calls(), ["off", "off", "off"]);
    // Woken: a change of the screens no longer turns anything off.
    harness.run_for(20);
    harness.source.input();
    harness.until("the displays on", || !policy.displays_off.get());
    assert_eq!(harness.calls(), ["off", "off", "off", "on"]);
    harness
        .screens
        .set(vec!["HEADLESS-2".to_owned(), "HEADLESS-3".to_owned()]);
    assert_eq!(harness.calls(), ["off", "off", "off", "on"]);
    // Stopped while off: the policy turns them on, and a later change of the screens turns nothing off.
    harness.until("the displays off again", || policy.displays_off.get());
    assert_eq!(harness.calls(), ["off", "off", "off", "on", "off"]);
    policy.stop();
    assert_eq!(harness.calls(), ["off", "off", "off", "on", "off", "on"]);
    harness.screens.set(vec!["HEADLESS-1".to_owned()]);
    assert_eq!(harness.calls(), ["off", "off", "off", "on", "off", "on"]);
}

#[test]
fn on_battery_switches_the_timeouts() {
    let harness = Harness::new(|settings| {
        settings.dim_ac.set(200);
        settings.dim_battery.set(60);
        settings.displays_off_ac.set(400);
        settings.suspend_battery.set(900);
    });
    let policy = &harness.policy;
    policy.start();
    assert_eq!(policy.watch_names(), ["dim:200", "displays-off:400"]);
    harness.system.on_battery.set(true);
    assert!(policy.on_battery.get());
    assert_eq!(policy.watch_names(), ["dim:60", "suspend:900"]);
    assert_eq!(policy.status()["on_battery"], true);
    harness.until("the battery's dim", || policy.dimmed.get());
    harness.system.on_battery.set(false);
    assert_eq!(policy.watch_names(), ["dim:200", "displays-off:400"]);
}

/// Holds everything while `hold` is applied, re-arms when `release` lifts it.
fn holds_everything(hold: impl Fn(&Harness), release: impl Fn(&Harness), source: &str) {
    let harness = Harness::new(|settings| {
        settings.dim_ac.set(50);
        settings.screensaver_ac.set(80);
        settings.displays_off_ac.set(100);
    });
    let policy = &harness.policy;
    policy.start();
    assert_eq!(policy.screensaver_timeout.get(), 80);
    hold(&harness);
    assert!(policy.inhibited.get());
    assert!(policy.watch_names().is_empty());
    assert_eq!(policy.screensaver_timeout.get(), 0);
    assert_eq!(
        policy
            .inhibitors
            .get()
            .iter()
            .map(|inhibitor| inhibitor.source)
            .collect::<Vec<_>>(),
        [source]
    );
    harness.run_for(200);
    assert!(!policy.dimmed.get() && !policy.displays_off.get());
    assert!(harness.calls().is_empty());
    release(&harness);
    assert!(!policy.inhibited.get());
    assert_eq!(policy.watch_names(), ["dim:50", "displays-off:100"]);
    assert_eq!(policy.screensaver_timeout.get(), 80);
    harness.until("the dim after the release", || policy.dimmed.get());
}

#[test]
fn keep_awake_holds_everything() {
    holds_everything(
        |harness| harness.keep_awake.set(true),
        |harness| harness.keep_awake.set(false),
        "keep-awake",
    );
}

#[test]
fn a_dbus_inhibitor_holds_everything() {
    holds_everything(
        |harness| {
            harness
                .service
                .inhibitors
                .set(vec![screensaver_service::Inhibitor {
                    cookie: 1,
                    app: "mpv".into(),
                    reason: "video playing".into(),
                    peer: ":1.7".into(),
                }])
        },
        |harness| harness.service.inhibitors.set(Vec::new()),
        "screensaver-dbus",
    );
}

#[test]
fn loginds_idle_block_holds_everything() {
    holds_everything(
        |harness| harness.system.idle_blocked.set(true),
        |harness| harness.system.idle_blocked.set(false),
        "logind",
    );
}

#[test]
fn turning_the_policy_off_closes_the_gate_but_keeps_the_screensaver() {
    let harness = Harness::new(|settings| {
        settings.dim_ac.set(50);
        settings.screensaver_ac.set(80);
    });
    let policy = &harness.policy;
    policy.start();
    policy.settings.enabled.set(false);
    assert!(policy.inhibited.get());
    assert!(policy.watch_names().is_empty());
    assert!(policy.inhibitors.get().is_empty());
    // The screensaver has its own switch.
    assert_eq!(policy.screensaver_timeout.get(), 80);
}

#[test]
fn a_compositor_inhibitor_holds_the_honouring_watches_only() {
    let harness = Harness::new(|settings| settings.dim_ac.set(50));
    let policy = &harness.policy;
    policy.start();
    harness.source.set_inhibited(true);
    harness.run_for(200);
    assert!(!policy.dimmed.get());
    assert!(!policy.inhibited.get(), "not the explicit gate");
    harness.source.set_inhibited(false);
    harness.until("the dim", || policy.dimmed.get());

    // With honor-inhibitors off the watches count input only.
    let harness = Harness::new(|settings| {
        settings.dim_ac.set(50);
        settings.honor_inhibitors.set(false);
    });
    harness.policy.start();
    assert_eq!(
        harness.source.watches(),
        [(Duration::from_millis(50), false, false)]
    );
    harness.source.set_inhibited(true);
    harness.until("the dim despite the inhibitor", || {
        harness.policy.dimmed.get()
    });
}

#[test]
fn lock_after_its_timeout_and_the_displays_off_while_locked() {
    let harness = Harness::new(|settings| {
        settings.lock_ac.set(50);
        settings.displays_off_ac.set(1000);
        settings.locked_displays_off.set(80);
    });
    let policy = &harness.policy;
    policy.start();
    harness.until("the lock request", || harness.lock_requests.get() == 1);
    assert!(harness.calls().is_empty());
    harness.locked.set(true);
    assert_eq!(policy.status()["locked"], true);
    assert_eq!(policy.watch_names(), ["locked-displays-off:80"]);
    assert_eq!(
        *harness.commands.borrow(),
        [ScreensaverCommand::Hide("the session locked")]
    );
    assert_eq!(policy.screensaver_timeout.get(), 0);
    harness.until("the displays off while locked", || {
        policy.displays_off.get()
    });
    assert_eq!(harness.calls(), ["off"]);
    harness.locked.set(false);
    assert_eq!(policy.watch_names(), ["lock:50", "displays-off:1000"]);
}

#[test]
fn without_locked_displays_off_the_displays_off_stage_stays_armed_while_locked() {
    let harness = Harness::new(|settings| settings.displays_off_ac.set(120));
    harness.policy.start();
    harness.locked.set(true);
    assert_eq!(harness.policy.watch_names(), ["displays-off:120"]);
}

#[test]
fn suspend_is_held_while_sleep_is_blocked_and_sent_when_the_block_goes() {
    // Sent with the power source's action.
    let harness = Harness::new(|settings| {
        settings.suspend_ac.set(50);
        settings.suspend_action_ac.set("hybrid-sleep".into());
    });
    harness.policy.start();
    let recorded = RefCell::new(Vec::new());
    harness.until("the suspend", || {
        recorded.borrow_mut().extend(harness.system.take_recorded());
        recorded
            .borrow()
            .iter()
            .any(|request| request == "suspend hybrid-sleep")
    });

    let harness = Harness::new(|settings| settings.suspend_ac.set(50));
    let policy = &harness.policy;
    harness.system.sleep_blocked.set(true);
    policy.start();
    harness.run_for(200);
    assert!(
        harness.system.take_recorded().is_empty(),
        "held while sleep is blocked"
    );
    assert_eq!(policy.status()["sleep_blocked"], true);
    harness.system.sleep_blocked.set(false);
    assert_eq!(harness.system.take_recorded(), ["suspend suspend"]);
}

#[test]
fn lock_before_suspend_waits_for_the_lock() {
    let harness = Harness::new(|settings| {
        settings.suspend_ac.set(50);
        settings.lock_before_suspend.set(true);
    });
    let policy = &harness.policy;
    policy.start();
    harness.until("the lock request", || harness.lock_requests.get() == 1);
    assert!(harness.system.take_recorded().is_empty());
    harness.locked.set(true);
    assert_eq!(harness.system.take_recorded(), ["suspend suspend"]);
}

#[test]
fn lock_before_suspend_locks_while_sleep_is_blocked_and_suspends_once_both_allow() {
    // Review fix: the suspend stage with lock before suspend locks also while sleep is blocked, and the suspend goes
    // out once the session is locked and the block is gone (it stayed pending for good before).
    let harness = Harness::new(|settings| {
        settings.suspend_ac.set(50);
        settings.lock_before_suspend.set(true);
    });
    let policy = &harness.policy;
    harness.system.sleep_blocked.set(true);
    policy.start();
    harness.until("the lock request", || harness.lock_requests.get() == 1);
    assert!(harness.system.take_recorded().is_empty());
    // The block goes before the lock came up: the lock is asked for again, nothing is suspended yet.
    harness.system.sleep_blocked.set(false);
    assert_eq!(harness.lock_requests.get(), 2);
    assert!(harness.system.take_recorded().is_empty());
    harness.locked.set(true);
    assert_eq!(harness.system.take_recorded(), ["suspend suspend"]);
}

#[test]
fn the_lock_stage_locks_behind_a_fade_to_displays_off() {
    // Review fix: with a fade (fade-seconds > 0, the default) and a lock timeout longer than the displays-off one, the
    // lock stage fires during the fade or while its black is held with the displays off; it must lock (it was ignored,
    // and the session stayed unlocked behind the dark displays).
    let harness = Harness::new(|settings| {
        settings.displays_off_ac.set(50);
        settings.lock_ac.set(1300);
        settings.fade_seconds.set(1);
    });
    let policy = &harness.policy;
    policy.start();
    harness.until("the displays off after the fade", || {
        policy.displays_off.get()
    });
    assert_eq!(
        harness.overlay(),
        Overlay::Black(policy::FadeKind::DisplaysOff)
    );
    assert_eq!(harness.lock_requests.get(), 0, "not before its timeout");
    harness.until("the lock request", || harness.lock_requests.get() == 1);
    assert_eq!(harness.calls(), ["off"], "the displays stay off");

    // The lock stage firing while the fade still runs.
    let harness = Harness::new(|settings| {
        settings.displays_off_ac.set(50);
        settings.lock_ac.set(150);
        settings.fade_seconds.set(1);
    });
    let policy = &harness.policy;
    policy.start();
    harness.until("the lock request", || harness.lock_requests.get() == 1);
    assert!(!policy.displays_off.get(), "the fade has not completed yet");
    harness.locked.set(true);
    assert_eq!(
        harness.overlay(),
        Overlay::None,
        "the lock coming up cancels the fade"
    );
}

#[test]
fn input_drops_a_pending_suspend() {
    let harness = Harness::new(|settings| {
        settings.suspend_ac.set(50);
        settings.lock_before_suspend.set(true);
    });
    let policy = &harness.policy;
    policy.start();
    harness.until("the lock request", || harness.lock_requests.get() == 1);
    harness.source.input();
    harness.locked.set(true);
    assert!(harness.system.take_recorded().is_empty());
}

#[test]
fn the_screensavers_timeout_is_zero_while_gated_locked_or_off() {
    let harness = Harness::new(|settings| {
        settings.screensaver_ac.set(90);
        settings.screensaver_battery.set(45);
        settings.displays_off_ac.set(50);
    });
    let policy = &harness.policy;
    assert_eq!(policy.screensaver_timeout.get(), 90);
    harness.system.on_battery.set(true);
    assert_eq!(policy.screensaver_timeout.get(), 45);
    harness.system.on_battery.set(false);
    harness.keep_awake.set(true);
    assert_eq!(policy.screensaver_timeout.get(), 0);
    harness.keep_awake.set(false);
    harness.locked.set(true);
    assert_eq!(policy.screensaver_timeout.get(), 0);
    harness.locked.set(false);
    policy.start();
    harness.until("the displays off", || policy.displays_off.get());
    assert_eq!(policy.screensaver_timeout.get(), 0);
    assert_eq!(policy.status()["screensaver_timeout"], 0);
}

#[test]
fn gamepad_activity_rearms_wakes_and_is_forwarded() {
    let harness = Harness::new(|settings| {
        settings.dim_ac.set(50);
        settings.displays_off_ac.set(100);
    });
    let policy = &harness.policy;
    let forwarded = Rc::new(Cell::new(0));
    let _forwarded = {
        let forwarded = forwarded.clone();
        policy
            .gamepad
            .connect(move |_| forwarded.set(forwarded.get() + 1))
    };
    policy.start();
    harness.until("the dim", || policy.dimmed.get());
    harness.gamepads.activity.emit(());
    assert!(!policy.dimmed.get(), "undimmed");
    assert_eq!(forwarded.get(), 1);
    harness.until("the displays off", || policy.displays_off.get());
    harness.gamepads.activity.emit(());
    assert!(!policy.displays_off.get(), "woken without the wake watch");
    assert_eq!(harness.calls(), ["off", "on"]);
    assert_eq!(forwarded.get(), 2);
}

#[test]
fn a_fade_of_one_second_before_locking() {
    let harness = Harness::new(|settings| {
        settings.lock_ac.set(50);
        settings.fade_seconds.set(1);
    });
    let policy = &harness.policy;
    policy.start();
    harness.until("the fade", || {
        harness.overlay() == Overlay::Fade(policy::FadeKind::Lock)
    });
    assert_eq!(policy.status()["fading"], "lock");
    assert_eq!(harness.lock_requests.get(), 0);
    harness.until("the black", || {
        harness.overlay() == Overlay::Black(policy::FadeKind::Lock)
    });
    assert_eq!(harness.lock_requests.get(), 1);
    // Input does not take a held black away; the lock coming up does.
    harness.source.input();
    assert_eq!(harness.overlay(), Overlay::Black(policy::FadeKind::Lock));
    harness.locked.set(true);
    assert_eq!(harness.overlay(), Overlay::None);
    assert_eq!(policy.status()["fading"], serde_json::Value::Null);
}

#[test]
fn input_during_a_fade_cancels_it() {
    let harness = Harness::new(|settings| {
        settings.displays_off_ac.set(50);
        settings.fade_seconds.set(5);
    });
    let policy = &harness.policy;
    policy.start();
    harness.until("the fade", || {
        harness.overlay() == Overlay::Fade(policy::FadeKind::DisplaysOff)
    });
    // A key on the overlay (which the compositor sees too: its watch resumes and counts again).
    policy.overlays().input.emit(());
    assert_eq!(harness.overlay(), Overlay::None);
    assert!(harness.calls().is_empty());
    harness.source.input();
    // Or input the compositor sees alone.
    harness.until("the fade again", || {
        harness.overlay() == Overlay::Fade(policy::FadeKind::DisplaysOff)
    });
    harness.source.input();
    assert_eq!(harness.overlay(), Overlay::None);
    assert!(harness.calls().is_empty());
}

#[test]
fn the_screensaver_and_dbus_requests() {
    let harness = Harness::new(|settings| settings.dim_ac.set(50));
    let policy = &harness.policy;
    policy.start();
    harness.until("the dim", || policy.dimmed.get());
    policy.screensaver_shown.set(true);
    assert!(!policy.dimmed.get());
    assert!(
        harness.service.active.get(),
        "GetActive follows the screensaver"
    );
    assert_eq!(harness.system.take_recorded(), ["idle-hint true"]);
    policy.screensaver_shown.set(false);
    assert_eq!(harness.system.take_recorded(), ["idle-hint false"]);
    assert!(!harness.service.active.get());
    harness
        .service
        .requests
        .emit(ScreenSaverRequest::SetActive(true));
    harness
        .service
        .requests
        .emit(ScreenSaverRequest::SetActive(false));
    harness.service.requests.emit(ScreenSaverRequest::Lock);
    assert_eq!(
        *harness.commands.borrow(),
        [
            ScreensaverCommand::Activate,
            ScreensaverCommand::Hide("SetActive(false)")
        ]
    );
    assert_eq!(harness.lock_requests.get(), 1);
}

#[test]
fn status_members() {
    let harness = Harness::new(|settings| {
        settings.dim_ac.set(120);
        settings.suspend_ac.set(900);
    });
    let policy = &harness.policy;
    let status = policy.status();
    let names: Vec<&str> = status
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        names,
        [
            "dimmed",
            "display_power",
            "displays_off",
            "enabled",
            "fading",
            "idle_source",
            "inhibited",
            "inhibitors",
            "locked",
            "on_battery",
            "screensaver_timeout",
            "sleep_blocked",
            "started",
            "state",
            "suspend_action",
            "timeouts",
            "watches"
        ]
    );
    assert_eq!(status["started"], false);
    assert_eq!(status["watches"], serde_json::json!([]));
    policy.start();
    let status = policy.status();
    assert_eq!(status["started"], true);
    assert_eq!(status["idle_source"], true);
    assert_eq!(status["display_power"], true);
    assert_eq!(status["state"], "active");
    assert_eq!(status["suspend_action"], "suspend");
    assert_eq!(
        status["watches"],
        serde_json::json!(["dim:120", "suspend:900"])
    );
    assert_eq!(
        status["timeouts"],
        serde_json::json!({
            "dim": 120, "displays_off": 0, "lock": 0, "locked_displays_off": 0, "screensaver": 0, "suspend": 900
        })
    );
    harness
        .service
        .inhibitors
        .set(vec![screensaver_service::Inhibitor {
            cookie: 1,
            app: "firefox".into(),
            reason: "video".into(),
            peer: ":1.3".into(),
        }]);
    assert_eq!(
        policy.status()["inhibitors"],
        serde_json::json!([{"app": "firefox", "reason": "video", "source": "screensaver-dbus"}])
    );
}

#[test]
fn stop_turns_the_displays_back_on_and_drops_everything() {
    let harness = Harness::new(|settings| settings.displays_off_ac.set(50));
    let policy = &harness.policy;
    policy.start();
    harness.until("the displays off", || policy.displays_off.get());
    policy.stop();
    assert!(!policy.is_started());
    assert_eq!(harness.calls(), ["off", "on"]);
    assert!(!policy.displays_off.get());
    assert!(harness.source.watches().is_empty());
    // Stopped, nothing reacts.
    harness.keep_awake.set(true);
    harness.run_for(100);
    assert_eq!(harness.calls(), ["off", "on"]);
}

#[test]
fn stop_takes_back_the_idle_hint_it_set() {
    // Review fix: the policy set logind's IdleHint when the displays went off (or the screensaver showed) and left it
    // set when it stopped (the shell exiting or restarting).
    let harness = Harness::new(|settings| settings.displays_off_ac.set(50));
    let policy = &harness.policy;
    policy.start();
    harness.until("the displays off", || policy.displays_off.get());
    assert_eq!(harness.system.take_recorded(), ["idle-hint true"]);
    policy.stop();
    assert_eq!(harness.system.take_recorded(), ["idle-hint false"]);

    let harness = Harness::new(|_| {});
    let policy = &harness.policy;
    policy.start();
    policy.screensaver_shown.set(true);
    assert_eq!(harness.system.take_recorded(), ["idle-hint true"]);
    policy.stop();
    assert_eq!(harness.system.take_recorded(), ["idle-hint false"]);

    // Nothing set, nothing taken back.
    let harness = Harness::new(|_| {});
    harness.policy.start();
    harness.policy.stop();
    assert!(harness.system.take_recorded().is_empty());
}

#[test]
fn a_policy_without_a_source_arms_nothing() {
    let _event_loop = event_loop();
    let shell = ShellContext::headless(HeadlessOptions::default());
    let policy = IdlePolicy::new(&shell);
    assert!(policy.source.is_none());
    policy.start();
    assert!(policy.is_started());
    assert!(policy.watch_names().is_empty());
    assert_eq!(policy.status()["idle_source"], false);
    // Headless, HyperWM is not connected: the display power is not available.
    assert_eq!(policy.status()["display_power"], false);
    // Its settings are the schema's defaults.
    assert_eq!(policy.timeouts.get().displays_off, 600);
    policy.stop();
}

#[test]
fn the_idle_module_starts_and_stops_the_singleton() {
    let _event_loop = event_loop();
    let shell = ShellContext::headless(HeadlessOptions::default());
    let module = IdleModule::new(&shell).unwrap();
    let policy = shell.idle_policy();
    assert!(policy.is_started());
    assert!(Rc::ptr_eq(&policy, &module.policy));
    module.close();
    assert!(!policy.is_started());
}

#[test]
fn the_lock_link_of_the_shell_state() {
    let shell = ShellContext::headless(HeadlessOptions::default());
    let link = LockLink::from_shell_state(&shell.shell_state);
    let requested = Rc::new(Cell::new(0));
    let _subscription = {
        let requested = requested.clone();
        shell
            .shell_state
            .lock_requested
            .connect(move |_| requested.set(requested.get() + 1))
    };
    link.request();
    assert_eq!(requested.get(), 1);
    assert!(!link.locked.get());
    shell.shell_state.locked.set(true);
    assert!(link.locked.get());
}

#[test]
fn org_freedesktop_screensaver_is_served_only_while_the_policy_runs() {
    // Review fix: the policy's service claimed the names when the policy was made (on first use, e.g. by the video
    // wallpaper), so a shell without the `Idle` module answered `Inhibit` for a policy that never ran and kept the names
    // from an idle daemon; now `start` claims them and `stop` gives them back.
    use crate::services::fakes::{private_bus, run, until};
    use screensaver_service::FREEDESKTOP_NAME;
    let Some(bus) = private_bus("idlepsv") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = event_loop();
    let shell = ShellContext::headless(HeadlessOptions::default());
    let observer = bus.blocking_connection().unwrap();
    let has_owner = move || -> bool {
        let observer = observer.clone();
        std::thread::spawn(move || {
            observer
                .call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "NameHasOwner",
                    &(FREEDESKTOP_NAME,),
                )
                .unwrap()
                .body()
                .deserialize::<bool>()
                .unwrap()
        })
        .join()
        .unwrap()
    };
    run(&event_loop, async {
        let session = bus.connect().await.unwrap();
        let service = ScreenSaverService::serve_on_claim(session);
        let policy = IdlePolicy::with_parts(
            &shell,
            IdleParts {
                settings: IdleSettings::in_memory(),
                source: None,
                display_power: Rc::new(RecordingDisplayPower::default()),
                system: IdleSystem::headless(),
                screensaver_service: service.clone(),
                gamepads: GamepadActivity::headless(),
                lock: LockLink::new(Prop::new(false).read_only(), || {}),
                keep_awake: Prop::new(false).read_only(),
            },
        );
        hypertk::core::sleep(Duration::from_millis(300)).await;
        assert!(service.claimed.get().is_empty(), "nothing before the start");
        assert!(!has_owner());
        policy.start();
        until(|| service.claimed.get().len() == 2).await;
        assert!(has_owner());
        // An inhibitor taken while it runs goes with the listener.
        service.inhibitors.set(vec![screensaver_service::Inhibitor {
            cookie: 1,
            app: "mpv".into(),
            reason: "video".into(),
            peer: ":1.9".into(),
        }]);
        assert!(policy.inhibited.get());
        policy.stop();
        assert!(service.claimed.get().is_empty());
        assert!(service.inhibitors.get().is_empty());
        assert!(!policy.inhibited.get());
        // The name is given back (the release goes out on the loop).
        let mut released = false;
        for _ in 0..200 {
            if !has_owner() {
                released = true;
                break;
            }
            hypertk::core::sleep(Duration::from_millis(10)).await;
        }
        assert!(released, "the name is given back at the stop");
        // Started again: claimed again.
        policy.start();
        until(|| service.claimed.get().len() == 2).await;
        assert!(has_owner());
        policy.stop();
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Embedded in HyperWM (docs/SHELL-P7.md section 7.6): the same policy on the compositor's own idle timeouts, display
// power and inhibitors, over a recording host.

mod embedded {
    use hypertk::embedded::contract::Event;
    use hypertk::embedded::contract::OutputId;
    use hypertk::embedded::contract::idle::IdleTimeoutState;

    use super::*;
    use crate::idle::recording_host::{Call, RecordingHost};
    use crate::idle::source::{EmbeddedDisplayPower, EmbeddedIdleSource};

    struct Embedded {
        event_loop: EventLoop,
        _shell: Shell,
        host: Rc<RecordingHost>,
        compositor: hypertk::embedded::services::Compositor,
        service: Rc<ScreenSaverService>,
        policy: Rc<IdlePolicy>,
        lock_requests: Rc<Cell<u32>>,
    }

    fn embedded(configure: impl FnOnce(&IdleSettings)) -> Embedded {
        let event_loop = event_loop();
        let (shell, _screens) = headless_with_screens(&["HEADLESS-1"]);
        let settings = IdleSettings::in_memory();
        for prop in [
            &settings.dim_ac,
            &settings.dim_battery,
            &settings.screensaver_ac,
            &settings.screensaver_battery,
            &settings.lock_ac,
            &settings.lock_battery,
            &settings.displays_off_ac,
            &settings.displays_off_battery,
            &settings.suspend_ac,
            &settings.suspend_battery,
            &settings.locked_displays_off,
            &settings.fade_seconds,
        ] {
            prop.set(0);
        }
        settings.lock_before_suspend.set(false);
        configure(&settings);
        let host = RecordingHost::with_outputs(&[(0, "DP-1", 0, false), (1, "DP-2", 0, false)]);
        let compositor = host.compositor();
        let service = ScreenSaverService::headless();
        let lock_requests = Rc::new(Cell::new(0));
        let locked = Prop::new(false);
        let policy = IdlePolicy::with_parts(
            &shell,
            IdleParts {
                settings,
                source: Some(EmbeddedIdleSource::new(compositor.clone()) as Rc<dyn IdleSource>),
                display_power: EmbeddedDisplayPower::new(compositor.clone())
                    as Rc<dyn DisplayPower>,
                system: IdleSystem::headless(),
                screensaver_service: service.clone(),
                gamepads: GamepadActivity::headless(),
                lock: {
                    let requests = lock_requests.clone();
                    LockLink::new(locked.read_only(), move || requests.set(requests.get() + 1))
                },
                keep_awake: Prop::new(false).read_only(),
            },
        );
        policy.set_time_unit(Duration::from_millis(1));
        Embedded {
            event_loop,
            _shell: shell,
            host,
            compositor,
            service,
            policy,
            lock_requests,
        }
    }

    impl Embedded {
        /// The host's event: timeout number `index` (in the order registered) turned idle or active.
        fn timeout(&self, index: usize, idle: bool) {
            let id = self.host.timeouts()[index];
            self.compositor
                .handle_event(&Event::IdleTimeout(IdleTimeoutState::new(id, idle)));
        }

        fn powers(&self) -> Vec<(i64, bool)> {
            self.host
                .calls()
                .into_iter()
                .filter_map(|call| match call {
                    Call::SetOutputPower(OutputId(output), on) => Some((output, on)),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn every_stage_is_a_timeout_of_the_compositor_and_its_events_run_the_timeline() {
        let embedded = embedded(|settings| {
            settings.dim_ac.set(50);
            settings.displays_off_ac.set(150);
            settings.lock_ac.set(100);
        });
        let policy = &embedded.policy;
        policy.start();
        assert_eq!(
            policy.watch_names(),
            ["dim:50", "lock:100", "displays-off:150"]
        );
        let timeouts: Vec<_> = embedded
            .host
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::AddIdleTimeout(options) => {
                    Some((options.timeout, options.respect_inhibitors))
                }
                _ => None,
            })
            .collect();
        // Seconds of the settings are milliseconds here; every stage honours the compositor's inhibitors.
        assert_eq!(
            timeouts,
            [
                (Duration::from_millis(50), true),
                (Duration::from_millis(100), true),
                (Duration::from_millis(150), true)
            ]
        );
        let stages = embedded.host.timeouts();
        embedded
            .compositor
            .handle_event(&Event::IdleTimeout(IdleTimeoutState::new(stages[0], true)));
        assert!(policy.dimmed.get());
        embedded
            .compositor
            .handle_event(&Event::IdleTimeout(IdleTimeoutState::new(stages[1], true)));
        assert_eq!(
            embedded.lock_requests.get(),
            1,
            "the lock stage asks the lock screen"
        );
        // The displays go off through the compositor, every output.
        embedded
            .compositor
            .handle_event(&Event::IdleTimeout(IdleTimeoutState::new(stages[2], true)));
        assert_eq!(embedded.powers(), [(0, false), (1, false)]);
        assert!(policy.displays_off.get());
        // The wake watch is the compositor's newest timeout: it fires after its timeout without input, and input
        // after that is what turns the displays on.
        let wake = *embedded.host.timeouts().last().expect("the wake timeout");
        assert!(!stages.contains(&wake));
        embedded.host.clear_calls();
        embedded
            .compositor
            .handle_event(&Event::IdleTimeout(IdleTimeoutState::new(wake, true)));
        embedded
            .compositor
            .handle_event(&Event::IdleTimeout(IdleTimeoutState::new(wake, false)));
        assert!(!policy.displays_off.get());
        assert_eq!(embedded.powers(), [(0, true), (1, true)]);
        // Stopping gives every timeout back to the compositor.
        policy.stop();
        assert!(embedded.host.timeouts().is_empty());
        drop(embedded.event_loop);
    }

    #[test]
    fn the_compositors_inhibitors_are_listed_and_hyperdes_hold_the_gate() {
        let embedded = embedded(|settings| settings.dim_ac.set(50));
        let policy = &embedded.policy;
        policy.start();
        assert!(!policy.inhibited.get());
        // A client's idle inhibitor: the compositor honours it itself, the status lists it.
        embedded.host.add_client_inhibitor(4242);
        embedded
            .compositor
            .handle_event(&Event::IdleChanged(embedded.host.idle()));
        assert!(!policy.inhibited.get());
        let sources: Vec<_> = policy
            .inhibitors
            .get()
            .iter()
            .map(|inhibitor| (inhibitor.source, inhibitor.app.clone()))
            .collect();
        assert_eq!(sources, [("compositor", "pid 4242".to_owned())]);
        // HyperDE's inhibitor of the idle flag: the policy's own gate (the compositor does not know it).
        embedded
            .service
            .hyperde_inhibitors
            .set(vec![screensaver_service::Inhibitor {
                cookie: 9,
                app: "mpv".into(),
                reason: "Playing a video".into(),
                peer: "/org/hyperde/SessionManager/Inhibitor9".into(),
            }]);
        assert!(policy.inhibited.get());
        assert_eq!(policy.screensaver_timeout.get(), 0);
        let list = policy.status()["inhibitors"].clone();
        assert!(
            list.to_string().contains("\"source\":\"hyperde\""),
            "{list}"
        );
        embedded.service.hyperde_inhibitors.set(Vec::new());
        assert!(!policy.inhibited.get());
        drop(embedded.event_loop);
    }

    #[test]
    fn the_idle_time_is_tracked_and_activity_can_be_simulated() {
        let embedded = embedded(|settings| settings.dim_ac.set(60));
        let policy = &embedded.policy;
        policy.start();
        assert_eq!(policy.idle_seconds(), 0);
        // Asking for it arms one more timeout (a millisecond here, a second of the settings' unit).
        policy.track_idle_time();
        assert_eq!(embedded.host.timeouts().len(), 2);
        let probe = 1;
        embedded.timeout(probe, true);
        assert!(policy.idle_since.get().is_some());
        embedded.timeout(probe, false);
        assert_eq!(policy.idle_since.get(), None);
        assert_eq!(policy.idle_seconds(), 0);
        // SimulateUserActivity: the compositor is told, the stages resume, the screensaver goes.
        embedded.timeout(0, true);
        assert!(policy.dimmed.get());
        let commands = Rc::new(RefCell::new(Vec::new()));
        let _commands = {
            let commands = commands.clone();
            policy
                .screensaver_commands
                .connect(move |command| commands.borrow_mut().push(*command))
        };
        embedded.host.clear_calls();
        policy.simulate_activity();
        assert!(embedded.host.calls().contains(&Call::NotifyActivity));
        assert!(!policy.dimmed.get());
        assert_eq!(
            *commands.borrow(),
            [ScreensaverCommand::Hide("SimulateUserActivity")]
        );
        drop(embedded.event_loop);
    }

    #[test]
    fn a_compositor_without_idle_timeouts_arms_nothing_and_says_so() {
        let embedded = embedded(|settings| settings.dim_ac.set(50));
        embedded.host.make_unsupported("add_idle_timeout");
        embedded.policy.start();
        assert!(embedded.policy.is_started());
        assert!(embedded.policy.watch_names().is_empty());
        assert!(embedded.host.timeouts().is_empty());
        drop(embedded.event_loop);
    }
}
