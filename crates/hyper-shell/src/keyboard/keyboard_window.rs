// Ported from hyper-shell (Apache-2.0):
//   Modules/Keyboard/KeyboardWindow.qml
// See LICENSES/Apache-2.0.txt.
//
// The keyboard on one screen: an overlay surface of its own that never takes the keyboard focus, so whatever has the
// focus keeps it and gets what is typed. Screens under 10 inches get LatinIME's keyboard: on screens of 7 inches and
// less it is part of the frame (placement "frame"): across the bottom, as tall as LatinIME's keyboard plus the gesture
// area, and it publishes that room (KeyboardState.publishFrameInset) so that windows and the shell's overlays move above
// it (Android's adjustResize) and the dock gives way; on larger ones it floats as Gboard's floating keyboard does:
// narrower than the screen, moved by its handle, its place remembered per screen (Settings.keyboardPositions); windows
// are not resized. Screens of 10 inches and more get the desktop keyboard (after Onboard's Compact layout), docked in
// the frame the same way, its keys in the middle of a band the frame's colour across the screen with the navigation
// handle's band under them, or floating with a handle, as its dock key switches it per screen
// (Settings.keyboardModes). The window is mapped only while the keyboard shows here; its order in the overlay layer is
// its own `LayerWindowOptions::z` (`KEYBOARD_Z`, -1: under the shell's other overlays at the default 0, the order the
// QML original's layer rule gave); its input region is the keyboard (and an open panel of more keys), the rest lets
// touches through.
//
// PORT: the content of the `PanelWindow` is a `KeyboardView` on the window's content item; the window binds its size,
// anchors, visibility and input region to the view's memos. `floatSize`'s two shapes (`floatingSize`,
// `desktopFloatingSize`) are `FloatSize`. The floating card's `MultiEffect` shadow is HyperTK's shadow node with the
// QML's values. The QML's navigation pull (the gesture band under the keys) has no item here: inside HyperWM a swipe
// from that band is the compositor's gesture, routed to the keyboard's own hook (`keyboard::embedded_gesture`).
// `MultiPointTouchArea` on the handle is an exclusive
// `PointHandler` (one point, the mouse too). `Hyprland.dispatch(...)` is
// `services::hyperwm::CANCEL_LONG_PRESS_DISPATCH`. `mapToItem(null, ...)` and the mask's `mapToItem(win.contentItem,
// ...)` are the same arithmetic as the items' bindings (the card's and the keys' places, `keys_place`), so that they
// hold before the scene is synced. `win.height` and `win.width` are the content item's (the window's configured size).
// The view registers itself with the controller (`Keyboard::add_view`), which finds `shownWindow` among the registered
// views; `close` unregisters it.
//
// Owner: p4-keyboard-core (docs/SHELL-P4.md).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hyper_shell_logic::geometry::{Point, Rect, Size as LayoutSize};
use hyper_shell_logic::keyboard::desktop_layout;
use hyper_shell_logic::keyboard::floating::{self, Positions};
use hyper_shell_logic::keyboard::keyboard_size::{
    self, DesktopKeyMetrics, KeyboardStyle, Metrics, Mode,
};
use hypertk::core::geom::{Color, Size};
use hypertk::{
    Anchors, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo,
    MultiEffect, PointHandler, Prop, Rectangle, Screen, Subscription,
};

use crate::context::Shell;
use crate::core::item_rect;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::settings::KeyboardPosition;
use crate::core::theme::Theme;
use crate::keyboard::floating_handle::FloatingHandle;
use crate::keyboard::keyboard::Keyboard;
use crate::keyboard::keyboard_panel::KeyboardPanel;
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The windows' namespace (the element's name in HyperWM's scene).
pub const NAMESPACE: &str = "hyper-shell:keyboard";
/// The windows' order in the overlay layer (`LayerWindowOptions::z`; higher is on top): under the other overlays.
const KEYBOARD_Z: i32 = -1;
/// The floating card's corner radius at least (dp); the cutout's radius when larger.
pub const CARD_RADIUS_DP: f64 = 16.0;
/// The docked desktop keyboard's gesture band at least (dp; else the screen's bottom band).
pub const MIN_GESTURE_BAND_DP: f64 = 8.0;
/// The gesture handle's width in dp (phone, large screen) and height.
pub const HANDLE_WIDTH_DP: f64 = 108.0;
pub const HANDLE_WIDTH_LARGE_DP: f64 = 220.0;
pub const HANDLE_HEIGHT_DP: f64 = 4.0;
/// The floating card's shadow: `Theme.withAlpha(Theme.shadow, 0.35)`, blur 0.9, 4 dp down.
const SHADOW_ALPHA: f32 = 0.35;
const SHADOW_BLUR: f32 = 0.9;
const SHADOW_OFFSET_DP: f64 = 4.0;

/// The floating keyboard's size in a work area (`floatSize`): LatinIME's (`floatingSize`, `keys` none) or the desktop
/// keyboard's (`desktopFloatingSize`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloatSize {
    pub width: f64,
    pub height: f64,
    /// The keys (the desktop's with their padding).
    pub keys_height: f64,
    pub handle_height: f64,
    /// The desktop keyboard's keys; none for LatinIME's.
    pub keys: Option<DesktopKeyMetrics>,
}

/// `floatSize` for a style in a work area of `width` × `height` (logical px).
pub fn float_size(style: KeyboardStyle, width: f64, height: f64, px_per_dp: f64) -> FloatSize {
    match style {
        KeyboardStyle::Desktop => {
            let size = keyboard_size::desktop_floating_size(
                width,
                height,
                px_per_dp,
                desktop_layout::ROWS,
                desktop_layout::UNITS,
            );
            FloatSize {
                width: size.width,
                height: size.height,
                keys_height: size.keys_height,
                handle_height: size.handle_height,
                keys: Some(size.keys),
            }
        }
        KeyboardStyle::Android => {
            let size = keyboard_size::floating_size(width, height, px_per_dp);
            FloatSize {
                width: size.width,
                height: size.height,
                keys_height: size.keys_height,
                handle_height: size.handle_height,
                keys: None,
            }
        }
    }
}

/// `Settings.keyboardPositions` as floating.js takes it.
fn positions_of(all: &std::collections::BTreeMap<String, KeyboardPosition>) -> Positions {
    all.iter()
        .map(|(output, place)| (output.clone(), Point::new(place.x, place.y)))
        .collect()
}

/// floating.js's positions as `Settings.keyboardPositions`.
fn settings_positions(all: &Positions) -> std::collections::BTreeMap<String, KeyboardPosition> {
    all.iter()
        .map(|(output, place)| {
            (
                output.clone(),
                KeyboardPosition {
                    x: place.x,
                    y: place.y,
                },
            )
        })
        .collect()
}

/// The keyboard's window on one screen: overlay layer; anchored left, right and bottom, and top while floating; height
/// `ceil(insetPx + headroom)` docked, the screen's floating; exclusive zone -1; keyboard none; input region the card
/// and an open panel of more keys; namespace `hyper-shell:keyboard`; transparent; mapped while the keyboard shows here.
pub struct KeyboardWindow {
    pub window: LayerWindow,
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P4.md): the window's profile, which its view holds too"
    )]
    pub profile: Rc<ScreenProfile>,
    /// What the window shows.
    pub view: Rc<KeyboardView>,
}

impl KeyboardWindow {
    /// The window of a screen, with its own profile, for `keyboard`.
    pub fn new(
        shell: &Shell,
        keyboard: &Rc<Keyboard>,
        screen: &Screen,
    ) -> Result<Rc<KeyboardWindow>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        // The first commit needs a height: anchored to one horizontal edge only, a layer surface of height 0 is a
        // protocol error (the view's height binds it from then on).
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::LEFT | Anchors::RIGHT | Anchors::BOTTOM,
                size: Size::new(0.0, profile.screen.height.get_untracked().max(1.0) as f32),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(profile.screen.name.clone()),
                // Under the shell's other overlays (docs/SHELL-P7.md section 7.3).
                z: Some(KEYBOARD_Z),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        let view = KeyboardView::new(shell, keyboard, profile.clone(), &window.content_item());
        {
            let framed = view.framed.clone();
            window.props().anchors.bind(move || {
                if framed.get() {
                    Anchors::LEFT | Anchors::RIGHT | Anchors::BOTTOM
                } else {
                    Anchors::LEFT | Anchors::RIGHT | Anchors::BOTTOM | Anchors::TOP
                }
            });
        }
        {
            let height = view.implicit_height.clone();
            window
                .props()
                .size
                .bind(move || Size::new(0.0, height.get().max(1.0) as f32));
        }
        {
            let region = view.input_region.clone();
            window
                .input_region()
                .bind(move || Some(region.with(|rects| rects.iter().map(item_rect).collect())));
        }
        {
            let shown_here = view.shown_here.clone();
            window.visible().bind(move || shown_here.get());
        }
        Ok(Rc::new(KeyboardWindow {
            window,
            profile,
            view,
        }))
    }

    /// `screenName`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P4.md): the controller finds windows by their views"
    )]
    pub fn screen_name(&self) -> &str {
        &self.view.screen_name
    }

    /// Closes the window after publishing no inset and no rect (`Component.onDestruction`).
    pub fn close(&self) {
        self.view.close();
        self.window.close();
    }
}

/// The content of the window (everything inside the QML `PanelWindow`), on its content item.
#[allow(
    dead_code,
    reason = "contract members (docs/SHELL-P4.md): the QML window's properties, read by its bindings and the tests"
)]
pub struct KeyboardView {
    /// `screenName`.
    pub screen_name: String,
    /// `profile`.
    pub profile: Rc<ScreenProfile>,
    /// `style`: `keyboard_size::style(diagonal)`.
    pub style: Memo<KeyboardStyle>,
    /// `desktop`.
    pub desktop: Memo<bool>,
    /// `mode`: `keyboard_size::placement(diagonal, Settings.keyboard_modes[screen])`.
    pub mode: Memo<Mode>,
    /// `framed`.
    pub framed: Memo<bool>,
    /// `shownHere`.
    pub shown_here: Memo<bool>,
    /// `panel`: the keys.
    pub panel: Rc<KeyboardPanel>,
    /// The handle of the floating keyboard.
    pub handle: Rc<FloatingHandle>,
    /// `dockedKeys`: the docked desktop keyboard's keys, as wide as the screen lets them be.
    pub docked_keys: Memo<DesktopKeyMetrics>,
    /// `gestureInset`: the gesture area under the keys (the desktop's: `max(bottomBand, dp(8))`; LatinIME's
    /// `dp(BOTTOM_PADDING_DP)`).
    pub gesture_inset: Memo<f64>,
    /// `insetPx`: what the docked keyboard takes from the bottom.
    pub inset_px: Memo<f64>,
    /// `floatSize`.
    pub float_size: Memo<FloatSize>,
    /// `workAreaRect`.
    pub work_area_rect: Memo<Rect>,
    /// `restingPlace`.
    pub resting_place: Memo<Point>,
    /// `dragging`.
    pub dragging: Prop<bool>,
    /// `dragPlace`.
    pub drag_place: Prop<Point>,
    /// A drag by a gesture (embedded) is under way: the handle's own touch, which the compositor cancels once it consumes
    /// the gesture, no longer ends the drag.
    gesture_drag: Cell<bool>,
    /// `place`.
    pub place: Memo<Point>,
    /// `windowY`: where the window stands on the screen.
    pub window_y: Memo<f64>,
    /// `coveredRect`: the rect the keyboard covers on the screen while it shows here (empty otherwise).
    pub covered_rect: Memo<Rect>,
    /// `publishedInset`.
    pub published_inset: Memo<f64>,
    /// `implicitHeight` of the window.
    pub implicit_height: Memo<f64>,
    /// The window's input region (`mask`): the card and the open panel of more keys, in the window's pixels.
    pub input_region: Memo<Vec<Rect>>,
    /// `card`: the keyboard's rect in the window.
    card_rect: Memo<Rect>,
    /// The keys' place in the card (`keys.x`, `keys.y`).
    keys_place: Memo<Point>,
    /// The items (kept with the view): the card, the docked desktop band, the floating card's surface and shadow, the
    /// docked desktop keyboard's handle bar.
    _card: Item,
    _band: Rectangle,
    _surface: Rectangle,
    _effect: MultiEffect,
    handle_bar: Rectangle,
    /// The handle's pointer.
    _handle_pointer: PointHandler,
    /// The settings and the publishing (`onPublishedInsetChanged`, `onCoveredRectChanged`), the panel's key actions.
    subscriptions: RefCell<Vec<Subscription>>,
    /// The controller the view is registered with.
    keyboard: Weak<Keyboard>,
    shell: Shell,
}

impl KeyboardView {
    /// The view on `parent` (the window's content item, or a headless window's in tests).
    pub fn new(
        shell: &Shell,
        keyboard: &Rc<Keyboard>,
        profile: Rc<ScreenProfile>,
        parent: &Item,
    ) -> Rc<KeyboardView> {
        let theme = shell.theme.clone();
        let settings = shell.settings.clone();
        let screen_name = profile.screen.name.clone();
        let screen = profile.screen.clone();
        let root = parent.clone();
        let (win_width, win_height) = (root.width.clone(), root.height.clone());

        let style = cloned!(profile => Memo::new(move || {
            keyboard_size::style(profile.metrics.with(|metrics| metrics.diagonal))
        }));
        let desktop = cloned!(style => Memo::new(move || style.get() == KeyboardStyle::Desktop));
        let mode = cloned!(profile, settings, screen_name => Memo::new(move || {
            let diagonal = profile.metrics.with(|metrics| metrics.diagonal);
            settings.keyboard_modes.with(|modes| {
                keyboard_size::placement(diagonal, modes.get(&screen_name).map(String::as_str))
            })
        }));
        let framed = cloned!(mode => Memo::new(move || mode.get() == Mode::Frame));
        let shown_here = cloned!(screen_name => {
            let (shown, keyboard_screen) = (keyboard.shown.clone(), keyboard.screen.clone());
            Memo::new(move || shown.get() && keyboard_screen.get() == screen_name)
        });
        let docked_keys = cloned!(profile, screen => Memo::new(move || {
            keyboard_size::desktop_keys(
                screen.width.get(),
                screen.height.get(),
                profile.px_per_dp.get(),
                desktop_layout::ROWS,
                desktop_layout::UNITS,
            )
        }));
        let gesture_inset = cloned!(profile, desktop => Memo::new(move || {
            if desktop.get() {
                profile.bottom_band.get().max(profile.dp(MIN_GESTURE_BAND_DP))
            } else {
                profile.dp(keyboard_size::BOTTOM_PADDING_DP)
            }
        }));
        let inset_px = cloned!(profile, desktop, docked_keys, gesture_inset => Memo::new(move || {
            let metrics = profile.metrics.get();
            if desktop.get() {
                keyboard_size::desktop_frame_inset_px(&docked_keys.get(), gesture_inset.get(), metrics.scale)
            } else {
                keyboard_size::frame_inset_px(&Metrics {
                    width_dp: metrics.width_dp,
                    height_dp: metrics.height_dp,
                    smallest_dp: metrics.smallest_dp,
                    px_per_dp: metrics.px_per_dp,
                    scale: metrics.scale,
                })
            }
        }));
        let float_size = cloned!(profile, style => Memo::new(move || {
            let area = profile.work_area.get();
            float_size(style.get(), area.width, area.height, profile.px_per_dp.get())
        }));
        let work_area_rect = profile.work_area.clone();
        let resting_place = cloned!(profile, settings, screen_name, work_area_rect, float_size => Memo::new(move || {
            let size = float_size.get();
            settings.keyboard_positions.with(|all| {
                floating::place_for(
                    &positions_of(all),
                    &screen_name,
                    &work_area_rect.get(),
                    &LayoutSize::new(size.width, size.height),
                    profile.px_per_dp.get(),
                )
            })
        }));
        let dragging = Prop::new(false);
        let drag_place = Prop::new(Point::new(0.0, 0.0));
        let place = cloned!(dragging, drag_place, resting_place => Memo::new(move || {
            if dragging.get() { drag_place.get() } else { resting_place.get() }
        }));
        let window_y = cloned!(framed, screen, win_height => Memo::new(move || {
            if framed.get() { screen.height.get() - f64::from(win_height.get()) } else { 0.0 }
        }));
        let covered_rect = cloned!(shown_here, framed, screen, inset_px, place, float_size => Memo::new(move || {
            if !shown_here.get() {
                Rect::new(0.0, 0.0, 0.0, 0.0)
            } else if framed.get() {
                let inset = inset_px.get();
                Rect::new(0.0, screen.height.get() - inset, screen.width.get(), inset)
            } else {
                let (place, size) = (place.get(), float_size.get());
                Rect::new(place.x, place.y, size.width, size.height)
            }
        }));
        let published_inset = cloned!(shown_here, framed, inset_px => Memo::new(move || {
            if shown_here.get() && framed.get() { inset_px.get() } else { 0.0 }
        }));

        // The keyboard: the frame's bottom band in frame mode, a card with a handle when floating.
        let card = Item::new();
        card.set_debug_name("KeyboardWindow.card");
        root.add_child(&card);
        let card_rect = cloned!(framed, place, win_width, win_height, inset_px, float_size => Memo::new(move || {
            if framed.get() {
                let inset = inset_px.get();
                Rect::new(0.0, f64::from(win_height.get()) - inset, f64::from(win_width.get()), inset)
            } else {
                let (place, size) = (place.get(), float_size.get());
                Rect::new(place.x, place.y, size.width, size.height)
            }
        }));
        card.x
            .bind(cloned!(card_rect => move || card_rect.get().x as f32));
        card.y
            .bind(cloned!(card_rect => move || card_rect.get().y as f32));
        card.width
            .bind(cloned!(card_rect => move || card_rect.get().width as f32));
        card.height
            .bind(cloned!(card_rect => move || card_rect.get().height as f32));

        // The docked desktop keyboard's band: the frame's colour across the screen, its keys in the middle.
        let band = Rectangle::new();
        card.add_child(&band);
        band.anchors().fill(Some(&card));
        band.visible
            .bind(cloned!(framed, desktop => move || framed.get() && desktop.get()));
        band.color
            .bind(cloned!(theme => move || theme.surface_container.get()));

        // The floating card's surface and shadow (the frame mode's band is the panel's own background).
        let effect = MultiEffect::new();
        card.add_child(&effect.item);
        effect.item.anchors().fill(Some(&card));
        effect
            .item
            .visible
            .bind(cloned!(framed => move || !framed.get()));
        effect
            .shadow_enabled
            .bind(cloned!(framed => move || !framed.get()));
        effect
            .shadow_color
            .bind(cloned!(theme => move || Theme::with_alpha(theme.shadow.get(), SHADOW_ALPHA)));
        effect.shadow_blur.set(SHADOW_BLUR);
        effect
            .shadow_vertical_offset
            .bind(cloned!(profile => move || profile.dp(SHADOW_OFFSET_DP) as f32));
        let surface = Rectangle::new();
        effect.item.add_child(&surface);
        surface.anchors().fill(Some(&effect.item));
        surface.radius.bind(cloned!(profile => move || {
            profile
                .surface_radius(CARD_RADIUS_DP)
                .max(profile.cutout_radius.get()) as f32
        }));
        // The desktop keyboard's card has the band's colour, so that its functional keys keep their shape.
        surface.color.bind(cloned!(theme, desktop => move || {
            if desktop.get() {
                theme.surface_container.get()
            } else {
                theme.surface_container_high.get()
            }
        }));

        // The keys. `desktopKeys`: the docked keys when framed, the floating size's keys otherwise.
        let keys_metrics = cloned!(framed, docked_keys, float_size => Memo::new(move || {
            if framed.get() {
                docked_keys.get()
            } else {
                float_size.get().keys.unwrap_or_default()
            }
        }));
        let keys_place = cloned!(desktop, framed, keys_metrics, card_rect => Memo::new(move || {
            if !desktop.get() {
                return Point::new(0.0, 0.0);
            }
            let keys = keys_metrics.get();
            let x = if framed.get() {
                hyper_shell_logic::js::round((card_rect.get().width - keys.keys_width) / 2.0)
            } else {
                keys.padding
            };
            Point::new(x, keys.padding)
        }));
        let panel = KeyboardPanel::new(shell, profile.clone(), &card);
        panel
            .item
            .x
            .bind(cloned!(keys_place => move || keys_place.get().x as f32));
        panel
            .item
            .y
            .bind(cloned!(keys_place => move || keys_place.get().y as f32));
        panel
            .item
            .width
            .bind(cloned!(desktop, keys_metrics, card_rect => move || {
                if desktop.get() {
                    keys_metrics.get().keys_width as f32
                } else {
                    card_rect.get().width as f32
                }
            }));
        panel.item.height.bind(
            cloned!(desktop, framed, keys_metrics, card_rect, float_size => move || {
                if desktop.get() {
                    keys_metrics.get().keys_height as f32
                } else if framed.get() {
                    card_rect.get().height as f32
                } else {
                    float_size.get().keys_height as f32
                }
            }),
        );
        panel.style.bind(cloned!(style => move || style.get()));
        panel.docked.bind(cloned!(framed => move || framed.get()));
        {
            let content = keyboard.panel_content.clone();
            panel.content_type.bind(move || content.get());
        }
        {
            let auto_caps = keyboard.auto_caps_now.clone();
            panel.auto_caps.bind(move || auto_caps.get());
        }
        panel
            .bottom_inset
            .bind(cloned!(framed, desktop, gesture_inset => move || {
                if framed.get() && !desktop.get() { gesture_inset.get() } else { 0.0 }
            }));
        panel
            .show_gesture_handle
            .bind(cloned!(framed, desktop => move || framed.get() && !desktop.get()));
        panel
            .background_color
            .bind(cloned!(framed, desktop, theme => move || {
                if framed.get() && !desktop.get() {
                    theme.surface_container.get()
                } else {
                    Color::TRANSPARENT
                }
            }));

        // The docked desktop keyboard's gesture handle, in the band under its keys where the navigation handle is.
        let handle_bar = Rectangle::new();
        card.add_child(&handle_bar);
        handle_bar
            .visible
            .bind(cloned!(framed, desktop => move || framed.get() && desktop.get()));
        handle_bar.width.bind(cloned!(profile => move || {
            profile.dp(if profile.large_screen.get() { HANDLE_WIDTH_LARGE_DP } else { HANDLE_WIDTH_DP }) as f32
        }));
        handle_bar
            .height
            .bind(cloned!(profile => move || profile.dp(HANDLE_HEIGHT_DP) as f32));
        {
            let (height, profile) = (handle_bar.height.clone(), profile.clone());
            handle_bar
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        handle_bar
            .anchors()
            .horizontal_center(Some(card.horizontal_center()));
        {
            let (card_height, height, gesture_inset) = (
                card.height.clone(),
                handle_bar.height.clone(),
                gesture_inset.clone(),
            );
            handle_bar.y.bind(move || {
                card_height.get() - gesture_inset.get() as f32 / 2.0 - height.get() / 2.0
            });
        }
        handle_bar
            .color
            .bind(cloned!(theme => move || Theme::with_alpha(theme.surface_text.get(), 0.75)));

        // The floating keyboard's handle bar.
        let handle = FloatingHandle::new(shell, profile.clone(), &card);
        handle
            .item
            .visible
            .bind(cloned!(framed => move || !framed.get()));
        handle.item.x.set(0.0);
        handle
            .item
            .y
            .bind(cloned!(float_size => move || float_size.get().keys_height as f32));
        handle
            .item
            .width
            .bind(cloned!(card_rect => move || card_rect.get().width as f32));
        handle
            .item
            .height
            .bind(cloned!(float_size => move || float_size.get().handle_height as f32));
        handle
            .dragging
            .bind(cloned!(dragging => move || dragging.get()));

        // The window's height and input region.
        let implicit_height = cloned!(framed, inset_px, screen => {
            let headroom = panel.headroom.clone();
            Memo::new(move || {
                if framed.get() {
                    (inset_px.get() + headroom.get()).ceil()
                } else {
                    screen.height.get()
                }
            })
        });
        let input_region = cloned!(card_rect, keys_place => {
            let (more_panel, more_rect) = (panel.more_panel.clone(), panel.more_keys_rect.clone());
            Memo::new(move || {
                let card = card_rect.get();
                let mut region = vec![card];
                // `keys.mapToItem(win.contentItem, moreKeysRect.x, moreKeysRect.y)`, floored; the size ceiled + 1.
                let open = more_panel.with(Option::is_some);
                let more = more_rect.get();
                let keys = keys_place.get();
                let (x, y) = if open {
                    (card.x + keys.x + more.x, card.y + keys.y + more.y)
                } else {
                    (0.0, 0.0)
                };
                let (width, height) = if open {
                    (more.width.ceil() + 1.0, more.height.ceil() + 1.0)
                } else {
                    (0.0, 0.0)
                };
                region.push(Rect::new(x.floor(), y.floor(), width, height));
                region
            })
        });

        // One finger or the pointer moves the keyboard; the place is remembered when it lets go.
        let handle_pointer = PointHandler::new(&handle.item);
        handle_pointer.exclusive.set(true);

        let view = Rc::new(KeyboardView {
            screen_name: screen_name.clone(),
            profile: profile.clone(),
            style,
            desktop,
            mode,
            framed,
            shown_here,
            panel: panel.clone(),
            handle,
            docked_keys,
            gesture_inset,
            inset_px,
            float_size,
            work_area_rect,
            resting_place,
            dragging,
            drag_place,
            gesture_drag: Cell::new(false),
            place,
            window_y,
            covered_rect,
            published_inset,
            implicit_height,
            input_region,
            card_rect,
            keys_place,
            _card: card,
            _band: band,
            _surface: surface,
            _effect: effect,
            handle_bar,
            _handle_pointer: handle_pointer.clone(),
            subscriptions: RefCell::new(Vec::new()),
            keyboard: Rc::downgrade(keyboard),
            shell: shell.clone(),
        });

        let mut subscriptions = Vec::new();
        // The handle's MultiPointTouchArea.
        {
            let start = Rc::new(std::cell::Cell::new(Point::new(0.0, 0.0)));
            let start_place = Rc::new(std::cell::Cell::new(Point::new(0.0, 0.0)));
            let weak = Rc::downgrade(&view);
            let hyperwm = shell.services.hyperwm.clone();
            subscriptions.push(handle_pointer.pressed.connect(
                cloned!(start, start_place => move |event| {
                    let Some(view) = weak.upgrade() else {
                        return;
                    };
                    // HyperWM turns a finger resting half a second into a right click: the handle keeps it.
                    hyperwm.dispatch(CANCEL_LONG_PRESS_DISPATCH);
                    start.set(Point::new(
                        f64::from(event.window_position.x),
                        f64::from(event.window_position.y),
                    ));
                    start_place.set(view.resting_place.get_untracked());
                    view.drag_place.set(start_place.get());
                    view.dragging.set(true);
                }),
            ));
            let weak = Rc::downgrade(&view);
            subscriptions.push(handle_pointer.moved.connect(
                cloned!(start, start_place => move |event| {
                    let Some(view) = weak.upgrade() else {
                        return;
                    };
                    if !view.dragging.get_untracked() || view.gesture_drag.get() {
                        return;
                    }
                    let (start, from) = (start.get(), start_place.get());
                    view.drag_place.set(view.clamped(Point::new(
                        from.x + f64::from(event.window_position.x) - start.x,
                        from.y + f64::from(event.window_position.y) - start.y,
                    )));
                }),
            ));
            let weak = Rc::downgrade(&view);
            subscriptions.push(handle_pointer.released.connect(move |_| {
                let Some(view) = weak.upgrade() else {
                    return;
                };
                if !view.dragging.get_untracked() || view.gesture_drag.get() {
                    return;
                }
                let place = view.drag_place.get_untracked();
                view.move_to(place.x, place.y);
                view.dragging.set(false);
            }));
            let weak = Rc::downgrade(&view);
            subscriptions.push(handle_pointer.canceled.connect(move |()| {
                // The compositor cancels the finger's touch when it consumes the gesture: the gesture's drag goes on.
                if let Some(view) = weak.upgrade()
                    && !view.gesture_drag.get()
                {
                    view.dragging.set(false);
                }
            }));
        }
        // `onKeyAction: action => win.controller.keyAction(action)`.
        {
            let weak = Rc::downgrade(keyboard);
            subscriptions.push(panel.key_action.connect(move |action| {
                if let Some(keyboard) = weak.upgrade() {
                    keyboard.key_action(action);
                }
            }));
        }
        // `onPublishedInsetChanged`, `onCoveredRectChanged`.
        {
            let (state, name) = (shell.keyboard_state.clone(), screen_name.clone());
            subscriptions.push(view.published_inset.on_change(move |inset| {
                state.publish_frame_inset(&name, *inset);
            }));
            let (state, name) = (shell.keyboard_state.clone(), screen_name);
            subscriptions.push(view.covered_rect.on_change(move |rect| {
                state.publish_keyboard_rect(&name, Some(*rect));
            }));
        }
        *view.subscriptions.borrow_mut() = subscriptions;
        keyboard.add_view(&view);
        view
    }

    /// `Floating.clamp(place, workAreaRect, floatSize)`.
    fn clamped(&self, place: Point) -> Point {
        let size = self.float_size.get_untracked();
        floating::clamp(
            place,
            &self.work_area_rect.get_untracked(),
            &LayoutSize::new(size.width, size.height),
        )
    }

    /// `moveTo(x, y)`: the floating keyboard moved to (x, y) of the screen: clamped into the work area and remembered
    /// (`Settings.keyboard_positions`); returns the clamped place.
    pub fn move_to(&self, x: f64, y: f64) -> Point {
        let clamped = self.clamped(Point::new(x, y));
        let settings = &self.shell.settings;
        let remembered = floating::remember(
            &positions_of(&settings.keyboard_positions.get_untracked()),
            &self.screen_name,
            floating::to_dp(
                clamped,
                &self.work_area_rect.get_untracked(),
                self.profile.px_per_dp.get_untracked(),
            ),
        );
        settings
            .keyboard_positions
            .set(settings_positions(&remembered));
        clamped
    }

    /// The floating keyboard's handle in the screen's pixels, while the keyboard shows here floating (else `None`):
    /// where a finger drags it (the gesture hook of docs/SHELL-P7.md section 7.8 asks).
    pub(crate) fn handle_rect(&self) -> Option<Rect> {
        if !self.shown_here.get_untracked() || self.framed.get_untracked() {
            return None;
        }
        let card = self.card_rect.get_untracked();
        let size = self.float_size.get_untracked();
        Some(Rect::new(
            card.x,
            card.y + self.window_y.get_untracked() + size.keys_height,
            card.width,
            size.handle_height,
        ))
    }

    /// A drag of the handle by a gesture starts: the keyboard's place now, which the moves are measured from.
    pub(crate) fn begin_gesture_drag(&self) -> Point {
        let place = self.resting_place.get_untracked();
        self.drag_place.set(place);
        self.gesture_drag.set(true);
        self.dragging.set(true);
        place
    }

    /// The gesture moved by (`dx`, `dy`) since it began at `from`.
    pub(crate) fn gesture_drag_to(&self, from: Point, dx: f64, dy: f64) {
        if self.dragging.get_untracked() {
            self.drag_place
                .set(self.clamped(Point::new(from.x + dx, from.y + dy)));
        }
    }

    /// The gesture ended: the keyboard stays where it was let go (remembered), or goes back when `cancelled`.
    pub(crate) fn end_gesture_drag(&self, cancelled: bool) {
        self.gesture_drag.set(false);
        if !self.dragging.get_untracked() {
            return;
        }
        if !cancelled {
            let place = self.drag_place.get_untracked();
            self.move_to(place.x, place.y);
        }
        self.dragging.set(false);
    }

    /// `keysOrigin()`: the keys' top-left corner in the screen's pixels.
    pub fn keys_origin(&self) -> Point {
        let card = self.card_rect.get_untracked();
        let keys = self.keys_place.get_untracked();
        Point::new(
            card.x + keys.x,
            card.y + keys.y + self.window_y.get_untracked(),
        )
    }

    /// `Component.onDestruction`: no inset and no rect any more; the view leaves the controller.
    pub(crate) fn close(&self) {
        self.subscriptions.borrow_mut().clear();
        let state = &self.shell.keyboard_state;
        state.publish_frame_inset(&self.screen_name, 0.0);
        state.publish_keyboard_rect(&self.screen_name, None);
        if let Some(keyboard) = self.keyboard.upgrade() {
            keyboard.remove_view(self);
        }
    }
}

#[cfg(test)]
impl KeyboardView {
    /// The docked desktop keyboard's handle bar: (visible, width, height, y in the card).
    fn handle_bar(&self) -> (bool, f32, f32, f32) {
        let bar = &self.handle_bar;
        (
            bar.visible.get_untracked(),
            bar.width.get_untracked(),
            bar.height.get_untracked(),
            bar.y.get_untracked(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hyper_shell_logic::keyboard::more_keys::{Panel, PanelKey};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};

    const TABLET: &str =
        r#"{"touch": true, "pointer": false, "keyboard": true, "tabletMode": true}"#;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        keyboard: Rc<Keyboard>,
        window: HeadlessWindow,
        view: Rc<KeyboardView>,
    }

    /// A view of one screen of `width` × `height` with `diagonal` inches, its headless window as large as the screen
    /// (so that the window's and the screen's pixels are the same).
    fn fixture(diagonal: f64, width: f64, height: f64) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(TABLET.to_owned()),
            displays: Some(format!(r#"{{"HTK-1": {{"diagonal": {diagonal}}}}}"#)),
            screen_names: vec!["HTK-1".to_owned()],
            hooks: DevHooks {
                dev: true,
                ..DevHooks::default()
            },
            ..HeadlessOptions::default()
        });
        let keyboard = Keyboard::new(&shell).expect("the module");
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("HTK-1", width, height, 1.0));
        let window = HeadlessWindow::new(Size::new(width as f32, height as f32));
        let view = KeyboardView::new(&shell, &keyboard, profile, &window.content_item());
        window.frame(ms(1000));
        Fixture {
            shell,
            keyboard,
            window,
            view,
        }
    }

    fn floating(f: &Fixture) {
        let mut modes = std::collections::BTreeMap::new();
        modes.insert("HTK-1".to_owned(), "floating".to_owned());
        f.shell.settings.keyboard_modes.set(modes);
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn float_size_by_style() {
        // keyboardSize.js floatingSize: 420 dp wide at most, LatinIME's 205.6 dp of keys, a 24 dp handle.
        let android = float_size(KeyboardStyle::Android, 1900.0, 1000.0, 1.5);
        assert!(close(android.width, 630.0));
        assert!(close(android.keys_height, 205.6 * 1.5));
        assert!(close(android.handle_height, 36.0));
        assert!(close(android.height, 205.6 * 1.5 + 36.0));
        assert_eq!(android.keys, None);
        // desktopFloatingSize: three quarters of the work area's width at most, the keys with their padding.
        let desktop = float_size(KeyboardStyle::Desktop, 1366.0, 700.0, 0.75);
        let keys = keyboard_size::desktop_keys(
            0.75 * 1366.0,
            700.0,
            0.75,
            desktop_layout::ROWS,
            desktop_layout::UNITS,
        );
        assert_eq!(desktop.keys, Some(keys));
        assert!(close(desktop.width, keys.keys_width + 2.0 * keys.padding));
        assert!(close(
            desktop.keys_height,
            keys.keys_height + 2.0 * keys.padding
        ));
        assert!(close(desktop.handle_height, 24.0 * 0.75));
        assert!(close(
            desktop.height,
            desktop.keys_height + desktop.handle_height
        ));
    }

    #[test]
    fn mode_by_diagonal_and_keyboard_modes() {
        let phone = fixture(6.5, 720.0, 1280.0);
        assert_eq!(phone.view.style.get(), KeyboardStyle::Android);
        assert_eq!(phone.view.mode.get(), Mode::Frame);
        // LatinIME's keyboard keeps its place whatever the setting says.
        floating(&phone);
        assert_eq!(phone.view.mode.get(), Mode::Frame);
        let tablet = fixture(8.0, 1280.0, 800.0);
        assert_eq!(tablet.view.style.get(), KeyboardStyle::Android);
        assert_eq!(tablet.view.mode.get(), Mode::Floating);
        let laptop = fixture(13.3, 1366.0, 768.0);
        assert!(laptop.view.desktop.get());
        assert_eq!(laptop.view.mode.get(), Mode::Frame);
        assert!(laptop.view.framed.get());
        floating(&laptop);
        assert_eq!(laptop.view.mode.get(), Mode::Floating);
        assert!(!laptop.view.framed.get());
    }

    #[test]
    fn the_docked_insets() {
        // LatinIME's: keyboardSize.js frameInsetPx of the screen's metrics.
        let phone = fixture(6.5, 720.0, 1280.0);
        let metrics = phone.view.profile.metrics.get();
        let expected = keyboard_size::frame_inset_px(&Metrics {
            width_dp: metrics.width_dp,
            height_dp: metrics.height_dp,
            smallest_dp: metrics.smallest_dp,
            px_per_dp: metrics.px_per_dp,
            scale: metrics.scale,
        });
        assert!(close(phone.view.inset_px.get(), expected));
        assert!(close(
            phone.view.gesture_inset.get(),
            phone.view.profile.dp(keyboard_size::BOTTOM_PADDING_DP)
        ));
        // The desktop keyboard's: its docked keys, their padding and the gesture band max(bottomBand, dp(8)).
        let laptop = fixture(13.3, 1366.0, 768.0);
        let profile = &laptop.view.profile;
        let keys = keyboard_size::desktop_keys(
            1366.0,
            768.0,
            profile.px_per_dp.get(),
            desktop_layout::ROWS,
            desktop_layout::UNITS,
        );
        assert_eq!(laptop.view.docked_keys.get(), keys);
        let gesture = profile.bottom_band.get().max(profile.dp(8.0));
        assert!(close(laptop.view.gesture_inset.get(), gesture));
        assert!(close(
            laptop.view.inset_px.get(),
            keyboard_size::desktop_frame_inset_px(&keys, gesture, profile.metrics.get().scale)
        ));
    }

    #[test]
    fn the_covered_rect_and_the_inset_are_published_while_it_shows_here() {
        let f = fixture(6.5, 720.0, 1280.0);
        let state = f.shell.keyboard_state.clone();
        assert_eq!(f.view.covered_rect.get(), Rect::new(0.0, 0.0, 0.0, 0.0));
        assert_eq!(f.view.published_inset.get(), 0.0);
        f.keyboard.ipc_fake("HTK-1", "normal");
        assert!(f.view.shown_here.get());
        let inset = f.view.inset_px.get();
        assert_eq!(
            f.view.covered_rect.get(),
            Rect::new(0.0, 1280.0 - inset, 720.0, inset)
        );
        assert_eq!(f.view.published_inset.get(), inset);
        assert_eq!(state.frame_inset("HTK-1"), inset);
        assert_eq!(
            state.keyboard_rect("HTK-1"),
            Some(Rect::new(0.0, 1280.0 - inset, 720.0, inset))
        );
        // Shown on another screen: nothing here.
        f.keyboard.ipc_fake("HTK-2", "normal");
        assert!(!f.view.shown_here.get());
        assert_eq!(state.frame_inset("HTK-1"), 0.0);
        assert_eq!(state.keyboard_rect("HTK-1"), None);
        // Closing publishes nothing any more.
        f.keyboard.ipc_fake("HTK-1", "normal");
        assert_eq!(state.frame_inset("HTK-1"), inset);
        f.view.close();
        assert_eq!(state.frame_inset("HTK-1"), 0.0);
        assert_eq!(state.keyboard_rect("HTK-1"), None);
        assert!(f.keyboard.shown_view().is_none());
    }

    #[test]
    fn floating_it_publishes_only_its_rect() {
        let f = fixture(8.0, 1280.0, 800.0);
        f.keyboard.ipc_fake("HTK-1", "normal");
        let size = f.view.float_size.get();
        let area = f.view.work_area_rect.get();
        let place = floating::default_place(
            &area,
            &LayoutSize::new(size.width, size.height),
            f.view.profile.px_per_dp.get(),
        );
        assert_eq!(f.view.resting_place.get(), place);
        assert_eq!(
            f.view.covered_rect.get(),
            Rect::new(place.x, place.y, size.width, size.height)
        );
        assert_eq!(f.view.published_inset.get(), 0.0);
        assert_eq!(f.shell.keyboard_state.frame_inset("HTK-1"), 0.0);
        assert_eq!(f.view.implicit_height.get(), 800.0);
        assert_eq!(f.view.window_y.get(), 0.0);
        // The keys' origin is the card's corner.
        assert_eq!(f.view.keys_origin(), place);
    }

    #[test]
    fn move_to_clamps_and_remembers_in_dp() {
        let f = fixture(8.0, 1280.0, 800.0);
        let area = f.view.work_area_rect.get();
        let size = f.view.float_size.get();
        let px_per_dp = f.view.profile.px_per_dp.get();
        let clamped = f.view.move_to(10_000.0, -10_000.0);
        assert_eq!(
            clamped,
            Point::new(area.x + area.width - size.width, area.y)
        );
        let stored = f.shell.settings.keyboard_positions.get()["HTK-1"];
        // floating.js remember: dp from the work area's corner, rounded to a tenth.
        let dp = floating::to_dp(clamped, &area, px_per_dp);
        assert!(close(stored.x, (dp.x * 10.0).round() / 10.0));
        assert!(close(stored.y, (dp.y * 10.0).round() / 10.0));
        // The resting place follows the remembered one.
        assert!(close(f.view.resting_place.get().y, area.y));
    }

    #[test]
    fn the_input_region_is_the_card_and_the_open_panel_of_more_keys() {
        let f = fixture(6.5, 720.0, 1280.0);
        f.keyboard.ipc_fake("HTK-1", "normal");
        let inset = f.view.inset_px.get();
        assert_eq!(
            f.view.input_region.get(),
            [
                Rect::new(0.0, 1280.0 - inset, 720.0, inset),
                Rect::new(0.0, 0.0, 0.0, 0.0)
            ]
        );
        let panel = Panel {
            x: 10.25,
            y: -60.5,
            width: 100.5,
            height: 50.2,
            columns: 2,
            rows: 1,
            keys: vec![PanelKey {
                label: "ę".to_owned(),
                code: "ę".to_owned(),
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 50.0,
                index: 0,
            }],
            default_index: 0,
        };
        f.view.panel.more_panel.set(Some(panel));
        let more = f.view.panel.more_keys_rect.get();
        let region = f.view.input_region.get();
        assert_eq!(region[0], Rect::new(0.0, 1280.0 - inset, 720.0, inset));
        assert_eq!(
            region[1],
            Rect::new(
                more.x.floor(),
                (1280.0 - inset + more.y).floor(),
                more.width.ceil() + 1.0,
                more.height.ceil() + 1.0
            )
        );
    }

    #[test]
    fn the_window_height_holds_the_keys_and_the_headroom() {
        let f = fixture(6.5, 720.0, 1280.0);
        assert_eq!(
            f.view.implicit_height.get(),
            (f.view.inset_px.get() + f.view.panel.headroom.get()).ceil()
        );
        // The window is as tall as the screen here: it stands at y 0.
        assert_eq!(f.view.window_y.get(), 0.0);
    }

    #[test]
    fn keys_origin_of_the_docked_keyboards() {
        let phone = fixture(6.5, 720.0, 1280.0);
        let inset = phone.view.inset_px.get();
        assert_eq!(phone.view.keys_origin(), Point::new(0.0, 1280.0 - inset));
        let laptop = fixture(13.3, 1366.0, 768.0);
        let keys = laptop.view.docked_keys.get();
        let inset = laptop.view.inset_px.get();
        // `Math.round((parent.width - desktopKeys.keysWidth) / 2)`, `desktopKeys.padding`.
        assert_eq!(
            laptop.view.keys_origin(),
            Point::new(
                hyper_shell_logic::js::round((1366.0 - keys.keys_width) / 2.0),
                768.0 - inset + keys.padding
            )
        );
        floating(&laptop);
        let place = laptop.view.place.get();
        let keys = laptop.view.float_size.get().keys.unwrap();
        assert_eq!(
            laptop.view.keys_origin(),
            Point::new(place.x + keys.padding, place.y + keys.padding)
        );
    }

    #[test]
    fn the_docked_desktop_band_has_the_handle() {
        let f = fixture(13.3, 1366.0, 768.0);
        let profile = f.view.profile.clone();
        let inset = f.view.inset_px.get();
        let gesture = f.view.gesture_inset.get();
        let (visible, width, height, y) = f.view.handle_bar();
        assert!(visible);
        let expected_width = profile.dp(if profile.large_screen.get() {
            220.0
        } else {
            108.0
        });
        assert!(close(f64::from(width), expected_width));
        assert!(close(f64::from(height), profile.dp(4.0)));
        assert!(close(
            f64::from(y),
            inset - gesture / 2.0 - profile.dp(4.0) / 2.0
        ));
        // Floating: no band handle.
        floating(&f);
        assert!(!f.view.handle_bar().0);
        // LatinIME's keyboard draws its own handle: no bar.
        let phone = fixture(6.5, 720.0, 1280.0);
        assert!(!phone.view.handle_bar().0);
    }

    #[test]
    fn the_handle_drags_the_floating_keyboard_and_remembers_where_it_let_go() {
        let f = fixture(8.0, 1280.0, 800.0);
        f.keyboard.ipc_fake("HTK-1", "normal");
        f.window.frame(ms(1100));
        let start = f.view.place.get();
        let size = f.view.float_size.get();
        // The handle bar under the keys.
        let at = hypertk::core::geom::Point::new(
            (start.x + size.width / 2.0) as f32,
            (start.y + size.keys_height + size.handle_height / 2.0) as f32,
        );
        f.window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1200));
        assert!(f.view.dragging.get());
        assert!(f.view.handle.dragging.get());
        assert!(
            f.shell
                .services
                .hyperwm
                .dispatched()
                .contains(&CANCEL_LONG_PRESS_DISPATCH.to_owned())
        );
        let moved = hypertk::core::geom::Point::new(at.x - 100.0, at.y - 50.0);
        f.window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            moved,
            ms(1250),
        );
        let expected = f.view.clamped(Point::new(start.x - 100.0, start.y - 50.0));
        assert_eq!(f.view.place.get(), expected);
        f.window
            .motion(MotionAction::Up, DeviceClass::TouchScreen, moved, ms(1300));
        assert!(!f.view.dragging.get());
        assert!(
            f.shell
                .settings
                .keyboard_positions
                .get()
                .contains_key("HTK-1")
        );
        let rest = f.view.resting_place.get();
        assert!((rest.x - expected.x).abs() < 0.2 && (rest.y - expected.y).abs() < 0.2);
    }
    /// The compositor with one output of the fixture's size.
    fn compositor_of(width: f64, height: f64) -> hypertk::embedded::services::Compositor {
        use crate::services::input_method::testing::{compositor, output};
        let mut snapshot = hypertk::embedded::contract::Snapshot::default();
        snapshot.outputs = vec![output(1, "HTK-1", 0.0, 0.0, width, height)];
        compositor(snapshot).1
    }

    fn gesture(
        id: u64,
        phase: hypertk::embedded::contract::gesture::GesturePhase,
        kind: hypertk::embedded::contract::gesture::GestureKind,
        at: (f64, f64),
    ) -> hypertk::embedded::contract::gesture::GestureEvent {
        use hypertk::embedded::contract::gesture::{GestureEvent, GestureSource};
        let mut event = GestureEvent::new(0, GestureSource::Touchscreen, kind, phase);
        event.id = id;
        event.origin = hypertk::embedded::contract::geometry::Point { x: at.0, y: at.1 };
        event
    }

    #[test]
    fn a_gesture_that_begins_on_the_floating_handle_drags_the_keyboard() {
        use hypertk::embedded::contract::InputDisposition::Consume;
        use hypertk::embedded::contract::gesture::{GestureKind, GesturePhase, ScreenEdge};

        use crate::keyboard::embedded_gesture::handle;

        let f = fixture(8.0, 1280.0, 800.0);
        f.keyboard.ipc_fake("HTK-1", "normal");
        f.window.frame(ms(1100));
        let compositor = compositor_of(1280.0, 800.0);
        let rect = f
            .view
            .handle_rect()
            .expect("the keyboard floats and shows here");
        let on_handle = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let start = f.view.place.get();
        let long_press = GestureKind::LongPress { fingers: 1 };

        // A finger resting on the handle: the keyboard's, and not the right click the compositor would make of it.
        let size = f.view.float_size.get();
        let touch = hypertk::core::geom::Point::new(
            (start.x + size.width / 2.0) as f32,
            (start.y + size.keys_height + size.handle_height / 2.0) as f32,
        );
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            touch,
            ms(1200),
        );
        let begin = gesture(5, GesturePhase::Begin, long_press, on_handle);
        assert_eq!(handle(&compositor, &begin), Some(Consume));
        assert!(f.view.dragging.get());
        // The compositor cancels the finger's touch once it consumed the gesture: the drag goes on.
        f.window.motion(
            MotionAction::Cancel,
            DeviceClass::TouchScreen,
            touch,
            ms(1400),
        );
        assert!(f.view.dragging.get(), "the touch's cancel ends no drag");
        let mut update = gesture(5, GesturePhase::Update, long_press, on_handle);
        update.offset = hypertk::embedded::contract::geometry::Point {
            x: -100.0,
            y: -50.0,
        };
        assert_eq!(handle(&compositor, &update), Some(Consume));
        assert_eq!(
            f.view.place.get(),
            f.view.clamped(Point::new(start.x - 100.0, start.y - 50.0))
        );
        let end = gesture(5, GesturePhase::End, long_press, on_handle);
        assert_eq!(handle(&compositor, &end), Some(Consume));
        assert!(!f.view.dragging.get());
        assert!(
            f.shell
                .settings
                .keyboard_positions
                .get()
                .contains_key("HTK-1")
        );
        // Over: the gesture's steps are nobody's now.
        assert_eq!(handle(&compositor, &update), None);

        // A cancelled gesture lets the keyboard go back where it was.
        let moved = f.view.resting_place.get();
        // The keyboard stands where it was let go: the handle with it.
        let rect = f.view.handle_rect().expect("still floating and shown");
        let on_handle = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let begin = gesture(6, GesturePhase::Begin, long_press, on_handle);
        assert_eq!(handle(&compositor, &begin), Some(Consume));
        let mut update = gesture(6, GesturePhase::Update, long_press, on_handle);
        update.offset = hypertk::embedded::contract::geometry::Point { x: 30.0, y: 0.0 };
        handle(&compositor, &update);
        handle(
            &compositor,
            &gesture(6, GesturePhase::Cancel, long_press, on_handle),
        );
        assert!(!f.view.dragging.get());
        assert_eq!(f.view.resting_place.get(), moved);

        // Not the keyboard's: off the handle, two fingers, the bottom edge's swipe.
        let off = gesture(7, GesturePhase::Begin, long_press, (5.0, 5.0));
        assert_eq!(handle(&compositor, &off), None);
        let two = GestureKind::LongPress { fingers: 2 };
        assert_eq!(
            handle(
                &compositor,
                &gesture(8, GesturePhase::Begin, two, on_handle)
            ),
            None
        );
        let bottom = GestureKind::EdgeSwipe {
            edge: ScreenEdge::Bottom,
            fingers: 1,
        };
        assert_eq!(
            handle(
                &compositor,
                &gesture(9, GesturePhase::Begin, bottom, on_handle)
            ),
            None
        );
        assert!(!f.view.dragging.get());
    }

    #[test]
    fn a_gesture_that_is_not_a_touchscreens_on_this_floating_handle_is_not_the_keyboards() {
        use hypertk::embedded::contract::OutputId;
        use hypertk::embedded::contract::gesture::{GestureKind, GesturePhase, GestureSource};

        use crate::keyboard::embedded_gesture::handle;
        use crate::services::input_method::testing::{compositor, output};

        let f = fixture(8.0, 1280.0, 800.0);
        f.keyboard.ipc_fake("HTK-1", "normal");
        f.window.frame(ms(1100));
        let mut snapshot = hypertk::embedded::contract::Snapshot::default();
        snapshot.outputs = vec![
            output(1, "HTK-1", 0.0, 0.0, 1280.0, 800.0),
            output(2, "HTK-2", 1280.0, 0.0, 1280.0, 800.0),
        ];
        let compositor = compositor(snapshot).1;
        let rect = f
            .view
            .handle_rect()
            .expect("the keyboard floats and shows here");
        let on_handle = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let long_press = GestureKind::LongPress { fingers: 1 };

        // A touchpad's gesture over the handle's place: not a finger on the handle.
        let mut touchpad = gesture(1, GesturePhase::Begin, long_press, on_handle);
        touchpad.source = GestureSource::Touchpad;
        assert_eq!(handle(&compositor, &touchpad), None);

        // The handle's place on the other output (named by the event, then by the point): the other screen's keyboard.
        let mut named = gesture(2, GesturePhase::Begin, long_press, on_handle);
        named.output = Some(OutputId(2));
        assert_eq!(handle(&compositor, &named), None);
        let beside = gesture(
            3,
            GesturePhase::Begin,
            long_press,
            (on_handle.0 + 1280.0, on_handle.1),
        );
        assert_eq!(handle(&compositor, &beside), None);
        assert!(!f.view.dragging.get());

        // A docked keyboard has no handle.
        let phone = fixture(6.5, 720.0, 1280.0);
        phone.keyboard.ipc_fake("HTK-1", "normal");
        phone.window.frame(ms(1100));
        assert!(phone.view.handle_rect().is_none());
        let compositor = compositor_of(720.0, 1280.0);
        assert_eq!(
            handle(
                &compositor,
                &gesture(4, GesturePhase::Begin, long_press, (360.0, 1200.0))
            ),
            None
        );
        assert!(!phone.view.dragging.get());
    }
}
