// hyper-shell, no QML counterpart: the compositor pages' own controls: a text field for options whose default is
// upstream's "empty" marker, and choices over integer values (docs/SETTINGS.md section 4.2).
//
// Owner: settings-pages-compositor.

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo, TextInput};

use crate::controls::kit::Kit;
use crate::controls::{ChoiceOption, ChoiceStyle, Control, ControlKind, Placement};
use crate::page::{PageContext, RowSpec, holds};
use crate::store::KeyValue;

/// What upstream stores for "no value" in string options (`STRVAL_EMPTY`).
const EMPTY: &str = "[[EMPTY]]";
/// What upstream stores for "choose automatically" in the touch screen's output.
const AUTO: &str = "[[Auto]]";

/// A choice over integer values (`x` keys), shown as a menu: `(value, label)`.
pub fn int_choice(options: &[(i64, &str)]) -> ControlKind {
    ControlKind::Choice {
        options: options
            .iter()
            .map(|(value, label)| ChoiceOption {
                value: Variant::Int64(*value),
                label: (*label).to_owned(),
            })
            .collect(),
        style: ChoiceStyle::Menu,
    }
}

/// A text row for a string option whose default is a marker: the field shows nothing for the marker (the placeholder
/// says what that means) and clearing it puts the option back to its default.
pub fn text_row(
    path: &'static str,
    title: &'static str,
    build: crate::page::CustomBuild,
) -> RowSpec {
    RowSpec::custom(path, title, &[path], build)
}

/// [`text_row`]'s builder: an empty field means the compositor's own default.
pub fn text_default(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    MarkerText::build(context, row, "Default")
}

/// [`text_row`]'s builder: an empty field means the option is not used.
pub fn text_none(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    MarkerText::build(context, row, "None")
}

/// [`text_row`]'s builder: an empty field means the compositor chooses.
pub fn text_auto(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    MarkerText::build(context, row, "Auto")
}

/// The text a string value shows: the markers show as nothing.
fn shown(value: &Variant) -> String {
    match value.as_str() {
        Some(EMPTY) | Some(AUTO) | None => String::new(),
        Some(text) => text.to_owned(),
    }
}

/// An outlined text field over a string key (see [`text_row`]).
struct MarkerText {
    root: Item,
    text: Memo<String>,
}

impl MarkerText {
    fn build(context: &Rc<PageContext>, row: &RowSpec, placeholder: &str) -> Rc<dyn Control> {
        let path = row.key.clone().expect("a marker text row has its key");
        let key = context
            .store
            .value(&path)
            .expect("a row is built only for a key of the model");
        let kit = Kit::new(context.theme.clone(), context.style.clone());
        let field = kit.field(false, None);
        let root = field.item.clone();
        // The row is drawn disabled when its condition fails or the key is locked; the field takes no input then.
        let enabled = {
            let store = context.store.clone();
            let condition = row.enabled_when.clone();
            let writable = key.writable();
            Memo::new(move || {
                writable
                    && condition
                        .as_ref()
                        .is_none_or(|condition| holds(condition, &store))
            })
        };
        {
            let enabled = enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let input: TextInput = field.input.clone();
        input.placeholder_text.set(placeholder.to_owned());
        // The field follows the value while it is not being edited.
        {
            let (value, text, focus) = (key.value(), input.text.clone(), input.active_focus());
            root.scope().effect(move || {
                let current = shown(&value.get());
                if !focus.get() {
                    text.set(current);
                }
            });
        }
        {
            let (key, text) = (key.clone(), input.text.clone());
            input
                .editing_finished
                .connect(move |()| commit(&key, &text.get_untracked()))
                .detach();
        }
        input.accessible().name.set(row.title.to_owned());
        let text = {
            let value = key.value();
            let placeholder = placeholder.to_owned();
            Memo::new(move || {
                let text = shown(&value.get());
                if text.is_empty() {
                    placeholder.clone()
                } else {
                    text
                }
            })
        };
        Rc::new(MarkerText { root, text })
    }
}

/// Writes what was typed: nothing when it equals what is shown, the default when it is empty, else the text.
fn commit(key: &KeyValue, typed: &str) {
    if typed == shown(&key.value().get_untracked()) {
        return;
    }
    let result = if typed.is_empty() {
        key.reset()
    } else {
        key.set(Variant::String(typed.to_owned()))
    };
    if let Err(error) = result {
        log::debug!("settings: {}: {error}", key.info().key.path());
    }
}

impl Control for MarkerText {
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
        vec![("field", self.root.clone())]
    }
}
