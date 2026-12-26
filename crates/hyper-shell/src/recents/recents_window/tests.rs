// hyper-shell, no QML counterpart: the tests of Modules/Recents/RecentsWindow.qml's port (headless `RecentsOverview`s
// with the Hyprland adapter's props set; expected values from hyper-shell-logic's recents_layout, transition and
// motion, the QML's constants and Qt's documented easing curves).

use std::time::Instant;

use hypertk::core::EventLoop;
use hypertk::core::geom::Size as TkSize;
use hypertk::scene::{BufferTransform, LiveFrame, TextureId};
use hypertk::testing::HeadlessWindow;

use super::*;
use crate::context::{DevHooks, HeadlessOptions, ShellContext};
use crate::services::hyprland::{ClientInfo, MonitorPlace, WorkspaceInfo};

const SCREEN: &str = "HEADLESS-1";
const POINTER: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn event_loop() -> EventLoop {
    EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
}

struct Fixture {
    shell: Shell,
    recents: Rc<Recents>,
    window: HeadlessWindow,
    overview: Rc<RecentsOverview>,
    area: Rect,
    /// The time of the last synthetic frame, ms.
    time: Cell<u64>,
}

impl Fixture {
    /// Frames every 16 ms for `duration` ms (synthetic times: the app clock and the window's clock).
    fn advance(&self, duration: u64) {
        let end = self.time.get() + duration;
        let mut t = self.time.get();
        while t < end {
            t = (t + 16).min(end);
            self.window.frame(ms(t));
        }
        self.time.set(end);
    }

    /// One frame `duration` ms on.
    fn frame_after(&self, duration: u64) {
        let t = self.time.get() + duration;
        self.window.frame(ms(t));
        self.time.set(t);
    }

    /// Runs the loop until `done` holds, at most 5 s (real time: timers, and the app clock's fallback ticks).
    fn run_until(&self, done: impl Fn() -> bool) -> bool {
        let event_loop = event_loop();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            if Instant::now() > deadline {
                return false;
            }
            event_loop.dispatch(Some(ms(5))).expect("the loop");
        }
        true
    }

    fn hyprland(&self) -> &HyprlandState {
        &self.shell.services.hyprland
    }

    /// Opens the overview by `ShellState.toggleRecents` and runs the opening to its end (synthetic frames).
    fn open(&self) {
        self.shell.shell_state.toggle_recents(SCREEN);
        assert_eq!(self.overview.phase.get(), RecentsPhase::Opening);
        self.advance(700);
        assert_eq!(self.overview.phase.get(), RecentsPhase::Open);
    }

    /// A tile's centre in the window.
    fn tile_centre(&self, index: i64) -> (f64, f64) {
        let placed = self.overview.tile(index).expect("a tile").placed.get();
        (
            placed.x + placed.width / 2.0,
            placed.y + placed.height / 2.0,
        )
    }

    fn dispatched(&self) -> Vec<String> {
        self.hyprland().dispatched()
    }
}

fn fixture_with(input: &str, thumbnails: Rc<Thumbnails>) -> Fixture {
    let _ = event_loop();
    let shell = ShellContext::headless(HeadlessOptions {
        input: Some(input.to_owned()),
        hooks: DevHooks {
            dev: true,
            ..DevHooks::default()
        },
        ..HeadlessOptions::default()
    });
    let recents = Recents::with_thumbnails(&shell, &shell.overview_gesture, thumbnails);
    let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
    let area = profile.work_area.get();
    let window = HeadlessWindow::new(TkSize::new(area.width as f32, area.height as f32));
    let overview = RecentsOverview::new(&shell, &recents, profile, &window.content_item());
    recents.add_test_overview(overview.clone());
    // The thread's app clock goes on from an earlier fixture's frames.
    let start = (hypertk::FrameClock::app().now().as_millis() as u64 + 16).max(1000);
    window.frame(ms(start));
    Fixture {
        shell,
        recents,
        window,
        overview,
        area,
        time: Cell::new(start),
    }
}

fn fixture() -> Fixture {
    fixture_with(POINTER, Thumbnails::none())
}

fn workspace(id: i64, monitor: &str) -> WorkspaceInfo {
    WorkspaceInfo {
        id,
        name: id.to_string(),
        monitor: monitor.to_owned(),
    }
}

/// A client at (x, y) in the area windows get on SCREEN.
fn client(f: &Fixture, address: &str, workspace: i64, x: f64, y: f64, focus: i64) -> ClientInfo {
    ClientInfo {
        address: address.to_owned(),
        workspace,
        hidden: false,
        floating: false,
        fullscreen: false,
        focus_history_id: focus,
        at: (f.area.x + x, f.area.y + y),
        size: (f.area.width / 2.0, f.area.height / 2.0),
        class: "org.example.App".to_owned(),
        title: format!("Window {address}"),
    }
}

/// Workspaces 1..=n on SCREEN with a window each (`w<id>`, the lower ids focused last), workspace `active` shown.
fn populate(f: &Fixture, count: i64, active: i64) {
    let hyprland = f.hyprland();
    hyprland.monitor_places.set(vec![MonitorPlace {
        name: SCREEN.to_owned(),
        x: 0.0,
        y: 0.0,
        active_workspace: active,
    }]);
    hyprland
        .workspaces
        .set((1..=count).map(|id| workspace(id, SCREEN)).collect());
    hyprland.clients.set(
        (1..=count)
            .map(|id| client(f, &format!("a{id}"), id, 0.0, 0.0, id - 1))
            .collect(),
    );
}

fn tk(x: f64, y: f64) -> TkPoint {
    TkPoint::new(x as f32, y as f32)
}

fn emphasized(t: f32) -> f64 {
    f64::from(curve_interpolator(Curve::Emphasized).interpolate(t))
}

#[test]
fn dispatches_are_the_qml_lua_strings() {
    assert_eq!(lua_string("DP-1"), "\"DP-1\"");
    assert_eq!(lua_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(
        focus_workspace_dispatch(3),
        "hl.dsp.focus({ workspace = 3 })"
    );
    assert_eq!(
        focus_monitor_dispatch("HDMI-A-1"),
        "hl.dsp.focus({ monitor = \"HDMI-A-1\" })"
    );
    assert_eq!(
        focus_window_dispatch("55d0"),
        "hl.dsp.focus({ window = \"address:0x55d0\" })"
    );
    assert_eq!(
        close_window_dispatch("55d0"),
        "hl.dsp.window.close({ window = \"address:0x55d0\" })"
    );
    assert_eq!(
        move_window_dispatch(12, "55d0"),
        "hl.dsp.window.move({ workspace = 12, window = \"address:0x55d0\", follow = false })"
    );
    assert_eq!(RecentsPhase::Homing.name(), "homing");
    assert_eq!(RecentsPhase::Closed.name(), "closed");
}

#[test]
fn desks_are_the_layout_s_desks_with_their_windows_placed_in_the_area() {
    let f = fixture();
    let hyprland = f.hyprland();
    hyprland.monitor_places.set(vec![
        MonitorPlace {
            name: SCREEN.to_owned(),
            x: 0.0,
            y: 0.0,
            active_workspace: 1,
        },
        MonitorPlace {
            name: "OTHER-1".to_owned(),
            x: 1280.0,
            y: 0.0,
            active_workspace: 4,
        },
    ]);
    hyprland.workspaces.set(vec![
        workspace(1, SCREEN),
        workspace(2, SCREEN),
        workspace(3, SCREEN),
        workspace(4, "OTHER-1"),
    ]);
    let mut hidden = client(&f, "d4", 3, 5.0, 5.0, 3);
    hidden.hidden = true;
    let clients = vec![
        client(&f, "a1", 1, 10.0, 20.0, 0),
        client(&f, "b2", 2, 30.0, 40.0, 1),
        client(&f, "c3", 4, 0.0, 0.0, 2),
        hidden,
    ];
    hyprland.clients.set(clients.clone());
    let entries = f.overview.window_list.get();
    assert_eq!(entries.len(), 4);
    // at - monitor origin - area origin.
    assert_eq!((entries[0].x, entries[0].y), (10.0, 20.0));
    assert_eq!((entries[1].x, entries[1].y), (30.0, 40.0));
    assert_eq!(entries[0].width, f.area.width / 2.0);
    assert_eq!(entries[0].app_id, "org.example.App");
    assert_eq!(entries[0].window.focus_history_id, Some(0));
    let workspaces = f.recents.workspace_list.get();
    assert_eq!(
        workspaces[3],
        Workspace {
            id: 4,
            name: Some("4".into()),
            monitor: Some("OTHER-1".into())
        }
    );
    let windows: Vec<Window> = entries.iter().map(|e| e.window.clone()).collect();
    let expected = recents_layout::desks(&workspaces, &windows, SCREEN, 1, &[], &[]);
    let desks = f.overview.desks.get();
    assert_eq!(
        desks.iter().map(|d| d.desk.clone()).collect::<Vec<_>>(),
        expected
    );
    // Joined with the entries by address.
    for desk in &desks {
        let addresses: Vec<&str> = desk
            .windows
            .iter()
            .map(|w| w.window.address.as_str())
            .collect();
        let wanted: Vec<&str> = desk
            .desk
            .windows
            .iter()
            .map(|w| w.address.as_str())
            .collect();
        assert_eq!(addresses, wanted);
    }
    assert_eq!(
        f.overview.current_index.get(),
        desks.iter().position(|d| d.desk.current).unwrap()
    );
    assert_eq!(f.overview.active_workspace_id.get(), 1);
    // The tiles follow the desks, by key.
    assert_eq!(f.overview.tiles.borrow().len(), desks.len());
    let first = f.overview.tile(0).unwrap();
    assert_eq!(first.desk.get(), desks[0]);
    // Without the monitor's place there are no windows (monitorIpc is null).
    hyprland.monitor_places.set(Vec::new());
    assert!(f.overview.window_list.get().is_empty());
    assert_eq!(f.overview.active_workspace_id.get(), -1);
}

#[test]
fn the_result_is_the_logic_s_layout_and_the_side_desks() {
    let f = fixture();
    populate(&f, 3, 2);
    let o = &f.overview;
    let desks = o.desks.get();
    let ids: Vec<i64> = desks.iter().map(|d| d.desk.id).collect();
    let workspaces = f.recents.workspace_list.get();
    // HyperDE's ten for this monitor (no rule: 1..=10).
    let right = recents_layout::side_desk_id(&ids, &workspaces, &[], Side::Right, None);
    let left = recents_layout::side_desk_id(&ids, &workspaces, &[], Side::Left, None);
    assert_eq!((o.right_desk_id.get(), o.left_desk_id.get()), (right, left));
    assert_eq!(right, 4);
    let clear_all = o.clear_all_size.get();
    assert_eq!(
        clear_all.width,
        f64::from(o.clear_all_label.implicit_width.get()) + 48.0
    );
    assert_eq!(clear_all.height, 40.0, "a pointer screen: 40 dp");
    let expected = recents_layout::layout(
        true,
        &Size::new(f.area.width, f.area.height),
        &Size::new(f.area.width, f.area.height),
        3,
        1.0,
        o.profile.metrics.get().smallest_dp,
        Some(&Buttons { clear_all }),
        Some(&Sides {
            left: left > 0,
            right: right > 0,
        }),
    );
    assert!(o.profile.large_screen.get());
    assert_eq!(o.result.get(), expected);
    // The tiles' layout rects are the result's.
    for (index, tile) in o.tiles.borrow().iter().enumerate() {
        assert_eq!(tile.layout_rect.get(), expected.tiles[index]);
    }
    // A workspace rule gives the monitor its range.
    f.recents.workspace_rules.ranges.set(
        hyper_shell_logic::core::workspace_rules::ranges(
            r#"[{"workspaceString": "1", "monitor": "HEADLESS-1"}, {"workspaceString": "3", "monitor": "HEADLESS-1"}]"#,
        ),
    );
    assert_eq!(o.desk_range.get(), Some(Range { first: 1, last: 3 }));
    assert_eq!(o.right_desk_id.get(), 0, "no free number above 3 in 1..=3");
}

#[test]
fn opening_atomically_settles_with_the_emphasized_curve_then_the_chrome_fades_in() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.shell.shell_state.toggle_recents(SCREEN);
    assert!(o.open.get());
    assert_eq!(o.phase.get(), RecentsPhase::Opening);
    assert!(o.is_shown());
    assert_eq!((o.attach.get(), o.progress.get()), (1.0, 0.0));
    assert!(o.follow_current.get());
    assert_eq!(o.anchor_index.get(), o.current_index.get());
    assert_eq!(o.focus_index.get(), o.current_index.get() as i64);
    assert_eq!(o.keyboard.get(), KeyboardInteractivity::Exclusive);
    let timing = transition::settle(
        Target::Recents,
        0.0,
        0.0,
        o.drag_length.get(),
        true,
        true,
        Some(1.0),
    );
    assert_eq!(timing.duration, transition::ATOMIC_DURATION);
    assert_eq!(timing.easing, SettleEasing::Emphasized);
    // The first frame starts it; half-way it is at the emphasized curve's value.
    f.frame_after(16);
    assert_eq!(o.progress.get(), 0.0);
    f.frame_after(250);
    assert!(
        (o.progress.get() - emphasized(0.5)).abs() < 1e-6,
        "{}",
        o.progress.get()
    );
    assert_eq!(o.phase.get(), RecentsPhase::Opening);
    f.frame_after(250);
    assert_eq!(o.progress.get(), 1.0);
    assert_eq!(o.phase.get(), RecentsPhase::Open);
    assert!(!o.follow_current.get());
    // Chrome fades in linearly over 150 ms.
    assert_eq!(o.chrome.get(), 0.0);
    f.frame_after(16);
    f.frame_after(75);
    assert!((o.chrome.get() - 0.5).abs() < 1e-6);
    f.frame_after(75);
    assert_eq!(o.chrome.get(), 1.0);
}

#[test]
fn settle_curves_are_the_qml_easing_table() {
    let emphasized = curve_interpolator(Curve::Emphasized);
    assert_eq!(emphasized.interpolate(0.0), 0.0);
    assert!((emphasized.interpolate(1.0) - 1.0).abs() < 1e-6);
    let half = |curve: Curve| curve_interpolator(curve).interpolate(0.5);
    assert_eq!(
        half(Curve::AccelerateDecelerate),
        Easing::InOutSine.value(0.5)
    );
    assert_eq!(
        half(Curve::Overshoot),
        Easing::OutBack { overshoot: 1.2 }.value(0.5)
    );
    assert_eq!(half(Curve::Launch), Easing::OutCubic.value(0.5));
    assert_eq!(half(Curve::Decelerate), Easing::OutQuad.value(0.5));
    assert_eq!(Curve::from(SettleEasing::Overshoot), Curve::Overshoot);
    assert_eq!(Curve::from(SettleEasing::Decelerate), Curve::Decelerate);
}

#[test]
fn a_swipe_drives_the_overview_attaches_and_settles_into_it() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    let gesture = f.shell.overview_gesture.clone();
    gesture.begin(SCREEN);
    assert_eq!(o.phase.get(), RecentsPhase::Gesture);
    assert_eq!((o.attach.get(), o.progress.get()), (0.0, 0.0));
    // While the swipe drives it, OverviewGesture.length is the drag length.
    let length = o.drag_length.get();
    assert_eq!(gesture.length.get(), length);
    let max = o.max_shift.get();
    assert_eq!(max, transition::max_shift(720.0, length));
    gesture.update(12.0, length * 0.4, false, true);
    let swiped = transition::swipe_shift(length * 0.4, length, max);
    assert_eq!(o.progress.get(), swiped.min(1.0));
    assert_eq!(o.resist.get(), transition::resist_fraction(swiped, max));
    assert_eq!(o.shift.get(), 12.0);
    // Past the overview: resistance.
    gesture.update(0.0, length * 1.5, false, true);
    let swiped = transition::swipe_shift(length * 1.5, length, max);
    assert_eq!(o.progress.get(), 1.0);
    assert_eq!(o.resist.get(), transition::resist_fraction(swiped, max));
    // Along the edge (follows false): nothing follows.
    gesture.update(30.0, length * 0.4, false, false);
    assert_eq!(
        (o.progress.get(), o.shift.get(), o.resist.get()),
        (0.0, 0.0, 0.0)
    );
    // A pause attaches the other tiles over 300 ms, InOutSine.
    gesture.update(0.0, length * 0.5, true, true);
    f.frame_after(16);
    assert_eq!(o.attach.get(), 0.0);
    f.frame_after(150);
    assert!((o.attach.get() - f64::from(Easing::InOutSine.value(0.5))).abs() < 1e-6);
    f.frame_after(150);
    assert_eq!(o.attach.get(), 1.0);
    // Released for recents: settles with transition.settle's timing, then opens through ShellState.
    let progress = o.progress.get();
    let timing = transition::settle(
        Target::Recents,
        progress,
        0.2,
        length,
        true,
        false,
        Some(1.0),
    );
    gesture.release(Outcome::Recents, 0.2);
    assert_eq!(o.phase.get(), RecentsPhase::Settling);
    assert_eq!(
        gesture.length.get(),
        0.0,
        "the Binding gives back the value it replaced"
    );
    assert!(!o.open.get());
    f.advance(timing.duration as u64 + 50);
    assert_eq!(o.progress.get(), 1.0);
    assert_eq!(o.phase.get(), RecentsPhase::Open);
    assert!(o.open.get(), "settled into the overview, it opens");
}

#[test]
fn a_swipe_released_for_nothing_near_the_bottom_closes_at_once() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    let gesture = f.shell.overview_gesture.clone();
    gesture.begin(SCREEN);
    gesture.update(0.0, 0.0, false, true);
    gesture.release(Outcome::None, 0.0);
    assert_eq!(o.phase.get(), RecentsPhase::Closed);
    assert_eq!(o.progress.get(), 0.0);
    assert!(!o.is_shown());
    // Another screen's swipe is not this overview's.
    gesture.begin("OTHER-1");
    assert_eq!(o.phase.get(), RecentsPhase::Closed);
    gesture.release(Outcome::Recents, 1.0);
    assert_eq!(o.phase.get(), RecentsPhase::Closed);
    // Locked: no gesture.
    f.shell.shell_state.locked.set(true);
    gesture.begin(SCREEN);
    assert_eq!(o.phase.get(), RecentsPhase::Closed);
}

#[test]
fn a_swipe_home_goes_home_shrinks_and_fades_out_after_300_ms() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    let gesture = f.shell.overview_gesture.clone();
    gesture.begin(SCREEN);
    let length = o.drag_length.get();
    gesture.update(0.0, length * 1.2, true, true);
    let resist = o.resist.get();
    assert!(resist > 0.0);
    gesture.release(Outcome::Home, 3.0);
    assert_eq!(o.phase.get(), RecentsPhase::Homing);
    assert!(f.shell.shell_state.is_home(SCREEN));
    assert_eq!(o.chrome.get(), 0.0);
    // The resistance runs to 1 in 200 ms, OutCubic, from where it was.
    f.frame_after(16);
    assert_eq!(o.resist.get(), resist);
    f.frame_after(100);
    let expected = resist + (1.0 - resist) * f64::from(Easing::OutCubic.value(0.5));
    assert!((o.resist.get() - expected).abs() < 1e-6);
    // raise::DURATION_MS (300 ms: the shell's own way in) after going home the overview fades out (real time from
    // here).
    let started = Instant::now();
    assert!(f.run_until(|| o.phase.get() == RecentsPhase::Closing));
    assert!(started.elapsed() >= ms(290), "{:?}", started.elapsed());
    assert!(f.run_until(|| o.phase.get() == RecentsPhase::Closed));
    assert_eq!(o.content_opacity.get(), 1.0, "finishHide restores it");
}

#[test]
fn launching_a_desk_dispatches_its_workspace_and_focuses_a_window_120_ms_after() {
    let f = fixture();
    populate(&f, 3, 1);
    let o = &f.overview;
    f.open();
    let desks = o.desks.get();
    let index = desks.iter().position(|d| d.desk.id == 2).unwrap() as i64;
    let placed = o.tile(index).unwrap().placed.get();
    o.launch(index, "");
    assert_eq!(o.phase.get(), RecentsPhase::Launching);
    assert_eq!(o.frozen_anchor.get(), Some(placed));
    assert_eq!(o.anchor_id.get(), 2);
    assert!(o.hand_back_on_demand.get(), "another desk: on demand");
    assert_eq!(o.keyboard.get(), KeyboardInteractivity::OnDemand);
    assert!(!o.open.get(), "ShellState.closeAll()");
    assert!(f.dispatched().contains(&focus_workspace_dispatch(2)));
    // The other tiles fade with the progress.
    let other = o.tile(index + 1).unwrap();
    f.frame_after(16);
    f.frame_after(100);
    assert!((other.fade.get() - o.progress.get()).abs() < 1e-9);
    assert!(other.fade.get() < 1.0);
    assert_eq!(
        o.tile(index).unwrap().fade.get(),
        1.0,
        "the anchor does not fade"
    );
    let expected = 1.0 - f64::from(Easing::OutCubic.value(100.0 / 336.0));
    assert!((o.progress.get() - expected).abs() < 1e-6);
    // Over LAUNCH_DURATION it is gone; 120 ms later the window last focused there is focused.
    f.advance(300);
    assert_eq!(o.phase.get(), RecentsPhase::Closed);
    let started = Instant::now();
    let focus = focus_window_dispatch("a2");
    assert!(f.run_until(|| f.dispatched().contains(&focus)));
    assert!(started.elapsed() >= ms(110), "{:?}", started.elapsed());
    assert_eq!(o.recent_window_on(2), "a2");
    assert_eq!(o.recent_window_on(9), "");
}

#[test]
fn launching_a_made_desk_opens_its_workspace_on_this_screen() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    let key = f.recents.add_desk(SCREEN, 3);
    let index = o
        .desks
        .get()
        .iter()
        .position(|d| d.desk.key == key)
        .unwrap() as i64;
    assert!(o.desks.get()[index as usize].desk.pending);
    o.launch(index, "");
    let dispatched = f.dispatched();
    assert!(
        dispatched.contains(&focus_monitor_dispatch(SCREEN)),
        "{dispatched:?}"
    );
    assert!(dispatched.contains(&focus_workspace_dispatch(3)));
    assert_eq!(o.launch_workspace.get(), 3);
    assert_eq!(o.launch_pending.get().map(|p| p.key), Some(key.clone()));
    f.advance(400);
    assert_eq!(o.phase.get(), RecentsPhase::Closed);
    assert!(
        f.recents
            .pending_desks
            .get()
            .get(SCREEN)
            .is_none_or(Vec::is_empty),
        "finishHide removes it"
    );
}

#[test]
fn a_tap_launches_the_desk_under_it_and_beside_the_tiles_returns_to_the_desk() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    let index = o.desks.get().iter().position(|d| d.desk.id == 2).unwrap() as i64;
    let (x, y) = f.tile_centre(index);
    assert_eq!(o.tile_at(x, y), index);
    o.pointer_press(x, y, 0.0, false);
    assert_eq!(o.pointer.pressed.get(), index);
    o.pointer_release(x, y, 50.0);
    assert_eq!(o.phase.get(), RecentsPhase::Launching);
    assert_eq!(o.anchor_id.get(), 2);
    // Beside the tiles: back to the running desk (its tile in view: it grows back).
    let g = fixture();
    populate(&g, 2, 1);
    g.open();
    let o = &g.overview;
    o.pointer_press(2.0, 2.0, 0.0, false);
    assert_eq!(o.pointer.pressed.get(), -1);
    o.pointer_release(2.0, 2.0, 30.0);
    assert_eq!(o.phase.get(), RecentsPhase::Launching);
    assert_eq!(o.anchor_id.get(), 1);
    assert!(
        !o.hand_back_on_demand.get(),
        "the running desk: the keyboard goes back as it was"
    );
}

#[test]
fn a_finger_s_drag_past_8_dp_scrolls_with_a_quarter_beyond_the_ends_and_snaps() {
    let f = fixture();
    populate(&f, 4, 1);
    let o = &f.overview;
    f.open();
    let result = o.result.get();
    assert!(result.max_scroll > 0.0, "{result:?}");
    let start = o.scroller.value.get();
    let (x, y) = (f.area.width / 2.0, 4.0);
    o.pointer_press(x, y, 0.0, true);
    o.pointer_move(x + 7.0, y, 10.0);
    assert_eq!(
        o.pointer.mode.get(),
        PointerMode::Undecided,
        "within 8 × max(1, dp)"
    );
    o.pointer_move(x + 40.0, y, 20.0);
    assert_eq!(o.pointer.mode.get(), PointerMode::Scroll);
    let raw = start + 40.0;
    let over = if raw < 0.0 {
        raw
    } else if raw > result.max_scroll {
        raw - result.max_scroll
    } else {
        0.0
    };
    assert_eq!(o.scroller.value.get(), raw - over + over * 0.25);
    // Released: snap_target with the release velocity (the last samples over 80 ms).
    let samples = [
        Sample { t: 0.0, x, y },
        Sample {
            t: 10.0,
            x: x + 7.0,
            y,
        },
        Sample {
            t: 20.0,
            x: x + 40.0,
            y,
        },
        Sample {
            t: 30.0,
            x: x + 40.0,
            y,
        },
    ];
    let v = motion::velocity(&samples, 80.0);
    let current = o.scroller.value.get();
    let target =
        recents_layout::snap_target(&result.snaps, start, current, v.x, result.page_size, 1.0);
    o.pointer_release(x + 40.0, y, 30.0);
    assert_eq!(
        o.scroller.target.get(),
        target.min(result.max_scroll).max(0.0)
    );
    assert_eq!(o.scroller.velocity.get(), v.x * 1000.0);
    // Beyond the start: a quarter.
    o.scroller.jump(Some(0.0));
    o.pointer_press(x, y, 100.0, true);
    o.pointer_move(x - 100.0, y, 110.0);
    assert_eq!(o.scroller.value.get(), -100.0 * 0.25);
    o.pointer_cancel();
    assert_eq!(o.pointer.mode.get(), PointerMode::Undecided);
}

#[test]
fn a_mouse_never_scrolls_and_picks_a_window_up_at_once() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    // Empty space: none.
    o.pointer_press(4.0, 4.0, 0.0, false);
    o.pointer_move(60.0, 4.0, 10.0);
    assert_eq!(o.pointer.mode.get(), PointerMode::None);
    let scroll = o.scroller.value.get();
    o.pointer_move(120.0, 4.0, 20.0);
    assert_eq!(o.scroller.value.get(), scroll);
    o.pointer_release(120.0, 4.0, 30.0);
    assert_eq!(
        o.phase.get(),
        RecentsPhase::Open,
        "a mouse's drag that was no window's does nothing"
    );
    // On a window: picked up past the slop, under the pointer at its grip.
    let index = o.current_index.get() as i64;
    let tile = o.tile(index).unwrap();
    let placed = tile.placed.get();
    let (x, y) = (placed.x + 20.0, placed.y + 20.0);
    o.pointer_press(x, y, 100.0, false);
    assert_eq!(o.pointer.pressed_window.get(), "a1");
    assert!(
        !f.dispatched()
            .contains(&CANCEL_LONG_PRESS_DISPATCH.to_owned()),
        "only for a finger"
    );
    o.pointer_move(x + 10.0, y, 110.0);
    assert_eq!(o.pointer.mode.get(), PointerMode::Carry);
    assert_eq!(o.pointer.carried.get(), "a1");
    assert_eq!(o.pointer.carried_from.get(), index);
    let picture = tile.window_item("a1").unwrap();
    let corner = picture.map_to_item(tk(0.0, 0.0), Some(&o.touch));
    assert_eq!(
        o.pointer.grip.get(),
        Point::new(x - f64::from(corner.x), y - f64::from(corner.y))
    );
    assert_eq!(o.pointer.position.get(), Point::new(x + 10.0, y));
    assert!(o.carried_copy.visible.get());
    assert_eq!(tile.carried_window.get(), "a1");
    // Let go off the desks: back (a mouse never throws or closes).
    o.pointer_release(x + 10.0, y, 120.0);
    assert_eq!(o.pointer.carried.get(), "");
    assert!(!o.carried_copy.visible.get());
}

#[test]
fn a_finger_s_vertical_drag_dismisses_a_tile_and_closes_its_windows() {
    let f = fixture();
    populate(&f, 3, 1);
    let o = &f.overview;
    f.open();
    let index = o.desks.get().iter().position(|d| d.desk.id == 2).unwrap() as i64;
    let tile = o.tile(index).unwrap();
    let (x, y) = f.tile_centre(index);
    o.pointer_press(x, y, 0.0, true);
    assert!(
        f.dispatched()
            .contains(&CANCEL_LONG_PRESS_DISPATCH.to_owned())
    );
    o.pointer_move(x + 2.0, y - 30.0, 10.0);
    assert_eq!(o.pointer.mode.get(), PointerMode::Dismiss);
    assert_eq!(tile.dismiss_spring.value.get(), -30.0);
    o.pointer_move(x + 2.0, y - 300.0, 20.0);
    o.pointer_release(x + 2.0, y - 320.0, 30.0);
    assert!(tile.committed.get(), "flung up past 1 dp/ms");
    f.advance(1500);
    assert!(f.dispatched().contains(&close_window_dispatch("a2")));
    assert_eq!(o.dismissed_desks.get(), ["workspace:2"]);
    assert!(!o.desks.get().iter().any(|d| d.desk.key == "workspace:2"));
    // Its window refused to close: the tile comes back after 2.5 s.
    let started = Instant::now();
    assert!(f.run_until(|| o.dismissed_desks.get().is_empty()));
    assert!(started.elapsed() >= ms(2400), "{:?}", started.elapsed());
    assert!(o.desks.get().iter().any(|d| d.desk.key == "workspace:2"));
}

#[test]
fn a_held_finger_picks_a_window_up_and_carries_it_to_another_desk() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    let from = o.current_index.get() as i64;
    let placed = o.tile(from).unwrap().placed.get();
    let (x, y) = (placed.x + 20.0, placed.y + 20.0);
    o.pointer_press(x, y, now_ms(), true);
    let started = Instant::now();
    assert!(f.run_until(|| o.pointer.mode.get() == PointerMode::Carry));
    assert!(
        started.elapsed() >= ms(390),
        "the long press: {:?}",
        started.elapsed()
    );
    assert_eq!(o.pointer.carried.get(), "a1");
    // Over the other desk: it lights up.
    let to = if from == 0 { 1 } else { 0 };
    let (tx, ty) = f.tile_centre(to);
    o.pointer_move(tx, ty, now_ms());
    assert_eq!(o.pointer.drop_index.get(), to);
    assert!(o.tile(to).unwrap().drop_target.get());
    assert_eq!(o.tile(to).unwrap().item.z.get(), 6.0);
    o.pointer_release(tx, ty, now_ms());
    // Moved without following, hidden from the desk it left for a second.
    let dispatched = f.dispatched();
    assert!(
        dispatched.contains(&move_window_dispatch(
            o.desks.get()[to as usize].desk.id,
            "a1"
        )),
        "{dispatched:?}"
    );
    assert!(o.moved_windows.get());
    let hidden = o.hidden_windows.get();
    assert_eq!(hidden["a1"].key, o.desks.get()[from as usize].desk.key);
    // Pruned once its time is up.
    assert!(f.run_until(|| o.hidden_windows.get().is_empty()));
}

#[test]
fn a_carried_window_raised_half_way_out_flies_off_and_is_closed() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    let from = o.current_index.get() as i64;
    let placed = o.tile(from).unwrap().placed.get();
    let (x, y) = (placed.x + 20.0, placed.y + 30.0);
    o.pointer_press(x, y, now_ms(), true);
    assert!(f.run_until(|| o.pointer.mode.get() == PointerMode::Carry));
    let length = o.pointer.pick_top.get() + o.pointer.carried_size.get().height;
    // Raised past half of the way out: closeProgress 1, the outline in the error colour.
    let rise = length * 0.6;
    o.pointer_move(x, y - rise, now_ms());
    assert_eq!(
        o.pointer.close_progress.get(),
        motion::carry_close_progress(rise, length)
    );
    assert_eq!(
        o.carried_picture.border_color.get(),
        f.shell.theme.error.get()
    );
    let outcome = motion::carry_outcome(None, &Point::new(0.0, 0.0), rise, length, 1.0, 8.0, false);
    assert_eq!(outcome, CarryOutcome::Close);
    std::thread::sleep(ms(100));
    o.pointer_release(x, y - rise, now_ms());
    assert!(o.pointer.flying.get());
    assert_eq!(o.pointer.close_progress.get(), 1.0, "flightClose in flight");
    // After the 250 ms flight: Hyprland's close request, the window hidden everywhere.
    assert!(f.run_until(|| f.dispatched().contains(&close_window_dispatch("a1"))));
    assert_eq!(o.hidden_windows.get()["a1"].key, "*");
    assert!(!o.pointer.flying.get());
    assert_eq!(o.pointer.carried.get(), "");
}

/// The tiles' centres along the row in the overview's coordinates (`letGo`'s `centres`: each tile's top centre mapped
/// to `touch`).
fn row_centres(o: &RecentsOverview) -> Vec<f64> {
    (0..o.desks.get().len() as i64)
        .map(|index| {
            let tile = o.tile(index).expect("a tile");
            let width = tile.item.width.get();
            f64::from(
                tile.item
                    .map_to_item(tk(f64::from(width) / 2.0, 0.0), Some(&o.touch))
                    .x,
            )
        })
        .collect()
}

/// A finger held on window `a<id>` of the current desk until it is picked up; the press point.
fn pick_up_by_finger(f: &Fixture) -> (f64, f64) {
    let o = &f.overview;
    let from = o.current_index.get() as i64;
    let placed = o.tile(from).unwrap().placed.get();
    let (x, y) = (placed.x + 20.0, placed.y + 20.0);
    o.pointer_press(x, y, now_ms(), true);
    assert!(f.run_until(|| o.pointer.mode.get() == PointerMode::Carry));
    (x, y)
}

#[test]
fn a_carried_window_thrown_sideways_flies_to_the_next_desk_that_way_and_lights_it() {
    let f = fixture();
    populate(&f, 3, 2);
    let o = &f.overview;
    f.open();
    let from = o.current_index.get() as i64;
    let (_, y) = pick_up_by_finger(&f);
    let address = o.pointer.carried.get();
    assert!(!address.is_empty());
    // Thrown the way there is a desk, still over its own desk (no drop target): past its centre that way.
    let centres = row_centres(o);
    let own = centres[from as usize];
    let direction =
        if recents_layout::nearest_toward(&centres, own, 1.0, Some(from as usize)).is_some() {
            1.0
        } else {
            -1.0
        };
    let release_x = own + 30.0 * direction;
    let toward = recents_layout::nearest_toward(&centres, release_x, direction, Some(from as usize))
        .expect("a desk that way") as i64;
    // 60 px in 4 ms along the row: 15 px/ms, past 1 dp/ms and more sideways than up or down.
    let t0 = now_ms();
    o.pointer_move(own - 30.0 * direction, y, t0);
    o.pointer_move(own, y, t0 + 2.0);
    assert_eq!(o.pointer.drop_index.get(), -1, "over its own desk");
    assert_eq!(
        motion::carry_outcome(
            None,
            &Point::new(15.0 * direction, 0.0),
            0.0,
            o.pointer.pick_top.get() + o.pointer.carried_size.get().height,
            o.dp_now(),
            o.slop(),
            true,
        ),
        CarryOutcome::Throw
    );
    // Where it lands: the target tile's centre once scrolled to its snap, less half the window, plus the grip.
    let target_tile = o.tile(toward).unwrap();
    let (w, h) = (target_tile.item.width.get(), target_tile.item.height.get());
    let centre = target_tile
        .item
        .map_to_item(tk(f64::from(w) / 2.0, f64::from(h) / 2.0), Some(&o.touch));
    let scroll = o.scroller.value.get();
    let snap = o.result.get().snaps[toward as usize];
    let (size, grip) = (o.pointer.carried_size.get(), o.pointer.grip.get());
    let landing = Point::new(
        f64::from(centre.x) + snap - scroll - size.width / 2.0 + grip.x,
        f64::from(centre.y) - size.height / 2.0 + grip.y,
    );
    let start = o.pointer.position.get();
    o.pointer_release(release_x, y, t0 + 4.0);
    // The desk it goes to lights up; the window flies (250 ms OutCubic), never closing.
    assert_eq!(o.pointer.drop_index.get(), toward);
    assert!(o.tile(toward).unwrap().drop_target.get());
    assert!(o.pointer.flying.get());
    assert_eq!(o.pointer.close_progress.get(), 0.0, "flightClose 0");
    assert_eq!(o.flight_to.get(), landing);
    let max = o.result.get().max_scroll;
    assert_eq!(
        o.scroller.target.get(),
        snap.min(max).max(0.0),
        "scrolled to the desk's snap"
    );
    // From where it was last carried (a release does not carry it on; the animation starts at the position).
    let from_point = o.flight_from.get();
    assert_eq!(from_point, start);
    assert_eq!(start, Point::new(own, y));
    f.frame_after(16);
    f.frame_after(125);
    let eased = f64::from(Easing::OutCubic.value(0.5));
    let position = o.pointer.position.get();
    let expected = Point::new(
        from_point.x + (landing.x - from_point.x) * eased,
        from_point.y + (landing.y - from_point.y) * eased,
    );
    assert!(
        (position.x - expected.x).abs() < 1e-3 && (position.y - expected.y).abs() < 1e-3,
        "half-way along OutCubic: {position:?}, expected {expected:?}"
    );
    assert!(
        f.dispatched().iter().all(|d| !d.contains(&address)),
        "nothing before it lands"
    );
    f.frame_after(125);
    f.frame_after(16);
    // Landed: moved without following to that desk, hidden from the desk it left for a second.
    let desks = o.desks.get();
    let dispatched = f.dispatched();
    assert!(
        dispatched.contains(&move_window_dispatch(
            desks[toward as usize].desk.id,
            &address
        )),
        "{dispatched:?}"
    );
    assert!(!dispatched.contains(&close_window_dispatch(&address)));
    assert_eq!(
        o.hidden_windows.get()[&address].key,
        desks[from as usize].desk.key
    );
    assert!(!o.pointer.flying.get());
    assert_eq!(o.pointer.carried.get(), "");
    assert_eq!(o.pointer.drop_index.get(), -1);
}

#[test]
fn a_carried_window_let_go_near_its_desk_goes_back() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    let before = f.dispatched().len();
    let from = o.current_index.get() as i64;
    let back = |what: &str| {
        assert_eq!(o.pointer.carried.get(), "", "{what}: let go");
        assert_eq!(o.pointer.carried_from.get(), -1, "{what}");
        assert_eq!(o.pointer.drop_index.get(), -1, "{what}");
        assert!(!o.pointer.flying.get(), "{what}: no flight");
        assert!(!o.carried_copy.visible.get(), "{what}");
        assert!(o.hidden_windows.get().is_empty(), "{what}: hidden nowhere");
        let since: Vec<String> = f.dispatched().split_off(before);
        assert!(
            since.iter().all(|d| d == CANCEL_LONG_PRESS_DISPATCH),
            "{what}: neither moved nor closed: {since:?}"
        );
    };
    // A finger let go still over its own desk, neither thrown nor raised.
    let (x, y) = pick_up_by_finger(&f);
    let address = o.pointer.carried.get();
    assert!(!address.is_empty());
    o.pointer_move(x + 4.0, y, now_ms());
    assert_eq!(o.pointer.drop_index.get(), -1);
    o.pointer_release(x + 4.0, y, now_ms());
    back("a finger at rest");
    // A finger throwing it fast the way there is no desk: nothing to throw it onto.
    let centres = row_centres(o);
    let own = centres[from as usize];
    let direction =
        if recents_layout::nearest_toward(&centres, own, 1.0, Some(from as usize)).is_none() {
            1.0
        } else {
            -1.0
        };
    let (_, y) = pick_up_by_finger(&f);
    let t0 = now_ms();
    o.pointer_move(own - 30.0 * direction, y, t0);
    o.pointer_move(own, y, t0 + 2.0);
    let release_x = own + 30.0 * direction;
    assert_eq!(
        recents_layout::nearest_toward(&centres, release_x, direction, Some(from as usize)),
        None
    );
    o.pointer_release(release_x, y, t0 + 4.0);
    back("a finger throwing it the way there is no desk");
    // A mouse let go over no desk, however fast (a mouse never throws or closes).
    let placed = o.tile(from).unwrap().placed.get();
    let (x, y) = (placed.x + 20.0, placed.y + 20.0);
    let t0 = now_ms();
    o.pointer_press(x, y, t0, false);
    o.pointer_move(x + 10.0, y, t0 + 1.0);
    assert_eq!(o.pointer.carried.get(), address);
    let outside = [
        (
            placed.x + placed.width / 2.0,
            placed.y + placed.height + 8.0,
        ),
        (placed.x + placed.width / 2.0, placed.y - 8.0),
        (4.0, 4.0),
    ]
    .into_iter()
    .find(|&(px, py)| py >= 0.0 && py < f.area.height && o.tile_at(px, py) == -1)
    .expect("a point over no desk");
    o.pointer_move(outside.0, outside.1, t0 + 2.0);
    assert_eq!(o.pointer.drop_index.get(), -1);
    o.pointer_release(outside.0, outside.1, t0 + 3.0);
    back("a mouse over no desk");
}

#[test]
fn a_carried_window_near_an_end_of_the_row_scrolls_it() {
    let f = fixture();
    populate(&f, 4, 1);
    let o = &f.overview;
    f.open();
    let from = o.current_index.get() as i64;
    let placed = o.tile(from).unwrap().placed.get();
    let (x, y) = (placed.x + 20.0, placed.y + 20.0);
    o.pointer_press(x, y, now_ms(), false);
    o.pointer_move(x + 10.0, y, now_ms());
    assert_eq!(o.pointer.mode.get(), PointerMode::Carry);
    o.scroller.jump(Some(0.0));
    // Near the left edge (dp(72)): 1, with its depth.
    o.pointer_move(18.0, y, now_ms());
    assert_eq!(o.pointer.edge_direction.get(), 1);
    assert_eq!(o.pointer.edge_depth.get(), 1.0 - 18.0 / 72.0);
    assert!(o.edge_scroll.running.get());
    assert!(f.run_until(|| o.scroller.value.get() > 0.0));
    let value = o.scroller.value.get();
    let step = 14.0 * (1.0 - 18.0 / 72.0_f64).max(0.2);
    assert!(
        ((value / step) - (value / step).round()).abs() < 1e-6,
        "steps of dp(14) × depth: {value}"
    );
    // In the middle: none.
    o.pointer_move(f.area.width / 2.0, y, now_ms());
    assert_eq!(o.pointer.edge_direction.get(), 0);
    assert!(!o.edge_scroll.running.get());
    o.pointer_cancel();
}

#[test]
fn the_wheel_switches_desks_by_notches_with_a_150_ms_guard() {
    let f = fixture();
    populate(&f, 3, 1);
    let o = &f.overview;
    f.open();
    // Desks by id descending: [3, 2, 1]; the running one (1) is the last.
    assert_eq!(o.current_index.get(), 2);
    // Up: lower numbers, higher indices: none past the end.
    o.wheel_by(120.0);
    assert_eq!(o.wheel_desk_id.get(), 0);
    // Down a notch in two halves: desk 2.
    o.wheel_by(-60.0);
    assert_eq!(o.wheel_remainder.get(), -60.0);
    o.wheel_by(-60.0);
    assert_eq!(o.wheel_desk_id.get(), 2);
    assert!(o.switched_desks.get());
    assert_eq!(o.focus_index.get(), 1);
    assert!(f.dispatched().contains(&focus_workspace_dispatch(2)));
    assert_eq!(o.scroller.target.get(), o.result.get().snaps[1]);
    // Within 150 ms nothing.
    o.wheel_by(-120.0);
    assert_eq!(o.wheel_desk_id.get(), 2);
    assert_eq!(o.wheel_remainder.get(), 0.0);
    std::thread::sleep(ms(10));
    assert!(f.run_until(|| !o.wheel_guard.running.get()));
    o.wheel_by(-120.0);
    assert_eq!(
        o.wheel_desk_id.get(),
        3,
        "on from the desk the wheel went to"
    );
    // Qt's angleDelta of a wheel and of a touchpad.
    let mut event = WheelEvent {
        pixel_delta: TkPoint::new(0.0, 0.0),
        angle_delta: (0, -120),
        device: DeviceClass::Mouse,
        inverted: false,
        stop: false,
        position: TkPoint::new(0.0, 0.0),
        modifiers: Default::default(),
    };
    assert_eq!(qt_angle_delta(&event), (0.0, -120.0));
    event.angle_delta = (120, 0);
    assert_eq!(
        qt_angle_delta(&event),
        (-120.0, 0.0),
        "Qt: positive to the left"
    );
    event.angle_delta = (0, 0);
    event.pixel_delta = TkPoint::new(0.0, 5.0);
    event.device = DeviceClass::TouchPad;
    assert_eq!(qt_angle_delta(&event), (0.0, 60.0));
    event.inverted = true;
    assert_eq!(qt_angle_delta(&event), (0.0, -60.0));
}

#[test]
fn keys_move_the_focus_open_desks_and_dismiss() {
    let f = fixture();
    populate(&f, 3, 2);
    let o = &f.overview;
    f.open();
    assert!(!o.press_key(Keysym::UP));
    let shown = Shown {
        left: o.left_desk_id.get() > 0,
        right: o.right_desk_id.get() > 0,
    };
    let start = o.focus_index.get();
    assert!(o.press_key(Keysym::LEFT));
    assert!(o.keyboard_used.get());
    let left = recents_layout::neighbour(start, Key::Left, 3, Some(&shown));
    assert_eq!(o.focus_index.get(), left);
    assert!(o.press_key(Keysym::TAB));
    assert_eq!(
        o.focus_index.get(),
        recents_layout::neighbour(left, Key::Next, 3, Some(&shown))
    );
    assert!(o.press_key(Keysym::ISO_LEFT_TAB));
    assert_eq!(o.focus_index.get(), left);
    assert!(o.press_key(Keysym::RIGHT));
    assert_eq!(
        o.focus_index.get(),
        recents_layout::neighbour(left, Key::Right, 3, Some(&shown))
    );
    // The focused tile shows its border.
    o.focus_index.set(0);
    assert!(o.tile(0).unwrap().keyboard_focused.get());
    // Delete dismisses the focused tile.
    assert!(o.press_key(Keysym::DELETE));
    assert!(o.tile(0).unwrap().committed.get());
    // Enter on Clear all, on the add-desk button, on a tile.
    let count = o.desks.get().len() as i64;
    o.focus_index.set(-1);
    assert!(o.press_key(Keysym::RETURN));
    assert!(o.add_fade.running().get(), "the right add-desk button");
    o.add_fade.stop();
    o.focus_index.set(1);
    assert!(o.press_key(Keysym::KP_ENTER));
    assert_eq!(o.phase.get(), RecentsPhase::Launching);
    assert!(count > 0);
    // Closed, only Escape counts as taken.
    let g = fixture();
    assert!(g.overview.press_key(Keysym::ESCAPE));
    assert!(!g.overview.press_key(Keysym::LEFT));
}

#[test]
fn escape_scrolls_to_the_running_desk_first_then_returns_to_it() {
    let f = fixture();
    populate(&f, 5, 1);
    let o = &f.overview;
    f.open();
    let current = o.current_index.get();
    o.scroller.jump(Some(0.0));
    let rect = o.result.get().tiles[current];
    if !recents_layout::fully_visible(&rect, 0.0, f.area.width) {
        assert!(o.press_key(Keysym::ESCAPE));
        assert_eq!(o.phase.get(), RecentsPhase::Open);
        assert_eq!(o.scroller.target.get(), o.result.get().snaps[current]);
        o.scroller.jump(None);
    }
    assert!(o.press_key(Keysym::ESCAPE));
    assert_eq!(o.phase.get(), RecentsPhase::Launching);
    assert_eq!(o.anchor_index.get(), current);
}

#[test]
fn clear_all_dismisses_every_tile_and_closes_every_window_300_ms_later() {
    let f = fixture();
    populate(&f, 3, 1);
    let o = &f.overview;
    f.open();
    f.recents.add_desk(SCREEN, 5);
    assert!(o.clear_all_button.visible.get());
    o.clear_all();
    assert!(o.clearing.get());
    assert!(o.tiles.borrow().iter().all(|tile| tile.committed.get()));
    let started = Instant::now();
    assert!(f.run_until(|| !o.clearing.get()));
    assert!(started.elapsed() >= ms(290), "{:?}", started.elapsed());
    for id in 1..=3 {
        assert!(
            f.dispatched()
                .contains(&close_window_dispatch(&format!("a{id}")))
        );
    }
    assert!(f.recents.pending_desks.get()[SCREEN].is_empty());
    assert!(matches!(
        o.phase.get(),
        RecentsPhase::Closing | RecentsPhase::Closed
    ));
}

#[test]
fn an_add_desk_button_fades_makes_the_desk_and_it_springs_in() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    let right = o.right_desk_id.get();
    assert_eq!(right, 3);
    let snaps_before = o.scroller.value.get();
    o.add_desk(Side::Right);
    assert_eq!(o.adding_side.get(), Some(Side::Right));
    let button = &o.add_buttons[0];
    assert_eq!(button.side, Side::Right);
    // 33 ms pause, then 50 ms out.
    f.frame_after(16);
    f.frame_after(33);
    assert_eq!(o.add_alpha.get(), 1.0);
    f.frame_after(25);
    assert!(
        (o.add_alpha.get() - 0.5).abs() < 1e-6,
        "{}",
        o.add_alpha.get()
    );
    let page = o.result.get().page_size;
    f.frame_after(25);
    // Made: a pending desk "new:1" of number 3 that springs in from beyond the edge.
    let desks = o.desks.get();
    let index = desks
        .iter()
        .position(|d| d.desk.key == "new:1")
        .expect("the new desk") as i64;
    assert_eq!(desks[index as usize].desk.id, right);
    let tile = o.tile(index).unwrap();
    // spawn(width - placed.x + dp(NEW_DESK_OFFSCREEN_DP)) at its place before the row moved a page.
    assert!(tile.spawn_spring.value.get() > 0.0);
    assert_eq!(o.spawn_key.get(), "");
    assert_eq!(
        o.scroller.value.get(),
        snaps_before + page,
        "the row moves a page with the new first tile"
    );
    // Then 33 ms and 50 ms back in.
    f.advance(100);
    assert_eq!(o.add_alpha.get(), 1.0);
    // Without a free number nothing happens.
    o.phase.set(RecentsPhase::Closed);
    o.add_desk(Side::Right);
    assert!(!o.add_fade.running().get());
}

#[test]
fn the_new_desk_springs_in_from_beyond_the_edge() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    // The left end: the new desk is the row's last, and nothing moves.
    o.phase.set(RecentsPhase::Open);
    assert!(
        o.left_desk_id.get() <= 0,
        "workspace 1 is the lowest: no desk below it"
    );
    o.adding_side.set(Some(Side::Right));
    let scroll = o.scroller.value.get();
    let page = o.result.get().page_size;
    // Where the tile would be placed now (before the row moves): QML's Component.onCompleted.
    let before = o.result.get();
    o.create_desk();
    let desks = o.desks.get();
    let index = desks.iter().position(|d| d.desk.key == "new:1").unwrap() as i64;
    assert_eq!(index, 0, "the highest number: the row's first");
    let tile = o.tile(index).unwrap();
    let layout = o.result.get().tiles[0];
    let placed_then = scroll + layout.x;
    let expected = f.area.width - placed_then + motion::NEW_DESK_OFFSCREEN_DP;
    assert_eq!(tile.spawn_spring.value.get(), expected);
    assert_eq!(tile.spawn_spring.target.get(), 0.0);
    assert!(tile.spawn_spring.running.get());
    assert_eq!(o.scroller.value.get(), scroll + page);
    assert_ne!(before, o.result.get());
}

#[test]
fn revealing_waits_for_the_anchor_desk_s_pictures_or_three_ticks() {
    // Pictures: revealed once every window of the anchor desk has one.
    let textures: Rc<RefCell<Vec<hypertk::scene::LiveTexture>>> = Rc::default();
    let thumbnails = {
        let textures = textures.clone();
        Thumbnails::with_factory(move |_address, _live| {
            let thumbnail = Thumbnail::detached();
            textures.borrow_mut().push(thumbnail.texture.clone());
            Some(thumbnail)
        })
    };
    let f = fixture_with(POINTER, thumbnails);
    populate(&f, 2, 1);
    let o = &f.overview;
    f.shell.shell_state.toggle_recents(SCREEN);
    assert!(!o.revealed.get());
    assert_eq!(o.item.opacity.get(), 0.0, "hidden until revealed");
    assert!(!textures.borrow().is_empty(), "live while shown");
    for (serial, texture) in textures.borrow().iter().enumerate() {
        texture.set_frame(Some(LiveFrame {
            texture: TextureId(1),
            size: (640, 336),
            transform: BufferTransform::Normal,
            serial: serial as u64,
        }));
    }
    assert!(o.anchor_pictured.get());
    assert!(o.revealed.get());
    assert_eq!(o.item.opacity.get(), 1.0);

    // No pictures: revealed at the third 50 ms tick.
    let g = fixture();
    populate(&g, 2, 1);
    let o = &g.overview;
    g.shell.shell_state.toggle_recents(SCREEN);
    let started = Instant::now();
    assert!(g.run_until(|| o.revealed.get()));
    assert!(started.elapsed() >= ms(140), "{:?}", started.elapsed());

    // An empty running desk: at the first tick.
    let h = fixture();
    let hyprland = h.hyprland();
    hyprland.monitor_places.set(vec![MonitorPlace {
        name: SCREEN.to_owned(),
        x: 0.0,
        y: 0.0,
        active_workspace: 1,
    }]);
    hyprland.workspaces.set(vec![workspace(1, SCREEN)]);
    let o = &h.overview;
    h.shell.shell_state.toggle_recents(SCREEN);
    let started = Instant::now();
    assert!(h.run_until(|| o.revealed.get()));
    let elapsed = started.elapsed();
    assert!(elapsed >= ms(45) && elapsed < ms(140), "{elapsed:?}");
}

#[test]
fn an_opening_window_fades_the_overview_out() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    f.hyprland().raw_event.emit(Event::OpenWindow {
        address: hypertk_svc_hyprland::Address(0xabc),
        workspace: "1".into(),
        class: "x".into(),
        title: "y".into(),
    });
    assert_eq!(o.phase.get(), RecentsPhase::Closing);
    assert!(!o.open.get());
    f.advance(250);
    assert_eq!(o.phase.get(), RecentsPhase::Closed);
}

#[test]
fn closing_from_elsewhere_returns_to_the_desk_and_keyboard_states_follow() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    assert_eq!(o.keyboard.get(), KeyboardInteractivity::None);
    f.open();
    assert_eq!(o.keyboard.get(), KeyboardInteractivity::Exclusive);
    f.shell.shell_state.close_all();
    assert!(!o.open.get());
    assert_eq!(
        o.phase.get(),
        RecentsPhase::Launching,
        "its tile in view: it grows back"
    );
    assert_eq!(o.keyboard.get(), KeyboardInteractivity::None);
    f.advance(400);
    assert!(!o.is_shown());
    // A moved window hands the keyboard back on demand when leaving.
    f.open();
    o.moved_windows.set(true);
    o.fade_out();
    assert_eq!(o.keyboard.get(), KeyboardInteractivity::OnDemand);
}

#[test]
fn a_dismissed_desk_before_the_middle_keeps_the_middle_one_in_place() {
    let f = fixture();
    populate(&f, 4, 4);
    let o = &f.overview;
    f.open();
    let result = o.result.get();
    // The running desk (4) is the first tile; scroll to the third.
    o.scroller.jump(Some(result.snaps[2]));
    let page = result.page_size;
    let before = o.scroller.value.get();
    o.desk_dismissed("workspace:4");
    assert_eq!(o.scroller.value.get(), (before - page).max(0.0));
    assert!(f.dispatched().contains(&close_window_dispatch("a4")));
    assert_eq!(o.dismissed_desks.get(), ["workspace:4"]);
}

#[test]
fn a_tap_on_the_moving_row_only_stops_it() {
    let f = fixture();
    populate(&f, 4, 1);
    let o = &f.overview;
    f.open();
    assert!(o.result.get().max_scroll > 0.0);
    // A fling of the row: it settles towards its snap.
    let (x, y) = (f.area.width / 2.0, 4.0);
    o.pointer_press(x, y, 0.0, true);
    assert!(!o.pointer.caught_row.get(), "the row stood still");
    o.pointer_move(x + 40.0, y, 10.0);
    o.pointer_move(x + 120.0, y, 20.0);
    o.pointer_release(x + 120.0, y, 30.0);
    let (value, target) = (o.scroller.value.get(), o.scroller.target.get());
    assert!(
        o.scroller.running.get() || (value - target).abs() > 1.0,
        "{value} {target}"
    );
    // A tap on a tile while it moves catches the row and opens nothing.
    let index = o.tile_at(f.tile_centre(1).0, f.tile_centre(1).1).max(0);
    let (tx, ty) = f.tile_centre(index);
    o.pointer_press(tx, ty, 100.0, true);
    assert!(o.pointer.caught_row.get());
    let stopped = o.scroller.value.get();
    assert_eq!(o.scroller.target.get(), stopped, "the press stops the row");
    o.pointer_release(tx, ty, 140.0);
    assert_eq!(o.phase.get(), RecentsPhase::Open, "nothing opens");
    assert_eq!(o.scroller.value.get(), stopped);
    // The row standing still, the same tap opens the desk.
    o.pointer_press(tx, ty, 200.0, true);
    assert!(!o.pointer.caught_row.get());
    o.pointer_release(tx, ty, 240.0);
    assert_eq!(o.phase.get(), RecentsPhase::Launching);
}

#[test]
fn a_press_ignored_while_settling_does_nothing() {
    let f = fixture();
    populate(&f, 3, 1);
    let o = &f.overview;
    f.shell.shell_state.toggle_recents(SCREEN);
    assert_eq!(o.phase.get(), RecentsPhase::Opening);
    assert!(o.pointer.blocked.get());
    let (x, y) = (f.area.width / 2.0, 4.0);
    o.pointer_press(x, y, 0.0, true);
    assert!(!o.pointer.tracking.get(), "ignored while it settles");
    f.advance(700);
    assert_eq!(o.phase.get(), RecentsPhase::Open);
    // Its moves and its lift do nothing: no scroll, the overview stays open.
    let start = o.scroller.value.get();
    o.pointer_move(x + 100.0, y, 710.0);
    assert_eq!(o.pointer.mode.get(), PointerMode::Undecided);
    assert_eq!(o.scroller.value.get(), start);
    o.pointer_release(x + 100.0, y, 720.0);
    assert_eq!(o.phase.get(), RecentsPhase::Open);
    // A cancel clears the tracking too.
    o.pointer_press(x, y, 800.0, true);
    assert!(o.pointer.tracking.get());
    o.pointer_cancel();
    assert!(!o.pointer.tracking.get());
    o.pointer_release(x, y, 820.0);
    assert_eq!(o.phase.get(), RecentsPhase::Open, "the lift after a cancel");
}

#[test]
fn every_finger_s_press_keeps_the_touch_and_only_a_window_starts_the_long_press() {
    let f = fixture();
    populate(&f, 2, 1);
    let o = &f.overview;
    f.open();
    let before = f
        .dispatched()
        .iter()
        .filter(|d| d.as_str() == CANCEL_LONG_PRESS_DISPATCH)
        .count();
    // A finger beside the tiles: the touch is kept, no long press.
    o.pointer_press(2.0, 2.0, 0.0, true);
    let kept = |f: &Fixture| {
        f.dispatched()
            .iter()
            .filter(|d| d.as_str() == CANCEL_LONG_PRESS_DISPATCH)
            .count()
    };
    assert_eq!(kept(&f), before + 1);
    assert!(!o.long_press.running.get());
    o.pointer_cancel();
    // A mouse: nothing.
    o.pointer_press(2.0, 2.0, 0.0, false);
    assert_eq!(kept(&f), before + 1);
    o.pointer_cancel();
}
