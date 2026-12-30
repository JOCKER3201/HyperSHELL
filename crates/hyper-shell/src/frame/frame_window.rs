// Ported from hyper-shell (Apache-2.0):
//   Modules/Frame/FrameWindow.qml
// See LICENSES/Apache-2.0.txt.
//
// FrameWindow.qml follows DankMaterialShell's Modules/Frame/FrameWindow.qml, copyright (c) 2025 Avenge Media LLC, MIT
// license (LICENSES/MIT-DankMaterialShell.txt).
//
// PORT: the input region (QML `mask: Region` minus the cutouts' inner pixels) is a list of rectangles covering the
// window minus `Profile.pixelsInside` of the two cutouts; the band is a `ShaderEffect` with `shaders::FRAME_FRAG`.
// The window's content (the band, the panel, the dock and their bindings) is built on the window's content item by a
// private function, so that the tests build it headless; the layer and the input region are computed by `frame_layer`
// and `input_region`. The dock's `transform: Translate` is the item's `transform`.
//
// PORT: `WlrLayershell.layer` comes from `raise::frame_layer(up, covered)` (`frame_layer`), and while the shell is up
// the window is raised (`LayerProps::raised`: HyperWM's Raised scene layer, over every window, fullscreen ones too), so
// all apps and the shade bring the frame over a fullscreen window. When a fullscreen window covers the screen, the
// frame moves into the Bottom layer (the Desktop scene layer, under that window), where it waits as the QML does. The
// QML's remake on first cover (`remapTimer`) is not ported: HyperTK's embedded backend places the element again in its
// new scene layer when `LayerProps::layer` changes, so no remake is needed.
// PORT: the face (the band, the panel and the dock) scales about its centre (`TransformOrigin::Center`); the return
// fade's `NumberAnimation` is a `PropertyAnimation` on the window's frame clock. The QML's navigation pull over the
// bottom band has no item here: inside HyperWM a swipe from the bottom edge is the compositor's gesture (its home and
// overview). The dock's home and overview buttons call HyperWM's dispatchers (`embedded::host_calls`); headless there
// is no compositor and they do nothing but log. The side band's `TouchDragHandler` reads the dock's swipe slop through
// `Dock::swipe_slop`.
//
// Owner: shell-surfaces; next-frame-dock in fleet 3 (docs/NEXT-PORT.md).

use std::rc::Rc;

use hyper_shell_logic::core::profile::{self, DrawerGeometry, Edge};
use hyper_shell_logic::core::raise::{self, FrameLayer};
use hyper_shell_logic::geometry::Rect;
use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Size, Transform};
use hypertk::embedded::services::Compositor;
use hypertk::{
    Anchors, Anim, Animation, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions,
    Memo, Prop, PropertyAnimation, Rectangle, ShaderEffect, Subscription, TransformOrigin,
    UniformValue,
};

use crate::context::Shell;
use crate::core::item_rect;
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::{DrawerMetrics, PlayedPointer, PointerPhase};
use crate::core::theme::Theme;
use crate::dock::dock::Dock;
use crate::keyboard::keyboard_window::{HANDLE_HEIGHT_DP, HANDLE_WIDTH_DP, HANDLE_WIDTH_LARGE_DP};
use crate::panel::panel::Panel;
use crate::shaders;
use crate::widgets::keep_touch::KeepTouch;
use crate::widgets::touch_drag_handler::TouchDragHandler;

/// The frame's namespace.
pub const NAMESPACE: &str = "hyper-shell:frame";

/// The frame on one screen: one window over the whole screen (all anchors, exclusive zone -1, no keyboard, namespace
/// `hyper-shell:frame`, transparent) draws the band around it with a rounded cutout, the panel in the top band and the
/// dock on its strip; all apps comes in led by the dock (`ShellState.drawerProgress`); the shade's surface fills the
/// windows' cutout as it comes in (`ShadeControl.surface`). Only the band takes input; the whole window while it
/// carries an icon lifted from the dock. A screen with no frame (7 inches and less) has the panel's band at the top
/// and, while the gesture handle shows, the handle's band at the bottom (`ScreenProfile::bottom_band`), so that the
/// handle has its place below the windows.
///
/// While the shell is over the windows (`ShellState.desktopRaised`: a fullscreen window with all apps or the shade
/// out), the frame is raised over every window (`LayerProps::raised`, HyperWM's Raised scene layer). A window in
/// HyperWM's fullscreen mode is drawn over the frame otherwise: while one covers the screen and the shell is not up,
/// the frame waits under it in the Bottom layer (`raise::frame_layer`). Coming up, over windows fullscreen or not, the
/// frame grows from the screen's middle as it becomes opaque, and goes back the same way; over windows that are not
/// fullscreen it then fades in again in its place over them.
///
/// The on-screen keyboard in the frame is part of the bottom band, lying over the handle's band with the gesture area
/// under its keys (`ScreenProfile::bottom_inset`): the cutout ends on its top edge, and a dock at the bottom gives way
/// while it shows.
#[allow(dead_code)] // Contract members that later phases read.
pub struct FrameWindow {
    pub window: LayerWindow,
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `dockEdge`.
    pub dock_edge: Memo<Edge>,
    /// `dockRight`.
    pub dock_right: Memo<bool>,
    pub top_band: Memo<f64>,
    pub left_band: Memo<f64>,
    pub right_band: Memo<f64>,
    pub bottom_band: Memo<f64>,
    pub dock_thickness: Memo<f64>,
    pub cutout_radius: Memo<f64>,
    /// `dockRect`: published to `ShellState.setDockRect` on every change and at the start.
    pub dock_rect: Memo<Rect>,
    /// `drawerProgress`.
    pub drawer_progress: Memo<f64>,
    /// `geometry`: `profile.drawerGeometry(drawerProgress)`.
    pub geometry: Memo<DrawerGeometry>,
    /// `dockStash`: 0 at rest to 1 below the screen, with an 80 ms OutCubic Behavior (TASKBAR_STASH_DURATION_FOR_IME).
    pub dock_stash: Prop<f64>,
    /// `dockStashTravel`.
    pub dock_stash_travel: Memo<f64>,
    /// `cutout`: the windows' cutout.
    pub cutout: Memo<Rect>,
    /// `drawerCutout`: all apps' cutout (empty while it is closed).
    pub drawer_cutout: Memo<Rect>,
    /// `drawerMetrics`: published to `ShellState.setDrawerMetrics` on every change and at the start.
    pub drawer_metrics: Memo<DrawerMetrics>,
    /// `carriesIcon`.
    pub carries_icon: Memo<bool>,
    /// The panel across the whole top band.
    pub panel: Rc<Panel>,
    /// The dock, on its strip or wherever all apps has taken it.
    pub dock: Rc<Dock>,
    /// `up`: `ShellState.desktopRaised[screenName]`, the shell over the windows (from the start of its way up to the
    /// end of its way down); the window's `LayerProps::raised` follows it.
    pub up: Memo<bool>,
    /// `raiseProgress`: `ShellState.raiseProgress[screenName] ?? 0`.
    pub raise_progress: Memo<f64>,
    /// `covered`: `ShellState.coveredByFullscreen(screenName)`.
    pub covered: Memo<bool>,
    /// `growsIn`: `up`.
    pub grows_in: Memo<bool>,
    /// `returnFade`: over windows that are not fullscreen, the frame's fade back in once the shell has gone back (1 at
    /// rest).
    pub return_fade: Prop<f64>,
    content: FrameContent,
}

/// What the window draws and binds, built on its content item (`FrameContent::build`).
#[allow(dead_code)] // The shader is kept with the window.
struct FrameContent {
    dock_edge: Memo<Edge>,
    dock_right: Memo<bool>,
    top_band: Memo<f64>,
    left_band: Memo<f64>,
    right_band: Memo<f64>,
    bottom_band: Memo<f64>,
    dock_thickness: Memo<f64>,
    cutout_radius: Memo<f64>,
    dock_rect: Memo<Rect>,
    drawer_progress: Memo<f64>,
    geometry: Memo<DrawerGeometry>,
    dock_stash: Prop<f64>,
    dock_stash_travel: Memo<f64>,
    cutout: Memo<Rect>,
    drawer_cutout: Memo<Rect>,
    drawer_metrics: Memo<DrawerMetrics>,
    carries_icon: Memo<bool>,
    /// The window's whole input region.
    input_region: Memo<Vec<Rect>>,
    /// The top bar shows alone (`ShellState::transient_bars`).
    bar_only: Memo<bool>,
    /// The band's colour behind the panel while the bar shows alone.
    bar_background: Rectangle,
    /// The window's layer.
    layer: Memo<Layer>,
    up: Memo<bool>,
    raise_progress: Memo<f64>,
    covered: Memo<bool>,
    grows_in: Memo<bool>,
    return_fade: Prop<f64>,
    /// `returnAnimation`: `returnFade` to 1 in `raise::RETURN_MS`, OutCubic.
    return_animation: PropertyAnimation<f64>,
    /// The band, the panel and the dock, which grow in and fade in with the desktop.
    face: Item,
    shader: ShaderEffect,
    panel: Rc<Panel>,
    dock: Rc<Dock>,
    /// The gesture handle in the middle of the bottom band (`shows_handle`).
    handle: Rectangle,
    /// The handle shows: HyperWM's gesture navigation from the bottom edge works on this screen and no fullscreen
    /// window covers it.
    shows_handle: Memo<bool>,
    /// The band beyond a dock on a side edge.
    side_band: Item,
    side_drag: Rc<TouchDragHandler>,
    /// A finger resting on the panel, the dock or the band before it drags keeps its touch.
    keep_touch: KeepTouch,
    _subscriptions: Vec<Subscription>,
}

/// `vec4(color.r, color.g, color.b, color.a)`, the straight colour.
fn vec(color: Color) -> UniformValue {
    UniformValue::Color(color)
}

/// `Qt.vector4d(x, y, x + width, y + height)`: a rect's edges.
fn edges(rect: &Rect) -> UniformValue {
    UniformValue::Vec4([
        rect.x as f32,
        rect.y as f32,
        (rect.x + rect.width) as f32,
        (rect.y + rect.height) as f32,
    ])
}

/// The frame's layer (`raise::frame_layer`): the overlay layer while the shell is over the windows (where the raised
/// prop puts it over every window anyway); under a fullscreen window in the Bottom layer; else over the windows (the Top
/// layer).
pub fn frame_layer(up: bool, covered: bool) -> Layer {
    match raise::frame_layer(up, covered) {
        FrameLayer::Overlay => Layer::Overlay,
        FrameLayer::Bottom => Layer::Bottom,
        FrameLayer::Top => Layer::Top,
    }
}

impl FrameContent {
    /// The content on `root`; the dock's home and overview buttons call `compositor`'s dispatchers (`None`: headless,
    /// they only log).
    fn build(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        root: &Item,
        screen_name: &str,
        compositor: Option<Compositor>,
    ) -> FrameContent {
        let theme = shell.theme.clone();
        let shell_state = shell.shell_state.clone();
        let screen = screen_name.to_owned();
        let memo_of = |f: fn(&ScreenProfile) -> f64| {
            let profile = profile.clone();
            Memo::new(move || f(&profile))
        };
        let dock_edge = {
            let profile = profile.clone();
            Memo::new(move || profile.dock_edge.get())
        };
        let dock_right = {
            let dock_edge = dock_edge.clone();
            Memo::new(move || dock_edge.get() == Edge::Right)
        };
        let top_band = memo_of(|p| p.top_band.get());
        let left_band = memo_of(|p| p.left_band.get());
        let right_band = memo_of(|p| p.right_band.get());
        let bottom_band = memo_of(|p| p.bottom_band.get());
        let dock_thickness = memo_of(|p| p.dock_thickness.get());
        let cutout_radius = memo_of(|p| p.cutout_radius.get());
        // The dock's strip, along the whole edge: where the dock rests.
        let dock_rect = {
            let profile = profile.clone();
            Memo::new(move || profile.dock_rect.get())
        };
        // How far all apps is open on this screen, and where that puts the dock and the two cutouts.
        let drawer_progress = {
            let (state, screen) = (shell_state.clone(), screen.clone());
            Memo::new(move || {
                state
                    .drawer_progress
                    .with(|progress| progress.get(&screen).copied().unwrap_or(0.0))
            })
        };
        let geometry = {
            let (profile, progress) = (profile.clone(), drawer_progress.clone());
            Memo::new(move || profile.drawer_geometry(progress.get()))
        };
        // The dock giving way to the keyboard, 0 at rest to 1 below the screen: the geometry jumps to the new place at
        // once, and the dock is drawn shifted back by what remains of the way, which runs out in
        // TASKBAR_STASH_DURATION_FOR_IME (80 ms; Launcher3 animates the stash with its default decelerating
        // interpolator).
        let dock_stash = {
            let profile = profile.clone();
            Prop::bound(move || {
                if profile.dock_gives_way.get() {
                    1.0
                } else {
                    0.0
                }
            })
        };
        dock_stash.behavior(Anim::duration_ms(80).easing(Easing::OutCubic));
        // How far the dock goes when it gives way: from its strip to below the screen, less what all apps already took
        // it.
        let dock_stash_travel = {
            let (dock_right, progress, bottom_band, thickness) = (
                dock_right.clone(),
                drawer_progress.clone(),
                bottom_band.clone(),
                dock_thickness.clone(),
            );
            Memo::new(move || {
                if dock_right.get() {
                    0.0
                } else {
                    (1.0 - progress.get()) * (bottom_band.get() + thickness.get())
                }
            })
        };
        let cutout = {
            let geometry = geometry.clone();
            Memo::new(move || geometry.get().windows)
        };
        let drawer_cutout = {
            let geometry = geometry.clone();
            Memo::new(move || geometry.get().drawer)
        };
        // The way all apps comes in here, for ShellState (its drags and motions) and the desktop (the axis it drags
        // along).
        let drawer_metrics = {
            let (profile, dock_edge) = (profile.clone(), dock_edge.clone());
            Memo::new(move || DrawerMetrics {
                edge: dock_edge.get(),
                travel: profile.drawer_travel.get(),
                px_per_dp: profile.px_per_dp.get(),
                scale: profile.metrics.with(|metrics| metrics.scale),
                large_screen: profile.large_screen.get(),
                touch_first: profile.touch_first.get(),
            })
        };
        // An icon lifted from the dock (source host "dock", not from a dock folder's panel, which the home overlay
        // shows) is carried by this window's pointer to the end of the drag: while it carries an icon the whole window
        // takes input, so that a pointer can take it over the desktop.
        let carries_icon = {
            let (drag, screen) = (shell.drag_controller.clone(), screen.clone());
            Memo::new(move || {
                use hyper_shell_logic::core::home_items::Container;
                drag.active.get()
                    && drag.screen.with(|s| *s == screen)
                    && drag.source.with(|source| {
                        source.as_ref().is_some_and(|s| {
                            s.host == Container::Dock && s.container != Container::Folder
                        })
                    })
            })
        };
        let base_region = {
            let (width, height, cutout, drawer_cutout, carries_icon) = (
                root.width.clone(),
                root.height.clone(),
                cutout.clone(),
                drawer_cutout.clone(),
                carries_icon.clone(),
            );
            Memo::new(move || {
                input_region(
                    f64::from(width.get()),
                    f64::from(height.get()),
                    &[cutout.get(), drawer_cutout.get()],
                    carries_icon.get(),
                )
            })
        };
        // The shell over the windows (ShellState.desktopRaised: from the start of its way up to the end of its way
        // down) and how far it has come; whether a fullscreen window covers the screen. The frame grows in and goes
        // back with the desktop as one shell, over windows that are fullscreen or not; over ones that are not, it
        // belongs over them, so once the shell has gone back it fades in again (returnFade). Only the frame comes up:
        // the desktop stays on the Desktop scene layer, and home is HyperWM's (it hides the windows instead).
        let up = {
            let (state, screen) = (shell_state.clone(), screen.clone());
            Memo::new(move || {
                state
                    .desktop_raised
                    .with(|raised| raised.get(&screen).copied() == Some(true))
            })
        };
        let raise_progress = {
            let (state, screen) = (shell_state.clone(), screen.clone());
            Memo::new(move || {
                state
                    .raise_progress
                    .with(|progress| progress.get(&screen).copied().unwrap_or(0.0))
            })
        };
        let covered = {
            let (state, screen) = (shell_state.clone(), screen.clone());
            Memo::new(move || state.covered_by_fullscreen(&screen))
        };
        let grows_in = {
            let up = up.clone();
            Memo::new(move || up.get())
        };
        // The top bar alone over a fullscreen window (Android's immersive mode, `ShellState::transient_bars`): the
        // frame is raised over the window with nothing but the panel, which takes input alone.
        let bar_only = {
            let (state, screen, up) = (shell_state.clone(), screen.clone(), up.clone());
            Memo::new(move || state.transient_bar(&screen) && !up.get())
        };
        let input_region = {
            let (bar_only, base_region, width, top_band) = (
                bar_only.clone(),
                base_region.clone(),
                root.width.clone(),
                top_band.clone(),
            );
            Memo::new(move || {
                if bar_only.get() {
                    vec![Rect::new(0.0, 0.0, f64::from(width.get()), top_band.get())]
                } else {
                    base_region.get()
                }
            })
        };
        let return_fade = Prop::new(1.0);
        let return_animation = PropertyAnimation::new(
            &return_fade,
            Anim::duration_ms(raise::RETURN_MS as u64).easing(Easing::OutCubic),
        );
        return_animation.set_to(1.0);
        if let Some(window) = root.window() {
            return_animation.set_clock(window.clock());
        }
        let layer = {
            let (up, covered, bar_only) = (up.clone(), covered.clone(), bar_only.clone());
            Memo::new(move || frame_layer(up.get() || bar_only.get(), covered.get()))
        };

        // The band, the panel and the dock, which grow in and fade in with the desktop over a fullscreen window.
        let face = Item::new();
        face.set_debug_name("FrameWindow.face");
        root.add_child(&face);
        face.anchors().fill(Some(root));
        face.transform_origin.set(TransformOrigin::Center);
        {
            let (grows_in, progress) = (grows_in.clone(), raise_progress.clone());
            face.scale.bind(move || {
                if grows_in.get() {
                    raise::scale_at(progress.get()) as f32
                } else {
                    1.0
                }
            });
        }
        {
            let (grows_in, progress, return_fade) = (
                grows_in.clone(),
                raise_progress.clone(),
                return_fade.clone(),
            );
            face.opacity.bind(move || {
                if grows_in.get() {
                    raise::opacity_at(progress.get()) as f32
                } else {
                    return_fade.get() as f32
                }
            });
        }

        let shader = ShaderEffect::with_shader(&shaders::FRAME_FRAG);
        face.add_child(&shader);
        shader.anchors().fill(Some(&face));
        {
            let bar_only = bar_only.clone();
            shader.visible.bind(move || !bar_only.get());
        }
        {
            let width = shader.width.clone();
            shader.bind_uniform("widthPx", move || UniformValue::Float(width.get()));
        }
        {
            let height = shader.height.clone();
            shader.bind_uniform("heightPx", move || UniformValue::Float(height.get()));
        }
        {
            let radius = cutout_radius.clone();
            shader.bind_uniform("cutoutRadius", move || {
                UniformValue::Float(radius.get() as f32)
            });
        }
        {
            let cutout = cutout.clone();
            shader.bind_uniform("cutout", move || edges(&cutout.get()));
        }
        {
            let cutout = drawer_cutout.clone();
            shader.bind_uniform("drawerCutout", move || edges(&cutout.get()));
        }
        {
            let theme = theme.clone();
            shader.bind_uniform("surfaceColor", move || vec(theme.surface_container.get()));
        }
        // All apps' surface, under its content: there from the first frame of the motion, before all apps' own window
        // shows.
        {
            let theme = theme.clone();
            shader.bind_uniform("drawerColor", move || vec(theme.surface.get()));
        }
        // The shade's surface in the windows' cutout, all apps' colour coming in with the shade (ShadeControl.surface):
        // drawn here, one surface with the band, so that no seam shows between them at any scale.
        {
            let (theme, shade, screen) =
                (theme.clone(), shell.shade_control.clone(), screen.clone());
            shader.bind_uniform("shadeColor", move || {
                let surface = theme.surface.get();
                let alpha = shade
                    .surface
                    .with(|surface| surface.get(&screen).copied().unwrap_or(0.0));
                UniformValue::Color(Color::new(
                    surface.r,
                    surface.g,
                    surface.b,
                    (f64::from(surface.a) * alpha) as f32,
                ))
            });
        }
        // Material's level 2 elevation, as in DankMaterialShell: a key shadow and a softer ambient one.
        {
            let theme = theme.clone();
            shader.bind_uniform("shadowColor", move || {
                vec(Theme::with_alpha(theme.shadow.get(), 0.25))
            });
        }
        {
            let profile = profile.clone();
            shader.bind_uniform("shadowParam", move || {
                UniformValue::Vec4([profile.dp(8.0) as f32, 0.0, 0.0, profile.dp(4.0) as f32])
            });
        }
        {
            let profile = profile.clone();
            shader.bind_uniform("ambientParam", move || {
                UniformValue::Vec4([profile.dp(14.0) as f32, 1.0, 0.125, 0.0])
            });
        }

        // The top bar alone over a fullscreen window: the band's colour behind the panel (the frame's shader is hidden).
        let bar_background = Rectangle::new();
        bar_background.set_debug_name("FrameWindow.barBackground");
        face.add_child(&bar_background);
        {
            let (width, top_band, bar_only) =
                (root.width.clone(), top_band.clone(), bar_only.clone());
            bar_background.width.bind(move || width.get());
            bar_background.height.bind(move || top_band.get() as f32);
            bar_background.visible.bind(move || bar_only.get());
        }
        {
            let theme = theme.clone();
            bar_background
                .color
                .bind(move || theme.surface_container.get());
        }
        // Across the whole top band, over the dock's strip too: its icons stand 5 px from the screen's edges.
        let panel = Panel::new(shell, profile.clone());
        face.add_child(&panel.item);
        panel.item.x.set(0.0);
        panel.item.y.set(0.0);
        {
            let width = root.width.clone();
            panel.item.width.bind(move || width.get());
        }
        {
            let top_band = top_band.clone();
            panel.item.height.bind(move || top_band.get() as f32);
        }

        // The dock, on its strip or wherever all apps has taken it.
        let dock = Dock::new(shell, profile.clone());
        face.add_child(&dock.item);
        {
            let bar_only = bar_only.clone();
            dock.item.visible.bind(move || !bar_only.get());
        }
        {
            let geometry = geometry.clone();
            dock.item.x.bind(move || geometry.get().dock.x as f32);
        }
        {
            let geometry = geometry.clone();
            dock.item.y.bind(move || geometry.get().dock.y as f32);
        }
        {
            let geometry = geometry.clone();
            dock.item
                .width
                .bind(move || geometry.get().dock.width as f32);
        }
        {
            let geometry = geometry.clone();
            dock.item
                .height
                .bind(move || geometry.get().dock.height as f32);
        }
        {
            let dock_right = dock_right.clone();
            dock.vertical.bind(move || dock_right.get());
        }
        {
            let (stash, travel, profile) = (
                dock_stash.clone(),
                dock_stash_travel.clone(),
                profile.clone(),
            );
            dock.item.transform.bind(move || {
                let gives_way = if profile.dock_gives_way.get() {
                    1.0
                } else {
                    0.0
                };
                Transform::translate(0.0, ((stash.get() - gives_way) * travel.get()) as f32)
            });
        }

        // The gesture handle (SystemUI's NavigationHandle, 108 dp by 4 dp, 220 dp wide on a large screen) where
        // HyperWM's gesture navigation from the bottom edge works: a touchscreen, the screen it is on (the built-in
        // panel, or the only screen) and `gestures:bottom_swipe_touch` on. It stands in the middle of the bottom band.
        // A fullscreen window hides it: the frame goes under such a window (the Bottom layer), and it is hidden too.
        let shows_handle = {
            let (touch, bottom_swipe, screen_names, covered, name) = (
                shell.inputs.touch.clone(),
                shell.gesture_navigation.bottom_swipe.clone(),
                shell.screen_names.clone(),
                covered.clone(),
                screen.clone(),
            );
            Memo::new(move || {
                touch.get()
                    && bottom_swipe.get()
                    && !covered.get()
                    && (profile::is_built_in_panel(&name) || screen_names.with(Vec::len) == 1)
            })
        };
        let handle = Rectangle::new();
        handle.set_debug_name("FrameWindow.handle");
        face.add_child(&handle);
        {
            let (shows_handle, bar_only) = (shows_handle.clone(), bar_only.clone());
            handle
                .visible
                .bind(move || shows_handle.get() && !bar_only.get());
        }
        {
            let profile = profile.clone();
            handle.width.bind(move || {
                profile.dp(if profile.large_screen.get() {
                    HANDLE_WIDTH_LARGE_DP
                } else {
                    HANDLE_WIDTH_DP
                }) as f32
            });
        }
        {
            let profile = profile.clone();
            handle
                .height
                .bind(move || profile.dp(HANDLE_HEIGHT_DP) as f32);
        }
        {
            let (height, profile) = (handle.height.clone(), profile.clone());
            handle
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let (width, handle_width) = (root.width.clone(), handle.width.clone());
            handle
                .x
                .bind(move || (width.get() - handle_width.get()) / 2.0);
        }
        {
            let (height, bottom_band, handle_height) = (
                root.height.clone(),
                bottom_band.clone(),
                handle.height.clone(),
            );
            handle.y.bind(move || {
                (f64::from(height.get())
                    - bottom_band.get() / 2.0
                    - f64::from(handle_height.get()) / 2.0) as f32
            });
        }
        {
            let theme = theme.clone();
            handle
                .color
                .bind(move || Theme::with_alpha(theme.surface_text.get(), 0.75));
        }

        let mut subscriptions = Vec::new();
        // A touch or the pointer on the bar keeps it; the bar goes with the fullscreen window.
        {
            let (state, screen, held) = (shell_state.clone(), screen.clone(), panel.held.clone());
            subscriptions
                .push(held.on_change(move |&held| state.hold_transient_bar(&screen, held)));
        }
        {
            let (state, screen) = (shell_state.clone(), screen.clone());
            subscriptions.push(covered.on_change(move |&covered| {
                if !covered {
                    state.hide_transient_bar(&screen);
                }
            }));
        }
        {
            let (state, screen) = (shell_state.clone(), screen.clone());
            subscriptions.push(
                dock.apps_requested
                    .connect(move |_| state.toggle_app_drawer(&screen)),
            );
        }
        // The overview and home are HyperWM's: the buttons toggle them through its dispatchers (docs/SHELL-P7.md
        // section 5), on the dock's own screen. Headless there is no compositor to ask.
        {
            let (compositor, screen) = (compositor.clone(), screen.clone());
            subscriptions.push(dock.overview_requested.connect(move |_| match &compositor {
                Some(compositor) => {
                    crate::embedded::host_calls::toggle_overview(compositor, &screen);
                }
                None => log::info!("frame: no compositor (headless): the overview is not toggled"),
            }));
        }
        {
            let screen = screen.clone();
            subscriptions.push(dock.home_requested.connect(move |_| match &compositor {
                Some(compositor) => {
                    crate::embedded::host_calls::toggle_home(compositor, &screen);
                }
                None => log::info!("frame: no compositor (headless): home is not toggled"),
            }));
        }

        // onUpChanged: going up, the return fade stops; gone back over windows that are not fullscreen, the frame
        // fades in again.
        {
            let (covered, return_fade, return_animation) = (
                covered.clone(),
                return_fade.clone(),
                return_animation.clone(),
            );
            subscriptions.push(up.on_change(move |&up| {
                if up {
                    return_animation.stop();
                    return_fade.set(1.0);
                } else if !covered.get_untracked() {
                    return_fade.set(0.0);
                    return_animation.stop();
                    return_animation.start();
                }
            }));
        }

        // A pull in from the side edge the dock stands on: the band beyond the dock is the dock's too, so that a finger
        // coming in over the edge takes all apps as a drag of the dock does (the dock moves it, Dock::pointer_press).
        let side_band = Item::new();
        side_band.set_debug_name("FrameWindow.sideBand");
        root.add_child(&side_band);
        let on_right = {
            let (geometry, width) = (geometry.clone(), root.width.clone());
            Memo::new(move || {
                let dock = geometry.get().dock;
                dock.x + dock.width / 2.0 > f64::from(width.get()) / 2.0
            })
        };
        {
            let dock_right = dock_right.clone();
            side_band.visible.bind(move || dock_right.get());
        }
        {
            let (on_right, width, right_band) =
                (on_right.clone(), root.width.clone(), right_band.clone());
            side_band.x.bind(move || {
                if on_right.get() {
                    width.get() - right_band.get() as f32
                } else {
                    0.0
                }
            });
        }
        {
            let top_band = top_band.clone();
            side_band.y.bind(move || top_band.get() as f32);
        }
        {
            let (on_right, left_band, right_band) =
                (on_right.clone(), left_band.clone(), right_band.clone());
            side_band.width.bind(move || {
                (if on_right.get() {
                    right_band.get()
                } else {
                    left_band.get()
                }) as f32
            });
        }
        {
            let (height, top_band, bottom_band) =
                (root.height.clone(), top_band.clone(), bottom_band.clone());
            side_band.height.bind(move || {
                (f64::from(height.get()) - top_band.get() - bottom_band.get()).max(0.0) as f32
            });
        }
        let side_drag = TouchDragHandler::new(&side_band, &shell.services.hyperwm);
        {
            let (carries_icon, active, lifting) = (
                carries_icon.clone(),
                side_drag.drag.active.clone(),
                side_drag.lifting.clone(),
            );
            side_drag
                .drag
                .enabled
                .bind(move || !carries_icon.get() || active.get() || lifting.get());
        }
        side_drag.drag.y_axis.update(|axis| axis.enabled = false);
        {
            let dock = Rc::downgrade(&dock);
            side_drag
                .drag
                .drag_threshold
                .bind(move || dock.upgrade().map(|dock| dock.swipe_slop().ceil() as f32));
        }
        {
            let (dock, drag) = (Rc::downgrade(&dock), Rc::downgrade(&side_drag));
            subscriptions.push(side_drag.drag.active.on_change(move |&active| {
                if let (true, Some(dock), Some(drag)) = (active, dock.upgrade(), drag.upgrade()) {
                    let press = drag.scene_press_position();
                    let at = drag.scene_position();
                    dock.pointer_press(f64::from(press.x), f64::from(press.y), now_ms());
                    dock.pointer_move(f64::from(at.x), f64::from(at.y), now_ms());
                }
            }));
        }
        {
            let (dock, drag) = (Rc::downgrade(&dock), Rc::downgrade(&side_drag));
            subscriptions.push(side_drag.drag.centroid.on_change(move |_| {
                if let (Some(dock), Some(drag)) = (dock.upgrade(), drag.upgrade())
                    && drag.drag.active.get_untracked()
                {
                    let at = drag.scene_position();
                    dock.pointer_move(f64::from(at.x), f64::from(at.y), now_ms());
                }
            }));
        }
        {
            let (dock, drag) = (Rc::downgrade(&dock), Rc::downgrade(&side_drag));
            subscriptions.push(side_drag.lifted.connect(move |_| {
                if let (Some(dock), Some(drag)) = (dock.upgrade(), drag.upgrade()) {
                    let at = drag.last_scene.get_untracked();
                    dock.pointer_release(f64::from(at.x), f64::from(at.y), now_ms());
                }
            }));
        }
        {
            let dock = Rc::downgrade(&dock);
            subscriptions.push(side_drag.cancelled.connect(move |()| {
                if let Some(dock) = dock.upgrade() {
                    dock.pointer_cancel();
                }
            }));
        }
        // A finger played there by IPC (HYPER_SHELL_DEV=1, `appdrawer drag`): the same way to the dock's pull.
        {
            let (dock, screen) = (Rc::downgrade(&dock), screen.clone());
            subscriptions.push(shell_state.drawer_pointer_played.connect(
                move |played: &PlayedPointer| {
                    if played.screen != screen || played.surface != "edge" {
                        return;
                    }
                    let Some(dock) = dock.upgrade() else {
                        return;
                    };
                    match played.phase {
                        PointerPhase::Press => dock.pointer_press(played.x, played.y, now_ms()),
                        PointerPhase::Move => dock.pointer_move(played.x, played.y, now_ms()),
                        PointerPhase::Release | PointerPhase::Cancel => {
                            dock.pointer_release(played.x, played.y, now_ms());
                        }
                    }
                },
            ));
        }

        // A finger resting on the panel, the dock or the band before it drags keeps its touch (KeepTouch).
        let keep_touch = KeepTouch::new(root, &shell.services.hyperwm);

        // The modules find the dock here, to stand beside it.
        {
            let (state, screen) = (shell_state.clone(), screen.clone());
            subscriptions
                .push(dock_rect.on_change(move |rect| state.set_dock_rect(&screen, *rect)));
        }
        {
            let (state, screen) = (shell_state.clone(), screen.clone());
            subscriptions.push(
                drawer_metrics
                    .on_change(move |metrics| state.set_drawer_metrics(&screen, *metrics)),
            );
        }
        // Component.onCompleted.
        shell_state.set_dock_rect(&screen, dock_rect.get_untracked());
        shell_state.set_drawer_metrics(&screen, drawer_metrics.get_untracked());

        FrameContent {
            dock_edge,
            dock_right,
            top_band,
            left_band,
            right_band,
            bottom_band,
            dock_thickness,
            cutout_radius,
            dock_rect,
            drawer_progress,
            geometry,
            dock_stash,
            dock_stash_travel,
            cutout,
            drawer_cutout,
            drawer_metrics,
            carries_icon,
            input_region,
            bar_only,
            bar_background,
            layer,
            up,
            raise_progress,
            covered,
            grows_in,
            return_fade,
            return_animation,
            face,
            shader,
            panel,
            dock,
            handle,
            shows_handle,
            side_band,
            side_drag,
            keep_touch,
            _subscriptions: subscriptions,
        }
    }
}

impl FrameWindow {
    /// The frame of a screen.
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
    ) -> Result<Rc<FrameWindow>, hypertk::Error> {
        let screen_name = profile.screen.name.clone();
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Top,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(screen_name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.window().color().set(Color::TRANSPARENT);
        let root = window.window().content_item();
        let content = FrameContent::build(
            shell,
            &profile,
            &root,
            &screen_name,
            crate::embedded::compositor(),
        );
        {
            let layer = content.layer.clone();
            window.props().layer.bind(move || layer.get());
        }
        // Up, the frame is raised over every window (HyperWM's Raised scene layer), fullscreen ones too.
        {
            let (up, bar_only) = (content.up.clone(), content.bar_only.clone());
            window
                .props()
                .raised
                .bind(move || up.get() || bar_only.get());
        }
        {
            let region = content.input_region.clone();
            window
                .window()
                .input_region()
                .bind(move || Some(region.get().iter().map(item_rect).collect()));
        }
        Ok(Rc::new(FrameWindow {
            window,
            profile,
            screen_name,
            dock_edge: content.dock_edge.clone(),
            dock_right: content.dock_right.clone(),
            top_band: content.top_band.clone(),
            left_band: content.left_band.clone(),
            right_band: content.right_band.clone(),
            bottom_band: content.bottom_band.clone(),
            dock_thickness: content.dock_thickness.clone(),
            cutout_radius: content.cutout_radius.clone(),
            dock_rect: content.dock_rect.clone(),
            drawer_progress: content.drawer_progress.clone(),
            geometry: content.geometry.clone(),
            dock_stash: content.dock_stash.clone(),
            dock_stash_travel: content.dock_stash_travel.clone(),
            cutout: content.cutout.clone(),
            drawer_cutout: content.drawer_cutout.clone(),
            drawer_metrics: content.drawer_metrics.clone(),
            carries_icon: content.carries_icon.clone(),
            panel: content.panel.clone(),
            dock: content.dock.clone(),
            up: content.up.clone(),
            raise_progress: content.raise_progress.clone(),
            covered: content.covered.clone(),
            grows_in: content.grows_in.clone(),
            return_fade: content.return_fade.clone(),
            content,
        }))
    }

    pub fn close(&self) {
        self.window.close();
    }
}

/// The input region: the window's rectangle minus `Profile.pixelsInside` of each cutout (an empty cutout subtracts
/// nothing), as disjoint rectangles; the whole window while `carries_icon`.
pub fn input_region(width: f64, height: f64, cutouts: &[Rect], carries_icon: bool) -> Vec<Rect> {
    let mut region = vec![Rect::new(0.0, 0.0, width, height)];
    if carries_icon {
        return region;
    }
    for cutout in cutouts {
        let hole = profile::pixels_inside(cutout);
        if hole.width <= 0.0 || hole.height <= 0.0 {
            continue;
        }
        region = region
            .into_iter()
            .flat_map(|rect| subtract(&rect, &hole))
            .collect();
    }
    region
}

/// `rect` minus `hole`: up to four disjoint rectangles (the bands above and below the hole across the whole rect, then
/// the parts left and right of it).
fn subtract(rect: &Rect, hole: &Rect) -> Vec<Rect> {
    let (left, top) = (rect.x, rect.y);
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    let hole_left = hole.x.max(left);
    let hole_top = hole.y.max(top);
    let hole_right = (hole.x + hole.width).min(right);
    let hole_bottom = (hole.y + hole.height).min(bottom);
    if hole_left >= hole_right || hole_top >= hole_bottom {
        return vec![*rect];
    }
    let mut parts = Vec::with_capacity(4);
    if hole_top > top {
        parts.push(Rect::new(left, top, rect.width, hole_top - top));
    }
    if hole_bottom < bottom {
        parts.push(Rect::new(
            left,
            hole_bottom,
            rect.width,
            bottom - hole_bottom,
        ));
    }
    if hole_left > left {
        parts.push(Rect::new(
            left,
            hole_top,
            hole_left - left,
            hole_bottom - hole_top,
        ));
    }
    if hole_right < right {
        parts.push(Rect::new(
            hole_right,
            hole_top,
            right - hole_right,
            hole_bottom - hole_top,
        ));
    }
    parts
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::core::drag_targets::Source;
    use hyper_shell_logic::core::home_items::Container;
    use hypertk::testing::HeadlessWindow;

    use hypertk::core::geom::Point;
    use hypertk::input::{DeviceClass, MotionAction};

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::drag_controller::DragPhase;
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn area(rects: &[Rect]) -> f64 {
        rects.iter().map(|r| r.width * r.height).sum()
    }

    fn overlaps(a: &Rect, b: &Rect) -> bool {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    }

    #[test]
    fn input_region_rectangles() {
        // The band around a cutout with fractional edges: its partly covered pixels are the band's.
        let cutout = Rect::new(10.4, 30.5, 1199.2, 659.0);
        let region = input_region(
            1280.0,
            720.0,
            &[cutout, Rect::new(0.0, 0.0, 0.0, 0.0)],
            false,
        );
        let hole = Rect::new(11.0, 31.0, 1198.0, 658.0);
        assert_eq!(
            region,
            vec![
                Rect::new(0.0, 0.0, 1280.0, 31.0),
                Rect::new(0.0, 689.0, 1280.0, 31.0),
                Rect::new(0.0, 31.0, 11.0, 658.0),
                Rect::new(1209.0, 31.0, 71.0, 658.0),
            ]
        );
        assert_eq!(area(&region), 1280.0 * 720.0 - hole.width * hole.height);
        for (i, a) in region.iter().enumerate() {
            assert!(!overlaps(a, &hole));
            for b in &region[i + 1..] {
                assert!(!overlaps(a, b));
            }
        }
        // Two cutouts (all apps half open): both holes, disjoint pieces.
        let windows = Rect::new(8.0, 24.0, 600.0, 688.0);
        let drawer = Rect::new(664.0, 24.0, 608.0, 688.0);
        let region = input_region(1280.0, 720.0, &[windows, drawer], false);
        assert_eq!(
            area(&region),
            1280.0 * 720.0 - 600.0 * 688.0 - 608.0 * 688.0
        );
        for (i, a) in region.iter().enumerate() {
            assert!(!overlaps(a, &windows) && !overlaps(a, &drawer));
            for b in &region[i + 1..] {
                assert!(!overlaps(a, b));
            }
        }
        // Carrying an icon: the whole window.
        assert_eq!(
            input_region(1280.0, 720.0, &[windows, drawer], true),
            vec![Rect::new(0.0, 0.0, 1280.0, 720.0)]
        );
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        content: FrameContent,
    }

    fn fixture() -> Fixture {
        fixture_of(1280.0, 720.0)
    }

    fn fixture_of(width: f64, height: f64) -> Fixture {
        fixture_on(width, height, None)
    }

    /// The content of a `width` × `height` screen's frame whose buttons call `compositor`'s dispatchers.
    fn fixture_on(width: f64, height: f64, compositor: Option<Compositor>) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", width, height, 1.0));
        let window =
            HeadlessWindow::new(hypertk::core::geom::Size::new(width as f32, height as f32));
        let content = FrameContent::build(
            &shell,
            &profile,
            &window.content_item(),
            "HEADLESS-1",
            compositor,
        );
        window.frame(ms(1000));
        Fixture {
            shell,
            profile,
            window,
            content,
        }
    }

    #[test]
    fn the_transient_top_bar_shows_the_panel_alone_and_takes_input_alone() {
        let f = fixture();
        let state = &f.shell.shell_state;
        let content = &f.content;
        assert!(!content.bar_only.get());
        let whole = content.input_region.get();
        state.show_transient_bar("HEADLESS-1");
        f.window.frame(ms(1100));
        assert!(content.bar_only.get());
        // Over every window, with the panel only: no band, no dock, no handle; its input is the bar's.
        assert_eq!(content.layer.get(), Layer::Overlay);
        assert!(!content.dock.item.visible.get());
        assert!(content.bar_background.visible.get());
        assert_eq!(
            content.input_region.get(),
            vec![Rect::new(
                0.0,
                0.0,
                f64::from(content.panel.item.width.get()),
                content.top_band.get()
            )]
        );
        // It goes again, and the frame is what it was.
        state.hide_transient_bar("HEADLESS-1");
        f.window.frame(ms(1200));
        assert!(!content.bar_only.get());
        assert!(content.dock.item.visible.get());
        assert!(!content.bar_background.visible.get());
        assert_eq!(content.input_region.get(), whole);
        // The shell coming up whole (the shade over the fullscreen window) is not a bar.
        state.show_transient_bar("HEADLESS-1");
        state.desktop_raised.set(std::collections::BTreeMap::from([(
            "HEADLESS-1".to_owned(),
            true,
        )]));
        assert!(!content.bar_only.get());
    }

    #[test]
    fn publishes_the_dock_rect_and_drawer_metrics() {
        let f = fixture();
        let state = &f.shell.shell_state;
        assert_eq!(
            state.dock_rects.get().get("HEADLESS-1").copied(),
            Some(f.profile.dock_rect.get())
        );
        let metrics = state
            .drawer_metrics
            .get()
            .get("HEADLESS-1")
            .copied()
            .unwrap();
        assert_eq!(metrics.edge, f.profile.dock_edge.get());
        assert_eq!(metrics.travel, f.profile.drawer_travel.get());
        assert_eq!(metrics.px_per_dp, f.profile.px_per_dp.get());
        assert_eq!(metrics.touch_first, f.profile.touch_first.get());
        // Closed: the windows' cutout is the work area, all apps' is empty, the dock on its strip.
        assert_eq!(f.content.cutout.get(), f.profile.work_area.get());
        let drawer = f.content.drawer_cutout.get();
        assert!(drawer.width <= 0.0 || drawer.height <= 0.0);
        assert_eq!(f.content.geometry.get(), f.profile.drawer_geometry(0.0));
        // The panel across the top band, the dock at the geometry's place.
        assert_eq!(f.content.panel.item.width.get(), 1280.0);
        assert_eq!(
            f64::from(f.content.panel.item.height.get()),
            f.profile.top_band.get()
        );
        let dock = f.content.geometry.get().dock;
        assert_eq!(f64::from(f.content.dock.item.x.get()), dock.x);
        assert_eq!(f64::from(f.content.dock.item.width.get()), dock.width);
        // The input region leaves the windows' cutout out.
        let hole = profile::pixels_inside(&f.content.cutout.get());
        assert_eq!(
            area(&f.content.input_region.get()),
            1280.0 * 720.0 - hole.width * hole.height
        );
        // Half open: the geometry follows ShellState's progress.
        state.drawer_progress.update(|progress| {
            progress.insert("HEADLESS-1".into(), 0.5);
        });
        assert_eq!(f.content.geometry.get(), f.profile.drawer_geometry(0.5));
        assert_eq!(f.content.drawer_progress.get(), 0.5);
    }

    /// ShellState's way up or down as its frame animation publishes it.
    fn set_raise(f: &Fixture, up: bool, progress: f64) {
        let state = &f.shell.shell_state;
        state.desktop_raised.update(|raised| {
            raised.insert("HEADLESS-1".into(), up);
        });
        state.raise_progress.update(|raise| {
            raise.insert("HEADLESS-1".into(), progress);
        });
    }

    /// A window on the screen's active workspace (1) in HyperWM's internal fullscreen mode `mode` (`j/clients`
    /// `fullscreen`: 1 maximized, 2 fullscreen).
    fn set_fullscreen(f: &Fixture, mode: u8) {
        use crate::services::hyperwm::{ClientInfo, MonitorPlace};
        let hyperwm = &f.shell.services.hyperwm;
        hyperwm.monitor_places.set(vec![MonitorPlace {
            name: "HEADLESS-1".into(),
            x: 0.0,
            y: 0.0,
            active_workspace: 1,
        }]);
        hyperwm.clients.set(vec![ClientInfo {
            address: "a1".into(),
            workspace: 1,
            hidden: false,
            floating: false,
            fullscreen: mode != 0,
            focus_history_id: 0,
            at: (0.0, 0.0),
            size: (1280.0, 720.0),
            class: "org.example.Video".into(),
            title: "Video".into(),
        }]);
        hyperwm
            .fullscreen_modes
            .set(std::collections::BTreeMap::from([("a1".to_owned(), mode)]));
    }

    #[test]
    fn the_layer_follows_up_and_covered() {
        // raise.js frameLayer(up, covered): overlay while up, bottom while covered, else top.
        assert_eq!(frame_layer(false, false), Layer::Top);
        assert_eq!(frame_layer(false, true), Layer::Bottom);
        assert_eq!(frame_layer(true, false), Layer::Overlay);
        assert_eq!(frame_layer(true, true), Layer::Overlay);
        let f = fixture();
        let state = &f.shell.shell_state;
        assert_eq!(f.content.layer.get(), Layer::Top);
        // Raised over a fullscreen window: desktopRaised from the start of the way up.
        set_raise(&f, true, 0.0);
        assert!(f.content.up.get());
        assert_eq!(f.content.layer.get(), Layer::Overlay);
        set_raise(&f, false, 0.0);
        assert_eq!(f.content.layer.get(), Layer::Top);
        // A maximized window (mode 1) leaves the frame over the windows; a fullscreen one (mode 2) puts it under.
        set_fullscreen(&f, 1);
        assert!(!f.content.covered.get());
        assert_eq!(f.content.layer.get(), Layer::Top);
        set_fullscreen(&f, 2);
        assert!(f.content.covered.get());
        assert_eq!(f.content.layer.get(), Layer::Bottom);
        set_raise(&f, true, 0.5);
        assert_eq!(f.content.layer.get(), Layer::Overlay);
        set_raise(&f, false, 0.0);
        assert_eq!(f.content.layer.get(), Layer::Bottom);
        // Another screen's raise is not this one's.
        state.desktop_raised.update(|raised| {
            raised.insert("OTHER-1".into(), true);
        });
        assert_eq!(f.content.layer.get(), Layer::Bottom);
    }

    #[test]
    fn the_face_grows_in_with_the_raise_progress() {
        let f = fixture();
        let face = &f.content.face;
        assert_eq!(face.transform_origin.get(), TransformOrigin::Center);
        // The band, the panel and the dock are in the face.
        assert!(f.content.shader.item.parent().as_ref() == Some(face));
        assert!(f.content.panel.item.parent().as_ref() == Some(face));
        assert!(f.content.dock.item.parent().as_ref() == Some(face));
        assert_eq!((face.scale.get(), face.opacity.get()), (1.0, 1.0));
        // Up: raise.js scaleAt and opacityAt of the progress.
        for progress in [0.0, 0.3, 0.5, 1.0] {
            set_raise(&f, true, progress);
            assert!(f.content.grows_in.get());
            assert_eq!(face.scale.get(), raise::scale_at(progress) as f32);
            assert_eq!(face.opacity.get(), raise::opacity_at(progress) as f32);
        }
        set_raise(&f, true, 0.0);
        assert_eq!((face.scale.get(), face.opacity.get()), (0.9, 0.0));
    }

    #[test]
    fn the_frame_fades_back_in_over_windows_that_are_not_fullscreen() {
        let f = fixture();
        let face = &f.content.face;
        set_raise(&f, true, 1.0);
        f.window.frame(ms(1016));
        // Gone back over normal windows: returnFade 0, then to 1 in RETURN_MS (150 ms) OutCubic; the face shows it.
        set_raise(&f, false, 0.0);
        assert_eq!(f.content.return_fade.get(), 0.0);
        assert_eq!(face.opacity.get(), 0.0);
        assert_eq!(face.scale.get(), 1.0, "it does not grow back in");
        f.window.frame(ms(1032));
        f.window.frame(ms(1107));
        // 75 of 150 ms on OutCubic: 1 − 0.5³ = 0.875.
        assert!(
            (f.content.return_fade.get() - 0.875).abs() < 1e-3,
            "{}",
            f.content.return_fade.get()
        );
        assert_eq!(face.opacity.get(), f.content.return_fade.get() as f32);
        // Going up again stops the fade: returnFade 1 at once.
        set_raise(&f, true, 0.2);
        assert_eq!(f.content.return_fade.get(), 1.0);
        f.window.frames(ms(1123), ms(1400), ms(16));
        assert_eq!(f.content.return_fade.get(), 1.0);
        // Gone back under a fullscreen window: no fade (the frame waits under it).
        set_fullscreen(&f, 2);
        set_raise(&f, false, 0.0);
        assert_eq!(f.content.return_fade.get(), 1.0);
        assert_eq!(face.opacity.get(), 1.0);
        // The fade runs out.
        set_fullscreen(&f, 0);
        set_raise(&f, true, 1.0);
        set_raise(&f, false, 0.0);
        f.window.frames(ms(1416), ms(1700), ms(16));
        assert_eq!(f.content.return_fade.get(), 1.0);
    }

    /// A host that records the dispatchers the shell runs.
    #[derive(Default)]
    struct DispatchHost {
        dispatched: std::cell::RefCell<Vec<(String, String)>>,
    }

    impl hypertk::embedded::contract::Host for DispatchHost {
        fn dispatch(
            &self,
            dispatcher: &str,
            argument: &str,
        ) -> hypertk::embedded::contract::DispatchResult {
            self.dispatched
                .borrow_mut()
                .push((dispatcher.to_owned(), argument.to_owned()));
            Ok(hypertk::embedded::contract::DispatchOutcome::new())
        }
    }

    /// Where the dock's home button is: the slot before the items (dockModel.js slotStart(placement, -1)).
    fn home_button(f: &Fixture) -> (f64, f64) {
        // Past the dock's reorder animations (its list comes to its place in 150 ms).
        f.window.frames(ms(1016), ms(1400), ms(16));
        let dock = &f.content.dock;
        let placement = dock.placement.get();
        let along = hyper_shell_logic::dock::dock_model::slot_start(&placement, -1, 0.0)
            + placement.icon_size / 2.0;
        let across = placement.icon_size / 2.0;
        assert_eq!(dock.buttons.get(), 3, "a desktop: the three buttons");
        if placement.vertical {
            (placement.content.x + across, along)
        } else {
            (along, placement.content.y + across)
        }
    }

    #[test]
    fn the_home_button_toggles_hyperwms_home() {
        let host = Rc::new(DispatchHost::default());
        let compositor = Compositor::new(
            host.clone() as Rc<dyn hypertk::embedded::contract::Host>,
            hypertk::embedded::contract::Snapshot::default(),
        );
        let f = fixture_on(1280.0, 720.0, Some(compositor));
        let (x, y) = home_button(&f);
        f.content.dock.play_tap(x, y);
        // On the dock's own screen: HyperWM's focused output may not have followed the pointer to the dock.
        let toggle = (
            crate::embedded::host_calls::HOME_DISPATCHER.to_owned(),
            crate::embedded::host_calls::toggle_argument("HEADLESS-1"),
        );
        assert_eq!(
            *host.dispatched.borrow(),
            std::slice::from_ref(&toggle),
            "at ({x}, {y})"
        );
        // A second press toggles again: HyperWM brings the windows back.
        f.content.dock.play_tap(x, y);
        assert_eq!(*host.dispatched.borrow(), [toggle.clone(), toggle]);
        // The shell's own state is not where home lives.
        assert!(!f.shell.shell_state.is_home("HEADLESS-1"));
    }

    #[test]
    fn headless_the_home_button_asks_nothing() {
        let f = fixture();
        let (x, y) = home_button(&f);
        f.content.dock.play_tap(x, y);
        assert!(!f.shell.shell_state.is_home("HEADLESS-1"));
    }

    /// The frame window on an app of HyperTK's embedded backend registered with a host, made by the registration's
    /// start: its `LayerProps` are the ones HyperWM's scene reads.
    #[test]
    fn desktop_raised_raises_the_frame_window_over_every_window() {
        use std::cell::RefCell;

        use hypertk::embedded::contract::{Host, Shell as _};
        use hypertk::embedded::{EmbeddedOptions, EmbeddedShell, StartFn};

        type Started = Rc<RefCell<Option<(Shell, Rc<FrameWindow>)>>>;
        let slot: Started = Rc::new(RefCell::new(None));
        let start: StartFn = {
            let slot = slot.clone();
            Rc::new(move |app, _context| {
                let mut shell = ShellContext::headless(HeadlessOptions::default());
                // The only handle: the context gets the embedded app, which the headless one has not.
                Rc::get_mut(&mut shell)
                    .expect("a headless context nobody else holds")
                    .app = Some(app.clone());
                let profile =
                    ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
                let frame = FrameWindow::new(&shell, profile)?;
                *slot.borrow_mut() = Some((shell, frame));
                Ok(Box::new(()))
            })
        };
        let host = Rc::new(DispatchHost::default());
        let options = EmbeddedOptions::new("frame-test", hypertk::app::AppOptions::default());
        let mut registered = EmbeddedShell::new(options, start);
        registered.registered(
            host.clone() as Rc<dyn Host>,
            hypertk::embedded::contract::Snapshot::default(),
        );
        let (shell, frame) = slot.borrow_mut().take().expect("the shell started");
        let raised = || frame.window.props().raised.get();
        assert!(!raised(), "at rest the frame is not raised");
        // All apps or the shade over a fullscreen window: ShellState's way up raises the frame from its start ...
        shell.shell_state.desktop_raised.update(|up| {
            up.insert("HEADLESS-1".into(), true);
        });
        assert!(raised());
        // ... to the end of its way down.
        shell.shell_state.desktop_raised.update(|up| {
            up.insert("HEADLESS-1".into(), false);
        });
        assert!(!raised());
        // Another screen's raise is not this one's.
        shell.shell_state.desktop_raised.update(|up| {
            up.insert("OTHER-1".into(), true);
        });
        assert!(!raised());
        frame.close();
        drop((shell, frame));
        drop(registered);
    }

    #[test]
    fn the_side_band_and_a_played_edge_finger_drive_the_docks_pull() {
        let f = fixture();
        // 1280 × 720: the dock on the right; the band beyond it is the side band.
        assert!(f.content.dock_right.get());
        let band = &f.content.side_band;
        assert!(band.visible.get());
        let right = f.content.right_band.get();
        assert_eq!(f64::from(band.x.get()), 1280.0 - right);
        assert_eq!(f64::from(band.y.get()), f.content.top_band.get());
        assert_eq!(f64::from(band.width.get()), right);
        assert_eq!(
            f64::from(band.height.get()),
            720.0 - f.content.top_band.get() - f.content.bottom_band.get()
        );
        assert!(!f.content.side_drag.drag.y_axis.get().enabled);
        assert_eq!(
            f.content.side_drag.drag.drag_threshold.get(),
            Some(f.profile.dp(8.0).ceil() as f32)
        );
        let state = &f.shell.shell_state;
        let play = |phase, x: f64| {
            state.drawer_pointer_played.emit(PlayedPointer {
                screen: "HEADLESS-1".into(),
                surface: "edge".into(),
                phase,
                x,
                y: 400.0,
            });
        };
        play(PointerPhase::Press, 1277.0);
        play(PointerPhase::Move, 1250.0);
        play(PointerPhase::Move, 1100.0);
        assert_eq!(
            state.drawer_state("HEADLESS-1"),
            crate::core::shell_state::DrawerState::Dragging
        );
        play(PointerPhase::Release, 777.0);
        assert_ne!(
            state.drawer_state("HEADLESS-1"),
            crate::core::shell_state::DrawerState::Dragging
        );
        // A portrait screen: the dock at the bottom, no side band.
        let portrait = fixture_of(720.0, 1280.0);
        assert!(!portrait.content.side_band.visible.get());
    }

    #[test]
    fn a_finger_on_the_side_band_pulls_all_apps_and_a_cancel_settles_it() {
        let f = fixture();
        let state = &f.shell.shell_state;
        let x0 = 1280.0 - f.content.right_band.get() as f32 / 2.0;
        let touch = |action, x: f32, t: u64| {
            f.window.motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(x, 400.0),
                ms(t),
            );
        };
        touch(MotionAction::Down, x0, 2000);
        for step in 1..=8u64 {
            touch(
                MotionAction::Move,
                x0 - 30.0 * step as f32,
                2000 + 16 * step,
            );
        }
        assert!(f.content.side_drag.drag.active.get());
        assert_eq!(
            state.drawer_state("HEADLESS-1"),
            crate::core::shell_state::DrawerState::Dragging
        );
        touch(MotionAction::Cancel, x0 - 240.0, 2200);
        assert_ne!(
            state.drawer_state("HEADLESS-1"),
            crate::core::shell_state::DrawerState::Dragging
        );
        // The touch press kept the finger (KeepTouch and the drag's own press).
        assert!(
            f.shell.services.hyperwm.dispatched().iter().all(
                |dispatched| dispatched == crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH
            )
        );
        assert!(!f.shell.services.hyperwm.dispatched().is_empty());
    }

    #[test]
    fn keep_touch_is_the_last_child() {
        let f = fixture();
        let children = f.window.content_item().children();
        assert!(children.last() == Some(&f.content.keep_touch.item));
    }

    #[test]
    fn carrying_an_icon_takes_the_whole_window() {
        let f = fixture();
        let drag = &f.shell.drag_controller;
        drag.screen.set("HEADLESS-1".into());
        drag.source
            .set(Some(Source::new(Container::Dock, Container::Dock)));
        drag.phase.set(DragPhase::Dragging);
        assert!(f.content.carries_icon.get());
        assert_eq!(
            f.content.input_region.get(),
            vec![Rect::new(0.0, 0.0, 1280.0, 720.0)]
        );
        // From a dock folder's panel: the home overlay carries it.
        drag.source
            .set(Some(Source::new(Container::Folder, Container::Dock)));
        assert!(!f.content.carries_icon.get());
        drag.phase.set(DragPhase::Idle);
    }

    #[test]
    fn stash_runs_out_in_80_ms() {
        // A portrait screen: the dock at the bottom.
        let f = fixture_of(720.0, 1280.0);
        assert_eq!(f.content.dock_stash.get(), 0.0);
        assert_eq!(f.profile.dock_edge.get(), Edge::Bottom);
        // The keyboard in the frame: a bottom dock gives way (the stash goes to 1 over 80 ms, OutCubic), the
        // transform shifts it back by what remains.
        f.shell
            .keyboard_state
            .publish_frame_inset("HEADLESS-1", 300.0);
        assert!(f.profile.dock_gives_way.get());
        f.window.frame(ms(1016));
        f.window.frame(ms(1056));
        // 40 of 80 ms on OutCubic: 1 − 0.5³ = 0.875.
        assert!((f.content.dock_stash.get() - 0.875).abs() < 1e-3);
        let travel = f.content.dock_stash_travel.get();
        assert_eq!(
            travel,
            f.content.bottom_band.get() + f.content.dock_thickness.get()
        );
        let shift = f64::from(
            f.content
                .dock
                .item
                .transform
                .get()
                .map_point(hypertk::core::geom::Point::ZERO)
                .y,
        );
        assert!((shift - (0.875 - 1.0) * travel).abs() < 1e-2, "{shift}");
        f.window.frame(ms(1096));
        assert_eq!(f.content.dock_stash.get(), 1.0);
        let _ = &f.content.dock_right;
    }

    /// The frame of `screen` among `screens` on a shell with or without a touchscreen, HyperWM's bottom swipe on.
    fn handle_fixture(touch: bool, screen: &str, screens: &[&str]) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(format!(
                r#"{{"touch": {touch}, "pointer": true, "keyboard": true, "tabletMode": false}}"#
            )),
            screen_names: screens.iter().map(|name| (*name).to_owned()).collect(),
            ..HeadlessOptions::default()
        });
        shell.gesture_navigation.bottom_swipe.set(true);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(screen, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(hypertk::core::geom::Size::new(1280.0, 720.0));
        let content = FrameContent::build(&shell, &profile, &window.content_item(), screen, None);
        window.frame(ms(1000));
        Fixture {
            shell,
            profile,
            window,
            content,
        }
    }

    #[test]
    fn the_gesture_handle_shows_where_the_bottom_swipe_works() {
        // A touchscreen, the only screen, the option on: in the middle of the bottom band.
        let f = handle_fixture(true, "HEADLESS-1", &["HEADLESS-1"]);
        let handle = &f.content.handle;
        assert!(f.content.shows_handle.get());
        assert!(handle.visible.get());
        let width = f.profile.dp(if f.profile.large_screen.get() {
            HANDLE_WIDTH_LARGE_DP
        } else {
            HANDLE_WIDTH_DP
        }) as f32;
        let height = f.profile.dp(HANDLE_HEIGHT_DP) as f32;
        assert_eq!(handle.width.get(), width);
        assert_eq!(handle.height.get(), height);
        assert_eq!(handle.radius.get(), height / 2.0);
        assert_eq!(handle.x.get(), (1280.0 - width) / 2.0);
        assert_eq!(
            f64::from(handle.y.get()),
            f64::from(720.0 - height / 2.0) - f.content.bottom_band.get() / 2.0
        );
        assert_eq!(
            handle.color.get(),
            Theme::with_alpha(f.shell.theme.surface_text.get(), 0.75)
        );

        // A fullscreen window covers the screen: hidden; back when it leaves fullscreen.
        set_fullscreen(&f, 2);
        assert!(!handle.visible.get());
        set_fullscreen(&f, 0);
        assert!(handle.visible.get());

        // HyperWM's bottom swipe off: no navigation from the bottom edge, no handle.
        f.shell.gesture_navigation.bottom_swipe.set(false);
        assert!(!handle.visible.get());
    }

    #[test]
    fn the_gesture_handle_needs_a_touchscreen_on_its_screen() {
        // No touchscreen: the bottom swipe has nothing to come from.
        assert!(
            !handle_fixture(false, "HEADLESS-1", &["HEADLESS-1"])
                .content
                .handle
                .visible
                .get()
        );
        // Several screens: the built-in panel, where the touchscreen is, and not the others.
        assert!(
            handle_fixture(true, "eDP-1", &["eDP-1", "DP-3"])
                .content
                .handle
                .visible
                .get()
        );
        assert!(
            !handle_fixture(true, "DP-3", &["eDP-1", "DP-3"])
                .content
                .handle
                .visible
                .get()
        );
    }
}
