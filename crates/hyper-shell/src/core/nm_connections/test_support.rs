// hyper-shell, no QML counterpart: what p2-core's unit tests share (the Core files of section 25 and the adapters):
// test directories under the target directory, fixture programs written there (sh scripts that log their arguments),
// the thread's event loop and bounded waits on it, and a log capture to check that no secret reaches the log.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use hypertk::core::EventLoop;

/// A fresh directory of a test under the target directory (`<target>/tmp/hyper-shell/p2-core-<name>-...`).
pub(crate) fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target =
        option_env!("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |dir| root.join(dir));
    let dir = target.join("tmp/hyper-shell").join(format!(
        "p2-core-{name}-{}-{}",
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

/// A fixture program `name` in `dir`: it appends its arguments (one line per run, space-joined) to `<dir>/<name>.log`,
/// then runs `body` (sh: the arguments are `$@`, the directory `$DIR`). Returns its path.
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
            .expect("the loop dispatches");
    }
}

/// Runs the loop for `duration`.
pub(crate) fn run_for(event_loop: &EventLoop, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}

/// Every log line of the test process (installed once; tests read it to check that secrets never reach the log).
pub(crate) fn log_lines() -> Vec<String> {
    LOG.get()
        .map_or_else(Vec::new, |log| log.lines.lock().unwrap().clone())
}

/// Installs the capturing logger (idempotent); `false` when another test's logger was installed first (then
/// `log_lines` stays empty and presence checks are skipped).
pub(crate) fn capture_log() -> bool {
    static OWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let logger = LOG.get_or_init(|| Capture {
        lines: Mutex::new(Vec::new()),
    });
    if log::set_logger(logger).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
        OWNED.store(true, Ordering::SeqCst);
    }
    OWNED.load(Ordering::SeqCst)
}

static LOG: OnceLock<Capture> = OnceLock::new();

struct Capture {
    lines: Mutex<Vec<String>>,
}

impl log::Log for Capture {
    fn enabled(&self, _metadata: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        self.lines
            .lock()
            .unwrap()
            .push(format!("{} {}", record.level(), record.args()));
    }

    fn flush(&self) {}
}
