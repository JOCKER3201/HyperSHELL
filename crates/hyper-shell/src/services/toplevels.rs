// hyper-shell, no QML counterpart: what the shell reads from Quickshell.Wayland's `ToplevelManager` (`toplevels`,
// `activeToplevel`, and each toplevel's `appId`, `title`, `activated`, `screens`, `activate()`), bound to HyperWM's
// in-process compositor service (docs/SHELL.md, "Services").
//
// PORT: the shell runs inside HyperWM (docs/SHELL-P7.md section 7.2): the toplevels are the in-process service's
// windows (`hypertk::embedded::services::Compositor::windows`): app id, title, focus, output, and the `minimized`,
// `urgent` and `background` flags the dock and the settings read; `activate()` and `close()` are the classic
// dispatchers `focuswindow` and `closewindow` by address. `background` is `WindowInfo::background` (false until
// HyperWM fills it). Headless (unit tests) the list is empty until a test sets it.
//
// Owner: p2-core (shell-core in P1); the flags and the embedded backend: shell-state (P7).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use hyper_shell_logic::dock::dock_model::AppWindow;
use hypertk::Prop;
use hypertk::embedded::contract::WindowId;
use hypertk::embedded::services::{Change as EmbedChange, Compositor};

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
    /// The window was minimized (`WindowInfo::minimized`).
    pub minimized: Prop<bool>,
    /// The window asks for attention (`WindowInfo::urgent`).
    pub urgent: Prop<bool>,
    /// The window left the overview and keeps running (`WindowInfo::background`; false until HyperWM fills it).
    pub background: Prop<bool>,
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
            minimized: Prop::new(false),
            urgent: Prop::new(false),
            background: Prop::new(false),
            activate: Rc::new(activate),
            close: Rc::new(close),
        }))
    }

    /// The flags of the window's state as the backend read them first (later ones come through [`apply_updates`]).
    fn with_flags(self, flags: Flags) -> Toplevel {
        self.0.minimized.set(flags.minimized);
        self.0.urgent.set(flags.urgent);
        self.0.background.set(flags.background);
        self
    }

    /// `activate()`: asks the compositor to activate it (a window hidden by HyperWM's home comes back with it, as
    /// HyperWM's home decides).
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
    /// The compositor's service, its subscription and the toplevels by window id.
    Embedded {
        compositor: Compositor,
        _subscription: hypertk::core::Subscription,
        by_id: HashMap<WindowId, Toplevel>,
    },
}

/// The flags of a window's state besides its app id, title and focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Flags {
    minimized: bool,
    urgent: bool,
    background: bool,
}

/// The values one sync sets on an existing toplevel.
struct Update {
    toplevel: Toplevel,
    app_id: String,
    title: String,
    activated: bool,
    screens: Vec<String>,
    flags: Flags,
}

/// Sets the values of a sync on the toplevels (after every borrow ended: their handlers may read the toplevels).
fn apply_updates(updates: Vec<Update>) {
    for update in updates {
        let toplevel = update.toplevel;
        toplevel.app_id.set(update.app_id);
        toplevel.title.set(update.title);
        toplevel.activated.set(update.activated);
        toplevel.screens.set(update.screens);
        toplevel.minimized.set(update.flags.minimized);
        toplevel.urgent.set(update.flags.urgent);
        toplevel.background.set(update.flags.background);
    }
}

/// The classic dispatcher that activates a window of the compositor: `focuswindow address:0x...`.
pub fn focus_window_call(window: WindowId) -> (&'static str, String) {
    ("focuswindow", format!("address:{:#x}", window.0))
}

/// The classic dispatcher that closes a window of the compositor: `closewindow address:0x...`.
pub fn close_window_call(window: WindowId) -> (&'static str, String) {
    ("closewindow", format!("address:{:#x}", window.0))
}

impl Toplevels {
    /// The windows of the compositor of the embedded app running on this thread (docs/SHELL-P7.md section 3); without
    /// one (never in the `hyper-shell` binary, which is HyperWM) an empty list, logged.
    pub fn connect() -> Rc<Toplevels> {
        match hypertk::embedded::current() {
            Some(context) => Toplevels::embedded(context.compositor().clone()),
            None => {
                log::warn!("toplevels: the shell does not run inside HyperWM: no windows");
                Toplevels::headless()
            }
        }
    }

    /// The windows of HyperWM's in-process service (docs/SHELL-P7.md section 7.2): every change of its windows, focus
    /// or outputs syncs the props.
    pub fn embedded(compositor: Compositor) -> Rc<Toplevels> {
        let toplevels = Toplevels::headless();
        let weak: Weak<Toplevels> = Rc::downgrade(&toplevels);
        let subscription = compositor.subscribe(move |change| {
            if embedded_change_matters(change)
                && let Some(toplevels) = weak.upgrade()
            {
                toplevels.sync();
            }
        });
        *toplevels.backend.borrow_mut() = Some(Backend::Embedded {
            compositor,
            _subscription: subscription,
            by_id: HashMap::new(),
        });
        toplevels.sync();
        toplevels
    }

    /// The backend's toplevels into the props: existing ones keep their identity and get their props updated.
    fn sync(&self) {
        let (list, active, updates) = {
            let mut backend = self.backend.borrow_mut();
            match backend.as_mut() {
                None => return,
                Some(Backend::Embedded {
                    compositor, by_id, ..
                }) => sync_embedded(compositor, by_id),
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

    /// Every toplevel that is not in HyperWM's background, with its app id and activated state, read tracked (the
    /// dock's input): a window in the background shows no running indicator anywhere, and starting its app again
    /// brings it back (`HomeItems::launch`, HyperWM's docs/BACKGROUND.md section 3.2).
    pub fn snapshot(&self) -> Vec<WindowSnapshot> {
        self.toplevels
            .get()
            .into_iter()
            .filter(|toplevel| !toplevel.background.get())
            .map(|toplevel| WindowSnapshot {
                app_id: toplevel.app_id.get(),
                activated: toplevel.activated.get(),
                toplevel,
            })
            .collect()
    }
}

/// Whether a change of the compositor's service can change a toplevel: its windows, the focus, the outputs (their names
/// are the windows' screens).
fn embedded_change_matters(change: &EmbedChange) -> bool {
    use hypertk::embedded::contract::Event as E;
    match change {
        EmbedChange::Reset => true,
        EmbedChange::Event(event) => matches!(
            event,
            E::WindowOpened(_)
                | E::WindowChanged(_)
                | E::WindowClosed(_)
                | E::WindowFocused(_)
                | E::OutputAdded(_)
                | E::OutputChanged(_)
                | E::OutputRemoved(_)
        ),
        // A change of a newer service: sync to be safe.
        _ => true,
    }
}

/// One sync from the compositor's windows: the list in the service's (stacking) order, the focused one, the updates of
/// existing toplevels. The service trusts the host's list: a window is a toplevel from its `WindowOpened` until its
/// `WindowClosed`.
fn sync_embedded(
    compositor: &Compositor,
    by_id: &mut HashMap<WindowId, Toplevel>,
) -> (Vec<Toplevel>, Option<Toplevel>, Vec<Update>) {
    let outputs: HashMap<_, _> = compositor
        .outputs()
        .into_iter()
        .map(|output| (output.id, output.name))
        .collect();
    let focused = compositor.focused_window();
    let mut seen = HashMap::new();
    let mut list = Vec::new();
    let mut updates = Vec::new();
    for window in compositor.windows() {
        let id = window.id();
        let screens: Vec<String> = window
            .output()
            .and_then(|output| outputs.get(&output).cloned())
            .into_iter()
            .collect();
        let activated = focused == Some(id);
        let flags = Flags {
            minimized: window.minimized(),
            urgent: window.urgent(),
            background: window.background(),
        };
        let toplevel = match by_id.get(&id) {
            Some(existing) => {
                updates.push(Update {
                    toplevel: existing.clone(),
                    app_id: window.app_id().to_owned(),
                    title: window.title().to_owned(),
                    activated,
                    screens,
                    flags,
                });
                existing.clone()
            }
            None => {
                let (focusing, closing) = (compositor.clone(), compositor.clone());
                Toplevel::new_with_close(
                    id.0,
                    window.app_id(),
                    window.title(),
                    activated,
                    screens,
                    move || {
                        let (name, argument) = focus_window_call(id);
                        let _ = focusing.dispatch(name, &argument);
                    },
                    move || {
                        let (name, argument) = close_window_call(id);
                        let _ = closing.dispatch(name, &argument);
                    },
                )
                .with_flags(flags)
            }
        };
        seen.insert(id, toplevel.clone());
        list.push(toplevel);
    }
    *by_id = seen;
    let active = focused.and_then(|id| by_id.get(&id).cloned());
    (list, active, updates)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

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
        // A window in HyperWM's background is left out: the dock shows no indicator for it.
        other.background.set(true);
        let snapshot = toplevels.snapshot();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].toplevel, window);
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

    // ---- The embedded backend (docs/SHELL-P7.md section 7.2) ----

    use hypertk::embedded::contract::{Event as Emitted, WindowId};

    use crate::services::hyperwm::testing::{self, dispatched, window};

    fn flags(toplevel: &Toplevel) -> (bool, bool, bool) {
        (
            toplevel.minimized.get(),
            toplevel.urgent.get(),
            toplevel.background.get(),
        )
    }

    #[test]
    fn toplevels_start_without_flags_and_a_sync_sets_all_three() {
        let toplevel = Toplevel::new(1, "foot", "foot", false, Vec::new(), || {});
        assert_eq!(flags(&toplevel), (false, false, false));
        apply_updates(vec![Update {
            toplevel: toplevel.clone(),
            app_id: "kitty".into(),
            title: "~".into(),
            activated: true,
            screens: vec!["DP-1".into()],
            flags: Flags {
                minimized: true,
                urgent: true,
                background: true,
            },
        }]);
        assert_eq!(flags(&toplevel), (true, true, true));
        assert_eq!(
            (
                toplevel.app_id.get(),
                toplevel.title.get(),
                toplevel.activated.get()
            ),
            ("kitty".to_owned(), "~".to_owned(), true)
        );
        assert_eq!(toplevel.screens.get(), ["DP-1"]);
    }

    #[test]
    fn embedded_toplevels_are_the_compositors_windows() {
        let (host, compositor) = testing::compositor(testing::desk());
        let toplevels = Toplevels::embedded(compositor.clone());
        // The service's (stacking) order, the focused window active, the output's name its screen.
        let list = toplevels.toplevels.get();
        assert_eq!(list.iter().map(|t| t.id).collect::<Vec<_>>(), [0xb2, 0xa1]);
        assert_eq!(
            (
                list[1].app_id.get(),
                list[1].title.get(),
                list[1].activated.get()
            ),
            ("foot".to_owned(), "shell".to_owned(), true)
        );
        assert_eq!(list[1].screens.get(), ["DP-1"]);
        assert_eq!(list[0].screens.get(), ["HDMI-A-1"]);
        assert!(!list[0].activated.get());
        assert_eq!(toplevels.active.get(), Some(list[1].clone()));
        assert_eq!(flags(&list[0]), (false, false, false));
        // Activation and closing are the classic dispatchers by address.
        list[0].activate();
        list[0].close();
        assert_eq!(
            dispatched(&host),
            ["focuswindow address:0xb2", "closewindow address:0xb2"]
        );
        // A window changes: the same toplevel, with its flags and title.
        let mut changed = window(0xb2, "firefox", "Docs (2)", 11, 2);
        changed.minimized = true;
        changed.urgent = true;
        changed.background = true;
        compositor.handle_event(&Emitted::WindowChanged(changed));
        let list_again = toplevels.toplevels.get();
        assert_eq!(list_again[0], list[0], "an identity that lives on");
        assert_eq!(list[0].title.get(), "Docs (2)");
        assert_eq!(flags(&list[0]), (true, true, true));
        // Focus moves; a window opens (even one whose `mapped` is false: the host's list is trusted); another closes.
        compositor.handle_event(&Emitted::WindowFocused(Some(WindowId(0xb2))));
        assert_eq!(toplevels.active.get(), Some(list[0].clone()));
        assert!(list[0].activated.get() && !list[1].activated.get());
        let mut hidden = window(0xc3, "kitty", "~", 1, 1);
        hidden.mapped = false;
        compositor.handle_event(&Emitted::WindowOpened(hidden));
        assert_eq!(toplevels.toplevels.get().len(), 3);
        compositor.handle_event(&Emitted::WindowClosed(WindowId(0xa1)));
        assert_eq!(
            toplevels
                .toplevels
                .get()
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            [0xb2, 0xc3]
        );
        // The flags fall back when the window's state does.
        compositor.handle_event(&Emitted::WindowChanged(window(
            0xb2, "firefox", "Docs (2)", 11, 2,
        )));
        assert_eq!(flags(&list[0]), (false, false, false));
        // Frames and the like do not sync.
        compositor.handle_event(&Emitted::LockChanged(Default::default()));
        assert_eq!(toplevels.toplevels.get().len(), 2);
    }

    #[test]
    fn the_classic_calls_name_a_window_by_its_address() {
        assert_eq!(
            focus_window_call(WindowId(0x55d0_c0ff_ee00)),
            ("focuswindow", "address:0x55d0c0ffee00".to_owned())
        );
        assert_eq!(
            close_window_call(WindowId(0xa1)),
            ("closewindow", "address:0xa1".to_owned())
        );
    }
}
