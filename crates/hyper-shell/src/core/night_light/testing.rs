// hyper-shell, no QML counterpart: what the unit tests of p2-tiles-display's files share: headless contexts whose
// runtime directory is the test's own (the pid files and the screen shader's files land there, never in /tmp), an
// event loop to run processes and timers on, fixture programs for the stand-in variables, fixture trees, what
// QsDetailsHost gives a details view, and a tile's state as one tuple.
//
// The fixture programs are written by the tests into their own directory under the target directory: a few lines of
// POSIX sh that log their arguments and print a canned answer, as the QML shell's README describes its stand-ins (a
// mock that prints). They never touch the machine.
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

/// A single-quoted sh word.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// A fixture program `name` in `dir`: it appends its arguments (one line per run, space-joined) to `<dir>/<name>.log`
/// and then runs `body` (sh), which sees the arguments as `$@` and the directory as `$DIR`. Returns its path.
pub(crate) fn fixture_program(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let log = dir.join(format!("{name}.log"));
    let script = format!(
        "#!/bin/sh\nDIR={dir}\nprintf '%s\\n' \"$*\" >> {log}\n{body}\n",
        dir = quoted(dir),
        log = quoted(&log),
    );
    std::fs::write(&path, script).expect("the fixture program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    path
}

/// The argument lines a fixture program logged so far.
pub(crate) fn program_log(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(format!("{name}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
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

/// A headless context inside Hyprland (`HYPRLAND_INSTANCE_SIGNATURE` set, the IPC connected) whose ScreenEffects has
/// read one monitor in sRGB mode (`j/monitors` answered), so the screen effects' tiles are offered.
pub(crate) fn headless_with_effects(
    name: &str,
    edit: impl FnOnce(&mut DevHooks, &Path),
) -> (Shell, PathBuf) {
    let (shell, dir) = headless_in(name, |hooks, dir| {
        hooks.in_hyprland = true;
        edit(hooks, dir);
    });
    shell.services.hyprland.connected.set(true);
    let effects = shell.screen_effects();
    answer_hyprland(&shell);
    assert!(effects.available.get(), "the screen effects are offered");
    (shell, dir)
}

/// Answers every request the headless Hyprland adapter holds, as Hyprland would, until none is left: one monitor in
/// sRGB mode, no screen shader of the user's own, `ok` to `eval`; HyprlandDecoration's options with a failure. Returns
/// the commands answered.
pub(crate) fn answer_hyprland(shell: &Shell) -> Vec<String> {
    let mut answered = Vec::new();
    loop {
        let requests = shell.services.hyprland.take_requests();
        if requests.is_empty() {
            return answered;
        }
        for request in requests {
            let command = request.command.clone();
            let reply = if command == "j/monitors" {
                Ok(r#"[{"id": 0, "name": "HEADLESS-1", "disabled": false, "colorManagementPreset": "srgb"}]"#.to_owned())
            } else if command == "getoption decoration:screen_shader" {
                Ok("str: [[EMPTY]]\nset: false".to_owned())
            } else if command.starts_with("eval ") {
                Ok("ok".to_owned())
            } else {
                Err(std::io::Error::other("not in this test"))
            };
            request.answer(reply);
            answered.push(command);
        }
    }
}
