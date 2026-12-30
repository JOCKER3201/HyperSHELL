// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/ScreenProfile.qml's `metrics` (Density.measure's inputs), as crates/hyper-shell/src/core/screen_profile.rs
//   ports it and hyper-dialog's src/metrics.rs applies it to one monitor
// See LICENSES/Apache-2.0.txt.
//
// Logical pixels per dp of the screen the window is on, so the application is as large as the shell there
// (docs/SETTINGS.md section 7.3).
//
// Owner: settings-core.

use std::collections::BTreeMap;

use hyper_shell_logic::core::density;
use hypertk_svc_hyperwm::Monitor;

/// `Density.measure`'s input for a HyperWM monitor: mode size, physical size, logical size (mode size swapped for odd
/// transforms, ÷ scale), scale, `diagonals[name]` (0 when absent) and `display_size`.
pub fn input_for_monitor(
    monitor: &Monitor,
    diagonals: &BTreeMap<String, f64>,
    display_size: f64,
) -> density::Input {
    let (mode_width, mode_height) = (f64::from(monitor.width), f64::from(monitor.height));
    // HyperWM's transforms 1, 3, 5 and 7 (wl_output's) turn the output by a quarter: the logical width is the mode's height.
    let (width, height) = if monitor.transform & 1 == 1 {
        (mode_height, mode_width)
    } else {
        (mode_width, mode_height)
    };
    let divisor = if monitor.scale > 0.0 {
        monitor.scale
    } else {
        1.0
    };
    density::Input {
        mode_width: Some(mode_width),
        mode_height: Some(mode_height),
        mm_width: Some(f64::from(monitor.physical_width)),
        mm_height: Some(f64::from(monitor.physical_height)),
        logical_width: width / divisor,
        logical_height: height / divisor,
        scale: Some(monitor.scale),
        diagonal: Some(diagonals.get(&monitor.name).copied().unwrap_or(0.0)),
        user_scale: Some(display_size),
    }
}

/// The input without HyperWM: a screen's logical size and scale, nothing else known.
pub fn input_for_screen(
    name: &str,
    logical_width: f64,
    logical_height: f64,
    scale: f64,
    diagonals: &BTreeMap<String, f64>,
    display_size: f64,
) -> density::Input {
    density::Input {
        // No monitor data: the shell's `ScreenProfile` passes 0 for the mode and the physical size (unknown).
        mode_width: Some(0.0),
        mode_height: Some(0.0),
        mm_width: Some(0.0),
        mm_height: Some(0.0),
        logical_width,
        logical_height,
        scale: Some(scale),
        diagonal: Some(diagonals.get(name).copied().unwrap_or(0.0)),
        user_scale: Some(display_size),
    }
}

/// `density::measure(input).px_per_dp`.
pub fn px_per_dp(input: &density::Input) -> f64 {
    density::measure(input).px_per_dp
}

/// The monitor named `name`, else the focused one, else the first.
pub fn monitor_for<'a>(monitors: &'a [Monitor], name: Option<&str>) -> Option<&'a Monitor> {
    name.and_then(|name| monitors.iter().find(|monitor| monitor.name == name))
        .or_else(|| monitors.iter().find(|monitor| monitor.focused))
        .or_else(|| monitors.first())
}

/// The `diagonal` of each output of the shell's `displays` value (`a{sa{sv}}`).
pub fn diagonals_of(displays: &hypertk::dconf::Variant) -> BTreeMap<String, f64> {
    use hypertk::dconf::Variant;
    let Variant::Array(_, entries) = displays else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let Variant::DictEntry(name, properties) = entry else {
                return None;
            };
            let diagonal = properties.lookup("diagonal")?;
            let diagonal = diagonal.as_variant().unwrap_or(diagonal).as_f64()?;
            Some((name.as_str()?.to_owned(), diagonal))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;
    use hypertk_svc_hyperwm::{HardwareDetails, WorkspaceRef};

    use super::*;

    fn monitor(name: &str, transform: i32, focused: bool) -> Monitor {
        Monitor {
            id: 0,
            name: name.to_owned(),
            description: String::new(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            width: 3840,
            height: 2160,
            physical_width: 600,
            physical_height: 340,
            refresh_rate: 60.0,
            x: 0,
            y: 0,
            active_workspace: WorkspaceRef::default(),
            special_workspace: WorkspaceRef::default(),
            reserved: [0; 4],
            scale: 1.5,
            transform,
            focused,
            dpms_status: true,
            vrr: false,
            solitary: "0".to_owned(),
            solitary_blocked_by: None,
            actively_tearing: false,
            tearing_blocked_by: None,
            direct_scanout_to: "0".to_owned(),
            direct_scanout_blocked_by: None,
            disabled: false,
            current_format: "XRGB8888".to_owned(),
            mirror_of: "none".to_owned(),
            available_modes: Vec::new(),
            color_management_preset: "srgb".to_owned(),
            sdr_brightness: 1.0,
            sdr_saturation: 1.0,
            sdr_min_luminance: 0.2,
            sdr_max_luminance: 80.0,
            hardware_cursors_in_use: true,
            hardware_details: HardwareDetails::default(),
            kiosk: false,
        }
    }

    #[test]
    fn a_monitor_gives_what_the_shells_screen_profile_passes() {
        let diagonals = BTreeMap::from([("DP-1".to_owned(), 27.0)]);
        let input = input_for_monitor(&monitor("DP-1", 0, true), &diagonals, 1.15);
        assert_eq!(
            input,
            density::Input {
                mode_width: Some(3840.0),
                mode_height: Some(2160.0),
                mm_width: Some(600.0),
                mm_height: Some(340.0),
                logical_width: 2560.0,
                logical_height: 1440.0,
                scale: Some(1.5),
                diagonal: Some(27.0),
                user_scale: Some(1.15),
            }
        );
        assert_eq!(px_per_dp(&input), density::measure(&input).px_per_dp);
        let turned = input_for_monitor(&monitor("DP-1", 1, true), &BTreeMap::new(), 1.0);
        assert_eq!(
            (turned.logical_width, turned.logical_height),
            (1440.0, 2560.0)
        );
        assert_eq!(turned.diagonal, Some(0.0));
        let screen = input_for_screen("X", 1920.0, 1080.0, 1.0, &diagonals, 1.0);
        assert_eq!(screen.mode_width, Some(0.0));
        assert_eq!(screen.diagonal, Some(0.0));
    }

    #[test]
    fn the_named_monitor_else_the_focused_else_the_first() {
        let monitors = [monitor("A", 0, false), monitor("B", 0, true)];
        assert_eq!(monitor_for(&monitors, Some("A")).unwrap().name, "A");
        assert_eq!(monitor_for(&monitors, Some("C")).unwrap().name, "B");
        assert_eq!(monitor_for(&monitors, None).unwrap().name, "B");
        assert_eq!(monitor_for(&monitors[..1], None).unwrap().name, "A");
        assert!(monitor_for(&[], None).is_none());
    }

    #[test]
    fn diagonals_come_from_the_displays_dictionary() {
        let displays = Variant::parse(
            "{'DP-1': {'diagonal': <27.0>}, 'HDMI-A-1': {'other': <1>}}",
            Some(&hypertk::dconf::VariantType::new("a{sa{sv}}").unwrap()),
        )
        .unwrap();
        assert_eq!(
            diagonals_of(&displays),
            BTreeMap::from([("DP-1".to_owned(), 27.0)])
        );
        assert!(diagonals_of(&Variant::Boolean(true)).is_empty());
    }
}
