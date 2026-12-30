// hyper-shell, no QML counterpart: what the unit tests of p2-tiles-display's files share: headless contexts whose
// runtime directory is the test's own (the pid files land there, never in /tmp), an event loop to run processes and
// timers on, fixture trees, what QsDetailsHost gives a details view, and a tile's state as one tuple. Everything is
// written into the test's own directory under the target directory and never touches the machine.
//
// Owner: p2-tiles-display.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use hypertk::Prop;
use hypertk::core::EventLoop;

use crate::context::{DevHooks, HeadlessOptions, Shell, ShellContext};
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::shade::tiles::qs_tile_def::{DetailsArgs, QsTileDef};

/// A fresh directory of a test: `<target>/tmp/hyper-shell/tiles-display-<name>-...` (cargo gives unit tests no
/// `CARGO_TARGET_TMPDIR`; the target directory is `CARGO_TARGET_DIR` when set at build time, relative ones taken from
/// the workspace's root, else the workspace's `target`).
pub(crate) fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target =
        option_env!("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |dir| root.join(dir));
    let dir = target.join("tmp/hyper-shell").join(format!(
        "tiles-display-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// A headless context whose hooks `edit` changes; its runtime directory is `<dir>/runtime` of a fresh test directory
/// (returned too).
pub(crate) fn headless_in(name: &str, edit: impl FnOnce(&mut DevHooks, &Path)) -> (Shell, PathBuf) {
    let dir = test_dir(name);
    let mut hooks = DevHooks {
        runtime_dir: Some(dir.join("runtime")),
        ..DevHooks::default()
    };
    std::fs::create_dir_all(dir.join("runtime")).expect("the runtime directory");
    edit(&mut hooks, &dir);
    let shell = ShellContext::headless(HeadlessOptions {
        hooks,
        ..HeadlessOptions::default()
    });
    (shell, dir)
}

/// A headless context with the default hooks (and a runtime directory of its own).
pub(crate) fn headless(name: &str) -> Shell {
    headless_in(name, |_, _| {}).0
}

/// `(label, secondary, icon, active, shown)` of a tile.
pub(crate) fn tile_state(tile: &QsTileDef) -> (String, String, String, bool, bool) {
    (
        tile.label.get(),
        tile.secondary.get(),
        tile.icon.get(),
        tile.active.get(),
        tile.shown.get(),
    )
}

/// What QsDetailsHost gives a details view: the tile, the profile of a 1280 × 720 screen "HEADLESS-1" at 1 px/dp,
/// `maxListHeight` 400.
pub(crate) fn details_args(shell: &Shell, tile: &Rc<QsTileDef>) -> DetailsArgs {
    DetailsArgs {
        shell: shell.clone(),
        tile: tile.clone(),
        profile: ScreenProfile::new(shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0)),
        max_list_height: Prop::new(400.0).read_only(),
    }
}

/// The event loop of the test's thread (made once per thread; the singletons' processes and timers run on it).
pub(crate) fn event_loop() -> EventLoop {
    EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
}

/// Runs the loop until `done` holds, at most 20 s; panics with `what` otherwise.
pub(crate) fn run_until(event_loop: &EventLoop, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}

/// Runs the loop for `duration` (lets late effects show).
pub(crate) fn run_for(event_loop: &EventLoop, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(5)))
            .expect("the loop dispatches");
    }
}

/// A LED of a fixture tree laid out as svc-hardware's tests lay theirs out: `<root>/sys/class/leds/<name>` with
/// `brightness`, `max_brightness` and the extra files given. Returns the class directory (`HYPER_SHELL_LEDS_DIR`).
pub(crate) fn fixture_led(
    root: &Path,
    name: &str,
    max: u32,
    brightness: u32,
    extra: &[&str],
) -> PathBuf {
    let class = root.join("sys/class/leds");
    let dir = class.join(name);
    std::fs::create_dir_all(&dir).expect("the LED's directory");
    std::fs::write(dir.join("max_brightness"), format!("{max}\n")).expect("max_brightness");
    std::fs::write(dir.join("brightness"), format!("{brightness}\n")).expect("brightness");
    for file in extra {
        std::fs::write(dir.join(file), "").expect("an extra file");
    }
    class
}

/// A headless context whose ScreenEffects runs on a recording host of the embed contract with one output,
/// "HEADLESS-1", in sRGB mode that takes a colour matrix, so the screen effects' tiles are offered.
pub(crate) fn headless_with_effects(
    name: &str,
    edit: impl FnOnce(&mut DevHooks, &Path),
) -> (Shell, PathBuf) {
    use crate::core::screen_effects::ScreenEffects;
    use crate::idle::recording_host::RecordingHost;

    let (shell, dir) = headless_in(name, edit);
    let host = RecordingHost::with_outputs(&[(0, "HEADLESS-1", 0, true)]);
    let effects = ScreenEffects::with_compositor(&shell, Some(host.compositor()));
    shell.install_screen_effects(effects);
    assert!(
        shell.screen_effects().available.get(),
        "the screen effects are offered"
    );
    (shell, dir)
}

/// Answers every request the headless HyperWM adapter holds with a failure, until none is left. Returns the commands
/// answered (empty when nothing asked HyperWM's IPC).
pub(crate) fn answer_hyperwm(shell: &Shell) -> Vec<String> {
    let mut answered = Vec::new();
    loop {
        let requests = shell.services.hyperwm.take_requests();
        if requests.is_empty() {
            return answered;
        }
        for request in requests {
            answered.push(request.command.clone());
            request.answer(Err(std::io::Error::other("not in this test")));
        }
    }
}
