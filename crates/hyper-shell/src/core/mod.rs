// hyper-shell, no QML counterpart: the Core singletons P1's modules need (docs/SHELL.md, "Scope"), and the helpers
// every owner uses.
//
// This file is final (docs/SHELL.md, "Ownership"); the singletons are shell-core's.

pub mod auto_rotate;
pub mod bell;
pub mod disk_usage;
pub mod drag_controller;
pub mod folder_state;
pub mod fonts;
pub mod gesture_navigation;
pub mod gnome_settings;
pub mod home_items;
pub mod hotspot;
pub mod inputs;
pub mod keep_awake;
pub mod keyboard_state;
pub mod launch_feedback;
pub mod night_light;
pub mod nm_connections;
pub mod overrides;
pub mod pid_file;
#[cfg(test)]
mod preview_matches_theme;
pub mod printers;
pub mod radios;
pub mod running_apps;
pub mod screen_effects;
pub mod screen_profile;
pub mod screen_recorder;
pub mod settings;
pub mod shell_state;
pub mod tailscale_state;
pub mod theme;
pub mod torch;
pub mod version;
pub mod vpn_connections;
pub mod window_colors;
pub mod window_decoration;
pub mod workspace_rules;

use std::time::{SystemTime, UNIX_EPOCH};

/// `Date.now()`: milliseconds since the epoch, the time base of the logic's motions, presses and launches.
pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64() * 1000.0)
}

/// A layout rectangle (hyper-shell-logic's `f64` geometry, the screen's logical pixels) as an item rectangle.
pub fn item_rect(rect: &hyper_shell_logic::geometry::Rect) -> hypertk::core::geom::Rect {
    hypertk::core::geom::Rect::new(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    )
}

/// An item rectangle as a layout rectangle.
pub fn layout_rect(rect: &hypertk::core::geom::Rect) -> hyper_shell_logic::geometry::Rect {
    hyper_shell_logic::geometry::Rect::new(
        f64::from(rect.x),
        f64::from(rect.y),
        f64::from(rect.width),
        f64::from(rect.height),
    )
}
