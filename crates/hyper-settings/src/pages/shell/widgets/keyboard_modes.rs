// hyper-shell, no QML counterpart: the `keyboard-modes` row of the page "On-screen keyboards": per output, segmented
// buttons Docked / Floating inside the key's dictionary `a{ss}`; an output without an entry is docked (docs/SETTINGS.md
// section 4.6; the shell reads the value as `Settings.keyboardModes`, crates/hyper-shell/src/core/settings.rs).
//
// Owner: settings-pages-shell.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use hypertk::dconf::Variant;
use hypertk::gvariant::{FromVariant, ToVariant};
use hypertk::{Item, Memo};

use super::output_list::{OutputList, output_list};
use super::segmented::segmented;
use super::{Inert, outputs};
use crate::controls::kit::Kit;
use crate::controls::{Control, Placement};
use crate::page::{PageContext, RowSpec};

/// The value written for a floating keyboard (a docked one has no entry).
pub(in crate::pages::shell) const FLOATING: &str = "floating";
/// The segments, in order: docked is the first.
pub(in crate::pages::shell) const LABELS: [&str; 2] = ["Docked", "Floating"];

/// The mode of each output in a `keyboard-modes` value (an `a{ss}`; anything else is no output).
pub(in crate::pages::shell) fn modes_of(value: &Variant) -> BTreeMap<String, String> {
    BTreeMap::from_variant(value).unwrap_or_default()
}

/// The segment an output's mode shows: 1 (Floating) for `floating`, else 0 (Docked).
pub(in crate::pages::shell) fn segment_of(modes: &BTreeMap<String, String>, output: &str) -> usize {
    usize::from(modes.get(output).is_some_and(|mode| mode == FLOATING))
}

/// The modes with `output` at `segment`: floating is written, docked removes the entry.
pub(in crate::pages::shell) fn with_segment(
    mut modes: BTreeMap<String, String>,
    output: &str,
    segment: usize,
) -> BTreeMap<String, String> {
    if segment == 1 {
        modes.insert(output.to_owned(), FLOATING.to_owned());
    } else {
        modes.remove(output);
    }
    modes
}

/// The control of the row: a column of outputs with their modes.
pub struct KeyboardModesControl {
    list: OutputList,
    text: Memo<String>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "only the tests reach into a row's widgets")
    )]
    segments: Rc<RefCell<HashMap<String, Vec<Item>>>>,
}

impl KeyboardModesControl {
    /// The segments of an output's row (tests).
    #[cfg(test)]
    pub(in crate::pages::shell) fn segments_of(&self, output: &str) -> Option<Vec<Item>> {
        self.segments.borrow().get(output).cloned()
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
) -> Option<Rc<KeyboardModesControl>> {
    let value = context.store.value(row.key.as_ref()?)?;
    let kit = Kit::new(context.theme.clone(), context.style.clone());
    let modes = {
        let value = value.value();
        Memo::new(move || modes_of(&value.get()))
    };
    // The outputs the compositor reports and those the value already mentions.
    let names = {
        let (modes, monitors) = (modes.clone(), outputs::monitor_names(context));
        Memo::new(move || {
            let mut names = monitors.get();
            names.extend(modes.get().keys().cloned());
            names.sort();
            names.dedup();
            names
        })
    };
    let segments: Rc<RefCell<HashMap<String, Vec<Item>>>> = Rc::default();
    let build: Rc<dyn Fn(&str) -> Item> = {
        let (kit, modes, value, segments) =
            (kit.clone(), modes.clone(), value.clone(), segments.clone());
        Rc::new(move |output: &str| {
            let selected = {
                let (modes, output) = (modes.clone(), output.to_owned());
                Memo::new(move || Some(segment_of(&modes.get(), &output)))
            };
            let pick: Rc<dyn Fn(usize)> = {
                let (value, output) = (value.clone(), output.to_owned());
                Rc::new(move |segment| {
                    let modes = with_segment(modes_of(&value.get()), &output, segment);
                    // A refused write is shown by the window (the store's errors).
                    let _ = value.set(modes.to_variant());
                })
            };
            let (item, parts) = segmented(
                &kit,
                &format!("Keyboard of {output}"),
                &LABELS,
                selected,
                pick,
            );
            segments.borrow_mut().insert(output.to_owned(), parts);
            item
        })
    };
    let list = output_list(&kit, names, "No displays found", build);
    {
        let writable = value.writable();
        list.item.enabled.bind(move || writable);
    }
    list.item.accessible().name.set(row.title.to_owned());
    let text = Memo::new(move || {
        let modes = modes.get();
        let floating: Vec<&str> = modes
            .iter()
            .filter(|(_, mode)| mode.as_str() == FLOATING)
            .map(|(output, _)| output.as_str())
            .collect();
        if floating.is_empty() {
            "Docked".to_owned()
        } else {
            format!("Floating on {}", floating.join(", "))
        }
    });
    Some(Rc::new(KeyboardModesControl {
        list,
        text,
        segments,
    }))
}

impl Control for KeyboardModesControl {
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
