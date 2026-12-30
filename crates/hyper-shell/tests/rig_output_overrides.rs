// hyper-shell, no QML counterpart: what the embedded shell reads from and hands to HyperWM through the embed contract
// 1.6 (docs/SHELL-P7.md section 6): the per-output overrides of a phone-sized screen (`Host::set_output_overrides`,
// src/frame/small_screen_layout.rs), the windows' decoration options (`Host::option` with `Event::ConfigReloaded`,
// src/core/window_decoration.rs) and the workspace rules (`Host::workspace_rules`, src/core/workspace_rules.rs).
//
// The shell starts in a rig of its own (tests/common) on a phone-sized output (1080x2400 at scale 3, 360x800 logical,
// 6.5 inches by the display override) and a 1920x1080 output at scale 1.5. Two `hypertk-toplevel` windows on the phone
// both take the output's whole working area (the monocle layout without gaps), while two windows on the large output
// tile side by side with HyperWM's configured gaps. A write of `decoration:rounding` and `general:gaps_out` to
// HyperWM's hyperwm.lua reaches the shell's decoration within 5 s (its `debug decoration` reading and its log line),
// and the phone keeps its overrides across that reload while the large output takes the new outer gaps. The shell's
// `debug workspaceRules` matches the ranges of `hyperctl -j workspacerules`, at the start and within 5 s after
// workspace rules for both outputs are written to HyperWM's hyperwm.lua. None of the lines the shell logged while the contract had
// none of these calls appears.
//
// Run: cargo test --offline -p hyper-shell --test rig_output_overrides -- --ignored --test-threads=1, with
// HYPERTK_RIG_HYPERCTL set (hypertk-toplevel built in HyperTK or named by HYPERTK_TOPLEVEL).

mod common;

use std::collections::BTreeMap;
use std::process::{Child, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::window_decoration as decoration;
use hypertk_xtask::rig::RigOutput;
use serde_json::Value;

/// The phone-sized output's diagonal (the display override; 7 inches and less is phone-sized).
const PHONE_DIAGONAL: f64 = 6.5;
/// The values written to HyperWM's configuration while the shell runs.
const NEW_ROUNDING: i64 = 12;
const NEW_GAPS_OUT: i64 = 7;
/// What the shell logged before the embed contract had `Host::option`, `Host::workspace_rules` and
/// `Host::set_output_overrides` (contract 1.6); none may appear any more.
const OLD_LINES: [&str; 5] = [
    "phone layout is not applied",
    "stay unknown (-1)",
    "every output's workspace range is unknown",
    "needs Host::option",
    "needs Host::workspace_rules",
];
/// The shell's line when it set the phone layout's overrides (src/frame/small_screen_layout.rs).
const APPLIED_LINE: &str = "phone layout applied: monocle, no gaps";

/// Polls `condition` every 100 ms until it holds or `timeout` passes.
fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        sleep(Duration::from_millis(100));
    }
}

/// A fixture window (`hypertk-toplevel`) of app id `class`, killed by its PID on drop.
struct Window {
    child: Child,
    class: String,
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Window {
    /// Opens the window in the shell's rig, waits until HyperWM lists it and moves it to `output`.
    fn open(shell: &common::RunningShell, class: &str, color: &str, output: &str) -> Window {
        let child = shell
            .rig
            .command(common::hypertk_program(
                "hypertk-toplevel",
                "HYPERTK_TOPLEVEL",
            ))
            .args(["--app-id", class, "--title", class, "--color", color])
            .args(["--size", "640x400", "--seconds", "120", "--shm"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("hypertk-toplevel starts");
        let window = Window {
            child,
            class: class.to_owned(),
        };
        assert!(
            wait_for(Duration::from_secs(20), || window.client().is_some()),
            "{class} mapped\n{}",
            shell.log_text()
        );
        let address = window
            .client()
            .and_then(|client| client["address"].as_str().map(str::to_owned))
            .expect("the window's address");
        common::dispatch("movewindow", &format!("mon:{output},address:{address}"));
        let monitor = monitor_id(output);
        assert!(
            wait_for(Duration::from_secs(10), || window
                .client()
                .is_some_and(|client| client["monitor"].as_i64() == monitor)),
            "{class} on {output}: {:?}",
            window.client()
        );
        window
    }

    /// The window as `hyperctl -j clients` lists it.
    fn client(&self) -> Option<Value> {
        common::hyperctl_json(&["-j", "clients"])
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .find(|client| client["class"].as_str() == Some(self.class.as_str()))
    }

    /// The window's box: `at` and `size`, logical px in the global layout.
    fn rect(&self) -> [f64; 4] {
        let client = self.client().expect("the window is listed");
        let pair = |key: &str| {
            let values = client[key].as_array().cloned().unwrap_or_default();
            let at = |i: usize| values.get(i).and_then(Value::as_f64).unwrap_or(f64::NAN);
            (at(0), at(1))
        };
        let ((x, y), (width, height)) = (pair("at"), pair("size"));
        [x, y, width, height]
    }
}

/// The id of the monitor named `output`.
fn monitor_id(output: &str) -> Option<i64> {
    common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"].as_str() == Some(output))
        .and_then(|monitor| monitor["id"].as_i64())
}

/// An output's working area (its logical box less HyperWM's reserved area), logical px in the global layout.
fn working_area(output: &str) -> [f64; 4] {
    let monitor = common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"].as_str() == Some(output))
        .unwrap_or_else(|| panic!("no monitor {output}"));
    let number = |key: &str| monitor[key].as_f64().unwrap_or(0.0);
    let scale = number("scale");
    let [left, top, right, bottom] = common::reserved(output).map(f64::from);
    [
        number("x") + left,
        number("y") + top,
        (number("width") / scale).round() - left - right,
        (number("height") / scale).round() - top - bottom,
    ]
}

/// An integer option of HyperWM (`hyperctl -j getoption NAME`).
fn option_int(name: &str) -> f64 {
    decoration::integer(&common::hyperctl(&["-j", "getoption", name]))
}

/// A gaps option of HyperWM as the shell takes it (the smallest side; `general:gaps_in` is uniform by default).
fn option_gaps(name: &str) -> f64 {
    decoration::gaps_out(&common::hyperctl(&["-j", "getoption", name]))
}

/// The shell's `debug decoration` reading.
fn shell_decoration() -> Value {
    let (code, text) = common::ipc(&["debug", "decoration"]);
    if code != 0 {
        return Value::Null;
    }
    serde_json::from_str(text.trim()).unwrap_or(Value::Null)
}

/// The box a monocle window takes in `area` without gaps: the whole area less HyperWM's border around the window.
fn monocle_box(area: [f64; 4], border: f64) -> [f64; 4] {
    [
        area[0] + border,
        area[1] + border,
        area[2] - 2.0 * border,
        area[3] - 2.0 * border,
    ]
}

/// The boxes of two windows tiled side by side in `area`: `gaps_out` at the area's edges, `gaps_in` on each window's
/// inner side, HyperWM's border around each window (the halves of the area as HyperWM's dwindle layout splits it,
/// up to a pixel of rounding).
fn side_by_side(area: [f64; 4], border: f64, gaps_in: f64, gaps_out: f64) -> ([f64; 4], [f64; 4]) {
    let half = area[2] / 2.0;
    let y = area[1] + gaps_out + border;
    let height = area[3] - 2.0 * gaps_out - 2.0 * border;
    let left = [
        area[0] + gaps_out + border,
        y,
        half - gaps_out - gaps_in - 2.0 * border,
        height,
    ];
    let right = [
        area[0] + half + gaps_in + border,
        y,
        half - gaps_out - gaps_in - 2.0 * border,
        height,
    ];
    (left, right)
}

/// Whether two boxes agree up to a pixel on every edge.
fn close(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1.0)
}

/// The workspace ranges of HyperWM's rules (`hyperctl -j workspacerules`) as the logic's parser gives them, by
/// monitor.
fn hyperwm_ranges() -> BTreeMap<String, (i64, i64)> {
    hyper_shell_logic::core::workspace_rules::ranges(&common::hyperctl(&["-j", "workspacerules"]))
        .0
        .iter()
        .map(|(monitor, range)| (monitor.clone(), (range.first, range.last)))
        .collect()
}

/// The shell's `debug workspaceRules` reading, by monitor; `None` when the call fails or answers no object.
fn shell_ranges() -> Option<BTreeMap<String, (i64, i64)>> {
    let (code, text) = common::ipc(&["debug", "workspaceRules"]);
    let value: Value = serde_json::from_str(text.trim())
        .ok()
        .filter(|_| code == 0)?;
    value.as_object().map(|object| {
        object
            .iter()
            .map(|(monitor, range)| {
                let number = |key: &str| range[key].as_i64().unwrap_or(0);
                (monitor.clone(), (number("first"), number("last")))
            })
            .collect()
    })
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_phone_sized_output_gets_the_overrides_and_the_shell_follows_hyperwms_configuration() {
    let phone = hypertk_xtask::rig::output_name(0);
    let large = hypertk_xtask::rig::output_name(1);
    let displays = format!(r#"{{"{phone}": {{"diagonal": {PHONE_DIAGONAL}}}}}"#);
    let shell = common::start_shell_with(common::ShellStart {
        env: vec![("HYPER_SHELL_DISPLAYS".to_owned(), displays)],
        outputs: vec![
            RigOutput {
                width: 1080,
                height: 2400,
                scale: 3.0,
            },
            RigOutput {
                width: 1920,
                height: 1080,
                scale: 1.5,
            },
        ],
        timeout: Duration::from_secs(60),
        ..common::ShellStart::default()
    });
    assert!(
        wait_for(Duration::from_secs(10), || shell
            .log_text()
            .contains(&format!("{phone}: {APPLIED_LINE}"))),
        "the shell sets the phone layout's overrides on {phone}\n{}",
        shell.log_text()
    );
    assert!(
        !shell
            .log_text()
            .contains(&format!("{large}: {APPLIED_LINE}")),
        "no overrides on {large}\n{}",
        shell.log_text()
    );

    let border = option_int("general:border_size");
    let gaps_in = option_gaps("general:gaps_in");
    let gaps_out = option_gaps("general:gaps_out");
    assert!(
        border >= 0.0 && gaps_in >= 0.0 && gaps_out >= 0.0,
        "HyperWM's options read: border {border}, gaps_in {gaps_in}, gaps_out {gaps_out}"
    );
    // The decoration the shell read at the start is HyperWM's.
    let rounding = option_int("decoration:rounding");
    assert!(
        wait_for(Duration::from_secs(5), || shell_decoration()
            == serde_json::json!({"rounding": rounding, "borderSize": border, "gapsOut": gaps_out})),
        "the shell's decoration at the start: {} (HyperWM: rounding {rounding}, border {border}, gaps_out {gaps_out})",
        shell_decoration()
    );

    // Two windows on each output.
    let phone_windows = [
        Window::open(&shell, "org.example.PhoneOne", "3060c0", &phone),
        Window::open(&shell, "org.example.PhoneTwo", "c06030", &phone),
    ];
    let large_windows = [
        Window::open(&shell, "org.example.LargeOne", "30c060", &large),
        Window::open(&shell, "org.example.LargeTwo", "c0c030", &large),
    ];

    let check = |when: &str, gaps_out: f64| {
        // The phone: both windows take the whole working area (monocle, no gaps), up to the border around them.
        let expected = monocle_box(working_area(&phone), border);
        assert!(
            wait_for(Duration::from_secs(10), || phone_windows
                .iter()
                .all(|window| close(window.rect(), expected))),
            "{when}: both windows on {phone} take {expected:?} (working area {:?}, border {border}): {:?}\n{}",
            working_area(&phone),
            phone_windows.iter().map(Window::rect).collect::<Vec<_>>(),
            shell.log_text()
        );
        // The large output: side by side with the configured gaps.
        let (left, right) = side_by_side(working_area(&large), border, gaps_in, gaps_out);
        let tiled = || {
            let mut rects: Vec<[f64; 4]> = large_windows.iter().map(Window::rect).collect();
            rects.sort_by(|a, b| a[0].total_cmp(&b[0]));
            close(rects[0], left) && close(rects[1], right)
        };
        assert!(
            wait_for(Duration::from_secs(10), tiled),
            "{when}: the windows on {large} tile side by side as {left:?} and {right:?} (working area {:?}, border \
             {border}, gaps_in {gaps_in}, gaps_out {gaps_out}): {:?}",
            working_area(&large),
            large_windows.iter().map(Window::rect).collect::<Vec<_>>()
        );
    };
    check("at the start", gaps_out);

    // HyperWM's configuration changes: the shell reads the options again on the reload.
    common::set_hyperwm_option("decoration.rounding", &NEW_ROUNDING.to_string());
    common::set_hyperwm_option(
        "general.gaps_out",
        &format!("{{ {NEW_GAPS_OUT}, {NEW_GAPS_OUT}, {NEW_GAPS_OUT}, {NEW_GAPS_OUT} }}"),
    );
    assert_eq!(option_int("decoration:rounding"), NEW_ROUNDING as f64);
    assert_eq!(option_gaps("general:gaps_out"), NEW_GAPS_OUT as f64);
    let expected = serde_json::json!({
        "rounding": NEW_ROUNDING as f64,
        "borderSize": border,
        "gapsOut": NEW_GAPS_OUT as f64,
    });
    assert!(
        wait_for(Duration::from_secs(5), || shell_decoration() == expected),
        "the shell's decoration follows HyperWM's within 5 s: {} (expected {expected})\n{}",
        shell_decoration(),
        shell.log_text()
    );
    let read_line = format!(
        "window decoration: rounding {NEW_ROUNDING} border {border} gaps_out {NEW_GAPS_OUT}"
    );
    assert!(
        shell.log_text().contains(&read_line),
        "the shell logs the read (\"{read_line}\")\n{}",
        shell.log_text()
    );
    // The overrides stay across the reload; the large output takes the new outer gaps.
    check("after the configuration changed", NEW_GAPS_OUT as f64);

    // The workspace ranges the shell read are those of HyperWM's rules. The rig's hyperwm.lua sets no workspace rule,
    // so the rules may well be empty here and this first comparison may be `{}` against `{}`; the rules written below make
    // the comparison carry data.
    assert_eq!(
        shell_ranges(),
        Some(hyperwm_ranges()),
        "the shell's workspace ranges at the start are HyperWM's (rules {})",
        common::hyperctl(&["-j", "workspacerules"])
    );
    // Rules that put workspaces 1 and 3 on the phone and 11 and 14 on the large output: the write reloads HyperWM's
    // configuration, the shell reads the rules again and its ranges follow within 5 s.
    common::append_hyperwm_lua(
        &[("1", &phone), ("3", &phone), ("11", &large), ("14", &large)]
            .iter()
            .map(|(workspace, monitor)| {
                format!(
                    "hyperwm.add(\"workspace_rules\", {{ workspace = \"{workspace}\", monitor = {} }})\n",
                    common::lua_string(monitor)
                )
            })
            .collect::<String>(),
    );
    let expected = hyperwm_ranges();
    assert_eq!(
        (expected.get(&phone), expected.get(&large)),
        (Some(&(1, 3)), Some(&(11, 14))),
        "HyperWM lists the written rules: {}",
        common::hyperctl(&["-j", "workspacerules"])
    );
    assert!(
        wait_for(Duration::from_secs(5), || shell_ranges().as_ref()
            == Some(&expected)),
        "the shell's workspace ranges follow HyperWM's rules within 5 s: {:?} (expected {expected:?}, rules {})",
        shell_ranges(),
        common::hyperctl(&["-j", "workspacerules"])
    );

    let log = shell.log_text();
    for line in OLD_LINES {
        assert!(!log.contains(line), "the shell logs \"{line}\"\n{log}");
    }
    drop(phone_windows);
    drop(large_windows);
}
