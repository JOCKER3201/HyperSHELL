// hyper-shell, no QML counterpart: the Windows section of the Appearance page (docs/SETTINGS.md section 5.1): the few
// settings that shape how windows look. Every other HyperWM option (shadows, blur, opacity, the other border options)
// is set in the Lua files only; the border and shadow colours follow the colour theme, which the shell sets while the
// user's own files do not.
//
// Owner: settings-system.

use super::gap_row::gap_row;
use crate::controls::{ControlKind, Unit};
use crate::page::{RowSpec, SectionSpec};

/// HyperWM's gap between neighbouring windows (`general:gaps_in`).
pub const GAPS_IN_KEY: &str = "general.gaps_in";
/// HyperWM's gap between windows and the screen edges (`general:gaps_out`).
pub const GAPS_OUT_KEY: &str = "general.gaps_out";
/// HyperWM's border width (`general:border_size`).
pub const BORDER_SIZE_KEY: &str = "general.border_size";
/// HyperWM's one corner radius (`decoration:rounding`); the shell follows it for its own corners.
pub const ROUNDING_KEY: &str = "decoration.rounding";
/// The multiplier of the thickness of the shell's frame around the screens.
pub const FRAME_SCALE_KEY: &str = "/org/hyperde/shell/frame-scale";

/// The HyperWM keys of this section.
pub const HYPERWM_KEYS: [&str; 4] = [GAPS_IN_KEY, GAPS_OUT_KEY, BORDER_SIZE_KEY, ROUNDING_KEY];

/// The section.
pub fn section() -> SectionSpec {
    SectionSpec::new(
        "Windows",
        vec![
            gap_row(GAPS_IN_KEY, "Inner gaps")
                .summary("Space between neighbouring windows: top, right, bottom, left")
                .icon("space_bar")
                .keywords(&["gaps", "spacing", "margin"])
                .unit(Unit::Px),
            gap_row(GAPS_OUT_KEY, "Outer gaps")
                .summary("Space between windows and the screen edges: top, right, bottom, left")
                .icon("fit_screen")
                .keywords(&["gaps", "spacing", "margin"])
                .unit(Unit::Px),
            RowSpec::key(BORDER_SIZE_KEY, "Border thickness")
                .summary("The width of the line around windows. Its colours follow the colour theme.")
                .icon("border_outer")
                .keywords(&["border", "outline"])
                .unit(Unit::Px),
            RowSpec::key(ROUNDING_KEY, "Corner rounding")
                .summary("How much corners are rounded. Windows, borders, shadows and the shell's own surfaces follow this one setting.")
                .icon("rounded_corner")
                .keywords(&["corner radius", "round", "rounded corners", "radius"])
                .unit(Unit::Px),
            RowSpec::key(FRAME_SCALE_KEY, "Frame size")
                .summary("The thickness of the frame around the screens, relative to its default.")
                .icon("crop_free")
                .keywords(&["frame", "thickness"])
                .control(ControlKind::slider(0.5, 2.0, 0.05, Unit::Factor)),
        ],
    )
}
