//! hyper-shell, no QML counterpart: the embedded backend's `StartFn` (docs/SHELL-P7.md section 4.1): the shell on the
//! app HyperTK's embedded backend made ([`start_shell`]: the context, the session's icon theme, the root), plus the
//! event table (section 5), the gesture router (section 5), the dispatcher `hyper-shell` (section 9), the
//! IPC target `debug` (`debug layers`, `debug decoration`, `debug workspaceRules`, and the test-only `debug panic`,
//! section 10), the cursor theme of hyper-shell.lua, applied to the compositor (settings specification 7.3), and the
//! shell's theme values for the compositor's overview (`theme_push`, embed contract 1.10).
//!
//! Each shell object of the compositor (at start and after each restart) runs this once; the returned value lives as
//! long as that object and closes the shell when it drops.

use std::any::Any;
use std::io;
use std::rc::Rc;

use hypertk::App;
use hypertk::embedded::contract::gesture::GestureEvent;
use hypertk::embedded::{EmbeddedContext, GestureHandler, StartFn};

use super::dispatchers;
use super::events::EmbeddedEvents;
use super::gestures::GestureRouter;
use super::theme_push::ThemePush;
use crate::bridge::Bridge;
use crate::context::{DevHooks, Shell, ShellContext};
use crate::core::settings::CursorTheme;
use crate::core::workspace_rules::WorkspaceRules;
use crate::ipc::IPC_NAME;
use crate::shell::ShellRoot;

/// The shell running on the embedded app: its context and its root, and the embedded parts.
pub(crate) struct RunningShell {
    pub(crate) shell: Shell,
    pub(crate) root: Rc<ShellRoot>,
    /// The event table and the dispatcher's test target, dropped first.
    pub(crate) embedded: Option<Box<dyn std::any::Any>>,
}

impl RunningShell {
    /// Closes the shell: the embedded parts, the root's windows, then the context and with it the IPC socket.
    pub(crate) fn stop(self) {
        drop(self.embedded);
        self.root.close();
        drop(self.root);
        drop(self.shell);
    }
}

/// Builds the shell on the app the embedded backend created inside HyperWM: the context (the IPC socket, settings,
/// services and singletons), the session's icon theme, the root with its modules. `AddrInUse` (logged) when another
/// shell holds the IPC socket: only one shell runs per session.
pub(crate) fn start_shell(app: &App, hooks: DevHooks) -> Result<RunningShell, hypertk::Error> {
    let shell = match crate::shell::timed("the shell's context", || {
        ShellContext::new(app.clone(), hooks)
    }) {
        Ok(shell) => shell,
        Err(hypertk::Error::Io(error)) if error.kind() == io::ErrorKind::AddrInUse => {
            let path = hypertk::ipc::socket_path(IPC_NAME)
                .map_or_else(|| IPC_NAME.to_owned(), |path| path.display().to_string());
            log::error!("another hyper-shell is running ({path})");
            return Err(hypertk::Error::Io(error));
        }
        Err(error) => return Err(error),
    };
    // The session's icon theme before the first window (HyperTK's default theme without one).
    crate::settings_app::apply_icon_theme(app, shell.settings.source());
    let root = ShellRoot::new(&shell)?;
    Ok(RunningShell {
        shell,
        root,
        embedded: None,
    })
}

/// The shell inside one shell object; closes it when dropped.
struct EmbeddedRun {
    running: Option<RunningShell>,
    context: EmbeddedContext,
}

impl Drop for EmbeddedRun {
    fn drop(&mut self) {
        self.context.set_gesture_handler(None);
        if let Some(running) = self.running.take() {
            running.stop();
        }
    }
}

/// What running inside HyperWM adds to the shell (its event handlers and the debug target), dropped before the shell
/// closes.
struct EmbeddedParts {
    _events: EmbeddedEvents,
    _debug_target: Option<hypertk::IpcHandler>,
    _cursor: Option<CursorTheme>,
    /// The GTK/GNOME bridge: hyper-shell.lua into dconf, after each generation.
    _bridge: Option<Bridge>,
    /// The theme values for the compositor's overview, pushed at the start and after every change.
    _theme: ThemePush,
}

/// The `StartFn` of [`super::shell_factory`]; `safe_mode` is the hyper-shell binary's `--safe-mode`
/// (`HYPERDE_SAFE_MODE=1` turns safe mode on as well).
pub fn start_fn(safe_mode: bool) -> StartFn {
    Rc::new(move |app: &App, context: &EmbeddedContext| start(app, context, safe_mode))
}

/// Follows the cursor theme and size of hyper-shell.lua, applying them to the compositor with its `setcursor` command
/// (`host_calls::set_cursor`).
fn follow_cursor(shell: &Shell) -> Option<CursorTheme> {
    let source = shell.settings.source()?;
    match CursorTheme::follow(source, |theme, size| {
        if !super::host_calls::set_cursor(theme, size) {
            log::debug!("settings: the compositor did not take the cursor {theme} {size}");
        }
    }) {
        Ok(cursor) => Some(cursor),
        Err(error) => {
            log::warn!("settings: the cursor theme is not followed: {error}");
            None
        }
    }
}

/// Starts the GTK/GNOME bridge on the shell's settings source (`crate::bridge`): it writes the GNOME keys of
/// hyper-shell.lua into dconf at start and after each generation.
fn start_bridge(app: &App, shell: &Shell) -> Option<Bridge> {
    shell
        .settings
        .source()
        .map(|source| Bridge::on_app(app, source))
}

/// Builds the shell in a freshly registered embedded app.
fn start(
    app: &App,
    context: &EmbeddedContext,
    safe_mode: bool,
) -> Result<Box<dyn Any>, hypertk::Error> {
    let compositor = context.compositor().clone();
    if context.restarts() > 0 {
        log::info!(
            "the shell starts again after {} restarts",
            context.restarts()
        );
    }
    let mut hooks = DevHooks::from_env();
    hooks.safe_mode |= safe_mode;
    let mut running = start_shell(app, hooks)?;
    let shell = running.shell.clone();
    let socket = shell.ipc.as_ref().map(hypertk::IpcServer::path);
    // What the shell reads from HyperWM's configuration (embed contract 1.6), reported by `debug decoration` and
    // `debug workspaceRules`.
    let readings = dispatchers::DebugReadings {
        decoration: shell.window_decoration.clone(),
        workspace_rules: WorkspaceRules::new(&shell.services.hyperwm),
    };
    let debug_target = shell.ipc.as_ref().map(|server| {
        dispatchers::register_debug_target(server, Some(context.clone()), Some(readings))
    });
    dispatchers::register(&compositor, socket, dispatchers::test_panic_enabled());
    let events = EmbeddedEvents::follow(&shell, &compositor);
    let router: GestureHandler = {
        let (state, services) = (shell.shell_state.clone(), compositor.clone());
        let mut router = GestureRouter::with_default_hooks(Box::new(move |output| {
            let screen = output
                .and_then(|output| super::host_calls::output_name(&services, output))
                .unwrap_or_default();
            state.pull_from_top(&screen);
        }));
        Box::new(move |event: &GestureEvent| router.route(event))
    };
    context.set_gesture_handler(Some(router));
    running.embedded = Some(Box::new(EmbeddedParts {
        _events: events,
        _debug_target: debug_target,
        _cursor: follow_cursor(&shell),
        _bridge: start_bridge(app, &shell),
        _theme: ThemePush::start(&compositor, &shell.settings, shell.settings.source()),
    }));
    Ok(Box::new(EmbeddedRun {
        running: Some(running),
        context: context.clone(),
    }))
}
