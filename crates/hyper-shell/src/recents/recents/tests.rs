// hyper-shell, no QML counterpart: the tests of Modules/Recents/Recents.qml's port (headless; expected values from
// Recents.qml's code and hyper-shell-logic's recents_layout).

use std::time::Instant;

use hypertk::core::EventLoop;
use hypertk::core::geom::Size as TkSize;
use hypertk::testing::HeadlessWindow;

use super::*;
use crate::context::{DevHooks, HeadlessOptions, ShellContext};
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::recents::recents_window::{PointerMode, RecentsPhase};
use crate::services::hyprland::{ClientInfo, MonitorPlace, WorkspaceInfo};

const SCREEN: &str = "HEADLESS-1";

fn shell(dev: bool) -> Shell {
    ShellContext::headless(HeadlessOptions {
        input: Some(
            r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#
                .to_owned(),
        ),
        hooks: DevHooks {
            dev,
            ..DevHooks::default()
        },
        ..HeadlessOptions::default()
    })
}

fn recents(shell: &Shell) -> Rc<Recents> {
    Recents::new(shell, &shell.overview_gesture).expect("a headless module")
}

fn workspace(id: i64, monitor: &str) -> WorkspaceInfo {
    WorkspaceInfo {
        id,
        name: id.to_string(),
        monitor: monitor.to_owned(),
    }
}

#[test]
fn headless_it_makes_no_window_and_no_target() {
    let shell = shell(false);
    let recents = recents(&shell);
    assert!(recents.windows().is_empty());
    assert!(recents.open_window().is_none());
    assert!(recents.ipc.borrow().is_none());
    assert!(!recents.dev);
    assert_eq!(recents.next_desk_token.get(), 1);
    assert!(!recents.workspace_rules.in_hyprland);
    assert!(!recents.thumbnails.available());
    recents.close();
}

#[test]
fn desks_made_here_get_keys_from_tokens_and_are_kept_per_output() {
    let shell = shell(false);
    let recents = recents(&shell);
    assert_eq!(recents.add_desk("DP-1", 3), "new:1");
    assert_eq!(recents.add_desk("DP-1", 4), "new:2");
    assert_eq!(recents.add_desk("DP-2", 11), "new:3");
    assert_eq!(recents.next_desk_token.get(), 4);
    let desks = recents.pending_desks.get();
    assert_eq!(
        desks["DP-1"],
        [
            PendingDesk {
                key: "new:1".into(),
                token: 1,
                id: 3,
                screen: None
            },
            PendingDesk {
                key: "new:2".into(),
                token: 2,
                id: 4,
                screen: None
            },
        ]
    );
    // keepDeskNumber: only when the number differs.
    recents.keep_desk_number("DP-1", "new:2", 7);
    assert_eq!(recents.pending_desks.get()["DP-1"][1].id, 7);
    recents.keep_desk_number("DP-1", "new:9", 8);
    assert_eq!(recents.pending_desks.get()["DP-1"][1].id, 7);
    // removeDesk, clearDesks.
    recents.remove_desk("DP-1", "new:1");
    assert_eq!(recents.pending_desks.get()["DP-1"].len(), 1);
    recents.remove_desk("DP-1", "new:1");
    recents.remove_desk("NONE", "new:1");
    recents.clear_desks("DP-2");
    assert!(recents.pending_desks.get()["DP-2"].is_empty());
    recents.clear_desks("NONE");
    assert!(!recents.pending_desks.get().contains_key("NONE"));
}

#[test]
fn resolved_desks_are_the_logic_s_resolve_pending_with_the_rules_ranges() {
    let shell = shell(false);
    let recents = recents(&shell);
    shell.services.hyprland.workspaces.set(vec![
        workspace(1, "DP-1"),
        workspace(3, "DP-2"),
        workspace(11, "DP-2"),
    ]);
    recents.workspace_rules.ranges.set(
        hyper_shell_logic::core::workspace_rules::ranges(
            r#"[{"workspaceString": "1", "monitor": "DP-1"}, {"workspaceString": "10", "monitor": "DP-1"},
                {"workspaceString": "11", "monitor": "DP-2"}, {"workspaceString": "20", "monitor": "DP-2"}]"#,
        ),
    );
    recents.add_desk("DP-2", 12);
    recents.add_desk("DP-1", 3);
    recents.add_desk("DP-1", 2);
    let workspaces = recents.workspace_list.get();
    assert_eq!(
        workspaces[0],
        Workspace {
            id: 1,
            name: Some("1".into()),
            monitor: Some("DP-1".into())
        }
    );
    let entries = vec![
        PendingDesk {
            key: "new:1".into(),
            token: 1,
            id: 12,
            screen: Some("DP-2".into()),
        },
        PendingDesk {
            key: "new:2".into(),
            token: 2,
            id: 3,
            screen: Some("DP-1".into()),
        },
        PendingDesk {
            key: "new:3".into(),
            token: 3,
            id: 2,
            screen: Some("DP-1".into()),
        },
    ];
    let rules = recents.workspace_rules.clone();
    let range_of = |screen: Option<&str>| screen.and_then(|screen| rules.range(screen));
    let expected = recents_layout::resolve_pending(&workspaces, &entries, Some(&range_of));
    let resolved = recents.resolved_desks.get();
    let mut flat: Vec<PendingDesk> = resolved.values().flatten().cloned().collect();
    flat.sort_by_key(|entry| entry.token);
    assert_eq!(flat, expected);
    // Desk 3 is taken by DP-2's workspace: DP-1's desk shows as the lowest free number of its range.
    let dp1 = &resolved["DP-1"];
    assert_eq!(dp1.iter().find(|e| e.key == "new:2").unwrap().id, 4);
    assert_eq!(dp1.iter().find(|e| e.key == "new:3").unwrap().id, 2);
    assert_eq!(recents.all_pending().len(), 3);
}

#[test]
fn the_dev_functions_refuse_without_the_dev_hook_or_an_open_window() {
    let shell = shell(false);
    let recents = recents(&shell);
    for answer in [
        recents.key("left"),
        recents.drag(0.0, 0.0, 1.0, 1.0, 100),
        recents.hold(0.0, 0.0, 1.0, 1.0, 100),
        recents.add("left"),
        recents.state_json(),
    ] {
        assert_eq!(answer, "HYPER_SHELL_DEV is not set");
    }
    let shell = self::shell(true);
    let recents = self::recents(&shell);
    for answer in [
        recents.key("left"),
        recents.drag(0.0, 0.0, 1.0, 1.0, 100),
        recents.hold(0.0, 0.0, 1.0, 1.0, 100),
        recents.add("left"),
    ] {
        assert_eq!(answer, "recents is closed");
    }
    assert_eq!(recents.state_json(), "closed");
    assert_eq!(
        KEY_NAMES,
        [
            "left", "right", "tab", "backtab", "enter", "delete", "escape"
        ]
    );
    assert_eq!(steps_of(100), 6);
    assert_eq!(steps_of(0), 1);
    assert_eq!(steps_of(8), 1, "Math.round(0.5) is 1");
    assert_eq!(steps_of(24), 2);
}

struct Open {
    shell: Shell,
    recents: Rc<Recents>,
    _window: HeadlessWindow,
    overview: Rc<RecentsOverview>,
    area: hyper_shell_logic::geometry::Rect,
}

/// An open overview of two desks (workspaces 1 and 2, a window each), workspace 1 shown.
fn open() -> Open {
    let _ = EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("a loop"));
    let shell = shell(true);
    let recents = recents(&shell);
    let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
    let area = profile.work_area.get();
    let window = HeadlessWindow::new(TkSize::new(area.width as f32, area.height as f32));
    let overview = RecentsOverview::new(&shell, &recents, profile, &window.content_item());
    recents.add_test_overview(overview.clone());
    window.frame(Duration::from_millis(1000));
    let hyprland = &shell.services.hyprland;
    hyprland.monitor_places.set(vec![MonitorPlace {
        name: SCREEN.into(),
        x: 0.0,
        y: 0.0,
        active_workspace: 1,
    }]);
    hyprland
        .workspaces
        .set(vec![workspace(1, SCREEN), workspace(2, SCREEN)]);
    hyprland.clients.set(
        [1_i64, 2]
            .iter()
            .map(|&id| ClientInfo {
                address: format!("a{id}"),
                workspace: id,
                focus_history_id: id - 1,
                at: (area.x, area.y),
                size: (area.width / 2.0, area.height / 2.0),
                class: "org.example.App".into(),
                title: if id == 1 {
                    format!("Window {id}")
                } else {
                    String::new()
                },
                ..ClientInfo::default()
            })
            .collect(),
    );
    shell.shell_state.toggle_recents(SCREEN);
    let mut t = 1000;
    while overview.phase.get() != RecentsPhase::Open && t < 3000 {
        t += 16;
        window.frame(Duration::from_millis(t));
    }
    assert_eq!(overview.phase.get(), RecentsPhase::Open);
    Open {
        shell,
        recents,
        _window: window,
        overview,
        area,
    }
}

#[test]
fn the_state_is_the_qml_s_json() {
    let o = open();
    let result = o.overview.result.get();
    let round = |v: f64| js::round(v) as i64;
    let tiles: Vec<String> = result
        .tiles
        .iter()
        .map(|t| {
            format!(
                "[{},{},{},{}]",
                round(t.x),
                round(t.y),
                round(t.width),
                round(t.height)
            )
        })
        .collect();
    let expected = format!(
        "{{\"screen\":\"{SCREEN}\",\"large\":true,\"phase\":\"open\",\"desks\":[\
         {{\"key\":\"workspace:2\",\"name\":\"2\",\"current\":false,\"windows\":[\"a2\"]}},\
         {{\"key\":\"workspace:1\",\"name\":\"1\",\"current\":true,\"windows\":[\"Window 1\"]}}],\
         \"tiles\":[{}],\"focus\":{},\"scroll\":{},\"maxScroll\":{}}}",
        tiles.join(","),
        o.overview.focus_index.get(),
        round(o.overview.scroll_value.get()),
        round(result.max_scroll),
    );
    assert_eq!(o.recents.state_json(), expected);
    assert!(o.recents.open_overview().is_some());
}

#[test]
fn keys_by_name_and_add_by_side() {
    let o = open();
    assert_eq!(o.recents.key("up"), "unknown key up");
    assert_eq!(
        o.recents.key("menu"),
        "unknown key menu",
        "not one of Recents.qml's names"
    );
    assert_eq!(o.recents.key("left"), "ok");
    assert!(o.overview.keyboard_used.get());
    let right = o.overview.right_desk_id.get();
    assert!(right > 0);
    assert_eq!(o.recents.add("right"), "ok");
    assert_eq!(o.overview.adding_side.get(), Some(Side::Right));
    let _ = &o.shell;
}

#[test]
fn a_played_drag_without_movement_is_a_tap() {
    let o = open();
    let tile = o.overview.tile(0).unwrap();
    let placed = tile.placed.get();
    let (x, y) = (
        placed.x + placed.width / 2.0,
        placed.y + placed.height / 2.0,
    );
    assert_eq!(o.recents.drag(x, y, 0.0, 0.0, 100), "ok");
    // Released at once: the desk under it is launched.
    assert_eq!(o.overview.phase.get(), RecentsPhase::Launching);
    assert_eq!(o.overview.anchor_id.get(), 2);
}

#[test]
fn a_played_drag_moves_every_16_ms_and_releases_at_the_last_step() {
    let o = open();
    let event_loop = EventLoop::current().expect("a loop");
    let (x, y) = (o.area.width / 2.0, 4.0);
    let started = Instant::now();
    assert_eq!(o.recents.drag(x, y, 160.0, 0.0, 96), "ok");
    let played = o.recents.played().expect("a played drag");
    assert_eq!(played.steps, 6);
    assert_eq!(
        (played.x, played.y, played.dx, played.dy),
        (x, y, 160.0, 0.0)
    );
    assert_eq!(o.overview.pointer.pressed.get(), -1);
    let deadline = Instant::now() + Duration::from_secs(3);
    while o.recents.played().is_some_and(|p| p.step < p.steps) && Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(4)))
            .expect("the loop");
    }
    assert_eq!(o.recents.played().unwrap().step, 6);
    assert!(
        started.elapsed() >= Duration::from_millis(6 * 16 - 8),
        "{:?}",
        started.elapsed()
    );
    // Released after the last move: the finger's scroll ended (mode back to undecided).
    assert_eq!(o.overview.pointer.mode.get(), PointerMode::Undecided);
}

#[test]
fn a_played_hold_waits_500_ms_before_it_moves() {
    let o = open();
    let event_loop = EventLoop::current().expect("a loop");
    let tile = o.overview.tile(1).unwrap();
    let placed = tile.placed.get();
    let (x, y) = (placed.x + 20.0, placed.y + 20.0);
    let started = Instant::now();
    assert_eq!(o.recents.hold(x, y, 0.0, -200.0, 160), "ok");
    let played = o.recents.played().unwrap();
    assert!(played.start - now_ms() > HOLD_DELAY_MS - 50.0);
    assert_eq!(o.overview.pointer.pressed_window.get(), "a1");
    // The long press (400 ms) picks the window up before the movement starts.
    let deadline = Instant::now() + Duration::from_secs(3);
    while o.recents.played().is_some_and(|p| p.step == 0) && Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(4)))
            .expect("the loop");
    }
    assert!(
        started.elapsed() >= Duration::from_millis(490),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(o.overview.pointer.mode.get(), PointerMode::Carry);
    while o.recents.played().is_some_and(|p| p.step < p.steps) && Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(4)))
            .expect("the loop");
    }
    assert_eq!(o.recents.played().unwrap().step, 10);
}
