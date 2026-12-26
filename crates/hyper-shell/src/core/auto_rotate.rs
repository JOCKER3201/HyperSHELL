// Ported from hyper-shell (Apache-2.0):
//   Core/AutoRotate.qml
// See LICENSES/Apache-2.0.txt.
//
// Automatic rotation of the built-in panel, which HyperDE does with the accelerometer (its README, "Automatic
// rotation"): the state from the JSON file $HYPERDE_ROTATION_FILE names, and Android's auto-rotate switch
// (RotationLockController, the Auto-rotate tile), which `hyperde rotation` turns. Without HyperDE, or without an
// accelerometer, it is not available.
//
// PORT: HyperDE turns the panel with the accelerometer; the shell only shows and flips HyperDE's switch, as the QML
// does: the JSON file (`HYPER_SHELL_ROTATION_FILE`, else `HYPERDE_ROTATION_FILE`) watched with hypertk-svc-desktop's
// `files::watch_file`, `hyperde rotation on|off` (`HYPER_SHELL_HYPERDE` names the program) run detached through its
// processes. Reading the accelerometer here as well would turn the panel twice. The FileView's first load is read at
// once; its directory must exist to be watched (a missing directory reads as `{}` and is not followed).
//
// Owner: p2-tiles-display.

use std::path::PathBuf;
use std::rc::Rc;

use hypertk::core::EventLoop;
use hypertk::{Memo, Prop};
use hypertk_svc_desktop::files::FileWatch;
use hypertk_svc_desktop::{Process, ProcessBuilder};
use serde_json::Value;

use crate::context::Shell;

/// Automatic rotation of the built-in panel, which HyperDE does.
pub struct AutoRotate {
    /// `info`: the file's JSON object (`{}` when missing or broken).
    #[allow(
        dead_code,
        reason = "the stub's public member; the tile reads `available` and `isOn`"
    )]
    pub info: Prop<Value>,
    /// `available`: `info.available === true`.
    pub available: Memo<bool>,
    /// `isOn`: `info.on !== false`.
    pub is_on: Memo<bool>,
    /// `active`: `info.active === true`.
    #[allow(
        dead_code,
        reason = "the stub's public member; the tile reads `available` and `isOn`"
    )]
    pub active: Memo<bool>,
    /// `HYPER_SHELL_HYPERDE`, else `hyperde`.
    program: String,
    _watch: Option<FileWatch>,
}

/// `JSON.parse(text()) ?? {}`, `{}` when it does not parse (or the file cannot be read).
fn read_info(path: &PathBuf) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()))
}

impl AutoRotate {
    /// The singleton (`ShellContext::auto_rotate`).
    pub fn new(shell: &Shell) -> Rc<AutoRotate> {
        let info = Prop::new(Value::Object(serde_json::Map::new()));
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
        let watch = shell.hooks.rotation_file.clone().and_then(|path| {
            info.set(read_info(&path));
            let event_loop = EventLoop::current()?;
            let reloaded = {
                let (info, path) = (info.clone(), path.clone());
                move |_event| info.set(read_info(&path))
            };
            match hypertk_svc_desktop::files::watch_file(&event_loop, &path, reloaded) {
                Ok(watch) => Some(watch),
                Err(error) => {
                    log::debug!("auto-rotate: {}: {error}", path.display());
                    None
                }
            }
        });
        Rc::new(AutoRotate {
            info,
            available,
            is_on,
            active,
            program: shell
                .hooks
                .hyperde
                .clone()
                .unwrap_or_else(|| "hyperde".to_owned()),
            _watch: watch,
        })
    }

    /// `toggle()`: `hyperde rotation on|off`.
    pub fn toggle(&self) {
        let state = if self.is_on.get_untracked() {
            "off"
        } else {
            "on"
        };
        let Some(event_loop) = EventLoop::current() else {
            log::warn!("auto-rotate: no event loop to run {} on", self.program);
            return;
        };
        // `Quickshell.execDetached`: started and left to itself.
        match Process::spawn(
            &event_loop,
            ProcessBuilder::new([self.program.as_str(), "rotation", state]),
        ) {
            Ok(process) => process.detach(),
            Err(error) => log::warn!("auto-rotate: {}: {error}", self.program),
        }
    }
}

#[cfg(test)]
mod tests;
