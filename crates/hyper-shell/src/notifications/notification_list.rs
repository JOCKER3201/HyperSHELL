// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationList.qml
// See LICENSES/Apache-2.0.txt.
//
// The list as Android's notification shade lists it (AOSP SystemUI, as the QML file says).
//
// PORT: the `Repeater` over a `ScriptModel` with `objectProp: "key"` keeps one slot per row key (a slot whose key
// stays keeps its delegate and gets the new row and index, as the ScriptModel's delegate gets its new `modelData`);
// the slots are the column's children between the empty view and the end. A row's type never changes for its key
// (`e|`, `h|`, `c|`, `m|`), so a slot makes its row's component once (the `Loader`). `notificationModel.js`'s
// `buildRows` works on the groups' plain data; its rows are mapped back to the store's objects.
//
// Owner: p2-notifications.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use hyper_shell_logic::notifications::notification_model::{
    self as model, Group, GroupState, RowType, Section,
};
use hypertk::anim::Easing;
use hypertk::core::geom::Color;
use hypertk::input::DeviceSet;
use hypertk::{
    Anim, Animation, Column, HoverHandler, Item, Memo, Prop, PropertyAnimation, Rectangle,
    TapHandler, Text,
};

use crate::context::{Shell, ShellContext};
use crate::core::screen_profile::ScreenProfile;
use crate::core::theme::Theme;
use crate::notifications::notification_card::NotificationCard;
use crate::notifications::notification_entry::NotificationEntry;
use crate::notifications::notification_group::NotificationGroup;
use crate::notifications::notification_group_header::NotificationGroupHeader;
use crate::notifications::notification_store::NotificationStore;
use crate::notifications::swipe_row::SwipeRow;
use crate::widgets::icon::{self, CallLater, Icon};

/// A row of the list (`{ key, type, section, group, entry }`) with the store's objects.
#[derive(Clone, Debug)]
pub(crate) struct ListRow {
    pub(crate) key: String,
    pub(crate) row_type: RowType,
    pub(crate) section: Section,
    pub(crate) group: Rc<NotificationGroup>,
    pub(crate) entry: Option<Rc<NotificationEntry>>,
}

impl PartialEq for ListRow {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.row_type == other.row_type
            && self.section == other.section
            && Rc::ptr_eq(&self.group, &other.group)
            && match (&self.entry, &other.entry) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// `Model.buildRows(groups, openGroups)` over the store's groups.
pub(crate) fn build_rows(
    groups: &[Rc<NotificationGroup>],
    open_groups: &HashMap<String, GroupState>,
) -> Vec<ListRow> {
    let mut entries_by_id: HashMap<i64, Rc<NotificationEntry>> = HashMap::new();
    let plain: Vec<Group> = groups
        .iter()
        .map(|group| {
            let entries = group.entries.get();
            for entry in &entries {
                entries_by_id.insert(i64::from(entry.id), entry.clone());
            }
            Group {
                key: group.key.clone(),
                section: if group.section.get() == "silent" {
                    Section::Silent
                } else {
                    Section::Alerting
                },
                app_key: group.app_key.get(),
                entries: entries.iter().map(|entry| entry.to_model()).collect(),
                time: group.time.get(),
                critical: group.critical.get(),
            }
        })
        .collect();
    let objects: HashMap<&str, &Rc<NotificationGroup>> = groups
        .iter()
        .map(|group| (group.key.as_str(), group))
        .collect();
    model::build_rows(&plain, open_groups)
        .into_iter()
        .filter_map(|row| {
            Some(ListRow {
                key: row.key,
                row_type: row.row_type,
                section: row.section,
                group: (*objects.get(row.group.key.as_str())?).clone(),
                entry: match row.entry {
                    Some(entry) => Some(entries_by_id.get(&entry.id)?.clone()),
                    None => None,
                },
            })
        })
        .collect()
}

/// The notifications of the shade, as Android lists them: grouped by app, alerting first, then "Silent"; "Clear all"
/// ends the list; with none, "No notifications". As wide as its parent and as tall as its rows (`implicit_height`):
/// the shade's NotificationsArea scrolls it.
pub struct NotificationList {
    pub item: Item,
    /// `profile`.
    pub profile: Rc<ScreenProfile>,
    /// `touchFirst`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub touch_first: Memo<bool>,
    /// `openGroups`: group key → expanded or all.
    pub open_groups: Prop<HashMap<String, GroupState>>,
    /// `populated`: rows that come after the first fill grow in.
    pub populated: Prop<bool>,
    /// `gap`.
    pub gap: Memo<f64>,
    shell: Weak<ShellContext>,
    store: Rc<NotificationStore>,
    /// `rows`.
    rows: Memo<Vec<ListRow>>,
    /// `column`.
    column: Column,
    /// The end of the list ("Clear all").
    end: Item,
    /// The slots, in the rows' order.
    slots: RefCell<Vec<Rc<Slot>>>,
    /// Elements and handlers kept with the list.
    _parts: Vec<Box<dyn std::any::Any>>,
    populate: CallLater,
}

/// What a slot shows (the Loader's component).
enum SlotView {
    Card(Rc<NotificationCard>),
    Header(Rc<NotificationGroupHeader>),
    More(
        Rc<SwipeRow>,
        #[cfg_attr(
            not(test),
            allow(dead_code, reason = "kept with the item; the tests read it")
        )]
        Text,
    ),
}

impl SlotView {
    fn row(&self) -> &Rc<SwipeRow> {
        match self {
            SlotView::Card(card) => &card.row,
            SlotView::Header(header) => &header.row,
            SlotView::More(row, _) => row,
        }
    }
}

/// One delegate of the Repeater (`slot`).
struct Slot {
    key: String,
    item: Column,
    /// `modelData`.
    data: Prop<ListRow>,
    /// `index`.
    index: Prop<usize>,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "kept with the item; the tests read it")
    )]
    view: SlotView,
    /// `appear`: a row that comes after the first fill grows in.
    _appear: PropertyAnimation<f64>,
    /// The silent section's header and its parts.
    _silent: Vec<Box<dyn std::any::Any>>,
}

impl NotificationList {
    /// The list for a screen's shade (`properties: {profile}`).
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<NotificationList> {
        let theme = shell.theme.clone();
        let store = shell.notification_store();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let item = Item::new();
        item.set_debug_name("NotificationList");
        let touch_first = {
            let touch_first = profile.touch_first.clone();
            Memo::new(move || touch_first.get())
        };
        let open_groups: Prop<HashMap<String, GroupState>> = Prop::new(HashMap::new());
        let populated = Prop::new(false);
        let rows = {
            let (groups, open_groups) = (store.groups.clone(), open_groups.clone());
            Memo::new(move || {
                let groups = groups.get();
                open_groups.with(|open| build_rows(&groups, open))
            })
        };
        let gap = {
            let dp = dp.clone();
            Memo::new(move || dp(2.0))
        };
        {
            let dp = dp.clone();
            item.implicit_width.bind(move || dp(412.0) as f32);
        }
        // width: parent ? parent.width : implicitWidth.
        {
            let (this, implicit) = (item.downgrade(), item.implicit_width.clone());
            item.width.bind(move || {
                this.upgrade()
                    .and_then(|item| item.parent())
                    .map_or_else(|| implicit.get(), |parent| parent.width.get())
            });
        }
        let column = Column::new();
        {
            let width = item.width.clone();
            column.width.bind(move || width.get());
        }
        {
            let height = column.implicit_height.clone();
            item.implicit_height.bind(move || height.get());
        }
        item.add_child(&column);
        let mut parts: Vec<Box<dyn std::any::Any>> = Vec::new();

        // Nothing to show.
        let empty = Item::new();
        {
            let count = store.count.clone();
            empty.visible.bind(move || count.get() == 0);
        }
        {
            let width = column.width.clone();
            empty.width.bind(move || width.get());
        }
        {
            let (visible, dp) = (empty.visible.clone(), dp.clone());
            empty.height.bind(move || {
                if visible.get() {
                    dp(160.0).max(0.0) as f32
                } else {
                    0.0
                }
            });
        }
        column.add_child(&empty);
        // `Column { anchors.centerIn: parent; spacing: dp(8) }` with both children centred horizontally, laid out here:
        // HyperTK's `Column` sets its children's `x`, which would replace their centring anchors.
        let empty_column = Item::new();
        empty.add_child(&empty_column);
        empty_column.anchors().center_in(Some(&empty));
        let empty_icon = Icon::new(shell);
        empty_icon.name.set("notifications_off".to_owned());
        {
            let dp = dp.clone();
            empty_icon.size.bind(move || dp(40.0));
        }
        {
            let theme = theme.clone();
            empty_icon
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        empty_icon.item.opacity.set(0.7);
        empty_column.add_child(&empty_icon.item);
        let empty_text = icon::text(shell);
        empty_text.text.set("No notifications".to_owned());
        {
            let theme = theme.clone();
            empty_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let dp = dp.clone();
            empty_text
                .font_size
                .bind(move || icon::pixel_size(dp(14.0)));
        }
        empty_column.add_child(&empty_text);
        empty_icon
            .item
            .anchors()
            .horizontal_center(Some(empty_column.horizontal_center()));
        empty_text
            .anchors()
            .horizontal_center(Some(empty_column.horizontal_center()));
        {
            let (icon_height, dp) = (empty_icon.item.height.clone(), dp.clone());
            empty_text
                .y
                .bind(move || icon_height.get() + dp(8.0) as f32);
        }
        {
            let (icon_width, text_width) =
                (empty_icon.item.width.clone(), empty_text.width.clone());
            empty_column
                .implicit_width
                .bind(move || icon_width.get().max(text_width.get()));
        }
        {
            let (y, text_height) = (empty_text.y.clone(), empty_text.height.clone());
            empty_column
                .implicit_height
                .bind(move || y.get() + text_height.get());
        }
        parts.push(Box::new(empty_icon));
        parts.push(Box::new(empty_text));
        parts.push(Box::new(empty_column));
        parts.push(Box::new(empty));

        // The end of the list.
        let end = Item::new();
        {
            let count = store.count.clone();
            end.visible.bind(move || count.get() > 0);
        }
        {
            let width = column.width.clone();
            end.width.bind(move || width.get());
        }
        {
            let (visible, dp) = (end.visible.clone(), dp.clone());
            end.height
                .bind(move || if visible.get() { dp(64.0) as f32 } else { 0.0 });
        }
        column.add_child(&end);
        let clear = Rectangle::new();
        end.add_child(&clear);
        clear.anchors().right(Some(end.right()));
        {
            let dp = dp.clone();
            clear.anchors().right_margin.bind(move || dp(16.0) as f32);
        }
        clear.anchors().vertical_center(Some(end.vertical_center()));
        let clear_text = icon::text(shell);
        clear_text.text.set("Clear all".to_owned());
        {
            let theme = theme.clone();
            clear_text.color.bind(move || theme.surface_text.get());
        }
        {
            let dp = dp.clone();
            clear_text
                .font_size
                .bind(move || icon::pixel_size(dp(14.0)));
        }
        clear_text.font_weight.set(icon::MEDIUM);
        clear.add_child(&clear_text);
        clear_text.anchors().center_in(Some(&clear.item));
        {
            let (implicit, dp) = (clear_text.implicit_width.clone(), dp.clone());
            clear.width.bind(move || implicit.get() + dp(40.0) as f32);
        }
        {
            let (touch_first, dp) = (touch_first.clone(), dp.clone());
            clear
                .height
                .bind(move || dp(if touch_first.get() { 48.0 } else { 40.0 }) as f32);
        }
        {
            let (height, profile) = (clear.height.clone(), profile.clone());
            clear
                .radius
                .bind(move || profile.pill(f64::from(height.get())) as f32);
        }
        let clear_hover = HoverHandler::new(&clear);
        clear_hover.accepted_devices.set(DeviceSet::POINTER);
        let clear_tap = TapHandler::new(&clear);
        {
            let (theme, pressed, hovered) = (
                theme.clone(),
                clear_tap.pressed.clone(),
                clear_hover.hovered.clone(),
            );
            clear.color.bind(move || {
                if pressed.get() {
                    theme.surface_container_highest.get()
                } else if hovered.get() {
                    theme.surface_container_high.get()
                } else {
                    theme.surface_container_low.get()
                }
            });
        }
        {
            let store = Rc::downgrade(&store);
            clear_tap
                .tapped
                .connect(move |_| {
                    if let Some(store) = store.upgrade() {
                        store.dismiss_all();
                    }
                })
                .detach();
        }
        parts.push(Box::new(clear_text));
        parts.push(Box::new(clear_hover));
        parts.push(Box::new(clear_tap));
        parts.push(Box::new(clear));

        let list = Rc::new(NotificationList {
            item,
            profile,
            touch_first,
            open_groups,
            populated,
            gap,
            shell: Rc::downgrade(shell),
            store,
            rows,
            column,
            end,
            slots: RefCell::new(Vec::new()),
            _parts: parts,
            populate: CallLater::new(),
        });
        list.connect();
        list
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.item.scope().add(self.rows.on_change({
            let weak = weak.clone();
            move |rows| {
                if let Some(list) = weak.upgrade() {
                    list.reconcile(rows);
                }
            }
        }));
        self.reconcile(&self.rows.get_untracked());
        // Component.onCompleted: Qt.callLater(() => populated = true).
        self.populate.call(move || {
            if let Some(list) = weak.upgrade() {
                list.populated.set(true);
            }
        });
    }

    /// `setMode(key, mode)`: `None` closes the group.
    pub fn set_mode(&self, key: &str, mode: Option<GroupState>) {
        let mut next = self.open_groups.get_untracked();
        match mode {
            Some(mode) => {
                next.insert(key.to_owned(), mode);
            }
            None => {
                next.remove(key);
            }
        }
        self.open_groups.set(next);
    }

    /// The Repeater's update: slots whose key stays keep their delegates and get their new row and index; new keys get
    /// new slots; the others go.
    fn reconcile(self: &Rc<Self>, rows: &[ListRow]) {
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let mut old: HashMap<String, Rc<Slot>> = self
            .slots
            .borrow_mut()
            .drain(..)
            .map(|slot| (slot.key.clone(), slot))
            .collect();
        let mut slots = Vec::with_capacity(rows.len());
        for (index, row) in rows.iter().enumerate() {
            let slot = match old.remove(&row.key) {
                Some(slot) => {
                    slot.data.set(row.clone());
                    slot.index.set(index);
                    slot
                }
                None => self.make_slot(&shell, row.clone(), index),
            };
            slots.push(slot);
        }
        for (_, slot) in old {
            slot.item.destroy();
        }
        // The column's children: the empty view, the slots in order, the end.
        for slot in &slots {
            self.column.remove_child(&slot.item);
        }
        self.column.remove_child(&self.end);
        for slot in &slots {
            self.column.add_child(&slot.item);
        }
        self.column.add_child(&self.end);
        *self.slots.borrow_mut() = slots;
    }

    /// A delegate: the silent section's header, the row's component, the gap below it.
    fn make_slot(self: &Rc<Self>, shell: &Shell, row: ListRow, index: usize) -> Rc<Slot> {
        let theme = shell.theme.clone();
        let profile = self.profile.clone();
        let dp = {
            let profile = profile.clone();
            move |value: f64| profile.dp(value)
        };
        let key = row.key.clone();
        let row_type = row.row_type;
        let data = Prop::new(row);
        let index = Prop::new(index);
        let item = Column::new();
        {
            let width = self.column.width.clone();
            item.width.bind(move || width.get());
        }
        // previous, next, firstInSection, lastInSection.
        let first_in_section = {
            let (rows, index, data) = (self.rows.clone(), index.clone(), data.clone());
            Memo::new(move || {
                let index = index.get();
                let section = data.with(|row| row.section);
                rows.with(|rows| {
                    index == 0
                        || rows
                            .get(index - 1)
                            .is_none_or(|previous| previous.section != section)
                })
            })
        };
        let last_in_section = {
            let (rows, index, data) = (self.rows.clone(), index.clone(), data.clone());
            Memo::new(move || {
                let index = index.get();
                let section = data.with(|row| row.section);
                rows.with(|rows| {
                    rows.get(index + 1)
                        .is_none_or(|next| next.section != section)
                })
            })
        };
        let outer = {
            let profile = profile.clone();
            Memo::new(move || profile.surface_radius(28.0))
        };
        let inner = {
            let (profile, outer) = (profile.clone(), outer.clone());
            Memo::new(move || outer.get().min(profile.dp(4.0)))
        };

        // The silent section's header: its name, and a button that clears it.
        let silent = Item::new();
        {
            let (first, data) = (first_in_section.clone(), data.clone());
            silent
                .visible
                .bind(move || first.get() && data.with(|row| row.section == Section::Silent));
        }
        {
            let width = item.width.clone();
            silent.width.bind(move || width.get());
        }
        {
            let (visible, dp) = (silent.visible.clone(), dp.clone());
            silent
                .height
                .bind(move || if visible.get() { dp(48.0) as f32 } else { 0.0 });
        }
        item.add_child(&silent);
        let silent_text = icon::text(shell);
        silent.add_child(&silent_text);
        {
            let dp = dp.clone();
            silent_text.x.bind(move || dp(16.0) as f32);
        }
        silent_text
            .anchors()
            .vertical_center(Some(silent.vertical_center()));
        silent_text.text.set("Silent".to_owned());
        {
            let theme = theme.clone();
            silent_text
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        {
            let dp = dp.clone();
            silent_text
                .font_size
                .bind(move || icon::pixel_size(dp(14.0)));
        }
        silent_text.font_weight.set(icon::MEDIUM);
        let silent_button = Rectangle::new();
        silent.add_child(&silent_button);
        silent_button.anchors().right(Some(silent.right()));
        {
            let dp = dp.clone();
            silent_button
                .anchors()
                .right_margin
                .bind(move || dp(8.0) as f32);
        }
        silent_button
            .anchors()
            .vertical_center(Some(silent.vertical_center()));
        {
            let dp = dp.clone();
            silent_button.width.bind(move || dp(40.0) as f32);
        }
        {
            let width = silent_button.width.clone();
            silent_button.height.bind(move || width.get());
        }
        {
            let width = silent_button.width.clone();
            silent_button.radius.bind(move || width.get() / 2.0);
        }
        let silent_hover = HoverHandler::new(&silent_button);
        silent_hover.accepted_devices.set(DeviceSet::POINTER);
        let silent_tap = TapHandler::new(&silent_button);
        {
            let (theme, pressed, hovered) = (
                theme.clone(),
                silent_tap.pressed.clone(),
                silent_hover.hovered.clone(),
            );
            silent_button.color.bind(move || {
                if pressed.get() {
                    Theme::with_alpha(theme.surface_text.get(), 0.12)
                } else if hovered.get() {
                    Theme::with_alpha(theme.surface_text.get(), 0.08)
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        {
            let store = Rc::downgrade(&self.store);
            silent_tap
                .tapped
                .connect(move |_| {
                    if let Some(store) = store.upgrade() {
                        store.dismiss_section("silent");
                    }
                })
                .detach();
        }
        let silent_icon = Icon::new(shell);
        silent_icon.name.set("clear_all".to_owned());
        {
            let dp = dp.clone();
            silent_icon.size.bind(move || dp(22.0));
        }
        {
            let theme = theme.clone();
            silent_icon
                .color
                .bind(move || theme.surface_variant_text.get());
        }
        silent_button.add_child(&silent_icon.item);
        silent_icon
            .item
            .anchors()
            .center_in(Some(&silent_button.item));

        // The Loader: the row's component.
        let view = match row_type {
            RowType::Header => {
                let header = NotificationGroupHeader::new(shell, profile.clone());
                {
                    let data = data.clone();
                    header
                        .group
                        .bind(move || Some(data.with(|row| row.group.clone())));
                }
                {
                    let (open_groups, data) = (self.open_groups.clone(), data.clone());
                    header.expanded.bind(move || {
                        let key = data.with(|row| row.group.key.clone());
                        open_groups.with(|open| open.contains_key(&key))
                    });
                }
                {
                    let (first, outer, inner) =
                        (first_in_section.clone(), outer.clone(), inner.clone());
                    header.row.top_radius.bind(move || {
                        if first.get() {
                            outer.get()
                        } else {
                            inner.get()
                        }
                    });
                }
                {
                    let inner = inner.clone();
                    header.row.bottom_radius.bind(move || inner.get());
                }
                {
                    let (list, header_weak) = (Rc::downgrade(self), Rc::downgrade(&header));
                    header
                        .toggled
                        .connect(move |_| {
                            if let (Some(list), Some(header)) =
                                (list.upgrade(), header_weak.upgrade())
                                && let Some(group) = header.group.get_untracked()
                            {
                                let mode = if header.expanded.get_untracked() {
                                    None
                                } else {
                                    Some(GroupState::Expanded)
                                };
                                list.set_mode(&group.key, mode);
                            }
                        })
                        .detach();
                }
                SlotView::Header(header)
            }
            RowType::More => {
                let more = SwipeRow::new(shell, profile.clone());
                {
                    let dp = dp.clone();
                    more.content_height.bind(move || dp(48.0));
                }
                {
                    let inner = inner.clone();
                    more.top_radius.bind(move || inner.get());
                }
                {
                    let (last, outer, inner) =
                        (last_in_section.clone(), outer.clone(), inner.clone());
                    more.bottom_radius.bind(
                        move || {
                            if last.get() { outer.get() } else { inner.get() }
                        },
                    );
                }
                more.dismiss_button.set(false);
                {
                    let (list, data) = (Rc::downgrade(self), data.clone());
                    more.tapped
                        .connect(move |_| {
                            if let Some(list) = list.upgrade() {
                                let key = data.with(|row| row.group.key.clone());
                                list.set_mode(&key, Some(GroupState::All));
                            }
                        })
                        .detach();
                }
                let text = icon::text(shell);
                more.content.add_child(&text);
                text.anchors().center_in(Some(&more.content));
                {
                    let data = data.clone();
                    text.text.bind(move || {
                        format!(
                            "Show all {}",
                            data.with(|row| row.group.clone()).count.get()
                        )
                    });
                }
                {
                    let theme = theme.clone();
                    text.color.bind(move || theme.primary.get());
                }
                {
                    let dp = dp.clone();
                    text.font_size.bind(move || icon::pixel_size(dp(14.0)));
                }
                text.font_weight.set(icon::MEDIUM);
                SlotView::More(more, text)
            }
            RowType::Entry | RowType::Child => {
                let card = NotificationCard::new(shell, profile.clone());
                {
                    let data = data.clone();
                    card.entry.bind(move || data.with(|row| row.entry.clone()));
                }
                {
                    let data = data.clone();
                    card.grouped
                        .bind(move || data.with(|row| row.row_type == RowType::Child));
                }
                {
                    let (data, first, outer, inner) = (
                        data.clone(),
                        first_in_section.clone(),
                        outer.clone(),
                        inner.clone(),
                    );
                    card.row.top_radius.bind(move || {
                        if data.with(|row| row.row_type == RowType::Child) {
                            inner.get()
                        } else if first.get() {
                            outer.get()
                        } else {
                            inner.get()
                        }
                    });
                }
                {
                    let (last, outer, inner) =
                        (last_in_section.clone(), outer.clone(), inner.clone());
                    card.row
                        .bottom_radius
                        .bind(move || if last.get() { outer.get() } else { inner.get() });
                }
                SlotView::Card(card)
            }
        };
        let row_item = view.row().item.clone();
        {
            let width = item.width.clone();
            row_item.width.bind(move || width.get());
        }
        item.add_child(&row_item);
        let appear = PropertyAnimation::new(
            &view.row().openness,
            Anim::duration_ms(220).easing(Easing::OutCubic),
        );
        appear.set_to(1.0);
        // onLoaded: rows that come after the first fill grow in.
        if self.populated.get_untracked() {
            view.row().openness.set(0.0);
            appear.start();
        }

        // The 2 dp between rows.
        let gap_item = Item::new();
        {
            let width = item.width.clone();
            gap_item.width.bind(move || width.get());
        }
        {
            let (last, gap, dp) = (last_in_section, self.gap.clone(), dp);
            gap_item.height.bind(move || {
                if last.get() {
                    dp(16.0) as f32
                } else {
                    gap.get() as f32
                }
            });
        }
        item.add_child(&gap_item);

        Rc::new(Slot {
            key,
            item,
            data,
            index,
            view,
            _appear: appear,
            _silent: vec![
                Box::new(silent),
                Box::new(silent_text),
                Box::new(silent_button),
                Box::new(silent_hover),
                Box::new(silent_tap),
                Box::new(silent_icon),
                Box::new(gap_item),
                Box::new(first_in_section),
                Box::new(outer),
            ],
        })
    }

    /// The rows' keys in order (tests).
    #[cfg(test)]
    pub(crate) fn row_keys(&self) -> Vec<String> {
        self.slots
            .borrow()
            .iter()
            .map(|slot| slot.key.clone())
            .collect()
    }

    /// The card of a row (tests).
    #[cfg(test)]
    pub(crate) fn card_of(&self, key: &str) -> Option<Rc<NotificationCard>> {
        self.slots
            .borrow()
            .iter()
            .find(|slot| slot.key == key)
            .and_then(|slot| match &slot.view {
                SlotView::Card(card) => Some(card.clone()),
                _ => None,
            })
    }

    /// The header of a row (tests).
    #[cfg(test)]
    pub(crate) fn header_of(&self, key: &str) -> Option<Rc<NotificationGroupHeader>> {
        self.slots
            .borrow()
            .iter()
            .find(|slot| slot.key == key)
            .and_then(|slot| match &slot.view {
                SlotView::Header(header) => Some(header.clone()),
                _ => None,
            })
    }

    /// The "Show all" row of a group (tests).
    #[cfg(test)]
    pub(crate) fn more_of(&self, key: &str) -> Option<(Rc<SwipeRow>, String)> {
        self.slots
            .borrow()
            .iter()
            .find(|slot| slot.key == key)
            .and_then(|slot| match &slot.view {
                SlotView::More(row, text) => Some((row.clone(), text.text.get())),
                _ => None,
            })
    }

    /// The slot item of a row and whether its silent header shows (tests).
    #[cfg(test)]
    pub(crate) fn slot_item(&self, key: &str) -> Option<(Item, bool)> {
        self.slots
            .borrow()
            .iter()
            .find(|slot| slot.key == key)
            .map(|slot| {
                (
                    slot.item.item.clone(),
                    slot.item
                        .children()
                        .first()
                        .is_some_and(|silent| silent.visible.get()),
                )
            })
    }

    /// The end of the list and the empty view (tests).
    #[cfg(test)]
    pub(crate) fn ends(&self) -> (Item, Item) {
        (self.column.children()[0].clone(), self.end.clone())
    }

    /// Whether a slot's appearance animation runs (tests).
    #[cfg(test)]
    pub(crate) fn appearing(&self, key: &str) -> bool {
        self.slots
            .borrow()
            .iter()
            .find(|slot| slot.key == key)
            .is_some_and(|slot| slot._appear.running().get())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::notifications::notification_store::set_clock;
    use crate::notifications::notification_store::testing::{T0, arrive, source};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        list: Rc<NotificationList>,
    }

    fn fixture() -> Fixture {
        set_clock(T0);
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(r#"{"pointer": true}"#.into()),
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let holder = Item::new();
        holder.width.set(412.0);
        window.content_item().add_child(&holder);
        let list = NotificationList::new(&shell, profile.clone());
        holder.add_child(&list.item);
        window.frame(ms(0));
        // Qt.callLater's turn: the list counts as filled.
        hypertk::core::EventLoop::current()
            .expect("the window's loop")
            .dispatch(Some(ms(1)))
            .expect("dispatch");
        Fixture {
            shell,
            profile,
            window,
            list,
        }
    }

    fn at(
        f: &Fixture,
        id: u32,
        app: &str,
        urgency: i32,
        time: f64,
    ) -> Rc<crate::services::notifications::NotificationSource> {
        set_clock(T0 + time);
        let source = source(id, app, urgency);
        arrive(&f.shell, &source);
        source
    }

    #[test]
    fn nothing_to_show() {
        let f = fixture();
        assert_eq!(f.list.item.width.get(), 412.0, "as wide as its parent");
        let (empty, end) = f.list.ends();
        assert!(empty.visible.get());
        assert_eq!(empty.height.get(), f.profile.dp(160.0) as f32);
        assert!(!end.visible.get());
        assert_eq!(
            f.list.item.implicit_height.get(),
            f.profile.dp(160.0) as f32
        );
        assert!(f.list.row_keys().is_empty());
    }

    #[test]
    fn rows_groups_and_sections() {
        let f = fixture();
        // The model's data: Mail 10, Chat 20, Mail 30, Mail (low) 40.
        at(&f, 1, "Mail", 1, 10.0);
        at(&f, 2, "Chat", 1, 20.0);
        at(&f, 3, "Mail", 1, 30.0);
        at(&f, 4, "Mail", 0, 40.0);
        assert_eq!(
            f.list.row_keys(),
            ["h|alerting|mail", "c|3", "c|1", "e|2", "e|4"]
        );
        let (empty, end) = f.list.ends();
        assert!(!empty.visible.get());
        assert!(end.visible.get());
        // Corners: the first row of a section and its last 28 dp, the ones between 4 dp; children 4 dp on top.
        let (outer, inner) = (f.profile.dp(28.0), f.profile.dp(4.0));
        let header = f.list.header_of("h|alerting|mail").unwrap();
        assert_eq!(
            (header.row.top_radius.get(), header.row.bottom_radius.get()),
            (outer, inner)
        );
        assert_eq!(header.lines().1, "2 notifications");
        let child = f.list.card_of("c|1").unwrap();
        assert!(child.grouped.get());
        assert_eq!(
            (child.row.top_radius.get(), child.row.bottom_radius.get()),
            (inner, inner)
        );
        let chat = f.list.card_of("e|2").unwrap();
        assert!(!chat.grouped.get());
        assert_eq!(
            (chat.row.top_radius.get(), chat.row.bottom_radius.get()),
            (inner, outer)
        );
        let silent = f.list.card_of("e|4").unwrap();
        assert_eq!(
            (silent.row.top_radius.get(), silent.row.bottom_radius.get()),
            (outer, outer)
        );
        // The silent section's header shows above its first row only.
        assert_eq!(
            f.list.slot_item("e|4").map(|(_, header)| header),
            Some(true)
        );
        assert_eq!(
            f.list.slot_item("e|2").map(|(_, header)| header),
            Some(false)
        );
        // A slot keeps its delegate while its key stays; new rows grow in once the list was filled.
        assert!(f.list.populated.get());
        f.window.frames(ms(100), ms(500), ms(16));
        assert!(!f.list.appearing("c|1"));
        at(&f, 5, "Chat", 1, 50.0);
        assert_eq!(
            f.list.row_keys(),
            [
                "h|alerting|chat",
                "c|5",
                "c|2",
                "h|alerting|mail",
                "c|3",
                "c|1",
                "e|4"
            ]
        );
        assert!(Rc::ptr_eq(&f.list.card_of("c|1").unwrap(), &child));
        assert!(f.list.appearing("c|5"));
        assert!(!f.list.appearing("c|1"));
    }

    #[test]
    fn expanding_a_group_and_show_all() {
        let f = fixture();
        for id in 1..=10 {
            at(&f, id, "Mail", 1, f64::from(id));
        }
        assert_eq!(f.list.row_keys(), ["h|alerting|mail", "c|10", "c|9"]);
        f.list
            .header_of("h|alerting|mail")
            .unwrap()
            .toggled
            .emit(());
        assert_eq!(
            f.list.open_groups.get().get("alerting|mail"),
            Some(&GroupState::Expanded)
        );
        let keys = f.list.row_keys();
        assert_eq!(keys.len(), 1 + 8 + 1);
        assert_eq!(keys.last().unwrap(), "m|alerting|mail");
        let header = f.list.header_of("h|alerting|mail").unwrap();
        assert!(header.expanded.get());
        let (more, text) = f.list.more_of("m|alerting|mail").unwrap();
        assert_eq!(text, "Show all 10");
        assert!(!more.dismiss_button.get());
        assert_eq!(more.content_height.get(), f.profile.dp(48.0));
        more.tapped.emit((10.0, 10.0));
        assert_eq!(f.list.row_keys().len(), 1 + 10);
        // Collapsing: back to two.
        header.toggled.emit(());
        assert!(f.list.open_groups.get().is_empty());
        assert_eq!(f.list.row_keys().len(), 3);
    }

    #[test]
    fn clear_all_and_clear_silent() {
        let f = fixture();
        let mail = at(&f, 1, "Mail", 1, 10.0);
        let quiet = at(&f, 2, "Updates", 0, 20.0);
        f.window.frames(ms(100), ms(600), ms(16));
        // "Clear all" at the end, 16 dp from the right.
        let (_, end) = f.list.ends();
        let bounds = end.window_bounds();
        let point = Point::new(
            bounds.x + bounds.width - f.profile.dp(16.0) as f32 - 10.0,
            bounds.y + bounds.height / 2.0,
        );
        f.window
            .mouse(MotionAction::Down, Button::Primary, point, ms(1000));
        f.window
            .mouse(MotionAction::Up, Button::Primary, point, ms(1050));
        assert_eq!(mail.recorded(), ["dismiss"]);
        assert_eq!(quiet.recorded(), ["dismiss"]);
        // The silent header's button, 8 dp from the right of its row.
        let (slot, header_shown) = f.list.slot_item("e|2").unwrap();
        assert!(header_shown);
        let bounds = slot.window_bounds();
        let point = Point::new(
            bounds.x + bounds.width - f.profile.dp(8.0) as f32 - f.profile.dp(20.0) as f32,
            bounds.y + f.profile.dp(24.0) as f32,
        );
        f.window
            .mouse(MotionAction::Down, Button::Primary, point, ms(2000));
        f.window
            .mouse(MotionAction::Up, Button::Primary, point, ms(2050));
        assert_eq!(quiet.recorded(), ["dismiss"]);
        assert!(mail.recorded().is_empty());
        // Gone from the store: the list says so.
        mail.closed.emit(());
        quiet.closed.emit(());
        assert!(f.list.row_keys().is_empty());
        assert!(f.list.ends().0.visible.get());
    }
}
