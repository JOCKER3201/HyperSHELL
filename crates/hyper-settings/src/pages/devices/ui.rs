// hyper-shell, no QML counterpart: the few helpers the device pages need where the core's kit has none: the kit's text
// field with a leading search icon that reports every keystroke (the layout picker, the shortcut filter), and a
// vertical stack that follows its children. Everything else is the kit's (docs/SETTINGS.md section 6.4).
//
// Owner: settings-devices.

use std::rc::Rc;

use hypertk::text::Family;
use hypertk::{Column, Item, Memo, PointHandler, Prop, Rectangle, TextInput};

use crate::controls::parts::Parts;
use crate::page::PageContext;
use crate::style;
use crate::theme::{Theme, roles};

/// A family name as `Text::font_families` takes it (generic names as the generic families).
pub fn families_of(name: &str) -> Vec<Family> {
    match name.to_ascii_lowercase().as_str() {
        "sans-serif" | "sans" => vec![Family::SansSerif],
        "serif" => vec![Family::Serif],
        "monospace" | "mono" => vec![Family::Monospace],
        "system-ui" => vec![Family::SystemUi],
        _ => vec![Family::Name(name.to_owned())],
    }
}

/// A search field: its item, and the text as typed (every keystroke).
pub struct SearchField {
    /// The field's frame (42 dp high, as wide as its parent makes it).
    pub item: Item,
    /// The input inside.
    pub input: TextInput,
}

impl SearchField {
    /// The text as typed.
    pub fn text(&self) -> Prop<String> {
        self.input.text.clone()
    }
}

/// An outlined single-line field with a leading search icon: the kit's text field (DMS `DTextField`: `surfaceContainerHighest`
/// fill, `primary` outline while focused, Tab reaches it) with the icon in front of its text.
pub fn search_field(
    context: &Rc<PageContext>,
    placeholder: &str,
    accessible_name: &str,
) -> SearchField {
    let parts = Parts::new(context.theme.clone(), context.style.clone());
    let field = parts.field(false, None);
    let (frame, input) = (field.frame.clone(), field.input.clone());
    // The icon: Material Symbols "search" in the shell's icon family.
    let icon = parts.style.icon("search", style::ICON_SIZE);
    parts.bind_color(&icon.color, roles::ON_SURFACE_VARIANT, None);
    frame.add_child(&icon);
    let gap = parts.px(style::SPACING_M);
    {
        let gap = gap.clone();
        icon.x.bind(move || gap.get());
        icon.anchors()
            .vertical_center(Some(frame.vertical_center()));
    }
    // The text starts after the icon and ends one gap before the frame's edge.
    {
        let (gap, icon_width) = (gap.clone(), icon.width.clone());
        input.x.bind(move || gap.get() * 2.0 + icon_width.get());
    }
    {
        let (gap, icon_width, width) = (gap, icon.width.clone(), frame.width.clone());
        input
            .width
            .bind(move || (width.get() - gap.get() * 3.0 - icon_width.get()).max(0.0));
    }
    {
        let width = parts.px(240.0);
        frame.implicit_width.bind(move || width.get());
    }
    input.placeholder_text.set(placeholder.to_owned());
    input.accessible().name.set(accessible_name.to_owned());
    refocus_on_activation(&frame.item, &input);
    SearchField {
        item: field.item.clone(),
        input,
    }
}

/// Gives the field the keyboard focus again when its window gets the compositor's keyboard focus after a press on it.
///
/// The toolkit gives a focused item the keyboard only while its window has the compositor's keyboard focus, and the
/// settings window parks the focus in its content when the pointer is released in it while nothing has the active
/// focus. A field pressed before the window's keyboard focus arrives (a seat that gets its keyboard late, a window
/// mapped under the pointer) therefore lost the focus the press had given it; one request when the window's keyboard
/// focus arrives puts it back.
fn refocus_on_activation(frame: &Item, input: &TextInput) {
    let waiting = Prop::new(false);
    let watch = PointHandler::new(frame);
    let input = input.clone();
    watch
        .pressed
        .connect(move |_| {
            let Some(window) = input.window() else { return };
            if window.active() || waiting.get_untracked() {
                return;
            }
            waiting.set(true);
            let (again, waiting) = (input.clone(), waiting.clone());
            input.scope().effect(move || {
                if window.active() && waiting.get_untracked() {
                    waiting.set(false);
                    hypertk::untracked(|| again.force_active_focus());
                }
            });
        })
        .detach();
}

/// How strongly a note's box is tinted (DMS's `warningHover` is the warning colour at 8 %).
const NOTE_TINT_ALPHA: f32 = 0.08;

/// A note (DMS `SettingsNoteRow`): a rounded tinted box with a small icon and small text in the tint, as wide as its
/// parent makes it and as high as its text.
pub fn note_row(context: &Rc<PageContext>, icon: &str, text: Memo<String>) -> Item {
    let parts = Parts::new(context.theme.clone(), context.style.clone());
    let frame = Rectangle::new();
    {
        let primary = context.theme.color(roles::PRIMARY);
        frame
            .color
            .bind(move || Theme::with_alpha(primary.get(), NOTE_TINT_ALPHA));
        parts.bind_shape(&frame, style::RADIUS_M);
    }
    let gap = parts.px(style::SPACING_S);
    let glyph = parts.style.icon(icon, style::ICON_SIZE_SMALL);
    parts.bind_color(&glyph.color, roles::PRIMARY, None);
    frame.add_child(&glyph);
    {
        let (across, down) = (gap.clone(), gap.clone());
        glyph.x.bind(move || across.get());
        glyph.y.bind(move || down.get());
    }
    let label = parts.text(style::BODY_SMALL, roles::PRIMARY, "");
    label.text.bind(move || text.get());
    label.wrap_mode.set(hypertk::text::Wrap::Word);
    frame.add_child(&label);
    {
        let (across, icon_width, down) = (gap.clone(), glyph.width.clone(), gap.clone());
        label.x.bind(move || across.get() * 2.0 + icon_width.get());
        label.y.bind(move || down.get());
    }
    {
        let (gap, icon_width, width) = (gap.clone(), glyph.width.clone(), frame.width.clone());
        label
            .width
            .bind(move || (width.get() - gap.get() * 3.0 - icon_width.get()).max(0.0));
    }
    {
        let (gap, height, icon_height) = (gap, label.height.clone(), glyph.height.clone());
        frame
            .implicit_height
            .bind(move || height.get().max(icon_height.get()) + gap.get() * 2.0);
    }
    frame.accessible().name.set("Note".to_owned());
    frame.item.clone()
}

/// A vertical stack with `spacing` dp between its children; its implicit height follows them.
pub fn stack(context: &Rc<PageContext>, spacing: f32) -> Column {
    let column = Column::new();
    let gap = context.style.px(spacing);
    column.spacing.bind(move || gap.get());
    column
}

/// Makes every child of `parent` as wide as `parent` (bound), for stacks whose children fill the width.
pub fn fill_width(parent: &Item, child: &Item) {
    let width = parent.width.clone();
    child.width.bind(move || width.get());
}

/// A memo that is always `value` (a followed value that never changes).
pub fn constant<T: Clone + PartialEq + 'static>(value: T) -> Memo<T> {
    Prop::new(value).read_only()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Point;
    use hypertk::input::{DeviceClass, MotionAction};

    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A field at (20, 20), 300 by 42 dp, in a window that has the keyboard (`keyboard`) or not.
    fn field_in_window(
        keyboard: bool,
    ) -> (
        hypertk::testing::HeadlessWindow,
        SearchField,
        Rc<PageContext>,
    ) {
        let (window, context) = crate::testing::context(400.0, 200.0);
        let field = search_field(&context, "Filter", "Filter");
        window.content_item().add_child(&field.item);
        field.item.x.set(20.0);
        field.item.y.set(20.0);
        field.item.width.set(300.0);
        field.item.height.set(42.0);
        window.keyboard_focus(keyboard);
        window.frame(ms(16));
        (window, field, context)
    }

    fn press_and_release(window: &hypertk::testing::HeadlessWindow, at: Point, time: u64) {
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(time));
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(time + 40));
        window.frame(ms(time + 60));
    }

    #[test]
    fn a_press_on_the_field_focuses_it_and_the_text_is_typed_into_it() {
        let (window, field, _context) = field_in_window(true);
        assert!(!field.input.active_focus().get_untracked());
        press_and_release(&window, Point::new(200.0, 41.0), 100);
        assert!(field.input.active_focus().get_untracked());
        for letter in ["c", "l"] {
            window.press_key(
                hypertk::input::Keysym::from_char(letter.chars().next().unwrap()),
                0,
                Some(letter),
                ms(300),
            );
        }
        assert_eq!(field.text().get_untracked(), "cl");
    }

    #[test]
    fn a_field_pressed_before_its_window_has_the_keyboard_has_the_focus_when_it_arrives() {
        // The window has no keyboard focus yet; the press gives the field the focus, and the window's own pointer
        // handling parks the focus in its content on the release (the settings window does exactly that).
        let (window, field, _context) = field_in_window(false);
        let parked = Item::new();
        window.content_item().add_child(&parked);
        press_and_release(&window, Point::new(200.0, 41.0), 100);
        parked.force_active_focus();
        assert!(
            !field.input.active_focus().get_untracked(),
            "no keyboard yet"
        );
        window.keyboard_focus(true);
        window.frame(ms(200));
        assert!(
            field.input.active_focus().get_untracked(),
            "the field has the focus once the window has the keyboard"
        );
        // Only one press asked for it: the focus moves on when something else takes it afterwards.
        parked.force_active_focus();
        window.frame(ms(300));
        assert!(!field.input.active_focus().get_untracked());
    }
}
