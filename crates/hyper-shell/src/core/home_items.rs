// Ported from hyper-shell (Apache-2.0):
//   Core/HomeItems.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the model is hyper-shell-logic's `home_items::Model` behind an `Rc`; the settings hold its JSON text
// (`Settings::home_items`); `qsTr` texts are English; desktop entries are the `DesktopEntries` adapter's.
//
// Owner: shell-core. In P1 because the dock's items (Modules/Dock) and its first apps (DockDefaults, through the
// legacy pins) live here, and RunningApps keys apps with `key_of`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hyper_shell_logic::core::folder_names;
use hyper_shell_logic::core::home_grid::Placement;
use hyper_shell_logic::core::home_items::{
    self as items, Container, FolderMade, Item, Kind, Location, Model, Resolved, Where,
};
use hyper_shell_logic::core::launch_order::{self, Times};
use hyper_shell_logic::js;
use hypertk::core::EventLoop;
use hypertk::{Memo, Prop, Signal, Subscription};
use serde_json::Value;

use crate::core::settings::Settings;
use crate::core::shell_state::ShellState;
use crate::services::desktop_entries::{AppEntry, DesktopEntries};

/// The apps and folders placed on the desktop, in the dock and in all apps (Launcher3's model): one model for every
/// screen, kept in `Settings::home_items`. Read it through `model` and the views; change it only through the methods
/// here, each of which writes the settings once with a fresh model. The dock's legacy pins (`Settings::pinned_apps`)
/// are taken into the dock whenever there are any, and the list emptied.
pub struct HomeItems {
    /// `ready`: `Settings.ready` (before that every mutation is refused with
    /// `"HomeItems: the settings are not read yet; the change is dropped"`, warn).
    pub ready: Memo<bool>,
    /// `model`: replaced on every change; read only.
    pub model: Memo<Rc<Model>>,
    /// `changed`: the model changed (by the shell or by the settings), emitted before other bindings on `model`
    /// have caught up.
    pub changed: Signal<()>,
    /// `launched`: `Settings.appsLaunched` as launch times.
    pub launched: Memo<Times>,
    /// `store.model`.
    store: Prop<Rc<Model>>,
    /// `store.written`: the JSON of the model last written to or read from the settings.
    written: RefCell<String>,
    /// `store.committing`: a write of ours is under way.
    committing: Cell<bool>,
    /// `store.pending`: an unplaced item made by createApp or takeOutOfFolder, kept by the change that makes it.
    pending: RefCell<Vec<String>>,
    settings: Rc<Settings>,
    shell_state: Rc<ShellState>,
    desktop_entries: Rc<DesktopEntries>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// The warning of a change refused before the settings are read.
const NOT_READY: &str = "HomeItems: the settings are not read yet; the change is dropped";

/// `Qt.callLater(f)`: on the loop's next iteration (at once without a loop).
fn call_later(f: impl FnOnce() + 'static) {
    match EventLoop::current() {
        Some(event_loop) => event_loop.add_idle(f).detach(),
        None => f(),
    }
}

/// `JSON.stringify` of a model.
fn model_text(model: &Model) -> String {
    serde_json::to_string(model).unwrap_or_default()
}

#[allow(
    dead_code,
    reason = "part of Core/HomeItems.qml's interface, used by P3's desktop, all apps and drag"
)]
impl HomeItems {
    /// Loads the model from the settings (and again whenever `home_items` changes not by a write of this object) and
    /// takes the legacy pins into the dock after the current change (`Qt.callLater(migrate)`).
    pub fn new(
        settings: &Rc<Settings>,
        shell_state: &Rc<ShellState>,
        desktop_entries: &Rc<DesktopEntries>,
    ) -> Rc<HomeItems> {
        let store = Prop::new(Rc::new(items::empty()));
        let ready = {
            let settings = settings.clone();
            Memo::new(move || settings.ready.get())
        };
        let model = {
            let store = store.clone();
            Memo::new(move || store.get())
        };
        let launched = {
            let settings = settings.clone();
            Memo::new(move || {
                settings.apps_launched.with(|launched| {
                    launched
                        .iter()
                        .map(|(key, time)| (key.clone(), *time as f64))
                        .collect()
                })
            })
        };
        let home = Rc::new(HomeItems {
            ready,
            model,
            changed: Signal::new(),
            launched,
            store,
            written: RefCell::new(String::new()),
            committing: Cell::new(false),
            pending: RefCell::new(Vec::new()),
            settings: settings.clone(),
            shell_state: shell_state.clone(),
            desktop_entries: desktop_entries.clone(),
            _subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        // onModelChanged: changed()
        let changed = home.changed.clone();
        subscriptions.push(home.store.on_change(move |_| changed.emit(())));
        // onReadyChanged: load(); Qt.callLater(migrate)
        let weak = Rc::downgrade(&home);
        subscriptions.push(settings.ready.on_change(move |_| {
            if let Some(home) = weak.upgrade() {
                home.load();
                let weak = Rc::downgrade(&home);
                call_later(move || {
                    if let Some(home) = weak.upgrade() {
                        home.migrate();
                    }
                });
            }
        }));
        // Connections { target: Settings; onHomeItemsChanged: load(); onPinnedAppsChanged: Qt.callLater(migrate) }
        let weak = Rc::downgrade(&home);
        subscriptions.push(settings.home_items.on_change(move |_| {
            if let Some(home) = weak.upgrade() {
                home.load();
            }
        }));
        let weak = Rc::downgrade(&home);
        subscriptions.push(settings.pinned_apps.on_change(move |_| {
            let weak = weak.clone();
            call_later(move || {
                if let Some(home) = weak.upgrade() {
                    home.migrate();
                }
            });
        }));
        *home._subscriptions.borrow_mut() = subscriptions;
        // Component.onCompleted: load(); Qt.callLater(migrate)
        home.load();
        let weak = Rc::downgrade(&home);
        call_later(move || {
            if let Some(home) = weak.upgrade() {
                home.migrate();
            }
        });
        home
    }

    /// The model now, untracked (for mutations).
    fn current(&self) -> Rc<Model> {
        self.store.get_untracked()
    }

    /// `keyOf(appId)`: the desktop entry's id in lower case, else the id itself in lower case.
    pub fn key_of(&self, app_id: &str) -> String {
        match self.entry_of(app_id) {
            Some(entry) => entry.id().to_lowercase(),
            None => app_id.to_lowercase(),
        }
    }

    /// `entryOf(appId)`: `DesktopEntries.byId`, else `heuristicLookup`; `None` for an empty id.
    pub fn entry_of(&self, app_id: &str) -> Option<AppEntry> {
        if app_id.is_empty() {
            return None;
        }
        self.desktop_entries
            .by_id(app_id)
            .or_else(|| self.desktop_entries.heuristic_lookup(app_id))
    }

    /// `commit(next)`: writes a model (normalised, pruned of unplaced items but the pending one); false until the
    /// settings are ready.
    pub fn commit(&self, next: Model) -> bool {
        // Unplaced items are garbage, but the one just made here to be placed by the next change.
        let keep = std::mem::take(&mut *self.pending.borrow_mut());
        if !self.settings.ready.get_untracked() {
            log::warn!("{NOT_READY}");
            return false;
        }
        if next == *self.current() {
            return true;
        }
        let keep: Vec<&str> = keep.iter().map(String::as_str).collect();
        let value = serde_json::to_value(&next).unwrap_or(Value::Null);
        let normalized = items::prune(&items::normalize(&value), &keep);
        let text = model_text(&normalized);
        self.store.set(Rc::new(normalized));
        *self.written.borrow_mut() = text.clone();
        self.committing.set(true);
        self.settings.home_items.set(text);
        self.committing.set(false);
        true
    }

    /// `load()`.
    pub fn load(&self) {
        if !self.settings.ready.get_untracked() || self.committing.get() {
            return;
        }
        let value = serde_json::from_str::<Value>(&self.settings.home_items.get_untracked())
            .unwrap_or(Value::Null);
        let loaded = items::normalize(&value);
        let text = model_text(&loaded);
        if text == *self.written.borrow() && text == model_text(&self.current()) {
            return;
        }
        *self.written.borrow_mut() = text;
        self.store.set(Rc::new(loaded));
    }

    /// `item(id)`.
    pub fn item(&self, id: &str) -> Option<Item> {
        items::item(&self.model.get(), id).cloned()
    }

    /// `resolve(id)`: with a folder's apps the most recently launched first.
    pub fn resolve(&self, id: &str) -> Option<Resolved> {
        self.by_launch(items::resolve(&self.model.get(), id))
    }

    /// `byLaunch(resolved)`.
    pub fn by_launch(&self, resolved: Option<Resolved>) -> Option<Resolved> {
        resolved.map(|resolved| self.by_launch_one(resolved))
    }

    fn by_launch_one(&self, resolved: Resolved) -> Resolved {
        if resolved.kind != Kind::Folder {
            return resolved;
        }
        let key_of = |app_id: &str| self.key_of(app_id);
        let entries =
            launch_order::sort_entries(&resolved.entries, &self.launched.get(), Some(&key_of));
        Resolved {
            entries,
            ..resolved
        }
    }

    /// `launch(entry, action)`: home ends on the focused screen, the entry (or its action) starts (a failure is
    /// logged), the launch is recorded.
    pub fn launch(&self, entry: &AppEntry, action: Option<&str>) {
        // An app started from the shell comes over the desktop: home ends on the screen it was started from (the
        // focused one), also when the app only raises a window it already has.
        self.shell_state
            .leave_home(&self.shell_state.focused_screen());
        if let Err(error) = self.desktop_entries.launch(entry, action) {
            log::warn!("{}: {error}", entry.id());
        }
        self.record_launch(entry.id());
    }

    /// `recordLaunch(appId)`.
    pub fn record_launch(&self, app_id: &str) {
        if !self.settings.ready.get_untracked() || app_id.is_empty() {
            return;
        }
        let key = self.key_of(app_id);
        let holding: Vec<String> = items::all_apps_folders(&self.current())
            .into_iter()
            .filter(|folder| {
                folder
                    .entries
                    .iter()
                    .any(|entry| entry.kind == Kind::App && self.key_of(&entry.app) == key)
            })
            .map(|folder| folder.id)
            .collect();
        let holding: Vec<&str> = holding.iter().map(String::as_str).collect();
        self.write_launched(app_id, &holding);
    }

    /// `Settings.appsLaunched = Launch.recorded(Settings.appsLaunched, appId, folderIds, Date.now())`.
    fn write_launched(&self, app_id: &str, folder_ids: &[&str]) {
        let times: Times = self.launched.get_untracked();
        let next =
            launch_order::recorded(&times, app_id, folder_ids, crate::core::now_ms().floor());
        self.settings.apps_launched.set(
            next.into_iter()
                .map(|(key, time)| (key, time as i64))
                .collect(),
        );
    }

    /// `recordFolderUse(folderId)`.
    pub fn record_folder_use(&self, folder_id: &str) {
        if !self.settings.ready.get_untracked() || folder_id.is_empty() {
            return;
        }
        self.write_launched("", &[folder_id]);
    }

    /// `containerOf(id)`.
    pub fn container_of(&self, id: &str) -> Location {
        items::container_of(&self.model.get(), id)
    }

    /// `dock()`: the dock's items in order, resolved (tracked).
    pub fn dock(&self) -> Vec<Resolved> {
        items::dock(&self.model.get())
            .into_iter()
            .map(|resolved| self.by_launch_one(resolved))
            .collect()
    }

    /// `desktop(output)`.
    pub fn desktop(&self, output: &str) -> Vec<Resolved> {
        items::desktop(&self.model.get(), output)
            .into_iter()
            .map(|resolved| self.by_launch_one(resolved))
            .collect()
    }

    /// `allAppsFolders()`.
    pub fn all_apps_folders(&self) -> Vec<Resolved> {
        items::all_apps_folders(&self.model.get())
            .into_iter()
            .map(|resolved| self.by_launch_one(resolved))
            .collect()
    }

    /// `appItemIds(appId)`.
    pub fn app_item_ids(&self, app_id: &str) -> Vec<String> {
        let key_of = |app_id: &str| self.key_of(app_id);
        items::app_item_ids(&self.model.get(), app_id, Some(&key_of))
    }

    /// `createApp(appId)`: a new unplaced app item's id, "" when nothing was written.
    pub fn create_app(&self, app_id: &str) -> String {
        let made = items::create_app(&self.current(), app_id);
        *self.pending.borrow_mut() = vec![made.id.clone()];
        if self.commit(made.model) {
            made.id
        } else {
            String::new()
        }
    }

    /// `placeApp(appId, where)`.
    pub fn place_app(&self, app_id: &str, place: &Where) -> String {
        let made = items::create_app(&self.current(), app_id);
        let next = items::place(&made.model, &made.id, place);
        if next == made.model {
            return String::new();
        }
        if self.commit(next) {
            made.id
        } else {
            String::new()
        }
    }

    /// `remove(id)`.
    pub fn remove(&self, id: &str) {
        self.commit(items::remove(&self.current(), id));
    }

    /// `place(id, where)`.
    pub fn place(&self, id: &str, place: &Where) -> bool {
        let current = self.current();
        let next = items::place(&current, id, place);
        if next == *current {
            return false;
        }
        self.commit(next)
    }

    /// `moveOnDesktop(output, placements)`.
    pub fn move_on_desktop(&self, output: &str, placements: &[Placement]) {
        self.commit(items::move_on_desktop(&self.current(), output, placements));
    }

    /// `insertInDock(id, index)`: -1 appends.
    pub fn insert_in_dock(&self, id: &str, index: i64) -> bool {
        self.place(
            id,
            &Where {
                container: Container::Dock,
                index: Some(index),
                ..Where::default()
            },
        )
    }

    /// `folderNameText(key)`: "Media", "Development", ... ("" for an unknown key).
    pub fn folder_name_text(key: &str) -> &'static str {
        match key {
            "media" => "Media",
            "development" => "Development",
            "education" => "Education",
            "games" => "Games",
            "graphics" => "Graphics",
            "internet" => "Internet",
            "office" => "Office",
            "science" => "Science",
            "settings" => "Settings",
            "system" => "System",
            "tools" => "Tools",
            _ => "",
        }
    }

    /// `suggestFolderName(appIds)`.
    pub fn suggest_folder_name(&self, app_ids: &[String]) -> String {
        let categories: Vec<Vec<String>> = app_ids
            .iter()
            .map(|app_id| {
                self.entry_of(app_id)
                    .map(|entry| entry.categories().to_vec())
                    .unwrap_or_default()
            })
            .collect();
        HomeItems::folder_name_text(folder_names::suggest(&categories)).to_owned()
    }

    /// `folderMade(base, targetId, droppedId)`.
    pub fn folder_made(&self, base: &Model, target_id: &str, dropped_id: &str) -> FolderMade {
        let app_ids: Vec<String> = [items::item(base, target_id), items::item(base, dropped_id)]
            .into_iter()
            .filter_map(|found| match found {
                Some(Item::App { app }) => Some(app.clone()),
                _ => None,
            })
            .collect();
        items::create_folder(
            base,
            target_id,
            dropped_id,
            &self.suggest_folder_name(&app_ids),
        )
    }

    /// `createFolder(targetId, droppedId)`: the folder's id, "" when none was made.
    pub fn create_folder(&self, target_id: &str, dropped_id: &str) -> String {
        let made = self.folder_made(&self.current(), target_id, dropped_id);
        if made.folder_id.is_empty() {
            return String::new();
        }
        if self.commit(made.model) {
            made.folder_id
        } else {
            String::new()
        }
    }

    /// `addToFolder(folderId, id, index)`.
    pub fn add_to_folder(&self, folder_id: &str, id: &str, index: i64) -> bool {
        self.place(
            id,
            &Where {
                container: Container::Folder,
                folder_id: folder_id.to_owned(),
                index: Some(index),
                ..Where::default()
            },
        )
    }

    /// `takeOutOfFolder(id)`.
    pub fn take_out_of_folder(&self, id: &str) {
        *self.pending.borrow_mut() = vec![id.to_owned()];
        self.commit(items::take_out_of_folder(&self.current(), id));
    }

    /// `renameFolder(folderId, name)`.
    pub fn rename_folder(&self, folder_id: &str, name: &str) {
        self.commit(items::rename_folder(
            &self.current(),
            folder_id,
            js::trim(name),
        ));
    }

    /// `removeApp(appId)`.
    pub fn remove_app(&self, app_id: &str) {
        let key_of = |app_id: &str| self.key_of(app_id);
        self.commit(items::remove_app(&self.current(), app_id, Some(&key_of)));
    }

    /// `isAppInDock(appId)`.
    pub fn is_app_in_dock(&self, app_id: &str) -> bool {
        let key_of = |app_id: &str| self.key_of(app_id);
        items::is_app_in_dock(&self.model.get(), app_id, Some(&key_of))
    }

    /// `toggleDockApp(appId)`.
    pub fn toggle_dock_app(&self, app_id: &str) {
        let key_of = |app_id: &str| self.key_of(app_id);
        self.commit(items::toggle_dock_app(
            &self.current(),
            app_id,
            Some(&key_of),
        ));
    }

    /// `fitDesktop(output, columns, rows)`.
    pub fn fit_desktop(&self, output: &str, columns: i32, rows: i32) {
        self.commit(items::fit_desktop(&self.current(), output, columns, rows));
    }

    /// `migrate()`: the legacy pins into the dock, and the list emptied.
    pub fn migrate(&self) {
        let pins = self.settings.pinned_apps.get_untracked();
        if !self.settings.ready.get_untracked() || pins.is_empty() {
            return;
        }
        let pins: Vec<Value> = pins.into_iter().map(Value::String).collect();
        let key_of = |app_id: &str| self.key_of(app_id);
        let result = items::migrate_pinned(&self.current(), &pins, Some(&key_of));
        if result.consumed && self.commit(result.model) {
            self.settings.pinned_apps.set(Vec::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use hyper_shell_logic::core::home_items::{self as items, Container, Item, Kind, Where};

    use crate::context::{HeadlessOptions, Shell, ShellContext};
    use crate::services::desktop_entries::entry_from;

    fn shell(ready: bool) -> Shell {
        let shell = ShellContext::headless(HeadlessOptions {
            settings_ready: ready,
            screen_names: vec!["A".into()],
            ..HeadlessOptions::default()
        });
        shell.services.desktop_entries.set_entries(vec![
            entry_from(
                "org.mozilla.firefox.desktop",
                "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\nStartupWMClass=firefox\n\
                 Categories=Network;WebBrowser;\n",
            ),
            entry_from(
                "org.gnome.Epiphany.desktop",
                "[Desktop Entry]\nType=Application\nName=Web\nExec=epiphany\nCategories=GNOME;Network;WebBrowser;\n",
            ),
            entry_from(
                "org.gnome.Nautilus.desktop",
                "[Desktop Entry]\nType=Application\nName=Files\nExec=nautilus\nCategories=GNOME;Utility;\n",
            ),
        ]);
        shell
    }

    fn dock_apps(shell: &Shell) -> Vec<String> {
        shell
            .home_items
            .dock()
            .into_iter()
            .map(|resolved| match resolved.kind {
                Kind::Folder => format!("folder:{}", resolved.name),
                _ => resolved.app,
            })
            .collect()
    }

    #[test]
    fn keys_are_the_entries_ids_in_lower_case() {
        let shell = shell(true);
        let home = &shell.home_items;
        // keyOf: the entry by id, else by heuristic lookup (StartupWMClass), else the id itself, all in lower case.
        assert_eq!(home.key_of("org.gnome.Nautilus"), "org.gnome.nautilus");
        assert_eq!(home.key_of("firefox"), "org.mozilla.firefox");
        assert_eq!(home.key_of("Unknown.App"), "unknown.app");
        assert_eq!(home.key_of(""), "");
        assert!(home.entry_of("").is_none());
        assert_eq!(home.entry_of("ORG.GNOME.NAUTILUS").unwrap().name(), "Files");
    }

    #[test]
    fn commits_write_the_settings_and_loads_follow_them() {
        let shell = shell(true);
        let home = &shell.home_items;
        let changes = Rc::new(Cell::new(0));
        let counter = changes.clone();
        let _subscription = home
            .changed
            .connect(move |()| counter.set(counter.get() + 1));
        let id = home.place_app(
            "firefox",
            &Where {
                container: Container::Dock,
                index: Some(-1),
                ..Where::default()
            },
        );
        assert_eq!(id, "1");
        assert_eq!(changes.get(), 1);
        assert_eq!(dock_apps(&shell), ["firefox"]);
        // The settings hold the model's JSON.
        let written = shell.settings.home_items.get();
        let model: items::Model = serde_json::from_str(&written).unwrap();
        assert_eq!(model, *home.model.get());
        // A change of the settings from elsewhere is loaded.
        let mut next = (*home.model.get()).clone();
        next.dock.clear();
        shell
            .settings
            .home_items
            .set(serde_json::to_string(&next).unwrap());
        assert_eq!(changes.get(), 2);
        assert!(home.dock().is_empty());
        // Unplaced items are dropped by the next change, but the pending one.
        let made = home.create_app("org.gnome.Nautilus");
        assert!(home.item(&made).is_some());
        let web = home.place_app(
            "org.gnome.Epiphany",
            &Where {
                container: Container::Dock,
                index: Some(-1),
                ..Where::default()
            },
        );
        assert!(home.item(&made).is_none(), "the next change dropped it");
        assert!(home.item(&web).is_some());
        // insertInDock, isAppInDock, toggleDockApp.
        let id = home.create_app("org.gnome.Nautilus");
        assert!(home.insert_in_dock(&id, -1));
        assert!(home.is_app_in_dock("org.gnome.nautilus"));
        home.toggle_dock_app("org.gnome.Nautilus");
        assert!(!home.is_app_in_dock("org.gnome.Nautilus"));
        assert_eq!(
            home.app_item_ids("org.gnome.Nautilus"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn changes_wait_for_the_settings() {
        let shell = shell(false);
        let home = &shell.home_items;
        // HomeItems refuses (and warns) until Settings.ready.
        assert!(!home.commit(items::empty()));
        assert_eq!(home.create_app("firefox"), "");
        assert!(home.model.get().items.is_empty());
        assert!(!home.ready.get());
    }

    #[test]
    fn the_legacy_pins_go_into_the_dock() {
        let shell = shell(true);
        // DockDefaults writes Settings.pinnedApps; HomeItems takes them into the dock (no loop here: at once).
        shell.settings.pinned_apps.set(vec![
            "org.mozilla.firefox".to_owned(),
            "org.gnome.Nautilus".to_owned(),
        ]);
        assert_eq!(
            dock_apps(&shell),
            ["org.mozilla.firefox", "org.gnome.Nautilus"]
        );
        assert!(shell.settings.pinned_apps.get().is_empty());
    }

    #[test]
    fn folders_get_suggested_names_and_their_apps_sort_by_launch() {
        let shell = shell(true);
        let home = &shell.home_items;
        let dock = Where {
            container: Container::Dock,
            index: Some(-1),
            ..Where::default()
        };
        let firefox = home.place_app("org.mozilla.firefox", &dock);
        let web = home.place_app("org.gnome.Epiphany", &dock);
        // folderNames.js: both are Network apps: "Internet".
        assert_eq!(
            home.suggest_folder_name(&["org.mozilla.firefox".into(), "org.gnome.Epiphany".into()]),
            "Internet"
        );
        assert_eq!(home.suggest_folder_name(&["org.gnome.Nautilus".into()]), "");
        let folder = home.create_folder(&firefox, &web);
        assert!(!folder.is_empty());
        assert!(
            matches!(home.item(&folder), Some(Item::Folder { ref name, .. }) if name == "Internet")
        );
        assert_eq!(dock_apps(&shell), ["folder:Internet"]);
        let entries = |home: &crate::core::home_items::HomeItems| -> Vec<String> {
            home.resolve(&folder)
                .unwrap()
                .entries
                .into_iter()
                .map(|entry| entry.app)
                .collect()
        };
        assert_eq!(entries(home), ["org.gnome.Epiphany", "org.mozilla.firefox"]);
        // A launch records the app (by its id) and every folder of all apps holding it; a folder of the dock is
        // sorted by its apps' times.
        shell.settings.apps_launched.set(
            [
                ("org.mozilla.firefox".to_owned(), 2_000_i64),
                ("org.gnome.Epiphany".to_owned(), 1_000_i64),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(entries(home), ["org.mozilla.firefox", "org.gnome.Epiphany"]);
        home.record_launch("org.gnome.Epiphany");
        assert!(shell.settings.apps_launched.get()["org.gnome.Epiphany"] > 2_000);
        assert_eq!(entries(home), ["org.gnome.Epiphany", "org.mozilla.firefox"]);
        home.record_folder_use("9");
        assert!(shell.settings.apps_launched.get().contains_key("folder:9"));
        home.rename_folder(&folder, "  Web  ");
        assert!(matches!(home.item(&folder), Some(Item::Folder { ref name, .. }) if name == "Web"));
        assert_eq!(home.container_of(&folder).container, Container::Dock);
        assert_eq!(
            crate::core::home_items::HomeItems::folder_name_text("games"),
            "Games"
        );
        assert_eq!(
            crate::core::home_items::HomeItems::folder_name_text("nope"),
            ""
        );
        home.remove_app("org.gnome.Epiphany");
        assert_eq!(
            dock_apps(&shell),
            ["org.mozilla.firefox"],
            "the folder collapsed"
        );
    }

    /// A private bus without a dconf service: every dconf write is rejected (`ServiceUnknown`) after the client
    /// showed it for a moment, as in a session without the dconf writer.
    struct BusWithoutDconf {
        address: String,
        bus: std::process::Child,
        _runtime: hypertk::core::testing::ShortTempDir,
    }

    impl BusWithoutDconf {
        fn start(dir: &std::path::Path) -> Option<BusWithoutDconf> {
            use std::io::BufRead;
            let dbus_daemon = crate::core::settings::testing::which("dbus-daemon")?;
            let runtime =
                hypertk::core::testing::ShortTempDir::new("hsnodc").expect("a runtime directory");
            let config = dir.join("session.conf");
            std::fs::write(
                &config,
                format!(
                    "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\"\n \
                     \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n<busconfig>\n  \
                     <type>session</type>\n  <listen>unix:path={}</listen>\n  <auth>EXTERNAL</auth>\n  \
                     <policy context=\"default\">\n    <allow send_destination=\"*\" eavesdrop=\"true\"/>\n    \
                     <allow eavesdrop=\"true\"/>\n    <allow own=\"*\"/>\n  </policy>\n</busconfig>\n",
                    runtime.path().join("bus").display()
                ),
            )
            .expect("the bus configuration");
            let mut bus = std::process::Command::new(dbus_daemon)
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address=1"])
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::inherit())
                .spawn()
                .expect("dbus-daemon starts");
            let mut line = String::new();
            std::io::BufReader::new(bus.stdout.take().expect("the bus's stdout"))
                .read_line(&mut line)
                .expect("the bus's address");
            Some(BusWithoutDconf {
                address: line.trim().to_owned(),
                bus,
                _runtime: runtime,
            })
        }
    }

    impl Drop for BusWithoutDconf {
        fn drop(&mut self) {
            let _ = self.bus.kill();
            let _ = self.bus.wait();
        }
    }

    #[test]
    fn settings_that_cannot_be_written_take_the_pins_into_the_dock_once() {
        use std::cell::RefCell;
        use std::time::{Duration, Instant};

        use hypertk::core::{EventLoop, Interest};
        use hypertk::dconf::{Bus, Change, Client, ClientOptions, DconfPaths, Profile};
        use hypertk::reactive::Subscription;

        use crate::core::settings::testing::TestDir;
        use crate::core::settings::{SCHEMA_PATH, Settings, Watcher};

        let dir = TestDir::new("home-items-unwritable");
        let Some(bus) = BusWithoutDconf::start(dir.path()) else {
            println!("skipped: dbus-daemon is not installed");
            return;
        };
        let client = Rc::new(
            Client::new(ClientOptions {
                profile: Some(Profile::default_profile()),
                paths: Some(DconfPaths {
                    config_home: dir.path().join("config"),
                    runtime_dir: dir.path().join("runtime"),
                    sysconf_dir: dir.path().join("etc"),
                    data_dirs: vec![dir.path().join("share")],
                }),
                bus: Bus::Address(bus.address.clone()),
            })
            .expect("a dconf client"),
        );
        let event_loop = EventLoop::new().unwrap();
        // The changes reach the settings as App::watch_dconf passes them: every change of the client, the failed
        // writes' too.
        type Handler = Rc<dyn Fn(&Change)>;
        let handlers: Rc<RefCell<Vec<Handler>>> = Rc::default();
        let _registration = {
            let (dispatcher, handlers) = (client.clone(), handlers.clone());
            event_loop
                .add_fd(client.fd(), Interest::READABLE, move |_| {
                    let changes = dispatcher.dispatch();
                    let handlers = handlers.borrow().clone();
                    hypertk::batch(|| {
                        for change in &changes {
                            for handler in &handlers {
                                handler(change);
                            }
                        }
                    });
                })
                .unwrap()
        };
        let watcher: Watcher = {
            let (client, handlers) = (client.clone(), handlers.clone());
            Rc::new(move |dir: &str, handler: Rc<dyn Fn(&Change)>| {
                client.watch(dir);
                handlers.borrow_mut().push(handler);
                let client = client.clone();
                let dir = dir.to_owned();
                Subscription::new(move || client.unwatch(&dir))
            })
        };
        let dconf = Rc::new(
            hypertk::dconf::Settings::new(
                client.clone(),
                Settings::schema().unwrap(),
                Some(SCHEMA_PATH),
            )
            .unwrap(),
        );
        let settings = Settings::bind(dconf, watcher).unwrap();
        let headless = shell(true);
        let home = crate::core::home_items::HomeItems::new(
            &settings,
            &headless.shell_state,
            &headless.services.desktop_entries,
        );
        let changes = Rc::new(Cell::new(0));
        let _counter = {
            let changes = changes.clone();
            home.changed
                .connect(move |()| changes.set(changes.get() + 1))
        };
        // DockDefaults.qml's decide, whenever it is due (`!Settings.dockDefaultsApplied`): the first apps as the
        // legacy pins when the dock is empty, then the flag.
        let decide = {
            let (settings, home) = (settings.clone(), home.clone());
            Rc::new(move || {
                if settings.dock_defaults_applied.get_untracked() {
                    return;
                }
                if settings.pinned_apps.get_untracked().is_empty()
                    && hypertk::untracked(|| home.dock()).is_empty()
                {
                    settings
                        .pinned_apps
                        .set(vec!["org.mozilla.firefox".to_owned()]);
                }
                settings.dock_defaults_applied.set(true);
            })
        };
        let _due = {
            let decide = decide.clone();
            settings.dock_defaults_applied.on_change(move |_| {
                let decide = decide.clone();
                super::call_later(move || decide());
            })
        };
        decide();
        // Three seconds of the loop.
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            event_loop
                .dispatch(Some(Duration::from_millis(20)))
                .unwrap();
        }
        // Settings.qml keeps what it could not write in memory: the pins went into the dock once and stay there.
        // Were every failed write put back (as hypertk's Setting does when the client reports it), DockDefaults
        // would decide again and HomeItems migrate again, endlessly: about 11 000 changes of the model in these 3 s,
        // and the dock ended empty.
        assert!(
            changes.get() <= 2,
            "the dock's model changed {} times in 3 s",
            changes.get()
        );
        assert_eq!(dock_apps_of(&home), ["org.mozilla.firefox"]);
        drop(home);
        drop(settings);
        drop(bus);
    }

    fn dock_apps_of(home: &crate::core::home_items::HomeItems) -> Vec<String> {
        home.dock()
            .into_iter()
            .map(|resolved| resolved.app)
            .collect()
    }
}
