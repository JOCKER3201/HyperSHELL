// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Brightness.qml
// See LICENSES/Apache-2.0.txt.
//
// The screen's backlight for the shade's slider. Without one, `available` stays false and the shade hides its
// brightness slider.
//
// PORT: brightnessctl (`-m -c backlight info`, `set P%`) is the `Backlight` adapter (services/backlight.rs): `set P%`
// with `P = max(1, round(pending · 100))` writes `round(P · max / 100)` (brightnessctl's percent of the maximum); the
// 50 ms throttle stays. The reader's `onStreamFinished` is the adapter's `refresh()` (which reads the file at once)
// followed by the reading it gives, taken unless a change is pending or being throttled, as the QML takes the parsed
// fraction. The writer's `running` guard
// and its `onExited: send()` are the adapter's merging of writes asked while one is under way.
//
// Owner: p2-shade.

use std::rc::Rc;
use std::time::Duration;

use hypertk::{Memo, Prop, Timer};

use crate::context::Shell;
use crate::services::backlight::Backlight;

/// The throttle of the slider's writes, ms (`throttle`).
const THROTTLE_MS: u64 = 50;

/// The screen's backlight for the shade's slider; without one, `available` stays false and the slider hides.
pub struct Brightness {
    /// `available`.
    pub available: Memo<bool>,
    /// `value`: 0 to 1.
    pub value: Prop<f64>,
    /// `device`.
    #[allow(
        dead_code,
        reason = "Brightness.qml's member (brightnessctl's --device); the adapter writes its own device"
    )]
    pub device: Memo<String>,
    /// `pending`: -1 for none.
    pub pending: Prop<f64>,
    backlight: Rc<Backlight>,
    throttle: Timer,
}

impl Brightness {
    /// Reads once at once (`Component.onCompleted: refresh()`).
    pub fn new(shell: &Shell) -> Rc<Brightness> {
        let backlight = shell.services.backlight.clone();
        let available = {
            let backlight = backlight.clone();
            Memo::new(move || backlight.available())
        };
        let device = {
            let backlight = backlight.clone();
            Memo::new(move || backlight.device.get())
        };
        let throttle = Timer::new();
        throttle.interval.set(Duration::from_millis(THROTTLE_MS));
        let brightness = Rc::new(Brightness {
            available,
            value: Prop::new(0.0),
            device,
            pending: Prop::new(-1.0),
            backlight,
            throttle,
        });
        {
            let weak = Rc::downgrade(&brightness);
            brightness
                .throttle
                .triggered
                .connect(move |()| {
                    if let Some(brightness) = weak.upgrade() {
                        brightness.send();
                    }
                })
                .detach();
        }
        brightness.refresh();
        brightness
    }

    /// `refresh()`.
    pub fn refresh(&self) {
        self.backlight.refresh();
        self.take_reading();
    }

    /// `set(fraction)`: at most every 50 ms while a slider moves.
    pub fn set(&self, fraction: f64) {
        self.value.set(fraction.clamp(0.0, 1.0));
        self.pending.set(self.value.get_untracked());
        if !self.throttle.running.get_untracked() {
            self.throttle.start();
        }
    }

    /// `send()`.
    pub fn send(&self) {
        let pending = self.pending.get_untracked();
        if pending < 0.0 {
            return;
        }
        // Never quite dark: 1 % at least, as Android keeps a minimum brightness.
        let percent = hyper_shell_logic::js::round(pending * 100.0).max(1.0);
        self.pending.set(-1.0);
        let max = self.backlight.max.get_untracked();
        let raw = hyper_shell_logic::js::round(percent * max / 100.0).max(0.0);
        self.backlight.set_raw(raw as u32);
    }

    /// The reader's `onStreamFinished`: the fraction read, unless a change is pending or being throttled.
    fn take_reading(&self) {
        let Some(fraction) = self.backlight.fraction_untracked() else {
            return;
        };
        if self.pending.get_untracked() < 0.0 && !self.throttle.running.get_untracked() {
            self.value.set(fraction);
        }
    }
}

/// The adapter's reading without tracking it.
trait FractionUntracked {
    fn fraction_untracked(&self) -> Option<f64>;
}

impl FractionUntracked for Backlight {
    fn fraction_untracked(&self) -> Option<f64> {
        hypertk::untracked(|| self.fraction())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hypertk::core::EventLoop;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    fn run_for(event_loop: &EventLoop, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < deadline {
            event_loop
                .dispatch(Some(Duration::from_millis(5)))
                .expect("the loop");
        }
    }

    fn fixture() -> (EventLoop, Shell, Rc<Brightness>) {
        let event_loop = EventLoop::new().expect("an event loop");
        let shell = ShellContext::headless(HeadlessOptions::default());
        let backlight = &shell.services.backlight;
        backlight.device.set("intel_backlight".to_owned());
        backlight.max.set(1000.0);
        backlight.raw.set(Some(400.0));
        let brightness = Brightness::new(&shell);
        let _ = shell.services.backlight.recorded();
        (event_loop, shell, brightness)
    }

    #[test]
    fn without_a_backlight_it_is_not_available() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let brightness = Brightness::new(&shell);
        assert!(!brightness.available.get());
        assert_eq!(brightness.value.get(), 0.0);
        assert_eq!(brightness.device.get(), "");
    }

    #[test]
    fn the_reading_at_start_and_at_each_refresh() {
        let (_event_loop, shell, brightness) = fixture();
        assert!(brightness.available.get());
        assert_eq!(brightness.device.get(), "intel_backlight");
        assert_eq!(brightness.value.get(), 0.4);
        // Changed elsewhere (the OSD's keys): the slider takes it when the shade opens again (refresh).
        shell.services.backlight.raw.set(Some(750.0));
        assert_eq!(brightness.value.get(), 0.4, "not before a refresh");
        brightness.refresh();
        assert_eq!(brightness.value.get(), 0.75);
    }

    #[test]
    fn writes_are_throttled_to_one_each_50_ms_with_a_one_percent_minimum() {
        let (event_loop, shell, brightness) = fixture();
        brightness.set(0.5);
        brightness.set(0.25);
        assert_eq!(brightness.value.get(), 0.25);
        assert_eq!(brightness.pending.get(), 0.25);
        assert!(
            shell.services.backlight.recorded().is_empty(),
            "nothing before the throttle ends"
        );
        run_for(&event_loop, 120);
        // 25 % of 1000.
        assert_eq!(shell.services.backlight.recorded(), ["set 250"]);
        assert_eq!(brightness.pending.get(), -1.0);
        // Never quite dark: 0.2 % is sent as 1 % (10 of 1000); the slider shows what it asked.
        brightness.set(0.002);
        run_for(&event_loop, 120);
        assert_eq!(shell.services.backlight.recorded(), ["set 10"]);
        assert_eq!(brightness.value.get(), 0.002);
        // Out of range: clamped.
        brightness.set(1.7);
        assert_eq!(brightness.value.get(), 1.0);
        run_for(&event_loop, 120);
        assert_eq!(shell.services.backlight.recorded(), ["set 1000"]);
    }

    #[test]
    fn a_reading_during_a_pending_change_does_not_move_the_slider() {
        let (_event_loop, shell, brightness) = fixture();
        brightness.set(0.9);
        shell.services.backlight.raw.set(Some(100.0));
        brightness.refresh();
        assert_eq!(brightness.value.get(), 0.9, "the pending change wins");
    }

    #[test]
    fn brightnessctl_rounds_the_percent_of_the_maximum() {
        let (event_loop, shell, brightness) = fixture();
        shell.services.backlight.max.set(255.0);
        // round(0.333 × 100) = 33 %; round(33 × 255 / 100) = round(84.15) = 84.
        brightness.set(0.333);
        run_for(&event_loop, 120);
        assert_eq!(shell.services.backlight.recorded(), ["set 84"]);
    }
}
