// Ported from hyper-shell (Apache-2.0):
//   Core/AutoRotate.qml
// See LICENSES/Apache-2.0.txt.
//
// Automatic rotation of the built-in panel and Android's auto-rotate switch (RotationLockController, the Auto-rotate
// tile). The QML read the state from the JSON file $HYPERDE_ROTATION_FILE names, written by HyperDE from the
// accelerometer (its README, "Automatic rotation"), and turned the switch with `hyperde rotation`; without HyperDE, or
// without an accelerometer, it was not available. The port replaces both with the compositor's tablet mode (below).
//
// PORT: the shell runs inside HyperWM (docs/SHELL-P7.md section 7.8), which rotates the panel itself, so nothing here
// reads an accelerometer or HyperDE's file, and nothing runs `hyperde rotation`. The state is
// `Compositor::tablet_mode()`, followed through `TabletModeChanged`: `available` is an accelerometer reporting the
// orientation (`orientation_available`), `isOn` is automatic rotation not locked, `active` is the panel following the
// device now (tablet mode, available and on). The tile's switch calls `set_rotation_lock`; a host that cannot
// (`NotSupported`) makes the tile unavailable. Headless (no compositor) the info is `{}`: not available.
//
// Owner: p2-tiles-display; the embedded state: shell-media.

use std::rc::Rc;

use hypertk::embedded::contract::tablet::{Orientation, TabletModeState};
use hypertk::embedded::contract::{Event, HostError};
use hypertk::embedded::services::{Change, Compositor};
use hypertk::{Memo, Prop};
use serde_json::Value;

use crate::context::Shell;

/// Automatic rotation of the built-in panel, which HyperWM does.
pub struct AutoRotate {
    /// `info`: the rotation info as JSON, derived from the compositor's tablet mode; `{}` headless.
    #[allow(
        dead_code,
        reason = "the stub's public member; the tile reads `available` and `isOn`"
    )]
    pub info: Prop<Value>,
    /// `available`: `info.available === true` (embedded: and the host takes the rotation lock).
    pub available: Memo<bool>,
    /// `isOn`: `info.on !== false`.
    pub is_on: Memo<bool>,
    /// `active`: `info.active === true`.
    #[allow(
        dead_code,
        reason = "the stub's public member; the tile reads `available` and `isOn`"
    )]
    pub active: Memo<bool>,
    /// The compositor's tablet mode and rotation lock (docs/SHELL-P7.md section 7.8); `None` headless.
    embedded: Option<EmbeddedRotation>,
}

/// The compositor's rotation state followed by an embedded `AutoRotate`.
struct EmbeddedRotation {
    compositor: Compositor,
    /// The host answered the rotation lock with `NotSupported`: the tile is unavailable.
    unsupported: Prop<bool>,
    _changes: hypertk::core::subscription::Subscription,
}

/// The rotation info (the QML state file's JSON shape) for the compositor's tablet mode and orientation.
fn info_of(state: &TabletModeState) -> Value {
    let on = !state.rotation_lock;
    serde_json::json!({
        "available": state.orientation_available,
        "on": on,
        "active": state.tablet_mode && state.orientation_available && on,
        "orientation": match state.orientation {
            Orientation::LeftUp => "left-up",
            Orientation::BottomUp => "bottom-up",
            Orientation::RightUp => "right-up",
            _ => "normal",
        },
    })
}

impl AutoRotate {
    /// The singleton (`ShellContext::auto_rotate`).
    pub fn new(_shell: &Shell) -> Rc<AutoRotate> {
        match hypertk::embedded::current() {
            Some(context) => AutoRotate::embedded(context.compositor()),
            None => AutoRotate::headless(),
        }
    }

    /// Inside HyperWM: the compositor's tablet mode and orientation, and its rotation lock (docs/SHELL-P7.md section
    /// 7.8); the accelerometer and HyperDE's file are not read.
    pub fn embedded(compositor: &Compositor) -> Rc<AutoRotate> {
        let info = Prop::new(info_of(&compositor.tablet_mode()));
        let unsupported = Prop::new(false);
        let (available, is_on, active) = AutoRotate::members(&info);
        let available = {
            let unsupported = unsupported.clone();
            Memo::new(move || available.get() && !unsupported.get())
        };
        // The event carries the new state; the closure holds no handle of the compositor (no cycle through its
        // subscribers).
        let changes = {
            let info = info.clone();
            compositor.subscribe(move |change| {
                if let Change::Event(Event::TabletModeChanged(state)) = change {
                    info.set(info_of(state));
                }
            })
        };
        Rc::new(AutoRotate {
            info,
            available,
            is_on,
            active,
            embedded: Some(EmbeddedRotation {
                compositor: compositor.clone(),
                unsupported,
                _changes: changes,
            }),
        })
    }

    /// `available`, `isOn` and `active` of an info value.
    fn members(info: &Prop<Value>) -> (Memo<bool>, Memo<bool>, Memo<bool>) {
        let available = {
            let info = info.clone();
            Memo::new(move || info.with(|info| info.get("available") == Some(&Value::Bool(true))))
        };
        let is_on = {
            let info = info.clone();
            Memo::new(move || info.with(|info| info.get("on") != Some(&Value::Bool(false))))
        };
        let active = {
            let info = info.clone();
            Memo::new(move || info.with(|info| info.get("active") == Some(&Value::Bool(true))))
        };
        (available, is_on, active)
    }

    /// Without a compositor (headless): `{}`, not available.
    fn headless() -> Rc<AutoRotate> {
        let info = Prop::new(Value::Object(serde_json::Map::new()));
        let (available, is_on, active) = AutoRotate::members(&info);
        Rc::new(AutoRotate {
            info,
            available,
            is_on,
            active,
            embedded: None,
        })
    }

    /// `toggle()`: the compositor's rotation lock (the QML's `hyperde rotation on|off`).
    pub fn toggle(&self) {
        if let Some(embedded) = &self.embedded {
            // On now: lock the rotation; off: unlock it.
            let locked = self.is_on.get_untracked();
            match embedded.compositor.set_rotation_lock(locked) {
                Ok(()) => {}
                Err(HostError::NotSupported(_)) => embedded.unsupported.set(true),
                Err(error) => log::warn!("auto-rotate: {error}"),
            }
        } else {
            log::debug!("auto-rotate: no compositor to lock the rotation on");
        }
    }
}

#[cfg(test)]
mod tests;
