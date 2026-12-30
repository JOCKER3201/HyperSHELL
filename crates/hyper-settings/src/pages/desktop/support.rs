// hyper-shell, no QML counterpart: what the Desktop pages' unit tests share: rows built as a page builds them,
// mounting controls in a headless window, taps, and reading and writing keys of the in-memory store.
//
// Owner: settings-desktop.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::{Point, Size};
use hypertk::dconf::Variant;
use hypertk::input::{Button, Keysym, MotionAction};
use hypertk::testing::HeadlessWindow;
use hypertk::{Item, Memo};

use crate::controls::{self, Control, ControlContext};
use crate::data::{BoundValue, KeyRef};
use crate::page::{Binding, PageContext, PageSpec, RowKind, RowSpec, holds};

thread_local! {
    static CLOCK: Cell<u64> = const { Cell::new(1000) };
}

/// The next frame time (every call is 50 ms later than the one before).
pub(super) fn now() -> Duration {
    CLOCK.with(|clock| {
        clock.set(clock.get() + 50);
        Duration::from_millis(clock.get())
    })
}

/// The key at `path` (it must be in the model).
pub(super) fn key(path: &str) -> KeyRef {
    KeyRef::owned(path.to_owned())
}

/// A key's value now.
pub(super) fn get(context: &PageContext, path: &str) -> Variant {
    context
        .store
        .value(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"))
        .get()
}

/// Writes a key as the user's value.
pub(super) fn set(context: &PageContext, path: &str, value: Variant) {
    context
        .store
        .value(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"))
        .set(value)
        .unwrap_or_else(|error| panic!("{path}: {error}"));
}

/// A key's value as GVariant text, as `gsettings get` prints it.
pub(super) fn printed(context: &PageContext, path: &str) -> String {
    let value = context
        .store
        .value(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"));
    value.info().print(&value.get())
}

/// Whether a key has a user value.
pub(super) fn is_set(context: &PageContext, path: &str) -> bool {
    context
        .store
        .value(&key(path))
        .unwrap_or_else(|| panic!("{path} is in the model"))
        .is_set()
        .get()
}

/// A page by id among the Desktop pages, and the pages of other categories that took rows over from Desktop.
pub(super) fn page(id: &str) -> PageSpec {
    super::pages()
        .into_iter()
        .chain(crate::registry::designed_pages())
        .find(|page| page.id == id)
        .unwrap_or_else(|| panic!("{id} is a designed page"))
}

/// A row of a page.
pub(super) fn row(page_id: &str, row_id: &str) -> RowSpec {
    page(page_id)
        .row(row_id)
        .cloned()
        .unwrap_or_else(|| panic!("{page_id} has a row {row_id}"))
}

/// Whether a row's enabled condition holds now.
pub(super) fn enabled(context: &PageContext, row: &RowSpec) -> bool {
    row.enabled_when
        .as_ref()
        .is_none_or(|condition| holds(condition, &context.store))
}

/// Builds the control of a row as a page builds it: a custom row by its builder, a value row of a key with the
/// control `controls::resolve` gives, enabled while the key is writable, the row's condition holds and the row is not
/// read-only.
pub(super) fn build_row(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    match &row.kind {
        RowKind::Custom(build) => build(context, row),
        RowKind::Value => {
            let value = match &row.binding {
                Binding::Key(key) => BoundValue::key(
                    context
                        .store
                        .value(key)
                        .unwrap_or_else(|| panic!("{} is in the model", key.path())),
                ),
                // A page's own value over a key (Keep awake): made as the page view makes it.
                Binding::Source(make) => {
                    make(context).unwrap_or_else(|| panic!("{}: its source builds", row.id))
                }
                _ => panic!("{}: a value row of a key or a source", row.id),
            };
            let kind = controls::resolve(row, value.info());
            let enabled = {
                let (store, condition, writable, read_only) = (
                    context.store.clone(),
                    row.enabled_when.clone(),
                    value.writable(),
                    row.read_only.is_some(),
                );
                Memo::new(move || {
                    !read_only
                        && writable.get()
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
        other => panic!("{}: {other:?} has no control", row.id),
    }
}

/// The control of the row `row_id` of a page.
pub(super) fn row_control(
    context: &Rc<PageContext>,
    page_id: &str,
    row_id: &str,
) -> Rc<dyn Control> {
    build_row(context, &row(page_id, row_id))
}

/// Puts a control's item under the window's content, `width` wide when given, below the controls mounted before it,
/// and runs a frame.
pub(super) fn mount(window: &HeadlessWindow, control: &Rc<dyn Control>, width: Option<f32>) {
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
pub(super) fn part(control: &Rc<dyn Control>, name: &str) -> Item {
    control
        .parts()
        .into_iter()
        .find(|(part, _)| *part == name)
        .unwrap_or_else(|| panic!("the control has a part {name}"))
        .1
}

/// A tap at `at` (window coordinates) and a frame.
pub(super) fn tap_at(window: &HeadlessWindow, at: Point) {
    window.mouse(MotionAction::Down, Button::Primary, at, now());
    window.mouse(MotionAction::Up, Button::Primary, at, now());
    window.frame(now());
}

/// A tap on the middle of an item.
pub(super) fn tap(window: &HeadlessWindow, item: &Item) {
    hypertk::settle();
    let centre = item.map_to_item(
        Point::new(item.width.get() / 2.0, item.height.get() / 2.0),
        None,
    );
    tap_at(window, centre);
}

/// A tap on the item's right end, one pixel inside.
pub(super) fn tap_right_end(window: &HeadlessWindow, item: &Item) {
    hypertk::settle();
    let at = item.map_to_item(
        Point::new(item.width.get() - 1.0, item.height.get() / 2.0),
        None,
    );
    tap_at(window, at);
}

/// The labels of the open menu's entries or dialog's buttons.
pub(super) fn entries(context: &PageContext) -> Vec<String> {
    context
        .overlay
        .entries()
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

/// Types text into the focused item, one key per character, and runs a frame.
pub(super) fn type_text(window: &HeadlessWindow, text: &str) {
    for c in text.chars() {
        window.press_key(Keysym(c as u32), 0, Some(&c.to_string()), now());
    }
    window.frame(now());
}

/// Presses a key (no modifiers) and runs a frame.
pub(super) fn press(window: &HeadlessWindow, keysym: Keysym) {
    window.press_key(keysym, 0, None, now());
    window.frame(now());
}

/// A page context as `testing::context` makes it, on services that talk to a fake HyperWM, with the event loop the
/// services run their tasks on (`testing::dispatch_until` runs it).
pub(super) fn context_with_hyperwm(
    fake: &crate::testing::FakeHyperwm,
) -> (HeadlessWindow, Rc<PageContext>, hypertk::core::EventLoop) {
    let event_loop = hypertk::core::EventLoop::new().expect("an event loop");
    let dir = crate::testing::tmp_dir("settings-desktop-fake");
    let mut config = crate::services::ServiceConfig::headless(&dir);
    config.hyperwm = Some(fake.paths.clone());
    let services = crate::services::Services::new(config, Some(event_loop.clone()));
    let context = crate::testing::context_on(crate::testing::gnome_store(), services);
    let window = HeadlessWindow::new(Size::new(700.0, 600.0));
    let overlay = context.overlay.item().clone();
    window.content_item().add_child(&overlay);
    overlay.anchors().fill(Some(&window.content_item()));
    (window, context, event_loop)
}

/// Selects all the text of the focused field (Control+A).
pub(super) fn select_all(window: &HeadlessWindow) {
    window.press_key(Keysym('a' as u32), 1 << 2, None, now());
    window.frame(now());
}
