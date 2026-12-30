// hyper-shell, no QML counterpart: the flags of a flags key as a list of checkboxes (docs/SETTINGS.md section 6.4; kept from the build of 26 December).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::dconf::Variant;
use hypertk::{Item, Memo, VAlign};

use super::parts::{checked_states, clickable};
use super::{ChoiceOption, Control, ControlContext, Placement};
use crate::style;
use crate::theme::roles;

/// The flags of a flags key as a list of checkboxes.
pub struct ChecklistControl {
    root: Item,
    text: Memo<String>,
}

impl ChecklistControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext, options: Vec<ChoiceOption>) -> Rc<ChecklistControl> {
        let kit = context.parts();
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let flags = {
            let value = context.value.value();
            Memo::new(move || {
                value
                    .get()
                    .as_strv()
                    .map(|flags| flags.into_iter().map(str::to_owned).collect::<Vec<_>>())
                    .unwrap_or_default()
            })
        };
        let row_height = kit.px(40.0);
        let mut rows = Vec::new();
        for (index, option) in options.iter().enumerate() {
            let Some(nick) = option.value.as_str().map(str::to_owned) else {
                continue;
            };
            let row = Item::new();
            root.add_child(&row);
            {
                let height = row_height.clone();
                row.y.bind(move || index as f32 * height.get());
                let height = row_height.clone();
                row.height.bind(move || height.get());
                let width = root.width.clone();
                row.width.bind(move || width.get());
            }
            let checked = {
                let (flags, nick) = (flags.clone(), nick.clone());
                Memo::new(move || flags.get().contains(&nick))
            };
            let checkbox = kit.checkbox(checked.clone(), context.enabled.clone());
            row.add_child(&checkbox);
            let label = kit.text(style::BODY_LARGE, roles::ON_SURFACE, &option.label);
            row.add_child(&label);
            label.vertical_alignment.set(VAlign::Center);
            {
                let width = checkbox.width.clone();
                label.x.bind(move || width.get());
            }
            {
                let height = row.height.clone();
                label.height.bind(move || height.get());
            }
            let interaction = clickable(&row, Some(context.enabled.clone()));
            kit.state_layer(&row, roles::ON_SURFACE, &interaction);
            {
                let (value, options, nick) = (context.value.clone(), options.clone(), nick.clone());
                interaction
                    .clicked
                    .connect(move |()| {
                        let current: Vec<String> = value
                            .value()
                            .get_untracked()
                            .as_strv()
                            .map(|flags| flags.into_iter().map(str::to_owned).collect())
                            .unwrap_or_default();
                        let on = !current.contains(&nick);
                        // The flags in the options' (definition) order.
                        let next: Vec<String> = options
                            .iter()
                            .filter_map(|option| option.value.as_str())
                            .filter(|flag| {
                                if *flag == nick {
                                    on
                                } else {
                                    current.iter().any(|c| c == flag)
                                }
                            })
                            .map(str::to_owned)
                            .collect();
                        if let Err(error) = value.set(Variant::string_array(&next)) {
                            log::debug!("settings: {}: {error}", value.info().key.path());
                        }
                    })
                    .detach();
            }
            let accessible = row.accessible();
            accessible.role.set(Role::CheckBox);
            accessible.name.set(option.label.clone());
            {
                let checked = checked.clone();
                accessible
                    .states
                    .bind(move || checked_states(checked.get()));
            }
            rows.push(row);
        }
        {
            let (count, height) = (rows.len(), row_height.clone());
            root.implicit_height
                .bind(move || count as f32 * height.get());
        }
        kit.bind_px(&root.implicit_width, 240.0);
        let text = {
            let (flags, options) = (flags.clone(), options.clone());
            Memo::new(move || {
                let flags = flags.get();
                let labels: Vec<String> = options
                    .iter()
                    .filter(|option| {
                        option
                            .value
                            .as_str()
                            .is_some_and(|nick| flags.iter().any(|flag| flag == nick))
                    })
                    .map(|option| option.label.clone())
                    .collect();
                if labels.is_empty() {
                    "None".to_owned()
                } else {
                    labels.join(", ")
                }
            })
        };
        let accessible = root.accessible();
        accessible.role.set(Role::List);
        accessible.name.set(context.label.clone());
        Rc::new(ChecklistControl { root, text })
    }
}

impl Control for ChecklistControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }
}
