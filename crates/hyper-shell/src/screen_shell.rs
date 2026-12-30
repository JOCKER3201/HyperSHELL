// Ported from hyper-shell (Apache-2.0):
//   ScreenShell.qml
// See LICENSES/Apache-2.0.txt.
//
// Owner: shell-core (p2-core in P2 and P3; docs/SHELL-P4.md for fleet 3).

use std::rc::Rc;

use hyper_shell_logic::core::profile::Edge;
use hypertk::Screen;

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::debug::profile_overlay::ProfileOverlay;
use crate::frame::edge_exclusion::{EdgeExclusion, ExclusionEdge};
use crate::frame::frame_window::FrameWindow;
use crate::frame::small_screen_layout::SmallScreenLayout;

/// Everything the shell shows on one screen: the frame with the panel and the dock (the pull from the top edge for the
/// shade over a fullscreen window is HyperWM's, offered to the gesture router in `embedded/gestures.rs`), one window at
/// a time on a phone-sized screen (`SmallScreenLayout`), the four surfaces that keep windows out of the bands (and of
/// the dock along its edge, and at the bottom of the on-screen keyboard lying over the bottom band), and with
/// HYPER_SHELL_DEBUG=1 the profile overlay.
#[allow(
    dead_code,
    reason = "the screen's profile is its interface for later phases' modules"
)]
pub struct ScreenShell {
    pub profile: Rc<ScreenProfile>,
    pub frame: Rc<FrameWindow>,
    /// One window at a time on a phone-sized screen.
    pub small_screen_layout: Rc<SmallScreenLayout>,
    /// Top, bottom, left, right.
    pub exclusions: Vec<Rc<EdgeExclusion>>,
    pub debug: Option<Rc<ProfileOverlay>>,
    /// Inside HyperWM: the profile handed to the compositor as the output's style (docs/SHELL-P7.md section 6).
    output_style: Option<OutputStyleFeed>,
}

/// The screen profile's density, frame radius and touch-first flag sent with `set_output_style` on start and on
/// every change; `None` when the screen's shell closes.
struct OutputStyleFeed {
    compositor: hypertk::embedded::services::Compositor,
    screen: String,
    _effect: hypertk::Effect,
}

impl OutputStyleFeed {
    fn new(
        compositor: hypertk::embedded::services::Compositor,
        profile: &Rc<ScreenProfile>,
    ) -> OutputStyleFeed {
        let screen = profile.screen.name.clone();
        let effect = {
            let (compositor, screen, profile) =
                (compositor.clone(), screen.clone(), profile.clone());
            hypertk::effect(move || {
                let style = crate::embedded::host_calls::Style {
                    px_per_dp: profile.px_per_dp.get(),
                    frame_radius: profile.frame_radius.get(),
                    touch_first: profile.touch_first.get(),
                };
                hypertk::untracked(|| {
                    crate::embedded::host_calls::set_output_style(
                        &compositor,
                        &screen,
                        Some(style),
                    );
                });
            })
        };
        OutputStyleFeed {
            compositor,
            screen,
            _effect: effect,
        }
    }

    fn close(&self) {
        crate::embedded::host_calls::set_output_style(&self.compositor, &self.screen, None);
    }
}

impl ScreenShell {
    /// The windows of a screen; a window that cannot be made is an error (logged by the caller, the other screens go
    /// on).
    pub fn new(shell: &Shell, screen: &Screen) -> Result<Rc<ScreenShell>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        let name = profile.screen.name.clone();
        let frame = FrameWindow::new(shell, profile.clone())?;
        // One window at a time on a phone-sized screen.
        let small_screen_layout = SmallScreenLayout::new(shell, profile.clone());
        let mut exclusions: Vec<Rc<EdgeExclusion>> = Vec::new();
        // Windows keep out of the bands, and of the dock along its whole edge. At the bottom they keep out of the
        // on-screen keyboard in the frame too, which lies over the bottom band and which the dock gives way to:
        // Android's windows resize to the IME's insets (WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE).
        for edge in ExclusionEdge::ALL {
            let exclusion = match EdgeExclusion::new(shell, &name, edge) {
                Ok(exclusion) => exclusion,
                Err(error) => {
                    frame.close();
                    exclusions.iter().for_each(|exclusion| exclusion.close());
                    return Err(error);
                }
            };
            let (top, left, right, dock_edge, dock_thickness) = (
                frame.top_band.clone(),
                frame.left_band.clone(),
                frame.right_band.clone(),
                frame.dock_edge.clone(),
                frame.dock_thickness.clone(),
            );
            let (bottom_inset, dock_gives_way) =
                (profile.bottom_inset.clone(), profile.dock_gives_way.clone());
            exclusion.size.bind(move || {
                exclusion_size(
                    edge,
                    top.get(),
                    bottom_inset.get(),
                    left.get(),
                    right.get(),
                    dock_edge.get(),
                    dock_thickness.get(),
                    dock_gives_way.get(),
                )
            });
            exclusions.push(exclusion);
        }
        // HYPER_SHELL_DEBUG=1 shows what the shell knows about each screen.
        let debug = if shell.hooks.debug {
            match ProfileOverlay::new(shell, profile.clone()) {
                Ok(overlay) => Some(overlay),
                Err(error) => {
                    frame.close();
                    exclusions.iter().for_each(|exclusion| exclusion.close());
                    return Err(error);
                }
            }
        } else {
            None
        };
        let output_style = crate::embedded::compositor()
            .map(|compositor| OutputStyleFeed::new(compositor, &profile));
        Ok(Rc::new(ScreenShell {
            output_style,
            profile,
            frame,
            small_screen_layout,
            exclusions,
            debug,
        }))
    }

    /// Closes every window of the screen.
    pub fn close(&self) {
        if let Some(output_style) = &self.output_style {
            output_style.close();
        }
        if let Some(debug) = &self.debug {
            debug.close();
        }
        for exclusion in &self.exclusions {
            exclusion.close();
        }
        self.frame.close();
    }
}

/// An exclusion's size (ScreenShell.qml's `size` binding): top `topBand`; bottom `bottomInset` (the bottom band, or the
/// on-screen keyboard in the frame lying over it) plus `dockThickness` when the dock is at the bottom and does not give
/// way; left `leftBand`; right `rightBand` plus `dockThickness` when the dock is on the right.
#[allow(clippy::too_many_arguments)]
pub fn exclusion_size(
    edge: ExclusionEdge,
    top_band: f64,
    bottom_inset: f64,
    left_band: f64,
    right_band: f64,
    dock_edge: Edge,
    dock_thickness: f64,
    dock_gives_way: bool,
) -> f64 {
    match edge {
        ExclusionEdge::Top => top_band,
        ExclusionEdge::Bottom => {
            bottom_inset
                + if dock_edge == Edge::Bottom && !dock_gives_way {
                    dock_thickness
                } else {
                    0.0
                }
        }
        ExclusionEdge::Left => left_band,
        ExclusionEdge::Right => {
            right_band
                + if dock_edge == Edge::Right {
                    dock_thickness
                } else {
                    0.0
                }
        }
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::core::profile::Edge;

    use super::exclusion_size;
    use crate::frame::edge_exclusion::ExclusionEdge;

    #[test]
    fn exclusions_follow_the_bands_the_dock_and_the_keyboard() {
        // ScreenShell.qml: top topBand; bottom bottomInset (+ dockThickness at the bottom unless the dock gives way);
        // left leftBand; right rightBand (+ dockThickness on the right).
        let size = |edge, dock_edge, inset, gives_way| {
            exclusion_size(edge, 24.0, inset, 6.0, 7.0, dock_edge, 56.0, gives_way)
        };
        assert_eq!(size(ExclusionEdge::Top, Edge::Right, 8.0, false), 24.0);
        assert_eq!(size(ExclusionEdge::Left, Edge::Right, 8.0, false), 6.0);
        assert_eq!(size(ExclusionEdge::Right, Edge::Right, 8.0, false), 63.0);
        assert_eq!(size(ExclusionEdge::Right, Edge::Bottom, 8.0, false), 7.0);
        assert_eq!(size(ExclusionEdge::Bottom, Edge::Right, 8.0, false), 8.0);
        assert_eq!(size(ExclusionEdge::Bottom, Edge::Bottom, 8.0, false), 64.0);
        // The keyboard (200) lies over the band (8): the higher counts, the dock gives way.
        assert_eq!(
            size(ExclusionEdge::Bottom, Edge::Bottom, 200.0, true),
            200.0
        );
        assert_eq!(
            size(ExclusionEdge::Bottom, Edge::Right, 200.0, false),
            200.0
        );
    }

    #[test]
    fn the_output_style_follows_the_profile_and_ends_with_none() {
        use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
        use crate::embedded::host_calls::testing::{compositor, output};

        let shell =
            crate::context::ShellContext::headless(crate::context::HeadlessOptions::default());
        let info = ScreenInfo::fixed("A", 1280.0, 720.0, 1.0);
        let ratio = info.device_pixel_ratio.clone();
        let profile = ScreenProfile::new(&shell, info);
        let (host, services) = compositor(vec![output(1, "A", false)]);
        let feed = super::OutputStyleFeed::new(services, &profile);
        let first = host.take_calls();
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(first[0].starts_with("set_output_style 1 "), "{first:?}");
        assert!(!first[0].ends_with("none"), "{first:?}");
        ratio.set(2.0);
        let second = host.take_calls();
        assert_eq!(second.len(), 1, "{second:?}");
        assert_ne!(second, first, "the density changed");
        feed.close();
        assert_eq!(host.take_calls(), ["set_output_style 1 none"]);
    }
}
