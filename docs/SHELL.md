# hyper-shell in Rust: the shell's structure and the contracts of phases P1 and P2

Version 0.0.1. **The shell runs only inside HyperWM** (docs/SHELL-P7.md): one
binary, `hyper-shell`, is HyperWM with the shell built in, on HyperTK's embedded
backend. The variant that ran as a Wayland client, which this document was first
written for, is removed, and so is the comparison with the QML original; the sections that
described them (5, 6, 8, 10, 17, 19, 36) are rewritten for the embedded shell,
and the rest of the text keeps its P1 wording only where it still holds.
Sections 1 to 19 are the shell's structure and the contract of
phase P1; sections 20 to 35 the contract of phase P2 (its eight build agents:
`p2-core`, `p2-notifications`, `p2-shade`, `p2-quick-settings`,
`p2-tiles-network`, `p2-tiles-display`, `p2-tiles-tools`,
`p2-osd-power-tray-dialogs`), which adds to P1's sections where it says so.
Phase P3's contract is `docs/SHELL-P3.md`, the screenshot application's
`docs/SCREENSHOT.md`, hyper-dialog's `docs/DIALOG.md`. Fleet 3: phase P4
(the lock screen, the on-screen keyboards) and the plan of the shared files
for the whole fleet are `docs/SHELL-P4.md` (section 12: P5 and the idle
policy of `docs/SHELL-P5.md`, the owner's newest changes of
`docs/NEXT-PORT.md` and the settings application of `docs/SETTINGS.md` plug
in there; the shared files are `shell-core`'s in that fleet).

Binding for the build agents of phase P1 (`shell-core`,
`shell-surfaces`, `shell-wallpaper-dock`), together with the stubs in
`crates/hyper-shell/src/`: the stubs' public items (names, types, signatures,
doc comments) are as binding as this text. Where something cannot work as
written, implement the closest working form, keep the other owners' files
compiling, and report it under `contract_issues`. HyperTK's `docs/API.md`
section 2 (threading, errors, logging, unsafe, portability, headers, tests)
and the translation rules of `docs/PORT-MAP.md` section 3 (with HyperTK's
`docs/api/hypertk.md` section 10, which overrides them) apply. The reference
is the QML original's working tree as it is now.

Contents: 1 Scope, 2 Ownership, 3 Conventions, 4 The shell context,
5 Services, 6 Startup, shutdown, command line, 7 Screens and modules,
8 Windows, 9 IPC, 10 Dev hooks, 11 Settings, 12 Theme, fonts, shaders,
13 Panel details, 14 Phase seams, 15 Logging, 16 File mapping, 17 Tests,
18 Done, 19 Rendering decisions against the QML original; phase P2: 20 Scope,
21 Ownership, 22 Conventions, 23 The shell context, 24 Services, 25 Native
replacements, 26 Modules, screens, the panel, 27 Windows, 28 IPC, 29 Dev
hooks, 30 Agents and dialogs, 31 Quick settings and the shade, 32 Logging,
33 File mapping, 34 Tests, 35 Done.

## 1. Scope

P1 ports, 1:1 (the same behaviour, layout rules, constants, IPC functions and
dev hooks): `shell.qml`, `ScreenShell.qml`; the Core files P1's modules need;
all ten `Widgets`; `Modules/Frame`; `Modules/Panel/Panel.qml`;
`Modules/Wallpaper/Wallpaper.qml` (image and shader; the video is P5);
`Modules/Dock` (with `DockDefaults.qml`); `Modules/Debug`; the shaders
`frame.frag` and `wallpaper.frag`; `tools/hyper-shell.in` (the command line)
and `tools/build-shaders.sh` (`build.rs`).

**The Core files, checked against the QML** (PORT-MAP section 6 named a set;
this is the decided one): `Fonts`, `WindowDecoration`, `Inputs`,
`Overrides`, `RunningApps`, `ScreenProfile`, `Settings`, `ShellState`,
`Theme`, `Version` as PORT-MAP says, and besides:

| file | why it is in P1 |
|---|---|
| `Core/HomeItems.qml` | the dock's items (`Dock.qml` `HomeItems.dock()`, `keyOf`, `entryOf`, `resolve`), DockDefaults' pins reach the dock only through it, RunningApps keys apps with `keyOf` |
| `Core/KeyboardState.qml` | ScreenProfile's `keyboardInset` and `keyboardRect`, the frame's dock stash, FolderPanel's name field; its IPC target `frame` (`frame inset` is the dev hook for trying the frame without the keyboard) |
| `Core/FolderState.qml` | DockButton opens dock folders there; FolderPanel and the wallpaper read it |
| `Modules/Shade/ShadeControl.qml` | the panel's and the desktop's pull of the shade, the frame's shade surface (the shade itself is P2) |

`Core/PidFile.qml` is not used by any P1 file (NightLight and ScreenRecorder
use it): it moves to P2. `Core/DragController.qml` and
`Modules/Home/DesktopGrid.qml` are P3; P1 holds their **seams** (section 14).

Sizes: 5,404 lines of QML, GLSL and launcher in the current tree (PORT-MAP's
P1 count was 4,683 before the four files above).

## 2. Ownership

Three builders work in parallel; every file belongs to one owner; nobody edits
another owner's file. A builder may add private submodules only inside its own
files (`mod foo;` in `x.rs`, the file in `src/<dir>/x/foo.rs`).

**Final, written by the contract, never edited by builders**: `src/main.rs`,
every `mod.rs` (`core`, `services`, `widgets`, `frame`, `panel`, `dock`,
`wallpaper`, `home`, `shade`, `debug`), `src/shaders.rs`, `build.rs`,
`crates/hyper-shell/shaders/*`, hyper-shell-logic's `catalogue/` (the settings keys, section 11),
`data/fonts/*`, this document. A needed change is a contract issue.

| owner | files |
|---|---|
| `shell-core` | `src/main.rs` (historical: `src/cli.rs`, removed), `context.rs`, `ipc.rs`, `shell.rs`, `screen_shell.rs`; `src/services/{hyperwm,toplevels,desktop_entries,battery,network,clock}.rs`; `src/core/{fonts,folder_state,home_items,window_decoration,inputs,keyboard_state,overrides,running_apps,screen_profile,settings,shell_state,theme,version,drag_controller}.rs`; `src/shade/shade_control.rs`; `src/debug/profile_overlay.rs`; `tests/common/mod.rs`, `tests/rig_shell.rs`; **the crate's `Cargo.toml`** |
| `shell-surfaces` | `src/widgets/{app_icon,drop_outline,folder_icon,folder_panel,icon,item_menu,press_tracker,round_icon_button,toggle_switch,wallpaper_view}.rs`; `src/frame/{edge_exclusion,frame_window}.rs`; `src/panel/panel.rs`; `tests/rig_frame_panel.rs` |
| `shell-wallpaper-dock` | `src/wallpaper/wallpaper.rs`; `src/dock/{dock,dock_button,dock_defaults}.rs`; `src/home/desktop_grid.rs` (the seam); `tests/rig_wallpaper_dock.rs` |

Already complete in the stubs (their owner keeps and tests them):
`core/version.rs`, `core/drag_controller.rs` (the inert seam),
`shade/shade_control.rs`, `home/desktop_grid.rs` (the empty seam),
`services/network.rs` (no backend in P1), `shell::module_names`,
`screen_shell::exclusion_size`, the data types in `item_menu.rs`
(`MenuAction`, `MenuSide`), `folder_icon.rs` (`PreviewItem`),
`toplevels.rs` (`Toplevel`, `WindowSnapshot`, `snapshot`),
`desktop_entries.rs` (`AppEntry` but `command`), `settings.rs`
(`KeyboardPosition`, the catalogue tests).

The crate's manifest is shell-core's (one write of the complete file). It
already has every dependency the three builders need: `hyper-shell-logic`,
`hypertk`, `hypertk-color`, `hypertk-shaders`, `hypertk-svc-desktop`,
`hypertk-svc-hyperwm`, `libc`, `log`, `serde`, `serde_json`; build:
`hypertk-shaders` (compiler); dev: `hypertk-xtask`, `png`. shell-core adds
`hypertk-svc-wayland` and `hypertk-svc-system` (root
`[workspace.dependencies]` by relative path, `Cargo.lock` offline) once they
build, and `hypertk = { workspace = true, features = ["testing"] }` under
`[dev-dependencies]` once HyperTK's manifest declares the feature (its
`src/testing.rs` with `HeadlessWindow` is being added by the fixes agent;
`docs/api/hypertk.md` section 9). The other builders report any further need
to shell-core's result instead of editing.

## 3. Conventions

- **Components.** A QML component is a `pub struct` with `pub fn new(shell:
  &Shell, ...) -> Rc<Self>` (windows: `Result<Rc<Self>, hypertk::Error>`);
  an item's root is `pub item: Item`, a window's `pub window: LayerWindow`.
  The creator keeps the `Rc` (a field of the parent) for the object's life;
  closures that need the object capture `Rc::downgrade` (no cycles).
- **Members.** QML `readonly property` → `pub x: Memo<T>`; a property the
  parent sets or binds → `pub x: Prop<T>`; `signal` → `pub x: Signal<T>`;
  a function called from outside → `pub fn`. Names are the QML's in snake
  case, the doc comment names the QML member in backticks. Internal QML
  properties may stay private. Public items are the stub's; a builder may
  add private fields and items; a missing public item is a contract issue
  (add it, additively, in your own file, and report it).
- **Numbers.** Layout values are `f64` in the screen's logical pixels, as
  hyper-shell-logic computes them; rectangles are
  `hyper_shell_logic::geometry::Rect`. Item geometry is HyperTK's `f32`:
  convert at the item with `core::item_rect` / `core::layout_rect`. Times are
  ms `f64` from `core::now_ms()` (`Date.now()`). JS number semantics where
  they show (`Math.round`, `toFixed`, number to text) use
  `hyper_shell_logic::js`.
- **Order of effects.** QML runs a property's handlers at each assignment;
  `Prop::set` outside a batch does the same, so a QML sequence of
  assignments stays a sequence (no `batch` where the QML has none; input and
  frame handlers already run in HyperTK's batch). `Qt.callLater(f)` → the
  loop's idle callback (`EventLoop::add_idle`); `Timer` → `hypertk::Timer`;
  `Behavior` → `Prop::behavior(Anim::duration_ms(..).easing(..))`;
  `NumberAnimation`/`SequentialAnimation`/`ScriptAction` →
  `hypertk::PropertyAnimation`/`SequentialAnimation`/`ScriptAction`;
  `FrameAnimation` → `hypertk::FrameAnimation`.
- **Handlers** as `docs/api/hypertk.md` section 10 maps them: `MouseArea` →
  an exclusive `PointHandler` (+ `HoverHandler`/`TapHandler`); accepted
  devices map to HyperTK's device classes (a mouse is not a finger).
- **Enums.** Closed sets internal to the shell are enums (`DrawerState`,
  `DragPhase`, `FolderHost`, `KeyboardMode`, `BatteryState`,
  `ExclusionEdge`, `DockAction`, `MenuSide`, `GridMode`); open string sets
  the QML passes through (shade panel, menu host, played surface, settings'
  enum keys) stay `String`.
- **Headers.** A ported file starts with
  `// Ported from hyper-shell (Apache-2.0):` / `//   <QML file>` /
  `// See LICENSES/Apache-2.0.txt.` and `// PORT:` lines for deviations; a
  new file with `// hyper-shell, no QML counterpart: ...`. Upstream notes the
  QML file carries (DankMaterialShell, AOSP) stay in the Rust file.
- **Stubs** start with `#![allow(unused_variables, dead_code)]`: the owner
  removes it when the file is done. Dead-code warnings in the final files
  go away as the owners wire them; each builder keeps its own files free of
  warnings and clippy findings, and the last one to finish runs clippy
  `-D warnings` on the whole crate.
- **unsafe** only in hyper-shell-logic's `core/local_time.rs` (`localtime_r`), with `// SAFETY:`; the shell's
  clock and hyper-settings' minute clock use its safe `local_time::at` and `now`.

## 4. The shell context

QML singletons become one context created once: `context::Shell =
Rc<ShellContext>`, passed to every constructor. Fields (see `context.rs`):
`app` (`None` only headless), `hooks` (`DevHooks`, section 10), `ipc`,
`screens`, `screen_names`, `services` (section 5), and the singletons:
`overrides`, `settings`, `theme`, `fonts`, `inputs`, `window_decoration`,
`keyboard_state`, `shell_state`, `shade_control`, `home_items`,
`running_apps`, `folder_state`, `drag_controller` (`DragController`,
Core/DragController.qml), `overview_gesture` (`OverviewGesture`,
Modules/Recents/OverviewGesture.qml: the swipe that gesture navigation shares
with the overview; P3, docs/SHELL-P3.md section 12); P2's singletons are made
on first use through accessors (section 23).

`ShellContext::new(app, hooks)` creates, in this order: the IPC server
(`ipc::bind`; `AddrInUse` → error, section 6); the services (HyperWM,
desktop entries, toplevels, battery, network, clock); `Overrides::from_env`;
the settings source and the notices of failing settings files (section 11);
`Settings::open` (section 11); `Theme::new`; `Fonts::load`
(the app's font database, the data directory); `Inputs::new`;
`WindowDecoration::new`; `KeyboardState::new`; `ShellState::new`;
`ShadeControl::new`; `HomeItems::new`; `RunningApps::new`;
`FolderState::new`; `DragController::connect` (P1: `DragController::new`;
P3's R2 switches it, with the new `screens` parameter of
`Singletons::new`); `OverviewGesture::new` (R2); then registers the IPC targets
`shell` (`ShellState::register_ipc`) and `frame`
(`KeyboardState::register_ipc`) and keeps their handlers. The QML creates
singletons on first use; creating them all at the start changes nothing
observable (ScreenProfile reads every one of them at once anyway).

`ShellContext::headless(options)` makes the same context without Wayland,
settings files, IPC or service backends, for unit tests: `Settings::in_memory`, the
adapters' `headless()` constructors, `Fonts::fallback()`, `screen_names`
from the options. shell-core implements `headless`, `ScreenProfile::new`
and the singletons' constructors first: the other builders' unit tests use
them (until then those tests fail; they are written against this contract
anyway, and their builders finish once shell-core's pieces have landed).

## 5. Services

The QML reads Quickshell's service types; the shell reads narrow adapters in
`src/services/` (shell-core's), each bound to a HyperTK service. Builders of
modules use only the adapters.

| adapter | replaces | bound to | without backend |
|---|---|---|---|
| `HyperwmState` | `Hyprland.monitorFor(s).lastIpcObject`, `refreshMonitors()`, `focusedMonitor`, `rawEvent`, `dispatch()`, `hyperctl -j` requests | `hypertk_svc_embed::Compositor` (docs/SHELL-P7.md section 7.1): the model's outputs, windows and workspaces, its subscription for `raw_event`, `Compositor::dispatch`; the decoration options and workspace rules come from contract 1.6's `Host::option` and `Host::workspace_rules` (docs/SHELL-P7.md section 6), not from requests | no monitors, no events, requests fail `NotConnected` |
| `Toplevels` | `ToplevelManager.toplevels`, `activeToplevel`, `Toplevel.{appId,title,activated,screens,activate()}` | the compositor's windows (`Compositor::windows()`, docs/SHELL-P7.md section 7.2): `app_id`, `title`, `activated` (the focused window), `screens` (the window's output name), `activate()` as `focuswindow` by address | empty |
| `DesktopEntries` | `DesktopEntries.{applications,byId,heuristicLookup,applicationsChanged}`, `DesktopEntry.{id,name,icon,categories,execString,command,execute()}` | `hypertk_svc_desktop::Applications` (entries without `Exec` kept: they give windows icons; launching one fails) | no entries |
| `Battery` | `UPower.displayDevice.{percentage,state,isLaptopBattery}` | `hypertk_svc_system::upower::UPower`'s display device (`PowerDevice`, `DeviceKind`, `DeviceState`, `UPowerChange`) | not a laptop battery |
| `Network` | `Networking` (first Wi-Fi device, its connected network's `signalStrength`, a connected wired device) | NetworkManager in P2 (HyperTK batch 4) | no devices (P1) |
| `SystemClock` | `SystemClock { precision: Minutes }` | a timer to each minute boundary, `hyper_shell_logic::core::local_time` | `fixed(time)` |

Both service crates exist in HyperTK as stubs being specified now (their
contracts will be `docs/api/hypertk-svc-wayland.md` and
`docs/api/hypertk-svc-system.md`); what the shell needs from them, should
their contracts differ: from foreign toplevels, the list in the
compositor's order with each toplevel's app id, title, activated state and
the outputs it is on, all with change notification, `activate()`, and the
active toplevel; from UPower, the display device's `Percentage` (0 to 100),
`State` (0 to 6), `Type` and `PowerSupply` with change notification.
Quickshell's semantics the adapters keep: a desktop entry's id is the file
id without `.desktop`; `byId` matches exactly, then in lower case, and sees
`NoDisplay` entries; `heuristicLookup` is `byId`, then the first entry whose
`StartupWMClass` equals the name, then the same ignoring case;
`applications` are the entries of type Application that are neither
`Hidden` nor `NoDisplay` (no `OnlyShowIn`/`TryExec` filtering); UPower's
percentage is divided by 100; `isLaptopBattery` is `Type == Battery (2) &&
PowerSupply`.

**Backends.** Both adapters have one backend each: the embedded
compositor's (docs/SHELL-P7.md sections 7.1 and 7.2). The foreign-toplevel
backend and the interim HyperWM-clients backend of the Wayland client days are
removed. `Battery::connect` follows `hypertk_svc_system::upower::UPower` on
`Bus::system()` (`PowerDevice::fraction`, `state`, `is_laptop_battery`).
`HyperwmState::raw_event` is emitted from an idle callback, after the
service applied the event (the service calls its event subscribers before);
`refresh_monitors` re-fetches every model (the service has no monitors-only
refresh). A headless `HyperwmState` holds requests until a test answers them
(`take_requests`, `PendingRequest::answer`) and records dispatches
(`dispatched`).

Launching (`DesktopEntries::launch`, Quickshell's `execute()`):
`hypertk_svc_desktop::launch` with the action id; a `Terminal=true` entry in
`terminals::preferred_terminal` (PORT: Quickshell ignores `Terminal`).

P4's adapters (`pam`, `input_method`, `accessible_focus`, `logind`, fields of
`Services` made after the agents): docs/SHELL-P4.md section 7.

## 6. Startup, shutdown, command line

`hyper-shell` (`src/main.rs`; the QML launcher `tools/hyper-shell.in` is
replaced by the binary, which is HyperWM with the shell inside; docs/SHELL-P7.md
section 4):

- **Command line.** The compositor's: HyperWM's own arguments (HyperDE's
  `start-hyperwm --path hyper-shell` passes `--watchdog-fd` first) and its
  `--version` and `--help`. One intercept: a first argument `ipc` runs
  `hypertk::ipc::run_cli("hyper-shell", ARGS)` and exits without starting the
  compositor (`hyper-shell ipc shell drawer`, also `ipc call ...` and `ipc show`;
  its exit codes). The shell's version is `hyper-shell ipc shell version`
  (`0.0.1`). The `unknown argument` and exit-2 rule of the old command line is
  gone with it.
- **Start.** `hypertk::core::log::init()` (stderr, `HYPERTK_LOG`, default
  info; installed before the compositor starts, since HyperWM installs no
  logger and every shell and HyperTK line would be lost); the check that no
  other shell runs (below); then `hyperwm_compositor::main::main(args,
  Some(factory))`. HyperWM creates the embedded app and calls the factory's
  `StartFn`, which makes `ShellContext::new` and `ShellRoot::new` on it (the
  icon theme: `appearance.icon_theme` of `hyper-shell.lua`, set after the app
  exists, else HyperTK's default; the shell follows that key itself; the
  cursor theme, the GTK bridge and the theme for HyperWM's overview start there
  too, section 11). `--safe-mode` of the binary reaches the shell: only the
  defaults of `hyper-shell.lua` load. SIGTERM and SIGINT are HyperWM's: it ends its loop, the
  shell's `ShellRoot::close` runs (modules, then screens) and the context is
  dropped (the IPC socket goes). A panic inside a shell call restarts the shell
  in process (docs/SHELL-P7.md section 10), with the lock held.
- **Another instance** (the IPC socket answers): the second binary runs the
  compositor without the shell and prints `hyper-shell: another hyper-shell is
  running; the compositor runs without the shell` on stderr. It no longer
  exits with 1: the binary is HyperWM (docs/SHELL-P7.md section 4.3). A shell
  object whose socket is taken after that check fails its `StartFn` with
  `AddrInUse`, logged. Settings files that cannot be located are not fatal (section 11);
  a screen whose windows cannot be made is logged and the other screens go on.
- **Install layout.** `/usr/lib/hyper-shell-rust/bin/hyper-shell`, data in
  `<executable's directory>/../share/hyper-shell`, no entry in `/usr/bin`.

## 7. Screens and modules

`ShellRoot::new` (shell.rs):

1. `hypertk::per_screen(app, ...)` (the screens are the compositor's outputs) makes a `ScreenShell` per screen (QML
   `Variants { model: Quickshell.screens }`), disposed when the screen goes.
   `ScreenShell::new` makes `ScreenProfile::new(shell,
   ScreenInfo::from_screen(screen))`, `FrameWindow::new`, the `EdgePull`
   (the pull from the top edge for the shade over a fullscreen window) and
   the `SmallScreenLayout` (one window at a time on a phone-sized screen;
   both docs/NEXT-PORT.md section 3.6; it sets the monocle layout without gaps
   through contract 1.6's `Host::set_output_overrides` and clears it again,
   docs/SHELL-P7.md section 6), the four `EdgeExclusion`s (top,
   bottom, left, right) with their `size` bound to
   `screen_shell::exclusion_size(...)` of the frame's bands, dock edge and
   thickness and the profile's `bottom_inset` (the bottom band, or the
   on-screen keyboard lying over it) and `dock_gives_way`, and with
   `HYPER_SHELL_DEBUG=1` a `ProfileOverlay`.
2. `DockDefaults::new` once for all screens.
3. The modules of `shell::module_names(HYPER_SHELL_MODULES)` in that order:
   `load_module(shell, name)` (P2 adds `"Notifications"`, `"Shade"`, `"Osd"`,
   `"PowerMenu"`, section 26; P3 `"AppDrawer"`, `"Home"` (the shell's home overlay and desktop; the
   `"Recents"` and `"Navigation"` modules are removed, HyperWM's overview and
   navigation do that work), docs/SHELL-P3.md section 12; P4 `"Lock"`, `"Keyboard"`,
   docs/SHELL-P4.md; P5 `"Idle"`, `"Screensaver"`, the Rust shell's own
   idle policy and screensaver, docs/SHELL-P5.md sections 9, 10 and 13);
   P1 has only `"Wallpaper"` (`Wallpaper::new`); a name this build has no
   module for (the others until their phases, an empty name) logs `log::warn!("no module {name}")`
   and is skipped; a module whose `new` fails is logged and the others go
   on. Modules are kept as `Rc<dyn Module>` and closed at shutdown.

`HYPER_SHELL_DISPLAYS` is not a screen filter: it gives an output's diagonal
(Overrides, ScreenProfile's `display_override`), before the setting
`displays`. Screens are HyperTK's (`Screens`, names = output names); the
QML's `Quickshell.screens[0]` is `screen_names[0]`.

## 8. Windows

All windows are layer windows on HyperTK's embedded backend, created with
`LayerWindowOptions { output: Some(screen name), .. }`, and have their QML
colour (`Window::color`). The layer column names HyperTK's scene layers
(`SceneLayer`): Desktop, Panel, Raised (over fullscreen windows), Overlay.
A window has no Wayland namespace: the name column is the window's name, which
`hyper-shell ipc debug layers` prints in a layer entry's `namespace` field
(docs/SHELL-P7.md section 10).

| window | file | layer | anchors | exclusive zone | keyboard | input region | name |
|---|---|---|---|---|---|---|---|
| FrameWindow | frame/frame_window.rs | Panel; Raised while up (`ShellState.desktop_raised[s]`, driven through `LayerProps::raised` from the shell's `raise_progress`: the reveal over a fullscreen window, docs/NEXT-PORT.md 3.1 and 4.2; home never raises it, section 36) | all | -1 | none | window minus the two cutouts' inner pixels; whole window while carrying a dock icon | `hyper-shell:frame` |
| EdgeExclusion ×4 | frame/edge_exclusion.rs | Panel | edge and both sides along it | `ceil(size)`; visible while `size > 0` | none | empty | `hyper-shell:frame-exclusion` |
| WallpaperWindow | wallpaper/wallpaper.rs | Desktop, always (the wallpaper and the desktop's icons are two windows, docs/SHELL-P7.md section 7.4) | all | -1 | none; at home: exclusive while taking the keyboard or an overlay holds it, else on demand | whole window | `hyper-shell:wallpaper` |
| ProfileOverlay | debug/profile_overlay.rs | Overlay | all | -1 | none | empty | `hyper-shell:debug` |

Size 1×1 for EdgeExclusion (the anchors stretch it), 0×0 (stretched) for the
others. Colours: frame, exclusions, overlay transparent; the wallpaper
`Theme.surface` while it draws the wallpaper, else transparent (the wallpaper window
is never raised; the frame window is the one that is). The panel and the dock are items in the frame window: the panel
at (0, 0, window width, `topBand`), the dock at `geometry.dock` shifted by
`(dockStash - (dockGivesWay ? 1 : 0)) * dockStashTravel` in y.

## 9. IPC

`hyper-shell ipc TARGET FUNCTION [ARGS]` is the QML's `qs ipc call TARGET
FUNCTION [ARGS]` (the binary's `ipc` command, section 6); the socket is `$XDG_RUNTIME_DIR/hypertk-ipc/hyper-shell.sock`
(HyperTK's wire format). P1's targets, exactly the QML's:

| target | function | answer |
|---|---|---|
| `shell` | `drawer()` | void: `toggleAppDrawer("")` |
| `shell` | `home(action: string)` | string: on the focused screen, `show`: `closeAll()`, `goHome(name)` (HyperWM's `home show OUTPUT`); `hide`: `leaveHome(name)` (`home hide OUTPUT`); `toggle`: `toggleHome(name)`. "" when done, else why the action is unknown (section 36) |
| `shell` | `toggleHome()` | void: `toggleHome("")`: on the focused screen, `leaveHome(name)` while it is home, else `closeAll()`, `goHome(name)` (the dock's home button; HyperDE binds a lone Super to it). Added with the owner's changes after P3 (docs/NEXT-PORT.md 3.1); the name stays, HyperDE binds it |
| `shell` | `recents()` | void: `toggleRecents("")` |
| `shell` | `shade(panel: string)` | void: `toggleShade("", panel)` |
| `shell` | `power()` | void: `togglePowerMenu("")` |
| `shell` | `lock()` | void: `lockRequested` |
| `shell` | `close()` | void: `closeAll()` |
| `shell` | `version(): string` | `0.0.1` |
| `shell` | `wallpaper(path: string): string` | a non-empty path not starting with `/`: `the wallpaper's path must be absolute` (nothing set); else sets `Settings.wallpaper` and answers `the default wallpaper` for "" or the path |
| `frame` | `inset(output: string, px: real): string` | without `HYPER_SHELL_DEV=1`: `HYPER_SHELL_DEV=1 needed`; else publishes the inset (mode `frame` and screen = output while px > 0, screen "" otherwise) and answers `JSON.stringify(frameInsets)` |
| `frame` | `menu(output: string, host: string, x: real, y: real): string` | without dev: as above; else `requestItemMenu(output, {kind "test", name "Test"}, {container "test", host, output, rect (x, y, 0, 0), title "Test", actions [{label "Nothing", icon "check", run: nothing}], fromKeyboard false})`, answers `requested` |
| `frame` | `state(): string` | `JSON.stringify({screen, mode, frameInsets, keyboardRects, target, shellField: {id, purpose, screen} or null})` |

Since P1 the shell also serves targets the QML has not (`settings`, with `open`,
`openWithToken`, `toggle` and `close`, docs/SETTINGS.md section 12.1; `debug`, with
`layers`, the JSON list of the shell's windows in `hyperctl layers`' shape,
docs/SHELL-P7.md section 10) and the later phases' targets (their sections).

JSON answers are written as `JSON.stringify` writes them (`ipc::js_json`:
compact, members in insertion order, whole numbers without a fraction). The
targets register in this order: `shell`, `frame`.

## 10. Dev hooks

Read once at startup into `DevHooks` (context.rs) or where the QML reads them:

| variable | read by | effect |
|---|---|---|
| `HYPER_SHELL_MODULES` | shell.rs | the modules to load (section 7) |
| `HYPER_SHELL_DEBUG=1` | screen_shell.rs | the profile overlay on every screen |
| `HYPER_SHELL_DISPLAYS` | core/overrides.rs | `{"<output>": {"diagonal": 6.1}}` |
| `HYPER_SHELL_INPUT` | core/overrides.rs | `{"touch", "pointer", "keyboard", "tabletMode"}`; set, Inputs does not probe |
| `HYPER_SHELL_DEV=1` | core/keyboard_state.rs | `frame inset`, `frame menu` (later phases: the played fingers and keys) |
| `XDG_SESSION_ID`, `HYPER_SHELL_LIBPAM`, `HYPER_SHELL_PAM_DIR` (P4) | lock/, services/logind.rs, services/pam.rs | docs/SHELL-P4.md section 6 |
| `HYPER_SHELL_GAMEPAD_ROOT` (P5) | idle/gamepads.rs | docs/SHELL-P5.md section 12 |
| `HYPERWM_INSTANCE_SIGNATURE` | services/hyperwm.rs, core/window_decoration.rs | `in_hyperwm` (the QML's `inHyprland`): set and non-empty, inside HyperWM's own process |
| `XDG_*`, `HOME` | dock/dock_defaults.rs (through hypertk-svc-desktop's `XdgDirs`) | as the QML |
| `HYPER_SHELL_DATA_DIR` (new) | core/fonts.rs | the data directory (default `<exe dir>/../share/hyper-shell`) |
| `HYPERTK_LOG` (new) | main.rs | the log filter |
| `HYPER_SHELL_SETTINGS_PROGRAM` (new) | settings_app.rs | the program the `settings` IPC target starts (default: `hyper-settings` next to the shell's executable, then `PATH`); rigs point it at a stand-in |
| `HYPERDE_CONFIG_DIR`, `HYPERDE_STATE_DIR`, `HYPERDE_DEFAULTS_DIR`, `HYPERDE_SAFE_MODE`, `HYPER_SHELL_CONFIG` (new) | core/settings.rs (hypertk-luaconf's `Locations::from_env`) | where `hyper-shell.lua`, the state file and the packaged defaults are; safe mode; another main file (section 11). A set `HYPERDE_CONFIG_DIR` or `HYPER_SHELL_CONFIG` turns off the skeleton |

Gone with their programs: `HYPER_SHELL_MATUGEN` (hypertk-color replaces
matugen). `HYPER_SHELL_DEV_DRYRUN` is read by no P1 file (`DevHooks` keeps
it for P2).

## 11. Settings

**Files.** The shell's settings are keys of `hyper-shell.lua`, a Lua file in the desktop's configuration directory
(`$HYPERDE_CONFIG_DIR`, else `$XDG_CONFIG_HOME/HyperDE`, else `~/.config/HyperDE`). It is layered: the main file, then
the modules of `hyper-shell.lua.d/` (the earlier name wins: `00-x.lua` beats `10-y.lua` beats `99-z.lua`), then the
packaged defaults (`<datadir>/HyperDE/defaults/hyper-shell.lua`, comments only today) and the built-in values of the
catalogue; `$HYPER_SHELL_CONFIG` names another main file, whose modules are then `FILE.d/`. HyperWM's
`../hyperwm/docs/CONFIG.md` is the reference for the layers, the priority, the errors and the last good settings, safe
mode and first start; `hyper-shell.lua` is a data file (`hypershell.config{...}`, no callbacks, the restricted
environment of CONFIG.md section 3):

```lua
hypershell.config{
  dark_mode = false,
  seed_color = "#3465a4",
  idle = { dim_battery = 60 },
  notifications = { apps = { ["org-example-app"] = { enable = false } } },
}
```

What the shell writes itself (do not disturb, the home layout, the dock's apps, the quick settings layout, the keys of
the theme wallpaper) is runtime state, not settings: it goes to the **state file**,
`$XDG_STATE_HOME/HyperDE/hyper-shell-state.lua` (`$HYPERDE_STATE_DIR` overrides), a table of values that programs write
and nobody edits, without layers. The catalogue says which keys are state (17 of them, the table below).

**The catalogue.** hyper-shell-logic's `catalogue` module (`catalogue/{shell,gnome,spec}.rs`; `catalogue::catalogue()`
is the shared table) names every key with its Lua path, type, built-in default, range, choices, summary, storage
(setting or state), apply time (every key of the shell applies live), legacy id (the former dconf path), secret flag and
GTK bridge target. The shell, the settings application, hyper-dialog and hyper-screenshot all read the
one table. It has 127 keys: the 69 of the shell's own (the former GSettings schema `org.hyperde.shell` and its children
`screensaver`, `wallpaper-video` and `idle`, converted once; the schema file is removed) and 58 of GNOME origin (the
settings the settings application shows that GTK applications read: `appearance`, `accessibility`, `mouse`, `sound`,
`privacy`, `clock`, `region`, `notifications` and `proxy`; docs/SETTINGS.md 7.2). The children became the tables `idle`,
`screensaver` and `wallpaper_video`, and dashes became underscores. The rest of this document names keys by their
former dashed names (`dark-mode`, `theme-wallpaper`) where it describes behaviour; the table gives both.

| settings.json | Lua key (former dconf key) | type | default | storage |
|---|---|---|---|---|
| `wallpaper` | `wallpaper` | string | `''` | setting |
| `drawWallpaper` | `draw_wallpaper` (`draw-wallpaper`) | boolean | `true` | setting |
| `seedColor` | `seed_color` (`seed-color`) | string | `'#6750A4'` | setting |
| `darkMode` | `dark_mode` (`dark-mode`) | boolean | `true` | setting |
| `colorScheme` | `color_scheme` (`color-scheme`) | choice `scheme-monochrome` … `scheme-fruit-salad` (matugen's types) | `'scheme-tonal-spot'` | setting |
| `pinnedApps` | `pinned_apps` | list of strings | `[]` | state |
| `homeItems` | `home_items` | string (JSON) | `'{}'` | state |
| `dockDefaultsApplied` | `dock_defaults_applied` | boolean | `false` | state |
| `displaySize` | `display_size` | number | `1.0` | setting |
| `frameScale` | `frame_scale` | number | `1.0` | setting |
| `displays` | `displays` | per output name a table (`diagonal`, a number) | `{}` | setting |
| `appsLaunched` | `apps_launched` | per id an integer (milliseconds) | `{}` | state |
| `doNotDisturb` | `do_not_disturb` | boolean | `false` | state |
| `keyboardPositions` | `keyboard_positions` | per output a pair of numbers | `{}` | state |
| `keyboardModes` (P4, docs/SHELL-P4.md section 11) | `keyboard_modes` | per output a string | `{}` | state |
| `quickSettings` | `quick_settings` | string (JSON) | `'{}'` | state |
| `nightLight` | `night_light`; `night_light_temperature`, `night_light_schedule`, `night_light_start`, `night_light_end` | boolean; integer 1000–6000, choice `manual`/`custom`, string, string | `false`; `4000`, `'manual'`, `'22:00'`, `'06:00'` | state; setting |
| `screenEffects` | `invert_colors`; `color_correction`; `last_color_correction`; `extra_dim`; `extra_dim_intensity` | boolean; choice `none`…`grayscale`; choice `deuteranomaly`…`grayscale`; boolean; number 0–1 | `false`; `'none'`; `'deuteranomaly'`; `false`; `0.5` | state; setting; state; state; setting |
| `keepAwake` | `keep_awake`, `keep_awake_until` | boolean, integer | `false`, `0` | state |
| `recentColors` | `recent_colors` | list of strings | `[]` | state |
| `screenRecord` | `screen_record_audio` | choice `none`/`device`/`microphone` | `'none'` | setting |
| `diskUsage` | `disk_usage_mount` | string | `'/'` | setting |
| (none; the theme's colour source, 12) | `theme_source` (setting); `theme_wallpaper`, `theme_wallpaper_adopted` (state, a one-time marker) | choice `wallpaper`/`accent`; string; boolean | `'wallpaper'`, `''`, `false` | as named |
| (P5, docs/SHELL-P5.md section 5) | `idle.*`, `screensaver.*`, `wallpaper_video.*` | | | settings |

The split objects' defaults are what the QML reads from their empty default objects (`nightLight.js`, `screenShader.js`,
`recording.js`, `KeepAwake.qml`, `DiskUsage.qml`). Unlike PORT-MAP's proposal, `pinned_apps` stays a key: DockDefaults
still writes the dock's first apps there and HomeItems takes them into `home_items`, as in the QML. A key of a state
that a user file sets (`do_not_disturb = true` in `hyper-shell.lua`) is not read from there: the shell reads state keys
from the state file only.

**Start order** (`ShellContext::new`, after the services): `Overrides::from_env`; **the settings source**
(`core::settings::open_source`): the locations from the environment (`HYPERDE_CONFIG_DIR`,
`XDG_CONFIG_HOME`, `HYPERDE_STATE_DIR`, `HYPERDE_DEFAULTS_DIR`, `HYPERDE_SAFE_MODE`; the hyper-shell binary's
`--safe-mode` also turns safe mode on, and then only the built-in values and the packaged defaults load and nothing is
written), the skeleton rule, and one `hypertk::settings::LuaSettings` (hypertk-luaconf's `data::evaluate` once per
generation, the state file, a watcher on the app's loop, so that a file saved by an editor applies after 150 ms of quiet, at the latest 1 s after the
first event); **the
notices** of failing files (`core::settings::notices::follow`, below); then `Settings::open(source)`, `Theme::new` and
the rest of section 4's list. The source is shared by every reader of `hyper-shell.lua`: the props of `Settings`, the
idle policy's, the screensaver's and the video wallpaper's, `core/gnome_settings.rs`, the housekeeping, the cursor, the
icon theme, the bridge and the theme push. Files that cannot be located (no `HOME`), a source that cannot be made or one
that cannot be bound: the log says `settings: hyper-shell.lua cannot be located ({error}); the built-in defaults apply`
(or `settings: the settings files cannot be read: {error}`, or `settings: the shell's settings cannot be bound: {error}`),
the props hold their defaults and `Settings` is not ready (`Settings::in_memory(false)`: HomeItems refuses changes,
DockDefaults waits, as with the QML's unreadable file).

**Binding.** `Settings::open(source)` binds every prop to its key (`core::settings::bind_key`: HyperTK's `Setting<T>`
over a `ShellKey`, the backend that wraps `LuaKey`): the prop reads the key, follows changes on disk and writes when set.
A prop the shell sets writes its key: a setting through HyperTK's data-file writer, into the file that sets it
(else into the main file, or the main file's field is removed when the value equals what the next layer gives, so no
default is pinned), a state key into the state file under the settings lock (docs/SETTINGS.md 7.4). A write the files
refuse on purpose (a value that code sets, safe mode, an invalid value) puts the prop back. A write that fails on disk
(a state file that cannot be written, a full disk) keeps the value in memory, as Settings.qml keeps what it cannot
write: putting it back would loop (`dockDefaultsApplied` reverts, DockDefaults decides again and writes the pins,
HomeItems migrates them again: 11 000 changes of its model in 3 s in the regression test
`settings_that_cannot_be_written_take_the_pins_into_the_dock_once` in `core/home_items.rs`). In safe mode the runtime
state stays writable, but the state the shell derives from the settings (`theme_wallpaper`) is kept in memory: the
settings are the defaults then, not the user's.

**Errors.** A bad value or an unknown key skips only that key, with `file:line: message` in the log; a file that fails
(a syntax error, an uncaught error, a refused file) keeps its last good settings on a reload and is skipped at the start
(`../hyperwm/docs/CONFIG.md` section 7). The shell tells the user: `core::settings::notices::follow` posts one desktop
notification per failing file and generation ("Error in the shell's settings": `<file>:<line>: <message>; last good
settings kept`, `; the file is skipped until it is fixed` or `; the file is not read`), and one when the state file was
corrupt ("The shell's saved state was reset": the file is renamed `hyper-shell-state.lua.corrupt-<UTC time>` and the state
starts from the built-in values), through the shell's own notification server once it serves
(`post_own_warning`). The settings application's banners and file list carry the same errors.

**First start.** `write_skeleton_if_due` writes a comments-only `hyper-shell.lua` (what the file is, the priority, the
modules, the packaged defaults, where the documentation is, and no active statement, since the main file beats the
packaged defaults and a full example would pin every default) with `O_EXCL`, creating `$CFG`, only when neither the main file
nor its `.d` directory exists, not in safe mode, and with `HYPERDE_CONFIG_DIR` and `$HYPER_SHELL_CONFIG` unset
(`../hyperwm/docs/CONFIG.md` section 10).

**Cursor.** `CursorTheme` follows `appearance.cursor_theme` and `appearance.cursor_size`, applying them to the compositor
with HyperWM's `setcursor` at the start (also when the file sets none: the built-in Adwaita 24) and on every change
(`host_calls::set_cursor`, in process; headless it does nothing), with no condition: the files are the only source.
The shell does not re-apply it at a reload of HyperWM.

**The settings of GNOME origin** that the shell honours are read from the same source: `core/gnome_settings.rs`
(`notifications.*`, `notifications.apps.<id>.*`, `clock.format`; docs/SETTINGS.md 5.3 and 5.15), the housekeeping of the
trash and temporary files (`privacy.*`, through hyper-settings' `housekeeping::start_with`, docs/SETTINGS.md 5.13) and
the session's icon theme (`appearance.icon_theme`, applied to the app's icon theme at the start and followed by
`SettingsModule`).

**The GTK bridge.** GTK applications and the settings portal read GNOME's keys from dconf, so `bridge` (a module of the
shell: in a HyperDE session it runs in the compositor's process, on the shell's one source) writes the catalogue's 58
bridge targets (53 keys of GNOME origin as they are, 5 derived from the shell's `dark_mode`, `seed_color` and `wallpaper`)
to dconf at the start and after every generation of `hyper-shell.lua`, in one atomic changeset, only where
dconf's value differs, and never `org.gnome.desktop.notifications`, the cursor keys (HyperWM's own sync) or the proxy
password. It waits for nothing else, writes nothing in safe mode and nothing while a file of the shell's settings
failed without a previous version. The first push overwrites, in dconf, every mapped key whose value differs from the
one the shell uses, so values set there before (with GNOME's tools or `gsettings`) give way to those of the files.
docs/SETTINGS.md 7.6 has the rules; dconf is a soft dependency (an
unreachable dconf is logged once and retried). Standalone HyperWM has no bridge.

**The theme for the overview.** HyperWM's overview draws with the shell's colours, dark mode and icon theme. The shell is
the one program that evaluates `hyper-shell.lua` while it is registered, so `embedded/theme_push.rs` hands the values
(`wallpaper`, `draw_wallpaper`, `seed_color`, `dark_mode`, `color_scheme`, `theme_source`, `theme_wallpaper`,
`appearance.icon_theme`) over as a `ShellTheme` through `Host::set_shell_theme` (embed contract 1.10) when it starts and
after every change, once per generation; a compositor without that method answers `NotSupported` and the shell goes on.

**No migration.** The settings live only in the files above: there is no migration from dconf or from any older
configuration, and nothing reads, detects or reports what dconf (`/org/hyperde/shell/`, GNOME's keys, the
per-application notification settings) or another program's configuration file held. A setting kept there before is
set again in `hyper-shell.lua`, by hand or in the settings application. dconf is only an output, written by the bridge.
The QML original's `settings.json` is never read, mapped or written either (a one-time migration of it existed in
earlier builds and is removed). `../hyperwm/docs/CONFIG.md` gives the files (section 1), the layers and their priority
(section 2) and the same rule for HyperWM and HyperDE (section 12).

## 12. Theme, fonts, shaders

**Theme** (`core/theme.rs`): `scheme` starts as the baseline
(`core::baseline::ROLES`); `generate()` takes the source colour from the
theme's image (`source`: `theme-wallpaper` with `theme-source` `wallpaper`,
none with `accent`; see below) when there is one (decoded at
`hypertk_color::theme::extraction_size` with `hypertk::image::decode`,
`source_colors_from_rgba(...)[0]`, on a worker thread, the result posted to
the main loop) or from `seedColor`, and makes `role_table_for(source,
colorScheme)`: `hypertk_color::theme::role_table_with(source, variant,
0.0, SpecVersion::Spec2021, OnContainerTones::Original2021)`, the option that
gives the light `onPrimaryContainer`, `onSecondaryContainer`,
`onTertiaryContainer` and `onErrorContainer` tone 10 as matugen and
`baseline.js` have them (hypertk-color.md section 6: with it the baseline
seed equals `baseline.js` in all 49 roles). The 31 named roles are
`Memo<Color>` picking `[dark, light]` by `Settings.darkMode`. Regeneration 50 ms after any of
`theme-source`, `theme-wallpaper`, `seedColor`, `colorScheme` changed, and once at the start. No
colours (an unreadable image, a seed that is not `#rrggbb`): the scheme stays,
`log::warn!("the theme got no colours: {error}")`.

**Colour source** (no QML counterpart; docs/SETTINGS.md section 5.1): Android's
wallpaper colours / basic colours. `theme-source` `accent`: the colours come
from `seed-color`; `wallpaper` (the default): from `theme-wallpaper`, the image
they were last taken from, and from `seed-color` while it is empty. The theme
never reads `wallpaper` itself. `core::theme::ThemeWallpaper` (held by the
context, its own binding of `wallpaper-video/enabled`) keeps
`theme-wallpaper`: while the video wallpaper is off it writes `wallpaper` into
it at the start and on every change of either key, whoever wrote `wallpaper`;
while the video wallpaper is on it never writes it, so the colours stay, also
when the image changes meanwhile. The upgrade (`Settings::adopt_theme_wallpaper`)
runs before that: while the flag `theme-wallpaper-adopted` is false (the first
start with these keys) it takes `wallpaper` into `theme-wallpaper` as it is,
also with the video on and also when it is `''`, and then sets the flag, so no
later start takes the image again, not even after `theme-wallpaper` is reset.
The rule (the image the colours come from for a `theme-source` and a
`theme-wallpaper`) is hyper-shell-logic's `core::theme_source::image_of`, which
the shell, hyper-dialog, hyper-screenshot and the settings window's style
previews apply (they only read the keys). HyperWM's overview draws with the
colours the shell hands over (`embedded/theme_push.rs`, `Host::set_shell_theme`,
section 11), so it follows `theme-source` and `theme-wallpaper` the same way;
standalone HyperWM reads the theme keys itself.

**Font sizes.** QML's `font.pixelSize` is an `int`: Qt rounds the size the
QML gives it to whole pixels (`qRound`), while item sizes and `opsz` keep
the fraction. Every text and symbol size the QML sets through
`font.pixelSize` goes through `widgets::icon::pixel_size` (the clock, the
app icon's letter and label, the folder icon's letter, the item menu, the
folder panel's field, `Icon`'s glyph; `Icon`'s item and `opsz` stay
fractional). Observed in the rig at 0.667 px/dp (section 19).

**Fonts** (`core/fonts.rs`): `data/fonts/google-sans-flex/GoogleSansFlex.ttf`
(SIL OFL 1.1) and `data/fonts/material-symbols/MaterialSymbolsRounded.ttf`
(Apache-2.0), copied unchanged from the QML original with their licence files,
are added to the app's `FontDb` from `<data dir>/fonts/...`; `Fonts.text`
and `Fonts.icons` are their family names, else `sans-serif` and `Material
Symbols Rounded` (FontLoader's fallback). Every `Text` takes
`font_families` from `Fonts.text`, every symbol `Icon` its `symbol_family`
from `Fonts.icons`. As built: the families are the faces' name-table
families, as FontLoader's `name`; MaterialSymbolsRounded.ttf names its family
(name ID 1, no ID 16) `DCommon Material Symbols Rounded` (fc-query agrees),
so `Fonts.icons` is that name once the font loads.

**Shaders**: `crates/hyper-shell/shaders/{frame,wallpaper}.frag` are the QML
shell's files unchanged; `build.rs` compiles them with hypertk-shaders into
`shaders::FRAME_FRAG` and `shaders::WALLPAPER_FRAG`. Their uniforms are set
by name as the QML `ShaderEffect` properties: `widthPx`/`heightPx` the item
size in logical px, colours as `UniformValue::Color`, cutouts as `vec4`
edges; the frame's `shadowParam` `(dp(8), 0, 0, dp(4))`, `ambientParam`
`(dp(14), 1, 0.125, 0)`, `shadowColor` shadow at alpha 0.25, `surfaceColor`
surfaceContainer, `drawerColor` surface, `shadeColor` surface at alpha
`ShadeControl.surface[screen]`.

### 12.1 HyperWM's colours follow the theme (`core/window_colors.rs`)

Inside HyperWM the shell colours the compositor from its own theme, with the mapping DankMaterialShell's `hypr-colors`
template used (and the shadow, which it did not theme). Every colour is written `rgba(RRGGBBAA)`, which HyperWM's
classic text parser takes for gradient and colour options alike. The one table is `window_colors::MAPPING`:

| option | role | alpha |
|---|---|---|
| `general:col.active_border`, `group:col.border_active`, `group:groupbar:col.active` | primary | ff |
| `general:col.inactive_border`, `group:col.border_inactive`, `group:col.border_locked_inactive`, `group:groupbar:col.inactive`, `group:groupbar:col.locked_inactive` | outline | ff |
| `group:col.border_locked_active`, `group:groupbar:col.locked_active` | error | ff |
| `decoration:glow:color` | primary | ee |
| `decoration:glow:color_inactive` | outline | ee |
| `decoration:blur:acrylic:tint` | primary | 14 |
| `decoration:blur:aurora:color1` | primary | 29 |
| `decoration:blur:aurora:color2` | tertiary | 7a |
| `decoration:blur:fluid_jar:color` | primary | cc |
| `decoration:shadow:color` | primary | aa |

The embed contract has no call that sets an option, so the shell sends `keyword NAME VALUE` to the compositor's own
request socket in process (`host_calls::keyword`, the path `setcursor` takes): HyperWM's run-time layer, the same as
`hyperctl keyword`. Such a value is never written to a file and a configuration reload drops it. Which options the
shell manages is decided at the start and right after every `configreloaded` (when no run-time value exists): the shell
reads `getoption` (`j/getoption NAME`, `host_calls::option_is_set`; the contract's `Host::option` does not carry `set`)
and manages the options that exist and are not `set`. A colour written in the user's Lua files stays theirs, and an
option an older HyperWM does not know is skipped quietly. The managed set stays until the next reload; a theme change
sets only those options again, and a reload selects again and sets them. Headless nothing happens. All the options stay
valid in the Lua files.

### 12.2 One rounding (`hypertk::shape`)

HyperWM's `decoration:rounding` (logical px, `WindowDecoration::rounding`, -1 while unknown) is the one corner radius the
shell follows, so that the shell and the windows look alike; the settings window and the other HyperTK applications
follow the same value. The rule lives in one place, HyperTK's `shape` module (`radius`, `pill`, `group_inner`; the shell
used to have its own copy in `hyper-shell-logic`, which is gone), and widgets reach it through
`ScreenProfile::{radius, surface_radius, pill, group_radius}`:

- a surface (card, panel, sheet, field, tile): the rounding, at most half its shorter side (HyperTK clamps a rectangle's
  radii the same way);
- a pill or capsule: `min(rounding, height / 2)`; a rounding of 0 squares it;
- a row in a grouped list: the first and last row's outer corners are the surface radius, the corners the rows share
  (the inner corners) are a quarter of the rounding (`shape::group_inner`: 16 gives 4, 24 gives 6, 0 is square);
- circles stay circles: the close buttons (a cross), round icon buttons, radio buttons and avatars;
- rounding unknown (-1: headless, or a HyperWM that does not answer): every surface keeps the radius it was designed
  with (28 dp cards, fully round pills, 4 dp inner corners, and so on).

The frame's cutout was already concentric with the windows (`profile::cutout_corner_radius`: rounding + gaps_out +
border_size, the rule stated in `window_decoration::cutout_radius`, snapped to device pixels); the former floor at the frame's own radius for square windows is gone, so a
rounding of 0 gives corners of only border plus gaps. That radius is what the shell hands to HyperWM's overview as the
output style's `frame_radius`, and the shade's surface, the drawer's clip, the home overlay and the keyboard card take it
from the same `cutout_radius`. Surfaces that follow the rounding: notification cards, groups and heads-up bubbles
(`SwipeRow`), the shade's media card, quick settings tiles and their icon targets (both shapes of a tile become the
same radius), detail panels, their grouped rows, fields and focus rings, the edit panel and strip, sliders and OSD
pills, the item menu, folder panels, the power menu card, dialogs and their buttons, lock screen cards, fields and
notification shelf, the on-screen keyboard (card, keys, previews, more-keys panel), the app drawer's search field and
scroll thumb, the uninstall dialog, the home toast and the drop-target button, switch tracks.

What keeps its own shape: round icon buttons and everything that is a circle by design (toolbar and tray buttons, the
dock's buttons, the media card's transport buttons, avatars, dots, rings around them, the page dots), the toggle
switch's thumb, app and folder icons (artwork, not a surface), and the debug overlay.

## 13. Panel details

- The clock: `Qt.formatTime(clock.date, pattern)` with `pattern =
  Qt.locale().timeFormat(Locale.ShortFormat).replace(/[^Hhm: ap]/g,
  "").trim() || "HH:mm"`. The locale is `LC_ALL`, else `LC_TIME`, else
  `LANG` (its part before `.`); `panel::clock_pattern` holds Qt's short
  time patterns as Qt 6.12.1 reports them (observed with `qml`, offscreen)
  and filters them: `C`, `POSIX`, unset → `HH:mm`; `en_US`, `en_CA`,
  `en_AU`, `es_US` `h:mm\u{202f}Ap` → `h:mmp`; `en_GB`, `de_DE`, `fr_FR`,
  `pl_PL`, `zh_CN` → `HH:mm`; `ja_JP` → `H:mm`; `ko_KR` `Ap h:mm` →
  `p h:mm`; `zh_TW` `Aph:mm` → `ph:mm`; `hi_IN`, `ar_EG` `h:mm Ap` →
  `h:mm p`; any other locale `HH:mm`. `format_time` as Qt formats them (no
  am/pm marker remains, so `h` is 0–23 and the lone `p` is literal):
  `h:mmp` at 14:35 is `14:35p`, at 9:05 `9:05p` (observed).
- `batteryIcon()`: charging or fully charged → `battery_charging_full`;
  else `level = round(percentage * 7)` (JS rounding), `battery_full` at 7 or
  more, else `battery_{max(0, level)}_bar`; shown while `isLaptopBattery`,
  rotated 90°.
- `wifiIcon()`: no connected network `signal_wifi_off`; strength > 0.75
  `signal_wifi_4_bar`, > 0.5 `network_wifi_3_bar`, > 0.25
  `network_wifi_2_bar`, else `network_wifi_1_bar`; `lan` (filled) while a
  wired device is connected, the Wi-Fi icon only without one.
- Layout (the owner's decision of 2026-12-30, section 19, which brought the
  clock back to the start after the centred clock of 2026-12-28): the clock
  stands first at the start inset, as in Panel.qml; on an output whose
  physical diagonal is larger than 10 inches the date stands a gap right of
  it, as wide as its text, in the shade toolbar's date format (the long form
  `dddd, d MMMM`, the short form `ddd, d MMM` where the long one does not fit
  before the end group, picked as `ShadeToolbar` picks; section 31); the
  notification icons follow a gap after the date (or the clock), up to a gap
  before the end group; the end group (battery, network, tray, as in
  Panel.qml) stays on the right. An output without a physical size (0x0 mm, as
  the rig's headless outputs report) counts as large. Code: `src/panel/panel.rs`;
  rig tests: `tests/rig_frame_panel.rs` and `tests/rig_draws.rs`.
- Sizes: icons `dp(17)`, clock `dp(14)` medium; start group spacing `dp(6)`,
  row spacing `dp(4)`, end group spacing `dp(4)`; right margin `endInset -
  round(iconSize * 2 / 24)`.
- Input: a tap or click toggles the shade (`clicked`); a finger or pen
  dragging down (`DragHandler`, y only, touch and stylus) drives
  `ShadeControl` (`begin_drag` unless the shade is open here, `move_drag`
  with the translation, `end_drag` with the last velocity); the pointing
  hand over it.

## 14. Phase seams

What P1's files meet that later phases fill, so that P1 builds and runs now
and later phases change only their own files:

| seam | P1 state | filled by |
|---|---|---|
| `core/drag_controller.rs` | inert: idle, keeps zones, `begin` false (a dock item's long press asks for its menu only; a pointer's drag of an item does nothing) | filled by P3 (docs/SHELL-P3.md): `Core/DragController.qml`, keeping its public items |
| `home/desktop_grid.rs` | an empty item; `item_at` none | filled by P3 (docs/SHELL-P3.md): `Modules/Home/DesktopGrid.qml` |
| item menus (`ShellState.item_menu_requested`) | emitted (dock items); nobody hosts them | filled by P3 (docs/SHELL-P3.md: the home overlay) and P2 (the shade and heads-up windows, section 31) |
| `ShellState.drawer_pointer_played` | the dock and the wallpaper take it | filled by P3 (docs/SHELL-P3.md): `appdrawer drag` emits it |
| the panel's notification icons and tray | empty places, as the QML panel without those files | P2 (`NotificationIcons`, `panel/panel_tray.rs`; section 26) |
| `Network` adapter | no backend | P2 (NetworkManager; section 24) |
| `KeyboardState` writers, `ShellState.locked` | written only by `frame inset` | P4 (Keyboard, Lock; docs/SHELL-P4.md) |
| `ShadeControl` consumers (`drag_released`, `surface`) | the frame draws `surface` | P2's shade (section 26) |
| `FolderPanel`, `ItemMenu`, `RoundIconButton`, `ToggleSwitch` | ported, tested headless, hosted by no P1 window | P2, P3 |

## 15. Logging

`log::warn!`/`info!` with the QML's texts:

| text | level | file |
|---|---|---|
| `` `${name} is not JSON: ${error}` `` | warn | core/overrides.rs |
| `HomeItems: the settings are not read yet; the change is dropped` | warn | core/home_items.rs |
| `the theme got no colours: ${error}` (QML: `matugen gave no colours: ...`; matugen's stderr line has no counterpart) | warn | core/theme.rs |

New texts (no QML counterpart): `no module {name}`, `another hyper-shell is
running; the compositor runs without the shell` (stderr, section 6), `settings:
hyper-shell.lua cannot be located ({error}); the built-in defaults apply`,
`settings: the settings files cannot be read: {error}` and `settings: the shell's settings cannot be bound: {error}`
(section 11), `{screen}: {error}` for a screen whose windows failed,
the adapters' connection failures. A failed launch: `{entry id}: {error}`.

## 16. File mapping

| QML | Rust | owner |
|---|---|---|
| `shell.qml` | `src/shell.rs` | shell-core |
| `ScreenShell.qml` | `src/screen_shell.rs` | shell-core |
| `Core/Fonts.qml` | `src/core/fonts.rs` | shell-core |
| `Core/FolderState.qml` | `src/core/folder_state.rs` | shell-core |
| `Core/HomeItems.qml` | `src/core/home_items.rs` | shell-core |
| `Core/HyprlandDecoration.qml` | `src/core/window_decoration.rs` | shell-core |
| none (DankMaterialShell's `hypr-colors` template, section 12.1) | `src/core/window_colors.rs` | shell-core |
| none (one rounding, section 12.2) | HyperTK's `shape` module (`crates/hypertk/src/shape.rs`) | shell-core |
| `Core/Inputs.qml` | `src/core/inputs.rs` | shell-core |
| `Core/KeyboardState.qml` | `src/core/keyboard_state.rs` | shell-core |
| `Core/Overrides.qml` | `src/core/overrides.rs` | shell-core |
| `Core/RunningApps.qml` | `src/core/running_apps.rs` | shell-core |
| `Core/ScreenProfile.qml` | `src/core/screen_profile.rs` | shell-core |
| `Core/Settings.qml` | `src/core/settings.rs` (with `src/core/settings/`), hyper-shell-logic's `catalogue/` | shell-core |
| `Core/ShellState.qml` | `src/core/shell_state.rs` | shell-core |
| `Core/Theme.qml` | `src/core/theme.rs` | shell-core |
| `Core/Version.qml` | `src/core/version.rs` | shell-core |
| (seam) `Core/DragController.qml` | `src/core/drag_controller.rs` | shell-core |
| `Modules/Shade/ShadeControl.qml` | `src/shade/shade_control.rs` | shell-core |
| `Modules/Debug/ProfileOverlay.qml` | `src/debug/profile_overlay.rs` | shell-core |
| `tools/hyper-shell.in` | `src/main.rs` (+ `src/ipc.rs`) | shell-core |
| Quickshell services | `src/services/*.rs` | shell-core |
| `Widgets/AppIcon.qml` … `Widgets/WallpaperView.qml` (10) | `src/widgets/<snake>.rs` | shell-surfaces |
| `Modules/Frame/FrameWindow.qml` | `src/frame/frame_window.rs` | shell-surfaces |
| `Modules/Frame/EdgeExclusion.qml` | `src/frame/edge_exclusion.rs` | shell-surfaces |
| `Modules/Panel/Panel.qml` | `src/panel/panel.rs` | shell-surfaces |
| `Modules/Wallpaper/Wallpaper.qml` | `src/wallpaper/wallpaper.rs` | shell-wallpaper-dock |
| `Modules/Dock/Dock.qml` | `src/dock/dock.rs` | shell-wallpaper-dock |
| `Modules/Dock/DockButton.qml` | `src/dock/dock_button.rs` | shell-wallpaper-dock |
| `Modules/Dock/DockDefaults.qml` | `src/dock/dock_defaults.rs` | shell-wallpaper-dock |
| (seam) `Modules/Home/DesktopGrid.qml` | `src/home/desktop_grid.rs` | shell-wallpaper-dock |
| `Shaders/frame.frag`, `Shaders/wallpaper.frag` | `crates/hyper-shell/shaders/` (unchanged), `src/shaders.rs` | contract |
| `tools/build-shaders.sh` | `crates/hyper-shell/build.rs` | contract |
| `assets/fonts/*` | `data/fonts/*` (unchanged) | contract |
| `Modules/Panel/PanelTray.qml` | P2 | |
| `Core/PidFile.qml` | P2 | |

Their logic is P0's: `core::{density, profile, drawer, drag_motion,
drag_targets, home_items, home_grid, launch_order, folder_names,
folder_preview, window_decoration, baseline, night_light, screen_shader,
recording, tray_items}`, `dock::{dock_model, default_apps}`,
`wallpaper::shade_pull`. Call them; never re-implement them.

## 17. Tests

Rules: HyperTK's API.md section 2 "Tests". Expected values come from the QML
original's code and constants, hyper-shell-logic (the verified port of the
QML's JS), AOSP sources, GLib's tools and observed Qt behaviour (section 13),
never from running the code under test. Unit tests sit in `#[cfg(test)] mod
tests` of each file (the crate is a binary: integration tests cannot reach
its items). Fixtures are committed under `crates/hyper-shell/tests/fixtures/`
and read through `env!("CARGO_MANIFEST_DIR")`; cargo gives unit tests no
`CARGO_TARGET_TMPDIR`, so a unit test that writes files uses
`<target>/tmp/hyper-shell/<test name>`, `<target>` being
`option_env!("CARGO_TARGET_DIR")` at build time, else
`env!("CARGO_MANIFEST_DIR")/../../target`, made and removed by the test;
sockets go under `hypertk::core::testing::ShortTempDir`; headless item tests build items under
`hypertk::testing::HeadlessWindow` (feature `testing`: frames, synthetic
mouse, touch and key events) on a `ShellContext::headless` with
`ScreenInfo::fixed`; rig tests are `#[ignore = "needs the rig: cargo test --offline --locked -p
hyper-shell -- --ignored --test-threads=1"]` in each owner's `tests/rig_*.rs`,
using `tests/common/mod.rs` (`start_shell` and `start_shell_with`, which start a
fresh rig and the shell in it with private `HYPERDE_CONFIG_DIR`, `HYPERDE_STATE_DIR` and `HYPERDE_DEFAULTS_DIR` under the
test's directory (the settings a test needs are written as `hyper-shell.lua` before the start);
`settings_ipc`, which drives the built `hyper-settings` through `hyper-settings
ipc settings ...`; `ipc`, `screenshot`, `layers` (read through the shell's
`debug layers`), `reserved`). Each shell start has its own rig (measured 1.3 s
to start and 0.7 s to stop); the rig tests need no outer `cargo xtask rig run`
(docs/SHELL-P7.md section 10). Rig
expectations for geometry come from hyper-shell-logic's `profile`,
`density` and `dock_model` with the rig's outputs (1280x720@1 and
1920x1080@1.5, `hyperctl monitors -j` for their physical size), colours from
`baseline.js` (default settings: dark, seed `#6750A4`).

**shell-core**

- `overrides`: parse of JSON, empty and broken values (the warning);
  `display`; `input_flag` truthiness.
- `settings`: the catalogue tests (hyper-shell-logic's, and `context/catalogue_tests.rs`: the keys, types, defaults,
  ranges and choices of the `idle`, `screensaver` and `wallpaper_video` sections); `in_memory` equals every key's
  default; `bind` on a `LuaFixture` (`core/settings/testing.rs`: a temporary configuration, state and defaults directory
  read through `Locations::from_vars`, never the environment): read through the layers, an external edit, a write into the
  file that sets the key and into the main file, a state key into the state file, a rejected write (out of range, a value
  that code sets, safe mode) restores the prop, a write that fails on disk is kept in memory; the skeleton rule; the
  notices of failing files and of a corrupt state file; the theme-wallpaper upgrade runs once across starts
  (`theme-wallpaper-adopted`); `bridge` (26 tests against a private dconf). The old settings.json migration and its
  fixtures are removed.
- `theme`: `role_table_for(0xff6750a4, "scheme-tonal-spot")` equals
  `baseline::ROLES` for all 49 roles, dark and light; `pick` per mode, a
  missing role is magenta; seed and image sources (a PNG fixture whose
  source colour comes from MCU's documented algorithm via hypertk-color);
  regeneration once for several changes within 50 ms.
- `fonts`: loading from `env!("CARGO_MANIFEST_DIR")/../../data` gives the
  families `Google Sans Flex` and `Material Symbols Rounded` (the fonts'
  name tables); a missing directory gives the fallbacks.
- `inputs`: overrides win (`HYPER_SHELL_INPUT`); tablet mode comes from the
  compositor (docs/SHELL-P7.md section 7.1). There is no device probe: the
  embed contract lists no input devices.
- `window_decoration`: the options `decoration:rounding`,
  `general:border_size` and `general:gaps_out` through the embedded host's
  `Host::option` (contract 1.6, docs/SHELL-P7.md section 6; this item was
  `getoption` replies through a headless adapter, P0 parsers), the re-read on
  `Event::ConfigReloaded`, the `again` of a read during a read, -1 where the host
  has no value.
- `keyboard_state`: publish semantics (zero removes, equal values no
  change); `frame` IPC through `IpcServer::bind_at` in a `ShortTempDir` and
  `call_at`: the dev gate, the inset answer `{"DP-1":300}`, `state` text.
- `shell_state`: the drawer's state machine with P0's motions (open on a
  phone 600 ms emphasized, closing 200 ms accelerate, a desktop 300/250),
  progress after a drag and release (`releaseTarget`, `releaseMotion`),
  `focusedScreen` fallbacks, `closeAll`/`closeOthers`, home/raise/keyboard
  holds (home raises nothing), lock closes everything, `Event::Home` and
  `OutputInfo::home` set and clear `home_screens` and `home_entered` (a restart
  re-reads them); the `shell` IPC through `call_at` (every
  function, `home show|hide|toggle`, the wallpaper answers).
- `home_items`, `running_apps`, `folder_state`: commits and loads, pins
  migrated into the dock, `key_of`/`entry_of` with fixture desktop entries,
  launch records, folder closing rules (lock, overlays, a new window, the
  folder removed).
- `screen_profile`: metrics and layout of fixed screens equal P0's
  `density::measure`/`profile::profile` for the same inputs, with and
  without monitor data and diagonal overrides; `dp`; the dock edge keeps its
  side on a nearly square screen; the keyboard inset moves the work area and
  makes a bottom dock give way.
- `debug::describe` against a hand-computed text;
  `ipc::js_json` numbers; `services`: `AppEntry` ids, `by_id`/
  `heuristic_lookup` rules, `snapshot`, `SystemClock::local_time` hour and
  minute ranges.
- `tests/rig_shell.rs`: the version over IPC; `ipc show` lists `shell` then
  `frame` with the functions and types of section 9; a second instance runs
  the compositor without the shell (`a_second_instance_runs_the_compositor_without_the_shell`:
  it logs the line of section 6, the first shell still answers, and the test
  stops it by PID); SIGTERM exits 0 and removes the socket; `HYPER_SHELL_DEBUG=1`
  maps `hyper-shell:debug` on every output (read through `debug layers`);
  `HYPER_SHELL_MODULES=Shade` maps no wallpaper; `dark_mode = false` in the rig's `hyper-shell.lua`
  shows the light baseline's surfaceContainer in the frame.
- As built (shell-core): `tests/common/mod.rs` also gives `start_shell_in`
  (a test directory whose `config/` is the shell's `HYPERDE_CONFIG_DIR`),
  `spawn_command` (which shares the running rig's settings directories), `test_dir`, `monitors`, `dconf_client` (the
  rig's dconf database, only for the GTK bridge's rigs, which start the rig's dconf writer with `ShellStart::dconf`),
  and `RunningShell::{dir, log, log_text}` (the compositor's stderr, which carries the shell's log); the shell under
  test gets `DBUS_SYSTEM_BUS_ADDRESS` = the rig's bus, so UPower never reaches the machine's system bus; `screenshot`
  runs the rig's grim directly in the rig's environment (`rig screenshot` needs a rig started by `rig start`). The icon
  theme is set after `App::new` (`App::set_icon_theme`), from `appearance.icon_theme`. The settings helpers of the Lua
  rig:
  - `start_shell_with(ShellStart { dir, env, hyperwm, files, dconf, outputs, timeout })`: `hyperwm` is Lua appended to
    the rig's `hyperwm.lua`, `files` are `(relative path, text)` pairs written into `<dir>/config` before the start;
    `config_dir`, `settings_state_dir` and `defaults_dir` name `<dir>/config`, `<dir>/state` and `<dir>/defaults`, and
    `prepare_defaults` fills the last from the source tree's `data/defaults` plus an empty `hyperwm.lua`;
  - HyperWM's settings: `hyperwm_config_path`, `hyperwm_config_text`, `rewrite_hyperwm_lua`, `append_hyperwm_lua`,
    `hyperwm_lua_refusals`, `set_hyperwm_option` (with `_refusals`), `reset_hyperwm_option` (removes the winning literal
    with hypertk-luaedit), `hyperwm_option_source` (the `j/configsources` entry), `hyperwm_stored_option`,
    `hyperwm_list_entries`, `MonitorRule::set` (restored on drop) and `monitor_place`. Every write is atomic, waits for
    `configreloaded>>` on the event socket and checks `hyperctl configerrors` for lines that name the file;
  - the shell's settings and state, by Lua path or former dconf id, written where the settings application writes:
    `shell_settings`, `shell_key`, `shell_setting` (a state key is `None` while unset), `shell_setting_or_default`,
    `shell_value`, `set_shell_setting`, `set_shell_settings`, `set_shell_value`, `reset_shell_setting` and
    `write_atomic`;
  - `tests/settings_support` adds `lua_dirs`, `lua_env`, `write_config` and `read_state`.

**shell-surfaces**

- Widgets, headless: `AppIcon` implicit sizes (80 × 94 at 1 px/dp with a
  label), `icon_rect`, the press scale (1.1 over 200 ms, InQuad in) and
  hover (300 ms, the emphasized decelerate path), running lines 6/16 dp;
  `FolderIcon` positions equal `folder_preview::layout`; `DropOutline`
  opacity fade; `Icon` axes (opsz clamp 20–48, FILL); `PressTracker` against
  P0's `drag_motion::PressTracker` timings (tap flash 64 ms, held at 100 ms,
  long press at 375 ms, slop cancels); `RoundIconButton` 48/40 dp and keys;
  `ToggleSwitch` handle x `dp(8)` off and `width − dp(28)` on; `ItemMenu`
  card placement (below, above, start, reserved bottom), `next_runnable`
  over separators and disabled rows, keys, `play_tap`; `FolderPanel`
  panel rect clamping, `cell_at`, scrolling, the published zone, the name
  field's shell-field announcements; `WallpaperView` image fade.
- `panel`: `battery_icon`, `wifi_icon`, `clock_pattern` (the table of
  section 13), `format_time`; headless: a tap toggles the shade; a touch
  drag calls `ShadeControl`.
- `frame`: `input_region` rectangles; the published dock rect and drawer
  metrics; the layer of `(up, covered)` (docs/NEXT-PORT.md 4.2: the face
  growing in with `raise_progress`, the return fade, the remap on first
  cover); the stash behaviour (80 ms).
- `tests/rig_frame_panel.rs`: per output one `hyper-shell:frame` (Panel
  layer, the output's size) and four `hyper-shell:frame-exclusion` (found
  through `debug layers`); the
  reserved area equals the bands plus the dock thickness on its edge (from
  P0); band pixels in baseline dark surfaceContainer `#211f24` (`baseline.js`);
  `ipc shell drawer` raises the frame onto the Raised layer while all apps is up
  (the reveal over a fullscreen window, section 8) and `ipc shell toggleHome`
  leaves it in the Panel layer (home is HyperWM's, section 36); `HYPER_SHELL_DEV=1` `frame inset OUTPUT 200` grows the bottom
  reservation by 200.

**shell-wallpaper-dock**

- `dock`: entries for fixture items and toplevels (pinned first, running
  apps after, tablet mode without buttons and running-only apps), slots and
  placement from P0, `entry_at` by slot, played fingers: a press/release
  without movement taps the button under it, a move past the slop drags all
  apps (ShellState progress follows), a long press asks for the item's menu
  (`item_menu_requested` with the dock entry) and the inert drag refuses to
  lift; `DockButton`: names, the open rules (launch, next window, leave
  home), the middle and right buttons, the line; `DockDefaults`: decides
  once with fixture mimeapps/terminal lists and desktop files (expected apps
  from P0's `default_apps` tests' data), not when the dock has items,
  `dock_defaults_applied` set.
- `wallpaper`: the face following `ShellState.raise_progress` (scale
  `raise::scale_at`, opacity `raise::opacity_at`, about the centre) and the
  layer following `desktop_raised` (the owner's changes replaced P1's 150 ms
  opacity fades with raise.js's motion: docs/NEXT-PORT.md 3.1 and 4.2),
  keyboard focus rules, swipes (all apps
  axis by the dock's edge, the pull of the shade only on the plain desktop,
  a mouse never swipes), played fingers on "desktop".
- `tests/rig_wallpaper_dock.rs`: per output one `hyper-shell:wallpaper` on
  the Desktop layer; the default wallpaper's pixels within 2/255 of
  `wallpaper.frag`'s formula for the baseline dark colours (the test
  evaluates the shader's math); `ipc shell home show` leaves it on the
  Desktop layer (section 36); with a fixture applications directory (`XDG_DATA_DIRS`) the dock
  shows its first apps; a toplevel the test opens itself (a HyperTK
  `ToplevelWindow`, app id without a desktop entry) shows as a running app
  after the pinned ones: the letter tile in tertiaryContainer at the slot
  `dock_model::place` gives, with the short line; a click on it (the rig's
  `hypertk-pointer`) activates it and the line grows to 16 dp in primary.

## 18. Done

A builder is done when: its files implement this contract with no `todo!()`
left and the stub's `allow` removed; `cargo build --offline -p
hyper-shell` and `cargo test --offline -p hyper-shell` pass (its tests, and
everything else that already passes); its files are clean under clippy
`-D warnings` and the glibc check (rustup's musl toolchain) passes; `cargo
check --offline --workspace --all-targets` passes; its rig tests pass in the
rig (`cargo build --offline --locked -p hyper-shell -p hyper-settings`, then
`HYPERTK_RIG_HYPERCTL=<hyperctl> cargo test --offline --locked -p hyper-shell --
--ignored --test-threads=1`: each test starts its own rig around the shell
binary, so no outer `cargo xtask rig run` is used; only the GTK bridge's rigs
(those started with `ShellStart::dconf`, today the first test of
`rig_settings_system.rs`) also need `HYPERTK_RIG_DCONF_SERVICE=<the dconf
writer>` and the `dconf` CLI on `PATH` or through `HYPERTK_RIG_DCONF`, and
setting the variable for every rig does no harm;
hyper-screenshot's and hyper-dialog's rig tests still run under `cargo xtask
rig run` with plain HyperWM); `cargo xtask license-check` and `check-glibc` pass. The result lists what
passes with numbers and every contract issue.

## 19. Rendering decisions against the QML original

The Rust shell was compared pixel by pixel with the QML original while the port
was built (both shells in the same rig, the same outputs, screenshots side by
side). That comparison is removed: the xtask's comparison command, its scenes
and report code, the choice of shell kind, the comparison's rig test and the
lookup of the QML runtime are gone, and the shell runs only
inside HyperWM, which the QML original cannot do (it reads Hyprland's IPC
through Quickshell's `Hyprland` module). The rig starts the Rust shell alone
(section 17). What the comparison decided stays binding and is kept here; the
numbers are the measurements of that time, on the rig's compositor of the time,
and are not repeated.

**Decided and fixed**

- Fractional font sizes (section 12): QML's `font.pixelSize` is an `int`, so
  the Rust shell rounds every text and symbol size through
  `widgets::icon::pixel_size` (unit tests in `widgets/icon.rs`,
  `widgets/app_icon.rs`, `panel/panel.rs`). Without it the dock letter was drawn
  at 14.67 px and the clock at 9.33 px at scale 1.5, the QML original at 15 and
  9 px.
- Font weight (decided by the owner, who chose the QML original's look): its
  runtime renders Google Sans Flex at the default instance (wght 400) where
  Panel.qml, AppIcon.qml, FolderIcon.qml and ItemMenu.qml ask `Font.Medium`.
  `icon::MEDIUM` is wght 400, so every `Font.Medium` text of the shell is drawn
  as the QML original shows it (unit test
  `font_medium_is_drawn_at_the_qml_runtimes_weight`).
- Centring and text lines: HyperTK's centring anchors follow Qt's
  `alignWhenCentered` as observed with Qt 6 (an odd whole size centres at
  `(size + 1) / 2`, then the position is rounded), and its text lines are Qt's
  (`ceil(ascent + descent)`, both truncated to 1/64 px). `widgets/app_icon.rs`
  centres the letter with `anchors.centerIn`.
- Text widths: Qt's natural line width counts the last glyph's overhang
  (`ceil(ink right) - round(advance)` when positive); HyperTK's layout counts
  it (HyperTK `docs/API.md`, `hypertk-text`, Layout), with Qt's widths of 544
  texts observed.
- Found while comparing, fixed with regression tests: the all apps list ended
  16 px short (QML's `bottomMargin: dp(16)`); a rounded clip over a shader node
  was a scissor only.

**Departures from the QML original** (decided by the owner after the comparison;
the QML original is not the reference for these)

- The bar (decision of 2026-12-28; `crates/hyper-shell/src/panel/panel.rs`, rig
  tests `tests/rig_frame_panel.rs` and `tests/rig_draws.rs`). Panel.qml puts the
  clock first in the start group, then the notification icons, with the system
  icons in the end group. The Rust shell keeps that order (the owner's decision
  of 2026-12-30 brought the clock back from the centre, where the decision of
  2026-12-28 had put it); the system icons (battery, network, tray) stay at the
  end. On an output whose physical diagonal is larger than 10 inches the date
  stands right of the clock, before the notification icons, in the date format of the
  quick settings panel's toolbar (the long form `dddd, d MMMM`, the short form
  `ddd, d MMM` where the long one does not fit, picked as `ShadeToolbar` picks).
  An output without a physical size (0x0 mm, as the rig's headless outputs
  report) counts as large. Section 13 has the layout.
- The all apps grid (decided in the same round; its rule lives in
  `hyper-shell-logic`'s `app_drawer::all_apps_layout::layout_for_screen`, pure
  and unit tested; the shell binds its metrics to it). On a screen of 16:9 or
  narrower the grid takes the whole available width, as Modules/AppDrawer's
  `allAppsLayout.js` always did. On a wider screen it takes the width a 16:9
  screen of the same height has, `output height x 16 / 9`, centred in the
  available width (half the leftover plus the content inset). That width is
  laid out exactly as `layout` lays out an area of that width on a screen of
  that width: the columns, the cells and the icons are the ones a 16:9 screen
  of that height gets, the grid and the header are centred in the box. The search
  field stands 16 dp from the top of the area (the box on a wide screen) and 16 dp
  from its left and right edges, in every mode (the three gaps are equal). Details:
  `docs/SHELL-P3.md` section 7.
- The dock's spacing (`profile::dock_strip_thickness`, `dock_icon_offset`,
  `ScreenProfile::dock_band`). The space between a dock button and the screen's
  edge is the dock's margin plus the frame's band; towards the windows it was the
  margin alone. The dock's strip is now thicker than the dock's own thickness
  (`DockSize`) by the frame's thickness (the gesture handle's band of a screen
  with no frame does not count), the icons stand in the middle of the strip
  together with the band (`band + margin` from the window side), and the work
  area, the dock's strip, the edge exclusions and all apps' geometry take the
  thickness, so the windows keep out of all of it. While all apps carries the
  dock across the work area the band's share shrinks to 0 with the progress and
  the icons end centred in the strip. Unit tests: `profile::tests::the_dock_icons_have_equal_space_on_both_sides`
  and `dock::dock::tests::the_icons_have_the_same_space_on_both_sides`.
- Launch feedback (`core/launch_feedback.rs`, `hyper_shell_logic::core::launch_feedback`,
  `AppIcon::launching`). An app started from the dock, all apps, the desktop or a folder (`HomeItems::launch_new`
  emits `launch_started`) is launching until it has more windows than at the launch
  or `GIVE_UP_MS` (15 s) pass. Every icon of it (the dock's, all apps', the desktop's,
  a folder's and its panel's) pulses in place: its scale goes between `PULSE_MIN_SCALE` (0.85)
  and 1.0 about its centre, never above the icon's size, with a light dimming
  (`PULSE_MIN_OPACITY`); the scale is a transform, so the slot and every neighbour stay. The dock's hover
  jump of the icon towards the screen's middle is gone with it (a dock icon does not
  move); the pointer shows the cursor only. Windows brought back from the background
  need no pulse.
- Immersive mode (`hyper_shell_logic::core::transient_bar`, `ShellState::pull_from_top`). Over a fullscreen window the
  first pull from the top edge shows only the top bar, which hides after 3 s without a touch or the pointer on it; a second
  pull, or a tap on the bar, opens the shade. Details: `docs/SHELL-P7.md` section 5.
- Close buttons (`widgets::close_button`). Every button with a cross is a circle of
  `CLOSE_BUTTON_DP` (36 dp) with a `CLOSE_ICON_DP` (27 dp) cross, whatever the input
  devices (always visible, and always a circle: the one exception to the rounding of
  section 12.2): the notification dismiss button, the all apps search field's clear
  button (concentric with the pill's end) and a printer job's cancel button in the
  quick settings details (`RoundIconButton::close_button`). Menu rows with a cross
  icon ("Dismiss", "Remove from desktop", "Close window") and the drop targets
  of a drag ("Cancel", "Remove") are not buttons of this kind and keep their size.
- The frame's corner radius (`window_decoration::cutout_radius`). The cutout's
  corners are concentric with the windows' outer corners, so that the frame is as
  far from a window at the corners as along the sides: `rounding + gaps_out + border_size`.
  HyperWM puts a window's box `gaps_out` from the work area and reserves the border
  inside the box (the surface is the box less the border), rounding the border's outer
  corner by `rounding + border_size`; the border takes none of the gap, so the radius
  of the cutout that shares that corner's centre adds all three. Without a border
  it is `rounding + gaps_out`. Where the gaps differ the smallest counts; a
  phone-sized screen has no gaps.

**Known differences** (accepted)

- Text rendering: Qt Quick's distance-field glyphs carry more ink than
  HyperTK's coverage rasteriser (label pixels 10-30/255 lighter in the QML
  original), and glyphs lie within about 1 px of each other.
- Filled Material Symbols: the QML original asks `FILL 1`, but its runtime
  draws glyphs whose filled form overlaps its own contours with holes (the
  volume icon looks outlined, the notification bell has a notch); the Rust
  shell draws them filled.
- Scaled live windows' edges: the QML original blends the 1 px edge with what
  lies behind, the Rust shell draws a hard edge. The OSD pill's bottom corners
  are aliased in the QML original, antialiased in the Rust shell.
- Half-pixel edges: the tray's end group stands at a half pixel (y 3.5 in the
  24 px band at scale 1). Qt's OpenGL renderer fills a half-pixel edge with the
  pixel below, HyperTK's Vulkan renderer with the pixel above, the two fill
  conventions with their y axes flipped. A renderer matter, not the panel's
  layout; a fix would be a rasterisation rule for every primitive HyperTK draws
  and needs its own round of measurements.
- Services the QML original reads over D-Bus (NetworkManager, BlueZ, polkit) were
  not faked in the comparison; the dialogs have no QML counterpart (they are
  tested in `tests/rig_dialogs.rs`).

**Performance** (fleet-3 integration, `tests/rig_performance.rs`, a release
build on the rig's compositor of the time, nested on an NVIDIA GPU, both default
outputs, all 13 modules, tablet mode, the idle policy and the screensaver turned
off while measuring; not re-measured inside HyperWM):

- Idle for 30 s: 0.033 % of one core (0.01 s), about 9 to 11 context switches a
  second, almost all of them the GPU driver's own thread and the `blocking`
  crate's idle pool threads. Nothing of the shell's own polls while idle.
- Frames: the shade, all apps, recents and the on-screen keyboard committed at
  the outputs' 60 Hz (median 16.7 ms, 95th percentile within 17.1 ms); CPU per
  frame 0.18 to 0.35 ms. **Frame pacing is no longer measured**: the metric was
  a `WAYLAND_DEBUG` trace of the client's `wl_surface.commit`, and the embedded
  shell has no Wayland connection (docs/SHELL-P7.md section 12.2). CPU, wakeups
  and memory stay in `rig_performance`.
- Memory: 338.9 MiB resident after the start (PSS 224.1 MiB, 18 threads),
  growing about 3 MiB per 60 open-and-close cycles of six modules after the
  first 60; not yet explained (caches that grow or a small leak).
- Video wallpaper, a 1080p 30 fps video on both outputs: about 1.25 % of one
  core for H.264 and 1.30 % for H.265; RSS 387.0 MiB with H.264.


# Phase P2

Sections 20 to 35 are the contract of phase P2, binding for its eight build
agents together with the stubs in `crates/hyper-shell/src/` (written by the
contract phase; their public items, signatures and doc comments are as binding
as this text, with the exception in section 22). Sections 1 to 18 stay in
force for everything P2 does not change; where P2 adds to a P1 section, the P2
section says so. The reference is the QML original's working tree as it is now
(`Modules/Notifications`, `Modules/Shade` with `Tiles`, `Modules/Osd`,
`Modules/PowerMenu`, `Modules/Panel/PanelTray.qml`, the Core files below).
Phase P3's contract is `docs/SHELL-P3.md`; the screenshot application's is
`docs/SCREENSHOT.md`, the compositor's dialog program's `docs/DIALOG.md`.

## 20. P2: scope

P2 ports, 1:1 (PORT-MAP sections 1 and 3: the same modules, behaviour,
layout rules, constants, animations, IPC functions, dev hooks and log texts):

- `Modules/Notifications`: all twelve QML files, `silhouette.frag`
  (`crates/hyper-shell/shaders/silhouette.frag`, unchanged, compiled by
  `build.rs` into `shaders::SILHOUETTE_FRAG`: done by the contract).
- `Modules/Shade`: all files but `ShadeControl.qml` (P1), and
  `Modules/Shade/Tiles`: 25 tiles, 12 details files, `AudioDeviceDetails`,
  `QsDetailsHost`, `QsTileDef`, `TileRegistry`.
- `Modules/Panel/PanelTray.qml` and the panel's notification icons (the
  panel's two empty places of P1, section 14).
- `Modules/Osd`, `Modules/PowerMenu`.
- The Core backends of quick settings: `AutoRotate`, `DiskUsage`, `Hotspot`,
  `KeepAwake`, `NightLight`, `NmConnections`, `PidFile`, `Printers`,
  `Radios`, `ScreenEffects`, `ScreenRecorder`, `TailscaleState`, `Torch`,
  `VpnConnections`.
- The service adapters P2 reads (section 24): Networking (the P1 `Network`
  adapter gets its backend), Pipewire, Bluetooth, Mpris, NotificationServer,
  SystemTray, PowerProfiles and logind's power actions, the backlight.
- New, without QML counterpart: the shell's three agents (polkit,
  NetworkManager secrets, BlueZ pairing; `services/agents.rs`) and their
  dialogs (`src/dialogs/`; section 30).

Sizes: 14,051 lines of QML, JS and GLSL in PORT-MAP's count (the JS is P0's,
already ported: `hyper-shell-logic`'s `notifications`, `shade`, `osd`,
`power_menu` and `core::{audio_devices, child_process, disk_usage,
lpstat_output, night_light, nmcli_output, recording, rfkill_output,
screen_shader, tailscale_status, torch, tray_items}`; call them, never
re-implement them).

## 21. P2: ownership

Eight builders work in parallel; every file has exactly one owner; nobody
edits another owner's file. A builder may add private submodules only inside
its own files (`mod foo;` in `x.rs`, the file `src/<dir>/x/foo.rs`).

**Final, written by the contract, never edited by builders**: every `mod.rs`
of P2's trees (`notifications`, `shade`, `shade/tiles`, `osd`,
`power_menu`, `dialogs`, `panel`), `src/shaders.rs`, `build.rs`,
`crates/hyper-shell/shaders/*`, this document's sections 20 to 35. A needed
change is a contract issue. `main.rs`, `core/mod.rs`, `services/mod.rs`,
`context.rs`, `shell.rs`, `screen_shell.rs` and `ipc.rs` are p2-core's in the
build phase (the P1 rule that they are final ends: p2-core applies P3's
requests to them, section 23).

| owner | files |
|---|---|
| `p2-core` | `src/main.rs`, `context.rs`, `shell.rs`, `screen_shell.rs`, `ipc.rs`, `core/mod.rs`; `src/services/` (all adapters: `agents`, `audio`, `backlight`, `bluetooth`, `clock`, `desktop_entries`, `hyperwm`, `mpris`, `network`, `notifications`, `power`, `toplevels`, `tray`, `mod.rs`, and `battery.rs`: P1's fixes are finished, so it is p2-core's like the other adapters); `src/core/{nm_connections,hotspot,vpn_connections,radios,tailscale_state,pid_file}.rs`; the crate's `Cargo.toml`, the root `Cargo.toml` and `Cargo.lock` (each in one write of the complete file); `examples/fake_polkit_helper.rs` (section 34); `tests/rig_p2_core.rs` (+ `tests/p2_core_support/`) |
| `p2-notifications` | `src/notifications/{heads_up_screen,notification_card,notification_entry,notification_group,notification_group_header,notification_icons,notification_list,notification_menu,notification_store,notifications,rounded_image,swipe_row}.rs`; `tests/rig_notifications.rs` |
| `p2-shade` | `src/shade/{shade,shade_screen,shade_toolbar,notifications_area,brightness,media_card,optional_loader,tray_buttons,shade_control}.rs`; `tests/rig_shade.rs` |
| `p2-quick-settings` | `src/shade/{quick_settings_content,quick_settings_model,qs_tile,qs_tile_grid,qs_pager,qs_page_dots,qs_slider,qs_edit_panel,qs_edit_state,qs_edit_strip,qs_library_entry,tile_details}.rs`; `src/shade/tiles/{qs_details_host,qs_tile_def,tile_registry}.rs`; `tests/rig_quick_settings.rs` |
| `p2-tiles-network` | `src/shade/tiles/{internet_tile,wifi_tile,hotspot_tile,hotspot_details,vpn_tile,vpn_details,bluetooth_tile,airplane_tile,tailscale_tile,tailscale_details}.rs`; `tests/rig_tiles_network.rs` |
| `p2-tiles-display` | `src/shade/tiles/{night_light_tile,night_light_details,color_correction_tile,color_correction_details,color_inversion_tile,extra_dim_tile,dark_theme_tile,rotation_tile,flashlight_tile,keep_awake_tile,keep_awake_details,battery_saver_tile,dnd_tile}.rs`; `src/core/{night_light,screen_effects,keep_awake,torch,auto_rotate}.rs`; `tests/rig_tiles_display.rs` |
| `p2-tiles-tools` | `src/shade/tiles/{audio_output_tile,audio_input_tile,audio_device_details,mic_access_tile,color_picker_tile,color_picker_details,screenshot_tile,screenshot_details,screen_record_tile,screen_record_details,printers_tile,printers_details,disk_usage_tile,disk_usage_details}.rs`; `src/core/{screen_recorder,printers,disk_usage}.rs`; `tests/rig_tiles_tools.rs` |
| `p2-osd-power-tray-dialogs` | `src/osd/{osd,osd_screen,osd_pill,backlight}.rs`; `src/power_menu/{power_menu,power_menu_screen,power_menu_button}.rs`; `src/panel/panel_tray.rs` and **`src/panel/panel.rs`** (P1's, for the tray and the notification icons); `src/dialogs/{dialogs,dialog_window,dialog_card,password_field,polkit_dialog,secrets_dialog,pairing_dialog}.rs`; `tests/rig_osd_power_tray.rs`, `tests/rig_dialogs.rs` (+ `tests/dialogs_support/`: the fake agents' requesters) |

**P1 files a P2 builder changes**: `src/panel/panel.rs` →
p2-osd-power-tray-dialogs (section 26); `src/shade/shade_control.rs` →
p2-shade (only if the shade needs more of it; its public items stay);
`src/services/clock.rs` → p2-core (the contract added `LocalDate` and
`SystemClock::date`, implemented). No other P1 file changes in P2: the
frame already draws `ShadeControl::surface`, the wallpaper and the panel
already drive `ShadeControl`, `ShellState` already has every function P2
calls (`open_shade`, `toggle_shade`, `set_shade_panel`, `toggle_power_menu`,
`close_all`, `hold_raise` (gone with the owner's changes after P3: docs/NEXT-PORT.md 3.1), `request_item_menu`, `focused_screen`,
`lock_requested`). A P2 builder that finds it needs a change in a P1 file of
shell-core's or shell-surfaces' (widgets, frame, dock, wallpaper, core) does
not make it: it is a contract issue in its result. The files of P1's
(finished) fixes agent (`xtask/`, `tests/common/`,
`core/home_items.rs`, `widgets/icon.rs`, section 19) are final in this
build phase: nobody edits them (a needed change is a contract issue);
`services/battery.rs` is p2-core's (above). The P3 builders' files
(`docs/SHELL-P3.md` section 2: `src/app_drawer/`, `src/home/`,
`src/recents/`, `src/navigation/`, `core/drag_controller.rs`,
`core/workspace_rules.rs`, and the P1 files p3-home changes:
`widgets/folder_panel.rs`, `core/folder_state.rs`, `dock/dock.rs`,
`wallpaper/wallpaper.rs`) and the two programs' crates
(`crates/hyper-screenshot/`: app-screenshot, `crates/hyper-dialog/`:
app-dialog) are never touched by P2 builders. `tests/common/mod.rs` is
read-only: P2 builders use its public helpers and put anything more in
their own `tests/<support dir>/`; fixtures go under
`tests/fixtures/<slug>/` (the owner's slug). `NOTICE` is app-screenshot's
(docs/SCREENSHOT.md section 2); the other files at the repository's root
(`LICENSE`, `LICENSES/`, `README.md`, `.cargo/`, `.gitignore`) and `docs/`
are final in this phase.

**Manifests**: the contract already added every dependency P2 needs
(`hypertk-dbus`, `hypertk-pipewire`, `hypertk-svc-bluetooth`,
`hypertk-svc-hardware`, `hypertk-svc-network`, `hypertk-svc-polkit`,
`futures-lite`, `rustix` (`fs`, `process`), `zbus`; dev: `hypertk-dbus`
(`testing`), `async-io`), P3's (`docs/SHELL-P3.md` section 12, R5) and
the screenshot program's (`image`, docs/SCREENSHOT.md section 15: applied
in the contract review, root entry and `crates/hyper-screenshot/Cargo.toml`).
Another need of a P2 or P3 builder goes to p2-core's result, not into the
manifest; p2-core alone writes the root manifest, the lock file and
`crates/hyper-shell/Cargo.toml`. app-screenshot and app-dialog own their
crates' manifests (one write of the complete file, only dependencies
already in the root's `[workspace.dependencies]`; a new root entry is a
request in their result).

**Build order at run time** (the code compiles against the stubs from the
start; at run time a `todo!()` panics until its owner has implemented it):
the frame's panel makes `NotificationIcons` (p2-notifications) and
`PanelTray` (p2-osd-power-tray-dialogs), which read the store and the tray
adapter; every shell start therefore needs p2-notifications' store and
icons and p2-core's `Notifications` and `SystemTray` adapters once
p2-osd-power-tray-dialogs has wired the panel. p2-osd-power-tray-dialogs
wires the panel last (after its own unit tests pass), and a builder whose rig
test fails on another owner's `todo!()` waits and retries (section 18's
rule). p2-core switches `ShellContext::new` from the adapters' `headless()`
to their backends (`connect`, `serve`, `register`) as it implements them, and
adds the `load_module` lines (section 26) once the four modules' `new` no
longer panic; until a module is implemented, `load_module` keeps returning
`None` for it (`no module {name}`), so the default module list never starts a
`todo!()`.

## 22. P2: conventions

Section 3 applies, with these additions:

- **Binding interfaces.** Public items used across owners (the adapters,
  the Core singletons, `QsTileDef`/`DetailsArgs`/`TileDetailsView`/
  `DetailsFactory`/`marker_details`, `tiles::constructor`, `TileView`,
  `QuickSettingsModel`, `QsEditState` with `EditHost`/`EditHit`/`EditDrag`,
  `QuickSettingsContent`, `QsPager`, `QsEditPanel`, `QsEditStrip`,
  `TileDetails`, `Brightness`, `MediaCard`, `TrayButtons`,
  `NotificationStore`, `NotificationEntry`, `NotificationGroup`,
  `NotificationList`, `NotificationIcons`, `PanelTray`, `Dialogs`, the module
  types' `new`, the `NAMESPACE` constants, the dev hooks) are binding as
  written. Public items used only by their owner's own files may be refined
  by that owner (renamed, retyped, added, removed), reported in its result.
- **Lazy singletons.** QML makes a singleton when a file first names it. The
  P2 singletons (`NotificationStore` and the fourteen Core backends but
  `PidFile`, which is not one) are made on first use through the context's
  accessors (`shell.night_light()`, ...; `OnceCell`), so a shell without the
  Shade module starts no wlsunset replacement, no polling and no shader, as
  the QML. A singleton's `new` takes `&Shell` and must not ask for itself;
  it may ask for others (Hotspot and VpnConnections ask for NmConnections).
  The notification store is made at startup by the panel's icons, as in the
  QML.
- **Snapshots.** Quickshell's service objects (networks, devices, nodes,
  players, tray items) become `Clone + PartialEq` snapshots in tracked
  props; their methods are the adapter's, by the snapshot's `id`/`key`.
  Objects the QML compares by identity (`NotificationEntry`,
  `NotificationGroup`, `QsTileDef`) implement `PartialEq` as `ptr::eq`, so
  `Prop<Vec<Rc<T>>>` changes exactly when the list's objects do.
- **Headless adapters.** Every adapter has `headless()` (implemented by the
  contract): plain props a test sets, and the requests a test reads back with
  `recorded()` (one text line per request, as each method's doc says;
  taken). Unit tests of modules, tiles and dialogs use them through
  `ShellContext::headless`; they never need a backend.
- **Stand-ins and native replacements** (section 25): where PORT-MAP
  section 3 gives a native replacement, the native path is the default and
  the QML's `HYPER_SHELL_*` stand-in variable, when set, selects the QML's
  program path (a mock that prints, as the QML's README describes), so the
  rig can drive the shell through them; `standIn` of a tile is "that variable
  is set", as in the QML.
- **Secrets.** Passwords, PINs, passphrases and VPN secrets are
  `services::agents::Secret` (= `hypertk_dbus::Secret`: zeroed when dropped,
  printed as `Secret(..)`, not `Clone`). They go from a text field to the
  service in one move (`PasswordField::take`, `TextInput`'s text replaced
  by "" right after), never into a log line, an IPC answer (the dev
  `dialogs state` says only `filled`), a debug overlay, a panic message, a
  file or a `recorded()` line. Tests use made-up secrets and assert that
  they appear in none of the shell's log output.
- **Dry run.** `HYPER_SHELL_DEV_DRYRUN=1` (`DevHooks::dev_dryrun`) as the
  QML: tiles and details go through `QsTileDef::run`, the power menu logs.
- **Equality of floats in props**: as P1 (a prop set to the same value does
  not notify).

## 23. P2: the shell context

Section 4 holds; P2 adds:

- **DevHooks** fields (section 29): `nmcli`, `rfkill`, `sunset`, `df`,
  `leds_dir`, `backlight_dir`, `tailscale`, `cups_bin`, `lpstat`,
  `recorder`, `hyperde`, `rotation_file`, `dms`, `polkit_helper`,
  `runtime_dir`, `home`, `config_home` (from the environment by
  `DevHooks::from_lookup`, implemented and tested by the contract).
- **Services** fields (section 24): `audio`, `bluetooth`, `mpris`,
  `notifications`, `tray`, `power`, `backlight`, `agents`; `network` gets
  its backend. `ShellContext::new` creates them after the clock (in that
  order: network, audio, bluetooth, mpris, notifications, tray, power,
  backlight, agents); `ShellContext::headless` with their `headless()`.
- **Lazy singletons** with their accessors (section 22):
  `notification_store`, `nm_connections`, `hotspot`, `vpn_connections`,
  `radios`, `tailscale_state`, `night_light`, `screen_effects`,
  `keep_awake`, `torch`, `auto_rotate`, `screen_recorder`, `printers`,
  `disk_usage`.
- **P3.** p2-core applies `docs/SHELL-P3.md` section 12 ("Requests to the
  shared files") as it stands at build time, and lists what it applied in
  its result: R1 (`shell.rs`: P3's four `load_module` arms), R2
  (`context.rs`: `overview_gesture`, `DragController::connect` in
  `Singletons::new` with the new `screens` parameter), R3
  (`services/hyperwm.rs`: `WorkspaceInfo`, `ClientInfo`, `MonitorPlace`
  and their props), R4 (`services/toplevels.rs`: `Toplevel::close`,
  `new_with_close`). R5 (the manifests: `rustix` with `process`) and R6
  (this document's sections 4, 7 and 14) are applied by the contract. R1 to
  R4 go in first thing (R2 with or before R1, which names
  `shell.overview_gesture`): P3's stubs never panic (their modules make no
  windows, `DragController::connect` returns the inert controller,
  `OverviewGesture` is complete), so the shell runs as before until the P3
  builders fill them, and the P3 builders, who may not name a section-12
  item before it exists, are not kept waiting. This differs from P2's own
  modules, whose stubs do panic (section 21, "Build order at run time").
  Where a P3 request and this contract conflict (the same name, the same
  IPC target), p2-core keeps both working if it can and reports the
  conflict.
- **The programs.** docs/SCREENSHOT.md section 15's only request (the root
  entry `image`) is applied by the contract review; docs/DIALOG.md has
  none. A later request of app-screenshot or app-dialog (a root
  `[workspace.dependencies]` entry) reaches p2-core through the fleet's
  owner, never by editing the root manifest themselves.

## 24. P2: services

The modules read only the adapters (section 5's rule); the Core backends of
quick settings may use HyperTK's services and hypertk-svc-desktop's
processes directly where the QML ran programs or files itself (NightLight:
gamma and CTM; KeepAwake: idle inhibition; Torch: LEDs; Radios: rfkill;
DiskUsage: statvfs; the program-running backends: processes).

| adapter (file) | replaces | bound to (HyperTK) | without backend |
|---|---|---|---|
| `Network` (`network.rs`) | `Networking.devices`, `wifiEnabled`, a device's `type`, `connected`, `networks`, `scannerEnabled`; a network's `name`, `signalStrength`, `connected`, `known`, `stateChanging`, `security`, `connect()`, `connectWithPsk()`, `disconnect()` | hypertk-svc-network (`docs/api/hypertk-svc-network.md`): NetworkManager on `Bus::system()`, its devices, Wi-Fi access points grouped by SSID, `WirelessEnabled`, `RequestScan`, `ActivateConnection`/`AddAndActivateConnection`/`DeactivateConnection`; followed as NetworkManager comes and goes | no devices, Wi-Fi off, `available` false |
| `Audio` (`audio.rs`) | `Pipewire.defaultAudioSink`, `defaultAudioSource`, `nodes`, a node's `audio.volume`/`muted`, `preferredDefaultAudioSink`/`Source` | hypertk-pipewire (`docs/api/hypertk-pipewire.md`): the session's PipeWire (`PIPEWIRE_RUNTIME_DIR`, `XDG_RUNTIME_DIR`), registry, the `default` metadata, the device nodes' `Props` | no nodes, no defaults |
| `Bluetooth` (`bluetooth.rs`) | `Bluetooth.defaultAdapter` (`enabled`, `discovering`, `devices`), a device's state and `connect`/`disconnect`/`pair` | hypertk-svc-bluetooth (`docs/api/hypertk-svc-bluetooth.md`): BlueZ on the system bus, the first adapter | no adapter |
| `Mpris` (`mpris.rs`) | `Mpris.players` and a player's members | hypertk-svc-system's `Mpris` on `Bus::session()` | no players |
| `Notifications` (`notifications.rs`) | `NotificationServer { onNotification }`, `Notification`'s members, `invoke`, `dismiss`, `expire`, `closed` | hypertk-svc-system's `NotificationServer` (capabilities: NotificationStore.qml's) | not serving; tests emit `arrived` |
| `SystemTray` (`tray.rs`) | `SystemTray.items`, an item's members and actions, `QsMenuOpener` | hypertk-svc-system's `SystemTray` (watcher when none runs, host) and `DbusMenu` | no items |
| `Power` (`power.rs`) | `PowerProfiles.profile`, BatterySaverTile's daemon probe; `loginctl poweroff|reboot|suspend` | hypertk-svc-system's `PowerProfiles` and `Logind` (`PowerOff`, `Reboot`, `Suspend`, interactive) | no profiles; actions recorded |
| `Backlight` (`backlight.rs`) | brightnessctl's `info`/`set` and the watched `actual_brightness` of Osd/Backlight.qml and Shade/Brightness.qml | hypertk-svc-hardware's `Backlight::open_preferred` with `BrightnessWriter::Logind` (logind `SetBrightness`); `HYPER_SHELL_BACKLIGHT_DIR`: that tree, `BrightnessWriter::Sysfs`; the file watched with `EventLoop::watch_path` besides uevents | no device |
| `Agents` (`agents.rs`) | (new) | hypertk-svc-polkit (`PolkitAgent`, helper from `HYPER_SHELL_POLKIT_HELPER` or its `DEFAULT_HELPER`), hypertk-svc-network's `SecretAgent` (identifier `org.hyperde.shell`), hypertk-svc-bluetooth's agent (`KeyboardDisplay`, default agent); section 30 | nothing registered; tests emit requests |
| `SystemClock` (`clock.rs`) | + the date (`LocalDate`, `SystemClock::date`) for the shade's toolbar | `localtime_r` | `fixed` |

The four batch-4 HyperTK contracts are written in parallel with this one
(`docs/api/hypertk-svc-network.md`, `-svc-bluetooth.md`, `-svc-polkit.md`,
`hypertk-pipewire.md` in HyperTK). The adapters' public interface above is
the shell's and does not change with them; p2-core binds it to what those
contracts give. What the shell needs from them, should a contract lack it:
NetworkManager's devices with type, state, interface, wireless capabilities
(AP), access points (SSID, strength, flags), `WirelessEnabled`
(read/write), scans, activation of saved and new profiles (with a PSK),
deactivation, the connection profiles' id, uuid, type, timestamp and active
state, adding and updating a profile with secrets (the hotspot), reading a
profile's secrets (the hotspot's passphrase), the secret agent; PipeWire's
nodes (props, media class, `Props` volume and mute with change
notification), the `default` metadata (`default.audio.sink`/`source`, and
writing `default.configured.audio.*`), setting a node's volume and mute;
BlueZ's adapters (`Powered`, `Discovering`, start/stop discovery), devices
(`Alias`, `Address`, `Icon`, `Connected`, `Paired`, `Bonded`, `Trusted`,
Battery1 `Percentage`; connect, disconnect, pair, trust), the agent; polkit's
agent with the conversation (prompt with echo, info, error, retry,
cancel, identities).

Quickshell's semantics the adapters keep: the default sink and source are
the `default` metadata's `default.audio.sink`/`source` nodes (Quickshell's
`defaultAudioSink`), their volume is the mean of the channel volumes as
Quickshell reports it (the cube root of `Props`' linear `channelVolumes`,
as hypertk-pipewire's `NodeVolume` gives it, the scale pavucontrol and
`wpctl` show); `isSink` is hypertk-pipewire's `is_sink` (`Audio/Sink`,
`Audio/Duplex` and playback streams `Stream/Output/Audio`: Quickshell's
`Sink` flag); `isStream` a class starting `Stream/`; a Wi-Fi
network is connected when the device's active access point has its SSID;
`known` when a saved profile's SSID equals it; Bluetooth's default adapter is
the first one BlueZ lists; tray icons prefer the theme name, else the
pixmap closest to the size asked; a notification's `lastGeneration` is
false for every notification of a running server (persistence across shell
restarts is not kept: Quickshell's comes from its reload, which the Rust
shell has not).

## 25. P2: native replacements

PORT-MAP section 3, decided. "Stand-in" is the `HYPER_SHELL_*` variable
that, when set, selects the QML's program path instead of the native one.

| QML program | native (default) | stand-in, fallback |
|---|---|---|
| `nmcli` (NmConnections, Hotspot, VpnConnections) | NetworkManager over D-Bus (hypertk-svc-network): profiles and active connections → `nmcli_output::Connection`s; up/down/add/modify/secrets as the QML's nmcli commands do | `HYPER_SHELL_NMCLI`; fallback to `nmcli` when NetworkManager does not answer on the system bus |
| `rfkill -J`, `rfkill block|unblock all` (Radios) | `/dev/rfkill` (hypertk-svc-hardware `Rfkill`): events instead of polling; `RFKILL_OP_CHANGE_ALL` for all types | `HYPER_SHELL_RFKILL`; fallback to `rfkill` when `/dev/rfkill` cannot be opened |
| `brightnessctl` (Osd/Backlight, Shade/Brightness) | the `Backlight` adapter | none (`HYPER_SHELL_BACKLIGHT_DIR` is a tree, written directly) |
| `wlsunset` (NightLight) | gamma ramps (`GammaRamp::from_temperature(size, kelvin, 1.0)`) per output with a gamma table (PQ and HLG outputs included: the shell sends the plain SDR ramp and HyperWM turns it into a transfer-aware LUT on such outputs, see HyperWM's docs/PICTURE.md) through the embedded `Host::set_gamma` (`set_gamma(output, None)` when off; no CTM fallback, the output's one CTM belongs to screen effects, docs/SHELL-P7.md section 7.6); while `wanted`: the night temperature inside the schedule (always with "manual"), 6500 K (identity) outside it (wlsunset's day); a temperature or schedule change applied 300 ms after the changes stop | `HYPER_SHELL_SUNSET` runs that program as the QML runs wlsunset |
| `hyprctl eval` of the screen shader, `hyprctl monitors -j`, `getoption` (ScreenEffects) | one colour matrix per enabled sRGB output through the embedded `Host::set_ctm` (docs/SHELL-P7.md section 7.6); HyperWM has no runtime screen shader (no `eval`), so inversion and corrections with a negative component are reported unavailable with their reason | `HYPER_SHELL_HYPERCTL` runs the QML's apply script with it |
| `dms screenshot MODE`, `dms color pick -a --hex --raw -l` (Screenshot, Color picker) | `hyper-screenshot` with the same arguments (docs/SCREENSHOT.md section 3 keeps the command tree) | `HYPER_SHELL_DMS` names the program |
| `df -P -k -l` (DiskUsage) | `/proc/self/mounts` + `rustix::fs::statvfs` (`core::disk_usage::mounts_of`) | `HYPER_SHELL_DF` |
| `sh` LED listing and `printf > brightness` (Torch) | hypertk-svc-hardware `list_leds`, `pick_torch`, `Led::set` with `BrightnessWriter::Sysfs` (the file, as the QML's `printf`; the torch is offered only where it is writable) | `HYPER_SHELL_LEDS_DIR` is a tree |
| `dbus-send`/`busctl` probe (BatterySaverTile) | `Power::profiles_available` | none |
| `loginctl poweroff|reboot|suspend` (PowerMenu) | logind (`Power::run`) | none; the dry run logs the QML's text |
| `Quickshell.clipboardText = c` (ColorPickerDetails) | `Compositor::set_selection` (`Host::set_selection`, contract 1.5; it replaces wlr data-control) | none |
| `Qt.openUrlExternally(url)` (TailscaleState) | the default application of `x-scheme-handler/<scheme>` (hypertk-svc-desktop mimeapps), launched with the URL | `xdg-open URL` when there is none |

Programs that stay programs, run through hypertk-svc-desktop's processes
with the QML's arguments and `sh -c` guards: `tailscale`, `lpstat`,
`cupsenable`, `cupsdisable`, `cancel`, `wf-recorder`, `hyperde rotation`,
`hyper-screenshot`, the PidFile's reap and write scripts
(`child_process::reap_command`, `write_command`). `PidFile("wlsunset")`
stays in NightLight to end a wlsunset an earlier (QML) shell left holding
the gamma; NightLight takes the gamma only once it is `ready`.

## 26. P2: modules, screens, the panel

- `shell::load_module` (p2-core) gets, once each module's `new` works:
  `"Notifications" => Notifications::new`, `"Shade" => Shade::new`,
  `"Osd" => Osd::new`, `"PowerMenu" => PowerMenu::new` (each `as Rc<dyn
  Module>`), and P3's modules as `docs/SHELL-P3.md` asks. Each module makes
  its per-screen objects with `hypertk::per_screen` as P1's `Wallpaper` does
  (an `Instantiator` of a slot that disposes by `close()`; a screen whose
  windows fail is logged `{screen}: {error}` and skipped), and registers its
  IPC target in its `new` (section 28).
- `ShellRoot::new` (p2-core) makes `Dialogs::new(shell)` after the modules,
  always; `ShellRoot::close` closes it first, then the modules, then the
  screens.
- **The panel** (`panel.rs`, p2-osd-power-tray-dialogs): in the start row,
  `NotificationIcons::new(shell, profile, icon_size)` (the QML's
  OptionalLoader always loads it here; the row stands a gap (`dp(6)`) after the
  clock, or after the date where it shows, section 13), with `max_width` =
  `max(0, end group x − row x − gap)`, the room up to a gap before the end
  group (Panel.qml's `max(0, width · 0.75 − start_inset − clock width −
  dp(24))` had no date) and `color` to the clock's colour; in the end group, before the do-not-disturb icon,
  `PanelTray::new(shell, icon_size)` with `max_width` = `width · 0.2`,
  `color` = `Theme.surfaceText`, visible while `!shade_open`. Making the
  icons makes the store (`shell.notification_store()`), which starts the
  server's adapter subscription: the notification server is up from the
  first frame, as in the QML.
- The Shade module makes one `QuickSettingsModel` (which makes the
  `TileRegistry` with every tile, the `QsEditState` and the `Brightness`)
  and a `ShadeScreen` per screen with the model; it refreshes the
  brightness each time the shade opens.
- `NotificationsArea` makes `NotificationList::new(shell, profile)`
  (p2-notifications) unconditionally; its placeholder stays unused.
- `QuickSettingsContent` makes `TileDetails` for "wifi"/"bluetooth" and
  `QsDetailsHost` for other details names, only while shown; it makes
  `MediaCard::new` (p2-shade) and reads `model.brightness` (p2-shade's
  `Brightness`).

## 27. P2: windows

All P2 layer windows are created with `LayerWindowOptions { output:
Some(screen name), .. }`, transparent, exclusive zone -1 (QML's
`ExclusionMode.Ignore`).

| window | file | layer | anchors, size | keyboard | input region | namespace | lives |
|---|---|---|---|---|---|---|---|
| HeadsUpScreen | notifications/heads_up_screen.rs | Overlay | all | none | the card's holder (card + 24 dp pad); while the menu shows the whole window and the keyboard's rectangle | `hyper-shell:notifications` | per screen; mapped while `entry` is set |
| ShadeScreen | shade/shade_screen.rs | Overlay | all, margins = the work area's insets (`ceil`) | exclusive while open, else none | whole window | `hyper-shell:shade` | per screen; made while `shown` |
| OsdScreen | osd/osd_screen.rs | Overlay | top and the end edge (right; left for right-to-left), margins `place.top`, `place.inset`; size `pillSize` width × `place.height` | none | whole window | `hyper-shell:osd` | per screen; made while wanted or `appear > 0` |
| PowerMenuScreen | power_menu/power_menu_screen.rs | Overlay | all | exclusive while wanted, else none | whole window | `hyper-shell:power-menu` | per screen; made while wanted or `appear > 0` |
| KeepAwake surface | core/keep_awake.rs | Bottom | top, left; 1 × 1 | none | empty | `hyper-shell:keep-awake` | while on; `screen_names[0]` |
| DialogWindow | dialogs/dialog_window.rs | Overlay | all | exclusive while a field is shown, else on demand | whole window | `hyper-shell:dialog` | while a dialog shows; the screen focused when it opened |

Animations as the QML: the shade's expansion `Easing.BezierSpline [0.4, 0,
0.2, 1]` over `shadeLayout.settleDuration`; the heads-up slide 32 dp; the
OSD's `appear`; the power menu's `appear` 200 ms in, 140 ms out, OutCubic;
the dialog's fade and card scale 150 ms (UninstallDialog.qml).

## 28. P2: IPC

Targets register in module order after `shell` and `frame`: with the
default module list `notifications` (Notifications), `shade` (Shade), P3's
targets where their modules stand, `osd` (Osd); then `dialogs` (only with
`HYPER_SHELL_DEV=1`). The QML's PowerMenu has no target. Answers as section
9 (`ipc::js_json` for JSON).

| target | function | answer |
|---|---|---|
| `notifications` | `clear(): void` | `NotificationStore.dismissAll()` |
| `notifications` | `count(): int` | `NotificationStore.count` |
| `notifications` | `dnd(): bool` | `Settings.doNotDisturb` |
| `notifications` | `toggleDnd(): void` | flips `do-not-disturb` |
| `shade` | `open(panel: string): void`, `openOn(screen: string, panel: string): void`, `toggle(panel: string): void` | `openShade`/`toggleShade` with "quickSettings" or "notifications" (anything else) |
| `shade` | `details(tile: string): void` | Shade.qml's `details` |
| `shade` | `close(): void` | `closeAll()` |
| `shade` | `layout(): string` | `<screen> single|split` per screen, `\n`-joined |
| `shade` | `qsLayout(): string` | `{"saved", "layout", "shown", "known", "library"}` as JSON (`saved` the parsed `quick-settings` text, `{}` when unset; `library` `[{"category", "keys"}]`) |
| `shade` | `qsTiles(): string` | per tile `key\ticon\tlabel\tsecondary\tflags` (flags: `on`/`off`, `unavailable`, `action`, `details:<name>`, `library`, space-joined) |
| `shade` | `page(n: int): string`, `pages(): string` | `<current>/<count>` or `quick settings are not shown` |
| `shade` | `edit(mode: string): string` | `editing <screen>` or `idle` |
| `shade` | `qsState(): string` | `editing|idle <page> <selected or -> <drag or ->` |
| `shade` | `status(): string` | `<screen> <panel> <details or ->` or `closed` |
| `shade` (dev) | `swipePages(dx: real, ms: int)`, `editPress(x: real, y: real)`, `editMove(x: real, y: real, ms: int)`, `editRelease()`, `editCancel()`, `editTap(x: real, y: real)`, `editKey(name: string)`, `editAdd(tile: string)`, `editRemove(tile: string)`, `editResize(tile: string, size: string)`, `editSelect(tile: string)`, `editReset()`, `dragBegin(screen: string)`, `dragMove(distance: real)`, `dragEnd(speed: real)`, all `: string` | Shade.qml's answers; without `HYPER_SHELL_DEV=1`: `HYPER_SHELL_DEV is not set` |
| `osd` | `volumeUp(): void`, `volumeDown(): void`, `mute(): void`, `brightnessUp(): void`, `brightnessDown(): void` | Osd.qml's |
| `dialogs` (dev, new) | `state(): string` | `Dialogs::state_json` (section 30) |

The QML's function signatures (names, argument names and types, return
types) are the IPC's: `hyper-shell ipc show` lists them as `qs ipc show`
does.

## 29. P2: dev hooks

Read once at startup into `DevHooks` (context.rs) unless said otherwise.

| variable | read by | effect |
|---|---|---|
| `HYPER_SHELL_DEV=1` | shade.rs, dialogs.rs | the shade's dev functions; the `dialogs` target |
| `HYPER_SHELL_DEV_DRYRUN=1` | qs_tile_def.rs, tile_details.rs, power_menu.rs, screen_recorder.rs | tiles and the power menu only log (section 22) |
| `HYPER_SHELL_NMCLI` | nm_connections.rs, hotspot.rs, vpn_connections.rs; the tiles' `standIn` | the QML's nmcli path with that program |
| `HYPER_SHELL_RFKILL` | radios.rs; AirplaneTile's `standIn` | the QML's rfkill path |
| `HYPER_SHELL_DF` | disk_usage.rs | the QML's df path |
| `HYPER_SHELL_LEDS_DIR` | torch.rs | the LED tree (default `/sys/class/leds`) |
| `HYPER_SHELL_BACKLIGHT_DIR` | services/backlight.rs | the backlight tree, written directly (default `/sys/class/backlight` through logind) |
| `HYPER_SHELL_TAILSCALE` | tailscale_state.rs; TailscaleTile's `standIn` | the program (default `tailscale`) |
| `HYPER_SHELL_CUPS_BIN`, `HYPER_SHELL_LPSTAT` | printers.rs; PrintersTile's `standIn` | CUPS's programs' directory, lpstat |
| `HYPER_SHELL_RECORDER` | screen_recorder.rs | the recorder (default `wf-recorder`) |
| `HYPER_SHELL_DMS` | screenshot_tile.rs, color_picker_tile.rs | the program (default `hyper-screenshot`) |
| `HYPER_SHELL_POLKIT_HELPER` (new) | services/agents.rs | the polkit agent helper (tests: a fake helper) |
| `XDG_RUNTIME_DIR` | pid_file.rs, screen_effects.rs | `hyper-shell/<name>.pid`, `hyper-shell/screen-<hash>.frag` (`/tmp` without it, as the QML) |
| `HOME`, `XDG_CONFIG_HOME` | screen_recorder.rs | the videos folder (`user-dirs.dirs`) |

Gone: nothing; `HYPER_SHELL_DMS` keeps its name although its default is now
`hyper-screenshot`.

## 30. Agents and dialogs

No QML counterpart; written from the agents' D-Bus interface descriptions
(polkit's `org.freedesktop.PolicyKit1.AuthenticationAgent`,
NetworkManager's `org.freedesktop.NetworkManager.SecretAgent`, BlueZ's
`org.bluez.Agent1` in `doc/org.bluez.Agent.rst`), as the HyperTK services
implement them, and the look of the QML original's Material 3 dialog
(`Modules/Home/UninstallDialog.qml`, the same look `docs/DIALOG.md` section 5
gives hyper-dialog) with the shade's Wi-Fi password field.

**Registration** (p2-core, `Agents::register`, from `ShellContext::new`):
polkit's agent for this session on the system bus
(`PolkitAgentOptions::default()`; with `HYPER_SHELL_POLKIT_HELPER` set,
`helper` = that program and `helper_socket` = `None`, so a test's fake helper
is used and never polkit's socket); NetworkManager's secret
agent (identifier `org.hyperde.shell`, re-registered when NetworkManager
restarts); BlueZ's agent at its default path with capability
`KeyboardDisplay`, made the default agent (re-registered when BlueZ
restarts). A failed registration is logged `agents: {polkit|NetworkManager|
BlueZ} agent is not registered: {error}` (warn) and the shell goes on; the
`*_registered` props say what is registered. The rig has none of the three
services: the shell logs the three lines there and goes on.

**Requests** (`services/agents.rs`): `PolkitRequest` (action id, message,
icon, details, identities; `identity`, `prompt` with echo, `info`, `error`,
`busy`; `respond`, `select_identity`, `cancel`; `finished` with
`Authenticated`, `Cancelled`, `Failed`), `SecretsRequest` (connection name
and uuid, SSID, kind, fields, `request_new`; `respond`, `cancel`;
`cancelled`), `PairingRequest` (device name, address, icon; `kind`;
`accept`, `reject`, `respond_pin`, `respond_passkey`; `cancelled`). A
request nobody answers within the service's own timeout ends as that
service decides; the shell never answers on its own.

**Dialogs** (`src/dialogs/`, p2-osd-power-tray-dialogs):

- `Dialogs` (made by `ShellRoot`) takes each request; one dialog per kind at
  a time, others of that kind queued in order (a queued request withdrawn
  is dropped from the queue); kinds show independently (a polkit dialog and
  a pairing dialog may both be up, the newer above). A dialog opens on
  `ShellState::focused_screen()`. While `ShellState.locked`, new dialogs wait
  and show after the unlock (the session lock covers the overlay layer);
  a dialog up when the lock comes stays (it shows again after it).
- `DialogWindow`: section 27; scrim `Theme.scrim` at 32 %; card centred on
  the work area, above the on-screen keyboard's rectangle when it shows;
  fade 150 ms and card scale 0.95 → 1 over 150 ms, `OutCubic`
  (UninstallDialog's);
  Escape cancels; a press on the scrim cancels unless a field has text.
- `DialogCard`: UninstallDialog's card (doc comment of `dialog_card.rs`):
  width `min(560, max(280, min(area − 48, 400)))` dp, radius 28 dp,
  `surfaceContainerHigh`, padding 24 dp, column spacing 16 dp; icon 24 dp
  `secondary`; heading 24 dp `surfaceText`; message 14 dp
  `surfaceVariantText`, line height 20 dp; text buttons (40 dp, `primary`,
  Medium, state layer 12 % / 8 %), right-aligned, spacing 8 dp, stacked when
  too wide; keyboard: Tab/Shift+Tab/Left/Right move between buttons, Enter
  presses the focused button or, with none focused, the default button.
- `PasswordField`: the shade's Wi-Fi password field (TileDetails.qml): 48 dp
  (touch-first) or 40 dp, radius 12 dp, `surfaceContainerHighest`, border
  1 dp `outline`, 2 dp `primary` focused, 2 dp `error` on error, text 15 dp,
  placeholder `surfaceVariantText`; secret fields echo dots and have the
  show/hide button (`visibility`/`visibility_off`); it announces itself to
  the on-screen keyboard (`KeyboardState::focus_shell_field`, purpose
  "password", id `<kind>-<key>:<screen>`, blurred when it loses the focus or
  goes) as TileDetails' field does. The first field takes the focus when the
  dialog shows.
- Texts (English, as the shell's other texts):
  - polkit: icon `lock`; heading "Authentication required"; message the
    action's message; the identity's display name (a row with
    `arrow_drop_down` that opens the identities in the item menu when there
    are several); the prompt's text above the field ("Password" placeholder;
    the field secret unless `prompt.echo`); `info` below in
    `surfaceVariantText`, `error` in `Theme.error`; buttons "Cancel",
    "Authenticate" (default; disabled while `busy` or the field is empty);
    after an error the field is cleared and focused again.
  - secrets ("Wi-Fi" below is `WifiPsk`, `WifiWep`, and `Enterprise` with a
    non-empty `ssid`; "VPN" is `Vpn` and `Other("wireguard")`; "other" the
    rest): icon `wifi_password` (Wi-Fi), `vpn_key` (VPN), else `lock`;
    heading the SSID, else the connection's name; message "Enter the
    password for this network" (Wi-Fi), "Enter the secrets for this VPN
    connection" (VPN), "Enter the secrets for this connection" (other);
    with `request_new` "The password did not work. Enter it again." in
    `Theme.error` instead; one field per `SecretField` (its label as the
    placeholder); buttons "Cancel", "Connect" (default; enabled when every
    secret field has text).
  - pairing: icon `bluetooth`; heading "Pair with {device}?"
    (`AuthorizeService`: "Allow {device} to connect?"); confirm: the passkey
    as six digits (32 dp, `surfaceText`, `%06u`) and "Make sure it shows
    this passkey", buttons "Cancel", "Pair"; PIN: a field ("PIN", text, 1 to
    16 characters) and "Usually 0000 or 1234", "Cancel", "Pair"; passkey: a
    field (digits, at most 6), "Cancel", "Pair"; display passkey or PIN:
    "Type {code} on {device}, then press Return or Enter" with the code in
    large digits (the passkey `%06u`, typed digits shown in `primary`),
    "Cancel"; authorize: "Cancel", "Pair"; service: "Deny", "Allow".
- A dialog closes when its request ends (answered, cancelled by the user,
  withdrawn by the service: `finished`, `cancelled`); the next queued one of
  its kind shows.
- `dialogs state()` (dev only): `{"polkit": D, "secrets": D, "pairing": D}`,
  `D` null or `{"screen", "title", "fields": [{"key", "filled",
  "secret"}], "buttons": [{"label", "enabled", "x", "y", "width",
  "height"}], "queued": n}`, rectangles in the window's logical px; never a
  field's text.

## 31. P2: quick settings and the shade

- **Tiles.** A tile file is `pub fn new(shell: &Shell, key: &str) ->
  Rc<QsTileDef>`: it makes a `QsTileDef::new(shell, key)`, binds its props as
  the QML file binds them (`def.label.bind(...)`), sets its toggle
  (`set_toggle`) and details (`set_details(<details>::factory())`, or
  `marker_details()` for Internet, Wi-Fi and Bluetooth), keeps its timers and
  processes (`keep`), and wires `watched` to its backend as the QML's
  `onWatchedChanged` does. `tiles::constructor(file)` (final) maps the
  catalogue's files to these functions; `TileRegistry` makes every tile once
  in catalogue order. Details views are `pub struct <Name>Details { item,
  args, .. }` with `new(args: &DetailsArgs)`, `impl TileDetailsView` and
  `factory()`; the audio tiles use `audio_device_details::factory(is_input)`.
  Functions a details view calls on its tile are free functions of the tile's
  file (`screenshot_tile::capture`, `color_picker_tile::pick`,
  `night_light_tile::time_label`, `color_correction_tile::mode_name`).
- **TileView** is the QML's `legacy(entry)` object; the grid and the pager
  take `Vec<TileView>`; `TileView::toggle` is `def.activate()`.
- **Edit mode.** `QsEditState` is made by `QuickSettingsModel::new` (the QML
  singleton that the model registers in), reached as `model.edit_state`;
  `ShadeScreen` implements `EditHost` (`locate`, `drag_at`, `slop`) and
  registers it with `register_host(screen, Rc::downgrade(..))` while its
  window exists.
- **Brightness on a screen**: `showBrightness` is `brightness.available &&
  (/^(eDP|LVDS|DSI)/.test(screen) || screen_names.len() == 1)`.
- **The toolbar's dates**: `toLocaleDateString(Qt.locale(), "dddd, d MMMM")`
  and `"ddd, d MMM"`; `shade_toolbar::format_date` with the C locale's
  English names (Sunday … Saturday, January … December; Sun … Sat, Jan …
  Dec), which is what Qt prints for `C`/`POSIX`/unset locales and en_*; for
  other locales Qt prints the locale's names: a builder that adds names for
  more locales takes them from Qt 6.12's output (observed with `qml`, as
  section 13 did for the clock) and lists them in its result.
- **Media card position**: a 1 s timer while playing calls
  `Mpris::update_position` (the QML's `positionChanged()`).
- **Menus** in the shade and the heads-up window: `ShellState::request_item_menu`
  with host "shade" or "headsUp" and the window's `ItemMenu` (P1's widget), as
  the QML; a tray item's menu rows from `tray_items::menu_rows` over
  `TrayMenuEntry::to_logic`.

## 32. P2: logging

`log::info!` for the QML's `console.log`, `log::warn!` for `console.warn`,
with the QML's texts:

| text | level | file |
|---|---|---|
| `quick settings: dry run, would {what}` | info | qs_tile_def.rs |
| `quick settings: dry run, would scan for networks` / `look for Bluetooth devices` | info | tile_details.rs |
| `quick settings: the tile {key} failed to load: {error}` | warn | tile_registry.rs |
| `quick settings: the hotspot could not {what}: {error}` | warn | hotspot.rs |
| `quick settings: the VPN could not {what}: {error}` | warn | vpn_connections.rs |
| `quick settings: Tailscale could not {what}: {error}`, `quick settings: Tailscale asks for a login at {url}` | warn, info | tailscale_state.rs |
| `quick settings: printing could not {what}: {error}` | warn | printers.rs |
| `quick settings: {command} failed: {error}` | warn | radios.rs (the native path: `quick settings: rfkill block all failed: {error}` with the operation as the QML's command line would read) |
| `quick settings: dry run, would record {audio} audio`, `screen record: saved {path}`, `screen record: {path} was not written`, `screen record: {recorder} quit ({code}): {said}` | info, info, warn, warn | screen_recorder.rs |
| `screen effects: setting the screen shader failed ({code}): {said}` | warn | screen_effects.rs (native: `{code}` is the IPC error's text) |
| `night light: {program} quit ({code})`, `night light: {program}: {stderr}` | warn | night_light.rs (stand-in path); native: `night light: {output}: gamma control failed, using the CTM` (info), `night light: {error}` (warn) |
| `{name}: ended the {program} an earlier shell left running` | info | pid_file.rs |
| `flashlight: {error}` | warn | torch.rs |
| `osd: no backlight to change` | info | osd.rs |
| `power menu: dry run, commands are only logged`, `power menu: dry run, would {describe}` | info | power_menu.rs |

New texts: `agents: {agent} agent is not registered: {error}`,
`notifications: another notification server is running`, `power menu:
{action} failed: {error}`, the adapters' connection failures (`{adapter}:
{error}`), `dialogs: {error}` for a dialog window that cannot be made. No
log line ever contains a secret.

## 33. P2: file mapping

| QML | Rust | owner |
|---|---|---|
| `Modules/Notifications/HeadsUpScreen.qml` … `SwipeRow.qml` (12) | `src/notifications/<snake>.rs` | p2-notifications |
| `Modules/Notifications/silhouette.frag` | `crates/hyper-shell/shaders/silhouette.frag` (unchanged), `shaders::SILHOUETTE_FRAG` | contract |
| `Modules/Shade/Shade.qml`, `ShadeScreen.qml`, `ShadeToolbar.qml`, `NotificationsArea.qml`, `Brightness.qml`, `MediaCard.qml`, `OptionalLoader.qml`, `TrayButtons.qml`, `ShadeControl.qml` (P1) | `src/shade/<snake>.rs` | p2-shade |
| `Modules/Shade/QuickSettingsContent.qml`, `QuickSettingsModel.qml`, `QsTile.qml`, `QsTileGrid.qml`, `QsPager.qml`, `QsPageDots.qml`, `QsSlider.qml`, `QsEditPanel.qml`, `QsEditState.qml`, `QsEditStrip.qml`, `QsLibraryEntry.qml`, `TileDetails.qml` | `src/shade/<snake>.rs` | p2-quick-settings |
| `Modules/Shade/Tiles/QsDetailsHost.qml`, `QsTileDef.qml`, `TileRegistry.qml` | `src/shade/tiles/<snake>.rs` | p2-quick-settings |
| `Modules/Shade/Tiles/{Internet,Wifi,Hotspot,Vpn,Bluetooth,Airplane,Tailscale}Tile.qml`, `{Hotspot,Vpn,Tailscale}Details.qml` | `src/shade/tiles/<snake>.rs` | p2-tiles-network |
| `Modules/Shade/Tiles/{NightLight,ColorCorrection,ColorInversion,ExtraDim,DarkTheme,Rotation,Flashlight,KeepAwake,BatterySaver,Dnd}Tile.qml`, `{NightLight,ColorCorrection,KeepAwake}Details.qml` | `src/shade/tiles/<snake>.rs` | p2-tiles-display |
| `Modules/Shade/Tiles/{AudioOutput,AudioInput,MicAccess,ColorPicker,Screenshot,ScreenRecord,Printers,DiskUsage}Tile.qml`, `AudioDeviceDetails.qml`, `{ColorPicker,Screenshot,ScreenRecord,Printers,DiskUsage}Details.qml` | `src/shade/tiles/<snake>.rs` | p2-tiles-tools |
| `Modules/Shade/Tiles/TileCatalog.js` | P0 (`logic::shade::tiles::tile_catalog`); `tiles::constructor` maps its files | contract |
| `Modules/Panel/PanelTray.qml` | `src/panel/panel_tray.rs` | p2-osd-power-tray-dialogs |
| `Modules/Panel/Panel.qml` (P1; the tray and icons) | `src/panel/panel.rs` | p2-osd-power-tray-dialogs |
| `Modules/Osd/Osd.qml`, `OsdScreen.qml`, `OsdPill.qml`, `Backlight.qml` | `src/osd/<snake>.rs` | p2-osd-power-tray-dialogs |
| `Modules/PowerMenu/PowerMenu.qml`, `PowerMenuScreen.qml`, `PowerMenuButton.qml` | `src/power_menu/<snake>.rs` | p2-osd-power-tray-dialogs |
| (new) the dialogs | `src/dialogs/*.rs` | p2-osd-power-tray-dialogs |
| `Core/NmConnections.qml`, `Hotspot.qml`, `VpnConnections.qml`, `Radios.qml`, `TailscaleState.qml`, `PidFile.qml` | `src/core/<snake>.rs` | p2-core |
| `Core/NightLight.qml`, `ScreenEffects.qml`, `KeepAwake.qml`, `Torch.qml`, `AutoRotate.qml` | `src/core/<snake>.rs` | p2-tiles-display |
| `Core/ScreenRecorder.qml`, `Printers.qml`, `DiskUsage.qml` | `src/core/<snake>.rs` | p2-tiles-tools |
| Quickshell services (Networking, Pipewire, Bluetooth, Mpris, NotificationServer, SystemTray, PowerProfiles, brightnessctl) and the agents | `src/services/*.rs` | p2-core |

## 34. P2: tests

Section 17's rules apply (unit tests in `#[cfg(test)] mod tests`, fixtures
under `crates/hyper-shell/tests/fixtures/`, headless items with
`hypertk::testing::HeadlessWindow` on `ShellContext::headless`, rig tests
`#[ignore]` in the owner's `tests/rig_*.rs`, run as `cargo test --offline
--locked -p hyper-shell -- --ignored --test-threads=1` after `cargo build -p
hyper-shell -p hyper-settings`, with `HYPERTK_RIG_HYPERCTL` set, and
`HYPERTK_RIG_DCONF_SERVICE` for the GTK bridge's rigs: each test starts its own rig, section 17). Expected values from the QML's code and constants,
hyper-shell-logic, the interface descriptions, AOSP, observed Qt behaviour,
never from running the code under test. The rig's fixtures: private session
and system buses (the shell's `DBUS_SYSTEM_BUS_ADDRESS` = a private daemon),
`notify-send` on the rig's session bus, a private PipeWire (below), fake
D-Bus services and fixture programs (`nmcli`, `rfkill`, `tailscale`,
`lpstat`, `wf-recorder`, `hyper-screenshot` stand-ins) on the shell's `PATH`
or named by the stand-in variables, fixture trees for the backlight and LEDs
under `CARGO_TARGET_TMPDIR`. Never the user's session, buses, PipeWire,
NetworkManager, BlueZ, polkit or logind; never the real helper.

**Private PipeWire** (p2-core's `tests/p2_core_support/pipewire.rs` and
the adapter's unit tests; p2-osd-power-tray-dialogs keeps its own copy of
the start code in its support directory, since files are not shared): the
installed `pipewire` binary started exactly as HyperTK's
`docs/api/hypertk-pipewire.md` section 7 says, with that section's
configuration (verified against PipeWire 1.6.12: `module-access` with both
sockets `unrestricted`, or clients wait for permissions; the adapter's
`adapter.auto-port-config`; the `default` metadata object; the nodes
`test-sink` (`Audio/Sink`, "Test Sink"), `test-source` (`Audio/Source`,
"Test Source") and, where a test needs a recorder, `test-recorder`), no
device monitors, no session manager; `XDG_RUNTIME_DIR` and
`PIPEWIRE_RUNTIME_DIR` a `ShortTempDir`, `PIPEWIRE_CONFIG_DIR` under
`CARGO_TARGET_TMPDIR`, `env_clear`; the test sets the `default` metadata
(`default.audio.sink`/`source`) itself (hypertk-pipewire or `pw-metadata`
with `PIPEWIRE_REMOTE`); stopped by its PID. The code under test gets
`PIPEWIRE_REMOTE=<dir>/pipewire-0` (an absolute path: hypertk-pipewire then
tries only that socket, never `/run/pipewire`). Without `pipewire` in
`PATH` such a test prints "skipped" and passes, as HyperTK's do. Expected
volumes and metadata values come from `pw-dump`/`pw-metadata` of the same
daemon and hypertk-pipewire's cubic rule (its contract), never from the
adapter.

**The rig's buses.** `tests/common`'s `spawn_command` gives the shell
`DBUS_SYSTEM_BUS_ADDRESS` = the rig's private session bus: the fake
system services of a rig test (NetworkManager, BlueZ, polkit Authority,
logind, power-profiles-daemon) own their names on that bus
(`DBUS_SESSION_BUS_ADDRESS` of the test process). A rig test that wants
PipeWire passes `PIPEWIRE_REMOTE` of its private daemon in `extra_env`;
without it the shell's `Audio` finds no socket (the rig's runtime directory
has none) and stays unavailable.

**The fake polkit helper** (p2-core's `examples/fake_polkit_helper.rs`, a
Cargo example: `cargo test` builds every example of the package, and
tests find it at `<CARGO_TARGET_TMPDIR>/../debug/examples/fake_polkit_helper`
(`env!("CARGO_TARGET_TMPDIR")` is `<target>/tmp`; `debug` is `cargo
test`'s profile; with the system toolchain's build-directory layout test
binaries are not in `debug/deps/`, so their own path does not lead there);
a missing file fails the test with that path): speaks the helper protocol as hypertk-svc-polkit's
contract (section 3 and its fake helper) restates it: exactly one argument
(the user name), the cookie line first on stdin, then `PAM_TEXT_INFO
Welcome`, `PAM_PROMPT_ECHO_OFF Password: `, reads one line, `SUCCESS` when
it is `right-password`, else `PAM_ERROR_MSG Authentication failure` and
`FAILURE`; it never writes the answer anywhere. Tests name it with
`HYPER_SHELL_POLKIT_HELPER` (so `helper_socket` is `None` and polkit's real
helper and socket are never used); every test that serves a fake Authority
sets that variable. Expected events and texts come from that protocol and
section 30.

**p2-core**
- adapters against fakes on `testing::PrivateBus` (NetworkManager, BlueZ,
  power-profiles-daemon, logind, polkit Authority, written from the interface
  descriptions; zbus blocking servers on threads): `Network` devices,
  networks (grouped SSIDs, strongest AP, `known`, `connected`), Wi-Fi on/off
  writes `WirelessEnabled`, scans while enabled, connect/psk/disconnect reach
  the fake with the right calls (and the PSK only in the settings call);
  `Bluetooth` adapter and devices, enabled/discovering, connect/pair;
  `Mpris`, `Notifications` (Notify → `arrived`, replace keeps the source,
  close reasons), `SystemTray` (an item registered by a fake, its menu);
  `Power` (profile read/write, `PowerOff` etc. called on the fake logind,
  interactive true); `Backlight` on a fixture tree (level, write, a change
  of the file followed); `Audio` against the private PipeWire (default sink,
  volume and mute both ways, `set_default_sink` writes the metadata);
  `Agents`: registration with the fake Authority, NetworkManager AgentManager
  and BlueZ AgentManager, a `BeginAuthentication` from the fake becomes a
  `PolkitRequest` whose prompt comes from the fake helper (a test binary
  speaking the helper protocol, `HYPER_SHELL_POLKIT_HELPER`), a wrong then a
  right answer (error then `Authenticated`), cancel both ways; `GetSecrets`
  → `SecretsRequest` → answer with the fields, `CancelGetSecrets`; each
  pairing method → `PairingRequest` → its reply, BlueZ's `Cancel`.
- `nm_connections`, `hotspot`, `vpn_connections` against the fake
  NetworkManager (profiles listed as `nmcli_output::Connection`s equal to
  what the QML's nmcli listing of the same profiles gives: the P0 tests'
  data), and on the nmcli fallback with a fixture `nmcli` (the QML's
  commands, the passphrase on stdin); the VPN toggle rules (DMS's), the
  hotspot's default name and passphrase rules, restart on reconfigure.
- `radios` on a fake `/dev/rfkill` (`Rfkill::from_fd` over a socketpair)
  and on the fixture `rfkill`; `tailscale_state` with a fixture `tailscale`
  (status JSON from P0's tests, login URL heard once); `pid_file` with a
  fixture program (an earlier pid file ended, its `extra` given back, the
  file written and removed).
- `context`: `DevHooks` (done), the accessors make each singleton once;
  `ipc` and P3's requests as applied.
- `tests/rig_p2_core.rs`: the shell with the default modules starts in the
  rig and logs the three agents' registration failures (no polkit,
  NetworkManager or BlueZ on the rig's bus; the texts of section 30) and
  keeps running;
  `hyper-shell ipc show` lists `shell`, `frame`, `notifications`, `shade`,
  P3's targets, `osd` in that order with section 28's signatures.

**p2-notifications**
- store (headless adapter, fixture desktop entries): newest first, groups
  and sections (`notification_model`'s tests' data), unread counts and
  `markAllSeen` when the shade opens, re-alert after 10 s only, transient
  entries expired after 30 s, the per-app limit (50), dismiss/expire/
  dismissGroup reach the sources (`recorded`), `invokeDefault` with and
  without a default action (the window activated: headless toplevels).
- heads-up manager: `offer` rules (`heads_up`'s tests), the queue and
  hand-off timing (500/1000 ms), hover holds, swipe up snoozes the app for
  60 s, DND and the shade on the same screen clear the pop-ups, lock clears;
  the `notifications` IPC through `IpcServer::bind_at` (`count`, `dnd`,
  `toggleDnd`, `clear`).
- items (headless window): `NotificationIcons` fit and overflow dot
  (`maxWidth` 0, 50, 100 at icon 16), `SwipeRow` dismiss by distance and by
  velocity (`swipe`'s thresholds), collapse, swipe up only with
  `swipeUpEnabled`; `NotificationCard` texts (age "now", "5m", …), actions
  shown only expanded or heads-up, `openMenu` asks `request_item_menu` with
  host "shade"/"headsUp" and Open/Dismiss/Dismiss all; `NotificationList`
  rows (`buildRows`), "Clear all", "No notifications".
- `tests/rig_notifications.rs`: `notify-send -a RigApp "Title" "Body"` on the
  rig's session bus → a `hyper-shell:notifications` layer on the focused
  output, the card at `heads_up::layout`'s rectangle, gone after 5 s; a
  critical one stays; with the shade open (`ipc shade open notifications`) it
  is in the list; a swipe with `hypertk-pointer` (a touch-like drag is not
  available: a mouse drag past `FAR_FRACTION`) dismisses it (count 0);
  `ipc notifications count` and `toggleDnd` (no pop-up with DND on).
- As built (p2-notifications): the rig cannot swipe: SwipeRow.qml's
  `DragHandler` takes only touch screens and styluses (a mouse dismisses with
  the button that shows while the pointer rests on the row), and
  `hypertk-pointer` is a mouse; so the rig test rests the pointer on the
  critical pop-up and clicks its dismiss button (count 0, and the sender gets
  `NotificationClosed(id, 2)`, read with `dbus-monitor`), and the swipes are
  tested headless with synthetic touch events (distance, fling, spring back,
  swipe up). Opening the shade on the pop-up's output (`ipc shade openOn`)
  is checked by the pop-up going and the count staying (the list's place in
  the shade is p2-shade's layout); the list's rows are tested headless. The
  rig test also checks an action (`notify-send -A reply=Reply`: the button
  found by its outline's pixels, clicked, `reply` printed by the sender), the
  app icon and the picture by pixels (`-n` and the `image-path` hint), a
  replacement under the id (`-r`, count 1), low urgency (kept, no pop-up)
  and a transient one (a pop-up, not kept). The hand-off's 500 ms
  (`HANDOFF_HIGHER_MS`) cannot occur: the only priorities are 1 and 2, and
  a critical one (2) takes the place at once; the tests check 1000 ms (with
  the 2000 ms minimum) and 0 ms. `Date.now()` of the store, the pop-ups and
  the swipe's speed is `notification_store::clock()`, which unit tests set
  (a virtual clock), so the 10 s, 30 s, 60 s and hand-off rules are tested
  without waiting.

**p2-shade**
- `ShadeScreen` (headless): expansion for a drag (`expansionForDrag`), the
  settle rules (`settlesOpen`), the surface alpha published to
  `ShadeControl`, `holdRaise` while shown, single vs split by size, the work
  area margins, Escape's order, the `EditHost` answers on a fixed layout.
- `Brightness` (headless `Backlight`: throttle 50 ms, 1 % minimum, refresh on
  open), `MediaCard` (playing first, art, position timer calls
  `update_position`), `TrayButtons` (split, press actions per button,
  overflow list), `ShadeToolbar::format_date` (English names, both patterns,
  hand-computed dates), the `shade` IPC (every function's answer, the dev
  gate).
- `tests/rig_shade.rs`: the shade pulled down with `hypertk-pointer` from the
  panel (press in the panel, move down by more than the span, release) maps
  `hyper-shell:shade` with exclusive keyboard and `ipc shade status` says
  `<output> notifications -`; `ipc shade open quickSettings` shows all tiles;
  `ipc shade pages`/`page 2`; a click on the Bluetooth tile's body opens its
  details (`status` ends in `bluetooth`); Escape closes the details, then the
  shade; `ipc shade layout` gives `single`/`split` per the rig's outputs
  (`shade_layout::mode` of their dp sizes).
- As built (p2-shade): the pull is played through the dev IPC (`dragBegin`,
  `dragMove`, `dragEnd`): the QML takes a pull of the shade from a finger or
  a pen only and `hypertk-pointer` is a mouse; a click on the panel opens
  the shade (`<output> notifications -`). Quick settings are
  `quick_settings_pages_and_the_bluetooth_details`: the rig has no
  bluetoothd, so the test owns `org.bluez` on the rig's bus with the fake of
  `tests/tiles_network_support/fake_service.rs` (a powered adapter and a
  connected device), which offers the Bluetooth tile. "Shows all tiles" is
  `qsLayout`'s `shown` = `tile_catalog::DEFAULT_ORDER`'s tiles that `qsTiles`
  offers, each found on a page by the edit mode's `editTap`. A second page
  needs more tiles than the rig's default layout has, so the library's tiles
  are added and every tile is made large first (dev IPC). The click on the
  Bluetooth tile's body, Escape (details) and Escape (shade) follow, as
  planned. `tests/rig_quick_settings.rs` also opens details by a click, on
  the Internet tile (`wifi`), and closes them with `ipc shade details ""`.

**p2-quick-settings**
- `QsTileDef` (activate gating, dry run log, `run`), `TileRegistry` (every
  catalogue tile made, `set_watched`), `QuickSettingsModel` (layout saved or
  default, shown entries without unavailable tiles, `saveTiles` keeps hidden
  entries in place — `tile_catalog`'s tests' data —, `detailsName`,
  `watchedKeys` with the shade open, details and editing), `QsEditState`
  (add/remove/move/resize/keyboard moves write `quick-settings`; drags with a
  fake `EditHost`; the press router: tap selects, long press 375 ms lifts,
  mouse past the slop lifts; reset needs two presses within 3 s; done on
  shade close, panel collapse, lock), `QsPager` (pages from
  `qs_pages::paginate`, swipe settle targets, wheel and touchpad paging),
  `QsTileGrid` placement and hit tests, `QsSlider` value at x, `TileDetails`
  (sorting, status texts, the password field hands a `Secret` to
  `connect_network_with_psk` and clears; scans only while shown; dry run).
- `tests/rig_quick_settings.rs`: the edit mode through the dev IPC
  (`edit on`, `editTap` on a tile, `editKey shift+right`, `qsLayout`
  reflects the move, `editAdd`, `editRemove`, `editReset` twice); a tile's
  details opened by a click (`hypertk-pointer`) on a large tile's body.

**p2-tiles-network / -display / -tools** (each its tiles and Core files)
- every tile's label, secondary, icon, active, available, shown for the
  states of its backend (headless adapters and singletons), the toggle's
  effect (`recorded` of the adapter, or the stand-in program's log), the dry
  run (only logged), `standIn` from the variables; details views' rows and
  actions through `run`.
- display Core: `night_light` (normalised settings, schedule window, gamma
  ramps sent to the fake host's `set_gamma` (HyperTK's fake host), at night and
  6500 K by day, 300 ms debounce, the stand-in path's command line =
  `night_light::sunset_command`), `screen_effects` (the colour matrix of `ctm_plan`,
  `screen_shader::linear_matrix`, for the sRGB outputs, sent to the fake host's
  `set_ctm`; no `eval`, which HyperWM does not have: inversion and
  negative-component corrections are reported unavailable; nothing applied at
  start without effects), `keep_awake` (timed end, no surface; one `inhibit_idle`
  while on), `torch` (fixture LED trees as svc-hardware's tests build them),
  `auto_rotate` (fixture rotation files, `hyperde rotation on|off` through a
  fixture program).
- tools Core: `screen_recorder` (countdown 3-2-1, the shade closed, 550 ms,
  the command line of `recording::command` with a fixture recorder; SIGINT
  stop; saved/not written; dry run without audio), `printers` (fixture
  `lpstat` output from P0's tests; actions' commands), `disk_usage`
  (`mounts_of` with a fixture mount table and fixed `FsStats`: df's numbers
  for the same values, computed by hand; pseudo filesystems left out).
- rig (`tests/rig_tiles_*.rs`): the shade open on quick settings, each
  shown tile's state in `ipc shade qsTiles` equals the backend's fixture
  state; a tap (dev `editTap` is edit-only: use `hypertk-pointer`) on Dark
  theme flips `dark_mode` (read from the rig's `hyper-shell.lua`); with
  `HYPER_SHELL_NMCLI`/`_RFKILL`/`_TAILSCALE` fixture programs the network
  tiles show and toggle; Night Light in the rig: the tile is active and the
  log shows which path section 25 took on the nested outputs (gamma, or
  `night light: {output}: gamma control failed, using the CTM`); which one
  HyperWM nested in labwc allows is observed in the rig (`hyperctl` and the
  log), not assumed.

**p2-osd-power-tray-dialogs**
- `Osd` (headless `Audio` and `Backlight`): no pill at start-up, a volume or
  mute change shows it on the focused screen for 3 s (`osd_model::observe`),
  not while the shade is in sight, steps of 5 % from the requested volume
  within 400 ms, mute toggles; brightness steps keep the 1 % minimum; the
  `osd` IPC; `OsdScreen` placement (`osd_model::placement`), `OsdPill` level
  at y.
- `PowerMenu`: grid and sizes from `power_menu_model`, the two-tap confirm
  within 3 s, keys around the grid, `run` calls `Power::run`/the dispatch/
  `lock_requested`, suspend waits for the lock (700 ms) or 3 s, the dry run
  logs `power menu: dry run, would run loginctl poweroff`.
- `PanelTray` (headless `SystemTray`): passive items hidden, split and "+N";
  `panel.rs`: the icons and the tray placed and bound as section 26 says
  (the P1 panel tests keep passing).
- dialogs (headless `Agents`, emitted requests; expected texts, sizes and
  orders from section 30 and UninstallDialog.qml, the dialogs having no QML
  counterpart): one per kind, queueing,
  withdrawal, lock waiting; each kind's texts, fields, buttons and default
  button; Enter/Escape/scrim; the field hands a `Secret` (the request's
  `recorded` says `respond`, never the value; a made-up password appears in
  no log line); `state_json` never contains a field's text.
- `tests/rig_osd_power_tray.rs`: a volume change on the test's own private
  PipeWire (above; the shell started with its `PIPEWIRE_REMOTE`; `pw-cli`/the
  test's own client setting the sink's volume, or `ipc osd volumeUp`) maps `hyper-shell:osd` on the focused output at
  `osd_model::placement`'s rectangle, gone after 3 s; with
  `HYPER_SHELL_BACKLIGHT_DIR` a fixture tree whose `actual_brightness` the
  test changes shows the brightness pill; `ipc shell power` maps
  `hyper-shell:power-menu` with exclusive keyboard, a click on Lock (with
  `HYPER_SHELL_DEV_DRYRUN=1`) closes it and logs; a fake tray item
  registered on the rig's session bus shows its icon in the panel.
- `tests/rig_dialogs.rs`: with fake Authority, NetworkManager and BlueZ on
  the rig's bus that the shell uses as its system bus (`tests/dialogs_support/`,
  written from the same interface descriptions as the HyperTK fakes), the
  fake helper (`HYPER_SHELL_POLKIT_HELPER` = p2-core's example) and
  `XDG_SESSION_ID` in `extra_env` (the rig has no logind; hypertk-svc-polkit
  takes the session from that variable first): a `BeginAuthentication` opens
  `hyper-shell:dialog` with exclusive keyboard on the focused output; the
  password typed with `hypertk-keyboard` and Enter reaches the fake helper,
  which reports success; the fake authority gets the reply; a wrong one first
  shows the error; `GetSecrets` for a Wi-Fi profile opens the secrets dialog,
  the typed passphrase comes back in the reply's `802-11-wireless-security`
  `psk`; a `RequestConfirmation` opens the pairing dialog with the passkey,
  "Pair" (clicked with `hypertk-pointer` at `dialogs state`'s button
  rectangle) answers it; each cancel path (Escape, the service's cancel).

**Per file** (U unit, H headless items, R rig; the owner's lists above give
the cases; every file has at least these):

| file | tests |
|---|---|
| services/network.rs, audio.rs, bluetooth.rs, mpris.rs, notifications.rs, tray.rs, power.rs, backlight.rs, agents.rs | U against fakes (private buses, private PipeWire, fixture trees, fake helper); headless `recorded()` lines |
| services/clock.rs | U `local_date` (done by the contract) |
| core/nm_connections.rs, hotspot.rs, vpn_connections.rs | U fake NetworkManager and fixture `nmcli` |
| core/radios.rs, tailscale_state.rs, pid_file.rs | U fake rfkill fd / fixture programs |
| core/night_light.rs, screen_effects.rs, keep_awake.rs, torch.rs, auto_rotate.rs | U fake gamma/CTM, headless HyperWM adapter, fixture trees and files |
| core/screen_recorder.rs, printers.rs, disk_usage.rs | U fixture programs, `mounts_of` |
| notifications/notification_store.rs, notification_entry.rs, notification_group.rs | U (headless adapter, fixture desktop entries) |
| notifications/notifications.rs | U manager rules, IPC through `bind_at`; R heads-up |
| notifications/heads_up_screen.rs | H card place, input region with and without the menu; R |
| notifications/notification_card.rs, notification_group_header.rs, swipe_row.rs, rounded_image.rs | H texts, swipes, menu request; `aspect` of a fixture PNG |
| notifications/notification_icons.rs, notification_list.rs, notification_menu.rs | H fit/overflow, rows, Clear all; U `actions_for` |
| shade/shade.rs | U IPC answers and dev gate; R |
| shade/shade_screen.rs | H expansion, settle, surface, Escape, `EditHost`; R pull |
| shade/shade_toolbar.rs, tray_buttons.rs, media_card.rs, brightness.rs, notifications_area.rs, optional_loader.rs | U `format_date`, split and press actions, throttle; H layout |
| shade/quick_settings_model.rs, qs_edit_state.rs | U layout, save, watched keys; edit operations and press router |
| shade/quick_settings_content.rs, qs_pager.rs, qs_tile_grid.rs, qs_tile.rs, qs_page_dots.rs, qs_slider.rs | H pages, rows from room, hits, tile colours and radii, dots geometry, slider value |
| shade/qs_edit_panel.rs, qs_edit_strip.rs, qs_library_entry.rs | H library groups sorted by label, trash hit, lifted entry |
| shade/tile_details.rs, tiles/qs_details_host.rs, tiles/qs_tile_def.rs, tiles/tile_registry.rs | U run/dry run, registry; H details host title row and switch; password `Secret` |
| shade/tiles/*_tile.rs | U each tile's state table and toggle; R `qsTiles` |
| shade/tiles/*_details.rs | H rows and actions through `run` |
| osd/osd.rs, osd_screen.rs, osd_pill.rs, backlight.rs | U observe/steps/IPC; H placement, level at y; R |
| power_menu/power_menu.rs, power_menu_screen.rs, power_menu_button.rs | U run, confirm, keys; H grid; R |
| panel/panel_tray.rs, panel/panel.rs | H tray split and "+N", the icons' and tray's bindings; R fake tray item |
| dialogs/dialogs.rs, dialog_window.rs, dialog_card.rs, password_field.rs, polkit_dialog.rs, secrets_dialog.rs, pairing_dialog.rs | U queueing and `state_json`; H texts, buttons, keys, `take`; R each kind answered |

## 35. P2: done

A P2 builder is done when section 18 holds for its files (no `todo!()`,
the stub's `#![allow(unused_variables, dead_code)]` removed, build, tests,
clippy `-D warnings`, the glibc check, `cargo check --offline --workspace
--all-targets`, its rig tests in the rig, `cargo xtask license-check` and
`check-glibc`), and its result lists what passes with numbers, every native
path and stand-in it implemented, every refinement of an own-only public
item (section 22) and every contract issue. p2-core is done when, in
addition, every adapter has its backend in `ShellContext::new`, the four
modules and P3's are wired, `Dialogs` is made and closed, and P3's requests
are applied (listed). The last builder to finish runs clippy `-D warnings`
on the whole crate.

## 36. Home: HyperWM's home

Home belongs to HyperWM (`../hyperwm/docs/HOME.md`, the owner's decision of
2026-12-28): going home puts the windows under the desktop and the desktop is
never raised over them. The shell has no home driver; it asks HyperWM's own
`home` dispatcher and follows HyperWM's state (docs/SHELL-P7.md sections 3 and
5).

- **Going home** on an output (`shell toggleHome`, which HyperDE binds to a
  lone Super; `shell home show|toggle`; the dock's home button; the overview's
  swipe home and HyperWM's own navigation, which end in HyperWM's home):
  the shell sends `Host::dispatch("home", "show OUTPUT")` (or `"toggle"`) by
  output name, idempotently. HyperWM keeps every window where it is, with
  `visible: false` and `acceptsInput: false`, so nothing moves between
  workspaces and nothing can be stranded. The desktop (the wallpaper with its
  icons, `hyper-shell:wallpaper` and `hyper-shell:desktop`) stays on the Desktop
  layer and the frame in the Panel layer; the desktop takes the keyboard
  (exclusive for a moment, then on demand) at `Entered` and lets it go at
  `Leaving`.
- **Leaving home** (`shell home hide`, the dock's open rules): `home hide
  OUTPUT`. HyperWM brings the windows back and restores the focus. Windows
  keep their fullscreen mode throughout.
- **Home ends on its own** when HyperWM ends it (a window activated, an
  overview launch, a navigation outcome): the shell learns it from
  `Event::Home` (`Entering`, `Entered`, `Leaving`, `Left`) and from
  `OutputInfo::home` and sets `ShellState.home_screens` and `home_entered`
  from them. It keeps no copy that can disagree and has no activation gate.
- **Per output.** Home is HyperWM's state of each output; two outputs can be
  home independently. The lock screen and the screensaver are unaffected.
- **Restart.** When the shell restarts in process (a panic, or a second start
  of the factory), it re-reads `OutputInfo::home` of every output: an output
  that is home behaves as after `Entered`.
- **Animations.** The motion is HyperWM's own.
- **Code.** `embedded/events.rs` (the `Event::Home` handling),
  `ShellState::{go_home, leave_home, toggle_home}` (the dispatcher calls
  through `embedded/host_calls.rs`). `ShellState.desktop_raised` is only the reveal
  over a fullscreen window (section 8). The shell's own home driver
  (`core/home_windows.rs`, hyper-shell-logic's `core::home_windows`, the
  special workspace `special:hyper-shell-home`, the state file in the runtime
  directory, `release_home` and the activation gate of the toplevels) is removed.
- **Tests.** Unit: the `Event::Home` and `OutputInfo::home` handling in
  `embedded/events.rs`, `ShellState`'s `home_screens` and `home_entered`. Rig:
  `tests/rig_home_windows.rs` (windows stay in place with `visible: false` and
  `acceptsInput: false` while the desktop and the frame keep their layers and
  the desktop shows; focus is off the hidden windows; another output's windows
  stay visible; a restart of the shell through the contract re-reads
  `OutputInfo::home`; with a fullscreen window on the output HyperWM blocks
  input to the windows below it, so those are `visible: false` and
  `acceptsInput: false` before and after home, and after `home hide` every
  window is back as before, the fullscreen one shown and fullscreen), the dock's activation in `tests/rig_wallpaper_dock.rs`,
  and `rig_raise` (for the reveal), `rig_frame_panel`, `rig_app_drawer` and
  `rig_shell`.
- **Known limits.** While an output is home, HyperWM's overview shows what
  HyperWM shows for home (its own). Touch gestures into and out of home cannot
  be driven in the rig (docs/SHELL-P7.md section 12.2).
