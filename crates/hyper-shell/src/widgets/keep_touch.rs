// Ported from hyper-shell (Apache-2.0):
//   Widgets/KeepTouch.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the watching `PointHandler` is HyperTK's passive `PointHandler` (fingers and pens); its `pressed` signal is the
// QML's `onActiveChanged` with `active` true. HyperTK's passive handlers see every press under them whatever their
// place in the window, so "last in its window" only keeps the item over the others, as the QML does.
//
// Owner: next-frame-dock (docs/NEXT-PORT.md).

use std::rc::Rc;

use hypertk::input::DeviceSet;
use hypertk::{Item, PointHandler, Subscription};

use crate::services::hyprland::{CANCEL_LONG_PRESS_DISPATCH, HyprlandState};

/// Keeps HyperDE's Hyprland from turning a finger that rests half a second into a right click, which cancels the touch:
/// on every touch press in the item it fills it asks the compositor to keep this touch (`hl.dsp.cancel_long_press`), so
/// that a slow drag, a slider held before it moves or the shell's own long press still have the finger. Make it last
/// in its window, above everything: it only watches, and the press goes on to what lies below.
pub struct KeepTouch {
    /// The item, filling the parent it was made for.
    #[allow(
        dead_code,
        reason = "KeepTouch.qml's item: its windows only keep it (the parent holds it as a child); the tests read it"
    )]
    pub item: Item,
    /// The watching handler, kept as long as the item.
    _pointer: PointHandler,
    _pressed: Subscription,
}

impl KeepTouch {
    /// A `KeepTouch` added to `parent` as its last child, filling it.
    pub fn new(parent: &Item, hyprland: &Rc<HyprlandState>) -> KeepTouch {
        let item = Item::new();
        item.set_debug_name("KeepTouch");
        parent.add_child(&item);
        item.anchors().fill(Some(parent));
        let pointer = PointHandler::new(&item);
        pointer.accepted_devices.set(DeviceSet::TOUCH);
        let hyprland = Rc::downgrade(hyprland);
        let pressed = pointer.pressed.connect(move |_| {
            if let Some(hyprland) = hyprland.upgrade() {
                hyprland.dispatch(CANCEL_LONG_PRESS_DISPATCH);
            }
        });
        KeepTouch {
            item,
            _pointer: pointer,
            _pressed: pressed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::Item;
    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::KeepTouch;
    use crate::services::hyprland::{CANCEL_LONG_PRESS_DISPATCH, HyprlandState};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn a_touch_press_keeps_the_finger_and_goes_on_below() {
        let window = HeadlessWindow::new(Size::new(300.0, 300.0));
        let root = window.content_item();
        // What lies below: an item with a tap handler, which still gets the press.
        let below = Item::new();
        root.add_child(&below);
        below.width.set(300.0);
        below.height.set(300.0);
        let tap = hypertk::TapHandler::new(&below);
        let taps = std::rc::Rc::new(std::cell::Cell::new(0));
        {
            let taps = taps.clone();
            tap.tapped
                .connect(move |_| taps.set(taps.get() + 1))
                .detach();
        }
        let hyprland = HyprlandState::headless();
        let keep = KeepTouch::new(&root, &hyprland);
        window.frame(ms(16));
        assert_eq!(keep.item.width.get(), 300.0, "it fills its parent");
        assert_eq!(keep.item.height.get(), 300.0);
        let at = Point::new(150.0, 150.0);
        // A finger's press: one dispatch; the tap below happens all the same.
        window.motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1000));
        assert_eq!(hyprland.dispatched(), [CANCEL_LONG_PRESS_DISPATCH]);
        window.motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1050));
        assert_eq!(taps.get(), 1);
        assert_eq!(hyprland.dispatched().len(), 1, "one per press");
        // A pen's press too.
        window.motion(MotionAction::Down, DeviceClass::Stylus, at, ms(2000));
        window.motion(MotionAction::Up, DeviceClass::Stylus, at, ms(2050));
        assert_eq!(hyprland.dispatched().len(), 2);
        // A mouse's press: nothing.
        window.mouse(MotionAction::Down, Button::Primary, at, ms(3000));
        window.mouse(MotionAction::Up, Button::Primary, at, ms(3050));
        assert_eq!(hyprland.dispatched().len(), 2, "a mouse keeps nothing");
        assert_eq!(taps.get(), 3);
    }
}
