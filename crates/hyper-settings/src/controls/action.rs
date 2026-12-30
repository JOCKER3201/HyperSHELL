// Ported from DankMaterialShell (MIT):
//   quickshell/DCommon/Widgets/DButton.qml (and DConfirmDialogContent.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a tonal button that resets the value, after a confirmation when one is given. Kept from the build of 26 December (its action.rs).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::{Item, Memo};

use super::parts::ButtonKind;
use super::{Control, ControlContext, Placement};
use crate::data::BoundValue;
use crate::frame::overlay::{DialogButton, DialogSpec, Overlay};

/// A tonal button that resets the key, after a confirmation dialog when one is given.
pub struct ActionControl {
    root: Item,
    value: BoundValue,
    label: String,
    confirm: Option<String>,
    enabled: Memo<bool>,
    overlay: Rc<Overlay>,
}

impl ActionControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext, label: &str, confirm: Option<&str>) -> Rc<ActionControl> {
        let kit = context.parts();
        let button = kit.button(label, ButtonKind::Tonal, Some(context.enabled.clone()));
        let control = Rc::new(ActionControl {
            root: button.item.clone(),
            value: context.value.clone(),
            label: label.to_owned(),
            confirm: confirm.map(str::to_owned),
            enabled: context.enabled.clone(),
            overlay: context.page.overlay.clone(),
        });
        {
            let weak = Rc::downgrade(&control);
            button
                .interaction
                .clicked
                .connect(move |()| {
                    if let Some(control) = weak.upgrade() {
                        control.run();
                    }
                })
                .detach();
        }
        control
    }

    /// Resets the key now, or asks first.
    fn run(&self) {
        if !self.enabled.get_untracked() {
            return;
        }
        let reset = {
            let value = self.value.clone();
            Rc::new(move || {
                if let Err(error) = value.reset() {
                    log::debug!("settings: {}: {error}", value.info().key.path());
                }
            })
        };
        match &self.confirm {
            None => reset(),
            Some(text) => self.overlay.show_dialog(DialogSpec {
                title: format!("{}?", self.label),
                text: text.clone(),
                content: None,
                buttons: vec![
                    DialogButton {
                        label: "Cancel".to_owned(),
                        style: crate::controls::ButtonStyle::Text,
                        on_click: Rc::new(|| {}),
                    },
                    DialogButton {
                        label: self.label.clone(),
                        style: crate::controls::ButtonStyle::Text,
                        on_click: reset,
                    },
                ],
            }),
        }
    }
}

impl Control for ActionControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        let label = self.label.clone();
        Memo::new(move || label.clone())
    }

    fn activate(&self) {
        self.run();
    }
}
