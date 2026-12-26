// hyper-shell, no QML counterpart: a column of rows, one per output (the output's name at the start, a widget of the
// page's at the end), rebuilt when the set of outputs changes (docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use std::rc::Rc;

use hypertk::text::Elide;
use hypertk::{Item, Memo, Prop, VAlign};

use crate::controls::kit::Kit;
use crate::style;
use crate::theme::roles;

/// A row's height (dp).
const ROW_HEIGHT: f32 = 56.0;
/// The least space between an output's name and its widget (dp).
const GAP: f32 = 16.0;

/// The column of rows.
pub(super) struct OutputList {
    /// The column; its implicit height is the rows' (or the empty text's).
    pub item: Item,
    /// The number of rows built now.
    #[cfg_attr(not(test), allow(dead_code, reason = "only the tests count the rows"))]
    pub count: Prop<usize>,
}

/// A column with a row for each of `names` (kept current): `build(name)` makes the widget at the row's end, whose
/// width is its implicit width, shrunk to leave room for the name. While there are no names the column shows `empty`.
pub(super) fn output_list(
    kit: &Kit,
    names: Memo<Vec<String>>,
    empty: &str,
    build: Rc<dyn Fn(&str) -> Item>,
) -> OutputList {
    let root = Item::new();
    let count: Prop<usize> = Prop::new(0);
    let none = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, empty);
    root.add_child(&none);
    none.vertical_alignment.set(VAlign::Center);
    {
        let (width, count) = (root.width.clone(), count.clone());
        none.width.bind(move || width.get());
        none.visible.bind(move || count.get() == 0);
    }
    kit.bind_px(&none.height, ROW_HEIGHT);
    {
        let (count, row, text) = (
            count.clone(),
            kit.px(ROW_HEIGHT),
            none.implicit_height.clone(),
        );
        root.implicit_height.bind(move || match count.get() {
            0 => text.get().max(row.get()),
            rows => rows as f32 * row.get(),
        });
    }
    {
        let (root_item, kit, count, build) = (root.clone(), kit.clone(), count.clone(), build);
        let rows: std::cell::RefCell<Vec<Item>> = std::cell::RefCell::new(Vec::new());
        root.scope().effect(move || {
            let names = names.get();
            hypertk::untracked(|| {
                for row in rows.borrow_mut().drain(..) {
                    row.destroy();
                }
                for (index, name) in names.iter().enumerate() {
                    let row = Item::new();
                    root_item.add_child(&row);
                    {
                        let (height, width) = (kit.px(ROW_HEIGHT), root_item.width.clone());
                        row.y.bind(move || index as f32 * height.get());
                        let height = kit.px(ROW_HEIGHT);
                        row.height.bind(move || height.get());
                        row.width.bind(move || width.get());
                    }
                    let label = kit.text(style::BODY_LARGE, roles::ON_SURFACE, name);
                    row.add_child(&label);
                    label.vertical_alignment.set(VAlign::Center);
                    label.elide.set(Elide::End);
                    {
                        let height = row.height.clone();
                        label.height.bind(move || height.get());
                    }
                    let widget = build(name);
                    row.add_child(&widget);
                    {
                        let (row_width, natural, label_width, gap) = (
                            row.width.clone(),
                            widget.implicit_width.clone(),
                            label.implicit_width.clone(),
                            kit.px(GAP),
                        );
                        widget.width.bind(move || {
                            natural
                                .get()
                                .min((row_width.get() - label_width.get() - gap.get()).max(0.0))
                        });
                    }
                    {
                        let (row_width, own) = (row.width.clone(), widget.width.clone());
                        widget.x.bind(move || row_width.get() - own.get());
                        let (height, own) = (row.height.clone(), widget.height.clone());
                        widget
                            .y
                            .bind(move || ((height.get() - own.get()) / 2.0).round());
                    }
                    {
                        let (row_width, widget_width, gap) =
                            (row.width.clone(), widget.width.clone(), kit.px(GAP));
                        label.width.bind(move || {
                            (row_width.get() - widget_width.get() - gap.get()).max(0.0)
                        });
                    }
                    {
                        // A widget without a height of its own is as high as its implicit height.
                        let natural = widget.implicit_height.clone();
                        widget.height.bind(move || natural.get());
                    }
                    rows.borrow_mut().push(row);
                }
                count.set(names.len());
            });
        });
    }
    OutputList { item: root, count }
}
