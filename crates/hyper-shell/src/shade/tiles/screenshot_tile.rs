// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ScreenshotTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's ScreenshotTile: `dms screenshot` (DMS's own capture, wlr-screencopy) of a region, and from the
// details of the whole output, the focused window, all outputs or a scrolled region. As DMS's control center does, the
// shade closes first and the capture starts once it has closed, so the shade is not in the picture. HYPER_SHELL_DMS
// names the program or a stand-in; without it the tile is not offered. The capture is of the compositor the shell runs
// in, into $HOME (localEffect).
//
// PORT: the program is `HYPER_SHELL_DMS`, else `hyper-screenshot` (docs/SCREENSHOT.md keeps `dms screenshot`'s command
// line); `programFound` is a lookup on `PATH` instead of `sh -c command -v`, made when the tile is made. The tile's
// `pendingMode` and `delay` live in a state kept with the tile (`keep`) and found again by `capture` through a weak
// table of the thread; `Quickshell.execDetached` is a detached process on the thread's event loop.
//
// Owner: p2-tiles-tools.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::Timer;
use hypertk::core::EventLoop;
use hypertk_svc_desktop::files::find_program;
use hypertk_svc_desktop::process::{Process, ProcessBuilder};

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::shade::tiles::screenshot_details;

/// From the shade's close to the capture: the close is over (Modules/Shade/shadeLayout.js TRANSITION_MS, 500 ms from
/// open), so the shade is not in the picture.
pub(super) const DELAY_MS: u64 = 550;

/// The program DMS's commands go to: `HYPER_SHELL_DMS`, else `hyper-screenshot`.
pub(super) fn program(shell: &Shell) -> String {
    shell
        .hooks
        .dms
        .clone()
        .unwrap_or_else(|| "hyper-screenshot".to_owned())
}

/// The tile's `pendingMode` and `delay`.
struct CaptureState {
    program: String,
    pending_mode: RefCell<String>,
    delay: Timer,
}

thread_local! {
    /// The capture state of each Screenshot tile made on this thread.
    static STATES: RefCell<Vec<(Weak<QsTileDef>, Rc<CaptureState>)>> = const { RefCell::new(Vec::new()) };
}

/// The Screenshot tile: its `QsTileDef`, bound as ScreenshotTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let program = program(shell);
    let program_found = find_program(&program).is_some();
    let state = Rc::new(CaptureState {
        program,
        pending_mode: RefCell::new(String::new()),
        delay: Timer::with_interval(Duration::from_millis(DELAY_MS)),
    });
    {
        let weak = Rc::downgrade(&state);
        state
            .delay
            .triggered
            .connect(move |_| {
                if let Some(state) = weak.upgrade() {
                    let mode = state.pending_mode.borrow().clone();
                    exec_detached(&[state.program.as_str(), "screenshot", &mode]);
                }
            })
            .detach();
    }
    STATES.with(|states| {
        let mut states = states.borrow_mut();
        states.retain(|(tile, _)| tile.strong_count() > 0);
        states.push((Rc::downgrade(&def), state.clone()));
    });
    def.keep(state);
    def.label.set("Screenshot".to_owned());
    def.icon.set("screenshot_region".to_owned());
    def.toggles.set(false);
    // A tap acts, as DMS's control center tile does; a long press or a secondary click opens the details.
    def.tap_opens_details.set(false);
    def.shown.set(program_found);
    def.local_effect.set(true);
    def.set_details(screenshot_details::factory());
    {
        let (shell, weak) = (Rc::downgrade(shell), Rc::downgrade(&def));
        def.set_toggle(move || {
            if let (Some(shell), Some(tile)) = (shell.upgrade(), weak.upgrade()) {
                capture(&shell, &tile, "region");
            }
        });
    }
    def
}

/// `capture(mode)`: through the tile's `run("dms screenshot {mode}")`, the shade closes and 550 ms later `[program,
/// "screenshot", mode]` runs detached ("region", "full", "window", "all" or "scroll").
pub fn capture(shell: &Shell, tile: &Rc<QsTileDef>, mode: &str) {
    let Some(state) = STATES.with(|states| {
        states
            .borrow()
            .iter()
            .find(|(known, _)| std::ptr::eq(known.as_ptr(), Rc::as_ptr(tile)))
            .map(|(_, state)| state.clone())
    }) else {
        return;
    };
    tile.run(&format!("dms screenshot {mode}"), || {
        *state.pending_mode.borrow_mut() = mode.to_owned();
        shell.shell_state.close_all();
        state.delay.restart();
    });
}

/// `Quickshell.execDetached(argv)`: started, not waited for.
pub(super) fn exec_detached(argv: &[&str]) {
    let Some(event_loop) = EventLoop::current() else {
        log::warn!("quick settings: no event loop to run {}", argv[0]);
        return;
    };
    match Process::spawn(&event_loop, ProcessBuilder::new(argv)) {
        Ok(process) => process.detach(),
        Err(error) => log::warn!("quick settings: {} could not be started: {error}", argv[0]),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{
        event_loop, fixture_program, program_log, run_for, run_until, shell_with, test_dir,
    };

    #[test]
    fn a_tap_closes_the_shade_and_captures_a_region() {
        let event_loop = event_loop();
        let dir = test_dir("screenshot-tile");
        let program = fixture_program(&dir, "dms", "exit 0");
        let shell = shell_with(DevHooks {
            dms: Some(program),
            dev_dryrun: true,
            ..DevHooks::default()
        });
        let tile = new(&shell, "screenshot");
        assert_eq!(tile.label.get(), "Screenshot");
        assert_eq!(tile.icon.get(), "screenshot_region");
        assert!(tile.shown.get());
        assert!(!tile.toggles.get());
        // A tap acts; the details open with a long press.
        assert!(!tile.tap_opens_details.get());
        assert!(tile.has_details.get());
        assert!(!tile.dry_run.get(), "local");
        shell.shell_state.shade_screen.set("HEADLESS-1".into());
        tile.activate();
        assert_eq!(shell.shell_state.shade_screen.get(), "");
        // Not before the shade's close is over.
        run_for(&event_loop, Duration::from_millis(400));
        assert!(program_log(&dir, "dms").is_empty());
        run_until(&event_loop, Duration::from_secs(5), "the capture", || {
            !program_log(&dir, "dms").is_empty()
        });
        assert_eq!(program_log(&dir, "dms"), ["screenshot region"]);
        // From the details: another mode.
        capture(&shell, &tile, "full");
        run_until(
            &event_loop,
            Duration::from_secs(5),
            "the second capture",
            || program_log(&dir, "dms").len() == 2,
        );
        assert_eq!(program_log(&dir, "dms")[1], "screenshot full");
    }

    #[test]
    fn not_offered_without_the_program() {
        let shell = shell_with(DevHooks {
            dms: Some("/nonexistent/hyper-screenshot".into()),
            ..DevHooks::default()
        });
        assert!(!new(&shell, "screenshot").shown.get());
        assert_eq!(
            program(&shell_with(DevHooks::default())),
            "hyper-screenshot"
        );
    }
}
