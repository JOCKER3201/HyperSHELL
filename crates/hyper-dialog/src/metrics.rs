// hyper-shell, no QML counterpart.
// Follows hyper-shell (Apache-2.0):
//   Core/ScreenProfile.qml's `metrics` (Density.measure's inputs), as crates/hyper-shell/src/core/screen_profile.rs
//   ports it
// See LICENSES/Apache-2.0.txt.
//
// Logical pixels per dp of the screen the dialog opens on (HyperWM's focused monitor), so it is as large as the
// shell's own dialogs there.
//
// Owner: app-dialog.

use hyper_shell_logic::core::density;
use hypertk_svc_hyperwm::Monitor;

use crate::settings::ShellSettings;

/// `Density.measure`'s input for a HyperWM monitor: mode size, physical size, logical size (mode size swapped for odd
/// transforms, ÷ scale), scale, the settings' diagonal for its name and `display-size`.
pub fn input_for_monitor(monitor: &Monitor, settings: &ShellSettings) -> density::Input {
    let (mode_width, mode_height) = (f64::from(monitor.width), f64::from(monitor.height));
    // HyperWM's transforms 1, 3, 5 and 7 (wl_output's) turn the output by a quarter: the logical width is the mode's height.
    let (width, height) = if monitor.transform & 1 == 1 {
        (mode_height, mode_width)
    } else {
        (mode_width, mode_height)
    };
    // A scale of 0 is none: 1, as `density::measure` reads it.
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
        diagonal: Some(settings.diagonal(&monitor.name)),
        user_scale: Some(settings.display_size),
    }
}

/// The input without HyperWM: a screen's logical size and scale, nothing else known.
pub fn input_for_screen(
    name: &str,
    logical_width: f64,
    logical_height: f64,
    scale: f64,
    settings: &ShellSettings,
) -> density::Input {
    density::Input {
        // No monitor data: `ScreenProfile` passes 0 for the mode and the physical size, which `density::measure`
        // reads as unknown.
        mode_width: Some(0.0),
        mode_height: Some(0.0),
        mm_width: Some(0.0),
        mm_height: Some(0.0),
        logical_width,
        logical_height,
        scale: Some(scale),
        diagonal: Some(settings.diagonal(name)),
        user_scale: Some(settings.display_size),
    }
}

/// `density::measure(input).px_per_dp`.
pub fn px_per_dp(input: &density::Input) -> f64 {
    density::measure(input).px_per_dp
}

/// `monitors` without the kiosk outputs: HyperWM lists a kiosk output in `j/monitors` (`"kiosk": true`), but it is
/// not part of the desktop, so the dialog never opens there nor takes its density from it.
pub fn desktop_monitors(mut monitors: Vec<Monitor>) -> Vec<Monitor> {
    monitors.retain(|monitor| !monitor.kiosk);
    monitors
}

/// The focused monitor of a monitor list (`focused`), else the first.
pub fn focused(monitors: &[Monitor]) -> Option<&Monitor> {
    monitors
        .iter()
        .find(|monitor| monitor.focused)
        .or_else(|| monitors.first())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use hypertk_svc_hyperwm::{HardwareDetails, WorkspaceRef};

    use super::*;

    /// A monitor as `j/monitors` reports it, with the given measures (the other fields are what a plain monitor
    /// reports).
    fn monitor(name: &str, measures: Measures, focused: bool) -> Monitor {
        Monitor {
            id: 0,
            name: name.to_owned(),
            description: String::new(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            width: measures.width,
            height: measures.height,
            physical_width: measures.physical_width,
            physical_height: measures.physical_height,
            refresh_rate: 60.0,
            x: 0,
            y: 0,
            active_workspace: WorkspaceRef::default(),
            special_workspace: WorkspaceRef::default(),
            reserved: [0; 4],
            scale: measures.scale,
            transform: measures.transform,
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

    /// The measures of a monitor fixture.
    #[derive(Clone, Copy)]
    struct Measures {
        width: i32,
        height: i32,
        physical_width: i32,
        physical_height: i32,
        scale: f64,
        transform: i32,
    }

    /// `{"width":3840,"height":2160,"physicalWidth":600,"physicalHeight":340,"scale":1.5,"transform":0}`.
    const UHD: Measures = Measures {
        width: 3840,
        height: 2160,
        physical_width: 600,
        physical_height: 340,
        scale: 1.5,
        transform: 0,
    };

    fn settings(diagonals: &[(&str, f64)], display_size: f64) -> ShellSettings {
        ShellSettings {
            display_size,
            diagonals: diagonals
                .iter()
                .map(|(name, diagonal)| ((*name).to_owned(), *diagonal))
                .collect::<BTreeMap<_, _>>(),
            ..ShellSettings::default()
        }
    }

    #[test]
    fn a_monitor_gives_what_the_shells_screen_profile_passes() {
        // ScreenProfile (core/screen_profile.rs): the mode and physical size and the scale of the monitor, the
        // screen's logical size, `displays[name].diagonal` or 0, and `display-size`.
        let monitor = monitor("DP-1", UHD, true);
        let input = input_for_monitor(&monitor, &settings(&[("DP-1", 27.0)], 1.15));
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
        // Without a `displays` entry the diagonal is 0 and the physical size decides.
        let input = input_for_monitor(&monitor, &settings(&[], 1.0));
        assert_eq!(input.diagonal, Some(0.0));
        assert!(density::measure(&input).size_known);
    }

    #[test]
    fn a_quarter_turn_swaps_the_logical_size() {
        for transform in [1, 3, 5, 7] {
            let turned = Measures { transform, ..UHD };
            let input = input_for_monitor(&monitor("DP-1", turned, true), &settings(&[], 1.0));
            assert_eq!(
                (input.logical_width, input.logical_height),
                (1440.0, 2560.0),
                "{transform}"
            );
            // The mode stays as the monitor reports it.
            assert_eq!(
                (input.mode_width, input.mode_height),
                (Some(3840.0), Some(2160.0))
            );
        }
        for transform in [0, 2, 4, 6] {
            let turned = Measures { transform, ..UHD };
            let input = input_for_monitor(&monitor("DP-1", turned, true), &settings(&[], 1.0));
            assert_eq!(
                (input.logical_width, input.logical_height),
                (2560.0, 1440.0),
                "{transform}"
            );
        }
    }

    #[test]
    fn without_hyperwm_only_the_screen_is_known() {
        let input = input_for_screen(
            "DP-1",
            1920.0,
            1080.0,
            1.0,
            &settings(&[("DP-1", 24.0)], 1.0),
        );
        assert_eq!(
            input,
            density::Input {
                mode_width: Some(0.0),
                mode_height: Some(0.0),
                mm_width: Some(0.0),
                mm_height: Some(0.0),
                logical_width: 1920.0,
                logical_height: 1080.0,
                scale: Some(1.0),
                diagonal: Some(24.0),
                user_scale: Some(1.0),
            }
        );
        // No diagonal and no sizes: the assumed diagonal applies and the size is not known.
        let input = input_for_screen("DP-1", 1920.0, 1080.0, 1.0, &settings(&[], 1.0));
        assert!(!density::measure(&input).size_known);
    }

    #[test]
    fn the_focused_monitor_comes_first_else_the_first() {
        let a = monitor("A", UHD, false);
        let b = monitor("B", UHD, true);
        let monitors = [a.clone(), b];
        assert_eq!(focused(&monitors).map(|m| m.name.as_str()), Some("B"));
        assert_eq!(focused(&[a]).map(|m| m.name.as_str()), Some("A"));
        assert_eq!(focused(&[]), None);
    }

    #[test]
    fn kiosk_outputs_are_not_desktop_monitors() {
        let desktop = monitor("A", UHD, false);
        let kiosk = Monitor {
            kiosk: true,
            ..monitor("KIOSK-1", UHD, true)
        };
        let monitors = desktop_monitors(vec![desktop, kiosk]);
        assert_eq!(
            monitors.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["A"]
        );
        // A focused kiosk output does not make the dialog open there.
        assert_eq!(focused(&monitors).map(|m| m.name.as_str()), Some("A"));
    }
}
