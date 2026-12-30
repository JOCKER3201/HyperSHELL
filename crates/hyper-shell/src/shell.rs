// Ported from hyper-shell (Apache-2.0):
//   shell.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the modules are Rust types created by name (`load_module`) instead of files loaded at run time; a name with
// no module in this build is logged and skipped, as a QML module whose file fails to load leaves the others working.
// The live reload of Quickshell (`watchFiles`) has no counterpart. The dialogs of the shell's agents (no QML
// counterpart, docs/SHELL.md section 30) are made after the modules whatever `HYPER_SHELL_MODULES` says, and closed
// first. `ALL_MODULES` adds the Rust shell's own modules after the QML's `allModules`: the idle policy and the
// screensaver (docs/SHELL-P5.md), which the QML shell left to outside daemons, and HyperDE's settings
// (docs/SETTINGS.md section 3.3). The QML's Recents and Navigation have no module: the shell runs inside HyperWM, whose
// own overview and gesture navigation replace them (docs/SHELL-P7.md section 3).
//
// Owner: shell-core (p2-core in P2 and P3; docs/SHELL-P4.md for fleet 3).

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::{Dispose, Instantiator, Screen};

use crate::app_drawer::app_drawer::AppDrawer;
use crate::context::Shell;
use crate::dialogs::dialogs::Dialogs;
use crate::dock::dock_defaults::DockDefaults;
use crate::home::home::Home;
use crate::idle::IdleModule;
use crate::keyboard::keyboard::Keyboard;
use crate::lock::lock::Lock;
use crate::notifications::notifications::Notifications;
use crate::osd::osd::Osd;
use crate::power_menu::power_menu::PowerMenu;
use crate::screen_shell::ScreenShell;
use crate::screensaver::ScreensaverModule;
use crate::settings_app::SettingsModule;
use crate::shade::shade::Shade;
use crate::wallpaper::wallpaper::Wallpaper;

/// `allModules`, in the QML's order without Recents and Navigation (HyperWM's own): the QML's, then the Rust shell's
/// own: the idle policy and the screensaver (docs/SHELL-P5.md), and HyperDE's settings (docs/SETTINGS.md section 3.3).
pub const ALL_MODULES: [&str; 12] = [
    "Wallpaper",
    "Notifications",
    "Shade",
    "AppDrawer",
    "Home",
    "Osd",
    "PowerMenu",
    "Lock",
    "Keyboard",
    "Idle",
    "Screensaver",
    "Settings",
];

/// A loaded module (Modules/<Name>/<Name>.qml): it makes its own windows on the screens it needs.
pub trait Module {
    /// Closes the module's windows (shutdown).
    fn close(&self);
}

/// `modules`: `HYPER_SHELL_MODULES` split at commas and trimmed (empty names kept, as `split(",").map(trim)` keeps
/// them; they load nothing), or [`ALL_MODULES`] when it is unset or empty.
pub fn module_names(value: Option<&str>) -> Vec<String> {
    match value {
        Some(text) if !text.is_empty() => {
            text.split(',').map(|name| name.trim().to_owned()).collect()
        }
        _ => ALL_MODULES.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// The module of a name: `None` when this build has no such module. P1's "Wallpaper"; P2's "Notifications", "Shade",
/// "Osd", "PowerMenu" (docs/SHELL.md section 26); P3's "AppDrawer" and "Home" (docs/SHELL-P3.md section 12, R1; P3's
/// "Recents" and "Navigation" are HyperWM's own overview and gesture navigation, docs/SHELL-P7.md section 3); P4's
/// "Lock" and "Keyboard" (docs/SHELL-P4.md); P5's "Idle" and "Screensaver" (the Rust shell's own: the idle policy and
/// the screensaver, docs/SHELL-P5.md); "Settings" (HyperDE's settings, docs/SETTINGS.md).
pub fn load_module(shell: &Shell, name: &str) -> Option<Result<Rc<dyn Module>, hypertk::Error>> {
    match name {
        "Wallpaper" => Some(Wallpaper::new(shell).map(|module| module as Rc<dyn Module>)),
        "Notifications" => Some(Notifications::new(shell).map(|module| module as Rc<dyn Module>)),
        "Shade" => Some(Shade::new(shell).map(|module| module as Rc<dyn Module>)),
        "Osd" => Some(Osd::new(shell).map(|module| module as Rc<dyn Module>)),
        "PowerMenu" => Some(PowerMenu::new(shell).map(|module| module as Rc<dyn Module>)),
        "AppDrawer" => Some(AppDrawer::new(shell).map(|module| module as Rc<dyn Module>)),
        "Home" => Some(Home::new(shell).map(|module| module as Rc<dyn Module>)),
        "Lock" => Some(Lock::new(shell).map(|module| module as Rc<dyn Module>)),
        "Keyboard" => Some(Keyboard::new(shell).map(|module| module as Rc<dyn Module>)),
        "Idle" => Some(IdleModule::new(shell).map(|module| module as Rc<dyn Module>)),
        "Screensaver" => Some(ScreensaverModule::new(shell).map(|module| module as Rc<dyn Module>)),
        "Settings" => Some(SettingsModule::new(shell).map(|module| module as Rc<dyn Module>)),
        _ => None,
    }
}

/// The `ScreenShell` of a screen, `None` when its windows could not be made (logged): what `per_screen` keeps.
#[derive(Clone)]
struct ScreenSlot(Option<Rc<ScreenShell>>);

impl PartialEq for ScreenSlot {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Dispose for ScreenSlot {
    fn dispose(&self) {
        if let Some(screen_shell) = &self.0 {
            screen_shell.close();
        }
    }
}

/// The modules to load: `HYPER_SHELL_MODULES` as `module_names` splits it, else [`ALL_MODULES`].
fn wanted_modules(shell: &Shell) -> Vec<String> {
    shell
        .hooks
        .modules
        .clone()
        .unwrap_or_else(|| module_names(None))
}

/// The shell (`ShellRoot`): a `ScreenShell` per screen, the dock's first apps once for all screens, the modules of
/// `HYPER_SHELL_MODULES` in its order, and the agents' dialogs.
pub struct ShellRoot {
    shell: Shell,
    /// `Variants { model: Quickshell.screens; ScreenShell {} }`.
    screens: RefCell<Option<Instantiator<ScreenSlot, Screen>>>,
    /// `DockDefaults {}`.
    dock_defaults: RefCell<Option<Rc<DockDefaults>>>,
    /// The loaded modules, in their order.
    modules: RefCell<Vec<Rc<dyn Module>>>,
    /// The agents' dialogs (docs/SHELL.md section 30).
    dialogs: RefCell<Option<Rc<Dialogs>>>,
}

/// How long building a screen's windows or a module may take before it is logged: inside HyperWM it runs on the
/// compositor's thread, which answers nothing meanwhile (its IPC included).
const SLOW_START_STEP: std::time::Duration = std::time::Duration::from_millis(250);

/// Runs one building step and logs it ("building the module Screensaver took 900 ms") when it took
/// [`SLOW_START_STEP`] or longer.
pub(crate) fn timed<T>(what: &str, step: impl FnOnce() -> T) -> T {
    let started = std::time::Instant::now();
    let value = step();
    let took = started.elapsed();
    if took >= SLOW_START_STEP {
        log::info!("building {what} took {} ms", took.as_millis());
    }
    value
}

impl ShellRoot {
    pub fn new(shell: &Shell) -> Result<Rc<ShellRoot>, hypertk::Error> {
        let screens = {
            let context = shell.clone();
            hypertk::per_screen(shell.app(), move |screen| {
                let made = timed(&format!("the screen {}", screen.name()), || {
                    ScreenShell::new(&context, screen)
                });
                ScreenSlot(match made {
                    Ok(screen_shell) => Some(screen_shell),
                    Err(error) => {
                        log::error!("{}: {error}", screen.name());
                        None
                    }
                })
            })
        };
        let dock_defaults = DockDefaults::new(shell);
        let mut modules: Vec<Rc<dyn Module>> = Vec::new();
        for name in wanted_modules(shell) {
            match timed(&format!("the module {name}"), || load_module(shell, &name)) {
                None => log::warn!("no module {name}"),
                Some(Err(error)) => log::error!("{name}: {error}"),
                Some(Ok(module)) => modules.push(module),
            }
        }
        let dialogs = Dialogs::new(shell);
        Ok(Rc::new(ShellRoot {
            shell: shell.clone(),
            screens: RefCell::new(Some(screens)),
            dock_defaults: RefCell::new(Some(dock_defaults)),
            modules: RefCell::new(modules),
            dialogs: RefCell::new(Some(dialogs)),
        }))
    }

    /// Closes the dialogs, the modules and the screens' windows (shutdown).
    pub fn close(&self) {
        if let Some(dialogs) = self.dialogs.borrow_mut().take() {
            dialogs.close();
        }
        let modules = std::mem::take(&mut *self.modules.borrow_mut());
        for module in &modules {
            module.close();
        }
        drop(modules);
        // The last handle of the instantiator disposes every screen's windows.
        let screens = self.screens.borrow_mut().take();
        drop(screens);
        self.dock_defaults.borrow_mut().take();
        let _ = &self.shell;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_come_from_the_environment_as_the_qml_splits_them() {
        // shell.qml: Quickshell.env("HYPER_SHELL_MODULES") ? env.split(",").map(name => name.trim()) : allModules
        assert_eq!(module_names(None), ALL_MODULES);
        assert_eq!(module_names(Some("")), ALL_MODULES);
        assert_eq!(module_names(Some("Wallpaper")), ["Wallpaper"]);
        assert_eq!(
            module_names(Some(" Wallpaper , Shade,")),
            ["Wallpaper", "Shade", ""]
        );
    }

    #[test]
    fn module_selection_knows_the_built_modules() {
        let shell =
            crate::context::ShellContext::headless(crate::context::HeadlessOptions::default());
        // Unknown and empty names load nothing.
        for name in ["", "Nope"] {
            assert!(load_module(&shell, name).is_none(), "{name}");
        }
        // P3's, P4's and P5's modules and the settings make no windows on a headless context (docs/SHELL-P3.md
        // section 3, docs/SHELL-P4.md, docs/SHELL-P5.md, docs/SETTINGS.md).
        for name in [
            "AppDrawer",
            "Home",
            "Lock",
            "Keyboard",
            "Idle",
            "Screensaver",
            "Settings",
        ] {
            let module = load_module(&shell, name).unwrap_or_else(|| panic!("{name} is wired"));
            let module = module.unwrap_or_else(|error| panic!("{name}: {error}"));
            module.close();
        }
    }
}
