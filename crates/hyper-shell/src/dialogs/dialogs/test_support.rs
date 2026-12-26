// hyper-shell, no QML counterpart: what the dialogs' unit tests share: a headless shell and window on a fixed screen,
// dialog windows drawn into it, typed text, and the log lines a test thread wrote (to check that no secret is logged).
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;
use std::time::Duration;

use hypertk::core::geom::Size;
use hypertk::input::Keysym;
use hypertk::testing::HeadlessWindow;

use crate::context::{HeadlessOptions, Shell, ShellContext};
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::dialogs::dialog_window::DialogWindow;

/// A duration in ms.
pub(crate) fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A headless shell on one screen with a pointer and a keyboard.
pub(crate) fn shell() -> Shell {
    ShellContext::headless(HeadlessOptions {
        input: Some(r#"{"pointer": true, "keyboard": true}"#.into()),
        ..HeadlessOptions::default()
    })
}

/// A headless window the size of the screen, and the screen's profile.
pub(crate) struct Host {
    pub shell: Shell,
    pub window: HeadlessWindow,
    pub profile: Rc<ScreenProfile>,
}

pub(crate) fn host() -> Host {
    let shell = shell();
    let profile = ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
    let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
    window.keyboard_focus(true);
    Host {
        shell,
        window,
        profile,
    }
}

impl Host {
    /// A dialog window drawn into the host's window.
    pub(crate) fn dialog_window(&self) -> Rc<DialogWindow> {
        DialogWindow::headless(
            &self.shell,
            self.profile.clone(),
            &self.window.content_item(),
        )
    }

    /// Draws a frame at `t` ms.
    pub(crate) fn frame(&self, t: u64) {
        self.window.frame(ms(t));
    }
}

/// Runs the thread's event loop for `duration` ms when it has one (the dialogs' fade-out timers fire).
pub(crate) fn run_for(duration: u64) {
    let Some(event_loop) = hypertk::core::EventLoop::current() else {
        return;
    };
    let end = std::time::Instant::now() + ms(duration);
    while std::time::Instant::now() < end {
        event_loop
            .dispatch(Some(ms(10)))
            .expect("the loop dispatches");
    }
}

/// Types `text` one key per character from `at` ms.
pub(crate) fn type_text(window: &HeadlessWindow, text: &str, at: u64) {
    for (index, c) in text.chars().enumerate() {
        let typed = c.to_string();
        window.press_key(
            Keysym(u32::from(c)),
            0,
            Some(&typed),
            ms(at + index as u64 * 10),
        );
    }
}

/// A logger that keeps each thread's lines for that thread's test.
struct Capture;

thread_local! {
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = format!("{} {}: {}", record.level(), record.target(), record.args());
        LINES.with(|lines| lines.borrow_mut().push(line));
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture;
static INSTALL: Once = Once::new();

/// Starts keeping this thread's log lines; false when another logger was installed first (the lines are not seen).
pub(crate) fn capture_logs() -> bool {
    INSTALL.call_once(|| {
        if log::set_logger(&CAPTURE).is_ok() {
            log::set_max_level(log::LevelFilter::Trace);
        }
    });
    LINES.with(|lines| lines.borrow_mut().clear());
    // A probe line tells whether this logger is the one in use.
    log::trace!("dialogs test: capture");
    LINES.with(|lines| !lines.borrow().is_empty())
}

/// The lines this thread logged since `capture_logs`.
pub(crate) fn captured_logs() -> Vec<String> {
    LINES.with(|lines| lines.borrow().clone())
}

/// Asserts that no captured line contains `secret` (and says when the logs could not be captured).
pub(crate) fn assert_not_logged(captured: bool, secret: &str) {
    if !captured {
        println!("skipped: another logger is installed, the log lines are not seen");
        return;
    }
    let lines = captured_logs();
    assert!(
        lines.iter().all(|line| !line.contains(secret)),
        "a secret in the log: {lines:?}"
    );
}
