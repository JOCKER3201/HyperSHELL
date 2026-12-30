// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsTextFieldRow.qml (and DCommon/Widgets/DTextField.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a text field for a string value, written on Return or focus loss. Kept from the build of 26 December (its text_field.rs).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::{Item, Memo};

use super::{Control, ControlContext, Placement};

/// The text of a string value (`s`, `o`, `g`).
fn text_of(value: &Variant) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// A text as a value of a string type.
pub(crate) fn string_of_type(value_type: &str, text: String) -> Variant {
    match value_type {
        "o" => Variant::ObjectPath(text),
        "g" => Variant::Signature(text),
        _ => Variant::String(text),
    }
}

/// An outlined text field for a string key, written on Return or focus loss.
pub struct TextControl {
    root: Item,
    text: Memo<String>,
}

impl TextControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext, placeholder: &str) -> Rc<TextControl> {
        let kit = context.parts();
        let field = kit.field(false, None);
        let root = field.item.clone();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let input = field.input.clone();
        input.placeholder_text.set(placeholder.to_owned());
        // The field follows the value while it is not being edited.
        {
            let (value, text, focus) = (
                context.value.value(),
                input.text.clone(),
                input.active_focus(),
            );
            root.scope().effect(move || {
                let current = text_of(&value.get());
                if !focus.get() {
                    text.set(current);
                }
            });
        }
        {
            let (key, text) = (context.value.clone(), input.text.clone());
            input
                .editing_finished
                .connect(move |()| {
                    let typed = text.get_untracked();
                    if typed != text_of(&key.value().get_untracked()) {
                        let value = string_of_type(key.info().value_type.as_str(), typed);
                        if let Err(error) = key.set(value) {
                            log::debug!("settings: {}: {error}", key.info().key.path());
                        }
                    }
                })
                .detach();
        }
        let accessible = input.accessible();
        accessible.name.set(context.label.clone());
        let text = {
            let value = context.value.value();
            Memo::new(move || text_of(&value.get()))
        };
        Rc::new(TextControl { root, text })
    }
}

impl Control for TextControl {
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
