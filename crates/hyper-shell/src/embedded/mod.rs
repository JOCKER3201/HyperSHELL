//! hyper-shell, no QML counterpart: the shell inside HyperWM, through HyperTK's embedded backend (docs/SHELL-P7.md).
//!
//! [`shell_factory`] is what the `hyper-shell` binary hands to `hyperwm_compositor::main::main`: HyperTK's embedded
//! shell object, which starts the shell UI on the compositor's thread with the in-process services ([`start`]). The
//! shell runs only there; [`compositor`] is `None` only headless (section 3). [`DISPATCHERS`] lists the dispatcher
//! actions the shell registers with the compositor, which Settings offers on its bindings and gestures pages (section
//! 9). [`events`] is the behaviour per compositor event (section 5), [`host_calls`] the Host calls the shell makes with
//! their fallbacks (section 6), [`gestures`] the gesture router (section 5), `theme_push` the shell's theme for the
//! compositor's overview (embed contract 1.10).

pub mod dispatchers;
pub mod events;
pub mod gestures;
pub mod host_calls;
pub(crate) mod ipc_async;
pub mod start;
pub(crate) mod theme_push;

use std::rc::Rc;

pub use crate::ipc::IPC_NAME;
use hypertk::embedded::LoopDriver;
use hypertk::embedded::contract::ShellFactory;
use hypertk::embedded::services::Compositor;
// HyperDE's D-Bus interfaces (section 8), served by the services the shell-lock unit adds; named here until then.
use hyperde_dbus as _;

/// The compositor's services while HyperTK's embedded app runs on this thread; `None` when the shell runs headless
/// (unit tests, the headless start test), never another backend.
pub fn compositor() -> Option<Compositor> {
    hypertk::embedded::current().map(|context| context.compositor().clone())
}

/// The dispatcher actions of the shell (section 9), one per IPC function a key binding or a gesture makes sense for:
/// hyper-settings' list, which the settings application offers on its bindings and gestures pages.
pub use hyper_settings::shell_dispatchers::{DispatcherAction, SHELL_ACTIONS as DISPATCHERS};

/// The compositor's shell factory for the `hyper-shell` binary (section 4): HyperTK's embedded shell running this
/// shell. `safe_mode` is the binary's `--safe-mode`, which the embedded shell honours as `HYPERDE_SAFE_MODE=1`: only
/// the built-in and packaged defaults of hyper-shell.lua load.
pub fn shell_factory(loop_driver: Option<Rc<dyn LoopDriver>>, safe_mode: bool) -> ShellFactory {
    let mut options = hypertk::embedded::EmbeddedOptions::new(
        crate::ipc::IPC_NAME,
        hypertk::app::AppOptions {
            app_id: crate::ipc::IPC_NAME.to_owned(),
            ..hypertk::app::AppOptions::default()
        },
    );
    options.loop_driver = loop_driver;
    hypertk::embedded::shell_factory(options, start::start_fn(safe_mode))
}
