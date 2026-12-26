// hyper-shell, no QML counterpart: what the panel's tray (Modules/Panel/PanelTray.qml) and the shade's tray buttons
// (Modules/Shade/TrayButtons.qml) read from Quickshell.Services.SystemTray (`SystemTray.items` with `id`, `title`,
// `status`, `icon`, `tooltipTitle`, `onlyMenu`, `hasMenu`, `activate()`, `secondaryActivate()`, `scroll()`, `menu`
// through QsMenuOpener), bound in P2 to hypertk-svc-system's StatusNotifier watcher and host and DBusMenu on the session
// bus (docs/SHELL.md, "Services").
//
// PORT: items are snapshots in one tracked list; a menu is a `TrayMenu` the caller keeps while it shows (the QML's
// QsMenuOpener), whose entries follow the app's changes. An icon is the theme name when the item gives one (an icon
// file in the item's `IconThemePath` first), else its pixmap closest to `ICON_SIZE` (encoded as PNG for the toolkit's
// loader); menu entries that are not `visible` are left out, as Quickshell's menu leaves them out.
//
// Owner: p2-core.

use std::cell::RefCell;
use std::path::Path;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::tray_items;
use hypertk::image::ImageSource;
use hypertk::{App, Prop};
use hypertk_dbus::Bus;
use hypertk_svc_system::{
    DbusMenu, MenuEvent, MenuItem, MenuItemKind, Subscription, ToggleState, ToggleType, TrayIcon,
    TrayOptions, TrayStatus,
};

use crate::services::network::spawn_logged;

/// The size (device pixels) a tray item's pixmap is picked for: the panel's icons at the largest scale it shows.
pub const ICON_SIZE: u32 = 64;

/// A tray item (Quickshell's `SystemTrayItem`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayItem {
    /// The item's key for the adapter's methods (its service and object path).
    pub key: String,
    /// `id`.
    pub id: String,
    /// `title`.
    pub title: String,
    /// `status`: 0 passive, 1 active, 2 needs attention (`trayItems.js`' numbers).
    pub status: i32,
    /// `icon`: the icon to show (the attention icon while it needs attention), `None` without one.
    pub icon: Option<ImageSource>,
    /// `tooltipTitle`.
    pub tooltip_title: String,
    /// `onlyMenu` (`ItemIsMenu`).
    pub only_menu: bool,
    /// `hasMenu`.
    pub has_menu: bool,
}

impl TrayItem {
    /// As `trayItems.js` takes it.
    pub fn to_logic(&self) -> tray_items::TrayItem {
        tray_items::TrayItem {
            id: self.id.clone(),
            status: self.status,
            title: self.title.clone(),
            tooltip_title: self.tooltip_title.clone(),
        }
    }

    /// The snapshot of an item of the service.
    fn from_service(item: &hypertk_svc_system::TrayItem) -> TrayItem {
        TrayItem {
            key: item.service(),
            id: item.id(),
            title: item.title(),
            status: match item.status() {
                TrayStatus::Passive => 0,
                TrayStatus::Active => 1,
                TrayStatus::NeedsAttention => 2,
            },
            icon: icon_source(&item.icon()),
            tooltip_title: item.tooltip().title,
            only_menu: item.item_is_menu(),
            has_menu: item.has_menu(),
        }
    }
}

/// The image source of a tray icon: its name (a file of its theme path first, an absolute path as a file), else the
/// pixmap closest to `ICON_SIZE`.
fn icon_source(icon: &TrayIcon) -> Option<ImageSource> {
    if !icon.name.is_empty() {
        if icon.name.starts_with('/') {
            return Some(ImageSource::Path(icon.name.clone().into()));
        }
        if !icon.theme_path.is_empty() {
            for extension in ["png", "svg"] {
                let file = Path::new(&icon.theme_path).join(format!("{}.{extension}", icon.name));
                if file.is_file() {
                    return Some(ImageSource::Path(file));
                }
            }
        }
        return Some(ImageSource::Icon(icon.name.clone()));
    }
    icon.best_pixmap(ICON_SIZE)
        .and_then(|pixmap| crate::services::pixmap_source(&pixmap))
}

/// One entry of a tray item's menu (Quickshell's `QsMenuEntry`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayMenuEntry {
    /// The entry's DBusMenu id.
    pub id: i32,
    pub is_separator: bool,
    pub enabled: bool,
    pub text: String,
    /// `icon`: the entry's icon (a theme name or pixel data), `None` without one.
    pub icon: Option<ImageSource>,
    /// `buttonType`: 0 none, 1 check box, 2 radio button (trayItems.js' numbers).
    pub button_type: i32,
    /// `checkState`: 0 unchecked, 1 partially, 2 checked.
    pub check_state: i32,
    pub has_children: bool,
}

impl TrayMenuEntry {
    /// As `trayItems.js` takes it.
    pub fn to_logic(&self) -> tray_items::MenuEntry {
        tray_items::MenuEntry {
            is_separator: self.is_separator,
            enabled: Some(self.enabled),
            text: Some(self.text.clone()),
            // A theme name or a file stays text for the item menu's row; pixel data has no text form.
            icon: match &self.icon {
                Some(ImageSource::Icon(name)) => Some(name.clone()),
                Some(ImageSource::Path(path)) => Some(path.display().to_string()),
                _ => None,
            },
            button_type: Some(self.button_type),
            check_state: Some(self.check_state),
            has_children: self.has_children,
        }
    }

    /// The entry of a DBusMenu item.
    fn from_service(item: &MenuItem) -> TrayMenuEntry {
        let button_type = match item.toggle_type {
            ToggleType::None => 0,
            ToggleType::Checkmark => 1,
            ToggleType::Radio => 2,
        };
        TrayMenuEntry {
            id: item.id,
            is_separator: item.kind == MenuItemKind::Separator,
            enabled: item.enabled,
            text: item.label.clone(),
            icon: if !item.icon_name.is_empty() {
                Some(ImageSource::Icon(item.icon_name.clone()))
            } else {
                item.icon
                    .as_ref()
                    .and_then(|pixmap| crate::services::pixmap_source(pixmap))
            },
            button_type,
            check_state: match item.toggle_state {
                ToggleState::Off => 0,
                ToggleState::On => 2,
                // DBusMenu's -1 (indeterminate) on a check box or radio button: partially checked.
                ToggleState::Indeterminate if button_type != 0 => 1,
                ToggleState::Indeterminate => 0,
            },
            has_children: item.has_submenu(),
        }
    }
}

/// An open menu or submenu (QsMenuOpener): the entries once the app sent them (empty until then), following the app's
/// changes while the caller keeps it.
pub struct TrayMenu {
    /// `children`: the entries, in order.
    pub entries: Prop<Vec<TrayMenuEntry>>,
    /// The app's menu has come (`AboutToShow` answered and the layout read).
    pub loaded: Prop<bool>,
    backend: RefCell<Option<MenuBackend>>,
    recorded: RefCell<Vec<String>>,
}

/// The app's menu and the item this opener shows the children of.
struct MenuBackend {
    menu: DbusMenu,
    parent: i32,
    _subscription: Subscription,
}

impl TrayMenu {
    /// A menu without backend (tests): fixed entries.
    pub fn headless(entries: Vec<TrayMenuEntry>) -> Rc<TrayMenu> {
        Rc::new(TrayMenu {
            entries: Prop::new(entries),
            loaded: Prop::new(true),
            backend: RefCell::new(None),
            recorded: RefCell::new(Vec::new()),
        })
    }

    /// An opener of `parent`'s children in `menu`: `AboutToShow`, then the entries, following the app's changes.
    fn open(menu: DbusMenu, parent: i32) -> Rc<TrayMenu> {
        let opener = Rc::new(TrayMenu {
            entries: Prop::new(Vec::new()),
            loaded: Prop::new(false),
            backend: RefCell::new(None),
            recorded: RefCell::new(Vec::new()),
        });
        let weak: Weak<TrayMenu> = Rc::downgrade(&opener);
        let subscription = menu.subscribe(move |_change| {
            if let Some(opener) = weak.upgrade() {
                opener.sync();
            }
        });
        *opener.backend.borrow_mut() = Some(MenuBackend {
            menu: menu.clone(),
            parent,
            _subscription: subscription,
        });
        let weak = Rc::downgrade(&opener);
        spawn_logged("tray", async move {
            let result = menu.about_to_show(parent).await.map(drop);
            if let Some(opener) = weak.upgrade() {
                opener.loaded.set(menu.is_loaded());
                opener.sync();
            }
            result
        });
        opener.sync();
        opener
    }

    /// The menu's children into `entries`.
    fn sync(&self) {
        let entries: Vec<TrayMenuEntry> = match &*self.backend.borrow() {
            Some(backend) => backend
                .menu
                .children(backend.parent)
                .iter()
                .filter(|item| item.visible)
                .map(TrayMenuEntry::from_service)
                .collect(),
            None => return,
        };
        let loaded = self
            .backend
            .borrow()
            .as_ref()
            .is_some_and(|backend| backend.menu.is_loaded());
        hypertk::batch(|| {
            self.entries.set(entries);
            if loaded {
                self.loaded.set(true);
            }
        });
    }

    /// The submenu of an entry with children (a new opener pointed at it). Headless: an empty menu, recorded as
    /// `submenu <entry>`.
    pub fn submenu(&self, entry: i32) -> Rc<TrayMenu> {
        let menu = self
            .backend
            .borrow()
            .as_ref()
            .map(|backend| backend.menu.clone());
        match menu {
            Some(menu) => TrayMenu::open(menu, entry),
            None => {
                self.recorded.borrow_mut().push(format!("submenu {entry}"));
                TrayMenu::headless(Vec::new())
            }
        }
    }

    /// `entry.triggered()`: the app runs the entry (DBusMenu's `clicked` event). Headless: recorded as
    /// `trigger <entry>`.
    pub fn trigger(&self, entry: i32) {
        match &*self.backend.borrow() {
            Some(backend) => backend.menu.event(entry, MenuEvent::Clicked, 0),
            None => self.recorded.borrow_mut().push(format!("trigger {entry}")),
        }
    }

    /// Headless: the requests made, one line each, oldest first (taken; p2-core's addition for the menus' tests).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

/// What the adapter is bound to.
enum Backend {
    /// Tests: requests are recorded.
    Headless,
    /// Waiting for the session bus, or it failed.
    Pending,
    /// The StatusNotifier host (and watcher).
    Service {
        tray: hypertk_svc_system::SystemTray,
        _subscription: Subscription,
    },
}

/// The system tray. Without a session bus (or headless): no items.
pub struct SystemTray {
    /// `SystemTray.items`, in the watcher's registration order.
    pub items: Prop<Vec<TrayItem>>,
    recorded: RefCell<Vec<String>>,
    backend: RefCell<Backend>,
}

impl SystemTray {
    /// The StatusNotifier watcher (when no other is running) and host on the session bus.
    pub fn connect(app: &App) -> Rc<SystemTray> {
        let tray = SystemTray::with_backend(Backend::Pending);
        let weak = Rc::downgrade(&tray);
        app.event_loop()
            .spawn_local(async move {
                let bus = match Bus::session().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        log::warn!("tray: the session bus: {error}");
                        return;
                    }
                };
                SystemTray::start(weak, &bus).await;
            })
            .detach();
        tray
    }

    /// Starts the host (and watcher) on `bus` for the adapter behind `weak` (tests: a private bus).
    pub async fn start(weak: Weak<SystemTray>, bus: &Bus) {
        match hypertk_svc_system::SystemTray::start(bus, TrayOptions::default()).await {
            Ok(service) => {
                if let Some(tray) = weak.upgrade() {
                    SystemTray::bind(&tray, service);
                }
            }
            Err(error) => log::warn!("tray: {error}"),
        }
    }

    /// Without backend: tests set `items` and read `recorded`.
    pub fn headless() -> Rc<SystemTray> {
        SystemTray::with_backend(Backend::Headless)
    }

    fn with_backend(backend: Backend) -> Rc<SystemTray> {
        Rc::new(SystemTray {
            items: Prop::new(Vec::new()),
            recorded: RefCell::new(Vec::new()),
            backend: RefCell::new(backend),
        })
    }

    fn bind(this: &Rc<SystemTray>, tray: hypertk_svc_system::SystemTray) {
        let weak = Rc::downgrade(this);
        let subscription = tray.subscribe(move |_change| {
            if let Some(adapter) = weak.upgrade() {
                adapter.sync();
            }
        });
        *this.backend.borrow_mut() = Backend::Service {
            tray,
            _subscription: subscription,
        };
        this.sync();
    }

    fn sync(&self) {
        let items: Vec<TrayItem> = match &*self.backend.borrow() {
            Backend::Service { tray, .. } => {
                tray.items().iter().map(TrayItem::from_service).collect()
            }
            _ => return,
        };
        self.items.set(items);
    }

    /// The service's item of a key.
    fn item(&self, key: &str) -> Option<hypertk_svc_system::TrayItem> {
        match &*self.backend.borrow() {
            Backend::Service { tray, .. } => {
                tray.items().into_iter().find(|item| item.service() == key)
            }
            _ => None,
        }
    }

    /// Records a request of a headless adapter; `false` when the adapter has a backend.
    fn record(&self, line: impl FnOnce() -> String) -> bool {
        if matches!(*self.backend.borrow(), Backend::Headless) {
            self.recorded.borrow_mut().push(line());
            return true;
        }
        false
    }

    /// `activate()` (`Activate(x, y)` at a point of the screen; 0, 0 when none is known). Headless: records
    /// `activate <key>`.
    pub fn activate(&self, item: &str) {
        if self.record(|| format!("activate {item}")) {
            return;
        }
        if let Some(item) = self.item(item) {
            spawn_logged("tray", async move { item.activate(0, 0).await });
        }
    }

    /// `secondaryActivate()`. Headless: records `secondary <key>`.
    pub fn secondary_activate(&self, item: &str) {
        if self.record(|| format!("secondary {item}")) {
            return;
        }
        if let Some(item) = self.item(item) {
            spawn_logged("tray", async move { item.secondary_activate(0, 0).await });
        }
    }

    /// `scroll(delta, horizontal)`. Headless: records `scroll <key> <delta> <horizontal>`.
    pub fn scroll(&self, item: &str, delta: i32, horizontal: bool) {
        if self.record(|| format!("scroll {item} {delta} {horizontal}")) {
            return;
        }
        if let Some(item) = self.item(item) {
            spawn_logged("tray", async move { item.scroll(delta, horizontal).await });
        }
    }

    /// The item's menu (`hasMenu`), opened (`AboutToShow`); `None` without one (headless: `None`).
    pub fn menu(&self, item: &str) -> Option<Rc<TrayMenu>> {
        let menu = self.item(item)?.menu()?;
        Some(TrayMenu::open(menu, 0))
    }

    /// Headless: the requests made, one line each, oldest first (taken).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

#[cfg(test)]
mod tests;
