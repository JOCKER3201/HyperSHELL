// hyper-shell, no QML counterpart: the launch feedback of the shell's icons.
//
// An app started from the dock, all apps, the desktop or a folder is "launching" until its program has started (its
// window appears) or the launch gives up ([`GIVE_UP_MS`]). The icons of a launching app pulse in place
// (`widgets::app_icon::AppIcon::launching`): their opacity only, never their size or place, so no neighbour moves.
//
// Owner: shell-core.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use hyper_shell_logic::core::launch_feedback::Launches;
use hypertk::{Prop, Subscription, Timer, untracked};

use crate::core::home_items::HomeItems;
use crate::core::running_apps::RunningApps;

/// How often a launch is checked against the clock, ms (the windows are watched as they come).
const CHECK_MS: u64 = 1000;

/// Which apps are starting, from the shell's launches ([`HomeItems::launch_started`]) and the running apps' windows.
pub struct LaunchFeedback {
    /// The keys (`RunningApps::key`) of the launching apps.
    launching: Prop<Vec<String>>,
    state: RefCell<Launches>,
    running: Rc<RunningApps>,
    epoch: Instant,
    timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl LaunchFeedback {
    pub fn new(running: &Rc<RunningApps>, home_items: &Rc<HomeItems>) -> Rc<LaunchFeedback> {
        let timer = Timer::with_interval(Duration::from_millis(CHECK_MS));
        timer.repeat.set(true);
        let feedback = Rc::new(LaunchFeedback {
            launching: Prop::new(Vec::new()),
            state: RefCell::new(Launches::default()),
            running: running.clone(),
            epoch: Instant::now(),
            timer,
            subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        {
            let weak: Weak<LaunchFeedback> = Rc::downgrade(&feedback);
            subscriptions.push(home_items.launch_started.connect(move |app_id| {
                if let Some(feedback) = weak.upgrade() {
                    feedback.begin(app_id);
                }
            }));
        }
        {
            let weak = Rc::downgrade(&feedback);
            subscriptions.push(running.apps.on_change(move |_| {
                if let Some(feedback) = weak.upgrade() {
                    feedback.settle(feedback.now_ms());
                }
            }));
        }
        {
            let weak = Rc::downgrade(&feedback);
            subscriptions.push(feedback.timer.triggered.connect(move |()| {
                if let Some(feedback) = weak.upgrade() {
                    feedback.settle(feedback.now_ms());
                }
            }));
        }
        {
            let launching = feedback.launching.clone();
            feedback
                .timer
                .running
                .bind(move || launching.with(|keys| !keys.is_empty()));
        }
        *feedback.subscriptions.borrow_mut() = subscriptions;
        feedback
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// How many windows the app of `key` has.
    fn windows_of(&self, key: &str) -> usize {
        untracked(|| {
            self.running
                .apps
                .with(|apps| apps.get(key).map_or(0, |run| run.count))
        })
    }

    /// An app was started: its icons pulse until it has a window.
    pub fn begin(&self, app_id: &str) {
        let key = self.running.key(app_id);
        let windows = self.windows_of(&key);
        self.state.borrow_mut().begin(&key, windows, self.now_ms());
        self.publish();
    }

    /// The launch of an app is given up.
    pub fn fail(&self, app_id: &str) {
        let key = self.running.key(app_id);
        self.state.borrow_mut().fail(&key);
        self.publish();
    }

    /// Ends the launches whose program has a window now or has waited long enough, at `now_ms` (the clock of
    /// [`LaunchFeedback::now_ms`]).
    pub fn settle(&self, now_ms: u64) {
        let ended = self
            .state
            .borrow_mut()
            .settle(now_ms, |key| self.windows_of(key));
        if ended {
            self.publish();
        }
    }

    fn publish(&self) {
        let keys = self.state.borrow().keys();
        self.launching.set(keys);
    }

    /// Whether any of the apps (desktop entry ids) is launching (tracked).
    pub fn is_launching(&self, app_ids: &[String]) -> bool {
        self.launching.with(|keys| {
            !keys.is_empty()
                && app_ids
                    .iter()
                    .any(|app_id| keys.contains(&self.running.key(app_id)))
        })
    }

    /// The clock `settle` takes, ms since this was made (a test moves it forward by passing later times).
    pub fn clock_ms(&self) -> u64 {
        self.now_ms()
    }
}

#[cfg(test)]
mod tests {
    use hyper_shell_logic::core::launch_feedback::GIVE_UP_MS;

    use crate::context::{HeadlessOptions, ShellContext};
    use crate::services::desktop_entries::entry_from;
    use crate::services::toplevels::Toplevel;

    #[test]
    fn an_app_pulses_from_its_launch_until_its_window_appears() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell.services.desktop_entries.set_entries(vec![entry_from(
            "org.example.files.desktop",
            "[Desktop Entry]\nType=Application\nName=Files\nExec=files\nStartupWMClass=files\n",
        )]);
        let feedback = &shell.launch_feedback;
        let ids = vec!["org.example.files".to_owned()];
        assert!(!feedback.is_launching(&ids));
        feedback.begin("org.example.files");
        assert!(feedback.is_launching(&ids));
        assert!(!feedback.is_launching(&["other".to_owned()]));
        // Its window appears (matched by the app id the window reports).
        let window = Toplevel::new(1, "files", "Files", false, vec![], || {});
        shell.services.toplevels.toplevels.set(vec![window]);
        assert!(!feedback.is_launching(&ids));
    }

    #[test]
    fn a_launch_gives_up_and_a_failure_ends_it() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let feedback = &shell.launch_feedback;
        let ids = vec!["daemon".to_owned()];
        feedback.begin("daemon");
        assert!(feedback.is_launching(&ids));
        feedback.settle(feedback.clock_ms() + GIVE_UP_MS - 1);
        assert!(feedback.is_launching(&ids));
        feedback.settle(feedback.clock_ms() + GIVE_UP_MS + 1);
        assert!(!feedback.is_launching(&ids));
        feedback.begin("daemon");
        feedback.fail("daemon");
        assert!(!feedback.is_launching(&ids));
    }

    #[test]
    fn the_shells_launches_start_the_feedback() {
        let shell = ShellContext::headless(HeadlessOptions::default());
        shell
            .home_items
            .launch_started
            .emit("org.example.files".to_owned());
        assert!(
            shell
                .launch_feedback
                .is_launching(&["org.example.files".to_owned()])
        );
    }
}
