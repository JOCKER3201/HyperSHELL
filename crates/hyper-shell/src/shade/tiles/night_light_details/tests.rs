// hyper-shell, no QML counterpart: the tests of NightLightDetails in a headless window: the section labels, the
// temperature slider (a click, a drag shown while dragged and saved when let go, the arrow keys, a wheel notch saved
// once the wheel rests), the schedule rows and the time rows (shown for the custom schedule, 15 minutes a step, around
// the clock).
//
// Expected values: NightLightDetails.qml's sizes (a 56 dp slider, a 4 dp thumb, valueAt) and nightLight.js' constants
// (1000 to 6000 K, steps of 100), computed by hand for a 400 px wide view at 1 px/dp.

use std::time::Duration;

use hypertk::core::geom::{Point, Size};
use hypertk::input::{Button, DeviceClass, Keysym, MotionAction, Scroll, ScrollSource};
use hypertk::testing::HeadlessWindow;

use super::*;
use crate::core::night_light::testing::{details_args, event_loop, headless, run_for};
use crate::shade::tiles::night_light_tile;

fn setup(name: &str) -> (Shell, HeadlessWindow, Rc<NightLightDetails>) {
    let shell = headless(name);
    let tile = night_light_tile::new(&shell, "night");
    let window = HeadlessWindow::new(Size::new(400.0, 800.0));
    let details = NightLightDetails::new(&details_args(&shell, &tile));
    window.content_item().add_child(&details.item);
    details.item.width.set(400.0);
    window.frame(Duration::from_millis(16));
    (shell, window, details)
}

fn click(window: &HeadlessWindow, item: &Item, at: Point, time: u64) {
    let point = item.map_to_item(at, None);
    window.mouse(
        MotionAction::Down,
        Button::Primary,
        point,
        Duration::from_millis(time),
    );
    window.mouse(
        MotionAction::Up,
        Button::Primary,
        point,
        Duration::from_millis(time + 50),
    );
    window.frame(Duration::from_millis(time + 60));
}

#[test]
fn shifted_times_go_around_the_clock() {
    assert_eq!(shifted("22:00", 15), "22:15");
    assert_eq!(shifted("23:50", 15), "00:05");
    assert_eq!(shifted("00:05", -15), "23:50");
    assert_eq!(shifted("06:00", -1440 - 30), "05:30");
}

#[test]
fn labels_rows_and_the_custom_schedule() {
    let (shell, window, details) = setup("details-night");
    let light = shell.night_light();
    assert_eq!(
        details.temperature_label.label.text.get(),
        "Color temperature"
    );
    assert_eq!(details.temperature_label.value.text.get(), "4000 K");
    assert_eq!(details.schedule_label.label.text.get(), "Schedule");
    assert_eq!(details.schedule_label.value.text.get(), "");
    let titles: Vec<String> = details.rows.iter().map(|row| row.texts().0).collect();
    assert_eq!(titles, ["None", "Turns on at custom time"]);
    // "manual": None checked, the custom row the last of its group, no time rows.
    assert!(details.rows[0].selected.get() && !details.rows[1].selected.get());
    assert!(details.rows[1].last.get());
    assert!(!details.start.item.visible.get() && !details.end.item.visible.get());
    // 40 + 56 + 40 + 48 + 48, dp(2) between the five shown.
    assert_eq!(
        details.item.implicit_height.get(),
        40.0 + 56.0 + 40.0 + 48.0 * 2.0 + 2.0 * 4.0
    );

    // The custom schedule: its times shown, the custom row no longer the last.
    click(&window, &details.rows[1].item, Point::new(200.0, 24.0), 100);
    assert_eq!(light.schedule.get(), "custom");
    assert_eq!(shell.settings.night_light_schedule.get(), "custom");
    assert!(details.rows[1].selected.get());
    assert!(!details.rows[1].last.get());
    assert!(details.start.item.visible.get() && details.end.item.visible.get());
    window.frame(Duration::from_millis(200));
    assert_eq!(
        details.item.implicit_height.get(),
        40.0 + 56.0 + 40.0 + 48.0 * 4.0 + 2.0 * 6.0
    );
    assert_eq!(details.start.time_text.text.get(), time_label("22:00"));
    assert_eq!(details.end.time_text.text.get(), time_label("06:00"));
    assert_eq!(
        details.start.item.accessible().name.get(),
        format!("Start time, {}", time_label("22:00"))
    );

    // Later on the start, earlier on the end: 15 minutes each.
    click(
        &window,
        &details.start.later.item,
        Point::new(20.0, 20.0),
        300,
    );
    assert_eq!(shell.settings.night_light_start.get(), "22:15");
    click(
        &window,
        &details.end.earlier.item,
        Point::new(20.0, 20.0),
        400,
    );
    assert_eq!(shell.settings.night_light_end.get(), "05:45");
    // The arrow keys step too.
    details.end.item.force_active_focus();
    window.press_key(Keysym::UP, 0, None, Duration::from_millis(500));
    assert_eq!(shell.settings.night_light_end.get(), "06:00");
    window.press_key(Keysym::LEFT, 0, None, Duration::from_millis(510));
    assert_eq!(shell.settings.night_light_end.get(), "05:45");

    // Back to none.
    click(&window, &details.rows[0].item, Point::new(200.0, 24.0), 600);
    assert_eq!(light.schedule.get(), "manual");
    assert!(!details.start.item.visible.get());
}

#[test]
fn the_wheel_moves_a_time_and_saves_it_once_it_rests() {
    let event_loop = event_loop();
    let (shell, window, details) = setup("details-night-wheel");
    shell
        .night_light()
        .update(&|value| value.schedule = Schedule::Custom);
    window.frame(Duration::from_millis(50));
    let at = details.start.item.map_to_item(Point::new(60.0, 24.0), None);
    let notch = |up: bool, time: u64| {
        window.scroll(
            DeviceClass::Mouse,
            at,
            Scroll {
                source: ScrollSource::Wheel,
                delta: Point::new(0.0, if up { -15.0 } else { 15.0 }),
                value120: (0, if up { -120 } else { 120 }),
                stop: false,
                inverted: false,
            },
            Duration::from_millis(time),
        );
    };
    // Two notches up: 30 minutes later, shown at once, saved once the wheel rests.
    notch(true, 100);
    notch(true, 120);
    assert_eq!(details.start.pending.get(), 30);
    assert_eq!(details.start.shown_time.get(), "22:30");
    assert_eq!(shell.settings.night_light_start.get(), "22:00");
    run_for(&event_loop, Duration::from_millis(400));
    assert_eq!(details.start.pending.get(), 0);
    assert_eq!(shell.settings.night_light_start.get(), "22:30");
}

#[test]
fn the_slider_by_click_drag_keys_and_wheel() {
    let event_loop = event_loop();
    let (shell, window, details) = setup("details-night-slider");
    let slider = &details.slider;
    let light = shell.night_light();
    // 4000 K: fraction 0.6 of a travel of 400 - 4 px.
    assert_eq!(slider.shown.get(), 4000.0);
    assert!((slider.thumb_x.get() - 0.6 * 396.0).abs() < 1e-9);
    assert_eq!(slider.item.height.get(), 56.0);
    assert_eq!(slider.item.accessible().description.get(), "4000 K");

    // A click at x = 2 + 396 / 2: the middle, 3500 K.
    click(&window, &slider.item, Point::new(200.0, 28.0), 100);
    assert_eq!(shell.settings.night_light_temperature.get(), 3500);
    assert_eq!(details.temperature_label.value.text.get(), "3500 K");

    // A drag: shown while dragged, saved when let go. x = 300: 1000 + (298 / 396) · 5000 = 4762.6 → 4800.
    let from = slider.item.map_to_item(Point::new(200.0, 28.0), None);
    let to = slider.item.map_to_item(Point::new(300.0, 28.0), None);
    window.mouse(
        MotionAction::Down,
        Button::Primary,
        from,
        Duration::from_millis(300),
    );
    window.mouse(
        MotionAction::Move,
        Button::Primary,
        to,
        Duration::from_millis(320),
    );
    window.frame(Duration::from_millis(330));
    assert_eq!(slider.dragged.get(), 4800.0);
    assert_eq!(details.temperature_label.value.text.get(), "4800 K");
    assert_eq!(shell.settings.night_light_temperature.get(), 3500);
    window.mouse(
        MotionAction::Up,
        Button::Primary,
        to,
        Duration::from_millis(340),
    );
    assert_eq!(slider.dragged.get(), -1.0);
    assert_eq!(shell.settings.night_light_temperature.get(), 4800);
    // Past the ends: clamped.
    assert_eq!(slider.value_at(-50.0), 1000.0);
    assert_eq!(slider.value_at(1000.0), 6000.0);

    // The arrow keys: a step of 100 each, saved at once.
    slider.item.force_active_focus();
    window.press_key(Keysym::RIGHT, 0, None, Duration::from_millis(400));
    assert_eq!(light.temperature.get(), 4900.0);
    window.press_key(Keysym::DOWN, 0, None, Duration::from_millis(410));
    window.press_key(Keysym::DOWN, 0, None, Duration::from_millis(420));
    assert_eq!(light.temperature.get(), 4700.0);

    // A wheel notch up: shown at once, saved once the wheel rests.
    let at = slider.item.map_to_item(Point::new(100.0, 28.0), None);
    window.scroll(
        DeviceClass::Mouse,
        at,
        Scroll {
            source: ScrollSource::Wheel,
            delta: Point::new(0.0, -15.0),
            value120: (0, -120),
            stop: false,
            inverted: false,
        },
        Duration::from_millis(500),
    );
    assert_eq!(slider.shown.get(), 4800.0);
    assert_eq!(light.temperature.get(), 4700.0);
    run_for(&event_loop, Duration::from_millis(400));
    assert_eq!(light.temperature.get(), 4800.0);
    assert_eq!(slider.dragged.get(), -1.0);
}
