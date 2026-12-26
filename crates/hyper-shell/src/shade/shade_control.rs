// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/ShadeControl.qml
// See LICENSES/Apache-2.0.txt.
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 4.3).

use std::collections::BTreeMap;
use std::rc::Rc;

use hypertk::{Prop, Signal};

use crate::core::shell_state::ShellState;

/// What the shade shares with the panel in the frame (a finger or a pointer dragging the shade down from the status
/// bar, which the shade follows while the drag lasts; which tile's details quick settings show) and with the frame
/// itself (how much of the shade's surface shows, which the frame draws in its cutout).
pub struct ShadeControl {
    /// `dragScreen`: the output being dragged on, "" when no drag is going on.
    pub drag_screen: Prop<String>,
    /// `dragDistance`: how far the finger has come down, logical px.
    pub drag_distance: Prop<f64>,
    /// `details`: the tile whose details quick settings show instead of the tiles: "", "wifi" or "bluetooth".
    pub details: Prop<String>,
    /// `surface`: the opacity of the shade's surface per output, 0 (closed) to 1.
    pub surface: Prop<BTreeMap<String, f64>>,
    /// `expansion`: how far the shade is open per output, 0 (closed) to 1 (open): the panel fades its tray icons out by
    /// it (`shade_layout::tray_alpha`).
    pub expansion: Prop<BTreeMap<String, f64>>,
    /// `dragReleased(screen, velocity)`: the drag ended moving at velocity logical px/s (positive downwards).
    pub drag_released: Signal<(String, f64)>,
    /// `dragCancelled(screen)`: the drag's touch was cancelled (Qt or the compositor took it): a shade being pulled
    /// open closes again, as SystemUI collapses on ACTION_CANCEL (endMotionEvent with forceCancel).
    pub drag_cancelled: Signal<String>,
    shell_state: Rc<ShellState>,
}

impl ShadeControl {
    pub fn new(shell_state: &Rc<ShellState>) -> Rc<ShadeControl> {
        Rc::new(ShadeControl {
            drag_screen: Prop::new(String::new()),
            drag_distance: Prop::new(0.0),
            details: Prop::new(String::new()),
            surface: Prop::new(BTreeMap::new()),
            expansion: Prop::new(BTreeMap::new()),
            drag_released: Signal::new(),
            drag_cancelled: Signal::new(),
            shell_state: shell_state.clone(),
        })
    }

    /// `setSurface(screen, alpha)`.
    pub fn set_surface(&self, screen: &str, alpha: f64) {
        if self
            .surface
            .with(|surface| surface.get(screen).copied().unwrap_or(0.0))
            == alpha
        {
            return;
        }
        self.surface.update(|surface| {
            surface.insert(screen.to_owned(), alpha);
        });
    }

    /// `setExpansion(screen, value)`.
    pub fn set_expansion(&self, screen: &str, value: f64) {
        if self
            .expansion
            .with(|expansion| expansion.get(screen).copied().unwrap_or(0.0))
            == value
        {
            return;
        }
        self.expansion.update(|expansion| {
            expansion.insert(screen.to_owned(), value);
        });
    }

    /// `beginDrag(screen)`: nothing opens while the session is locked, the shade neither.
    pub fn begin_drag(&self, screen: &str) {
        if self.shell_state.locked.get_untracked() {
            return;
        }
        self.drag_distance.set(0.0);
        self.drag_screen.set(screen.to_owned());
    }

    /// `moveDrag(distance)`.
    pub fn move_drag(&self, distance: f64) {
        self.drag_distance.set(distance.max(0.0));
    }

    /// `endDrag(velocity)`.
    pub fn end_drag(&self, velocity: f64) {
        self.drag_released
            .emit((self.drag_screen.get_untracked(), velocity));
        self.drag_screen.set(String::new());
        self.drag_distance.set(0.0);
    }

    /// `cancelDrag()`.
    pub fn cancel_drag(&self) {
        self.drag_cancelled.emit(self.drag_screen.get_untracked());
        self.drag_screen.set(String::new());
        self.drag_distance.set(0.0);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn the_expansion_per_screen_and_a_cancelled_drag() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let control = &shell.shade_control;
        // setExpansion: per output, 0 when never set; an unchanged value changes nothing.
        let changes = Rc::new(RefCell::new(0));
        let watch = {
            let changes = changes.clone();
            control
                .expansion
                .on_change(move |_| *changes.borrow_mut() += 1)
        };
        control.set_expansion("DP-1", 0.0);
        assert_eq!(*changes.borrow(), 0, "0 is what an unset screen has");
        control.set_expansion("DP-1", 0.5);
        control.set_expansion("HDMI-A-1", 1.0);
        control.set_expansion("HDMI-A-1", 1.0);
        assert_eq!(*changes.borrow(), 2);
        let expansion = control.expansion.get();
        assert_eq!(expansion.get("DP-1"), Some(&0.5));
        assert_eq!(expansion.get("HDMI-A-1"), Some(&1.0));
        control.set_expansion("DP-1", 0.0);
        assert_eq!(control.expansion.get().get("DP-1"), Some(&0.0));
        drop(watch);

        // cancelDrag: dragCancelled(screen) for the screen being dragged on, then no drag.
        let cancelled = Rc::new(RefCell::new(Vec::new()));
        let released = Rc::new(RefCell::new(Vec::new()));
        let _cancelled = {
            let cancelled = cancelled.clone();
            control
                .drag_cancelled
                .connect(move |screen| cancelled.borrow_mut().push(screen.clone()))
        };
        let _released = {
            let released = released.clone();
            control
                .drag_released
                .connect(move |(screen, _)| released.borrow_mut().push(screen.clone()))
        };
        control.begin_drag("DP-1");
        control.move_drag(120.0);
        assert_eq!(control.drag_screen.get(), "DP-1");
        control.cancel_drag();
        assert_eq!(*cancelled.borrow(), ["DP-1"]);
        assert!(released.borrow().is_empty(), "a cancel is no release");
        assert_eq!(control.drag_screen.get(), "");
        assert_eq!(control.drag_distance.get(), 0.0);
        // The release still reports as before.
        control.begin_drag("DP-1");
        control.end_drag(300.0);
        assert_eq!(*released.borrow(), ["DP-1"]);
        assert_eq!(*cancelled.borrow(), ["DP-1"]);
    }
}
