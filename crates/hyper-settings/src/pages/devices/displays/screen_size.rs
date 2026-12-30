// hyper-shell, no QML counterpart: the "Screen size" row of the Displays page: the diagonal in inches of each output,
// kept in the shell's `displays` key (`a{sa{sv}}`) for outputs whose EDID reports no size or a wrong one; the shell reads
// it as the output's density (docs/SETTINGS.md section 5.5).
//
// Owner: settings-devices.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::gvariant::{FromVariant, ToVariant};
use hypertk::{Item, Memo};

use super::outputs::display_name;
use crate::controls::{
    self, Control, ControlContext, ControlKind, Kit, ListRowSpec, Placement, Unit,
};
use crate::data::{BoundValue, KeyKind};
use crate::page::{PageContext, RowSpec};
use crate::pages::devices::derived::{Shape, View, derive};
use crate::pages::devices::ui;

/// The shell's key.
pub const KEY: &str = "/org/hyperde/shell/displays";
/// The property the shell reads.
pub const DIAGONAL: &str = "diagonal";
/// The largest diagonal the field takes (inches).
pub const MAX_DIAGONAL: f64 = 100.0;

/// The properties of each output in a `displays` value (an `a{sa{sv}}`; anything else is no output).
pub fn dict_of(value: &Variant) -> BTreeMap<String, BTreeMap<String, Variant>> {
    BTreeMap::from_variant(value).unwrap_or_default()
}

/// The diagonal of an output in inches, 0 when it has none.
pub fn diagonal_of(dict: &BTreeMap<String, BTreeMap<String, Variant>>, output: &str) -> f64 {
    dict.get(output)
        .and_then(|properties| properties.get(DIAGONAL))
        .and_then(Variant::as_f64)
        .unwrap_or(0.0)
}

/// The dictionary with `output`'s diagonal set to `inches`; 0 (or less) removes the diagonal, and an output left without
/// properties leaves the dictionary.
pub fn with_diagonal(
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

/// The row.
pub fn row() -> RowSpec {
    RowSpec::custom("displays/screen-size", "Screen size", &[KEY], build)
        .summary("The diagonal of each display, for displays that report no size or a wrong one. 0 uses the size the display reports.")
        .icon("straighten")
        .keywords(&["diagonal", "inches", "size", "density", "dpi"])
}

/// The names of the steppers' buttons in the layout report, by output index.
const INCREMENT_NAMES: [&str; 4] = ["increment0", "increment1", "increment2", "increment3"];

/// The control of the row.
struct ScreenSizes {
    item: Item,
    text: Memo<String>,
    /// The "increase" buttons of the first outputs' steppers (the layout report).
    parts: Rc<RefCell<Vec<(&'static str, Item)>>>,
}

impl Control for ScreenSizes {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.parts.borrow().clone()
    }
}

/// One output's diagonal as a value over the shell's dictionary.
fn diagonal_value(dict: &BoundValue, output: &str) -> BoundValue {
    let (read_output, write_output) = (output.to_owned(), output.to_owned());
    derive(
        dict,
        Shape {
            sample: Variant::Double(0.0),
            kind: KeyKind::Double {
                min: 0.0,
                max: MAX_DIAGONAL,
                ranged: true,
            },
            choices: Vec::new(),
        },
        View::new(
            move |dict| Variant::Double(diagonal_of(&dict_of(dict), &read_output)),
            move |view, current| {
                let inches = view.as_f64().unwrap_or(0.0);
                Some(with_diagonal(dict_of(current), &write_output, inches).to_variant())
            },
        ),
    )
}

/// Builds one stepper per output.
fn build(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    let root = ui::stack(context, crate::style::SPACING_XXS);
    let Some(key) = row.keys.first().and_then(|key| context.store.value(key)) else {
        return Rc::new(ScreenSizes {
            item: root.item.clone(),
            text: ui::constant(String::new()),
            parts: Rc::default(),
        });
    };
    let dict = BoundValue::key(key);
    let monitors = context.compositor.monitors();
    // The outputs the compositor reports and those the value already mentions.
    let names: Memo<Vec<(String, String)>> = {
        let (monitors, dict) = (monitors.clone(), dict.value());
        Memo::new(move || {
            let mut names: Vec<(String, String)> = monitors
                .get()
                .iter()
                .map(|monitor| (monitor.name.clone(), display_name(monitor)))
                .collect();
            for known in dict_of(&dict.get()).keys() {
                if !names.iter().any(|(name, _)| name == known) {
                    names.push((known.clone(), known.clone()));
                }
            }
            names.sort();
            names
        })
    };
    let parts: Rc<RefCell<Vec<(&'static str, Item)>>> = Rc::default();
    {
        let parts = parts.clone();
        let (context, kit, dict, root_item) = (
            context.clone(),
            Kit::new(context),
            dict.clone(),
            root.item.downgrade(),
        );
        let built: std::cell::RefCell<Vec<Item>> = std::cell::RefCell::new(Vec::new());
        let names = names.clone();
        root.scope().effect(move || {
            let names = names.get();
            let Some(root) = root_item.upgrade() else {
                return;
            };
            hypertk::untracked(|| {
                for old in built.borrow_mut().drain(..) {
                    old.destroy();
                }
                parts.borrow_mut().clear();
                let rows: Vec<Item> = names
                    .iter()
                    .enumerate()
                    .map(|(index, (name, title))| {
                        let value = diagonal_value(&dict, name);
                        let stepper = controls::build(
                            &ControlKind::stepper(0.0, MAX_DIAGONAL, 0.1, Unit::Inches),
                            &ControlContext {
                                enabled: value.writable(),
                                value,
                                label: format!("Diagonal of {title}"),
                                page: context.clone(),
                            },
                        );
                        if index < INCREMENT_NAMES.len()
                            && let Some((_, button)) = stepper
                                .parts()
                                .into_iter()
                                .find(|(part, _)| *part == "increment")
                        {
                            parts.borrow_mut().push((INCREMENT_NAMES[index], button));
                        }
                        kit.list_row(ListRowSpec {
                            icon: Some(ui::constant("desktop_windows".to_owned())),
                            title: ui::constant(title.clone()),
                            hint: ui::constant(name.clone()),
                            trailing: vec![stepper.item().clone()],
                            on_click: None,
                            selected: ui::constant(false),
                            enabled: ui::constant(true),
                        })
                    })
                    .collect();
                let body = if rows.is_empty() {
                    kit.empty_state(
                        "desktop_access_disabled",
                        ui::constant("No displays were found".to_owned()),
                    )
                } else {
                    kit.group(ui::constant(rows))
                };
                root.add_child(&body);
                ui::fill_width(&root, &body);
                built.borrow_mut().push(body);
            });
        });
    }
    let text = {
        let dict = dict.value();
        Memo::new(move || {
            let dict = dict_of(&dict.get());
            let sized: Vec<String> = dict
                .keys()
                .filter(|output| diagonal_of(&dict, output) > 0.0)
                .map(|output| {
                    format!(
                        "{output} {}",
                        super::model::trim_number(diagonal_of(&dict, output), 1)
                    )
                })
                .collect();
            if sized.is_empty() {
                "None set".to_owned()
            } else {
                sized.join(", ")
            }
        })
    };
    root.accessible().name.set("Screen size".to_owned());
    Rc::new(ScreenSizes {
        item: root.item.clone(),
        text,
        parts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(entries: &[(&str, f64)]) -> BTreeMap<String, BTreeMap<String, Variant>> {
        entries
            .iter()
            .map(|(output, inches)| {
                (
                    (*output).to_owned(),
                    BTreeMap::from([(DIAGONAL.to_owned(), Variant::Double(*inches))]),
                )
            })
            .collect()
    }

    #[test]
    fn a_diagonal_is_read_from_the_dictionary_and_missing_ones_are_zero() {
        let value = dict(&[("DP-1", 27.0)]).to_variant();
        let read = dict_of(&value);
        assert_eq!(diagonal_of(&read, "DP-1"), 27.0);
        assert_eq!(diagonal_of(&read, "DP-2"), 0.0);
        // Anything that is not an a{sa{sv}} is no output.
        assert!(dict_of(&Variant::Boolean(true)).is_empty());
    }

    #[test]
    fn setting_a_diagonal_keeps_the_other_outputs() {
        let next = with_diagonal(dict(&[("DP-1", 27.0)]), "DP-2", 24.5);
        assert_eq!(diagonal_of(&next, "DP-1"), 27.0);
        assert_eq!(diagonal_of(&next, "DP-2"), 24.5);
    }

    #[test]
    fn zero_removes_the_diagonal_and_an_empty_output_leaves() {
        let next = with_diagonal(dict(&[("DP-1", 27.0), ("DP-2", 24.0)]), "DP-1", 0.0);
        assert!(!next.contains_key("DP-1"));
        assert_eq!(diagonal_of(&next, "DP-2"), 24.0);
        // Other properties of the output stay while it has them.
        let mut extra = dict(&[("DP-1", 27.0)]);
        extra
            .get_mut("DP-1")
            .unwrap()
            .insert("other".to_owned(), Variant::Boolean(true));
        let next = with_diagonal(extra, "DP-1", 0.0);
        assert!(next["DP-1"].contains_key("other"));
        assert_eq!(diagonal_of(&next, "DP-1"), 0.0);
    }

    #[test]
    fn the_row_places_the_shells_displays_key() {
        let row = row();
        assert_eq!(row.keys.len(), 1);
        assert_eq!(row.keys[0].path(), KEY);
    }
}
