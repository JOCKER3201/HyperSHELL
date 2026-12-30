// hyper-shell, no QML counterpart: the settings' session tasks (docs/SETTINGS.md section 5.13), which run for the whole
// session in the shell's process rather than in the settings application, whose process lives only while its window
// is open.
//
// Owner: settings-core.

//! [`SessionTasks`]: the housekeeping tasks of the pages ([`crate::registry::background`]) on the shell's App;
//! [`session_icon_theme`]: the session's icon theme, which both the shell and the settings application follow.

use std::any::Any;
use std::rc::Rc;

use hypertk::App;

use crate::registry;
use crate::services::{BackgroundContext, ServiceConfig, Services};

/// The schema whose `icon-theme` names the session's icon theme.
pub const INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";
/// Its dconf directory (for `App::watch_dconf`).
pub const INTERFACE_DIR: &str = "/org/gnome/desktop/interface/";

/// `org.gnome.desktop.interface icon-theme`, when that schema is installed and the key is readable and not empty.
pub fn session_icon_theme(app: &App) -> Option<String> {
    hypertk::dconf::SchemaSource::from_env().lookup(INTERFACE_SCHEMA)?;
    let settings = app.settings(INTERFACE_SCHEMA, None).ok()?;
    settings
        .get_string("icon-theme")
        .ok()
        .filter(|theme| !theme.is_empty())
}

/// The running session tasks; dropping the value (or [`SessionTasks::stop`]) stops them.
pub struct SessionTasks {
    services: Rc<Services>,
    running: Vec<Box<dyn Any>>,
    ids: Vec<&'static str>,
}

impl SessionTasks {
    /// Starts every task of [`registry::background`] that has something to do, on `app`'s event loop and dconf
    /// client (raw reads without dconf are skipped by the tasks themselves), with a service hub of `services`.
    pub fn start(app: &App, services: ServiceConfig) -> SessionTasks {
        let services = Services::new(services, Some(app.event_loop()));
        let context = BackgroundContext {
            services: services.clone(),
            dconf: app.dconf().ok(),
        };
        let mut running = Vec::new();
        let mut ids = Vec::new();
        for task in registry::background() {
            if let Some(handle) = (task.start)(&context) {
                running.push(handle);
                ids.push(task.id);
            }
        }
        SessionTasks {
            services,
            running,
            ids,
        }
    }

    /// The ids of the tasks that run (logs, tests).
    pub fn running(&self) -> &[&'static str] {
        &self.ids
    }

    /// The service hub the tasks use.
    pub fn services(&self) -> &Rc<Services> {
        &self.services
    }

    /// Stops every task.
    pub fn stop(&mut self) {
        self.running.clear();
        self.ids.clear();
    }
}
