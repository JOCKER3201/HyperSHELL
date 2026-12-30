# hyper-shell in Rust: the contract of phase P5 and of the idle policy

Version 0.0.1. Phase P5 carries all of mpvbackground's behaviour into the
shell (its README is the specification, its DESIGN.md the details): the
**video wallpaper** and the **screensaver**, on HyperTK's `hypertk-video`.
Beside it, the shell's own **idle policy** (no QML counterpart): dimming, the
screensaver's timeout, locking, the displays going off and suspending, with
timeouts on AC and on battery, honouring idle inhibitors and waking on input.

Binding for the build agents `p5-wallpaper-video`, `p5-screensaver`,
`idle-policy` and for `shell-core` (section 13), together with the stubs in
`crates/hyper-shell/src/{wallpaper/video,screensaver,idle}/`: the stubs'
public items (names, types, signatures, doc comments) are as binding as this
text. Where something cannot work as written, implement the closest working
form, keep the other owners' files compiling, and report it under
`contract_issues`. `docs/SHELL.md` section 3 (conventions) and HyperTK's
`docs/API.md` section 2 apply.

**Fleet 5 (the shell runs only inside HyperWM).** The seams of section 4 have one backend each, the embedded one
(docs/SHELL-P7.md sections 7.4 to 7.6): the video seam is `wallpaper/video/embedded.rs` (frames handed to the
wallpaper window as an external image), the idle seams are the compositor's idle timeouts and output power. The client
backends described below (`WaylandIdleSource`, `IpcDisplayPower`, `backend::client` on a subsurface) are the original
contract and are removed. The screensaver's video plays through the same backend: a screensaver player request
(`Role::Screensaver`) hands its frames to the screensaver's own window with `set_external_image`
(docs/SHELL-P7.md section 7.4). Whether the frames show depends on HyperWM's `set_external_image` (a pending HyperWM fix,
docs/SHELL-P7.md section 12.1).

Contents: 1 Scope, 2 Ownership, 3 Conventions, 4 Seams, 5 Settings,
6 No migration, 7 Video seam, 8 The video wallpaper, 9 The screensaver, 10 The
idle policy, 11 IPC, 12 Dev hooks, 13 Requests to the shared files, 14 HyperDE,
15 Logging, 16 Tests, 17 Done.

## 1. Scope

| part | source | in the shell |
|---|---|---|
| video wallpaper | mpvbackground `app.rs` (wallpaper), `screen.rs`, `video.rs`, `notice.rs`, `hyprland.rs`, `config.rs` | `src/wallpaper/video/` |
| screensaver | mpvbackground `activity.rs`, `idle.rs`, `app.rs` (screensaver, requests, status), `ipc.rs`, `config.rs` | `src/screensaver/` |
| idle policy | DankMaterialShell `Services/IdleService.qml`, `Modules/Lock/FadeOverlayWindow.qml`, `core/internal/server/freedesktop/screensaver.go` (MIT); logind and UPower documentation | `src/idle/` |

Not ported: mpvbackground's settings window (hyper-settings has the pages,
its own contract), `install.sh`, the socket client (`mpvbackground --run` is
`hyper-shell ipc screensaver run`), libmpv and EGL (replaced by
hypertk-video), SIGHUP (settings apply at once). Origin headers: mpvbackground
files start with `// Ported from mpvbackground 0.0.1 (MIT):` / `//   <file>` /
`// See LICENSES/MIT-mpvbackground.txt.`; DMS files with the form
hyper-screenshot uses (`// Ported from DankMaterialShell (MIT), HyperDE's
tree:`); new files with `// hyper-shell, no QML counterpart: ...`.

## 2. Ownership

Whole files. Nobody edits another owner's file; private submodules only
inside one's own files (`src/x/y.rs` → `src/x/y/z.rs`).

**Final, written by this contract**: `src/wallpaper/mod.rs` (adds `pub mod
video;`), `src/wallpaper/video/mod.rs`'s module list, `src/screensaver/mod.rs`'s
module list, `src/idle/mod.rs`'s module list, this document.

| owner | files |
|---|---|
| `p5-wallpaper-video` | `src/wallpaper/video/{mod,playback,backend,notice,settings,fullscreen}.rs` (and private submodules); `tests/rig_wallpaper_video.rs`, `tests/wallpaper_video_support/` |
| `p5-screensaver` | `src/screensaver/{mod,activity,dismissal,status,settings,window}.rs`; `tests/rig_screensaver.rs`, `tests/screensaver_support/` |
| `idle-policy` | `src/idle/{mod,policy,source,settings,keys,system,screensaver_service,dim,gamepads}.rs`; `tests/rig_idle.rs`, `tests/idle_support/` |
| `shell-core` | the requests of section 13 in its files |

**Complete in the stubs** (their owner keeps and tests them): `idle/keys.rs`
(the section binder), the three settings files (props, fallbacks equal
to the catalogue's defaults, `values()`, the effective rules), the enums of
`playback.rs` with their nicks, `notice.rs`'s constants and `position`,
`fullscreen::fullscreen_on`, `dismissal::{Request::from_function,
may_be_the_toggle_keybind, key_press_dismisses}`, the pure helpers of
`video/mod.rs` that have bodies, `idle/system.rs::blocks`,
`screensaver_service::audio_only`, the headless constructors.

**Sequencing.** `IdlePolicy::new` (idle-policy), `VideoWallpaper::new`,
`with_parts` and `view` (p5-wallpaper-video) and `Screensaver::new`,
`IdleModule::new`, `ScreensaverModule::new` (their owners) come first, with a
working headless path: R4's `ALL_MODULES` change and R5 (every wallpaper
window makes a view) wait for them (section 13), and until they land those
requests stay out, so nobody else's tests break.

Cross-agent use: the screensaver uses `idle::{IdlePolicy, ScreensaverCommand,
source::IdleSource, source::fake}` and `wallpaper::video::{VideoWallpaper,
fullscreen, notice, playback, playback::fake}`; the video wallpaper reads
`IdlePolicy::displays_off`. Tests that need another agent's fake fail until
it lands; write them against this contract anyway.

## 3. Conventions

- Components as `docs/SHELL.md` section 3: `pub fn new(shell: &Shell) ->
  Rc<Self>`, windows `Result<Rc<Self>, hypertk::Error>`, members `Prop`,
  `Memo`, `Signal`; closures capture `Weak`.
- **Singletons, made on first use** (context accessors, section 13 R2):
  `idle_policy()`, `video_wallpaper()`, `screensaver()`. Construction never
  reaches a singleton that reaches back: `IdlePolicy::new` touches neither of
  the others; `VideoWallpaper::new` reads `idle_policy()`; `Screensaver::new`
  reads both. Each also has `with_parts(shell, parts)` for tests with fakes.
- **Modules** `Idle` and `Screensaver` (`load_module`, R4) start the policy
  and the screensaver and register their IPC targets. The video wallpaper
  needs no module: the `Wallpaper` module's windows take its views (R5).
- Times: `std::time::Instant` and `Duration` as in mpvbackground; settings
  in whole seconds (`u`), 0 = off.
- JSON answers through `crate::ipc::js_json` on `serde_json::Value`s built
  with `json!` (members sorted, the order mpvbackground's answers had).
- Stubs start with `#![allow(unused_variables, dead_code)]`; the owner
  removes it when the file is done, keeps the file free of warnings and
  clippy findings (`-D warnings`).
- Secrets: none here. No path of this machine in code, tests or data; test
  videos are made at test time under `CARGO_TARGET_TMPDIR`.

## 4. Seams

Everything that touches the compositor sits behind an interface without
Wayland types; the embedded backend (PORT-MAP P7) is the only one now. The
"client backend" column is the original contract's and is removed:

| seam | file | client backend (removed) | embedded backend |
|---|---|---|---|
| `IdleSource` → `IdleWatch` (idle after a timeout without input; with or without inhibitors) | `idle/source.rs` | `WaylandIdleSource`: hypertk-svc-wayland `IdleNotifier::new(&app.connection(), &app.globals(), seat)`, `watch(timeout, honor_inhibitors)`, its `subscribe` into the watch's prop | the compositor's idle tracker |
| `DisplayPower` (all outputs on/off) | `idle/source.rs` | `IpcDisplayPower`: `HyperwmState::dispatch(DPMS_OFF_DISPATCH / DPMS_ON_DISPATCH)` = HyperWM's classic `dpms off` / `dpms on`; not available outside HyperWM | the compositor's output power |
| `FullscreenOutputs` (outputs showing a real fullscreen window) | `wallpaper/video/fullscreen.rs` | the HyperWM adapter's `monitor_places` and `clients` (R3) | the compositor's windows |
| `VideoBackend` → `VideoPlayer` (probe, player with an item, pause) | `wallpaper/video/playback.rs` | hypertk-video (`backend.rs`, section 7) | frames into the compositor's scene |
| `LockLink` (lock request, locked) | `idle/mod.rs` | `ShellState::lock_requested` / `ShellState::locked` (P4's Lock module answers and binds them) | unchanged |

Windows (screensaver, dim overlays) are HyperTK `LayerWindow`s, which the
embedded backend provides itself. The wallpaper's video is an item in the
wallpaper window (section 8), so it needs no surface of its own.

## 5. Settings

Three sections of `hyper-shell.lua`, `screensaver`, `wallpaper_video` and `idle` (the shell's own keys, formerly the
three child schemas of `org.hyperde.shell`; they are the tables of hyper-shell-logic's catalogue, docs/SHELL.md section
11, and the former key names with dashes become underscores: `dim-ac` is `idle.dim_ac`), bound with `idle::keys::KeySet`
(complete): `bind(source, section)` binds the section's keys on the shell's settings source (`Settings::source`),
`in_memory(section)` keeps the built-in defaults, `prop(key, fallback)` (the fallback is used only when the catalogue lacks
the key; the settings' tests assert fallback = catalogue default for every key). Every change applies at once, whoever
writes it (the settings application, an editor).

**`screensaver`** (formerly `org.hyperde.shell.screensaver` at `/org/hyperde/shell/screensaver/`;
mpvbackground's `screensaver` section; `idle_timeout_secs` moved to the idle
section; the key names below are the former dashed ones, the Lua keys use underscores):

| key | type | default | mpvbackground |
|---|---|---|---|
| `enabled` | `b` | `true` | `enabled` |
| `video` | `s` | `''` | `video` (`''` = none) |
| `outputs` | `as` | `[]` | `outputs` (manual control only) |
| `wait-for-fullscreen` | `b` | `true` | `wait_for_fullscreen` (manual control only) |
| `gamepad-activity` | `b` | `true` | `gamepad_activity` (manual control only) |
| `manual-control` | `b` | `false` | `manual_control` |
| `hdr-mode` | enum `HdrMode` | `'passthrough'` | `hdr.mode` |
| `hdr-peak-nits` | `u` 0–10000 | `0` | `hdr.peak_nits` (0: the output's peak, below) |
| `tone-mapping` | enum `ToneMapping` | `'auto'` | `hdr.tone_mapping` |
| `peak-detection` | `b` | `true` | `hdr.peak_detection` |

**`wallpaper_video`** (formerly `org.hyperde.shell.wallpaper-video`):
`enabled` `b` `false`; `video` `s` `''`; `outputs` `as` `[]` (all);
`hdr-mode`, `hdr-peak-nits`, `tone-mapping`, `peak-detection` as above.

**`idle`** (formerly `org.hyperde.shell.idle`; seconds without
input, 0 = off):

| key | type | AC default | battery default |
|---|---|---|---|
| `enabled` (the stages dim, lock, displays off, suspend) | `b` | `true` | |
| `honor-inhibitors` | `b` | `true` | |
| `dim-ac`, `dim-battery` | `u` | `0` | `120` |
| `dim-level` (black overlay opacity) | `d` 0.1–0.9 | `0.6` | |
| `screensaver-ac`, `screensaver-battery` | `u` | `300` (mpvbackground's) | `180` |
| `lock-ac`, `lock-battery` | `u` | `0` | `0` |
| `displays-off-ac`, `displays-off-battery` | `u` | `600` | `300` |
| `suspend-ac`, `suspend-battery` | `u` | `0` | `900` |
| `suspend-action-ac`, `suspend-action-battery` | enum `SuspendAction` | `'suspend'` | `'suspend'` |
| `locked-displays-off` (while the lock screen is up) | `u` | `60` | |
| `fade-seconds` (fade to black before lock and displays off; DMS's grace periods) | `u` 0–60 | `5` | |
| `lock-before-suspend` | `b` | `true` | |

Choices (the keys are strings of the catalogue, the nicks the values): `hdr_mode` (`passthrough`, `tonemap`);
`tone_mapping` (`auto`, `spline`, `bt.2390`, `bt.2446a`, `st2094-40`, `st2094-10`, `hable`, `mobius`, `reinhard`,
`clip` — mpv's names, mpvbackground's `mpv_name`); `suspend_action_*` (`suspend`, `hibernate`,
`suspend-then-hibernate`, `hybrid-sleep` — logind's methods). Ranges: `hdr_peak_nits` 0–10000 (0: the output's peak),
`dim_level` 0.1–0.9, `fade_seconds` 0–60.

hyper-settings writes these keys (its contract reads this section); the
shell never writes them.

## 6. No migration

There is no migration. The keys of section 5 live only in `hyper-shell.lua` (and the shell's state file); neither the
former dconf keys nor the configuration file of the program the screensaver and the video wallpaper were ported from is
read, detected or imported. A value kept there before is set again in `hyper-shell.lua`, by hand or in the settings
application (docs/SHELL.md section 11; `../hyperwm/docs/CONFIG.md` sections 1, 2 and 12 for the files, the layers and
their priority). The `ron` crate that the import needed (R6) is no longer used.

## 7. Video seam

`playback.rs` holds the seam and mpvbackground's video rules; `backend.rs` held the client backend (removed in fleet
5: the one backend is `wallpaper/video/embedded.rs`, docs/SHELL-P7.md section 7.4, which makes its `VideoContext` on the
compositor's device, polls `SharedOutput::take_frame` and hands each frame to the wallpaper window with
`set_external_image`; when the host has no device or answers `Unsupported`, it logs once and the still wallpaper shows).
The bullets below describe the client backend as it was built and stay as the record of the video rules it applied
(hypertk-video's probe, `Player`, HDR modes and notices), which the embedded backend uses the same way.

- `VideoBackend::probe(path, done)`: container, codec, HDR, and whether
  this device decodes it in hardware, bounded by `PROBE_TIMEOUT` (5 s), one
  probe at a time (mpvbackground's `probe::probe` turns), `done` on the main
  loop. Results: `Playable{codec, hdr}`, `SoftwareOnly{codec, hdr}`,
  `Unplayable{reason}`, `Failed{reason}` (says nothing about the file).
- `VideoProbe` (per function, cached by path + modification time + length
  until the file changes or a reload forces it): `NotSet` (no or empty
  path), `Missing(path)` (not an existing regular file, links followed),
  `Pending(path)`, `Done(path, result)`; `content_of` = mpvbackground's
  `content()`: `NotSet` → `Notice::NoVideo(role)`, `Missing` →
  `NotFound(path)`, `SoftwareOnly` → `Unsupported{path, "the graphics
  hardware cannot decode <CODEC upper case>"}`, `Unplayable` →
  `Unsupported{path, reason}`, else `Video(path)`. A probe pending for
  `WAIT_LIMIT` (11 s) becomes `Done(Failed("probing timed out"))`.
- `VideoBackend::player(&PlayerRequest{path, hdr, role, screen})` →
  `VideoPlayer`: looped, muted, own clock; `item()` fills its parent, the
  frame fitted and centred on black; `set_paused` keeps the last frame;
  `failure()` (software decoding seen after playback started, a decode
  error) switches the surface to `failure_notice`. HDR, per mpvbackground's
  "mpv options per screen": the HDR path when
  the video is HDR, `hdr.mode` is passthrough, the compositor offers
  `wp_color_manager_v1` with `set_luminances` and the screen's output reports
  PQ; then the frames are tagged PQ/BT.2020 with luminances `(min 0.005,
  max = the frame's peak, reference 203)` cd/m² and the stream's mastering
  display, MaxCLL and MaxFALL (limited to that peak; docs/SHELL-P7.md
  section 7.4); else SDR (gamma 2.2, BT.709), tone-mapped with
  `tone_mapping`, `peak_nits` and `peak_detection` for HDR content. The
  target peak `peak_nits` is the user's when set (100 to 10000); 0, the
  default, follows the output: the maximum luminance of its HDR colour
  description (1000 while unknown), where mpvbackground had a fixed 1000.
  A screen's switch between SDR and HDR remakes its wallpaper player.
  `color_management()` is `status`'s `color_management`; `output_is_pq(screen)` is mpvbackground's `is_pq` of the screen's output
  (its colour description names ST 2084; false while unknown).
  `wants_hdr_path(hdr, video_hdr, color_management, output_is_pq)` is
  mpvbackground's, with `VideoProbe::plays_hdr()` (the probe said HDR and the
  screens play the video) as `video_hdr`: when a surface's player is made, the
  screensaver and the wallpaper log the path it asks for with
  `surface_log_line` (mpvbackground's `new_screen` line), as mpvbackground
  decides it when it makes the screen; the backend logs when the path in use
  changes (the subsurface passes frames through, or not).
- **Client backend** (`backend::client`): hypertk-video as its contract
  `docs/api/hypertk-video.md` names it — its probe for `probe`, a `Player`
  per screen whose output is the item for the window (a scene texture, or
  the subsurface path that the backend chooses for HDR passthrough), its
  pause, its events for `failure`. hypertk-video has its own `HdrSettings`,
  `HdrMode`, `ToneMapping`, `Role` and `Notice`: the backend maps the shell's
  types onto them (the shell keeps its own so that the seam, the settings and
  their tests do not depend on hypertk-video). Its own notice drawing is not
  used: the shell draws notices (`NoticeView`) so that headless tests and a
  missing backend look the same. The item must follow its parent's opacity
  and scale (the desktop's fade and grow when it is raised): where the frames
  go on a subsurface, the backend composites them while the item is
  translucent or transformed. A curve hypertk-video does not implement
  falls back to its default (BT.2390), logged once at debug. `None` only
  headless or when hypertk-video cannot start (surfaces then show black).
  The calls, all public items of hypertk-video's stubs: one
  `VideoContext::new(&app.vulkan(), app.renderer(), &app.event_loop())` and
  one `WaylandOutputs::new(&app.connection(), &app.globals(),
  &app.event_loop())` per process; **probe**: `hypertk_video::probe(path)` on a
  worker thread (it blocks on file I/O; the result comes back through
  `EventLoop::channel`, a `PROBE_TIMEOUT` timer answers `Failed("probing timed
  out")` first), then on the main thread `VideoContext::capabilities().check(
  &info.format)`: `Ok` → `Playable`, `Err` → `SoftwareOnly`; `codec` is mpv's
  codec name of `info.format.codec` (`h264`, `hevc`, `av1`, so the notice says
  "cannot decode HEVC" as mpvbackground's does), `hdr` is `info.is_hdr()`;
  `Err(Notice::Unsupported { reason, .. })` → `Unplayable { reason }`, any other
  notice → `Unplayable` with its `details()` joined; **player**: one
  `hypertk_video::Player` per `PlayerRequest` (per screen, as mpvbackground runs
  one mpv per output, so that `set_paused` pauses one screen; hypertk-video's
  "one Player per function" is per function and screen here), `Player::new(ctx,
  PlayerOptions { role, hdr, .. })`, `set_source(Some(path))`; the item is a
  `hypertk::CaptureView` of `player.texture()` and, for the HDR path, a
  `player.add_surface_output(outputs, &window.surface(), SurfaceOutputOptions {
  display, fill, above_parent: false, .. })` with `set_geometry` from the item's
  window rect and `set_display(DisplayColor { hdr })` from
  `hypertk_svc_wayland::color::OutputColor::is_hdr()` of the screen, made
  visible only while the item is opaque and untransformed (else the texture is
  shown); `set_paused`, `failure()` from `PlayerEvent::Notice(Some(notice))`
  after the first frame (`PlayerFailure::Error(notice details)`; hypertk-video
  never decodes in software, so `PlayerFailure::SoftwareOnly` comes only from
  the fake), the path in use = `SurfaceOutput::path() ==
  Some(OutputPath::Passthrough)` (logged when it changes); **color_management** =
  `WaylandOutputs::color_support()`'s `available && set_luminances`;
  **output_is_pq**: a `hypertk_svc_wayland::color::OutputColor` per screen,
  made when the backend starts and when a screen appears (followed through
  `screen_names`), so that the description is known by the time a probe
  answers and a player is made. The probe queue, the pause before the first
  frame and the subsurface rules are functions of their own, unit-tested
  without a GPU (`backend::tests`).
- **Fake** (`playback::fake`, tests): probes answer from a table (default
  `Playable{"h264", false}`) on the next idle callback; players are records
  with a plain item, a paused flag and a settable failure.

**Notices** (`notice.rs`): titles "No video selected", "Video file not
found", "Video format not supported"; details "Choose a video in the
screensaver settings." / "... wallpaper settings." (PORT: mpvbackground named
itself), the short path (`MAX_PATH_CHARS` 64: head, "…", the last two
thirds), the reason. `describe()` = `"{title} ({path}: {reason})"` /
`"{title} ({path})"` / `"{title}"`. `NoticeView`: black, title at
`TITLE_SIZE`/720 and details at `DETAIL_SIZE`/720 of the item's height,
`TITLE_COLOR` B0B0B0 and `DETAIL_COLOR` 787878, the shell's sans-serif,
centred lines, the block centred at `position(step)` × size; `step` + 1 every
`SHIFT_INTERVAL` (60 s) while visible. A notice is always SDR.

## 8. The video wallpaper

`VideoWallpaper` (context singleton). Its view on each screen is an item in
the wallpaper window's face (`WallpaperWindow`, Modules/Wallpaper), above the
image loader and under the desktop's icons (R5): no second background
surface, no layer rule, and the raised desktop at home shows the video too.

- `covers(screen)` = `wants_wallpaper(values, screen)`: `enabled` and the
  screen in `outputs` (empty = all). While a view covers, `covering` is true:
  the window's image loader goes inactive, the view shows the player's item,
  or a `NoticeView` for `content_of(probe)`, or black until the probe
  answers. Not covering: invisible, no player.
- The probe runs only while enabled; a settings change of the section is
  `wallpaper_reload(old, new)`: `Keep` (unchanged), `Remake` (players made
  again, the probe refreshed), `Remove` (players dropped). `reload()` (from
  `screensaver reload`) forces a new probe and remakes.
- Pausing (`paused` = `pause_reason`): "the displays are off" (the idle
  policy's `displays_off`), "the screensaver covers it" (`under_screensaver`
  contains the screen, set by the screensaver: every screen in the automatic
  mode, the covered ones with manual control), "a fullscreen window is on it"
  (`fullscreen.outputs` contains it); the player resumes when the reason is
  gone. A paused player that never presented draws its first frame.
- `status(connected)`: `wallpaper_status`: `{"enabled", "notice" (null while
  off), "outputs" (connected outputs it covers, also while off), "paused_on",
  "shown_on", "video", "video_hdr" (false while off)}`.

**As built (p5-wallpaper-video)**, where the build differs from or adds to
sections 7 and 8:

- The views follow the section as last applied (`wallpaper_reload` of the old
  and the new values) together with a remake counter, so one settings change
  (or `reload()`) makes each player once; `covers()` still reads the live
  settings.
- `wallpaper_status` inserts its members in sorted order: the workspace's
  serde_json has `preserve_order` (hyper-shell-logic needs it), so `json!`
  keeps the order given.
- Without a backend an existing file's probe is `Done(Failed("no video
  backend"))` (the content is the video; surfaces show black). The screensaver has no backend inside HyperWM yet
  and shows black (docs/SHELL-P7.md section 12.2).
- `backend::client` returns one backend per process (a thread-local weak
  handle): the wallpaper and the screensaver share one `VideoContext`, one
  `WaylandOutputs` and one probe queue, whose turns pass on at an answer or at
  `PROBE_TIMEOUT`.
- A notice that the player raises at any time (also before its first frame:
  a file the probe passed but the decoder refuses) is its `failure()`
  (`PlayerFailure::Error` with the notice's reason).
- The HDR subsurface is shown only while the item and its ancestors are
  visible, opaque and unscaled and, for the wallpaper, while the desktop is not
  raised (the raised desktop draws its own surface under the video); else the
  tone-mapped scene texture shows. A pause asked before the first frame waits
  for it.
- `playback::fake`: `players` holds weak handles (a dropped player is gone),
  `hold_probes` keeps probes unanswered, `player_error` fails `player`,
  `set_probe`, `made_for`, and `test_dir` (unit tests have no
  `CARGO_TARGET_TMPDIR`: their files go under `<target>/tmp/hyper-shell/`).
- Rig tests (`tests/rig_wallpaper_video.rs`) write the wallpaper's keys into the rig's `hyper-shell.lua` once the
  shell runs (the shell follows the file; settings apply at once)
  and use testsrc2 at 24 frames per second (30 frames loop in 1.25 s, so two
  screenshots 1 s apart differ); the picture check compares five points around
  the centre (the rig's cursor sits at the very centre, on an edge between two
  bars) with ffmpeg's decoding, at least three within 12 per channel.

## 9. The screensaver

`Screensaver` (context singleton), started by the `Screensaver` module.

**State machine** (`activity.rs`, mpvbackground's table unchanged, every row
a unit test):

| state | input | actions | next |
|---|---|---|---|
| Waiting | `Idled{fullscreen:false}` | `Show` | Shown |
| Waiting | `Idled{fullscreen:true}`, wait for fullscreen | `StartFullscreenPolling` | Gated |
| Waiting | `Idled{fullscreen:true}`, no wait | `Show` | Shown |
| Waiting | `Gamepad`, `Reload` | `RearmIdle` | Waiting |
| Waiting | `Activate`, `Toggle{just_dismissed:false}` | `Show` | Shown (forced) |
| Waiting | `Resumed`, `Fullscreen(_)`, `SurfaceInput`, `Deactivate`, `Toggle{true}` | — | Waiting |
| Gated | `Fullscreen(true)` | — | Gated |
| Gated | `Fullscreen(false)`, `Reload` | `StopFullscreenPolling`, `RearmIdle` | Waiting |
| Gated | `Resumed` | `StopFullscreenPolling` | Waiting |
| Gated | `Activate`, `Toggle{false}` | `StopFullscreenPolling`, `Show` | Shown (forced) |
| Gated | `Gamepad`, `SurfaceInput`, `Deactivate`, `Idled{..}`, `Toggle{true}` | — | Gated |
| Shown, manual control | `Resumed`, `Gamepad`, `SurfaceInput` | — | Shown |
| Shown | `Resumed`, `Gamepad`, `SurfaceInput`, `Deactivate`, `Toggle{..}` | `Hide`, `RearmIdle` | Waiting |
| Shown | `Reload` | `Hide`, `Show`, `RearmIdle` | Shown (keeps forced) |
| Shown | `Idled{..}`, `Fullscreen(_)`, `Activate` | — | Shown |

**Idle timer**: one `IdleWatch` from the policy's `source`, as
`dismissal::watch(shown, timeout, input_only_supported)` says: while shown,
the dismiss watch (`DISMISS_WATCH` 1 s; input only when the source has it, so
a playing video elsewhere cannot hold it); else the policy's
`screensaver_timeout` (honouring inhibitors: a video player keeps the
screensaver away), none when it is 0 or the screensaver is off. `RearmIdle`
drops and makes the watch; a change of `screensaver_timeout` is `Reload` while
it is not shown (while shown it applies at the next `RearmIdle`: the dismiss
watch does not depend on it, and `Reload` would restart the video whenever an
inhibitor or the power source changes).
`idled` → `Idled{fullscreen}` with `fullscreen = effective_wait_for_fullscreen
&& state == waiting && fullscreen.on(effective_outputs)`; `resumed` →
`Resumed`. Gated follows `fullscreen.outputs` (its change is
`Fullscreen(on)`), instead of polling.

**Inputs from elsewhere**: the policy's `gamepad` → `Gamepad` (only while
`effective_gamepad_activity`); its `screensaver_commands`: `Activate` →
`Activate` (refused like `run` while off), `Hide(reason)` → `Deactivate`;
settings changes → `set_wait_for_fullscreen(effective)`,
`set_manual_control`, then `Reload`; `enabled` turned off while shown →
`Deactivate` first (mpvbackground's reload).

**Show**: a `ScreensaverWindow` on every screen `values.covers(screen)`
(screens that appear while shown get one, screens that go lose theirs); each
shows `Shows::Black`, then, once the probe answers (or `WAIT_LIMIT`), the
player (`PlayerRequest` with the screensaver's `hdr`) or the notice;
`mark_shown(now)`. Sets `IdlePolicy::screensaver_shown`, the wallpaper's
`under_screensaver` (covered screens), and starts the notice shifts.
**Hide**: windows closed, players dropped, `screensaver_shown` false,
`under_screensaver` empty.

**Window** (`window.rs`): overlay layer, all anchors, size 0×0, exclusive
zone -1, keyboard on demand (mpvbackground's change from exclusive: an
uncovered output stays usable), input region the whole window, the cursor
hidden over it, namespace `hyper-shell:screensaver`. Surface input
(`SurfaceEvent::Input`) after `INPUT_GRACE` (500 ms): a key press that
`key_press_dismisses` (modifiers alone do not), a button press, a scroll,
pointer motion where `PointerOrigin::moved_far` (the first motion after
entering never; then beyond `POINTER_SLOP` 16 logical px from the entry).

**Requests** (`handle_request`): `refusal_while_off` first (`Activate`,
`Toggle` while off answer `SCREENSAVER_OFF`); `Activate` → `Activate`;
`Deactivate` → `Deactivate`; `Toggle` → `Toggle{just_dismissed}` with
`toggle_just_dismissed(last_input_dismissal.take(), now, manual_control)`,
where `last_input_dismissal` is set when a `Resumed` input produced `Hide`
(`may_be_the_toggle_keybind`); `Reload` → re-read the settings, `probe.refresh
(video, force=true)`, the wallpaper's `reload()`, `Reload` → `ok`; `Status` →
`js_json(status())`. Answers: `ok`, the refusal, the JSON.

**Status** (`status_value`): `{"color_management", "forced", "gamepads"
(open gamepads while gamepad activity counts and the screensaver is on, else
0), "idle_timeout_secs" (the policy's power-source value of
`screensaver-*`, not gated), "manual_control", "notice", "outputs"
(connected outputs it covers), "screensaver_enabled", "shown_on", "state",
"video", "video_hdr", "wallpaper"}`.

## 10. The idle policy

`IdlePolicy` (context singleton): made by `new`, armed by `start` (the `Idle`
module). Derived state:

- `on_battery` = `IdleSystem::on_battery` (UPower `OnBattery`; no UPower =
  AC); `timeouts` = `settings.timeouts(on_battery)`.
- **The gate** `inhibited` = `!enabled` or Keep awake on (`KeepAwake::on`:
  its compositor inhibitor sits on a 1×1 bottom-layer surface that a
  fullscreen window occludes, so the policy also reads it, as DMS reads
  `SessionService.idleInhibited`) or any org.freedesktop.ScreenSaver
  inhibitor or logind's `BlockInhibited` contains `idle`. `inhibitors` lists
  them (`keep-awake`, `screensaver-dbus` with app and reason, `logind`).
- The compositor's own inhibitors are honoured by the watches
  (`honor-inhibitors`, default on).
- `screensaver_timeout` = `timeouts.screensaver`, but 0 while Keep awake, a
  D-Bus inhibitor or logind's `idle` block holds, while locked, or while the
  displays are off (independent of `enabled`: the screensaver has its own
  switch).

**Watches**: one per stage of `Timeline::armed(timeouts)` (none while the
gate is closed; `Dim`, `Lock`, `DisplaysOff` only while not locked;
`LockedDisplaysOff` while locked when `locked-displays-off` > 0, else
`DisplaysOff` stays armed while locked; `Suspend` always), each
`source.watch(Duration::from_secs(t), honor_inhibitors)`. A watch turning
idle is `StageIdle(stage)`, any watch resuming is `Active`. While the displays
are off, a wake watch (1 s, input only when supported, else honouring) whose
`resumed` is `Wake`. `RearmAll` drops and remakes every stage watch (so each
counts from now; the wake watch is never rearmed, DMS's rule). Without a
source: nothing is armed (logged once).

**Timeline** (`policy.rs`, pure; every row a unit test). `F` =
`fade-seconds`.

| input | condition | actions | state after |
|---|---|---|---|
| `StageIdle(Dim)` | open gate, not locked, not dimmed, no fade, displays on, screensaver hidden | `Dim(true)` | dimmed |
| `StageIdle(Lock)` | open gate, not locked, no fade to lock | F > 0, no fade and displays on: `StartFade(Lock)`; else (F = 0, a fade to displays-off running or held, displays off): `Dim(false)` if dimmed, `Lock` | fading Lock (the fade takes the dim's overlays: not dimmed) |
| `StageIdle(DisplaysOff)` | open gate, displays on, no fade | F > 0 and not locked: `StartFade(DisplaysOff)`; else `Dim(false)` if dimmed, `HideScreensaver`, `DisplaysOff`, `IdleHint(true)` | fading, or displays off |
| `StageIdle(LockedDisplaysOff)` | locked, displays on | `HideScreensaver`, `DisplaysOff`, `IdleHint(true)` | displays off |
| `StageIdle(Suspend)` | lock before suspend, not locked | `Lock` | suspend pending |
| `StageIdle(Suspend)` | sleep blocked | — | suspend pending |
| `StageIdle(Suspend)` | otherwise | `Suspend` | |
| `FadeDone` | fading Lock | `Lock` | black Lock (held until locked) |
| `FadeDone` | fading DisplaysOff | `HideScreensaver`, `DisplaysOff`, `IdleHint(true)` | black DisplaysOff, displays off |
| `Active` | fading (not completed) | `CancelFade` | |
| `Active` | dimmed | `Dim(false)` | |
| `Active` | | (a black Lock holds; displays stay off until `Wake`) | suspend not pending |
| `Wake` | displays off | `CancelFade` if black DisplaysOff, `DisplaysOn`, `IdleHint(false)`, `RearmAll` | displays on |
| `Gamepad` | | as `Wake` when displays off; `CancelFade` if fading or black DisplaysOff; `Dim(false)` if dimmed; `RearmAll` | suspend not pending |
| `Inhibited(true)` | | `CancelFade` if fading (not a held black), `Dim(false)` if dimmed, `RearmAll` | gate closed, suspend not pending |
| `Inhibited(false)` | | `RearmAll` | gate open |
| `Locked(true)` | | `CancelFade` if fading or black Lock, `Dim(false)` if dimmed, `HideScreensaver`, `RearmAll`; then `Suspend` if pending and sleep not blocked | locked |
| `Locked(false)` | | `RearmAll` | not locked |
| `SleepBlocked(false)` | suspend pending, (not lock before suspend, or locked) | `Suspend` | not pending |
| `SleepBlocked(false)` | suspend pending, lock before suspend, not locked | `Lock` | suspend pending |
| `SleepBlocked(b)` | otherwise | — | |
| `ScreensaverShown(true)` | | `Dim(false)` if dimmed, `IdleHint(true)` | |
| `ScreensaverShown(false)` | displays on | `IdleHint(false)` | |
| `Reconfigured` | | `RearmAll` | |

Every other input in a state not listed does nothing. The runtime applies
actions in order: `Dim(b)` → `FadeOverlays::dim(Some(dim_level) / None)`;
`StartFade(k)` → `FadeOverlays::fade(k, F)` (its `completed` → `FadeDone`, its
`input` → `Active`); `CancelFade` → `cancel`; `Lock` → `LockLink::request`;
`DisplaysOff`/`DisplaysOn` → `DisplayPower::set_on`; `HideScreensaver` →
`screensaver_commands.emit(Hide(reason))`; `Suspend` →
`IdleSystem::suspend(settings.suspend_action(on_battery))`; `IdleHint(b)` →
`set_idle_hint(b)`; `RearmAll` → the watches. Inputs from the state:
`inhibited` → `Inhibited`, `lock.locked` → `Locked`, `sleep_blocked` →
`SleepBlocked`, `screensaver_shown` → `ScreensaverShown`, a change of
`timeouts`, `fade-seconds` or `lock-before-suspend` → `configure` +
`Reconfigured`, `gamepads.activity` → `Gamepad` (and forwarded on `gamepad`).
A monitor that appears while the displays are off is turned off too (DMS's
`reapplyDpmsIfNeeded`). `stop()` turns the displays on if the policy turned
them off.

**Dim and fade overlays** (`dim.rs`, DMS's FadeOverlayWindow): per screen an
overlay `LayerWindow` (all anchors, exclusive zone -1, namespace
`hyper-shell:idle-fade`, black `Rectangle`), made while an overlay is shown.
Dim: opacity to `dim-level` over `DIM_IN_MS` (1000, OutCubic), keyboard none,
empty input region. Fade: opacity 0 → 1 over F s (OutCubic), keyboard
exclusive and input region the whole window (a key or pointer press →
`input`); at ≥ 0.99 `completed`; a completed Lock fade holds black until the
lock is up, a completed DisplaysOff fade until the displays come back;
`cancel` fades out over `FADE_OUT_MS` (250). Headless: no windows, the same
states and timers.

**org.freedesktop.ScreenSaver** (`screensaver_service.rs`, DMS's listener):
`serve(Bus::session())` requests `org.freedesktop.ScreenSaver` (paths
`/ScreenSaver`, `/org/freedesktop/ScreenSaver`) and `org.gnome.ScreenSaver`
(`/org/gnome/ScreenSaver`) with do-not-queue (a name owned by an idle daemon
stays its: logged at info, not served). Interface (both names, the same
methods): `Inhibit(s app, s reason) → u` (empty app or reason:
`org.freedesktop.DBus.Error.InvalidArgs`; `audio_only(reason)`: cookie 0, no
inhibitor; else the next cookie from 1, app shortened by `app_name`),
`UnInhibit(u)` (unknown cookies ignored), `GetActive() → b` (= `active`, the
screensaver shown), `SetActive(b)` and `Lock()` (→ `requests`), signal
`ActiveChanged(b)` on every change of `active`. A peer that leaves the bus
(`NameOwnerChanged` to "") loses its inhibitors. The policy wires
`active` = `screensaver_shown`, `SetActive(true)` → `Activate`,
`SetActive(false)` → `Hide("SetActive(false)")`, `Lock` → `LockLink::request`.

**Gamepads** (`gamepads.rs`): hypertk-svc-hardware `Gamepads::new(&Roots)`
(`Roots::new(root/sys, root/dev)` with `HYPER_SHELL_GAMEPAD_ROOT`, else the
system's, read only); `Activity` → `activity`; `count` follows
`Added`/`Removed`; `Denied` logged once per node at info.

**logind and UPower** (`system.rs`): `connect(Bus::system(), shell.hooks.session_id
.as_deref())`: hypertk-svc-system `UPower::new` (`on_battery`, `UPowerChange`
to follow), `Logind::connect(bus, session)` (the session from
`DevHooks::session_id`, P4's hook for `XDG_SESSION_ID`) for `power(action, false)` and `set_idle_hint`, and a
property watch of `org.freedesktop.login1.Manager.BlockInhibited` on
`/org/freedesktop/login1` (hypertk-dbus's property cache, or
`PropertiesChanged`) parsed with `blocks`. Absent services: AC, nothing
blocked, requests logged as failed. Where P4's logind adapter
(`shell.services.logind`, docs/SHELL-P4.md) already offers the session,
`power` and `set_idle_hint`, `IdleSystem` may use it instead of a second
connection (same behaviour, nothing public changes). Lock before suspend relies on P4: the
policy only requests the lock and waits for `locked`; P4 handles
`PrepareForSleep` for suspends from elsewhere.

**Status** (`idle status`): `{"dimmed", "display_power" (available),
"displays_off", "enabled", "fading" (null, "lock", "displays-off"),
"idle_source" (a source exists), "inhibited", "inhibitors" ([{"app",
"reason", "source"}]), "locked", "on_battery", "screensaver_timeout",
"sleep_blocked", "started", "state" (`Timeline::state_name`),
"suspend_action" (nick), "timeouts" ({"dim", "displays_off", "lock",
"locked_displays_off", "screensaver", "suspend"}), "watches" (["dim:120",
...]: the armed stages as `name:seconds`)}`.

**Build notes** (idle-policy, where the build had to choose):

- `IdleSystem::connect(bus, session)` and `ScreenSaverService::serve(bus)` take a bus at hand, but `Bus::system()` and
  `Bus::session()` are async: `IdlePolicy::new` uses the crate-private `IdleSystem::connect_system(session)` and
  `ScreenSaverService::serve_session()`, which await the bus on the loop and then do the same (until then: AC, nothing
  blocked, nothing served). `connect` and `serve` stay for the tests.
- `IdleSystem` calls the session's `SetIdleHint` through `Logind::connect(bus, Some(session))` only when there is a
  session; the suspend methods go through that `Logind` when it is connected, else straight to the manager
  (`org.freedesktop.login1.Manager.<Method>(false)`), so they work without a session.
- `inhibitors`' texts: `keep-awake` with reason "Keep awake is on", `screensaver-dbus` with the caller's app and reason,
  `logind` with reason "an idle inhibitor lock".
- A fade's `completed` comes from a timer of `F × 0.7846` s, where OutCubic reaches 0.99 (DMS's threshold), on windows
  and headless alike; the overlays' black is one opacity animated on the app clock that every screen's rectangle
  follows. A key press, pointer press or button press on a fade's overlay is `input`.
- The headless tests shorten the settings' second with a test-only `IdlePolicy::set_time_unit` (1 ms), so the
  timeouts of 50 to 200 ms are the settings' values; the wake watch is one such second.
- `rig_idle.rs` writes its settings right after the start (into the rig's `hyper-shell.lua`, which the shell follows); every change
  applies at once and re-arms the stages, so the effect is the same as writing them before.
- Review (review-p5) changed three rows, each with regression tests: `StageIdle(Lock)` locks at once while a fade to
  displays-off runs or its black is held with the displays off (it was ignored there, so with `fade-seconds` > 0 and a
  lock timeout longer than the displays-off one the session never locked); `StageIdle(Suspend)` with lock before
  suspend locks first also while sleep is blocked, and `SleepBlocked(false)` asks for the lock again when it has not
  come up (as DMS's `runSleepAction` locks before it tries and retries when the inhibitor goes; the suspend used to
  stay pending for good). The org.freedesktop.ScreenSaver names are claimed by `start` and given back by `stop` (a
  shell without the `Idle` module served them for a policy that never ran), and `stop` takes back the session's
  `IdleHint` it set.

## 11. IPC

Targets register when their modules start, after `shell` and `frame`:

| target | function | answer |
|---|---|---|
| `screensaver` | `run(): string` | `ok`, or `error: the screensaver is turned off in the settings` (mpvbackground `--run`) |
| `screensaver` | `preview(): string` | the same as `run` (for a settings page's Preview; hyper-settings has no Preview button in this fleet, docs/SETTINGS.md) |
| `screensaver` | `kill(): string` | `ok` (`--kill`) |
| `screensaver` | `toggle(): string` | `ok`, or the refusal (`--toggle`, SUPER+O) |
| `screensaver` | `reload(): string` | `ok` |
| `screensaver` | `status(): string` | the JSON of section 9 |
| `idle` | `status(): string` | the JSON of section 10 |

## 12. Dev hooks

| variable | read by | effect |
|---|---|---|
| `HYPER_SHELL_GAMEPAD_ROOT` (new) | `idle/gamepads.rs` through `DevHooks::gamepad_root` (R2) | a directory with `sys/` and `dev/` standing in for `/sys` and `/dev` (rig tests: an empty one) |
| `XDG_SESSION_ID` (`DevHooks::session_id`, P4's) | `idle/system.rs` through `IdleSystem::connect`'s `session` | logind's session for `SetIdleHint` |
| `DBUS_SYSTEM_BUS_ADDRESS` | `Bus::system()` | the rig's private bus stands in for the system bus (tests/common already sets it) |

## 13. Requests to the shared files

For `shell-core` (R5: next-frame-dock), to apply as written; independent of
each other except R2 before R4 and R5, and the orders given in R4 and R5.

**R1. The shell's catalogue** (done; it was the shell's GSettings schema file, which is removed): hyper-shell-logic's
`catalogue/shell.rs` has the three tables of section 5 with every key (type, default, a summary, the ranges and the
choices of section 5, `idle.*`, `screensaver.*`, `wallpaper_video.*`), the choices as strings (`hdr_mode`, `tone_mapping`,
`suspend_action_*`). A test compares them with the settings'
fallbacks (`context/catalogue_tests.rs`).

**R2. `src/context.rs`** — three lazy singletons and a dev hook:

```rust
use crate::idle::IdlePolicy;
use crate::screensaver::Screensaver;
use crate::wallpaper::video::VideoWallpaper;
// LazySingletons:
idle_policy: OnceCell<Rc<IdlePolicy>>,
video_wallpaper: OnceCell<Rc<VideoWallpaper>>,
screensaver: OnceCell<Rc<Screensaver>>,
// ShellContext:
/// The idle policy (docs/SHELL-P5.md section 10), made on first use; armed by the `Idle` module.
pub fn idle_policy(self: &Rc<Self>) -> Rc<IdlePolicy> {
    self.lazy.idle_policy.get_or_init(|| IdlePolicy::new(self)).clone()
}
/// The video wallpaper (docs/SHELL-P5.md section 8), made on first use; the wallpaper windows take its views.
pub fn video_wallpaper(self: &Rc<Self>) -> Rc<VideoWallpaper> {
    self.lazy.video_wallpaper.get_or_init(|| VideoWallpaper::new(self)).clone()
}
/// The screensaver (docs/SHELL-P5.md section 9), made on first use; started by the `Screensaver` module.
pub fn screensaver(self: &Rc<Self>) -> Rc<Screensaver> {
    self.lazy.screensaver.get_or_init(|| Screensaver::new(self)).clone()
}
```

(`get_or_init` must not be re-entered: `VideoWallpaper::new` calls
`idle_policy()` and `Screensaver::new` calls both, never the other way.)
`DevHooks` gets `pub gamepad_root: Option<PathBuf>` (doc: "`HYPER_SHELL_
GAMEPAD_ROOT`: a directory with `sys/` and `dev/` for the gamepads (P5)"),
read in `from_lookup` like the other paths (empty = unset). The singletons are
dropped with the context after the modules closed; `ShellRoot::close` runs
the modules' `close` first.

**R3. `src/services/hyperwm.rs`** — what the fullscreen rule needs, as
**props on `HyperwmState`, not new struct fields**: tests owned by other
builders (`recents/recents/tests.rs`, `recents/recents_window/tests.rs`) build
`ClientInfo` and `MonitorPlace` without `..Default::default()`, so a new field
would break them (the review of the contracts changed this request from fields
to props, as NEXT-PORT.md's R2 already does). HyperWM's IPC gives special
workspaces no `id` (`WorkspaceRef::id` is `None`, `address` is
`"special:NAME"`: hypertk-svc-hyperwm's `tests/fixtures/monitors.json` and
`clients.json`), so workspaces are matched by their addressable names, never by
ids. Two new types and two props, filled wherever `clients` and
`monitor_places` are (`apply_change`), `Prop::new(BTreeMap::new())` in
`connect` and `without_backend`, empty without a backend, set by tests:

```rust
/// What the fullscreen rule of the video wallpaper and the screensaver reads of a window beyond `ClientInfo`
/// (`j/clients`; docs/SHELL-P5.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientState {
    /// `mapped`.
    pub mapped: bool,
    /// HyperWM's internal fullscreen mode (`fullscreen`: 0 none, 1 maximized, 2 fullscreen, 3 both).
    pub fullscreen_mode: u8,
    /// `workspace.address` ("" for none; `"special:NAME"` for a special workspace).
    pub workspace: String,
}

/// What the fullscreen rule reads of a monitor beyond `MonitorPlace` (`j/monitors`; docs/SHELL-P5.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorState {
    /// `disabled`.
    pub disabled: bool,
    /// `activeWorkspace.address` ("" for none).
    pub active_workspace: String,
    /// `specialWorkspace.address` ("" when no special workspace is shown).
    pub special_workspace: String,
}

// HyperwmState:
/// Per window address (`ClientInfo::address`), the fields of [`ClientState`].
pub client_states: Prop<BTreeMap<String, ClientState>>,
/// Per monitor name, the fields of [`MonitorState`].
pub monitor_states: Prop<BTreeMap<String, MonitorState>>,
```

(`Clients` → `client_states` from `client.mapped`, `client.fullscreen`,
`client.workspace.address`, keyed by `format!("{:x}", client.address.0)`;
`Monitors` and `FocusedMonitor` → `monitor_states` from `monitor.disabled`,
`monitor.active_workspace.address`, `monitor.special_workspace.address`.)
Existing fields and their meaning stay. A test reads both props from
hypertk-svc-hyperwm's fixtures as the existing
`workspaces_clients_and_monitor_places_as_the_overview_reads_them` does.
`FullscreenOutputs::from_hyperwm` maps `monitor_places` + `monitor_states`
and `clients` + `client_states` to `MonitorShown`/`ClientShown` (a client
without an entry is not mapped; a monitor without one shows no workspace).
NEXT-PORT.md's R2 (`fullscreen_modes`, `active_workspace_names`) is applied
too, independently.

**R4. `src/shell.rs`** — imports `crate::idle::IdleModule`,
`crate::screensaver::ScreensaverModule`; `load_module` arms
`"Idle" => Some(IdleModule::new(shell).map(|module| module as Rc<dyn
Module>))` and `"Screensaver" => Some(ScreensaverModule::new(shell).map(...))`;
`ALL_MODULES` becomes 13 names with `"Idle", "Screensaver"` after
`"Keyboard"` (doc: "the QML's, then the Rust shell's own: the idle policy and
the screensaver (docs/SHELL-P5.md)"; the header gets a `PORT:` line saying
so); the doc comment of `load_module` names P5's modules. **Order**: the two
arms land at once (a module is only reached by its name); the two names join
`ALL_MODULES`, and the module test of `shell.rs` loads them on a headless
context, only once `IdleModule::new`, `ScreensaverModule::new`,
`IdlePolicy::new`, `Screensaver::new` and `VideoWallpaper::new` hold no
`todo!()` (shell-core checks with `grep` and retries; the P5 owners implement
those constructors first, headless path included). Before that, every rig test
and `cargo xtask shell start` that loads all modules would panic.

**R5. `src/wallpaper/wallpaper.rs`** (next-frame-dock, its owner in this
fleet: NEXT-PORT.md section 4.2 lists this request) — applied only once R2
has landed and `VideoWallpaper::new`, `VideoWallpaper::view` and
`IdlePolicy::new` hold no `todo!()` (every wallpaper window, headless ones in
tests included, makes a view: before that it would panic); next-frame-dock
checks with `grep` and applies it last if need be, else reports it. In
`WallpaperContent::build`: after the loader is added to the
face and before the grid, `let video = shell.video_wallpaper().view(shell,
&screen_name);` `face.add_child(&video.item); video.item.anchors().fill(Some(&
face));`; the loader's `active` binding becomes `(settings.draw_wallpaper.get()
|| raised.get()) && !video.covering.get()`; the window's `color` memo returns
`Color::TRANSPARENT` while `video.covering` (the item draws its own black);
keep `video` in the content (a field) so it lives with the window. The PORT
header gets: "P5: the video wallpaper's view (docs/SHELL-P5.md section 8) sits
in the face over the image."

**R6. Manifests** — the crate's `Cargo.toml` adds `hypertk-video.workspace =
true` (once hypertk-video compiles; the root entry exists) and `ron.workspace
= true`; the root `[workspace.dependencies]` adds `ron = { version = "0.12",
default-features = false, features = ["std"] }` (0.12.2 is cached; MIT OR
Apache-2.0) and the lock file is updated offline. Everything else P5 uses is
already there (hypertk-dbus, hypertk-svc-hardware, hypertk-svc-system,
hypertk-svc-wayland, serde, serde_json).

**R7. `LICENSES/MIT-mpvbackground.txt`** (mpvbackground's `LICENSE`,
verbatim) and a `NOTICE` paragraph: "The video wallpaper and the screensaver
(src/wallpaper/video, src/screensaver) port mpvbackground (MIT license,
LICENSES/MIT-mpvbackground.txt): its activity state machine, idle and
dismissal rules, fullscreen hold-back, notices, probe rules, settings and
commands. The idle policy (src/idle) follows DankMaterialShell's IdleService,
fade overlays and org.freedesktop.ScreenSaver listener (LICENSES/MIT-
DankMaterialShell.txt)."

**R8. `docs/SHELL.md` and `docs/PORT-MAP.md`** — SHELL.md section 7 names
P5's modules and points here; PORT-MAP section 5's last paragraph says the
P5 settings are decided in SHELL-P5.md section 5 (three sections, the
idle one added; now keys of the shell's catalogue).

Nothing else: `main.rs` already declares `idle` and `screensaver`; the
modules make their own windows; the targets register themselves.

## 14. HyperDE

**Today** (read from HyperDE's tree, not changed here): a hyper-shell
session's default services are `hyper-shell`, `mpvbackground-daemon`
(restart delay 1 s) and the accessibility bus. mpvbackground is the only idle
daemon: it measures idle with ext-idle-notify for its screensaver, plays the
background wallpaper with the layer rule `mpvbackground-wallpaper-on-top`
(order -1), and `SUPER + O` runs `mpvbackground --toggle` (HyperDE's
compositor defaults of the time). `config.example.toml` shows a commented `swayidle -w`
service; nothing turns displays off, locks on idle or suspends. Locking from
outside goes through `loginctl lock-session`, which the shell answers
(`LogindLock`). DMS sessions use DMS's own IdleService.

**Switching to the shell's policy** (HyperDE's change, at the merge, by its
maintainer; packaging, nothing in this repository):

1. `default_services("hyper-shell")` no longer adds `mpvbackground` (DMS
   sessions keep it); `config.example.toml` says that a hyper-shell session
   lists no mpvbackground, swayidle or hypridle service: a second idle daemon
   would lock or blank on its own (the shell then leaves the
   org.freedesktop.ScreenSaver name to it and logs so).
2. In HyperDE's packaged defaults for HyperWM, for hyper-shell sessions (the mode overlay
   `<datadir>/HyperDE/defaults/hyperde/hyperwm.lua`): a `binds` entry with `keys` `SUPER + O`, `dispatcher` `exec`,
   `arg` `hyper-shell ipc screensaver toggle` and `description` `Toggle the screensaver`, in place of mpvbackground's;
   `layer_rules` entries for `^hyper-shell:screensaver$` with `order` -2 and `^hyper-shell:idle-fade$` with `order` -3
   (above the keyboard's -1: the compositor draws a lower order on top).
3. Settings do not move: there is no migration (section 6). The
   screensaver's and the video wallpaper's settings are set again in
   `hyper-shell.lua` (section 5), by hand or in the settings application.
4. Packages: the hyper-shell package (Rust) needs no new dependency
   (hypertk-video is linked in; Vulkan Video comes with the GPU driver);
   the mpvbackground package stays for DMS sessions.

## 15. Logging

Info unless noted, with these texts: `screensaver: shown ({reason})`,
`screensaver: hidden ({reason})`, `screensaver: idle, but a fullscreen window
is shown on a covered screen: waiting for it to close`, `screensaver: the
fullscreen window is gone: counting the idle time again`, `screensaver: {n}
request refused: the screensaver is turned off in the settings`;
`video {path}: {codec}{, HDR}`,
`video {path} cannot be played: {reason}; the {role} shows a notice` (warn),
`cannot probe video {path}: {reason}; playing it anyway` (warn), `no {role}
video is set; the {role} shows a notice`, `wallpaper video: paused on
{screen}: {reason}` (debug), `wallpaper video: playing on {screen}` (debug),
`screensaver: {screen}: playing {path} ({HDR|SDR} path)`, `screensaver:
{screen}: showing the notice "{notice}" (SDR path)`, `wallpaper video:
{screen}: playing {path} ({HDR|SDR} path)`, `wallpaper video: {screen}:
showing the notice "{notice}" (SDR path)` (mpvbackground's `new_screen`
lines), `video: {screen}: the HDR path is in use (passthrough)`, `video:
{screen}: the SDR path is in use (tone mapped)`;
`idle: {stage} after {n} s`, `idle: dimmed`, `idle: displays off`, `idle:
displays on`, `idle: lock requested`, `idle: suspend ({nick})`, `idle: suspend
held back: sleep is blocked`, `idle: inhibited by {source} ({app}: {reason})`,
`idle: inhibitor released`, `idle: no idle source: {error}` (warn, once),
`idle: displays cannot be turned off here` (info, once). No log line in a
frame or input path.

## 16. Tests

Expected values from mpvbackground's code and tests, DMS's code, the
specifications and system tools; never from running the code under test.
Unit and headless tests are `#[cfg(test)]` modules in the owners' files (the
crate is a binary); counts in the results come from the "test result:" lines.

**p5-wallpaper-video**:
- settings: `every_key_has_its_built_in_default` (fallback = the catalogue's built-in default,
  all three sections),
  `values_follow_the_keys`, `empty_output_list_covers_everything`
  (mpvbackground's values: DP-3, HDMI-A-1).
- playback: mpvbackground's `video.rs` tests ported to `content_of` and
  `VideoProbe` with the fake backend: `no_video_and_missing_files_give_notices`
  (empty path, `/nonexistent/clip.mp4`, a directory), `the_wallpaper_notice_
  points_to_the_wallpaper_settings`, software decoding → "the graphics
  hardware cannot decode AV1"/"... decode it", unplayable reason kept, a
  failed probe and a pending probe play the video, `WAIT_LIMIT` expiry, the
  stamp re-probes a changed file (written under `CARGO_TARGET_TMPDIR`),
  `force` re-probes; every enum's nick round trip and `ALL` uniqueness
  (mpvbackground's `every_tone_mapping_round_trips_and_has_an_mpv_name`).
- notice: `titles_and_details`, `notice_moves_and_stays_near_the_middle`
  (positions unique in a round, within 0.375–0.625 × width / 0.333–0.667 ×
  height, restarts after nine, `u32::MAX`), `long_paths_keep_start_and_file_
  name` (64 characters), a headless `NoticeView` test: title text, colours,
  sizes at 720 and 1440 px height, centre at `POSITIONS[1]` after one shift
  (a short test interval through the timer).
- fullscreen: mpvbackground's `hyprland.rs` fixtures as `MonitorShown`/
  `ClientShown` (their workspace ids written as addressable names: `"1"`,
  `"11"`, `"special:magic"`): fullscreen (2), maximized (1) does not count,
  mode 3 counts, hidden, unmapped, other monitor, special workspace shown and
  not shown, disabled monitor, a client and a monitor both without a workspace
  (`""`) do not match; `fullscreen_on` with empty and named outputs;
  `from_hyperwm` on a headless adapter with `client_states`/`monitor_states`
  set from hypertk-svc-hyperwm's `clients.json`/`monitors.json` fixtures
  (expected outputs read from the fixtures' JSON in the test).
- mod: `wallpapers_go_to_the_selected_outputs_while_on`,
  `reload_remakes_wallpapers_only_when_their_section_changed`,
  `wallpapers_pause_under_the_screensaver_and_under_fullscreen_windows` (+
  displays off first), `wallpaper_status_fields` (mpvbackground's values);
  headless item tests with the fake backend: a view covers only its screens,
  the loader-facing `covering`, a player per covering view, pause and resume
  as `under_screensaver`, `fullscreen` and `displays_off` change, a notice
  view for a missing file, a settings change remakes the players, turning it
  off drops them.

**p5-screensaver**:
- activity: every row of section 9's table (mpvbackground's 25 tests).
- dismissal: `watch` (mpvbackground's three `idle.rs` tests),
  `first_motion_after_enter_never_dismisses`, `small_motion_stays_within_the_
  slop` (16 px), `toggle_is_swallowed_only_right_after_an_automatic_dismissal`
  (1.5 s, taken once, never with manual control), `only_resumed_dismissals_can_
  be_the_toggle_keybind`, `modifier_presses_on_the_overlay_do_not_dismiss`
  (Shift_L, Super_L, Control_R vs `a`, Escape), `requests_that_would_show_the_
  screensaver_are_refused_while_it_is_off`, `Request::from_function`.
- settings: catalogue defaults, `automatic_mode_ignores_the_manual_choices`.
- status: `status_value` member names and order with mpvbackground's sample
  values.
- headless timeline with `FakeIdleSource` (short timeouts: 50 ms for the
  screensaver), the fake video backend and in-memory settings: shown after
  the timeout, hidden by fake input and not back before a whole timeout;
  the dismiss watch (input only) while shown; gamepad dismissal re-arms;
  `screensaver_timeout` 0 → never automatically; held back while
  `FullscreenOutputs::fixed` lists a covered screen, counted again after it
  empties; manual control ignores input, `kill` hides; `run` while off is
  refused; turning `enabled` off while shown hides; `Hide` from the policy;
  `under_screensaver` and `screensaver_shown` follow; a `ScreensaverContent`
  in a headless window: the grace period, a modifier key, a key, a button, a
  scroll, motion within and beyond the slop.

**idle-policy**:
- keys: in-memory defaults, a key the catalogue lacks falls back (logged), bound props
  follow the files (a `LuaFixture`) and keep a failed write.
- settings: catalogue defaults equal the fallbacks; `timeouts(on_battery)`;
  `SuspendAction` nicks and `to_logind`.
- policy: every row of section 10's table, `armed` for each gate/lock/
  timeout combination, `state_name`.
- system: `blocks("sleep:idle", ...)`; against a fake UPower and a fake
  logind on private buses (`services::fakes`'s helpers `private_bus`,
  `fake_service`, `CallLog`, `run`; the fake objects themselves are written in
  `idle/system.rs`'s test module from UPower's and logind's interface
  descriptions, as `services/power/tests.rs` writes its login1 manager, since
  `services/` is shell-core's): `OnBattery` changes reach
  `on_battery`; `BlockInhibited` `"idle"`/`"sleep"` changes; `suspend`
  calls `Suspend(false)` / `Hibernate(false)` / `SuspendThenHibernate(false)` /
  `HybridSleep(false)`; `SetIdleHint` on the session.
- screensaver_service: on a private session bus with a zbus client:
  `Inhibit` returns 1, 2, ...; empty arguments are `InvalidArgs`;
  audio-only reasons give 0 and no inhibitor; `app_name("/usr/bin/firefox")
  == "firefox"`, `"org.mozilla.firefox"` unchanged; `UnInhibit`; a client
  that disconnects loses its inhibitors; `GetActive` follows `active`,
  `ActiveChanged` is emitted; `SetActive`/`Lock` reach `requests`; a name
  already owned is not served.
- the timeline end to end, headless, with `FakeIdleSource`,
  `RecordingDisplayPower`, `IdleSystem::headless`, `ScreenSaverService::
  headless`, `GamepadActivity::headless` and a `LockLink::new` of a test
  prop, timeouts of 50–200 ms and `fade-seconds` 0 (one test with a fade of
  1 s): dim → displays off → input wakes (`on`, `RearmAll`); on battery
  switches the timeouts; Keep awake, a D-Bus inhibitor and logind's idle
  block each hold everything and re-arm on release; a compositor inhibitor
  holds the honouring watches only; lock after its timeout (`LockLink`
  request), `locked-displays-off` while locked; suspend recorded, held while
  sleep is blocked and sent when the block goes; lock before suspend waits
  for `locked`; the screensaver's timeout is 0 while gated, locked or with
  the displays off; `HideScreensaver` on displays off; gamepad activity
  re-arms and wakes.
- dim: a headless `FadeOverlays`: `dim` → `Overlay::Dim(0.6)`, `fade(Lock,
  0)` → `completed` from an idle callback, a held black, `cancel`.

**Rig tests** (`#[ignore = RIG]`, each with its rig instance:
`--instance p5-wallpaper-video`, `p5-screensaver`, `idle-policy`; the shell
through `tests/common::start_shell_in` with `HYPER_SHELL_MODULES` naming what
the test needs and `HYPER_SHELL_GAMEPAD_ROOT` an empty directory; settings
written into the rig's private `hyper-shell.lua`, `settings_support::write_config`):

- `rig_screensaver.rs`: `the_idle_policy_starts_it_and_input_dismisses_it`
  (screensaver-ac 2, modules `Wallpaper,Idle,Screensaver`; no input → within
  10 s `layers()` has `hyper-shell:screensaver` on every output and `status`
  says `shown`; `hypertk-pointer` moves 40 px → gone within 3 s, `waiting`;
  not back within the next 1.5 s); `the_notice_shows_without_a_video`
  (`run`; a grim screenshot is black but for B0B0B0 and 787878 pixels around
  one of the nine places; `status` notice "No video selected");
  `commands_through_ipc` (`run`/`kill`/`toggle`/`preview`/`reload`/`status`
  answers; `enabled` false → the refusal); `manual_control_ignores_input`;
  `the_video_plays_on_the_real_gpu` (`HYPERTK_TEST_REAL_GPU=1`, else prints
  "skipped: needs HYPERTK_TEST_REAL_GPU=1"): ffmpeg `testsrc2`, 320×180, 30
  frames, libx264 → the screensaver's video; after `run` two screenshots 1 s
  apart differ and their centre colours are among the colours ffmpeg's own
  decode of the file shows (tolerance 12 per channel).
- `rig_wallpaper_video.rs`: `the_video_wallpaper_plays_on_the_real_gpu` for
  H.264 (libx264), H.265 (libx265) and AV1 (libaom-av1 or librav1e or
  libsvtav1, whichever the system's ffmpeg has), 320×180, 30 frames (GPU
  only, as above); `a_missing_file_shows_the_notice` (any GPU: the notice's
  colours on the wallpaper, `status` `wallpaper.notice` "Video file not found
  (...)"); `it_pauses_under_a_fullscreen_window` (`hypertk-toplevel`
  fullscreen on the output → `paused_on` lists it, gone → playing);
  `an_hdr_video_on_an_sdr_output_is_tone_mapped` (GPU only: libx265 with PQ
  and BT.2020 tags → `video_hdr` true, screenshot not washed out: mean luma
  within 15 % of ffmpeg's tone-mapped decode with zscale/tonemap if the
  system's ffmpeg has them, else only `video_hdr`).
- `rig_idle.rs`: `dim_then_displays_off_then_input_wakes` (dim-ac 1,
  displays-off-ac 3, fade-seconds 0, screensaver-ac 0, lock and suspend 0;
  `hyper-shell:idle-fade` appears within 3 s; within 6 s `monitors()`
  `dpmsStatus` false, or, where the nested backend keeps it true, the log has
  `idle: displays off` (the test prints which); a pointer motion → on and the
  overlay gone); `keep_awake_holds_everything` (`keep-awake` true → no
  overlay in 4 s); `a_dbus_inhibitor_holds_everything` (zbus `Inhibit("rig",
  "video playing")` on the rig's bus → `idle status` inhibited; `UnInhibit` →
  dims); `suspend_goes_to_logind` (a fake `org.freedesktop.login1` owned by
  the test on the rig's bus, which is the shell's system bus; suspend-ac 2,
  lock-before-suspend false → the fake sees `Suspend(false)`);
  `the_lock_is_requested_after_its_timeout` (lock-ac 1, fade 0, modules
  without `Lock`: the log has `idle: lock requested`; the session is never
  locked in the rig).

Build the rig's helpers in your own target directory (`cargo build --offline
-p hypertk-demo --bins` in HyperTK) and pass `HYPERTK_POINTER`,
`HYPERTK_KEYBOARD`, `HYPERTK_TOPLEVEL`.

## 17. Done

- Each owner's files implement this contract with no `todo!()`, no
  `#![allow(unused_variables, dead_code)]`, warning- and clippy-free; their
  unit, headless and rig tests pass (GPU tests on a GPU with Vulkan Video
  decoding, `HYPERTK_TEST_REAL_GPU=1`), with exact counts reported.
- `cargo check --offline --workspace --all-targets` passes in
  hyper-shell-rust; the glibc check passes for the crate.
- shell-core has applied R1 to R8; the IPC targets answer in the rig.
