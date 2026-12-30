// Ported from hyper-shell (Apache-2.0):
//   Modules/Notifications/NotificationStore.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the singleton lives in the shell's context (`ShellContext::notification_store`, made when the panel's
// notification icons first need it, which is at startup, as in the QML); the server is the `Notifications` adapter
// (services/notifications.rs, served by the context). Entries and groups are `Rc`s compared by identity (`objectProp`
// keys of the QML's ScriptModels); `entry.destroy(1000)` becomes dropping the store's reference (views keep theirs as
// long as they need).
// PORT: `notificationModel.js` works on the entries' plain data (`NotificationEntry::to_model`); the store maps its
// answers back to the entries by id (a live notification's id is unique: a replacement keeps its entry).
// PORT: `Date.now()` is `clock()`, which tests may set (a virtual clock: the store's 10 s, 30 s and the pop-ups' 60 s
// rules are tested without waiting).
//
// Owner: p2-notifications.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::notifications::notification_model::{self as model, Entry};
use hypertk::{Memo, Prop, Signal, Subscription, Timer};

use crate::context::{Shell, ShellContext};
use crate::core::now_ms;
use crate::notifications::notification_entry::NotificationEntry;
use crate::notifications::notification_group::NotificationGroup;
use crate::services::notifications::NotificationSource;
use crate::services::toplevels::Toplevel;

/// `realertAfterMs`: an app that sends a notification again within this time alerts nobody a second time.
pub const REALERT_AFTER_MS: f64 = 10000.0;
/// `transientMs`: a transient notification is dropped after this long even when no pop-up took care of it.
pub const TRANSIENT_MS: f64 = 30000.0;
/// The interval of the timer that drops transient notifications nobody showed.
const TRANSIENT_CHECK_MS: u64 = 5000;
/// The interval of `now`'s updates.
const NOW_INTERVAL_MS: u64 = 30000;

thread_local! {
    /// The virtual time of tests (`None`: the real time).
    static VIRTUAL_CLOCK: Cell<Option<f64>> = const { Cell::new(None) };
}

/// `Date.now()` for the notifications: the time in ms since the epoch (a test's virtual time once it set one).
pub(crate) fn clock() -> f64 {
    VIRTUAL_CLOCK.with(Cell::get).unwrap_or_else(now_ms)
}

/// Tests: sets the virtual time of this thread.
#[cfg(test)]
pub(crate) fn set_clock(ms: f64) {
    VIRTUAL_CLOCK.with(|clock| clock.set(Some(ms)));
}

/// Tests: moves the virtual time on.
#[cfg(test)]
pub(crate) fn advance_clock(ms: f64) {
    VIRTUAL_CLOCK.with(|clock| clock.set(Some(clock.get().unwrap_or(0.0) + ms)));
}

/// The notifications of the desktop: what the server has received, kept for the shade, the notification icons, the
/// pop-ups and (P4) the lock screen. See the QML file's header for what it offers.
pub struct NotificationStore {
    /// `notifications`: every notification kept (not transient), newest first.
    pub notifications: Prop<Vec<Rc<NotificationEntry>>>,
    /// `groups`: the same grouped by app, in the order the shade lists them; a group keeps its object while it exists.
    pub groups: Prop<Vec<Rc<NotificationGroup>>>,
    /// `count`.
    pub count: Memo<usize>,
    /// `unreadCount`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub unread_count: Memo<usize>,
    /// `doNotDisturb`: `Settings.doNotDisturb`.
    #[allow(
        dead_code,
        reason = "a member of the contract's public interface (docs/SHELL.md section 22) that no file reads yet"
    )]
    pub do_not_disturb: Memo<bool>,
    /// `shadeOpen`: the shade is open somewhere (what comes now is seen at once).
    pub shade_open: Memo<bool>,
    /// `now`: the time in ms, updated every 30 seconds while there are notifications.
    pub now: Prop<f64>,
    /// `arrived(entry)`: a notification came, or its app sent it again: it may pop up.
    pub arrived: Signal<Rc<NotificationEntry>>,
    /// `removed(entry)`: a notification is gone.
    pub removed: Signal<Rc<NotificationEntry>>,
    shell: Weak<ShellContext>,
    this: Weak<NotificationStore>,
    /// `all`: every entry, in the order they came (newest first).
    all: Prop<Vec<Rc<NotificationEntry>>>,
    /// `unread`.
    unread: Prop<usize>,
    /// `groupObjects`.
    group_objects: RefCell<HashMap<String, Rc<NotificationGroup>>>,
    /// The timer for transient notifications nobody showed.
    transient_timer: Timer,
    /// The timer of `now`.
    now_timer: Timer,
    /// `onNotification`, `onShadeOpenChanged`.
    subscriptions: RefCell<Vec<Subscription>>,
}

impl NotificationStore {
    /// The singleton: follows the server's `arrived` (`onNotification`), the shade (`markAllSeen` when it opens), the
    /// two timers.
    pub fn new(shell: &Shell) -> Rc<NotificationStore> {
        let all: Prop<Vec<Rc<NotificationEntry>>> = Prop::new(Vec::new());
        let notifications: Prop<Vec<Rc<NotificationEntry>>> = Prop::new(Vec::new());
        let unread = Prop::new(0usize);
        let count = {
            let notifications = notifications.clone();
            Memo::new(move || notifications.with(Vec::len))
        };
        let unread_count = unread.read_only();
        let do_not_disturb = {
            let prop = shell.settings.do_not_disturb.clone();
            Memo::new(move || prop.get())
        };
        let shade_open = {
            let shade_screen = shell.shell_state.shade_screen.clone();
            Memo::new(move || !shade_screen.with(String::is_empty))
        };
        let transient_timer = Timer::with_interval(Duration::from_millis(TRANSIENT_CHECK_MS));
        transient_timer.repeat.set(true);
        {
            let all = all.clone();
            transient_timer
                .running
                .bind(move || all.with(|all| all.iter().any(|entry| entry.ephemeral)));
        }
        let now_timer = Timer::with_interval(Duration::from_millis(NOW_INTERVAL_MS));
        now_timer.repeat.set(true);
        {
            let count = count.clone();
            now_timer.running.bind(move || count.get() > 0);
        }
        let store = Rc::new_cyclic(|this| NotificationStore {
            notifications,
            groups: Prop::new(Vec::new()),
            count,
            unread_count,
            do_not_disturb,
            shade_open,
            now: Prop::new(clock()),
            arrived: Signal::new(),
            removed: Signal::new(),
            shell: Rc::downgrade(shell),
            this: this.clone(),
            all,
            unread,
            group_objects: RefCell::new(HashMap::new()),
            transient_timer,
            now_timer,
            subscriptions: RefCell::new(Vec::new()),
        });
        store.connect(shell);
        store
    }

    fn connect(self: &Rc<Self>, shell: &Shell) {
        let weak = Rc::downgrade(self);
        let mut subscriptions = self.subscriptions.borrow_mut();
        // NotificationServer.onNotification (the adapter tracks every notification).
        subscriptions.push(shell.services.notifications.arrived.connect({
            let weak = weak.clone();
            move |source| {
                if let Some(store) = weak.upgrade() {
                    store.add(source.clone());
                }
            }
        }));
        subscriptions.push(self.shade_open.on_change({
            let weak = weak.clone();
            move |&open| {
                if let Some(store) = weak.upgrade()
                    && open
                {
                    store.mark_all_seen();
                }
            }
        }));
        subscriptions.push(self.transient_timer.triggered.connect({
            let weak = weak.clone();
            move |_| {
                if let Some(store) = weak.upgrade() {
                    store.expire_transients();
                }
            }
        }));
        subscriptions.push(self.now_timer.triggered.connect(move |_| {
            if let Some(store) = weak.upgrade() {
                store.now.set(clock());
            }
        }));
    }

    /// The transient timer's `onTriggered`: drops the transient notifications older than `transientMs`.
    fn expire_transients(&self) {
        let time = clock();
        let old: Vec<Rc<NotificationEntry>> = self.all.with(|all| {
            all.iter()
                .filter(|entry| entry.ephemeral && time - entry.time.get_untracked() > TRANSIENT_MS)
                .cloned()
                .collect()
        });
        for entry in old {
            self.expire(&entry);
        }
    }

    /// `add(source)`.
    pub fn add(&self, source: Rc<NotificationSource>) {
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let entry = NotificationEntry::new(&shell, source.clone());
        // GNOME's `enable` of the application, off: its notification is dropped (the sender is told it was dismissed).
        if !entry.policy(&shell.gnome_settings()).enable {
            source.dismiss();
            return;
        }
        entry
            .seen
            .set(self.shade_open.get_untracked() || source.last_generation);
        self.now.set(clock());
        {
            let (store, weak_entry) = (self.weak_self(), Rc::downgrade(&entry));
            entry
                .closed
                .connect(move |_| {
                    if let (Some(store), Some(entry)) = (store.upgrade(), weak_entry.upgrade()) {
                        store.drop_entry(&entry);
                    }
                })
                .detach();
        }
        {
            let (store, weak_entry) = (self.weak_self(), Rc::downgrade(&entry));
            entry
                .updated
                .connect(move |_| {
                    if let (Some(store), Some(entry)) = (store.upgrade(), weak_entry.upgrade()) {
                        store.update(&entry);
                    }
                })
                .detach();
        }
        let mut all = vec![entry.clone()];
        all.extend(self.all.get_untracked());
        self.all.set(all);
        // An app may keep so many notifications; the oldest of its own make room.
        let models = self.models_of_all();
        let key = model::app_key(&entry.to_model());
        for old in model::over_limit(&models, &key, None) {
            if let Some(old) = self.find_in_all(old.id) {
                old.source.expire();
            }
        }
        self.refresh();
        if self
            .all
            .with(|all| all.iter().any(|other| Rc::ptr_eq(other, &entry)))
        {
            self.arrived.emit(entry);
        }
    }

    fn weak_self(&self) -> Weak<NotificationStore> {
        self.this.clone()
    }

    fn models_of_all(&self) -> Vec<Entry> {
        self.all
            .with(|all| all.iter().map(|entry| entry.to_model()).collect())
    }

    fn find_in_all(&self, id: i64) -> Option<Rc<NotificationEntry>> {
        self.all
            .with(|all| all.iter().find(|entry| i64::from(entry.id) == id).cloned())
    }

    /// `update(entry)`: an app sent a notification again under the same id.
    pub fn update(&self, entry: &Rc<NotificationEntry>) {
        if !entry.alive.get_untracked() {
            return;
        }
        let time = clock();
        let realert = time - entry.time.get_untracked() > REALERT_AFTER_MS;
        if realert {
            entry.time.set(time);
            entry.seen.set(self.shade_open.get_untracked());
        }
        self.refresh();
        if realert {
            self.arrived.emit(entry.clone());
        }
    }

    /// `drop(entry)`.
    pub fn drop_entry(&self, entry: &Rc<NotificationEntry>) {
        let all: Vec<Rc<NotificationEntry>> = self.all.with(|all| {
            all.iter()
                .filter(|other| !Rc::ptr_eq(other, entry))
                .cloned()
                .collect()
        });
        self.all.set(all);
        self.refresh();
        self.removed.emit(entry.clone());
    }

    /// `refresh()`: sorts, groups and counts again.
    pub fn refresh(&self) {
        let kept: Vec<Rc<NotificationEntry>> = self.all.with(|all| {
            all.iter()
                .filter(|entry| !entry.ephemeral)
                .cloned()
                .collect()
        });
        let by_id: HashMap<i64, Rc<NotificationEntry>> = kept
            .iter()
            .map(|entry| (i64::from(entry.id), entry.clone()))
            .collect();
        let models: Vec<Entry> = kept.iter().map(|entry| entry.to_model()).collect();
        let sorted = model::newest_first(&models);
        let shown: Vec<Rc<NotificationEntry>> = sorted
            .iter()
            .filter_map(|model| by_id.get(&model.id).cloned())
            .collect();
        self.notifications.set(shown.clone());
        self.unread.set(
            shown
                .iter()
                .filter(|entry| !entry.seen.get_untracked())
                .count(),
        );
        let mut keep = std::collections::HashSet::new();
        let next: Vec<Rc<NotificationGroup>> = model::build_groups(&sorted)
            .into_iter()
            .map(|spec| {
                let group = self
                    .group_objects
                    .borrow_mut()
                    .entry(spec.key.clone())
                    .or_insert_with(|| NotificationGroup::new(&spec.key))
                    .clone();
                group.section.set(spec.section.as_str().to_owned());
                group.app_key.set(spec.app_key.clone());
                group.entries.set(
                    spec.entries
                        .iter()
                        .filter_map(|model| by_id.get(&model.id).cloned())
                        .collect(),
                );
                group.time.set(spec.time);
                group.critical.set(spec.critical);
                keep.insert(spec.key);
                group
            })
            .collect();
        self.groups.set(next);
        // The groups that are gone.
        self.group_objects
            .borrow_mut()
            .retain(|key, _| keep.contains(key));
    }

    /// `markAllSeen()`.
    pub fn mark_all_seen(&self) {
        for entry in self.all.get_untracked() {
            entry.seen.set(true);
        }
        self.refresh();
    }

    /// `dismiss(entry)`.
    pub fn dismiss(&self, entry: &Rc<NotificationEntry>) {
        if entry.alive.get_untracked() {
            entry.source.dismiss();
        }
    }

    /// `expire(entry)`: a transient notification whose pop-up is over.
    pub fn expire(&self, entry: &Rc<NotificationEntry>) {
        if entry.alive.get_untracked() && entry.ephemeral {
            entry.source.expire();
        }
    }

    /// `dismissAll()`.
    pub fn dismiss_all(&self) {
        for entry in self.notifications.get_untracked() {
            self.dismiss(&entry);
        }
    }

    /// `dismissSection(section)`: "alerting" or "silent".
    pub fn dismiss_section(&self, section: &str) {
        let entries: Vec<Rc<NotificationEntry>> = self.notifications.with(|shown| {
            shown
                .iter()
                .filter(|entry| {
                    model::section_of(entry.urgency.get_untracked()).as_str() == section
                })
                .cloned()
                .collect()
        });
        for entry in entries {
            self.dismiss(&entry);
        }
    }

    /// `dismissGroup(group)`: each of `group.entries` (NotificationMenu passes `{entries: sameApp(entry)}`).
    pub fn dismiss_group(&self, entries: &[Rc<NotificationEntry>]) {
        for entry in entries {
            self.dismiss(entry);
        }
    }

    /// `windowOf(entry)`: the window of the app that sent it, if it has one open.
    pub fn window_of(&self, entry: &NotificationEntry) -> Option<Toplevel> {
        let shell = self.shell.upgrade()?;
        let wanted: Vec<String> = [&entry.desktop_entry, &entry.app_name]
            .into_iter()
            .map(|name| name.to_lowercase())
            .filter(|name| !name.is_empty())
            .collect();
        let toplevels = shell.services.toplevels.toplevels.get_untracked();
        if let Some(toplevel) = toplevels
            .iter()
            .find(|toplevel| wanted.contains(&toplevel.app_id.get_untracked().to_lowercase()))
        {
            return Some(toplevel.clone());
        }
        toplevels
            .iter()
            .find(|toplevel| {
                let app = hypertk::untracked(|| {
                    shell
                        .services
                        .desktop_entries
                        .heuristic_lookup(&toplevel.app_id.get_untracked())
                });
                app.is_some_and(|app| wanted.contains(&app.id().to_lowercase()))
            })
            .cloned()
    }

    /// `invokeDefault(entry)`: its default action, else the app's window comes forward; then it goes, unless resident.
    pub fn invoke_default(&self, entry: &Rc<NotificationEntry>) {
        if !entry.alive.get_untracked() {
            return;
        }
        if let Some(action) = entry.default_action.get_untracked() {
            // Quickshell dismisses the notification unless it is resident.
            entry.source.invoke(&action.identifier);
            return;
        }
        if let Some(window) = self.window_of(entry) {
            window.activate();
        }
        if !entry.resident {
            self.dismiss(entry);
        }
    }

    /// `invokeAction(entry, identifier)`.
    pub fn invoke_action(&self, entry: &Rc<NotificationEntry>, identifier: &str) {
        if !entry.alive.get_untracked() {
            return;
        }
        let found = entry
            .actions
            .get_untracked()
            .iter()
            .any(|action| action.identifier == identifier);
        if found {
            entry.source.invoke(identifier);
        }
    }
}

/// What the notifications' unit tests share: a headless shell, sources and arrivals on a virtual clock.
#[cfg(test)]
pub(crate) mod testing {
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;

    use hypertk_svc_desktop::DesktopEntry;

    use super::set_clock;
    use crate::context::{HeadlessOptions, Shell, ShellContext};
    use crate::services::desktop_entries::AppEntry;
    use crate::services::notifications::{NotificationAction, NotificationSource};

    /// The virtual time the tests start at (ms since the epoch).
    pub(crate) const T0: f64 = 1_700_000_000_000.0;

    /// A headless shell on the virtual clock.
    pub(crate) fn shell() -> Shell {
        set_clock(T0);
        ShellContext::headless(HeadlessOptions::default())
    }

    /// A notification of `app` (name only) with a summary and a body.
    pub(crate) fn source(id: u32, app: &str, urgency: i32) -> Rc<NotificationSource> {
        NotificationSource::headless(id, app, "", "", "Title", "Body", urgency, false)
    }

    /// A notification with its desktop entry and app icon.
    pub(crate) fn source_with(
        id: u32,
        app: &str,
        icon: &str,
        desktop_entry: &str,
        urgency: i32,
        transient: bool,
    ) -> Rc<NotificationSource> {
        NotificationSource::headless(
            id,
            app,
            icon,
            desktop_entry,
            "Title",
            "Body",
            urgency,
            transient,
        )
    }

    /// An action.
    pub(crate) fn action(identifier: &str, text: &str) -> NotificationAction {
        NotificationAction {
            identifier: identifier.to_owned(),
            text: text.to_owned(),
        }
    }

    /// The server's `onNotification` (the store must exist: `shell.notification_store()`).
    pub(crate) fn arrive(shell: &Shell, source: &Rc<NotificationSource>) {
        shell.services.notifications.arrived.emit(source.clone());
    }

    /// A desktop entry without `Exec` (nothing can start).
    pub(crate) fn app_entry(id: &str, name: &str, icon: &str, wm_class: &str) -> AppEntry {
        let mut text = format!("[Desktop Entry]\nType=Application\nName={name}\nIcon={icon}\n");
        if !wm_class.is_empty() {
            text.push_str(&format!("StartupWMClass={wm_class}\n"));
        }
        let parsed =
            DesktopEntry::parse(&text, &format!("{id}.desktop"), Path::new("/fixture"), None)
                .expect("a fixture entry");
        AppEntry::new(Arc::new(parsed))
    }

    /// The fixtures of p2-notifications.
    pub(crate) fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/p2-notifications")
            .join(name)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::testing::{T0, action, app_entry, arrive, shell, source, source_with};
    use super::*;

    fn ids(entries: &[Rc<NotificationEntry>]) -> Vec<u32> {
        entries.iter().map(|entry| entry.id).collect()
    }

    /// The arrivals the store announces.
    fn arrivals(store: &NotificationStore) -> (Rc<RefCell<Vec<u32>>>, Subscription) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let subscription = {
            let log = log.clone();
            store
                .arrived
                .connect(move |entry| log.borrow_mut().push(entry.id))
        };
        (log, subscription)
    }

    #[test]
    fn newest_first_groups_and_sections() {
        // notificationModel.js's test data: Mail 10, Chat 20, Mail 30, Mail (low) 40.
        let shell = shell();
        let store = shell.notification_store();
        for (id, app, urgency, time) in [
            (1, "Mail", 1, 10.0),
            (2, "Chat", 1, 20.0),
            (3, "Mail", 1, 30.0),
            (4, "Mail", 0, 40.0),
        ] {
            set_clock(T0 + time);
            arrive(&shell, &source(id, app, urgency));
        }
        assert_eq!(ids(&store.notifications.get()), [4, 3, 2, 1]);
        assert_eq!(store.count.get(), 4);
        let groups = store.groups.get();
        let keys: Vec<String> = groups.iter().map(|group| group.key.clone()).collect();
        assert_eq!(keys, ["alerting|mail", "alerting|chat", "silent|mail"]);
        assert_eq!(ids(&groups[0].entries.get()), [3, 1]);
        assert_eq!(groups[0].time.get(), T0 + 30.0);
        assert_eq!(groups[2].section.get(), "silent");
        assert_eq!(groups[0].label.get(), "Mail");
        assert_eq!(groups[0].count.get(), 2);
        // A group keeps its object while it exists.
        let mail = groups[0].clone();
        set_clock(T0 + 50.0);
        arrive(&shell, &source(5, "Chat", 1));
        let groups = store.groups.get();
        assert_eq!(groups[0].key, "alerting|chat");
        assert!(Rc::ptr_eq(&groups[1], &mail));
        assert_eq!(ids(&groups[0].entries.get()), [5, 2]);
    }

    #[test]
    fn unread_until_the_shade_opens() {
        let shell = shell();
        let store = shell.notification_store();
        arrive(&shell, &source(1, "Mail", 1));
        arrive(&shell, &source(2, "Chat", 1));
        assert_eq!(store.unread_count.get(), 2);
        shell.shell_state.shade_screen.set("HEADLESS-1".into());
        assert!(store.shade_open.get());
        assert_eq!(store.unread_count.get(), 0);
        // What comes while the shade is open is seen at once.
        arrive(&shell, &source(3, "Mail", 1));
        assert_eq!(store.unread_count.get(), 0);
        shell.shell_state.shade_screen.set(String::new());
        arrive(&shell, &source(4, "Mail", 1));
        assert_eq!(store.unread_count.get(), 1);
    }

    #[test]
    fn an_update_alerts_again_only_after_ten_seconds() {
        let shell = shell();
        let store = shell.notification_store();
        let (log, _subscription) = arrivals(&store);
        let mail = source(1, "Mail", 1);
        arrive(&shell, &mail);
        assert_eq!(*log.borrow(), [1]);
        let entry = store.notifications.get()[0].clone();
        entry.seen.set(true);
        // Within 10 s: the same notification changes, nobody is alerted.
        set_clock(T0 + REALERT_AFTER_MS);
        mail.summary.set("Progress 50%".into());
        assert_eq!(*log.borrow(), [1]);
        assert_eq!(entry.time.get(), T0);
        assert_eq!(entry.summary.get(), "Progress 50%");
        // After them: it alerts again, its time is now and it is unseen.
        set_clock(T0 + REALERT_AFTER_MS + 1.0);
        mail.body.set("Done".into());
        assert_eq!(*log.borrow(), [1, 1]);
        assert_eq!(entry.time.get(), T0 + REALERT_AFTER_MS + 1.0);
        assert!(!entry.seen.get());
    }

    #[test]
    fn transient_notifications_are_not_kept_and_expire_after_30_seconds() {
        let shell = shell();
        let store = shell.notification_store();
        let (log, _subscription) = arrivals(&store);
        let transient = source_with(1, "Volume", "", "", 1, true);
        arrive(&shell, &transient);
        assert_eq!(*log.borrow(), [1], "it may pop up");
        assert_eq!(store.count.get(), 0, "it is not kept");
        assert!(store.transient_timer.running.get());
        assert_eq!(
            store.transient_timer.interval.get(),
            std::time::Duration::from_millis(5000)
        );
        set_clock(T0 + TRANSIENT_MS);
        store.expire_transients();
        assert!(transient.recorded().is_empty());
        set_clock(T0 + TRANSIENT_MS + 1.0);
        store.expire_transients();
        assert_eq!(transient.recorded(), ["expire"]);
        // The server closes it.
        transient.closed.emit(());
        assert!(!store.transient_timer.running.get());
    }

    #[test]
    fn an_app_keeps_at_most_fifty() {
        let shell = shell();
        let store = shell.notification_store();
        let sources: Vec<_> = (1..=51).map(|id| source(id, "Spam", 1)).collect();
        for (index, source) in sources.iter().enumerate() {
            set_clock(T0 + index as f64);
            arrive(&shell, source);
        }
        assert_eq!(
            store.count.get(),
            51,
            "the expired one goes when the server closes it"
        );
        assert_eq!(sources[0].recorded(), ["expire"]);
        for source in &sources[1..] {
            assert!(source.recorded().is_empty(), "{}", source.id);
        }
    }

    #[test]
    fn dismissing_reaches_the_sources() {
        let shell = shell();
        let store = shell.notification_store();
        let a = source(1, "Mail", 1);
        let b = source(2, "Mail", 0);
        let c = source(3, "Chat", 1);
        for source in [&a, &b, &c] {
            arrive(&shell, source);
        }
        let entry = |id: u32| {
            store
                .notifications
                .get()
                .into_iter()
                .find(|entry| entry.id == id)
                .unwrap()
        };
        store.dismiss(&entry(1));
        assert_eq!(a.recorded(), ["dismiss"]);
        store.expire(&entry(1));
        assert!(
            a.recorded().is_empty(),
            "not transient: expire does nothing"
        );
        store.dismiss_section("silent");
        assert_eq!(b.recorded(), ["dismiss"]);
        assert!(c.recorded().is_empty());
        store.dismiss_group(&[entry(3), entry(1)]);
        assert_eq!(c.recorded(), ["dismiss"]);
        assert_eq!(a.recorded(), ["dismiss"]);
        store.dismiss_all();
        assert_eq!(a.recorded(), ["dismiss"]);
        assert_eq!(b.recorded(), ["dismiss"]);
        assert_eq!(c.recorded(), ["dismiss"]);
        // Closed: the entry goes, `removed` follows, and it takes no more requests.
        let removed = Rc::new(Cell::new(0));
        let _subscription = {
            let removed = removed.clone();
            store.removed.connect(move |entry| removed.set(entry.id))
        };
        let gone = entry(1);
        a.closed.emit(());
        assert!(!gone.alive.get());
        assert_eq!(removed.get(), 1);
        assert_eq!(ids(&store.notifications.get()), [3, 2]);
        store.dismiss(&gone);
        assert!(a.recorded().is_empty());
    }

    #[test]
    fn invoking_the_default_action_or_the_window() {
        let shell = shell();
        let store = shell.notification_store();
        // With a default action: it is invoked (Quickshell dismisses).
        let with_default = source(1, "Mail", 1);
        with_default
            .actions
            .set(vec![action("default", "Open"), action("reply", "Reply")]);
        arrive(&shell, &with_default);
        let entry = store.notifications.get()[0].clone();
        assert_eq!(entry.actions.get(), [action("reply", "Reply")]);
        store.invoke_default(&entry);
        assert_eq!(with_default.recorded(), ["invoke default"]);
        store.invoke_action(&entry, "reply");
        assert_eq!(with_default.recorded(), ["invoke reply"]);
        store.invoke_action(&entry, "unknown");
        assert!(with_default.recorded().is_empty());

        // Without: the app's window comes forward (by app id, ignoring case), then the notification goes.
        let activated = Rc::new(Cell::new(0));
        let window = {
            let activated = activated.clone();
            Toplevel::new(
                7,
                "org.example.Mail",
                "Inbox",
                false,
                Vec::new(),
                move || {
                    activated.set(activated.get() + 1);
                },
            )
        };
        shell.services.toplevels.toplevels.set(vec![window.clone()]);
        let plain = source_with(2, "Mail", "", "org.example.mail", 1, false);
        arrive(&shell, &plain);
        let entry = store.notifications.get()[0].clone();
        assert_eq!(store.window_of(&entry), Some(window));
        store.invoke_default(&entry);
        assert_eq!(activated.get(), 1);
        assert_eq!(plain.recorded(), ["dismiss"]);

        // Through the desktop entry of the window's class.
        shell.services.desktop_entries.set_entries(vec![app_entry(
            "org.example.Chat",
            "Chat",
            "chat",
            "chat-bin",
        )]);
        let chat_window = Toplevel::new(8, "chat-bin", "Chat", false, Vec::new(), || {});
        shell
            .services
            .toplevels
            .toplevels
            .set(vec![chat_window.clone()]);
        let chat = source_with(3, "Chat", "", "org.example.Chat", 1, false);
        arrive(&shell, &chat);
        let entry = store.notifications.get()[0].clone();
        assert_eq!(store.window_of(&entry), Some(chat_window));
        // No window: only the dismissal.
        shell.services.toplevels.toplevels.set(Vec::new());
        assert_eq!(store.window_of(&entry), None);
        store.invoke_default(&entry);
        assert_eq!(chat.recorded(), ["dismiss"]);
    }

    #[test]
    fn now_follows_the_arrivals() {
        let shell = shell();
        let store = shell.notification_store();
        assert!(!store.now_timer.running.get());
        set_clock(T0 + 5000.0);
        arrive(&shell, &source(1, "Mail", 1));
        assert_eq!(store.now.get(), T0 + 5000.0);
        assert!(store.now_timer.running.get());
        assert_eq!(
            store.now_timer.interval.get(),
            std::time::Duration::from_millis(30000)
        );
        set_clock(T0 + 35000.0);
        store.now_timer.triggered.emit(());
        assert_eq!(store.now.get(), T0 + 35000.0);
    }
}
