// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/SearchField.qml
// See LICENSES/Apache-2.0.txt.
//
// The search field: a pill with a search icon, the text and a button that clears it (Launcher3's all apps search,
// 48 dp high; taller for fingers). It keeps the keyboard focus the whole time all apps is open; the keys that are not
// typing are passed on through keyPressed. It tells the on-screen keyboard it has the focus (KeyboardState
// .focusShellField) without asking it to show, and asks for it on a tap into the field, as Launcher3 shows the input
// method only for a tap into its search box (AllAppsSearchBarController.onFocusChange shows none by itself).
//
// PORT: `Keys.onPressed` on the field runs before the field itself (Qt's default `Keys.priority`, BeforeItem); HyperTK
// runs the key handlers of one item in the order they were added, the field's own first, so the field is a focus scope
// whose focused child, an empty item, takes the keys first and passes on the ones the handler leaves (the field keeps
// its active focus: the scope is on the focus path). The field's positions are byte offsets: the keyboard's Backspace,
// Left and Right go by grapheme (`hypertk::text::editing`). The hint "Search apps" shows while the text is empty
// (HyperTK's field has no pre-edit text). The keyboard's Enter is a Return key event on the window's surface, or on the
// surface of the last key event the field saw while the window has none (a headless window).
// `Component.onDestruction` is `Drop`.
//
// Owner: p3-drawer-navigation.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::input::{KeyEvent, Keysym};
use hypertk::text::Elide;
use hypertk::text::editing::{next_grapheme, prev_grapheme};
use hypertk::text_input::InputMethodHints;
use hypertk::wayland_client::Proxy;
use hypertk::{
    HoverHandler, Item, Prop, Rectangle, Subscription, TapHandler, Text, TextInput, VAlign,
};

use crate::context::Shell;
use crate::core::keyboard_state::{KeyboardState, ShellFieldCallbacks};
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::home::played_key::played_key;
use crate::widgets::close_button::{CLOSE_BUTTON_DP, CLOSE_ICON, CLOSE_ICON_DP};
use crate::widgets::icon::{self, Icon, families};

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The key handler of `keyPressed(event)`: returns `event.accepted` (an unaccepted key goes on to the field).
pub type KeyHandler = Rc<dyn Fn(&KeyEvent) -> bool>;

/// The search field (`SearchField.qml`): a pill (`surfaceContainerHigh`, radius half its height) with the search icon
/// (`dp(24)` at `dp(16)`), the text (`dp(16)`, `dp(12)` after the icon) and a clear button (`CLOSE_BUTTON_DP`, its icon
/// `CLOSE_ICON_DP`), "Search apps" while empty. It keeps the keyboard focus while all apps is open; the keys that are not
/// typing go to the key handler. It announces itself to the on-screen keyboard (`KeyboardState::focus_shell_field`,
/// id `search:<screen>`, purpose "normal", auto show only for a tap into the field).
pub struct SearchField {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `text` (`input.text`).
    pub text: Prop<String>,
    /// `fieldId`: `search:<screen>`.
    pub field_id: String,
    /// `input`.
    pub input: TextInput,
    key_handler: RefCell<Option<KeyHandler>>,
    shell: Shell,
    /// The pill.
    _background: Rectangle,
    /// The focused child of the field, whose key handler runs first.
    keys: Item,
    /// The surface of the last key event seen (for the keyboard's Enter without a window surface).
    last_surface: RefCell<Option<Proxy>>,
    _search_icon: Rc<Icon>,
    _hint: Text,
    _clear: Item,
    _clear_icon: Rc<Icon>,
    _clear_hover: HoverHandler,
    _clear_tap: TapHandler,
    _field_tap: TapHandler,
    _subscriptions: RefCell<Vec<Subscription>>,
}

impl SearchField {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<SearchField> {
        let theme = shell.theme.clone();
        let field_id = format!("search:{}", profile.screen.name);
        let background = Rectangle::new();
        let item: Item = background.item.clone();
        item.set_debug_name("SearchField");
        {
            let (height, profile) = (item.height.clone(), profile.clone());
            background
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        background
            .color
            .bind(cloned!(theme => move || theme.surface_container_high.get()));

        let search_icon = Icon::new(shell);
        item.add_child(&search_icon.item);
        search_icon
            .item
            .x
            .bind(cloned!(profile => move || profile.dp(16.0) as f32));
        search_icon
            .item
            .anchors()
            .vertical_center(Some(item.vertical_center()));
        search_icon.name.set("search".to_owned());
        search_icon
            .size
            .bind(cloned!(profile => move || profile.dp(24.0)));
        search_icon
            .color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));

        // The clear button.
        let clear = Item::new();
        clear.set_debug_name("SearchField.clear");
        item.add_child(&clear);
        let input = TextInput::new();
        item.add_child(&input);
        {
            let anchors = clear.anchors();
            anchors.right(Some(item.right()));
            anchors.vertical_center(Some(item.vertical_center()));
        }
        // The circle's end is concentric with the pill's (a pill of the circle's height has no margin).
        clear.anchors().right_margin.bind(
            cloned!(profile, item => move || ((f64::from(item.height.get()) - profile.dp(CLOSE_BUTTON_DP)) / 2.0).max(0.0) as f32),
        );
        let text = input.text.clone();
        clear
            .visible
            .bind(cloned!(text => move || !text.get().is_empty()));
        {
            let (visible, profile) = (clear.visible.clone(), profile.clone());
            clear.width.bind(move || {
                if visible.get() {
                    profile.dp(CLOSE_BUTTON_DP) as f32
                } else {
                    0.0
                }
            });
            let width = clear.width.clone();
            clear.height.bind(move || width.get());
        }
        let clear_background = Rectangle::new();
        clear.add_child(&clear_background);
        clear_background.anchors().fill(Some(&clear));
        {
            let width = clear_background.width.clone();
            clear_background.radius.bind(move || width.get() / 2.0);
        }
        let clear_icon = Icon::new(shell);
        clear.add_child(&clear_icon.item);
        clear_icon.item.anchors().center_in(Some(&clear));
        clear_icon.name.set(CLOSE_ICON.to_owned());
        clear_icon
            .size
            .bind(cloned!(profile => move || profile.dp(CLOSE_ICON_DP)));
        clear_icon
            .color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        let clear_hover = HoverHandler::new(&clear);
        let clear_tap = TapHandler::new(&clear);
        {
            let (theme, pressed, hovered) = (
                theme.clone(),
                clear_tap.pressed.clone(),
                clear_hover.hovered.clone(),
            );
            clear_background.color.bind(move || {
                Theme::with_alpha(
                    theme.surface_text.get(),
                    if pressed.get() {
                        0.12
                    } else if hovered.get() {
                        0.08
                    } else {
                        0.0
                    },
                )
            });
        }

        // The text.
        {
            let anchors = input.anchors();
            anchors.left(Some(search_icon.item.right()));
            anchors.right(Some(clear.left()));
            anchors.vertical_center(Some(item.vertical_center()));
            anchors
                .left_margin
                .bind(cloned!(profile => move || profile.dp(12.0) as f32));
            anchors
                .right_margin
                .bind(cloned!(profile => move || profile.dp(8.0) as f32));
        }
        input
            .color
            .bind(cloned!(theme => move || theme.surface_text.get()));
        input
            .selection_color
            .bind(cloned!(theme => move || theme.primary.get()));
        input
            .selected_text_color
            .bind(cloned!(theme => move || theme.primary_text.get()));
        {
            let fonts = shell.fonts.clone();
            input
                .font_families
                .bind(move || families(&fonts.text.get()));
        }
        input
            .font_size
            .bind(cloned!(profile => move || icon::pixel_size(profile.dp(16.0))));
        input.clip.set(true);
        input.input_method_hints.set(InputMethodHints(
            InputMethodHints::NO_PREDICTIVE_TEXT.0 | InputMethodHints::NO_AUTO_UPPERCASE.0,
        ));
        // `focus: true` with the keys' child focused inside the field's scope.
        input.set_focus_scope(true);
        let keys = Item::new();
        keys.set_debug_name("SearchField.keys");
        input.add_child(&keys);
        keys.focus().set(true);
        input.focus().set(true);

        // The hint.
        let hint = icon::text(shell);
        input.add_child(&hint);
        hint.anchors().fill(Some(&input));
        hint.visible
            .bind(cloned!(text => move || text.get().is_empty()));
        hint.vertical_alignment.set(VAlign::Center);
        hint.elide.set(Elide::End);
        hint.text.set("Search apps".to_owned());
        hint.color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        {
            let size = input.font_size.clone();
            hint.font_size.bind(move || size.get());
            let families = input.font_families.clone();
            hint.font_families.bind(move || families.get());
        }

        // A tap into the field asks for the on-screen keyboard (the handler sees the tap before the field takes it).
        let field_tap = TapHandler::new(&input);

        let field = Rc::new(SearchField {
            item,
            profile,
            text,
            field_id,
            input,
            key_handler: RefCell::new(None),
            shell: shell.clone(),
            _background: background,
            keys,
            last_surface: RefCell::new(None),
            _search_icon: search_icon,
            _hint: hint,
            _clear: clear,
            _clear_icon: clear_icon,
            _clear_hover: clear_hover,
            _clear_tap: clear_tap,
            _field_tap: field_tap,
            _subscriptions: RefCell::new(Vec::new()),
        });
        field.connect();
        field
    }

    /// The handlers that need the finished field.
    fn connect(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        // Keys.onPressed: event => root.keyPressed(event)
        let weak = Rc::downgrade(self);
        subscriptions.push(self.keys.on_key(move |event| {
            let Some(field) = weak.upgrade() else {
                return false;
            };
            *field.last_surface.borrow_mut() = Some(event.surface.clone());
            if !hypertk::focus::is_press(event) {
                return false;
            }
            let handler = field.key_handler.borrow().clone();
            handler.is_some_and(|handler| handler(event))
        }));
        // onActiveFocusChanged: announce to the on-screen keyboard, or give up.
        let weak = Rc::downgrade(self);
        subscriptions.push(self.input.active_focus().on_change(move |&focused| {
            let Some(field) = weak.upgrade() else {
                return;
            };
            let keyboard = &field.shell.keyboard_state;
            if focused {
                keyboard.focus_shell_field(
                    &field.field_id,
                    "normal",
                    &field.profile.screen.name,
                    field.keyboard_callbacks(false),
                );
            } else {
                keyboard.blur_shell_field(&field.field_id);
            }
        }));
        let weak = Rc::downgrade(self);
        subscriptions.push(self._field_tap.tapped.connect(move |_| {
            if let Some(field) = weak.upgrade() {
                field.shell.keyboard_state.focus_shell_field(
                    &field.field_id,
                    "normal",
                    &field.profile.screen.name,
                    field.keyboard_callbacks(true),
                );
            }
        }));
        let weak = Rc::downgrade(self);
        subscriptions.push(self._clear_tap.tapped.connect(move |_| {
            if let Some(field) = weak.upgrade() {
                field.input.text.set(String::new());
                field.focus_input();
            }
        }));
        *self._subscriptions.borrow_mut() = subscriptions;
    }

    /// `onKeyPressed: event => ...`: the handler of the keys the field passes on (one; a new one replaces it).
    pub fn on_key_pressed(&self, handler: KeyHandler) {
        *self.key_handler.borrow_mut() = Some(handler);
    }

    /// `focusInput()`.
    pub fn focus_input(&self) {
        self.keys.focus().set(true);
        self.input.force_active_focus();
    }

    /// `keyboardCallbacks(autoShow)`: what the on-screen keyboard types through (insert at the cursor, Backspace
    /// removing the selection or the grapheme before the cursor, Enter as a Return key to the key handler, Left,
    /// Right, Home and End moving the cursor).
    pub fn keyboard_callbacks(self: &Rc<Self>, auto_show: bool) -> ShellFieldCallbacks {
        let input = self.input.clone();
        let insert = {
            let input = input.clone();
            Rc::new(move |text: &str| input.insert(input.cursor_position.get_untracked(), text))
                as Rc<dyn Fn(&str)>
        };
        let backspace = {
            let input = input.clone();
            Rc::new(move || {
                if !input.selected_text.get_untracked().is_empty() {
                    input.remove(
                        input.selection_start.get_untracked(),
                        input.selection_end.get_untracked(),
                    );
                } else {
                    let cursor = input.cursor_position.get_untracked();
                    if cursor > 0 {
                        let text = input.text.get_untracked();
                        input.remove(prev_grapheme(&text, cursor), cursor);
                    }
                }
            }) as Rc<dyn Fn()>
        };
        // Enter goes on as the key it is, as from a keyboard: all apps starts the first result.
        let enter = {
            let weak = Rc::downgrade(self);
            Rc::new(move || {
                let Some(field) = weak.upgrade() else {
                    return;
                };
                let surface = field
                    .item
                    .window()
                    .and_then(|window| window.surface())
                    .and_then(|surface| surface.proxy())
                    .or_else(|| field.last_surface.borrow().clone());
                let handler = field.key_handler.borrow().clone();
                if let (Some(surface), Some(handler)) = (surface, handler) {
                    let event = played_key(
                        surface,
                        Keysym::RETURN,
                        Duration::from_millis(now_ms() as u64),
                    );
                    handler(&event);
                }
            }) as Rc<dyn Fn()>
        };
        let key = {
            let input = input.clone();
            Rc::new(move |name: &str| {
                let text = input.text.get_untracked();
                let cursor = input.cursor_position.get_untracked();
                match name {
                    "Left" => input.cursor_position.set(prev_grapheme(&text, cursor)),
                    "Right" => input.cursor_position.set(next_grapheme(&text, cursor)),
                    "Home" => input.cursor_position.set(0),
                    "End" => input.cursor_position.set(text.len()),
                    _ => {}
                }
            }) as Rc<dyn Fn(&str)>
        };
        ShellFieldCallbacks {
            insert,
            backspace,
            enter,
            key,
            auto_show,
        }
    }

    /// The pill's colour (tests).
    #[cfg(test)]
    fn color(&self) -> hypertk::core::geom::Color {
        self._background.color.get()
    }

    /// The surface the keyboard's Enter is played on when the window has none (tests).
    #[cfg(test)]
    fn set_surface(&self, surface: Proxy) {
        *self.last_surface.borrow_mut() = Some(surface);
    }
}

impl Drop for SearchField {
    /// `Component.onDestruction: KeyboardState.blurShellField(root.fieldId)`.
    fn drop(&mut self) {
        blur(&self.shell.keyboard_state, &self.field_id);
    }
}

fn blur(keyboard: &KeyboardState, id: &str) {
    keyboard.blur_shell_field(id);
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        field: Rc<SearchField>,
        keys: Rc<RefCell<Vec<Keysym>>>,
        accept: Rc<Cell<bool>>,
    }

    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let field = SearchField::new(&shell, profile);
        window.content_item().add_child(&field.item);
        field.item.x.set(100.0);
        field.item.y.set(20.0);
        field.item.width.set(600.0);
        field.item.height.set(48.0);
        let keys: Rc<RefCell<Vec<Keysym>>> = Rc::default();
        let accept = Rc::new(Cell::new(false));
        {
            let (keys, accept) = (keys.clone(), accept.clone());
            field.on_key_pressed(Rc::new(move |event| {
                keys.borrow_mut().push(event.keysym);
                accept.get()
            }));
        }
        window.keyboard_focus(true);
        field.focus_input();
        window.frame(ms(1000));
        Fixture {
            shell,
            window,
            field,
            keys,
            accept,
        }
    }

    #[test]
    fn it_announces_search_screen_to_the_keyboard_and_shows_only_on_a_tap() {
        let f = fixture();
        assert_eq!(f.field.field_id, "search:HEADLESS-1");
        let field = f.shell.keyboard_state.shell_field.get().expect("announced");
        assert_eq!(field.id, "search:HEADLESS-1");
        assert_eq!(field.purpose, "normal");
        assert_eq!(field.screen, "HEADLESS-1");
        assert!(!field.callbacks.auto_show, "focus alone does not show it");
        // A tap into the field.
        let at = Point::new(300.0, 44.0);
        f.window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(1100));
        f.window
            .motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(1150));
        f.window.frame(ms(1151));
        let field = f.shell.keyboard_state.shell_field.get().expect("announced");
        assert!(field.callbacks.auto_show, "a tap shows it");
        assert_eq!(f.field.color(), f.shell.theme.surface_container_high.get());
    }

    #[test]
    fn keys_reach_the_handler_before_the_field() {
        let f = fixture();
        // Not accepted: the field types it.
        f.window
            .press_key(Keysym(u32::from(b'a')), 0, Some("a"), ms(1100));
        assert_eq!(*f.keys.borrow(), [Keysym(u32::from(b'a'))]);
        assert_eq!(f.field.text.get(), "a");
        // Accepted: the field does not see it (the cursor stays at the end).
        f.accept.set(true);
        f.window.press_key(Keysym::LEFT, 0, None, ms(1200));
        assert_eq!(f.field.input.cursor_position.get(), 1);
        f.accept.set(false);
        f.window.press_key(Keysym::LEFT, 0, None, ms(1300));
        assert_eq!(f.field.input.cursor_position.get(), 0);
    }

    #[test]
    fn the_keyboard_types_through_its_callbacks() {
        let f = fixture();
        f.field.set_surface(f.window.surface().clone());
        let callbacks = f.field.keyboard_callbacks(false);
        (callbacks.insert)("héllo");
        assert_eq!(f.field.text.get(), "héllo");
        // Backspace removes the grapheme before the cursor.
        (callbacks.backspace)();
        assert_eq!(f.field.text.get(), "héll");
        (callbacks.key)("Home");
        assert_eq!(f.field.input.cursor_position.get(), 0);
        (callbacks.key)("Right");
        (callbacks.key)("Right");
        assert_eq!(f.field.input.cursor_position.get(), "hé".len());
        (callbacks.key)("Left");
        assert_eq!(f.field.input.cursor_position.get(), 1);
        (callbacks.key)("End");
        assert_eq!(f.field.input.cursor_position.get(), "héll".len());
        // The selection goes first.
        f.field.input.select(0, 2);
        (callbacks.backspace)();
        assert_eq!(f.field.text.get(), "éll");
        // Enter reaches the key handler as Return.
        (callbacks.enter)();
        assert_eq!(*f.keys.borrow(), [Keysym::RETURN]);
    }

    #[test]
    fn the_clear_button_empties_the_field() {
        let f = fixture();
        assert!(!f.field._clear.visible.get());
        f.field.text.set("files".to_owned());
        f.window.frame(ms(1016));
        assert!(f.field._clear.visible.get());
        let width = f.field._clear.width.get();
        // A circle of the shell's close button size with its cross.
        assert_eq!(f64::from(width), f.field.profile.dp(CLOSE_BUTTON_DP));
        assert_eq!(
            f64::from(f.field._clear.height.get()),
            f.field.profile.dp(CLOSE_BUTTON_DP)
        );
        assert_eq!(
            f.field._clear_icon.size.get(),
            f.field.profile.dp(CLOSE_ICON_DP)
        );
        assert_eq!(f.field._clear_icon.name.get(), CLOSE_ICON);
        let at = f
            .field
            ._clear
            .map_to_item(Point::new(width / 2.0, width / 2.0), None);
        f.window.mouse(
            MotionAction::Down,
            hypertk::input::Button::Primary,
            at,
            ms(1100),
        );
        f.window.mouse(
            MotionAction::Up,
            hypertk::input::Button::Primary,
            at,
            ms(1150),
        );
        assert_eq!(f.field.text.get(), "");
    }
}
