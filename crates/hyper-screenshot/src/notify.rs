// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/notify.go (SendNotification)
//   core/internal/notify/notify.go (Waiter, SpawnActionListener, RunActionListener, handleAction)
//   core/cmd/dms/commands_notify.go (watchNotificationAction)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: D-Bus through hypertk-dbus on the session bus; the listener is this program re-executed as `notify-action`
// (detached, its own session) instead of a forked Go runtime, and opens files with the default application from
// mimeapps.list (hypertk-svc-desktop) instead of xdg-open; app name `Screenshot`, no desktop-entry hint, the
// specification's 1.2 hint names. The listener takes `ActionInvoked` and `NotificationClosed` only from the current
// owner of org.freedesktop.Notifications (any client on the bus may emit a signal with that interface and path: a
// forged `ActionInvoked` would open the file).
//
// Owner: app-screenshot.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use hypertk::core::EventLoop;
use hypertk::core::xdg::XdgDirs;
use hypertk_dbus::zvariant::{Structure, Value};
use hypertk_dbus::{Bus, SignalWatch, signal_rule};
use hypertk_svc_desktop::applications::{application_dirs, current_desktops};
use hypertk_svc_desktop::{AppCatalog, LaunchOptions, MimeApps, Process, ProcessBuilder};

/// `listenerMaxLifetime`.
pub const LISTENER_MAX_LIFETIME: Duration = Duration::from_secs(3600);
/// The notification's expire timeout in milliseconds.
pub const EXPIRE_TIMEOUT_MS: i32 = 5000;

const NOTIFY_DEST: &str = "org.freedesktop.Notifications";
const NOTIFY_PATH: &str = "/org/freedesktop/Notifications";
const NOTIFY_INTERFACE: &str = "org.freedesktop.Notifications";

/// `NotifyResult`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct NotifyResult {
    /// The saved file, empty when none.
    pub file_path: String,
    pub clipboard: bool,
    /// The thumbnail, straight RGBA.
    pub image_data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// The body text (`SendNotification`'s switch).
fn body_of(result: &NotifyResult) -> String {
    let base = || {
        Path::new(&result.file_path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| result.file_path.clone())
    };
    match (result.file_path.is_empty(), result.clipboard) {
        (false, true) => format!("{}\nCopied to clipboard", base()),
        (false, false) => base(),
        (true, true) => "Copied to clipboard".to_owned(),
        (true, false) => String::new(),
    }
}

/// `SendNotification` on `bus`: the id when the notification has an action (a file was written), else 0; 0 on any
/// failure (logged at debug).
pub async fn send_on(bus: &Bus, result: &NotifyResult) -> u32 {
    let actions: Vec<&str> = if result.file_path.is_empty() {
        Vec::new()
    } else {
        vec!["default", "Open"]
    };
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    if !result.image_data.is_empty() && result.width > 0 && result.height > 0 {
        let image = Structure::from((
            result.width as i32,
            result.height as i32,
            (result.width * 4) as i32,
            true,
            8i32,
            4i32,
            result.image_data.clone(),
        ));
        hints.insert("image-data", Value::from(image));
    } else if !result.file_path.is_empty() {
        hints.insert("image-path", Value::from(result.file_path.as_str()));
    }
    let body = body_of(result);
    let reply = bus
        .call(
            NOTIFY_DEST,
            NOTIFY_PATH,
            NOTIFY_INTERFACE,
            "Notify",
            &(
                "Screenshot",
                0u32,
                "",
                "Screenshot captured",
                body.as_str(),
                actions.clone(),
                hints,
                EXPIRE_TIMEOUT_MS,
            ),
        )
        .await;
    let id = match reply {
        Ok(message) => match message.body().deserialize::<u32>() {
            Ok(id) => id,
            Err(error) => {
                log::debug!("failed to get notification id: {error}");
                return 0;
            }
        },
        Err(error) => {
            log::debug!("notify call failed: {error}");
            return 0;
        }
    };
    if actions.is_empty() { 0 } else { id }
}

/// The calling thread's event loop, or a new one (kept in the second value while needed).
fn current_loop() -> std::io::Result<(EventLoop, Option<EventLoop>)> {
    match EventLoop::current() {
        Some(event_loop) => Ok((event_loop, None)),
        None => {
            let event_loop = EventLoop::new()?;
            Ok((event_loop.clone(), Some(event_loop)))
        }
    }
}

/// `SendNotification` on the session bus, driven on the current thread's event loop.
pub fn send(result: &NotifyResult) -> u32 {
    let Ok((event_loop, _own)) = current_loop() else {
        return 0;
    };
    let sent = event_loop.block_on(async {
        match Bus::session().await {
            Ok(bus) => send_on(&bus, result).await,
            Err(error) => {
                log::debug!("dbus session failed: {error}");
                0
            }
        }
    });
    sent.unwrap_or(0)
}

/// `SpawnActionListener`: `hyper-screenshot notify-action ID PATH`, detached (setsid, stdio null). Nothing for id 0.
pub fn spawn_action_listener(id: u32, path: &str) {
    if id == 0 {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let Ok((event_loop, _own)) = current_loop() else {
        return;
    };
    let mut builder = ProcessBuilder::new([
        program.into_os_string(),
        "notify-action".into(),
        id.to_string().into(),
        path.into(),
    ]);
    builder.new_session = true;
    match Process::spawn(&event_loop, builder) {
        Ok(process) => process.detach(),
        Err(error) => log::debug!("notification listener: {error}"),
    }
}

/// What the listener saw (`WaitResult`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WaitResult {
    pub action: String,
    pub invoked: bool,
    pub timed_out: bool,
}

/// `matchSignal`: the result a signal gives for `id`, `None` when it is not about it.
fn match_signal(message: &hypertk_dbus::zbus::Message, id: u32) -> Option<WaitResult> {
    let header = message.header();
    let member = header.member()?;
    match member.as_str() {
        "NotificationClosed" => {
            let (signal_id, _reason): (u32, u32) = message.body().deserialize().ok()?;
            (signal_id == id).then(WaitResult::default)
        }
        "ActionInvoked" => {
            let (signal_id, action): (u32, String) = message.body().deserialize().ok()?;
            (signal_id == id).then_some(WaitResult {
                action,
                invoked: true,
                timed_out: false,
            })
        }
        _ => None,
    }
}

/// `Waiter.Wait` on `bus`: the match rule first, then `ActionInvoked`/`NotificationClosed` of `id` within `timeout`,
/// from the owner of org.freedesktop.Notifications only (signals of anyone else are ignored).
pub async fn wait_on(bus: &Bus, id: u32, timeout: Duration) -> WaitResult {
    let found: Rc<RefCell<Option<WaitResult>>> = Rc::new(RefCell::new(None));
    // The sender in the rule: `SignalWatch` drops every message that its owner at the time (followed in receive
    // order) did not send, also those other rules of the connection bring in.
    let rule = match signal_rule(Some(NOTIFY_DEST), Some(NOTIFY_PATH), NOTIFY_INTERFACE, None) {
        Ok(rule) => rule,
        Err(error) => {
            log::debug!("dbus match failed: {error}");
            return WaitResult::default();
        }
    };
    let watch = {
        let found = found.clone();
        SignalWatch::new(bus, rule, move |message| {
            if found.borrow().is_none()
                && let Some(result) = match_signal(message, id)
            {
                *found.borrow_mut() = Some(result);
            }
        })
        .await
    };
    let _watch = match watch {
        Ok(watch) => watch,
        Err(error) => {
            log::debug!("dbus match failed: {error}");
            return WaitResult::default();
        }
    };
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(result) = found.borrow_mut().take() {
            return result;
        }
        if Instant::now() >= deadline {
            return WaitResult {
                timed_out: true,
                ..WaitResult::default()
            };
        }
        hypertk::core::sleep(Duration::from_millis(50)).await;
    }
}

/// The MIME type of a saved screenshot, from its extension.
fn mime_of(path: &str) -> &'static str {
    let extension = Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ppm" => "image/x-portable-pixmap",
        _ => "application/octet-stream",
    }
}

/// `handleAction`: `default`/`open` opens the file, `folder` its directory, with the default application for its
/// MIME type (`inode/directory` for a folder) from `xdg`'s mimeapps lists; no default application: a warning.
pub fn handle_action(action: &str, path: &str, xdg: &hypertk::core::xdg::XdgDirs) {
    let (target, mime) = match action {
        "default" | "open" => (path.to_owned(), mime_of(path)),
        "folder" => (
            Path::new(path)
                .parent()
                .map(|dir| dir.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".".to_owned()),
            "inode/directory",
        ),
        _ => return,
    };
    let Some(entry) = default_application(mime, xdg) else {
        log::warn!("no default application for {mime}; {target} not opened");
        return;
    };
    let Ok((event_loop, _own)) = current_loop() else {
        return;
    };
    let options = LaunchOptions {
        files: vec![target.clone().into()],
        ..LaunchOptions::default()
    };
    if let Err(error) = hypertk_svc_desktop::launch(&event_loop, &entry, &options) {
        log::warn!("opening {target} with {}: {error}", entry.id);
    }
}

/// The default application's desktop entry for `mime` from `xdg`'s mimeapps lists and installed applications.
pub fn default_application(
    mime: &str,
    xdg: &hypertk::core::xdg::XdgDirs,
) -> Option<hypertk_svc_desktop::DesktopEntry> {
    let desktops = current_desktops(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref());
    let catalog = AppCatalog::scan(&application_dirs(xdg), None);
    let id = MimeApps::load(xdg, &desktops).default_for(mime, &catalog)?;
    catalog.get(&id).map(|entry| (**entry).clone())
}

/// The hidden `notify-action ID PATH` command (`RunActionListener`).
pub fn action_main(id: u32, path: &str) -> ExitCode {
    let Ok(event_loop) = EventLoop::new() else {
        return ExitCode::SUCCESS;
    };
    let waited = event_loop.block_on(async {
        match Bus::session().await {
            Ok(bus) => Some(wait_on(&bus, id, LISTENER_MAX_LIFETIME).await),
            Err(error) => {
                log::debug!("dbus session failed: {error}");
                None
            }
        }
    });
    if let Ok(Some(result)) = waited
        && result.invoked
    {
        handle_action(&result.action, path, &XdgDirs::from_env());
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests;
