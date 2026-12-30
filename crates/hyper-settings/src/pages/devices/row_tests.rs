// hyper-shell, no QML counterpart: the tests of the device pages' rows against a fake HyperWM and the in-memory store,
// or a private dconf for monitor rules and device entries (docs/SETTINGS.md section 13.1, codes K, M and C): each
// row's value source is made as the page builds it, written like a control writes it, and the stored value is read
// back. HyperWM reads its keys from dconf itself, so no request reaches the compositor. Expected values come from
// HyperWM's schema (the options' types, ranges and choices) and GNOME's keys.
//
// Owner: settings-devices.

use std::rc::Rc;

use hypertk::dconf::Variant;

use super::testkit::{Harness, monitors_reply};
use super::{accessibility, displays, keyboard, options, pointer, xkb};
use crate::controls::Control;
use crate::data::{BoundValue, KeyRef};
use crate::page::{Binding, PageContext, PageSpec};

/// The value source of a row of a page, made as the page builds it.
fn source(page: &PageSpec, id: &str, context: &Rc<PageContext>) -> BoundValue {
    let row = page
        .row(id)
        .unwrap_or_else(|| panic!("no row {id} on {}", page.id));
    let Binding::Source(make) = row.binding else {
        panic!("{id} is no source row");
    };
    make(context).unwrap_or_else(|| panic!("{id} has no value"))
}

/// What the store holds at a key (set or not: the effective value).
fn stored(context: &Rc<PageContext>, path: &'static str) -> Variant {
    context
        .store
        .value(&KeyRef::new(path))
        .unwrap_or_else(|| panic!("{path} is not in the store"))
        .get()
}

#[test]
fn repeat_keys_write_rate_zero_and_bring_back_the_last_rate() {
    let harness = Harness::new("settings-devices-repeat", &[]);
    let page = keyboard::page();
    let toggle = source(&page, "input/keyboard/repeat", &harness.context);
    // HyperWM's default rate (25) repeats.
    assert_eq!(toggle.get(), Variant::Boolean(true));
    toggle.set(Variant::Boolean(false)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_REPEAT_RATE.key),
        Variant::Int64(0)
    );
    assert_eq!(toggle.get(), Variant::Boolean(false));
    // Back on: the rate that was turned off comes back.
    toggle.set(Variant::Boolean(true)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_REPEAT_RATE.key),
        Variant::Int64(25)
    );
    // A speed of 40, off, on: 40 again.
    let speed = source(&page, "input/keyboard/repeat-speed", &harness.context);
    speed.set(Variant::Int64(40)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_REPEAT_RATE.key),
        Variant::Int64(40)
    );
    toggle.set(Variant::Boolean(false)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_REPEAT_RATE.key),
        Variant::Int64(0)
    );
    toggle.set(Variant::Boolean(true)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_REPEAT_RATE.key),
        Variant::Int64(40)
    );
    harness.assert_nothing_sent();
}

#[test]
fn the_repeat_speed_and_delay_are_locked_while_keys_do_not_repeat() {
    let harness = Harness::new("settings-devices-repeat-lock", &[]);
    let page = keyboard::page();
    let toggle = source(&page, "input/keyboard/repeat", &harness.context);
    let speed = source(&page, "input/keyboard/repeat-speed", &harness.context);
    let delay = source(&page, "input/keyboard/repeat-delay", &harness.context);
    assert!(speed.writable().get() && delay.writable().get());
    toggle.set(Variant::Boolean(false)).unwrap();
    assert!(!speed.writable().get(), "the speed is locked at rate 0");
    assert!(!delay.writable().get(), "the delay is locked at rate 0");
    // The delay is the option's own, 100 to 2000 ms in the schema.
    toggle.set(Variant::Boolean(true)).unwrap();
    delay.set(Variant::Int64(2000)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_REPEAT_DELAY.key),
        Variant::Int64(2000)
    );
    assert!(
        delay.set(Variant::Int64(5000)).is_err(),
        "above the schema's 2000"
    );
}

#[test]
fn mouse_acceleration_writes_adaptive_and_flat() {
    let harness = Harness::new("settings-devices-accel", &[]);
    let page = pointer::page();
    let toggle = source(&page, "input/mouse/acceleration", &harness.context);
    // Unset reads as the device's default profile: acceleration on.
    assert_eq!(toggle.get(), Variant::Boolean(true));
    toggle.set(Variant::Boolean(false)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_ACCEL_PROFILE.key),
        Variant::String("flat".to_owned())
    );
    assert_eq!(toggle.get(), Variant::Boolean(false));
    toggle.set(Variant::Boolean(true)).unwrap();
    // HyperWM's allowed values have no empty profile: the default is written by name.
    assert_eq!(
        stored(&harness.context, options::INPUT_ACCEL_PROFILE.key),
        Variant::String("adaptive".to_owned())
    );
    assert_eq!(toggle.get(), Variant::Boolean(true));
    harness.assert_nothing_sent();
}

#[test]
fn the_scroll_method_and_the_tap_buttons_write_their_nicks() {
    let harness = Harness::new("settings-devices-scroll", &[]);
    let page = pointer::page();
    let method = source(&page, "input/mouse/scroll-method", &harness.context);
    let buttons = source(&page, "input/mouse/tap-buttons", &harness.context);
    // The device's defaults read as the first choice.
    assert_eq!(method.get(), Variant::String("2fg".to_owned()));
    assert_eq!(buttons.get(), Variant::String("lrm".to_owned()));
    method.set(Variant::String("edge".to_owned())).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_SCROLL_METHOD.key),
        Variant::String("edge".to_owned())
    );
    buttons.set(Variant::String("lmr".to_owned())).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_TOUCHPAD_TAP_BUTTON_MAP.key),
        Variant::String("lmr".to_owned())
    );
    assert_eq!(method.get(), Variant::String("edge".to_owned()));
    assert_eq!(buttons.get(), Variant::String("lmr".to_owned()));
    // Only the two nicks the group offers.
    assert!(method.set(Variant::String("no_scroll".to_owned())).is_err());
}

fn registry() -> xkb::Registry {
    xkb::parse(
        r#"<xkbConfigRegistry><optionList>
        <group><configItem><name>grp</name></configItem>
          <option><configItem><name>grp:alt_shift_toggle</name><description>Alt+Shift</description></configItem></option>
        </group>
        <group><configItem><name>compose</name></configItem>
          <option><configItem><name>compose:ralt</name><description>Right Alt</description></configItem></option>
        </group></optionList></xkbConfigRegistry>"#,
    )
}

#[test]
fn the_switch_and_the_compose_key_share_kb_options_without_touching_each_other() {
    let harness = Harness::new("settings-devices-kb-options", &[]);
    let registry = registry();
    let (switch, switch_options) = keyboard::option_group_value(&harness.context, "grp", &registry);
    let (compose, _) = keyboard::option_group_value(&harness.context, "compose", &registry);
    assert_eq!(switch_options.len(), 2, "None and Alt+Shift");
    assert_eq!(switch.get(), Variant::String(String::new()));
    switch
        .set(Variant::String("grp:alt_shift_toggle".to_owned()))
        .unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_OPTIONS.key),
        Variant::String("grp:alt_shift_toggle".to_owned())
    );
    compose
        .set(Variant::String("compose:ralt".to_owned()))
        .unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_OPTIONS.key),
        Variant::String("grp:alt_shift_toggle,compose:ralt".to_owned())
    );
    assert_eq!(compose.get(), Variant::String("compose:ralt".to_owned()));
    assert_eq!(
        switch.get(),
        Variant::String("grp:alt_shift_toggle".to_owned())
    );
    // None removes only its own group.
    switch.set(Variant::String(String::new())).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_OPTIONS.key),
        Variant::String("compose:ralt".to_owned())
    );
    compose.set(Variant::String(String::new())).unwrap();
    // No options at all: HyperWM's empty-string marker.
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_OPTIONS.key),
        Variant::String("[[EMPTY]]".to_owned())
    );
}

#[test]
fn the_alternate_characters_key_is_the_lv3_group_of_kb_options_beside_the_others() {
    let harness = Harness::new("settings-devices-lv3", &[]);
    let registry = xkb::parse(
        r#"<xkbConfigRegistry><optionList>
        <group><configItem><name>lv3</name></configItem>
          <option><configItem><name>lv3:ralt_switch</name><description>Right Alt</description></configItem></option>
          <option><configItem><name>lv3:caps_switch</name><description>Caps Lock</description></configItem></option>
        </group>
        <group><configItem><name>compose</name></configItem>
          <option><configItem><name>compose:ralt</name><description>Right Alt</description></configItem></option>
        </group></optionList></xkbConfigRegistry>"#,
    );
    let (alternate, choices) = keyboard::option_group_value(&harness.context, "lv3", &registry);
    let (compose, _) = keyboard::option_group_value(&harness.context, "compose", &registry);
    // None, then the usual one first.
    assert_eq!(choices[0].label, "None");
    assert_eq!(choices[1].label, "Right Alt");
    alternate
        .set(Variant::String("lv3:caps_switch".to_owned()))
        .unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_OPTIONS.key),
        Variant::String("lv3:caps_switch".to_owned())
    );
    compose
        .set(Variant::String("compose:ralt".to_owned()))
        .unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_OPTIONS.key),
        Variant::String("lv3:caps_switch,compose:ralt".to_owned())
    );
    assert_eq!(
        alternate.get(),
        Variant::String("lv3:caps_switch".to_owned())
    );
    // A choice of another group is no choice of this one.
    assert!(
        alternate
            .set(Variant::String("compose:ralt".to_owned()))
            .is_err()
    );
}

#[test]
fn input_sources_write_the_layouts_and_then_their_variants() {
    let harness = Harness::new("settings-devices-sources", &[]);
    let (layout, variant) = keyboard::source_values(&harness.context);
    let sources = vec![
        ("us".to_owned(), "dvorak".to_owned()),
        ("pl".to_owned(), String::new()),
    ];
    keyboard::write_sources(&layout, &variant, &sources).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_VARIANT.key),
        Variant::String("dvorak,".to_owned())
    );
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_LAYOUT.key),
        Variant::String("us,pl".to_owned())
    );
    // Without variants HyperWM's empty-string marker is stored.
    keyboard::write_sources(&layout, &variant, &[("us".to_owned(), String::new())]).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_KB_VARIANT.key),
        Variant::String("[[EMPTY]]".to_owned())
    );
}

#[test]
fn large_text_is_the_text_scaling_factor_of_gnomes_key() {
    let harness = Harness::new("settings-devices-large-text", &[]);
    let page = accessibility::page();
    let toggle = source(&page, "accessibility/large-text", &harness.context);
    let key = accessibility::keys::TEXT_SCALING;
    assert_eq!(toggle.get(), Variant::Boolean(false));
    toggle.set(Variant::Boolean(true)).unwrap();
    assert_eq!(stored(&harness.context, key), Variant::Double(1.25));
    assert_eq!(toggle.get(), Variant::Boolean(true));
    toggle.set(Variant::Boolean(false)).unwrap();
    assert_eq!(stored(&harness.context, key), Variant::Double(1.0));
    // Another factor set elsewhere counts as on.
    harness
        .context
        .store
        .value(&KeyRef::new(key))
        .unwrap()
        .set(Variant::Double(1.5))
        .unwrap();
    assert_eq!(toggle.get(), Variant::Boolean(true));
}

#[test]
fn zoom_writes_the_factor_and_unlocks_the_magnification() {
    let harness = Harness::new("settings-devices-zoom", &[]);
    let page = accessibility::page();
    let zoom = source(&page, "accessibility/zoom", &harness.context);
    let magnification = source(&page, "accessibility/magnification", &harness.context);
    assert_eq!(zoom.get(), Variant::Boolean(false));
    assert!(
        !magnification.writable().get(),
        "no magnification without zoom"
    );
    zoom.set(Variant::Boolean(true)).unwrap();
    assert_eq!(
        stored(&harness.context, options::CURSOR_ZOOM_FACTOR.key),
        Variant::Double(2.0)
    );
    assert!(magnification.writable().get());
    magnification.set(Variant::Double(3.5)).unwrap();
    assert_eq!(
        stored(&harness.context, options::CURSOR_ZOOM_FACTOR.key),
        Variant::Double(3.5)
    );
    // Off writes 1; on again brings the last factor back.
    zoom.set(Variant::Boolean(false)).unwrap();
    assert_eq!(
        stored(&harness.context, options::CURSOR_ZOOM_FACTOR.key),
        Variant::Double(1.0)
    );
    zoom.set(Variant::Boolean(true)).unwrap();
    assert_eq!(
        stored(&harness.context, options::CURSOR_ZOOM_FACTOR.key),
        Variant::Double(3.5)
    );
    harness.assert_nothing_sent();
    assert!(
        magnification.set(Variant::Double(11.0)).is_err(),
        "above the schema's 10"
    );
}

#[test]
fn the_touchpad_rows_need_a_touchpad_in_the_compositors_device_list() {
    let page = pointer::page();
    let row = page
        .row(options::INPUT_TOUCHPAD_TAP_TO_CLICK.key)
        .expect("the tap row");
    {
        let none = Harness::new("settings-devices-no-touchpad", &[]);
        let available = row.available.expect("an availability")(&none.context);
        assert_eq!(
            available.get(),
            crate::page::Availability::Unavailable(pointer::NO_TOUCHPAD.to_owned())
        );
    }
    // A device list with a touchpad (HyperWM's `j/devices`).
    let devices = r#"{"mice": [
        {"address": "0x1", "name": "acme-optical-mouse", "defaultSpeed": 0.0, "scrollFactor": 1.0},
        {"address": "0x2", "name": "acme-touchpad", "defaultSpeed": 0.0, "scrollFactor": 1.0}],
        "keyboards": [], "tablets": [], "touch": [], "switches": []}"#;
    let with = Harness::new("settings-devices-touchpad", &[("j/devices", devices)]);
    let available = row.available.expect("an availability")(&with.context);
    with.dispatch_until(|| available.get() == crate::page::Availability::Available);
}

#[test]
fn a_display_change_is_previewed_through_keyword_and_asks_to_keep_it() {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0), ("DP-2", 1920, 1080, 2560, 0)]);
    let Some(harness) =
        Harness::with_dconf("settings-devices-outputs", &[("j/monitors all", &reply)])
    else {
        return;
    };
    let state = displays::outputs::new_state(&harness.context);
    harness.dispatch_until(|| state.monitors.get_untracked().len() == 2);
    displays::outputs::apply(&state, "DP-1", displays::rules::Change::Scale(1.25));
    // Applied at once in HyperWM's run-time layer (`keyword monitor`), not stored.
    let candidate = harness.wait_for_preview("DP-1", |rule| rule.scale.as_deref() == Some("1.25"));
    assert!(
        candidate.keyword_text().starts_with("DP-1, 2560x1440@"),
        "{}",
        candidate.keyword_text()
    );
    assert_eq!(harness.rule("DP-1"), None, "a preview stores nothing");
    // The question is open with its two answers.
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::Dialog
    );
    let labels: Vec<String> = harness
        .context
        .overlay
        .entries()
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert!(
        labels.iter().any(|label| label == "Keep") && labels.iter().any(|label| label == "Revert"),
        "{labels:?}"
    );
    // Reverting drops the run-time rule (`keyword reset monitor`): HyperWM applies the stored list again (here no
    // entry, so its defaults for the output). dconf is never written.
    assert!(harness.context.overlay.activate("Revert"));
    harness.wait_for_request("keyword reset monitor DP-1");
    assert_eq!(harness.rule("DP-1"), None);
    assert_eq!(harness.context.compositor.previewed_rule("DP-1"), None);
    harness.dispatch_for(std::time::Duration::from_millis(200));
    assert_eq!(
        harness.commands(),
        [
            format!("keyword monitor {}", candidate.keyword_text()),
            "keyword reset monitor DP-1".to_owned()
        ]
    );
}

#[test]
fn a_display_change_that_needs_confirmation_is_refused_without_hyperwm() {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0), ("DP-2", 1920, 1080, 2560, 0)]);
    let Some(harness) = Harness::with_dconf(
        "settings-devices-outputs-offline",
        &[("j/monitors all", &reply)],
    ) else {
        return;
    };
    let state = displays::outputs::new_state(&harness.context);
    harness.dispatch_until(|| state.monitors.get_untracked().len() == 2);
    // The connection ends (as at HyperWM's restart): such a change can only be applied as a confirmed preview, so it
    // is refused with the reason; nothing is stored, nothing is sent and no question opens.
    harness.context.compositor.stop();
    assert!(!harness.context.compositor.connected().get_untracked());
    displays::outputs::apply(&state, "DP-1", displays::rules::Change::Scale(1.25));
    assert_eq!(
        harness.context.overlay.snackbar_text().as_deref(),
        Some(displays::outputs::NOT_CONNECTED_REASON)
    );
    assert_ne!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::Dialog
    );
    harness.assert_nothing_sent();
    assert_eq!(harness.rule("DP-1"), None);
    assert_eq!(harness.context.compositor.previewed_rule("DP-1"), None);
}

#[test]
fn keeping_a_display_change_leaves_it_and_ten_bits_need_no_question() {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0), ("DP-2", 1920, 1080, 2560, 0)]);
    let Some(harness) = Harness::with_dconf(
        "settings-devices-outputs-keep",
        &[("j/monitors all", &reply)],
    ) else {
        return;
    };
    let state = displays::outputs::new_state(&harness.context);
    harness.dispatch_until(|| state.monitors.get_untracked().len() == 2);
    displays::outputs::apply(&state, "DP-2", displays::rules::Change::Transform(1));
    harness.wait_for_preview("DP-2", |rule| rule.transform == Some(1));
    assert_eq!(harness.rule("DP-2"), None, "stored only when kept");
    // Keep stores the rule in dconf (which drops HyperWM's run-time value); no reset is sent.
    assert!(harness.context.overlay.activate("Keep"));
    harness.wait_for_rule("DP-2", |rule| rule.transform == Some(1));
    harness.dispatch_for(std::time::Duration::from_millis(200));
    assert_eq!(
        harness.rule("DP-2").and_then(|rule| rule.transform),
        Some(1)
    );
    assert!(
        !harness
            .commands()
            .iter()
            .any(|command| command.starts_with("keyword reset"))
    );
    assert_eq!(harness.context.compositor.previewed_rule("DP-2"), None);
    // Ten bits: stored at once, no dialog.
    displays::outputs::apply(&state, "DP-2", displays::rules::Change::TenBit(true));
    harness.wait_for_rule("DP-2", |rule| rule.bitdepth == Some(10));
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::None
    );
}

#[test]
fn the_last_enabled_output_cannot_be_turned_off() {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0)]);
    let harness = Harness::new(
        "settings-devices-last-output",
        &[("j/monitors all", &reply)],
    );
    let state = displays::outputs::new_state(&harness.context);
    harness.dispatch_until(|| state.monitors.get_untracked().len() == 1);
    let monitors = state.monitors.get_untracked();
    assert!(!displays::rules::can_disable(&monitors, "DP-1"));
}

/// The canned `j/monitors all` reply of two outputs, DP-2 mirroring DP-1 and adaptive sync active on both.
fn mirrored_reply() -> String {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0), ("DP-2", 1920, 1080, 2560, 0)])
        .replace("\"vrr\": false", "\"vrr\": true");
    // The second entry only: `mirrorOf` is the id of the mirrored output.
    reply
        .replacen("\"mirrorOf\": \"none\"", "\"mirrorOf\": \"KEEP\"", 1)
        .replacen("\"mirrorOf\": \"none\"", "\"mirrorOf\": \"0\"", 1)
        .replacen("\"mirrorOf\": \"KEEP\"", "\"mirrorOf\": \"none\"", 1)
}

#[test]
fn a_display_change_keeps_the_outputs_own_vrr_setting_and_its_mirroring() {
    let reply = mirrored_reply();
    let Some(harness) = Harness::with_dconf(
        "settings-devices-outputs-pins",
        &[("j/monitors all", &reply)],
    ) else {
        return;
    };
    let state = displays::outputs::new_state(&harness.context);
    harness.dispatch_until(|| state.monitors.get_untracked().len() == 2);
    displays::outputs::apply(&state, "DP-2", displays::rules::Change::Scale(1.5));
    let applied = harness.wait_for_preview("DP-2", |rule| rule.scale.as_deref() == Some("1.5"));
    // Adaptive sync is active right now, but the output has no setting of its own: it keeps following misc:vrr (-1).
    assert_eq!(applied.vrr, Some(-1), "{applied:?}");
    // DP-2 mirrors DP-1 (by id in the reply): the rule names it.
    assert_eq!(applied.mirror.as_deref(), Some("DP-1"), "{applied:?}");
}

#[test]
fn closing_the_question_drops_the_preview_and_leaves_the_stored_entry() {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0), ("DP-2", 1920, 1080, 2560, 0)]);
    let Some(harness) = Harness::with_dconf(
        "settings-devices-outputs-escape",
        &[("j/monitors all", &reply)],
    ) else {
        return;
    };
    let state = displays::outputs::new_state(&harness.context);
    harness.dispatch_until(|| state.monitors.get_untracked().len() == 2);
    // A stored rule that sets only the scale: the mode and the position are the output's own.
    harness
        .context
        .compositor
        .set_monitor_rule(&crate::compositor::MonitorRule {
            output: "DP-1".to_owned(),
            scale: Some("1.5".to_owned()),
            ..crate::compositor::MonitorRule::default()
        })
        .unwrap();
    harness.dispatch_until(|| {
        state
            .monitors
            .get_untracked()
            .iter()
            .any(|monitor| monitor.name == "DP-1")
    });
    displays::outputs::apply(&state, "DP-1", displays::rules::Change::Position(100, 0));
    let candidate =
        harness.wait_for_preview("DP-1", |rule| rule.position.as_deref() == Some("100x0"));
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::Dialog
    );
    let stored = Some(crate::compositor::MonitorRule {
        output: "DP-1".to_owned(),
        scale: Some("1.5".to_owned()),
        ..crate::compositor::MonitorRule::default()
    });
    assert_eq!(harness.rule("DP-1"), stored);
    // Escape (the dialog closes without an answer) counts as a revert, within the countdown's one-second tick.
    harness.context.overlay.close();
    // The revert drops the run-time rule, so the stored entry (the scale alone) applies again; it is not rewritten.
    harness.wait_for_request("keyword reset monitor DP-1");
    harness.dispatch_for(std::time::Duration::from_millis(200));
    assert_eq!(harness.rule("DP-1"), stored);
    assert_eq!(
        harness.commands(),
        [
            format!("keyword monitor {}", candidate.keyword_text()),
            "keyword reset monitor DP-1".to_owned()
        ]
    );
}

// ---- the cards of the Displays page, driven through their controls ------------------------------------------------

/// The canned `j/monitors all` reply of the cards' tests: DP-1 (2560 x 1440 at 143.972 Hz, also at 59.95 Hz, and
/// 1920 x 1080 at 60 and 120 Hz) and DP-2 (1920 x 1080), the second one in the HDR preset.
fn cards_reply() -> String {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0), ("DP-2", 1920, 1080, 2560, 0)]);
    reply
        .replacen(
            "\"1920x1080@60.00Hz\"]",
            "\"1920x1080@60.00Hz\", \"1920x1080@120.00Hz\"]",
            1,
        )
        .replace(
            "\"colorManagementPreset\": \"srgb\"",
            "\"colorManagementPreset\": \"KEEP\"",
        )
        .replacen(
            "\"colorManagementPreset\": \"KEEP\"",
            "\"colorManagementPreset\": \"srgb\"",
            1,
        )
        .replacen(
            "\"colorManagementPreset\": \"KEEP\"",
            "\"colorManagementPreset\": \"hdr\"",
            1,
        )
}

/// The outputs control of the page, built as the page builds it in the harness's window, once the cards of `count`
/// outputs exist.
fn outputs_in_window(harness: &Harness, count: usize) -> Rc<dyn Control> {
    let page = displays::page();
    let row = page.row("displays/outputs").expect("the outputs row");
    let control = displays::outputs::build(&harness.context, row);
    let host = hypertk::Item::new();
    harness.window().content_item().add_child(&host);
    host.width.set(800.0);
    host.height.set(3200.0);
    host.add_child(control.item());
    let width = host.width.clone();
    control.item().width.bind(move || width.get());
    let last = format!("{}{}", displays::outputs::LAST_PART, count - 1);
    harness.dispatch_until(|| {
        harness.frame(16);
        control.parts().iter().any(|(name, _)| *name == last)
    });
    // The part names of the cards that have no HDR rows shown are there anyway; lay everything out.
    harness.frame(50);
    control
}

/// A named part of the control.
fn part_of(control: &Rc<dyn Control>, name: &str) -> hypertk::Item {
    control
        .parts()
        .into_iter()
        .find(|(known, _)| *known == name)
        .unwrap_or_else(|| panic!("no part {name}"))
        .1
}

/// Opens a dropdown part's menu with a tap and picks the entry with this label.
fn pick_entry(harness: &Harness, control: &Rc<dyn Control>, part: &str, label: &str) {
    harness.tap(&part_of(control, part));
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::Menu,
        "{part} opens its menu"
    );
    assert!(
        harness.context.overlay.activate(label),
        "{part}'s menu has {label}"
    );
    harness.frame(50);
}

/// Answers "Keep these display settings?" with Keep.
fn keep_the_change(harness: &Harness) {
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::Dialog,
        "the change asks first"
    );
    assert!(harness.context.overlay.activate("Keep"));
    harness.frame(50);
}

/// The text a dropdown part shows (its accessible value).
fn shown_by(item: &hypertk::Item) -> String {
    item.accessible().value.get_untracked().unwrap_or_default()
}

#[test]
fn the_resolution_dropdown_changes_the_size_and_keeps_the_nearest_rate() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-resolution",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    // The sizes the output offers, largest first, and the running one is the shown one.
    let resolution = part_of(&control, "resolution0");
    assert_eq!(shown_by(&resolution), "2560 × 1440");
    pick_entry(&harness, &control, "resolution0", "1920 × 1080");
    // 143.972 Hz is nearest to the 120 Hz mode of the new size.
    harness.wait_for_preview("DP-1", |rule| rule.mode.as_deref() == Some("1920x1080@120"));
    keep_the_change(&harness);
    harness.wait_for_rule("DP-1", |rule| rule.mode.as_deref() == Some("1920x1080@120"));
    // The rule is stored with the mode too.
    let stored = harness.context.compositor.monitor_rules().get_untracked();
    assert_eq!(
        stored
            .iter()
            .find(|rule| rule.output == "DP-1")
            .and_then(|rule| rule.mode.clone())
            .as_deref(),
        Some("1920x1080@120")
    );
}

#[test]
fn the_refresh_rate_dropdown_changes_only_the_rate_of_the_running_size() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-rate",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    assert_eq!(shown_by(&part_of(&control, "rate0")), "143.97 Hz");
    pick_entry(&harness, &control, "rate0", "59.95 Hz");
    harness.wait_for_preview("DP-1", |rule| {
        rule.mode.as_deref() == Some("2560x1440@59.95")
    });
    keep_the_change(&harness);
    harness.wait_for_rule("DP-1", |rule| {
        rule.mode.as_deref() == Some("2560x1440@59.95")
    });
}

#[test]
fn the_mirror_dropdown_names_the_other_outputs_and_off_clears_it() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-mirror-row",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    assert_eq!(shown_by(&part_of(&control, "mirror1")), "Off");
    pick_entry(&harness, &control, "mirror1", "DP-1");
    harness.wait_for_rule("DP-2", |rule| rule.mirror.as_deref() == Some("DP-1"));
    // Mirroring is no change that can leave no screen: no question.
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::None
    );
    // HyperWM now reports DP-2 as mirroring DP-1 (by id), and the dropdown shows it.
    // (The compositor service refetches the outputs it lists, `j/monitors`, and the page's helper then asks again for
    // all of them.)
    harness.fake.reply("j/monitors", &reply);
    harness.fake.reply(
        "j/monitors all",
        &reply
            .replacen("\"mirrorOf\": \"none\"", "\"mirrorOf\": \"KEEP\"", 1)
            .replacen("\"mirrorOf\": \"none\"", "\"mirrorOf\": \"0\"", 1)
            .replacen("\"mirrorOf\": \"KEEP\"", "\"mirrorOf\": \"none\"", 1),
    );
    harness
        .context
        .services
        .hyperwm()
        .expect("the compositor service")
        .refresh();
    harness.dispatch_until(|| shown_by(&part_of(&control, "mirror1")) == "DP-1");
    pick_entry(&harness, &control, "mirror1", "Off");
    harness.wait_for_rule("DP-2", |rule| rule.mirror.as_deref() == Some(""));
    harness.assert_nothing_sent();
}

#[test]
fn the_variable_refresh_dropdown_writes_the_outputs_own_setting() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-vrr-row",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    // Without an entry of its own the output follows the global default.
    assert_eq!(shown_by(&part_of(&control, "vrr1")), "Default");
    pick_entry(&harness, &control, "vrr1", "Fullscreen only");
    harness.wait_for_rule("DP-2", |rule| rule.vrr == Some(2));
    let stored = harness.context.compositor.monitor_rules().get_untracked();
    assert_eq!(
        stored
            .iter()
            .find(|rule| rule.output == "DP-2")
            .and_then(|rule| rule.vrr),
        Some(2)
    );
    harness.dispatch_until(|| shown_by(&part_of(&control, "vrr1")) == "Fullscreen only");
    // Back to the global default: -1.
    pick_entry(&harness, &control, "vrr1", "Default");
    harness.wait_for_rule("DP-2", |rule| rule.vrr == Some(-1));
}

#[test]
fn the_variable_refresh_dropdown_is_off_with_its_reason_on_a_display_that_cannot_do_it() {
    // DP-1 reports no variable refresh rate (the headless outputs of a nested compositor do not either), DP-2 does.
    let reply = cards_reply().replacen("\"vrrCapable\": true", "\"vrrCapable\": false", 1);
    let harness = Harness::with_window(
        "settings-devices-vrr-incapable",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    );
    let control = outputs_in_window(&harness, 2);
    let described = |part: &str| {
        part_of(&control, part)
            .accessible()
            .description
            .get_untracked()
    };
    assert_eq!(described("vrr0"), displays::outputs::NO_VRR);
    assert_eq!(described("vrr1"), "");
    // A tap on the one that cannot opens no menu and stores no rule; the other opens its menu.
    harness.tap(&part_of(&control, "vrr0"));
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::None
    );
    assert!(
        harness
            .context
            .compositor
            .monitor_rules()
            .get_untracked()
            .is_empty()
    );
    harness.tap(&part_of(&control, "vrr1"));
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::Menu
    );
}

/// The parts of a card's rows that show only while its output is in HDR.
const HDR_ONLY: [&str; 7] = [
    "sdrbrightness",
    "sdrsaturation",
    "sdrwhite",
    "sdrblack",
    "peak",
    "average",
    "minimum",
];

/// A tap at the left (`false`) or right end of the track of a slider part: a logarithmic slider's track ends where its
/// 120 dp field and the 8 dp gap before it start, a linear one's before its 64 dp label and the gap.
fn tap_track_end(harness: &Harness, slider: &hypertk::Item, right: bool, logarithmic: bool) {
    let rect = slider.window_bounds();
    let end = if logarithmic { 128.0 } else { 72.0 };
    let x = if right {
        rect.x + rect.width - end - 2.0
    } else {
        rect.x + 1.0
    };
    harness.tap_at(hypertk::core::geom::Point::new(
        x,
        rect.y + rect.height / 2.0,
    ));
}

/// The number field of a logarithmic slider part (its last child, after the track).
fn field_of(slider: &hypertk::Item) -> hypertk::Item {
    slider
        .children()
        .last()
        .cloned()
        .expect("the slider's field")
}

#[test]
fn the_hdr_switch_picks_the_preset_and_the_hdr_rows_follow_it() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-hdr-row",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    // DP-1 reports HDR and is in the sRGB preset: the switch turns the HDR preset on, with the ten bit format it needs.
    harness.tap(&part_of(&control, "hdr0"));
    let applied = harness.wait_for_rule("DP-1", |rule| rule.cm.as_deref() == Some("hdr"));
    assert_eq!(applied.bitdepth, Some(10), "{applied:?}");
    assert_eq!(
        harness.context.overlay.kind(),
        crate::frame::overlay::OverlayKind::None,
        "no question for the colour preset"
    );
    // DP-2 is in the HDR preset: its rows of HDR mode are shown, DP-1's are not (HyperWM has not applied DP-1's rule).
    for part in HDR_ONLY {
        assert!(
            part_of(&control, &format!("{part}1")).effective_visible(),
            "{part}"
        );
        assert!(
            !part_of(&control, &format!("{part}0")).effective_visible(),
            "{part}"
        );
    }
    // The rows of both modes show on both cards.
    for part in ["preset", "sdreotf", "hdrsupport", "widecolor"] {
        for index in 0..2 {
            assert!(
                part_of(&control, &format!("{part}{index}")).effective_visible(),
                "{part}{index}"
            );
        }
    }
    // The right end of the brightness slider is 10×, the left end 0.1× (the earlier slider ran from 0.5× to 2×).
    tap_track_end(&harness, &part_of(&control, "sdrbrightness1"), true, true);
    harness.wait_for_rule("DP-2", |rule| rule.sdrbrightness == Some(10.0));
    tap_track_end(&harness, &part_of(&control, "sdrbrightness1"), false, true);
    harness.wait_for_rule("DP-2", |rule| rule.sdrbrightness == Some(0.1));
    // The saturation slider runs from 0 (grey) to 4×.
    tap_track_end(&harness, &part_of(&control, "sdrsaturation1"), true, false);
    harness.wait_for_rule("DP-2", |rule| rule.sdrsaturation == Some(4.0));
    tap_track_end(&harness, &part_of(&control, "sdrsaturation1"), false, false);
    harness.wait_for_rule("DP-2", |rule| rule.sdrsaturation == Some(0.0));
    // Turning HDR off writes the sRGB preset back (DP-2 is in the HDR preset).
    harness.tap(&part_of(&control, "hdr1"));
    harness.wait_for_rule("DP-2", |rule| rule.cm.as_deref() == Some("srgb"));
    harness.assert_nothing_sent();
}

#[test]
fn the_luminance_rows_write_whole_nits_from_edid_and_full_precision() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-luminances",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    // Without a rule of its own, DP-2 shows what it reports (SDR content's luminances, the canned reply's) and
    // HyperWM's defaults (the overrides take the EDID's values).
    assert_eq!(shown_by(&part_of(&control, "sdrwhite1")), "80 nits");
    assert_eq!(shown_by(&part_of(&control, "sdrblack1")), "0.2 nits");
    for part in ["peak1", "average1", "minimum1"] {
        assert_eq!(shown_by(&part_of(&control, part)), "From EDID", "{part}");
    }
    // SDR white: whole nits up to 10000 at the track's right end, 40 at its left end.
    tap_track_end(&harness, &part_of(&control, "sdrwhite1"), true, true);
    harness.wait_for_rule("DP-2", |rule| rule.sdr_max_luminance == Some(10_000));
    tap_track_end(&harness, &part_of(&control, "sdrwhite1"), false, true);
    harness.wait_for_rule("DP-2", |rule| rule.sdr_max_luminance == Some(40));
    // The peak: 10000 at the right end, From EDID (-1) at the left end.
    tap_track_end(&harness, &part_of(&control, "peak1"), true, true);
    harness.wait_for_rule("DP-2", |rule| rule.max_luminance == Some(10_000));
    assert_eq!(shown_by(&part_of(&control, "peak1")), "10000 nits");
    tap_track_end(&harness, &part_of(&control, "peak1"), false, true);
    harness.wait_for_rule("DP-2", |rule| rule.max_luminance == Some(-1));
    assert_eq!(shown_by(&part_of(&control, "peak1")), "From EDID");
    // Typed numbers: the average in whole nits, below the range its minimum.
    harness.type_into(&field_of(&part_of(&control, "average1")), "650");
    harness.wait_for_rule("DP-2", |rule| rule.max_avg_luminance == Some(650));
    harness.type_into(&field_of(&part_of(&control, "average1")), "30 nits");
    harness.wait_for_rule("DP-2", |rule| rule.max_avg_luminance == Some(80));
    // SDR black and the minimum keep four decimals exactly, and the minimum's 0 is a real black, not the EDID's.
    harness.type_into(&field_of(&part_of(&control, "sdrblack1")), "0.0003");
    let rule = harness.wait_for_rule("DP-2", |rule| rule.sdr_min_luminance == Some(0.0003));
    assert_eq!(rule.sdr_min_luminance, Some(0.0003));
    assert_eq!(shown_by(&part_of(&control, "sdrblack1")), "0.0003 nits");
    harness.type_into(&field_of(&part_of(&control, "minimum1")), "0.0012");
    harness.wait_for_rule("DP-2", |rule| rule.min_luminance == Some(0.0012));
    harness.type_into(&field_of(&part_of(&control, "minimum1")), "0");
    harness.wait_for_rule("DP-2", |rule| rule.min_luminance == Some(0.0));
    assert_eq!(shown_by(&part_of(&control, "minimum1")), "0 nits");
    harness.type_into(&field_of(&part_of(&control, "minimum1")), "from edid");
    harness.wait_for_rule("DP-2", |rule| rule.min_luminance == Some(-1.0));
    // Every field the cards wrote is in the stored rule, together: no edit dropped another one.
    let stored = harness.rule("DP-2").expect("DP-2's rule");
    assert_eq!(stored.sdr_max_luminance, Some(40));
    assert_eq!(stored.max_luminance, Some(-1));
    assert_eq!(stored.max_avg_luminance, Some(80));
    assert_eq!(stored.sdr_min_luminance, Some(0.0003));
    assert_eq!(stored.min_luminance, Some(-1.0));
    harness.assert_nothing_sent();
}

#[test]
fn a_card_without_a_rule_of_its_own_shows_the_rule_for_every_output_and_an_edit_keeps_it() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-every-output",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    // The rule for every output no other rule names (an empty output, HyperWM's catch-all).
    let every = crate::compositor::MonitorRule {
        output: String::new(),
        max_luminance: Some(1200),
        sdr_eotf: Some("gamma22".to_owned()),
        ..crate::compositor::MonitorRule::default()
    };
    harness
        .context
        .store
        .value(&KeyRef::new(crate::compositor::MONITORS_KEY))
        .expect("the monitor list")
        .set(Variant::Array(
            hypertk::dconf::VariantType::new("a{sv}").expect("a{sv} is a type"),
            vec![every.to_entry()],
        ))
        .expect("written");
    let control = outputs_in_window(&harness, 2);
    harness.dispatch_until(|| shown_by(&part_of(&control, "peak1")) == "1200 nits");
    assert_eq!(shown_by(&part_of(&control, "sdreotf1")), "Gamma 2.2");
    // An edit gives DP-2 a rule of its own, which keeps what DP-2 had from the rule for every output; that one stays.
    harness.type_into(&field_of(&part_of(&control, "sdrwhite1")), "300");
    let own = harness.wait_for_rule("DP-2", |rule| rule.sdr_max_luminance == Some(300));
    assert_eq!(own.max_luminance, Some(1200));
    assert_eq!(own.sdr_eotf.as_deref(), Some("gamma22"));
    assert!(
        harness
            .context
            .compositor
            .monitor_rules()
            .get_untracked()
            .iter()
            .any(|rule| rule.output.is_empty() && rule.max_luminance == Some(1200))
    );
    harness.assert_nothing_sent();
}

#[test]
fn the_preset_dropdown_offers_the_hdr_presets_in_hdr_and_the_sdr_presets_otherwise() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-preset",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    let labels = |presets: &[(&str, &str)]| -> Vec<String> {
        presets
            .iter()
            .map(|(_, label)| (*label).to_owned())
            .collect()
    };
    // DP-2 is in HDR: the two HDR presets, `hdr` shown.
    assert_eq!(
        shown_by(&part_of(&control, "preset1")),
        "HDR, standard primaries"
    );
    harness.tap(&part_of(&control, "preset1"));
    assert_eq!(menu_labels(&harness), labels(&displays::rules::HDR_PRESETS));
    assert!(
        harness
            .context
            .overlay
            .activate("HDR, the display's own primaries")
    );
    harness.frame(50);
    let rule = harness.wait_for_rule("DP-2", |rule| rule.cm.as_deref() == Some("hdredid"));
    assert_eq!(rule.bitdepth, Some(10));
    // DP-1 is in sRGB: the SDR presets.
    assert_eq!(shown_by(&part_of(&control, "preset0")), "sRGB");
    harness.tap(&part_of(&control, "preset0"));
    assert_eq!(menu_labels(&harness), labels(&displays::rules::SDR_PRESETS));
    assert!(harness.context.overlay.activate("Display P3"));
    harness.frame(50);
    harness.wait_for_rule("DP-1", |rule| rule.cm.as_deref() == Some("dp3"));
    harness.assert_nothing_sent();
}

#[test]
fn the_sdr_transfer_function_and_the_edid_overrides_write_hyperwms_values() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-edid-overrides",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    // HyperWM's defaults: the `default` transfer function, both supports as the EDID says.
    assert_eq!(shown_by(&part_of(&control, "sdreotf0")), "Default (sRGB)");
    assert_eq!(shown_by(&part_of(&control, "hdrsupport0")), "From EDID");
    assert_eq!(shown_by(&part_of(&control, "widecolor0")), "From EDID");
    pick_entry(&harness, &control, "sdreotf0", "Same as all displays");
    harness.wait_for_rule("DP-1", |rule| rule.sdr_eotf.as_deref() == Some("auto"));
    pick_entry(&harness, &control, "sdreotf0", "Gamma 2.2, forced");
    harness.wait_for_rule("DP-1", |rule| {
        rule.sdr_eotf.as_deref() == Some("gamma22force")
    });
    pick_entry(&harness, &control, "widecolor0", "Force on");
    harness.wait_for_rule("DP-1", |rule| rule.supports_wide_color == Some(1));
    // DP-1 reports HDR: forced off, its HDR switch takes no input (HyperWM would not use HDR on it).
    assert!(part_of(&control, "hdr0").effective_enabled());
    pick_entry(&harness, &control, "hdrsupport0", "Force off");
    harness.wait_for_rule("DP-1", |rule| rule.supports_hdr == Some(-1));
    harness.frame(50);
    assert!(!part_of(&control, "hdr0").effective_enabled());
    // Its row says why (the row is the toggle's parent).
    let row = part_of(&control, "hdr0").parent().expect("the HDR row");
    assert_eq!(
        row.accessible().description.get_untracked(),
        displays::outputs::NO_HDR
    );
    pick_entry(&harness, &control, "hdrsupport0", "From EDID");
    harness.wait_for_rule("DP-1", |rule| rule.supports_hdr == Some(0));
    harness.frame(50);
    assert!(part_of(&control, "hdr0").effective_enabled());
    harness.assert_nothing_sent();
}

#[test]
fn the_use_switch_turns_an_output_off_after_the_question_and_never_the_last_one() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-use-row",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    harness.tap(&part_of(&control, "use1"));
    let candidate = harness.wait_for_preview("DP-2", |rule| rule.disabled == Some(true));
    assert_eq!(candidate.keyword_text(), "DP-2, disable");
    keep_the_change(&harness);
    harness.wait_for_rule("DP-2", |rule| rule.disabled == Some(true));
}

// ---- the input, accessibility and display-default rows ------------------------------------------------------------

use crate::frame::page_view::PageView;

/// HyperWM's `j/devices` reply with a mouse and a touchpad.
const DEVICES_WITH_TOUCHPAD: &str = r#"{"mice": [
    {"address": "0x1", "name": "acme-optical-mouse", "defaultSpeed": 0.0, "scrollFactor": 1.0},
    {"address": "0x2", "name": "acme-touchpad", "defaultSpeed": 0.0, "scrollFactor": 1.0}],
    "keyboards": [], "tablets": [], "touch": [], "switches": []}"#;

fn page_of(id: &str) -> PageSpec {
    super::pages()
        .into_iter()
        .find(|page| page.id == id)
        .unwrap_or_else(|| panic!("no page {id}"))
}

/// A switch row of a compositor option: activated, it stores the opposite of what it holds at the option's key, where
/// HyperWM reads it.
fn switch_writes(
    harness: &Harness,
    view: &PageView,
    option: &'static crate::compositor::CompositorOption,
) {
    let row = view
        .row(option.key)
        .unwrap_or_else(|| panic!("no row for {}", option.key));
    assert!(row.enabled(), "{} is operable", option.key);
    let before = stored(&harness.context, option.key)
        .as_bool()
        .unwrap_or_else(|| panic!("{} is a bool", option.key));
    row.control()
        .unwrap_or_else(|| panic!("{} has a control", option.key))
        .activate();
    let after = !before;
    assert_eq!(
        stored(&harness.context, option.key),
        Variant::Boolean(after),
        "{}",
        option.key
    );
    // The control follows what was written.
    assert_eq!(row.report()["text"], if after { "On" } else { "Off" });
}

#[test]
fn the_touchpad_switches_write_their_hyperwm_options_and_store_them() {
    let harness = Harness::new(
        "settings-devices-touchpad-rows",
        &[("j/devices", DEVICES_WITH_TOUCHPAD)],
    );
    let view = PageView::new(&harness.context, &page_of("input/mouse"));
    let tap = view
        .row(options::INPUT_TOUCHPAD_TAP_TO_CLICK.key)
        .expect("the tap row");
    harness.dispatch_until(|| tap.enabled());
    for option in [
        &options::INPUT_TOUCHPAD_DISABLE_WHILE_TYPING,
        &options::INPUT_TOUCHPAD_TAP_TO_CLICK,
        &options::INPUT_TOUCHPAD_TAP_AND_DRAG,
        &options::INPUT_TOUCHPAD_NATURAL_SCROLL,
        &options::INPUT_TOUCHPAD_MIDDLE_BUTTON_EMULATION,
    ] {
        switch_writes(&harness, &view, option);
    }
    harness.assert_nothing_sent();
}

#[test]
fn the_touchpad_scroll_speed_and_the_secondary_click_write_their_options() {
    let harness = Harness::new(
        "settings-devices-touchpad-values",
        &[("j/devices", DEVICES_WITH_TOUCHPAD)],
    );
    let view = PageView::new(&harness.context, &page_of("input/mouse"));
    let speed = view
        .row(options::INPUT_TOUCHPAD_SCROLL_FACTOR.key)
        .expect("the touchpad scroll speed row");
    harness.dispatch_until(|| speed.enabled());
    speed.value().unwrap().set(Variant::Double(3.0)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_TOUCHPAD_SCROLL_FACTOR.key),
        Variant::Double(3.0)
    );
    // The factor's range is 0 to 100 in HyperWM's schema.
    assert!(speed.value().unwrap().set(Variant::Double(101.0)).is_err());
    // Secondary click: two-finger click is `clickfinger_behavior = true`, a corner click is false.
    let secondary = view
        .row(options::INPUT_TOUCHPAD_CLICKFINGER_BEHAVIOR.key)
        .expect("the secondary click row");
    secondary
        .value()
        .unwrap()
        .set(Variant::Boolean(true))
        .unwrap();
    assert_eq!(
        stored(
            &harness.context,
            options::INPUT_TOUCHPAD_CLICKFINGER_BEHAVIOR.key
        ),
        Variant::Boolean(true)
    );
    assert_eq!(secondary.report()["text"], "Two-finger click");
    secondary
        .value()
        .unwrap()
        .set(Variant::Boolean(false))
        .unwrap();
    assert_eq!(
        stored(
            &harness.context,
            options::INPUT_TOUCHPAD_CLICKFINGER_BEHAVIOR.key
        ),
        Variant::Boolean(false)
    );
    assert_eq!(secondary.report()["text"], "Corner click");
}

#[test]
fn the_mouse_scroll_speed_writes_its_option_inside_the_schemas_range() {
    let harness = Harness::new("settings-devices-mouse-scroll", &[]);
    let view = PageView::new(&harness.context, &page_of("input/mouse"));
    let speed = view
        .row(options::INPUT_SCROLL_FACTOR.key)
        .expect("the mouse scroll speed row");
    speed.value().unwrap().set(Variant::Double(2.5)).unwrap();
    assert_eq!(
        stored(&harness.context, options::INPUT_SCROLL_FACTOR.key),
        Variant::Double(2.5)
    );
    assert!(
        speed.report()["text"]
            .as_str()
            .is_some_and(|text| text.contains("2.5")),
        "{}",
        speed.report()
    );
    assert!(speed.value().unwrap().set(Variant::Double(-1.0)).is_err());
}

#[test]
fn num_lock_pointer_centring_and_hiding_the_pointer_are_switches_of_their_options() {
    let harness = Harness::new("settings-devices-switch-rows", &[]);
    let keyboard_view = PageView::new(&harness.context, &page_of("input/keyboard"));
    switch_writes(&harness, &keyboard_view, &options::INPUT_NUMLOCK_BY_DEFAULT);
    let access = PageView::new(&harness.context, &page_of("accessibility"));
    switch_writes(&harness, &access, &options::CURSOR_ZOOM_RIGID);
    switch_writes(&harness, &access, &options::CURSOR_HIDE_ON_KEY_PRESS);
    harness.assert_nothing_sent();
}

#[test]
fn the_variable_refresh_default_writes_the_nick_of_hyperwms_enumeration() {
    let harness = Harness::new("settings-devices-vrr-default", &[]);
    let view = PageView::new(&harness.context, &page_of("displays/screens"));
    let row = view.row(options::MISC_VRR.key).expect("the default row");
    // HyperWM's enumeration of misc:vrr: off = 0, on = 1, fullscreen = 2, fullscreen_game = 3, written by name.
    row.value()
        .unwrap()
        .set(Variant::String("fullscreen".to_owned()))
        .unwrap();
    assert_eq!(
        stored(&harness.context, options::MISC_VRR.key),
        Variant::String("fullscreen".to_owned())
    );
    assert_eq!(row.report()["text"], "Fullscreen only");
    assert!(
        row.value()
            .unwrap()
            .set(Variant::String("always".to_owned()))
            .is_err(),
        "not one of the four"
    );
}

/// The labels of the open menu.
fn menu_labels(harness: &Harness) -> Vec<String> {
    harness
        .context
        .overlay
        .entries()
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

#[test]
fn the_orientation_dropdown_lists_the_four_rotations_and_the_mirrored_ones_are_under_more() {
    let reply = cards_reply();
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-orientation",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    assert_eq!(shown_by(&part_of(&control, "orientation0")), "Landscape");
    harness.tap(&part_of(&control, "orientation0"));
    assert_eq!(
        menu_labels(&harness),
        [
            "Landscape",
            "Portrait right",
            "Portrait left",
            "Landscape flipped",
            "More…"
        ]
    );
    // More… opens the second menu with the four mirrored transforms.
    assert!(harness.context.overlay.activate("More…"));
    harness.frame(50);
    assert_eq!(
        menu_labels(&harness),
        [
            "Mirrored",
            "Mirrored, portrait right",
            "Mirrored, portrait left",
            "Mirrored, landscape flipped"
        ]
    );
    assert!(harness.context.overlay.activate("Mirrored, portrait right"));
    // wl_output's transform 5 is flipped and rotated by 90 degrees.
    harness.wait_for_preview("DP-1", |rule| rule.transform == Some(5));
    keep_the_change(&harness);
    harness.wait_for_rule("DP-1", |rule| rule.transform == Some(5));
}

#[test]
fn an_output_that_is_mirrored_shows_its_transform_and_a_rotation_replaces_it() {
    let reply = cards_reply().replacen("\"transform\": 0", "\"transform\": 6", 1);
    let Some(harness) = Harness::with_window_dconf(
        "settings-devices-orientation-mirrored",
        &[("j/monitors all", &reply)],
        900.0,
        3200.0,
    ) else {
        return;
    };
    let control = outputs_in_window(&harness, 2);
    assert_eq!(
        shown_by(&part_of(&control, "orientation0")),
        "Mirrored, landscape flipped"
    );
    harness.tap(&part_of(&control, "orientation0"));
    assert_eq!(
        menu_labels(&harness),
        [
            "Landscape",
            "Portrait right",
            "Portrait left",
            "Landscape flipped",
            "Mirrored, landscape flipped",
            "More…"
        ]
    );
    assert!(harness.context.overlay.activate("Landscape"));
    harness.wait_for_preview("DP-1", |rule| rule.transform == Some(0));
}
