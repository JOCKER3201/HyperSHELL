// hyper-shell, no QML counterpart: what the shell reads from Quickshell.Wayland's `ToplevelManager` (`toplevels`,
// `activeToplevel`, and each toplevel's `appId`, `title`, `activated`, `screens`, `activate()`), bound to
// hypertk-svc-wayland's foreign toplevels (docs/SHELL.md, "Services").
//
// PORT: `Toplevels::connect` binds hypertk-svc-wayland's foreign toplevels (zwlr_foreign_toplevel_manager_v1): the list
// in the compositor's order, each toplevel's app id, title, `activated` state and outputs (named through
// `Screen::wl_output`), `activate()` with the app's seat. Where the compositor has no foreign toplevel manager, the
// interim backend of docs/SHELL.md reads Hyprland's clients instead: a toplevel per mapped client in `j/clients`' order,
// its app id the client's `class`, `activated` the active window, `screens` the name of the client's monitor, and
// `activate()` the dispatch `hl.dsp.focus({ window = "address:0x..." })` (Hyprland 0.57.2's Lua dispatcher, `hlFocus`
// in src/config/lua/bindings/LuaBindingsDispatchers.cpp).
//
// Owner: p2-core (shell-core in P1).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use hyper_shell_logic::dock::dock_model::AppWindow;
use hypertk::{App, Prop};
use hypertk_svc_hyprland::{Address, Change, Hyprland};
use hypertk_svc_wayland::ToplevelsChange;

/// The state of a toplevel, as tracked props (written by the backend).
pub struct ToplevelData {
    /// The backend's id of the toplevel (stable while it exists).
    pub id: u64,
    /// `appId`.
    pub app_id: Prop<String>,
    /// `title`.
    pub title: Prop<String>,
    /// `activated`.
    pub activated: Prop<bool>,
    /// `screens`: the names of the outputs it is on.
    pub screens: Prop<Vec<String>>,
    activate: Rc<dyn Fn()>,
    close: Rc<dyn Fn()>,
}

/// A window of an app (Quickshell's `Toplevel`): an identity handle; equal when it is the same toplevel.
#[derive(Clone)]
pub struct Toplevel(Rc<ToplevelData>);

impl Toplevel {
    /// A toplevel whose `activate()` calls `activate`, its `close()` doing nothing (tests; the backends use
    /// `new_with_close`).
    #[allow(dead_code, reason = "the tests make toplevels without a close")]
    pub fn new(
        id: u64,
        app_id: &str,
        title: &str,
        activated: bool,
        screens: Vec<String>,
        activate: impl Fn() + 'static,
    ) -> Toplevel {
        Toplevel::new_with_close(id, app_id, title, activated, screens, activate, || {})
    }

    /// A toplevel whose `activate()` calls `activate` and whose `close()` calls `close` (backends and tests).
    pub fn new_with_close(
        id: u64,
        app_id: &str,
        title: &str,
        activated: bool,
        screens: Vec<String>,
        activate: impl Fn() + 'static,
        close: impl Fn() + 'static,
    ) -> Toplevel {
        Toplevel(Rc::new(ToplevelData {
            id,
            app_id: Prop::new(app_id.to_owned()),
            title: Prop::new(title.to_owned()),
            activated: Prop::new(activated),
            screens: Prop::new(screens),
            activate: Rc::new(activate),
            close: Rc::new(close),
        }))
    }

    /// `activate()`: asks the compositor to activate it.
    pub fn activate(&self) {
        (self.0.activate)();
    }

    /// `close()`: asks the app to close it (the dock menu's "Close window").
    pub fn close(&self) {
        (self.0.close)();
    }
}

impl std::ops::Deref for Toplevel {
    type Target = ToplevelData;
    fn deref(&self) -> &ToplevelData {
        &self.0
    }
}

impl PartialEq for Toplevel {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Toplevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Toplevel").field(&self.0.id).finish()
    }
}

/// A toplevel with its app id and state read once (tracked where it was read): what `dockModel.js` takes as a window.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowSnapshot {
    pub toplevel: Toplevel,
    pub app_id: String,
    pub activated: bool,
}

impl AppWindow for WindowSnapshot {
    fn app_id(&self) -> &str {
        &self.app_id
    }

    fn activated(&self) -> bool {
        self.activated
    }
}

/// `ToplevelManager` as props.
pub struct Toplevels {
    /// `toplevels.values`, in the compositor's order.
    pub toplevels: Prop<Vec<Toplevel>>,
    /// `activeToplevel`.
    pub active: Prop<Option<Toplevel>>,
    backend: RefCell<Option<Backend>>,
}

/// What the toplevels come from.
enum Backend {
    /// The foreign toplevels: the service, its subscription, the app (screens and seat) and the toplevels by the
    /// service's id.
    Wayland {
        service: hypertk_svc_wayland::Toplevels,
        _subscription: hypertk_svc_wayland::Subscription,
        app: App,
        by_id: HashMap<u64, Toplevel>,
    },
    /// The interim backend on Hyprland's clients: the service, its subscription and the toplevels by client address.
    Hyprland {
        service: Hyprland,
        _subscription: hypertk_svc_hyprland::Subscription,
        by_address: HashMap<Address, Toplevel>,
    },
}

/// The values one sync sets on an existing toplevel: app id, title, activated, screens.
type Update = (Toplevel, String, String, bool, Vec<String>);

/// Sets the values of a sync on the toplevels (after every borrow ended: their handlers may read the toplevels).
fn apply_updates(updates: Vec<Update>) {
    for (toplevel, app_id, title, activated, screens) in updates {
        toplevel.app_id.set(app_id);
        toplevel.title.set(title);
        toplevel.activated.set(activated);
        toplevel.screens.set(screens);
    }
}

/// The dispatch that activates a Hyprland client.
pub fn focus_window_dispatch(address: Address) -> String {
    format!("hl.dsp.focus({{ window = \"address:{address}\" }})")
}

/// The dispatch that closes a Hyprland client (Hyprland 0.57.2's Lua dispatcher `hl.dsp.window.close`).
pub fn close_window_dispatch(address: Address) -> String {
    format!("hl.dsp.window.close({{ window = \"address:{address}\" }})")
}

impl Toplevels {
    /// Bound to the session's foreign toplevels (hypertk-svc-wayland; until that service exists in HyperTK, the
    /// interim backend of docs/SHELL.md on Hyprland's clients).
    pub fn connect(app: &hypertk::App) -> Rc<Toplevels> {
        let toplevels = Toplevels::headless();
        match hypertk_svc_wayland::Toplevels::new(&app.connection(), &app.globals()) {
            Ok(service) => Toplevels::bind_wayland(&toplevels, service, app.clone()),
            Err(error) => {
                log::warn!("toplevels: {error}; reading Hyprland's clients instead");
                if std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
                    .is_ok_and(|signature| !signature.is_empty())
                {
                    match Hyprland::connect(&app.event_loop()) {
                        Ok(service) => Toplevels::bind_hyprland(&toplevels, service),
                        Err(error) => log::warn!("toplevels: Hyprland: {error}"),
                    }
                }
            }
        }
        toplevels
    }

    /// The foreign toplevels: every change of the service syncs the props.
    fn bind_wayland(this: &Rc<Toplevels>, service: hypertk_svc_wayland::Toplevels, app: App) {
        let weak: Weak<Toplevels> = Rc::downgrade(this);
        let subscription = service.subscribe(move |_change: &ToplevelsChange| {
            if let Some(toplevels) = weak.upgrade() {
                toplevels.sync();
            }
        });
        *this.backend.borrow_mut() = Some(Backend::Wayland {
            service,
            _subscription: subscription,
            app,
            by_id: HashMap::new(),
        });
        this.sync();
    }

    /// The interim backend: follows `service`'s clients, active window and monitors.
    fn bind_hyprland(this: &Rc<Toplevels>, service: Hyprland) {
        let weak: Weak<Toplevels> = Rc::downgrade(this);
        let subscription = service.subscribe(move |change| {
            if matches!(
                change,
                Change::Clients | Change::ActiveWindow | Change::Monitors | Change::Connection(_)
            ) && let Some(toplevels) = weak.upgrade()
            {
                toplevels.sync();
            }
        });
        *this.backend.borrow_mut() = Some(Backend::Hyprland {
            service,
            _subscription: subscription,
            by_address: HashMap::new(),
        });
        this.sync();
    }

    /// The backend's toplevels into the props: existing ones keep their identity and get their props updated.
    fn sync(&self) {
        let (list, active, updates) = {
            let mut backend = self.backend.borrow_mut();
            match backend.as_mut() {
                None => return,
                Some(Backend::Wayland {
                    service,
                    app,
                    by_id,
                    ..
                }) => sync_wayland(service, app, by_id),
                Some(Backend::Hyprland {
                    service,
                    by_address,
                    ..
                }) => sync_hyprland(service, by_address),
            }
        };
        apply_updates(updates);
        hypertk::batch(|| {
            self.toplevels.set(list);
            self.active.set(active);
        });
    }

    /// Without backend: empty (tests push toplevels made with [`Toplevel::new`]).
    pub fn headless() -> Rc<Toplevels> {
        Rc::new(Toplevels {
            toplevels: Prop::new(Vec::new()),
            active: Prop::new(None),
            backend: RefCell::new(None),
        })
    }

    /// Every toplevel with its app id and activated state, read tracked (the dock's and RunningApps' input).
    pub fn snapshot(&self) -> Vec<WindowSnapshot> {
        self.toplevels
            .get()
            .into_iter()
            .map(|toplevel| WindowSnapshot {
                app_id: toplevel.app_id.get(),
                activated: toplevel.activated.get(),
                toplevel,
            })
            .collect()
    }
}

/// The names of the screens a foreign toplevel is on (its outputs matched to `Screen::wl_output`).
fn screen_names(app: &App, outputs: &[hypertk::wayland_client::Proxy]) -> Vec<String> {
    let screens = app.screens().list();
    outputs
        .iter()
        .filter_map(|output| {
            screens
                .iter()
                .find(|screen| {
                    screen
                        .wl_output()
                        .and_then(|bound| bound.proxy())
                        .is_some_and(|bound| bound == *output)
                })
                .map(hypertk::Screen::name)
        })
        .collect()
}

/// One sync from the foreign toplevels: the list, the active one, the updates of existing toplevels.
fn sync_wayland(
    service: &hypertk_svc_wayland::Toplevels,
    app: &App,
    by_id: &mut HashMap<u64, Toplevel>,
) -> (Vec<Toplevel>, Option<Toplevel>, Vec<Update>) {
    let mut seen = HashMap::new();
    let mut list = Vec::new();
    let mut updates = Vec::new();
    for window in service.list() {
        let id = window.id();
        let (app_id, title, activated) =
            (window.app_id(), window.title(), window.state().activated);
        let screens = screen_names(app, &window.outputs());
        let toplevel = match by_id.get(&id) {
            Some(existing) => {
                updates.push((existing.clone(), app_id, title, activated, screens));
                existing.clone()
            }
            None => {
                let seat = app.seat();
                let closing = window.clone();
                Toplevel::new_with_close(
                    id,
                    &app_id,
                    &title,
                    activated,
                    screens,
                    move || match seat.wl_seat() {
                        Some(wl_seat) => window.activate(&wl_seat),
                        None => log::warn!("toplevels: no seat to activate a window with"),
                    },
                    move || closing.close(),
                )
            }
        };
        seen.insert(id, toplevel.clone());
        list.push(toplevel);
    }
    *by_id = seen;
    let active = service
        .active()
        .and_then(|window| by_id.get(&window.id()).cloned());
    (list, active, updates)
}

/// One sync from Hyprland's clients: the list, the active one, the updates of existing toplevels.
fn sync_hyprland(
    service: &Hyprland,
    by_address: &mut HashMap<Address, Toplevel>,
) -> (Vec<Toplevel>, Option<Toplevel>, Vec<Update>) {
    let monitors: HashMap<i64, String> = service
        .monitors()
        .into_iter()
        .map(|monitor| (monitor.id, monitor.name))
        .collect();
    let active_address = service.active_window();
    let mut seen = HashMap::new();
    let mut list = Vec::new();
    let mut updates = Vec::new();
    for client in service.clients().into_iter().filter(|client| client.mapped) {
        let screens: Vec<String> = monitors.get(&client.monitor).cloned().into_iter().collect();
        let activated = active_address == Some(client.address);
        let toplevel = match by_address.get(&client.address) {
            Some(existing) => {
                updates.push((
                    existing.clone(),
                    client.class.clone(),
                    client.title.clone(),
                    activated,
                    screens,
                ));
                existing.clone()
            }
            None => {
                let (focusing, closing) = (service.clone(), service.clone());
                let address = client.address;
                Toplevel::new_with_close(
                    address.0,
                    &client.class,
                    &client.title,
                    activated,
                    screens,
                    move || focusing.dispatch_detached(&focus_window_dispatch(address)),
                    move || closing.dispatch_detached(&close_window_dispatch(address)),
                )
            }
        };
        seen.insert(client.address, toplevel.clone());
        list.push(toplevel);
    }
    *by_address = seen;
    let active = active_address.and_then(|address| by_address.get(&address).cloned());
    (list, active, updates)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use hypertk_svc_hyprland::Address;

    use super::*;

    #[test]
    fn toplevels_are_identities_and_snapshots_read_them() {
        let activated = Rc::new(Cell::new(0));
        let counter = activated.clone();
        let window = Toplevel::new(
            7,
            "firefox",
            "Mozilla Firefox",
            true,
            vec!["DP-1".into()],
            move || counter.set(counter.get() + 1),
        );
        let other = Toplevel::new(
            7,
            "firefox",
            "Mozilla Firefox",
            true,
            vec!["DP-1".into()],
            || {},
        );
        assert_eq!(window, window.clone());
        assert_ne!(window, other, "the same values are another toplevel");
        window.activate();
        assert_eq!(activated.get(), 1);
        let toplevels = Toplevels::headless();
        toplevels.toplevels.set(vec![window.clone(), other.clone()]);
        other.activated.set(false);
        other.app_id.set("kitty".into());
        let snapshot = toplevels.snapshot();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(
            (snapshot[1].app_id.as_str(), snapshot[1].activated),
            ("kitty", false)
        );
        assert_eq!(snapshot[0].toplevel, window);
    }

    #[test]
    fn the_interim_backend_activates_by_address() {
        // Hyprland 0.57.2's hl.dsp.focus({ window = "address:0x..." }).
        assert_eq!(
            focus_window_dispatch(Address(0x55d0_c0ff_ee00)),
            r#"hl.dsp.focus({ window = "address:0x55d0c0ffee00" })"#
        );
        assert_eq!(
            close_window_dispatch(Address(0x55d0_c0ff_ee00)),
            r#"hl.dsp.window.close({ window = "address:0x55d0c0ffee00" })"#
        );
    }

    #[test]
    fn close_calls_the_backend_close() {
        let closed = Rc::new(Cell::new(0));
        let counter = closed.clone();
        let window = Toplevel::new_with_close(
            1,
            "kitty",
            "kitty",
            false,
            Vec::new(),
            || {},
            move || counter.set(counter.get() + 1),
        );
        window.close();
        assert_eq!(closed.get(), 1);
        // `new` keeps its signature; its close does nothing.
        Toplevel::new(2, "foot", "foot", false, Vec::new(), || {}).close();
    }
}
