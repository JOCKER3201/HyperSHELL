// hyper-shell, no QML counterpart: menus, dialogs and the snackbar drawn inside the window over its content
// (docs/SETTINGS.md section 8.6), so they work in headless tests and need no popup surfaces.
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::a11y::{Role, States};
use hypertk::core::geom::{Color, Point, Rect};
use hypertk::text::Elide;
use hypertk::{
    Animation, Item, Memo, PauseAnimation, Prop, Rectangle, ScriptAction, SequentialAnimation,
    TapHandler, VAlign,
};

use crate::controls::kit::{ButtonKind, Kit, clickable, scrim};
use crate::style::{self, Style};
use crate::theme::{Theme, roles};

/// A dialog button: its label and what it does; every button closes the dialog after its action.
#[derive(Clone)]
pub struct DialogButton {
    /// The label (a Material 3 text button, as hyper-dialog's).
    pub label: String,
    /// The action.
    pub action: Rc<dyn Fn()>,
}

/// What a dialog shows.
#[derive(Clone)]
pub struct DialogSpec {
    /// The heading (headline small).
    pub title: String,
    /// The supporting text (body medium, `onSurfaceVariant`), '' for none.
    pub text: String,
    /// Content under the text (a colour editor, a radio list), laid out at the dialog's content width.
    pub content: Option<Item>,
    /// The buttons, right-aligned in this order (Cancel first, the confirming action last).
    pub buttons: Vec<DialogButton>,
}

/// What is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OverlayKind {
    /// Nothing.
    None,
    /// A menu.
    Menu,
    /// A dialog.
    Dialog,
}

impl OverlayKind {
    /// The layout report's name (`none`, `menu`, `dialog`).
    pub fn name(self) -> &'static str {
        match self {
            OverlayKind::None => "none",
            OverlayKind::Menu => "menu",
            OverlayKind::Dialog => "dialog",
        }
    }
}

/// The overlay layer of a window: one menu or dialog at a time, and the snackbar.
pub struct Overlay {
    root: Item,
    /// This overlay (the handlers of its menus and dialogs hold it weakly).
    this: Weak<Overlay>,
    kit: Kit,
    /// What is open.
    kind: Prop<OverlayKind>,
    /// The open menu's or dialog's layer (destroyed when it closes).
    layer: RefCell<Option<Item>>,
    /// The open menu's items and the open dialog's buttons: (label, item).
    entries: RefCell<Vec<(String, Item)>>,
    /// The open dialog's card.
    card: RefCell<Option<Item>>,
    /// The snackbar's text while it shows.
    snackbar_text: Prop<Option<String>>,
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests"))]
    snackbar: Rectangle,
    /// The snackbar's timeout.
    snackbar_timer: RefCell<Option<SequentialAnimation>>,
}

impl Overlay {
    /// The layer (fills its parent; transparent to input while nothing is open).
    pub fn new(theme: Rc<Theme>, style: Rc<Style>) -> Rc<Overlay> {
        let kit = Kit::new(theme, style);
        let root = Item::new();
        root.set_debug_name("overlay");
        root.z.set(1000.0);
        let snackbar_text: Prop<Option<String>> = Prop::new(None);
        let snackbar = Rectangle::new();
        root.add_child(&snackbar);
        kit.bind_color(&snackbar.color, roles::INVERSE_SURFACE, None);
        kit.bind_px(&snackbar.radius, 4.0);
        let label = kit.text(style::BODY_MEDIUM, roles::INVERSE_ON_SURFACE, "");
        label.elide.set(Elide::End);
        label.vertical_alignment.set(VAlign::Center);
        snackbar.add_child(&label);
        {
            let text = snackbar_text.clone();
            label.text.bind(move || text.get().unwrap_or_default());
        }
        {
            let text = snackbar_text.clone();
            snackbar.visible.bind(move || text.get().is_some());
        }
        kit.bind_px(&snackbar.height, style::SNACKBAR_HEIGHT);
        {
            let (natural, root_width, sixteen) = (
                label.implicit_width.clone(),
                root.width.clone(),
                kit.px(16.0),
            );
            snackbar.width.bind(move || {
                (natural.get() + 2.0 * sixteen.get()).min(root_width.get() - 2.0 * sixteen.get())
            });
        }
        {
            let (width, root_width) = (snackbar.width.clone(), root.width.clone());
            snackbar
                .x
                .bind(move || ((root_width.get() - width.get()) / 2.0).round());
        }
        {
            let (height, root_height, sixteen) =
                (snackbar.height.clone(), root.height.clone(), kit.px(16.0));
            snackbar
                .y
                .bind(move || root_height.get() - height.get() - sixteen.get());
        }
        {
            let sixteen = kit.px(16.0);
            label.x.bind(move || sixteen.get());
        }
        {
            let (width, sixteen) = (snackbar.width.clone(), kit.px(16.0));
            label
                .width
                .bind(move || (width.get() - 2.0 * sixteen.get()).max(0.0));
        }
        {
            let height = snackbar.height.clone();
            label.height.bind(move || height.get());
        }
        let accessible = snackbar.accessible();
        accessible.role.set(Role::Status);
        {
            let text = snackbar_text.clone();
            accessible.name.bind(move || text.get().unwrap_or_default());
        }
        Rc::new_cyclic(|this| Overlay {
            root,
            this: this.clone(),
            kit,
            kind: Prop::new(OverlayKind::None),
            layer: RefCell::new(None),
            entries: RefCell::new(Vec::new()),
            card: RefCell::new(None),
            snackbar_text,
            snackbar,
            snackbar_timer: RefCell::new(None),
        })
    }

    /// The layer's item (the window puts it over everything).
    pub fn item(&self) -> &Item {
        &self.root
    }

    /// A full-size layer under the snackbar that closes the overlay on a tap (the scrim).
    fn open_layer(&self, color: Option<Memo<Color>>) -> Item {
        self.dismiss();
        let layer = Rectangle::new();
        self.root.insert_child(0, &layer);
        layer.anchors().fill(Some(&self.root));
        match color {
            Some(color) => layer.color.bind(move || color.get()),
            None => layer.color.set(Color::TRANSPARENT),
        }
        let tap = TapHandler::new(&layer);
        let weak = self.this.clone();
        tap.tapped
            .connect(move |_| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.dismiss();
                }
            })
            .detach();
        let item = layer.item.clone();
        *self.layer.borrow_mut() = Some(item.clone());
        item
    }

    /// A menu (M3 menu) under `anchor` (flipped above when it does not fit), `options` as items, `selected` with the
    /// selected item's colours; a pick calls `on_pick(index)` and closes; a tap outside or Escape closes.
    pub fn menu(
        &self,
        anchor: &Item,
        options: Vec<String>,
        selected: Option<usize>,
        on_pick: impl Fn(usize) + 'static,
    ) {
        let kit = self.kit.clone();
        let layer = self.open_layer(None);
        let menu = Rectangle::new();
        layer.add_child(&menu);
        kit.bind_color(&menu.color, roles::SURFACE_CONTAINER, None);
        kit.bind_px(&menu.radius, style::MENU_RADIUS);
        // Taps on the menu's own area stay in the menu.
        let _ = TapHandler::new(&menu);
        menu.accessible().role.set(Role::Menu);
        let on_pick: Rc<dyn Fn(usize)> = Rc::new(on_pick);
        let mut entries = Vec::new();
        let mut widths: Vec<Memo<f32>> = Vec::new();
        let item_height = kit.px(style::MENU_ITEM_HEIGHT);
        let padding = kit.px(12.0);
        let vertical = kit.px(8.0);
        for (index, option) in options.iter().enumerate() {
            let row = Rectangle::new();
            menu.add_child(&row);
            {
                let (height, vertical) = (item_height.clone(), vertical.clone());
                row.y
                    .bind(move || vertical.get() + index as f32 * height.get());
            }
            {
                let height = item_height.clone();
                row.height.bind(move || height.get());
            }
            {
                let width = menu.width.clone();
                row.width.bind(move || width.get());
            }
            let is_selected = selected == Some(index);
            if is_selected {
                kit.bind_color(&row.color, roles::SECONDARY_CONTAINER, None);
            } else {
                row.color.set(Color::TRANSPARENT);
            }
            let interaction = clickable(&row, None);
            let layer_rect = Rectangle::new();
            row.add_child(&layer_rect);
            layer_rect.anchors().fill(Some(&row));
            {
                let (color, opacity) = (
                    kit.theme.color(roles::ON_SURFACE),
                    interaction.layer_opacity(),
                );
                layer_rect
                    .color
                    .bind(move || Theme::with_alpha(color.get(), opacity.get()));
            }
            let role = if is_selected {
                roles::ON_SECONDARY_CONTAINER
            } else {
                roles::ON_SURFACE
            };
            let label = kit.text(style::LABEL_LARGE, role, option);
            row.add_child(&label);
            label.vertical_alignment.set(VAlign::Center);
            {
                let padding = padding.clone();
                label.x.bind(move || padding.get());
            }
            {
                let height = row.height.clone();
                label.height.bind(move || height.get());
            }
            {
                let (natural, padding) = (label.implicit_width.clone(), padding.clone());
                widths.push(Memo::new(move || natural.get() + 2.0 * padding.get()));
            }
            {
                let (weak, on_pick) = (self.this.clone(), on_pick.clone());
                interaction
                    .clicked
                    .connect(move |()| {
                        if let Some(overlay) = weak.upgrade() {
                            overlay.dismiss();
                        }
                        on_pick(index);
                    })
                    .detach();
            }
            let accessible = row.accessible();
            accessible.role.set(Role::MenuItem);
            accessible.name.set(option.clone());
            if is_selected {
                accessible.states.set(States::SELECTED);
            }
            entries.push((option.clone(), row.item.clone()));
        }
        {
            let (min, max, anchor_width) = (kit.px(112.0), kit.px(280.0), anchor.width.clone());
            menu.width.bind(move || {
                let widest = widths.iter().map(Memo::get).fold(0.0f32, f32::max);
                widest.max(anchor_width.get()).max(min.get()).min(max.get())
            });
        }
        {
            let (height, vertical, count) = (item_height.clone(), vertical.clone(), options.len());
            menu.height
                .bind(move || count as f32 * height.get() + 2.0 * vertical.get());
        }
        // Under the anchor, above it when it does not fit below; inside the window horizontally.
        let anchor_rect = {
            let top_left = anchor.map_to_item(Point::ZERO, Some(&self.root));
            Rect::new(
                top_left.x,
                top_left.y,
                anchor.width.get_untracked(),
                anchor.height.get_untracked(),
            )
        };
        {
            let (width, root_width) = (menu.width.clone(), self.root.width.clone());
            menu.x.bind(move || {
                let right = root_width.get() - width.get();
                anchor_rect.x.min(right).max(0.0)
            });
        }
        {
            let (height, root_height) = (menu.height.clone(), self.root.height.clone());
            menu.y.bind(move || {
                let below = anchor_rect.bottom();
                if below + height.get() <= root_height.get() {
                    below
                } else {
                    (anchor_rect.y - height.get()).max(0.0)
                }
            });
        }
        if let Some((_, first)) = entries.get(selected.unwrap_or(0)) {
            first.force_active_focus();
        }
        *self.entries.borrow_mut() = entries;
        self.kind.set(OverlayKind::Menu);
    }

    /// A modal dialog over a scrim (`scrim` at 32 %), centred; a tap on the scrim or Escape closes it without an
    /// action.
    pub fn dialog(&self, spec: DialogSpec) {
        let kit = self.kit.clone();
        let layer = self.open_layer(Some(scrim(&kit.theme)));
        let card = Rectangle::new();
        layer.add_child(&card);
        let _ = TapHandler::new(&card);
        kit.bind_color(&card.color, roles::SURFACE_CONTAINER_HIGH, None);
        kit.bind_px(&card.radius, style::DIALOG_RADIUS);
        {
            let accessible = card.accessible();
            accessible.role.set(Role::Dialog);
            accessible.name.set(spec.title.clone());
            accessible.states.set(States::MODAL);
        }
        {
            let (root_width, min, max, margin) = (
                self.root.width.clone(),
                kit.px(style::DIALOG_MIN_WIDTH),
                kit.px(style::DIALOG_MAX_WIDTH),
                kit.px(48.0),
            );
            card.width.bind(move || {
                (root_width.get() - margin.get())
                    .max(min.get())
                    .min(max.get())
                    .round()
            });
        }
        let padding = kit.px(style::DIALOG_PADDING);
        let inner = {
            let (width, padding) = (card.width.clone(), padding.clone());
            Memo::new(move || (width.get() - 2.0 * padding.get()).max(0.0))
        };
        // The column: heading, text, content, buttons; each placed under the previous one.
        let mut bottom: Memo<f32> = {
            let padding = padding.clone();
            Memo::new(move || padding.get())
        };
        let place = |item: &Item, gap: Memo<f32>, bottom: &Memo<f32>| -> Memo<f32> {
            let (above, padding) = (bottom.clone(), padding.clone());
            let first = {
                let padding = padding.clone();
                let above = above.clone();
                Memo::new(move || (above.get() - padding.get()).abs() < 0.01)
            };
            {
                let (above, gap, first) = (above.clone(), gap.clone(), first.clone());
                item.y.bind(move || {
                    if first.get() {
                        above.get()
                    } else {
                        above.get() + gap.get()
                    }
                });
            }
            {
                let padding = padding.clone();
                item.x.bind(move || padding.get());
            }
            let (y, height) = (item.y.clone(), item.height.clone());
            Memo::new(move || y.get() + height.get())
        };
        if !spec.title.is_empty() {
            let title = kit.wrapped(style::HEADLINE_SMALL, roles::ON_SURFACE, &spec.title);
            card.add_child(&title);
            {
                let inner = inner.clone();
                title.width.bind(move || inner.get());
            }
            bottom = place(&title, kit.px(16.0), &bottom);
        }
        if !spec.text.is_empty() {
            let text = kit.wrapped(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, &spec.text);
            card.add_child(&text);
            {
                let inner = inner.clone();
                text.width.bind(move || inner.get());
            }
            bottom = place(&text, kit.px(16.0), &bottom);
        }
        if let Some(content) = &spec.content {
            card.add_child(content);
            {
                let inner = inner.clone();
                content.width.bind(move || inner.get());
            }
            bottom = place(content, kit.px(16.0), &bottom);
        }
        let mut entries = Vec::new();
        if !spec.buttons.is_empty() {
            let row = Item::new();
            card.add_child(&row);
            {
                let inner = inner.clone();
                row.width.bind(move || inner.get());
            }
            kit.bind_px(&row.height, style::BUTTON_HEIGHT);
            let gap = kit.px(8.0);
            let mut widths: Vec<Prop<f32>> = Vec::new();
            let mut buttons = Vec::new();
            for button in &spec.buttons {
                let built = kit.button(&button.label, ButtonKind::Text, None);
                row.add_child(&built.item);
                {
                    let (weak, action) = (self.this.clone(), button.action.clone());
                    built
                        .interaction
                        .clicked
                        .connect(move |()| {
                            if let Some(overlay) = weak.upgrade() {
                                overlay.dismiss();
                            }
                            action();
                        })
                        .detach();
                }
                widths.push(built.item.width.clone());
                entries.push((button.label.clone(), built.item.clone()));
                buttons.push(built);
            }
            // Right-aligned in order: each button's x is the row's width less the widths after it.
            for (index, button) in buttons.iter().enumerate() {
                let (row_width, widths, gap) = (row.width.clone(), widths.clone(), gap.clone());
                button.item.x.bind(move || {
                    let after: f32 = widths[index..].iter().map(Prop::get).sum::<f32>()
                        + gap.get() * (widths.len() - index - 1) as f32;
                    row_width.get() - after
                });
            }
            bottom = place(&row, kit.px(24.0), &bottom);
            if let Some(last) = buttons.last() {
                last.item.force_active_focus();
            }
        }
        {
            let (bottom, padding) = (bottom.clone(), padding.clone());
            card.height.bind(move || bottom.get() + padding.get());
        }
        {
            let (width, root_width) = (card.width.clone(), self.root.width.clone());
            card.x
                .bind(move || ((root_width.get() - width.get()) / 2.0).round());
        }
        {
            let (height, root_height) = (card.height.clone(), self.root.height.clone());
            card.y
                .bind(move || ((root_height.get() - height.get()) / 2.0).max(0.0).round());
        }
        *self.card.borrow_mut() = Some(card.item.clone());
        *self.entries.borrow_mut() = entries;
        self.kind.set(OverlayKind::Dialog);
    }

    /// A snackbar at the bottom centre for [`crate::style::SNACKBAR_MS`] (a new one replaces it).
    pub fn snackbar(&self, text: &str) {
        if let Some(timer) = self.snackbar_timer.borrow_mut().take() {
            timer.stop();
        }
        self.snackbar_text.set(Some(text.to_owned()));
        let timer = SequentialAnimation::new();
        timer.add(PauseAnimation::new(Duration::from_millis(
            style::SNACKBAR_MS,
        )));
        {
            let text = self.snackbar_text.clone();
            timer.add(ScriptAction::new(move || text.set(None)));
        }
        if let Some(window) = self.root.window() {
            timer.set_clock(window.clock());
        }
        timer.start();
        *self.snackbar_timer.borrow_mut() = Some(timer);
    }

    /// Closes the open menu or dialog; whether one was open (Escape and the back button ask this first).
    pub fn dismiss(&self) -> bool {
        let layer = self.layer.borrow_mut().take();
        self.entries.borrow_mut().clear();
        self.card.borrow_mut().take();
        let open = layer.is_some();
        if let Some(layer) = layer {
            // The layer, its card and a dialog's content go together (content is made for one dialog).
            layer.destroy();
        }
        self.kind.set(OverlayKind::None);
        open
    }

    /// Whether a menu or dialog is open.
    #[allow(
        dead_code,
        reason = "contract API of docs/SETTINGS.md (the page modules may use it)"
    )]
    pub fn is_open(&self) -> Memo<bool> {
        let kind = self.kind.clone();
        Memo::new(move || kind.get() != OverlayKind::None)
    }

    /// What is open (tracked).
    pub fn kind(&self) -> OverlayKind {
        self.kind.get()
    }

    /// The open menu's items or the open dialog's buttons with their window rectangles (the layout report).
    pub fn entries(&self) -> Vec<(String, Rect)> {
        hypertk::settle();
        self.entries
            .borrow()
            .iter()
            .map(|(label, item)| (label.clone(), item.window_bounds()))
            .collect()
    }

    /// The open dialog's card in window coordinates.
    #[cfg(test)]
    pub fn card(&self) -> Option<Rect> {
        self.card.borrow().as_ref().map(Item::window_bounds)
    }

    /// Activates the open menu's item or dialog's button with this label (tests, the accessibility path).
    #[cfg(test)]
    pub fn activate(&self, label: &str) -> bool {
        let item = self
            .entries
            .borrow()
            .iter()
            .find(|(entry, _)| entry == label)
            .map(|(_, item)| item.clone());
        match item {
            Some(item) => {
                item.accessible().activated.emit(());
                true
            }
            None => false,
        }
    }

    /// The snackbar's text while it shows.
    pub fn snackbar_text(&self) -> Option<String> {
        self.snackbar_text.get_untracked()
    }

    /// The snackbar's rectangle (window coordinates) while it shows.
    #[cfg(test)]
    pub fn snackbar_rect(&self) -> Option<Rect> {
        self.snackbar_text
            .get_untracked()
            .map(|_| self.snackbar.window_bounds())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use hypertk::core::geom::Point;
    use hypertk::input::{DeviceClass, MotionAction};

    use super::*;
    use crate::testing;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn a_dialog_runs_its_button_and_closes() {
        let (window, context) = testing::context(1000.0, 700.0);
        let overlay = context.overlay.clone();
        let picked = Rc::new(Cell::new(0));
        let button = |label: &str, value: u32| DialogButton {
            label: label.to_owned(),
            action: {
                let picked = picked.clone();
                Rc::new(move || picked.set(value))
            },
        };
        overlay.dialog(DialogSpec {
            title: "Reset this page?".to_owned(),
            text: "The 3 settings on this page go back to their defaults.".to_owned(),
            content: None,
            buttons: vec![button("Cancel", 1), button("Reset", 2)],
        });
        window.frame(ms(16));
        assert_eq!(overlay.kind(), OverlayKind::Dialog);
        assert!(overlay.is_open().get());
        let entries = overlay.entries();
        assert_eq!(
            entries.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(),
            ["Cancel", "Reset"]
        );
        // The card: min(560, max(280, 1000 − 48)) = 560 wide, centred; Reset right of Cancel.
        let card = overlay.card().unwrap();
        assert_eq!(card.width, 560.0);
        assert_eq!(card.x, 220.0);
        assert!(entries[0].1.right() <= entries[1].1.x);
        assert!(entries[1].1.right() <= card.right() - 24.0 + 0.5);
        let at = entries[1].1.center();
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(100));
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(150));
        window.frame(ms(200));
        assert_eq!(picked.get(), 2);
        assert_eq!(overlay.kind(), OverlayKind::None);
        assert!(overlay.entries().is_empty());
    }

    #[test]
    fn a_tap_on_the_scrim_closes_without_an_action() {
        let (window, context) = testing::context(1000.0, 700.0);
        let overlay = context.overlay.clone();
        let picked = Rc::new(Cell::new(false));
        overlay.dialog(DialogSpec {
            title: "T".to_owned(),
            text: String::new(),
            content: None,
            buttons: vec![DialogButton {
                label: "OK".to_owned(),
                action: {
                    let picked = picked.clone();
                    Rc::new(move || picked.set(true))
                },
            }],
        });
        window.frame(ms(16));
        let at = Point::new(10.0, 10.0);
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(100));
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(150));
        assert!(!picked.get());
        assert_eq!(overlay.kind(), OverlayKind::None);
        // Dismissing with nothing open says so.
        assert!(!overlay.dismiss());
    }

    #[test]
    fn a_menu_opens_under_its_anchor_and_picks() {
        let (window, context) = testing::context(800.0, 600.0);
        let anchor = Item::new();
        window.content_item().add_child(&anchor);
        anchor.x.set(100.0);
        anchor.y.set(100.0);
        anchor.width.set(150.0);
        anchor.height.set(40.0);
        window.frame(ms(16));
        let picked = Rc::new(Cell::new(usize::MAX));
        {
            let picked = picked.clone();
            context.overlay.menu(
                &anchor,
                vec!["One".into(), "Two".into(), "Three".into()],
                Some(1),
                move |index| picked.set(index),
            );
        }
        window.frame(ms(32));
        let entries = context.overlay.entries();
        assert_eq!(entries.len(), 3);
        // Under the anchor: 8 dp padding, then 48 dp items.
        assert_eq!(entries[0].1.y, 148.0);
        assert_eq!(entries[1].1.y, 196.0);
        assert_eq!(entries[0].1.x, 100.0);
        assert!(entries[0].1.width >= 150.0);
        let at = entries[2].1.center();
        window.motion(MotionAction::Down, DeviceClass::Mouse, at, ms(100));
        window.motion(MotionAction::Up, DeviceClass::Mouse, at, ms(150));
        assert_eq!(picked.get(), 2);
        assert_eq!(context.overlay.kind(), OverlayKind::None);
        // Near the bottom it opens above the anchor.
        anchor.y.set(560.0);
        window.frame(ms(200));
        context
            .overlay
            .menu(&anchor, vec!["A".into(), "B".into()], None, |_| {});
        window.frame(ms(216));
        let entries = context.overlay.entries();
        assert_eq!(entries[1].1.bottom(), 560.0 - 8.0);
    }

    #[test]
    fn the_snackbar_shows_for_four_seconds() {
        let (window, context) = testing::context(800.0, 600.0);
        window.frame(ms(1000));
        context.overlay.snackbar("Not saved: x");
        window.frame(ms(1016));
        assert_eq!(
            context.overlay.snackbar_text().as_deref(),
            Some("Not saved: x")
        );
        let rect = context.overlay.snackbar_rect().unwrap();
        assert_eq!(rect.height, 48.0);
        assert_eq!(rect.bottom(), 600.0 - 16.0);
        window.frames(ms(1032), ms(5200), ms(100));
        assert_eq!(context.overlay.snackbar_text(), None);
    }
}
