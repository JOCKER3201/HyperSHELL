// Ported from hyper-shell (Apache-2.0):
//   Core/js/hyprlandDecoration.js
//   tests/qml/tst_hyprland_decoration.qml (the tests, below)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the lengths are `f64` as JS numbers are; -1 stays the "unknown" value.

use serde_json::Value;

use crate::js::{string_to_number, words};

// HyperWM's window decoration as `hyperctl -j getoption` gives it: the windows' corner rounding, their borders and the
// gaps between the windows and the edges of their area, which is the frame's cutout. The frame rounds the cutout's
// corners to match the windows' (Core/HyprlandDecoration.qml).

// An integer option ({ "option", "int", "set" }) such as decoration:rounding or general:border_size, in logical pixels;
// -1 when it cannot be read.
pub fn integer(text: &str) -> f64 {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return -1.0;
    };
    // `Number.isInteger(value?.int) && value.int >= 0`
    match value.get("int").and_then(Value::as_f64) {
        Some(int) if int.is_finite() && int == int.trunc() && int >= 0.0 => int,
        _ => -1.0,
    }
}

// The smallest of the gaps in general:gaps_out ({ "option", "css": "TOP RIGHT BOTTOM LEFT", "set" }, one to four values
// as CSS writes them; a compositor that gives one "int" is read too) in logical pixels; -1 when it cannot be read.
pub fn gaps_out(text: &str) -> f64 {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return -1.0;
    };
    let gaps: Vec<f64> = if let Some(css) = value.get("css").and_then(Value::as_str) {
        // `css.trim().split(/\s+/)`: an empty string is one empty word, which `Number` reads as 0.
        let css = crate::js::trim(css);
        if css.is_empty() {
            vec![0.0]
        } else {
            words(css).into_iter().map(string_to_number).collect()
        }
    } else if let Some(int) = value.get("int").and_then(Value::as_f64) {
        vec![int]
    } else {
        Vec::new()
    };
    if gaps.is_empty() || gaps.iter().any(|gap| !gap.is_finite() || *gap < 0.0) {
        return -1.0;
    }
    gaps.into_iter().fold(f64::INFINITY, f64::min)
}

// The radius of the cutout's corners for windows rounded by `rounding` with a border `border` wide that stand `gap`
// (general:gaps_out) from the cutout's edges. The rule: rounding + gaps_out + border_size.
//
// Where HyperWM puts things (compositor: layout/space.rs, layout/target/window_target.rs and
// render/decorations/border_decoration.rs): the layout inserts the gaps into the work area, so a window's box starts
// exactly `gap` from the cutout's edge; the border is reserved inside that box (the surface is the box less the border
// on every side), and it is drawn around the surface with its outer corner rounded by `rounding + border`, the
// surface's own rounding being `rounding`. So the border does not take any of the gap: the window the user sees ends at
// its border's outer edge, `gap` from the cutout along the sides, and its corner has the radius `rounding + border`.
// A cutout corner of radius `gap + rounding + border` has the centre of that outer corner as its centre: the distance
// between the frame and the window is `gap` at the corners as along the sides. Without a border (border_size 0) this is
// rounding + gaps_out. Where the gaps differ the smallest counts, and the frame never covers a corner. -1 when any
// value is unknown.
pub fn cutout_radius(rounding: f64, border: f64, gap: f64) -> f64 {
    if rounding < 0.0 || border < 0.0 || gap < 0.0 {
        -1.0
    } else {
        rounding + border + gap
    }
}

#[cfg(test)]
mod tests {
    use super as decoration;
    use crate::test_util::assert_close;

    #[test]
    fn integer() {
        assert_close(
            decoration::integer(r#"{"option": "decoration:rounding", "int": 10, "set": true}"#),
            10.0,
        );
        assert_close(
            decoration::integer(r#"{"option": "general:border_size", "int": 0, "set": false}"#),
            0.0,
        );
        assert_close(
            decoration::integer(r#"{"option": "decoration:rounding", "float": 1.5}"#),
            -1.0,
        );
        assert_close(decoration::integer("no such option"), -1.0);
        assert_close(decoration::integer(""), -1.0);
    }

    #[test]
    fn gaps_out() {
        assert_close(
            decoration::gaps_out(
                r#"{"option": "general:gaps_out", "css": "10 10 10 10", "set": true}"#,
            ),
            10.0,
        );
        assert_close(
            decoration::gaps_out(r#"{"option": "general:gaps_out", "css": "20", "set": false}"#),
            20.0,
        );
        // The smallest side counts.
        assert_close(
            decoration::gaps_out(r#"{"option": "general:gaps_out", "css": "8 12 16 4"}"#),
            4.0,
        );
        assert_close(
            decoration::gaps_out(r#"{"option": "general:gaps_out", "int": 6}"#),
            6.0,
        );
        assert_close(
            decoration::gaps_out(r#"{"option": "general:gaps_out", "css": "a b"}"#),
            -1.0,
        );
        assert_close(decoration::gaps_out("{}"), -1.0);
        assert_close(decoration::gaps_out("not json"), -1.0);
    }

    // The frame is as far from a window's visible edge at the corners as along the sides: the cutout's corner and the
    // outer corner of the window's border have one centre.
    #[test]
    fn the_cutout_corner_is_concentric_with_the_windows_outer_corner() {
        for (rounding, border, gap) in [
            (10.0, 2.0, 10.0),
            (10.0, 0.0, 10.0),
            (0.0, 2.0, 6.0),
            (16.0, 3.0, 0.0),
            (12.0, 1.0, 24.0),
        ] {
            let cutout = decoration::cutout_radius(rounding, border, gap);
            // The window's box starts `gap` in from the cutout's edges; its outer (border) corner is rounded by
            // `rounding + border`, so the corner's centre stands that far in from the box's corner.
            let window_outer = rounding + border;
            let window_centre = gap + window_outer;
            // The cutout's corner has its centre `cutout` in from the cutout's corner.
            assert_close(cutout, window_centre);
            // The distance between the two arcs (same centre) is the gap.
            assert_close(cutout - window_outer, gap);
        }
        // The owner's formula, rounding + gaps_out, is the case of a window with no border.
        assert_close(decoration::cutout_radius(10.0, 0.0, 10.0), 10.0 + 10.0);
        // With a border it is that plus the border's width.
        assert_close(
            decoration::cutout_radius(10.0, 2.0, 10.0),
            10.0 + 10.0 + 2.0,
        );
    }

    #[test]
    fn cutout_radius() {
        // A 2 px border is drawn inside the gap, rounded by 12: the cutout's corner is 10 further out.
        assert_close(decoration::cutout_radius(10.0, 2.0, 10.0), 22.0);
        assert_close(decoration::cutout_radius(10.0, 0.0, 10.0), 20.0);
        // Square windows still get a corner as round as the gap, the outline of a square corner that far out.
        assert_close(decoration::cutout_radius(0.0, 0.0, 10.0), 10.0);
        assert_close(decoration::cutout_radius(10.0, 2.0, 0.0), 12.0);
        assert_close(decoration::cutout_radius(-1.0, 2.0, 10.0), -1.0);
        assert_close(decoration::cutout_radius(10.0, -1.0, 10.0), -1.0);
        assert_close(decoration::cutout_radius(10.0, 2.0, -1.0), -1.0);
    }
}
