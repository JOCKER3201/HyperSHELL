// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/TailscaleTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's TailscaleWidget (Modules/ControlCenter/BuiltinPlugins/TailscaleWidget.qml): connected while
// tailscaled's backend runs (Core/TailscaleState, the tailscale program); "Disconnected", "N online" (this device
// counted, as DMS does), "Log in" while the device has to be logged in (a tap logs in and opens the login page, as
// TailscaleService.login does), "Connecting…" or "Disconnecting…" while an action runs; the details list the devices of
// the tailnet. Offered while `tailscale status` answers. Connecting changes the machine's state: the dry run only logs
// it, unless HYPER_SHELL_TAILSCALE names a stand-in.
//
// PORT: `standIn` is `HYPER_SHELL_TAILSCALE` set; the details are tailscale_details.rs.
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::shade::tiles::tailscale_details;

/// The Tailscale tile: its `QsTileDef`, bound as TailscaleTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let tailscale = shell.tailscale_state();
    def.label.set("Tailscale".to_owned());
    {
        let tailscale = tailscale.clone();
        def.secondary.bind(move || {
            let action = tailscale.action.get();
            if action == "connect" || action == "login" {
                "Connecting…".to_owned()
            } else if action == "disconnect" {
                "Disconnecting…".to_owned()
            } else if tailscale.needs_login.get() {
                "Log in".to_owned()
            } else if tailscale.connected.get() {
                format!("{} online", tailscale.online_count.get())
            } else {
                "Disconnected".to_owned()
            }
        });
    }
    def.icon.set("device_hub".to_owned());
    {
        let tailscale = tailscale.clone();
        def.active.bind(move || tailscale.connected.get());
    }
    {
        let tailscale = tailscale.clone();
        def.shown.bind(move || tailscale.available.get());
    }
    def.stand_in.set(shell.hooks.tailscale.is_some());
    def.set_details(tailscale_details::factory());
    {
        // `onWatchedChanged: TailscaleState.watched = watched`
        let tailscale = tailscale.clone();
        def.keep(
            def.watched
                .on_change(move |&watched| tailscale.watched.set(watched)),
        );
    }
    def.set_toggle(move || tailscale.toggle());
    def
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::shade::tiles::internet_tile::test_support::{
        event_loop, fixture_tailscale, headless_with, program_log, run_for, run_until, test_dir,
        tile_state,
    };

    fn setup(name: &str, initial: &str, dry_run: bool) -> (Shell, std::path::PathBuf) {
        let dir = test_dir(name);
        let tailscale = fixture_tailscale(&dir, initial);
        let shell = headless_with(|hooks| {
            hooks.tailscale = Some(tailscale.clone());
            hooks.dev_dryrun = dry_run;
        });
        (shell, dir)
    }

    #[test]
    fn states_and_the_toggle_through_the_stand_in() {
        let event_loop = event_loop();
        let (shell, dir) = setup("tailscale", "stopped.json", false);
        let tile = new(&shell, "tailscale");
        assert_eq!(tile.label.get(), "Tailscale");
        assert!(tile.stand_in.get());
        assert!(tile.has_details.get());
        let tailscale = shell.tailscale_state();
        // Read at once: offered once the program answers with a status.
        run_until(&event_loop, "the status", || tile.shown.get());
        assert_eq!(
            tile_state(&tile),
            ("Disconnected".into(), "device_hub".into(), false, true)
        );

        // A tap brings it up (`tailscale up --timeout=300s`, tailscaleStatus.connectCommand).
        tile.activate();
        run_until(&event_loop, "connected", || {
            tile.active.get() && !tailscale.busy.get()
        });
        assert!(program_log(&dir, "tailscale").contains(&"up --timeout=300s".to_owned()));
        // This device and the phone are online (DMS counts this device).
        assert_eq!(
            tile_state(&tile),
            ("2 online".into(), "device_hub".into(), true, true)
        );

        // And down.
        tile.activate();
        run_until(&event_loop, "disconnected", || {
            !tile.active.get() && !tailscale.busy.get()
        });
        assert!(program_log(&dir, "tailscale").contains(&"down".to_owned()));
    }

    #[test]
    fn actions_and_login() {
        let event_loop = event_loop();
        let (shell, dir) = setup("tailscale-login", "needs-login.json", false);
        let tile = new(&shell, "tailscale");
        let tailscale = shell.tailscale_state();
        run_until(&event_loop, "the status", || tile.shown.get());
        assert_eq!(
            tile_state(&tile),
            ("Log in".into(), "device_hub".into(), false, true)
        );
        // An action under way names itself.
        for (action, label) in [
            ("connect", "Connecting…"),
            ("login", "Connecting…"),
            ("disconnect", "Disconnecting…"),
        ] {
            tailscale.action.set(action.to_owned());
            assert_eq!(tile.secondary.get(), label);
        }
        tailscale.action.set(String::new());
        // A tap while a login is needed logs in (`tailscale login --timeout=300s`).
        tile.activate();
        run_until(&event_loop, "the login", || {
            program_log(&dir, "tailscale").contains(&"login --timeout=300s".to_owned())
        });
        run_until(&event_loop, "connected", || {
            tile.active.get() && !tailscale.busy.get()
        });
    }

    #[test]
    fn hidden_without_tailscaled_and_the_dry_run() {
        let event_loop = event_loop();
        let (shell, dir) = setup("tailscale-dry", "stopped.json", true);
        // No status: not offered.
        std::fs::write(dir.join("status.json"), "tailscaled is not running").unwrap();
        let tile = new(&shell, "tailscale");
        let tailscale = shell.tailscale_state();
        run_until(&event_loop, "the first read", || {
            program_log(&dir, "tailscale")
                .iter()
                .any(|line| line.starts_with("status"))
        });
        run_for(&event_loop, Duration::from_millis(200));
        assert!(!tile.shown.get());
        tile.watchers.set(1);
        assert!(tailscale.watched.get());
        tile.watchers.set(0);

        std::fs::copy(dir.join("stopped.json"), dir.join("status.json")).unwrap();
        // TailscaleState.refresh does nothing while a read runs (the one `watched` started may still be under way).
        run_until(&event_loop, "the status", || {
            tailscale.refresh();
            tile.shown.get()
        });
        // The stand-in runs in a dry run; tailscale itself would only be logged.
        assert!(!tile.dry_run.get());
        tile.stand_in.set(false);
        assert!(tile.dry_run.get());
        tile.activate();
        run_for(&event_loop, Duration::from_millis(300));
        assert!(
            !program_log(&dir, "tailscale")
                .iter()
                .any(|line| line.starts_with("up"))
        );
        assert!(!tile.active.get());
    }
}
