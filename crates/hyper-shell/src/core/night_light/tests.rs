// hyper-shell, no QML counterpart: the tests of NightLight: the settings normalised as nightLight.js does, the native
// tint on a fake compositor (gamma ramps per output at night, 6500 K by day, the CTM where gamma fails, the 300 ms
// debounce, released when off), and the stand-in path with a fixture program (the command line of
// `nightLight.sunsetCommand`, restarted on changes, its exit handled as the QML does).
//
// Expected values: hyper-shell-logic's nightLight.js port (normalizeSettings, inWindow, sunsetCommand) and
// hypertk-svc-wayland's `GammaRamp::from_temperature` and `Ctm::from_temperature` (the DankMaterialShell port that
// HyperTK's own tests check against DMS's numbers), never the code under test.

use std::time::Duration;

use hyper_shell_logic::core::night_light::{self as night, Schedule};
use hypertk_svc_wayland::{Ctm, GammaRamp};
use serde_json::json;

use super::fake_compositor::{FakeCompositor, FakeOptions, GammaAnswer, Request};
use super::testing::{
    event_loop, fixture_program, headless, headless_in, program_log, run_for, run_until,
};
use super::*;

/// A CTM as the fake reads it back: each component rounded to 1/256 (wl_fixed_t).
fn fixed(ctm: Ctm) -> [f64; 9] {
    ctm.0.map(|value| (value * 256.0).round() / 256.0)
}

fn gamma_sets(requests: &[Request], output: &str) -> Vec<Vec<u8>> {
    requests
        .iter()
        .filter_map(|request| match request {
            Request::SetGamma { output: name, ramp } if name == output => Some(ramp.clone()),
            _ => None,
        })
        .collect()
}

fn ctm_sets(requests: &[Request], output: &str) -> Vec<[f64; 9]> {
    requests
        .iter()
        .filter_map(|request| match request {
            Request::SetCtm {
                output: name,
                matrix,
            } if name == output => Some(*matrix),
            _ => None,
        })
        .collect()
}

#[test]
fn the_settings_are_normalised_and_written_back() {
    let shell = headless("night-settings");
    let light = NightLight::new(&shell);
    // The schema's defaults: nightLight.js DEFAULT_TEMPERATURE 4000, "manual", 22:00 to 06:00, off.
    assert_eq!(
        light.settings.get(),
        night::normalize_settings(Some(&json!({})))
    );
    assert_eq!(light.temperature.get(), 4000.0);
    assert_eq!(light.schedule.get(), "manual");
    assert!(!light.wanted.get());
    // Without a schedule the low temperature applies all day.
    assert!(light.night.get());
    // No compositor in a headless context: not offered.
    assert!(!light.available.get());
    assert_eq!(light.sunset_program, None);

    light.update(&|value| {
        value.temperature = 2950.0;
        value.schedule = Schedule::Custom;
        value.start = "21:30".into();
    });
    // clampTemperature: steps of 100.
    assert_eq!(shell.settings.night_light_temperature.get(), 3000);
    assert_eq!(shell.settings.night_light_schedule.get(), "custom");
    assert_eq!(shell.settings.night_light_start.get(), "21:30");
    assert_eq!(shell.settings.night_light_end.get(), "06:00");
    assert_eq!(light.schedule.get(), "custom");
    // A custom schedule: inside the window only (inWindow).
    light.minute_of_day.set(21 * 60 + 29);
    assert!(!light.night.get());
    light.minute_of_day.set(21 * 60 + 30);
    assert!(light.night.get());
    light.minute_of_day.set(5 * 60 + 59);
    assert!(light.night.get());
    light.minute_of_day.set(6 * 60);
    assert!(!light.night.get());

    // A saved value out of range is read normalised.
    shell.settings.night_light_temperature.set(9000);
    assert_eq!(light.temperature.get(), night::MAX_TEMPERATURE);
    shell.settings.night_light_start.set("25:00".into());
    assert_eq!(light.settings.get().start, night::DEFAULT_START);

    // setEnabled writes only a change; toggle follows `enabled`, which stays off without a compositor.
    light.set_enabled(true);
    assert!(shell.settings.night_light.get());
    assert!(light.wanted.get());
    assert!(!light.enabled.get());
    light.toggle();
    assert!(shell.settings.night_light.get());
    light.set_enabled(false);
    assert!(!shell.settings.night_light.get());
}

#[test]
fn native_gamma_at_night_the_ctm_where_gamma_fails_and_release() {
    let event_loop = event_loop();
    let (shell, _dir) = headless_in("night-native", |_, _| {});
    let fake = FakeCompositor::start(FakeOptions {
        outputs: vec![
            ("DP-1", GammaAnswer::Size(4)),
            ("HDMI-A-1", GammaAnswer::Failed),
        ],
        gamma: true,
        ctm: true,
    });
    fake.attach(&event_loop);
    let (_outputs, memo) = fake.outputs_memo();
    let light = NightLight::with_outputs(&shell, fake.conn.clone(), fake.globals.clone(), memo);
    assert!(light.available.get());
    // Off: nothing asked of the compositor, and the CTM manager not bound (only the first binder sets CTMs).
    run_for(&event_loop, Duration::from_millis(100));
    assert!(fake.requests().is_empty());
    assert!(!light.enabled.get());

    shell.settings.night_light.set(true);
    let night = GammaRamp::from_temperature(4, 4000, 1.0).to_bytes();
    assert!(
        fake.wait_for(&event_loop, Duration::from_secs(10), |requests| {
            gamma_sets(requests, "DP-1").contains(&night) && requests.contains(&Request::CommitCtm)
        }),
        "the tint reached both outputs: {:?}",
        fake.requests()
    );
    let requests = fake.requests();
    assert!(requests.contains(&Request::GetGammaControl {
        output: "DP-1".into()
    }));
    assert!(requests.contains(&Request::GetGammaControl {
        output: "HDMI-A-1".into()
    }));
    // HDMI-A-1 refused gamma control: its CTM is the white point of 4000 K, committed.
    assert_eq!(
        ctm_sets(&requests, "HDMI-A-1"),
        vec![fixed(Ctm::from_temperature(4000))]
    );
    assert!(ctm_sets(&requests, "DP-1").is_empty());
    let bound = requests
        .iter()
        .position(|request| *request == Request::BindCtm);
    let set = requests
        .iter()
        .position(|request| matches!(request, Request::SetCtm { .. }));
    let committed = requests
        .iter()
        .position(|request| *request == Request::CommitCtm);
    assert!(
        bound < set && set < committed,
        "bound, set, committed: {requests:?}"
    );
    assert!(light.enabled.get());

    // A new temperature reaches the compositor 300 ms after the changes stop.
    fake.clear();
    light.update(&|value| value.temperature = 3000.0);
    run_for(&event_loop, Duration::from_millis(150));
    light.update(&|value| value.temperature = 2500.0);
    run_for(&event_loop, Duration::from_millis(200));
    assert!(
        fake.requests().is_empty(),
        "nothing before the changes stop: {:?}",
        fake.requests()
    );
    let warm = GammaRamp::from_temperature(4, 2500, 1.0).to_bytes();
    assert!(
        fake.wait_for(&event_loop, Duration::from_secs(5), |requests| {
            gamma_sets(requests, "DP-1") == vec![warm.clone()]
                && ctm_sets(requests, "HDMI-A-1") == vec![fixed(Ctm::from_temperature(2500))]
        })
    );
    // Once, with the last value.
    run_for(&event_loop, Duration::from_millis(400));
    assert_eq!(gamma_sets(&fake.requests(), "DP-1").len(), 1);

    // A custom schedule, by day: wlsunset's day temperature, 6500 K (neutral), after the debounce.
    fake.clear();
    let now = SystemClock::local_time(crate::core::now_ms());
    let minute = now.hour * 60 + now.minute;
    // A window that does not contain the current minute (nor the next few).
    let start = (minute + 120) % 1440;
    let end = (minute + 180) % 1440;
    let time = |minutes: u32| format!("{:02}:{:02}", minutes / 60, minutes % 60);
    light.update(&|value| {
        value.schedule = Schedule::Custom;
        value.start = time(start);
        value.end = time(end);
    });
    run_until(&event_loop, "the minute of day", || {
        light.minute_of_day.get() == minute || light.minute_of_day.get() == (minute + 1) % 1440
    });
    assert!(!light.night.get());
    let day = GammaRamp::from_temperature(4, 6500, 1.0).to_bytes();
    assert!(
        fake.wait_for(&event_loop, Duration::from_secs(5), |requests| {
            gamma_sets(requests, "DP-1").last() == Some(&day)
                && ctm_sets(requests, "HDMI-A-1").last()
                    == Some(&fixed(Ctm::from_temperature(6500)))
        })
    );
    // Still enabled (the master switch), only the phase changed.
    assert!(light.enabled.get());

    // Off: the gamma control dropped (the compositor restores the ramps) and the CTM set back to identity.
    fake.clear();
    light.set_enabled(false);
    assert!(
        fake.wait_for(&event_loop, Duration::from_secs(5), |requests| {
            requests.contains(&Request::DestroyGammaControl {
                output: "DP-1".into(),
            }) && ctm_sets(requests, "HDMI-A-1") == vec![fixed(Ctm::IDENTITY)]
                && requests.contains(&Request::CommitCtm)
        })
    );
    assert!(!light.enabled.get());
}

#[test]
fn outputs_that_come_later_and_a_compositor_with_the_ctm_only() {
    let event_loop = event_loop();
    let (shell, _dir) = headless_in("night-ctm-only", |_, _| {});
    let fake = FakeCompositor::start(FakeOptions {
        outputs: vec![
            ("eDP-1", GammaAnswer::Size(8)),
            ("DP-2", GammaAnswer::Size(8)),
        ],
        gamma: false,
        ctm: true,
    });
    fake.attach(&event_loop);
    let (outputs, memo) = fake.outputs_memo();
    // One screen at first.
    outputs.set(vec![fake.outputs[0].clone()]);
    let light = NightLight::with_outputs(&shell, fake.conn.clone(), fake.globals.clone(), memo);
    assert!(light.available.get());
    shell.settings.night_light_temperature.set(3000);
    shell.settings.night_light.set(true);
    assert!(
        fake.wait_for(&event_loop, Duration::from_secs(5), |requests| {
            ctm_sets(requests, "eDP-1") == vec![fixed(Ctm::from_temperature(3000))]
                && requests.contains(&Request::CommitCtm)
        })
    );
    assert!(
        !fake
            .requests()
            .iter()
            .any(|request| matches!(request, Request::GetGammaControl { .. }))
    );
    assert!(light.enabled.get());
    // A screen that comes while the light is on gets the tint too.
    outputs.set(fake.outputs.clone());
    assert!(
        fake.wait_for(&event_loop, Duration::from_secs(5), |requests| {
            ctm_sets(requests, "DP-2") == vec![fixed(Ctm::from_temperature(3000))]
        })
    );
}

#[test]
fn no_output_takes_the_tint_and_the_light_goes_off() {
    let event_loop = event_loop();
    let (shell, _dir) = headless_in("night-failed", |_, _| {});
    let fake = FakeCompositor::start(FakeOptions {
        outputs: vec![("DP-1", GammaAnswer::Failed)],
        gamma: true,
        ctm: false,
    });
    fake.attach(&event_loop);
    let (_outputs, memo) = fake.outputs_memo();
    let light = NightLight::with_outputs(&shell, fake.conn.clone(), fake.globals.clone(), memo);
    assert!(light.available.get());
    shell.settings.night_light.set(true);
    // As when wlsunset quits by itself: off, and saved so.
    run_until(&event_loop, "the light off", || {
        !shell.settings.night_light.get()
    });
    assert!(!light.enabled.get());
    // The dead control is destroyed, as the protocol asks.
    assert!(
        fake.wait_for(&event_loop, Duration::from_secs(5), |requests| {
            requests.contains(&Request::DestroyGammaControl {
                output: "DP-1".into(),
            })
        })
    );
}

#[test]
fn a_compositor_without_either_protocol_offers_nothing() {
    let event_loop = event_loop();
    let (shell, _dir) = headless_in("night-none", |_, _| {});
    let fake = FakeCompositor::start(FakeOptions {
        outputs: vec![("DP-1", GammaAnswer::Size(4))],
        gamma: false,
        ctm: false,
    });
    fake.attach(&event_loop);
    let (_outputs, memo) = fake.outputs_memo();
    let light = NightLight::with_outputs(&shell, fake.conn.clone(), fake.globals.clone(), memo);
    assert!(!light.available.get());
    shell.settings.night_light.set(true);
    run_for(&event_loop, Duration::from_millis(200));
    assert!(fake.requests().is_empty());
    assert!(!light.enabled.get());
    // The saved switch stays as the user set it.
    assert!(shell.settings.night_light.get());
}

/// A stand-in wlsunset: logs its arguments, says something on stderr and quits with 1 while `<dir>/fail` exists, else
/// sleeps until it is ended.
fn fixture_sunset(dir: &std::path::Path) -> String {
    fixture_program(
        dir,
        "sunset",
        r#"if [ -f "$DIR/fail" ]; then echo "no gamma for you" >&2; exit 1; fi
exec sleep 60"#,
    )
    .display()
    .to_string()
}

#[test]
fn the_stand_in_runs_the_sunset_command_and_restarts_on_changes() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("night-stand-in", |hooks, dir| {
        hooks.sunset = Some(fixture_sunset(dir));
    });
    let program = shell.hooks.sunset.clone().expect("the stand-in");
    let light = NightLight::new(&shell);
    assert_eq!(light.sunset_program.as_deref(), Some(program.as_str()));
    // `command -v` finds it.
    assert!(light.available.get());
    assert!(!light.enabled.get());

    shell.settings.night_light.set(true);
    run_until(&event_loop, "the stand-in running", || light.enabled.get());
    let expected = night::sunset_command(
        &program,
        Some(&json!({"on": true, "temperature": 4000, "schedule": "manual"})),
    );
    run_until(&event_loop, "the first run logged", || {
        !program_log(&dir, "sunset").is_empty()
    });
    assert_eq!(program_log(&dir, "sunset"), vec![expected[1..].join(" ")]);
    // The pid file holds its process id.
    let pid_path = dir.join("runtime/hyper-shell/wlsunset.pid");
    run_until(&event_loop, "the pid file", || {
        std::fs::read_to_string(&pid_path)
            .is_ok_and(|text| text.lines().next().is_some_and(|pid| pid != "0"))
    });

    // A schedule change restarts it with the new command line, once the changes stop.
    light.update(&|value| {
        value.schedule = Schedule::Custom;
        value.temperature = 3500.0;
    });
    let custom = night::sunset_command(
        &program,
        Some(&json!({"on": true, "temperature": 3500, "schedule": "custom"})),
    );
    run_until(&event_loop, "the restart", || {
        program_log(&dir, "sunset").len() == 2
    });
    assert_eq!(program_log(&dir, "sunset")[1], custom[1..].join(" "));
    run_until(&event_loop, "running again", || light.enabled.get());
    // Still on, as saved.
    assert!(shell.settings.night_light.get());

    // Off: ended, the pid file emptied.
    light.toggle();
    run_until(&event_loop, "the stand-in ended", || !light.enabled.get());
    run_until(&event_loop, "the pid file removed", || !pid_path.exists());
    assert!(!shell.settings.night_light.get());
}

#[test]
fn a_stand_in_that_quits_turns_the_light_off() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("night-stand-in-quits", |hooks, dir| {
        hooks.sunset = Some(fixture_sunset(dir));
    });
    std::fs::write(dir.join("fail"), "").unwrap();
    let light = NightLight::new(&shell);
    shell.settings.night_light.set(true);
    run_until(&event_loop, "the stand-in's run", || {
        !program_log(&dir, "sunset").is_empty()
    });
    // Quit by itself with 1: the light is off, and saved so.
    run_until(&event_loop, "the light off", || {
        !shell.settings.night_light.get()
    });
    run_until(&event_loop, "not running", || !light.enabled.get());
    assert_eq!(program_log(&dir, "sunset").len(), 1);
}

#[test]
fn a_missing_stand_in_is_not_offered() {
    let event_loop = event_loop();
    let (shell, dir) = headless_in("night-stand-in-missing", |hooks, dir| {
        hooks.sunset = Some(dir.join("no-such-program").display().to_string());
    });
    let light = NightLight::new(&shell);
    assert!(!light.available.get());
    shell.settings.night_light.set(true);
    run_for(&event_loop, Duration::from_millis(200));
    assert!(!light.enabled.get());
    assert!(program_log(&dir, "no-such-program").is_empty());
}
