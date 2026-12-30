// hyper-shell, no QML counterpart: tests of the device pages built on the core's page view (docs/SETTINGS.md section
// 13.1, codes K, M, RO and R): every page builds with every row, the key rows write and follow the store, the mirrors
// reach the compositor option's key, and what cannot work here is read-only with its reason. Headless (no compositor)
// except where a fake HyperWM is named.
//
// Owner: settings-devices.

use std::rc::Rc;

use hypertk::dconf::Variant;

use super::testkit::Harness;
use super::{
    accessibility, displays, keyboard, night_light, options, pages, pointer, power, shortcuts,
};
use crate::data::KeyRef;
use crate::frame::page_view::PageView;
use crate::page::{PageContext, PageSpec};

fn page_of(id: &str) -> PageSpec {
    pages()
        .into_iter()
        .find(|page| page.id == id)
        .unwrap_or_else(|| panic!("no page {id}"))
}

fn key(path: &'static str, context: &Rc<PageContext>) -> crate::data::KeyValue {
    context
        .store
        .value(&KeyRef::new(path))
        .unwrap_or_else(|| panic!("{path} is not in the store"))
}

#[test]
fn every_page_builds_headless_and_every_row_reports() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    for spec in pages() {
        let view = PageView::new(&context, &spec);
        assert!(view.available(), "{} is available", spec.id);
        let rows = view.rows();
        assert!(!rows.is_empty(), "{} has rows", spec.id);
        let mut ids: Vec<String> = Vec::new();
        for row in &rows {
            let report = row.report();
            let id = report["id"].as_str().expect("an id").to_owned();
            assert!(report["title"].is_string(), "{id}");
            ids.push(id);
        }
        let count = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), count, "{}: duplicate row ids", spec.id);
    }
}

#[test]
fn the_night_light_rows_write_and_follow_the_shells_keys() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    let view = PageView::new(&context, &page_of("displays/night-light"));
    let enabled = view.row(night_light::keys::ENABLED).expect("the toggle");
    let temperature = view
        .row(night_light::keys::TEMPERATURE)
        .expect("the slider");
    let from = view.row(night_light::keys::START).expect("the From row");
    // Off: the colour rows are locked; the times show only for the custom schedule.
    assert!(!temperature.enabled());
    assert!(!from.shown().get());
    enabled.control().expect("a control").activate();
    assert_eq!(
        key(night_light::keys::ENABLED, &context).get(),
        Variant::Boolean(true)
    );
    assert_eq!(enabled.report()["text"], "On");
    assert!(temperature.enabled());
    // An external change shows in the control.
    key(night_light::keys::ENABLED, &context)
        .set(Variant::Boolean(false))
        .unwrap();
    assert_eq!(enabled.report()["text"], "Off");
    // The slider writes the shell's unsigned value inside 1000 to 6000 kelvin.
    key(night_light::keys::ENABLED, &context)
        .set(Variant::Boolean(true))
        .unwrap();
    temperature
        .value()
        .expect("a bound value")
        .set(Variant::Uint32(3500))
        .unwrap();
    assert_eq!(
        key(night_light::keys::TEMPERATURE, &context).get(),
        Variant::Uint32(3500)
    );
    assert!(
        temperature.report()["text"]
            .as_str()
            .is_some_and(|text| text.contains("3500"))
    );
    assert!(
        temperature
            .value()
            .unwrap()
            .set(Variant::Uint32(7000))
            .is_err(),
        "above the schema's 6000"
    );
    // The custom schedule shows the times.
    key(night_light::keys::SCHEDULE, &context)
        .set(Variant::String("custom".to_owned()))
        .unwrap();
    assert!(from.shown().get());
}

#[test]
fn the_screen_keyboard_row_is_read_only_with_its_reason() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    let view = PageView::new(&context, &page_of("accessibility"));
    let row = view
        .row(accessibility::keys::SCREEN_KEYBOARD)
        .expect("the row");
    let report = row.report();
    assert_eq!(report["read_only"], true, "{report}");
    assert!(
        report["reason"]
            .as_str()
            .is_some_and(|text| text.contains("tablet mode"))
    );
    assert!(!row.enabled());
    // The two aids the compositor lacks are notes.
    let notes: Vec<String> = view
        .rows()
        .iter()
        .filter(|row| row.report()["control"] == "note")
        .map(|row| row.id.clone())
        .collect();
    assert!(
        notes.iter().any(|id| id == "accessibility/sticky-keys"),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|id| id == "accessibility/mouse-keys"),
        "{notes:?}"
    );
    // GNOME's magnifier extras the compositor's zoom lacks are named in the Zoom section's note.
    assert!(
        notes.iter().any(|id| id == "accessibility/zoom-limits"),
        "{notes:?}"
    );
    let zoom = view.row("accessibility/zoom-limits").unwrap();
    assert_eq!(zoom.report()["title"], accessibility::NO_MAGNIFIER_EXTRAS);
    for named in ["lens", "tracking", "cross hairs", "inverted lightness"] {
        assert!(
            accessibility::NO_MAGNIFIER_EXTRAS.contains(named),
            "{named}"
        );
    }
}

#[test]
fn gnomes_accessibility_keys_write_and_follow() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    let view = PageView::new(&context, &page_of("accessibility"));
    for (path, id) in [
        (accessibility::keys::HIGH_CONTRAST, "high contrast"),
        (accessibility::keys::CURSOR_BLINK, "cursor blinking"),
    ] {
        let row = view.row(path).unwrap_or_else(|| panic!("{id}"));
        let before = key(path, &context).get();
        row.control().expect("a control").activate();
        assert_ne!(key(path, &context).get(), before, "{id} toggles");
    }
    // The blink speed is locked while the cursor does not blink (it was on: now off).
    let speed = view
        .row(accessibility::keys::CURSOR_BLINK_TIME)
        .expect("the speed row");
    assert!(!speed.enabled());
    key(accessibility::keys::CURSOR_BLINK, &context)
        .set(Variant::Boolean(true))
        .unwrap();
    assert!(speed.enabled());
    // The screen effects are the shell's own keys: Invert colours toggles, and the extra dim's intensity waits for
    // extra dim.
    let invert = view
        .row(accessibility::INVERT_COLORS_KEY)
        .expect("the invert row");
    let before = key(accessibility::INVERT_COLORS_KEY, &context).get();
    invert.control().expect("a control").activate();
    assert_ne!(
        key(accessibility::INVERT_COLORS_KEY, &context).get(),
        before
    );
    let intensity = view
        .row(accessibility::EXTRA_DIM_INTENSITY_KEY)
        .expect("the intensity row");
    assert!(!intensity.enabled());
    key(accessibility::EXTRA_DIM_KEY, &context)
        .set(Variant::Boolean(true))
        .unwrap();
    assert!(intensity.enabled());
}

#[test]
fn reduce_animation_inverts_the_toggle_and_mirrors_into_the_compositor() {
    let harness = Harness::new("settings-devices-animation", &[]);
    let view = PageView::new(&harness.context, &page_of("accessibility"));
    let row = view
        .row(accessibility::keys::ENABLE_ANIMATIONS)
        .expect("the row");
    // Animations are on: the inverted toggle is off.
    assert_eq!(row.report()["text"], "Off");
    row.control().expect("a control").activate();
    assert_eq!(
        key(accessibility::keys::ENABLE_ANIMATIONS, &harness.context).get(),
        Variant::Boolean(false)
    );
    assert_eq!(row.report()["text"], "On");
    // The mirror: the compositor's own switch, stored at HyperWM's key (HyperWM reads it from dconf).
    assert_eq!(
        key(options::ANIMATIONS_ENABLED.key, &harness.context).get(),
        Variant::Boolean(false)
    );
    row.control().unwrap().activate();
    assert_eq!(
        key(options::ANIMATIONS_ENABLED.key, &harness.context).get(),
        Variant::Boolean(true)
    );
    harness.assert_nothing_sent();
}

#[test]
fn the_touchpad_rows_are_read_only_without_a_touchpad_and_say_why() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    let view = PageView::new(&context, &page_of("input/mouse"));
    let tap = view
        .row(options::INPUT_TOUCHPAD_TAP_TO_CLICK.key)
        .expect("the tap row");
    let report = tap.report();
    assert_eq!(report["read_only"], true, "{report}");
    assert_eq!(report["reason"], pointer::NO_TOUCHPAD);
    assert!(!tap.enabled());
    // The mouse rows are not.
    let primary = view
        .row(options::INPUT_LEFT_HANDED.key)
        .expect("the primary button row");
    assert_eq!(primary.report()["read_only"], false);
}

#[test]
fn the_mouse_rows_write_the_compositor_options_and_follow_them() {
    let harness = Harness::new("settings-devices-mouse", &[]);
    let view = PageView::new(&harness.context, &page_of("input/mouse"));
    let speed = view
        .row(options::INPUT_SENSITIVITY.key)
        .expect("the speed row");
    speed.value().unwrap().set(Variant::Double(0.5)).unwrap();
    assert_eq!(
        key(options::INPUT_SENSITIVITY.key, &harness.context).get(),
        Variant::Double(0.5)
    );
    assert!(
        speed.report()["text"]
            .as_str()
            .is_some_and(|text| text.contains("0.5"))
    );
    // Outside the schema's -1 to 1.
    assert!(speed.value().unwrap().set(Variant::Double(1.5)).is_err());
    // The primary button: a choice of the option's two values.
    let primary = view
        .row(options::INPUT_LEFT_HANDED.key)
        .expect("the primary button row");
    primary
        .value()
        .unwrap()
        .set(Variant::Boolean(true))
        .unwrap();
    assert_eq!(
        key(options::INPUT_LEFT_HANDED.key, &harness.context).get(),
        Variant::Boolean(true)
    );
    assert_eq!(primary.report()["text"], "Right");
    // Natural scrolling writes its own option.
    let natural = view
        .row(options::INPUT_NATURAL_SCROLL.key)
        .expect("the natural scrolling row");
    natural.control().unwrap().activate();
    assert_eq!(
        key(options::INPUT_NATURAL_SCROLL.key, &harness.context).get(),
        Variant::Boolean(true)
    );
    // The drag lock is a choice of 0, 1 and 2.
    let lock = view
        .row(options::INPUT_TOUCHPAD_DRAG_LOCK.key)
        .expect("the drag lock row");
    lock.value().unwrap().set(Variant::Int64(2)).unwrap();
    assert_eq!(
        key(options::INPUT_TOUCHPAD_DRAG_LOCK.key, &harness.context).get(),
        Variant::Int64(2)
    );
    assert_eq!(lock.report()["text"], "Sticky");
    harness.assert_nothing_sent();
}

#[test]
fn the_keyboard_page_places_its_rows_and_the_repeat_toggle_follows_the_option() {
    let harness = Harness::new("settings-devices-keyboard", &[]);
    let view = PageView::new(&harness.context, &page_of("input/keyboard"));
    for id in [
        "input/keyboard/sources",
        "input/keyboard/switch",
        "input/keyboard/compose",
        "input/keyboard/repeat",
        "input/keyboard/repeat-delay",
        "input/keyboard/repeat-speed",
        options::INPUT_NUMLOCK_BY_DEFAULT.key,
    ] {
        assert!(view.row(id).is_some(), "{id}");
    }
    let repeat = view.row("input/keyboard/repeat").unwrap();
    assert_eq!(repeat.report()["text"], "On");
    repeat.control().unwrap().activate();
    assert_eq!(
        key(options::INPUT_REPEAT_RATE.key, &harness.context).get(),
        Variant::Int64(0)
    );
    assert_eq!(repeat.report()["text"], "Off");
    assert!(!view.row("input/keyboard/repeat-speed").unwrap().enabled());
    // The sources row shows the layouts of the option as text.
    let sources = view.row("input/keyboard/sources").unwrap();
    assert_eq!(sources.report()["text"], "us");
    let (layout, variant) = keyboard::source_values(&harness.context);
    keyboard::write_sources(
        &layout,
        &variant,
        &[
            ("us".to_owned(), String::new()),
            ("pl".to_owned(), String::new()),
        ],
    )
    .unwrap();
    assert!(
        sources.report()["text"]
            .as_str()
            .is_some_and(|text| text.contains("us") && text.contains("pl"))
    );
}

#[test]
fn the_duration_rows_follow_the_idle_keys_and_say_never_for_zero() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    let view = PageView::new(&context, &page_of("power"));
    let blank = view.row("power/blank-ac").expect("the blank screen row");
    let key_value = key(power::keys::DISPLAYS_OFF_AC, &context);
    key_value.set(Variant::Uint32(300)).unwrap();
    assert_eq!(blank.report()["text"], "5 minutes");
    key_value.set(Variant::Uint32(0)).unwrap();
    assert_eq!(blank.report()["text"], "Never");
    // A delay that is no preset is listed as it is.
    key_value.set(Variant::Uint32(420)).unwrap();
    assert_eq!(blank.report()["text"], "7 minutes");
    let suspend = view.row("power/suspend-battery").expect("the suspend row");
    key(power::keys::SUSPEND_BATTERY, &context)
        .set(Variant::Uint32(5400))
        .unwrap();
    assert_eq!(suspend.report()["text"], "1.5 hours");
    // The rows are locked while the idle policy is off.
    key(power::keys::IDLE_ENABLED, &context)
        .set(Variant::Boolean(false))
        .unwrap();
    assert!(!blank.enabled());
    assert!(!suspend.enabled());
    // How to sleep is an enumeration of logind's methods.
    let how = view
        .row(power::keys::SUSPEND_ACTION_AC)
        .expect("the sleep action row");
    how.value()
        .unwrap()
        .set(Variant::String("hibernate".to_owned()))
        .unwrap();
    assert_eq!(how.report()["text"], "Hibernate");
    assert!(
        how.value()
            .unwrap()
            .set(Variant::String("reboot".to_owned()))
            .is_err()
    );
}

#[test]
fn the_power_page_without_its_services_says_so_and_the_power_button_is_read_only() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    let view = PageView::new(&context, &page_of("power"));
    assert_eq!(
        view.row("power/battery/charge").unwrap().report()["text"],
        "No battery"
    );
    assert_eq!(
        view.row("power/battery/time").unwrap().report()["text"],
        "—"
    );
    let mode = view.row("power/mode").expect("the power mode row");
    assert!(!mode.enabled(), "locked without the daemon");
    let button = view
        .row("power/power-button")
        .expect("the power button row");
    let report = button.report();
    assert_eq!(report["read_only"], true);
    assert_eq!(report["reason"], power::POWER_BUTTON_REASON);
    assert_eq!(
        report["text"], "Power off",
        "elogind's default without a configuration"
    );
}

#[test]
fn the_displays_page_builds_its_cards_from_the_compositors_outputs() {
    let reply = super::testkit::monitors_reply(&[
        ("DP-1", 2560, 1440, 0, 0),
        ("DP-2", 1920, 1080, 2560, 0),
    ]);
    let harness = Harness::new("settings-devices-cards", &[("j/monitors all", &reply)]);
    let view = PageView::new(&harness.context, &page_of("displays/screens"));
    let outputs = view.row("displays/outputs").expect("the outputs row");
    harness.dispatch_until(|| {
        let parts = outputs.report()["parts"].clone();
        parts["scale0"].is_object() && parts["scale1"].is_object() && parts["monitor1"].is_object()
    });
    let report = outputs.report();
    let text = report["text"].as_str().expect("a text");
    assert!(
        text.contains("DP-1: 2560×1440") && text.contains("DP-2: 1920×1080"),
        "{text}"
    );
    for part in [
        "arrangement",
        "use0",
        "resolution0",
        "rate0",
        "scale0",
        "orientation0",
        "mirror0",
        "vrr0",
        "tenbit0",
        "hdr0",
    ] {
        assert!(report["parts"][part].is_object(), "{part}: {report}");
    }
    // The page's other rows: the default variable refresh rate and the sizes.
    assert!(view.row(options::MISC_VRR.key).is_some());
    assert!(view.row(displays::DISPLAY_SIZE).is_some());
    assert!(view.row("displays/screen-size").is_some());
}

#[test]
fn the_shortcuts_page_lists_the_compositors_binds_and_filters_them() {
    let binds = r#"[
{"locked": false, "mouse": false, "release": false, "modmask": 64, "submap": "", "key": "Q", "keycode": 0, "catch_all": false,
 "description": "Close the window", "dispatcher": "killactive", "arg": ""},
{"locked": false, "mouse": false, "release": false, "modmask": 64, "submap": "", "key": "T", "keycode": 0, "catch_all": false,
 "description": "", "dispatcher": "exec", "arg": "foot"}]"#;
    let harness = Harness::new("settings-devices-binds", &[("j/binds", binds)]);
    let view = PageView::new(&harness.context, &page_of("input/shortcuts"));
    let list = view.row("input/shortcuts/list").expect("the list row");
    harness.dispatch_until(|| list.report()["text"] == "2 of 2 shortcuts");
    assert!(list.report()["parts"]["filter"].is_object());
    // The note on top is DMS's note row, with the way to edit the shortcuts.
    assert!(list.report()["parts"]["note"].is_object());
    assert_eq!(shortcuts::PAGE_ID, "input/shortcuts");
}

#[test]
fn the_shortcuts_list_asks_again_when_the_configuration_reloads() {
    let one = r#"[
{"locked": false, "mouse": false, "release": false, "modmask": 64, "submap": "", "key": "Q", "keycode": 0, "catch_all": false,
 "description": "Close the window", "dispatcher": "killactive", "arg": ""}]"#;
    let two = r#"[
{"locked": false, "mouse": false, "release": false, "modmask": 64, "submap": "", "key": "Q", "keycode": 0, "catch_all": false,
 "description": "Close the window", "dispatcher": "killactive", "arg": ""},
{"locked": false, "mouse": true, "release": false, "modmask": 64, "submap": "", "key": "mouse:272", "keycode": 0, "catch_all": false,
 "description": "", "dispatcher": "movewindow", "arg": ""}]"#;
    let harness = Harness::new("settings-devices-binds-reload", &[("j/binds", one)]);
    let view = PageView::new(&harness.context, &page_of("input/shortcuts"));
    let list = view.row("input/shortcuts/list").expect("the list row");
    harness.dispatch_until(|| list.report()["text"] == "1 of 1 shortcuts");
    // The configuration gains a shortcut and HyperWM says it reloaded.
    harness.dispatch_until(|| harness.fake.has_event_peer());
    harness.fake.reply("j/binds", two);
    harness.fake.event("configreloaded>>");
    harness.dispatch_until(|| list.report()["text"] == "2 of 2 shortcuts");
}

#[test]
fn the_gnome_options_this_desktop_cannot_do_are_read_only_rows_that_say_why() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    for (page_id, key, reason) in [
        (
            "accessibility",
            accessibility::keys::SCREEN_READER,
            accessibility::NO_SCREEN_READER,
        ),
        (
            "accessibility",
            accessibility::keys::VISUAL_BELL,
            accessibility::NO_VISUAL_ALERTS,
        ),
        (
            "accessibility",
            accessibility::keys::LOCATE_POINTER,
            accessibility::NO_LOCATE_POINTER,
        ),
        (
            "accessibility",
            accessibility::keys::TOGGLE_KEYS,
            accessibility::NO_SOUND_KEYS,
        ),
        (
            "power",
            power::keys::SHOW_BATTERY_PERCENTAGE,
            power::NO_BATTERY_NUMBER,
        ),
    ] {
        let view = PageView::new(&context, &page_of(page_id));
        let row = view.row(key).unwrap_or_else(|| panic!("no row {key}"));
        let report = row.report();
        assert_eq!(report["read_only"], true, "{key}: {report}");
        assert_eq!(report["reason"], reason, "{key}");
        assert!(!row.enabled(), "{key} is not operable");
    }
}

#[test]
fn the_power_page_has_no_rows_about_features_that_are_not_there() {
    let spec = page_of("power");
    assert!(spec.row("power/auto-power-saver").is_none());
    assert!(spec.row("power/auto-brightness").is_none());
    assert!(
        spec.rows()
            .all(|row| !matches!(row.kind, crate::page::RowKind::Note(_)))
    );
}

#[test]
fn the_keyboard_page_has_the_alternate_characters_key_and_says_there_is_no_layout_per_window() {
    let harness = Harness::new("settings-devices-keyboard-extra", &[]);
    let view = PageView::new(&harness.context, &page_of("input/keyboard"));
    assert!(view.row("input/keyboard/alternate").is_some());
    let note = view
        .row("input/keyboard/per-window")
        .expect("the per-window note");
    assert_eq!(note.report()["control"], "note");
    assert!(
        keyboard::PER_WINDOW_NOTE.contains("one active layout"),
        "{}",
        keyboard::PER_WINDOW_NOTE
    );
}

#[test]
fn without_a_touchpad_the_touchpad_section_is_one_note() {
    let (_window, context) = crate::testing::context(1100.0, 900.0);
    let view = PageView::new(&context, &page_of("input/mouse"));
    let note = view.row(pointer::NO_TOUCHPAD_NOTE).expect("the note row");
    assert_eq!(note.report()["control"], "note");
    assert_eq!(note.report()["title"], pointer::NO_TOUCHPAD);
    assert!(note.item().effective_visible(), "the note shows");
    for id in [
        pointer::TOUCHPAD_SWITCH,
        options::INPUT_TOUCHPAD_TAP_TO_CLICK.key,
        options::INPUT_TOUCHPAD_DISABLE_WHILE_TYPING.key,
        "input/mouse/scroll-method",
        "input/mouse/touchpad-with-mouse",
    ] {
        let row = view.row(id).unwrap_or_else(|| panic!("{id} is built"));
        assert!(!row.item().effective_visible(), "{id} is hidden");
    }
    assert!(
        view.row(options::INPUT_LEFT_HANDED.key)
            .unwrap()
            .item()
            .effective_visible(),
        "the mouse rows show"
    );
    assert!(pointer::NO_MOUSE_WATCHER.contains("watches for mice"));
}

/// HyperWM's `j/devices` with a mouse and a touchpad.
const DEVICES_WITH_TOUCHPAD: &str = r#"{"mice": [
    {"address": "0x1", "name": "acme-optical-mouse", "defaultSpeed": 0.0, "scrollFactor": 1.0},
    {"address": "0x2", "name": "acme-touchpad", "defaultSpeed": 0.0, "scrollFactor": 1.0}],
    "keyboards": [], "tablets": [], "touch": [], "switches": []}"#;

#[test]
fn the_touchpad_switch_turns_the_touchpad_off_and_on_through_the_compositors_device_list() {
    let Some(harness) = Harness::with_dconf(
        "settings-devices-touchpad-switch",
        &[("j/devices", DEVICES_WITH_TOUCHPAD)],
    ) else {
        return;
    };
    let view = PageView::new(&harness.context, &page_of("input/mouse"));
    let switch = view.row(pointer::TOUCHPAD_SWITCH).expect("the switch");
    harness.dispatch_until(|| switch.item().effective_visible());
    let note = view.row(pointer::NO_TOUCHPAD_NOTE).expect("the note row");
    assert!(!note.item().effective_visible(), "no note with a touchpad");
    assert!(switch.enabled());
    assert_eq!(switch.report()["text"], "On");
    // Off: the touchpad (not the mouse) is switched off by its per-device `enabled` in HyperWM's `lists/devices`.
    switch.control().expect("a toggle").activate();
    harness.dispatch_until(|| switch.report()["text"] == "Off");
    let entries = harness.context.compositor.device_entries().get_untracked();
    assert!(
        !crate::compositor::device_enabled(&entries, "acme-touchpad"),
        "the stored entry switches it off"
    );
    assert!(crate::compositor::device_enabled(
        &entries,
        "acme-optical-mouse"
    ));
    // On again: the entry goes; HyperWM reloads the list itself.
    switch.control().expect("a toggle").activate();
    harness.dispatch_until(|| switch.report()["text"] == "On");
    assert!(
        harness
            .context
            .compositor
            .device_entries()
            .get_untracked()
            .is_empty()
    );
    harness.assert_nothing_sent();
}

#[test]
fn the_power_page_has_the_dimming_and_lock_rows_and_leads_to_the_lock_screen_notifications() {
    let (context, opened) = super::testkit::context_with_navigator(
        crate::testing::gnome_store(),
        "settings-devices-lock-link",
    );
    let page = page_of("power");
    // Dimming and locking are rows of this page, not of pages of their own.
    for key in [
        power::keys::DIM_AC,
        power::keys::DIM_BATTERY,
        power::keys::DIM_LEVEL,
        power::keys::FADE_SECONDS,
        power::keys::LOCK_AC,
        power::keys::LOCK_BATTERY,
        power::keys::LOCK_BEFORE_SUSPEND,
        power::keys::LOCKED_DISPLAYS_OFF,
        power::keys::HONOR_INHIBITORS,
    ] {
        assert!(page.row(key).is_some(), "{key}");
    }
    let (window, view) = super::testkit::mount_in_window(&context, &page);
    view.reveal("power/lock-notifications", false);
    window.frame(std::time::Duration::from_millis(400));
    let link = view.row("power/lock-notifications").expect("the link row");
    assert_eq!(link.report()["control"], "link");
    assert!(link.enabled());
    super::testkit::tap_in_window(&window, link.item());
    assert_eq!(*opened.borrow(), ["notifications"]);
}
