// hyper-shell, no QML counterpart: a recording `Host` for the unit tests of the idle policy, keep awake, night light,
// screen effects and the lock (docs/SHELL-P7.md sections 7.5 and 7.6). It implements only the calls those modules make,
// answers `NotSupported` for the names a test lists, and records every call in order.
//
// Owner: shell-lock.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use hypertk::embedded::contract::color::{Ctm, GammaRamp};
use hypertk::embedded::contract::idle::{IdleState, IdleTimeoutOptions, Inhibitor, InhibitorKind};
use hypertk::embedded::contract::lock::{LockOwner, LockState};
use hypertk::embedded::contract::output::OutputInfo;
use hypertk::embedded::contract::{
    Host, HostError, IdleTimeoutId, InhibitorId, OutputId, Snapshot,
};
use hypertk::embedded::services::Compositor;

/// One call the shell made.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Call {
    AddIdleTimeout(IdleTimeoutOptions),
    RemoveIdleTimeout(IdleTimeoutId),
    InhibitIdle(String),
    UninhibitIdle(InhibitorId),
    NotifyActivity,
    SetOutputPower(OutputId, bool),
    SetGamma(OutputId, Option<GammaRamp>),
    SetCtm(OutputId, Option<Ctm>),
    Lock,
    Unlock,
}

/// A host that records.
#[derive(Default)]
pub(crate) struct RecordingHost {
    calls: RefCell<Vec<Call>>,
    outputs: RefCell<Vec<OutputInfo>>,
    next_id: Cell<u64>,
    timeouts: RefCell<Vec<IdleTimeoutId>>,
    shell_inhibitors: RefCell<Vec<(InhibitorId, String)>>,
    client_inhibitors: RefCell<Vec<Inhibitor>>,
    unsupported: RefCell<HashSet<&'static str>>,
    lock_state: Cell<LockState>,
    /// What `set_ctm` answers when it is not `NotSupported`.
    ctm_error: RefCell<Option<HostError>>,
    /// What `set_gamma` answers when it is not `NotSupported`.
    gamma_error: RefCell<Option<HostError>>,
}

impl RecordingHost {
    pub(crate) fn new() -> Rc<RecordingHost> {
        Rc::new(RecordingHost::default())
    }

    /// The host with these outputs: `(id, name, gamma_size, ctm_supported)`.
    pub(crate) fn with_outputs(outputs: &[(i64, &str, u32, bool)]) -> Rc<RecordingHost> {
        let host = RecordingHost::new();
        host.set_outputs(outputs);
        host
    }

    pub(crate) fn set_outputs(&self, outputs: &[(i64, &str, u32, bool)]) {
        *self.outputs.borrow_mut() = outputs
            .iter()
            .map(|&(id, name, gamma_size, ctm_supported)| {
                RecordingHost::output_info(id, name, gamma_size, ctm_supported)
            })
            .collect();
    }

    /// The colour description of an output (the others are sRGB).
    pub(crate) fn set_color(
        &self,
        output: i64,
        color: hypertk::embedded::contract::color::ColorDescription,
    ) {
        for info in self.outputs.borrow_mut().iter_mut() {
            if info.id == OutputId(output) {
                info.color = color;
            }
        }
    }

    /// An enabled output in sRGB mode.
    pub(crate) fn output_info(
        id: i64,
        name: &str,
        gamma_size: u32,
        ctm_supported: bool,
    ) -> OutputInfo {
        let mut output = OutputInfo::default();
        output.id = OutputId(id);
        output.name = name.to_owned();
        output.enabled = true;
        output.power_on = true;
        output.gamma_size = gamma_size;
        output.ctm_supported = ctm_supported;
        output
    }

    /// A service over this host, started from its state.
    pub(crate) fn compositor(self: &Rc<Self>) -> Compositor {
        Compositor::new(self.clone(), self.snapshot())
    }

    /// The snapshot a shell gets when it registers with this host.
    pub(crate) fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::default();
        snapshot.outputs = self.outputs.borrow().clone();
        snapshot.lock = self.lock_state.get();
        snapshot.idle = self.idle_state();
        snapshot
    }

    /// The inhibitors now, as `Host::idle_state` answers.
    pub(crate) fn idle(&self) -> IdleState {
        self.idle_state()
    }

    /// The calls so far.
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }

    /// Forgets the calls so far.
    pub(crate) fn clear_calls(&self) {
        self.calls.borrow_mut().clear();
    }

    /// Answers `NotSupported` to `method` from now on.
    pub(crate) fn make_unsupported(&self, method: &'static str) {
        self.unsupported.borrow_mut().insert(method);
    }

    /// `set_ctm` fails with `error` from now on.
    pub(crate) fn fail_ctm(&self, error: HostError) {
        *self.ctm_error.borrow_mut() = Some(error);
    }

    /// `set_gamma` fails with `error` from now on.
    pub(crate) fn fail_gamma(&self, error: HostError) {
        *self.gamma_error.borrow_mut() = Some(error);
    }

    /// The idle timeouts registered and not removed.
    pub(crate) fn timeouts(&self) -> Vec<IdleTimeoutId> {
        self.timeouts.borrow().clone()
    }

    /// A client's idle inhibitor appears.
    pub(crate) fn add_client_inhibitor(&self, pid: i32) {
        let id = self.next();
        self.client_inhibitors.borrow_mut().push(Inhibitor::new(
            InhibitorId(id),
            InhibitorKind::Client {
                pid,
                window: None,
                visible: true,
            },
        ));
    }

    /// The shell's own inhibitor reasons now.
    pub(crate) fn shell_inhibitors(&self) -> Vec<String> {
        self.shell_inhibitors
            .borrow()
            .iter()
            .map(|(_, reason)| reason.clone())
            .collect()
    }

    /// The session is locked by the shell (a restarted shell's snapshot says so).
    pub(crate) fn set_locked(&self, locked: bool) {
        self.lock_state.set(if locked {
            LockState::Locked {
                owner: LockOwner::Shell,
                owner_gone: true,
            }
        } else {
            LockState::Unlocked
        });
    }

    fn next(&self) -> u64 {
        let id = self.next_id.get() + 1;
        self.next_id.set(id);
        id
    }

    fn check(&self, method: &'static str) -> Result<(), HostError> {
        if self.unsupported.borrow().contains(method) {
            Err(HostError::NotSupported(method))
        } else {
            Ok(())
        }
    }

    fn record(&self, call: Call) {
        self.calls.borrow_mut().push(call);
    }
}

impl Host for RecordingHost {
    fn outputs(&self) -> Vec<OutputInfo> {
        self.outputs.borrow().clone()
    }

    fn set_gamma(&self, output: OutputId, ramp: Option<GammaRamp>) -> Result<(), HostError> {
        self.check("set_gamma")?;
        if let Some(error) = self.gamma_error.borrow().clone() {
            return Err(error);
        }
        self.record(Call::SetGamma(output, ramp));
        Ok(())
    }

    fn set_ctm(&self, output: OutputId, ctm: Option<Ctm>) -> Result<(), HostError> {
        self.check("set_ctm")?;
        if let Some(error) = self.ctm_error.borrow().clone() {
            return Err(error);
        }
        self.record(Call::SetCtm(output, ctm));
        Ok(())
    }

    fn set_output_power(&self, output: OutputId, on: bool) -> Result<(), HostError> {
        self.check("set_output_power")?;
        self.record(Call::SetOutputPower(output, on));
        Ok(())
    }

    fn add_idle_timeout(&self, options: IdleTimeoutOptions) -> Result<IdleTimeoutId, HostError> {
        self.check("add_idle_timeout")?;
        let id = IdleTimeoutId(self.next());
        self.timeouts.borrow_mut().push(id);
        self.record(Call::AddIdleTimeout(options));
        Ok(id)
    }

    fn remove_idle_timeout(&self, timeout: IdleTimeoutId) -> Result<(), HostError> {
        self.check("remove_idle_timeout")?;
        self.timeouts.borrow_mut().retain(|id| *id != timeout);
        self.record(Call::RemoveIdleTimeout(timeout));
        Ok(())
    }

    fn inhibit_idle(&self, reason: &str) -> Result<InhibitorId, HostError> {
        self.check("inhibit_idle")?;
        let id = InhibitorId(self.next());
        self.shell_inhibitors
            .borrow_mut()
            .push((id, reason.to_owned()));
        self.record(Call::InhibitIdle(reason.to_owned()));
        Ok(id)
    }

    fn uninhibit_idle(&self, inhibitor: InhibitorId) -> Result<(), HostError> {
        self.check("uninhibit_idle")?;
        self.shell_inhibitors
            .borrow_mut()
            .retain(|(id, _)| *id != inhibitor);
        self.record(Call::UninhibitIdle(inhibitor));
        Ok(())
    }

    fn idle_state(&self) -> IdleState {
        let mut state = IdleState::default();
        let mut inhibitors = self.client_inhibitors.borrow().clone();
        inhibitors.extend(self.shell_inhibitors.borrow().iter().map(|(id, reason)| {
            Inhibitor::new(
                *id,
                InhibitorKind::Shell {
                    reason: reason.clone(),
                },
            )
        }));
        state.inhibited = !inhibitors.is_empty();
        state.inhibitors = inhibitors;
        state
    }

    fn notify_activity(&self) -> Result<(), HostError> {
        self.check("notify_activity")?;
        self.record(Call::NotifyActivity);
        Ok(())
    }

    fn lock(&self) -> Result<(), HostError> {
        self.check("lock")?;
        self.record(Call::Lock);
        self.set_locked(true);
        Ok(())
    }

    fn unlock(&self) -> Result<(), HostError> {
        self.check("unlock")?;
        self.record(Call::Unlock);
        self.set_locked(false);
        Ok(())
    }

    fn lock_state(&self) -> LockState {
        self.lock_state.get()
    }
}
