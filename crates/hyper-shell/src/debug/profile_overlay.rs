// Ported from hyper-shell (Apache-2.0):
//   Modules/Debug/ProfileOverlay.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: numbers are written as the QML's template strings write them (`js::number_to_string`, and `toFixed` with JS's
// rounding of ties away from zero for positive values).
//
// Owner: shell-core.

use std::rc::Rc;

use hyper_shell_logic::core::profile::Edge;
use hyper_shell_logic::js;
use hypertk::core::geom::{Color, Size};
use hypertk::text::Family;
use hypertk::{
    Anchors, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo, Rectangle, Text,
};

use crate::context::Shell;
use crate::core::inputs::Inputs;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;

/// What the shell knows about a screen, written in its middle (HYPER_SHELL_DEBUG=1): an overlay-layer window over the
/// whole screen (all anchors, exclusive zone -1, empty input region, namespace `hyper-shell:debug`, transparent) with a
/// rounded box (radius 8, `inverseSurface` at 0.85) holding five monospace lines (12 px, `inverseSurfaceText`).
#[allow(
    dead_code,
    reason = "the overlay's profile and text are its interface (tests, later phases)"
)]
pub struct ProfileOverlay {
    pub window: LayerWindow,
    pub profile: Rc<ScreenProfile>,
    /// The five lines joined with "\n".
    pub text: Memo<String>,
}

impl ProfileOverlay {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
    ) -> Result<Rc<ProfileOverlay>, hypertk::Error> {
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::ZERO,
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: "hyper-shell:debug".to_owned(),
                output: Some(profile.screen.name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        // `mask: Region {}`: no input.
        window.input_region().set(Some(Vec::new()));
        let text = {
            let (profile, inputs) = (profile.clone(), shell.inputs.clone());
            Memo::new(move || describe(&profile, &inputs))
        };

        let label = Text::new();
        {
            let text = text.clone();
            label.text.bind(move || text.get());
        }
        {
            let theme = shell.theme.clone();
            label.color.bind(move || theme.inverse_surface_text.get());
        }
        label.font_families.set(vec![Family::Monospace]);
        label.font_size.set(12.0);

        let card = Rectangle::new();
        card.radius.set(8.0);
        {
            let theme = shell.theme.clone();
            card.color
                .bind(move || Theme::with_alpha(theme.inverse_surface.get(), 0.85));
        }
        {
            let width = label.implicit_width.clone();
            card.width.bind(move || width.get() + 24.0);
            let height = label.implicit_height.clone();
            card.height.bind(move || height.get() + 16.0);
        }
        card.add_child(&label);
        label.anchors().center_in(Some(&card));
        let content = window.window().content_item();
        content.add_child(&card);
        card.anchors().center_in(Some(&content));

        Ok(Rc::new(ProfileOverlay {
            window,
            profile,
            text,
        }))
    }

    pub fn close(&self) {
        self.window.close();
    }
}

/// `Number.prototype.toFixed(digits)`: the nearest number with `digits` fraction digits, a tie going to the larger
/// magnitude (the larger `n` of the specification for the magnitude, the sign in front); exponent notation from 1e21 on.
pub fn to_fixed(value: f64, digits: usize) -> String {
    if !value.is_finite() || value.abs() >= 1e21 {
        return js::number_to_string(value);
    }
    let magnitude = value.abs();
    // The exact decimal expansion far enough to see a tie: the digit after the last kept one is 5 and nothing follows.
    let exact = format!("{magnitude:.*}", digits + 40);
    let (whole, fraction) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let tie = fraction.as_bytes().get(digits) == Some(&b'5')
        && fraction.bytes().skip(digits + 1).all(|digit| digit == b'0');
    let mut text = if tie {
        // Round the truncated digits up by one unit in the last place.
        let mut kept: Vec<u8> = whole.bytes().chain(fraction.bytes().take(digits)).collect();
        let mut index = kept.len();
        loop {
            if index == 0 {
                kept.insert(0, b'1');
                break;
            }
            index -= 1;
            if kept[index] == b'9' {
                kept[index] = b'0';
            } else {
                kept[index] += 1;
                break;
            }
        }
        let split = kept.len() - digits;
        let mut rounded = String::from_utf8(kept[..split].to_vec()).unwrap_or_default();
        if digits > 0 {
            rounded.push('.');
            rounded.push_str(std::str::from_utf8(&kept[split..]).unwrap_or_default());
        }
        rounded
    } else {
        format!("{magnitude:.digits$}")
    };
    if value < 0.0 {
        text.insert(0, '-');
    }
    text
}

/// The overlay's text (tracked):
/// `${name}  ${width}x${height} logical, scale ${scale}` /
/// `${diagonal.toFixed(1)}" (known|assumed), ${ppi.toFixed(0)} ppi, ${pxPerDp.toFixed(3)} px/dp` /
/// `${widthDp.toFixed(0)}x${heightDp.toFixed(0)} dp, ${widthClass}/${heightClass}, large ${largeScreen}` /
/// `touch first ${touchFirst} (touch ${touch}, pointer ${pointer}, keyboard ${keyboard}, tablet ${tabletMode})` /
/// `frame ${frameThickness}px r${frameRadius}, panel ${panelHeight}px, dock ${dockEdge} ${dockThickness}px icons
/// ${dockIconSize}px`.
pub fn describe(profile: &ScreenProfile, inputs: &Inputs) -> String {
    let n = js::number_to_string;
    let m = profile.metrics.get();
    let layout = profile.layout.get();
    let edge = match profile.dock_edge.get() {
        Edge::Right => "right",
        Edge::Bottom => "bottom",
    };
    [
        format!(
            "{}  {}x{} logical, scale {}",
            profile.screen.name,
            n(profile.screen.width.get()),
            n(profile.screen.height.get()),
            n(m.scale)
        ),
        format!(
            "{}\" ({}), {} ppi, {} px/dp",
            to_fixed(m.diagonal, 1),
            if m.size_known { "known" } else { "assumed" },
            to_fixed(m.ppi, 0),
            to_fixed(m.px_per_dp, 3)
        ),
        format!(
            "{}x{} dp, {}/{}, large {}",
            to_fixed(m.width_dp, 0),
            to_fixed(m.height_dp, 0),
            layout.width_class.name(),
            layout.height_class.name(),
            profile.large_screen.get()
        ),
        format!(
            "touch first {} (touch {}, pointer {}, keyboard {}, tablet {})",
            profile.touch_first.get(),
            inputs.touch.get(),
            inputs.pointer.get(),
            inputs.keyboard.get(),
            inputs.tablet_mode.get()
        ),
        format!(
            "frame {}px r{}, panel {}px, dock {} {}px icons {}px",
            n(profile.frame_thickness.get()),
            n(profile.frame_radius.get()),
            n(profile.panel_height.get()),
            edge,
            n(profile.dock_thickness.get()),
            n(profile.dock_icon_size.get())
        ),
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::hyprland::MonitorInfo;

    #[test]
    fn to_fixed_rounds_as_javascript_does() {
        // (2.5).toFixed(0) === "3", (0.5).toFixed(0) === "1", (1.25).toFixed(1) === "1.3", (1.005).toFixed(2) ===
        // "1.00" (1.005 is 1.00499999999999989...), (-2.5).toFixed(0) === "-3", (0).toFixed(1) === "0.0",
        // (9.995).toFixed(2) === "9.99", (99.95).toFixed(1) === "100.0" (99.95 is 99.9500000000000028...),
        // (24).toFixed(1) === "24.0", (93.6).toFixed(0) === "94".
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(0.5, 0), "1");
        assert_eq!(to_fixed(1.25, 1), "1.3");
        assert_eq!(to_fixed(1.005, 2), "1.00");
        assert_eq!(to_fixed(-2.5, 0), "-3");
        assert_eq!(to_fixed(0.0, 1), "0.0");
        assert_eq!(to_fixed(9.995, 2), "9.99");
        assert_eq!(to_fixed(99.95, 1), "100.0");
        assert_eq!(to_fixed(9.5, 0), "10");
        assert_eq!(to_fixed(24.0, 1), "24.0");
        assert_eq!(to_fixed(93.6, 0), "94");
    }

    #[test]
    fn the_text_describes_the_screen() {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(
                r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#
                    .into(),
            ),
            screen_names: vec!["DP-1".into()],
            ..HeadlessOptions::default()
        });
        // A 27" 2560x1440 monitor at scale 1 (Hyprland's j/monitors: physicalWidth 600, physicalHeight 340).
        shell.services.hyprland.monitors.set(vec![MonitorInfo {
            name: "DP-1".into(),
            width: 2560.0,
            height: 1440.0,
            physical_width: 600.0,
            physical_height: 340.0,
            scale: 1.0,
        }]);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("DP-1", 2560.0, 1440.0, 1.0));
        // By hand from density.js and profile.js: diagonal hypot(600, 340) / 25.4 = 27.15"; ppi
        // hypot(2560, 1440) / 27.15 = 108.18; viewing distance by the diagonal table and DP_ANGLE give px/dp; the
        // lines below are those numbers through toFixed, the rest are the profile's values as JS writes them.
        let m = profile.metrics.get();
        let layout = profile.layout.get();
        let expected = format!(
            "DP-1  2560x1440 logical, scale 1\n\
             {}\" (known), {} ppi, {} px/dp\n\
             {}x{} dp, {}/{}, large {}\n\
             touch first false (touch false, pointer true, keyboard true, tablet false)\n\
             frame {}px r{}, panel {}px, dock right {}px icons {}px",
            to_fixed(600f64.hypot(340.0) / 25.4, 1),
            to_fixed(2560f64.hypot(1440.0) / (600f64.hypot(340.0) / 25.4), 0),
            to_fixed(m.px_per_dp, 3),
            to_fixed(2560.0 / m.px_per_dp, 0),
            to_fixed(1440.0 / m.px_per_dp, 0),
            layout.width_class.name(),
            layout.height_class.name(),
            m.smallest_dp >= 600.0,
            js::number_to_string(profile.frame_thickness.get()),
            js::number_to_string(profile.frame_radius.get()),
            js::number_to_string(profile.panel_height.get()),
            js::number_to_string(profile.dock_thickness.get()),
            js::number_to_string(profile.dock_icon_size.get()),
        );
        assert_eq!(describe(&profile, &shell.inputs), expected);
        assert!(
            describe(&profile, &shell.inputs)
                .starts_with("DP-1  2560x1440 logical, scale 1\n27.2\" (known), 108 ppi, ")
        );
    }
}
