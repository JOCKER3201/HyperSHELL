// hyper-shell, no QML counterpart: the desktop's hook into the embedded gesture router (docs/SHELL-P7.md section 7.8).
// HyperWM offers a recognised touchscreen gesture to the shell at its `Begin`. A finger that rests on the desktop (no
// window over that point of the output) is the desktop's own: it long-presses an icon or the wallpaper, which the
// wallpaper's press tracking handles, so the hook takes the long press (`Consume`) and the compositor does not turn it
// into a right click. The rest of the gesture comes back to the hook until it ends. Any other gesture is not the desktop's (`None`); the bottom edge's
// swipes and the shade pull are the router's.
//
// Owner: shell-media (docs/SHELL-P7.md).

use std::cell::Cell;

use hypertk::embedded::contract::InputDisposition;
use hypertk::embedded::contract::geometry::Point;
use hypertk::embedded::contract::gesture::{
    GestureEvent, GestureKind, GesturePhase, GestureSource,
};
use hypertk::embedded::contract::ids::OutputId;
use hypertk::embedded::services::Compositor;

thread_local! {
    /// The gesture the desktop holds (`GestureEvent::id`), 0 for none.
    static HELD: Cell<u64> = const { Cell::new(0) };
}

/// The desktop's own gestures (docs/SHELL-P7.md section 7.8): `Some(Consume)` for a one-finger long press on a touchscreen
/// that begins where the desktop shows, and for the rest of that gesture; `None` for any other. `None` too headless (no
/// embedded context).
pub fn embedded_gesture(event: &GestureEvent) -> Option<InputDisposition> {
    let context = hypertk::embedded::current()?;
    handle(context.compositor(), event)
}

/// [`embedded_gesture`] on a given compositor service.
pub(super) fn handle(compositor: &Compositor, event: &GestureEvent) -> Option<InputDisposition> {
    match event.phase {
        GesturePhase::Begin => {
            let long_press = event.source == GestureSource::Touchscreen
                && matches!(event.kind, GestureKind::LongPress { fingers: 1 });
            if long_press && HELD.get() == 0 && desktop_shows_at(compositor, event) {
                HELD.set(event.id);
                return Some(InputDisposition::Consume);
            }
            None
        }
        _ => {
            if event.id == 0 || HELD.get() != event.id {
                return None;
            }
            if matches!(event.phase, GesturePhase::End | GesturePhase::Cancel) {
                HELD.set(0);
            }
            Some(InputDisposition::Consume)
        }
    }
}

/// Whether the desktop shows at the gesture's start: its output is home (the windows are under the desktop), or no
/// window of a workspace shown on the output covers the point.
fn desktop_shows_at(compositor: &Compositor, event: &GestureEvent) -> bool {
    let point = event.origin;
    let Some(output) = compositor.outputs().into_iter().find(|output| {
        event.output == Some(output.id)
            || (event.output.is_none()
                && point.x >= output.position.x
                && point.y >= output.position.y
                && point.x < output.position.x + output.logical_size.width
                && point.y < output.position.y + output.logical_size.height)
    }) else {
        return false;
    };
    if output.home {
        return true;
    }
    let shown: Vec<_> = compositor
        .workspaces()
        .into_iter()
        .filter(|workspace| workspace.visible && workspace.output == Some(output.id))
        .map(|workspace| workspace.id)
        .collect();
    !compositor
        .windows()
        .iter()
        .any(|window| covers(window, output.id, &shown, point))
}

/// Whether `window` is shown on `output` over `point`.
fn covers(
    window: &hypertk::embedded::services::Window,
    output: OutputId,
    shown: &[hypertk::embedded::contract::WorkspaceId],
    point: Point,
) -> bool {
    !window.minimized()
        && shown.contains(&window.workspace())
        && window.output().is_none_or(|on| on == output)
        && window.geometry().contains(point)
}

#[cfg(test)]
mod tests {
    use hypertk::embedded::contract::geometry::Rect;
    use hypertk::embedded::contract::gesture::ScreenEdge;
    use hypertk::embedded::contract::window::WindowInfo;
    use hypertk::embedded::contract::workspace::WorkspaceInfo;
    use hypertk::embedded::contract::{Snapshot, WindowId, WorkspaceId};

    use super::*;
    use crate::services::input_method::testing::{compositor, two_outputs};

    /// Two outputs; a window of the shown workspace 1 on the first covers (100, 100) to (500, 400); a window of the
    /// hidden workspace 2 covers the whole output.
    fn snapshot() -> Snapshot {
        let mut snapshot = two_outputs();
        let mut shown = WorkspaceInfo::default();
        shown.id = WorkspaceId(1);
        shown.output = Some(OutputId(1));
        shown.visible = true;
        let mut hidden = WorkspaceInfo::default();
        hidden.id = WorkspaceId(2);
        hidden.output = Some(OutputId(1));
        hidden.visible = false;
        snapshot.workspaces = vec![shown, hidden];
        let window = |id, workspace, minimized, rect: Rect| {
            let mut window = WindowInfo::default();
            window.id = WindowId(id);
            window.workspace = WorkspaceId(workspace);
            window.output = Some(OutputId(1));
            window.geometry = rect;
            window.mapped = true;
            window.minimized = minimized;
            window
        };
        snapshot.windows = vec![
            window(
                1,
                1,
                false,
                Rect {
                    x: 100.0,
                    y: 100.0,
                    width: 400.0,
                    height: 300.0,
                },
            ),
            window(
                2,
                2,
                false,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 1280.0,
                    height: 720.0,
                },
            ),
            window(
                3,
                1,
                true,
                Rect {
                    x: 600.0,
                    y: 100.0,
                    width: 200.0,
                    height: 200.0,
                },
            ),
        ];
        snapshot
    }

    fn gesture(id: u64, phase: GesturePhase, kind: GestureKind, x: f64, y: f64) -> GestureEvent {
        let mut event = GestureEvent::new(0, GestureSource::Touchscreen, kind, phase);
        event.id = id;
        event.origin = Point { x, y };
        event.position = event.origin;
        event
    }

    const LONG_PRESS: GestureKind = GestureKind::LongPress { fingers: 1 };

    #[test]
    fn a_long_press_where_the_desktop_shows_is_the_desktops() {
        let (_host, compositor) = compositor(snapshot());
        HELD.set(0);
        // Bare desktop, a minimized window's place, and the hidden workspace's window: the desktop shows.
        for (id, x, y) in [(1, 50.0, 50.0), (2, 700.0, 150.0), (3, 900.0, 600.0)] {
            let begin = gesture(id, GesturePhase::Begin, LONG_PRESS, x, y);
            assert_eq!(
                handle(&compositor, &begin),
                Some(InputDisposition::Consume),
                "at {x}, {y}"
            );
            let end = gesture(id, GesturePhase::End, LONG_PRESS, x, y);
            assert_eq!(handle(&compositor, &end), Some(InputDisposition::Consume));
        }
        // On the second output, with no window: also the desktop's.
        let begin = gesture(4, GesturePhase::Begin, LONG_PRESS, 1500.0, 500.0);
        assert_eq!(handle(&compositor, &begin), Some(InputDisposition::Consume));
        handle(
            &compositor,
            &gesture(4, GesturePhase::Cancel, LONG_PRESS, 1500.0, 500.0),
        );
    }

    #[test]
    fn a_long_press_on_a_window_or_any_other_gesture_is_not_the_desktops() {
        let (_host, compositor) = compositor(snapshot());
        HELD.set(0);
        let on_window = gesture(1, GesturePhase::Begin, LONG_PRESS, 200.0, 200.0);
        assert_eq!(handle(&compositor, &on_window), None);
        // Two fingers, a touchpad, a swipe, a bottom-edge swipe.
        let two = gesture(
            2,
            GesturePhase::Begin,
            GestureKind::LongPress { fingers: 2 },
            50.0,
            50.0,
        );
        assert_eq!(handle(&compositor, &two), None);
        let mut touchpad = gesture(3, GesturePhase::Begin, LONG_PRESS, 50.0, 50.0);
        touchpad.source = GestureSource::Touchpad;
        assert_eq!(handle(&compositor, &touchpad), None);
        let swipe = gesture(
            4,
            GesturePhase::Begin,
            GestureKind::Swipe { fingers: 3 },
            50.0,
            50.0,
        );
        assert_eq!(handle(&compositor, &swipe), None);
        let bottom = GestureKind::EdgeSwipe {
            edge: ScreenEdge::Bottom,
            fingers: 1,
        };
        assert_eq!(
            handle(
                &compositor,
                &gesture(5, GesturePhase::Begin, bottom, 50.0, 719.0)
            ),
            None
        );
        // A step of a gesture the desktop never took.
        assert_eq!(
            handle(
                &compositor,
                &gesture(6, GesturePhase::Update, LONG_PRESS, 50.0, 50.0)
            ),
            None
        );
        // Outside every output.
        assert_eq!(
            handle(
                &compositor,
                &gesture(7, GesturePhase::Begin, LONG_PRESS, -10.0, 5.0)
            ),
            None
        );
    }

    #[test]
    fn a_home_output_shows_the_desktop_under_its_windows() {
        let mut snapshot = snapshot();
        snapshot.outputs[0].home = true;
        let (_host, compositor) = compositor(snapshot);
        HELD.set(0);
        let on_window = gesture(1, GesturePhase::Begin, LONG_PRESS, 200.0, 200.0);
        assert_eq!(
            handle(&compositor, &on_window),
            Some(InputDisposition::Consume)
        );
        handle(
            &compositor,
            &gesture(1, GesturePhase::End, LONG_PRESS, 200.0, 200.0),
        );
    }

    #[test]
    fn the_rest_of_a_taken_gesture_comes_back_until_it_ends() {
        let (_host, compositor) = compositor(snapshot());
        HELD.set(0);
        let begin = gesture(9, GesturePhase::Begin, LONG_PRESS, 50.0, 50.0);
        assert_eq!(handle(&compositor, &begin), Some(InputDisposition::Consume));
        // Another gesture while one is held is not taken.
        let other = gesture(10, GesturePhase::Begin, LONG_PRESS, 60.0, 60.0);
        assert_eq!(handle(&compositor, &other), None);
        let update = gesture(9, GesturePhase::Update, LONG_PRESS, 55.0, 55.0);
        assert_eq!(
            handle(&compositor, &update),
            Some(InputDisposition::Consume)
        );
        let end = gesture(9, GesturePhase::End, LONG_PRESS, 55.0, 55.0);
        assert_eq!(handle(&compositor, &end), Some(InputDisposition::Consume));
        // Over: its steps are nobody's now.
        assert_eq!(handle(&compositor, &update), None);
    }

    #[test]
    fn headless_the_hook_answers_none() {
        let begin = gesture(1, GesturePhase::Begin, LONG_PRESS, 50.0, 50.0);
        assert_eq!(embedded_gesture(&begin), None);
    }
}
