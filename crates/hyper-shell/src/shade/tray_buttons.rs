// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/TrayButtons.qml
// See LICENSES/Apache-2.0.txt.
//
// The system tray in the toolbar of quick settings, beside the edit button and the power menu: the StatusNotifierItem
// icons of the apps that keep one, after DankMaterialShell's SystemTrayBar. A click or a tap runs the app's main action
// (an item that is only a menu opens it); the right button, the menu key, or a finger resting on it (which HyperDE's
// HyperWM turns into a right click) opens its menu in the shade's item menu, which takes no grab; the middle button
// runs its secondary action, the wheel scrolls it, hovering shows its tooltip. What does not fit in `max_width` waits
// behind a "more" button, whose list runs an item's main action on a click and opens its menu on a right click.
//
// PORT: SystemTray is the `SystemTray` adapter; QsMenuOpener is `TrayMenu` (kept while the menu shows; the menus above
// the one shown are kept in the stack, as the QML's Variants of openers keeps them); the menu is the shade window's item
// menu, asked for through `ShellState::request_item_menu` (host "shade"). The Repeater over the shown items makes its
// buttons again whenever the list changes, as a Repeater over a JS array does. The tooltip's bubble is put on the
// window's content item when it shows, its place computed then (the QML's binding follows only the target's own
// geometry, which does not move while hovered).
//
// Owner: p2-shade.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::tray_items::{self, PressAction, Split};
use hyper_shell_logic::geometry::Rect;
use hyper_shell_logic::shade::shade_layout::Dimensions;
use hypertk::a11y::Role;
use hypertk::core::geom::{Color, Point, Size};
use hypertk::focus::is_press;
use hypertk::input::{Buttons, CursorShape, DeviceClass, DeviceSet, Keysym};
use hypertk::scene::FillMode;
use hypertk::text::Elide;
use hypertk::{
    GesturePolicy, HoverHandler, Image, Item, Memo, Prop, Rectangle, Row, Scope, TapHandler, Text,
    Timer, WheelHandler,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::{MenuItem, MenuSource};
use crate::core::theme::Theme;
use crate::services::tray::{SystemTray, TrayItem, TrayMenu};
use crate::widgets::icon::{self, CallLater, Icon};
use crate::widgets::item_menu::MenuAction;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// How long the app may take to send a menu's entries before nothing opens, ms (`settle`).
const SETTLE_MS: u64 = 2000;
/// How long the pointer rests on a button before its tooltip shows, ms (`delay`).
const TOOLTIP_DELAY_MS: u64 = 600;

/// The system tray's buttons in the shade's toolbar: a tap activates, a secondary click or a long press opens the menu,
/// the middle button the secondary action; "+N" opens a list of the rest; a tooltip follows the pointer.
#[allow(
    dead_code,
    reason = "members of TrayButtons.qml's interface, read by the toolbar and the tests"
)]
pub struct TrayButtons {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `dims`.
    pub dims: Memo<Dimensions>,
    /// `buttonTarget`.
    pub button_target: Prop<f64>,
    /// `maxWidth`.
    pub max_width: Prop<f64>,
    /// `items`.
    pub items: Memo<Vec<TrayItem>>,
    /// `fit`.
    pub fit: Memo<Split>,
    /// `shownItems`.
    pub shown_items: Memo<Vec<TrayItem>>,
    /// `overflowItems`.
    pub overflow_items: Memo<Vec<TrayItem>>,
    shell: Shell,
    tray: Rc<SystemTray>,
    screen_name: String,
    row: Row,
    /// The Repeater's buttons.
    buttons: RefCell<Vec<Rc<TrayButton>>>,
    more: MoreButton,
    menus: RefCell<Menus>,
    /// Calls `show` once on the loop's next iteration (`Qt.callLater(show)`).
    show_later: CallLater,
    /// Calls `release` later (the menu's `closed`).
    release_later: CallLater,
    settle: Timer,
    tooltip: Tooltip,
    scope: Scope,
    this: Weak<TrayButtons>,
    /// The tests' menus (the headless adapter has none to open).
    #[cfg(test)]
    menu_override: RefCell<Option<TestMenus>>,
}

/// A test's source of item menus.
#[cfg(test)]
type TestMenus = Rc<dyn Fn(&str) -> Option<Rc<TrayMenu>>>;

/// One tray item's button (the Repeater's delegate).
#[allow(
    dead_code,
    reason = "the children and handlers are kept with the button"
)]
struct TrayButton {
    item: Item,
    tray_item: TrayItem,
    face: Rectangle,
    image: Image,
    ring: Rectangle,
    hover: HoverHandler,
    tap: TapHandler,
    wheel: WheelHandler,
}

/// The "more" button.
#[allow(
    dead_code,
    reason = "the children and handlers are kept with the button"
)]
struct MoreButton {
    item: Item,
    face: Rectangle,
    glyph: Rc<Icon>,
    hover: HoverHandler,
    tap: TapHandler,
}

/// The tooltip of the item under the pointer.
#[allow(dead_code, reason = "the children are kept with the tooltip")]
struct Tooltip {
    target: RefCell<Option<Item>>,
    text: Prop<String>,
    delay: Timer,
    bubble: Rectangle,
    label: Text,
}

/// The menus' state (`menus`).
#[derive(Default)]
struct Menus {
    /// `trayItem`.
    tray_item: Option<TrayItem>,
    /// The opener of the root menu (`rootOpener`).
    root: Option<Rc<TrayMenu>>,
    /// The opener of the submenu shown (`subOpener`; `entry` is set).
    entry: Option<Rc<TrayMenu>>,
    title: String,
    /// The menus above the one shown, from the root: (the submenu's opener, `None` for the root menu; title).
    stack: Vec<(Option<Rc<TrayMenu>>, String)>,
    rect: Rect,
    from_keyboard: bool,
    waiting: bool,
    /// Counts the menus shown, so that a menu's closing lets go of nothing that a later one holds.
    serial: u64,
    /// The watch of the shown opener's entries (the Connections to `children`).
    watch: Option<hypertk::Subscription>,
}

impl TrayButtons {
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        dims: Memo<Dimensions>,
        button_target: f64,
    ) -> Rc<TrayButtons> {
        let theme = shell.theme.clone();
        let tray = shell.services.tray.clone();
        let item = Item::new();
        let button_target = Prop::new(button_target);
        let max_width = Prop::new(0.0);
        let screen_name = profile.screen.name.clone();
        let row = Row::new();
        item.add_child(&row);
        cloned!(profile => row.spacing.bind(move || profile.dp(4.0) as f32));

        let items = cloned!(tray => Memo::new(move || {
            tray.items.with(|items| {
                items
                    .iter()
                    .filter(|item| item.status != tray_items::PASSIVE)
                    .cloned()
                    .collect::<Vec<_>>()
            })
        }));
        let fit = {
            let (items, max_width, button_target, spacing) = (
                items.clone(),
                max_width.clone(),
                button_target.clone(),
                row.spacing.clone(),
            );
            Memo::new(move || {
                tray_items::split(
                    items.with(Vec::len),
                    max_width.get(),
                    button_target.get(),
                    f64::from(spacing.get()),
                )
            })
        };
        let shown_items = cloned!(items, fit => Memo::new(move || {
            let shown = fit.get().shown;
            items.with(|items| items[..shown.min(items.len())].to_vec())
        }));
        let overflow_items = cloned!(items, fit => Memo::new(move || {
            let shown = fit.get().shown;
            items.with(|items| items[shown.min(items.len())..].to_vec())
        }));
        {
            let width = row.implicit_width.clone();
            item.implicit_width.bind(move || width.get());
        }
        cloned!(button_target => item.implicit_height.bind(move || button_target.get() as f32));

        let more = MoreButton::new(shell, &profile, &dims, &button_target, &theme);
        row.add_child(&more.item);
        cloned!(fit => more.item.visible.bind(move || fit.get().overflow > 0));
        {
            let visible = more.item.visible.clone();
            more.item.active_focus_on_tab().bind(move || visible.get());
        }

        let settle = Timer::new();
        settle.interval.set(Duration::from_millis(SETTLE_MS));
        let tooltip = Tooltip::new(shell, &profile, &theme);

        let buttons = Rc::new_cyclic(|this| TrayButtons {
            item,
            profile,
            dims,
            button_target,
            max_width,
            items,
            fit,
            shown_items,
            overflow_items,
            shell: shell.clone(),
            tray,
            screen_name,
            row,
            buttons: RefCell::new(Vec::new()),
            more,
            menus: RefCell::new(Menus::default()),
            show_later: CallLater::new(),
            release_later: CallLater::new(),
            settle,
            tooltip,
            scope: Scope::new(),
            this: this.clone(),
            #[cfg(test)]
            menu_override: RefCell::new(None),
        });

        // The Repeater: the buttons made again whenever the shown items change.
        {
            let weak = Rc::downgrade(&buttons);
            let subscription = buttons.shown_items.on_change(move |shown| {
                if let Some(buttons) = weak.upgrade() {
                    buttons.rebuild(shown);
                }
            });
            buttons.scope.add(subscription);
            buttons.rebuild(&buttons.shown_items.get_untracked());
        }
        {
            let weak = Rc::downgrade(&buttons);
            let open = move |from_keyboard: bool| {
                if let Some(buttons) = weak.upgrade() {
                    buttons.open_list(from_keyboard);
                }
            };
            let tap_open = open.clone();
            buttons
                .more
                .tap
                .tapped
                .connect(move |_| tap_open(false))
                .detach();
            buttons
                .more
                .item
                .on_key(move |event| {
                    if is_press(event)
                        && (event.keysym == Keysym::SPACE || event.keysym == Keysym::RETURN)
                    {
                        open(true);
                        return true;
                    }
                    false
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&buttons);
            buttons
                .settle
                .triggered
                .connect(move |()| {
                    if let Some(buttons) = weak.upgrade() {
                        let serial = {
                            let mut menus = buttons.menus.borrow_mut();
                            menus.waiting = false;
                            menus.serial
                        };
                        buttons.release(serial);
                    }
                })
                .detach();
        }
        {
            let weak = Rc::downgrade(&buttons);
            buttons
                .tooltip
                .delay
                .triggered
                .connect(move |()| {
                    if let Some(buttons) = weak.upgrade() {
                        buttons.show_tooltip();
                    }
                })
                .detach();
        }
        buttons
    }

    /// `press(trayItem, button, rect, fromKeyboard)`: `button` is trayItems.js' (1 left, 2 right, 4 middle).
    pub fn press(&self, item: &TrayItem, button: i32, rect: Rect, from_keyboard: bool) {
        self.follow(None, "");
        match tray_items::press_action(button, item.only_menu, item.has_menu) {
            PressAction::Activate => self.tray.activate(&item.key),
            PressAction::Secondary => self.tray.secondary_activate(&item.key),
            PressAction::Menu => self.open_root(item, rect, from_keyboard),
            PressAction::None => {}
        }
    }

    /// The buttons shown, in their order (the Repeater's delegates).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn button_items(&self) -> Vec<(TrayItem, Item)> {
        self.buttons
            .borrow()
            .iter()
            .map(|button| (button.tray_item.clone(), button.item.clone()))
            .collect()
    }

    /// The "more" button.
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn more_item(&self) -> Item {
        self.more.item.clone()
    }

    /// The tooltip's bubble: (shown, text).
    #[allow(dead_code, reason = "read by the tests")]
    pub(crate) fn tooltip_shown(&self) -> (bool, String) {
        (
            self.tooltip.bubble.visible.get_untracked(),
            self.tooltip.text.get_untracked(),
        )
    }

    /// The Repeater's delegates for the items shown.
    fn rebuild(self: &Rc<Self>, shown: &[TrayItem]) {
        for old in self.buttons.borrow_mut().drain(..) {
            old.item.destroy();
        }
        let theme = self.shell.theme.clone();
        let made: Vec<Rc<TrayButton>> = shown
            .iter()
            .enumerate()
            .map(|(index, tray_item)| {
                let button = TrayButton::new(
                    &self.shell,
                    &self.profile,
                    &self.dims,
                    &self.button_target,
                    &theme,
                    tray_item.clone(),
                );
                // The buttons come before the "more" button.
                self.row.insert_child(index, &button.item);
                self.wire(&button);
                button
            })
            .collect();
        *self.buttons.borrow_mut() = made;
    }

    /// The delegate's keys, hover, taps and wheel.
    fn wire(self: &Rc<Self>, button: &Rc<TrayButton>) {
        let weak = Rc::downgrade(self);
        let button_weak = Rc::downgrade(button);
        {
            let (weak, button_weak) = (weak.clone(), button_weak.clone());
            button
                .item
                .on_key(move |event| {
                    let (Some(buttons), Some(button)) = (weak.upgrade(), button_weak.upgrade())
                    else {
                        return false;
                    };
                    if !is_press(event) {
                        return false;
                    }
                    let pressed = match event.keysym {
                        Keysym::SPACE | Keysym::RETURN => tray_items::LEFT_BUTTON,
                        Keysym::MENU => tray_items::RIGHT_BUTTON,
                        _ => return false,
                    };
                    let rect = window_rect(&button.item);
                    buttons.press(&button.tray_item, pressed, rect, true);
                    true
                })
                .detach();
        }
        {
            let (weak, button_weak) = (weak.clone(), button_weak.clone());
            button
                .hover
                .hovered
                .on_change(move |&hovered| {
                    let (Some(buttons), Some(button)) = (weak.upgrade(), button_weak.upgrade())
                    else {
                        return;
                    };
                    if hovered {
                        let text = tray_items::tooltip(Some(&button.tray_item.to_logic()));
                        buttons.follow(Some(button.item.clone()), &text);
                    } else {
                        buttons.follow(
                            None,
                            &tray_items::tooltip(Some(&button.tray_item.to_logic())),
                        );
                    }
                })
                .detach();
        }
        {
            // A finger's tap comes as the primary button, which trayItems.js takes as the left one.
            let (weak, button_weak) = (weak.clone(), button_weak.clone());
            button
                .tap
                .tapped
                .connect(move |event| {
                    let (Some(buttons), Some(button)) = (weak.upgrade(), button_weak.upgrade())
                    else {
                        return;
                    };
                    let rect = window_rect(&button.item);
                    let pressed = match event.button {
                        hypertk::input::Button::Secondary => tray_items::RIGHT_BUTTON,
                        hypertk::input::Button::Tertiary => tray_items::MIDDLE_BUTTON,
                        _ => tray_items::LEFT_BUTTON,
                    };
                    buttons.press(&button.tray_item, pressed, rect, false);
                })
                .detach();
        }
        {
            let (weak, button_weak) = (weak, button_weak);
            button
                .wheel
                .wheel
                .connect(move |event| {
                    let (Some(buttons), Some(button)) = (weak.upgrade(), button_weak.upgrade())
                    else {
                        return;
                    };
                    let (x, y) = event.angle_delta;
                    let horizontal = x.abs() > y.abs();
                    buttons.tray.scroll(
                        &button.tray_item.key,
                        if horizontal { x } else { y },
                        horizontal,
                    );
                })
                .detach();
        }
    }

    /// `more.openList(fromKeyboard)`: the items that do not fit, as a list in the item menu.
    fn open_list(self: &Rc<Self>, from_keyboard: bool) {
        let rect = window_rect(&self.more.item);
        let actions = self
            .overflow_items
            .get_untracked()
            .into_iter()
            .map(|tray_item| {
                let run = {
                    let (weak, tray_item) = (Rc::downgrade(self), tray_item.clone());
                    Rc::new(move || {
                        if let Some(buttons) = weak.upgrade() {
                            buttons.press(&tray_item, tray_items::LEFT_BUTTON, rect, from_keyboard);
                        }
                    }) as Rc<dyn Fn()>
                };
                let context_run = tray_item.has_menu.then(|| {
                    let (weak, tray_item) = (Rc::downgrade(self), tray_item.clone());
                    Rc::new(move || {
                        if let Some(buttons) = weak.upgrade() {
                            buttons.press(
                                &tray_item,
                                tray_items::RIGHT_BUTTON,
                                rect,
                                from_keyboard,
                            );
                        }
                    }) as Rc<dyn Fn()>
                });
                let (icon_name, icon_source) = icon_of(&tray_item);
                MenuAction {
                    label: tray_items::name(Some(&tray_item.to_logic())),
                    icon_name,
                    icon_source,
                    run: Some(run),
                    context_run,
                    ..MenuAction::default()
                }
            })
            .collect();
        self.shell.shell_state.request_item_menu(
            &self.screen_name,
            MenuItem::default(),
            MenuSource {
                host: "shade".to_owned(),
                title: String::new(),
                actions,
                rect,
                from_keyboard,
                ..MenuSource::default()
            },
        );
    }

    /// The item's menu opened (QsMenuOpener's `menu`).
    fn open_menu(&self, key: &str) -> Option<Rc<TrayMenu>> {
        #[cfg(test)]
        if let Some(source) = self.menu_override.borrow().clone() {
            return source(key);
        }
        self.tray.menu(key)
    }

    /// `menus.openRoot(item, at, keyboard)`.
    fn open_root(&self, item: &TrayItem, at: Rect, keyboard: bool) {
        {
            let mut menus = self.menus.borrow_mut();
            menus.stack.clear();
            menus.entry = None;
            menus.root = if item.has_menu {
                self.open_menu(&item.key)
            } else {
                None
            };
            menus.tray_item = Some(item.clone());
            menus.title = tray_items::name(Some(&item.to_logic()));
            menus.rect = at;
            menus.from_keyboard = keyboard;
        }
        self.wait();
    }

    /// `menus.openSubmenu(child, label)`: `entry` is the id of an entry of the menu shown.
    fn open_submenu(&self, entry: i32, label: &str) {
        {
            let mut menus = self.menus.borrow_mut();
            let Some(current) = menus.entry.clone().or_else(|| menus.root.clone()) else {
                return;
            };
            let child = current.submenu(entry);
            let above = (menus.entry.take(), std::mem::take(&mut menus.title));
            menus.stack.push(above);
            menus.entry = Some(child);
            menus.title = label.to_owned();
        }
        self.wait();
    }

    /// `menus.back()`.
    fn back(&self) {
        {
            let mut menus = self.menus.borrow_mut();
            let Some((entry, title)) = menus.stack.pop() else {
                return;
            };
            menus.entry = entry;
            menus.title = title;
        }
        self.wait();
    }

    /// `menus.wait()`: the menu shows once its entries have come.
    fn wait(&self) {
        self.menus.borrow_mut().waiting = true;
        self.settle.restart();
        self.watch_entries();
        let weak = self.weak_self();
        self.show_later.call(move || {
            if let Some(buttons) = weak.upgrade() {
                buttons.show();
            }
        });
    }

    /// A weak handle of this.
    fn weak_self(&self) -> Weak<TrayButtons> {
        self.this.clone()
    }

    /// The Connections to the shown opener's entries: they may come after the menu was asked for.
    fn watch_entries(&self) {
        let opener = {
            let menus = self.menus.borrow();
            menus.entry.clone().or_else(|| menus.root.clone())
        };
        let watch = opener.map(|opener| {
            let weak = self.weak_self();
            let entries = opener.entries.on_change(move |_| {
                if let Some(buttons) = weak.upgrade() {
                    buttons.show();
                }
            });
            let weak = self.weak_self();
            let loaded = opener.loaded.on_change(move |_| {
                if let Some(buttons) = weak.upgrade() {
                    buttons.show();
                }
            });
            hypertk::Subscription::new(move || {
                drop(entries);
                drop(loaded);
            })
        });
        self.menus.borrow_mut().watch = watch;
    }

    /// `menus.release(shown)`: lets go of the app's menu once the menu numbered `shown` has closed, unless another of
    /// the tray's is coming or has taken its place.
    fn release(&self, shown: u64) {
        let mut menus = self.menus.borrow_mut();
        if menus.waiting || shown != menus.serial {
            return;
        }
        menus.stack.clear();
        menus.entry = None;
        menus.root = None;
        menus.tray_item = None;
        menus.watch = None;
    }

    /// `menus.show()`.
    fn show(&self) {
        let (opener, title, rect, from_keyboard, above) = {
            let menus = self.menus.borrow();
            if !menus.waiting {
                return;
            }
            let opener = menus.entry.clone().or_else(|| menus.root.clone());
            (
                opener,
                menus.title.clone(),
                menus.rect,
                menus.from_keyboard,
                !menus.stack.is_empty(),
            )
        };
        let Some(opener) = opener else {
            return;
        };
        let entries = opener.entries.get_untracked();
        if entries.is_empty() {
            return;
        }
        self.menus.borrow_mut().waiting = false;
        self.settle.stop();
        let weak = self.weak_self();
        let mut actions = Vec::new();
        if above {
            let back = weak.clone();
            actions.push(MenuAction {
                label: "Back".to_owned(),
                icon: "arrow_back".to_owned(),
                run: Some(Rc::new(move || {
                    if let Some(buttons) = back.upgrade() {
                        buttons.back();
                    }
                })),
                ..MenuAction::default()
            });
            actions.push(MenuAction {
                separator: true,
                ..MenuAction::default()
            });
        }
        let logic: Vec<Option<tray_items::MenuEntry>> =
            entries.iter().map(|entry| Some(entry.to_logic())).collect();
        for row in tray_items::menu_rows(&logic) {
            if row.separator {
                actions.push(MenuAction {
                    separator: true,
                    ..MenuAction::default()
                });
                continue;
            }
            let child = entries[row.entry].id;
            let label = row.label.clone();
            let run: Rc<dyn Fn()> = if row.submenu {
                let weak = weak.clone();
                Rc::new(move || {
                    if let Some(buttons) = weak.upgrade() {
                        buttons.open_submenu(child, &label);
                    }
                })
            } else {
                let opener = opener.clone();
                Rc::new(move || opener.trigger(child))
            };
            let (icon_name, icon_source) = entry_icon(&row.icon_source);
            actions.push(MenuAction {
                label: row.label,
                icon: row.icon,
                icon_name,
                icon_source,
                enabled: row.enabled,
                submenu: row.submenu,
                run: Some(run),
                ..MenuAction::default()
            });
        }
        let shown = {
            let mut menus = self.menus.borrow_mut();
            menus.serial += 1;
            menus.serial
        };
        let closed: Rc<dyn Fn()> = {
            let weak = weak.clone();
            Rc::new(move || {
                let weak = weak.clone();
                let Some(buttons) = weak.upgrade() else {
                    return;
                };
                buttons.release_later.call(move || {
                    if let Some(buttons) = weak.upgrade() {
                        buttons.release(shown);
                    }
                });
            })
        };
        self.shell.shell_state.request_item_menu(
            &self.screen_name,
            MenuItem::default(),
            MenuSource {
                host: "shade".to_owned(),
                title,
                actions,
                rect,
                from_keyboard,
                closed: Some(closed),
                ..MenuSource::default()
            },
        );
    }

    /// `tooltip.follow(item, label)`.
    fn follow(&self, target: Option<Item>, label: &str) {
        let showing = target.is_some() && !label.is_empty();
        *self.tooltip.target.borrow_mut() = target;
        self.tooltip.text.set(label.to_owned());
        if showing {
            self.tooltip.delay.restart();
        } else {
            self.tooltip.delay.stop();
            self.tooltip.bubble.visible.set(false);
        }
    }

    /// `delay.onTriggered`: the bubble below its target, on the window's content item.
    fn show_tooltip(&self) {
        let Some(target) = self.tooltip.target.borrow().clone() else {
            self.tooltip.bubble.visible.set(false);
            return;
        };
        let bubble = &self.tooltip.bubble;
        let parent = self
            .item
            .window()
            .map(|window| window.content_item())
            .unwrap_or_else(|| self.item.clone());
        if bubble.parent().as_ref() != Some(&parent) {
            bubble.set_parent(Some(&parent));
        }
        let width = bubble.width.get_untracked();
        let center = target
            .map_to_item(
                Point::new(target.width.get_untracked() / 2.0, 0.0),
                Some(&parent),
            )
            .x;
        let x = (center - width / 2.0)
            .min(parent.width.get_untracked() - width)
            .max(0.0);
        let below = target
            .map_to_item(
                Point::new(0.0, target.height.get_untracked()),
                Some(&parent),
            )
            .y;
        bubble.x.set(x);
        bubble.y.set(below + self.profile.dp(4.0) as f32);
        bubble.visible.set(true);
    }
}

impl Drop for TrayButtons {
    fn drop(&mut self) {
        self.tooltip.bubble.destroy();
    }
}

impl TrayButton {
    fn new(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        dims: &Memo<Dimensions>,
        button_target: &Prop<f64>,
        theme: &Rc<Theme>,
        tray_item: TrayItem,
    ) -> Rc<TrayButton> {
        let _ = shell;
        let item = Item::new();
        cloned!(button_target => item.width.bind(move || button_target.get() as f32));
        cloned!(button_target => item.height.bind(move || button_target.get() as f32));
        item.active_focus_on_tab().set(true);
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        accessible
            .name
            .set(tray_items::name(Some(&tray_item.to_logic())));

        let face = Rectangle::new();
        item.add_child(&face);
        face.anchors().center_in(Some(&item));
        cloned!(profile, dims => face.width.bind(move || profile.dp(dims.get().toolbar_button) as f32));
        {
            let width = face.width.clone();
            face.height.bind(move || width.get());
        }
        {
            let height = face.height.clone();
            face.radius.bind(move || height.get() / 2.0);
        }
        let image = Image::new();
        face.add_child(&image);
        image.anchors().center_in(Some(&face));
        cloned!(profile, dims => image.width.bind(move || profile.dp(dims.get().toolbar_icon) as f32));
        {
            let width = image.width.clone();
            image.height.bind(move || width.get());
        }
        image.source.set(tray_item.icon.clone());
        {
            let (width, height) = (image.width.clone(), image.height.clone());
            image
                .source_size
                .bind(move || Some(Size::new(width.get() * 2.0, height.get() * 2.0)));
        }
        image.fill_mode.set(FillMode::PreserveAspectFit);
        image.smooth.set(true);

        let ring = Rectangle::new();
        item.add_child(&ring);
        ring.anchors().center_in(Some(&item));
        {
            let (width, profile) = (face.width.clone(), profile.clone());
            ring.width
                .bind(move || width.get() + profile.dp(6.0) as f32);
        }
        {
            let (height, profile) = (face.height.clone(), profile.clone());
            ring.height
                .bind(move || height.get() + profile.dp(6.0) as f32);
        }
        {
            let height = ring.height.clone();
            ring.radius.bind(move || height.get() / 2.0);
        }
        ring.color.set(Color::TRANSPARENT);
        cloned!(profile => ring.border_width.bind(move || profile.dp(2.0) as f32));
        cloned!(theme => ring.border_color.bind(move || theme.secondary.get()));
        {
            let focus = item.active_focus();
            ring.visible.bind(move || focus.get());
        }

        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        // The press is the button's alone (Widgets/ItemMenu.qml's rows say why).
        let tap = TapHandler::new(&item);
        tap.accepted_buttons.set(Buttons(1 | 2 | 4));
        tap.gesture_policy.set(GesturePolicy::ReleaseWithinBounds);
        let wheel = WheelHandler::new(&item);
        wheel
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::Mouse) | DeviceSet::of(DeviceClass::TouchPad));
        {
            let (theme, pressed, hovered) =
                (theme.clone(), tap.pressed.clone(), hover.hovered.clone());
            face.color.bind(move || {
                let alpha = if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                };
                Theme::with_alpha(theme.surface_text.get(), alpha)
            });
        }
        Rc::new(TrayButton {
            item,
            tray_item,
            face,
            image,
            ring,
            hover,
            tap,
            wheel,
        })
    }
}

impl MoreButton {
    fn new(
        shell: &Shell,
        profile: &Rc<ScreenProfile>,
        dims: &Memo<Dimensions>,
        button_target: &Prop<f64>,
        theme: &Rc<Theme>,
    ) -> MoreButton {
        let item = Item::new();
        cloned!(button_target => item.width.bind(move || button_target.get() as f32));
        cloned!(button_target => item.height.bind(move || button_target.get() as f32));
        let accessible = item.accessible();
        accessible.role.set(Role::Button);
        accessible.name.set("More tray icons".to_owned());
        let face = Rectangle::new();
        item.add_child(&face);
        face.anchors().center_in(Some(&item));
        cloned!(profile, dims => face.width.bind(move || profile.dp(dims.get().toolbar_button) as f32));
        {
            let width = face.width.clone();
            face.height.bind(move || width.get());
        }
        {
            let height = face.height.clone();
            face.radius.bind(move || height.get() / 2.0);
        }
        let glyph = Icon::new(shell);
        face.add_child(&glyph.item);
        glyph.item.anchors().center_in(Some(&face));
        glyph.name.set("more_horiz".to_owned());
        cloned!(profile, dims => glyph.size.bind(move || profile.dp(dims.get().toolbar_icon)));
        cloned!(theme => glyph.color.bind(move || theme.surface_text.get()));
        let hover = HoverHandler::new(&item);
        hover.cursor_shape.set(Some(CursorShape::Pointer));
        let tap = TapHandler::new(&item);
        tap.gesture_policy.set(GesturePolicy::ReleaseWithinBounds);
        {
            let (theme, pressed, hovered) =
                (theme.clone(), tap.pressed.clone(), hover.hovered.clone());
            face.color.bind(move || {
                let alpha = if pressed.get() {
                    0.12
                } else if hovered.get() {
                    0.08
                } else {
                    0.0
                };
                Theme::with_alpha(theme.surface_text.get(), alpha)
            });
        }
        MoreButton {
            item,
            face,
            glyph,
            hover,
            tap,
        }
    }
}

impl Tooltip {
    fn new(shell: &Shell, profile: &Rc<ScreenProfile>, theme: &Rc<Theme>) -> Tooltip {
        let delay = Timer::new();
        delay.interval.set(Duration::from_millis(TOOLTIP_DELAY_MS));
        let text = Prop::new(String::new());
        let bubble = Rectangle::new();
        bubble.visible.set(false);
        bubble.z.set(1000.0);
        cloned!(profile => bubble.radius.bind(move || profile.surface_radius(4.0) as f32));
        cloned!(theme => bubble.color.bind(move || theme.inverse_surface.get()));
        let label = icon::text(shell);
        bubble.add_child(&label);
        label.anchors().center_in(Some(&bubble));
        {
            let (implicit, profile) = (label.implicit_width.clone(), profile.clone());
            label
                .width
                .bind(move || implicit.get().min(profile.dp(224.0) as f32));
        }
        label.elide.set(Elide::End);
        cloned!(text => label.text.bind(move || text.get()));
        cloned!(theme => label.color.bind(move || theme.inverse_surface_text.get()));
        cloned!(profile => label.font_size.bind(move || icon::pixel_size(profile.dp(12.0))));
        {
            let (implicit, profile) = (label.implicit_width.clone(), profile.clone());
            bubble.width.bind(move || {
                (profile.dp(240.0) as f32).min(implicit.get() + profile.dp(16.0) as f32)
            });
        }
        {
            let (implicit, profile) = (label.implicit_height.clone(), profile.clone());
            bubble
                .height
                .bind(move || implicit.get() + profile.dp(8.0) as f32);
        }
        Tooltip {
            target: RefCell::new(None),
            text,
            delay,
            bubble,
            label,
        }
    }
}

/// `windowRect(item)`: the item's rectangle in the shade window's coordinates.
fn window_rect(item: &Item) -> Rect {
    let origin = item.map_to_item(Point::new(0.0, 0.0), None);
    Rect::new(
        f64::from(origin.x),
        f64::from(origin.y),
        f64::from(item.width.get_untracked()),
        f64::from(item.height.get_untracked()),
    )
}

/// A tray item's icon for the item menu's row: (`iconName`, `iconSource`): a theme name, or a file's path; pixel data
/// has no text form.
fn icon_of(item: &TrayItem) -> (String, String) {
    match &item.icon {
        Some(hypertk::image::ImageSource::Path(path)) => {
            (String::new(), path.display().to_string())
        }
        Some(hypertk::image::ImageSource::Icon(name)) => (name.clone(), String::new()),
        _ => (String::new(), String::new()),
    }
}

/// A menu entry's icon text (`trayItems.menuRow`'s `iconSource`) for the item menu's row: (`iconName`, `iconSource`): a
/// path stays a source, anything else is a theme name.
fn entry_icon(text: &str) -> (String, String) {
    if text.is_empty() {
        (String::new(), String::new())
    } else if text.starts_with('/') || text.starts_with("file://") {
        (String::new(), text.to_owned())
    } else {
        (text.to_owned(), String::new())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hypertk::core::EventLoop;
    use hypertk::input::{Button, MotionAction, Scroll, ScrollSource};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::core::shell_state::ItemMenuRequest;
    use crate::services::tray::TrayMenuEntry;

    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
    const TARGET: f64 = 40.0;

    struct Fixture {
        event_loop: EventLoop,
        shell: Shell,
        window: HeadlessWindow,
        buttons: Rc<TrayButtons>,
        requests: Rc<RefCell<Vec<ItemMenuRequest>>>,
    }

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn item(key: &str, title: &str, status: i32, only_menu: bool, has_menu: bool) -> TrayItem {
        TrayItem {
            key: key.to_owned(),
            id: format!("{key}-id"),
            title: title.to_owned(),
            status,
            icon: Some(hypertk::image::ImageSource::Icon(
                "application-x-executable".to_owned(),
            )),
            tooltip_title: format!("{title} tip"),
            only_menu,
            has_menu,
        }
    }

    fn fixture(items: Vec<TrayItem>) -> Fixture {
        let event_loop = EventLoop::new().expect("an event loop");
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(POINTER.to_owned()),
            screen_names: vec!["DP-1".to_owned()],
            ..HeadlessOptions::default()
        });
        shell.services.tray.items.set(items);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("DP-1", 1280.0, 720.0, 1.0));
        let dims = Prop::new(hyper_shell_logic::shade::shade_layout::dimensions(true)).read_only();
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let buttons = TrayButtons::new(&shell, profile, dims, TARGET);
        buttons.max_width.set(1000.0);
        window.content_item().add_child(&buttons.item);
        buttons.item.x.set(100.0);
        buttons.item.y.set(20.0);
        let requests = Rc::new(RefCell::new(Vec::new()));
        {
            let requests = requests.clone();
            shell
                .shell_state
                .item_menu_requested
                .connect(move |request| requests.borrow_mut().push(request.clone()))
                .detach();
        }
        window.frame(ms(16));
        Fixture {
            event_loop,
            shell,
            window,
            buttons,
            requests,
        }
    }

    fn run_for(event_loop: &EventLoop, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < deadline {
            event_loop
                .dispatch(Some(Duration::from_millis(5)))
                .expect("the loop");
        }
    }

    fn center(item: &Item) -> Point {
        item.map_to_item(
            Point::new(
                item.width.get_untracked() / 2.0,
                item.height.get_untracked() / 2.0,
            ),
            None,
        )
    }

    fn labels(request: &ItemMenuRequest) -> Vec<String> {
        request
            .source
            .actions
            .iter()
            .map(|action| {
                if action.separator {
                    "---".to_owned()
                } else {
                    action.label.clone()
                }
            })
            .collect()
    }

    #[test]
    fn passive_items_are_left_out_and_what_does_not_fit_waits_behind_more() {
        let f = fixture(vec![
            item("a", "Alpha", 1, false, true),
            item("p", "Passive", 0, false, true),
            item("b", "Beta", 2, false, false),
            item("c", "Gamma", 1, true, true),
        ]);
        let keys =
            |items: Vec<TrayItem>| items.into_iter().map(|item| item.key).collect::<Vec<_>>();
        assert_eq!(keys(f.buttons.items.get()), ["a", "b", "c"]);
        assert_eq!(
            f.buttons.fit.get(),
            Split {
                shown: 3,
                overflow: 0
            }
        );
        assert!(!f.buttons.more.item.visible.get());
        // trayItems.split(3, 100, 40, s) for a spacing s of a few px: three need 120 + 2s, so 1 button and "more"
        // take the floor((100 + s) / (40 + s)) = 2 places.
        f.buttons.max_width.set(100.0);
        assert_eq!(
            f.buttons.fit.get(),
            Split {
                shown: 1,
                overflow: 2
            }
        );
        assert_eq!(keys(f.buttons.shown_items.get()), ["a"]);
        assert_eq!(keys(f.buttons.overflow_items.get()), ["b", "c"]);
        assert!(f.buttons.more.item.visible.get());
        assert_eq!(
            f.buttons.button_items().len(),
            1,
            "the Repeater follows the shown items"
        );
        assert_eq!(
            f.buttons.button_items()[0].1.accessible().name.get(),
            "Alpha",
            "named as trayItems.name"
        );
        // Room for nothing: everything behind "more".
        f.buttons.max_width.set(0.0);
        assert_eq!(
            f.buttons.fit.get(),
            Split {
                shown: 0,
                overflow: 3
            }
        );
    }

    #[test]
    fn each_button_does_what_trayitems_press_action_says() {
        let f = fixture(vec![
            item("a", "Alpha", 1, false, false),
            item("m", "Menu only", 1, true, false),
        ]);
        let tray = &f.shell.services.tray;
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0);
        let items = f.buttons.items.get();
        let (a, m) = (items[0].clone(), items[1].clone());
        f.buttons.press(&a, tray_items::LEFT_BUTTON, rect, false);
        f.buttons.press(&a, tray_items::MIDDLE_BUTTON, rect, false);
        f.buttons.press(&a, tray_items::RIGHT_BUTTON, rect, false);
        f.buttons.press(&m, tray_items::MIDDLE_BUTTON, rect, false);
        f.buttons.press(&m, tray_items::LEFT_BUTTON, rect, false);
        assert_eq!(tray.recorded(), ["activate a", "secondary a"]);
        run_for(&f.event_loop, 30);
        assert!(f.requests.borrow().is_empty(), "no menu to open");
    }

    #[test]
    fn a_menu_shows_its_entries_in_the_shade_and_runs_them() {
        let f = fixture(vec![item("a", "Alpha", 1, false, true)]);
        let root = TrayMenu::headless(vec![
            TrayMenuEntry {
                id: 3,
                enabled: true,
                text: "_Open".to_owned(),
                ..TrayMenuEntry::default()
            },
            TrayMenuEntry {
                id: 4,
                is_separator: true,
                ..TrayMenuEntry::default()
            },
            TrayMenuEntry {
                id: 5,
                enabled: false,
                text: "More".to_owned(),
                has_children: true,
                ..TrayMenuEntry::default()
            },
        ]);
        {
            let root = root.clone();
            *f.buttons.menu_override.borrow_mut() =
                Some(Rc::new(move |key: &str| (key == "a").then(|| root.clone())));
        }
        let a = f.buttons.items.get()[0].clone();
        let rect = Rect::new(10.0, 20.0, 40.0, 40.0);
        f.buttons.press(&a, tray_items::RIGHT_BUTTON, rect, true);
        assert!(
            f.requests.borrow().is_empty(),
            "shown on the loop's next iteration (Qt.callLater)"
        );
        run_for(&f.event_loop, 30);
        let request = f.requests.borrow().last().cloned().expect("the menu");
        assert_eq!(request.screen, "DP-1");
        assert_eq!(request.source.host, "shade");
        assert_eq!(request.source.title, "Alpha");
        assert_eq!(request.source.rect, rect);
        assert!(request.source.from_keyboard);
        assert_eq!(labels(&request), ["Open", "---", "More"]);
        assert!(!request.source.actions[2].enabled);
        assert!(request.source.actions[2].submenu);
        (request.source.actions[0].run.as_ref().expect("a run"))();
        assert_eq!(root.recorded(), ["trigger 3"]);
        // A submenu: a new opener; the headless one has no entries, so nothing shows until the app answers.
        (request.source.actions[2].run.as_ref().expect("a run"))();
        run_for(&f.event_loop, 30);
        assert_eq!(root.recorded(), ["submenu 5"]);
        assert_eq!(f.requests.borrow().len(), 1);
        // The menu's closing lets go of it (on the next iteration), unless another is coming.
        (request.source.closed.as_ref().expect("closed"))();
        run_for(&f.event_loop, 30);
        assert!(f.buttons.menus.borrow().waiting, "the submenu still waits");
        // An app that answers with no entries opens nothing: after 2 s the wait ends and the menus are let go.
        run_for(&f.event_loop, 2100);
        let menus = f.buttons.menus.borrow();
        assert!(!menus.waiting);
        assert!(menus.tray_item.is_none() && menus.root.is_none() && menus.stack.is_empty());
    }

    #[test]
    fn the_overflow_list_runs_main_actions_and_menus() {
        let f = fixture(vec![
            item("a", "Alpha", 1, false, true),
            item("b", "Beta", 1, false, false),
            TrayItem {
                tooltip_title: "Gamma tip".to_owned(),
                ..item("c", "", 1, false, true)
            },
        ]);
        f.buttons.max_width.set(0.0);
        f.window.frame(ms(32));
        f.buttons.open_list(false);
        let request = f.requests.borrow().last().cloned().expect("the list");
        assert_eq!(request.source.host, "shade");
        assert_eq!(request.source.title, "");
        // trayItems.name: the title, else the tooltip's title.
        assert_eq!(labels(&request), ["Alpha", "Beta", "Gamma tip"]);
        assert_eq!(
            request.source.actions[0].icon_name,
            "application-x-executable"
        );
        assert!(request.source.actions[0].context_run.is_some());
        assert!(
            request.source.actions[1].context_run.is_none(),
            "no menu, no right click"
        );
        (request.source.actions[1].run.as_ref().expect("a run"))();
        assert_eq!(f.shell.services.tray.recorded(), ["activate b"]);
    }

    #[test]
    fn clicks_middle_clicks_and_the_wheel_reach_the_item() {
        let f = fixture(vec![item("a", "Alpha", 1, false, false)]);
        let (_, button) = f.buttons.button_items()[0].clone();
        let at = center(&button);
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(100));
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(150));
        f.window
            .mouse(MotionAction::Down, Button::Tertiary, at, ms(600));
        f.window
            .mouse(MotionAction::Up, Button::Tertiary, at, ms(650));
        f.window.scroll(
            DeviceClass::Mouse,
            at,
            Scroll {
                source: ScrollSource::Wheel,
                delta: Point::new(0.0, 15.0),
                value120: (0, 120),
                stop: false,
                inverted: false,
            },
            ms(1200),
        );
        // A notch down is an angle delta of -120 (QML's sign: positive up).
        assert_eq!(
            f.shell.services.tray.recorded(),
            ["activate a", "secondary a", "scroll a -120 false"]
        );
    }

    #[test]
    fn the_tooltip_shows_after_600_ms_of_hover() {
        let f = fixture(vec![item("a", "Alpha", 1, false, false)]);
        let (_, button) = f.buttons.button_items()[0].clone();
        let at = center(&button);
        f.window
            .motion(MotionAction::HoverEnter, DeviceClass::Mouse, at, ms(100));
        f.window
            .motion(MotionAction::HoverMove, DeviceClass::Mouse, at, ms(110));
        assert_eq!(f.buttons.tooltip_shown(), (false, "Alpha tip".to_owned()));
        run_for(&f.event_loop, 700);
        assert_eq!(f.buttons.tooltip_shown(), (true, "Alpha tip".to_owned()));
        // A press hides it.
        f.buttons.press(
            &f.buttons.items.get()[0],
            tray_items::LEFT_BUTTON,
            Rect::default(),
            false,
        );
        assert!(!f.buttons.tooltip_shown().0);
    }
}
