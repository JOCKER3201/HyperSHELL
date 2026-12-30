# hyper-shell: the port map from QML to Rust

hyper-shell (QML/JS on dux-qt-runtime, Apache-2.0) is ported 1:1 to Rust on
HyperTK (HyperTK's `docs/ARCHITECTURE.md`): the
same modules, the same behaviour, the same layout rules and constants, the same
tests. This document maps every QML, JS and GLSL file to its Rust counterpart,
gives the sizes and tests, and fixes the order of the port.

Source state: hyper-shell as of commit `3166ce8` and the change after it (the
home screen over the windows). A module whose QML changes before its turn is
re-read at its turn.

## 1. Sizes

| part | files | lines |
|---|---:|---:|
| QML outside the tests | 176 | 31,006 |
| JS (logic, `.pragma library`) | 61 | 8,787 |
| GLSL fragment shaders | 3 | 159 |
| QtTest files (`tests/qml`) | 56 | 7,059 |
| shell scripts and the launcher template (`tools/`) | 5 | 298 |

The tests are 632 test functions in 56 files (qmltestrunner reports 744: it
adds `initTestCase` and `cleanupTestCase` for each file). **Every test file
tests JS modules only**, so all 632 tests move with the logic, before any UI
exists (phase P0).

New in the Rust shell: the wallpaper and screensaver videos with all of
mpvbackground's behaviour (phase P5), and HyperDE's settings (`hyper-settings`,
`docs/SETTINGS.md`), an application of its own that the shell opens or raises.

## 2. The Rust workspace

A cargo workspace, Apache-2.0, version 0.0.1:

| path | contents |
|---|---|
| `crates/hyper-shell-logic` | the JS modules, 1:1, as plain Rust with their tests; no HyperTK dependency |
| `crates/hyper-shell` | the shell: the QML modules on HyperTK, as a library and the one binary `hyper-shell`, which is HyperWM with the shell inside (P7, `docs/SHELL-P7.md` section 4): it runs on HyperTK's embedded backend, and is the only crate that links `hyperwm-compositor` |
| `crates/hyper-shell/shaders` | the GLSL shaders, unchanged |
| `crates/hyper-settings` | HyperDE's settings application (`docs/SETTINGS.md`): the `hyper-settings` binary is the application itself (its own window and services, a Wayland client of HyperWM); the shell opens or raises it through its IPC target `settings` (`crates/hyper-shell/src/settings_app.rs`) and the quick settings' Settings button. The crate's library gives the shell the dispatcher list, the session's housekeeping and the colour helpers of the GTK bridge. No QML counterpart: the look is DankMaterialShell's settings (MIT, origin headers in each ported file) |
| `crates/hyper-dialog`, `crates/hyper-screenshot` | the shell's dialog and screenshot programs |
| `data/` | the packaged defaults of `hyper-shell.lua` (`data/defaults/`), the PAM service file, the desktop entry, the fonts with their licenses |
| `xtask` | `license-check`, `check-glibc`, `rig` (the nested test compositor, replacing `tools/nested.sh`), `dist` |

Naming: a file keeps its name in snake case and its directory, without
`Modules/` and `js/`: `Core/js/homeGrid.js` → `hyper-shell-logic/src/core/home_grid.rs`,
`Modules/Recents/RecentsWindow.qml` → `hyper-shell/src/recents/recents_window.rs`.
A QtTest function `test_foo_bar` in `tst_x.qml` becomes `#[test] fn foo_bar()`
in the module it tests (a `#[cfg(test)] mod tests`, or `tests/x.rs` when it
tests several modules together), with the same data and the same expectations.

## 3. Translation rules

JS (`.pragma library`) to Rust:

| JS | Rust |
|---|---|
| a `.js` file | a module; `.import "x.js" as X` → `use super::x;` |
| `var CONST = 600;` (upper case) | `pub const CONST: f64 = 600.0;` (or the integer type the values need); the source comment stays |
| `var DOCK = { "thickness": 56, ... };` | a `pub const` of a struct with named fields |
| a function | a `pub fn` with typed parameters; names in snake case |
| objects passed as plain data (models, settings values) | structs or enums with `serde` derives where they are stored |
| functions that return a new model and never change their argument | the same: take `&Model`, return `Model` |
| `undefined`/`null` checks | `Option` |
| JS number semantics where they matter (`Math.round` of .5, `%` of negatives, `parseInt` prefixes) | written out to match, with a test |

QML to HyperTK (names follow HyperTK's toolkit API; batch 2 of HyperTK fixes
them in its API contract, and this table follows):

| QML | HyperTK |
|---|---|
| `property real x: expr` | `Prop<f64>` bound to a closure; the binding tracks what it reads |
| `readonly property var x: expr` | `Memo` |
| `property alias a: b.c` | expose `b.c`'s `Prop` |
| `onXChanged: ...` | `x.on_change(...)` |
| `signal done(int n)` | `Signal<i32>` |
| `Connections { target: t; function onX() {} }` | `t.x.on_change(...)` held by the owner |
| `Behavior on x { NumberAnimation { duration: 200; easing.type: Easing.OutCubic } }` | `x.behavior(Anim::duration_ms(200).easing(Easing::OutCubic))` |
| `NumberAnimation`, `SequentialAnimation`, `ParallelAnimation` | `hypertk-anim` animators |
| `SpringAnimation` | the Android spring of `hypertk-anim` (the shell's own `Spring.qml`/`motion.js` already are) |
| `Timer { interval; repeat; onTriggered }` | `Timer` |
| `Item`, `Rectangle`, `Text`, `Image`, `ShaderEffect`, `MultiEffect`, `ClippingRectangle`, `RectangularShadow`, `TextInput`, `Flickable`, `ListView`, `GridView`, `Repeater`, `Loader`, `Row`, `Column` | the HyperTK elements of the same names |
| `anchors.*`, `x`, `y`, `width`, `height`, `z`, `visible`, `enabled`, `opacity`, `clip`, `scale`, `rotation`, `transformOrigin` | the same item properties |
| `TapHandler`, `DragHandler`, `HoverHandler`, `WheelHandler`, `PointHandler`, `MouseArea` | HyperTK handlers; `acceptedDevices` maps to device classes, which tell a wheel from a touchpad |
| `PanelWindow` with `WlrLayershell.*` | `LayerWindow` (layer, anchors, exclusive zone, margins, keyboard interactivity, namespace, input region) |
| `WlSessionLock`, `WlSessionLockSurface` | `LockWindow` |
| `Variants { model: Quickshell.screens }` | per-screen instantiation over HyperTK's screens |
| `LazyLoader`, `Loader { active }` | `Loader` |
| `Singleton` | a struct reached through the shell's context, created once |
| `ShellScreen` | HyperTK's screen |
| `Process`, `StdioCollector`, `SplitParser`, `Quickshell.execDetached` | `hypertk-svc-desktop` processes; the command lines the QML runs stay until a native service replaces them (below) |
| `FileView` + `JsonAdapter` (`Settings`) | `hyper-shell.lua` and the shell's state file, through hypertk-luaconf (section 5) |
| `IpcHandler { target; function f() }` | HyperTK IPC registration; `qs ipc call T F` → `hyper-shell ipc T F` |
| `Hyprland.*` (dispatch, monitors, workspaces, toplevels, events) | inside HyperWM: `hypertk_svc_embed::Compositor` (docs/SHELL-P7.md sections 7.1 and 7.2); `hypertk-svc-hyperwm` is the IPC client of hyper-settings, hyper-screenshot and hyper-dialog, as in the original port |
| `ToplevelManager`, `ScreencopyView` | inside HyperWM: the embedded toplevels service (docs/SHELL-P7.md section 7.2); `hypertk-svc-wayland` toplevels and thumbnails are the record of the original port |
| `Pipewire`, `UPower`, `Mpris`, `SystemTray`, `NotificationServer`, `Bluetooth`, `Networking`, `PamContext`, `IdleInhibitor`, `InputMethod`, `VirtualKeyboard`, `AccessibleFocus`, `DesktopEntries`, `Quickshell.iconPath` | the HyperTK services of the same purpose |
| `Qt.resolvedUrl`, `Quickshell.shellDir` | paths under the installed data directory |
| `Quickshell.env("X")` | `std::env::var_os("X")`, read where the QML reads it |
| `console.log`/`warn` | `log::info!`/`warn!` with the same text |

Command line programs that the QML runs get native replacements where a
HyperTK service exists (nmcli → NetworkManager over D-Bus, rfkill →
`/dev/rfkill`, brightnessctl → logind `SetBrightness`, `dbus-send`/`busctl` →
`zbus`, `hyprctl -j` → the embedded services inside HyperWM (HyperWM's IPC socket only for the Wayland clients), `hyprctl eval` of the screen shader →
the embedded `Host::set_ctm` (HyperWM has no runtime screen shader), wlsunset → gamma or CTM control, `dms screenshot`
and `dms color pick` → HyperTK screen capture, `df` → `statvfs`). Programs
without a protocol replacement stay programs: `tailscale`, CUPS's `lpstat`,
`cupsenable`, `cupsdisable`, `cancel` (until an IPP client exists),
`wf-recorder` (until a Vulkan Video encoder exists), `flatpak`. The parsers of
their output (`lpstatOutput.js`, `tailscaleStatus.js`, ...) are ported in P0
regardless; the `nmcli` and `rfkill` parsers stay as the fallback where the
D-Bus service or the device is not there, as today.

## 4. Order

| phase | what | needs from HyperTK | parallel with |
|---|---|---|---|
| P0 | all 61 JS files with their 632 tests (`hyper-shell-logic`), `xtask` license gate and glibc check | nothing | HyperTK batch 1 |
| P1 | the shell's skeleton: `shell.qml`, `ScreenShell.qml`, the Core singletons of layout, settings and theme (the set is decided in `docs/SHELL.md` section 1), `Widgets`, Frame, Panel (without the tray), Wallpaper (image and shader), Dock, Debug | batch 2 (toolkit, windows, screens, xkb, anim, images, icons, colours, HyperWM IPC, applications) | HyperTK batch 3 |
| P2 | Notifications, Shade with quick settings and all tiles and their Core backends, the panel's tray, Osd, PowerMenu | batch 3 (Wayland services, logind, UPower, notifications, tray, MPRIS, hardware), batch 4 (NetworkManager, BlueZ, PipeWire, polkit) | HyperTK batch 4 |
| P3 | AppDrawer, Home (drag and drop, folders), Recents with thumbnails, Navigation | batch 3 (toplevels, thumbnails) | |
| P4 | Lock (PAM, session lock), Keyboard (input method, virtual keyboard, AT-SPI) | batch 6 (PAM, input method) | |
| P5 | the wallpaper and screensaver videos (mpvbackground) | batch 7 (`hypertk-video`) | |
| P6 | parity in the rig against the QML original: the same scenes on the same outputs, screenshots side by side; IPC and the dev hooks (done; the comparison tooling is removed, its decisions are in `docs/SHELL.md` section 19) | everything | |
| P7 | the shell inside HyperWM (built in fleet 4, `docs/SHELL-P7.md`, and made the only shell in fleet 5): the `hyper-shell` binary links `hyperwm-compositor` and calls `hyperwm_compositor::main::main(args, Some(shell_factory))`, and the variant that ran as a Wayland client is removed (the earlier separate embedded crate is gone; its `main.rs` and `loop_driver.rs` live in crate `hyper-shell`). `hyper-settings`, `hyper-screenshot` and `hyper-dialog` never compile the compositor. On HyperTK's embedded backend: registration and restart with the lock held, the in-process services in place of HyperWM's IPC, lock, idle policy (host idle and inhibitors, display power), on-screen keyboard (text input in process), the still and video wallpaper as a Desktop element (HDR as an external image), gestures from the compositor, rotation and tablet mode, the screen profile and shell overlays, HyperWM's overview and home events, the `hyper-shell` dispatcher with Settings' pickers, ScreenShield and EndSessionDialog over D-Bus with HyperDE | the embedded backend and its services (`hyperwm-embed` 1.6, `hypertk-svc-embed`), the fake host (`hypertk-fake-host`), hyperwm-vulkan | |

HyperDE is split the way GNOME is (HyperTK `docs/ARCHITECTURE.md` section 2):
the shell and HyperWM run in one process, HyperDE only manages the session,
and HyperTK holds the input stack and gesture recognition. P4 to P6 were ported
first on HyperTK's client backend, so that the QML original stayed comparable in
the rig (the client backend is no longer the shell's); whatever they touch in the compositor (the session lock, the idle source
and display power, the keyboard's text output, the wallpaper's surface and
video frames, gesture input) sits behind interfaces without Wayland types, so
that P7 adds only the embedded side. Two pieces have no QML counterpart: the
shell's own idle policy (dimming, the screensaver, locking, display power,
suspend; the QML original only inhibits idle and answers an outside idle daemon
through logind) and the gestures from HyperTK's gesture crate. Home departs from
the QML on purpose (the owner's decision of 2026-12-28, HyperWM's
`docs/HOME.md`): home is HyperWM's own, the windows stay in place, invisible and
not accepting input, and the home screen is no longer raised over them; the
shell follows HyperWM's state (the shell's earlier own home driver, with its
state machine in hyper-shell-logic, is removed; docs/SHELL.md section 36).

Each phase ports its modules completely, with the IPC functions and dev hooks
they have in QML (`HYPER_SHELL_DEV`, `HYPER_SHELL_DEV_DRYRUN`,
`HYPER_SHELL_MODULES`, `HYPER_SHELL_DISPLAYS`, `HYPER_SHELL_INPUT`, ...), so
that the rig can drive the shell through them.

## 5. Settings in Lua files

`Core/Settings.qml` keeps 21 values in `settings.json`. In the Rust shell they are keys of `hyper-shell.lua`, the shell's
layered Lua settings file, or of its machine-written state file (`$XDG_STATE_HOME/HyperDE/hyper-shell-state.lua`) when
they are runtime state (the dock, the home screen, the toggles). Both are described by hyper-shell-logic's
`catalogue` module, which names every key with its type, built-in default and storage; `docs/SHELL.md` section 11 has the
table, the files and the rules. The QML original's `settings.json` is not migrated (a one-time migration tool existed
and is removed). The first build kept them in a GSettings schema `org.hyperde.shell` in dconf (its keys had dashes:
`dark-mode`; the Lua keys have underscores: `dark_mode`) and fleet 5 moved them to Lua files; the user's dconf values
are not migrated, the settings live only in the files (docs/SHELL.md section 11). Proposal at P1; **decided in P1
in `docs/SHELL.md`
section 11** (the keys, the defaults, `pinned-apps` kept as a key):

| settings.json | key | type |
|---|---|---|
| `wallpaper` | `wallpaper` | string |
| `drawWallpaper` | `draw_wallpaper` | boolean |
| `seedColor` | `seed_color` | string |
| `darkMode` | `dark_mode` | boolean |
| `colorScheme` | `color_scheme` | choice (`scheme-tonal-spot`, `scheme-expressive`, `scheme-vibrant`, ...) |
| `pinnedApps` | `pinned_apps` (kept as a key: DockDefaults writes it, HomeItems takes it over) | list of strings |
| `homeItems` | `home_items` | string (the versioned JSON model of `homeItems.js`) |
| `dockDefaultsApplied` | `dock_defaults_applied` | boolean |
| `displaySize` | `display_size` | number |
| `frameScale` | `frame_scale` | number |
| `displays` | `displays` | per output a table (`diagonal`) |
| `appsLaunched` | `apps_launched` | per id an integer |
| `doNotDisturb` | `do_not_disturb` | boolean |
| `keyboardPositions` | `keyboard_positions` | per output a pair of numbers |
| `quickSettings` | `quick_settings` | string (the versioned JSON layout) |
| `nightLight` | `night_light`, `night_light_temperature`, `night_light_schedule`, `night_light_start`, `night_light_end` | boolean, integer, choice, string, string |
| `screenEffects` | `invert_colors`, `color_correction`, `last_color_correction`, `extra_dim`, `extra_dim_intensity` | boolean, choice, choice, boolean, number |
| `keepAwake` | `keep_awake`, `keep_awake_until` | boolean, integer |
| `recentColors` | `recent_colors` | list of strings |
| `screenRecord` | `screen_record_audio` | choice |
| `diskUsage` | `disk_usage_mount` | string |

P5's keys are decided in docs/SHELL-P5.md section 5: three sections of the same file, `screensaver` and `wallpaper_video`
(mpvbackground's settings: enabled, video, HDR mode, peak brightness, tone mapping, dynamic peak detection, screens,
manual control, fullscreen hold-back, gamepad activity) and `idle` (the idle policy's stages with their timeouts on AC and
on battery, which takes mpvbackground's idle minutes as the screensaver's timeout); P4 added `keyboard_modes`. The
settings application also shows the settings of GNOME origin that GTK applications read (appearance, accessibility,
sound, privacy, mouse, clock, region, notifications, proxy): they are keys of `hyper-shell.lua` as well, and the shell's
bridge writes them to dconf for GTK (docs/SETTINGS.md 7.6).

## 6. Modules

| module | QML | JS | tests | phase | from HyperTK |
|---|---:|---:|---:|---|---|
| root (`shell.qml`, `ScreenShell.qml`) | 104 | | | P1 | screens, windows |
| Core (layout, settings, theme, state) | 1,153 | 535 | 51 | P1 | Lua settings files, colours, HyperWM IPC, toplevels, screens |
| Core (quick settings backends) | 1,681 | 1,261 | 81 | P2 | NetworkManager, rfkill, CTM/gamma, capture, processes, hardware |
| Core (home, drag, folders, keyboard state) | 1,236 | 1,757 | 111 | P3, P4 | input, drag and drop |
| Widgets | 1,538 | | | P1 | elements, icons |
| Frame | 218 | | | P1 | layer windows, shader nodes |
| Panel | 255 | | | P1 (tray P2) | text, tray |
| Wallpaper | 434 | 63 | 7 | P1 (video P5) | images, shader nodes, video |
| Dock | 933 | 483 | 52 | P1 | applications, icons, toplevels |
| Debug | 48 | | | P1 | |
| Notifications | 2,158 | 298 | 45 | P2 | notification server, rich text |
| Shade (with Tiles) | 9,140 | 779 | 47 | P2 | most services |
| Osd | 627 | 131 | 22 | P2 | PipeWire, backlight |
| PowerMenu | 445 | 134 | 22 | P2 | logind |
| AppDrawer | 1,902 | 361 | 28 | P3 | lists, text input, applications |
| Home | 2,177 | 186 | 15 | P3 | drag and drop |
| Recents | 2,618 | 678 | 47 | P3 | thumbnails, springs |
| Navigation | 495 | 205 | 17 | P3 | gestures, velocity |
| Lock | 2,089 | 345 | 32 | P4 | session lock, PAM, logind |
| Keyboard | 1,755 | 1,571 | 55 | P4 | input method, virtual keyboard, AT-SPI |
| Shaders | | | | P1, P2 | `frame.frag`, `wallpaper.frag`, `silhouette.frag` unchanged |

(The test counts are the test functions of the files that test the module's
JS; files that test JS of two modules are counted with the first.)

The file-by-file map follows in section 8, the test-by-test map in section 9.

## 7. Estimated size in Rust

From the sizes above with assumed ratios (JS to Rust about 1.3 lines per line,
for the types; QML to Rust about 1.1, as the markup's wiring becomes explicit
code while the element boilerplate goes); P0 measures the real JS ratio, and
the later estimates are corrected with it:

| phase | QML/JS lines | Rust lines (estimate) |
|---|---:|---:|
| P0 logic + tests | 8,787 + 7,059 | ~11,400 + ~7,000 |
| P1 | 4,683 | ~5,200 |
| P2 | 14,051 | ~15,500 |
| P3 | 8,297 | ~9,100 |
| P4 | 3,975 | ~4,400 |
| P5 (shell side of the videos; the player is HyperTK's) | new | ~3,500 |
| P6 rig and parity tests | 298 (`tools/`) | ~2,500 |
| total | | ~58,600 |

## 8. Files

### Core (57 files, 7695 lines)

| source | lines | Rust |
|---|---:|---|
| `Core/AutoRotate.qml` | 41 | `crates/hyper-shell/src/core/auto_rotate.rs` |
| `Core/DiskUsage.qml` | 61 | `crates/hyper-shell/src/core/disk_usage.rs` |
| `Core/DragController.qml` | 646 | `crates/hyper-shell/src/core/drag_controller.rs` |
| `Core/FolderState.qml` | 144 | `crates/hyper-shell/src/core/folder_state.rs` |
| `Core/Fonts.qml` | 23 | `crates/hyper-shell/src/core/fonts.rs` |
| `Core/HomeItems.qml` | 315 | `crates/hyper-shell/src/core/home_items.rs` |
| `Core/Hotspot.qml` | 277 | `crates/hyper-shell/src/core/hotspot.rs` |
| `Core/HyprlandDecoration.qml` | 90 | `crates/hyper-shell/src/core/window_decoration.rs` (reads `Host::option` and follows `Event::ConfigReloaded`, contract 1.6) |
| `Core/Inputs.qml` | 77 | `crates/hyper-shell/src/core/inputs.rs` |
| `Core/KeepAwake.qml` | 91 | `crates/hyper-shell/src/core/keep_awake.rs` |
| `Core/KeyboardState.qml` | 131 | `crates/hyper-shell/src/core/keyboard_state.rs` |
| `Core/NightLight.qml` | 145 | `crates/hyper-shell/src/core/night_light.rs` |
| `Core/NmConnections.qml` | 66 | `crates/hyper-shell/src/core/nm_connections.rs` |
| `Core/Overrides.qml` | 30 | `crates/hyper-shell/src/core/overrides.rs` |
| `Core/PidFile.qml` | 68 | `crates/hyper-shell/src/core/pid_file.rs` |
| `Core/Printers.qml` | 112 | `crates/hyper-shell/src/core/printers.rs` |
| `Core/Radios.qml` | 87 | `crates/hyper-shell/src/core/radios.rs` |
| `Core/RunningApps.qml` | 45 | `crates/hyper-shell/src/core/running_apps.rs` |
| `Core/ScreenEffects.qml` | 185 | `crates/hyper-shell/src/core/screen_effects.rs` |
| `Core/ScreenProfile.qml` | 112 | `crates/hyper-shell/src/core/screen_profile.rs` |
| `Core/ScreenRecorder.qml` | 183 | `crates/hyper-shell/src/core/screen_recorder.rs` |
| `Core/Settings.qml` | 115 | `crates/hyper-shell/src/core/settings.rs` |
| `Core/ShellState.qml` | 477 | `crates/hyper-shell/src/core/shell_state.rs` (home is HyperWM's own and raises nothing over the windows, docs/SHELL.md section 36; the reveal over a fullscreen window raises the frame) |
| `Core/TailscaleState.qml` | 169 | `crates/hyper-shell/src/core/tailscale_state.rs` |
| `Core/Theme.qml` | 114 | `crates/hyper-shell/src/core/theme.rs` |
| `Core/Torch.qml` | 59 | `crates/hyper-shell/src/core/torch.rs` |
| `Core/Version.qml` | 7 | `crates/hyper-shell/src/core/version.rs` |
| `Core/VpnConnections.qml` | 137 | `crates/hyper-shell/src/core/vpn_connections.rs` |
| `Core/WorkspaceRules.qml` | 63 | `crates/hyper-shell/src/core/workspace_rules.rs` (reads `Host::workspace_rules`, contract 1.6) |
| `Core/js/allAppsFolders.js` | 91 | `crates/hyper-shell-logic/src/core/all_apps_folders.rs` |
| `Core/js/audioDevices.js` | 97 | `crates/hyper-shell-logic/src/core/audio_devices.rs` |
| `Core/js/baseline.js` | 55 | `crates/hyper-shell-logic/src/core/baseline.rs` |
| `Core/js/childProcess.js` | 56 | `crates/hyper-shell-logic/src/core/child_process.rs` |
| `Core/js/density.js` | 87 | `crates/hyper-shell-logic/src/core/density.rs` |
| `Core/js/diskUsage.js` | 78 | `crates/hyper-shell-logic/src/core/disk_usage.rs` |
| `Core/js/dragMotion.js` | 77 | `crates/hyper-shell-logic/src/core/drag_motion.rs` |
| `Core/js/dragTargets.js` | 204 | `crates/hyper-shell-logic/src/core/drag_targets.rs` |
| `Core/js/drawer.js` | 288 | `crates/hyper-shell-logic/src/core/drawer.rs` |
| `Core/js/folderNames.js` | 61 | `crates/hyper-shell-logic/src/core/folder_names.rs` |
| `Core/js/folderPreview.js` | 105 | `crates/hyper-shell-logic/src/core/folder_preview.rs` |
| `Core/js/homeGrid.js` | 285 | `crates/hyper-shell-logic/src/core/home_grid.rs` |
| `Core/js/homeItems.js` | 473 | `crates/hyper-shell-logic/src/core/home_items.rs` |
| `Core/js/hyprlandDecoration.js` | 39 | `crates/hyper-shell-logic/src/core/window_decoration.rs` |
| `Core/js/launchOrder.js` | 72 | `crates/hyper-shell-logic/src/core/launch_order.rs` |
| `Core/js/lpstatOutput.js` | 134 | `crates/hyper-shell-logic/src/core/lpstat_output.rs` |
| `Core/js/nightLight.js` | 110 | `crates/hyper-shell-logic/src/core/night_light.rs` |
| `Core/js/nmcliOutput.js` | 239 | `crates/hyper-shell-logic/src/core/nmcli_output.rs` |
| `Core/js/profile.js` | 202 | `crates/hyper-shell-logic/src/core/profile.rs` |
| `Core/js/raise.js` | 72 | `crates/hyper-shell-logic/src/core/raise.rs` (fleet 3, docs/NEXT-PORT.md) |
| `Core/js/recording.js` | 62 | `crates/hyper-shell-logic/src/core/recording.rs` |
| `Core/js/rfkillOutput.js` | 54 | `crates/hyper-shell-logic/src/core/rfkill_output.rs` |
| `Core/js/screenShader.js` | 246 | `crates/hyper-shell-logic/src/core/screen_shader.rs` |
| `Core/js/tailscaleStatus.js` | 101 | `crates/hyper-shell-logic/src/core/tailscale_status.rs` |
| `Core/js/torch.js` | 32 | `crates/hyper-shell-logic/src/core/torch.rs` |
| `Core/js/trayItems.js` | 108 | `crates/hyper-shell-logic/src/core/tray_items.rs` |
| `Core/js/uninstall.js` | 173 | `crates/hyper-shell-logic/src/core/uninstall.rs` |
| `Core/js/workspaceRules.js` | 24 | `crates/hyper-shell-logic/src/core/workspace_rules.rs` |

### Modules/AppDrawer (10 files, 2263 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/AppDrawer/AppCell.qml` | 138 | `crates/hyper-shell/src/app_drawer/app_cell.rs` |
| `Modules/AppDrawer/AppDrawer.qml` | 180 | `crates/hyper-shell/src/app_drawer/app_drawer.rs` |
| `Modules/AppDrawer/AppMenu.qml` | 78 | `crates/hyper-shell/src/app_drawer/app_menu.rs` |
| `Modules/AppDrawer/DrawerContent.qml` | 1051 | `crates/hyper-shell/src/app_drawer/drawer_content.rs` |
| `Modules/AppDrawer/DrawerDragZone.qml` | 136 | `crates/hyper-shell/src/app_drawer/drawer_drag_zone.rs` |
| `Modules/AppDrawer/DrawerWindow.qml` | 84 | `crates/hyper-shell/src/app_drawer/drawer_window.rs` |
| `Modules/AppDrawer/ScrollThumb.qml` | 95 | `crates/hyper-shell/src/app_drawer/scroll_thumb.rs` |
| `Modules/AppDrawer/SearchField.qml` | 140 | `crates/hyper-shell/src/app_drawer/search_field.rs` |
| `Modules/AppDrawer/allAppsLayout.js` | 193 | `crates/hyper-shell-logic/src/app_drawer/all_apps_layout.rs` (departs from the original: the icon grid is `min(available width, output height x 16 / 9)` wide and centred, the whole width when `height x 16 / 9` is not smaller; SHELL.md section 19, SHELL-P3.md section 7) |
| `Modules/AppDrawer/appsModel.js` | 168 | `crates/hyper-shell-logic/src/app_drawer/apps_model.rs` |

### Modules/Debug (1 files, 48 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Debug/ProfileOverlay.qml` | 48 | `crates/hyper-shell/src/debug/profile_overlay.rs` |

### Modules/Dock (5 files, 1416 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Dock/Dock.qml` | 557 | `crates/hyper-shell/src/dock/dock.rs` |
| `Modules/Dock/DockButton.qml` | 289 | `crates/hyper-shell/src/dock/dock_button.rs` |
| `Modules/Dock/DockDefaults.qml` | 87 | `crates/hyper-shell/src/dock/dock_defaults.rs` |
| `Modules/Dock/defaultApps.js` | 282 | `crates/hyper-shell-logic/src/dock/default_apps.rs` |
| `Modules/Dock/dockModel.js` | 201 | `crates/hyper-shell-logic/src/dock/dock_model.rs` |

### Modules/Frame (4 files, 343 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Frame/EdgeExclusion.qml` | 27 | `crates/hyper-shell/src/frame/edge_exclusion.rs` |
| `Modules/Frame/EdgePull.qml` | 69 | `crates/hyper-shell/src/frame/edge_pull.rs` (fleet 3, docs/NEXT-PORT.md) |
| `Modules/Frame/FrameWindow.qml` | 191 | `crates/hyper-shell/src/frame/frame_window.rs` |
| `Modules/Frame/SmallScreenLayout.qml` | 56 | `crates/hyper-shell/src/frame/small_screen_layout.rs` (fleet 3, docs/NEXT-PORT.md; on a phone-sized output it sets `OutputOverrides` through `Host::set_output_overrides`, contract 1.6, docs/SHELL-P7.md section 6) |

### Modules/Home (10 files, 2363 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Home/DesktopGrid.qml` | 322 | `crates/hyper-shell/src/home/desktop_grid.rs` |
| `Modules/Home/DragView.qml` | 185 | `crates/hyper-shell/src/home/drag_view.rs` |
| `Modules/Home/DropTargetBar.qml` | 103 | `crates/hyper-shell/src/home/drop_target_bar.rs` |
| `Modules/Home/DropTargetButton.qml` | 71 | `crates/hyper-shell/src/home/drop_target_button.rs` |
| `Modules/Home/Home.qml` | 415 | `crates/hyper-shell/src/home/home.rs` |
| `Modules/Home/HomeOverlayWindow.qml` | 631 | `crates/hyper-shell/src/home/home_overlay_window.rs` |
| `Modules/Home/HomeToast.qml` | 57 | `crates/hyper-shell/src/home/home_toast.rs` |
| `Modules/Home/UninstallDialog.qml` | 219 | `crates/hyper-shell/src/home/uninstall_dialog.rs` |
| `Modules/Home/Uninstaller.qml` | 174 | `crates/hyper-shell/src/home/uninstaller.rs` |
| `Modules/Home/homeDesktop.js` | 186 | `crates/hyper-shell-logic/src/home/home_desktop.rs` |

### Modules/Keyboard (19 files, 3651 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Keyboard/AtSpiBridge.qml` | 46 | `crates/hyper-shell/src/keyboard/at_spi_bridge.rs` |
| `Modules/Keyboard/FloatingHandle.qml` | 25 | `crates/hyper-shell/src/keyboard/floating_handle.rs` |
| `Modules/Keyboard/KeyItem.qml` | 96 | `crates/hyper-shell/src/keyboard/key_item.rs` |
| `Modules/Keyboard/KeyPreview.qml` | 68 | `crates/hyper-shell/src/keyboard/key_preview.rs` |
| `Modules/Keyboard/Keyboard.qml` | 656 | `crates/hyper-shell/src/keyboard/keyboard.rs`; its shortcuts (`warnNoModifiers`, `pressModifiedKey`, `typeChord`, `toggleDock`) `crates/hyper-shell/src/keyboard/shortcuts.rs` (P4, docs/SHELL-P4.md section 13) |
| `Modules/Keyboard/KeyboardPanel.qml` | 492 | `crates/hyper-shell/src/keyboard/keyboard_panel.rs`; its desktop branches `crates/hyper-shell/src/keyboard/desktop_actions.rs`, `keyAction`'s objects `crates/hyper-shell/src/keyboard/key_action.rs` (P4, docs/SHELL-P4.md section 13) |
| `Modules/Keyboard/KeyboardWindow.qml` | 189 | `crates/hyper-shell/src/keyboard/keyboard_window.rs` |
| `Modules/Keyboard/MoreKeysPanel.qml` | 71 | `crates/hyper-shell/src/keyboard/more_keys_panel.rs` |
| `Modules/Keyboard/RuntimeBridge.qml` | 112 | `crates/hyper-shell/src/keyboard/runtime_bridge.rs` |
| `Modules/Keyboard/contentType.js` | 143 | `crates/hyper-shell-logic/src/keyboard/content_type.rs` |
| `Modules/Keyboard/desktopKeys.js` | 60 | `crates/hyper-shell-logic/src/keyboard/desktop_keys.rs` (P4, docs/SHELL-P4.md) |
| `Modules/Keyboard/desktopLayout.js` | 203 | `crates/hyper-shell-logic/src/keyboard/desktop_layout.rs` (P4, docs/SHELL-P4.md) |
| `Modules/Keyboard/floating.js` | 49 | `crates/hyper-shell-logic/src/keyboard/floating.rs` |
| `Modules/Keyboard/keyGeometry.js` | 108 | `crates/hyper-shell-logic/src/keyboard/key_geometry.rs` |
| `Modules/Keyboard/keyboardSize.js` | 133 | `crates/hyper-shell-logic/src/keyboard/keyboard_size.rs` |
| `Modules/Keyboard/keyboardState.js` | 368 | `crates/hyper-shell-logic/src/keyboard/keyboard_state.rs` |
| `Modules/Keyboard/layouts.js` | 430 | `crates/hyper-shell-logic/src/keyboard/layouts.rs` |
| `Modules/Keyboard/moreKeys.js` | 201 | `crates/hyper-shell-logic/src/keyboard/more_keys.rs` |
| `Modules/Keyboard/pointer.js` | 201 | `crates/hyper-shell-logic/src/keyboard/pointer.rs` |

### Modules/Lock (18 files, 2434 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Lock/AuthController.qml` | 176 | `crates/hyper-shell/src/lock/auth_controller.rs` |
| `Modules/Lock/Bouncer.qml` | 182 | `crates/hyper-shell/src/lock/bouncer.rs` |
| `Modules/Lock/Lock.qml` | 377 | `crates/hyper-shell/src/lock/lock.rs` |
| `Modules/Lock/LockClock.qml` | 63 | `crates/hyper-shell/src/lock/lock_clock.rs` |
| `Modules/Lock/LockNotificationSource.qml` | 14 | `crates/hyper-shell/src/lock/lock_notification_source.rs` |
| `Modules/Lock/LockNotifications.qml` | 131 | `crates/hyper-shell/src/lock/lock_notifications.rs` |
| `Modules/Lock/LockScreen.qml` | 574 | `crates/hyper-shell/src/lock/lock_screen.rs` |
| `Modules/Lock/LockStatusBar.qml` | 86 | `crates/hyper-shell/src/lock/lock_status_bar.rs` |
| `Modules/Lock/LogindLock.qml` | 75 | `crates/hyper-shell/src/lock/logind_lock.rs` |
| `Modules/Lock/MediaCard.qml` | 119 | `crates/hyper-shell/src/lock/media_card.rs` |
| `Modules/Lock/NotificationIcon.qml` | 33 | `crates/hyper-shell/src/lock/notification_icon.rs` |
| `Modules/Lock/PamAuthenticator.qml` | 72 | `crates/hyper-shell/src/lock/pam_authenticator.rs` |
| `Modules/Lock/PasswordField.qml` | 187 | `crates/hyper-shell/src/lock/password_field.rs` |
| `Modules/Lock/authFlow.js` | 100 | `crates/hyper-shell-logic/src/lock/auth_flow.rs` |
| `Modules/Lock/lockGuard.js` | 37 | `crates/hyper-shell-logic/src/lock/lock_guard.rs` |
| `Modules/Lock/lockLayout.js` | 170 | `crates/hyper-shell-logic/src/lock/lock_layout.rs` |
| `Modules/Lock/logind.js` | 19 | `crates/hyper-shell-logic/src/lock/logind.rs` |
| `Modules/Lock/pamService.js` | 19 | `crates/hyper-shell-logic/src/lock/pam_service.rs` |

### Modules/Navigation (4 files, 800 lines)

Removed from the shell in fleet 5: HyperWM's navigation does this work (`docs/SHELL-P3.md` section 10). The table stays as the record of the port.

| source | lines | Rust |
|---|---:|---|
| `Modules/Navigation/Navigation.qml` | 350 | `crates/hyper-shell/src/navigation/navigation.rs` |
| `Modules/Navigation/NavigationPull.qml` | 100 | `crates/hyper-shell/src/navigation/navigation_pull.rs` (fleet 3, docs/NEXT-PORT.md) |
| `Modules/Navigation/NavigationWindow.qml` | 145 | `crates/hyper-shell/src/navigation/navigation_window.rs` |
| `Modules/Navigation/gesture.js` | 205 | `crates/hyper-shell-logic/src/navigation/gesture.rs` |

### Modules/Notifications (16 files, 2480 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Notifications/HeadsUpScreen.qml` | 228 | `crates/hyper-shell/src/notifications/heads_up_screen.rs` |
| `Modules/Notifications/NotificationCard.qml` | 357 | `crates/hyper-shell/src/notifications/notification_card.rs` |
| `Modules/Notifications/NotificationEntry.qml` | 99 | `crates/hyper-shell/src/notifications/notification_entry.rs` |
| `Modules/Notifications/NotificationGroup.qml` | 21 | `crates/hyper-shell/src/notifications/notification_group.rs` |
| `Modules/Notifications/NotificationGroupHeader.qml` | 139 | `crates/hyper-shell/src/notifications/notification_group_header.rs` |
| `Modules/Notifications/NotificationIcons.qml` | 112 | `crates/hyper-shell/src/notifications/notification_icons.rs` |
| `Modules/Notifications/NotificationList.qml` | 273 | `crates/hyper-shell/src/notifications/notification_list.rs` |
| `Modules/Notifications/NotificationMenu.qml` | 26 | `crates/hyper-shell/src/notifications/notification_menu.rs` |
| `Modules/Notifications/NotificationStore.qml` | 245 | `crates/hyper-shell/src/notifications/notification_store.rs` |
| `Modules/Notifications/Notifications.qml` | 234 | `crates/hyper-shell/src/notifications/notifications.rs` |
| `Modules/Notifications/RoundedImage.qml` | 47 | `crates/hyper-shell/src/notifications/rounded_image.rs` |
| `Modules/Notifications/SwipeRow.qml` | 377 | `crates/hyper-shell/src/notifications/swipe_row.rs` |
| `Modules/Notifications/headsUp.js` | 112 | `crates/hyper-shell-logic/src/notifications/heads_up.rs` |
| `Modules/Notifications/notificationModel.js` | 147 | `crates/hyper-shell-logic/src/notifications/notification_model.rs` |
| `Modules/Notifications/silhouette.frag` | 24 | `crates/hyper-shell/shaders/silhouette.frag (unchanged)` |
| `Modules/Notifications/swipe.js` | 39 | `crates/hyper-shell-logic/src/notifications/swipe.rs` |

### Modules/Osd (6 files, 758 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Osd/Backlight.qml` | 89 | `crates/hyper-shell/src/osd/backlight.rs` |
| `Modules/Osd/Osd.qml` | 225 | `crates/hyper-shell/src/osd/osd.rs` |
| `Modules/Osd/OsdPill.qml` | 219 | `crates/hyper-shell/src/osd/osd_pill.rs` |
| `Modules/Osd/OsdScreen.qml` | 94 | `crates/hyper-shell/src/osd/osd_screen.rs` |
| `Modules/Osd/backlightModel.js` | 41 | `crates/hyper-shell-logic/src/osd/backlight_model.rs` |
| `Modules/Osd/osdModel.js` | 90 | `crates/hyper-shell-logic/src/osd/osd_model.rs` |

### Modules/Panel (2 files, 255 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Panel/Panel.qml` | 208 | `crates/hyper-shell/src/panel/panel.rs` (the clock first at the start inset as in the original, then, on outputs larger than 10 inches or of unknown size, the date, then the notification icons; the owner's decision of 2026-12-30, SHELL.md section 19) |
| `Modules/Panel/PanelTray.qml` | 47 | `crates/hyper-shell/src/panel/panel_tray.rs` |

### Modules/PowerMenu (4 files, 579 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/PowerMenu/PowerMenu.qml` | 99 | `crates/hyper-shell/src/power_menu/power_menu.rs` |
| `Modules/PowerMenu/PowerMenuButton.qml` | 106 | `crates/hyper-shell/src/power_menu/power_menu_button.rs` |
| `Modules/PowerMenu/PowerMenuScreen.qml` | 240 | `crates/hyper-shell/src/power_menu/power_menu_screen.rs` |
| `Modules/PowerMenu/powerMenuModel.js` | 134 | `crates/hyper-shell-logic/src/power_menu/power_menu_model.rs` |

### Modules/Recents (8 files, 3296 lines)

Removed from the shell in fleet 5: HyperWM's overview does this work (`docs/SHELL-P3.md` section 9). The table stays as the record of the port.

| source | lines | Rust |
|---|---:|---|
| `Modules/Recents/DeskTile.qml` | 524 | `crates/hyper-shell/src/recents/desk_tile.rs` |
| `Modules/Recents/OverviewGesture.qml` | 55 | `crates/hyper-shell/src/recents/overview_gesture.rs` |
| `Modules/Recents/Recents.qml` | 253 | `crates/hyper-shell/src/recents/recents.rs` |
| `Modules/Recents/RecentsWindow.qml` | 1714 | `crates/hyper-shell/src/recents/recents_window.rs` |
| `Modules/Recents/Spring.qml` | 72 | `crates/hyper-shell/src/recents/spring.rs` |
| `Modules/Recents/motion.js` | 114 | `crates/hyper-shell-logic/src/recents/motion.rs` |
| `Modules/Recents/recentsLayout.js` | 407 | `crates/hyper-shell-logic/src/recents/recents_layout.rs` |
| `Modules/Recents/transition.js` | 157 | `crates/hyper-shell-logic/src/recents/transition.rs` |

### Modules/Shade (66 files, 9919 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Shade/Brightness.qml` | 72 | `crates/hyper-shell/src/shade/brightness.rs` |
| `Modules/Shade/MediaCard.qml` | 322 | `crates/hyper-shell/src/shade/media_card.rs` |
| `Modules/Shade/NotificationsArea.qml` | 66 | `crates/hyper-shell/src/shade/notifications_area.rs` |
| `Modules/Shade/OptionalLoader.qml` | 28 | `crates/hyper-shell/src/shade/optional_loader.rs` |
| `Modules/Shade/QsEditPanel.qml` | 186 | `crates/hyper-shell/src/shade/qs_edit_panel.rs` |
| `Modules/Shade/QsEditState.qml` | 366 | `crates/hyper-shell/src/shade/qs_edit_state.rs` |
| `Modules/Shade/QsEditStrip.qml` | 162 | `crates/hyper-shell/src/shade/qs_edit_strip.rs` |
| `Modules/Shade/QsLibraryEntry.qml` | 107 | `crates/hyper-shell/src/shade/qs_library_entry.rs` |
| `Modules/Shade/QsPageDots.qml` | 109 | `crates/hyper-shell/src/shade/qs_page_dots.rs` |
| `Modules/Shade/QsPager.qml` | 366 | `crates/hyper-shell/src/shade/qs_pager.rs` |
| `Modules/Shade/QsSlider.qml` | 142 | `crates/hyper-shell/src/shade/qs_slider.rs` |
| `Modules/Shade/QsTile.qml` | 381 | `crates/hyper-shell/src/shade/qs_tile.rs` |
| `Modules/Shade/QsTileGrid.qml` | 146 | `crates/hyper-shell/src/shade/qs_tile_grid.rs` |
| `Modules/Shade/QuickSettingsContent.qml` | 167 | `crates/hyper-shell/src/shade/quick_settings_content.rs` |
| `Modules/Shade/QuickSettingsModel.qml` | 138 | `crates/hyper-shell/src/shade/quick_settings_model.rs` |
| `Modules/Shade/Shade.qml` | 408 | `crates/hyper-shell/src/shade/shade.rs` |
| `Modules/Shade/ShadeControl.qml` | 52 | `crates/hyper-shell/src/shade/shade_control.rs` |
| `Modules/Shade/ShadeScreen.qml` | 851 | `crates/hyper-shell/src/shade/shade_screen.rs` |
| `Modules/Shade/ShadeToolbar.qml` | 210 | `crates/hyper-shell/src/shade/shade_toolbar.rs` (plus the Settings button, which the QML original has not: `docs/SETTINGS.md` section 3.3) |
| `Modules/Shade/TileDetails.qml` | 399 | `crates/hyper-shell/src/shade/tile_details.rs` |
| `Modules/Shade/Tiles/AirplaneTile.qml` | 23 | `crates/hyper-shell/src/shade/tiles/airplane_tile.rs` |
| `Modules/Shade/Tiles/AudioDeviceDetails.qml` | 251 | `crates/hyper-shell/src/shade/tiles/audio_device_details.rs` |
| `Modules/Shade/Tiles/AudioInputTile.qml` | 36 | `crates/hyper-shell/src/shade/tiles/audio_input_tile.rs` |
| `Modules/Shade/Tiles/AudioOutputTile.qml` | 37 | `crates/hyper-shell/src/shade/tiles/audio_output_tile.rs` |
| `Modules/Shade/Tiles/BatterySaverTile.qml` | 52 | `crates/hyper-shell/src/shade/tiles/battery_saver_tile.rs` |
| `Modules/Shade/Tiles/BluetoothTile.qml` | 38 | `crates/hyper-shell/src/shade/tiles/bluetooth_tile.rs` |
| `Modules/Shade/Tiles/ColorCorrectionDetails.qml` | 166 | `crates/hyper-shell/src/shade/tiles/color_correction_details.rs` |
| `Modules/Shade/Tiles/ColorCorrectionTile.qml` | 29 | `crates/hyper-shell/src/shade/tiles/color_correction_tile.rs` |
| `Modules/Shade/Tiles/ColorInversionTile.qml` | 18 | `crates/hyper-shell/src/shade/tiles/color_inversion_tile.rs` |
| `Modules/Shade/Tiles/ColorPickerDetails.qml` | 196 | `crates/hyper-shell/src/shade/tiles/color_picker_details.rs` |
| `Modules/Shade/Tiles/ColorPickerTile.qml` | 67 | `crates/hyper-shell/src/shade/tiles/color_picker_tile.rs` |
| `Modules/Shade/Tiles/DarkThemeTile.qml` | 16 | `crates/hyper-shell/src/shade/tiles/dark_theme_tile.rs` |
| `Modules/Shade/Tiles/DiskUsageDetails.qml` | 209 | `crates/hyper-shell/src/shade/tiles/disk_usage_details.rs` |
| `Modules/Shade/Tiles/DiskUsageTile.qml` | 27 | `crates/hyper-shell/src/shade/tiles/disk_usage_tile.rs` |
| `Modules/Shade/Tiles/DndTile.qml` | 18 | `crates/hyper-shell/src/shade/tiles/dnd_tile.rs` |
| `Modules/Shade/Tiles/ExtraDimTile.qml` | 18 | `crates/hyper-shell/src/shade/tiles/extra_dim_tile.rs` |
| `Modules/Shade/Tiles/FlashlightTile.qml` | 20 | `crates/hyper-shell/src/shade/tiles/flashlight_tile.rs` |
| `Modules/Shade/Tiles/HotspotDetails.qml` | 337 | `crates/hyper-shell/src/shade/tiles/hotspot_details.rs` |
| `Modules/Shade/Tiles/HotspotTile.qml` | 33 | `crates/hyper-shell/src/shade/tiles/hotspot_tile.rs` |
| `Modules/Shade/Tiles/InternetTile.qml` | 30 | `crates/hyper-shell/src/shade/tiles/internet_tile.rs` |
| `Modules/Shade/Tiles/KeepAwakeDetails.qml` | 174 | `crates/hyper-shell/src/shade/tiles/keep_awake_details.rs` |
| `Modules/Shade/Tiles/KeepAwakeTile.qml` | 25 | `crates/hyper-shell/src/shade/tiles/keep_awake_tile.rs` |
| `Modules/Shade/Tiles/MicAccessTile.qml` | 28 | `crates/hyper-shell/src/shade/tiles/mic_access_tile.rs` |
| `Modules/Shade/Tiles/NightLightDetails.qml` | 494 | `crates/hyper-shell/src/shade/tiles/night_light_details.rs` |
| `Modules/Shade/Tiles/NightLightTile.qml` | 35 | `crates/hyper-shell/src/shade/tiles/night_light_tile.rs` |
| `Modules/Shade/Tiles/PrintersDetails.qml` | 274 | `crates/hyper-shell/src/shade/tiles/printers_details.rs` |
| `Modules/Shade/Tiles/PrintersTile.qml` | 27 | `crates/hyper-shell/src/shade/tiles/printers_tile.rs` |
| `Modules/Shade/Tiles/QsDetailsHost.qml` | 78 | `crates/hyper-shell/src/shade/tiles/qs_details_host.rs` |
| `Modules/Shade/Tiles/QsTileDef.qml` | 75 | `crates/hyper-shell/src/shade/tiles/qs_tile_def.rs` |
| `Modules/Shade/Tiles/RotationTile.qml` | 19 | `crates/hyper-shell/src/shade/tiles/rotation_tile.rs` |
| `Modules/Shade/Tiles/ScreenRecordDetails.qml` | 293 | `crates/hyper-shell/src/shade/tiles/screen_record_details.rs` |
| `Modules/Shade/Tiles/ScreenRecordTile.qml` | 29 | `crates/hyper-shell/src/shade/tiles/screen_record_tile.rs` |
| `Modules/Shade/Tiles/ScreenshotDetails.qml` | 166 | `crates/hyper-shell/src/shade/tiles/screenshot_details.rs` |
| `Modules/Shade/Tiles/ScreenshotTile.qml` | 54 | `crates/hyper-shell/src/shade/tiles/screenshot_tile.rs` |
| `Modules/Shade/Tiles/TailscaleDetails.qml` | 284 | `crates/hyper-shell/src/shade/tiles/tailscale_details.rs` |
| `Modules/Shade/Tiles/TailscaleTile.qml` | 32 | `crates/hyper-shell/src/shade/tiles/tailscale_tile.rs` |
| `Modules/Shade/Tiles/TileCatalog.js` | 139 | `crates/hyper-shell-logic/src/shade/tiles/tile_catalog.rs` |
| `Modules/Shade/Tiles/TileRegistry.qml` | 47 | `crates/hyper-shell/src/shade/tiles/tile_registry.rs` |
| `Modules/Shade/Tiles/VpnDetails.qml` | 217 | `crates/hyper-shell/src/shade/tiles/vpn_details.rs` |
| `Modules/Shade/Tiles/VpnTile.qml` | 31 | `crates/hyper-shell/src/shade/tiles/vpn_tile.rs` |
| `Modules/Shade/Tiles/WifiTile.qml` | 29 | `crates/hyper-shell/src/shade/tiles/wifi_tile.rs` |
| `Modules/Shade/TrayButtons.qml` | 430 | `crates/hyper-shell/src/shade/tray_buttons.rs` |
| `Modules/Shade/qsEdit.js` | 189 | `crates/hyper-shell-logic/src/shade/qs_edit.rs` |
| `Modules/Shade/qsPages.js` | 150 | `crates/hyper-shell-logic/src/shade/qs_pages.rs` |
| `Modules/Shade/reveal.js` | 36 | `crates/hyper-shell-logic/src/shade/reveal.rs` |
| `Modules/Shade/shadeLayout.js` | 265 | `crates/hyper-shell-logic/src/shade/shade_layout.rs` |

### Modules/Wallpaper (2 files, 497 lines)

| source | lines | Rust |
|---|---:|---|
| `Modules/Wallpaper/Wallpaper.qml` | 434 | `crates/hyper-shell/src/wallpaper/wallpaper.rs` |
| `Modules/Wallpaper/shadePull.js` | 63 | `crates/hyper-shell-logic/src/wallpaper/shade_pull.rs` |

### (root) (2 files, 104 lines)

| source | lines | Rust |
|---|---:|---|
| `ScreenShell.qml` | 52 | `crates/hyper-shell/src/screen_shell.rs` |
| `shell.qml` | 52 | `crates/hyper-shell/src/shell.rs` |

### Shaders (2 files, 135 lines)

| source | lines | Rust |
|---|---:|---|
| `Shaders/frame.frag` | 84 | `crates/hyper-shell/shaders/frame.frag (unchanged)` |
| `Shaders/wallpaper.frag` | 51 | `crates/hyper-shell/shaders/wallpaper.frag (unchanged)` |

### Widgets (12 files, 1621 lines)

| source | lines | Rust |
|---|---:|---|
| `Widgets/AppIcon.qml` | 204 | `crates/hyper-shell/src/widgets/app_icon.rs` |
| `Widgets/DropOutline.qml` | 59 | `crates/hyper-shell/src/widgets/drop_outline.rs` |
| `Widgets/FolderIcon.qml` | 148 | `crates/hyper-shell/src/widgets/folder_icon.rs` |
| `Widgets/FolderPanel.qml` | 489 | `crates/hyper-shell/src/widgets/folder_panel.rs` |
| `Widgets/Icon.qml` | 23 | `crates/hyper-shell/src/widgets/icon.rs` |
| `Widgets/ItemMenu.qml` | 299 | `crates/hyper-shell/src/widgets/item_menu.rs` |
| `Widgets/KeepTouch.qml` | 18 | `crates/hyper-shell/src/widgets/keep_touch.rs` (fleet 3, docs/NEXT-PORT.md) |
| `Widgets/PressTracker.qml` | 144 | `crates/hyper-shell/src/widgets/press_tracker.rs` |
| `Widgets/RoundIconButton.qml` | 64 | `crates/hyper-shell/src/widgets/round_icon_button.rs` |
| `Widgets/ToggleSwitch.qml` | 64 | `crates/hyper-shell/src/widgets/toggle_switch.rs` |
| `Widgets/TouchDragHandler.qml` | 65 | `crates/hyper-shell/src/widgets/touch_drag_handler.rs` (fleet 3, docs/NEXT-PORT.md) |
| `Widgets/WallpaperView.qml` | 44 | `crates/hyper-shell/src/widgets/wallpaper_view.rs` |

Total: 39952 lines of QML, JS and GLSL outside the tests.

### tools (5 files, 298 lines)

| source | lines | Rust |
|---|---:|---|
| `tools/nested.sh` | 207 | `xtask rig` |
| `tools/build-shaders.sh` | 9 | `crates/hyper-shell/build.rs` (SPIR-V through `hypertk-shaders`) |
| `tools/dist.sh` | 17 | `xtask dist` |
| `tools/install.sh` | 20 | `xtask dist` (install layout) |
| `tools/hyper-shell.in` | 45 | the binary's own command line (`hyper-shell`, `hyper-shell ipc ...`) |

Other files: `Core/matugen.toml` goes (`hypertk-color` replaces matugen);
`Modules/Lock/pam/hyper-shell` → `data/pam/hyper-shell` unchanged; the `qmldir`
files go; the fonts and their licenses → `data/fonts/` (Google Sans Flex
pending the decision in HyperTK's ARCHITECTURE.md, section 18).

## 9. Tests

Every test file, the JS it imports and where its tests go (`logic::` = `hyper-shell-logic`).


| test file | tests | lines | what it tests | Rust |
|---|---:|---:|---|---|
| `tst_all_apps_folders.qml` | 7 | 81 | `Core/js/allAppsFolders.js`, `Core/js/launchOrder.js` | `logic::core::all_apps_folders`, `logic::core::launch_order` |
| `tst_appdrawer_model.qml` | 28 | 305 | `Modules/AppDrawer/appsModel.js`, `Modules/AppDrawer/allAppsLayout.js` | `logic::app_drawer::all_apps_layout`, `logic::app_drawer::apps_model` |
| `tst_audio_devices.qml` | 5 | 66 | `Core/js/audioDevices.js` | `logic::core::audio_devices` |
| `tst_child_process.qml` | 3 | 31 | `Core/js/childProcess.js` | `logic::core::child_process` |
| `tst_density.qml` | 10 | 104 | `Core/js/density.js` | `logic::core::density` |
| `tst_disk_usage.qml` | 5 | 63 | `Core/js/diskUsage.js` | `logic::core::disk_usage` |
| `tst_dock_defaults.qml` | 23 | 173 | `Modules/Dock/defaultApps.js` | `logic::dock::default_apps` |
| `tst_dock_model.qml` | 29 | 347 | `Modules/Dock/dockModel.js`, `Core/js/dragTargets.js` | `logic::core::drag_targets`, `logic::dock::dock_model` |
| `tst_drag_motion.qml` | 11 | 123 | `Core/js/dragMotion.js` | `logic::core::drag_motion` |
| `tst_drag_targets.qml` | 11 | 173 | `Core/js/dragTargets.js`, `Core/js/homeGrid.js` | `logic::core::drag_targets`, `logic::core::home_grid` |
| `tst_drawer.qml` | 19 | 246 | `Core/js/drawer.js`, `Modules/AppDrawer/allAppsLayout.js` | `logic::app_drawer::all_apps_layout`, `logic::core::drawer` |
| `tst_folder_names.qml` | 6 | 41 | `Core/js/folderNames.js` | `logic::core::folder_names` |
| `tst_folder_preview.qml` | 8 | 81 | `Core/js/folderPreview.js` | `logic::core::folder_preview` |
| `tst_home_desktop.qml` | 15 | 183 | `Modules/Home/homeDesktop.js`, `Core/js/homeGrid.js`, `Core/js/uninstall.js` | `logic::core::home_grid`, `logic::core::uninstall`, `logic::home::home_desktop` |
| `tst_home_grid.qml` | 13 | 135 | `Core/js/homeGrid.js` | `logic::core::home_grid` |
| `tst_home_items.qml` | 27 | 316 | `Core/js/homeItems.js` | `logic::core::home_items` |
| `tst_hyprland_decoration.qml` | 3 | 38 | `Core/js/hyprlandDecoration.js` | `logic::core::window_decoration` |
| `tst_keyboard_content_type.qml` | 5 | 63 | `Modules/Keyboard/contentType.js` | `logic::keyboard::content_type` |
| `tst_keyboard_desktop.qml` | 12 | 197 | `Modules/Keyboard/desktopLayout.js`, `Modules/Keyboard/desktopKeys.js`, `Modules/Keyboard/keyboardSize.js` | `logic::keyboard::desktop_layout`, `logic::keyboard::desktop_keys`, `logic::keyboard::keyboard_size` (P4, docs/SHELL-P4.md section 13) |
| `tst_keyboard_floating.qml` | 4 | 36 | `Modules/Keyboard/floating.js` | `logic::keyboard::floating` |
| `tst_keyboard_geometry.qml` | 5 | 62 | `Modules/Keyboard/layouts.js`, `Modules/Keyboard/keyGeometry.js` | `logic::keyboard::key_geometry`, `logic::keyboard::layouts` |
| `tst_keyboard_layouts.qml` | 11 | 160 | `Modules/Keyboard/layouts.js` | `logic::keyboard::layouts` |
| `tst_keyboard_more_keys.qml` | 5 | 68 | `Modules/Keyboard/layouts.js`, `Modules/Keyboard/moreKeys.js` | `logic::keyboard::layouts`, `logic::keyboard::more_keys` |
| `tst_keyboard_pointer.qml` | 8 | 110 | `Modules/Keyboard/layouts.js`, `Modules/Keyboard/keyGeometry.js`, `Modules/Keyboard/pointer.js` | `logic::keyboard::key_geometry`, `logic::keyboard::layouts`, `logic::keyboard::pointer` |
| `tst_keyboard_size.qml` | 5 | 44 | `Modules/Keyboard/keyboardSize.js` | `logic::keyboard::keyboard_size` |
| `tst_keyboard_state.qml` | 12 | 154 | `Modules/Keyboard/keyboardState.js` | `logic::keyboard::keyboard_state` |
| `tst_launch_order.qml` | 6 | 52 | `Core/js/launchOrder.js` | `logic::core::launch_order` |
| `tst_lock_auth.qml` | 19 | 330 | `Modules/Lock/authFlow.js` | `logic::lock::auth_flow` |
| `tst_lock_layout.qml` | 13 | 145 | `Modules/Lock/lockLayout.js`, `Modules/Lock/pamService.js`, `Modules/Lock/logind.js`, `Modules/Lock/lockGuard.js` | `logic::lock::lock_guard`, `logic::lock::lock_layout`, `logic::lock::logind`, `logic::lock::pam_service` |
| `tst_lpstat_output.qml` | 7 | 85 | `Core/js/lpstatOutput.js` | `logic::core::lpstat_output` |
| `tst_navigation_gesture.qml` | 17 | 189 | `Modules/Navigation/gesture.js` | `logic::navigation::gesture` |
| `tst_night_light.qml` | 8 | 94 | `Core/js/nightLight.js` | `logic::core::night_light` |
| `tst_nmcli_output.qml` | 14 | 161 | `Core/js/nmcliOutput.js` | `logic::core::nmcli_output` |
| `tst_notifications_headsup.qml` | 16 | 108 | `Modules/Notifications/headsUp.js` | `logic::notifications::heads_up` |
| `tst_notifications_model.qml` | 21 | 153 | `Modules/Notifications/notificationModel.js` | `logic::notifications::notification_model` |
| `tst_notifications_swipe.qml` | 8 | 52 | `Modules/Notifications/swipe.js` | `logic::notifications::swipe` |
| `tst_osd_backlight.qml` | 6 | 51 | `Modules/Osd/backlightModel.js` | `logic::osd::backlight_model` |
| `tst_osd_model.qml` | 16 | 136 | `Modules/Osd/osdModel.js` | `logic::osd::osd_model` |
| `tst_powermenu_model.qml` | 22 | 177 | `Modules/PowerMenu/powerMenuModel.js` | `logic::power_menu::power_menu_model` |
| `tst_profile.qml` | 25 | 295 | `Core/js/density.js`, `Core/js/profile.js` | `logic::core::density`, `logic::core::profile` |
| `tst_qs_edit.qml` | 5 | 110 | `Modules/Shade/qsEdit.js`, `Modules/Shade/shadeLayout.js` | `logic::shade::qs_edit`, `logic::shade::shade_layout` |
| `tst_qs_pages.qml` | 9 | 96 | `Modules/Shade/qsPages.js`, `Modules/Shade/shadeLayout.js` | `logic::shade::qs_pages`, `logic::shade::shade_layout` |
| `tst_recents_layout.qml` | 26 | 330 | `Modules/Recents/recentsLayout.js` | `logic::recents::recents_layout` |
| `tst_recents_motion.qml` | 9 | 107 | `Modules/Recents/motion.js` | `logic::recents::motion` |
| `tst_recents_transition.qml` | 12 | 119 | `Modules/Recents/transition.js` | `logic::recents::transition` |
| `tst_raise.qml` | 6 | 66 | `Core/js/raise.js` | `logic::core::raise` (fleet 3) |
| `tst_recording.qml` | 5 | 43 | `Core/js/recording.js` | `logic::core::recording` |
| `tst_reveal.qml` | 2 | 56 | `Modules/Shade/reveal.js` | `logic::shade::reveal` |
| `tst_rfkill_output.qml` | 4 | 55 | `Core/js/rfkillOutput.js` | `logic::core::rfkill_output` |
| `tst_screen_shader.qml` | 15 | 179 | `Core/js/screenShader.js` | `logic::core::screen_shader` |
| `tst_shade_layout.qml` | 20 | 188 | `Modules/Shade/shadeLayout.js` | `logic::shade::shade_layout` |
| `tst_shade_pull.qml` | 7 | 69 | `Modules/Wallpaper/shadePull.js` | `logic::wallpaper::shade_pull` |
| `tst_tailscale_status.qml` | 8 | 90 | `Core/js/tailscaleStatus.js` | `logic::core::tailscale_status` |
| `tst_tile_catalog.qml` | 11 | 123 | `Modules/Shade/Tiles/TileCatalog.js` | `logic::shade::tiles::tile_catalog` |
| `tst_torch.qml` | 3 | 36 | `Core/js/torch.js` | `logic::core::torch` |
| `tst_tray_items.qml` | 7 | 83 | `Core/js/trayItems.js` | `logic::core::tray_items` |
| `tst_uninstall.qml` | 9 | 84 | `Core/js/uninstall.js` | `logic::core::uninstall` |
| `tst_workspace_rules.qml` | 4 | 60 | `Core/js/workspaceRules.js`, `Modules/Recents/recentsLayout.js` | `logic::core::workspace_rules`, `logic::recents::recents_layout` |

56 files, 632 test functions.
