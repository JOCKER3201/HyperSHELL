// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/server/freedesktop/screensaver.go (the org.freedesktop.ScreenSaver and org.gnome.ScreenSaver
//   listener: Inhibit, UnInhibit, GetActive, SetActive, Lock, ActiveChanged, peers that leave the bus)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: served with hypertk-dbus on the session bus, on hypertk-core's local executor, instead of godbus; GetActive is
// the screensaver shown, SetActive and Lock are requests the idle policy forwards (DMS's handlers do the same through
// its IdleService); the inhibitors are a prop the policy's gate reads.
//
// Owner: idle-policy.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hypertk::{Memo, Prop, Signal, Subscription};
use hypertk_dbus::{
    Bus, Forwarder, NameFlags, OwnedName, Reply, Served, SignalWatch, forwarder, signal_rule,
};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;

/// The freedesktop name, interface and paths.
pub const FREEDESKTOP_NAME: &str = "org.freedesktop.ScreenSaver";
pub const FREEDESKTOP_PATHS: [&str; 2] = ["/ScreenSaver", "/org/freedesktop/ScreenSaver"];
/// GNOME's name, interface and path.
pub const GNOME_NAME: &str = "org.gnome.ScreenSaver";
pub const GNOME_PATH: &str = "/org/gnome/ScreenSaver";

/// An application's inhibitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inhibitor {
    pub cookie: u32,
    /// The application's name as [`app_name`] shortens it.
    pub app: String,
    pub reason: String,
    /// The caller's unique bus name; its inhibitors go when it leaves the bus.
    pub peer: String,
}

/// What a caller asked of the screensaver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenSaverRequest {
    /// `SetActive(b)`.
    SetActive(bool),
    /// `Lock()`.
    Lock,
}

/// The listener. Names are requested with "do not queue": a name another program owns (an idle daemon) stays its, and
/// the shell does not serve it (logged at info, as DMS does).
pub struct ScreenSaverService {
    /// The inhibitors, oldest first.
    pub inhibitors: Prop<Vec<Inhibitor>>,
    /// The inhibitors of HyperDE's session manager that hold idle back (docs/SHELL-P7.md section 8.3), followed while
    /// the names are claimed and `org.hyperde.SessionManager` is on the bus; the `peer` is empty.
    pub hyperde_inhibitors: Prop<Vec<Inhibitor>>,
    /// What `GetActive` answers (the screensaver shown); a change emits `ActiveChanged`.
    pub active: Prop<bool>,
    /// `SetActive` and `Lock` calls.
    pub requests: Signal<ScreenSaverRequest>,
    /// Which names the shell serves now.
    pub claimed: Prop<Vec<String>>,
    /// The last cookie given (cookies count from 1).
    cookie: Cell<u32>,
    /// What the interfaces' `GetActive` reads on zbus's threads.
    active_snapshot: Arc<AtomicBool>,
    link: RefCell<Option<Link>>,
    subscriptions: RefCell<Vec<Subscription>>,
    /// Where the names are claimed at [`ScreenSaverService::claim`] (the policy's start) and given back at
    /// [`ScreenSaverService::release`] (its stop); `None`: served at once ([`ScreenSaverService::serve`]) or never.
    deferred: Option<Deferred>,
    /// Bumped by `release`: a claim still under way then gives its names back.
    epoch: Cell<u64>,
    /// A claim is under way.
    claiming: Cell<bool>,
}

/// The bus a deferred service claims its names on.
enum Deferred {
    /// `Bus::session()`.
    Session,
    /// A bus at hand (tests: a private daemon).
    #[cfg(test)]
    Bus(Bus),
}

/// The bus and what is served on it.
struct Link {
    #[allow(
        dead_code,
        reason = "keeps the connection alive while it serves; the tests read it"
    )]
    bus: Bus,
    freedesktop: Vec<Served<FreedesktopScreenSaver>>,
    gnome: Vec<Served<GnomeScreenSaver>>,
    _names: Vec<OwnedName>,
    _peers: Option<SignalWatch>,
    /// HyperDE's inhibitors, followed while its session manager is on the bus (docs/SHELL-P7.md section 8.3).
    _hyperde: crate::services::hyperde::InhibitorFollower,
    _registration: hypertk::core::Registration,
}

/// What the interfaces forward to the main thread.
enum Request {
    Inhibit {
        app: String,
        reason: String,
        peer: String,
        reply: Reply<u32>,
    },
    UnInhibit(u32),
    SetActive(bool),
    Lock,
}

/// Both interfaces have the same methods and signal under their own names (DMS's `screensaverIntrospectIface`).
macro_rules! screensaver_interface {
    ($type:ident, $name:literal) => {
        struct $type {
            forward: Forwarder<Request>,
            active: Arc<AtomicBool>,
        }

        #[zbus::interface(name = $name)]
        impl $type {
            async fn inhibit(
                &self,
                application_name: String,
                reason_for_inhibit: String,
                #[zbus(header)] header: Header<'_>,
            ) -> zbus::fdo::Result<u32> {
                let peer = header
                    .sender()
                    .map(|name| name.to_string())
                    .unwrap_or_default();
                drop(header);
                inhibit(&self.forward, application_name, reason_for_inhibit, peer).await
            }

            #[zbus(name = "UnInhibit")]
            fn un_inhibit(&self, cookie: u32) {
                let _ = self.forward.send(Request::UnInhibit(cookie));
            }

            fn get_active(&self) -> bool {
                self.active.load(Ordering::SeqCst)
            }

            fn set_active(&self, active: bool) {
                let _ = self.forward.send(Request::SetActive(active));
            }

            fn lock(&self) {
                let _ = self.forward.send(Request::Lock);
            }

            #[zbus(signal)]
            async fn active_changed(
                emitter: &SignalEmitter<'_>,
                new_value: bool,
            ) -> zbus::Result<()>;
        }
    };
}

screensaver_interface!(FreedesktopScreenSaver, "org.freedesktop.ScreenSaver");
screensaver_interface!(GnomeScreenSaver, "org.gnome.ScreenSaver");

/// DMS's `Inhibit`: the arguments are required; an audio-only reason gets cookie 0 and no inhibitor.
async fn inhibit(
    forward: &Forwarder<Request>,
    app: String,
    reason: String,
    peer: String,
) -> zbus::fdo::Result<u32> {
    use zbus::fdo::Error;
    if app.is_empty() {
        return Err(Error::InvalidArgs("application name required".to_owned()));
    }
    if reason.is_empty() {
        return Err(Error::InvalidArgs("reason required".to_owned()));
    }
    if audio_only(&reason) {
        log::debug!("idle: ignoring an audio-only inhibitor of {app}: {reason}");
        return Ok(0);
    }
    forward
        .call(|reply| Request::Inhibit {
            app,
            reason,
            peer,
            reply,
        })
        .await
        .map_err(|canceled| Error::Failed(canceled.to_string()))
}

impl ScreenSaverService {
    /// Serves both names on `session` (the session bus, or a test's private bus).
    #[allow(
        dead_code,
        reason = "the contract's constructor on a bus at hand; the shell reaches the session bus asynchronously \
                  (`serve_session_on_claim`), the tests call this"
    )]
    pub fn serve(session: Bus) -> Rc<ScreenSaverService> {
        let service = ScreenSaverService::headless();
        service.follow_active();
        let weak = Rc::downgrade(&service);
        hypertk::core::spawn_local(async move {
            ScreenSaverService::start(weak, session, None).await;
        })
        .detach();
        service
    }

    /// The policy's D-Bus backend: the names are claimed on `Bus::session()` only while the policy runs (its `start`
    /// calls [`ScreenSaverService::claim`], its `stop` [`ScreenSaverService::release`]), so that a shell without the
    /// `Idle` module neither answers `Inhibit` for a policy that is not there nor keeps the names from an idle daemon.
    pub(crate) fn serve_session_on_claim() -> Rc<ScreenSaverService> {
        let service = ScreenSaverService::with_deferred(Some(Deferred::Session));
        service.follow_active();
        service
    }

    /// [`ScreenSaverService::serve_session_on_claim`] on a bus at hand (tests).
    #[cfg(test)]
    pub(crate) fn serve_on_claim(bus: Bus) -> Rc<ScreenSaverService> {
        let service = ScreenSaverService::with_deferred(Some(Deferred::Bus(bus)));
        service.follow_active();
        service
    }

    /// Without a bus: nothing served; tests set `inhibitors` and emit `requests` themselves.
    pub fn headless() -> Rc<ScreenSaverService> {
        ScreenSaverService::with_deferred(None)
    }

    fn with_deferred(deferred: Option<Deferred>) -> Rc<ScreenSaverService> {
        Rc::new(ScreenSaverService {
            inhibitors: Prop::new(Vec::new()),
            hyperde_inhibitors: Prop::new(Vec::new()),
            active: Prop::new(false),
            requests: Signal::new(),
            claimed: Prop::new(Vec::new()),
            cookie: Cell::new(0),
            active_snapshot: Arc::new(AtomicBool::new(false)),
            link: RefCell::new(None),
            subscriptions: RefCell::new(Vec::new()),
            deferred,
            epoch: Cell::new(0),
            claiming: Cell::new(false),
        })
    }

    /// Claims and serves the names of a deferred service (nothing for the others, or while claimed or claiming).
    pub(crate) fn claim(self: &Rc<Self>) {
        let Some(deferred) = self.deferred.as_ref() else {
            return;
        };
        if self.claiming.get() || self.link.borrow().is_some() {
            return;
        }
        self.claiming.set(true);
        let epoch = self.epoch.get();
        let bus = match deferred {
            Deferred::Session => None,
            #[cfg(test)]
            Deferred::Bus(bus) => Some(bus.clone()),
        };
        let weak = Rc::downgrade(self);
        hypertk::core::spawn_local(async move {
            let bus = match bus {
                Some(bus) => bus,
                None => match Bus::session().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        log::warn!("idle: the session bus: {error}");
                        if let Some(service) = weak.upgrade()
                            && service.epoch.get() == epoch
                        {
                            service.claiming.set(false);
                        }
                        return;
                    }
                },
            };
            ScreenSaverService::start(weak, bus, Some(epoch)).await;
        })
        .detach();
    }

    /// Gives a deferred service's names back: nothing is served, and the inhibitors go with the listener that took
    /// them (their callers can no longer take them back).
    pub(crate) fn release(&self) {
        if self.deferred.is_none() {
            return;
        }
        self.epoch.set(self.epoch.get() + 1);
        self.claiming.set(false);
        let link = self.link.borrow_mut().take();
        if link.is_some() {
            log::info!("idle: org.freedesktop.ScreenSaver is no longer served");
        }
        drop(link);
        self.claimed.set(Vec::new());
        if self.inhibitors.with(|list| !list.is_empty()) {
            self.inhibitors.set(Vec::new());
        }
        if self.hyperde_inhibitors.with(|list| !list.is_empty()) {
            self.hyperde_inhibitors.set(Vec::new());
        }
    }

    /// Whether any inhibitor exists (the listener's or HyperDE's), tracked.
    pub fn inhibited(&self) -> Memo<bool> {
        let (inhibitors, hyperde) = (self.inhibitors.clone(), self.hyperde_inhibitors.clone());
        Memo::new(move || {
            inhibitors.with(|list| !list.is_empty()) || hyperde.with(|list| !list.is_empty())
        })
    }

    /// `GetActive`'s snapshot and `ActiveChanged` follow `active`.
    fn follow_active(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let subscription = self.active.on_change(move |&active| {
            let Some(service) = weak.upgrade() else {
                return;
            };
            service.active_snapshot.store(active, Ordering::SeqCst);
            service.emit_active_changed(active);
        });
        self.subscriptions.borrow_mut().push(subscription);
    }

    fn emit_active_changed(&self, active: bool) {
        let link = self.link.borrow();
        let Some(link) = link.as_ref() else {
            return;
        };
        let freedesktop: Vec<SignalEmitter<'static>> = link
            .freedesktop
            .iter()
            .map(|served| served.emitter().clone())
            .collect();
        let gnome: Vec<SignalEmitter<'static>> = link
            .gnome
            .iter()
            .map(|served| served.emitter().clone())
            .collect();
        hypertk::core::spawn_local(async move {
            for emitter in &freedesktop {
                if let Err(error) = FreedesktopScreenSaver::active_changed(emitter, active).await {
                    log::debug!("idle: ActiveChanged: {error}");
                }
            }
            for emitter in &gnome {
                if let Err(error) = GnomeScreenSaver::active_changed(emitter, active).await {
                    log::debug!("idle: ActiveChanged: {error}");
                }
            }
        })
        .detach();
    }

    /// Requests both names and serves the ones it gets; follows peers leaving the bus.
    async fn start(weak: Weak<ScreenSaverService>, bus: Bus, epoch: Option<u64>) {
        let Some(event_loop) = hypertk::core::EventLoop::current() else {
            log::warn!("idle: org.freedesktop.ScreenSaver needs an event loop");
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
                log::warn!("idle: org.freedesktop.ScreenSaver: {error}");
                return;
            }
        };
        let active = match weak.upgrade() {
            Some(service) => service.active_snapshot.clone(),
            None => return,
        };
        // Peers that leave lose their inhibitors (DMS's watchPeerDisconnects); the rule comes before the names.
        let peers = match signal_rule(
            Some("org.freedesktop.DBus"),
            Some("/org/freedesktop/DBus"),
            "org.freedesktop.DBus",
            Some("NameOwnerChanged"),
        ) {
            Ok(rule) => {
                let weak = weak.clone();
                SignalWatch::new(&bus, rule, move |message| {
                    let Ok((name, _old, new)) =
                        message.body().deserialize::<(String, String, String)>()
                    else {
                        return;
                    };
                    if new.is_empty()
                        && let Some(service) = weak.upgrade()
                    {
                        service.peer_left(&name);
                    }
                })
                .await
                .map_err(|error| log::warn!("idle: watching peers: {error}"))
                .ok()
            }
            Err(error) => {
                log::warn!("idle: watching peers: {error}");
                None
            }
        };
        let flags = NameFlags {
            do_not_queue: true,
            ..NameFlags::default()
        };
        let mut names = Vec::new();
        let mut claimed = Vec::new();
        let mut freedesktop = Vec::new();
        let mut gnome = Vec::new();
        for name in [FREEDESKTOP_NAME, GNOME_NAME] {
            let owned = match OwnedName::request(&bus, name, flags).await {
                Ok(owned) => owned,
                Err(error) => {
                    log::warn!("idle: requesting {name}: {error}");
                    continue;
                }
            };
            if !owned.is_owner() {
                log::info!(
                    "idle: {name} is owned by another program (an idle daemon); the shell does not serve it"
                );
                continue;
            }
            let served = if name == FREEDESKTOP_NAME {
                let mut ok = true;
                for path in FREEDESKTOP_PATHS {
                    let interface = FreedesktopScreenSaver {
                        forward: forward.clone(),
                        active: active.clone(),
                    };
                    match Served::new(&bus, path, interface).await {
                        Ok(served) => freedesktop.push(served),
                        Err(error) => {
                            log::warn!("idle: serving {name} at {path}: {error}");
                            ok = false;
                        }
                    }
                }
                ok
            } else {
                let interface = GnomeScreenSaver {
                    forward: forward.clone(),
                    active: active.clone(),
                };
                match Served::new(&bus, GNOME_PATH, interface).await {
                    Ok(served) => {
                        gnome.push(served);
                        true
                    }
                    Err(error) => {
                        log::warn!("idle: serving {name} at {GNOME_PATH}: {error}");
                        false
                    }
                }
            };
            if served {
                log::info!("idle: serving {name}");
                claimed.push(name.to_owned());
            }
            names.push(owned);
        }
        let Some(service) = weak.upgrade() else {
            return;
        };
        if let Some(epoch) = epoch {
            if service.epoch.get() != epoch {
                // Released while claiming: what was made here goes, which gives the names back.
                return;
            }
            service.claiming.set(false);
        }
        let hyperde = crate::services::hyperde::InhibitorFollower::start(
            &bus,
            service.hyperde_inhibitors.clone(),
        );
        *service.link.borrow_mut() = Some(Link {
            bus,
            freedesktop,
            gnome,
            _names: names,
            _peers: peers,
            _hyperde: hyperde,
            _registration: registration,
        });
        service.claimed.set(claimed);
    }

    fn handle(&self, request: Request) {
        match request {
            Request::Inhibit {
                app,
                reason,
                peer,
                reply,
            } => {
                let cookie = self.cookie.get().wrapping_add(1).max(1);
                self.cookie.set(cookie);
                let app = app_name(&app);
                log::debug!("idle: {app} ({peer}) inhibits: {reason} (cookie {cookie})");
                self.inhibitors.update(|list| {
                    list.push(Inhibitor {
                        cookie,
                        app,
                        reason,
                        peer,
                    })
                });
                reply.send(cookie);
            }
            Request::UnInhibit(cookie) => {
                if self
                    .inhibitors
                    .with(|list| list.iter().any(|inhibitor| inhibitor.cookie == cookie))
                {
                    self.inhibitors
                        .update(|list| list.retain(|inhibitor| inhibitor.cookie != cookie));
                } else {
                    log::debug!("idle: UnInhibit: no inhibitor has cookie {cookie}");
                }
            }
            Request::SetActive(active) => self.requests.emit(ScreenSaverRequest::SetActive(active)),
            Request::Lock => self.requests.emit(ScreenSaverRequest::Lock),
        }
    }

    fn peer_left(&self, peer: &str) {
        if self
            .inhibitors
            .with(|list| list.iter().any(|inhibitor| inhibitor.peer == peer))
        {
            log::debug!("idle: {peer} left the bus; its inhibitors go");
            self.inhibitors
                .update(|list| list.retain(|inhibitor| inhibitor.peer != peer));
        }
    }

    /// The bus it serves on (tests).
    #[cfg(test)]
    pub(crate) fn bus(&self) -> Option<Bus> {
        self.link.borrow().as_ref().map(|link| link.bus.clone())
    }
}

/// DMS's rule: an application name is shortened to what follows its last `/` (a path or a desktop id with a
/// directory), then to its file name.
pub fn app_name(raw: &str) -> String {
    let after = match raw.rfind('/') {
        Some(index) if index + 1 < raw.len() => &raw[index + 1..],
        _ => raw,
    };
    // Go's `filepath.Base`: trailing slashes go, an empty path is ".", a path of slashes is "/".
    let trimmed = after.trim_end_matches('/');
    if after.is_empty() {
        return ".".to_owned();
    }
    if trimmed.is_empty() {
        return "/".to_owned();
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_owned()
}

/// DMS's rule: a reason that mentions audio and not video is accepted (cookie 0) but does not inhibit (music players
/// ask for the screensaver to stay away while playing).
pub fn audio_only(reason: &str) -> bool {
    let lower = reason.to_lowercase();
    lower.contains("audio") && !lower.contains("video")
}

#[cfg(test)]
mod tests;
