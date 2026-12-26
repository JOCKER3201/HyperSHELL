// hyper-shell, no QML counterpart: gamepad activity for the idle policy and the screensaver, from hypertk-svc-hardware's
// `Gamepads` (mpvbackground's gamepad watcher, already ported there; MIT, LICENSES/MIT-mpvbackground.txt): a gamepad
// is not seen by the compositor's idle notifier, so its activity re-arms the policy's watches and dismisses the
// screensaver (mpvbackground's `Input::Gamepad`).
//
// Owner: idle-policy.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use hypertk::{Memo, Prop, Signal};
use hypertk_svc_hardware::{Gamepads, GamepadsChange, Roots};

/// The gamepads and their activity.
pub struct GamepadActivity {
    /// A gamepad was used (debounced to one report per second per device by the service).
    pub activity: Signal<()>,
    /// How many gamepads are open (the screensaver's `status` reports it).
    pub count: Memo<usize>,
    open: Prop<usize>,
    /// The service and its subscription (none headless or when it could not start).
    service: RefCell<Option<(Gamepads, hypertk::core::Subscription)>>,
}

impl GamepadActivity {
    /// Watches `<root>/sys` and `<root>/dev` when `root` is given (`HYPER_SHELL_GAMEPAD_ROOT`, the rig tests' empty
    /// fixture), else the system's `/sys` and `/dev` (read only). A failure (no event loop, `/dev/input` unreadable) is
    /// logged and leaves no gamepads. A node that cannot be read is logged once, as the service reports it
    /// (mpvbackground's "cannot read <path>: permission denied; gamepad input will not count as activity").
    pub fn watch(root: Option<PathBuf>) -> Rc<GamepadActivity> {
        let activity = GamepadActivity::headless();
        let roots = match root {
            Some(root) => Roots::new(root.join("sys"), root.join("dev")),
            None => Roots::default(),
        };
        let gamepads = match Gamepads::new(&roots) {
            Ok(gamepads) => gamepads,
            Err(error) => {
                log::warn!(
                    "idle: gamepads cannot be watched in {}: {error}; gamepad input will not count as activity",
                    roots.dev.display()
                );
                return activity;
            }
        };
        activity.open.set(gamepads.list().len());
        let subscription = {
            let weak = Rc::downgrade(&activity);
            let reader = gamepads.clone();
            gamepads.subscribe(move |change| {
                if let Some(activity) = weak.upgrade() {
                    activity.apply(change, || reader.list().len());
                }
            })
        };
        *activity.service.borrow_mut() = Some((gamepads, subscription));
        activity
    }

    /// Follows one change of the service: `count` becomes `open()` (the service's list) on `Added` and `Removed`,
    /// `Activity` is emitted on `activity`, `Denied` is logged (the service reports each node once).
    pub(crate) fn apply(&self, change: &GamepadsChange, open: impl FnOnce() -> usize) {
        match change {
            GamepadsChange::Added(_) | GamepadsChange::Removed(_) => self.open.set(open()),
            GamepadsChange::Activity(_) => self.activity.emit(()),
            GamepadsChange::Denied(path) => log::info!(
                "idle: cannot read {}: permission denied; gamepad input will not count as activity",
                path.display()
            ),
        }
    }

    /// No gamepads (headless contexts; tests emit `activity` or apply the service's changes themselves).
    pub fn headless() -> Rc<GamepadActivity> {
        let open = Prop::new(0);
        Rc::new(GamepadActivity {
            activity: Signal::new(),
            count: open.read_only(),
            open,
            service: RefCell::new(None),
        })
    }
}

#[cfg(test)]
mod tests {
    use hypertk_svc_hardware::GamepadInfo;

    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let dir =
            crate::core::nm_connections::test_support::test_dir(&format!("idle-gamepads-{name}"));
        std::fs::create_dir_all(dir.join("sys/class/input")).unwrap();
        std::fs::create_dir_all(dir.join("dev/input")).unwrap();
        dir
    }

    #[test]
    fn an_empty_fixture_tree_has_no_gamepads() {
        let _event_loop = crate::core::nm_connections::test_support::event_loop();
        let activity = GamepadActivity::watch(Some(fixture("empty")));
        assert_eq!(activity.count.get(), 0);
        assert!(
            activity.service.borrow().is_some(),
            "the service watches the tree"
        );
    }

    #[test]
    fn without_an_event_loop_nothing_is_watched() {
        // A thread of its own has no loop: the service cannot start, which is logged and leaves no gamepads.
        let root = fixture("no-loop");
        std::thread::spawn(move || {
            let activity = GamepadActivity::watch(Some(root));
            assert_eq!(activity.count.get(), 0);
            assert!(activity.service.borrow().is_none());
        })
        .join()
        .unwrap();
    }

    fn pad(node: &str) -> GamepadInfo {
        GamepadInfo {
            path: PathBuf::from(format!("/dev/input/{node}")),
            name: "Test pad".to_owned(),
        }
    }

    #[test]
    fn the_count_follows_added_and_removed_and_activity_is_forwarded() {
        // docs/SHELL-P5.md section 10 (Gamepads): `Activity` -> `activity`; `count` follows `Added`/`Removed` (the
        // service's list, as mpvbackground's watcher counts its readable gamepads).
        let activity = GamepadActivity::headless();
        let seen = Rc::new(std::cell::Cell::new(0));
        let _subscription = {
            let seen = seen.clone();
            activity.activity.connect(move |_| seen.set(seen.get() + 1))
        };
        activity.apply(&GamepadsChange::Added(pad("event20")), || 1);
        assert_eq!(activity.count.get(), 1);
        activity.apply(&GamepadsChange::Added(pad("event21")), || 2);
        assert_eq!(activity.count.get(), 2);
        assert_eq!(seen.get(), 0, "plugging a gamepad in is no activity");
        activity.apply(&GamepadsChange::Activity(pad("event21")), || {
            unreachable!("activity does not re-count")
        });
        assert_eq!(seen.get(), 1);
        assert_eq!(activity.count.get(), 2);
        activity.apply(
            &GamepadsChange::Denied(PathBuf::from("/dev/input/event22")),
            || unreachable!("a denied node does not re-count"),
        );
        assert_eq!(activity.count.get(), 2, "a denied node is not open");
        assert_eq!(seen.get(), 1, "nor is it activity");
        activity.apply(&GamepadsChange::Removed(pad("event20")), || 1);
        assert_eq!(activity.count.get(), 1);
        activity.apply(&GamepadsChange::Removed(pad("event21")), || 0);
        assert_eq!(activity.count.get(), 0);
        assert_eq!(seen.get(), 1);
    }

    #[test]
    fn the_watch_follows_the_service() {
        // The subscription's glue, end to end through hypertk-svc-hardware on a fixture tree: a node that sysfs
        // identifies as a gamepad and that turns unreadable (its permissions change, as when udev applies an ACL)
        // is the service's `Denied`, which the watch logs once at info (docs/SHELL-P5.md section 10, Gamepads;
        // mpvbackground's "cannot read <path>: permission denied; gamepad input will not count as activity").
        use std::os::unix::fs::PermissionsExt;

        let event_loop = crate::core::nm_connections::test_support::event_loop();
        let root = fixture("denied");
        // sysfs's capability bitmaps (64-bit words, most significant first): EV_SYN, EV_KEY and EV_ABS; BTN_SOUTH
        // (0x130, bit 48 of the fifth word).
        let device = root.join("sys/class/input/event5/device");
        std::fs::create_dir_all(device.join("capabilities")).unwrap();
        std::fs::write(device.join("name"), "Test pad\n").unwrap();
        std::fs::write(device.join("capabilities/ev"), "b\n").unwrap();
        let mut words = ["0"; 12];
        words[7] = "1000000000000";
        std::fs::write(device.join("capabilities/key"), words.join(" ")).unwrap();
        let node = root.join("dev/input/event5");
        // Readable at first: not an event device, so the scan skips it.
        std::fs::write(&node, b"").unwrap();

        let lines = crate::wallpaper::video::playback::fake::capture_log_lines();
        let activity = GamepadActivity::watch(Some(root.clone()));
        assert!(activity.service.borrow().is_some());
        std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&node).is_ok() {
            println!("skipped: the fixture node stays readable (running with privileges)");
            return;
        }
        if size_of::<std::ffi::c_ulong>() != 8 {
            println!("skipped: the fixture's capability words are 64-bit");
            return;
        }
        let Some(lines) = lines else {
            println!("skipped: another logger is installed, the log lines are not seen");
            return;
        };
        let expected = format!(
            "idle: cannot read {}: permission denied; gamepad input will not count as activity",
            node.display()
        );
        crate::core::nm_connections::test_support::run_until(
            &event_loop,
            std::time::Duration::from_secs(5),
            "the watch's report of the denied node",
            || lines().iter().any(|line| line.contains(&expected)),
        );
        assert_eq!(activity.count.get(), 0, "a denied node is not open");
    }

    #[test]
    fn headless_activity_is_emitted_by_tests() {
        let activity = GamepadActivity::headless();
        let seen = Rc::new(std::cell::Cell::new(0));
        let _subscription = {
            let seen = seen.clone();
            activity.activity.connect(move |_| seen.set(seen.get() + 1))
        };
        activity.activity.emit(());
        assert_eq!(seen.get(), 1);
        assert_eq!(activity.count.get(), 0);
    }
}
