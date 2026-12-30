// hyper-shell, no QML counterpart: the size every close button (a cross) of the shell has.

//! The size of the shell's close buttons: a circle of [`CLOSE_BUTTON_DP`] with a cross of [`CLOSE_ICON_DP`], whatever
//! the input devices. A notification's dismiss button, the app drawer's search field's clear button and a printer
//! job's cancel button all take it, so that every cross in the shell reads the same. They stay circles whatever HyperWM's rounding is (the one exception
//! to the rule of `hypertk::shape`).

/// A close button's diameter, dp.
pub const CLOSE_BUTTON_DP: f64 = 36.0;
/// A close button's cross, dp.
pub const CLOSE_ICON_DP: f64 = 27.0;
/// The Material Symbols name of the cross.
pub const CLOSE_ICON: &str = "close";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cross_fits_in_its_circle() {
        assert_eq!(CLOSE_BUTTON_DP, 36.0);
        assert_eq!(CLOSE_ICON_DP, 27.0);
        const { assert!(CLOSE_ICON_DP < CLOSE_BUTTON_DP) };
    }
}
