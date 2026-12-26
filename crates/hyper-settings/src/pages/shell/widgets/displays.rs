// hyper-shell, no QML counterpart: the `displays` row of the page "Display": one spin box per output for its
// diagonal in inches, inside the key's dictionary `a{sa{sv}}` (docs/SETTINGS.md section 4.6; the shell reads the
// value as `Settings.displays[output].diagonal`, crates/hyper-shell/src/core/settings.rs).
//
// Owner: settings-pages-shell.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::gvariant::{FromVariant, ToVariant};
use hypertk::{Item, Memo};

use super::number_field::{NumberBox, number_box};
use super::output_list::{OutputList, output_list};
use super::{Inert, outputs};
use crate::controls::kit::Kit;
use crate::controls::{Control, NumberParams, Placement, Unit, format_number};
use crate::page::{PageContext, RowSpec};
use crate::store::KeyValue;

/// The property the shell reads.
pub(in crate::pages::shell) const DIAGONAL: &str = "diagonal";
/// The largest diagonal the field takes (inches).
pub(in crate::pages::shell) const MAX_DIAGONAL: f64 = 100.0;

/// The properties of each output in a `displays` value (an `a{sa{sv}}`; anything else is no output).
pub(in crate::pages::shell) fn dict_of(
    value: &Variant,
) -> BTreeMap<String, BTreeMap<String, Variant>> {
    BTreeMap::from_variant(value).unwrap_or_default()
}

/// The diagonal of an output in inches, 0 when it has none.
pub(in crate::pages::shell) fn diagonal_of(
    dict: &BTreeMap<String, BTreeMap<String, Variant>>,
    output: &str,
) -> f64 {
    dict.get(output)
        .and_then(|properties| properties.get(DIAGONAL))
        .and_then(Variant::as_f64)
        .unwrap_or(0.0)
}

/// The dictionary with `output`'s diagonal set to `inches`; 0 (or less) removes the diagonal, and an output left
/// without properties leaves the dictionary.
pub(in crate::pages::shell) fn with_diagonal(
    mut dict: BTreeMap<String, BTreeMap<String, Variant>>,
    output: &str,
    inches: f64,
) -> BTreeMap<String, BTreeMap<String, Variant>> {
    if inches > 0.0 {
        dict.entry(output.to_owned())
            .or_default()
            .insert(DIAGONAL.to_owned(), Variant::Double(inches));
    } else if let Some(properties) = dict.get_mut(output) {
        properties.remove(DIAGONAL);
        if properties.is_empty() {
            dict.remove(output);
        }
    }
    dict
}

/// A row's widgets, for the tests.
#[derive(Clone)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "only the tests reach into a row's widgets")
)]
pub(in crate::pages::shell) struct Parts {
    pub decrement: Item,
    pub increment: Item,
    pub input: hypertk::TextInput,
}

/// The control of the row: a column of outputs with their diagonals.
pub struct DisplaysControl {
    list: OutputList,
    text: Memo<String>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "only the tests reach into a row's widgets")
    )]
    parts: Rc<RefCell<HashMap<String, Parts>>>,
}

impl DisplaysControl {
    /// The widgets of the row of an output (tests).
    #[cfg(test)]
    pub(in crate::pages::shell) fn parts_of(&self, output: &str) -> Option<Parts> {
        self.parts.borrow().get(output).cloned()
    }

    /// The number of rows (tests).
    #[cfg(test)]
    pub(in crate::pages::shell) fn row_count(&self) -> usize {
        self.list.count.get_untracked()
    }
}

/// The builder of the row (`RowSpec::custom`).
pub fn build(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    match build_typed(context, row) {
        Some(control) => control,
        None => Inert::control(),
    }
}

/// The control of the row; `None` when its key is not in the model.
pub(in crate::pages::shell) fn build_typed(
    context: &Rc<PageContext>,
    row: &RowSpec,
) -> Option<Rc<DisplaysControl>> {
    let value = context.store.value(row.key.as_ref()?)?;
    Some(Rc::new(DisplaysControl::new(context, row.title, value)))
}

impl DisplaysControl {
    fn new(context: &Rc<PageContext>, title: &str, value: KeyValue) -> DisplaysControl {
        let kit = Kit::new(context.theme.clone(), context.style.clone());
        let dict = {
            let value = value.value();
            Memo::new(move || dict_of(&value.get()))
        };
        // The outputs the compositor reports and those the value already mentions.
        let names = {
            let (dict, monitors) = (dict.clone(), outputs::monitor_names(context));
            Memo::new(move || {
                let mut names = monitors.get();
                names.extend(dict.get().keys().cloned());
                names.sort();
                names.dedup();
                names
            })
        };
        let parts: Rc<RefCell<HashMap<String, Parts>>> = Rc::default();
        let build: Rc<dyn Fn(&str) -> Item> = {
            let (kit, dict, value, parts) =
                (kit.clone(), dict.clone(), value.clone(), parts.clone());
            Rc::new(move |output: &str| {
                let params = NumberParams {
                    min: 0.0,
                    max: MAX_DIAGONAL,
                    step: 0.1,
                    decimals: 1,
                    integer: false,
                    unit: Unit::Inches,
                };
                let shown = {
                    let (dict, output) = (dict.clone(), output.to_owned());
                    Memo::new(move || diagonal_of(&dict.get(), &output))
                };
                let write: Rc<dyn Fn(f64)> = {
                    let (value, output) = (value.clone(), output.to_owned());
                    Rc::new(move |inches| {
                        let dict = with_diagonal(dict_of(&value.get()), &output, inches);
                        // A refused write is shown by the window (the store's errors).
                        let _ = value.set(dict.to_variant());
                    })
                };
                let NumberBox {
                    item,
                    decrement,
                    increment,
                    input,
                    ..
                } = number_box(&kit, params, shown, write, &format!("Diagonal of {output}"));
                parts.borrow_mut().insert(
                    output.to_owned(),
                    Parts {
                        decrement,
                        increment,
                        input,
                    },
                );
                item
            })
        };
        let list = output_list(&kit, names.clone(), "No displays found", build);
        let root = list.item.clone();
        {
            let writable = value.writable();
            root.enabled.bind(move || writable);
        }
        root.accessible().name.set(title.to_owned());
        let text = Memo::new(move || {
            let dict = dict.get();
            let sized: Vec<String> = names
                .get()
                .iter()
                .filter(|output| diagonal_of(&dict, output) > 0.0)
                .map(|output| {
                    let params = NumberParams {
                        min: 0.0,
                        max: MAX_DIAGONAL,
                        step: 0.1,
                        decimals: 1,
                        integer: false,
                        unit: Unit::Inches,
                    };
                    format!(
                        "{output} {}",
                        format_number(diagonal_of(&dict, output), &params)
                    )
                })
                .collect();
            if sized.is_empty() {
                "None set".to_owned()
            } else {
                sized.join(", ")
            }
        });
        DisplaysControl { list, text, parts }
    }
}

impl Control for DisplaysControl {
    fn item(&self) -> &Item {
        &self.list.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }
}
