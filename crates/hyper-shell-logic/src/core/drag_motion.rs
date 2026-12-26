// Ported from hyper-shell (Apache-2.0):
//   Core/js/dragMotion.js
//   Widgets/PressTracker.qml (the press state machine, below `PressTracker`)
// See LICENSES/Apache-2.0.txt.
//
// PORT: `decelerate` and `drop_duration` take their `factor` and `pxPerDp` (JS defaults 1) as plain numbers.
// PressTracker's three QML `Timer`s run on a virtual clock that the owner advances (`PressTracker::advance`), so the
// press logic is deterministic and testable; in the shell the owner feeds it the real elapsed time. Its signals are
// the `PressEvent`s it collects (`events`).

use crate::geometry::Point;

// The timing and motion of a long press and of an icon's drag and drop, after Launcher3 (AOSP android17-qpr2-release:
// CheckLongPressHelper, PopupContainerWithArrow's pre-drag, dragndrop/DragController, DragView and DragLayer,
// SpringLoadedDragController, Workspace and CellLayout, Folder and FolderIcon, ButtonDropTarget and DropTargetBar) and
// Android's View and ViewConfiguration. Times are ms, lengths dp unless a name says px.

// A long press: CheckLongPressHelper.DEFAULT_LONG_PRESS_TIMEOUT_FACTOR 0.75 x ViewConfiguration.getLongPressTimeout()
// 500 ms.
pub const LONG_PRESS_MS: f64 = 375.0;
// ViewConfiguration.TAP_TIMEOUT: a finger's press shows only after this in a scrolling container (View.onTouchEvent),
// and a tap released sooner shows it for PRESSED_STATE_DURATION (View.mUnsetPressedState).
pub const TAP_TIMEOUT_MS: f64 = 100.0;
pub const PRESSED_STATE_MS: f64 = 64.0;
// ViewConfiguration.TOUCH_SLOP.
pub const TOUCH_SLOP_DP: f64 = 8.0;
// The popup opened by a long press closes and the icon follows the finger once it has gone this far
// (dimens deep_shortcuts_start_drag_threshold, PopupContainerWithArrow.createPreDragCondition).
pub const PRE_DRAG_START_DP: f64 = 16.0;
// While the popup is up the lifted icon is this much larger than the icon (dimens pre_drag_view_scale).
pub const PRE_DRAG_GROW_DP: f64 = 6.0;
// DragView.VIEW_ZOOM_DURATION: the icon lifts, and settles back when the pre-drag ends.
pub const LIFT_MS: f64 = 150.0;
// DragLayer.animateViewIntoPosition: config_dropAnimMinDuration, config_dropAnimMaxDuration, config_dropAnimMaxDist.
pub const DROP_MIN_MS: f64 = 100.0;
pub const DROP_MAX_MS: f64 = 500.0;
pub const DROP_MAX_DIST_DP: f64 = 800.0;
// ButtonDropTarget: the icon shrinks into a button (DRAG_VIEW_DROP_DURATION) and fades over one it hovers
// (DRAG_VIEW_HOVER_OVER_OPACITY).
pub const BUTTON_DROP_MS: f64 = 285.0;
pub const BUTTON_HOVER_ALPHA: f64 = 0.65;
// DropTargetBar.DEFAULT_DRAG_FADE_DURATION, on the accelerate curve.
pub const BAR_FADE_MS: f64 = 175.0;
// CellLayout's drag outline: config_dragOutlineFadeTime, config_dragOutlineMaxAlpha 255 (of the outline's colour).
pub const OUTLINE_FADE_MS: f64 = 500.0;
// FolderIcon.DROP_IN_ANIMATION_DURATION: an icon dropped onto a folder shrinks into it.
pub const FOLDER_DROP_IN_MS: f64 = 400.0;
// SpringLoadedDragController: hovering the drop bar's desktop button over all apps for ENTER_SPRING_LOAD_HOVER_TIME
// closes all apps.
// ENTER_SPRING_LOAD_CANCEL_HOVER_TIME (Launcher3 cancels the drag when nothing is hovered that long) has no use here.
pub const SPRING_LOAD_HOVER_MS: f64 = 500.0;
pub const SPRING_LOAD_CANCEL_MS: f64 = 950.0;
// Workspace.REORDER_TIMEOUT before an occupant moves out of the way, CellLayout.REORDER_ANIMATION_DURATION its move.
pub const REORDER_TIMEOUT_MS: f64 = 650.0;
pub const REORDER_ANIMATION_MS: f64 = 150.0;
// Folder.ON_EXIT_CLOSE_DELAY: an open folder closes once the dragged icon has been out of it this long; Folder's
// REORDER_DELAY before its items make room.
pub const FOLDER_EXIT_MS: f64 = 400.0;
pub const FOLDER_REORDER_MS: f64 = 250.0;
// LauncherAnimUtils.SPRING_LOADED_EXIT_DELAY: the desktop shown during a drag stays this long after the drop.
pub const SPRING_LOADED_EXIT_MS: f64 = 500.0;

// DecelerateInterpolator(factor): 1 − (1 − t)^(2·factor); Interpolators.DECELERATE_1_5 is factor 1.5.
pub fn decelerate(t: f64, factor: f64) -> f64 {
    let clamped = 0.0_f64.max(1.0_f64.min(t));
    1.0 - (1.0 - clamped).powf(2.0 * factor)
}

// DragLayer.animateViewIntoPosition: the drop animation's duration for a distance in px: within config_dropAnimMaxDist
// DROP_MAX_MS × DECELERATE_1_5(d / maxDist), never under DROP_MIN_MS; beyond it DROP_MAX_MS.
pub fn drop_duration(distance_px: f64, px_per_dp: f64) -> f64 {
    let max_dist = DROP_MAX_DIST_DP * px_per_dp;
    let distance = distance_px.max(0.0);
    if distance >= max_dist {
        return DROP_MAX_MS;
    }
    crate::js::round(DROP_MIN_MS.max(DROP_MAX_MS * decelerate(distance / max_dist, 1.5)))
}

// DragController.mDistanceSinceScroll: the path the finger has gone since the press.
pub fn add_distance(distance: f64, last_x: f64, last_y: f64, x: f64, y: f64) -> f64 {
    distance + (x - last_x).hypot(y - last_y)
}

// Whether the pre-drag (the popup up, the icon lifted) becomes a drag.
pub fn starts_drag(distance_px: f64, px_per_dp: f64) -> bool {
    distance_px > PRE_DRAG_START_DP * px_per_dp
}

/// What a `PressTracker` signals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PressEvent {
    /// `pressedAt(x, y)`
    PressedAt(f64, f64),
    /// A finger rested `long_press_ms` within the slop (fingers only).
    LongPress(f64, f64),
    /// Released within the slop before any long press.
    Tap(f64, f64),
    /// `moved(x, y, t)`
    Moved(f64, f64, f64),
    /// `released(x, y, t)`
    Released(f64, f64, f64),
    Cancelled,
}

// One press on an icon, from down to up, as Android's View and Launcher3's CheckLongPressHelper follow it (AOSP
// frameworks/base View.onTouchEvent, Launcher3 src/com/android/launcher3/CheckLongPressHelper.java): a finger's press
// shows only once it has rested TAP_TIMEOUT (100 ms; held), a pointer's at once; a finger resting 0.75 × 500 ms is a
// long press (a pointer's long press does nothing, as in Android); a move past the touch slop ends both (the finger
// scrolls or drags instead); a release within the slop before the long press is a tap, and a finger's tap that never
// showed its press shows it for PRESSED_STATE_DURATION (64 ms; pressShown), as View does so that a tap is seen.
//
// The surface that owns the icons feeds it (press, move, release, cancel) from its window-level pointer and from the
// dev player alike, so a real and a played finger run the same code; positions in any one coordinate system (the
// surface's, usually the screen's logical px), times in ms.
#[derive(Debug, Clone)]
pub struct PressTracker {
    /// ViewConfiguration.TOUCH_SLOP in px: set it to profile.dp(8).
    pub slop: f64,
    pub long_press_ms: f64,
    pub tap_timeout_ms: f64,
    pub pressed_state_ms: f64,
    pressed: bool,
    held: bool,
    flashing: bool,
    touch: bool,
    long_pressed: bool,
    beyond_slop: bool,
    press_position: Point,
    // The virtual clock and the deadlines of the three timers.
    now: f64,
    tap_timeout: Option<f64>,
    long_press_timer: Option<f64>,
    flash: Option<f64>,
    events: Vec<PressEvent>,
}

impl Default for PressTracker {
    fn default() -> Self {
        Self {
            slop: 8.0,
            long_press_ms: LONG_PRESS_MS,
            tap_timeout_ms: TAP_TIMEOUT_MS,
            pressed_state_ms: PRESSED_STATE_MS,
            pressed: false,
            held: false,
            flashing: false,
            touch: false,
            long_pressed: false,
            beyond_slop: false,
            press_position: Point::default(),
            now: 0.0,
            tap_timeout: None,
            long_press_timer: None,
            flash: None,
            events: Vec::new(),
        }
    }
}

impl PressTracker {
    pub fn new(slop: f64) -> Self {
        Self {
            slop,
            ..Self::default()
        }
    }

    /// Down and not yet up or cancelled.
    pub fn pressed(&self) -> bool {
        self.pressed
    }

    /// The press may show: a finger's once it has rested tapTimeoutMs within the slop, a pointer's at once; false once
    /// the point has gone past the slop.
    pub fn held(&self) -> bool {
        self.held
    }

    /// What an icon shows as pressed (FastBitmapDrawable.isPressed): held while pressed, and the short flash after a
    /// finger's quick tap.
    pub fn press_shown(&self) -> bool {
        (self.pressed && self.held) || self.flashing
    }

    pub fn touch(&self) -> bool {
        self.touch
    }

    pub fn press_position(&self) -> Point {
        self.press_position
    }

    /// The long press fired during this press (its release is no tap).
    pub fn long_pressed(&self) -> bool {
        self.long_pressed
    }

    /// The point has gone past the slop during this press.
    pub fn beyond_slop(&self) -> bool {
        self.beyond_slop
    }

    /// The signals so far, in order.
    pub fn events(&self) -> &[PressEvent] {
        &self.events
    }

    pub fn press(&mut self, x: f64, y: f64, _t: f64, is_touch: bool) {
        self.pressed = true;
        self.touch = is_touch;
        self.press_position = Point { x, y };
        self.beyond_slop = false;
        self.long_pressed = false;
        self.flashing = false;
        self.held = !self.touch;
        self.flash = None;
        if self.touch {
            self.tap_timeout = Some(self.now + self.tap_timeout_ms);
            self.long_press_timer = Some(self.now + self.long_press_ms);
        } else {
            self.tap_timeout = None;
            self.long_press_timer = None;
        }
        self.events.push(PressEvent::PressedAt(x, y));
    }

    // CheckLongPressHelper.onTouchEvent: past the slop the long press is off, and so is the press's look.
    pub fn move_to(&mut self, x: f64, y: f64, t: f64) {
        if !self.pressed {
            return;
        }
        if !self.beyond_slop
            && (x - self.press_position.x).hypot(y - self.press_position.y) > self.slop
        {
            self.beyond_slop = true;
            self.held = false;
            self.tap_timeout = None;
            self.long_press_timer = None;
        }
        self.events.push(PressEvent::Moved(x, y, t));
    }

    pub fn release(&mut self, x: f64, y: f64, t: f64) {
        if !self.pressed {
            return;
        }
        self.move_to(x, y, t);
        let was_tap = !self.beyond_slop && !self.long_pressed;
        let showed_press = self.held;
        self.pressed = false;
        self.held = false;
        self.tap_timeout = None;
        self.long_press_timer = None;
        if was_tap && self.touch && !showed_press {
            self.flashing = true;
            self.flash = Some(self.now + self.pressed_state_ms);
        }
        if was_tap {
            self.events.push(PressEvent::Tap(x, y));
        }
        self.events.push(PressEvent::Released(x, y, t));
    }

    pub fn cancel(&mut self) {
        let was = self.pressed;
        self.pressed = false;
        self.held = false;
        self.flashing = false;
        self.tap_timeout = None;
        self.long_press_timer = None;
        self.flash = None;
        if was {
            self.events.push(PressEvent::Cancelled);
        }
    }

    /// Lets `ms` pass: the timers whose time comes fire, in order.
    pub fn advance(&mut self, ms: f64) {
        let end = self.now + ms;
        loop {
            let next = [self.tap_timeout, self.long_press_timer, self.flash]
                .into_iter()
                .flatten()
                .filter(|deadline| *deadline <= end)
                .fold(f64::INFINITY, f64::min);
            if !next.is_finite() {
                break;
            }
            self.now = next;
            if self.tap_timeout == Some(next) {
                self.tap_timeout = None;
                if self.pressed && !self.beyond_slop {
                    self.held = true;
                }
            }
            if self.long_press_timer == Some(next) {
                self.long_press_timer = None;
                if self.pressed && !self.beyond_slop && self.touch {
                    self.long_pressed = true;
                    self.events.push(PressEvent::LongPress(
                        self.press_position.x,
                        self.press_position.y,
                    ));
                }
            }
            if self.flash == Some(next) {
                self.flash = None;
                self.flashing = false;
            }
        }
        self.now = end;
    }

    /// QtTest's `tryVerify(condition, timeout)` on the virtual clock: lets time pass in steps of 1 ms until the
    /// condition holds or `timeout` ms have passed; whether it holds.
    pub fn advance_until(&mut self, timeout: f64, condition: impl Fn(&Self) -> bool) -> bool {
        let mut waited = 0.0;
        while !condition(self) {
            if waited >= timeout {
                return false;
            }
            self.advance(1.0);
            waited += 1.0;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super as drag_motion;
    use super::{PressEvent, PressTracker};
    use crate::test_util::assert_close;

    // The recorder of the QML test: "long", "tap", "released" and "cancelled" only.
    fn events(tracker: &PressTracker) -> Vec<&'static str> {
        tracker
            .events()
            .iter()
            .filter_map(|event| match event {
                PressEvent::LongPress(..) => Some("long"),
                PressEvent::Tap(..) => Some("tap"),
                PressEvent::Released(..) => Some("released"),
                PressEvent::Cancelled => Some("cancelled"),
                _ => None,
            })
            .collect()
    }

    // The QML test keeps one tracker for every test, with a slop of 8.
    fn tracker() -> PressTracker {
        PressTracker::new(8.0)
    }

    #[test]
    fn constants() {
        assert_close(drag_motion::LONG_PRESS_MS, 0.75 * 500.0);
        assert_close(drag_motion::TAP_TIMEOUT_MS, 100.0);
        assert_close(drag_motion::REORDER_TIMEOUT_MS, 650.0);
        assert_close(drag_motion::SPRING_LOAD_HOVER_MS, 500.0);
    }

    #[test]
    fn starts_drag_past_sixteen_dp() {
        assert!(!drag_motion::starts_drag(16.0, 1.0));
        assert!(drag_motion::starts_drag(16.5, 1.0));
        assert!(
            !drag_motion::starts_drag(31.0, 2.0),
            "16 dp at 2 px per dp is 32 px"
        );
        assert!(drag_motion::starts_drag(33.0, 2.0));
    }

    #[test]
    fn decelerate() {
        assert_close(drag_motion::decelerate(0.0, 1.5), 0.0);
        assert_close(drag_motion::decelerate(1.0, 1.5), 1.0);
        assert_close(drag_motion::decelerate(0.5, 1.5), 1.0 - 0.5_f64.powi(3));
        assert_close(drag_motion::decelerate(0.5, 1.0), 0.75);
        assert_close(drag_motion::decelerate(2.0, 1.0), 1.0);
    }

    #[test]
    fn drop_duration() {
        assert_close(
            drag_motion::drop_duration(0.0, 1.0),
            drag_motion::DROP_MIN_MS,
        );
        assert_close(
            drag_motion::drop_duration(800.0, 1.0),
            drag_motion::DROP_MAX_MS,
        );
        assert_close(
            drag_motion::drop_duration(5000.0, 1.0),
            drag_motion::DROP_MAX_MS,
        );
        assert_close(
            drag_motion::drop_duration(400.0, 1.0),
            crate::js::round(500.0 * (1.0 - 0.5_f64.powi(3))),
        );
        assert_close(
            drag_motion::drop_duration(800.0, 2.0),
            drag_motion::drop_duration(400.0, 1.0),
        );
        assert!(
            drag_motion::drop_duration(200.0, 1.0) < drag_motion::drop_duration(300.0, 1.0),
            "longer ways take longer"
        );
    }

    #[test]
    fn add_distance() {
        assert_close(drag_motion::add_distance(10.0, 0.0, 0.0, 3.0, 4.0), 15.0);
    }

    #[test]
    fn finger_press_shows_after_the_tap_timeout() {
        let mut tracker = tracker();
        tracker.press(10.0, 10.0, 0.0, true);
        assert!(tracker.pressed());
        assert!(!tracker.held(), "not at once");
        assert!(!tracker.press_shown());
        assert!(tracker.advance_until(300.0, PressTracker::held));
        assert!(tracker.press_shown());
        tracker.release(10.0, 10.0, 0.0);
        assert_eq!(events(&tracker), ["tap", "released"]);
        assert!(!tracker.press_shown());
    }

    #[test]
    fn pointer_press_shows_at_once() {
        let mut tracker = tracker();
        tracker.press(10.0, 10.0, 0.0, false);
        assert!(tracker.held());
        tracker.advance(450.0);
        assert_eq!(
            events(&tracker),
            Vec::<&str>::new(),
            "a pointer has no long press"
        );
        tracker.release(10.0, 10.0, 0.0);
        assert_eq!(events(&tracker), ["tap", "released"]);
    }

    #[test]
    fn quick_tap_flashes_its_press() {
        let mut tracker = tracker();
        tracker.press(10.0, 10.0, 0.0, true);
        tracker.release(11.0, 10.0, 0.0);
        assert!(
            tracker.press_shown(),
            "a tap before the timeout still shows"
        );
        assert!(tracker.advance_until(300.0, |tracker| !tracker.press_shown()));
    }

    #[test]
    fn move_beyond_the_slop_ends_press_and_long_press() {
        let mut tracker = tracker();
        tracker.press(10.0, 10.0, 0.0, true);
        tracker.move_to(15.0, 10.0, 0.0);
        assert!(!tracker.beyond_slop(), "within 8 px");
        tracker.move_to(30.0, 10.0, 0.0);
        assert!(tracker.beyond_slop());
        tracker.advance(450.0);
        assert!(!tracker.held());
        assert!(!tracker.long_pressed());
        tracker.release(30.0, 10.0, 0.0);
        assert_eq!(events(&tracker), ["released"], "no tap either");
    }

    #[test]
    fn long_press_after_three_seventy_five_ms() {
        let mut tracker = tracker();
        tracker.press(10.0, 10.0, 0.0, true);
        tracker.advance(250.0);
        assert!(!tracker.long_pressed());
        assert!(tracker.advance_until(400.0, PressTracker::long_pressed));
        assert_eq!(events(&tracker), ["long"]);
        tracker.release(10.0, 10.0, 0.0);
        assert_eq!(
            events(&tracker),
            ["long", "released"],
            "a long press's release is no tap"
        );
    }

    #[test]
    fn cancel() {
        let mut tracker = tracker();
        tracker.press(10.0, 10.0, 0.0, true);
        tracker.cancel();
        assert!(!tracker.pressed());
        assert_eq!(events(&tracker), ["cancelled"]);
        tracker.cancel();
        assert_eq!(events(&tracker), ["cancelled"], "once");
    }
}
