// Ported from hyper-shell (Apache-2.0):
//   Modules/PowerMenu/PowerMenu.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: `loginctl poweroff|reboot|suspend` is the `Power` adapter's `run` (logind over D-Bus); the dispatch is
// `HyprlandState::dispatch`; the log texts stay (`power menu: dry run, would run loginctl poweroff`). The module
// (`load_module("PowerMenu")`) makes a `PowerMenuScreen` per screen. `pendingSuspend` (the argv waiting for the lock)
// is a flag: the suspend it holds is always logind's `Suspend`. A headless context (no `App`) makes no screens.
//
// Owner: p2-osd-power-tray-dialogs.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::power_menu::power_menu_model::{self, Command};
use hypertk::{Dispose, Instantiator, Prop, Screen, Subscription, Timer};

use crate::context::Shell;
use crate::power_menu::power_menu_screen::PowerMenuScreen;
use crate::services::power::PowerAction;
use crate::shell::Module;

/// How long the lock surfaces need to cover the screens before the suspend (`suspendDelay`).
const SUSPEND_DELAY_MS: u64 = 700;
/// The suspend without a lock screen (`suspendFallback`).
const SUSPEND_FALLBACK_MS: u64 = 3000;

/// The power menu: a card in the middle of the screen with round buttons for power off, restart, suspend, lock and log
/// out, opened for `ShellState.power_menu_screen`.
pub struct PowerMenu {
    /// `dryRun`.
    pub dry_run: bool,
    /// `pendingSuspend`: a suspend waiting for the lock.
    pub pending_suspend: Prop<bool>,
    shell: Shell,
    suspend_delay: Timer,
    suspend_fallback: Timer,
    screens: RefCell<Option<Instantiator<ScreenSlot, Screen>>>,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// A `PowerMenuScreen`, or none (the instantiator's object).
#[derive(Clone)]
struct ScreenSlot(Option<Rc<PowerMenuScreen>>);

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
        if let Some(screen) = &self.0 {
            screen.close();
        }
    }
}

/// logind's action for a loginctl verb.
fn action_of(argv: &[String]) -> Option<PowerAction> {
    match argv.get(1).map(String::as_str) {
        Some("poweroff") => Some(PowerAction::PowerOff),
        Some("reboot") => Some(PowerAction::Reboot),
        Some("suspend") => Some(PowerAction::Suspend),
        _ => None,
    }
}

impl PowerMenu {
    pub fn new(shell: &Shell) -> Result<Rc<PowerMenu>, hypertk::Error> {
        let dry_run = shell.hooks.dev_dryrun;
        let menu = Rc::new_cyclic(|this: &Weak<PowerMenu>| {
            let suspend_delay = Timer::with_interval(Duration::from_millis(SUSPEND_DELAY_MS));
            let suspend_fallback = Timer::with_interval(Duration::from_millis(SUSPEND_FALLBACK_MS));
            for timer in [&suspend_delay, &suspend_fallback] {
                let this = this.clone();
                timer
                    .triggered
                    .connect(move |_| {
                        if let Some(menu) = this.upgrade() {
                            menu.suspend_now();
                        }
                    })
                    .detach();
            }
            PowerMenu {
                dry_run,
                pending_suspend: Prop::new(false),
                shell: shell.clone(),
                suspend_delay,
                suspend_fallback,
                screens: RefCell::new(None),
                subscriptions: RefCell::new(Vec::new()),
            }
        });
        if dry_run {
            log::info!("power menu: dry run, commands are only logged");
        }
        {
            let weak = Rc::downgrade(&menu);
            let subscription = shell.shell_state.locked.on_change(move |&locked| {
                if let Some(menu) = weak.upgrade()
                    && locked
                    && menu.pending_suspend.get_untracked()
                {
                    menu.suspend_delay.restart();
                }
            });
            menu.subscriptions.borrow_mut().push(subscription);
        }
        if let Some(app) = &shell.app {
            let (creator, weak) = (shell.clone(), Rc::downgrade(&menu));
            let screens = hypertk::per_screen(app, move |screen| {
                let Some(menu) = weak.upgrade() else {
                    return ScreenSlot(None);
                };
                match PowerMenuScreen::new(&creator, screen, &menu) {
                    Ok(screen) => ScreenSlot(Some(screen)),
                    Err(error) => {
                        log::warn!("{}: {error}", screen.name());
                        ScreenSlot(None)
                    }
                }
            });
            *menu.screens.borrow_mut() = Some(screens);
        }
        Ok(menu)
    }

    /// `run(id)`: the action's command, and the menu closes.
    pub fn run(&self, id: &str) {
        let command = power_menu_model::command(id);
        self.shell.shell_state.close_all();
        let Some(command) = command else {
            return;
        };
        if self.dry_run {
            log::info!(
                "power menu: dry run, would {}",
                power_menu_model::describe(Some(&command))
            );
            return;
        }
        match command {
            Command::Exec { argv } => {
                if id == "suspend" {
                    self.suspend_locked();
                } else if let Some(action) = action_of(&argv) {
                    self.shell.services.power.run(action);
                }
            }
            Command::Dispatch { expression } => self.shell.services.hyprland.dispatch(&expression),
            Command::Lock => self.shell.shell_state.lock_requested.emit(()),
        }
    }

    /// `suspendLocked(argv)`: suspends once the session is locked (700 ms after), or after 3 s.
    pub fn suspend_locked(&self) {
        self.pending_suspend.set(true);
        self.shell.shell_state.lock_requested.emit(());
        if self.shell.shell_state.locked.get_untracked() {
            self.suspend_delay.restart();
        }
        self.suspend_fallback.restart();
    }

    /// `suspendNow()`.
    pub fn suspend_now(&self) {
        self.suspend_delay.stop();
        self.suspend_fallback.stop();
        if !self.pending_suspend.get_untracked() {
            return;
        }
        self.shell.services.power.run(PowerAction::Suspend);
        self.pending_suspend.set(false);
    }
}

impl Module for PowerMenu {
    fn close(&self) {
        let screens = self.screens.borrow_mut().take();
        drop(screens);
        self.suspend_delay.stop();
        self.suspend_fallback.stop();
        self.subscriptions.borrow_mut().clear();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Instant;

    use hypertk::core::EventLoop;

    use super::*;
    use crate::context::{DevHooks, HeadlessOptions, ShellContext};

    fn shell(dry_run: bool) -> Shell {
        ShellContext::headless(HeadlessOptions {
            hooks: DevHooks {
                dev_dryrun: dry_run,
                ..DevHooks::default()
            },
            ..HeadlessOptions::default()
        })
    }

    fn run_for(event_loop: &EventLoop, duration: Duration) {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            event_loop
                .dispatch(Some(Duration::from_millis(10)))
                .expect("the loop dispatches");
        }
    }

    fn count_locks(shell: &Shell) -> Rc<Cell<u32>> {
        let locks = Rc::new(Cell::new(0));
        let counter = locks.clone();
        shell
            .shell_state
            .lock_requested
            .connect(move |_| counter.set(counter.get() + 1))
            .detach();
        locks
    }

    #[test]
    fn run_calls_logind_the_dispatch_and_the_lock() {
        let shell = shell(false);
        let menu = PowerMenu::new(&shell).unwrap();
        assert!(!menu.dry_run);
        let locks = count_locks(&shell);
        shell.shell_state.power_menu_screen.set("HEADLESS-1".into());
        menu.run("poweroff");
        assert_eq!(shell.shell_state.power_menu_screen.get(), "");
        assert_eq!(shell.services.power.recorded(), ["poweroff"]);
        menu.run("reboot");
        assert_eq!(shell.services.power.recorded(), ["reboot"]);
        menu.run("logout");
        assert_eq!(shell.services.hyprland.dispatched(), ["hl.dsp.exit()"]);
        menu.run("lock");
        assert_eq!(locks.get(), 1);
        // An unknown action only closes the menu.
        shell.shell_state.power_menu_screen.set("HEADLESS-1".into());
        menu.run("hibernate");
        assert_eq!(shell.shell_state.power_menu_screen.get(), "");
        assert!(shell.services.power.recorded().is_empty());
        menu.close();
    }

    #[test]
    fn suspend_waits_for_the_lock() {
        let event_loop = EventLoop::new().unwrap();
        let shell = shell(false);
        let menu = PowerMenu::new(&shell).unwrap();
        let locks = count_locks(&shell);
        menu.run("suspend");
        assert_eq!(locks.get(), 1);
        assert!(menu.pending_suspend.get());
        // The lock comes: 700 ms later the suspend.
        run_for(&event_loop, Duration::from_millis(200));
        shell.shell_state.locked.set(true);
        run_for(&event_loop, Duration::from_millis(600));
        assert!(shell.services.power.recorded().is_empty());
        run_for(&event_loop, Duration::from_millis(250));
        assert_eq!(shell.services.power.recorded(), ["suspend"]);
        assert!(!menu.pending_suspend.get());
        // Already locked: 700 ms.
        menu.run("suspend");
        run_for(&event_loop, Duration::from_millis(800));
        assert_eq!(shell.services.power.recorded(), ["suspend"]);
        // Without a lock screen: after 3 s.
        shell.shell_state.locked.set(false);
        menu.run("suspend");
        run_for(&event_loop, Duration::from_millis(2800));
        assert!(shell.services.power.recorded().is_empty());
        run_for(&event_loop, Duration::from_millis(400));
        assert_eq!(shell.services.power.recorded(), ["suspend"]);
        // Nothing pending: nothing.
        menu.suspend_now();
        assert!(shell.services.power.recorded().is_empty());
    }

    #[test]
    fn a_dry_run_only_logs() {
        let shell = shell(true);
        let menu = PowerMenu::new(&shell).unwrap();
        assert!(menu.dry_run);
        let locks = count_locks(&shell);
        for id in ["poweroff", "reboot", "suspend", "lock", "logout"] {
            menu.run(id);
        }
        assert!(shell.services.power.recorded().is_empty());
        assert!(shell.services.hyprland.dispatched().is_empty());
        assert_eq!(locks.get(), 0);
        assert!(!menu.pending_suspend.get());
        // The log line's text.
        assert_eq!(
            format!(
                "power menu: dry run, would {}",
                power_menu_model::describe(power_menu_model::command("poweroff").as_ref())
            ),
            "power menu: dry run, would run loginctl poweroff"
        );
    }
}
