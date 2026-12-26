// Ported from hyper-shell (Apache-2.0):
//   Modules/Lock/authFlow.js
//   Modules/Lock/AuthController.qml (the controller, below `AuthController`: tst_lock_auth tests it)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the states and results are enums; the controller is generic over an `Authenticator` it owns, and the
// authenticator's two signals are the controller's `on_prompted` and `on_finished`, which its owner calls; its two
// `Timer`s run on a virtual clock that the owner advances (`advance`), as `drag_motion::PressTracker`'s do; its
// `unlocked` and `rejected` signals are `AuthEvent`s in `events`; `qsTr` is the English text (the shell's translation
// maps it); `String(text ?? "").replace(/:\s*$/, "").trim()` is `prompt_question`. Nothing about the password is ever
// logged.

use serde_json::Value;

use crate::js::{is_space, trim};

// The password check's states and what moves between them, kept free of QML so that it can be tested on its own
// (AuthController.qml drives it). Only a success reported for an attempt that is under way unlocks; anything an
// authenticator reports outside an attempt is ignored.

/// The password check's states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Waiting for a password.
    Idle,
    /// A password was sent, the answer is awaited.
    Verifying,
    /// The authenticator asks for one more answer (a second factor, a code).
    Prompt,
    /// Wrong password; a new one can be typed.
    Failed,
    /// The check could not run; a new attempt can be made.
    Error,
    /// Too many wrong passwords in a row: input waits a while.
    LockedOut,
    /// The password was right.
    Succeeded,
}

pub const IDLE: State = State::Idle;
pub const VERIFYING: State = State::Verifying;
pub const PROMPT: State = State::Prompt;
pub const FAILED: State = State::Failed;
pub const ERROR: State = State::Error;
pub const LOCKED_OUT: State = State::LockedOut;
pub const SUCCEEDED: State = State::Succeeded;

/// An authenticator's results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthResult {
    Success,
    Wrong,
    MaxTries,
    Broken,
}

pub const SUCCESS: AuthResult = AuthResult::Success;
pub const WRONG: AuthResult = AuthResult::Wrong;
pub const MAX_TRIES: AuthResult = AuthResult::MaxTries;
pub const BROKEN: AuthResult = AuthResult::Broken;

// After every fifth wrong password in a row, input waits 30 seconds. Android's SystemUI takes such a lockout from its
// credential service's answer (AuthenticationRepository.kt, lockoutDuration), whose software throttling starts with
// 30 seconds after five failures; PAM has nothing alike, so the shell keeps it itself. PAM modules may add delays.
pub const ATTEMPTS_BEFORE_LOCKOUT: u32 = 5;
pub const LOCKOUT_SECONDS: u32 = 30;

// While a check takes longer than this, it is given up as broken.
pub const TIMEOUT_MS: f64 = 30000.0;

pub fn attempt_running(state: State) -> bool {
    matches!(state, State::Verifying | State::Prompt)
}

// Whether the user can type now.
pub fn accepts_input(state: State) -> bool {
    matches!(
        state,
        State::Idle | State::Prompt | State::Failed | State::Error
    )
}

// Whether a submit with this input starts or continues an attempt. An empty password is never sent.
pub fn can_submit(state: State, input: &str) -> bool {
    accepts_input(state) && !input.is_empty()
}

/// What to do with a message from the authenticator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAction {
    /// Send the password waiting.
    Respond,
    /// Ask the user (a further question).
    Ask,
    /// Show it.
    Inform,
    /// No attempt is under way.
    Ignore,
}

impl PromptAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Respond => "respond",
            Self::Ask => "ask",
            Self::Inform => "inform",
            Self::Ignore => "ignore",
        }
    }
}

// What to do with a message from the authenticator: "respond" with the password waiting to be sent, "ask" the user
// (a further question), "inform" (show it), or "ignore" it (no attempt is under way).
pub fn on_prompt(state: State, has_pending: bool, response_required: bool) -> PromptAction {
    if !attempt_running(state) {
        return PromptAction::Ignore;
    }
    if !response_required {
        return PromptAction::Inform;
    }
    if has_pending {
        PromptAction::Respond
    } else {
        PromptAction::Ask
    }
}

pub fn lockout_seconds(failures: u32) -> u32 {
    if failures > 0 && failures.is_multiple_of(ATTEMPTS_BEFORE_LOCKOUT) {
        LOCKOUT_SECONDS
    } else {
        0
    }
}

/// The state after the authenticator's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub state: State,
    pub failures: u32,
    pub unlock: bool,
    pub lockout: u32,
    pub ignored: bool,
}

// The state after the authenticator's result. Returns { state, failures, unlock, lockout, ignored }.
pub fn on_result(state: State, result: AuthResult, failures: u32) -> Outcome {
    if !attempt_running(state) {
        return Outcome {
            state,
            failures,
            unlock: false,
            lockout: 0,
            ignored: true,
        };
    }
    match result {
        AuthResult::Success => Outcome {
            state: State::Succeeded,
            failures: 0,
            unlock: true,
            lockout: 0,
            ignored: false,
        },
        AuthResult::Wrong | AuthResult::MaxTries => {
            let count = failures + 1;
            let lockout = lockout_seconds(count);
            Outcome {
                state: if lockout > 0 {
                    State::LockedOut
                } else {
                    State::Failed
                },
                failures: count,
                unlock: false,
                lockout,
                ignored: false,
            }
        }
        AuthResult::Broken => Outcome {
            state: State::Error,
            failures,
            unlock: false,
            lockout: 0,
            ignored: false,
        },
    }
}

// Caps Lock from a typed character: a letter in upper case without Shift, or in lower case with it, means Caps Lock
// is on; the other way round, off; anything else tells nothing (null).
pub fn caps_lock_from_key(text: &str, shift: bool) -> Option<bool> {
    if text.encode_utf16().count() != 1 {
        return None;
    }
    let upper = text.to_uppercase();
    let lower = text.to_lowercase();
    if upper == lower {
        return None;
    }
    let is_upper = text == upper;
    Some(if shift { !is_upper } else { is_upper })
}

// Caps Lock from Hyprland's device list (hyprctl -j devices): the main keyboard's, else any keyboard's; null when
// unknown.
pub fn caps_lock_from_devices(text: &str) -> Option<bool> {
    let devices: Value = serde_json::from_str(text).ok()?;
    let empty = Vec::new();
    let keyboards = devices
        .get("keyboards")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let caps = |keyboard: &Value| keyboard.get("capsLock").and_then(Value::as_bool);
    if let Some(main) = keyboards.iter().find(|keyboard| {
        keyboard.get("main").and_then(Value::as_bool) == Some(true) && caps(keyboard).is_some()
    }) {
        return caps(main);
    }
    let known: Vec<bool> = keyboards.iter().filter_map(caps).collect();
    if known.is_empty() {
        None
    } else {
        Some(known.contains(&true))
    }
}

/// The authenticator (PamAuthenticator.qml): `start` begins a conversation and says whether it did, `respond`
/// answers its question, `abort` ends it. It reports back through the controller's `on_prompted` and `on_finished`.
pub trait Authenticator {
    fn start(&mut self) -> bool;
    fn respond(&mut self, text: &str);
    fn abort(&mut self);
}

/// What the controller signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthEvent {
    /// The password was right: the lock may go.
    Unlocked,
    /// An attempt failed (wrong password or a broken check): the field shakes.
    Rejected,
}

// The password check behind the bouncer: holds what is typed, sends it to an authenticator and tells the outcome.
// It only depends on QtQuick, so it can be tested with a stand-in authenticator.
//
// The authenticator (PamAuthenticator.qml) offers start(): bool, respond(text) and abort(), and the signals
// prompted(text, isError, responseRequired) and finished(result) with one of authFlow.js's results. A submit starts a
// conversation; the password waits until the authenticator asks for it and is dropped right after it is sent.
// unlocked() is emitted only for a success that ends an attempt this controller started; nothing else unlocks.
// Nothing about the password is ever logged.
pub struct AuthController<A: Authenticator> {
    pub authenticator: A,
    /// What is typed in the bouncer's field.
    pub input: String,
    /// The signals so far.
    pub events: Vec<AuthEvent>,
    /// The timeout's interval (`timeout.interval`); changing it restarts a running timer, as Qt's does.
    timeout_ms: f64,
    lockout_interval_ms: f64,
    state: State,
    failures: u32,
    lockout_remaining: u32,
    max_tries: bool,
    // The password between the submit and the authenticator's question.
    pending: String,
    // A question the authenticator asks beyond the password.
    prompt_text: String,
    // What the authenticator said during this attempt, shown with a failure.
    notice: String,
    now: f64,
    timeout: Option<f64>,
    lockout_timer: Option<f64>,
}

/// `String(text ?? "").replace(/:\s*$/, "").trim()`: a question without its colon.
fn prompt_question(text: &str) -> String {
    let stripped = text
        .trim_end_matches(is_space)
        .strip_suffix(':')
        .unwrap_or(text);
    trim(stripped).to_string()
}

impl<A: Authenticator> AuthController<A> {
    pub fn new(authenticator: A) -> Self {
        Self {
            authenticator,
            input: String::new(),
            events: Vec::new(),
            timeout_ms: TIMEOUT_MS,
            lockout_interval_ms: 1000.0,
            state: State::Idle,
            failures: 0,
            lockout_remaining: 0,
            max_tries: false,
            pending: String::new(),
            prompt_text: String::new(),
            notice: String::new(),
            now: 0.0,
            timeout: None,
            lockout_timer: None,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    pub fn lockout_remaining(&self) -> u32 {
        self.lockout_remaining
    }

    pub fn accepts_input(&self) -> bool {
        accepts_input(self.state)
    }

    pub fn busy(&self) -> bool {
        self.state == State::Verifying
    }

    pub fn can_submit(&self) -> bool {
        can_submit(self.state, &self.input)
    }

    /// The bouncer's message.
    pub fn message(&self) -> String {
        let or = |text: &str, otherwise: &str| {
            if text.is_empty() {
                otherwise.to_string()
            } else {
                text.to_string()
            }
        };
        match self.state {
            State::Prompt => or(&self.prompt_text, "Enter your password"),
            State::Failed => or(
                &self.notice,
                if self.max_tries {
                    "Too many attempts"
                } else {
                    "Wrong password"
                },
            ),
            State::Error => or(&self.notice, "The password could not be checked"),
            State::LockedOut => {
                if self.lockout_remaining == 1 {
                    "Try again in 1 second".to_string()
                } else {
                    format!("Try again in {} seconds", self.lockout_remaining)
                }
            }
            _ => "Enter your password".to_string(),
        }
    }

    /// Whether the message tells of a failure.
    pub fn message_is_error(&self) -> bool {
        matches!(self.state, State::Failed | State::Error | State::LockedOut)
    }

    /// The timeout timer's interval; a running timer restarts with it.
    pub fn set_timeout_interval_ms(&mut self, interval: f64) {
        self.timeout_ms = interval;
        if self.timeout.is_some() {
            self.timeout = Some(self.now + interval);
        }
    }

    /// The lockout timer's interval; a running timer restarts with it.
    pub fn set_lockout_interval_ms(&mut self, interval: f64) {
        self.lockout_interval_ms = interval;
        if self.lockout_timer.is_some() {
            self.lockout_timer = Some(self.now + interval);
        }
    }

    // Sends what is typed. Returns whether an attempt started or went on.
    pub fn submit(&mut self) -> bool {
        if !can_submit(self.state, &self.input) {
            return false;
        }
        let answer = self.input.clone();
        self.notice.clear();
        self.max_tries = false;
        self.timeout = Some(self.now + self.timeout_ms);
        if self.state == State::Prompt {
            // The authenticator asked a further question: this answers it.
            self.state = State::Verifying;
            self.input.clear();
            self.authenticator.respond(&answer);
            return true;
        }
        self.authenticator.abort();
        self.pending = answer;
        self.state = State::Verifying;
        if !self.authenticator.start() {
            self.finish(AuthResult::Broken);
        }
        true
    }

    // Stops an attempt and clears the field, as when the bouncer closes. A lockout keeps running.
    pub fn cancel(&mut self) {
        let running = attempt_running(self.state);
        self.timeout = None;
        self.pending.clear();
        self.input.clear();
        if running {
            self.authenticator.abort();
        }
        if self.state != State::LockedOut && self.state != State::Succeeded {
            self.state = State::Idle;
        }
        self.notice.clear();
        self.prompt_text.clear();
    }

    // Forgets everything, for a new lock.
    pub fn reset(&mut self) {
        self.cancel();
        self.lockout_timer = None;
        self.failures = 0;
        self.lockout_remaining = 0;
        self.max_tries = false;
        self.state = State::Idle;
    }

    fn finish(&mut self, result: AuthResult) {
        let next = on_result(self.state, result, self.failures);
        if next.ignored {
            return;
        }
        self.timeout = None;
        self.pending.clear();
        self.input.clear();
        self.prompt_text.clear();
        self.failures = next.failures;
        self.max_tries = result == AuthResult::MaxTries;
        self.state = next.state;
        if next.unlock {
            self.notice.clear();
            self.events.push(AuthEvent::Unlocked);
            return;
        }
        if next.lockout > 0 {
            self.lockout_remaining = next.lockout;
            self.lockout_timer = Some(self.now + self.lockout_interval_ms);
        }
        self.events.push(AuthEvent::Rejected);
    }

    /// The authenticator's `prompted(text, isError, responseRequired)`.
    pub fn on_prompted(&mut self, text: &str, _is_error: bool, response_required: bool) {
        match on_prompt(self.state, !self.pending.is_empty(), response_required) {
            PromptAction::Respond => {
                let answer = std::mem::take(&mut self.pending);
                self.authenticator.respond(&answer);
            }
            PromptAction::Ask => {
                self.timeout = None;
                self.prompt_text = prompt_question(text);
                self.state = State::Prompt;
            }
            PromptAction::Inform if !trim(text).is_empty() => {
                self.notice = trim(text).to_string();
            }
            PromptAction::Inform | PromptAction::Ignore => {}
        }
    }

    /// The authenticator's `finished(result)`.
    pub fn on_finished(&mut self, result: AuthResult) {
        self.finish(result);
    }

    /// Lets `ms` pass on the virtual clock: the timers whose time comes fire, in order.
    pub fn advance(&mut self, ms: f64) {
        let end = self.now + ms;
        loop {
            let next = [self.timeout, self.lockout_timer]
                .into_iter()
                .flatten()
                .filter(|deadline| *deadline <= end)
                .fold(f64::INFINITY, f64::min);
            if !next.is_finite() {
                break;
            }
            self.now = next;
            if self.timeout == Some(next) {
                self.timeout = None;
                if attempt_running(self.state) {
                    self.authenticator.abort();
                    self.finish(AuthResult::Broken);
                }
            }
            if self.lockout_timer == Some(next) {
                self.lockout_timer = Some(next + self.lockout_interval_ms);
                self.lockout_remaining = self.lockout_remaining.saturating_sub(1);
                if self.lockout_remaining == 0 {
                    self.lockout_timer = None;
                    if self.state == State::LockedOut {
                        self.state = State::Idle;
                    }
                }
            }
        }
        self.now = end;
    }

    /// QtTest's `tryCompare` on the virtual clock: lets time pass in steps of 1 ms until the condition holds or
    /// `timeout` ms have passed; whether it holds.
    pub fn advance_until(&mut self, timeout: f64, condition: impl Fn(&Self) -> bool) -> bool {
        let mut waited = 0.0;
        while !condition(self) {
            if waited >= timeout {
                return false;
            }
            self.advance(1.0);
            waited += 1.0;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super as auth_flow;
    use super::{AuthController, AuthEvent, Authenticator};
    use serde_json::json;

    // Plays PAM's part: records what it is asked and answers when the test says so.
    #[derive(Default)]
    struct Mock {
        starts: u32,
        aborts: u32,
        active: bool,
        start_fails: bool,
        responses: Vec<String>,
    }

    impl Authenticator for Mock {
        fn start(&mut self) -> bool {
            self.starts += 1;
            self.active = !self.start_fails;
            !self.start_fails
        }

        fn respond(&mut self, text: &str) {
            self.responses.push(text.to_string());
        }

        fn abort(&mut self) {
            self.aborts += 1;
            self.active = false;
        }
    }

    type Controller = AuthController<Mock>;

    fn controller() -> Controller {
        let mut controller = AuthController::new(Mock::default());
        controller.reset();
        controller
    }

    fn type_text(controller: &mut Controller, text: &str) {
        controller.input = text.to_string();
    }

    fn ask(controller: &mut Controller, text: &str) {
        controller.on_prompted(text, false, true);
    }

    fn tell(controller: &mut Controller, text: &str, is_error: bool) {
        controller.on_prompted(text, is_error, false);
    }

    fn answer(controller: &mut Controller, result: auth_flow::AuthResult) {
        controller.authenticator.active = false;
        controller.on_finished(result);
    }

    fn count(controller: &Controller, event: AuthEvent) -> usize {
        controller
            .events
            .iter()
            .filter(|seen| **seen == event)
            .count()
    }

    #[test]
    fn starts_idle_and_takes_input() {
        let mut controller = controller();
        assert_eq!(controller.state(), auth_flow::IDLE);
        assert!(controller.accepts_input());
        assert!(!controller.can_submit());
        type_text(&mut controller, "secret");
        assert!(controller.can_submit());
    }

    #[test]
    fn empty_password_is_never_sent() {
        let mut controller = controller();
        assert!(!controller.submit());
        assert_eq!(controller.authenticator.starts, 0);
        assert_eq!(controller.state(), auth_flow::IDLE);
    }

    #[test]
    fn password_waits_for_the_question_then_is_dropped() {
        let mut controller = controller();
        type_text(&mut controller, "secret");
        assert!(controller.submit());
        assert_eq!(controller.state(), auth_flow::VERIFYING);
        assert!(controller.busy());
        assert!(!controller.accepts_input());
        assert_eq!(controller.authenticator.starts, 1);
        assert_eq!(controller.authenticator.responses.len(), 0);
        ask(&mut controller, "Password: ");
        assert_eq!(controller.authenticator.responses, ["secret"]);
        // A second question in the same attempt does not get the password again: it is asked of the user.
        ask(&mut controller, "Verification code: ");
        assert_eq!(controller.authenticator.responses.len(), 1);
        assert_eq!(controller.state(), auth_flow::PROMPT);
        assert_eq!(controller.message(), "Verification code");
    }

    #[test]
    fn success_unlocks() {
        let mut controller = controller();
        type_text(&mut controller, "secret");
        controller.submit();
        ask(&mut controller, "Password: ");
        answer(&mut controller, auth_flow::SUCCESS);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 1);
        assert_eq!(count(&controller, AuthEvent::Rejected), 0);
        assert_eq!(controller.state(), auth_flow::SUCCEEDED);
        assert_eq!(controller.input, "");
        assert!(!controller.accepts_input());
    }

    #[test]
    fn failure_rejects_and_allows_retry() {
        let mut controller = controller();
        type_text(&mut controller, "wrong-password");
        controller.submit();
        ask(&mut controller, "Password: ");
        answer(&mut controller, auth_flow::WRONG);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 0);
        assert_eq!(count(&controller, AuthEvent::Rejected), 1);
        assert_eq!(controller.state(), auth_flow::FAILED);
        assert!(controller.message_is_error());
        assert_eq!(controller.message(), "Wrong password");
        assert_eq!(controller.input, "");
        assert_eq!(controller.failures(), 1);
        assert!(controller.accepts_input());

        type_text(&mut controller, "secret");
        assert!(controller.submit());
        assert_eq!(controller.authenticator.starts, 2);
        ask(&mut controller, "Password: ");
        assert_eq!(
            controller.authenticator.responses,
            ["wrong-password", "secret"]
        );
        answer(&mut controller, auth_flow::SUCCESS);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 1);
        assert_eq!(controller.failures(), 0);
    }

    #[test]
    fn further_question_is_answered_by_the_next_submit() {
        let mut controller = controller();
        type_text(&mut controller, "secret");
        controller.submit();
        ask(&mut controller, "Password: ");
        ask(&mut controller, "Code: ");
        assert!(controller.accepts_input());
        type_text(&mut controller, "123456");
        assert!(controller.submit());
        // The answer goes to the running conversation instead of starting a new one.
        assert_eq!(controller.authenticator.starts, 1);
        assert_eq!(controller.authenticator.responses, ["secret", "123456"]);
        assert_eq!(controller.state(), auth_flow::VERIFYING);
        answer(&mut controller, auth_flow::SUCCESS);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 1);
    }

    #[test]
    fn authenticator_notice_is_shown_with_the_failure() {
        let mut controller = controller();
        type_text(&mut controller, "wrong-password");
        controller.submit();
        tell(
            &mut controller,
            "The account is locked due to 3 failed logins.",
            true,
        );
        ask(&mut controller, "Password: ");
        answer(&mut controller, auth_flow::WRONG);
        assert_eq!(
            controller.message(),
            "The account is locked due to 3 failed logins."
        );
    }

    #[test]
    fn max_tries_counts_as_failure() {
        let mut controller = controller();
        type_text(&mut controller, "wrong-password");
        controller.submit();
        answer(&mut controller, auth_flow::MAX_TRIES);
        assert_eq!(controller.state(), auth_flow::FAILED);
        assert_eq!(controller.message(), "Too many attempts");
        assert_eq!(count(&controller, AuthEvent::Unlocked), 0);
    }

    #[test]
    fn broken_check_is_an_error_and_can_be_retried() {
        let mut controller = controller();
        type_text(&mut controller, "secret");
        controller.submit();
        answer(&mut controller, auth_flow::BROKEN);
        assert_eq!(controller.state(), auth_flow::ERROR);
        assert_eq!(count(&controller, AuthEvent::Rejected), 1);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 0);
        // An error is not a wrong password.
        assert_eq!(controller.failures(), 0);
        type_text(&mut controller, "secret");
        assert!(controller.submit());
    }

    #[test]
    fn authenticator_that_cannot_start_is_an_error() {
        let mut controller = controller();
        controller.authenticator.start_fails = true;
        type_text(&mut controller, "secret");
        controller.submit();
        assert_eq!(controller.state(), auth_flow::ERROR);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 0);
    }

    #[test]
    fn stray_results_are_ignored() {
        let mut controller = controller();
        // A success nobody asked for does not unlock.
        answer(&mut controller, auth_flow::SUCCESS);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 0);
        assert_eq!(controller.state(), auth_flow::IDLE);
        // Nor one arriving after the attempt was cancelled.
        type_text(&mut controller, "secret");
        controller.submit();
        controller.cancel();
        answer(&mut controller, auth_flow::SUCCESS);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 0);
        assert_eq!(controller.state(), auth_flow::IDLE);
        // Nor a question outside an attempt.
        ask(&mut controller, "Password: ");
        assert_eq!(controller.authenticator.responses.len(), 0);
    }

    #[test]
    fn no_second_submit_while_checking() {
        let mut controller = controller();
        type_text(&mut controller, "secret");
        controller.submit();
        type_text(&mut controller, "other");
        assert!(!controller.submit());
        assert_eq!(controller.authenticator.starts, 1);
    }

    #[test]
    fn cancel_aborts_and_clears() {
        let mut controller = controller();
        type_text(&mut controller, "secret");
        controller.submit();
        controller.cancel();
        assert!(controller.authenticator.aborts >= 1);
        assert_eq!(controller.state(), auth_flow::IDLE);
        assert_eq!(controller.input, "");
    }

    #[test]
    fn lockout_after_five_failures() {
        let mut controller = controller();
        for _ in 0..5 {
            type_text(&mut controller, "wrong-password");
            assert!(controller.submit());
            ask(&mut controller, "Password: ");
            answer(&mut controller, auth_flow::WRONG);
        }
        assert_eq!(controller.state(), auth_flow::LOCKED_OUT);
        assert_eq!(controller.lockout_remaining(), 30);
        assert!(!controller.accepts_input());
        type_text(&mut controller, "secret");
        assert!(!controller.submit());
        assert_eq!(controller.authenticator.starts, 5);
        // Cancelling does not end the lockout.
        controller.cancel();
        assert_eq!(controller.state(), auth_flow::LOCKED_OUT);
        assert_eq!(controller.message(), "Try again in 30 seconds");
    }

    #[test]
    fn lockout_ends_after_its_time() {
        let mut controller = controller();
        for _ in 0..5 {
            type_text(&mut controller, "wrong-password");
            controller.submit();
            answer(&mut controller, auth_flow::WRONG);
        }
        controller.set_lockout_interval_ms(10.0);
        assert!(
            controller.advance_until(2000.0, |controller| controller.state() == auth_flow::IDLE)
        );
        assert_eq!(controller.lockout_remaining(), 0);
        controller.set_lockout_interval_ms(1000.0);
        type_text(&mut controller, "secret");
        assert!(controller.submit());
    }

    #[test]
    fn hanging_check_times_out() {
        let mut controller = controller();
        controller.set_timeout_interval_ms(20.0);
        type_text(&mut controller, "secret");
        controller.submit();
        ask(&mut controller, "Password: ");
        assert!(
            controller.advance_until(2000.0, |controller| controller.state() == auth_flow::ERROR)
        );
        assert!(controller.authenticator.aborts >= 1);
        assert_eq!(count(&controller, AuthEvent::Unlocked), 0);
        controller.set_timeout_interval_ms(auth_flow::TIMEOUT_MS);
    }

    #[test]
    fn reset_forgets_failures() {
        let mut controller = controller();
        type_text(&mut controller, "wrong-password");
        controller.submit();
        answer(&mut controller, auth_flow::WRONG);
        controller.reset();
        assert_eq!(controller.failures(), 0);
        assert_eq!(controller.state(), auth_flow::IDLE);
    }

    #[test]
    fn flow_functions() {
        assert_eq!(
            auth_flow::on_prompt(auth_flow::IDLE, true, true).as_str(),
            "ignore"
        );
        assert_eq!(
            auth_flow::on_prompt(auth_flow::VERIFYING, true, true).as_str(),
            "respond"
        );
        assert_eq!(
            auth_flow::on_prompt(auth_flow::VERIFYING, false, true).as_str(),
            "ask"
        );
        assert_eq!(
            auth_flow::on_prompt(auth_flow::VERIFYING, true, false).as_str(),
            "inform"
        );
        assert!(!auth_flow::on_result(auth_flow::FAILED, auth_flow::SUCCESS, 0).unlock);
        assert!(auth_flow::on_result(auth_flow::VERIFYING, auth_flow::SUCCESS, 2).unlock);
        assert_eq!(auth_flow::lockout_seconds(4), 0);
        assert_eq!(auth_flow::lockout_seconds(5), 30);
        assert_eq!(auth_flow::lockout_seconds(10), 30);
    }

    #[test]
    fn caps_lock() {
        assert_eq!(auth_flow::caps_lock_from_key("A", false), Some(true));
        assert_eq!(auth_flow::caps_lock_from_key("a", false), Some(false));
        assert_eq!(auth_flow::caps_lock_from_key("a", true), Some(true));
        assert_eq!(auth_flow::caps_lock_from_key("A", true), Some(false));
        assert_eq!(auth_flow::caps_lock_from_key("1", false), None);
        assert_eq!(auth_flow::caps_lock_from_key("", false), None);
        assert_eq!(auth_flow::caps_lock_from_key("Ä", false), Some(true));
        let devices = json!({ "keyboards": [{ "name": "a", "capsLock": false, "main": false }, { "name": "b", "capsLock": true, "main": true }] });
        assert_eq!(
            auth_flow::caps_lock_from_devices(&devices.to_string()),
            Some(true)
        );
        let any = json!({ "keyboards": [{ "capsLock": false }, { "capsLock": true }] });
        assert_eq!(
            auth_flow::caps_lock_from_devices(&any.to_string()),
            Some(true)
        );
        assert_eq!(auth_flow::caps_lock_from_devices("{}"), None);
        assert_eq!(auth_flow::caps_lock_from_devices("not json"), None);
    }

    // `String(text).replace(/:\s*$/, "").trim()`
    #[test]
    fn prompt_question_without_its_colon() {
        assert_eq!(
            super::prompt_question("Verification code: "),
            "Verification code"
        );
        assert_eq!(super::prompt_question("Code:"), "Code");
        assert_eq!(super::prompt_question("  Name: x "), "Name: x");
    }
}
