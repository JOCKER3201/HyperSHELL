// hyper-shell, no QML counterpart: the rows of the two four-sided gaps (top, right, bottom, left): the core's tuple control with the four steppers kept in balanced lines (docs/SETTINGS.md section 5.1).
//
// Owner: settings-system.

use std::rc::Rc;

use hypertk::{Item, Memo};

use crate::controls::{self, Control, ControlContext, ControlKind, Kit, Placement};
use crate::data::BoundValue;
use crate::page::{PageContext, RowSpec, holds};

/// The number of steppers a gap has (top, right, bottom, left).
const SIDES: usize = 4;
/// The gap between two steppers of a line (dp): the core's tuple control's own.
const GAP: f32 = 16.0;
/// The gap between the link toggle and the first stepper (dp): the core's tuple control's own.
const LINK_GAP: f32 = 8.0;
/// Room that keeps the core's column count from flipping on rounding (dp).
const SLACK: f32 = 0.5;

/// A row of a css-gap key (`(xxxx)`): the four steppers with the link toggle, in one line when the pane is wide
/// enough for all four, else two and two. The core's tuple control fills a line before it starts the next, which leaves
/// a lone stepper in a second line in panes of about 700 px.
pub fn gap_row(path: &'static str, title: &'static str) -> RowSpec {
    RowSpec::custom(path, title, &[path], build)
}

/// [`gap_row`]'s builder.
fn build(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    let key = row
        .keys
        .first()
        .and_then(|key| context.store.value(key))
        .expect("a row is built only for a key of the model");
    let value = BoundValue::key(key);
    // The row is drawn disabled when its condition fails, the key is locked or the row is read-only.
    let enabled = {
        let (store, condition, writable, read_only) = (
            context.store.clone(),
            row.enabled_when.clone(),
            value.writable(),
            row.read_only.is_some(),
        );
        Memo::new(move || {
            !read_only
                && writable.get()
                && condition
                    .as_ref()
                    .is_none_or(|condition| holds(condition, &store))
        })
    };
    let mut kind = controls::control_for(value.info());
    if let ControlKind::Tuple { fields, .. } = &mut kind {
        for field in fields.iter_mut() {
            field.params.unit = row.unit;
        }
    }
    let inner = controls::build(
        &kind,
        &ControlContext {
            value,
            label: row.title.to_owned(),
            enabled,
            page: context.clone(),
        },
    );
    Balanced::wrap(context, inner)
}

/// The tuple control inside an item that tells it how wide it may be: the whole line, or just two steppers.
struct Balanced {
    root: Item,
    inner: Rc<dyn Control>,
}

impl Balanced {
    fn wrap(context: &Rc<PageContext>, inner: Rc<dyn Control>) -> Rc<dyn Control> {
        let kit = Kit::new(context);
        let parts = kit.parts();
        let root = Item::new();
        root.add_child(inner.item());
        let part = |name: &str| {
            inner
                .parts()
                .into_iter()
                .find(|(part, _)| *part == name)
                .map(|(_, item)| item)
        };
        // A stepper is as wide as its increment button's far edge; the link toggle comes before the first one.
        let cell = part("increment0").map(|item| {
            let (x, width) = (item.x.clone(), item.width.clone());
            Memo::new(move || x.get() + width.get())
        });
        let start = {
            let (link, gap) = (
                part("link").map(|item| item.width.clone()),
                parts.px(LINK_GAP),
            );
            Memo::new(move || link.as_ref().map_or(0.0, |width| width.get() + gap.get()))
        };
        let (gap, available) = (parts.px(GAP), root.width.clone());
        let width = Memo::new(move || {
            let available = available.get();
            let Some(cell) = cell.as_ref().map(Memo::get) else {
                return available;
            };
            let line = |count: usize| {
                start.get()
                    + count as f32 * cell
                    + count.saturating_sub(1) as f32 * gap.get()
                    + SLACK
            };
            if available >= line(SIDES) {
                available
            } else {
                available.min(line(SIDES / 2))
            }
        });
        inner.item().width.bind(move || width.get());
        let height = inner.item().height.clone();
        root.implicit_height.bind(move || height.get());
        let implicit = inner.item().implicit_width.clone();
        root.implicit_width.bind(move || implicit.get());
        Rc::new(Balanced { root, inner })
    }
}

impl Control for Balanced {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        self.inner.placement()
    }

    fn value_text(&self) -> Memo<String> {
        self.inner.value_text()
    }

    fn activate(&self) {
        self.inner.activate();
    }

    fn set_compact(&self, compact: Memo<bool>) {
        self.inner.set_compact(compact);
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        self.inner.parts()
    }
}
