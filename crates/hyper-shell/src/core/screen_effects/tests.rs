// hyper-shell, no QML counterpart: the tests of ScreenEffects: one colour matrix per output on a recording host of the
// embed contract, what the matrix cannot draw named in `limits`, and not offered without a compositor or without an
// output in sRGB mode that takes a matrix.
//
// Expected values: hyper-shell-logic's screenShader.js port (normalize, linear_matrix); never the code under test.

use hyper_shell_logic::core::screen_shader::{self as shader, SrgbOutputs};

use super::*;
use crate::core::night_light::testing::headless_in;
use crate::dialogs::dialogs::test_support::{capture_logs, captured_logs};

#[test]
fn not_offered_without_a_compositor_or_an_srgb_output_that_takes_a_matrix() {
    // Headless: no compositor, nothing read, nothing wanted.
    let (shell, _dir) = headless_in("effects-headless", |_, _| {});
    let effects = ScreenEffects::new(&shell);
    assert_eq!(effects.outputs.get(), None);
    assert!(!effects.available.get());
    effects.set_invert(true);
    assert_eq!(effects.wanted.get(), "");
    assert_eq!(effects.applied.get(), None);
    assert!(shell.services.hyperwm.take_requests().is_empty());

    // Only an HDR output: not offered, nothing sent.
    use crate::idle::recording_host::RecordingHost;
    use hypertk::embedded::contract::color::ColorDescription;
    let (shell, _dir) = headless_in("effects-hdr", |_, _| {});
    let host = RecordingHost::with_outputs(&[(0, "DP-1", 0, true)]);
    host.set_color(0, ColorDescription::bt2020_pq());
    let effects = ScreenEffects::with_compositor(&shell, Some(host.compositor()));
    assert!(!effects.available.get());
    effects.set_extra_dim(true);
    assert_eq!(effects.wanted.get(), "");
    assert!(host.calls().is_empty());
}

#[test]
fn the_settings_are_kept_and_a_correction_name_is_normalised() {
    let (shell, _host, effects) = embedded_setup("fx-settings");
    effects.set_extra_dim(true);
    effects.set_correction("protanomaly");
    assert_eq!(effects.correction.get(), "protanomaly");
    assert_eq!(shell.settings.last_color_correction.get(), "protanomaly");
    // Correction: "none" keeps the memory; a name that is no mode is read as none (normalize).
    effects.set_correction("none");
    assert_eq!(effects.effects.get().last_correction.name(), "protanomaly");
    effects.set_correction("sepia");
    assert_eq!(effects.correction.get(), "none");
    assert_eq!(
        effects.effects.get().last_correction,
        shader::DEFAULT_CORRECTION
    );
    effects.set_invert(true);
    assert!(effects.invert.get());
    assert!(shell.settings.invert_colors.get());
}

#[test]
fn saved_effects_are_drawn_at_the_start_and_the_left_out_ones_logged_once() {
    use crate::idle::recording_host::{Call, RecordingHost};

    let captured = capture_logs();
    let (shell, _dir) = headless_in("fx-start", |_, _| {});
    shell.settings.extra_dim.set(true);
    shell.settings.invert_colors.set(true);
    let host = RecordingHost::with_outputs(&[(0, "DP-1", 0, true)]);
    let effects = ScreenEffects::with_compositor(&shell, Some(host.compositor()));
    assert_eq!(
        host.calls(),
        vec![Call::SetCtm(
            OutputId(0),
            Some(Ctm([0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]))
        )]
    );
    assert_eq!(effects.limits.get(), ["invert"]);
    effects.update(&|value| value.extra_dim_intensity = 0.25);
    if captured {
        let lines: Vec<String> = captured_logs()
            .into_iter()
            .filter(|line| line.contains(NO_MATRIX))
            .collect();
        assert_eq!(lines.len(), 1, "logged once: {lines:?}");
        assert!(lines[0].contains("invert"), "{lines:?}");
        assert!(lines[0].contains("Host::set_ctm"), "{lines:?}");
    } else {
        println!("skipped: another logger is installed, the log lines are not seen");
    }
}

fn dim(intensity: f64) -> Effects {
    Effects {
        invert: false,
        correction: Correction::None,
        last_correction: shader::DEFAULT_CORRECTION,
        extra_dim: true,
        extra_dim_intensity: intensity,
    }
}

fn plain() -> Effects {
    Effects {
        extra_dim: false,
        ..dim(0.5)
    }
}

fn near(left: &[f64; 9], right: &[f64; 9]) -> bool {
    left.iter().zip(right).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[test]
fn the_plan_is_the_shaders_linear_stage_as_one_matrix() {
    // Nothing on: the identity, nothing left out.
    let plan = ctm_plan(&plain());
    assert!(plan.is_identity());
    assert!(plan.dropped.is_empty());
    // Extra dim scales every channel by 1 - intensity.
    let plan = ctm_plan(&dim(0.25));
    assert!(near(
        &plan.matrix,
        &[0.75, 0.0, 0.0, 0.0, 0.75, 0.0, 0.0, 0.0, 0.75]
    ));
    assert!(plan.dropped.is_empty());
    // Grayscale is Rec. 709's luminance in every row: no negative component, so the host takes it; with dim, scaled.
    let mut gray = plain();
    gray.correction = Correction::Grayscale;
    let plan = ctm_plan(&gray);
    assert!(near(&plan.matrix, &shader::GRAYSCALE));
    assert!(plan.dropped.is_empty());
    gray.extra_dim = true;
    gray.extra_dim_intensity = 0.5;
    let plan = ctm_plan(&gray);
    let half: [f64; 9] = shader::GRAYSCALE.map(|value| value * 0.5);
    assert!(near(&plan.matrix, &half));
    // Inversion needs an offset: left out, whatever else is on.
    let mut inverted = dim(0.5);
    inverted.invert = true;
    let plan = ctm_plan(&inverted);
    assert_eq!(plan.dropped, ["invert"]);
    assert!(near(
        &plan.matrix,
        &[0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]
    ));
}

#[test]
fn a_correction_with_a_negative_component_is_left_out_and_never_sent_negative() {
    for correction in [
        Correction::Deuteranomaly,
        Correction::Protanomaly,
        Correction::Tritanomaly,
    ] {
        let mut effects = dim(0.5);
        effects.correction = correction;
        // The correction matrix itself has a negative component, so the plan cannot send it.
        let scaled = shader::correction_matrix(correction).map(|value| value * 0.5);
        assert!(
            scaled.iter().any(|value| *value < 0.0),
            "{correction:?}: {scaled:?}"
        );
        let plan = ctm_plan(&effects);
        // Whatever goes to the host has no negative component.
        assert!(
            plan.matrix
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0),
            "{correction:?}: {:?}",
            plan.matrix
        );
        // The correction is named as left out and extra dim alone remains.
        assert_eq!(plan.dropped, ["correction"], "{correction:?}");
        assert!(near(
            &plan.matrix,
            &[0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]
        ));
    }
}

/// A headless context with the effects on a recording host: DP-1 in sRGB mode with a CTM, DP-2 in HDR with one, and
/// DP-3 in sRGB mode without.
fn embedded_setup(
    name: &str,
) -> (
    Shell,
    Rc<crate::idle::recording_host::RecordingHost>,
    Rc<ScreenEffects>,
) {
    use crate::idle::recording_host::RecordingHost;
    use hypertk::embedded::contract::color::ColorDescription;

    let (shell, _dir) = headless_in(name, |_, _| {});
    let host = RecordingHost::with_outputs(&[
        (0, "DP-1", 0, true),
        (1, "DP-2", 0, true),
        (2, "DP-3", 0, false),
    ]);
    host.set_color(1, ColorDescription::bt2020_pq());
    let effects = ScreenEffects::with_compositor(&shell, Some(host.compositor()));
    (shell, host, effects)
}

fn ctm_calls(host: &crate::idle::recording_host::RecordingHost) -> Vec<(i64, Option<[f64; 9]>)> {
    use crate::idle::recording_host::Call;

    host.calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::SetCtm(output, ctm) => Some((output.0, ctm.map(|ctm| ctm.0))),
            _ => None,
        })
        .collect()
}

#[test]
fn embedded_the_matrix_goes_to_the_srgb_outputs_that_take_one() {
    let (shell, host, effects) = embedded_setup("fx-embedded");
    // Offered: one output in sRGB mode takes a matrix; the monitors are not asked of HyperWM's IPC.
    assert!(effects.available.get());
    assert!(shell.services.hyperwm.take_requests().is_empty());
    assert_eq!(
        effects.outputs.get(),
        Some(SrgbOutputs {
            ids: vec![0.0],
            all: false
        })
    );
    // Nothing on at the start: nothing sent, whatever else sets CTMs is left alone.
    assert!(host.calls().is_empty());
    assert_eq!(effects.sent(OutputId(0)), None);

    effects.set_extra_dim(true);
    assert_eq!(
        ctm_calls(&host),
        vec![(0, Some([0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]))]
    );
    // The HDR output and the one without a CTM are untouched.
    assert_eq!(effects.sent(OutputId(1)), None);
    assert!(effects.limits.get().is_empty());

    // A new intensity is one more matrix; the same one again is not sent again.
    host.clear_calls();
    effects.update(&|effects| effects.extra_dim_intensity = 0.75);
    assert_eq!(
        ctm_calls(&host),
        vec![(0, Some([0.25, 0.0, 0.0, 0.0, 0.25, 0.0, 0.0, 0.0, 0.25]))]
    );
    host.clear_calls();
    effects.apply();
    assert!(host.calls().is_empty());

    // Off: the identity matrix goes back (`None`: the host's default).
    effects.set_extra_dim(false);
    assert_eq!(ctm_calls(&host), vec![(0, None)]);
    assert_eq!(effects.sent(OutputId(0)), Some(None));
}

#[test]
fn embedded_inversion_is_reported_and_not_faked() {
    let (_shell, host, effects) = embedded_setup("fx-embedded-invert");
    effects.set_invert(true);
    assert_eq!(effects.limits.get(), ["invert"]);
    // The matrix is the identity: nothing to send, and nothing pretends to invert.
    assert!(ctm_calls(&host).is_empty());
    effects.set_extra_dim(true);
    assert_eq!(
        ctm_calls(&host),
        vec![(0, Some([0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]))]
    );
    assert_eq!(effects.limits.get(), ["invert"]);
}

#[test]
fn embedded_a_host_without_ctm_makes_the_effects_unavailable() {
    let (_shell, host, effects) = embedded_setup("fx-embedded-unsupported");
    host.make_unsupported("set_ctm");
    assert!(effects.available.get());
    effects.set_extra_dim(true);
    assert!(!effects.available.get());
    assert!(host.calls().is_empty());
    // No retry loop: a later change asks nothing more.
    effects.update(&|effects| effects.extra_dim_intensity = 0.25);
    assert!(host.calls().is_empty());
}

#[test]
fn embedded_outputs_that_come_later_are_followed() {
    use crate::idle::recording_host::RecordingHost;
    use hypertk::embedded::contract::Event;

    let (_shell, host, effects) = embedded_setup("fx-embedded-outputs");
    effects.set_extra_dim(true);
    host.clear_calls();
    let embedded = effects.embedded.as_ref().expect("the embedded backend");
    // A second sRGB output with a CTM appears while the effects are on: it gets the matrix too.
    let info = RecordingHost::output_info(5, "DP-5", 0, true);
    host.set_outputs(&[
        (0, "DP-1", 0, true),
        (1, "DP-2", 0, true),
        (2, "DP-3", 0, false),
        (5, "DP-5", 0, true),
    ]);
    embedded.compositor.handle_event(&Event::OutputAdded(info));
    assert_eq!(
        effects.outputs.get().map(|outputs| outputs.ids),
        Some(vec![0.0, 5.0])
    );
    assert!(
        ctm_calls(&host).contains(&(5, Some([0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]))),
        "{:?}",
        ctm_calls(&host)
    );
}

#[test]
fn embedded_a_matrix_the_host_refuses_is_not_asked_again_until_it_changes() {
    use hypertk::embedded::contract::HostError;

    let (_shell, host, effects) = embedded_setup("fx-embedded-refused");
    host.fail_ctm(HostError::InvalidArgument(
        "a matrix component was invalid".into(),
    ));
    effects.set_extra_dim(true);
    // The effects stay available (only `NotSupported` takes them away); the refused matrix is not sent in a loop.
    assert!(effects.available.get());
    assert!(host.calls().is_empty());
    effects.apply();
    assert!(host.calls().is_empty());
    assert_eq!(
        effects.sent(OutputId(0)),
        Some(Some([0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]))
    );
}

#[test]
fn embedded_the_compositors_own_srgb_description_counts_as_srgb_mode() {
    use crate::idle::recording_host::RecordingHost;
    use hypertk::embedded::contract::color::{Chromaticities, ColorDescription, Primaries};

    let (shell, _dir) = headless_in("fx-embedded-custom-srgb", |_, _| {});
    let host = RecordingHost::with_outputs(&[
        (0, "DP-1", 0, true),
        (1, "DP-2", 0, true),
        (2, "DP-3", 0, true),
        (3, "DP-4", 0, true),
    ]);
    // DP-1: what the compositor reports for its sRGB mode: the chromaticities, and the gamma 2.2 transfer.
    let mut gamma = ColorDescription::srgb();
    gamma.primaries = Primaries::Custom(Chromaticities {
        red: (0.6400, 0.3300),
        green: (0.3000, 0.6000),
        blue: (0.1500, 0.0600),
        white: (0.3127, 0.3290),
    });
    gamma.transfer = TransferFunction::Gamma22;
    host.set_color(0, gamma);
    // DP-2: other chromaticities (Display P3's) are not sRGB.
    let mut wide = gamma;
    wide.primaries = Primaries::Custom(Chromaticities {
        red: (0.680, 0.320),
        green: (0.265, 0.690),
        blue: (0.150, 0.060),
        white: (0.3127, 0.3290),
    });
    host.set_color(1, wide);
    // DP-3: sRGB primaries with the PQ curve is HDR.
    let mut hdr = ColorDescription::srgb();
    hdr.transfer = TransferFunction::St2084Pq;
    host.set_color(2, hdr);
    // DP-4 stays the named sRGB.
    let effects = ScreenEffects::with_compositor(&shell, Some(host.compositor()));
    assert!(effects.available.get());
    assert_eq!(
        effects.outputs.get(),
        Some(SrgbOutputs {
            ids: vec![0.0, 3.0],
            all: false
        })
    );
    effects.set_extra_dim(true);
    let sent: Vec<i64> = ctm_calls(&host).iter().map(|(id, _)| *id).collect();
    assert_eq!(sent, [0, 3]);
}

#[test]
fn embedded_an_output_added_while_every_output_is_srgb_gets_the_matrix() {
    use crate::idle::recording_host::RecordingHost;
    use hypertk::embedded::contract::Event;

    let (shell, _dir) = headless_in("fx-embedded-hotplug", |_, _| {});
    let host = RecordingHost::with_outputs(&[(0, "DP-1", 0, true), (1, "DP-2", 0, true)]);
    let effects = ScreenEffects::with_compositor(&shell, Some(host.compositor()));
    assert_eq!(effects.outputs.get().map(|outputs| outputs.all), Some(true));
    effects.set_extra_dim(true);
    host.clear_calls();
    // The shader text is the same with every output sRGB: only the output change tells of the third one.
    host.set_outputs(&[
        (0, "DP-1", 0, true),
        (1, "DP-2", 0, true),
        (2, "DP-3", 0, true),
    ]);
    let embedded = effects.embedded.as_ref().expect("the embedded backend");
    embedded
        .compositor
        .handle_event(&Event::OutputAdded(RecordingHost::output_info(
            2, "DP-3", 0, true,
        )));
    assert_eq!(
        ctm_calls(&host),
        vec![(2, Some([0.5, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.5]))]
    );
}
