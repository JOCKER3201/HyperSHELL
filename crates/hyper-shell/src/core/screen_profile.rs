// Ported from hyper-shell (Apache-2.0):
//   Core/ScreenProfile.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the screen is a `ScreenInfo` (its name and tracked logical size and device pixel ratio), made from HyperTK's
// `Screen` or, in tests, from fixed values; rects are hyper-shell-logic's `geometry::Rect` (f64, the screen's logical
// pixels).
//
// Owner: next-core (docs/NEXT-PORT.md).

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::core::density::{self, Metrics};
use hyper_shell_logic::core::profile::{self, Bands, DrawerGeometry, Edge, Profile};
use hyper_shell_logic::core::window_decoration as decoration;
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::js;
use hypertk::shape;
use hypertk::{Memo, Prop, Screen, Subscription};
use serde_json::Value;

use crate::context::Shell;
use crate::services::hyperwm::MonitorInfo;

/// `ShellScreen` as the shell reads it: its name and its logical size and device pixel ratio (tracked).
#[derive(Clone)]
pub struct ScreenInfo {
    /// `screen.name` (the output's name, constant).
    pub name: String,
    /// `screen.width`, logical px.
    pub width: Prop<f64>,
    /// `screen.height`.
    pub height: Prop<f64>,
    /// `screen.devicePixelRatio`.
    pub device_pixel_ratio: Prop<f64>,
}

#[allow(
    dead_code,
    reason = "part of Core/ScreenProfile.qml's interface, read by later phases' modules and the tests"
)]
impl ScreenInfo {
    /// Bound to a HyperTK screen (`Screen::width`, `height`, `scale`; tracked).
    pub fn from_screen(screen: &Screen) -> ScreenInfo {
        let (width, height, scale) = (screen.clone(), screen.clone(), screen.clone());
        ScreenInfo {
            name: screen.name(),
            width: Prop::bound(move || f64::from(width.width())),
            height: Prop::bound(move || f64::from(height.height())),
            device_pixel_ratio: Prop::bound(move || scale.scale()),
        }
    }

    /// Fixed values (tests).
    pub fn fixed(name: &str, width: f64, height: f64, device_pixel_ratio: f64) -> ScreenInfo {
        ScreenInfo {
            name: name.to_owned(),
            width: Prop::new(width),
            height: Prop::new(height),
            device_pixel_ratio: Prop::new(device_pixel_ratio),
        }
    }
}

/// What the shell knows about one screen, and how it lays itself out there: its size in dp and size classes, touch
/// first or not, the frame, the panel and the dock. All values are in the screen's logical pixels unless named
/// otherwise; every field is tracked.
#[allow(
    dead_code,
    reason = "part of Core/ScreenProfile.qml's interface, read by later phases' modules and the tests"
)]
pub struct ScreenProfile {
    /// `screen`.
    pub screen: ScreenInfo,
    /// `monitor?.lastIpcObject` (`ipc`): HyperWM's monitor of this screen.
    pub ipc: Memo<Option<MonitorInfo>>,
    /// `override`: `Overrides.display(name) ?? Settings.displays?.[name] ?? null`.
    pub display_override: Memo<Option<Value>>,
    /// `metrics`: `Density.measure({...})`.
    pub metrics: Memo<Metrics>,
    /// `layout`: `Profile.profile(metrics, Inputs.state)`.
    pub layout: Memo<Profile>,
    pub px_per_dp: Memo<f64>,
    /// `phoneSized`: seven inches and less (`Profile.phoneSized(metrics.diagonal)`). Such a screen is laid out one
    /// window at a time with no gaps: HyperWM's output overrides (`frame::small_screen_layout`).
    pub phone_sized: Memo<bool>,
    pub large_screen: Memo<bool>,
    pub touch_first: Memo<bool>,
    pub panel_height: Memo<f64>,
    /// The dock strip's thickness across its edge: the layout's dock thickness plus the frame's band there
    /// ([`ScreenProfile::dock_band`]), so that the dock's icons have the same space on the windows' side as on the
    /// screen's edge (`profile::dock_strip_thickness`). The work area, the dock's strip and all apps' geometry take it.
    pub dock_thickness: Memo<f64>,
    /// The frame's own thickness, which the dock strip adds on its window side; 0 on a screen with no frame (the
    /// gesture handle's band under a dock at the bottom does not count).
    pub dock_band: Memo<f64>,
    pub dock_icon_size: Memo<f64>,
    pub dock_spacing: Memo<f64>,
    /// `frameThickness`: `Profile.snap(layout.frameThickness * Settings.frameScale, metrics.scale)`.
    pub frame_thickness: Memo<f64>,
    /// `decorationRadius` (a QML `int`): `Decoration.cutoutRadius(rounding, borderSize, phoneSized ? 0 : gapsOut)`
    /// of HyperWM's decoration, -1 while unknown: `rounding + gaps_out + border_size`, the radius concentric with the
    /// windows' outer (border) corners, so that the frame is as far from a window at the corners as along the sides
    /// (`window_decoration::cutout_radius` has the derivation from HyperWM's layout).
    /// No gaps on a phone-sized screen, as in the QML: the shell's output overrides take them away there
    /// (frame/small_screen_layout.rs, `Host::set_output_overrides`); a refusal of those overrides is logged there.
    pub decoration_radius: Memo<f64>,
    /// HyperWM's `decoration:rounding` (logical px, -1 while unknown): the one corner radius the shell follows
    /// ([`ScreenProfile::radius`], [`ScreenProfile::pill`]).
    pub rounding: Prop<f64>,
    /// `frameRadius`: the cutout's corners, concentric with the windows' corners in HyperWM, from HyperWM's gaps on
    /// this screen; always rounded, never less than the frame's own rounding where HyperWM does not round the windows,
    /// or outside HyperWM (`profile::cutout_corner_radius`).
    pub frame_radius: Memo<f64>,
    /// `dockEdge`: right or bottom; it stays where it was on a nearly square screen (`update_dock_edge`).
    pub dock_edge: Prop<Edge>,
    /// `dockVertical`: the dock is on the right.
    pub dock_vertical: Memo<bool>,
    /// `topBand`: how far the frame's own band reaches in from the top edge; it holds the panel.
    pub top_band: Memo<f64>,
    /// `bottomBand`: on a screen with no frame, the gesture handle's band while the handle shows
    /// (`profile::bottom_band`).
    pub bottom_band: Memo<f64>,
    pub left_band: Memo<f64>,
    pub right_band: Memo<f64>,
    pub bands: Memo<Bands>,
    /// `keyboardInset`: `KeyboardState.frameInset(name)`.
    pub keyboard_inset: Memo<f64>,
    /// `dockGivesWay`.
    pub dock_gives_way: Memo<bool>,
    /// `bottomInset`: what the bottom band and the keyboard take from the bottom together (`Profile.bottomInset`):
    /// the keyboard lies over the band.
    pub bottom_inset: Memo<f64>,
    /// `keyboardRect` (an empty rect while the keyboard covers nothing).
    pub keyboard_rect: Memo<Rect>,
    /// `workArea`.
    pub work_area: Memo<Rect>,
    /// `dockRect`: the dock's strip along the whole edge.
    pub dock_rect: Memo<Rect>,
    /// `cutoutRadius`.
    pub cutout_radius: Memo<f64>,
    /// `drawerArea`: `drawerGeometry(1).drawer`.
    pub drawer_area: Memo<Rect>,
    /// `drawerTravel`: `drawerGeometry(0).travel`.
    pub drawer_travel: Memo<f64>,
    /// `Connections { target: root.screen }`: the size's handlers.
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// `Profile.drawerGeometry(screen.width, screen.height, bands, dockEdge, dockThickness, progress, metrics.scale,
/// keyboardInset)` of the profile's current values (tracked).
#[allow(clippy::too_many_arguments)]
fn geometry_of(
    screen: &ScreenInfo,
    bands: &Memo<Bands>,
    dock_edge: &Prop<Edge>,
    dock_thickness: &Memo<f64>,
    metrics: &Memo<Metrics>,
    keyboard_inset: &Memo<f64>,
    progress: f64,
) -> DrawerGeometry {
    profile::drawer_geometry(
        screen.width.get(),
        screen.height.get(),
        &bands.get(),
        dock_edge.get(),
        dock_thickness.get(),
        progress,
        metrics.with(|metrics| metrics.scale),
        Some(keyboard_inset.get()),
    )
}

impl ScreenProfile {
    /// The profile of a screen. A change of the screen's width or height refreshes HyperWM's monitors and updates the
    /// dock's edge.
    pub fn new(shell: &Shell, screen: ScreenInfo) -> Rc<ScreenProfile> {
        let name = screen.name.clone();
        let ipc = {
            let (hyperwm, name) = (shell.services.hyperwm.clone(), name.clone());
            Memo::new(move || hyperwm.monitor(&name))
        };
        let display_override = {
            let (overrides, settings, name) = (
                shell.overrides.clone(),
                shell.settings.clone(),
                name.clone(),
            );
            Memo::new(move || overrides.display(&name).or_else(|| settings.display(&name)))
        };
        let metrics = {
            let (ipc, display_override, settings, screen) = (
                ipc.clone(),
                display_override.clone(),
                shell.settings.clone(),
                screen.clone(),
            );
            Memo::new(move || {
                let ipc = ipc.get();
                // `override?.diagonal ?? 0`
                let diagonal = display_override.with(|value| {
                    value
                        .as_ref()
                        .and_then(|value| value.get("diagonal"))
                        .filter(|value| !value.is_null())
                        .map_or(0.0, js::to_number)
                });
                density::measure(&density::Input {
                    mode_width: Some(ipc.as_ref().map_or(0.0, |ipc| ipc.width)),
                    mode_height: Some(ipc.as_ref().map_or(0.0, |ipc| ipc.height)),
                    mm_width: Some(ipc.as_ref().map_or(0.0, |ipc| ipc.physical_width)),
                    mm_height: Some(ipc.as_ref().map_or(0.0, |ipc| ipc.physical_height)),
                    logical_width: screen.width.get(),
                    logical_height: screen.height.get(),
                    // `ipc?.scale ?? screen.devicePixelRatio ?? 1`
                    scale: Some(
                        ipc.as_ref()
                            .map_or_else(|| screen.device_pixel_ratio.get(), |ipc| ipc.scale),
                    ),
                    diagonal: Some(diagonal),
                    user_scale: Some(settings.display_size.get()),
                })
            })
        };
        let layout = {
            let (metrics, inputs) = (metrics.clone(), shell.inputs.clone());
            Memo::new(move || profile::profile(&metrics.get(), &inputs.state.get()))
        };
        let of_metrics = |f: fn(&Metrics) -> f64| {
            let metrics = metrics.clone();
            Memo::new(move || metrics.with(f))
        };
        let px_per_dp = of_metrics(|metrics| metrics.px_per_dp);
        let phone_sized = {
            let metrics = metrics.clone();
            Memo::new(move || profile::phone_sized(metrics.with(|metrics| metrics.diagonal)))
        };
        let of_layout = |f: fn(&Profile) -> f64| {
            let layout = layout.clone();
            Memo::new(move || layout.with(f))
        };
        let large_screen = {
            let layout = layout.clone();
            Memo::new(move || layout.with(|layout| layout.large_screen))
        };
        let touch_first = {
            let layout = layout.clone();
            Memo::new(move || layout.with(|layout| layout.touch_first))
        };
        let panel_height = of_layout(|layout| layout.panel_height);
        let dock_icon_size = of_layout(|layout| layout.dock_icon_size);
        let dock_spacing = of_layout(|layout| layout.dock_spacing);
        let frame_thickness = {
            let (layout, metrics, settings) =
                (layout.clone(), metrics.clone(), shell.settings.clone());
            Memo::new(move || {
                profile::snap(
                    layout.with(|layout| layout.frame_thickness) * settings.frame_scale.get(),
                    metrics.with(|metrics| metrics.scale),
                )
            })
        };
        let decoration_radius = {
            let (decoration, phone_sized) = (shell.window_decoration.clone(), phone_sized.clone());
            Memo::new(move || {
                // `phoneSized ? 0 : gapsOut`: the phone layout's output overrides take the gaps away
                // (frame/small_screen_layout.rs).
                let gaps_out = if phone_sized.get() {
                    0.0
                } else {
                    decoration.gaps_out.get()
                };
                let radius = decoration::cutout_radius(
                    decoration.rounding.get(),
                    decoration.border_size.get(),
                    gaps_out,
                );
                // A QML int property.
                if radius.is_finite() {
                    radius.trunc()
                } else {
                    0.0
                }
            })
        };
        let frame_radius = {
            let (layout, metrics, decoration_radius) =
                (layout.clone(), metrics.clone(), decoration_radius.clone());
            Memo::new(move || {
                profile::cutout_corner_radius(
                    decoration_radius.get(),
                    layout.with(|layout| layout.frame_radius),
                    metrics.with(|metrics| metrics.scale),
                )
            })
        };
        // `Profile.dockEdge(screen.width, screen.height, "")`: the initial value, not a binding.
        let dock_edge = Prop::new(profile::dock_edge(
            screen.width.get_untracked(),
            screen.height.get_untracked(),
            None,
        ));
        let dock_vertical = {
            let dock_edge = dock_edge.clone();
            Memo::new(move || dock_edge.get() == Edge::Right)
        };
        let dock_band = {
            let frame_thickness = frame_thickness.clone();
            Memo::new(move || frame_thickness.get())
        };
        let dock_thickness = {
            let (layout, dock_band) = (layout.clone(), dock_band.clone());
            Memo::new(move || {
                profile::dock_strip_thickness(
                    layout.with(|layout| layout.dock_thickness),
                    dock_band.get(),
                )
            })
        };
        let top_band = {
            let (frame_thickness, panel_height) = (frame_thickness.clone(), panel_height.clone());
            Memo::new(move || frame_thickness.get().max(panel_height.get()))
        };
        let bottom_band = {
            let (frame_thickness, touch_first, layout) =
                (frame_thickness.clone(), touch_first.clone(), layout.clone());
            Memo::new(move || {
                profile::bottom_band(
                    frame_thickness.get(),
                    touch_first.get(),
                    layout.with(|layout| layout.navigation_bar_height),
                )
            })
        };
        let band = || {
            let frame_thickness = frame_thickness.clone();
            Memo::new(move || frame_thickness.get())
        };
        let (left_band, right_band) = (band(), band());
        let bands = {
            let (top, left, right, bottom) = (
                top_band.clone(),
                left_band.clone(),
                right_band.clone(),
                bottom_band.clone(),
            );
            Memo::new(move || Bands {
                top: top.get(),
                left: left.get(),
                right: right.get(),
                bottom: bottom.get(),
            })
        };
        let keyboard_inset = {
            let (keyboard, name) = (shell.keyboard_state.clone(), name.clone());
            Memo::new(move || keyboard.frame_inset(&name))
        };
        let dock_gives_way = {
            let (dock_edge, keyboard_inset) = (dock_edge.clone(), keyboard_inset.clone());
            Memo::new(move || profile::dock_gives_way(dock_edge.get(), Some(keyboard_inset.get())))
        };
        let bottom_inset = {
            let (bands, keyboard_inset) = (bands.clone(), keyboard_inset.clone());
            Memo::new(move || profile::bottom_inset(&bands.get(), Some(keyboard_inset.get())))
        };
        let keyboard_rect = {
            let (keyboard, name, screen, bands, keyboard_inset) = (
                shell.keyboard_state.clone(),
                name.clone(),
                screen.clone(),
                bands.clone(),
                keyboard_inset.clone(),
            );
            Memo::new(move || {
                if let Some(published) = keyboard.keyboard_rect(&name) {
                    return published;
                }
                let inset = keyboard_inset.get();
                if inset > 0.0 {
                    profile::keyboard_band(
                        screen.width.get(),
                        screen.height.get(),
                        &bands.get(),
                        Some(inset),
                    )
                } else {
                    Rect::new(0.0, 0.0, 0.0, 0.0)
                }
            })
        };
        let work_area = {
            let (screen, bands, dock_edge, dock_thickness, keyboard_inset) = (
                screen.clone(),
                bands.clone(),
                dock_edge.clone(),
                dock_thickness.clone(),
                keyboard_inset.clone(),
            );
            Memo::new(move || {
                profile::work_area(
                    screen.width.get(),
                    screen.height.get(),
                    &bands.get(),
                    dock_edge.get(),
                    dock_thickness.get(),
                    Some(keyboard_inset.get()),
                )
            })
        };
        let dock_rect = {
            let (screen, bands, dock_edge, dock_thickness, keyboard_inset) = (
                screen.clone(),
                bands.clone(),
                dock_edge.clone(),
                dock_thickness.clone(),
                keyboard_inset.clone(),
            );
            Memo::new(move || {
                profile::dock_strip(
                    screen.width.get(),
                    screen.height.get(),
                    &bands.get(),
                    dock_edge.get(),
                    dock_thickness.get(),
                    Some(keyboard_inset.get()),
                )
            })
        };
        let cutout_radius = {
            let (frame_radius, work_area) = (frame_radius.clone(), work_area.clone());
            Memo::new(move || profile::cutout_radius(frame_radius.get(), &work_area.get()))
        };
        let drawer_at = |progress: f64| {
            let (screen, bands, dock_edge, dock_thickness, metrics, keyboard_inset) = (
                screen.clone(),
                bands.clone(),
                dock_edge.clone(),
                dock_thickness.clone(),
                metrics.clone(),
                keyboard_inset.clone(),
            );
            move || {
                geometry_of(
                    &screen,
                    &bands,
                    &dock_edge,
                    &dock_thickness,
                    &metrics,
                    &keyboard_inset,
                    progress,
                )
            }
        };
        let drawer_area = {
            let geometry = drawer_at(1.0);
            Memo::new(move || geometry().drawer)
        };
        let drawer_travel = {
            let geometry = drawer_at(0.0);
            Memo::new(move || geometry().travel)
        };
        let profile = Rc::new(ScreenProfile {
            screen,
            ipc,
            display_override,
            metrics,
            layout,
            px_per_dp,
            phone_sized,
            large_screen,
            touch_first,
            panel_height,
            dock_thickness,
            dock_band,
            dock_icon_size,
            dock_spacing,
            frame_thickness,
            decoration_radius,
            rounding: shell.window_decoration.rounding.clone(),
            frame_radius,
            dock_edge,
            dock_vertical,
            top_band,
            bottom_band,
            left_band,
            right_band,
            bands,
            keyboard_inset,
            dock_gives_way,
            bottom_inset,
            keyboard_rect,
            work_area,
            dock_rect,
            cutout_radius,
            drawer_area,
            drawer_travel,
            _subscriptions: RefCell::new(Vec::new()),
        });
        // onWidthChanged, onHeightChanged: Hyprland.refreshMonitors(), updateDockEdge().
        let mut subscriptions = Vec::new();
        for size in [&profile.screen.width, &profile.screen.height] {
            let (weak, hyperwm) = (Rc::downgrade(&profile), shell.services.hyperwm.clone());
            subscriptions.push(size.on_change(move |_| {
                hyperwm.refresh_monitors();
                if let Some(profile) = weak.upgrade() {
                    profile.update_dock_edge();
                }
            }));
        }
        *profile._subscriptions.borrow_mut() = subscriptions;
        profile
    }

    /// `dp(value)`: `Profile.snap(value * pxPerDp, metrics.scale)` (tracked).
    pub fn dp(&self, value: f64) -> f64 {
        profile::snap(
            value * self.px_per_dp.get(),
            self.metrics.with(|metrics| metrics.scale),
        )
    }

    /// The corner radius of a surface whose shorter side is `shorter_side` px and whose designed radius is `own_dp` dp:
    /// HyperWM's rounding up to half the shorter side, the designed radius while the rounding is unknown (tracked;
    /// `hypertk::shape::radius`).
    pub fn radius(&self, own_dp: f64, shorter_side: f64) -> f64 {
        shape::radius(self.rounding.get(), self.dp(own_dp), shorter_side)
    }

    /// The corner radius of a surface with no size to cap by, or one whose radius is already bounded by its size (a
    /// panel, a sheet, a card): HyperWM's rounding, the designed `own_dp` while it is unknown (tracked).
    pub fn surface_radius(&self, own_dp: f64) -> f64 {
        self.radius(own_dp, f64::INFINITY)
    }

    /// The corner radius of a row in a grouped list (settings-style rows joined into one card): the outer corners of
    /// the first and last row are 20 dp, the corners the rows share 4 dp; HyperWM's rounding replaces the outer radius
    /// while it is known, and the shared corners become a quarter of it (`hypertk::shape::group_inner`, the one rule
    /// of every group; 16 gives 4, 0 is square) (tracked).
    pub fn group_radius(&self, outer: bool) -> f64 {
        if outer {
            return self.surface_radius(20.0);
        }
        let rounding = self.rounding.get();
        if shape::is_known(rounding) {
            shape::group_inner(rounding, 1.0, f64::INFINITY)
        } else {
            self.dp(4.0)
        }
    }

    /// The corner radius of a pill or capsule `height` px tall: HyperWM's rounding up to half the height, half the
    /// height while the rounding is unknown (tracked; `hypertk::shape::pill`).
    pub fn pill(&self, height: f64) -> f64 {
        shape::pill(self.rounding.get(), height)
    }

    /// The screen's diagonal in inches as the metrics know it: the display override's, else the one of the
    /// monitor's physical size, else the diagonal the metrics assume (tracked).
    pub fn diagonal_inches(&self) -> f64 {
        self.metrics.with(|metrics| metrics.diagonal)
    }

    /// Whether the monitor reports no physical size (the contract's `physical_size_mm` of (0, 0), as on nested and
    /// headless outputs), or HyperWM does not list the monitor (tracked).
    pub fn physical_size_unknown(&self) -> bool {
        self.ipc.with(|ipc| {
            ipc.as_ref().is_none_or(|monitor| {
                monitor.physical_width <= 0.0 && monitor.physical_height <= 0.0
            })
        })
    }

    /// `drawerGeometry(progress)` (tracked).
    pub fn drawer_geometry(&self, progress: f64) -> DrawerGeometry {
        geometry_of(
            &self.screen,
            &self.bands,
            &self.dock_edge,
            &self.dock_thickness,
            &self.metrics,
            &self.keyboard_inset,
            progress,
        )
    }

    /// `updateDockEdge()`.
    pub fn update_dock_edge(&self) {
        self.dock_edge.set(profile::dock_edge(
            self.screen.width.get_untracked(),
            self.screen.height.get_untracked(),
            Some(self.dock_edge.get_untracked()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use hyper_shell_logic::core::density::{self, Input};
    use hyper_shell_logic::core::profile::{self, Edge};
    use hypertk::gvariant::Variant;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::hyperwm::MonitorInfo;

    const MOUSE_AND_KEYBOARD: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
    const TOUCH_ONLY: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;

    fn shell(input: &str, displays: Option<&str>) -> crate::context::Shell {
        ShellContext::headless(HeadlessOptions {
            input: Some(input.to_owned()),
            displays: displays.map(str::to_owned),
            screen_names: vec!["A".into()],
            ..HeadlessOptions::default()
        })
    }

    fn inputs(touch: bool) -> profile::Inputs {
        profile::Inputs {
            touch,
            pointer: !touch,
            keyboard: !touch,
            tablet_mode: false,
        }
    }

    #[test]
    fn without_monitor_data_the_profile_is_p0s() {
        let shell = shell(MOUSE_AND_KEYBOARD, None);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 1280.0, 720.0, 1.0));
        // ScreenProfile.qml: modeWidth ipc?.width ?? 0, ..., scale ipc?.scale ?? devicePixelRatio, diagonal 0.
        let metrics = density::measure(&Input {
            mode_width: Some(0.0),
            mode_height: Some(0.0),
            mm_width: Some(0.0),
            mm_height: Some(0.0),
            logical_width: 1280.0,
            logical_height: 720.0,
            scale: Some(1.0),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        });
        assert_eq!(profile.metrics.get(), metrics);
        assert!(!metrics.size_known);
        let layout = profile::profile(&metrics, &inputs(false));
        assert_eq!(profile.layout.get(), layout);
        assert_eq!(profile.px_per_dp.get(), metrics.px_per_dp);
        assert_eq!(profile.panel_height.get(), layout.panel_height);
        assert_eq!(
            profile.dock_thickness.get(),
            profile::dock_strip_thickness(layout.dock_thickness, profile.frame_thickness.get())
        );
        assert_eq!(profile.dock_band.get(), profile.frame_thickness.get());
        assert_eq!(
            profile.frame_thickness.get(),
            profile::snap(layout.frame_thickness, metrics.scale)
        );
        assert_eq!(
            profile.frame_radius.get(),
            layout.frame_radius,
            "outside HyperWM"
        );
        assert_eq!(profile.dock_edge.get(), Edge::Right);
        let bands = profile::Bands {
            top: profile.frame_thickness.get().max(layout.panel_height),
            left: profile.frame_thickness.get(),
            right: profile.frame_thickness.get(),
            bottom: profile.frame_thickness.get(),
        };
        assert_eq!(profile.bands.get(), bands);
        let area = profile::work_area(
            1280.0,
            720.0,
            &bands,
            Edge::Right,
            profile.dock_thickness.get(),
            Some(0.0),
        );
        assert_eq!(profile.work_area.get(), area);
        assert_eq!(
            profile.dock_rect.get(),
            profile::dock_strip(
                1280.0,
                720.0,
                &bands,
                Edge::Right,
                profile.dock_thickness.get(),
                Some(0.0)
            )
        );
        assert_eq!(
            profile.cutout_radius.get(),
            profile::cutout_radius(layout.frame_radius, &area)
        );
        let open = profile::drawer_geometry(
            1280.0,
            720.0,
            &bands,
            Edge::Right,
            profile.dock_thickness.get(),
            1.0,
            1.0,
            Some(0.0),
        );
        assert_eq!(profile.drawer_area.get(), open.drawer);
        assert_eq!(
            profile.drawer_geometry(0.5),
            profile::drawer_geometry(
                1280.0,
                720.0,
                &bands,
                Edge::Right,
                profile.dock_thickness.get(),
                0.5,
                1.0,
                Some(0.0)
            )
        );
        assert_eq!(profile.drawer_travel.get(), open.travel);
        assert_eq!(profile.keyboard_rect.get(), Rect::new(0.0, 0.0, 0.0, 0.0));
        // dp(value): Profile.snap(value * pxPerDp, metrics.scale).
        assert_eq!(
            profile.dp(17.0),
            profile::snap(17.0 * metrics.px_per_dp, metrics.scale)
        );
    }

    #[test]
    fn the_diagonal_and_an_unknown_physical_size_are_exposed() {
        let shell = shell(TOUCH_ONLY, None);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 1280.0, 720.0, 1.0));
        // Not listed: the size is unknown.
        assert!(profile.physical_size_unknown());
        let monitor = |width: f64, height: f64| MonitorInfo {
            name: "A".into(),
            width: 1920.0,
            height: 1080.0,
            physical_width: width,
            physical_height: height,
            scale: 1.5,
        };
        shell.services.hyperwm.monitors.set(vec![monitor(0.0, 0.0)]);
        assert!(profile.physical_size_unknown());
        shell
            .services
            .hyperwm
            .monitors
            .set(vec![monitor(300.0, 170.0)]);
        assert!(!profile.physical_size_unknown());
        assert_eq!(
            profile.diagonal_inches(),
            300.0_f64.hypot(170.0) / 25.4,
            "the monitor's diagonal"
        );
        assert_eq!(profile.diagonal_inches(), profile.metrics.get().diagonal);
    }

    #[test]
    fn monitor_data_and_diagonal_overrides_reach_the_metrics() {
        let shell = shell(TOUCH_ONLY, None);
        shell.services.hyperwm.monitors.set(vec![MonitorInfo {
            name: "A".into(),
            width: 1920.0,
            height: 1080.0,
            physical_width: 300.0,
            physical_height: 170.0,
            scale: 1.5,
        }]);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 1280.0, 720.0, 2.0));
        let input = Input {
            mode_width: Some(1920.0),
            mode_height: Some(1080.0),
            mm_width: Some(300.0),
            mm_height: Some(170.0),
            logical_width: 1280.0,
            logical_height: 720.0,
            scale: Some(1.5),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        };
        assert_eq!(profile.metrics.get(), density::measure(&input));
        assert!(profile.metrics.get().size_known);
        assert_eq!(
            profile.layout.get(),
            profile::profile(&density::measure(&input), &inputs(true))
        );
        // Settings.displays, then the overrides in front of it.
        shell.settings.displays.set(BTreeMap::from([(
            "A".to_owned(),
            BTreeMap::from([("diagonal".to_owned(), Variant::Double(10.1))]),
        )]));
        assert_eq!(
            profile.metrics.get(),
            density::measure(&Input {
                diagonal: Some(10.1),
                ..input
            })
        );
        // The user's display size scales everything.
        shell.settings.display_size.set(1.15);
        assert_eq!(
            profile.metrics.get(),
            density::measure(&Input {
                diagonal: Some(10.1),
                user_scale: Some(1.15),
                ..input
            })
        );
        let overridden = shell_with_override();
        let profile = ScreenProfile::new(&overridden, ScreenInfo::fixed("A", 1280.0, 720.0, 1.0));
        assert_eq!(profile.metrics.get().diagonal, 6.1);
        assert!(profile.metrics.get().size_known);
    }

    fn shell_with_override() -> crate::context::Shell {
        let shell = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 6.1}}"#));
        shell.settings.displays.set(BTreeMap::from([(
            "A".to_owned(),
            BTreeMap::from([("diagonal".to_owned(), Variant::Double(27.0))]),
        )]));
        shell
    }

    #[test]
    fn frame_scale_and_hyperwm_corners_shape_the_frame() {
        let shell = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 13.3}}"#));
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 1280.0, 800.0, 1.0));
        let layout = profile.layout.get();
        let scale = profile.metrics.get().scale;
        shell.settings.frame_scale.set(0.5);
        assert_eq!(
            profile.frame_thickness.get(),
            profile::snap(layout.frame_thickness * 0.5, scale)
        );
        // Outside HyperWM (every value -1): the frame's own rounding.
        assert_eq!(profile.decoration_radius.get(), -1.0);
        assert_eq!(profile.frame_radius.get(), layout.frame_radius);
        // Rounded windows: concentric with them (rounding + border + gaps), snapped to the screen's pixels.
        shell.window_decoration.rounding.set(10.0);
        shell.window_decoration.border_size.set(2.0);
        shell.window_decoration.gaps_out.set(5.0);
        assert_eq!(profile.decoration_radius.get(), 17.0);
        assert_eq!(profile.frame_radius.get(), profile::snap(17.0, scale));
        // The rule: rounding + gaps_out + border_size; with no border it is rounding + gaps_out.
        shell.window_decoration.border_size.set(0.0);
        assert_eq!(profile.decoration_radius.get(), 15.0);
        shell.window_decoration.border_size.set(2.0);
        // Square windows: concentric with them, so square corners plus the border and the gaps.
        shell.window_decoration.rounding.set(0.0);
        assert_eq!(profile.decoration_radius.get(), 7.0);
        assert_eq!(profile.frame_radius.get(), profile::snap(7.0, scale));
        // Square windows with wide gaps.
        shell.window_decoration.gaps_out.set(40.0);
        assert_eq!(profile.frame_radius.get(), profile::snap(42.0, scale));
    }

    // HyperWM's settings write hyperwm.lua and it reloads: the cutout's corners follow the new rounding and gaps at
    // once, without a restart, in the frame's radius, the cutout's and the radius the compositor is told.
    #[test]
    fn a_configuration_reload_with_a_new_rounding_changes_the_cutout_radius() {
        use crate::core::window_decoration::{
            BORDER_SIZE_OPTION, GAPS_OUT_OPTION, ROUNDING_OPTION, WindowDecoration,
        };
        use crate::embedded::host_calls::testing;
        use crate::services::hyperwm::HyperwmState;
        use hypertk::embedded::contract::Event as EmbedEvent;
        use hypertk::embedded::contract::options::{Gaps, OptionValue};

        let shell = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 13.3}}"#));
        // The shell's decoration follows an embedded one, which re-reads on a reload as it does inside HyperWM.
        let (host, compositor) = testing::compositor(vec![testing::output(1, "DP-1", false)]);
        let set = |rounding: i64, border: i64, gaps: i64| {
            let mut options = host.options.borrow_mut();
            options.insert(ROUNDING_OPTION.to_owned(), OptionValue::Int(rounding));
            options.insert(BORDER_SIZE_OPTION.to_owned(), OptionValue::Int(border));
            options.insert(
                GAPS_OUT_OPTION.to_owned(),
                OptionValue::Gaps(Gaps::uniform(gaps)),
            );
        };
        set(10, 2, 5);
        let hyperwm = HyperwmState::embedded(compositor.clone());
        let decoration = WindowDecoration::new(&hyperwm);
        for (own, followed) in [
            (&shell.window_decoration.rounding, &decoration.rounding),
            (
                &shell.window_decoration.border_size,
                &decoration.border_size,
            ),
            (&shell.window_decoration.gaps_out, &decoration.gaps_out),
        ] {
            let followed = followed.clone();
            own.bind(move || followed.get());
        }
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 1280.0, 800.0, 1.0));
        let scale = profile.metrics.get().scale;
        assert_eq!(profile.decoration_radius.get(), 17.0);
        assert_eq!(profile.cutout_radius.get(), profile::snap(17.0, scale));
        // A new rounding and a new gap in the settings, then HyperWM's reload.
        set(24, 2, 8);
        assert_eq!(profile.cutout_radius.get(), profile::snap(17.0, scale));
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert_eq!(profile.decoration_radius.get(), 34.0);
        assert_eq!(profile.frame_radius.get(), profile::snap(34.0, scale));
        assert_eq!(profile.cutout_radius.get(), profile::snap(34.0, scale));
        // And back.
        set(0, 0, 0);
        compositor.handle_event(&EmbedEvent::ConfigReloaded);
        assert_eq!(profile.decoration_radius.get(), 0.0);
    }

    #[test]
    fn a_phone_sized_screen_leaves_the_gaps_out_of_its_corners() {
        let shell = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 6.1}}"#));
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 400.0, 860.0, 3.0));
        assert!(profile.phone_sized.get());
        let layout = profile.layout.get();
        let scale = profile.metrics.get().scale;
        shell.window_decoration.rounding.set(10.0);
        shell.window_decoration.border_size.set(2.0);
        shell.window_decoration.gaps_out.set(5.0);
        // The phone layout's output overrides take HyperWM's gaps away on this screen (`phoneSized ? 0 : gapsOut`):
        // rounding + border only.
        assert_eq!(profile.decoration_radius.get(), 12.0);
        assert_eq!(profile.frame_radius.get(), profile::snap(12.0, scale));
        // Square windows and no gaps: the border only.
        shell.window_decoration.rounding.set(0.0);
        shell.window_decoration.gaps_out.set(0.0);
        assert_eq!(profile.decoration_radius.get(), 2.0);
        assert_eq!(profile.frame_radius.get(), profile::snap(2.0, scale));
        // Outside HyperWM the frame keeps its own rounding.
        shell.window_decoration.rounding.set(-1.0);
        assert_eq!(profile.frame_radius.get(), layout.frame_radius);
        // A larger screen keeps HyperWM's gaps in its corners: rounding + border + gaps.
        let tablet = shell_with(TOUCH_ONLY, r#"{"A": {"diagonal": 10.1}}"#);
        let profile = ScreenProfile::new(&tablet, ScreenInfo::fixed("A", 1280.0, 800.0, 1.0));
        assert!(!profile.phone_sized.get());
        tablet.window_decoration.rounding.set(10.0);
        tablet.window_decoration.border_size.set(2.0);
        tablet.window_decoration.gaps_out.set(5.0);
        assert_eq!(profile.decoration_radius.get(), 17.0);
    }

    #[test]
    fn the_rounding_is_the_one_radius_and_unknown_keeps_the_designed_ones() {
        let shell = shell(MOUSE_AND_KEYBOARD, None);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 1920.0, 1080.0, 1.0));
        // Unknown: the designed radius (in dp) and fully round pills.
        assert_eq!(profile.rounding.get(), -1.0);
        assert_eq!(profile.radius(16.0, 100.0), profile.dp(16.0));
        assert_eq!(profile.surface_radius(28.0), profile.dp(28.0));
        assert_eq!(profile.pill(40.0), 20.0);
        // Known: the rounding, up to half the shorter side.
        shell.window_decoration.rounding.set(10.0);
        assert_eq!(profile.radius(16.0, 100.0), 10.0);
        assert_eq!(profile.radius(16.0, 12.0), 6.0);
        assert_eq!(profile.surface_radius(28.0), 10.0);
        assert_eq!(profile.pill(40.0), 10.0);
        assert_eq!(profile.pill(12.0), 6.0);
        shell.window_decoration.rounding.set(0.0);
        assert_eq!(profile.pill(40.0), 0.0);
    }

    // The inner corners of a group are a quarter of the rounding (hypertk::shape::group_inner, the rule of the settings
    // window too); the outer ones are the rounding.
    #[test]
    fn the_inner_corners_of_a_group_are_a_quarter_of_the_rounding() {
        let shell = shell(MOUSE_AND_KEYBOARD, None);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 1920.0, 1080.0, 1.0));
        // Unknown: the designed 20 and 4 dp.
        assert_eq!(profile.group_radius(true), profile.dp(20.0));
        assert_eq!(profile.group_radius(false), profile.dp(4.0));
        for (rounding, outer, inner) in [(0.0, 0.0, 0.0), (16.0, 16.0, 4.0), (24.0, 24.0, 6.0)] {
            shell.window_decoration.rounding.set(rounding);
            assert_eq!(profile.group_radius(true), outer, "outer at {rounding}");
            assert_eq!(profile.group_radius(false), inner, "inner at {rounding}");
            // The shell and HyperTK are one rule.
            assert_eq!(
                profile.group_radius(false),
                hypertk::shape::group_inner(rounding, 1.0, 1000.0)
            );
            assert_eq!(
                profile.radius(16.0, 100.0),
                hypertk::shape::radius(rounding, 16.0, 100.0)
            );
            assert_eq!(profile.pill(40.0), hypertk::shape::pill(rounding, 40.0));
        }
    }

    fn shell_with(input: &str, displays: &str) -> crate::context::Shell {
        shell(input, Some(displays))
    }

    // A frameless screen gives the gesture handle a band of its own while it shows (touch first), as tall as Android's
    // gesture navigation bar; with a pointer there is no handle and no band.
    #[test]
    fn a_frameless_touch_screen_keeps_a_band_for_the_handle() {
        let touch = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 6.1}}"#));
        let profile = ScreenProfile::new(&touch, ScreenInfo::fixed("A", 400.0, 860.0, 3.0));
        assert_eq!(profile.frame_thickness.get(), 0.0);
        assert!(profile.touch_first.get());
        let navigation_bar = profile.layout.get().navigation_bar_height;
        assert_eq!(navigation_bar, profile.dp(24.0));
        assert_eq!(profile.bottom_band.get(), navigation_bar);
        assert_eq!(profile.bands.get().bottom, navigation_bar);
        assert_eq!(profile.left_band.get(), 0.0);
        assert_eq!(profile.right_band.get(), 0.0);
        // The windows end above the band and the dock on it.
        let area = profile.work_area.get();
        let bottom = 860.0 - navigation_bar - profile.dock_thickness.get();
        assert!((area.y + area.height - bottom).abs() < 1e-9, "{area:?}");
        let pointer = shell(MOUSE_AND_KEYBOARD, Some(r#"{"A": {"diagonal": 6.1}}"#));
        let profile = ScreenProfile::new(&pointer, ScreenInfo::fixed("A", 400.0, 860.0, 3.0));
        assert!(!profile.touch_first.get());
        assert_eq!(profile.bottom_band.get(), 0.0);
        // With a frame the handle sits in the frame's band.
        let framed = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 13.3}}"#));
        let profile = ScreenProfile::new(&framed, ScreenInfo::fixed("A", 1280.0, 800.0, 1.0));
        assert!(profile.frame_thickness.get() > 0.0);
        assert_eq!(profile.bottom_band.get(), profile.frame_thickness.get());
    }

    // The keyboard lies over the bottom band: the higher of the two counts.
    #[test]
    fn the_bottom_inset_is_the_band_or_the_keyboard_over_it() {
        let shell = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 6.1}}"#));
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 400.0, 860.0, 3.0));
        let band = profile.bottom_band.get();
        assert!(band > 0.0);
        assert_eq!(profile.bottom_inset.get(), band);
        shell.keyboard_state.publish_frame_inset("A", 254.0);
        assert_eq!(profile.bottom_inset.get(), 254.0);
        assert_eq!(
            profile.bottom_inset.get(),
            profile::bottom_inset(&profile.bands.get(), Some(254.0))
        );
        shell.keyboard_state.publish_frame_inset("A", band / 2.0);
        assert_eq!(profile.bottom_inset.get(), band, "never less than the band");
        shell.keyboard_state.publish_frame_inset("A", 0.0);
        assert_eq!(profile.bottom_inset.get(), band);
    }

    #[test]
    fn the_dock_edge_keeps_its_side_on_a_nearly_square_screen() {
        let shell = shell(TOUCH_ONLY, None);
        let screen = ScreenInfo::fixed("A", 700.0, 1000.0, 1.0);
        let profile = ScreenProfile::new(&shell, screen.clone());
        assert_eq!(profile.dock_edge.get(), Edge::Bottom);
        assert!(!profile.dock_vertical.get());
        // 1000 x 980 is within 5 % of square: the dock stays at the bottom.
        screen.width.set(1000.0);
        screen.height.set(980.0);
        assert_eq!(profile.dock_edge.get(), Edge::Bottom);
        screen.width.set(1400.0);
        assert_eq!(profile.dock_edge.get(), Edge::Right);
        assert!(profile.dock_vertical.get());
        screen.width.set(1000.0);
        screen.height.set(1030.0);
        assert_eq!(profile.dock_edge.get(), Edge::Right);
    }

    #[test]
    fn the_keyboard_inset_moves_the_work_area_and_a_bottom_dock_gives_way() {
        let shell = shell(TOUCH_ONLY, Some(r#"{"A": {"diagonal": 6.1}}"#));
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("A", 400.0, 860.0, 3.0));
        assert_eq!(profile.dock_edge.get(), Edge::Bottom);
        assert!(!profile.dock_gives_way.get());
        let bands = profile.bands.get();
        let thickness = profile.dock_thickness.get();
        shell.keyboard_state.publish_frame_inset("A", 300.0);
        assert_eq!(profile.keyboard_inset.get(), 300.0);
        assert!(profile.dock_gives_way.get());
        assert_eq!(
            profile.work_area.get(),
            profile::work_area(400.0, 860.0, &bands, Edge::Bottom, thickness, Some(300.0))
        );
        // The dock's strip goes below the screen; the keyboard lies over the bottom band (the gesture handle's here),
        // the bottom of the screen, and the work area ends on its top.
        assert!(bands.bottom > 0.0);
        assert_eq!(profile.dock_rect.get().y, 860.0);
        assert_eq!(
            profile.keyboard_rect.get(),
            Rect::new(0.0, 860.0 - 300.0, 400.0, 300.0)
        );
        assert_eq!(
            profile.keyboard_rect.get(),
            profile::keyboard_band(400.0, 860.0, &bands, Some(300.0))
        );
        let area = profile.work_area.get();
        assert_eq!(area.y + area.height, 860.0 - 300.0);
        assert_eq!(profile.bottom_inset.get(), 300.0);
        // A published rect wins.
        let rect = Rect::new(0.0, 500.0, 400.0, 360.0);
        shell.keyboard_state.publish_keyboard_rect("A", Some(rect));
        assert_eq!(profile.keyboard_rect.get(), rect);
    }
}
