// hyper-shell, no QML counterpart: hyper-screenshot against a real compositor in HyperTK's test rig (labwc headless
// with HyperWM nested in it, private buses and runtime directory). The expected pixels and geometry come from the
// system's own tools (`grim`, `hyperctl`); input goes through HyperTK's `hypertk-pointer` and `hypertk-keyboard`.
//
// Run: HYPERTK_RIG_HYPERWM=<HyperWM binary> cargo xtask rig run --instance app-screenshot -- cargo test --offline \
//      -p hyper-screenshot -- --ignored --test-threads=1
// The helper programs come from `$HYPERTK_POINTER`, `$HYPERTK_KEYBOARD`, `$HYPERTK_TOPLEVEL`, else from the target
// directory of this test (`cargo build -p hypertk-demo --bins` in HyperTK with the same CARGO_TARGET_DIR), else from
// HyperTK's own target directory beside this workspace.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

const RIG: &str = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1";

/// The variable that marks every process a test starts (inherited by the program's detached children), so the test
/// finds exactly its own processes through `/proc/*/environ`, never by command line.
const TAG_VARIABLE: &str = "HYPER_SCREENSHOT_TEST_TAG";

/// A fresh directory of a test under `CARGO_TARGET_TMPDIR`.
fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "rig-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// The variables of the rig the programs need.
fn passed_env() -> Vec<(OsString, OsString)> {
    const NAMES: &[&str] = &[
        "PATH",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "HYPERWM_INSTANCE_SIGNATURE",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_DATA_DIRS",
        "LD_LIBRARY_PATH",
        "RUST_BACKTRACE",
    ];
    std::env::vars_os()
        .filter(|(name, _)| {
            let name = name.to_string_lossy();
            NAMES.contains(&name.as_ref())
                || name.starts_with("VK_")
                || name.starts_with("MESA_")
                || name.starts_with("__EGL_")
                || (name.starts_with("HYPERTK_") && !name.starts_with("HYPERTK_RIG_"))
        })
        .collect()
}

/// A rig program: `$<variable>`, else `PATH` (HyperTK's lookup).
fn program(name: &str, variable: &str) -> PathBuf {
    hypertk_xtask::rig::find_program(name, variable).unwrap_or_else(|| PathBuf::from(name))
}

/// A HyperTK helper program (`hypertk-pointer`, ...): `$<variable>`, else beside the program under test, else in
/// HyperTK's target directory.
fn helper(name: &str, variable: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let beside = Path::new(env!("CARGO_BIN_EXE_hyper-screenshot"))
        .parent()
        .map(|dir| dir.join(name));
    let hypertk = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../hypertk/target/debug")
        .join(name);
    beside
        .into_iter()
        .chain([hypertk])
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!("{name} missing: build it (cargo build -p hypertk-demo --bins in HyperTK) or set {variable}")
        })
}

/// A child of the test, killed and reaped on drop.
struct Spawned {
    child: Child,
}

impl Spawned {
    /// Waits for the exit (bounded); its status code and stdout.
    fn finish(mut self, timeout: Duration) -> (Option<i32>, String) {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                let mut out = String::new();
                if let Some(mut stdout) = self.child.stdout.take() {
                    let _ = stdout.read_to_string(&mut out);
                }
                return (status.code(), out);
            }
            assert!(
                Instant::now() < deadline,
                "the program did not exit within {timeout:?}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Spawned {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The test's own settings directories under `dir` (made when missing): `HYPERDE_CONFIG_DIR`, `HYPERDE_STATE_DIR` and
/// `HYPERDE_DEFAULTS_DIR`, so that the program reads no settings file of the machine (without files the shell's
/// built-in values apply).
fn settings_env(dir: &Path) -> Vec<(&'static str, PathBuf)> {
    let env = vec![
        ("HYPERDE_CONFIG_DIR", dir.join("settings/config")),
        ("HYPERDE_STATE_DIR", dir.join("settings/state")),
        ("HYPERDE_DEFAULTS_DIR", dir.join("settings/defaults")),
    ];
    for (_, path) in &env {
        std::fs::create_dir_all(path).expect("a settings directory");
    }
    env
}

/// `hyper-screenshot ARGS` in the rig with a private home, cache and settings directories, tagged with `tag`.
fn start_screenshot(dir: &Path, tag: &str, args: &[&str]) -> Spawned {
    std::fs::create_dir_all(dir.join("home")).expect("home");
    let child = Command::new(env!("CARGO_BIN_EXE_hyper-screenshot"))
        .args(args)
        .env_clear()
        .envs(passed_env())
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .envs(settings_env(dir))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("HYPERTK_LOG", "info")
        .env(TAG_VARIABLE, tag)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(
            std::fs::File::create(dir.join("stderr.log")).expect("the log"),
        ))
        .spawn()
        .expect("hyper-screenshot starts");
    Spawned { child }
}

/// The pids of the processes that carry `tag` in their environment.
fn tagged(tag: &str) -> Vec<u32> {
    let needle = format!("{TAG_VARIABLE}={tag}");
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|bytes| bytes.split(|b| *b == 0).any(|var| var == needle.as_bytes()))
        })
        .collect()
}

/// Waits until no process carries `tag`; stops the rest by pid (the system's `kill`) and says whether they had ended.
fn tagged_processes_end(tag: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let left = tagged(tag);
        if left.is_empty() {
            return true;
        }
        if Instant::now() >= deadline {
            for pid in left {
                let _ = Command::new("kill").arg(pid.to_string()).status();
            }
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `hyperctl ARGS` parsed as JSON.
fn hyperctl_json(args: &[&str]) -> Value {
    let output = Command::new(program("hyperctl", "HYPERTK_RIG_HYPERCTL"))
        .args(args)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("hyperctl runs");
    serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
}

fn monitors() -> Vec<Value> {
    hyperctl_json(&["monitors", "-j"])
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn int(value: &Value, name: &str) -> i32 {
    value.get(name).and_then(Value::as_i64).unwrap_or(0) as i32
}

/// The logical rectangle of a monitor (`hyprlandMonitorGeometry`'s formula) and its name.
fn monitor_rect(monitor: &Value) -> (String, i32, i32, i32, i32) {
    let scale = monitor.get("scale").and_then(Value::as_f64).unwrap_or(1.0);
    let (mut w, mut h) = (int(monitor, "width"), int(monitor, "height"));
    if int(monitor, "transform") % 2 == 1 {
        std::mem::swap(&mut w, &mut h);
    }
    (
        monitor
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        int(monitor, "x"),
        int(monitor, "y"),
        (f64::from(w) / scale) as i32,
        (f64::from(h) / scale) as i32,
    )
}

/// The rig's first output at scale 1 (pixel-exact comparisons).
fn unscaled_monitor() -> (String, i32, i32, i32, i32) {
    let monitors = monitors();
    let monitor = monitors
        .iter()
        .find(|m| m.get("scale").and_then(Value::as_f64) == Some(1.0))
        .or(monitors.first())
        .expect("a monitor");
    monitor_rect(monitor)
}

/// The outputs that show a layer surface of `namespace`.
fn layer_outputs(namespace: &str) -> Vec<String> {
    let json = hyperctl_json(&["layers", "-j"]);
    let mut outputs = Vec::new();
    for (output, monitor) in json.as_object().into_iter().flatten() {
        let levels = monitor.get("levels").and_then(Value::as_object);
        let shown =
            levels.into_iter().flatten().any(|(_, surfaces)| {
                surfaces.as_array().into_iter().flatten().any(|surface| {
                    surface.get("namespace").and_then(Value::as_str) == Some(namespace)
                })
            });
        if shown {
            outputs.push(output.clone());
        }
    }
    outputs
}

/// Waits until every monitor shows a layer surface of `namespace`.
fn wait_for_layers(namespace: &str, dir: &Path) {
    let count = monitors().len();
    let deadline = Instant::now() + Duration::from_secs(30);
    while layer_outputs(namespace).len() < count {
        assert!(
            Instant::now() < deadline,
            "no {namespace} layers on every output: {}",
            std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // The first frame is on screen after the map.
    std::thread::sleep(Duration::from_millis(300));
}

fn run_helper(program: PathBuf, args: &[String]) {
    let status = Command::new(&program)
        .args(args)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .status()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    assert!(status.success(), "{}: {status}", program.display());
}

/// `hypertk-pointer --output NAME --extent W H STEPS...` (positions in the output's logical pixels).
fn pointer(output: &str, extent: (i32, i32), steps: &[&str]) {
    let mut args = vec![
        "--output".to_owned(),
        output.to_owned(),
        "--extent".to_owned(),
        extent.0.to_string(),
        extent.1.to_string(),
    ];
    args.extend(steps.iter().map(|s| (*s).to_owned()));
    run_helper(helper("hypertk-pointer", "HYPERTK_POINTER"), &args);
}

/// `hypertk-keyboard STEPS...`.
fn keyboard(steps: &[&str]) {
    let args: Vec<String> = steps.iter().map(|s| (*s).to_owned()).collect();
    run_helper(helper("hypertk-keyboard", "HYPERTK_KEYBOARD"), &args);
}

/// A PNG file as straight RGBA8 with its size.
fn decode_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buffer = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut buffer).expect("the frame");
    let bytes = &buffer[..info.buffer_size()];
    let rgba = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => bytes.to_vec(),
        (png::ColorType::Rgb, png::BitDepth::Eight) => bytes
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        other => panic!("an unexpected PNG format {other:?}"),
    };
    (info.width, info.height, rgba)
}

/// `grim ARGS FILE` read back.
fn grim(args: &[&str], dir: &Path, name: &str) -> (u32, u32, Vec<u8>) {
    let file = dir.join(name);
    let output = Command::new(program("grim", "HYPERTK_RIG_GRIM"))
        .args(args)
        .arg(&file)
        .env_clear()
        .envs(passed_env())
        .stdin(Stdio::null())
        .output()
        .expect("grim runs");
    assert!(
        output.status.success(),
        "grim: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    decode_png(&std::fs::read(&file).expect("grim's file"))
}

/// Asserts two images are equal within 1 per channel (8-bit rounding of the capture paths).
fn assert_same_image(what: &str, got: &(u32, u32, Vec<u8>), want: &(u32, u32, Vec<u8>)) {
    assert_eq!((got.0, got.1), (want.0, want.1), "{what}: size");
    let differing = got
        .2
        .as_chunks::<4>()
        .0
        .iter()
        .zip(want.2.as_chunks::<4>().0)
        .filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 1))
        .count();
    assert_eq!(differing, 0, "{what}: pixels differing from grim's");
}

/// An application window of one colour (`hypertk-toplevel`) on the unscaled output, killed on drop.
struct Toplevel {
    _child: Spawned,
    at: (i32, i32),
    size: (i32, i32),
}

impl Toplevel {
    fn start(color: &str, app_id: &str) -> Toplevel {
        // Focus the unscaled output first: the window opens on the focused monitor.
        let (name, _, _, w, h) = unscaled_monitor();
        pointer(
            &name,
            (w, h),
            &["move", &(w / 2).to_string(), &(h / 2).to_string()],
        );
        let child = Command::new(helper("hypertk-toplevel", "HYPERTK_TOPLEVEL"))
            .args(["--app-id", app_id, "--color", color, "--size", "600x400"])
            .env_clear()
            .envs(passed_env())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("hypertk-toplevel starts");
        let child = Spawned { child };
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let clients = hyperctl_json(&["clients", "-j"]);
            let found = clients.as_array().into_iter().flatten().find(|client| {
                client.get("class").and_then(Value::as_str) == Some(app_id)
                    && client.get("mapped").and_then(Value::as_bool) == Some(true)
            });
            if let Some(client) = found {
                let pair = |name: &str| {
                    let values = client
                        .get(name)
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    (
                        values.first().and_then(Value::as_i64).unwrap_or(0) as i32,
                        values.get(1).and_then(Value::as_i64).unwrap_or(0) as i32,
                    )
                };
                let size = pair("size");
                if size.0 > 0 && size.1 > 0 {
                    // Let the first frame and the layout settle.
                    std::thread::sleep(Duration::from_millis(700));
                    let clients = hyperctl_json(&["clients", "-j"]);
                    let client = clients
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|c| c.get("class").and_then(Value::as_str) == Some(app_id))
                        .cloned()
                        .unwrap_or_else(|| client.clone());
                    let pair = |name: &str| {
                        let values = client
                            .get(name)
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        (
                            values.first().and_then(Value::as_i64).unwrap_or(0) as i32,
                            values.get(1).and_then(Value::as_i64).unwrap_or(0) as i32,
                        )
                    };
                    return Toplevel {
                        _child: child,
                        at: pair("at"),
                        size: pair("size"),
                    };
                }
            }
            assert!(Instant::now() < deadline, "the toplevel did not map");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The drag of the region tests: (100, 100) to (299, 199) on the unscaled output, then Return.
fn drag_region_and_confirm(output: &str, extent: (i32, i32)) {
    drag_region(output, extent);
    keyboard(&["key", "Return"]);
}

/// Drags the region (100, 100) 200x100 on `output` with the pointer.
fn drag_region(output: &str, extent: (i32, i32)) {
    pointer(
        output,
        extent,
        &[
            // A new virtual pointer's first motion enters the overlay at (-1, -1) (observed in the rig): move
            // once more before the press.
            "move", "50", "50", "wait", "100", "move", "100", "100", "wait", "100", "down", "wait",
            "50", "move", "180", "140", "wait", "50", "move", "299", "199", "wait", "100", "up",
            "wait", "100",
        ],
    );
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn region_equals_grims_crop() {
    let _ = RIG;
    let dir = test_dir("region");
    let _window = Toplevel::start("336699", "org.example.ScreenshotRegion");
    let (name, x, y, w, h) = unscaled_monitor();
    let geometry = format!("{},{} 200x100", x + 100, y + 100);
    let expected = grim(&["-g", &geometry], &dir, "grim.png");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let tag = format!("region-{}", std::process::id());
    let child = start_screenshot(
        &dir,
        &tag,
        &[
            "region",
            "--no-notify",
            "--no-clipboard",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "r.png",
        ],
    );
    wait_for_layers("hyper-screenshot", &dir);
    drag_region_and_confirm(&name, (w, h));
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    let path = out.join("r.png");
    assert_eq!(stdout.trim(), path.to_str().unwrap());
    let got = decode_png(&std::fs::read(&path).expect("the screenshot"));
    // DMS's inclusive floor rule: (100, 100) to (299, 199) is 200 × 100 at scale 1.
    assert_same_image("region", &got, &expected);
    // The last region was saved for `last`.
    let state = std::fs::read_to_string(dir.join("cache/hyper-screenshot/screenshot-state.json"))
        .expect("the state");
    let state: Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["last_region"]["width"], 200);
    assert_eq!(state["last_region"]["output"], name.as_str());
    // `last` replays it: its geometry, and its capture equals grim's crop too. A live capture: the pointer, left at
    // the region's corner by the drag, goes elsewhere first (the compositor showed two pixels of it in the region there).
    pointer(&name, (w, h), &["move", "10", "10", "wait", "200"]);
    let (code, stdout) =
        start_screenshot(&dir, &tag, &["last", "-g"]).finish(Duration::from_secs(30));
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("{geometry}\n"));
    let (code, _) = start_screenshot(
        &dir,
        &tag,
        &[
            "last",
            "--no-notify",
            "--no-clipboard",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "l.png",
        ],
    )
    .finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    let replayed = decode_png(&std::fs::read(out.join("l.png")).expect("the replayed region"));
    assert_same_image("last", &replayed, &expected);
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn geometry_prints_the_drag() {
    let dir = test_dir("geometry");
    let (name, x, y, w, h) = unscaled_monitor();
    let tag = format!("geometry-{}", std::process::id());
    let child = start_screenshot(&dir, &tag, &["region", "-g"]);
    wait_for_layers("hyper-screenshot", &dir);
    drag_region_and_confirm(&name, (w, h));
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("{},{} 200x100\n", x + 100, y + 100));
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn window_equals_grims_crop_of_the_active_window() {
    let dir = test_dir("window");
    let _window = Toplevel::start("c04080", "org.example.ScreenshotWindow");
    let active = hyperctl_json(&["activewindow", "-j"]);
    let pair = |name: &str| {
        let values = active[name].as_array().cloned().unwrap_or_default();
        (
            values[0].as_i64().unwrap() as i32,
            values[1].as_i64().unwrap() as i32,
        )
    };
    let (at, size) = (pair("at"), pair("size"));
    assert_eq!(active["class"], "org.example.ScreenshotWindow");
    let expected = grim(
        &["-g", &format!("{},{} {}x{}", at.0, at.1, size.0, size.1)],
        &dir,
        "grim.png",
    );
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let tag = format!("window-{}", std::process::id());
    let child = start_screenshot(
        &dir,
        &tag,
        &[
            "window",
            "--no-notify",
            "--no-clipboard",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "w.png",
        ],
    );
    let (code, _) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    let got = decode_png(&std::fs::read(out.join("w.png")).expect("the screenshot"));
    assert_same_image("window", &got, &expected);
    // `--geometry` prints the same rectangle.
    let child = start_screenshot(&dir, &tag, &["window", "-g"]);
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("{},{} {}x{}\n", at.0, at.1, size.0, size.1));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn output_screenshot_equals_grim() {
    let dir = test_dir("output");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    for monitor in monitors() {
        let (name, ..) = monitor_rect(&monitor);
        let expected = grim(&["-o", &name], &dir, &format!("grim-{name}.png"));
        let tag = format!("output-{name}-{}", std::process::id());
        let file = format!("{name}.png");
        let child = start_screenshot(
            &dir,
            &tag,
            &[
                "output",
                &name,
                "--no-notify",
                "--no-clipboard",
                "-d",
                out.to_str().unwrap(),
                "--filename",
                &file,
            ],
        );
        let (code, _) = child.finish(Duration::from_secs(30));
        assert_eq!(
            code,
            Some(0),
            "{}",
            std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
        );
        let got = decode_png(&std::fs::read(out.join(&file)).expect("the screenshot"));
        assert_same_image(&name, &got, &expected);
        // `--stdout`: the PNG and nothing else.
        let tag = format!("stdout-{name}-{}", std::process::id());
        let mut child = start_screenshot(&dir, &tag, &["output", &name, "--stdout"]);
        let mut bytes = Vec::new();
        child
            .child
            .stdout
            .take()
            .expect("stdout")
            .read_to_end(&mut bytes)
            .expect("the PNG");
        let (code, _) = child.finish(Duration::from_secs(30));
        assert_eq!(code, Some(0));
        assert_same_image(&format!("{name} on stdout"), &decode_png(&bytes), &expected);
    }
    // `all` with `--json`: one composite at the largest scale (captureAllScreens' layout of hyperctl's monitors).
    let monitors = monitors();
    let max_scale = monitors
        .iter()
        .map(|m| m["scale"].as_f64().unwrap())
        .fold(1.0f64, f64::max);
    let (mut x1, mut y1, mut x2, mut y2) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for monitor in &monitors {
        let scale = monitor["scale"].as_f64().unwrap();
        let (mut bw, mut bh) = (int(monitor, "width"), int(monitor, "height"));
        if int(monitor, "transform") % 2 == 1 {
            std::mem::swap(&mut bw, &mut bh);
        }
        let cx = (f64::from(int(monitor, "x")) * max_scale).round() as i32;
        let cy = (f64::from(int(monitor, "y")) * max_scale).round() as i32;
        let cw = (f64::from(bw) * max_scale / scale).round() as i32;
        let ch = (f64::from(bh) * max_scale / scale).round() as i32;
        (x1, y1, x2, y2) = (x1.min(cx), y1.min(cy), x2.max(cx + cw), y2.max(cy + ch));
    }
    let tag = format!("all-{}", std::process::id());
    let child = start_screenshot(
        &dir,
        &tag,
        &[
            "all",
            "--json",
            "--no-notify",
            "--no-clipboard",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "all.png",
        ],
    );
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    let scale = if max_scale == max_scale.trunc() {
        format!("{}", max_scale as i64)
    } else {
        format!("{max_scale}")
    };
    assert_eq!(
        stdout,
        format!(
            "{{\"status\":\"success\",\"path\":\"{}\",\"width\":{},\"height\":{},\"scale\":{scale},\"mime\":\"image/png\"}}\n",
            out.join("all.png").display(),
            x2 - x1,
            y2 - y1
        )
    );
    let all = decode_png(&std::fs::read(out.join("all.png")).expect("the composite"));
    assert_eq!((all.0 as i32, all.1 as i32), (x2 - x1, y2 - y1));
}

/// A clipboard client of the test on the rig's compositor (a `DataControl` on a bare connection).
struct ClipboardClient {
    event_loop: hypertk::core::EventLoop,
    control: hypertk_svc_wayland::DataControl,
    // Keeps the connection's source registered.
    _source: hypertk::core::Registration,
}

impl ClipboardClient {
    fn connect() -> ClipboardClient {
        use hypertk::core::{EventLoop, Interest};
        use hypertk::protocols::GlobalList;
        use hypertk::protocols::wayland::{CcWlSeat, WL_SEAT_INTERFACE};
        use hypertk::wayland_client::Connection;
        use hypertk_svc_wayland::DataControl;

        let event_loop = EventLoop::new().expect("an event loop");
        let conn = Connection::connect(None).expect("the rig's compositor");
        let globals = GlobalList::new(&conn).expect("globals");
        let source = event_loop
            .add_source(
                conn.get_fd(),
                Interest::READABLE,
                hypertk::WaylandSource::new(conn.clone()),
            )
            .expect("the source");
        let seat = CcWlSeat::new(globals.bind(&WL_SEAT_INTERFACE, 1..=9).expect("a seat"));
        let control = DataControl::new(&conn, &globals, &seat).expect("data control");
        conn.roundtrip().expect("roundtrip");
        ClipboardClient {
            event_loop,
            control,
            _source: source,
        }
    }

    /// Runs the loop until `condition` holds (at most 10 s); whether it does.
    fn wait(&self, condition: &dyn Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        self.event_loop
            .block_on(async {
                while !condition() && Instant::now() < deadline {
                    hypertk::core::sleep(Duration::from_millis(20)).await;
                }
            })
            .expect("loop");
        condition()
    }

    /// The clipboard's current offer, waited for.
    fn offer(&self) -> hypertk_svc_wayland::Offer {
        use hypertk_svc_wayland::SelectionKind;
        assert!(
            self.wait(&|| self.control.selection(SelectionKind::Clipboard).is_some()),
            "no clipboard offer"
        );
        self.control
            .selection(SelectionKind::Clipboard)
            .expect("an offer")
    }

    /// The bytes the offering client sends for `mime`.
    fn receive(&self, offer: &hypertk_svc_wayland::Offer, mime: &str) -> Vec<u8> {
        self.event_loop
            .block_on(offer.receive(mime, 256 << 20))
            .expect("loop")
            .unwrap_or_else(|error| panic!("receiving {mime}: {error}"))
    }

    /// Takes the selection (the offering `clipboard-serve` child then ends), and waits until `tag`'s processes have.
    fn replace_and_wait_for_exit(&self, tag: &str) {
        use hypertk_svc_wayland::{SelectionData, SelectionKind};
        self.control
            .set_selection(SelectionKind::Clipboard, SelectionData::text("replaced"))
            .expect("a selection");
        assert!(
            self.wait(&|| tagged(tag).is_empty()),
            "clipboard-serve did not exit"
        );
        assert!(tagged_processes_end(tag, Duration::from_secs(1)));
    }
}

/// An image without a file (`--no-file`): the clipboard offers exactly `image/png` (`copyImageToClipboard`), and its
/// pixels are the output's.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn clipboard_holds_the_png() {
    let dir = test_dir("clipboard");
    let focused = monitors()
        .into_iter()
        .find(|m| m["focused"] == true)
        .map(|m| monitor_rect(&m).0)
        .expect("a focused monitor");
    let expected = grim(&["-o", &focused], &dir, "grim.png");
    let tag = format!("clipboard-{}", std::process::id());
    let child = start_screenshot(&dir, &tag, &["full", "--no-file", "--no-notify"]);
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    assert_eq!(stdout, "Copied to clipboard\n");
    assert_eq!(tagged(&tag).len(), 1, "the clipboard-serve child serves");

    let client = ClipboardClient::connect();
    let offer = client.offer();
    assert_eq!(offer.mime_types(), vec!["image/png".to_owned()]);
    let bytes = client.receive(&offer, "image/png");
    assert_same_image("clipboard", &decode_png(&bytes), &expected);

    // Another selection ends the child.
    client.replace_and_wait_for_exit(&tag);
}

/// The default case, a saved file and the clipboard: the offers of `FileOffers` (`x-special/gnome-copied-files`,
/// `text/uri-list`, `text/plain`, then `image/png`), in that order, with the contents the specification gives
/// (`copy\nfile://URI`, `file://URI\r\n`, the path, the file's bytes). The file's name has a space, so the URI is
/// escaped as Go's `url.URL{Scheme: "file", Path}` writes it (`%20`).
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn clipboard_holds_the_saved_file() {
    let dir = test_dir("clipboard-file");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let focused = monitors()
        .into_iter()
        .find(|m| m["focused"] == true)
        .map(|m| monitor_rect(&m).0)
        .expect("a focused monitor");
    let expected = grim(&["-o", &focused], &dir, "grim.png");
    let tag = format!("clipboard-file-{}", std::process::id());
    let child = start_screenshot(
        &dir,
        &tag,
        &[
            "full",
            "--no-notify",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "my shot.png",
        ],
    );
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    let path = out.join("my shot.png");
    assert_eq!(stdout, format!("{}\n", path.display()));
    assert_eq!(tagged(&tag).len(), 1, "the clipboard-serve child serves");
    let file = std::fs::read(&path).expect("the saved file");
    assert_same_image("the saved file", &decode_png(&file), &expected);

    // The rest of the path must need no escaping, so that the expected URI is the plain concatenation.
    let text = path.to_str().expect("a UTF-8 path");
    let escaped = text.replace(' ', "%20");
    assert!(
        escaped
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.~/%".contains(&b)),
        "the test's directory needs escaping: {escaped}"
    );

    let client = ClipboardClient::connect();
    let offer = client.offer();
    assert_eq!(
        offer.mime_types(),
        vec![
            "x-special/gnome-copied-files".to_owned(),
            "text/uri-list".to_owned(),
            "text/plain".to_owned(),
            "image/png".to_owned(),
        ]
    );
    let receive_text =
        |mime: &str| String::from_utf8(client.receive(&offer, mime)).expect("UTF-8 text");
    assert_eq!(
        receive_text("x-special/gnome-copied-files"),
        format!("copy\nfile://{escaped}")
    );
    assert_eq!(
        receive_text("text/uri-list"),
        format!("file://{escaped}\r\n")
    );
    assert_eq!(receive_text("text/plain"), text);
    assert_eq!(client.receive(&offer, "image/png"), file);

    client.replace_and_wait_for_exit(&tag);
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn colour_picker_reads_the_pixel() {
    let dir = test_dir("picker");
    let window = Toplevel::start("2a9d8f", "org.example.ScreenshotPicker");
    let (name, mx, my, w, h) = unscaled_monitor();
    let (cx, cy) = (
        window.at.0 + window.size.0 / 2,
        window.at.1 + window.size.1 / 2,
    );
    let expected = grim(&["-g", &format!("{cx},{cy} 1x1")], &dir, "pixel.png");
    let want = format!(
        "#{:02X}{:02X}{:02X}",
        expected.2[0], expected.2[1], expected.2[2]
    );
    let tag = format!("picker-{}", std::process::id());
    let child = start_screenshot(&dir, &tag, &["color", "pick", "--hex", "--raw"]);
    wait_for_layers("hyper-screenshot-picker", &dir);
    let (lx, ly) = ((cx - mx).to_string(), (cy - my).to_string());
    pointer(
        &name,
        (w, h),
        &[
            "move", "10", "10", "wait", "100", "move", &lx, &ly, "wait", "200", "click",
        ],
    );
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    assert_eq!(stdout, format!("{want}\n"));
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn list_matches_hyperctl() {
    let dir = test_dir("list");
    let tag = format!("list-{}", std::process::id());
    let child = start_screenshot(&dir, &tag, &["list"]);
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(code, Some(0));
    let mut lines: Vec<&str> = stdout.lines().collect();
    lines.sort_unstable();
    let mut expected: Vec<String> = monitors()
        .iter()
        .map(|monitor| {
            let (name, x, y, w, h) = monitor_rect(monitor);
            let scale = monitor["scale"].as_f64().unwrap();
            let scale = if scale == scale.trunc() {
                format!("{}", scale as i64)
            } else {
                format!("{scale:.2}")
            };
            let transform = match int(monitor, "transform") {
                0 => "normal".to_owned(),
                1 => "90".to_owned(),
                2 => "180".to_owned(),
                3 => "270".to_owned(),
                4 => "flipped".to_owned(),
                5 => "flipped-90".to_owned(),
                6 => "flipped-180".to_owned(),
                7 => "flipped-270".to_owned(),
                other => other.to_string(),
            };
            format!("{name}: {w}x{h}+{x}+{y} scale={scale} transform={transform}")
        })
        .collect();
    expected.sort_unstable();
    assert_eq!(lines, expected);
}

/// The arguments of one `Notify` call.
type NotifyArgs = (
    String,
    u32,
    String,
    String,
    String,
    Vec<String>,
    HashMap<String, hypertk_dbus::zvariant::OwnedValue>,
    i32,
);

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn the_notification_reaches_a_server_on_the_rigs_bus() {
    use hypertk_dbus::zbus;
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").expect("the rig's bus");
    let connection = zbus::blocking::connection::Builder::address(address.as_str())
        .expect("an address")
        .build()
        .expect("a connection");
    connection
        .request_name("org.freedesktop.Notifications")
        .expect("the notification server's name");
    let calls: Arc<Mutex<Vec<NotifyArgs>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let (connection, calls) = (connection.clone(), calls.clone());
        std::thread::spawn(move || {
            for message in zbus::blocking::MessageIterator::from(&connection) {
                let Ok(message) = message else { return };
                let header = message.header();
                if message.message_type() != zbus::message::Type::MethodCall
                    || header.member().map(|m| m.as_str()) != Some("Notify")
                {
                    continue;
                }
                if let Ok(args) = message.body().deserialize::<NotifyArgs>() {
                    calls.lock().unwrap().push(args);
                }
                if connection.reply(&header, &42u32).is_err() {
                    return;
                }
            }
        });
    }
    let dir = test_dir("notify");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let tag = format!("notify-{}", std::process::id());
    let child = start_screenshot(
        &dir,
        &tag,
        &[
            "full",
            "--no-clipboard",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "n.png",
        ],
    );
    let (code, _) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while calls.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    let (app, _, _, summary, body, actions, hints, timeout) = &calls[0];
    assert_eq!(app, "Screenshot");
    assert_eq!(summary, "Screenshot captured");
    assert_eq!(body, "n.png");
    assert_eq!(actions, &["default", "Open"]);
    assert_eq!(*timeout, 5000);
    let image: (i32, i32, i32, bool, i32, i32, Vec<u8>) = hints["image-data"]
        .try_clone()
        .unwrap()
        .try_into()
        .expect("image-data");
    assert!(image.0 > 0 && image.0 <= 640 && image.1 <= 640);
    assert_eq!(image.2, image.0 * 4);
    assert_eq!(image.6.len(), (image.2 * image.1) as usize);
    // The action listener waits for the notification; closing it ends the listener.
    assert_eq!(tagged(&tag).len(), 1, "the notify-action listener runs");
    std::thread::sleep(Duration::from_millis(300));
    connection
        .emit_signal(
            None::<()>,
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "NotificationClosed",
            &(42u32, 2u32),
        )
        .expect("the signal");
    assert!(
        tagged_processes_end(&tag, Duration::from_secs(5)),
        "the listener did not exit"
    );
}

/// The line hyper-screenshot logs (info) when its scroll phase starts (src/scroll.rs `PHASE_STARTED_LOG`).
const SCROLL_PHASE_LOG: &str = "scroll phase started";

/// Waits until the scroll phase has started (its log line is in `stderr.log`).
fn wait_for_scroll_phase(dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let log = std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default();
        if log.contains(SCROLL_PHASE_LOG) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the scroll phase did not start: {log}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The binds of the scroll phase in `hyperctl -j binds`: Return or Escape with empty modifiers running `exec`, as
/// `(key, arg)`.
fn scroll_binds() -> Vec<(String, String)> {
    hyperctl_json(&["binds", "-j"])
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter(|bind| {
            bind.get("modmask").and_then(Value::as_u64) == Some(0)
                && bind.get("dispatcher").and_then(Value::as_str) == Some("exec")
                && matches!(
                    bind.get("key").and_then(Value::as_str),
                    Some("Return" | "Escape")
                )
        })
        .map(|bind| {
            (
                bind["key"].as_str().unwrap_or_default().to_owned(),
                bind["arg"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The binds a scroll capture with `pid` sets: Return runs `<program> scroll-confirm <pid>`, Escape
/// `<program> scroll-cancel <pid>`, the program being hyper-screenshot's own path (`/proc/self/exe`).
fn expected_scroll_binds(pid: u32) -> Vec<(String, String)> {
    let program = std::fs::canonicalize(env!("CARGO_BIN_EXE_hyper-screenshot"))
        .expect("the program's path")
        .to_str()
        .expect("a UTF-8 path")
        .to_owned();
    vec![
        (
            "Return".to_owned(),
            format!("{program} scroll-confirm {pid}"),
        ),
        (
            "Escape".to_owned(),
            format!("{program} scroll-cancel {pid}"),
        ),
    ]
}

/// Waits until `hyperctl -j binds` shows exactly the scroll binds of the capture `pid` (set through `keyword` when
/// the phase starts).
fn wait_for_scroll_binds(pid: u32, dir: &Path) {
    let expected = expected_scroll_binds(pid);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let binds = scroll_binds();
        if binds == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the scroll binds {expected:?} are not in hyperctl -j binds: {binds:?}; {}",
            std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Asserts that `hyperctl -j binds` has no scroll bind left (the phase reset them when it ended).
fn assert_no_scroll_binds(what: &str) {
    let binds = scroll_binds();
    assert!(binds.is_empty(), "{what}: scroll binds left: {binds:?}");
}

/// Sends `signal` (`-USR1`, `-TERM`, ...) to the started hyper-screenshot by pid.
fn signal_screenshot(child: &Spawned, signal: &str) {
    let pid = child.child.id().to_string();
    let status = Command::new("kill")
        .args([signal, &pid])
        .status()
        .expect("kill runs");
    assert!(status.success(), "kill {signal} {pid}");
}

// The scroll phase binds Return and Escape globally through `keyword` while it captures (they show in
// `hyperctl -j binds` with empty modifiers) and resets them when it ends; SIGUSR1 (finish) and SIGUSR2 (cancel), the
// signals those binds send, end it.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn scroll_captures_the_hole_and_ends_on_its_signals() {
    let dir = test_dir("scroll");
    let _window = Toplevel::start("e9c46a", "org.example.ScreenshotScroll");
    let (name, x, y, w, h) = unscaled_monitor();
    let expected = grim(
        &["-g", &format!("{},{} 200x100", x + 100, y + 100)],
        &dir,
        "grim.png",
    );
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let tag = format!("scroll-{}", std::process::id());
    let child = start_screenshot(
        &dir,
        &tag,
        &[
            "scroll",
            "--no-notify",
            "--no-clipboard",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "s.png",
        ],
    );
    wait_for_layers("hyper-screenshot", &dir);
    // The selection, then Return enters the scroll phase (the overlay still has the keyboard).
    drag_region_and_confirm(&name, (w, h));
    wait_for_scroll_phase(&dir);
    wait_for_scroll_binds(child.child.id(), &dir);
    // A few still frames; then SIGUSR1 finishes.
    std::thread::sleep(Duration::from_millis(800));
    signal_screenshot(&child, "-USR1");
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "{}",
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    assert_no_scroll_binds("finished");
    let path = out.join("s.png");
    assert_eq!(stdout.trim(), path.to_str().unwrap());
    // Still content: one frame of the hole, the frozen region's pixels.
    let got = decode_png(&std::fs::read(&path).expect("the stitched image"));
    assert_same_image("scroll", &got, &expected);

    // SIGUSR2 cancels: nothing written, exit 0.
    let child = start_screenshot(
        &dir,
        &tag,
        &[
            "scroll",
            "--no-notify",
            "--no-clipboard",
            "-d",
            out.to_str().unwrap(),
            "--filename",
            "c.png",
        ],
    );
    wait_for_layers("hyper-screenshot", &dir);
    drag_region_and_confirm(&name, (w, h));
    wait_for_scroll_phase(&dir);
    wait_for_scroll_binds(child.child.id(), &dir);
    signal_screenshot(&child, "-USR2");
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(code, Some(0));
    assert!(stdout.is_empty());
    assert!(!out.join("c.png").exists());
    assert_no_scroll_binds("cancelled");
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}

/// Starts a scroll capture writing `<out>/<file>` and waits until its phase runs with its global binds set. The
/// selection is confirmed with Return, or with `no_confirm` by the drag's release alone (`--no-confirm`).
fn start_scroll_phase(
    dir: &Path,
    tag: &str,
    out: &Path,
    file: &str,
    monitor: (&str, i32, i32),
    no_confirm: bool,
) -> Spawned {
    let mut args = vec![
        "scroll",
        "--no-notify",
        "--no-clipboard",
        "-d",
        out.to_str().unwrap(),
        "--filename",
        file,
    ];
    if no_confirm {
        args.push("--no-confirm");
    }
    let child = start_screenshot(dir, tag, &args);
    wait_for_layers("hyper-screenshot", dir);
    if no_confirm {
        drag_region(monitor.0, (monitor.1, monitor.2));
    } else {
        drag_region_and_confirm(monitor.0, (monitor.1, monitor.2));
    }
    wait_for_scroll_phase(dir);
    wait_for_scroll_binds(child.child.id(), dir);
    child
}

// The global binds work: with the application under the hole focused (not a capture window), Return finishes the
// phase and Escape cancels it, through HyperWM running `hyper-screenshot scroll-confirm|scroll-cancel PID`.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn return_and_escape_end_the_scroll_phase_through_the_global_binds() {
    let dir = test_dir("scroll-keys");
    let _window = Toplevel::start("e76f51", "org.example.ScreenshotScrollKeys");
    let (name, _, _, w, h) = unscaled_monitor();
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let tag = format!("scroll-keys-{}", std::process::id());

    let child = start_scroll_phase(&dir, &tag, &out, "k.png", (&name, w, h), false);
    std::thread::sleep(Duration::from_millis(800));
    let focused = hyperctl_json(&["activewindow", "-j"]);
    keyboard(&["key", "Return"]);
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        code,
        Some(0),
        "Return finishes (focused: {}): {}",
        focused
            .get("class")
            .and_then(Value::as_str)
            .unwrap_or("none"),
        std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
    );
    assert_eq!(stdout.trim(), out.join("k.png").to_str().unwrap());
    assert_no_scroll_binds("finished with Return");

    let child = start_scroll_phase(&dir, &tag, &out, "e.png", (&name, w, h), false);
    keyboard(&["key", "Escape"]);
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!((code, stdout.as_str()), (Some(0), ""), "Escape cancels");
    assert!(!out.join("e.png").exists());
    assert_no_scroll_binds("cancelled with Escape");
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}

// A capture killed outright (SIGKILL: no clean-up can run) leaves its binds behind; the first press of one of them
// runs `scroll-cancel` with a pid that is no hyper-screenshot any more, which signals nothing and drops the stale
// binds; a new capture then binds the keys afresh.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn binds_left_by_a_killed_capture_drop_themselves() {
    let dir = test_dir("scroll-killed");
    let _window = Toplevel::start("264653", "org.example.ScreenshotScrollKilled");
    let (name, _, _, w, h) = unscaled_monitor();
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let tag = format!("scroll-killed-{}", std::process::id());

    let child = start_scroll_phase(&dir, &tag, &out, "x.png", (&name, w, h), false);
    let pid = child.child.id();
    signal_screenshot(&child, "-KILL");
    let (code, _) = child.finish(Duration::from_secs(10));
    assert_eq!(code, None, "killed by a signal");
    assert_eq!(
        scroll_binds(),
        expected_scroll_binds(pid),
        "a killed capture cannot reset its binds"
    );
    keyboard(&["key", "Escape"]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !scroll_binds().is_empty() {
        assert!(
            Instant::now() < deadline,
            "the stale binds stayed after Escape: {:?}",
            scroll_binds()
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // A capture after a killed one that left binds behind: its batch resets them before binding, so exactly its own
    // two binds are listed, and they go when it is cancelled.
    let child = start_scroll_phase(&dir, &tag, &out, "y.png", (&name, w, h), false);
    let pid = child.child.id();
    signal_screenshot(&child, "-KILL");
    let _ = child.finish(Duration::from_secs(10));
    assert_eq!(scroll_binds(), expected_scroll_binds(pid));
    // Confirmed by the release, not by Return: a Return press now would run the stale bind (which drops itself)
    // instead of reaching the overlay.
    let child = start_scroll_phase(&dir, &tag, &out, "z.png", (&name, w, h), true);
    assert_ne!(child.child.id(), pid);
    signal_screenshot(&child, "-USR2");
    let (code, _) = child.finish(Duration::from_secs(30));
    assert_eq!(code, Some(0));
    assert_no_scroll_binds("cancelled after a killed capture");
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn the_overlay_shows_the_dimmed_frame() {
    let dir = test_dir("overlay");
    let _window = Toplevel::start("f4a261", "org.example.ScreenshotOverlay");
    // HyperWM's software cursor shows in the rig's captures (also without the cursor asked for): the pointer goes
    // to the unscaled output's top-left corner (the rig's outputs lie side by side from there) and a 64 px box
    // there is not compared.
    let (pointer_output, _, _, pw, ph) = unscaled_monitor();
    pointer(
        &pointer_output,
        (pw, ph),
        &["move", "0", "0", "wait", "200"],
    );
    let names: Vec<String> = monitors().iter().map(|m| monitor_rect(m).0).collect();
    let before: Vec<_> = names
        .iter()
        .map(|name| grim(&["-o", name], &dir, &format!("before-{name}.png")))
        .collect();
    let tag = format!("overlay-{}", std::process::id());
    let child = start_screenshot(&dir, &tag, &["region", "--hud", "off", "--reset"]);
    wait_for_layers("hyper-screenshot", &dir);
    for (name, before) in names.iter().zip(&before) {
        let shown = grim(&["-o", name], &dir, &format!("shown-{name}.png"));
        assert_eq!((shown.0, shown.1), (before.0, before.1), "{name}: size");
        // region_render.go's dimLUT: every channel v · 3 / 5, shown 1:1 in device pixels.
        let width = shown.0 as usize;
        let near_pointer = |i: usize| {
            let (x, y) = ((i % width) as i32, (i / width) as i32);
            *name == pointer_output && x < 64 && y < 64
        };
        let differing = shown
            .2
            .as_chunks::<4>()
            .0
            .iter()
            .zip(before.2.as_chunks::<4>().0)
            .enumerate()
            .filter(|(i, (s, b))| {
                !near_pointer(*i)
                    && (0..3).any(|c| s[c].abs_diff((u32::from(b[c]) * 3 / 5) as u8) > 1)
            })
            .count();
        assert_eq!(differing, 0, "{name}: pixels that are not the dimmed frame");
    }
    keyboard(&["key", "Escape"]);
    let (code, stdout) = child.finish(Duration::from_secs(30));
    assert_eq!(
        (code, stdout.as_str()),
        (Some(0), ""),
        "Escape cancels quietly"
    );
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-screenshot -- --ignored --test-threads=1"]
fn a_terminated_scroll_phase_ends_as_an_error() {
    // SIGTERM, SIGINT and SIGHUP (a closing terminal or session) during the scroll phase end the run through its
    // clean-up: an error, exit 1, nothing written, the global binds reset. The signals end the phase as
    // Outcome::Error, the same exit the loop's other errors take (repeated screencopy failures, an output that
    // changes size) and so the same bind reset; this test stands in for those, no error is injected into the
    // production code.
    let dir = test_dir("scroll-sigterm");
    let _window = Toplevel::start("2a9d8f", "org.example.ScreenshotScrollTerm");
    let (name, _, _, w, h) = unscaled_monitor();
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let tag = format!("scroll-term-{}", std::process::id());
    for signal in ["-TERM", "-INT", "-HUP"] {
        let child = start_screenshot(
            &dir,
            &tag,
            &[
                "scroll",
                "--no-notify",
                "--no-clipboard",
                "-d",
                out.to_str().unwrap(),
                "--filename",
                "t.png",
            ],
        );
        wait_for_layers("hyper-screenshot", &dir);
        drag_region_and_confirm(&name, (w, h));
        wait_for_scroll_phase(&dir);
        wait_for_scroll_binds(child.child.id(), &dir);
        signal_screenshot(&child, signal);
        let (code, stdout) = child.finish(Duration::from_secs(30));
        assert_eq!(
            code,
            Some(1),
            "{signal}: an interrupted capture is an error: {}",
            std::fs::read_to_string(dir.join("stderr.log")).unwrap_or_default()
        );
        assert_no_scroll_binds(&format!("{signal}: ended as an error"));
        assert!(stdout.is_empty(), "{signal}: nothing on stdout: {stdout:?}");
        assert!(!out.join("t.png").exists(), "{signal}: nothing written");
    }
    assert!(tagged_processes_end(&tag, Duration::from_secs(5)));
}
