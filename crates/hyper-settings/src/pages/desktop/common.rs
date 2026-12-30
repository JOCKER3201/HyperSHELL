// hyper-shell, no QML counterpart: what several Desktop pages share (docs/SETTINGS.md section 5.2): the reset actions, a
// plain control for the pages' own rows and the enabled state of a row. The HDR rows of the video wallpaper and of the
// screen saver are on the Displays page (`pages::devices::displays::hdr`).
//
// Owner: settings-desktop.

use std::rc::Rc;

use hypertk::{Item, Memo};

use crate::controls::{Control, Placement};
use crate::data::{BoundValue, KeyRef, KeyValue};
use crate::page::{PageContext, RowSpec, holds};

/// An action row that puts the key at `path` back to its default, after the confirmation `confirm` when given. The
/// row's id is the key's path, so that the IPC and the search find it by the key.
pub(super) fn reset_row(
    path: &'static str,
    title: &'static str,
    label: &'static str,
    run: crate::page::ActionFn,
    confirm: Option<&'static str>,
) -> RowSpec {
    let row = RowSpec::action(path, title, label, run).also_places(&[path]);
    match confirm {
        Some(text) => row.confirm(text),
        None => row,
    }
}

/// Puts the key at `path` back to its default; a refusal is shown in the snackbar.
pub(super) fn reset_key(context: &Rc<PageContext>, path: &'static str) {
    let Some(value) = context.store.value(&KeyRef::new(path)) else {
        return;
    };
    if let Err(error) = value.reset() {
        context
            .overlay
            .snackbar(&format!("Could not reset the setting: {error}"));
    }
}

/// Whether a row's control takes input: its key is writable and the row's condition holds (followed).
pub(super) fn enabled_of(context: &Rc<PageContext>, row: &RowSpec, key: &KeyValue) -> Memo<bool> {
    let store = context.store.clone();
    let condition = row.enabled_when.clone();
    let writable = BoundValue::key(key.clone()).writable();
    Memo::new(move || {
        writable.get()
            && condition
                .as_ref()
                .is_none_or(|condition| holds(condition, &store))
    })
}

/// The key a custom row edits (its first key), when it is in the model.
pub(super) fn key_of(context: &Rc<PageContext>, row: &RowSpec) -> Option<KeyValue> {
    row.keys.first().and_then(|key| context.store.value(key))
}

/// The control of a custom row made of ready items: its root, where the row puts it, and the text it reports.
pub(super) struct PlainControl {
    pub root: Item,
    pub placement: Placement,
    pub text: Memo<String>,
    pub parts: Vec<(&'static str, Item)>,
}

impl PlainControl {
    /// As a control for the row.
    pub(super) fn new(
        root: Item,
        placement: Placement,
        text: Memo<String>,
        parts: Vec<(&'static str, Item)>,
    ) -> Rc<PlainControl> {
        Rc::new(PlainControl {
            root,
            placement,
            text,
            parts,
        })
    }
}

impl Control for PlainControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        self.placement
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.clone()
    }
}

/// A control with nothing in it: what a custom row builds when its key is not in the model (the row is not built then,
/// section 4.5; this only keeps a builder total).
pub(super) fn inert() -> Rc<dyn Control> {
    PlainControl::new(
        Item::new(),
        Placement::Below,
        Memo::new(String::new),
        Vec::new(),
    )
}

thread_local! {
    static PART_NAMES: std::cell::RefCell<std::collections::HashMap<(String, usize), &'static str>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The name of the `index`th part of a kind (`handle` and 2: `handle2`) as a control's parts report it. A name is made
/// once per kind and index, so that a row with any number of parts can be addressed by the layout report.
pub(super) fn part_name(prefix: &str, index: usize) -> &'static str {
    PART_NAMES.with(|names| {
        *names
            .borrow_mut()
            .entry((prefix.to_owned(), index))
            .or_insert_with(|| Box::leak(format!("{prefix}{index}").into_boxed_str()))
    })
}
