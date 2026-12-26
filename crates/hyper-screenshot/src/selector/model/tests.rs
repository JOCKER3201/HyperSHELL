// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   core/internal/screenshot/region_geometry_test.go, region_key_test.go, region_resize_test.go,
//   region_snap_test.go, region_touch_test.go
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: the Go tests' inputs and expectations on the model; the headless item tests deliver HyperTK input events
// through a window's `on_input`, as the canvas windows do.
//
// Owner: app-screenshot.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use hypertk::core::geom::{Point, Size};
use hypertk::input::{DeviceClass, InputEvent, KeyState, Keysym, MotionAction};
use hypertk::testing::HeadlessWindow;

use super::*;

fn surface(
    name: &str,
    x: i32,
    logical: (i32, i32),
    buffer: (u32, u32),
    scale: f64,
) -> SurfaceGeometry {
    SurfaceGeometry {
        name: name.into(),
        x,
        y: 0,
        logical_width: logical.0,
        logical_height: logical.1,
        buffer_width: buffer.0,
        buffer_height: buffer.1,
        scale,
        transform: 0,
    }
}

fn selector(surfaces: Vec<SurfaceGeometry>) -> Selector {
    Selector::new(
        surfaces,
        Vec::new(),
        Region::default(),
        false,
        false,
        false,
        false,
    )
}

fn select_rect(s: &mut Selector, x1: f64, y1: f64, x2: f64, y2: f64) {
    s.selection.has_selection = true;
    s.selection.anchor_x = x1;
    s.selection.anchor_y = y1;
    s.selection.current_x = x2;
    s.selection.current_y = y2;
}

// region_geometry_test.go TestSelectedLogicalGeometry.
#[test]
fn selected_logical_geometry() {
    let cases = [
        (
            (2263.0, 118.0, 2776.0, 431.0),
            false,
            Some("2263,118 514x314"),
        ),
        (
            (1000.0, 800.0, 400.0, 300.0),
            false,
            Some("400,300 601x501"),
        ),
        ((100.0, 100.0, 500.0, 300.0), true, Some("100,100 201x201")),
    ];
    for ((x1, y1, x2, y2), shift, want) in cases {
        let mut s = selector(vec![surface("DP-1", 0, (3840, 2160), (3840, 2160), 1.0)]);
        s.selection.surface = Some(0);
        s.shift_held = shift;
        select_rect(&mut s, x1, y1, x2, y2);
        let region = s.selected_logical_geometry().expect("a geometry");
        assert_eq!(Some(region.geometry_string().as_str()), want);
        assert_eq!(region.output, "DP-1");
    }
    let mut s = selector(vec![surface("DP-1", 0, (3840, 2160), (3840, 2160), 1.0)]);
    s.selection.surface = Some(0);
    assert_eq!(s.selected_logical_geometry(), None, "no selection");
}

// TestSelectedLogicalGeometryPreSelection.
#[test]
fn preselection_geometry() {
    let pre = Region {
        x: 2263,
        y: 118,
        width: 513,
        height: 313,
        output: "eDP-1".into(),
    };
    let s = Selector::new(
        vec![surface("eDP-1", 0, (1920, 1080), (1920, 1080), 1.0)],
        Vec::new(),
        pre,
        false,
        false,
        false,
        false,
    );
    assert!(s.selection.from_pre_select);
    let region = s.selected_logical_geometry().expect("a geometry");
    assert_eq!(region.geometry_string(), "2263,118 513x313");
}

// TestSelectedLogicalGeometryPreSelectionScaled.
#[test]
fn preselection_geometry_scaled() {
    let pre = Region {
        x: 200,
        y: 100,
        width: 400,
        height: 300,
        output: "eDP-1".into(),
    };
    let s = Selector::new(
        vec![surface("eDP-1", 0, (1920, 1080), (3840, 2160), 2.0)],
        Vec::new(),
        pre.clone(),
        false,
        false,
        false,
        false,
    );
    let region = s.selected_logical_geometry().expect("a geometry");
    assert_eq!(
        (region.x, region.y, region.width, region.height),
        (200, 100, 400, 300)
    );
    // A preselection of another output is not applied.
    let other = Selector::new(
        vec![surface("DP-9", 0, (1920, 1080), (1920, 1080), 1.0)],
        Vec::new(),
        pre,
        false,
        false,
        false,
        false,
    );
    assert!(!other.selection.has_selection);
}

// TestLogicalRegionFromDevicePixels.
#[test]
fn logical_region_of_device_pixels() {
    let output = surface("eDP-1", 0, (1920, 1080), (3840, 2160), 2.0);
    let region = logical_region_from_device_pixels(&output, 3155, 50, 640, 442);
    assert_eq!(
        region,
        Region {
            x: 1578,
            y: 25,
            width: 320,
            height: 221,
            output: "eDP-1".into()
        }
    );
}

// region_key_test.go TestHandleKeyEscapeCancels.
#[test]
fn escape_cancels() {
    for phase in [Phase::Select, Phase::Scroll] {
        let mut s = selector(Vec::new());
        s.phase = phase;
        let reaction = s.handle(SelectorInput::Key {
            name: "Escape".into(),
            pressed: true,
        });
        assert!(reaction.cancel, "{phase:?}");
    }
}

// TestHandleKeyIgnoresReleaseAndCapsLock.
#[test]
fn releases_and_caps_lock_are_ignored() {
    let mut s = selector(Vec::new());
    let reaction = s.handle(SelectorInput::Key {
        name: "Escape".into(),
        pressed: false,
    });
    assert_eq!(reaction, Reaction::default());
    let reaction = s.handle(SelectorInput::Key {
        name: "Caps_Lock".into(),
        pressed: true,
    });
    assert_eq!(reaction, Reaction::default());
}

// TestHandleKeyTogglesCapturedCursor.
#[test]
fn p_toggles_the_cursor() {
    let mut s = Selector::new(
        Vec::new(),
        Vec::new(),
        Region::default(),
        true,
        false,
        false,
        false,
    );
    assert!(s.show_captured_cursor);
    s.handle(SelectorInput::Key {
        name: "p".into(),
        pressed: true,
    });
    assert!(!s.show_captured_cursor);
    s.handle(SelectorInput::Key {
        name: "p".into(),
        pressed: true,
    });
    assert!(s.show_captured_cursor);
}

// TestHandleKeyTracksModifiers.
#[test]
fn modifier_keys_are_tracked() {
    let mut s = selector(Vec::new());
    s.handle(SelectorInput::Key {
        name: "Control_R".into(),
        pressed: true,
    });
    s.handle(SelectorInput::Key {
        name: "Alt_L".into(),
        pressed: true,
    });
    assert!(s.ctrl_held && s.alt_held);
    s.handle(SelectorInput::Key {
        name: "Control_R".into(),
        pressed: false,
    });
    s.handle(SelectorInput::Key {
        name: "Alt_L".into(),
        pressed: false,
    });
    assert!(!s.ctrl_held && !s.alt_held);
}

// region_resize_test.go TestResizeHandleAt.
#[test]
fn resize_handles_by_distance() {
    let mut s = selector(Vec::new());
    select_rect(&mut s, 100.0, 200.0, 400.0, 350.0);
    for (x, y, want) in [
        (108.0, 206.0, ResizeHandle::TopLeft),
        (392.0, 196.0, ResizeHandle::TopRight),
        (105.0, 345.0, ResizeHandle::BottomLeft),
        (406.0, 354.0, ResizeHandle::BottomRight),
        (250.0, 275.0, ResizeHandle::None),
        (50.0, 50.0, ResizeHandle::None),
        (100.0 - RESIZE_HIT_RADIUS - 2.0, 200.0, ResizeHandle::None),
    ] {
        assert_eq!(s.resize_handle_at(x, y), want, "{x},{y}");
    }
    s.selection.has_selection = false;
    assert_eq!(s.resize_handle_at(100.0, 200.0), ResizeHandle::None);
}

// TestBeginSelectionResize.
#[test]
fn resizing_moves_the_anchor_to_the_opposite_corner() {
    for (handle, anchor, current) in [
        (ResizeHandle::TopLeft, (400.0, 350.0), (100.0, 200.0)),
        (ResizeHandle::TopRight, (100.0, 350.0), (400.0, 200.0)),
        (ResizeHandle::BottomLeft, (400.0, 200.0), (100.0, 350.0)),
        (ResizeHandle::BottomRight, (100.0, 200.0), (400.0, 350.0)),
    ] {
        let mut s = selector(Vec::new());
        select_rect(&mut s, 100.0, 200.0, 400.0, 350.0);
        assert!(s.begin_selection_resize(handle));
        assert_eq!(s.resizing_handle, handle);
        assert!(s.selection.dragging && !s.moving_selection);
        assert_eq!((s.selection.anchor_x, s.selection.anchor_y), anchor);
        assert_eq!((s.selection.current_x, s.selection.current_y), current);
    }
}

// TestResizeInvertedDrag.
#[test]
fn resizing_past_the_anchor_inverts() {
    let mut s = selector(vec![surface("A", 0, (1920, 1080), (0, 0), 1.0)]);
    select_rect(&mut s, 100.0, 100.0, 200.0, 200.0);
    s.begin_selection_resize(ResizeHandle::TopLeft);
    assert_eq!((s.selection.anchor_x, s.selection.anchor_y), (200.0, 200.0));
    s.selection.surface = Some(0);
    let mut reaction = Reaction::default();
    s.update_selection_current(Some(0), 300.0, 300.0, &mut reaction);
    assert_eq!(s.selection.bounds(), (200.0, 200.0, 300.0, 300.0));
}

// TestResizeTinySelectionHitTest.
#[test]
fn tiny_selection_handles() {
    let mut s = selector(Vec::new());
    select_rect(&mut s, 100.0, 100.0, 104.0, 104.0);
    assert_eq!(s.resize_handle_at(101.0, 101.0), ResizeHandle::TopLeft);
    assert_eq!(s.resize_handle_at(103.0, 103.0), ResizeHandle::BottomRight);
}

fn targets() -> Vec<SnapTarget> {
    vec![
        SnapTarget {
            name: "dms:control-center".into(),
            kind: "popout".into(),
            x: 1400.0,
            y: 48.0,
            width: 420.0,
            height: 580.0,
        },
        SnapTarget {
            name: "dms:clipboard-popout".into(),
            kind: "popout".into(),
            x: 500.0,
            y: 100.0,
            width: 350.0,
            height: 400.0,
        },
    ]
}

// region_snap_test.go TestUpdateHoverTarget.
#[test]
fn hover_targets() {
    let mut s = Selector::new(
        vec![surface("eDP-1", 0, (1920, 1080), (1920, 1080), 1.0)],
        targets(),
        Region::default(),
        false,
        false,
        false,
        false,
    );
    s.active_surface = Some(0);
    let hover = |s: &mut Selector, x: f64, y: f64| {
        let mut reaction = Reaction::default();
        s.update_hover_target(x, y, &mut reaction);
        s.hovered_target.map(|t| s.snap_targets[t].name.clone())
    };
    assert_eq!(hover(&mut s, 100.0, 100.0), None);
    assert_eq!(
        hover(&mut s, 1500.0, 100.0).as_deref(),
        Some("dms:control-center")
    );
    assert_eq!(
        hover(&mut s, 600.0, 200.0).as_deref(),
        Some("dms:clipboard-popout")
    );
    assert_eq!(hover(&mut s, 0.0, 0.0), None);
    // A selection the user drew blocks hover snapping.
    s.selection.has_selection = true;
    s.selection.from_pre_select = false;
    assert_eq!(hover(&mut s, 1500.0, 100.0), None);
    // A preselection does not.
    s.selection.from_pre_select = true;
    assert_eq!(
        hover(&mut s, 1500.0, 100.0).as_deref(),
        Some("dms:control-center")
    );
}

// TestSelectionRenderBoundsHoveredTarget.
#[test]
fn hovered_target_bounds_and_snapping() {
    let mut s = Selector::new(
        vec![surface("eDP-1", 0, (1920, 1080), (1920, 1080), 1.0)],
        targets(),
        Region::default(),
        false,
        false,
        false,
        false,
    );
    s.active_surface = Some(0);
    s.hovered_target = Some(0);
    let bounds = s.render_bounds(0).expect("bounds of the hovered target");
    assert_eq!(
        (bounds.x, bounds.y, bounds.w, bounds.h),
        (1400, 48, 420, 580)
    );
    assert_eq!(bounds.label_text, "[control center] 420x580");
    s.selection.has_selection = true;
    s.selection.from_pre_select = true;
    let bounds = s.render_bounds(0).expect("over a preselection");
    assert_eq!(
        (bounds.x, bounds.y, bounds.w, bounds.h),
        (1400, 48, 420, 580)
    );
    s.selection.from_pre_select = false;
    assert!(s.render_bounds(0).is_none(), "not over a drawn selection");
    // Snapping gives the exact target size.
    s.hovered_target = None;
    s.snap_to_target(0);
    assert!(s.selection.has_selection && !s.selection.from_pre_select);
    let bounds = s.render_bounds(0).expect("snapped bounds");
    assert_eq!(
        (bounds.x, bounds.y, bounds.w, bounds.h),
        (1400, 48, 420, 580)
    );
    assert_eq!(bounds.label_text, "420x580");
}

fn touch_selector() -> Selector {
    selector(vec![surface("A", 0, (1920, 1080), (0, 0), 1.0)])
}

// region_touch_test.go TestTouchInputSequence.
#[test]
fn touch_sequence() {
    let mut s = touch_selector();
    s.handle(SelectorInput::TouchDown {
        surface: 0,
        id: 1,
        x: 100.0,
        y: 200.0,
    });
    assert!(s.has_touch_point && s.touch_point_id == 1);
    assert!(s.selection.dragging && s.selection.has_selection);
    assert_eq!((s.selection.anchor_x, s.selection.anchor_y), (100.0, 200.0));
    // A second touch point is ignored.
    s.handle(SelectorInput::TouchDown {
        surface: 0,
        id: 2,
        x: 500.0,
        y: 600.0,
    });
    assert_eq!(s.touch_point_id, 1);
    s.handle(SelectorInput::TouchMotion {
        id: 1,
        x: 400.0,
        y: 500.0,
    });
    assert_eq!(
        (s.selection.current_x, s.selection.current_y),
        (400.0, 500.0)
    );
    s.handle(SelectorInput::TouchMotion {
        id: 2,
        x: 900.0,
        y: 900.0,
    });
    assert_eq!(
        (s.selection.current_x, s.selection.current_y),
        (400.0, 500.0)
    );
    s.handle(SelectorInput::TouchUp { id: 2 });
    assert!(s.has_touch_point && s.selection.dragging);
    s.handle(SelectorInput::TouchUp { id: 1 });
    assert!(!s.has_touch_point && !s.selection.dragging);
    assert!(s.selection.has_selection);
}

// TestTouchCancel.
#[test]
fn touch_cancel() {
    let mut s = touch_selector();
    s.handle(SelectorInput::TouchDown {
        surface: 0,
        id: 5,
        x: 50.0,
        y: 60.0,
    });
    assert!(s.has_touch_point && s.selection.dragging);
    s.handle(SelectorInput::TouchCancel);
    assert!(!s.has_touch_point && !s.selection.dragging);
}

// TestTouchUpScrollPhase.
#[test]
fn touch_up_in_the_scroll_phase_does_not_finish() {
    let mut s = touch_selector();
    s.no_confirm = true;
    s.phase = Phase::Scroll;
    s.selection.has_selection = true;
    s.selection.surface = Some(0);
    s.has_touch_point = true;
    s.touch_point_id = 3;
    s.selection.dragging = true;
    let reaction = s.handle(SelectorInput::TouchUp { id: 3 });
    assert!(!s.has_touch_point && !s.selection.dragging);
    assert!(!reaction.finish && !reaction.cancel);
}

#[test]
fn degenerate_selections_reset_and_no_confirm_finishes() {
    let mut s = selector(vec![surface("A", 0, (400, 300), (400, 300), 1.0)]);
    s.handle(SelectorInput::PointerEnter {
        surface: 0,
        x: 10.0,
        y: 10.0,
    });
    s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: true,
    });
    let reaction = s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: false,
    });
    assert!(!s.selection.has_selection, "a 1×1 click resets");
    assert!(!reaction.finish);
    s.no_confirm = true;
    s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: true,
    });
    s.handle(SelectorInput::PointerMotion { x: 60.0, y: 40.0 });
    let reaction = s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: false,
    });
    assert!(reaction.finish);
    assert_eq!(s.selection_device_rect(), Some((0, 10, 10, 51, 31)));
    // Any other button cancels.
    let reaction = s.handle(SelectorInput::PointerButton {
        button: 0x111,
        pressed: true,
    });
    assert!(reaction.cancel);
}

#[test]
fn ctrl_c_copies_or_cancels() {
    let mut s = selector(vec![surface("A", 0, (400, 300), (400, 300), 1.0)]);
    s.handle(SelectorInput::Modifiers {
        shift: false,
        ctrl: true,
        alt: false,
    });
    let reaction = s.handle(SelectorInput::Key {
        name: "c".into(),
        pressed: true,
    });
    assert!(reaction.cancel && !s.copy_only, "nothing to copy");
    s.ctrl_held = false;
    s.selection.surface = Some(0);
    select_rect(&mut s, 10.0, 10.0, 100.0, 100.0);
    s.ctrl_held = true;
    let reaction = s.handle(SelectorInput::Key {
        name: "C".into(),
        pressed: true,
    });
    assert!(reaction.finish && s.copy_only);
}

#[test]
fn moves_stay_on_the_outputs_and_rehome() {
    let mut s = selector(vec![
        surface("A", 0, (400, 300), (400, 300), 1.0),
        surface("B", 400, (400, 300), (400, 300), 1.0),
    ]);
    s.selection.surface = Some(0);
    select_rect(&mut s, 10.0, 10.0, 109.0, 59.0);
    s.active_surface = Some(0);
    s.pointer_x = 50.0;
    s.pointer_y = 30.0;
    s.ctrl_held = true;
    s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: true,
    });
    assert!(s.moving_selection && s.selection.dragging);
    assert_eq!(s.cursor_shape(None), CursorShape::Grabbing);
    // Dragged far right: clamped to the union (800 - 1 - 99), rehomed to B.
    s.handle(SelectorInput::PointerMotion { x: 2000.0, y: 30.0 });
    assert_eq!(s.selection.bounds(), (700.0, 10.0, 799.0, 59.0));
    assert_eq!(s.selection.surface, Some(1));
    s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: false,
    });
    assert!(!s.moving_selection);
}

#[test]
fn shift_squares_and_cursor_shapes() {
    let mut s = selector(vec![surface("A", 0, (400, 300), (400, 300), 1.0)]);
    assert_eq!(s.cursor_shape(None), CursorShape::Crosshair);
    s.handle(SelectorInput::PointerEnter {
        surface: 0,
        x: 10.0,
        y: 10.0,
    });
    s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: true,
    });
    s.handle(SelectorInput::Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
    });
    s.handle(SelectorInput::PointerMotion { x: 110.0, y: 50.0 });
    assert_eq!(
        (s.selection.current_x, s.selection.current_y),
        (110.0, 110.0)
    );
    s.handle(SelectorInput::PointerButton {
        button: BTN_LEFT,
        pressed: false,
    });
    s.handle(SelectorInput::Modifiers {
        shift: false,
        ctrl: true,
        alt: false,
    });
    s.pointer_x = 110.0;
    s.pointer_y = 110.0;
    assert_eq!(s.cursor_shape(None), CursorShape::NwseResize);
    s.pointer_x = 10.0;
    s.pointer_y = 110.0;
    assert_eq!(s.cursor_shape(None), CursorShape::NeswResize);
    s.pointer_x = 60.0;
    assert_eq!(s.cursor_shape(None), CursorShape::Grab);
    assert!(s.show_handles());
    s.phase = Phase::Scroll;
    assert!(!s.show_handles());
    assert_eq!(s.cursor_shape(Some("done")), CursorShape::Pointer);
    assert_eq!(s.cursor_shape(None), CursorShape::Default);
}

#[test]
fn selections_across_outputs() {
    let mut s = selector(vec![
        surface("A", 0, (400, 300), (400, 300), 1.0),
        surface("B", 400, (400, 300), (800, 600), 2.0),
    ]);
    s.selection.surface = Some(0);
    select_rect(&mut s, 300.0, 10.0, 499.0, 109.0);
    assert!(s.spans_outputs());
    let region = s.selected_logical_geometry().expect("a geometry");
    assert_eq!(region.geometry_string(), "300,10 200x100");
    assert_eq!(region.output, "", "no single output");
    assert!(s.extent_touches(1));
    let left = s.render_bounds(0).expect("on A");
    assert!(left.left && !left.right && left.label_text == "200x100");
    let right = s.render_bounds(1).expect("on B");
    assert!(!right.left && right.right && right.label_text.is_empty());
    assert_eq!((right.x, right.w), (0, 199));
}

/// A headless window per surface routing its input to a shared selector, as the canvas windows do.
fn headless(selector: Selector) -> (HeadlessWindow, Rc<RefCell<Selector>>, Rc<RefCell<Reaction>>) {
    let window = HeadlessWindow::new(Size::new(400.0, 300.0));
    let selector = Rc::new(RefCell::new(selector));
    let last = Rc::new(RefCell::new(Reaction::default()));
    let (shared, reactions) = (selector.clone(), last.clone());
    window
        .window()
        .on_input(move |_, event| {
            let reaction = shared.borrow_mut().handle_input(0, event);
            reactions.borrow_mut().merge(reaction);
        })
        .detach();
    (window, selector, last)
}

#[test]
fn headless_input_mapping() {
    let (window, selector, reactions) =
        headless(selector(vec![surface("A", 0, (400, 300), (400, 300), 1.0)]));
    let t = Duration::from_millis;
    window.motion(
        MotionAction::HoverEnter,
        DeviceClass::Mouse,
        Point::new(100.0, 100.0),
        t(1),
    );
    window.motion(
        MotionAction::Down,
        DeviceClass::Mouse,
        Point::new(100.0, 100.0),
        t(2),
    );
    window.motion(
        MotionAction::Move,
        DeviceClass::Mouse,
        Point::new(299.0, 199.0),
        t(3),
    );
    window.motion(
        MotionAction::Up,
        DeviceClass::Mouse,
        Point::new(299.0, 199.0),
        t(4),
    );
    {
        let s = selector.borrow();
        assert!(s.selection.has_selection && !s.selection.dragging);
        // DMS's inclusive floor rule: 200 × 100 device pixels at scale 1.
        assert_eq!(s.selection_device_rect(), Some((0, 100, 100, 200, 100)));
        assert_eq!(
            s.selected_logical_geometry().map(|r| r.geometry_string()),
            Some("100,100 200x100".to_owned())
        );
    }
    assert!(!reactions.borrow().finish);
    let key = |keysym: Keysym, mods: u32, state: KeyState| {
        InputEvent::Key(window.key_event(keysym, mods, state, None, t(5)))
    };
    window.input(&key(Keysym::RETURN, 0, KeyState::Pressed));
    assert!(reactions.borrow().finish);
    // Repeats are ignored, Escape cancels.
    *reactions.borrow_mut() = Reaction::default();
    window.input(&key(Keysym::ESCAPE, 0, KeyState::Repeated));
    assert!(!reactions.borrow().cancel);
    window.input(&key(Keysym::ESCAPE, 0, KeyState::Pressed));
    assert!(reactions.borrow().cancel);
    // The keyboard's modifiers.
    window.input(&InputEvent::Modifiers(hypertk::input::Modifiers {
        depressed: 1 | 4,
        ..Default::default()
    }));
    assert!(selector.borrow().shift_held && selector.borrow().ctrl_held);
    // Ctrl+C on the selection copies.
    *reactions.borrow_mut() = Reaction::default();
    window.input(&key(Keysym::from_char('c'), 4, KeyState::Pressed));
    assert!(reactions.borrow().finish && selector.borrow().copy_only);
}

#[test]
fn headless_touch_and_other_buttons() {
    let (window, selector, reactions) =
        headless(selector(vec![surface("A", 0, (400, 300), (400, 300), 1.0)]));
    let t = Duration::from_millis;
    window.motion(
        MotionAction::Down,
        DeviceClass::TouchScreen,
        Point::new(20.0, 30.0),
        t(1),
    );
    window.motion(
        MotionAction::Move,
        DeviceClass::TouchScreen,
        Point::new(120.0, 80.0),
        t(2),
    );
    window.motion(
        MotionAction::Up,
        DeviceClass::TouchScreen,
        Point::new(120.0, 80.0),
        t(3),
    );
    assert_eq!(
        selector.borrow().selection_device_rect(),
        Some((0, 20, 30, 101, 51))
    );
    window.motion(
        MotionAction::HoverEnter,
        DeviceClass::Mouse,
        Point::new(5.0, 5.0),
        t(4),
    );
    window.mouse(
        MotionAction::Down,
        hypertk::input::Button::Secondary,
        Point::new(5.0, 5.0),
        t(5),
    );
    assert!(reactions.borrow().cancel, "another button cancels");
}
