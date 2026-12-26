// hyper-shell, no QML counterpart: the small Material 3 pieces the controls, rows, overlay and window are built from
// (state layers, buttons, icon buttons, outlined text fields, checkboxes, the switch), written from Material 3's
// published specifications (m3.material.io: buttons, icon buttons, text fields, checkboxes, switch, state layers).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::anim::Easing;
use hypertk::core::geom::Color;
use hypertk::focus::is_press;
use hypertk::input::{CursorShape, DeviceSet, Keysym};
use hypertk::text::Wrap;
use hypertk::{
    Anim, HAlign, HoverHandler, Icon, Item, Memo, Prop, Rectangle, Signal, TapHandler, Text,
    TextInput, VAlign,
};

use crate::style::{self, Style};
use crate::theme::{Theme, roles};

/// The colours and sizes every piece is built with.
#[derive(Clone)]
pub(crate) struct Kit {
    pub theme: Rc<Theme>,
    pub style: Rc<Style>,
}

/// Interaction state of a clickable item.
#[derive(Clone)]
pub(crate) struct Interaction {
    pub hovered: Memo<bool>,
    pub pressed: Memo<bool>,
    pub focused: Memo<bool>,
    pub clicked: Signal<()>,
}

impl Interaction {
    /// The state layer's opacity: pressed 10 %, focused 10 %, hovered 8 %.
    pub fn layer_opacity(&self) -> Memo<f32> {
        let (hovered, pressed, focused) = (
            self.hovered.clone(),
            self.pressed.clone(),
            self.focused.clone(),
        );
        Memo::new(move || {
            if pressed.get() {
                style::STATE_PRESS
            } else if focused.get() {
                style::STATE_FOCUS
            } else if hovered.get() {
                style::STATE_HOVER
            } else {
                0.0
            }
        })
    }
}

/// Makes `item` clickable: a tap, Return or space while focused, or the accessibility action emit `clicked`; the
/// pointer cursor while hovered; in the tab chain. Disabled while `enabled` is false.
pub(crate) fn clickable(item: &Item, enabled: Option<Memo<bool>>) -> Interaction {
    let clicked: Signal<()> = Signal::new();
    let tap = TapHandler::new(item);
    let hover = HoverHandler::new(item);
    hover.accepted_devices.set(DeviceSet::POINTER);
    hover.cursor_shape.set(Some(CursorShape::Pointer));
    if let Some(enabled) = &enabled {
        let enabled = enabled.clone();
        item.enabled.bind(move || enabled.get());
    }
    {
        let clicked = clicked.clone();
        tap.tapped.connect(move |_| clicked.emit(())).detach();
    }
    item.active_focus_on_tab().set(true);
    {
        let (clicked, weak) = (clicked.clone(), item.downgrade());
        item.on_key(move |event| {
            if event.keysym != Keysym::RETURN
                && event.keysym != Keysym::KP_ENTER
                && event.keysym != Keysym::SPACE
            {
                return false;
            }
            if is_press(event) && weak.upgrade().is_some_and(|item| item.effective_enabled()) {
                clicked.emit(());
            }
            true
        })
        .detach();
    }
    {
        let clicked = clicked.clone();
        item.accessible()
            .activated
            .connect(move |()| clicked.emit(()))
            .detach();
    }
    Interaction {
        hovered: hover.hovered.clone(),
        pressed: tap.pressed.clone(),
        focused: item.active_focus(),
        clicked,
    }
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ButtonKind {
    /// Text button: `primary` label, no container (dialogs).
    Text,
    /// Tonal button: `secondaryContainer` / `onSecondaryContainer`.
    Tonal,
    /// Outlined button: `outline` border, `primary` label.
    Outlined,
}

/// A labelled button (40 dp high, radius full, 24 dp side padding; text buttons 12 dp).
pub(crate) struct Button {
    pub item: Item,
    pub interaction: Interaction,
}

impl Kit {
    pub fn new(theme: Rc<Theme>, style: Rc<Style>) -> Kit {
        Kit { theme, style }
    }

    /// `value` dp in logical pixels, reactive.
    pub fn px(&self, value: f32) -> Memo<f32> {
        self.style.px_memo(value)
    }

    /// Binds `prop` to `value` dp.
    pub fn bind_px(&self, prop: &Prop<f32>, value: f32) {
        let px = self.px(value);
        prop.bind(move || px.get());
    }

    /// Binds a colour prop to a role, at `alpha` while `enabled` is false (disabled content 38 %).
    pub fn bind_color(&self, prop: &Prop<Color>, role: &'static str, enabled: Option<Memo<bool>>) {
        let color = self.theme.color(role);
        prop.bind(move || {
            let color = color.get();
            match &enabled {
                Some(enabled) if !enabled.get() => {
                    Theme::with_alpha(color, style::DISABLED_CONTENT)
                }
                _ => color,
            }
        });
    }

    /// A text of a type scale entry in a role.
    pub fn text(&self, scale: (f32, f32), role: &'static str, value: &str) -> Text {
        let text = self.style.label(scale, value);
        self.bind_color(&text.color, role, None);
        text
    }

    /// A state layer filling `parent` in `role` at the interaction's opacity, with `radius`.
    pub fn state_layer(
        &self,
        parent: &Item,
        role: &'static str,
        interaction: &Interaction,
    ) -> Rectangle {
        let layer = Rectangle::new();
        parent.add_child(&layer);
        layer.anchors().fill(Some(parent));
        let color = self.theme.color(role);
        let opacity = interaction.layer_opacity();
        layer
            .color
            .bind(move || Theme::with_alpha(color.get(), opacity.get()));
        {
            let height = layer.height.clone();
            let width = layer.width.clone();
            layer
                .radius
                .bind(move || height.get().min(width.get()) / 2.0);
        }
        layer
    }

    /// A button.
    pub fn button(&self, text: &str, kind: ButtonKind, enabled: Option<Memo<bool>>) -> Button {
        let item = Rectangle::new();
        let padding = if kind == ButtonKind::Text { 12.0 } else { 24.0 };
        let label = self.style.label(style::LABEL_LARGE, text);
        label.horizontal_alignment.set(HAlign::Center);
        label.vertical_alignment.set(VAlign::Center);
        {
            let (natural, px) = (label.implicit_width.clone(), self.px(padding));
            item.implicit_width
                .bind(move || natural.get() + 2.0 * px.get());
        }
        self.bind_px(&item.implicit_height, style::BUTTON_HEIGHT);
        {
            let height = item.height.clone();
            item.radius.bind(move || height.get() / 2.0);
        }
        let enabled_memo = enabled.clone();
        match kind {
            ButtonKind::Text => item.color.set(Color::TRANSPARENT),
            ButtonKind::Tonal => {
                let (color, enabled) = (
                    self.theme.color(roles::SECONDARY_CONTAINER),
                    enabled_memo.clone(),
                );
                let disabled = self.theme.color(roles::ON_SURFACE);
                item.color.bind(move || match &enabled {
                    Some(enabled) if !enabled.get() => {
                        Theme::with_alpha(disabled.get(), style::DISABLED_CONTAINER)
                    }
                    _ => color.get(),
                });
            }
            ButtonKind::Outlined => {
                item.color.set(Color::TRANSPARENT);
                self.bind_px(&item.border_width, 1.0);
                self.bind_color(&item.border_color, roles::OUTLINE_VARIANT, None);
            }
        }
        let role = match kind {
            ButtonKind::Tonal => roles::ON_SECONDARY_CONTAINER,
            _ => roles::PRIMARY,
        };
        let interaction = clickable(&item, enabled.clone());
        self.state_layer(&item, role, &interaction);
        item.add_child(&label);
        label.anchors().fill(Some(&item));
        self.bind_color(&label.color, role, enabled_memo);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set(text.to_owned());
        Button {
            item: item.item.clone(),
            interaction,
        }
    }

    /// An icon button: a 48 dp target with a 40 dp circular state layer and a 24 dp icon in `role`.
    pub fn icon_button(
        &self,
        icon: &str,
        name: &str,
        role: &'static str,
        enabled: Option<Memo<bool>>,
    ) -> (Item, Icon, Interaction) {
        let item = Item::new();
        self.bind_px(&item.implicit_width, style::ICON_BUTTON);
        self.bind_px(&item.implicit_height, style::ICON_BUTTON);
        let interaction = clickable(&item, enabled.clone());
        let circle = Item::new();
        item.add_child(&circle);
        self.bind_px(&circle.width, 40.0);
        self.bind_px(&circle.height, 40.0);
        circle.anchors().center_in(Some(&item));
        self.state_layer(&circle, roles::ON_SURFACE_VARIANT, &interaction);
        let glyph = self.style.icon(icon, style::ICON_SIZE);
        item.add_child(&glyph);
        glyph.anchors().center_in(Some(&item));
        self.bind_color(&glyph.color, role, enabled);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set(name.to_owned());
        (item, glyph, interaction)
    }

    /// An outlined text field (56 dp high single line; multi-line grows with its text): the outline (`outline`,
    /// `primary` 2 dp while focused, `error` when `error` holds), the input inside with 16 dp side padding.
    pub fn field(&self, multiline: bool, error: Option<Memo<bool>>) -> Field {
        let frame = Rectangle::new();
        frame.color.set(Color::TRANSPARENT);
        self.bind_px(&frame.radius, style::FIELD_RADIUS);
        let input = TextInput::new();
        frame.add_child(&input);
        {
            let families = self.style.families();
            input.font_families.bind(move || families.get());
        }
        {
            let size = self.style.font_px(style::BODY_LARGE.0);
            input.font_size.bind(move || size.get());
        }
        self.bind_color(&input.color, roles::ON_SURFACE, None);
        self.bind_color(&input.placeholder_color, roles::ON_SURFACE_VARIANT, None);
        {
            let primary = self.theme.color(roles::PRIMARY);
            input
                .selection_color
                .bind(move || Theme::with_alpha(primary.get(), 0.4));
        }
        input.multiline.set(multiline);
        if multiline {
            input.wrap_mode.set(Wrap::Word);
        }
        let padding = self.px(16.0);
        {
            let padding = padding.clone();
            input.x.bind(move || padding.get());
        }
        {
            let (width, padding) = (frame.width.clone(), padding.clone());
            input
                .width
                .bind(move || (width.get() - 2.0 * padding.get()).max(0.0));
        }
        let field_height = self.px(style::FIELD_HEIGHT);
        if multiline {
            let vertical = self.px(16.0);
            {
                let vertical = vertical.clone();
                input.y.bind(move || vertical.get());
            }
            let (content, field_height) = (input.implicit_height.clone(), field_height.clone());
            frame
                .implicit_height
                .bind(move || (content.get() + 2.0 * vertical.get()).max(field_height.get()));
            let (height, frame_height, vertical) = (
                input.implicit_height.clone(),
                frame.height.clone(),
                self.px(16.0),
            );
            input
                .height
                .bind(move || (frame_height.get() - 2.0 * vertical.get()).max(height.get()));
        } else {
            {
                let field_height = field_height.clone();
                frame.implicit_height.bind(move || field_height.get());
            }
            input
                .anchors()
                .vertical_center(Some(frame.vertical_center()));
            input.vertical_alignment.set(VAlign::Center);
        }
        {
            let px = self.px(200.0);
            frame.implicit_width.bind(move || px.get());
        }
        let focus = input.active_focus();
        {
            let (focus, error, one, two) =
                (focus.clone(), error.clone(), self.px(1.0), self.px(2.0));
            frame.border_width.bind(move || {
                if focus.get() || error.as_ref().is_some_and(Memo::get) {
                    two.get()
                } else {
                    one.get()
                }
            });
        }
        {
            let (focus, error) = (focus.clone(), error.clone());
            let (outline, primary, failed) = (
                self.theme.color(roles::OUTLINE),
                self.theme.color(roles::PRIMARY),
                self.theme.color(roles::ERROR),
            );
            frame.border_color.bind(move || {
                if error.as_ref().is_some_and(Memo::get) {
                    failed.get()
                } else if focus.get() {
                    primary.get()
                } else {
                    outline.get()
                }
            });
        }
        input.active_focus_on_tab().set(true);
        // A press on the frame's padding focuses the input too.
        {
            let tap = TapHandler::new(&frame);
            let input = input.clone();
            tap.tapped
                .connect(move |_| input.force_active_focus())
                .detach();
        }
        Field {
            item: frame.item.clone(),
            frame,
            input,
        }
    }

    /// A checkbox (18 dp box in a 40 dp target): `primary` with a check while checked, `onSurfaceVariant` outline
    /// otherwise.
    pub fn checkbox(&self, checked: Memo<bool>, enabled: Memo<bool>) -> Item {
        let item = Item::new();
        self.bind_px(&item.implicit_width, 40.0);
        self.bind_px(&item.implicit_height, 40.0);
        let square = Rectangle::new();
        item.add_child(&square);
        self.bind_px(&square.width, 18.0);
        self.bind_px(&square.height, 18.0);
        square.anchors().center_in(Some(&item));
        self.bind_px(&square.radius, 2.0);
        {
            let (checked, enabled) = (checked.clone(), enabled.clone());
            let (primary, muted) = (
                self.theme.color(roles::PRIMARY),
                self.theme.color(roles::ON_SURFACE),
            );
            square.color.bind(move || {
                if !checked.get() {
                    Color::TRANSPARENT
                } else if enabled.get() {
                    primary.get()
                } else {
                    Theme::with_alpha(muted.get(), style::DISABLED_CONTENT)
                }
            });
        }
        {
            let (checked, px) = (checked.clone(), self.px(2.0));
            square
                .border_width
                .bind(move || if checked.get() { 0.0 } else { px.get() });
        }
        self.bind_color(
            &square.border_color,
            roles::ON_SURFACE_VARIANT,
            Some(enabled),
        );
        let mark = self.style.icon("check", 18.0);
        square.add_child(&mark);
        mark.anchors().center_in(Some(&square));
        mark.weight.set(700.0);
        self.bind_color(&mark.color, roles::ON_PRIMARY, None);
        {
            let checked = checked.clone();
            mark.visible.bind(move || checked.get());
        }
        item
    }

    /// Material 3's switch (52 × 32 dp; handle 16 dp off, 24 dp on, icons off).
    pub fn switch(&self, checked: Memo<bool>, enabled: Memo<bool>) -> Item {
        let item = Item::new();
        self.bind_px(&item.implicit_width, style::SWITCH_WIDTH);
        self.bind_px(&item.implicit_height, style::SWITCH_HEIGHT);
        let track = Rectangle::new();
        item.add_child(&track);
        track.anchors().fill(Some(&item));
        {
            let height = track.height.clone();
            track.radius.bind(move || height.get() / 2.0);
        }
        {
            let (checked, enabled) = (checked.clone(), enabled.clone());
            let (primary, highest, muted) = (
                self.theme.color(roles::PRIMARY),
                self.theme.color(roles::SURFACE_CONTAINER_HIGHEST),
                self.theme.color(roles::ON_SURFACE),
            );
            track
                .color
                .bind(move || match (checked.get(), enabled.get()) {
                    (true, true) => primary.get(),
                    (false, true) => highest.get(),
                    (true, false) => Theme::with_alpha(muted.get(), style::DISABLED_CONTAINER),
                    (false, false) => Theme::with_alpha(highest.get(), style::DISABLED_CONTAINER),
                });
        }
        {
            let (checked, px) = (checked.clone(), self.px(2.0));
            track
                .border_width
                .bind(move || if checked.get() { 0.0 } else { px.get() });
        }
        self.bind_color(&track.border_color, roles::OUTLINE, Some(enabled.clone()));
        let handle = Rectangle::new();
        item.add_child(&handle);
        let size = {
            let (checked, on, off) = (checked.clone(), self.px(24.0), self.px(16.0));
            Memo::new(move || if checked.get() { on.get() } else { off.get() })
        };
        {
            let size = size.clone();
            handle.width.bind(move || size.get());
        }
        {
            let size = size.clone();
            handle.height.bind(move || size.get());
        }
        {
            let size = size.clone();
            handle.radius.bind(move || size.get() / 2.0);
        }
        handle
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        {
            let (checked, width, size, four, eight) = (
                checked.clone(),
                item.width.clone(),
                size.clone(),
                self.px(4.0),
                self.px(8.0),
            );
            handle.x.bind(move || {
                if checked.get() {
                    width.get() - size.get() - four.get()
                } else {
                    eight.get()
                }
            });
        }
        handle
            .x
            .behavior(Anim::duration_ms(150).easing(Easing::OutCubic));
        {
            let (checked, enabled) = (checked.clone(), enabled.clone());
            let (on, off, surface, muted) = (
                self.theme.color(roles::ON_PRIMARY),
                self.theme.color(roles::OUTLINE),
                self.theme.color(roles::SURFACE),
                self.theme.color(roles::ON_SURFACE),
            );
            handle
                .color
                .bind(move || match (checked.get(), enabled.get()) {
                    (true, true) => on.get(),
                    (false, true) => off.get(),
                    (true, false) => surface.get(),
                    (false, false) => Theme::with_alpha(muted.get(), style::DISABLED_CONTENT),
                });
        }
        item
    }

    /// A divider (1 dp, `outlineVariant`) filling the width of its parent.
    pub fn divider(&self) -> Rectangle {
        let line = Rectangle::new();
        self.bind_px(&line.implicit_height, 1.0);
        self.bind_color(&line.color, roles::OUTLINE_VARIANT, None);
        line
    }

    /// A text that wraps at `width`.
    pub fn wrapped(&self, scale: (f32, f32), role: &'static str, value: &str) -> Text {
        let text = self.text(scale, role, value);
        text.wrap_mode.set(Wrap::Word);
        text.horizontal_alignment.set(HAlign::Left);
        text
    }
}

/// An outlined text field.
pub(crate) struct Field {
    /// The frame's item.
    pub item: Item,
    /// The frame (its outline).
    pub frame: Rectangle,
    /// The input.
    pub input: TextInput,
}

/// A colour's role name and alpha as a colour (tests and the overlay's scrim).
pub(crate) fn scrim(theme: &Theme) -> Memo<Color> {
    let scrim = theme.color(roles::SCRIM);
    Memo::new(move || Theme::with_alpha(scrim.get(), 0.32))
}

/// The states of a checkable item.
pub(crate) fn checked_states(checked: bool) -> States {
    if checked {
        States(States::CHECKABLE.0 | States::CHECKED.0)
    } else {
        States::CHECKABLE
    }
}
