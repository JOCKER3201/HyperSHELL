// Ported from hyper-shell (Apache-2.0):
//   Core/RunningApps.qml
// See LICENSES/Apache-2.0.txt.
//
// Owner: shell-core.

use std::collections::BTreeMap;
use std::rc::Rc;

use hypertk::Memo;

use crate::core::home_items::HomeItems;
use crate::services::toplevels::Toplevels;

/// An app's windows: how many, and whether one of them is the active one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppRun {
    pub count: usize,
    pub front: bool,
}

/// The apps that have windows, from Wayland's list of toplevels, by the key an app is known by (`HomeItems::key_of`).
pub struct RunningApps {
    /// `apps`: key → its windows (reading each toplevel's app id and state, so it follows them).
    pub apps: Memo<BTreeMap<String, AppRun>>,
    home_items: Rc<HomeItems>,
}

/// `key(appId)` with HomeItems' `keyOf`.
fn key_with(home_items: &HomeItems, app_id: &str) -> String {
    if app_id.is_empty() {
        return String::new();
    }
    let key = home_items.key_of(app_id);
    if key.is_empty() {
        app_id.to_lowercase()
    } else {
        key
    }
}

impl RunningApps {
    pub fn new(toplevels: &Rc<Toplevels>, home_items: &Rc<HomeItems>) -> Rc<RunningApps> {
        let apps = {
            let (toplevels, home_items) = (toplevels.clone(), home_items.clone());
            Memo::new(move || {
                let mut result: BTreeMap<String, AppRun> = BTreeMap::new();
                for toplevel in toplevels.toplevels.get() {
                    // A window in HyperWM's background shows no running indicator (docs/BACKGROUND.md there).
                    if toplevel.background.get() {
                        continue;
                    }
                    let key = key_with(&home_items, &toplevel.app_id.get());
                    if key.is_empty() {
                        continue;
                    }
                    let entry = result.entry(key).or_default();
                    entry.count += 1;
                    if toplevel.activated.get() {
                        entry.front = true;
                    }
                }
                result
            })
        };
        Rc::new(RunningApps {
            apps,
            home_items: home_items.clone(),
        })
    }

    /// `key(appId)`: `HomeItems.keyOf(appId) || appId.toLowerCase()`, "" for an empty id.
    pub fn key(&self, app_id: &str) -> String {
        key_with(&self.home_items, app_id)
    }

    /// `anyRunning(appIds)` (tracked).
    pub fn any_running(&self, app_ids: &[String]) -> bool {
        app_ids.iter().any(|app_id| {
            let key = self.key(app_id);
            self.apps
                .with(|apps| apps.get(&key).is_some_and(|run| run.count > 0))
        })
    }

    /// `anyFront(appIds)` (tracked).
    pub fn any_front(&self, app_ids: &[String]) -> bool {
        app_ids.iter().any(|app_id| {
            let key = self.key(app_id);
            self.apps
                .with(|apps| apps.get(&key).is_some_and(|run| run.front))
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::desktop_entries::entry_from;
    use crate::services::toplevels::Toplevel;

    use super::AppRun;

    #[test]
    fn apps_are_keyed_as_the_dock_keys_them() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell.services.desktop_entries.set_entries(vec![entry_from(
            "org.mozilla.firefox.desktop",
            "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox\nStartupWMClass=firefox\n",
        )]);
        let running = &shell.running_apps;
        assert!(running.apps.get().is_empty());
        let firefox = Toplevel::new(1, "firefox", "Firefox", false, vec![], || {});
        let second = Toplevel::new(2, "firefox", "Firefox", true, vec![], || {});
        let kitty = Toplevel::new(3, "Kitty", "kitty", false, vec![], || {});
        let nameless = Toplevel::new(4, "", "", true, vec![], || {});
        shell.services.toplevels.toplevels.set(vec![
            firefox.clone(),
            second,
            kitty.clone(),
            nameless,
        ]);
        let apps = running.apps.get();
        assert_eq!(apps.len(), 2);
        assert_eq!(
            apps["org.mozilla.firefox"],
            AppRun {
                count: 2,
                front: true
            }
        );
        assert_eq!(
            apps["kitty"],
            AppRun {
                count: 1,
                front: false
            }
        );
        assert_eq!(running.key("Kitty"), "kitty");
        assert_eq!(running.key(""), "");
        // A window in HyperWM's background is not running: it shows no indicator until it comes back.
        kitty.background.set(true);
        assert!(!running.apps.get().contains_key("kitty"));
        kitty.background.set(false);
        assert_eq!(running.apps.get()["kitty"].count, 1);
        assert!(running.any_running(&["org.mozilla.firefox".into()]));
        assert!(running.any_front(&["firefox".into()]));
        assert!(!running.any_front(&["kitty".into()]));
        // It follows each toplevel's state.
        kitty.activated.set(true);
        assert!(running.any_front(&["kitty".into()]));
        firefox.app_id.set("other".into());
        assert_eq!(running.apps.get()["org.mozilla.firefox"].count, 1);
        assert!(!running.any_running(&["nautilus".into()]));
    }
}
