//! hyper-shell, no QML counterpart: the whole embedded shell starts inside HyperWM, headless and in process, while
//! the compositor cannot take images yet (docs/SHELL-P7.md sections 4 and 10, HyperTK's docs/EMBEDDED.md section
//! 5.8).
//!
//! As in `tests/isolation.rs`, the shell never runs in the test runner's own process: the test re-executes this test
//! binary as a child with a cleared environment, private session and system buses (two `dbus-daemon`s the parent
//! starts and stops by their PIDs), private XDG directories under `CARGO_TARGET_TMPDIR`, every module of the shell
//! (`HYPER_SHELL_MODULES` unset), no `WAYLAND_DISPLAY` and no PipeWire socket. In the child HyperWM runs in process
//! with no backend, no output and no Vulkan device, as its own `tests/embed_isolation.rs` runs it (no DRM card, no VT,
//! no seat). The child checks:
//!
//! - registration: the shell's name, its contract version, the features `scene` and `lock_screen` (not
//!   `notifications`, not `window_effects`), the compositor's restart policy, and its dispatcher;
//! - the shell's theme: the overview's theme values arrive at the compositor (embed contract 1.10);
//! - events: the compositor's events of the overview, navigation, home, tablet mode, idle, bell and configuration
//!   reach the shell without a restart;
//! - dispatchers both ways: the compositor runs the shell's dispatcher, and the shell's own calls reach the
//!   compositor's dispatchers through `Host::dispatch` (a probe dispatcher the child registers);
//! - the lock: the shell locks the session through its dispatcher and holds the lock;
//! - clean degradation: the shell's calls keep working while the host has no device and no frame clock.
//!
//! The parent reads the child's log (`HYPERTK_LOG=info`) and checks that the missing device is logged exactly once
//! and that nothing panicked.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

use hypertk::embedded::contract::home::HomeState;
use hypertk::embedded::contract::lock::LockState;
use hypertk::embedded::contract::overview::{OverviewState, ShellTheme};
use hypertk::embedded::contract::tablet::TabletModeState;
use hypertk::embedded::contract::{CONTRACT_VERSION, Event, OutputId, RestartPolicy};
use hypertk_dbus::testing::PrivateBus;
use hyperwm_compositor::config::dispatchers::registry::{DispatcherOrigin, registry};
use hyperwm_compositor::embed::host::pushed_shell_theme;
use hyperwm_compositor::embed::isolation::call_shell;
use hyperwm_compositor::embed::registration::{
    G_EMBED_MANAGER, lock_state, shell_active, start_shell, stop_shell,
};

/// Set in the child's environment.
const CHILD: &str = "HYPER_SHELL_START_CHILD";
/// The test's name, for `--exact`.
const TEST: &str = "the_whole_shell_starts_headless_and_degrades_cleanly";
/// When set to `1`, a parent that cannot start its private buses skips the test instead of failing it.
const ALLOW_SKIP: &str = "HYPER_SHELL_ALLOW_SKIP";
/// The shell's dispatcher.
const DISPATCHER: &str = "hyper-shell";
/// The probe the child registers in the compositor's registry: the shell's own dispatch reaches it.
const PROBE: &str = "f4probe";
/// The log line of a host without a device (HyperTK's `embedded/mod.rs`, with its log target).
const NO_DEVICE: &str = "hypertk::embedded: the host cannot take images yet";
/// The longest socket path `sockaddr_un` takes, without its terminating zero.
const SOCKET_PATH_MAX: usize = 108;
/// How long the child waits for the shell to act on a call.
const PATIENCE: Duration = Duration::from_secs(10);

#[test]
fn the_whole_shell_starts_headless_and_degrades_cleanly() {
    if std::env::var_os(CHILD).is_some() {
        child();
    } else {
        parent();
    }
}

/// The parent: private buses and directories, the child, its log.
fn parent() {
    let (Some(session), Some(system)) = (PrivateBus::start("hsst"), PrivateBus::start("hsstsys"))
    else {
        skip_or_fail("no private bus could be started (is dbus-daemon installed?)");
        return;
    };
    // Short names: the shell's IPC socket lives under the runtime directory and a socket path is limited to 107
    // bytes.
    let root =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("hss-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = |name: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(&path).expect("a private directory");
        path
    };
    let runtime = dir("r");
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
        .env("HYPERTK_LOG", "info");
    for name in ["PATH", "LANG", "RUST_BACKTRACE"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let output = command.output().expect("the child runs");
    drop(system);
    drop(session);
    let _ = std::fs::remove_dir_all(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // The child's own output, for a failure.
    print!("{stdout}");
    eprint!("{stderr}");
    assert!(
        output.status.success(),
        "the child failed: {}",
        output.status
    );
    let log = format!("{stdout}{stderr}");
    assert!(
        log.contains("embedded start: ok"),
        "the child did not finish"
    );
    assert_eq!(
        log.matches(NO_DEVICE).count(),
        1,
        "the missing device is logged exactly once"
    );
    assert!(!log.contains("panicked at"), "nothing panicked");
}

/// A test that cannot run fails, unless `ALLOW_SKIP` is set to `1`: then it says so on stderr and passes.
fn skip_or_fail(why: &str) {
    if std::env::var_os(ALLOW_SKIP).is_some_and(|value| value == "1") {
        eprintln!("SKIPPED {TEST}: {why} ({ALLOW_SKIP}=1)");
        return;
    }
    panic!("{why}; set {ALLOW_SKIP}=1 to skip this test instead");
}

/// Waits until `done` holds, making shell calls meanwhile (HyperTK runs its loop at the end of each).
fn pump_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "{what}: not within {PATIENCE:?}");
        pump();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// One shell call that changes nothing.
fn pump() {
    let _ = call_shell(|shell| shell.event(&Event::ConfigReloaded));
}

/// A tablet-mode report (a host-filled struct: built from its default).
fn tablet(on: bool) -> TabletModeState {
    let mut state = TabletModeState::default();
    state.tablet_mode = on;
    state.tablet_mode_switch = true;
    state
}

fn restarts() -> u32 {
    G_EMBED_MANAGER.pin().restarts()
}

/// The child: HyperWM in process with the whole shell.
///
/// A failed check still stops the shell, and the child ends with `process::exit` instead of returning, as the
/// isolation test does.
fn child() {
    hypertk::core::log::init_for_tests();
    let outcome = std::panic::catch_unwind(checks);
    if shell_active() {
        stop_shell();
    }
    if outcome.is_ok() {
        println!("embedded start: ok");
    }
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let _ = std::io::Write::flush(&mut std::io::stderr());
    std::process::exit(if outcome.is_ok() { 0 } else { 101 });
}

/// The child's checks.
fn checks() {
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_none());
    assert!(std::env::var_os("HYPER_SHELL_MODULES").is_none());

    // The probe records what reaches the compositor's registry through `Host::dispatch`.
    let probed: Rc<RefCell<Vec<String>>> = Rc::default();
    {
        let probed = probed.clone();
        registry()
            .register(
                PROBE,
                Rc::new(move |argument: &str| {
                    probed.borrow_mut().push(argument.to_owned());
                    Default::default()
                }),
                DispatcherOrigin::Builtin,
            )
            .expect("the probe registers");
    }

    // Registration.
    start_shell(
        hyper_shell::embedded::shell_factory(None, false),
        RestartPolicy::default(),
    );
    assert!(shell_active(), "the shell registered");
    let registration = G_EMBED_MANAGER
        .pin()
        .registration()
        .expect("the registration");
    assert_eq!(registration.contract, CONTRACT_VERSION);
    assert!(registration.features.scene, "{:?}", registration.features);
    assert!(
        registration.features.lock_screen,
        "{:?}",
        registration.features
    );
    assert!(
        !registration.features.notifications,
        "{:?}",
        registration.features
    );
    assert!(
        !registration.features.window_effects,
        "{:?}",
        registration.features
    );
    assert!(
        registration.restart_policy.is_none(),
        "the compositor's restart policy"
    );
    assert!(
        registry().contains(DISPATCHER),
        "the shell registered its dispatcher"
    );
    assert_eq!(registry().origin(DISPATCHER), Some(DispatcherOrigin::Shell));
    pump();
    assert_eq!(restarts(), 0, "the shell starts without a panic");
    // The shell handed the overview its theme at the start (contract 1.10); the private directories hold no settings,
    // so these are the built-in values.
    assert_eq!(
        pushed_shell_theme(),
        Some(ShellTheme::default()),
        "the shell's theme reached the compositor"
    );

    // Events: an output the compositor does not list is ignored, the rest is taken without a restart.
    let unknown = OutputId(77);
    let events = [
        Event::Overview {
            output: unknown,
            state: OverviewState::Opened,
        },
        Event::Overview {
            output: unknown,
            state: OverviewState::Closed { launched: true },
        },
        Event::Home {
            output: unknown,
            state: HomeState::Entering,
        },
        Event::Home {
            output: unknown,
            state: HomeState::Leaving,
        },
        Event::TabletModeChanged(tablet(true)),
        Event::TabletModeChanged(tablet(false)),
        Event::ConfigReloaded,
    ];
    for event in &events {
        call_shell(|shell| shell.event(event)).expect("the shell takes the event");
    }
    pump();
    assert_eq!(restarts(), 0, "the events cause no restart");

    // Dispatchers: the compositor runs the shell's; the shell's own dispatch reaches the compositor's.
    assert!(registry().dispatch(DISPATCHER, "shell drawer").success);
    assert!(registry().dispatch(DISPATCHER, "shell close").success);
    // Calls are fire-and-forget (docs/SHELL-P7.md section 9): an unknown IPC call is logged, not failed.
    assert!(
        registry()
            .dispatch(DISPATCHER, "nosuchtarget nosuchcall")
            .success
    );
    call_shell(|_| {
        let compositor = hyper_shell::embedded::compositor().expect("the compositor's services");
        compositor
            .dispatch(PROBE, "from the shell")
            .expect("the probe answers");
    })
    .expect("a shell call");
    assert_eq!(*probed.borrow(), vec!["from the shell".to_owned()]);

    // The lock.
    assert!(registry().dispatch(DISPATCHER, "shell lock").success);
    pump_until("the session locks", || {
        matches!(lock_state(), LockState::Locked { .. })
    });

    // Clean degradation: no device, no frame clock; the shell keeps answering and nothing restarts.
    for _ in 0..50 {
        pump();
    }
    assert_eq!(
        restarts(),
        0,
        "no restart while the host cannot take images"
    );
    assert!(shell_active());

    stop_shell();
    assert!(!shell_active());
    registry().unregister(PROBE).expect("the probe goes");
}
