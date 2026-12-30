// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/ShadeScreen.qml
// See LICENSES/Apache-2.0.txt.
//
// The shade on one screen: one shade that holds both quick settings and the notifications, filling the screen's work
// area (the frame's bands, the panel and the dock stay visible around it). The layout follows Android 17 SystemUI's two
// ways of laying out one shade (ShadeModeInteractor.kt, ShadeScene.kt): on a screen with a smallest width of 600 dp in
// landscape the split shade, quick settings at the start and the notifications at the end, both shown at once;
// elsewhere the single shade, the first rows of tiles above the notifications (pulled further, or its handle clicked,
// it shows all of quick settings). It opens through ShellState (also from the panel: a drag or a click), follows a
// finger or a pen dragging it down from the panel or the desktop (ShadeControl), and closes by dragging it up, a click
// on its empty space, Escape or ShellState.closeAll(). It comes as Android's shade does (shadeLayout.js): its surface,
// all apps' colour, which the frame draws in its cutout, comes in until it is opaque, then its content comes down into
// place. A notification's menu and a tray item's are drawn over the shade in its own window (Widgets/ItemMenu.qml), not
// as a grabbing popup, which the compositor would dismiss as soon as another surface, the on-screen keyboard, is
// touched.
//
// Quick settings' edit mode (QsEditState) lays the shade out as Android's edit mode shows only tiles: the toolbar's
// title and Done, the tiles in their pages with the edit strip under them, and the library of tiles not placed
// (QsEditPanel) where the notifications were (split shade) or under the strip (single shade). A window-wide
// PointHandler watches every point without taking it and feeds QsEditState's press router; this screen's host tells the
// router what is under a point; a lifted tile is drawn at the finger over everything (the ghost).
//
// PORT: the window is a `LayerWindow` (overlay layer, all anchors with the work area's margins, exclusive zone -1,
// keyboard exclusive while open else none, namespace `hyper-shell:shade`, transparent), made while `shown`
// (LazyLoader); the window's content (everything inside the PanelWindow) is a private `WindowContent` on the window's
// content item, so that it also lives in a headless window for the tests. The window-wide PointHandler feeds the edit
// state's press router; the window's content is the edit state's `EditHost` while it exists. The split and single
// shades (the Loader's two Components) are private structs made again when the mode changes; the Loaders of the edit
// panel and of the empty space make and destroy their items as `editing` changes. `frameHidden` reads
// `ShellState::covered_by_fullscreen` and `desktop_raised`, as the QML does. The sheet's drag is a `TouchDragHandler`
// (widgets/touch_drag_handler.rs): `moved` is this drag's own `active_translation.y`, kept for the end; `lifted` gives
// the speed of the last moves in logical px per ms, which the decision takes in dp per second (`× 1000 / pxPerDp`);
// `cancelled` leaves the shade open. The QML's `Component.onDestruction` is `close()`. The ghost's `layer.effect:
// MultiEffect` is a `MultiEffect` wrapping the tile. The Binding of `contentHeight`/`headerHeight` keeps the last value
// once the window is gone (a destroyed Binding restores nothing).
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 4.3).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::shade::qs_edit::DragType;
use hyper_shell_logic::shade::qs_pages;
use hyper_shell_logic::shade::reveal::{self, Scroll};
use hyper_shell_logic::shade::shade_layout::{self as layout, Dimensions, Mode};
use hyper_shell_logic::shade::tiles::tile_catalog::{TileSize, TileSpec};
use hypertk::a11y::Role;
use hypertk::anim::{Easing, Interpolator, PathInterpolator};
use hypertk::core::geom::{Insets, Point, Size, Transform};
use hypertk::focus::is_press;
use hypertk::input::{Buttons, CursorShape, DeviceClass, DeviceSet, InputEvent, KeyEvent, Keysym};
use hypertk::wayland_client::Proxy;
use hypertk::{
    Anchors, Anim, Animation, BoundsBehavior, Column, Dispose, Flickable, HoverHandler, Item,
    KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, LazyLoader, Memo, MultiEffect,
    ParallelAnimation, PointHandler, Prop, PropertyAnimation, Rectangle, Scope, Screen,
    Subscription, TapHandler,
};

use crate::context::Shell;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;
use crate::shade::notifications_area::NotificationsArea;
use crate::shade::qs_edit_panel::QsEditPanel;
use crate::shade::qs_edit_state::{EditHit, EditHost, HitKind};
use crate::shade::qs_pager::QsPager;
use crate::shade::qs_tile::QsTile;
use crate::shade::qs_tile_grid::QsTileGrid;
use crate::shade::quick_settings_content::QuickSettingsContent;
use crate::shade::quick_settings_model::QuickSettingsModel;
use crate::shade::shade_toolbar::ShadeToolbar;
use crate::widgets::icon::CallLater;
use crate::widgets::item_menu::ItemMenu;
use crate::widgets::keep_touch::KeepTouch;
use crate::widgets::touch_drag_handler::TouchDragHandler;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The namespace of the shade's windows.
pub const NAMESPACE: &str = "hyper-shell:shade";

/// The ghost's scale while lifted (AOSP's dragged tile).
const GHOST_SCALE: f32 = 1.05;
/// The ghost's scale when swallowed by the trash (DMS trashSwallowScale).
const SWALLOW_SCALE: f32 = 0.6;
/// The swallow's duration, ms.
const SWALLOW_MS: u64 = 250;

/// FastOutSlowInEasing, the curve of SystemUI's transitions (`Easing.BezierSpline [0.4, 0, 0.2, 1, 1, 1]`).
fn fast_out_slow_in() -> Interpolator {
    PathInterpolator::from_qml_bezier_curve(&[0.4, 0.0, 0.2, 1.0, 1.0, 1.0])
        .map(Interpolator::from)
        .unwrap_or_else(|_| Interpolator::from(Easing::InOutCubic))
}

/// The shade on one screen (made by `Shade` for every screen).
#[allow(
    dead_code,
    reason = "members of ShadeScreen.qml's interface, read by the Shade module, the IPC and the tests"
)]
pub struct ShadeScreen {
    pub profile: Rc<ScreenProfile>,
    pub model: Rc<QuickSettingsModel>,
    /// `name`.
    pub name: String,
    /// `open`.
    pub open: Memo<bool>,
    /// `dragging`.
    pub dragging: Memo<bool>,
    /// `mode`: single or split.
    pub mode: Memo<Mode>,
    /// `split`.
    pub split: Memo<bool>,
    /// `desktop`.
    pub desktop: Memo<bool>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `landscape`.
    pub landscape: Memo<bool>,
    /// `qsExpanded`.
    pub qs_expanded: Memo<bool>,
    /// `columns`.
    pub columns: Memo<usize>,
    /// `qqsRows`.
    pub qqs_rows: Memo<usize>,
    /// `pageRows`.
    pub page_rows: Memo<usize>,
    /// `editing`.
    pub editing: Memo<bool>,
    /// `padding`.
    pub padding: Memo<f64>,
    /// `contentHeight`.
    pub content_height: Prop<f64>,
    /// `headerHeight`.
    pub header_height: Prop<f64>,
    /// `span`.
    pub span: Memo<f64>,
    /// `expansion`: 0 closed, 1 open.
    pub expansion: Prop<f64>,
    /// `shown`.
    pub shown: Memo<bool>,
    /// `frameHidden`: a fullscreen window covers the screen and the shell is not over it.
    pub frame_hidden: Memo<bool>,
    shell: Shell,
    /// `areaHeight`.
    area_height: Memo<f64>,
    /// `headerShift`.
    header_shift: Memo<f64>,
    /// `bodyShift`.
    body_shift: Memo<f64>,
    /// The window's margins: the work area's insets (`ceil`).
    margins: Memo<Insets>,
    /// The window's keyboard focus: exclusive while open.
    keyboard: Memo<KeyboardInteractivity>,
    animation: PropertyAnimation<f64>,
    window: LazyLoader<Surface>,
    scope: Scope,
    closed: Cell<bool>,
}

/// Where a shade's window lives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Host {
    /// A layer window on the screen.
    Layer,
    /// A headless window (the tests).
    #[cfg(test)]
    Headless,
}

impl ShadeScreen {
    pub fn new(
        shell: &Shell,
        screen: &Screen,
        model: &Rc<QuickSettingsModel>,
    ) -> Result<Rc<ShadeScreen>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        Ok(ShadeScreen::create(shell, profile, model, Host::Layer))
    }

    /// A shade whose window is a headless one (the tests).
    #[cfg(test)]
    pub(crate) fn new_headless(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        model: &Rc<QuickSettingsModel>,
    ) -> Rc<ShadeScreen> {
        ShadeScreen::create(shell, profile, model, Host::Headless)
    }

    fn create(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        model: &Rc<QuickSettingsModel>,
        host: Host,
    ) -> Rc<ShadeScreen> {
        let name = profile.screen.name.clone();
        let state = shell.shell_state.clone();
        let control = shell.shade_control.clone();
        let edit_state = model.edit_state.clone();
        let metrics = profile.metrics.clone();
        let open = cloned!(state, name => Memo::new(move || state.shade_screen.with(|screen| *screen == name)));
        let dragging = cloned!(control, name => Memo::new(move || control.drag_screen.with(|screen| *screen == name)));
        let mode = cloned!(metrics => Memo::new(move || {
            let metrics = metrics.get();
            layout::mode(metrics.width_dp, metrics.height_dp)
        }));
        let split = cloned!(mode => Memo::new(move || mode.get() == Mode::Split));
        let desktop = cloned!(profile => Memo::new(move || {
            layout::desktop_sizing(profile.large_screen.get(), profile.touch_first.get())
        }));
        let dims = cloned!(desktop => Memo::new(move || layout::dimensions(desktop.get())));
        let landscape = {
            let (width, height) = (profile.screen.width.clone(), profile.screen.height.clone());
            Memo::new(move || width.get() > height.get())
        };
        // In the single shade, all of quick settings in place of the first rows and the notifications. The split shade
        // has no such state: it shows all of quick settings next to the notifications.
        let qs_expanded = cloned!(split, dragging, state => Memo::new(move || {
            !split.get() && !dragging.get() && state.shade_panel.with(|panel| panel == "quickSettings")
        }));
        let columns = cloned!(mode, landscape, metrics => Memo::new(move || {
            let metrics = metrics.get();
            layout::qs_columns(mode.get(), landscape.get(), metrics.smallest_dp, metrics.width_dp)
        }));
        let qqs_rows = cloned!(landscape, metrics => Memo::new(move || {
            layout::qqs_rows(landscape.get(), metrics.get().smallest_dp)
        }));
        let page_rows = cloned!(landscape, metrics => Memo::new(move || {
            qs_pages::rows_per_page(landscape.get(), metrics.get().smallest_dp)
        }));
        let editing = cloned!(edit_state, name => Memo::new(move || {
            edit_state.editing.get() && edit_state.screen.with(|screen| *screen == name)
        }));
        let padding = cloned!(profile, mode, landscape, metrics => Memo::new(move || {
            profile.dp(layout::content_padding_dp(mode.get(), landscape.get(), metrics.get().smallest_dp))
        }));
        // The shade's size: the work area.
        let area_height = cloned!(profile => Memo::new(move || profile.work_area.get().height));
        let content_height = Prop::new(0.0);
        let header_height = Prop::new(0.0);
        let expansion = Prop::new(0.0);
        let header_shift = cloned!(expansion, header_height => Memo::new(move || {
            layout::header_shift(expansion.get(), header_height.get())
        }));
        let body_shift = cloned!(expansion, header_height => Memo::new(move || {
            layout::body_shift(expansion.get(), header_height.get())
        }));
        // How far a finger pulls the shade from closed to open: as far as its content reaches.
        let span = cloned!(content_height, area_height => Memo::new(move || {
            layout::drag_span(content_height.get(), area_height.get())
        }));
        let shown = cloned!(open, dragging, expansion => Memo::new(move || {
            open.get() || dragging.get() || expansion.get() > 0.0
        }));
        // A fullscreen window covers this screen and the shell is not over it: HyperWM draws the window over the
        // frame (a Top layer), and with the frame the shade's surface, which the shade then draws itself. The shade
        // opens over a fullscreen window only once the shell is up (ShellState.openShade), so this is for its way back.
        let frame_hidden = cloned!(state, name => Memo::new(move || {
            state.covered_by_fullscreen(&name)
                && state.desktop_raised.with(|raised| raised.get(&name).copied() != Some(true))
        }));
        let margins = {
            let (work_area, width, height) = (
                profile.work_area.clone(),
                profile.screen.width.clone(),
                profile.screen.height.clone(),
            );
            Memo::new(move || {
                let area = work_area.get();
                // The window is the work area: the frame's bands, the panel and the dock stay visible around the
                // shade, and their clicks keep working.
                Insets {
                    left: area.x.ceil() as f32,
                    top: area.y.ceil() as f32,
                    right: (width.get() - area.x - area.width).ceil() as f32,
                    bottom: (height.get() - area.y - area.height).ceil() as f32,
                }
            })
        };
        let keyboard = cloned!(open => Memo::new(move || {
            if open.get() { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None }
        }));
        let animation =
            PropertyAnimation::new(&expansion, Anim::duration_ms(0).easing(fast_out_slow_in()));

        let screen = Rc::new_cyclic(|this: &Weak<ShadeScreen>| {
            let window = {
                let (this, shell) = (this.clone(), shell.clone());
                LazyLoader::new(move || Surface::make(&shell, &this, host))
            };
            ShadeScreen {
                profile,
                model: model.clone(),
                name,
                open,
                dragging,
                mode,
                split,
                desktop,
                dims,
                landscape,
                qs_expanded,
                columns,
                qqs_rows,
                page_rows,
                editing,
                padding,
                content_height,
                header_height,
                span,
                expansion,
                shown,
                frame_hidden,
                shell: shell.clone(),
                area_height,
                header_shift,
                body_shift,
                margins,
                keyboard,
                animation,
                window,
                scope: Scope::new(),
                closed: Cell::new(false),
            }
        });
        screen.connect();
        screen
    }

    /// The handlers of the screen's own props and of ShadeControl's drag.
    fn connect(self: &Rc<Self>) {
        let control = self.shell.shade_control.clone();
        let state = self.shell.shell_state.clone();
        {
            let (control, name) = (control.clone(), self.name.clone());
            self.scope.add(self.expansion.on_change(move |&expansion| {
                control.set_surface(&name, layout::surface_alpha(expansion));
                control.set_expansion(&name, expansion);
            }));
        }
        {
            // While it is out over a fullscreen window the shell stays up under it, and goes back once it has gone
            // (ShellState.holdOverlay).
            let (state, name) = (state.clone(), self.name.clone());
            self.scope.add(self.shown.on_change(move |&shown| {
                state.hold_overlay(&name, "shade", shown);
            }));
        }
        {
            let weak = Rc::downgrade(self);
            self.scope.add(self.open.on_change(move |&open| {
                let Some(screen) = weak.upgrade() else {
                    return;
                };
                screen.settle(if open { 1.0 } else { 0.0 });
                if !open {
                    screen.shell.shade_control.details.set(String::new());
                    if screen.editing.get_untracked() {
                        screen.model.edit_state.done();
                    }
                }
            }));
        }
        // A finger or a pointer dragging the shade down from the panel on this screen.
        {
            let weak = Rc::downgrade(self);
            self.scope
                .add(control.drag_distance.on_change(move |&distance| {
                    let Some(screen) = weak.upgrade() else {
                        return;
                    };
                    if !screen.dragging.get_untracked() {
                        return;
                    }
                    screen.animation.stop();
                    screen.expansion.set(layout::expansion_for_drag(
                        distance,
                        screen.span.get_untracked(),
                    ));
                }));
        }
        {
            // The panel's drag was cancelled (Qt or the compositor took the touch): a shade being pulled open closes
            // again.
            let weak = Rc::downgrade(self);
            self.scope
                .add(control.drag_cancelled.connect(move |screen_name| {
                    let Some(screen) = weak.upgrade() else {
                        return;
                    };
                    if *screen_name == screen.name && !screen.open.get_untracked() {
                        screen.settle(0.0);
                    }
                }));
        }
        {
            let weak = Rc::downgrade(self);
            self.scope.add(
                control
                    .drag_released
                    .connect(move |(screen_name, velocity)| {
                        let Some(screen) = weak.upgrade() else {
                            return;
                        };
                        if *screen_name != screen.name {
                            return;
                        }
                        let open = screen.open.get_untracked();
                        let velocity_dp = velocity / screen.profile.px_per_dp.get_untracked();
                        if !layout::settles_open(
                            screen.expansion.get_untracked(),
                            velocity_dp,
                            true,
                        ) {
                            if !open {
                                screen.settle(0.0);
                            }
                        } else if !open {
                            // Opening settles the expansion (the open handler).
                            screen
                                .shell
                                .shell_state
                                .open_shade(&screen.name, "notifications");
                        } else {
                            screen.settle(1.0);
                        }
                    }),
            );
        }
        {
            let shown = self.shown.clone();
            self.window.active.bind(move || shown.get());
        }
    }

    /// `settle(target)`: the expansion moves to 0 or 1 (FastOutSlowIn, `shadeLayout.settleDuration`).
    pub fn settle(&self, target: f64) {
        self.animation.stop();
        self.animation.set_to(target);
        let duration = layout::settle_duration(self.expansion.get_untracked(), target);
        self.animation.set_anim(
            Anim::duration(Duration::from_secs_f64(duration / 1000.0)).easing(fast_out_slow_in()),
        );
        self.animation.start();
    }

    /// `qsContent()`: the quick settings content shown.
    pub fn qs_content(&self) -> Option<Rc<QuickSettingsContent>> {
        self.layout().map(|layout| layout.qs_content())
    }

    /// `qsPager()`.
    pub fn qs_pager(&self) -> Option<Rc<QsPager>> {
        self.qs_content().map(|content| content.pager.clone())
    }

    /// `focusItem()`: what has the keyboard focus in the window (the dev IPC's keys).
    pub fn focus_item(&self) -> Option<hypertk::Item> {
        let surface = self.window.get()?;
        let window = surface.content().content.window()?;
        window.active_focus_item()
    }

    /// `handleEscape()`: a dragged tile back, then the edit mode, then the details, then the shade; says which.
    pub fn handle_escape(&self) -> String {
        let edit_state = &self.model.edit_state;
        if self.editing.get_untracked() && edit_state.dragging.get_untracked() {
            edit_state.cancel_drag();
            return "drag cancelled".to_owned();
        }
        if self.editing.get_untracked() {
            edit_state.done();
            return "edit mode left".to_owned();
        }
        if !self.shell.shade_control.details.get_untracked().is_empty() {
            self.shell.shade_control.details.set(String::new());
            return "details closed".to_owned();
        }
        self.shell.shell_state.close_all();
        "closed".to_owned()
    }

    pub fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.animation.stop();
        self.scope.clear();
        self.window.active.set(false);
        self.shell.shade_control.set_surface(&self.name, 0.0);
        self.shell.shade_control.set_expansion(&self.name, 0.0);
        self.shell
            .shell_state
            .hold_overlay(&self.name, "shade", false);
    }

    /// The split or single shade shown (tracked).
    fn layout(&self) -> Option<Layout> {
        self.window
            .get()
            .and_then(|surface| surface.content().layout.get())
    }

    /// The window's content while the window exists.
    #[allow(
        dead_code,
        reason = "read by the tests and the Shade module's dev functions"
    )]
    pub(crate) fn window_content(&self) -> Option<Rc<WindowContent>> {
        self.window.get().map(|surface| surface.content().clone())
    }

    /// The surface of the shade window's last keyboard enter, while the window is shown (inside the compositor its
    /// played keys name it).
    pub(crate) fn keyboard_surface(&self) -> Option<Proxy> {
        self.window
            .get()
            .and_then(|surface| surface.keyboard_surface())
    }

    /// The headless window of a test's shade, while it is shown.
    #[cfg(test)]
    pub(crate) fn headless_window(&self) -> Option<Surface> {
        self.window.get()
    }

    /// The window's margins and keyboard focus as the layer surface asks for them.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn window_props(&self) -> (Insets, KeyboardInteractivity) {
        (self.margins.get(), self.keyboard.get())
    }

    /// The animation of the expansion runs.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn settling(&self) -> bool {
        self.animation.running().get()
    }

    /// `describe(item)` of Shade.qml: a tile's key, a library entry's key, else the item's accessible name.
    pub(crate) fn describe(&self, item: Option<&Item>) -> String {
        let Some(item) = item else {
            return "-".to_owned();
        };
        if let Some(key) = self.tile_key_of(item) {
            return key;
        }
        if let Some(key) = self.entry_key_of(item) {
            return key;
        }
        let name = item.accessible().name.get_untracked();
        if !name.is_empty() {
            return name;
        }
        format!("Item({})", item.id().0)
    }

    /// The tile a placed tile's item shows, with its view.
    pub(crate) fn tile_of(&self, item: &Item) -> Option<Rc<QsTile>> {
        let pager = self.qs_pager()?;
        for page in 0..pager.count.get_untracked() {
            let Some(grid) = pager.grid_at(page) else {
                continue;
            };
            let keys: Vec<String> = grid
                .tiles
                .get_untracked()
                .into_iter()
                .map(|tile| tile.key)
                .collect();
            for key in keys {
                if let Some(tile) = grid.item_for_key(&key)
                    && tile.item == *item
                {
                    return Some(tile);
                }
            }
        }
        None
    }

    fn tile_key_of(&self, item: &Item) -> Option<String> {
        self.tile_of(item)
            .and_then(|tile| tile.tile.get_untracked().map(|view| view.key))
    }

    /// The key of the library entry whose item `item` is.
    pub(crate) fn entry_key_of(&self, item: &Item) -> Option<String> {
        let panel = self.layout()?.edit_panel()?;
        let center = item.map_to_item(
            Point::new(
                item.width.get_untracked() / 2.0,
                item.height.get_untracked() / 2.0,
            ),
            None,
        );
        let entry = panel.entry_at(f64::from(center.x), f64::from(center.y))?;
        (entry.item == *item).then(|| entry.key.clone())
    }
}

impl Drop for ShadeScreen {
    fn drop(&mut self) {
        self.close();
    }
}

/// The shade's window (the LazyLoader's object): the layer window, or a test's headless window, and its content.
#[derive(Clone)]
pub(crate) struct Surface(Rc<SurfaceParts>);

struct SurfaceParts {
    window: Option<LayerWindow>,
    #[cfg(test)]
    headless: Option<hypertk::testing::HeadlessWindow>,
    content: Rc<WindowContent>,
    /// The surface of the window's last keyboard enter: inside the compositor the window has no `wl_surface`, and a
    /// played key names this one ([`played_key`]).
    keyboard_surface: Rc<RefCell<Option<Proxy>>>,
    _keyboard_enter: Option<Subscription>,
}

impl PartialEq for Surface {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Dispose for Surface {
    fn dispose(&self) {
        self.0.content.dispose();
        if let Some(window) = &self.0.window {
            window.close();
        }
    }
}

impl Surface {
    /// The window of a screen's shade with its content (the LazyLoader's component).
    fn make(shell: &Shell, screen: &Weak<ShadeScreen>, host: Host) -> Surface {
        let Some(root) = screen.upgrade() else {
            // The screen is going: an inert content on a detached item.
            return Surface(Rc::new(SurfaceParts {
                window: None,
                #[cfg(test)]
                headless: None,
                content: WindowContent::new(shell, screen.clone(), &Item::new()),
                keyboard_surface: Rc::new(RefCell::new(None)),
                _keyboard_enter: None,
            }));
        };
        match host {
            Host::Layer => {
                let made = LayerWindow::new(
                    shell.app(),
                    LayerWindowOptions {
                        layer: Layer::Overlay,
                        anchors: Anchors::ALL,
                        size: Size::new(0.0, 0.0),
                        exclusive_zone: -1,
                        margins: root.margins.get_untracked(),
                        keyboard: root.keyboard.get_untracked(),
                        namespace: NAMESPACE.to_owned(),
                        output: Some(root.name.clone()),
                        ..LayerWindowOptions::default()
                    },
                );
                match made {
                    Ok(window) => {
                        window.color().set(hypertk::core::geom::Color::TRANSPARENT);
                        let margins = root.margins.clone();
                        window.props().margins.bind(move || margins.get());
                        let keyboard = root.keyboard.clone();
                        window.props().keyboard.bind(move || keyboard.get());
                        let content =
                            WindowContent::new(shell, screen.clone(), &window.content_item());
                        let keyboard_surface: Rc<RefCell<Option<Proxy>>> =
                            Rc::new(RefCell::new(None));
                        let keyboard_enter = {
                            let keyboard_surface = keyboard_surface.clone();
                            window.window().on_input(move |_, event| match event {
                                InputEvent::KeyboardEnter { surface, .. } => {
                                    *keyboard_surface.borrow_mut() = Some(surface.clone());
                                }
                                InputEvent::KeyboardLeave { .. } => {
                                    keyboard_surface.borrow_mut().take();
                                }
                                _ => {}
                            })
                        };
                        Surface(Rc::new(SurfaceParts {
                            window: Some(window),
                            #[cfg(test)]
                            headless: None,
                            content,
                            keyboard_surface,
                            _keyboard_enter: Some(keyboard_enter),
                        }))
                    }
                    Err(error) => {
                        log::warn!("{}: {error}", root.name);
                        Surface(Rc::new(SurfaceParts {
                            window: None,
                            #[cfg(test)]
                            headless: None,
                            content: WindowContent::new(shell, screen.clone(), &Item::new()),
                            keyboard_surface: Rc::new(RefCell::new(None)),
                            _keyboard_enter: None,
                        }))
                    }
                }
            }
            #[cfg(test)]
            Host::Headless => {
                let insets = root.margins.get_untracked();
                let width =
                    (root.profile.screen.width.get_untracked() as f32 - insets.left - insets.right)
                        .max(1.0);
                let height = (root.profile.screen.height.get_untracked() as f32
                    - insets.top
                    - insets.bottom)
                    .max(1.0);
                let headless = hypertk::testing::HeadlessWindow::new(Size::new(width, height));
                let content = WindowContent::new(shell, screen.clone(), &headless.content_item());
                Surface(Rc::new(SurfaceParts {
                    window: None,
                    headless: Some(headless),
                    content,
                    keyboard_surface: Rc::new(RefCell::new(None)),
                    _keyboard_enter: None,
                }))
            }
        }
    }

    /// The surface of the window's last keyboard enter (inside the compositor), none without one.
    pub(crate) fn keyboard_surface(&self) -> Option<Proxy> {
        self.0.keyboard_surface.borrow().clone()
    }

    /// The window's content.
    pub(crate) fn content(&self) -> &Rc<WindowContent> {
        &self.0.content
    }

    /// A test's headless window.
    #[cfg(test)]
    pub(crate) fn headless(&self) -> &hypertk::testing::HeadlessWindow {
        self.0.headless.as_ref().expect("a headless shade window")
    }
}

/// The split or the single shade.
#[derive(Clone)]
enum Layout {
    Split(Rc<SplitShade>),
    Single(Rc<SingleShade>),
}

impl PartialEq for Layout {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Layout::Split(a), Layout::Split(b)) => Rc::ptr_eq(a, b),
            (Layout::Single(a), Layout::Single(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Layout {
    fn item(&self) -> &Item {
        match self {
            Layout::Split(shade) => &shade.item,
            Layout::Single(shade) => &shade.item,
        }
    }

    /// `naturalHeight`.
    fn natural_height(&self) -> Memo<f64> {
        match self {
            Layout::Split(shade) => shade.natural_height.clone(),
            Layout::Single(shade) => shade.natural_height.clone(),
        }
    }

    /// `headerHeight`.
    fn header_height(&self) -> Memo<f64> {
        match self {
            Layout::Split(shade) => shade.header_height.clone(),
            Layout::Single(shade) => shade.header_height.clone(),
        }
    }

    /// `qsContent`.
    fn qs_content(&self) -> Rc<QuickSettingsContent> {
        match self {
            Layout::Split(shade) => shade.qs.clone(),
            Layout::Single(shade) => shade.full_qs.clone(),
        }
    }

    /// `editPanel`.
    fn edit_panel(&self) -> Option<Rc<QsEditPanel>> {
        match self {
            Layout::Split(shade) => shade.panel.borrow().clone(),
            Layout::Single(shade) => shade.panel.borrow().clone(),
        }
    }

    /// The Flickable quick settings scroll in (the split shade's column, the expanded single shade's).
    fn qs_flickable(&self) -> &Flickable {
        match self {
            Layout::Split(shade) => &shade.qs_scroll,
            Layout::Single(shade) => &shade.expanded,
        }
    }

    /// The toolbar.
    fn toolbar(&self) -> Rc<ShadeToolbar> {
        match self {
            Layout::Split(shade) => shade.toolbar.clone(),
            Layout::Single(shade) => shade.toolbar.clone(),
        }
    }

    fn destroy(&self) {
        match self {
            Layout::Split(shade) => shade.destroy(),
            Layout::Single(shade) => shade.destroy(),
        }
    }
}

/// Everything inside the shade's window.
#[allow(
    dead_code,
    reason = "the children and handlers are kept with the window's content"
)]
pub(crate) struct WindowContent {
    screen: Weak<ShadeScreen>,
    shell: Shell,
    /// `content`.
    pub(crate) content: Item,
    /// The surface the shade draws itself while a fullscreen window hides the frame.
    surface_rect: Rectangle,
    /// `sheetDrag`.
    sheet: Rc<TouchDragHandler>,
    /// `sheetDrag.moved`: this drag's travel down, kept for the end (`active_translation` goes on into the next drag).
    moved: Cell<f32>,
    /// `shadeContent`: the Loader's item, holding the split or single shade.
    loader: Item,
    layout: Prop<Option<Layout>>,
    /// `itemMenu`.
    pub(crate) item_menu: Rc<ItemMenu>,
    /// `itemMenu.closedCallback`.
    menu_closed: RefCell<Option<Rc<dyn Fn()>>>,
    ghost: Ghost,
    edit_layer: Item,
    edit_pointer: PointHandler,
    keep_touch: KeepTouch,
    focus_later: CallLater,
    /// The `Qt.callLater` of a focused tile's `Reveal.reveal`.
    reveal_later: CallLater,
    /// The window's active focus item, watched for the tiles' reveal.
    focus_watch: RefCell<Option<Memo<Option<Item>>>>,
    scope: Scope,
    disposed: Cell<bool>,
}

/// The lifted tile at the finger.
#[allow(dead_code, reason = "the children are kept with the ghost")]
struct Ghost {
    item: Item,
    effect: MultiEffect,
    tile: Rc<QsTile>,
    key: Prop<String>,
    size: Prop<TileSize>,
    grab_x: Cell<f32>,
    grab_y: Cell<f32>,
    dropping: Prop<bool>,
    swallow: ParallelAnimation,
}

impl WindowContent {
    fn new(shell: &Shell, screen: Weak<ShadeScreen>, parent: &Item) -> Rc<WindowContent> {
        let theme = shell.theme.clone();
        let content = Item::new();
        parent.add_child(&content);
        content.anchors().fill(Some(parent));
        content.focus().set(true);
        let root = screen.upgrade();

        let surface_rect = Rectangle::new();
        content.add_child(&surface_rect);
        surface_rect.anchors().fill(Some(&content));
        cloned!(theme => surface_rect.color.bind(move || theme.surface.get()));

        let sheet = TouchDragHandler::new(&content, &shell.services.hyperwm);
        sheet.drag.x_axis.update(|axis| axis.enabled = false);

        let loader = Item::new();
        content.add_child(&loader);
        loader.anchors().fill(Some(&content));

        let profile = root
            .as_ref()
            .map(|root| root.profile.clone())
            .unwrap_or_else(|| ScreenProfile::new(shell, ScreenInfo::fixed("", 0.0, 0.0, 1.0)));
        let item_menu = ItemMenu::new(shell, profile.clone());
        content.add_child(&item_menu.item);

        let ghost = Ghost::new(shell, &profile, root.as_ref());
        content.add_child(&ghost.item);

        let edit_layer = Item::new();
        content.add_child(&edit_layer);
        edit_layer.anchors().fill(Some(&content));
        edit_layer.z.set(20.0);
        let edit_pointer = PointHandler::new(&edit_layer);
        edit_pointer.accepted_buttons.set(Buttons(1 | 2));

        // A finger resting before it drags or holds a slider keeps its touch (KeepTouch): the compositor's long press
        // would cancel it.
        let keep_touch = KeepTouch::new(&content, &shell.services.hyperwm);

        let window_content = Rc::new(WindowContent {
            screen,
            shell: shell.clone(),
            content,
            surface_rect,
            sheet,
            moved: Cell::new(0.0),
            loader,
            layout: Prop::new(None),
            item_menu,
            menu_closed: RefCell::new(None),
            ghost,
            edit_layer,
            edit_pointer,
            keep_touch,
            focus_later: CallLater::new(),
            reveal_later: CallLater::new(),
            focus_watch: RefCell::new(None),
            scope: Scope::new(),
            disposed: Cell::new(false),
        });
        if let Some(root) = root {
            window_content.connect(&root);
        }
        window_content
    }

    /// The bindings and handlers that need the screen.
    fn connect(self: &Rc<Self>, root: &Rc<ShadeScreen>) {
        let edit_state = root.model.edit_state.clone();
        let weak_root = Rc::downgrade(root);
        let host: Rc<dyn EditHost> = self.clone();
        edit_state.register_host(&root.name, Rc::downgrade(&host));
        drop(host);

        // The keys: the item menu first (Escape, the arrows, Enter); Escape then ends quick settings' edit mode,
        // closes the tile details, then the shade.
        {
            let weak = Rc::downgrade(self);
            let subscription = self.content.on_key(move |event| {
                let Some(content) = weak.upgrade() else {
                    return false;
                };
                if content.item_menu.handle_key(event) {
                    return true;
                }
                if event.keysym != Keysym::ESCAPE {
                    return false;
                }
                if is_press(event)
                    && let Some(root) = content.screen.upgrade()
                {
                    root.handle_escape();
                }
                true
            });
            self.scope.add(subscription);
        }

        // The surface the shade draws itself under a fullscreen window, in the frame's rounded cutout.
        {
            let frame_hidden = root.frame_hidden.clone();
            self.surface_rect.visible.bind(move || frame_hidden.get());
            let (profile, width, height) = (
                root.profile.clone(),
                self.surface_rect.width.clone(),
                self.surface_rect.height.clone(),
            );
            self.surface_rect.radius.bind(move || {
                (profile.cutout_radius.get() as f32).min(width.get().min(height.get()) / 2.0)
            });
            let expansion = root.expansion.clone();
            self.surface_rect
                .opacity
                .bind(move || layout::surface_alpha(expansion.get()) as f32);
        }

        // A finger dragging the shade up closes it, dragging the single shade down shows all of quick settings. The
        // decision takes this drag's own travel (`active_translation`, which keeps its value until the next drag
        // starts) and the speed of its last moves; a cancelled touch leaves the shade as it was when the finger went
        // down (TouchDragHandler).
        {
            let editing = root.editing.clone();
            self.sheet.drag.enabled.bind(move || !editing.get());
            let weak = Rc::downgrade(self);
            let subscription = self.sheet.drag.active.on_change(move |&active| {
                let Some(content) = weak.upgrade() else {
                    return;
                };
                if active {
                    content.moved.set(0.0);
                    if let Some(root) = content.screen.upgrade() {
                        root.animation.stop();
                    }
                }
            });
            self.scope.add(subscription);
            let weak = Rc::downgrade(self);
            let subscription = self.sheet.cancelled.connect(move |()| {
                if let Some(root) = weak.upgrade().and_then(|content| content.screen.upgrade()) {
                    root.settle(1.0);
                }
            });
            self.scope.add(subscription);
            let weak = Rc::downgrade(self);
            let subscription = self.sheet.lifted.connect(move |&(_, velocity_y)| {
                if let Some(content) = weak.upgrade() {
                    content.sheet_lifted(velocity_y);
                }
            });
            self.scope.add(subscription);
            let weak = Rc::downgrade(self);
            let subscription = self
                .sheet
                .drag
                .active_translation
                .on_change(move |translation| {
                    let Some(content) = weak.upgrade() else {
                        return;
                    };
                    if !content.sheet.drag.active.get_untracked() {
                        return;
                    }
                    content.moved.set(translation.y);
                    let Some(root) = content.screen.upgrade() else {
                        return;
                    };
                    if translation.y < 0.0 && !root.qs_expanded.get_untracked() {
                        root.expansion.set(layout::expansion_for_close(
                            f64::from(translation.y),
                            root.span.get_untracked(),
                        ));
                    }
                });
            self.scope.add(subscription);
        }

        // The Loader of the shade: the split or the single one, made again when the mode changes.
        {
            let expansion = root.expansion.clone();
            self.loader
                .opacity
                .bind(move || layout::content_alpha(expansion.get()) as f32);
            let weak = Rc::downgrade(self);
            let subscription = root.split.on_change(move |&split| {
                if let Some(content) = weak.upgrade() {
                    content.make_layout(split);
                }
            });
            self.scope.add(subscription);
            self.make_layout(root.split.get_untracked());
        }

        // A menu over the shade, next to where it was asked for (ShellState.requestItemMenu in this window's
        // coordinates); a press beside it closes it. The asker's `closed` is called once its menu has closed or
        // another has taken its place.
        {
            let weak = Rc::downgrade(self);
            let subscription = self.item_menu.closed.connect(move |()| {
                if let Some(content) = weak.upgrade() {
                    content.settle_asker();
                }
            });
            self.scope.add(subscription);
            let weak = Rc::downgrade(self);
            let name = root.name.clone();
            let subscription = self
                .shell
                .shell_state
                .item_menu_requested
                .connect(move |request| {
                    let Some(content) = weak.upgrade() else {
                        return;
                    };
                    if request.screen != name || request.source.host != "shade" {
                        return;
                    }
                    content.settle_asker();
                    content.item_menu.title.set(request.source.title.clone());
                    *content.menu_closed.borrow_mut() = request.source.closed.clone();
                    content.item_menu.open(
                        request.source.actions.clone(),
                        request.source.rect,
                        request.source.from_keyboard,
                    );
                });
            self.scope.add(subscription);
            let menu = Rc::downgrade(&self.item_menu);
            let subscription = root.open.on_change(move |&open| {
                if !open && let Some(menu) = menu.upgrade() {
                    menu.close();
                }
            });
            self.scope.add(subscription);
        }

        self.ghost.connect(self, root);

        // The edit mode's press router: watches every point of the window without taking it (a passive grab), so
        // tiles, the pager's swipe and the library's scrolling see the same points.
        {
            let editing = root.editing.clone();
            self.edit_pointer.enabled.bind(move || editing.get());
            let (edit, hyperwm) = (edit_state.clone(), self.shell.services.hyperwm.clone());
            let subscription = self.edit_pointer.pressed.connect(move |point| {
                let at = point.window_position;
                let touch = matches!(point.device, DeviceClass::TouchScreen | DeviceClass::Stylus);
                // HyperWM turns a finger resting half a second into a right click, cancelling the touch first: the
                // long press that lifts a tile and the drag after it would end there. Its `cancellongpress`
                // dispatcher keeps the touch.
                if touch {
                    hyperwm.dispatch(CANCEL_LONG_PRESS_DISPATCH);
                }
                let right = point.buttons.contains(hypertk::input::Button::Secondary);
                edit.pointer_press(f64::from(at.x), f64::from(at.y), touch, right);
            });
            self.scope.add(subscription);
            let edit = edit_state.clone();
            let subscription = self.edit_pointer.moved.connect(move |point| {
                let at = point.window_position;
                edit.pointer_move(f64::from(at.x), f64::from(at.y));
            });
            self.scope.add(subscription);
            let edit = edit_state.clone();
            let subscription = self.edit_pointer.released.connect(move |point| {
                let at = point.window_position;
                edit.pointer_release(f64::from(at.x), f64::from(at.y));
            });
            self.scope.add(subscription);
            let edit = edit_state.clone();
            let subscription = self
                .edit_pointer
                .canceled
                .connect(move |()| edit.pointer_cancel());
            self.scope.add(subscription);
        }

        // After an edit made from the keyboard the focus follows the tile (a move, a resize, an add); a finger's or a
        // pointer's edit leaves the focus where it was, in the window.
        {
            let weak = Rc::downgrade(self);
            let subscription = edit_state.focus_key_requested.connect(move |key| {
                let Some(content) = weak.upgrade() else {
                    return;
                };
                let Some(root) = weak_root.upgrade() else {
                    return;
                };
                if !root.editing.get_untracked() {
                    return;
                }
                let focused = root.focus_item();
                if focused.is_some_and(|focused| focused != content.content) {
                    let (key, weak_root) = (key.clone(), weak_root.clone());
                    content.focus_later.call(move || {
                        if let Some(pager) = weak_root.upgrade().and_then(|root| root.qs_pager()) {
                            pager.focus_key(&key);
                        }
                    });
                }
            });
            self.scope.add(subscription);
        }

        // QsTile's `onActiveFocusChanged`: a tile focused from the keyboard in quick settings that scroll (the split
        // shade's column, the expanded single shade) scrolls into view with its focus ring, once a page turned for it
        // has settled (`Qt.callLater`, then `Reveal.reveal(tile, dp(12))` if it still has the focus). The shade owns
        // the Flickable around the tiles, so it watches the window's focus for them.
        {
            let content_item = self.content.clone();
            let focus = Memo::new(move || {
                content_item
                    .window()
                    .and_then(|window| window.active_focus_item())
            });
            let weak = Rc::downgrade(self);
            let subscription = focus.on_change(move |focused| {
                if focused.is_none() {
                    return;
                }
                let Some(content) = weak.upgrade() else {
                    return;
                };
                let weak = Rc::downgrade(&content);
                content.reveal_later.call(move || {
                    if let Some(content) = weak.upgrade() {
                        content.reveal_focused_tile();
                    }
                });
            });
            self.scope.add(subscription);
            *self.focus_watch.borrow_mut() = Some(focus);
        }
    }

    /// `Reveal.reveal(tile, dp(12))` for the tile that has the focus now: the Flickable around it (`flickableOf`) is
    /// scrolled as little as it takes to show it with the margin; nothing when quick settings do not scroll.
    fn reveal_focused_tile(&self) {
        if self.disposed.get() {
            return;
        }
        let Some(root) = self.screen.upgrade() else {
            return;
        };
        hypertk::untracked(|| {
            let Some(focused) = self
                .content
                .window()
                .and_then(|window| window.active_focus_item())
            else {
                return;
            };
            if root.tile_of(&focused).is_none() {
                return;
            }
            let Some(layout) = self.layout.get() else {
                return;
            };
            let flick = layout.qs_flickable();
            let mut ancestor = focused.parent();
            while let Some(item) = &ancestor {
                if *item == flick.content_item {
                    break;
                }
                ancestor = item.parent();
            }
            if ancestor.is_none() {
                return;
            }
            let top = focused.map_to_item(Point::new(0.0, 0.0), Some(&flick.content_item));
            let mut scroll = Scroll {
                height: f64::from(flick.item.height.get()),
                content_height: f64::from(flick.content_height.get()),
                content_y: f64::from(flick.content_y.get()),
            };
            reveal::reveal(
                &mut scroll,
                f64::from(top.y),
                f64::from(focused.height.get()),
                root.profile.dp(12.0),
            );
            flick.content_y.set(scroll.content_y as f32);
        });
    }

    /// `sheetDrag.onLifted`: `velocity_y` in logical px per ms (`drawer::velocity`), which the shade's layout takes
    /// in dp per second.
    fn sheet_lifted(&self, velocity_y: f64) {
        let Some(root) = self.screen.upgrade() else {
            return;
        };
        let velocity = velocity_y * 1000.0 / root.profile.px_per_dp.get_untracked();
        let moved = f64::from(self.moved.get());
        let state = &self.shell.shell_state;
        let threshold = root.profile.dp(48.0);
        if moved > threshold && !root.split.get_untracked() && !root.qs_expanded.get_untracked() {
            state.set_shade_panel("quickSettings");
            root.settle(1.0);
        } else if moved < -threshold && root.qs_expanded.get_untracked() && velocity > -500.0 {
            state.set_shade_panel("notifications");
            root.settle(1.0);
        } else if layout::settles_open(root.expansion.get_untracked(), velocity, false) {
            root.settle(1.0);
        } else {
            state.close_all();
        }
    }

    /// The Loader's component: the split shade or the single one.
    fn make_layout(self: &Rc<Self>, split: bool) {
        let Some(root) = self.screen.upgrade() else {
            return;
        };
        if let Some(old) = self.layout.get_untracked() {
            old.destroy();
        }
        let made = if split {
            Layout::Split(SplitShade::new(&self.shell, &root))
        } else {
            Layout::Single(SingleShade::new(&self.shell, &root))
        };
        self.loader.add_child(made.item());
        made.item().anchors().fill(Some(&self.loader));
        root.content_height.bind({
            let natural = made.natural_height();
            move || natural.get()
        });
        root.header_height.bind({
            let header = made.header_height();
            move || header.get()
        });
        self.layout.set(Some(made));
    }

    /// `itemMenu.settleAsker()`.
    fn settle_asker(&self) {
        let callback = self.menu_closed.borrow_mut().take();
        if let Some(callback) = callback {
            callback();
        }
    }

    /// The window is going: the host unregistered, the handlers dropped, the bindings of the screen's heights kept
    /// at their last values.
    fn dispose(&self) {
        if self.disposed.replace(true) {
            return;
        }
        self.scope.clear();
        if let Some(root) = self.screen.upgrade() {
            root.model.edit_state.unregister_host(&root.name);
            root.content_height.set(root.content_height.get_untracked());
            root.header_height.set(root.header_height.get_untracked());
        }
        if let Some(layout) = self.layout.get_untracked() {
            layout.destroy();
        }
        self.layout.set(None);
    }

    /// The toolbar of the shade shown.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn toolbar(&self) -> Option<Rc<ShadeToolbar>> {
        self.layout.get_untracked().map(|layout| layout.toolbar())
    }

    /// The single shade's handle.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn handle_item(&self) -> Option<Item> {
        match self.layout.get_untracked()? {
            Layout::Single(shade) => Some(shade.handle.item.clone()),
            Layout::Split(_) => None,
        }
    }

    /// The empty space's items (a click there closes the shade).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn empty_space_items(&self) -> Vec<Item> {
        match self.layout.get_untracked() {
            Some(Layout::Split(shade)) => shade
                .empty
                .iter()
                .filter_map(|slot| slot.item.borrow().as_ref().map(|space| space.item.clone()))
                .collect(),
            Some(Layout::Single(shade)) => shade
                .empty
                .item
                .borrow()
                .as_ref()
                .map(|space| vec![space.item.clone()])
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }

    /// The split shade is shown.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn is_split(&self) -> Option<bool> {
        self.layout
            .get_untracked()
            .map(|layout| matches!(layout, Layout::Split(_)))
    }

    /// The ghost: (visible, key, x, y, width, height).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn ghost_state(&self) -> (bool, String, f32, f32, f32, f32) {
        let item = &self.ghost.item;
        (
            item.visible.get_untracked(),
            self.ghost.key.get_untracked(),
            item.x.get_untracked(),
            item.y.get_untracked(),
            item.width.get_untracked(),
            item.height.get_untracked(),
        )
    }
}

impl EditHost for WindowContent {
    /// `editHost.locate(x, y)`.
    fn locate(&self, x: f64, y: f64) -> EditHit {
        let mut result = EditHit {
            kind: HitKind::Other,
            target: -1,
            ..EditHit::default()
        };
        let Some(root) = self.screen.upgrade() else {
            return result;
        };
        let Some(layout) = self.layout.get_untracked() else {
            return result;
        };
        let qs = layout.qs_content();
        let pager = qs.pager.clone();
        if !root.editing.get_untracked() {
            return result;
        }
        let edit_state = &root.model.edit_state;
        let dragging = edit_state.dragging.get_untracked();
        let moving = dragging && edit_state.drag.with_untracked_kind() == Some(DragType::Move);
        let panel = layout.edit_panel();
        let over_panel = |x: f64, y: f64| {
            panel
                .as_ref()
                .is_some_and(|panel| panel.contains_scene(x, y))
        };
        let mapped = pager
            .item
            .map_from_item(Point::new(x as f32, y as f32), None);
        let (mapped_x, mapped_y) = (f64::from(mapped.x), f64::from(mapped.y));
        let width = f64::from(pager.item.width.get_untracked());
        let height = f64::from(pager.item.height.get_untracked());
        let margin = root.profile.dp(8.0);
        // While dragging, the pager reaches a little past its top and bottom, and sideways to the window's edges where
        // the library is not: a finger that carries a tile to the side of the screen, past the tiles, still turns the
        // page (Launcher3's edge scroll reaches the screen's edge).
        let reach = if dragging { margin } else { 0.0 };
        let in_band = mapped_y >= -reach && mapped_y <= height + reach;
        let sideways = dragging && in_band && !over_panel(x, y);
        let (point_x, point_y) = if sideways {
            (mapped_x.min(width - 1.0).max(0.0), mapped_y)
        } else {
            (mapped_x, mapped_y)
        };
        if point_x >= -reach && point_x <= width + reach && in_band {
            match pager.hit_at(point_x, point_y) {
                Some((key, true)) => {
                    result.kind = HitKind::Handle;
                    result.key = key;
                }
                Some((key, false)) => {
                    result.kind = HitKind::Tile;
                    if let Some(tile) = pager
                        .current_grid()
                        .and_then(|grid| grid.item_for_key(&key))
                    {
                        let at = tile.item.map_from_item(
                            Point::new(point_x as f32, point_y as f32),
                            Some(&pager.item),
                        );
                        result.grab_x = f64::from(at.x);
                        result.grab_y = f64::from(at.y);
                        result.width = f64::from(tile.item.width.get_untracked());
                        result.height = f64::from(tile.item.height.get_untracked());
                    }
                    result.key = key;
                }
                None => result.kind = HitKind::Empty,
            }
            result.over_grid = true;
            if dragging {
                let target = pager.target_at(point_x, point_y);
                result.target = target.index.map_or(-1, |index| index as i64);
                result.insert_after = target.insert_after;
                result.edge = qs_pages::edge_at(point_x, width, root.profile.dp(qs_pages::EDGE_DP));
            }
            return result;
        }
        let over_strip = qs.strip.item.visible.get_untracked() && qs.strip.trash_contains(x, y);
        if moving && (over_strip || over_panel(x, y)) {
            result.over_trash = true;
            return result;
        }
        if !dragging && let Some(entry) = panel.as_ref().and_then(|panel| panel.entry_at(x, y)) {
            let at = entry
                .item
                .map_from_item(Point::new(x as f32, y as f32), None);
            result.kind = HitKind::Entry;
            result.key = entry.key.clone();
            result.grab_x = f64::from(at.x);
            result.grab_y = f64::from(at.y);
            result.width = f64::from(entry.item.width.get_untracked());
            result.height = f64::from(entry.item.height.get_untracked());
        }
        result
    }

    /// `editHost.dragAt(x, y, edge)`.
    fn drag_at(&self, _x: f64, _y: f64, edge: i32) {
        let Some(root) = self.screen.upgrade() else {
            return;
        };
        if let Some(pager) = root.qs_pager() {
            pager.edge_hold(if root.model.edit_state.dragging.get_untracked() {
                edge
            } else {
                0
            });
        }
    }

    /// `editHost.slop`.
    fn slop(&self) -> f64 {
        self.screen
            .upgrade()
            .map_or(8.0, |root| root.profile.dp(8.0))
    }
}

/// The drag's type, read without tracking.
trait DragKind {
    fn with_untracked_kind(&self) -> Option<DragType>;
}

impl DragKind for Prop<Option<crate::shade::qs_edit_state::EditDrag>> {
    fn with_untracked_kind(&self) -> Option<DragType> {
        hypertk::untracked(|| self.with(|drag| drag.as_ref().map(|drag| drag.kind)))
    }
}

impl Ghost {
    fn new(shell: &Shell, profile: &Rc<ScreenProfile>, root: Option<&Rc<ShadeScreen>>) -> Ghost {
        let item = Item::new();
        item.scale.set(GHOST_SCALE);
        item.z.set(10.0);
        let effect = MultiEffect::new();
        item.add_child(&effect.item);
        effect.item.anchors().fill(Some(&item));
        effect.shadow_enabled.set(true);
        {
            let theme = shell.theme.clone();
            effect.shadow_color.bind(move || theme.shadow.get());
        }
        effect.shadow_blur.set(0.6);
        effect.shadow_opacity.set(0.5);
        cloned!(profile => effect.shadow_vertical_offset.bind(move || profile.dp(4.0) as f32));
        let dims = root.map_or_else(
            || Prop::new(layout::dimensions(false)).read_only(),
            |root| root.dims.clone(),
        );
        let tile = QsTile::new(shell, profile.clone(), dims);
        effect.item.add_child(&tile.item);
        tile.item.anchors().fill(Some(&effect.item));
        tile.editing.set(true);
        tile.item.active_focus_on_tab().set(false);
        let swallow = ParallelAnimation::new();
        let scale = PropertyAnimation::new(
            &item.scale,
            Anim::duration_ms(SWALLOW_MS).easing(Easing::InCubic),
        );
        scale.set_to(SWALLOW_SCALE);
        swallow.add(scale);
        let fade = PropertyAnimation::new(&item.opacity, Anim::duration_ms(SWALLOW_MS));
        fade.set_to(0.0);
        swallow.add(fade);
        Ghost {
            item,
            effect,
            tile,
            key: Prop::new(String::new()),
            size: Prop::new(TileSize::Small),
            grab_x: Cell::new(0.0),
            grab_y: Cell::new(0.0),
            dropping: Prop::new(false),
            swallow,
        }
    }

    fn connect(&self, content: &Rc<WindowContent>, root: &Rc<ShadeScreen>) {
        let edit_state = root.model.edit_state.clone();
        // `drag`: the edit state's drag while this screen edits.
        let drag = cloned!(edit_state, root => {
            let editing = root.editing.clone();
            Memo::new(move || if editing.get() { edit_state.drag.get() } else { None })
        });
        let cell = {
            let weak = Rc::downgrade(root);
            Memo::new(move || {
                let Some(root) = weak.upgrade() else {
                    return 0.0;
                };
                root.qs_pager()
                    .map(|pager| pager.cell_width.get())
                    .unwrap_or_else(|| root.profile.dp(80.0))
            })
        };
        let gap = {
            let weak = Rc::downgrade(root);
            Memo::new(move || {
                let Some(root) = weak.upgrade() else {
                    return 0.0;
                };
                root.qs_pager()
                    .map(|pager| pager.spacing.get())
                    .unwrap_or_else(|| root.profile.dp(8.0))
            })
        };
        {
            let (drag, dropping, key) = (drag.clone(), self.dropping.clone(), self.key.clone());
            self.item.visible.bind(move || {
                (drag.with(Option::is_some) || dropping.get()) && !key.with(String::is_empty)
            });
        }
        {
            let (size, cell, gap) = (self.size.clone(), cell.clone(), gap.clone());
            self.item.width.bind(move || {
                if size.get() == TileSize::Large {
                    (2.0 * cell.get() + gap.get()) as f32
                } else {
                    cell.get() as f32
                }
            });
        }
        {
            let (profile, dims) = (root.profile.clone(), root.dims.clone());
            self.item
                .height
                .bind(move || profile.dp(dims.get().tile_height) as f32);
        }
        {
            let (key, size, model) = (self.key.clone(), self.size.clone(), root.model.clone());
            self.tile.tile.bind(move || {
                let key = key.get();
                if key.is_empty() || model.registry.def(&key).is_none() {
                    return None;
                }
                model.legacy(&TileSpec {
                    key,
                    size: size.get(),
                })
            });
        }
        let weak = Rc::downgrade(content);
        let subscription = drag.on_change(move |drag| {
            let Some(content) = weak.upgrade() else {
                return;
            };
            let Some(drag) = drag else {
                return;
            };
            let ghost = &content.ghost;
            ghost.swallow.stop();
            ghost.dropping.set(false);
            ghost.item.opacity.set(1.0);
            ghost.item.scale.set(GHOST_SCALE);
            if drag.key != ghost.key.get_untracked() || drag.size != ghost.size.get_untracked() {
                ghost.key.set(drag.key.clone());
                ghost.size.set(drag.size);
                let width = ghost.item.width.get_untracked();
                let height = ghost.item.height.get_untracked();
                // A tile from the library is held by its middle; a placed tile where it was taken.
                if drag.kind == DragType::Move {
                    ghost.grab_x.set((drag.grab_x as f32).min(width));
                    ghost.grab_y.set((drag.grab_y as f32).min(height));
                } else {
                    ghost.grab_x.set(width / 2.0);
                    ghost.grab_y.set(height / 2.0);
                }
            }
            ghost.item.x.set(drag.x as f32 - ghost.grab_x.get());
            ghost.item.y.set(drag.y as f32 - ghost.grab_y.get());
        });
        content.scope.add(subscription);
        let (weak, editing) = (Rc::downgrade(content), root.editing.clone());
        let subscription = edit_state.dropped.connect(move |(key, outcome, _x, _y)| {
            let Some(content) = weak.upgrade() else {
                return;
            };
            let ghost = &content.ghost;
            if *key != ghost.key.get_untracked() || !editing.get_untracked() {
                ghost.key.set(String::new());
                return;
            }
            if outcome == "trash" {
                ghost.dropping.set(true);
                ghost.swallow.start();
            } else {
                ghost.key.set(String::new());
            }
        });
        content.scope.add(subscription);
        let weak = Rc::downgrade(content);
        let subscription = self.swallow.finished().connect(move |()| {
            if let Some(content) = weak.upgrade() {
                content.ghost.dropping.set(false);
                content.ghost.key.set(String::new());
            }
        });
        content.scope.add(subscription);
    }
}

/// `emptySpace`: a click on the empty space of the shade, below its content, closes it, as a click on the empty space
/// of Android's notification stack does.
struct EmptySpace {
    item: Item,
    _tap: TapHandler,
}

impl EmptySpace {
    fn new(shell: &Shell) -> EmptySpace {
        let item = Item::new();
        let tap = TapHandler::new(&item);
        let state = shell.shell_state.clone();
        tap.tapped.connect(move |_| state.close_all()).detach();
        EmptySpace { item, _tap: tap }
    }
}

/// A Loader of the empty space (`sourceComponent: root.editing ? null : emptySpace`) at a place given by bindings.
struct EmptySlot {
    item: RefCell<Option<EmptySpace>>,
}

impl EmptySlot {
    /// The slot under `parent`, its item made while `!editing`, placed by `geometry` (x, y, width, height).
    fn new(
        shell: &Shell,
        parent: &Item,
        editing: &Memo<bool>,
        geometry: impl Fn() -> (f32, f32, f32, f32) + 'static,
        scope: &Scope,
    ) -> Rc<EmptySlot> {
        let slot = Rc::new(EmptySlot {
            item: RefCell::new(None),
        });
        let geometry: Rc<dyn Fn() -> (f32, f32, f32, f32)> = Rc::new(geometry);
        let make = {
            let (slot, parent, shell, geometry) = (
                Rc::downgrade(&slot),
                parent.clone(),
                shell.clone(),
                geometry,
            );
            move |editing: bool| {
                let Some(slot) = slot.upgrade() else {
                    return;
                };
                if let Some(old) = slot.item.borrow_mut().take() {
                    old.item.destroy();
                }
                if editing {
                    return;
                }
                let space = EmptySpace::new(&shell);
                parent.add_child(&space.item);
                let geometry = geometry.clone();
                let (x, y, w, h) = (
                    space.item.x.clone(),
                    space.item.y.clone(),
                    space.item.width.clone(),
                    space.item.height.clone(),
                );
                let place = Memo::new(move || geometry());
                cloned!(place => x.bind(move || place.get().0));
                cloned!(place => y.bind(move || place.get().1));
                cloned!(place => w.bind(move || place.get().2));
                h.bind(move || place.get().3);
                *slot.item.borrow_mut() = Some(space);
            }
        };
        make(editing.get_untracked());
        scope.add(editing.on_change(move |&editing| make(editing)));
        slot
    }

    fn destroy(&self) {
        if let Some(old) = self.item.borrow_mut().take() {
            old.item.destroy();
        }
    }
}

/// A Loader of the edit mode's library, made only in the edit mode.
fn panel_loader(
    shell: &Shell,
    root: &Rc<ShadeScreen>,
    parent: &Item,
    slot: &Rc<RefCell<Option<Rc<QsEditPanel>>>>,
    place: impl Fn(&Rc<QsEditPanel>) + 'static,
    scope: &Scope,
) {
    let make = {
        let (shell, root, parent, slot) = (
            shell.clone(),
            Rc::downgrade(root),
            parent.clone(),
            Rc::downgrade(slot),
        );
        move |active: bool| {
            let (Some(root), Some(slot)) = (root.upgrade(), slot.upgrade()) else {
                return;
            };
            if let Some(old) = slot.borrow_mut().take() {
                old.item.destroy();
            }
            if !active {
                return;
            }
            let panel = QsEditPanel::new(&shell, root.profile.clone(), root.model.clone());
            parent.add_child(&panel.item);
            place(&panel);
            *slot.borrow_mut() = Some(panel);
        }
    };
    make(root.editing.get_untracked());
    scope.add(root.editing.on_change(move |&active| make(active)));
}

/// A translation by `shift` in y (`transform: Translate { y: shift }`).
fn translate(item: &Item, shift: &Memo<f64>) {
    let shift = shift.clone();
    item.transform
        .bind(move || Transform::translate(0.0, shift.get() as f32));
}

/// The split shade: the toolbar across the top; below it quick settings at the start, scrolling when they do not fit,
/// and the notifications at the end, each in half of the width (ShadeScene.kt, SplitShade).
#[allow(dead_code, reason = "the children are kept with the shade")]
struct SplitShade {
    item: Item,
    natural_height: Memo<f64>,
    header_height: Memo<f64>,
    toolbar: Rc<ShadeToolbar>,
    qs_scroll: Flickable,
    qs: Rc<QuickSettingsContent>,
    panel: Rc<RefCell<Option<Rc<QsEditPanel>>>>,
    notifications: Rc<NotificationsArea>,
    empty: [Rc<EmptySlot>; 2],
    scope: Scope,
}

impl SplitShade {
    fn new(shell: &Shell, root: &Rc<ShadeScreen>) -> Rc<SplitShade> {
        let item = Item::new();
        let scope = Scope::new();
        let edit_state = root.model.edit_state.clone();
        let padding = root.padding.clone();
        let half = {
            let width = item.width.clone();
            Memo::new(move || f64::from(width.get()) / 2.0)
        };
        let toolbar = ShadeToolbar::new(
            shell,
            root.profile.clone(),
            root.dims.clone(),
            edit_state.clone(),
        );
        item.add_child(&toolbar.item);
        cloned!(padding => toolbar.item.x.bind(move || padding.get() as f32));
        cloned!(padding => toolbar.item.y.bind(move || padding.get() as f32));
        translate(&toolbar.item, &root.header_shift);
        {
            let (width, padding) = (item.width.clone(), padding.clone());
            toolbar
                .item
                .width
                .bind(move || width.get() - 2.0 * padding.get() as f32);
        }
        toolbar.show_edit.set(true);
        let content_top = {
            let (padding, height, profile) = (
                padding.clone(),
                toolbar.item.height.clone(),
                root.profile.clone(),
            );
            Memo::new(move || padding.get() + f64::from(height.get()) + profile.dp(12.0))
        };
        let room = {
            let (height, content_top, padding) =
                (item.height.clone(), content_top.clone(), padding.clone());
            Memo::new(move || {
                (f64::from(height.get()) - content_top.get() - padding.get()).max(0.0)
            })
        };

        // A finger flicks it; a mouse scrolls it with the wheel (a drag is a touch's).
        let qs_scroll = Flickable::new();
        item.add_child(&qs_scroll.item);
        qs_scroll.drag_devices.set(DeviceSet::TOUCH);
        cloned!(padding => qs_scroll.item.x.bind(move || padding.get() as f32));
        cloned!(content_top => qs_scroll.item.y.bind(move || content_top.get() as f32));
        translate(&qs_scroll.item, &root.body_shift);
        cloned!(half, padding => qs_scroll.item.width.bind(move || (half.get() - 2.0 * padding.get()) as f32));
        let qs = QuickSettingsContent::new(
            shell,
            root.profile.clone(),
            root.model.clone(),
            root.dims.clone(),
        );
        qs_scroll.add_content(&qs.item);
        {
            let qs_height = qs.item.implicit_height.clone();
            let room = room.clone();
            qs_scroll
                .item
                .height
                .bind(move || f64::from(qs_height.get()).min(room.get()).max(0.0) as f32);
        }
        {
            let qs_height = qs.item.implicit_height.clone();
            qs_scroll.content_height.bind(move || qs_height.get());
        }
        {
            let (content, height, edit_state) = (
                qs_scroll.content_height.clone(),
                qs_scroll.item.height.clone(),
                edit_state.clone(),
            );
            qs_scroll
                .interactive
                .bind(move || content.get() > height.get() && !edit_state.dragging.get());
        }
        qs_scroll.bounds_behavior.set(BoundsBehavior::StopAtBounds);
        // Only when it scrolls: the edit mode's selection and the focus rings reach past the tiles' edges.
        {
            let (content, height) = (
                qs_scroll.content_height.clone(),
                qs_scroll.item.height.clone(),
            );
            qs_scroll
                .item
                .clip
                .bind(move || content.get() > height.get());
        }
        {
            let width = qs_scroll.item.width.clone();
            qs.item.width.bind(move || width.get());
        }
        cloned!(root => qs.columns.bind(move || root.columns.get()));
        cloned!(room => qs.max_details_height.bind(move || room.get()));
        cloned!(room => qs.available_height.bind(move || room.get()));
        cloned!(root => qs.resource_rows.bind(move || root.page_rows.get()));

        // The edit mode's library where the notifications were (CcDockedEditPanel docked beside the tiles), made only
        // in the edit mode: not on every opening of the shade.
        let panel: Rc<RefCell<Option<Rc<QsEditPanel>>>> = Rc::new(RefCell::new(None));
        {
            let (half, padding, content_top, room) = (
                half.clone(),
                padding.clone(),
                content_top.clone(),
                room.clone(),
            );
            panel_loader(
                shell,
                root,
                &item,
                &panel,
                move |panel| {
                    cloned!(half, padding => panel.item.x.bind(move || (half.get() + padding.get()) as f32));
                    cloned!(content_top => panel.item.y.bind(move || content_top.get() as f32));
                    cloned!(half, padding => panel.item.width.bind(move || (half.get() - 2.0 * padding.get()) as f32));
                    cloned!(room => panel.item.height.bind(move || room.get() as f32));
                },
                &scope,
            );
        }

        let notifications = NotificationsArea::new(shell, root.profile.clone());
        item.add_child(&notifications.item);
        {
            let editing = root.editing.clone();
            notifications.item.visible.bind(move || !editing.get());
        }
        cloned!(half, padding => notifications.item.x.bind(move || (half.get() + padding.get()) as f32));
        cloned!(content_top => notifications.item.y.bind(move || content_top.get() as f32));
        translate(&notifications.item, &root.body_shift);
        cloned!(half, padding => notifications.item.width.bind(move || (half.get() - 2.0 * padding.get()) as f32));
        cloned!(room => notifications.available_height.bind(move || room.get()));

        let empty_left = {
            let (scroll_y, scroll_height, half, height) = (
                qs_scroll.item.y.clone(),
                qs_scroll.item.height.clone(),
                half.clone(),
                item.height.clone(),
            );
            EmptySlot::new(
                shell,
                &item,
                &root.editing,
                move || {
                    let y = scroll_y.get() + scroll_height.get();
                    (0.0, y, half.get() as f32, (height.get() - y).max(0.0))
                },
                &scope,
            )
        };
        let empty_right = {
            let (area_y, area_height, half, height) = (
                notifications.item.y.clone(),
                notifications.item.height.clone(),
                half.clone(),
                item.height.clone(),
            );
            EmptySlot::new(
                shell,
                &item,
                &root.editing,
                move || {
                    let y = area_y.get() + area_height.get();
                    let half = half.get() as f32;
                    (half, y, half, (height.get() - y).max(0.0))
                },
                &scope,
            )
        };

        let natural_height = {
            let (content_top, scroll_height, area_height, padding) = (
                content_top.clone(),
                qs_scroll.item.height.clone(),
                notifications.item.height.clone(),
                padding.clone(),
            );
            Memo::new(move || {
                content_top.get()
                    + f64::from(scroll_height.get().max(area_height.get()))
                    + padding.get()
            })
        };
        let header_height = content_top;
        Rc::new(SplitShade {
            item,
            natural_height,
            header_height,
            toolbar,
            qs_scroll,
            qs,
            panel,
            notifications,
            empty: [empty_left, empty_right],
            scope,
        })
    }

    fn destroy(&self) {
        self.scope.clear();
        for slot in &self.empty {
            slot.destroy();
        }
        if let Some(panel) = self.panel.borrow_mut().take() {
            panel.item.destroy();
        }
        self.item.destroy();
    }
}

/// The single shade's handle: a click (or a finger pulling the shade) shows all of quick settings or only the first
/// rows.
#[allow(dead_code, reason = "the children are kept with the handle")]
struct Handle {
    item: Item,
    bar: Rectangle,
    hover: HoverHandler,
    tap: TapHandler,
}

impl Handle {
    fn new(shell: &Shell, root: &Rc<ShadeScreen>) -> Handle {
        let theme = shell.theme.clone();
        let item = Item::new();
        let profile = root.profile.clone();
        cloned!(profile => item.height.bind(move || {
            profile.dp(if profile.touch_first.get() { 32.0 } else { 24.0 }) as f32
        }));
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        {
            let qs_expanded = root.qs_expanded.clone();
            accessible.name.bind(move || {
                if qs_expanded.get() {
                    "Show notifications".to_owned()
                } else {
                    "Show all quick settings".to_owned()
                }
            });
        }
        let toggle_expanded = {
            let (control, state, qs_expanded) = (
                shell.shade_control.clone(),
                shell.shell_state.clone(),
                root.qs_expanded.clone(),
            );
            Rc::new(move || {
                control.details.set(String::new());
                state.set_shade_panel(if qs_expanded.get_untracked() {
                    "notifications"
                } else {
                    "quickSettings"
                });
            })
        };
        cloned!(toggle_expanded => item.on_key(move |event| {
            if is_press(event) && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN) {
                toggle_expanded();
                return true;
            }
            false
        }))
        .detach();
        cloned!(toggle_expanded => accessible.activated.connect(move |()| toggle_expanded()))
            .detach();

        let bar = Rectangle::new();
        item.add_child(&bar);
        bar.anchors().center_in(Some(&item));
        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        {
            let (profile, hovered, focus) =
                (profile.clone(), hover.hovered.clone(), item.active_focus());
            bar.width.bind(move || {
                profile.dp(if hovered.get() || focus.get() {
                    48.0
                } else {
                    32.0
                }) as f32
            });
        }
        bar.width.behavior(Anim::duration_ms(150));
        cloned!(profile => bar.height.bind(move || profile.dp(4.0) as f32));
        {
            let (height, profile) = (bar.height.clone(), profile.clone());
            bar.radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        {
            let focus = item.active_focus();
            bar.color.bind(move || {
                if focus.get() {
                    theme.secondary.get()
                } else {
                    theme.outline.get()
                }
            });
        }
        let tap = TapHandler::new(&item);
        tap.tapped.connect(move |_| toggle_expanded()).detach();
        Handle {
            item,
            bar,
            hover,
            tap,
        }
    }
}

/// The single shade: the toolbar, the first rows of tiles (or all of quick settings), the handle, the notifications.
#[allow(dead_code, reason = "the children are kept with the shade")]
struct SingleShade {
    item: Item,
    natural_height: Memo<f64>,
    header_height: Memo<f64>,
    column: Column,
    toolbar: Rc<ShadeToolbar>,
    quick_quick_settings: Rc<QsTileGrid>,
    expanded: Flickable,
    full_qs: Rc<QuickSettingsContent>,
    /// The Loader of the library: its item while editing.
    panel_holder: Item,
    panel: Rc<RefCell<Option<Rc<QsEditPanel>>>>,
    handle: Handle,
    notifications: Rc<NotificationsArea>,
    empty: Rc<EmptySlot>,
    scope: Scope,
}

impl SingleShade {
    fn new(shell: &Shell, root: &Rc<ShadeScreen>) -> Rc<SingleShade> {
        let item = Item::new();
        let scope = Scope::new();
        let edit_state = root.model.edit_state.clone();
        let padding = root.padding.clone();
        let profile = root.profile.clone();

        let column = Column::new();
        item.add_child(&column);
        cloned!(padding => column.x.bind(move || padding.get() as f32));
        cloned!(padding => column.y.bind(move || padding.get() as f32));
        {
            let (width, padding) = (item.width.clone(), padding.clone());
            column
                .width
                .bind(move || width.get() - 2.0 * padding.get() as f32);
        }
        cloned!(profile => column.spacing.bind(move || profile.dp(12.0) as f32));
        let room = {
            let (height, padding) = (item.height.clone(), padding.clone());
            Memo::new(move || f64::from(height.get()) - 2.0 * padding.get())
        };
        let spacing = {
            let spacing = column.spacing.clone();
            Memo::new(move || f64::from(spacing.get()))
        };

        let toolbar = ShadeToolbar::new(
            shell,
            root.profile.clone(),
            root.dims.clone(),
            edit_state.clone(),
        );
        column.add_child(&toolbar.item);
        {
            let width = column.width.clone();
            toolbar.item.width.bind(move || width.get());
        }
        translate(&toolbar.item, &root.header_shift);
        {
            let qs_expanded = root.qs_expanded.clone();
            toolbar.show_edit.bind(move || qs_expanded.get());
        }

        let quick_quick_settings = QsTileGrid::new(shell, root.profile.clone(), root.dims.clone());
        column.add_child(&quick_quick_settings.item);
        {
            let qs_expanded = root.qs_expanded.clone();
            quick_quick_settings
                .item
                .visible
                .bind(move || !qs_expanded.get());
        }
        {
            let width = column.width.clone();
            quick_quick_settings.item.width.bind(move || width.get());
        }
        translate(&quick_quick_settings.item, &root.header_shift);
        {
            let model = root.model.clone();
            quick_quick_settings.tiles.bind(move || model.tiles.get());
        }
        cloned!(root => quick_quick_settings.columns.bind(move || root.columns.get()));
        cloned!(root => quick_quick_settings.max_rows.bind(move || root.qqs_rows.get()));
        {
            let (control, state) = (shell.shade_control.clone(), shell.shell_state.clone());
            scope.add(quick_quick_settings.details_requested.connect(move |name| {
                control.details.set(name.clone());
                state.set_shade_panel("quickSettings");
            }));
        }

        let handle = Handle::new(shell, root);

        // A finger flicks it; a mouse scrolls it with the wheel (a drag is a touch's).
        let expanded = Flickable::new();
        column.add_child(&expanded.item);
        expanded.drag_devices.set(DeviceSet::TOUCH);
        let room_left = {
            let (room, toolbar_height, handle_height, spacing) = (
                room.clone(),
                toolbar.item.height.clone(),
                handle.item.height.clone(),
                spacing.clone(),
            );
            Memo::new(move || {
                room.get()
                    - f64::from(toolbar_height.get())
                    - f64::from(handle_height.get())
                    - 2.0 * spacing.get()
            })
        };
        {
            let qs_expanded = root.qs_expanded.clone();
            expanded.item.visible.bind(move || qs_expanded.get());
        }
        {
            let width = column.width.clone();
            expanded.item.width.bind(move || width.get());
        }
        let full_qs = QuickSettingsContent::new(
            shell,
            root.profile.clone(),
            root.model.clone(),
            root.dims.clone(),
        );
        expanded.add_content(&full_qs.item);
        {
            let (visible, qs_height, room_left) = (
                expanded.item.visible.clone(),
                full_qs.item.implicit_height.clone(),
                room_left.clone(),
            );
            expanded.item.height.bind(move || {
                if visible.get() {
                    f64::from(qs_height.get()).min(room_left.get()).max(0.0) as f32
                } else {
                    0.0
                }
            });
        }
        translate(&expanded.item, &root.header_shift);
        {
            let qs_height = full_qs.item.implicit_height.clone();
            expanded.content_height.bind(move || qs_height.get());
        }
        {
            let (content, height, edit_state) = (
                expanded.content_height.clone(),
                expanded.item.height.clone(),
                edit_state.clone(),
            );
            expanded
                .interactive
                .bind(move || content.get() > height.get() && !edit_state.dragging.get());
        }
        expanded.bounds_behavior.set(BoundsBehavior::StopAtBounds);
        // Only when it scrolls: the edit mode's selection and the focus rings reach past the tiles' edges.
        {
            let (content, height) = (
                expanded.content_height.clone(),
                expanded.item.height.clone(),
            );
            expanded
                .item
                .clip
                .bind(move || content.get() > height.get());
        }
        {
            let width = column.width.clone();
            full_qs.item.width.bind(move || width.get());
        }
        cloned!(root => full_qs.columns.bind(move || root.columns.get()));
        cloned!(room_left => full_qs.max_details_height.bind(move || room_left.get()));
        // In the edit mode the library takes what the tiles leave, a little more than a third.
        cloned!(root, room_left => full_qs.available_height.bind(move || {
            if root.editing.get() { room_left.get() * 0.6 } else { room_left.get() }
        }));
        cloned!(root => full_qs.resource_rows.bind(move || root.page_rows.get()));

        // The edit mode's library under the tiles and the edit strip, filling the rest; made only in the edit mode.
        let panel_holder = Item::new();
        column.add_child(&panel_holder);
        {
            let editing = root.editing.clone();
            panel_holder.visible.bind(move || editing.get());
        }
        {
            let width = column.width.clone();
            panel_holder.width.bind(move || width.get());
        }
        {
            let (editing, profile, room, toolbar_height, expanded_height, spacing) = (
                root.editing.clone(),
                profile.clone(),
                room.clone(),
                toolbar.item.height.clone(),
                expanded.item.height.clone(),
                spacing.clone(),
            );
            panel_holder.height.bind(move || {
                if editing.get() {
                    profile.dp(120.0).max(
                        room.get()
                            - f64::from(toolbar_height.get())
                            - f64::from(expanded_height.get())
                            - 2.0 * spacing.get(),
                    ) as f32
                } else {
                    0.0
                }
            });
        }
        translate(&panel_holder, &root.header_shift);
        let panel: Rc<RefCell<Option<Rc<QsEditPanel>>>> = Rc::new(RefCell::new(None));
        {
            let holder = panel_holder.clone();
            panel_loader(
                shell,
                root,
                &panel_holder,
                &panel,
                move |panel| panel.item.anchors().fill(Some(&holder)),
                &scope,
            );
        }

        column.add_child(&handle.item);
        {
            let editing = root.editing.clone();
            handle.item.visible.bind(move || !editing.get());
        }
        {
            let width = column.width.clone();
            handle.item.width.bind(move || width.get());
        }
        translate(&handle.item, &root.body_shift);

        let notifications = NotificationsArea::new(shell, root.profile.clone());
        column.add_child(&notifications.item);
        {
            let qs_expanded = root.qs_expanded.clone();
            notifications.item.visible.bind(move || !qs_expanded.get());
        }
        {
            let width = column.width.clone();
            notifications.item.width.bind(move || width.get());
        }
        translate(&notifications.item, &root.body_shift);
        {
            let (room, toolbar_height, grid_height, handle_height, spacing) = (
                room.clone(),
                toolbar.item.height.clone(),
                quick_quick_settings.item.height.clone(),
                handle.item.height.clone(),
                spacing.clone(),
            );
            notifications.available_height.bind(move || {
                room.get()
                    - f64::from(toolbar_height.get())
                    - f64::from(grid_height.get())
                    - f64::from(handle_height.get())
                    - 3.0 * spacing.get()
            });
        }

        let empty = {
            let (column_y, column_height, width, height) = (
                column.y.clone(),
                column.height.clone(),
                item.width.clone(),
                item.height.clone(),
            );
            EmptySlot::new(
                shell,
                &item,
                &root.editing,
                move || {
                    let y = column_y.get() + column_height.get();
                    (0.0, y, width.get(), (height.get() - y).max(0.0))
                },
                &scope,
            )
        };

        let natural_height = {
            let (column_y, column_height, padding) =
                (column.y.clone(), column.height.clone(), padding.clone());
            Memo::new(move || f64::from(column_y.get() + column_height.get()) + padding.get())
        };
        let header_height = {
            let (column_y, toolbar_height, spacing, qs_expanded, expanded_height, grid_height) = (
                column.y.clone(),
                toolbar.item.height.clone(),
                spacing.clone(),
                root.qs_expanded.clone(),
                expanded.item.height.clone(),
                quick_quick_settings.item.height.clone(),
            );
            Memo::new(move || {
                f64::from(column_y.get() + toolbar_height.get())
                    + spacing.get()
                    + f64::from(if qs_expanded.get() {
                        expanded_height.get()
                    } else {
                        grid_height.get()
                    })
            })
        };
        Rc::new(SingleShade {
            item,
            natural_height,
            header_height,
            column,
            toolbar,
            quick_quick_settings,
            expanded,
            full_qs,
            panel_holder,
            panel,
            handle,
            notifications,
            empty,
            scope,
        })
    }

    fn destroy(&self) {
        self.scope.clear();
        self.empty.destroy();
        if let Some(panel) = self.panel.borrow_mut().take() {
            panel.item.destroy();
        }
        self.item.destroy();
    }
}

/// A key event played on the shade's window (the dev IPC's keys): it names the window's `wl_surface`, or inside the
/// compositor `keyboard_surface` (the surface of the window's last keyboard enter); `None` with neither.
pub(crate) fn played_key(
    window: &hypertk::Window,
    keyboard_surface: Option<Proxy>,
    keysym: Keysym,
    shift: bool,
) -> Option<KeyEvent> {
    let surface = window
        .surface()
        .and_then(|surface| surface.proxy())
        .or(keyboard_surface)?;
    Some(KeyEvent {
        time: Duration::from_millis(crate::core::now_ms() as u64),
        keycode: 0,
        state: hypertk::input::KeyState::Pressed,
        modifiers: hypertk::input::Modifiers {
            depressed: if shift { 1 } else { 0 },
            ..hypertk::input::Modifiers::default()
        },
        keysym,
        text: None,
        composing: false,
        surface,
        serial: 0,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use hyper_shell_logic::shade::qs_edit::DragType;
    use hyper_shell_logic::shade::shade_layout::{self as layout, Mode};
    use hypertk::KeyboardInteractivity;
    use hypertk::core::EventLoop;
    use hypertk::core::geom::Point;
    use hypertk::input::{Button, DeviceClass, Keysym, MotionAction};

    use super::ShadeScreen;
    use crate::context::{HeadlessOptions, Shell, ShellContext};
    use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
    use crate::core::shell_state::{MenuItem, MenuSource};
    use crate::services::hyperwm::{CANCEL_LONG_PRESS_DISPATCH, ClientInfo, MonitorPlace};
    use crate::shade::qs_edit_state::{EditHost, HitKind};
    use crate::shade::quick_settings_model::QuickSettingsModel;
    use crate::widgets::item_menu::MenuAction;

    pub(crate) const SCREEN: &str = "DP-1";
    pub(crate) const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
    pub(crate) const TABLET: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": true}"#;

    pub(crate) struct Fixture {
        pub(crate) _event_loop: EventLoop,
        pub(crate) shell: Shell,
        pub(crate) model: Rc<QuickSettingsModel>,
        pub(crate) screen: Rc<ShadeScreen>,
        /// The frames' clock, ms.
        pub(crate) now: Cell<u64>,
    }

    impl Fixture {
        /// Frames of the shade's window for `ms` (16 ms apart), while it exists.
        pub(crate) fn run(&self, ms: u64) {
            let mut left = ms;
            while left > 0 {
                let step = left.min(16);
                left -= step;
                self.now.set(self.now.get() + step);
                if let Some(surface) = self.screen.headless_window() {
                    surface
                        .headless()
                        .frame(Duration::from_millis(self.now.get()));
                }
            }
        }
    }

    pub(crate) fn fixture_with(input: &str, width: f64, height: f64) -> Fixture {
        // A loop of an earlier fixture on this thread may still be held by its timers.
        let event_loop =
            EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"));
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.to_owned()),
            screen_names: vec![SCREEN.to_owned()],
            ..HeadlessOptions::default()
        });
        let model = QuickSettingsModel::new(&shell);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, width, height, 1.0));
        let screen = ShadeScreen::new_headless(&shell, profile, &model);
        Fixture {
            _event_loop: event_loop,
            shell,
            model,
            screen,
            now: Cell::new(1000),
        }
    }

    pub(crate) fn fixture() -> Fixture {
        fixture_with(POINTER, 720.0, 1280.0)
    }

    fn surface_of(f: &Fixture) -> f64 {
        f.shell
            .shade_control
            .surface
            .get()
            .get(SCREEN)
            .copied()
            .unwrap_or(0.0)
    }

    fn raised(f: &Fixture) -> bool {
        f.shell
            .shell_state
            .overlay_holds
            .get()
            .get(SCREEN)
            .is_some_and(|holds| holds.iter().any(|key| key == "shade"))
    }

    #[test]
    fn a_pull_from_the_panel_follows_the_finger() {
        let f = fixture();
        let control = &f.shell.shade_control;
        assert!(!f.screen.shown.get());
        assert!(
            f.screen.headless_window().is_none(),
            "no window while closed"
        );
        control.begin_drag(SCREEN);
        assert!(f.screen.dragging.get());
        assert!(f.screen.shown.get());
        assert!(
            f.screen.headless_window().is_some(),
            "the window comes with the drag"
        );
        assert!(
            raised(&f),
            "the shade holds the overlay (the shell over a fullscreen window) while it is out"
        );
        f.run(32);
        // shadeLayout.dragSpan: a third of the area at least, the area at most, else what the content needs.
        let area = f.screen.profile.work_area.get().height;
        let content = f.screen.content_height.get();
        assert!(content > 0.0, "the content reports its height");
        let span = (area / 3.0).max(area.min(content));
        assert_eq!(f.screen.span.get(), span);
        control.move_drag(span / 2.0);
        assert_eq!(f.screen.expansion.get(), 0.5);
        // surfaceAlpha: from 30 % to 75 % of the expansion.
        assert!((surface_of(&f) - (0.5 - 0.3) / 0.45).abs() < 1e-12);
        control.move_drag(span * 2.0);
        assert_eq!(f.screen.expansion.get(), 1.0, "held at open");
        control.move_drag(span / 2.0);
        // Let go at half way without speed: a shade being opened stays open past a third.
        control.end_drag(0.0);
        assert_eq!(f.shell.shell_state.shade_screen.get(), SCREEN);
        assert_eq!(f.shell.shell_state.shade_panel.get(), "notifications");
        assert!(f.screen.settling());
        // settleDuration(0.5, 1) = max(150, round(500 × 0.5)) = 250 ms.
        f.run(240);
        assert!(f.screen.expansion.get() < 1.0);
        f.run(48);
        assert_eq!(f.screen.expansion.get(), 1.0);
        assert_eq!(surface_of(&f), 1.0);
    }

    #[test]
    fn a_release_below_a_third_settles_closed() {
        let f = fixture();
        let control = &f.shell.shade_control;
        control.begin_drag(SCREEN);
        f.run(32);
        let span = f.screen.span.get();
        control.move_drag(span * 0.3);
        control.end_drag(0.0);
        assert_eq!(
            f.shell.shell_state.shade_screen.get(),
            "",
            "it does not open"
        );
        // settleDuration(0.3, 0) = 150 ms.
        f.run(400);
        assert_eq!(f.screen.expansion.get(), 0.0);
        assert!(!f.screen.shown.get());
        assert!(
            f.screen.headless_window().is_none(),
            "the window goes once it is closed"
        );
        assert!(!raised(&f));
        assert_eq!(surface_of(&f), 0.0);
    }

    #[test]
    fn a_fling_decides_by_its_direction() {
        let f = fixture();
        let control = &f.shell.shade_control;
        let px_per_dp = f.screen.profile.px_per_dp.get();
        control.begin_drag(SCREEN);
        f.run(32);
        let span = f.screen.span.get();
        control.move_drag(span * 0.1);
        // 500 dp/s down at least: open, however little it came.
        control.end_drag(600.0 * px_per_dp);
        assert_eq!(f.shell.shell_state.shade_screen.get(), SCREEN);
        f.run(600);
        assert_eq!(f.screen.expansion.get(), 1.0);
        // Open, a drag from the panel that ends with a fling up leaves it open (only a drag of the shade closes it):
        // the release settles it back.
        control.begin_drag(SCREEN);
        control.move_drag(span * 0.9);
        control.end_drag(-600.0 * px_per_dp);
        assert_eq!(
            f.shell.shell_state.shade_screen.get(),
            SCREEN,
            "it stays open"
        );
        f.run(600);
        assert_eq!(
            f.screen.expansion.get(),
            0.9,
            "not settled: a shade that is open keeps its place"
        );
    }

    #[test]
    fn opening_and_closing_settle_the_expansion_and_the_keyboard() {
        let f = fixture();
        let (_, keyboard) = f.screen.window_props();
        assert_eq!(keyboard, KeyboardInteractivity::None);
        f.shell.shell_state.open_shade(SCREEN, "quickSettings");
        assert!(f.screen.open.get());
        assert_eq!(f.screen.window_props().1, KeyboardInteractivity::Exclusive);
        assert!(
            f.screen.qs_expanded.get(),
            "the single shade shows all of quick settings"
        );
        f.run(256);
        let midway = f.screen.expansion.get();
        assert!(
            midway > 0.5 && midway < 1.0,
            "FastOutSlowIn is past half way at half the time: {midway}"
        );
        f.run(300);
        assert_eq!(f.screen.expansion.get(), 1.0);
        f.shell.shade_control.details.set("wifi".to_owned());
        f.shell.shell_state.close_all();
        assert_eq!(
            f.shell.shade_control.details.get(),
            "",
            "closing leaves the details"
        );
        assert_eq!(f.screen.window_props().1, KeyboardInteractivity::None);
        f.run(600);
        assert_eq!(f.screen.expansion.get(), 0.0);
        assert!(f.screen.headless_window().is_none());
    }

    #[test]
    fn the_shade_is_single_or_split_by_the_screens_size() {
        for (width, height) in [
            (720.0, 1280.0),
            (2560.0, 1600.0),
            (1280.0, 720.0),
            (1600.0, 2560.0),
        ] {
            let f = fixture_with(POINTER, width, height);
            let metrics = f.screen.profile.metrics.get();
            // ShadeModeInteractor: the split shade from a smallest width of 600 dp in landscape.
            let split = metrics.width_dp > metrics.height_dp
                && metrics.width_dp.min(metrics.height_dp) >= 600.0;
            assert_eq!(f.screen.split.get(), split, "{width}x{height}");
            assert_eq!(
                f.screen.mode.get(),
                if split { Mode::Split } else { Mode::Single }
            );
            assert_eq!(f.screen.landscape.get(), width > height);
            f.shell.shell_state.open_shade(SCREEN, "notifications");
            f.run(32);
            let content = f.screen.window_content().expect("the window");
            assert_eq!(content.is_split(), Some(split));
            if width < height {
                assert!(!split, "portrait is always the single shade");
            }
        }
        let f = fixture_with(POINTER, 2560.0, 1600.0);
        assert!(
            f.screen.split.get(),
            "a large landscape screen has the split shade"
        );
    }

    #[test]
    fn the_window_is_the_work_area() {
        let f = fixture_with(TABLET, 1280.0, 720.0);
        let area = f.screen.profile.work_area.get();
        let (margins, _) = f.screen.window_props();
        assert_eq!(f64::from(margins.left), area.x.ceil());
        assert_eq!(f64::from(margins.top), area.y.ceil());
        assert_eq!(
            f64::from(margins.right),
            (1280.0 - area.x - area.width).ceil()
        );
        assert_eq!(
            f64::from(margins.bottom),
            (720.0 - area.y - area.height).ceil()
        );
        assert!(margins.top > 0.0, "the panel stays visible above the shade");
    }

    #[test]
    fn the_layout_values_follow_shade_layout() {
        let f = fixture_with(POINTER, 720.0, 1280.0);
        let metrics = f.screen.profile.metrics.get();
        let landscape = false;
        assert_eq!(
            f.screen.columns.get(),
            layout::qs_columns(
                Mode::Single,
                landscape,
                metrics.smallest_dp,
                metrics.width_dp
            )
        );
        assert_eq!(f.screen.qqs_rows.get(), 2, "two rows in portrait");
        assert_eq!(
            f.screen.padding.get(),
            f.screen.profile.dp(layout::content_padding_dp(
                Mode::Single,
                landscape,
                metrics.smallest_dp
            ))
        );
        assert_eq!(
            f.screen.dims.get(),
            layout::dimensions(f.screen.desktop.get())
        );
        // headerShift and bodyShift: the header from 17.5 % of its height above, the rest from half of it.
        f.shell.shade_control.begin_drag(SCREEN);
        f.run(32);
        let header = f.screen.header_height.get();
        assert!(header > 0.0);
        f.shell.shade_control.move_drag(f.screen.span.get() * 0.5);
        assert_eq!(f.screen.header_shift.get(), -0.175 * header * 0.5);
        assert_eq!(f.screen.body_shift.get(), -0.5 * header * 0.5);
    }

    #[test]
    fn escape_leaves_the_drag_then_the_edit_mode_then_the_details_then_the_shade() {
        let f = fixture();
        f.shell.shell_state.open_shade(SCREEN, "quickSettings");
        f.run(600);
        let edit_state = &f.model.edit_state;
        edit_state.begin(SCREEN);
        assert!(f.screen.editing.get());
        let key = f.model.shown_entries.get()[0].key.clone();
        assert!(edit_state.begin_drag(&key, DragType::Move, 10.0, 10.0, 5.0, 5.0, 50.0, 50.0));
        assert_eq!(f.screen.handle_escape(), "drag cancelled");
        assert!(!edit_state.dragging.get());
        assert_eq!(f.screen.handle_escape(), "edit mode left");
        assert!(!edit_state.editing.get());
        f.shell.shade_control.details.set("wifi".to_owned());
        assert_eq!(f.screen.handle_escape(), "details closed");
        assert_eq!(f.shell.shade_control.details.get(), "");
        assert_eq!(f.screen.handle_escape(), "closed");
        assert_eq!(f.shell.shell_state.shade_screen.get(), "");
    }

    #[test]
    fn a_tile_focused_from_the_keyboard_scrolls_into_view() {
        // QsTile.qml's onActiveFocusChanged: Reveal.reveal(tile, dp(12)) in the Flickable around it, after a
        // Qt.callLater. A short landscape screen: the expanded single shade scrolls.
        let f = fixture_with(POINTER, 800.0, 200.0);
        f.shell.shell_state.open_shade(SCREEN, "quickSettings");
        f.run(600);
        let content = f.screen.window_content().expect("the window");
        let flick = match content.layout.get().expect("a layout") {
            super::Layout::Single(shade) => shade.expanded.clone(),
            super::Layout::Split(_) => panic!("a short screen has the single shade"),
        };
        assert!(
            flick.content_height.get() > flick.item.height.get(),
            "quick settings scroll: {} over {}",
            flick.content_height.get(),
            flick.item.height.get()
        );
        // Scrolled to its end (the page dots), a tile of the page focused from the keyboard scrolls back into view.
        let end = flick.content_height.get() - flick.item.height.get();
        flick.content_y.set(end);
        let grid = f
            .screen
            .qs_pager()
            .and_then(|pager| pager.current_grid())
            .expect("a page");
        let key = grid.tiles.get()[0].key.clone();
        let tile = grid.item_for_key(&key).expect("its tile");
        let top = tile
            .item
            .map_to_item(Point::new(0.0, 0.0), Some(&flick.content_item));
        let expected = hyper_shell_logic::shade::reveal::reveal_y(
            f64::from(end),
            f64::from(flick.item.height.get()),
            f64::from(flick.content_height.get()),
            f64::from(top.y),
            f64::from(top.y + tile.item.height.get()),
            f.screen.profile.dp(12.0),
        );
        assert!(expected < f64::from(end), "the tile is above the view");
        tile.item.force_active_focus();
        assert!(tile.item.active_focus().get());
        // Not at once: once the loop is idle (Qt.callLater).
        assert_eq!(flick.content_y.get(), end);
        f._event_loop
            .dispatch(Some(Duration::from_millis(5)))
            .expect("the loop");
        assert_eq!(f64::from(flick.content_y.get()), expected);
        // The toolbar's buttons are not in the Flickable: their focus scrolls nothing.
        flick.content_y.set(end);
        let toolbar = content.toolbar().expect("the toolbar");
        toolbar.item.active_focus_on_tab().set(true);
        toolbar.item.force_active_focus();
        f._event_loop
            .dispatch(Some(Duration::from_millis(5)))
            .expect("the loop");
        assert_eq!(flick.content_y.get(), end);
    }

    #[test]
    fn the_escape_key_closes_the_shade() {
        let f = fixture();
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let surface = f.screen.headless_window().expect("the window");
        surface
            .headless()
            .press_key(Keysym::ESCAPE, 0, None, Duration::from_millis(f.now.get()));
        assert_eq!(f.shell.shell_state.shade_screen.get(), "");
    }

    #[test]
    fn the_edit_host_answers_what_is_under_a_point() {
        let f = fixture();
        f.shell.shell_state.open_shade(SCREEN, "quickSettings");
        f.run(600);
        let content = f.screen.window_content().expect("the window");
        assert_eq!(content.slop(), f.screen.profile.dp(8.0));
        let pager = f.screen.qs_pager().expect("quick settings are shown");
        let grid = pager.current_grid().expect("a page");
        let key = grid.tiles.get()[0].key.clone();
        let tile = grid.item_for_key(&key).expect("its tile");
        let center = tile.item.map_to_item(
            Point::new(tile.item.width.get() / 2.0, tile.item.height.get() / 2.0),
            None,
        );
        let (x, y) = (f64::from(center.x), f64::from(center.y));
        assert_eq!(
            content.locate(x, y).kind,
            HitKind::Other,
            "nothing while not editing"
        );
        f.model.edit_state.begin(SCREEN);
        f.run(100);
        let tile = pager
            .current_grid()
            .and_then(|grid| grid.item_for_key(&key))
            .expect("its tile");
        let center = tile.item.map_to_item(
            Point::new(tile.item.width.get() / 2.0, tile.item.height.get() / 2.0),
            None,
        );
        let (x, y) = (f64::from(center.x), f64::from(center.y));
        let hit = content.locate(x, y);
        assert_eq!(hit.kind, HitKind::Tile);
        assert_eq!(hit.key, key);
        assert!(hit.over_grid);
        assert!(!hit.over_trash);
        assert_eq!(hit.target, -1, "no target while nothing is dragged");
        assert!((hit.grab_x - f64::from(tile.item.width.get()) / 2.0).abs() < 1.0);
        assert!((hit.grab_y - f64::from(tile.item.height.get()) / 2.0).abs() < 1.0);
        assert_eq!(hit.width, f64::from(tile.item.width.get()));
        assert_eq!(hit.height, f64::from(tile.item.height.get()));
        // Above the pager, in the toolbar's padding: nothing of the edit mode.
        let top = pager.item.map_to_item(Point::new(0.0, 0.0), None);
        let hit = content.locate(f64::from(top.x) + 1.0, f64::from(top.y) / 2.0);
        assert!(!hit.over_grid);
        assert!(matches!(hit.kind, HitKind::Other | HitKind::Entry));
    }

    #[test]
    fn a_fullscreen_window_hides_the_frame_and_the_shade_draws_its_surface() {
        let f = fixture();
        let hyperwm = &f.shell.services.hyperwm;
        hyperwm.monitor_places.set(vec![MonitorPlace {
            name: SCREEN.to_owned(),
            active_workspace: 3,
            ..MonitorPlace::default()
        }]);
        assert!(!f.screen.frame_hidden.get());
        let window = |address: &str, workspace: i64| ClientInfo {
            address: address.to_owned(),
            workspace,
            fullscreen: true,
            ..ClientInfo::default()
        };
        hyperwm.clients.set(vec![window("a1", 3)]);
        // HyperWM's internal fullscreen modes: 1 maximized leaves the frame over the window, 2 fullscreen covers it.
        hyperwm
            .fullscreen_modes
            .set([("a1".to_owned(), 1)].into_iter().collect());
        assert!(!f.screen.frame_hidden.get(), "a maximized window");
        hyperwm
            .fullscreen_modes
            .set([("a1".to_owned(), 2)].into_iter().collect());
        assert!(f.screen.frame_hidden.get());
        // The shell lifted over the window: the frame shows again, with the shade's surface.
        f.shell.shell_state.set_desktop_raised(SCREEN, true);
        assert!(!f.screen.frame_hidden.get(), "the shell is over the window");
        f.shell.shell_state.set_desktop_raised(SCREEN, false);
        assert!(f.screen.frame_hidden.get());
        f.screen.expansion.set(1.0);
        f.run(32);
        let content = f.screen.window_content().expect("the window");
        assert!(content.surface_rect.visible.get());
        assert_eq!(content.surface_rect.opacity.get(), 1.0);
        hyperwm.clients.set(vec![window("a1", 2)]);
        assert!(!f.screen.frame_hidden.get(), "on another workspace");
        assert!(!content.surface_rect.visible.get());
    }

    #[test]
    fn the_expansion_is_published_and_reset() {
        let f = fixture();
        let expansion_of = |f: &Fixture| {
            f.shell
                .shade_control
                .expansion
                .get()
                .get(SCREEN)
                .copied()
                .unwrap_or(0.0)
        };
        let control = &f.shell.shade_control;
        control.begin_drag(SCREEN);
        f.run(32);
        let span = f.screen.span.get();
        control.move_drag(span / 4.0);
        assert_eq!(expansion_of(&f), 0.25);
        control.move_drag(span);
        assert_eq!(expansion_of(&f), 1.0);
        assert_eq!(
            layout::tray_alpha(expansion_of(&f)),
            0.0,
            "the tray is gone at open"
        );
        f.screen.close();
        assert_eq!(expansion_of(&f), 0.0, "reset when the shade goes");
        assert_eq!(surface_of(&f), 0.0);
        assert!(!raised(&f), "the hold goes with it");
    }

    #[test]
    fn a_cancelled_panel_drag_closes_a_shade_being_pulled() {
        let f = fixture();
        let control = &f.shell.shade_control;
        control.begin_drag(SCREEN);
        f.run(32);
        let span = f.screen.span.get();
        control.move_drag(span * 0.8);
        assert_eq!(f.screen.expansion.get(), 0.8);
        control.cancel_drag();
        assert_eq!(f.shell.shell_state.shade_screen.get(), "", "nothing opens");
        assert!(f.screen.settling());
        f.run(600);
        assert_eq!(f.screen.expansion.get(), 0.0);
        assert!(f.screen.headless_window().is_none());
        // An open shade stays as it is when a drag from the panel is cancelled.
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        control.begin_drag(SCREEN);
        control.move_drag(span * 0.5);
        control.cancel_drag();
        assert_eq!(f.shell.shell_state.shade_screen.get(), SCREEN);
        assert!(!f.screen.settling(), "an open shade keeps its place");
        // Another screen's cancel is not this one's.
        f.shell.shell_state.close_all();
        f.run(600);
        control.begin_drag(SCREEN);
        control.move_drag(span * 0.5);
        control.drag_cancelled.emit("HDMI-A-1".to_owned());
        assert!(!f.screen.settling());
    }

    /// A finger on the open shade's window: the sheet's samples are stamped with the motions' times.
    struct Finger {
        clock: Rc<Cell<f64>>,
        x: f32,
        y: f32,
        t: u64,
    }

    impl Finger {
        /// A finger going down at (300, 600) on the open shade, at the fixture's time.
        fn down(f: &Fixture) -> Finger {
            let content = f.screen.window_content().expect("the window");
            let clock = Rc::new(Cell::new(0.0));
            {
                let clock = clock.clone();
                content.sheet.set_clock(move || clock.get());
            }
            let finger = Finger {
                clock,
                x: 300.0,
                y: 600.0,
                t: f.now.get(),
            };
            finger.send(f, MotionAction::Down);
            finger
        }

        fn send(&self, f: &Fixture, action: MotionAction) {
            self.clock.set(self.t as f64);
            let surface = f.screen.headless_window().expect("the window");
            surface.headless().motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(self.x, self.y),
                Duration::from_millis(self.t),
            );
        }

        /// Moves by `dy` px every 16 ms, `steps` times.
        fn drag(&mut self, f: &Fixture, dy: f32, steps: u32) {
            for _ in 0..steps {
                self.t += 16;
                self.y += dy;
                self.send(f, MotionAction::Move);
            }
        }

        /// Lifts after `rest` ms without moving.
        fn lift(&mut self, f: &Fixture, rest: u64) {
            self.t += rest;
            self.send(f, MotionAction::Up);
        }
    }

    #[test]
    fn a_cancelled_sheet_drag_leaves_the_shade_open() {
        let f = fixture_with(TABLET, 720.0, 1280.0);
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let mut finger = Finger::down(&f);
        finger.drag(&f, -30.0, 10);
        assert!(
            f.screen.expansion.get() < 1.0,
            "the shade follows the finger up"
        );
        finger.t += 16;
        finger.send(&f, MotionAction::Cancel);
        assert_eq!(
            f.shell.shell_state.shade_screen.get(),
            SCREEN,
            "a cancelled touch decides nothing"
        );
        f.run(600);
        assert_eq!(f.screen.expansion.get(), 1.0, "settled back open");
    }

    #[test]
    fn the_release_speed_comes_from_the_last_moves() {
        let f = fixture_with(TABLET, 720.0, 1280.0);
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let span = f.screen.span.get();
        // 100 px up at 1.25 px per ms leaves the shade above two thirds: its speed alone closes it (a fling up).
        assert!(1.0 - 100.0 / span >= 2.0 / 3.0, "span {span}");
        let mut finger = Finger::down(&f);
        finger.drag(&f, -20.0, 5);
        finger.lift(&f, 0);
        assert_eq!(
            f.shell.shell_state.shade_screen.get(),
            "",
            "a quick drag up closes it"
        );
        f.run(600);
        // The same way with a rest before the lift: the finger stopped, no speed (Drawer.velocity's stop detection),
        // and the shade settles open by where it is.
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let mut finger = Finger::down(&f);
        finger.drag(&f, -20.0, 5);
        finger.lift(&f, 100);
        assert_eq!(f.shell.shell_state.shade_screen.get(), SCREEN);
        f.run(600);
        assert_eq!(f.screen.expansion.get(), 1.0);
        // Slow moves after a quick start: only the last 100 ms count, and they are no fling.
        let mut finger = Finger::down(&f);
        finger.drag(&f, -20.0, 3);
        finger.drag(&f, -1.0, 10);
        finger.lift(&f, 0);
        assert_eq!(f.shell.shell_state.shade_screen.get(), SCREEN);
    }

    #[test]
    fn a_touch_on_the_shade_keeps_the_finger() {
        let f = fixture_with(TABLET, 720.0, 1280.0);
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let hyperwm = &f.shell.services.hyperwm;
        let before = hyperwm.dispatched().len();
        let surface = f.screen.headless_window().expect("the window");
        surface.headless().motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            Point::new(300.0, 600.0),
            Duration::from_millis(f.now.get()),
        );
        let dispatched = hyperwm.dispatched();
        assert!(
            dispatched[before..]
                .iter()
                .any(|command| command == CANCEL_LONG_PRESS_DISPATCH),
            "{dispatched:?}"
        );
    }

    #[test]
    fn the_handle_and_the_empty_space_take_clicks() {
        let f = fixture();
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let surface = f.screen.headless_window().expect("the window");
        let window = surface.headless();
        let content = f.screen.window_content().expect("the window");
        let handle = content.handle_item().expect("the single shade's handle");
        let at = handle.map_to_item(
            Point::new(handle.width.get() / 2.0, handle.height.get() / 2.0),
            None,
        );
        let t = f.now.get();
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            at,
            Duration::from_millis(t),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            at,
            Duration::from_millis(t + 40),
        );
        assert_eq!(f.shell.shell_state.shade_panel.get(), "quickSettings");
        assert!(f.screen.qs_expanded.get());
        f.run(100);
        let space = content
            .empty_space_items()
            .into_iter()
            .find(|item| item.height.get() > 2.0)
            .expect("empty space below the content");
        let at = space.map_to_item(
            Point::new(space.width.get() / 2.0, space.height.get() - 1.0),
            None,
        );
        let t = f.now.get() + 500;
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            at,
            Duration::from_millis(t),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            at,
            Duration::from_millis(t + 40),
        );
        assert_eq!(
            f.shell.shell_state.shade_screen.get(),
            "",
            "a click on the empty space closes the shade"
        );
    }

    #[test]
    fn a_finger_dragging_the_shade_up_closes_it() {
        let f = fixture_with(TABLET, 720.0, 1280.0);
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let span = f.screen.span.get();
        let mut finger = Finger::down(&f);
        finger.drag(&f, -30.0, 10);
        let expansion = f.screen.expansion.get();
        assert!(
            expansion < 1.0,
            "the shade follows the finger up: {expansion}"
        );
        // expansionForClose(translation, span): 1 + moved / span, the translation measured from the slop.
        assert!(expansion >= 1.0 - 300.0 / span - 1e-6);
        finger.lift(&f, 16);
        assert_eq!(
            f.shell.shell_state.shade_screen.get(),
            "",
            "a quick drag up closes it"
        );
    }

    #[test]
    fn the_shades_item_menu_opens_on_request_and_settles_its_asker() {
        let f = fixture();
        f.shell.shell_state.open_shade(SCREEN, "notifications");
        f.run(600);
        let content = f.screen.window_content().expect("the window");
        let settled = Rc::new(Cell::new(0));
        let ran = Rc::new(Cell::new(0));
        let source = |host: &str| {
            let settled = settled.clone();
            let ran = ran.clone();
            MenuSource {
                host: host.to_owned(),
                title: "Item".to_owned(),
                actions: vec![MenuAction {
                    label: "Open".to_owned(),
                    run: Some(Rc::new(move || ran.set(ran.get() + 1))),
                    ..MenuAction::default()
                }],
                rect: hyper_shell_logic::geometry::Rect::new(20.0, 20.0, 40.0, 40.0),
                closed: Some(Rc::new(move || settled.set(settled.get() + 1))),
                ..MenuSource::default()
            }
        };
        f.shell
            .shell_state
            .request_item_menu(SCREEN, MenuItem::default(), source("headsUp"));
        assert!(!content.item_menu.opened.get(), "another host's request");
        f.shell
            .shell_state
            .request_item_menu("HDMI-A-1", MenuItem::default(), source("shade"));
        assert!(!content.item_menu.opened.get(), "another screen's request");
        f.shell
            .shell_state
            .request_item_menu(SCREEN, MenuItem::default(), source("shade"));
        assert!(content.item_menu.opened.get());
        assert_eq!(content.item_menu.title.get(), "Item");
        // Another request takes its place: the first asker is settled.
        f.shell
            .shell_state
            .request_item_menu(SCREEN, MenuItem::default(), source("shade"));
        assert_eq!(settled.get(), 1);
        // The shade closing closes the menu, which settles the asker.
        f.shell.shell_state.close_all();
        assert!(!content.item_menu.opened.get());
        assert_eq!(settled.get(), 2);
        assert_eq!(ran.get(), 0);
    }
}
