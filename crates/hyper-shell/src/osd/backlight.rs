// Ported from hyper-shell (Apache-2.0):
//   Modules/Osd/Backlight.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: brightnessctl and the FileView on actual_brightness are the `Backlight` adapter (services/backlight.rs):
// `request` writes `round(percent · max / 100)` of `backlightModel.setArgument(value, minimum)`'s percent, merging
// requests that come faster than a write is done (the adapter's `set_raw` merges); `level` follows the adapter's
// reading.
//
// Owner: p2-osd-power-tray-dialogs.

use std::rc::Rc;

use hyper_shell_logic::js;
use hyper_shell_logic::osd::backlight_model;
use hypertk::{Memo, Prop, Subscription};

use crate::context::Shell;
use crate::services::backlight::Backlight as BacklightAdapter;

/// `minimum`: the level stays above this on a request (a black screen cannot be brought back with a pointer).
pub const MINIMUM: f64 = 0.01;

/// The screen's backlight for the OSD.
pub struct Backlight {
    /// `device`: "" until one is found.
    pub device: Memo<String>,
    /// `available`.
    pub available: Memo<bool>,
    /// `maxRaw`.
    pub max_raw: Memo<f64>,
    /// `level`: 0 to 1; NaN until the first reading.
    pub level: Prop<f64>,
    adapter: Rc<BacklightAdapter>,
    /// `actual_brightness / max_brightness` as the adapter reads it (kept: its change is `readLevel()`).
    _fraction: Memo<Option<f64>>,
    _reading: Subscription,
    _readings: Subscription,
}

impl Backlight {
    pub fn new(shell: &Shell) -> Rc<Backlight> {
        let adapter = shell.services.backlight.clone();
        let device = {
            let adapter = adapter.clone();
            Memo::new(move || adapter.device.get())
        };
        let available = {
            let device = device.clone();
            Memo::new(move || device.with(|device| !device.is_empty()))
        };
        let max_raw = {
            let adapter = adapter.clone();
            Memo::new(move || adapter.max.get())
        };
        // `readLevel()`: each reading of actual_brightness (the FileView's `onLoaded`) sets the level.
        let level = Prop::new(adapter.fraction().unwrap_or(f64::NAN));
        let fraction = {
            let adapter = adapter.clone();
            Memo::new(move || adapter.fraction())
        };
        let reading = {
            let level = level.clone();
            fraction.on_change(move |fraction| {
                if let Some(fraction) = fraction {
                    level.set(*fraction);
                }
            })
        };
        // A reading that finds the value unchanged sets the level too (the FileView's `onLoaded` after a write): a
        // request between two of the device's steps shows the step it got, and the next key steps from there.
        let readings = {
            let (level, fraction) = (level.clone(), fraction.clone());
            adapter.readings.connect(move |()| {
                if let Some(fraction) = fraction.get_untracked() {
                    level.set(fraction);
                }
            })
        };
        Rc::new(Backlight {
            device,
            available,
            max_raw,
            level,
            adapter,
            _fraction: fraction,
            _reading: reading,
            _readings: readings,
        })
    }

    /// `request(value)`: 0 to 1.
    pub fn request(&self, value: f64) {
        if !self.available.get_untracked() {
            return;
        }
        self.level.set(MINIMUM.max(1.0_f64.min(value)));
        let raw = raw_for(value, self.max_raw.get_untracked());
        self.adapter.set_raw(raw);
    }
}

/// The raw brightness brightnessctl writes for `set N%` with `backlightModel.setArgument(value, MINIMUM)`'s percent:
/// `round(N · max / 100)`.
pub fn raw_for(value: f64, max: f64) -> u32 {
    let argument = backlight_model::set_argument(value, Some(MINIMUM));
    let percent = js::string_to_number(argument.trim_end_matches('%'));
    js::round(percent * max / 100.0).clamp(0.0, f64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn raw_values_of_requests() {
        // setArgument(0.5) = "50%": 50 · 9600 / 100.
        assert_eq!(raw_for(0.5, 9600.0), 4800);
        // Never below 1 % (MINIMUM): "1%" of 255 = 2.55 → 3.
        assert_eq!(raw_for(0.0, 255.0), 3);
        assert_eq!(raw_for(-1.0, 255.0), 3);
        // Above 1: 100 %.
        assert_eq!(raw_for(1.7, 120000.0), 120000);
        // A whole percent: 0.333 → "33%" of 1000.
        assert_eq!(raw_for(0.333, 1000.0), 330);
        // NaN: the minimum.
        assert_eq!(raw_for(f64::NAN, 1000.0), 10);
    }

    #[test]
    fn follows_the_adapter_and_requests() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let backlight = Backlight::new(&shell);
        assert!(!backlight.available.get());
        assert!(backlight.level.get().is_nan());
        // Without a device a request does nothing.
        backlight.request(0.5);
        assert!(shell.services.backlight.recorded().is_empty());
        let adapter = &shell.services.backlight;
        adapter.max.set(1000.0);
        adapter.device.set("intel_backlight".into());
        adapter.raw.set(Some(400.0));
        assert!(backlight.available.get());
        assert_eq!(backlight.device.get(), "intel_backlight");
        assert_eq!(backlight.max_raw.get(), 1000.0);
        assert_eq!(backlight.level.get(), 0.4);
        backlight.request(0.55);
        assert_eq!(backlight.level.get(), 0.55);
        assert_eq!(adapter.recorded(), ["set 550"]);
        // The level stays above the minimum.
        backlight.request(0.0);
        assert_eq!(backlight.level.get(), MINIMUM);
        assert_eq!(adapter.recorded(), ["set 10"]);
        // A reading from elsewhere (the keys of a laptop).
        adapter.raw.set(Some(800.0));
        assert_eq!(backlight.level.get(), 0.8);
    }

    /// Backlight.qml's FileView sets the level from every reading (`onLoaded`), also when the value read back after a
    /// write is the one before: on a device of few steps the level is the step the device took, not the request.
    #[test]
    fn a_reading_of_an_unchanged_value_sets_the_level() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let backlight = Backlight::new(&shell);
        let adapter = &shell.services.backlight;
        adapter.max.set(10.0);
        adapter.device.set("acpi_video0".into());
        adapter.raw.set(Some(6.0));
        assert_eq!(backlight.level.get(), 0.6);
        // "55%" of 10 is 5.5, written as 6: the device stays at 6.
        backlight.request(0.55);
        assert_eq!(adapter.recorded(), ["set 6"]);
        assert_eq!(backlight.level.get(), 0.55);
        // The write is read back: 6 again.
        adapter.raw.set(Some(6.0));
        adapter.readings.emit(());
        assert_eq!(backlight.level.get(), 0.6);
    }
}
