// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/compositor.go (hyprlandMonitorGeometry, the Hyprland active window and focused monitor)
//   core/internal/screenshot/scroll.go (hyprlandFocusWindowAt, hyprlandFocusArgs, hyprlandBindScrollKeysArgs,
//   hyprlandUnbindScrollKeysArgs)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: hyprctl's JSON comes from hypertk-svc-hyprland's model (`Monitor`, `Client`); the dispatch and eval strings are
// DMS's and are sent with `Hyprland::dispatch`/`Hyprland::eval` instead of `hyprctl dispatch`/`hyprctl eval`.
//
// Owner: app-screenshot.

use hypertk_svc_hyprland::{Client, Monitor};

use crate::config::Region;

/// `hyprlandMonitorGeometry`: the monitor's position and its mode size (swapped for odd transforms) divided by its
/// scale and truncated; `None` when no monitor has the name.
pub fn monitor_geometry(monitors: &[Monitor], name: &str) -> Option<(i32, i32, i32, i32)> {
    let monitor = monitors.iter().find(|monitor| monitor.name == name)?;
    // hyprctl reports width/height before the transform is applied.
    let (mut mode_w, mut mode_h) = (monitor.width, monitor.height);
    if monitor.transform % 2 == 1 {
        std::mem::swap(&mut mode_w, &mut mode_h);
    }
    let logical_w = (f64::from(mode_w) / monitor.scale) as i32;
    let logical_h = (f64::from(mode_h) / monitor.scale) as i32;
    Some((monitor.x, monitor.y, logical_w, logical_h))
}

/// The active window's region (`getHyprlandActiveWindow`: `at`, `size`) with its monitor's name as the output;
/// `None` for no window or a size ≤ 0.
pub fn active_window_region(window: Option<&Client>, monitors: &[Monitor]) -> Option<Region> {
    let window = window?;
    if window.size[0] <= 0 || window.size[1] <= 0 {
        return None;
    }
    let output = monitors
        .iter()
        .find(|monitor| monitor.id == window.monitor)
        .map(|monitor| monitor.name.clone())
        .unwrap_or_default();
    Some(Region {
        x: window.at[0],
        y: window.at[1],
        width: window.size[0],
        height: window.size[1],
        output,
    })
}

/// `hyprlandFocusWindowAt`'s choice: the mapped, not hidden client containing `(x, y)` with the lowest
/// `focusHistoryID`.
pub fn window_at(clients: &[Client], x: i32, y: i32) -> Option<&Client> {
    let mut best: Option<&Client> = None;
    for client in clients {
        if !client.mapped || client.hidden {
            continue;
        }
        if x < client.at[0]
            || x >= client.at[0] + client.size[0]
            || y < client.at[1]
            || y >= client.at[1] + client.size[1]
        {
            continue;
        }
        if best.is_none_or(|best| client.focus_history_id < best.focus_history_id) {
            best = Some(client);
        }
    }
    best
}

/// Go's `%q` of a string without control characters: quoted, `"` and `\` escaped.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// `hyprlandFocusArgs`' dispatch: `hl.dsp.focus({ window = "address:0x…" })` (the address as Hyprland prints it).
pub fn focus_args(address: &str) -> String {
    format!(
        "hl.dsp.focus({{ window = {} }})",
        quote(&format!("address:{address}"))
    )
}

/// `hyprlandBindScrollKeysArgs`' code: `hl.bind("Return", hl.dsp.exec_cmd("kill -USR1 PID")); hl.bind("Escape",
/// hl.dsp.exec_cmd("kill -USR2 PID"))`.
pub fn bind_scroll_keys_code(pid: u32) -> String {
    format!(
        "hl.bind(\"Return\", hl.dsp.exec_cmd(\"kill -USR1 {pid}\")); hl.bind(\"Escape\", hl.dsp.exec_cmd(\"kill -USR2 {pid}\"))"
    )
}

/// `hyprlandUnbindScrollKeysArgs`' code: `hl.unbind("Return"); hl.unbind("Escape")`.
pub fn unbind_scroll_keys_code() -> String {
    "hl.unbind(\"Return\"); hl.unbind(\"Escape\")".to_owned()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A `j/monitors` entry with the fields the screenshot code reads (the rest as Hyprland 0.57 writes them).
    pub(crate) fn monitor(
        id: i64,
        name: &str,
        (x, y, width, height): (i32, i32, i32, i32),
        scale: f64,
        transform: i32,
        focused: bool,
    ) -> Monitor {
        let json = format!(
            r#"{{"id": {id}, "name": "{name}", "description": "", "make": "", "model": "", "serial": "",
            "width": {width}, "height": {height}, "physicalWidth": 0, "physicalHeight": 0, "refreshRate": 60.0,
            "x": {x}, "y": {y}, "activeWorkspace": {{"address": "1", "id": 1, "type": "normal", "name": "1"}},
            "specialWorkspace": {{"address": "", "type": "", "name": ""}}, "reserved": [0, 0, 0, 0],
            "scale": {scale}, "transform": {transform}, "focused": {focused}, "dpmsStatus": true, "vrr": false,
            "solitary": "0", "solitaryBlockedBy": null, "activelyTearing": false, "tearingBlockedBy": null,
            "directScanoutTo": "0", "directScanoutBlockedBy": null, "disabled": false,
            "currentFormat": "XRGB8888", "mirrorOf": "none", "availableModes": [],
            "colorManagementPreset": "srgb", "sdrBrightness": 1, "sdrSaturation": 1, "sdrMinLuminance": 0.2,
            "sdrMaxLuminance": 80, "hardwareCursorsInUse": true,
            "hardwareDetails": {{"backend": "headless", "hdr": false, "chroma": false, "bt2020": false,
            "vrrCapable": false}}}}"#
        );
        serde_json::from_str(&json).expect("a monitor")
    }

    /// A `j/clients` entry.
    pub(crate) fn client(
        address: &str,
        (x, y, width, height): (i32, i32, i32, i32),
        monitor: i64,
        mapped: bool,
        hidden: bool,
        focus_history_id: i32,
    ) -> Client {
        let json = format!(
            r#"{{"address": "{address}", "mapped": {mapped}, "hidden": {hidden}, "visible": true,
            "acceptsInput": true, "at": [{x}, {y}], "size": [{width}, {height}],
            "workspace": {{"address": "1", "id": 1, "type": "normal", "name": "1"}}, "floating": false,
            "monitor": {monitor}, "class": "test", "title": "test", "initialClass": "test", "initialTitle": "test",
            "pid": 1, "xwayland": false, "pinned": false, "pinFullscreened": false, "fullscreen": 0,
            "fullscreenClient": 0, "fullscreenHandler": "none", "allowedOverFullscreen": false, "grouped": [],
            "tags": [], "swallowing": "0x0", "focusHistoryID": {focus_history_id}, "inhibitingIdle": false,
            "xdgTag": "", "xdgDescription": "", "contentType": "none", "tearingHint": false, "stableId": "1"}}"#
        );
        serde_json::from_str(&json).expect("a client")
    }

    // compositor_test.go TestHyprlandMonitorGeometryFollowsRotation.
    #[test]
    fn monitor_geometry_follows_rotation() {
        let monitors = [
            monitor(0, "DP-1", (0, 0, 2560, 1440), 1.25, 0, true),
            monitor(1, "DP-2", (2048, 0, 2560, 1440), 1.25, 1, false),
            monitor(2, "DP-3", (3200, 0, 2560, 1440), 1.0, 7, false),
        ];
        assert_eq!(
            monitor_geometry(&monitors, "DP-1"),
            Some((0, 0, 2048, 1152))
        );
        assert_eq!(
            monitor_geometry(&monitors, "DP-2"),
            Some((2048, 0, 1152, 2048))
        );
        assert_eq!(
            monitor_geometry(&monitors, "DP-3"),
            Some((3200, 0, 1440, 2560))
        );
        assert_eq!(monitor_geometry(&monitors, "HDMI-A-1"), None);
        // Truncated, not rounded: 1920 / 1.5 is exact, 1366 / 1.5 = 910.67 → 910.
        let odd = [monitor(0, "X", (0, 0, 1366, 768), 1.5, 0, true)];
        assert_eq!(monitor_geometry(&odd, "X"), Some((0, 0, 910, 512)));
    }

    #[test]
    fn active_window() {
        let monitors = [
            monitor(0, "DP-1", (0, 0, 1920, 1080), 1.0, 0, true),
            monitor(3, "DP-2", (1920, 0, 1920, 1080), 1.0, 0, false),
        ];
        let window = client("0x55", (1930, 40, 800, 600), 3, true, false, 0);
        assert_eq!(
            active_window_region(Some(&window), &monitors),
            Some(Region {
                x: 1930,
                y: 40,
                width: 800,
                height: 600,
                output: "DP-2".into()
            })
        );
        assert_eq!(active_window_region(None, &monitors), None);
        let empty = client("0x56", (0, 0, 0, 600), 0, true, false, 0);
        assert_eq!(active_window_region(Some(&empty), &monitors), None);
    }

    #[test]
    fn window_choice() {
        let clients = [
            client("0x1", (0, 0, 1000, 1000), 0, true, false, 2),
            client("0x2", (100, 100, 200, 200), 0, true, false, 1),
            client("0x3", (100, 100, 200, 200), 0, true, true, 0),
            client("0x4", (100, 100, 200, 200), 0, false, false, 0),
        ];
        assert_eq!(window_at(&clients, 150, 150).map(|c| c.address.0), Some(2));
        assert_eq!(window_at(&clients, 500, 500).map(|c| c.address.0), Some(1));
        // The right and bottom edges are outside.
        assert_eq!(window_at(&clients, 300, 150).map(|c| c.address.0), Some(1));
        assert!(window_at(&clients, 1000, 0).is_none());
    }

    // scroll_hyprland_test.go TestHyprlandScrollCommands.
    #[test]
    fn scroll_commands() {
        assert_eq!(
            focus_args("0x55f56b093cf0"),
            r#"hl.dsp.focus({ window = "address:0x55f56b093cf0" })"#
        );
        assert_eq!(
            bind_scroll_keys_code(4242),
            r#"hl.bind("Return", hl.dsp.exec_cmd("kill -USR1 4242")); hl.bind("Escape", hl.dsp.exec_cmd("kill -USR2 4242"))"#
        );
        assert_eq!(
            unbind_scroll_keys_code(),
            r#"hl.unbind("Return"); hl.unbind("Escape")"#
        );
    }
}
