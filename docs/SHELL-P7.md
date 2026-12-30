# Phase P7: the shell embedded in HyperWM (fleet 4, made the only shell in fleet 5)

The contract of fleet 4 for hyper-shell-rust, as amended by fleet 5: the shell runs only inside HyperWM, the way a
desktop shell runs inside its compositor. The embedded variant is the only shell; the standalone Wayland client
variant (its IPC compositor backend, its layer-shell windows, its own home driver) is removed, and so is the
`Variant` switch. Where this document says "the shell", it means the embedded shell. Units cite sections as
`P7 §n.m`. The toolkit side (embedded backend,
in-process services, fake host, Vulkan move) is HyperTK's `docs/EMBEDDED.md` (`EMBEDDED §n`). Built against the live
`hyperwm-embed` (1.6 at the time of writing; additive changes are normal, EMBEDDED §2.1), reached as
`hypertk::embedded::contract`. The shell calls the Host only through `hypertk_svc_embed::Compositor`'s typed wrappers
(EMBEDDED §6.1), whose names and signatures are stubbed and frozen.

## 1. Scope map

| scope | sections |
|---|---|
| S4 embedded binary | §4 |
| S5 the shell on the embedded backend | §5, §7 |
| S6 overview and home | §5, §6 |
| S7 D-Bus with HyperDE | §8 |
| S8 hyper-settings dispatchers | §9 |
| S9 isolation (shell side) | §10 |
| S10 gaps | §12 |
| S2 services seen from the shell (windows, workspaces, outputs, focus, dispatchers, Toplevel flags) | §7.1, §7.2 |

## 2. Structure

- Crate `hyper-shell` is a library (`src/lib.rs`: the module tree) and one binary, `hyper-shell` (`src/main.rs`,
  with the bin-only module `src/loop_driver.rs`), which is HyperWM with the shell inside: `main` calls
  `hyperwm_compositor::main::main(args, Some(factory))`. The crate depends on `hyperwm-compositor` (a path dependency
  on the sibling checkout `../hyperwm`); there is no other shell binary and no separate embedded crate.
- `src/embedded/`: `mod.rs` (`compositor()`, `DISPATCHERS`, `shell_factory`), `events.rs` (the per-event behaviour of
  §5), `host_calls.rs` (the wrappers of §6), `dispatchers.rs`, `ipc_async.rs` (the non-blocking IPC sender), `start.rs`
  (the `StartFn` that builds the shell UI in the embedded app), `gestures.rs`. `embedded::compositor()` is `None` only without a compositor (unit tests and the
  headless start test), never "client".
- Only crate `hyper-shell` links `hyperwm-compositor`. `hyper-settings`, `hyper-screenshot` and `hyper-dialog` are
  separate applications, Wayland clients of HyperWM, and never link it (the fleet's integration gate checks those
  three: `cargo tree -p hyper-settings -p hyper-screenshot -p hyper-dialog` lists no `hyperwm-compositor`).
- Build: `cargo build -p hyper-shell -p hyper-settings -p hyper-screenshot`. The workspace builds with
  `panic = "unwind"` in every profile: the embed contract restarts a panicking shell (§10).
- Install layout: the binary at `/usr/lib/hyper-shell-rust/bin/hyper-shell`, its data in `<executable's
  directory>/../share/hyper-shell` (`HYPER_SHELL_DATA_DIR` overrides), no entry in `/usr/bin`. HyperDE starts it with
  `start-hyperwm --path hyper-shell` (see §12.3 for how that name is resolved).

## 3. One variant

The shell always runs on HyperTK's embedded backend. `embedded::compositor()` is the shell's handle to HyperWM; the
modules read it at construction, and every place that once had a client-variant branch keeps only the embedded one.

| module | on the embedded backend |
|---|---|
| `recents/`, the live tile, `OverviewGesture`, the navigation card | not part of the shell: HyperWM's overview and navigation do that work (SHELL-P3) |
| home | HyperWM's own home dispatcher (HOME.md): the windows stay in place with `visible: false` and `acceptsInput: false`; the shell follows `Event::Home` and `OutputInfo::home` (contract 1.4) and has no home driver and no activation gate |
| the reveal over a fullscreen window (all apps, shade) | the frame's window is driven onto HyperTK's `SceneLayer::Raised` (`LayerProps::raised`, over fullscreen windows) from `ShellState::desktop_raised`; the wallpaper stays on the Desktop layer (§7.4) |
| `services/hyperwm.rs` | `HyperwmState::embedded(compositor)` over `hypertk_svc_embed::Compositor` (§7.1) |
| `services/toplevels.rs` | the services' windows (§7.2) |
| Settings | the settings application is `hyper-settings`, a Wayland client of HyperWM with its own window and services; the shell opens or raises it (§9). The shell has no xdg toplevel (the embedded backend returns `Unsupported`) |
| HyperWM's options | the shell does not write them: `hyper-settings` writes `hyperwm.lua` and HyperWM reloads by itself |
| logind lock / ScreenSaver claim | §7.5 and §8 |

The module names `Recents` and `Navigation` are no longer modules of the shell; a module list naming them logs "no
module" and goes on (SHELL.md section 7).

**Home.** Home belongs to HyperWM (its `home` dispatcher). The shell asks for it with `Host::dispatch("home", "show
OUTPUT")`, `"hide OUTPUT"` and `"toggle OUTPUT"` (§5), and reads the state back from `Event::Home` and `OutputInfo::home`;
`ShellState::home_screens` and `home_entered` are those events' mirror. When HyperWM ends home by itself (an
overview launch, a navigation outcome), the shell learns it from the same events, so it keeps no state of its own that
could disagree.

## 4. The embedded binary (unit `shell-embed`)

### 4.1 Start and command line

The command line is HyperWM's (`start-hyperwm` always passes `--watchdog-fd` first), with one intercept: a first
argument `ipc` runs `hypertk::ipc::run_cli("hyper-shell", rest)` and exits without touching the compositor
(`hyper-shell ipc shell drawer`, `ipc call ...`, `ipc show`; its exit codes). `--version` and `--help` are HyperWM's;
the shell's own version is `hyper-shell ipc shell version`. Otherwise `main` installs HyperTK's logger
(`hypertk::core::log::init()`: stderr, filtered by `HYPERTK_LOG`; HyperWM itself never installs a `log` logger, so
without it every shell and HyperTK log line would be lost), checks that no other shell runs (§4.3), and calls
`hyperwm_compositor::main::main(args, Some(factory))` with `factory = hyper_shell::embedded::shell_factory(loop_driver)`.

The factory's `StartFn` (`embedded/start.rs`) builds the shell (shell root, services, IPC socket, settings library),
taking the app from the embedded backend; SIGTERM and SIGINT are HyperWM's.

### 4.2 Loop driver

`crates/hyper-shell/src/loop_driver.rs` implements `hypertk::embedded::LoopDriver` on HyperWM's
`hyperwm_compositor::managers::event_loop::event_loop_manager::G_EVENT_LOOP_MANAGER` (`do_on_readable`,
`EventLoopTimer` via `add_timer`). HyperTK uses it only while the compositor answers the 1.5 `Host::watch_fd` and
`add_timer` with `NotSupported` (EMBEDDED §5.3). It follows the trait's rules: every wake runs as
`hyperwm_compositor::embed::isolation::call_shell(|_| wake())` (an isolated shell call: in-call flag, events queued,
restart on panic, no compositor crash report); a wake that would run while a shell call runs
(`isolation::in_shell_call()`) is deferred with a zero `EventLoopTimer` instead of being dropped; the descriptor is
duplicated (`rustix::io::dup`) before `do_on_readable` takes ownership; the returned guard removes the readable waiter
or the timer when dropped.

As built: the crate has no `hyperwm-utils` dependency, and an `EventLoopTimer` can only be shared with
`hyperwm_utils::memory::make_shared`, so the driver uses no `EventLoopTimer`: a deadline is a timerfd of its own
(monotonic, `rustix::time`) read through `do_on_readable` like any descriptor. The deferral is a timer source as well,
never the manager's `do_later`: that is a Wayland idle source, and `dispatch_idle` runs the idle sources added from
inside one in the same pass, so a deferred wake that defers again (HyperTK re-arming a descriptor that is already
readable, or a deadline already past) would keep the compositor from ever reaching `epoll_wait`. A deferral is a
timerfd still disarmed when `do_on_readable` sees it (that call runs the callback at once only for a readable
descriptor) and armed for one nanosecond right after, so the deferred wake runs after the loop's next `epoll_wait`,
with the clients' requests of that iteration; the guard removes its waiter. The behaviour is the rule's: never
dropped, never inside a shell call, and the loop keeps polling.

### 4.3 Another instance

Only one shell runs per session. When another shell answers on the shell's IPC socket, the second binary runs the
compositor without the shell and logs `hyper-shell: another hyper-shell is running; the compositor runs without the
shell` on stderr: the binary is HyperWM, and refusing to start would kill a session that was started by mistake. (The
client binary used to exit with 1.) A shell object whose IPC socket is taken after the check fails its `StartFn` with
`AddrInUse` (logged).

## 5. Behaviour per event (unit `shell-embed`, `embedded/events.rs`)

| event | the shell does |
|---|---|
| `Overview { output, Opened }` | close the drawer, shade, power menu and the home overlay on that output; hide the keyboard |
| `Overview { output, Closed { launched: true } }` | leave home on that output (as on window activation) |
| `Overview { Closed { launched: false } }` | nothing |
| `Navigation { output, outcome }` (any) | hide the on-screen keyboard; close an open overlay on that output; `Home` raises nothing (HyperWM's since 1.4) |
| `Home { output, Entering }` | `set_keyboard_focus(Some(desktop element of that output))` |
| `Home { output, Leaving }` | the desktop of that output lets the keyboard go (through HyperTK's backend, below) |
| `Home { Entered / Left }` | update the home state the dock and desktop read |
| start and restart | read `OutputInfo::home` for every output; outputs that are home behave as after `Entered` |
| `BellSound(Default | File)` | play it (§7.7): followed by `core::bell::follow`, which the embedded input-method adapter holds; `embedded/events.rs` does not handle it (the bell would ring twice) |
| `LockChanged` | lock module (§7.5) |
| `IdleTimeout`, `IdleChanged` | idle policy (§7.6) |
| `TabletModeChanged` | tablet mode and orientation consumers (§7.8) |
| `TextInputChanged` | on-screen keyboard (§7.3) |
| `Output*`, `Window*`, `Workspace*` | through the services (§7.1, §7.2) |
| `Custom { .. }` | ignored |

As built (`embedded/events.rs`): on `Opened` the shell closes the drawer, the shade and the power menu of that output,
and the home overlay's item menu and folder panel there (`ShellContext::home_overlay_close`, which the output's
`HomeOverlay` follows; an icon drag in progress and the uninstall dialog stay as they are, the drag ending with the
finger and the dialog waiting for its answer); `Closed {
launched: true }` clears the shell's own home state of that output (`ShellState::home_screens`, `home_entered`) without
a dispatch, since HyperWM moves the windows; `Home` keeps those two sets (`Entering` adds the output to
`home_screens`, `Entered` to `home_entered`, `Leaving` and `Left` remove it from both). The shell makes no
focus call on `Entering`: at `Entered` the wallpaper's desktop window turns its keyboard interactivity to exclusive
(home has no windows in the way), and HyperTK's embedded backend gives an exclusive layer window the
keyboard with `set_keyboard_focus(Some(its element))` at its next commit (EMBEDDED §5.6); a call from the shell would
need the element id, which the backend does not expose, and would bypass the focus it tracks. The row above is met
one step later, at `Entered`. `Leaving` makes no call either (changed 2026-12-29): the desktop turns its keyboard
interactivity off, and the backend lets the keyboard go at that commit if the desktop had it, while a desktop still
home on another output keeps the focus it has. A direct `set_keyboard_focus(None)` from here went behind the backend,
which went on giving keys to the desktop that HyperWM had given back to a window. At start and on `Change::Reset` the two sets
become the snapshot's: every listed output is set from its `OutputInfo::home`, and a screen no longer listed is taken
out.

Buttons: the dock's overview button and the IPC `recents` call `Host::dispatch("overview", "toggle OUTPUT")`; the home
button calls `Host::dispatch("home", "toggle OUTPUT")`, and show-desktop asks for one output by name (below). OUTPUT
is the dock's own screen, or the screen `recents` chose (`ShellState::toggle_recents`): HyperWM's focused output may
not have followed the pointer to the shell's element that was clicked (changed 2026-12-29; before, the bare `toggle`
opened the overview on the other monitor). An app started from the shell ends home on the screen it was started from
(`HomeItems::launch(entry, action, screen)`; "" is the focused screen). As built: the frame
connects the dock's buttons to the dispatchers; any `ShellState::recents_screen` request (the IPC's
`recents`, `shell recents` through the dispatcher) is handed to the overview dispatcher and the shell's recents stay
closed; `ShellState::go_home` and `leave_home` (the IPC's `home` and `toggleHome`) ask the compositor's home for that
output by name, idempotently: `home show OUTPUT` on going home, `home hide OUTPUT` on leaving (`ShellState` itself, through the
in-process services). `set_shell_overlay` follows the frame elements that are open, in one place
(`embedded/events.rs`, `overlay_screens`): `ShellState::app_drawer_screen`, `shade_screen`, `power_menu_screen`, the
transient top bar (`transient_bars`, below) and the on-screen keyboard while it takes room in the frame
(`KeyboardState::frame_insets`: only a keyboard docked in the bottom band, never a floating one). While the flag is set
HyperWM's overview is closed and does not open, and a navigation `Home` only closes the element (`Event::Navigation`
closes the drawer, the shade, the power menu and the top bar and hides the keyboard). Dialogs, the home overlay's item
menu and folder panels and the OSD do not report it: a dialog is not the shell's to close on a gesture, the popups are
the desktop's, and the OSD is a notice. `set_output_style` follows each screen's profile in
`screen_shell.rs`.

The transient top bar (Android's immersive mode): over a fullscreen window the first one-finger pull from the top edge
shows the top bar only (`ShellState::pull_from_top`; the frame is raised over the window with the panel alone, the
band, the dock and the handle hidden, and only the bar takes input). It hides `transient_bar::HIDE_MS` (3 s) after a
touch or the pointer last left it (`Panel::held`), when the fullscreen window goes, on lock, on `close_all` and on a
navigation event. A second pull while it shows, or a tap on it, opens the shade (the shell then comes up over the window
as before). Without a fullscreen window a pull opens the shade at once. `set_output_style` follows each screen's profile in
`screen_shell.rs`.

Gestures: `embedded/gestures.rs` (unit `shell-embed`) is the single gesture router. At start it calls
`EmbeddedContext::set_gesture_handler` with a handler that, at `Begin`, returns `Pass` for gestures starting in the
bottom edge band (HyperWM's navigation), `Consume` for the shade pull (`frame/edge_pull.rs`), and otherwise asks the
hooks of §7.8 in order (keyboard, then desktop), consuming when one answers `Some(Consume)` and passing when all
answer `None`; the rest of a consumed gesture goes to the hook that took it.

## 6. Host calls the shell makes, and what it does on `NotSupported` (unit `shell-embed`, `embedded/host_calls.rs`)

| call | from | on NotSupported (logged once) |
|---|---|---|
| `dispatch("overview", "toggle OUTPUT")` | dock, IPC `recents` | nothing happens; logged at debug |
| `dispatch("home", "toggle OUTPUT")` | the dock's home button | nothing happens; logged at debug |
| `dispatch("home", "show OUTPUT")`, `dispatch("home", "hide OUTPUT")` | show desktop, the IPC's `home`, `toggleHome` and `leaveHome` (`ShellState::go_home` and `leave_home`, through `host_calls::set_home`) | nothing happens; logged at debug |
| `set_output_style(output, Some(style))` | screen profile on start and every change; `None` on shutdown | ignored |
| `set_shell_overlay(output, open)` | drawer, shade, power menu, the transient top bar and the keyboard in the frame open and close | ignored |
| `set_keyboard_focus` | home Entering/Leaving, text fields | desktop does not take keys |
| `register_dispatcher("hyper-shell", ...)` | start | dispatchers unavailable, IPC unchanged |
| `lock`, `unlock` | lock (§7.5) | locking fails visibly (no fake lock) |
| `add_idle_timeout`, `inhibit_idle`, `uninhibit_idle`, `notify_activity`, `set_output_power` | idle policy (§7.6) | policy inactive or no display power |
| `set_gamma`, `set_ctm` | night light, screen effects | tile and Settings show unavailable |
| `text_input_commit`, `text_input_preedit`, `text_input_delete_surrounding` | on-screen keyboard | text through `virtual_keyboard_type`, as with no field |
| `virtual_keyboard_type`, `virtual_keyboard_key` (contract 1.9) | on-screen keyboard: text and keys with no client text field, named keys and shortcuts | named keys and shortcuts through `dispatch("sendshortcut")`; text with no field dropped and logged once |
| `set_selection`, `read_selection` | clipboard: the colour picker's copy is `Compositor::set_selection` (it replaces wlr data-control) | clipboard features unavailable |
| `set_rotation_lock` | rotation tile | tile unavailable |
| `exec` | launches | `hypertk_svc_desktop::launch` in process |

Contract 1.6 adds three calls, which the shell makes (through `HyperwmState`'s and `Compositor`'s typed wrappers):

| call | from | what it feeds |
|---|---|---|
| `option(name)` (an `Option<OptionValue>`), read at start and after every `Event::ConfigReloaded` | `core/window_decoration.rs` | the decoration options `decoration:rounding`, `general:border_size` and `general:gaps_out` (rounding, border size and the outer gaps) |
| `workspace_rules()` (a `Vec<WorkspaceRuleInfo>`), read at start, on `Event::ConfigReloaded` and on `Event::OutputAdded`/`OutputRemoved` | `core/workspace_rules.rs` (the ranges of `hyper-shell-logic`'s `core::workspace_rules`) | the workspace ranges per output |
| `set_output_overrides(output, Some(OutputOverrides { layout: monocle, gaps_in: 0, gaps_out: 0 }))` on a phone-sized output, `set_output_overrides(output, None)` once the output stops being phone-sized or goes away | `frame/small_screen_layout.rs` | one window at a time and no gaps on a phone-sized output |

The overrides are the compositor's own, not a workspace rule: they are cleared again, never left behind, and the shell
does not emulate any of the three through `hyperctl` or HyperWM's IPC. The earlier "unavailable" constants, their once-logged
lines and the fallbacks they guarded (decoration options at -1, empty workspace ranges, no phone layout) are gone.

Contract 1.10 adds one call, which the shell makes:

| call | from | what it feeds |
|---|---|---|
| `set_shell_theme(ShellTheme { wallpaper, draw_wallpaper, seed_color, dark_mode, color_scheme, theme_source, theme_wallpaper, icon_theme })` (`Host::set_shell_theme`; `NotSupported("set_shell_theme")` by default) | `embedded/theme_push.rs`: once when the shell starts, then after every generation of `hyper-shell.lua` or change of `theme_wallpaper` that changes one of the values (docs/SHELL.md section 11) | HyperWM's overview, which draws with the shell's colours, dark mode and icon theme and stays on its defaults while the shell is registered without the call. On `NotSupported` the shell logs once at debug level and goes on; another error is a warning and the next change pushes again |

The cursor needs no call of the contract: the shell follows `appearance.cursor_theme` and `appearance.cursor_size` of
`hyper-shell.lua` and sends HyperWM's `setcursor THEME SIZE` command to the compositor's own request socket in process
(`host_calls::set_cursor`; headless it does nothing, and the shell does not repeat it at a reload).

All other Host calls are made by HyperTK (EMBEDDED §6.4).

## 7. Modules on the embedded backend

### 7.1 Services (unit `shell-state`)

`HyperwmState` gains an `Embedded` backend over `hypertk_svc_embed::Compositor` (`HyperwmState::embedded(compositor)`;
`HyperwmState::connect` picks it by itself while HyperTK's embedded app runs on the thread, so the context needs no
change). As built:

- **Props.** `monitors`, `focused_monitor`, `workspaces`, `clients`, `monitor_places`, `fullscreen_modes`,
  `active_workspace_names`, `client_states`, `monitor_states` are read from the model (outputs that are enabled; the
  windows in the service's stacking order) and kept current from its subscription, before the matching raw event goes
  out. New props, filled by both backends: `active_window` (the address in `ClientInfo::address`'s form) and `submap`.
  The model carries no home windows: home is HyperWM's. Mapping notes: a workspace's number is the contract's id when it is
  positive (named and special workspaces, which carry the compositor's synthetic negative ids, give -1 and the addresses
  `name:NAME` and `special:NAME`); `hidden` is the window's minimized flag; the fullscreen mode is 0, 1 (maximized) or 2
  (the contract has no 3).
- **Raw events.** `raw_event` carries the IPC events the modules read, made from the compositor's events:
  `OutputAdded`/`OutputRemoved` as `monitoraddedv2`/`monitorremovedv2` (a removed output's name is the one from before),
  `OutputFocused` as `focusedmonv2` (with the focused monitor as of the event), `WindowOpened`/`WindowClosed`/
  `WindowFocused` as `openwindow`/`closewindow`/`activewindowv2`, `WorkspaceCreated`/`WorkspaceRemoved`/
  `WorkspaceActivated`/`SpecialWorkspaceActivated` as the v2 workspace events, `ConfigReloaded`, `Submap`, `Bell`,
  `Custom`. Events that change none of this (frames, lock, idle, text input, tablet mode, window texture updates) are
  not read at all. `WindowChanged` updates the props and gives no event.
- **Dispatch.** The shell sends HyperWM's classic dispatches (`NAME ARGUMENT`, as `hyperctl
  dispatch` takes them: `cancellongpress`, `focuswindow`, `workspace`, `focusmonitor`, `focuscurrentorlast`,
  `closewindow`, `movetoworkspace`, `movetoworkspacesilent`, `movewindow mon:NAME`, `cyclenext next|prev`,
  `fullscreen`, `togglespecialworkspace`, `event`, `exit`, `dpms on|off`, `exec`). `HyperwmState::dispatch`
  (and the batch calls) split each at its first space and call `Compositor::dispatch(name, argument)`.
- **Options and rules.** The decoration options and the workspace rules are read through contract 1.6's `Host::option` and
  `Host::workspace_rules` (§6): `HyperwmState` gains the three calls of that table, so no request of the IPC's `j/getoption` or
  `j/workspacerules` kind is made and none answers `Unsupported`. `core/window_decoration.rs` reads `decoration:rounding`,
  `general:border_size` and `general:gaps_out` at start and again after every `Event::ConfigReloaded`;
  `core/workspace_rules.rs` reads the rules at start, on `Event::ConfigReloaded` and on `OutputAdded`/`OutputRemoved`.
  There is no probe of the input devices (§12.2). Screen effects go through `set_ctm` (§7.6, unit `shell-lock`).
- **Home.** `ShellState` has no home driver of its own and no activation gate; `go_home` and `leave_home`
  call `Compositor::dispatch("home", "show OUTPUT")` and `"hide OUTPUT"`, and `home_screens` and `home_entered` are
  written from `Event::Home` and `OutputInfo::home` by the embedded events' handler (§5), as they are public props.
- **Tablet mode.** `core/inputs.rs`'s `Inputs::tablet_mode` comes from `Compositor::tablet_mode().tablet_mode` and
  `TabletModeChanged` (and `Change::Reset`), with no file read or watched; the consumers (§7.8) only read it. The
  compositor lists no input devices, so the periodic probe does not run and touch, pointer and keyboard keep their
  defaults (touch off) unless `HYPER_SHELL_INPUT` says otherwise.

### 7.2 Toplevels (unit `shell-state`)

`ToplevelData` gains the props `minimized`, `urgent` and `background` (false at creation); the `Update` tuple of
`apply_updates` is a struct carrying them. `Toplevels::embedded(compositor)` (what `Toplevels::connect` makes) lists `Compositor::windows()`: `Window::minimized()`, `urgent()` and `background()` (the last reads
`WindowInfo::background`, contract 1.5, false until HyperWM fills it); the service trusts the host's list, so a window
is a toplevel from `WindowOpened` until `WindowClosed` whatever its `mapped` says. App id, title, `activated` (the
focused window) and `screens` (the output's name) come from the same window. Activation and closing are
`focuswindow` and `closewindow` by address (`focus_window_call`, `close_window_call`). Fullscreen goes through the dispatch translation of §7.1.
A window in HyperWM's background (closing sends a window there while HyperDE's background state is on, HyperWM's
docs/BACKGROUND.md) shows no running indicator: `Toplevels::snapshot` (the dock's windows) and `RunningApps` leave it
out. Starting its app again brings its background windows back instead of a second copy (`HomeItems::launch`: the
dock, all apps, the desktop, a folder; an activation brings a background window back); the dock's "New window", a
desktop entry's actions and an entry with `X-HyperDE-StartAgain=new` always start one (`HomeItems::launch_new`).

Open limit, tracked as a HyperWM contract request: the embedded `Inputs` probe has no input device list, so touch, pointer
and keyboard keep their defaults unless `HYPER_SHELL_INPUT` overrides them (§7.1).

### 7.3 On-screen keyboard (unit `shell-media`)

Embedded: the focused text field from `TextInputChanged` / `Host::text_input` (content type, surrounding text, cursor
rectangle) shows and places the keyboard; keys commit with `text_input_commit`, preedit with `text_input_preedit`,
backspace with `text_input_delete_surrounding`; without a text field of a client, text and keys go through HyperWM's
virtual keyboard (contract 1.9). The input-method adapter API (`services/input_method.rs`) has the embedded
implementation only.

Built (unit `shell-media`): `InputMethod::embedded(&Compositor)` (what `InputMethod::connect` returns when the app is
embedded) follows `Compositor::text_input()` and the `TextInputChanged` events and gives the same props and signals as the
seat's input method: a field gaining the focus is `activated` then `done`, a changed state `done` alone (cause 0, the
input method's, when the state answers the adapter's own commit or deletion, else 1), a field of another window
`deactivated` and `done` and then `activated` and `done`, no field `deactivated` and `done`. The purpose and hints are
text-input-v3's numbers, the cursor a byte offset, the field's output (`screen`) places the keyboard on that output, and
its cursor rectangle is exposed (`cursor_rect`), but nothing reads it yet: the floating keyboard is placed by the user's remembered position and is not moved away from the field's cursor, and no preedit is shown by the keyboard (`set_preedit` is plumbed and tested only). `commitText`,
`deleteSurroundingText` and `set_preedit` call `text_input_commit`, `text_input_delete_surrounding` and
`text_input_preedit` at once (`commit()` has nothing to do); a host that refuses drops the text, and the compositor's
wrapper logs that once. Without a text field of a client, text goes through `virtual_keyboard_type` (contract 1.9):
HyperWM types it with a keyboard device of its own whose keymap holds the characters, so it reaches any client (an
Xwayland app, Chromium without an input method) and the shell's own fields, also on a machine without a physical
keyboard. Named keys and shortcuts go through `virtual_keyboard_key` (an XKB keysym name with the modifiers held); a
focused field declines Backspace, so that the keyboard deletes through `delete_surrounding`. A compositor before 1.9
(`NotSupported`) gets the earlier paths: named keys through the classic dispatcher `sendshortcut MODS,KEY,` (the
focused window, which HyperWM refuses while the seat has no keyboard device), and text without a field dropped
(`type_text` answers `false`, logged once). Shortcuts take letters and digits with `Shift`, `Control`, `Alt`, `Super`. The keyboard's windows have `z = -1` (the order the QML original's
keyboard layer rule gave, now the window's own z), and shown in tablet mode only, as before.

The input method is activated only when HyperWM sends `TextInputChanged` for a client's focused text field. Until HyperWM's
pending fix (`TextInputChanged` while a client has the keyboard focus), the event does not reach the shell for a field of a
client, so the keyboard stays hidden with no target; the rig tests of the client path (`rig_keyboard`, `rig_keyboard_desktop`,
`rig_services_p4`'s `the_input_method_reaches_a_text_client`) detect that from evidence (no `TextInputChanged` within their
timeout while `hyperctl` shows the client focused) and fail with that reason; none is weakened. Shell fields, whose focus
is the shell's own, are not affected. At debug level the adapter logs every `TextInputChanged` and every change of the
compositor's text input as "field of window W on output O, purpose P, hints H, surrounding text N bytes" (never the
text itself).

### 7.4 Wallpaper (unit `shell-media`)

Still and video wallpaper are one layer window per output on the Desktop layer with role `Wallpaper`
(`LayerWindowOptions::role`, EMBEDDED §5.4). The still wallpaper draws through the window's scene. The video wallpaper
takes frames from hypertk-video's shared-image output (`Player::add_shared_output(hdr_target)` with `hdr_target` from
`Screen::hdr()`/`color_description()`; `SharedOutput::take_frame`) and hands each one to its window with
`hypertk::embedded::set_external_image` as an `ExternalImage` (`ShellImage` with the frame's format and size,
`color` described from the frame (below), `ImageSync::Timeline { semaphore, value }`, `on_released` calling
`SharedOutput::release(slot)`): no CPU copies, HDR passthrough on HDR outputs, tone mapping otherwise. When either call
answers `Unsupported` (degraded host, no device) the wallpaper logs once and shows the still fallback through the
scene. No `OverviewBackground` element.

Built (unit `shell-media`): embedded, the wallpaper of an output is two layer windows on the Desktop layer: the first
(`hyper-shell:wallpaper`, role `Wallpaper`) draws the still image or shows the video's frames as its one external image;
the second (`hyper-shell:desktop`, created after it, so above it) is plain and holds the desktop's icons and input (and
takes the keyboard at home). HyperWM draws the first in the overview's desk tiles and keeps no other Desktop element
there, so the icons must not be in it. Home never raises the desktop over the windows. The reveal over a fullscreen window (all apps, the shade) raises the
frame's window, not the wallpaper: the frame is driven onto `SceneLayer::Raised` from `desktop_raised` and
`raise_progress` (§3), and both wallpaper windows stay on the Desktop layer.

The video backend (`wallpaper/video/embedded.rs`) makes its `VideoContext` on the compositor's device once there is one
(looked for again at every `OutputAdded`/`OutputChanged`), takes `hdr_target` from the output (`Screen::hdr()` or a PQ
`color_description()`, and the passthrough setting), gives the shared output the output's peak
(`SharedOutput::set_display_peak` with the PQ colour description's `luminances.max`), and polls
`SharedOutput::take_frame` every 8 ms while the player plays (the shared output has no callback; a paused, failed or
stopped player stops the timer). A frame becomes an `ExternalImage`: a `ShellImage` of its format and size, its colour description
(`frame_description`), `ImageSync::Timeline { semaphore, value }`, `on_released` calling `SharedOutput::release(slot)`.

The colour description comes from the frame (`SharedFrame::color`, `peak`, `hdr`), not from a fixed tag:

- `SharedColor::Pq2020` (passthrough): BT.2020 primaries, PQ, luminances min 0.005, max = the frame's peak (the
  content's peak from MaxCLL or the mastering maximum, at most the target peak the player compressed brighter content
  to), reference 203 cd/m²; the stream's mastering display, MaxCLL and MaxFALL, each luminance limited to the frame's
  peak. HyperWM takes a content's peak from MaxCLL, else the mastering maximum, else `luminances.max`, so the frames
  are shown 1:1 below the panel's peak instead of being compressed a second time (the generic
  `ColorDescription::bt2020_pq()`, max 10000 cd/m² without metadata, made HyperWM tone map every frame: dim, flat and
  desaturated).
- `SharedColor::Gamma22` (HDR content tone mapped to SDR, which the player encodes with the pure power 1/2.2): sRGB
  primaries, `TransferFunction::Gamma22`, color-management-v1's SDR levels (0.2 / 80 / 80 cd/m²).
- `SharedColor::Srgb` (SDR content): `ColorDescription::srgb()`.

The passthrough target peak is the output's: `hdr-peak-nits` 0 (the default) follows the peak of the output's HDR
colour description (1000 nits while unknown); any other value is the user's and wins. A view's `PlayerKey` holds the
output's PQ state (and its peak while the setting follows it), so a switch between SDR and HDR makes the player again
with the right path. The screensaver's players take the same path and get the same descriptions. When the host has
no device, or `add_shared_output` or `set_external_image` answers `Unsupported`, the backend logs once at info and is no
longer `usable` (`VideoBackend::usable`): the views stop covering, the player goes (the window goes back to its scene)
and the still wallpaper shows; a device that appears later makes the video cover again.

The device race at start is gone: HyperTK looks for the compositor's device at registration, before the shell's start,
and the video backend waits for a device that comes later through `EmbeddedContext::on_device_ready`. The shell then
logs "video: the compositor's device has not come yet; the video starts when it comes" and, when it comes, "video: the
compositor's device came; the video can start". "The host cannot take images yet" is only HyperTK's own line, written
when the host has no device at registration. The first frame each player hands over is logged ("video: external image
<slot> shown on <screen> (<role> video)"), and so is its 30th ("video: 30 external images handed over on <screen>
(<role> video)", `STEADY_FRAMES`), so a rig test tells a picture HyperWM does not show from a player that stalled after
its first frame. The screensaver makes its players again for the black screens when the backend becomes usable, and a
screensaver player lives only while the screensaver is shown. When the screensaver window cannot hide the cursor, it
logs "screensaver: the cursor could not be hidden: <error>; it stays drawn over the window" once per window.

The one backend serves the wallpaper and the screensaver. A player
request names its role (`PlayerRequest` with `Role::Wallpaper` or `Role::Screensaver`); the frames of a screensaver player
go to the screensaver's own window with `set_external_image`, by the same external image path as the wallpaper's, with the
same refusal rules above. When the picture still does not show, the rig tests of the video take the owner from the
shell's two lines: with the 30th frame logged, the frames reached HyperWM, which does not show them or does not
recomposite for them (`set_external_image`, a pending HyperWM fix, §12.1); with only the first frame logged, the player
stalled on the shell's side. A first frame
is taken before a queued pause stops the polling. When a player is dropped while the compositor still reads frames it was
handed, its decoder and the shared output's ring are kept until the last `ImageReleased` has come back, so no image or
semaphore is destroyed under the compositor's read.

### 7.5 Lock (unit `shell-lock`)

`SessionLock` on the embedded backend (EMBEDDED §5.7): lock calls `Host::lock`, the lock windows are `lock_screen`
elements, PAM as today, unlock calls `Host::unlock`. A restarted shell that finds `LockState::Locked` in its snapshot
shows its lock screen at once. HyperWM draws its own locked screen while no shell is registered. logind's
Lock/Unlock signals and `LockedHint` are handled as before.

Done in `lock/lock.rs` (`Lock::with_compositor`): embedded, HyperWM's IPC is not asked whether a lock would be denied
(`request_lock` goes straight to `SessionLock::lock`) and the marker file is not read: the compositor's lock state in
the snapshot is what makes a restarted shell lock at once (`Lock::lock` then asks `SessionLock::lock`, which creates the
lock windows: from the user's view the session is not locked again, but `SessionLock::lock` still calls `Host::lock`
once, so that HyperWM clears its owner-gone state, EMBEDDED section 5.7). A lock the host refuses
(`SessionLock::lock` fails, e.g. `NotSupported`), or one that ends without the shell's unlock (`finished`: the
compositor unlocked), ends the shell's lock at once (`give_up_embedded`: `locked` false, marker "0", no retry watch):
the lock screen is never shown without the compositor's lock.

Known limits: a restarted shell that finds the lock held by a client (`LockOwner::Client`, not by a shell) treats it
like a shell lock, and what then happens is the embedded `SessionLock`'s (EMBEDDED section 5.7). The unit tests go
through `SessionLock::lock` and `Host::lock` on a recording host (`embedded_app_*` in `lock/lock.rs`); the success
path in a real (headless) compositor is proven by the isolation test (`crates/hyper-shell/tests/isolation.rs`), which locks the shell
through its `shell lock` dispatcher on HyperWM's headless compositor and checks that a restarted shell finds the
session still locked. That test never unlocks, and no test runs `Host::unlock` through the shell's lock screen.

### 7.6 Idle policy (unit `shell-lock`)

The `IdleSource` and `DisplayPower` seams (`idle/source.rs`) get embedded implementations: timeouts through
`add_idle_timeout` (one per policy stage), `IdleTimeout` events, inhibitors from `IdleState` (clients' inhibitors) plus
HyperDE's (§8.3), the shell's own (`keep_awake`) through `inhibit_idle`, display power through `set_output_power`;
`notify_activity` on `SimulateUserActivity`. Night light (`set_gamma`) and screen effects (`core/screen_effects.rs`:
inversion, colour correction and extra dim as one colour matrix per output through `set_ctm`) are unit `shell-lock`'s;
both report unavailable on `NotSupported`.

As built:

- `EmbeddedIdleSource` (`IdleSource`): `watch(timeout, honor)` is one `add_idle_timeout` (`respect_inhibitors` =
  `honor`; input-only watches are supported), its `IdleTimeout` events set the watch's state, dropping the watch
  removes the timeout. `inhibitors()` lists the compositor's active client and rule inhibitors for `idle status`
  (source `compositor`); the compositor honours them itself, so they are not in the policy's gate. A host without idle
  timeouts makes each stage log a warning and arm nothing. `EmbeddedDisplayPower` calls `set_output_power` on every
  enabled output; `available()` is false once the host answered `NotSupported`. `IdleSource::notify_activity` (default:
  nothing) is `Compositor::notify_activity` here.
- `IdlePolicy` takes both when `hypertk::embedded::current()` is set. `idle_since`, `idle_seconds()` and
  `track_idle_time()`: one extra watch of one settings-second (input only where supported) that tells how long the
  session has been idle, armed when something asks (§8.1); `simulate_activity()` is `SimulateUserActivity`: the
  compositor is told, the stages resume and the screensaver is hidden (the lock stays).
- `core/keep_awake.rs`: embedded, no surface; while on, one `inhibit_idle("Keep awake")`, given back when off.
- `core/night_light.rs`: embedded, `Backend::Embedded`: per enabled output with a gamma table
  (`OutputInfo::gamma_size`) the ramp of `GammaRamp::from_temperature` through `set_gamma`, `set_gamma(output, None)`
  when off; unavailable without such an output and after `NotSupported`; no CTM fallback (the output's one CTM is the
  screen effects').
- `core/screen_effects.rs`: embedded, the matrix is `ctm_plan(effects)`: `screen_shader::linear_matrix` (the
  correction, then extra dim, on linear light) for every enabled output that takes a matrix (`ctm_supported`) and is in
  sRGB mode (`OutputInfo::color`, read as HyperWM's `colorManagementPreset` "srgb" is: sRGB primaries, named or as
  chromaticities within 1e-3 of sRGB's, which is how the compositor describes its sRGB mode, and the sRGB, gamma 2.2 or
  BT.1886 transfer); it is sent again whenever the set of outputs changes (an output added, enabled or in another colour
  mode), as the shader text does not name the outputs while every one is sRGB; the identity (`set_ctm(output, None)`) on the others
  once something was sent. Two effects cannot be drawn with a CTM and are left out, never faked, and named in
  `ScreenEffects::limits`: colour inversion (an affine map on the encoded colour; a 3x3 matrix has no offset) and a
  correction whose matrix has a negative component (the compositor refuses those, as its CTM protocol does).
  Unavailable after `NotSupported`. The tiles of inversion and colour correction (`shade/tiles`) keep their state as the
  settings say and, while `limits` names their effect, show "Not available here" as their secondary label in place of
  the mode (integration). An output that is not in sRGB
  mode is left as it is and logged once at info (`screen effects: <name> is not in sRGB mode ...`); so is an output
  without a gamma table for night light. An explicit `OutputInfo::sdr_srgb` would end the guessing (contract request).

### 7.7 Bell (unit `shell-media`)

`BellSound::File(path)` plays that file; `Default` plays the XDG sound theme's `bell` event (freedesktop theme
lookup), through the shell's PipeWire playback when a decoder for the file's format exists in the workspace; otherwise
logs once at info and stays silent. Never blocks the compositor's thread.

Built (unit `shell-media`, `core/bell.rs`): `core::bell::follow(&Compositor)` subscribes to `Event::BellSound` and calls `core::bell::play(&BellSound)`; the embedded input-method adapter (`InputMethod::embedded`) holds the subscription, so the event table of §5 must not handle the event too. `play` finds the sound
as the freedesktop sound theme specification says (the theme `freedesktop`, its `Inherits`, `stereo` first, `.disabled`
turns the sound off, the names `bell-window-system` (the event HyperWM asks for) then `bell`, each shortened at its dashes)
and hands the file to a `Player`, which starts playing and returns. The format is taken from the extension; the first file
in a format the player supports is played. The workspace has no audio decoder (`Cargo.lock`) and hypertk-pipewire has no
playback stream, so the shell's player supports no format: the bell logs once at info that it stays silent, and plays
nothing, until a decoder and a stream exist. A disabled or missing theme sound is silent without a log line.

### 7.8 Tablet mode, orientation, gestures, screen profile (unit `shell-media`)

Tablet mode reaches the shell through `Inputs::tablet_mode` (unit `shell-state`, §7.1); unit `shell-media`'s
consumers read it (keyboard mode, the rotation tile) and `core/auto_rotate` does not read the accelerometer when
embedded (HyperWM rotates). Gestures arrive through the router of §5 (`embedded/gestures.rs`, unit `shell-embed`),
which calls two hooks unit `shell-media` provides (frozen signatures):
`crate::keyboard::embedded_gesture(&GestureEvent) -> Option<InputDisposition>` (the keyboard handle drag) and
`crate::wallpaper::embedded_gesture(&GestureEvent) -> Option<InputDisposition>` (the desktop's own gestures);
`None` means "not mine". `GestureEvent` and `InputDisposition` are `hypertk::embedded::contract::gesture::GestureEvent`
and `hypertk::embedded::contract::InputDisposition`. The
screen profile (density, frame radius, touch-first) goes to `set_output_style`
per output on start and every change (§6).

Built (unit `shell-media`). Rotation: `AutoRotate::embedded(&Compositor)` (what `AutoRotate::new` makes when embedded) reads
no file and no accelerometer: `available` is `orientation_available`, `isOn` is not `rotation_lock`, `active` is tablet mode
with both, from `Compositor::tablet_mode()` and `TabletModeChanged`; the tile's switch calls `set_rotation_lock` (on now:
lock), and a host that answers `NotSupported` makes the tile unavailable. The keyboard reads `Inputs::tablet_mode` as before.
Gestures: both hooks answer `None` for any gesture that is not theirs. The keyboard's takes
a one-finger touchscreen gesture (a long press, a swipe, an edge swipe that is not the bottom's) that begins on the floating
keyboard's handle (`origin` inside the handle's rectangle on the output of the keyboard's window), drags the keyboard by the
gesture's `offset` and settles it at `End` (remembered, as the pointer drag does) or puts it back at `Cancel`, and answers
`Consume` to every step of that gesture. The desktop's takes a one-finger touchscreen long press that begins where the
desktop shows (the output is home, or no unminimized window of a workspace shown on the output covers the point) and every
step of it, so that HyperWM does not turn it into a right click.

## 8. D-Bus with HyperDE (unit `shell-lock`)

`services/hyperde.rs` serves the bus name `org.hyperde.Shell` on the session bus through `hyperde-dbus` while the
`Lock` module lives (`HyperdeShell::serve_session`, made by `Lock::new` when the context has an app; a name another
shell owns is left alone). The service therefore depends on the `Lock` module: with `HYPER_SHELL_MODULES` lacking `Lock`
nothing serves `org.hyperde.Shell` (the module list is not this unit's to change; a module of its own would remove the
dependency). `Lock::new` also creates the idle policy singleton early, which the service needs. The interface handlers
are `Send + Sync`: they read snapshots the main thread keeps and pass requests to it through a `Forwarder`; nothing
blocks.

### 8.1 ScreenShield

The shell serves `org.hyperde.Shell.ScreenShield` through `hyperde-dbus` (path dependency into HyperWM's repository):
`Lock` (the lock module locks), `Unlock` is refused unless authenticated (the interface's own semantics), `GetActive`
and `ActiveChanged` from the lock state, `GetSessionIdleTime` and `SimulateUserActivity` from the idle policy.

As built (the interface has no `Unlock`; `hyperde-dbus`'s `ScreenShieldHandler` is `Lock`, `GetActive`, `SetActive`,
`GetActiveTime`, `GetSessionIdleTime`, `SimulateUserActivity`): `Lock` is `ShellState`'s lock request (the lock
module's, as the IPC `shell lock`); `GetActive` and `ActiveChanged` are "the lock screen or the screensaver is up",
`GetActiveTime` counts seconds since then; `SetActive` shows or hides the screensaver through the idle policy (answers
true, and false without forwarding while the policy is not running, as with no Idle module);
`GetSessionIdleTime` is `IdlePolicy::idle_seconds` (the policy is asked to track it when the service starts;
0 while the Idle module does not run; it comes from one extra one-second idle watch, so it is exact to about a
second, until the host offers an exact idle time: contract request `Host::idle_time`, which this will use first);
`SimulateUserActivity` is `IdlePolicy::simulate_activity`.

### 8.2 EndSessionDialog

`org.hyperde.Shell.EndSessionDialog`: `Open(type, timestamp, seconds, inhibitor paths)` shows the shell's end-session
dialog (log out, restart, power off) with the countdown and the inhibitors listed; the confirm and cancel signals as
the interface defines; `Close`.

As built, following the interface (`data/org.hyperde.Shell.EndSessionDialog.xml`, which has no timestamp):
`Open(action, seconds_to_stay_open, inhibitors)` with action 0 logout, 1 shutdown, 2 reboot, 3 suspend. The
inhibitor objects' `AppId` and `Reason` are read from HyperDE's session manager and listed one line each in the
dialog (`dialogs/end_session_dialog.rs`); the dialog counts down `seconds_to_stay_open` and confirms when it runs out
without inhibitors, with inhibitors it waits for the user. The answer is `ConfirmedLogout`, `ConfirmedShutdown`,
`ConfirmedReboot` or `ConfirmedSuspend` (Cancel, Escape and a press outside the card are `Canceled`), then `Closed`;
`Close` gives `Closed` alone, also when the dialog is not up yet because the inhibitors of an accepted `Open` are
still being read (the dialog then never shows); a second `Open` replaces the content of the dialog that shows. While the session is locked
no dialog opens (the lock surfaces cover the overlay layer): the call counts as cancelled (`Canceled`, `Closed`), so
that HyperDE does not wait. The coordinator is `dialogs/end_session.rs`.

### 8.3 Inhibitors

When `org.hyperde.SessionManager` is on the session bus, the idle policy reads its `Inhibitor` objects (idle flag) and
follows their changes; the ScreenSaver listener of P5 stays for sessions without it (serving the names only when
nobody owns them). Tests use a private bus (`hypertk_dbus::testing::PrivateBus`).

As built: `InhibitorFollower` (`services/hyperde.rs`), started by the ScreenSaver listener's claim (the policy's
start) on the same bus: `GetInhibitors` and the objects' properties when the name appears, `InhibitorAdded` and
`InhibitorRemoved` afterwards, the list emptied when the name goes. Those with `InhibitFlags::IDLE` are in
`ScreenSaverService::hyperde_inhibitors` (the object path as `peer`), count in the policy's gate like the listener's
own, and are listed in `idle status` with the source `hyperde`. Known limit: an `InhibitorRemoved` that arrives while
that inhibitor's properties are being read is noted (`ReadGuard`) so the object is not listed again; the unit test
covers that bookkeeping, not a live signal arriving mid-read (the test session manager cannot delay `GetAll`).

## 9. Dispatchers and Settings (units `shell-embed`, `small`; settings application: fleet 5)

**The `hyper-shell` dispatcher.** The shell registers one dispatcher, `hyper-shell`, whose argument is an IPC call
(`TARGET FUNCTION [ARGS]`, the same as `hyper-shell ipc`). `embedded::DISPATCHERS` is
`hyper_settings::shell_dispatchers::SHELL_ACTIONS`: the list is data in hyper-settings (dispatcher, argument, label:
one per IPC function a binding makes sense for) and holds `shell drawer`, `shell toggleHome`, `shell recents`, `shell
shade notifications`, `shell shade quickSettings`, `shell power`, `shell lock`, `shell close` and `settings toggle`.
The shell does not push the list to the application any more: `hyper-settings` is a separate process, and it offers
the actions whose `TARGET FUNCTION` the running shell's `ipc show` lists (so a list never offers an action the shell
does not have, and a settings window with no shell running offers none). The binds' and gestures' `dispatcher` field
takes a classic name or `hyper-shell`, which HyperWM knows only while the shell registers it. The bindings and gestures
pages' list rows (each still the list's own row: its key is the row's id) carry a picker "Add a shell action" below
the list (it appends an entry with the dispatcher `hyper-shell` and the argument; the bindings page also asks for the
keys, the gestures page for the fingers and the direction). Settings side:
`hyper_settings::shell_dispatchers::{SHELL_DISPATCHER, SHELL_ACTIONS, build_binds, build_gestures, offers_actions}`;
the list entries' own editor (`controls/dict_list.rs`) keeps its plain text field for `dispatcher`, which still takes
any name. The dispatcher sends its IPC call to the shell's own socket without blocking (the server runs on the same
thread) and answers success once the request is written; an error in the server's answer is logged when the loop reads
it. That non-blocking sender is the reusable helper `embedded/ipc_async.rs`, which the settings target uses too.

**The `settings` IPC target.** `settings` has `open`, `openWithToken`, `toggle` and `close`; each answers `''` once
the request is sent. The shell never answers "no page X": it runs on HyperWM's thread and must not block on another
process (a wait would deadlock with hyper-settings' own Wayland roundtrip), so `hyper-settings` shows an unknown target
itself. Opening starts `hyper-settings` as a detached process of its own session (`hypertk_svc_desktop::Process::spawn`,
the token in `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID`), forwarding the xdg-activation token of a caller that has
one. The program is `hyper-settings` next to the shell's own executable first (the install layout and a
cargo target directory), then `PATH`; the dev hook `HYPER_SHELL_SETTINGS_PROGRAM` overrides both (rigs point it at a
stand-in). `toggle` and `close` are forwarded to the application's own IPC server (`toggle`, `close`) through the same
non-blocking sender; `toggle` starts the application when no server answers. The shell cannot mint an activation token
of its own (§12.2).

**The settings application.** `hyper-settings` is the application itself (docs/SETTINGS.md section 12): its own
window, services and IPC server (`hyper-settings`, single instance: a second start forwards `openWithToken` and the
search to the running one and exits), fonts from `<executable's directory>/../share/hyper-shell`. Opening an already
running application raises it. Housekeeping that must run with the session stays in the shell's process
(`hyper_settings::pages::system::housekeeping::start_with`, with the policy read from the `privacy` keys of
`hyper-shell.lua`); the shell itself follows `appearance.icon_theme` of `hyper-shell.lua`.

## 10. Isolation and the rig (unit `shell-embed`)

`panic = "unwind"` is stated for every profile of the workspace. `crates/hyper-shell/tests/isolation.rs`
never runs the shell in the test runner's own process: its one test re-executes the test binary
(`std::env::current_exe()`, `--exact <name>`, `env_clear()`) as a child with a marker variable, and the child does
the work. The parent starts a private `dbus-daemon` (`hypertk_dbus::testing::PrivateBus`) for the session bus and
another for the system bus, waits for the child and stops both by PID. The child's environment: private
`XDG_RUNTIME_DIR`, `HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` under `CARGO_TARGET_TMPDIR`;
`DBUS_SESSION_BUS_ADDRESS` and `DBUS_SYSTEM_BUS_ADDRESS` pointing at the private buses (so logind, UPower,
NetworkManager and dconf never reach the real ones); `HYPER_SHELL_MODULES` limited to the lock, the IPC and the
dispatchers; `HYPER_SHELL_TEST_PANIC=1`; no `WAYLAND_DISPLAY`, no PipeWire socket. In the child, HyperWM runs in
process headless (as HyperWM's `tests/embed_isolation.rs` does, never a DRM card, a VT or a seat) with the shell's factory, locks, injects a panic (a test-only IPC call `debug panic`, compiled only with
`cfg(test)` or the `HYPER_SHELL_TEST_PANIC` environment variable read at start), and checks that the shell restarts
(`registration::restarts()`), that the lock state stays `Locked`, and that the shell's dispatcher is registered again.
As built: the child locks with the dispatcher call `shell lock` and pumps shell calls until the lock state is
`Locked`; `debug panic` through the dispatcher panics inside the dispatcher call itself (an isolated shell call), and
the IPC target `debug` with `panic` is registered only when the variable is set (or in unit tests).

**Restarts.** HyperWM restarts a panicking shell in process, rate-limited by its `RestartPolicy` (5 restarts per
60 s; `hyperwm/crates/embed/src/shell.rs` in the sibling checkout). HyperWM's own "the shell panicked" line is not visible in
its log, so the restart shows only in HyperTK's log line (the logger `main` installs, §4.1) or in `restarts()`; tests
cause at most 4 panics per rig.

**The whole shell's start** (integration): `crates/hyper-shell/tests/embedded_start.rs` runs every module
(`HYPER_SHELL_MODULES` unset) in the same private child environment on HyperWM in process, with no backend, no output
and no Vulkan device. It checks the registration (name, contract version, features `scene` and `lock_screen` without
`notifications` and `window_effects`, the compositor's restart policy, the shell's dispatcher with origin `Shell`),
events of the overview, home, tablet mode and configuration taken without a restart, the compositor running the
shell's dispatcher (`shell drawer`, `shell close`; an unknown IPC call is logged, not failed: calls are fire and
forget), the shell's own `Compositor::dispatch` reaching a probe dispatcher the child registers in HyperWM's registry,
the lock through `shell lock`, fifty further shell calls without a device or frame clock, and in the parent, from the
child's log, that HyperTK logs the missing device exactly once and that nothing panicked. The tests of these two
files stay in process: `hyperwm_compositor::main::main` asks for the DRM backend when one is available, and no
headless-only switch exists. Since integration HyperTK removes its image loader when the embedded app drops
(HyperTK `docs/EMBEDDED.md` section 7.4), so the children's `process::exit` is no longer needed; it stays as a guard.

**The rig.** The binary itself runs only in the rig: HyperTK's rig starts a private headless labwc and nests the
compositor in it (`RigOptions::compositor`, the program run in place of `hyperwm`, with the same monitors rule, the
rig's configuration, the instance signature wait and the output creation as plain HyperWM). Each shell rig test
starts a fresh rig inside the test process (`tests/common::start_shell_with`): measured 1.3 s to start and 0.7 s to
stop per shell start. The rig tests no longer run under an outer `cargo xtask rig run`; hyper-screenshot's and
hyper-dialog's rig tests keep it, with plain HyperWM (SHELL.md section 17). HyperWM always tries DRM through libseat
first, so the compositor runs only nested, with `LIBSEAT_BACKEND=seatd` and a `SEATD_SOCK` that does not exist.

**Seeing the shell's windows.** `hyperctl layers` cannot list embedded elements, so HyperTK's
`EmbeddedContext::elements()` returns a snapshot (output, `SceneLayer`, window name, rectangle, visible, z,
`lock_screen`) and the shell's `debug` IPC target has `layers`, which prints it as JSON in the shape of `hyperctl
layers` (levels Desktop 0, Panel 2, Raised and Overlay 3; the namespace is the window's name, for example
`hyper-shell:frame`). `tests/common::layers()` reads it. HyperDE's layer rules do not apply to the embedded shell and
are not part of the rig. The `debug` target has three more calls: `decoration` (the windows' rounding, border size and
`gaps_out` as the shell read them through `Host::option`, -1 for an option the host does not answer, as JSON
`{rounding, borderSize, gapsOut}`), `workspaceRules` (the ranges per monitor from `Host::workspace_rules`, as JSON
`{MONITOR: {first, last}}`; both answer `{}` when nothing is registered, headless) and the test-only `panic`.

## 11. Files per unit (fleet 4, historical)

Fleet 4's ownership, kept for the sections that cite unit names. Fleet 5 moved some of these files: the embedded
binary's `main.rs` and `loop_driver.rs` now live in crate `hyper-shell` (the separate embedded crate is removed), and
`src/cli.rs`, `src/core/home_windows.rs`, `src/navigation/**` and `src/recents/**` are removed.

| unit | owns |
|---|---|
| shell-embed | `src/main.rs`, `src/loop_driver.rs`, `crates/hyper-shell/src/embedded/**` (including `gestures.rs`), `src/settings_app.rs`, `src/dock/**`, `src/home/**`, `src/frame/**`, `src/core/screen_profile.rs`, `src/shell.rs`, `src/screen_shell.rs`, `src/ipc.rs`, `src/context.rs`, `src/context/**`, `src/app_drawer/**`, `src/shade/shade*.rs` (open/close wiring only), `src/power_menu/**`, this doc §2–6, §9 (shell side), §10 |
| shell-state | `src/services/hyperwm.rs`, `src/services/toplevels.rs`, `src/core/running_apps.rs` (only a compile fix forced by the `ToplevelData` change), `src/core/shell_state.rs`, `src/core/workspace_rules.rs`, `src/core/window_decoration.rs`, `src/core/inputs.rs`, this doc §7.1–7.2 |
| shell-lock | `src/lock/**`, `src/idle/**`, `src/screensaver/**`, `src/core/keep_awake.rs`, `src/core/keep_awake/**`, `src/core/night_light.rs`, `src/core/night_light/**`, `src/services/logind.rs`, `src/services/logind/**`, `src/services/hyperde.rs` (stub, declared in `services/mod.rs`), `src/dialogs/end_session*.rs` (new), `src/dialogs/mod.rs`, `src/core/screen_effects.rs`, `src/core/screen_effects/**`, this doc §7.5–7.6, §8 |
| shell-media | `src/keyboard/**`, `src/services/input_method.rs`, `src/wallpaper/**`, `src/core/auto_rotate.rs`, `src/core/auto_rotate/**`, `src/services/audio.rs`, `src/services/audio/**`, `src/core/bell.rs` (stub, declared in `core/mod.rs`), this doc §7.3–7.4, §7.7–7.8 |
| small | `crates/hyper-settings/src/shell_dispatchers.rs`, `crates/hyper-settings/src/pages/desktop/compositor/{bindings,gestures}.rs`, `crates/hyper-shell/src/core/theme.rs`, this doc §9 (settings side) |

Shared files with one line each for another unit: none (the module declarations of `services/hyperde.rs` and
`core/bell.rs` are already in place); a unit that needs a line in a file it does not own asks the integrator in its
open issues.

Out of fleet 4 (plan 4.24 collision 7, a later fleet): the dock's visible-window count in `core/running_apps.rs` and
`next_window` preferring visible windows in hyper-shell-logic's dock model.

## 12. Gaps

What the embedded-only shell does not do, and why. Nothing here is emulated or pretended: each item is an error, a
log line or a skip that names its reason. Where a rig test pins the behaviour, it is named.

### 12.1 Contract 1.6 and `hyperctl keyword`: adopted, and what waits for HyperWM

Contract 1.6 is adopted (§6): `Host::option` with `Event::ConfigReloaded` feeds `core/window_decoration.rs`,
`Host::workspace_rules` feeds `core/workspace_rules.rs`, and `Host::set_output_overrides` gives a phone-sized output the
monocle layout without gaps (`frame/small_screen_layout.rs`), cleared when the output stops being phone-sized. Nothing of
this is logged as unavailable any more. `hyperctl keyword` is used by two clients, not by the shell: hyper-screenshot's scroll
capture (SCREENSHOT.md section 7) and hyper-settings' Displays preview (SETTINGS.md section 5.5).

| gap | where | reason |
|---|---|---|
| Settings writes HyperWM's options into `hyperwm.lua` only, apart from the Displays preview; without a HyperWM that answers its reports the HyperWM controls are insensitive and show "HyperWM is not running" (SETTINGS.md sections 7.3 and 8.1). | `crates/hyper-settings/src/compositor.rs`, `data/store.rs` | a write that persists is the file's, which HyperWM reloads by itself; `keyword` is never saved and is used only for the preview |

What the rig shows failing for a reason outside this repository, pending fixes in HyperWM (another session; the tests state
the reason from evidence and stay failing until the fixes land, none is weakened):

| gap | where | reason |
|---|---|---|
| The input method is not activated for a client's text field: `TextInputChanged` never reaches the shell while a client has the keyboard focus (the keyboard state stays `shown: false`, no target). | `services/input_method.rs` (wired on both sides); `rig_keyboard`, `rig_keyboard_desktop`, `rig_services_p4` (`the_input_method_reaches_a_text_client`); HyperWM `crates/compositor/src/embed/text_input.rs` | pending HyperWM fix: forward `TextInputChanged` with keyboard focus for clients (§7.3) |
| HyperWM's "embed: shell ... panicked, restarting it" line is not in `hyperwm.log` although the restart happened: the file is not flushed while HyperWM runs. | `rig_restart.rs`; HyperWM `crates/compositor/src/embed/registration.rs` | pending HyperWM fix: flush `hyperwm.log`; the test states it when the file has no `embed:` line while HyperTK's restart line is present |
| An external image may still not show (video wallpaper, screensaver video) after the shell has the device and keeps handing the frames over. The wallpaper's h264/h265/av1 and HDR-output tests and the screensaver's HDR test showed external images working in this fleet's unit runs; the screensaver's `the_video_plays_on_the_real_gpu` showed a frozen picture after the handover in some runs. | `wallpaper/video/embedded.rs`; HyperWM `crates/compositor/src/embed/render.rs`; HyperTK `embedded/elements.rs` | kept as a guard: the video rig tests take the owner from the shell's log lines "video: external image <slot> shown on <screen> (<role> video)" and "video: 30 external images handed over on ..." (§7.4): both present means HyperWM does not show the frames or does not recomposite for them (pending HyperWM fix: `set_external_image`); only the first means the shell's player stalled |
| A configured output mode whose logical size is not integral at its scale is never reached (1280x720 at 1.5 settles at 1.6), and `availableModes` of a 1280x720 output lists only 1920x1080@60. | HyperTK `xtask/src/rig.rs` (the output wait); the rig's `ShellStart.outputs` | HyperWM picks the nearest representable scale; a pending HyperWM output-modes fix may change the mode list. `rig_shade`'s brightness test, which asked for 1280x720 at 1.5, now asks for 1920x1080 at 1.5 (and keeps 1280x720 at 1) |

Rig failures whose owner is not pinned yet (the tests state what was seen and name the candidates; none is weakened):

| gap | where | what is known |
|---|---|---|
| The shell's own frame requests produce no frame on the nested headless output: the quick settings pager's settle advances only when a screenshot forces a render. | `rig_quick_settings` (`the_pages_swipe_and_a_click_opens_details`), `rig_shade` (`quick_settings_pages_and_the_bluetooth_details`) | HyperTK's `Backend::render` keeps an output in `frames_requested` when `RenderOutcome::needs_frame` is set and relies on HyperWM's `schedule_frame_reason(Animation)` (its `embed/render.rs` `apply_outcome`); `request_frames` skips such an output. Either HyperWM's nested backend does not render on that request or the bookkeeping stays set: a log on each side during the settle decides it |
| Once the video wallpaper is switched on in Settings (no video file), presses on the settings window no longer reach it: the window gets the pointer's enter but no button down or up, while the shell's only elements are the frames and their exclusion strips. | `rig_settings_desktop` (`every_page_of_desktop_opens_and_one_row_of_each_works`) | HyperTK's embedded input consumes a button only while its hover or press target is a shell window (`embedded/input.rs` `pointer_button`); HyperWM offers every pointer event to the shell first and ends a shell grab on a press outside it. The next step is a log of the button's disposition and target in HyperTK |

Building a screen's windows or a module that takes 250 ms or longer is logged ("building the module Screensaver took
751 ms"): inside HyperWM the start runs on the compositor's thread, which answers nothing meanwhile. In the integration
run (67 starts at low load) the start took 0.19 s on average and the only step over 250 ms was the Screensaver module
(6 starts, 266 to 751 ms); under heavy load the units saw starts block the compositor for up to about 5 s, long enough
for the rig's `hyperctl output create` to time out.

### 12.2 Other gaps

| gap | where | reason |
|---|---|---|
| Input device kinds (touchscreen, pointer, keyboard present) are unknown: touch-first profiles use the defaults or `HYPER_SHELL_INPUT`. | `core/inputs.rs` (the device probe is removed) | contract 1.6 has `keyboard()` but no device list (`../hyperwm/crates/embed/src/host.rs`) |
| On-screen keyboard: hardware-key text in shell fields lacks compose and some two-key keysyms; preedit is not shown. (Text with no focused text field goes through HyperWM's virtual keyboard since contract 1.9.) | `services/input_method.rs`; HyperTK `hypertk-input` and `docs/EMBEDDED.md` | HyperTK's embedded input has no compose |
| Screen effects: colour inversion and corrections whose matrix has a negative component cannot be drawn; night light has no CTM fallback on an output without a gamma table (the rig's headless outputs nested in a compositor have none: `gamma_size` 0, so the night light test states that and does not pretend). | `core/screen_effects.rs`, `core/night_light.rs` | 1.6 offers `set_ctm` (no offset, no negative components) and `set_gamma` only; the output's one CTM belongs to screen effects |
| The bell stays silent. | `core/bell.rs` | the workspace has no audio decoder and no playback stream (§7.7); unrelated to the client split |
| Cursor theme and size from GNOME's keys reach HyperWM only while hyper-settings runs; after a HyperWM reload with Settings closed nothing reapplies them. | `crates/hyper-settings/src/compositor.rs` (`builtin_effects` "cursor") | `setcursor` exists only as an IPC command of HyperWM, not as a Host call, and the embedded shell has no IPC client; the application logs once that the setting applies while it runs |
| `settings open` cannot answer "no page or key X" to its caller; it answers `''` once sent and hyper-settings shows the unknown target itself. | `settings_app.rs`, SETTINGS.md section 12.1 | a design consequence: the shell runs on HyperWM's thread and must not block on another process (§9) |
| The shell cannot mint an xdg-activation token for the settings window it opens from the gear or the dispatcher; raising works through hyper-settings' own HyperWM IPC `focuswindow` (a forced focus); only a client caller's token is forwarded. | `../hyperwm/crates/embed/src/host.rs` (no token call); `crates/hyper-settings/src/frame/window.rs` | 1.6 has no activation-token call (`Host::exec`'s token is an exec-rule token); no function is lost |
| Touch gestures cannot be driven in the rig: bottom-edge swipes, the handle, the overview pull, the top-edge shade pull over a fullscreen window, drawer pulls by real touch. HyperWM's own home and overview gesture outcomes are covered only by HyperWM's tests and the shell's gesture-router unit tests. | `rig_app_drawer` (lowest-part pull), `rig_frame_panel` (edge strip) | the rig has no touch device, and the shell's dev hooks that replayed touch went with the navigation and recents modules |
| Frame pacing is no longer measured in `rig_performance`. | `tests/rig_performance.rs` | the metric was a `WAYLAND_DEBUG` trace of the client's `wl_surface.commit`; the embedded shell has no Wayland connection. CPU, wakeups and memory are still measured |
| The in-process restart is rate-limited (5 per 60 s) and HyperWM's own "the shell panicked" line is not visible in its log while it runs. | `rig_restart.rs`; `../hyperwm/crates/embed/src/shell.rs` | the restart is observable through HyperTK's log line or `restarts()` (§10); the missing HyperWM line is the log flushing of §12.1 |
| A second `hyper-shell` instance runs the compositor without the shell instead of exiting with 1. | `src/main.rs`; rig test `a_second_instance_runs_the_compositor_without_the_shell` | the binary is HyperWM; refusing to start would kill a session started by mistake (§4.3) |
| Unlocking through the shell's lock screen (`Host::unlock`) stays untested end to end. | `lock/lock.rs`, `rig_lock` | pre-existing (§7.5) |
| The exit status of the shell's child processes is unknown inside HyperWM: `ProcessExit` has neither a code nor a signal (`hypertk_svc_desktop::reap` logs "waitid on a pidfd failed: No child process"). The screen recorder judges a stop the shell asked for by the file it wrote, and an unknown status without a stop is a failure ("The recorder quit (exit status unknown)"); other readers of the exit status (printers) read -1. | `core/screen_recorder.rs`; HyperTK `hypertk-svc-desktop` | HyperWM reaps every child of its process itself (`SA_NOCLDWAIT` on `SIGCHLD`, set in `hyperwm_compositor::main`), so the kernel discards the status before the shell's pidfd wait |

### 12.3 Packaging questions (outside this repository)

- `start-hyperwm --path hyper-shell` resolves the name through `PATH` (`Command::new`, `../hyperwm/crates/start/src/core/instance.rs`),
  and `/usr/lib/hyper-shell-rust/bin/hyper-shell` has no `/usr/bin` entry. HyperDE must start the shell by absolute
  path or extend `PATH`.
- `hyper-settings` finds the shared fonts only when its real executable sits next to the shell's data directory
  (`/usr/lib/hyper-shell-rust/bin` with a `/usr/bin` symlink to it) or `HYPER_SHELL_DATA_DIR` is set
  (`crates/hyper-settings/src/app/fonts.rs`; data directory convention `<executable's directory>/../share/hyper-shell`).
