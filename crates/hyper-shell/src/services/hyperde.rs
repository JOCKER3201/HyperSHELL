// hyper-shell, no QML counterpart: the shell's D-Bus services for HyperDE's session manager,
// `org.hyperde.Shell.ScreenShield` and `org.hyperde.Shell.EndSessionDialog`, and the session manager's inhibitors
// the idle policy follows (docs/SHELL-P7.md section 8).
//
// `HyperdeShell` serves the bus name `org.hyperde.Shell` through hyperde-dbus (HyperWM's repository), on hypertk-dbus's
// bus: `ScreenShield.Lock` asks the lock module to lock, `GetActive` and `ActiveChanged` follow "the lock screen or
// the screensaver is up", `GetActiveTime` counts how long, `GetSessionIdleTime` and `SimulateUserActivity` come from
// the idle policy; `EndSessionDialog.Open` shows the shell's end-session dialog (`dialogs::end_session`) with the
// inhibitors it lists, and the dialog's outcome comes back as `ConfirmedLogout`, `ConfirmedShutdown`,
// `ConfirmedReboot`, `ConfirmedSuspend` or `Canceled`, then `Closed`. The interfaces' handlers are `Send + Sync`: they
// read snapshots the main thread keeps (`Shared`) and pass requests to it through a `Forwarder`; nothing blocks.
//
// `InhibitorFollower` reads HyperDE's `org.hyperde.SessionManager` `Inhibitor` objects (the ones with the idle flag)
// while that name is on the bus and follows `InhibitorAdded` and `InhibitorRemoved`.
//
// Owner: shell-lock.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use hyperde_dbus::end_session_dialog::{EndSessionDialogHandler, EndSessionDialogServer};
use hyperde_dbus::screen_shield::{ScreenShieldHandler, ScreenShieldServer};
use hyperde_dbus::zbus::fdo;
use hyperde_dbus::{
    END_SESSION_DIALOG_PATH, EndSessionAction, INHIBITOR_INTERFACE, INHIBITOR_PATH_PREFIX,
    InhibitFlags, SCREEN_SHIELD_PATH, SESSION_MANAGER_BUS_NAME, SESSION_MANAGER_INTERFACE,
    SESSION_MANAGER_PATH, SHELL_BUS_NAME,
};
use hypertk::{Memo, Prop, Subscription};
use hypertk_dbus::zvariant::{OwnedObjectPath, OwnedValue};
use hypertk_dbus::{
    Bus, Forwarder, NameFlags, NameWatch, OwnedName, Served, SignalWatch, forwarder, signal_rule,
};

use crate::context::Shell;
use crate::dialogs::end_session::{EndSession, EndSessionOutcome};
use crate::dialogs::end_session_dialog::{EndSessionInhibitor, EndSessionRequest};
use crate::idle::IdlePolicy;
use crate::idle::screensaver_service::Inhibitor;

/// What the screen shield reaches in the shell.
pub struct ShieldLinks {
    /// The lock screen is up.
    pub locked: Memo<bool>,
    /// The screensaver is shown.
    pub screensaver_shown: Memo<bool>,
    /// `Lock`: asks the lock module to lock.
    pub lock: Box<dyn Fn()>,
    /// `SetActive`: shows or hides the screensaver.
    pub set_screensaver: Box<dyn Fn(bool) -> bool>,
    /// The screensaver can be shown: the idle policy is running. `SetActive` answers false while it is not.
    pub screensaver_available: Prop<bool>,
    /// Since when the session has been idle (the idle policy).
    pub idle_since: Prop<Option<Instant>>,
    /// Asks for the idle time to be tracked.
    pub track_idle_time: Box<dyn Fn()>,
    /// `SimulateUserActivity`.
    pub simulate_activity: Box<dyn Fn()>,
}

impl ShieldLinks {
    /// The links of a shell: the lock request of `ShellState`, its `locked`, and the idle policy.
    pub fn of_shell(shell: &Shell, policy: &Rc<IdlePolicy>) -> ShieldLinks {
        let lock = crate::idle::LockLink::from_shell_state(&shell.shell_state);
        let weak = Rc::downgrade(policy);
        let set_screensaver = {
            let weak = weak.clone();
            move |active: bool| {
                let Some(policy) = weak.upgrade() else {
                    return false;
                };
                if !policy.is_started() {
                    return false;
                }
                policy.screensaver_commands.emit(if active {
                    crate::idle::ScreensaverCommand::Activate
                } else {
                    crate::idle::ScreensaverCommand::Hide("SetActive(false)")
                });
                true
            }
        };
        let (track, simulate) = (policy.clone(), policy.clone());
        ShieldLinks {
            locked: lock.locked.clone(),
            screensaver_shown: policy.screensaver_shown.read_only(),
            lock: Box::new(move || lock.request()),
            set_screensaver: Box::new(set_screensaver),
            screensaver_available: policy.running.clone(),
            idle_since: policy.idle_since.clone(),
            track_idle_time: Box::new(move || track.track_idle_time()),
            simulate_activity: Box::new(move || simulate.simulate_activity()),
        }
    }
}

/// The state the interfaces' handlers read on zbus's threads.
#[derive(Default)]
struct Shared {
    active: AtomicBool,
    /// The screensaver can be shown (`ShieldLinks::screensaver_available`).
    screensaver_available: AtomicBool,
    active_since: Mutex<Option<Instant>>,
    idle_since: Mutex<Option<Instant>>,
}

impl Shared {
    fn seconds_since(slot: &Mutex<Option<Instant>>) -> u32 {
        let since = *slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        since.map_or(0, |since| {
            u32::try_from(since.elapsed().as_secs()).unwrap_or(u32::MAX)
        })
    }

    fn set_since(slot: &Mutex<Option<Instant>>, value: Option<Instant>) {
        *slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = value;
    }
}

/// What the interfaces forward to the main thread.
enum Request {
    Lock,
    SetActive(bool),
    SimulateActivity,
    Open {
        action: EndSessionAction,
        seconds: u32,
        inhibitors: Vec<String>,
    },
    Close,
}

struct ShieldHandler {
    forward: Forwarder<Request>,
    shared: Arc<Shared>,
}

impl ShieldHandler {
    fn send(&self, request: Request) -> fdo::Result<()> {
        self.forward
            .send(request)
            .map_err(|_| fdo::Error::Failed("the shell is not running".to_owned()))
    }
}

impl ScreenShieldHandler for ShieldHandler {
    fn lock(&self) -> fdo::Result<()> {
        self.send(Request::Lock)
    }

    fn get_active(&self) -> fdo::Result<bool> {
        Ok(self.shared.active.load(Ordering::SeqCst))
    }

    fn set_active(&self, active: bool) -> fdo::Result<bool> {
        // Without the idle policy there is no screensaver to show: not honoured, and nothing is asked of the shell.
        if !self.shared.screensaver_available.load(Ordering::SeqCst) {
            return Ok(false);
        }
        self.send(Request::SetActive(active))?;
        Ok(true)
    }

    fn get_active_time(&self) -> fdo::Result<u32> {
        Ok(Shared::seconds_since(&self.shared.active_since))
    }

    fn get_session_idle_time(&self) -> fdo::Result<u32> {
        Ok(Shared::seconds_since(&self.shared.idle_since))
    }

    fn simulate_user_activity(&self) -> fdo::Result<()> {
        self.send(Request::SimulateActivity)
    }
}

struct DialogHandler {
    forward: Forwarder<Request>,
}

impl EndSessionDialogHandler for DialogHandler {
    fn open(
        &self,
        action: EndSessionAction,
        seconds_to_stay_open: u32,
        inhibitors: Vec<OwnedObjectPath>,
    ) -> fdo::Result<()> {
        self.forward
            .send(Request::Open {
                action,
                seconds: seconds_to_stay_open,
                inhibitors: inhibitors
                    .iter()
                    .map(|path| path.as_str().to_owned())
                    .collect(),
            })
            .map_err(|_| fdo::Error::Failed("the shell is not running".to_owned()))
    }

    fn close(&self) -> fdo::Result<()> {
        self.forward
            .send(Request::Close)
            .map_err(|_| fdo::Error::Failed("the shell is not running".to_owned()))
    }
}

/// The bus and what is served on it.
struct Link {
    #[allow(
        dead_code,
        reason = "keeps the connection alive while it serves; the tests read it"
    )]
    bus: Bus,
    shield: Served<ScreenShieldServer>,
    dialog: Served<EndSessionDialogServer>,
    _name: OwnedName,
    _registration: hypertk::core::Registration,
}

/// The shell's services for HyperDE (docs/SHELL-P7.md section 8.1 and 8.2).
pub struct HyperdeShell {
    this: Weak<HyperdeShell>,
    links: ShieldLinks,
    end_session: Rc<EndSession>,
    shared: Arc<Shared>,
    /// Bumped by every `Open` and `Close`: an `Open` that waits for the inhibitors' properties then knows it is stale.
    open_generation: Cell<u64>,
    /// An `Open` was accepted and its inhibitors are still being read: the dialog does not show yet.
    open_pending: Cell<bool>,
    /// Whether the shell owns `org.hyperde.Shell`.
    pub serving: Prop<bool>,
    link: RefCell<Option<Link>>,
    /// The dialog's outcomes not yet sent as signals.
    pending: RefCell<VecDeque<EndSessionOutcome>>,
    draining: Cell<bool>,
    /// "The lock screen or the screensaver is up" (`GetActive`).
    active: RefCell<Option<Memo<bool>>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

impl HyperdeShell {
    /// The service of a shell on the session bus: made while serving can begin (the bus connects on the loop). With
    /// nobody to serve (a headless context) nothing is made.
    pub fn serve_session(shell: &Shell) -> Option<Rc<HyperdeShell>> {
        // The unit tests never reach for the real buses: a shell with an app (an embedded one, in the lock's tests)
        // would build the idle policy, which opens the system bus, and serve on the session bus.
        if cfg!(test) {
            return None;
        }
        shell.app.as_ref()?;
        let service = HyperdeShell::headless(
            ShieldLinks::of_shell(shell, &shell.idle_policy()),
            EndSession::new(shell),
        );
        let weak = Rc::downgrade(&service);
        hypertk::core::spawn_local(async move {
            match Bus::session().await {
                Ok(bus) => HyperdeShell::start(weak, bus).await,
                Err(error) => log::warn!("hyperde: the session bus: {error}"),
            }
        })
        .detach();
        Some(service)
    }

    /// The service serving on `bus` (tests: a private bus).
    #[cfg(test)]
    pub(crate) fn serve_on(
        bus: Bus,
        links: ShieldLinks,
        end_session: Rc<EndSession>,
    ) -> Rc<HyperdeShell> {
        let service = HyperdeShell::headless(links, end_session);
        let weak = Rc::downgrade(&service);
        hypertk::core::spawn_local(async move { HyperdeShell::start(weak, bus).await }).detach();
        service
    }

    /// The state without a bus; [`HyperdeShell::start`] serves it.
    fn headless(links: ShieldLinks, end_session: Rc<EndSession>) -> Rc<HyperdeShell> {
        let service = Rc::new_cyclic(|this| HyperdeShell {
            this: this.clone(),
            links,
            end_session,
            shared: Arc::new(Shared::default()),
            open_generation: Cell::new(0),
            open_pending: Cell::new(false),
            serving: Prop::new(false),
            link: RefCell::new(None),
            pending: RefCell::new(VecDeque::new()),
            draining: Cell::new(false),
            active: RefCell::new(None),
            subscriptions: RefCell::new(Vec::new()),
        });
        service.follow();
        service
    }

    /// The lock and screensaver state, the idle time, and the dialog's outcomes.
    fn follow(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        let weak = Rc::downgrade(self);
        // `GetActive`, `GetActiveTime` and `ActiveChanged`.
        let active = {
            let (locked, shown) = (
                self.links.locked.clone(),
                self.links.screensaver_shown.clone(),
            );
            Memo::new(move || locked.get() || shown.get())
        };
        self.set_active_snapshot(active.get_untracked());
        {
            let weak = weak.clone();
            subscriptions.push(active.on_change(move |&active| {
                if let Some(service) = weak.upgrade() {
                    service.set_active_snapshot(active);
                    service.emit_active_changed(active);
                }
            }));
        }
        // `SetActive`'s answer.
        {
            let shared = self.shared.clone();
            let available = self.links.screensaver_available.clone();
            shared
                .screensaver_available
                .store(available.get_untracked(), Ordering::SeqCst);
            subscriptions.push(available.on_change(move |&available| {
                shared
                    .screensaver_available
                    .store(available, Ordering::SeqCst);
            }));
        }
        // `GetSessionIdleTime`.
        {
            let shared = self.shared.clone();
            Shared::set_since(&shared.idle_since, self.links.idle_since.get_untracked());
            subscriptions.push(self.links.idle_since.on_change(move |&since| {
                Shared::set_since(&shared.idle_since, since);
            }));
        }
        (self.links.track_idle_time)();
        // The dialog's answers, as signals.
        {
            let weak = weak.clone();
            subscriptions.push(self.end_session.outcomes.connect(move |&outcome| {
                if let Some(service) = weak.upgrade() {
                    service.queue_outcome(outcome);
                }
            }));
        }
        *self.active.borrow_mut() = Some(active);
        *self.subscriptions.borrow_mut() = subscriptions;
    }

    fn set_active_snapshot(&self, active: bool) {
        let was = self.shared.active.swap(active, Ordering::SeqCst);
        if active && !was {
            Shared::set_since(&self.shared.active_since, Some(Instant::now()));
        } else if !active {
            Shared::set_since(&self.shared.active_since, None);
        }
    }

    /// Serves the interfaces and takes the name; `weak` is the service the handlers answer for.
    async fn start(weak: Weak<HyperdeShell>, bus: Bus) {
        let Some(event_loop) = hypertk::core::EventLoop::current() else {
            log::warn!("hyperde: org.hyperde.Shell needs an event loop");
            return;
        };
        let handler = weak.clone();
        let (forward, registration) = match forwarder(&event_loop, move |request: Request| {
            if let Some(service) = handler.upgrade() {
                service.handle(request);
            }
        }) {
            Ok(made) => made,
            Err(error) => {
                log::warn!("hyperde: {error}");
                return;
            }
        };
        let Some(shared) = weak.upgrade().map(|service| service.shared.clone()) else {
            return;
        };
        let shield = match Served::new(
            &bus,
            SCREEN_SHIELD_PATH,
            ScreenShieldServer::new(ShieldHandler {
                forward: forward.clone(),
                shared,
            }),
        )
        .await
        {
            Ok(served) => served,
            Err(error) => {
                log::warn!("hyperde: serving the screen shield: {error}");
                return;
            }
        };
        let dialog = match Served::new(
            &bus,
            END_SESSION_DIALOG_PATH,
            EndSessionDialogServer::new(DialogHandler {
                forward: forward.clone(),
            }),
        )
        .await
        {
            Ok(served) => served,
            Err(error) => {
                log::warn!("hyperde: serving the end-session dialog: {error}");
                return;
            }
        };
        // The name comes last, so that whoever sees it finds both objects.
        let flags = NameFlags {
            do_not_queue: true,
            ..NameFlags::default()
        };
        let name = match OwnedName::request(&bus, SHELL_BUS_NAME, flags).await {
            Ok(name) => name,
            Err(error) => {
                log::warn!("hyperde: requesting {SHELL_BUS_NAME}: {error}");
                return;
            }
        };
        if !name.is_owner() {
            log::info!(
                "hyperde: {SHELL_BUS_NAME} is owned by another shell; this one does not serve it"
            );
            return;
        }
        let Some(service) = weak.upgrade() else {
            return;
        };
        log::info!("hyperde: serving {SHELL_BUS_NAME}");
        *service.link.borrow_mut() = Some(Link {
            bus,
            shield,
            dialog,
            _name: name,
            _registration: registration,
        });
        service.serving.set(true);
    }

    fn handle(&self, request: Request) {
        match request {
            Request::Lock => {
                log::info!("hyperde: lock requested");
                (self.links.lock)();
            }
            Request::SetActive(active) => {
                (self.links.set_screensaver)(active);
            }
            Request::SimulateActivity => (self.links.simulate_activity)(),
            Request::Open {
                action,
                seconds,
                inhibitors,
            } => self.open_dialog(action, seconds, inhibitors),
            Request::Close => {
                self.open_generation.set(self.open_generation.get() + 1);
                // `Closed` follows an `Open` that was accepted, also one whose dialog is not up yet: it never shows.
                let closed = self.end_session.close();
                if self.open_pending.replace(false) && !closed {
                    self.queue_outcome(EndSessionOutcome::Closed);
                }
            }
        }
    }

    /// `Open`: the inhibitors' properties are read, then the dialog shows (or its content is replaced).
    fn open_dialog(&self, action: EndSessionAction, seconds: u32, paths: Vec<String>) {
        let generation = self.open_generation.get() + 1;
        self.open_generation.set(generation);
        self.open_pending.set(true);
        let bus = self.link.borrow().as_ref().map(|link| link.bus.clone());
        let weak = self.this.clone();
        hypertk::core::spawn_local(async move {
            let mut inhibitors = Vec::new();
            if let Some(bus) = &bus {
                for path in &paths {
                    if let Some(read) = read_inhibitor(bus, path).await {
                        inhibitors.push(EndSessionInhibitor {
                            app: read.app,
                            reason: read.reason,
                        });
                    }
                }
            }
            let Some(service) = weak.upgrade() else {
                return;
            };
            if service.open_generation.get() != generation {
                // A newer `Open` or a `Close` came while the properties were read.
                return;
            }
            service.open_pending.set(false);
            let request = EndSessionRequest {
                action,
                seconds,
                inhibitors,
            };
            if let Err(error) = service.end_session.open(request) {
                log::info!("hyperde: the end-session dialog does not open: {error}");
                // As a cancelled dialog, so that HyperDE does not wait.
                service.queue_outcome(EndSessionOutcome::Canceled);
                service.queue_outcome(EndSessionOutcome::Closed);
            }
        })
        .detach();
    }

    fn queue_outcome(&self, outcome: EndSessionOutcome) {
        self.pending.borrow_mut().push_back(outcome);
        if self.draining.replace(true) {
            return;
        }
        let weak = self.this.clone();
        hypertk::core::spawn_local(async move {
            loop {
                let Some(service) = weak.upgrade() else {
                    return;
                };
                let next = service.pending.borrow_mut().pop_front();
                let Some(outcome) = next else {
                    service.draining.set(false);
                    return;
                };
                let emitter = service
                    .link
                    .borrow()
                    .as_ref()
                    .map(|link| link.dialog.emitter().clone());
                drop(service);
                let Some(emitter) = emitter else {
                    continue;
                };
                let sent = match outcome {
                    EndSessionOutcome::Confirmed(EndSessionAction::Logout) => {
                        EndSessionDialogServer::confirmed_logout(&emitter).await
                    }
                    EndSessionOutcome::Confirmed(EndSessionAction::Shutdown) => {
                        EndSessionDialogServer::confirmed_shutdown(&emitter).await
                    }
                    EndSessionOutcome::Confirmed(EndSessionAction::Reboot) => {
                        EndSessionDialogServer::confirmed_reboot(&emitter).await
                    }
                    EndSessionOutcome::Confirmed(EndSessionAction::Suspend) => {
                        EndSessionDialogServer::confirmed_suspend(&emitter).await
                    }
                    EndSessionOutcome::Canceled => EndSessionDialogServer::canceled(&emitter).await,
                    EndSessionOutcome::Closed => EndSessionDialogServer::closed(&emitter).await,
                };
                if let Err(error) = sent {
                    log::debug!("hyperde: a dialog signal: {error}");
                }
            }
        })
        .detach();
    }

    fn emit_active_changed(&self, active: bool) {
        let emitter = self
            .link
            .borrow()
            .as_ref()
            .map(|link| link.shield.emitter().clone());
        let Some(emitter) = emitter else {
            return;
        };
        hypertk::core::spawn_local(async move {
            if let Err(error) = ScreenShieldServer::active_changed(&emitter, active).await {
                log::debug!("hyperde: ActiveChanged: {error}");
            }
        })
        .detach();
    }
}

// ---------------------------------------------------------------------------
// HyperDE's inhibitors

/// An inhibitor object as HyperDE serves it.
struct InhibitorRead {
    app: String,
    reason: String,
    flags: InhibitFlags,
}

/// The properties of the inhibitor object at `path` (`None`: it is gone or unreadable).
async fn read_inhibitor(bus: &Bus, path: &str) -> Option<InhibitorRead> {
    let reply = bus
        .call(
            SESSION_MANAGER_BUS_NAME,
            path,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            &(INHIBITOR_INTERFACE,),
        )
        .await
        .map_err(|error| log::debug!("hyperde: reading {path}: {error}"))
        .ok()?;
    let properties: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
    let text = |name: &str| {
        properties
            .get(name)
            .and_then(|value| String::try_from(value.clone()).ok())
            .unwrap_or_default()
    };
    let flags = properties
        .get("Flags")
        .and_then(|value| u32::try_from(value.clone()).ok())
        .unwrap_or_default();
    Some(InhibitorRead {
        app: text("AppId"),
        reason: text("Reason"),
        flags: InhibitFlags(flags),
    })
}

/// The inhibitor as the idle policy lists it: its cookie from the object's path, the path as its `peer`.
fn inhibitor_of(path: &str, read: InhibitorRead) -> Inhibitor {
    Inhibitor {
        cookie: path
            .strip_prefix(INHIBITOR_PATH_PREFIX)
            .and_then(|cookie| cookie.parse().ok())
            .unwrap_or(0),
        app: read.app,
        reason: read.reason,
        peer: path.to_owned(),
    }
}

/// Follows HyperDE's inhibitors that hold idle back into `target`, while `org.hyperde.SessionManager` is on the bus
/// (docs/SHELL-P7.md section 8.3). Dropping it stops following; the list is left as it was.
pub struct InhibitorFollower {
    inner: Rc<FollowInner>,
}

struct FollowInner {
    bus: Bus,
    target: Prop<Vec<Inhibitor>>,
    /// Bumped by every read of the whole list: older answers are dropped.
    generation: Cell<u64>,
    /// Counts the removals, to tell which came while an object was being read.
    tick: Cell<u64>,
    /// Reads of inhibitor objects in flight.
    reads: Cell<usize>,
    /// The tick of the last removal of each path, kept while a read is in flight.
    removals: RefCell<HashMap<String, u64>>,
    name: RefCell<Option<NameWatch>>,
    held: RefCell<Vec<Box<dyn Any>>>,
}

/// A read of inhibitor objects in flight: tells of the removals that came since it began, so that an object the
/// session manager removed meanwhile is not listed again when its properties arrive.
struct ReadGuard {
    inner: Weak<FollowInner>,
    began: u64,
}

impl ReadGuard {
    /// Whether `path` was removed since the read began.
    fn removed(&self, path: &str) -> bool {
        self.inner.upgrade().is_some_and(|inner| {
            inner
                .removals
                .borrow()
                .get(path)
                .is_some_and(|tick| *tick > self.began)
        })
    }
}

impl Drop for ReadGuard {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            let reads = inner.reads.get().saturating_sub(1);
            inner.reads.set(reads);
            if reads == 0 {
                inner.removals.borrow_mut().clear();
            }
        }
    }
}

impl InhibitorFollower {
    /// Follows on `bus`; `target` is `ScreenSaverService::hyperde_inhibitors`.
    pub fn start(bus: &Bus, target: Prop<Vec<Inhibitor>>) -> InhibitorFollower {
        let inner = Rc::new(FollowInner {
            bus: bus.clone(),
            target,
            generation: Cell::new(0),
            tick: Cell::new(0),
            reads: Cell::new(0),
            removals: RefCell::new(HashMap::new()),
            name: RefCell::new(None),
            held: RefCell::new(Vec::new()),
        });
        match NameWatch::new(bus, SESSION_MANAGER_BUS_NAME) {
            Ok(watch) => {
                let weak = Rc::downgrade(&inner);
                let subscription = watch.subscribe(move |_| {
                    if let Some(inner) = weak.upgrade() {
                        inner.resync();
                    }
                });
                *inner.name.borrow_mut() = Some(watch);
                inner.held.borrow_mut().push(Box::new(subscription));
            }
            Err(error) => log::warn!("hyperde: watching {SESSION_MANAGER_BUS_NAME}: {error}"),
        }
        // The rules come before the first read of the list, so that no change falls between.
        let weak = Rc::downgrade(&inner);
        let bus = bus.clone();
        hypertk::core::spawn_local(async move {
            for member in ["InhibitorAdded", "InhibitorRemoved"] {
                let added = member == "InhibitorAdded";
                let rule = match signal_rule(
                    Some(SESSION_MANAGER_BUS_NAME),
                    Some(SESSION_MANAGER_PATH),
                    SESSION_MANAGER_INTERFACE,
                    Some(member),
                ) {
                    Ok(rule) => rule,
                    Err(error) => {
                        log::warn!("hyperde: {member}: {error}");
                        continue;
                    }
                };
                let handler = weak.clone();
                let watch = SignalWatch::new(&bus, rule, move |message| {
                    let Ok(path) = message.body().deserialize::<OwnedObjectPath>() else {
                        return;
                    };
                    if let Some(inner) = handler.upgrade() {
                        if added {
                            inner.added(path.as_str().to_owned());
                        } else {
                            inner.removed(path.as_str());
                        }
                    }
                })
                .await;
                match (weak.upgrade(), watch) {
                    (Some(inner), Ok(watch)) => inner.held.borrow_mut().push(Box::new(watch)),
                    (_, Err(error)) => log::warn!("hyperde: watching {member}: {error}"),
                    (None, _) => return,
                }
            }
            if let Some(inner) = weak.upgrade() {
                inner.resync();
            }
        })
        .detach();
        InhibitorFollower { inner }
    }

    /// Whether `org.hyperde.SessionManager` is on the bus.
    #[allow(dead_code, reason = "read by the tests")]
    pub fn present(&self) -> bool {
        self.inner
            .name
            .borrow()
            .as_ref()
            .is_some_and(NameWatch::has_owner)
    }
}

impl FollowInner {
    /// Begins a read: removals from now on are noted until it ends.
    fn begin_read(self: &Rc<Self>) -> ReadGuard {
        self.reads.set(self.reads.get() + 1);
        ReadGuard {
            inner: Rc::downgrade(self),
            began: self.tick.get(),
        }
    }

    /// The whole list again: emptied without the session manager, else read from `GetInhibitors`.
    fn resync(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let present = self
            .name
            .borrow()
            .as_ref()
            .is_some_and(NameWatch::has_owner);
        if !present {
            if self.target.with(|list| !list.is_empty()) {
                self.target.set(Vec::new());
            }
            return;
        }
        let (weak, bus) = (Rc::downgrade(self), self.bus.clone());
        let guard = self.begin_read();
        hypertk::core::spawn_local(async move {
            let paths: Vec<OwnedObjectPath> = match bus
                .call(
                    SESSION_MANAGER_BUS_NAME,
                    SESSION_MANAGER_PATH,
                    SESSION_MANAGER_INTERFACE,
                    "GetInhibitors",
                    &(),
                )
                .await
            {
                Ok(reply) => reply.body().deserialize().unwrap_or_default(),
                Err(error) => {
                    log::debug!("hyperde: GetInhibitors: {error}");
                    return;
                }
            };
            let mut list = Vec::new();
            for path in &paths {
                if let Some(read) = read_inhibitor(&bus, path.as_str()).await
                    && read.flags.intersects(InhibitFlags::IDLE)
                {
                    list.push(inhibitor_of(path.as_str(), read));
                }
            }
            // An object removed while the others were read is not listed.
            list.retain(|inhibitor| !guard.removed(&inhibitor.peer));
            if let Some(inner) = weak.upgrade()
                && inner.generation.get() == generation
            {
                inner.target.set(list);
            }
        })
        .detach();
    }

    /// `InhibitorAdded`: the object is read, and listed when it holds idle back.
    fn added(self: &Rc<Self>, path: String) {
        let (weak, bus) = (Rc::downgrade(self), self.bus.clone());
        let guard = self.begin_read();
        hypertk::core::spawn_local(async move {
            let Some(read) = read_inhibitor(&bus, &path).await else {
                return;
            };
            // Removed while its properties were read: the removal stands.
            if !read.flags.intersects(InhibitFlags::IDLE) || guard.removed(&path) {
                return;
            }
            if let Some(inner) = weak.upgrade() {
                let inhibitor = inhibitor_of(&path, read);
                inner.target.update(|list| {
                    if !list.iter().any(|other| other.peer == path) {
                        list.push(inhibitor);
                    }
                });
            }
        })
        .detach();
    }

    /// `InhibitorRemoved`.
    fn removed(&self, path: &str) {
        self.tick.set(self.tick.get() + 1);
        if self.reads.get() > 0 {
            self.removals
                .borrow_mut()
                .insert(path.to_owned(), self.tick.get());
        }
        if self
            .target
            .with(|list| list.iter().any(|inhibitor| inhibitor.peer == path))
        {
            self.target
                .update(|list| list.retain(|inhibitor| inhibitor.peer != path));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use hyperde_dbus::end_session_dialog::EndSessionDialogProxyBlocking;
    use hyperde_dbus::inhibitor::InhibitorObject;
    use hyperde_dbus::screen_shield::ScreenShieldProxyBlocking;
    use hyperde_dbus::session_manager::{emit_inhibitor_added, emit_inhibitor_removed};
    use hyperde_dbus::{END_SESSION_DIALOG_INTERFACE, InhibitorSource, inhibitor_path};
    use hypertk::core::EventLoop;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
    use crate::dialogs::dialog_window::DialogWindow;
    use crate::dialogs::dialogs::test_support::host;
    use crate::dialogs::end_session::WindowFactory;
    use crate::services::fakes::{private_bus, run, until};

    /// Runs `f` on a thread (a zbus blocking client must not block the loop's thread) and waits on the loop for it.
    async fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let handle = std::thread::spawn(f);
        while !handle.is_finished() {
            hypertk::core::sleep(Duration::from_millis(5)).await;
        }
        handle.join().unwrap()
    }

    /// What the shell side of a screen shield test counts.
    #[derive(Default)]
    struct Counts {
        locks: Cell<u32>,
        activity: Cell<u32>,
        tracked: Cell<u32>,
        screensaver: RefCell<Vec<bool>>,
    }

    struct Shield {
        locked: Prop<bool>,
        shown: Prop<bool>,
        idle_since: Prop<Option<Instant>>,
        available: Prop<bool>,
        counts: Rc<Counts>,
    }

    fn shield_links() -> (ShieldLinks, Shield) {
        let shield = Shield {
            locked: Prop::new(false),
            shown: Prop::new(false),
            idle_since: Prop::new(None),
            available: Prop::new(true),
            counts: Rc::default(),
        };
        let (lock_counts, activity_counts, track_counts, saver_counts) = (
            shield.counts.clone(),
            shield.counts.clone(),
            shield.counts.clone(),
            shield.counts.clone(),
        );
        let links = ShieldLinks {
            locked: shield.locked.read_only(),
            screensaver_shown: shield.shown.read_only(),
            lock: Box::new(move || lock_counts.locks.set(lock_counts.locks.get() + 1)),
            set_screensaver: Box::new(move |active| {
                saver_counts.screensaver.borrow_mut().push(active);
                true
            }),
            screensaver_available: shield.available.clone(),
            idle_since: shield.idle_since.clone(),
            track_idle_time: Box::new(move || {
                track_counts.tracked.set(track_counts.tracked.get() + 1)
            }),
            simulate_activity: Box::new(move || {
                activity_counts
                    .activity
                    .set(activity_counts.activity.get() + 1)
            }),
        };
        (links, shield)
    }

    /// The coordinator drawing into a headless window.
    fn end_session(shell: &Shell, window: &HeadlessWindow) -> Rc<EndSession> {
        let (factory_shell, parent) = (shell.clone(), window.content_item());
        let factory: WindowFactory = Box::new(move |screen| {
            let profile = ScreenProfile::new(
                &factory_shell,
                ScreenInfo::fixed(screen, 1280.0, 720.0, 1.0),
            );
            Ok(DialogWindow::headless(&factory_shell, profile, &parent))
        });
        EndSession::with_factory(shell, Some(factory))
    }

    #[test]
    fn the_screen_shield_locks_reports_and_follows_the_idle_policy() {
        let Some(bus) = private_bus("hdshield") else {
            println!("skipped: dbus-daemon not found");
            return;
        };
        let event_loop = EventLoop::new().unwrap();
        let host = host();
        let (links, shield) = shield_links();
        let client = bus.blocking_connection().unwrap();
        run(&event_loop, async {
            let session = bus.connect().await.unwrap();
            let service =
                HyperdeShell::serve_on(session, links, end_session(&host.shell, &host.window));
            until(|| service.serving.get()).await;
            // The idle time is asked for at once.
            assert_eq!(shield.counts.tracked.get(), 1);

            // The signal: a thread listens, the lock screen comes up meanwhile.
            let (ready_tx, ready_rx) = mpsc::channel();
            let (signal_tx, signal_rx) = mpsc::channel();
            let listener = client.clone();
            let thread = std::thread::spawn(move || {
                let proxy = ScreenShieldProxyBlocking::new(&listener).unwrap();
                let mut changes = proxy.receive_active_changed().unwrap();
                ready_tx.send(()).unwrap();
                for _ in 0..2 {
                    let signal = changes.next().unwrap();
                    let active: bool = signal.args().unwrap().active;
                    signal_tx.send(active).unwrap();
                }
            });
            on_thread(move || ready_rx.recv().unwrap()).await;

            let caller = client.clone();
            let (active, active_time, idle_time) = on_thread(move || {
                let proxy = ScreenShieldProxyBlocking::new(&caller).unwrap();
                (
                    proxy.get_active().unwrap(),
                    proxy.get_active_time().unwrap(),
                    proxy.get_session_idle_time().unwrap(),
                )
            })
            .await;
            assert_eq!((active, active_time, idle_time), (false, 0, 0));

            // Lock, SimulateUserActivity and SetActive reach the shell's modules on the main thread.
            let caller = client.clone();
            on_thread(move || {
                let proxy = ScreenShieldProxyBlocking::new(&caller).unwrap();
                proxy.lock().unwrap();
                proxy.simulate_user_activity().unwrap();
                assert!(proxy.set_active(true).unwrap());
            })
            .await;
            until(|| shield.counts.locks.get() == 1 && shield.counts.activity.get() == 1).await;
            until(|| *shield.counts.screensaver.borrow() == [true]).await;

            // The lock screen comes up, then goes: `ActiveChanged` both ways, and `GetActive` follows.
            shield.locked.set(true);
            let (first, signal_rx) = on_thread(move || {
                let first = signal_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                (first, signal_rx)
            })
            .await;
            assert!(first);
            let caller = client.clone();
            assert!(
                on_thread(move || ScreenShieldProxyBlocking::new(&caller)
                    .unwrap()
                    .get_active()
                    .unwrap())
                .await
            );
            shield
                .idle_since
                .set(Instant::now().checked_sub(Duration::from_secs(7)));
            let caller = client.clone();
            let idle = on_thread(move || {
                ScreenShieldProxyBlocking::new(&caller)
                    .unwrap()
                    .get_session_idle_time()
                    .unwrap()
            })
            .await;
            assert!((7..=9).contains(&idle), "the idle time is {idle}");
            // With the idle policy stopped there is no screensaver: `SetActive` answers false and asks nothing.
            shield.available.set(false);
            let caller = client.clone();
            let honoured = on_thread(move || {
                ScreenShieldProxyBlocking::new(&caller)
                    .unwrap()
                    .set_active(true)
                    .unwrap()
            })
            .await;
            assert!(!honoured);
            assert_eq!(*shield.counts.screensaver.borrow(), [true]);
            shield.locked.set(false);
            let second =
                on_thread(move || signal_rx.recv_timeout(Duration::from_secs(10)).unwrap()).await;
            assert!(!second);
            on_thread(move || thread.join().unwrap()).await;
        });
    }

    /// A fake of HyperDE's session manager: the object that lists the inhibitors.
    struct FakeManager {
        paths: Arc<Mutex<Vec<String>>>,
    }

    #[zbus::interface(name = "org.hyperde.SessionManager")]
    impl FakeManager {
        #[zbus(name = "GetInhibitors")]
        fn get_inhibitors(&self) -> Vec<OwnedObjectPath> {
            self.paths
                .lock()
                .unwrap()
                .iter()
                .map(|path| OwnedObjectPath::try_from(path.as_str()).unwrap())
                .collect()
        }
    }

    fn inhibitor_object(app: &str, reason: &str, flags: InhibitFlags) -> InhibitorObject {
        InhibitorObject {
            app_id: app.to_owned(),
            reason: reason.to_owned(),
            flags,
            source: InhibitorSource::SessionManager,
            pid: 0,
        }
    }

    #[test]
    fn the_end_session_dialog_opens_lists_the_inhibitors_and_answers_by_signal() {
        let Some(bus) = private_bus("hddialog") else {
            println!("skipped: dbus-daemon not found");
            return;
        };
        let event_loop = EventLoop::new().unwrap();
        let host = host();
        let (links, _shield) = shield_links();
        let end = end_session(&host.shell, &host.window);
        let manager = bus.blocking_connection().unwrap();
        let paths = Arc::new(Mutex::new(Vec::new()));
        manager
            .object_server()
            .at(
                SESSION_MANAGER_PATH,
                FakeManager {
                    paths: paths.clone(),
                },
            )
            .unwrap();
        let busy = inhibitor_path(7);
        manager
            .object_server()
            .at(
                busy.as_str(),
                inhibitor_object("firefox", "Downloading a file", InhibitFlags::LOGOUT),
            )
            .unwrap();
        paths.lock().unwrap().push(busy.clone());
        manager.request_name(SESSION_MANAGER_BUS_NAME).unwrap();
        let client = bus.blocking_connection().unwrap();
        run(&event_loop, async {
            let session = bus.connect().await.unwrap();
            let service = HyperdeShell::serve_on(session, links, end.clone());
            until(|| service.serving.get()).await;

            // The client listens to every signal of the dialog.
            let (ready_tx, ready_rx) = mpsc::channel();
            let (signal_tx, signal_rx) = mpsc::channel::<String>();
            let listener = client.clone();
            std::thread::spawn(move || {
                let rule = hyperde_dbus::zbus::MatchRule::builder()
                    .msg_type(hyperde_dbus::zbus::message::Type::Signal)
                    .interface(END_SESSION_DIALOG_INTERFACE)
                    .unwrap()
                    .build();
                let signals = hyperde_dbus::zbus::blocking::MessageIterator::for_match_rule(
                    rule, &listener, None,
                )
                .unwrap();
                ready_tx.send(()).unwrap();
                for message in signals {
                    let message = message.unwrap();
                    let header = message.header();
                    let member = header.member().map(|member| member.to_string());
                    if signal_tx.send(member.unwrap_or_default()).is_err() {
                        break;
                    }
                }
            });
            on_thread(move || ready_rx.recv().unwrap()).await;
            let signal_rx = Rc::new(RefCell::new(Some(signal_rx)));
            async fn signals(
                rx: &Rc<RefCell<Option<mpsc::Receiver<String>>>>,
                count: usize,
            ) -> Vec<String> {
                let receiver = rx.borrow_mut().take().unwrap();
                let (got, receiver) = on_thread(move || {
                    let got: Vec<String> = (0..count)
                        .map(|_| receiver.recv_timeout(Duration::from_secs(10)).unwrap())
                        .collect();
                    (got, receiver)
                })
                .await;
                *rx.borrow_mut() = Some(receiver);
                got
            }

            // Open: the dialog shows with the inhibitor's application and reason; the user confirms.
            let caller = client.clone();
            let path = busy.clone();
            on_thread(move || {
                let proxy = EndSessionDialogProxyBlocking::new(&caller).unwrap();
                proxy
                    .open(1, 0, &[OwnedObjectPath::try_from(path.as_str()).unwrap()])
                    .unwrap();
            })
            .await;
            until(|| end.is_open()).await;
            let dialog = end.dialog().unwrap();
            assert_eq!(dialog.card.title.get_untracked(), "Power off?");
            assert_eq!(dialog.list_shown(), "firefox: Downloading a file");
            dialog.card.button_clicked.emit(1);
            assert_eq!(
                signals(&signal_rx, 2).await,
                ["ConfirmedShutdown", "Closed"]
            );

            // Open again and cancel.
            let caller = client.clone();
            on_thread(move || {
                EndSessionDialogProxyBlocking::new(&caller)
                    .unwrap()
                    .open(0, 0, &[])
                    .unwrap();
            })
            .await;
            until(|| end.is_open()).await;
            end.dialog().unwrap().card.button_clicked.emit(0);
            assert_eq!(signals(&signal_rx, 2).await, ["Canceled", "Closed"]);

            // Close says `Closed` and nothing else.
            let caller = client.clone();
            on_thread(move || {
                let proxy = EndSessionDialogProxyBlocking::new(&caller).unwrap();
                proxy.open(2, 30, &[]).unwrap();
            })
            .await;
            until(|| end.is_open()).await;
            let caller = client.clone();
            on_thread(move || {
                EndSessionDialogProxyBlocking::new(&caller)
                    .unwrap()
                    .close()
                    .unwrap();
            })
            .await;
            assert_eq!(signals(&signal_rx, 1).await, ["Closed"]);
            assert!(!end.is_open());

            // A `Close` straight after an `Open`, while the inhibitors are still being read, also says `Closed`, once;
            // the dialog never shows.
            let caller = client.clone();
            let path = busy.clone();
            on_thread(move || {
                let proxy = EndSessionDialogProxyBlocking::new(&caller).unwrap();
                proxy
                    .open(1, 0, &[OwnedObjectPath::try_from(path.as_str()).unwrap()])
                    .unwrap();
                proxy.close().unwrap();
            })
            .await;
            assert_eq!(signals(&signal_rx, 1).await, ["Closed"]);
            assert!(!end.is_open());

            // While the session is locked no dialog opens: it counts as cancelled, so that HyperDE does not wait.
            host.shell.shell_state.locked.set(true);
            let caller = client.clone();
            on_thread(move || {
                EndSessionDialogProxyBlocking::new(&caller)
                    .unwrap()
                    .open(3, 0, &[])
                    .unwrap();
            })
            .await;
            assert_eq!(signals(&signal_rx, 2).await, ["Canceled", "Closed"]);
            assert!(!end.is_open());
        });
        drop(manager);
    }

    #[test]
    fn a_removal_during_a_read_stands_when_the_properties_arrive() {
        let Some(bus) = private_bus("hdgone") else {
            println!("skipped: dbus-daemon not found");
            return;
        };
        let event_loop = EventLoop::new().unwrap();
        run(&event_loop, async {
            let session = bus.connect().await.unwrap();
            let follower = InhibitorFollower::start(&session, Prop::new(Vec::new()));
            let inner = follower.inner.clone();
            // An object removed after a read began is reported removed to that read, and to no later one.
            let reading = inner.begin_read();
            inner.removed("/org/hyperde/Inhibitor/1");
            assert!(reading.removed("/org/hyperde/Inhibitor/1"));
            assert!(!reading.removed("/org/hyperde/Inhibitor/2"));
            let later = inner.begin_read();
            assert!(!later.removed("/org/hyperde/Inhibitor/1"));
            // The notes are let go of when the last read ends; with none in flight nothing is noted.
            drop(reading);
            drop(later);
            assert!(inner.removals.borrow().is_empty());
            inner.removed("/org/hyperde/Inhibitor/3");
            assert!(inner.removals.borrow().is_empty());
            assert_eq!(inner.reads.get(), 0);
        });
    }

    #[test]
    fn hyperdes_idle_inhibitors_are_followed_while_its_session_manager_is_on_the_bus() {
        let Some(bus) = private_bus("hdinhib") else {
            println!("skipped: dbus-daemon not found");
            return;
        };
        let event_loop = EventLoop::new().unwrap();
        let manager = bus.blocking_connection().unwrap();
        let paths = Arc::new(Mutex::new(Vec::new()));
        manager
            .object_server()
            .at(
                SESSION_MANAGER_PATH,
                FakeManager {
                    paths: paths.clone(),
                },
            )
            .unwrap();
        // One inhibitor exists before the shell looks: it holds idle back.
        let first = inhibitor_path(3);
        manager
            .object_server()
            .at(
                first.as_str(),
                inhibitor_object("mpv", "Playing a video", InhibitFlags::IDLE),
            )
            .unwrap();
        paths.lock().unwrap().push(first.clone());
        let target: Prop<Vec<Inhibitor>> = Prop::new(Vec::new());
        run(&event_loop, async {
            let session = bus.connect().await.unwrap();
            // Without the session manager on the bus nothing is listed.
            let follower = InhibitorFollower::start(&session, target.clone());
            hypertk::core::sleep(Duration::from_millis(100)).await;
            assert!(target.get().is_empty());
            assert!(!follower.present());

            // It comes: the existing idle inhibitor is read, with its cookie, application and reason.
            manager.request_name(SESSION_MANAGER_BUS_NAME).unwrap();
            until(|| target.with(|list| list.len()) == 1).await;
            let listed = target.get();
            assert_eq!(listed[0].cookie, 3);
            assert_eq!(listed[0].app, "mpv");
            assert_eq!(listed[0].reason, "Playing a video");
            assert!(follower.present());

            // Added: one that holds idle back is listed, one that does not is not.
            let (added, other) = (inhibitor_path(4), inhibitor_path(5));
            let connection = manager.clone();
            let (added_path, other_path) = (added.clone(), other.clone());
            let paths = paths.clone();
            on_thread(move || {
                connection
                    .object_server()
                    .at(
                        added_path.as_str(),
                        inhibitor_object(
                            "firefox",
                            "A call",
                            InhibitFlags::IDLE.union(InhibitFlags::SUSPEND),
                        ),
                    )
                    .unwrap();
                connection
                    .object_server()
                    .at(
                        other_path.as_str(),
                        inhibitor_object("editor", "Unsaved work", InhibitFlags::LOGOUT),
                    )
                    .unwrap();
                paths
                    .lock()
                    .unwrap()
                    .extend([added_path.clone(), other_path.clone()]);
                for path in [&added_path, &other_path] {
                    emit_inhibitor_added(
                        &connection,
                        &hyperde_dbus::zbus::zvariant::ObjectPath::try_from(path.as_str()).unwrap(),
                    )
                    .unwrap();
                }
            })
            .await;
            until(|| target.with(|list| list.len()) == 2).await;
            hypertk::core::sleep(Duration::from_millis(100)).await;
            assert_eq!(
                target
                    .get()
                    .iter()
                    .map(|inhibitor| inhibitor.app.as_str())
                    .collect::<Vec<_>>(),
                ["mpv", "firefox"]
            );

            // Removed.
            let connection = manager.clone();
            let gone = first.clone();
            on_thread(move || {
                emit_inhibitor_removed(
                    &connection,
                    &hyperde_dbus::zbus::zvariant::ObjectPath::try_from(gone.as_str()).unwrap(),
                )
                .unwrap();
            })
            .await;
            until(|| target.with(|list| list.len()) == 1).await;
            assert_eq!(target.get()[0].app, "firefox");

            // The session manager leaves the bus: nothing is held any more.
            manager.release_name(SESSION_MANAGER_BUS_NAME).unwrap();
            until(|| target.with(|list| list.is_empty())).await;
            assert!(!follower.present());
        });
    }
}
