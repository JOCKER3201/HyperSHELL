// hyper-shell, no QML counterpart: which text field has the focus in another application, from the accessibility bus
// (the runtime's `AccessibleFocus` of Quickshell.Services.AtSpi that HyperDE's dux-qt-runtime patch adds, as
// Modules/Keyboard/AtSpiBridge.qml reads it: Xwayland apps, and any app that reports there), bound to hypertk-a11y's
// AT-SPI focus client (docs/SHELL-P4.md, "Service adapters").
//
// Tracking runs only while `enabled` (tablet mode). An object is named by its bus name and path (`sender`,
// `object_path`); `role` is the QML runtime's role name ("entry", "passwordText", "terminal", "text", "documentText",
// "paragraph", "spinButton", ...: hypertk-a11y's `FocusRole::as_str`), as `content_type::from_accessible` takes it.
//
// Bound to hypertk-a11y's `FocusTracker` (`FocusOptions::default()`: accessibility turned on, this process ignored) on
// the session bus, made the first time `enabled` turns true (the keyboard's bridge binds it to tablet mode), so that a
// shell outside tablet mode never touches the accessibility bus. `available` is the tracker's `Available` status (the
// QML runtime's: registered for the focus events), `present` that a backend exists (as the input method adapter's: the
// runtime has the type, which the keyboard's "no AT-SPI focus tracking" line reads); `FocusChanged`, `CaretMoved` and
// `FocusLost` set the props from the tracker's focused object and then emit `focus_changed`, `caret_moved` and
// `focus_lost`.
//
// Owner: shell-core (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hypertk::core::EventLoop;
use hypertk::{App, Prop, Signal, Subscription};
use hypertk_a11y::{FocusEvent, FocusOptions, FocusTracker, TrackerStatus};
use hypertk_dbus::Bus;

/// The tracker with the subscription that hands its events to the adapter.
struct Tracking {
    tracker: FocusTracker,
    _events: hypertk::core::Subscription,
}

/// The tracker's state in the service backend.
enum TrackerSlot {
    /// Not asked for yet (`enabled` never turned true).
    Unmade,
    /// Waiting for the session bus.
    Connecting,
    /// Made.
    Made(Tracking),
    /// The session bus could not be reached (logged).
    Failed,
}

/// What the adapter is bound to.
enum Backend {
    /// hypertk-a11y on the session bus.
    Service {
        event_loop: EventLoop,
        tracker: RefCell<TrackerSlot>,
        /// `enabled` → `set_enabled`.
        _enabled: RefCell<Option<Subscription>>,
    },
    /// Tests: the focus fed by the test.
    Headless,
}

/// The accessibility bus's focus.
pub struct AccessibleFocus {
    /// A backend exists: the runtime has AT-SPI focus tracking (the QML runtime's `AccessibleFocus` type), whether or
    /// not the accessibility bus answers yet (`available`).
    pub present: Prop<bool>,
    /// `available`: the accessibility bus answers.
    pub available: Prop<bool>,
    /// `enabled`: tracking runs (the event subscriptions are registered).
    pub enabled: Prop<bool>,
    /// `editableFocused`: the focused object is an editable text.
    pub editable_focused: Prop<bool>,
    /// `role`: the focused object's role name.
    pub role: Prop<String>,
    /// `password`: a password text (role or state).
    pub password: Prop<bool>,
    /// `multiline`: the object has AT-SPI's multi-line state.
    pub multiline: Prop<bool>,
    /// `sender`: the focused object's bus name.
    pub sender: Prop<String>,
    /// `objectPath`: the focused object's path.
    pub object_path: Prop<String>,
    /// `focusChanged`: another object took the focus (`object:state-changed:focused` true).
    pub focus_changed: Signal<()>,
    /// `caretMoved`: the focused text's caret moved (`object:text-caret-moved`).
    pub caret_moved: Signal<()>,
    /// `focusLost`: the focused object lost the focus.
    pub focus_lost: Signal<()>,
    backend: Backend,
    /// The adapter itself, for the tracker's subscription.
    this: Weak<AccessibleFocus>,
}

impl AccessibleFocus {
    /// The adapter on the session's accessibility bus.
    pub fn connect(app: &App) -> Rc<AccessibleFocus> {
        let adapter = AccessibleFocus::with_backend(
            Backend::Service {
                event_loop: app.event_loop(),
                tracker: RefCell::new(TrackerSlot::Unmade),
                _enabled: RefCell::new(None),
            },
            false,
        );
        if let Backend::Service { _enabled, .. } = &adapter.backend {
            let weak = Rc::downgrade(&adapter);
            *_enabled.borrow_mut() = Some(adapter.enabled.on_change(move |enabled| {
                if let Some(adapter) = weak.upgrade() {
                    adapter.apply_enabled(*enabled);
                }
            }));
        }
        adapter
    }

    /// `enabled` changed: the tracker is made on the first `true` (once the session bus is reached), then follows it.
    fn apply_enabled(&self, enabled: bool) {
        let Backend::Service {
            event_loop,
            tracker,
            ..
        } = &self.backend
        else {
            return;
        };
        let mut slot = tracker.borrow_mut();
        match &*slot {
            TrackerSlot::Made(tracking) => {
                let tracker = tracking.tracker.clone();
                drop(slot);
                tracker.set_enabled(enabled);
            }
            TrackerSlot::Unmade if enabled => {
                *slot = TrackerSlot::Connecting;
                drop(slot);
                let weak = self.this.clone();
                event_loop
                    .spawn_local(async move {
                        let bus = Bus::session().await;
                        if let Some(adapter) = weak.upgrade() {
                            adapter.start(bus);
                        }
                    })
                    .detach();
            }
            _ => {}
        }
    }

    /// The session bus reached (or not): the tracker, enabled as `enabled` says now.
    fn start(&self, bus: Result<Bus, hypertk_dbus::Error>) {
        self.start_with(bus, FocusOptions::default());
    }

    /// [`AccessibleFocus::start`] with the tracker's options (tests follow objects of their own process).
    fn start_with(&self, bus: Result<Bus, hypertk_dbus::Error>, options: FocusOptions) {
        let Backend::Service {
            event_loop,
            tracker,
            ..
        } = &self.backend
        else {
            return;
        };
        let bus = match bus {
            Ok(bus) => bus,
            Err(error) => {
                log::warn!("accessible focus: the session bus: {error}");
                *tracker.borrow_mut() = TrackerSlot::Failed;
                return;
            }
        };
        let focus_tracker = FocusTracker::new(event_loop, &bus, options);
        let events = {
            let weak = self.this.clone();
            focus_tracker.subscribe(move |event| {
                if let Some(adapter) = weak.upgrade() {
                    adapter.on_event(event);
                }
            })
        };
        *tracker.borrow_mut() = TrackerSlot::Made(Tracking {
            tracker: focus_tracker.clone(),
            _events: events,
        });
        focus_tracker.set_enabled(self.enabled.get_untracked());
    }

    /// The tracker's focused object.
    fn tracker(&self) -> Option<FocusTracker> {
        match &self.backend {
            Backend::Service { tracker, .. } => match &*tracker.borrow() {
                TrackerSlot::Made(tracking) => Some(tracking.tracker.clone()),
                _ => None,
            },
            Backend::Headless => None,
        }
    }

    /// The focused object's properties into the props (none: cleared).
    fn apply_focus(&self) {
        let focus = self.tracker().and_then(|tracker| tracker.focus());
        hypertk::batch(|| match focus {
            Some(focus) => {
                self.sender.set(focus.sender);
                self.object_path.set(focus.path);
                self.role.set(focus.role.as_str().to_owned());
                self.editable_focused.set(focus.editable);
                self.password.set(focus.password);
                self.multiline.set(focus.multiline);
            }
            None => {
                self.editable_focused.set(false);
                self.password.set(false);
                self.multiline.set(false);
                self.role.set(String::new());
                self.sender.set(String::new());
                self.object_path.set(String::new());
            }
        });
    }

    /// An event of the tracker.
    fn on_event(&self, event: &FocusEvent) {
        match event {
            FocusEvent::Status(status) => self.available.set(*status == TrackerStatus::Available),
            FocusEvent::FocusChanged => {
                self.apply_focus();
                self.focus_changed.emit(());
            }
            FocusEvent::CaretMoved => self.caret_moved.emit(()),
            FocusEvent::FocusLost => {
                self.apply_focus();
                self.focus_lost.emit(());
            }
        }
    }

    /// Without a bus, for tests: available; the focus fed with `feed_focus`, `feed_caret_moved`, `feed_focus_lost`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn headless() -> Rc<AccessibleFocus> {
        AccessibleFocus::with_backend(Backend::Headless, true)
    }

    fn with_backend(backend: Backend, available: bool) -> Rc<AccessibleFocus> {
        Rc::new_cyclic(|this| AccessibleFocus {
            present: Prop::new(true),
            available: Prop::new(available),
            enabled: Prop::new(false),
            editable_focused: Prop::new(false),
            role: Prop::new(String::new()),
            password: Prop::new(false),
            multiline: Prop::new(false),
            sender: Prop::new(String::new()),
            object_path: Prop::new(String::new()),
            focus_changed: Signal::new(),
            caret_moved: Signal::new(),
            focus_lost: Signal::new(),
            backend,
            this: this.clone(),
        })
    }

    /// Headless: an object takes the focus (its properties set, then `focus_changed`).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_focus(
        &self,
        sender: &str,
        object_path: &str,
        role: &str,
        editable: bool,
        password: bool,
        multiline: bool,
    ) {
        self.sender.set(sender.to_owned());
        self.object_path.set(object_path.to_owned());
        self.role.set(role.to_owned());
        self.editable_focused.set(editable);
        self.password.set(password);
        self.multiline.set(multiline);
        self.focus_changed.emit(());
    }

    /// Headless: the focused text's caret moved.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_caret_moved(&self) {
        self.caret_moved.emit(());
    }

    /// Headless: the focused object lost the focus (`editable_focused` false, then `focus_lost`).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_focus_lost(&self) {
        self.editable_focused.set(false);
        self.focus_lost.emit(());
    }
}

#[cfg(test)]
mod tests;
