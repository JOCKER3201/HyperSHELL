// hyper-shell, no QML counterpart: the tests of AppDrawer (Modules/AppDrawer/AppDrawer.qml). Expected values come
// from the QML's code (its IPC functions' texts and arithmetic), JavaScript's documented number formatting and
// hyper-shell-logic's profile (Core/js/profile.js drawerGeometry).

use std::cell::{Cell, RefCell};
use std::time::Instant;

use hyper_shell_logic::core::drawer;
use hypertk::core::EventLoop;
use hypertk::core::geom::Size;
use hypertk::testing::HeadlessWindow;

use super::*;
use crate::context::{DevHooks, HeadlessOptions, ShellContext};
use crate::core::screen_profile::ScreenInfo;
use crate::core::shell_state::DrawerMetrics;

const SCREEN: &str = "HEADLESS-1";
const OTHER: &str = "HEADLESS-2";

thread_local! {
    /// The thread's loop, kept for the timers.
    static LOOP: RefCell<Option<EventLoop>> = const { RefCell::new(None) };
}

/// The thread's event loop (made and kept first: timers start their countdowns on it).
fn event_loop() -> EventLoop {
    let event_loop =
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"));
    LOOP.with(|kept| *kept.borrow_mut() = Some(event_loop.clone()));
    event_loop
}

/// Runs the loop until `done` holds, at most 3 s.
fn run_until(done: impl Fn() -> bool) -> bool {
    let event_loop = event_loop();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !done() {
        if Instant::now() > deadline {
            return false;
        }
        event_loop
            .dispatch(Some(Duration::from_millis(2)))
            .expect("the loop");
    }
    true
}

struct Fixture {
    shell: Shell,
    drawer: Rc<AppDrawer>,
    profile: Rc<ScreenProfile>,
    played: Rc<RefCell<Vec<PlayedPointer>>>,
    _played: Subscription,
}

/// The module on a headless context of two screens, `HEADLESS-1` (1280 × 720) answered for without a window.
fn fixture(dev: bool) -> Fixture {
    let _ = event_loop();
    let shell = ShellContext::headless(HeadlessOptions {
        settings_ready: true,
        hooks: DevHooks {
            dev,
            ..DevHooks::default()
        },
        screen_names: vec![SCREEN.to_owned(), OTHER.to_owned()],
        ..HeadlessOptions::default()
    });
    let drawer = AppDrawer::new(&shell).expect("the module");
    let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
    drawer.add_content(profile.clone(), None, None);
    // What the frame publishes for the screen (FrameWindow's drawerMetrics).
    shell.shell_state.set_drawer_metrics(
        SCREEN,
        DrawerMetrics {
            edge: profile.dock_edge.get(),
            travel: profile.drawer_travel.get(),
            px_per_dp: profile.px_per_dp.get(),
            scale: 1.0,
            large_screen: profile.large_screen.get(),
            touch_first: profile.touch_first.get(),
        },
    );
    let played: Rc<RefCell<Vec<PlayedPointer>>> = Rc::default();
    let subscription = {
        let played = played.clone();
        shell
            .shell_state
            .drawer_pointer_played
            .connect(move |event| played.borrow_mut().push(event.clone()))
    };
    Fixture {
        shell,
        drawer,
        profile,
        played,
        _played: subscription,
    }
}

#[test]
fn the_key_names_are_the_qml_ones() {
    assert_eq!(
        KEY_NAMES,
        [
            "escape", "enter", "up", "down", "left", "right", "tab", "menu"
        ]
    );
    for name in KEY_NAMES {
        assert!(keysym_of(name).is_some(), "{name}");
    }
}

#[test]
fn to_fixed_is_javascript_s() {
    // Number.prototype.toFixed: the nearer of the two decimals, the larger one when the value lies exactly between.
    assert_eq!(to_fixed(0.0625, 3), "0.063");
    assert_eq!(to_fixed(1.0, 3), "1.000");
    assert_eq!(to_fixed(0.1234, 3), "0.123");
    assert_eq!(to_fixed(0.9999, 3), "1.000");
    assert_eq!(to_fixed(0.0, 3), "0.000");
    assert_eq!(to_fixed(-0.5, 3), "-0.500");
    // 1.0005 is 1.000499999... in binary: below the tie.
    assert_eq!(to_fixed(1.0005, 3), "1.000");
    assert_eq!(to_fixed(2.5, 0), "3");
}

#[test]
fn the_player_takes_steps_of_16_ms() {
    // max(1, Math.round(ms / 16)), halves up.
    assert_eq!(player_steps(0), 1);
    assert_eq!(player_steps(8), 1);
    assert_eq!(player_steps(24), 2);
    assert_eq!(player_steps(100), 6);
    assert_eq!(player_steps(-50), 1);
}

#[test]
fn drag_surface_follows_the_drawer_geometry() {
    let f = fixture(true);
    // The fixture's screen has no bottom band to speak of and the pull's zone is only over a dock at the bottom: a
    // frame with no bands and no gesture area keeps the geometry's own answers.
    let frame = DragFrame {
        width: 1280.0,
        height: 720.0,
        ..DragFrame::default()
    };
    let closed = f.profile.drawer_geometry(0.0);
    let centre = |rect: &Rect| (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    let (x, y) = centre(&closed.dock);
    assert_eq!(drag_surface(&closed, &frame, x, y), "dock");
    let (x, y) = centre(&closed.windows);
    assert_eq!(drag_surface(&closed, &frame, x, y), "desktop");
    let open = f.profile.drawer_geometry(1.0);
    let (x, y) = centre(&open.drawer);
    assert_eq!(drag_surface(&open, &frame, x, y), "drawer");
    // Half-open rectangles: the far edges are outside.
    let dock = closed.dock;
    assert_ne!(
        drag_surface(&closed, &frame, dock.x + dock.width, dock.y + dock.height),
        "dock"
    );
    // Outside every rectangle: the frame's band.
    assert_eq!(drag_surface(&closed, &frame, -1.0, -1.0), "");
    assert_eq!(
        f.drawer.drag(SCREEN, -1.0, -1.0, 0.0, 0.0, 0),
        "that is the frame's band"
    );
    // The profile's own frame (DragFrame::of) agrees with the QML's reading of it.
    let own = DragFrame::of(&f.profile);
    assert_eq!(own.width, 1280.0);
    assert_eq!(own.height, 720.0);
    assert_eq!(own.top_band, f.profile.top_band.get());
    assert_eq!(own.bottom_band, f.profile.bottom_band.get());
    assert_eq!(own.left_band, f.profile.left_band.get());
    assert_eq!(own.right_band, f.profile.right_band.get());
    assert_eq!(own.dock_vertical, f.profile.dock_vertical.get());
    assert_eq!(own.gesture_height, f.profile.dp(32.0));
}

// A portrait 800 x 1280 screen with the dock at the bottom (the owner's notes, entry 19): the frame's bottom band of
// 8 px, the gesture area of 32 px, the dock from 1160 to 1272 across the screen.
fn bottom_dock_geometry() -> (DrawerGeometry, DragFrame) {
    let geometry = DrawerGeometry {
        dock: Rect::new(8.0, 1160.0, 784.0, 112.0),
        windows: Rect::new(8.0, 40.0, 784.0, 1120.0),
        drawer: Rect::new(8.0, 1272.0, 784.0, 0.0),
        travel: 1120.0,
    };
    let frame = DragFrame {
        width: 800.0,
        height: 1280.0,
        top_band: 40.0,
        bottom_band: 8.0,
        left_band: 8.0,
        right_band: 8.0,
        dock_vertical: false,
        gesture_height: 32.0,
    };
    (geometry, frame)
}

#[test]
fn the_lowest_part_of_a_bottom_dock_and_the_bottom_band_pull_the_navigation() {
    let (geometry, frame) = bottom_dock_geometry();
    // The pull's zone: max(bottom band, gesture height) = 32 px over the bottom edge, on the dock or the band.
    assert_eq!(
        drag_surface(&geometry, &frame, 400.0, 1280.0 - 18.0),
        "navigation"
    );
    assert_eq!(
        drag_surface(&geometry, &frame, 400.0, 1280.0 - 32.0),
        "navigation"
    );
    assert_eq!(
        drag_surface(&geometry, &frame, 400.0, 1280.0 - 33.0),
        "dock"
    );
    assert_eq!(
        drag_surface(&geometry, &frame, 400.0, 1280.0 - 55.0),
        "dock"
    );
    // The bottom band itself, also beside the dock.
    assert_eq!(drag_surface(&geometry, &frame, 400.0, 1279.0), "navigation");
    assert_eq!(drag_surface(&geometry, &frame, 2.0, 1275.0), "navigation");
    // Beside the dock above the band, within the zone: the frame's band (nothing of the pull is there).
    assert_eq!(drag_surface(&geometry, &frame, 2.0, 1260.0), "");
    // A band taller than the gesture area: the band is the zone.
    let tall = DragFrame {
        bottom_band: 48.0,
        ..frame
    };
    let lifted = DrawerGeometry {
        dock: Rect::new(8.0, 1120.0, 784.0, 112.0),
        ..geometry
    };
    assert_eq!(
        drag_surface(&lifted, &tall, 2.0, 1280.0 - 47.0),
        "navigation"
    );
    assert_eq!(drag_surface(&lifted, &tall, 400.0, 1280.0 - 49.0), "dock");
}

#[test]
fn the_band_beyond_a_dock_on_a_side_edge_is_the_edge() {
    // A landscape 1366 x 768 screen with the dock on the right (entry 20): bands of 8 px, the panel's 32 px on top.
    let geometry = DrawerGeometry {
        dock: Rect::new(1254.0, 32.0, 104.0, 728.0),
        windows: Rect::new(8.0, 32.0, 1246.0, 728.0),
        drawer: Rect::new(1358.0, 32.0, 0.0, 728.0),
        travel: 1246.0,
    };
    let frame = DragFrame {
        width: 1366.0,
        height: 768.0,
        top_band: 32.0,
        bottom_band: 8.0,
        left_band: 8.0,
        right_band: 8.0,
        dock_vertical: true,
        gesture_height: 32.0,
    };
    assert_eq!(drag_surface(&geometry, &frame, 1366.0 - 3.0, 400.0), "edge");
    assert_eq!(drag_surface(&geometry, &frame, 1366.0 - 8.0, 400.0), "edge");
    assert_eq!(drag_surface(&geometry, &frame, 1366.0 - 9.0, 400.0), "dock");
    // Above the top band's end and in the bottom band: not the side band.
    assert_eq!(drag_surface(&geometry, &frame, 1366.0 - 3.0, 31.0), "");
    assert_eq!(
        drag_surface(&geometry, &frame, 1366.0 - 3.0, 765.0),
        "navigation"
    );
    // The left band is not the dock's side while the dock stands right of the middle.
    assert_eq!(drag_surface(&geometry, &frame, 3.0, 400.0), "");
    // All apps open, the dock held on the left: the left band is the edge.
    let open = DrawerGeometry {
        dock: Rect::new(8.0, 32.0, 104.0, 728.0),
        windows: Rect::new(112.0, 32.0, 0.0, 728.0),
        drawer: Rect::new(112.0, 32.0, 1246.0, 728.0),
        travel: 1246.0,
    };
    assert_eq!(drag_surface(&open, &frame, 3.0, 400.0), "edge");
    assert_eq!(drag_surface(&open, &frame, 1366.0 - 3.0, 400.0), "");
    // A dock at the bottom has no side band.
    let bottom = DragFrame {
        dock_vertical: false,
        ..frame
    };
    assert_eq!(drag_surface(&geometry, &bottom, 1366.0 - 3.0, 400.0), "");
}

#[test]
fn state_is_the_qml_json() {
    let f = fixture(true);
    assert_eq!(
        f.drawer.state_json(),
        r#"{"open":"","screens":{"HEADLESS-1":{"state":"closed","progress":0}}}"#
    );
    assert_eq!(f.drawer.hold(SCREEN, 0.123_456), "dragging 0.123");
    assert_eq!(
        f.drawer.state_json(),
        r#"{"open":"HEADLESS-1","screens":{"HEADLESS-1":{"state":"dragging","progress":0.123}}}"#
    );
}

#[test]
fn hold_and_letgo_answer_as_the_qml() {
    let f = fixture(false);
    assert_eq!(f.drawer.hold(SCREEN, 0.5), "HYPER_SHELL_DEV is not set");
    assert_eq!(f.drawer.letgo(SCREEN, 0.0), "HYPER_SHELL_DEV is not set");
    assert_eq!(
        f.drawer.drag(SCREEN, 1.0, 1.0, 0.0, 0.0, 0),
        "HYPER_SHELL_DEV is not set"
    );
    assert_eq!(f.drawer.key("escape"), "HYPER_SHELL_DEV is not set");
    let f = fixture(true);
    assert_eq!(f.drawer.hold("DP-9", 0.5), "no screen DP-9");
    assert_eq!(f.drawer.letgo("DP-9", 0.0), "no screen DP-9");
    assert_eq!(f.drawer.letgo(SCREEN, 0.0), "not held");
    // Held from where it was: the progress moves by (progress - start) * drawerTravel.
    let travel = f.profile.drawer_travel.get();
    let expected = drawer::drag_progress(0.0, 0.5 * travel, travel);
    assert_eq!(
        f.drawer.hold(SCREEN, 0.5),
        format!("dragging {}", to_fixed(expected, 3))
    );
    assert_eq!(f.drawer.hold(SCREEN, 0.5), "dragging 0.500");
    // Held again: from the same start.
    assert_eq!(f.drawer.hold(SCREEN, 0.25), "dragging 0.250");
    let state = f.drawer.letgo(SCREEN, 0.0);
    assert_ne!(state, "dragging");
    assert_eq!(state, f.shell.shell_state.drawer_state(SCREEN).name());
    // Locked: refused.
    f.shell.shell_state.locked.set(true);
    assert_eq!(f.drawer.hold(SCREEN, 0.5), "locked");
}

#[test]
fn key_needs_an_open_window_with_content_and_a_known_name() {
    let f = fixture(true);
    assert_eq!(f.drawer.key("escape"), "all apps is not open");
    let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
    let content = DrawerContent::new(&f.shell, Rc::downgrade(&f.drawer), f.profile.clone());
    window.content_item().add_child(&content.item);
    {
        let state = f.shell.shell_state.clone();
        content
            .drawer_state
            .bind(move || state.drawer_state(SCREEN));
    }
    let drawer = AppDrawer::new(&f.shell).expect("the module");
    drawer.add_content(
        f.profile.clone(),
        Some(content.clone()),
        Some(window.surface().clone()),
    );
    let dev = |name: &str| drawer.key(name);
    let _ = f.drawer.hold(SCREEN, 1.0);
    let _ = f.drawer.letgo(SCREEN, 0.0);
    assert_eq!(f.shell.shell_state.drawer_state(SCREEN), DrawerState::Open);
    assert_eq!(
        dev("backtab"),
        "unknown key backtab",
        "Recents' name, not all apps'"
    );
    assert_eq!(dev("Escape"), "unknown key Escape");
    assert_eq!(dev("escape"), "ok");
    assert_eq!(
        f.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Closing,
        "Escape went to the content"
    );
}

#[test]
fn search_opens_where_it_is_open_else_on_the_focused_screen() {
    let f = fixture(true);
    let requested = Rc::new(Cell::new(0));
    let _requested = {
        let requested = requested.clone();
        f.drawer
            .query_requested
            .connect(move |()| requested.set(requested.get() + 1))
    };
    let state = &f.shell.shell_state;
    // Open there (held open and let go: no frames run here).
    assert!(state.begin_drawer_drag(OTHER));
    state.drag_drawer(OTHER, 1.0e6);
    state.end_drawer_drag(OTHER, 0.0);
    assert_eq!(state.drawer_state(OTHER), DrawerState::Open);
    f.drawer.search("files");
    assert_eq!(f.drawer.requested_query.get(), "files");
    assert_eq!(requested.get(), 1);
    assert_eq!(
        state.app_drawer_screen.get(),
        OTHER,
        "open there: stays there"
    );
    // Closing: opens on the focused screen instead.
    state.close_app_drawer(OTHER);
    assert_eq!(state.drawer_state(OTHER), DrawerState::Closing);
    let focused = state.focused_screen();
    f.drawer.search("clock");
    assert_eq!(f.drawer.requested_query.get(), "clock");
    assert_eq!(requested.get(), 2);
    assert!(matches!(
        state.drawer_state(&focused),
        DrawerState::Opening | DrawerState::Open
    ));
    f.drawer.toggle(&focused);
    assert!(matches!(
        state.drawer_state(&focused),
        DrawerState::Closing | DrawerState::Closed
    ));
}

#[test]
fn a_played_drag_moves_every_16_ms_and_lifts_and_a_zero_move_is_a_tap() {
    let f = fixture(true);
    let closed = f.profile.drawer_geometry(0.0);
    let (x, y) = (
        closed.windows.x + closed.windows.width / 2.0,
        closed.windows.y + closed.windows.height / 2.0,
    );
    assert_eq!(f.drawer.drag(SCREEN, x, y, 0.0, 0.0, 300), "desktop");
    let phases: Vec<PointerPhase> = f.played.borrow().iter().map(|event| event.phase).collect();
    assert_eq!(phases, [PointerPhase::Press, PointerPhase::Release]);
    f.played.borrow_mut().clear();
    assert_eq!(f.drawer.drag(SCREEN, x, y, 0.0, -100.0, 64), "desktop");
    assert!(run_until(|| f
        .played
        .borrow()
        .last()
        .is_some_and(|event| event.phase == PointerPhase::Release)));
    let played = f.played.borrow().clone();
    // Press, four moves (64 / 16) at a quarter each, then the release at the end.
    let expected: Vec<(PointerPhase, f64)> = vec![
        (PointerPhase::Press, y),
        (PointerPhase::Move, y - 25.0),
        (PointerPhase::Move, y - 50.0),
        (PointerPhase::Move, y - 75.0),
        (PointerPhase::Move, y - 100.0),
        (PointerPhase::Release, y - 100.0),
    ];
    let got: Vec<(PointerPhase, f64)> = played.iter().map(|event| (event.phase, event.y)).collect();
    assert_eq!(got, expected);
    assert!(
        played
            .iter()
            .all(|event| event.surface == "desktop" && event.screen == SCREEN)
    );
    // A new drag while one plays lifts the old finger first.
    f.played.borrow_mut().clear();
    assert_eq!(f.drawer.drag(SCREEN, x, y, 0.0, -100.0, 1000), "desktop");
    assert_eq!(f.drawer.drag(SCREEN, x, y, 10.0, 0.0, 16), "desktop");
    let phases: Vec<PointerPhase> = f.played.borrow().iter().map(|event| event.phase).collect();
    assert_eq!(
        phases,
        [
            PointerPhase::Press,
            PointerPhase::Release,
            PointerPhase::Press
        ]
    );
    assert_eq!(
        f.played.borrow()[1].y,
        y - 100.0,
        "released at the old drag's end"
    );
}
