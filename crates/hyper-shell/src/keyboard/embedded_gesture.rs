// hyper-shell, no QML counterpart: the on-screen keyboard's hook into the embedded gesture router (docs/SHELL-P7.md
// section 7.8). HyperWM recognises touchscreen gestures before any window sees the touch and offers each at its
// `Begin`: a finger on the floating keyboard's handle that rests or starts at a screen's side would otherwise become a
// right click or a workspace swipe. The hook takes such a gesture (`Consume`) and drags the keyboard with it, as the
// handle's own pointer handling does; the rest of the gesture comes back to the hook until it ends. Any other gesture
// is not the keyboard's (`None`), and so are the swipes from the bottom edge (HyperWM's navigation).
//
// Owner: shell-media (docs/SHELL-P7.md).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::geometry::Point;
use hypertk::embedded::contract::InputDisposition;
use hypertk::embedded::contract::gesture::{
    GestureEvent, GestureKind, GesturePhase, GestureSource, ScreenEdge,
};
use hypertk::embedded::services::Compositor;

use crate::keyboard::keyboard::Keyboard;
use crate::keyboard::keyboard_window::KeyboardView;

thread_local! {
    /// The shell's keyboard controller, whose shown view the hook drags.
    static KEYBOARD: RefCell<Weak<Keyboard>> = const { RefCell::new(Weak::new()) };
    /// The gesture that holds the handle, if any.
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
}

/// A drag of the handle by one gesture.
struct Drag {
    /// The gesture's identity (`GestureEvent::id`).
    id: u64,
    view: Weak<KeyboardView>,
    /// The keyboard's place when the drag began.
    from: Point,
}

/// The shell's keyboard controller (made once per shell).
pub(super) fn register(keyboard: &Rc<Keyboard>) {
    KEYBOARD.with(|cell| *cell.borrow_mut() = Rc::downgrade(keyboard));
    DRAG.with(|cell| *cell.borrow_mut() = None);
}

/// The keyboard handle's drag as a gesture (docs/SHELL-P7.md section 7.8): `Some(Consume)` for a one-finger
/// touchscreen gesture that begins on the floating keyboard's handle, and for the rest of it; `None` for any other.
/// `None` headless (no embedded context).
pub fn embedded_gesture(event: &GestureEvent) -> Option<InputDisposition> {
    let context = hypertk::embedded::current()?;
    handle(context.compositor(), event)
}

/// [`embedded_gesture`] on a given compositor service.
pub(super) fn handle(compositor: &Compositor, event: &GestureEvent) -> Option<InputDisposition> {
    if event.phase == GesturePhase::Begin {
        return begin(compositor, event);
    }
    let drag = DRAG.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|drag| drag.id == event.id)
            .map(|drag| (drag.view.clone(), drag.from))
    })?;
    let (view, from) = drag;
    match event.phase {
        GesturePhase::Update => {
            if let Some(view) = view.upgrade() {
                view.gesture_drag_to(from, event.offset.x, event.offset.y);
            }
        }
        GesturePhase::End | GesturePhase::Cancel => {
            DRAG.with(|cell| *cell.borrow_mut() = None);
            if let Some(view) = view.upgrade() {
                view.end_gesture_drag(event.phase == GesturePhase::Cancel);
            }
        }
        _ => {}
    }
    Some(InputDisposition::Consume)
}

/// A gesture begins: it is the handle's when one finger of a touchscreen goes down on it (resting, or from a side of
/// the screen), and no other gesture holds the handle.
fn begin(compositor: &Compositor, event: &GestureEvent) -> Option<InputDisposition> {
    if event.source != GestureSource::Touchscreen || !one_finger_kind(&event.kind) {
        return None;
    }
    let keyboard = KEYBOARD.with(|cell| cell.borrow().upgrade())?;
    let view = keyboard.shown_view()?;
    let handle = view.handle_rect()?;
    // The output the finger is on, and the point in its pixels.
    let output = compositor.outputs().into_iter().find(|output| {
        event.output == Some(output.id)
            || (event.output.is_none()
                && event.origin.x >= output.position.x
                && event.origin.y >= output.position.y
                && event.origin.x < output.position.x + output.logical_size.width
                && event.origin.y < output.position.y + output.logical_size.height)
    })?;
    if output.name != view.screen_name {
        return None;
    }
    let (x, y) = (
        event.origin.x - output.position.x,
        event.origin.y - output.position.y,
    );
    if !handle.contains(x, y) {
        return None;
    }
    if DRAG.with(|cell| cell.borrow().is_some()) {
        // Another gesture holds the handle already; this one is not the keyboard's.
        return None;
    }
    let from = view.begin_gesture_drag();
    DRAG.with(|cell| {
        *cell.borrow_mut() = Some(Drag {
            id: event.id,
            view: Rc::downgrade(&view),
            from,
        });
    });
    Some(InputDisposition::Consume)
}

/// What a finger on the handle can become in HyperWM's recogniser: a long press, a swipe from a side or the top (the
/// bottom edge is the navigation's), or a one-finger swipe.
fn one_finger_kind(kind: &GestureKind) -> bool {
    match kind {
        GestureKind::LongPress { fingers: 1 } | GestureKind::Swipe { fingers: 1 } => true,
        GestureKind::EdgeSwipe { edge, fingers: 1 } => *edge != ScreenEdge::Bottom,
        _ => false,
    }
}
