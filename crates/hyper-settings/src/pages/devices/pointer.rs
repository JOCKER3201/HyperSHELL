// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/MouseTouchpadTab.qml (the sections of the mouse and the touchpad)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: DMS edits compositor options through its own services; here every row is a HyperWM option stored in dconf at
// its HyperWM key (docs/SETTINGS.md section 5.6). HyperWM has one pointer speed for every device; the
// touchpad's rows need a touchpad (`j/devices`).
//
// Owner: settings-devices.

use std::rc::Rc;

use hypertk::Memo;
use hypertk::dconf::Variant;

use super::derived::{Shape, View, derive};
use super::options::{
    INPUT_ACCEL_PROFILE, INPUT_LEFT_HANDED, INPUT_NATURAL_SCROLL, INPUT_SCROLL_FACTOR,
    INPUT_SCROLL_METHOD, INPUT_SENSITIVITY, INPUT_TOUCHPAD_CLICKFINGER_BEHAVIOR,
    INPUT_TOUCHPAD_DISABLE_WHILE_TYPING, INPUT_TOUCHPAD_DRAG_LOCK,
    INPUT_TOUCHPAD_MIDDLE_BUTTON_EMULATION, INPUT_TOUCHPAD_NATURAL_SCROLL,
    INPUT_TOUCHPAD_SCROLL_FACTOR, INPUT_TOUCHPAD_TAP_AND_DRAG, INPUT_TOUCHPAD_TAP_BUTTON_MAP,
    INPUT_TOUCHPAD_TAP_TO_CLICK,
};
use crate::compositor::{CompositorOption, CompositorSync, DEVICES_KEY, device_enabled};
use crate::controls::{ChoiceOption, ControlKind, Unit};
use crate::data::{BoundValue, KeyInfo, KeyKind, KeyRef, StoreError, ValueSource};
use crate::page::{Availability, PageContext, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const PAGE_ID: &str = "input/mouse";

/// Why the touchpad's rows are read-only without one.
pub const NO_TOUCHPAD: &str = "No touchpad was found.";

/// Why a touchpad cannot be switched off with a mouse's coming.
pub const NO_MOUSE_WATCHER: &str = "Switching the touchpad off while a mouse is connected needs a service that watches for mice; this desktop has none.";

/// The id of the Touchpad switch (GNOME's touchpad on/off).
pub const TOUCHPAD_SWITCH: &str = "input/mouse/touchpad";

/// The id of the note that stands for the Touchpad section's rows without a touchpad.
pub const NO_TOUCHPAD_NOTE: &str = "input/mouse/no-touchpad";

/// Whether a device name is a touchpad's (HyperWM names the device: `...-touchpad`, `Synaptics TouchPad`).
pub fn is_touchpad_name(name: &str) -> bool {
    name.to_lowercase().contains("touchpad")
}

/// Whether `j/devices` lists a touchpad.
pub fn has_touchpad(mice: &[hypertk_svc_hyperwm::Mouse]) -> bool {
    mice.iter().any(|mouse| is_touchpad_name(&mouse.name))
}

/// The availability of the touchpad's rows, followed: without a touchpad [`NO_TOUCHPAD`]. While HyperWM's settings
/// cannot be changed ("HyperWM is not running", safe mode) every touchpad row says so through its own lock reason.
fn touchpad_availability(context: &Rc<PageContext>) -> Memo<Availability> {
    let devices = context.compositor.devices();
    Memo::new(move || {
        if !has_touchpad(&devices.get().mice) {
            Availability::Unavailable(NO_TOUCHPAD.to_owned())
        } else {
            Availability::Available
        }
    })
}

/// The names of the touchpads: the ones `j/devices` lists, then the ones `lists/devices` switches off (so that a
/// touchpad switched off can be switched on again even if the compositor no longer lists it).
fn touchpad_names(compositor: &CompositorSync) -> Memo<Vec<String>> {
    let (devices, entries) = (compositor.devices(), compositor.device_entries());
    Memo::new(move || {
        let mut names: Vec<String> = devices
            .get()
            .mice
            .iter()
            .filter(|mouse| is_touchpad_name(&mouse.name))
            .map(|mouse| mouse.name.clone())
            .collect();
        let entries = entries.get();
        for entry in &entries {
            let name = entry
                .lookup("name")
                .map(|value| value.as_variant().unwrap_or(value))
                .and_then(Variant::as_str);
            if let Some(name) = name
                && is_touchpad_name(name)
                && !device_enabled(&entries, name)
                && !names.iter().any(|known| known == name)
            {
                names.push(name.to_owned());
            }
        }
        names
    })
}

/// Whether the Touchpad section's rows show: with a touchpad (the section's note says when there is none).
fn touchpad_present(context: &Rc<PageContext>) -> Memo<bool> {
    let names = touchpad_names(&context.compositor);
    Memo::new(move || !names.get().is_empty())
}

/// Whether the note "No touchpad was found." shows.
fn touchpad_absent(context: &Rc<PageContext>) -> Memo<bool> {
    let present = touchpad_present(context);
    Memo::new(move || !present.get())
}

/// GNOME's touchpad switch on this system: on while no touchpad is switched off in `lists/devices`; writing switches
/// every touchpad on or off through the compositor helper (HyperWM's per-device `enabled` in `lists/devices`).
struct TouchpadSwitch {
    info: KeyInfo,
    names: Memo<Vec<String>>,
    value: Memo<Variant>,
    compositor: Rc<CompositorSync>,
}

impl ValueSource for TouchpadSwitch {
    fn info(&self) -> &KeyInfo {
        &self.info
    }

    fn value(&self) -> Memo<Variant> {
        self.value.clone()
    }

    fn is_set(&self) -> Memo<bool> {
        let value = self.value.clone();
        Memo::new(move || value.get() == Variant::Boolean(false))
    }

    fn writable(&self) -> Memo<bool> {
        let names = self.names.clone();
        Memo::new(move || !names.get().is_empty())
    }

    fn set(&self, value: Variant) -> Result<(), StoreError> {
        let on = value
            .as_bool()
            .ok_or_else(|| StoreError::Invalid("the touchpad switch takes a boolean".to_owned()))?;
        let names = self.names.get_untracked();
        if names.is_empty() {
            return Err(StoreError::Invalid(NO_TOUCHPAD.to_owned()));
        }
        for name in names {
            self.compositor.set_device_enabled(&name, on)?;
        }
        Ok(())
    }

    fn reset(&self) -> Result<(), StoreError> {
        self.set(Variant::Boolean(true))
    }
}

/// The Touchpad switch's value (docs/SETTINGS.md section 5.6).
fn touchpad_switch_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let names = touchpad_names(&context.compositor);
    let entries = context.compositor.device_entries();
    let value = {
        let names = names.clone();
        Memo::new(move || {
            let entries = entries.get();
            Variant::Boolean(
                names
                    .get()
                    .iter()
                    .all(|name| device_enabled(&entries, name)),
            )
        })
    };
    let info = KeyInfo {
        key: KeyRef::new(DEVICES_KEY),
        schema_id: String::new(),
        name: "touchpad".to_owned(),
        value_type: Variant::Boolean(true).variant_type(),
        default: Variant::Boolean(true),
        summary: "Whether the touchpads are on".to_owned(),
        description: String::new(),
        range: None,
        choices: Vec::new(),
        kind: KeyKind::Bool,
        order: 0,
    };
    Some(BoundValue::new(Rc::new(TouchpadSwitch {
        info,
        names,
        value,
        compositor: context.compositor.clone(),
    })))
}

/// A bool choice of two labelled values (the option's own value as the choice).
fn bool_choice(off: &str, on: &str) -> ControlKind {
    ControlKind::ButtonGroup {
        options: vec![
            ChoiceOption {
                value: Variant::Boolean(false),
                label: off.to_owned(),
            },
            ChoiceOption {
                value: Variant::Boolean(true),
                label: on.to_owned(),
            },
        ],
    }
}

/// The nick of a string option as the two-way choice shows it: `chosen` when the option has it, else `fallback` (the
/// device's default, which HyperWM spells as the empty marker).
pub fn nick_or(value: &str, chosen: &'static str, fallback: &'static str) -> &'static str {
    if value == chosen { chosen } else { fallback }
}

/// The page.
pub fn page() -> PageSpec {
    let touchpad = |row: RowSpec| {
        row.available(touchpad_availability)
            .shown_if(touchpad_present)
    };
    PageSpec::new(PAGE_ID, "input", "Mouse and touchpad", "mouse")
        .hint("Speed, scrolling, tapping")
        .keywords(&[
            "mouse",
            "touchpad",
            "trackpad",
            "pointer",
            "scroll",
            "tap",
            "click",
            "acceleration",
            "speed",
            "natural scrolling",
            "left handed",
        ])
        .section(SectionSpec::new(
            "Mouse",
            vec![
                RowSpec::compositor(&INPUT_LEFT_HANDED, "Primary button")
                    .summary("The button that clicks; the other one opens menus.")
                    .icon("mouse")
                    .control(bool_choice("Left", "Right")),
                RowSpec::compositor(&INPUT_SENSITIVITY, "Pointer speed")
                    .summary("Applies to the mouse and the touchpad: HyperWM has one pointer speed.")
                    .icon("speed")
                    .control(ControlKind::slider(-1.0, 1.0, 0.05, Unit::None)),
                RowSpec::source("input/mouse/acceleration", "Mouse acceleration", acceleration_source)
                    .summary("Moves the pointer further when the mouse moves fast. Off, the pointer follows the mouse evenly.")
                    .icon("moving")
                    .control(ControlKind::TOGGLE)
                    .also_places(&[INPUT_ACCEL_PROFILE.key]),
                RowSpec::compositor(&INPUT_NATURAL_SCROLL, "Natural scrolling")
                    .summary("Scrolling moves the content with the wheel, as on a phone.")
                    .icon("swipe_vertical")
                    .control(ControlKind::TOGGLE),
                RowSpec::compositor(&INPUT_SCROLL_FACTOR, "Scroll speed")
                    .summary("How far one step of the wheel scrolls.")
                    .icon("swap_vert")
                    .control(ControlKind::slider(0.1, 5.0, 0.1, Unit::Factor)),
            ],
        ))
        .section(SectionSpec::new(
            "Touchpad",
            vec![
                RowSpec::note(NO_TOUCHPAD_NOTE, NO_TOUCHPAD)
                    .icon("touchpad_mouse_off")
                    .shown_if(touchpad_absent),
                touchpad(
                    RowSpec::source(TOUCHPAD_SWITCH, "Touchpad", touchpad_switch_source)
                        .summary("Switches the touchpad off for good; a mouse still works.")
                        .icon("touchpad_mouse")
                        .control(ControlKind::TOGGLE)
                        .keywords(&["touchpad off", "disable touchpad", "send events"]),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_DISABLE_WHILE_TYPING, "Disable while typing")
                        .summary("Ignores the touchpad while you type.")
                        .icon("touchpad_mouse")
                        .control(ControlKind::TOGGLE),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_TAP_TO_CLICK, "Tap to click")
                        .summary("A tap with one, two or three fingers clicks the left, right or middle button.")
                        .icon("touch_app")
                        .control(ControlKind::TOGGLE),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_TAP_AND_DRAG, "Tap and drag")
                        .summary("A tap followed at once by a touch that moves drags.")
                        .icon("drag_pan")
                        .control(ControlKind::TOGGLE),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_DRAG_LOCK, "Drag lock")
                        .summary("Lifting the finger while dragging does not drop what is dragged.")
                        .icon("lock")
                        .control(ControlKind::Dropdown {
                            options: vec![
                                ChoiceOption {
                                    value: Variant::Int64(0),
                                    label: "Off".to_owned(),
                                },
                                ChoiceOption {
                                    value: Variant::Int64(1),
                                    label: "Timeout".to_owned(),
                                },
                                ChoiceOption {
                                    value: Variant::Int64(2),
                                    label: "Sticky".to_owned(),
                                },
                            ],
                        }),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_NATURAL_SCROLL, "Natural scrolling")
                        .summary("Scrolling moves the content with the fingers.")
                        .icon("swipe_vertical")
                        .control(ControlKind::TOGGLE),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_SCROLL_FACTOR, "Scroll speed")
                        .summary("How far a two-finger swipe scrolls.")
                        .icon("swap_vert")
                        .control(ControlKind::slider(0.1, 5.0, 0.1, Unit::Factor)),
                ),
                touchpad(
                    RowSpec::source("input/mouse/scroll-method", "Scroll method", scroll_method_source)
                        .summary("Scroll with two fingers anywhere, or with one finger along the edge.")
                        .icon("swipe")
                        .control(ControlKind::button_group(&[
                            ("2fg", "Two fingers"),
                            ("edge", "Edge"),
                        ]))
                        .also_places(&[INPUT_SCROLL_METHOD.key]),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_CLICKFINGER_BEHAVIOR, "Secondary click")
                        .summary("How a click with a second finger or in a corner opens menus.")
                        .icon("ads_click")
                        .control(bool_choice("Corner click", "Two-finger click")),
                ),
                touchpad(
                    RowSpec::compositor(&INPUT_TOUCHPAD_MIDDLE_BUTTON_EMULATION, "Middle-click emulation")
                        .summary("Pressing the left and right buttons together clicks the middle one.")
                        .icon("mouse")
                        .control(ControlKind::TOGGLE),
                ),
                touchpad(
                    RowSpec::source("input/mouse/tap-buttons", "Tap buttons", tap_buttons_source)
                        .summary("Which buttons a tap with one, two and three fingers clicks.")
                        .icon("tune")
                        .control(ControlKind::button_group(&[
                            ("lrm", "Left, right, middle"),
                            ("lmr", "Left, middle, right"),
                        ]))
                        .also_places(&[INPUT_TOUCHPAD_TAP_BUTTON_MAP.key]),
                ),
                RowSpec::note("input/mouse/touchpad-with-mouse", NO_MOUSE_WATCHER)
                    .shown_if(touchpad_present),
            ],
        ))
}

/// The option of a row, bound.
fn option_value(context: &Rc<PageContext>, option: &'static CompositorOption) -> BoundValue {
    context.compositor.bind(&context.store, option)
}

/// The profile Mouse acceleration turns on: HyperWM's allowed values have no empty profile, so the default is written
/// by name.
pub const ADAPTIVE: &str = "adaptive";

/// Mouse acceleration: on while the profile is not `flat`; on writes `adaptive`, off writes `flat`.
fn acceleration_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let profile = option_value(context, &INPUT_ACCEL_PROFILE);
    Some(derive(
        &profile,
        Shape::boolean(),
        View::new(
            |inner| Variant::Boolean(inner.as_str() != Some("flat")),
            |view, _| {
                Some(Variant::String(
                    if view.as_bool() == Some(true) {
                        ADAPTIVE
                    } else {
                        "flat"
                    }
                    .to_owned(),
                ))
            },
        ),
    ))
}

/// A two-way string choice over an option whose empty marker means the first nick.
fn two_way(
    context: &Rc<PageContext>,
    option: &'static CompositorOption,
    first: &'static str,
    second: &'static str,
) -> Option<BoundValue> {
    let inner = option_value(context, option);
    Some(derive(
        &inner,
        Shape::choice(&[first, second]),
        View::new(
            move |inner| {
                Variant::String(
                    nick_or(inner.as_str().unwrap_or_default(), second, first).to_owned(),
                )
            },
            |view, _| Some(view.clone()),
        ),
    ))
}

/// Scroll method: two fingers (also the device's default) or the edge.
fn scroll_method_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    two_way(context, &INPUT_SCROLL_METHOD, "2fg", "edge")
}

/// Tap buttons: left, right, middle (also the device's default) or left, middle, right.
fn tap_buttons_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    two_way(context, &INPUT_TOUCHPAD_TAP_BUTTON_MAP, "lrm", "lmr")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touchpads_are_found_by_name() {
        assert!(is_touchpad_name("synps/2-synaptics-touchpad"));
        assert!(is_touchpad_name("ELAN0001:00 04F3:3140 Touchpad"));
        assert!(!is_touchpad_name("logitech-usb-receiver"));
        assert!(!is_touchpad_name(""));
    }

    #[test]
    fn the_empty_marker_reads_as_the_first_nick() {
        assert_eq!(nick_or("[[EMPTY]]", "edge", "2fg"), "2fg");
        assert_eq!(nick_or("edge", "edge", "2fg"), "edge");
        assert_eq!(nick_or("2fg", "edge", "2fg"), "2fg");
        assert_eq!(nick_or("on_button_down", "edge", "2fg"), "2fg");
    }

    #[test]
    fn the_page_covers_every_pointer_option_once() {
        let page = page();
        assert_eq!(page.id, "input/mouse");
        let expected = [
            "left_handed",
            "sensitivity",
            "accel_profile",
            "natural_scroll",
            "scroll_factor",
            "touchpad.disable_while_typing",
            "touchpad.tap-to-click",
            "touchpad.tap-and-drag",
            "touchpad.drag_lock",
            "touchpad.natural_scroll",
            "touchpad.scroll_factor",
            "scroll_method",
            "touchpad.clickfinger_behavior",
            "touchpad.middle_button_emulation",
            "touchpad.tap_button_map",
        ];
        let keys: Vec<String> = page
            .placed_keys()
            .iter()
            .map(|key| key.path().to_owned())
            .collect();
        assert_eq!(keys.len(), expected.len(), "{keys:?}");
        for name in expected {
            let path = format!("input.{name}");
            assert_eq!(keys.iter().filter(|key| **key == path).count(), 1, "{path}");
        }
        assert_eq!(page.compositor_options().len(), expected.len());
    }

    #[test]
    fn only_the_touchpad_rows_need_a_touchpad() {
        let page = page();
        let needing: Vec<&str> = page
            .rows()
            .filter(|row| {
                row.available.is_some() && matches!(row.kind, crate::page::RowKind::Value)
            })
            .map(|row| row.title)
            .collect();
        // The ten touchpad options and the Touchpad switch; each is also hidden without a touchpad.
        assert_eq!(needing.len(), 11);
        assert!(
            page.rows()
                .filter(|row| row.available.is_some())
                .all(|row| row.shown_if.is_some())
        );
        assert!(!needing.contains(&"Pointer speed"));
        assert!(!needing.contains(&"Primary button"));
    }

    #[test]
    fn the_speed_row_says_hyperwm_has_one_speed() {
        let page = page();
        let row = page
            .row("input.sensitivity")
            .expect("the pointer speed row");
        assert!(
            row.summary
                .is_some_and(|text| text.contains("one pointer speed"))
        );
    }
}
