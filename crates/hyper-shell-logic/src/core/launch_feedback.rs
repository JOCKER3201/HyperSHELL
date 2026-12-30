// HyperTK, no upstream counterpart.
//
// PORT: not in the QML. Which apps are starting: the launch feedback's model. An app started from the shell (the dock,
// all apps, the desktop, a folder) stays "launching" until its program has started, which is when it has more windows
// than it had at the launch, or until the launch gives up. The view pulses the icon of a launching app in place; it
// moves and resizes nothing, so the neighbours of the icon never move.

use std::collections::BTreeMap;

/// How long a launch is waited for, ms. A program that shows no window within this time (a service, a program that
/// raised a window it already had) stops pulsing.
pub const GIVE_UP_MS: u64 = 15_000;

/// One launch under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pending {
    started_ms: u64,
    /// The windows the app had at the launch (or the fewest it has had since).
    windows: usize,
}

/// The launches under way, by the key an app is known by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launches {
    pending: BTreeMap<String, Pending>,
}

impl Launches {
    /// An app was started: `windows` is how many it has now. A second launch of the same app restarts the wait.
    pub fn begin(&mut self, key: &str, windows: usize, now_ms: u64) {
        if key.is_empty() {
            return;
        }
        self.pending.insert(
            key.to_owned(),
            Pending {
                started_ms: now_ms,
                windows,
            },
        );
    }

    /// The launch is given up (the program did not start).
    pub fn fail(&mut self, key: &str) {
        self.pending.remove(key);
    }

    /// Settles the launches: one whose app has more windows than at the launch has started; one that has waited
    /// [`GIVE_UP_MS`] gives up. `windows_of` is how many windows an app has now. True when a launch ended.
    pub fn settle(&mut self, now_ms: u64, windows_of: impl Fn(&str) -> usize) -> bool {
        let before = self.pending.len();
        self.pending.retain(|key, pending| {
            let windows = windows_of(key);
            if windows > pending.windows {
                return false;
            }
            // Windows that closed meanwhile lower the bar: the next one to open is the launch's.
            pending.windows = pending.windows.min(windows);
            now_ms.saturating_sub(pending.started_ms) < GIVE_UP_MS
        });
        self.pending.len() != before
    }

    /// Whether the app is launching.
    pub fn is_launching(&self, key: &str) -> bool {
        self.pending.contains_key(key)
    }

    /// Whether no launch is under way.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// The keys of the launching apps, in order.
    pub fn keys(&self) -> Vec<String> {
        self.pending.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows(map: &[(&str, usize)]) -> impl Fn(&str) -> usize {
        let map: BTreeMap<String, usize> = map.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect();
        move |key| map.get(key).copied().unwrap_or(0)
    }

    #[test]
    fn a_launch_ends_when_the_window_appears() {
        let mut launches = Launches::default();
        launches.begin("files", 0, 1_000);
        assert!(launches.is_launching("files"));
        assert!(!launches.is_launching("terminal"));
        assert!(!launches.settle(1_500, windows(&[])));
        assert!(launches.is_launching("files"));
        assert!(launches.settle(2_000, windows(&[("files", 1)])));
        assert!(launches.is_empty());
    }

    #[test]
    fn a_running_app_launching_again_ends_with_one_more_window() {
        let mut launches = Launches::default();
        launches.begin("files", 2, 0);
        assert!(!launches.settle(100, windows(&[("files", 2)])));
        assert!(launches.settle(200, windows(&[("files", 3)])));
    }

    #[test]
    fn windows_that_close_meanwhile_lower_the_bar() {
        let mut launches = Launches::default();
        launches.begin("files", 2, 0);
        assert!(!launches.settle(100, windows(&[("files", 1)])));
        // One window now is the old count again: not yet a new one.
        assert!(!launches.settle(200, windows(&[("files", 1)])));
        assert!(launches.settle(300, windows(&[("files", 2)])));
    }

    #[test]
    fn a_launch_gives_up() {
        let mut launches = Launches::default();
        launches.begin("daemon", 0, 10);
        assert!(!launches.settle(10 + GIVE_UP_MS - 1, windows(&[])));
        assert!(launches.settle(10 + GIVE_UP_MS, windows(&[])));
        assert!(launches.is_empty());
    }

    #[test]
    fn a_failed_launch_ends_at_once_and_a_second_one_restarts_the_wait() {
        let mut launches = Launches::default();
        launches.begin("files", 0, 0);
        launches.fail("files");
        assert!(launches.is_empty());
        launches.begin("files", 0, 0);
        launches.begin("files", 0, 10_000);
        assert!(!launches.settle(GIVE_UP_MS, windows(&[])));
        assert_eq!(launches.keys(), ["files"]);
        // An empty key is nothing.
        launches.begin("", 0, 0);
        assert_eq!(launches.keys(), ["files"]);
    }
}
