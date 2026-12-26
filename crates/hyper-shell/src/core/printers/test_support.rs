// hyper-shell, no QML counterpart: what the unit tests of the tools' quick settings share (p2-tiles-tools: the screen
// recorder, printers, disk usage, their tiles and details): test directories under the target directory, fixture
// programs written there, a headless shell with a fixed environment, and running the thread's event loop until
// something has happened.
//
// Owner: p2-tiles-tools.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use hypertk::core::EventLoop;

use crate::context::{DevHooks, HeadlessOptions, Shell, ShellContext};
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::shade::tiles::qs_tile_def::{DetailsArgs, QsTileDef};

/// A fresh directory of a test under the target directory (`target/tmp/hyper-shell/tiles-tools-<name>-...`).
pub(crate) fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target =
        option_env!("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |dir| root.join(dir));
    let dir = target.join("tmp/hyper-shell").join(format!(
        "tiles-tools-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// A single-quoted sh word.
pub(crate) fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// A fixture program `name` in `dir`: it appends its arguments (one line per run, space-joined) to `<dir>/<name>.log`
/// and then runs `body` (sh), which sees the arguments as `$@` and the directory as `$DIR`. Returns its path.
pub(crate) fn fixture_program(dir: &Path, name: &str, body: &str) -> String {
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
    path.display().to_string()
}

/// The argument lines a fixture program logged so far.
pub(crate) fn program_log(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(format!("{name}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A headless shell with these hooks.
pub(crate) fn shell_with(hooks: DevHooks) -> Shell {
    ShellContext::headless(HeadlessOptions {
        hooks,
        ..HeadlessOptions::default()
    })
}

/// The thread's event loop (made when the thread has none).
pub(crate) fn event_loop() -> EventLoop {
    EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
}

/// Runs the loop until `done` holds, at most `limit`; panics with `what` after that.
pub(crate) fn run_until(
    event_loop: &EventLoop,
    limit: Duration,
    what: &str,
    done: impl Fn() -> bool,
) {
    let deadline = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop runs");
    }
}

/// Runs the loop for `time`.
pub(crate) fn run_for(event_loop: &EventLoop, time: Duration) {
    let deadline = Instant::now() + time;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(5)))
            .expect("the loop runs");
    }
}

/// The screen profile of a 1280 × 720 headless screen at scale 1.
pub(crate) fn profile(shell: &Shell) -> Rc<ScreenProfile> {
    ScreenProfile::new(shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0))
}

/// What QsDetailsHost gives a details view: the tile, the profile and a 400 dp list height.
pub(crate) fn details_args(shell: &Shell, tile: &Rc<QsTileDef>) -> DetailsArgs {
    let profile = profile(shell);
    let max = {
        let profile = profile.clone();
        hypertk::Memo::new(move || profile.dp(400.0))
    };
    DetailsArgs {
        shell: shell.clone(),
        tile: tile.clone(),
        profile,
        max_list_height: max,
    }
}
