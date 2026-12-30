// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/QsEditPanel.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the cards are remade when the groups change (the QML Repeater over a new array does the same); `entryAt`'s
// object is `entry_hit_at` (an `EditHit` with the grab point and size) besides the stub's `entry_at`. The Flickable
// drags with fingers only (`acceptedButtons: Qt.NoButton`); an entry that takes the keyboard focus is scrolled into
// view here (QsLibraryEntry's `Reveal.reveal`, `hyper_shell_logic::shade::reveal`). `localeCompare` is
// `js::locale_compare`.
//
// Owner: p2-quick-settings.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::js;
use hyper_shell_logic::shade::reveal::{self, Scroll};
use hyper_shell_logic::shade::tiles::tile_catalog::CATEGORIES;
use hypertk::a11y::Role;
use hypertk::core::geom::Point;
use hypertk::input::DeviceSet;
use hypertk::text::Wrap;
use hypertk::{
    BoundsBehavior, Column, Flickable, Flow, HAlign, Item, Memo, Rectangle, Row, Subscription,
    Text, VAlign,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::shade::qs_edit_state::{EditHit, HitKind};
use crate::shade::qs_library_entry::QsLibraryEntry;
use crate::shade::quick_settings_model::{QuickSettingsModel, cloned};
use crate::widgets::icon::{Icon, MEDIUM, pixel_size, text};

/// A library group as the panel shows it (`groups`): the category's label and icon, the keys sorted by label.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryView {
    pub category: String,
    pub label: String,
    pub icon: String,
    pub keys: Vec<String>,
}

/// One category's card.
struct Card {
    card: Rectangle,
    _column: Column,
    _row: Row,
    _icon: Rc<Icon>,
    _label: Text,
    _flow: Flow,
    _focus_watches: Vec<Subscription>,
}

/// The edit mode's library: the tiles not placed, by category, each an entry to tap or drag in.
#[allow(
    dead_code,
    reason = "the QML component's interface (docs/SHELL.md section 3): members kept as the QML declares them; some are read only by tests or later phases"
)]
pub struct QsEditPanel {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    pub model: Rc<QuickSettingsModel>,
    /// `groups`.
    pub groups: Memo<Vec<LibraryView>>,
    shell: Shell,
    flick: Flickable,
    column: Column,
    entries: RefCell<Vec<Rc<QsLibraryEntry>>>,
    cards: RefCell<Vec<Card>>,
    _background: Rectangle,
    _hint: Text,
    _empty: Text,
    _watch: RefCell<Option<Subscription>>,
}

/// Identity, as QML compares objects (`Prop<Option<Rc<QsEditPanel>>>` changes when the object does).
impl PartialEq for QsEditPanel {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl QsEditPanel {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        model: Rc<QuickSettingsModel>,
    ) -> Rc<QsEditPanel> {
        let theme = shell.theme.clone();
        let item = Item::new();
        let groups = {
            let (library, model) = (model.edit_state.library.clone(), Rc::downgrade(&model));
            Memo::new(move || {
                let Some(model) = model.upgrade() else {
                    return Vec::new();
                };
                library.with(|library| {
                    library
                        .iter()
                        .map(|group| {
                            let mut defs: Vec<(String, String)> = group
                                .keys
                                .iter()
                                .filter_map(|key| model.registry.def(key))
                                .map(|def| (def.key.clone(), def.label.get()))
                                .collect();
                            defs.sort_by(|a, b| js::locale_compare(&a.1, &b.1));
                            let id = group.category.id();
                            LibraryView {
                                category: id.to_owned(),
                                label: QsEditPanel::category_label(id),
                                icon: QsEditPanel::category_icon(id),
                                keys: defs.into_iter().map(|(key, _)| key).collect(),
                            }
                        })
                        .collect()
                })
            })
        };

        let background = Rectangle::new();
        item.add_child(&background);
        background.anchors().fill(Some(&item));
        background
            .radius
            .bind(cloned!(profile => move || profile.surface_radius(28.0) as f32));
        background
            .color
            .bind(cloned!(theme => move || theme.surface_container_low.get()));

        // A finger flicks it; a mouse scrolls it with the wheel (a drag is a touch's).
        let flick = Flickable::new();
        item.add_child(&flick.item);
        flick.item.anchors().fill(Some(&item));
        {
            let (profile, margins) = (profile.clone(), flick.item.anchors().margins.clone());
            margins.bind(move || profile.dp(12.0) as f32);
        }
        flick.drag_devices.set(DeviceSet::TOUCH);
        flick.bounds_behavior.set(BoundsBehavior::StopAtBounds);
        flick.item.clip.set(true);

        let column = Column::new();
        flick.add_content(&column);
        {
            let width = flick.item.width.clone();
            column.width.bind(move || width.get());
        }
        column
            .spacing
            .bind(cloned!(profile => move || profile.dp(12.0) as f32));
        {
            let height = column.implicit_height.clone();
            flick.content_height.bind(move || height.get());
        }
        {
            let (content_height, height, edit_state) = (
                flick.content_height.clone(),
                flick.item.height.clone(),
                model.edit_state.clone(),
            );
            flick
                .interactive
                .bind(move || content_height.get() > height.get() && !edit_state.dragging.get());
        }

        let hint = text(shell);
        column.add_child(&hint);
        {
            let width = column.width.clone();
            hint.width.bind(move || width.get());
        }
        hint.text.bind(cloned!(profile => move || {
            if profile.touch_first.get() {
                "Tap a tile to add it, or hold and drag it into place"
            } else {
                "Click a tile to add it, or drag it into place"
            }
            .to_owned()
        }));
        hint.visible
            .bind(cloned!(groups => move || !groups.with(Vec::is_empty)));
        hint.color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        hint.font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(13.0))));
        hint.wrap_mode.set(Wrap::WordOrAnywhere);
        {
            let (profile, padding) = (profile.clone(), hint.padding.clone());
            padding.bind(move || hypertk::core::geom::Insets {
                left: profile.dp(4.0) as f32,
                ..hypertk::core::geom::Insets::default()
            });
        }

        let empty = text(shell);
        column.add_child(&empty);
        {
            let width = column.width.clone();
            empty.width.bind(move || width.get());
        }
        empty
            .height
            .bind(cloned!(profile => move || profile.dp(64.0) as f32));
        empty
            .visible
            .bind(cloned!(groups => move || groups.with(Vec::is_empty)));
        empty.vertical_alignment.set(VAlign::Center);
        empty.horizontal_alignment.set(HAlign::Center);
        empty.text.set("All tiles are added".to_owned());
        empty
            .color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        empty
            .font_size
            .bind(cloned!(profile => move || pixel_size(profile.dp(14.0))));

        let panel = Rc::new(QsEditPanel {
            item,
            profile,
            model,
            groups,
            shell: shell.clone(),
            flick,
            column,
            entries: RefCell::new(Vec::new()),
            cards: RefCell::new(Vec::new()),
            _background: background,
            _hint: hint,
            _empty: empty,
            _watch: RefCell::new(None),
        });
        panel.make_cards(&panel.groups.get_untracked());
        let weak = Rc::downgrade(&panel);
        let watch = panel.groups.on_change(move |groups| {
            if let Some(panel) = weak.upgrade() {
                panel.make_cards(groups);
            }
        });
        *panel._watch.borrow_mut() = Some(watch);
        panel
    }

    /// The Repeater over `groups`: every card and entry made again.
    fn make_cards(self: &Rc<Self>, groups: &[LibraryView]) {
        for card in self.cards.borrow_mut().drain(..) {
            card.card.destroy();
        }
        self.entries.borrow_mut().clear();
        let theme = self.shell.theme.clone();
        let profile = self.profile.clone();
        for group in groups {
            let card = Rectangle::new();
            self.column.add_child(&card);
            {
                let width = self.column.width.clone();
                card.width.bind(move || width.get());
            }
            card.radius
                .bind(cloned!(profile => move || profile.surface_radius(20.0) as f32));
            card.color
                .bind(cloned!(theme => move || theme.surface_container_high.get()));

            let column = Column::new();
            card.add_child(&column);
            column
                .x
                .bind(cloned!(profile => move || profile.dp(12.0) as f32));
            column
                .y
                .bind(cloned!(profile => move || profile.dp(12.0) as f32));
            {
                let (width, profile) = (card.width.clone(), profile.clone());
                column
                    .width
                    .bind(move || width.get() - profile.dp(24.0) as f32);
            }
            column
                .spacing
                .bind(cloned!(profile => move || profile.dp(12.0) as f32));
            {
                let (height, profile) = (column.implicit_height.clone(), profile.clone());
                card.height
                    .bind(move || height.get() + profile.dp(24.0) as f32);
            }

            let row = Row::new();
            column.add_child(&row);
            row.spacing
                .bind(cloned!(profile => move || profile.dp(8.0) as f32));
            let icon = Icon::new(&self.shell);
            row.add_child(&icon.item);
            icon.item
                .anchors()
                .vertical_center(Some(row.vertical_center()));
            icon.name.set(group.icon.clone());
            icon.size.bind(cloned!(profile => move || profile.dp(20.0)));
            icon.color
                .bind(cloned!(theme => move || theme.primary.get()));
            let label = text(&self.shell);
            row.add_child(&label);
            label.anchors().vertical_center(Some(row.vertical_center()));
            label.text.set(group.label.clone());
            label
                .color
                .bind(cloned!(theme => move || theme.surface_text.get()));
            label
                .font_size
                .bind(cloned!(profile => move || pixel_size(profile.dp(14.0))));
            label.font_weight.set(MEDIUM);
            label.accessible().role.set(Role::Heading);

            let flow = Flow::new();
            column.add_child(&flow);
            {
                let width = column.width.clone();
                flow.width.bind(move || width.get());
            }
            flow.spacing
                .bind(cloned!(profile => move || profile.dp(4.0) as f32));
            let mut focus_watches = Vec::new();
            for key in &group.keys {
                let Some(def) = self.model.registry.def(key) else {
                    continue;
                };
                let entry = QsLibraryEntry::new(
                    &self.shell,
                    profile.clone(),
                    self.model.edit_state.clone(),
                    def,
                );
                flow.add_child(&entry.item);
                // Focused from the keyboard, it scrolls into the library's view, its focus ring too.
                let weak: Weak<QsEditPanel> = Rc::downgrade(self);
                let entry_item = entry.item.downgrade();
                focus_watches.push(entry.item.active_focus().on_change(move |focused| {
                    if *focused
                        && let (Some(panel), Some(item)) = (weak.upgrade(), entry_item.upgrade())
                    {
                        panel.reveal(&item);
                    }
                }));
                self.entries.borrow_mut().push(entry);
            }
            self.cards.borrow_mut().push(Card {
                card,
                _column: column,
                _row: row,
                _icon: icon,
                _label: label,
                _flow: flow,
                _focus_watches: focus_watches,
            });
        }
    }

    /// `Reveal.reveal(entry, dp(8))` in the library's Flickable.
    fn reveal(&self, item: &Item) {
        let top = item.map_to_item(Point::new(0.0, 0.0), Some(&self.flick.content_item));
        let mut scroll = Scroll {
            height: f64::from(self.flick.item.height.get_untracked()),
            content_height: f64::from(self.flick.content_height.get_untracked()),
            content_y: f64::from(self.flick.content_y.get_untracked()),
        };
        reveal::reveal(
            &mut scroll,
            f64::from(top.y),
            f64::from(item.height.get_untracked()),
            self.profile.dp(8.0),
        );
        self.flick.content_y.set(scroll.content_y as f32);
    }

    /// `categoryLabel(id)`.
    pub fn category_label(id: &str) -> String {
        match id {
            "connectivity" => "Connectivity",
            "utilities" => "Utilities",
            "display" => "Display",
            "privacy" => "Privacy",
            other => other,
        }
        .to_owned()
    }

    /// `categoryIcon(id)`.
    pub fn category_icon(id: &str) -> String {
        CATEGORIES
            .iter()
            .find(|category| category.id() == id)
            .map_or("apps", |category| category.icon())
            .to_owned()
    }

    /// `containsScene(sceneX, sceneY)`: a point of the shade window is on the panel.
    pub fn contains_scene(&self, x: f64, y: f64) -> bool {
        if !hypertk::untracked(|| self.item.effective_visible()) {
            return false;
        }
        let point = self
            .item
            .map_from_item(Point::new(x as f32, y as f32), None);
        let (width, height) =
            hypertk::untracked(|| (self.item.width.get(), self.item.height.get()));
        point.x >= 0.0 && point.y >= 0.0 && point.x < width && point.y < height
    }

    /// `entryAt(sceneX, sceneY)`: the entry under a point of the shade window.
    pub fn entry_at(&self, x: f64, y: f64) -> Option<Rc<QsLibraryEntry>> {
        self.find_entry(x, y).map(|(entry, _)| entry)
    }

    /// `entryAt(sceneX, sceneY)`'s object: `{kind: "entry", key, grabX, grabY, width, height}`, or `None`.
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub fn entry_hit_at(&self, x: f64, y: f64) -> Option<EditHit> {
        self.find_entry(x, y).map(|(entry, point)| {
            let (width, height) =
                hypertk::untracked(|| (entry.item.width.get(), entry.item.height.get()));
            EditHit {
                kind: HitKind::Entry,
                key: entry.key.clone(),
                target: -1,
                grab_x: f64::from(point.x),
                grab_y: f64::from(point.y),
                width: f64::from(width),
                height: f64::from(height),
                ..EditHit::default()
            }
        })
    }

    fn find_entry(&self, x: f64, y: f64) -> Option<(Rc<QsLibraryEntry>, Point)> {
        if !self.contains_scene(x, y) {
            return None;
        }
        let entries = self.entries.borrow().clone();
        entries.into_iter().find_map(|entry| {
            if !hypertk::untracked(|| entry.item.effective_visible()) {
                return None;
            }
            let point = entry
                .item
                .map_from_item(Point::new(x as f32, y as f32), None);
            let (width, height) =
                hypertk::untracked(|| (entry.item.width.get(), entry.item.height.get()));
            (point.x >= 0.0 && point.y >= 0.0 && point.x < width && point.y < height)
                .then_some((entry, point))
        })
    }

    /// The entries made (tests).
    #[cfg(test)]
    pub(crate) fn entries(&self) -> Vec<Rc<QsLibraryEntry>> {
        self.entries.borrow().clone()
    }

    /// `focusFirst()`.
    #[allow(
        dead_code,
        reason = "the QML function's counterpart (docs/SHELL.md section 3), used by the edit mode's host, the dev IPC or the tests"
    )]
    pub fn focus_first(&self) -> bool {
        let first = self
            .entries
            .borrow()
            .iter()
            .find(|entry| hypertk::untracked(|| entry.item.effective_visible()))
            .cloned();
        match first {
            Some(entry) => {
                entry.item.force_active_focus();
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Size;
    use hypertk::testing::HeadlessWindow;

    use super::QsEditPanel;
    use crate::shade::qs_edit_state::HitKind;
    use crate::shade::quick_settings_model::test_support::{model, profile, shell};

    #[test]
    fn groups_sorted_by_label_and_entries() {
        let shell = shell();
        let model = model(&shell);
        let profile = profile(&shell);
        let panel = QsEditPanel::new(&shell, profile.clone(), model.clone());
        let groups = panel.groups.get();
        // TileCategory's order; the tiles of each by label (AOSP's groupAndSort).
        let categories: Vec<&str> = groups.iter().map(|g| g.category.as_str()).collect();
        assert_eq!(
            categories,
            ["connectivity", "utilities", "display", "privacy"]
        );
        assert_eq!(groups[0].label, "Connectivity");
        assert_eq!(groups[0].icon, "hub");
        assert_eq!(groups[0].keys, ["hotspot", "tailscale", "vpn", "wifi"]);
        assert_eq!(
            groups[1].keys,
            [
                "audio_input",
                "audio_output",
                "colorpicker",
                "diskusage",
                "printers",
                "screenshot"
            ]
        );
        assert_eq!(
            groups[2].keys,
            [
                "color_correction",
                "inversion",
                "reduce_brightness",
                "keep_awake",
                "night"
            ]
        );
        assert_eq!(groups[3].keys, ["mictoggle"]);
        assert_eq!(QsEditPanel::category_label("other"), "other");
        assert_eq!(QsEditPanel::category_icon("display"), "display_settings");
        assert_eq!(QsEditPanel::category_icon("other"), "apps");
        assert_eq!(panel.entries().len(), 16);
        // In a window: the entry under a point, with the grab point; nothing outside the panel.
        let window = HeadlessWindow::new(Size::new(600.0, 900.0));
        window.content_item().add_child(&panel.item);
        panel.item.x.set(20.0);
        panel.item.y.set(30.0);
        panel.item.width.set(500.0);
        panel.item.height.set(840.0);
        window.frame(Duration::from_millis(16));
        let first = panel.entries()[0].clone();
        assert_eq!(first.key, "hotspot");
        let at = first
            .item
            .map_to_item(hypertk::core::geom::Point::new(5.0, 6.0), None);
        let (x, y) = (f64::from(at.x), f64::from(at.y));
        assert!(panel.contains_scene(x, y));
        assert_eq!(panel.entry_at(x, y).unwrap().key, "hotspot");
        let hit = panel.entry_hit_at(x, y).unwrap();
        assert_eq!(hit.kind, HitKind::Entry);
        assert!((hit.grab_x - 5.0).abs() < 1e-3 && (hit.grab_y - 6.0).abs() < 1e-3);
        assert_eq!(hit.width, f64::from(profile.dp(88.0) as f32));
        assert!(!panel.contains_scene(5.0, 5.0));
        assert!(panel.entry_at(5.0, 5.0).is_none());
        // Adding a tile takes it out of the library.
        model.edit_state.add("hotspot", None);
        assert_eq!(panel.groups.get()[0].keys, ["tailscale", "vpn", "wifi"]);
        assert_eq!(panel.entries().len(), 15);
        assert!(panel.focus_first());
        assert!(panel.entries()[0].item.active_focus().get());
        // A label change re-sorts.
        model
            .registry
            .def("wifi")
            .unwrap()
            .label
            .set("A network".into());
        assert_eq!(panel.groups.get()[0].keys, ["wifi", "tailscale", "vpn"]);
        // Everything placed: "All tiles are added".
        for key in model.shown_keys.get() {
            model.edit_state.add(&key, None);
        }
        assert!(panel.groups.get().is_empty());
        assert!(panel._empty.visible.get());
        assert!(!panel._hint.visible.get());
        assert!(!panel.focus_first());
    }
}
