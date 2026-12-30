// hyper-shell, no QML counterpart: Quickshell.Services.Notifications' `NotificationServer` and `Notification` as the
// shell's NotificationStore uses them (Modules/Notifications/NotificationStore.qml, NotificationEntry.qml), bound in P2
// to hypertk-svc-system's notification server on the session bus (docs/SHELL.md, "Services").
//
// PORT: the server's capabilities are NotificationStore.qml's (persistence, body, body markup, hyperlinks, actions,
// images; no body images, action icons or inline replies; `imageSupported` is the `icon-static` capability Quickshell
// announces for it); every notification is tracked (`notification.tracked = true`). A notification replaced under its
// id keeps its `NotificationSource` and changes its props, as Quickshell's object does. `keepOnReload` has no
// counterpart (no live reload). hypertk-svc-system lists the default action apart from the others; the adapter puts it
// first in `actions` (where senders put it).
//
// Owner: p2-core.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use hypertk::image::ImageSource;
use hypertk::{App, Prop, Signal};
use hypertk_dbus::Bus;
use hypertk_svc_system::{
    Capabilities, Notification, NotificationEvent, NotificationServer, ServerInfo, ServerOptions,
    ServerState, Subscription, Urgency,
};

/// A notification's picture (`image`): what the `image-data`, `image-path` or `icon_data` hints give.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum NotificationImage {
    #[default]
    None,
    /// A file (`image-path` as a path or `file://` URI).
    Path(PathBuf),
    /// An icon name (`image-path` that is neither).
    IconName(String),
    /// Pixel data, as an image source the toolkit loads (encoded by the adapter).
    Pixels(ImageSource),
}

impl NotificationImage {
    /// The picture of the server's hints.
    fn from_service(image: Option<&hypertk_svc_system::NotificationImage>) -> NotificationImage {
        match image {
            None => NotificationImage::None,
            Some(hypertk_svc_system::NotificationImage::Path(path)) => {
                NotificationImage::Path(path.clone())
            }
            Some(hypertk_svc_system::NotificationImage::IconName(name)) => {
                NotificationImage::IconName(name.clone())
            }
            Some(hypertk_svc_system::NotificationImage::Pixmap(pixmap)) => {
                match crate::services::pixmap_source(pixmap) {
                    Some(source) => NotificationImage::Pixels(source),
                    None => NotificationImage::None,
                }
            }
        }
    }
}

/// One of a notification's actions (`NotificationAction`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationAction {
    /// `identifier` (`default` for the default action).
    pub identifier: String,
    /// `text`.
    pub text: String,
}

/// A notification while it lives (Quickshell's `Notification`).
pub struct NotificationSource {
    /// `id`.
    pub id: u32,
    /// `appName`.
    pub app_name: String,
    /// `appIcon` (a name, a path or a URL; "" for none).
    pub app_icon: String,
    /// `desktopEntry` (the `desktop-entry` hint; "" for none).
    pub desktop_entry: String,
    /// `resident`.
    pub resident: bool,
    /// `transient`.
    pub transient: bool,
    /// `lastGeneration`: restored from an earlier shell (persistence), not new.
    pub last_generation: bool,
    /// `summary`.
    pub summary: Prop<String>,
    /// `body` (markup as the sender gave it; the store renders it).
    pub body: Prop<String>,
    /// `urgency`: 0 low, 1 normal, 2 critical.
    pub urgency: Prop<i32>,
    /// `image`.
    pub image: Prop<NotificationImage>,
    /// `actions`, with the default one, in the sender's order.
    pub actions: Prop<Vec<NotificationAction>>,
    /// `closed`: dismissed, expired or withdrawn by its app; emitted once.
    pub closed: Signal<()>,
    backend: RefCell<Option<Notification>>,
    recorded: RefCell<Vec<String>>,
    /// `closed` was emitted.
    ended: Cell<bool>,
}

impl NotificationSource {
    /// A notification without backend (tests): `invoke`, `dismiss` and `expire` are recorded; tests emit `closed`.
    #[allow(clippy::too_many_arguments)]
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn headless(
        id: u32,
        app_name: &str,
        app_icon: &str,
        desktop_entry: &str,
        summary: &str,
        body: &str,
        urgency: i32,
        transient: bool,
    ) -> Rc<NotificationSource> {
        Rc::new(NotificationSource {
            id,
            app_name: app_name.to_owned(),
            app_icon: app_icon.to_owned(),
            desktop_entry: desktop_entry.to_owned(),
            resident: false,
            transient,
            last_generation: false,
            summary: Prop::new(summary.to_owned()),
            body: Prop::new(body.to_owned()),
            urgency: Prop::new(urgency),
            image: Prop::new(NotificationImage::None),
            actions: Prop::new(Vec::new()),
            closed: Signal::new(),
            backend: RefCell::new(None),
            recorded: RefCell::new(Vec::new()),
            ended: Cell::new(false),
        })
    }

    /// The source of a notification of the server.
    fn from_service(notification: &Notification) -> Rc<NotificationSource> {
        let hints = notification.hints();
        Rc::new(NotificationSource {
            id: notification.id(),
            app_name: notification.app_name(),
            app_icon: notification.app_icon(),
            desktop_entry: hints.desktop_entry.clone().unwrap_or_default(),
            resident: hints.resident,
            transient: hints.transient,
            last_generation: false,
            summary: Prop::new(notification.summary()),
            body: Prop::new(notification.body()),
            urgency: Prop::new(urgency_number(hints.urgency)),
            image: Prop::new(NotificationImage::from_service(hints.image.as_ref())),
            actions: Prop::new(actions_of(notification)),
            closed: Signal::new(),
            backend: RefCell::new(Some(notification.clone())),
            recorded: RefCell::new(Vec::new()),
            ended: Cell::new(false),
        })
    }

    /// A replacement's values (same id, same source).
    fn update(&self, notification: &Notification) {
        let hints = notification.hints();
        hypertk::batch(|| {
            self.summary.set(notification.summary());
            self.body.set(notification.body());
            self.urgency.set(urgency_number(hints.urgency));
            self.image
                .set(NotificationImage::from_service(hints.image.as_ref()));
            self.actions.set(actions_of(notification));
        });
    }

    /// Emits `closed` once.
    fn end(&self) {
        if !self.ended.replace(true) {
            self.closed.emit(());
        }
    }

    /// Records a request of a headless source; the server's notification otherwise.
    fn notification(&self, line: &str) -> Option<Notification> {
        let backend = self.backend.borrow().clone();
        if backend.is_none() {
            self.recorded.borrow_mut().push(line.to_owned());
        }
        backend
    }

    /// `action.invoke()` by identifier (Quickshell dismisses the notification afterwards unless it is resident).
    /// Headless: records `invoke <identifier>`.
    pub fn invoke(&self, identifier: &str) {
        if let Some(notification) = self.notification(&format!("invoke {identifier}")) {
            notification.invoke(identifier, None);
        }
    }

    /// `dismiss()` (closed by the user). Headless: records `dismiss`.
    pub fn dismiss(&self) {
        if let Some(notification) = self.notification("dismiss") {
            notification.dismiss();
        }
    }

    /// `expire()` (closed as timed out). Headless: records `expire`.
    pub fn expire(&self) {
        if let Some(notification) = self.notification("expire") {
            notification.expire();
        }
    }

    /// Headless: the requests made, oldest first (taken).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

/// Quickshell's urgency number.
fn urgency_number(urgency: Urgency) -> i32 {
    match urgency {
        Urgency::Low => 0,
        Urgency::Normal => 1,
        Urgency::Critical => 2,
    }
}

/// The actions with the default one first.
fn actions_of(notification: &Notification) -> Vec<NotificationAction> {
    notification
        .default_action()
        .into_iter()
        .chain(notification.actions())
        .map(|action| NotificationAction {
            identifier: action.key,
            text: action.label,
        })
        .collect()
}

/// The server and the live sources by id.
struct Served {
    #[allow(
        dead_code,
        reason = "held so that the server keeps serving; the tests read it"
    )]
    server: NotificationServer,
    _subscription: Subscription,
    sources: HashMap<u32, Weak<NotificationSource>>,
}

/// The server's options: NotificationStore.qml's capabilities.
pub fn server_options() -> ServerOptions {
    ServerOptions {
        info: ServerInfo {
            name: "hyper-shell".to_owned(),
            vendor: "hyper-shell".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            spec_version: "1.2".to_owned(),
        },
        capabilities: Capabilities {
            body: true,
            body_markup: true,
            body_hyperlinks: true,
            body_images: false,
            actions: true,
            action_icons: false,
            icon_static: true,
            icon_multi: false,
            persistence: true,
            sound: false,
            extra: Vec::new(),
        },
        allow_replacement: false,
        replace_existing: false,
    }
}

/// The session's notification server (`NotificationServer { onNotification }`).
pub struct Notifications {
    /// The server owns `org.freedesktop.Notifications`.
    pub serving: Prop<bool>,
    /// `onNotification`: a new notification (a replacement under a live id changes that source instead).
    pub arrived: Signal<Rc<NotificationSource>>,
    backend: RefCell<Option<Served>>,
}

impl Notifications {
    /// Serves `org.freedesktop.Notifications` on the session bus (another server owning the name: logged,
    /// `notifications: another notification server is running`, and the shell goes on without).
    pub fn serve(app: &App) -> Rc<Notifications> {
        let notifications = Notifications::headless();
        let weak = Rc::downgrade(&notifications);
        app.event_loop()
            .spawn_local(async move {
                let bus = match Bus::session().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        log::warn!("notifications: the session bus: {error}");
                        return;
                    }
                };
                Notifications::start(weak, &bus).await;
            })
            .detach();
        notifications
    }

    /// Starts the server on `bus` for the adapter behind `weak` (tests: a private bus).
    pub async fn start(weak: Weak<Notifications>, bus: &Bus) {
        match NotificationServer::start(bus, server_options()).await {
            Ok(server) => {
                if let Some(notifications) = weak.upgrade() {
                    Notifications::bind(&notifications, server);
                }
            }
            Err(error) => log::warn!("notifications: {error}"),
        }
    }

    /// Without backend: tests emit `arrived` themselves.
    pub fn headless() -> Rc<Notifications> {
        Rc::new(Notifications {
            serving: Prop::new(false),
            arrived: Signal::new(),
            backend: RefCell::new(None),
        })
    }

    /// Follows a started server.
    fn bind(this: &Rc<Notifications>, server: NotificationServer) {
        let weak = Rc::downgrade(this);
        let subscription = server.subscribe(move |event| {
            if let Some(notifications) = weak.upgrade() {
                notifications.handle(event);
            }
        });
        let state = server.state();
        *this.backend.borrow_mut() = Some(Served {
            server,
            _subscription: subscription,
            sources: HashMap::new(),
        });
        this.show_state(state);
    }

    fn show_state(&self, state: ServerState) {
        if state == ServerState::Waiting {
            log::warn!("notifications: another notification server is running");
        }
        self.serving.set(state == ServerState::Active);
    }

    /// One event of the server.
    fn handle(&self, event: &NotificationEvent) {
        match event {
            NotificationEvent::Added(notification) => self.arrive(notification),
            NotificationEvent::Replaced(notification) => {
                let source = self.source(notification.id());
                match source {
                    Some(source) => source.update(notification),
                    None => self.arrive(notification),
                }
            }
            NotificationEvent::Closed(notification, _reason) => {
                let source = self
                    .backend
                    .borrow_mut()
                    .as_mut()
                    .and_then(|served| served.sources.remove(&notification.id()))
                    .and_then(|weak| weak.upgrade());
                if let Some(source) = source {
                    source.end();
                }
            }
            NotificationEvent::State(state) => self.show_state(*state),
        }
    }

    fn source(&self, id: u32) -> Option<Rc<NotificationSource>> {
        self.backend
            .borrow()
            .as_ref()
            .and_then(|served| served.sources.get(&id))
            .and_then(Weak::upgrade)
    }

    /// A new notification: a source kept by id, `arrived` emitted.
    fn arrive(&self, notification: &Notification) {
        let source = NotificationSource::from_service(notification);
        if let Some(served) = self.backend.borrow_mut().as_mut() {
            served.sources.retain(|_, weak| weak.strong_count() > 0);
            served.sources.insert(source.id, Rc::downgrade(&source));
        }
        self.arrived.emit(source);
    }

    /// The server's notifications still open (tests).
    #[cfg(test)]
    pub(crate) fn open_ids(&self) -> Vec<u32> {
        self.backend
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |served| {
                served
                    .server
                    .notifications()
                    .iter()
                    .map(Notification::id)
                    .collect()
            })
    }
}

#[cfg(test)]
mod tests;

/// The bus name and path of the notification server (the shell's own, once `serving`).
const NOTIFICATIONS_NAME: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";

/// Posts a warning of the shell itself (application `hyper-shell`, icon `dialog-warning`) once the shell's own server
/// owns `org.freedesktop.Notifications` (at once when it already does): what the shell tells the user about its own
/// files, such as a failing `hyper-shell.lua` or a corrupt state file. A failure to post is logged.
pub fn post_own_warning(notifications: &Notifications, summary: String, body: String) {
    let pending = Rc::new(RefCell::new(Some((summary, body))));
    let send = move |serving: &bool| {
        if *serving && let Some((summary, body)) = pending.borrow_mut().take() {
            send_own_warning(summary, body);
        }
    };
    if notifications.serving.get_untracked() {
        send(&true);
    } else {
        notifications.serving.on_change(send).detach();
    }
}

/// `Notify` on the session bus.
fn send_own_warning(summary: String, body: String) {
    hypertk::core::spawn_local(async move {
        let bus = match Bus::session().await {
            Ok(bus) => bus,
            Err(error) => {
                log::warn!("notifications: '{summary}' was not posted: {error}");
                return;
            }
        };
        let hints: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
        let result = bus
            .call(
                NOTIFICATIONS_NAME,
                NOTIFICATIONS_PATH,
                NOTIFICATIONS_NAME,
                "Notify",
                &(
                    "hyper-shell",
                    0u32,
                    "dialog-warning",
                    summary.as_str(),
                    body.as_str(),
                    Vec::<&str>::new(),
                    hints,
                    -1i32,
                ),
            )
            .await;
        if let Err(error) = result {
            log::warn!("notifications: '{summary}' was not posted: {error}");
        }
    })
    .detach();
}
