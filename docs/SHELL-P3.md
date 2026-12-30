# hyper-shell in Rust: the contract of phase P3

Version 0.0.1. Binding for the build agents of phase P3 (`p3-drawer-navigation`,
`p3-home`, `p3-recents`) and, in section 12, for `p2-core`, who owns the
crate's shared files. The stubs in `crates/hyper-shell/src/{app_drawer,home,
recents,navigation}/` and `src/core/{drag_controller,workspace_rules}.rs` are
part of this contract: their public items (names, types, signatures, doc
comments) are as binding as this text. Where something cannot work as written,
implement the closest working form, keep the other owners' files compiling, and
report it under `contract_issues`. `docs/SHELL.md` (sections 3 to 19: the
conventions, the context, the adapters, windows, IPC, dev hooks, logging, tests)
applies to P3 unchanged, with HyperTK's `docs/API.md` section 2 and
`docs/api/hypertk.md` section 10. The reference is the QML original's working tree as
it is now (`../hyper-shell`, uncommitted changes included: Navigation's "home"
outcome, RecentsWindow's homing, HomeOverlayWindow's keyboard hold).

**Fleet 5 (the shell runs only inside HyperWM).** Recents and navigation are HyperWM's now: its overview and its
navigation gesture replace the shell's `Recents` and `Navigation` modules, which are removed (docs/SHELL-P7.md
sections 3 and 5). This contract is kept for the parts that stay (all apps, the home overlay and desktop, drag and
drop, sections 4 to 8 and 11 to 13 for those modules) and, for sections 9 and 10, as the record of the QML original's
behaviour; their files, rig tests (`tests/rig_recents.rs`, `tests/rig_navigation.rs`) and windows no longer exist.
Home is HyperWM's own home (docs/SHELL.md section 36), not the shell's driver described where this text mentions
the special workspace. The comparison with the QML original is removed (docs/SHELL.md section 19).

Contents: 1 Scope, 2 Ownership, 3 Conventions, 4 Windows, 5 IPC, 6 Dev hooks,
7 Presses, gestures and thresholds, 8 Drag and drop, 9 The overview and its
thumbnails, 10 Navigation, 11 P1 files that P3 changes, 12 Requests to the
shared files, 13 File mapping, 14 Logging, 15 Tests, 16 Done.

## 1. Scope

P3 ports, 1:1 (PORT-MAP section 1: the same modules, behaviour, layout rules,
constants, animations, springs, gesture thresholds, accepted devices, IPC
functions, dev hooks and log texts), 7,901 lines of QML:

| QML | lines | Rust module |
|---|---:|---|
| `Modules/AppDrawer/*.qml` (8) | 1,902 | `app_drawer` |
| `Modules/Home/*.qml` (9) | 2,177 | `home` (DesktopGrid replaces P1's seam) |
| `Modules/Recents/*.qml` (5) | 2,618 | `recents` (+ `thumbnails.rs`, new) |
| `Modules/Navigation/*.qml` (2) | 495 | `navigation` |
| `Core/DragController.qml` | 646 | `core/drag_controller.rs` (replaces P1's seam) |
| `Core/WorkspaceRules.qml` | 63 | `core/workspace_rules.rs` |

Their JS is P0's, in `hyper-shell-logic`: `core::{drawer, drag_motion,
drag_targets, home_grid, home_items, folder_preview, folder_names,
all_apps_folders, launch_order, workspace_rules, uninstall, profile}`,
`app_drawer::{all_apps_layout, apps_model}`, `home::home_desktop`,
`recents::{motion, recents_layout, transition}`, `navigation::gesture`. Call
them; never re-implement them. P0's `gesture` already has the uncommitted
"home" outcome (`HOME_FLING_SPEED`).

Not in P3: the Core singletons HomeItems, FolderState, ShellState and the
widgets (P1, done; section 11 says what P3 changes in them); the shade, the
heads-up and their item menus (P2).

## 2. Ownership

Every file has exactly one owner; nobody edits another owner's file. A builder
may add private submodules inside its own files (`mod foo;` in `x.rs`, the file
in `src/<dir>/x/foo.rs`).

**Final, written by this contract, edited by nobody** (a needed change is a
contract issue): `src/app_drawer/mod.rs`, `src/home/mod.rs`,
`src/recents/mod.rs`, `src/navigation/mod.rs`, `src/home/played_key.rs` (the
key events the dev hooks play; used by `app_drawer` and `home`), this
document.

| owner | files |
|---|---|
| `p3-drawer-navigation` | `src/app_drawer/{app_drawer,drawer_window,drawer_content,drawer_drag_zone,app_cell,app_menu,scroll_thumb,search_field}.rs`; `src/navigation/{navigation,navigation_window}.rs`; `tests/rig_app_drawer.rs`, `tests/rig_navigation.rs` |
| `p3-home` | `src/home/{home,home_overlay_window,desktop_grid,drag_view,drop_target_bar,drop_target_button,home_toast,uninstall_dialog,uninstaller}.rs`; `src/core/drag_controller.rs`; the P1 files of section 11: `src/widgets/folder_panel.rs`, `src/core/folder_state.rs`, `src/dock/dock.rs`, `src/wallpaper/wallpaper.rs`; `tests/rig_home.rs` |
| `p3-recents` | `src/recents/{recents,recents_window,desk_tile,overview_gesture,spring,thumbnails}.rs`; `src/core/workspace_rules.rs`; `tests/rig_recents.rs` |

Complete already in the stubs (the owner keeps and tests them):
`recents/overview_gesture.rs` (with its test), `home/played_key.rs`,
`drag_controller::screen_size_of`, `DragController::new` (P1's inert
controller), `DragPhase::name`, `DropAction::name`, `RecentsPhase::name`,
`desk_tile::empty_desk`.

The shared files (`main.rs`, `context.rs`, `shell.rs`, `screen_shell.rs`,
`ipc.rs`, `core/mod.rs`, `services/`, the root manifest, `Cargo.lock` and
`crates/hyper-shell/Cargo.toml`) are `p2-core`'s; what P3 needs there is
section 12. `docs/SHELL.md` is final in the build phase (R6 is applied).
The files of P1's finished fixes agent (`core/home_items.rs`,
`widgets/icon.rs`, `tests/common/`, `xtask/`) are
final and not touched by P3 (`services/battery.rs` is p2-core's). P3
builders put their fixtures under `tests/fixtures/<slug>/` (the navigation
recordings: `tests/fixtures/p3-drawer-navigation/navigation/`, removed in fleet 5 with the navigation) and test
helpers beyond `tests/common` in their own `tests/<slug>_support/`.

**Sequencing with p2-core.** The crate is one binary: a line that names an item
p2-core has not added yet breaks every agent's build. So never write code that
names a section-12 item before it exists (check with `grep`, retry each
minute); write everything else first. The stubs never name one: the modules get
the `OverviewGesture` as a constructor argument, the drag controller's
collaborators come through `DragController::connect`. Until p2-core has wired
P3 (`load_module`, `DragController::connect`), headless contexts carry P1's
inert controller: the controller's own tests build a live one with
`DragController::connect(&shell.shell_state, &shell.home_items,
&shell.folder_state, screen_size_of(None))`; tests of code that reads
`shell.drag_controller` are written against the contract and pass once the
wiring has landed.

## 3. Conventions

SHELL.md section 3 holds (components, members, numbers, order of effects,
handlers, enums, headers). In addition:

- **Stubs** mark every item `#[allow(dead_code, reason = "P3 stub ...")]`;
  the owner removes the attribute from each item it wires (all of them by the
  end) and keeps its files free of warnings and clippy findings.
- **Modules** (`AppDrawer`, `Home`, `Recents`, `Navigation`) implement
  `shell::Module`, are made by `load_module` (section 12) and keep their
  per-screen windows in an `Instantiator` over `hypertk::per_screen` with a
  private slot type (as `wallpaper.rs`): a screen whose window cannot be made is
  logged (`log::warn!("{screen}: {error}")`) and the others go on. On a headless
  context (`shell.app` is `None`) a module makes no windows. A module registers
  its IPC target in `new` (after its windows) on `shell.ipc` when there is one,
  through its public `register_ipc(self: &Rc<Self>, server)`, and keeps the
  handler; its IPC functions are public methods (testable without a socket) and
  `register_ipc` only adapts them.
- **Windows** are a `LayerWindow` plus a content struct on the window's content
  item (`HomeOverlay`, `RecentsOverview`, `NavigationView`; all apps' content is
  `DrawerContent`), as P1's `WallpaperContent`: the content holds everything the
  QML `PanelWindow` holds and is tested on a `hypertk::testing::HeadlessWindow`;
  the window binds its layer props, visibility, colour and input region to the
  content's memos. Builders may add `#[cfg(test)]` constructors that put
  contents into a headless module.
- **Per-screen profiles**: each window makes its own `ScreenProfile::new(shell,
  ScreenInfo::from_screen(screen))`, as the QML windows make theirs.
- **The window-level pointer**: QML `PointHandler`s that only watch are passive
  `PointHandler`s with the QML's accepted devices; `MouseArea`s are exclusive
  `PointHandler`s (+ `HoverHandler` for `cursorShape`, `TapHandler` for
  `clicked`). HyperTK's handler tells a cancel from a release, so the QML's
  `pointerLifted`/`settleLift` (DrawerContent) is not needed: PORT line.
  `services::hyperwm::CANCEL_LONG_PRESS_DISPATCH` is dispatched where the QML
  dispatches it: a finger's press on all apps, every press of the home
  overlay's pointer area and every touch on it, a finger's press on a window in
  the overview.
- **Played fingers** go through `ShellState::drawer_pointer_played` with the
  surfaces "dock" (P1's dock), "desktop" (P1's wallpaper), "drawer"
  (`DrawerContent`) and "home" (`HomeOverlay`).
- **Played keys**: `home::played_key::{keysym_of, played_key}` make the
  `KeyEvent` the QML's `{ key, modifiers: Qt.NoModifier, accepted: false }`
  stands for, on the window's own surface (`window.surface()?.proxy()`); each
  module accepts only its own `KEY_NAMES`.
- **Times**: ms `f64` from `core::now_ms()` (`Date.now()`); `Qt.callLater` is the
  loop's idle callback; every QML `Timer` a `hypertk::Timer`; every
  `NumberAnimation`/`SequentialAnimation`/`ParallelAnimation`/`ScriptAction`/
  `PauseAnimation`/`FrameAnimation` HyperTK's; `Behavior` `Prop::behavior`.
- **JSON answers** are written with `ipc::js_json` (JSON.stringify's member order
  and numbers); objects keep the QML's member order.
- **Qt's drag distance**: the QML original runs on dux-qt-runtime, which sets
  `QStyleHints::startDragDistance` to 8 (Android's TOUCH_SLOP; its
  `launch.cpp`). Where the QML reads `Qt.styleHints.startDragDistance`
  (RecentsWindow), it is 8.

## 4. Windows

All are created with `LayerWindowOptions { output: Some(screen name), .. }`,
size 0×0 (stretched by the anchors) unless the table says otherwise, colour
transparent, exclusive zone -1 (`ExclusionMode.Ignore`).

| window | file | layer | anchors / size | keyboard | input region | namespace | mapped while |
|---|---|---|---|---|---|---|---|
| DrawerWindow | app_drawer/drawer_window.rs | Overlay | all | Exclusive while all apps holds the keyboard (`holds_keyboard` = `ShellState::drawer_holds_keyboard`: taken once it is opening or open, given up once it is closing or closed, kept as it was while a finger drags it, so a drag from closed does not take it; docs/NEXT-PORT.md 4.4); else None | `profile::pixels_inside(cutout)` (cutout = `drawerGeometry(progress).drawer`) | `hyper-shell:appdrawer` | `drawerState != Closed \|\| progress > 0 \|\| dragSource` (an icon lifted from all apps here is dragged or flies) |
| HomeOverlayWindow | home/home_overlay_window.rs | Overlay | all | Exclusive while `takesKeyboard` = `(folderHere \|\| dialogHere \|\| (menuHere && menuFromKeyboard && !dragHere)) && !drawerOpen`; else None | `inputRect` minus `keyboardRect` (x, y floored, width, height ceiled): the whole window for the dialog, a feeding drag, or a menu outside a drag; nothing during a drag or without a folder; else the union of the work area and the folder panel | `hyper-shell:home` | `dragHere \|\| desktopShown \|\| folderHere \|\| dialogHere \|\| menuHere \|\| toast.shown \|\| dragView.visible` |
| RecentsWindow | recents/recents_window.rs | Overlay | all, margins top `round(area.y)`, left `round(area.x)`, right `round(screen width - area.x - area.width)`, bottom `round(screen height - area.y - area.height)` (area = work area) | Exclusive while open and not launching or closing; OnDemand while `handBackOnDemand`; else None | whole window | `hyper-shell:recents` (removed in fleet 5) | `open \|\| phase != Closed` |
| NavigationWindow | navigation/navigation_window.rs | Overlay | left, right, bottom; height `ceil(showsCard ? min(screen height, cardRoom + band) : band)` | None | empty (never takes input) | `hyper-shell:navigation` (removed in fleet 5) | `showsHandle \|\| showsCard` |

One layer's surfaces stack by mapping order: the home overlay is mapped anew for
each drag so that it stands above all apps' window (QML comment kept). The
home overlay's `takesKeyboard` is published to
`ShellState::hold_keyboard(screen, "homeOverlay", on)` on every change and
released when the window goes (uncommitted QML). DrawerWindow makes its
`DrawerContent` when it first becomes visible (`used`) and keeps it.

## 5. IPC

Targets register in their module's `new`, so they follow the modules' load
order after P1's `shell` and `frame`. Answers and refusal texts are the QML's
exactly. "dev" = answers `HYPER_SHELL_DEV is not set` without
`HYPER_SHELL_DEV=1`.

**`appdrawer`** (AppDrawer.qml)

| function | answer |
|---|---|
| `toggle(output: string): void` | `toggleAppDrawer(output)` |
| `search(text: string): void` | `requestedQuery = text`; opens all apps where it is open and not closing, else on the focused screen; `queryRequested` (the open content applies it) |
| `state(): string` | `{"open": appDrawerScreen, "screens": {NAME: {"state": NAME_OF_STATE, "progress": round(p * 1000) / 1000}}}` for every window; a screen whose content exists also has `grid`: `{x, width, columns, areaX, areaWidth, availableX, availableWidth, slotWidth, screenHeight}` in logical pixels (not in the QML) |
| `drag(output: string, x: real, y: real, dx: real, dy: real, ms: int): string` | dev; `no screen OUTPUT`; the surface by `drag_surface(drawerGeometry(progress), frame, x, y)` (navigation: the frame's pull to the navigation, the lowest `max(bottom band, gesture height)` where it lies over the bottom band or the dock; dock, drawer, desktop; edge: the frame's band beyond a dock on a side edge, between the top and the bottom bands; else `that is the frame's band`); a running player is released first; press, then moves every 16 ms over `max(1, round(ms / 16))` steps and a release; no movement: press and release at once; answers the surface |
| `hold(output: string, progress: real): string` | dev; `no screen OUTPUT`; not dragging: `beginDrawerDrag` (false: `locked`) and the progress it started from; `dragDrawer((progress - start) * drawerTravel)`; answers `STATE P` (`toFixed(3)`) |
| `letgo(output: string, velocity: real): string` | dev; `no screen OUTPUT`; `not held` unless dragging; `endDrawerDrag(velocity * pxPerDp)`; answers the state's name |
| `key(name: string): string` | dev; `all apps is not open` without an open window with content; `unknown key NAME` (names: `escape enter up down left right tab menu`); `DrawerContent::handle_key`; `ok`. On a window without a `wl_surface` (the embedded shell) the key goes to `DrawerContent::handle_played_keysym`; while a folder or a menu is open it goes to `handle_key` with the surface of the window's last keyboard enter, and without one the answer is `NAME needs the window's surface or its keyboard focus while a folder or a menu is open` |

**`home`** (Home.qml; finger surfaces by `home_desktop::surface_at` with the
overlay's `inputRect` while it is mapped and not empty; a finger landing in the
on-screen keyboard's rect answers `that is the on-screen keyboard (keyboard
press, keyboard tap)`)

| function | answer |
|---|---|
| `state(): string` | not dev-gated: `{"drag": {screen, phase, item, source, x: round, y: round, target, desktopVisible, desktopScreen, acceptingItem, reorderPreview, lastResult}, "desktop": {NAME: {grid: {columns, rows, originX, originY, cellWidth, cellHeight, iconSize}, outline, items: [{id, kind, app, name, col, row, rect}]}}, "dock": {NAME: {items: [{id, kind, app, rect}], rect, room}}, "dockItems", "folders": {ID: {name, items, container}}, "allAppsFolders", "openFolder": {screen, folderId, host, panelRect, cells: [{itemId, rect}]} or null, "dropBar": {screen, buttons: [{name, rect}], selected} or null, "menu": {screen, title, actions, rect} or null, "dialog": {screen, item, kind, name} or null, "toast": {screen, text} or null, "uninstall": lastOutcome, "keyboard": {NAME: {takes, windowActive, nameFieldFocus, nameFieldActiveFocus}}}` (the keyboard per home overlay, not in the QML); rects through `plain_rect` (tenths); the JS objects as JSON.stringify writes them (Target's members as dragTargets.js builds them; `DropOutcome` as `{action, itemId, animation, to, duration, target}`) |
| `press(output, x, y)`, `longpress(output, x, y)` | dev; `no screen OUTPUT`, `that is the frame's band`; the surface |
| `move(x, y, ms)` | dev; `the finger is not down`; a running mover jumps to its end first; `moving` |
| `release()` | dev; `the finger is not down`; the last result as JSON if the release produced one, else `released in place: the popup stays` (it was a pre-drag) or `released` |
| `cancel()` | dev; `the finger is not down`; `cancelled` |
| `tap(output, x, y)` | dev; press and release; the surface |
| `wait(ms)` | dev; `an IPC call cannot wait: sleep in the calling script` |
| `addToDesktop(output, appId)` | not dev-gated (for programs that install apps): `the settings are not read yet`; `unknown app APPID`; the screen (the focused one for ""); `no screen NAME`; `already on the desktop` (an item of the app in the desktop container); `no free place on the desktop` (`home_grid::first_free_cell` none); else `place_app` on that first free cell: `placed`, or `not placed` |
| `place(output, appId, col, row)` | dev; `HomeItems::place_app` on the desktop; the id or `not placed` |
| `pin(appId, index)` | dev; in the dock at index (-1 appends); the id or `not placed` |
| `folder(output, itemId)` | dev; `no screen OUTPUT`; `not a placed folder`; opens it with its icon rect (desktop grid, dock zone item, all apps zone cell); the host or `not a folder` |
| `closeFolder()` | dev; `ok` |
| `confirm(answer)` | dev; `no dialog`; `confirm_uninstall(answer == "yes")`; `ok` |
| `key(name)` | dev; `unknown key NAME` (`escape enter up down left right tab`); `the home overlay does not take the keyboard`; Enter in the folder's name field commits the name; else `HomeOverlay::handle_key` with a key event that names the window's `wl_surface` or, inside the compositor, the surface of the window's last keyboard enter (`HomeOverlayWindow::key_surface`), and `the home overlay's window has no surface to name in a key event yet` with neither; `ok` |
| `type(text)` | dev; `no name field has the keyboard`; inserts at the cursor; `ok` |
| `clear()` | dev; commits `home_items::empty()`: `ok` or `the settings are not read yet` |

**`recents`** (Recents.qml; every function dev-gated, `recents is closed`
without an open window)

| function | answer |
|---|---|
| `key(name)` | `unknown key NAME` (`left right tab backtab enter delete escape`); `press_key`; `ok` |
| `drag(x, y, dx, dy, ms)` | window coordinates; press now; no movement: release at `start + max(1, ms)`; else moves every 16 ms, the last step moves and releases; `ok` |
| `hold(x, y, dx, dy, ms)` | press now, the moves start 500 ms later; `ok` |
| `add(side)` | `add_desk(Left)` for "left", else right; `ok` |
| `state()` | `closed`, or `{"screen", "large", "phase", "desks": [{key, name, current, windows: [title or address]}], "tiles": [[x, y, w, h] rounded], "focus", "scroll": round, "maxScroll": round}` |

**`navigation`** (Navigation.qml; dev-gated)

| function | answer |
|---|---|
| `swipe(data: string): string` | plays one `bottomswipe` event's data; answers `target` (`outcome_name`) |
| `replay(screen: string, recording: string): string` | `replay_steps`; none: `no bottomswipe lines`; plays them on a 4 ms timer by their times from now; `N events over M ms` (M rounded) |

## 6. Dev hooks

| variable | read by | effect |
|---|---|---|
| `HYPER_SHELL_DEV=1` (`DevHooks::dev`) | the four modules | their dev functions (section 5) |
| `HYPER_SHELL_FLATPAK` | home/uninstaller.rs (read in `new`) | the flatpak program (default `flatpak`) |
| `HYPER_SHELL_HYPERCTL` (`DevHooks::hyperctl`; removed in fleet 5, the shell runs inside HyperWM) | core/workspace_rules.rs | a stand-in run as `PROGRAM -j workspacerules` (`services::hyperwm::run_stand_in`); unset: the IPC request `j/workspacerules` |
| `HYPERWM_INSTANCE_SIGNATURE` (`DevHooks::in_hyperwm`) | core/workspace_rules.rs | outside HyperWM nothing is read |
| `XDG_DATA_HOME`, `HOME` | home/uninstaller.rs | the AppImage entries' directory (`uninstall::app_image_desktop_dir`) |

## 7. Presses, gestures and thresholds

Constants come from `hyper-shell-logic`; the values in brackets are for
checking.

**All apps' content** (DrawerContent): the window-level pointer (a passive
`PointHandler` for touch screen and stylus, one for mouse and touchpad with the
left button) and the played finger feed `pointer_press/move/release/cancel`.
A `PressTracker` (P1 widget) on the cell under the press: pressed shown after
`TAP_TIMEOUT_MS` [100], tap flash `PRESSED_STATE_MS` [64], long press
`LONG_PRESS_MS` [375] lifts the icon with its popup (an app; a folder has none)
at the finger's position now; slop `dp(drawer::TOUCH_SLOP_DP)` [8 dp]. A mouse
(not a finger) pressed on a cell and moved past the slop on either axis
(`apps_model::starts_mouse_drag`) lifts it at once without a popup; the same in
the open folder's panel. `pressable` = open, the list still (`!grid.moving`),
the list zone not scrolling, no icon dragged; when it turns false a shown press
is cancelled. Hover only from a pointer that moved more than 1 px since all apps
opened or since a touch (1000 ms cooldown after a touch), never on a
touch-first screen, never while the list moves, an icon is dragged, the menu or
a folder is open. A press while the folder is open goes to the panel (outside
it closes the folder and goes no further, swallowed to its end); while the menu
is open a real press goes to the menu, a played one taps it on release. Keys
(`handle_key`): the uninstall dialog first (Escape no, Return/Enter yes, every
other key taken), then the open folder (keys it does not take go on to the
search field), then the menu (a key it does not take closes it and goes on),
then Escape closes; Return/Enter launches the current result when there is a
query or the keys moved; Down/Up set `gridKeys` and move; PageDown/PageUp move;
Left/Right move when the text is empty or `gridKeys`, else go to the field;
Tab/Backtab set `gridKeys` and move right/left; Menu and Shift+F10 open the
current app's menu (`navigated`). Moves are `all_apps_layout::move_key(current,
key, columns, count, max(1, floor(grid height / slotHeight)) - 1)` and the grid
shows the cell (`PositionMode::Contain`). A query change resets the current
index, `gridKeys`, scrolls to the top, closes the menu and an all apps folder.
`reset()` (each time `open` turns true, also when all apps is called back while
it closes): empty
search, index 0, keys off, menu closed, list at the top, keyboard in the
search field, hover disarmed. On a large screen (`mode != Phone`) a tap beside
the columns (`min(headerX, gridX)`..`max(headerX + headerWidth, gridX +
gridWidth)`) closes all apps, only for a tap that began while all apps was open
and no drag was on (`armed`).

**All apps' grid width** (a departure from the QML original, SHELL.md section
19): `all_apps_layout::layout_for_screen` takes the grid's box as `min(available
width, output height x 16 / 9)` and centres it (`(available width - box width) /
2` plus the content inset). When the box is the whole available width (a screen
of 16:9 or narrower) the layout is `layout`'s, the QML original's rule and the
phone's. On a wider screen the grid is laid out as `layout` lays it out for an
area of the box's width on a screen of the box's width, so that the columns,
cells and icons are those a 16:9 screen of that height has (a tablet's cells
fill the box, a desktop's keep their 88 dp and the columns the box holds); the
grid and the header are centred in the box, the header's width is the box's less
16 dp on each side (the search field's gap to the left and right edges equals its
gap to the top edge, `headerY`, in every mode), and `content` and
`sheet` stay the whole area. `gridX` and `gridWidth` above, and so the tap beside
the columns and the drag zones beside the list, are the centred grid's. The rule
is pure and unit tested in hyper-shell-logic; the shell's `DrawerContent`
metrics only bind to it.

**All apps' drag zones** (DrawerDragZone, four: header `[0, gridY)`, start
`[0, gridX)` beside the list, end beyond the list, list over the grid): a
`DragHandler` for touch screen and stylus only (a mouse never swipes), along
the drawer's axis only (`X` with the dock on the right, `Y` at the bottom),
threshold `ceil(slop)`, taking over from items and other handler types, enabled
while `takes_drags || active` and not standing aside. `takes_drags` =
`!standAside && (!settled || drawer::closes_from("list"|"empty", listAtTop))`,
`listAtTop` = `contentY <= originY + 0.5`. Moves: `drawer::swipe_move(swipe, x,
y, t, directions(state), state != open)`; a step that begins calls
`begin_drawer_drag` (refused: the zone gives up, mode None) and every step
`drag_drawer(pixels)`; while all apps moves nothing scrolls; otherwise over the
list, past the slop with `|dy| >= |dx|`, the zone scrolls the list itself
(`contentY = clamp(scrollStart - (y - scrollFrom), top, bottom)`), and the
release flings it with `drawer::velocity(samples, Y) * 1000` px/s; a drag of all
apps ends with `end_drawer_drag(velocity)`. Zones stand aside while an icon is
lifted from here or a pointer presses an icon (`zonesAside`). The list
(`GridView`) is interactive only while open and no icon is lifted, drags with
fingers and wheels but not with the mouse buttons (`drag_devices` = touch;
`acceptedButtons: Qt.NoButton`), `StopAtBounds`, bottom margin `dp(16)`.

**Desktop and home overlay folder panel**: P1's wallpaper and FolderPanel
press rules (SHELL.md); in the overlay a right click on a folder's app lifts it
with its popup, outside the panel closes the folder; a pointer (not a finger)
dragging a folder's app further than `dp(drag_motion::TOUCH_SLOP_DP)`
(Euclidean) lifts it without a popup at its press point and moves it.

**The drag** (DragController): a pre-drag becomes a drag once the path length
(`drag_motion::add_distance`) passes `PRE_DRAG_START_DP` [16 dp]
(`drag_motion::starts_drag(distance, pxPerDp)`); a pre-drag released before
ends at once (`pre_drag_ended`, then `ended`; the popup stays). Timers:
`SPRING_LOAD_HOVER_MS` [500] over the drop bar's desktop button (an icon from
all apps while all apps is not closed or closing) closes all apps;
`REORDER_TIMEOUT_MS` [650] on an occupied desktop cell computes the reorder
preview (`home_grid::reorder`; no room: no preview); `FOLDER_EXIT_MS` [400]
after the icon left an open folder closes it; `SPRING_LOADED_EXIT_MS` [500]
after the drop hides the spring-loaded desktop; the settle timer
`duration + 250` ends a drop nobody animated. Animations (DragView, DropTargetBar,
DesktopGrid): lift `LIFT_MS` [150] OutCubic to `(size + dp(PRE_DRAG_GROW_DP)) /
size` [6 dp] during the pre-drag; landing `drop_duration` [100..500 ms by
distance] with `home_desktop::drop_animation`'s easing (decelerate 1.5, 2 or
linear: `drag_motion::decelerate`); `BUTTON_DROP_MS` [285], `FOLDER_DROP_IN_MS`
[400]; over a drop button the icon's opacity `BUTTON_HOVER_ALPHA` [0.65]; the bar
fades `BAR_FADE_MS` [175] InQuad; outlines fade `OUTLINE_FADE_MS` [500];
reorders move `REORDER_ANIMATION_MS` [150]; folder rings scale to 1.2 in 100 ms
InOutQuad; the search field fades out in 175 ms while dragging on its screen;
the spring-loaded desktop fades in `LIFT_MS`.

**The overview** (RecentsWindow, positions in the window, a `MouseArea` with
`preventStealing` and a passive touch/stylus `PointHandler` telling a finger):
a press decides nothing until it moved `8 * max(1, dp)` (startDragDistance,
section 3); then a finger goes to `Dismiss` (`|dy| > |dx|` on a tile) or
`Scroll`, a mouse picks a pressed window up at once or does nothing (`None`). A
finger held 400 ms on a window picks it up (`longPress`). Scrolling follows 1:1,
beyond the ends a quarter; the release snaps with `recents_layout::snap_target`
and the release velocity (`motion::velocity(samples, 80)`, the last 12
samples). A tile dragged up follows `motion::dismiss_drag`, released it leaves
when `motion::dismiss_commits` (DISMISS spring to `-dismissLength - dp(24)`;
`dismissed` once past `-dismissLength`) or springs back. A carried window: over
another desk it lights that desk (`dropIndex`); near the row's ends (`dp(72)`)
the row scrolls every 16 ms by `dp(14) * max(0.2, depth)`; let go:
`motion::carry_outcome` (a mouse: Move over a desk, else Back): Move, Throw
(flies 250 ms OutCubic to the next desk that way, `nearest_toward`), Close (flies
up and fades 250 ms InCubic, then HyperWM's close request), Back. The wheel:
`recents_layout::wheel_step` with a 150 ms guard, the larger of the two
`angleDelta` axes, `switch_desk`. Springs (`Spring`, `motion::*`): REFLOW for the
tiles' places, SCROLL for the scroller, DISMISS, NEW_DESK (a new desk springs in
from `NEW_DESK_OFFSCREEN_DP` [40 dp] beyond the edge). A `Spring` steps each
frame by `min(64, frame ms)`; HyperTK's first `FrameTick` has a zero delta where
Qt's first `frameTime` is the time since `start()`: the first tick steps by
16.67 ms (PORT line).

**Navigation**: `gesture::*` (`FLING_SPEED` 0.5 dp/ms, `HOME_FLING_SPEED` 1,
pause speeds, `PAUSE_TIMEOUT` 300 ms stall timer, `SWITCH_DISTANCE` 48 dp,
`ALONG_EDGE_DEGREES` 15, `VELOCITY_WINDOW` 80 ms, `RELEASE_MIN_HEIGHT` 10 dp,
`fallback_distance`: min(450 dp, 0.6 × screen height)). Section 10.

## 8. Drag and drop

**Who feeds the finger** (Wayland keeps a touch with its window): all apps'
window for icons lifted from its cells and its folders (`source.host` AllApps),
the wallpaper for desktop icons (P1), the frame's dock for dock items (P1), the
home overlay for apps lifted out of a desktop or dock folder panel
(`feeding`). Every other window only reads `DragController` and publishes its
zones; the target is resolved from the zones (`drag_targets::resolve`), never by
hit tests across windows.

**Zones** (`DragController::publish_zone`, per screen, equal values change
nothing; publishing while dragging on that screen re-resolves the target):

| zone | published by | when |
|---|---|---|
| `allApps` | DrawerContent::publish_all_apps (16 ms after a change of the results, the state, the scroll, the cutout while dragging, the end of a drag) | while open or dragging (else removed): the cutout, the icon size, the cells whose icon centre is within the list's view (`apps_model::visible_range`, `zone_cell`) |
| `dock` | P1's dock | always |
| `folderPanel` | P1's FolderPanel | while open |
| `dropBar` | DropTargetBar | while shown: each button's hit rect |
| `desktopGrid` | HomeOverlay | always: the spring grid's layout and placements |
| `desktop` | HomeOverlay | while the spring-loaded desktop shows here |

**The drop** (`applyDrop`, ported as written): on the desktop a folder target
folds (`foldOnto`: an app onto an app makes a folder via
`HomeItems::folder_made`, onto a folder adds it first, index 0), a reorder lands
only once its preview freed the cell (`move_on_desktop(preview)` first), a place
places; on the dock a folder target folds, else inserts at the index (flying to
`dropFirstSlot + index * slot + iconSize / 2` along the dock); on all apps a
folder target folds onto the folder or turns the app's cell into a folder in all
apps (`create_app`, fold, `place` the folder in AllApps,
`record_folder_use`), an app dragged out of an all apps folder onto all apps'
empty space leaves the folder (its item is removed; the app stays in all
apps); on a folder panel adds at the index; on the drop bar: `remove` (not for an app from all apps, whose button is
`cancel`), `desktop` (the first free cell of `desktopGrid`, `noRoom` when none;
flies there when the desktop shows, else shrinks into the button), `uninstall`
(sets `pending_uninstall`, emits `uninstall_requested`). Anything else, or a
commit refused, is `cancelledResult`: fly back to the source rect, or fade
where it is when the source is gone (all apps closed, the folder closed or
another one, an empty rect). `dropped`, then `fly_back` for flyBack/fade, the
spring-loaded exit timer, the settle timer.

**Hosts.** The home overlay draws the dragged icon (DragView), the bar, the
spring-loaded desktop (DesktopGrid in `SpringLoaded` mode, clipped to the
windows' cutout `drawerGeometry(progress).windows` with `cutoutRadius`, over a
`WallpaperView` made on first show), the desktop's and the dock's folder panel
(host bound to `FolderState.host` while a desktop or dock folder is open here,
else Desktop), the item menus of desktop items, their folders' apps (on
`pre_drag_started`) and the dock's (`ShellState::item_menu_requested` with host
"dock"), the uninstall dialog and the toast. All apps shows its own folders and
its app menu in its window. Popups close on `drag_started`; the overlay's menu
closing resets `menuFromDrag`/`menuFromKeyboard`; a launched action closes the
folder and every overlay.

**Item menus** (HomeOverlay::open_menu, `home_desktop::menu_actions(kind,
container)` turned into `MenuAction`s with the QML's labels and icons: "Remove
from folder"/"Remove from desktop" `close`; dock entries: "Remove from dock"
`keep_off` (pinned: removes the item) or "Keep in dock" `keep`; "New window"
`open_in_new` (launches); "Close all windows"/"Close window" `close`
(`Toplevel::close`, section 12); "Remove from dock" for a dock folder; "Keep in
dock"/"Remove from dock" by `is_app_in_dock`; "Rename" `edit` (opens the folder
and focuses its name field on the next idle); the entry's own actions
`open_in_new` with their icons). Title: a folder's name or "Unnamed folder", an
app's entry name, else the item's name, else the app id. Side `Start` for a dock
on a vertical edge, else `Auto`; `reserved_bottom` the keyboard inset.

**Folders.** `FolderState::open(screen, id, host, rect)`: all apps opens its
folders with host AllApps at the cell's icon rect (or the area's centre); the
desktop and the dock open theirs (P1's wallpaper and dock) and the overlay shows
them. The panel's maximum grid is `folder_preview::max_panel_grid(columns,
largeScreen)` with `columns` from `home_grid::grid_option(widthDp, heightDp,
largeScreen, touchFirst)` (all apps) or the spring grid's layout (overlay);
icon size all apps' (`metrics.iconSize`, overlay: `icons.iconSize`); label lines
all apps' (overlay 1). Renaming goes through FolderPanel's name field (P1).

**Uninstalling** (Uninstaller): Flatpak: `uninstall::flatpak_list_command`, its
installation by `flatpak_installation` (none: failed), then
`flatpak_uninstall_command`; exit 0 success, else
`failure_message(kind, installation, stderr)`. AppImage: natively (PORT, see
the file's header; same outcomes and texts as the script). Success:
`HomeItems::remove_app(app)`, `succeeded`; failure:
`log::warn!("Uninstalling {app} failed ({key}): {output}")`, `failed` → the
toast on that screen (else the first window): "Uninstalling NAME needs
authorization", "NAME is not yours to delete", "NAME could not be uninstalled".
Processes through `hypertk_svc_desktop::process` with the shell's environment;
the dialog asks first (section 4's overlay; Escape/Cancel/outside no,
Enter/Uninstall yes, Left/Backtab → Cancel, Right/Tab → Uninstall).

## 9. The overview and its thumbnails

*Fleet 5: not part of the shell any more. HyperWM's overview is the overview; the dock's overview button and the IPC
call `shell recents` hand over to HyperWM's `overview toggle OUTPUT` dispatcher (docs/SHELL-P7.md section 5). What follows is
the contract as it was built, kept as the record of the QML original's overview.*

**Desks.** The store (`Recents`) holds the pending desks (`add_desk` keys
`new:<token>`, tokens from 1) and resolves them over every monitor
(`recents_layout::resolve_pending(workspaceList, entries sorted by token,
range_of = WorkspaceRules::range)`). A window's `desks` = `recents_layout::desks(
workspaceList, windows, screen, activeWorkspaceId, pending, dismissedDesks)`,
joined with `WindowEntry`s by address. The inputs are the HyperWM adapter's
new items (section 12): `workspaces` → `Workspace { id, name: Some(name),
monitor: Some(monitor) }`; `clients` placed in the area (`at - monitor place -
area origin`, `size`); `monitor_places` for the screen's origin and active
workspace. `refresh()` is `HyperwmState::refresh_monitors()` (the service
re-fetches every model). An `openwindow` event while open fades the overview
out.

**Opening and closing**: a key or `shell recents` runs `open_atomically`
(`transition::settle(Recents, 0, 0, dragLength, large, atomic true)`); the
gesture runs `begin_gesture` / `follow_finger` (`swipe_shift`,
`resist_fraction`, `attach` 300 ms InOutSine) / `end_gesture` ("home":
`go_home`: `ShellState::go_home`, resist to 1 in 200 ms OutCubic, fade out after
`raise::DURATION_MS` (300 ms; 150 ms before the owner's changes, docs/NEXT-PORT.md
3.1 and 4.4); else `transition::settle` with the outcome mapped to `Target::Recents`
for "recents" and `Target::None` otherwise, the QML's `outcome === "recents"`).
The settle easing: emphasized → `PathInterpolator::from_qml_bezier_curve(
EMPHASIZED)`, accelerateDecelerate → InOutSine, overshoot → OutBack 1.2,
launch → OutCubic (336 ms), decelerate → OutQuad. Chrome fades in 150 ms;
fade-out 200 ms InCubic; the add-desk content 33 ms pause, 50 ms out, create,
33 ms, 50 ms in. While the overview holds the keyboard HyperWM focuses no
window: launching another desk or leaving after a switch hands the keyboard back
on demand and focuses a window 120 ms after it went (`focusTimer`: the launch
window or `recent_window_on`). Dispatches (HyperWM's classic form,
`recents_window::*_dispatch`): `workspace N`, `focusmonitor NAME`,
`focuswindow address:0xA`, `closewindow address:0xA`,
`movetoworkspacesilent N,address:0xA`. While a swipe drives
the overview, `OverviewGesture.length` is bound to `dragLength` (the QML
`Binding { when: phase === "gesture" }`: when it ends the previous value is
restored).

**Revealing**: the overview covers the windows only once the anchor desk's
pictures arrived (`anchorPictured`), or a desk without windows after the first
50 ms tick, or after three ticks.

**Thumbnails** (`thumbnails.rs`, new): one `hypertk_svc_wayland::Capture` per
Recents module on the app's connection; `Thumbnails::window(address, live)` is
`Capture::live(CaptureSource::HyperwmWindow(u64::from_str_radix(address, 16)),
LiveOptions { paint_cursor: false, live })` wrapped in a `Thumbnail` (texture
and `stopped`). DeskTile's miniature shows it in a `hypertk::CaptureView`
(`source`, width `min(miniature width, height * aspect)`, aspect from
`source_size` once it has content, opacity 0 until it has); live while the
window is visible; a stopped picture restarts after 300 ms while live, at most
5 times (reset when `live` changes). Without a picture, or one smaller than the
miniature by more than 1 px, the plain surface with the app's icon
(`DesktopEntries::heuristic_lookup(appId)`: a theme icon, else the first letter
on `tertiaryContainer`). The carried window's copy is a second live capture of
the same address while held. Nothing is made up: a window that gave no picture
shows its icon.

**Tiles** (DeskTile): radius `min(dp(28), short side / 6)`, blended from the
frame radius with progress; window radius `WindowDecoration.rounding` when
known else 16 dp; decorations `clamp(progress * 2 - 1, 0, 1)`; carousel scale
`1 - (1 - curveScale(...)) * progress` on small screens; header 30 dp with an
18 dp icon (roomy from 96 dp: title 12 dp and, for a pointer hovering the
window, a 20 dp close button); chip 36 dp (44 touch-first) at 8 dp, at most
156 dp, "Desktop N" for numeric names; hover/focus/drop border 3 dp at 2 dp
offset (focus `outline`, else `primary`); dismiss button 24 dp at 12 dp with a
pointer; scrim 0.45 under a carried window; "No recent items" with no desks.

## 10. Navigation

*Fleet 5: not part of the shell any more. HyperWM's navigation gesture (the bottom-edge swipes, with its home and
overview outcomes) does this work, and the shell follows its `Navigation`, `Overview` and `Home` events
(docs/SHELL-P7.md section 5). What follows is the contract as it was built, kept as the record of the QML original's
navigation.*

Navigation follows `HyperwmState::raw_event`'s `Event::Unknown { name:
"bottomswipe", data }` (HyperWM reports a finger's swipe from a touchscreen's
bottom edge as its own socket2 event, crates/compositor/src/ipc/s2/s2.rs;
nothing else produces it) and plays `navigation
swipe`/`replay` data the same way (`handle`). Locked: nothing. `begin`: a new
gesture, the screen's profile (its `pxPerDp`, height; without a profile the
screen's height from `shell.screens`, else 0), `overviewOpen`, `liveTile =
!overlay_open_on(screen)` (`OverviewGesture::begin` when live). `move`:
`gesture::move_to` in dp, the stall timer (300 ms → `gesture::stalled`),
`follow` (the overview first: `OverviewGesture::update(dx, max(0, -dy),
everPaused, followsOverview)`, then `target = gesture::predicted(...)`,
`tileShown`). `end`: `gesture::release(... heightAboveEdge(dy),
releaseDistance / pxPerDp, overviewOpen)` and `finish(outcome, -velocity.y *
pxPerDp)`; `cancel`: `finish(None, 0)`. `finish` (uncommitted QML): the overview
settles first (`OverviewGesture::release`), then `overview_action`:
OpenOverview toggles recents there, CloseOverview closes all, Home without the
live tile closes all and goes home (with it, RecentsWindow brings the desktop),
Switch dispatches `PREVIOUS_DISPATCH`/`NEXT_DISPATCH` (after `closeAll` and
260 ms when an overlay is open). A swipe that does something on the on-screen
keyboard's screen hides it (`KeyboardState::request_hide("back")`). A stale
swipe ends after 30 s. The card leaves over 220 ms OutCubic.

The owner's changes after P3 replace parts of this (docs/NEXT-PORT.md 4.4,
binding over the text above): `begin` sets `wants_live_tile = !overlay_open_on(screen)`,
`live_tile` false and `overview_held_back` false and no longer begins the
overview; `follow` begins it once wanted, not live and `gesture::shows_overview`
(then `live_tile`) and holds the card back (`overview_held_back`) while it waits;
`predicted` and `release` take the screen's height in dp; `finish`'s Home closes
all while an overlay is open at home, else without the live tile calls
`ShellState::toggle_home` (a second quick swipe brings the windows back);
`ShellState::navigation_swipe` (the frame's `NavigationPull`) is handled as the
compositor's swipe; the card is also hidden while `overview_held_back`.

NavigationView: the handle while touch-first (`handle_size`; colour
`surfaceText` at 0.75; centred, `y = height - band / 2 - h / 2`; it never changes during a swipe:
the owner's changes dropped the pulse, docs/NEXT-PORT.md 4.4); the card (`surfaceContainerHigh`, 56 dp, radius
half, border max(1, dp(1)) `primary` 0.25, shadow `shadow` 0.25; icon 24 dp
`iconFor(target)` in `primary` (none: `surfaceText` 0.6), label 16 dp medium)
while here, active or leaving, the overview not open here and the tile not
shown: x clamped `dp(16)` from the sides around `originX + dx`,
y `height - band - h - dp(24) - min(up, overviewDistance) * 0.6`, opacity
`reach * (1 - exit)`,
scale `1.08 + exit * 0.15` for recents (OutBack 160 ms while active), leaving
by `dp(96)` sideways for previous/next and `dp(64)` down for none.

## 11. P1 files that P3 changes

| file | owner in P3 | change |
|---|---|---|
| `src/core/drag_controller.rs` | p3-home | replaced by the port (the stub above keeps every P1 public item) |
| `src/home/desktop_grid.rs` | p3-home | replaced by the port (keeps `GridMode`, `DesktopItem` + `icon_name`, `new`, `item_at`, `icon_rect_of`, `touched`, the props the wallpaper binds) |
| `src/widgets/folder_panel.rs` | p3-home | `host: FolderHost` becomes `pub host: Prop<FolderHost>` (`new`'s argument the initial value; the field id `folder-name:<screen>:<host>` follows it; the overlay binds it); `to_screen` becomes `pub`; the file's `#![allow(dead_code)]` goes once both hosts use it. Others map with `folder_panel.item.map_to_item(.., None)` meanwhile (what `toScreen` does) |
| `src/core/folder_state.rs` | p3-home | none in behaviour; the impl's `allow(dead_code)` goes once P3 reads it |
| `src/dock/dock.rs` | p3-home | its tests that expect P1's inert controller (a long press asks for the menu with `pre_drag` false and no drag) expect the live one (the long press lifts the item: `pre_drag` true, phase PreDrag; released in place it ends, the menu stays); the PORT line's "inert until P3" goes. The drag code itself is not changed |
| `src/wallpaper/wallpaper.rs` | p3-home | the PORT line's seam wording; its tests re-run against the real grid and controller (fix expectations only where they assumed the seam) |

No change: `core/home_items.rs` (every function of HomeItems.qml is there),
`core/shell_state.rs` (every member P3 reads is there), the other widgets
(`AppIcon`, `FolderIcon`, `DropOutline`, `ItemMenu`, `PressTracker`,
`RoundIconButton`, `WallpaperView`), `frame/frame_window.rs`. Their
"hosted by no P1 window" `allow(dead_code)`s are removed by whoever runs the
final clippy pass on the crate (SHELL.md section 3), not by P3 builders.

## 12. Requests to the shared files

For `p2-core`, to apply as written. R1 names `shell.overview_gesture`, so R2
lands first or together with it; the others are independent of each other.
The P3 stubs never panic (their modules make no window, `DragController::connect`
returns an inert controller, `OverviewGesture` is complete), so R1 and R2 can
go in at once: until the builders fill them, the shell runs as before.

**R1. `src/shell.rs`** — imports and four arms in `load_module`, its doc comment
naming P3's modules:

```rust
use crate::app_drawer::app_drawer::AppDrawer;
use crate::home::home::Home;
use crate::navigation::navigation::Navigation;
use crate::recents::recents::Recents;
// in load_module's match:
"AppDrawer" => Some(AppDrawer::new(shell).map(|module| module as Rc<dyn Module>)),
"Home" => Some(Home::new(shell).map(|module| module as Rc<dyn Module>)),
"Recents" => Some(Recents::new(shell, &shell.overview_gesture).map(|module| module as Rc<dyn Module>)),
"Navigation" => Some(Navigation::new(shell, &shell.overview_gesture).map(|module| module as Rc<dyn Module>)),
```

**R2. `src/context.rs`** — the `OverviewGesture` singleton and the live drag
controller:

- imports `crate::core::drag_controller::{self, DragController}` and
  `crate::recents::overview_gesture::OverviewGesture`;
- `ShellContext` gets `pub overview_gesture: Rc<OverviewGesture>` after
  `drag_controller` (doc: "`OverviewGesture` (Modules/Recents/OverviewGesture.qml):
  the swipe that gesture navigation shares with the overview."); the doc of
  `drag_controller` becomes "`DragController` (Core/DragController.qml).";
- `Singletons` gets the same field; `Singletons::new` gets a last parameter
  `screens: Option<hypertk::Screens>` and makes
  `let drag_controller = DragController::connect(&shell_state, &home_items,
  &folder_state, drag_controller::screen_size_of(screens));` (where
  `DragController::new()` is now) and, last, `let overview_gesture =
  OverviewGesture::new();`; `into_context` moves it;
- `ShellContext::new` passes `Some(screens.clone())`, `headless` passes `None`.

**R3. `src/services/hyperwm.rs`** — what the overview reads of
`Hyprland.workspaces`, `Hyprland.toplevels` and the monitors:

```rust
/// A workspace of `Hyprland.workspaces` (`j/workspaces`) as the overview reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkspaceInfo {
    /// The service's `Workspace::id`; -1 when it has none (a special workspace).
    pub id: i64,
    pub name: String,
    /// `Workspace::monitor`; "" for its `"?"`.
    pub monitor: String,
}

/// A window of `Hyprland.toplevels` with the `lastIpcObject` fields the overview reads (`j/clients`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClientInfo {
    /// Bare lower-case hex without `0x` (`format!("{:x}", client.address.0)`, Quickshell's `address`).
    pub address: String,
    /// `workspace.id`; -1 when it has none.
    pub workspace: i64,
    pub hidden: bool,
    pub floating: bool,
    /// `fullscreen != 0`.
    pub fullscreen: bool,
    pub focus_history_id: i64,
    /// `at` and `size`, global logical px.
    pub at: (f64, f64),
    pub size: (f64, f64),
    pub class: String,
    pub title: String,
}

/// A monitor's place in the global layout and the workspace it shows (`j/monitors` `x`, `y`, `activeWorkspace.id`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonitorPlace {
    pub name: String,
    pub x: f64,
    pub y: f64,
    /// -1 when it has none.
    pub active_workspace: i64,
}
```

`HyperwmState` gets `pub workspaces: Prop<Vec<WorkspaceInfo>>`, `pub clients:
Prop<Vec<ClientInfo>>`, `pub monitor_places: Prop<Vec<MonitorPlace>>` (empty
without a backend; tests set them), filled in `apply_change` from the service's
`workspaces()`, `clients()` (in the service's order) and `monitors()`: all three
on `Change::Connection(Connected)`, `workspaces` on `Change::Workspaces`,
`clients` on `Change::Clients`, `monitor_places` on `Change::Monitors` and
`Change::FocusedMonitor`. No new function: the overview's refresh is
`refresh_monitors()`.

**R4. `src/services/toplevels.rs`** — `Toplevel.close()` (the dock menu's "Close
window"): a private `close: Rc<dyn Fn()>` in `ToplevelData`;
`pub fn new_with_close(id, app_id, title, activated, screens, activate, close)
-> Toplevel` beside `new` (which keeps its signature, its close doing nothing);
`pub fn close(&self)`; the foreign-toplevel backend's close calls
`hypertk_svc_wayland::Toplevel::close`, the HyperWM-clients fallback dispatches
`closewindow address:0x<hex>`.

**R5. Manifests** — nothing left: `rustix` (`process`, for the uninstaller's
effective user) is what P3 needed, and P2's contract has added it (root
`rustix = { version = "1.1", features = ["fs", "process"] }`, the crate's
`rustix.workspace = true`). Everything else P3 uses was already there.

**R6. `docs/SHELL.md`** — section 4's field list adds `overview_gesture`;
section 7 names P3's four modules in `load_module`; section 14's rows of
`core/drag_controller.rs`, `home/desktop_grid.rs`, the item menus and
`drawer_pointer_played` say "filled by P3 (docs/SHELL-P3.md)". (P2's contract
has written these, section 4's creation order included: `DragController::connect`
and `OverviewGesture::new`.)

Nothing else: `main.rs` and `core/mod.rs` already declare P3's modules; the
modules make their own per-screen windows (no `screen_shell.rs` change); the
targets register themselves (no `ipc.rs` change).

## 13. File mapping

| QML | Rust | owner |
|---|---|---|
| `Modules/AppDrawer/AppDrawer.qml` | `src/app_drawer/app_drawer.rs` | p3-drawer-navigation |
| `Modules/AppDrawer/DrawerWindow.qml` | `src/app_drawer/drawer_window.rs` | p3-drawer-navigation |
| `Modules/AppDrawer/DrawerContent.qml` | `src/app_drawer/drawer_content.rs` | p3-drawer-navigation |
| `Modules/AppDrawer/DrawerDragZone.qml` | `src/app_drawer/drawer_drag_zone.rs` | p3-drawer-navigation |
| `Modules/AppDrawer/AppCell.qml` | `src/app_drawer/app_cell.rs` | p3-drawer-navigation |
| `Modules/AppDrawer/AppMenu.qml` | `src/app_drawer/app_menu.rs` | p3-drawer-navigation |
| `Modules/AppDrawer/ScrollThumb.qml` | `src/app_drawer/scroll_thumb.rs` | p3-drawer-navigation |
| `Modules/AppDrawer/SearchField.qml` | `src/app_drawer/search_field.rs` | p3-drawer-navigation |
| `Modules/Navigation/Navigation.qml` | `src/navigation/navigation.rs` | p3-drawer-navigation |
| `Modules/Navigation/NavigationWindow.qml` | `src/navigation/navigation_window.rs` | p3-drawer-navigation |
| `Modules/Home/Home.qml` | `src/home/home.rs` | p3-home |
| `Modules/Home/HomeOverlayWindow.qml` | `src/home/home_overlay_window.rs` | p3-home |
| `Modules/Home/DesktopGrid.qml` | `src/home/desktop_grid.rs` | p3-home |
| `Modules/Home/DragView.qml` | `src/home/drag_view.rs` | p3-home |
| `Modules/Home/DropTargetBar.qml` | `src/home/drop_target_bar.rs` | p3-home |
| `Modules/Home/DropTargetButton.qml` | `src/home/drop_target_button.rs` | p3-home |
| `Modules/Home/HomeToast.qml` | `src/home/home_toast.rs` | p3-home |
| `Modules/Home/UninstallDialog.qml` | `src/home/uninstall_dialog.rs` | p3-home |
| `Modules/Home/Uninstaller.qml` | `src/home/uninstaller.rs` | p3-home |
| `Core/DragController.qml` | `src/core/drag_controller.rs` | p3-home |
| (dev hooks' keys, new) | `src/home/played_key.rs` | contract (final) |
| `Modules/Recents/Recents.qml` | `src/recents/recents.rs` | p3-recents |
| `Modules/Recents/RecentsWindow.qml` | `src/recents/recents_window.rs` | p3-recents |
| `Modules/Recents/DeskTile.qml` | `src/recents/desk_tile.rs` | p3-recents |
| `Modules/Recents/OverviewGesture.qml` | `src/recents/overview_gesture.rs` | p3-recents |
| `Modules/Recents/Spring.qml` | `src/recents/spring.rs` | p3-recents |
| (ScreencopyView's sources, new) | `src/recents/thumbnails.rs` | p3-recents |
| `Core/WorkspaceRules.qml` | `src/core/workspace_rules.rs` | p3-recents |

PORT-MAP's names hold, with `thumbnails.rs` and `played_key.rs` new.

## 14. Logging

| text | level | file |
|---|---|---|
| `Uninstalling {app} failed ({key}): {output}` | warn | home/uninstaller.rs |
| `{screen}: {error}` (a window that cannot be made) | warn | the four modules |
| `thumbnails: {error}` (no `Capture`; new) | warn | recents/thumbnails.rs |

A workspace-rules read that fails keeps the ranges it had, silently, as the
QML's `Process` does.

## 15. Tests

SHELL.md section 17's rules hold: expectations from the QML's code and
constants, hyper-shell-logic (the verified port of the JS), AOSP and Qt's
documented behaviour, never from running the code under test; unit tests in
each file's `#[cfg(test)] mod tests`; headless item tests under
`HeadlessWindow` on `ShellContext::headless` with `ScreenInfo::fixed`
(1280×720@1 and 720×1280@1 phone-like; the dock edge from P0's `profile`);
times driven through the window's frames and an `EventLoop` with bounded
dispatches; rig tests `#[ignore = common::RIG]` in each owner's
`tests/rig_*.rs`, reaching the rig's helpers through `tests/common` (read-only
for P3) and writing their own fixture applications at run time under
`common::test_dir(..)/share/applications/` (`Exec` = `$HYPERTK_TOPLEVEL`, else
HyperTK's target directory beside this workspace, as `rig_wallpaper_dock.rs`
finds `hypertk-pointer`; app ids `org.example.Rig*`), passed as `XDG_DATA_DIRS`.
Input in the rig: `hypertk-pointer` (`$HYPERTK_POINTER`) for the mouse,
`hypertk-keyboard` (`$HYPERTK_KEYBOARD`) for keys, the modules' dev IPC for
fingers (`HYPER_SHELL_DEV=1`): the rig has no touchscreen, so fingers and
`bottomswipe` come through the QML's own dev hooks, exactly as P6 drives both
shells.

**p3-drawer-navigation**

- `app_drawer`: `drag_surface` for points in the dock, the cutout, the windows'
  area and a band (P0 `profile::drawer_geometry` values); `state_json` text
  (rounding to 1/1000, member order); `hold`/`letgo` against ShellState
  (refusals, `toFixed(3)`); `key` names; `search` on a closing drawer opens on
  the focused screen; the player's steps (`round(ms / 16)`, a zero move is a
  tap).
- `drawer_window`: `window_visible`, `window_keyboard` (exclusive while all
  apps holds the keyboard, not on a drag from closed), `input_region`
  (`pixels_inside` of fractional cutouts).
- `drawer_content` (headless, fixture desktop entries through
  `DesktopEntries::set_entries`): `results` order (folders first, launch order,
  search across folders) equals `apps_model::list_entries`; `metrics` equal
  `all_apps_layout::layout` for phone, tablet and desktop profiles; key handling
  table of section 7 (Enter launches the first result only with a query or
  after navigation; Left/Right go to the field with text unless `gridKeys`; the
  dialog and the folder first); a played tap launches (HomeItems records the
  launch) and closes all apps; a long press at 375 ms lifts the icon with a
  pre-drag and the menu (live controller), 16 dp of travel closes the menu
  (`drag_started`); a mouse drag past 8 dp lifts at once without a menu; the
  zone `allApps` published after 16 ms with only the cells whose icon centre is
  in view; hover rules (1 px arming, touch cooldown 1000 ms); `reset` on
  reopening; a large-screen side tap closes, a phone's does not.
- `drawer_drag_zone`: a finger past `ceil(slop)` along the axis begins a drawer
  drag and follows 1:1; a refused begin gives up; on the list at its top it
  closes, away from its top it scrolls (`contentY` clamped) and flings with
  `drawer::velocity`; a mouse never swipes; standing aside.
- `app_cell`: press shown only while pressable, not taken or spoiled; right
  button asks for the menu; the accept circle scale 1.2 over 100 ms.
- `app_menu`: `actions_for` rows ("Keep in dock"/"Remove from dock", then the
  entry's actions with their icons).
- `scroll_thumb`: thumb geometry (`max(dp(48), track * heightRatio)`, `y`),
  opacity timings 100/400 ms, `scroll_to`.
- `search_field`: the field announces `search:<screen>` (auto show only on a
  tap), Backspace removes the selection or one grapheme, Enter reaches the key
  handler as Return, Left/Right/Home/End.
- `navigation`: every `tst_navigation_gesture` case is P0's; here: `handle` of
  begin/move/end sequences gives `target` and the actions (OpenOverview toggles
  recents, Home without live tile goes home, Switch dispatches the classic strings
  through the headless adapter's `dispatched()`, after 260 ms with an overlay
  open); the stall timer pauses at 300 ms; `KeyboardState::request_hide("back")`
  only for outcomes other than None on the keyboard's screen; locked ignores
  everything; `replay_steps` parsing; `icon_for`, `label_for`, `outcome_name`.
- `navigation_window`: `handle_size` (108/220 dp × 4 dp, never changing during
  a swipe: docs/NEXT-PORT.md 4.4);
  window height for card and handle; card x clamping, y and exit offsets.
- `tests/rig_app_drawer.rs`: `ipc shell drawer` maps `hyper-shell:appdrawer`
  on the overlay layer and `appdrawer state` reaches open with progress 1;
  `appdrawer search "Rig F"` then `appdrawer key enter` starts `Rig Files`
  (`hyperctl clients -j` shows `org.example.RigFiles`) and closes all apps; typing
  with `hypertk-keyboard` filters the same way; with 40 fixture applications a
  `hypertk-pointer` wheel scroll over the grid moves it (the screenshot's cells
  shift up, the header's line appears); a
  `hypertk-pointer` mouse drag of a cell onto the dock (its rect from `home
  state`) pins the app (`dockItems` grows).
- `tests/rig_navigation.rs`: with a touch-only `HYPER_SHELL_INPUT` the handle's
  pixels at the bottom centre (size from P0's profile and `handle_size`); played
  swipes (`navigation swipe`, synthetic `bottomswipe` data built from
  `gesture`'s thresholds, never recordings of this machine): a slow swipe up
  with a rest opens the overview (`hyper-shell:recents` maps, `recents state`
  open), a fast one goes home (the wallpaper in the overlay layer), along the
  edge switches windows between two fixture clients (`hyperctl activewindow`);
  `navigation replay` with a fixture recording under
  `tests/fixtures/p3-drawer-navigation/navigation/` (removed in fleet 5 with the navigation). (`hypertk-pointer` cannot drive navigation:
  only a touchscreen produces `bottomswipe`; this is the closest working form.)

**p3-home**

- `drag_controller` (headless, `connect` on a headless context with fixture
  entries and a ready settings store): begin refusals (active, locked, empty
  screen); pre-drag to drag at 16 dp path length (`starts_drag`); a pre-drag
  released in place emits `pre_drag_ended` then `ended`; clamping with
  `screen_size_of`; targets from published zones equal `drag_targets::resolve`;
  `accepting_item` for dock, all apps and desktop folders; timers: spring load
  500 ms closes all apps, reorder 650 ms gives `home_grid::reorder`'s preview (or
  none on a full grid), folder exit 400 ms, spring-loaded exit 500 ms, settle
  `duration + 250`; every `applyDrop` branch commits the model P0's
  `home_items` functions give and returns the QML's result (action, animation,
  rect, duration from `drop_duration`); `cancelledResult` fly back vs fade;
  `confirm_uninstall`; lock cancels and answers no; `hides_item`/`hides_app`.
- `desktop_grid`: `layout` equals `home_desktop::grid` and `icons`
  `icon_metrics`; `items` decorated from fixture entries (letter tile names,
  folders' previews); `item_at` and `icon_rect_of` equal `home_desktop::item_at`
  and `home_grid::icon_rect`; spring-loaded outlines take turns on `outline_key`
  changes and fade 500 ms; reorder previews move cells over 150 ms; `fit` calls
  `fit_desktop` on a grid change and once ready; hover after a touch waits
  500 ms.
- `home_overlay_window` (headless `HomeOverlay`): `input_rect` cases (dialog,
  feeding, menu outside a drag, drag, folder: work area ∪ panel) minus the
  keyboard rect; `takes_keyboard` and the `homeOverlay` keyboard hold;
  `open_menu` rows for every `(kind, container)` of `menu_actions` with the
  QML's labels and the dock entry's windows; a right click lifts a folder app
  with its popup; a pointer drag past `dp(8)` lifts without; keys in order
  dialog, menu, folder; the dock's `item_menu_requested` opens the menu here;
  `desktop`/`desktopGrid` zones.
- `drag_view`: capture of app and folder; lift scale `(size + dp(6)) / size`
  over 150 ms; landing positions from `drop_animation` with
  `drag_motion::decelerate`; `animation_done` at the end; a pre-drag fade over
  150 ms; 0.65 over a button.
- `drop_target_bar`/`drop_target_button`: names per source (`drop_buttons`),
  `buttons` equal `drop_bar_buttons`, text hidden when `drop_bar_fits` is false,
  `selected`, the published hit rects, 175 ms InQuad fade, labels and symbols.
- `home_toast`: 3.5 s, 150 ms fade, placement; `uninstall_dialog`: shown only on
  the pending screen, keys and taps (`play_tap` inside the buttons, the card,
  outside), the kind's texts.
- `uninstaller`: with a fixture `flatpak` program on the PATH of the code under
  test (`HYPER_SHELL_FLATPAK` pointing at it; it prints a list with user and
  system installations and fails with polkit-like stderr for the system one):
  the list and uninstall commands, `needsAuthorization`, the queue; AppImage
  removal on fixture files under the test's directory (owned file and entry
  removed, a symbolic link refused as `notOwned`, a missing entry `failed`, the
  fallback entry found by its text); `remove_app` on success; the warning text.
- `folder_panel` (P1 file): the host prop rebinds the field id; `to_screen`.
- `dock`, `wallpaper` (P1 files): their tests against the live controller
  (section 11).
- `tests/rig_home.rs` (fingers through `home press/longpress/move/release`, the
  pointer through `hypertk-pointer`): an app placed with `home place` is drawn
  at its cell (screenshot of its letter tile); long-pressed it shows its menu
  (`home state` menu after 400 ms), dragged to another cell it moves there; onto
  another app it makes a folder (`folders`, the ring before the drop); `home
  folder` maps `hyper-shell:home` with an exclusive keyboard and the panel;
  `home key tab`, `home type Games`, `home key enter` rename it; an app dragged
  from all apps (played finger on "drawer") over the bar's desktop button for
  600 ms closes all apps and shows the desktop, released on a free cell places
  it, a second one dropped on it makes a folder; a drop on Remove removes; a
  `hypertk-pointer` right click on a desktop icon opens its menu.

**p3-recents**

- `overview_gesture`: done (its test in the stub).
- `spring`: steps equal `motion::step` with `min(64, dt)` frame by frame (first
  frame 16.67 ms); settles at the threshold and emits once; `jump`, `animate`
  with velocity, `offset`, `animated` off.
- `workspace_rules`: the rules (`j/workspacerules` replies through the headless
  adapter's requests in this contract, and a fixture stand-in program for `HYPER_SHELL_HYPERCTL`, removed in fleet 5;
  now the embedded host's `Host::workspace_rules`, contract 1.6, docs/SHELL-P7.md section 6)
  give `workspace_rules::ranges`; re-read on `configreloaded`,
  `monitoradded(v2)`, `monitorremoved(v2)`; a read asked during a read runs once
  more; nothing outside HyperWM.
- `recents`: `add_desk` keys and tokens, `remove_desk`, `keep_desk_number`,
  `clear_desks`, `resolved_desks` equal `resolve_pending` with the rules' ranges;
  `state_json` text; the IPC refusals; the played drag's steps and the hold's
  500 ms delay.
- `recents_window` (headless `RecentsOverview` with the adapter's props set):
  `desks` equal `recents_layout::desks` with entries joined; `window_list` placed
  in the area; `result` equals `layout`; open atomically settles with
  `transition::settle`'s timing and the easing table; a gesture follows
  `swipe_shift`/`resist_fraction`, attaches over 300 ms, settles per outcome,
  "home" goes home and fades out after `raise::DURATION_MS` (300 ms); `launch` dispatches the focus
  strings (through `dispatched()`), hands back on demand and focuses after
  120 ms; pointer modes (8 × max(1, dp) slop, finger vs mouse), scrolling with
  the 0.25 overscroll and `snap_target`, dismissing (`dismiss_commits`, windows
  closed, `refuseTimer` restoring a desk whose windows stay 2.5 s), carrying
  (pick up at 400 ms, `carry_outcome` branches, edge scrolling, hidden windows
  pruned), the wheel (`wheel_step`, 150 ms guard), keys (`neighbour`, Enter on
  the buttons, Delete), Clear all (every tile leaves, windows closed after
  300 ms), add-desk fades (33/50 ms) and the new desk's spring-in; revealing
  (pictures, empty desk, three ticks); keyboard focus states.
- `desk_tile`: springs to the layout, dismiss drag and release, spawn;
  `window_at` topmost; `pictured` (a desk without windows never is);
  `desk_label`; header, chip and border visibility rules; picture restarts at
  300 ms, at most 5 (with `Thumbnail::detached` emitting `stopped`).
- `thumbnails`: `none()` gives no pictures; `window` with an address parses the
  hex.
- `tests/rig_recents.rs`: two `hypertk-toplevel --animate --color` fixture
  clients; `ipc shell recents` maps `hyper-shell:recents`, `recents state` lists
  the desk with both windows, and the screenshot shows each window's colour
  inside its miniature (positions from `recents state` tiles and `hyperctl
  clients` geometry scaled by the tile's scale) and changes between two shots
  (live); `recents drag` up on the tile closes both windows (`hyperctl clients`
  no longer lists them); `recents add right` then a `hypertk-pointer` click on
  the new desk switches to its workspace (`hyperctl activeworkspace`); Escape
  (`recents key escape`) returns to the desk.

## 16. Done

A builder is done when its files implement this contract with no `todo!()` left
and every stub `allow` removed; `cargo build --offline -p hyper-shell` and
`cargo test --offline -p hyper-shell` pass (its tests and everything that passed
before); its files are clean under clippy `-D warnings` and the glibc check
(rustup's musl toolchain); `cargo check --offline --workspace --all-targets`
passes; its rig tests pass in the rig (`cargo build -p hyper-shell -p hyper-settings`, then
`cargo test --offline --locked -p hyper-shell -- --ignored --test-threads=1`: each test
starts its own rig around the shell binary, docs/SHELL.md section 17); `cargo xtask license-check` and `check-glibc` pass. The result lists what
passes with numbers and every contract issue, including any section-12 item that
had not landed.
