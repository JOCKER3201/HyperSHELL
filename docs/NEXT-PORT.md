# hyper-shell in Rust: the owner's newest QML changes, carried into P1 to P3

Version 0.0.1. Binding for the four build agents of this part of fleet 3
(`next-core`, `next-frame-dock`, `next-shade-notifications`, `next-p3`) and, in
section 7, for `shell-core`, who owns the crate's shared files. The stubs this
contract wrote are part of it: their public items (names, types, signatures, doc
comments) are as binding as this text. Where something cannot work as written,
implement the closest working form, keep the other owners' files compiling, and
report it under `contract_issues`.

The reference is the QML original's working tree as it is now (`../hyper-shell`,
uncommitted changes included). The change set is the owner's 53 files since the
previous fleet's reference, with the owner's notes on each change (25 entries:
the request, the behaviour, how it was checked, what the Rust port needs); both
were handed to the fleet outside the repositories and are read there, never
copied in. `docs/SHELL.md` (conventions, context, adapters, windows, IPC, dev
hooks, logging, tests) and `docs/SHELL-P3.md` sections 3 to 7 apply unchanged;
the port stays 1:1 (PORT-MAP section 1).

Contents: 1 Scope, 2 Ownership and conventions, 3 Shared mechanisms, 4 Files,
5 Tests, 6 Rig tests, 7 Requests to the shared files, 8 Requests to others,
9 Done.

## 1. Scope

Every changed or new file of the change set except the on-screen keyboard and
the lock screen (`Modules/Keyboard/*`, `Modules/Lock/LockScreen.qml`,
`tests/qml/tst_keyboard_desktop.qml`: architect-p4-shell's contract ports
them), `README.md` (prose; `docs/` here say what they need) and
`Modules/Navigation/qmldir` (no counterpart):

| part | QML / JS | Rust | owner |
|---|---|---|---|
| Core | `Core/ShellState.qml` | `src/core/shell_state.rs` | next-core |
| | `Core/ScreenProfile.qml` | `src/core/screen_profile.rs` | next-core |
| | `Core/Settings.qml` | `src/core/settings.rs` | next-core |
| | `Core/HyprlandDecoration.qml` | `src/core/window_decoration.rs` | next-core |
| | `Core/js/raise.js` (new) | `hyper-shell-logic/src/core/raise.rs` (new) | next-core |
| | `Core/js/profile.js` | `hyper-shell-logic/src/core/profile.rs` | next-core |
| | `Core/js/drawer.js` | `hyper-shell-logic/src/core/drawer.rs` | next-p3 |
| root | `ScreenShell.qml` | `src/screen_shell.rs` (shared) | shell-core (R4) |
| Frame | `Modules/Frame/FrameWindow.qml` | `src/frame/frame_window.rs` | next-frame-dock |
| | `Modules/Frame/EdgePull.qml` (new) | `src/frame/edge_pull.rs` (new) | next-frame-dock |
| | `Modules/Frame/SmallScreenLayout.qml` (new) | `src/frame/small_screen_layout.rs` (new) | next-frame-dock |
| Dock | `Modules/Dock/Dock.qml`, `DockButton.qml` | `src/dock/dock.rs`, `dock_button.rs` | next-frame-dock |
| Wallpaper | `Modules/Wallpaper/Wallpaper.qml` | `src/wallpaper/wallpaper.rs` | next-frame-dock |
| Widgets | `Widgets/TouchDragHandler.qml` (new) | `src/widgets/touch_drag_handler.rs` (new) | next-frame-dock |
| | `Widgets/KeepTouch.qml` (new) | `src/widgets/keep_touch.rs` (new) | next-frame-dock |
| Panel | `Modules/Panel/Panel.qml` | `src/panel/panel.rs` | next-frame-dock |
| Shade | `ShadeScreen.qml`, `ShadeControl.qml`, `QsPager.qml` | `src/shade/shade_screen.rs`, `shade_control.rs`, `qs_pager.rs` | next-shade-notifications |
| | `Modules/Shade/shadeLayout.js` | `hyper-shell-logic/src/shade/shade_layout.rs` | next-shade-notifications |
| Notifications | `SwipeRow.qml`, `NotificationCard.qml`, `HeadsUpScreen.qml`, `Notifications.qml` | `src/notifications/swipe_row.rs`, `notification_card.rs`, `heads_up_screen.rs`, `notifications.rs` | next-shade-notifications |
| AppDrawer | `AppDrawer.qml`, `DrawerWindow.qml`, `DrawerDragZone.qml`, `DrawerContent.qml` | `src/app_drawer/app_drawer.rs`, `drawer_window.rs`, `drawer_drag_zone.rs`, `drawer_content.rs` | next-p3 |
| Recents | `Modules/Recents/RecentsWindow.qml` | `src/recents/recents_window.rs` | next-p3 |
| Navigation | `Navigation.qml`, `NavigationWindow.qml`, `gesture.js` | `src/navigation/navigation.rs`, `navigation_window.rs`, `hyper-shell-logic/src/navigation/gesture.rs` | next-p3 |
| | `Modules/Navigation/NavigationPull.qml` (new) | `src/navigation/navigation_pull.rs` (new) | next-p3 |
| Home | `Modules/Home/Home.qml` | `src/home/home.rs` | next-p3 |
| tests | `tst_raise` (new), `tst_navigation_gesture`, `tst_profile`, `tst_shade_layout`, `tst_drawer` | the logic modules' tests (section 5) | the module's owner |
| tools | `tools/nested.sh` (the keyboard's layer rule) | `xtask` (already there; section 8) | |

Not this fleet's (HyperDE's, in the owner's notes): layers over fullscreen
windows (`layers:allow_new_top_layers_over_existing_fullscreen`), the lone
Super key bound to `shell toggleHome`, the developer options, the runtime's
virtual keyboard patches, the compositor's long-press patches. Only the rig follows
HyperDE's configuration for a fair comparison (section 8).

## 2. Ownership and conventions

**Whole files, one owner each** (paths under `crates/hyper-shell/` unless they
name `hyper-shell-logic`):

| owner | files |
|---|---|
| `next-core` | `src/core/shell_state.rs`, `src/core/screen_profile.rs`, `src/core/settings.rs` (with `settings/testing.rs`), `src/core/window_decoration.rs`; `hyper-shell-logic/src/core/raise.rs`, `hyper-shell-logic/src/core/profile.rs`; `tests/rig_raise.rs` (new) |
| `next-frame-dock` | `src/frame/{mod,frame_window,edge_pull,small_screen_layout}.rs`, `src/dock/{dock,dock_button}.rs`, `src/wallpaper/wallpaper.rs`, `src/widgets/{mod,touch_drag_handler,keep_touch}.rs`, `src/panel/panel.rs`; `tests/rig_frame_panel.rs`, `tests/rig_wallpaper_dock.rs` |
| `next-shade-notifications` | `src/shade/{shade_screen,shade_control,qs_pager}.rs`, `hyper-shell-logic/src/shade/shade_layout.rs`, `src/notifications/{swipe_row,notification_card,heads_up_screen,notifications}.rs`; `tests/rig_notifications.rs` |
| `next-p3` | `src/app_drawer/{app_drawer,drawer_window,drawer_drag_zone,drawer_content}.rs` (with `app_drawer/tests.rs`, `drawer_content/tests.rs`), `hyper-shell-logic/src/core/drawer.rs`, `src/recents/recents_window.rs` (with `recents_window/tests.rs`), `src/navigation/{mod,navigation,navigation_window,navigation_pull}.rs`, `hyper-shell-logic/src/navigation/gesture.rs`, `src/home/home.rs`; `tests/rig_app_drawer.rs`, `tests/rig_navigation.rs`, `tests/rig_home.rs`, `tests/rig_recents.rs` |
| `shell-core` | the shared files: `src/{main,context,shell,screen_shell,ipc}.rs`, `src/core/mod.rs`, `src/services/`, the manifests, `Cargo.lock`, `hyper-shell-logic`'s module lists (`lib.rs`, `*/mod.rs`), its `catalogue/` (the shell's settings keys) |

Nobody edits another owner's file; a builder may add private submodules inside
its own files. The fixes agent's files (its task names them: `tests/common/`,
`rig_shade`, `rig_tiles_*`, `rig_quick_settings`, `rig_dialogs`, `src/dialogs/`,
`src/services/agents*`, `xtask/src/shells.rs`, `hyper-screenshot/src/`) and P4's
and P5's files are not touched (P5's R5 lands in `wallpaper.rs`, which is
next-frame-dock's: section 4.2). Fixtures go under `tests/fixtures/<slug>/`,
test helpers beyond `tests/common` under `tests/<slug>_support/`.

**Stubs.** The contract wrote, with final public signatures:
- complete, kept and tested by their owner: `raise.rs` (every item, from
  raise.js line by line; next-core ports its tests), the new items of
  `profile.rs` (`NAVIGATION_BAR_DP`, `phone_sized`, `cutout_corner_radius`,
  `bottom_band`, `phone_workspace_rule` (since removed: HyperWM has no runtime
  workspace rule, section 3), `bottom_inset`,
  `Profile::navigation_bar_height`), `drawer::holds_keyboard`,
  `gesture::{GESTURE_HEIGHT_DP, TOUCH_SLOP_DP, OVERVIEW_CLOSE_FRACTION,
  shows_overview}`, `shade_layout::tray_alpha`, `ShadeControl::{expansion,
  set_expansion, drag_cancelled, cancel_drag}`, `ScreenProfile::{phone_sized,
  decoration_radius, bottom_inset}`, `ShellState::{toggle_home,
  drawer_holds_keyboard, drawer_keyboard}` (published in `set_drawer_state`),
  `KeepTouch`, and a first implementation of `TouchDragHandler` (section 3.3);
- placeholders that never panic and do nothing yet: `ShellState::
  covered_by_fullscreen` (false), `ShellState::hold_overlay` (records the hold,
  ends no reveal), `ShellState::{reveal_screens, pending_overlays,
  raise_progress, navigation_swipe}` (nothing sets them yet),
  `NavigationPull` (takes nothing), `EdgePull` (makes no window),
  `SmallScreenLayout` (sends nothing).

Each stub item carries `#[allow(dead_code, reason = "contract ...")]`; its owner
removes the attribute from every item it wires (all of them by the end).

**Sequencing.** The crate is one binary: never write a line that names an item
before it exists (check with `grep`, retry each minute). Items that wait for
shell-core's requests (section 7): `raise::*` (R1), the windows' fullscreen
modes and the monitors' workspace names (R2), `ScreenShell`'s new windows (R4).
`Settings::keyboard_modes` and its schema key (R3) are in place already.
Items that one owner adds and another reads exist already (the stubs), so the
four builders start at once.

`ShellState::raise_holds` and `hold_raise` stay until the end of the build
phase: next-shade-notifications moves `shade_screen.rs` to `hold_overlay`
(first thing), next-frame-dock drops the wallpaper test's `hold_raise`; next-core
deletes both items last, only when `grep -rn 'hold_raise\|raise_holds' crates/`
finds nothing outside `shell_state.rs` (else it leaves them and reports).

**Headers.** A changed file keeps its origin header and gets a `PORT:` note for
every Rust-specific decision below; a new ported file starts with its origin
header (`// Ported from hyper-shell (Apache-2.0):` and the QML or JS path, as
the stubs do). Doc comments that describe changed behaviour are rewritten from
the reference's comments.

## 3. Shared mechanisms

### 3.1 The shell over the windows (next-core; read by frame, wallpaper, shade, navigation, recents)

`ShellState` ports ShellState.qml's new state 1:1:
- `raised(screen)` = `is_home(screen) || reveal_screens` contains it (all apps
  and the shade no longer raise; `raise_holds` goes).
- `home_screens` changes only through `go_home`/`leave_home`, which now call
  `sync_raise(screen)`. `toggle_home(screen)` (stub, complete) is the dock's
  home button, the quick swipe (Navigation) and IPC `shell toggleHome`
  (registered right after `home`, before `recents`: the QML's order; the IPC
  test lists it).
- One raise record per screen (private `RefCell<Vec<(String, RaiseRecord)>>`
  in creation order, `{ progress, target, motion: Option<{start, from, to,
  duration, curve}> }`), stepped by a private `FrameAnimation`
  (`raise_frames`, triggered → `step_raises`) on ShellState's clock
  (`self.now()`, so the tests' `set_clock` drives it). `sync_raise`,
  `step_raises`, `raise_settled`, `publish_raise` as in the QML, with
  `raise::motion` and `drawer::ease`. `raise_progress` (pub) is published on
  every step; `desktop_raised` is set true at the start of the way up and false
  when the way down has settled (`set_desktop_raised` stays pub; nothing outside
  ShellState calls it any more).
- Reveals: `PendingOverlay::{Drawer, Shade { panel }}` (stub), `reveal`,
  `end_reveal_if_idle`, `cancel_pending`, `raised_fully`, `needs_reveal`
  (private, or `pub` with the stub's allow if a test of another file needs
  them), wired exactly as the QML: `open_app_drawer` (after `close_others`),
  `toggle_app_drawer` (a pending drawer cancels), `open_shade`, `toggle_shade`
  (a pending shade cancels), `close_all` (cancels every pending overlay),
  `set_drawer_state` (closed → `end_reveal_if_idle`), `hold_overlay` (off →
  `end_reveal_if_idle`).
- `overlay_has_keyboard` reads `drawer_holds_keyboard(screen)` instead of
  "all apps not closed".
- HyperWM's events (the raw-event handler): `activewindowv2` with a window and
  `workspacev2` leave home on the monitor focused as of the event (as now);
  `Event::OpenWindow { workspace, .. }` leaves home on every screen of
  `raise::screens_showing(monitors, workspace, focused)` with `monitors` from
  `HyperwmState::monitor_places` names and the new
  `active_workspace_names` (R2), `focused` =
  `event_focused_monitor().unwrap_or_else(focused_screen)`. QML's
  `Hyprland.refreshToplevels()` on `fullscreen`, `openwindow`, `closewindow`,
  `movewindowv2`, `workspacev2`, `focusedmonv2`, `changefloatingmode` has no
  counterpart: hypertk-svc-hyperwm re-fetches clients and workspaces on the
  window events and workspaces and monitors on the workspace and focus events
  by itself (`dirty_for`); a `PORT:` note says so.

As reviewed (review-next): `end_reveal_if_idle` also counts the shade as out
while `shade_screen` is the screen. The QML's `raiseSettled` opens a pending
shade and ShadeScreen's hold (`onShownChanged: holdOverlay`) is in place before
its `endRevealIfIdle` runs; HyperTK runs on-change handlers in the settle step
of the batch (the frame's tick is one), after `raise_settled`, so without it
the reveal ended under the shade it was for and the shell went back while the
shade opened. Tests: `the_pending_shade_opened_in_a_frames_batch_keeps_the_shell_up`
and the rig test `the_shade_over_a_fullscreen_window_keeps_the_shell_up_while_it_is_open`.

Readers: FrameWindow and Wallpaper take `desktop_raised` (layer) and
`raise_progress` (scale `raise::scale_at`, opacity `raise::opacity_at`, about
the centre: `Item::transform_origin = TransformOrigin::Center`); RecentsWindow
waits `raise::DURATION_MS` (300) before its fade (was 150); ShadeScreen holds
with `hold_overlay`; Navigation calls `toggle_home`.

### 3.2 Covered by a fullscreen window (next-core; R2)

`covered_by_fullscreen(screen)` (tracked) = `raise::covered(windows,
active_workspace_id)`: the screen's active workspace id from
`HyperwmState::monitor_places`, `windows` from `HyperwmState::clients`
(`ClientInfo::workspace`) with each window's HyperWM internal fullscreen mode
(`j/clients` `fullscreen`): R2's `HyperwmState::fullscreen_modes` (address →
mode; a missing entry is 0). SHELL-P5.md's R3 (`client_states`) carries the
same mode for P5's rule; next-core reads `fullscreen_modes` only. QML's
`activeWorkspace.hasFullscreen` test before it is only a shortcut: both models
come from the same re-fetch, so `covered` alone gives the same answer (`PORT:`
note). No monitor, or a workspace id of -1: false. The stub returns false until
R2 has landed.

### 3.3 TouchDragHandler (next-frame-dock; used by everyone)

Rust API (stub, first implementation in place):
`TouchDragHandler::new(item: &Item, hyperwm: &Rc<HyperwmState>) ->
Rc<TouchDragHandler>`; `pub drag: DragHandler` (HyperTK's, target none, devices
`DeviceSet::TOUCH`; users set `enabled`, `x_axis`, `y_axis`, `drag_threshold`
on it and read `active`, `centroid`, `active_translation`, `translation`,
`velocity` as the QML reads the inherited properties); `pub lifting:
Memo<bool>`; `pub last_scene: Memo<Point>` (window coordinates); `pub lifted:
Signal<(f64, f64)>` (velocity x, y in logical px per ms, `drawer::velocity` of
`drawer::add_sample`'s history); `pub cancelled: Signal<()>`;
`scene_position()` and `scene_press_position()` (QML `centroid.scenePosition`,
`scenePressPosition`).

How it tells the ends apart in HyperTK (no `canceled` signal, no grab
transitions on `DragHandler`): a passive handler on the same item sees every
event before dispatch (hypertk-input's `Dispatcher::dispatch` observes first),
so it sees the finger's `Up` while the drag is still active; the drag ending
without that `Up` (an ancestor's handler took the gesture, the compositor
cancelled the touch, the item went away) is a cancel. The end is settled at
once (Qt needs `Qt.callLater`); `lifting` is true only during the settling. The
passive handler's touch `Down` while the drag is enabled and inactive
dispatches `CANCEL_LONG_PRESS_DISPATCH` (QML: `onGrabChanged` GrabPassive).
The stub's smoke test (`a_lift_a_cancel_and_a_mouse_are_told_apart`) passes;
next-frame-dock adds, on headless windows (`hypertk::testing`): a lift with its
velocity (the samples are stamped with `now_ms()`, as the QML's `Date.now()`;
give the handler a private replaceable clock, as ShellState's `set_clock`, so
that the expected velocity is `drawer::velocity` of the fed samples), a
gesture taken by an ancestor's `DragHandler` past its threshold (cancel, never
a lift), a drag that never passed the threshold (neither signal), a disabled
handler (no dispatch).

Uses (the QML's `onActiveChanged`/`onCentroidChanged`/`onLifted`/
`onCancelled`, with `enabled: ... || active || lifting` where the QML has it):
Panel's pull, ShadeScreen's sheet, the Dock's drag, the frame's side band,
DrawerDragZone, SwipeRow, QsPager (its own DragHandler in the QML: in Rust a
`TouchDragHandler`, `lifted` → `end_swipe(pages::SWIPE_FRACTION)`, `cancelled`
→ `go_to(current_page, true)`; the extra cancel-long-press dispatch is what the
shade window's KeepTouch sends anyway). Units: `lifted` gives px per ms;
`ShadeControl::end_drag` takes px per s (×1000, as the QML); the sheet's
`settles_open` takes dp per s (`vy * 1000 / px_per_dp`); `end_drawer_drag`
takes px per ms.

### 3.4 KeepTouch (next-frame-dock)

`KeepTouch::new(parent: &Item, hyperwm: &Rc<HyperwmState>) -> KeepTouch`
(complete): a child filling `parent`, made last, with a passive `PointHandler`
(fingers and pens) whose `pressed` dispatches `CANCEL_LONG_PRESS_DISPATCH`. In
the frame's content (FrameWindow), the shade window's content (ShadeScreen,
after everything else) and the heads-up window's content (HeadsUpScreen).
RecentsWindow does not use it: its press already dispatches, now for every
finger (section 4.4).

### 3.5 NavigationPull (next-p3; made by the frame and by P4's keyboard window)

A QML item over the dock whose DragHandler takes no touch before it drags has
no HyperTK equivalent: in HyperTK the item answering a press becomes its target
and hides it from what lies below, and only an ancestor may take a gesture over
(dock.rs puts its drag on the buttons' ancestor for that reason). So:
`NavigationPull::new(shell: &Shell, host: &Item, screen_name: &str) ->
Rc<NavigationPull>` attaches a custom `hypertk::handlers::Handler` to `host`
(the window's content item, an ancestor of the dock, the keys and the bands)
that, for a finger or a pen going down inside `zone` (host coordinates, the
QML item's x/y/width/height) while `enabled`:
- on the press, watches without taking (answers `Take` only when it is the
  target itself, i.e. nothing below took the press, as the QML's passive grab
  ends up), and dispatches `CANCEL_LONG_PRESS_DISPATCH`;
- past `slop` (distance from the press, `Math.hypot`; the QML's
  `dragThreshold: Math.ceil(slop)`) takes the gesture over (`intercept` → true;
  the descendants get `cancel`, as the QML's `grabPermissions` take over from
  items and from handlers of either type) and sends
  `begin,SCREEN,STAMP,X0,Y0` with the press point in screen coordinates (host
  point + `window_x`, `window_y`) and `move,STAMP,DX,DY` at the current point;
  every later move a `move`; the lift `end,STAMP,DX,DY` at the last point; a
  cancel (compositor, an ancestor, the item gone) `cancel`; all through
  `shell.shell_state.navigation_swipe`. `STAMP` = `now_ms()` modulo
  4294967296, written as a JS number (`js::number_to_string`).
- played fingers: with `played_surface` non-empty, `drawer_pointer_played` for
  that screen and surface does what NavigationPull.qml's `Connections` does
  (press, move past `slop` → begin and moves, release → end, cancel → cancel).
- `pulling` is true from the take-over to the end.
The frame: zone `(0, height − h, width, h)` with `h = min(height,
max(bottom_band, dp(gesture::GESTURE_HEIGHT_DP)))`, `played_surface`
"navigation", `slop` `dp(gesture::TOUCH_SLOP_DP)`, `enabled` `!carries_icon &&
!locked`. Navigation subscribes to `navigation_swipe` and calls
`handle(&data)` (the QML's second `Connections`). next-p3 tests it on a
headless window with a child item that takes presses (a tap reaches the child;
a pull past the slop sends begin/move/end with the expected numbers and cancels
the child; a compositor cancel sends "cancel").

As built (next-p3): the handler is non-passive and answers `intercept` while a
descendant has the press (`Down`: it watches; the first move past `ceil(slop)`
from the press takes the gesture over) and `handle` when the host is the target
itself, so the press it watched through `intercept` is not dispatched twice.
`STAMP` is `now_ms()` truncated to whole milliseconds (`Date.now()` is an
integer) modulo 2^32. Two additions with no QML line of their own, both what
Qt does to the QML's handler: `enabled` turning false while it pulls sends
"cancel" (a disabled item's handler loses its grab), and dropping the
`NavigationPull` detaches its handler from the host (the QML item's
destruction). Its tests: a tap reaching the child and keeping the finger, a
pull past the slop (begin, moves, end at the last point, the child's press
cancelled), a take-over before a child's drag of the same threshold, a
compositor cancel, disabled and mouse presses, played fingers, the detach.

### 3.6 EdgePull and SmallScreenLayout (next-frame-dock; made by screen_shell, R4)

`EdgePull::new(shell, profile) -> Result<Rc<EdgePull>, hypertk::Error>`,
`close()`, `pub shown: Memo<bool>` (complete: `inputs.touch && !locked &&
covered_by_fullscreen && !raised`), `press_y`, `pulled`. The window (overlay,
anchors top/left/right, size height `max(1, round(top_band))`, exclusive zone
-1, keyboard none, namespace `NAMESPACE`, transparent, `window.visible()`
bound to `shown`) is made in `new` (none on a headless context); an exclusive `PointHandler`
(devices all: the strip takes the pixels for pointers too) gives the press:
`pulled = false`, `press_y` = the point's y for `DeviceClass::{TouchScreen,
Stylus}` else -1, and a finger's press dispatches `CANCEL_LONG_PRESS_DISPATCH`;
a move with `press_y >= 0`, not yet pulled and `y − press_y >=
dp(drag_motion::TOUCH_SLOP_DP)` sets `pulled` and calls
`shell_state.open_shade(screen, "notifications")`; release and cancel set
`press_y = -1`.

`SmallScreenLayout::new(shell, profile) -> Rc<SmallScreenLayout>`, `apply()`,
`pub phone_sized: Memo<bool>`: `apply()` returns without a phone-sized screen
or a name. The phone layout was a runtime workspace rule (`m[NAME]`, monocle,
no gaps), sent at construction, on every change of `phone_sized` and on
`Event::ConfigReloaded`. The shell has no embed call for a runtime workspace rule
(the rules come from the `workspace_rules` list of `hyperwm.lua`, which only the settings write), so inside HyperWM the layout is a set of output
overrides: `apply()` calls contract 1.6's `Host::set_output_overrides` with
`OutputOverrides { layout: monocle, gaps_in: 0, gaps_out: 0 }` on a phone-sized
output and clears them (`None`) when the output stops being phone-sized or the
screen goes (docs/SHELL-P7.md section 6). This contract's first build sent
nothing and logged once per screen that the layout was not applied, because
contract 1.5 had no such call; that wording and its constant are gone.

## 4. Files

Each entry: what changes (the reference's diff is the specification; this
lists the Rust names and decisions), then the tests.

### 4.1 next-core

**`hyper-shell-logic/src/core/raise.rs`** (raise.js, new): complete in the stub
(`DURATION_MS` 300, `CURVE_UP`/`CURVE_DOWN`, `START_SCALE` 0.9, `RETURN_MS` 150,
`clamp01`, `scale_at`, `opacity_at`, `motion` → `drawer::Motion`, `FrameLayer`
with `name()`, `frame_layer(up: bool, covered: bool)`, `CoverWindow`,
`covered`, `MonitorWorkspace`, `screens_showing`). Tests: tst_raise's 6 (section
5); needs R1.

**`hyper-shell-logic/src/core/profile.rs`** (profile.js): the stub's new items
are complete; next-core changes `work_area` (bottom = `bottom_inset(bands,
inset)` + the dock), `keyboard_band` (`y = height − inset`), `drawer_geometry`
(`drawer_bottom = height − bottom_inset(bands, keyboard_inset)`), the comments
of the frame (the handle's band) and of `CORNER_RATIO` ("never less round"), and
ports the tests (section 5).

**`src/core/screen_profile.rs`** (ScreenProfile.qml): `phone_sized`,
`decoration_radius` (QML `int`: truncated), `bottom_inset` are in the stub;
`frame_radius` becomes `profile::cutout_corner_radius(decoration_radius,
decoration.rounding, layout.frame_radius, metrics.scale)`; `bottom_band`
becomes `profile::bottom_band(frame_thickness, touch_first,
layout.navigation_bar_height)` (`bands.bottom` follows); doc comments as the
QML's. Tests: `frame_scale_and_hyperwm_corners_shape_the_frame` (concentric
with rounding > 0, the frame's own radius with rounding 0, no gaps on a
phone-sized screen), a new test for the handle's band on a touch-first
frameless screen and none with a pointer, `bottom_inset` with the keyboard;
`the_keyboard_inset_moves_the_work_area_and_a_bottom_dock_gives_way` follows
the keyboard lying over the band.

**`src/core/window_decoration.rs`** (HyprlandDecoration.qml): the
`cutout_radius` memo goes (ScreenProfile computes it per screen); its tests
assert the three values instead; the doc comment as the QML's ("with the
screen's own gaps: none on a phone-sized screen").

**`src/core/settings.rs`** (Settings.qml): done in the contract phase by the P4
contract together with R3: `pub keyboard_modes: Prop<BTreeMap<String, String>>`
(key `keyboard-modes`, `a{ss}`, default `{}`; per output "docked" or
"floating", docked when absent; only the Keyboard and Lock modules write it),
in `build` after `keyboard-positions`. (The contract also touched the
settings.json migration, `schema_tests::KEYS`, the `variants` map and the
migration test; all of them are gone: there is no migration, and the key lives
in the shell's catalogue, docs/SHELL.md section 11.) next-core keeps it, checks
it against Settings.qml and runs its tests.

**`src/core/shell_state.rs`** (ShellState.qml): section 3.1 and 3.2. Fields
(stub): `reveal_screens: Prop<BTreeSet<String>>`, `pending_overlays:
Prop<BTreeMap<String, PendingOverlay>>`, `overlay_holds`, `raise_progress`,
`drawer_keyboard`, `navigation_swipe: Signal<String>`; `PlayedPointer::surface`
also "navigation" and "edge". Tests to update:
`all_apps_opens_and_closes_by_launcher3s_motions_on_a_phone` (all apps no
longer raises), `home_raise_and_keyboard_holds` (`hold_overlay`, no raise by
holds), `hyperwm_events_end_home` (plus `openwindow` on the screen showing its
workspace, and on the focused one when none does),
`the_shell_target_answers_every_function` (`toggleHome(): void` third). New
tests (expected values from ShellState.qml and raise.js): the way up and down
on the clock (300 ms, emphasized decelerate/accelerate, `desktop_raised` from
the start up to the end down, a way cut short turning back from where it is);
`toggle_home`; a reveal over a covered screen (`open_app_drawer` and
`open_shade` wait, open once the way up has settled, the reveal ends after all
apps settled closed and after the shade's hold is released; toggling or
`close_all` while pending cancels); `covered_by_fullscreen` (mode 2 on the
active workspace only; mode 1 and other workspaces do not);
`drawer_holds_keyboard` through a drag from closed (tst_drawer's sequence on
ShellState); `overlay_has_keyboard`.

### 4.2 next-frame-dock

**`src/widgets/touch_drag_handler.rs`**, **`src/widgets/keep_touch.rs`**:
sections 3.3 and 3.4.

**`src/frame/frame_window.rs`** (FrameWindow.qml):
- `up` (`desktop_raised[screen]`), `raise_progress`, `covered`
  (`covered_by_fullscreen`), `grows_in` (= `up`), `return_fade: Prop<f64>` (1);
  on `up` turning true the return animation stops and `return_fade` = 1; on
  `up` turning false while not covered `return_fade` = 0 and a
  `PropertyAnimation` to 1 in `raise::RETURN_MS` (OutCubic) restarts.
- the layer: `frame_layer` becomes `raise::frame_layer(up, covered)` mapped to
  `Layer::{Overlay, Bottom, Top}` (replace the pub `frame_layer(shell_state,
  screen)` by `frame_layer(up: bool, covered: bool) -> Layer`).
- `remapping: Prop<bool>`: on `covered` turning true while not `up`, true and
  a 0 ms `Timer` restarted that sets it false; `window.visible()` bound to
  `!remapping` (HyperTK destroys and remakes the surface, now in the Bottom
  layer). `PORT:` note: HyperTK's `LayerWindow` commits a prop change with
  its next frame too, so the frame waits in the Bottom layer as the QML does.
- the band's shader, the panel and the dock move into a `face` item (fills the
  window, `TransformOrigin::Center`, `scale` = `grows_in ? scale_at(p) : 1`,
  `opacity` = `grows_in ? opacity_at(p) : return_fade`).
- `dock.home_requested` → `shell_state.toggle_home(screen)`.
- `NavigationPull` on the content item (section 3.5), outside the face.
- the side band: an item at `x = on_right ? width − right_band : 0`, `y =
  top_band`, width `on_right ? right_band : left_band`, height `max(0, height −
  top_band − bottom_band)`, visible while the dock is on the right
  (`dock_right`; `on_right` = the dock's rect centre right of the middle), with
  a `TouchDragHandler` (`enabled` `!carries_icon || active || lifting`, y axis
  off, `drag_threshold` `ceil(dock's swipe slop)`) feeding
  `dock.pointer_press/move/release/cancel` with scene points; played "edge"
  fingers → `pointer_press` / `pointer_move` / otherwise `pointer_release`.
- `KeepTouch` last on the content item.
- doc comments as the QML's (the handle's band, the layers, the growing in).
Tests: `layer_follows_raised` becomes the four layers of `(up, covered)`; new:
the face's scale and opacity follow `raise_progress` while up; the return fade
over windows that are not fullscreen; the remap on first cover (visible false,
then true after the timer); the home button reaches `toggle_home`; a played
"edge" finger drives the dock's pull.

**`src/frame/edge_pull.rs`**, **`src/frame/small_screen_layout.rs`**: section
3.6. Tests: `shown` from its four inputs; a played or synthetic finger press,
move past the slop → `open_shade` once, a mouse press does nothing; the rule's
headless adapter's requests (`take_requests`) stay empty on a phone-sized
screen and on a larger one (the layout is set through the host's output overrides,
not a request).

**`src/dock/dock.rs`** (Dock.qml): `buttons` 3 (0 in tablet mode); a third
header button `home` (`DockAction::Home`, slot 2: `x = vertical ? padding : 2 ×
slot`, `y = vertical ? 2 × slot : padding`, pressed while `pressed_key ==
"home"`); `entry_at` and `hit_by_key` know "home"; `home_requested: Signal<()>`;
`pointer_cancel()` (dragging false, `swipe_cancel`, if it dragged
`end_drawer_drag(screen, 0)`); the drag becomes a `TouchDragHandler` (`enabled`
`(!drag_here && !pointer_on_item) || active || lifting`; `lifted` →
`pointer_release(last_scene)`, `cancelled` → `pointer_cancel()`). Tests: the
three buttons' hits and names, a played tap on the home button, the cancel.

**`src/dock/dock_button.rs`** (DockButton.qml): `DockAction::Home`; `name`
"Home"; `home_requested`; `open()` sends it; the apps icon only for `AllApps`;
the home icon: a circle `16.667 × unit` wide (`unit = width × 0.55 / 24`),
radius half of it, `theme.secondary_container_text`, centred. Tests: the
name test (`qsTr("Home")`), the signal.

**`src/wallpaper/wallpaper.rs`** (Wallpaper.qml): `raised` becomes a `Memo` of
`desktop_raised[screen]`, `raise_progress` a `Memo`; `raise_wanted`,
`update_raise`, `raise_animation`, `lower_animation` and the call of
`set_desktop_raised` go; `raised` turning false clears `taking_keyboard`; `home`
turning true sets `taking_keyboard` and restarts the keyboard timer (no longer
only while raised); the face gets `TransformOrigin::Center`, `scale` = `raised
? scale_at(p) : 1`, `opacity` = `raised ? opacity_at(p) : 1`;
`pointer_cancel`: `shade_pull::cancel` → if `pulled` and
`shade_control.drag_screen == screen` → `shade_control.cancel_drag()`;
`swipe_cancel` → if `dragged` → `end_drawer_drag(screen, 0)`. Tests:
`going_home_fades_in_over_the_windows_and_leaving_fades_out_then_lowers` and
`raised_again_while_fading_out_it_fades_back_in` become the face following
`raise_progress` and the layer following `desktop_raised`;
`keyboard_rules_follow_home_and_the_overlays` without `hold_raise`; a cancelled
pull closes the shade and settles all apps with no speed.
Also SHELL-P5.md's R5 (the video wallpaper's view in the face, over the image
loader and under the icons; the loader's `active` and the window's `color`
follow `video.covering`), applied by next-frame-dock in this file exactly as
SHELL-P5.md section 13 writes it, and only once `ShellContext::video_wallpaper`
exists and `VideoWallpaper::new`, `VideoWallpaper::view` and `IdlePolicy::new`
hold no `todo!()` (check with `grep`, retry; at the end report it if they still
do). Its tests: a headless wallpaper window with the video wallpaper's
in-memory settings `enabled` true has its loader inactive and a transparent
window colour, false the image as before (expected values from R5's text).

**`src/panel/panel.rs`** (Panel.qml): the tray's opacity =
`shade_layout::tray_alpha(shade_control.expansion[screen] or 0)`, visible while
opacity > 0; the pull becomes a `TouchDragHandler` (x axis off; active and the
shade not open → `begin_drag`; `active_translation` while active and dragging
here → `move_drag(y)`; `lifted(_, vy)` → `end_drag(vy × 1000)` when dragging
here; `cancelled` → `cancel_drag()` when dragging here); the header's `PORT:`
note about HyperTK's release velocity goes. Tests: the tray's opacity and
visibility at expansion 0, 0.5, 1; a lift and a cancel of the pull.

**As built (next-frame-dock).**
- `TouchDragHandler`: HyperTK's dispatch never lets an ancestor take a gesture
  from a drag that is already active (an active `DragHandler` answers
  `Response::Exclusive`, after which no ancestor intercepts), so "a gesture
  taken by an ancestor's `DragHandler`" can only happen before this drag turns
  active: it then gets neither signal, as the QML handler that never turned
  active. `cancelled` comes from the compositor's cancel and from an item
  destroyed mid-drag (its next event cancels the gesture). The handler has a
  private replaceable clock (`set_clock`, tests only) that stamps the samples.
- `Dock::swipe_slop()` (pub, tracked: `swipe.slop`) is added for the frame's
  side band (`dragThreshold: Math.ceil(dock.swipe.slop)`).
- `FrameWindow` gains the pub members `up`, `raise_progress`, `covered`,
  `grows_in`, `return_fade` and `remapping`; the return fade's
  `PropertyAnimation` runs on the window's frame clock.
- `WallpaperWindow::raise_wanted` is gone; `raised` is a `Memo`,
  `raise_progress` is new.
- `EdgePull`: the `MouseArea` is an item over the window's content with the
  exclusive `PointHandler`, attached by a private `attach` so that the tests
  put it on a headless window; a headless context makes no window.
- SHELL-P5.md's R5 is applied as written (the view is made before the
  window's `color` memo, which reads its `covering`, and added to the face
  after the loader); its test is `the_video_wallpaper_covers_the_image`.
- The rig test of the home button moves the pointer by 3 px before its second
  click: in the rig a press at the very place of the last one, with no motion
  since the frame went into the overlay layer, does not reach the shell (the
  cause is not known; a click elsewhere on the dock at home works).

### 4.3 next-shade-notifications

**`hyper-shell-logic/src/shade/shade_layout.rs`**: `tray_alpha` in the stub;
the test (section 5).

**`src/shade/shade_control.rs`**: complete in the stub (`expansion`,
`set_expansion`, `drag_cancelled`, `cancel_drag`); a test of both.

**`src/shade/shade_screen.rs`** (ShadeScreen.qml): `frame_hidden` =
`covered_by_fullscreen(name) && !desktop_raised[name]`; expansion changes also
`shade_control.set_expansion(name, expansion)`; `shown` →
`hold_overlay(name, "shade", shown)`; on close (the QML's destruction)
`set_expansion(name, 0)` and `hold_overlay(name, "shade", false)`;
`drag_cancelled(screen)` for this screen while not open → `settle(0)`; the
sheet's drag becomes a `TouchDragHandler` with `moved` (this drag's
`active_translation.y`, kept for the end) in place of the `persistent`
accumulation (the header's `PORT:` note changes): active → `moved = 0`, stop the
animation; `active_translation` while active → `moved`, and the close
expansion when it is negative and quick settings are not expanded; `cancelled`
→ `settle(1)`; `lifted(_, vy)` → the QML's decision with `vy × 1000 /
px_per_dp` and `moved`; `KeepTouch` last in the window. Tests:
`a_fullscreen_window_hides_the_frame_and_the_shade_draws_its_surface` (through
`covered_by_fullscreen`: set the window's mode as section 3.2 reads it, or `raise_progress`/
`desktop_raised` to show it lifted); the fixture's `raised` helper reads
`overlay_holds`; expansion published and reset; a cancelled panel drag closes
a shade being pulled; a cancelled sheet drag leaves it open.

**`src/shade/qs_pager.rs`** (QsPager.qml): the swipe becomes a
`TouchDragHandler` (section 3.3): `lifted` → `end_swipe(SWIPE_FRACTION)`,
`cancelled` → `go_to(current_page, true)`. Test: a cancel goes back to the
page.

**`src/notifications/swipe_row.rs`** (SwipeRow.qml): `swipe_down_enabled:
Prop<bool>`; `touched: Memo<bool>` (`drag.active || lifting || tap.pressed`);
`pulled_down: Signal<()>`; `swipe_axis` (private: "", "x", "y") chosen on the
first `active_translation` and kept; y axis enabled for up or down; a pull down
past `dp(16)` emits `pulled_down` once (`pulled_down_now`); the drag becomes a
`TouchDragHandler` (`enabled` `(!leaving && touch_enabled) || active ||
lifting`); `cancelled` → springs back (offsets 0); `lifted` → after a pull down
springs back, else the existing release. Tests: the axis kept, the pull down,
a cancel dismisses nothing.

**`src/notifications/notification_card.rs`**: `swipe_down_enabled` bound to
`heads_up`.

**`src/notifications/heads_up_screen.rs`**: `card_touched: Prop<bool>`, `held:
Memo<bool>` (hovered, touched or menu shown) → `manager.set_hovered(held)`;
a new entry clears `card_touched` too; the card's `pulled_down` →
`manager.finish(entry)` and `shell_state.open_shade(screen,
"notifications")`; `touched` → `card_touched`; `KeepTouch` in the window.
Tests: `the_menu_holds_the_pop_up_and_goes_with_the_card` plus a touched card
holding, a pull down opening the shade.

**`src/notifications/notifications.rs`**: `reschedule` returns while
`hovered`; `set_hovered(true)` also stops the hand-off, `set_hovered(false)`
restarts the timeout and reschedules. Tests: `hovering_holds_the_pop_up` plus
the hand-off held and resumed.

As built (next-shade-notifications): QsPager.qml keeps its own `DragHandler`
and passes Qt's `centroid.velocity.x` (px/s) to `endSwipe`; the Rust pager's
`TouchDragHandler` gives no velocity while it moves, so the release takes
`lifted`'s velocity × 1000 (px/s, the speed of the last 100 ms) and the moves
keep the last known one (0), as before; the pager's own touch-press dispatch is
left to the shade window's `KeepTouch`. SwipeRow's release keeps its own
smoothed speed (as the QML's `onLifted`), not the handler's. The tests that
depend on a release speed stamp the handler's samples with the events' times
(`TouchDragHandler::set_clock`). `ShadeControl`'s file-wide `allow(dead_code)`
went (every item is used).

### 4.4 next-p3

**`hyper-shell-logic/src/core/drawer.rs`**: `holds_keyboard` in the stub; the
test (section 5).

**`hyper-shell-logic/src/navigation/gesture.rs`**: the stub's constants and
`shows_overview`; `predicted` and `release` get a last parameter
`screen_height: Option<f64>` (JS `screenHeight`, `?? 0`), with the new rules (a
swipe up shorter than `MIN_UP_DISTANCE` is none; from the open overview recents
only past `OVERVIEW_CLOSE_FRACTION × max(1, screen_height or 0)` or on an
upward fling faster than `FLING_SPEED`); the existing tests pass `None`.

**`src/navigation/navigation.rs`** (Navigation.qml): `wants_live_tile` and
`overview_held_back` (`Prop<bool>`, pub as the QML properties); begin sets
`wants_live_tile = !overlay_open_on`, `live_tile = false`,
`overview_held_back = false` and no longer begins the overview; `follow`
begins it once `wants && !live && shows_overview` (then `live_tile`), sets
`overview_held_back = wants && !live && follows`, passes
`Some(screen_height / px_per_dp)` to `predicted` and `release`; `finish`'s
home: `overlay_open && is_home` → `close_all`, else `!live` → `toggle_home`;
after: `live_tile`, `wants_live_tile` false, `overview_held_back` false unless
the outcome was home; subscribes to `shell_state.navigation_swipe` →
`handle`. Tests: `a_fast_swipe_up_goes_home_and_without_the_live_tile_brings_the_desktop`
(home via `toggle_home`; a second quick swipe brings the windows back), the
overview starting only past the slop at an ordinary pace, a quick swipe with
all apps open at home closing it and staying home, `navigation_swipe` events
handled as the compositor's.

**`src/navigation/navigation_window.rs`**: `shows_card` also
`!overview_held_back`; the handle stands still (`dp(large ? 220 : 108)` ×
`dp(4)`, no `pulse`, no `PULSE_MS`, no behaviour); the band comment. Tests:
`the_handle_is_108_or_220_dp_and_grows_with_the_pulse` and
`the_pulse_grows_in_150_ms_while_swiping_here` become "the handle never
changes during a swipe"; the card hidden while held back.

**`src/navigation/navigation_pull.rs`**: section 3.5.

**`src/app_drawer/app_drawer.rs`** (AppDrawer.qml): `drag_surface` knows the
frame's surfaces at the edges: `pub fn drag_surface(geometry:
&DrawerGeometry, frame: &DragFrame, x, y) -> &'static str` with `pub struct
DragFrame { width, height, top_band, bottom_band, left_band, right_band,
dock_vertical: bool, gesture_height }` (`gesture_height` =
`dp(GESTURE_HEIGHT_DP)`): `pull_zone = max(bottom_band, gesture_height)`;
"navigation" when `y >= height − pull_zone && (y >= height − bottom_band ||
inside(dock))`; else "dock", "drawer", "desktop" as now; else "edge" when
`dock_vertical && y >= top_band && y < height − bottom_band` and `x >= width
− right_band` (dock centre right of the middle) or `x < left_band`; else "".
The doc of `drag` names the new surfaces. `key`: AppDrawer.qml still reads
`window.open`, which DrawerWindow.qml no longer has (QML: undefined, so every
`appdrawer key` answers "all apps is not open"); the Rust hook keeps working on
the drawer's state (opening, open or dragging: the old `open`) and the result
reports the reference's slip. Tests: `drag_surface_follows_the_drawer_geometry`
plus the navigation and edge zones.

**`src/app_drawer/drawer_window.rs`**: `open` gives way to `holds_keyboard:
Memo<bool>` (`shell_state.drawer_holds_keyboard(screen)`); `window_keyboard`
takes it; the doc as the QML's. Test:
`the_keyboard_is_exclusive_while_open` → while it holds the keyboard (a drag
from closed does not take it).

**`src/app_drawer/drawer_drag_zone.rs`**: `pointer_cancel()` (mode "",
`swipe_cancel`, if it dragged `end_drawer_drag(screen, 0)`); the handler becomes
a `TouchDragHandler` (`enabled` `(takes_drags || active || lifting) &&
!stand_aside`, `lifted` → `pointer_release(last_scene)`, `cancelled` →
`pointer_cancel`). Test: a cancel settles with no speed.

**`src/app_drawer/drawer_content.rs`**: `zones_aside` also while the folder is
open, the menu is open, or the pointer is down on a swallowed press; the list
not interactive while the folder or the menu is open. Tests in
`drawer_content/tests.rs`.

**`src/recents/recents_window.rs`**: `home_fade_timer` interval
`raise::DURATION_MS`; the press state gets `tracking` (a press taken while not
blocked; moves and the release of an untracked press do nothing; cancel clears
it) and `caught_row` (`scroller` running or more than 1 px from its target at
the press; its release only stops the row); every finger's press dispatches
`CANCEL_LONG_PRESS_DISPATCH`, the long press starts only on a window. Tests:
`a_swipe_home_goes_home_shrinks_and_fades_out_after_150_ms` → after 300 ms; a
tap on the moving row opens nothing; a press ignored while settling does
nothing.

**`src/home/home.rs`** (Home.qml): IPC `addToDesktop(output: string, appId:
string): string`, registered right before `place`, working without
HYPER_SHELL_DEV: "the settings are not read yet" (`!home_items.ready`),
"unknown app APPID" (`entry_of` none), the screen ("" → focused), "no screen
NAME" (`window_for` none), "already on the desktop" (an item of the app in
the desktop container), "no free place on the desktop"
(`home_grid::first_free_cell(&placements, columns, rows, None)` none), else
`place_app(app, &Where { container: Container::Desktop, output, col: Some(col),
row: Some(row), .. })` non-empty → "placed", else "not placed". `home state` already has the dock's rect. The
doc's function count (seventeen). Tests: every answer but "not placed", which
the IPC flow cannot reach (the cell it asks for is the grid's first free one,
which `place_app` always takes; the branch stays, 1:1 with the QML).

## 5. Tests in hyper-shell-logic

Ported with the same data and expectations (PORT-MAP section 2); count from the
`test result:` lines.

| QML test file | change | Rust |
|---|---|---|
| `tst_raise.qml` (new) | 6: scaleAndOpacityFollowTheProgress, returnFadeIsShort, motionTakesItsPartOfTheTime, frameLayer (`undefined, undefined` → `false, false`), onlyFullscreenModeCovers (the null entry has no counterpart; `{workspace: 1}` is `fullscreen: 0`), openedWindowShowsWhereItsWorkspaceIs | `logic::core::raise` (next-core) |
| `tst_profile.qml` | +5: phoneSized, noFrameKeepsABandForTheHandle, cutoutCornersAreAlwaysRounded, phoneWorkspaceRule, keyboardLiesOverTheHandleBand; changed: keyboardShrinksTheWorkArea (`1080 − 30 − 300`), drawerCutoutsEndAboveTheKeyboard (`right` heights `1080 − 30 − 300`), phone (`navigationBarHeight`), lengthsAreWholeDevicePixels (`navigationBarHeight` among the keys) | `logic::core::profile` (next-core) |
| `tst_navigation_gesture.qml` | +5: shortSlowSlipFromAboveTheEdgeDoesNothing, overviewClosesOnlyPastItsThreshold, quickSwipeUpNeverShowsTheOverview, slowSwipeUpShowsTheOverview, restingFingerShowsTheOverview; plus a test that `OVERVIEW_CLOSE_FRACTION == 1 − 0.5^(1/6)` | `logic::navigation::gesture` (next-p3) |
| `tst_drawer.qml` | +1: keyboardWaitsForTheFingerPullingAllAppsIn | `logic::core::drawer` (next-p3) |
| `tst_shade_layout.qml` | +1: trayFadesOutAsTheShadeOpens | `logic::shade::shade_layout` (next-shade-notifications) |

19 new logic tests in all (18 of the reference's, one for the written-out
constant). hyper-shell-logic passed 646 before this phase.

## 6. Rig tests

`#[ignore]`, run in each owner's own rig instance (SHELL-P3 section 15's
command with `--instance <slug>`). Expected values from the reference, its
notes and HyperWM's own answers (`hyperctl layers`, `hyperctl workspacerules`,
`hyperctl clients`):
- next-core, `tests/rig_raise.rs` (new): `shell toggleHome` puts the desktop
  and the frame in the overlay layer and back; the way takes about 300 ms
  (screenshots before, during, after); a window that opens ends home; a
  fullscreen window (HyperWM's classic `fullscreen` dispatcher, internal mode
  2) puts the frame in the Bottom layer, `shell
  drawer` over it raises the shell first and all apps after, and closing it
  brings the frame back to the Bottom layer; a maximized window (mode 1) leaves
  the frame in the Top layer.
- next-frame-dock, `tests/rig_frame_panel.rs`, `tests/rig_wallpaper_dock.rs`:
  the dock's third button (a `hypertk-pointer` click toggles home); the edge
  strip present only over a fullscreen window on a touch screen
  (`HYPER_SHELL_INPUT` touch); on a phone-sized output
  (`HYPER_SHELL_DISPLAYS` diagonal 6.5) the shell sets the monocle output
  overrides on HyperWM through `Host::set_output_overrides` (section 3.6).
- next-shade-notifications, `tests/rig_notifications.rs`: what touch-free
  checks the rig allows (the heads-up held while hovered by `hypertk-pointer`).
- next-p3, `tests/rig_navigation.rs`: a recorded quick swipe
  (`navigation replay`) goes home with the overview's layer never mapped, a
  second one brings the windows back; `tests/rig_app_drawer.rs`: `appdrawer
  drag` from the dock's lowest 18 px opens the overview, from 55 px opens all
  apps (the owner's notes, entry 19), from the side band opens all apps (entry
  20); `tests/rig_home.rs`: `home addToDesktop`.
  As built: the quick swipe's recording is made by the test from gesture.js's
  thresholds (3 dp per ms, never a machine's recording) and `hyperctl layers` is
  sampled through both swipes; the slow swipe test also waits for the overview's
  layer before the lift; `rig_app_drawer` sets the rig's first output with the
  rig's own `monitors` entry of `hyperwm.lua`, written into the rig's private configuration directory
  (800 x 1280 with
  `HYPER_SHELL_DISPLAYS` diagonal 10.1 for entry 19, 1366 x 768 with 13.3 for
  entry 20 and for all apps pulled in at home, entry 23) and sets it back after;
  `rig_home` runs `addToDesktop` with the dev hooks off.

## 7. Requests to the shared files

For `shell-core`, to apply as written, first thing in the build phase (R1 and
R2 unblock three builders).

**R1. `crates/hyper-shell-logic/src/core/mod.rs`**: add `pub mod raise;`
between `pub mod profile;` and `pub mod recording;`. (The stub
`core/raise.rs` exists and compiles.)

**R2. `crates/hyper-shell/src/services/hyperwm.rs`**: two props on
`HyperwmState` (new props, not struct fields: the recents tests build
`ClientInfo` and `MonitorPlace` without `..Default::default()`), empty without
a backend, set by tests. Both are added unconditionally (the review of the
contracts turned SHELL-P5.md's R3 into props of its own, `client_states` and
`monitor_states`, so no `ClientInfo` field exists to choose instead):
```rust
/// Per window address (`ClientInfo::address`), HyperWM's internal fullscreen mode (`j/clients` `fullscreen`:
/// 0 none, 1 maximized, 2 fullscreen, 3 both), Quickshell's `lastIpcObject.fullscreen`.
pub fullscreen_modes: Prop<BTreeMap<String, u8>>,
/// Per monitor name, the name of its active workspace (`j/monitors` `activeWorkspace.name`).
pub active_workspace_names: Prop<BTreeMap<String, String>>,
```
filled wherever `clients` and `monitor_places` are (`apply_change`:
`Connection` connected, `Clients` → `fullscreen_modes` from
`client.fullscreen` keyed by `format!("{:x}", client.address.0)`; `Monitors`
and `FocusedMonitor` → `active_workspace_names` from
`monitor.active_workspace.name`), initialised `Prop::new(BTreeMap::new())` in
`connect` and `without_backend`.

**R3. The catalogue key `keyboard_modes`** (it was `keyboard-modes` in the shell's former GSettings schema file, which is
removed): a map from output name to string, default `{}`, after `keyboard_positions`, a state key in hyper-shell-logic's
`catalogue/shell.rs`. Applied in the contract phase by the P4 contract, with `Settings::keyboard_modes`; nothing left to
do.

**R4. `crates/hyper-shell/src/screen_shell.rs`** (ScreenShell.qml):
- after the frame: `let edge_pull = EdgePull::new(shell, profile.clone())`
  (on error close the frame and return it, as for the exclusions) and `let
  small_screen_layout = SmallScreenLayout::new(shell, profile.clone());`;
  fields `pub edge_pull: Rc<EdgePull>`, `pub small_screen_layout:
  Rc<SmallScreenLayout>`; `close()` closes `edge_pull` (before the frame); the
  struct's doc names both; on an error of a later window close `edge_pull` too.
- the bottom exclusion keeps windows out of `profile.bottom_inset` (the band
  and the keyboard lying over it) plus the dock: `exclusion_size(edge,
  top_band, bottom_inset, left_band, right_band, dock_edge, dock_thickness,
  dock_gives_way)` with `ExclusionEdge::Bottom => bottom_inset + if dock_edge
  == Edge::Bottom && !dock_gives_way { dock_thickness } else { 0.0 }`; the
  binding reads `profile.bottom_inset` instead of `frame.bottom_band` and
  `profile.keyboard_inset`; the comment as ScreenShell.qml's ("lies over the
  bottom band"). The test becomes:
  ```rust
  let size = |edge, dock_edge, inset, gives_way| {
      exclusion_size(edge, 24.0, inset, 6.0, 7.0, dock_edge, 56.0, gives_way)
  };
  assert_eq!(size(ExclusionEdge::Top, Edge::Right, 8.0, false), 24.0);
  assert_eq!(size(ExclusionEdge::Left, Edge::Right, 8.0, false), 6.0);
  assert_eq!(size(ExclusionEdge::Right, Edge::Right, 8.0, false), 63.0);
  assert_eq!(size(ExclusionEdge::Right, Edge::Bottom, 8.0, false), 7.0);
  assert_eq!(size(ExclusionEdge::Bottom, Edge::Right, 8.0, false), 8.0);
  assert_eq!(size(ExclusionEdge::Bottom, Edge::Bottom, 8.0, false), 64.0);
  // The keyboard (200) lies over the band (8): the higher counts, the dock gives way.
  assert_eq!(size(ExclusionEdge::Bottom, Edge::Bottom, 200.0, true), 200.0);
  assert_eq!(size(ExclusionEdge::Bottom, Edge::Right, 200.0, false), 200.0);
  ```
  (EdgePull and SmallScreenLayout are stubs until next-frame-dock fills them;
  they make no window and send nothing, so R4 can land at once.)

**R5. `crates/hyper-shell-logic/src/lib.rs`, `crates/hyper-shell/src/main.rs`,
`context.rs`, `shell.rs`, `ipc.rs`, `core/mod.rs`**: nothing. The new
hyper-shell modules are in the module files their owners hold
(`frame/mod.rs`, `widgets/mod.rs`, `navigation/mod.rs`, written by this
contract).

## 8. Requests to others

- **The integration (the rig), `xtask/src/shells.rs`**: this request was for the
  nested HyperWM and the QML comparison, both gone in this form. The shell now
  runs only inside HyperWM, and each rig test starts its own rig around the
  `hyper-shell` binary (docs/SHELL.md section 17, docs/SHELL-P7.md section 10).
  HyperDE's layer rules and the layer setting `new-top-layers-over-fullscreen`
  no longer apply to the embedded shell (its windows are scene layers, not
  layer-shell surfaces) and are not written into the rig. `shell start` still binds a
  lone Super to `hyper-shell ipc shell toggleHome` and Super+Space to `shell
  drawer` through `shells::key_binds` (entry 5); the scenes are removed with the
  comparison. Removed with the comparison: the scenes `home-button`,
  `tray-fade`, `navigation-quick` and `phone-band` and the all-apps scenes'
  check against the QML original (docs/SHELL.md section 19).
- **architect-p4-shell (Keyboard, Lock)**: the items its files use from here:
  `NavigationPull::new(shell, host, screen)` with `zone` = the gesture band
  under the docked keyboard's keys (host = the keyboard window's content item),
  `window_y`, `slop` `dp(8)`, `enabled` while framed (KeyboardWindow.qml's
  `NavigationPull`); `ScreenProfile::bottom_inset`, `profile::bottom_inset`;
  `Settings::keyboard_modes` (its own, with R3);
  `gesture::TOUCH_SLOP_DP`; `TouchDragHandler`, `KeepTouch` where its QML uses
  them. The keyboard's `order = -1` layer rule is in the rig already.
- **Whoever keeps `docs/PORT-MAP.md`**: sections 8 and 9 gain `Core/js/raise.js`,
  `Modules/Frame/EdgePull.qml`, `SmallScreenLayout.qml`,
  `Modules/Navigation/NavigationPull.qml`, `Widgets/TouchDragHandler.qml`,
  `KeepTouch.qml` and `tst_raise.qml` with their Rust paths (section 1 above).

## 9. Done

A builder is done when its files implement this contract with no `todo!()`
and every contract `allow` it owns removed; `cargo build --offline -p
hyper-shell` and `cargo test --offline -p hyper-shell -p hyper-shell-logic`
pass (its tests and everything that passed before); its files are clean under
clippy `-D warnings` and the glibc check (rustup's musl toolchain); `cargo
check --offline --workspace --all-targets` passes; its rig tests pass in its
own rig instance; `cargo xtask license-check` and `check-glibc` pass. The
result lists what passes with numbers, every contract issue, and every request
of section 7 that had not landed.
