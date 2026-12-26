// Ported from hyper-shell (Apache-2.0):
//   Core/TailscaleState.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the tailscale program stays (PORT-MAP section 3), run through hypertk-svc-desktop's processes with the QML's
// `sh -c` guard; `Qt.openUrlExternally(url)` is the default application of `x-scheme-handler/<scheme>`
// (hypertk-svc-desktop's mimeapps and launch), else `xdg-open URL` (`DesktopEntries::open_url`).
//
// Owner: p2-core.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::tailscale_status::{self, State};
use hypertk::{Memo, Prop, Subscription, Timer};
use serde_json::Value;

use crate::context::Shell;
use crate::core::nm_connections::commands::{self, Command};
use crate::services::desktop_entries::DesktopEntries;

/// Tailscale, for the Tailscale tile and its details.
pub struct TailscaleState {
    /// `program`: `HYPER_SHELL_TAILSCALE`, else `tailscale`.
    pub program: String,
    /// `available`: the program answered with a status.
    pub available: Prop<bool>,
    /// `programPresent`.
    pub program_present: Prop<bool>,
    /// `raw`: the parsed status.
    pub raw: Prop<Option<Value>>,
    /// `state`: `tailscaleStatus.summary(raw)`.
    pub state: Memo<State>,
    /// `connected`.
    pub connected: Memo<bool>,
    /// `needsLogin`.
    pub needs_login: Memo<bool>,
    /// `onlineCount`.
    pub online_count: Memo<usize>,
    /// `lastError`.
    pub last_error: Prop<String>,
    /// `watched`: set by the tile.
    pub watched: Prop<bool>,
    /// `action`: "" for none, "connect", "disconnect" or "login".
    pub action: Prop<String>,
    /// `busy`.
    pub busy: Memo<bool>,
    /// `authUrl`.
    pub auth_url: Prop<String>,
    /// `Qt.openUrlExternally`.
    opener: Rc<dyn Fn(&str)>,
    /// The reader runs.
    reading: Cell<bool>,
    timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<TailscaleState>,
}

impl TailscaleState {
    /// The singleton (`ShellContext::tailscale_state`); reads at once.
    pub fn new(shell: &Shell) -> Rc<TailscaleState> {
        let opener: Rc<dyn Fn(&str)> = if shell.app.is_some() {
            let desktop_entries: Rc<DesktopEntries> = shell.services.desktop_entries.clone();
            Rc::new(move |url: &str| {
                if let Err(error) = desktop_entries.open_url(url) {
                    log::warn!("quick settings: Tailscale could not open {url}: {error}");
                }
            })
        } else {
            // A headless context (tests) opens nothing.
            Rc::new(|url: &str| log::debug!("quick settings: headless, not opening {url}"))
        };
        TailscaleState::with(shell.hooks.tailscale.clone(), opener)
    }

    /// The singleton with `HYPER_SHELL_TAILSCALE`'s value and `Qt.openUrlExternally` (tests).
    pub(crate) fn with(program: Option<String>, opener: Rc<dyn Fn(&str)>) -> Rc<TailscaleState> {
        let available = Prop::new(false);
        let program_present = Prop::new(true);
        let raw: Prop<Option<Value>> = Prop::new(None);
        let state = {
            let raw = raw.clone();
            Memo::new(move || {
                raw.with(|raw| tailscale_status::summary(raw.as_ref().unwrap_or(&Value::Null)))
            })
        };
        let connected = {
            let (available, state) = (available.clone(), state.clone());
            Memo::new(move || available.get() && state.with(|state| state.connected))
        };
        let needs_login = {
            let (available, state) = (available.clone(), state.clone());
            Memo::new(move || available.get() && state.with(|state| state.needs_login))
        };
        let online_count = {
            let state = state.clone();
            Memo::new(move || state.with(|state| state.online_count))
        };
        let action = Prop::new(String::new());
        let busy = {
            let action = action.clone();
            Memo::new(move || action.with(|action| !action.is_empty()))
        };
        let watched = Prop::new(false);
        let timer = Timer::new();
        timer.repeat.set(true);
        {
            let busy = busy.clone();
            timer
                .interval
                .bind(move || Duration::from_millis(if busy.get() { 1000 } else { 5000 }));
        }
        {
            let (present, watched, busy) = (program_present.clone(), watched.clone(), busy.clone());
            timer
                .running
                .bind(move || present.get() && (watched.get() || busy.get()));
        }
        let this = Rc::new_cyclic(|this: &Weak<TailscaleState>| TailscaleState {
            program: program.unwrap_or_else(|| "tailscale".to_owned()),
            available,
            program_present,
            raw,
            state,
            connected,
            needs_login,
            online_count,
            last_error: Prop::new(String::new()),
            watched,
            action,
            busy,
            auth_url: Prop::new(String::new()),
            opener,
            reading: Cell::new(false),
            timer,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        let mut subscriptions = Vec::new();
        {
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.timer.triggered.connect(move |()| {
                if let Some(this) = weak.upgrade() {
                    this.refresh();
                }
            }));
        }
        {
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.connected.on_change(move |&connected| {
                if connected && let Some(this) = weak.upgrade() {
                    this.auth_url.set(String::new());
                }
            }));
        }
        {
            let weak = Rc::downgrade(&this);
            subscriptions.push(this.watched.on_change(move |&watched| {
                if watched && let Some(this) = weak.upgrade() {
                    this.refresh();
                }
            }));
        }
        *this.subscriptions.borrow_mut() = subscriptions;
        this.refresh();
        this
    }

    /// `refresh()`.
    pub fn refresh(&self) {
        if !self.program_present.get_untracked() || self.reading.replace(true) {
            return;
        }
        let weak = self.this.clone();
        let started = commands::run(
            Command::new(commands::guarded(tailscale_status::status_command(
                &self.program,
            ))),
            move |finished| {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                this.reading.set(false);
                let parsed: Option<Value> = serde_json::from_str(&finished.stdout_text()).ok();
                let available = parsed
                    .as_ref()
                    .is_some_and(|parsed| parsed.get("BackendState").is_some_and(Value::is_string));
                hypertk::batch(|| {
                    this.available.set(available);
                    this.raw.set(if available { parsed } else { None });
                    if finished.code == 127 {
                        this.program_present.set(false);
                        this.available.set(false);
                    }
                });
            },
        );
        if let Err(error) = started {
            log::debug!("quick settings: {}: {error}", self.program);
            self.reading.set(false);
        }
    }

    /// `fail(what, error)`.
    fn fail(&self, what: &str, error: &str) {
        self.last_error.set(error.to_owned());
        log::warn!("quick settings: Tailscale could not {what}: {error}");
    }

    /// `start(command, what)`: an action (none while one runs), its lines heard as they come.
    fn start(&self, argv: Vec<String>, what: &str) {
        if self.busy.get_untracked() {
            return;
        }
        hypertk::batch(|| {
            self.last_error.set(String::new());
            self.action.set(what.to_owned());
        });
        let said: Rc<RefCell<String>> = Rc::default();
        let mut command = Command::new(commands::guarded(argv));
        {
            let weak = self.this.clone();
            command.on_stdout_line = Some(Box::new(move |line| {
                if let Some(this) = weak.upgrade() {
                    this.heard(line);
                }
            }));
        }
        {
            let (weak, said) = (self.this.clone(), said.clone());
            command.on_stderr_line = Some(Box::new(move |line| {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    *said.borrow_mut() = trimmed.to_owned();
                }
                if let Some(this) = weak.upgrade() {
                    this.heard(line);
                }
            }));
        }
        let weak = self.this.clone();
        let what_owned = what.to_owned();
        let started = commands::run(command, move |finished| {
            let Some(this) = weak.upgrade() else {
                return;
            };
            this.action.set(String::new());
            if finished.code != 0 {
                let said = said.borrow().clone();
                let error = if said.is_empty() {
                    format!("exit status {}", finished.code)
                } else {
                    said
                };
                this.fail(&what_owned, &error);
            }
            this.refresh();
        });
        if let Err(error) = started {
            self.action.set(String::new());
            self.fail(what, &error.to_string());
            self.refresh();
        }
    }

    /// `toggle()`: the tile.
    pub fn toggle(&self) {
        if self.busy.get_untracked() {
            let url = self.auth_url.get_untracked();
            if !url.is_empty() {
                self.open(&url);
            }
            return;
        }
        if self.needs_login.get_untracked() {
            self.login();
        } else {
            self.set_connected(!self.connected.get_untracked());
        }
    }

    /// `setConnected(on)`.
    pub fn set_connected(&self, on: bool) {
        self.start(
            tailscale_status::connect_command(&self.program, on),
            if on { "connect" } else { "disconnect" },
        );
    }

    /// `login()`.
    pub fn login(&self) {
        self.auth_url.set(String::new());
        self.start(tailscale_status::login_command(&self.program), "login");
    }

    /// `heard(line)`: a line the program printed; a login page it names is opened once.
    pub fn heard(&self, line: &str) {
        let url = tailscale_status::login_url(line);
        if url.is_empty() || url == self.auth_url.get_untracked() {
            return;
        }
        self.auth_url.set(url.clone());
        log::info!("quick settings: Tailscale asks for a login at {url}");
        self.open(&url);
    }

    /// `Qt.openUrlExternally(url)`.
    fn open(&self, url: &str) {
        (self.opener)(url);
    }
}

#[cfg(test)]
mod tests;
