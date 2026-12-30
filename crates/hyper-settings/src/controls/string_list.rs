// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsReorderList.qml (and SettingsReorderRow.qml, SettingsDeleteButton.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a list of strings (`as`): edit in place, add, remove, move up and down. Kept from the build of 26 December (its
// string_list.rs). The ordered kind (`ControlKind::Reorder`) draws SettingsReorderRow's drag handle in front of each
// entry instead of the up and down buttons: a drag along the list moves the entry by as many places as it passes rows,
// Ctrl+Up and Ctrl+Down on the focused handle move it by one (DDragHandle's `moveRequested`, SettingsReorderRow's
// `Keys.onPressed`); the dragged entry follows the pointer above the others (`z: dragging ? 100 : 0`).
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::dconf::Variant;
use hypertk::focus::is_press;
use hypertk::handlers::{DragAxisConfig, Handler, PointerEvent, Response};
use hypertk::input::{CursorShape, DeviceSet, Keysym, MotionAction};
use hypertk::{DragHandler, HoverHandler, Item, Memo, Prop, TextInput};

use super::parts::{ButtonKind, Parts};
use super::{Control, ControlContext, Placement};
use crate::data::BoundValue;
use crate::style;
use crate::theme::roles;

/// The strings of an `as` value.
fn strings_of(value: &Variant) -> Vec<String> {
    value
        .as_strv()
        .map(|items| items.into_iter().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The debug name of an entry's drag handle (the ordered kind).
pub(crate) const HANDLE: &str = "reorder-handle";

/// One entry on screen.
#[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
pub(crate) struct EntryRow {
    pub item: Item,
    pub input: TextInput,
    /// The move buttons (the plain kind).
    pub up: Option<Item>,
    pub down: Option<Item>,
    /// The drag handle (the ordered kind).
    pub handle: Option<Item>,
    pub delete: Item,
}

/// The handle's drag, which keeps the gesture from the page's flickable: the press on the handle is answered
/// `Exclusive` at once (a `DragHandler` alone answers so only past its threshold, where the flickable, an ancestor
/// asked first, takes the gesture), and the drag itself is a `DragHandler` on an item outside the tree that this
/// handler forwards every event to (as Android's drag handles do with `requestDisallowInterceptTouchEvent`).
struct Grip {
    drag: DragHandler,
    _host: Item,
}

impl Grip {
    fn new(handle: &Item) -> Rc<Grip> {
        let host = Item::new();
        let drag = DragHandler::new(&host);
        let grip = Rc::new(Grip { drag, _host: host });
        handle.handlers().add(grip.clone());
        grip
    }
}

impl Handler for Grip {
    fn devices(&self) -> DeviceSet {
        self.drag.devices()
    }

    fn is_enabled(&self) -> bool {
        self.drag.is_enabled()
    }

    fn handle(&self, event: &PointerEvent<'_>) -> Response {
        match (self.drag.handle(event), event.motion.action) {
            (Response::Take, MotionAction::Down) => Response::Exclusive,
            (response, _) => response,
        }
    }

    fn intercept(&self, event: &PointerEvent<'_>) -> bool {
        self.drag.intercept(event)
    }

    fn cancel(&self) {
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

/// `entries` with the entry at `index` moved by `delta` places (clamped to the ends); `None` when nothing moves.
pub(crate) fn moved(entries: &[String], index: usize, delta: isize) -> Option<Vec<String>> {
    if index >= entries.len() {
        return None;
    }
    let target = index
        .saturating_add_signed(delta)
        .min(entries.len().saturating_sub(1));
    if target == index {
        return None;
    }
    let mut entries = entries.to_vec();
    let entry = entries.remove(index);
    entries.insert(target, entry);
    Some(entries)
}

/// What the list's handlers share.
struct State {
    key: BoundValue,
    kit: Parts,
    enabled: Memo<bool>,
    /// The entries shown (with empty ones not yet written).
    entries: Prop<Vec<String>>,
    /// The rows, rebuilt when the entries change.
    rows: RefCell<Vec<EntryRow>>,
    /// The entries the rows show.
    shown: RefCell<Vec<String>>,
    list: Item,
    /// Focus the last row after the next rebuild (a new entry).
    focus_last: std::cell::Cell<bool>,
    /// The ordered kind: drag handles instead of move buttons.
    reorder: bool,
    /// Focus this row's handle after the next rebuild (a keyboard move).
    focus_handle: std::cell::Cell<Option<usize>>,
}

impl State {
    /// Writes the non-empty entries.
    fn write(&self, entries: &[String]) {
        let kept: Vec<&String> = entries.iter().filter(|entry| !entry.is_empty()).collect();
        let current = strings_of(&self.key.value().get_untracked());
        if kept
            .iter()
            .map(|s| s.as_str())
            .eq(current.iter().map(String::as_str))
        {
            return;
        }
        if let Err(error) = self.key.set(Variant::string_array(&kept)) {
            log::debug!("settings: {}: {error}", self.key.info().key.path());
        }
    }

    /// Replaces the entries and writes them.
    fn change(&self, entries: Vec<String>) {
        self.entries.set(entries.clone());
        self.write(&entries);
    }

    /// Moves the entry at `index` by `delta` places.
    fn move_by(&self, index: usize, delta: isize) {
        if let Some(entries) = moved(&self.entries.get_untracked(), index, delta) {
            self.change(entries);
        }
    }

    /// Builds the rows of the entries (unless they show them already).
    fn rebuild(self: &Rc<Self>, entries: &[String]) {
        if *self.shown.borrow() == entries && self.rows.borrow().len() == entries.len() {
            return;
        }
        for row in self.rows.borrow_mut().drain(..) {
            row.item.destroy();
        }
        let row_height = self.kit.px(style::FIELD_HEIGHT);
        let gap = self.kit.px(8.0);
        let count = entries.len();
        for (index, entry) in entries.iter().enumerate() {
            let item = Item::new();
            self.list.add_child(&item);
            // The ordered kind: how far the entry's handle has been dragged (0 while not dragged).
            let offset: Prop<f32> = Prop::new(0.0);
            {
                let (height, gap, offset) = (row_height.clone(), gap.clone(), offset.clone());
                item.y
                    .bind(move || index as f32 * (height.get() + gap.get()) + offset.get());
                let height = row_height.clone();
                item.height.bind(move || height.get());
                let width = self.list.width.clone();
                item.width.bind(move || width.get());
            }
            let weak = Rc::downgrade(self);
            // In the tab order: the handle, the field, the move buttons, the remove button.
            let handle = self
                .reorder
                .then(|| self.drag_handle(&item, index, count, &offset, &weak));
            let field = self.kit.field(false, None);
            item.add_child(&field.item);
            field.input.text.set(entry.clone());
            let (up, down, trailing) = if self.reorder {
                (None, None, 1.0f32)
            } else {
                let (up, down) = self.move_buttons(&item, index, count, &weak);
                (Some(up), Some(down), 3.0f32)
            };
            let (delete, _, delete_click) = self.kit.icon_button(
                "delete",
                "Remove",
                roles::ON_SURFACE_VARIANT,
                Some(self.enabled.clone()),
            );
            item.add_child(&delete);
            {
                let (width, own) = (item.width.clone(), delete.width.clone());
                delete.x.bind(move || width.get() - own.get());
                let (height, own) = (item.height.clone(), delete.height.clone());
                delete
                    .y
                    .bind(move || ((height.get() - own.get()) / 2.0).round());
            }
            {
                let lead = match &handle {
                    Some(handle) => {
                        let (x, width) = (handle.x.clone(), handle.width.clone());
                        Memo::new(move || x.get() + width.get())
                    }
                    None => Prop::new(0.0).read_only(),
                };
                {
                    let lead = lead.clone();
                    field.item.x.bind(move || lead.get());
                }
                let (width, buttons) = (
                    item.width.clone(),
                    self.kit.px(trailing * style::ICON_BUTTON + 8.0),
                );
                field
                    .item
                    .width
                    .bind(move || (width.get() - lead.get() - buttons.get()).max(0.0));
            }
            {
                let (weak, text) = (weak.clone(), field.input.text.clone());
                field
                    .input
                    .editing_finished
                    .connect(move |()| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        let mut entries = state.entries.get_untracked();
                        if let Some(slot) = entries.get_mut(index) {
                            *slot = text.get_untracked();
                        }
                        if let Some(slot) = state.shown.borrow_mut().get_mut(index) {
                            *slot = text.get_untracked();
                        }
                        state.change(entries);
                    })
                    .detach();
            }
            {
                let weak = weak.clone();
                delete_click
                    .clicked
                    .connect(move |()| {
                        let Some(state) = weak.upgrade() else {
                            return;
                        };
                        let mut entries = state.entries.get_untracked();
                        if index < entries.len() {
                            entries.remove(index);
                            state.change(entries);
                        }
                    })
                    .detach();
            }
            field
                .input
                .accessible()
                .name
                .set(format!("Entry {}", index + 1));
            self.rows.borrow_mut().push(EntryRow {
                item,
                input: field.input.clone(),
                up,
                down,
                handle,
                delete,
            });
        }
        *self.shown.borrow_mut() = entries.to_vec();
        if self.focus_last.replace(false)
            && let Some(last) = self.rows.borrow().last()
        {
            last.input.force_active_focus();
        }
        if let Some(index) = self.focus_handle.take()
            && let Some(handle) = self
                .rows
                .borrow()
                .get(index)
                .and_then(|row| row.handle.clone())
        {
            // The moved entry keeps the keyboard focus (with its ring: the keys moved it).
            handle.force_active_focus();
        }
    }

    /// The plain kind's move buttons at the row's end, before the remove button.
    fn move_buttons(
        &self,
        item: &Item,
        index: usize,
        count: usize,
        weak: &std::rc::Weak<State>,
    ) -> (Item, Item) {
        let up_enabled = {
            let enabled = self.enabled.clone();
            Memo::new(move || enabled.get() && index > 0)
        };
        let down_enabled = {
            let enabled = self.enabled.clone();
            Memo::new(move || enabled.get() && index + 1 < count)
        };
        let (up, _, up_click) = self.kit.icon_button(
            "arrow_upward",
            "Move up",
            roles::ON_SURFACE_VARIANT,
            Some(up_enabled),
        );
        let (down, _, down_click) = self.kit.icon_button(
            "arrow_downward",
            "Move down",
            roles::ON_SURFACE_VARIANT,
            Some(down_enabled),
        );
        for (offset, button) in [(3.0f32, &up), (2.0, &down)] {
            item.add_child(button);
            let (width, own) = (item.width.clone(), button.width.clone());
            button.x.bind(move || width.get() - offset * own.get());
            let (height, own) = (item.height.clone(), button.height.clone());
            button
                .y
                .bind(move || ((height.get() - own.get()) / 2.0).round());
        }
        for (click, delta) in [(up_click, -1isize), (down_click, 1)] {
            let weak = weak.clone();
            click
                .clicked
                .connect(move |()| {
                    if let Some(state) = weak.upgrade() {
                        state.move_by(index, delta);
                    }
                })
                .detach();
        }
        (up, down)
    }

    /// The ordered kind's drag handle in front of the entry (DMS's `DDragHandle` in SettingsReorderRow's `leading`):
    /// a drag along the list moves the entry by the rows it passes, Ctrl+Up and Ctrl+Down on the focused handle by
    /// one. Disabled with the control, and while the list has a single entry.
    fn drag_handle(
        &self,
        item: &Item,
        index: usize,
        count: usize,
        offset: &Prop<f32>,
        weak: &std::rc::Weak<State>,
    ) -> Item {
        let handle = Item::new();
        item.add_child(&handle);
        handle.set_debug_name(HANDLE);
        self.kit.bind_px(&handle.width, style::ICON_BUTTON);
        {
            let height = item.height.clone();
            handle.height.bind(move || height.get());
        }
        let enabled = {
            let enabled = self.enabled.clone();
            Memo::new(move || enabled.get() && count > 1)
        };
        {
            let enabled = enabled.clone();
            handle.enabled.bind(move || enabled.get());
        }
        let glyph = self.kit.style.icon("drag_indicator", style::ICON_SIZE);
        handle.add_child(&glyph);
        glyph.anchors().center_in(Some(&handle));
        self.kit
            .bind_color(&glyph.color, roles::ON_SURFACE_VARIANT, None);
        let hover = HoverHandler::new(&handle);
        hover.cursor_shape.set(Some(CursorShape::Grab));
        let grip = Grip::new(&handle);
        let drag = grip.drag.clone();
        drag.target.set(None);
        drag.x_axis.set(DragAxisConfig {
            enabled: false,
            ..DragAxisConfig::default()
        });
        {
            // The entry follows the pointer above the others while dragged.
            let (offset, translation, active) = (
                offset.clone(),
                drag.translation.clone(),
                drag.active.clone(),
            );
            offset.bind(move || {
                if active.get() {
                    translation.get().y
                } else {
                    0.0
                }
            });
            let active = drag.active.clone();
            item.z.bind(move || if active.get() { 100.0 } else { 0.0 });
        }
        {
            // On the drop: the rows passed, from the distance and the pitch of the rows.
            let (weak, translation, pitch) = (weak.clone(), drag.translation.clone(), {
                let (height, gap) = (self.kit.px(style::FIELD_HEIGHT), self.kit.px(8.0));
                Memo::new(move || height.get() + gap.get())
            });
            drag.active
                .on_change(move |active| {
                    if *active {
                        return;
                    }
                    let places =
                        (translation.get_untracked().y / pitch.get_untracked().max(1.0)).round();
                    if places != 0.0
                        && let Some(state) = weak.upgrade()
                    {
                        state.move_by(index, places as isize);
                    }
                })
                .detach();
        }
        handle.active_focus_on_tab().set(true);
        {
            let (weak, enabled) = (weak.clone(), enabled.clone());
            handle
                .on_key(move |event| {
                    let delta = match event.keysym {
                        Keysym::UP => -1,
                        Keysym::DOWN => 1,
                        _ => return false,
                    };
                    if !event.modifiers.ctrl() {
                        return false;
                    }
                    if is_press(event)
                        && enabled.get_untracked()
                        && let Some(state) = weak.upgrade()
                        && moved(&state.entries.get_untracked(), index, delta).is_some()
                    {
                        state
                            .focus_handle
                            .set(Some(index.saturating_add_signed(delta)));
                        state.move_by(index, delta);
                    }
                    true
                })
                .detach();
        }
        let accessible = handle.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set(format!(
            "Move entry {}: drag, or press Ctrl+Up or Ctrl+Down",
            index + 1
        ));
        handle
    }
}

/// A list of strings (`as`): edit in place, add, remove, move up and down (the plain kind with buttons, the ordered
/// kind with drag handles).
pub struct StringListControl {
    root: Item,
    text: Memo<String>,
    add: Item,
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    state: Rc<State>,
}

impl StringListControl {
    /// Builds the plain kind (`ControlKind::StringList`) on the context's key: move buttons on every entry.
    pub fn new(context: &ControlContext) -> Rc<StringListControl> {
        StringListControl::build(context, false)
    }

    /// Builds the ordered kind (`ControlKind::Reorder`, DMS's `SettingsReorderList`): a drag handle on every entry.
    pub fn reorder(context: &ControlContext) -> Rc<StringListControl> {
        StringListControl::build(context, true)
    }

    fn build(context: &ControlContext, reorder: bool) -> Rc<StringListControl> {
        let kit = context.parts();
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let list = Item::new();
        root.add_child(&list);
        {
            let width = root.width.clone();
            list.width.bind(move || width.get());
        }
        let entries = Prop::new(strings_of(&context.value.value().get_untracked()));
        let state = Rc::new(State {
            key: context.value.clone(),
            kit: kit.clone(),
            enabled: context.enabled.clone(),
            entries: entries.clone(),
            rows: RefCell::new(Vec::new()),
            shown: RefCell::new(Vec::new()),
            list: list.clone(),
            focus_last: std::cell::Cell::new(false),
            reorder,
            focus_handle: std::cell::Cell::new(None),
        });
        // The entries follow the value (empty entries not yet written stay).
        {
            let (value, entries) = (context.value.value(), entries.clone());
            root.scope().effect(move || {
                let stored = strings_of(&value.get());
                let local = entries.get_untracked();
                let written: Vec<&String> = local.iter().filter(|e| !e.is_empty()).collect();
                if !written
                    .iter()
                    .map(|s| s.as_str())
                    .eq(stored.iter().map(String::as_str))
                {
                    entries.set(stored);
                }
            });
        }
        {
            let (entries, weak) = (entries.clone(), Rc::downgrade(&state));
            root.scope().effect(move || {
                let entries = entries.get();
                if let Some(state) = weak.upgrade() {
                    hypertk::untracked(|| state.rebuild(&entries));
                }
            });
        }
        let add = kit.button("Add", ButtonKind::Outlined, Some(context.enabled.clone()));
        root.add_child(&add.item);
        {
            let weak = Rc::downgrade(&state);
            add.interaction
                .clicked
                .connect(move |()| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    let mut entries = state.entries.get_untracked();
                    entries.push(String::new());
                    state.focus_last.set(true);
                    state.entries.set(entries);
                })
                .detach();
        }
        let row_height = kit.px(style::FIELD_HEIGHT);
        let gap = kit.px(8.0);
        {
            let (entries, height, gap) = (entries.clone(), row_height.clone(), gap.clone());
            list.height.bind(move || {
                let count = entries.get().len() as f32;
                if count == 0.0 {
                    0.0
                } else {
                    count * height.get() + (count - 1.0) * gap.get()
                }
            });
        }
        {
            let (y, height, gap, entries) = (
                list.y.clone(),
                list.height.clone(),
                gap.clone(),
                entries.clone(),
            );
            add.item.y.bind(move || {
                y.get()
                    + height.get()
                    + if entries.get().is_empty() {
                        0.0
                    } else {
                        gap.get()
                    }
            });
        }
        {
            let (y, height) = (add.item.y.clone(), add.item.height.clone());
            root.implicit_height.bind(move || y.get() + height.get());
        }
        kit.bind_px(&root.implicit_width, 320.0);
        let text = {
            let value = context.value.value();
            Memo::new(move || {
                let count = strings_of(&value.get()).len();
                if count == 1 {
                    "1 item".to_owned()
                } else {
                    format!("{count} items")
                }
            })
        };
        let accessible = list.accessible();
        accessible.role.set(Role::List);
        accessible.name.set(context.label.clone());
        Rc::new(StringListControl {
            root,
            text,
            add: add.item.clone(),
            state,
        })
    }

    /// The rows' fields and buttons of the plain kind (tests): (input, up, down, delete) per entry.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> Vec<(TextInput, Item, Item, Item)> {
        self.state
            .rows
            .borrow()
            .iter()
            .map(|row| {
                (
                    row.input.clone(),
                    row.up.clone().expect("the plain kind's move buttons"),
                    row.down.clone().expect("the plain kind's move buttons"),
                    row.delete.clone(),
                )
            })
            .collect()
    }
}

impl Control for StringListControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        vec![("add", self.add.clone())]
    }
}
