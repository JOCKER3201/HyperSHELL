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
use crate::services::toplevels::{Toplevel, Toplevels};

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
    /// An app's program was started (its desktop entry's id): [`LaunchFeedback`] pulses its icon until it has a
    /// window. Not emitted for windows brought back from the background or for a start that failed.
    ///
    /// [`LaunchFeedback`]: crate::core::launch_feedback::LaunchFeedback
    pub launch_started: Signal<String>,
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
    /// The windows an app started again brings back from the background ([`HomeItems::launch`]).
    toplevels: Rc<Toplevels>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// The desktop-entry key with which an app asks for a new window on every start instead of its background windows
/// coming back (HyperWM's docs/BACKGROUND.md section 3.2): `X-HyperDE-StartAgain=new`, as a terminal would set it.
const START_AGAIN_KEY: &str = "X-HyperDE-StartAgain";

/// Whether `entry` asks for a new window on every start ([`START_AGAIN_KEY`]).
fn starts_again_new(entry: &AppEntry) -> bool {
    entry
        .entry()
        .raw
        .get(START_AGAIN_KEY)
        .is_some_and(|value| value.trim() == "new")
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
        toplevels: &Rc<Toplevels>,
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
            launch_started: Signal::new(),
            launched,
            store,
            written: RefCell::new(String::new()),
            committing: Cell::new(false),
            pending: RefCell::new(Vec::new()),
            settings: settings.clone(),
            shell_state: shell_state.clone(),
            desktop_entries: desktop_entries.clone(),
            toplevels: toplevels.clone(),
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

    /// `launch(entry, action)`: the app started again (the dock, all apps, the desktop, a folder). Home ends on
    /// `screen`, the screen it was started from ("": the focused one). When the app has windows in HyperWM's
    /// background, they come back (an activation brings a background window back) instead of a second copy starting
    /// (HyperWM's docs/BACKGROUND.md section 3.2); otherwise the entry (or its action) starts (a failure is logged).
    /// An action, and an entry that asks for a new window on every start ([`START_AGAIN_KEY`]), always start. The
    /// launch is recorded.
    pub fn launch(&self, entry: &AppEntry, action: Option<&str>, screen: &str) {
        if action.is_none() && !starts_again_new(entry) {
            let background = self.background_windows(entry);
            if !background.is_empty() {
                self.leave_home_on(screen);
                // In the compositor's order, so that the last one has the focus.
                for window in &background {
                    window.activate();
                }
                self.record_launch(entry.id());
                return;
            }
        }
        self.launch_new(entry, action, screen);
    }

    /// The app (or its action) started as a new copy whatever it has in the background: the dock's "New window" and
    /// a desktop entry's actions. Home ends on `screen` ("": the focused one); the launch is recorded.
    pub fn launch_new(&self, entry: &AppEntry, action: Option<&str>, screen: &str) {
        self.leave_home_on(screen);
        match self.desktop_entries.launch(entry, action) {
            Ok(()) => self.launch_started.emit(entry.id().to_owned()),
            Err(error) => log::warn!("{}: {error}", entry.id()),
        }
        self.record_launch(entry.id());
    }

    /// An app started from the shell comes over the desktop: home ends on the screen it was started from, also when
    /// the app only raises a window it already has. The caller names it: the compositor's focused output may not have
    /// followed the pointer to the dock, the drawer or the desktop that was clicked.
    fn leave_home_on(&self, screen: &str) {
        let screen = if screen.is_empty() {
            self.shell_state.focused_screen()
        } else {
            screen.to_owned()
        };
        self.shell_state.leave_home(&screen);
    }

    /// The windows of `entry`'s app that are in HyperWM's background, matched by the key an app is known by
    /// ([`HomeItems::key_of`]: the desktop entry, or the class of an Xwayland window).
    fn background_windows(&self, entry: &AppEntry) -> Vec<Toplevel> {
        let key = entry.id().to_lowercase();
        hypertk::untracked(|| self.toplevels.toplevels.get())
            .into_iter()
            .filter(|window| {
                window.background.get_untracked()
                    && self.key_of(&window.app_id.get_untracked()) == key
            })
            .collect()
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

    #[test]
    fn starting_an_app_again_brings_its_background_windows_back() {
        use crate::services::toplevels::Toplevel;
        let shell = ShellContext::headless(HeadlessOptions {
            settings_ready: true,
            screen_names: vec!["A".into()],
            ..HeadlessOptions::default()
        });
        shell.services.desktop_entries.set_entries(vec![
            entry_from(
                "org.example.Editor.desktop",
                "[Desktop Entry]\nType=Application\nName=Editor\nExec=true\nActions=new;\n\n\
                 [Desktop Action new]\nName=New document\nExec=true\n",
            ),
            entry_from(
                "org.example.Terminal.desktop",
                "[Desktop Entry]\nType=Application\nName=Terminal\nExec=true\nX-HyperDE-StartAgain=new\n",
            ),
        ]);
        let counted = |count: &Rc<Cell<u32>>| {
            let count = count.clone();
            move || count.set(count.get() + 1)
        };
        let (editor_activated, terminal_activated) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let editor_window = Toplevel::new(
            1,
            "org.example.Editor",
            "Editor",
            false,
            vec![],
            counted(&editor_activated),
        );
        let terminal_window = Toplevel::new(
            2,
            "org.example.Terminal",
            "Terminal",
            false,
            vec![],
            counted(&terminal_activated),
        );
        editor_window.background.set(true);
        terminal_window.background.set(true);
        shell
            .services
            .toplevels
            .toplevels
            .set(vec![editor_window.clone(), terminal_window]);
        let home = &shell.home_items;
        let editor = home
            .entry_of("org.example.Editor")
            .expect("the editor's entry");
        // Started again, the app's background window comes back (an activation) instead of a second copy.
        home.launch(&editor, None, "A");
        assert_eq!(editor_activated.get(), 1);
        assert!(
            shell
                .settings
                .apps_launched
                .get()
                .contains_key("org.example.Editor")
        );
        // Asking for a new window, and a desktop action, always start one.
        home.launch_new(&editor, None, "A");
        home.launch(&editor, Some("new"), "A");
        assert_eq!(editor_activated.get(), 1);
        // An app that asks for a new window on every start (a terminal) starts one.
        let terminal = home
            .entry_of("org.example.Terminal")
            .expect("the terminal's entry");
        home.launch(&terminal, None, "A");
        assert_eq!(terminal_activated.get(), 0);
        // Without windows in the background the app starts.
        editor_window.background.set(false);
        home.launch(&editor, None, "A");
        assert_eq!(editor_activated.get(), 1);
    }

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

    #[test]
    fn settings_that_cannot_be_written_take_the_pins_into_the_dock_once() {
        use std::time::{Duration, Instant};

        use hypertk::core::EventLoop;

        use crate::core::settings::Settings;
        use crate::core::settings::testing::LuaFixture;

        // A regular file where the state directory should be: every write of a state key fails, as in a session whose
        // state directory cannot be written.
        let fixture = LuaFixture::new("home-items-unwritable");
        std::fs::write(fixture.state_dir(), "not a directory").unwrap();
        let event_loop = EventLoop::new().unwrap();
        let settings = Settings::bind(&fixture.attached_source(&event_loop)).unwrap();
        let headless = shell(true);
        let home = crate::core::home_items::HomeItems::new(
            &settings,
            &headless.shell_state,
            &headless.services.desktop_entries,
            &headless.services.toplevels,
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
        // Were every failed write put back, DockDefaults would decide again and HomeItems migrate again, endlessly
        // (about 11 000 changes of the model in 3 s with dconf), and the dock ended empty.
        assert!(
            changes.get() <= 2,
            "the dock's model changed {} times in 3 s",
            changes.get()
        );
        assert_eq!(dock_apps_of(&home), ["org.mozilla.firefox"]);
        drop(home);
        drop(settings);
    }

    fn dock_apps_of(home: &crate::core::home_items::HomeItems) -> Vec<String> {
        home.dock()
            .into_iter()
            .map(|resolved| resolved.app)
            .collect()
    }
}
