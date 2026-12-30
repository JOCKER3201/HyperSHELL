// hyper-shell, no QML counterpart: the settings window's shapes follow HyperWM's `decoration:rounding` (one value, live):
// zero is square, a large value caps at half the shorter side, circles stay circles, a change updates mounted shapes.

use hypertk::Prop;

use super::parts::{ButtonKind, Parts};
use crate::style::Style;
use crate::theme::Theme;

fn parts() -> Parts {
    Parts::new(Theme::baseline(true), Style::fixed())
}

fn rounding(parts: &Parts, value: f64) {
    parts.shape().set_rounding(value);
}

#[test]
fn a_button_is_a_pill_up_to_the_rounding() {
    let parts = parts();
    let button = parts.button("Apply", ButtonKind::Filled, None);
    button.rectangle.height.set(40.0);
    let radius = || button.rectangle.radius.get();
    // Unknown rounding: today's capsule.
    assert_eq!(radius(), 20.0);
    rounding(&parts, 0.0);
    assert_eq!(radius(), 0.0);
    rounding(&parts, 12.0);
    assert_eq!(radius(), 12.0);
    rounding(&parts, 500.0);
    assert_eq!(radius(), 20.0);
}

#[test]
fn text_fields_switches_and_checkboxes_follow_the_value() {
    let parts = parts();
    let field = parts.field(false, None);
    field.frame.width.set(200.0);
    field.frame.height.set(42.0);
    assert_eq!(field.frame.radius.get(), 12.0);
    rounding(&parts, 4.0);
    assert_eq!(field.frame.radius.get(), 4.0);
    rounding(&parts, 40.0);
    assert_eq!(field.frame.radius.get(), 21.0);
    rounding(&parts, 0.0);
    assert_eq!(field.frame.radius.get(), 0.0);
    drop(field);

    // A tiny box (a checkbox) is a quarter of the rounding: 16 gives 4, never a circle.
    let tiny = hypertk::Rectangle::new();
    tiny.width.set(18.0);
    tiny.height.set(18.0);
    parts.bind_small(&tiny, 2.0);
    rounding(&parts, 16.0);
    assert_eq!(tiny.radius.get(), 4.0);
    rounding(&parts, 24.0);
    assert_eq!(tiny.radius.get(), 6.0);
    rounding(&parts, 0.0);
    assert_eq!(tiny.radius.get(), 0.0);
    parts.shape().set(None);
    assert_eq!(tiny.radius.get(), 2.0);
}

#[test]
fn group_corners_are_the_rounding_and_a_quarter_of_it() {
    let parts = parts();
    let (width, height) = (Prop::new(400.0f32), Prop::new(56.0f32));
    let (outer, inner) = (
        parts.group_outer(&width, &height),
        parts.group_inner(&width, &height),
    );
    // Unknown: the designed 16 and 4 dp.
    assert_eq!((outer.get(), inner.get()), (16.0, 4.0));
    for (value, want_outer, want_inner) in [
        (0.0, 0.0, 0.0),
        (16.0, 16.0, 4.0),
        (24.0, 24.0, 6.0),
        (100.0, 28.0, 25.0),
    ] {
        rounding(&parts, value);
        assert_eq!(
            (outer.get(), inner.get()),
            (want_outer, want_inner),
            "rounding {value}"
        );
    }
    // A short row caps both at half its height.
    height.set(10.0);
    assert_eq!((outer.get(), inner.get()), (5.0, 5.0));
    // The unit follows the density.
    let dense = Parts::new(
        Theme::baseline(true),
        Style::new(
            Prop::new(2.0).read_only(),
            crate::host::FontFamilies::fallback(),
            Prop::new(true).read_only(),
        ),
    );
    let (w, h) = (Prop::new(400.0f32), Prop::new(112.0f32));
    assert_eq!(dense.group_outer(&w, &h).get(), 32.0);
    assert_eq!(dense.group_inner(&w, &h).get(), 8.0);
}
