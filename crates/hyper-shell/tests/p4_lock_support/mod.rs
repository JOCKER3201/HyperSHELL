// hyper-shell, no QML counterpart: what the lock's rig tests share: HyperTK's fake libpam built for the tests (never
// the system's libpam, never a real account or a real /etc/pam.d service), its scripts and transcript, a fake logind
// on the shell's private system bus (tests/common's `system_bus_address`), screenshots' contrast, and the
// rig's session left unlocked whatever a test did.
//
// The fake libpam is HyperTK's `crates/svc-pam/tests/fake_libpam/lib.rs` (beside this workspace, or
// `$HYPERTK_FAKE_LIBPAM` prebuilt), compiled with the toolchain's `rustc` exactly as `docs/api/hypertk-svc-pam.md`
// section 5 gives the command (variant `full`), into `CARGO_TARGET_TMPDIR/fake-libpam/full/libpam.so.0`, with a lock
// file around the build. Its transcript (`<script>.log`) says `answer 0 match` or `answer 0 mismatch`, never the
// answer. The fake logind's method signatures and signals are those of org.freedesktop.login1(5).
//
// Owner: p4-lock (docs/SHELL-P4.md).

#![allow(dead_code)]

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use hypertk_dbus::zvariant::{self, OwnedObjectPath};
use serde_json::Value;

/// The made-up passwords of the tests.
pub const RIGHT: &str = "right-made-up";
pub const WRONG: &str = "wrong-made-up";
/// The PAM service's name (the script's file name).
pub const SERVICE: &str = "hyper-shell";
/// The marker the shell wrote in the rig's runtime directory while it was HyperWM's client; the embedded shell writes
/// none (the lock is the compositor's), which rig_lock asserts.
pub const MARKER: &str = "hyper-shell-locked";

/// The fake libpam (`full` variant), built once per test process.
pub fn fake_libpam() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            if let Some(path) =
                std::env::var_os("HYPERTK_FAKE_LIBPAM").filter(|path| !path.is_empty())
            {
                return PathBuf::from(path);
            }
            build_fake_libpam()
        })
        .clone()
}

/// The fake's source beside this workspace.
fn fake_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../hypertk/crates/svc-pam/tests/fake_libpam/lib.rs")
}

/// `rustc --edition 2024 --crate-type cdylib --crate-name pam_fake -C panic=abort -C opt-level=1 -C
/// target-feature=-crt-static -o CARGO_TARGET_TMPDIR/fake-libpam/full/libpam.so.0 lib.rs`, under a lock file.
fn build_fake_libpam() -> PathBuf {
    let source = fake_source();
    assert!(
        source.is_file(),
        "the fake libpam's source {} is missing (HyperTK's hypertk-svc-pam tests)",
        source.display()
    );
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fake-libpam");
    let dir = root.join("full");
    std::fs::create_dir_all(&dir).expect("the fake libpam's directory");
    let output = dir.join("libpam.so.0");
    let scripts = root.join("default-scripts");
    std::fs::create_dir_all(&scripts).expect("the default script directory");
    let lock_file = std::fs::File::create(root.join("build.lock")).expect("the build's lock file");
    rustix::fs::flock(&lock_file, rustix::fs::FlockOperation::LockExclusive)
        .expect("the build's lock");
    let fresh = output.metadata().and_then(|built| built.modified()).ok()
        >= source.metadata().and_then(|source| source.modified()).ok()
        && output.is_file();
    if !fresh {
        let cargo = std::env::var_os("CARGO").expect("cargo sets CARGO for tests");
        let rustc = Path::new(&cargo).with_file_name("rustc");
        let mut command = Command::new(&rustc);
        command.env_clear();
        for name in ["PATH", "RUSTUP_TOOLCHAIN", "RUSTUP_HOME", "CARGO_HOME"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let result = command
            .env("HYPERTK_FAKE_PAM_DIR", &scripts)
            .args([
                "--edition",
                "2024",
                "--crate-type",
                "cdylib",
                "--crate-name",
                "pam_fake",
                "-C",
                "panic=abort",
                "-C",
                "opt-level=1",
                "-C",
                "target-feature=-crt-static",
                "-o",
            ])
            .arg(&output)
            .arg(&source)
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("{} does not run: {error}", rustc.display()));
        assert!(
            result.status.success(),
            "the fake libpam did not build: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    drop(lock_file);
    output
}

/// Writes the PAM script of the shell's service into `dir` (`HYPER_SHELL_PAM_DIR`): one password prompt expecting
/// `password`; returns the transcript's path.
pub fn pam_script(dir: &Path, password: &str) -> PathBuf {
    std::fs::create_dir_all(dir).expect("the script directory");
    let script = format!("auth\n  prompt-off \"Password: \" expect \"{password}\"\n");
    std::fs::write(dir.join(SERVICE), script).expect("the PAM script");
    let transcript = dir.join(format!("{SERVICE}.log"));
    let _ = std::fs::remove_file(&transcript);
    transcript
}

/// The transcript's lines so far.
pub fn transcript(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Waits (bounded) until the transcript has `count` lines equal to `line`.
pub fn wait_for_line(path: &Path, line: &str, count: usize, timeout: Duration) -> bool {
    wait_for(timeout, || {
        transcript(path)
            .iter()
            .filter(|entry| entry.as_str() == line)
            .count()
            >= count
    })
}

/// Polls `done` every 50 ms until it holds or `timeout` passed.
pub fn wait_for(timeout: Duration, done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The variables of the test's environment (the rig's) that hyperctl and the helper programs need.
fn rig_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    crate::common::passed_env()
        .into_iter()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            [
                "PATH",
                "WAYLAND_DISPLAY",
                "XDG_RUNTIME_DIR",
                "HYPERWM_INSTANCE_SIGNATURE",
            ]
            .contains(&name.as_ref())
        })
        .collect()
}

/// A program of the rig: `$<variable>`, else in `PATH`.
fn program(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// `hyperctl ARGS` in the rig: its stdout.
pub fn hyperctl(args: &[&str]) -> String {
    let output = Command::new(program("hyperctl", "HYPERTK_RIG_HYPERCTL"))
        .args(args)
        .env_clear()
        .envs(rig_env())
        .stdin(Stdio::null())
        .output()
        .expect("hyperctl runs");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// `hyperctl -j locked`: whether HyperWM's session is locked.
pub fn session_locked() -> bool {
    serde_json::from_str::<Value>(&hyperctl(&["-j", "locked"]))
        .ok()
        .and_then(|value| value.get("locked").and_then(Value::as_bool))
        .unwrap_or(false)
}

/// Lets a lock client take over a lock whose client died (`misc:allow_session_lock_restore` in the rig's
/// `hyperwm.lua`), so that a failed test can be cleaned up and the shell's restart lock can be tested; the rig's own
/// compositor only.
pub fn allow_lock_restore() {
    crate::common::set_hyperwm_option("misc.allow_session_lock_restore", "true");
}

/// Where the client shell wrote its marker in the rig's runtime directory.
pub fn marker_path() -> PathBuf {
    crate::common::rig_runtime_dir().join(MARKER)
}

/// Leaves the running rig's session unlocked: when HyperWM is still locked (the shell's lock client died with the lock
/// up), a lock client of this process takes the lock over and unlocks; the marker goes. Does nothing when no shell
/// runs: every shell start is a fresh rig, which never begins locked, and a stopped shell's rig is gone with its lock.
pub fn unlock_if_locked() {
    if !crate::common::shell_runs() {
        return;
    }
    let _ = std::fs::remove_file(marker_path());
    if !session_locked() {
        return;
    }
    allow_lock_restore();
    let app = hypertk::App::new(hypertk::AppOptions {
        app_id: "hyper-shell-rig-unlock".to_owned(),
        disable_accessibility: true,
        wayland_display: Some(crate::common::rig_wayland_display()),
        ..hypertk::AppOptions::default()
    })
    .expect("a connection to the rig's compositor");
    let lock = hypertk::SessionLock::lock(&app).expect("a session lock");
    lock.per_screen(|_| {});
    let event_loop = app.event_loop();
    let end = Instant::now() + Duration::from_secs(5);
    while !lock.is_locked().get_untracked() && Instant::now() < end {
        let _ = event_loop.dispatch(Some(Duration::from_millis(20)));
    }
    lock.unlock();
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        let _ = event_loop.dispatch(Some(Duration::from_millis(20)));
    }
    assert!(
        wait_for(Duration::from_secs(5), || !session_locked()),
        "the rig's session could not be unlocked"
    );
}

/// `hypertk-keyboard STEPS...` into the focused surface.
pub fn keyboard(steps: &[&str]) {
    let status = crate::common::rig_command(crate::common::hypertk_program(
        "hypertk-keyboard",
        "HYPERTK_KEYBOARD",
    ))
    .args(steps)
    .env_clear()
    .envs(rig_env())
    .stdin(Stdio::null())
    .status()
    .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// A monitor of the rig: its name, place and logical size, and its scale.
#[derive(Clone, Debug)]
pub struct Monitor {
    pub name: String,
    pub logical_width: f64,
    pub logical_height: f64,
    pub scale: f64,
}

/// The rig's monitors (`hyperctl monitors -j`).
pub fn monitors() -> Vec<Monitor> {
    crate::common::monitors()
        .iter()
        .map(|monitor| {
            let number = |name: &str| monitor.get(name).and_then(Value::as_f64).unwrap_or(0.0);
            let scale = number("scale").max(1.0);
            Monitor {
                name: monitor
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                logical_width: number("width") / scale,
                logical_height: number("height") / scale,
                scale,
            }
        })
        .collect()
}

/// A left click at a point of a monitor (logical px) with `hypertk-pointer`.
pub fn click(monitor: &Monitor, x: f64, y: f64) {
    let status = crate::common::rig_command(crate::common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ))
    .args(["--output", &monitor.name, "--extent"])
    .args([
        monitor.logical_width.round().to_string(),
        monitor.logical_height.round().to_string(),
    ])
    .args(["wait", "300", "move"])
    .args([x.round().to_string(), y.round().to_string()])
    .args(["wait", "300", "click", "wait", "500"])
    .env_clear()
    .envs(rig_env())
    .stdin(Stdio::null())
    .status()
    .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// The luminance range (max − min of 0.299 R + 0.587 G + 0.114 B) in a region of a screenshot given in fractions of
/// its width and height.
pub fn contrast(shot: &(u32, u32, Vec<u8>), x: (f64, f64), y: (f64, f64)) -> f64 {
    let (width, height, pixels) = shot;
    let (x0, x1) = (
        (x.0 * f64::from(*width)) as u32,
        (x.1 * f64::from(*width)) as u32,
    );
    let (y0, y1) = (
        (y.0 * f64::from(*height)) as u32,
        (y.1 * f64::from(*height)) as u32,
    );
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for row in y0..y1.min(*height) {
        for column in x0..x1.min(*width) {
            let at = ((row * width + column) * 4) as usize;
            let luminance = 0.299 * f64::from(pixels[at])
                + 0.587 * f64::from(pixels[at + 1])
                + 0.114 * f64::from(pixels[at + 2]);
            low = low.min(luminance);
            high = high.max(luminance);
        }
    }
    if high < low { 0.0 } else { high - low }
}

/// The fraction of pixels that differ (by more than 8 in a channel) between two screenshots of the same size.
pub fn changed_fraction(before: &(u32, u32, Vec<u8>), after: &(u32, u32, Vec<u8>)) -> f64 {
    if before.0 != after.0 || before.1 != after.1 {
        return 1.0;
    }
    let pixels = before.2.len() / 4;
    let changed = before
        .2
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.2.as_chunks::<4>().0)
        .filter(|(a, b)| {
            a.iter()
                .zip(b.iter())
                .take(3)
                .any(|(a, b)| a.abs_diff(*b) > 8)
        })
        .count();
    changed as f64 / pixels.max(1) as f64
}

// ---- The fake logind ----

/// The fake logind's session.
pub const SESSION_ID: &str = "c7";
pub const SESSION_PATH: &str = "/org/freedesktop/login1/session/_3c7";
const LOGIN1_NAME: &str = "org.freedesktop.login1";
const LOGIN1_PATH: &str = "/org/freedesktop/login1";

/// What the fake logind was asked (in order) and keeps.
#[derive(Clone, Default)]
pub struct LogindLog(Arc<Mutex<Vec<String>>>);

impl LogindLog {
    fn push(&self, call: String) {
        self.0.lock().unwrap().push(call);
    }

    pub fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    pub fn contains(&self, call: &str) -> bool {
        self.0.lock().unwrap().iter().any(|entry| entry == call)
    }
}

/// The fake's state.
#[derive(Default)]
struct LogindState {
    log: LogindLog,
    locked_hint: Mutex<bool>,
    /// The fake's ends of the inhibitors' sockets.
    pipes: Mutex<Vec<OwnedFd>>,
}

struct Manager {
    state: Arc<LogindState>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    #[zbus(name = "GetSession")]
    fn get_session(&self, id: String) -> zbus::fdo::Result<OwnedObjectPath> {
        self.state.log.push(format!("GetSession({id})"));
        if id == SESSION_ID {
            Ok(OwnedObjectPath::try_from(SESSION_PATH).expect("a path"))
        } else {
            Err(zbus::fdo::Error::Failed(format!("no session {id}")))
        }
    }

    #[zbus(name = "GetSessionByPID")]
    fn get_session_by_pid(&self, pid: u32) -> OwnedObjectPath {
        self.state.log.push(format!("GetSessionByPID({pid})"));
        OwnedObjectPath::try_from(SESSION_PATH).expect("a path")
    }

    #[zbus(name = "Inhibit")]
    fn inhibit(
        &self,
        what: String,
        who: String,
        why: String,
        mode: String,
    ) -> zbus::fdo::Result<zvariant::OwnedFd> {
        self.state
            .log
            .push(format!("Inhibit({what},{who},{why},{mode})"));
        let (kept, given) = std::os::unix::net::UnixStream::pair()
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        self.state.pipes.lock().unwrap().push(OwnedFd::from(kept));
        Ok(zvariant::OwnedFd::from(OwnedFd::from(given)))
    }

    #[zbus(name = "CanSuspend")]
    fn can_suspend(&self) -> String {
        "na".to_owned()
    }

    #[zbus(name = "CanPowerOff")]
    fn can_power_off(&self) -> String {
        "na".to_owned()
    }

    #[zbus(name = "CanReboot")]
    fn can_reboot(&self) -> String {
        "na".to_owned()
    }

    #[zbus(name = "CanHibernate")]
    fn can_hibernate(&self) -> String {
        "na".to_owned()
    }

    #[zbus(name = "CanHybridSleep")]
    fn can_hybrid_sleep(&self) -> String {
        "na".to_owned()
    }
}

struct Session {
    state: Arc<LogindState>,
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl Session {
    #[zbus(property)]
    fn id(&self) -> String {
        SESSION_ID.to_owned()
    }

    #[zbus(property)]
    fn name(&self) -> String {
        "tester".to_owned()
    }

    #[zbus(property)]
    fn user(&self) -> (u32, OwnedObjectPath) {
        (
            1234,
            OwnedObjectPath::try_from("/org/freedesktop/login1/user/_1234").expect("a path"),
        )
    }

    #[zbus(property)]
    fn seat(&self) -> (String, OwnedObjectPath) {
        (
            "seat0".to_owned(),
            OwnedObjectPath::try_from("/org/freedesktop/login1/seat/seat0").expect("a path"),
        )
    }

    #[zbus(property)]
    fn class(&self) -> String {
        "user".to_owned()
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "wayland".to_owned()
    }

    #[zbus(property)]
    fn state(&self) -> String {
        "active".to_owned()
    }

    #[zbus(property)]
    fn active(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        *self.state.locked_hint.lock().unwrap()
    }

    #[zbus(property)]
    fn idle_hint(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn idle_since_hint_monotonic(&self) -> u64 {
        0
    }

    #[zbus(name = "SetLockedHint")]
    fn set_locked_hint(&self, locked: bool) {
        *self.state.locked_hint.lock().unwrap() = locked;
        self.state.log.push(format!("SetLockedHint({locked})"));
    }

    #[zbus(name = "SetIdleHint")]
    fn set_idle_hint(&self, idle: bool) {
        self.state.log.push(format!("SetIdleHint({idle})"));
    }
}

/// A fake logind serving the manager and one session on the shell's system bus; dropped, it leaves.
pub struct FakeLogind {
    connection: zbus::blocking::Connection,
    state: Arc<LogindState>,
    /// The test's private system bus ([`crate::common::system_bus`]), held while the fake lives.
    _bus: Arc<hypertk_dbus::testing::PrivateBus>,
}

impl FakeLogind {
    /// Serves `org.freedesktop.login1` on the shell's system bus ([`crate::common::system_bus_address`]); may start
    /// before the shell.
    pub fn start() -> FakeLogind {
        let bus = crate::common::system_bus();
        let state = Arc::new(LogindState::default());
        let connection = zbus::blocking::connection::Builder::address(bus.address())
            .expect("the bus's address")
            .serve_at(
                LOGIN1_PATH,
                Manager {
                    state: state.clone(),
                },
            )
            .expect("the manager")
            .serve_at(
                SESSION_PATH,
                Session {
                    state: state.clone(),
                },
            )
            .expect("the session")
            .name(LOGIN1_NAME)
            .expect("the name")
            .build()
            .expect("the fake logind");
        FakeLogind {
            connection,
            state,
            _bus: bus,
        }
    }

    /// What it was asked.
    pub fn log(&self) -> LogindLog {
        self.state.log.clone()
    }

    /// The session's `Lock` signal (`loginctl lock-session`).
    pub fn emit_lock(&self) {
        self.connection
            .emit_signal(
                None::<&str>,
                SESSION_PATH,
                "org.freedesktop.login1.Session",
                "Lock",
                &(),
            )
            .expect("the Lock signal");
    }
}
