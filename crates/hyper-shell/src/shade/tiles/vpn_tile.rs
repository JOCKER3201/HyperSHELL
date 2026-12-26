// Ported from hyper-shell (Apache-2.0):
//   Modules/Shade/Tiles/VpnTile.qml
// See LICENSES/Apache-2.0.txt.
//
// DankMaterialShell's VpnWidget (Modules/ControlCenter/BuiltinPlugins/VpnWidget.qml): NetworkManager's VPN profiles
// (Core/VpnConnections). "Connecting…" while one comes up, "Disconnected", the active profile's name, or "name +N" for
// several; a tap takes every profile down, or brings up the one used last; the details list the profiles, each with
// its own switch. Offered where there is a profile. Connecting changes the machine's state: the dry run only logs it,
// unless HYPER_SHELL_NMCLI names a stand-in.
//
// PORT: `standIn` is `HYPER_SHELL_NMCLI` set; the details are vpn_details.rs.
//
// Owner: p2-tiles-network.

use std::rc::Rc;

use hyper_shell_logic::core::nmcli_output::SummaryKind;

use crate::context::Shell;
use crate::shade::tiles::qs_tile_def::QsTileDef;
use crate::shade::tiles::vpn_details;

/// The Vpn tile: its `QsTileDef`, bound as VpnTile.qml binds it (the registry's constructor).
pub fn new(shell: &Shell, key: &str) -> Rc<QsTileDef> {
    let def = QsTileDef::new(shell, key);
    let vpn = shell.vpn_connections();
    def.label.set("VPN".to_owned());
    {
        let vpn = vpn.clone();
        def.secondary.bind(move || {
            let summary = vpn.summary.get();
            match summary.kind {
                SummaryKind::Connecting => "Connecting…".to_owned(),
                SummaryKind::Disconnected => "Disconnected".to_owned(),
                SummaryKind::Connected if summary.more > 0 => {
                    format!("{} +{}", summary.name, summary.more)
                }
                SummaryKind::Connected => summary.name,
            }
        });
    }
    {
        let vpn = vpn.clone();
        def.icon.bind(move || {
            if vpn.connected.get() {
                "vpn_key"
            } else {
                "vpn_key_off"
            }
            .to_owned()
        });
    }
    {
        let vpn = vpn.clone();
        def.active.bind(move || vpn.connected.get());
    }
    {
        let vpn = vpn.clone();
        def.shown
            .bind(move || vpn.profiles.with(|profiles| !profiles.is_empty()));
    }
    def.stand_in.set(shell.hooks.nmcli.is_some());
    def.set_details(vpn_details::factory());
    {
        // `onWatchedChanged: VpnConnections.watched = watched`
        let vpn = vpn.clone();
        def.keep(
            def.watched
                .on_change(move |&watched| vpn.watched.set(watched)),
        );
    }
    def.set_toggle(move || vpn.toggle());
    def
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::shade::tiles::internet_tile::test_support::{
        OFFICE_VPN, WG_HOME, event_loop, fixture_nmcli, headless_with, program_log, run_for,
        run_until, test_dir, tile_state,
    };

    fn setup(name: &str, dry_run: bool) -> (Shell, std::path::PathBuf) {
        let dir = test_dir(name);
        let nmcli = fixture_nmcli(&dir);
        let shell = headless_with(|hooks| {
            hooks.nmcli = Some(nmcli.clone());
            hooks.dev_dryrun = dry_run;
        });
        (shell, dir)
    }

    #[test]
    fn states_and_the_toggle_through_the_stand_in() {
        let event_loop = event_loop();
        let (shell, dir) = setup("vpn", false);
        let tile = new(&shell, "vpn");
        assert_eq!(tile.label.get(), "VPN");
        assert!(tile.stand_in.get());
        assert!(tile.has_details.get());
        let vpn = shell.vpn_connections();
        // The listing's VPN and WireGuard profiles ("Office: VPN", "wg-home"), none up.
        run_until(&event_loop, "the profiles", || tile.shown.get());
        assert_eq!(vpn.profiles.get().len(), 2);
        assert_eq!(
            tile_state(&tile),
            ("Disconnected".into(), "vpn_key_off".into(), false, true)
        );

        // A tap brings up the profile used last (the latest timestamp: wg-home, 1700000200).
        tile.activate();
        run_until(&event_loop, "wg-home up", || {
            tile.active.get() && vpn.pending_uuid.get().is_empty()
        });
        assert!(program_log(&dir, "nmcli").contains(&format!("connection up uuid {WG_HOME}")));
        assert_eq!(
            tile_state(&tile),
            ("wg-home".into(), "vpn_key".into(), true, true)
        );

        // A tap while one is up takes it down.
        tile.activate();
        run_until(&event_loop, "wg-home down", || {
            !tile.active.get() && !vpn.busy.get()
        });
        assert!(program_log(&dir, "nmcli").contains(&format!("connection down uuid {WG_HOME}")));
    }

    #[test]
    fn summaries() {
        let event_loop = event_loop();
        let (shell, dir) = setup("vpn-summaries", false);
        let tile = new(&shell, "vpn");
        let vpn = shell.vpn_connections();
        run_until(&event_loop, "the profiles", || tile.shown.get());
        let write = |office: &str, wg: &str| {
            let listing = std::fs::read_to_string(dir.join("connections.txt"))
                .unwrap()
                .replace(
                    &format!("{OFFICE_VPN}:vpn:no:"),
                    &format!("{OFFICE_VPN}:vpn:{office}"),
                )
                .replace(
                    &format!("{WG_HOME}:wireguard:no:"),
                    &format!("{WG_HOME}:wireguard:{wg}"),
                );
            std::fs::write(dir.join("connections.txt"), listing).unwrap();
            vpn.refresh();
        };
        // Both up: the first active name (nmcli's order) and "+1".
        write("yes:activated", "yes:activated");
        run_until(&event_loop, "two profiles up", || {
            vpn.summary.get().more == 1
        });
        assert_eq!(
            tile_state(&tile),
            ("Office: VPN +1".into(), "vpn_key".into(), true, true)
        );
        // One coming up: "Connecting…" (DMS's summary), still active for the other.
        std::fs::copy(
            dir.join("down-".to_owned() + OFFICE_VPN + ".txt"),
            dir.join("connections.txt"),
        )
        .unwrap();
        write("yes:activated", "yes:activating");
        run_until(&event_loop, "one activating", || {
            tile.secondary.get() == "Connecting…"
        });
        assert!(tile.active.get());
        // A connect started here is pending at once: "Connecting…" before NetworkManager says so.
        std::fs::copy(
            dir.join("down-".to_owned() + OFFICE_VPN + ".txt"),
            dir.join("connections.txt"),
        )
        .unwrap();
        vpn.refresh();
        run_until(&event_loop, "none up", || {
            tile.secondary.get() == "Disconnected"
        });
        vpn.pending_uuid.set(OFFICE_VPN.to_owned());
        assert_eq!(
            tile_state(&tile),
            ("Connecting…".into(), "vpn_key_off".into(), false, true)
        );
    }

    #[test]
    fn hidden_without_profiles_and_the_dry_run() {
        let event_loop = event_loop();
        let (shell, dir) = setup("vpn-dry", true);
        // Only the wired and Wi-Fi profiles: no VPN.
        let listing: String = std::fs::read_to_string(dir.join("connections.txt"))
            .unwrap()
            .lines()
            .filter(|line| !line.contains(":vpn:") && !line.contains(":wireguard:"))
            .map(|line| format!("{line}\n"))
            .collect();
        std::fs::write(dir.join("connections.txt"), listing).unwrap();
        let tile = new(&shell, "vpn");
        let vpn = shell.vpn_connections();
        let nm = shell.nm_connections();
        run_until(&event_loop, "the listing", || nm.known.get());
        assert!(!tile.shown.get());
        assert!(vpn.profiles.get().is_empty());
        tile.watchers.set(1);
        assert!(vpn.watched.get());
        tile.watchers.set(0);

        // The fixture's profiles back; nmcli itself (no stand-in) is held back in a dry run.
        std::fs::copy(
            dir.join("down-".to_owned() + WG_HOME + ".txt"),
            dir.join("connections.txt"),
        )
        .unwrap();
        vpn.refresh();
        run_until(&event_loop, "the profiles", || tile.shown.get());
        tile.stand_in.set(false);
        assert!(tile.dry_run.get());
        tile.activate();
        run_for(&event_loop, Duration::from_millis(300));
        assert!(
            !program_log(&dir, "nmcli")
                .iter()
                .any(|line| line.starts_with("connection up"))
        );
    }
}
