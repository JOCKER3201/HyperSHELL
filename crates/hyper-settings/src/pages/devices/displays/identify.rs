// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/DisplayConfig/MonitorIdentifyOverlay.qml (a frame and a label on every output) and
//   MonitorCanvas.qml (the Identify button, and showing the overlay while an output is dragged)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: one overlay layer window per enabled output, without input, with a 4 dp frame in the primary colour and the
// display's name, connector and size at the top. The windows are made by the settings' own `App` (the shell's), so a
// headless page context shows nothing.
//
// Owner: settings-devices.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::core::geom::{Color, Size};
use hypertk::{Anchors, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Rectangle};
use hypertk_svc_hyperwm::Monitor;

use super::outputs::display_name;
use crate::controls::parts::Parts;
use crate::page::PageContext;
use crate::style;
use crate::theme::roles;

/// The layer namespace of the overlays.
pub const NAMESPACE: &str = "hyper-shell:monitor-identify";

/// What an output's label says: the display's name and connector and its size, `Acme Wide (DP-1)  •  2560x1440`; the
/// connector alone when the display has no name of its own.
pub fn label_text(monitor: &Monitor) -> String {
    let name = display_name(monitor);
    let size = format!("{}x{}", monitor.width, monitor.height);
    if name == monitor.name {
        format!("{name}  •  {size}")
    } else {
        format!("{name}  ({})  •  {size}", monitor.name)
    }
}

/// Whether the overlays show: while the Identify button is held or an output is being dragged.
pub fn wanted(held: bool, dragging: bool) -> bool {
    held || dragging
}

/// The overlays of the outputs.
#[derive(Default)]
pub struct Identify {
    windows: RefCell<Vec<LayerWindow>>,
}

impl Identify {
    /// No overlays yet.
    pub fn new() -> Rc<Identify> {
        Rc::new(Identify::default())
    }

    /// Shows the overlays on the enabled `monitors` (`on`), or closes them.
    pub fn set(&self, context: &Rc<PageContext>, monitors: &[Monitor], on: bool) {
        if !on {
            for window in self.windows.borrow_mut().drain(..) {
                window.close();
            }
            return;
        }
        if !self.windows.borrow().is_empty() {
            return;
        }
        // A headless context has no application to make windows on.
        let Some(app) = &context.app else {
            return;
        };
        for monitor in monitors.iter().filter(|monitor| !monitor.disabled) {
            match make_window(app, context, monitor) {
                Ok(window) => self.windows.borrow_mut().push(window),
                Err(error) => log::warn!("settings: identify {}: {error}", monitor.name),
            }
        }
    }

    /// How many overlays show.
    pub fn count(&self) -> usize {
        self.windows.borrow().len()
    }
}

impl Drop for Identify {
    fn drop(&mut self) {
        for window in self.windows.borrow_mut().drain(..) {
            window.close();
        }
    }
}

/// The overlay of one output.
fn make_window(
    app: &hypertk::App,
    context: &Rc<PageContext>,
    monitor: &Monitor,
) -> Result<LayerWindow, hypertk::Error> {
    let window = LayerWindow::new(
        app,
        LayerWindowOptions {
            layer: Layer::Overlay,
            anchors: Anchors::ALL,
            size: Size::ZERO,
            exclusive_zone: -1,
            keyboard: KeyboardInteractivity::None,
            namespace: NAMESPACE.to_owned(),
            output: Some(monitor.name.clone()),
            ..LayerWindowOptions::default()
        },
    )?;
    window.window().color().set(Color::TRANSPARENT);
    // Pointer and touch pass through to what is under the overlay.
    window.set_input_region(Some(&[]));
    let parts = Parts::new(context.theme.clone(), context.style.clone());
    let root = window.window().content_item();
    let frame = Rectangle::new();
    root.add_child(&frame);
    frame.anchors().fill(Some(&root));
    frame.color.set(Color::TRANSPARENT);
    parts.bind_px(&frame.border_width, 4.0);
    parts.bind_color(&frame.border_color, roles::PRIMARY, None);
    // The label, at the top in the middle.
    let label_box = Rectangle::new();
    frame.add_child(&label_box);
    parts.bind_color(&label_box.color, roles::PRIMARY, None);
    parts.bind_shape(&label_box, style::RADIUS_M);
    let text = parts.text(style::BODY_MEDIUM, roles::ON_PRIMARY, &label_text(monitor));
    label_box.add_child(&text);
    let (across, down) = (parts.px(style::SPACING_L), parts.px(style::SPACING_S));
    {
        let across = across.clone();
        text.x.bind(move || across.get());
    }
    {
        let down = down.clone();
        text.y.bind(move || down.get());
    }
    {
        let (width, across) = (text.implicit_width.clone(), across);
        label_box
            .width
            .bind(move || width.get() + across.get() * 2.0);
    }
    {
        let (height, down) = (text.implicit_height.clone(), down);
        label_box
            .height
            .bind(move || height.get() + down.get() * 2.0);
    }
    {
        let (root_width, own) = (frame.width.clone(), label_box.width.clone());
        label_box
            .x
            .bind(move || (root_width.get() - own.get()) / 2.0);
    }
    Ok(window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::devices::testkit::monitor;

    #[test]
    fn a_label_names_the_display_its_connector_and_its_size() {
        let named = monitor("DP-1", "Acme Corp.", "Wide 27", 3840, 2160, 0, 0);
        assert_eq!(
            label_text(&named),
            "Acme Corp. Wide 27  (DP-1)  •  3840x2160"
        );
        let bare = monitor("DP-2", "", "", 1920, 1080, 0, 0);
        assert_eq!(label_text(&bare), "DP-2  •  1920x1080");
    }

    #[test]
    fn the_overlays_show_while_the_button_is_held_or_an_output_is_dragged() {
        assert!(!wanted(false, false));
        assert!(wanted(true, false));
        assert!(wanted(false, true));
        assert!(wanted(true, true));
    }
}
