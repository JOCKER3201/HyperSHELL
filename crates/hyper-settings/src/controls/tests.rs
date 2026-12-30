// hyper-shell, no QML counterpart: the controls' tests kept from the build of 26 December (docs/SETTINGS.md section
// 6.4): the mapping of the shell's and the compositor's keys to DMS's controls with values computed by hand from the
// earlier section 9.2, and the number formatting of its section 9.3. settings-core adds the widget tests.
//
// Owner: settings-core.

use hypertk::dconf::Variant;

use super::*;
use crate::data::KeyRef;
use crate::page::RowSpec;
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
        control_for(&key("general.border_size")),
        ControlKind::Slider(params(0.0, 20.0, 1.0, 0, true))
    );
    // scroll-event-delay: x, range 0..2000 (wider than 100) → spin box step 1.
    assert_eq!(
        control_for(&key("binds.scroll_event_delay")),
        ControlKind::Stepper(params(0.0, 2000.0, 1.0, 0, true))
    );
    // inactive-timeout: d, range 0..1000 → spin box, step 10^floor(log10(1000/100)) = 10, 0 decimals.
    assert_eq!(
        control_for(&key("cursor.inactive_timeout")),
        ControlKind::Stepper(params(0.0, 1000.0, 10.0, 0, false))
    );
    // extra-dim-intensity: d, range 0..1 → slider step 0.01, 2 decimals.
    assert_eq!(
        control_for(&key("/org/hyperde/shell/extra-dim-intensity")),
        ControlKind::Slider(params(0.0, 1.0, 0.01, 2, false))
    );
    assert_eq!(
        control_for(&key("/org/hyperde/shell/dark-mode")),
        ControlKind::TOGGLE
    );
    match control_for(&key("cursor.no_hardware_cursors")) {
        ControlKind::Dropdown { options } => {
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
        control_for(&key("general.col.active_border")),
        ControlKind::Gradient
    );
    match control_for(&key("general.gaps_in")) {
        ControlKind::Tuple { fields, linked } => {
            assert!(linked);
            let labels: Vec<&str> = fields.iter().map(|f| f.label.as_str()).collect();
            assert_eq!(labels, ["Top", "Right", "Bottom", "Left"]);
            assert_eq!(fields[0].params.min, 0.0);
            assert_eq!(fields[0].params.step, 1.0);
        }
        other => panic!("{other:?}"),
    }
    match control_for(&key("decoration.shadow.offset")) {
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
    match control_for(&key("lists.monitors")) {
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
        .find(|key| matches!(key.kind, crate::data::KeyKind::Double { ranged: false, .. }))
        .cloned();
    if let Some(unranged) = unranged {
        match control_for(&unranged) {
            ControlKind::Stepper(params) => {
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
            key.kind == crate::data::KeyKind::Color(ColorEncoding::Argb)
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
    let border = key("general.border_size");
    let row = RowSpec::key("general.border_size", "Border size").unit(Unit::Px);
    assert_eq!(
        resolve(&row, &border),
        ControlKind::Slider(NumberParams {
            unit: Unit::Px,
            ..params(0.0, 20.0, 1.0, 0, true)
        })
    );
    let cursors = key("cursor.no_hardware_cursors");
    let row = RowSpec::key("cursor.no_hardware_cursors", "Hardware cursors")
        .labels(&[("Auto", "Automatic")]);
    match resolve(&row, &cursors) {
        ControlKind::Dropdown { options } => {
            let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
            assert_eq!(labels, ["Disabled", "Enabled", "Automatic"]);
        }
        other => panic!("{other:?}"),
    }
    let explicit = row.clone().control(ControlKind::TOGGLE);
    assert_eq!(resolve(&explicit, &cursors), ControlKind::TOGGLE);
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
    // A logarithmic slider: whole nits are integers, a step of 0.0001 four decimals; the special value is kept.
    assert_eq!(
        ControlKind::log_slider(40.0, 10_000.0, 1.0, Unit::Suffix("nits"), None),
        ControlKind::LogSlider {
            params: NumberParams {
                min: 40.0,
                max: 10_000.0,
                step: 1.0,
                decimals: 0,
                integer: true,
                unit: Unit::Suffix("nits")
            },
            special: None
        }
    );
    let edid = SpecialValue {
        value: -1.0,
        label: "From EDID",
    };
    assert_eq!(
        ControlKind::log_slider(0.0, 5.0, 0.0001, Unit::Suffix("nits"), Some(edid)),
        ControlKind::LogSlider {
            params: NumberParams {
                min: 0.0,
                max: 5.0,
                step: 0.0001,
                decimals: 4,
                integer: false,
                unit: Unit::Suffix("nits")
            },
            special: Some(edid)
        }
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
    // A label at the minimum instead of the number, the suffix above it; the label typed back is the minimum.
    let automatic = with(Unit::SuffixOrAtMin("nits", "Automatic"), 0);
    assert_eq!(format_number(0.0, &automatic), "Automatic");
    assert_eq!(format_number(1.0, &automatic), "1 nits");
    assert_eq!(parse_number("automatic", &automatic), Some(0.0));
    assert_eq!(parse_number("1 nits", &automatic), Some(1.0));
    // Typed numbers with or without their unit.
    assert_eq!(parse_number("12 px", &with(Unit::Px, 0)), Some(12.0));
    assert_eq!(parse_number(" 45 %", &with(Unit::Fraction, 2)), Some(0.45));
    assert_eq!(parse_number("x", &with(Unit::None, 0)), None);
    assert_eq!(snap(0.123, &params(0.0, 1.0, 0.01, 2, false)), 0.12);
    assert_eq!(snap(25.0, &params(0.0, 20.0, 1.0, 0, true)), 20.0);
    assert_eq!(
        number_variant(&key("general.border_size"), 4.6),
        Some(Variant::Int64(5))
    );
    assert_eq!(number_of(&Variant::Uint32(7)), Some(7.0));
}

mod widgets {
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::core::geom::Point;
    use hypertk::dconf::Variant;
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;
    use hypertk::{Item, Prop};

    use super::super::*;
    use crate::data::{BoundValue, KeyRef, PropSource};
    use crate::frame::overlay::OverlayKind;
    use crate::page::PageContext;
    use crate::testing;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A control of `kind` on the store's key, in a 600 dp wide parent at (20, 20) of a headless window.
    fn control(
        path: &str,
        kind: &ControlKind,
    ) -> (HeadlessWindow, Rc<PageContext>, BoundValue, Rc<dyn Control>) {
        let (window, page) = testing::context(800.0, 700.0);
        let value = BoundValue::key(
            page.store
                .value(&KeyRef::owned(path.to_owned()))
                .expect("the key"),
        );
        let control = build(
            kind,
            &ControlContext {
                value: value.clone(),
                label: "Test".to_owned(),
                enabled: Prop::new(true).read_only(),
                page: page.clone(),
            },
        );
        let host = Item::new();
        window.content_item().add_child(&host);
        host.x.set(20.0);
        host.y.set(20.0);
        host.width.set(600.0);
        host.height.set(400.0);
        host.add_child(control.item());
        if control.placement() == Placement::Below {
            let width = host.width.clone();
            control.item().width.bind(move || width.get());
        }
        window.frame(ms(16));
        (window, page, value, control)
    }

    fn part(control: &Rc<dyn Control>, name: &str) -> Item {
        control
            .parts()
            .into_iter()
            .find(|(part, _)| *part == name)
            .unwrap_or_else(|| panic!("the part {name}"))
            .1
    }

    fn tap(window: &HeadlessWindow, item: &Item, time: u64) {
        let rect = item.window_bounds();
        let at = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(time));
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(time + 40));
        window.frame(ms(time + 60));
    }

    #[test]
    fn the_kits_sliders_for_monitor_rules_write_when_the_drag_ends_and_not_while_it_lasts() {
        use std::cell::RefCell;
        let (window, page) = testing::context(800.0, 400.0);
        let written: Rc<RefCell<Vec<f64>>> = Rc::default();
        let record = {
            let written = written.clone();
            Rc::new(move |value: f64| written.borrow_mut().push(value))
        };
        let peak = NumberParams {
            min: 80.0,
            max: 10_000.0,
            step: 1.0,
            decimals: 0,
            integer: true,
            unit: Unit::Suffix("nits"),
        };
        let edid = SpecialValue {
            value: -1.0,
            label: "From EDID",
        };
        let kit = Kit::new(&page);
        let item = kit.log_slider(
            "Peak brightness",
            Prop::new(-1.0).read_only(),
            peak,
            Some(edid),
            Prop::new(true).read_only(),
            record.clone(),
        );
        window.content_item().add_child(&item);
        item.x.set(20.0);
        item.y.set(20.0);
        window.frame(ms(16));
        assert_eq!(item.accessible().name.get_untracked(), "Peak brightness");
        assert_eq!(
            item.accessible().value.get_untracked().as_deref(),
            Some("From EDID")
        );
        // The track ends where the field starts (120 dp and a gap of 8 at the end of its natural 320).
        let bounds = item.window_bounds();
        let (y, right) = (bounds.center().y, bounds.x + bounds.width - 128.0);
        window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            Point::new(right - 1.0, y),
            ms(100),
        );
        window.motion(
            MotionAction::Move,
            DeviceClass::Mouse,
            Point::new(bounds.x + 60.0, y),
            ms(400),
        );
        window.motion(
            MotionAction::Move,
            DeviceClass::Mouse,
            Point::new(right - 1.0, y),
            ms(700),
        );
        window.frame(ms(720));
        assert!(written.borrow().is_empty(), "{:?}", written.borrow());
        window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            Point::new(right - 1.0, y),
            ms(800),
        );
        window.frame(ms(820));
        assert_eq!(*written.borrow(), [10_000.0]);
        // The linear one too.
        written.borrow_mut().clear();
        let saturation = NumberParams {
            min: 0.0,
            max: 4.0,
            step: 0.01,
            decimals: 2,
            integer: false,
            unit: Unit::Factor,
        };
        let linear = kit.slider_on_release(
            Prop::new(1.0).read_only(),
            saturation,
            Prop::new(true).read_only(),
            record,
        );
        window.content_item().add_child(&linear);
        linear.x.set(20.0);
        linear.y.set(120.0);
        window.frame(ms(900));
        let bounds = linear.window_bounds();
        let (y, right) = (bounds.center().y, bounds.x + bounds.width - 72.0);
        window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            Point::new(bounds.x + 2.0, y),
            ms(1000),
        );
        window.motion(
            MotionAction::Move,
            DeviceClass::Mouse,
            Point::new(right - 1.0, y),
            ms(1300),
        );
        window.frame(ms(1320));
        assert!(written.borrow().is_empty(), "{:?}", written.borrow());
        window.motion(
            MotionAction::Up,
            DeviceClass::Mouse,
            Point::new(right - 1.0, y),
            ms(1400),
        );
        window.frame(ms(1420));
        assert_eq!(*written.borrow(), [4.0]);
    }

    #[test]
    fn toggles_write_and_follow_and_invert() {
        let path = "/org/gnome/desktop/interface/enable-animations";
        let (window, _page, value, plain) = control(path, &ControlKind::TOGGLE);
        assert_eq!(plain.value_text().get_untracked(), "On");
        tap(&window, plain.item(), 100);
        assert_eq!(value.get(), Variant::Boolean(false));
        assert_eq!(plain.value_text().get_untracked(), "Off");
        // "Reduce animation": on writes false.
        let (_window, _page, value, inverted) =
            control(path, &ControlKind::Toggle { inverted: true });
        assert_eq!(inverted.value_text().get_untracked(), "Off");
        inverted.activate();
        assert_eq!(value.get(), Variant::Boolean(false));
        assert_eq!(inverted.value_text().get_untracked(), "On");
        value.set(Variant::Boolean(true)).unwrap();
        assert_eq!(inverted.value_text().get_untracked(), "Off");
    }

    #[test]
    fn steppers_and_sliders_write_numbers_of_the_keys_type() {
        let path = "/org/gnome/desktop/interface/cursor-blink-time";
        let (window, _page, value, stepper) =
            control(path, &ControlKind::stepper(100.0, 2500.0, 100.0, Unit::Ms));
        // GNOME's default 1200 ms.
        assert_eq!(stepper.value_text().get_untracked(), "1200 ms");
        tap(&window, &part(&stepper, "increment"), 100);
        assert_eq!(value.get(), Variant::Int32(1300));
        tap(&window, &part(&stepper, "decrement"), 200);
        tap(&window, &part(&stepper, "decrement"), 300);
        assert_eq!(value.get(), Variant::Int32(1100));
        let (window, _page, value, slider) =
            control(path, &ControlKind::slider(100.0, 2500.0, 100.0, Unit::Ms));
        let track = part(&slider, "track");
        // A tap at the track's middle: 1300 ms (the middle of 100..2500).
        tap(&window, &track, 100);
        assert_eq!(value.get(), Variant::Int32(1300));
        value.set(Variant::Int32(500)).unwrap();
        window.frame(ms(400));
        assert_eq!(slider.value_text().get_untracked(), "500 ms");
    }

    #[test]
    fn dropdowns_and_button_groups_pick_choices() {
        let path = "/org/gnome/desktop/interface/font-hinting";
        let options = || {
            vec![
                ChoiceOption {
                    value: Variant::String("none".into()),
                    label: "None".into(),
                },
                ChoiceOption {
                    value: Variant::String("slight".into()),
                    label: "Slight".into(),
                },
                ChoiceOption {
                    value: Variant::String("full".into()),
                    label: "Full".into(),
                },
            ]
        };
        let (window, page, value, dropdown) =
            control(path, &ControlKind::Dropdown { options: options() });
        assert_eq!(dropdown.value_text().get_untracked(), "Slight");
        dropdown.activate();
        window.frame(ms(50));
        assert_eq!(page.overlay.kind(), OverlayKind::Menu);
        assert!(page.overlay.activate("Full"));
        assert_eq!(value.get(), Variant::String("full".into()));
        let (window, _page, value, group) =
            control(path, &ControlKind::ButtonGroup { options: options() });
        tap(&window, &part(&group, "segment0"), 100);
        assert_eq!(value.get(), Variant::String("none".into()));
        assert_eq!(group.value_text().get_untracked(), "None");
        // A value none of the choices has: a name shows as itself, a number as "Custom" (contract 6.4).
        value.set(Variant::String("medium".into())).unwrap();
        assert_eq!(group.value_text().get_untracked(), "medium");
        let path = "/org/gnome/desktop/privacy/recent-files-max-age";
        let days = [
            (1, "1 day"),
            (7, "7 days"),
            (30, "30 days"),
            (-1, "Forever"),
        ]
        .iter()
        .map(|(days, label)| ChoiceOption {
            value: Variant::Int32(*days),
            label: (*label).into(),
        })
        .collect();
        let (_window, _page, value, age) = control(path, &ControlKind::Dropdown { options: days });
        value.set(Variant::Int32(7)).unwrap();
        assert_eq!(age.value_text().get_untracked(), "7 days");
        value.set(Variant::Int32(14)).unwrap();
        assert_eq!(
            age.value_text().get_untracked(),
            crate::controls::choice::CUSTOM_LABEL
        );
    }

    /// The child of `item` with this debug name.
    fn child(item: &Item, name: &str) -> Item {
        item.children()
            .into_iter()
            .find(|child| child.debug_name() == name)
            .unwrap_or_else(|| panic!("the {name} of {}", item.debug_name()))
    }

    /// The opaque fill of the scene's rectangle node drawn exactly over `item`, with its corner radii
    /// `[top left, top right, bottom right, bottom left]`, and the colours of the texts drawn inside it.
    fn drawn(window: &HeadlessWindow, item: &Item) -> (u32, [f32; 4], Vec<u32>) {
        use hypertk::scene::{Fill, NodeKind};
        let bounds = item.window_bounds();
        let scene = window.window().scene();
        let mut fill = None;
        let mut texts = Vec::new();
        let mut stack = vec![scene.root()];
        while let Some(id) = stack.pop() {
            if !scene.is_visible(id) {
                continue;
            }
            let world = scene.world_bounds(id);
            match scene.kind(id) {
                NodeKind::Rect(rect) => {
                    let world = scene.world_transform(id).map_rect(rect.rect);
                    if let Fill::Solid(color) = rect.fill
                        && color.a > 0.5
                        && (world.x - bounds.x).abs() < 0.5
                        && (world.y - bounds.y).abs() < 0.5
                        && (world.width - bounds.width).abs() < 0.5
                        && (world.height - bounds.height).abs() < 0.5
                    {
                        let radii = rect.radii;
                        fill = Some((
                            crate::theme::argb_of_color(color),
                            [
                                radii.top_left,
                                radii.top_right,
                                radii.bottom_right,
                                radii.bottom_left,
                            ],
                        ));
                    }
                }
                NodeKind::Text(text)
                    if text.color.a > 0.0
                        && world.x >= bounds.x - 0.5
                        && world.right() <= bounds.right() + 0.5
                        && world.y >= bounds.y - 0.5
                        && world.bottom() <= bounds.bottom() + 0.5 =>
                {
                    texts.push(crate::theme::argb_of_color(text.color));
                }
                _ => {}
            }
            stack.extend(scene.children(id).iter().copied());
        }
        let (fill, radii) = fill.unwrap_or_else(|| panic!("no fill drawn over {bounds:?}"));
        (fill, radii, texts)
    }

    #[test]
    fn a_button_group_centres_each_label_in_its_button() {
        // DMS DButtonGroup: the content row (the check on the selected button, 8 dp, the label) is centred in its
        // button (`anchors.centerIn: parent`).
        let path = "/org/gnome/desktop/interface/font-hinting";
        let kind = ControlKind::button_group(&[
            ("none", "None"),
            ("slight", "Slight"),
            ("full", "Full hinting"),
        ]);
        let (window, _page, value, group) = control(path, &kind);
        value.set(Variant::String("slight".into())).unwrap();
        window.frame(ms(100));
        for name in ["segment0", "segment1", "segment2"] {
            let segment = part(&group, name);
            let bounds = segment.window_bounds();
            let label = child(&segment, "label");
            let check = child(&segment, "check");
            let label_bounds = label.window_bounds();
            let centre = bounds.x + bounds.width / 2.0;
            let (content_left, content_right) = if check.effective_visible() {
                let check_bounds = check.window_bounds();
                assert!(
                    (label_bounds.x - check_bounds.right() - 8.0).abs() < 0.5,
                    "{name}: 8 dp between the check and the label"
                );
                (check_bounds.x, label_bounds.right())
            } else {
                (label_bounds.x, label_bounds.right())
            };
            assert!(
                ((content_left + content_right) / 2.0 - centre).abs() <= 1.0,
                "{name}: content {content_left}..{content_right} centred in {bounds:?}"
            );
            assert!(
                (label.width.get_untracked() - label.implicit_width.get_untracked()).abs() < 0.5,
                "{name}: the label at its natural width"
            );
        }
        // Only the selected button shows the check.
        assert!(child(&part(&group, "segment1"), "check").effective_visible());
        assert!(!child(&part(&group, "segment0"), "check").effective_visible());
    }

    #[test]
    fn a_button_group_draws_dms_separate_filled_pill_buttons() {
        let path = "/org/gnome/desktop/interface/font-hinting";
        let kind = ControlKind::button_group(&[
            ("none", "None"),
            ("slight", "Slight"),
            ("full", "Full hinting"),
        ]);
        let (window, page, value, group) = control(path, &kind);
        value.set(Variant::String("slight".into())).unwrap();
        window.frame(ms(100));
        let segments: Vec<Item> = ["segment0", "segment1", "segment2"]
            .iter()
            .map(|name| part(&group, name))
            .collect();
        let bounds: Vec<_> = segments.iter().map(Item::window_bounds).collect();
        // `buttonHeightS` 40 dp, `groupedListGap` 2 dp between the buttons, the first at the control's start.
        for rect in &bounds {
            assert!((rect.height - 40.0).abs() < 0.5, "{rect:?}");
            assert!((rect.y - bounds[0].y).abs() < 0.5);
        }
        assert!((bounds[0].x - group.item().window_bounds().x).abs() < 0.5);
        for pair in bounds.windows(2) {
            assert!(
                (pair[1].x - pair[0].right() - 2.0).abs() < 0.5,
                "a 2 dp gap: {pair:?}"
            );
        }
        // `naturalWidth`: the label's advance rounded up and 16 dp padding on each side, at least 64 dp; the
        // selected button adds the 16 dp check and its 8 dp gap. The group's natural width is their sum with the gaps.
        let mut total = 0.0;
        for (index, segment) in segments.iter().enumerate() {
            let label = child(segment, "label").implicit_width.get_untracked();
            let icons = if index == 1 { 16.0 + 8.0 } else { 0.0 };
            let expected = (label.ceil() + icons + 32.0).max(64.0);
            assert!(
                (bounds[index].width - expected).abs() < 0.5,
                "segment{index}: {} wide, expected {expected}",
                bounds[index].width
            );
            total += expected;
        }
        total += 2.0 * 2.0;
        assert!((group.item().implicit_width.get_untracked() - total).abs() < 0.5);
        // Colours: unselected `secondaryContainer` with `onSecondaryContainer` content, selected `primary` with
        // `onPrimary` content; no outline. Corners: the outer ones round (20 dp), the joined ones 8 dp, round on the
        // selected button.
        let role = |name: &'static str| crate::theme::argb_of_color(page.theme.color(name).get());
        let expectations = [
            (
                roles::SECONDARY_CONTAINER,
                roles::ON_SECONDARY_CONTAINER,
                [20.0, 8.0, 8.0, 20.0],
            ),
            (roles::PRIMARY, roles::ON_PRIMARY, [20.0, 20.0, 20.0, 20.0]),
            (
                roles::SECONDARY_CONTAINER,
                roles::ON_SECONDARY_CONTAINER,
                [8.0, 20.0, 20.0, 8.0],
            ),
        ];
        for (index, (fill_role, content_role, radii)) in expectations.into_iter().enumerate() {
            let (fill, drawn_radii, texts) = drawn(&window, &segments[index]);
            assert_eq!(fill, role(fill_role), "segment{index}'s fill");
            for (got, want) in drawn_radii.iter().zip(radii) {
                assert!(
                    (got - want).abs() < 0.5,
                    "segment{index}: radii {drawn_radii:?}, expected {radii:?}"
                );
            }
            assert!(!texts.is_empty(), "segment{index} draws its label");
            assert!(
                texts.iter().all(|color| *color == role(content_role)),
                "segment{index}'s content in {content_role}: {texts:x?}"
            );
        }
        assert_ne!(role(roles::PRIMARY), role(roles::SECONDARY_CONTAINER));
        // The control sits at the row's end (or under the texts when the row is narrow).
        assert_eq!(group.placement(), Placement::Adaptive);
    }

    #[test]
    fn a_compact_button_group_caps_its_buttons_and_centres_them() {
        // SettingsButtonGroupRow's compact mode: `maximumWidth` is the row's inner width, each button at most
        // `(maximumWidth - spacing * (count - 1)) / count - spacingXS` (never below 64 dp), the group centred.
        let path = "/org/gnome/desktop/interface/font-hinting";
        let kind = ControlKind::button_group(&[
            ("none", "No hinting of the outlines at all"),
            ("slight", "Slight"),
            ("full", "Full hinting"),
        ]);
        let (window, _page, value, group) = control(path, &kind);
        value.set(Variant::String("none".into())).unwrap();
        let compact = Prop::new(true);
        group.set_compact(compact.read_only());
        group.item().width.set(360.0);
        window.frame(ms(100));
        let cap: f32 = (360.0 - 2.0 * 2.0) / 3.0 - 4.0;
        let segments: Vec<Item> = ["segment0", "segment1", "segment2"]
            .iter()
            .map(|name| part(&group, name))
            .collect();
        let first = segments[0].window_bounds();
        assert!(
            (first.width - cap).abs() < 0.5,
            "capped: {first:?}, cap {cap}"
        );
        let label = child(&segments[0], "label");
        assert!(
            label.width.get_untracked() < label.implicit_width.get_untracked(),
            "the long label is elided"
        );
        // The label fits the button with its padding and the check.
        assert!((label.width.get_untracked() - (cap - 32.0 - 24.0)).abs() < 0.5);
        let control = group.item().window_bounds();
        let last = segments[2].window_bounds();
        assert!(
            ((first.x - control.x) - (control.right() - last.right())).abs() <= 1.0,
            "centred: {first:?} .. {last:?} in {control:?}"
        );
        // Not compact: natural widths again.
        compact.set(false);
        group
            .item()
            .width
            .set(group.item().implicit_width.get_untracked());
        window.frame(ms(200));
        assert!(segments[0].window_bounds().width > cap + 1.0);
    }

    #[test]
    fn swatches_pick_colours_and_the_custom_swatch_opens_the_dialog() {
        let path = "/org/hyperde/shell/seed-color";
        let swatches = vec![
            Swatch {
                value: Variant::String("#3584e4".into()),
                label: "Blue".into(),
                color: crate::theme::color_of_hex("#3584e4").unwrap(),
            },
            Swatch {
                value: Variant::String("#2190a4".into()),
                label: "Teal".into(),
                color: crate::theme::color_of_hex("#2190a4").unwrap(),
            },
        ];
        let (window, page, value, control) = control(
            path,
            &ControlKind::Swatches {
                swatches,
                custom: true,
            },
        );
        tap(&window, &part(&control, "swatch1"), 100);
        assert_eq!(value.get(), Variant::String("#2190a4".into()));
        assert_eq!(control.value_text().get_untracked(), "Teal");
        tap(&window, &part(&control, "custom"), 200);
        assert_eq!(page.overlay.kind(), OverlayKind::Dialog);
    }

    #[test]
    fn times_files_fonts_and_passwords_show_their_values() {
        let (_window, _page, value, time) =
            control("/org/hyperde/shell/night-light-start", &ControlKind::Time);
        value.set(Variant::String("07:30".into())).unwrap();
        assert_eq!(time.value_text().get_untracked(), "07:30");
        assert_eq!(extra::parse_time("24:00"), None);
        assert_eq!(extra::parse_time(" 9:05 "), Some((9, 5)));
        let (window, _page, value, file) = control(
            "/org/hyperde/shell/wallpaper",
            &ControlKind::File {
                kind: FileKind::Image,
            },
        );
        value
            .set(Variant::String("/pictures/a.png".into()))
            .unwrap();
        window.frame(ms(100));
        assert_eq!(file.value_text().get_untracked(), "/pictures/a.png");
        tap(&window, &part(&file, "clear"), 200);
        assert_eq!(value.get(), Variant::String(String::new()));
        let (_window, _page, value, font) =
            control("/org/gnome/desktop/interface/font-name", &ControlKind::Font);
        value.set(Variant::String("Inter 12".into())).unwrap();
        assert_eq!(font.value_text().get_untracked(), "Inter 12");
        assert_eq!(
            extra::parse_font("Noto Sans Mono 10.5"),
            ("Noto Sans Mono".to_owned(), 10.5)
        );
        assert_eq!(
            extra::parse_font("Cantarell"),
            ("Cantarell".to_owned(), 11.0)
        );
        assert_eq!(
            extra::font_families_of("Noto Sans,Noto Sans Regular\nInter\nNoto Sans\n"),
            ["Inter", "Noto Sans"]
        );
        let (_window, _page, value, password) = control(
            "/system/proxy/http/authentication-password",
            &ControlKind::Password {
                placeholder: String::new(),
            },
        );
        assert_eq!(password.value_text().get_untracked(), "");
        value.set(Variant::String("secret".into())).unwrap();
        assert_eq!(password.value_text().get_untracked(), extra::SECRET_TEXT);
    }

    #[test]
    fn the_font_menu_of_hundreds_of_families_fits_the_window_and_searches() {
        use crate::services::{ServiceConfig, Services};
        let dir = testing::tmp_dir("settings-font-menu");
        // `fc-list : family` prints one family per line (several names of one family after commas).
        let mut listing: String = (0..400).map(|n| format!("Family {n:03}\n")).collect();
        listing.push_str("Noto Sans,Noto Sans Regular\nNoto Sans Mono\n");
        let list = testing::write_file(&dir, "families.txt", &listing);
        let stand_in =
            testing::fixture_program(&dir, "fc-list", &format!("cat '{}'", list.display()));
        let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
        let mut config = ServiceConfig::headless(&dir);
        config.programs.fc_list = stand_in;
        let services = Services::new(config, Some(event_loop.clone()));
        let page = testing::context_on(testing::gnome_store(), services);
        let window = HeadlessWindow::new(hypertk::core::geom::Size::new(800.0, 700.0));
        window.content_item().add_child(page.overlay.item());
        page.overlay
            .item()
            .anchors()
            .fill(Some(&window.content_item()));
        let value = BoundValue::key(
            page.store
                .value(&KeyRef::new("/org/gnome/desktop/interface/font-name"))
                .expect("the key"),
        );
        value.set(Variant::String("Noto Sans 11".into())).unwrap();
        let font = build(
            &ControlKind::Font,
            &ControlContext {
                value: value.clone(),
                label: "Interface".to_owned(),
                enabled: Prop::new(true).read_only(),
                page: page.clone(),
            },
        );
        let host = Item::new();
        window.content_item().add_child(&host);
        host.x.set(20.0);
        host.y.set(600.0);
        host.add_child(font.item());
        window.frame(ms(16));
        let family = part(&font, "family");
        let clock = std::cell::Cell::new(100);
        let loaded = testing::dispatch_until(&event_loop, Duration::from_secs(10), || {
            clock.set(clock.get() + 100);
            tap(&window, &family, clock.get());
            let count = page
                .overlay
                .menu_state()
                .map_or(0, |(labels, _)| labels.len());
            page.overlay.close();
            count == 402
        });
        assert!(loaded, "fontconfig's families in the menu");
        let time = clock.get();
        tap(&window, &family, time + 200);
        // Near the window's bottom the menu opens above the field, capped at 400 dp, inside the window.
        let menu = page.overlay.menu_list().expect("the menu's list");
        let viewport = menu.window_bounds();
        assert_eq!(viewport.height, 400.0 - 16.0 - 44.0);
        assert!(viewport.y >= 0.0 && viewport.bottom() <= 700.0);
        // The current family is selected and on screen.
        let (labels, selected) = page.overlay.menu_state().unwrap();
        assert_eq!(
            selected,
            labels.iter().position(|label| label == "Noto Sans")
        );
        let search = page.overlay.menu_search().expect("the search field");
        search.text.set("mono".to_owned());
        search.text_edited.emit(());
        assert_eq!(page.overlay.menu_state().unwrap().0, ["Noto Sans Mono"]);
        window.press_key(hypertk::input::Keysym::RETURN, 0, None, ms(time + 400));
        assert_eq!(value.get(), Variant::String("Noto Sans Mono 11".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_pickers_and_the_reset_action() {
        let (_window, _page, value, list) =
            control("/system/proxy/ignore-hosts", &ControlKind::StringList);
        assert_eq!(list.value_text().get_untracked(), "3 items");
        value.set(Variant::string_array(&["localhost"])).unwrap();
        assert_eq!(list.value_text().get_untracked(), "1 item");
        let (_window, _page, value, picker) = control(
            "/org/hyperde/shell/screensaver/outputs",
            &ControlKind::OutputPicker,
        );
        assert_eq!(picker.value_text().get_untracked(), "All screens");
        value.set(Variant::string_array(&["DP-1"])).unwrap();
        assert_eq!(picker.value_text().get_untracked(), "DP-1");
        let (window, page, value, reset) = control(
            "/org/hyperde/shell/pinned-apps",
            &ControlKind::reset_action("Reset", Some("The dock goes back to its default apps.")),
        );
        value.set(Variant::string_array(&["a.desktop"])).unwrap();
        reset.activate();
        window.frame(ms(50));
        assert_eq!(page.overlay.kind(), OverlayKind::Dialog);
        assert!(page.overlay.activate("Reset"));
        assert!(!value.is_set().get_untracked());
    }

    #[test]
    fn a_page_source_on_a_prop_writes_through_its_function() {
        let (window, page) = testing::context(600.0, 400.0);
        let written: Rc<std::cell::RefCell<Vec<Variant>>> = Rc::default();
        let state = Prop::new(Variant::Boolean(false));
        let source = {
            let (written, state) = (written.clone(), state.clone());
            PropSource::new(
                synthetic_info("power", "b", Variant::Boolean(false)),
                state.clone(),
                Prop::new(true),
                Rc::new(move |value: &Variant| {
                    written.borrow_mut().push(value.clone());
                    state.set(value.clone());
                    Ok(())
                }),
            )
        };
        let control = build(
            &ControlKind::TOGGLE,
            &ControlContext {
                value: BoundValue::new(source),
                label: "Bluetooth".to_owned(),
                enabled: Prop::new(true).read_only(),
                page: page.clone(),
            },
        );
        window.content_item().add_child(control.item());
        window.frame(ms(16));
        control.activate();
        assert_eq!(*written.borrow(), [Variant::Boolean(true)]);
        assert_eq!(control.value_text().get_untracked(), "On");
        // The service's own change shows.
        state.set(Variant::Boolean(false));
        assert_eq!(control.value_text().get_untracked(), "Off");
    }

    #[test]
    fn the_kit_builds_dms_rows_groups_and_states() {
        let (window, page) = testing::context(600.0, 600.0);
        let kit = Kit::new(&page);
        let clicked = Rc::new(std::cell::Cell::new(0));
        let rows: Vec<Item> = (0..3)
            .map(|index| {
                let clicked = clicked.clone();
                kit.list_row(ListRowSpec {
                    icon: Some(Prop::new("wifi".to_owned()).read_only()),
                    title: Prop::new(format!("Network {index}")).read_only(),
                    hint: Prop::new(if index == 1 {
                        "Connected".to_owned()
                    } else {
                        String::new()
                    })
                    .read_only(),
                    trailing: Vec::new(),
                    on_click: Some(Rc::new(move || clicked.set(index + 1))),
                    selected: Prop::new(index == 1).read_only(),
                    enabled: Prop::new(true).read_only(),
                })
            })
            .collect();
        let group = kit.group(Prop::new(rows.clone()).read_only());
        window.content_item().add_child(&group);
        group.width.set(500.0);
        window.frame(ms(16));
        // DMS's SettingsGroup: 56 dp rows, the hinted one 72, 2 dp apart.
        let tops: Vec<f32> = rows.iter().map(|row| row.window_bounds().y).collect();
        assert_eq!(tops, [0.0, 58.0, 132.0]);
        assert_eq!(group.height.get_untracked(), 56.0 + 2.0 + 72.0 + 2.0 + 56.0);
        tap(&window, &rows[2], 100);
        assert_eq!(clicked.get(), 3);
        let empty = kit.empty_state(
            "wifi_off",
            Prop::new("No Wi-Fi adapter was found".to_owned()).read_only(),
        );
        window.content_item().add_child(&empty);
        let spinner = kit.spinner();
        window.content_item().add_child(&spinner);
        let picked = Rc::new(std::cell::Cell::new(usize::MAX));
        let dropdown = {
            let picked = picked.clone();
            kit.dropdown(
                Prop::new(vec!["A".to_owned(), "B".to_owned()]).read_only(),
                Prop::new(Some(0)).read_only(),
                Prop::new(true).read_only(),
                Rc::new(move |index| picked.set(index)),
            )
        };
        window.content_item().add_child(&dropdown);
        dropdown.y.set(300.0);
        window.frame(ms(200));
        tap(&window, &dropdown, 300);
        assert!(page.overlay.activate("B"));
        assert_eq!(picked.get(), 1);
        let committed: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let button = {
            let clicked = clicked.clone();
            kit.button(
                Prop::new("Forget".to_owned()).read_only(),
                Some("delete"),
                ButtonStyle::Danger,
                Prop::new(true).read_only(),
                Rc::new(move || clicked.set(42)),
            )
        };
        window.content_item().add_child(&button);
        button.y.set(400.0);
        window.frame(ms(400));
        tap(&window, &button, 500);
        assert_eq!(clicked.get(), 42);
        let _ = committed;
    }
}

/// The widget tests of the build of 26 December, on bound values.
mod earlier {
    use std::rc::Rc;
    use std::time::Duration;

    use hypertk::Item;
    use hypertk::dconf::Variant;

    use super::super::*;
    use super::{key, params};
    use crate::data::{BoundValue, KeyRef};
    use crate::page::PageContext;
    use crate::testing;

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

        fn value(&self, path: &str) -> BoundValue {
            BoundValue::key(
                self.context
                    .store
                    .value(&KeyRef::owned(path.to_owned()))
                    .unwrap_or_else(|| panic!("{path} is in the model")),
            )
        }

        /// Builds `kind` on the key at (20, 20), 600 px wide.
        fn control(&self, path: &str, kind: &ControlKind) -> (Rc<dyn Control>, BoundValue) {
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
        let (control, value) =
            fixture.control("/org/hyperde/shell/dark-mode", &ControlKind::TOGGLE);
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
        let path = "general.border_size";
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
        let path = "binds.scroll_event_delay";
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
        assert!(matches!(kind, ControlKind::Stepper(_)), "{kind:?}");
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
        let path = "cursor.no_hardware_cursors";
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
        let kind =
            ControlKind::button_group(&[("manual", "Manual"), ("custom", "Custom schedule")]);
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
    fn a_typed_password_is_written_on_return_and_leaves_the_field() {
        // docs/SETTINGS.md sections 1 and 6.4: echo off, written on Return, never shown again.
        let fixture = Fixture::new();
        let path = "/system/proxy/http/authentication-password";
        let (control, value) = fixture.control(
            path,
            &ControlKind::Password {
                placeholder: String::new(),
            },
        );
        let field = control
            .parts()
            .into_iter()
            .find(|(name, _)| *name == "field")
            .unwrap()
            .1;
        // Return on an empty field writes nothing.
        fixture.click(&field);
        fixture.key(hypertk::input::Keysym::RETURN, 0);
        assert!(!value.is_set().get_untracked());
        fixture.type_text("hunter2");
        fixture.key(hypertk::input::Keysym::RETURN, 0);
        assert_eq!(value.get(), Variant::String("hunter2".into()));
        assert_eq!(control.value_text().get_untracked(), extra::SECRET_TEXT);
        // The field holds nothing afterwards: a second Return writes nothing new.
        value.reset().unwrap();
        fixture.key(hypertk::input::Keysym::RETURN, 0);
        assert!(!value.is_set().get_untracked());
        assert_eq!(control.value_text().get_untracked(), "");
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
        let path = "decoration.blur.acrylic.tint";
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
            crate::frame::overlay::OverlayKind::Dialog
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
    fn the_reorder_list_moves_entries_by_their_drag_handles() {
        use hypertk::core::geom::Point;
        use hypertk::input::{DeviceClass, Keysym, MotionAction};
        // DMS's SettingsReorderRow: a DDragHandle in front of every entry, no move buttons; Ctrl+Up and Ctrl+Down on
        // the focused handle move the entry by one, a drag by the rows it passes.
        let fixture = Fixture::new();
        let path = "/org/hyperde/shell/pinned-apps";
        let (control, value) = fixture.control(path, &ControlKind::Reorder);
        value.set(Variant::string_array(&["a", "b", "c"])).unwrap();
        fixture.frame();
        let list = control
            .item()
            .children()
            .into_iter()
            .next()
            .expect("the list");
        let rows = |name: &str| -> Vec<Item> {
            list.children()
                .into_iter()
                .filter_map(|row| {
                    row.children()
                        .into_iter()
                        .find(|child| child.debug_name() == name)
                })
                .collect()
        };
        let handles = rows(string_list::HANDLE);
        assert_eq!(handles.len(), 3, "a handle on every entry");
        assert!(handles.iter().all(Item::effective_enabled));
        // Without move buttons: a row holds the handle, the field and the remove button.
        assert!(
            list.children().iter().all(|row| row.children().len() == 3),
            "no move buttons on the ordered kind"
        );
        // The plain kind has no handle.
        let (plain, _) = fixture.control("/system/proxy/ignore-hosts", &ControlKind::StringList);
        let plain_list = plain.item().children().into_iter().next().unwrap();
        assert!(
            plain_list
                .children()
                .iter()
                .flat_map(Item::children)
                .all(|child| child.debug_name() != string_list::HANDLE)
        );
        // The fixture places it over the ordered list: out of the way.
        plain.item().visible.set(false);
        fixture.frame();

        // Ctrl+Down on the first handle: it moves one place down and keeps the focus.
        handles[0].force_active_focus();
        fixture.key(Keysym::DOWN, 0);
        assert_eq!(
            value.get(),
            Variant::string_array(&["a", "b", "c"]),
            "Down alone does not move"
        );
        fixture.key(Keysym::DOWN, CONTROL);
        assert_eq!(value.get(), Variant::string_array(&["b", "a", "c"]));
        let handles = rows(string_list::HANDLE);
        assert!(
            handles[1].active_focus().get_untracked(),
            "the moved entry's handle keeps the focus"
        );
        fixture.key(Keysym::DOWN, CONTROL);
        assert_eq!(value.get(), Variant::string_array(&["b", "c", "a"]));
        // At the end it stays.
        fixture.key(Keysym::DOWN, CONTROL);
        assert_eq!(value.get(), Variant::string_array(&["b", "c", "a"]));
        fixture.key(Keysym::UP, CONTROL);
        fixture.key(Keysym::UP, CONTROL);
        assert_eq!(value.get(), Variant::string_array(&["a", "b", "c"]));

        // A drag of the first handle down past two rows (a row is FIELD_HEIGHT plus 8 dp apart): it lands third.
        let handles = rows(string_list::HANDLE);
        hypertk::settle();
        let start = handles[0].window_bounds().center();
        let pitch = style::FIELD_HEIGHT + 8.0;
        let window = &fixture.window;
        window.motion(
            MotionAction::Down,
            DeviceClass::Mouse,
            start,
            fixture.tick(20),
        );
        let steps = 8;
        let mut lifted = false;
        for step in 1..=steps {
            let at = Point::new(start.x, start.y + 2.0 * pitch * step as f32 / steps as f32);
            window.motion(MotionAction::Move, DeviceClass::Mouse, at, fixture.tick(16));
            fixture.frame();
            let row = list.children().into_iter().next().unwrap();
            lifted |= row.z.get_untracked() == 100.0;
        }
        assert!(lifted, "the dragged entry is drawn above the others");
        assert_eq!(
            value.get(),
            Variant::string_array(&["a", "b", "c"]),
            "nothing is written before the drop"
        );
        let end = Point::new(start.x, start.y + 2.0 * pitch);
        window.motion(MotionAction::Up, DeviceClass::Mouse, end, fixture.tick(16));
        fixture.frame();
        assert_eq!(value.get(), Variant::string_array(&["b", "c", "a"]));

        // A single entry cannot move: its handle is disabled.
        value.set(Variant::string_array(&["only"])).unwrap();
        fixture.frame();
        let handles = rows(string_list::HANDLE);
        assert_eq!(handles.len(), 1);
        assert!(!handles[0].effective_enabled());
    }

    #[test]
    fn moving_an_entry_clamps_to_the_ends() {
        let entries: Vec<String> = ["a", "b", "c"].map(str::to_owned).to_vec();
        assert_eq!(
            string_list::moved(&entries, 0, 2),
            Some(["b", "c", "a"].map(str::to_owned).to_vec())
        );
        assert_eq!(
            string_list::moved(&entries, 2, -5),
            Some(["c", "a", "b"].map(str::to_owned).to_vec())
        );
        assert_eq!(string_list::moved(&entries, 2, 1), None);
        assert_eq!(string_list::moved(&entries, 0, -1), None);
        assert_eq!(string_list::moved(&entries, 3, -1), None);
    }

    #[test]
    fn a_new_list_entry_is_written_once_its_required_fields_are_set() {
        let fixture = Fixture::new();
        let path = "lists.monitors";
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
    fn every_stored_list_entry_reports_its_remove_button() {
        let fixture = Fixture::new();
        let path = "lists.monitors";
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
        let names = |control: &DictListControl| -> Vec<&'static str> {
            control.parts().into_iter().map(|(name, _)| name).collect()
        };
        assert_eq!(names(&control), ["add"]);
        // The pending entry's card comes after the stored ones.
        for (pending, output) in ["DP-1", "DP-2"].into_iter().enumerate() {
            let add = control.parts()[0].1.clone();
            fixture.click(&add);
            let field = control
                .field(pending, "output")
                .and_then(|widgets| widgets.input)
                .expect("the output field");
            field.force_active_focus();
            fixture.frame();
            fixture.type_text(output);
            fixture.key(hypertk::input::Keysym::RETURN, 0);
            fixture.frame();
        }
        assert_eq!(names(&control), ["add", "remove0", "remove1"]);
        // The layout report's remove button of the first entry removes that entry.
        let remove = control
            .parts()
            .into_iter()
            .find(|(name, _)| *name == "remove0")
            .map(|(_, item)| item)
            .expect("remove0");
        fixture.click(&remove);
        fixture.frame();
        assert_eq!(value.get().print(false), "[{'output': <'DP-2'>}]");
        assert_eq!(names(&control), ["add", "remove0"]);
    }

    #[test]
    fn a_reset_action_asks_then_resets() {
        let fixture = Fixture::new();
        let path = "/org/hyperde/shell/home-items";
        let value = fixture.value(path);
        value
            .set(Variant::String("{\"version\":1}".into()))
            .unwrap();
        let kind =
            ControlKind::reset_action("Reset home screen", Some("Your home screen goes back."));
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
    fn a_logarithmic_slider_writes_its_ends_its_special_value_typed_numbers_and_key_steps() {
        use hypertk::core::geom::Point;
        use hypertk::input::Keysym;
        // The screen saver's peak brightness: a `u` key from 0 to 10000 whose 0 (its default) is the display's own
        // peak; the slider runs from 100 to 10000 nits with Automatic below.
        let fixture = Fixture::new();
        let path = "/org/hyperde/shell/screensaver/hdr-peak-nits";
        let automatic = SpecialValue {
            value: 0.0,
            label: "Automatic",
        };
        let kind =
            ControlKind::log_slider(100.0, 10_000.0, 1.0, Unit::Suffix("nits"), Some(automatic));
        let (control, value) = fixture.control(path, &kind);
        assert_eq!(control.value_text().get(), "Automatic");
        let part = |name: &str| {
            control
                .parts()
                .into_iter()
                .find(|(part, _)| *part == name)
                .map(|(_, item)| item)
                .unwrap_or_else(|| panic!("the part {name}"))
        };
        let track = part("track").window_bounds();
        let field = part("field").window_bounds();
        assert!(
            track.right() <= field.x,
            "the field sits after the track: {track:?} {field:?}"
        );
        // A point of the track: its place as the slider reads it (half a handle in from both ends).
        let handle = crate::style::SLIDER_HANDLE.0;
        let at = |fraction: f32| {
            Point::new(
                track.x + handle / 2.0 + (track.width - handle) * fraction,
                track.center().y,
            )
        };
        fixture.click_at(at(1.0));
        assert_eq!(value.get(), Variant::Uint32(10_000));
        assert_eq!(control.value_text().get(), "10000 nits");
        // The middle of the logarithmic part (after the special value's) is the geometric mean, 1000 nits.
        let middle = (super::super::log_scale::SPECIAL_SPAN
            + (1.0 - super::super::log_scale::SPECIAL_SPAN) / 2.0) as f32;
        fixture.click_at(at(middle));
        assert_eq!(value.get(), Variant::Uint32(1000));
        // The start: Automatic.
        fixture.click_at(at(0.0));
        assert_eq!(value.get(), Variant::Uint32(0));
        assert_eq!(control.value_text().get(), "Automatic");
        // Typed: a number with or without its unit, the label in any case, and a number below the range clamped.
        let typed = |text: &str| {
            fixture.click(&part("field"));
            fixture.key(Keysym::from_char('a'), CONTROL);
            fixture.type_text(text);
            fixture.key(Keysym::RETURN, 0);
        };
        typed("2500");
        assert_eq!(value.get(), Variant::Uint32(2500));
        assert_eq!(control.value_text().get(), "2500 nits");
        typed("400 nits");
        assert_eq!(value.get(), Variant::Uint32(400));
        typed("automatic");
        assert_eq!(value.get(), Variant::Uint32(0));
        typed("50");
        assert_eq!(value.get(), Variant::Uint32(100));
        typed("bright");
        assert_eq!(value.get(), Variant::Uint32(100), "no number, no write");
        // Keys on the slider: Right moves up the logarithmic range, Left from the minimum is Automatic, End and
        // Home are the ends.
        control.item().force_active_focus();
        fixture.key(Keysym::RIGHT, 0);
        let up = number_of(&value.get()).expect("a number");
        assert!(up > 100.0 && up < 120.0, "{up}");
        fixture.key(Keysym::LEFT, 0);
        fixture.key(Keysym::LEFT, 0);
        assert_eq!(value.get(), Variant::Uint32(0));
        fixture.key(Keysym::END, 0);
        assert_eq!(value.get(), Variant::Uint32(10_000));
        fixture.key(Keysym::HOME, 0);
        assert_eq!(value.get(), Variant::Uint32(0));
        // Written from outside: the text follows.
        value.set(Variant::Uint32(640)).unwrap();
        fixture.frame();
        assert_eq!(control.value_text().get(), "640 nits");
    }

    #[test]
    fn checklist_and_gradient_and_tuple_write_their_values() {
        let fixture = Fixture::new();
        // A gaps tuple: linked while all four are equal, so a step writes all four.
        let path = "general.gaps_in";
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
        let path = "general.col.active_border";
        let (control, value) = fixture.control(path, &ControlKind::Gradient);
        assert_eq!(control.value_text().get(), "1 colours, 0°");
        let add = control.parts()[0].1.clone();
        fixture.click(&add);
        assert_eq!(value.get().print(false), "([4294967295, 4294967295], 0.0)");
    }
}
