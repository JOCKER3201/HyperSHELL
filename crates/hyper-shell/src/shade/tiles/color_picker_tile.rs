// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/ColorPickerTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's ColorPickerTile: a colour picked from anywhere on the screen with `dms color pick` (DMS's
// eyedropper), copied to the clipboard and kept among the recent colours (`recent-colors`, newest first, 12), which the
// details show as swatches that copy again. The shade closes first, as DMS's control center does. HYPER_SHELL_DMS names
// the program or a stand-in; without it the tile is not offered. The picker reads the compositor the shell runs in
// (localEffect).
//
// PORT: the program is `HYPER_SHELL_DMS`, else `hyper-screenshot` (docs/SCREENSHOT.md keeps `dms color pick`'s command
// line); `programFound` is a lookup on `PATH` instead of `sh -c command -v`, made when the tile is made. The tile's
// `delay` and `picker` live in a state kept with the tile (`keep`) and found again by `pick` through a weak table of
// the thread; the picker runs on the thread's event loop, its stdout remembered when it has exited.
//
// Owner: p2-tiles-tools.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::js;
use hypertk::Timer;
use hypertk::core::EventLoop;
use hypertk_svc_desktop::files::find_program;
use hypertk_svc_desktop::process::{Process, ProcessBuilder, StdioMode};

use crate::context::Shell;
use crate::core::settings::Settings;
use crate::shade::tiles::color_picker_details;
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::shade::tiles::screenshot_tile::{self, DELAY_MS};

/// `keep`: how many recent colours are kept.
pub const KEEP: usize = 12;

/// The tile's `delay` and `picker`.
struct PickState {
    program: String,
    shell: Weak<crate::context::ShellContext>,
    delay: Timer,
    picker: RefCell<Option<Process>>,
    this: Weak<PickState>,
}

impl PickState {
    /// The delay's `onTriggered: picker.running = true`.
    fn start_picker(&self) {
        if self
            .picker
            .borrow()
            .as_ref()
            .is_some_and(Process::is_running)
        {
            return;
        }
        let Some(event_loop) = EventLoop::current() else {
            return;
        };
        let mut builder = ProcessBuilder::new([
            self.program.as_str(),
            "color",
            "pick",
            "-a",
            "--hex",
            "--raw",
            "-l",
        ]);
        builder.stdout = StdioMode::Pipe;
        builder.collect = true;
        match Process::spawn(&event_loop, builder) {
            Ok(process) => {
                let weak = self.this.clone();
                process.on_exit(move |output| {
                    if let Some(shell) = weak.upgrade().and_then(|state| state.shell.upgrade()) {
                        remember(&shell, &String::from_utf8_lossy(&output.stdout));
                    }
                });
                *self.picker.borrow_mut() = Some(process);
            }
            Err(error) => log::warn!(
                "quick settings: {} could not be started: {error}",
                self.program
            ),
        }
    }
}

thread_local! {
    /// The pick state of each Color picker tile made on this thread.
    static STATES: RefCell<Vec<(Weak<QsTileDef>, Rc<PickState>)>> = const { RefCell::new(Vec::new()) };
}

/// The ColorPicker tile: its `QsTileDef`, bound as ColorPickerTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let program = screenshot_tile::program(shell);
    let program_found = find_program(&program).is_some();
    let state = Rc::new_cyclic(|this: &Weak<PickState>| PickState {
        program,
        shell: Rc::downgrade(shell),
        delay: Timer::with_interval(Duration::from_millis(DELAY_MS)),
        picker: RefCell::new(None),
        this: this.clone(),
    });
    {
        let weak = Rc::downgrade(&state);
        state
            .delay
            .triggered
            .connect(move |_| {
                if let Some(state) = weak.upgrade() {
                    state.start_picker();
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
    def.label.set("Color picker".to_owned());
    {
        let colors = shell.settings.recent_colors.clone();
        def.secondary
            .bind(move || colors.with(|colors| colors.first().cloned().unwrap_or_default()));
    }
    def.icon.set("colorize".to_owned());
    def.toggles.set(false);
    // A tap acts, as DMS's control center tile does; a long press or a secondary click opens the details.
    def.tap_opens_details.set(false);
    def.shown.set(program_found);
    def.local_effect.set(true);
    def.set_details(color_picker_details::factory());
    {
        let (shell, weak) = (Rc::downgrade(shell), Rc::downgrade(&def));
        def.set_toggle(move || {
            if let (Some(shell), Some(tile)) = (shell.upgrade(), weak.upgrade()) {
                pick(&shell, &tile);
            }
        });
    }
    def
}

/// `pick()`: through the tile's `run("dms color pick")`, the shade closes and 550 ms later `[program, "color", "pick",
/// "-a", "--hex", "--raw", "-l"]` runs; its output is remembered.
pub fn pick(shell: &Shell, tile: &Rc<QsTileDef>) {
    let Some(state) = STATES.with(|states| {
        states
            .borrow()
            .iter()
            .find(|(known, _)| std::ptr::eq(known.as_ptr(), Rc::as_ptr(tile)))
            .map(|(_, state)| state.clone())
    }) else {
        return;
    };
    tile.run("dms color pick", || {
        shell.shell_state.close_all();
        state.delay.restart();
    });
}

/// `remember(color)`: a `#rrggbb` colour first in `recent-colors` (lower case, no duplicate, at most `KEEP`).
pub fn remember(shell: &Shell, color: &str) {
    let settings: &Settings = &shell.settings;
    let value = js::trim(color).to_lowercase();
    let valid = value.len() == 7
        && value.starts_with('#')
        && value[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !valid {
        return;
    }
    let mut colors = vec![value.clone()];
    colors.extend(
        settings
            .recent_colors
            .get_untracked()
            .into_iter()
            .filter(|known| *known != value),
    );
    colors.truncate(KEEP);
    settings.recent_colors.set(colors);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::context::DevHooks;
    use crate::core::printers::test_support::{
        event_loop, fixture_program, program_log, run_until, shell_with, test_dir,
    };

    #[test]
    fn pick_remembers_the_colour() {
        let event_loop = event_loop();
        let dir = test_dir("color-picker-tile");
        let program = fixture_program(&dir, "dms", "printf '#A1B2C3\\n'");
        let shell = shell_with(DevHooks {
            dms: Some(program),
            ..DevHooks::default()
        });
        let tile = new(&shell, "color-picker");
        assert_eq!(tile.label.get(), "Color picker");
        assert_eq!(tile.icon.get(), "colorize");
        assert!(tile.shown.get());
        assert!(!tile.toggles.get());
        assert!(!tile.tap_opens_details.get());
        assert!(tile.local_effect.get());
        assert_eq!(tile.secondary.get(), "");
        shell.shell_state.shade_screen.set("HEADLESS-1".into());
        tile.activate();
        assert_eq!(shell.shell_state.shade_screen.get(), "");
        run_until(
            &event_loop,
            Duration::from_secs(5),
            "the picked colour",
            || !shell.settings.recent_colors.get().is_empty(),
        );
        assert_eq!(program_log(&dir, "dms"), ["color pick -a --hex --raw -l"]);
        assert_eq!(shell.settings.recent_colors.get(), ["#a1b2c3"]);
        assert_eq!(tile.secondary.get(), "#a1b2c3");
    }

    #[test]
    fn remember_keeps_twelve_without_duplicates() {
        let shell = shell_with(DevHooks::default());
        remember(&shell, "not a colour");
        remember(&shell, "#12345");
        remember(&shell, "#1234567");
        remember(&shell, "#12345g");
        assert!(shell.settings.recent_colors.get().is_empty());
        for n in 0..14 {
            remember(&shell, &format!("  #0000{n:02X}\n"));
        }
        let colors = shell.settings.recent_colors.get();
        assert_eq!(colors.len(), KEEP);
        assert_eq!(colors[0], "#00000d");
        assert_eq!(colors[11], "#000002");
        // Again: first, not twice.
        remember(&shell, "#000005");
        let colors = shell.settings.recent_colors.get();
        assert_eq!(colors[0], "#000005");
        assert_eq!(colors.iter().filter(|c| *c == "#000005").count(), 1);
        assert_eq!(colors.len(), KEEP);
    }
}
