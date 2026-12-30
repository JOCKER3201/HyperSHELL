// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/colorpicker/picker.go
//   core/cmd/dms/commands_colorpicker.go (runColorPick, copyToClipboard)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the frozen frames are hypertk-svc-wayland screenshots (no cursor), used as they are: HyperWM delivers 8-bit
// sRGB for every output (an HDR output is tonemapped, 203 cd/m² to sRGB white), so DMS's PQ conversion of a PQ
// output's frame (`ConvertPQ2020ToSRGB`) has no counterpart; each output's overlay is a `canvas::CanvasWindow`; the
// cursor is a crosshair (HyperTK has no hidden cursor shape); no keyboard-shortcuts-inhibit.
//
// Owner: app-screenshot.

pub mod color;
pub mod surface;

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::process::ExitCode;
use std::rc::Rc;
use std::task::{Poll, Waker};

use hypertk::image::Pixmap;
use hypertk::input::{Button, CursorShape, DeviceClass, InputEvent, KeyState, MotionAction};
use hypertk_svc_wayland::SelectionData;

use crate::canvas::CanvasWindow;
use crate::cli::ColorPickArgs;
use crate::colorpicker::color::Color;
use crate::colorpicker::surface::SurfaceState;
use crate::session::Session;

/// The layer namespace of the picker's windows.
pub const NAMESPACE: &str = "hyper-screenshot-picker";

/// One output's picker window.
struct PickerSurface {
    state: SurfaceState,
    window: Option<CanvasWindow>,
    /// The magnifier is hidden while the pointer is elsewhere (`hidden`).
    hidden: bool,
    needs_redraw: bool,
}

impl PickerSurface {
    /// `newLayerSurface`'s initial state: `hidden: true` ("Start hidden, will show overlay when pointer enters"),
    /// so an output the pointer never enters keeps showing the bare frozen frame.
    fn new(state: SurfaceState, window: Option<CanvasWindow>) -> PickerSurface {
        PickerSurface {
            state,
            window,
            hidden: true,
            needs_redraw: false,
        }
    }
}

/// The shared state of the picker's loop.
struct Picker {
    surfaces: RefCell<Vec<PickerSurface>>,
    active: Cell<Option<usize>>,
    done: RefCell<Option<Option<Color>>>,
    waker: RefCell<Option<Waker>>,
}

impl Picker {
    fn wake(&self) {
        if let Some(waker) = self.waker.borrow().as_ref() {
            waker.wake_by_ref();
        }
    }

    /// The picker's handlers (`setupPointerHandlers`, `setupKeyboardHandlers`) for an event of surface `index`.
    fn handle(&self, index: usize, event: &InputEvent) {
        let mut surfaces = self.surfaces.borrow_mut();
        match event {
            InputEvent::Motion(motion) if motion.device != DeviceClass::TouchScreen => {
                let position = motion.position();
                let (x, y) = (f64::from(position.x), f64::from(position.y));
                match motion.action {
                    MotionAction::HoverEnter => {
                        self.active.set(Some(index));
                        if let Some(surface) = surfaces.get_mut(index) {
                            surface.hidden = false;
                            surface.state.on_pointer_motion(x, y);
                            surface.needs_redraw = true;
                        }
                    }
                    MotionAction::HoverExit => {
                        if let Some(surface) = surfaces.get_mut(index)
                            && !surface.hidden
                        {
                            surface.hidden = true;
                            surface.needs_redraw = true;
                        }
                    }
                    MotionAction::HoverMove | MotionAction::Move => {
                        if let Some(surface) = self.active.get().and_then(|a| surfaces.get_mut(a)) {
                            surface.state.on_pointer_motion(x, y);
                            surface.needs_redraw = true;
                        }
                    }
                    MotionAction::Down
                    | MotionAction::ButtonPress
                    | MotionAction::Up
                    | MotionAction::ButtonRelease => {
                        let pressed = matches!(
                            motion.action,
                            MotionAction::Down | MotionAction::ButtonPress
                        );
                        let code = match motion.action_button {
                            Some(Button::Primary) => 0x110,
                            Some(Button::Secondary) => 0x111,
                            Some(Button::Tertiary) => 0x112,
                            Some(Button::Other(code)) => code,
                            _ => 0,
                        };
                        if let Some(surface) = self.active.get().and_then(|a| surfaces.get_mut(a)) {
                            surface.state.on_pointer_button(code, pressed);
                        }
                    }
                    _ => {}
                }
            }
            InputEvent::Key(key) => {
                let pressed = match key.state {
                    KeyState::Pressed => true,
                    KeyState::Released => false,
                    KeyState::Repeated => return,
                };
                let name = key.keysym.name().unwrap_or_default();
                for surface in surfaces.iter_mut() {
                    surface.state.on_key(&name, pressed);
                }
            }
            _ => {}
        }
        if self.done.borrow().is_none()
            && let Some(done) = check_done(&surfaces, self.active.get())
        {
            *self.done.borrow_mut() = Some(done);
        }
        drop(surfaces);
        self.wake();
    }

    /// `flushRedraws`.
    fn flush(&self) {
        let mut surfaces = self.surfaces.borrow_mut();
        for surface in surfaces.iter_mut() {
            if !surface.needs_redraw {
                continue;
            }
            surface.needs_redraw = false;
            let damage = if surface.hidden {
                surface.state.redraw_screen_only()
            } else {
                surface.state.redraw()
            };
            if let Some(window) = &surface.window
                && !damage.is_empty()
                && let Err(error) = window.update(&surface.state.canvas, &damage)
            {
                log::warn!("picker upload: {error}");
            }
        }
    }
}

/// `checkDone`: `Some(None)` when a surface was cancelled, `Some(colour)` when one picked, `None` while neither.
///
/// PORT: a key reaches every surface (DMS's keyboard handler), so Return marks them all picked; DMS then takes the
/// first surface's colour, the pixel under a pointer that may be on another output. The surface under the pointer
/// (`active`) is taken first here.
fn check_done(surfaces: &[PickerSurface], active: Option<usize>) -> Option<Option<Color>> {
    if surfaces.iter().any(|surface| surface.state.cancelled) {
        return Some(None);
    }
    let picked = |index: &usize| surfaces[*index].state.picked;
    active
        .filter(|index| *index < surfaces.len())
        .filter(picked)
        .or_else(|| (0..surfaces.len()).find(picked))
        .map(|index| surfaces[index].state.pick_color())
}

/// The picker state of one output's frozen frame. The frame is shown and picked from as it is: it is already sRGB
/// on every output, an HDR one included (HyperWM tonemaps it), so no conversion applies (audit finding
/// capture-shell-colorpicker-double-pq: a PQ-to-sRGB conversion on top turned code 128 into 181).
fn frozen_state(frame: Pixmap, width: i32, height: i32, args: &ColorPickArgs) -> SurfaceState {
    SurfaceState::new(frame, width, height, args.format, args.lowercase)
}

/// `Picker.Run`: the lock, the frozen frames, the windows, until a pick (`Some`) or a cancel (`None`).
pub fn pick(args: &ColorPickArgs) -> Result<Option<Color>, String> {
    let _lock = if args.allow_multiple {
        None
    } else {
        crate::lock::lock_selection_overlay()?
    };
    let session = Session::open()?;
    let mut surfaces = Vec::new();
    for output in session.outputs() {
        let frame = match session.screenshot(&output, None, false) {
            Ok(frame) => frame,
            Err(error) => {
                log::warn!("{error}");
                continue;
            }
        };
        let state = frozen_state(frame, output.width, output.height, args);
        let window = CanvasWindow::new(&session.app, &output.screen, NAMESPACE, &state.canvas)
            .map_err(|error| format!("create surfaces: output {}: {error}", output.name))?;
        window.set_cursor(CursorShape::Crosshair);
        surfaces.push(PickerSurface::new(state, Some(window)));
    }
    if surfaces.is_empty() {
        return Err("no output could be captured".to_owned());
    }
    let picker = Rc::new(Picker {
        surfaces: RefCell::new(surfaces),
        active: Cell::new(None),
        done: RefCell::new(None),
        waker: RefCell::new(None),
    });
    let mut subscriptions = Vec::new();
    let count = picker.surfaces.borrow().len();
    for index in 0..count {
        let surfaces = picker.surfaces.borrow();
        let Some(window) = surfaces[index].window.as_ref() else {
            continue;
        };
        let weak = Rc::downgrade(&picker);
        subscriptions.push(window.on_input(move |event| {
            if let Some(picker) = weak.upgrade() {
                picker.handle(index, event);
            }
        }));
        let weak = Rc::downgrade(&picker);
        window.window().on_closed(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.done.borrow_mut().get_or_insert(None);
                picker.wake();
            }
        });
    }
    let result = session.block_on(poll_fn(|cx| {
        *picker.waker.borrow_mut() = Some(cx.waker().clone());
        if let Some(done) = *picker.done.borrow() {
            return Poll::Ready(done);
        }
        picker.flush();
        Poll::Pending
    }));
    drop(subscriptions);
    for surface in picker.surfaces.borrow_mut().iter_mut() {
        if let Some(window) = surface.window.take() {
            window.close();
        }
    }
    let _ = session.app.connection().flush();
    result
}

/// `runColorPick`: pick, then copy (`-a`) and print as JSON, raw, or with the ANSI background.
pub fn run(args: &ColorPickArgs) -> ExitCode {
    let color = match pick(args) {
        Ok(Some(color)) => color,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error}");
            return ExitCode::FAILURE;
        }
    };
    let output = if args.json {
        color.to_json()
    } else {
        color.format(args.format, args.lowercase, &args.template)
    };
    if args.autocopy
        && let Err(error) = crate::clipboard::copy(&SelectionData::text(&output))
    {
        eprintln!("clipboard copy failed: {error}");
    }
    println!("{}", terminal_line(color, &output, args.json || args.raw));
    ExitCode::SUCCESS
}

/// The printed line (without the newline): `text` raw, or `\x1b[48;2;R;G;Bm\x1b[97m TEXT \x1b[0m` for dark colours
/// and `…\x1b[30m…` for light ones.
pub fn terminal_line(color: Color, text: &str, raw: bool) -> String {
    if raw {
        return text.to_owned();
    }
    let foreground = if color.is_dark() { 97 } else { 30 };
    format!(
        "\x1b[48;2;{};{};{}m\x1b[{foreground}m {text} \x1b[0m",
        color.r, color.g, color.b
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::ColorFormat;

    fn surface(rgba: [u8; 4]) -> PickerSurface {
        PickerSurface::new(
            SurfaceState::new(
                Pixmap {
                    width: 4,
                    height: 4,
                    data: rgba.repeat(16),
                },
                4,
                4,
                ColorFormat::Hex,
                false,
            ),
            None,
        )
    }

    fn picker_of(surfaces: Vec<PickerSurface>) -> Picker {
        Picker {
            surfaces: RefCell::new(surfaces),
            active: Cell::new(None),
            done: RefCell::new(None),
            waker: RefCell::new(None),
        }
    }

    // An HDR output's frame is sRGB already (HyperWM tonemaps the capture), so nothing converts it: code 128 stays
    // #808080, and codes that a PQ conversion would clip (191 and up) stay as they are.
    #[test]
    fn frames_are_picked_as_delivered() {
        let args = ColorPickArgs::default();
        for code in [32u8, 64, 128, 191, 255] {
            let frame = Pixmap {
                width: 4,
                height: 4,
                data: [code, code, code, 255].repeat(16),
            };
            let state = frozen_state(frame.clone(), 4, 4, &args);
            assert_eq!(state.frame, frame);
            let picked = state.pick_color().expect("a frame");
            assert_eq!((picked.r, picked.g, picked.b), (code, code, code));
        }
        let state = frozen_state(
            Pixmap {
                width: 4,
                height: 4,
                data: [128, 128, 128, 255].repeat(16),
            },
            4,
            4,
            &args,
        );
        let picked = state.pick_color().expect("a frame");
        assert_eq!(picked.to_hex(false), "#808080");
    }

    #[test]
    fn surfaces_start_hidden_like_dms() {
        // picker.go newLayerSurface: `hidden: true`. A surface the pointer never enters, however often it is
        // redrawn, shows the bare frame: no magnifier, no preview.
        let mut state = SurfaceState::new(
            Pixmap {
                width: 200,
                height: 200,
                data: [30, 60, 90, 255].repeat(200 * 200),
            },
            200,
            200,
            ColorFormat::Hex,
            false,
        );
        state.on_pointer_motion(100.0, 100.0);
        let mut fresh = PickerSurface::new(state, None);
        assert!(fresh.hidden);
        fresh.needs_redraw = true;
        let frame = fresh.state.frame.data.clone();
        let picker = picker_of(vec![fresh]);
        picker.flush();
        assert_eq!(picker.surfaces.borrow()[0].state.canvas.data, frame);
        // Once the pointer has entered (HoverEnter clears `hidden`), the same redraw draws the overlay.
        {
            let mut surfaces = picker.surfaces.borrow_mut();
            surfaces[0].hidden = false;
            surfaces[0].needs_redraw = true;
        }
        picker.flush();
        assert_ne!(picker.surfaces.borrow()[0].state.canvas.data, frame);
    }

    #[test]
    fn return_picks_on_the_output_under_the_pointer() {
        // Two outputs; the pointer is on the second. Return reaches both surfaces (setupKeyboardHandlers); the
        // colour is the second output's, not the first's.
        let mut surfaces = vec![surface([10, 20, 30, 255]), surface([200, 100, 50, 255])];
        surfaces[1].state.on_pointer_motion(2.0, 2.0);
        assert_eq!(check_done(&surfaces, Some(1)), None);
        for surface in &mut surfaces {
            surface.state.on_key("Return", true);
        }
        let picked = check_done(&surfaces, Some(1)).expect("done");
        assert_eq!(
            picked.map(|color| (color.r, color.g, color.b)),
            Some((200, 100, 50))
        );
        // A click picks on its own surface only; with no active surface the first that picked counts.
        let mut surfaces = vec![surface([10, 20, 30, 255]), surface([200, 100, 50, 255])];
        surfaces[1].state.on_pointer_button(0x110, true);
        let picked = check_done(&surfaces, None).expect("done");
        assert_eq!(picked.map(|color| color.r), Some(200));
        // Escape anywhere cancels.
        let mut surfaces = vec![surface([10, 20, 30, 255]), surface([200, 100, 50, 255])];
        surfaces[0].state.on_key("Escape", true);
        surfaces[1].state.on_key("Escape", true);
        assert_eq!(check_done(&surfaces, Some(1)), Some(None));
    }

    #[test]
    fn terminal_lines() {
        let black = Color {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        };
        let white = Color {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        assert_eq!(
            terminal_line(black, "#000000", false),
            "\x1b[48;2;0;0;0m\x1b[97m #000000 \x1b[0m"
        );
        assert_eq!(
            terminal_line(white, "#FFFFFF", false),
            "\x1b[48;2;255;255;255m\x1b[30m #FFFFFF \x1b[0m"
        );
        assert_eq!(terminal_line(white, "#ffffff", true), "#ffffff");
    }
}
