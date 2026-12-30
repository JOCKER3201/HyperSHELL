// hyper-shell, no QML counterpart: the end-session dialog's coordinator (docs/SHELL-P7.md section 8.2): one dialog at
// a time on the focused screen, opened and closed by HyperDE's calls (`services::hyperde`), whose outcomes become the
// interface's signals: `Confirmed*` or `Canceled`, then `Closed` when the dialog goes away (`Close` gives `Closed`
// alone). A second `open` replaces the content of the dialog that shows. While the session is locked no dialog is
// made: the lock surfaces cover the overlay layer, and the caller is told so.
//
// Owner: shell-lock.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyperde_dbus::EndSessionAction;
use hypertk::{Signal, Subscription};

use crate::context::Shell;
use crate::dialogs::dialog_window::DialogWindow;
use crate::dialogs::end_session_dialog::{EndSessionDialog, EndSessionEnd, EndSessionRequest};

/// Makes a dialog's window on a screen (the layer window; tests draw into a headless window).
pub(crate) type WindowFactory = Box<dyn Fn(&str) -> Result<Rc<DialogWindow>, hypertk::Error>>;

/// What became of a dialog, for HyperDE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndSessionOutcome {
    /// The user confirmed (or the countdown ran out): `Confirmed*` of the action.
    Confirmed(EndSessionAction),
    /// The user cancelled: `Canceled`.
    Canceled,
    /// The dialog went away, whatever the reason: `Closed`.
    Closed,
}

/// The end-session dialog's coordinator.
pub struct EndSession {
    shell: Shell,
    this: Weak<EndSession>,
    factory: Option<WindowFactory>,
    shown: RefCell<Option<(Rc<EndSessionDialog>, Subscription)>>,
    /// The outcomes in order: the answer, then `Closed`.
    pub outcomes: Signal<EndSessionOutcome>,
}

impl EndSession {
    pub fn new(shell: &Shell) -> Rc<EndSession> {
        EndSession::with_factory(shell, None)
    }

    /// The coordinator with a window factory of its own (tests: headless windows).
    pub(crate) fn with_factory(shell: &Shell, factory: Option<WindowFactory>) -> Rc<EndSession> {
        Rc::new_cyclic(|this| EndSession {
            shell: shell.clone(),
            this: this.clone(),
            factory,
            shown: RefCell::new(None),
            outcomes: Signal::new(),
        })
    }

    /// Shows the dialog, or replaces the content of the one that shows. The error is a sentence for the log; the
    /// caller answers the request as cancelled then.
    pub fn open(&self, request: EndSessionRequest) -> Result<(), String> {
        let existing = self
            .shown
            .borrow()
            .as_ref()
            .map(|(dialog, _)| dialog.clone());
        if let Some(dialog) = existing {
            dialog.update(request);
            return Ok(());
        }
        if self.shell.shell_state.locked.get_untracked() {
            return Err("the session is locked".to_owned());
        }
        let screen = self.shell.shell_state.focused_screen();
        let made = match &self.factory {
            None => EndSessionDialog::new(&self.shell, &screen, request),
            Some(factory) => {
                factory(&screen).map(|window| EndSessionDialog::build(&self.shell, window, request))
            }
        };
        let dialog = made.map_err(|error| error.to_string())?;
        let weak = self.this.clone();
        let subscription = dialog.ended.connect(move |&end| {
            if let Some(coordinator) = weak.upgrade() {
                coordinator.ended(end);
            }
        });
        *self.shown.borrow_mut() = Some((dialog, subscription));
        Ok(())
    }

    /// HyperDE's `Close`: the dialog goes without an answer; `Closed` follows. Whether a dialog was there to close
    /// (and so `Closed` was emitted).
    pub fn close(&self) -> bool {
        let shown = self.shown.borrow_mut().take();
        let Some((dialog, _subscription)) = shown else {
            return false;
        };
        dialog.close();
        self.outcomes.emit(EndSessionOutcome::Closed);
        true
    }

    /// Whether a dialog shows.
    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.shown.borrow().is_some()
    }

    /// The dialog that shows (tests).
    #[cfg(test)]
    pub(crate) fn dialog(&self) -> Option<Rc<EndSessionDialog>> {
        self.shown
            .borrow()
            .as_ref()
            .map(|(dialog, _)| dialog.clone())
    }

    fn ended(&self, end: EndSessionEnd) {
        // The dialog is in its own `end`: it is let go of after the answer.
        let shown = self.shown.borrow_mut().take();
        match end {
            EndSessionEnd::Confirmed(action) => {
                self.outcomes.emit(EndSessionOutcome::Confirmed(action))
            }
            EndSessionEnd::Canceled => self.outcomes.emit(EndSessionOutcome::Canceled),
        }
        self.outcomes.emit(EndSessionOutcome::Closed);
        drop(shown);
    }
}

impl Drop for EndSession {
    fn drop(&mut self) {
        if let Some((dialog, _)) = self.shown.get_mut().take() {
            dialog.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
    use crate::dialogs::dialogs::test_support::host;

    /// The coordinator drawing into a headless window, and the outcomes it emitted.
    fn coordinator(
        shell: &Shell,
        window: &HeadlessWindow,
    ) -> (Rc<EndSession>, Rc<RefCell<Vec<EndSessionOutcome>>>) {
        let (factory_shell, parent) = (shell.clone(), window.content_item());
        let factory: WindowFactory = Box::new(move |screen| {
            let profile = ScreenProfile::new(
                &factory_shell,
                ScreenInfo::fixed(screen, 1280.0, 720.0, 1.0),
            );
            Ok(DialogWindow::headless(&factory_shell, profile, &parent))
        });
        let end_session = EndSession::with_factory(shell, Some(factory));
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        {
            let outcomes = outcomes.clone();
            end_session
                .outcomes
                .connect(move |outcome| outcomes.borrow_mut().push(*outcome))
                .detach();
        }
        (end_session, outcomes)
    }

    fn logout(seconds: u32) -> EndSessionRequest {
        EndSessionRequest {
            action: EndSessionAction::Logout,
            seconds,
            inhibitors: Vec::new(),
        }
    }

    #[test]
    fn a_confirmation_is_the_answer_then_closed() {
        let host = host();
        let (end_session, outcomes) = coordinator(&host.shell, &host.window);
        end_session.open(logout(0)).unwrap();
        assert!(end_session.is_open());
        end_session.dialog().unwrap().card.button_clicked.emit(1);
        assert_eq!(
            *outcomes.borrow(),
            [
                EndSessionOutcome::Confirmed(EndSessionAction::Logout),
                EndSessionOutcome::Closed
            ]
        );
        assert!(!end_session.is_open());
    }

    #[test]
    fn cancelling_is_canceled_then_closed() {
        let host = host();
        let (end_session, outcomes) = coordinator(&host.shell, &host.window);
        end_session.open(logout(0)).unwrap();
        end_session.dialog().unwrap().card.button_clicked.emit(0);
        assert_eq!(
            *outcomes.borrow(),
            [EndSessionOutcome::Canceled, EndSessionOutcome::Closed]
        );
    }

    #[test]
    fn a_second_open_replaces_the_content_and_close_says_closed_alone() {
        let host = host();
        let (end_session, outcomes) = coordinator(&host.shell, &host.window);
        end_session.open(logout(0)).unwrap();
        let first = end_session.dialog().unwrap();
        let mut again = logout(0);
        again.action = EndSessionAction::Shutdown;
        end_session.open(again).unwrap();
        assert!(Rc::ptr_eq(&first, &end_session.dialog().unwrap()));
        assert_eq!(first.card.title.get_untracked(), "Power off?");
        assert!(end_session.close());
        assert_eq!(*outcomes.borrow(), [EndSessionOutcome::Closed]);
        assert!(!end_session.is_open());
        // Nothing shows: another close says nothing.
        assert!(!end_session.close());
        assert_eq!(outcomes.borrow().len(), 1);
    }

    #[test]
    fn no_dialog_opens_while_the_session_is_locked() {
        let host = host();
        let (end_session, outcomes) = coordinator(&host.shell, &host.window);
        host.shell.shell_state.locked.set(true);
        let error = end_session.open(logout(0)).unwrap_err();
        assert_eq!(error, "the session is locked");
        assert!(!end_session.is_open());
        assert!(outcomes.borrow().is_empty());
    }
}
