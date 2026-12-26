// Ported from hyper-shell (Apache-2.0):
//   Core/Radios.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: native: `/dev/rfkill` through hypertk-svc-hardware's `Rfkill` (its events replace the 2 s poll; a refused write
// is logged with the QML's text and the state read back); `devices` are its devices as `rfkill_output::Device`s (soft
// and hard blocked as booleans, the type's rfkill name). Fallback (docs/SHELL.md, "Native replacements"): with
// `HYPER_SHELL_RFKILL` set, or when `/dev/rfkill` cannot be opened, the QML's `rfkill -J` and `rfkill block|unblock
// all` through hypertk-svc-desktop's processes, polled every 2 s while watched.
//
// Owner: p2-core.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::rfkill_output::{self, Device};
use hypertk::{Memo, Prop, Subscription, Timer};
use hypertk_svc_hardware::{Rfkill, RfkillDevice, Roots};

use crate::context::Shell;
use crate::core::nm_connections::commands::{self, Command};

/// The radios' kill switches, for the Airplane mode tile.
pub struct Radios {
    /// `program`: `HYPER_SHELL_RFKILL`, else `rfkill` (the fallback's program).
    pub program: String,
    /// `devices`: `[{id, type, device, soft, hard}]`.
    pub devices: Prop<Vec<Device>>,
    /// `available`: there is a wireless radio to switch off.
    pub available: Memo<bool>,
    /// `airplaneMode`.
    pub airplane_mode: Memo<bool>,
    /// `watched`: set by the tile while a shade shows it.
    pub watched: Prop<bool>,
    /// `lastError`.
    pub last_error: Prop<String>,
    /// `/dev/rfkill` and its subscription; `None` on the QML's path.
    rfkill: RefCell<Option<(Rfkill, hypertk_svc_hardware::Subscription)>>,
    /// The reader runs (`reader.running`).
    reading: Cell<bool>,
    timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<Radios>,
}

impl Radios {
    /// The singleton (`ShellContext::radios`); reads at once (`Component.onCompleted: refresh()`).
    pub fn new(shell: &Shell) -> Rc<Radios> {
        let rfkill = match &shell.hooks.rfkill {
            Some(_) => None,
            None if shell.app.is_none() => None,
            None => match Rfkill::open(&Roots::default()) {
                Ok(rfkill) => Some(rfkill),
                Err(error) => {
                    log::debug!("quick settings: /dev/rfkill: {error}; using rfkill");
                    None
                }
            },
        };
        Radios::with(shell.hooks.rfkill.clone(), rfkill)
    }

    /// The singleton on `rfkill` (native), else on the program (tests).
    pub(crate) fn with(program: Option<String>, rfkill: Option<Rfkill>) -> Rc<Radios> {
        let devices: Prop<Vec<Device>> = Prop::new(Vec::new());
        let available = {
            let devices = devices.clone();
            Memo::new(move || devices.with(|devices| rfkill_output::has_radios(devices)))
        };
        let airplane_mode = {
            let devices = devices.clone();
            Memo::new(move || devices.with(|devices| rfkill_output::airplane_mode(devices)))
        };
        let watched = Prop::new(false);
        let timer = Timer::with_interval(Duration::from_millis(2000));
        timer.repeat.set(true);
        let native = rfkill.is_some();
        if !native {
            // The QML's poll, only on the command line path.
            let watched = watched.clone();
            timer.running.bind(move || watched.get());
        }
        let this = Rc::new_cyclic(|this: &Weak<Radios>| Radios {
            program: program.unwrap_or_else(|| "rfkill".to_owned()),
            devices,
            available,
            airplane_mode,
            watched,
            last_error: Prop::new(String::new()),
            rfkill: RefCell::new(None),
            reading: Cell::new(false),
            timer,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        if let Some(rfkill) = rfkill {
            let weak = Rc::downgrade(&this);
            let subscription = rfkill.subscribe(move |_change| {
                if let Some(this) = weak.upgrade() {
                    this.refresh();
                }
            });
            *this.rfkill.borrow_mut() = Some((rfkill, subscription));
        }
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
            // Read at once when a shade opens: a hardware key may have changed the radios meanwhile.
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
        let native = self
            .rfkill
            .borrow()
            .as_ref()
            .map(|(rfkill, _)| rfkill.devices());
        if let Some(devices) = native {
            self.devices.set(devices.iter().map(device_of).collect());
            return;
        }
        if self.reading.replace(true) {
            return;
        }
        let weak = self.this.clone();
        let started = commands::run(
            Command::new(commands::guarded(vec![
                self.program.clone(),
                "-J".to_owned(),
            ])),
            move |finished| {
                if let Some(this) = weak.upgrade() {
                    this.reading.set(false);
                    this.devices
                        .set(rfkill_output::parse(&finished.stdout_text()));
                }
            },
        );
        if let Err(error) = started {
            log::debug!("quick settings: {}: {error}", self.program);
            self.reading.set(false);
        }
    }

    /// `setAirplaneMode(on)`: every radio blocked, or unblocked. Called from the tile's `run()`.
    pub fn set_airplane_mode(&self, on: bool) {
        self.last_error.set(String::new());
        let written = self
            .rfkill
            .borrow()
            .as_ref()
            .map(|(rfkill, _)| rfkill.set_airplane_mode(on));
        match written {
            Some(result) => {
                if let Err(error) = result {
                    self.failed(&rfkill_output::command("rfkill", on), error.to_string());
                }
                self.refresh();
            }
            None => {
                let argv = rfkill_output::command(&self.program, on);
                let weak = self.this.clone();
                let shown = argv.clone();
                let started = commands::run(Command::new(argv), move |finished| {
                    if let Some(this) = weak.upgrade() {
                        if finished.code != 0 {
                            let said = finished.stderr_text().trim().to_owned();
                            this.failed(
                                &shown,
                                if said.is_empty() {
                                    format!("exit status {}", finished.code)
                                } else {
                                    said
                                },
                            );
                        }
                        this.refresh();
                    }
                });
                if let Err(error) = started {
                    self.failed(
                        &rfkill_output::command(&self.program, on),
                        error.to_string(),
                    );
                    self.refresh();
                }
            }
        }
    }

    /// A refused change: `quick settings: {command} failed: {error}`.
    fn failed(&self, command: &[String], error: String) {
        log::warn!("quick settings: {} failed: {error}", command.join(" "));
        self.last_error.set(error);
    }
}

/// A device of `/dev/rfkill` as `rfkill -J` lists it.
fn device_of(device: &RfkillDevice) -> Device {
    Device {
        id: f64::from(device.index),
        kind: device.kind.name().to_owned(),
        device: device.name.clone(),
        soft: device.soft,
        hard: device.hard,
    }
}

#[cfg(test)]
mod tests;
