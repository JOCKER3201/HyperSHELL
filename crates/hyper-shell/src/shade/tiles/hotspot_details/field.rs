// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/HotspotDetails.qml (its `Field` component)
// See LICENSES/Apache-2.0.txt.
//
// A text field of the shade's look (the Wi-Fi password field of TileDetails), announced to the on-screen keyboard while
// it has the focus.
//
// PORT: the keyboard's callbacks move and delete by grapheme (`hypertk::text::editing`): HyperTK's positions are byte
// offsets, where the QML's `±1` counts UTF-16 units (one for most of the characters a hotspot's name or passphrase
// holds). `Component.onDestruction` is [`Field::blur`], which the details view calls when it goes.
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use hypertk::text::editing::{next_grapheme, prev_grapheme};
use hypertk::{EchoMode, Item, Prop, Rectangle, Signal, TapHandler, Text, TextInput, VAlign};

use crate::context::Shell;
use crate::core::keyboard_state::ShellFieldCallbacks;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::icon;

/// `Field`: a rounded box with a `TextInput` and its placeholder.
pub(crate) struct Field {
    /// The box (the QML's root `Rectangle`).
    pub item: Item,
    pub input: TextInput,
    /// `placeholder`.
    pub placeholder: Prop<String>,
    /// `password`: the text is masked and announced as a password.
    pub password: Prop<bool>,
    /// `fieldId`.
    pub field_id: String,
    /// `accepted`.
    pub accepted: Signal<()>,
    shell: Shell,
    screen: String,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    background: Rectangle,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    placeholder_text: Text,
    #[allow(
        dead_code,
        reason = "held for the view's lifetime; the unit tests read it"
    )]
    tap: TapHandler,
}

impl Field {
    pub(crate) fn new(shell: &Shell, profile: &Rc<ScreenProfile>, field_id: String) -> Rc<Field> {
        let theme = shell.theme.clone();
        let placeholder = Prop::new(String::new());
        let password = Prop::new(false);
        let accepted: Signal<()> = Signal::new();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };

        let background = Rectangle::new();
        let item = background.item.clone();
        {
            let profile = profile.clone();
            item.height.bind(move || {
                profile.dp(if profile.touch_first.get() {
                    48.0
                } else {
                    40.0
                }) as f32
            });
        }
        {
            let profile = profile.clone();
            background
                .radius
                .bind(move || profile.surface_radius(12.0) as f32);
        }
        {
            let theme = theme.clone();
            background
                .color
                .bind(move || theme.surface_container_highest.get());
        }

        let input = TextInput::new();
        item.add_child(&input);
        input.anchors().fill(Some(&item));
        {
            let dp = dp.clone();
            input.anchors().left_margin.bind(move || dp(12.0) as f32);
        }
        {
            let dp = dp.clone();
            input.anchors().right_margin.bind(move || dp(12.0) as f32);
        }
        input.vertical_alignment.set(VAlign::Center);
        {
            let password = password.clone();
            input.echo_mode.bind(move || {
                if password.get() {
                    EchoMode::Password
                } else {
                    EchoMode::Normal
                }
            });
        }
        {
            let theme = theme.clone();
            input.color.bind(move || theme.surface_text.get());
        }
        {
            let fonts = shell.fonts.clone();
            input
                .font_families
                .bind(move || icon::families(&fonts.text.get()));
        }
        {
            let dp = dp.clone();
            input.font_size.bind(move || icon::pixel_size(dp(15.0)));
        }
        input.clip.set(true);
        input.active_focus_on_tab().set(true);
        {
            let placeholder = placeholder.clone();
            input.accessible().name.bind(move || placeholder.get());
        }
        {
            let accepted = accepted.clone();
            input.accepted.connect(move |_| accepted.emit(())).detach();
        }
        {
            let focus = input.active_focus();
            let dp = dp.clone();
            background
                .border_width
                .bind(move || dp(if focus.get() { 2.0 } else { 1.0 }) as f32);
        }
        {
            let focus = input.active_focus();
            let theme = theme.clone();
            background.border_color.bind(move || {
                if focus.get() {
                    theme.primary.get()
                } else {
                    theme.outline.get()
                }
            });
        }

        let placeholder_text = icon::text(shell);
        input.add_child(&placeholder_text);
        placeholder_text.anchors().fill(Some(&input));
        placeholder_text.vertical_alignment.set(VAlign::Center);
        {
            let text = input.text.clone();
            placeholder_text
                .visible
                .bind(move || text.with(String::is_empty));
        }
        {
            let placeholder = placeholder.clone();
            placeholder_text.text.bind(move || placeholder.get());
        }
        {
            let theme = theme.clone();
            placeholder_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let size = input.font_size.clone();
            placeholder_text.font_size.bind(move || size.get());
        }

        let tap = TapHandler::new(&input);
        let field = Rc::new(Field {
            item,
            input,
            placeholder,
            password,
            field_id,
            accepted,
            shell: shell.clone(),
            screen: profile.screen.name.clone(),
            background,
            placeholder_text,
            tap,
        });
        {
            let weak = Rc::downgrade(&field);
            field
                .input
                .active_focus()
                .on_change(move |&focused| {
                    let Some(field) = weak.upgrade() else {
                        return;
                    };
                    if focused {
                        field.announce();
                    } else {
                        field.blur();
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&field);
            field
                .tap
                .tapped
                .connect(move |_| {
                    if let Some(field) = weak.upgrade() {
                        field.input.force_active_focus();
                        field.announce();
                    }
                })
                .detach();
        }
        field
    }

    /// `focusField()`.
    pub(crate) fn focus_field(&self) {
        self.input.force_active_focus();
    }

    /// `announce()`: the keyboard types into this field.
    pub(crate) fn announce(&self) {
        let insert = {
            let input = self.input.clone();
            Rc::new(move |text: &str| input.insert(input.cursor_position.get_untracked(), text))
                as Rc<dyn Fn(&str)>
        };
        let backspace = {
            let input = self.input.clone();
            Rc::new(move || {
                if !input.selected_text.get_untracked().is_empty() {
                    input.remove(
                        input.selection_start.get_untracked(),
                        input.selection_end.get_untracked(),
                    );
                } else {
                    let cursor = input.cursor_position.get_untracked();
                    if cursor > 0 {
                        let start = input.text.with(|text| prev_grapheme(text, cursor));
                        input.remove(start, cursor);
                    }
                }
            }) as Rc<dyn Fn()>
        };
        let enter = {
            let accepted = self.accepted.clone();
            Rc::new(move || accepted.emit(())) as Rc<dyn Fn()>
        };
        let key = {
            let input = self.input.clone();
            Rc::new(move |name: &str| {
                let cursor = input.cursor_position.get_untracked();
                match name {
                    "Left" => input
                        .cursor_position
                        .set(input.text.with(|text| prev_grapheme(text, cursor))),
                    "Right" => input
                        .cursor_position
                        .set(input.text.with(|text| next_grapheme(text, cursor))),
                    _ => {}
                }
            }) as Rc<dyn Fn(&str)>
        };
        let purpose = if self.password.get_untracked() {
            "password"
        } else {
            "normal"
        };
        self.shell.keyboard_state.focus_shell_field(
            &self.field_id,
            purpose,
            &self.screen,
            ShellFieldCallbacks {
                insert,
                backspace,
                enter,
                key,
                auto_show: true,
            },
        );
    }

    /// `KeyboardState.blurShellField(fieldId)`.
    pub(crate) fn blur(&self) {
        self.shell.keyboard_state.blur_shell_field(&self.field_id);
    }

    /// The placeholder's text element (tests).
    #[cfg(test)]
    pub(crate) fn placeholder_text(&self) -> &Text {
        &self.placeholder_text
    }

    /// The box's border width and colour (tests).
    #[cfg(test)]
    pub(crate) fn border(&self) -> (f32, hypertk::core::geom::Color) {
        (
            self.background.border_width.get(),
            self.background.border_color.get(),
        )
    }
}
