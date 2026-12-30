// hyper-shell, no QML counterpart: the tests of NightLight: the settings normalised as nightLight.js does, and the tint
// on a recording host of the embed contract (gamma ramps per output at night, 6500 K by day, the 300 ms debounce,
// released when off, unavailable without a gamma table or support).
//
// Expected values: hyper-shell-logic's nightLight.js port (normalizeSettings, inWindow) and hypertk-svc-wayland's
// `GammaRamp::from_temperature` (the DankMaterialShell port that HyperTK's own tests check against DMS's numbers),
// never the code under test.

use std::time::Duration;

use hyper_shell_logic::core::night_light::{self as night, Schedule};
use hypertk_svc_wayland::GammaRamp;
use serde_json::json;

use super::testing::{event_loop, headless, headless_in, run_for, run_until};
use super::*;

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

/// The gamma sets a recording host got for one output: the ramps' red channels.
fn embedded_gamma_sets(
    calls: &[crate::idle::recording_host::Call],
    output: i64,
) -> Vec<Option<Vec<u16>>> {
    use crate::idle::recording_host::Call;
    use hypertk::embedded::contract::OutputId;

    calls
        .iter()
        .filter_map(|call| match call {
            Call::SetGamma(id, ramp) if *id == OutputId(output) => {
                Some(ramp.as_ref().map(|ramp| ramp.red.clone()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn embedded_gamma_at_night_by_day_and_released_when_off() {
    use crate::idle::recording_host::{Call, RecordingHost};

    let event_loop = event_loop();
    let (shell, _dir) = headless_in("night-embedded", |_, _| {});
    // Only the first output has a gamma table; the second has a CTM, which night light does not use.
    let host = RecordingHost::with_outputs(&[(0, "DP-1", 4, false), (1, "HDMI-A-1", 0, true)]);
    let light = NightLight::with_compositor(&shell, Some(host.compositor()));
    assert!(light.available.get());
    // Off: nothing asked of the compositor.
    run_for(&event_loop, Duration::from_millis(100));
    assert!(host.calls().is_empty());
    assert!(!light.enabled.get());

    shell.settings.night_light.set(true);
    let night_red = GammaRamp::from_temperature(4, 4000, 1.0).red;
    assert_eq!(
        embedded_gamma_sets(&host.calls(), 0),
        vec![Some(night_red.clone())]
    );
    assert!(
        embedded_gamma_sets(&host.calls(), 1).is_empty(),
        "an output without a gamma table is left alone"
    );
    assert!(light.enabled.get());
    // The ramp has the output's size and the three channels of the white point.
    let Some(Call::SetGamma(_, Some(ramp))) = host.calls().into_iter().next() else {
        panic!("a ramp was expected");
    };
    let expected = GammaRamp::from_temperature(4, 4000, 1.0);
    assert_eq!(
        (ramp.red, ramp.green, ramp.blue),
        (expected.red, expected.green, expected.blue)
    );

    // A new temperature reaches the compositor 300 ms after the changes stop.
    host.clear_calls();
    light.update(&|value| value.temperature = 3000.0);
    run_for(&event_loop, Duration::from_millis(150));
    light.update(&|value| value.temperature = 2500.0);
    run_for(&event_loop, Duration::from_millis(200));
    assert!(host.calls().is_empty(), "nothing before the changes stop");
    let warm = GammaRamp::from_temperature(4, 2500, 1.0).red;
    run_until(&event_loop, "the new ramp", || {
        embedded_gamma_sets(&host.calls(), 0) == vec![Some(warm.clone())]
    });

    // A new output with a table is tinted too; one that goes is let go of.
    host.clear_calls();
    let Backend::Embedded(embedded) = &light.backend else {
        panic!("an embedded backend");
    };
    embedded
        .compositor
        .handle_event(&hypertk::embedded::contract::Event::OutputAdded(
            RecordingHost::output_info(2, "DP-2", 8, false),
        ));
    assert_eq!(
        embedded_gamma_sets(&host.calls(), 2),
        vec![Some(GammaRamp::from_temperature(8, 2500, 1.0).red)]
    );
    assert!(
        embedded_gamma_sets(&host.calls(), 0).is_empty(),
        "an output that is tinted already gets no new ramp"
    );
    embedded
        .compositor
        .handle_event(&hypertk::embedded::contract::Event::OutputRemoved(
            hypertk::embedded::contract::OutputId(0),
        ));

    // Off: the ramps are given back.
    host.clear_calls();
    shell.settings.night_light.set(false);
    assert!(!light.enabled.get());
    let calls = host.calls();
    // The output that went is not touched; the one that stayed gets its own ramp back.
    assert!(embedded_gamma_sets(&calls, 0).is_empty());
    assert_eq!(embedded_gamma_sets(&calls, 2), vec![None]);
}

#[test]
fn embedded_hdr_outputs_get_the_same_ramp_as_sdr_ones() {
    use crate::idle::recording_host::RecordingHost;
    use hypertk::embedded::contract::color::{ColorDescription, TransferFunction};

    let event_loop = event_loop();
    let (shell, _dir) = headless_in("night-embedded-hdr", |_, _| {});
    // The compositor converts ramps on PQ and HLG outputs itself: the shell sends the plain SDR ramp everywhere.
    let host = RecordingHost::with_outputs(&[
        (0, "DP-1", 4, false),
        (1, "DP-2", 4, false),
        (2, "DP-3", 4, false),
    ]);
    host.set_color(1, ColorDescription::bt2020_pq());
    let mut hlg = ColorDescription::bt2020_pq();
    hlg.transfer = TransferFunction::Hlg;
    host.set_color(2, hlg);
    let light = NightLight::with_compositor(&shell, Some(host.compositor()));
    shell.settings.night_light.set(true);
    run_for(&event_loop, Duration::from_millis(50));
    let expected = GammaRamp::from_temperature(4, 4000, 1.0);
    for output in 0..3 {
        let sets = embedded_gamma_sets(&host.calls(), output);
        assert_eq!(sets, vec![Some(expected.red.clone())], "output {output}");
    }
    assert!(light.enabled.get());
    // Off: every output, HDR ones included, gets its own ramp back.
    host.clear_calls();
    shell.settings.night_light.set(false);
    for output in 0..3 {
        assert_eq!(
            embedded_gamma_sets(&host.calls(), output),
            vec![None],
            "output {output}"
        );
    }
}

#[test]
fn embedded_a_host_without_gamma_makes_the_light_unavailable() {
    use crate::idle::recording_host::RecordingHost;

    let (shell, _dir) = headless_in("night-embedded-unsupported", |_, _| {});
    // No output has a table: nothing to tint.
    let host = RecordingHost::with_outputs(&[(0, "DP-1", 0, true)]);
    let light = NightLight::with_compositor(&shell, Some(host.compositor()));
    assert!(!light.available.get());
    shell.settings.night_light.set(true);
    assert!(!light.enabled.get());

    // A table, but the host answers NotSupported: unavailable from the first answer on, and the light is off.
    let host = RecordingHost::with_outputs(&[(0, "DP-1", 4, false)]);
    host.make_unsupported("set_gamma");
    let (shell, _dir) = headless_in("night-embedded-unsupported2", |_, _| {});
    let light = NightLight::with_compositor(&shell, Some(host.compositor()));
    assert!(light.available.get());
    shell.settings.night_light.set(true);
    assert!(!light.available.get());
    assert!(!light.enabled.get());
}

#[test]
fn the_unavailable_light_names_every_enabled_outputs_gamma_size() {
    use crate::idle::recording_host::RecordingHost;

    let none = RecordingHost::output_info(0, "HTK-1", 0, true);
    let other = RecordingHost::output_info(1, "HTK-2", 0, false);
    let with_table = RecordingHost::output_info(2, "DP-1", 256, false);
    let mut disabled = RecordingHost::output_info(3, "DP-2", 0, false);
    disabled.enabled = false;
    assert_eq!(
        super::no_gamma_table_summary(&[none.clone(), other, disabled.clone()]),
        Some("HTK-1 gamma_size 0, HTK-2 gamma_size 0".to_owned())
    );
    assert_eq!(
        super::no_gamma_table_summary(&[none, with_table]),
        None,
        "an output with a table makes the light available"
    );
    assert_eq!(super::no_gamma_table_summary(&[disabled]), None);
    assert_eq!(super::no_gamma_table_summary(&[]), None);
}

#[test]
fn embedded_no_output_takes_the_tint_and_the_light_goes_off() {
    use crate::idle::recording_host::RecordingHost;
    use hypertk::embedded::contract::HostError;

    let event_loop = event_loop();
    let (shell, _dir) = headless_in("night-embedded-failed", |_, _| {});
    // The host refuses the ramp by another error than NotSupported: the output counts as failed.
    let host = RecordingHost::with_outputs(&[(0, "DP-1", 4, false)]);
    host.fail_gamma(HostError::InvalidArgument(
        "a ramp of the wrong size".into(),
    ));
    let light = NightLight::with_compositor(&shell, Some(host.compositor()));
    assert!(light.available.get());
    shell.settings.night_light.set(true);
    // As when wlsunset quits by itself: off, and saved so.
    run_until(&event_loop, "the light off", || {
        !shell.settings.night_light.get()
    });
    assert!(!light.enabled.get());
    assert!(
        light.available.get(),
        "still offered: the host supports gamma"
    );
}
