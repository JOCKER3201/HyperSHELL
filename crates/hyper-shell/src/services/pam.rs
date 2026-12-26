// hyper-shell, no QML counterpart: the PAM conversation the lock screen's authenticator runs (Quickshell's
// `PamContext` as Modules/Lock/PamAuthenticator.qml uses it: `configDirectory`, `config`, `start()`, `respond()`,
// `abort()`, `active`, `responseRequired`, `pamMessage(message, messageIsError, responseRequired)`,
// `completed(result)`), bound to hypertk-svc-pam (docs/SHELL-P4.md, "Service adapters").
//
// The conversation is for the effective user; libpam is the system's (`libpam.so.0`) or, with `HYPER_SHELL_LIBPAM`
// set, the library at that path (the tests' fake libpam): a path that cannot be opened makes the adapter unavailable
// (every `start` fails, logged once) and never falls back to the system's libpam. Answers travel as `Secret`s and are
// never logged or recorded.
//
// Bound to `hypertk_svc_pam::{Library, Conversation}`: the library is opened at the first `start` (once; a failure is
// logged once and every later `start` fails), a `Conversation` per `start` with `Request { service, user, config
// directory }` and every other option off (the QML lock only authenticates). PAM's messages become `message`
// (`is_error` for error messages, `response_required` for prompts), the outcome `completed` (`Success`, `Failed` for a
// wrong answer, `MaxTries`, everything else `Error`); `abort` cancels without `completed`.
//
// Owner: shell-core (docs/SHELL-P4.md).

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use hypertk::core::EventLoop;
use hypertk::{Prop, Signal};
// hypertk-svc-pam re-exports hypertk-dbus's `Secret`: the type its conversations take.
use hypertk_svc_pam::{Conversation, Event, Library, Outcome, Request, Secret, Subscription};

use crate::context::DevHooks;

/// A message of the conversation (`pamMessage(message, messageIsError, responseRequired)`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PamMessage {
    /// The module's text ("Password: ", "Authentication token is too old", ...).
    pub text: String,
    /// An error message (PAM_ERROR_MSG).
    pub is_error: bool,
    /// A prompt that waits for `respond` (PAM_PROMPT_ECHO_OFF, PAM_PROMPT_ECHO_ON).
    pub response_required: bool,
}

/// How the conversation ended (`PamResult`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PamOutcome {
    /// `PamResult.Success`: PAM accepted the answers.
    Success,
    /// `PamResult.Failed`: PAM_AUTH_ERR (a wrong password).
    Failed,
    /// `PamResult.MaxTries`: PAM_MAXTRIES.
    MaxTries,
    /// Any other end (`PamResult.Error`): the check could not run (no libpam, PAM_SYSTEM_ERR, a conversation error,
    /// another user than the requested one).
    Error,
}

/// What a conversation is started with (`configDirectory`, `config`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PamStart {
    /// The directory holding the service's file (`pam_start_confdir`).
    pub config_directory: PathBuf,
    /// The service's name ("hyper-shell").
    pub service: String,
}

/// The conversation that runs, with the subscription that hands its events to the adapter.
struct Running {
    conversation: Conversation,
    _events: Subscription,
}

/// What the adapter is bound to.
enum Backend {
    /// libpam through hypertk-svc-pam.
    Service {
        /// `HYPER_SHELL_LIBPAM`; `None`: the system's libpam.
        path: Option<PathBuf>,
        /// The library, opened at the first `start`; the error text when it does not open (logged once).
        library: OnceCell<Result<Library, String>>,
        /// The conversation of the current attempt.
        running: RefCell<Option<Running>>,
    },
    /// Tests: calls are recorded, PAM's messages and outcomes are fed by the test.
    Headless {
        recorded: RefCell<Vec<String>>,
        responses: RefCell<Vec<Secret>>,
    },
}

/// The PAM conversation of the lock screen (one at a time).
pub struct Pam {
    /// `active`: a conversation runs.
    pub active: Prop<bool>,
    /// `responseRequired`: PAM waits for an answer.
    pub response_required: Prop<bool>,
    /// `pamMessage`: after every message, also two prompts in a row.
    pub message: Signal<PamMessage>,
    /// `completed(result)`: once per conversation, after which `active` is false.
    pub completed: Signal<PamOutcome>,
    backend: Backend,
    /// The adapter itself, for the conversations' subscriptions.
    this: Weak<Pam>,
}

impl Pam {
    /// The adapter on the system's libpam, or on `hooks.libpam` (`HYPER_SHELL_LIBPAM`).
    pub fn connect(hooks: &DevHooks) -> Rc<Pam> {
        Pam::with_backend(Backend::Service {
            path: hooks.libpam.clone(),
            library: OnceCell::new(),
            running: RefCell::new(None),
        })
    }

    /// Without PAM, for tests: `start` succeeds (unless `fail_next_start`), calls are recorded (`recorded`), answers
    /// kept for `take_responses`, PAM's side fed with `feed_message` and `feed_completed`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn headless() -> Rc<Pam> {
        Pam::with_backend(Backend::Headless {
            recorded: RefCell::new(Vec::new()),
            responses: RefCell::new(Vec::new()),
        })
    }

    fn with_backend(backend: Backend) -> Rc<Pam> {
        Rc::new_cyclic(|this| Pam {
            active: Prop::new(false),
            response_required: Prop::new(false),
            message: Signal::new(),
            completed: Signal::new(),
            backend,
            this: this.clone(),
        })
    }

    /// `start()`: a conversation for the effective user with `start`'s service; false when it cannot start (no
    /// libpam, a conversation already running is aborted first as `PamAuthenticator.start` does before calling this).
    pub fn start(&self, start: &PamStart) -> bool {
        match &self.backend {
            Backend::Service {
                path,
                library,
                running,
            } => {
                // A conversation that still runs is cancelled without an outcome (as `abort`).
                self.abort();
                let library = library.get_or_init(|| open_library(path.as_deref()));
                let Ok(library) = library else {
                    return false;
                };
                let Some(event_loop) = EventLoop::current() else {
                    log::warn!("pam: no event loop to run a conversation on");
                    return false;
                };
                let Some(user) = effective_user() else {
                    log::warn!("pam: the effective user has no name in the user database");
                    return false;
                };
                let mut request = Request::new(start.service.clone(), user);
                request.config_directory = Some(start.config_directory.clone());
                let conversation = match Conversation::start(&event_loop, library, request) {
                    Ok(conversation) => conversation,
                    Err(error) => {
                        log::warn!(
                            "pam: the conversation of {} cannot start: {error}",
                            start.service
                        );
                        return false;
                    }
                };
                let events = {
                    let this = self.this.clone();
                    conversation.subscribe(move |event| {
                        if let Some(pam) = this.upgrade() {
                            pam.on_event(event);
                        }
                    })
                };
                *running.borrow_mut() = Some(Running {
                    conversation,
                    _events: events,
                });
                self.response_required.set(false);
                self.active.set(true);
                true
            }
            Backend::Headless { recorded, .. } => {
                recorded.borrow_mut().push(format!(
                    "start {} {}",
                    start.config_directory.display(),
                    start.service
                ));
                self.active.set(true);
                true
            }
        }
    }

    /// `respond(text)`: the answer to the prompt that waits; dropped when none waits.
    pub fn respond(&self, answer: Secret) {
        match &self.backend {
            Backend::Service { running, .. } => {
                let conversation = running
                    .borrow()
                    .as_ref()
                    .map(|running| running.conversation.clone());
                // Without a waiting prompt the answer is dropped (and wiped).
                if let Some(conversation) = conversation
                    && let Err(error) = conversation.respond(answer)
                {
                    log::debug!("pam: an answer was not taken: {error}");
                }
                self.response_required.set(false);
            }
            Backend::Headless {
                recorded,
                responses,
            } => {
                recorded.borrow_mut().push("respond".to_owned());
                responses.borrow_mut().push(answer);
                self.response_required.set(false);
            }
        }
    }

    /// `abort()`: ends a running conversation without an outcome (Quickshell emits no `completed` for an abort).
    pub fn abort(&self) {
        match &self.backend {
            Backend::Service { running, .. } => {
                let taken = running.borrow_mut().take();
                if let Some(Running {
                    conversation,
                    _events,
                }) = taken
                {
                    // The subscription goes first: the cancel's `Finished(Cancelled)` reaches nobody.
                    drop(_events);
                    conversation.cancel();
                }
            }
            Backend::Headless { recorded, .. } => {
                recorded.borrow_mut().push("abort".to_owned());
            }
        }
        self.response_required.set(false);
        self.active.set(false);
    }

    /// A conversation's event: a message, or its end.
    fn on_event(&self, event: &Event) {
        match event {
            Event::Message(message) => {
                let message = PamMessage {
                    text: message.text.clone(),
                    is_error: message.is_error(),
                    response_required: message.needs_answer(),
                };
                self.response_required.set(message.response_required);
                self.message.emit(message);
            }
            Event::Finished(outcome) => {
                if let Backend::Service { running, .. } = &self.backend {
                    // Dropped after the borrow ends: the conversation is over, dropping it cancels nothing.
                    let finished = running.borrow_mut().take();
                    drop(finished);
                }
                self.response_required.set(false);
                self.active.set(false);
                self.completed.emit(outcome_of(outcome));
            }
        }
    }

    /// Headless: what was called, in order: `start <dir> <service>`, `respond` (never the answer), `abort`.
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn recorded(&self) -> Vec<String> {
        match &self.backend {
            Backend::Headless { recorded, .. } => recorded.borrow().clone(),
            Backend::Service { .. } => Vec::new(),
        }
    }

    /// Headless: the answers given so far (taken out).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn take_responses(&self) -> Vec<Secret> {
        match &self.backend {
            Backend::Headless { responses, .. } => std::mem::take(&mut *responses.borrow_mut()),
            Backend::Service { .. } => Vec::new(),
        }
    }

    /// Headless: PAM says something (sets `response_required`, emits `message`).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_message(&self, message: PamMessage) {
        self.response_required.set(message.response_required);
        self.message.emit(message);
    }

    /// Headless: the conversation ends (`active` false, then `completed`).
    #[allow(dead_code, reason = "headless adapters serve the tests")]
    pub fn feed_completed(&self, outcome: PamOutcome) {
        self.response_required.set(false);
        self.active.set(false);
        self.completed.emit(outcome);
    }
}

/// `Library::open(path)`, else the system's libpam; the failure is logged once (here) and kept as text. A path that
/// does not open never falls back to the system's libpam.
fn open_library(path: Option<&std::path::Path>) -> Result<Library, String> {
    let opened = match path {
        Some(path) => Library::open(path),
        None => Library::open_system(),
    };
    opened.map_err(|error| {
        log::warn!("pam: libpam cannot be opened: {error}");
        error.to_string()
    })
}

/// The effective user's name (`getpwuid_r` of `geteuid`, through hypertk-svc-polkit's user database lookup).
fn effective_user() -> Option<String> {
    let uid = rustix::process::geteuid().as_raw();
    let value = hypertk_dbus::zvariant::Value::from(uid)
        .try_into_owned()
        .ok()?;
    let details = BTreeMap::from([("uid".to_owned(), value)]);
    hypertk_svc_polkit::Identity::from_dbus("unix-user", &details)
        .user_name()
        .map(str::to_owned)
}

/// `PamAuthenticator.qml`'s reading of `PamResult`: success, a wrong answer, too many tries, everything else an error.
fn outcome_of(outcome: &Outcome) -> PamOutcome {
    match outcome {
        Outcome::Success => PamOutcome::Success,
        Outcome::Failed => PamOutcome::Failed,
        Outcome::MaxTries => PamOutcome::MaxTries,
        _ => PamOutcome::Error,
    }
}

#[cfg(test)]
mod tests;
