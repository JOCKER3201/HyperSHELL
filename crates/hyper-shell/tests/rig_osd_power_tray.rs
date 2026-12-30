// hyper-shell, no QML counterpart: rig tests of the OSD, the power menu and the panel's tray (docs/SHELL.md section
// 34): a volume change on the test's own private PipeWire and a brightness change of a fixture backlight tree each map
// `hyper-shell:osd` on the focused output where `osdModel.placement` puts it, gone after 3 s; `ipc shell power` maps
// `hyper-shell:power-menu` over the focused output with the keyboard (Escape closes it), a click on Lock with the dry
// run closes it and logs, Power off tapped twice reaches the fake logind; a fake StatusNotifierItem on the rig's bus
// shows its icon in the panel.
//
// Expected geometry comes from hyper-shell-logic (`density`, `profile`, `osd_model`, `power_menu_model`: the verified
// port of the QML's JS) with the outputs as `hyperctl monitors -j` reports them and their reserved areas; volumes from
// `pw-dump` of the same daemon and hypertk-pipewire's cubic rule; never from the code under test.
//
// Owner: p2-osd-power-tray-dialogs.

mod common;
mod dialogs_support;

use std::time::{Duration, Instant};

use dialogs_support::pipewire::Daemon;
use dialogs_support::{
    INPUT, Monitor, click, fake_services, focused_monitor, keyboard, layers_of, wait_for,
};
use hyper_shell_logic::core::density::{self, Input};
use hyper_shell_logic::core::profile::{self, Inputs};
use hyper_shell_logic::geometry::{Rect, Size};
use hyper_shell_logic::osd::osd_model;
use hyper_shell_logic::power_menu::power_menu_model;

/// The same inputs for hyper-shell-logic.
const DESK: Inputs = Inputs {
    touch: false,
    pointer: true,
    keyboard: true,
    tablet_mode: false,
};

/// A monitor's dp and work area as ScreenProfile.qml computes them (the work area: what HyperWM reserves for the
/// frame and the dock, ±1 px for its rounding).
struct Place {
    px_per_dp: f64,
    scale: f64,
    smallest_dp: f64,
    width_dp: f64,
    height_dp: f64,
    width: f64,
    work: Rect,
}

impl Place {
    fn of(monitor: &Monitor) -> Place {
        let (width, height) = monitor.logical();
        let metrics = density::measure(&Input {
            mode_width: Some(monitor.width),
            mode_height: Some(monitor.height),
            mm_width: Some(monitor.physical_width),
            mm_height: Some(monitor.physical_height),
            logical_width: width,
            logical_height: height,
            scale: Some(monitor.scale),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        });
        let _ = profile::profile(&metrics, &DESK);
        let [left, top, right, bottom] = common::reserved(&monitor.name).map(f64::from);
        Place {
            px_per_dp: metrics.px_per_dp,
            scale: metrics.scale,
            smallest_dp: metrics.smallest_dp,
            width_dp: metrics.width_dp,
            height_dp: metrics.height_dp,
            width,
            work: Rect::new(left, top, width - left - right, height - top - bottom),
        }
    }

    fn dp(&self, value: f64) -> f64 {
        profile::snap(value * self.px_per_dp, self.scale)
    }
}

fn osd_layers(output: &str) -> Vec<common::LayerInfo> {
    layers_of("hyper-shell:osd")
        .into_iter()
        .filter(|layer| layer.output == output)
        .collect()
}

/// The OSD's layer appears on the focused output where `osdModel.placement` puts the pill, and goes 3 s (+ the
/// 140 ms fade) later.
fn assert_osd_shows_and_goes(monitor: &Monitor) {
    assert!(
        wait_for(Duration::from_secs(5), || osd_layers(&monitor.name).len()
            == 1),
        "hyper-shell:osd on {}: {:?}",
        monitor.name,
        layers_of("hyper-shell:osd")
    );
    let shown_at = Instant::now();
    let place = Place::of(monitor);
    let size = osd_model::pill_size(
        place.dp(60.0),
        place.dp(254.0),
        place.dp(96.0),
        3.0 * place.dp(4.0) + place.dp(48.0),
        place.work.height - 2.0 * place.dp(12.0),
    );
    let expected = osd_model::placement(
        &place.work,
        place.width,
        &Size::new(size.width, size.height),
        place.dp(12.0),
        false,
    );
    let layer = &osd_layers(&monitor.name)[0];
    assert_eq!(layer.level, 3, "the overlay layer");
    let x = place.width - expected.inset - size.width;
    let near = |actual: i32, expected: f64, what: &str| {
        assert!(
            (f64::from(actual) - expected).abs() <= 1.5,
            "{what}: {actual} against {expected} ({layer:?})"
        );
    };
    let (monitor_x, monitor_y) = monitor_origin(&monitor.name);
    near(layer.x - monitor_x, x, "x");
    near(layer.y - monitor_y, expected.top, "y");
    near(layer.w, size.width, "width");
    near(layer.h, expected.height, "height");
    assert!(
        wait_for(Duration::from_secs(6), || osd_layers(&monitor.name)
            .is_empty()),
        "the OSD went"
    );
    let shown_for = shown_at.elapsed();
    assert!(
        shown_for >= Duration::from_millis(2700) && shown_for <= Duration::from_millis(4500),
        "shown for {shown_for:?}"
    );
}

/// The monitor's position in the layout (hyperctl's `x`, `y`).
fn monitor_origin(name: &str) -> (i32, i32) {
    common::monitors()
        .into_iter()
        .find(|monitor| monitor["name"].as_str() == Some(name))
        .map(|monitor| {
            (
                monitor["x"].as_i64().unwrap_or(0) as i32,
                monitor["y"].as_i64().unwrap_or(0) as i32,
            )
        })
        .unwrap_or((0, 0))
}

/// The mean cubic volume of a node's `channelVolumes` in `pw-dump` (hypertk-pipewire's rule).
fn cubic_volume(daemon: &Daemon, node: &str) -> f64 {
    let props = daemon.props(node).expect("the node's Props");
    let volumes: Vec<f64> = props["channelVolumes"]
        .as_array()
        .expect("channelVolumes")
        .iter()
        .filter_map(serde_json::Value::as_f64)
        .collect();
    volumes.iter().map(|v| v.cbrt()).sum::<f64>() / volumes.len() as f64
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_volume_change_shows_the_osd() {
    let dir = common::test_dir("osd-pipewire");
    let Some(daemon) = Daemon::start(&dir.join("config")) else {
        return;
    };
    daemon.set_metadata("default.audio.sink", r#"{"name":"test-sink"}"#);
    let socket = daemon.socket();
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", "Osd"),
            ("PIPEWIRE_REMOTE", socket.to_str().expect("a UTF-8 path")),
        ],
        Duration::from_secs(30),
    );
    // No pill at start-up (the first reading only starts the comparison).
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        layers_of("hyper-shell:osd").is_empty(),
        "no OSD at start-up"
    );
    let monitor = focused_monitor();
    // Another client sets the sink's volume: 0.125 linear is 0.5 on the cubic scale.
    let id = daemon.node_id("test-sink").expect("test-sink").to_string();
    let output = daemon.tool(
        "pw-cli",
        &[
            "set-param",
            &id,
            "Props",
            "{ channelVolumes: [ 0.125, 0.125 ] }",
        ],
    );
    assert!(
        output.status.success(),
        "pw-cli: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_osd_shows_and_goes(&monitor);
    // The key: 5 % up from 0.5.
    assert_eq!(common::ipc(&["osd", "volumeUp"]).0, 0);
    assert!(
        wait_for(Duration::from_secs(5), || (cubic_volume(
            &daemon,
            "test-sink"
        ) - 0.55)
            .abs()
            < 0.002),
        "the volume after volumeUp: {}",
        cubic_volume(&daemon, "test-sink")
    );
    assert_osd_shows_and_goes(&monitor);
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_brightness_change_shows_the_osd() {
    let dir = common::test_dir("osd-backlight");
    let device = dir.join("backlight").join("rig_backlight");
    std::fs::create_dir_all(&device).expect("the fixture tree");
    let write =
        |name: &str, value: &str| std::fs::write(device.join(name), value).expect("a fixture file");
    write("max_brightness", "100\n");
    write("brightness", "40\n");
    write("actual_brightness", "40\n");
    write("type", "firmware\n");
    let backlight_dir = dir.join("backlight");
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", "Osd"),
            (
                "HYPER_SHELL_BACKLIGHT_DIR",
                backlight_dir.to_str().expect("a UTF-8 path"),
            ),
        ],
        Duration::from_secs(30),
    );
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        layers_of("hyper-shell:osd").is_empty(),
        "no OSD at start-up"
    );
    let monitor = focused_monitor();
    // The keys of a laptop (or another program) change it.
    write("actual_brightness", "70\n");
    assert_osd_shows_and_goes(&monitor);
    // The key down: 5 % from 70 % is 65 %, written to the tree.
    assert_eq!(common::ipc(&["osd", "brightnessDown"]).0, 0);
    assert!(
        wait_for(Duration::from_secs(5), || std::fs::read_to_string(
            device.join("brightness")
        )
        .is_ok_and(|text| text.trim() == "65")),
        "brightness: {:?}\n{}",
        std::fs::read_to_string(device.join("brightness")),
        shell.log_text()
    );
}

/// The centre of an action's circle in the power menu on a monitor (PowerMenuScreen.qml's layout).
fn power_button_centre(monitor: &Monitor, id: &str) -> (f64, f64) {
    let place = Place::of(monitor);
    let actions = power_menu_model::actions();
    let count = actions.len() as i32;
    let grid = power_menu_model::grid(place.width_dp, place.height_dp, place.smallest_dp, count);
    let sizes = power_menu_model::button_size(grid.landscape, place.smallest_dp);
    let circle = place.dp(f64::from(sizes.size));
    let cell_width = circle.max(place.dp(120.0));
    let cell_height = circle + place.dp(8.0) + 2.0 * (place.dp(14.0) * 1.25).ceil();
    let (gap, padding) = (place.dp(24.0), place.dp(24.0));
    let columns = grid.columns.min(count);
    let grid_width = f64::from(columns) * cell_width + f64::from(columns - 1) * gap;
    let grid_height = f64::from(grid.rows) * cell_height + f64::from(grid.rows - 1) * gap;
    let card_x = place.work.x + (place.work.width - (grid_width + 2.0 * padding)) / 2.0;
    let card_y = place.work.y + (place.work.height - (grid_height + 2.0 * padding)) / 2.0;
    let slot = actions
        .iter()
        .position(|action| action.id == id)
        .expect("an action") as i32;
    let row = slot / grid.columns;
    let first = row * grid.columns;
    let in_row = f64::from((first + grid.columns).min(count) - first);
    let row_width = in_row * cell_width + (in_row - 1.0) * gap;
    let x = card_x
        + padding
        + (grid_width - row_width) / 2.0
        + f64::from(slot - first) * (cell_width + gap)
        + cell_width / 2.0;
    let y = card_y + padding + f64::from(row) * (cell_height + gap) + circle / 2.0;
    (x, y)
}

fn menu_layers(output: &str) -> Vec<common::LayerInfo> {
    layers_of("hyper-shell:power-menu")
        .into_iter()
        .filter(|layer| layer.output == output)
        .collect()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_power_menu_opens_runs_and_closes() {
    let logind = fake_services::logind();
    {
        let shell = common::start_shell(
            &[
                ("HYPER_SHELL_INPUT", INPUT),
                ("HYPER_SHELL_MODULES", "PowerMenu"),
                ("HYPER_SHELL_DEV_DRYRUN", "1"),
            ],
            Duration::from_secs(30),
        );
        let monitor = focused_monitor();
        let (width, height) = monitor.logical();
        assert_eq!(common::ipc(&["shell", "power"]).0, 0);
        assert!(
            wait_for(Duration::from_secs(5), || menu_layers(&monitor.name)
                .iter()
                .any(|layer| layer.level == 3
                    && (f64::from(layer.w) - width).abs() <= 1.0
                    && (f64::from(layer.h) - height).abs() <= 1.0)),
            "hyper-shell:power-menu over {}: {:?}",
            monitor.name,
            layers_of("hyper-shell:power-menu")
        );
        // The menu has the keyboard: Escape closes it.
        keyboard(&["wait", "300", "key", "Escape", "wait", "200"]);
        assert!(
            wait_for(Duration::from_secs(5), || menu_layers(&monitor.name)
                .is_empty()),
            "Escape closed the menu"
        );
        // One tap on Power off only arms it (the menu stays, nothing logged).
        assert_eq!(common::ipc(&["shell", "power"]).0, 0);
        assert!(wait_for(Duration::from_secs(5), || !menu_layers(
            &monitor.name
        )
        .is_empty()));
        std::thread::sleep(Duration::from_millis(400));
        click(&monitor, power_button_centre(&monitor, "poweroff"));
        std::thread::sleep(Duration::from_millis(500));
        assert!(
            !menu_layers(&monitor.name).is_empty(),
            "one tap does not close the menu"
        );
        assert!(
            !shell.log_text().contains("would run loginctl poweroff"),
            "one tap does not run"
        );
        keyboard(&["key", "Escape", "wait", "200"]);
        assert!(wait_for(Duration::from_secs(5), || menu_layers(
            &monitor.name
        )
        .is_empty()));
        // A click on Lock: the menu closes, the dry run logs.
        assert_eq!(common::ipc(&["shell", "power"]).0, 0);
        assert!(wait_for(Duration::from_secs(5), || !menu_layers(
            &monitor.name
        )
        .is_empty()));
        std::thread::sleep(Duration::from_millis(400));
        click(&monitor, power_button_centre(&monitor, "lock"));
        assert!(
            wait_for(Duration::from_secs(5), || menu_layers(&monitor.name)
                .is_empty()),
            "the click closed the menu"
        );
        assert!(
            wait_for(Duration::from_secs(5), || shell
                .log_text()
                .contains("power menu: dry run, would request the lock screen")),
            "the dry run's line:\n{}",
            shell.log_text()
        );
        assert!(
            shell
                .log_text()
                .contains("power menu: dry run, commands are only logged")
        );
    }
    // Without the dry run: Power off, tapped twice, reaches logind (interactive).
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", "PowerMenu"),
        ],
        Duration::from_secs(30),
    );
    let monitor = focused_monitor();
    assert_eq!(common::ipc(&["shell", "power"]).0, 0);
    assert!(wait_for(Duration::from_secs(5), || !menu_layers(
        &monitor.name
    )
    .is_empty()));
    std::thread::sleep(Duration::from_millis(400));
    // Both taps from one virtual pointer (its clock starts at 0 in each run).
    let (x, y) = power_button_centre(&monitor, "poweroff");
    let (x, y) = (x.round().to_string(), y.round().to_string());
    dialogs_support::pointer(
        &monitor,
        &[
            "wait", "300", "move", &x, &y, "wait", "300", "click", "wait", "800", "click", "wait",
            "500",
        ],
    );
    assert!(
        logind
            .wait_call("PowerOff interactive=true", Duration::from_secs(5))
            .is_some(),
        "logind's PowerOff: {:?}\n{}",
        logind.calls(),
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_tray_item_shows_in_the_panel() {
    let shell = common::start_shell(
        &[("HYPER_SHELL_INPUT", INPUT), ("HYPER_SHELL_MODULES", "Osd")],
        Duration::from_secs(30),
    );
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    // A solid magenta pixmap (ARGB, network byte order).
    let item = fake_services::tray_item(&name, [255, 255, 0, 255]);
    assert!(
        fake_services::register_tray_item(&item, &name, Duration::from_secs(15)),
        "the shell's watcher took the item:\n{}",
        shell.log_text()
    );
    // Every output's panel shows the tray (the shade is closed): look for the icon in each top band.
    for monitor in dialogs_support::monitors() {
        let top = common::reserved(&monitor.name)[1];
        let found = wait_for(Duration::from_secs(10), || {
            let (width, _, pixels) = common::screenshot(&monitor.name);
            let band = ((f64::from(top) * monitor.scale).ceil() as u32).max(1);
            let mut count = 0;
            for y in 0..band {
                for x in 0..width {
                    let i = ((y * width + x) * 4) as usize;
                    let (r, g, b) = (pixels[i], pixels[i + 1], pixels[i + 2]);
                    if r > 230 && g < 40 && b > 230 {
                        count += 1;
                    }
                }
            }
            count >= 25
        });
        assert!(
            found,
            "the tray item's icon in the panel of {}:\n{}",
            monitor.name,
            shell.log_text()
        );
    }
}
