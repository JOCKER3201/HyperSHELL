// hyper-shell, no QML counterpart: a list of strings (`as`): edit in place, add, remove, move up and down (docs/SETTINGS.md section 9.4).
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::dconf::Variant;
use hypertk::{Item, Memo, Prop, TextInput};

use super::kit::{ButtonKind, Kit};
use super::{Control, ControlContext, Placement};
use crate::store::KeyValue;
use crate::style;
use crate::theme::roles;

/// The strings of an `as` value.
fn strings_of(value: &Variant) -> Vec<String> {
    value
        .as_strv()
        .map(|items| items.into_iter().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// One entry on screen.
#[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
pub(crate) struct EntryRow {
    pub item: Item,
    pub input: TextInput,
    pub up: Item,
    pub down: Item,
    pub delete: Item,
}

/// What the list's handlers share.
struct State {
    key: KeyValue,
    kit: Kit,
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
            {
                let (height, gap) = (row_height.clone(), gap.clone());
                item.y
                    .bind(move || index as f32 * (height.get() + gap.get()));
                let height = row_height.clone();
                item.height.bind(move || height.get());
                let width = self.list.width.clone();
                item.width.bind(move || width.get());
            }
            let field = self.kit.field(false, None);
            item.add_child(&field.item);
            field.input.text.set(entry.clone());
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
            let (delete, _, delete_click) = self.kit.icon_button(
                "delete",
                "Remove",
                roles::ON_SURFACE_VARIANT,
                Some(self.enabled.clone()),
            );
            for (offset, button) in [(3.0f32, &up), (2.0, &down), (1.0, &delete)] {
                item.add_child(button);
                let (width, own) = (item.width.clone(), button.width.clone());
                button.x.bind(move || width.get() - offset * own.get());
                let (height, own) = (item.height.clone(), button.height.clone());
                button
                    .y
                    .bind(move || ((height.get() - own.get()) / 2.0).round());
            }
            {
                let (width, button) = (
                    item.width.clone(),
                    self.kit.px(3.0 * style::ICON_BUTTON + 8.0),
                );
                field
                    .item
                    .width
                    .bind(move || (width.get() - button.get()).max(0.0));
            }
            let weak = Rc::downgrade(self);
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
            let moved = move |weak: std::rc::Weak<State>, to: fn(usize) -> Option<usize>| {
                move |_: &()| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    let mut entries = state.entries.get_untracked();
                    if let Some(target) = to(index)
                        && target < entries.len()
                    {
                        entries.swap(index, target);
                        state.change(entries);
                    }
                }
            };
            up_click
                .clicked
                .connect(moved(weak.clone(), |index| index.checked_sub(1)))
                .detach();
            down_click
                .clicked
                .connect(moved(weak.clone(), |index| Some(index + 1)))
                .detach();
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
                delete,
            });
        }
        *self.shown.borrow_mut() = entries.to_vec();
        if self.focus_last.replace(false)
            && let Some(last) = self.rows.borrow().last()
        {
            last.input.force_active_focus();
        }
    }
}

/// A list of strings (`as`): edit in place, add, remove, move up and down.
pub struct StringListControl {
    root: Item,
    text: Memo<String>,
    add: Item,
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    state: Rc<State>,
}

impl StringListControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext) -> Rc<StringListControl> {
        let kit = context.kit();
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

    /// The rows' fields and buttons (tests): (input, up, down, delete) per entry.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> Vec<(TextInput, Item, Item, Item)> {
        self.state
            .rows
            .borrow()
            .iter()
            .map(|row| {
                (
                    row.input.clone(),
                    row.up.clone(),
                    row.down.clone(),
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
