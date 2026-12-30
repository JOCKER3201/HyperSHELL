// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/NetworkWifiTab.qml (the network rows: leading icon or spinner, title, subtitle, trailing
//   action buttons), NetworkEthernetTab.qml, NetworkVpnTab.qml and PrinterTab.qml (the same grouped list rows)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: one list of rows described as data (`RowData`) and drawn with the kit's grouped list rows; the rows of a list
// are kept between updates (a row whose key and shape survive is not rebuilt, its texts follow its data), so a signal
// strength that changes or a toggle that flips does not rebuild the list the pointer is in.
//
// Owner: settings-connectivity.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::{Item, Memo, Prop, Rectangle};

use crate::controls::parts::{checked_states, clickable};
use crate::controls::{ButtonStyle, Kit, ListRowSpec, NumberParams, Unit};
use crate::style;
use crate::theme::{Theme, roles};

/// The look of a row's trailing text button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailStyle {
    /// `secondaryContainer` filled.
    Tonal,
    /// `error`.
    Danger,
}

impl TrailStyle {
    fn button(self) -> ButtonStyle {
        match self {
            TrailStyle::Tonal => ButtonStyle::Tonal,
            TrailStyle::Danger => ButtonStyle::Danger,
        }
    }
}

/// An item at the end of a row. The `id` names it in [`Act`]; the variant and the id are the row's shape.
#[derive(Clone, Debug, PartialEq)]
pub enum Trail {
    /// A text button.
    Button {
        id: &'static str,
        label: String,
        style: TrailStyle,
        enabled: bool,
    },
    /// An icon button (`name`: its accessible name).
    Icon {
        id: &'static str,
        icon: &'static str,
        name: &'static str,
        enabled: bool,
    },
    /// A toggle.
    Toggle {
        id: &'static str,
        on: bool,
        enabled: bool,
    },
    /// A slider of 0 to `max` per cent (100, or 150 with over-amplification).
    Slider {
        id: &'static str,
        percent: f64,
        max: f64,
        enabled: bool,
    },
    /// A radio button: pressing it while it is not selected is [`Act::Button`] of its id.
    Radio {
        id: &'static str,
        name: &'static str,
        selected: bool,
        enabled: bool,
    },
}

impl Trail {
    fn shape(&self) -> (u8, &'static str, Option<TrailStyle>, u32) {
        match self {
            Trail::Button { id, style, .. } => (0, id, Some(*style), 0),
            Trail::Icon { id, .. } => (1, id, None, 0),
            Trail::Toggle { id, .. } => (2, id, None, 0),
            // The range is part of the slider's make: a slider whose range changes is built again.
            Trail::Slider { id, max, .. } => (3, id, None, *max as u32),
            Trail::Radio { id, .. } => (5, id, None, 0),
        }
    }
}

/// The items a row is built with; a row whose shape changes is built again.
#[derive(Clone, Debug, PartialEq)]
struct RowShape {
    clickable: bool,
    spinner: bool,
    icon: bool,
    trailing: Vec<(u8, &'static str, Option<TrailStyle>, u32)>,
}

/// One row of a list.
#[derive(Clone, Debug, PartialEq)]
pub struct RowData {
    /// Identifies the row between updates.
    pub key: String,
    /// The leading icon (Material Symbols name; `""`: none).
    pub icon: String,
    /// The title.
    pub title: String,
    /// The hint under it.
    pub hint: String,
    /// Drawn selected (the connected network).
    pub selected: bool,
    /// Whether the row and its items react.
    pub enabled: bool,
    /// A tap on the row does something.
    pub clickable: bool,
    /// A spinner leads the trailing items.
    pub busy: bool,
    /// The trailing items.
    pub trailing: Vec<Trail>,
}

impl RowData {
    /// A row with a title and a hint, enabled, not clickable.
    pub fn new(
        key: impl Into<String>,
        title: impl Into<String>,
        hint: impl Into<String>,
    ) -> RowData {
        RowData {
            key: key.into(),
            icon: String::new(),
            title: title.into(),
            hint: hint.into(),
            selected: false,
            enabled: true,
            clickable: false,
            busy: false,
            trailing: Vec::new(),
        }
    }

    /// A leading icon.
    pub fn icon(mut self, icon: impl Into<String>) -> RowData {
        self.icon = icon.into();
        self
    }

    /// A tap on the row acts ([`Act::Tap`]).
    pub fn clickable(mut self) -> RowData {
        self.clickable = true;
        self
    }

    /// Drawn selected.
    pub fn selected(mut self, selected: bool) -> RowData {
        self.selected = selected;
        self
    }

    /// Enabled or not.
    pub fn enabled(mut self, enabled: bool) -> RowData {
        self.enabled = enabled;
        self
    }

    /// A spinner leads the trailing items.
    pub fn busy(mut self, busy: bool) -> RowData {
        self.busy = busy;
        self
    }

    /// Appends a trailing item.
    pub fn trail(mut self, trail: Trail) -> RowData {
        self.trailing.push(trail);
        self
    }

    /// The part that decides whether the row's items must be rebuilt: what is built once, that is whether the row reacts
    /// to taps, leads with a spinner or an icon, and the trailing items' kinds, ids and styles.
    fn shape(&self) -> RowShape {
        RowShape {
            clickable: self.clickable,
            spinner: self.busy,
            icon: !self.icon.is_empty(),
            trailing: self.trailing.iter().map(Trail::shape).collect(),
        }
    }
}

/// What a user did in a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// The row was tapped.
    Tap,
    /// A text or icon button was pressed.
    Button(&'static str),
    /// A toggle was switched.
    Toggle(&'static str, bool),
    /// A slider moved (per cent).
    Slide(&'static str, f64),
}

/// The handler of a list's actions: the row's key and what happened.
pub type ActHandler = Rc<dyn Fn(&str, Act)>;

struct Entry {
    shape: RowShape,
    data: Prop<RowData>,
    item: Item,
}

/// A list drawn as one group of rows (DMS `SettingsGroup` of `SettingsRow`s).
pub struct RowList;

impl RowList {
    /// The group item of the rows `rows` follow; `act` receives what the user does.
    pub fn build(kit: &Kit, rows: Memo<Vec<RowData>>, act: ActHandler) -> Item {
        let items: Prop<Vec<Item>> = Prop::new(Vec::new());
        let group = kit.group(items.read_only());
        let cache: Rc<RefCell<HashMap<String, Entry>>> = Rc::new(RefCell::new(HashMap::new()));
        // The window's context is held weakly: the rows are part of the window's tree, and the context must not keep it.
        let page = Rc::downgrade(kit.page());
        let sync = {
            let items = items.clone();
            move |rows: &[RowData]| {
                if let Some(page) = page.upgrade() {
                    sync_rows(&Kit::new(&page), &cache, rows, &act, &items);
                }
            }
        };
        // An effect owned by the group follows the rows (it owns the memo too: a memo's handlers go with its last handle).
        group.scope().effect(move || {
            let rows = rows.get();
            hypertk::untracked(|| sync(&rows));
        });
        group
    }
}

fn sync_rows(
    kit: &Kit,
    cache: &Rc<RefCell<HashMap<String, Entry>>>,
    rows: &[RowData],
    act: &ActHandler,
    items: &Prop<Vec<Item>>,
) {
    let mut list = Vec::with_capacity(rows.len());
    let mut seen: Vec<&str> = Vec::with_capacity(rows.len());
    let mut stale: Vec<Item> = Vec::new();
    for row in rows {
        seen.push(&row.key);
        let shape = row.shape();
        let kept = {
            let cache = cache.borrow();
            cache
                .get(&row.key)
                .filter(|entry| entry.shape == shape)
                .map(|entry| (entry.data.clone(), entry.item.clone()))
        };
        if let Some((data, item)) = kept {
            data.set(row.clone());
            list.push(item);
            continue;
        }
        if let Some(old) = cache.borrow_mut().remove(&row.key) {
            stale.push(old.item);
        }
        let data = Prop::new(row.clone());
        let item = build_row(kit, row, &data, act);
        cache.borrow_mut().insert(
            row.key.clone(),
            Entry {
                shape,
                data,
                item: item.clone(),
            },
        );
        list.push(item);
    }
    let gone: Vec<String> = cache
        .borrow()
        .keys()
        .filter(|key| !seen.contains(&key.as_str()))
        .cloned()
        .collect();
    for key in gone {
        if let Some(old) = cache.borrow_mut().remove(&key) {
            stale.push(old.item);
        }
    }
    items.set(list);
    for item in stale {
        item.destroy();
    }
}

/// A radio button (Material 3): a ring, with a dot while selected; pressing it while it is off calls `on_select`.
fn radio(
    kit: &Kit,
    name: &str,
    selected: Memo<bool>,
    enabled: Memo<bool>,
    on_select: Rc<dyn Fn()>,
) -> Item {
    let parts = kit.parts();
    let page = kit.page();
    let root = Item::new();
    parts.bind_px(&root.implicit_width, 40.0);
    parts.bind_px(&root.implicit_height, 40.0);
    let ring = Rectangle::new();
    root.add_child(&ring);
    parts.bind_px(&ring.width, 20.0);
    parts.bind_px(&ring.height, 20.0);
    ring.anchors().center_in(Some(&root));
    parts.bind_px(&ring.radius, 10.0);
    ring.color.set(hypertk::core::geom::Color::TRANSPARENT);
    parts.bind_px(&ring.border_width, 2.0);
    {
        let (selected, enabled, on, off, muted) = (
            selected.clone(),
            enabled.clone(),
            page.theme.color(roles::PRIMARY),
            page.theme.color(roles::ON_SURFACE_VARIANT),
            page.theme.color(roles::ON_SURFACE),
        );
        ring.border_color.bind(move || {
            if !enabled.get() && !selected.get() {
                Theme::with_alpha(muted.get(), style::DISABLED_CONTENT)
            } else if selected.get() {
                on.get()
            } else {
                off.get()
            }
        });
    }
    let dot = Rectangle::new();
    ring.add_child(&dot);
    parts.bind_px(&dot.width, 10.0);
    parts.bind_px(&dot.height, 10.0);
    dot.anchors().center_in(Some(&ring));
    parts.bind_px(&dot.radius, 5.0);
    parts.bind_color(&dot.color, roles::PRIMARY, None);
    {
        let selected = selected.clone();
        dot.visible.bind(move || selected.get());
    }
    let interaction = clickable(&root, Some(enabled));
    {
        let selected = selected.clone();
        interaction
            .clicked
            .connect(move |()| {
                if !selected.get_untracked() {
                    on_select();
                }
            })
            .detach();
    }
    let accessible = root.accessible();
    accessible.role.set(Role::RadioButton);
    accessible.name.set(name.to_owned());
    accessible
        .states
        .bind(move || checked_states(selected.get()));
    root
}

fn build_row(kit: &Kit, row: &RowData, data: &Prop<RowData>, act: &ActHandler) -> Item {
    let field = |read: fn(&RowData) -> String| {
        let data = data.clone();
        Memo::new(move || data.with(read))
    };
    let flag = |read: fn(&RowData) -> bool| {
        let data = data.clone();
        Memo::new(move || data.with(read))
    };
    let mut trailing: Vec<Item> = Vec::new();
    if row.busy {
        let spinner = kit.spinner();
        let busy = flag(|row| row.busy);
        spinner.visible.bind(move || busy.get());
        trailing.push(spinner);
    }
    for (index, trail) in row.trailing.iter().enumerate() {
        let trail_of = {
            let data = data.clone();
            move || data.with(|row| row.trailing.get(index).cloned())
        };
        let key = row.key.clone();
        let act = act.clone();
        let enabled = {
            let trail_of = trail_of.clone();
            let row_enabled = flag(|row| row.enabled);
            Memo::new(move || {
                row_enabled.get()
                    && match trail_of() {
                        Some(
                            Trail::Button { enabled, .. }
                            | Trail::Icon { enabled, .. }
                            | Trail::Toggle { enabled, .. }
                            | Trail::Slider { enabled, .. }
                            | Trail::Radio { enabled, .. },
                        ) => enabled,
                        _ => true,
                    }
            })
        };
        match trail {
            Trail::Button { id, style, .. } => {
                let id = *id;
                let label = {
                    let trail_of = trail_of.clone();
                    Memo::new(move || match trail_of() {
                        Some(Trail::Button { label, .. }) => label,
                        _ => String::new(),
                    })
                };
                trailing.push(kit.button(
                    label,
                    None,
                    style.button(),
                    enabled,
                    Rc::new(move || act(&key, Act::Button(id))),
                ));
            }
            Trail::Icon { id, name, .. } => {
                let id = *id;
                let icon = {
                    let trail_of = trail_of.clone();
                    Memo::new(move || match trail_of() {
                        Some(Trail::Icon { icon, .. }) => icon.to_owned(),
                        _ => String::new(),
                    })
                };
                trailing.push(kit.icon_button(
                    icon,
                    name,
                    enabled,
                    Rc::new(move || act(&key, Act::Button(id))),
                ));
            }
            Trail::Toggle { id, .. } => {
                let id = *id;
                let on = {
                    let trail_of = trail_of.clone();
                    Memo::new(move || matches!(trail_of(), Some(Trail::Toggle { on: true, .. })))
                };
                trailing.push(kit.toggle(
                    on,
                    enabled,
                    Rc::new(move |on| act(&key, Act::Toggle(id, on))),
                ));
            }
            Trail::Slider { id, max, .. } => {
                let (id, max) = (*id, *max);
                let value = {
                    let trail_of = trail_of.clone();
                    Memo::new(move || match trail_of() {
                        Some(Trail::Slider { percent, .. }) => percent,
                        _ => 0.0,
                    })
                };
                trailing.push(kit.slider(
                    value,
                    NumberParams {
                        min: 0.0,
                        max,
                        step: 1.0,
                        decimals: 0,
                        integer: false,
                        unit: Unit::Percent,
                    },
                    enabled,
                    Rc::new(move |percent| act(&key, Act::Slide(id, percent))),
                ));
            }
            Trail::Radio { id, name, .. } => {
                let id = *id;
                let selected = {
                    let trail_of = trail_of.clone();
                    Memo::new(move || {
                        matches!(trail_of(), Some(Trail::Radio { selected: true, .. }))
                    })
                };
                trailing.push(radio(
                    kit,
                    name,
                    selected,
                    enabled,
                    Rc::new(move || act(&key, Act::Button(id))),
                ));
            }
        }
    }
    let on_click: Option<Rc<dyn Fn()>> = if row.clickable {
        let key = row.key.clone();
        let act = act.clone();
        Some(Rc::new(move || act(&key, Act::Tap)))
    } else {
        None
    };
    kit.list_row(ListRowSpec {
        icon: (!row.icon.is_empty()).then(|| field(|row| row.icon.clone())),
        title: field(|row| row.title.clone()),
        hint: field(|row| row.hint.clone()),
        trailing,
        on_click,
        selected: flag(|row| row.selected),
        enabled: flag(|row| row.enabled),
    })
}

#[cfg(test)]
mod tests;
