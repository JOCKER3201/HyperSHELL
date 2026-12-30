// hyper-shell, no QML counterpart: what the connectivity pages' unit tests share: the thread's event loop with bounded
// waits, a window stand-in that records messages and answers dialogs, a program runner that runs stand-in programs
// the test wrote, and services over a fixture root (docs/SETTINGS.md section 13).
//
// Owner: settings-connectivity.

#![allow(dead_code, reason = "each test module uses part of the helpers")]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use hypertk::core::EventLoop;
use hypertk_dbus::Secret;

use crate::frame::overlay::{PromptSpec, PromptValue};
use crate::services::{ServiceConfig, Services};

use super::form::{FormSpec, FormValue};
use super::support::{ProgramDone, Runner, Ui};

/// A tag for a private bus, unique within the test binary (the bus wants 1 to 8 bytes of `[a-z0-9]`).
pub(crate) fn bus_tag() -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    format!(
        "c{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    )
}

/// The thread's event loop.
pub(crate) fn event_loop() -> EventLoop {
    EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
}

/// Runs the loop until `done` holds, at most `limit`; panics with `what` after that.
pub(crate) fn run_until(
    event_loop: &EventLoop,
    limit: Duration,
    what: &str,
    done: impl Fn() -> bool,
) {
    let deadline = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}

/// Runs the loop for `duration`.
pub(crate) fn run_for(event_loop: &EventLoop, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}

/// Services on a fresh fixture root under the target directory, on this thread's loop.
pub(crate) fn services(name: &str, event_loop: &EventLoop) -> (Rc<Services>, PathBuf) {
    let dir = crate::testing::tmp_dir(name);
    let config = ServiceConfig::headless(&dir);
    (Services::new(config, Some(event_loop.clone())), dir)
}

/// Writes an executable stand-in program.
pub(crate) fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    std::fs::create_dir_all(dir).expect("the program's directory");
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("the program");
    let mut permissions = std::fs::metadata(&path).expect("the program").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("the program's mode");
    path
}

/// What a prompt is answered with.
pub(crate) enum Answer {
    Text(&'static str),
    Secret(&'static str),
    /// A choice field's selected option (forms only).
    Choice(usize),
}

/// A window stand-in: records toasts, prompts and confirmations, and answers them as the test said.
#[derive(Default)]
pub(crate) struct FakeUi {
    pub toasts: RefCell<Vec<String>>,
    pub prompts: RefCell<Vec<PromptSpec>>,
    pub forms: RefCell<Vec<FormSpec>>,
    pub confirms: RefCell<Vec<(String, String)>>,
    pub choosers: RefCell<Vec<String>>,
    files: RefCell<VecDeque<Option<PathBuf>>>,
    answers: RefCell<VecDeque<Option<Vec<Answer>>>>,
    accept_confirms: RefCell<bool>,
}

impl FakeUi {
    pub fn new() -> Rc<FakeUi> {
        Rc::new(FakeUi::default())
    }

    /// The next prompt is answered with these (`None`: Cancel).
    pub fn answer(&self, answers: Option<Vec<Answer>>) {
        self.answers.borrow_mut().push_back(answers);
    }

    /// The next file chooser is answered with this path (`None`: Cancel).
    pub fn choose(&self, file: Option<PathBuf>) {
        self.files.borrow_mut().push_back(file);
    }

    /// Whether confirmations are accepted.
    pub fn accept(&self, accept: bool) {
        *self.accept_confirms.borrow_mut() = accept;
    }

    pub fn last_toast(&self) -> Option<String> {
        self.toasts.borrow().last().cloned()
    }
}

impl Ui for FakeUi {
    fn toast(&self, text: &str) {
        self.toasts.borrow_mut().push(text.to_owned());
    }

    fn confirm(
        &self,
        title: &str,
        text: &str,
        _accept: &str,
        _danger: bool,
        on_accept: Box<dyn FnOnce()>,
    ) {
        self.confirms
            .borrow_mut()
            .push((title.to_owned(), text.to_owned()));
        if *self.accept_confirms.borrow() {
            on_accept();
        }
    }

    fn prompt(&self, spec: PromptSpec, on_done: Box<dyn FnOnce(Option<Vec<PromptValue>>)>) {
        self.prompts.borrow_mut().push(spec);
        let answer = self.answers.borrow_mut().pop_front().flatten();
        on_done(answer.map(|answers| {
            answers
                .into_iter()
                .map(|answer| match answer {
                    Answer::Text(text) => PromptValue::Text(text.to_owned()),
                    Answer::Secret(text) => PromptValue::Secret(Secret::copy_from(text)),
                    Answer::Choice(_) => panic!("a prompt has no choice fields"),
                })
                .collect()
        }));
    }

    fn choose_file(&self, title: &str, on_done: Box<dyn FnOnce(Option<PathBuf>)>) {
        self.choosers.borrow_mut().push(title.to_owned());
        on_done(self.files.borrow_mut().pop_front().flatten());
    }

    fn form(&self, spec: FormSpec, on_done: Box<dyn FnOnce(Option<Vec<FormValue>>)>) {
        self.forms.borrow_mut().push(spec);
        let answer = self.answers.borrow_mut().pop_front().flatten();
        on_done(answer.map(|answers| {
            answers
                .into_iter()
                .map(|answer| match answer {
                    Answer::Text(text) => FormValue::Text(text.to_owned()),
                    Answer::Secret(text) => FormValue::Secret(Secret::copy_from(text)),
                    Answer::Choice(index) => FormValue::Choice(index),
                })
                .collect()
        }));
    }
}

/// Runs programs directly (cleared environment, `PATH`, `LANG=C`), recording every command line.
#[derive(Default)]
pub(crate) struct DirectRunner {
    pub log: RefCell<Vec<String>>,
}

impl DirectRunner {
    pub fn new() -> Rc<DirectRunner> {
        Rc::new(DirectRunner::default())
    }
}

impl Runner for DirectRunner {
    fn run(&self, program: &str, args: &[&str], env: &[(&str, &str)], done: ProgramDone) {
        self.log
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        let output = Command::new(program)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .output();
        done(output);
    }
}

// ---- operating a headless window --------------------------------------------------------------------------------

use hypertk::Item;
use hypertk::core::geom::Point;
use hypertk::input::{DeviceClass, MotionAction};
use hypertk::testing::HeadlessWindow;

use crate::page::PageContext;
use crate::services::BusAddress;

/// Mouse and keyboard on a headless window (as the controls' tests drive theirs).
pub(crate) struct Driver {
    pub window: HeadlessWindow,
    time: std::cell::Cell<u64>,
}

impl Driver {
    pub fn new(window: HeadlessWindow) -> Driver {
        Driver {
            window,
            time: std::cell::Cell::new(0),
        }
    }

    fn tick(&self, ms: u64) -> Duration {
        self.time.set(self.time.get() + ms);
        Duration::from_millis(self.time.get())
    }

    /// Lays out and draws one frame.
    pub fn frame(&self) {
        let time = self.tick(16);
        self.window.frame(time);
    }

    /// A mouse click at a window point.
    pub fn click_at(&self, at: Point) {
        let time = self.tick(50);
        self.window
            .motion(MotionAction::Down, DeviceClass::Mouse, at, time);
        let time = self.tick(50);
        self.window
            .motion(MotionAction::Up, DeviceClass::Mouse, at, time);
        self.frame();
    }

    /// A click on an item's centre.
    pub fn click(&self, item: &Item) {
        self.frame();
        hypertk::settle();
        self.click_at(item.window_bounds().center());
    }

    /// Presses a key with modifiers (xkb bits).
    pub fn key(&self, keysym: hypertk::input::Keysym, mods: u32) {
        let time = self.tick(20);
        self.window.press_key(keysym, mods, None, time);
        self.frame();
    }

    /// Types text (one key per character) into the focused item.
    pub fn type_text(&self, text: &str) {
        for c in text.chars() {
            let time = self.tick(20);
            self.window.press_key(
                hypertk::input::Keysym(c as u32),
                0,
                Some(&c.to_string()),
                time,
            );
        }
        self.frame();
    }
}

/// The items under `root` (itself included) whose accessible name is `name`, in tree order.
pub(crate) fn find_all(root: &Item, name: &str) -> Vec<Item> {
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        if item.accessible().name.get_untracked() == name {
            found.push(item.clone());
        }
        let mut children = item.children();
        children.reverse();
        stack.extend(children);
    }
    found
}

/// The first item under `root` whose accessible name is `name`.
pub(crate) fn find(root: &Item, name: &str) -> Option<Item> {
    find_all(root, name).into_iter().next()
}

/// A copy of `base` whose services reach `bus` as the system bus on this thread's loop (and, with `pipewire`, that
/// PipeWire socket): the window's overlay is shared.
pub(crate) fn page_on(
    bus: Option<&hypertk_dbus::testing::PrivateBus>,
    pipewire: Option<&std::path::Path>,
    base: &Rc<PageContext>,
    name: &str,
) -> Rc<PageContext> {
    let dir = crate::testing::tmp_dir(name);
    let mut config = ServiceConfig::headless(&dir);
    if let Some(bus) = bus {
        config.system_bus = BusAddress::Address(bus.address().to_owned());
    }
    if let Some(socket) = pipewire {
        config.pipewire = hypertk_pipewire::ConnectOptions {
            remote: Some(socket.display().to_string()),
            ..hypertk_pipewire::ConnectOptions::default()
        };
    }
    let services = Services::new(config, Some(event_loop()));
    Rc::new(PageContext {
        store: base.store.clone(),
        compositor: base.compositor.clone(),
        services,
        theme: base.theme.clone(),
        style: base.style.clone(),
        overlay: base.overlay.clone(),
        navigator: base.navigator.clone(),
        app: base.app.clone(),
        clock: base.clock.clone(),
    })
}

/// [`page_on`] with a private bus as the session bus too.
pub(crate) fn page_on_session(
    system: &hypertk_dbus::testing::PrivateBus,
    session: &hypertk_dbus::testing::PrivateBus,
    base: &Rc<PageContext>,
    name: &str,
) -> Rc<PageContext> {
    let dir = crate::testing::tmp_dir(name);
    let mut config = ServiceConfig::headless(&dir);
    config.system_bus = BusAddress::Address(system.address().to_owned());
    config.session_bus = BusAddress::Address(session.address().to_owned());
    let services = Services::new(config, Some(event_loop()));
    Rc::new(PageContext {
        store: base.store.clone(),
        compositor: base.compositor.clone(),
        services,
        theme: base.theme.clone(),
        style: base.style.clone(),
        overlay: base.overlay.clone(),
        navigator: base.navigator.clone(),
        app: base.app.clone(),
        clock: base.clock.clone(),
    })
}

/// The first item under `root` that has `role` and, when given, whose accessible name is `name`.
pub(crate) fn find_role(
    root: &Item,
    role: hypertk::a11y::Role,
    name: Option<&str>,
) -> Option<Item> {
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        let accessible = item.accessible();
        if accessible.role.get_untracked() == role
            && name.is_none_or(|name| accessible.name.get_untracked() == name)
        {
            return Some(item);
        }
        let mut children = item.children();
        children.reverse();
        stack.extend(children);
    }
    None
}

/// The first item under `root` whose accessible description is `description` (a list row's hint).
pub(crate) fn find_described(root: &Item, description: &str) -> Option<Item> {
    let mut stack = vec![root.clone()];
    while let Some(item) = stack.pop() {
        if item.accessible().description.get_untracked() == description {
            return Some(item);
        }
        let mut children = item.children();
        children.reverse();
        stack.extend(children);
    }
    None
}

/// Presses an item as the accessibility action `Click` does (the item's own `clicked`).
pub(crate) fn press(item: &Item) {
    item.accessible().activated.emit(());
}
