// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/cmd/dms/commands_screenshot.go (fetchShellSnapTargets, setPopoutScreenshotMode)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the shell is hyper-shell, reached through HyperTK's IPC (`hypertk::ipc::call("hyper-shell", "screenshot",
// ...)`); every failure is silently nothing (hyper-shell has no `screenshot` target in P1–P3).
//
// Owner: app-screenshot.

use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use hypertk::IpcValue;

use crate::config::SnapTarget;

/// hyper-shell's IPC name.
pub const SHELL_IPC_NAME: &str = "hyper-shell";
/// The IPC target of the handshake.
pub const TARGET: &str = "screenshot";

/// The targets of a `getSurfaces` answer (a JSON array); empty for anything else.
fn parse_targets(answer: &str) -> Vec<SnapTarget> {
    if answer.is_empty() {
        return Vec::new();
    }
    serde_json::from_str(answer).unwrap_or_default()
}

/// `fetchShellSnapTargets`: `screenshot getSurfaces` parsed as a JSON array; empty on any failure.
pub fn snap_targets() -> Vec<SnapTarget> {
    match hypertk::ipc::call(SHELL_IPC_NAME, TARGET, "getSurfaces", &[]) {
        Ok(Ok(IpcValue::String(answer))) => parse_targets(&answer),
        _ => Vec::new(),
    }
}

/// One `screenshot begin`/`end` exchange: `begin` runs on a thread of its own (never awaited, as DMS starts it
/// beside the selector); `end` waits for that thread and is then called on the caller's thread, so it always comes
/// after `begin` and is delivered before the process exits (DMS's deferred `<-started; hook(false)`).
pub(crate) struct Handshake {
    begin: Mutex<Option<JoinHandle<()>>>,
}

/// A call of a handshake function (`begin` or `end`).
pub(crate) type HandshakeCall = Arc<dyn Fn(&'static str) + Send + Sync>;

impl Handshake {
    pub(crate) const fn new() -> Handshake {
        Handshake {
            begin: Mutex::new(None),
        }
    }

    /// `setPopoutScreenshotMode(begin)` through `call`.
    pub(crate) fn hook(&self, begin: bool, call: HandshakeCall) {
        let mut pending = self
            .begin
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if begin {
            let spawned = std::thread::Builder::new()
                .name("hyper-screenshot-shell".to_owned())
                .spawn(move || call("begin"));
            match spawned {
                Ok(handle) => *pending = Some(handle),
                Err(error) => log::debug!("shell handshake: {error}"),
            }
            return;
        }
        if let Some(handle) = pending.take() {
            let _ = handle.join();
        }
        drop(pending);
        call("end");
    }
}

/// The process's handshake with hyper-shell.
static HANDSHAKE: Handshake = Handshake::new();

/// `setPopoutScreenshotMode`: `screenshot begin` (true) on a thread of its own, never awaited; `screenshot end`
/// (false) after that thread, before returning (hyper-shell's IPC client has its own timeout).
pub fn selector_hook(begin: bool) {
    HANDSHAKE.hook(
        begin,
        Arc::new(|function| {
            let _ = hypertk::ipc::call(SHELL_IPC_NAME, TARGET, function, &[]);
        }),
    );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn end_follows_begin_and_is_sent_before_the_hook_returns() {
        // commands_screenshot.go captureRegion: `defer func() { <-started; hook(false) }()` — the end call waits for
        // the begin call and finishes before the process goes on (and exits).
        let log: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let call: HandshakeCall = {
            let log = log.clone();
            Arc::new(move |function| {
                if function == "begin" {
                    // A shell that answers slowly.
                    std::thread::sleep(Duration::from_millis(300));
                }
                log.lock().unwrap().push(function);
            })
        };
        let handshake = Handshake::new();
        handshake.hook(true, call.clone());
        assert!(log.lock().unwrap().is_empty(), "begin is not awaited");
        handshake.hook(false, call.clone());
        assert_eq!(*log.lock().unwrap(), ["begin", "end"]);
        // A second exchange works the same.
        handshake.hook(true, call.clone());
        handshake.hook(false, call);
        assert_eq!(*log.lock().unwrap(), ["begin", "end", "begin", "end"]);
    }

    #[test]
    fn answers() {
        assert!(parse_targets("").is_empty());
        assert!(parse_targets("not json").is_empty());
        assert!(parse_targets("{\"name\": \"x\"}").is_empty());
        let targets = parse_targets(
            r#"[{"name":"dms:clipboard-popout","type":"popout","x":500,"y":100,"width":350,"height":400}]"#,
        );
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].display_name(), "clipboard");
    }
}
