// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/TypographyMotionTab.qml (reduce motion, text size) and
//   quickshell/Modules/Settings/MouseTouchpadTab.qml (the pointer rows)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Accessibility panel on this desktop (docs/SETTINGS.md section 5.7): GNOME's keys where
// applications read them, HyperWM options (zoom, hiding the pointer, animations) stored in dconf, and what this desktop
// cannot do shown read-only with the reason.
//
// Owner: settings-devices.

use std::cell::Cell;
use std::rc::Rc;

use hypertk::dconf::Variant;

use super::derived::{Shape, View, derive};
use super::options::{
    ANIMATIONS_ENABLED, CURSOR_HIDE_ON_KEY_PRESS, CURSOR_ZOOM_FACTOR, CURSOR_ZOOM_RIGID,
};
use crate::controls::{ControlKind, Unit};
use crate::data::{BoundValue, KeyRef};
use crate::page::{Condition, PageContext, PageSpec, RowSpec, SectionSpec};

/// The page's id (a single-page category).
pub const PAGE_ID: &str = "accessibility";

/// GNOME's key paths this page edits.
pub mod keys {
    pub const HIGH_CONTRAST: &str = "/org/gnome/desktop/a11y/interface/high-contrast";
    pub const ENABLE_ANIMATIONS: &str = "/org/gnome/desktop/interface/enable-animations";
    pub const TEXT_SCALING: &str = "/org/gnome/desktop/interface/text-scaling-factor";
    pub const OVERLAY_SCROLLING: &str = "/org/gnome/desktop/interface/overlay-scrolling";
    pub const CURSOR_BLINK: &str = "/org/gnome/desktop/interface/cursor-blink";
    pub const CURSOR_BLINK_TIME: &str = "/org/gnome/desktop/interface/cursor-blink-time";
    pub const SCREEN_KEYBOARD: &str =
        "/org/gnome/desktop/a11y/applications/screen-keyboard-enabled";
    pub const DOUBLE_CLICK: &str = "/org/gnome/desktop/peripherals/mouse/double-click";
    pub const SCREEN_READER: &str = "/org/gnome/desktop/a11y/applications/screen-reader-enabled";
    pub const VISUAL_BELL: &str = "/org/gnome/desktop/wm/preferences/visual-bell";
    pub const LOCATE_POINTER: &str = "/org/gnome/desktop/interface/locate-pointer";
    pub const TOGGLE_KEYS: &str = "/org/gnome/desktop/a11y/keyboard/togglekeys-enable";
}

/// The shell's screen effects, applied to everything it shows.
pub const INVERT_COLORS_KEY: &str = "/org/hyperde/shell/invert-colors";
pub const COLOR_CORRECTION_KEY: &str = "/org/hyperde/shell/color-correction";
pub const EXTRA_DIM_KEY: &str = "/org/hyperde/shell/extra-dim";
pub const EXTRA_DIM_INTENSITY_KEY: &str = "/org/hyperde/shell/extra-dim-intensity";

/// Why Screen reader cannot be switched here.
pub const NO_SCREEN_READER: &str = "This desktop's session does not start a screen reader (Orca): the setting is kept for the applications that read it, but turning it on here starts nothing.";
/// Why Visual alerts cannot be switched here.
pub const NO_VISUAL_ALERTS: &str = "Nothing on this desktop flashes the window or the screen when an application rings the bell, so this setting would do nothing.";
/// Why Locate pointer cannot be switched here.
pub const NO_LOCATE_POINTER: &str = "The compositor has no highlight that finds the pointer when a key is pressed, so this setting would do nothing.";

/// Why Sound keys cannot be switched here.
pub const NO_SOUND_KEYS: &str = "The compositor does not beep when Caps Lock or Num Lock is switched, so this setting would do nothing.";

/// What GNOME's magnifier has that the compositor's zoom has not (the Zoom section's note).
pub const NO_MAGNIFIER_EXTRAS: &str = "The compositor's zoom magnifies the whole screen around the pointer. GNOME's magnifier position (a part of the screen or a lens), focus and text cursor tracking, cross hairs and colour effects (inverted lightness, brightness, contrast, saturation) have no counterpart in it, so they are not offered.";

/// The text scale of "Large text".
pub const LARGE_TEXT_FACTOR: f64 = 1.25;
/// The zoom Zoom restores when none was set before.
pub const DEFAULT_ZOOM: f64 = 2.0;

/// The compositor's animation switch that follows "Reduce animation": the same truth as GNOME's key (animations
/// on), so the mapping is the identity.
pub fn animations_mirror(value: &Variant) -> Option<Variant> {
    value.as_bool().map(Variant::Boolean)
}

/// "Reduce animation": GNOME's animation switch (a key of `hyper-shell.lua`, which the bridge gives applications),
/// with HyperWM's own animation switch (`animations.enabled` in `hyperwm.lua`) written to the same truth after it.
struct ReduceAnimation {
    key: crate::data::KeyValue,
    context: std::rc::Weak<PageContext>,
}

impl ReduceAnimation {
    /// Writes HyperWM's switch from GNOME's value (a refusal is logged: GNOME's write stands).
    fn follow(&self, value: &Variant) {
        let (Some(context), Some(mapped)) = (self.context.upgrade(), animations_mirror(value))
        else {
            return;
        };
        if let Err(error) =
            context
                .compositor
                .set_option(Some(&context.store), &ANIMATIONS_ENABLED, mapped)
        {
            log::debug!("settings: HyperWM's animation switch: {error}");
        }
    }
}

impl crate::data::ValueSource for ReduceAnimation {
    fn info(&self) -> &crate::data::KeyInfo {
        self.key.info()
    }

    fn value(&self) -> hypertk::Memo<Variant> {
        self.key.value()
    }

    fn is_set(&self) -> hypertk::Memo<bool> {
        self.key.is_set()
    }

    fn writable(&self) -> hypertk::Memo<bool> {
        crate::data::ValueSource::writable(&self.key)
    }

    fn set(&self, value: Variant) -> Result<(), crate::data::StoreError> {
        self.key.set(value.clone())?;
        self.follow(&value);
        Ok(())
    }

    fn reset(&self) -> Result<(), crate::data::StoreError> {
        self.key.reset()?;
        self.follow(&self.key.value().get_untracked());
        Ok(())
    }

    fn lock_reason(&self) -> hypertk::Memo<Option<String>> {
        self.key.lock_reason()
    }

    fn badge(&self) -> hypertk::Memo<Option<String>> {
        self.key.badge()
    }
}

/// The source of "Reduce animation" ([`ReduceAnimation`]).
fn reduce_animation_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let key = context.store.value(&KeyRef::new(keys::ENABLE_ANIMATIONS))?;
    Some(BoundValue::new(Rc::new(ReduceAnimation {
        key,
        context: Rc::downgrade(context),
    })))
}

/// The page.
pub fn page() -> PageSpec {
    PageSpec::new(PAGE_ID, PAGE_ID, "Accessibility", "accessibility_new")
        .hint("Seeing, typing, pointing, zoom")
        .keywords(&[
            "accessibility",
            "a11y",
            "contrast",
            "large text",
            "text size",
            "zoom",
            "magnifier",
            "animation",
            "motion",
            "sticky keys",
            "pointer",
            "screen reader",
            "orca",
            "visual alerts",
            "hearing",
            "sound keys",
            "toggle keys",
            "caps lock",
            "num lock",
            "locate pointer",
            "invert colours",
            "colour blindness",
            "colour correction",
            "extra dim",
            "grayscale",
        ])
        .section(SectionSpec::new(
            "Seeing",
            vec![
                RowSpec::key(keys::HIGH_CONTRAST, "High contrast")
                    .summary("Draws windows and controls with stronger contrast in applications that follow GNOME's setting.")
                    .icon("contrast")
                    .control(ControlKind::TOGGLE),
                RowSpec::source(keys::ENABLE_ANIMATIONS, "Reduce animation", reduce_animation_source)
                    .summary("Turns off the motion of windows and controls, in the compositor and in applications that follow GNOME's setting.")
                    .icon("animation")
                    .control(ControlKind::Toggle { inverted: true })
                    .also_places(&[keys::ENABLE_ANIMATIONS, ANIMATIONS_ENABLED.key]),
                RowSpec::source("accessibility/large-text", "Large text", large_text_source)
                    .summary("Shows text at 125 % in applications that follow GNOME's setting. Any other factor set elsewhere counts as on.")
                    .icon("format_size")
                    .control(ControlKind::TOGGLE)
                    .also_places(&[keys::TEXT_SCALING]),
                RowSpec::key(keys::OVERLAY_SCROLLING, "Always show scroll bars")
                    .summary("Keeps scroll bars visible instead of only while scrolling.")
                    .icon("swap_vert")
                    .control(ControlKind::Toggle { inverted: true }),
                RowSpec::key(keys::SCREEN_READER, "Screen reader")
                    .summary("Reads what is on the screen aloud.")
                    .icon("record_voice_over")
                    .read_only(NO_SCREEN_READER),
            ],
        ))
        .section(SectionSpec::new(
            "Screen effects",
            vec![
                RowSpec::key(INVERT_COLORS_KEY, "Invert colours")
                    .summary("Shows every colour on the screen as its opposite.")
                    .icon("invert_colors")
                    .keywords(&["negative", "inversion"]),
                RowSpec::key(COLOR_CORRECTION_KEY, "Colour correction")
                    .summary("Shifts the colours so that colours a colour-blind person confuses can be told apart.")
                    .icon("palette")
                    .labels(&[
                        ("none", "None"),
                        ("deuteranomaly", "Deuteranomaly (red-green)"),
                        ("protanomaly", "Protanomaly (red-green)"),
                        ("tritanomaly", "Tritanomaly (blue-yellow)"),
                        ("grayscale", "Grayscale"),
                    ])
                    .keywords(&["colour blindness", "color blind"]),
                RowSpec::key(EXTRA_DIM_KEY, "Extra dim")
                    .summary("Makes the screen dimmer than its lowest brightness.")
                    .icon("brightness_low")
                    .keywords(&["darker", "night", "brightness"]),
                RowSpec::key(EXTRA_DIM_INTENSITY_KEY, "Extra dim intensity")
                    .summary("How much extra dim darkens the screen.")
                    .icon("brightness_medium")
                    .control(ControlKind::slider(0.0, 1.0, 0.05, Unit::Fraction))
                    .enabled_when(Condition::True(KeyRef::new(EXTRA_DIM_KEY))),
            ],
        ))
        .section(SectionSpec::new(
            "Hearing",
            vec![
                RowSpec::key(keys::VISUAL_BELL, "Visual alerts")
                    .summary("Flashes the window or the screen instead of a beep.")
                    .icon("notifications_active")
                    .read_only(NO_VISUAL_ALERTS),
                RowSpec::key(keys::TOGGLE_KEYS, "Sound keys")
                    .summary("Beeps when Caps Lock or Num Lock is switched on or off.")
                    .icon("keyboard_capslock")
                    .read_only(NO_SOUND_KEYS),
            ],
        ))
        .section(SectionSpec::new(
            "Zoom",
            vec![
                RowSpec::source("accessibility/zoom", "Zoom", zoom_source)
                    .summary("Magnifies the screen around the pointer.")
                    .icon("zoom_in")
                    .control(ControlKind::TOGGLE),
                RowSpec::source(
                    "accessibility/magnification",
                    "Magnification",
                    magnification_source,
                )
                .summary("How much the screen is magnified.")
                .icon("zoom_in_map")
                .control(ControlKind::slider(1.0, 5.0, 0.25, Unit::Factor))
                .also_places(&[CURSOR_ZOOM_FACTOR.key]),
                RowSpec::compositor(&CURSOR_ZOOM_RIGID, "Keep the pointer centred")
                    .summary("The magnified view follows the pointer so that it stays in the middle, instead of moving at the edges.")
                    .icon("center_focus_strong")
                    .control(ControlKind::TOGGLE),
                RowSpec::note("accessibility/zoom-limits", NO_MAGNIFIER_EXTRAS)
                    .keywords(&["lens", "cross hairs", "crosshairs", "invert colours", "magnifier tracking"]),
            ],
        ))
        .section(SectionSpec::new(
            "Typing",
            vec![
                RowSpec::key(keys::SCREEN_KEYBOARD, "Screen keyboard")
                    .summary("Types with a keyboard on the screen.")
                    .icon("keyboard_alt")
                    .read_only("The shell shows its keyboard in tablet mode; showing it at other times needs the shell to read this setting.")
                    .opens("desktop/keyboards"),
                RowSpec::link("accessibility/repeat-keys", "Repeat keys", "input/keyboard")
                    .summary("How long a key is held before it repeats, and how fast.")
                    .icon("keyboard_return"),
                RowSpec::key(keys::CURSOR_BLINK, "Cursor blinking")
                    .summary("Blinks the text cursor in applications that follow GNOME's setting.")
                    .icon("edit_note")
                    .control(ControlKind::TOGGLE),
                RowSpec::key(keys::CURSOR_BLINK_TIME, "Blink speed")
                    .summary("The length of one blink, in milliseconds: a shorter time blinks faster.")
                    .icon("timer")
                    .control(ControlKind::slider(100.0, 2500.0, 100.0, Unit::Ms))
                    .enabled_when(Condition::True(KeyRef::new(keys::CURSOR_BLINK))),
                RowSpec::note(
                    "accessibility/sticky-keys",
                    "The compositor has no sticky, slow or bounce keys.",
                )
                .icon("keyboard_lock"),
            ],
        ))
        .section(SectionSpec::new(
            "Pointing",
            vec![
                RowSpec::compositor(&CURSOR_HIDE_ON_KEY_PRESS, "Hide the pointer while typing")
                    .summary("Hides the pointer when a key is pressed, until the mouse moves.")
                    .icon("visibility_off")
                    .control(ControlKind::TOGGLE),
                RowSpec::key(keys::LOCATE_POINTER, "Locate pointer")
                    .summary("Highlights the pointer when a key is pressed, to find it on the screen.")
                    .icon("my_location")
                    .read_only(NO_LOCATE_POINTER),
                RowSpec::key(keys::DOUBLE_CLICK, "Double-click delay")
                    .summary("How long two clicks may be apart to count as a double click, in applications that follow GNOME's setting.")
                    .icon("ads_click")
                    .control(ControlKind::slider(100.0, 1000.0, 50.0, Unit::Ms)),
                RowSpec::note(
                    "accessibility/mouse-keys",
                    "The compositor has no mouse keys or click assist.",
                )
                .icon("mouse"),
            ],
        ))
}

/// Large text: on while the text scale is not 1; on writes 1.25, off writes 1.
fn large_text_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let scale = context.store.value(&KeyRef::new(keys::TEXT_SCALING))?;
    Some(derive(
        &BoundValue::key(scale),
        Shape::boolean(),
        View::new(
            |inner| Variant::Boolean((inner.as_f64().unwrap_or(1.0) - 1.0).abs() > 0.001),
            |view, _| {
                Some(Variant::Double(if view.as_bool() == Some(true) {
                    LARGE_TEXT_FACTOR
                } else {
                    1.0
                }))
            },
        ),
    ))
}

/// The zoom factor, bound.
fn zoom_factor(context: &Rc<PageContext>) -> BoundValue {
    context.compositor.bind(&context.store, &CURSOR_ZOOM_FACTOR)
}

/// Zoom: on while the factor is above 1; on restores the last factor (else 2), off writes 1.
fn zoom_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let factor = zoom_factor(context);
    let last = Rc::new(Cell::new(DEFAULT_ZOOM));
    let seen = last.clone();
    Some(derive(
        &factor,
        Shape::boolean(),
        View::new(
            move |inner| {
                let value = inner.as_f64().unwrap_or(1.0);
                if value > 1.0 {
                    seen.set(value);
                }
                Variant::Boolean(value > 1.0)
            },
            move |view, current| {
                if view.as_bool() == Some(true) {
                    Some(Variant::Double(last.get().max(1.25)))
                } else {
                    let value = current.as_f64().unwrap_or(1.0);
                    if value > 1.0 {
                        last.set(value);
                    }
                    Some(Variant::Double(1.0))
                }
            },
        ),
    ))
}

/// Magnification: the factor itself, writable while zoom is on.
fn magnification_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let factor = zoom_factor(context);
    Some(derive(
        &factor,
        Shape::same_as(&factor),
        View::new(|inner| inner.clone(), |view, _| Some(view.clone()))
            .writable_when(|inner| inner.as_f64().unwrap_or(1.0) > 1.0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_animation_mirror_keeps_the_polarity_of_gnomes_key() {
        // enable-animations true = animations on = animations:enabled true.
        assert_eq!(
            animations_mirror(&Variant::Boolean(true)),
            Some(Variant::Boolean(true))
        );
        assert_eq!(
            animations_mirror(&Variant::Boolean(false)),
            Some(Variant::Boolean(false))
        );
        assert_eq!(animations_mirror(&Variant::Int32(1)), None);
    }

    #[test]
    fn the_page_places_gnomes_keys_and_the_compositor_ones_once() {
        let page = page();
        assert_eq!(page.id, "accessibility");
        assert_eq!(page.category, "accessibility");
        let keys: Vec<String> = page
            .placed_keys()
            .iter()
            .map(|key| key.path().to_owned())
            .collect();
        for expected in [
            keys::HIGH_CONTRAST,
            keys::ENABLE_ANIMATIONS,
            keys::TEXT_SCALING,
            INVERT_COLORS_KEY,
            COLOR_CORRECTION_KEY,
            EXTRA_DIM_KEY,
            EXTRA_DIM_INTENSITY_KEY,
            keys::OVERLAY_SCROLLING,
            keys::SCREEN_KEYBOARD,
            keys::CURSOR_BLINK,
            keys::CURSOR_BLINK_TIME,
            keys::DOUBLE_CLICK,
            keys::SCREEN_READER,
            keys::VISUAL_BELL,
            keys::LOCATE_POINTER,
            keys::TOGGLE_KEYS,
            "animations.enabled",
            "cursor.zoom_factor",
            "cursor.zoom_rigid",
            "cursor.hide_on_key_press",
        ] {
            assert_eq!(
                keys.iter().filter(|key| key.as_str() == expected).count(),
                1,
                "{expected}: {keys:?}"
            );
        }
        let options: Vec<&str> = page.compositor_options().iter().map(|o| o.option).collect();
        assert_eq!(
            options,
            [
                "animations:enabled",
                "cursor:zoom_factor",
                "cursor:zoom_rigid",
                "cursor:hide_on_key_press"
            ]
        );
    }

    #[test]
    fn the_screen_keyboard_row_is_read_only_with_its_reason_and_a_link() {
        let page = page();
        let row = page.row(keys::SCREEN_KEYBOARD).expect("the row");
        assert!(
            row.read_only
                .is_some_and(|text| text.contains("tablet mode"))
        );
        assert_eq!(row.opens, Some("desktop/keyboards"));
    }

    #[test]
    fn reduce_animation_is_an_inverted_toggle_that_places_hyperwms_switch() {
        let page = page();
        let row = page.row(keys::ENABLE_ANIMATIONS).expect("the row");
        assert!(matches!(
            row.control,
            crate::page::ControlSpec::Kind(ControlKind::Toggle { inverted: true })
        ));
        let placed: Vec<String> = row
            .placed_keys()
            .iter()
            .map(|k| k.path().to_owned())
            .collect();
        assert!(
            placed.contains(&keys::ENABLE_ANIMATIONS.to_owned()),
            "{placed:?}"
        );
        assert!(
            placed.contains(&ANIMATIONS_ENABLED.key.to_owned()),
            "{placed:?}"
        );
        assert_eq!(
            animations_mirror(&Variant::Boolean(false)),
            Some(Variant::Boolean(false))
        );
    }

    #[test]
    fn the_unsupported_aids_say_so() {
        let page = page();
        let notes: Vec<&str> = page
            .rows()
            .filter_map(|row| match &row.kind {
                crate::page::RowKind::Note(text) => Some(*text),
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 3);
        assert!(notes.contains(&NO_MAGNIFIER_EXTRAS));
        assert!(
            notes
                .iter()
                .any(|text| text.contains("sticky, slow or bounce"))
        );
        assert!(
            notes
                .iter()
                .any(|text| text.contains("mouse keys or click assist"))
        );
    }
}
