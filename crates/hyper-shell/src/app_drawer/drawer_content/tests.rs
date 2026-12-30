// hyper-shell, no QML counterpart: the tests of DrawerContent (Modules/AppDrawer/DrawerContent.qml). Expected values
// come from the QML's code and constants and from hyper-shell-logic (the port of allAppsLayout.js, appsModel.js,
// drawer.js and dragMotion.js).

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::home_items::Where;
use hyper_shell_logic::core::uninstall::Classified;
use hypertk::core::EventLoop;
use hypertk::core::geom::Size;
use hypertk::input::MotionAction;
use hypertk::testing::HeadlessWindow;
use hypertk_svc_desktop::DesktopEntry as ParsedEntry;

use super::*;
use crate::context::{HeadlessOptions, ShellContext};
use crate::core::drag_controller::PendingUninstall;
use crate::core::screen_profile::ScreenInfo;
use crate::home::played_key::played_key;

const SCREEN: &str = "HEADLESS-1";
const POINTER: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
const TOUCH: &str = r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;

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

/// Runs the loop for `duration`.
fn run_for(duration: Duration) {
    let event_loop = event_loop();
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(2)))
            .expect("the loop");
    }
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A desktop entry `id` named `name` that runs `true`.
fn entry(id: &str, name: &str) -> AppEntry {
    let text = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec=true\nIcon=application-x-executable\n"
    );
    let parsed = ParsedEntry::parse(
        &text,
        &format!("{id}.desktop"),
        Path::new("/fixture/applications"),
        None,
    )
    .expect("a fixture entry");
    AppEntry::new(Arc::new(parsed))
}

/// `count` entries `org.example.App{i}` named `App {i:02}`.
fn entries(count: usize) -> Vec<AppEntry> {
    (0..count)
        .map(|i| entry(&format!("org.example.App{i:02}"), &format!("App {i:02}")))
        .collect()
}

struct Fixture {
    shell: Shell,
    profile: Rc<ScreenProfile>,
    window: HeadlessWindow,
    content: Rc<DrawerContent>,
    frame: Cell<u64>,
}

impl Fixture {
    /// One more frame, 16 ms after the last.
    fn frame(&self) {
        let next = self.frame.get() + 16;
        self.frame.set(next);
        self.window.frame(ms(next));
    }

    /// Frames over `duration` of the window's clock.
    fn frames(&self, duration: u64) {
        for _ in 0..duration.div_ceil(16) {
            self.frame();
        }
    }

    /// All apps open on the screen at once (a drag to the end, let go still), laid out.
    fn open(&self) {
        let state = &self.shell.shell_state;
        assert!(state.begin_drawer_drag(SCREEN));
        state.drag_drawer(SCREEN, 1.0e6);
        state.end_drawer_drag(SCREEN, 0.0);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Open);
        self.frames(64);
    }

    /// A key press on the window's surface.
    fn key(&self, keysym: Keysym) -> bool {
        let event = played_key(self.window.surface().clone(), keysym, ms(0));
        hypertk::batch(|| self.content.handle_key(&event))
    }

    /// The centre of the icon of the result at `index`, in the screen's px.
    fn icon_centre(&self, index: i32) -> (f64, f64) {
        let rect = self
            .content
            .icon_rect_of(index)
            .unwrap_or_else(|| panic!("no cell made for {index}"));
        (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    fn launched(&self) -> Vec<String> {
        self.shell
            .home_items
            .launched
            .get()
            .keys()
            .cloned()
            .collect()
    }
}

/// A screen `width` × `height` with `input` (and an output diagonal when given) showing all apps' content for
/// `entries`.
fn fixture_with(
    input: &str,
    width: f64,
    height: f64,
    diagonal: Option<f64>,
    apps: Vec<AppEntry>,
) -> Fixture {
    let _ = event_loop();
    let shell = ShellContext::headless(HeadlessOptions {
        settings_ready: true,
        input: Some(input.to_owned()),
        displays: diagonal.map(|diagonal| format!(r#"{{"{SCREEN}": {{"diagonal": {diagonal}}}}}"#)),
        screen_names: vec![SCREEN.to_owned()],
        ..HeadlessOptions::default()
    });
    shell.services.desktop_entries.set_entries(apps);
    let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, width, height, 1.0));
    let window = HeadlessWindow::new(Size::new(width as f32, height as f32));
    window.keyboard_focus(true);
    let content = DrawerContent::new(&shell, Weak::new(), profile.clone());
    let root = window.content_item();
    root.add_child(&content.item);
    content.item.anchors().fill(Some(&root));
    {
        let state = shell.shell_state.clone();
        content
            .drawer_state
            .bind(move || state.drawer_state(SCREEN));
        let state = shell.shell_state.clone();
        content.progress.bind(move || {
            state
                .drawer_progress
                .with(|all| all.get(SCREEN).copied().unwrap_or(0.0))
        });
    }
    window.frame(ms(1000));
    Fixture {
        shell,
        profile,
        window,
        content,
        frame: Cell::new(1000),
    }
}

/// A desktop screen (1280 × 720, a pointer, 24" so that it is large) with `count` apps.
fn desktop(count: usize) -> Fixture {
    fixture_with(POINTER, 1280.0, 720.0, Some(24.0), entries(count))
}

/// A phone (720 × 1280, touch only, 6.1") with `count` apps.
fn phone(count: usize) -> Fixture {
    fixture_with(TOUCH, 720.0, 1280.0, Some(6.1), entries(count))
}

/// The layout allAppsLayout.js gives the profile (the QML's `metrics` binding with its inputs).
fn expected_layout(profile: &ScreenProfile) -> Layout {
    let mode = all_apps_layout::mode(profile.large_screen.get(), profile.touch_first.get());
    let area = profile.drawer_area.get();
    let dp = |value: f64| profile.dp(value);
    all_apps_layout::layout_for_screen(&all_apps_layout::Input {
        mode,
        area_width: area.width,
        area_height: area.height,
        screen_width: profile.screen.width.get(),
        screen_height: profile.screen.height.get(),
        px_per_dp: Some(profile.px_per_dp.get()),
        dp: Some(&dp),
        touch_first: profile.touch_first.get(),
        dock_edge: if profile.dock_edge.get() == Edge::Bottom {
            DockEdge::Bottom
        } else {
            DockEdge::Right
        },
    })
}

#[test]
fn metrics_are_all_apps_layout_for_phone_tablet_and_desktop() {
    let desktop = desktop(3);
    assert_eq!(desktop.content.mode.get(), Mode::Desktop);
    assert_eq!(
        desktop.content.metrics.get(),
        expected_layout(&desktop.profile)
    );
    let phone = phone(3);
    assert_eq!(phone.content.mode.get(), Mode::Phone);
    assert_eq!(phone.content.metrics.get(), expected_layout(&phone.profile));
    let tablet = fixture_with(TOUCH, 1280.0, 800.0, Some(10.1), entries(3));
    assert_eq!(tablet.content.mode.get(), Mode::Tablet);
    assert_eq!(
        tablet.content.metrics.get(),
        expected_layout(&tablet.profile)
    );
    // The slop is dp(Drawer.TOUCH_SLOP_DP).
    assert_eq!(
        phone.content.slop.get(),
        phone.profile.dp(drawer::TOUCH_SLOP_DP)
    );
    assert_eq!(
        phone.content.vertical.get(),
        phone.content.metrics.get().vertical
    );
}

#[test]
fn results_are_apps_model_list_entries_with_folders_first() {
    let f = desktop(5);
    let home_items = &f.shell.home_items;
    let expected = |query: &str| {
        let logic: Vec<DesktopEntry> = f
            .shell
            .services
            .desktop_entries
            .applications
            .get()
            .iter()
            .map(logic_entry)
            .collect();
        apps_model::list_entries(
            &apps_model::build(&logic),
            &home_items.all_apps_folders(),
            query,
            &home_items.launched.get(),
        )
    };
    assert_eq!(f.content.results.get(), expected(""));
    assert_eq!(f.content.results.get().len(), 5);
    // The most recently launched first.
    home_items.record_launch("org.example.App03");
    assert_eq!(f.content.results.get(), expected(""));
    assert_eq!(f.content.results.get()[0].key, "org.example.App03");
    // A folder of all apps comes first (made in the dock, then placed in all apps, as a drop there does).
    let first = home_items.place_app(
        "org.example.App00",
        &Where {
            container: Container::Dock,
            ..Where::default()
        },
    );
    assert!(!first.is_empty(), "placed in the dock");
    let second = home_items.create_app("org.example.App01");
    let folder = home_items.create_folder(&first, &second);
    assert!(!folder.is_empty(), "a folder made");
    assert!(home_items.place(
        &folder,
        &Where {
            container: Container::AllApps,
            ..Where::default()
        },
    ));
    let results = f.content.results.get();
    assert_eq!(results, expected(""));
    assert_eq!(results[0].entry_type, EntryType::Folder);
    assert_eq!(results[0].folder_id, folder);
    // A search finds the apps in folders too, and no folders.
    f.content.search.text.set("app 01".to_owned());
    assert_eq!(f.content.query.get(), "app 01");
    let results = f.content.results.get();
    assert_eq!(results, expected("app 01"));
    assert_eq!(results[0].key, "org.example.App01");
}

#[test]
fn the_grid_makes_cells_for_the_results_in_the_list_zone() {
    let f = desktop(6);
    f.open();
    let metrics = f.content.metrics.get();
    assert!((f64::from(f.content.grid.cell_width.get()) - metrics.slot_width).abs() < 1e-3);
    assert!((f64::from(f.content.grid.cell_height.get()) - metrics.slot_height).abs() < 1e-3);
    let area = f.content.area.get();
    let cell = f.content.icon_rect_of(0).expect("the first cell is made");
    // The first cell's icon: the grid's place in the sheet, the cell's icon in the slot.
    let cutout = f.content.cutout.get();
    let sheet_x = if metrics.vertical { cutout.x } else { area.x };
    let sheet_y = if metrics.vertical { area.y } else { cutout.y };
    assert!(
        (cell.x - (sheet_x + metrics.grid_x)).abs() < metrics.slot_width,
        "cell {cell:?} in the grid at {}",
        sheet_x + metrics.grid_x
    );
    assert!(cell.y >= sheet_y + metrics.grid_y);
    assert_eq!(cell.width, metrics.icon_size);
    let (x, y) = f.icon_centre(1);
    assert_eq!(f.content.key_at(x, y), f.content.results.get()[1].key);
    assert_eq!(f.content.key_at(1.0, 1.0), "");
    assert_eq!(f.content.index_of_key("org.example.App02"), 2);
    assert_eq!(f.content.index_of_key(""), -1);
    assert_eq!(f.content.index_of_key("nothing"), -1);
    // bottomMargin: root.profile.dp(16) (regression: the list ended 16 dp short of the QML's).
    assert_eq!(
        f64::from(f.content.grid.flickable.bottom_margin.get()),
        f.content.profile.dp(16.0)
    );
}

#[test]
fn enter_launches_only_with_a_query_or_after_the_keys_moved() {
    let f = desktop(4);
    f.open();
    assert!(f.key(Keysym::RETURN), "Enter is all apps' key");
    assert!(
        f.launched().is_empty(),
        "no query, no navigation: nothing starts"
    );
    assert_eq!(f.shell.shell_state.drawer_state(SCREEN), DrawerState::Open);
    // Down: the grid's keys, the cell below (AllApps.move).
    let metrics = f.content.metrics.get();
    let rows = 1.0_f64
        .max((f64::from(f.content.grid.item.height.get()) / metrics.slot_height).floor())
        as i32;
    assert!(f.key(Keysym::DOWN));
    assert!(f.content.grid_keys.get());
    assert!(f.content.navigated.get());
    let index = all_apps_layout::move_key(0, Key::Down, metrics.columns, 4, rows - 1);
    assert_eq!(f.content.current_index.get(), index);
    let key = f.content.results.get()[index as usize].key.clone();
    assert!(f.key(Keysym::RETURN));
    assert_eq!(f.launched(), [key]);
    assert_eq!(
        f.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Closing,
        "launching closes all apps"
    );
}

#[test]
fn a_search_starts_its_first_result_with_enter() {
    let f = fixture_with(
        POINTER,
        1280.0,
        720.0,
        Some(24.0),
        vec![
            entry("org.example.RigFiles", "Rig Files"),
            entry("org.example.RigClock", "Rig Clock"),
        ],
    );
    f.open();
    f.content.search.text.set("Rig F".to_owned());
    assert_eq!(f.content.current_index.get(), 0);
    assert_eq!(f.content.results.get()[0].key, "org.example.RigFiles");
    assert!(f.key(Keysym::RETURN));
    assert_eq!(f.launched(), ["org.example.RigFiles"]);
}

// The dev hook's path on a window without a `wl_surface` (the embedded shell): the same keys without a `KeyEvent`.
#[test]
fn a_played_keysym_without_a_surface_starts_the_search_s_first_result() {
    let f = fixture_with(
        POINTER,
        1280.0,
        720.0,
        Some(24.0),
        vec![
            entry("org.example.RigFiles", "Rig Files"),
            entry("org.example.RigClock", "Rig Clock"),
        ],
    );
    f.open();
    f.content.search.text.set("Rig F".to_owned());
    assert_eq!(
        hypertk::batch(|| f.content.handle_played_keysym(Keysym::RETURN)),
        Some(true)
    );
    assert_eq!(f.launched(), ["org.example.RigFiles"]);
    assert_eq!(
        f.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Closing
    );
}

#[test]
fn a_played_keysym_without_a_surface_leaves_an_open_menu_alone() {
    let f = desktop(4);
    f.open();
    assert_eq!(
        hypertk::batch(|| f.content.handle_played_keysym(Keysym::DOWN)),
        Some(true)
    );
    assert!(f.content.grid_keys.get());
    assert!(f.key(Keysym::MENU));
    assert!(f.content.menu.opened.get());
    assert_eq!(
        hypertk::batch(|| f.content.handle_played_keysym(Keysym::ESCAPE)),
        None,
        "the menu takes the event, which this path has not"
    );
    assert!(f.content.menu.opened.get());
}

// On a screen wider than 16:9 the grid, the header and the scroll thumb stand in a box of the screen's height × 16 / 9
// centred in all apps' area (the width a 16:9 screen of the same height gives the grid).
#[test]
fn on_a_wide_screen_the_grid_stands_in_a_sixteen_by_nine_box() {
    let f = fixture_with(POINTER, 3440.0, 720.0, Some(34.0), entries(40));
    f.open();
    let m = f.content.metrics.get();
    let box_width = m.content.width.min(720.0 * 16.0 / 9.0);
    assert!(box_width < m.content.width, "the screen is wider than 16:9");
    assert!((m.grid_area_width - box_width).abs() < 1e-6);
    assert!((m.grid_area_x - (m.content.x + (m.content.width - box_width) / 2.0)).abs() < 1e-6);
    assert!(m.grid_x >= m.grid_area_x);
    assert!(m.grid_x + m.grid_width <= m.grid_area_x + m.grid_area_width + 1e-6);
    assert!(
        (m.grid_x * 2.0 + m.grid_width - (m.grid_area_x * 2.0 + m.grid_area_width)).abs() < 1e-6
    );
    assert!(m.header_x >= m.grid_area_x);
    assert!(m.header_x + m.header_width <= m.grid_area_x + m.grid_area_width + 1e-6);
    // The scroll thumb stands at the box's right edge.
    let thumb = &f.content.scroll_thumb.item;
    let right = f64::from(thumb.x.get() + thumb.width.get());
    assert!(
        (right - (m.grid_area_x + m.grid_area_width)).abs() < 0.5,
        "thumb right {right}, box {} + {}",
        m.grid_area_x,
        m.grid_area_width
    );
    // The list zone the grid stands in has the grid's width and x.
    assert!((f64::from(f.content.list_zone.item.x.get()) - m.grid_x).abs() < 0.5);
}

#[test]
fn left_and_right_go_to_the_field_with_text_unless_the_grid_has_the_keys() {
    let f = desktop(6);
    f.open();
    // Empty text: the grid moves.
    assert!(f.key(Keysym::RIGHT));
    assert_eq!(f.content.current_index.get(), 1);
    assert!(f.key(Keysym::LEFT));
    assert_eq!(f.content.current_index.get(), 0);
    // With text the field has them (not accepted) ...
    f.content.search.text.set("app".to_owned());
    assert_eq!(f.content.current_index.get(), 0, "a query resets the index");
    assert!(!f.content.grid_keys.get());
    assert!(!f.key(Keysym::RIGHT));
    assert_eq!(f.content.current_index.get(), 0);
    // ... until Tab gives the grid the keys.
    assert!(f.key(Keysym::TAB));
    assert!(f.content.grid_keys.get());
    assert_eq!(f.content.current_index.get(), 1);
    assert!(f.key(Keysym::RIGHT));
    assert_eq!(f.content.current_index.get(), 2);
    assert!(f.key(Keysym::ISO_LEFT_TAB));
    assert_eq!(f.content.current_index.get(), 1);
    // Keys all apps does not use go on.
    assert!(!f.key(Keysym(u32::from(b'x'))));
    assert!(!f.key(F10), "F10 without Shift");
    // Escape closes.
    assert!(f.key(Keysym::ESCAPE));
    assert_eq!(
        f.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Closing
    );
}

#[test]
fn the_uninstall_dialog_and_the_menu_have_the_keys_first() {
    let f = desktop(4);
    f.open();
    f.shell
        .drag_controller
        .pending_uninstall
        .set(Some(PendingUninstall {
            screen: SCREEN.to_owned(),
            item: DragItem::default(),
            info: Classified::Flatpak {
                app_id: "org.example.App00".to_owned(),
            },
        }));
    assert!(f.key(Keysym::DOWN), "taken by the dialog");
    assert_eq!(f.content.current_index.get(), 0);
    assert!(f.key(Keysym::ESCAPE));
    assert!(f.shell.drag_controller.pending_uninstall.get().is_none());
    assert_eq!(
        f.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Open,
        "the dialog's Escape does not close all apps"
    );
    // The menu: the Menu key opens it on the current app; a key it does not take closes it and goes on.
    assert!(f.key(Keysym::MENU));
    assert!(f.content.navigated.get());
    assert!(f.content.menu.opened.get());
    assert!(!f.key(Keysym(u32::from(b'x'))));
    assert!(!f.content.menu.opened.get());
}

#[test]
fn a_played_tap_launches_and_closes_all_apps() {
    let f = phone(4);
    f.open();
    let (x, y) = f.icon_centre(2);
    let key = f.content.results.get()[2].key.clone();
    f.content.pointer_press(x, y, now_ms(), true, true);
    assert_eq!(f.content.pressed_key.get(), key);
    f.content.pointer_release(x, y, now_ms());
    assert_eq!(f.launched(), [key]);
    assert_eq!(
        f.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Closing
    );
}

#[test]
fn a_long_press_lifts_the_icon_with_its_menu_and_16_dp_start_the_drag() {
    let f = phone(4);
    f.open();
    let (x, y) = f.icon_centre(1);
    let dc = f.shell.drag_controller.clone();
    f.content.pointer_press(x, y, now_ms(), true, true);
    run_for(ms((drag_motion::LONG_PRESS_MS as u64) / 2));
    assert!(!dc.active.get(), "not yet at half the long press");
    run_for(ms(drag_motion::LONG_PRESS_MS as u64));
    assert!(
        dc.active.get(),
        "lifted at {} ms",
        drag_motion::LONG_PRESS_MS
    );
    assert_eq!(dc.phase.get(), DragPhase::PreDrag);
    assert!(f.content.item_drag.get());
    assert!(f.content.menu.opened.get(), "an app has its popup");
    assert_eq!(f.content.taken_key.get(), f.content.results.get()[1].key);
    assert!(f.content.zones_aside.get());
    // 16 dp of path: the pre-drag becomes a drag and the popup closes.
    let px = dc.px_per_dp.get();
    f.content.pointer_move(x, y + 8.0 * px, now_ms());
    assert_eq!(dc.phase.get(), DragPhase::PreDrag);
    f.content
        .pointer_move(x, y + (drag_motion::PRE_DRAG_START_DP + 1.0) * px, now_ms());
    assert_eq!(dc.phase.get(), DragPhase::Dragging);
    assert!(!f.content.menu.opened.get());
    f.content.pointer_cancel();
    assert!(!f.content.pointer_down.get());
}

#[test]
fn a_mouse_drag_past_the_slop_lifts_at_once_without_a_menu() {
    let f = desktop(4);
    f.open();
    let (x, y) = f.icon_centre(0);
    let dc = f.shell.drag_controller.clone();
    f.content.pointer_press(x, y, now_ms(), false, false);
    assert!(f.content.zones_aside.get(), "a pointer presses an icon");
    let slop = f.content.slop.get();
    f.content.pointer_move(x + slop, y, now_ms());
    assert!(!dc.active.get(), "within the slop");
    f.content.pointer_move(x + slop + 1.0, y, now_ms());
    assert!(dc.active.get());
    assert!(!f.content.menu.opened.get());
    assert_eq!(
        dc.source.get().map(|source| source.host),
        Some(Container::AllApps)
    );
    f.content.pointer_release(x + slop + 1.0, y, now_ms());
    assert!(!f.content.pointer_down.get());
}

#[test]
fn the_all_apps_zone_is_published_after_16_ms_with_the_cells_in_view() {
    let f = desktop(600);
    f.open();
    run_for(ms(50));
    let zone = f
        .shell
        .drag_controller
        .zones
        .with(|zones| zones.get(SCREEN).and_then(|zones| zones.all_apps.clone()));
    let zone = zone.expect("the zone is published while open");
    assert_eq!(zone.rect, f.content.cutout.get());
    assert_eq!(zone.icon_size, Some(f.content.metrics.get().icon_size));
    // Only the cells whose icon centre lies within the list's view.
    let view = f.content.grid.item.map_to_item(ItemPoint::ZERO, None);
    let height = f64::from(f.content.grid.item.height.get());
    assert!(!zone.cells.is_empty());
    assert!(zone.cells.len() < 600, "not every app is in view");
    for cell in &zone.cells {
        let centre = cell.icon_center.expect("a centre");
        assert!(centre.y >= f64::from(view.y) && centre.y <= f64::from(view.y) + height);
    }
    assert_eq!(zone.cells[0].id, f.content.results.get()[0].id());
    // Closed: removed.
    f.shell.shell_state.close_app_drawer(SCREEN);
    run_for(ms(50));
    let zone = f
        .shell
        .drag_controller
        .zones
        .with(|zones| zones.get(SCREEN).and_then(|zones| zones.all_apps.clone()));
    assert!(zone.is_none());
}

#[test]
fn hover_arms_after_a_pointer_moved_more_than_a_pixel_and_waits_a_second_after_a_touch() {
    let f = desktop(4);
    f.open();
    let (x, y) = f.icon_centre(0);
    let at = |dx: f64| ItemPoint::new((x + dx) as f32, y as f32);
    f.window.motion(
        MotionAction::HoverEnter,
        DeviceClass::Mouse,
        at(0.0),
        ms(2000),
    );
    f.frame();
    assert!(
        !f.content.hover_allowed.get(),
        "a cursor at rest is no hover"
    );
    f.window.motion(
        MotionAction::HoverMove,
        DeviceClass::Mouse,
        at(1.0),
        ms(2010),
    );
    f.frame();
    assert!(!f.content.hover_allowed.get(), "one pixel is not a move");
    f.window.motion(
        MotionAction::HoverMove,
        DeviceClass::Mouse,
        at(2.5),
        ms(2020),
    );
    f.frame();
    assert!(f.content.hover_allowed.get());
    assert_eq!(f.content.hovered_key.get(), f.content.results.get()[0].key);
    // A touch turns hover off for a second.
    f.content.pointer_press(x, y, now_ms(), true, false);
    f.content.pointer_cancel();
    assert!(!f.content.hover_allowed.get());
    run_for(ms(TOUCH_COOLDOWN_MS + 100));
    assert!(!f.content.touch_recently.get());
    assert!(
        !f.content.hover_allowed.get(),
        "and until the pointer moves again"
    );
}

#[test]
fn reset_on_reopening() {
    let f = desktop(6);
    f.open();
    f.content.search.text.set("app".to_owned());
    assert!(f.key(Keysym::TAB));
    assert!(f.content.grid_keys.get());
    f.shell.shell_state.close_app_drawer(SCREEN);
    f.shell.shell_state.open_app_drawer(SCREEN);
    assert_eq!(f.content.search.text.get(), "");
    assert_eq!(f.content.current_index.get(), 0);
    assert!(!f.content.navigated.get());
    assert!(!f.content.grid_keys.get());
    assert_eq!(f.content.grid.flickable.content_y.get(), 0.0);
}

#[test]
fn a_large_screen_s_side_tap_closes_and_a_phone_s_does_not() {
    let f = desktop(4);
    f.open();
    let area = f.content.area.get();
    let (start, _) = f.content.columns();
    assert!(start > 1.0, "the desktop's columns leave room beside them");
    f.content
        .play_tap(area.x + start / 2.0, area.y + area.height / 2.0);
    assert_eq!(
        f.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Closing
    );
    let phone = phone(4);
    phone.open();
    let area = phone.content.area.get();
    phone
        .content
        .play_tap(area.x + 0.5, area.y + area.height - 2.0);
    assert_eq!(
        phone.shell.shell_state.drawer_state(SCREEN),
        DrawerState::Open
    );
}

#[test]
fn the_requested_query_is_applied_once_and_cleared() {
    let f = desktop(4);
    let drawer = crate::app_drawer::app_drawer::AppDrawer::new(&f.shell).expect("the module");
    drawer.requested_query.set("App 02".to_owned());
    let content = DrawerContent::new(&f.shell, Rc::downgrade(&drawer), f.profile.clone());
    assert_eq!(content.search.text.get(), "App 02");
    assert_eq!(drawer.requested_query.get(), "");
}

#[test]
fn a_played_finger_on_the_header_drags_all_apps() {
    let f = phone(4);
    f.open();
    let metrics = f.content.metrics.get();
    let area = f.content.area.get();
    let cutout = f.content.cutout.get();
    let sheet_y = if metrics.vertical { area.y } else { cutout.y };
    let x = area.x + area.width / 2.0;
    let y = sheet_y + metrics.grid_y / 4.0;
    let (zone, list_only) = f.content.zone_at(x, y).expect("the header zone");
    assert!(Rc::ptr_eq(&zone, &f.content.header_zone));
    assert!(!list_only);
    let state = &f.shell.shell_state;
    let towards_closing = if metrics.vertical {
        (60.0, 0.0)
    } else {
        (0.0, 60.0)
    };
    state.drawer_pointer_played.emit(PlayedPointer {
        screen: SCREEN.to_owned(),
        surface: "drawer".to_owned(),
        phase: PointerPhase::Press,
        x,
        y,
    });
    state.drawer_pointer_played.emit(PlayedPointer {
        screen: SCREEN.to_owned(),
        surface: "drawer".to_owned(),
        phase: PointerPhase::Move,
        x: x + towards_closing.0,
        y: y + towards_closing.1,
    });
    assert_eq!(state.drawer_state(SCREEN), DrawerState::Dragging);
    state.drawer_pointer_played.emit(PlayedPointer {
        screen: SCREEN.to_owned(),
        surface: "drawer".to_owned(),
        phase: PointerPhase::Cancel,
        x: 0.0,
        y: 0.0,
    });
    assert_ne!(state.drawer_state(SCREEN), DrawerState::Dragging);
}

#[test]
fn the_empty_text_wraps_a_long_query_inside_its_word() {
    // DrawerContent.qml's empty-results Text has `wrapMode: Text.Wrap`, Qt's WrapAtWordBoundaryOrAnywhere: a query
    // with no space in it wraps inside the word instead of running past the text's width. Texts need a font to have
    // a size: the shell's own text font, from the crate's data directory.
    let mut db = hypertk::text::FontDb::new();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let _ = crate::core::fonts::Fonts::load(&mut db, Some(&data));
    assert!(!db.faces().is_empty(), "the data directory's fonts load");
    hypertk::elements::set_font_db(Rc::new(RefCell::new(db)));
    hypertk::elements::fonts_changed();
    let f = desktop(4);
    f.open();
    f.content.search.text.set("zz".to_owned());
    f.frame();
    assert!(f.content.results.get().is_empty());
    assert!(f.content._empty_text.visible.get());
    let one_line = f.content._empty_text.implicit_height.get();
    assert!(one_line > 0.0, "the text is measured");
    f.content.search.text.set("z".repeat(400));
    f.frame();
    assert!(f.content.results.get().is_empty());
    let width = f.content._empty_text.width.get();
    assert!(width > 0.0);
    let wrapped = f.content._empty_text.implicit_height.get();
    assert!(
        wrapped > 2.5 * one_line,
        "a 400-letter query wraps over several lines in {width} px (one line {one_line}, now {wrapped})"
    );
}

/// Whether every drag zone stands aside.
fn zones_stand_aside(content: &DrawerContent) -> bool {
    [
        &content.header_zone,
        &content.start_zone,
        &content.end_zone,
        &content.list_zone,
    ]
    .iter()
    .all(|zone| zone.stand_aside.get())
}

#[test]
fn the_drags_and_the_list_stand_still_under_an_open_menu_and_for_the_press_that_closed_it() {
    let f = phone(4);
    f.open();
    assert!(!f.content.zones_aside.get());
    assert!(!zones_stand_aside(&f.content));
    assert!(f.content.grid.flickable.interactive.get());
    // An app's menu over all apps: the zones and the list stand still.
    f.content.open_menu(1, false);
    assert!(f.content.menu.opened.get());
    assert!(f.content.zones_aside.get());
    assert!(zones_stand_aside(&f.content));
    assert!(!f.content.grid.flickable.interactive.get());
    // A press while it is open is swallowed (the menu's); the menu closing under it leaves the zones aside until it
    // lifts.
    let (x, y) = f.icon_centre(3);
    f.content.pointer_press(x, y, now_ms(), true, false);
    f.content.menu.close();
    assert!(!f.content.menu.opened.get());
    assert!(f.content.zones_aside.get(), "the press that closed it");
    assert!(
        f.content.grid.flickable.interactive.get(),
        "the list: only while the menu is open"
    );
    f.content.pointer_release(x, y, now_ms());
    assert!(!f.content.zones_aside.get());
    assert!(!zones_stand_aside(&f.content));
}

#[test]
fn the_drags_and_the_list_stand_still_under_an_open_folder() {
    let f = phone(4);
    f.open();
    let at = |col: i32| Where {
        container: Container::Desktop,
        output: SCREEN.to_owned(),
        col: Some(f64::from(col)),
        row: Some(0.0),
        ..Where::default()
    };
    let items = &f.shell.home_items;
    let a = items.place_app("org.example.App00", &at(0));
    let b = items.place_app("org.example.App01", &at(1));
    let folder = items.create_folder(&a, &b);
    assert!(!folder.is_empty());
    assert!(f.shell.folder_state.open(
        SCREEN,
        &folder,
        FolderHost::AllApps,
        Rect::new(0.0, 0.0, 48.0, 48.0)
    ));
    assert!(f.content.folder_panel.open.get());
    assert!(f.content.zones_aside.get());
    assert!(zones_stand_aside(&f.content));
    assert!(!f.content.grid.flickable.interactive.get());
    // A press outside the panel closes the folder and stays swallowed until it lifts.
    let (x, y) = (1.0, f.profile.screen.height.get() - 1.0);
    f.content.pointer_press(x, y, now_ms(), true, false);
    f.shell.folder_state.close();
    assert!(!f.content.folder_panel.open.get());
    assert!(f.content.zones_aside.get(), "the press that closed it");
    assert!(f.content.grid.flickable.interactive.get());
    f.content.pointer_release(x, y, now_ms());
    assert!(!f.content.zones_aside.get());
}

// The search field stands as far from the left and right edges of all apps' area (the 16:9 box on a wide screen) as it
// does from its top edge, in the phone, tablet and desktop kinds: the gaps are those of the field's real item.
#[test]
fn the_search_field_has_the_same_gap_to_the_left_right_and_top_edges() {
    for (name, f) in [
        ("desktop", desktop(4)),
        ("phone", phone(4)),
        (
            "tablet",
            fixture_with(TOUCH, 1280.0, 800.0, Some(10.1), entries(4)),
        ),
        (
            "wide desktop",
            fixture_with(POINTER, 3440.0, 720.0, Some(34.0), entries(4)),
        ),
    ] {
        f.open();
        let m = f.content.metrics.get();
        let search = &f.content.search.item;
        let left = f64::from(search.x.get()) - m.grid_area_x;
        let right =
            (m.grid_area_x + m.grid_area_width) - f64::from(search.x.get() + search.width.get());
        let top = f64::from(search.y.get());
        assert!(top > 0.0, "{name}");
        assert!((left - top).abs() < 0.5, "{name}: left {left}, top {top}");
        assert!(
            (right - top).abs() < 0.5,
            "{name}: right {right}, top {top}"
        );
    }
}
