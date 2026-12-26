// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/AuthController.qml
// See LICENSES/Apache-2.0.txt.
//
// The password check behind the bouncer: holds what is typed, sends it to an authenticator and tells the outcome. It
// depends on no service, so it is tested with a stand-in authenticator.
//
// The authenticator (PamAuthenticator) offers start(), respond(answer) and abort(), and the signals prompted(text,
// isError, responseRequired) and finished(result) with one of auth_flow's results. A submit starts a conversation; the
// password waits until the authenticator asks for it and is dropped right after it is sent. `unlocked` is emitted only
// for a success that ends an attempt this controller started; nothing else unlocks. Nothing about the password is ever
// logged.
//
// PORT: the QML's string property `input` is a wiped buffer (`hypertk_dbus::Secret`, docs/SHELL-P4.md "Secrets"): the
// typed text is never a `Prop<String>`; the bouncer reads its length (`input_length`) and the field edits it with
// `type_text`, `backspace` and `clear_input` (`lock.auth.input += text` and `[...input].slice(0, -1)` in the QML), each
// edit building a new buffer and wiping the old one. `pending` is a `Secret` too: `const answer = input` before a new
// conversation is a copy into it (the field keeps showing the typed dots while the password is checked, as the QML's
// `input` keeps its text until the attempt ends), and the copy is handed to the authenticator by value when it asks.
// `authenticator.respond(answer)` takes the `Secret` by value. The authenticator is the `Authenticator` trait
// (`QtObject authenticator` with `ignoreUnknownSignals`). `qsTr` texts are English. `Debug` shows the state and the
// failures, never the input.
//
// Owner: p4-lock (docs/SHELL-P4.md).

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::lock::auth_flow::{self, AuthResult, PromptAction, State};
use hypertk::{Memo, Prop, Signal, Subscription, Timer};
use hypertk_dbus::Secret;

/// A message from the authenticator (`prompted(text, isError, responseRequired)`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    pub is_error: bool,
    pub response_required: bool,
}

/// What the controller talks to (PamAuthenticator.qml's interface).
pub trait Authenticator {
    /// `start()`: starts a conversation (an earlier one is aborted first); false when it could not start.
    fn start(&self) -> bool;
    /// `respond(text)`: answers the question PAM asked (dropped when none waits).
    fn respond(&self, answer: Secret);
    /// `abort()`: ends the conversation.
    fn abort(&self);
    /// `prompted`: every message of the conversation.
    fn prompted(&self) -> Signal<Prompt>;
    /// `finished(result)`: how the conversation ended.
    fn finished(&self) -> Signal<AuthResult>;
}

/// The lockout timer's interval (`lockoutTimer.interval`).
const LOCKOUT_TICK_MS: u64 = 1000;

/// The bouncer's controller (`AuthController.qml`).
#[allow(
    dead_code,
    reason = "members of the QML file's interface (docs/SHELL-P4.md), read by its tests and later phases"
)]
pub struct AuthController {
    /// `authenticator`.
    pub authenticator: Rc<dyn Authenticator>,
    /// The length of `input` in characters (what the field shows as dots; `[...input].length`).
    pub input_length: Memo<usize>,
    /// `state`.
    pub state: Memo<State>,
    /// `failures`.
    pub failures: Memo<u32>,
    /// `lockoutRemaining` (seconds).
    pub lockout_remaining: Memo<u32>,
    /// `acceptsInput`.
    pub accepts_input: Memo<bool>,
    /// `busy`: the password is being checked.
    pub busy: Memo<bool>,
    /// `canSubmit`.
    pub can_submit: Memo<bool>,
    /// `message`: the bouncer's message ("Enter your password", "Wrong password", "Too many attempts", "The password
    /// could not be checked", "Try again in N seconds", or what PAM asked or said).
    pub message: Memo<String>,
    /// `messageIsError`.
    pub message_is_error: Memo<bool>,
    /// `unlocked`: the password was right; the lock may go.
    pub unlocked: Signal<()>,
    /// `rejected`: an attempt failed (wrong password or a broken check): the field shakes.
    pub rejected: Signal<()>,
    internal: Internal,
    /// `timeout`: a check that takes longer than `auth_flow::TIMEOUT_MS` is given up as broken.
    timeout: Timer,
    /// `lockoutTimer`: counts the lockout down each second.
    lockout_timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// `internal`: the controller's own state.
struct Internal {
    state: Prop<State>,
    failures: Prop<u32>,
    lockout_remaining: Prop<u32>,
    max_tries: Prop<bool>,
    /// What is typed (`input`), wiped on every change.
    input: RefCell<Secret>,
    input_length: Prop<usize>,
    /// The password between the submit and the authenticator's question.
    pending: RefCell<Secret>,
    /// A question the authenticator asks beyond the password.
    prompt_text: Prop<String>,
    /// What the authenticator said during this attempt, shown with a failure.
    notice: Prop<String>,
}

/// `String(text ?? "").replace(/:\s*$/, "").trim()`: a question without its colon.
fn prompt_question(text: &str) -> String {
    let end = text.trim_end_matches(hyper_shell_logic::js::is_space);
    let stripped = end.strip_suffix(':').unwrap_or(text);
    hyper_shell_logic::js::trim(stripped).to_owned()
}

/// `message` for the controller's state.
fn message_of(
    state: State,
    prompt_text: &str,
    notice: &str,
    max_tries: bool,
    remaining: u32,
) -> String {
    let or = |text: &str, otherwise: &str| {
        if text.is_empty() {
            otherwise.to_owned()
        } else {
            text.to_owned()
        }
    };
    match state {
        State::Prompt => or(prompt_text, "Enter your password"),
        State::Failed => or(
            notice,
            if max_tries {
                "Too many attempts"
            } else {
                "Wrong password"
            },
        ),
        State::Error => or(notice, "The password could not be checked"),
        State::LockedOut => {
            if remaining == 1 {
                "Try again in 1 second".to_owned()
            } else {
                format!("Try again in {remaining} seconds")
            }
        }
        _ => "Enter your password".to_owned(),
    }
}

impl AuthController {
    /// A controller of `authenticator`, idle with an empty input.
    pub fn new(authenticator: Rc<dyn Authenticator>) -> Rc<AuthController> {
        let internal = Internal {
            state: Prop::new(State::Idle),
            failures: Prop::new(0),
            lockout_remaining: Prop::new(0),
            max_tries: Prop::new(false),
            input: RefCell::new(Secret::empty()),
            input_length: Prop::new(0),
            pending: RefCell::new(Secret::empty()),
            prompt_text: Prop::new(String::new()),
            notice: Prop::new(String::new()),
        };
        let accepts_input = {
            let state = internal.state.clone();
            Memo::new(move || auth_flow::accepts_input(state.get()))
        };
        let busy = {
            let state = internal.state.clone();
            Memo::new(move || state.get() == State::Verifying)
        };
        // `AuthFlow.canSubmit(state, input)`: input is a non-empty text.
        let can_submit = {
            let (state, length) = (internal.state.clone(), internal.input_length.clone());
            Memo::new(move || auth_flow::accepts_input(state.get()) && length.get() > 0)
        };
        let message = {
            let (state, prompt_text, notice, max_tries, remaining) = (
                internal.state.clone(),
                internal.prompt_text.clone(),
                internal.notice.clone(),
                internal.max_tries.clone(),
                internal.lockout_remaining.clone(),
            );
            Memo::new(move || {
                message_of(
                    state.get(),
                    &prompt_text.get(),
                    &notice.get(),
                    max_tries.get(),
                    remaining.get(),
                )
            })
        };
        let message_is_error = {
            let state = internal.state.clone();
            Memo::new(move || {
                matches!(state.get(), State::Failed | State::Error | State::LockedOut)
            })
        };
        let timeout = Timer::with_interval(Duration::from_millis(auth_flow::TIMEOUT_MS as u64));
        let lockout_timer = Timer::with_interval(Duration::from_millis(LOCKOUT_TICK_MS));
        lockout_timer.repeat.set(true);
        let controller = Rc::new_cyclic(|this: &Weak<AuthController>| {
            {
                let this = this.clone();
                timeout
                    .triggered
                    .connect(move |_| {
                        if let Some(controller) = this.upgrade() {
                            controller.on_timeout();
                        }
                    })
                    .detach();
            }
            {
                let this = this.clone();
                lockout_timer
                    .triggered
                    .connect(move |_| {
                        if let Some(controller) = this.upgrade() {
                            controller.on_lockout_tick();
                        }
                    })
                    .detach();
            }
            AuthController {
                authenticator: authenticator.clone(),
                input_length: internal.input_length.read_only(),
                state: internal.state.read_only(),
                failures: internal.failures.read_only(),
                lockout_remaining: internal.lockout_remaining.read_only(),
                accepts_input,
                busy,
                can_submit,
                message,
                message_is_error,
                unlocked: Signal::new(),
                rejected: Signal::new(),
                internal,
                timeout,
                lockout_timer,
                subscriptions: RefCell::new(Vec::new()),
            }
        });
        // `Connections { target: root.authenticator }`.
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(&controller);
            subscriptions.push(authenticator.prompted().connect(move |prompt| {
                if let Some(controller) = weak.upgrade() {
                    controller.on_prompted(prompt);
                }
            }));
        }
        {
            let weak = Rc::downgrade(&controller);
            subscriptions.push(authenticator.finished().connect(move |&result| {
                if let Some(controller) = weak.upgrade() {
                    controller.finish(result);
                }
            }));
        }
        *controller.subscriptions.borrow_mut() = subscriptions;
        controller
    }

    /// Replaces the input with `text`, wiping the old buffer.
    fn set_input(&self, text: Secret) {
        let length = text.expose().chars().count();
        *self.internal.input.borrow_mut() = text;
        self.internal.input_length.set(length);
    }

    /// `input += text` while `accepts_input` (the field, the lock screen's keys, the on-screen keyboard).
    pub fn type_text(&self, text: &str) {
        if text.is_empty() || !self.accepts_input.get_untracked() {
            return;
        }
        let next = {
            let input = self.internal.input.borrow();
            let mut next = String::with_capacity(input.len() + text.len());
            next.push_str(input.expose());
            next.push_str(text);
            next
        };
        self.set_input(Secret::new(next));
    }

    /// `input = [...input].slice(0, -1).join("")` while `accepts_input`.
    pub fn backspace(&self) {
        if !self.accepts_input.get_untracked() {
            return;
        }
        let next = {
            let input = self.internal.input.borrow();
            let text = input.expose();
            let end = text.char_indices().next_back().map_or(0, |(at, _)| at);
            let mut next = String::with_capacity(end);
            next.push_str(&text[..end]);
            next
        };
        self.set_input(Secret::new(next));
    }

    /// `input = ""`: wipes the buffer.
    pub fn clear_input(&self) {
        self.set_input(Secret::empty());
    }

    /// `submit()`: sends what is typed; whether an attempt started or went on.
    pub fn submit(&self) -> bool {
        if !self.can_submit.get_untracked() {
            return false;
        }
        self.internal.notice.set(String::new());
        self.internal.max_tries.set(false);
        self.timeout.restart();
        if self.internal.state.get_untracked() == State::Prompt {
            // The authenticator asked a further question: this answers it.
            self.internal.state.set(State::Verifying);
            let answer = std::mem::take(&mut *self.internal.input.borrow_mut());
            self.internal.input_length.set(0);
            self.authenticator.respond(answer);
            return true;
        }
        self.authenticator.abort();
        let answer = Secret::copy_from(self.internal.input.borrow().expose());
        *self.internal.pending.borrow_mut() = answer;
        self.internal.state.set(State::Verifying);
        if !self.authenticator.start() {
            self.finish(AuthResult::Broken);
        }
        true
    }

    /// `cancel()`: stops an attempt and clears the field, as when the bouncer closes; a lockout keeps running.
    pub fn cancel(&self) {
        let running = auth_flow::attempt_running(self.internal.state.get_untracked());
        self.timeout.stop();
        self.internal.pending.borrow_mut().clear();
        self.clear_input();
        if running {
            self.authenticator.abort();
        }
        let state = self.internal.state.get_untracked();
        if state != State::LockedOut && state != State::Succeeded {
            self.internal.state.set(State::Idle);
        }
        self.internal.notice.set(String::new());
        self.internal.prompt_text.set(String::new());
    }

    /// `reset()`: forgets everything, for a new lock.
    pub fn reset(&self) {
        self.cancel();
        self.lockout_timer.stop();
        self.internal.failures.set(0);
        self.internal.lockout_remaining.set(0);
        self.internal.max_tries.set(false);
        self.internal.state.set(State::Idle);
    }

    /// `internal.finish(result)`.
    fn finish(&self, result: AuthResult) {
        let next = auth_flow::on_result(
            self.internal.state.get_untracked(),
            result,
            self.internal.failures.get_untracked(),
        );
        if next.ignored {
            return;
        }
        self.timeout.stop();
        self.internal.pending.borrow_mut().clear();
        self.clear_input();
        self.internal.prompt_text.set(String::new());
        self.internal.failures.set(next.failures);
        self.internal.max_tries.set(result == AuthResult::MaxTries);
        self.internal.state.set(next.state);
        if next.unlock {
            self.internal.notice.set(String::new());
            self.unlocked.emit(());
            return;
        }
        if next.lockout > 0 {
            self.internal.lockout_remaining.set(next.lockout);
            self.lockout_timer.restart();
        }
        self.rejected.emit(());
    }

    /// `onPrompted(text, isError, responseRequired)`.
    fn on_prompted(&self, prompt: &Prompt) {
        let has_pending = !self.internal.pending.borrow().is_empty();
        match auth_flow::on_prompt(
            self.internal.state.get_untracked(),
            has_pending,
            prompt.response_required,
        ) {
            PromptAction::Respond => {
                let answer = std::mem::take(&mut *self.internal.pending.borrow_mut());
                self.authenticator.respond(answer);
            }
            PromptAction::Ask => {
                self.timeout.stop();
                self.internal.prompt_text.set(prompt_question(&prompt.text));
                self.internal.state.set(State::Prompt);
            }
            PromptAction::Inform => {
                let text = hyper_shell_logic::js::trim(&prompt.text);
                if !text.is_empty() {
                    self.internal.notice.set(text.to_owned());
                }
            }
            PromptAction::Ignore => {}
        }
    }

    /// `timeout.onTriggered`.
    fn on_timeout(&self) {
        if auth_flow::attempt_running(self.internal.state.get_untracked()) {
            self.authenticator.abort();
            self.finish(AuthResult::Broken);
        }
    }

    /// `lockoutTimer.onTriggered`.
    fn on_lockout_tick(&self) {
        let remaining = self
            .internal
            .lockout_remaining
            .get_untracked()
            .saturating_sub(1);
        self.internal.lockout_remaining.set(remaining);
        if remaining == 0 {
            self.lockout_timer.stop();
            if self.internal.state.get_untracked() == State::LockedOut {
                self.internal.state.set(State::Idle);
            }
        }
    }
}

impl std::fmt::Debug for AuthController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthController")
            .field("state", &self.internal.state.get_untracked())
            .field("failures", &self.internal.failures.get_untracked())
            .field("input", &"..")
            .finish()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Instant;

    use hypertk::core::EventLoop;

    use super::*;

    /// Plays PAM's part: records what it is asked and answers when the test says so (tst_lock_auth's `mock`).
    #[derive(Default)]
    pub(crate) struct Mock {
        pub(crate) starts: Cell<u32>,
        pub(crate) aborts: Cell<u32>,
        pub(crate) start_fails: Cell<bool>,
        /// The answers given (test data: made-up passwords only).
        pub(crate) responses: RefCell<Vec<String>>,
        pub(crate) prompted: Signal<Prompt>,
        pub(crate) finished: Signal<AuthResult>,
    }

    impl Authenticator for Mock {
        fn start(&self) -> bool {
            self.starts.set(self.starts.get() + 1);
            !self.start_fails.get()
        }

        fn respond(&self, answer: Secret) {
            self.responses.borrow_mut().push(answer.expose().to_owned());
        }

        fn abort(&self) {
            self.aborts.set(self.aborts.get() + 1);
        }

        fn prompted(&self) -> Signal<Prompt> {
            self.prompted.clone()
        }

        fn finished(&self) -> Signal<AuthResult> {
            self.finished.clone()
        }
    }

    impl Mock {
        pub(crate) fn ask(&self, text: &str) {
            self.prompted.emit(Prompt {
                text: text.to_owned(),
                is_error: false,
                response_required: true,
            });
        }

        pub(crate) fn tell(&self, text: &str, is_error: bool) {
            self.prompted.emit(Prompt {
                text: text.to_owned(),
                is_error,
                response_required: false,
            });
        }

        pub(crate) fn answer(&self, result: AuthResult) {
            self.finished.emit(result);
        }
    }

    struct Fixture {
        mock: Rc<Mock>,
        controller: Rc<AuthController>,
        unlocked: Rc<Cell<u32>>,
        rejected: Rc<Cell<u32>>,
    }

    fn fixture() -> Fixture {
        let mock = Rc::new(Mock::default());
        let controller = AuthController::new(mock.clone());
        let unlocked = Rc::new(Cell::new(0));
        let rejected = Rc::new(Cell::new(0));
        {
            let unlocked = unlocked.clone();
            controller
                .unlocked
                .connect(move |_| unlocked.set(unlocked.get() + 1))
                .detach();
        }
        {
            let rejected = rejected.clone();
            controller
                .rejected
                .connect(move |_| rejected.set(rejected.get() + 1))
                .detach();
        }
        Fixture {
            mock,
            controller,
            unlocked,
            rejected,
        }
    }

    /// `controller.input = text`.
    fn type_new(controller: &AuthController, text: &str) {
        controller.clear_input();
        controller.type_text(text);
    }

    fn input_of(controller: &AuthController) -> String {
        controller.internal.input.borrow().expose().to_owned()
    }

    fn run_until(event_loop: &EventLoop, timeout: Duration, done: impl Fn() -> bool) -> bool {
        let end = Instant::now() + timeout;
        while !done() {
            if Instant::now() >= end {
                return false;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(5)))
                .expect("the loop dispatches");
        }
        true
    }

    #[test]
    fn starts_idle_and_takes_input() {
        let f = fixture();
        assert_eq!(f.controller.state.get(), State::Idle);
        assert!(f.controller.accepts_input.get());
        assert!(!f.controller.can_submit.get());
        assert_eq!(f.controller.message.get(), "Enter your password");
        type_new(&f.controller, "right-made-up");
        assert!(f.controller.can_submit.get());
    }

    #[test]
    fn the_buffer_counts_characters() {
        let f = fixture();
        f.controller.type_text("zażółć");
        assert_eq!(f.controller.input_length.get(), 6);
        f.controller.backspace();
        assert_eq!(f.controller.input_length.get(), 5);
        assert_eq!(input_of(&f.controller), "zażół");
        f.controller.type_text("ć!");
        assert_eq!(f.controller.input_length.get(), 7);
        f.controller.clear_input();
        assert_eq!(f.controller.input_length.get(), 0);
        // Backspace on nothing stays empty.
        f.controller.backspace();
        assert_eq!(f.controller.input_length.get(), 0);
        assert_eq!(input_of(&f.controller), "");
    }

    #[test]
    fn nothing_of_the_input_in_debug() {
        let f = fixture();
        f.controller.type_text("right-made-up");
        let text = format!("{:?}", f.controller);
        assert!(!text.contains("right"), "{text}");
        assert!(text.contains("Idle"), "{text}");
    }

    #[test]
    fn an_empty_password_is_never_sent() {
        let f = fixture();
        assert!(!f.controller.submit());
        assert_eq!(f.mock.starts.get(), 0);
        assert_eq!(f.controller.state.get(), State::Idle);
    }

    #[test]
    fn the_password_waits_for_the_question_then_is_dropped() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "right-made-up");
        assert!(f.controller.submit());
        assert_eq!(f.controller.state.get(), State::Verifying);
        assert!(f.controller.busy.get());
        assert!(!f.controller.accepts_input.get());
        // Input is refused while the check runs.
        f.controller.type_text("x");
        f.controller.backspace();
        assert_eq!(f.controller.input_length.get(), 13);
        assert_eq!(f.mock.starts.get(), 1);
        assert!(f.mock.responses.borrow().is_empty());
        f.mock.ask("Password: ");
        assert_eq!(*f.mock.responses.borrow(), ["right-made-up"]);
        assert!(f.controller.internal.pending.borrow().is_empty());
        // A second question in the same attempt does not get the password again: it is asked of the user.
        f.mock.ask("Verification code: ");
        assert_eq!(f.mock.responses.borrow().len(), 1);
        assert_eq!(f.controller.state.get(), State::Prompt);
        assert_eq!(f.controller.message.get(), "Verification code");
    }

    #[test]
    fn success_unlocks_once() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        f.mock.ask("Password: ");
        f.mock.answer(AuthResult::Success);
        assert_eq!(f.unlocked.get(), 1);
        assert_eq!(f.rejected.get(), 0);
        assert_eq!(f.controller.state.get(), State::Succeeded);
        assert_eq!(f.controller.input_length.get(), 0);
        assert_eq!(input_of(&f.controller), "");
        assert!(!f.controller.accepts_input.get());
        // A second success outside an attempt changes nothing.
        f.mock.answer(AuthResult::Success);
        assert_eq!(f.unlocked.get(), 1);
    }

    #[test]
    fn a_failure_rejects_and_allows_a_retry() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "wrong-made-up");
        f.controller.submit();
        f.mock.ask("Password: ");
        f.mock.answer(AuthResult::Wrong);
        assert_eq!(f.unlocked.get(), 0);
        assert_eq!(f.rejected.get(), 1);
        assert_eq!(f.controller.state.get(), State::Failed);
        assert!(f.controller.message_is_error.get());
        assert_eq!(f.controller.message.get(), "Wrong password");
        assert_eq!(f.controller.input_length.get(), 0);
        assert_eq!(f.controller.failures.get(), 1);
        assert!(f.controller.accepts_input.get());

        type_new(&f.controller, "right-made-up");
        assert!(f.controller.submit());
        assert_eq!(f.mock.starts.get(), 2);
        f.mock.ask("Password: ");
        assert_eq!(
            *f.mock.responses.borrow(),
            ["wrong-made-up", "right-made-up"]
        );
        f.mock.answer(AuthResult::Success);
        assert_eq!(f.unlocked.get(), 1);
        assert_eq!(f.controller.failures.get(), 0);
    }

    #[test]
    fn a_further_question_is_answered_by_the_next_submit() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        f.mock.ask("Password: ");
        f.mock.ask("Code: ");
        assert!(f.controller.accepts_input.get());
        assert_eq!(f.controller.message.get(), "Code");
        type_new(&f.controller, "123456");
        assert!(f.controller.submit());
        // The answer goes to the running conversation instead of starting a new one.
        assert_eq!(f.mock.starts.get(), 1);
        assert_eq!(*f.mock.responses.borrow(), ["right-made-up", "123456"]);
        assert_eq!(f.controller.state.get(), State::Verifying);
        assert_eq!(f.controller.input_length.get(), 0);
        f.mock.answer(AuthResult::Success);
        assert_eq!(f.unlocked.get(), 1);
    }

    #[test]
    fn the_authenticators_notice_is_shown_with_the_failure() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "wrong-made-up");
        f.controller.submit();
        f.mock
            .tell("  The account is locked due to 3 failed logins.  ", true);
        f.mock.tell("   ", false);
        f.mock.ask("Password: ");
        f.mock.answer(AuthResult::Wrong);
        assert_eq!(
            f.controller.message.get(),
            "The account is locked due to 3 failed logins."
        );
        // A new submit forgets it.
        type_new(&f.controller, "wrong-made-up");
        f.controller.submit();
        f.mock.answer(AuthResult::Wrong);
        assert_eq!(f.controller.message.get(), "Wrong password");
    }

    #[test]
    fn max_tries_counts_as_a_failure() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "wrong-made-up");
        f.controller.submit();
        f.mock.answer(AuthResult::MaxTries);
        assert_eq!(f.controller.state.get(), State::Failed);
        assert_eq!(f.controller.message.get(), "Too many attempts");
        assert_eq!(f.controller.failures.get(), 1);
        assert_eq!(f.unlocked.get(), 0);
    }

    #[test]
    fn a_broken_check_is_an_error_and_can_be_retried() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        f.mock.answer(AuthResult::Broken);
        assert_eq!(f.controller.state.get(), State::Error);
        assert_eq!(
            f.controller.message.get(),
            "The password could not be checked"
        );
        assert_eq!(f.rejected.get(), 1);
        assert_eq!(f.unlocked.get(), 0);
        // An error is not a wrong password.
        assert_eq!(f.controller.failures.get(), 0);
        type_new(&f.controller, "right-made-up");
        assert!(f.controller.submit());
    }

    #[test]
    fn an_authenticator_that_cannot_start_is_an_error() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        f.mock.start_fails.set(true);
        type_new(&f.controller, "right-made-up");
        assert!(f.controller.submit());
        assert_eq!(f.controller.state.get(), State::Error);
        assert_eq!(f.rejected.get(), 1);
        assert_eq!(f.unlocked.get(), 0);
    }

    #[test]
    fn stray_results_are_ignored() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        // A success nobody asked for does not unlock.
        f.mock.answer(AuthResult::Success);
        assert_eq!(f.unlocked.get(), 0);
        assert_eq!(f.controller.state.get(), State::Idle);
        // Nor one arriving after the attempt was cancelled.
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        f.controller.cancel();
        f.mock.answer(AuthResult::Success);
        assert_eq!(f.unlocked.get(), 0);
        assert_eq!(f.controller.state.get(), State::Idle);
        // Nor a question outside an attempt.
        f.mock.ask("Password: ");
        assert!(f.mock.responses.borrow().is_empty());
    }

    #[test]
    fn no_second_submit_while_checking() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        type_new(&f.controller, "other");
        assert!(!f.controller.submit());
        assert_eq!(f.mock.starts.get(), 1);
    }

    #[test]
    fn cancel_aborts_and_clears() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        let aborts = f.mock.aborts.get();
        f.controller.cancel();
        assert_eq!(f.mock.aborts.get(), aborts + 1);
        assert_eq!(f.controller.state.get(), State::Idle);
        assert_eq!(f.controller.input_length.get(), 0);
        assert!(f.controller.internal.pending.borrow().is_empty());
        // Cancelling outside an attempt aborts nothing.
        f.controller.cancel();
        assert_eq!(f.mock.aborts.get(), aborts + 1);
    }

    #[test]
    fn five_wrong_passwords_lock_out_for_30_s() {
        let event_loop = EventLoop::new().unwrap();
        let f = fixture();
        for _ in 0..5 {
            type_new(&f.controller, "wrong-made-up");
            assert!(f.controller.submit());
            f.mock.ask("Password: ");
            f.mock.answer(AuthResult::Wrong);
        }
        assert_eq!(f.controller.state.get(), State::LockedOut);
        assert_eq!(f.controller.lockout_remaining.get(), 30);
        assert!(f.controller.message_is_error.get());
        assert!(!f.controller.accepts_input.get());
        type_new(&f.controller, "right-made-up");
        assert!(!f.controller.submit());
        assert_eq!(f.mock.starts.get(), 5);
        // Cancelling does not end the lockout.
        f.controller.cancel();
        assert_eq!(f.controller.state.get(), State::LockedOut);
        assert_eq!(f.controller.message.get(), "Try again in 30 seconds");
        // The lockout counts down each second (lockoutTimer: 1000 ms, repeating).
        assert_eq!(
            f.controller.lockout_timer.interval.get(),
            Duration::from_millis(1000)
        );
        assert!(f.controller.lockout_timer.repeat.get());
        assert!(f.controller.lockout_timer.running.get());
        assert!(run_until(&event_loop, Duration::from_millis(1500), || {
            f.controller.lockout_remaining.get() == 29
        }));
        assert_eq!(f.controller.message.get(), "Try again in 29 seconds");
        // To the end at a faster pace (as tst_lock_auth sets the interval to 10 ms).
        f.controller
            .lockout_timer
            .interval
            .set(Duration::from_millis(5));
        assert!(run_until(&event_loop, Duration::from_secs(5), || {
            f.controller.lockout_remaining.get() == 1
        }));
        assert_eq!(f.controller.message.get(), "Try again in 1 second");
        assert!(run_until(&event_loop, Duration::from_secs(2), || {
            f.controller.state.get() == State::Idle
        }));
        assert_eq!(f.controller.lockout_remaining.get(), 0);
        assert!(!f.controller.lockout_timer.running.get());
        type_new(&f.controller, "right-made-up");
        assert!(f.controller.submit());
        // The sixth failure is no lockout; the tenth is.
        f.mock.answer(AuthResult::Wrong);
        assert_eq!(f.controller.state.get(), State::Failed);
        assert_eq!(f.controller.failures.get(), 6);
    }

    #[test]
    fn a_hanging_check_times_out() {
        let event_loop = EventLoop::new().unwrap();
        let f = fixture();
        assert_eq!(
            f.controller.timeout.interval.get(),
            Duration::from_millis(30_000)
        );
        f.controller.timeout.interval.set(Duration::from_millis(20));
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        let aborts = f.mock.aborts.get();
        assert!(run_until(&event_loop, Duration::from_secs(2), || {
            f.controller.state.get() == State::Error
        }));
        assert_eq!(f.mock.aborts.get(), aborts + 1);
        assert_eq!(f.unlocked.get(), 0);
        assert_eq!(f.rejected.get(), 1);
        // A question for the user stops the timeout: the user may take their time.
        type_new(&f.controller, "right-made-up");
        f.controller.submit();
        f.mock.ask("Password: ");
        f.mock.ask("Code: ");
        assert!(!run_until(&event_loop, Duration::from_millis(100), || {
            f.controller.state.get() != State::Prompt
        }));
    }

    #[test]
    fn reset_forgets_failures_and_the_lockout() {
        let _event_loop = EventLoop::new().unwrap();
        let f = fixture();
        type_new(&f.controller, "wrong-made-up");
        f.controller.submit();
        f.mock.answer(AuthResult::Wrong);
        f.controller.reset();
        assert_eq!(f.controller.failures.get(), 0);
        assert_eq!(f.controller.state.get(), State::Idle);
        for _ in 0..5 {
            type_new(&f.controller, "wrong-made-up");
            f.controller.submit();
            f.mock.answer(AuthResult::Wrong);
        }
        assert_eq!(f.controller.state.get(), State::LockedOut);
        f.controller.reset();
        assert_eq!(f.controller.state.get(), State::Idle);
        assert_eq!(f.controller.lockout_remaining.get(), 0);
        assert!(!f.controller.lockout_timer.running.get());
    }

    #[test]
    fn questions_lose_their_colon() {
        assert_eq!(prompt_question("Password: "), "Password");
        assert_eq!(prompt_question("Verification code:"), "Verification code");
        assert_eq!(prompt_question("  Code  "), "Code");
        assert_eq!(prompt_question("a: b"), "a: b");
        assert_eq!(prompt_question(""), "");
    }
}
