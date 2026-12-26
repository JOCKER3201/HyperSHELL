// hyper-shell, no QML counterpart: Material 3's connected segmented buttons for a choice that is not a key of its own
// (a display's keyboard mode inside the `keyboard-modes` dictionary), looking as the controls' segmented choice does
// (docs/SETTINGS.md section 9.1); written from Material 3's published specification of segmented buttons.
//
// Owner: settings-pages-shell.

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::core::geom::Color;
use hypertk::text::Elide;
use hypertk::{HAlign, Item, Memo, Rectangle, VAlign};

use crate::controls::kit::{Kit, clickable};
use crate::style;
use crate::theme::roles;

/// Segmented buttons of `labels` (40 dp high, as wide as their parent makes them): the one at `selected` is filled
/// with `secondaryContainer` and shows a check; a tap or Return on a segment calls `pick(index)`. The root is
/// `Role::TabList` named `name`; the segments are returned in order.
pub(super) fn segmented(
    kit: &Kit,
    name: &str,
    labels: &[&str],
    selected: Memo<Option<usize>>,
    pick: Rc<dyn Fn(usize)>,
) -> (Item, Vec<Item>) {
    let root = Item::new();
    kit.bind_px(&root.implicit_height, style::BUTTON_HEIGHT);
    kit.bind_px(&root.implicit_width, 240.0);
    let count = labels.len().max(1);
    let mut segments = Vec::new();
    for (index, label_text) in labels.iter().enumerate() {
        let segment = Rectangle::new();
        root.add_child(&segment);
        {
            let width = root.width.clone();
            segment
                .x
                .bind(move || (width.get() * index as f32 / count as f32).round());
            let width = root.width.clone();
            segment.width.bind(move || {
                (width.get() * (index + 1) as f32 / count as f32).round()
                    - (width.get() * index as f32 / count as f32).round()
            });
        }
        {
            let height = root.height.clone();
            segment.height.bind(move || height.get());
        }
        if index == 0 {
            for radius in [&segment.top_left_radius, &segment.bottom_left_radius] {
                kit.bind_px(radius, 20.0);
            }
        }
        if index + 1 == labels.len() {
            for radius in [&segment.top_right_radius, &segment.bottom_right_radius] {
                kit.bind_px(radius, 20.0);
            }
        }
        kit.bind_px(&segment.border_width, 1.0);
        kit.bind_color(&segment.border_color, roles::OUTLINE, None);
        let chosen = {
            let selected = selected.clone();
            Memo::new(move || selected.get() == Some(index))
        };
        {
            let (chosen, color) = (chosen.clone(), kit.theme.color(roles::SECONDARY_CONTAINER));
            segment.color.bind(move || {
                if chosen.get() {
                    color.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        let label = kit.text(style::LABEL_LARGE, roles::ON_SURFACE, label_text);
        segment.add_child(&label);
        label.elide.set(Elide::End);
        label.vertical_alignment.set(VAlign::Center);
        label.horizontal_alignment.set(HAlign::Left);
        {
            let (chosen, on, off) = (
                chosen.clone(),
                kit.theme.color(roles::ON_SECONDARY_CONTAINER),
                kit.theme.color(roles::ON_SURFACE),
            );
            label
                .color
                .bind(move || if chosen.get() { on.get() } else { off.get() });
        }
        let check = kit.style.icon("check", 18.0);
        segment.add_child(&check);
        kit.bind_color(&check.color, roles::ON_SECONDARY_CONTAINER, None);
        {
            let chosen = chosen.clone();
            check.visible.bind(move || chosen.get());
        }
        check
            .anchors()
            .vertical_center(Some(segment.vertical_center()));
        // The check and the label, centred together.
        {
            let (width, natural, check_width, chosen, gap) = (
                segment.width.clone(),
                label.implicit_width.clone(),
                check.width.clone(),
                chosen.clone(),
                kit.px(8.0),
            );
            check.x.bind(move || {
                let total = natural.get()
                    + if chosen.get() {
                        check_width.get() + gap.get()
                    } else {
                        0.0
                    };
                ((width.get() - total) / 2.0).max(0.0).round()
            });
        }
        {
            let (check_x, check_width, chosen, gap, width, natural) = (
                check.x.clone(),
                check.width.clone(),
                chosen.clone(),
                kit.px(8.0),
                segment.width.clone(),
                label.implicit_width.clone(),
            );
            label.x.bind(move || {
                if chosen.get() {
                    check_x.get() + check_width.get() + gap.get()
                } else {
                    ((width.get() - natural.get()) / 2.0).max(0.0).round()
                }
            });
        }
        {
            let (width, x) = (segment.width.clone(), label.x.clone());
            label.width.bind(move || (width.get() - x.get()).max(0.0));
        }
        {
            let height = segment.height.clone();
            label.height.bind(move || height.get());
        }
        let interaction = clickable(&segment, None);
        kit.state_layer(&segment, roles::ON_SURFACE, &interaction);
        {
            let pick = pick.clone();
            interaction.clicked.connect(move |()| pick(index)).detach();
        }
        let accessible = segment.accessible();
        accessible.role.set(Role::Tab);
        accessible.name.set((*label_text).to_owned());
        {
            let chosen = chosen.clone();
            accessible.states.bind(move || {
                if chosen.get() {
                    States(States::SELECTABLE.0 | States::SELECTED.0)
                } else {
                    States::SELECTABLE
                }
            });
        }
        segments.push(segment.item.clone());
    }
    let accessible = root.accessible();
    accessible.role.set(Role::TabList);
    accessible.name.set(name.to_owned());
    (root, segments)
}
