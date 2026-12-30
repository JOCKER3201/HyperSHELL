// hyper-shell, no QML counterpart: HyperWM's lists (`aa{sv}`): entries that expand to their fields' controls; add, remove, move (docs/SETTINGS.md section 6.4; kept from the build of 26 December).
//
// Owner: settings-core.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use hypertk::a11y::{Role, States};
use hypertk::dconf::{Variant, VariantType};
use hypertk::text::Elide;
use hypertk::{Item, Memo, Prop, Rectangle, TextInput, VAlign};

use super::parts::{ButtonKind, Parts, clickable};
use super::spin_box::number_box;
use super::text_field::string_of_type;
use super::tuple::{numbers_of, tuple_value};
use super::{Control, ControlContext, NumberParams, Placement, Unit, number_of, number_of_type};
use crate::data::BoundValue;
use crate::data::schema::{FieldInfo, integer_bounds};
use crate::style;
use crate::theme::roles;

/// One entry: its fields in order (values without the `v` box).
pub(crate) type Entry = Vec<(String, Variant)>;

/// The entries of an `aa{sv}` value.
pub(crate) fn entries_of(value: &Variant) -> Vec<Entry> {
    let Variant::Array(_, items) = value else {
        return Vec::new();
    };
    items
        .iter()
        .map(|item| match item {
            Variant::Array(_, fields) => fields
                .iter()
                .filter_map(|field| match field {
                    Variant::DictEntry(name, value) => {
                        let value = value.as_variant().unwrap_or(value).clone();
                        Some((name.as_str()?.to_owned(), value))
                    }
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// Entries as an `aa{sv}` value.
pub(crate) fn list_value(entries: &[Entry]) -> Variant {
    let dict = VariantType::new("a{sv}").expect("a type");
    let entry = VariantType::new("{sv}").expect("a type");
    Variant::Array(
        dict,
        entries
            .iter()
            .map(|fields| {
                Variant::Array(
                    entry.clone(),
                    fields
                        .iter()
                        .map(|(name, value)| {
                            Variant::DictEntry(
                                Box::new(Variant::String(name.clone())),
                                Box::new(Variant::Variant(Box::new(value.clone()))),
                            )
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

/// Which entry a card edits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    /// An entry of the value.
    Stored(usize),
    /// The new entry not yet written (its required fields are not all set).
    Pending,
}

/// A field's widgets in an expanded card (tests).
#[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
#[derive(Clone)]
pub(crate) struct FieldWidgets {
    /// The text field of a string or GVariant-text field.
    pub input: Option<TextInput>,
}

/// A card on screen.
struct Card {
    item: Item,
    target: Target,
    /// The header's remove button (the layout report's `remove<index>` of a stored entry).
    delete: Item,
    fields: RefCell<HashMap<String, FieldWidgets>>,
}

/// The layout report's name of the remove button of stored entry `index`: `remove0`, `remove1`, ... (interned, since
/// a control's parts are named by `&'static str`).
fn remove_part(index: usize) -> &'static str {
    thread_local! {
        static NAMES: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }
    NAMES.with(|names| {
        let mut names = names.borrow_mut();
        while names.len() <= index {
            let name = format!("remove{}", names.len());
            names.push(Box::leak(name.into_boxed_str()));
        }
        names[index]
    })
}

/// What the list's handlers share.
struct State {
    key: BoundValue,
    kit: Parts,
    enabled: Memo<bool>,
    fields: Vec<FieldInfo>,
    summary_field: Option<String>,
    entries: Memo<Vec<Entry>>,
    pending: Prop<Option<Entry>>,
    expanded: Prop<Vec<Target>>,
    cards: RefCell<Vec<Rc<Card>>>,
    list: Item,
    /// The card count the cards were built for.
    built: Cell<Option<(usize, bool)>>,
    this: RefCell<Weak<State>>,
}

impl State {
    /// The entry a target shows (tracked).
    fn entry(&self, target: Target) -> Entry {
        match target {
            Target::Stored(index) => self.entries.get().get(index).cloned().unwrap_or_default(),
            Target::Pending => self.pending.get().unwrap_or_default(),
        }
    }

    /// Writes the entries.
    fn write(&self, entries: &[Entry]) {
        if let Err(error) = self.key.set(list_value(entries)) {
            log::debug!("settings: {}: {error}", self.key.info().key.path());
        }
    }

    /// Sets (`Some`) or removes (`None`) a field of an entry; the pending entry is written once its required fields
    /// are all set.
    fn set_field(&self, target: Target, name: &str, value: Option<Variant>) {
        let apply = |entry: &mut Entry| match (
            entry.iter().position(|(field, _)| field == name),
            value.clone(),
        ) {
            (Some(at), Some(value)) => entry[at].1 = value,
            (Some(at), None) => {
                entry.remove(at);
            }
            (None, Some(value)) => entry.push((name.to_owned(), value)),
            (None, None) => {}
        };
        match target {
            Target::Stored(index) => {
                let mut entries = self.entries.get_untracked();
                if let Some(entry) = entries.get_mut(index) {
                    apply(entry);
                    self.write(&entries);
                }
            }
            Target::Pending => {
                let mut entry = self.pending.get_untracked().unwrap_or_default();
                apply(&mut entry);
                let complete = self
                    .fields
                    .iter()
                    .filter(|field| field.default.is_none())
                    .all(|field| entry.iter().any(|(name, _)| *name == field.name));
                if complete {
                    let mut entries = self.entries.get_untracked();
                    entries.push(entry);
                    self.pending.set(None);
                    self.expanded
                        .update(|expanded| expanded.retain(|t| *t != Target::Pending));
                    self.expanded
                        .update(|expanded| expanded.push(Target::Stored(entries.len() - 1)));
                    self.write(&entries);
                } else {
                    self.pending.set(Some(entry));
                }
            }
        }
    }

    /// The title of an entry: its summary field's value, else `Entry N`.
    fn title(&self, target: Target, entry: &Entry) -> String {
        let summary = self.summary_field.as_ref().and_then(|name| {
            entry
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| {
                    value
                        .as_str()
                        .map_or_else(|| value.print(false), str::to_owned)
                })
        });
        match (summary, target) {
            (Some(text), _) if !text.is_empty() => text,
            (_, Target::Stored(index)) => format!("Entry {}", index + 1),
            (_, Target::Pending) => "New entry".to_owned(),
        }
    }

    /// Builds the cards (once per count of entries and pending entry).
    fn rebuild(self: &Rc<Self>, count: usize, pending: bool) {
        if self.built.get() == Some((count, pending)) {
            return;
        }
        self.built.set(Some((count, pending)));
        for card in self.cards.borrow_mut().drain(..) {
            card.item.destroy();
        }
        let mut targets: Vec<Target> = (0..count).map(Target::Stored).collect();
        if pending {
            targets.push(Target::Pending);
        }
        let gap = self.kit.px(8.0);
        let mut previous: Option<Item> = None;
        for target in targets {
            let card = self.card(target, count);
            self.list.add_child(&card.item);
            {
                let width = self.list.width.clone();
                card.item.width.bind(move || width.get());
            }
            if let Some(previous) = &previous {
                let (y, height, gap) = (previous.y.clone(), previous.height.clone(), gap.clone());
                card.item.y.bind(move || y.get() + height.get() + gap.get());
            }
            previous = Some(card.item.clone());
            self.cards.borrow_mut().push(card);
        }
        match previous {
            Some(last) => {
                let (y, height) = (last.y.clone(), last.height.clone());
                self.list
                    .implicit_height
                    .bind(move || y.get() + height.get());
            }
            None => self.list.implicit_height.set(0.0),
        }
        if pending && let Some(card) = self.cards.borrow().last() {
            let fields = card.fields.borrow();
            if let Some(first) = self
                .fields
                .iter()
                .find(|field| field.default.is_none())
                .and_then(|field| fields.get(&field.name))
                .and_then(|widgets| widgets.input.clone())
            {
                first.force_active_focus();
            }
        }
    }

    /// One card: its header (title, move, delete, expand) and, while expanded, its fields.
    fn card(self: &Rc<Self>, target: Target, count: usize) -> Rc<Card> {
        let kit = &self.kit;
        let item = Rectangle::new();
        kit.bind_color(&item.color, roles::SURFACE_CONTAINER_HIGH, None);
        kit.bind_shape(&item, 12.0);
        let header = Item::new();
        item.add_child(&header);
        kit.bind_px(&header.height, 56.0);
        {
            let width = item.width.clone();
            header.width.bind(move || width.get());
        }
        let expanded = {
            let state = self.expanded.clone();
            Memo::new(move || target == Target::Pending || state.get().contains(&target))
        };
        let title = kit.text(style::BODY_LARGE, roles::ON_SURFACE, "");
        header.add_child(&title);
        title.elide.set(Elide::End);
        title.vertical_alignment.set(VAlign::Center);
        {
            let weak = Rc::downgrade(self);
            title.text.bind(move || match weak.upgrade() {
                Some(state) => {
                    let entry = state.entry(target);
                    state.title(target, &entry)
                }
                None => String::new(),
            });
        }
        let sixteen = kit.px(16.0);
        {
            let sixteen = sixteen.clone();
            title.x.bind(move || sixteen.get());
        }
        {
            let height = header.height.clone();
            title.height.bind(move || height.get());
        }
        let index = match target {
            Target::Stored(index) => Some(index),
            Target::Pending => None,
        };
        let enabled = self.enabled.clone();
        let up_enabled = {
            let enabled = enabled.clone();
            Memo::new(move || enabled.get() && index.is_some_and(|i| i > 0))
        };
        let down_enabled = {
            let enabled = enabled.clone();
            Memo::new(move || enabled.get() && index.is_some_and(|i| i + 1 < count))
        };
        let (up, _, up_click) = kit.icon_button(
            "arrow_upward",
            "Move up",
            roles::ON_SURFACE_VARIANT,
            Some(up_enabled),
        );
        let (down, _, down_click) = kit.icon_button(
            "arrow_downward",
            "Move down",
            roles::ON_SURFACE_VARIANT,
            Some(down_enabled),
        );
        let (delete, _, delete_click) = kit.icon_button(
            "delete",
            "Remove",
            roles::ON_SURFACE_VARIANT,
            Some(enabled.clone()),
        );
        let (expand, chevron, expand_click) = kit.icon_button(
            "expand_more",
            "Show the fields",
            roles::ON_SURFACE_VARIANT,
            None,
        );
        {
            let expanded = expanded.clone();
            chevron.source.bind(move || {
                hypertk::IconSource::Symbol(
                    if expanded.get() {
                        "expand_less"
                    } else {
                        "expand_more"
                    }
                    .to_owned(),
                )
            });
        }
        for (offset, button) in [(4.0f32, &up), (3.0, &down), (2.0, &delete), (1.0, &expand)] {
            header.add_child(button);
            let (width, own) = (header.width.clone(), button.width.clone());
            button.x.bind(move || width.get() - offset * own.get());
            let (height, own) = (header.height.clone(), button.height.clone());
            button
                .y
                .bind(move || ((height.get() - own.get()) / 2.0).round());
        }
        {
            let (width, buttons, sixteen) = (
                header.width.clone(),
                kit.px(4.0 * style::ICON_BUTTON),
                sixteen.clone(),
            );
            title
                .width
                .bind(move || (width.get() - buttons.get() - sixteen.get()).max(0.0));
        }
        let weak = Rc::downgrade(self);
        if let Some(index) = index {
            let swap = move |weak: Weak<State>, other: fn(usize) -> Option<usize>| {
                move |_: &()| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    let mut entries = state.entries.get_untracked();
                    if let Some(other) = other(index)
                        && other < entries.len()
                    {
                        entries.swap(index, other);
                        state.write(&entries);
                    }
                }
            };
            up_click
                .clicked
                .connect(swap(weak.clone(), |i| i.checked_sub(1)))
                .detach();
            down_click
                .clicked
                .connect(swap(weak.clone(), |i| Some(i + 1)))
                .detach();
        }
        {
            let weak = weak.clone();
            delete_click
                .clicked
                .connect(move |()| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    match target {
                        Target::Stored(index) => {
                            let mut entries = state.entries.get_untracked();
                            if index < entries.len() {
                                entries.remove(index);
                                state.expanded.set(Vec::new());
                                state.write(&entries);
                            }
                        }
                        Target::Pending => state.pending.set(None),
                    }
                })
                .detach();
        }
        {
            let weak = weak.clone();
            expand_click
                .clicked
                .connect(move |()| {
                    let Some(state) = weak.upgrade() else {
                        return;
                    };
                    state.expanded.update(|expanded| {
                        match expanded.iter().position(|t| *t == target) {
                            Some(at) => {
                                expanded.remove(at);
                            }
                            None => expanded.push(target),
                        }
                    });
                })
                .detach();
        }
        {
            let expanded = expanded.clone();
            expand.accessible().states.bind(move || {
                if expanded.get() {
                    States(States::EXPANDABLE.0 | States::EXPANDED.0)
                } else {
                    States::EXPANDABLE
                }
            });
        }
        let card = Rc::new(Card {
            item: item.item.clone(),
            target,
            delete: delete.clone(),
            fields: RefCell::new(HashMap::new()),
        });
        // The fields, built at the first expansion.
        let body = Item::new();
        item.add_child(&body);
        {
            let (y, height) = (header.y.clone(), header.height.clone());
            body.y.bind(move || y.get() + height.get());
            let width = item.width.clone();
            body.width.bind(move || width.get());
        }
        {
            let expanded = expanded.clone();
            body.visible.bind(move || expanded.get());
        }
        {
            let (weak, card_weak, body_item, built) = (
                weak.clone(),
                Rc::downgrade(&card),
                body.clone(),
                Rc::new(Cell::new(false)),
            );
            let expanded = expanded.clone();
            item.scope().effect(move || {
                if !expanded.get() || built.get() {
                    return;
                }
                built.set(true);
                if let (Some(state), Some(card)) = (weak.upgrade(), card_weak.upgrade()) {
                    hypertk::untracked(|| state.build_fields(&card, &body_item));
                }
            });
        }
        {
            let (header_height, body_height, expanded, eight) = (
                header.height.clone(),
                body.implicit_height.clone(),
                expanded.clone(),
                kit.px(8.0),
            );
            item.height.bind(move || {
                header_height.get()
                    + if expanded.get() {
                        body_height.get() + eight.get()
                    } else {
                        0.0
                    }
            });
        }
        let accessible = item.accessible();
        accessible.role.set(Role::ListItem);
        {
            let title = title.text.clone();
            accessible.name.bind(move || title.get());
        }
        card
    }

    /// The rows of the fields of an expanded card.
    fn build_fields(self: &Rc<Self>, card: &Rc<Card>, body: &Item) {
        let kit = self.kit.clone();
        let target = card.target;
        let mut previous: Option<Item> = None;
        let gap = kit.px(4.0);
        for field in &self.fields {
            let row = Item::new();
            body.add_child(&row);
            {
                let width = body.width.clone();
                row.width.bind(move || width.get());
            }
            if let Some(previous) = &previous {
                let (y, height, gap) = (previous.y.clone(), previous.height.clone(), gap.clone());
                row.y.bind(move || y.get() + height.get() + gap.get());
            }
            let value = {
                let (weak, name, default) = (
                    Rc::downgrade(self),
                    field.name.clone(),
                    field.default.clone(),
                );
                Memo::new(move || {
                    weak.upgrade()
                        .and_then(|state| {
                            state
                                .entry(target)
                                .into_iter()
                                .find(|(field, _)| *field == name)
                                .map(|(_, value)| value)
                        })
                        .or_else(|| default.clone())
                })
            };
            let present = {
                let (weak, name) = (Rc::downgrade(self), field.name.clone());
                Memo::new(move || {
                    weak.upgrade().is_some_and(|state| {
                        state.entry(target).iter().any(|(field, _)| *field == name)
                    })
                })
            };
            let write: Rc<dyn Fn(Option<Variant>)> = {
                let (weak, name) = (Rc::downgrade(self), field.name.clone());
                Rc::new(move |value| {
                    if let Some(state) = weak.upgrade() {
                        state.set_field(target, &name, value);
                    }
                })
            };
            // The name, required or not, and the description.
            let label = kit.text(
                style::BODY_MEDIUM,
                roles::ON_SURFACE,
                &if field.default.is_none() {
                    format!("{} (required)", field.name)
                } else {
                    field.name.clone()
                },
            );
            row.add_child(&label);
            let sixteen = kit.px(16.0);
            {
                let sixteen = sixteen.clone();
                label.x.bind(move || sixteen.get());
            }
            let description = kit.wrapped(
                style::BODY_SMALL,
                roles::ON_SURFACE_VARIANT,
                &field.description,
            );
            row.add_child(&description);
            {
                let sixteen = sixteen.clone();
                description.x.bind(move || sixteen.get());
                let (y, height) = (label.y.clone(), label.height.clone());
                description.y.bind(move || y.get() + height.get());
            }
            let (reset, _, reset_click) = kit.icon_button(
                "restart_alt",
                "Use the default",
                roles::ON_SURFACE_VARIANT,
                Some(self.enabled.clone()),
            );
            row.add_child(&reset);
            {
                let present = present.clone();
                reset.visible.bind(move || present.get());
            }
            {
                let write = write.clone();
                reset_click.clicked.connect(move |()| write(None)).detach();
            }
            let (control, widgets) = self.field_control(field, value.clone(), write.clone());
            row.add_child(&control);
            // Controls go under the texts at the row's inner width.
            {
                let (y, height, four) = (
                    description.y.clone(),
                    description.height.clone(),
                    kit.px(4.0),
                );
                control.y.bind(move || y.get() + height.get() + four.get());
                let sixteen = sixteen.clone();
                control.x.bind(move || sixteen.get());
                let (width, sixteen, reset_width) =
                    (row.width.clone(), kit.px(16.0), reset.width.clone());
                control
                    .width
                    .bind(move || (width.get() - 2.0 * sixteen.get() - reset_width.get()).max(0.0));
            }
            {
                let (width, own, eight) = (row.width.clone(), reset.width.clone(), kit.px(8.0));
                reset.x.bind(move || width.get() - own.get() - eight.get());
                let (y, height, own) = (
                    control.y.clone(),
                    control.height.clone(),
                    reset.height.clone(),
                );
                reset
                    .y
                    .bind(move || y.get() + (height.get() - own.get()) / 2.0);
            }
            {
                let (width, sixteen, reset_width) =
                    (row.width.clone(), kit.px(16.0), reset.width.clone());
                description
                    .width
                    .bind(move || (width.get() - 2.0 * sixteen.get() - reset_width.get()).max(0.0));
            }
            {
                let (y, height, eight) = (control.y.clone(), control.height.clone(), kit.px(8.0));
                row.implicit_height
                    .bind(move || y.get() + height.get() + eight.get());
            }
            card.fields.borrow_mut().insert(field.name.clone(), widgets);
            previous = Some(row);
        }
        if let Some(last) = previous {
            let (y, height) = (last.y.clone(), last.height.clone());
            body.implicit_height.bind(move || y.get() + height.get());
        }
    }

    /// The control of a field by its type.
    fn field_control(
        &self,
        field: &FieldInfo,
        value: Memo<Option<Variant>>,
        write: Rc<dyn Fn(Option<Variant>)>,
    ) -> (Item, FieldWidgets) {
        let kit = &self.kit;
        let value_type = field.value_type.as_str().to_owned();
        let (min, max) = integer_bounds(&value_type);
        let integer = !(min == 0 && max == 0);
        match value_type.as_str() {
            "(xxxx)" => {
                let holder = Item::new();
                let numbers = {
                    let value = value.clone();
                    Memo::new(move || value.get().map(|v| numbers_of(&v)).unwrap_or_default())
                };
                let types = vec!["x".to_owned(); 4];
                let (_, max) = integer_bounds("x");
                let params = NumberParams {
                    min: 0.0,
                    max: max as f64,
                    step: 1.0,
                    decimals: 0,
                    integer: true,
                    unit: Unit::None,
                };
                for (index, side) in ["Top", "Right", "Bottom", "Left"].iter().enumerate() {
                    let number = {
                        let numbers = numbers.clone();
                        Memo::new(move || numbers.get().get(index).copied().unwrap_or(0.0))
                    };
                    let write = {
                        let (numbers, write, types) =
                            (numbers.clone(), write.clone(), types.clone());
                        Rc::new(move |n: f64| {
                            let mut next = numbers.get_untracked();
                            next.resize(4, 0.0);
                            next[index] = n;
                            write(tuple_value(&types, &next));
                        })
                    };
                    let built = number_box(
                        kit,
                        params.clone(),
                        number,
                        write,
                        self.enabled.clone(),
                        &format!("{} {side}", field.name),
                    );
                    holder.add_child(&built.item);
                    {
                        let (width, gap) = (built.item.width.clone(), kit.px(16.0));
                        built
                            .item
                            .x
                            .bind(move || (index % 2) as f32 * (width.get() + gap.get()));
                        let (height, gap) = (built.item.height.clone(), kit.px(8.0));
                        built
                            .item
                            .y
                            .bind(move || (index / 2) as f32 * (height.get() + gap.get()));
                    }
                    if index == 3 {
                        let (y, height) = (built.item.y.clone(), built.item.height.clone());
                        holder.implicit_height.bind(move || y.get() + height.get());
                    }
                }
                (holder, FieldWidgets { input: None })
            }
            "b" => {
                let checked = {
                    let value = value.clone();
                    Memo::new(move || value.get().and_then(|v| v.as_bool()) == Some(true))
                };
                let holder = Item::new();
                let switch = kit.switch(checked.clone(), self.enabled.clone());
                holder.add_child(&switch);
                {
                    let height = switch.height.clone();
                    holder.implicit_height.bind(move || height.get());
                }
                let interaction = clickable(&switch, Some(self.enabled.clone()));
                {
                    let (checked, write) = (checked.clone(), write.clone());
                    interaction
                        .clicked
                        .connect(move |()| write(Some(Variant::Boolean(!checked.get_untracked()))))
                        .detach();
                }
                switch.accessible().role.set(Role::Switch);
                switch.accessible().name.set(field.name.clone());
                (holder, FieldWidgets { input: None })
            }
            t if integer || t == "d" => {
                let params = if integer {
                    NumberParams {
                        min: min as f64,
                        max: max as f64,
                        step: 1.0,
                        decimals: 0,
                        integer: true,
                        unit: Unit::None,
                    }
                } else {
                    NumberParams {
                        min: f64::MIN,
                        max: f64::MAX,
                        step: 0.1,
                        decimals: 3,
                        integer: false,
                        unit: Unit::None,
                    }
                };
                let number = {
                    let value = value.clone();
                    Memo::new(move || value.get().as_ref().and_then(number_of).unwrap_or(0.0))
                };
                let write = {
                    let (write, value_type) = (write.clone(), value_type.clone());
                    Rc::new(move |n: f64| write(number_of_type(&value_type, n)))
                };
                let built = number_box(
                    kit,
                    params,
                    number,
                    write,
                    self.enabled.clone(),
                    &field.name,
                );
                let input = built.input.clone();
                (built.item, FieldWidgets { input: Some(input) })
            }
            "s" | "o" | "g" => {
                let built = kit.field(false, None);
                let input = built.input.clone();
                {
                    let (value, text, focus) =
                        (value.clone(), input.text.clone(), input.active_focus());
                    built.item.scope().effect(move || {
                        let current = value
                            .get()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default();
                        if !focus.get() {
                            text.set(current);
                        }
                    });
                }
                {
                    let (value, text, write, value_type) = (
                        value.clone(),
                        input.text.clone(),
                        write.clone(),
                        value_type.clone(),
                    );
                    input
                        .editing_finished
                        .connect(move |()| {
                            let typed = text.get_untracked();
                            let current = value
                                .get_untracked()
                                .and_then(|v| v.as_str().map(str::to_owned));
                            if current.as_deref() != Some(typed.as_str()) {
                                write(Some(string_of_type(&value_type, typed)));
                            }
                        })
                        .detach();
                }
                input.accessible().name.set(field.name.clone());
                (built.item.clone(), FieldWidgets { input: Some(input) })
            }
            _ => {
                let error: Prop<bool> = Prop::new(false);
                let failed = error.read_only();
                let built = kit.field(false, Some(failed));
                let input = built.input.clone();
                {
                    let (value, text, focus) =
                        (value.clone(), input.text.clone(), input.active_focus());
                    built.item.scope().effect(move || {
                        let current = value.get().map(|v| v.print(false)).unwrap_or_default();
                        if !focus.get() {
                            text.set(current);
                        }
                    });
                }
                {
                    let (value, text, write, value_type) = (
                        value.clone(),
                        input.text.clone(),
                        write.clone(),
                        field.value_type.clone(),
                    );
                    input
                        .editing_finished
                        .connect(move |()| {
                            let typed = text.get_untracked();
                            match Variant::parse(&typed, Some(&value_type)) {
                                Ok(parsed) if parsed.variant_type() == value_type => {
                                    error.set(false);
                                    if value.get_untracked().as_ref() != Some(&parsed) {
                                        write(Some(parsed));
                                    }
                                }
                                _ => error.set(true),
                            }
                        })
                        .detach();
                }
                input.accessible().name.set(field.name.clone());
                (built.item.clone(), FieldWidgets { input: Some(input) })
            }
        }
    }
}

/// HyperWM's lists (`aa{sv}`): entries that expand to their fields' controls; add, remove, move.
pub struct DictListControl {
    root: Item,
    text: Memo<String>,
    add: Item,
    state: Rc<State>,
}

impl DictListControl {
    /// Builds the control on the context's key.
    pub fn new(
        context: &ControlContext,
        fields: Vec<FieldInfo>,
        summary_field: Option<String>,
    ) -> Rc<DictListControl> {
        let kit = context.parts();
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let list = Item::new();
        root.add_child(&list);
        {
            let width = root.width.clone();
            list.width.bind(move || width.get());
        }
        let entries = {
            let value = context.value.value();
            Memo::new(move || entries_of(&value.get()))
        };
        let state = Rc::new(State {
            key: context.value.clone(),
            kit: kit.clone(),
            enabled: context.enabled.clone(),
            fields,
            summary_field,
            entries: entries.clone(),
            pending: Prop::new(None),
            expanded: Prop::new(Vec::new()),
            cards: RefCell::new(Vec::new()),
            list: list.clone(),
            built: Cell::new(None),
            this: RefCell::new(Weak::new()),
        });
        *state.this.borrow_mut() = Rc::downgrade(&state);
        {
            let weak = Rc::downgrade(&state);
            let (entries, pending) = (entries.clone(), state.pending.clone());
            root.scope().effect(move || {
                let count = entries.get().len();
                let pending = pending.get().is_some();
                if let Some(state) = weak.upgrade() {
                    hypertk::untracked(|| state.rebuild(count, pending));
                }
            });
        }
        let add = kit.button("Add", ButtonKind::Outlined, Some(context.enabled.clone()));
        root.add_child(&add.item);
        {
            let weak = Rc::downgrade(&state);
            add.interaction
                .clicked
                .connect(move |()| {
                    if let Some(state) = weak.upgrade()
                        && state.pending.get_untracked().is_none()
                    {
                        state.pending.set(Some(Vec::new()));
                    }
                })
                .detach();
        }
        {
            let (y, height, gap) = (list.y.clone(), list.implicit_height.clone(), kit.px(8.0));
            add.item.y.bind(move || {
                let height = height.get();
                y.get() + height + if height > 0.0 { gap.get() } else { 0.0 }
            });
            let height = list.implicit_height.clone();
            list.height.bind(move || height.get());
        }
        {
            let (y, height) = (add.item.y.clone(), add.item.height.clone());
            root.implicit_height.bind(move || y.get() + height.get());
        }
        kit.bind_px(&root.implicit_width, 360.0);
        let text = {
            let entries = entries.clone();
            Memo::new(move || match entries.get().len() {
                1 => "1 entry".to_owned(),
                count => format!("{count} entries"),
            })
        };
        let accessible = list.accessible();
        accessible.role.set(Role::List);
        accessible.name.set(context.label.clone());
        Rc::new(DictListControl {
            root,
            text,
            add: add.item.clone(),
            state,
        })
    }

    /// The widgets of a field in card `card` (the pending entry is the last card; tests).
    #[cfg(test)]
    pub(crate) fn field(&self, card: usize, name: &str) -> Option<FieldWidgets> {
        hypertk::settle();
        let cards = self.state.cards.borrow();
        let card = cards.get(card)?;
        card.fields.borrow().get(name).cloned()
    }
}

impl Control for DictListControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    /// `add`, then the remove button of every stored entry (`remove0`, `remove1`, ...).
    fn parts(&self) -> Vec<(&'static str, Item)> {
        let mut parts = vec![("add", self.add.clone())];
        for card in self.state.cards.borrow().iter() {
            if let Target::Stored(index) = card.target {
                parts.push((remove_part(index), card.delete.clone()));
            }
        }
        parts
    }
}
