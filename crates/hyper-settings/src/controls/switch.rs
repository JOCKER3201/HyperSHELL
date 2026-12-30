// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsToggleRow.qml (and DCommon/Widgets/DToggle.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the toggle of a `b` value (inverted for rows such as "Reduce animation"); a tap on it or on its row toggles
// it. Kept from the build of 26 December (its switch.rs).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::dconf::Variant;
use hypertk::{Item, Memo};

use super::parts::{checked_states, clickable};
use super::{Control, ControlContext, Placement};
use crate::data::BoundValue;

/// A Material 3 switch for a `b` key; a tap on it or on its row toggles it.
pub struct SwitchControl {
    root: Item,
    inverted: bool,
    value: BoundValue,
    enabled: Memo<bool>,
    text: Memo<String>,
}

impl SwitchControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext, inverted: bool) -> Rc<SwitchControl> {
        let kit = context.parts();
        let checked = {
            let value = context.value.value();
            Memo::new(move || (value.get().as_bool() == Some(true)) != inverted)
        };
        let root = kit.switch(checked.clone(), context.enabled.clone());
        let interaction = clickable(&root, Some(context.enabled.clone()));
        let control = Rc::new(SwitchControl {
            root: root.clone(),
            inverted,
            value: context.value.clone(),
            enabled: context.enabled.clone(),
            text: {
                let checked = checked.clone();
                Memo::new(move || if checked.get() { "On" } else { "Off" }.to_owned())
            },
        });
        {
            let weak = Rc::downgrade(&control);
            interaction
                .clicked
                .connect(move |()| {
                    if let Some(control) = weak.upgrade() {
                        control.toggle();
                    }
                })
                .detach();
        }
        let accessible = root.accessible();
        accessible.role.set(Role::Switch);
        accessible.name.set(context.label.clone());
        {
            let checked = checked.clone();
            accessible
                .states
                .bind(move || checked_states(checked.get()));
        }
        {
            let text = control.text.clone();
            accessible.value.bind(move || Some(text.get()));
        }
        control
    }

    /// Writes the negation of the value.
    fn toggle(&self) {
        if !self.enabled.get_untracked() {
            return;
        }
        let on = self.value.value().get_untracked().as_bool() == Some(true);
        let _ = self.inverted;
        if let Err(error) = self.value.set(Variant::Boolean(!on)) {
            log::debug!("settings: {}: {error}", self.value.info().key.path());
        }
    }
}

impl Control for SwitchControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn activate(&self) {
        self.toggle();
    }
}
