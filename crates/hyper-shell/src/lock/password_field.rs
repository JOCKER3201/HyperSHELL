// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/PasswordField.qml
// See LICENSES/Apache-2.0.txt.
//
// The bouncer's password field, after Android's (PasswordBouncer.kt: 276 dp wide, 28 dp corners, a secondary outline
// while focused, the text centred). Enter submits, Escape closes the bouncer; a wrong password shakes it and clears it.
// The text is shown as dots and cannot be copied.
//
// PORT: the field is not a `TextInput` holding the text: the typed password lives only in the controller's wiped buffer
// (docs/SHELL-P4.md, "Secrets"). The field is a focusable item whose key handler (`Item::on_key`, with active focus)
// gives every key to `Lock::note_key`, types a key's text (no control characters, no Control, Alt or Logo held) with
// `AuthController::type_text`, removes the last character on BackSpace, submits on Return and KP_Enter and hides the
// bouncer on Escape; it draws `input_length` "•" (passwordCharacter, passwordMaskDelay 0) centred in Google Sans Flex
// at 20 dp with 2 dp letter spacing, and a caret while focused and not read-only (TextInput's 500 ms blink, 1 px wide,
// after the last dot). What `TextInput` adds beyond that (moving the cursor inside the password, selecting, pasting) is
// not there. The placeholder, the submit button with its spinner (RotationAnimation 1000 ms, infinite), the Caps Lock
// row (opacity 150 ms) and the shake are the QML's; the submit button's `MouseArea` is a `TapHandler` enabled while
// the controller can submit.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::lock::lock_layout;
use hypertk::anim::Easing;
use hypertk::core::geom::Transform;
use hypertk::input::{CursorShape, KeyEvent, Keysym};
use hypertk::{
    Anim, Animation, Behavior, HAlign, HoverHandler, Item, Loops, Memo, Prop, PropertyAnimation,
    Rectangle, SequentialAnimation, Subscription, TapHandler, Text, Timer,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::lock::auth_controller::AuthController;
use crate::lock::lock::Lock;
use crate::widgets::icon::{self, Icon, pixel_size};

/// The shake (`shake`): the x offsets in units of `amplitude` (12 dp) and the steps' durations in ms with their easing
/// (OutQuad, InOutQuad ×3, OutQuad).
pub const SHAKE_STEPS: [(f64, u64); 5] =
    [(-1.0, 50), (1.0, 80), (-0.66, 80), (0.33, 80), (0.0, 60)];
/// `shake.amplitude` in dp.
pub const SHAKE_AMPLITUDE_DP: f64 = 12.0;
/// TextInput's caret blink (`cursorFlashTime` 1000 ms: on and off 500 ms each).
const CARET_BLINK_MS: u64 = 500;

/// A key's text that types into the field: printable (no control character) with neither Control, Alt nor Logo held.
pub(crate) fn typed_text(event: &KeyEvent) -> Option<&str> {
    let modifiers = event.modifiers;
    if modifiers.ctrl() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    event
        .text
        .as_deref()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

/// The bouncer's password field (`PasswordField.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct PasswordField {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `auth` (the lock's controller).
    pub auth: Rc<AuthController>,
    /// `hasFocus`.
    pub has_focus: Memo<bool>,
    /// `fieldHeight`: `dp(PASSWORD_FIELD_HEIGHT_DP)`.
    pub field_height: Memo<f64>,
    /// `implicitWidth`: `dp(PASSWORD_FIELD_WIDTH_DP)`.
    pub implicit_width: Memo<f64>,
    /// `implicitHeight`: the field, the Caps Lock row (20 dp) and its 12 dp margin.
    pub implicit_height: Memo<f64>,
    /// The shake's current offset (the field's `Translate`), logical px.
    pub shake_offset: Memo<f64>,
    parts: Parts,
}

/// The field's items, animations and handlers (they live as long as the field).
#[allow(
    dead_code,
    reason = "the children, animations and handlers live as long as the field; the tests read them"
)]
struct Parts {
    field: Rectangle,
    input: Item,
    dots: Text,
    caret: Rectangle,
    caret_blink: Timer,
    placeholder: Text,
    submit: Rectangle,
    submit_icon: Rc<Icon>,
    spinner: PropertyAnimation<f32>,
    submit_tap: TapHandler,
    submit_hover: HoverHandler,
    caps_row: Item,
    caps_icon: Rc<Icon>,
    caps_text: Text,
    caps_behavior: Behavior,
    shake: SequentialAnimation,
    /// The shake's steps (their `to` follows `amplitude` when the shake starts) and `amplitude` itself.
    shake_steps: Vec<PropertyAnimation<f64>>,
    shake_amplitude: Memo<f64>,
    shake_prop: Prop<f64>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl PasswordField {
    /// The field of `lock`'s controller on `parent`; it shakes and takes the focus on the controller's `rejected`.
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        lock: &Rc<Lock>,
        parent: &Item,
    ) -> Rc<PasswordField> {
        let theme = shell.theme.clone();
        let auth = lock.auth.clone();
        let weak_lock = Rc::downgrade(lock);
        let item = Item::new();
        parent.add_child(&item);
        let dp = |value: f64| {
            let profile = profile.clone();
            Memo::new(move || profile.dp(value))
        };
        let field_height = dp(lock_layout::PASSWORD_FIELD_HEIGHT_DP);
        let implicit_width = dp(lock_layout::PASSWORD_FIELD_WIDTH_DP);
        let implicit_height = {
            let (profile, field_height) = (profile.clone(), field_height.clone());
            Memo::new(move || field_height.get() + profile.dp(20.0) + profile.dp(12.0))
        };
        {
            let implicit_width = implicit_width.clone();
            item.implicit_width
                .bind(move || implicit_width.get() as f32);
        }
        {
            let implicit_height = implicit_height.clone();
            item.implicit_height
                .bind(move || implicit_height.get() as f32);
        }
        {
            let implicit = item.implicit_height.clone();
            item.height.bind(move || implicit.get());
        }

        let field = Rectangle::new();
        item.add_child(&field);
        {
            let width = item.width.clone();
            field.width.bind(move || width.get());
        }
        {
            let field_height = field_height.clone();
            field.height.bind(move || field_height.get() as f32);
        }
        {
            let profile = profile.clone();
            field
                .radius
                .bind(move || profile.surface_radius(28.0) as f32);
        }
        {
            let theme = theme.clone();
            field.color.bind(move || theme.surface_container_high.get());
        }
        let shake_prop = Prop::new(0.0f64);
        {
            let shake = shake_prop.clone();
            field
                .transform
                .bind(move || Transform::translate(shake.get() as f32, 0.0));
        }

        // The submit button, at the end of the field.
        let submit = Rectangle::new();
        field.add_child(&submit);
        {
            let (field_height, profile) = (field_height.clone(), profile.clone());
            submit
                .width
                .bind(move || (field_height.get() - profile.dp(16.0)) as f32);
        }
        {
            let width = submit.width.clone();
            submit.height.bind(move || width.get());
        }
        {
            let width = submit.width.clone();
            submit.radius.bind(move || width.get() / 2.0);
        }
        {
            let (field_width, width, profile) =
                (field.width.clone(), submit.width.clone(), profile.clone());
            submit
                .x
                .bind(move || field_width.get() - width.get() - profile.dp(8.0) as f32);
        }
        // `anchors.verticalCenter: parent.verticalCenter` (rounded to whole pixels, as Qt's centring anchors are).
        submit
            .anchors()
            .vertical_center(Some(field.vertical_center()));
        {
            let (busy, length) = (auth.busy.clone(), auth.input_length.clone());
            submit.visible.bind(move || busy.get() || length.get() > 0);
        }
        {
            let theme = theme.clone();
            submit.color.bind(move || theme.secondary_container.get());
        }
        let submit_icon = Icon::new(shell);
        submit.add_child(&submit_icon.item);
        submit_icon.item.anchors().center_in(Some(&submit));
        {
            let busy = auth.busy.clone();
            submit_icon.name.bind(move || {
                if busy.get() {
                    "progress_activity".to_owned()
                } else {
                    "arrow_forward".to_owned()
                }
            });
        }
        {
            let profile = profile.clone();
            submit_icon.size.bind(move || profile.dp(24.0));
        }
        {
            let theme = theme.clone();
            submit_icon
                .color
                .bind(move || theme.secondary_container_text.get());
        }
        let spinner = PropertyAnimation::new(&submit_icon.item.rotation, Anim::duration_ms(1000));
        spinner.set_from(Some(0.0));
        spinner.set_to(360.0);
        spinner.set_loops(Loops::Infinite);

        // The input: the dots, the caret and the keys.
        let input = Item::new();
        field.add_child(&input);
        {
            let (submit_width, profile) = (submit.width.clone(), profile.clone());
            input
                .x
                .bind(move || submit_width.get() + profile.dp(16.0) as f32);
        }
        {
            let (field_width, submit_width, profile) =
                (field.width.clone(), submit.width.clone(), profile.clone());
            input.width.bind(move || {
                f32::max(
                    0.0,
                    field_width.get() - 2.0 * (submit_width.get() + profile.dp(16.0) as f32),
                )
            });
        }
        {
            let height = field.height.clone();
            input.height.bind(move || height.get());
        }
        input.clip.set(true);
        let has_focus = input.active_focus();
        {
            let (has_focus, profile) = (has_focus.clone(), profile.clone());
            field.border_width.bind(move || {
                if has_focus.get() {
                    profile.dp(2.0) as f32
                } else {
                    0.0
                }
            });
        }
        {
            let (theme, is_error) = (theme.clone(), auth.message_is_error.clone());
            field.border_color.bind(move || {
                if is_error.get() {
                    theme.error.get()
                } else {
                    theme.secondary.get()
                }
            });
        }
        let dots = icon::text(shell);
        input.add_child(&dots);
        {
            let length = auth.input_length.clone();
            dots.text.bind(move || "•".repeat(length.get()));
        }
        {
            let theme = theme.clone();
            dots.color.bind(move || theme.surface_text.get());
        }
        {
            let profile = profile.clone();
            dots.font_size.bind(move || pixel_size(profile.dp(20.0)));
        }
        {
            let profile = profile.clone();
            dots.letter_spacing.bind(move || profile.dp(2.0) as f32);
        }
        dots.horizontal_alignment.set(HAlign::Center);
        {
            let (width, dots_width) = (input.width.clone(), dots.implicit_width.clone());
            dots.x.bind(move || (width.get() - dots_width.get()) / 2.0);
        }
        {
            let (height, dots_height) = (input.height.clone(), dots.implicit_height.clone());
            dots.y
                .bind(move || (height.get() - dots_height.get()) / 2.0);
        }
        let caret = Rectangle::new();
        input.add_child(&caret);
        caret.width.set(1.0);
        {
            let height = dots.implicit_height.clone();
            caret.height.bind(move || height.get());
        }
        {
            let (x, width) = (dots.x.clone(), dots.implicit_width.clone());
            caret.x.bind(move || x.get() + width.get());
        }
        {
            let y = dots.y.clone();
            caret.y.bind(move || y.get());
        }
        {
            let theme = theme.clone();
            caret.color.bind(move || theme.surface_text.get());
        }
        // `cursorVisible: activeFocus && !readOnly`, blinking.
        let caret_on = Prop::new(true);
        let caret_wanted = {
            let (has_focus, accepts) = (has_focus.clone(), auth.accepts_input.clone());
            Memo::new(move || has_focus.get() && accepts.get())
        };
        {
            let (wanted, on) = (caret_wanted.clone(), caret_on.clone());
            caret.visible.bind(move || wanted.get() && on.get());
        }
        let caret_blink = Timer::with_interval(Duration::from_millis(CARET_BLINK_MS));
        caret_blink.repeat.set(true);
        {
            let wanted = caret_wanted.clone();
            caret_blink.running.bind(move || wanted.get());
        }
        {
            let on = caret_on.clone();
            caret_blink
                .triggered
                .connect(move |_| on.set(!on.get_untracked()))
                .detach();
        }
        let mut subscriptions = Vec::new();
        {
            // An edit or new focus shows the caret again.
            let (on, blink) = (caret_on.clone(), caret_blink.clone());
            subscriptions.push(auth.input_length.on_change(move |_| {
                on.set(true);
                if blink.running.get_untracked() {
                    blink.restart();
                }
            }));
        }
        {
            let on = caret_on.clone();
            subscriptions.push(caret_wanted.on_change(move |_| on.set(true)));
        }
        {
            let (weak_lock, auth) = (weak_lock.clone(), auth.clone());
            input
                .on_key(move |event| handle_key(&weak_lock, &auth, event))
                .detach();
        }

        // While empty and waiting for focus, the field says what it wants.
        let placeholder = icon::text(shell);
        field.add_child(&placeholder);
        placeholder.anchors().center_in(Some(&field));
        placeholder.text.set("Password".to_owned());
        {
            let theme = theme.clone();
            placeholder
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let profile = profile.clone();
            placeholder
                .font_size
                .bind(move || pixel_size(profile.dp(16.0)));
        }
        {
            let (length, busy, has_focus) = (
                auth.input_length.clone(),
                auth.busy.clone(),
                has_focus.clone(),
            );
            placeholder
                .visible
                .bind(move || length.get() == 0 && !busy.get() && !has_focus.get());
        }

        let submit_hover = HoverHandler::new(&submit);
        submit_hover.cursor_shape.set(Some(CursorShape::Pointer));
        let submit_tap = TapHandler::new(&submit);
        {
            let can_submit = auth.can_submit.clone();
            submit_tap.enabled.bind(move || can_submit.get());
        }
        {
            let (auth, input) = (auth.clone(), input.downgrade());
            submit_tap
                .tapped
                .connect(move |_| {
                    auth.submit();
                    if let Some(input) = input.upgrade() {
                        input.force_active_focus();
                    }
                })
                .detach();
        }

        // Caps Lock.
        let caps_row = Item::new();
        item.add_child(&caps_row);
        {
            let profile = profile.clone();
            caps_row.height.bind(move || profile.dp(20.0) as f32);
        }
        {
            let (field_height, profile) = (field.height.clone(), profile.clone());
            caps_row
                .y
                .bind(move || field_height.get() + profile.dp(12.0) as f32);
        }
        let caps_icon = Icon::new(shell);
        caps_row.add_child(&caps_icon.item);
        caps_icon.name.set("keyboard_capslock".to_owned());
        {
            let profile = profile.clone();
            caps_icon.size.bind(move || profile.dp(18.0));
        }
        {
            let theme = theme.clone();
            caps_icon.color.bind(move || theme.tertiary.get());
        }
        let caps_text = icon::text(shell);
        caps_row.add_child(&caps_text);
        caps_text.text.set("Caps Lock is on".to_owned());
        {
            let theme = theme.clone();
            caps_text.color.bind(move || theme.tertiary.get());
        }
        {
            let profile = profile.clone();
            caps_text
                .font_size
                .bind(move || pixel_size(profile.dp(14.0)));
        }
        // The Row's icon and text `anchors.verticalCenter: parent.verticalCenter`.
        caps_icon
            .item
            .anchors()
            .vertical_center(Some(caps_row.vertical_center()));
        caps_text
            .anchors()
            .vertical_center(Some(caps_row.vertical_center()));
        {
            let (icon_width, profile) = (caps_icon.item.width.clone(), profile.clone());
            caps_text
                .x
                .bind(move || icon_width.get() + profile.dp(6.0) as f32);
        }
        {
            let (x, text_width) = (caps_text.x.clone(), caps_text.implicit_width.clone());
            caps_row.width.bind(move || x.get() + text_width.get());
        }
        // `anchors.horizontalCenter: parent.horizontalCenter`.
        caps_row
            .anchors()
            .horizontal_center(Some(item.horizontal_center()));
        let caps_lock = lock.caps_lock.clone();
        caps_row
            .opacity
            .set(if caps_lock.get_untracked() { 1.0 } else { 0.0 });
        let caps_behavior = caps_row.opacity.behavior(Anim::duration_ms(150));
        caps_row
            .opacity
            .bind(move || if caps_lock.get() { 1.0 } else { 0.0 });

        // A wrong password shakes the field sideways.
        // `amplitude` is a binding (`profile.dp(12)`): the steps take its value each time the shake starts
        // (`shake_with`), so that a screen whose density changed shakes by its own 12 dp.
        let shake = SequentialAnimation::new();
        let shake_amplitude = dp(SHAKE_AMPLITUDE_DP);
        let mut shake_steps = Vec::with_capacity(SHAKE_STEPS.len());
        for (step, &(to, ms)) in SHAKE_STEPS.iter().enumerate() {
            let easing = if step == 0 || step == SHAKE_STEPS.len() - 1 {
                Easing::OutQuad
            } else {
                Easing::InOutQuad
            };
            let animation =
                PropertyAnimation::new(&shake_prop, Anim::duration_ms(ms).easing(easing));
            animation.set_to(to * shake_amplitude.get_untracked());
            shake.add(animation.clone());
            shake_steps.push(animation);
        }
        let shake_offset = shake_prop.read_only();

        let field_handle = Rc::new(PasswordField {
            item,
            profile: profile.clone(),
            auth: auth.clone(),
            has_focus,
            field_height,
            implicit_width,
            implicit_height,
            shake_offset,
            parts: Parts {
                field,
                input,
                dots,
                caret,
                caret_blink,
                placeholder,
                submit,
                submit_icon,
                spinner,
                submit_tap,
                submit_hover,
                caps_row,
                caps_icon,
                caps_text,
                caps_behavior,
                shake,
                shake_steps,
                shake_amplitude,
                shake_prop,
                subscriptions: RefCell::new(Vec::new()),
            },
        });
        {
            let weak = Rc::downgrade(&field_handle);
            subscriptions.push(auth.rejected.connect(move |_| {
                if let Some(field) = weak.upgrade() {
                    field.shake();
                    field.focus_input();
                }
            }));
        }
        {
            // The spinner runs while the password is checked; its rotation goes back to 0 when it stops.
            let (spinner, rotation) = (
                field_handle.parts.spinner.clone(),
                field_handle.parts.submit_icon.item.rotation.clone(),
            );
            subscriptions.push(auth.busy.on_change(move |&busy| {
                if busy {
                    spinner.start();
                } else {
                    spinner.stop();
                    rotation.set(0.0);
                }
            }));
        }
        *field_handle.parts.subscriptions.borrow_mut() = subscriptions;
        field_handle
    }

    /// `shake.restart()`, its steps going to the multiples of the current `amplitude`.
    fn shake(&self) {
        let amplitude = self.parts.shake_amplitude.get_untracked();
        for (animation, &(to, _)) in self.parts.shake_steps.iter().zip(SHAKE_STEPS.iter()) {
            animation.set_to(to * amplitude);
        }
        self.parts.shake.start();
    }

    /// `focusInput()`: `forceActiveFocus` on the field.
    pub fn focus_input(&self) {
        self.parts.input.force_active_focus();
    }
}

/// `Keys.onPressed` of the input, with TextInput's own typing and Backspace after it.
fn handle_key(lock: &Weak<Lock>, auth: &AuthController, event: &KeyEvent) -> bool {
    if !hypertk::focus::is_press(event) {
        return false;
    }
    let Some(lock) = lock.upgrade() else {
        return false;
    };
    lock.note_key(
        event.keysym.0,
        event.text.as_deref().unwrap_or(""),
        event.modifiers.shift(),
    );
    match event.keysym {
        Keysym::RETURN | Keysym::KP_ENTER => {
            auth.submit();
            true
        }
        Keysym::ESCAPE => {
            lock.hide_bouncer();
            true
        }
        Keysym::BACKSPACE => {
            auth.backspace();
            true
        }
        _ => match typed_text(event) {
            Some(text) => {
                auth.type_text(text);
                true
            }
            None => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::lock::auth_flow::State;
    use hypertk::core::EventLoop;
    use hypertk::core::geom::{Point, Size as WindowSize};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::pam::PamOutcome;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        lock: Rc<Lock>,
        window: HeadlessWindow,
        field: Rc<PasswordField>,
        _event_loop: EventLoop,
    }

    fn fixture() -> Fixture {
        let event_loop = EventLoop::current().unwrap_or_else(|| EventLoop::new().unwrap());
        let shell = ShellContext::headless(HeadlessOptions {
            displays: Some(r#"{"HEADLESS-1": {"diagonal": 13.3}}"#.into()),
            input: Some(r#"{"pointer": true, "keyboard": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let lock = Lock::new(&shell).unwrap();
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 800.0, 1.0));
        let window = HeadlessWindow::new(WindowSize::new(1280.0, 800.0));
        let field = PasswordField::new(&shell, profile, &lock, &window.content_item());
        field.item.width.set(field.implicit_width.get() as f32);
        field.item.x.set(100.0);
        field.item.y.set(100.0);
        window.frame(ms(1000));
        Fixture {
            shell,
            lock,
            window,
            field,
            _event_loop: event_loop,
        }
    }

    /// Where an item of `size` stands when Qt's centring anchors centre it in its parent of `target`
    /// (`anchors.alignWhenCentered`, true by default: a size whose whole part is odd is centred at
    /// `(size + 1) / 2`, then the position is rounded; HyperTK's docs/api/hypertk.md, observed with Qt 6).
    fn qt_centred(target: f32, size: f32) -> f32 {
        let centre = |size: f32| {
            if (size.trunc() as i64) % 2 != 0 {
                (size + 1.0) / 2.0
            } else {
                size / 2.0
            }
        };
        (centre(target) - centre(size)).round()
    }

    #[test]
    fn the_submit_button_and_the_caps_lock_row_are_centred_as_qts_anchors_centre_them() {
        // PasswordField.qml: the submit button `anchors.verticalCenter`, the Caps Lock row
        // `anchors.horizontalCenter`, its icon and text `anchors.verticalCenter`. Across densities and scales some
        // of these centres fall between pixels; Qt's anchors put them on whole pixels.
        let mut between_pixels = 0;
        for (diagonal, scale) in [
            (6.5, 1.0),
            (8.0, 1.0),
            (13.3, 1.0),
            (6.5, 1.5),
            (13.3, 1.5),
            (27.0, 1.5),
        ] {
            let event_loop = EventLoop::current().unwrap_or_else(|| EventLoop::new().unwrap());
            let shell = ShellContext::headless(HeadlessOptions {
                displays: Some(format!(r#"{{"HEADLESS-1": {{"diagonal": {diagonal}}}}}"#)),
                input: Some(r#"{"pointer": true, "keyboard": true}"#.into()),
                ..HeadlessOptions::default()
            });
            let lock = Lock::new(&shell).unwrap();
            let profile = ScreenProfile::new(
                &shell,
                ScreenInfo::fixed("HEADLESS-1", 1280.0, 800.0, scale),
            );
            let window = HeadlessWindow::new(WindowSize::new(1280.0, 800.0));
            let field = PasswordField::new(&shell, profile, &lock, &window.content_item());
            field.item.width.set(field.implicit_width.get() as f32);
            window.frame(ms(1000));
            let parts = &field.parts;
            let case = format!("{diagonal} inches at scale {scale}");
            let (field_height, submit_height) =
                (parts.field.height.get(), parts.submit.height.get());
            assert_eq!(
                parts.submit.y.get(),
                qt_centred(field_height, submit_height),
                "{case}"
            );
            let row = &parts.caps_row;
            let (icon, text) = (&parts.caps_icon.item, &parts.caps_text);
            assert_eq!(
                row.x.get(),
                qt_centred(field.item.width.get(), row.width.get()),
                "{case}"
            );
            assert_eq!(
                icon.y.get(),
                qt_centred(row.height.get(), icon.height.get()),
                "{case}"
            );
            assert_eq!(
                text.y.get(),
                qt_centred(row.height.get(), text.implicit_height.get()),
                "{case}"
            );
            for exact in [
                (field_height - submit_height) / 2.0,
                (field.item.width.get() - row.width.get()) / 2.0,
                (row.height.get() - icon.height.get()) / 2.0,
                (row.height.get() - text.implicit_height.get()) / 2.0,
            ] {
                if exact.fract() != 0.0 {
                    between_pixels += 1;
                }
            }
            drop(event_loop);
        }
        assert!(between_pixels > 0, "some centre falls between pixels");
    }

    #[test]
    fn sizes_after_android() {
        let f = fixture();
        let dp = |value: f64| f.field.profile.dp(value);
        assert_eq!(f.field.implicit_width.get(), dp(276.0));
        assert_eq!(f.field.field_height.get(), dp(56.0));
        assert_eq!(
            f.field.implicit_height.get(),
            dp(56.0) + dp(20.0) + dp(12.0)
        );
        assert_eq!(f64::from(f.field.parts.field.radius.get()), dp(28.0));
        assert_eq!(
            f.field.parts.field.color.get(),
            f.shell.theme.surface_container_high.get()
        );
        assert_eq!(
            f64::from(f.field.parts.submit.width.get()),
            dp(56.0) - dp(16.0)
        );
        assert_eq!(
            f64::from(f.field.parts.caps_row.y.get()),
            dp(56.0) + dp(12.0)
        );
        assert_eq!(f.field.parts.caps_text.text.get(), "Caps Lock is on");
        assert_eq!(f.field.parts.caps_icon.name.get(), "keyboard_capslock");
    }

    #[test]
    fn dots_the_placeholder_and_the_submit_button() {
        let f = fixture();
        let auth = &f.lock.auth;
        assert!(f.field.parts.placeholder.visible.get());
        assert_eq!(f.field.parts.placeholder.text.get(), "Password");
        assert!(!f.field.parts.submit.visible.get());
        assert_eq!(f.field.parts.dots.text.get(), "");
        f.lock.lock();
        auth.type_text("zażółć");
        assert_eq!(f.field.parts.dots.text.get(), "••••••");
        assert!(!f.field.parts.placeholder.visible.get());
        assert!(f.field.parts.submit.visible.get());
        assert_eq!(f.field.parts.submit_icon.name.get(), "arrow_forward");
        assert!(f.field.parts.submit_tap.enabled.get());
        // While the password is checked: the spinner.
        assert!(auth.submit());
        assert_eq!(auth.state.get(), State::Verifying);
        assert_eq!(f.field.parts.submit_icon.name.get(), "progress_activity");
        assert!(f.field.parts.spinner.running().get());
        assert!(!f.field.parts.submit_tap.enabled.get());
        f.shell.services.pam.feed_completed(PamOutcome::Failed);
        assert!(!f.field.parts.spinner.running().get());
        assert_eq!(f.field.parts.submit_icon.item.rotation.get(), 0.0);
        assert_eq!(f.field.parts.dots.text.get(), "");
        // The error colours the outline.
        assert!(auth.message_is_error.get());
        assert_eq!(
            f.field.parts.field.border_color.get(),
            f.shell.theme.error.get()
        );
    }

    #[test]
    fn keys_type_submit_and_close() {
        let f = fixture();
        f.lock.lock();
        f.lock.show_bouncer("");
        f.field.focus_input();
        assert!(f.field.has_focus.get());
        let dp = |value: f64| f.field.profile.dp(value);
        assert_eq!(f64::from(f.field.parts.field.border_width.get()), dp(2.0));
        f.window.press_key(Keysym(0x72), 0, Some("r"), ms(2000));
        f.window.press_key(Keysym(0x41), 1, Some("A"), ms(2010));
        assert_eq!(f.lock.auth.input_length.get(), 2);
        // Shift with a capital: Caps Lock is off; a capital without Shift: on.
        assert!(!f.lock.caps_lock.get());
        f.window.press_key(Keysym(0x42), 0, Some("B"), ms(2020));
        assert!(f.lock.caps_lock.get());
        // Control held types nothing.
        f.window
            .press_key(Keysym(0x61), 1 << 2, Some("a"), ms(2030));
        assert_eq!(f.lock.auth.input_length.get(), 3);
        f.window.press_key(Keysym::BACKSPACE, 0, None, ms(2040));
        assert_eq!(f.lock.auth.input_length.get(), 2);
        f.window.press_key(Keysym::KP_ENTER, 0, None, ms(2050));
        assert_eq!(f.lock.auth.state.get(), State::Verifying);
        f.window.press_key(Keysym::ESCAPE, 0, None, ms(2060));
        assert!(!f.lock.bouncer_shown.get());
        assert_eq!(f.lock.auth.state.get(), State::Idle);
    }

    #[test]
    fn the_caps_lock_row_fades_in_150_ms() {
        let f = fixture();
        assert_eq!(f.field.parts.caps_row.opacity.get(), 0.0);
        f.lock.caps_lock.set(true);
        f.window.frame(ms(2000));
        f.window.frame(ms(2075));
        let half = f.field.parts.caps_row.opacity.get();
        assert!((half - 0.5).abs() < 0.05, "{half}");
        f.window.frame(ms(2150));
        assert_eq!(f.field.parts.caps_row.opacity.get(), 1.0);
    }

    #[test]
    fn the_shake_follows_the_amplitude_of_the_screen_now() {
        // `shake.amplitude: root.profile.dp(12)` is a binding: after the screen's density changed (here the same
        // 13.3-inch screen at twice the pixels), a wrong password shakes by the new 12 dp.
        let f = fixture();
        let before = f.field.profile.dp(SHAKE_AMPLITUDE_DP);
        f.field.profile.screen.width.set(2560.0);
        f.field.profile.screen.height.set(1600.0);
        let amplitude = f.field.profile.dp(SHAKE_AMPLITUDE_DP);
        assert!(
            (amplitude - before).abs() > 1.0,
            "the density changed: {before} -> {amplitude}"
        );
        f.lock.lock();
        f.lock.auth.type_text("wrong-made-up");
        f.lock.auth.submit();
        f.shell.services.pam.feed_completed(PamOutcome::Failed);
        f.window.frame(ms(3000));
        f.window.frame(ms(3050));
        assert!(
            (f.field.shake_offset.get() + amplitude).abs() < 0.01,
            "{} instead of {}",
            f.field.shake_offset.get(),
            -amplitude
        );
        f.window.frame(ms(3130));
        assert!((f.field.shake_offset.get() - amplitude).abs() < 0.01);
    }

    #[test]
    fn a_wrong_password_shakes_the_field() {
        let f = fixture();
        assert_eq!(
            SHAKE_STEPS,
            [(-1.0, 50), (1.0, 80), (-0.66, 80), (0.33, 80), (0.0, 60)]
        );
        let amplitude = f.field.profile.dp(SHAKE_AMPLITUDE_DP);
        f.lock.lock();
        f.lock.auth.type_text("wrong-made-up");
        f.lock.auth.submit();
        f.shell.services.pam.feed_completed(PamOutcome::Failed);
        assert!(f.field.parts.shake.running().get());
        assert!(
            f.field.has_focus.get(),
            "the rejected field takes the focus"
        );
        f.window.frame(ms(3000));
        f.window.frame(ms(3050));
        assert!(
            (f.field.shake_offset.get() + amplitude).abs() < 0.01,
            "{}",
            f.field.shake_offset.get()
        );
        f.window.frame(ms(3130));
        assert!((f.field.shake_offset.get() - amplitude).abs() < 0.01);
        f.window.frame(ms(3210));
        assert!((f.field.shake_offset.get() + 0.66 * amplitude).abs() < 0.01);
        f.window.frame(ms(3290));
        assert!((f.field.shake_offset.get() - 0.33 * amplitude).abs() < 0.01);
        f.window.frame(ms(3350));
        assert_eq!(f.field.shake_offset.get(), 0.0);
        assert!(!f.field.parts.shake.running().get());
        assert_eq!(
            f.field.parts.field.transform.get(),
            Transform::translate(0.0, 0.0)
        );
    }

    #[test]
    fn the_submit_button_submits() {
        let f = fixture();
        f.lock.lock();
        f.lock.auth.type_text("right-made-up");
        f.window.frame(ms(2000));
        let submit = &f.field.parts.submit;
        let at = Point::new(
            100.0 + submit.x.get() + submit.width.get() / 2.0,
            100.0 + submit.y.get() + submit.height.get() / 2.0,
        );
        f.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, ms(2100));
        f.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, ms(2150));
        assert_eq!(f.lock.auth.state.get(), State::Verifying);
        assert!(f.field.has_focus.get());
    }

    #[test]
    fn typed_text_of_keys() {
        let f = fixture();
        let event = |mods: u32, text: Option<&str>| {
            f.window.key_event(
                Keysym(0x61),
                mods,
                hypertk::input::KeyState::Pressed,
                text,
                ms(1),
            )
        };
        assert_eq!(typed_text(&event(0, Some("a"))), Some("a"));
        assert_eq!(typed_text(&event(1, Some("A"))), Some("A"));
        assert_eq!(typed_text(&event(1 << 2, Some("a"))), None);
        assert_eq!(typed_text(&event(1 << 3, Some("a"))), None);
        assert_eq!(typed_text(&event(1 << 6, Some("a"))), None);
        assert_eq!(typed_text(&event(0, Some("\u{7f}"))), None);
        assert_eq!(typed_text(&event(0, None)), None);
    }
}
