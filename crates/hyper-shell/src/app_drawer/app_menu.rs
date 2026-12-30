// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/AppMenu.qml
// See LICENSES/Apache-2.0.txt.
//
// The menu follows Launcher3's long press popup (PopupContainerWithArrow, AOSP android17-qpr2-release) as the QML file
// describes it.
//
// An app's menu in all apps: keeping the app in the dock or not (an app item of its own in the dock,
// Core/HomeItems.qml), then the entry's own actions (a new window, a private window, ...). It is Widgets/ItemMenu.qml
// with these actions: it opens next to the app's icon, below it or above it where there is more room; a press anywhere
// else closes it, so does Escape, and the arrow keys and Enter work in it. A long press opens it as the icon lifts
// (Core/DragController.qml's pre-drag); the drag that follows closes it (DrawerContent.qml).
//
// PORT: an app's desktop entry (`app.entry`, Quickshell's `DesktopEntry` with its actions) is
// `HomeItems::entry_of(app.id)`: all apps' items keep the logic's plain entry; `HomeItems.launch(entry, action)` takes
// the action's id. The parent fills the area it gives the menu with `item` (`anchors.fill: parent`).
//
// Owner: p3-drawer-navigation.

use std::rc::Rc;

use hyper_shell_logic::app_drawer::apps_model::AppItem;
use hyper_shell_logic::geometry::Rect;
use hypertk::input::KeyEvent;
use hypertk::{Item, Memo, Prop, Signal, Subscription};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::item_menu::{ItemMenu, MenuAction};

/// An app's menu in all apps (`AppMenu.qml`): "Keep in dock" or "Remove from dock", then the desktop entry's own
/// actions; it is `ItemMenu` with these actions, filling all apps' area (`item`).
pub struct AppMenu {
    pub item: Item,
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub profile: Rc<ScreenProfile>,
    /// `app`: the app whose menu is open.
    pub app: Prop<Option<AppItem>>,
    /// `opened`.
    pub opened: Memo<bool>,
    /// `cardRect`: where the card stands, in this item's coordinates.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub card_rect: Memo<Rect>,
    /// `launched`: an entry's action started something.
    pub launched: Signal<()>,
    /// `menu`.
    pub menu: Rc<ItemMenu>,
    shell: Shell,
    _launched: Subscription,
}

impl AppMenu {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<AppMenu> {
        let item = Item::new();
        item.set_debug_name("AppMenu");
        let menu = ItemMenu::new(shell, profile.clone());
        item.add_child(&menu.item);
        menu.item.anchors().fill(Some(&item));
        let opened = {
            let opened = menu.opened.clone();
            Memo::new(move || opened.get())
        };
        let card_rect = menu.card_rect.clone();
        let launched: Signal<()> = Signal::new();
        let forward = {
            let launched = launched.clone();
            menu.launched.connect(move |()| launched.emit(()))
        };
        Rc::new(AppMenu {
            item,
            app: Prop::new(None),
            opened,
            card_rect,
            launched,
            menu,
            profile,
            shell: shell.clone(),
            _launched: forward,
        })
    }

    /// `actionsFor(app)`: the dock row (`keep`/`keep_off`), then each action of the app's desktop entry
    /// (`HomeItems::entry_of(app.id)`; icon `open_in_new`, `iconName` the action's icon, launching).
    pub fn actions_for(&self, app: &AppItem) -> Vec<MenuAction> {
        let home_items = &self.shell.home_items;
        let entry = home_items.entry_of(&app.id);
        let pinned = home_items.is_app_in_dock(&app.id);
        let toggle = {
            let (home_items, id) = (home_items.clone(), app.id.clone());
            Rc::new(move || home_items.toggle_dock_app(&id)) as Rc<dyn Fn()>
        };
        let mut rows = vec![MenuAction {
            label: if pinned {
                "Remove from dock"
            } else {
                "Keep in dock"
            }
            .to_owned(),
            icon: if pinned { "keep_off" } else { "keep" }.to_owned(),
            icon_name: String::new(),
            launches: false,
            run: Some(toggle),
            ..MenuAction::default()
        }];
        if let Some(entry) = entry {
            for action in &entry.entry().actions {
                let run = {
                    let (home_items, entry, id, screen) = (
                        home_items.clone(),
                        entry.clone(),
                        action.id.clone(),
                        self.profile.screen.name.clone(),
                    );
                    Rc::new(move || home_items.launch(&entry, Some(&id), &screen)) as Rc<dyn Fn()>
                };
                rows.push(MenuAction {
                    label: action.name.clone(),
                    icon: "open_in_new".to_owned(),
                    icon_name: action.icon.clone().unwrap_or_default(),
                    launches: true,
                    run: Some(run),
                    ..MenuAction::default()
                });
            }
        }
        rows
    }

    /// `open(app, rect, fromKeyboard)`: `rect` is the app's cell or icon in this item's coordinates.
    pub fn open(&self, app: AppItem, rect: Rect, from_keyboard: bool) {
        let actions = self.actions_for(&app);
        self.app.set(Some(app));
        self.menu.open(actions, rect, from_keyboard);
    }

    /// `close()`.
    pub fn close(&self) {
        self.menu.close();
    }

    /// `handleKey(event)`: whether the key was the menu's.
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        self.menu.handle_key(event)
    }

    /// `playTap(x, y)`: a tap played in this item's coordinates; whether the menu took it.
    pub fn play_tap(&self, x: f64, y: f64) -> bool {
        self.menu.play_tap(x, y)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hypertk_svc_desktop::DesktopEntry;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::desktop_entries::AppEntry;

    /// A desktop entry parsed from its text, with two actions.
    fn entry() -> AppEntry {
        let text = "[Desktop Entry]\nType=Application\nName=Rig Files\nExec=true\nIcon=folder\n\
                    Actions=new-window;private;\n\n\
                    [Desktop Action new-window]\nName=New Window\nIcon=window-new\nExec=true --new\n\n\
                    [Desktop Action private]\nName=Private Window\nExec=true --private\n";
        let parsed = DesktopEntry::parse(
            text,
            "org.example.RigFiles.desktop",
            std::path::Path::new("/nonexistent/org.example.RigFiles.desktop"),
            None,
        )
        .expect("a desktop entry");
        AppEntry::new(Arc::new(parsed))
    }

    fn app() -> AppItem {
        AppItem {
            id: "org.example.RigFiles".to_owned(),
            name: "Rig Files".to_owned(),
            ..AppItem::default()
        }
    }

    #[test]
    fn the_rows_are_the_dock_row_then_the_entry_s_actions() {
        let shell = ShellContext::headless(HeadlessOptions {
            settings_ready: true,
            ..HeadlessOptions::default()
        });
        shell.services.desktop_entries.set_entries(vec![entry()]);
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let menu = AppMenu::new(&shell, profile);
        let rows = menu.actions_for(&app());
        let texts: Vec<_> = rows
            .iter()
            .map(|row| {
                (
                    row.label.as_str(),
                    row.icon.as_str(),
                    row.icon_name.as_str(),
                    row.launches,
                )
            })
            .collect();
        assert_eq!(
            texts,
            [
                ("Keep in dock", "keep", "", false),
                ("New Window", "open_in_new", "window-new", true),
                ("Private Window", "open_in_new", "", true),
            ]
        );
        // Kept: the row turns into "Remove from dock".
        (rows[0].run.clone().expect("a run"))();
        assert!(shell.home_items.is_app_in_dock("org.example.RigFiles"));
        let rows = menu.actions_for(&app());
        assert_eq!(
            (rows[0].label.as_str(), rows[0].icon.as_str()),
            ("Remove from dock", "keep_off")
        );
        // An app without an entry has the dock row only.
        let other = AppItem {
            id: "org.example.Gone".to_owned(),
            ..AppItem::default()
        };
        assert_eq!(menu.actions_for(&other).len(), 1);
    }

    #[test]
    fn open_shows_the_menu_and_close_hides_it() {
        let shell = ShellContext::headless(HeadlessOptions {
            settings_ready: true,
            ..HeadlessOptions::default()
        });
        shell.services.desktop_entries.set_entries(vec![entry()]);
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let menu = AppMenu::new(&shell, profile);
        menu.item.width.set(1000.0);
        menu.item.height.set(600.0);
        menu.open(app(), Rect::new(100.0, 100.0, 80.0, 100.0), false);
        assert!(menu.opened.get());
        assert_eq!(
            menu.app.get().map(|app| app.id),
            Some("org.example.RigFiles".to_owned())
        );
        assert_eq!(menu.menu.actions.get().len(), 3);
        menu.close();
        assert!(!menu.opened.get());
    }
}
