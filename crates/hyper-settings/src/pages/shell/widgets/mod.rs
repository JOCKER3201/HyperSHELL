// hyper-shell, no QML counterpart: the shell pages' own widgets (docs/SETTINGS.md section 2): custom rows built on
// `controls::Control`, `PageContext` and the style.
//
// Owner: settings-pages-shell.

pub(super) mod displays;
pub(super) mod keyboard_modes;
mod number_field;
mod output_list;
mod outputs;
mod segmented;
#[cfg(test)]
pub(super) use outputs::set_test_outputs;
#[cfg(test)]
pub(super) mod testing;
pub(super) mod wallpaper;

use std::rc::Rc;

use hypertk::{Item, Memo};

use crate::controls::{Control, Placement};

/// What a custom row shows when its key is not in the model (the row is not built then, section 4.5; this only keeps
/// a builder total).
pub(super) struct Inert {
    item: Item,
}

impl Inert {
    /// An empty control.
    pub(super) fn control() -> Rc<dyn Control> {
        Rc::new(Inert { item: Item::new() })
    }
}

impl Control for Inert {
    fn item(&self) -> &Item {
        &self.item
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        Memo::new(String::new)
    }
}
