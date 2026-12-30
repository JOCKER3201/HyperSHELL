// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/region.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the frozen frames are hypertk-svc-wayland screenshots taken before the windows exist; each output's overlay is
// a `canvas::CanvasWindow` (a LayerWindow showing a CPU canvas) instead of a layer surface with triple-buffered shm
// slots; the state machine lives in `model`, the painting in `render`; the shell handshake is `shell_ipc`. No
// keyboard-shortcuts-inhibit (HyperTK does not vendor it). The scroll phase (scroll.go's session) runs here as a task
// of the App's loop.
//
// Owner: app-screenshot.

pub mod model;
pub mod render;

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::Duration;

use hypertk::KeyboardInteractivity;
use hypertk::core::geom::{IRect, Rect};
use hypertk::core::{Registration, Signal, Task};
use hypertk::image::Pixmap;
use hypertk_svc_wayland::{CaptureSource, ScreenshotOptions};

use crate::canvas::CanvasWindow;
use crate::capture::{CaptureResult, geometry_result};
use crate::config::{Config, CursorMode, Mode, Region};
use crate::scroll::binds::ScrollBinds;
use crate::scroll::{MAX_FAILURES, ScrollLayout, ScrollStitch, layout_with_frame};
use crate::selector::model::{
    Phase, Reaction, Selector, SurfaceGeometry, logical_region_from_device_pixels,
};
use crate::selector::render::{DirtyRect, Overlay, StitchedImage};
use crate::session::{OutputInfo, Session};
use crate::theme::{DEFAULT_OVERLAY_STYLE, OverlayStyle};

/// The layer namespace of the selector's windows.
pub const NAMESPACE: &str = "hyper-screenshot";

/// How long the first paint waits for the overlay colours.
const STYLE_WAIT: Duration = Duration::from_millis(200);

/// The interactive region selector over every output (`RegionSelector`).
pub struct RegionSelector<'a> {
    session: &'a Session,
    config: &'a Config,
}

/// How the interactive phase ended.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Cancel,
    Finish,
    Error(String),
}

/// The background a canvas was painted with (`RenderSlot.cacheValid`'s fields).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Background {
    dragging: bool,
    cursor: bool,
    phase: Phase,
    handles: bool,
    shift: bool,
}

/// One output's overlay (`OutputSurface`).
struct Surface {
    info: OutputInfo,
    /// The frozen frame with the cursor (`screenBuf`).
    with_cursor: Pixmap,
    /// Without the cursor (`screenBufNoCursor`).
    without_cursor: Option<Pixmap>,
    canvas: Pixmap,
    window: Option<CanvasWindow>,
    shown: Option<Overlay>,
    background: Option<Background>,
    hud_scale: i32,
}

impl Surface {
    /// `getSourceBuffer`.
    fn source(&self, show_cursor: bool) -> &Pixmap {
        match &self.without_cursor {
            Some(plain) if !show_cursor => plain,
            _ => &self.with_cursor,
        }
    }
}

/// The scroll phase's state (`scrollSession`).
struct ScrollState {
    surface: usize,
    /// Output-local logical rectangle captured each tick.
    capture: IRect,
    /// Device-pixel hole on the selection's canvas.
    hole: DirtyRect,
    /// Buffer pixels per logical pixel of the selection's output.
    scale: f64,
    stitch: ScrollStitch,
    frame_size: Option<(u32, u32)>,
    failures: u32,
}

/// The signals the interactive phase handles itself: each ends the run as an error through its clean-up.
const TERMINATION_SIGNALS: [(Signal, &str); 3] = [
    (Signal::Term, "SIGTERM"),
    (Signal::Int, "SIGINT"),
    (Signal::Hup, "SIGHUP"),
];

/// The shared state of the interactive phase.
struct Run {
    config: Config,
    selector: RefCell<Selector>,
    surfaces: RefCell<Vec<Surface>>,
    dirty: RefCell<Vec<bool>>,
    cursor_dirty: Cell<bool>,
    finish_requested: Cell<bool>,
    outcome: RefCell<Option<Outcome>>,
    waker: RefCell<Option<Waker>>,
    style: Cell<OverlayStyle>,
    style_final: Cell<bool>,
    scroll: RefCell<Option<ScrollState>>,
    /// The task that focuses the window under the hole (HyperWM).
    focus: RefCell<Option<Task<()>>>,
    /// The scroll phase's global Return/Escape binds (HyperWM), reset when the phase ends whichever way it ends.
    binds: RefCell<Option<ScrollBinds>>,
}

impl Run {
    fn wake(&self) {
        if let Some(waker) = self.waker.borrow().as_ref() {
            waker.wake_by_ref();
        }
    }

    fn end(&self, outcome: Outcome) {
        let mut slot = self.outcome.borrow_mut();
        if slot.is_none() {
            *slot = Some(outcome);
        }
        drop(slot);
        self.wake();
    }

    fn apply(&self, reaction: Reaction) {
        {
            let mut dirty = self.dirty.borrow_mut();
            for surface in reaction.redraw {
                if let Some(flag) = dirty.get_mut(surface) {
                    *flag = true;
                }
            }
        }
        if reaction.cursor_changed {
            self.cursor_dirty.set(true);
        }
        if reaction.cancel {
            self.end(Outcome::Cancel);
        } else if reaction.finish {
            self.finish_requested.set(true);
        }
        self.wake();
    }

    fn mark_all_dirty(&self) {
        self.dirty
            .borrow_mut()
            .iter_mut()
            .for_each(|flag| *flag = true);
    }

    /// Paints one surface's canvas (`renderSurface`); the damage, `None` when nothing changed.
    fn paint(&self, index: usize) -> Option<Vec<DirtyRect>> {
        let selector = self.selector.borrow();
        let mut surfaces = self.surfaces.borrow_mut();
        let surface = surfaces.get_mut(index)?;
        let style = self.style.get();
        let full = DirtyRect {
            x1: 0,
            y1: 0,
            x2: surface.canvas.width as i32,
            y2: surface.canvas.height as i32,
        };
        if selector.phase == Phase::Scroll {
            let scroll = self.scroll.borrow();
            let state = scroll.as_ref();
            let layout = selector
                .scroll
                .as_ref()
                .filter(|_| state.is_some_and(|s| s.surface == index));
            let stitched = state.filter(|s| s.surface == index).and_then(|s| {
                let stitcher = s.stitch.stitcher.as_ref()?;
                let (width, _) = s.frame_size?;
                Some(StitchedImage {
                    rows: &stitcher.canvas,
                    width: width as i32,
                    height: stitcher.rows() as i32,
                    kept: s.stitch.kept,
                })
            });
            let scale = state.map_or(1.0, |s| s.scale);
            render::draw_scroll_overlay(&mut surface.canvas, layout, stitched, &style, scale);
            surface.background = None;
            surface.shown = None;
            return Some(vec![full]);
        }
        let cursor = selector.show_captured_cursor;
        let cur = selector.render_bounds(index).map(|bounds| {
            Overlay::from_bounds(
                &bounds,
                selector.show_handles(),
                surface.canvas.width as i32,
                surface.canvas.height as i32,
            )
        });
        let background = Background {
            dragging: selector.selection.dragging,
            cursor,
            phase: selector.phase,
            handles: selector.show_handles(),
            shift: selector.shift_held && selector.selection.has_selection,
        };
        let Surface {
            with_cursor,
            without_cursor,
            canvas,
            shown,
            background: painted,
            hud_scale,
            ..
        } = surface;
        let source = match without_cursor {
            Some(plain) if !cursor => &*plain,
            _ => &*with_cursor,
        };
        let damage = if *painted != Some(background) {
            render::paint_dimmed_frame(canvas, source);
            if !background.dragging && *hud_scale > 0 {
                let items = render::hud_items(cursor, self.config.no_confirm);
                render::draw_hud(canvas, &style, &items, *hud_scale);
            }
            *painted = Some(background);
            render::draw_overlay(canvas, source, None, cur.as_ref());
            vec![full]
        } else {
            let damage = render::overlay_damage(shown.as_ref(), cur.as_ref());
            if damage.iter().all(DirtyRect::is_empty) {
                return None;
            }
            render::draw_overlay(canvas, source, shown.as_ref(), cur.as_ref());
            damage
        };
        *shown = cur;
        Some(damage)
    }

    /// Repaints and uploads the dirty surfaces, updates the cursor.
    fn flush(&self) {
        if !self.style_final.get()
            && let Some(style) = crate::theme::overlay_style_now()
        {
            self.style.set(style);
            self.style_final.set(true);
            for surface in self.surfaces.borrow_mut().iter_mut() {
                surface.background = None;
            }
            self.mark_all_dirty();
        }
        let dirty: Vec<usize> = {
            let mut flags = self.dirty.borrow_mut();
            let list = flags
                .iter()
                .enumerate()
                .filter(|(_, flag)| **flag)
                .map(|(index, _)| index)
                .collect();
            flags.iter_mut().for_each(|flag| *flag = false);
            list
        };
        for index in dirty {
            let Some(damage) = self.paint(index) else {
                continue;
            };
            let surfaces = self.surfaces.borrow();
            let surface = &surfaces[index];
            if let Some(window) = &surface.window
                && let Err(error) = window.update(&surface.canvas, &damage)
            {
                log::warn!("overlay upload on {}: {error}", surface.info.name);
            }
        }
        if self.cursor_dirty.replace(false) {
            let selector = self.selector.borrow();
            let hit = if selector.phase == Phase::Scroll {
                selector.scroll_bar_hit()
            } else {
                None
            };
            let shape = selector.cursor_shape(hit);
            for surface in self.surfaces.borrow().iter() {
                if let Some(window) = &surface.window {
                    window.set_cursor(shape);
                }
            }
        }
    }
}

/// `fmt.Errorf("region selection: %w", err)` of `captureRegion`: every error of the selector proper carries this
/// prefix, in the message and in the JSON `error` field alike.
fn region_selection_error(error: String) -> String {
    format!("region selection: {error}")
}

impl<'a> RegionSelector<'a> {
    pub fn new(session: &'a Session, config: &'a Config) -> RegionSelector<'a> {
        RegionSelector { session, config }
    }

    /// `captureRegion` + `RegionSelector.Run`: the lock, the reset, the handshake, the frozen frames, the windows, the
    /// input loop (and the scroll phase in scroll mode); `Ok(None)` when cancelled; with `--geometry` a geometry
    /// result; else the crop of the frozen frame (or the stitched image). Saves the last region as DMS does.
    pub fn run(self) -> Result<Option<CaptureResult>, String> {
        let config = self.config;
        let _lock = if config.allow_multiple {
            None
        } else {
            crate::lock::lock_selection_overlay()?
        };
        if config.reset
            && let Err(error) = crate::state::save_last_region(Region::default())
        {
            log::debug!("failed to reset last region: {error}");
        }
        crate::shell_ipc::selector_hook(true);
        struct EndHook;
        impl Drop for EndHook {
            fn drop(&mut self) {
                crate::shell_ipc::selector_hook(false);
            }
        }
        let _end_hook = EndHook;
        crate::theme::prefetch_overlay_style();
        // The lock's error above stays as it is; everything from here on is `region selection: ...`.
        self.select().map_err(region_selection_error)
    }

    /// `RegionSelector.Run`: the last region, the frozen frames, the windows, the input loop (and the scroll phase in
    /// scroll mode).
    fn select(&self) -> Result<Option<CaptureResult>, String> {
        let config = self.config;
        let session = self.session;
        let pre_select = if config.reset {
            Region::default()
        } else {
            crate::state::last_region()
        };
        let surfaces = pre_capture(session, &session.outputs(), &config.hud)?;
        if surfaces.is_empty() {
            return Err("pre-capture: no output could be captured".to_owned());
        }
        let geometries: Vec<SurfaceGeometry> = surfaces
            .iter()
            .map(|surface| SurfaceGeometry {
                name: surface.info.name.clone(),
                x: surface.info.x,
                y: surface.info.y,
                logical_width: surface.info.width,
                logical_height: surface.info.height,
                buffer_width: surface.with_cursor.width,
                buffer_height: surface.with_cursor.height,
                // `captureForSurface`: the scale is buffer pixels per logical pixel.
                scale: if surface.info.width > 0 {
                    f64::from(surface.with_cursor.width) / f64::from(surface.info.width)
                } else {
                    surface.info.scale
                },
                transform: surface.info.transform,
            })
            .collect();
        let selector = Selector::new(
            geometries,
            config.snap_targets.clone(),
            pre_select,
            config.cursor == CursorMode::On,
            config.no_confirm,
            config.geometry,
            config.mode == Mode::Scroll,
        );
        let (style, style_final) = match crate::theme::overlay_style_within(STYLE_WAIT) {
            Some(style) => (style, true),
            None => (DEFAULT_OVERLAY_STYLE, false),
        };
        let count = surfaces.len();
        let run = Rc::new(Run {
            config: config.clone(),
            selector: RefCell::new(selector),
            surfaces: RefCell::new(surfaces),
            dirty: RefCell::new(vec![true; count]),
            cursor_dirty: Cell::new(true),
            finish_requested: Cell::new(false),
            outcome: RefCell::new(None),
            waker: RefCell::new(None),
            style: Cell::new(style),
            style_final: Cell::new(style_final),
            scroll: RefCell::new(None),
            focus: RefCell::new(None),
            binds: RefCell::new(None),
        });

        // SIGTERM, SIGINT and SIGHUP end the run as an error through the clean-up below (the windows closed, the
        // error reported). Without a handler the loop only records a quit request (SIGHUP: the session's handler does,
        // outside this phase), and that request fails every later `block_on` at once, so the run would end without
        // its clean-up and with a loop error instead of the signal's name.
        let hangup = crate::session::HangupGuard::take();
        let mut termination: Vec<Registration> = Vec::new();
        for (signal, name) in TERMINATION_SIGNALS {
            let weak = Rc::downgrade(&run);
            match session.app.event_loop().add_signal(signal, move |_| {
                if let Some(run) = weak.upgrade() {
                    run.end(Outcome::Error(format!("interrupted by {name}")));
                }
            }) {
                Ok(registration) => termination.push(registration),
                Err(error) => log::warn!("{name} not handled: {error}"),
            }
        }

        // Paint first, then show: the first frame of every window is the overlay.
        for index in 0..count {
            run.paint(index);
        }
        run.dirty
            .borrow_mut()
            .iter_mut()
            .for_each(|flag| *flag = false);
        let mut subscriptions = Vec::new();
        for index in 0..count {
            let (screen, canvas) = {
                let surfaces = run.surfaces.borrow();
                (
                    surfaces[index].info.screen.clone(),
                    surfaces[index].canvas.clone(),
                )
            };
            let window = match CanvasWindow::new(&session.app, &screen, NAMESPACE, &canvas) {
                Ok(window) => window,
                Err(error) => {
                    close_windows(&run);
                    return Err(format!("create surfaces: {error}"));
                }
            };
            let weak = Rc::downgrade(&run);
            subscriptions.push(window.on_input(move |event| {
                if let Some(run) = weak.upgrade() {
                    let reaction = run.selector.borrow_mut().handle_input(index, event);
                    run.apply(reaction);
                }
            }));
            let weak = Rc::downgrade(&run);
            window.window().on_closed(move |_| {
                if let Some(run) = weak.upgrade() {
                    run.end(Outcome::Cancel);
                }
            });
            window.set_cursor(hypertk::input::CursorShape::Crosshair);
            run.surfaces.borrow_mut()[index].window = Some(window);
        }

        // The overlay colours repaint the windows when they arrive after the first paint.
        let style_task: Option<Task<()>> = (!run.style_final.get()).then(|| {
            let weak = Rc::downgrade(&run);
            session.app.event_loop().spawn_local(async move {
                loop {
                    hypertk::core::sleep(Duration::from_millis(20)).await;
                    let Some(run) = weak.upgrade() else { return };
                    if crate::theme::overlay_style_now().is_some() {
                        run.wake();
                        return;
                    }
                }
            })
        });

        let mut scroll_tasks: Vec<Task<()>> = Vec::new();
        let mut signals: Vec<Registration> = Vec::new();
        let interactive = session.block_on(poll_fn(|cx| {
            *run.waker.borrow_mut() = Some(cx.waker().clone());
            if run.finish_requested.replace(false) && run.outcome.borrow().is_none() {
                finish_requested(session, &run, &mut scroll_tasks, &mut signals);
            }
            if let Some(outcome) = run.outcome.borrow().clone() {
                return Poll::Ready(outcome);
            }
            run.flush();
            Poll::Pending
        }));
        // Every way out of the phase (confirm, cancel, an error, SIGTERM/SIGINT/SIGHUP) comes here: the global
        // Return/Escape binds are reset first, while SIGUSR1/SIGUSR2 still have their handlers (a key pressed during the
        // reset only repeats the end) and before a termination signal may end the process the default way.
        let binds = run.binds.borrow_mut().take();
        if let Some(binds) = binds
            && let Err(error) = session.block_on(binds.end())
        {
            log::warn!("the scroll phase's global Return/Escape binds were not reset: {error}");
        }
        drop(style_task);
        // The capture task and the focus task end with the phase.
        drop(scroll_tasks);
        drop(signals);
        drop(run.focus.borrow_mut().take());
        close_windows(&run);
        drop(subscriptions);
        // Only now may a termination signal end the process the default way (the loop's quit request).
        drop(termination);
        drop(hangup);

        let outcome = interactive?;
        match outcome {
            Outcome::Cancel => Ok(None),
            Outcome::Error(error) => Err(error),
            Outcome::Finish => finish(&run, config),
        }
    }
}

/// `preCaptureAllOutputs`: every output with and without the cursor, concurrently; outputs whose capture failed are
/// left out (DMS leaves their surfaces blank).
fn pre_capture(
    session: &Session,
    outputs: &[OutputInfo],
    hud: &str,
) -> Result<Vec<Surface>, String> {
    let event_loop = session.app.event_loop();
    let mut tasks = Vec::new();
    for output in outputs {
        let Some(proxy) = output.screen.wl_output().and_then(|o| o.proxy()) else {
            continue;
        };
        for cursor in [true, false] {
            let capture = session.capture.clone();
            let proxy = proxy.clone();
            tasks.push(event_loop.spawn_local(async move {
                capture
                    .screenshot(
                        CaptureSource::Output(proxy),
                        None,
                        ScreenshotOptions {
                            paint_cursor: cursor,
                        },
                    )
                    .await
            }));
        }
    }
    let results = session.block_on(async move {
        let mut results = Vec::new();
        for task in tasks {
            results.push(task.await);
        }
        results
    })?;
    let mut results = results.into_iter();
    let mut surfaces = Vec::new();
    for output in outputs {
        if output.screen.wl_output().and_then(|o| o.proxy()).is_none() {
            continue;
        }
        let (Some(with), Some(without)) = (results.next(), results.next()) else {
            break;
        };
        let (with, without) = match (with, without) {
            (Ok(with), Ok(without)) => (with.pixmap, Some(without.pixmap)),
            (Ok(with), Err(error)) => {
                log::warn!("pre-capture of {} without cursor: {error}", output.name);
                (with.pixmap, None)
            }
            (Err(error), Ok(without)) => {
                log::warn!("pre-capture of {} with cursor: {error}", output.name);
                (without.pixmap, None)
            }
            (Err(error), Err(_)) => {
                log::error!("screencopy of {} failed: {error}", output.name);
                continue;
            }
        };
        let hud_scale = render::hud_scale(
            hud,
            if output.width > 0 {
                f64::from(with.width) / f64::from(output.width)
            } else {
                output.scale
            },
        );
        surfaces.push(Surface {
            info: output.clone(),
            canvas: Pixmap::new(with.width, with.height),
            with_cursor: with,
            without_cursor: without,
            window: None,
            shown: None,
            background: None,
            hud_scale,
        });
    }
    Ok(surfaces)
}

fn close_windows(run: &Run) {
    for surface in run.surfaces.borrow_mut().iter_mut() {
        if let Some(window) = surface.window.take() {
            window.close();
        }
    }
}

/// `finishSelection` when it was asked for: a geometry or a crop ends the phase; in scroll mode the selection
/// becomes the scroll phase's hole; in the scroll phase it ends with the stitched image.
fn finish_requested(
    session: &Session,
    run: &Rc<Run>,
    tasks: &mut Vec<Task<()>>,
    signals: &mut Vec<Registration>,
) {
    let (phase, copy_only, scroll_mode) = {
        let selector = run.selector.borrow();
        (selector.phase, selector.copy_only, selector.scroll_mode)
    };
    if run.config.geometry {
        run.end(Outcome::Finish);
        return;
    }
    if phase == Phase::Scroll {
        let rows = run.scroll.borrow().as_ref().map_or(0, |s| s.stitch.rows());
        run.end(if rows == 0 {
            Outcome::Cancel
        } else {
            Outcome::Finish
        });
        return;
    }
    if scroll_mode && !copy_only {
        if let Err(error) = enter_scroll_phase(session, run, tasks, signals) {
            run.end(Outcome::Error(error));
        }
        return;
    }
    run.end(Outcome::Finish);
}

/// `enterScrollPhase`.
fn enter_scroll_phase(
    session: &Session,
    run: &Rc<Run>,
    tasks: &mut Vec<Task<()>>,
    signals: &mut Vec<Registration>,
) -> Result<(), String> {
    let (surface, x, y, w, h, transform, scale) = {
        let mut selector = run.selector.borrow_mut();
        selector.clamp_selection_to_surface();
        let Some((surface, x, y, w, h)) = selector.selection_device_rect() else {
            drop(selector);
            run.end(Outcome::Cancel);
            return Ok(());
        };
        let geometry = &selector.surfaces[surface];
        (surface, x, y, w, h, geometry.transform, geometry.scale)
    };
    if transform != 0 {
        return Err("scroll capture does not support rotated outputs".to_owned());
    }
    if w < 1 || h < 1 {
        return Err("empty scroll capture region".to_owned());
    }
    let (cx, cy, cw, ch) = crate::scroll::capture_rect(scale, x, y, w, h);
    let hole = DirtyRect {
        x1: x,
        y1: y,
        x2: x + w,
        y2: y + h,
    };
    let (canvas_w, canvas_h, info) = {
        let surfaces = run.surfaces.borrow();
        let s = &surfaces[surface];
        (
            s.canvas.width as i32,
            s.canvas.height as i32,
            s.info.clone(),
        )
    };
    let layout = crate::scroll::layout(hole, canvas_w, canvas_h, scale, 0);
    {
        let mut selector = run.selector.borrow_mut();
        selector.scroll = Some(layout.clone());
        selector.phase = Phase::Scroll;
    }
    *run.scroll.borrow_mut() = Some(ScrollState {
        surface,
        capture: IRect::new(cx, cy, cw, ch),
        hole,
        scale,
        stitch: ScrollStitch::default(),
        frame_size: None,
        failures: 0,
    });
    set_input_passthrough(run, surface, &layout);

    // DMS (`enterHyprlandScrollInput`) hands the keyboard back to the application, since the compositor routes pointer
    // input to exclusive-keyboard layers, and takes Enter/Escape back through temporary global binds that signal this
    // process. Here the windows take the keyboard on demand and the application under the hole is focused; Return and
    // Escape are bound globally for the phase through HyperWM's `keyword` (scroll/binds.rs: they run this program's
    // `scroll-confirm`/`scroll-cancel`, which send SIGUSR1/SIGUSR2) and reset when it ends (`select`). When HyperWM
    // refuses the binds, Return/Escape reach the selector only while one of its windows has the keyboard (after a
    // click on the bar). SIGUSR1 and SIGUSR2 finish and cancel the phase for whoever sends them.
    log::info!("{}", crate::scroll::PHASE_STARTED_LOG);
    if let Some(hyperwm) = &session.hyperwm {
        let event_loop = session.app.event_loop();
        let program = std::env::current_exe();
        match program
            .as_ref()
            .ok()
            .and_then(|program| crate::scroll::binds::bind_requests(program, std::process::id()))
        {
            Some(requests) => {
                *run.binds.borrow_mut() = Some(ScrollBinds::start(
                    &event_loop,
                    Rc::new(hyperwm.ipc()),
                    requests,
                ));
            }
            None => {
                let program = match &program {
                    Ok(path) => format!("{path:?} cannot be bound"),
                    Err(error) => format!("unknown: {error}"),
                };
                log::warn!(
                    "the scroll phase's global Return/Escape binds were not set (this program's path {program}); \
                     Return and Escape work only while a capture window has the keyboard"
                );
            }
        }
        for s in run.surfaces.borrow().iter() {
            if let Some(window) = &s.window {
                window.set_keyboard(KeyboardInteractivity::OnDemand);
            }
        }
        for (signal, outcome) in [(Signal::Usr1, true), (Signal::Usr2, false)] {
            let weak = Rc::downgrade(run);
            match event_loop.add_signal(signal, move |_| {
                if let Some(run) = weak.upgrade() {
                    if outcome {
                        run.finish_requested.set(true);
                        run.wake();
                    } else {
                        run.end(Outcome::Cancel);
                    }
                }
            }) {
                Ok(registration) => signals.push(registration),
                Err(error) => log::warn!("scroll signals: {error}"),
            }
        }
        let centre_x = (f64::from(info.x) + f64::from(x + w / 2) / scale) as i32;
        let centre_y = (f64::from(info.y) + f64::from(y + h / 2) / scale) as i32;
        let hyperwm = hyperwm.clone();
        *run.focus.borrow_mut() = Some(event_loop.spawn_local(async move {
            let ipc = hyperwm.ipc();
            if let Ok(clients) = ipc.clients().await
                && let Some(client) = crate::hyperwm::window_at(&clients, centre_x, centre_y)
            {
                let args = crate::hyperwm::focus_args(&client.address.to_string());
                if let Err(error) = hyperwm.dispatch(&args).await {
                    log::debug!("focus for scrolling: {error}");
                }
            }
        }));
    }

    let weak = Rc::downgrade(run);
    let capture = session.capture.clone();
    let proxy = info
        .screen
        .wl_output()
        .and_then(|o| o.proxy())
        .ok_or_else(|| format!("output {} is gone", info.name))?;
    let interval = Duration::from_millis(u64::from(run.config.interval_ms.max(1)));
    tasks.push(session.app.event_loop().spawn_local(async move {
        loop {
            let Some(run) = weak.upgrade() else { return };
            if run.outcome.borrow().is_some() {
                return;
            }
            let (full, rect) = match run.scroll.borrow().as_ref() {
                Some(state) => (state.stitch.full(), state.capture),
                None => return,
            };
            drop(run);
            if full {
                hypertk::core::sleep(interval).await;
                continue;
            }
            let shot = capture
                .screenshot(
                    CaptureSource::Output(proxy.clone()),
                    Some(rect),
                    ScreenshotOptions::default(),
                )
                .await;
            let Some(run) = weak.upgrade() else { return };
            if run.outcome.borrow().is_some() {
                return;
            }
            let duplicate = scroll_frame(&run, shot);
            drop(run);
            if duplicate {
                hypertk::core::sleep(interval).await;
            }
        }
    }));
    run.mark_all_dirty();
    run.cursor_dirty.set(true);
    run.wake();
    Ok(())
}

/// `handleScrollFrame` for one capture; whether to wait an interval (a still frame, or a failure).
fn scroll_frame(
    run: &Rc<Run>,
    shot: Result<hypertk_svc_wayland::Screenshot, hypertk_svc_wayland::Error>,
) -> bool {
    let mut scroll = run.scroll.borrow_mut();
    let Some(state) = scroll.as_mut() else {
        return true;
    };
    let shot = match shot {
        Ok(shot) => shot,
        Err(error) => {
            state.failures += 1;
            log::debug!("scroll frame: {error}");
            if state.failures >= MAX_FAILURES {
                let failures = state.failures;
                drop(scroll);
                run.end(Outcome::Error(format!(
                    "screencopy failed {failures} consecutive times"
                )));
            }
            return true;
        }
    };
    state.failures = 0;
    let size = (shot.pixmap.width, shot.pixmap.height);
    match state.frame_size {
        None => state.frame_size = Some(size),
        Some(known) if known != size => {
            drop(scroll);
            run.end(Outcome::Error(
                "output changed during scroll capture".to_owned(),
            ));
            return true;
        }
        Some(_) => {}
    }
    let stride = size.0 as usize * 4;
    let observation = state.stitch.observe(&shot.pixmap.data, stride);
    if observation.added > 0 {
        let surface = state.surface;
        let rows = state.stitch.rows() as i32;
        let (hole, scale) = (state.hole, state.scale);
        drop(scroll);
        let (canvas_w, canvas_h) = {
            let surfaces = run.surfaces.borrow();
            (
                surfaces[surface].canvas.width as i32,
                surfaces[surface].canvas.height as i32,
            )
        };
        let layout = layout_with_frame(hole, canvas_w, canvas_h, scale, size.0 as i32, rows);
        let changed = {
            let mut selector = run.selector.borrow_mut();
            let old = selector.scroll.replace(layout.clone());
            old.map(|o| (o.preview, o.bar)) != Some((layout.preview, layout.bar))
        };
        if changed {
            set_input_passthrough(run, surface, &layout);
        }
        if let Some(flag) = run.dirty.borrow_mut().get_mut(surface) {
            *flag = true;
        }
        run.wake();
    }
    observation.duplicate
}

/// `setInputPassthrough`: only the bar and the preview of the selection's output take input.
fn set_input_passthrough(run: &Run, selection_surface: usize, layout: &ScrollLayout) {
    let surfaces = run.surfaces.borrow();
    for (index, surface) in surfaces.iter().enumerate() {
        let Some(window) = &surface.window else {
            continue;
        };
        if index != selection_surface || surface.canvas.width == 0 || surface.info.width <= 0 {
            window.set_input_region(Some(&[]));
            continue;
        }
        let sx = f64::from(surface.info.width) / f64::from(surface.canvas.width);
        let sy = f64::from(surface.info.height) / f64::from(surface.canvas.height);
        let logical = |r: &DirtyRect| {
            Rect::new(
                (f64::from(r.x1) * sx) as i32 as f32,
                (f64::from(r.y1) * sy) as i32 as f32,
                ((f64::from(r.x2 - r.x1) * sx) as i32 + 1) as f32,
                ((f64::from(r.y2 - r.y1) * sy) as i32 + 1) as f32,
            )
        };
        let mut region = vec![logical(&layout.bar)];
        if let Some(preview) = &layout.preview {
            region.push(logical(preview));
        }
        window.set_input_region(Some(&region));
    }
}

/// The result of a finished phase (`RegionSelector.Run`'s tail, `finishSelection`, `finishScroll`).
fn finish(run: &Run, config: &Config) -> Result<Option<CaptureResult>, String> {
    let selector = run.selector.borrow();
    if config.geometry {
        return Ok(selector.selected_logical_geometry().map(geometry_result));
    }
    if selector.phase == Phase::Scroll {
        let scroll = run.scroll.borrow();
        let Some(state) = scroll.as_ref() else {
            return Ok(None);
        };
        let (Some(stitcher), Some((width, _))) = (state.stitch.stitcher.as_ref(), state.frame_size)
        else {
            return Ok(None);
        };
        let geometry = &selector.surfaces[state.surface];
        let hole = state.hole;
        let region = logical_region_from_device_pixels(
            geometry,
            hole.x1,
            hole.y1,
            hole.x2 - hole.x1,
            hole.y2 - hole.y1,
        );
        let result = CaptureResult {
            pixmap: Pixmap {
                width,
                height: stitcher.rows() as u32,
                data: stitcher.canvas.clone(),
            },
            region: region.clone(),
            scale: geometry.scale,
            cicp: None,
            copy_only: selector.copy_only,
        };
        save_last_region(&region);
        return Ok(Some(result));
    }
    let surfaces = run.surfaces.borrow();
    let show_cursor = selector.show_captured_cursor;
    if selector.spans_outputs() {
        return Ok(finish_across_outputs(&selector, &surfaces, show_cursor));
    }
    let Some((index, x, y, w, h)) = selector.selection_device_rect() else {
        return Ok(None);
    };
    let source = surfaces[index].source(show_cursor);
    let pixmap = crop(source, x, y, w, h);
    let geometry = &selector.surfaces[index];
    let region = logical_region_from_device_pixels(geometry, x, y, w, h);
    save_last_region(&region);
    Ok(Some(CaptureResult {
        pixmap,
        region,
        scale: geometry.scale,
        cicp: None,
        copy_only: selector.copy_only,
    }))
}

/// `SaveLastRegion` after a capture whose region has an output.
fn save_last_region(region: &Region) {
    if region.output.is_empty() {
        return;
    }
    if let Err(error) = crate::state::save_last_region(region.clone()) {
        log::debug!("failed to save last region: {error}");
    }
}

/// The device rectangle of a frame (pixels outside it transparent).
fn crop(source: &Pixmap, x: i32, y: i32, w: i32, h: i32) -> Pixmap {
    let mut out = Pixmap::new(w.max(0) as u32, h.max(0) as u32);
    let (sw, sh) = (source.width as i32, source.height as i32);
    for row in 0..h {
        let sy = y + row;
        if sy < 0 || sy >= sh {
            continue;
        }
        for column in 0..w {
            let sx = x + column;
            if sx < 0 || sx >= sw {
                continue;
            }
            let s = (sy as usize * sw as usize + sx as usize) * 4;
            let d = (row as usize * w as usize + column as usize) * 4;
            out.data[d..d + 4].copy_from_slice(&source.data[s..s + 4]);
        }
    }
    out
}

/// `finishSelectionAcrossOutputs`: each output's piece blitted onto the selection's grid.
fn finish_across_outputs(
    selector: &Selector,
    surfaces: &[Surface],
    show_cursor: bool,
) -> Option<CaptureResult> {
    let (primary, [x1, y1, x2, y2], [min_x, min_y, max_x, max_y]) = selector.extent_rects()?;
    let (width, height) = (x2 - x1, y2 - y1);
    if width <= 0 || height <= 0 {
        return None;
    }
    let base = &selector.surfaces[primary];
    let ext_scale_x = f64::from(base.buffer_width) / f64::from(base.logical_width);
    let ext_scale_y = f64::from(base.buffer_height) / f64::from(base.logical_height);
    let mut composite = Pixmap::new(width as u32, height as u32);
    for (index, surface) in surfaces.iter().enumerate() {
        let geometry = &selector.surfaces[index];
        if geometry.logical_width <= 0
            || geometry.logical_height <= 0
            || !selector.extent_touches(index)
        {
            continue;
        }
        let source = surface.source(show_cursor);
        let (ox, oy) = (f64::from(geometry.x), f64::from(geometry.y));
        let ix1 = min_x.max(ox);
        let iy1 = min_y.max(oy);
        let ix2 = max_x.min(ox + f64::from(geometry.logical_width));
        let iy2 = max_y.min(oy + f64::from(geometry.logical_height));
        let sx = f64::from(source.width) / f64::from(geometry.logical_width);
        let sy = f64::from(source.height) / f64::from(geometry.logical_height);
        let (sw, sh) = (source.width as i32, source.height as i32);
        let src_x = (((ix1 - ox) * sx).floor() as i32).clamp(0, sw);
        let src_y = (((iy1 - oy) * sy).floor() as i32).clamp(0, sh);
        let src_right = (((ix2 - ox) * sx).ceil() as i32).clamp(0, sw);
        let src_bottom = (((iy2 - oy) * sy).ceil() as i32).clamp(0, sh);
        let dst_x = ((ix1 - min_x) * ext_scale_x).round() as i32;
        let dst_y = ((iy1 - min_y) * ext_scale_y).round() as i32;
        let dst_right = ((ix2 - min_x) * ext_scale_x).round() as i32;
        let dst_bottom = ((iy2 - min_y) * ext_scale_y).round() as i32;
        blit_piece(
            &mut composite,
            source,
            (src_x, src_y, src_right - src_x, src_bottom - src_y),
            (dst_x, dst_y, dst_right - dst_x, dst_bottom - dst_y),
        );
    }
    Some(CaptureResult {
        pixmap: composite,
        region: Region {
            x: x1 + base.x,
            y: y1 + base.y,
            width,
            height,
            // A region across outputs cannot be replayed by the single-output `last` mode.
            output: String::new(),
        },
        scale: base.scale,
        cicp: None,
        copy_only: selector.copy_only,
    })
}

/// `blitSelectionPiece`: nearest neighbour from a source rectangle into a destination rectangle.
fn blit_piece(
    dst: &mut Pixmap,
    src: &Pixmap,
    from: (i32, i32, i32, i32),
    to: (i32, i32, i32, i32),
) {
    let (src_x, src_y, src_w, src_h) = from;
    let (dst_x, dst_y, dst_w, dst_h) = to;
    if src_w <= 0 || src_h <= 0 || dst_w <= 0 || dst_h <= 0 {
        return;
    }
    let (dw, dh) = (dst.width as i32, dst.height as i32);
    let (sw, sh) = (src.width as i32, src.height as i32);
    for y in 0..dst_h {
        let cy = dst_y + y;
        if cy < 0 || cy >= dh {
            continue;
        }
        let sy = src_y + y * src_h / dst_h;
        for x in 0..dst_w {
            let cx = dst_x + x;
            if cx < 0 || cx >= dw {
                continue;
            }
            let sx = src_x + x * src_w / dst_w;
            if sx < 0 || sy < 0 || sx >= sw || sy >= sh {
                continue;
            }
            let s = (sy as usize * sw as usize + sx as usize) * 4;
            let d = (cy as usize * dw as usize + cx as usize) * 4;
            dst.data[d..d + 4].copy_from_slice(&src.data[s..s + 4]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every signal that ends the process by default, and that the user or the session may send during the
    /// interactive phase, is handled by the phase (its clean-up closes the windows and reports the signal).
    #[test]
    fn the_phase_handles_sighup_sigterm_and_sigint() {
        let signals: Vec<Signal> = TERMINATION_SIGNALS
            .iter()
            .map(|(signal, _)| *signal)
            .collect();
        assert_eq!(signals, [Signal::Term, Signal::Int, Signal::Hup]);
        for (signal, name) in TERMINATION_SIGNALS {
            assert_eq!(format!("SIG{}", format!("{signal:?}").to_uppercase()), name);
        }
    }

    #[test]
    fn selector_errors_carry_the_region_selection_prefix() {
        // screenshot.go's captureRegion wraps what `Run` returns; the lock's error (before `Run`) stays as it is.
        assert_eq!(
            super::region_selection_error(
                "scroll capture does not support rotated outputs".to_owned()
            ),
            "region selection: scroll capture does not support rotated outputs"
        );
        assert_eq!(
            super::region_selection_error("screencopy failed 5 consecutive times".to_owned()),
            "region selection: screencopy failed 5 consecutive times"
        );
    }

    fn numbered(width: u32, height: u32) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height);
        for (i, px) in pixmap.data.chunks_mut(4).enumerate() {
            px.copy_from_slice(&[(i % 256) as u8, (i / 256) as u8, 7, 255]);
        }
        pixmap
    }

    #[test]
    fn crops_are_exact_and_padded() {
        let frame = numbered(10, 5);
        let piece = crop(&frame, 2, 1, 3, 2);
        assert_eq!((piece.width, piece.height), (3, 2));
        assert_eq!(&piece.data[..4], &frame.data[(10 + 2) * 4..][..4]);
        assert_eq!(
            &piece.data[(3 + 2) * 4..][..4],
            &frame.data[(2 * 10 + 4) * 4..][..4]
        );
        let outside = crop(&frame, 9, 4, 2, 2);
        assert_eq!(&outside.data[..4], &frame.data[(4 * 10 + 9) * 4..][..4]);
        assert_eq!(&outside.data[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn blits_scale_by_nearest_neighbour() {
        let src = numbered(4, 1);
        let mut dst = Pixmap::new(8, 1);
        blit_piece(&mut dst, &src, (0, 0, 4, 1), (0, 0, 8, 1));
        let reds: Vec<u8> = dst.data.chunks(4).map(|px| px[0]).collect();
        assert_eq!(reds, [0, 0, 1, 1, 2, 2, 3, 3]);
        let mut half = Pixmap::new(2, 1);
        blit_piece(&mut half, &src, (0, 0, 4, 1), (0, 0, 2, 1));
        assert_eq!((half.data[0], half.data[4]), (0, 2));
    }
}
