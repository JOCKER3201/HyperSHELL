// hyper-shell, no QML counterpart: what the shell pages' tests share: rows built as a row view builds them, mounting
// controls in a headless window, taps, and reading and writing keys of the in-memory store.
//
// Owner: settings-pages-shell.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::Point;
use hypertk::dconf::Variant;
use hypertk::input::{Button, MotionAction};
use hypertk::testing::HeadlessWindow;
use hypertk::{Item, Memo};

use crate::controls::{self, Control, ControlContext};
use crate::page::{ControlSpec, PageContext, PageSpec, RowSpec, holds};
use crate::schema::KeyRef;

thread_local! {
    static CLOCK: Cell<u64> = const { Cell::new(1000) };
}

/// The next frame time (every call is 50 ms later than the one before).
pub(in crate::pages::shell) fn now() -> Duration {
    CLOCK.with(|clock| {
        clock.set(clock.get() + 50);
        Duration::from_millis(clock.get())
    })
}

/// The key at `path` (it must be in the model).
pub(in crate::pages::shell) fn key(path: &str) -> KeyRef {
    KeyRef::owned(path.to_owned())
}

/// A key's value now.
pub(in crate::pages::shell) fn get(context: &PageContext, path: &str) -> Variant {
    context
        .store
        .value(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"))
        .get()
}

/// Writes a key as the user's value.
pub(in crate::pages::shell) fn set(context: &PageContext, path: &str, value: Variant) {
    context
        .store
        .value(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"))
        .set(value)
        .unwrap_or_else(|error| panic!("{path}: {error}"));
}

/// A key's value as GVariant text, as `gsettings get` prints it.
pub(in crate::pages::shell) fn printed(context: &PageContext, path: &str) -> String {
    let value = context
        .store
        .value(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"));
    value.info().print(&value.get())
}

/// Builds the control of a row as a row view does: a custom row by its builder, any other with the control
/// `controls::resolve` gives, enabled while the key is writable and the row's condition holds.
pub(in crate::pages::shell) fn build_row(
    context: &Rc<PageContext>,
    row: &RowSpec,
) -> Rc<dyn Control> {
    if let ControlSpec::Custom(build) = &row.control {
        return build(context, row);
    }
    let key = row.key.as_ref().expect("an automatic row has a key");
    let value = context
        .store
        .value(key)
        .unwrap_or_else(|| panic!("{} is in the model", key.path()));
    let kind = controls::resolve(row, value.info());
    let enabled = {
        let (store, condition, writable) = (
            context.store.clone(),
            row.enabled_when.clone(),
            value.writable(),
        );
        Memo::new(move || {
            writable
                && condition
                    .as_ref()
                    .is_none_or(|condition| holds(condition, &store))
        })
    };
    controls::build(
        &kind,
        &ControlContext {
            value,
            label: row.title.to_owned(),
            enabled,
            page: context.clone(),
        },
    )
}

/// The control of the row `id` of a page.
pub(in crate::pages::shell) fn row_control(
    context: &Rc<PageContext>,
    page: &PageSpec,
    id: &str,
) -> Rc<dyn Control> {
    let row = page
        .row(id)
        .unwrap_or_else(|| panic!("{} has a row {id}", page.id));
    build_row(context, row)
}

/// Puts a control's item under the window's content, `width` wide when given, below the controls mounted before it
/// (the overlay is the content's first child and is skipped), and runs a frame.
pub(in crate::pages::shell) fn mount(
    window: &HeadlessWindow,
    control: &Rc<dyn Control>,
    width: Option<f32>,
) {
    let item = control.item().clone();
    hypertk::settle();
    let top = window
        .content_item()
        .children()
        .iter()
        .filter(|child| child.z.get() < 1000.0)
        .map(|child| child.y.get() + child.height.get() + 8.0)
        .fold(0.0, f32::max);
    window.content_item().add_child(&item);
    item.y.set(top);
    if let Some(width) = width {
        item.width.set(width);
    }
    window.frame(now());
}

/// A named part of a control (`parts()`).
pub(in crate::pages::shell) fn part(control: &Rc<dyn Control>, name: &str) -> Item {
    control
        .parts()
        .into_iter()
        .find(|(part, _)| *part == name)
        .unwrap_or_else(|| panic!("the control has a part {name}"))
        .1
}

/// A tap at `at` (window coordinates) and a frame.
pub(in crate::pages::shell) fn tap_at(window: &HeadlessWindow, at: Point) {
    window.mouse(MotionAction::Down, Button::Primary, at, now());
    window.mouse(MotionAction::Up, Button::Primary, at, now());
    window.frame(now());
}

/// A tap on the middle of an item.
pub(in crate::pages::shell) fn tap(window: &HeadlessWindow, item: &Item) {
    hypertk::settle();
    let centre = item.map_to_item(
        Point::new(item.width.get() / 2.0, item.height.get() / 2.0),
        None,
    );
    tap_at(window, centre);
}

/// A tap on the item's right end, one pixel inside.
pub(in crate::pages::shell) fn tap_right_end(window: &HeadlessWindow, item: &Item) {
    hypertk::settle();
    let at = item.map_to_item(
        Point::new(item.width.get() - 1.0, item.height.get() / 2.0),
        None,
    );
    tap_at(window, at);
}
