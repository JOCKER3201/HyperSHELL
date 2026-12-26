// hyper-shell, no QML counterpart: the controls' tests (docs/SETTINGS.md section 12.1): the mapping of both schemas'
// keys to controls with values computed by hand from section 9.2, the number formatting of section 9.3, and every
// widget in a headless window.
//
// Owner: settings-core.

use std::time::Duration;

use hypertk::dconf::Variant;

use super::*;
use crate::page::RowSpec;
use crate::schema::KeyRef;
use crate::testing;

fn key(path: &str) -> KeyInfo {
    testing::model()
        .key(&KeyRef::owned(path.to_owned()))
        .unwrap_or_else(|| panic!("{path} is in the model"))
        .clone()
}

fn params(min: f64, max: f64, step: f64, decimals: u8, integer: bool) -> NumberParams {
    NumberParams {
        min,
        max,
        step,
        decimals,
        integer,
        unit: Unit::None,
    }
}

#[test]
fn every_kind_maps_to_its_control() {
    // border-size: x, range 0..20 → slider step 1.
    assert_eq!(
        control_for(&key("/org/hyperde/hyperwm/general/border-size")),
        ControlKind::Slider(params(0.0, 20.0, 1.0, 0, true))
    );
    // scroll-event-delay: x, range 0..2000 (wider than 100) → spin box step 1.
    assert_eq!(
        control_for(&key("/org/hyperde/hyperwm/binds/scroll-event-delay")),
        ControlKind::SpinBox(params(0.0, 2000.0, 1.0, 0, true))
    );
    // inactive-timeout: d, range 0..1000 → spin box, step 10^floor(log10(1000/100)) = 10, 0 decimals.
    assert_eq!(
        control_for(&key("/org/hyperde/hyperwm/cursor/inactive-timeout")),
        ControlKind::SpinBox(params(0.0, 1000.0, 10.0, 0, false))
    );
    // extra-dim-intensity: d, range 0..1 → slider step 0.01, 2 decimals.
    assert_eq!(
        control_for(&key("/org/hyperde/shell/extra-dim-intensity")),
        ControlKind::Slider(params(0.0, 1.0, 0.01, 2, false))
    );
    assert_eq!(
        control_for(&key("/org/hyperde/shell/dark-mode")),
        ControlKind::Switch
    );
    match control_for(&key("/org/hyperde/hyperwm/cursor/no-hardware-cursors")) {
        ControlKind::Choice { options, style } => {
            assert_eq!(style, ChoiceStyle::Menu);
            let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
            assert_eq!(labels, ["Disabled", "Enabled", "Auto"]);
            assert_eq!(options[2].value, Variant::String("Auto".into()));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        control_for(&key("/org/hyperde/shell/wallpaper")),
        ControlKind::Text {
            placeholder: String::new()
        }
    );
    assert_eq!(
        control_for(&key("/org/hyperde/shell/pinned-apps")),
        ControlKind::StringList
    );
    assert_eq!(
        control_for(&key("/org/hyperde/shell/seed-color")),
        ControlKind::Color {
            encoding: ColorEncoding::Hex,
            allow_unset: false
        }
    );
    assert_eq!(
        control_for(&key("/org/hyperde/hyperwm/general/col-active-border")),
        ControlKind::Gradient
    );
    match control_for(&key("/org/hyperde/hyperwm/general/gaps-in")) {
        ControlKind::Tuple { fields, linked } => {
            assert!(linked);
            let labels: Vec<&str> = fields.iter().map(|f| f.label.as_str()).collect();
            assert_eq!(labels, ["Top", "Right", "Bottom", "Left"]);
            assert_eq!(fields[0].params.min, 0.0);
            assert_eq!(fields[0].params.step, 1.0);
        }
        other => panic!("{other:?}"),
    }
    match control_for(&key("/org/hyperde/hyperwm/decoration/shadow/offset")) {
        ControlKind::Tuple { fields, linked } => {
            assert!(!linked);
            assert_eq!(fields[0].label, "X");
            // Vector range [-250, -250] to [250, 250]: span 500 → step 1.
            assert_eq!(fields[0].params.min, -250.0);
            assert_eq!(fields[1].params.max, 250.0);
            assert_eq!(fields[0].params.step, 1.0);
        }
        other => panic!("{other:?}"),
    }
    match control_for(&key("/org/hyperde/hyperwm/lists/monitors")) {
        ControlKind::DictList {
            fields,
            summary_field,
        } => {
            assert_eq!(summary_field.as_deref(), Some("output"));
            assert_eq!(fields[0].name, "output");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        control_for(&key("/org/hyperde/shell/displays")),
        ControlKind::VariantText
    );
    // An unranged double: spin box 0.1 with 3 decimals.
    let unranged = testing::model()
        .keys()
        .find(|key| {
            matches!(
                key.kind,
                crate::schema::KeyKind::Double { ranged: false, .. }
            )
        })
        .cloned();
    if let Some(unranged) = unranged {
        match control_for(&unranged) {
            ControlKind::SpinBox(params) => {
                assert_eq!(params.step, UNRANGED_DOUBLE_STEP);
                assert_eq!(params.decimals, UNRANGED_DOUBLE_DECIMALS);
            }
            other => panic!("{other:?}"),
        }
    }
    // A colour whose description allows -1 may be unset.
    let unsettable = testing::model()
        .keys()
        .find(|key| {
            key.kind == crate::schema::KeyKind::Color(ColorEncoding::Argb)
                && key.description.contains("-1")
        })
        .cloned();
    if let Some(unsettable) = unsettable {
        assert_eq!(
            control_for(&unsettable),
            ControlKind::Color {
                encoding: ColorEncoding::Argb,
                allow_unset: true
            }
        );
    }
}

#[test]
fn a_row_resolves_with_its_unit_and_labels() {
    let border = key("/org/hyperde/hyperwm/general/border-size");
    let row =
        RowSpec::new("/org/hyperde/hyperwm/general/border-size", "Border size").unit(Unit::Px);
    assert_eq!(
        resolve(&row, &border),
        ControlKind::Slider(NumberParams {
            unit: Unit::Px,
            ..params(0.0, 20.0, 1.0, 0, true)
        })
    );
    let cursors = key("/org/hyperde/hyperwm/cursor/no-hardware-cursors");
    let row = RowSpec::new(
        "/org/hyperde/hyperwm/cursor/no-hardware-cursors",
        "Hardware cursors",
    )
    .labels(&[("Auto", "Automatic")]);
    match resolve(&row, &cursors) {
        ControlKind::Choice { options, .. } => {
            let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
            assert_eq!(labels, ["Disabled", "Enabled", "Automatic"]);
        }
        other => panic!("{other:?}"),
    }
    let explicit = row.clone().control(ControlKind::Switch);
    assert_eq!(resolve(&explicit, &cursors), ControlKind::Switch);
    assert_eq!(
        ControlKind::slider(0.5, 2.0, 0.05, Unit::Factor),
        ControlKind::Slider(NumberParams {
            min: 0.5,
            max: 2.0,
            step: 0.05,
            decimals: 2,
            integer: false,
            unit: Unit::Factor
        })
    );
    assert_eq!(
        ControlKind::reset_action("Reset tiles", None),
        ControlKind::ResetAction {
            label: "Reset tiles".into(),
            confirm: None
        }
    );
}

#[test]
fn steps_decimals_and_formatting() {
    assert_eq!(nice_step(1.0), 0.01);
    assert_eq!(nice_step(10.0), 0.1);
    assert_eq!(nice_step(100.0), 1.0);
    assert_eq!(nice_step(1000.0), 10.0);
    assert_eq!(nice_step(1.5), 0.01);
    assert_eq!(decimals_for(0.01), 2);
    assert_eq!(decimals_for(0.5), 1);
    assert_eq!(decimals_for(1.0), 0);
    assert_eq!(decimals_for(0.05), 2);
    assert_eq!(decimals_for(10.0), 0);
    let with = |unit: Unit, decimals: u8| NumberParams {
        unit,
        ..params(0.0, 1.0, 1.0, decimals, false)
    };
    // Section 9.3's examples.
    assert_eq!(format_number(12.0, &with(Unit::Px, 0)), "12 px");
    assert_eq!(format_number(0.45, &with(Unit::Fraction, 2)), "45 %");
    assert_eq!(format_number(1.5, &with(Unit::Factor, 2)), "1.50×");
    assert_eq!(format_number(0.25, &with(Unit::None, 2)), "0.25");
    assert_eq!(format_number(250.0, &with(Unit::Ms, 0)), "250 ms");
    assert_eq!(format_number(90.0, &with(Unit::Degrees, 0)), "90°");
    assert_eq!(format_number(13.3, &with(Unit::Inches, 1)), "13.3″");
    assert_eq!(format_number(4000.0, &with(Unit::Kelvin, 0)), "4000 K");
    assert_eq!(format_number(3.0, &with(Unit::Suffix("dB"), 0)), "3 dB");
    assert_eq!(format_number(-0.0001, &with(Unit::None, 2)), "0.00");
    // Typed numbers with or without their unit.
    assert_eq!(parse_number("12 px", &with(Unit::Px, 0)), Some(12.0));
    assert_eq!(parse_number(" 45 %", &with(Unit::Fraction, 2)), Some(0.45));
    assert_eq!(parse_number("x", &with(Unit::None, 0)), None);
    assert_eq!(snap(0.123, &params(0.0, 1.0, 0.01, 2, false)), 0.12);
    assert_eq!(snap(25.0, &params(0.0, 20.0, 1.0, 0, true)), 20.0);
    assert_eq!(
        number_variant(&key("/org/hyperde/hyperwm/general/border-size"), 4.6),
        Some(Variant::Int64(5))
    );
    assert_eq!(number_of(&Variant::Uint32(7)), Some(7.0));
}

/// A control on a key in a headless window (dp 1), with the input helpers the widget tests use.
struct Fixture {
    window: hypertk::testing::HeadlessWindow,
    context: Rc<PageContext>,
    time: std::cell::Cell<u64>,
}

impl Fixture {
    fn new() -> Fixture {
        let (window, context) = testing::context(900.0, 800.0);
        let fixture = Fixture {
            window,
            context,
            time: std::cell::Cell::new(1000),
        };
        fixture.frame();
        fixture
    }

    fn value(&self, path: &str) -> KeyValue {
        self.context
            .store
            .value(&KeyRef::owned(path.to_owned()))
            .unwrap_or_else(|| panic!("{path} is in the model"))
    }

    /// Builds `kind` on the key at (20, 20), 600 px wide.
    fn control(&self, path: &str, kind: &ControlKind) -> (Rc<dyn Control>, KeyValue) {
        let value = self.value(path);
        let context = ControlContext {
            value: value.clone(),
            label: "Test".to_owned(),
            enabled: Memo::new(|| true),
            page: self.context.clone(),
        };
        let control = build(kind, &context);
        let item = control.item().clone();
        self.window.content_item().add_child(&item);
        item.x.set(20.0);
        item.y.set(20.0);
        if control.placement() == Placement::Below {
            item.width.set(600.0);
        }
        self.frame();
        (control, value)
    }

    fn tick(&self, ms: u64) -> Duration {
        self.time.set(self.time.get() + ms);
        Duration::from_millis(self.time.get())
    }

    fn frame(&self) {
        let time = self.tick(16);
        self.window.frame(time);
    }

    /// A mouse click at a window point.
    fn click_at(&self, at: hypertk::core::geom::Point) {
        use hypertk::input::{DeviceClass, MotionAction};
        let time = self.tick(50);
        self.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, time);
        let time = self.tick(50);
        self.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, time);
        self.frame();
    }

    /// A click on an item's centre.
    fn click(&self, item: &Item) {
        hypertk::settle();
        self.click_at(item.window_bounds().center());
    }

    /// Types text (one key per character) into the focused item.
    fn type_text(&self, text: &str) {
        for c in text.chars() {
            let time = self.tick(20);
            self.window.press_key(
                hypertk::input::Keysym(c as u32),
                0,
                Some(&c.to_string()),
                time,
            );
        }
        self.frame();
    }

    /// Presses a key with modifiers (xkb bits).
    fn key(&self, keysym: hypertk::input::Keysym, mods: u32) {
        let time = self.tick(20);
        self.window.press_key(keysym, mods, None, time);
        self.frame();
    }
}

/// The xkb Control bit.
const CONTROL: u32 = 1 << 2;

#[test]
fn a_tap_on_a_switch_writes_the_negation() {
    let fixture = Fixture::new();
    let (control, value) = fixture.control("/org/hyperde/shell/dark-mode", &ControlKind::Switch);
    assert_eq!(control.value_text().get(), "On");
    fixture.click(control.item());
    assert_eq!(value.get(), Variant::Boolean(false));
    assert_eq!(control.value_text().get(), "Off");
    control.activate();
    assert_eq!(value.get(), Variant::Boolean(true));
}

#[test]
fn a_click_at_the_sliders_end_writes_the_maximum() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/hyperwm/general/border-size";
    let kind = control_for(&key(path));
    let (control, value) = fixture.control(path, &kind);
    let track = control
        .parts()
        .into_iter()
        .find(|(name, _)| *name == "track")
        .map(|(_, item)| item.window_bounds())
        .expect("a track");
    fixture.click_at(hypertk::core::geom::Point::new(
        track.right() - 1.0,
        track.center().y,
    ));
    assert_eq!(value.get(), Variant::Int64(20));
    assert_eq!(control.value_text().get(), "20");
    fixture.click_at(hypertk::core::geom::Point::new(
        track.x + 1.0,
        track.center().y,
    ));
    assert_eq!(value.get(), Variant::Int64(0));
    // Keys: Right one step.
    control.item().force_active_focus();
    fixture.key(hypertk::input::Keysym::RIGHT, 0);
    assert_eq!(value.get(), Variant::Int64(1));
}

#[test]
fn the_spin_box_steps_up_and_down() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/hyperwm/binds/scroll-event-delay";
    let kind = control_for(&key(path));
    let (control, value) = fixture.control(path, &kind);
    let part = |name: &str| {
        control
            .parts()
            .into_iter()
            .find(|(part, _)| *part == name)
            .map(|(_, item)| item)
            .unwrap()
    };
    fixture.click(&part("increment"));
    assert_eq!(value.get(), Variant::Int64(301));
    fixture.click(&part("decrement"));
    fixture.click(&part("decrement"));
    assert_eq!(value.get(), Variant::Int64(299));
    assert_eq!(control.value_text().get(), "299");
}

#[test]
fn an_unranged_int64_spin_box_writes_the_stepped_value() {
    // keep-awake-until: `x` without a range (default 0), so the spin box spans i64's bounds; review regression: the
    // step was counted from -2^63 in f64 and every write became 0.
    assert_eq!(
        snap(5.0, &params(i64::MIN as f64, i64::MAX as f64, 1.0, 0, true)),
        5.0
    );
    assert_eq!(
        snap(
            -7.0,
            &params(i64::MIN as f64, i64::MAX as f64, 1.0, 0, true)
        ),
        -7.0
    );
    let fixture = Fixture::new();
    let path = "/org/hyperde/shell/keep-awake-until";
    let kind = control_for(&key(path));
    assert!(matches!(kind, ControlKind::SpinBox(_)), "{kind:?}");
    let (control, value) = fixture.control(path, &kind);
    let increment = control
        .parts()
        .into_iter()
        .find(|(part, _)| *part == "increment")
        .map(|(_, item)| item)
        .unwrap();
    fixture.click(&increment);
    assert_eq!(value.get(), Variant::Int64(1));
    fixture.click(&increment);
    assert_eq!(value.get(), Variant::Int64(2));
}

#[test]
fn a_menu_choice_writes_the_picked_option() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/hyperwm/cursor/no-hardware-cursors";
    let kind = control_for(&key(path));
    let (control, value) = fixture.control(path, &kind);
    assert_eq!(control.value_text().get(), "Auto");
    fixture.click(control.item());
    let entries = fixture.context.overlay.entries();
    let labels: Vec<&str> = entries.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["Disabled", "Enabled", "Auto"]);
    fixture.click_at(entries[1].1.center());
    assert_eq!(value.get(), Variant::String("Enabled".into()));
    assert!(!fixture.context.overlay.is_open().get());
}

#[test]
fn a_segmented_choice_writes_on_a_tap() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/shell/night-light-schedule";
    let kind = ControlKind::choice(
        &[("manual", "Manual"), ("custom", "Custom schedule")],
        ChoiceStyle::Segmented,
    );
    let (control, value) = fixture.control(path, &kind);
    let segment = control
        .parts()
        .into_iter()
        .find(|(name, _)| *name == "segment1")
        .unwrap()
        .1;
    fixture.click(&segment);
    assert_eq!(value.get(), Variant::String("custom".into()));
    assert_eq!(control.value_text().get(), "Custom schedule");
}

#[test]
fn text_is_written_on_return_and_focus_loss_but_not_unchanged() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/shell/disk-usage-mount";
    let kind = control_for(&key(path));
    let (control, value) = fixture.control(path, &kind);
    let field = control
        .parts()
        .into_iter()
        .find(|(name, _)| *name == "field")
        .unwrap()
        .1;
    let default = value.get();
    // Return without an edit writes nothing.
    fixture.click(&field);
    fixture.key(hypertk::input::Keysym::RETURN, 0);
    assert!(!value.is_set().get());
    assert_eq!(value.get(), default);
    // Typed text and Return.
    fixture.key(hypertk::input::Keysym::END, 0);
    fixture.type_text("x");
    fixture.key(hypertk::input::Keysym::RETURN, 0);
    let typed = format!("{}x", default.as_str().unwrap());
    assert_eq!(value.get(), Variant::String(typed.clone()));
    // Typed text and focus loss.
    fixture.type_text("y");
    let other = Item::new();
    fixture.window.content_item().add_child(&other);
    other.force_active_focus();
    fixture.frame();
    assert_eq!(value.get(), Variant::String(format!("{typed}y")));
}

#[test]
fn gvariant_text_that_does_not_parse_shows_an_error_and_writes_nothing() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/shell/displays";
    let value = fixture.value(path);
    let context = ControlContext {
        value: value.clone(),
        label: "Displays".to_owned(),
        enabled: Memo::new(|| true),
        page: fixture.context.clone(),
    };
    let control = VariantTextControl::new(&context);
    fixture.window.content_item().add_child(control.item());
    control.item().width.set(600.0);
    fixture.frame();
    let default = value.get();
    assert_eq!(control.value_text().get(), "{}");
    assert_eq!(control.input().text.get(), "{}");
    control.input().force_active_focus();
    fixture.frame();
    fixture.key(hypertk::input::Keysym::END, 0);
    fixture.type_text("garbage");
    fixture.key(hypertk::input::Keysym::RETURN, CONTROL);
    assert_eq!(value.get(), default);
    assert!(!value.is_set().get());
    assert!(control.error().is_some(), "the error shows under the field");
    // A valid text is written and the error goes.
    control
        .input()
        .text
        .set("{'DP-1': {'diagonal': <27.0>}}".to_owned());
    control.input().insert(0, " ");
    fixture.key(hypertk::input::Keysym::RETURN, CONTROL);
    assert_eq!(value.get().print(false), "{'DP-1': {'diagonal': <27.0>}}");
    assert_eq!(control.error(), None);
}

#[test]
fn the_colour_dialogs_ok_writes_the_argb_integer() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/hyperwm/decoration/blur/acrylic/tint";
    let kind = control_for(&key(path));
    let value = fixture.value(path);
    let context = ControlContext {
        value: value.clone(),
        label: "Tint".to_owned(),
        enabled: Memo::new(|| true),
        page: fixture.context.clone(),
    };
    let ControlKind::Color {
        encoding,
        allow_unset,
    } = kind
    else {
        panic!("{kind:?}");
    };
    let control = ColorControl::new(&context, encoding, allow_unset);
    fixture.window.content_item().add_child(control.item());
    fixture.frame();
    control.activate();
    fixture.frame();
    assert_eq!(
        fixture.context.overlay.kind(),
        crate::overlay::OverlayKind::Dialog
    );
    let hex = control.hex_field().expect("the dialog's hex field");
    hex.text.set("#80FF3366".to_owned());
    fixture.frame();
    let ok = fixture
        .context
        .overlay
        .entries()
        .into_iter()
        .find(|(label, _)| label == "OK")
        .expect("OK")
        .1;
    fixture.click_at(ok.center());
    assert_eq!(value.get(), Variant::Int64(0x80FF_3366));
    assert_eq!(control.value_text().get(), "#80FF3366");
}

#[test]
fn the_string_list_adds_moves_and_removes() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/shell/pinned-apps";
    let value = fixture.value(path);
    value.set(Variant::string_array(&["a", "b"])).unwrap();
    let context = ControlContext {
        value: value.clone(),
        label: "Pinned".to_owned(),
        enabled: Memo::new(|| true),
        page: fixture.context.clone(),
    };
    let control = StringListControl::new(&context);
    fixture.window.content_item().add_child(control.item());
    control.item().width.set(600.0);
    fixture.frame();
    assert_eq!(control.value_text().get(), "2 items");
    let rows = control.rows();
    assert_eq!(rows.len(), 2);
    fixture.click(&rows[0].2);
    assert_eq!(value.get(), Variant::string_array(&["b", "a"]));
    let rows = control.rows();
    fixture.click(&rows[1].3);
    assert_eq!(value.get(), Variant::string_array(&["b"]));
    let add = control.parts()[0].1.clone();
    fixture.click(&add);
    let rows = control.rows();
    assert_eq!(rows.len(), 2, "an empty entry is added");
    assert_eq!(
        value.get(),
        Variant::string_array(&["b"]),
        "and not written"
    );
    assert!(rows[1].0.active_focus().get(), "and focused");
    fixture.type_text("c");
    fixture.key(hypertk::input::Keysym::RETURN, 0);
    assert_eq!(value.get(), Variant::string_array(&["b", "c"]));
}

#[test]
fn a_new_list_entry_is_written_once_its_required_fields_are_set() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/hyperwm/lists/monitors";
    let value = fixture.value(path);
    let ControlKind::DictList {
        fields,
        summary_field,
    } = control_for(&key(path))
    else {
        panic!("a dict list");
    };
    let context = ControlContext {
        value: value.clone(),
        label: "Monitors".to_owned(),
        enabled: Memo::new(|| true),
        page: fixture.context.clone(),
    };
    let control = DictListControl::new(&context, fields, summary_field);
    fixture.window.content_item().add_child(control.item());
    control.item().width.set(700.0);
    fixture.frame();
    let add = control.parts()[0].1.clone();
    fixture.click(&add);
    // The new entry shows with its fields, and nothing is written yet.
    assert_eq!(value.get().print(false), "[]");
    let output = control
        .field(0, "output")
        .and_then(|widgets| widgets.input)
        .expect("the output field");
    output.force_active_focus();
    fixture.frame();
    fixture.type_text("DP-1");
    fixture.key(hypertk::input::Keysym::RETURN, 0);
    assert_eq!(value.get().print(false), "[{'output': <'DP-1'>}]");
    assert_eq!(control.value_text().get(), "1 entry");
}

#[test]
fn a_reset_action_asks_then_resets() {
    let fixture = Fixture::new();
    let path = "/org/hyperde/shell/home-items";
    let value = fixture.value(path);
    value
        .set(Variant::String("{\"version\":1}".into()))
        .unwrap();
    let kind = ControlKind::reset_action("Reset home screen", Some("Your home screen goes back."));
    let (control, _) = fixture.control(path, &kind);
    assert_eq!(control.value_text().get(), "Reset home screen");
    fixture.click(control.item());
    let entries = fixture.context.overlay.entries();
    let labels: Vec<&str> = entries.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["Cancel", "Reset home screen"]);
    assert!(value.is_set().get(), "nothing before the answer");
    fixture.click_at(entries[1].1.center());
    assert!(!value.is_set().get());
}

#[test]
fn checklist_and_gradient_and_tuple_write_their_values() {
    let fixture = Fixture::new();
    // A gaps tuple: linked while all four are equal, so a step writes all four.
    let path = "/org/hyperde/hyperwm/general/gaps-in";
    let kind = control_for(&key(path));
    let (control, value) = fixture.control(path, &kind);
    let increment = control
        .parts()
        .into_iter()
        .find(|(name, _)| *name == "increment0")
        .unwrap()
        .1;
    fixture.click(&increment);
    assert_eq!(value.get().print(false), "(6, 6, 6, 6)");
    assert_eq!(control.value_text().get(), "6, 6, 6, 6");
    // A gradient: add a colour.
    let path = "/org/hyperde/hyperwm/general/col-active-border";
    let (control, value) = fixture.control(path, &ControlKind::Gradient);
    assert_eq!(control.value_text().get(), "1 colours, 0°");
    let add = control.parts()[0].1.clone();
    fixture.click(&add);
    assert_eq!(value.get().print(false), "([4294967295, 4294967295], 0.0)");
}

use hypertk::Item;

use crate::page::PageContext;
use crate::store::KeyValue;
