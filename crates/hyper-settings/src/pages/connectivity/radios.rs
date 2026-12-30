// Ported from hyper-shell (Apache-2.0):
//   Core/Radios.qml (through crates/hyper-shell/src/core/radios.rs: the radios' kill switches and airplane mode)
// See LICENSES/Apache-2.0.txt.
//
// PORT: the Wi-Fi page's airplane mode (docs/SETTINGS.md section 5.9) on the same two backends as the shell's tile:
// `/dev/rfkill` through hypertk-svc-hardware, or the `rfkill` program (the stand-in `HYPER_SHELL_RFKILL` names, when
// set, as the shell's tests use it) run through the hub. The listing and the decision "every wireless radio is
// blocked" are hyper-shell-logic's.
//
// Owner: settings-connectivity.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::rfkill_output::{self, Device};
use hypertk::core::Subscription;
use hypertk::{Memo, Prop};
use hypertk_svc_hardware::{Rfkill, RfkillDevice, Roots};

use crate::data::StoreError;
use crate::page::PageContext;

use super::support::{PageState, Runner, Ui, runner_of, ui_of};

/// The radios' kill switches.
pub struct RadiosState {
    ui: Rc<dyn Ui>,
    runner: Rc<dyn Runner>,
    program: String,
    native: RefCell<Option<(Rfkill, Subscription)>>,
    /// The radios, `rfkill -J` style.
    pub devices: Prop<Vec<Device>>,
    this: Weak<RadiosState>,
}

impl RadiosState {
    /// A state on the program `program` (`rfkill` when `None`), or on `/dev/rfkill` when `native` is given.
    pub fn new(
        ui: Rc<dyn Ui>,
        runner: Rc<dyn Runner>,
        program: Option<String>,
        native: Option<Rfkill>,
    ) -> Rc<RadiosState> {
        let state = Rc::new_cyclic(|this| RadiosState {
            ui,
            runner,
            program: program.unwrap_or_else(|| "rfkill".to_owned()),
            native: RefCell::new(None),
            devices: Prop::new(Vec::new()),
            this: this.clone(),
        });
        if let Some(rfkill) = native {
            let weak = state.this.clone();
            let subscription = rfkill.subscribe(move |_| {
                if let Some(state) = weak.upgrade() {
                    state.refresh();
                }
            });
            *state.native.borrow_mut() = Some((rfkill, subscription));
        }
        state.refresh();
        state
    }

    /// Whether there is a wireless radio.
    pub fn available(self: &Rc<Self>) -> Memo<bool> {
        let state = self.clone();
        Memo::new(move || {
            state
                .devices
                .with(|devices| rfkill_output::has_radios(devices))
        })
    }

    /// Whether every wireless radio is blocked.
    pub fn airplane_mode(self: &Rc<Self>) -> Memo<bool> {
        let state = self.clone();
        Memo::new(move || {
            state
                .devices
                .with(|devices| rfkill_output::airplane_mode(devices))
        })
    }

    /// Reads the radios.
    pub fn refresh(&self) {
        let native = self
            .native
            .borrow()
            .as_ref()
            .map(|(rfkill, _)| rfkill.devices());
        if let Some(devices) = native {
            self.devices.set(devices.iter().map(device_of).collect());
            return;
        }
        let weak = self.this.clone();
        self.runner.run(
            &self.program,
            &["-J"],
            &[("LC_ALL", "C")],
            Box::new(move |output| {
                if let (Ok(output), Some(state)) = (output, weak.upgrade()) {
                    state
                        .devices
                        .set(rfkill_output::parse(&String::from_utf8_lossy(
                            &output.stdout,
                        )));
                }
            }),
        );
    }

    /// Blocks or unblocks every radio.
    pub fn set_airplane_mode(&self, on: bool) {
        let native = self
            .native
            .borrow()
            .as_ref()
            .map(|(rfkill, _)| rfkill.set_airplane_mode(on));
        match native {
            Some(Ok(())) => {
                self.refresh();
                return;
            }
            Some(Err(error)) => {
                log::warn!("settings: rfkill: {error}");
                self.ui
                    .toast(&format!("Could not change airplane mode: {error}"));
                self.refresh();
                return;
            }
            None => {}
        }
        let argv = rfkill_output::command(&self.program, on);
        let weak = self.this.clone();
        let ui = self.ui.clone();
        let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
        self.runner.run(
            &argv[0],
            &args,
            &[("LC_ALL", "C")],
            Box::new(move |result| {
                match result {
                    Ok(output) if output.status.success() => {}
                    Ok(output) => {
                        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                        log::warn!("settings: rfkill: {said}");
                        ui.toast(&format!(
                            "Could not change airplane mode: {}",
                            if said.is_empty() {
                                "the rfkill program failed"
                            } else {
                                &said
                            }
                        ));
                    }
                    Err(error) => {
                        log::warn!("settings: rfkill: {error}");
                        ui.toast(&format!("Could not change airplane mode: {error}"));
                    }
                }
                if let Some(state) = weak.upgrade() {
                    state.refresh();
                }
            }),
        );
    }

    /// The airplane-mode row's write.
    pub fn write(&self, on: bool) -> Result<(), StoreError> {
        self.set_airplane_mode(on);
        Ok(())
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

/// The native `/dev/rfkill` under `roots`: opened unless a stand-in program is named (`program`: the shell's tests and
/// every headless window use one) or there is no loop to follow it on.
pub fn open_native(program: Option<&str>, has_loop: bool, roots: &Roots) -> Option<Rfkill> {
    if program.is_some() || !has_loop {
        return None;
    }
    match Rfkill::open(roots) {
        Ok(rfkill) => Some(rfkill),
        Err(error) => {
            log::debug!("settings: /dev/rfkill: {error}; using rfkill");
            None
        }
    }
}

impl PageState for RadiosState {
    fn create(page: &Rc<PageContext>) -> Rc<RadiosState> {
        let programs = &page.services.config().programs;
        let native = open_native(
            programs.rfkill.as_deref(),
            page.services.event_loop().is_some(),
            &Roots::default(),
        );
        RadiosState::new(
            ui_of(page),
            runner_of(page),
            programs.rfkill.clone(),
            native,
        )
    }
}

#[cfg(test)]
mod tests;
