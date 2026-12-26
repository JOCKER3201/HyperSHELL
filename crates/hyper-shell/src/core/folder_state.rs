// Ported from hyper-shell (Apache-2.0):
//   Core/FolderState.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `host` is an enum; the windows at opening are the toplevels adapter's identity handles.
//
// Owner: shell-core (P1); in P3 p3-home. The dock opens its folders here (Modules/Dock/DockButton.qml), Widgets/
// FolderPanel.qml and Modules/Wallpaper read it; the home overlay shows a dock or desktop folder, all apps its own.

use std::cell::RefCell;
use std::rc::Rc;

use hyper_shell_logic::core::home_items::Item;
use hyper_shell_logic::geometry::Rect;
use hypertk::{Memo, Prop, Signal, Subscription};

use crate::core::home_items::HomeItems;
use crate::core::shell_state::{DrawerState, ShellState};
use crate::services::toplevels::{Toplevel, Toplevels};

/// The surface that shows an open folder's panel (Widgets/FolderPanel.qml).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderHost {
    /// Inside all apps' window.
    AllApps,
    /// The desktop's, in the home overlay.
    Desktop,
    /// The dock's, in the home overlay.
    Dock,
}

impl FolderHost {
    /// "allApps", "desktop" or "dock".
    pub fn name(self) -> &'static str {
        match self {
            FolderHost::AllApps => "allApps",
            FolderHost::Desktop => "desktop",
            FolderHost::Dock => "dock",
        }
    }
}

/// Which folder is open, where, and who shows it, as Launcher3 opens one Folder at a time. It closes itself when the
/// session locks; a folder of all apps when all apps there stops being open or held; a folder of the desktop or the
/// dock when another overlay opens on its screen or an app window comes to the front or maps on its screen; and when
/// its folder is collapsed or removed.
pub struct FolderState {
    pub screen: Prop<String>,
    /// `folderId`, "" when none is open.
    pub folder_id: Prop<String>,
    /// `host`; `None` when none is open.
    pub host: Prop<Option<FolderHost>>,
    /// `anchorRect`: the folder's icon, the screen's logical px.
    pub anchor_rect: Prop<Rect>,
    /// `isOpen`.
    pub is_open: Memo<bool>,
    /// `opened(screen, folderId)`.
    pub opened: Signal<(String, String)>,
    /// `closed`.
    pub closed: Signal<()>,
    /// `activeAtOpen`: the window active when the folder opened.
    active_at_open: RefCell<Option<Toplevel>>,
    /// `windowsAtOpen`: the windows there were when the folder opened.
    windows_at_open: RefCell<Vec<Toplevel>>,
    shell_state: Rc<ShellState>,
    home_items: Rc<HomeItems>,
    toplevels: Rc<Toplevels>,
    _subscriptions: RefCell<Vec<Subscription>>,
}

impl FolderState {
    pub fn new(
        shell_state: &Rc<ShellState>,
        home_items: &Rc<HomeItems>,
        toplevels: &Rc<Toplevels>,
    ) -> Rc<FolderState> {
        let folder_id = Prop::new(String::new());
        let is_open = {
            let folder_id = folder_id.clone();
            Memo::new(move || !folder_id.with(String::is_empty))
        };
        let state = Rc::new(FolderState {
            screen: Prop::new(String::new()),
            folder_id,
            host: Prop::new(None),
            anchor_rect: Prop::new(Rect::new(0.0, 0.0, 0.0, 0.0)),
            is_open,
            opened: Signal::new(),
            closed: Signal::new(),
            active_at_open: RefCell::new(None),
            windows_at_open: RefCell::new(Vec::new()),
            shell_state: shell_state.clone(),
            home_items: home_items.clone(),
            toplevels: toplevels.clone(),
            _subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        let weak = || Rc::downgrade(&state);
        // onLockedChanged: locked, it closes.
        let this = weak();
        subscriptions.push(shell_state.locked.on_change(move |&locked| {
            if let Some(state) = this.upgrade()
                && locked
            {
                state.close();
            }
        }));
        // onDrawerStatesChanged: a folder of all apps closes once all apps there is neither open nor held.
        let this = weak();
        subscriptions.push(shell_state.drawer_states.on_change(move |_| {
            let Some(state) = this.upgrade() else {
                return;
            };
            if state.is_open.get_untracked()
                && state.host.get_untracked() == Some(FolderHost::AllApps)
            {
                let drawer = state
                    .shell_state
                    .drawer_state(&state.screen.get_untracked());
                if drawer != DrawerState::Open && drawer != DrawerState::Dragging {
                    state.close();
                }
            }
        }));
        // A folder of the desktop or the dock gives way to an overlay opening on its screen.
        for overlay in [
            &shell_state.app_drawer_screen,
            &shell_state.recents_screen,
            &shell_state.shade_screen,
            &shell_state.power_menu_screen,
        ] {
            let this = weak();
            subscriptions.push(overlay.on_change(move |screen| {
                let Some(state) = this.upgrade() else {
                    return;
                };
                if state.is_open.get_untracked()
                    && state.host.get_untracked() != Some(FolderHost::AllApps)
                    && *screen == state.screen.get_untracked()
                {
                    state.close();
                }
            }));
        }
        // onWindowsChanged: a window maps on the folder's screen.
        let this = weak();
        subscriptions.push(toplevels.toplevels.on_change(move |windows| {
            let Some(state) = this.upgrade() else {
                return;
            };
            if !state.is_open.get_untracked()
                || state.host.get_untracked() == Some(FolderHost::AllApps)
            {
                return;
            }
            let screen = state.screen.get_untracked();
            let appeared = {
                let at_open = state.windows_at_open.borrow();
                windows.iter().any(|window| {
                    !at_open.contains(window)
                        && window
                            .screens
                            .with(|screens| screens.is_empty() || screens.contains(&screen))
                })
            };
            if appeared {
                state.close();
            }
        }));
        // onActiveToplevelChanged: an app window comes to the front.
        let this = weak();
        subscriptions.push(toplevels.active.on_change(move |active| {
            let Some(state) = this.upgrade() else {
                return;
            };
            let Some(active) = active else {
                return;
            };
            if state.is_open.get_untracked()
                && state.host.get_untracked() != Some(FolderHost::AllApps)
                && state.active_at_open.borrow().as_ref() != Some(active)
            {
                state.close();
            }
        }));
        // HomeItems.onChanged: its folder collapsed or removed.
        let this = weak();
        subscriptions.push(home_items.changed.connect(move |()| {
            let Some(state) = this.upgrade() else {
                return;
            };
            if !state.is_open.get_untracked() {
                return;
            }
            let found = state.home_items.item(&state.folder_id.get_untracked());
            if !matches!(found, Some(Item::Folder { .. })) {
                state.close();
            }
        }));
        *state._subscriptions.borrow_mut() = subscriptions;
        state
    }

    /// `isOpenOn(screen, host)`: `None` host is any (tracked).
    pub fn is_open_on(&self, screen: &str, host: Option<FolderHost>) -> bool {
        self.is_open.get()
            && self.screen.get() == screen
            && host.is_none_or(|host| self.host.get() == Some(host))
    }

    /// `open(screen, id, host, rect)`: false when it may not (locked, no screen, not a folder); another open folder
    /// closes first.
    pub fn open(&self, screen: &str, id: &str, host: FolderHost, rect: Rect) -> bool {
        if self.shell_state.locked.get_untracked() || screen.is_empty() || id.is_empty() {
            return false;
        }
        if !matches!(self.home_items.item(id), Some(Item::Folder { .. })) {
            return false;
        }
        if self.is_open.get_untracked() {
            self.close();
        }
        self.screen.set(screen.to_owned());
        self.host.set(Some(host));
        self.anchor_rect.set(rect);
        *self.active_at_open.borrow_mut() = self.toplevels.active.get_untracked();
        *self.windows_at_open.borrow_mut() = self.toplevels.toplevels.get_untracked();
        self.folder_id.set(id.to_owned());
        self.opened.emit((screen.to_owned(), id.to_owned()));
        true
    }

    /// `close()`.
    pub fn close(&self) {
        if !self.is_open.get_untracked() {
            return;
        }
        self.folder_id.set(String::new());
        self.screen.set(String::new());
        self.host.set(None);
        *self.active_at_open.borrow_mut() = None;
        self.windows_at_open.borrow_mut().clear();
        self.closed.emit(());
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::core::home_items::{Container, Where};
    use hyper_shell_logic::geometry::Rect;

    use super::FolderHost;
    use crate::context::{HeadlessOptions, Shell, ShellContext};
    use crate::core::shell_state::DrawerMetrics;
    use crate::services::toplevels::Toplevel;

    /// A context with a folder of two apps in the dock; its id.
    fn shell_with_folder() -> (Shell, String) {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["A".into(), "B".into()],
            ..HeadlessOptions::default()
        });
        let dock = Where {
            container: Container::Dock,
            index: Some(-1),
            ..Where::default()
        };
        let first = shell.home_items.place_app("one", &dock);
        let second = shell.home_items.place_app("two", &dock);
        let folder = shell.home_items.create_folder(&first, &second);
        assert!(!folder.is_empty());
        (shell, folder)
    }

    fn rect() -> Rect {
        Rect::new(10.0, 20.0, 56.0, 56.0)
    }

    #[test]
    fn a_folder_opens_once_and_closes_on_lock() {
        let (shell, folder) = shell_with_folder();
        let state = &shell.folder_state;
        assert!(!state.is_open.get());
        assert!(
            !state.open("A", "1", FolderHost::Dock, rect()),
            "an app is no folder"
        );
        assert!(!state.open("", &folder, FolderHost::Dock, rect()));
        assert!(state.open("A", &folder, FolderHost::Dock, rect()));
        assert!(state.is_open_on("A", None));
        assert!(state.is_open_on("A", Some(FolderHost::Dock)));
        assert!(!state.is_open_on("A", Some(FolderHost::Desktop)));
        assert!(!state.is_open_on("B", None));
        assert_eq!(state.anchor_rect.get(), rect());
        shell.shell_state.locked.set(true);
        assert!(!state.is_open.get());
        assert_eq!(state.host.get(), None);
        assert!(
            !state.open("A", &folder, FolderHost::Dock, rect()),
            "not while locked"
        );
    }

    #[test]
    fn a_dock_folder_gives_way_to_overlays_and_windows() {
        let (shell, folder) = shell_with_folder();
        let state = &shell.folder_state;
        // An overlay on another screen leaves it; one on its screen closes it.
        assert!(state.open("A", &folder, FolderHost::Dock, rect()));
        shell.shell_state.shade_screen.set("B".into());
        assert!(state.is_open.get());
        shell.shell_state.shade_screen.set("A".into());
        assert!(!state.is_open.get());
        // A new window on its screen (or on no screen) closes it; one elsewhere does not.
        let toplevels = &shell.services.toplevels;
        let old = Toplevel::new(1, "old", "", false, vec!["A".into()], || {});
        toplevels.toplevels.set(vec![old.clone()]);
        assert!(state.open("A", &folder, FolderHost::Desktop, rect()));
        let elsewhere = Toplevel::new(2, "x", "", false, vec!["B".into()], || {});
        toplevels
            .toplevels
            .set(vec![old.clone(), elsewhere.clone()]);
        assert!(state.is_open.get());
        let here = Toplevel::new(3, "y", "", false, vec!["A".into()], || {});
        toplevels.toplevels.set(vec![old.clone(), elsewhere, here]);
        assert!(!state.is_open.get());
        // Another window coming to the front closes it; no window active does not.
        toplevels.active.set(Some(old.clone()));
        assert!(state.open("A", &folder, FolderHost::Dock, rect()));
        toplevels.active.set(None);
        assert!(state.is_open.get());
        toplevels.active.set(Some(old.clone()));
        assert!(state.is_open.get(), "the window active at opening");
        let front = Toplevel::new(4, "z", "", true, vec!["A".into()], || {});
        toplevels.active.set(Some(front));
        assert!(!state.is_open.get());
    }

    #[test]
    fn an_all_apps_folder_closes_with_all_apps_and_a_removed_folder_closes() {
        let (shell, folder) = shell_with_folder();
        let state = &shell.folder_state;
        shell
            .shell_state
            .set_drawer_metrics("A", DrawerMetrics::default());
        assert!(shell.shell_state.begin_drawer_drag("A"));
        assert!(state.open("A", &folder, FolderHost::AllApps, rect()));
        // Overlays do not close a folder of all apps; all apps leaving open/dragging does.
        shell.shell_state.shade_screen.set("A".into());
        assert!(state.is_open.get());
        shell.shell_state.end_drawer_drag("A", -10.0);
        assert!(!state.is_open.get());
        // The folder removed.
        let closed = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = closed.clone();
        let _subscription = state
            .closed
            .connect(move |()| counter.set(counter.get() + 1));
        assert!(state.open("B", &folder, FolderHost::Desktop, rect()));
        shell.home_items.remove(&folder);
        assert!(!state.is_open.get());
        assert_eq!(closed.get(), 1);
    }
}
