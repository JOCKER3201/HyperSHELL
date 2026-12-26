// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/PamAuthenticator.qml
// See LICENSES/Apache-2.0.txt.
//
// The authenticator behind AuthController: a PAM conversation for the current user, with the service chosen by
// pam_service. It hands on what PAM says and how the conversation ended, and never looks at or logs the password.
//
// PORT: `PamContext` is the shell's PAM adapter (`services::pam::Pam`, bound to hypertk-svc-pam); `onPamMessage` and
// `onCompleted` are its `message` and `completed` signals; the `FileView`s of the administrator's and the vendor's
// service are `Path::is_file` checks made once in `new` (a `FileView` without `watchChanges` loads once); the shell's
// own service directory (`Qt.resolvedUrl("pam")`) is `<data dir>/pam` (`core::fonts::data_dir`), which holds
// `data/pam/hyper-shell`. With `HYPER_SHELL_PAM_DIR` set (`DevHooks::pam_dir`, the tests' fake libpam's scripts) the
// service is that directory's and nothing else is looked at.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use hyper_shell_logic::lock::auth_flow::AuthResult;
use hyper_shell_logic::lock::pam_service::{self, Choice};
use hypertk::{Memo, Prop, Signal, Subscription};
use hypertk_dbus::Secret;

use crate::context::Shell;
use crate::lock::auth_controller::{Authenticator, Prompt};
use crate::services::pam::{Pam, PamOutcome, PamStart};

/// The PAM authenticator (`PamAuthenticator.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct PamAuthenticator {
    /// `service`: `pam_service::choose(admin file exists, vendor file exists, <data dir>/pam)`, or `HYPER_SHELL_PAM_DIR`
    /// with `pam_service::SERVICE`.
    pub service: Memo<Choice>,
    /// `active`: a conversation runs.
    pub active: Memo<bool>,
    /// The adapter (`shell.services.pam`).
    pub pam: Rc<Pam>,
    prompted: Signal<Prompt>,
    finished: Signal<AuthResult>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// `service` for the dev hook's directory (`HYPER_SHELL_PAM_DIR`), the data directory and a test of whether a file
/// exists (`FileView.loaded`).
pub(crate) fn service_choice(
    pam_dir: Option<&Path>,
    data_dir: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
) -> Choice {
    if let Some(dir) = pam_dir {
        return Choice {
            directory: dir.display().to_string(),
            service: pam_service::SERVICE.to_owned(),
        };
    }
    let file = |directory: &str| PathBuf::from(directory).join(pam_service::SERVICE);
    let bundled = data_dir.map_or_else(String::new, |dir| dir.join("pam").display().to_string());
    pam_service::choose(
        exists(&file(pam_service::ADMIN_DIRECTORY)),
        exists(&file(pam_service::VENDOR_DIRECTORY)),
        &bundled,
    )
}

impl PamAuthenticator {
    /// The authenticator on the shell's PAM adapter.
    pub fn new(shell: &Shell) -> Rc<PamAuthenticator> {
        let pam = shell.services.pam.clone();
        let data_dir = crate::core::fonts::data_dir(shell.hooks.data_dir.as_deref());
        let choice = service_choice(
            shell.hooks.pam_dir.as_deref(),
            data_dir.as_deref(),
            Path::is_file,
        );
        let authenticator = Rc::new(PamAuthenticator {
            service: Prop::new(choice).read_only(),
            active: pam.active.read_only(),
            pam: pam.clone(),
            prompted: Signal::new(),
            finished: Signal::new(),
            subscriptions: RefCell::new(Vec::new()),
        });
        let mut subscriptions = Vec::new();
        {
            // pamMessage comes after every message, also two prompts in a row, which responseRequiredChanged would miss.
            let prompted = authenticator.prompted.clone();
            subscriptions.push(pam.message.connect(move |message| {
                prompted.emit(Prompt {
                    text: message.text.clone(),
                    is_error: message.is_error,
                    response_required: message.response_required,
                });
            }));
        }
        {
            let finished = authenticator.finished.clone();
            subscriptions.push(
                pam.completed
                    .connect(move |&outcome| finished.emit(result_of(outcome))),
            );
        }
        *authenticator.subscriptions.borrow_mut() = subscriptions;
        authenticator
    }
}

/// `PamResult` to auth_flow's result: Success → SUCCESS, Failed → WRONG, MaxTries → MAX_TRIES, anything else →
/// BROKEN.
pub fn result_of(outcome: PamOutcome) -> AuthResult {
    match outcome {
        PamOutcome::Success => AuthResult::Success,
        PamOutcome::Failed => AuthResult::Wrong,
        PamOutcome::MaxTries => AuthResult::MaxTries,
        PamOutcome::Error => AuthResult::Broken,
    }
}

impl Authenticator for PamAuthenticator {
    /// `start()`: aborts a running conversation, then starts one with `service`'s directory and name.
    fn start(&self) -> bool {
        if self.pam.active.get_untracked() {
            self.pam.abort();
        }
        let service = self.service.get_untracked();
        self.pam.start(&PamStart {
            config_directory: PathBuf::from(service.directory),
            service: service.service,
        })
    }

    /// `respond(text)`: only while active and PAM waits for an answer.
    fn respond(&self, answer: Secret) {
        if self.pam.active.get_untracked() && self.pam.response_required.get_untracked() {
            self.pam.respond(answer);
        }
    }

    /// `abort()`.
    fn abort(&self) {
        self.pam.abort();
    }

    fn prompted(&self) -> Signal<Prompt> {
        self.prompted.clone()
    }

    fn finished(&self) -> Signal<AuthResult> {
        self.finished.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};
    use crate::services::pam::PamMessage;

    fn shell(hooks: DevHooks) -> Shell {
        ShellContext::headless(HeadlessOptions {
            hooks,
            ..HeadlessOptions::default()
        })
    }

    #[test]
    fn the_service_follows_pam_service_and_the_dev_hook() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let choice = |directory: &str| Choice {
            directory: directory.to_owned(),
            service: "hyper-shell".to_owned(),
        };
        // The administrator's service first, then the vendor's, then the shell's own (data/pam/hyper-shell).
        assert_eq!(
            service_choice(None, Some(&data), |_| true),
            choice("/etc/pam.d")
        );
        assert_eq!(
            service_choice(None, Some(&data), |path| path.starts_with("/usr/lib/pam.d")),
            choice("/usr/lib/pam.d")
        );
        let bundled = service_choice(None, Some(&data), |_| false);
        assert_eq!(bundled, choice(&data.join("pam").display().to_string()));
        assert!(
            Path::new(&bundled.directory).join("hyper-shell").is_file(),
            "the data directory holds the shell's own service"
        );
        // The files asked about are the service's in both directories.
        let asked = RefCell::new(Vec::new());
        service_choice(None, Some(&data), |path| {
            asked.borrow_mut().push(path.to_owned());
            false
        });
        assert_eq!(
            *asked.borrow(),
            [
                PathBuf::from("/etc/pam.d/hyper-shell"),
                PathBuf::from("/usr/lib/pam.d/hyper-shell")
            ]
        );
        // HYPER_SHELL_PAM_DIR: that directory, and nothing is looked at.
        let scripts = crate::lock::lock::testing::test_dir("pam-scripts");
        let looked = RefCell::new(0);
        assert_eq!(
            service_choice(Some(&scripts), Some(&data), |_| {
                *looked.borrow_mut() += 1;
                true
            }),
            choice(&scripts.display().to_string())
        );
        assert_eq!(*looked.borrow(), 0);
    }

    #[test]
    fn new_reads_the_hooks() {
        let scripts = crate::lock::lock::testing::test_dir("pam-scripts");
        let authenticator = PamAuthenticator::new(&shell(DevHooks {
            pam_dir: Some(scripts.clone()),
            ..DevHooks::default()
        }));
        assert_eq!(
            authenticator.service.get(),
            Choice {
                directory: scripts.display().to_string(),
                service: "hyper-shell".to_owned(),
            }
        );
    }

    #[test]
    fn start_aborts_first_and_respond_only_when_pam_waits() {
        let scripts = crate::lock::lock::testing::test_dir("pam-scripts");
        let shell = shell(DevHooks {
            pam_dir: Some(scripts.clone()),
            ..DevHooks::default()
        });
        let authenticator = PamAuthenticator::new(&shell);
        let pam = shell.services.pam.clone();
        // Nothing waits: the answer is dropped.
        authenticator.respond(Secret::copy_from("right-made-up"));
        assert!(pam.recorded().is_empty());
        assert!(authenticator.start());
        assert!(authenticator.active.get());
        let start = format!("start {} hyper-shell", scripts.display());
        assert_eq!(pam.recorded(), std::slice::from_ref(&start));
        // Active, but no prompt yet: dropped.
        authenticator.respond(Secret::copy_from("right-made-up"));
        assert_eq!(pam.recorded(), std::slice::from_ref(&start));
        pam.feed_message(PamMessage {
            text: "Password: ".into(),
            is_error: false,
            response_required: true,
        });
        authenticator.respond(Secret::copy_from("right-made-up"));
        assert_eq!(pam.recorded(), [start.clone(), "respond".to_owned()]);
        assert_eq!(pam.take_responses().len(), 1);
        // A start while one runs aborts it first.
        assert!(authenticator.start());
        assert_eq!(
            pam.recorded(),
            [
                start.clone(),
                "respond".to_owned(),
                "abort".to_owned(),
                start.clone()
            ]
        );
        authenticator.abort();
        assert!(!authenticator.active.get());
        assert_eq!(pam.recorded().last().map(String::as_str), Some("abort"));
        // Not active: no abort before the start.
        assert!(authenticator.start());
        assert_eq!(pam.recorded().last(), Some(&start));
        assert_eq!(pam.recorded().len(), 6);
    }

    #[test]
    fn messages_and_outcomes_are_handed_on() {
        let shell = shell(DevHooks::default());
        let authenticator = PamAuthenticator::new(&shell);
        let pam = shell.services.pam.clone();
        let prompts = Rc::new(RefCell::new(Vec::new()));
        let results = Rc::new(RefCell::new(Vec::new()));
        {
            let prompts = prompts.clone();
            authenticator
                .prompted()
                .connect(move |prompt| prompts.borrow_mut().push(prompt.clone()))
                .detach();
        }
        {
            let results = results.clone();
            authenticator
                .finished()
                .connect(move |&result| results.borrow_mut().push(result))
                .detach();
        }
        assert!(authenticator.start());
        pam.feed_message(PamMessage {
            text: "Welcome".into(),
            is_error: false,
            response_required: false,
        });
        pam.feed_message(PamMessage {
            text: "Password: ".into(),
            is_error: false,
            response_required: true,
        });
        pam.feed_message(PamMessage {
            text: "Code: ".into(),
            is_error: false,
            response_required: true,
        });
        pam.feed_message(PamMessage {
            text: "Account locked".into(),
            is_error: true,
            response_required: false,
        });
        assert_eq!(
            *prompts.borrow(),
            [
                Prompt {
                    text: "Welcome".into(),
                    is_error: false,
                    response_required: false
                },
                Prompt {
                    text: "Password: ".into(),
                    is_error: false,
                    response_required: true
                },
                Prompt {
                    text: "Code: ".into(),
                    is_error: false,
                    response_required: true
                },
                Prompt {
                    text: "Account locked".into(),
                    is_error: true,
                    response_required: false
                },
            ]
        );
        for outcome in [
            PamOutcome::Success,
            PamOutcome::Failed,
            PamOutcome::MaxTries,
            PamOutcome::Error,
        ] {
            pam.feed_completed(outcome);
        }
        assert_eq!(
            *results.borrow(),
            [
                AuthResult::Success,
                AuthResult::Wrong,
                AuthResult::MaxTries,
                AuthResult::Broken
            ]
        );
        assert!(!authenticator.active.get());
    }

    #[test]
    fn results_of_outcomes() {
        assert_eq!(result_of(PamOutcome::Success), AuthResult::Success);
        assert_eq!(result_of(PamOutcome::Failed), AuthResult::Wrong);
        assert_eq!(result_of(PamOutcome::MaxTries), AuthResult::MaxTries);
        assert_eq!(result_of(PamOutcome::Error), AuthResult::Broken);
    }
}
