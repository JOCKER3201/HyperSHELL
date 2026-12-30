// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/Notifications.qml
// See LICENSES/Apache-2.0.txt.
//
// The rules of the pop-ups are Android's (AOSP SystemUI HeadsUpManagerImpl, AvalancheController), through
// `headsUp.js`.
//
// PORT: the module (`load_module("Notifications")`) makes a `HeadsUpScreen` per screen with `hypertk::per_screen` and
// registers the IPC target `notifications` (docs/SHELL.md, "IPC"). The store is the context's.
// PORT: the queue's items are `{ id, priority }` (`heads_up::QueueItem`); the entries waiting are kept beside it by
// id. `Date.now()` is the notifications' clock (`notification_store::clock`). A headless context (no app) makes no
// windows and no IPC target; the rules run the same.
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 4.3).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::notifications::heads_up::{self, Current, PopUpInput, QueueItem};
use hypertk::{
    Dispose, Instantiator, IpcHandler, IpcServer, IpcType, IpcValue, Prop, Screen, Subscription,
    Timer,
};

use crate::context::{Shell, ShellContext};
use crate::notifications::heads_up_screen::HeadsUpScreen;
use crate::notifications::notification_entry::NotificationEntry;
use crate::notifications::notification_store::{NotificationStore, clock};
use crate::shell::Module;

/// A screen's pop-up window, or none when it could not be made (the instantiator's object).
#[derive(Clone)]
struct ScreenWindow(Option<Rc<HeadsUpScreen>>);

impl PartialEq for ScreenWindow {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Dispose for ScreenWindow {
    fn dispose(&self) {
        if let Some(window) = &self.0 {
            window.close();
        }
    }
}

/// Notifications: the heads-up pop-ups (one at a time, on the focused screen) and the IPC.
pub struct Notifications {
    /// `current`: the notification shown as a pop-up.
    pub current: Prop<Option<Rc<NotificationEntry>>>,
    /// `currentScreen`: the screen it is on.
    pub current_screen: Prop<String>,
    /// `shownAt`.
    pub shown_at: Prop<f64>,
    /// `queue`: waiting to pop up, the next first (`QueueItem::id` is the entry's id).
    pub queue: Prop<Vec<QueueItem>>,
    /// `hovered`.
    pub hovered: Prop<bool>,
    /// `snoozed`: app key → when its notifications may pop up again.
    pub snoozed: Prop<BTreeMap<String, f64>>,
    shell: Weak<ShellContext>,
    store: Rc<NotificationStore>,
    /// The entries of `queue`, by id (the QML's `entry` member of each item).
    waiting: RefCell<HashMap<i64, Rc<NotificationEntry>>>,
    /// `hideTimer`.
    hide_timer: Timer,
    /// `handoff`.
    handoff: Timer,
    /// `Variants { model: Quickshell.screens; HeadsUpScreen {} }`.
    windows: RefCell<Option<Instantiator<ScreenWindow, Screen>>>,
    /// The `IpcHandler`.
    ipc: RefCell<Option<IpcHandler>>,
    /// The Connections.
    subscriptions: RefCell<Vec<Subscription>>,
}

impl Notifications {
    /// The module: follows the store, the settings and the shell state, makes the heads-up windows, registers
    /// `notifications`.
    pub fn new(shell: &Shell) -> Result<Rc<Notifications>, hypertk::Error> {
        let store = shell.notification_store();
        let manager = Rc::new(Notifications {
            current: Prop::new(None),
            current_screen: Prop::new(String::new()),
            shown_at: Prop::new(0.0),
            queue: Prop::new(Vec::new()),
            hovered: Prop::new(false),
            snoozed: Prop::new(BTreeMap::new()),
            shell: Rc::downgrade(shell),
            store,
            waiting: RefCell::new(HashMap::new()),
            hide_timer: Timer::new(),
            handoff: Timer::new(),
            windows: RefCell::new(None),
            ipc: RefCell::new(None),
            subscriptions: RefCell::new(Vec::new()),
        });
        manager.connect(shell);
        if shell.app.is_some() {
            let (creator, weak) = (shell.clone(), Rc::downgrade(&manager));
            let windows = hypertk::per_screen(shell.app(), move |screen| {
                let Some(manager) = weak.upgrade() else {
                    return ScreenWindow(None);
                };
                match HeadsUpScreen::new(&creator, screen, &manager) {
                    Ok(window) => ScreenWindow(Some(window)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        ScreenWindow(None)
                    }
                }
            });
            *manager.windows.borrow_mut() = Some(windows);
        }
        if let Some(server) = shell.ipc.as_ref() {
            let handler = manager.register_ipc(server);
            *manager.ipc.borrow_mut() = Some(handler);
        }
        Ok(manager)
    }

    /// The timers and the Connections.
    fn connect(self: &Rc<Self>, shell: &Shell) {
        let weak = Rc::downgrade(self);
        let mut subscriptions = self.subscriptions.borrow_mut();
        subscriptions.push(self.hide_timer.triggered.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(manager) = weak.upgrade() {
                    let current = manager.current.get_untracked();
                    manager.finish(current.as_ref());
                }
            }
        }));
        subscriptions.push(self.handoff.triggered.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(manager) = weak.upgrade() {
                    let was = manager.current.get_untracked();
                    manager.current.set(None);
                    if let Some(was) = was {
                        manager.store.expire(&was);
                    }
                    manager.next();
                }
            }
        }));
        // Connections { target: NotificationStore }.
        subscriptions.push(self.store.arrived.connect({
            let weak = weak.clone();
            move |entry| {
                if let Some(manager) = weak.upgrade() {
                    manager.offer(entry);
                }
            }
        }));
        subscriptions.push(self.store.removed.connect({
            let weak = weak.clone();
            move |entry| {
                if let Some(manager) = weak.upgrade() {
                    manager.removed(entry);
                }
            }
        }));
        // Connections { target: Settings }.
        subscriptions.push(shell.settings.do_not_disturb.on_change({
            let weak = weak.clone();
            move |&on| {
                if let Some(manager) = weak.upgrade()
                    && on
                {
                    manager.clear_popups();
                }
            }
        }));
        // Connections { target: ShellState }: the shade, which always shows the notifications, opened on the popups'
        // screen; the lock.
        subscriptions.push(shell.shell_state.shade_screen.on_change({
            let weak = weak.clone();
            move |screen| {
                if let Some(manager) = weak.upgrade()
                    && !screen.is_empty()
                    && manager.current_screen.with(|current| current == screen)
                {
                    manager.clear_popups();
                }
            }
        }));
        subscriptions.push(shell.shell_state.locked.on_change(move |&locked| {
            if let Some(manager) = weak.upgrade()
                && locked
            {
                manager.clear_popups();
            }
        }));
    }

    /// `onRemoved(entry)`.
    fn removed(&self, entry: &Rc<NotificationEntry>) {
        self.remove_waiting(i64::from(entry.id));
        let is_current = self.current.with(|current| {
            current
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, entry))
        });
        if is_current {
            self.finish(Some(entry));
        } else {
            self.reschedule();
        }
    }

    /// `queue = HeadsUp.remove(queue, id)`.
    fn remove_waiting(&self, id: i64) {
        let queue = heads_up::remove(&self.queue.get_untracked(), id);
        self.waiting.borrow_mut().remove(&id);
        self.queue.set(queue);
    }

    /// `offer(entry)`.
    pub fn offer(&self, entry: &Rc<NotificationEntry>) {
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        // Locked: no popup, the lock screen lists the notification.
        if shell.shell_state.locked.get_untracked() {
            return;
        }
        let screen = shell.shell_state.focused_screen();
        let now = clock();
        let app_key = if entry.desktop_entry.is_empty() {
            entry.app_name.clone()
        } else {
            entry.desktop_entry.clone()
        };
        // GNOME's banner switches, the global one and the application's (a notification kept quietly in the shade, as with
        // do not disturb).
        let gnome = shell.gnome_settings();
        let banner_allowed = gnome.banner_allowed(&entry.policy(&gnome));
        let pops = banner_allowed
            && heads_up::should_pop_up(&PopUpInput {
                urgency: entry.urgency.get_untracked(),
                do_not_disturb: shell.settings.do_not_disturb.get_untracked(),
                shade_open: shell
                    .shell_state
                    .shade_screen
                    .with(|shade| *shade == screen),
                restored: entry.restored,
                snoozed_until: self
                    .snoozed
                    .with(|snoozed| snoozed.get(&app_key).copied().unwrap_or(0.0)),
                now,
            });
        if !pops {
            // Nobody shows a transient notification that does not pop up.
            self.store.expire(entry);
            return;
        }
        let current = self.current.get_untracked();
        if current
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, entry))
        {
            // Sent again while it is shown: it stays a while longer.
            self.restart_timeout();
            return;
        }
        if current.is_none() {
            self.show(entry, &screen);
        } else {
            let item = QueueItem {
                id: i64::from(entry.id),
                priority: heads_up::priority(entry.urgency.get_untracked()),
            };
            let queue = heads_up::enqueue(&self.queue.get_untracked(), item);
            self.waiting
                .borrow_mut()
                .insert(i64::from(entry.id), entry.clone());
            self.queue.set(queue);
            self.reschedule();
        }
    }

    /// `show(entry, screen)`.
    pub fn show(&self, entry: &Rc<NotificationEntry>, screen: &str) {
        self.current.set(Some(entry.clone()));
        self.current_screen.set(screen.to_owned());
        self.shown_at.set(clock());
        self.hovered.set(false);
        self.restart_timeout();
        self.reschedule();
    }

    /// `restartTimeout()`.
    pub fn restart_timeout(&self) {
        let urgency = self.current.with(|current| {
            current
                .as_ref()
                .map_or(1, |entry| entry.urgency.get_untracked())
        });
        let timeout = heads_up::timeout(urgency);
        self.hide_timer.stop();
        if timeout > 0.0 && !self.hovered.get_untracked() {
            self.hide_timer
                .interval
                .set(Duration::from_secs_f64(timeout / 1000.0));
            self.hide_timer.start();
        }
    }

    /// `finish(entry)`: the shown pop-up is over (`None`: whatever shows).
    pub fn finish(&self, entry: Option<&Rc<NotificationEntry>>) {
        let current = self.current.get_untracked();
        if let Some(entry) = entry
            && !current
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, entry))
        {
            return;
        }
        let was = current;
        self.current.set(None);
        self.hide_timer.stop();
        self.handoff.stop();
        self.hovered.set(false);
        if let Some(was) = was {
            self.store.expire(&was);
        }
        self.next();
    }

    /// `next()`.
    pub fn next(&self) {
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        loop {
            let queue = self.queue.get_untracked();
            let Some(item) = queue.first().copied() else {
                return;
            };
            self.queue.set(queue[1..].to_vec());
            let entry = self.waiting.borrow_mut().remove(&item.id);
            if let Some(entry) = entry
                && entry.alive.get_untracked()
            {
                self.show(&entry, &shell.shell_state.focused_screen());
                return;
            }
        }
    }

    /// `reschedule()`: when the next waiting notification takes the place of the shown one; never while the shown one
    /// is held.
    pub fn reschedule(&self) {
        self.handoff.stop();
        if self.hovered.get_untracked() {
            return;
        }
        let Some(current) = self.current.get_untracked() else {
            return;
        };
        let Some(next) = self.queue.with(|queue| queue.first().copied()) else {
            return;
        };
        let now = clock();
        let at = heads_up::handoff_at(
            &Current {
                priority: heads_up::priority(current.urgency.get_untracked()),
                shown_at: self.shown_at.get_untracked(),
            },
            next.priority,
            now,
        );
        if at < 0.0 {
            return;
        }
        self.handoff
            .interval
            .set(Duration::from_secs_f64((at - now).max(0.0) / 1000.0));
        self.handoff.start();
    }

    /// `setHovered(value)`: the shown pop-up is held (a pointer on it, a finger on it, its menu) or let go: held, it
    /// neither times out nor gives its place to the next one; let go, both start again.
    pub fn set_hovered(&self, value: bool) {
        if self.hovered.get_untracked() == value {
            return;
        }
        self.hovered.set(value);
        if value {
            self.hide_timer.stop();
            self.handoff.stop();
        } else if self.current.with(Option::is_some) {
            self.restart_timeout();
            self.reschedule();
        }
    }

    /// `hideAndSnooze(entry)`.
    pub fn hide_and_snooze(&self, entry: &Rc<NotificationEntry>) {
        let is_current = self.current.with(|current| {
            current
                .as_ref()
                .is_some_and(|current| Rc::ptr_eq(current, entry))
        });
        if !is_current {
            return;
        }
        let key = if entry.desktop_entry.is_empty() {
            entry.app_name.clone()
        } else {
            entry.desktop_entry.clone()
        };
        let mut copy = self.snoozed.get_untracked();
        copy.insert(key, clock() + heads_up::SNOOZE_MS);
        self.snoozed.set(copy);
        self.finish(Some(entry));
    }

    /// `clearPopups()`.
    pub fn clear_popups(&self) {
        self.queue.set(Vec::new());
        self.waiting.borrow_mut().clear();
        let current = self.current.get_untracked();
        self.finish(current.as_ref());
    }

    /// Registers the target `notifications`: `clear(): void`, `count(): int`, `dnd(): bool`, `toggleDnd(): void`.
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, "notifications");
        let store = Rc::downgrade(&self.store);
        handler.function("clear", &[], IpcType::Void, {
            let store = store.clone();
            move |_| {
                if let Some(store) = store.upgrade() {
                    store.dismiss_all();
                }
                IpcValue::Void
            }
        });
        handler.function("count", &[], IpcType::Int, move |_| {
            IpcValue::Int(
                store
                    .upgrade()
                    .map_or(0, |store| store.count.get_untracked() as i64),
            )
        });
        let shell = self.shell.clone();
        handler.function("dnd", &[], IpcType::Bool, {
            let shell = shell.clone();
            move |_| {
                IpcValue::Bool(
                    shell
                        .upgrade()
                        .is_some_and(|shell| shell.settings.do_not_disturb.get_untracked()),
                )
            }
        });
        handler.function("toggleDnd", &[], IpcType::Void, move |_| {
            if let Some(shell) = shell.upgrade() {
                let dnd = &shell.settings.do_not_disturb;
                dnd.set(!dnd.get_untracked());
            }
            IpcValue::Void
        });
        handler
    }

    /// The timers (tests).
    #[cfg(test)]
    pub(crate) fn timers(&self) -> (&Timer, &Timer) {
        (&self.hide_timer, &self.handoff)
    }
}

impl Module for Notifications {
    fn close(&self) {
        // Dropping the instantiator disposes (closes) every window.
        let windows = self.windows.borrow_mut().take();
        drop(windows);
        self.ipc.borrow_mut().take();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::EventLoop;
    use hypertk::core::testing::ShortTempDir;

    use super::*;
    use crate::ipc::testing::call;
    use crate::notifications::notification_store::testing::{
        T0, arrive, shell, source, source_with,
    };
    use crate::notifications::notification_store::{advance_clock, set_clock};

    fn current_id(manager: &Notifications) -> Option<u32> {
        manager.current.get().map(|entry| entry.id)
    }

    fn queue_ids(manager: &Notifications) -> Vec<i64> {
        manager.queue.get().iter().map(|item| item.id).collect()
    }

    #[test]
    fn what_pops_up() {
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        // Low urgency: never; a transient one that does not pop up is expired.
        let quiet = source_with(1, "Updates", "", "", 0, true);
        arrive(&shell, &quiet);
        assert_eq!(current_id(&manager), None);
        assert_eq!(quiet.recorded(), ["expire"]);
        // Normal: shown on the focused screen (the first screen without HyperWM), for 5 s.
        arrive(&shell, &source(2, "Mail", 1));
        assert_eq!(current_id(&manager), Some(2));
        assert_eq!(manager.current_screen.get(), "HEADLESS-1");
        assert_eq!(manager.shown_at.get(), T0);
        let (hide, _) = manager.timers();
        assert!(hide.running.get());
        assert_eq!(hide.interval.get(), Duration::from_millis(5000));
        // Do not disturb: nothing.
        manager.clear_popups();
        shell.settings.do_not_disturb.set(true);
        arrive(&shell, &source(3, "Mail", 1));
        assert_eq!(current_id(&manager), None);
        shell.settings.do_not_disturb.set(false);
        // The shade open on that screen: nothing; on another screen it does not matter.
        shell.shell_state.shade_screen.set("HEADLESS-1".into());
        arrive(&shell, &source(4, "Mail", 1));
        assert_eq!(current_id(&manager), None);
        shell.shell_state.shade_screen.set("OTHER-1".into());
        arrive(&shell, &source(5, "Mail", 1));
        assert_eq!(current_id(&manager), Some(5));
        manager.clear_popups();
        shell.shell_state.shade_screen.set(String::new());
        // Locked: no pop-up.
        shell.shell_state.locked.set(true);
        arrive(&shell, &source(6, "Mail", 1));
        assert_eq!(current_id(&manager), None);
        shell.shell_state.locked.set(false);
        // Critical: stays until dismissed (no timeout).
        arrive(&shell, &source(7, "Alarm", 2));
        assert_eq!(current_id(&manager), Some(7));
        assert!(!hide.running.get());
    }

    #[test]
    fn the_queue_and_the_hand_off() {
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        let (hide, handoff) = manager.timers();
        arrive(&shell, &source(1, "Mail", 1));
        assert_eq!(current_id(&manager), Some(1));
        // The same priority waits at least 1000 ms and until the shown one had its 2000 ms.
        set_clock(T0 + 500.0);
        arrive(&shell, &source(2, "Chat", 1));
        assert_eq!(queue_ids(&manager), [2]);
        assert!(handoff.running.get());
        assert_eq!(handoff.interval.get(), Duration::from_millis(1500));
        set_clock(T0 + 1500.0);
        arrive(&shell, &source(3, "News", 1));
        assert_eq!(queue_ids(&manager), [2, 3], "the order of arrival");
        assert_eq!(handoff.interval.get(), Duration::from_millis(1000));
        // A critical one goes first and takes the place at once.
        set_clock(T0 + 1600.0);
        arrive(&shell, &source(4, "Alarm", 2));
        assert_eq!(queue_ids(&manager), [4, 2, 3]);
        assert_eq!(handoff.interval.get(), Duration::ZERO);
        handoff.triggered.emit(());
        assert_eq!(current_id(&manager), Some(4));
        assert_eq!(queue_ids(&manager), [2, 3]);
        // A lower priority waits for the critical one to end by itself.
        assert!(!handoff.running.get());
        assert!(!hide.running.get());
        // A waiting notification that was dismissed is skipped.
        let removed = shell.notification_store().notifications.get();
        let two = removed.iter().find(|entry| entry.id == 2).unwrap().clone();
        two.source.closed.emit(());
        assert_eq!(queue_ids(&manager), [3]);
        manager.finish(manager.current.get().as_ref());
        assert_eq!(current_id(&manager), Some(3));
        // Sent again while shown: the timeout starts over.
        set_clock(T0 + 3000.0);
        hide.stop();
        let three = manager.current.get().unwrap();
        manager.offer(&three);
        assert!(hide.running.get());
        assert_eq!(current_id(&manager), Some(3));
        // The hide timer ends it; nothing waits.
        hide.triggered.emit(());
        assert_eq!(current_id(&manager), None);
    }

    #[test]
    fn a_waiting_notification_sent_again_keeps_its_place() {
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        arrive(&shell, &source(1, "Mail", 1));
        arrive(&shell, &source(2, "Chat", 1));
        arrive(&shell, &source(3, "News", 1));
        let store = shell.notification_store();
        let two = store
            .notifications
            .get()
            .into_iter()
            .find(|entry| entry.id == 2)
            .unwrap();
        manager.offer(&two);
        assert_eq!(queue_ids(&manager), [2, 3]);
    }

    #[test]
    fn hovering_holds_the_pop_up() {
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        let (hide, _) = manager.timers();
        arrive(&shell, &source(1, "Mail", 1));
        manager.set_hovered(true);
        assert!(manager.hovered.get());
        assert!(!hide.running.get());
        // A restart while hovered does not start it.
        manager.restart_timeout();
        assert!(!hide.running.get());
        manager.set_hovered(false);
        assert!(hide.running.get());
        assert_eq!(hide.interval.get(), Duration::from_millis(5000));
    }

    #[test]
    fn holding_the_pop_up_holds_the_hand_off() {
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        let (hide, handoff) = manager.timers();
        arrive(&shell, &source(1, "Mail", 1));
        set_clock(T0 + 500.0);
        arrive(&shell, &source(2, "Chat", 1));
        assert!(handoff.running.get());
        // Held: neither the timeout nor the hand-off runs, and a new arrival schedules nothing.
        manager.set_hovered(true);
        assert!(!hide.running.get());
        assert!(!handoff.running.get());
        set_clock(T0 + 1500.0);
        arrive(&shell, &source(3, "News", 1));
        assert_eq!(queue_ids(&manager), [2, 3]);
        assert!(!handoff.running.get());
        assert_eq!(current_id(&manager), Some(1));
        // Let go at 3000 ms: the timeout starts over, and the hand-off is scheduled again from now (headsUp.handoffAt:
        // the same priority waits 1000 ms; the shown one has had its 2000 ms).
        set_clock(T0 + 3000.0);
        manager.set_hovered(false);
        assert!(hide.running.get());
        assert_eq!(hide.interval.get(), Duration::from_millis(5000));
        assert!(handoff.running.get());
        assert_eq!(handoff.interval.get(), Duration::from_millis(1000));
        handoff.triggered.emit(());
        assert_eq!(current_id(&manager), Some(2));
    }

    #[test]
    fn a_swipe_up_snoozes_the_app_for_a_minute() {
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        let transient = source_with(1, "Mail", "", "org.example.Mail", 1, true);
        arrive(&shell, &transient);
        let entry = manager.current.get().unwrap();
        manager.hide_and_snooze(&entry);
        assert_eq!(current_id(&manager), None);
        assert_eq!(
            transient.recorded(),
            ["expire"],
            "the shown transient one is over"
        );
        assert_eq!(
            manager.snoozed.get().get("org.example.Mail").copied(),
            Some(T0 + 60000.0)
        );
        // Quiet for a minute (by desktop entry), then it pops up again.
        set_clock(T0 + 59999.0);
        arrive(
            &shell,
            &source_with(2, "Other name", "", "org.example.Mail", 1, false),
        );
        assert_eq!(current_id(&manager), None);
        advance_clock(1.0);
        arrive(
            &shell,
            &source_with(3, "Mail", "", "org.example.Mail", 1, false),
        );
        assert_eq!(current_id(&manager), Some(3));
        // Another entry than the shown one is not snoozed.
        let store = shell.notification_store();
        let two = store
            .notifications
            .get()
            .into_iter()
            .find(|entry| entry.id == 2)
            .unwrap();
        manager.hide_and_snooze(&two);
        assert_eq!(current_id(&manager), Some(3));
    }

    #[test]
    fn dnd_the_shade_and_the_lock_clear_the_pop_ups() {
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        let fill = |first: u32| {
            arrive(&shell, &source(first, "Mail", 1));
            arrive(&shell, &source(first + 1, "Chat", 1));
            assert!(manager.current.get().is_some());
            assert_eq!(manager.queue.get().len(), 1);
        };
        fill(1);
        shell.settings.do_not_disturb.set(true);
        assert_eq!(current_id(&manager), None);
        assert!(manager.queue.get().is_empty());
        shell.settings.do_not_disturb.set(false);
        fill(3);
        shell.shell_state.shade_screen.set("OTHER-1".into());
        assert!(
            manager.current.get().is_some(),
            "another screen's shade leaves them"
        );
        shell.shell_state.shade_screen.set("HEADLESS-1".into());
        assert_eq!(current_id(&manager), None);
        assert!(manager.queue.get().is_empty());
        shell.shell_state.shade_screen.set(String::new());
        fill(5);
        shell.shell_state.locked.set(true);
        assert_eq!(current_id(&manager), None);
        assert!(manager.queue.get().is_empty());
    }

    #[test]
    fn the_ipc_target() {
        let event_loop = EventLoop::new().unwrap();
        let dir = ShortTempDir::new("hsnotif").unwrap();
        let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
        let shell = shell();
        let manager = Notifications::new(&shell).unwrap();
        let _handler = manager.register_ipc(&server);
        let path = server.path();
        let a = source(1, "Mail", 1);
        let b = source(2, "Chat", 0);
        arrive(&shell, &a);
        arrive(&shell, &b);
        assert_eq!(
            call(&event_loop, &path, "notifications", "count", &[]),
            Ok(IpcValue::Int(2))
        );
        assert_eq!(
            call(&event_loop, &path, "notifications", "dnd", &[]),
            Ok(IpcValue::Bool(false))
        );
        assert_eq!(
            call(&event_loop, &path, "notifications", "toggleDnd", &[]),
            Ok(IpcValue::Void)
        );
        assert!(shell.settings.do_not_disturb.get());
        assert_eq!(
            call(&event_loop, &path, "notifications", "dnd", &[]),
            Ok(IpcValue::Bool(true))
        );
        assert_eq!(
            call(&event_loop, &path, "notifications", "clear", &[]),
            Ok(IpcValue::Void)
        );
        assert_eq!(a.recorded(), ["dismiss"]);
        assert_eq!(b.recorded(), ["dismiss"]);
        // The signatures `qs ipc show` lists.
        let targets = server.targets();
        let target = targets
            .iter()
            .find(|target| target.target == "notifications")
            .unwrap();
        let functions: Vec<(String, usize, IpcType)> = target
            .functions
            .iter()
            .map(|function| {
                (
                    function.name.clone(),
                    function.params.len(),
                    function.returns,
                )
            })
            .collect();
        assert_eq!(
            functions,
            [
                ("clear".to_owned(), 0, IpcType::Void),
                ("count".to_owned(), 0, IpcType::Int),
                ("dnd".to_owned(), 0, IpcType::Bool),
                ("toggleDnd".to_owned(), 0, IpcType::Void),
            ]
        );
    }
}
