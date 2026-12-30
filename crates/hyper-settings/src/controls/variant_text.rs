// hyper-shell, no QML counterpart: any value as GVariant text, parsed with the key's type; an error shows under the field and nothing is written (docs/SETTINGS.md section 6.4; kept from the build of 26 December).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::States;
use hypertk::{Item, Memo, Prop, TextInput};

use super::{Control, ControlContext, Placement};
use crate::style;
use crate::theme::roles;

/// Any value as GVariant text, parsed with the key's type; an error shows under the field and nothing is written.
pub struct VariantTextControl {
    root: Item,
    input: TextInput,
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    error: Prop<Option<String>>,
    text: Memo<String>,
}

impl VariantTextControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext) -> Rc<VariantTextControl> {
        let kit = context.parts();
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let error: Prop<Option<String>> = Prop::new(None);
        let failed = {
            let error = error.clone();
            Memo::new(move || error.get().is_some())
        };
        let field = kit.field(true, Some(failed.clone()));
        root.add_child(&field.item);
        {
            let width = root.width.clone();
            field.item.width.bind(move || width.get());
        }
        let input = field.input.clone();
        let message = kit.wrapped(style::BODY_SMALL, roles::ERROR, "");
        root.add_child(&message);
        {
            let error = error.clone();
            message.text.bind(move || error.get().unwrap_or_default());
        }
        {
            let failed = failed.clone();
            message.visible.bind(move || failed.get());
        }
        {
            let (y, height, four) = (field.item.y.clone(), field.item.height.clone(), kit.px(4.0));
            message.y.bind(move || y.get() + height.get() + four.get());
        }
        {
            let (width, sixteen) = (root.width.clone(), kit.px(16.0));
            message
                .width
                .bind(move || (width.get() - 2.0 * sixteen.get()).max(0.0));
            let sixteen = kit.px(16.0);
            message.x.bind(move || sixteen.get());
        }
        {
            let (field_height, failed, message_height, four) = (
                field.item.height.clone(),
                failed.clone(),
                message.height.clone(),
                kit.px(4.0),
            );
            root.implicit_height.bind(move || {
                field_height.get()
                    + if failed.get() {
                        four.get() + message_height.get()
                    } else {
                        0.0
                    }
            });
        }
        kit.bind_px(&root.implicit_width, 240.0);
        let text = {
            let value = context.value.value();
            let info = context.value.info().clone();
            Memo::new(move || info.print(&value.get()))
        };
        {
            let (shown, typed, focus, error) = (
                text.clone(),
                input.text.clone(),
                input.active_focus(),
                error.clone(),
            );
            root.scope().effect(move || {
                let current = shown.get();
                if !focus.get() && error.get_untracked().is_none() {
                    typed.set(current);
                }
            });
        }
        {
            let (key, typed, error, shown) = (
                context.value.clone(),
                input.text.clone(),
                error.clone(),
                text.clone(),
            );
            let commit = move || {
                let entered = typed.get_untracked();
                match key.info().parse_text(&entered) {
                    Ok(value) => {
                        error.set(None);
                        if entered != shown.get_untracked()
                            && let Err(failure) = key.set(value)
                        {
                            error.set(Some(failure.to_string()));
                        }
                    }
                    Err(sentence) => error.set(Some(sentence)),
                }
            };
            // Ctrl+Return emits `accepted` then `editing_finished`; focus loss after an edit `editing_finished`.
            input.editing_finished.connect(move |()| commit()).detach();
        }
        let accessible = input.accessible();
        accessible.name.set(context.label.clone());
        {
            let failed = failed.clone();
            accessible.states.bind(move || {
                if failed.get() {
                    States::INVALID
                } else {
                    States::NONE
                }
            });
        }
        Rc::new(VariantTextControl {
            root,
            input,
            error,
            text,
        })
    }

    /// The input (tests).
    #[cfg(test)]
    pub(crate) fn input(&self) -> &TextInput {
        &self.input
    }

    /// The error shown under the field.
    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<String> {
        self.error.get_untracked()
    }
}

impl Control for VariantTextControl {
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
        vec![("field", self.input.item.clone())]
    }
}
