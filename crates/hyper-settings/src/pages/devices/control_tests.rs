// hyper-shell, no QML counterpart: tests that operate the controls of the device pages as a person does (docs/SETTINGS.md
// section 13.1, code K): a tap on the stepper of the Screen size row and on the Interface size slider, the inverted
// switch of Always show scroll bars, the Double-click delay slider, and the preset and Custom entries of the power
// duration dropdowns. Each reads the store's value after the operation and writes the key from outside, as another
// program would, to see the control follow. Expected values come from GNOME's schemas (a default of `true` for
// `overlay-scrolling`, an `i` key `double-click`), the shell's schema (a `d` key `display-size` from 0.5 to 2.0, the
// idle keys in seconds) and the controls' own ranges, never from running the page.
//
// Owner: settings-devices.

use std::collections::BTreeMap;

use hypertk::dconf::Variant;
use hypertk::gvariant::ToVariant;

use super::displays::screen_size::{self, diagonal_of, dict_of};
use super::testkit::{Harness, monitors_reply};
use super::{accessibility, displays, pages, power};
use crate::data::KeyRef;
use crate::frame::overlay::OverlayKind;
use crate::page::PageSpec;

fn page_of(id: &str) -> PageSpec {
    pages()
        .into_iter()
        .find(|page| page.id == id)
        .unwrap_or_else(|| panic!("no page {id}"))
}

fn stored(harness: &Harness, path: &str) -> Variant {
    harness
        .context
        .store
        .value(&KeyRef::owned(path.to_owned()))
        .unwrap_or_else(|| panic!("{path} is not in the store"))
        .get()
}

/// Writes a key as another program would.
fn write(harness: &Harness, path: &str, value: Variant) {
    harness
        .context
        .store
        .value(&KeyRef::owned(path.to_owned()))
        .unwrap_or_else(|| panic!("{path} is not in the store"))
        .set(value)
        .unwrap_or_else(|error| panic!("{path}: {error}"));
    if harness.window.is_some() {
        harness.frame(50);
    }
}

fn near(value: &Variant, expected: f64) -> bool {
    value
        .as_f64()
        .is_some_and(|value| (value - expected).abs() < 1e-9)
}

#[test]
fn the_screen_size_steppers_write_the_diagonal_of_their_own_output_and_follow_the_store() {
    let reply = monitors_reply(&[("DP-1", 2560, 1440, 0, 0), ("DP-2", 1920, 1080, 2560, 0)]);
    let harness = Harness::with_window(
        "settings-devices-screen-size-stepper",
        &[("j/monitors all", &reply)],
        900.0,
        1600.0,
    );
    let view = harness.mount(&page_of("displays/screens"));
    let row = view.row("displays/screen-size").expect("the row");
    harness.dispatch_until(|| {
        harness.frame(16);
        row.control().is_some_and(|control| {
            control
                .parts()
                .iter()
                .any(|(name, _)| *name == "increment1")
        })
    });
    assert_eq!(row.report()["text"], "None set");

    // A tap on the first output's "increase" adds the stepper's step, 0.1 inch, to its diagonal; the other output is
    // untouched.
    harness.tap_part(&view, "displays/screen-size", "increment0");
    let dict = dict_of(&stored(&harness, screen_size::KEY));
    assert!((diagonal_of(&dict, "DP-1") - 0.1).abs() < 1e-9, "{dict:?}");
    assert_eq!(diagonal_of(&dict, "DP-2"), 0.0);
    harness.tap_part(&view, "displays/screen-size", "increment0");
    let dict = dict_of(&stored(&harness, screen_size::KEY));
    assert!((diagonal_of(&dict, "DP-1") - 0.2).abs() < 1e-9, "{dict:?}");
    assert_eq!(row.report()["text"], "DP-1 0.2");

    // Another program stores a diagonal for DP-2 and none for DP-1: the row shows it, and the stepper of DP-2 goes on
    // from it.
    let outside: BTreeMap<String, BTreeMap<String, Variant>> = BTreeMap::from([(
        "DP-2".to_owned(),
        BTreeMap::from([(screen_size::DIAGONAL.to_owned(), Variant::Double(24.5))]),
    )]);
    write(&harness, screen_size::KEY, outside.to_variant());
    assert_eq!(row.report()["text"], "DP-2 24.5");
    harness.tap_part(&view, "displays/screen-size", "increment1");
    let dict = dict_of(&stored(&harness, screen_size::KEY));
    assert!(
        (diagonal_of(&dict, "DP-2") - 24.6).abs() < 1e-9,
        "the stepper continues from the stored 24.5: {dict:?}"
    );
    assert_eq!(diagonal_of(&dict, "DP-1"), 0.0);
}

#[test]
fn the_interface_size_slider_writes_a_factor_inside_its_range_and_follows_the_store() {
    let harness =
        Harness::with_window("settings-devices-interface-size-slider", &[], 900.0, 1600.0);
    let view = harness.mount(&page_of("displays/screens"));
    let row = view.row(displays::DISPLAY_SIZE).expect("the row");
    assert!(near(&stored(&harness, displays::DISPLAY_SIZE), 1.0));
    // A tap in the middle of the track of 0.5 to 2.0 is 1.25.
    harness.tap_part(&view, displays::DISPLAY_SIZE, "track");
    assert!(
        near(&stored(&harness, displays::DISPLAY_SIZE), 1.25),
        "{:?}",
        stored(&harness, displays::DISPLAY_SIZE)
    );
    assert!(
        row.report()["text"]
            .as_str()
            .is_some_and(|text| text.contains("1.25")),
        "{}",
        row.report()
    );
    // Another program sets 1.5: the slider shows it; 2.5 is outside the schema's range and refused.
    write(&harness, displays::DISPLAY_SIZE, Variant::Double(1.5));
    assert!(
        row.report()["text"]
            .as_str()
            .is_some_and(|text| text.contains("1.5") && !text.contains("1.25")),
        "{}",
        row.report()
    );
    // A tap at the right end of the track is the largest factor, 2.0; one at the left end the smallest, 0.5.
    let track = view
        .row(displays::DISPLAY_SIZE)
        .unwrap()
        .control()
        .unwrap()
        .parts()
        .into_iter()
        .find(|(name, _)| *name == "track")
        .expect("the track")
        .1;
    let rect = track.window_bounds();
    harness.tap_at(hypertk::core::geom::Point::new(
        rect.x + rect.width - 1.0,
        rect.y + rect.height / 2.0,
    ));
    assert!(
        near(&stored(&harness, displays::DISPLAY_SIZE), 2.0),
        "{:?} after a tap at the right end of {rect:?}",
        stored(&harness, displays::DISPLAY_SIZE)
    );
    harness.tap_at(hypertk::core::geom::Point::new(
        rect.x + 1.0,
        rect.y + rect.height / 2.0,
    ));
    assert!(
        near(&stored(&harness, displays::DISPLAY_SIZE), 0.5),
        "{:?}",
        stored(&harness, displays::DISPLAY_SIZE)
    );
}

#[test]
fn always_show_scroll_bars_is_the_inverse_of_gnomes_overlay_scrolling() {
    let harness = Harness::new("settings-devices-scroll-bars", &[]);
    let view = crate::frame::page_view::PageView::new(&harness.context, &page_of("accessibility"));
    let row = view
        .row(accessibility::keys::OVERLAY_SCROLLING)
        .expect("the row");
    // GNOME's default is overlay scrolling (scroll bars that hide): "always show" is off.
    assert_eq!(
        stored(&harness, accessibility::keys::OVERLAY_SCROLLING),
        Variant::Boolean(true)
    );
    assert_eq!(row.report()["text"], "Off");
    // Switching it on writes false, which is what keeps the scroll bars visible.
    row.control().expect("a control").activate();
    assert_eq!(
        stored(&harness, accessibility::keys::OVERLAY_SCROLLING),
        Variant::Boolean(false)
    );
    assert_eq!(row.report()["text"], "On");
    // Another program turns overlay scrolling on again: the switch is off.
    write(
        &harness,
        accessibility::keys::OVERLAY_SCROLLING,
        Variant::Boolean(true),
    );
    assert_eq!(row.report()["text"], "Off");
    row.control().expect("a control").activate();
    assert_eq!(
        stored(&harness, accessibility::keys::OVERLAY_SCROLLING),
        Variant::Boolean(false)
    );
}

#[test]
fn the_double_click_delay_slider_writes_milliseconds_of_an_integer_key_and_follows_the_store() {
    let harness = Harness::with_window("settings-devices-double-click", &[], 900.0, 1600.0);
    let view = harness.mount(&page_of("accessibility"));
    let row = view
        .row(accessibility::keys::DOUBLE_CLICK)
        .expect("the row");
    // GNOME's default is 400 ms.
    assert_eq!(
        stored(&harness, accessibility::keys::DOUBLE_CLICK),
        Variant::Int32(400)
    );
    // A tap in the middle of the track of 100 to 1000 ms is 550 ms, of the key's own type (`i`).
    harness.tap_part(&view, accessibility::keys::DOUBLE_CLICK, "track");
    assert_eq!(
        stored(&harness, accessibility::keys::DOUBLE_CLICK),
        Variant::Int32(550)
    );
    assert_eq!(row.report()["text"], "550 ms");
    write(
        &harness,
        accessibility::keys::DOUBLE_CLICK,
        Variant::Int32(300),
    );
    assert_eq!(row.report()["text"], "300 ms");
}

/// Opens the dropdown of a power row with a tap on its control, the menu's labels.
fn open_duration_menu(
    harness: &Harness,
    view: &crate::frame::page_view::PageView,
    row: &str,
) -> Vec<String> {
    harness.tap_part(view, row, "dropdown");
    assert_eq!(
        harness.context.overlay.kind(),
        OverlayKind::Menu,
        "{row} opens its menu"
    );
    harness
        .context
        .overlay
        .entries()
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

#[test]
fn the_how_to_sleep_dropdowns_write_loginds_methods_on_ac_and_on_battery() {
    let harness = Harness::with_window("settings-devices-sleep-how", &[], 900.0, 1600.0);
    let view = harness.mount(&page_of("power"));
    for (row, pick, nick) in [
        (power::keys::SUSPEND_ACTION_AC, "Hibernate", "hibernate"),
        (
            power::keys::SUSPEND_ACTION_BATTERY,
            "Hybrid sleep",
            "hybrid-sleep",
        ),
    ] {
        let labels = open_duration_menu(&harness, &view, row);
        assert_eq!(
            labels,
            [
                "Suspend",
                "Hibernate",
                "Suspend, then hibernate",
                "Hybrid sleep"
            ],
            "{row}"
        );
        assert!(harness.context.overlay.activate(pick), "{row}: {pick}");
        harness.frame(50);
        assert_eq!(
            stored(&harness, row),
            Variant::String(nick.to_owned()),
            "{row}"
        );
        assert_eq!(view.row(row).unwrap().report()["text"], pick, "{row}");
        // Written from outside, as another program would: the row follows.
        harness
            .context
            .store
            .value(&KeyRef::owned(row.to_owned()))
            .unwrap()
            .set(Variant::String("suspend".to_owned()))
            .unwrap();
        assert_eq!(view.row(row).unwrap().report()["text"], "Suspend", "{row}");
    }
}

#[test]
fn the_power_duration_dropdowns_set_a_preset_or_ask_for_custom_minutes() {
    let harness = Harness::with_window("settings-devices-durations", &[], 900.0, 1600.0);
    let view = harness.mount(&page_of("power"));
    let blank = "power/blank-ac";
    let suspend = "power/suspend-battery";

    // The screen delays: Never, 1, 2, 3, 4, 5, 8, 10, 12 and 15 minutes, the shell's 10 minutes selected, then Custom.
    let labels = open_duration_menu(&harness, &view, blank);
    assert_eq!(
        labels,
        [
            "Never",
            "1 minute",
            "2 minutes",
            "3 minutes",
            "4 minutes",
            "5 minutes",
            "8 minutes",
            "10 minutes",
            "12 minutes",
            "15 minutes",
            "Custom…"
        ]
    );
    assert!(harness.context.overlay.activate("3 minutes"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::DISPLAYS_OFF_AC),
        Variant::Uint32(180)
    );
    assert_eq!(view.row(blank).unwrap().report()["text"], "3 minutes");
    // Never writes zero.
    open_duration_menu(&harness, &view, blank);
    assert!(harness.context.overlay.activate("Never"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::DISPLAYS_OFF_AC),
        Variant::Uint32(0)
    );

    // The suspend delays are a list of their own, in minutes and hours.
    let labels = open_duration_menu(&harness, &view, suspend);
    assert_eq!(
        labels,
        [
            "Never",
            "15 minutes",
            "20 minutes",
            "25 minutes",
            "30 minutes",
            "45 minutes",
            "1 hour",
            "1.5 hours",
            "2 hours",
            "Custom…"
        ]
    );
    assert!(harness.context.overlay.activate("1.5 hours"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::SUSPEND_BATTERY),
        Variant::Uint32(5400)
    );

    // Custom… asks for minutes in a prompt: 7 minutes is 420 seconds.
    open_duration_menu(&harness, &view, blank);
    assert!(harness.context.overlay.activate("Custom…"));
    harness.frame(50);
    assert_eq!(harness.context.overlay.kind(), OverlayKind::Dialog);
    harness
        .context
        .overlay
        .inputs()
        .remove(0)
        .text
        .set("7".to_owned());
    assert!(harness.context.overlay.activate("Set"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::DISPLAYS_OFF_AC),
        Variant::Uint32(420)
    );
    // The new delay is listed in its place and is the one shown.
    assert_eq!(view.row(blank).unwrap().report()["text"], "7 minutes");
    let labels = open_duration_menu(&harness, &view, blank);
    assert_eq!(labels[6], "7 minutes", "{labels:?}");
    harness.context.overlay.close();
    harness.frame(50);

    // Minutes that are no delay are refused aloud and change nothing.
    open_duration_menu(&harness, &view, blank);
    assert!(harness.context.overlay.activate("Custom…"));
    harness.frame(50);
    harness
        .context
        .overlay
        .inputs()
        .remove(0)
        .text
        .set("5000".to_owned());
    assert!(harness.context.overlay.activate("Set"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::DISPLAYS_OFF_AC),
        Variant::Uint32(420)
    );
    assert_eq!(
        harness.context.overlay.snackbar_text().as_deref(),
        Some("Enter a whole number of minutes from 0 to 1440.")
    );
}

#[test]
fn the_power_duration_dropdowns_do_not_open_while_the_idle_policy_is_off() {
    let harness = Harness::with_window("settings-devices-durations-off", &[], 900.0, 1600.0);
    let view = harness.mount(&page_of("power"));
    write(&harness, power::keys::IDLE_ENABLED, Variant::Boolean(false));
    harness.tap_part(&view, "power/blank-ac", "dropdown");
    assert_eq!(harness.context.overlay.kind(), OverlayKind::None);
    write(&harness, power::keys::IDLE_ENABLED, Variant::Boolean(true));
    harness.tap_part(&view, "power/blank-ac", "dropdown");
    assert_eq!(harness.context.overlay.kind(), OverlayKind::Menu);
}

/// A tap on the dropdown button of a row whose control has no named part (the menu-style choice's root item).
fn tap_dropdown(harness: &Harness, view: &crate::frame::page_view::PageView, row: &str) {
    harness.frame(100);
    view.reveal(row, false);
    harness.frame(100);
    let item = view
        .row(row)
        .unwrap_or_else(|| panic!("no row {row}"))
        .control()
        .unwrap_or_else(|| panic!("{row} has no control"))
        .item()
        .clone();
    hypertk::settle();
    harness.tap(&item);
}

#[test]
fn the_how_to_sleep_dropdowns_pick_loginds_method_for_ac_and_for_battery_separately() {
    let harness = Harness::with_window("settings-devices-sleep-methods", &[], 900.0, 1600.0);
    let view = harness.mount(&page_of("power"));
    let labels = [
        "Suspend",
        "Hibernate",
        "Suspend, then hibernate",
        "Hybrid sleep",
    ];
    // The shell's schema lists the four methods in logind's order and defaults both rows to suspend.
    for key in [
        power::keys::SUSPEND_ACTION_AC,
        power::keys::SUSPEND_ACTION_BATTERY,
    ] {
        assert_eq!(stored(&harness, key), Variant::String("suspend".to_owned()));
        assert_eq!(view.row(key).unwrap().report()["text"], "Suspend");
    }

    // A tap on the AC row's dropdown lists the four methods; picking one writes its nick to the AC key only.
    tap_dropdown(&harness, &view, power::keys::SUSPEND_ACTION_AC);
    assert_eq!(harness.context.overlay.kind(), OverlayKind::Menu);
    let entries: Vec<String> = harness
        .context
        .overlay
        .entries()
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert_eq!(entries, labels);
    assert!(harness.context.overlay.activate("Hibernate"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::SUSPEND_ACTION_AC),
        Variant::String("hibernate".to_owned())
    );
    assert_eq!(
        stored(&harness, power::keys::SUSPEND_ACTION_BATTERY),
        Variant::String("suspend".to_owned()),
        "the battery's method is its own"
    );
    assert_eq!(
        view.row(power::keys::SUSPEND_ACTION_AC).unwrap().report()["text"],
        "Hibernate"
    );

    // The battery row's dropdown writes the battery key only.
    tap_dropdown(&harness, &view, power::keys::SUSPEND_ACTION_BATTERY);
    assert_eq!(harness.context.overlay.kind(), OverlayKind::Menu);
    assert!(harness.context.overlay.activate("Suspend, then hibernate"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::SUSPEND_ACTION_BATTERY),
        Variant::String("suspend-then-hibernate".to_owned())
    );
    assert_eq!(
        stored(&harness, power::keys::SUSPEND_ACTION_AC),
        Variant::String("hibernate".to_owned())
    );
    assert_eq!(
        view.row(power::keys::SUSPEND_ACTION_BATTERY)
            .unwrap()
            .report()["text"],
        "Suspend, then hibernate"
    );
    tap_dropdown(&harness, &view, power::keys::SUSPEND_ACTION_BATTERY);
    assert!(harness.context.overlay.activate("Hybrid sleep"));
    harness.frame(50);
    assert_eq!(
        stored(&harness, power::keys::SUSPEND_ACTION_BATTERY),
        Variant::String("hybrid-sleep".to_owned())
    );

    // Another program writes the AC key: the row follows.
    write(
        &harness,
        power::keys::SUSPEND_ACTION_AC,
        Variant::String("hybrid-sleep".to_owned()),
    );
    assert_eq!(
        view.row(power::keys::SUSPEND_ACTION_AC).unwrap().report()["text"],
        "Hybrid sleep"
    );
}

#[test]
fn the_how_to_sleep_dropdowns_do_not_open_while_the_idle_policy_is_off() {
    let harness = Harness::with_window("settings-devices-sleep-methods-off", &[], 900.0, 1600.0);
    let view = harness.mount(&page_of("power"));
    write(&harness, power::keys::IDLE_ENABLED, Variant::Boolean(false));
    for key in [
        power::keys::SUSPEND_ACTION_AC,
        power::keys::SUSPEND_ACTION_BATTERY,
    ] {
        tap_dropdown(&harness, &view, key);
        assert_eq!(harness.context.overlay.kind(), OverlayKind::None, "{key}");
    }
    write(&harness, power::keys::IDLE_ENABLED, Variant::Boolean(true));
    tap_dropdown(&harness, &view, power::keys::SUSPEND_ACTION_BATTERY);
    assert_eq!(harness.context.overlay.kind(), OverlayKind::Menu);
}
