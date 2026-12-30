# hyper-shell in Rust: the contract of phase P4, and the shared files of fleet 3

Version 0.0.1. Binding for the build agents of phase P4 (`p4-lock`,
`p4-keyboard-core`, `p4-keyboard-phone`, `p4-keyboard-desktop`) and, in
sections 2 and 12, for `shell-core`, who owns the crate's shared files for the
whole fleet (P4, P5 and the idle policy of `docs/SHELL-P5.md`, the owner's
newest changes of `docs/NEXT-PORT.md`, the settings application of
`docs/SETTINGS.md`). The stubs in `crates/hyper-shell/src/{lock,keyboard}/`,
`src/services/{pam,input_method,accessible_focus,logind}.rs` and
`crates/hyper-shell-logic/src/keyboard/{desktop_keys,desktop_layout}.rs` (with
the additions to `keyboard_size.rs` and `layouts.rs`) are part of this
contract: their public items (names, types, signatures, doc comments) are as
binding as this text. Where something cannot work as written, implement the
closest working form, keep the other owners' files compiling, and report it
under `contract_issues`. `docs/SHELL.md` (sections 3 to 19: conventions,
context, adapters, windows, IPC, dev hooks, logging, tests) and
`docs/SHELL-P3.md` section 3 apply unchanged, with HyperTK's `docs/API.md`
section 2 and `docs/api/hypertk.md` section 10. The reference is the QML
shell's working tree as it is now (`../hyper-shell`, uncommitted changes
included: LockScreen.qml's desktop keyboard, the keyboard's desktop layout,
docking and modifiers; the owner's notes, entries 11 and 14 to 18).

**Fleet 5 (the shell runs only inside HyperWM).** The lock and the on-screen keyboard exist on the embedded
backend only: the session lock is `Host::lock` and `Host::unlock` with the lock screen's windows as `lock_screen`
elements (docs/SHELL-P7.md section 7.5), and the input method is the compositor's text-input state with
`text_input_commit`, `text_input_preedit` and `text_input_delete_surrounding` (section 7.3 there). Where the text
below speaks of Wayland protocols (`ext-session-lock`, `zwp_input_method_v2`, a virtual keyboard, text-input-v3 clients
in the rig) or of HyperWM's IPC (`j/locked`, `j/devices`), read the embedded counterpart; the gaps (no text without a
focused field, no compose, no preedit shown, no device list) are in docs/SHELL-P7.md section 12.2.

**The owner's changes of 2026-12-30.** Backspace in a client's text field is the virtual keyboard's BackSpace key
(`InputMethod::key`), as every other named key, and not `text_input_delete_surrounding`: text-input-v1, which Chromium
speaks, applies a `delete_surrounding_text` only together with a following `commit_string`, so the deletion did nothing
at first and then deleted around the cursor with the next text typed. The deletion through the input method stays the
fallback without the virtual keyboard (`Keyboard::backspace_bytes`). On the touch keyboard a finger that goes down on
the space bar and moves `SPACE_SWIPE_START_DP` (16 dp) sideways cancels the space and moves the text cursor a character
left or right (the Left and Right keys) every `SPACE_SWIPE_STEP_DP` (12 dp) of its way, as Gboard's space-bar swipe
(`KeyboardPanel::space_swipe`); a tap still types the space.

Contents: 1 Scope, 2 Ownership, 3 Conventions, 4 Windows, 5 IPC, 6 Dev
hooks, 7 Service adapters, 8 Secrets, 9 The lock, 10 The keyboards,
11 Settings, 12 The shared files of fleet 3, 13 File mapping, 14 Logging,
15 Tests, 16 Done.

## 1. Scope

P4 ports, 1:1 (PORT-MAP section 1: the same modules, behaviour, layout rules,
constants, animations, IPC functions, dev hooks and log texts):

| QML / JS | lines | Rust |
|---|---:|---|
| `Modules/Lock/*.qml` (13) | 2,128 | `src/lock/` |
| `Modules/Lock/pam/hyper-shell` | 5 | `data/pam/hyper-shell` (written by the contract, final) |
| `Modules/Keyboard/*.qml` (9) | 1,970 | `src/keyboard/` (+ `desktop_actions.rs`, `shortcuts.rs`, `key_action.rs`: parts of `KeyboardPanel.qml` and `Keyboard.qml`, section 13) |
| `Modules/Keyboard/keyboardSize.js` (changed) | 133 | `hyper-shell-logic/src/keyboard/keyboard_size.rs` |
| `Modules/Keyboard/desktopLayout.js`, `desktopKeys.js` (new) | 263 | `hyper-shell-logic/src/keyboard/{desktop_layout,desktop_keys}.rs` |
| `tests/qml/tst_keyboard_desktop.qml` (new, 12 test functions) | 197 | the tests of those three files |

The other JS of both modules (`authFlow`, `lockGuard`, `lockLayout`,
`logind`, `pamService`, `contentType`, `floating`, `keyGeometry`,
`keyboardState`, `layouts`, `moreKeys`, `pointer`) is P0's and unchanged in
the reference: call it, never re-implement it. The Core files Lock and
Keyboard use exist (`KeyboardState`, `Inputs`, `ScreenProfile`, `Settings`,
`ShellState`, `Theme`, `Fonts`); P4 changes none of them but `Settings`
(`keyboard_modes`, section 11, applied by this contract).

New beside the QML (no counterpart): the lock comes up before the system
sleeps (section 9: the QML left that to an outside idle daemon; the Rust shell
owns the idle policy, which relies on it, `docs/SHELL-P5.md` section 10).

Not in P4: the idle policy and the screensaver (P5), which lock through
`ShellState::lock_requested` and read `ShellState::locked`; NavigationPull,
`ScreenProfile::bottom_inset` and the other P1–P3 changes
(`docs/NEXT-PORT.md`), which P4 uses.

## 2. Ownership

Whole files, one owner each; nobody edits another owner's file; a builder may
add private submodules inside its own files (`mod foo;` in `x.rs`, the file in
`src/<dir>/x/foo.rs`).

**Final, written by this contract, edited by nobody** (a needed change is a
contract issue): `src/lock/mod.rs`, `src/keyboard/mod.rs`,
`src/keyboard/key_action.rs` (complete, with its test), `data/pam/hyper-shell`,
this document.

| owner | files |
|---|---|
| `p4-lock` | `src/lock/{lock,auth_controller,pam_authenticator,logind_lock,lock_screen,bouncer,password_field,lock_clock,lock_status_bar,lock_notifications,lock_notification_source,media_card,notification_icon}.rs`; `tests/rig_lock.rs`, `tests/p4_lock_support/` |
| `p4-keyboard-core` | `src/keyboard/{keyboard,keyboard_window,runtime_bridge,at_spi_bridge,floating_handle}.rs`; `hyper-shell-logic/src/keyboard/keyboard_size.rs`; `tests/rig_keyboard.rs`, `tests/p4_keyboard_support/` (the fixture text client, read by the other two keyboard owners) |
| `p4-keyboard-phone` | `src/keyboard/{keyboard_panel,key_item,key_preview,more_keys_panel}.rs`; `hyper-shell-logic/src/keyboard/{layouts,key_geometry,pointer,more_keys,keyboard_state,content_type,floating}.rs` (unchanged JS: touched only for a bug a P4 test shows, reported); `tests/rig_keyboard_phone.rs` |
| `p4-keyboard-desktop` | `src/keyboard/{desktop_actions,shortcuts}.rs`; `hyper-shell-logic/src/keyboard/{desktop_layout,desktop_keys}.rs`; `tests/rig_keyboard_desktop.rs` |
| `shell-core` | the shared files (section 12): `src/{main,context,shell,screen_shell,ipc}.rs`, `src/core/mod.rs`, `src/services/` except `agents.rs` and `agents/` (the fixes agent's), `crates/hyper-shell/Cargo.toml`, the root `Cargo.toml` and `Cargo.lock`, `hyper-shell-logic`'s `lib.rs` and every `mod.rs` of it, its `catalogue/` (the shell's settings keys), `docs/SHELL.md` (its shared sections); `tests/rig_services_p4.rs` (new) |

Not P4's, used by P4 (read only): `src/core/settings.rs` (next-core's in this
fleet, `docs/NEXT-PORT.md`), `src/core/{keyboard_state,inputs,screen_profile,
shell_state}.rs`, `src/navigation/navigation_pull.rs` (next-p3's),
`src/panel/panel.rs` (`clock_pattern`, `format_time`, `battery_icon`,
`wifi_icon`), `src/widgets/` (`Icon`, `WallpaperView`), `tests/common/` (the
fixes agent's).

**Already complete in the stubs** (their owner keeps and tests them):
`keyboard_size`'s new items (`KeyboardStyle`, `style`, `placement`,
`DesktopKeyMetrics`, `desktop_keys`, `desktop_frame_inset_px`,
`DesktopFloatingSize`, `desktop_floating_size`, `desktop_paddings`, the
`DESKTOP_*` constants); all of `desktop_keys.rs`; `desktop_layout.rs`'s
constants and tables, `percent`, `is_text`, `is_named`, `named_key`,
`ElementOptions`; `layouts::Style::StickyLocked`; `lock_notifications::fitting`
and the constants; `media_card::buttons`; `pam_authenticator::result_of`;
`lock_clock::use_24_hour`; `lock_screen::media_player`;
`keyboard_window::float_size`; the four adapters' headless backends; the
inert `Lock::new`, `AuthController::new`, `PamAuthenticator::new`,
`LogindLock::new`, `Keyboard::new` (they make no window and register no IPC
until their owners fill them); `Lock::screens`, `Lock::is_locked`,
`Keyboard::windows`, `Keyboard::shell`, `KeyboardWindow::screen_name`,
`Module::close` of both modules. Everything else is `todo!("<owner>: ...")`.

**Sequencing.** The crate is one binary: never write a line that names an item
before it exists (check with `grep`, retry each minute). Every P4 item named
across owners exists in the stubs, so the five builders start at once; a test
that crosses owners (the lock screen's keyboard, the window's panel) is written
against the stub and passes once the other owner's part lands. Items P4 needs
from others: `NavigationPull` (exists, a stub that takes nothing until next-p3
fills it), `ScreenProfile::bottom_inset` (exists, complete in NEXT-PORT.md's
stub; next-core keeps it), `Settings::keyboard_modes` (exists).

## 3. Conventions

SHELL.md section 3 and SHELL-P3.md section 3 hold (components, members,
numbers, order of effects, handlers, enums, headers, windows as a
`LayerWindow` plus a content struct tested on a `hypertk::testing::
HeadlessWindow`, per-screen profiles, played fingers, times). In addition:

- **Stubs** start with `#![allow(unused_variables, dead_code)]`; the owner
  removes it when the file is done and keeps its files free of warnings and
  clippy findings.
- **Modules** `Lock` and `Keyboard` implement `shell::Module`, are made by
  `load_module` ("Lock", "Keyboard": wired by this contract), register their
  IPC target in `new` on `shell.ipc` when there is one (`register_ipc`,
  functions as public methods `ipc_*`), make no window on a headless context.
- **Contents on items**: `LockScreen`, `Bouncer`, `PasswordField`,
  `KeyboardView`, `KeyboardPanel` and the small items take a `parent: &Item`
  and are tested on headless windows with `ShellContext::headless` and
  `ScreenInfo::fixed` (720×1280@1 phone-like with `HYPER_SHELL_DISPLAYS`
  diagonal 6.5; 1280×800@1 with diagonal 13.3; 1366×768@1 for the
  13-inch values of the owner's notes).
- **QML `Keys.onPressed`** handlers get keysym, text and modifiers from
  `hypertk::input::KeyEvent` (`keysym`, `text`, `modifiers`); `Qt.Key_*` are
  xkbcommon keysyms (Return 0xff0d, KP_Enter 0xff8d, Escape 0xff1b,
  BackSpace 0xff08, space 0x20, Caps_Lock 0xffe5).
- **`qsTr`** texts are the English source strings.
- **Accepted devices**: the lock screen's swipe is a finger's or a pen's; a
  mouse clicks (the QML's `touchWatch`); the keyboard's `MultiPointTouchArea`
  takes every finger and the mouse's left button.

## 4. Windows

| window | file | kind | size / anchors | keyboard | input region | namespace | mapped while |
|---|---|---|---|---|---|---|---|
| lock surface ×screens | lock/lock.rs | `hypertk::LockWindow` of a `SessionLock` (`SessionLock::per_screen` fills each with a `LockScreen`) | the compositor's configure (the whole output) | the lock surface gets the focus while locked (the protocol) | whole | (none: lock surfaces have none) | from `requestLock`'s lock until `unlock` |
| KeyboardWindow ×screens | keyboard/keyboard_window.rs | `LayerWindow`, Overlay | left, right, bottom, and top while floating; height `ceil(insetPx + panel.headroom)` docked, the screen's while floating; exclusive zone -1 | None | the card plus the open panel of more keys (`x, y` floored, `width, height` ceiled + 1) | `hyper-shell:keyboard` | `shownHere` |

The lock windows' colour is `Theme.surfaceContainerLowest` at alpha 254/255
(LockScreen.qml's reason: an alpha channel keeps 8 bits per colour); each holds
one `LockScreen` filling it, made with the window's own `ScreenProfile`.
There is no input popup: the QML keyboard draws no candidate strip and uses no
`zwp_input_popup_surface_v2`, so hypertk-svc-wayland's `InputPopup` stays
unused. The keyboard's windows have `z = -1` on the embedded backend (docs/SHELL-P7.md section 7.3), which does
what HyperDE's layer rule `hyper-shell-keyboard-order` did for the Wayland client; layer rules do not apply to the
embedded shell.

**Docked and floating, per screen.** `KeyboardView::mode` is
`keyboard_size::placement(diagonal, Settings.keyboard_modes[screen])`: frame
(docked) on screens of 7 inches and less (LatinIME's keyboard) and for the
desktop keyboard unless that screen's mode is "floating"; floating otherwise.
Docked, the window publishes `insetPx` (`KeyboardState::publish_frame_inset`)
while it shows: windows (the bottom exclusion), all apps and the work area
move above it, the dock gives way, and the keyboard lies over the frame's
bottom band with its gesture area (LatinIME's 24 dp; under the desktop
keyboard `max(bottomBand, dp(8))`, the navigation handle's band with the
handle drawn and a `NavigationPull` taking pulls there). Floating, it publishes
only its rect (`publish_keyboard_rect`), sits in the work area at
`floating::place_for(Settings.keyboard_positions, ...)` and is moved by its
handle (remembered on release, `move_to`). The desktop keyboard's keys stand in
the middle of a band in `Theme.surfaceContainer` across the screen when docked
(`docked_keys` from the screen's width and height), in a card of the same
colour when floating (its keys from `desktop_floating_size` of the work area);
LatinIME's keyboard is the panel's own background docked
(`surfaceContainer`) and a `surfaceContainerHigh` card floating. The window
publishes inset 0 and no rect when it closes.

## 5. IPC

Targets register in their module's `new`; modules load in `ALL_MODULES`'s
order, so after P3's targets: `lock`, then `keyboard` (then P5's). Answers
and refusal texts are the QML's exactly. "dev" = answers `HYPER_SHELL_DEV=1
needed` without `HYPER_SHELL_DEV=1` (both QML files use that text).

**`lock`** (Lock.qml)

| function | answer |
|---|---|
| `lock(): void` | `Lock::lock` |
| `isLocked(): bool` | `locked` |
| `showBouncer(): string` | dev; `not locked`; shows the bouncer on the active screen (with the on-screen keyboard in tablet mode); `ok` |
| `tapKey(id: string): string` | dev; `no bouncer` unless locked with the bouncer shown; `keyboard_tap_requested(id)` (the active screen's lock screen taps that key of its panel while its keyboard shows); `ok` |

**`keyboard`** (Keyboard.qml)

| function | answer |
|---|---|
| `toggle(output: string): string` | shown: `hide("ipc")`; else `bring_back`, `shell_requested = true`; then `shown`, `hidden` or `no field has the focus` |
| `hide(): void` | `hide("ipc")` |
| `state(): string` | `ipc::js_json(&describe())`: `{shown, screen, mode, style, modifiers (the desktop state's JSON or null), target ({origin, purpose, multiline, screen} or null), hiddenByUser, tabletMode, element, shift, autoCaps, geometry ({x, y, width, height} or null), keys ([{id, label, code, x, y, width, height, moreKeys}] in the screen's pixels), moreKeys ([labels]), frameInset, inputMethod ({active, contentHint, contentPurpose, cursor, textLength, serial} or null), accessible ({editableFocused, role, password, stale} or null), available ({inputMethod, inputMethodReason, virtualKeyboard, atspi})}`; `inputMethodReason` is the bridge's reason, `"not loaded"` before the bridge is made, `"runtime"` without a backend |
| `fake(output: string, purpose: string): string` | dev; "" removes the fake field (`removed`); else a new session, text and keys cleared, `{"screen": OUTPUT, "purpose": PURPOSE or "normal"}`, `bring_back`, answers that JSON |
| `typed(): string` | dev; `{"text": ..., "keys": [...]}` since the last call, then cleared |
| `press(x: real, y: real): string` | dev; `hidden` without a shown window; the played finger at the screen's point (`panel_point`); `ok` |
| `move(x: real, y: real, ms: int): string` | dev; `hidden`; the finger moves from `played_at` to there over `ms` on a 10 ms timer (linear); `ok` |
| `release(): string`, `cancel(): string` | dev; the move stops; `hidden`; `ok` |
| `tap(id: string): string` | dev; `hidden`; `ok` or `no such key` |
| `longpress(id: string, pick: int): string` | dev; `hidden`; `ok` or `no such key` |
| `place(x: real, y: real): string` | dev; `hidden`; `in the frame` when docked; else `move_to` and the clamped place as JSON `{"x", "y"}` |

## 6. Dev hooks

| variable | read by | effect |
|---|---|---|
| `HYPER_SHELL_DEV=1` (`DevHooks::dev`) | lock.rs, keyboard.rs | the dev functions of section 5 |
| `HYPER_SHELL_HYPERCTL` (`DevHooks::hyperctl`; removed in fleet 5, the shell runs inside HyperWM) | lock.rs | a stand-in run as `PROGRAM -j locked`, `-j getoption misc:allow_session_lock_restore`, `-j devices` (`services::hyperwm::run_stand_in`); unset: the IPC requests `j/locked`, `j/getoption misc:allow_session_lock_restore`, `j/devices` (a failed request is the QML's command that could not start) |
| `XDG_RUNTIME_DIR` (`DevHooks::runtime_dir`) | lock.rs | the marker `hyper-shell-locked` ("1\n" locked, "0\n" unlocked; unset: no marker) |
| `XDG_SESSION_ID` (`DevHooks::session_id`, new field) | logind_lock.rs, services/logind.rs | logind's session; unset: nothing |
| `HYPER_SHELL_LIBPAM` (`DevHooks::libpam`, new) | services/pam.rs | the libpam the conversations open (the tests' fake); a path that does not open makes PAM unavailable, never the system's libpam instead |
| `HYPER_SHELL_PAM_DIR` (`DevHooks::pam_dir`, new) | pam_authenticator.rs | the PAM service's directory (`<dir>/hyper-shell`); set, /etc/pam.d, /usr/lib/pam.d and `<data dir>/pam` are not looked at |
| `HYPER_SHELL_DATA_DIR` (`DevHooks::data_dir`) | pam_authenticator.rs | `<data dir>/pam`, the shell's own service |
| `HYPER_SHELL_INPUT` | (core/inputs.rs) | `{"tabletMode": true}` shows the keyboards |
| `HYPER_SHELL_DISPLAYS` | (core/screen_profile.rs) | the diagonals that choose the keyboard's style and place |

## 7. Service adapters

The QML reads Quickshell's and the runtime's types; the modules read narrow
adapters in `src/services/` (shell-core's), each with a headless backend
(complete in the stubs: props set and signals fed by tests, requests recorded)
and a `connect` that shell-core binds to HyperTK's service. Until bound,
`connect` gives an adapter without a backend (as a runtime without the types):
nothing breaks, the feature is absent. No adapter interface has a Wayland type
(HyperTK ARCHITECTURE.md section 2; P7 implements them in process).

| adapter | replaces | bound to (contract) | without backend |
|---|---|---|---|
| `pam::Pam` | `PamContext` (`configDirectory`, `config`, `start`, `respond`, `abort`, `active`, `responseRequired`, `pamMessage`, `completed`) | hypertk-svc-pam (`docs/api/hypertk-svc-pam.md`): `Library::open(hooks.libpam)` else `Library::open_system()` once, a `Conversation` per `start` with `Request { service, user: the effective user (libc::getpwuid_r of geteuid), config_directory }`; `Event::Message` → `message` (`is_error` for error messages, `response_required` for prompts), `Event::Finished(outcome)` → `completed` (`Success`, `Failed` for a wrong answer, `MaxTries`, everything else `Error`); `respond(Secret)`; `abort` = `cancel` without `completed` (Quickshell's `abort` emits none) | `start` fails (logged once) |
| `input_method::InputMethod` | RuntimeBridge's `Wl.InputMethod` and `Wl.VirtualKeyboard` | hypertk-svc-wayland batch 6 (`docs/api/hypertk-svc-wayland.md` section 9): `InputMethod::new(conn, globals, seat)` (`set_enabled` ← `enabled`, the state after each `Done` into the props in one batch, then `activated`/`deactivated`/`done`; `serial` counts dones; `cursor` -1 without surrounding text; `commit_text` = `commit_string` + `commit`), `VirtualKeyboard::new` (`type_text`, `key(NamedKey::from_name)`, `key_with_modifiers`/`type_with_modifiers` with `Modifiers::from_names`, `reset_keymap`; `modifiers_available` true); availability and reasons from `availability()` / `UnavailableReason::as_str` | not `present`: the keyboard types into the shell's own fields only |

Inside HyperWM the adapter's backend is `InputMethod::embedded(&Compositor)` (docs/SHELL-P7.md section 7.3): the same
props and signals from `Compositor::text_input()` and `TextInputChanged`, committing with `text_input_commit`; the
`hypertk-svc-wayland` bindings named above are the original contract and are not used by the shell.
| `accessible_focus::AccessibleFocus` | AtSpiBridge's `AccessibleFocus` | hypertk-a11y batch 6 (`docs/api/hypertk-a11y.md` section 4): its `FocusTracker` on the session bus (`hypertk::a11y`, or the `hypertk-a11y` workspace dependency), `enabled` ↔ tracking, focus, caret and loss events into the props and signals | not `available`: Xwayland fields are not followed |
| `logind::LogindSession` | LogindLock.qml's `gdbus` calls; the idle policy's session hints | hypertk-svc-system `Logind::connect(&system_bus, Some(session_id))` (`DBUS_SYSTEM_BUS_ADDRESS` honoured by `Bus::system`): `LogindEvent::Lock`/`Unlock`/`PrepareForSleep` → signals, `SessionChanged` → `idle_hint`, `locked_hint`, `connected`/`session_path`; `set_locked_hint`, `set_idle_hint`; `hold_sleep_delay(true)` = `inhibit(InhibitWhat sleep, "hyper-shell", "The lock screen comes up before sleeping", Delay)` kept until `false` | no session: nothing happens |

`Services` has the four fields `pam`, `input_method`, `accessible_focus`,
`logind` (made in `ShellContext::new` after the agents, headless in
`ShellContext::headless`). shell-core tests each binding against fakes:
`Pam` with HyperTK's fake libpam (built as section 15 says), the input method
on HyperWM's server core as hypertk-svc-wayland's tests do or in the rig
(`tests/rig_services_p4.rs`), the focus client against a fake registry on a
private bus (`hypertk_dbus::testing::PrivateBus`), logind against a fake
manager and session on a second private bus standing in for the system bus.

## 8. Secrets

The lock screen's password, and what is typed into password fields, never go
into logs, IPC answers, debug overlays, panic messages, files or `Prop`s:

- `AuthController` keeps what is typed in one wiped buffer (a
  `hypertk_dbus::Secret`, replaced on every edit, the old one wiped on drop);
  `input_length` is all the bouncer reads; `submit` moves it (or the pending
  one) into the authenticator by value; `cancel`, `reset`, a finished attempt
  and the unlock clear it. `PasswordField` is therefore not a `TextInput`
  (its PORT line); the on-screen keyboard's keys call `type_text`/`backspace`.
- The keyboard: for a password target (`content.password`) `typed_text` and
  `typed_since_done` hold no text (PORT: only the typed characters' UTF-8
  lengths are kept, which Backspace's fallback reads; automatic capitals are
  off for passwords anyway); `describe` reports the surrounding text's length,
  never the text; the virtual keyboard's keymap is reset after every
  character typed into a password (the QML's rule).
- The adapters log lengths at most; the headless backends' records are test
  data (`Pam::recorded` never holds an answer).
- Tests use made-up passwords (`right-made-up`, `wrong-made-up`), never a real
  one, and the fake libpam only.

## 9. The lock

As Lock.qml: `lock()` (unless unlocking: then it stays locked), the marker,
`requestLock` going straight to `SessionLock::lock` (inside HyperWM the lock state is the snapshot's: the IPC query
`j/locked` of the original contract is not asked, docs/SHELL-P7.md section 7.5), `SessionLock::lock(app)` (`Host::lock`)
when the compositor may lock (a `SessionLock` held in the module; `secure` follows
its `is_locked`; `finished` drops it, and the watch asks again), the watch
every 500 ms up to 20 attempts (then the warning, `locked` false, marker "0"),
the unlock only from the controller's `unlocked`: `unlocking` 300 ms, then
`ShellState::close_all`, `SessionLock::unlock`, the state reset, marker "0".
`ShellState::locked` is bound to `locked`; `ShellState::lock_requested` and
`LogindLock::lock_requested` call `lock`; at startup a marker "1" locks at
once (the marker is read in `Lock::new`; Lock loads in `ALL_MODULES`'s order,
as in the QML).

**logind** (LogindLock): `locked_hint` = `locked && secure`, published with
`set_locked_hint` on every change and once the session is known; the session's
`Lock` locks; `Unlock` is ignored. New: `PrepareForSleep(true)` locks too, and
the adapter holds the sleep delay inhibitor while `locked_hint` is false
(released once the lock is secure, so the system sleeps with the lock up;
taken again after the unlock). The idle policy's "lock before suspend" relies
on this (SHELL-P5.md section 10).

**Caps Lock**: where the host offers the keyboard's state, when the bouncer comes and 150 ms after a Caps Lock key
(the device list `j/devices` of the original contract is not available inside the compositor, docs/SHELL-P7.md section
12.2); from typed letters (`caps_lock_from_key`).

**The lock screen** (LockScreen): as the QML, with the keyboard the session's
screen has: `keyboard_style = style(diagonal)`, framed per `placement(diagonal,
keyboard_modes[screen])`, docked keys from `desktop_keys(width, height,
pxPerDp, ROWS, UNITS)`, gesture inset `max(bottomBand, dp(8))` for the desktop
else `dp(BOTTOM_PADDING_DP)`, the floating size in the area below the panel
(`float_size`), the floating place read from `keyboard_positions` and never
written while locked; its `KeyboardPanel` gets `content_type =
from_purpose_name("password", {})`; its key actions per
`keyboard_action` (the dock key writes `keyboard_modes`, as in the session).
The notifications are the store's (`lock_notification_source`), the media card
the MPRIS adapter's `media_player`, the status bar the battery and network
adapters as the panel reads them.

**The lock screen's date**: LockScreen.qml's `Qt.locale().toString(clock.date,
"ddd, MMM d")` is `lock_screen::date_text` with the C locale's English
abbreviations (Sun … Sat, Jan … Dec: "Thu, Dec 25"), which is what Qt prints
for `C`/`POSIX`/unset locales and en_*, as the shade toolbar's dates (SHELL.md,
"The toolbar's dates"); for other locales Qt prints the locale's names, which
the port does not carry: a builder that adds names for more locales takes them
from Qt 6.12's output (observed with `qml`) and adds them for the toolbar and
the lock screen together. The clock's hours and minutes follow the locale as
the panel's clock does (`lock_clock::use_24_hour`).

## 10. The keyboards

**The controller** (Keyboard, p4-keyboard-core) as Keyboard.qml: `raw_target`
in the order shell field, input method, AT-SPI, fake; `apply_target` with the
all apps hand-over (entry 18: a shell field announced without asking takes over
from a field the keyboard was out for, and the keyboard stays out); the 300 ms
grace; `shown = tablet_mode && target && !locked && !hidden_by_user &&
(origin != shell || shell_requested)`; hides on its hide key, KeyboardState's
`hide_requested`, an overlay opening on its screen (recents, shade, power
menu), not on all apps; brought back by a cursor move after 500 ms quiet
(input method `changed`, AT-SPI `caret_moved`) or a shell field announcing
itself; the AT-SPI target goes stale 300 ms after the active toplevel changed
without a focus event. RuntimeBridge and AtSpiBridge are made the first time
tablet mode is on (`runtime_wanted`), their `wanted`/`tracking_enabled` bound
to tablet mode. It binds KeyboardState's `screen`, `mode` (while a window
shows) and `target`. Typing by origin as the QML (`type_text`, `press_key`;
modified keys, chords and the dock key in `shortcuts.rs`).

**The windows** (KeyboardWindow, p4-keyboard-core): section 4; the handle's
drag dispatches `CANCEL_LONG_PRESS_DISPATCH`, follows one point clamped to the
work area and remembers the place on release; the docked desktop keyboard's
handle bar (108/220 dp × 4 dp at the band's middle) and the `NavigationPull`
(zone = the gesture band, `window_y`, slop `dp(8)`, enabled while framed).

**The panel** (KeyboardPanel, p4-keyboard-phone): LatinIME's pages, shift
machine, trackers, previews, more keys, the played fingers and `describe_keys`
as KeyboardPanel.qml; for style "desktop" it calls `desktop_actions` where the
QML branches (`perform`, `element`, `paddings`, `previewable_code`, `names`,
`after_more_key`), creates trackers with `key_selection_by_dragging_finger:
desktop`, and leaves `keyboard_state` out. Every finger press dispatches
`CANCEL_LONG_PRESS_DISPATCH`. KeyItem draws the third sticky look
(`StickyLocked`: the primary colour, as `action`).

**The desktop keyboard** (p4-keyboard-desktop): `desktop_layout::element` and
`chord_text` from desktopLayout.js line by line (rows in percent of 16.25
units, the Fn layer, Shift and Caps Lock, the dock key's icon by `docked`, the
Polish more keys), `desktop_actions::perform` from `performDesktop`, the
shortcuts (`shortcuts.rs`) from Keyboard.qml: modified named keys and chords
go through the virtual keyboard (`key_with_modifiers`, `type_with_modifiers`;
a runtime without them warns once), shell fields get the bare key, the fake
field records `Shift+Control+x`. The virtual keyboard's named keys sit on
their PC keycodes (entry 14) and shortcuts' characters on US keys (entry 17):
hypertk-svc-wayland's keymap does that.

## 11. Settings

`keyboard_modes` (formerly the dconf key `keyboard-modes`; a map from output name to string, default `{}`; per output
"docked" or "floating", docked when absent; Settings.qml's `keyboardModes`) is in the catalogue, a state key, with
`Settings::keyboard_modes: Prop<BTreeMap<String, String>>`, its migration
from settings.json (`keyboardModes`: the string members) and its rows in
`core/settings.rs`'s tests and `tests/fixtures/settings/full.json` (removed with that settings.json migration), all
applied by this contract. That is NEXT-PORT.md's R3 and next-core's
`keyboard_modes` item (same key, type, default and prop): both are done;
nobody adds them again. P4 adds no other key: the lock screen has no setting
in the QML; the lock's timings of the idle policy (`lock-ac`, `lock-battery`,
`locked-displays-off`, `lock-before-suspend`, now `idle.lock_ac` and so on) are the `idle` section's
(SHELL-P5.md section 5), so hyper-settings' `lock` page gets no P4 key (it
shows those four idle keys) and its `keyboards` page gets `keyboard_modes` and
`keyboard_positions` (SETTINGS.md section 4.6).

The catalogue holds every key of the shell (hyper-shell-logic's `catalogue/shell.rs`, docs/SHELL.md section 11): the
top-level keys and, as SHELL-P5.md's R1 adds them, the tables `screensaver`, `wallpaper_video` and `idle` (their
choices are strings of the catalogue). `core/settings.rs` binds the top-level keys only; P5's sections are bound by
`idle::keys::KeySet`.

## 12. The shared files of fleet 3

shell-core owns them for the whole build phase. First, in this order: the
other contracts' unblocking requests (NEXT-PORT.md R1, R2, R4; SHELL-P5.md R1
to R4, R6), because builders wait for them; then the P4 bindings of section 7;
then the rest. Two of them wait for other builders (SHELL-P5.md section 13
says so): R4's `"Idle"` and `"Screensaver"` arms in `load_module` land at
once, but the two names join `ALL_MODULES` (and the module test's loop) only
when `IdleModule::new`, `ScreensaverModule::new` and what they reach
(`IdlePolicy::new`, `Screensaver::new`, `VideoWallpaper::new`) hold no
`todo!()` any more (check with `grep`, retry each minute; at the end report
it if they still do): until then a shell started with every module would
panic. R6's `hypertk-video` dependency lands once `cargo check -p
hypertk-video` passes (it does with the stubs). SHELL-P5.md's R5 is not
shell-core's: `src/wallpaper/wallpaper.rs` is next-frame-dock's
(NEXT-PORT.md section 4.2), who applies it. Each request is applied as written; a request that conflicts
with another or cannot compile is applied in its closest working form and
reported. After every change: `cargo check --offline --workspace
--all-targets` and the crate's tests in shell-core's target directory.

| shared file | P4 (this contract: done) | P5 and idle (SHELL-P5.md §13) | next changes (NEXT-PORT.md §7) | settings app (SETTINGS.md §13) |
|---|---|---|---|---|
| `src/main.rs` | `mod lock; mod keyboard;` were there | `mod idle; mod screensaver;` were there; `wallpaper/video` is the wallpaper's | nothing (R5) | — |
| `src/context.rs` | `DevHooks::{session_id, libpam, pam_dir}`; `Services` gets `pam`, `input_method`, `accessible_focus`, `logind` | R2: `idle_policy()`, `video_wallpaper()`, `screensaver()` lazy singletons, `DevHooks::gamepad_root` | nothing | — |
| `src/shell.rs` | `load_module` arms "Lock", "Keyboard"; the module test | R4: "Idle", "Screensaver" arms, `ALL_MODULES` 13 names | nothing | — |
| `src/screen_shell.rs` | nothing (the keyboard publishes into KeyboardState, which ScreenProfile and the exclusions read) | — | R4: `EdgePull`, `SmallScreenLayout`, the bottom exclusion from `bottom_inset` | — |
| `src/ipc.rs`, `src/core/mod.rs` | nothing | nothing | nothing | — |
| `src/services/` | `pam.rs`, `input_method.rs`, `accessible_focus.rs`, `logind.rs` (stubs with headless backends; shell-core binds them, section 7) | R3: `HyperwmState::{client_states, monitor_states}` with the types `ClientState`, `MonitorState` (props, not struct fields); the idle policy may use `services.logind` (`set_idle_hint`) | R2: `HyperwmState::{fullscreen_modes, active_workspace_names}` | — |
| `crates/hyper-shell/Cargo.toml` | `hypertk-svc-pam` added; `hypertk-a11y` when the focus binding names it (else `hypertk::a11y`) | R6: `hypertk-video` (once it compiles), `ron` | — | — |
| root `Cargo.toml`, `Cargo.lock` | the HyperTK entries existed; the lock updated offline | R6: `ron = { version = "0.12", default-features = false, features = ["std"] }` | — | none |
| logic `lib.rs`, `*/mod.rs` | `keyboard/mod.rs`: `desktop_keys`, `desktop_layout` | — | R1: `core/mod.rs` `pub mod raise;` | — |
| hyper-shell-logic's `catalogue/shell.rs` (was the shell's GSettings schema file) | `keyboard_modes` (section 11; also NEXT-PORT R3) | R1: choices, three tables | R3: done | reads it |
| `LICENSES/`, `NOTICE` | nothing | R7 (mpvbackground, DMS) | — | its paragraph (contract) |
| `docs/SHELL.md`, `docs/PORT-MAP.md` | SHELL.md's notes (done by this contract); PORT-MAP sections 8 and 9: P4's new files (section 13) | R8 | PORT-MAP's new files (its requests to others) | — |

Not shell-core's either: NEXT-PORT.md section 8's request to the integration
(`xtask/src/shells.rs`: `allow_new_top_layers_over_existing_fullscreen =
false` and the key bindings of the compare's scenes) belongs to the owner of
that file (the fixes agent's list names it) or to the integration after the
build phase; shell-core does not edit it.

`core/settings.rs` is next-core's (NEXT-PORT.md section 2): a top-level key added to
the shell's catalogue later needs next-core's prop; P5's keys live in their own
sections with their own settings objects (`idle/settings.rs`,
`screensaver/settings.rs`).

## 13. File mapping

| QML / JS | Rust | owner |
|---|---|---|
| `Modules/Lock/Lock.qml` | `src/lock/lock.rs` | p4-lock |
| `Modules/Lock/AuthController.qml` | `src/lock/auth_controller.rs` | p4-lock |
| `Modules/Lock/PamAuthenticator.qml` | `src/lock/pam_authenticator.rs` | p4-lock |
| `Modules/Lock/LogindLock.qml` | `src/lock/logind_lock.rs` | p4-lock |
| `Modules/Lock/LockScreen.qml` | `src/lock/lock_screen.rs` | p4-lock |
| `Modules/Lock/Bouncer.qml` | `src/lock/bouncer.rs` | p4-lock |
| `Modules/Lock/PasswordField.qml` | `src/lock/password_field.rs` | p4-lock |
| `Modules/Lock/LockClock.qml` | `src/lock/lock_clock.rs` | p4-lock |
| `Modules/Lock/LockStatusBar.qml` | `src/lock/lock_status_bar.rs` | p4-lock |
| `Modules/Lock/LockNotifications.qml` | `src/lock/lock_notifications.rs` | p4-lock |
| `Modules/Lock/LockNotificationSource.qml` | `src/lock/lock_notification_source.rs` | p4-lock |
| `Modules/Lock/MediaCard.qml` | `src/lock/media_card.rs` | p4-lock |
| `Modules/Lock/NotificationIcon.qml` | `src/lock/notification_icon.rs` | p4-lock |
| `Modules/Lock/pam/hyper-shell` | `data/pam/hyper-shell` | contract (final) |
| `Modules/Keyboard/Keyboard.qml` | `src/keyboard/keyboard.rs` (`warnNoModifiers`, `pressModifiedKey`, `typeChord`, `toggleDock`: `shortcuts.rs`) | p4-keyboard-core (`shortcuts.rs`: p4-keyboard-desktop) |
| `Modules/Keyboard/KeyboardWindow.qml` | `src/keyboard/keyboard_window.rs` | p4-keyboard-core |
| `Modules/Keyboard/RuntimeBridge.qml` | `src/keyboard/runtime_bridge.rs` | p4-keyboard-core |
| `Modules/Keyboard/AtSpiBridge.qml` | `src/keyboard/at_spi_bridge.rs` | p4-keyboard-core |
| `Modules/Keyboard/FloatingHandle.qml` | `src/keyboard/floating_handle.rs` | p4-keyboard-core |
| `Modules/Keyboard/KeyboardPanel.qml` | `src/keyboard/keyboard_panel.rs` (the desktop branches: `desktop_actions.rs`; `keyAction`'s objects: `key_action.rs`) | p4-keyboard-phone (`desktop_actions.rs`: p4-keyboard-desktop; `key_action.rs`: contract) |
| `Modules/Keyboard/KeyItem.qml` | `src/keyboard/key_item.rs` | p4-keyboard-phone |
| `Modules/Keyboard/KeyPreview.qml` | `src/keyboard/key_preview.rs` | p4-keyboard-phone |
| `Modules/Keyboard/MoreKeysPanel.qml` | `src/keyboard/more_keys_panel.rs` | p4-keyboard-phone |
| `Modules/Keyboard/keyboardSize.js` | `hyper-shell-logic/src/keyboard/keyboard_size.rs` | p4-keyboard-core |
| `Modules/Keyboard/desktopLayout.js` | `hyper-shell-logic/src/keyboard/desktop_layout.rs` | p4-keyboard-desktop |
| `Modules/Keyboard/desktopKeys.js` | `hyper-shell-logic/src/keyboard/desktop_keys.rs` | p4-keyboard-desktop |
| Quickshell's `PamContext`, the runtime's `InputMethod`, `VirtualKeyboard`, `AccessibleFocus`, LogindLock's gdbus | `src/services/{pam,input_method,accessible_focus,logind}.rs` | shell-core |

PORT-MAP's names hold, with `desktop_actions.rs`, `shortcuts.rs` and
`key_action.rs` new (parts of two QML files, so that no file has two
owners). The tests of `tst_keyboard_desktop.qml`: `rowsFillTheWidth`,
`aPcKeyboardsKeys`, `shiftAndCapsLock`, `fnLayer`, `dockKeyShowsWhatItDoes`,
`polishLettersOnLongPress`, `textAndNamedKeys` and the `chordText` cases of
`chords` in `desktop_layout.rs`; `modifiersLatchAndLock`,
`capsLockAndLetters` and the other `chords` cases in `desktop_keys.rs`
(p4-keyboard-desktop); `whichScreensGetIt` and `sizes` in `keyboard_size.rs`
(p4-keyboard-core). shell-core adds that row to PORT-MAP section 9, and
`desktopLayout.js`, `desktopKeys.js` and the three new Rust files to section 8
(with SHELL-P5.md's R8 and NEXT-PORT.md's list of new files).

## 14. Logging

The QML's texts, with their levels:

| text | level | file |
|---|---|---|
| `Lock: the session is locked already, and HyperWM lets no other lock take over without misc:allow_session_lock_restore` | warn | lock/lock.rs |
| `Lock: the compositor did not lock the session` | warn | lock/lock.rs |
| `Keyboard: the runtime has no input method (InputMethod, VirtualKeyboard): only the shell's own fields get typed into` | info (the bridge made without a `present` adapter) | keyboard/keyboard.rs |
| `Keyboard: the runtime has no AT-SPI focus tracking (AccessibleFocus): fields of Xwayland apps are not followed` | info (the bridge made without an `available` adapter) | keyboard/keyboard.rs |
| `Keyboard: no virtual keyboard to type into the focused field` | warn | keyboard/keyboard.rs |
| `Keyboard: no virtual keyboard to press {name}` | warn | keyboard/keyboard.rs |
| `Keyboard: the runtime's virtual keyboard types no modifiers: shortcuts and modified keys are dropped` (once) | warn | keyboard/shortcuts.rs |

New: `{screen}: {error}` for a window that cannot be made (warn, both
modules); `pam: ...` (the libpam that does not open, a conversation that
cannot start: lengths and codes, never answers), `logind: ...`, `input method:
...`, `accessible focus: ...` connection failures (warn, the adapters).
`hypertk::SessionLock` logs its own `locked`.

## 15. Tests

SHELL.md section 17 and SHELL-P3.md section 15 hold: expectations from the
QML's code and constants, hyper-shell-logic, AOSP (LatinIME, SystemUI),
the owner's notes and the protocols, never from running the code under test;
unit tests in each file's `#[cfg(test)] mod tests`; headless item tests on
`ShellContext::headless`; rig tests `#[ignore = common::RIG]` reaching the
rig's helpers through `tests/common` (read only), started with `HYPER_SHELL_DEV=1`,
`HYPER_SHELL_INPUT={"touch":true,"pointer":false,"keyboard":true,"tabletMode":true}`
where the keyboards must show, `HYPER_SHELL_DISPLAYS={"HTK-1":{"diagonal":6.5},
"HTK-2":{"diagonal":13.3}}` (the rig's default outputs: 1280×720@1 and
1920×1080@1.5) and `HYPER_SHELL_MODULES` naming what the test needs.

**The fake libpam** (`tests/p4_lock_support/`, p4-lock; shell-core's adapter
tests build it the same way in their own support module): HyperTK's
`crates/svc-pam/tests/fake_libpam/lib.rs` (found as
`env!("CARGO_MANIFEST_DIR")/../../../hypertk/crates/svc-pam/tests/fake_libpam/lib.rs`,
or `$HYPERTK_FAKE_LIBPAM` prebuilt) compiled with the toolchain's `rustc`
exactly as `docs/api/hypertk-svc-pam.md` section 5 gives the command (variant
`full`, into `CARGO_TARGET_TMPDIR/fake-libpam/full/libpam.so.0`, a lock file
around the build), scripts written by the test (`auth` / `prompt-off
"Password: " expect "right-made-up"`) into a test directory passed as
`HYPER_SHELL_PAM_DIR`, the library as `HYPER_SHELL_LIBPAM`; the transcript
`<script>.log` tells match and mismatch (never the answer).

**p4-lock**

- `auth_controller` (a stand-in `Authenticator` recording calls and feeding
  prompts and results): every `tst_lock_auth` flow at the controller level
  (submit starts, the password answers the first prompt and is dropped, a
  second prompt asks (`PROMPT`, the text without its colon), info messages
  become the notice, success emits `unlocked` once, wrong emits `rejected` and
  counts, five wrong lock out 30 s counting down each second and back to idle,
  `MAX_TRIES` says "Too many attempts", the 30 s timeout aborts as broken,
  `cancel` keeps a lockout, `reset` forgets it, a late result after `cancel`
  is ignored); `message` texts; the buffer: `type_text`/`backspace` by
  character (`"zażółć"` → 6, one backspace → 5), refused while not accepting
  input, cleared by every end of an attempt; nothing of the input in `Debug`.
- `pam_authenticator`: `service` with and without `HYPER_SHELL_PAM_DIR` and a
  fixture data directory; `start` aborts first; `respond` only when PAM waits;
  the adapter's messages and outcomes mapped (`result_of`), with `Pam::headless`.
- `logind_lock` (`LogindSession::headless`): `Lock` emits `lock_requested`,
  `Unlock` does nothing, `PrepareForSleep(true)` emits it; the hint published
  on changes (`recorded`); the sleep delay held while the hint is false,
  released when it turns true.
- `lock` (headless: no compositor): `lock()` closes the overlays, picks the
  focused screen, writes the marker under a test runtime directory ("1\n",
  "0\n"), binds `ShellState::locked`; a marker "1" at `new` locks; the guard's
  decisions through a headless `HyperwmState`'s answered requests (`j/locked`
  false → lock asked; true with restore allowed → asked, without → the warning
  once); the watch's 20 attempts give up with the warning; `unlocked` → 300 ms
  → unlocked, overlays closed, marker "0"; a lock during the unlock keeps it
  locked; Caps Lock from keys and from a `j/devices` reply; the IPC functions'
  answers (dev and not, locked and not).
- `lock_screen`, `bouncer`, `password_field`, `lock_clock`,
  `lock_status_bar`, `lock_notifications`, `notification_icon`,
  `media_card` (headless windows): `active` (the active screen, or the first
  when the active one is gone); the keyguard layout of `lock_layout` (narrow
  and wide, clock sizes, two columns, notifications at the end on sw ≥ 1200);
  the swipe (8 dp start, `swipe_progress`, `swipe_opens_bouncer` with the
  velocity, a tap's nudge on a touch-first screen, a click opens with a
  pointer); `bouncer_progress` 250 ms OutCubic, its translation; keys (Escape,
  printable text into the bouncer, Return and Space show it); the keyboard
  shown only in tablet mode with the bouncer, its style, placement, inset and
  size for a 6.5-inch phone, an 8-inch tablet and a 13-inch screen docked and
  floating (values from `keyboard_size`), `keyboard_action` for text,
  BackSpace, Return, a chord (nothing), Hide and Dock (`keyboard_modes`
  flipped); `placement` for SPLIT, BELOW and STANDARD with the QML's
  arithmetic; the field's mask length, submit button, Caps Lock row, shake
  steps; the clock's hours and minutes for C and en_US at 14:05 and 9:05; the
  status bar's icons; the notification cards and shelf for 0, 1, 3 and 6
  notifications with `room` values; the media buttons.
- `tests/rig_lock.rs`: the shell with `HYPER_SHELL_MODULES=Lock`, the fake
  libpam and its script: `ipc shell lock` → `hyperctl -j locked` true and a
  lock surface on both outputs (grim shows the lock screen's colours on HTK-1
  and HTK-2, the active one with the lock icon's area); `hypertk-keyboard type
  wrong-made-up`, `key Return` → the transcript has `answer 0 mismatch`,
  `ipc lock isLocked` stays true, the bouncer shows the error colour; `type
  right-made-up`, `key Return` → `answer 0 match`, within 2 s `isLocked` false
  and `hyperctl -j locked` false; the marker file under the rig's runtime
  directory says "0"; with `HYPER_SHELL_INPUT` tablet mode `lock showBouncer`
  then `lock tapKey` of the password's letters and `enter` unlock the same way
  (the phone keyboard on HTK-1 made active by a `hypertk-pointer` click).

**p4-keyboard-core**

- `keyboard_size`: the two ported tests; `placement` with `None`.
- `keyboard` (headless context, `InputMethod::headless`,
  `AccessibleFocus::headless`, tablet mode through `HYPER_SHELL_INPUT`): every
  rule of section 10 (target order, grace 300 ms, typing per origin through
  the recorded adapter requests: commit_string, key, delete_surrounding_text
  fallback with `last_character_bytes`, Return newline in a multi-line field,
  `reset_keymap` after a password character and on target changes, the all
  apps hand-over in both orders of changes, hide reasons, bring-back rules
  with `TYPED_QUIET_MS`, the stale AT-SPI target, locked hides); `describe`'s
  member order and values; every IPC function's answers; the password rule of
  section 8.
- `keyboard_window` (headless `KeyboardView`): `float_size`, `mode` per
  diagonal and `keyboard_modes`, `inset_px`, `covered_rect`,
  `published_inset` reaching `KeyboardState::frame_insets`, the input region
  with and without a more-keys panel, `move_to` clamping and remembering,
  `keys_origin`, the docked desktop band and handle, closing publishes 0.
- `runtime_bridge`, `at_spi_bridge`: the props follow the adapters; `changed`
  (cursor moved, cause other) and `content_type_changed` from done events;
  the bool results without availability.
- `tests/rig_keyboard.rs` (with the fixture text client of
  `tests/p4_keyboard_support/`: an `App` with a `ToplevelWindow` in the test
  process that binds `zwp_text_input_manager_v3` itself, enables it on `enter`
  with a content type and surrounding text, records `commit_string`,
  `delete_surrounding_text`, `done` and its key events, as
  hypertk-svc-wayland.md section 9.4 builds its rig client; it moves to HTK-1
  or HTK-2 with a HyperWM dispatch): the client focused on HTK-1 (6.5 inches)
  → `keyboard state` shown, style android, mode frame, `frameInset` equal to
  `frame_inset_px` of the output's metrics, HyperWM's reserved bottom area
  grows by it (`common::reserved`); `keyboard tap` of `h`, `i` → the client
  receives commit strings "h", "i"; `delete` → a BackSpace key or
  `delete_surrounding_text`; on HTK-2 (13.3 inches) → style desktop, docked
  (`frameInset` = `desktop_frame_inset_px`), the dock key (`tap dock`) makes it
  float (`frameInset` 0, `keyboard_modes` in the test's state file says
  "floating"), `place` moves it; `hide` and the grace when the client closes.

**p4-keyboard-phone**

- `keyboard_panel` (headless): fingers through `finger_pressed/moved/
  released/cancelled` with the expected `KeyAction`s for a tap, a slide off a
  key, a long press opening more keys and choosing one, two fingers (the
  older released by the newer's lift), shift's double tap and lock, the
  symbols pages, automatic capitals; `headroom`, `more_keys_rect`,
  `describe_keys` against `key_geometry::layout`; the desktop style calling
  `desktop_actions` (once its owner landed); `tap_key`, `long_press_key`
  timings (`LONG_PRESS_MS + 60`).
- `key_item`, `key_preview`, `more_keys_panel`: colours per style (the five
  LatinIME styles and `StickyLocked`), label sizes (55 %, 34 %, 25 %, 65 %),
  the preview's place and timings (17/53 ms), the panel's selection.
- `tests/rig_keyboard_phone.rs`: on HTK-1 with the fake field (`keyboard fake
  HTK-1 normal`): `keyboard tap` of `shift`, `a`, `space`, a `longpress e 1`,
  `symbols`, `1` → `keyboard typed` gives `"A ę1"` (more keys from LatinIME's
  Polish table); a screenshot of the keys' area differs from the empty frame;
  the floating phone keyboard on an 8-inch `HYPER_SHELL_DISPLAYS` override of
  HTK-2 with its handle dragged by `hypertk-pointer` (the place remembered in
  `keyboard-positions`).

**p4-keyboard-desktop**

- `desktop_layout`, `desktop_keys`: the ported tests (section 13).
- `desktop_actions`: `perform` for a letter, a symbol with Shift, a chord with
  Control latched then let go, Shift+Tab, Fn+Left (Home), Caps Lock, a locked
  Super staying, hide and dock; `names`; `after_more_key`.
- `shortcuts` (a headless `Keyboard` with a fake or input-method target):
  modified keys and chords recorded by `InputMethod::headless` as `key
  Shift+Left`, `type Control+c`; the shell field gets the bare key; without
  `modifiers_available` the warning once; `toggle_dock` flips
  `keyboard_modes` of the shown screen.
- `tests/rig_keyboard_desktop.rs` (the fixture text client on HTK-2): `tap
  ctrl`, `tap a` → the client gets `a` with Control in the modifiers (the
  virtual keyboard's modifiers request around the key); `tap shift`, `tap
  left` → Left with Shift; `tap fn`, `tap left` → Home; letters after a
  latched Shift: one capital, then small; `tap enter` → Return on keycode 36.

**shell-core**: the adapters' bindings (section 7) with their fake services,
`tests/rig_services_p4.rs` for the input method and the virtual keyboard in
the rig (the adapter reaches the fixture client); the requests' tests as the
other contracts give them; the module test of `shell.rs`; DevHooks' new
variables.

## 16. Done

A builder is done when its files implement this contract with no `todo!()` left
and every stub `allow` removed; `cargo build --offline -p hyper-shell` and
`cargo test --offline -p hyper-shell -p hyper-shell-logic` pass (its tests and
everything that passed before); its files are clean under clippy `-D warnings`
and the glibc check (rustup's musl toolchain); `cargo check --offline
--workspace --all-targets` passes; its rig tests pass in the rig
(`cargo test --offline --locked -p hyper-shell --test <its rig test> --
--ignored --test-threads=1` after `cargo build -p hyper-shell -p hyper-settings`:
each test starts its own rig around the shell binary, docs/SHELL.md section
17; the helper programs built in its target directory and passed as
`HYPERTK_POINTER`, `HYPERTK_KEYBOARD`, `HYPERTK_TOPLEVEL`); `cargo xtask
license-check` and `check-glibc` pass. The result lists what passes with
numbers (from every `test result:` line) and every contract issue.

## 17. Rendering decisions against the QML original (fleet-3 integration)

While fleet 3 was built, the QML original and the Rust shell ran side by side in the rig with four output setups (two
outputs at scales 1 and 1.5 and swapped, an 8" output for the floating phone keyboard, and the Notifications module
added): the lock screen locked and with the bouncer, the phone keyboard (letters, symbols, more keys), the desktop
keyboard docked and floating, and the password dots after `lock tapKey`. That comparison is removed (docs/SHELL.md
section 19); what it decided is kept here. The QML was never driven through authentication (its PAM conversation would
run for the real account). Every key rectangle (34 phone keys, 67 desktop keys) and the keyboard geometry agreed to
within 1e-3 px; every background, key, Enter, field and band colour was the same RGB.

**Fixed.** The Back button's row, the password field's submit button and
Caps Lock row, the lock notifications' shelf and the docked desktop
keyboard's handle now centre with HyperTK's rounding anchors, as the QML's
`anchors.centerIn`, `verticalCenter` and `horizontalCenter` do (each with a
unit test). The label "Back" was measured about 1 px narrower than Qt
measures it, so the button was 1 px narrower: HyperTK's line width is now
Qt's natural line width, the advances plus the last glyph's overhang
(HyperTK `docs/API.md`, Layout; test
`lock::bouncer::item_tests::the_back_button_is_as_wide_as_qt_makes_it`, with
Qt's widths observed in the rig).

**Left as they are.**
- Glyph rasterisation: Qt's distance-field glyphs are heavier (for example
  147 against 125 ink pixels for an "E") and snap differently at fractional
  rows (±1 px); Qt's filled variable icons keep dark stripes where outlines
  overlap; Qt's large clock digits have faceted edges.
- Field focus when another output's lock surface takes the keyboard: the QML
  field kept its outline, the Rust field shows its placeholder. A probe of
  Qt 6.12 through Quickshell 0.3.2 in the rig shows Qt clearing a
  `TextInput`'s `activeFocus` when its window deactivates, which is
  HyperTK's rule too; on session-lock surfaces the probe's windows never
  became active in the rig, so the QML observation is not taken for a
  Qt rule and HyperTK's focus rule stays.
- Two defects of the QML, which the Rust follows by intent: `Lock.qml`'s
  Loader around `LockScreen` lacks `focus: true`, so keys typed on the lock
  screen without the bouncer are dropped in the QML (the Rust opens the
  bouncer and types the key); the Notifications module check uses a `qs:`
  URL that never loads, so the QML lock screen never shows notifications
  (the Rust shows the cards and the shelf).
