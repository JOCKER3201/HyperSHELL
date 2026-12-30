// hyper-shell, no QML counterpart: the settings application's service (docs/SETTINGS.md sections 1 and 12.1): started
// once by the hyper-settings program, it keeps the compositor helper running, opens, raises and closes the one
// settings window, and answers the application's IPC target `settings`. The session's housekeeping tasks run in the
// shell instead (crate::session).
//
// Owner: settings-core.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use hypertk::{IpcHandler, IpcServer, IpcType, IpcValue, Item, Memo, Prop, Signal};

use crate::compositor::CompositorSync;
use crate::data::{KeyRef, SchemaModel, Store};
use crate::frame::metrics;
use crate::frame::overlay::Overlay;
use crate::frame::window::SettingsWindow;
use crate::host::Host;
use crate::page::{Availability, Navigator, PageContext, PageSpec};
use crate::registry;
use crate::search::SearchIndex;
use crate::services::Services;
use crate::style::Style;
use crate::theme::Theme;

/// Why the window did not open on the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The target names no category, page, row or key (the window opened at the start anyway).
    UnknownTarget(String),
    /// The window could not be created (no `xdg_wm_base`, Vulkan, …): the error's text.
    Window(String),
}

impl fmt::Display for OpenError {
    /// The IPC's answer (docs/SETTINGS.md section 12.1).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::UnknownTarget(target) => write!(f, "no page or key {target}"),
            OpenError::Window(error) => write!(f, "the settings window did not open: {error}"),
        }
    }
}

impl std::error::Error for OpenError {}

/// The service (one per settings application).
pub struct SettingsService {
    host: Host,
    services: Rc<Services>,
    compositor: Option<Rc<CompositorSync>>,
    window: RefCell<Option<Rc<SettingsWindow>>>,
    /// Emitted when the open window goes away (the application quits then).
    closed: Signal<()>,
    /// The requests a headless service got (it has no window): `open TARGET`, `toggle`, `close`, `search TEXT`.
    requests: RefCell<Vec<String>>,
    /// The schema model and the store (made at the first open, kept for the next).
    store: RefCell<Option<Rc<Store>>>,
    /// The compositor helper of a headless page context (no compositor).
    idle_compositor: RefCell<Option<Rc<CompositorSync>>>,
    /// Itself (the window's navigator and closed handler hold it weakly).
    this: std::rc::Weak<SettingsService>,
}

impl SettingsService {
    /// Starts the service (docs/SETTINGS.md section 8.3): the service hub and the compositor helper on the compositor
    /// options of every page and the live effects. No window, no schema parsing (that waits for the first `open`). A
    /// headless host (no App) starts nothing: the service only records requests. The session's housekeeping tasks are
    /// not started here: the shell runs them ([`crate::session::SessionTasks`]).
    pub fn start(host: Host) -> Rc<SettingsService> {
        SettingsService::start_inner(host, None)
    }

    /// [`SettingsService::start`] on a store made beforehand (the application's live theme reads the same store).
    pub fn start_with_store(host: Host, store: Rc<Store>) -> Rc<SettingsService> {
        SettingsService::start_inner(host, Some(store))
    }

    fn start_inner(host: Host, store: Option<Rc<Store>>) -> Rc<SettingsService> {
        let event_loop = host.app.as_ref().map(hypertk::App::event_loop);
        // With an App the store is made now: the compositor helper writes HyperWM's lists through it.
        let store = store.or_else(|| host.app.as_ref().map(|app| store_for(Some(app))));
        let services = Services::new(host.services.clone(), event_loop);
        let compositor = host.app.as_ref().map(|app| {
            let pages = registry::designed_pages();
            CompositorSync::start(
                &services,
                store.clone(),
                registry::compositor_options(&pages),
                registry::effects(),
                Some(app.clone()),
            )
        });
        Rc::new_cyclic(|this| SettingsService {
            host,
            services,
            compositor,
            window: RefCell::new(None),
            closed: Signal::new(),
            requests: RefCell::new(Vec::new()),
            store: RefCell::new(store),
            idle_compositor: RefCell::new(None),
            this: this.clone(),
        })
    }

    /// Emitted when the open window goes away, closed by the compositor or by [`SettingsService::close`].
    pub fn closed(&self) -> Signal<()> {
        self.closed.clone()
    }

    /// Whether the host is headless.
    pub fn is_headless(&self) -> bool {
        self.host.app.is_none()
    }

    /// Opens the window on `target` (`None` or `""`: the current page, else the first category), or raises the open
    /// window (with `token` when given) and shows the target. A headless service records `open TARGET`.
    pub fn open(
        self: &Rc<Self>,
        target: Option<&str>,
        token: Option<&str>,
    ) -> Result<(), OpenError> {
        if self.is_headless() {
            self.requests
                .borrow_mut()
                .push(format!("open {}", target.unwrap_or_default()));
            return Ok(());
        }
        let target = target.filter(|target| !target.is_empty());
        let existing = self.window.borrow().clone();
        if let Some(window) = existing {
            window.raise(token);
            return match target {
                Some(target) => window
                    .show(target)
                    .map_err(|_| OpenError::UnknownTarget(target.to_owned())),
                None => Ok(()),
            };
        }
        let context = self.page_context();
        let pages = registry::shown_pages(registry::designed_pages(), context.store.model());
        let known = target.is_none_or(|target| {
            registry::resolve_target(&pages, context.store.model(), target).is_some()
        });
        let index = SearchIndex::build(&pages, context.store.model());
        let window = SettingsWindow::open(context, pages, index, target)
            .map_err(|error| OpenError::Window(error.to_string()))?;
        {
            let weak = self.this.clone();
            window
                .closed()
                .connect(move |()| {
                    if let Some(service) = weak.upgrade() {
                        service.window.borrow_mut().take();
                        // A display change still waiting for "Keep" goes back with the window (the application ends
                        // with it, so the revert is sent and answered here).
                        if let Some(compositor) = &service.compositor {
                            compositor.end_previews();
                        }
                        service.closed.emit(());
                    }
                })
                .detach();
        }
        if let Some(token) = token {
            window.raise(Some(token));
        }
        *self.window.borrow_mut() = Some(window);
        match (known, target) {
            (false, Some(target)) => Err(OpenError::UnknownTarget(target.to_owned())),
            _ => Ok(()),
        }
    }

    /// The model (the embedded catalogues) and the store on the settings files, made once ([`store_for`]).
    pub fn store(&self) -> Rc<Store> {
        if let Some(store) = self.store.borrow().as_ref() {
            return store.clone();
        }
        let store = store_for(self.host.app.as_ref());
        *self.store.borrow_mut() = Some(store.clone());
        store
    }

    /// A page context for a window: the store, the helper, the host's theme and fonts, the shell's density on the
    /// focused output, a new overlay, the window's navigation.
    pub fn page_context(&self) -> Rc<PageContext> {
        let store = self.store();
        let compositor = match &self.compositor {
            Some(compositor) => compositor.clone(),
            None => self
                .idle_compositor
                .borrow_mut()
                .get_or_insert_with(|| {
                    CompositorSync::start(&self.services, None, Vec::new(), Vec::new(), None)
                })
                .clone(),
        };
        let theme = Theme::new(&self.host.theme);
        {
            let rounding = compositor.rounding();
            theme.shape().follow(move || rounding.get());
        }
        let animations = match store.value(&KeyRef::new(
            "/org/gnome/desktop/interface/enable-animations",
        )) {
            Some(value) => {
                let value = value.value();
                Memo::new(move || value.get().as_bool() != Some(false))
            }
            None => Prop::new(true).read_only(),
        };
        let dp = density(&store, &compositor, self.host.app.as_ref());
        let style = Style::new(dp, self.host.fonts.clone(), animations);
        let overlay = Overlay::styled(Item::new(), theme.clone(), style.clone());
        let navigator = {
            let weak = self.this.clone();
            Navigator::new(Rc::new(move |target: &str| {
                let Some(service) = weak.upgrade() else {
                    return;
                };
                let window = service.window.borrow().clone();
                if let Some(window) = window
                    && let Err(message) = window.show(target)
                {
                    log::debug!("settings: {message}");
                }
            }))
        };
        Rc::new(PageContext {
            store,
            compositor,
            services: self.services.clone(),
            theme,
            style,
            overlay,
            navigator,
            app: self.host.app.clone(),
            clock: self.host.clock.clone(),
        })
    }

    /// Opens at the current page, or closes.
    pub fn toggle(self: &Rc<Self>) {
        if self.is_headless() {
            self.requests.borrow_mut().push("toggle".to_owned());
            return;
        }
        if self.is_open() {
            self.close();
        } else if let Err(error) = self.open(None, None) {
            log::warn!("settings: {error}");
        }
    }

    /// Closes the window (nothing when none is open).
    pub fn close(&self) {
        if self.is_headless() {
            self.requests.borrow_mut().push("close".to_owned());
            return;
        }
        let window = self.window.borrow_mut().take();
        if let Some(window) = window {
            window.close();
        }
    }

    /// Whether the window is open.
    pub fn is_open(&self) -> bool {
        self.window.borrow().is_some()
    }

    /// Opens the window if needed and puts `text` into the search field (`""` ends the search).
    pub fn search(self: &Rc<Self>, text: &str) {
        if self.is_headless() {
            self.requests.borrow_mut().push(format!("search {text}"));
            return;
        }
        if !self.is_open()
            && let Err(error) = self.open(None, None)
        {
            log::warn!("settings: {error}");
            return;
        }
        let window = self.window.borrow().clone();
        if let Some(window) = window {
            window.search(text);
        }
    }

    /// The current page id, `None` while closed.
    pub fn current_page(&self) -> Option<String> {
        self.window
            .borrow()
            .as_ref()
            .map(|window| window.current_page())
    }

    /// DMS's back in the open window; false when closed or nothing went back.
    pub fn back(&self) -> bool {
        self.window
            .borrow()
            .as_ref()
            .is_some_and(|window| window.back())
    }

    /// (id, title, category, available) of the shown pages (the IPC's `pages`).
    pub fn pages(&self) -> Vec<(String, String, String, bool)> {
        let context = self.page_context();
        let pages: Vec<PageSpec> =
            registry::shown_pages(registry::designed_pages(), context.store.model());
        pages
            .iter()
            .map(|page| {
                let available = page.available.is_none_or(|available| {
                    available(&context).get_untracked() == Availability::Available
                });
                (
                    page.id.to_owned(),
                    page.title.to_owned(),
                    page.category.to_owned(),
                    available,
                )
            })
            .collect()
    }

    /// The layout report of the open window (docs/SETTINGS.md section 12.3); `None` while closed or without
    /// `HYPER_SHELL_DEV=1`.
    pub fn layout_report(&self) -> Option<String> {
        if !self.host.dev {
            return None;
        }
        self.window
            .borrow()
            .as_ref()
            .map(|window| window.layout_report())
    }

    /// The compositor helper (`None` headless).
    pub fn compositor(&self) -> Option<Rc<CompositorSync>> {
        self.compositor.clone()
    }

    /// The service hub.
    pub fn services(&self) -> &Rc<Services> {
        &self.services
    }

    /// The requests a headless service got since the last call (the shell's unit tests of its button and IPC).
    pub fn requests(&self) -> Vec<String> {
        std::mem::take(&mut *self.requests.borrow_mut())
    }

    /// Closes the window and stops the helper (the application's end).
    pub fn shutdown(&self) {
        self.close();
        if let Some(compositor) = &self.compositor {
            compositor.stop();
        }
    }

    /// Registers the IPC target `settings` on the application's server (docs/SETTINGS.md section 12.1).
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, crate::IPC_TARGET);
        let weak = Rc::downgrade(self);
        let call = |f: fn(&Rc<SettingsService>, &[IpcValue]) -> IpcValue| {
            let weak = weak.clone();
            move |args: &[IpcValue]| {
                weak.upgrade()
                    .map_or(IpcValue::Void, |service| f(&service, args))
            }
        };
        let s = IpcType::String;
        handler.function(
            "open",
            &[("target", s)],
            s,
            call(|service, args| open_answer(service.open(non_empty(args, 0), None))),
        );
        handler.function(
            "openWithToken",
            &[("target", s), ("token", s)],
            s,
            call(|service, args| open_answer(service.open(non_empty(args, 0), non_empty(args, 1)))),
        );
        handler.function(
            "toggle",
            &[],
            IpcType::Void,
            call(|service, _| {
                service.toggle();
                IpcValue::Void
            }),
        );
        handler.function(
            "close",
            &[],
            IpcType::Void,
            call(|service, _| {
                service.close();
                IpcValue::Void
            }),
        );
        handler.function(
            "search",
            &[("text", s)],
            IpcType::Void,
            call(|service, args| {
                service.search(non_empty(args, 0).unwrap_or_default());
                IpcValue::Void
            }),
        );
        handler.function(
            "current",
            &[],
            s,
            call(|service, _| IpcValue::String(service.current_page().unwrap_or_default())),
        );
        handler.function(
            "back",
            &[],
            IpcType::Bool,
            call(|service, _| IpcValue::Bool(service.back())),
        );
        handler.function(
            "pages",
            &[],
            s,
            call(|service, _| {
                let list: Vec<serde_json::Value> = service
                    .pages()
                    .into_iter()
                    .map(|(id, title, category, available)| {
                        serde_json::json!({
                            "id": id,
                            "title": title,
                            "category": category,
                            "available": available
                        })
                    })
                    .collect();
                IpcValue::String(serde_json::Value::Array(list).to_string())
            }),
        );
        handler.function(
            "layout",
            &[],
            s,
            call(|service, _| IpcValue::String(service.layout_report().unwrap_or_default())),
        );
        handler
    }
}

/// The model of the embedded catalogues and the store on the settings files of the environment, watched on `app`'s
/// loop, with HyperWM's reports and `app`'s dconf client for the proxy password ([`Store::for_app`]); without an App
/// (a headless host) the plain in-memory store.
pub fn store_for(app: Option<&hypertk::App>) -> Rc<Store> {
    let model = Rc::new(SchemaModel::application());
    Rc::new(match app {
        Some(app) => Store::for_app(model, app),
        None => Store::in_memory(model),
    })
}

/// The shell's density (logical pixels per dp) on the focused output, followed: HyperWM's monitor with the shell's
/// `displays` diagonal and `display-size` (docs/SETTINGS.md section 6.2), else the App's first screen, else 1.
fn density(
    store: &Rc<Store>,
    compositor: &Rc<CompositorSync>,
    app: Option<&hypertk::App>,
) -> Memo<f64> {
    let monitors = compositor.monitors();
    let displays = store
        .value(&KeyRef::new("/org/hyperde/shell/displays"))
        .map(|value| value.value());
    let size = store
        .value(&KeyRef::new("/org/hyperde/shell/display-size"))
        .map(|value| value.value());
    let screens = app.map(hypertk::App::screens);
    Memo::new(move || {
        let diagonals = displays
            .as_ref()
            .map(|value| metrics::diagonals_of(&value.get()))
            .unwrap_or_default();
        let display_size = size
            .as_ref()
            .and_then(|value| value.get().as_f64())
            .filter(|size| size.is_finite() && *size > 0.0)
            .unwrap_or(1.0);
        let monitors = monitors.get();
        if let Some(monitor) = metrics::monitor_for(&monitors, None) {
            return metrics::px_per_dp(&metrics::input_for_monitor(
                monitor,
                &diagonals,
                display_size,
            ));
        }
        if let Some(screen) = screens
            .as_ref()
            .and_then(|screens| screens.list().into_iter().next())
        {
            return metrics::px_per_dp(&metrics::input_for_screen(
                &screen.name(),
                f64::from(screen.width()),
                f64::from(screen.height()),
                screen.scale(),
                &diagonals,
                display_size,
            ));
        }
        1.0
    })
}

/// The string argument at `index`, `None` when absent or empty.
fn non_empty(args: &[IpcValue], index: usize) -> Option<&str> {
    match args.get(index) {
        Some(IpcValue::String(text)) if !text.is_empty() => Some(text.as_str()),
        _ => None,
    }
}

/// `open`'s answer: `''` or the error's sentence.
fn open_answer(result: Result<(), OpenError>) -> IpcValue {
    IpcValue::String(
        result
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn a_headless_service_is_inert_and_records_requests() {
        let dir = testing::tmp_dir("settings-service-headless");
        let service = SettingsService::start(Host::headless(&dir));
        assert!(service.is_headless());
        assert!(service.compositor().is_none());
        assert_eq!(service.open(Some("network/wifi"), None), Ok(()));
        service.search("proxy");
        service.toggle();
        service.close();
        assert_eq!(
            service.requests(),
            ["open network/wifi", "search proxy", "toggle", "close"]
        );
        assert!(!service.is_open());
        assert_eq!(service.current_page(), None);
        assert!(!service.back());
        assert_eq!(service.layout_report(), None);
    }

    #[test]
    fn open_errors_read_as_the_ipc_answers() {
        assert_eq!(
            OpenError::UnknownTarget("nope".into()).to_string(),
            "no page or key nope"
        );
        assert_eq!(open_answer(Ok(())), IpcValue::String(String::new()));
    }
}
