// hyper-shell, no QML counterpart: the dialogs' text field, in the look of the shade's Wi-Fi password field
// (Modules/Shade/TileDetails.qml): height 48 dp on a touch-first screen else 40 dp, radius 12 dp,
// `surfaceContainerHighest`, border 1 dp `outline` (2 dp `primary` with the focus, 2 dp `error` while `error`), text
// 15 dp `surfaceText`, placeholder `surfaceVariantText`; a secret field echoes dots (`EchoMode::Password`) and has a
// show/hide icon button (`visibility` / `visibility_off`, 40 dp) at its end. It announces itself to the on-screen
// keyboard (`KeyboardState::focus_shell_field`) while it has the focus, with the purpose "password" for a secret,
// "digits" for a digits-only field and "normal" otherwise (text-input-v3's purposes), and the callbacks TileDetails'
// field gives (insert at the cursor, backspace, enter, Left/Right); a tap into it announces it again.
//
// Secrets: the typed text leaves the field only through `take`: HyperTK's `TextInput::take_text` moves it out of the
// edit buffer without a copy (overwriting the field's undo history) and it becomes a `Secret` without another copy;
// the field is empty afterwards. The field reads the text in place (`text.with`), never as a clone that would be freed
// as it is. It is never logged or put into IPC answers. Out of reach: the earlier values of `TextInput::text` (HyperTK's
// props free a replaced value as it is).
//
// Owner: p2-osd-power-tray-dialogs.

use std::rc::Rc;

use hypertk::input::CursorShape;
use hypertk::text_input::InputMethodHints;
use hypertk::{
    EchoMode, HoverHandler, Item, Memo, Prop, Rectangle, Signal, Subscription, TapHandler,
    TextInput, VAlign, untracked,
};

use crate::context::Shell;
use crate::core::keyboard_state::{KeyboardState, ShellFieldCallbacks};
use crate::core::screen_profile::ScreenProfile;
use crate::services::agents::Secret;
use crate::widgets::icon::{self, Icon};

/// A text field of a dialog.
#[allow(
    dead_code,
    reason = "the QML file's properties (docs/SHELL.md section 22), read by its tests; the children live as long as it"
)]
pub struct PasswordField {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// The field's id for the on-screen keyboard (`<dialog kind>-<key>:<screen>`).
    pub field_id: String,
    /// The input.
    pub input: TextInput,
    /// The placeholder ("Password", ...).
    pub placeholder: Prop<String>,
    /// The text is a secret: dots, and the show/hide button.
    pub secret: Prop<bool>,
    /// The secret is shown in clear (the show/hide button).
    pub shown: Prop<bool>,
    /// Drawn with the error border.
    pub error: Prop<bool>,
    /// Digits only, at most this many (a passkey: 6; 0: any text).
    pub digits: Prop<u32>,
    /// At most this many characters (0: no limit); a PIN: 16.
    pub max_length: Prop<usize>,
    /// The field has text.
    pub filled: Memo<bool>,
    /// Enter.
    pub accepted: Signal<()>,
    keyboard_state: Rc<KeyboardState>,
    parts: FieldParts,
}

#[allow(
    dead_code,
    reason = "the children and handlers live as long as the field"
)]
struct FieldParts {
    background: Rectangle,
    toggle: Item,
    toggle_glyph: Rc<Icon>,
    toggle_tap: TapHandler,
    toggle_hover: HoverHandler,
    field_tap: TapHandler,
    subscriptions: Vec<Subscription>,
}

impl PasswordField {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, field_id: &str) -> Rc<PasswordField> {
        let theme = shell.theme.clone();
        let background = Rectangle::new();
        let item = background.item.clone();
        let placeholder = Prop::new(String::new());
        let secret = Prop::new(true);
        let shown = Prop::new(false);
        let error = Prop::new(false);
        let digits = Prop::new(0u32);
        let max_length = Prop::new(0usize);
        let accepted: Signal<()> = Signal::new();
        {
            let profile = profile.clone();
            item.implicit_height.bind(move || {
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
        item.add_child(&input.item);
        let focused = input.item.active_focus();
        {
            let (profile, focused, error) = (profile.clone(), focused.clone(), error.clone());
            background.border_width.bind(move || {
                profile.dp(if focused.get() || error.get() {
                    2.0
                } else {
                    1.0
                }) as f32
            });
        }
        {
            let (theme, focused, error) = (theme.clone(), focused.clone(), error.clone());
            background.border_color.bind(move || {
                if error.get() {
                    theme.error.get()
                } else if focused.get() {
                    theme.primary.get()
                } else {
                    theme.outline.get()
                }
            });
        }

        // The show/hide button at the end of a secret field.
        let toggle = Item::new();
        item.add_child(&toggle);
        {
            let profile = profile.clone();
            toggle.width.bind(move || profile.dp(40.0) as f32);
        }
        {
            let width = toggle.width.clone();
            toggle.height.bind(move || width.get());
        }
        {
            let (width, toggle_width) = (item.width.clone(), toggle.width.clone());
            toggle.x.bind(move || width.get() - toggle_width.get());
        }
        {
            let (height, toggle_height) = (item.height.clone(), toggle.height.clone());
            toggle
                .y
                .bind(move || ((height.get() - toggle_height.get()) / 2.0).round());
        }
        {
            let secret = secret.clone();
            toggle.visible.bind(move || secret.get());
        }
        {
            let accessible = toggle.accessible();
            accessible.role.set(hypertk::a11y::Role::Button);
            let shown = shown.clone();
            accessible.name.bind(move || {
                if shown.get() {
                    "Hide password".to_owned()
                } else {
                    "Show password".to_owned()
                }
            });
        }
        let toggle_glyph = Icon::new(shell);
        toggle.add_child(&toggle_glyph.item);
        toggle_glyph.item.anchors().center_in(Some(&toggle));
        {
            let shown = shown.clone();
            toggle_glyph.name.bind(move || {
                if shown.get() {
                    "visibility_off".to_owned()
                } else {
                    "visibility".to_owned()
                }
            });
        }
        {
            let profile = profile.clone();
            toggle_glyph.size.bind(move || profile.dp(24.0));
        }
        {
            let theme = theme.clone();
            toggle_glyph
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        let toggle_tap = TapHandler::new(&toggle);
        {
            let shown = shown.clone();
            toggle_tap
                .tapped
                .connect(move |_| shown.set(!shown.get_untracked()))
                .detach();
        }
        let toggle_hover = HoverHandler::new(&toggle);
        toggle_hover.cursor_shape.set(Some(CursorShape::Pointer));

        // The input, 12 dp in from the edges (and clear of the show/hide button).
        {
            let profile = profile.clone();
            input.item.x.bind(move || profile.dp(12.0) as f32);
        }
        {
            let (width, profile, secret, toggle_width) = (
                item.width.clone(),
                profile.clone(),
                secret.clone(),
                toggle.width.clone(),
            );
            input.item.width.bind(move || {
                let end = if secret.get() {
                    toggle_width.get()
                } else {
                    profile.dp(12.0) as f32
                };
                (width.get() - profile.dp(12.0) as f32 - end).max(0.0)
            });
        }
        {
            let height = item.height.clone();
            input.item.height.bind(move || height.get());
        }
        input.vertical_alignment.set(VAlign::Center);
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
            let profile = profile.clone();
            input
                .font_size
                .bind(move || icon::pixel_size(profile.dp(15.0)));
        }
        {
            let placeholder = placeholder.clone();
            input.placeholder_text.bind(move || placeholder.get());
        }
        {
            let theme = theme.clone();
            input
                .placeholder_color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let (secret, shown) = (secret.clone(), shown.clone());
            input.echo_mode.bind(move || {
                if secret.get() && !shown.get() {
                    EchoMode::Password
                } else {
                    EchoMode::Normal
                }
            });
        }
        {
            let (digits, max_length) = (digits.clone(), max_length.clone());
            input
                .max_length
                .bind(move || match (digits.get(), max_length.get()) {
                    (0, 0) => None,
                    (0, length) => Some(length),
                    (digits, _) => Some(digits as usize),
                });
        }
        {
            let (secret, digits) = (secret.clone(), digits.clone());
            input.input_method_hints.bind(move || {
                let mut hints = InputMethodHints::NO_PREDICTIVE_TEXT.0;
                if secret.get() {
                    hints |= InputMethodHints::SENSITIVE_DATA.0;
                }
                if digits.get() > 0 {
                    hints |= InputMethodHints::DIGITS_ONLY.0;
                }
                InputMethodHints(hints)
            });
        }
        let filled = {
            let text = input.text.clone();
            Memo::new(move || text.with(|text| !text.is_empty()))
        };
        {
            let accepted = accepted.clone();
            input.accepted.connect(move |_| accepted.emit(())).detach();
        }
        let field_tap = TapHandler::new(&input.item);

        Rc::new_cyclic(|this: &std::rc::Weak<PasswordField>| {
            let mut subscriptions = Vec::new();
            // A digits-only field drops whatever else is typed or pasted.
            {
                let (text, digits) = (input.text.clone(), digits.clone());
                subscriptions.push(input.text.on_change(move |value| {
                    if digits.get_untracked() > 0 && value.chars().any(|c| !c.is_ascii_digit()) {
                        text.set(value.chars().filter(char::is_ascii_digit).collect());
                    }
                }));
            }
            // The on-screen keyboard types into the field while it has the focus.
            {
                let this = this.clone();
                subscriptions.push(focused.on_change(move |&focused| {
                    if let Some(field) = this.upgrade() {
                        if focused {
                            field.announce();
                        } else {
                            field.keyboard_state.blur_shell_field(&field.field_id);
                        }
                    }
                }));
            }
            {
                let this = this.clone();
                field_tap
                    .tapped
                    .connect(move |_| {
                        if let Some(field) = this.upgrade() {
                            field.announce();
                        }
                    })
                    .detach();
            }
            PasswordField {
                item,
                profile,
                field_id: field_id.to_owned(),
                input,
                placeholder,
                secret,
                shown,
                error,
                digits,
                max_length,
                filled,
                accepted,
                keyboard_state: shell.keyboard_state.clone(),
                parts: FieldParts {
                    background,
                    toggle,
                    toggle_glyph,
                    toggle_tap,
                    toggle_hover,
                    field_tap,
                    subscriptions,
                },
            }
        })
    }

    /// `KeyboardState.focusShellField(fieldId, purpose, screen, callbacks)`.
    fn announce(self: &Rc<Self>) {
        let purpose = if self.secret.get_untracked() {
            "password"
        } else if self.digits.get_untracked() > 0 {
            "digits"
        } else {
            "normal"
        };
        let input = self.input.clone();
        let insert = {
            let input = input.clone();
            Rc::new(move |text: &str| input.insert(input.cursor_position.get_untracked(), text))
        };
        let backspace = {
            let input = input.clone();
            Rc::new(move || {
                let (start, end) = (
                    input.selection_start.get_untracked(),
                    input.selection_end.get_untracked(),
                );
                if start != end {
                    input.remove(start, end);
                } else {
                    let cursor = input.cursor_position.get_untracked();
                    if cursor > 0 {
                        let before =
                            untracked(|| input.text.with(|text| previous_boundary(text, cursor)));
                        input.remove(before, cursor);
                    }
                }
            })
        };
        let enter = {
            let accepted = self.accepted.clone();
            Rc::new(move || accepted.emit(()))
        };
        let key = {
            let input = input.clone();
            Rc::new(move |name: &str| {
                let cursor = input.cursor_position.get_untracked();
                let target = untracked(|| {
                    input.text.with(|text| match name {
                        "Left" => Some(previous_boundary(text, cursor)),
                        "Right" => Some(next_boundary(text, cursor)),
                        _ => None,
                    })
                });
                if let Some(target) = target {
                    input.cursor_position.set(target);
                }
            })
        };
        self.keyboard_state.focus_shell_field(
            &self.field_id,
            purpose,
            &self.profile.screen.name,
            ShellFieldCallbacks {
                insert,
                backspace,
                enter,
                key,
                auto_show: true,
            },
        );
    }

    /// The text as a `Secret` (moved out of the field's buffer, never copied); the field is cleared.
    pub fn take(&self) -> Secret {
        Secret::new(self.input.take_text().into_string())
    }

    /// Fills the field (a value NetworkManager gave, an identity; never logged).
    pub fn set_text(&self, text: &Secret) {
        self.input.text.set(text.expose().to_owned());
    }

    /// Empties the field.
    pub fn clear(&self) {
        self.input.text.set(String::new());
    }

    /// Takes the keyboard focus.
    pub fn focus(&self) {
        self.input.item.force_active_focus();
    }

    /// The text field's background (tests).
    #[cfg(test)]
    pub(crate) fn background(&self) -> &Rectangle {
        &self.parts.background
    }

    /// The show/hide button (tests).
    #[cfg(test)]
    pub(crate) fn toggle(&self) -> &Item {
        &self.parts.toggle
    }

    /// The show/hide button's icon name (tests).
    #[cfg(test)]
    pub(crate) fn toggle_icon(&self) -> String {
        self.parts.toggle_glyph.name.get()
    }

    /// The border colour (tests).
    #[cfg(test)]
    pub(crate) fn border_color(&self) -> hypertk::core::geom::Color {
        self.parts.background.border_color.get()
    }
}

impl Drop for PasswordField {
    fn drop(&mut self) {
        // `Component.onDestruction: KeyboardState.blurShellField(fieldId)`.
        self.keyboard_state.blur_shell_field(&self.field_id);
    }
}

/// The byte offset of the character boundary before `offset` (0 at the start).
fn previous_boundary(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())]
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index)
}

/// The byte offset of the character boundary after `offset` (the end at the end).
fn next_boundary(text: &str, offset: usize) -> usize {
    let offset = offset.min(text.len());
    text[offset..]
        .chars()
        .next()
        .map_or(text.len(), |c| offset + c.len_utf8())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::input::Keysym;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn setup(input: &str) -> (Shell, HeadlessWindow, Rc<PasswordField>) {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(400.0, 100.0));
        let field = PasswordField::new(&shell, profile, "polkit-password:HEADLESS-1");
        window.content_item().add_child(&field.item);
        field.item.width.set(300.0);
        window.keyboard_focus(true);
        window.frame(ms(1000));
        (shell, window, field)
    }

    fn type_text(window: &HeadlessWindow, text: &str, at: u64) {
        for (index, c) in text.chars().enumerate() {
            let s = c.to_string();
            window.press_key(
                Keysym(u32::from(c)),
                0,
                Some(&s),
                ms(at + index as u64 * 10),
            );
        }
    }

    #[test]
    fn looks_like_the_shades_password_field() {
        let (shell, _window, field) = setup(r#"{"touch": true, "tabletMode": true}"#);
        let profile = &field.profile;
        assert_eq!(field.item.height.get(), profile.dp(48.0) as f32);
        assert_eq!(field.background().radius.get(), profile.dp(12.0) as f32);
        assert_eq!(
            field.background().color.get(),
            shell.theme.surface_container_highest.get()
        );
        assert_eq!(
            field.background().border_width.get(),
            profile.dp(1.0) as f32
        );
        assert_eq!(field.border_color(), shell.theme.outline.get());
        field.focus();
        assert!(field.input.item.active_focus().get());
        assert_eq!(
            field.background().border_width.get(),
            profile.dp(2.0) as f32
        );
        assert_eq!(field.border_color(), shell.theme.primary.get());
        field.error.set(true);
        assert_eq!(field.border_color(), shell.theme.error.get());
        assert_eq!(
            field.input.font_size.get(),
            icon::pixel_size(profile.dp(15.0))
        );
        // A secret: dots and the show/hide button.
        assert_eq!(field.input.echo_mode.get(), EchoMode::Password);
        assert!(field.toggle().visible.get());
        assert_eq!(field.toggle_icon(), "visibility");
        field.shown.set(true);
        assert_eq!(field.input.echo_mode.get(), EchoMode::Normal);
        assert_eq!(field.toggle_icon(), "visibility_off");
        field.secret.set(false);
        assert!(!field.toggle().visible.get());
        let (_shell, _window, field) = setup(r#"{"pointer": true}"#);
        assert_eq!(field.item.height.get(), field.profile.dp(40.0) as f32);
    }

    #[test]
    fn take_hands_a_secret_and_clears() {
        let (shell, window, field) = setup(r#"{"pointer": true}"#);
        field.placeholder.set("Password".into());
        assert_eq!(field.input.placeholder_text.get(), "Password");
        field.focus();
        window.frame(ms(1010));
        // Announced to the on-screen keyboard as a password field.
        let announced = shell.keyboard_state.shell_field.get().expect("announced");
        assert_eq!(announced.id, "polkit-password:HEADLESS-1");
        assert_eq!(announced.purpose, "password");
        assert_eq!(announced.screen, "HEADLESS-1");
        type_text(&window, "made-up-1", 1100);
        assert!(field.filled.get());
        let accepted = Rc::new(std::cell::Cell::new(0));
        {
            let accepted = accepted.clone();
            field
                .accepted
                .connect(move |_| accepted.set(accepted.get() + 1))
                .detach();
        }
        window.press_key(Keysym::RETURN, 0, None, ms(1300));
        assert_eq!(accepted.get(), 1);
        let secret = field.take();
        assert_eq!(secret.expose(), "made-up-1");
        assert_eq!(format!("{secret:?}"), "Secret(..)");
        assert!(!field.filled.get());
        assert_eq!(field.input.text.get(), "");
        // Nothing of it is left in the field's history: Ctrl+Z brings nothing back.
        assert!(!field.input.can_undo.get());
        window.press_key(Keysym(u32::from('z')), 4, None, ms(1350));
        assert_eq!(field.input.text.get(), "");
        // The keyboard's callbacks type into it.
        let callbacks = shell.keyboard_state.shell_field.get().unwrap().callbacks;
        (callbacks.insert)("ab");
        (callbacks.backspace)();
        assert_eq!(field.input.text.get(), "a");
        (callbacks.enter)();
        assert_eq!(accepted.get(), 2);
        // Losing the field blurs it.
        drop(callbacks);
        drop(field);
        assert!(shell.keyboard_state.shell_field.get().is_none());
    }

    #[test]
    fn digits_only() {
        let (shell, window, field) = setup(r#"{"pointer": true}"#);
        field.secret.set(false);
        field.digits.set(6);
        field.focus();
        window.frame(ms(1010));
        assert_eq!(
            shell.keyboard_state.shell_field.get().unwrap().purpose,
            "digits"
        );
        type_text(&window, "12a34567", 1100);
        assert_eq!(field.input.text.get(), "123456");
        field.set_text(&Secret::copy_from("9x9"));
        assert_eq!(field.input.text.get(), "99");
        field.clear();
        assert!(!field.filled.get());
        // A PIN: any text, at most 16 characters.
        field.digits.set(0);
        field.max_length.set(16);
        type_text(&window, "abcdefghijklmnopqrs", 1300);
        assert_eq!(field.input.text.get(), "abcdefghijklmnop");
    }

    #[test]
    fn boundaries() {
        assert_eq!(previous_boundary("aé", 3), 1);
        assert_eq!(previous_boundary("a", 0), 0);
        assert_eq!(next_boundary("éa", 0), 2);
        assert_eq!(next_boundary("a", 1), 1);
    }
}
