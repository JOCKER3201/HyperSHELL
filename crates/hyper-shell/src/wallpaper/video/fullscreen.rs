// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/hyprland.rs (fullscreen_in, fullscreen_monitors, shown_workspaces, fullscreen_workspaces)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: the monitors and clients come from the shell's Hyprland adapter (its tracked `monitor_places`, `clients`,
// `monitor_states` and `client_states`, which follow Hyprland's events) instead of `j/monitors` and `j/clients`
// requests every 5 s (the screensaver) and every 2 s (the wallpaper): the outputs showing a fullscreen window are a
// memo, and "polling" is following it. This
// is the seam for the embedded backend (docs/SHELL-P5.md, "Seams"): `FullscreenOutputs` is all the screensaver and
// the wallpaper read.
//
// Owner: p5-wallpaper-video.

use std::rc::Rc;

use hypertk::{Memo, Prop};

use crate::services::hyprland::{
    ClientInfo, ClientState, HyprlandState, MonitorPlace, MonitorState,
};

/// A monitor of the adapter as the rule reads it (one without a state shows no workspace).
fn monitor_shown(place: &MonitorPlace, state: Option<&MonitorState>) -> MonitorShown {
    let state = state.cloned().unwrap_or_default();
    MonitorShown {
        name: place.name.clone(),
        disabled: state.disabled,
        active_workspace: state.active_workspace,
        special_workspace: state.special_workspace,
    }
}

/// A client of the adapter as the rule reads it (one without a state is not mapped).
fn client_shown(client: &ClientInfo, state: Option<&ClientState>) -> ClientShown {
    let state = state.cloned().unwrap_or_default();
    ClientShown {
        mapped: state.mapped,
        hidden: client.hidden,
        fullscreen_mode: i64::from(state.fullscreen_mode),
        workspace: state.workspace,
    }
}

/// Hyprland's internal fullscreen mode for real fullscreen (1 is maximized; 3 is both).
pub const FULLSCREEN_MODE_FULL: i64 = 2;

/// A monitor as the rule reads it. Workspaces are named by their addressable names (`WorkspaceRef::address`):
/// Hyprland 0.57.2 gives special workspaces no id (PORT: mpvbackground matched the older `id`s).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorShown {
    pub name: String,
    pub disabled: bool,
    /// The active workspace's addressable name, "" when it has none.
    pub active_workspace: String,
    /// The special workspace shown on it (`"special:NAME"`), "" when none is shown.
    pub special_workspace: String,
}

/// A client as the rule reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientShown {
    pub mapped: bool,
    pub hidden: bool,
    /// Hyprland's internal fullscreen mode (`fullscreen` of `j/clients`).
    pub fullscreen_mode: i64,
    /// Its workspace's addressable name, "" when it has none (never matches a monitor's "").
    pub workspace: String,
}

/// The names of the enabled monitors whose shown workspaces (the active one and a shown special one) hold a client
/// that is mapped, not hidden and in real fullscreen (mode 2 or more), in the monitors' order.
pub fn fullscreen_monitors(monitors: &[MonitorShown], clients: &[ClientShown]) -> Vec<String> {
    let fullscreen: Vec<&str> = clients
        .iter()
        .filter(|client| {
            client.mapped
                && !client.hidden
                && client.fullscreen_mode >= FULLSCREEN_MODE_FULL
                && !client.workspace.is_empty()
        })
        .map(|client| client.workspace.as_str())
        .collect();
    monitors
        .iter()
        .filter(|monitor| !monitor.disabled)
        .filter(|monitor| {
            shown_workspaces(monitor).any(|workspace| fullscreen.contains(&workspace))
        })
        .map(|monitor| monitor.name.clone())
        .collect()
}

/// A monitor's active workspace and its special workspace when one is shown (an empty name is none).
fn shown_workspaces(monitor: &MonitorShown) -> impl Iterator<Item = &str> {
    [
        monitor.active_workspace.as_str(),
        monitor.special_workspace.as_str(),
    ]
    .into_iter()
    .filter(|workspace| !workspace.is_empty())
}

/// mpvbackground's `fullscreen_on`: whether any of `outputs` (empty = any output) is in `fullscreen`.
pub fn fullscreen_on(fullscreen: &[String], outputs: &[String]) -> bool {
    if outputs.is_empty() {
        !fullscreen.is_empty()
    } else {
        fullscreen.iter().any(|name| outputs.contains(name))
    }
}

/// The outputs that show a window in real fullscreen, kept current.
pub struct FullscreenOutputs {
    /// Their names (empty outside Hyprland: nothing holds back, nothing pauses).
    pub outputs: Memo<Vec<String>>,
}

impl FullscreenOutputs {
    /// Followed from the Hyprland adapter's `monitor_places` with `monitor_states` and `clients` with
    /// `client_states` (docs/SHELL-P5.md, request R3 adds those two props).
    pub fn from_hyprland(hyprland: &Rc<HyprlandState>) -> Rc<FullscreenOutputs> {
        let hyprland = hyprland.clone();
        let outputs = Memo::new(move || {
            let monitors = hyprland.monitor_places.with(|places| {
                hyprland.monitor_states.with(|states| {
                    places
                        .iter()
                        .map(|place| monitor_shown(place, states.get(&place.name)))
                        .collect::<Vec<_>>()
                })
            });
            let clients = hyprland.clients.with(|clients| {
                hyprland.client_states.with(|states| {
                    clients
                        .iter()
                        .map(|client| client_shown(client, states.get(&client.address)))
                        .collect::<Vec<_>>()
                })
            });
            fullscreen_monitors(&monitors, &clients)
        });
        Rc::new(FullscreenOutputs { outputs })
    }

    /// A fixed list the test sets.
    #[allow(dead_code, reason = "the tests of the wallpaper and the screensaver")]
    pub fn fixed(outputs: Prop<Vec<String>>) -> Rc<FullscreenOutputs> {
        Rc::new(FullscreenOutputs {
            outputs: outputs.read_only(),
        })
    }

    /// Whether any of `outputs` (empty = any) shows a fullscreen window, tracked.
    pub fn on(&self, outputs: &[String]) -> bool {
        self.outputs
            .with(|fullscreen| fullscreen_on(fullscreen, outputs))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::Value;

    use super::*;

    /// mpvbackground's fixture: HDMI-A-1 shows workspace 1; DP-3 shows workspace 11 (and the special workspace
    /// `special` when given).
    fn monitors(special_on_dp3: Option<&str>) -> Vec<MonitorShown> {
        vec![
            MonitorShown {
                name: "HDMI-A-1".into(),
                disabled: false,
                active_workspace: "1".into(),
                special_workspace: String::new(),
            },
            MonitorShown {
                name: "DP-3".into(),
                disabled: false,
                active_workspace: "11".into(),
                special_workspace: special_on_dp3.unwrap_or_default().into(),
            },
        ]
    }

    fn client(workspace: &str, fullscreen_mode: i64, mapped: bool, hidden: bool) -> ClientShown {
        ClientShown {
            mapped,
            hidden,
            fullscreen_mode,
            workspace: workspace.into(),
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    /// mpvbackground's `fullscreen_in`: a fullscreen window on a shown workspace of one of `outputs` (empty = all).
    fn fullscreen_in(
        monitors: &[MonitorShown],
        clients: &[ClientShown],
        outputs: &[String],
    ) -> bool {
        fullscreen_on(&fullscreen_monitors(monitors, clients), outputs)
    }

    #[test]
    fn real_fullscreen_on_a_covered_monitor_counts() {
        let clients = [client("11", 2, true, false)];
        assert!(fullscreen_in(&monitors(None), &clients, &names(&["DP-3"])));
    }

    #[test]
    fn fullscreen_mode_3_counts() {
        let clients = [client("11", 3, true, false)];
        assert!(fullscreen_in(&monitors(None), &clients, &names(&["DP-3"])));
    }

    #[test]
    fn maximized_and_plain_windows_do_not_count() {
        let clients = [client("11", 1, true, false)];
        assert!(!fullscreen_in(&monitors(None), &clients, &names(&["DP-3"])));
        assert!(!fullscreen_in(&monitors(None), &clients, &[]));
        let plain = [client("11", 0, true, false), client("1", 0, true, false)];
        assert!(!fullscreen_in(&monitors(None), &plain, &[]));
    }

    #[test]
    fn hidden_and_unmapped_do_not_count() {
        let hidden = [client("11", 2, true, true)];
        let unmapped = [client("11", 2, false, false)];
        assert!(!fullscreen_in(&monitors(None), &hidden, &names(&["DP-3"])));
        assert!(!fullscreen_in(
            &monitors(None),
            &unmapped,
            &names(&["DP-3"])
        ));
    }

    #[test]
    fn fullscreen_on_another_monitor_or_a_background_workspace_does_not_count() {
        let clients = [client("1", 2, true, false)];
        assert!(!fullscreen_in(&monitors(None), &clients, &names(&["DP-3"])));
        assert!(fullscreen_in(
            &monitors(None),
            &clients,
            &names(&["HDMI-A-1"])
        ));
        assert!(fullscreen_in(
            &monitors(None),
            &clients,
            &names(&["DP-3", "HDMI-A-1"])
        ));
        let background = [client("12", 2, true, false)];
        assert!(!fullscreen_in(&monitors(None), &background, &[]));
        let unknown = [client("11", 2, true, false), client("1", 2, true, false)];
        assert!(!fullscreen_in(&monitors(None), &unknown, &names(&["DP-9"])));
    }

    #[test]
    fn special_workspace_counts_only_while_shown() {
        let clients = [client("special:magic", 2, true, false)];
        assert!(
            !fullscreen_in(&monitors(None), &clients, &names(&["DP-3"])),
            "special workspace not shown"
        );
        assert!(
            fullscreen_in(
                &monitors(Some("special:magic")),
                &clients,
                &names(&["DP-3"])
            ),
            "special workspace shown"
        );
        assert!(
            !fullscreen_in(
                &monitors(Some("special:magic")),
                &clients,
                &names(&["HDMI-A-1"])
            ),
            "shown on another monitor"
        );
        assert!(!fullscreen_in(
            &monitors(Some("special:other")),
            &clients,
            &names(&["DP-3"])
        ));
    }

    #[test]
    fn disabled_monitors_and_missing_workspaces_do_not_match() {
        let mut disabled = monitors(None);
        disabled[1].disabled = true;
        assert!(!fullscreen_in(
            &disabled,
            &[client("11", 2, true, false)],
            &[]
        ));
        // A client without a workspace and a monitor without one: "" never matches.
        let empty = vec![MonitorShown {
            name: "DP-3".into(),
            ..MonitorShown::default()
        }];
        assert!(!fullscreen_in(&empty, &[client("", 2, true, false)], &[]));
        assert!(fullscreen_monitors(&[], &[client("1", 2, true, false)]).is_empty());
    }

    #[test]
    fn fullscreen_is_reported_per_monitor() {
        let none: Vec<String> = Vec::new();
        let m = monitors(None);
        assert_eq!(
            fullscreen_monitors(&m, &[client("11", 2, true, false)]),
            names(&["DP-3"])
        );
        assert_eq!(
            fullscreen_monitors(&m, &[client("1", 2, true, false)]),
            names(&["HDMI-A-1"])
        );
        assert_eq!(
            fullscreen_monitors(
                &m,
                &[client("1", 2, true, false), client("11", 3, true, false)]
            ),
            names(&["HDMI-A-1", "DP-3"])
        );
        assert_eq!(
            fullscreen_monitors(&m, &[client("11", 1, true, false)]),
            none,
            "maximized"
        );
        assert_eq!(
            fullscreen_monitors(&m, &[client("11", 2, true, true)]),
            none,
            "hidden"
        );
        assert_eq!(
            fullscreen_monitors(&m, &[client("11", 2, false, false)]),
            none,
            "unmapped"
        );
        assert_eq!(
            fullscreen_monitors(&m, &[client("12", 2, true, false)]),
            none,
            "background workspace"
        );
        assert_eq!(
            fullscreen_monitors(&m, &[client("special:magic", 2, true, false)]),
            none,
            "special workspace not shown"
        );
        assert_eq!(
            fullscreen_monitors(
                &monitors(Some("special:magic")),
                &[client("special:magic", 2, true, false)]
            ),
            names(&["DP-3"]),
            "special workspace shown"
        );
        let many = [
            client("11", 0, true, false),
            client("11", 1, true, false),
            client("12", 2, true, false),
            client("11", 2, true, false),
        ];
        assert!(fullscreen_in(&m, &many, &names(&["DP-3"])));
    }

    #[test]
    fn fullscreen_on_with_empty_and_named_outputs() {
        assert!(!fullscreen_on(&[], &[]));
        assert!(fullscreen_on(&names(&["DP-3"]), &[]));
        assert!(fullscreen_on(
            &names(&["DP-3"]),
            &names(&["DP-3", "HDMI-A-1"])
        ));
        assert!(!fullscreen_on(&names(&["DP-3"]), &names(&["HDMI-A-1"])));
        assert!(!fullscreen_on(&[], &names(&["DP-3"])));
        let fixed = FullscreenOutputs::fixed(Prop::new(names(&["DP-3"])));
        assert!(fixed.on(&[]));
        assert!(!fixed.on(&names(&["HDMI-A-1"])));
    }

    /// A fixture of hypertk-svc-hyprland's tests (`j/...` replies as Hyprland 0.57.2 writes them).
    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../hypertk/crates/svc-hyprland/tests/fixtures")
                .join(name),
        )
        .expect("hypertk-svc-hyprland's fixture")
    }

    /// The monitors that show a fullscreen window, read from the replies' JSON directly.
    fn expected_from_json(monitors: &[Value], clients: &[Value]) -> Vec<String> {
        let fullscreen: Vec<&str> = clients
            .iter()
            .filter(|client| {
                client["mapped"].as_bool() == Some(true)
                    && client["hidden"].as_bool() == Some(false)
                    && client["fullscreen"].as_i64().unwrap_or(0) >= 2
            })
            .filter_map(|client| client["workspace"]["address"].as_str())
            .filter(|address| !address.is_empty())
            .collect();
        monitors
            .iter()
            .filter(|monitor| monitor["disabled"].as_bool() != Some(true))
            .filter(|monitor| {
                ["activeWorkspace", "specialWorkspace"].iter().any(|key| {
                    monitor[*key]["address"]
                        .as_str()
                        .is_some_and(|address| !address.is_empty() && fullscreen.contains(&address))
                })
            })
            .map(|monitor| monitor["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Fills a headless adapter from the replies, as `apply_change` does.
    fn fill(hyprland: &HyprlandState, monitors_json: &str, clients_json: &str) {
        let monitors: Vec<hypertk_svc_hyprland::Monitor> =
            serde_json::from_str(monitors_json).unwrap();
        let clients: Vec<hypertk_svc_hyprland::Client> =
            serde_json::from_str(clients_json).unwrap();
        hyprland
            .monitor_places
            .set(monitors.iter().map(MonitorPlace::from_monitor).collect());
        hyprland.monitor_states.set(
            monitors
                .iter()
                .map(|monitor| (monitor.name.clone(), MonitorState::from_monitor(monitor)))
                .collect::<BTreeMap<_, _>>(),
        );
        hyprland
            .clients
            .set(clients.iter().map(ClientInfo::from_client).collect());
        hyprland.client_states.set(
            clients
                .iter()
                .map(|client| {
                    (
                        format!("{:x}", client.address.0),
                        ClientState::from_client(client),
                    )
                })
                .collect::<BTreeMap<_, _>>(),
        );
    }

    #[test]
    fn from_hyprland_follows_the_adapter() {
        let hyprland = HyprlandState::headless();
        let fullscreen = FullscreenOutputs::from_hyprland(&hyprland);
        assert!(
            fullscreen.outputs.get().is_empty(),
            "nothing without a backend"
        );

        let monitors_json = fixture("monitors.json");
        let clients_json = fixture("clients.json");
        let monitors: Vec<Value> = serde_json::from_str(&monitors_json).unwrap();
        let mut clients: Vec<Value> = serde_json::from_str(&clients_json).unwrap();
        fill(&hyprland, &monitors_json, &clients_json);
        assert_eq!(
            fullscreen.outputs.get(),
            expected_from_json(&monitors, &clients)
        );

        // Each client in turn in real fullscreen: the monitor showing its workspace (the special one included).
        for index in 0..clients.len() {
            let mut changed = clients.clone();
            changed[index]["fullscreen"] = Value::from(2);
            let text = serde_json::to_string(&changed).unwrap();
            fill(&hyprland, &monitors_json, &text);
            let expected = expected_from_json(&monitors, &changed);
            assert!(
                !expected.is_empty(),
                "the fixture's client {index} is on a shown workspace"
            );
            assert_eq!(fullscreen.outputs.get(), expected, "client {index}");
            assert!(fullscreen.on(&[]));
        }
        // Maximized only: nothing.
        for client in &mut clients {
            client["fullscreen"] = Value::from(1);
        }
        fill(
            &hyprland,
            &monitors_json,
            &serde_json::to_string(&clients).unwrap(),
        );
        assert!(fullscreen.outputs.get().is_empty());
        // A client without a state is not mapped; a monitor without one shows no workspace.
        for client in &mut clients {
            client["fullscreen"] = Value::from(2);
        }
        fill(
            &hyprland,
            &monitors_json,
            &serde_json::to_string(&clients).unwrap(),
        );
        assert!(!fullscreen.outputs.get().is_empty());
        hyprland.client_states.set(BTreeMap::new());
        assert!(
            fullscreen.outputs.get().is_empty(),
            "clients without states"
        );
        fill(
            &hyprland,
            &monitors_json,
            &serde_json::to_string(&clients).unwrap(),
        );
        hyprland.monitor_states.set(BTreeMap::new());
        assert!(
            fullscreen.outputs.get().is_empty(),
            "monitors without states"
        );
    }
}
