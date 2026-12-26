// hyper-shell, no QML counterpart: what every capture needs from HyperTK, opened once: the App, its screens, the
// screenshot service, the output colour descriptions and Hyprland's IPC (DMS's Screenshoter connected to Wayland and
// ran hyprctl instead).
//
// Owner: app-screenshot.

use std::cell::Cell;
use std::future::Future;
use std::time::{Duration, Instant};

use hypertk::core::geom::IRect;
use hypertk::core::{Registration, Signal};
use hypertk::image::Pixmap;
use hypertk::screens::OutputTransform;
use hypertk::{App, AppOptions, Screen, untracked};
use hypertk_svc_hyprland::{ConnectionState, Hyprland};
use hypertk_svc_wayland::{
    Capture, CaptureSource, ImageDescription, OutputColors, ScreenshotOptions,
};

use crate::config::Region;

/// How long opening waits for Hyprland's first fetch.
const HYPRLAND_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a colour description may take.
const DESCRIPTION_TIMEOUT: Duration = Duration::from_secs(1);

/// An output as the capture code sees it (DMS's `WaylandOutput` after `bounds()` and `effectiveScale()`).
#[derive(Clone)]
pub struct OutputInfo {
    /// The connector name (`DP-1`).
    pub name: String,
    /// The logical rectangle in the global layout: Hyprland's monitor geometry
    /// (`hyprland::monitor_geometry`), else `Screen::logical_geometry()`.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Hyprland's scale, else `Screen::scale()`.
    pub scale: f64,
    /// `wl_output.transform` (0..=7) as Hyprland reports it.
    pub transform: i32,
    /// The HyperTK screen (its `wl_output` is the capture source).
    pub screen: Screen,
}

impl OutputInfo {
    /// The rectangle as a `Region` with the output's name (`bounds()`).
    pub fn bounds(&self) -> crate::config::Region {
        Region {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            output: self.name.clone(),
        }
    }

    /// `region` (global logical) as an output-local logical rectangle, the form `Capture::screenshot` takes.
    pub fn local(&self, region: &crate::config::Region) -> IRect {
        IRect::new(
            region.x - self.x,
            region.y - self.y,
            region.width,
            region.height,
        )
    }
}

/// `wl_output.transform`'s protocol value.
fn transform_value(transform: OutputTransform) -> i32 {
    match transform {
        OutputTransform::Normal => 0,
        OutputTransform::Rotate90 => 1,
        OutputTransform::Rotate180 => 2,
        OutputTransform::Rotate270 => 3,
        OutputTransform::Flipped => 4,
        OutputTransform::Flipped90 => 5,
        OutputTransform::Flipped180 => 6,
        OutputTransform::Flipped270 => 7,
    }
}

/// The signals only the App's loop takes, besides SIGTERM and SIGINT (which `EventLoop::new` blocks): SIGUSR1 and
/// SIGUSR2, which the scroll phase's global Return/Escape binds send, and SIGHUP, which must not end the process while
/// those binds exist (the interactive phase ends its run and removes them first; see [`HangupGuard`]).
const LOOP_SIGNALS: [Signal; 3] = [Signal::Usr1, Signal::Usr2, Signal::Hup];

/// Blocks [`LOOP_SIGNALS`] in the main thread before the App starts its threads, which inherit the mask: only the
/// loop's signalfd may take them (a thread that does not block them would die of their default action, the process
/// with it, leaving the scroll phase's binds in Hyprland). A short-lived loop's `add_signal` does the blocking;
/// removing the handler leaves the mask as it is.
fn block_loop_signals() {
    match hypertk::core::EventLoop::new() {
        Ok(event_loop) => {
            for signal in LOOP_SIGNALS {
                if let Err(error) = event_loop.add_signal(signal, |_| {}) {
                    log::warn!("{signal:?} not blocked: {error}");
                }
            }
        }
        Err(error) => log::warn!("the loop's signals not blocked: {error}"),
    }
}

thread_local! {
    /// How many [`HangupGuard`]s live on this thread.
    static HANGUP_TAKEN: Cell<u32> = const { Cell::new(0) };
}

/// While it lives, SIGHUP belongs to the interactive phase (its own handler ends the run through the clean-up, the
/// scroll phase's binds removed); otherwise SIGHUP quits the App's loop as its default action would end the process
/// (exit code 129, as the loop treats SIGTERM without a handler: 143).
pub struct HangupGuard(());

impl HangupGuard {
    pub fn take() -> HangupGuard {
        HANGUP_TAKEN.with(|taken| taken.set(taken.get() + 1));
        HangupGuard(())
    }
}

impl Drop for HangupGuard {
    fn drop(&mut self) {
        HANGUP_TAKEN.with(|taken| taken.set(taken.get().saturating_sub(1)));
    }
}

/// SIGHUP outside the interactive phase: the loop's quit request (code 129).
fn handle_hangup(event_loop: &hypertk::core::EventLoop) -> std::io::Result<Registration> {
    event_loop.add_signal(Signal::Hup, |_| {
        if HANGUP_TAKEN.with(Cell::get) == 0
            && let Some(event_loop) = hypertk::core::EventLoop::current()
        {
            event_loop.quit(128 + Signal::Hup.number());
        }
    })
}

/// The opened session.
pub struct Session {
    pub app: App,
    pub capture: Capture,
    /// `None` without `wp_color_manager_v1`.
    pub colors: Option<OutputColors>,
    /// `None` outside Hyprland (no instance signature or no socket).
    pub hyprland: Option<Hyprland>,
    /// SIGHUP's handler outside the interactive phase.
    _hangup: Option<Registration>,
}

impl Session {
    /// Creates the App (app id `hyper-screenshot`, accessibility off), the capture service, the colour descriptions
    /// and the Hyprland connection, and waits until the screens and Hyprland's monitors are known.
    pub fn open() -> Result<Session, String> {
        block_loop_signals();
        let app = App::new(AppOptions {
            app_id: "hyper-screenshot".to_owned(),
            disable_accessibility: true,
            ..AppOptions::default()
        })
        .map_err(|error| format!("wayland connect: {error}"))?;
        let conn = app.connection();
        // The outputs' names and xdg-output geometry arrive after the App's first roundtrip.
        if let Err(error) = conn.roundtrip() {
            return Err(format!("roundtrip: {error}"));
        }
        let globals = app.globals();
        let capture = Capture::new(&conn, &globals, app.renderer(), &app.vulkan())
            .map_err(|error| error.to_string())?;
        let colors = match OutputColors::new(&conn, &globals) {
            Ok(colors) => Some(colors),
            Err(error) => {
                log::debug!("no colour management: {error}");
                None
            }
        };
        let hangup = match handle_hangup(&app.event_loop()) {
            Ok(registration) => Some(registration),
            Err(error) => {
                log::warn!("SIGHUP not handled: {error}");
                None
            }
        };
        let mut session = Session {
            app,
            capture,
            colors,
            hyprland: None,
            _hangup: hangup,
        };
        match Hyprland::connect(&session.app.event_loop()) {
            Ok(hyprland) => {
                let connected = session.run_until(HYPRLAND_TIMEOUT, || {
                    hyprland.state() == ConnectionState::Connected
                });
                if connected {
                    session.hyprland = Some(hyprland);
                } else {
                    log::debug!("Hyprland did not answer; outputs from Wayland alone");
                }
            }
            Err(error) => log::debug!("not on Hyprland: {error}"),
        }
        if let Err(error) = session.app.connection().roundtrip() {
            return Err(format!("roundtrip: {error}"));
        }
        Ok(session)
    }

    /// Runs the App's loop until `future` completes (outside interactive phases).
    pub fn block_on<F: Future>(&self, future: F) -> Result<F::Output, String> {
        self.app
            .event_loop()
            .block_on(future)
            .map_err(|error| format!("event loop: {error}"))
    }

    /// Runs the App's loop until `condition` holds or `timeout` passed; whether it held.
    pub fn run_until(&self, timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        self.block_on(async {
            loop {
                if condition() {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                hypertk::core::sleep(Duration::from_millis(5)).await;
            }
        })
        .unwrap_or(false)
    }

    /// The outputs, in the order of `Screens::list()`.
    pub fn outputs(&self) -> Vec<OutputInfo> {
        let monitors = self
            .hyprland
            .as_ref()
            .map(Hyprland::monitors)
            .unwrap_or_default();
        untracked(|| self.app.screens().list())
            .into_iter()
            .map(|screen| {
                let name = screen.name();
                let monitor = monitors.iter().find(|monitor| monitor.name == name);
                let (x, y, width, height) = crate::hyprland::monitor_geometry(&monitors, &name)
                    .unwrap_or_else(|| {
                        let rect = screen.logical_geometry();
                        (
                            rect.x.round() as i32,
                            rect.y.round() as i32,
                            rect.width.round() as i32,
                            rect.height.round() as i32,
                        )
                    });
                OutputInfo {
                    x,
                    y,
                    width,
                    height,
                    scale: monitor
                        .map(|m| m.scale)
                        .filter(|scale| *scale > 0.0)
                        .unwrap_or_else(|| screen.scale()),
                    transform: monitor
                        .map(|m| m.transform)
                        .unwrap_or_else(|| transform_value(screen.transform())),
                    name,
                    screen,
                }
            })
            .collect()
    }

    /// The output's current colour description, `None` when unknown.
    pub fn description(&self, output: &OutputInfo) -> Option<ImageDescription> {
        let colors = self.colors.as_ref()?;
        let proxy = output.screen.wl_output()?.proxy()?;
        let watch = colors
            .watch(&proxy)
            .inspect_err(|error| log::debug!("colour description of {}: {error}", output.name))
            .ok()?;
        self.run_until(DESCRIPTION_TIMEOUT, || watch.description().is_some());
        watch.description()
    }

    /// One frame of the whole output (`region` `None`) or of an output-local logical rectangle, upright RGBA8
    /// premultiplied in device pixels: `Capture::screenshot` driven on the App's loop.
    pub fn screenshot(
        &self,
        output: &OutputInfo,
        region: Option<IRect>,
        cursor: bool,
    ) -> Result<Pixmap, String> {
        let proxy = output
            .screen
            .wl_output()
            .and_then(|output| output.proxy())
            .ok_or_else(|| format!("output {} is gone", output.name))?;
        let shot = self.block_on(self.capture.screenshot(
            CaptureSource::Output(proxy),
            region,
            ScreenshotOptions {
                paint_cursor: cursor,
            },
        ))?;
        shot.map(|shot| shot.pixmap)
            .map_err(|error| format!("capture output {}: {error}", output.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signals blocked in the calling thread (`SigBlk` of /proc/thread-self/status).
    fn blocked_here() -> u64 {
        let status =
            std::fs::read_to_string("/proc/thread-self/status").expect("the thread's status");
        let line = status
            .lines()
            .find_map(|line| line.strip_prefix("SigBlk:"))
            .expect("a SigBlk line");
        u64::from_str_radix(line.trim(), 16).expect("a hexadecimal mask")
    }

    fn bit(signal: Signal) -> u64 {
        1 << (signal.number() - 1)
    }

    /// SIGHUP, SIGUSR1 and SIGUSR2 are blocked before the App's threads start: a thread that inherits an unblocked
    /// SIGHUP would let it end the process with the scroll phase's binds still in Hyprland.
    #[test]
    fn the_loops_signals_are_blocked_for_every_later_thread() {
        let blocked = std::thread::spawn(|| {
            block_loop_signals();
            std::thread::spawn(blocked_here).join().unwrap()
        })
        .join()
        .unwrap();
        for signal in [
            Signal::Hup,
            Signal::Usr1,
            Signal::Usr2,
            Signal::Term,
            Signal::Int,
        ] {
            assert_ne!(
                blocked & bit(signal),
                0,
                "{signal:?} blocked in a later thread"
            );
        }
    }

    /// Outside the interactive phase SIGHUP quits the loop (129); while a `HangupGuard` lives it is left to the
    /// phase's own handler.
    #[test]
    fn a_hangup_quits_the_loop_unless_the_interactive_phase_takes_it() {
        let codes = std::thread::spawn(|| {
            let event_loop = hypertk::core::EventLoop::new().unwrap();
            let _hangup = handle_hangup(&event_loop).unwrap();
            let hang_up = || {
                // SAFETY: `raise` sends the signal to this thread only, which blocks it (the loop's signalfd takes
                // it); no other thread is affected.
                assert_eq!(unsafe { libc::raise(libc::SIGHUP) }, 0);
            };
            let quiet = || hypertk::core::sleep(Duration::from_millis(200));
            // Taken by the phase: the loop goes on.
            let guard = HangupGuard::take();
            let phase_seen = std::rc::Rc::new(Cell::new(false));
            let _phase = {
                let seen = phase_seen.clone();
                event_loop
                    .add_signal(Signal::Hup, move |_| seen.set(true))
                    .unwrap()
            };
            hang_up();
            let during = event_loop.block_on(quiet()).is_ok();
            drop(guard);
            assert!(phase_seen.get(), "the phase's handler ran");
            // Not taken: the loop's quit request with 129.
            hang_up();
            let interrupted = event_loop
                .block_on(quiet())
                .is_err_and(|error| error.kind() == std::io::ErrorKind::Interrupted);
            // The request stays pending for `run`, which returns its code at once.
            (during, interrupted, event_loop.run().unwrap())
        })
        .join()
        .unwrap();
        assert_eq!(
            codes,
            (true, true, 129),
            "(went on during the phase, quit after it, the code)"
        );
    }
}
