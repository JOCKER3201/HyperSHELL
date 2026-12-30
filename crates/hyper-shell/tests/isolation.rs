//! hyper-shell, no QML counterpart: the embedded shell restarts after a panic inside HyperWM with the lock held and
//! its dispatcher registered again (docs/SHELL-P7.md section 10).
//!
//! The shell never runs in the test runner's own process: the one test re-executes this test binary as a child
//! (`--exact`, a cleared environment, a marker variable) and the child does the work. The parent starts two private
//! `dbus-daemon`s, one as the session bus and one as the system bus, gives the child private XDG directories under
//! `CARGO_TARGET_TMPDIR`, both bus addresses, `HYPER_SHELL_MODULES` limited to the lock (the IPC server and the
//! dispatcher are the shell's own), `HYPER_SHELL_TEST_PANIC=1`, and no `WAYLAND_DISPLAY` or PipeWire socket, waits for
//! it and stops both daemons by their PIDs. In the child HyperWM runs in process and headless, as its own
//! `tests/embed_isolation.rs` runs it (no DRM card, no VT, no seat): the shell's factory is registered, the shell
//! locks through its dispatcher, a test-only `debug panic` through the same dispatcher panics inside the shell, and
//! the child checks that the shell restarted, that the session stays locked and that the dispatcher is registered
//! again. A parent that cannot start its private buses fails the test, unless `HYPER_SHELL_ALLOW_SKIP=1` makes it a
//! skip it reports on stderr.

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use hypertk::embedded::contract::lock::LockState;
use hypertk::embedded::contract::{Event, RestartPolicy};
use hypertk_dbus::testing::PrivateBus;
use hyperwm_compositor::config::dispatchers::registry::registry;
use hyperwm_compositor::embed::isolation::call_shell;
use hyperwm_compositor::embed::registration::{
    G_EMBED_MANAGER, lock_state, shell_active, start_shell, stop_shell,
};

/// Set in the child's environment.
const CHILD: &str = "HYPER_SHELL_ISOLATION_CHILD";
/// The test's name, for `--exact`.
const TEST: &str = "the_shell_restarts_with_the_lock_held_and_its_dispatcher_registered_again";
/// When set to `1`, a parent that cannot start its private buses skips the test instead of failing it.
const ALLOW_SKIP: &str = "HYPER_SHELL_ALLOW_SKIP";
/// The shell's dispatcher.
const DISPATCHER: &str = "hyper-shell";
/// The longest socket path `sockaddr_un` takes, without its terminating zero.
const SOCKET_PATH_MAX: usize = 108;
/// How long the child waits for the shell to act on a call.
const PATIENCE: Duration = Duration::from_secs(10);

#[test]
fn the_shell_restarts_with_the_lock_held_and_its_dispatcher_registered_again() {
    if std::env::var_os(CHILD).is_some() {
        child();
    } else {
        parent();
    }
}

/// The parent: private buses and directories, the child, its result.
fn parent() {
    let (Some(session), Some(system)) = (PrivateBus::start("hsiso"), PrivateBus::start("hsisys"))
    else {
        skip_or_fail("no private bus could be started (is dbus-daemon installed?)");
        return;
    };
    // Short names: the shell's IPC socket lives under the runtime directory and a socket path is limited to 107
    // bytes.
    let root =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("hsi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).expect("a private directory");
        path
    };
    let runtime = dir("r");
    // Where `hypertk::ipc::socket_path` puts the shell's socket in the child.
    let socket = runtime
        .join("hypertk-ipc")
        .join(format!("{}.sock", hyper_shell::embedded::IPC_NAME));
    assert!(
        socket.as_os_str().len() < SOCKET_PATH_MAX,
        "the target directory is too deep for the shell's IPC socket: {}",
        socket.display()
    );
    let mut permissions = std::fs::metadata(&runtime)
        .expect("the runtime directory")
        .permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o700);
    std::fs::set_permissions(&runtime, permissions).expect("a private runtime directory");

    let mut command = Command::new(std::env::current_exe().expect("the test binary"));
    command
        .args(["--exact", TEST, "--nocapture", "--test-threads=1"])
        .env_clear()
        .env(CHILD, "1")
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("HOME", dir("h"))
        .env("XDG_CONFIG_HOME", dir("c"))
        .env("XDG_DATA_HOME", dir("d"))
        .env("XDG_CACHE_HOME", dir("k"))
        .env("DBUS_SESSION_BUS_ADDRESS", session.address())
        .env("DBUS_SYSTEM_BUS_ADDRESS", system.address())
        .env("HYPER_SHELL_MODULES", "Lock")
        .env("HYPER_SHELL_TEST_PANIC", "1");
    for name in ["PATH", "LANG", "HYPERTK_LOG", "RUST_BACKTRACE"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let status = command.status().expect("the child runs");
    // Both daemons stop by their PIDs when dropped.
    drop(system);
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
    assert!(status.success(), "the child failed: {status}");
}

/// A test that cannot run fails, unless `ALLOW_SKIP` is set to `1`: then it says so on stderr and passes.
fn skip_or_fail(why: &str) {
    if std::env::var_os(ALLOW_SKIP).is_some_and(|value| value == "1") {
        eprintln!("SKIPPED {TEST}: {why} ({ALLOW_SKIP}=1)");
        return;
    }
    panic!("{why}; set {ALLOW_SKIP}=1 to skip this test instead");
}

/// Waits until `done` holds, making shell calls meanwhile (HyperTK runs its loop at the end of each: the IPC server
/// answers the dispatcher's requests then).
fn pump_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "{what}: not within {PATIENCE:?}");
        let _ = call_shell(|shell| shell.event(&Event::ConfigReloaded));
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn restarts() -> u32 {
    G_EMBED_MANAGER.pin().restarts()
}

/// The child: HyperWM in process with the shell.
///
/// A failed check still stops the shell, and the child ends with `process::exit` instead of returning: HyperTK's
/// image loader stays installed on the thread after the embedded app closes and holds the shell's last event loop
/// (docs/EMBEDDED.md section 7.4), so the thread-local destructors would drop that loop's tasks after the
/// thread-locals they reach are gone and abort the process.
fn child() {
    // The shell's and HyperTK's logs reach the test output (`HYPERTK_LOG` is passed through, default warn).
    hypertk::core::log::init_for_tests();
    let outcome = std::panic::catch_unwind(checks);
    if shell_active() {
        stop_shell();
    }
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let _ = std::io::Write::flush(&mut std::io::stderr());
    // The panic message was printed by the hook.
    std::process::exit(if outcome.is_ok() { 0 } else { 101 });
}

/// The child's checks.
fn checks() {
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_none());
    assert!(std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some());
    assert!(std::env::var_os("DBUS_SYSTEM_BUS_ADDRESS").is_some());

    start_shell(
        hyper_shell::embedded::shell_factory(None, false),
        RestartPolicy::default(),
    );
    assert!(shell_active(), "the shell registered");
    assert_eq!(restarts(), 0);
    assert!(
        registry().contains(DISPATCHER),
        "the shell registered its dispatcher"
    );

    // The shell locks through its own dispatcher (the IPC's `shell lock`).
    assert!(registry().dispatch(DISPATCHER, "shell lock").success);
    pump_until("the session locks", || {
        matches!(lock_state(), LockState::Locked { .. })
    });

    // The test-only panic inside the shell's dispatcher: HyperWM isolates it and restarts the shell.
    let result = registry().dispatch(DISPATCHER, "debug panic");
    assert!(!result.success, "the panic fails the dispatcher call");
    assert_eq!(restarts(), 1, "the shell restarted once");
    assert!(shell_active(), "the restarted shell registered");
    assert!(
        matches!(lock_state(), LockState::Locked { .. }),
        "the session stays locked: {:?}",
        lock_state()
    );
    assert!(
        registry().contains(DISPATCHER),
        "the restarted shell registered its dispatcher again"
    );
    // The new shell answers through it.
    assert!(registry().dispatch(DISPATCHER, "shell close").success);

    stop_shell();
    assert!(!shell_active());
}
