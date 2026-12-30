// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsTile.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `QsEditState` is the singleton `QsEditState::instance()`; `editKey(event)` takes a `KeyEvent` and is also
// reachable as `edit_key_with(keysym, shift)` for the dev IPC's played keys (a made-up KeyEvent needs a surface). The
// focus's `Reveal.reveal` (scrolling the Flickable around the tile to it) is ShadeScreen's, which owns the Flickables
// quick settings scroll in and watches its window's focus for the tiles. HyperTK's DragHandler has no cancel signal,
// so the handle's drag is a `ResizeDrag`: it forwards the handle's events to a DragHandler and emits `canceled` before
// that drag ends by a cancel, which throws the width away as the QML's `onCanceled: root.resizeWidth = -1` does.
//
// Owner: p2-quick-settings.

use std::rc::Rc;

use hyper_shell_logic::shade::qs_edit::Direction;
use hyper_shell_logic::shade::shade_layout::Dimensions;
use hypertk::a11y::Role;
use hypertk::anim::Easing;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::handlers::{DragAxisConfig, Handler, PointerEvent, Response};
use hypertk::input::{Button, Buttons, CursorShape, DeviceSet, Keysym};
use hypertk::text::Elide;
use hypertk::{
    Anim, Column, DragHandler, GesturePolicy, HoverHandler, Item, Memo, Prop, Rectangle, Signal,
    TapHandler, Text,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::shade::qs_edit_state::QsEditState;
use crate::shade::quick_settings_model::{TileView, cloned};
use crate::widgets::icon::{Icon, MEDIUM, pixel_size, text};

/// One tile of the grid: large (icon and labels, the icon a separate toggle when the tile has details) or small (the
/// icon); in the edit mode selectable, with its resize handle.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsTile {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `tile`.
    pub tile: Prop<Option<TileView>>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `editing`.
    pub editing: Prop<bool>,
    /// `selected`.
    pub selected: Prop<bool>,
    /// `placeholder`.
    pub placeholder: Prop<bool>,
    /// `columns`.
    pub columns: Prop<usize>,
    /// `cellWidth`.
    pub cell_width: Prop<f64>,
    /// `spacing`.
    pub spacing: Prop<f64>,
    /// `resizeWidth`: -1 while not resizing.
    pub resize_width: Prop<f64>,
    /// `large`.
    pub large: Memo<bool>,
    /// `hasDetails`.
    pub has_details: Memo<bool>,
    /// `dualTarget`.
    pub dual_target: Memo<bool>,
    /// `active`.
    pub active: Memo<bool>,
    /// `available`.
    pub available: Memo<bool>,
    /// `tileRadius`.
    pub tile_radius: Memo<f64>,
    /// `background`.
    pub background: Memo<Color>,
    /// `detailsRequested(name)`.
    pub details_requested: Signal<String>,
    /// `focusMoveRequested(direction)`.
    pub focus_move_requested: Signal<String>,
    parts: Parts,
}

/// The tile's elements and handlers, kept for its life (the tests read some of them).
#[allow(
    dead_code,
    reason = "kept alive with the tile; the tests read some of them"
)]
struct Parts {
    body: Rectangle,
    _state_layer: Rectangle,
    _selection: Rectangle,
    _focus_ring: Rectangle,
    icon_target: Rectangle,
    _icon_layer: Rectangle,
    icon: Rc<Icon>,
    labels: Column,
    label: Text,
    secondary: Text,
    chevron: Rc<Icon>,
    handle: Item,
    _handle_pill: Rectangle,
    _icon_hover: HoverHandler,
    icon_tap: TapHandler,
    _body_hover: HoverHandler,
    body_tap: TapHandler,
    _handle_hover: HoverHandler,
    _handle_tap: TapHandler,
    _handle_drag: Rc<ResizeDrag>,
}

/// The handle's `DragHandler` with its `onCanceled`. HyperTK's DragHandler has no cancel signal, so the drag is
/// attached to an item outside the tree and this handler, attached to the handle, forwards the handle's events to it;
/// a cancel (the gesture taken away, the window losing the pointer) emits `canceled` before the drag ends.
struct ResizeDrag {
    drag: DragHandler,
    _host: Item,
    canceled: Signal<()>,
}

impl ResizeDrag {
    fn new(handle: &Item) -> Rc<ResizeDrag> {
        let host = Item::new();
        let drag = DragHandler::new(&host);
        let resize = Rc::new(ResizeDrag {
            drag,
            _host: host,
            canceled: Signal::new(),
        });
        handle.handlers().add(resize.clone());
        resize
    }
}

impl Handler for ResizeDrag {
    fn devices(&self) -> DeviceSet {
        self.drag.devices()
    }

    fn is_enabled(&self) -> bool {
        self.drag.is_enabled()
    }

    fn handle(&self, event: &PointerEvent<'_>) -> Response {
        self.drag.handle(event)
    }

    fn intercept(&self, event: &PointerEvent<'_>) -> bool {
        self.drag.intercept(event)
    }

    fn cancel(&self) {
        self.canceled.emit(());
        Handler::cancel(&*self.drag);
    }

    fn is_passive(&self) -> bool {
        self.drag.is_passive()
    }

    fn deadline(&self) -> Option<std::time::Duration> {
        self.drag.deadline()
    }

    fn on_time(&self, now: std::time::Duration) {
        self.drag.on_time(now);
    }

    fn cursor_shape(&self) -> Option<CursorShape> {
        Handler::cursor_shape(&*self.drag)
    }
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsTile>>>` changes when the object does).
impl PartialEq for QsTile {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsTile {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, dims: Memo<Dimensions>) -> Rc<QsTile> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let tile: Prop<Option<TileView>> = Prop::new(None);
        let editing = Prop::new(false);
        let selected = Prop::new(false);
        let placeholder = Prop::new(false);
        let columns = Prop::new(4_usize);
        let cell_width = {
            let width = item.width.clone();
            Prop::bound(move || f64::from(width.get()))
        };
        let spacing = Prop::new(0.0_f64);
        let resize_width = Prop::new(-1.0_f64);

        let large =
            Memo::new(cloned!(tile => move || tile.with(|t| t.as_ref().map_or(1, |t| t.span)) > 1));
        let has_details = Memo::new(cloned!(tile => move || {
            tile.with(|t| t.as_ref().is_some_and(|t| !t.details.is_empty()))
        }));
        let dual_target = Memo::new(cloned!(editing, large, has_details, tile => move || {
            !editing.get()
                && large.get()
                && has_details.get()
                && tile.with(|t| t.as_ref().is_none_or(|t| t.toggles))
        }));
        let active = Memo::new(cloned!(editing, tile => move || {
            !editing.get() && tile.with(|t| t.as_ref().is_some_and(|t| t.active))
        }));
        let available = Memo::new(cloned!(editing, tile => move || {
            editing.get() || tile.with(|t| t.as_ref().is_none_or(|t| t.available))
        }));
        let tile_radius = {
            let (height, profile, dims, active, available) = (
                item.height.clone(),
                profile.clone(),
                dims.clone(),
                active.clone(),
                available.clone(),
            );
            Memo::new(move || {
                let dims = dims.get();
                let radius = if active.get() && available.get() {
                    dims.active_tile_radius
                } else {
                    dims.inactive_tile_radius
                };
                (f64::from(height.get()) / 2.0).min(profile.radius(radius, f64::from(height.get())))
            })
        };
        // Tile.kt TileDefaults: activeTileColors, activeDualTargetTileColors, inactiveDualTargetTileColors,
        // inactiveTileColors.
        let background = Memo::new(cloned!(theme, available, active, dual_target => move || {
            if !available.get() {
                theme.surface_container_high.get()
            } else if active.get() && !dual_target.get() {
                theme.primary.get()
            } else {
                theme.surface_container_highest.get()
            }
        }));
        let icon_background = Memo::new(cloned!(theme, available, active, dual_target => move || {
            if !available.get() {
                Color::TRANSPARENT
            } else if active.get() {
                theme.primary.get()
            } else if dual_target.get() {
                theme.surface_bright.get()
            } else {
                Color::TRANSPARENT
            }
        }));
        let icon_color = Memo::new(cloned!(theme, available, active => move || {
            if !available.get() {
                Theme::with_alpha(theme.surface_text.get(), 0.38)
            } else if active.get() {
                theme.primary_text.get()
            } else {
                theme.surface_text.get()
            }
        }));
        let label_color = Memo::new(cloned!(theme, available, active, dual_target => move || {
            if !available.get() {
                Theme::with_alpha(theme.surface_text.get(), 0.38)
            } else if active.get() && !dual_target.get() {
                theme.primary_text.get()
            } else {
                theme.surface_text.get()
            }
        }));
        let details_requested: Signal<String> = Signal::new();
        let focus_move_requested: Signal<String> = Signal::new();

        item.opacity
            .bind(cloned!(placeholder => move || if placeholder.get() { 0.3 } else { 1.0 }));
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        accessible.name.bind(cloned!(editing, tile => move || {
            let (label, secondary) = tile.with(|t| {
                t.as_ref()
                    .map(|t| (t.label.clone(), t.secondary.clone()))
                    .unwrap_or_default()
            });
            if editing.get() {
                label
            } else {
                format!("{label}, {secondary}")
            }
        }));
        accessible
            .description
            .bind(cloned!(editing, selected => move || {
                if editing.get() && selected.get() {
                    "Selected".to_owned()
                } else {
                    String::new()
                }
            }));

        let body = Rectangle::new();
        item.add_child(&body);
        body.anchors().fill(Some(&item));
        body.radius
            .bind(cloned!(tile_radius => move || tile_radius.get() as f32));
        body.color
            .bind(cloned!(background => move || background.get()));
        body.radius
            .behavior(Anim::duration_ms(250).easing(Easing::OutCubic));
        body.color.behavior(Anim::duration_ms(200));

        // The state layer: lighter or darker under a pointer and while pressed (Material 3).
        let state_layer = Rectangle::new();
        body.add_child(&state_layer);
        state_layer.anchors().fill(Some(&body));
        {
            let radius = body.radius.clone();
            state_layer.radius.bind(move || radius.get());
        }
        state_layer
            .color
            .bind(cloned!(label_color => move || label_color.get()));

        // The edit mode's selection, and the keyboard focus ring outside it.
        let selection = Rectangle::new();
        item.add_child(&selection);
        selection.anchors().fill(Some(&item));
        {
            let (profile, margins) = (profile.clone(), selection.anchors().margins.clone());
            margins.bind(move || -profile.dp(4.0) as f32);
        }
        selection.radius.bind(
            cloned!(tile_radius, profile => move || (tile_radius.get() + profile.dp(4.0)) as f32),
        );
        selection.color.set(Color::TRANSPARENT);
        selection
            .border_width
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        selection
            .border_color
            .bind(cloned!(theme => move || theme.primary.get()));
        selection
            .visible
            .bind(cloned!(editing, selected => move || editing.get() && selected.get()));

        let focus_ring = Rectangle::new();
        item.add_child(&focus_ring);
        focus_ring.anchors().fill(Some(&item));
        let gap = Memo::new(cloned!(profile, editing, selected => move || {
            profile.dp(if editing.get() && selected.get() { 7.0 } else { 3.0 })
        }));
        {
            let (gap, margins) = (gap.clone(), focus_ring.anchors().margins.clone());
            margins.bind(move || -gap.get() as f32);
        }
        focus_ring
            .radius
            .bind(cloned!(tile_radius, gap => move || (tile_radius.get() + gap.get()) as f32));
        focus_ring.color.set(Color::TRANSPARENT);
        focus_ring
            .border_width
            .bind(cloned!(profile => move || profile.dp(2.0) as f32));
        focus_ring
            .border_color
            .bind(cloned!(theme => move || theme.secondary.get()));
        {
            let focus = item.active_focus();
            focus_ring.visible.bind(move || focus.get());
        }

        // The icon, in its own target on a two-part tile.
        let icon_target = Rectangle::new();
        item.add_child(&icon_target);
        {
            let (large, profile, dims, width, own_width) = (
                large.clone(),
                profile.clone(),
                dims.clone(),
                item.width.clone(),
                icon_target.width.clone(),
            );
            icon_target.x.bind(move || {
                if large.get() {
                    profile.dp(dims.get().start_padding) as f32
                } else {
                    (width.get() - own_width.get()) / 2.0
                }
            });
        }
        icon_target
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let (large, profile, dims, height) = (
                large.clone(),
                profile.clone(),
                dims.clone(),
                item.height.clone(),
            );
            let side = move || {
                if large.get() {
                    profile.dp(dims.get().toggle_target) as f32
                } else {
                    height.get()
                }
            };
            let side2 = side.clone();
            icon_target.width.bind(side);
            icon_target.height.bind(side2);
        }
        {
            let (height, profile, dims, active) = (
                icon_target.height.clone(),
                profile.clone(),
                dims.clone(),
                active.clone(),
            );
            icon_target.radius.bind(move || {
                let dims = dims.get();
                let radius = if active.get() {
                    dims.active_icon_radius
                } else {
                    dims.inactive_icon_radius
                };
                (f64::from(height.get()) / 2.0).min(profile.radius(radius, f64::from(height.get())))
                    as f32
            });
        }
        icon_target
            .color
            .bind(cloned!(dual_target, icon_background => move || {
                if dual_target.get() {
                    icon_background.get()
                } else {
                    Color::TRANSPARENT
                }
            }));
        icon_target
            .radius
            .behavior(Anim::duration_ms(250).easing(Easing::OutCubic));
        icon_target.color.behavior(Anim::duration_ms(200));

        let icon_layer = Rectangle::new();
        icon_target.add_child(&icon_layer);
        icon_layer.anchors().fill(Some(&icon_target));
        {
            let radius = icon_target.radius.clone();
            icon_layer.radius.bind(move || radius.get());
        }
        icon_layer
            .visible
            .bind(cloned!(dual_target => move || dual_target.get()));
        icon_layer
            .color
            .bind(cloned!(icon_color => move || icon_color.get()));

        let icon = Icon::new(shell);
        icon_target.add_child(&icon.item);
        icon.item.anchors().center_in(Some(&icon_target));
        icon.name.bind(cloned!(tile => move || tile.with(|t| t.as_ref().map(|t| t.icon.clone()).unwrap_or_default())));
        icon.size.bind(cloned!(profile, dims, large => move || {
            let dims = dims.get();
            profile.dp(if large.get() { dims.large_icon_size } else { dims.icon_size })
        }));
        icon.color.bind(
            cloned!(dual_target, large, icon_color, label_color => move || {
                if dual_target.get() || !large.get() {
                    icon_color.get()
                } else {
                    label_color.get()
                }
            }),
        );
        icon.filled.bind(cloned!(active, tile => move || {
            active.get() && !tile.with(|t| t.as_ref().is_some_and(|t| t.outline))
        }));

        let icon_hover = HoverHandler::new(&icon_target);
        icon_hover
            .enabled
            .bind(cloned!(dual_target => move || dual_target.get()));
        icon_hover.accepted_devices.set(DeviceSet::POINTER);
        icon_hover.cursor_shape.set(Some(CursorShape::Pointer));
        let icon_tap = TapHandler::new(&icon_target);
        icon_tap
            .enabled
            .bind(cloned!(dual_target, editing => move || dual_target.get() && !editing.get()));
        // Taken alone: the tap does not also reach the tile's body.
        icon_tap
            .gesture_policy
            .set(GesturePolicy::ReleaseWithinBounds);
        {
            let (pressed, hovered) = (icon_tap.pressed.clone(), icon_hover.hovered.clone());
            icon_layer.opacity.bind(move || {
                if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }

        // CommonTile.kt: a chevron 12 dp from the end, on a tile with details.
        let chevron = Icon::new(shell);
        item.add_child(&chevron.item);
        chevron
            .item
            .visible
            .bind(cloned!(large, dual_target => move || large.get() && dual_target.get()));
        {
            let (width, own, profile) = (
                item.width.clone(),
                chevron.item.width.clone(),
                profile.clone(),
            );
            chevron
                .item
                .x
                .bind(move || width.get() - own.get() - profile.dp(12.0) as f32);
        }
        chevron
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        chevron.name.set("chevron_right".to_owned());
        chevron
            .size
            .bind(cloned!(profile => move || profile.dp(18.0)));
        chevron
            .color
            .bind(cloned!(label_color => move || label_color.get()));

        // The labels beside the icon of a large tile.
        let labels = Column::new();
        item.add_child(&labels);
        labels.visible.bind(cloned!(large => move || large.get()));
        {
            let (x, w, profile) = (
                icon_target.x.clone(),
                icon_target.width.clone(),
                profile.clone(),
            );
            labels
                .x
                .bind(move || x.get() + w.get() + profile.dp(6.0) as f32);
        }
        {
            let (width, labels_x, chevron_visible, chevron_x, profile) = (
                item.width.clone(),
                labels.x.clone(),
                chevron.item.visible.clone(),
                chevron.item.x.clone(),
                profile.clone(),
            );
            labels.width.bind(move || {
                let (right, margin) = if chevron_visible.get() {
                    (chevron_x.get(), 4.0)
                } else {
                    (width.get(), 12.0)
                };
                (right - profile.dp(margin) as f32 - labels_x.get()).max(0.0)
            });
        }
        labels
            .anchors()
            .vertical_center(Some(item.vertical_center()));

        let label = text(shell);
        labels.add_child(&label);
        {
            let width = labels.width.clone();
            label.width.bind(move || width.get());
        }
        label.text.bind(cloned!(tile => move || tile.with(|t| t.as_ref().map(|t| t.label.clone()).unwrap_or_default())));
        label
            .color
            .bind(cloned!(label_color => move || label_color.get()));
        label.elide.set(Elide::End);
        label
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(14.0))));
        label.font_weight.set(MEDIUM);

        // Left out when empty, so that the label alone is centred.
        let secondary = text(shell);
        labels.add_child(&secondary);
        {
            let width = labels.width.clone();
            secondary.width.bind(move || width.get());
        }
        secondary.text.bind(cloned!(tile => move || {
            tile.with(|t| t.as_ref().map(|t| t.secondary.clone()).unwrap_or_default())
        }));
        {
            let text = secondary.text.clone();
            secondary.visible.bind(move || !text.get().is_empty());
        }
        secondary
            .color
            .bind(cloned!(label_color => move || label_color.get()));
        secondary.opacity.set(0.8);
        secondary.elide.set(Elide::End);
        secondary
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(13.0))));

        let body_hover = HoverHandler::new(&item);
        body_hover.accepted_devices.set(DeviceSet::POINTER);
        body_hover.cursor_shape.bind(cloned!(editing => move || {
            Some(if editing.get() {
                CursorShape::Grab
            } else {
                CursorShape::Pointer
            })
        }));
        let body_tap = TapHandler::new(&item);
        body_tap
            .enabled
            .bind(cloned!(editing => move || !editing.get()));
        body_tap.accepted_buttons.set(
            Buttons::default()
                .with(Button::Primary)
                .with(Button::Secondary),
        );
        {
            let (pressed, hovered) = (body_tap.pressed.clone(), body_hover.hovered.clone());
            state_layer.opacity.bind(move || {
                if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                }
            });
        }

        // ResizingState's handle: a 4 x 32 dp pill on the selected tile's end edge, in a finger-sized target.
        let handle = Item::new();
        item.add_child(&handle);
        handle
            .visible
            .bind(cloned!(editing, selected, placeholder => move || {
                editing.get() && selected.get() && !placeholder.get()
            }));
        {
            let (width, own) = (item.width.clone(), handle.width.clone());
            handle.x.bind(move || width.get() - own.get() / 2.0);
        }
        handle
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        handle
            .width
            .bind(cloned!(profile => move || profile.dp(24.0) as f32));
        {
            let (profile, height) = (profile.clone(), item.height.clone());
            handle
                .height
                .bind(move || (profile.dp(48.0) as f32).max(height.get()));
        }
        let handle_accessible = handle.accessible();
        handle_accessible.role.set(Role::Button);
        handle_accessible.name.bind(cloned!(large => move || {
            if large.get() {
                "Make the tile small".to_owned()
            } else {
                "Make the tile large".to_owned()
            }
        }));
        let handle_pill = Rectangle::new();
        handle.add_child(&handle_pill);
        handle_pill.anchors().center_in(Some(&handle));
        let handle_hover = HoverHandler::new(&handle);
        handle_hover.cursor_shape.set(Some(CursorShape::EwResize));
        let handle_tap = TapHandler::new(&handle);
        let handle_drag = ResizeDrag::new(&handle);
        handle_drag.drag.target.set(None);
        handle_drag.drag.y_axis.set(DragAxisConfig {
            enabled: false,
            ..DragAxisConfig::default()
        });
        {
            let (profile, active, hovered) = (
                profile.clone(),
                handle_drag.drag.active.clone(),
                handle_hover.hovered.clone(),
            );
            handle_pill.width.bind(move || {
                profile.dp(if active.get() || hovered.get() {
                    6.0
                } else {
                    4.0
                }) as f32
            });
        }
        handle_pill
            .height
            .bind(cloned!(profile => move || profile.dp(32.0) as f32));
        {
            let width = handle_pill.width.clone();
            handle_pill.radius.bind(move || width.get() / 2.0);
        }
        handle_pill
            .color
            .bind(cloned!(theme => move || theme.primary.get()));

        let parts = Parts {
            body,
            _state_layer: state_layer,
            _selection: selection,
            _focus_ring: focus_ring,
            icon_target,
            _icon_layer: icon_layer,
            icon,
            labels,
            label,
            secondary,
            chevron,
            handle,
            _handle_pill: handle_pill,
            _icon_hover: icon_hover,
            icon_tap,
            _body_hover: body_hover,
            body_tap,
            _handle_hover: handle_hover,
            _handle_tap: handle_tap,
            _handle_drag: handle_drag,
        };
        let tile_item = Rc::new(QsTile {
            item,
            profile,
            tile,
            dims,
            editing,
            selected,
            placeholder,
            columns,
            cell_width,
            spacing,
            resize_width,
            large,
            has_details,
            dual_target,
            active,
            available,
            tile_radius,
            background,
            details_requested,
            focus_move_requested,
            parts,
        });
        tile_item.connect_handlers();
        tile_item
    }

    /// The handlers that call back into the tile (held weakly).
    fn connect_handlers(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let parts = &self.parts;
        {
            let weak = weak.clone();
            parts
                .icon_tap
                .tapped
                .connect(move |_| {
                    if let Some(tile) = weak.upgrade() {
                        tile.toggle();
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            parts
                .body_tap
                .tapped
                .connect(move |event| {
                    if let Some(tile) = weak.upgrade() {
                        if event.button == Button::Secondary {
                            tile.open_details();
                        } else {
                            tile.tap_body();
                        }
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            parts
                .body_tap
                .long_pressed
                .connect(move |_| {
                    if let Some(tile) = weak.upgrade() {
                        tile.open_details();
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            parts
                ._handle_tap
                .tapped
                .connect(move |_| {
                    if let Some(tile) = weak.upgrade()
                        && let Some(state) = QsEditState::instance()
                    {
                        state.resize(&tile.key(), !tile.large.get_untracked());
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            let drag = parts._handle_drag.drag.clone();
            parts
                ._handle_drag
                .drag
                .translation
                .on_change(move |translation| {
                    let Some(tile) = weak.upgrade() else {
                        return;
                    };
                    if !drag.active.get_untracked() {
                        return;
                    }
                    let cell = tile.cell_width.get_untracked();
                    let spacing = tile.spacing.get_untracked();
                    let start = if tile.large.get_untracked() {
                        2.0 * cell + spacing
                    } else {
                        cell
                    };
                    tile.resize_width.set(
                        (start + f64::from(translation.x))
                            .min(2.0 * cell + spacing)
                            .max(cell),
                    );
                })
                .detach();
        }
        {
            let weak = weak.clone();
            parts
                ._handle_drag
                .canceled
                .connect(move |_| {
                    if let Some(tile) = weak.upgrade() {
                        tile.resize_width.set(-1.0);
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            parts
                ._handle_drag
                .drag
                .active
                .on_change(move |active| {
                    if let Some(tile) = weak.upgrade()
                        && !*active
                        && tile.resize_width.get_untracked() >= 0.0
                    {
                        tile.finish_resize();
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            self.item
                .on_key(move |event| {
                    let Some(tile) = weak.upgrade() else {
                        return false;
                    };
                    if !is_press(event) {
                        return false;
                    }
                    if tile.editing.get_untracked() {
                        return tile.edit_key(event);
                    }
                    match event.keysym {
                        Keysym::SPACE => tile.toggle(),
                        Keysym::RETURN | Keysym::KP_ENTER => tile.open_details(),
                        _ => return false,
                    }
                    true
                })
                .detach();
        }
    }

    fn key(&self) -> String {
        self.tile.with_untracked_key()
    }

    /// `toggle()`.
    pub fn toggle(&self) {
        if self.available.get_untracked()
            && !self.editing.get_untracked()
            && let Some(tile) = self.tile.get_untracked()
        {
            tile.toggle();
        }
    }

    /// `openDetails()`.
    pub fn open_details(&self) {
        if self.editing.get_untracked() {
            return;
        }
        if self.has_details.get_untracked() {
            if let Some(tile) = self.tile.get_untracked() {
                self.details_requested.emit(tile.details);
            }
        } else {
            self.toggle();
        }
    }

    /// `tapBody()`.
    pub fn tap_body(&self) {
        let tile = self.tile.get_untracked();
        let opens = self.dual_target.get_untracked()
            || (self.has_details.get_untracked()
                && tile.as_ref().is_some_and(|tile| tile.tap_opens_details));
        match tile {
            Some(tile) if opens => self.details_requested.emit(tile.details),
            _ => self.toggle(),
        }
    }

    /// `editKey(event)`: a key in the edit mode; true when handled.
    pub fn edit_key(&self, event: &hypertk::input::KeyEvent) -> bool {
        self.edit_key_with(event.keysym, event.modifiers.shift())
    }

    /// `editKey` for a key named by its keysym and whether Shift is held (the dev IPC plays keys this way).
    pub fn edit_key_with(&self, keysym: Keysym, shift: bool) -> bool {
        let Some(state) = QsEditState::instance() else {
            return false;
        };
        let key = self.key();
        let direction = match keysym {
            Keysym::LEFT => Some(Direction::Left),
            Keysym::RIGHT => Some(Direction::Right),
            Keysym::UP => Some(Direction::Up),
            Keysym::DOWN => Some(Direction::Down),
            _ => None,
        };
        let enter = keysym == Keysym::RETURN || keysym == Keysym::KP_ENTER;
        let selected = self.selected.get_untracked();
        if let Some(direction) = direction {
            if shift {
                state.keyboard_move(&key, direction, self.columns.get_untracked());
            } else {
                self.focus_move_requested
                    .emit(direction_name(direction).to_owned());
            }
        } else if keysym == Keysym::SPACE || (enter && !selected) {
            state.select(&key);
        } else if enter || keysym == Keysym(0x72) || keysym == Keysym(0x52) {
            state.resize(&key, !self.large.get_untracked());
        } else if keysym == Keysym::DELETE || keysym == Keysym::BACKSPACE {
            // The focus goes on to the next tile (the previous one after the last): the removal may take this
            // delegate away and the focus with it.
            let list = state.tiles.get_untracked();
            let neighbour = list
                .iter()
                .position(|entry| entry.key == key)
                .and_then(|at| {
                    list.get(at + 1)
                        .or_else(|| at.checked_sub(1).and_then(|i| list.get(i)))
                })
                .map(|entry| entry.key.clone())
                .unwrap_or_default();
            if state.remove(&key) && !neighbour.is_empty() {
                state.focus_key_requested.emit(neighbour);
            }
        } else {
            return false;
        }
        true
    }

    /// `finishResize()`: the size whose width is nearer (ResizingState's FinalResizeOperation).
    fn finish_resize(&self) {
        let small = self.cell_width.get_untracked();
        let large_width = 2.0 * small + self.spacing.get_untracked();
        let want_large = self.resize_width.get_untracked() > (small + large_width) / 2.0;
        self.resize_width.set(-1.0);
        if want_large != self.large.get_untracked()
            && let Some(state) = QsEditState::instance()
        {
            state.resize(&self.key(), want_large);
        }
    }

    /// The icon target (the tests read its geometry).
    #[cfg(test)]
    pub(crate) fn icon_target(&self) -> &Rectangle {
        &self.parts.icon_target
    }

    /// The label column, the label, the secondary text, the chevron, the icon and the handle (tests).
    #[cfg(test)]
    #[allow(clippy::type_complexity)]
    pub(crate) fn test_parts(&self) -> (&Column, &Text, &Text, &Rc<Icon>, &Rc<Icon>, &Item) {
        (
            &self.parts.labels,
            &self.parts.label,
            &self.parts.secondary,
            &self.parts.chevron,
            &self.parts.icon,
            &self.parts.handle,
        )
    }
}

/// The QML's direction names ("left", "right", "up", "down").
pub(crate) fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Left => "left",
        Direction::Right => "right",
        Direction::Up => "up",
        Direction::Down => "down",
    }
}

/// The direction of a QML direction name.
pub(crate) fn direction_of(name: &str) -> Option<Direction> {
    match name {
        "left" => Some(Direction::Left),
        "right" => Some(Direction::Right),
        "up" => Some(Direction::Up),
        "down" => Some(Direction::Down),
        _ => None,
    }
}

trait TileKey {
    fn with_untracked_key(&self) -> String;
}

impl TileKey for Prop<Option<TileView>> {
    fn with_untracked_key(&self) -> String {
        hypertk::untracked(|| self.with(|t| t.as_ref().map(|t| t.key.clone()).unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use hyper_shell_logic::shade::tiles::tile_catalog::{TileSize, TileSpec};
    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, DeviceClass, Keysym, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::QsTile;
    use crate::core::theme::Theme;
    use crate::shade::quick_settings_model::QuickSettingsModel;
    use crate::shade::quick_settings_model::test_support::{dims, keys, model, profile, shell};

    struct Fixture {
        shell: crate::context::Shell,
        model: Rc<QuickSettingsModel>,
        tile: Rc<QsTile>,
        window: HeadlessWindow,
        details: Rc<RefCell<Vec<String>>>,
    }

    fn fixture(key: &str, size: TileSize) -> Fixture {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let tile = QsTile::new(&shell, profile.clone(), dims());
        let window = HeadlessWindow::new(Size::new(600.0, 300.0));
        window.content_item().add_child(&tile.item);
        let spec = TileSpec {
            key: key.to_owned(),
            size,
        };
        {
            let model = Rc::downgrade(&model);
            tile.tile
                .bind(move || model.upgrade().and_then(|model| model.legacy(&spec)));
        }
        tile.item.x.set(10.0);
        tile.item.y.set(10.0);
        tile.item
            .width
            .set(if size == TileSize::Large { 200.0 } else { 96.0 });
        tile.item.height.set(profile.dp(72.0) as f32);
        window.frame(Duration::from_millis(16));
        let details = Rc::new(RefCell::new(Vec::new()));
        {
            let details = details.clone();
            tile.details_requested
                .connect(move |name| details.borrow_mut().push(name.clone()))
                .detach();
        }
        Fixture {
            shell,
            model,
            tile,
            window,
            details,
        }
    }

    fn tap(window: &HeadlessWindow, at: Point, ms: u64) {
        window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            at,
            Duration::from_millis(ms),
        );
        window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            at,
            Duration::from_millis(ms + 40),
        );
    }

    #[test]
    fn a_two_part_tile_toggles_from_its_icon_and_opens_its_details_from_the_rest() {
        let f = fixture("bt", TileSize::Large);
        let tile = &f.tile;
        let profile = &tile.profile;
        let theme = &f.shell.theme;
        assert!(tile.large.get() && tile.has_details.get() && tile.dual_target.get());
        // Inactive: the neutral body, the inactive radius (min(height / 2, 50 dp)).
        assert_eq!(tile.background.get(), theme.surface_container_highest.get());
        assert_eq!(
            tile.tile_radius.get(),
            (profile.dp(72.0) as f32 as f64 / 2.0).min(profile.dp(50.0))
        );
        // The icon target: 56 dp at 8 dp from the start.
        let target = tile.icon_target();
        assert_eq!(f64::from(target.x.get()), f64::from(profile.dp(8.0) as f32));
        assert_eq!(
            f64::from(target.width.get()),
            f64::from(profile.dp(56.0) as f32)
        );
        let (_, label, secondary, chevron, _, _) = tile.test_parts();
        assert_eq!(label.text.get(), "Bluetooth");
        assert!(!secondary.visible.get());
        assert!(chevron.item.visible.get());
        // A tap on the icon toggles it.
        let icon_at = Point::new(10.0 + target.x.get() + 10.0, 10.0 + profile.dp(36.0) as f32);
        tap(&f.window, icon_at, 100);
        let def = f.model.registry.def("bt").unwrap();
        assert!(def.active.get());
        assert!(f.details.borrow().is_empty());
        f.window.frame(Duration::from_millis(400));
        // Active two-part tile: the body stays neutral, the icon target is filled with the primary colour.
        assert!(tile.active.get());
        assert_eq!(tile.background.get(), theme.surface_container_highest.get());
        assert_eq!(tile.tile_radius.get(), profile.dp(24.0));
        // A tap on the body opens the details.
        tap(
            &f.window,
            Point::new(150.0, 10.0 + profile.dp(36.0) as f32),
            600,
        );
        assert_eq!(*f.details.borrow(), ["bluetooth"]);
        // Unavailable: greyed, a tap does nothing.
        def.available.set(false);
        assert_eq!(tile.background.get(), theme.surface_container_high.get());
        assert_eq!(
            tile.parts.label.color.get(),
            Theme::with_alpha(theme.surface_text.get(), 0.38)
        );
        tile.toggle();
        assert!(def.active.get());
    }

    #[test]
    fn a_small_tile_has_one_target() {
        let f = fixture("dnd", TileSize::Small);
        let tile = &f.tile;
        let theme = &f.shell.theme;
        assert!(!tile.large.get() && !tile.dual_target.get());
        let (labels, ..) = tile.test_parts();
        assert!(!labels.visible.get());
        // A small tile's icon target is the tile's height, centred.
        assert_eq!(tile.icon_target().width.get(), tile.item.height.get());
        let center = Point::new(10.0 + 48.0, 10.0 + tile.profile.dp(36.0) as f32);
        tap(&f.window, center, 100);
        let def = f.model.registry.def("dnd").unwrap();
        assert!(def.active.get());
        // Active, not two-part: the body takes the primary colour.
        assert_eq!(tile.background.get(), theme.primary.get());
        // A secondary click opens the details, or acts on a tile without them.
        f.window.mouse(
            MotionAction::Down,
            Button::Secondary,
            center,
            Duration::from_millis(400),
        );
        f.window.mouse(
            MotionAction::Up,
            Button::Secondary,
            center,
            Duration::from_millis(440),
        );
        assert!(!def.active.get());
        assert!(f.details.borrow().is_empty());
    }

    #[test]
    fn a_tile_that_only_shows_details_opens_them() {
        let f = fixture("printers", TileSize::Small);
        f.tile.tap_body();
        assert_eq!(*f.details.borrow(), ["printers"]);
        f.tile.open_details();
        assert_eq!(f.details.borrow().len(), 2);
    }

    #[test]
    fn keys_outside_and_inside_the_edit_mode() {
        let f = fixture("dnd", TileSize::Large);
        let tile = &f.tile;
        let def = f.model.registry.def("dnd").unwrap();
        tile.item.force_active_focus();
        f.window
            .press_key(Keysym::SPACE, 0, Some(" "), Duration::from_millis(100));
        assert!(def.active.get());
        f.window
            .press_key(Keysym::RETURN, 0, None, Duration::from_millis(120));
        assert!(!def.active.get(), "Enter acts on a tile without details");
        // The edit mode: no toggles; Space selects, Enter on the selected tile resizes, Shift and an arrow move,
        // Delete removes.
        let state = f.model.edit_state.clone();
        state.begin("HEADLESS-1");
        tile.editing.set(true);
        assert!(!tile.active.get());
        assert!(tile.available.get());
        tile.toggle();
        assert!(!def.active.get());
        assert!(tile.edit_key_with(Keysym::SPACE, false));
        assert_eq!(state.selected_key.get(), "dnd");
        tile.selected.set(true);
        assert!(tile.edit_key_with(Keysym::RETURN, false));
        assert!(!state.is_large("dnd"));
        assert!(tile.edit_key_with(Keysym::RIGHT, true));
        assert_eq!(
            keys(&state.tiles.get()),
            "internet:L bt:L flashlight dnd airplane rotation screenrecord battery dark"
        );
        let moves = Rc::new(RefCell::new(Vec::new()));
        {
            let moves = moves.clone();
            tile.focus_move_requested
                .connect(move |direction| moves.borrow_mut().push(direction.clone()))
                .detach();
        }
        assert!(tile.edit_key_with(Keysym::UP, false));
        assert_eq!(*moves.borrow(), ["up"]);
        let focused = Rc::new(RefCell::new(Vec::new()));
        {
            let focused = focused.clone();
            state
                .focus_key_requested
                .connect(move |key| focused.borrow_mut().push(key.clone()))
                .detach();
        }
        assert!(tile.edit_key_with(Keysym::DELETE, false));
        assert!(!keys(&state.tiles.get()).contains("dnd"));
        assert_eq!(*focused.borrow(), ["airplane"]);
        assert!(!tile.edit_key_with(Keysym::ESCAPE, false));
    }

    #[test]
    fn the_resize_handle() {
        let f = fixture("flashlight", TileSize::Small);
        let tile = &f.tile;
        let state = f.model.edit_state.clone();
        state.begin("HEADLESS-1");
        tile.editing.set(true);
        tile.selected.set(true);
        tile.cell_width.set(96.0);
        tile.spacing.set(8.0);
        let (.., handle) = tile.test_parts();
        assert!(handle.visible.get());
        // A drag of the handle past the middle of the two sizes makes the tile large on release.
        let start = Point::new(10.0 + 96.0, 10.0 + tile.profile.dp(36.0) as f32);
        let t = |ms: u64| Duration::from_millis(ms);
        f.window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, start, t(100));
        for (i, dx) in [20.0, 40.0, 70.0].iter().enumerate() {
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                Point::new(start.x + dx, start.y),
                t(120 + 20 * i as u64),
            );
        }
        assert!(tile.resize_width.get() > 96.0);
        assert!(tile.resize_width.get() <= 200.0);
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            Point::new(start.x + 70.0, start.y),
            t(200),
        );
        assert_eq!(tile.resize_width.get(), -1.0);
        assert!(state.is_large("flashlight"));
    }

    #[test]
    fn a_cancelled_resize_drag_keeps_the_size() {
        let f = fixture("flashlight", TileSize::Small);
        let tile = &f.tile;
        let state = f.model.edit_state.clone();
        state.begin("HEADLESS-1");
        tile.editing.set(true);
        tile.selected.set(true);
        tile.cell_width.set(96.0);
        tile.spacing.set(8.0);
        // The same drag past the middle of the two sizes, then the gesture is cancelled (QsTile.qml's handleDrag
        // `onCanceled: root.resizeWidth = -1`): the width is thrown away and the tile stays small.
        let start = Point::new(10.0 + 96.0, 10.0 + tile.profile.dp(36.0) as f32);
        let t = |ms: u64| Duration::from_millis(ms);
        f.window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, start, t(100));
        for (i, dx) in [20.0, 40.0, 70.0].iter().enumerate() {
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                Point::new(start.x + dx, start.y),
                t(120 + 20 * i as u64),
            );
        }
        assert!(tile.resize_width.get() > (96.0 + 200.0) / 2.0);
        f.window.motion(
            MotionAction::Cancel,
            DeviceClass::TouchScreen,
            Point::new(start.x + 70.0, start.y),
            t(200),
        );
        assert_eq!(tile.resize_width.get(), -1.0);
        assert!(!state.is_large("flashlight"));
        // The handle still works after the cancel.
        f.window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, start, t(300));
        for (i, dx) in [20.0, 40.0, 70.0].iter().enumerate() {
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                Point::new(start.x + dx, start.y),
                t(320 + 20 * i as u64),
            );
        }
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            Point::new(start.x + 70.0, start.y),
            t(400),
        );
        assert!(state.is_large("flashlight"));
    }
}
